// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player has changed before a run: other keys, another way to look, an interface of another size, or a second device in
//! the hand. The settings are written into a file of the run, as the program itself writes them, and never into the player's own.

use std::collections::BTreeMap;

use clap::ValueEnum;
use cotoroid_siloxide::keys;
use siloxide::app::Folders;
use siloxide::prelude::*;

use crate::player::Style;

/// What is not as it is at first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum Change {
    #[default]
    Nothing,
    /// The hands lie one key further to the right, and most keys do what another one does otherwise.
    Keys,
    /// Up is down.
    Inverted,
    /// The interface is as small as it can be, or as large.
    Small,
    Large,
    /// The player takes the mouse or the gamepad in the middle of each step, and goes back to the other later.
    Switching,
}

impl Change {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Keys => "keys",
            Self::Inverted => "inverted",
            Self::Small => "small",
            Self::Large => "large",
            Self::Switching => "switching",
        }
    }
}

impl Change {
    /// The name of a way to play with this change.
    pub fn of(self, style: Style) -> String {
        match self {
            Self::Nothing => style.name().to_owned(),
            _ => format!("{}-{}", self.name(), style.name()),
        }
    }
}

/// Which ways to play go with which change. Those that a change does nothing to are left out.
pub const RUNS: [(Change, Style); 12] = [
    (Change::Keys, Style::MouseLook),
    (Change::Keys, Style::Cursor),
    (Change::Inverted, Style::MouseLook),
    (Change::Inverted, Style::Gamepad),
    (Change::Small, Style::MouseLook),
    (Change::Small, Style::Gamepad),
    (Change::Small, Style::Cursor),
    (Change::Large, Style::MouseLook),
    (Change::Large, Style::Gamepad),
    (Change::Large, Style::Cursor),
    (Change::Switching, Style::MouseLook),
    (Change::Switching, Style::Gamepad),
];

/// The keys that the player uses here: the action, the key at first, and the other one. The program is not asked, since it would be
/// right whatever it does. Some of the others are what something else is at first, so that a key that still does what it did is noticed.
const KEYS: [(&str, &str, &str); 24] = [
    ("move_forward", "KeyW", "KeyE"),
    ("move_back", "KeyS", "KeyD"),
    ("strafe_left", "KeyA", "KeyS"),
    ("strafe_right", "KeyD", "KeyF"),
    ("camera_rotate_left", "KeyQ", "KeyW"),
    ("camera_rotate_right", "KeyE", "KeyR"),
    ("tactical_pause", "Space", "KeyO"),
    ("loot_take_all", "KeyR", "KeyT"),
    ("next_target", "KeyF", "KeyG"),
    ("previous_target", "Shift+KeyF", "Shift+KeyG"),
    ("quick_throw", "KeyG", "KeyQ"),
    ("switch_control_style", "F11", "F10"),
    ("quick_save", "F5", "F6"),
    ("quick_load", "F9", "F5"),
    ("attack_target", "Enter", "KeyN"),
    ("dialogue_continue", "Enter", "KeyB"),
    ("next_party_member", "Tab", "Backquote"),
    ("toggle_stealth", "KeyZ", "F2"),
    ("open_inventory", "KeyI", "KeyU"),
    ("open_forms", "KeyU", "F3"),
    ("open_character", "KeyC", "KeyI"),
    ("open_party", "KeyP", "KeyA"),
    ("open_map", "KeyM", "KeyP"),
    ("open_journal", "KeyJ", "KeyM"),
];
/// The replies and the slots of the action bar are counted, and with other keys each has that of the next one.
const COUNTED: [(&str, usize); 2] = [("dialogue_reply_", 9), ("action_bar_", 10)];

/// The key for something that the player does, if this run knows it.
pub fn key(change: Change, action: &str) -> Option<String> {
    let has_others = change == Change::Keys;
    for (name, count) in COUNTED {
        if let Some(place) = action.strip_prefix(name) {
            let place: usize = place.parse().ok().filter(|place| *place <= count)?;
            return Some(format!("Digit{}", (place + usize::from(has_others)) % 10));
        }
    }
    let (_, usual, other) = KEYS.iter().find(|one| one.0 == action)?;
    Some(if has_others { other } else { usual }.to_string())
}

/// Every action that has another key here.
fn actions() -> impl Iterator<Item = String> {
    let counted = COUNTED
        .iter()
        .flat_map(|(name, count)| (1..=*count).map(move |place| format!("{name}{place}")));
    let known = KEYS.iter().map(|one| one.0.to_owned());
    known.chain(counted)
}

/// Which section of the settings an action is in.
fn group(action: &str) -> &'static str {
    let own = keys::ACTIONS.iter().find(|one| one.name == action);
    match own {
        Some(own) => own.group,
        None if action.starts_with("dialogue") => "conversation",
        None => "bar",
    }
}

/// Write the file with the settings, where the program will look for it.
pub fn write(change: Change, folders: &Folders) -> Result<(), BoxError> {
    let text = match change {
        Change::Nothing | Change::Switching => return Ok(()),
        Change::Keys => {
            let mut groups: BTreeMap<&str, String> = BTreeMap::new();
            for action in actions() {
                let key = key(change, &action).ok_or("a key is missing")?;
                let own = groups.entry(group(&action)).or_default();
                *own += &format!("{action} = [\"{key}\"]\n");
            }
            let groups = groups.into_iter();
            groups
                .map(|(name, lines)| format!("[keys_{name}]\n{lines}"))
                .collect()
        }
        Change::Inverted => "[controls]\ninvert_look = true\n".to_owned(),
        Change::Small => "[graphics]\nui_scale = \"75\"\n".to_owned(),
        Change::Large => "[graphics]\nui_scale = \"150\"\n".to_owned(),
    };
    std::fs::create_dir_all(&folders.config)?;
    std::fs::write(folders.config.join("siloxide.toml"), text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use siloxide::input::{ActionMap, Binding};

    use super::*;

    fn map() -> ActionMap {
        let mut actions = ActionMap::new();
        keys::install(&mut actions, keys::Layout::Modern);
        actions
    }

    #[test]
    fn the_keys_at_first_are_those_of_the_program() -> Result<(), BoxError> {
        let map = map();
        for action in actions() {
            let usual = key(Change::Nothing, &action).ok_or("no key")?;
            let own = map.bindings(&action).first().copied();
            assert_eq!(own, Some(usual.parse::<Binding>()?), "{action}");
        }
        Ok(())
    }

    #[test]
    fn none_of_the_other_keys_does_two_things() -> Result<(), BoxError> {
        let mut map = map();
        for action in actions() {
            let other = key(Change::Keys, &action).ok_or("no key")?;
            map.set_bindings(&action, [other.parse::<Binding>()?]);
        }
        for action in actions() {
            for binding in map.bindings(&action) {
                let twice = map.conflicts(&action, binding);
                assert!(twice.is_empty(), "{action}: {twice:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_change_is_written_where_the_program_looks() -> Result<(), BoxError> {
        let own = tempfile::tempdir()?;
        let folders = Folders::inside(own.path());
        write(Change::Nothing, &folders)?;
        assert!(!folders.config.exists());
        write(Change::Keys, &folders)?;
        let text = std::fs::read_to_string(folders.config.join("siloxide.toml"))?;
        assert!(
            text.contains("[keys_saves]\nquick_save = [\"F6\"]\n"),
            "{text}"
        );
        Ok(())
    }
}
