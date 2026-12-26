// SPDX-License-Identifier: GPL-3.0-or-later
//! How much of the light and the surfaces the player wants to see, by the settings of the same names.

use siloxide::prelude::*;
use siloxide::settings::{SettingsList, SettingsTree};
use siloxide::world::LampLimits;

/// How long a lamp takes to come or to go, in seconds.
const FADE: f32 = 0.25;
/// The original's own brightness, of 100. It leaves the picture as it is.
const BRIGHTNESS: f32 = 57.0;

/// How much is done for the look of an area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Level {
    /// Light maps and one ambient colour.
    Off,
    /// A few lamps.
    Low,
    /// More of them, and a soft shadow at everyone's feet.
    Fast,
    /// People and two lamps throw real shadows.
    #[default]
    Full,
    Ultra,
}

/// What the player chose. As a resource, it takes the place of the settings, such as for a test that wants more or less of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tiers {
    /// The original's own flat look, to compare with.
    pub is_classic: bool,
    pub level: Level,
    /// The most that surfaces do, from 0 to 4: see [`surfaces`](Self::surfaces).
    pub most_surfaces: u8,
    /// Whoever is in a room takes the light of its light maps.
    pub has_room_light: bool,
    /// Hair, cloth and the like swing.
    pub swings: bool,
    /// What emitters make is seen.
    pub has_sprites: bool,
    /// From 0 to 100.
    pub brightness: f32,
}

impl Default for Tiers {
    fn default() -> Self {
        Self {
            is_classic: false,
            level: Level::default(),
            most_surfaces: 4,
            has_room_light: true,
            swings: true,
            has_sprites: true,
            brightness: BRIGHTNESS,
        }
    }
}

impl Tiers {
    /// What the player's settings say, or the usual in a program without them.
    #[must_use]
    pub fn read(tree: &Tree) -> Self {
        if let Some(own) = tree.resource::<Self>() {
            return *own;
        }
        if tree.resource::<SettingsList>().is_none() {
            return Self::default();
        }
        let choice = |name: &str| tree.setting(name).choice().to_owned();
        Self {
            is_classic: choice("graphics.lighting_mode") == "classic",
            level: match choice("graphics.effects").as_str() {
                "off" => Level::Off,
                "low" => Level::Low,
                "fast" => Level::Fast,
                "ultra" => Level::Ultra,
                _ => Level::Full,
            },
            most_surfaces: choice("graphics.surfaces").parse().unwrap_or(4),
            has_room_light: tree.setting("graphics.probes").is_on(),
            swings: tree.setting("graphics.dangly").is_on(),
            has_sprites: tree.setting("graphics.emitter_sprites").is_on(),
            brightness: tree.setting("graphics.brightness").number(),
        }
    }

    /// Whether at least so much is done.
    #[must_use]
    pub fn at_least(&self, level: Level) -> bool {
        !self.is_classic && self.level >= level
    }

    /// Whether whoever is in a room takes the light of its light maps.
    #[must_use]
    pub fn lights_people(&self) -> bool {
        self.has_room_light && self.at_least(Level::Low)
    }

    /// How many lamps shine at once. The look of the game is made for the few that matter.
    #[must_use]
    pub fn lamps(&self) -> LampLimits {
        let level = if self.is_classic {
            Level::Off
        } else {
            self.level
        };
        let (lit, shadowed) = match level {
            Level::Off => (0, 0),
            Level::Low => (4, 0),
            Level::Fast => (10, 0),
            Level::Full => (20, 2),
            Level::Ultra => (32, 4),
        };
        LampLimits {
            lit,
            shadowed,
            // Most rooms have more lamps for people than for themselves.
            for_characters: lit * 3 / 5,
            effects: lit * 2 / 5,
            seconds: FADE,
        }
    }

    /// What surfaces do: 0 for nothing, 1 for what moves and shines a little, 2 for mirrored pictures and bumps, 3 for water that
    /// bends what is below, and 4 for reflections of the picture itself.
    #[must_use]
    pub fn surfaces(&self) -> u8 {
        let wanted = match self.level {
            _ if self.is_classic => 1,
            Level::Off | Level::Low => 1,
            Level::Fast => 2,
            Level::Full => 3,
            Level::Ultra => 4,
        };
        wanted.min(self.most_surfaces)
    }

    /// The power to raise the finished picture to, or `None` to leave it. Below 1 is brighter. The original did the same with the
    /// screen's own curve.
    #[must_use]
    pub fn curve(&self) -> Option<f32> {
        let gamma = |brightness: f32| 2.0 - brightness.clamp(0.0, 100.0) * 0.01 * 1.77;
        (self.brightness != BRIGHTNESS).then(|| gamma(self.brightness) / gamma(BRIGHTNESS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_without_settings_shows_the_usual() {
        let tiers = Tiers::default();
        assert_eq!((tiers.lamps().lit, tiers.lamps().shadowed), (20, 2));
        assert_eq!((tiers.surfaces(), tiers.curve()), (3, None));
        assert!(tiers.lights_people());
    }

    #[test]
    fn the_classic_look_has_no_lamps() {
        let tiers = Tiers {
            is_classic: true,
            level: Level::Ultra,
            ..Tiers::default()
        };
        assert_eq!((tiers.lamps().lit, tiers.surfaces()), (0, 1));
        assert!(!tiers.lights_people());
    }

    #[test]
    fn a_higher_brightness_lifts_the_picture() {
        let curve = |brightness| {
            Tiers {
                brightness,
                ..Tiers::default()
            }
            .curve()
        };
        assert!(curve(100.0).is_some_and(|power| (power - 0.232).abs() < 0.001));
        assert!(curve(0.0).is_some_and(|power| (power - 2.018).abs() < 0.001));
    }
}
