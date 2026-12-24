// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot GPU smoke tests: `smoke/gpu_preset.tscn` (headless, preset choice and problem text over
//! synthetic adapters) and `smoke/gpu_unsupported.tscn` (a tiny off-screen window on the OpenGL 3
//! fallback: detection says unsupported and the unsupported screen has its text and Quit button).

use crate::common;

use std::process::Command;
use std::time::Duration;

fn run(cmd: &mut Command, timeout: Duration) -> (Option<i32>, String) {
    let out = common::run(cmd, timeout);
    (out.status, out.text)
}

#[test]
fn godot_gpu_preset_smoke_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--path"])
        .arg(common::project_dir())
        .arg("res://smoke/gpu_preset.tscn");
    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(status, Some(0), "GPU preset smoke failed:\n{output}");
    assert!(
        output.contains("GPU_PRESET_OK"),
        "GPU preset smoke did not print GPU_PRESET_OK:\n{output}"
    );
}

#[test]
fn godot_gpu_unsupported_screen_shows_on_opengl() {
    if !common::has_display_server() {
        eprintln!("SKIPPED: no display server (DISPLAY/WAYLAND_DISPLAY unset)");
        return;
    }
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(godot);
    cmd.args([
        "--rendering-driver",
        "opengl3",
        "--resolution",
        "320x180",
        "--position",
        "-4000,-4000",
        "--path",
    ])
    .arg(common::project_dir())
    .arg("res://smoke/gpu_unsupported.tscn");
    let (status, output) = run(&mut cmd, Duration::from_secs(60));
    println!("{output}");
    assert_eq!(status, Some(0), "GPU unsupported smoke failed:\n{output}");
    assert!(
        output.contains("GPU_UNSUPPORTED_OK"),
        "GPU unsupported smoke did not print GPU_UNSUPPORTED_OK:\n{output}"
    );
}
