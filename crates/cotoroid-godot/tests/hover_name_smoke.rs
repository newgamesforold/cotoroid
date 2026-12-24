// SPDX-License-Identifier: GPL-3.0-or-later

//! Hover name smoke test: executes `smoke/hover_name.tscn` headlessly to check the
//! floating name label: the show/hide decision for a name and tag, and the label
//! against a stub world and camera. No game content. It passes without checking
//! when Godot is missing.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_hover_name_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/hover_name.tscn");

    let out = run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot hover_name smoke failed:
{}",
        out.text
    );
    assert!(
        out.text.contains("HOVER_NAME_SMOKE_OK"),
        "hover_name smoke did not print HOVER_NAME_SMOKE_OK:
{}",
        out.text
    );
}
