// SPDX-License-Identifier: GPL-3.0-or-later

//! Deciding tests for the resource precedence contract
//! (`specs/resources.md` section 7.2, ADR-0007).
//!
//! All content is synthetic: tiny marker strings. Archives are stood in for by
//! a trivial line format (`name.ext=payload`) read by [`FakeOpener`], so the
//! tests exercise the real directory scan, module selection and stack builder
//! without needing the archive readers of `cotoroid-formats`.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cotoroid_resources::{
    ArchiveOpener, ContentProfile, DiagnosticCode, DirScope, DirectoryProvider, LayerStackBuilder,
    MemoryProvider, ModuleProviders, ProfileId, ProviderId, ProviderKind, ResRef, ResRefError,
    ResourceError, ResourceKey, ResourceManager, ResourceProvider, ResourceType, SharedProvider,
    StackOptions, TextureQuality, find_entry_ci, list_dir,
};
use proptest::prelude::*;

// ---------------------------------------------------------------- helpers --

fn key(s: &str) -> ResourceKey {
    ResourceKey::parse(s).unwrap()
}

fn rr(s: &str) -> ResRef {
    ResRef::new(s).unwrap()
}

fn mem(id: &str, kind: ProviderKind, entries: &[(&str, &str)]) -> SharedProvider {
    let mut p = MemoryProvider::new(id, kind);
    for (name, payload) in entries {
        p.push(key(name), payload.as_bytes());
    }
    Arc::new(p)
}

fn stack(providers: Vec<SharedProvider>) -> ResourceManager {
    let mut b = LayerStackBuilder::new();
    for p in providers {
        b.add(p);
    }
    b.build().unwrap()
}

fn text(m: &ResourceManager, name: &str) -> Option<String> {
    m.resolve(&key(name))
        .unwrap()
        .map(|r| String::from_utf8(r.bytes).unwrap())
}

fn winner(m: &ResourceManager, name: &str) -> Option<String> {
    m.resolve(&key(name))
        .unwrap()
        .map(|r| r.provider.to_string())
}

fn shadowed(m: &ResourceManager, name: &str) -> Vec<String> {
    m.resolve(&key(name))
        .unwrap()
        .unwrap()
        .shadowed
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn trace_ids(m: &ResourceManager, name: &str) -> Vec<String> {
    m.trace(&key(name))
        .unwrap()
        .iter()
        .map(|c| c.provider.to_string())
        .collect()
}

/// Reads `name.ext=payload` lines into a [`MemoryProvider`].
fn load_fake(
    id: ProviderId,
    kind: ProviderKind,
    path: &Path,
) -> Result<SharedProvider, ResourceError> {
    let body =
        fs::read_to_string(path).map_err(|e| ResourceError::io(path.display().to_string(), e))?;
    let mut p = MemoryProvider::new(id, kind);
    for line in body.lines().filter(|l| !l.is_empty()) {
        let (name, payload) = line.split_once('=').unwrap();
        p.push(ResourceKey::parse(name)?, payload.as_bytes());
    }
    Ok(Arc::new(p))
}

#[derive(Debug)]
struct FakeOpener;

impl ArchiveOpener for FakeOpener {
    fn open_erf(
        &self,
        id: ProviderId,
        kind: ProviderKind,
        path: &Path,
    ) -> Result<SharedProvider, ResourceError> {
        load_fake(id, kind, path)
    }

    fn open_rim(
        &self,
        id: ProviderId,
        kind: ProviderKind,
        path: &Path,
    ) -> Result<SharedProvider, ResourceError> {
        load_fake(id, kind, path)
    }

    fn open_chitin(
        &self,
        _key_path: &Path,
        game_root: &Path,
    ) -> Result<Vec<SharedProvider>, ResourceError> {
        let entries = list_dir(game_root).unwrap();
        let Some(data) = find_entry_ci(&entries, "data", true) else {
            return Ok(Vec::new());
        };
        let data_dir = game_root.join(&data.name);
        let mut bifs: Vec<String> = list_dir(&data_dir)
            .unwrap()
            .into_iter()
            .filter(|e| !e.is_dir && e.name.to_lowercase().ends_with(".bif"))
            .map(|e| e.name)
            .collect();
        bifs.sort_by_key(|n| n.to_lowercase());
        bifs.iter()
            .map(|name| {
                load_fake(
                    ProviderId::new(format!("chitin:data/{}", name.to_lowercase())),
                    ProviderKind::Chitin,
                    &data_dir.join(name),
                )
            })
            .collect()
    }
}

struct Install {
    dir: tempfile::TempDir,
}

impl Install {
    /// Creates the files (relative path, text) plus an empty `chitin.key`
    /// unless the list names one.
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut install = Self { dir };
        if !files
            .iter()
            .any(|(p, _)| p.eq_ignore_ascii_case("chitin.key"))
        {
            install.put("chitin.key", "");
        }
        for (path, body) in files {
            install.put(path, body);
        }
        install
    }

    fn put(&mut self, rel: &str, body: &str) {
        let p = self.dir.path().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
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

    fn manager_with(&self, options: StackOptions) -> ResourceManager {
        self.manager_for(ProfileId::K1Vanilla, options)
    }

    fn manager_for(&self, id: ProfileId, options: StackOptions) -> ResourceManager {
        let (builder, _report) =
            LayerStackBuilder::from_profile(&self.profile(id), options, Some(Arc::new(FakeOpener)))
                .unwrap();
        builder.build().unwrap()
    }

    fn manager(&self) -> ResourceManager {
        self.manager_with(StackOptions::default())
    }
}

// ------------------------------------------------------ 1. override layer --

#[test]
fn override_beats_chitin() {
    let m = stack(vec![
        mem("chitin:a.bif", ProviderKind::Chitin, &[("x.2da", "C")]),
        mem("override", ProviderKind::Override, &[("x.2da", "O")]),
    ]);
    assert_eq!(text(&m, "x.2da").as_deref(), Some("O"));
    assert_eq!(shadowed(&m, "x.2da"), ["chitin:a.bif"]);
}

#[test]
fn override_beats_patch_erf() {
    let m = stack(vec![
        mem("patch.erf", ProviderKind::PatchErf, &[("x.2da", "P")]),
        mem("override", ProviderKind::Override, &[("x.2da", "O")]),
    ]);
    assert_eq!(text(&m, "x.2da").as_deref(), Some("O"));
    assert_eq!(shadowed(&m, "x.2da"), ["patch.erf"]);
}

#[test]
fn override_beats_texture_pack() {
    let m = stack(vec![
        mem("pack", ProviderKind::TexturePackQuality, &[("t.tpc", "P")]),
        mem("gui", ProviderKind::TexturePackGui, &[("t.tpc", "G")]),
        mem("override", ProviderKind::Override, &[("t.tpc", "O")]),
    ]);
    assert_eq!(text(&m, "t.tpc").as_deref(), Some("O"));
    assert_eq!(shadowed(&m, "t.tpc"), ["pack", "gui"]);
}

#[test]
fn override_beats_streams() {
    let m = stack(vec![
        mem(
            "stream:streamwaves",
            ProviderKind::Stream,
            &[("v.wav", "S")],
        ),
        mem("override", ProviderKind::Override, &[("v.wav", "O")]),
    ]);
    assert_eq!(text(&m, "v.wav").as_deref(), Some("O"));
}

// ------------------------------------------- 2. override vs module (O1) --

#[test]
fn override_beats_module_mod() {
    let i = Install::new(&[("Override/a.utc", "O"), ("modules/m01.mod", "a.utc=M")]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "a.utc").as_deref(), Some("O"));
    assert_eq!(shadowed(&m, "a.utc"), ["module:m01.mod"]);
}

#[test]
fn override_beats_module_rim_pair() {
    let i = Install::new(&[
        ("Override/a.utc", "O"),
        ("modules/m01.rim", "a.utc=R"),
        ("modules/m01_s.rim", "a.utc=S"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "a.utc").as_deref(), Some("O"));
    assert_eq!(
        shadowed(&m, "a.utc"),
        ["module:m01_s.rim", "module:m01.rim"]
    );
}

#[test]
fn override_beats_module_for_every_type_class() {
    let i = Install::new(&[
        ("Override/a.ifo", "O"),
        ("Override/a.are", "O"),
        ("Override/a.git", "O"),
        ("modules/m01.mod", "a.ifo=M\na.are=M\na.git=M"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    for name in ["a.ifo", "a.are", "a.git"] {
        assert_eq!(text(&m, name).as_deref(), Some("O"), "{name}");
        assert_eq!(winner(&m, name).as_deref(), Some("override"));
    }
}

#[test]
fn override_names_are_case_insensitive() {
    let i = Install::new(&[
        ("Override/FOO.2DA", "up"),
        ("Override/\u{c9}COLE.2DA", "accent"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "foo.2da").as_deref(), Some("up"));
    assert_eq!(text(&m, "FoO.2dA").as_deref(), Some("up"));
    // ASCII-only folding: the accented capital is kept as is.
    assert_eq!(text(&m, "\u{c9}cole.2da").as_deref(), Some("accent"));
    assert_eq!(text(&m, "\u{e9}cole.2da"), None);
}

// ------------------------------------------------- 4. Override subfolders --

#[test]
fn override_subfolder_file_is_ignored_unless_scope_is_recursive() {
    let i = Install::new(&[("Override/sub/x.2da", "S")]);
    // The default is the game's rule: only the top level and `textures`.
    let default = i.manager();
    assert_eq!(text(&default, "x.2da"), None);
    let recursive = i.manager_with(StackOptions {
        override_scope: Some(DirScope::Recursive),
        ..StackOptions::default()
    });
    assert_eq!(text(&recursive, "x.2da").as_deref(), Some("S"));
    let flat = i.manager_with(StackOptions {
        override_scope: Some(DirScope::TopLevel),
        ..StackOptions::default()
    });
    assert_eq!(text(&flat, "x.2da"), None);
}

#[test]
fn override_textures_folder_is_read_and_top_level_beats_it() {
    let i = Install::new(&[
        ("Override/Textures/t.2da", "T"),
        ("Override/Textures/deep/u.2da", "U"),
        ("Override/x.2da", "R"),
        ("Override/textures/x.2da", "T2"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "t.2da").as_deref(), Some("T"));
    assert_eq!(text(&m, "u.2da"), None);
    assert_eq!(text(&m, "x.2da").as_deref(), Some("R"));
}

#[test]
fn override_root_beats_textures_duplicate() {
    let i = Install::new(&[("Override/x.2da", "R"), ("Override/textures/x.2da", "S")]);
    let m = i.manager();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("R"));
    let t = m.trace(&key("x.2da")).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].locations, ["x.2da", "textures/x.2da"]);
}

#[test]
fn directory_duplicate_shallower_path_wins() {
    let dir = tempfile::tempdir().unwrap();
    for (rel, body) in [("deep/er/x.2da", "3"), ("a/x.2da", "2"), ("x.2da", "1")] {
        let p = dir.path().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    let p = DirectoryProvider::scan("override", ProviderKind::Override, dir.path(), true).unwrap();
    assert_eq!(p.read(&key("x.2da")).unwrap().unwrap(), b"1");
    assert_eq!(
        p.locations(&key("x.2da")),
        ["x.2da", "a/x.2da", "deep/er/x.2da"]
    );
    assert_eq!(
        p.diagnostics()
            .iter()
            .filter(|d| d.code == DiagnosticCode::DuplicateFile)
            .count(),
        2
    );
}

// ------------------------------------------- 5. module capsule selection --

#[test]
fn mod_replaces_rim_pair() {
    let i = Install::new(&[
        ("modules/m01.rim", "a.utc=R\nb.utc=R"),
        ("modules/m01_s.rim", "c.ncs=S"),
        ("modules/m01.mod", "a.utc=M"),
        ("data/x.bif", "b.utc=C\nc.ncs=C"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(winner(&m, "a.utc").as_deref(), Some("module:m01.mod"));
    assert_eq!(text(&m, "a.utc").as_deref(), Some("M"));
    // The pair is not consulted even for keys the .mod lacks: chitin wins.
    assert_eq!(winner(&m, "b.utc").as_deref(), Some("chitin:data/x.bif"));
    assert_eq!(winner(&m, "c.ncs").as_deref(), Some("chitin:data/x.bif"));
    assert_eq!(
        m.layer(ProviderKind::ModuleCapsule)
            .iter()
            .map(|p| p.id().to_string())
            .collect::<Vec<_>>(),
        ["module:m01.mod"]
    );
}

#[test]
fn mod_absent_uses_rim_pair() {
    let i = Install::new(&[
        ("modules/m01.rim", "a.utc=R\nb.utc=R"),
        ("modules/m01_s.rim", "c.ncs=S"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(winner(&m, "a.utc").as_deref(), Some("module:m01.rim"));
    assert_eq!(winner(&m, "b.utc").as_deref(), Some("module:m01.rim"));
    assert_eq!(winner(&m, "c.ncs").as_deref(), Some("module:m01_s.rim"));
}

#[test]
fn module_s_rim_beats_main_rim() {
    let i = Install::new(&[
        ("modules/m01.rim", "z.utc=R"),
        ("modules/m01_s.rim", "z.utc=S"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "z.utc").as_deref(), Some("S"));
    assert_eq!(shadowed(&m, "z.utc"), ["module:m01.rim"]);
}

#[test]
fn module_without_s_rim_is_ok_with_report() {
    let i = Install::new(&[("modules/m01.rim", "a.utc=R")]);
    let mut m = i.manager();
    let notes = m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "a.utc").as_deref(), Some("R"));
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].code, DiagnosticCode::MissingOptional);
}

#[test]
fn module_with_neither_mod_nor_rim_is_an_error() {
    let i = Install::new(&[
        ("modules/other.rim", "a.utc=R"),
        ("modules/m01_s.rim", "a.utc=S"),
    ]);
    let mut m = i.manager();
    let err = m.set_module_by_name(Some(&rr("m01"))).unwrap_err();
    assert!(matches!(err, ResourceError::ModuleNotFound(r) if r == rr("m01")));
    // An _s.rim alone is not a module, and the failed switch changed nothing.
    assert_eq!(m.current_module(), None);
    assert!(m.layer(ProviderKind::ModuleCapsule).is_empty());
}

#[test]
fn module_file_names_are_case_insensitive() {
    let i = Install::new(&[
        ("modules/M12AB.MOD", "a.utc=M"),
        ("lips/M12ab_LOC.mod", "l.lip=L"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m12AB"))).unwrap();
    assert_eq!(winner(&m, "a.utc").as_deref(), Some("module:m12ab.mod"));
    assert_eq!(winner(&m, "l.lip").as_deref(), Some("lips:m12ab_loc.mod"));
}

// ------------------------------------------------ 6. K2-only/Xbox capsules --

#[test]
fn module_dlg_erf_ignored_for_k1() {
    let i = Install::new(&[
        ("modules/m01.rim", "a.utc=R"),
        ("modules/m01_dlg.erf", "talk.dlg=D"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "talk.dlg"), None);
    assert_eq!(m.layer(ProviderKind::ModuleCapsule).len(), 1);
}

#[test]
fn module_dlg_erf_is_a_capsule_for_k2() {
    let i = Install::new(&[
        ("modules/m01.rim", "a.utc=R"),
        ("modules/m01_dlg.erf", "talk.dlg=D"),
    ]);
    let mut m = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "talk.dlg").as_deref(), Some("D"));
    assert_eq!(
        winner(&m, "talk.dlg").as_deref(),
        Some("module:m01_dlg.erf")
    );
    // Below the module's own RIM.
    assert_eq!(m.layer(ProviderKind::ModuleCapsule).len(), 2);
    // The module list does not grow a `m01_dlg` module.
    assert_eq!(m.module_names().unwrap(), vec![rr("m01")]);
}

#[test]
fn module_a_and_adx_rim_ignored() {
    let i = Install::new(&[
        ("modules/m01.rim", "a.utc=R"),
        ("modules/m01_a.rim", "xa.utc=A"),
        ("modules/m01_adx.rim", "xb.utc=A"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "xa.utc"), None);
    assert_eq!(text(&m, "xb.utc"), None);
}

// ------------------------------------------------------ 7. module switching --

#[test]
fn module_change_replaces_module_layer_only() {
    let i = Install::new(&[
        ("Override/ovr.2da", "O"),
        ("patch.erf", "pat.2da=P"),
        ("TexturePacks/swpc_tex_tpa.erf", "tex.tpc=T"),
        ("TexturePacks/swpc_tex_gui.erf", "gui.tpc=G"),
        ("streamwaves/v.wav", "V"),
        ("rims/global.rim", "rim.2da=R"),
        ("lips/localization.mod", "g.lip=G"),
        ("data/a.bif", "chi.2da=C"),
        ("modules/m01.rim", "only1.utc=1\nboth.utc=1"),
        ("modules/m01_s.rim", "s1.ncs=1"),
        ("modules/m02.mod", "only2.utc=2\nboth.utc=2"),
        ("lips/m01_loc.mod", "l1.lip=1"),
        ("lips/m02_loc.mod", "l2.lip=2"),
    ]);
    let mut m = i.manager();
    let fixed = [
        "ovr.2da", "pat.2da", "tex.tpc", "gui.tpc", "v.wav", "rim.2da", "g.lip", "chi.2da",
    ];
    let snapshot = |m: &ResourceManager| -> Vec<Option<(String, String)>> {
        fixed
            .iter()
            .map(|n| text(m, n).map(|t| (t, winner(m, n).unwrap())))
            .collect()
    };
    let before = snapshot(&m);
    assert!(before.iter().all(Option::is_some));

    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(m.current_module(), Some(rr("m01")));
    assert_eq!(text(&m, "only1.utc").as_deref(), Some("1"));
    assert_eq!(text(&m, "s1.ncs").as_deref(), Some("1"));
    assert_eq!(text(&m, "l1.lip").as_deref(), Some("1"));
    assert_eq!(snapshot(&m), before);

    m.set_module_by_name(Some(&rr("m02"))).unwrap();
    assert_eq!(text(&m, "only1.utc"), None);
    assert_eq!(text(&m, "s1.ncs"), None);
    assert_eq!(text(&m, "l1.lip"), None);
    assert_eq!(text(&m, "only2.utc").as_deref(), Some("2"));
    assert_eq!(text(&m, "both.utc").as_deref(), Some("2"));
    assert_eq!(text(&m, "l2.lip").as_deref(), Some("2"));
    assert_eq!(snapshot(&m), before);

    m.set_module_by_name(None).unwrap();
    assert_eq!(m.current_module(), None);
    assert_eq!(text(&m, "only2.utc"), None);
    assert_eq!(snapshot(&m), before);
}

#[test]
fn set_module_rejects_providers_in_the_wrong_layer_without_changing_anything() {
    let mut m = stack(vec![mem("c", ProviderKind::Chitin, &[("x.2da", "C")])]);
    let bad = ModuleProviders {
        capsules: vec![mem("ok", ProviderKind::ModuleCapsule, &[("m.utc", "M")])],
        lips: vec![mem("bad", ProviderKind::Override, &[])],
    };
    assert!(matches!(
        m.set_module(Some(bad)),
        Err(ResourceError::WrongLayer { .. })
    ));
    assert_eq!(text(&m, "m.utc"), None);
}

// ------------------------------------------------------- 8. module names --

#[test]
fn module_names_are_union_of_mod_and_rim_stems() {
    let i = Install::new(&[
        ("modules/AAA.mod", ""),
        ("modules/bbb.rim", ""),
        ("modules/bbb_s.rim", ""),
        ("modules/CCC.RIM", ""),
        ("modules/ccc.mod", ""),
        ("modules/only_s.rim", ""),
        ("modules/ddd_dlg.erf", ""),
        ("modules/readme.txt", ""),
    ]);
    let names: Vec<String> = i
        .manager()
        .module_names()
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(names, ["aaa", "bbb", "ccc"]);
}

// --------------------------------------------------------- 9. patch.erf --

#[test]
fn patch_erf_beats_chitin() {
    let i = Install::new(&[("patch.erf", "x.2da=P"), ("data/a.bif", "x.2da=C")]);
    let m = i.manager();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("P"));
    assert_eq!(winner(&m, "x.2da").as_deref(), Some("patch.erf"));
    assert_eq!(shadowed(&m, "x.2da"), ["chitin:data/a.bif"]);
}

#[test]
fn patch_erf_below_module() {
    let i = Install::new(&[("patch.erf", "x.utc=P"), ("modules/m01.mod", "x.utc=M")]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "x.utc").as_deref(), Some("M"));
    assert_eq!(shadowed(&m, "x.utc"), ["patch.erf"]);
}

#[test]
fn patch_erf_absent_is_ok() {
    let i = Install::new(&[("data/a.bif", "x.2da=C")]);
    let m = i.manager();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("C"));
    assert!(m.layer(ProviderKind::PatchErf).is_empty());
}

#[test]
fn patch_erf_not_indexed_for_k2_profile() {
    let i = Install::new(&[("patch.erf", "x.2da=P"), ("data/a.bif", "x.2da=C")]);
    let m = i.manager_with(StackOptions {
        patch_erf: false,
        ..StackOptions::default()
    });
    assert_eq!(text(&m, "x.2da").as_deref(), Some("C"));
    // The flag is derived from the game (ADR-0064): a KotOR II profile never
    // indexes it, whatever the option says.
    let k2 = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    assert_eq!(text(&k2, "x.2da").as_deref(), Some("C"));
    assert!(k2.layer(ProviderKind::PatchErf).is_empty());
    let k1 = i.manager();
    assert_eq!(text(&k1, "x.2da").as_deref(), Some("P"));
}

#[test]
fn patch_erf_serves_any_type() {
    let m = stack(vec![mem(
        "patch.erf",
        ProviderKind::PatchErf,
        &[
            ("a.2da", "1"),
            ("b.mdl", "2"),
            ("c.ncs", "3"),
            ("d.txi", "4"),
        ],
    )]);
    for n in ["a.2da", "b.mdl", "c.ncs", "d.txi"] {
        assert!(text(&m, n).is_some(), "{n}");
    }
}

// -------------------------------------------------------- 10. textures --

#[test]
fn texture_quality_selects_exactly_one_pack() {
    let i = Install::new(&[
        ("TexturePacks/swpc_tex_tpa.erf", "a.tpc=A"),
        ("TexturePacks/swpc_tex_tpb.erf", "b.tpc=B"),
        ("TexturePacks/swpc_tex_tpc.erf", "c.tpc=C"),
        ("TexturePacks/swpc_tex_gui.erf", "g.tpc=G"),
    ]);
    for (quality, indexed, absent) in [
        (TextureQuality::High, "a.tpc", ["b.tpc", "c.tpc"]),
        (TextureQuality::Medium, "b.tpc", ["a.tpc", "c.tpc"]),
        (TextureQuality::Low, "c.tpc", ["a.tpc", "b.tpc"]),
    ] {
        let m = i.manager_with(StackOptions {
            texture_quality: quality,
            ..StackOptions::default()
        });
        assert_eq!(m.layer(ProviderKind::TexturePackQuality).len(), 1);
        assert_eq!(
            winner(&m, indexed).as_deref(),
            Some(format!("texturepack:{}", quality.pack_file_name()).as_str())
        );
        for n in absent {
            assert_eq!(text(&m, n), None, "{n}");
        }
        assert_eq!(text(&m, "g.tpc").as_deref(), Some("G"));
    }
    assert_eq!(TextureQuality::parse("2"), Some(TextureQuality::High));
    assert_eq!(
        TextureQuality::parse("Medium"),
        Some(TextureQuality::Medium)
    );
    assert_eq!(TextureQuality::parse("0"), Some(TextureQuality::Low));
    assert_eq!(TextureQuality::default(), TextureQuality::High);
}

#[test]
fn quality_pack_beats_chitin() {
    let i = Install::new(&[
        ("TexturePacks/swpc_tex_tpa.erf", "t.tpc=Q"),
        ("data/a.bif", "t.tpc=C"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "t.tpc").as_deref(), Some("Q"));
}

#[test]
fn quality_pack_beats_gui_pack() {
    let i = Install::new(&[
        ("TexturePacks/swpc_tex_tpa.erf", "t.tpc=Q"),
        ("TexturePacks/swpc_tex_gui.erf", "t.tpc=G"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "t.tpc").as_deref(), Some("Q"));
    assert_eq!(shadowed(&m, "t.tpc"), ["texturepack:swpc_tex_gui.erf"]);
}

#[test]
fn texture_pack_swap_keeps_other_layers() {
    let i = Install::new(&[
        ("Override/o.2da", "O"),
        ("patch.erf", "p.2da=P"),
        ("TexturePacks/swpc_tex_tpa.erf", "q.tpc=A"),
        ("TexturePacks/swpc_tex_tpc.erf", "q.tpc=C"),
        ("TexturePacks/swpc_tex_gui.erf", "g.tpc=G"),
        ("streamwaves/v.wav", "V"),
        ("data/a.bif", "c.2da=C"),
        ("modules/m01.mod", "m.utc=M"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    let ids = |m: &ResourceManager| -> Vec<(ProviderKind, Vec<String>)> {
        ProviderKind::ALL
            .iter()
            .map(|k| (*k, m.layer(*k).iter().map(|p| p.id().to_string()).collect()))
            .collect()
    };
    let before = ids(&m);
    assert_eq!(text(&m, "q.tpc").as_deref(), Some("A"));
    m.set_texture_quality_level(TextureQuality::Low).unwrap();
    assert_eq!(m.texture_quality(), TextureQuality::Low);
    assert_eq!(text(&m, "q.tpc").as_deref(), Some("C"));
    let after = ids(&m);
    for ((k1, a), (k2, b)) in before.iter().zip(after.iter()) {
        assert_eq!(k1, k2);
        if *k1 == ProviderKind::TexturePackQuality {
            assert_ne!(a, b);
        } else {
            assert_eq!(a, b, "layer {k1} must be untouched");
        }
    }
    assert_eq!(m.current_module(), Some(rr("m01")));
}

#[test]
fn texture_tpc_beats_tga_in_same_layer() {
    let m = stack(vec![
        mem("ovr-a", ProviderKind::Override, &[("t.tga", "G")]),
        mem("ovr-b", ProviderKind::Override, &[("t.tpc", "C")]),
    ]);
    let r = m.open_texture(&rr("T")).unwrap().unwrap();
    assert_eq!(r.key, key("t.tpc"));
    assert_eq!(r.bytes, b"C");
    assert_eq!(r.shadowed.len(), 1);
    let one_provider = stack(vec![mem(
        "ovr",
        ProviderKind::Override,
        &[("t.tga", "G"), ("t.tpc", "C")],
    )]);
    assert_eq!(
        one_provider.open_texture(&rr("t")).unwrap().unwrap().key,
        key("t.tpc")
    );
}

#[test]
fn texture_tga_in_higher_layer_beats_tpc_in_lower_layer() {
    let m = stack(vec![
        mem("ovr", ProviderKind::Override, &[("t.tga", "G")]),
        mem("pack", ProviderKind::TexturePackQuality, &[("t.tpc", "C")]),
        mem("chitin", ProviderKind::Chitin, &[("t.tpc", "C2")]),
    ]);
    let r = m.open_texture(&rr("t")).unwrap().unwrap();
    assert_eq!(r.key, key("t.tga"));
    assert_eq!(r.provider.to_string(), "ovr");
    let order: Vec<String> = m
        .trace_texture(&rr("t"))
        .unwrap()
        .iter()
        .map(|c| c.provider.to_string())
        .collect();
    assert_eq!(order, ["ovr", "pack", "chitin"]);
    assert_eq!(m.open_texture(&rr("nope")).unwrap(), None);
}

#[test]
fn pack_serves_txi_entry() {
    let m = stack(vec![
        mem(
            "pack",
            ProviderKind::TexturePackQuality,
            &[("t.tpc", "C"), ("t.txi", "I")],
        ),
        mem("chitin", ProviderKind::Chitin, &[("t.txi", "I2")]),
    ]);
    assert_eq!(text(&m, "t.txi").as_deref(), Some("I"));
    assert_eq!(winner(&m, "t.txi").as_deref(), Some("pack"));
}

// ------------------------------------------------------------- 12. lips --

#[test]
fn lips_module_loc_mod_follows_current_module() {
    let i = Install::new(&[("modules/m01.mod", ""), ("lips/m01_loc.mod", "a.lip=1")]);
    let mut m = i.manager();
    assert_eq!(text(&m, "a.lip"), None);
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(winner(&m, "a.lip").as_deref(), Some("lips:m01_loc.mod"));
}

#[test]
fn lips_only_localization_mod_is_global() {
    // Of the non-`_loc` archives only `localization.mod` is
    // mounted, and it stays across module changes.
    let names = [
        "global",
        "legal",
        "localization",
        "mainmenu",
        "miniglobal",
        "subglobal",
    ];
    let files: Vec<(String, String)> = names
        .iter()
        .map(|n| (format!("lips/{n}.mod"), format!("{n}.lip={n}")))
        .collect();
    let mut all: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    all.push(("modules/m01.mod", ""));
    all.push(("lips/m01_loc.mod", "m.lip=m"));
    let i = Install::new(&all);
    let mut m = i.manager();
    let layer: Vec<String> = m
        .layer(ProviderKind::GlobalLips)
        .iter()
        .map(|p| p.id().to_string())
        .collect();
    assert_eq!(layer, ["lips:localization.mod"]);
    for n in names {
        let found = text(&m, &format!("{n}.lip"));
        if n == "localization" {
            assert_eq!(found.as_deref(), Some(n));
        } else {
            // A LIP held only by another global lips archive is not found.
            assert_eq!(found, None, "{n}");
        }
    }
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert!(text(&m, "localization.lip").is_some());
    assert!(text(&m, "m.lip").is_some());
    assert_eq!(text(&m, "global.lip"), None);
    m.set_module_by_name(None).unwrap();
    assert_eq!(m.layer(ProviderKind::GlobalLips).len(), 1);
}

#[test]
fn lips_loose_override_beats_localization_and_module_loc() {
    let i = Install::new(&[
        ("Override/q.lip", "O"),
        ("modules/m01.mod", ""),
        ("lips/m01_loc.mod", "q.lip=L"),
        ("lips/localization.mod", "q.lip=G"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(
        trace_ids(&m, "q.lip"),
        ["override", "lips:m01_loc.mod", "lips:localization.mod"]
    );
    assert_eq!(winner(&m, "q.lip").as_deref(), Some("override"));
}

#[test]
fn lips_module_swap_removes_old_loc() {
    let i = Install::new(&[
        ("modules/m01.mod", ""),
        ("modules/m02.mod", ""),
        ("lips/m01_loc.mod", "one.lip=1"),
        ("lips/m02_loc.mod", "two.lip=2"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert!(text(&m, "one.lip").is_some());
    m.set_module_by_name(Some(&rr("m02"))).unwrap();
    assert_eq!(text(&m, "one.lip"), None);
    assert!(text(&m, "two.lip").is_some());
}

#[test]
fn lips_below_override_and_module() {
    let i = Install::new(&[
        ("Override/x.lip", "O"),
        ("modules/m01.mod", "x.lip=M\ny.lip=M"),
        ("lips/m01_loc.mod", "x.lip=L\ny.lip=L\nz.lip=L"),
        ("lips/localization.mod", "x.lip=G\ny.lip=G\nz.lip=G"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(
        trace_ids(&m, "x.lip"),
        [
            "override",
            "module:m01.mod",
            "lips:m01_loc.mod",
            "lips:localization.mod"
        ]
    );
    assert_eq!(winner(&m, "x.lip").as_deref(), Some("override"));
    assert_eq!(winner(&m, "y.lip").as_deref(), Some("module:m01.mod"));
    assert_eq!(winner(&m, "z.lip").as_deref(), Some("lips:m01_loc.mod"));
}

// ------------------------------------------------------ 13. streams/movies --

#[test]
fn stream_dirs_found_recursively_by_stem_and_wav_type() {
    let i = Install::new(&[
        ("streamwaves/n_bast/line1.WAV", "w"),
        ("streamwaves/deep/er/line2.wav", "w2"),
        ("StreamSounds/hit.wav", "s"),
        ("streammusic/theme.wav", "m"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "line1.wav").as_deref(), Some("w"));
    assert_eq!(text(&m, "LINE2.WAV").as_deref(), Some("w2"));
    assert_eq!(
        winner(&m, "hit.wav").as_deref(),
        Some("stream:streamsounds")
    );
    assert_eq!(
        winner(&m, "theme.wav").as_deref(),
        Some("stream:streammusic")
    );
    assert_eq!(text(&m, "line1.tga"), None);
}

#[test]
fn a_loose_mp3_is_a_resource_of_its_own_type() {
    let i = Install::new(&[
        ("StreamMusic/theme.MP3", "mp3"),
        ("StreamMusic/both.mp3", "mp3"),
        ("StreamMusic/both.wav", "wav"),
        ("StreamVoice/n_kreia/line.mp3", "v"),
    ]);
    let m = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    assert_eq!(text(&m, "theme.mp3").as_deref(), Some("mp3"));
    assert_eq!(text(&m, "line.mp3").as_deref(), Some("v"));
    // It is no other spelling of the WAV.
    assert_eq!(text(&m, "theme.wav"), None);
    assert_eq!(text(&m, "both.wav").as_deref(), Some("wav"));
}

#[test]
fn the_voice_folder_is_the_games() {
    let i = Install::new(&[
        ("streamwaves/k1line.wav", "w"),
        ("StreamVoice/n_kreia/k2line.wav", "v"),
    ]);
    let k1 = i.manager();
    assert_eq!(text(&k1, "k1line.wav").as_deref(), Some("w"));
    assert_eq!(text(&k1, "k2line.wav"), None);
    let k2 = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    assert_eq!(text(&k2, "k2line.wav").as_deref(), Some("v"));
    assert_eq!(
        winner(&k2, "k2line.wav").as_deref(),
        Some("stream:streamvoice")
    );
    assert_eq!(text(&k2, "k1line.wav"), None);
}

#[test]
fn k2_override_is_read_one_folder_deep() {
    let i = Install::new(&[
        ("Override/top.2da", "T"),
        ("Override/textures/tex.2da", "X"),
        ("Override/amod/one.2da", "1"),
        ("Override/amod/deep/two.2da", "2"),
    ]);
    let k2 = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    assert_eq!(text(&k2, "top.2da").as_deref(), Some("T"));
    assert_eq!(text(&k2, "tex.2da").as_deref(), Some("X"));
    assert_eq!(text(&k2, "one.2da").as_deref(), Some("1"));
    assert_eq!(text(&k2, "two.2da"), None);
    let k1 = i.manager();
    assert_eq!(text(&k1, "tex.2da").as_deref(), Some("X"));
    assert_eq!(text(&k1, "one.2da"), None);
}

#[test]
fn stream_wav_beats_chitin_wav() {
    let i = Install::new(&[
        ("streamwaves/v.wav", "loose"),
        ("data/a.bif", "v.wav=chitin"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "v.wav").as_deref(), Some("loose"));
    assert_eq!(shadowed(&m, "v.wav"), ["chitin:data/a.bif"]);
}

#[derive(Debug)]
struct CountingProvider {
    inner: MemoryProvider,
    reads: Arc<AtomicUsize>,
}

impl ResourceProvider for CountingProvider {
    fn id(&self) -> &ProviderId {
        self.inner.id()
    }
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }
    fn keys(&self) -> Result<Vec<ResourceKey>, ResourceError> {
        self.inner.keys()
    }
    fn size(&self, key: &ResourceKey) -> Result<Option<u64>, ResourceError> {
        self.inner.size(key)
    }
    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>, ResourceError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read(key)
    }
}

#[test]
fn movies_exposed_as_bik_without_reading_bytes() {
    // Through the directory provider: size from metadata, path handle, no read.
    let i = Install::new(&[("movies/Intro.BIK", "0123456789")]);
    let m = i.manager();
    let found = m.lookup(&key("intro.bik")).unwrap().unwrap();
    assert_eq!(found.provider.to_string(), "movies");
    assert_eq!(found.size, 10);
    assert_eq!(found.key.restype, ResourceType::Bik);
    let path = m.layer(ProviderKind::Stream)[0]
        .fs_path(&key("intro.bik"))
        .unwrap();
    assert!(path.ends_with("Intro.BIK"));

    // And the manager's lookup/trace/list_counts never call `read`.
    let reads = Arc::new(AtomicUsize::new(0));
    let mut inner = MemoryProvider::new("movies", ProviderKind::Stream);
    inner.push(key("intro.bik"), vec![0_u8; 64]);
    let counting = CountingProvider {
        inner,
        reads: Arc::clone(&reads),
    };
    let m = stack(vec![Arc::new(counting)]);
    assert_eq!(m.lookup(&key("intro.bik")).unwrap().unwrap().size, 64);
    assert_eq!(m.trace(&key("intro.bik")).unwrap().len(), 1);
    m.list_counts().unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    m.resolve(&key("intro.bik")).unwrap();
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------- 14. rims --

#[test]
fn rims_dir_provider_is_below_gui_pack_above_chitin() {
    let i = Install::new(&[
        ("TexturePacks/swpc_tex_gui.erf", "k.tpc=G"),
        ("rims/global.rim", "k.tpc=R"),
        ("data/a.bif", "k.tpc=C"),
    ]);
    let m = i.manager();
    assert_eq!(
        trace_ids(&m, "k.tpc"),
        [
            "texturepack:swpc_tex_gui.erf",
            "rims:global.rim",
            "chitin:data/a.bif"
        ]
    );
}

#[test]
fn rims_missing_dir_is_not_an_error() {
    let i = Install::new(&[("data/a.bif", "k.2da=C")]);
    let m = i.manager();
    assert!(m.layer(ProviderKind::GlobalRim).is_empty());
    assert_eq!(text(&m, "k.2da").as_deref(), Some("C"));
}

#[test]
fn rims_default_set_is_the_ten_x_files_and_all_twelve_on_request() {
    let names = [
        "mainmenu",
        "mainmenudx",
        "legal",
        "legaldx",
        "global",
        "globaldx",
        "subglobal",
        "subglobaldx",
        "miniglobal",
        "miniglobaldx",
        "chargen",
        "chargendx",
    ];
    let files: Vec<(String, String)> = names
        .iter()
        .map(|n| (format!("rims/{n}.rim"), String::new()))
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let i = Install::new(&refs);
    let default = i.manager();
    let ids: Vec<String> = default
        .layer(ProviderKind::GlobalRim)
        .iter()
        .map(|p| p.id().to_string())
        .collect();
    assert_eq!(ids.len(), 10);
    assert!(!ids.contains(&"rims:subglobal.rim".to_owned()));
    assert!(!ids.contains(&"rims:miniglobal.rim".to_owned()));
    let all = i.manager_with(StackOptions {
        include_all_global_rims: true,
        ..StackOptions::default()
    });
    assert_eq!(all.layer(ProviderKind::GlobalRim).len(), 12);
}

// --------------------------------------------------------- 15. chitin/KEY --

#[test]
fn key_duplicate_across_bifs_last_wins() {
    let i = Install::new(&[
        ("data/a.bif", "x.2da=A\nonlya.2da=A"),
        ("data/b.bif", "x.2da=B"),
        ("data/c.bif", "x.2da=C"),
    ]);
    let m = i.manager();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("C"));
    assert_eq!(
        shadowed(&m, "x.2da"),
        ["chitin:data/b.bif", "chitin:data/a.bif"]
    );
    assert_eq!(text(&m, "onlya.2da").as_deref(), Some("A"));
}

#[test]
fn key_duplicate_within_bif_last_key_entry_wins() {
    let i = Install::new(&[("data/a.bif", "x.2da=first\ny.2da=y\nx.2da=second")]);
    let m = i.manager();
    assert_eq!(text(&m, "x.2da").as_deref(), Some("second"));
    // A provider that holds the key once reports it once.
    assert_eq!(trace_ids(&m, "x.2da"), ["chitin:data/a.bif"]);
}

#[test]
fn chitin_key_missing_is_an_error_only_with_an_opener() {
    let dir = tempfile::tempdir().unwrap();
    let profile = ContentProfile {
        id: ProfileId::K1Patched,
        install_root: dir.path().to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let with = LayerStackBuilder::from_profile(
        &profile,
        StackOptions::default(),
        Some(Arc::new(FakeOpener)),
    );
    assert!(matches!(with, Err(ResourceError::MissingRequired(_))));
    let (b, report) =
        LayerStackBuilder::from_profile(&profile, StackOptions::default(), None).unwrap();
    assert!(report.diagnostics.is_empty());
    assert!(b.build().is_ok());
}

#[test]
fn archive_layers_are_skipped_with_a_report_when_there_is_no_opener() {
    let i = Install::new(&[
        ("Override/o.2da", "O"),
        ("patch.erf", "p.2da=P"),
        ("rims/global.rim", ""),
        ("streamwaves/v.wav", "V"),
    ]);
    let (b, report) = LayerStackBuilder::from_profile(
        &i.profile(ProfileId::K1Vanilla),
        StackOptions::default(),
        None,
    )
    .unwrap();
    let m = b.build().unwrap();
    assert_eq!(text(&m, "o.2da").as_deref(), Some("O"));
    assert_eq!(text(&m, "v.wav").as_deref(), Some("V"));
    assert_eq!(text(&m, "p.2da"), None);
    let skipped: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::LayerSkipped)
        .collect();
    assert_eq!(skipped.len(), 3, "{skipped:?}"); // patch.erf, global rims, chitin
    let mut m = m;
    assert!(matches!(
        m.set_module_by_name(Some(&rr("m01"))),
        Err(ResourceError::Unavailable(_))
    ));
}

// ------------------------------------------------- 16. capsule duplicates --

#[test]
fn capsule_duplicate_key_last_wins() {
    let i = Install::new(&[("modules/m01.mod", "a.utc=first\na.utc=last")]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(text(&m, "a.utc").as_deref(), Some("last"));
    let mut p = MemoryProvider::new("p", ProviderKind::PatchErf);
    p.push(key("a.utc"), b"1".to_vec());
    p.push(key("a.utc"), b"2".to_vec());
    assert_eq!(p.duplicate_count(), 1);
    assert_eq!(p.read(&key("a.utc")).unwrap().unwrap(), b"2");
    assert_eq!(p.keys().unwrap().len(), 1);
}

// --------------------------------------------------------- 17. resrefs --

#[test]
fn resref_longer_than_16_is_rejected_for_fixed_fields_and_accepted_for_loose_names() {
    assert!(ResRef::new("0123456789abcdef").is_ok());
    assert_eq!(
        ResRef::new("0123456789abcdefg"),
        Err(ResRefError::TooLong { len: 17 })
    );
    // A lookup by full file name keeps the whole name (ADR-0007 am. 2).
    let long = ResourceKey::parse("0123456789ABCDEFg.2da").unwrap();
    assert_eq!(long.to_string(), "0123456789abcdefg.2da");
    assert_ne!(long, key("0123456789abcdef.2da"));
    assert!(ResourceKey::parse(&format!("{}.2da", "a".repeat(65))).is_err());
}

#[test]
fn loose_file_stem_over_16_is_indexed_under_its_full_name() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("0123456789abcdefg.2da"), b"x").unwrap();
    fs::write(dir.path().join("0123456789abcdef.2da"), b"y").unwrap();
    let p = DirectoryProvider::scan("override", ProviderKind::Override, dir.path(), false).unwrap();
    assert_eq!(
        p.keys().unwrap(),
        vec![key("0123456789abcdef.2da"), key("0123456789abcdefg.2da")]
    );
    assert_eq!(
        p.read(&key("0123456789abcdefg.2da")).unwrap(),
        Some(b"x".to_vec())
    );
    assert_eq!(
        p.read(&key("0123456789abcdef.2da")).unwrap(),
        Some(b"y".to_vec())
    );
    assert!(p.diagnostics().is_empty());
    // Over the storage limit (64 bytes) a stem is skipped with a diagnostic.
    fs::write(dir.path().join(format!("{}.2da", "q".repeat(65))), b"z").unwrap();
    let p = DirectoryProvider::scan("override", ProviderKind::Override, dir.path(), false).unwrap();
    assert_eq!(p.keys().unwrap().len(), 2);
    assert_eq!(p.diagnostics().len(), 1);
    assert_eq!(p.diagnostics()[0].code, DiagnosticCode::StemTooLong);
}

#[test]
fn resref_is_ascii_lowercased_only() {
    assert_eq!(rr("ABC_def").to_string(), "abc_def");
    assert_ne!(rr("\u{c9}"), rr("\u{e9}"));
    assert_eq!(rr("\u{c9}A").as_bytes(), "\u{c9}a".as_bytes());
    assert_eq!(rr("MiXeD"), rr("mixed"));
}

// -------------------------------------------------------------- 18. trace --

fn layered_fixture() -> ResourceManager {
    stack(vec![
        mem("chitin:a.bif", ProviderKind::Chitin, &[("x.2da", "CCCC")]),
        mem("patch.erf", ProviderKind::PatchErf, &[("x.2da", "PP")]),
        mem("override", ProviderKind::Override, &[("x.2da", "O")]),
        mem(
            "module:m.mod",
            ProviderKind::ModuleCapsule,
            &[("x.2da", "MMM")],
        ),
    ])
}

#[test]
fn trace_lists_every_candidate_in_precedence_order_with_sizes_and_never_content() {
    let m = layered_fixture();
    let t = m.trace(&key("x.2da")).unwrap();
    let got: Vec<(String, u64, ProviderKind)> = t
        .iter()
        .map(|c| (c.provider.to_string(), c.size, c.kind))
        .collect();
    assert_eq!(
        got,
        [
            ("override".to_owned(), 1, ProviderKind::Override),
            ("module:m.mod".to_owned(), 3, ProviderKind::ModuleCapsule),
            ("patch.erf".to_owned(), 2, ProviderKind::PatchErf),
            ("chitin:a.bif".to_owned(), 4, ProviderKind::Chitin),
        ]
    );
    // `Candidate` has no field that could carry entry bytes (type-level).
    assert!(m.trace(&key("none.2da")).unwrap().is_empty());
}

#[test]
fn resolved_reports_shadowed_providers() {
    let m = layered_fixture();
    let r = m.resolve(&key("x.2da")).unwrap().unwrap();
    assert_eq!(r.provider.to_string(), "override");
    assert_eq!(r.bytes, b"O");
    assert_eq!(r.kind, ProviderKind::Override);
    assert_eq!(
        r.shadowed
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["module:m.mod", "patch.erf", "chitin:a.bif"]
    );
    assert_eq!(m.resolve(&key("none.2da")).unwrap(), None);
    assert_eq!(m.lookup(&key("x.2da")).unwrap().unwrap().shadowed.len(), 3);
}

// ---------------------------------------------------------- 19. ordering --

#[test]
fn list_order_is_deterministic() {
    // Insertion order of providers in *different* layers must not matter.
    let build = |reverse: bool| {
        let mut ps = vec![
            mem(
                "c",
                ProviderKind::Chitin,
                &[("z.2da", "1"), ("a.tga", "2"), ("m.2da", "3")],
            ),
            mem("o", ProviderKind::Override, &[("b.2da", "4")]),
            mem("s", ProviderKind::Stream, &[("w.wav", "5")]),
        ];
        if reverse {
            ps.reverse();
        }
        stack(ps)
    };
    let a = build(false);
    let b = build(true);
    assert_eq!(a.list_counts().unwrap(), b.list_counts().unwrap());
    let counts = a.list_counts().unwrap();
    let ids: Vec<String> = counts.iter().map(|c| c.provider.to_string()).collect();
    assert_eq!(ids, ["o", "s", "c"]);
    // Keys are sorted by (type id, resref): tga (3) before wav (4) before 2da (2017).
    let keys: Vec<String> = a.layer(ProviderKind::Chitin)[0]
        .keys()
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(keys, ["a.tga", "m.2da", "z.2da"]);
    assert_eq!(counts[2].total, 3);
    assert_eq!(counts[2].by_type[&ResourceType::TwoDa], 2);
}

#[test]
fn directory_listing_is_independent_of_creation_order() {
    let make = |names: &[&str]| {
        let dir = tempfile::tempdir().unwrap();
        for n in names {
            fs::write(dir.path().join(n), n.as_bytes()).unwrap();
        }
        let p = DirectoryProvider::scan("o", ProviderKind::Override, dir.path(), false).unwrap();
        p.keys().unwrap()
    };
    assert_eq!(
        make(&["b.2da", "a.2da", "c.mdl"]),
        make(&["c.mdl", "a.2da", "b.2da"])
    );
}

// ------------------------------------------------------------- 20. profile --

#[test]
fn profile_changes_only_the_install_root() {
    let i = Install::new(&[
        ("Override/o.2da", "O"),
        ("modules/m01.mod", "o.2da=M\nm.utc=M"),
        ("patch.erf", "p.2da=P"),
        ("TexturePacks/swpc_tex_tpa.erf", "t.tpc=T"),
        ("streamwaves/v.wav", "V"),
        ("data/a.bif", "o.2da=C\nm.utc=C\np.2da=C\nc.2da=C"),
    ]);
    let build = |id: ProfileId| {
        let (b, _) = LayerStackBuilder::from_profile(
            &i.profile(id),
            StackOptions::default(),
            Some(Arc::new(FakeOpener)),
        )
        .unwrap();
        let mut m = b.build().unwrap();
        m.set_module_by_name(Some(&rr("m01"))).unwrap();
        m
    };
    let a = build(ProfileId::K1Vanilla);
    let b = build(ProfileId::K1Patched);
    for name in ["o.2da", "m.utc", "p.2da", "t.tpc", "v.wav", "c.2da"] {
        assert_eq!(
            a.trace(&key(name)).unwrap(),
            b.trace(&key(name)).unwrap(),
            "{name}"
        );
    }
    assert_eq!(a.list_counts().unwrap(), b.list_counts().unwrap());
}

// ------------------------------------------------------------ proptest --

fn kind_strategy() -> impl Strategy<Value = ProviderKind> {
    (0..ProviderKind::ALL.len()).prop_map(|i| ProviderKind::ALL[i])
}

fn entries_strategy() -> impl Strategy<Value = Vec<(usize, usize, Vec<u8>)>> {
    // (resref index, type index, payload) over a small key universe.
    prop::collection::vec(
        (
            0_usize..4,
            0_usize..3,
            prop::collection::vec(any::<u8>(), 0..6),
        ),
        0..8,
    )
}

const RESREFS: [&str; 4] = ["alpha", "beta", "gamma", "delta"];
const TYPES: [ResourceType; 3] = [ResourceType::TwoDa, ResourceType::Tga, ResourceType::Wav];

proptest! {
    #[test]
    fn resolve_is_the_first_non_empty_candidate_of_trace(
        specs in prop::collection::vec((kind_strategy(), entries_strategy()), 0..8)
    ) {
        let mut builder = LayerStackBuilder::new();
        let mut oracle: Vec<(ProviderKind, usize, String)> = Vec::new();
        for (idx, (kind, entries)) in specs.iter().enumerate() {
            let id = format!("p{idx}");
            let mut p = MemoryProvider::new(id.as_str(), *kind);
            for (r, t, payload) in entries {
                p.push(ResourceKey::new(rr(RESREFS[*r]), TYPES[*t]), payload.clone());
            }
            builder.add(Arc::new(p));
            oracle.push((*kind, idx, id));
        }
        let m = builder.build().unwrap();
        // Precedence: by layer, then by insertion order.
        oracle.sort();
        for r in RESREFS {
            for t in TYPES {
                let k = ResourceKey::new(rr(r), t);
                let trace = m.trace(&k).unwrap();
                let expected: Vec<String> = oracle
                    .iter()
                    .filter(|(_, idx, _)| {
                        specs[*idx].1.iter().any(|(ri, ti, _)| RESREFS[*ri] == r && TYPES[*ti] == t)
                    })
                    .map(|(_, _, id)| id.clone())
                    .collect();
                let got: Vec<String> = trace.iter().map(|c| c.provider.to_string()).collect();
                prop_assert_eq!(&got, &expected);
                prop_assert!(trace.windows(2).all(|w| w[0].kind <= w[1].kind));
                let resolved = m.resolve(&k).unwrap();
                match (trace.first(), resolved) {
                    (None, None) => {}
                    (Some(first), Some(res)) => {
                        prop_assert_eq!(&res.provider, &first.provider);
                        prop_assert_eq!(res.bytes.len() as u64, first.size);
                        prop_assert_eq!(
                            m.read_from(&first.provider, &k).unwrap().unwrap(),
                            res.bytes
                        );
                        let rest: Vec<_> = trace[1..].iter().map(|c| c.provider.clone()).collect();
                        prop_assert_eq!(res.shadowed, rest);
                    }
                    (a, b) => prop_assert!(false, "trace {:?} vs resolve {:?}", a, b),
                }
            }
        }
    }
}

// ------------------------------- remembered modules (save load times) --

#[test]
fn remembered_modules_reuse_their_capsules_and_resolve_the_same() {
    let i = Install::new(&[
        ("Override/a.utc", "O"),
        ("modules/m01.mod", "a.utc=M1\nb.utc=B1"),
        ("modules/m02.rim", "b.utc=R2"),
        ("modules/m02_s.rim", "c.utc=S2"),
    ]);
    let mut m = i.manager();
    assert!(!m.remember_modules(true), "off by default");
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    let first = m.layer(ProviderKind::ModuleCapsule).to_vec();
    m.set_module_by_name(Some(&rr("m02"))).unwrap();
    assert_eq!(text(&m, "b.utc").as_deref(), Some("R2"));
    assert_eq!(text(&m, "c.utc").as_deref(), Some("S2"));
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    let again = m.layer(ProviderKind::ModuleCapsule);
    assert_eq!(again.len(), first.len());
    assert!(
        again.iter().zip(&first).all(|(a, b)| Arc::ptr_eq(a, b)),
        "the capsules opened the first time"
    );
    assert_eq!(m.current_module(), Some(rr("m01")));
    assert_eq!(text(&m, "a.utc").as_deref(), Some("O"));
    assert_eq!(text(&m, "b.utc").as_deref(), Some("B1"));
    assert_eq!(text(&m, "c.utc"), None, "m02's capsule is not current");
    assert!(m.remember_modules(false), "was on");
    m.set_module_by_name(Some(&rr("m02"))).unwrap();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert!(
        !m.layer(ProviderKind::ModuleCapsule)
            .iter()
            .zip(&first)
            .all(|(a, b)| Arc::ptr_eq(a, b)),
        "opened again once forgotten"
    );
}

/// A search across modules skips the modules `module_holds` says no to: with
/// any of them current a key resolves the same.
#[test]
fn modules_that_do_not_hold_a_key_resolve_it_from_the_shared_layers() {
    let i = Install::new(&[
        ("Override/a.utc", "O"),
        ("modules/m01.mod", "a.utc=M1\nb.utc=B1"),
        ("modules/m02.rim", "b.utc=R2"),
        ("modules/m02_s.rim", "c.utc=S2"),
        ("modules/m03.mod", "d.utc=M3"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m03"))).unwrap();
    let modules = ["m01", "m02", "m03"];
    for (name, holders) in [
        ("a.utc", &["m01"][..]),
        ("b.utc", &["m01", "m02"][..]),
        ("c.utc", &["m02"][..]),
        ("d.utc", &["m03"][..]),
        ("e.utc", &[][..]),
    ] {
        let k = key(name);
        for module in modules {
            assert_eq!(
                m.module_holds(&rr(module), &k).unwrap(),
                holders.contains(&module),
                "{name} in {module}"
            );
        }
        assert_eq!(m.current_module(), Some(rr("m03")), "nothing is switched");
        let mut read = Vec::new();
        for module in modules.iter().filter(|n| !holders.contains(n)) {
            m.set_module_by_name(Some(&rr(module))).unwrap();
            read.push(text(&m, name));
        }
        assert!(read.windows(2).all(|w| w[0] == w[1]), "{name}: {read:?}");
        m.set_module_by_name(Some(&rr("m03"))).unwrap();
    }
    assert!(m.module_holds(&rr("nowhere"), &key("a.utc")).is_err());
}

#[test]
fn the_winner_is_the_provider_resolve_reads() {
    let i = Install::new(&[
        ("Override/a.utc", "O"),
        ("modules/m01.mod", "a.utc=M\nb.utc=M"),
    ]);
    let mut m = i.manager();
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    for name in ["a.utc", "b.utc", "z.utc"] {
        let k = key(name);
        assert_eq!(
            m.winner(&k).unwrap().map(|p| p.to_string()),
            m.resolve(&k).unwrap().map(|r| r.provider.to_string()),
            "{name}"
        );
    }
}

// ------------------------------- 10. KotOR II capsule precedence --

#[test]
fn a_mod_replaces_the_dlg_erf_too() {
    let i = Install::new(&[
        ("modules/m01.rim", "a.utc=R"),
        ("modules/m01_s.rim", "c.ncs=S"),
        ("modules/m01_dlg.erf", "talk.dlg=D"),
        ("modules/m01.mod", "a.utc=M"),
    ]);
    let mut m = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(winner(&m, "a.utc").as_deref(), Some("module:m01.mod"));
    // A key the MOD lacks does not fall back to any stock companion.
    assert_eq!(text(&m, "talk.dlg"), None);
    assert_eq!(text(&m, "c.ncs"), None);
    assert_eq!(
        m.layer(ProviderKind::ModuleCapsule)
            .iter()
            .map(|p| p.id().to_string())
            .collect::<Vec<_>>(),
        ["module:m01.mod"]
    );
}

#[test]
fn without_a_mod_the_rim_beats_s_rim_beats_dlg_erf() {
    let i = Install::new(&[
        ("modules/m01.rim", "x.utc=R"),
        ("modules/m01_s.rim", "x.utc=S\ny.utc=S"),
        ("modules/m01_dlg.erf", "x.utc=D\ny.utc=D\nz.utc=D"),
    ]);
    let mut m = i.manager_for(ProfileId::K2Vanilla, StackOptions::default());
    m.set_module_by_name(Some(&rr("m01"))).unwrap();
    assert_eq!(winner(&m, "x.utc").as_deref(), Some("module:m01.rim"));
    assert_eq!(winner(&m, "y.utc").as_deref(), Some("module:m01_s.rim"));
    assert_eq!(winner(&m, "z.utc").as_deref(), Some("module:m01_dlg.erf"));
}
