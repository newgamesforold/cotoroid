// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the Force wheel (`scripts/force_wheel.gd`, opened by `gamepad.gd`): executes
//! `smoke/force_wheel.tscn` headlessly against the HUD smoke's stand-in world. No game content.

use crate::combat_hud_smoke::run_scene;

#[test]
fn godot_force_wheel_selects_and_casts() {
    run_scene("res://smoke/force_wheel.tscn", "FORCE_WHEEL_OK");
}
