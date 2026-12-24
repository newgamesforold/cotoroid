// SPDX-License-Identifier: GPL-3.0-or-later

//! The `k1-modded` profile's overlay through the resource stack (ADR-0054
//! decision 8, the overlay amendment of ADR-0007).
//!
//! Every install, archive and index here is synthetic: tiny marker strings
//! in real ERF and RIM containers written by `cotoroid-formats`, and
//! hand-written overlay indexes. Chitin is stood in for by an opener that
//! returns no BIFs (its layer is not what the overlay changes).

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_resources::overlay::{
    CapsuleEntry, CapsuleKind, CapsuleNode, Content, INDEX_VERSION, Node, OverlayIndex, Source,
    index_dir, write_applied,
};
use cotoroid_resources::{
    ArchiveOpener, ContentProfile, DiagnosticCode, FormatsArchiveOpener, LayerStackBuilder, ModSet,
    ProfileId, ProviderId, ProviderKind, ResRef, ResourceError, ResourceKey, ResourceManager,
    SharedProvider, StackOptions,
};

const FP: &str = "5555555555555555555555555555555555555555555555555555555555555555";

/// The real ERF and RIM readers; chitin has no BIFs.
#[derive(Debug)]
struct NoChitin;

impl ArchiveOpener for NoChitin {
    fn open_erf(
        &self,
        id: ProviderId,
        kind: ProviderKind,
        path: &Path,
    ) -> Result<SharedProvider, ResourceError> {
        FormatsArchiveOpener.open_erf(id, kind, path)
    }

    fn open_rim(
        &self,
        id: ProviderId,
        kind: ProviderKind,
        path: &Path,
    ) -> Result<SharedProvider, ResourceError> {
        FormatsArchiveOpener.open_rim(id, kind, path)
    }

    fn open_chitin(
        &self,
        _key_path: &Path,
        _game_root: &Path,
    ) -> Result<Vec<SharedProvider>, ResourceError> {
        Ok(Vec::new())
    }
}

fn type_id(ext: &str) -> u16 {
    cotoroid_resources::ResourceType::from_extension(ext)
        .unwrap()
        .id()
}

fn erf(kind: ErfKind, items: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut e = Erf::new(kind);
    for (r, ext, d) in items {
        e.push(
            ResRef16::new(r).unwrap(),
            type_id(ext),
            d.as_bytes().to_vec(),
        );
    }
    e.to_bytes().unwrap()
}

fn rim(items: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut e = Rim::default();
    for (r, ext, d) in items {
        e.push(
            ResRef16::new(r).unwrap(),
            type_id(ext),
            d.as_bytes().to_vec(),
        );
    }
    e.to_bytes().unwrap()
}

/// The byte range of an entry inside a RIM written by [`rim`].
fn rim_range(bytes: &[u8], resref: &str, ext: &str) -> (u64, u64) {
    let idx = cotoroid_formats::rim::RimIndex::parse(bytes).unwrap();
    let e = idx
        .entries
        .iter()
        .find(|e| e.resref.to_text() == resref && e.res_type == type_id(ext))
        .unwrap();
    (u64::from(e.offset), u64::from(e.size))
}

struct Lab {
    dir: tempfile::TempDir,
}

impl Lab {
    fn new() -> Self {
        let lab = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        lab.put("chitin.key", b"");
        lab.put("dialog.tlk", b"base tlk");
        lab.put("Override/Same.2DA", b"base same");
        lab.put("Override/gone.2da", b"base gone");
        lab.put("Override/leaf.tpc", b"base tpc");
        lab.put("Override/textures/deep.2da", b"base deep");
        lab.put("StreamWaves/v/line.wav", b"base wav");
        lab.put(
            "Modules/m01.rim",
            &rim(&[("area", "are", "are0"), ("x", "dlg", "dlg0")]),
        );
        lab.put(
            "Modules/m01_s.rim",
            &rim(&[("x", "dlg", "dlg-s"), ("y", "utc", "utc0")]),
        );
        lab.put("Modules/m02.rim", &rim(&[("area", "are", "m02 area")]));
        lab.put("Modules/m03.rim", &rim(&[("area", "are", "m03 area")]));
        lab.put(
            "lips/m01_loc.mod",
            &erf(ErfKind::Mod, &[("l1", "lip", "lip0")]),
        );
        lab.put("patch.erf", &erf(ErfKind::Erf, &[("p", "2da", "patched")]));
        lab
    }

    fn base(&self) -> PathBuf {
        self.dir.path().join("base")
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let p = self.base().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    fn outside(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.dir.path().join("extract").join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p.to_string_lossy().replace('\\', "/")
    }

    fn blob(&self, bytes: &[u8]) -> Content {
        use sha2::Digest;
        let sha: String = sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let path = cotoroid_resources::overlay::blob_path(
            &cotoroid_resources::overlay::blobs_dir(&self.cache()),
            &sha,
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        Content {
            source: Source::Blob {
                sha256: sha.clone(),
            },
            offset: 0,
            len: bytes.len() as u64,
            sha256: Some(sha),
        }
    }

    fn profile(&self, id: ProfileId) -> ContentProfile {
        ContentProfile {
            id,
            install_root: self.base(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: (id == ProfileId::K1Modded)
                .then(|| ModSet::applied(&self.cache(), &self.base())),
        }
    }

    /// Writes `files` as the applied set's index and names it in `APPLIED`.
    fn apply(&self, files: Vec<(&str, Node)>) {
        let index = OverlayIndex {
            version: INDEX_VERSION,
            fingerprint: FP.into(),
            base_root: self.base().to_string_lossy().replace('\\', "/"),
            base_digest: "stat:test".into(),
            files: files.into_iter().map(|(p, n)| (p.to_owned(), n)).collect(),
        };
        let dir = index_dir(&self.cache(), FP);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("index.json"),
            serde_json::to_vec_pretty(&index).unwrap(),
        )
        .unwrap();
        write_applied(&self.cache(), FP).unwrap();
    }

    fn manager(&self, id: ProfileId) -> ResourceManager {
        let (builder, _) = LayerStackBuilder::from_profile(
            &self.profile(id),
            StackOptions::default(),
            Some(Arc::new(NoChitin)),
        )
        .unwrap();
        builder.build().unwrap()
    }
}

fn key(s: &str) -> ResourceKey {
    ResourceKey::parse(s).unwrap()
}

fn text(m: &ResourceManager, name: &str) -> Option<String> {
    m.resolve(&key(name))
        .unwrap()
        .map(|r| String::from_utf8(r.bytes).unwrap())
}

fn trace_ids(m: &ResourceManager, name: &str) -> Vec<String> {
    m.trace(&key(name))
        .unwrap()
        .into_iter()
        .map(|c| c.provider.to_string())
        .collect()
}

/// Every key any provider of `m` holds.
fn all_keys(m: &ResourceManager) -> Vec<ResourceKey> {
    let mut keys = std::collections::BTreeSet::new();
    for p in m.providers() {
        keys.extend(p.keys().unwrap());
    }
    keys.into_iter().collect()
}

fn file(content: Content) -> Node {
    Node::File { content }
}

#[test]
fn an_empty_overlay_traces_exactly_like_the_base_install() {
    let lab = Lab::new();
    lab.apply(Vec::new());
    let mut vanilla = lab.manager(ProfileId::K1Vanilla);
    let mut modded = lab.manager(ProfileId::K1Modded);
    let m01 = ResRef::new("m01").unwrap();
    vanilla.set_module_by_name(Some(&m01)).unwrap();
    modded.set_module_by_name(Some(&m01)).unwrap();
    assert_eq!(
        vanilla.module_names().unwrap(),
        modded.module_names().unwrap()
    );
    let keys = all_keys(&vanilla);
    assert_eq!(keys, all_keys(&modded));
    assert!(keys.len() >= 10, "{keys:?}");
    for k in keys {
        assert_eq!(vanilla.trace(&k).unwrap(), modded.trace(&k).unwrap(), "{k}");
        assert_eq!(
            vanilla.resolve(&k).unwrap().map(|r| r.bytes),
            modded.resolve(&k).unwrap().map(|r| r.bytes),
            "{k}"
        );
    }
}

#[test]
fn overlay_override_files_join_layer_one_and_deletions_drop_base_files() {
    let lab = Lab::new();
    let tga = lab.blob(b"mod tga");
    let same = lab.blob(b"mod same");
    let ignored = lab.blob(b"ignored");
    let deep = lab.outside("deep.2da", b"mod deep");
    lab.apply(vec![
        // Another subfolder is ignored, as the game ignores it (O2).
        ("override/sub/ignored.2da", file(ignored)),
        ("override/leaf.tga", file(tga)),
        // A shadow drop: the earlier `.tpc` is gone (ADR-0054 decision 9).
        ("override/leaf.tpc", Node::Deleted),
        ("override/same.2da", file(same)),
        ("override/gone.2da", Node::Deleted),
        (
            "override/textures/deep.2da",
            file(Content {
                source: Source::External { path: deep },
                offset: 0,
                len: 8,
                sha256: None,
            }),
        ),
    ]);
    let m = lab.manager(ProfileId::K1Modded);
    assert_eq!(text(&m, "same.2da").as_deref(), Some("mod same"));
    assert_eq!(text(&m, "gone.2da"), None);
    assert_eq!(text(&m, "deep.2da").as_deref(), Some("mod deep"));
    assert_eq!(text(&m, "ignored.2da"), None);
    assert_eq!(trace_ids(&m, "same.2da"), ["override"]);
    let override_layer = m.layer(ProviderKind::Override);
    assert_eq!(
        override_layer[0].locations(&key("same.2da")),
        ["same.2da"],
        "an overlay file replaces the base file of the same path"
    );
    // The texture: only the later mod's `.tga` is left.
    let tex = m
        .open_texture(&ResRef::new("leaf").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(tex.bytes, b"mod tga");
    let vanilla = lab.manager(ProfileId::K1Vanilla);
    let tex = vanilla
        .open_texture(&ResRef::new("leaf").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(tex.bytes, b"base tpc", "the base install is untouched");
}

#[test]
fn an_overlay_mod_takes_part_in_the_mod_versus_rim_rule() {
    let lab = Lab::new();
    let base_rim = rim(&[("area", "are", "are0"), ("x", "dlg", "dlg0")]);
    let (off, len) = rim_range(&base_rim, "area", "are");
    let patched = lab.blob(b"patched dlg");
    let whole_mod = lab.outside(
        "m02.mod",
        &erf(ErfKind::Mod, &[("area", "are", "m02 mod area")]),
    );
    let whole_len = fs::metadata(&whole_mod).unwrap().len();
    let mut capsule = CapsuleNode::empty(CapsuleKind::Mod);
    capsule.entries.push(CapsuleEntry {
        resref: "area".into(),
        res_type: type_id("are"),
        content: Content {
            source: Source::Base {
                path: "modules/m01.rim".into(),
            },
            offset: off,
            len,
            sha256: None,
        },
    });
    capsule.set("x", type_id("dlg"), patched);
    lab.apply(vec![
        // m01: a capsule node built from the RIMs and patched.
        ("modules/m01.mod", Node::Capsule { capsule }),
        // m02: a whole `.mod` installed from a mod's files.
        (
            "modules/m02.mod",
            file(Content {
                source: Source::External { path: whole_mod },
                offset: 0,
                len: whole_len,
                sha256: None,
            }),
        ),
        // m03: deleted outright.
        ("modules/m03.rim", Node::Deleted),
    ]);
    let mut m = lab.manager(ProfileId::K1Modded);
    let names: Vec<String> = m
        .module_names()
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(names, ["m01", "m02"]);

    m.set_module_by_name(Some(&ResRef::new("m01").unwrap()))
        .unwrap();
    let ids: Vec<String> = m
        .layer(ProviderKind::ModuleCapsule)
        .iter()
        .map(|p| p.id().to_string())
        .collect();
    assert_eq!(ids, ["module:m01.mod"], "the .mod replaces the RIM pair");
    assert_eq!(text(&m, "x.dlg").as_deref(), Some("patched dlg"));
    assert_eq!(
        text(&m, "area.are").as_deref(),
        Some("are0"),
        "read in place"
    );
    assert_eq!(text(&m, "y.utc"), None, "not in the .mod");
    let t = m.trace(&key("area.are")).unwrap();
    assert_eq!(t[0].provider.as_str(), "module:m01.mod");
    assert!(t[0].locations[0].contains("base modules/m01.rim"), "{t:?}");
    // The module lips stay as installed.
    assert_eq!(trace_ids(&m, "l1.lip"), ["lips:m01_loc.mod"]);

    m.set_module_by_name(Some(&ResRef::new("m02").unwrap()))
        .unwrap();
    assert_eq!(text(&m, "area.are").as_deref(), Some("m02 mod area"));
    assert_eq!(trace_ids(&m, "area.are"), ["module:m02.mod"]);

    assert!(matches!(
        m.set_module_by_name(Some(&ResRef::new("m03").unwrap())),
        Err(ResourceError::ModuleNotFound(_))
    ));

    // Vanilla still reads the RIM pair.
    let mut v = lab.manager(ProfileId::K1Vanilla);
    v.set_module_by_name(Some(&ResRef::new("m01").unwrap()))
        .unwrap();
    assert_eq!(text(&v, "x.dlg").as_deref(), Some("dlg-s"));
}

#[test]
fn overlay_streams_join_layer_seven_even_without_a_base_folder() {
    let lab = Lab::new();
    let music = lab.blob(b"mod music");
    let wav = lab.blob(b"mod wav");
    lab.apply(vec![
        ("streammusic/mus_x.wav", file(music)),
        ("streamwaves/v/line.wav", file(wav)),
    ]);
    let m = lab.manager(ProfileId::K1Modded);
    assert_eq!(trace_ids(&m, "mus_x.wav"), ["stream:streammusic"]);
    assert_eq!(text(&m, "mus_x.wav").as_deref(), Some("mod music"));
    assert_eq!(text(&m, "line.wav").as_deref(), Some("mod wav"));
    let v = lab.manager(ProfileId::K1Vanilla);
    assert!(trace_ids(&v, "mus_x.wav").is_empty());
}

#[test]
fn a_range_inside_a_big_file_is_read_alone() {
    let lab = Lab::new();
    // A "large" mod file: the overlay reads one range of it.
    let mut big = vec![b'.'; 1 << 20];
    big[700_000..700_005].copy_from_slice(b"RANGE");
    let path = lab.outside("big.bin", &big);
    lab.apply(vec![(
        "override/r.2da",
        file(Content {
            source: Source::External { path },
            offset: 700_000,
            len: 5,
            sha256: None,
        }),
    )]);
    let m = lab.manager(ProfileId::K1Modded);
    assert_eq!(text(&m, "r.2da").as_deref(), Some("RANGE"));
    let p = &m.layer(ProviderKind::Override)[0];
    assert_eq!(p.size(&key("r.2da")).unwrap(), Some(5));
    assert_eq!(p.fs_path(&key("r.2da")), None, "not a whole file");
    assert!(
        p.fs_path(&key("deep.2da")).is_some(),
        "base files keep theirs"
    );
}

#[test]
fn the_talk_table_is_read_through_the_overlay() {
    let lab = Lab::new();
    assert_eq!(
        lab.profile(ProfileId::K1Vanilla)
            .talk_table_bytes()
            .unwrap(),
        Some(b"base tlk".to_vec())
    );
    let tlk = lab.blob(b"mod tlk");
    lab.apply(vec![("dialog.tlk", file(tlk))]);
    assert_eq!(
        lab.profile(ProfileId::K1Modded).talk_table_bytes().unwrap(),
        Some(b"mod tlk".to_vec())
    );
    assert_eq!(
        lab.profile(ProfileId::K1Vanilla)
            .talk_table_bytes()
            .unwrap(),
        Some(b"base tlk".to_vec())
    );
    // An overlay without the TLK reads the base one.
    lab.apply(Vec::new());
    assert_eq!(
        lab.profile(ProfileId::K1Modded).talk_table_bytes().unwrap(),
        Some(b"base tlk".to_vec())
    );
    lab.apply(vec![("dialog.tlk", Node::Deleted)]);
    assert_eq!(
        lab.profile(ProfileId::K1Modded).talk_table_bytes().unwrap(),
        None
    );
}

#[test]
fn modded_without_an_applied_set_names_the_apply_command() {
    let lab = Lab::new();
    let err = LayerStackBuilder::from_profile(
        &lab.profile(ProfileId::K1Modded),
        StackOptions::default(),
        Some(Arc::new(NoChitin)),
    )
    .unwrap_err();
    assert!(matches!(err, ResourceError::ModSet(_)), "{err}");
    assert!(err.to_string().contains("cotoroid mods apply"), "{err}");
    let mut bare = lab.profile(ProfileId::K1Modded);
    bare.mod_set = None;
    let err = ResourceManager::open_profile(&bare, StackOptions::default()).unwrap_err();
    assert!(err.to_string().contains("cotoroid mods apply"), "{err}");
    assert!(bare.talk_table_bytes().is_err());
    // An unreadable index is an error too, never a silent vanilla.
    lab.apply(Vec::new());
    fs::write(index_dir(&lab.cache(), FP).join("index.json"), b"{nope").unwrap();
    let err = LayerStackBuilder::from_profile(
        &lab.profile(ProfileId::K1Modded),
        StackOptions::default(),
        Some(Arc::new(NoChitin)),
    )
    .unwrap_err();
    assert!(err.to_string().contains("malformed"), "{err}");
}

#[test]
fn overlay_patch_erf_and_unread_paths() {
    let lab = Lab::new();
    let patch = lab.outside(
        "patch.erf",
        &erf(ErfKind::Erf, &[("p", "2da", "mod patch")]),
    );
    let len = fs::metadata(&patch).unwrap().len();
    let readme = lab.blob(b"read me");
    lab.apply(vec![
        (
            "patch.erf",
            file(Content {
                source: Source::External { path: patch },
                offset: 0,
                len,
                sha256: None,
            }),
        ),
        ("readme.txt", file(readme)),
    ]);
    let (builder, report) = LayerStackBuilder::from_profile(
        &lab.profile(ProfileId::K1Modded),
        StackOptions::default(),
        Some(Arc::new(NoChitin)),
    )
    .unwrap();
    let m = builder.build().unwrap();
    assert_eq!(text(&m, "p.2da").as_deref(), Some("mod patch"));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::OverlayUnread && d.detail.contains("readme.txt")),
        "{report:?}"
    );

    // The key and the BIFs are never taken from the overlay.
    let key_blob = lab.blob(b"key");
    lab.apply(vec![("chitin.key", file(key_blob))]);
    let err = LayerStackBuilder::from_profile(
        &lab.profile(ProfileId::K1Modded),
        StackOptions::default(),
        Some(Arc::new(NoChitin)),
    )
    .unwrap_err();
    assert!(err.to_string().contains("chitin.key"), "{err}");
}
