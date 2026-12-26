// SPDX-License-Identifier: GPL-3.0-or-later
//! What the keys do, before the player changes it. The names and the keys are those of the Godot frontend's modern layout.

use siloxide::input::{ActionMap, Binding};

/// The sets of actions, of which one is in use at a time.
pub const WORLD: &str = "world";
pub const TALK: &str = "talk";
pub const MINIGAME: &str = "minigame";

/// What one does in a race or a turret game.
pub const STEER_LEFT: &str = "minigame_steer_left";
pub const STEER_RIGHT: &str = "minigame_steer_right";
pub const FIRE: &str = "minigame_fire";
pub const JUMP: &str = "minigame_jump";

/// Something that the player can do with a key.
#[derive(Debug)]
pub struct Action {
    pub name: &'static str,
    /// The part of the settings that it is in.
    pub group: &'static str,
    /// What the player is told that it does.
    pub title: &'static str,
    keys: &'static [&'static str],
    /// The keys of the original game, where they are others.
    classic: Option<&'static [&'static str]>,
}

const fn new(
    name: &'static str,
    group: &'static str,
    title: &'static str,
    keys: &'static [&'static str],
) -> Action {
    Action {
        name,
        group,
        title,
        keys,
        classic: None,
    }
}

impl Action {
    /// With these keys in the layout of the original game.
    const fn classic(self, keys: &'static [&'static str]) -> Self {
        Self {
            classic: Some(keys),
            ..self
        }
    }
}

/// The groups of actions, with their titles and when they work.
pub const GROUPS: [(&str, &str, &str); 8] = [
    ("movement", "Movement and camera", WORLD),
    ("play", "Party and pause", WORLD),
    ("screens", "Screens", WORLD),
    ("saves", "Saves", WORLD),
    ("conversation", "Conversation", TALK),
    ("bar", "Action bar", WORLD),
    ("combat", "Combat", WORLD),
    ("minigame", "Minigames (races and turrets)", MINIGAME),
];

/// Everything but the replies and the slots of the action bar, which [`install`] counts.
pub const ACTIONS: &[Action] = &[
    new(
        "move_forward",
        "movement",
        "Move forward",
        &["KeyW", "ArrowUp"],
    ),
    new("move_back", "movement", "Move back", &["KeyS", "ArrowDown"]),
    new("strafe_left", "movement", "Strafe left", &["KeyA"]).classic(&["KeyZ"]),
    new("strafe_right", "movement", "Strafe right", &["KeyD"]).classic(&["KeyC"]),
    new(
        "camera_rotate_left",
        "movement",
        "Rotate the camera left",
        &["KeyQ", "ArrowLeft"],
    )
    .classic(&["KeyA", "ArrowLeft"]),
    new(
        "camera_rotate_right",
        "movement",
        "Rotate the camera right",
        &["KeyE", "ArrowRight"],
    )
    .classic(&["KeyD", "ArrowRight"]),
    new(
        "walk",
        "movement",
        "Hold to walk",
        &["ShiftLeft", "ShiftRight"],
    )
    .classic(&["KeyB"]),
    new("tactical_pause", "play", "Tactical pause", &["Space"]),
    new(
        "next_party_member",
        "play",
        "Take control of the next party member",
        &["Tab"],
    ),
    new(
        "close_panel",
        "play",
        "Close the open panel, else the pause menu",
        &["Escape"],
    ),
    new(
        "loot_take_all",
        "play",
        "Take everything from the open container and close it",
        &["KeyR"],
    ),
    new(
        "free_cursor",
        "play",
        "Mouse look: show the cursor (press again to look with the mouse)",
        &["CapsLock"],
    ),
    new(
        "switch_control_style",
        "play",
        "Switch between Mouse look and Cursor controls",
        &["F11"],
    ),
    new(
        "toggle_stealth",
        "play",
        "Stealth mode on or off (needs Stealth ranks and a stealth field generator)",
        &["KeyZ"],
    )
    .classic(&["KeyG"]),
    new("open_inventory", "screens", "Inventory", &["KeyI"]),
    new(
        "inventory_prev_member",
        "screens",
        "Inventory: previous member",
        &["PageUp"],
    ),
    new(
        "inventory_next_tab",
        "screens",
        "Inventory: next tab",
        &["BracketRight"],
    ),
    new(
        "inventory_prev_tab",
        "screens",
        "Inventory: previous tab",
        &["BracketLeft"],
    ),
    new("open_character", "screens", "Character sheet", &["KeyC"]).classic(&["KeyP"]),
    new("open_journal", "screens", "Journal", &["KeyJ"]).classic(&["KeyL"]),
    new(
        "open_abilities",
        "screens",
        "Abilities (the leader's powers)",
        &["KeyK"],
    ),
    new("open_log", "screens", "Message log", &["KeyL"]).classic(&["KeyJ"]),
    new("open_map", "screens", "Map", &["KeyM"]),
    new("open_party", "screens", "Party screen (stances)", &["KeyP"]).classic(&["KeyN"]),
    new(
        "open_forms",
        "screens",
        "Force forms of the leader (KotOR II)",
        &["KeyU"],
    ),
    new("quick_save", "saves", "Quick-save", &["F5"]).classic(&["F4"]),
    new("quick_load", "saves", "Quick-load", &["F9"]).classic(&["F5"]),
    new(
        "dialogue_continue",
        "conversation",
        "Skip the line / continue",
        &["Enter", "NumpadEnter", "Space"],
    ),
    new(
        "skip_cutscene",
        "conversation",
        "Skip the whole cutscene (press twice)",
        &["Escape"],
    ),
    new(
        "dialogue_history",
        "conversation",
        "Show or hide what was said",
        &["KeyH"],
    ),
    new(
        "next_target",
        "combat",
        "Next enemy target (nearest to the camera first)",
        &["KeyF"],
    ),
    new(
        "previous_target",
        "combat",
        "Previous enemy target",
        &["Shift+KeyF"],
    ),
    new(
        "attack_target",
        "combat",
        "Attack the selected target",
        &["Enter", "NumpadEnter"],
    ),
    new(
        "clear_last_order",
        "combat",
        "Remove the last queued order",
        &["Backspace"],
    ),
    new(
        "clear_all_orders",
        "combat",
        "Clear every queued order",
        &["Shift+Backspace"],
    ),
    new(
        "quick_item_1",
        "combat",
        "Quick healing item (the chosen one)",
        &["KeyV"],
    ),
    new(
        "quick_item_2",
        "combat",
        "Quick stim (the chosen one)",
        &["KeyB"],
    )
    .classic(&["KeyT"]),
    new(
        "quick_throw",
        "combat",
        "Quick grenade (the chosen one)",
        &["KeyG"],
    )
    .classic(&["KeyQ"]),
    new(
        "quick_shield",
        "combat",
        "Quick shield (the chosen energy shield)",
        &["KeyH"],
    ),
    new(
        "show_hit_terms",
        "combat",
        "Hold: show the hovered character's effects and hit-chance reasons",
        &["AltLeft", "AltRight"],
    ),
    new(
        "open_bar_picker",
        "combat",
        "Edit the action bar (pick the attacks and powers on it)",
        &["KeyY"],
    ),
    new(
        "pin_action_bar",
        "combat",
        "Action bar and weapons out of combat",
        &["KeyX"],
    ),
    new(
        STEER_LEFT,
        "minigame",
        "Swoop race: steer left",
        &["KeyA", "ArrowLeft"],
    ),
    new(
        STEER_RIGHT,
        "minigame",
        "Swoop race: steer right",
        &["KeyD", "ArrowRight"],
    ),
    new(
        FIRE,
        "minigame",
        "Swoop race: shift gear; turret: fire",
        &["Space", "Mouse Left", "Pad South", "Pad RightTrigger+"],
    ),
    new(
        JUMP,
        "minigame",
        "Swoop race: jump (KotOR II)",
        &["KeyW", "ArrowUp", "Pad West"],
    ),
];

/// The Escape key is the menu's and the skipping's, and nothing else can be put in its place.
pub const FIXED: [&str; 2] = ["close_panel", "skip_cutscene"];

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

/// Which keys do what, before the player changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Modern,
    /// The keys of the original game.
    Classic,
}

/// The action that picks a reply, or a slot of the action bar, by its place from 0.
#[must_use]
pub fn reply(place: usize) -> String {
    format!("dialogue_reply_{}", place + 1)
}

#[must_use]
pub fn slot(place: usize) -> String {
    format!("action_bar_{}", place + 1)
}

/// The names and titles of the replies, or of the slots of the action bar.
pub fn counted(group: &str) -> Vec<(String, String)> {
    let (count, name, title): (_, fn(usize) -> String, _) = match group {
        "conversation" => (9, reply, "Reply"),
        "bar" => (10, slot, "Action bar slot"),
        _ => return Vec::new(),
    };
    (0..count)
        .map(|place| (name(place), format!("{title} {}", place + 1)))
        .collect()
}

/// Add all actions with the keys of a layout.
pub fn install(actions: &mut ActionMap, layout: Layout) {
    let mut add = |name: &str, keys: &[&str], group: &str| {
        let keys = keys.iter().filter_map(|key| key.parse::<Binding>().ok());
        actions.add(name, keys);
        // Shift with a slot of the bar puts it into the queue.
        let is_loose =
            MOVES.contains(&name) || LOOSE.contains(&name) || ["bar", "minigame"].contains(&group);
        actions.set_exact(name, !is_loose);
        let set = GROUPS.iter().find(|(known, ..)| *known == group);
        let set = set.map_or(WORLD, |(.., set)| set);
        match name {
            // The last save can be loaded also when the player is dead or someone talks.
            "quick_load" => {}
            "close_panel" => actions.set_sets(name, &[set, MINIGAME]),
            _ => actions.set_sets(name, &[set]),
        }
    };
    for action in ACTIONS {
        let keys = match (layout, action.classic) {
            (Layout::Classic, Some(keys)) => keys,
            _ => action.keys,
        };
        add(action.name, keys, action.group);
    }
    for group in ["conversation", "bar"] {
        for (place, (name, _)) in counted(group).iter().enumerate() {
            let digit = (place + 1) % 10;
            let keys = [format!("Digit{digit}"), format!("Numpad{digit}")];
            add(name, &[&keys[0], &keys[1]], group);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_known_and_none_does_two_things() {
        for layout in [Layout::Modern, Layout::Classic] {
            let mut actions = ActionMap::new();
            install(&mut actions, layout);
            for Action { name, keys, .. } in ACTIONS {
                if layout == Layout::Modern {
                    assert_eq!(actions.bindings(name).len(), keys.len(), "{name}");
                }
                assert!(!actions.bindings(name).is_empty(), "{name}");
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

    #[test]
    fn every_action_is_in_a_group() {
        for action in ACTIONS {
            assert!(
                GROUPS.iter().any(|(group, ..)| *group == action.group),
                "{}",
                action.name
            );
        }
    }
}
