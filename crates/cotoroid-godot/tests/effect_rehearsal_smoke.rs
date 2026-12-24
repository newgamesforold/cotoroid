// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot effect rehearsal smoke test: executes `smoke/effect_rehearsal.tscn` headlessly to
//! verify that every effect the loading screen rehearses builds at each effects tier, that what it
//! drew with is kept, and that the pools of the combat effects get their nodes back.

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
fn godot_effect_rehearsal_builds_and_keeps_every_effect() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg("res://smoke/effect_rehearsal.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(
        status,
        Some(0),
        "Godot effect rehearsal smoke failed:\n{output}"
    );
    assert!(
        output.contains("EFFECT_REHEARSAL_OK"),
        "effect rehearsal smoke did not print EFFECT_REHEARSAL_OK:\n{output}"
    );
}
