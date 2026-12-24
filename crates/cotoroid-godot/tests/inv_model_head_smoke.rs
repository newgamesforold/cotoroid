// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the shared preview pieces (`creature_model.gd`,
//! `inv_model_view.gd`; character creation piece d0).
//!
//! `godot_inv_model_head_smoke_runs_and_passes` executes
//! `smoke/inv_model_head.tscn` headlessly: a body with no entity, the head
//! framing, the light presets, the turning keys, the floor ring fitted to a card
//! and the party selection screen's figures, on synthetic models written in code.
//! No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_inv_model_head_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/inv_model_head.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot inv model head smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("INV_MODEL_HEAD_SMOKE_OK"),
        "the smoke did not print INV_MODEL_HEAD_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("inv_model_head FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
