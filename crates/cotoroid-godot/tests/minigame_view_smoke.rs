// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the real minigames' scene and HUD
//! (`scripts/minigame_view.gd`, `minigame_hud.gd`, protocol v36, ADR-0049).
//!
//! `godot_minigame_view_smoke_runs_and_passes` executes `smoke/minigame_view.tscn`
//! headlessly against a stand-in world with synthetic dictionaries: nodes from the
//! scene, placement in the frontend's axes, gone followers, bullets, the chase
//! camera, held keys, mouse aim and the HUD. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_minigame_view_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/minigame_view.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot minigame view smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("MINIGAME_VIEW_SMOKE_OK"),
        "the smoke did not print MINIGAME_VIEW_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("minigame_view_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
