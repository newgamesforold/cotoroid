// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test for the game switch and the per-game title assets (ADR-0064
//! decision 10): executes `smoke/game_switch.tscn` headlessly. The title runs on the real
//! `CotoroidWorld` reading throw-away configs (one KotOR I, one KotOR II, KotOR II switched
//! on) with a stand-in setup; the game id the title uses comes from the core. No game files.

use crate::common;

use std::time::Duration;

fn value(out: &common::Output, name: &str) -> String {
    out.text
        .lines()
        .find_map(|l| l.trim().strip_prefix(&format!("game_switch: {name}=")))
        .unwrap_or_else(|| panic!("no `game_switch: {name}=` line:\n{}", out.text))
        .to_owned()
}

#[test]
fn godot_game_switch_smoke_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = |name: &str, profile: &str| {
        let path = dir.path().join(name);
        // TOML literal strings: no escapes in a Windows path.
        std::fs::write(
            &path,
            format!(
                "lab_root = '{lab}'\ncontent_profile = \"{profile}\"\n\n[k2]\nenabled = true\npatched_reference = '{lab}/k2'\n",
                lab = dir.path().display(),
            ),
        )
        .expect("config");
        path
    };
    let k1 = config("k1.toml", "k1-patched");
    let k2 = config("k2.toml", "k2-patched");
    let movies = dir.path().join("movies.cfg");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(common::project_dir())
        .arg("res://smoke/game_switch.tscn")
        .arg("--")
        .arg(format!("--cfg-k1={}", k1.display()))
        .arg(format!("--cfg-k2={}", k2.display()))
        .arg(format!("--movies-file={}", movies.display()));
    let out = common::run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "game_switch smoke failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "a script error:\n{}",
        out.text
    );
    let v = |name: &str| value(&out, name);
    // The table.
    assert_eq!(v("table_differs"), "true");
    assert_eq!(v("unknown_is_k1"), "true");
    assert_eq!(v("k2_logo"), "kotor2logo");
    assert_eq!(v("k2_movies"), "legal,obsidianent,leclogo");
    // `--game=`.
    assert!(v("arg_k1").contains("k1-patched"), "{}", v("arg_k1"));
    assert!(v("arg_k2").contains("k2-patched"));
    assert!(v("arg_k2_same_profile").contains("k2-modded"));
    assert_eq!(v("arg_clash"), "true");
    assert!(v("arg_off").contains("KotOR II is not enabled"));
    assert!(v("arg_unknown").contains("unknown game"));
    assert!(v("arg_no_setup").contains("no game setup"));
    // One movies section per game.
    assert_eq!(v("k2_seen_before"), "|startup=false");
    assert_eq!(v("k1_seen"), "legal|startup=true");
    assert_eq!(v("k2_seen"), "obsidianent|startup=false");
    // KotOR I active: the switch to KotOR II is offered, last before Quit.
    assert_eq!(v("k1_game"), "k1");
    assert_eq!(
        v("k1_items"),
        "new,load,settings,mods,movies,switch_game,quit"
    );
    assert_eq!(v("k1_logo_text"), "KNIGHTS OF THE OLD REPUBLIC");
    assert_eq!(v("k1_config_given"), "true");
    assert_eq!(v("k1_switched_to"), "k2");
    assert_eq!(v("k1_switched_profile"), "k2-patched");
    // KotOR II active: its own title text, and the way back.
    assert_eq!(v("k2_game"), "k2");
    assert_eq!(
        v("k2_items"),
        "new,load,settings,mods,movies,switch_game,quit"
    );
    assert_eq!(v("k2_logo_text"), "KNIGHTS OF THE OLD REPUBLIC II");
    // No record, then 0..=5, 255 and -1.
    assert_eq!(
        v("k2_scenes"),
        "mainmenu01,mainmenu01,mainmenu02,mainmenu03,mainmenu04,mainmenu05,mainmenu01,mainmenu01,mainmenu01"
    );
    assert_eq!(v("k1_scene"), "mainmenu");
    // Not offered: no entry.
    assert_eq!(v("none_items"), "new,load,settings,mods,movies,quit");
    // A refused `--game=k2`: the message, nothing usable, no saves of another game.
    assert!(v("refused_problem").contains("KotOR II is not enabled"));
    assert_eq!(v("refused_usable"), "false");
    assert_eq!(v("refused_profile"), "");
}
