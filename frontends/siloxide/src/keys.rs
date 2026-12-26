// SPDX-License-Identifier: GPL-3.0-or-later
//! What the keys do, before the player changes it. The names and the keys are those of the Godot frontend's modern layout.

use siloxide::input::{ActionMap, Binding};

/// The sets of actions, of which one is in use at a time.
pub const WORLD: &str = "world";
pub const TALK: &str = "talk";

/// Each action with its keys and the sets it works in. In none, it always works.
const ACTIONS: &[(&str, &[&str], &[&str])] = &[
    ("move_forward", &["KeyW", "ArrowUp"], &[WORLD]),
    ("move_back", &["KeyS", "ArrowDown"], &[WORLD]),
    ("strafe_left", &["KeyA"], &[WORLD]),
    ("strafe_right", &["KeyD"], &[WORLD]),
    ("camera_rotate_left", &["KeyQ", "ArrowLeft"], &[WORLD]),
    ("camera_rotate_right", &["KeyE", "ArrowRight"], &[WORLD]),
    ("walk", &["ShiftLeft", "ShiftRight"], &[WORLD]),
    ("tactical_pause", &["Space"], &[WORLD]),
    ("next_party_member", &["Tab"], &[WORLD]),
    ("close_panel", &["Escape"], &[WORLD]),
    ("loot_take_all", &["KeyR"], &[WORLD]),
    ("open_inventory", &["KeyI"], &[WORLD]),
    ("open_character", &["KeyC"], &[WORLD]),
    ("open_journal", &["KeyJ"], &[WORLD]),
    ("open_abilities", &["KeyK"], &[WORLD]),
    ("open_log", &["KeyL"], &[WORLD]),
    ("open_map", &["KeyM"], &[WORLD]),
    ("open_party", &["KeyP"], &[WORLD]),
    ("quick_save", &["F5"], &[WORLD]),
    ("quick_load", &["F9"], &[]),
    ("next_target", &["KeyF"], &[WORLD]),
    ("previous_target", &["Shift+KeyF"], &[WORLD]),
    ("attack_target", &["Enter", "NumpadEnter"], &[WORLD]),
    ("clear_last_order", &["Backspace"], &[WORLD]),
    ("clear_all_orders", &["Shift+Backspace"], &[WORLD]),
    ("toggle_stealth", &["KeyZ"], &[WORLD]),
    ("quick_item_1", &["KeyV"], &[WORLD]),
    ("quick_item_2", &["KeyB"], &[WORLD]),
    ("quick_throw", &["KeyG"], &[WORLD]),
    ("quick_shield", &["KeyH"], &[WORLD]),
    ("open_bar_picker", &["KeyY"], &[WORLD]),
    ("pin_action_bar", &["KeyX"], &[WORLD]),
    ("open_forms", &["KeyU"], &[WORLD]),
    ("show_hit_terms", &["AltLeft", "AltRight"], &[WORLD]),
    ("inventory_prev_member", &["PageUp"], &[WORLD]),
    ("inventory_next_tab", &["BracketRight"], &[WORLD]),
    ("inventory_prev_tab", &["BracketLeft"], &[WORLD]),
    (
        "dialogue_continue",
        &["Enter", "NumpadEnter", "Space"],
        &[TALK],
    ),
    ("skip_cutscene", &["Escape"], &[TALK]),
    ("dialogue_history", &["KeyH"], &[TALK]),
];

/// These work with other modifiers held as well, so that one can run while walking is held.
pub const MOVES: [&str; 7] = [
    "move_forward",
    "move_back",
    "strafe_left",
    "strafe_right",
    "camera_rotate_left",
    "camera_rotate_right",
    "walk",
];

/// With Shift these put something into the queue instead of doing it at once, and what shows more may be held with anything.
const LOOSE: [&str; 6] = [
    "attack_target",
    "quick_item_1",
    "quick_item_2",
    "quick_throw",
    "quick_shield",
    "show_hit_terms",
];

/// The action that picks a reply, or a slot of the action bar, by its place from 0.
#[must_use]
pub fn reply(place: usize) -> String {
    format!("dialogue_reply_{}", place + 1)
}

#[must_use]
pub fn slot(place: usize) -> String {
    format!("action_bar_{}", place + 1)
}

/// Add all actions with their first keys.
pub fn install(actions: &mut ActionMap) {
    let mut add = |name: &str, keys: &[&str], sets: &[&str]| {
        let keys = keys.iter().filter_map(|key| key.parse::<Binding>().ok());
        actions.add(name, keys);
        let is_loose = MOVES.contains(&name) || LOOSE.contains(&name);
        actions.set_exact(name, !is_loose && !name.starts_with("action_bar_"));
        actions.set_sets(name, sets);
    };
    for (name, keys, sets) in ACTIONS {
        add(name, keys, sets);
    }
    for place in 0..10 {
        let digit = (place + 1) % 10;
        let keys = [format!("Digit{digit}"), format!("Numpad{digit}")];
        let keys = [keys[0].as_str(), keys[1].as_str()];
        add(&slot(place), &keys, &[WORLD]);
        if place < 9 {
            add(&reply(place), &keys, &[TALK]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_known_and_none_does_two_things() {
        let mut actions = ActionMap::new();
        install(&mut actions);
        for (name, keys, _) in ACTIONS {
            assert_eq!(actions.bindings(name).len(), keys.len(), "{name}");
            for binding in actions.bindings(name) {
                assert_eq!(
                    actions.conflicts(name, binding),
                    Vec::<&str>::new(),
                    "{name}"
                );
            }
        }
        assert_eq!(actions.bindings(&reply(8)).len(), 2);
        assert_eq!(actions.bindings(&slot(9)).len(), 2);
    }
}
