// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds that the content names for shots, hits and deaths in races and turret games.

use std::collections::BTreeMap;

use siloxide::audio::Spatial;
use siloxide::prelude::*;

use crate::play::Play;

/// From how far one hears them, in metres, and how near they have their own volume.
const FAR: f32 = 40.0;
const NEAR: f32 = 10.0;

/// The sounds that were read, or could not be.
#[derive(Debug, Default)]
pub struct Noises(BTreeMap<String, Option<Sound>>);

impl Noises {
    /// Play a sound of the game at a place. No name is no sound.
    pub fn play(&mut self, tree: &Tree, play: &mut Play, name: &str, at: Vec3) {
        let name = name.trim().to_ascii_lowercase();
        let Some(audio) = tree.resource::<Audio>().filter(|_| !name.is_empty()) else {
            return;
        };
        let sound = self
            .0
            .entry(name)
            .or_insert_with_key(|name| read(play, name));
        let Some(sound) = sound else { return };
        let options = PlayOptions {
            // It stands still with the world.
            bus: audio.bus("effects"),
            spatial: Some(Spatial {
                position: at,
                unit_size: NEAR,
                max_distance: FAR,
                ..Spatial::default()
            }),
            ..PlayOptions::default()
        };
        audio.play_with(sound, options);
    }
}

fn read(play: &mut Play, name: &str) -> Option<Sound> {
    let mut read = || -> Result<Sound, BoxError> {
        let found = play.audio.resolve(name)?;
        let (provider, bytes) = found.ok_or("there is no such file")?;
        let asset = play.audio_cache.prepare(name, &provider, &bytes)?;
        Ok(Sound::from_bytes(std::fs::read(asset.path)?)?)
    };
    read()
        .inspect_err(|error| log::warn!("the sound {name}: {error}"))
        .ok()
}
