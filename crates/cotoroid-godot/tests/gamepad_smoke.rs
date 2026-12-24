// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the gamepad's world and combat layer (`scripts/gamepad.gd`, the combat HUD's
//! trigger chords and aim stepping): executes `smoke/gamepad_smoke.tscn` headlessly against the HUD
//! smoke's stand-in world with synthetic joypad events. No game content.

use crate::combat_hud_smoke::run_scene;

#[test]
fn godot_gamepad_routes_world_and_combat() {
    run_scene("res://smoke/gamepad_smoke.tscn", "GAMEPAD_OK");
}
