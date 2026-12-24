// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot controller-menus smoke (controller interface, piece 3): executes `smoke/pad_menus.tscn`
//! headlessly against stand-in worlds with synthetic data.
//!
//! * Each in-game screen takes the pad's SCREEN context (a conversation the DIALOGUE one) when it opens
//!   and gives it back; focus lands on a control on open; the D-pad moves it; A presses it; B closes the
//!   screen or backs out of a sub-view.
//! * The hub's LB / RB cycle every tab and wrap, a click switches tab, Start and B close it, and it opens
//!   on the last tab used.
//! * The dialogue's and the terminal's D-pad move the reply and A answers it; the inventory marks the
//!   triggers handled, switches member on Y, and takes everything from a container on X; the map pans on
//!   the right stick and zooms on the triggers.

use crate::combat_hud_smoke::run_scene;

#[test]
fn godot_pad_menus_focus_navigate_and_close() {
    run_scene("res://smoke/pad_menus.tscn", "PAD_MENUS_OK");
}
