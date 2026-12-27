// SPDX-License-Identifier: GPL-3.0-or-later
//! Clicks, pages that open, and news for the player: the sounds that a table of the game has for its interface, by their names there.
//! The rules are those of `frontends/godot/scripts/ui_sound.gd`.

use std::time::Duration;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_frontend::menu::gui_sound_ref;
use cotoroid_protocol::CoreEvent;
use cotoroid_resources::ResourceType;
use siloxide::InterfaceSounds;
use siloxide::audio::VoiceGroup;
use siloxide::prelude::*;

use super::desk::{Desk, Kind};
use crate::play::Play;
use crate::ui::Shown;

pub const CLICK: &str = "Clicked_Default";
pub const HOVER: &str = "Entered_Default";
pub const CHECK: &str = "Checkbox_Check";
pub const ERROR: &str = "Error_Default";
const OPENS: &str = "Fullscreen_Panel_Added";
const CLOSES: &str = "Fullscreen_Panel_Removed";
const LEVEL_UP: &str = "Level_Up_Notify";
const NEW_QUEST: &str = "Quest_New_Notify";
const UPGRADE: &str = "Upgrade";
const ALL: [&str; 9] = [
    CLICK, HOVER, CHECK, ERROR, OPENS, CLOSES, LEVEL_UP, NEW_QUEST, UPGRADE,
];
/// The least time from one to the next of the same, so that a mouse that goes over a list does not rattle.
pub const GAP: Duration = Duration::from_millis(80);
/// How many of them are heard at once.
const MANY: usize = 3;

/// Notices when pages open and close.
#[derive(Debug, Default)]
pub struct Clicks {
    game: Option<u64>,
    is_open: bool,
}

/// Whether something covers the world.
fn covers(shown: Shown) -> bool {
    !matches!(
        shown,
        Shown::Loading | Shown::World | Shown::Talk | Shown::Over
    )
}

/// What has just happened that the player should hear of.
fn news(event: &CoreEvent) -> Option<&'static str> {
    match event {
        CoreEvent::LevelGained { .. } => Some(LEVEL_UP),
        CoreEvent::UpgradeInstalled { .. } => Some(UPGRADE),
        CoreEvent::JournalUpdated {
            previous: None,
            state: 1..,
            ..
        } => Some(NEW_QUEST),
        _ => None,
    }
}

impl Clicks {
    /// Give the interface its sounds, once for each game. Styles name them by their labels in the table.
    pub fn begin(&mut self, tree: &mut Tree, desk: &mut Desk, play: &mut Play) {
        if self.game == Some(play.game) {
            return;
        }
        self.game = Some(play.game);
        let table = play.audio.read("guisounds", ResourceType::TwoDa);
        let table = table
            .ok()
            .flatten()
            .and_then(|file| TwoDa::parse(&file).ok());
        let mut sounds = InterfaceSounds {
            options: PlayOptions {
                bus: Some(desk.bus(Kind::Interface).clone()),
                group: Some(VoiceGroup::new(MANY)),
                ..PlayOptions::default()
            },
            gap: GAP,
            ..InterfaceSounds::default()
        };
        for label in ALL {
            let name = table
                .as_ref()
                .map(|table| gui_sound_ref(table, label))
                .unwrap_or_default();
            // The engine complains each time about a name that it does not know.
            let sound = desk
                .file(play, &name)
                .unwrap_or_else(|| Sound::from_frames(48_000, Vec::new()));
            sounds.sounds.insert(label.to_owned(), sound);
        }
        tree.insert_resource(sounds);
    }

    pub fn update(&mut self, tree: &Tree, desk: &Desk, now: Shown) {
        let is_open = covers(now);
        if is_open != self.is_open && now != Shown::Loading {
            sound(tree, desk, if is_open { OPENS } else { CLOSES });
        }
        self.is_open = is_open;
    }
}

pub fn tell(tree: &Tree, desk: &Desk, events: &[CoreEvent]) {
    events
        .iter()
        .filter_map(news)
        .for_each(|name| sound(tree, desk, name));
}

fn sound(tree: &Tree, desk: &Desk, name: &str) {
    if let Some(own) = tree.resource::<InterfaceSounds>()
        && let Some(sound) = own.sounds.get(name)
    {
        desk.play_sound(sound, own.options.clone());
    }
}
