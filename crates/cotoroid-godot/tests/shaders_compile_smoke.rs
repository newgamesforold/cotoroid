// SPDX-License-Identifier: GPL-3.0-or-later

//! Every shader file of the frontend compiles: `smoke/shaders_compile.tscn` loads them headlessly and
//! this reads the log. A failed shader only logs, and its mesh draws plain grey.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_every_shader_file_compiles() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/shaders_compile.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "the smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("SHADERS_COMPILE_SMOKE_OK"),
        "the smoke did not print SHADERS_COMPILE_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SHADER ERROR"),
        "a shader does not compile:\n{}",
        out.text
    );
}
