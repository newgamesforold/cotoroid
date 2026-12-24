// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot combat HUD smoke tests (ADR-0047): execute `smoke/combat_hud.tscn` and
//! `smoke/combat_pause.tscn` headlessly against a stand-in world with synthetic data.
//!
//! * The HUD loads, draws a frame for each party member, updates from the data, hides when no
//!   party member is in combat and during a conversation or with a panel open, routes the bar
//!   keys, targets, orders, quick items and the Use button to the right commands, keeps its
//!   layout in a fight, says why a free item was refused, and has no key clashes.
//! * The action bar picker assigns, moves, swaps and clears slots (drag and drop callbacks, click flows,
//!   a slot key over a card), stores a layout per character in a scratch file and reads it back, falls
//!   back to the automatic layout on a corrupt or malformed file, adds a newly learned power once, keeps
//!   a forgotten power greyed in place, and sends the right command for a key on a customised slot.
//! * The auto-pause fires once on an enemy sighted at the start of an encounter, waits out a
//!   conversation or a cutscene, and never fires where the pause cannot hold the clock.

use crate::common;

use std::time::Duration;

pub(crate) fn run_scene(scene: &str, marker: &str) {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(common::project_dir())
        .arg(scene);
    let out = common::run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "{scene} failed:\n{}", out.text);
    assert!(
        out.text.contains(marker),
        "{scene} did not print {marker}:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "{scene} had a script error:\n{}",
        out.text
    );
}

#[test]
fn godot_combat_hud_loads_updates_hides_and_routes_keys() {
    run_scene("res://smoke/combat_hud.tscn", "COMBAT_HUD_OK");
}

#[test]
fn godot_combat_auto_pause_fires_once_and_only_in_a_windowed_run() {
    run_scene("res://smoke/combat_pause.tscn", "COMBAT_PAUSE_OK");
}

#[test]
fn godot_area_map_screen_and_mini_map() {
    run_scene("res://smoke/area_map.tscn", "AREA_MAP_OK");
}

#[test]
fn godot_map_return_button_asks_closes_and_sends_rapid_transit() {
    run_scene("res://smoke/transit_button.tscn", "TRANSIT_BUTTON_OK");
}

#[test]
fn godot_bar_picker_customises_stores_and_falls_back() {
    run_scene("res://smoke/bar_picker.tscn", "BAR_PICKER_OK");
}

#[test]
fn godot_combat_item_mode_setting_and_use_routes() {
    run_scene("res://smoke/combat_item_mode.tscn", "COMBAT_ITEM_MODE_OK");
}
