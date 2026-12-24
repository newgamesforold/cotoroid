// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the armour bodies (`scripts/armour_bodies.gd`).
//!
//! `godot_armour_bodies_smoke_runs_and_passes` executes `smoke/armour_bodies.tscn`
//! headlessly: a stand-in module and world with synthetic models and textures
//! built in code (body swap in place, the texture override on the body only,
//! missing models and textures, the no-op cases). No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_armour_bodies_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/armour_bodies.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot armour bodies smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("ARMOUR_BODIES_SMOKE_OK"),
        "the smoke did not print ARMOUR_BODIES_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("armour_bodies_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
