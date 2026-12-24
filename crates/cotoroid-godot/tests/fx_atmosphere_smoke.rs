// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot atmosphere, reflection and shadow effects smoke test: executes `smoke/fx_atmosphere.tscn` headlessly
//! to verify fog (haze bodies only), sheets, sky pass, room probes and actor shadows by effects tier.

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
fn godot_fx_atmosphere_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };

    common::setup(&godot).expect("build and register the extension");

    let project = project_dir();
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(&project)
        .arg("res://smoke/fx_atmosphere.tscn");

    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(
        status,
        Some(0),
        "Godot fx atmosphere smoke failed:\n{output}"
    );
    assert!(
        output.contains("FX_ATMOSPHERE_SMOKE_OK"),
        "fx atmosphere smoke did not print FX_ATMOSPHERE_SMOKE_OK:\n{output}"
    );
}
