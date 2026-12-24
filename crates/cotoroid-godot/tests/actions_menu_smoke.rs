// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot attack-mode menu smoke test: executes
//! `smoke/actions_menu.tscn` headlessly to verify that the menu over a hostile
//! target and the powers panel offer the attack modes the leader has for the
//! weapon in hand and the skill buttons, that each button sends the right
//! command, and that the left hand of the equipment list reads right.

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
fn godot_actions_menu_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg("res://smoke/actions_menu.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(
        status,
        Some(0),
        "Godot actions menu smoke failed:\n{output}"
    );
    assert!(
        output.contains("ACTIONS_MENU_OK"),
        "actions toast smoke did not print ACTIONS_MENU_OK:\n{output}"
    );
}
