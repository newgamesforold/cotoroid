// SPDX-License-Identifier: GPL-3.0-or-later
//! Script helpers of the mod manager (ADR-0054, M5): resolver order, token pass, nwscript.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_mods::patcher::memory::{Memory2daValue, PatcherMemory};
use cotoroid_mods::patcher::model::GffPath;
use cotoroid_mods::scripts::{
    BaseGame, IncludeLayer, ModIncludeResolver, PreparedScripts, RES_TYPE_NSS, ScriptError,
    compare_nwscript, nwscript_for, substitute_tokens,
};
use cotoroid_mods::vfs::VirtualInstall;
use cotoroid_nsc::IncludeResolver;

const NWSCRIPT: &[u8] =
    b"// nwscript\nint TRUE = 1;\nvoid PrintString(string sString);\nint GetX(object o);\n";

/// A synthetic base install: `chitin.key` + `data/scripts.bif` holding the given `.nss` files.
fn make_base(root: &Path, scripts: &[(&str, &[u8])]) {
    fs::create_dir_all(root.join("data")).unwrap();
    let bif = Bif {
        resources: scripts
            .iter()
            .map(|(_, d)| BifResource {
                res_type: u32::from(RES_TYPE_NSS),
                data: d.to_vec(),
            })
            .collect(),
    };
    fs::write(root.join("data/scripts.bif"), bif.to_bytes().unwrap()).unwrap();
    let key = KeyFile {
        build_year: 103,
        build_day: 1,
        bifs: vec![KeyBifEntry {
            file_size: 0,
            name: "data\\scripts.bif".into(),
            drives: 1,
        }],
        resources: scripts
            .iter()
            .enumerate()
            .map(|(i, (n, _))| KeyEntry {
                resref: ResRef16::new(n).unwrap(),
                res_type: RES_TYPE_NSS,
                resource_id: KeyEntry::make_id(0, u32::try_from(i).unwrap()),
            })
            .collect(),
    };
    fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
}

fn memory() -> PatcherMemory {
    let mut m = PatcherMemory::default();
    m.memory_2da
        .insert(5, Memory2daValue::Text("42".to_owned()));
    m.memory_2da
        .insert(12, Memory2daValue::Text("row".to_owned()));
    m.memory_str.insert(3, 1234);
    m
}

#[test]
fn tokens_replace_both_kinds_many_per_file() {
    let src = b"int a = #2DAMEMORY5#; int b = #StrRef3#; int c = #2DAMEMORY5#; string s = \"#2DAMEMORY12#\";";
    let out = substitute_tokens(src, &memory(), "t.nss").unwrap();
    assert_eq!(
        out,
        b"int a = 42; int b = 1234; int c = 42; string s = \"row\";".to_vec()
    );
}

#[test]
fn tokens_leading_zeros_and_case_and_near_misses() {
    let src = b"#2DAMEMORY05# #2damemory5# #2DAMEMORY# #2DAMEMORY5 #StrRef03#";
    let out = substitute_tokens(src, &memory(), "t.nss").unwrap();
    assert_eq!(
        out,
        b"42 #2damemory5# #2DAMEMORY# #2DAMEMORY5 1234".to_vec()
    );
}

#[test]
fn tokens_unknown_is_an_error() {
    let err = substitute_tokens(b"x #2DAMEMORY99#", &memory(), "a.nss").unwrap_err();
    assert!(matches!(err, ScriptError::UndefinedToken { ref token, .. } if token == "2DAMEMORY99"));
    let err = substitute_tokens(b"x #StrRef7#", &memory(), "a.nss").unwrap_err();
    assert!(matches!(err, ScriptError::UndefinedToken { ref token, .. } if token == "StrRef7"));
}

#[test]
fn tokens_field_path_is_an_error() {
    let mut m = memory();
    m.memory_2da
        .insert(1, Memory2daValue::FieldPath(GffPath(vec!["a".into()])));
    let err = substitute_tokens(b"#2DAMEMORY1#", &m, "a.nss").unwrap_err();
    assert!(matches!(err, ScriptError::FieldPathToken { .. }));
}

#[test]
fn tokens_self_referential_value_stops() {
    let mut m = PatcherMemory::default();
    m.memory_2da
        .insert(1, Memory2daValue::Text("#2DAMEMORY1#".to_owned()));
    let err = substitute_tokens(b"#2DAMEMORY1#", &m, "a.nss").unwrap_err();
    assert!(matches!(err, ScriptError::RunawaySubstitution { .. }));
}

#[test]
fn tokens_chain_through_values() {
    let mut m = PatcherMemory::default();
    m.memory_2da
        .insert(1, Memory2daValue::Text("#2DAMEMORY2#".to_owned()));
    m.memory_2da
        .insert(2, Memory2daValue::Text("ok".to_owned()));
    assert_eq!(substitute_tokens(b"#2DAMEMORY1#", &m, "a").unwrap(), b"ok");
}

#[test]
fn latin1_bytes_survive() {
    let src: Vec<u8> = vec![b'/', b'/', b' ', 0xE9, 0xFF, 0x80, b'\n', b'#', b'x', 0x93];
    let out = substitute_tokens(&src, &memory(), "a.nss").unwrap();
    assert_eq!(out, src);
    // A value with a non-ASCII character becomes its Windows-1252 byte.
    let mut m = PatcherMemory::default();
    m.memory_2da
        .insert(1, Memory2daValue::Text("caf\u{e9}\u{20ac}".to_owned()));
    assert_eq!(
        substitute_tokens(b"[#2DAMEMORY1#]", &m, "a").unwrap(),
        vec![b'[', b'c', b'a', b'f', 0xE9, 0x80, b']']
    );
}

#[test]
fn prepare_reads_top_level_nss_only_and_substitutes() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.NSS"), b"int x = #2DAMEMORY5#;\xE9").unwrap();
    fs::write(dir.path().join("inc.nss"), b"// inc").unwrap();
    fs::write(dir.path().join("readme.txt"), b"no").unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub/deep.nss"), b"no").unwrap();
    let prepared = PreparedScripts::prepare(dir.path(), &memory()).unwrap();
    assert_eq!(prepared.len(), 2);
    let main = prepared.get("main").unwrap();
    assert_eq!(main.file_name, "Main.NSS");
    assert_eq!(main.bytes, b"int x = 42;\xE9".to_vec());
    assert!(prepared.get("deep").is_none());
    assert!(prepared.nwscript_to_install().is_none());
    fs::write(dir.path().join("nwscript.nss"), NWSCRIPT).unwrap();
    let prepared = PreparedScripts::prepare(dir.path(), &memory()).unwrap();
    assert_eq!(prepared.nwscript_to_install().unwrap().bytes, NWSCRIPT);
}

#[test]
fn prepare_reports_undefined_token() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.nss"), b"#StrRef9#").unwrap();
    assert!(matches!(
        PreparedScripts::prepare(dir.path(), &memory()),
        Err(ScriptError::UndefinedToken { .. })
    ));
}

#[test]
fn base_game_reads_nss_from_a_synthetic_bif() {
    let dir = tempfile::tempdir().unwrap();
    make_base(
        dir.path(),
        &[("k_inc", b"// base k_inc"), ("nwscript", NWSCRIPT)],
    );
    let base = BaseGame::new(dir.path());
    assert!(base.is_available());
    assert_eq!(base.read_nss("K_INC").unwrap(), b"// base k_inc");
    assert_eq!(base.read_nss("nwscript").unwrap(), NWSCRIPT);
    assert!(base.read_nss("nothing").is_none());
    assert!(base.read("k_inc", 2010).is_none());
}

#[test]
fn missing_chitin_key_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let base = BaseGame::new(dir.path());
    assert!(!base.is_available());
    assert!(base.read_nss("k_inc").is_none());
    let base = BaseGame::new(&dir.path().join("does_not_exist"));
    assert!(base.read_nss("k_inc").is_none());
    // A garbage key is also just None.
    fs::write(dir.path().join("chitin.key"), b"junk").unwrap();
    assert!(BaseGame::new(dir.path()).read_nss("k_inc").is_none());
}

#[test]
fn resolver_order_mod_over_overlay_over_base() {
    let base_dir = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    make_base(
        base_dir.path(),
        &[
            ("shared", b"// base shared"),
            ("only_base", b"// base only"),
            ("over_vs_base", b"// base over"),
        ],
    );
    let mut vfs = VirtualInstall::open(base_dir.path(), cache.path()).unwrap();
    vfs.write("Override/Shared.nss", b"// overlay shared".to_vec())
        .unwrap();
    vfs.write("override/over_vs_base.nss", b"// overlay over".to_vec())
        .unwrap();
    let mods =
        PreparedScripts::from_scripts([("Shared.nss".to_owned(), b"// mod shared".to_vec())]);
    let base = BaseGame::new(base_dir.path());
    let r = ModIncludeResolver::new(&mods, Some(&vfs), Some(&base));

    assert_eq!(
        r.resolve_layer("shared"),
        Some((IncludeLayer::Mod, b"// mod shared".to_vec()))
    );
    // Lowercase normalisation of the name.
    assert_eq!(r.resolve("SHARED").unwrap(), b"// mod shared");
    assert_eq!(
        r.resolve_layer("over_vs_base"),
        Some((IncludeLayer::Overlay, b"// overlay over".to_vec()))
    );
    assert_eq!(
        r.resolve_layer("only_base"),
        Some((IncludeLayer::BaseGame, b"// base only".to_vec()))
    );
    assert!(r.resolve("missing").is_none());

    // Without the upper layers the lower ones answer.
    let none = PreparedScripts::default();
    let r = ModIncludeResolver::new(&none, None, Some(&base));
    assert_eq!(r.resolve("shared").unwrap(), b"// base shared");
    let r = ModIncludeResolver::new(&none, None, None);
    assert!(r.resolve("shared").is_none());
}

#[test]
fn nwscript_for_parses_through_the_resolver() {
    let base_dir = tempfile::tempdir().unwrap();
    make_base(base_dir.path(), &[("nwscript", NWSCRIPT)]);
    let base = BaseGame::new(base_dir.path());
    let none = PreparedScripts::default();
    let r = ModIncludeResolver::new(&none, None, Some(&base));
    let file = nwscript_for(&r).unwrap();
    assert_eq!(file.routines.len(), 2);
    assert_eq!(file.constants.len(), 1);

    let empty = ModIncludeResolver::new(&none, None, None);
    assert!(matches!(
        nwscript_for(&empty),
        Err(ScriptError::NwscriptMissing)
    ));

    let bad = PreparedScripts::from_scripts([("nwscript.nss".to_owned(), b"@@@".to_vec())]);
    let r = ModIncludeResolver::new(&bad, None, None);
    assert!(matches!(nwscript_for(&r), Err(ScriptError::Nwscript(_))));
}

#[test]
fn compare_nwscript_identical_api_and_different() {
    let base_dir = tempfile::tempdir().unwrap();
    make_base(base_dir.path(), &[("nwscript", NWSCRIPT)]);
    let base = BaseGame::new(base_dir.path());

    let same = compare_nwscript(NWSCRIPT, &base).unwrap().unwrap();
    assert!(same.bytes_identical && same.same_api());
    assert_eq!(same.mod_sha256, same.base_sha256);

    // A comment changes the bytes, not the API.
    let mut commented = NWSCRIPT.to_vec();
    commented.extend_from_slice(b"// extra\n");
    let c = compare_nwscript(&commented, &base).unwrap().unwrap();
    assert!(!c.bytes_identical && c.same_api());
    assert_ne!(c.mod_sha256, c.base_sha256);

    // An extra routine changes the API.
    let mut more = NWSCRIPT.to_vec();
    more.extend_from_slice(b"int GetY(object o);\n");
    let m = compare_nwscript(&more, &base).unwrap().unwrap();
    assert!(!m.bytes_identical && !m.routines_identical && m.constants_identical);
    assert_eq!((m.mod_routines, m.base_routines), (3, 2));

    // No base nwscript: nothing to compare with.
    let empty = tempfile::tempdir().unwrap();
    assert!(
        compare_nwscript(NWSCRIPT, &BaseGame::new(empty.path()))
            .unwrap()
            .is_none()
    );
}

/// Read-only look at a real mod against the real install. `KOTOR_GAME_ROOT` and
/// `COTOROID_MOD_TSLPATCHDATA` name the folders; prints hashes and layers only.
#[test]
#[ignore = "needs the private game install and an extracted mod"]
fn real_mod_includes_and_nwscript() {
    let (Ok(game), Ok(data)) = (
        std::env::var("KOTOR_GAME_ROOT"),
        std::env::var("COTOROID_MOD_TSLPATCHDATA"),
    ) else {
        eprintln!("env not set");
        return;
    };
    let base = BaseGame::new(Path::new(&game));
    assert!(base.is_available(), "chitin.key not readable");
    let mods = PreparedScripts::prepare(Path::new(&data), &PatcherMemory::default()).unwrap();
    let r = ModIncludeResolver::new(&mods, None, Some(&base));
    for (stem, s) in mods.iter() {
        let includes: Vec<String> = String::from_utf8_lossy(&s.bytes)
            .lines()
            .filter_map(|l| {
                let l = l.trim_start();
                let rest = l.strip_prefix("#include")?.trim();
                Some(rest.trim_matches('"').to_ascii_lowercase())
            })
            .collect();
        for inc in includes {
            let layer = r.resolve_layer(&inc).map(|(l, _)| l);
            eprintln!("{stem}: include {inc} -> {layer:?}");
        }
    }
    if let Some(nw) = mods.nwscript_to_install() {
        let cmp = compare_nwscript(&nw.bytes, &base).unwrap();
        eprintln!("nwscript compare: {cmp:?}");
    }
}
