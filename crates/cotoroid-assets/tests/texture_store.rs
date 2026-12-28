// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The content-addressed texture store (ADR-0004 section 26): hits and
//! misses, byte-identical caches with and without it, damaged entries,
//! concurrent builds and `prune`. Synthetic content only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_assets::AssetError;
use cotoroid_assets::convert::{BuildRequest, BuildSummary, Converter, Progress};
use cotoroid_assets::fixture::{test_image, tga_bytes};
use cotoroid_assets::store::{TextureStore, prune, prune_with_progress};
use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
use cotoroid_resources::{
    ContentProfile, MemoryProvider, ProfileId, ProviderKind, ResourceKey, ResourceManager,
    SharedProvider, TextureQuality,
};

fn model() -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new("room");
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        faces: vec![[0, 1, 2]],
        bitmap: "wall_a".into(),
        lightmap: "lm_01".into(),
        render: true,
    });
    m.add(n);
    m.build()
}

/// A 4x4 DXT1 TPC with a solid block of `color0`.
fn tpc(color0: u16) -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&8_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 2;
    f[13] = 1;
    f.extend_from_slice(&color0.to_le_bytes());
    f.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    f
}

/// The textures of the synthetic module: a 16x16 TGA with alpha (BC7), a TPC
/// (passed through), an odd-sized TGA (RGBA8). `extra` adds one texture that
/// only some mod sets hold.
fn manager(extra: bool) -> ResourceManager {
    let mut chitin = MemoryProvider::new("chitin:test.bif", ProviderKind::Chitin);
    let (mdl, mdx) = model();
    chitin.push(ResourceKey::parse("room.mdl").unwrap(), mdl);
    chitin.push(ResourceKey::parse("room.mdx").unwrap(), mdx);
    chitin.push(
        ResourceKey::parse("wall_a.tga").unwrap(),
        tga_bytes(16, 16, &test_image(16, 16, 128)),
    );
    chitin.push(ResourceKey::parse("lm_01.tpc").unwrap(), tpc(0xF800));
    chitin.push(
        ResourceKey::parse("odd.tga").unwrap(),
        tga_bytes(6, 10, &test_image(6, 10, 255)),
    );
    if extra {
        chitin.push(ResourceKey::parse("extra_t.tpc").unwrap(), tpc(0x07E0));
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(chitin)]);
    ResourceManager::from_layers(layers).unwrap()
}

/// An install directory; `tag` changes its listing and so the fingerprint.
fn install(root: &Path, tag: &str) -> ContentProfile {
    let dir = root.join(format!("inst-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("chitin.key"), b"x").unwrap();
    std::fs::write(dir.join(format!("{tag}.txt")), b"y").unwrap();
    ContentProfile {
        id: ProfileId::K1Patched,
        install_root: dir,
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    }
}

fn request(extra: bool) -> BuildRequest {
    let mut r = BuildRequest {
        models: BTreeSet::from(["room".to_owned()]),
        textures: BTreeSet::from(["odd".to_owned()]),
        dependencies: true,
        stunt_variants: BTreeSet::new(),
    };
    if extra {
        r.textures.insert("extra_t".to_owned());
    }
    r
}

struct Built {
    summary: BuildSummary,
    dir: PathBuf,
}

fn build(cache_root: &Path, profile: &ContentProfile, extra: bool, store: bool) -> Built {
    let m = manager(extra);
    let mut conv = Converter::open(&m, profile, cache_root, None, TextureQuality::High).unwrap();
    if !store {
        conv = conv.without_texture_store();
    }
    let summary = conv.build(&request(extra)).unwrap();
    conv.save_index().unwrap();
    Built {
        summary,
        dir: conv.layout().dir(),
    }
}

fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn store_files(cache_root: &Path) -> usize {
    let root = cache_root.join("textures");
    if !root.is_dir() {
        return 0;
    }
    tree(&root).len()
}

#[test]
fn a_cold_build_stores_and_a_warm_build_of_another_fingerprint_reuses() {
    let dir = tempfile::tempdir().unwrap();
    // Cold: empty store.
    let cold_root = dir.path().join("cold");
    let a = install(dir.path(), "a");
    let cold = build(&cold_root, &a, false, true);
    assert_eq!(cold.summary.textures.converted, 3);
    assert_eq!(cold.summary.texture_store.from_store, 0);
    assert_eq!(cold.summary.texture_store.stored, 3);
    assert_eq!(cold.summary.textures_encoded(), 3);
    assert!(cold.summary.texture_store.enabled);

    // Warm: the store was filled by a build of a different fingerprint.
    let warm_root = dir.path().join("warm");
    let other = install(dir.path(), "b");
    let first = build(&warm_root, &other, true, true);
    assert_eq!(first.summary.texture_store.stored, 4);
    let warm = build(&warm_root, &a, false, true);
    assert_ne!(first.dir, warm.dir, "different fingerprints");
    assert_eq!(warm.dir.file_name(), cold.dir.file_name());
    assert_eq!(warm.summary.textures.converted, 3);
    assert_eq!(warm.summary.texture_store.from_store, 3);
    assert_eq!(warm.summary.textures_encoded(), 0);
    assert_eq!(warm.summary.texture_store.stored, 0);
    assert_eq!(warm.summary.texture_store.corrupt_discarded, 0);
    // The same bytes written, hit or miss.
    assert_eq!(warm.summary.bytes_written, cold.summary.bytes_written);
    assert_eq!(warm.summary.texture_stats, cold.summary.texture_stats);

    // Every file of the cache is identical: textures, models, index, stamp.
    let (tc, tw) = (tree(&cold.dir), tree(&warm.dir));
    assert!(tc.contains_key("index.json") && tc.contains_key("stamp.json"));
    assert_eq!(tc.keys().collect::<Vec<_>>(), tw.keys().collect::<Vec<_>>());
    for (k, v) in &tc {
        assert!(v == &tw[k], "{k} differs between the cold and warm cache");
    }
}

#[test]
fn an_unchanged_rebuild_is_cached_and_never_asks_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let a = install(dir.path(), "a");
    let first = build(dir.path(), &a, false, true);
    let again = build(dir.path(), &a, false, true);
    assert_eq!(first.summary.textures.converted, 3);
    assert_eq!(again.summary.textures.cached, 3);
    assert_eq!(again.summary.textures.converted, 0);
    assert_eq!(again.summary.texture_store.from_store, 0);
}

#[test]
fn no_texture_store_gives_the_same_cache_and_leaves_no_store() {
    let dir = tempfile::tempdir().unwrap();
    let a = install(dir.path(), "a");
    let with = build(&dir.path().join("with"), &a, false, true);
    let without = build(&dir.path().join("without"), &a, false, false);
    assert!(!without.summary.texture_store.enabled);
    assert_eq!(without.summary.texture_store.stored, 0);
    assert_eq!(store_files(&dir.path().join("without")), 0);
    assert!(store_files(&dir.path().join("with")) > 0);
    assert_eq!(without.summary.textures.converted, 3);
    let (tw, to) = (tree(&with.dir), tree(&without.dir));
    assert_eq!(tw.keys().collect::<Vec<_>>(), to.keys().collect::<Vec<_>>());
    for (k, v) in &tw {
        assert!(v == &to[k], "{k} differs with and without the store");
    }
}

#[test]
fn a_damaged_store_entry_is_discarded_and_re_encoded() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let a = install(dir.path(), "a");
    let reference = build(&root, &a, false, true);
    let expected = tree(&reference.dir);
    // Damage two entries: one truncated, one with a flipped byte.
    let mut data: Vec<PathBuf> = tree(&root.join("textures"))
        .keys()
        .filter(|k| k.ends_with(".dds"))
        .map(|k| root.join("textures").join(k))
        .collect();
    data.sort();
    assert_eq!(data.len(), 3);
    let b = std::fs::read(&data[0]).unwrap();
    std::fs::write(&data[0], &b[..b.len() / 2]).unwrap();
    let mut b = std::fs::read(&data[1]).unwrap();
    let last = b.len() - 1;
    b[last] ^= 0xFF;
    std::fs::write(&data[1], b).unwrap();

    let again = build(&root, &install(dir.path(), "z"), false, true);
    let s = again.summary.texture_store;
    assert_eq!(s.corrupt_discarded, 2);
    assert_eq!(s.from_store, 1);
    assert_eq!(s.stored, 2, "the re-encoded textures are stored again");
    // What a damaged entry led to is exactly what the undamaged one gave.
    let got = tree(&again.dir);
    for (k, v) in expected.iter().filter(|(k, _)| k.starts_with("textures/")) {
        assert!(v == &got[k], "{k}");
    }
    // And the store is healthy again.
    let healed = build(&root, &install(dir.path(), "y"), false, true);
    assert_eq!(healed.summary.texture_store.corrupt_discarded, 0);
    assert_eq!(healed.summary.texture_store.from_store, 3);
}

#[test]
fn concurrent_builds_sharing_a_store_both_succeed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let profiles: Vec<ContentProfile> = (0..4)
        .map(|i| install(dir.path(), &format!("p{i}")))
        .collect();
    let results: Vec<Built> = std::thread::scope(|s| {
        let hs: Vec<_> = profiles
            .iter()
            .map(|p| s.spawn(|| build(&root, p, false, true)))
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let reference = build(&dir.path().join("ref"), &profiles[0], false, false);
    let want = tree(&reference.dir);
    for (r, p) in results.iter().zip(&profiles) {
        assert_eq!(r.summary.textures.failed, 0);
        assert_eq!(r.summary.textures.converted, 3);
        assert_eq!(r.summary.texture_store.write_errors, 0);
        assert_eq!(r.summary.texture_store.corrupt_discarded, 0);
        // Each cache (its own fingerprint) holds the same textures.
        let got = tree(&r.dir);
        for (k, v) in want.iter().filter(|(k, _)| k.starts_with("textures/")) {
            assert!(
                v == &got[k],
                "{k} in the cache of {}",
                p.install_root.display()
            );
        }
    }
    // Three entries, whoever won each race.
    assert_eq!(
        store_files(&root),
        6,
        "a data file and a sidecar per texture"
    );
}

#[test]
fn prune_reads_the_sidecar_of_an_entry_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    build(&root, &install(dir.path(), "a"), false, true);
    let facts = root.join("store-facts.json");
    assert_eq!(prune(&root, false).unwrap().kept, 3);
    assert!(!facts.exists(), "a dry run writes nothing");
    let progress = Progress::new();
    let first = prune_with_progress(&root, true, &progress).unwrap();
    assert_eq!((first.kept, first.orphans), (3, 0));
    assert_eq!(progress.total(), first.kept + first.model_kept);
    assert_eq!(progress.done(), progress.total(), "every entry was counted");
    assert!(progress.is_tidying());

    // A sidecar that can no longer be read shows whether it is looked at.
    let sidecar = tree(&root.join("textures"))
        .into_keys()
        .find(|p| p.ends_with(".json"))
        .unwrap();
    std::fs::write(root.join("textures").join(sidecar), b"{ no").unwrap();
    assert_eq!(prune(&root, false).unwrap().orphans, 0, "not read again");

    // The summary is only a shortcut: damaged, the sidecars decide again.
    std::fs::write(&facts, b"{ no").unwrap();
    assert_eq!(prune(&root, true).unwrap().orphans, 1);
    assert_eq!(
        prune(&root, true).unwrap().kept,
        2,
        "and it was written anew"
    );
}

#[test]
fn a_cancelled_prune_removes_nothing_and_keeps_what_was_learned() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let built = build(&root, &install(dir.path(), "a"), false, true);
    prune(&root, true).unwrap();
    let facts = std::fs::read(root.join("store-facts.json")).unwrap();
    // Every entry is an orphan now.
    std::fs::remove_dir_all(&built.dir).unwrap();
    let progress = Progress::new();
    progress.cancel();
    let ended = prune_with_progress(&root, true, &progress);
    assert!(matches!(ended, Err(AssetError::Cancelled)), "{ended:?}");
    assert_eq!(store_files(&root), 6);
    assert_eq!(std::fs::read(root.join("store-facts.json")).unwrap(), facts);
    assert_eq!(prune(&root, true).unwrap().orphans, 3);
    assert_eq!(store_files(&root), 0);
}

#[test]
fn prune_removes_only_unreferenced_entries_and_never_a_cache() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let a = install(dir.path(), "a");
    let b = install(dir.path(), "b");
    let kept = build(&root, &a, false, true);
    let with_extra = build(&root, &b, true, true);
    assert_eq!(store_files(&root), 8, "4 textures");

    // Everything is referenced: nothing to remove.
    let r = prune(&root, false).unwrap();
    assert_eq!((r.caches_scanned, r.kept, r.orphans), (2, 4, 0));

    // Delete the cache that alone holds `extra_t`: its store entry is an
    // orphan, the three the other cache uses are kept.
    std::fs::remove_dir_all(&with_extra.dir).unwrap();
    let before = tree(&kept.dir);
    let dry = prune(&root, false).unwrap();
    assert_eq!(
        (dry.caches_scanned, dry.kept, dry.orphans, dry.applied),
        (1, 3, 1, false)
    );
    assert!(dry.orphan_bytes > 0 && dry.kept_bytes > 0);
    assert_eq!(store_files(&root), 8, "a dry run removes nothing");

    // An entry of an older converter version is an orphan too.
    let store = TextureStore::new(&root);
    let stale = cotoroid_assets::store::TextureKeyInputs {
        converter_version: 18,
        kind: cotoroid_assets::store::SourceKind::Tga,
        source: b"old",
        txi: None,
        bump_map: false,
        quality: "high",
        bc7_large: "",
    };
    let out =
        cotoroid_assets::texture::convert_tga(&tga_bytes(4, 4, &test_image(4, 4, 255))).unwrap();
    store.put(&stale.key(), &stale, &out).unwrap();
    assert_eq!(prune(&root, false).unwrap().orphans, 2);

    // The same source, version and quality with another BC7 large-level
    // preset than the cache used (ADR-0004 section 39): superseded, an orphan.
    let wall = tga_bytes(16, 16, &test_image(16, 16, 128));
    let other_preset = cotoroid_assets::store::TextureKeyInputs {
        converter_version: cotoroid_assets::CONVERTER_VERSION,
        kind: cotoroid_assets::store::SourceKind::Tga,
        source: &wall,
        txi: None,
        bump_map: false,
        quality: "high",
        bc7_large: "fast",
    };
    store.put(&other_preset.key(), &other_preset, &out).unwrap();
    assert_eq!(prune(&root, false).unwrap().orphans, 3);

    // An unreadable index makes the references unknown: nothing is removed.
    let bad = root
        .join("k1-patched")
        .join("assets")
        .join("0000000000000000");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("index.json"), b"{ no").unwrap();
    let blocked = prune(&root, true).unwrap();
    assert_eq!((blocked.unreadable_indexes, blocked.applied), (1, false));
    assert_eq!(store_files(&root), 12);
    std::fs::remove_dir_all(&bad).unwrap();

    // An index of an older converter version that no longer parses as the
    // current `Index` is read for its header: it keeps the entries of its
    // own version (here the stale v18 one) and does not block the prune.
    let old = root
        .join("k1-vanilla")
        .join("assets")
        .join("1111111111111111");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("index.json"),
        br#"{"format":"cotoroid-asset-cache-index/1","converter_version":18,"textures":"an old shape"}"#,
    )
    .unwrap();
    let old_kept = prune(&root, false).unwrap();
    assert_eq!(
        (
            old_kept.unreadable_indexes,
            old_kept.header_only_indexes,
            old_kept.orphans,
            old_kept.kept
        ),
        (0, 1, 2, 4)
    );
    std::fs::remove_dir_all(&old).unwrap();

    let done = prune(&root, true).unwrap();
    assert_eq!((done.orphans, done.kept, done.applied), (3, 3, true));
    assert_eq!(store_files(&root), 6);
    assert_eq!(prune(&root, true).unwrap().orphans, 0);
    // The cache that was kept is untouched, and still builds from its cache.
    assert!(before == tree(&kept.dir));
    let again = build(&root, &a, false, true);
    assert_eq!(again.summary.textures.cached, 3);
}
