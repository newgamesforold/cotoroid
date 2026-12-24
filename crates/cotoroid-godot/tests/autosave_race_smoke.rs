// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot autosave race smoke test (ADR-0057 amendment 1): executes
//! `smoke/autosave_race.tscn` headlessly against a stand-in world to verify
//! that the autosave policy (`scripts/autosave.gd`) asks for no save on going
//! into a race track or coming back from one, and still does on an ordinary
//! area entry. No game content.

use crate::common;

use std::time::Duration;

#[test]
fn godot_autosave_race_smoke_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(common::project_dir())
        .arg("res://smoke/autosave_race.tscn")
        .arg("--")
        .arg("--autosave=1");
    let out = common::run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "autosave race smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("AUTOSAVE_RACE_OK"),
        "the smoke did not print AUTOSAVE_RACE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("autosave_race FAIL") && !out.text.contains("SCRIPT ERROR"),
        "a check failed:\n{}",
        out.text
    );
}
