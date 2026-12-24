// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the module load's worker threads (`scripts/model_prefetch.gd`, the
//! `parse`, `finish` and `copy_of` of `scripts/creature_model.gd`).
//!
//! `godot_model_prefetch_smoke_runs_and_passes` executes `smoke/model_prefetch.tscn`
//! headlessly on synthetic glTF files: a prefetched model equals one loaded in place and is taken
//! once, `drop_prefetched` frees what nobody took, and a library copied on the worker threads
//! equals the template's clips and is independent of other copies. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_model_prefetch_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/model_prefetch.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot model prefetch smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("MODEL_PREFETCH_SMOKE_OK"),
        "the smoke did not print MODEL_PREFETCH_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("model_prefetch_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
