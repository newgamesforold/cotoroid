// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot first-run smoke test: executes `smoke/first_run.tscn` headlessly. It
//! walks the first-run screen (scripts/first_run.gd) on a stand-in setup,
//! including the original-save import and the graphics preset pages, and the
//! Game files page, and asks the real `CotoroidSetup` once whether a machine
//! with nothing configured needs the setup (under a throw-away setup root).

use crate::common;

use std::time::Duration;

#[test]
fn godot_first_run_smoke_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let root = tempfile::tempdir().expect("temp setup root");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(common::project_dir())
        .arg("res://smoke/first_run.tscn")
        .arg("--")
        .arg(format!("--setup-root={}", root.path().display()))
        .arg("--first-run");
    let out = common::run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "first-run smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("FIRST_RUN_OK"),
        "first-run smoke did not print FIRST_RUN_OK:\n{}",
        out.text
    );
    assert!(
        out.text.contains("first_run: real_needs_setup=true"),
        "the real adapter should need the setup under an empty root:\n{}",
        out.text
    );
}
