// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke tests of the sprites of `single` particle emitters and of the
//! clip switches of emitters (`scripts/emitters.gd`).
//!
//! `godot_emitter_sprites_smoke_runs_and_passes` executes
//! `smoke/emitter_sprites.tscn` headlessly: synthetic model scenes with single
//! emitters of each render mode and blend, keyed emitters that follow their
//! clips, a model without tracks (a cache of converter version 10), fountains
//! that switch, the setting, and `read_tracks`. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_emitter_sprites_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/emitter_sprites.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot emitter sprites smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("EMITTER_SPRITES_SMOKE_OK"),
        "the smoke did not print EMITTER_SPRITES_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("emitter_sprites_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
}
