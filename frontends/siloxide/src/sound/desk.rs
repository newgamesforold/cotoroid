// SPDX-License-Identifier: GPL-3.0-or-later
//! Where every sound of the game is started: the files, the buses, and how loud the player wants each of them.

use std::collections::BTreeMap;

use siloxide::audio::{
    Bus, EffectId, HardLimiter, HardLimiterSettings, HeardFrom, Looping, Spatial, Voice, VoiceGroup,
};
use siloxide::prelude::*;

use crate::play::Play;

/// How loud the player wants each kind of sound, as factors from 0 to 1. A resource of the tree, which may change at any time.
/// Scripts have volumes of their own for the music and the background of an area, which come on top of these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volumes {
    pub master: f32,
    pub music: f32,
    /// What is said in conversations, and by those who fight.
    pub voices: f32,
    /// Everything else that happens in the world, and the interface.
    pub effects: f32,
    /// The background of an area.
    pub ambient: f32,
}

impl Default for Volumes {
    /// The music is quieter, so that one can hear what is said.
    fn default() -> Self {
        Self {
            master: 1.0,
            music: 0.5,
            voices: 1.0,
            effects: 1.0,
            ambient: 1.0,
        }
    }
}

/// A resource of the tree: whether the whole game is silent for a while, such as for a film. Sounds go on afterwards where they were,
/// and what would have begun meanwhile begins then. The film itself must not play on one of the game's buses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hush(pub bool);

/// What kind of sound something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Music,
    Ambient,
    Voices,
    /// What happens in the world. It waits while the world does.
    Effects,
    /// What does not wait: clicks, and news for the player.
    Interface,
}

/// How a sound is played.
#[derive(Debug, Clone)]
pub struct Way {
    /// Where it is, and how the distance makes it quieter. `None` if it is heard everywhere.
    pub place: Option<Spatial>,
    pub volume: f32,
    pub pitch: f32,
    pub repeats: bool,
    pub group: Option<VoiceGroup>,
}

pub const HERE: Way = Way {
    place: None,
    volume: 1.0,
    pitch: 1.0,
    repeats: false,
    group: None,
};

/// A place for a sound that is as loud as it is for the camera, as all are but cries. It has its own volume as near as this, and is
/// heard from as far as that, in metres, or from anywhere if that is zero.
pub fn at(position: Vec3, near: f32, far: f32) -> Spatial {
    Spatial {
        position,
        unit_size: near.clamp(0.1, 1e6),
        max_distance: far.max(0.0),
        heard_from: HeardFrom::Listener,
        ..Spatial::default()
    }
}

impl Way {
    /// The same as [`at`].
    pub fn at(place: Vec3, near: f32, far: f32) -> Self {
        Self {
            place: Some(at(place, near, far)),
            ..HERE
        }
    }

    pub fn repeating(self) -> Self {
        Self {
            repeats: true,
            ..self
        }
    }
}

/// What the options for a sound of some kind on `bus` are.
fn options(bus: &Bus, way: &Way) -> PlayOptions {
    PlayOptions {
        bus: Some(bus.clone()),
        volume: way.volume,
        pitch: way.pitch,
        looping: if way.repeats {
            Looping::All
        } else {
            Looping::Off
        },
        spatial: way.place,
        group: way.group.clone(),
        ..PlayOptions::default()
    }
}

/// Starts sounds, and knows the files of the present module.
#[derive(Debug)]
pub struct Desk {
    audio: Audio,
    /// Everything but the interface goes through this.
    game: Bus,
    /// What the player sets: music, background, voices and effects.
    levels: [Bus; 4],
    /// What scripts set for the music and the background of an area.
    pub music: Bus,
    pub ambient: Bus,
    pub voices: Bus,
    /// The sounds of the world.
    pub effects: Bus,
    interface: Bus,
    /// Many loud sounds at once are more than a device can play. This turns them down together, where they would crackle.
    limiter: EffectId,
    /// What was read, or that it could not be.
    files: BTreeMap<String, Option<Sound>>,
}

impl Desk {
    pub fn new(audio: Audio) -> Self {
        let under = |name: &str, parent: &Bus| {
            let bus = audio.add_bus(name);
            bus.set_parent(parent);
            bus
        };
        let game = audio.add_bus("game");
        // The interface has the volume of the effects, but is heard while the game is not.
        let levels = [
            under("music level", &game),
            under("ambient level", &game),
            under("voices", &game),
            audio.add_bus("effects level"),
        ];
        Self {
            music: under("music", &levels[0]),
            ambient: under("ambient", &levels[1]),
            voices: levels[2].clone(),
            effects: under("effects", &levels[3]),
            interface: under("interface", &levels[3]),
            levels,
            game,
            limiter: (audio.master()).add_effect(HardLimiter::new(HardLimiterSettings::default())),
            audio,
            files: BTreeMap::new(),
        }
    }

    /// Take the buses away.
    pub fn close(&self) {
        let own = [
            &self.music,
            &self.ambient,
            &self.effects,
            &self.interface,
            &self.game,
        ];
        own.into_iter().chain(&self.levels).for_each(Bus::remove);
        self.audio.master().remove_effect(self.limiter);
    }

    pub fn set_volumes(&self, volumes: &Volumes) {
        let own = [
            volumes.music,
            volumes.ambient,
            volumes.voices,
            volumes.effects,
        ];
        self.audio.master().set_volume(volumes.master.max(0.0));
        for (bus, volume) in self.levels.iter().zip(own) {
            bus.set_volume(volume.max(0.0));
        }
    }

    /// Voices and the sounds of the world wait while the world does, and during a film everything does.
    pub fn hold(&self, world: bool, everything: bool) {
        for (bus, holds) in [
            (&self.game, everything),
            (&self.voices, world),
            (&self.effects, world || everything),
        ] {
            if holds { bus.pause() } else { bus.resume() }
        }
    }

    pub fn bus(&self, kind: Kind) -> &Bus {
        match kind {
            Kind::Music => &self.music,
            Kind::Ambient => &self.ambient,
            Kind::Voices => &self.voices,
            Kind::Effects => &self.effects,
            Kind::Interface => &self.interface,
        }
    }

    /// Another module can have other files of the same names.
    pub fn forget(&mut self) {
        self.files.clear();
    }

    /// Read a sound, or find that it cannot be read, which is said once.
    pub fn file(&mut self, play: &mut Play, name: &str) -> Option<Sound> {
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() {
            return None;
        }
        if let Some(known) = self.files.get(&name) {
            return known.clone();
        }
        let read = || -> Result<Sound, BoxError> {
            let (provider, bytes) = play.audio.resolve(&name)?.ok_or("there is no such file")?;
            let asset = play.audio_cache.prepare(&name, &provider, &bytes)?;
            Ok(Sound::from_bytes(std::fs::read(asset.path)?)?)
        };
        let sound = read()
            .inspect_err(|error| log::warn!("the sound {name}: {error}"))
            .ok();
        self.files.insert(name, sound.clone());
        sound
    }

    /// Start a sound. Nothing comes back if there is no such file.
    pub fn play(&mut self, play: &mut Play, kind: Kind, name: &str, way: Way) -> Option<Voice> {
        let sound = self.file(play, name)?;
        Some(self.play_sound(&sound, options(self.bus(kind), &way)))
    }

    pub fn play_sound(&self, sound: &Sound, options: PlayOptions) -> Voice {
        self.audio.play_with(sound, options)
    }
}

/// Numbers that nobody can foresee, for what is only heard or seen. The rules of the game have their own in the core.
#[derive(Debug, Clone)]
pub struct Chance(u64);

impl Chance {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    /// A number from 0 up to 1.
    pub fn next(&mut self) -> f32 {
        // xorshift64*, of which the upper bits are the good ones.
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let bits = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
        bits as f32 / (1 << 24) as f32
    }

    /// One of some things.
    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        let place = (self.next() * from.len() as f32) as usize;
        from.get(place.min(from.len().saturating_sub(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chance_is_spread_evenly() {
        let mut chance = Chance::new(7);
        let mut counts = [0; 4];
        for _ in 0..4000 {
            let picked = *chance.pick(&[0, 1, 2, 3]).expect("there are four");
            counts[picked] += 1;
        }
        assert!(
            counts.iter().all(|count| (900..1100).contains(count)),
            "{counts:?}"
        );
        assert_eq!(chance.pick::<u8>(&[]), None);
    }

    #[test]
    fn the_volumes_of_the_player_and_of_scripts_do_not_touch_each_other() {
        let (audio, _) = Audio::offline(48_000);
        let desk = Desk::new(audio.clone());
        desk.music.set_volume(0.3);
        desk.set_volumes(&Volumes {
            master: 0.8,
            music: 0.25,
            ..Volumes::default()
        });
        assert_eq!(desk.music.volume(), 0.3);
        assert_eq!(desk.levels[0].volume(), 0.25);
        assert_eq!(audio.master().volume(), 0.8);
        desk.hold(true, false);
        assert!(desk.voices.is_paused() && desk.effects.is_paused());
        assert!(!desk.game.is_paused() && !desk.interface.is_paused());
        desk.hold(false, true);
        assert!(desk.game.is_paused() && !desk.interface.is_paused());
    }

    #[test]
    fn many_loud_sounds_at_once_are_no_louder_than_a_device_can_play() {
        let (audio, mut offline) = Audio::offline(48_000);
        let desk = Desk::new(audio.clone());
        let tone = |at: u16| [(f32::from(at) * 0.05).sin() * 0.9; 2];
        let sound = Sound::from_frames(48_000, (0..48_000).map(tone).collect());
        for bus in [&desk.voices, &desk.music, &desk.effects] {
            audio.play_with(
                &sound,
                PlayOptions {
                    bus: Some(bus.clone()),
                    ..PlayOptions::default()
                },
            );
        }
        // The limiter itself is let in over the first moments.
        let heard = offline.render(24_000);
        let loudest = heard[4800..]
            .iter()
            .flatten()
            .fold(0.0, |a: f32, b| a.max(b.abs()));
        assert!((0.5..=1.0).contains(&loudest), "{loudest}");
        desk.close();
        assert!(audio.master().effects().is_empty());
    }
}
