// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the controller foundation: executes `smoke/pad_input.tscn` headlessly.
//!
//! * The last device switches between pad and keyboard/mouse on synthetic events (and ignores mouse
//!   motion while the mouse is captured); the built-in ui_* actions have joypad events; the pad's
//!   context stack pushes and pops by owner; `KEYMAP.hint` and the key hints answer for both devices
//!   and redraw when the device changes.

use crate::combat_hud_smoke::run_scene;

#[test]
fn godot_pad_input_switches_device_binds_ui_actions_and_redraws_hints() {
    run_scene("res://smoke/pad_input.tscn", "PAD_INPUT_OK");
}
