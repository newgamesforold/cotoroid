// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `setup` subcommands against synthetic installs in temp dirs. Every command
//! gets `--layout-root`, so nothing touches the real `%LOCALAPPDATA%`.

use crate::common::{run_cli, run_cli_env, stderr, stdout};

use std::fs;
use std::path::Path;

use cotoroid_formats::key::{KeyBifEntry, KeyFile};

fn make_install(root: &Path) {
    fs::create_dir_all(root.join("data")).unwrap();
    fs::create_dir_all(root.join("modules")).unwrap();
    let key = KeyFile {
        build_year: 103,
        build_day: 1,
        bifs: vec![KeyBifEntry {
            file_size: 0,
            name: "data\\a.bif".into(),
            drives: 1,
        }],
        resources: Vec::new(),
    };
    fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
    fs::write(root.join("data").join("a.bif"), b"bif").unwrap();
    let mut tlk = b"TLK V3.0".to_vec();
    tlk.extend_from_slice(&5u32.to_le_bytes());
    tlk.extend_from_slice(&[0; 8]);
    fs::write(root.join("dialog.tlk"), tlk).unwrap();
    fs::write(root.join("modules").join("m.rim"), b"rim").unwrap();
    fs::write(root.join("swkotor.exe"), b"exe").unwrap();
}

fn cli(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut full = vec!["setup", "--layout-root", dir.to_str().unwrap()];
    full.extend_from_slice(args);
    run_cli(dir, dir, &full)
}

/// [`cli`] with KotOR II turned on (the feature flag is off by default).
fn cli_k2(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut full = vec!["setup", "--layout-root", dir.to_str().unwrap()];
    full.extend_from_slice(args);
    run_cli_env(dir, dir, &full, &[("COTOROID_K2", "1")])
}

#[test]
fn check_reports_ok_and_names_what_is_missing() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game");
    make_install(&game);
    let g = game.to_str().unwrap();
    let ok = cli(t.path(), &["check", g, "--json"]);
    assert!(ok.status.success(), "{}", stderr(&ok));
    let v: serde_json::Value = serde_json::from_str(&stdout(&ok)).unwrap();
    assert_eq!(v["module_count"], 1);
    assert_eq!(v["has_executable"], true);

    fs::remove_file(game.join("data").join("a.bif")).unwrap();
    let bad = cli(t.path(), &["check", g]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(stdout(&bad).contains("a.bif"), "{}", stdout(&bad));
}

#[test]
fn override_counts_and_lists() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game");
    fs::create_dir_all(game.join("override").join("sub")).unwrap();
    fs::write(game.join("override").join("a.tpc"), b"1").unwrap();
    fs::write(game.join("override").join("x.nss"), b"1").unwrap();
    fs::write(game.join("override").join("sub").join("b.tpc"), b"1").unwrap();
    let g = game.to_str().unwrap();
    let out = cli(t.path(), &["override", g]);
    let text = stdout(&out);
    assert!(
        text.contains("used: 1") && text.contains("ignored by the game: 1"),
        "{text}"
    );
    assert!(text.contains("in subfolders: 1"), "{text}");
    assert!(!text.contains("a.tpc"));
    let listed = stdout(&cli(t.path(), &["override", g, "--list"]));
    assert!(
        listed.contains("a.tpc") && listed.contains("sub/b.tpc"),
        "{listed}"
    );
}

#[test]
fn make_identities_then_identify_and_deterministic_output() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game");
    make_install(&game);
    let tree = t.path().join("k1cp-tree");
    fs::create_dir_all(tree.join("tslpatchdata")).unwrap();
    fs::write(tree.join("tslpatchdata").join("changes.ini"), "ini").unwrap();
    let manifest = t.path().join("ids.toml");
    let m = manifest.to_str().unwrap();
    let g = game.to_str().unwrap();

    let a = cli(
        t.path(),
        &[
            "make-identities",
            "--out",
            m,
            "--edition",
            "steam",
            "--language",
            "en",
            "--root",
            g,
            "--files",
            "chitin.key,dialog.tlk",
        ],
    );
    assert!(a.status.success(), "{}", stderr(&a));
    let b = cli(
        t.path(),
        &[
            "make-identities",
            "--out",
            m,
            "--k1cp-version",
            "1.10.0",
            "--k1cp-hotfix",
            "1.10.1",
            "--k1cp-release-tree",
            tree.to_str().unwrap(),
        ],
    );
    assert!(b.status.success(), "{}", stderr(&b));
    let first = fs::read_to_string(&manifest).unwrap();
    assert!(
        first.contains("[[edition]]") && first.contains("[[k1cp_archive]]"),
        "{first}"
    );

    // Repeating a step replaces its entry; the file does not change.
    let again = cli(
        t.path(),
        &[
            "make-identities",
            "--out",
            m,
            "--edition",
            "steam",
            "--language",
            "en",
            "--root",
            g,
            "--files",
            "dialog.tlk,chitin.key",
        ],
    );
    assert!(again.status.success());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), first);

    let id = cli(t.path(), &["identify", g, "--manifest", m, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&id)).unwrap();
    assert_eq!(v["edition"], "steam");
    assert_eq!(v["language_id"], 5);
    assert_eq!(v["k1cp"]["state"], "not_found");

    // A K1CP entry from a game folder: `--k1cp-game-root`, not the global
    // `--k1cp-root` (a clash there panicked in clap).
    fs::create_dir_all(game.join("override")).unwrap();
    fs::write(game.join("override").join("cp_marker.ncs"), "k1cp").unwrap();
    let k = cli(
        t.path(),
        &[
            "make-identities",
            "--out",
            m,
            "--k1cp-version",
            "1.10.0",
            "--k1cp-game-root",
            g,
            "--k1cp-files",
            "override/cp_marker.ncs",
        ],
    );
    assert!(k.status.success(), "{}", stderr(&k));
    let id = cli(t.path(), &["identify", g, "--manifest", m, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&id)).unwrap();
    assert_eq!(v["k1cp"]["state"], "found", "{v}");
    assert_eq!(v["k1cp"]["version"], "1.10.0", "{v}");

    // Missing files and missing arguments are errors.
    let bad = cli(
        t.path(),
        &[
            "make-identities",
            "--out",
            m,
            "--edition",
            "x",
            "--root",
            g,
            "--files",
            "nope.bin",
        ],
    );
    assert!(!bad.status.success());
    assert!(stderr(&bad).contains("nope.bin"), "{}", stderr(&bad));
    assert!(
        !cli(t.path(), &["make-identities", "--out", m])
            .status
            .success()
    );
}

#[test]
fn choose_then_status_follows_the_install() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game");
    make_install(&game);
    let none = cli(t.path(), &["status"]);
    assert_eq!(none.status.code(), Some(1));

    let c = cli(
        t.path(),
        &["choose", game.join("modules").to_str().unwrap()],
    );
    assert!(c.status.success(), "{}", stderr(&c));
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());
    assert!(layout.install_file().is_file() && layout.paths_file().is_file());
    let paths = fs::read_to_string(layout.paths_file()).unwrap();
    assert!(
        paths.contains("content_profile = \"k1-vanilla\""),
        "{paths}"
    );

    let s = cli(t.path(), &["status", "--json"]);
    assert!(s.status.success(), "{}", stderr(&s));
    let v: serde_json::Value = serde_json::from_str(&stdout(&s)).unwrap();
    assert_eq!(v["stored"]["found_by"]["kind"], "picked");
    assert_eq!(v["refresh"], "StillValid");

    fs::remove_dir_all(&game).unwrap();
    let lost = cli(t.path(), &["status"]);
    assert_eq!(lost.status.code(), Some(1));
    // A folder that is not an install is refused.
    let refused = cli(
        t.path(),
        &["choose", t.path().join("elsewhere").to_str().unwrap()],
    );
    assert!(!refused.status.success());
}

fn make_original_save(parent: &Path, folder: &str, name: &str) {
    use cotoroid_save::synthetic::SyntheticSave;
    use cotoroid_save::synthetic_state::SyntheticModuleState;
    let mut s = SyntheticSave::new("syn_m01aa");
    s.folder_name = folder.to_owned();
    s.info.save_name = Some(name.to_owned());
    SyntheticModuleState::minimal("syn_area", &[(4, 2)])
        .write_save(&s, parent)
        .unwrap();
}

#[test]
fn saves_lists_original_saves_and_import_dry_run_writes_nothing() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game");
    make_install(&game);
    let saves = game.join("Saves");
    make_original_save(&saves, "000004 - Game3", "Synthetic One");
    make_original_save(&saves, "000009 - QUICKSAVE", "QUICKSAVE");
    let g = game.to_str().unwrap();

    let out = cli(t.path(), &["saves", "--root", g]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("Synthetic One") && text.contains("Quicksave") && text.contains("syn_m01aa"),
        "{text}"
    );
    assert!(text.find("000009").unwrap() < text.find("000004").unwrap());

    let json = cli(t.path(), &["--json", "saves", "--root", g]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(v["saves"].as_array().unwrap().len(), 2);
    assert_eq!(v["saves"][1]["import_name"], "KotOR 000004 Synthetic One");

    let dry = cli(
        t.path(),
        &["import-saves", "--root", g, "--all", "--dry-run"],
    );
    assert!(dry.status.success(), "{}", stderr(&dry));
    assert!(stdout(&dry).contains("would import: KotOR 000004 Synthetic One"));
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());
    assert!(!layout.saves_dir.exists());

    // Nothing named and no --all: refused. An unknown folder: refused.
    assert!(
        !cli(t.path(), &["import-saves", "--root", g])
            .status
            .success()
    );
    let unknown = cli(
        t.path(),
        &["import-saves", "--root", g, "--dry-run", "nope"],
    );
    assert!(!unknown.status.success());
}

#[test]
fn import_saves_without_usable_content_fails_without_writing() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game");
    make_install(&game);
    make_original_save(&game.join("saves"), "000004 - Game3", "Synthetic One");
    let g = game.to_str().unwrap();
    let chosen = cli(t.path(), &["choose", g]);
    assert!(chosen.status.success(), "{}", stderr(&chosen));
    let out = cli(t.path(), &["import-saves", "--all"]);
    assert!(!out.status.success());
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());
    let written = fs::read_dir(&layout.saves_dir)
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(written, 0);
}

fn make_k2_install(root: &Path) {
    make_install(root);
    fs::remove_file(root.join("swkotor.exe")).unwrap();
    fs::write(root.join("swkotor2.exe"), b"exe").unwrap();
}

#[test]
fn game_k2_checks_chooses_and_refuses_k1cp_commands() {
    let cli = cli_k2;
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game2");
    make_k2_install(&game);
    let g = game.to_str().unwrap();

    let ok = cli(t.path(), &["check", g, "--game", "k2"]);
    assert!(ok.status.success(), "{}", stderr(&ok));
    assert!(stdout(&ok).contains("swkotor2.exe yes"), "{}", stdout(&ok));
    // As KotOR I (the default) the same folder has no swkotor.exe.
    let k1 = cli(t.path(), &["check", g]);
    assert!(stdout(&k1).contains("swkotor.exe no"), "{}", stdout(&k1));
    assert!(
        !cli(t.path(), &["check", g, "--game", "k3"])
            .status
            .success()
    );

    let c = cli(t.path(), &["choose", g, "--game", "k2"]);
    assert!(c.status.success(), "{}", stderr(&c));
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());
    assert!(
        layout
            .install_file_for(cotoroid_resources::GameId::K2)
            .is_file()
    );
    assert!(!layout.install_file().exists());
    let paths = fs::read_to_string(layout.paths_file()).unwrap();
    assert!(paths.contains("[k2]"), "{paths}");
    assert!(
        paths.contains("content_profile = \"k2-vanilla\""),
        "{paths}"
    );
    let s = cli(t.path(), &["status", "--game", "k2"]);
    assert!(s.status.success(), "{}", stderr(&s));
    assert_eq!(cli(t.path(), &["status"]).status.code(), Some(1));
}

#[test]
fn k2_saves_look_in_cloudsaves_too() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game2");
    make_k2_install(&game);
    make_original_save(
        &game.join("cloudsaves").join("76561190000000001"),
        "000001 - Game1",
        "Cloud",
    );
    let g = game.to_str().unwrap();
    let k2 = cli_k2(t.path(), &["--json", "saves", "--game", "k2", "--root", g]);
    assert!(k2.status.success(), "{}", stderr(&k2));
    let v: serde_json::Value = serde_json::from_str(&stdout(&k2)).unwrap();
    assert_eq!(v["saves"].as_array().unwrap().len(), 1);
    assert_eq!(v["folders"][1]["source"], "cloud_saves");
    assert!(
        v["saves"][0]["import_name"]
            .as_str()
            .unwrap()
            .starts_with("KotOR II ")
    );
    let k1 = cli(t.path(), &["--json", "saves", "--root", g]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&k1)).unwrap();
    assert!(v["saves"].as_array().unwrap().is_empty());
}

#[test]
fn kotor2_setup_is_refused_and_writes_nothing_while_the_flag_is_off() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("game2");
    make_k2_install(&game);
    let g = game.to_str().unwrap();
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());

    for off in [&[][..], &[("COTOROID_K2", "0")][..]] {
        for args in [
            vec!["scan", "--game", "k2"],
            vec!["check", g, "--game", "k2"],
            vec!["choose", g, "--game", "k2"],
            vec!["status", "--game", "k2"],
        ] {
            let mut full = vec!["setup", "--layout-root", t.path().to_str().unwrap()];
            full.extend_from_slice(&args);
            let out = run_cli_env(t.path(), t.path(), &full, off);
            assert!(!out.status.success(), "{args:?}");
            let e = stderr(&out);
            assert!(
                e.contains("KotOR II is not enabled") && e.contains("COTOROID_K2=1"),
                "{args:?}: {e}"
            );
        }
    }
    assert!(
        !layout
            .install_file_for(cotoroid_resources::GameId::K2)
            .exists()
    );
    assert!(!layout.paths_file().exists());
    // KotOR I is unaffected.
    assert!(cli(t.path(), &["status"]).status.code() == Some(1));
}

fn put(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

/// A synthetic "patched" KotOR II folder: two TSLRCM markers and two K2CP markers.
fn add_k2_patches(root: &Path, tslrcm: bool, k2cp: bool) {
    if tslrcm {
        put(root, "modules/a.mod", "tslrcm-a");
        put(root, "modules/b.mod", "tslrcm-b");
    }
    if k2cp {
        put(root, "override/m1.mdl", "k2cp-1");
        put(root, "override/m2.mdl", "k2cp-2");
    }
}

/// Makes `ids.toml` for the synthetic patches by the new `--patch` flags.
fn make_patch_manifest(dir: &Path, reference: &Path) -> String {
    let manifest = dir.join("ids.toml");
    let m = manifest.to_str().unwrap();
    let r = reference.to_str().unwrap();
    for (name, version, files) in [
        ("tslrcm", "1.8.6", "modules/a.mod,modules/b.mod"),
        ("k2cp", "1.6.3", "override/m1.mdl,override/m2.mdl"),
    ] {
        let out = cli_k2(
            dir,
            &[
                "make-identities",
                "--game",
                "k2",
                "--out",
                m,
                "--patch",
                name,
                "--patch-version",
                version,
                "--patch-game-root",
                r,
                "--patch-files",
                files,
            ],
        );
        assert!(out.status.success(), "{}", stderr(&out));
    }
    m.to_owned()
}

#[test]
fn k2_patch_identities_are_made_identified_and_chosen_as_k2_patched() {
    let t = tempfile::tempdir().unwrap();
    let reference = t.path().join("ref");
    make_k2_install(&reference);
    add_k2_patches(&reference, true, true);
    let m = make_patch_manifest(t.path(), &reference);
    let text = fs::read_to_string(&m).unwrap();
    assert!(
        text.contains("[[patch]]") && text.contains("game = \"k2\""),
        "{text}"
    );
    // The patch flags are KotOR II's.
    let k1 = cli(
        t.path(),
        &[
            "make-identities",
            "--out",
            m.as_str(),
            "--patch",
            "tslrcm",
            "--patch-version",
            "1",
            "--patch-game-root",
            reference.to_str().unwrap(),
            "--patch-files",
            "modules/a.mod",
        ],
    );
    assert!(!k1.status.success());
    assert!(stderr(&k1).contains("KotOR II only"), "{}", stderr(&k1));

    // A fresh folder with both patches (and an unpatched one).
    let game = t.path().join("game2");
    make_k2_install(&game);
    add_k2_patches(&game, true, true);
    let g = game.to_str().unwrap();
    let id = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "identify", g, "--game", "k2"],
    );
    assert!(id.status.success(), "{}", stderr(&id));
    let out = stdout(&id);
    assert!(
        out.contains("tslrcm: found 1.8.6") && out.contains("k2cp: found 1.6.3"),
        "{out}"
    );
    assert!(
        out.contains("profile: k2-patched") && !out.contains("k1cp:"),
        "{out}"
    );

    let c = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "choose", g, "--game", "k2"],
    );
    assert!(c.status.success(), "{}", stderr(&c));
    assert!(stdout(&c).contains("profile k2-patched"), "{}", stdout(&c));
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());
    let paths = fs::read_to_string(layout.paths_file()).unwrap();
    assert!(
        paths.contains("content_profile = \"k2-patched\""),
        "{paths}"
    );
    let table = cotoroid_resources::config::LocalPaths::parse(&paths)
        .unwrap()
        .k2
        .unwrap();
    assert!(table.patched_reference.is_some(), "{paths}");
    assert_eq!(table.vanilla_reference, None, "{paths}");

    // The plain folder stays k2-vanilla and says neither patch is there.
    let plain = t.path().join("plain");
    make_k2_install(&plain);
    let p = plain.to_str().unwrap();
    let id = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "identify", p, "--game", "k2"],
    );
    assert!(
        stdout(&id).contains("tslrcm: not found") && !stdout(&id).contains("warning"),
        "{}",
        stdout(&id)
    );
    let c = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "choose", p, "--game", "k2"],
    );
    assert!(c.status.success(), "{}", stderr(&c));
    let paths = fs::read_to_string(layout.paths_file()).unwrap();
    assert!(
        paths.contains("content_profile = \"k2-vanilla\""),
        "{paths}"
    );
    // The earlier patched root is kept beside the new vanilla one.
    let table = cotoroid_resources::config::LocalPaths::parse(&paths)
        .unwrap()
        .k2
        .unwrap();
    assert!(
        table.patched_reference.is_some() && table.vanilla_reference.is_some(),
        "{paths}"
    );
}

#[test]
fn choose_refuses_k2cp_without_tslrcm_and_takes_tslrcm_alone() {
    let t = tempfile::tempdir().unwrap();
    let reference = t.path().join("ref");
    make_k2_install(&reference);
    add_k2_patches(&reference, true, true);
    let m = make_patch_manifest(t.path(), &reference);
    // K2CP alone: it needs TSLRCM.
    let game = t.path().join("only-k2cp");
    make_k2_install(&game);
    add_k2_patches(&game, false, true);
    let g = game.to_str().unwrap();
    let id = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "identify", g, "--game", "k2"],
    );
    assert!(
        stdout(&id).contains("warning: this KotOR II folder has K2CP but not TSLRCM"),
        "{}",
        stdout(&id)
    );
    let c = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "choose", g, "--game", "k2"],
    );
    assert!(!c.status.success());
    assert!(stderr(&c).contains("not TSLRCM"), "{}", stderr(&c));
    let layout = cotoroid_setup::layout::ShippedLayout::under(t.path());
    assert!(!layout.paths_file().exists());
    let record = layout.install_file_for(cotoroid_resources::GameId::K2);
    assert!(!record.exists());
    // TSLRCM alone (ADR-0064 amendment 8).
    let game = t.path().join("only-tslrcm");
    make_k2_install(&game);
    add_k2_patches(&game, true, false);
    let g = game.to_str().unwrap();
    let c = cli_k2(
        t.path(),
        &["--manifest", m.as_str(), "choose", g, "--game", "k2"],
    );
    assert!(c.status.success(), "{}", stderr(&c));
    assert!(record.exists());
}

#[test]
fn identify_takes_the_game_from_the_folder_when_none_is_named() {
    let t = tempfile::tempdir().unwrap();
    let reference = t.path().join("ref");
    make_k2_install(&reference);
    add_k2_patches(&reference, true, true);
    let m = make_patch_manifest(t.path(), &reference);
    let game = t.path().join("game2");
    make_k2_install(&game);
    add_k2_patches(&game, true, true);
    let g = game.to_str().unwrap();

    // No --game: swkotor2.exe makes it KotOR II, and its patches are found.
    let id = cli_k2(t.path(), &["--manifest", m.as_str(), "identify", g]);
    assert!(id.status.success(), "{}", stderr(&id));
    let out = stdout(&id);
    assert!(
        out.starts_with("game: KotOR II (from its files)") && out.contains("profile: k2-patched"),
        "{out}"
    );
    // A profile names the game too, and then no game line is printed.
    let id = cli_k2(
        t.path(),
        &[
            "--manifest",
            m.as_str(),
            "identify",
            g,
            "--profile",
            "k2-patched",
        ],
    );
    assert!(id.status.success(), "{}", stderr(&id));
    assert!(
        !stdout(&id).contains("game:") && stdout(&id).contains("profile: k2-patched"),
        "{}",
        stdout(&id)
    );
    // --game and --profile naming different games is an error.
    let both = cli_k2(
        t.path(),
        &[
            "--manifest",
            m.as_str(),
            "identify",
            g,
            "--game",
            "k1",
            "--profile",
            "k2-patched",
        ],
    );
    assert!(!both.status.success());
    assert!(
        stderr(&both).contains("name different games"),
        "{}",
        stderr(&both)
    );

    // With KotOR II switched off, a KotOR II folder is refused, not read as KotOR I.
    let off = cli(t.path(), &["--manifest", m.as_str(), "identify", g]);
    assert!(!off.status.success());
    assert!(
        stderr(&off).contains("KotOR II is not enabled"),
        "{}",
        stderr(&off)
    );

    // A KotOR I folder is still KotOR I.
    let k1 = t.path().join("game1");
    make_install(&k1);
    let id = cli(
        t.path(),
        &["identify", k1.to_str().unwrap(), "--manifest", m.as_str()],
    );
    assert!(id.status.success(), "{}", stderr(&id));
    assert!(
        stdout(&id).starts_with("game: KotOR I (from its files)"),
        "{}",
        stdout(&id)
    );
}
