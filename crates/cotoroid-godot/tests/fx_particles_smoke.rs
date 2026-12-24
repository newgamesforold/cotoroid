// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the modern particles and sprites (`scripts/fx_particles.gd`,
//! `fx_particles_watch.gd`, `scripts/emitters.gd`).
//!
//! `godot_fx_particles_smoke_runs_and_passes` executes `smoke/fx_particles.tscn`
//! headlessly: synthetic emitters of each class, what `apply` builds for them, the
//! views each tier shows, keyed emitters following their clips, the modern sprite
//! materials, lightning, the particle budget and the fire-light cap. No game content.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_fx_particles_smoke_runs_and_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_particles.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot fx particles smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_PARTICLES_SMOKE_OK"),
        "the smoke did not print FX_PARTICLES_SMOKE_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("fx_particles_smoke FAIL"),
        "a check failed:\n{}",
        out.text
    );
}
