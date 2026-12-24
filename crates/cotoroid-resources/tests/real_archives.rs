// SPDX-License-Identifier: GPL-3.0-or-later

//! Deciding tests that need real archive bytes (`specs/resources.md` sections
//! 7.2 and 10): the real [`FormatsArchiveOpener`] over synthetic KEY, BIF, ERF,
//! MOD and RIM files written with the `cotoroid-formats` writers into tempdirs.
//!
//! All content is synthetic marker bytes.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_resources::{
    ContentProfile, DiagnosticCode, ProfileId, ProviderKind, ResRef, ResourceError, ResourceKey,
    ResourceManager, ResourceProvider, ResourceType, StackOptions, TextureQuality,
};

// ---------------------------------------------------------------- helpers --

fn key(s: &str) -> ResourceKey {
    ResourceKey::parse(s).unwrap()
}

fn rr(s: &str) -> ResRef {
    ResRef::new(s).unwrap()
}

fn split(name_ext: &str) -> (ResRef16, u16) {
    let (stem, ext) = name_ext.rsplit_once('.').unwrap();
    (
        ResRef16::new(stem).unwrap(),
        ResourceType::from_extension(ext).unwrap().id(),
    )
}

fn erf_bytes(kind: ErfKind, entries: &[(&str, &str)]) -> Vec<u8> {
    let mut erf = Erf::new(kind);
    for (name, payload) in entries {
        let (resref, type_id) = split(name);
        erf.push(resref, type_id, payload.as_bytes().to_vec());
    }
    erf.to_bytes().unwrap()
}

fn rim_bytes(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut rim = Rim::default();
    for (name, payload) in entries {
        let (resref, type_id) = split(name);
        rim.push(resref, type_id, payload.as_bytes().to_vec());
    }
    rim.to_bytes().unwrap()
}

/// One BIF of a synthetic chitin set.
struct BifSpec<'a> {
    /// The path as the KEY stores it (backslashes, any case).
    key_name: &'a str,
    /// Where the file is written, relative to the game root.
    disk: &'a str,
    /// `(name.ext, payload)` rows; the BIF row type is the extension's id.
    rows: Vec<(&'a str, &'a str)>,
}

/// A fake game root in a tempdir.
struct Install {
    dir: tempfile::TempDir,
}

impl Install {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn put(&self, rel: &str, bytes: &[u8]) -> &Self {
        let p = self.path(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
        self
    }

    fn put_erf(&self, rel: &str, kind: ErfKind, entries: &[(&str, &str)]) -> &Self {
        self.put(rel, &erf_bytes(kind, entries))
    }

    fn put_rim(&self, rel: &str, entries: &[(&str, &str)]) -> &Self {
        self.put(rel, &rim_bytes(entries))
    }

    /// Writes `chitin.key` and the BIFs. `keys` lists `(bif, row, key name.ext)`
    /// in KEY order; `None` derives one key per row in BIF/row order. The KEY
    /// type is the extension of the key name.
    fn put_chitin(&self, bifs: &[BifSpec<'_>], keys: Option<&[(usize, usize, &str)]>) -> &Self {
        let derived: Vec<(usize, usize, &str)> = bifs
            .iter()
            .enumerate()
            .flat_map(|(b, spec)| {
                spec.rows
                    .iter()
                    .enumerate()
                    .map(move |(r, (name, _))| (b, r, *name))
            })
            .collect();
        let keys = keys.unwrap_or(&derived);
        let mut key_file = KeyFile {
            build_year: 103,
            build_day: 1,
            ..KeyFile::default()
        };
        for (i, spec) in bifs.iter().enumerate() {
            let bif = Bif {
                resources: spec
                    .rows
                    .iter()
                    .map(|(name, payload)| BifResource {
                        res_type: u32::from(split(name).1),
                        data: payload.as_bytes().to_vec(),
                    })
                    .collect(),
            };
            let bytes = bif.to_bytes_as(u32::try_from(i).unwrap()).unwrap();
            key_file.bifs.push(KeyBifEntry {
                file_size: u32::try_from(bytes.len()).unwrap(),
                name: spec.key_name.to_owned(),
                drives: 1,
            });
            self.put(spec.disk, &bytes);
        }
        for (bif, row, name) in keys {
            let (resref, res_type) = split(name);
            key_file.resources.push(KeyEntry {
                resref,
                res_type,
                resource_id: KeyEntry::make_id(
                    u32::try_from(*bif).unwrap(),
                    u32::try_from(*row).unwrap(),
                ),
            });
        }
        self.put("chitin.key", &key_file.to_bytes().unwrap())
    }

    fn profile(&self, id: ProfileId) -> ContentProfile {
        ContentProfile {
            id,
            install_root: self.dir.path().to_path_buf(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        }
    }

    fn try_open(&self, options: StackOptions) -> Result<ResourceManager, ResourceError> {
        ResourceManager::open_profile(&self.profile(ProfileId::K1Vanilla), options)
            .map(|(manager, _)| manager)
    }

    fn open(&self) -> ResourceManager {
        self.try_open(StackOptions::default()).unwrap()
    }
}

fn text(m: &ResourceManager, name: &str) -> Option<String> {
    m.resolve(&key(name))
        .unwrap()
        .map(|r| String::from_utf8(r.bytes).unwrap())
}

fn trace_ids(m: &ResourceManager, name: &str) -> Vec<String> {
    m.trace(&key(name))
        .unwrap()
        .iter()
        .map(|c| c.provider.to_string())
        .collect()
}

fn chitin_provider<'a>(m: &'a ResourceManager, id: &str) -> &'a dyn ResourceProvider {
    m.layer(ProviderKind::Chitin)
        .iter()
        .find(|p| p.id().as_str() == id)
        .unwrap_or_else(|| panic!("no chitin provider {id}"))
        .as_ref()
}

fn one_bif<'a>(rows: Vec<(&'a str, &'a str)>) -> Vec<BifSpec<'a>> {
    vec![BifSpec {
        key_name: "data\\a.bif",
        disk: "data/a.bif",
        rows,
    }]
}

// ------------------------------------------------------------ KEY and BIF --

#[test]
fn chitin_resolves_through_key_and_bif_by_range() {
    let i = Install::new();
    i.put_chitin(
        &one_bif(vec![
            ("one.2da", "ONE"),
            ("two.utc", "TWO"),
            ("three.wav", "THREE"),
        ]),
        None,
    );
    let m = i.open();
    assert_eq!(text(&m, "one.2da").as_deref(), Some("ONE"));
    assert_eq!(text(&m, "two.utc").as_deref(), Some("TWO"));
    assert_eq!(text(&m, "three.wav").as_deref(), Some("THREE"));
    assert_eq!(text(&m, "four.2da"), None);
    let r = m.resolve(&key("two.utc")).unwrap().unwrap();
    assert_eq!(r.provider.as_str(), "chitin:data/a.bif");
    assert_eq!(r.kind, ProviderKind::Chitin);
    assert_eq!(m.lookup(&key("two.utc")).unwrap().unwrap().size, 3);
}

#[test]
fn key_duplicate_across_bifs_last_wins() {
    let i = Install::new();
    i.put_chitin(
        &[
            BifSpec {
                key_name: "data\\a.bif",
                disk: "data/a.bif",
                rows: vec![("x.2da", "FROM_A")],
            },
            BifSpec {
                key_name: "data\\b.bif",
                disk: "data/b.bif",
                rows: vec![("x.2da", "FROM_B")],
            },
        ],
        None,
    );
    let m = i.open();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("FROM_B"));
    assert_eq!(
        trace_ids(&m, "x.2da"),
        ["chitin:data/b.bif", "chitin:data/a.bif"]
    );
}

#[test]
fn key_duplicate_across_bifs_follows_bif_index_not_key_table_order() {
    // The key table lists the BIF 1 entry first and the BIF 0 entry last. The
    // spec orders by BIF index first (RL11), so BIF 1 still wins.
    let i = Install::new();
    i.put_chitin(
        &[
            BifSpec {
                key_name: "data\\a.bif",
                disk: "data/a.bif",
                rows: vec![("x.2da", "FROM_A")],
            },
            BifSpec {
                key_name: "data\\b.bif",
                disk: "data/b.bif",
                rows: vec![("x.2da", "FROM_B")],
            },
        ],
        Some(&[(1, 0, "x.2da"), (0, 0, "x.2da")]),
    );
    let m = i.open();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("FROM_B"));
}

#[test]
fn key_duplicate_within_bif_last_key_entry_wins() {
    // One BIF with two rows; the key table names `x.2da` twice. The last key
    // entry wins, whichever row it points at.
    let i = Install::new();
    i.put_chitin(&one_bif(vec![("x.2da", "ROW0"), ("x.2da", "ROW1")]), None);
    assert_eq!(text(&i.open(), "x.2da").as_deref(), Some("ROW1"));

    let j = Install::new();
    j.put_chitin(
        &one_bif(vec![("x.2da", "ROW0"), ("x.2da", "ROW1")]),
        Some(&[(0, 1, "x.2da"), (0, 0, "x.2da")]),
    );
    assert_eq!(text(&j.open(), "x.2da").as_deref(), Some("ROW0"));
}

#[test]
fn key_type_disagreeing_with_bif_trusts_bif() {
    // The KEY says the entry is a 2da; the BIF row says utc. The BIF wins
    // (xoreos `BIFFile::mergeKEY`), and the provider records a note.
    let i = Install::new();
    i.put_chitin(
        &one_bif(vec![("x.utc", "PAYLOAD")]),
        Some(&[(0, 0, "x.2da")]),
    );
    let m = i.open();
    assert_eq!(text(&m, "x.utc").as_deref(), Some("PAYLOAD"));
    assert_eq!(text(&m, "x.2da"), None);
    let p = chitin_provider(&m, "chitin:data/a.bif");
    assert_eq!(
        p.diagnostics()
            .iter()
            .filter(|d| d.code == DiagnosticCode::KeyTypeMismatch)
            .count(),
        1
    );
}

#[test]
fn key_names_missing_bif_is_an_error() {
    let i = Install::new();
    i.put_chitin(
        &[
            BifSpec {
                key_name: "data\\a.bif",
                disk: "data/a.bif",
                rows: vec![("x.2da", "A")],
            },
            BifSpec {
                key_name: "data\\gone.bif",
                disk: "data/gone.bif",
                rows: vec![("y.2da", "G")],
            },
        ],
        None,
    );
    fs::remove_file(i.path("data/gone.bif")).unwrap();
    let err = i.try_open(StackOptions::default()).unwrap_err();
    assert!(
        matches!(err, ResourceError::MissingRequired(ref what) if what.contains("gone.bif")),
        "{err}"
    );
}

#[test]
fn bifs_not_named_by_key_are_ignored() {
    // `data/extra.bif` is not named by the KEY: it is never opened, so even
    // garbage in it is not an error and its contents are not served.
    let i = Install::new();
    i.put_chitin(&one_bif(vec![("x.2da", "A")]), None);
    i.put("data/extra.bif", b"this is not a BIF at all");
    let m = i.open();
    assert_eq!(m.layer(ProviderKind::Chitin).len(), 1);
    assert_eq!(text(&m, "x.2da").as_deref(), Some("A"));
}

#[test]
fn bif_path_backslashes_and_case_resolve() {
    // The KEY stores `DATA\Sub\Models.BIF`; the disk spells it `Data/sub/MODELS.bif`.
    let i = Install::new();
    i.put_chitin(
        &[BifSpec {
            key_name: "DATA\\Sub\\Models.BIF",
            disk: "Data/sub/MODELS.bif",
            rows: vec![("x.2da", "A")],
        }],
        None,
    );
    let m = i.open();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("A"));
    // The provider id is the normalised, lowercased KEY path.
    assert_eq!(
        trace_ids(&m, "x.2da"),
        ["chitin:data/sub/models.bif".to_owned()]
    );
}

#[test]
fn bif_path_cannot_leave_the_game_root() {
    let i = Install::new();
    i.put("outside.bif", b"");
    i.put_chitin(
        &[BifSpec {
            key_name: "data\\..\\outside.bif",
            disk: "data/a.bif",
            rows: vec![("x.2da", "A")],
        }],
        None,
    );
    let err = i.try_open(StackOptions::default()).unwrap_err();
    assert!(matches!(err, ResourceError::MissingRequired(_)), "{err}");
}

#[test]
fn key_entry_pointing_nowhere_is_an_error() {
    for bad in [(3, 0), (0, 9)] {
        let i = Install::new();
        i.put_chitin(
            &one_bif(vec![("x.2da", "A")]),
            Some(&[(bad.0, bad.1, "x.2da")]),
        );
        let err = i.try_open(StackOptions::default()).unwrap_err();
        assert!(matches!(err, ResourceError::Container { .. }), "{err}");
    }
}

#[test]
fn missing_chitin_key_is_an_error_and_corrupt_containers_are_not_panics() {
    let i = Install::new();
    i.put("Override/a.2da", b"x");
    let err = i.try_open(StackOptions::default()).unwrap_err();
    assert!(matches!(err, ResourceError::MissingRequired(_)), "{err}");

    // A corrupt chitin.key, patch.erf and a truncated BIF.
    let i = Install::new();
    i.put("chitin.key", b"KEY V1  garbage");
    assert!(matches!(
        i.try_open(StackOptions::default()).unwrap_err(),
        ResourceError::Container { .. }
    ));
    let i = Install::new();
    i.put_chitin(&[], None);
    i.put("patch.erf", b"ERF V1.0 but truncated");
    assert!(matches!(
        i.try_open(StackOptions::default()).unwrap_err(),
        ResourceError::Container { .. }
    ));
    let i = Install::new();
    i.put_chitin(&one_bif(vec![("x.2da", "0123456789")]), None);
    let bytes = fs::read(i.path("data/a.bif")).unwrap();
    fs::write(i.path("data/a.bif"), &bytes[..bytes.len() - 4]).unwrap();
    assert!(matches!(
        i.try_open(StackOptions::default()).unwrap_err(),
        ResourceError::Container { .. }
    ));
}

#[test]
fn unknown_type_ids_survive_the_real_archives() {
    let i = Install::new();
    let mut erf = Erf::new(ErfKind::Erf);
    erf.push(ResRef16::new("odd").unwrap(), 60000, b"ODD".to_vec());
    i.put("patch.erf", &erf.to_bytes().unwrap());
    i.put_chitin(&[], None);
    let m = i.open();
    let k = ResourceKey::new(rr("odd"), ResourceType::from_id(60000));
    assert_eq!(m.resolve(&k).unwrap().unwrap().bytes, b"ODD");
    assert_eq!(k.to_string(), "odd.#60000");
}

// ------------------------------------------------------------- ERF and RIM --

#[test]
fn capsule_duplicate_key_last_wins() {
    let i = Install::new();
    i.put_erf(
        "patch.erf",
        ErfKind::Erf,
        &[("x.2da", "FIRST"), ("x.2da", "SECOND")],
    );
    i.put_rim(
        "rims/global.rim",
        &[("y.2da", "FIRST"), ("y.2da", "SECOND")],
    );
    i.put_chitin(&[], None);
    let m = i.open();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("SECOND"));
    assert_eq!(text(&m, "y.2da").as_deref(), Some("SECOND"));
}

#[test]
fn archive_names_are_lowercased_and_matched_case_insensitively() {
    // The writers lowercase through `ResRef16`; looking up with any case works.
    let i = Install::new();
    i.put_erf("patch.erf", ErfKind::Erf, &[("MiXeD_Name.2DA", "P")]);
    i.put_chitin(&[], None);
    let m = i.open();
    assert_eq!(text(&m, "mixed_name.2da").as_deref(), Some("P"));
    assert_eq!(text(&m, "MIXED_NAME.2DA").as_deref(), Some("P"));
}

#[test]
fn module_mod_replaces_rim_pair_with_real_archives() {
    let i = Install::new();
    i.put_chitin(&[], None);
    i.put_rim(
        "modules/m01.rim",
        &[("a.utc", "RIM"), ("b.utc", "RIM"), ("id.ifo", "RIM")],
    );
    i.put_rim(
        "modules/m01_s.rim",
        &[("c.ncs", "S_RIM"), ("a.utc", "S_RIM")],
    );
    i.put_erf("modules/m01.mod", ErfKind::Mod, &[("a.utc", "MOD")]);
    let mut m = i.open();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "a.utc").as_deref(), Some("MOD"));
    assert_eq!(text(&m, "b.utc"), None);
    assert_eq!(text(&m, "c.ncs"), None);
    assert_eq!(text(&m, "id.ifo"), None);
    assert_eq!(trace_ids(&m, "a.utc"), ["module:m01.mod"]);

    // Remove the .mod: the pair is used, `_s.rim` above `.rim` (O11).
    fs::remove_file(i.path("modules/m01.mod")).unwrap();
    let mut m = i.open();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "a.utc").as_deref(), Some("S_RIM"));
    assert_eq!(text(&m, "b.utc").as_deref(), Some("RIM"));
    assert_eq!(text(&m, "c.ncs").as_deref(), Some("S_RIM"));
    assert_eq!(
        trace_ids(&m, "a.utc"),
        ["module:m01_s.rim", "module:m01.rim"]
    );
}

#[test]
fn module_switch_and_texture_quality_switch_with_real_archives() {
    let i = Install::new();
    i.put_chitin(&[], None);
    i.put_rim("modules/m01.rim", &[("one.utc", "1")]);
    i.put_rim("modules/m02.rim", &[("two.utc", "2")]);
    i.put_erf(
        "TexturePacks/swpc_tex_tpa.erf",
        ErfKind::Erf,
        &[("a.tpc", "A")],
    );
    i.put_erf(
        "TexturePacks/swpc_tex_tpb.erf",
        ErfKind::Erf,
        &[("b.tpc", "B")],
    );
    i.put_erf(
        "TexturePacks/swpc_tex_gui.erf",
        ErfKind::Erf,
        &[("g.tpc", "G")],
    );
    let mut m = i.open();
    assert_eq!(
        m.module_names().unwrap(),
        [rr("m01"), rr("m02")],
        "module names come from the modules directory"
    );
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "one.utc").as_deref(), Some("1"));
    m.set_module_by_name(Some(&rr("m02"))).unwrap();
    assert_eq!(text(&m, "one.utc"), None);
    assert_eq!(text(&m, "two.utc").as_deref(), Some("2"));
    assert!(matches!(
        m.set_module_by_name(Some(&rr("nope"))).unwrap_err(),
        ResourceError::ModuleNotFound(_)
    ));
    // The failed switch changed nothing.
    assert_eq!(text(&m, "two.utc").as_deref(), Some("2"));

    assert_eq!(text(&m, "a.tpc").as_deref(), Some("A"));
    assert_eq!(text(&m, "b.tpc"), None);
    m.set_texture_quality_level(TextureQuality::Medium).unwrap();
    assert_eq!(text(&m, "a.tpc"), None);
    assert_eq!(text(&m, "b.tpc").as_deref(), Some("B"));
    assert_eq!(text(&m, "g.tpc").as_deref(), Some("G"));
    assert_eq!(text(&m, "two.utc").as_deref(), Some("2"));
}

// ------------------------------------------ end-to-end synthetic install --

/// The provider id of each layer, highest first, as it appears in the fixture
/// below (layer 10 has two BIFs; its first member is `b.bif`, the higher
/// index).
const CHAIN: [&str; 10] = [
    "override",
    "module:m01.mod",
    "lips:m01_loc.mod",
    "lips:localization.mod",
    "patch.erf",
    "texturepack:swpc_tex_tpa.erf",
    "stream:streamwaves",
    "texturepack:swpc_tex_gui.erf",
    "rims:global.rim",
    "chitin:data/b.bif",
];

fn refs(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}

/// `r1.wav ..= r{layer}.wav`, each carrying the id of `owner` as payload.
fn entries_for(layer: usize, owner: &str) -> Vec<(String, String)> {
    (1..=layer)
        .map(|n| (format!("r{n}.wav"), owner.to_owned()))
        .collect()
}

/// Builds an install in which resource `rN.wav` (N = 1..=10) exists in layer N
/// and in every layer below it, each copy carrying the id of its own layer as
/// payload. Directory and file names are deliberately mixed-case, and the KEY
/// uses backslashes. The module also has an `m01.rim` / `m01_s.rim` pair whose
/// resources must never be visible because `m01.mod` exists.
fn e2e_install() -> Install {
    let i = Install::new();
    // 1 Override: one loose file with an upper-case name.
    i.put("Override/R1.WAV", CHAIN[0].as_bytes());
    // 2 module .mod (and decoy RIMs).
    i.put_erf(
        "Modules/M01.mod",
        ErfKind::Mod,
        &refs(&entries_for(2, CHAIN[1])),
    );
    i.put_rim(
        "Modules/M01.rim",
        &[("rim_only.wav", "decoy"), ("r2.wav", "decoy")],
    );
    i.put_rim("Modules/M01_S.rim", &[("rim_s_only.wav", "decoy")]);
    // 3 module lips, 4 global lips, 5 patch, 6 quality pack, 8 GUI pack.
    i.put_erf(
        "Lips/M01_loc.mod",
        ErfKind::Mod,
        &refs(&entries_for(3, CHAIN[2])),
    );
    i.put_erf(
        "Lips/localization.mod",
        ErfKind::Mod,
        &refs(&entries_for(4, CHAIN[3])),
    );
    i.put_erf("PATCH.ERF", ErfKind::Erf, &refs(&entries_for(5, CHAIN[4])));
    i.put_erf(
        "TexturePacks/swpc_tex_tpa.erf",
        ErfKind::Erf,
        &refs(&entries_for(6, CHAIN[5])),
    );
    i.put_erf(
        "TexturePacks/swpc_tex_tpb.erf",
        ErfKind::Erf,
        &[("tpb_only.wav", "decoy")],
    );
    i.put_erf(
        "TexturePacks/swpc_tex_gui.erf",
        ErfKind::Erf,
        &refs(&entries_for(8, CHAIN[7])),
    );
    // 7 loose streams, in a mixed-case subfolder; r1..r7.
    for n in 1..=7 {
        i.put(&format!("StreamWaves/Sub/R{n}.wav"), CHAIN[6].as_bytes());
    }
    // 9 global rims.
    i.put_rim("Rims/global.rim", &refs(&entries_for(9, CHAIN[8])));
    // 10 chitin: two BIFs, each with r1..=r10; the higher BIF index wins.
    let a = entries_for(10, "chitin:data/a.bif");
    let b = entries_for(10, CHAIN[9]);
    i.put_chitin(
        &[
            BifSpec {
                key_name: "data\\a.bif",
                disk: "Data/A.BIF",
                rows: refs(&a),
            },
            BifSpec {
                key_name: "DATA\\B.bif",
                disk: "data/b.bif",
                rows: refs(&b),
            },
        ],
        None,
    );
    i
}

#[test]
fn full_precedence_chain_through_the_real_opener() {
    let i = e2e_install();
    let (mut m, report) =
        ResourceManager::open_profile(&i.profile(ProfileId::K1Patched), StackOptions::default())
            .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .all(|d| d.code != DiagnosticCode::LayerSkipped),
        "{:?}",
        report.diagnostics
    );
    let notes = m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert!(
        notes.is_empty(),
        "the .mod replaces the RIM pair silently: {notes:?}"
    );

    for n in 1..=10 {
        let name = format!("r{n}.wav");
        // Every layer from N down, then the second chitin member.
        let mut expected: Vec<String> = CHAIN[n - 1..].iter().map(|s| (*s).to_owned()).collect();
        expected.push("chitin:data/a.bif".to_owned());
        assert_eq!(trace_ids(&m, &name), expected, "{name}");
        // The winner serves its own payload; everything else is shadowed.
        let resolved = m.resolve(&key(&name)).unwrap().unwrap();
        assert_eq!(resolved.provider.as_str(), CHAIN[n - 1], "{name}");
        assert_eq!(
            String::from_utf8(resolved.bytes.clone()).unwrap(),
            CHAIN[n - 1],
            "{name}"
        );
        let shadowed: Vec<String> = resolved.shadowed.iter().map(ToString::to_string).collect();
        assert_eq!(shadowed, expected[1..].to_vec(), "{name}");
    }

    // The decoy RIM pair is invisible while m01.mod exists (O3), and the
    // other quality pack was never indexed.
    assert_eq!(text(&m, "rim_only.wav"), None);
    assert_eq!(text(&m, "rim_s_only.wav"), None);
    assert_eq!(text(&m, "tpb_only.wav"), None);

    // Unloading the module removes layers 2 and 3 and nothing else.
    m.set_module_by_name(None).unwrap();
    assert_eq!(
        m.resolve(&key("r2.wav"))
            .unwrap()
            .unwrap()
            .provider
            .as_str(),
        "lips:localization.mod"
    );
    assert_eq!(
        m.resolve(&key("r1.wav"))
            .unwrap()
            .unwrap()
            .provider
            .as_str(),
        "override"
    );
}

#[test]
fn profile_changes_only_the_install_root() {
    let i = e2e_install();
    let trace_for = |id| {
        let (mut m, _) =
            ResourceManager::open_profile(&i.profile(id), StackOptions::default()).unwrap();
        m.set_module_by_name(Some(&rr("m01"))).unwrap();
        (1..=10)
            .map(|n| trace_ids(&m, &format!("r{n}.wav")))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        trace_for(ProfileId::K1Vanilla),
        trace_for(ProfileId::K1Patched)
    );
}

#[test]
fn listing_is_deterministic_across_openings() {
    let i = e2e_install();
    let counts = || {
        let (mut m, _) = ResourceManager::open_profile(
            &i.profile(ProfileId::K1Patched),
            StackOptions::default(),
        )
        .unwrap();
        m.set_module_by_name(Some(&rr("m01"))).unwrap();
        m.list_counts().unwrap()
    };
    let first = counts();
    assert_eq!(first, counts());
    // Counts are per distinct key: each BIF holds ten.
    let bif_b = first
        .iter()
        .find(|c| c.provider.as_str() == "chitin:data/b.bif")
        .unwrap();
    assert_eq!(bif_b.total, 10);
    assert_eq!(bif_b.by_type[&ResourceType::Wav], 10);
}

#[test]
fn opening_a_profile_does_not_read_entry_bytes() {
    // A BIF whose entry bytes are damaged inside the file still opens: opening
    // reads only headers and tables, and `size` never reads the data.
    let i = Install::new();
    i.put_chitin(&one_bif(vec![("x.2da", "0123456789")]), None);
    let mut bytes = fs::read(i.path("data/a.bif")).unwrap();
    let n = bytes.len();
    for b in &mut bytes[n - 10..] {
        *b = 0xFF;
    }
    fs::write(i.path("data/a.bif"), &bytes).unwrap();
    let m = i.open();
    assert_eq!(m.lookup(&key("x.2da")).unwrap().unwrap().size, 10);
}
