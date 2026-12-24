// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the explosion emitter bursts (`scripts/fx_burst.gd`, `scripts/detonation.gd`).
//!
//! `godot_fx_burst_smoke_runs_and_passes` executes `smoke/fx_burst.tscn` headlessly: synthetic
//! emitter models and a one-box chunk model, the bursts, the tiers, `detonate`, `fx_attach` and the
//! clip watcher. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_fx_burst_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_burst.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot burst smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_BURST_SMOKE_OK"),
        "the smoke did not print FX_BURST_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("has no current animation"),
        "reading the position of a stopped clip raised an engine error:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("fx_burst_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
}
