// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot effect-phase smoke test (C1, C2, C4, C5, C6 of the effects-gaps audit): executes
//! `smoke/visual_fx_phases.tscn` headlessly: a stub world and module check that an
//! effect row draws all its phase models at their nodes, that a model's clips set
//! the lengths, that cessation and kept beams end with their effects, and that the
//! caps count what they turn away.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn project_dir() -> PathBuf {
    crate_dir()
        .parent()
        .and_then(Path::parent)
        .expect("crate lives two levels below the repo root")
        .join("frontends")
        .join("godot")
}

fn run(cmd: &mut Command, timeout: Duration) -> (Option<i32>, String) {
    let out = common::run(cmd, timeout);
    (out.status, out.text)
}

#[test]
fn godot_visual_fx_phases_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg("res://smoke/visual_fx_phases.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(
        status,
        Some(0),
        "Godot effect-phase smoke failed:\n{output}"
    );
    assert!(
        output.contains("VISUAL_FX_PHASES_OK"),
        "effect-phase smoke did not print VISUAL_FX_PHASES_OK:\n{output}"
    );
}
