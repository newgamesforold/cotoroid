// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the user folders (smoke runs shared the installed game's).
//!
//! `godot_user_folder_smoke_passes` runs `smoke/user_folder.tscn` headlessly: the exported game's
//! one-time carry-over of the player's files (`scripts/user_folder.gd`) copies what the new folder
//! lacks and never overwrites. It also checks that a test's Godot keeps its user folder under the
//! test home (`common::godot_command`), not under the user's `%APPDATA%`. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_user_folder_smoke_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--path"])
            .arg(project_dir())
            .arg("res://smoke/user_folder.tscn"),
        Duration::from_secs(60),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot user folder smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("USER_FOLDER_OK"),
        "the smoke did not print USER_FOLDER_OK:\n{}",
        out.text
    );
    let user_dir = out
        .text
        .lines()
        .find_map(|l| l.trim().strip_prefix("user_folder: user_dir="))
        .expect("the smoke prints its user folder");
    let home = common::test_user_data_root();
    let normalise = |p: &str| {
        let s = p.replace('\\', "/");
        if cfg!(windows) {
            s.to_ascii_lowercase()
        } else {
            s
        }
    };
    assert!(
        normalise(user_dir).starts_with(&normalise(&home.to_string_lossy())),
        "a test's Godot keeps its user folder under the test home ({}), not {user_dir}",
        home.display()
    );
}
