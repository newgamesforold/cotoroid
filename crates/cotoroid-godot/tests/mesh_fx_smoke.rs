// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of swaying and glowing (`scripts/dangly.gd`,
//! `scripts/mesh_fx.gd`, `shaders/model_fx.gdshader`).
//!
//! `godot_mesh_fx_smoke_runs_and_passes` executes `smoke/mesh_fx.tscn`
//! headlessly: a synthetic glTF built in code as converter version 15 writes one
//! (TEXCOORD_2 weights, danglymesh extras, mesh and light tracks) and loaded by
//! Godot's own importer; the spring, the material conversion, the glow, fade and
//! light tracks. Headless Godot parses the shader variants (a shader error fails
//! the run) but draws no pixels. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_mesh_fx_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/mesh_fx.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot mesh fx smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("MESH_FX_SMOKE_OK"),
        "the smoke did not print MESH_FX_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("mesh_fx_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
