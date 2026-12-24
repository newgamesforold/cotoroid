// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the force-field hit ripples (`scripts/fx_field_ripple.gd`).
//!
//! `godot_fx_field_ripple_smoke_runs_and_passes` executes `smoke/fx_field_ripple.tscn` headlessly:
//! synthetic meshes, the hit test, the ages and the instance uniforms of the field look. No game
//! content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_fx_field_ripple_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_field_ripple.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot field ripple smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_FIELD_RIPPLE_SMOKE_OK"),
        "the smoke did not print FX_FIELD_RIPPLE_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("fx_field_ripple_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
}
