// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the grass (`scripts/grass.gd`, effects-gaps D1).
//!
//! `godot_grass_smoke_runs_and_passes` executes
//! `smoke/grass.tscn` headlessly: synthetic walkmesh triangles and a synthetic
//! grass dictionary, the placement, the cap, the tiers and the cases that draw
//! nothing. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_grass_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/grass.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot grass smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("GRASS_SMOKE_OK"),
        "the smoke did not print GRASS_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("grass_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
