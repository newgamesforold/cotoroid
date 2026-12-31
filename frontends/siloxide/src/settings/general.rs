// SPDX-License-Identifier: GPL-3.0-or-later
//! The rules, the controls, saving and comfort.

use siloxide::prelude::*;
use siloxide::settings::{Setting, SettingValue, SettingsList, SettingsTree};

use super::hundred;

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    let list = list.section("gameplay", "Game");
    let list = rules(list);
    let list = list
        .section("cutscenes", "Cutscenes")
        .add(Setting::switch(
            "cutscenes.skip_all",
            "Allow skipping every cutscene",
            false,
        ))
        .section("saves", "Saves")
        .add(Setting::switch("saves.autosave", "Autosave", true));
    let list = content(list);
    let list = minigames(list);
    let list = shown(list);
    let list = comfort(list);
    controls(list)
}

fn rules(list: SettingsList) -> SettingsList {
    let smart = [("smart", "Smart"), ("classic", "Classic")];
    let classic = [smart[1], smart[0]];
    list.add(Setting::choice(
        "gameplay.difficulty",
        "Difficulty",
        &[
            ("easy", "Easy"),
            ("normal", "Normal"),
            ("difficult", "Difficult"),
        ],
        "normal",
    ))
    .add(Setting::choice(
        "gameplay.party_tactics",
        "Party tactics",
        &smart,
        "smart",
    ))
    .add(Setting::choice(
        "gameplay.enemy_tactics",
        "Enemy tactics",
        &classic,
        "classic",
    ))
    .add(Setting::switch(
        "gameplay.companion_healing_items",
        "Companions use healing items",
        true,
    ))
    .add(Setting::switch(
        "gameplay.companion_buff_items",
        "Companions use buff items",
        true,
    ))
}

/// What is played with. The page of the mods sets these too.
fn content(list: SettingsList) -> SettingsList {
    list.section("content", "Content")
        .add(Setting::switch("content.use_mods", "Play with mods", false))
        // Not something to look for among the settings, but to be remembered.
        .section(super::HIDDEN, "")
        .add(Setting::switch(
            "hidden.mods_howto_open",
            "Mods page: how mods work panel",
            true,
        ))
}

fn minigames(list: SettingsList) -> SettingsList {
    list.section("minigames", "Minigames")
        .add(Setting::switch(
            "minigames.stand_in",
            "Minigames: stand in (win)",
            false,
        ))
        .add(Setting::choice(
            "minigames.aim_sensitivity",
            "Turret aim sensitivity",
            &[
                ("0.05", "Low"),
                ("0.1", "Normal"),
                ("0.2", "High"),
                ("0.35", "Highest"),
            ],
            "0.1",
        ))
}

fn shown(list: SettingsList) -> SettingsList {
    list.section("display", "On the screen")
        .add(Setting::switch(
            "display.status_looks",
            "Show status effects on characters",
            true,
        ))
        .add(Setting::switch(
            "display.party_effects",
            "Show effects under party portraits",
            true,
        ))
        .add(Setting::choice(
            "display.startup_movies",
            "Startup movies",
            &[
                ("first", "First launch only"),
                ("every", "Every launch"),
                ("never", "Never"),
            ],
            "first",
        ))
}

/// What the engine offers beyond the Godot frontend.
fn comfort(list: SettingsList) -> SettingsList {
    let change = |tree: &mut Tree, _: &SettingValue| {
        let is_on = |name| tree.setting(name).is_on();
        tree.set_comfort(Comfort::new(
            is_on("comfort.less_motion"),
            is_on("comfort.fewer_flashes"),
        ));
    };
    list.section("comfort", "Comfort")
        .add(Setting::switch("comfort.less_motion", "Less motion", false).on_change(change))
        .add(Setting::switch("comfort.fewer_flashes", "Fewer flashes", false).on_change(change))
}

fn controls(list: SettingsList) -> SettingsList {
    list.section("controls", "Controls")
        .add(Setting::choice(
            "controls.style",
            "Control system",
            &[("mouse_look", "Mouse look"), ("cursor", "Cursor")],
            "mouse_look",
        ))
        .add(hundred(
            "controls.mouse_sensitivity",
            "Mouse sensitivity",
            50.0,
        ))
        .add(hundred(
            "controls.stick_sensitivity",
            "Gamepad look speed",
            50.0,
        ))
        .add(Setting::switch(
            "controls.invert_look",
            "Invert vertical look",
            false,
        ))
        .add(Setting::switch(
            "controls.show_reticle",
            "Show reticle",
            true,
        ))
}
