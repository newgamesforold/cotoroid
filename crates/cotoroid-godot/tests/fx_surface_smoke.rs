// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the modern surface effects (group D: decals, force fields, the corpse
//! dissolve, water and flipbook shader variants).
//!
//! `godot_fx_surface_smoke_runs_and_passes` executes `smoke/fx_surface.tscn` headlessly:
//! synthetic scenes, the corpse dissolve against the transparency fade, the force-field rule,
//! decals and the shader variants. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_fx_surface_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_surface.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot fx surface smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_SURFACE_SMOKE_OK"),
        "the smoke did not print FX_SURFACE_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("fx_surface_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
