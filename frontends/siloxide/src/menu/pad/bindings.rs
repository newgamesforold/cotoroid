// SPDX-License-Identifier: GPL-3.0-or-later
//! Which button does what in the world, where the player may choose: the rules of `keymap.gd`. The choice is kept in the file
//! that the Godot frontend keeps it in, `pad_bindings.cfg` in the folder of the program's data, with its names and its numbers
//! of the buttons, so that it holds in both.

use std::collections::BTreeMap;
use std::path::PathBuf;

use siloxide::app::Folders;
use siloxide::input::PadButton;
use siloxide::prelude::*;

const FILE: &str = "pad_bindings.cfg";
const SECTION: &str = "[pad]";

/// The actions that can be on another button, with the button that they are on at first.
pub const REBINDABLE: [(&str, PadButton); 10] = [
    ("attack_target", PadButton::West),
    ("next_target", PadButton::RightShoulder),
    ("previous_target", PadButton::LeftShoulder),
    ("next_party_member", PadButton::North),
    ("tactical_pause", PadButton::Back),
    ("quick_item_1", PadButton::DpadUp),
    ("quick_item_2", PadButton::DpadRight),
    ("quick_throw", PadButton::DpadLeft),
    ("clear_last_order", PadButton::DpadDown),
    ("show_hit_terms", PadButton::LeftStick),
];

/// The buttons that may be chosen, with their numbers in the file and how they are written. Start opens the pages, and the
/// triggers are for the chords.
const BUTTONS: [(PadButton, i32, &str); 13] = [
    (PadButton::South, 0, "A"),
    (PadButton::East, 1, "B"),
    (PadButton::West, 2, "X"),
    (PadButton::North, 3, "Y"),
    (PadButton::Back, 4, "View"),
    (PadButton::LeftStick, 7, "L3"),
    (PadButton::RightStick, 8, "R3"),
    (PadButton::LeftShoulder, 9, "LB"),
    (PadButton::RightShoulder, 10, "RB"),
    (PadButton::DpadUp, 11, "Up"),
    (PadButton::DpadDown, 12, "Down"),
    (PadButton::DpadLeft, 13, "Left"),
    (PadButton::DpadRight, 14, "Right"),
];

/// How a button is written. `None` for one that cannot be chosen.
#[must_use]
pub fn label(button: PadButton) -> Option<&'static str> {
    let own = BUTTONS.iter().find(|(own, ..)| *own == button);
    own.map(|(.., label)| *label)
}

/// What the player has changed: the button of an action, or none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bindings(BTreeMap<&'static str, Option<PadButton>>);

fn usual(action: &str) -> Option<PadButton> {
    let own = REBINDABLE.iter().find(|(own, _)| *own == action);
    own.map(|(_, button)| *button)
}

fn known(action: &str) -> Option<&'static str> {
    let own = REBINDABLE.iter().find(|(own, _)| *own == action);
    own.map(|(own, _)| *own)
}

impl Bindings {
    /// The button of an action, if it can be chosen and is on one.
    #[must_use]
    pub fn button(&self, action: &str) -> Option<PadButton> {
        match self.0.get(action) {
            Some(chosen) => *chosen,
            None => usual(action),
        }
    }

    /// The action on a button.
    #[must_use]
    pub fn action(&self, button: PadButton) -> Option<&'static str> {
        let mut all = REBINDABLE.iter().map(|(action, _)| *action);
        all.find(|action| self.button(action) == Some(button))
    }

    #[must_use]
    pub fn is_usual(&self, action: &str) -> bool {
        !self.0.contains_key(action)
    }

    fn set(&mut self, action: &str, button: Option<PadButton>) {
        let Some(action) = known(action) else { return };
        if button == usual(action) {
            self.0.remove(action);
        } else {
            self.0.insert(action, button);
        }
    }

    /// Put an action on a button. If another one is there, nothing is changed and that one is returned.
    pub fn assign(&mut self, action: &str, button: PadButton) -> Result<(), &'static str> {
        match self.action(button).filter(|other| *other != action) {
            Some(other) => Err(other),
            None => {
                self.set(action, Some(button));
                Ok(())
            }
        }
    }

    /// Take a button from whoever has it. With `swaps` that one gets the button that this action had.
    pub fn take(&mut self, action: &str, button: PadButton, swaps: bool) {
        let had = self.button(action);
        if let Some(other) = self.action(button).filter(|other| *other != action) {
            self.set(other, had.filter(|_| swaps));
        }
        self.set(action, Some(button));
    }

    /// Give an action its usual button again. Another one that has it meanwhile gets the one that this action had.
    pub fn reset(&mut self, action: &str) {
        if let Some(button) = usual(action) {
            self.take(action, button, true);
        }
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }

    /// What a file says. Anything that is not known is left out, and two actions on one button bring back the usual ones.
    #[must_use]
    pub fn read(text: &str) -> Self {
        let mut bindings = Self::default();
        let mut is_within = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                is_within = line == SECTION;
                continue;
            }
            let Some((name, value)) = line.split_once('=').filter(|_| is_within) else {
                continue;
            };
            let number: Option<i32> = value.trim().parse().ok();
            let button = number.and_then(|number| {
                let own = BUTTONS.iter().find(|(_, own, _)| *own == number);
                own.map(|(button, ..)| *button)
            });
            if button.is_some() || number == Some(-1) {
                bindings.set(name.trim(), button);
            } else {
                log::warn!("the line “{line}” of the gamepad's buttons is ignored");
            }
        }
        let mut taken = Vec::new();
        for (action, _) in REBINDABLE {
            if let Some(button) = bindings.button(action) {
                if taken.contains(&button) {
                    log::warn!("two actions are on one button, so the usual buttons are used");
                    return Self::default();
                }
                taken.push(button);
            }
        }
        bindings
    }

    /// The file, or nothing if all is as usual.
    #[must_use]
    pub fn write(&self) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let mut text = format!("{SECTION}\n\n");
        for (action, _) in REBINDABLE {
            if let Some(button) = self.0.get(action) {
                let number = button.and_then(|button| {
                    let own = BUTTONS.iter().find(|(own, ..)| *own == button);
                    own.map(|(_, number, _)| *number)
                });
                text.push_str(&format!("{action}={}\n", number.unwrap_or(-1)));
            }
        }
        Some(text)
    }
}

fn file(tree: &Tree) -> Option<PathBuf> {
    Some(tree.resource::<Folders>()?.data.join(FILE))
}

/// What the player has chosen before.
#[must_use]
pub fn load(tree: &Tree) -> Bindings {
    let text = file(tree).and_then(|file| std::fs::read_to_string(file).ok());
    text.map(|text| Bindings::read(&text)).unwrap_or_default()
}

/// Keep the choice. With everything as usual there is no file.
pub fn save(tree: &Tree, bindings: &Bindings) -> std::io::Result<()> {
    let Some(file) = file(tree) else {
        return Err(std::io::Error::other("there is no folder for it"));
    };
    let Some(text) = bindings.write() else {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_godot_frontend_writes_is_read_and_written_the_same_way() {
        // As `ConfigFile` of Godot writes it.
        let text = "[pad]\n\nattack_target=0\nquick_throw=-1\n";
        let bindings = Bindings::read(text);
        assert_eq!(bindings.button("attack_target"), Some(PadButton::South));
        assert_eq!(bindings.button("quick_throw"), None);
        assert_eq!(
            bindings.button("next_target"),
            Some(PadButton::RightShoulder)
        );
        assert_eq!(bindings.write().as_deref(), Some(text));
        assert_eq!(Bindings::default().write(), None);
    }

    #[test]
    fn what_cannot_be_is_left_out() {
        let text = "[pad]\nopen_map=0\nattack_target=6\nnext_target=two\n[else]\nquick_throw=0\n";
        assert_eq!(Bindings::read(text), Bindings::default());
        // Two on one button.
        assert_eq!(
            Bindings::read("[pad]\nattack_target=10\n"),
            Bindings::default()
        );
    }

    #[test]
    fn a_button_that_is_taken_is_swapped_or_cleared() {
        let mut bindings = Bindings::default();
        let taken = bindings.assign("attack_target", PadButton::North);
        assert_eq!(taken, Err("next_party_member"));
        assert_eq!(bindings, Bindings::default());
        bindings.take("attack_target", PadButton::North, true);
        assert_eq!(bindings.button("next_party_member"), Some(PadButton::West));
        bindings.take("quick_throw", PadButton::North, false);
        assert_eq!(bindings.button("attack_target"), None);
        bindings.reset_all();
        assert_eq!(bindings, Bindings::default());
        bindings.take("attack_target", PadButton::North, true);
        bindings.reset("attack_target");
        assert_eq!(bindings, Bindings::default(), "no button has two");
    }
}
