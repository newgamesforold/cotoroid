// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot mouth sync smoke test: executes `smoke/mouth_smoke.tscn` headlessly
//! to verify the mouth controller, dual backends (SkeletonModifier3D + scoped manual Node3D),
//! sample-accurate clock sync, 250ms natural fade, and immediate cut.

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
fn godot_mouth_sync_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--path"])
        .arg(&project)
        .arg("res://smoke/mouth_smoke.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(status, Some(0), "Godot mouth smoke failed:\n{output}");
    assert!(
        output.contains("MOUTH_SMOKE_OK"),
        "mouth smoke did not print MOUTH_SMOKE_OK:\n{output}"
    );
    // A failed GDScript `assert` prints an error and carries on: any script error fails the smoke.
    assert!(
        !output.contains("SCRIPT ERROR"),
        "mouth smoke raised a script error:\n{output}"
    );
}
