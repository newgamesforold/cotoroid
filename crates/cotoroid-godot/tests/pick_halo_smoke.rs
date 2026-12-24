// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the click box and the halo of the object under the cursor
//! (`scripts/pick_halo.gd`, `shaders/pick_halo.gdshader`).
//!
//! `godot_pick_halo_smoke_runs_and_passes` executes `smoke/pick_halo.tscn`
//! headlessly: synthetic bodies built in code (a rigid capsule, a skinned glTF
//! loaded by Godot's own importer): a standing body gives a tall box and a body lying
//! down a low one, a skinned mesh is boxed by its posed bones, the ray test ranks by
//! world distance, and the halo goes on the meshes and comes off leaving their
//! overlays as they were. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_pick_halo_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/pick_halo.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot pick halo smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("PICK_HALO_SMOKE_OK"),
        "the smoke did not print PICK_HALO_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("pick_halo_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
