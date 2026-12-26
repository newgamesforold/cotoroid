// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud everything is.

use siloxide::prelude::*;
use siloxide::settings::{Setting, SettingValue, SettingsList, SettingsTree};

/// The settings with the bus that each sets the volume of.
const VOLUMES: [(&str, &str, f32, &str, &str); 5] = [
    ("audio.master", "Master volume", 100.0, "", MASTER),
    (
        "audio.music",
        "Music",
        50.0,
        "The background and battle music.",
        "music of the player",
    ),
    (
        "audio.voice",
        "Voice / dialogue",
        100.0,
        "Spoken lines in conversations.",
        "voices",
    ),
    (
        "audio.sfx",
        "Sound effects",
        100.0,
        "Combat, doors, footsteps and other scripted sounds.",
        "effects",
    ),
    (
        "audio.ambient",
        "Ambient",
        100.0,
        "The background sound of the area.",
        "ambient of the player",
    ),
];
const MASTER: &str = "";

/// The buses whose volume the game's scripts set, and those behind them that have the player's. So neither undoes the
/// other.
const BEHIND: [(&str, &str); 2] = [
    ("music", "music of the player"),
    ("ambient", "ambient of the player"),
];

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    let volumes = VOLUMES
        .iter()
        .map(|(name, title, default, help, bus)| -> Setting {
            let slider = Setting::slider(name, title, 0.0..=100.0, 5.0, *default)
                .shown(|percent| format!("{percent:.0} %"))
                .on_change(|tree, value| set(tree, bus, value));
            if help.is_empty() {
                slider
            } else {
                slider.help(help)
            }
        });
    volumes.fold(list.section("audio", "Audio"), SettingsList::add)
}

fn set(tree: &mut Tree, name: &str, volume: &SettingValue) {
    let Some(audio) = tree.resource::<Audio>() else {
        return;
    };
    let bus = if name == MASTER {
        audio.master()
    } else {
        audio.add_bus(name)
    };
    bus.set_volume(volume.number() / 100.0);
    for (front, behind) in BEHIND {
        if name == behind {
            audio.add_bus(front).set_parent(&bus);
        }
    }
}

/// Connect the buses that have come since, such as those of a new game, and give them their volumes.
pub fn connect(tree: &mut Tree) {
    for (name, .., bus) in VOLUMES {
        let volume = tree.setting(name);
        set(tree, bus, &volume);
    }
}

#[cfg(test)]
mod tests {
    use siloxide::testing::Robot;

    use super::*;

    #[test]
    fn what_scripts_set_does_not_undo_what_the_player_set() -> Result<(), BoxError> {
        let mut robot = Robot::new(crate::config(), |tree, _| crate::settings::install(tree))?;
        let tree = robot.tree();
        let audio = tree.resource::<Audio>().ok_or("no sound")?.clone();
        let (theirs, ours) = (audio.add_bus("music"), audio.add_bus("music of the player"));
        assert_eq!(ours.volume(), 0.5);
        theirs.set_volume(0.25);
        tree.set_setting("audio.music", 80.0);
        assert_eq!((theirs.volume(), ours.volume()), (0.25, 0.8));
        assert_eq!(theirs.parent().map(|bus| bus.volume()), Some(0.8));
        Ok(())
    }
}
