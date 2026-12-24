// SPDX-License-Identifier: GPL-3.0-or-later

//! Footstep smoke test: executes `smoke/footsteps_smoke.tscn`
//! headlessly to check the footstep node against synthetic clips: the interval
//! rule (forward, loop wrap, equal endpoints), the event reader, delivery over
//! a looping walk, off-screen creatures, seeks, clip changes, the held clock,
//! variants, pitch, volume and silence. No game content. It passes without
//! checking when Godot is missing.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_footsteps_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/footsteps_smoke.tscn");

    let out = run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot footsteps smoke failed:
{}",
        out.text
    );
    assert!(
        out.text.contains("FOOTSTEPS_SMOKE_OK"),
        "footsteps smoke did not print FOOTSTEPS_SMOKE_OK:
{}",
        out.text
    );
}
