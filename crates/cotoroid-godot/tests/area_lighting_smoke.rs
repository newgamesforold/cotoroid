// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the area lighting (`scripts/area_lighting.gd`).
//!
//! `godot_area_lighting_smoke_runs_and_passes` executes
//! `smoke/area_lighting.tscn` headlessly: synthetic model scenes with lightmapped
//! materials and light nodes, a synthetic area lighting dictionary, the classic
//! switch, the light budget and the fog opt-out. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_area_lighting_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/area_lighting.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot area lighting smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("AREA_LIGHTING_SMOKE_OK"),
        "the smoke did not print AREA_LIGHTING_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("area_lighting_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
