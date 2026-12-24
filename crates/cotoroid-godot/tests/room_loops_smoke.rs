// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the looping clips of room models (`scripts/room_loops.gd`,
//! `scripts/mesh_fx.gd`, `scripts/emitters.gd`).
//!
//! `godot_room_loops_smoke_runs_and_passes` executes `smoke/room_loops.tscn`
//! headlessly: a synthetic room (a glTF built in code, loaded by Godot's own
//! importer, with an AnimationPlayer of two `animloop*` clips and mesh tracks): both
//! clips play at once and loop, freeze with the held clock, drive the glow tracks of
//! their meshes, and `--room-loops=0` leaves the room still. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_room_loops_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/room_loops.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot room loops smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("ROOM_LOOPS_SMOKE_OK"),
        "the smoke did not print ROOM_LOOPS_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("room_loops_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
