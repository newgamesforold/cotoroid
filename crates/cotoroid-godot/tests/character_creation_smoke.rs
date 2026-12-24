// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke tests of the character creator (piece e of
//! the character-creation design), on a stand-in world written in
//! GDScript (`smoke/creation_fake_world.gd`): no game content.
//!
//! * `godot_creation_logic_smoke_runs_and_passes` executes
//!   `smoke/creation_smoke.tscn`: the pure draft logic (`creation_logic.gd`) and
//!   the build codes (`creation_codes.gd`): defaults, custom flags and
//!   Recommended, Randomise with locks, state across sections, class change, the
//!   Intelligence trim, codes, presets and the launch arguments.
//! * `godot_character_creation_scene_smoke_runs_and_passes` executes
//!   `smoke/character_creation.tscn`: the creator inside the title scene: New
//!   Game opens it, Esc returns, "Start as" requests the default build plus a
//!   name, a custom build reaches the request, an illegal build disables Play,
//!   state survives Back, the keys, framing and build codes.

use crate::common;

use std::time::Duration;

use common::{Output, project_dir, run, setup};
/// Exit status 0, the OK token, no failed check and no script error.
fn assert_passed(out: &Output, smoke: &str, ok: &str) {
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "{smoke} failed:\n{}", out.text);
    assert!(
        out.text.contains(ok),
        "{smoke} did not print {ok}:\n{}",
        out.text
    );
    assert!(!out.text.contains("=FAIL"), "a check failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR") && !out.text.contains("SHADER ERROR"),
        "a script or shader error:\n{}",
        out.text
    );
}

#[test]
fn godot_creation_logic_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let presets = dir.path().join("presets.cfg");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/creation_smoke.tscn")
            .arg("--")
            .arg(format!("--presets={}", presets.display())),
        Duration::from_secs(120),
    );
    assert_passed(&out, "creation_smoke", "CREATION_SMOKE_OK");
}

#[test]
fn godot_character_creation_scene_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = dir.path().join("settings.cfg");
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/character_creation.tscn")
            .arg("--")
            .arg(format!("--settings={}", settings.display())),
        Duration::from_secs(180),
    );
    assert_passed(&out, "character_creation", "CHARACTER_CREATION_OK");
}
