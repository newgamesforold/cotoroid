// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud everything is.

use siloxide::prelude::*;
use siloxide::settings::{Setting, SettingsList};

use super::number;
use crate::menu::noise;
use crate::sound::Volumes;

/// The settings, and what each is until the player changes it.
const VOLUMES: [(&str, &str, f32, &str); 5] = [
    ("audio.master", "Master volume", 100.0, ""),
    (
        "audio.music",
        "Music",
        50.0,
        "The background and battle music.",
    ),
    (
        "audio.voice",
        "Voice / dialogue",
        100.0,
        "Spoken lines in conversations.",
    ),
    (
        "audio.sfx",
        "Sound effects",
        100.0,
        "Combat, doors, footsteps and other scripted sounds.",
    ),
    (
        "audio.ambient",
        "Ambient",
        100.0,
        "The background sound of the area.",
    ),
];

/// What each volume is the volume of, by the name of its setting.
pub(super) fn help() -> impl Iterator<Item = (&'static str, &'static str)> {
    VOLUMES.iter().map(|(name, _, _, help)| (*name, *help))
}

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    let volumes = VOLUMES.iter().map(|(name, title, default, _)| -> Setting {
        Setting::slider(name, title, 0.0..=100.0, 5.0, *default)
            .shown(|percent| format!("{percent:.0} %"))
            .on_change(|tree, _| connect(tree))
    });
    volumes.fold(list.section("audio", "Audio"), SettingsList::add)
}

/// Tell the sounds how loud each kind is, those of the title as well as those of a game.
pub fn connect(tree: &mut Tree) {
    let share = |name| number(tree, name) / 100.0;
    let volumes = Volumes {
        master: share("audio.master"),
        music: share("audio.music"),
        voices: share("audio.voice"),
        effects: share("audio.sfx"),
        ambient: share("audio.ambient"),
    };
    if let Some(audio) = tree.resource::<Audio>() {
        audio.master().set_volume(volumes.master);
        audio.add_bus(noise::MUSIC).set_volume(volumes.music);
        audio.add_bus(noise::EFFECTS).set_volume(volumes.effects);
    }
    tree.insert_resource(volumes);
}

#[cfg(test)]
mod tests {
    use siloxide::settings::SettingsTree;
    use siloxide::testing::Robot;

    use super::*;

    #[test]
    fn a_volume_that_is_set_is_heard_at_once() -> Result<(), BoxError> {
        let mut robot = Robot::new(crate::config(), |tree, _| {
            crate::settings::install(tree)?;
            connect(tree);
            Ok(())
        })?;
        let tree = robot.tree();
        let music = |tree: &Tree| tree.resource::<Volumes>().map(|volumes| volumes.music);
        assert_eq!(music(tree), Some(0.5));
        tree.set_setting("audio.music", 80.0);
        tree.set_setting("audio.master", 40.0);
        assert_eq!(music(tree), Some(0.8));
        let audio = tree.resource::<Audio>().ok_or("no sound")?;
        assert_eq!(audio.master().volume(), 0.4);
        Ok(())
    }
}
