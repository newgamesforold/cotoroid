// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the on-screen pad keyboard: executes `smoke/pad_keyboard.tscn` headlessly.
//!
//! * A LineEdit that takes focus while the last input was a pad opens the keyboard; keys type, X
//!   backspaces, Y spaces, the triggers move the cursor, Start writes back and submits, B cancels,
//!   `max_length` is kept, and it stays shut for the keyboard, mouse and read-only fields.

use crate::combat_hud_smoke::run_scene;

#[test]
fn godot_pad_keyboard_edits_line_edits() {
    run_scene("res://smoke/pad_keyboard.tscn", "PAD_KEYBOARD_OK");
}
