// SPDX-License-Identifier: GPL-3.0-or-later
//! What the player can set, and what each setting is until they do. The names, the texts and the defaults are those of
//! `frontends/godot/scripts/settings.gd`; the file is this frontend's own, so that neither disturbs the other.
//!
//! Other parts of the program ask for a setting by its name with [`is_on`], [`number`] and [`choice`] whenever they need
//! it. What the engine does itself, such as the window and the volumes, is told to it here.

mod audio;
pub mod card;
mod combat;
mod conversation;
mod general;
pub mod graphics;
pub mod keys;
mod rules;

use std::path::PathBuf;

use siloxide::app::Folders;
use siloxide::prelude::*;
use siloxide::settings::{Setting, SettingValue, SettingsList, SettingsTree};

pub use audio::connect as connect_sound;
pub use rules::spawn;

/// The file, beside whatever else the program keeps for this user.
const FILE: &str = "siloxide.toml";

/// The section of what is remembered but not shown.
pub const HIDDEN: &str = "hidden";

/// Read the settings and put them into effect, unless they are there already.
pub fn install(tree: &mut Tree) -> Result<(), BoxError> {
    if tree.resource::<SettingsList>().is_some() {
        return Ok(());
    }
    let file = file(tree).ok_or("there is no folder for the settings")?;
    let mut list = SettingsList::new(siloxide::app::Settings::load(file)?);
    list = general::add(list);
    list = keys::add(list);
    list = combat::add(list);
    list = conversation::add(list);
    list = graphics::add(list);
    list = audio::add(list);
    tree.use_settings(list);
    Ok(())
}

fn file(tree: &Tree) -> Option<PathBuf> {
    Some(tree.resource::<Folders>()?.config.join(FILE))
}

/// Whether a switch is on.
///
/// # Panics
/// If there is no such setting, which every test that comes by here finds.
#[must_use]
pub fn is_on(tree: &Tree, name: &str) -> bool {
    tree.setting(name).is_on()
}

/// The number of a slider, or of a choice between numbers.
#[must_use]
pub fn number(tree: &Tree, name: &str) -> f32 {
    match tree.setting(name) {
        SettingValue::Choice(key) => key.parse().unwrap_or_default(),
        value => value.number(),
    }
}

/// The key of what is chosen.
#[must_use]
pub fn choice(tree: &Tree, name: &str) -> String {
    tree.setting(name).choice().to_owned()
}

/// How much faster than usual something is that a slider from 0 to 100 sets: every 25 double or halve it.
#[must_use]
pub fn speed(tree: &Tree, name: &str) -> f32 {
    ((number(tree, name) - 50.0) / 25.0).exp2()
}

/// How far the camera turns for how far the mouse wants it to, as the player likes it.
#[must_use]
pub fn turn(tree: &Tree, wanted: Vec2) -> Vec2 {
    let faster = speed(tree, "controls.mouse_sensitivity");
    let is_inverted = is_on(tree, "controls.invert_look");
    wanted * Vec2::new(faster, if is_inverted { -faster } else { faster })
}

/// A slider from 0 to 100, in whole numbers.
fn hundred(name: &str, title: &str, default: f32) -> Setting {
    Setting::slider(name, title, 0.0..=100.0, 1.0, default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn robot() -> Result<siloxide::testing::Robot, BoxError> {
        Ok(siloxide::testing::Robot::new(
            crate::config(),
            |tree, _| install(tree),
        )?)
    }

    #[test]
    fn everything_has_its_usual_value_at_first() -> Result<(), BoxError> {
        let mut robot = robot()?;
        let tree = robot.tree();
        assert_eq!(choice(tree, "gameplay.difficulty"), "normal");
        assert!(is_on(tree, "combat.pause_sighted"));
        assert!(!is_on(tree, "combat.pause_every_round"));
        assert_eq!(number(tree, "dialogue.input_lock"), 0.35);
        assert_eq!(number(tree, "graphics.render_scale"), 100.0);
        assert_eq!(speed(tree, "controls.mouse_sensitivity"), 1.0);
        tree.set_setting("controls.mouse_sensitivity", 75.0);
        assert_eq!(speed(tree, "controls.mouse_sensitivity"), 2.0);
        Ok(())
    }

    #[test]
    fn a_change_is_written_into_a_file_of_its_own() -> Result<(), BoxError> {
        let mut robot = robot()?;
        let tree = robot.tree();
        let file = file(tree).ok_or("no folder")?;
        tree.set_setting("saves.autosave", false);
        robot.wait(1.5)?;
        let text = std::fs::read_to_string(&file)?;
        assert!(text.contains("autosave = false"), "{text}");
        assert!(!text.contains("difficulty"), "{text}");
        Ok(())
    }
}
