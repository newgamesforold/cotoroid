// SPDX-License-Identifier: GPL-3.0-or-later

//! The M2 apply engine on tiny hand-built installs (synthetic only; no game
//! content). Each test builds a fake base install and fake mods in a
//! temporary directory.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_formats::ssf::{STRREF_NONE, Ssf};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_mods::apply::{
    ActiveMod, Conflict, KeptBecause, ModStatus, Plan, resolve, resolve_for,
};
use cotoroid_mods::detect::detect;
use cotoroid_mods::reconcile::default_options;
use cotoroid_mods::vfs::{Node, VirtualInstall, res_type_of};
use cotoroid_mods::{Error, ModManager};
use cotoroid_resources::GameId;

fn tlk(texts: &[&str]) -> Vec<u8> {
    let mut t = Tlk::new(0);
    for s in texts {
        t.push(TlkRecord::with_text(s).unwrap());
    }
    t.to_bytes().unwrap()
}

fn tlk_texts(bytes: &[u8]) -> Vec<String> {
    Tlk::parse(bytes)
        .unwrap()
        .entries
        .iter()
        .map(|e| String::from_utf8(e.text.clone()).unwrap())
        .collect()
}

fn erf(kind: ErfKind, items: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut e = Erf::new(kind);
    for (r, ext, d) in items {
        e.push(
            ResRef16::new(r).unwrap(),
            res_type_of(ext).unwrap(),
            d.to_vec(),
        );
    }
    e.to_bytes().unwrap()
}

fn rim(items: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut e = Rim::default();
    for (r, ext, d) in items {
        e.push(
            ResRef16::new(r).unwrap(),
            res_type_of(ext).unwrap(),
            d.to_vec(),
        );
    }
    e.to_bytes().unwrap()
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    /// A fake base install: an Override file, `dialog.tlk`, a module as two
    /// RIMs and a module shipped as a `.mod`.
    fn new() -> Self {
        let fx = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let b = fx.base();
        write(&b.join("Override/base_a.tga"), b"base a");
        write(&b.join("Override/base_b.tga"), b"base b");
        write(&b.join("Override/shadow.dlg"), b"override dlg");
        write(&b.join("dialog.tlk"), tlk(&["zero", "one", "two"]));
        write(
            &b.join("Modules/m01.rim"),
            rim(&[("m01", "are", b"are"), ("talk", "dlg", b"rim dlg")]),
        );
        write(
            &b.join("Modules/m01_s.rim"),
            rim(&[("guard", "utc", b"utc")]),
        );
        write(
            &b.join("Modules/m05.mod"),
            erf(ErfKind::Mod, &[("m05", "are", b"are5")]),
        );
        fx
    }

    fn base(&self) -> PathBuf {
        self.dir.path().join("base")
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn mods(&self) -> PathBuf {
        self.dir.path().join("mods")
    }

    fn vfs(&self) -> VirtualInstall {
        VirtualInstall::open(&self.base(), &self.cache()).unwrap()
    }

    /// A patcher mod folder with `changes.ini` and data files.
    fn patcher(&self, name: &str, ini: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
        let root = self.mods().join(name);
        write(&root.join("tslpatchdata/changes.ini"), ini);
        for (f, b) in files {
            write(&root.join("tslpatchdata").join(f), b);
        }
        root
    }

    /// A loose mod folder.
    fn loose(&self, name: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
        let root = self.mods().join(name);
        for (f, b) in files {
            write(&root.join(f), b);
        }
        root
    }
}

fn active(root: &Path) -> ActiveMod {
    let d = detect(root).unwrap();
    ActiveMod {
        name: root.file_name().unwrap().to_string_lossy().into_owned(),
        sha256: "-".into(),
        root: Some(root.to_path_buf()),
        options: default_options(&d.options),
        detection: Some(d),
        strict_shadowing: false,
    }
}

fn read(vfs: &VirtualInstall, path: &str) -> Vec<u8> {
    vfs.read(path)
        .unwrap()
        .unwrap_or_else(|| panic!("{path} missing"))
}

fn errors(plan: &Plan) -> Vec<String> {
    plan.mods
        .iter()
        .flat_map(|m| m.log.entries.iter())
        .filter(|e| e.level == cotoroid_mods::patcher::LogLevel::Error)
        .map(|e| e.message.clone())
        .collect()
}

#[test]
fn file_entries_skip_existing_files_and_replace_entries_overwrite() {
    let fx = Fx::new();
    let m = fx.patcher(
        "pm",
        "[InstallList]\ninstall_folder0=Override\n[install_folder0]\nFile0=base_a.tga\nReplace0=base_b.tga\nFile1=new.tga\n",
        &[
            ("base_a.tga", b"mod a".to_vec()),
            ("base_b.tga", b"mod b".to_vec()),
            ("NEW.TGA", b"mod new".to_vec()),
        ],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
    assert_eq!((plan.mods[0].ops, plan.mods[0].skips), (2, 1));
    assert_eq!(read(&vfs, "override/base_a.tga"), b"base a");
    assert_eq!(read(&vfs, "override/base_b.tga"), b"mod b");
    assert_eq!(read(&vfs, "Override/New.tga"), b"mod new");
    assert!(plan.conflicts.contains(&Conflict::FileSkipped {
        path: "override/base_a.tga".into(),
        r#mod: "pm".into(),
        existing_from: None,
    }));
    // Unchanged mod files are not copied: they point at the mod's folder.
    match &vfs.overlay()["override/new.tga"] {
        Node::File { content } => assert!(matches!(
            content.source,
            cotoroid_mods::vfs::Source::External { .. }
        )),
        other => panic!("{other:?}"),
    }
}

#[test]
fn install_into_capsules_from_base_rims_base_mods_and_earlier_installs() {
    let fx = Fx::new();
    // An earlier mod installs a whole module.
    let whole = fx.loose(
        "001 whole",
        &[(
            "modules/m03.mod",
            erf(
                ErfKind::Mod,
                &[("m03", "are", b"are3"), ("talk", "dlg", b"m03 dlg")],
            ),
        )],
    );
    let m = fx.patcher(
        "002 patch",
        "[InstallList]\nf0=Modules\\m01.mod\nf1=Modules\\m03.mod\nf2=Modules\\m05.mod\nf3=Modules\\nope.erf\n\
         [f0]\nReplace0=talk.dlg\n[f1]\nFile0=talk.dlg\nFile1=extra.uti\n[f2]\nFile0=extra.uti\n[f3]\nFile0=extra.uti\n",
        &[("talk.dlg", b"mod dlg".to_vec()), ("extra.uti", b"mod uti".to_vec())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&whole), active(&m)]);
    let report = &plan.mods[1];
    // m01.mod did not exist: built from the two RIMs, then patched.
    assert_eq!(
        vfs.capsule_read("modules/m01.mod", "talk", 2029)
            .unwrap()
            .unwrap(),
        b"mod dlg"
    );
    assert_eq!(
        vfs.capsule_read("modules/m01.mod", "guard", 2027)
            .unwrap()
            .unwrap(),
        b"utc"
    );
    // m03.mod exists only because the earlier mod installed it: File# skips
    // the entry it has, adds the one it lacks.
    assert_eq!(
        vfs.capsule_read("modules/m03.mod", "talk", 2029)
            .unwrap()
            .unwrap(),
        b"m03 dlg"
    );
    assert_eq!(
        vfs.capsule_read("modules/m03.mod", "extra", 2025)
            .unwrap()
            .unwrap(),
        b"mod uti"
    );
    // m05.mod is in the base.
    assert_eq!(
        vfs.capsule_read("modules/m05.mod", "extra", 2025)
            .unwrap()
            .unwrap(),
        b"mod uti"
    );
    assert_eq!(
        vfs.capsule_read("modules/m05.mod", "m05", 2012)
            .unwrap()
            .unwrap(),
        b"are5"
    );
    // A missing non-.mod capsule is an error for that file only.
    assert_eq!(report.errors, 1, "{:?}", errors(&plan));
    assert_eq!(report.status, ModStatus::Errors);
    assert_eq!((report.ops, report.skips), (3, 1));
    // The serialised capsule holds everything.
    let back = Erf::parse(&vfs.materialize("modules/m01.mod").unwrap().unwrap()).unwrap();
    assert_eq!(back.header.kind, ErfKind::Mod);
    assert_eq!(back.resources.len(), 3);
    assert!(plan.conflicts.iter().any(|c| matches!(c, Conflict::FileSkipped { path, existing_from: Some(w), .. } if path == "modules/m03.mod/talk.dlg" && w == "001 whole")));
}

#[test]
fn tlk_appends_feed_strref_tokens_used_by_later_lists() {
    let fx = Fx::new();
    let mut ssf = Ssf::new_empty();
    ssf.slots[3] = 5;
    let m = fx.patcher(
        "voices",
        "[TLKList]\nStrRef0=1\nStrRef1=0\n[SSFList]\nFile0=hero.ssf\n[hero.ssf]\nBattlecry 1=StrRef0\nBattlecry 2=StrRef1\nDeath=-1\n",
        &[
            ("append.tlk", tlk(&["first new", "second new"])),
            ("hero.ssf", ssf.to_bytes().unwrap()),
        ],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
    assert_eq!(
        tlk_texts(&read(&vfs, "dialog.tlk")),
        ["zero", "one", "two", "second new", "first new"]
    );
    let out = Ssf::parse(&read(&vfs, "override/hero.ssf")).unwrap();
    assert_eq!(out.slots[0], 3);
    assert_eq!(out.slots[1], 4);
    assert_eq!(out.slots[3], 5);
    assert_eq!(out.slots[15], STRREF_NONE);
}

#[test]
fn a_whole_tlk_replacement_is_appended_to_by_a_later_mod() {
    let fx = Fx::new();
    let fixes = fx.loose(
        "001 dialogue fixes",
        &[("dialog.tlk", tlk(&["Zero!", "One!", "Two!", "Three!"]))],
    );
    let m = fx.patcher(
        "002 appender",
        "[TLKList]\nStrRef7=0\n[SSFList]\nFile0=x.ssf\n[x.ssf]\nSearch=StrRef7\n",
        &[
            ("append.tlk", tlk(&["appended"])),
            ("x.ssf", Ssf::new_empty().to_bytes().unwrap()),
        ],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&fixes), active(&m)]);
    assert!(plan.refusals().is_empty(), "{:?}", errors(&plan));
    assert_eq!(
        tlk_texts(&read(&vfs, "dialog.tlk")),
        ["Zero!", "One!", "Two!", "Three!", "appended"]
    );
    assert_eq!(
        Ssf::parse(&read(&vfs, "override/x.ssf")).unwrap().slots[21],
        4
    );
    assert!(plan.conflicts.contains(&Conflict::Overwrite {
        path: "dialog.tlk".into(),
        mods: vec!["001 dialogue fixes".into(), "002 appender".into()],
    }));

    // In the other order the replacement discards the append.
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m), active(&fixes)]);
    assert_eq!(
        tlk_texts(&read(&vfs, "dialog.tlk")),
        ["Zero!", "One!", "Two!", "Three!"]
    );
    assert!(
        plan.conflicts
            .iter()
            .any(|c| matches!(c, Conflict::Overwrite { path, .. } if path == "dialog.tlk"))
    );
    // ...and says so first, naming the mod whose edits were lost.
    assert_eq!(
        plan.conflicts.first(),
        Some(&Conflict::PatchesLost {
            path: "dialog.tlk".into(),
            r#mod: "001 dialogue fixes".into(),
            lost_from: vec!["002 appender".into()],
        })
    );
}

#[test]
fn edits_lost_only_when_a_whole_file_follows_a_patch() {
    let fx = Fx::new();
    let fixes = fx.loose(
        "001 dialogue fixes",
        &[("dialog.tlk", tlk(&["Zero!", "One!", "Two!", "Three!"]))],
    );
    let other = fx.loose(
        "003 other fixes",
        &[("dialog.tlk", tlk(&["A", "B", "C", "D"]))],
    );
    let m = fx.patcher(
        "002 appender",
        "[TLKList]\nStrRef7=0\n",
        &[("append.tlk", tlk(&["appended"]))],
    );
    // Loose then loose: a plain overwrite, no lost edits.
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&fixes), active(&other)]);
    assert!(
        !plan
            .conflicts
            .iter()
            .any(|c| matches!(c, Conflict::PatchesLost { .. }))
    );
    // Loose, patch, loose: the patch's edits are lost; once reported, a
    // further whole write reports nothing new.
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&fixes), active(&m), active(&other)]);
    let lost: Vec<_> = plan
        .conflicts
        .iter()
        .filter(|c| matches!(c, Conflict::PatchesLost { .. }))
        .collect();
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(matches!(lost[0], Conflict::PatchesLost { r#mod, .. } if r#mod == "003 other fixes"));
}

#[test]
fn the_later_mod_wins_and_order_matters() {
    let fx = Fx::new();
    let a = fx.loose("a", &[("Override/same.txi", b"from a".to_vec())]);
    let b = fx.loose("b", &[("Override/same.txi", b"from b".to_vec())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&a), active(&b)]);
    assert_eq!(read(&vfs, "override/same.txi"), b"from b");
    assert_eq!(plan.mods[0].conflicts, 1);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&b), active(&a)]);
    assert_eq!(read(&vfs, "override/same.txi"), b"from a");
    assert!(plan.conflicts.contains(&Conflict::Overwrite {
        path: "override/same.txi".into(),
        mods: vec!["b".into(), "a".into()],
    }));
}

#[test]
fn texture_shadowing_drops_the_earlier_type_unless_strict() {
    let fx = Fx::new();
    let old = fx.loose("001 old", &[("Override/leaf.tpc", b"tpc".to_vec())]);
    let new = fx.loose(
        "002 new",
        &[
            ("Override/leaf.tga", b"tga".to_vec()),
            ("Override/base_a.tpc", b"tpc".to_vec()),
        ],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&old), active(&new)]);
    assert!(!vfs.exists("override/leaf.tpc"));
    assert_eq!(read(&vfs, "override/leaf.tga"), b"tga");
    assert!(plan.conflicts.contains(&Conflict::ShadowDropped {
        dropped: "override/leaf.tpc".into(),
        by: "override/leaf.tga".into(),
        r#mod: "002 new".into(),
        earlier: "001 old".into(),
    }));
    // A base file is never dropped, only reported.
    assert!(vfs.exists("override/base_a.tga"));
    assert!(plan.conflicts.iter().any(|c| matches!(c, Conflict::ShadowKept { kept, because: KeptBecause::BaseFile, .. } if kept == "override/base_a.tga")));

    let mut strict = active(&new);
    strict.strict_shadowing = true;
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&old), strict]);
    assert!(vfs.exists("override/leaf.tpc"));
    assert!(vfs.exists("override/leaf.tga"));
    assert!(plan.conflicts.iter().any(|c| matches!(c, Conflict::ShadowKept { kept, because: KeptBecause::Strict, earlier: Some(e), .. } if kept == "override/leaf.tpc" && e == "001 old")));
}

#[test]
fn override_type_warns_or_renames() {
    let fx = Fx::new();
    let warn = fx.patcher(
        "warn",
        "[InstallList]\nf0=Modules\\m05.mod\n[f0]\nFile0=shadow.dlg\n",
        &[("shadow.dlg", b"capsule dlg".to_vec())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&warn)]);
    assert!(plan.conflicts.iter().any(
        |c| matches!(c, Conflict::OverrideType { action, renamed_to: None, .. } if action == "warn")
    ));
    assert!(vfs.exists("override/shadow.dlg"));

    let rename = fx.patcher(
        "rename",
        "[InstallList]\nf0=Modules\\m05.mod\n[f0]\nFile0=shadow.dlg\n[shadow.dlg]\n!OverrideType=rename\n",
        &[("shadow.dlg", b"capsule dlg".to_vec())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&rename)]);
    assert!(!vfs.exists("override/shadow.dlg"));
    assert_eq!(read(&vfs, "override/old_shadow.dlg"), b"override dlg");
    assert!(plan.conflicts.iter().any(|c| matches!(c, Conflict::OverrideType { renamed_to: Some(r), .. } if r == "override/old_shadow.dlg")));
}

#[test]
fn a_failed_compile_is_an_error_and_bad_inis_are_never_half_applied() {
    let fx = Fx::new();
    let compile = fx.patcher(
        "scripts",
        "[InstallList]\nf0=Override\n[f0]\nFile0=a.tga\n[CompileList]\nFile0=k_x.nss\n",
        &[
            ("a.tga", b"a".to_vec()),
            ("k_x.nss", b"void main(){}".to_vec()),
        ],
    );
    let broken = fx.patcher(
        "broken",
        "[InstallList]\nf0=Override\n[f0]\nFile0=b.tga\n[TLKList]\nBogus=1\n",
        &[("b.tga", b"b".to_vec())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&compile), active(&broken)]);
    // The synthetic base has no nwscript.nss, so the compile fails: an
    // error, while the rest of the mod applies, as in HoloPatcher.
    assert_eq!(plan.mods[0].status, ModStatus::Errors);
    assert!(matches!(plan.mods[1].status, ModStatus::Refused(_)));
    assert!(vfs.exists("override/a.tga") && !vfs.exists("override/b.tga"));
    assert!(!vfs.exists("override/k_x.ncs"));
    assert_eq!(plan.refusals().len(), 2);
}

#[test]
fn a_broken_2da_blocks_the_apply_and_gff_lookup_finds_the_capsule() {
    let fx = Fx::new();
    let m = fx.patcher(
        "tables",
        "[2DAList]\nT0=spells.2da\n[spells.2da]\nChangeRow0=c\n[c]\nRowIndex=0\nlabel=x\n\
         [GFFList]\nF0=talk.dlg\n[talk.dlg]\n!Destination=Modules\\m01.mod\nTag=x\n",
        &[("spells.2da", b"2DA V2.b".to_vec())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    let errs = errors(&plan);
    assert!(errs.iter().any(|e| e.contains("spells.2da")), "{errs:?}");
    assert!(
        !errs.iter().any(|e| e.contains("not implemented yet")),
        "{errs:?}"
    );
    assert!(plan.mods[0].blocks_apply());
    // The GFF lookup found the entry inside the module built from the RIMs.
    assert!(vfs.exists("modules/m01.mod"));
}

#[test]
fn required_files_are_checked_against_the_virtual_install() {
    let fx = Fx::new();
    let ini = "[Settings]\nRequired=needed.2da\nRequiredMsg=Install the base mod first.\n\
               [InstallList]\nf0=Override\n[f0]\nFile0=c.tga\n";
    let m = fx.patcher("needs", ini, &[("c.tga", b"c".to_vec())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert!(errors(&plan)[0].contains("Install the base mod first."));
    assert!(!vfs.exists("override/c.tga"));

    let provider = fx.loose("provider", &[("Override/needed.2da", b"2da".to_vec())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&provider), active(&m)]);
    assert!(plan.refusals().is_empty(), "{:?}", errors(&plan));
    assert!(vfs.exists("override/c.tga"));
}

#[test]
fn row_caps_hold_for_kotor_i_only() {
    let fx = Fx::new();
    let mut table = String::from("2DA V2.0\n\nlabel\n");
    for i in 0..256 {
        table.push_str(&format!("{i} x\n"));
    }
    let bytes = cotoroid_formats::twoda::TwoDa::parse(table.as_bytes())
        .unwrap()
        .to_binary()
        .unwrap();
    let m = fx.patcher(
        "one more",
        "[2DAList]\nT0=placeables.2da\n[placeables.2da]\nAddRow0=r\n[r]\nlabel=x\n",
        &[("placeables.2da", bytes)],
    );
    let plan = resolve_for(&mut fx.vfs(), &[active(&m)], None, GameId::K1);
    assert!(errors(&plan)[0].contains("max row count of 256"));
    let mut vfs = fx.vfs();
    let plan = resolve_for(&mut vfs, &[active(&m)], None, GameId::K2);
    assert!(plan.refusals().is_empty(), "{:?}", errors(&plan));
    assert!(vfs.exists("override/placeables.2da"));
}

#[test]
fn a_required_message_without_a_file_does_not_stop_the_mod() {
    let fx = Fx::new();
    let ini = "[Settings]\nRequiredMsg=Install the base mod first.\n\
               [InstallList]\nf0=Override\n[f0]\nFile0=c.tga\n";
    let m = fx.patcher("message only", ini, &[("c.tga", b"c".to_vec())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert!(plan.refusals().is_empty(), "{:?}", errors(&plan));
    assert_eq!(plan.mods[0].warnings, 1);
    assert!(vfs.exists("override/c.tga"));
}

#[test]
fn a_missing_required_file_shows_the_message_of_its_own_number() {
    let fx = Fx::new();
    let ini = "[Settings]\nRequiredMsg=stray\nRequired1=needed.2da\nRequiredMsg1=for file one\n\
               [InstallList]\nf0=Override\n[f0]\nFile0=c.tga\n";
    let m = fx.patcher("numbered", ini, &[("c.tga", b"c".to_vec())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert!(
        errors(&plan)[0].contains("for file one"),
        "{:?}",
        errors(&plan)
    );
    assert!(!vfs.exists("override/c.tga"));
}

// ------------------------------------------------------------ through the manager

fn manager(fx: &Fx) -> ModManager {
    ModManager::new(
        Some(&fx.mods()),
        &fx.cache(),
        &fx.dir.path().join("config/mods.toml"),
    )
}

#[test]
fn fingerprint_is_stable_ignores_names_and_follows_options() {
    let fx = Fx::new();
    fx.loose(
        "001 groups",
        &[
            ("A/Override/a.txi", b"a".to_vec()),
            ("B/Override/b.txi", b"b".to_vec()),
        ],
    );
    fx.loose("002 plain", &[("Override/p.txi", b"p".to_vec())]);
    let mgr = manager(&fx);
    let first = mgr.plan(&fx.base(), None).unwrap();
    let again = mgr.plan(&fx.base(), None).unwrap();
    assert_eq!(first.fingerprint, again.fingerprint);
    assert!(first.vfs.exists("override/a.txi") && first.vfs.exists("override/b.txi"));

    mgr.set_options("001", &[]).unwrap();
    fs::rename(fx.mods().join("002 plain"), fx.mods().join("002 renamed")).unwrap();
    let renamed = mgr.plan(&fx.base(), None).unwrap();
    // Options changed: a different set.
    assert_ne!(renamed.fingerprint, first.fingerprint);
    assert!(!renamed.vfs.exists("override/a.txi"));
    mgr.set_options("001", &["A".into(), "B".into()]).unwrap();
    let back = mgr.plan(&fx.base(), None).unwrap();
    // Same bytes under a new name and the old options: the first fingerprint.
    assert_eq!(back.fingerprint, first.fingerprint);
}

#[test]
fn apply_writes_a_deterministic_index_and_refuses_unless_partial() {
    let fx = Fx::new();
    fx.loose("001 tex", &[("Override/t.tga", b"t".to_vec())]);
    fx.patcher(
        "002 tlk",
        "[TLKList]\nStrRef0=0\n",
        &[("append.tlk", tlk(&["added"]))],
    );
    let mgr = manager(&fx);
    let one = mgr.apply(&fx.base(), None, false).unwrap();
    let text = fs::read_to_string(&one.index_path).unwrap();
    assert!(one.index_path.ends_with(format!(
        "mods/resolved/{}/index.json",
        one.resolved.fingerprint.id
    )));
    let two = mgr.apply(&fx.base(), None, false).unwrap();
    assert_eq!(text, fs::read_to_string(&two.index_path).unwrap());
    let index: cotoroid_mods::vfs::ResolvedIndex = serde_json::from_str(&text).unwrap();
    assert_eq!(index.fingerprint, one.resolved.fingerprint.sha256);
    assert_eq!(
        index.files.keys().collect::<Vec<_>>(),
        ["dialog.tlk", "override/t.tga"]
    );
    // The patched TLK is a saved blob.
    let blobs = fx.cache().join("mods/blobs");
    assert!(blobs.is_dir());

    fx.patcher(
        "003 scripts",
        "[CompileList]\nFile0=a.nss\n",
        &[("a.nss", b"x".to_vec())],
    );
    match mgr.apply(&fx.base(), None, false) {
        Err(Error::Refused { mods, plan }) => {
            assert_eq!(mods, ["003 scripts"]);
            assert_eq!(plan.mods[2].status, ModStatus::Errors);
        }
        other => panic!("{other:?}"),
    }
    let partial = mgr.apply(&fx.base(), None, true).unwrap();
    assert!(partial.index_path.is_file());
    assert_ne!(partial.resolved.fingerprint, one.resolved.fingerprint);
}

#[test]
fn a_kotor_ii_game_number_with_no_folder_lookup_still_applies() {
    // Real KotOR I mods ship `LookupGameNumber=2` with `LookupGameFolder=0`;
    // the number only counts when the folder is looked up.
    let fx = Fx::new();
    let ini = "[Settings]
LookupGameFolder=0
LookupGameNumber=2
\n               [InstallList]
f0=Override
[f0]
File0=c.tga
";
    let m = fx.patcher("k2number", ini, &[("c.tga", b"c".to_vec())]);
    let mut vfs = fx.vfs();
    let plan = resolve_for(&mut vfs, &[active(&m)], None, GameId::K1);
    assert!(plan.refusals().is_empty(), "{:?}", errors(&plan));
    assert!(vfs.exists("override/c.tga"));
    assert!(errors(&plan).is_empty());
}

#[test]
fn a_later_module_write_drops_an_earlier_mods_override_copy() {
    let fx = Fx::new();
    let old = fx.loose("001 old", &[("Override/fixed.dlg", b"old fix".to_vec())]);
    let newer = fx.patcher(
        "002 newer",
        "[InstallList]\nf0=Modules\\m05.mod\n[f0]\nReplace0=fixed.dlg\n",
        &[("fixed.dlg", b"newer fix".to_vec())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&old), active(&newer)]);
    assert!(plan.refusals().is_empty(), "{:?}", errors(&plan));
    assert!(!vfs.exists("override/fixed.dlg"));
    assert!(plan.conflicts.iter().any(|c| matches!(c,
        Conflict::OverrideDropped { dropped, earlier, .. }
            if dropped == "override/fixed.dlg" && earlier == "001 old")));
    assert!(
        !plan
            .conflicts
            .iter()
            .any(|c| matches!(c, Conflict::OverrideType { .. }))
    );

    // Strict: the game's own order is kept, and the patch is reported as shadowed.
    let mut strict = active(&newer);
    strict.strict_shadowing = true;
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&old), strict]);
    assert_eq!(read(&vfs, "override/fixed.dlg"), b"old fix");
    assert!(
        plan.conflicts
            .iter()
            .any(|c| matches!(c, Conflict::OverrideType { action, .. } if action == "warn"))
    );

    // The other way round, the Override copy simply wins as in the game.
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&newer), active(&old)]);
    assert_eq!(read(&vfs, "override/fixed.dlg"), b"old fix");
    assert!(
        !plan
            .conflicts
            .iter()
            .any(|c| matches!(c, Conflict::OverrideDropped { .. }))
    );
}

// ---------------------------------------------------------------- [HACKList]

fn ncs_bytes(len: usize) -> Vec<u8> {
    let mut v = b"NCS V1.0B".to_vec();
    v.resize(len, 0);
    v
}

fn spells_2da(rows: &[(&str, &str)]) -> Vec<u8> {
    let mut t = cotoroid_formats::twoda::TwoDa::new(vec!["label".into(), "num".into()]);
    for (a, b) in rows {
        t.push_row(vec![Some((*a).to_owned()), Some((*b).to_owned())]);
    }
    t.to_binary().unwrap()
}

#[test]
fn hacklist_writes_every_value_kind_and_tokens_from_earlier_lists() {
    let fx = Fx::new();
    let ini = "[TLKList]\nStrRef0=0\n[2DAList]\nT0=s.2da\n[s.2da]\nChangeRow0=c\n[c]\nRowIndex=1\n2DAMEMORY4=num\n\
               [HACKList]\nFile0=k_a.ncs\n[k_a.ncs]\n0x09=u8:171\n0x0A=0x0102\n0x0C=u32:0xDEADBEEF\n\
               16=StrRef0\n20=2DAMEMORY4\n";
    let m = fx.patcher(
        "hack",
        ini,
        &[
            ("append.tlk", tlk(&["new line"])),
            ("s.2da", spells_2da(&[("a", "1"), ("b", "300")])),
            ("k_a.ncs", ncs_bytes(32)),
        ],
    );
    let mut vfs = fx.vfs();
    // The 2DA must exist in the install to be patched.
    let base_2da = fx.base().join("Override/s.2da");
    write(&base_2da, spells_2da(&[("a", "1"), ("b", "300")]));
    drop(vfs);
    vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
    let out = read(&vfs, "override/k_a.ncs");
    assert_eq!(&out[..9], b"NCS V1.0B");
    assert_eq!(out[9], 171);
    assert_eq!(&out[10..12], &[0x01, 0x02]);
    assert_eq!(&out[12..16], &[0xDE, 0xAD, 0xBE, 0xEF]);
    // StrRef0 is the first appended entry: dialog.tlk had three.
    assert_eq!(&out[16..20], &3_i32.to_be_bytes());
    assert_eq!(&out[20..24], &300_i32.to_be_bytes());
}

#[test]
fn hacklist_errors_are_logged_and_leave_no_file() {
    let fx = Fx::new();
    let m = fx.patcher(
        "hackbad",
        "[HACKList]\nFile0=a.ncs\nFile1=b.ncs\nFile2=missing.ncs\n[a.ncs]\n0x10=1\n[b.ncs]\n0=u8:300\n[missing.ncs]\n0=1\n",
        &[("a.ncs", ncs_bytes(8)), ("b.ncs", ncs_bytes(8))],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    let errs = errors(&plan);
    assert_eq!(errs.len(), 3, "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("outside")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("does not fit")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("missing.ncs")), "{errs:?}");
    assert!(!vfs.exists("override/a.ncs") && !vfs.exists("override/b.ncs"));
}

#[test]
fn hacklist_undefined_token_and_bad_line() {
    let fx = Fx::new();
    let undefined = fx.patcher(
        "hacktok",
        "[HACKList]\nFile0=a.ncs\n[a.ncs]\n0=StrRef9\n",
        &[("a.ncs", ncs_bytes(8))],
    );
    let bad = fx.patcher(
        "hackline",
        "[HACKList]\nFile0=a.ncs\n[a.ncs]\nzz=1\n",
        &[("a.ncs", ncs_bytes(8))],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&undefined), active(&bad)]);
    assert!(
        errors(&plan).iter().any(|e| e.contains("StrRef9")),
        "{:?}",
        errors(&plan)
    );
    assert!(matches!(plan.mods[1].status, ModStatus::Refused(_)));
    assert!(!vfs.exists("override/a.ncs"));
}

#[test]
fn hacklist_patches_the_existing_override_file_unless_replace() {
    let fx = Fx::new();
    // Existing script in the install: 0xAA everywhere.
    write(&fx.base().join("Override/k_e.ncs"), vec![0xAA; 8]);
    let patch = fx.patcher(
        "hackpatch",
        "[HACKList]\nFile0=k_e.ncs\n[k_e.ncs]\n0=u8:1\n",
        &[("k_e.ncs", vec![0xBB; 8])],
    );
    let replace = fx.patcher(
        "hackreplace",
        "[HACKList]\nReplace0=k_e.ncs\n[k_e.ncs]\n7=u8:2\n",
        &[("k_e.ncs", vec![0xBB; 8])],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&patch)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
    assert_eq!(
        read(&vfs, "override/k_e.ncs"),
        [1, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA]
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&replace)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
    assert_eq!(
        read(&vfs, "override/k_e.ncs"),
        [0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 2]
    );
}

#[test]
fn a_failed_compile_does_not_stop_the_hacklist() {
    let fx = Fx::new();
    let m = fx.patcher(
        "both",
        "[CompileList]\nFile0=a.nss\n[HACKList]\nFile0=b.ncs\n[b.ncs]\n0=1\n",
        &[("a.nss", b"x".to_vec()), ("b.ncs", ncs_bytes(8))],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert_eq!(plan.mods[0].status, ModStatus::Errors);
    assert!(!vfs.exists("override/a.ncs"));
    assert!(vfs.exists("override/b.ncs"));
}

const GAME_INI: &str = "[Settings]\nLookupGameFolder=1\nLookupGameNumber=GAMENO\n[InstallList]\ninstall_folder0=Override\n[install_folder0]\nReplace0=base_b.tga\n";

fn game_mod(fx: &Fx, name: &str, number: &str) -> PathBuf {
    fx.patcher(
        name,
        &GAME_INI.replace("GAMENO", number),
        &[("base_b.tga", b"mod b".to_vec())],
    )
}

#[test]
fn lookup_game_number_2_is_refused_on_k1_and_accepted_on_k2() {
    let fx = Fx::new();
    let m = game_mod(&fx, "for_two", "2");
    let plan = resolve_for(&mut fx.vfs(), &[active(&m)], None, GameId::K1);
    assert!(
        matches!(plan.mods[0].status, ModStatus::Refused(_)),
        "{:?}",
        plan.mods[0].status
    );
    assert!(
        errors(&plan).iter().any(|e| e.contains("KotOR II")),
        "{:?}",
        errors(&plan)
    );
    let plan = resolve_for(&mut fx.vfs(), &[active(&m)], None, GameId::K2);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
}

#[test]
fn lookup_game_number_1_is_refused_on_k2_and_absent_is_not_checked() {
    let fx = Fx::new();
    let one = game_mod(&fx, "for_one", "1");
    let plan = resolve_for(&mut fx.vfs(), &[active(&one)], None, GameId::K2);
    assert!(matches!(plan.mods[0].status, ModStatus::Refused(_)));
    let plan = resolve_for(&mut fx.vfs(), &[active(&one)], None, GameId::K1);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        errors(&plan)
    );
    let none = fx.patcher(
        "no_number",
        "[InstallList]\ninstall_folder0=Override\n[install_folder0]\nReplace0=base_b.tga\n",
        &[("base_b.tga", b"mod b".to_vec())],
    );
    for game in GameId::ALL {
        let plan = resolve_for(&mut fx.vfs(), &[active(&none)], None, game);
        assert_eq!(
            plan.mods[0].status,
            ModStatus::Applied,
            "{:?}",
            errors(&plan)
        );
    }
}

#[test]
fn k2_manager_keeps_its_cache_where_it_is_given() {
    let m = ModManager::new(None, Path::new("c/k2"), Path::new("l.toml")).with_game(GameId::K2);
    assert_eq!(m.game, GameId::K2);
    assert_eq!(m.cache_root, Path::new("c/k2"));
}
