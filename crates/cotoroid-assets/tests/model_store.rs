// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The content-addressed model store (the twin of the texture store, ADR-0004
//! section 26): hits and misses, the inputs that must be a miss, byte-identical
//! caches with and without it, damaged entries and `prune`. Synthetic content
//! only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_assets::convert::{BuildRequest, BuildSummary, Converter};
use cotoroid_assets::model::{ModelOptions, ModelOutput, ModelReport};
use cotoroid_assets::model_store::{ModelKeyInputs, ModelStore};
use cotoroid_assets::store::prune;
use cotoroid_formats::mdl::synthetic::{SynAnimation, SynKind, SynMesh, SynNode, SyntheticModel};
use cotoroid_resources::{
    ContentProfile, MemoryProvider, ProfileId, ProviderKind, ResourceKey, ResourceManager,
    SharedProvider, TextureQuality,
};

/// What a test varies about the synthetic content.
#[derive(Clone, Copy)]
struct Content {
    /// `wall_a` is a DXT5 texture with additive blending (else opaque DXT1).
    wall_blended: bool,
    /// Moves a UV, which changes the MDX of `room` only.
    uv: f32,
    /// Length of the clip of the supermodel `sup_base`.
    clip_length: f32,
}

const A: Content = Content {
    wall_blended: false,
    uv: 1.0,
    clip_length: 2.0,
};

fn room(uv: f32) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new("room");
    m.supermodel = Some("sup_base".into());
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [uv, 0.0], [0.0, 1.0]]),
        uv2: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        faces: vec![[0, 1, 2]],
        bitmap: "wall_a".into(),
        lightmap: "lm_01".into(),
        render: true,
    });
    m.add(n);
    m.build()
}

fn sup_base(clip_length: f32) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new("sup_base");
    m.animations.push(SynAnimation {
        name: "walk".into(),
        length: clip_length,
        transition: 0.0,
        root: "sup_base".into(),
        events: vec![],
        nodes: vec![("sup_base".into(), None, vec![])],
    });
    m.build()
}

/// A 4x4 DXT1 TPC with a solid block of `color0`.
fn dxt1(color0: u16) -> Vec<u8> {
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

/// A 4x4 DXT5 TPC followed by `txi`.
fn dxt5(txi: &str) -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&16_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 4;
    f[13] = 1;
    f.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    f.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
    f.extend_from_slice(txi.as_bytes());
    f
}

fn manager(c: Content) -> ResourceManager {
    let mut chitin = MemoryProvider::new("chitin:test.bif", ProviderKind::Chitin);
    let (mdl, mdx) = room(c.uv);
    chitin.push(ResourceKey::parse("room.mdl").unwrap(), mdl);
    chitin.push(ResourceKey::parse("room.mdx").unwrap(), mdx);
    let (mdl, mdx) = sup_base(c.clip_length);
    chitin.push(ResourceKey::parse("sup_base.mdl").unwrap(), mdl);
    chitin.push(ResourceKey::parse("sup_base.mdx").unwrap(), mdx);
    let wall = if c.wall_blended {
        dxt5("blending additive\n")
    } else {
        dxt1(0xF800)
    };
    chitin.push(ResourceKey::parse("wall_a.tpc").unwrap(), wall);
    chitin.push(ResourceKey::parse("lm_01.tpc").unwrap(), dxt1(0x07E0));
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

struct Built {
    summary: BuildSummary,
    dir: PathBuf,
}

fn build(cache_root: &Path, profile: &ContentProfile, c: Content, model_store: bool) -> Built {
    let m = manager(c);
    let mut conv = Converter::open(&m, profile, cache_root, None, TextureQuality::High).unwrap();
    if !model_store {
        conv = conv.without_model_store();
    }
    let request = BuildRequest {
        models: BTreeSet::from(["room".to_owned()]),
        textures: BTreeSet::new(),
        dependencies: true,
        stunt_variants: BTreeSet::new(),
    };
    let summary = conv.build(&request).unwrap();
    conv.save_index().unwrap();
    assert_eq!(summary.models.failed + summary.textures.failed, 0);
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
    if dir.is_dir() {
        walk(dir, dir, &mut out);
    }
    out
}

fn store_files(cache_root: &Path) -> usize {
    tree(&cache_root.join("models")).len()
}

#[test]
fn another_fingerprint_takes_every_model_from_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let cold = build(&root, &install(dir.path(), "a"), A, true);
    assert_eq!(cold.summary.models.converted, 2, "room and its supermodel");
    assert_eq!(cold.summary.supermodels_followed, 1);
    assert!(cold.summary.model_store.enabled);
    assert_eq!(cold.summary.model_store.from_store, 0);
    assert_eq!(cold.summary.model_store.stored, 2);
    assert_eq!(cold.summary.models_converted_fresh(), 2);
    assert_eq!(store_files(&root), 4, "a data file and a sidecar per model");

    let warm = build(&root, &install(dir.path(), "b"), A, true);
    assert_ne!(cold.dir, warm.dir, "different fingerprints");
    assert_eq!(warm.summary.models.converted, 2);
    assert_eq!(warm.summary.model_store.from_store, 2);
    assert_eq!(warm.summary.models_converted_fresh(), 0, "zero conversions");
    assert_eq!(warm.summary.model_store.stored, 0);
    assert_eq!(warm.summary.model_store.corrupt_discarded, 0);
    assert_eq!(warm.summary.bytes_written, cold.summary.bytes_written);

    // The models and everything else the index says are the same bytes.
    let (tc, tw) = (tree(&cold.dir), tree(&warm.dir));
    assert_eq!(tc.keys().collect::<Vec<_>>(), tw.keys().collect::<Vec<_>>());
    for k in tc.keys().filter(|k| k.starts_with("models/")) {
        assert!(tc[k] == tw[k], "{k}");
    }

    // The same fingerprint again is the cache's own reuse, not the store's.
    let again = build(&root, &install(dir.path(), "b"), A, true);
    assert_eq!(again.summary.models.cached, 2);
    assert_eq!(again.summary.model_store.from_store, 0);
}

#[test]
fn no_model_store_gives_the_same_cache_and_leaves_no_store() {
    let dir = tempfile::tempdir().unwrap();
    let a = install(dir.path(), "a");
    // A store hit must reproduce a cache as well: warm the "with" root first.
    let with_root = dir.path().join("with");
    build(&with_root, &install(dir.path(), "z"), A, true);
    let with = build(&with_root, &a, A, true);
    assert_eq!(with.summary.model_store.from_store, 2);
    let without = build(&dir.path().join("without"), &a, A, false);
    assert!(!without.summary.model_store.enabled);
    assert_eq!(without.summary.model_store.stored, 0);
    assert_eq!(without.summary.models_converted_fresh(), 2);
    assert_eq!(store_files(&dir.path().join("without")), 0);
    assert!(!dir.path().join("without").join("models").exists());

    let (tw, to) = (tree(&with.dir), tree(&without.dir));
    assert!(tw.contains_key("index.json") && tw.keys().any(|k| k.starts_with("models/")));
    assert_eq!(tw.keys().collect::<Vec<_>>(), to.keys().collect::<Vec<_>>());
    for (k, v) in &tw {
        assert!(v == &to[k], "{k} differs with and without the store");
    }
}

#[test]
fn a_changed_texture_fact_is_a_miss() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let a = build(&root, &install(dir.path(), "a"), A, true);
    let blended = Content {
        wall_blended: true,
        ..A
    };
    let b = build(&root, &install(dir.path(), "b"), blended, true);
    // `sup_base` names no texture: a hit. `room` has the same MDL and MDX but a
    // different material, so it is converted.
    assert_eq!(b.summary.model_store.from_store, 1);
    assert_eq!(b.summary.model_store.stored, 1);
    assert_eq!(b.summary.models_converted_fresh(), 1);
    let (ta, tb) = (tree(&a.dir), tree(&b.dir));
    assert!(
        ta["models/room.glb"] != tb["models/room.glb"],
        "the texture facts change the model's bytes"
    );
    assert!(ta["models/sup_base.glb"] == tb["models/sup_base.glb"]);
}

#[test]
fn a_changed_mdx_is_a_miss() {
    assert_ne!(room(1.0).1, room(0.5).1, "the fixture must change the MDX");
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    build(&root, &install(dir.path(), "a"), A, true);
    let b = build(
        &root,
        &install(dir.path(), "b"),
        Content { uv: 0.5, ..A },
        true,
    );
    assert_eq!(b.summary.model_store.from_store, 1, "sup_base is unchanged");
    assert_eq!(b.summary.model_store.stored, 1, "room is converted");
}

#[test]
fn a_changed_supermodel_misses_it_and_every_model_below_it() {
    assert_ne!(sup_base(2.0).0, sup_base(3.0).0);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    build(&root, &install(dir.path(), "a"), A, true);
    let b = build(
        &root,
        &install(dir.path(), "b"),
        Content {
            clip_length: 3.0,
            ..A
        },
        true,
    );
    // `room` has the same MDL, MDX and textures, but its clips come from the
    // supermodel's bytes.
    assert_eq!(b.summary.model_store.from_store, 0);
    assert_eq!(b.summary.model_store.stored, 2);
}

#[test]
fn a_damaged_store_entry_is_discarded_and_reconverted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let reference = build(&root, &install(dir.path(), "a"), A, true);
    let expected = tree(&reference.dir);
    let mut data: Vec<PathBuf> = tree(&root.join("models"))
        .keys()
        .filter(|k| k.ends_with(".glb"))
        .map(|k| root.join("models").join(k))
        .collect();
    data.sort();
    assert_eq!(data.len(), 2);
    let mut b = std::fs::read(&data[0]).unwrap();
    let last = b.len() - 1;
    b[last] ^= 0xFF;
    std::fs::write(&data[0], b).unwrap();

    let again = build(&root, &install(dir.path(), "z"), A, true);
    let s = again.summary.model_store;
    assert_eq!((s.corrupt_discarded, s.from_store, s.stored), (1, 1, 1));
    let got = tree(&again.dir);
    for (k, v) in expected.iter().filter(|(k, _)| k.starts_with("models/")) {
        assert!(v == &got[k], "{k}");
    }
    let healed = build(&root, &install(dir.path(), "y"), A, true);
    assert_eq!(healed.summary.model_store.corrupt_discarded, 0);
    assert_eq!(healed.summary.model_store.from_store, 2);
}

#[test]
fn prune_keeps_referenced_and_removes_orphan_model_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("c");
    let kept = build(&root, &install(dir.path(), "a"), A, true);
    let other = build(
        &root,
        &install(dir.path(), "b"),
        Content {
            clip_length: 3.0,
            ..A
        },
        true,
    );
    assert_eq!(store_files(&root), 8, "four models");

    let r = prune(&root, false).unwrap();
    assert_eq!((r.caches_scanned, r.model_kept, r.model_orphans), (2, 4, 0));

    // Delete the cache that alone holds the second `sup_base`: that entry is an
    // orphan. The second `room` has the first one's MDL, so it is kept (the
    // check is conservative).
    std::fs::remove_dir_all(&other.dir).unwrap();
    let before = tree(&kept.dir);
    let dry = prune(&root, false).unwrap();
    assert_eq!(
        (dry.model_kept, dry.model_orphans, dry.applied),
        (3, 1, false)
    );
    assert!(dry.model_orphan_bytes > 0 && dry.model_kept_bytes > 0);
    assert_eq!(store_files(&root), 8, "a dry run removes nothing");

    // An entry of an older converter version is an orphan too.
    let store = ModelStore::new(&root);
    let opts = ModelOptions::default();
    let stale = ModelKeyInputs {
        converter_version: 1,
        mdl: b"old",
        mdx: None,
        supermodels: &[],
        options: &opts,
    };
    let out = ModelOutput {
        glb: b"glTF".to_vec(),
        textures: BTreeSet::new(),
        supermodel: None,
        report: ModelReport::default(),
    };
    store.put(&stale.key(), &stale, &out).unwrap();
    assert_eq!(prune(&root, false).unwrap().model_orphans, 2);

    // An unreadable index makes the references unknown: nothing is removed.
    let bad = root
        .join("k1-patched")
        .join("assets")
        .join("0000000000000000");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("index.json"), b"{ no").unwrap();
    let blocked = prune(&root, true).unwrap();
    assert_eq!((blocked.unreadable_indexes, blocked.applied), (1, false));
    assert_eq!(store_files(&root), 10);
    std::fs::remove_dir_all(&bad).unwrap();

    let done = prune(&root, true).unwrap();
    assert_eq!(
        (done.model_orphans, done.model_kept, done.applied),
        (2, 3, true)
    );
    assert_eq!(store_files(&root), 6);
    assert_eq!(prune(&root, true).unwrap().model_orphans, 0);
    assert!(before == tree(&kept.dir), "a cache is never touched");
}
