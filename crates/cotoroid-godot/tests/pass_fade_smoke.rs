// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot pass-through fade smoke test: executes
//! `smoke/pass_fade.tscn` headlessly to verify that a creature the leader walks
//! through fades to about 38% opacity on all its meshes and returns to opaque
//! when the flag clears.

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
fn godot_pass_fade_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg("res://smoke/pass_fade.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(status, Some(0), "Godot pass fade smoke failed:\n{output}");
    assert!(
        output.contains("PASS_FADE_OK"),
        "pass fade smoke did not print PASS_FADE_OK:\n{output}"
    );
}
