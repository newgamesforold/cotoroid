// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot modern combat effects smokes: executes `smoke/fx_combat_smoke.tscn` (bolt mesh, flash,
//! GPU sparks, scorch decals, effect classes, explosion shockwave and leftovers, saber blades at
//! every tier) and `smoke/explosion_fx.tscn` (the explosion's classification and original
//! drawing) headlessly.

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

fn run_scene(scene: &str, ok_line: &str) {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg(scene);

    let (status, output) = run(&mut cmd, Duration::from_secs(90));
    println!("{output}");
    assert_eq!(status, Some(0), "Godot smoke {scene} failed:\n{output}");
    assert!(
        output.contains(ok_line),
        "smoke {scene} did not print {ok_line}:\n{output}"
    );
}

#[test]
fn godot_fx_combat_smoke_runs_and_passes() {
    run_scene("res://smoke/fx_combat_smoke.tscn", "FX_COMBAT_SMOKE_OK");
}

#[test]
fn godot_explosion_fx_smoke_runs_and_passes() {
    run_scene("res://smoke/explosion_fx.tscn", "EXPLOSION_FX_SMOKE_OK");
}
