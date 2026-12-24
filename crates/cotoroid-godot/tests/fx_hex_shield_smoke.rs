// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the redesigned energy shield and field ripple (`scripts/fx_redesign/fx_hex_shield.gd`).
//!
//! `godot_fx_hex_shield_smoke_runs_and_passes` executes `smoke/fx_hex_shield.tscn` headlessly:
//! synthetic meshes, the hit test, the ages and the instance uniforms of the field look. No game
//! content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_fx_hex_shield_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_hex_shield.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot hex shield smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_HEX_SHIELD_OK"),
        "the smoke did not print FX_HEX_SHIELD_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("fx_hex_shield_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
}
