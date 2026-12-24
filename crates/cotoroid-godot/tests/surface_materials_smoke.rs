// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the surface materials (`scripts/surface_materials.gd`).
//!
//! `godot_surface_materials_smoke_runs_and_passes` executes
//! `smoke/surface_materials.tscn` headlessly: synthetic model scenes with
//! surface-feature materials (env maps, bump, cycle, water, glow, sky), images
//! built in code, the surface level and the off switch. Headless Godot parses
//! the shader variants (a shader error fails the run) but draws no pixels. No
//! game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_surface_materials_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/surface_materials.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot surface materials smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("SURFACE_MATERIALS_SMOKE_OK"),
        "the smoke did not print SURFACE_MATERIALS_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("surface_materials_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
