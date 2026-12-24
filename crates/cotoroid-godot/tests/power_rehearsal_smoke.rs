// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot power rehearsal smoke test: executes `smoke/power_rehearsal.tscn` headlessly to
//! verify that every designed power look plays at each effects tier, that what it
//! drew with is kept, and that nothing is left behind.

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
fn godot_power_rehearsal_plays_and_keeps_every_look() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg("res://smoke/power_rehearsal.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(
        status,
        Some(0),
        "Godot power rehearsal smoke failed:\n{output}"
    );
    assert!(
        output.contains("POWER_REHEARSAL_OK"),
        "power rehearsal smoke did not print POWER_REHEARSAL_OK:\n{output}"
    );
}
