// SPDX-License-Identifier: GPL-3.0-or-later
//! Which keys do what: a layout to begin with, and what the player has changed of it.

use siloxide::prelude::*;
use siloxide::settings::{Setting, SettingValue, SettingsList, SettingsTree};

use crate::keys::{self, ACTIONS, FIXED, GROUPS, Layout};

/// What the names of the sections of the keys begin with.
pub const PREFIX: &str = "keys_";

/// The layout that is in use.
#[derive(Debug)]
struct Used(Layout);

/// The setting of an action.
fn name(group: &str, action: &str) -> String {
    format!("{PREFIX}{group}.{action}")
}

/// All actions that can have other keys, with their group and title.
fn all() -> impl Iterator<Item = (&'static str, String, String)> {
    let counted = GROUPS.iter().flat_map(|(group, ..)| {
        let of_group = keys::counted(group).into_iter();
        of_group.map(|(action, title)| (*group, action, title))
    });
    ACTIONS
        .iter()
        .filter(|action| !FIXED.contains(&action.name))
        .map(|action| {
            (
                action.group,
                action.name.to_owned(),
                action.title.to_owned(),
            )
        })
        .chain(counted)
}

/// Begin with another layout. What the player has changed of the old one goes.
fn lay_out(tree: &mut Tree, layout: Layout) {
    // At the start this comes before the player's own keys, which are read after it.
    let is_other = tree.resource::<Used>().map(|used| used.0 != layout);
    if is_other == Some(false) {
        return;
    }
    tree.insert_resource(Used(layout));
    if let Some(input) = tree.resource_mut::<Input>() {
        keys::install(&mut input.actions, layout);
    }
    if is_other.is_some() {
        for (group, action, _) in all() {
            tree.set_setting(&name(group, &action), SettingValue::Keys(None));
        }
    }
}

/// Take the buttons of a gamepad out of what an action has: a file may still name some.
fn drop_buttons(tree: &mut Tree, action: &str) {
    if let Some(input) = tree.resource_mut::<Input>() {
        let all = input.actions.bindings(action);
        if all.iter().any(|binding| binding.trigger.is_pad()) {
            let keys = all.iter().filter(|binding| !binding.trigger.is_pad());
            let keys: Vec<_> = keys.copied().collect();
            input.actions.set_bindings(action, keys);
        }
    }
}

/// The longest title of a key's line that is not broken: a line has its keys beside it.
const TITLE: usize = 44;

/// A long title in two lines of about the same length, so that the keys beside it have their room.
fn balanced(title: &str) -> String {
    if title.chars().count() <= TITLE {
        return title.to_owned();
    }
    let middle = title.len() / 2;
    let spaces = title.match_indices(' ').map(|(at, _)| at);
    let Some(at) = spaces.min_by_key(|at| at.abs_diff(middle)) else {
        return title.to_owned();
    };
    format!("{}\n{}", &title[..at], &title[at + 1..])
}

pub fn add(list: SettingsList) -> SettingsList {
    let layouts = Setting::choice(
        "controls.layout",
        "Key layout",
        &[("modern", "Modern"), ("classic", "Classic")],
        "modern",
    )
    .on_change(|tree, value| {
        let layout = match value.choice() {
            "classic" => Layout::Classic,
            _ => Layout::Modern,
        };
        lay_out(tree, layout);
    });
    let mut list = list.add(layouts);
    for (group, title, _) in GROUPS {
        list = list.section(&format!("{PREFIX}{group}"), title);
    }
    all().fold(list, |list, (group, action, title)| {
        let setting = Setting::keys(&name(group, &action), &balanced(&title), &action);
        // The buttons of a gamepad are chosen on the page of the gamepad. One that is given here as well would act beside
        // what that page says. Only races and turrets have their buttons here.
        list.add(if group == "minigame" {
            setting
        } else {
            setting
                .key_slots(2, 0)
                .on_change(move |tree, _| drop_buttons(tree, &action))
        })
    })
}

#[cfg(test)]
mod tests {
    use siloxide::input::Binding;

    use super::*;

    fn first(tree: &Tree, action: &str) -> Option<Binding> {
        tree.resource::<Input>()?
            .actions
            .bindings(action)
            .first()
            .copied()
    }

    #[test]
    fn another_layout_drops_what_was_changed() -> Result<(), BoxError> {
        // Only while the program runs its tree is the input in it, so everything happens at the start.
        siloxide::testing::Robot::new(crate::config(), |tree, _| {
            super::super::install(tree)?;
            check(tree);
            Ok(())
        })?;
        Ok(())
    }

    fn check(tree: &mut Tree) {
        let own = SettingValue::Keys(Some(vec!["KeyO".to_owned()]));
        tree.set_setting("keys_screens.open_map", own);
        assert_eq!(first(tree, "open_map"), "KeyO".parse().ok());
        assert_eq!(first(tree, "open_journal"), "KeyJ".parse().ok());
        tree.set_setting("controls.layout", "classic");
        assert_eq!(first(tree, "open_map"), "KeyM".parse().ok());
        assert_eq!(first(tree, "open_journal"), "KeyL".parse().ok());
    }
}
