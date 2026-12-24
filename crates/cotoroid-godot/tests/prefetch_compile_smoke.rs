// SPDX-License-Identifier: GPL-3.0-or-later

//! Windowed Godot smoke test of a module load's model parse against shader compiles on the main
//! thread (`scripts/model_prefetch.gd`, `scripts/shader_warmup.gd`).
//!
//! `godot_prefetch_compile_smoke_never_deadlocks` runs `smoke/prefetch_compile.tscn` in a small
//! window off screen: a model parse and a stunt parse of 96 models while the frames compile spatial
//! shaders no cache holds. That once froze a new game for good (the parse held every
//! worker and waited for the main thread, which waited for the workers to compile a shader). A
//! deadlock leaves the process asleep; the timeout fails the test.
//!
//! By default the models are synthetic (no game content), which keeps the path working but does
//! not reproduce the freeze. Set `COTOROID_PREFETCH_GLB_DIR` to a converted cache's
//! `models` folder for the run that does (the child inherits it; nothing is copied): before the fix
//! it froze 3 runs in 3, after it passed 3 in 3.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_prefetch_compile_smoke_never_deadlocks() {
    if !common::has_display_server() {
        eprintln!("SKIPPED: no display server (DISPLAY/WAYLAND_DISPLAY unset)");
        return;
    }
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args([
                "--resolution",
                "320x180",
                "--position",
                "-4000,-4000",
                "--path",
            ])
            .arg(project_dir())
            .arg("res://smoke/prefetch_compile.tscn"),
        Duration::from_secs(180),
    );
    println!("{}", out.text);
    assert!(
        !out.text.contains("<timed out>"),
        "the parse and the shader compiles deadlocked (the process never ended):\n{}",
        out.text
    );
    assert_eq!(
        out.status,
        Some(0),
        "Godot prefetch/compile smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("PREFETCH_COMPILE_OK"),
        "the smoke did not print PREFETCH_COMPILE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("prefetch_compile FAIL"),
        "a check failed:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}
