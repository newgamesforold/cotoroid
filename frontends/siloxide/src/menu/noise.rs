// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds of the menus: the title's music, and what is heard when a button is chosen or pressed. They come from the
//! content; without it the menus are silent.

use cotoroid_assets::audio::AudioCache;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_frontend::menu::gui_sound_ref;
use cotoroid_frontend::session::AudioResources;
use cotoroid_resources::ResourceType;
use siloxide::InterfaceSounds;
use siloxide::audio::{Looping, Voice};
use siloxide::prelude::*;

use crate::sound::interface;

/// The buses of the title. Those of a game come and go with it.
pub const MUSIC: &str = "title music";
pub const EFFECTS: &str = "title effects";

/// The sounds of the menus. The theme calls them by their labels in `guisounds.2da`.
pub const HOVER: &str = "Entered_Default";
pub const PRESS: &str = "Clicked_Default";
const SOUNDS: [&str; 4] = [HOVER, PRESS, "Checkbox_Check", "Error_Default"];

/// In how many seconds the music comes.
const FADE_IN: f64 = 0.9;

/// Read a sound of the content by its name.
pub fn read(
    resources: &mut AudioResources,
    cache: &AudioCache,
    name: &str,
) -> Result<Sound, BoxError> {
    let (provider, bytes) = resources
        .resolve(name)?
        .ok_or_else(|| format!("there is no sound {name}"))?;
    let asset = cache.prepare(name, &provider, &bytes)?;
    Ok(Sound::from_bytes(std::fs::read(asset.path)?)?)
}

/// Give the menus the sounds of this content.
pub fn install(tree: &mut Tree, resources: &mut AudioResources, cache: &AudioCache) {
    let Some(audio) = tree.resource::<Audio>() else {
        return;
    };
    let options = PlayOptions {
        bus: Some(audio.add_bus(EFFECTS)),
        ..PlayOptions::default()
    };
    let table = resources
        .read("guisounds", ResourceType::TwoDa)
        .ok()
        .flatten()
        .and_then(|bytes| TwoDa::parse(&bytes).ok());
    let mut own = InterfaceSounds {
        options,
        gap: interface::GAP,
        ..InterfaceSounds::default()
    };
    for label in SOUNDS {
        let file = table
            .as_ref()
            .map(|table| gui_sound_ref(table, label))
            .filter(|file| !file.is_empty());
        let sound = file.and_then(|file| {
            read(resources, cache, &file)
                .inspect_err(|error| log::warn!("the sound of the menus {file}: {error}"))
                .ok()
        });
        // The engine complains each time about a name that it does not know.
        let sound = sound.unwrap_or_else(|| Sound::from_frames(48_000, Vec::new()));
        own.sounds.insert(label.to_owned(), sound);
    }
    tree.insert_resource(own);
}

/// Begin the music of the title.
pub fn music(
    tree: &Tree,
    resources: &mut AudioResources,
    cache: &AudioCache,
    name: &str,
) -> Option<Voice> {
    let audio = tree.resource::<Audio>()?;
    let sound = read(resources, cache, name)
        .inspect_err(|error| log::warn!("the title has no music: {error}"))
        .ok()?;
    let options = PlayOptions {
        bus: Some(audio.add_bus(MUSIC)),
        looping: Looping::All,
        fade_in: FADE_IN,
        ..PlayOptions::default()
    };
    Some(audio.play_with(&sound, options))
}
