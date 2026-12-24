// SPDX-License-Identifier: GPL-3.0-or-later

//! The conversation panel's subtitles under a voice (`smoke/subtitle_carry.tscn`), headless with
//! a stand-in world and voice: a `##` string shows its first page, a line without text shows the
//! voiced string's unshown pages while the voice plays (a training montage cutscene).

use crate::combat_hud_smoke::run_scene;

#[test]
fn godot_subtitle_pages_follow_the_voice_under_lines_without_text() {
    run_scene("res://smoke/subtitle_carry.tscn", "SUBTITLE_CARRY_OK");
}
