// SPDX-License-Identifier: GPL-3.0-or-later

//! Room reverb (audit B3): every room of an area file names an acoustic
//! environment in `EnvAudio`, and nothing played it. This module turns that
//! number into the parameters of a Godot `AudioEffectReverb`. Presentation
//! only: nothing here reaches the core, the protocol or a save.
//!
//! What the data says (census over the K1CP profile, counts only): all 117
//! area files give every room an `EnvAudio` (1,308 rooms); 26 distinct values
//! occur. Values 0 to 25 are the 26 EAX environments (generic, padded cell,
//! room, bathroom, ... psychotic), in their EAX order; the outdoor areas use
//! the forest, city and plain environments, the corridors the hallway and
//! stone corridor ones, so the reading is not a guess. Five values above 25
//! (40, 60, 68, 72, 88) occur in 10 rooms; EAX 2 has no such environments, so
//! they, and 24 and 25, fall back to preset 0 (the original selects presets
//! below 24 only); [`RoomEnvTable::unknown`] counts them.
//!
//! The environment numbers, and the reverb figures of each (decay time, high
//! frequency decay ratio, reflections and late reverb gain and delay,
//! density, diffusion), are the EFX presets of OpenAL Soft's `efx-presets.h`
//! as transcribed in KotOR.js `src/audio/EAXPresets.ts` (rows 0 to 25;
//! `docs/THIRD_PARTY.md`). The step from those figures to Godot's reverb is
//! ours ([`ReverbParams::from_environment`]): Godot's reverb is a different
//! algorithm (a Freeverb), so the figures only steer it. Every mapped value
//! is **provisional**; the original's reverb has not been researched yet.

use std::collections::BTreeMap;

use cotoroid_formats::are::Are;
use cotoroid_formats::gff::Gff;

/// The first environment number that is not an EAX 2 environment.
pub const ENVIRONMENT_COUNT: usize = 26;

/// `EnvAudio` values below this select a preset; every other value (24, 25,
/// 40, 60, 68, 72, 88, a negative one) falls back to preset 0 (generic).
pub const EAX2_PRESET_COUNT: i64 = 24;

/// One EAX environment as EFX figures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Environment {
    /// Lowercase EFX preset name.
    pub name: &'static str,
    /// Modal density, 0 to 1.
    pub density: f32,
    /// Echo density, 0 to 1.
    pub diffusion: f32,
    /// Seconds for the late reverb to fall 60 dB.
    pub decay_time: f32,
    /// High frequency decay time relative to `decay_time`.
    pub decay_hf_ratio: f32,
    /// Early reflections gain (linear).
    pub reflections_gain: f32,
    /// Early reflections delay, seconds.
    pub reflections_delay: f32,
    /// Late reverb gain (linear).
    pub late_gain: f32,
    /// Late reverb delay, seconds.
    pub late_delay: f32,
}

macro_rules! env {
    ($name:expr, $density:expr, $diffusion:expr, $decay:expr, $hf:expr, $rg:expr, $rd:expr, $lg:expr, $ld:expr) => {
        Environment {
            name: $name,
            density: $density,
            diffusion: $diffusion,
            decay_time: $decay,
            decay_hf_ratio: $hf,
            reflections_gain: $rg,
            reflections_delay: $rd,
            late_gain: $lg,
            late_delay: $ld,
        }
    };
}

/// EAX environments 0 to 25 (EFX presets, see the module docs).
pub const ENVIRONMENTS: [Environment; ENVIRONMENT_COUNT] = [
    env!("generic", 1.0, 1.0, 1.49, 0.83, 0.05, 0.007, 1.2589, 0.011),
    env!(
        "paddedcell",
        0.1715,
        1.0,
        0.17,
        0.1,
        0.25,
        0.001,
        1.2691,
        0.002
    ),
    env!("room", 0.4287, 1.0, 0.4, 0.83, 0.1503, 0.002, 1.0629, 0.003),
    env!(
        "bathroom", 0.1715, 1.0, 1.49, 0.54, 0.6531, 0.007, 3.2734, 0.011
    ),
    env!(
        "livingroom",
        0.9766,
        1.0,
        0.5,
        0.1,
        0.2051,
        0.003,
        0.2805,
        0.004
    ),
    env!(
        "stoneroom",
        1.0,
        1.0,
        2.31,
        0.64,
        0.4411,
        0.012,
        1.1003,
        0.017
    ),
    env!(
        "auditorium",
        1.0,
        1.0,
        4.32,
        0.59,
        0.4032,
        0.02,
        0.717,
        0.03
    ),
    env!(
        "concerthall",
        1.0,
        1.0,
        3.92,
        0.7,
        0.2427,
        0.02,
        0.9977,
        0.029
    ),
    env!("cave", 1.0, 1.0, 2.91, 1.3, 0.5, 0.015, 0.7063, 0.022),
    env!("arena", 1.0, 1.0, 7.24, 0.33, 0.2612, 0.02, 1.0186, 0.03),
    env!("hangar", 1.0, 1.0, 10.05, 0.23, 0.5, 0.02, 1.256, 0.03),
    env!(
        "carpetedhallway",
        0.4287,
        1.0,
        0.3,
        0.1,
        0.1215,
        0.002,
        0.1531,
        0.03
    ),
    env!(
        "hallway", 0.3645, 1.0, 1.49, 0.59, 0.2458, 0.007, 1.6615, 0.011
    ),
    env!(
        "stonecorridor",
        1.0,
        1.0,
        2.7,
        0.79,
        0.2472,
        0.013,
        1.5758,
        0.02
    ),
    env!("alley", 1.0, 0.3, 1.49, 0.86, 0.25, 0.007, 0.9954, 0.011),
    env!("forest", 1.0, 0.3, 1.49, 0.54, 0.0525, 0.162, 0.7682, 0.088),
    env!("city", 1.0, 0.5, 1.49, 0.67, 0.073, 0.007, 0.1427, 0.011),
    env!("mountains", 1.0, 0.27, 1.49, 0.21, 0.0407, 0.3, 0.1919, 0.1),
    env!("quarry", 1.0, 1.0, 1.49, 0.83, 0.0, 0.061, 1.7783, 0.025),
    env!("plain", 1.0, 0.21, 1.49, 0.5, 0.0585, 0.179, 0.1089, 0.1),
    env!(
        "parkinglot",
        1.0,
        1.0,
        1.65,
        1.5,
        0.2082,
        0.008,
        0.2652,
        0.012
    ),
    env!(
        "sewerpipe",
        0.3071,
        0.8,
        2.81,
        0.14,
        1.6387,
        0.014,
        3.2471,
        0.021
    ),
    env!(
        "underwater",
        0.3645,
        1.0,
        1.49,
        0.1,
        0.5963,
        0.007,
        7.0795,
        0.011
    ),
    env!(
        "drugged", 0.4287, 0.5, 8.39, 1.39, 0.876, 0.002, 3.1081, 0.03
    ),
    env!(
        "dizzy", 0.3645, 0.6, 17.23, 0.56, 0.1392, 0.02, 0.4937, 0.03
    ),
    env!(
        "psychotic",
        0.0625,
        0.5,
        7.56,
        0.91,
        0.4864,
        0.02,
        2.4378,
        0.03
    ),
];

/// The environment `id` names, `None` for a value outside 0 to 25.
#[must_use]
pub fn environment(id: i64) -> Option<&'static Environment> {
    usize::try_from(id).ok().and_then(|i| ENVIRONMENTS.get(i))
}

/// The environment a room with `EnvAudio` `id` plays: the preset for 0 to 23,
/// preset 0 (generic) for anything else.
#[must_use]
pub fn resolve(id: i64) -> &'static Environment {
    if (0..EAX2_PRESET_COUNT).contains(&id) {
        environment(id).unwrap_or(&ENVIRONMENTS[0])
    } else {
        &ENVIRONMENTS[0]
    }
}

/// The parameters of a Godot `AudioEffectReverb` (all provisional).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbParams {
    /// `room_size`, 0 to 1.
    pub room_size: f32,
    /// `damping`, 0 to 1.
    pub damping: f32,
    /// `predelay_msec`.
    pub predelay_msec: f32,
    /// `spread`, 0 to 1.
    pub spread: f32,
    /// `wet`, 0 to 1 (the dry part stays at 1).
    pub wet: f32,
}

impl ReverbParams {
    /// Godot's reverb for an environment. Provisional (the original's reverb
    /// has not been researched yet): the long ones (a hangar's 10 s) map to a large room, a low high
    /// frequency ratio to more damping, the early delay to the predelay
    /// (capped at Godot's range), and the wet level from the early and late
    /// gains, clamped so that no room drowns a sound.
    #[must_use]
    pub fn from_environment(e: &Environment) -> Self {
        let decay = e.decay_time.clamp(0.1, 20.0);
        let room_size = (0.15 + 0.8 * decay / (decay + 2.5)).clamp(0.1, 0.95);
        let damping = (0.5 + (1.0 - e.decay_hf_ratio.clamp(0.1, 2.0)) * 0.5).clamp(0.1, 0.95);
        let predelay_msec = (e.reflections_delay * 1000.0).clamp(1.0, 150.0);
        let wet = (0.08 + 0.10 * e.late_gain.min(2.0) + 0.10 * e.reflections_gain.min(1.0))
            .clamp(0.05, 0.35);
        Self {
            room_size,
            damping,
            predelay_msec,
            spread: e.diffusion.clamp(0.0, 1.0),
            wet,
        }
    }
}

/// The environment of each room of an area, by room name (lowercase, the
/// layout's room model name).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RoomEnvTable {
    by_room: BTreeMap<String, i64>,
    /// `AmbientScale` of the rooms that name one.
    scale_by_room: BTreeMap<String, f32>,
    //// Rooms whose `EnvAudio` is not a preset (0 to 23) and so fall back to preset 0, by value.
    unknown: BTreeMap<i64, usize>,
}

impl RoomEnvTable {
    /// Reads the `Rooms` list of an ARE. An unreadable file gives an empty
    /// table (no reverb change anywhere).
    #[must_use]
    pub fn from_are(are: &[u8]) -> Self {
        let Some(are) = Gff::parse(are)
            .ok()
            .and_then(|gff| Are::from_gff(&gff).ok())
        else {
            return Self::default();
        };
        let mut table = Self::default();
        for room in &are.rooms {
            if let Some(scale) = room.ambient_scale {
                table
                    .scale_by_room
                    .insert(room.name.to_ascii_lowercase(), scale);
            }
            let Some(id) = room.env_audio else { continue };
            if !(0..EAX2_PRESET_COUNT).contains(&id) {
                *table.unknown.entry(id).or_insert(0) += 1;
            }
            table.by_room.insert(room.name.to_ascii_lowercase(), id);
        }
        table
    }

    /// The `EnvAudio` value of the room named `room`, if it has one.
    #[must_use]
    pub fn env_of(&self, room: &str) -> Option<i64> {
        self.by_room.get(&room.to_ascii_lowercase()).copied()
    }

    /// The `AmbientScale` of the room named `room`: 1.0 when the room names none
    /// (the default). Scales only non-positional ambient sound.
    #[must_use]
    pub fn ambient_scale_of(&self, room: &str) -> f32 {
        self.scale_by_room
            .get(&room.to_ascii_lowercase())
            .copied()
            .unwrap_or(1.0)
    }

    /// Number of rooms that name an environment.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_room.len()
    }

    /// No room names an environment.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_room.is_empty()
    }

    /// Rooms whose value is outside 0 to 23 (they use preset 0), by value (the frontend logs each
    /// value once).
    #[must_use]
    pub fn unknown(&self) -> &BTreeMap<i64, usize> {
        &self.unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{FileType, LocString, Struct, Value};

    fn room(name: &str, env: Option<i32>) -> Struct {
        let mut s = Struct::default();
        s.push("RoomName", Value::ExoString(name.to_owned()));
        if let Some(env) = env {
            s.push("EnvAudio", Value::Int(env));
        }
        s
    }

    fn are_bytes(rooms: Vec<Struct>) -> Vec<u8> {
        let mut gff = Gff::new(FileType(*b"ARE "));
        gff.root.push("Tag", Value::ExoString("T".to_owned()));
        gff.root.push(
            "Name",
            Value::LocString(LocString {
                strref: None,
                substrings: Vec::new(),
            }),
        );
        gff.root.push("Rooms", Value::List(rooms));
        gff.to_bytes().expect("are bytes")
    }

    #[test]
    fn the_table_has_the_26_eax_environments_in_order() {
        assert_eq!(ENVIRONMENTS.len(), 26);
        assert_eq!(environment(0).map(|e| e.name), Some("generic"));
        assert_eq!(environment(12).map(|e| e.name), Some("hallway"));
        assert_eq!(environment(15).map(|e| e.name), Some("forest"));
        assert_eq!(environment(25).map(|e| e.name), Some("psychotic"));
        assert!(environment(26).is_none());
        assert!(environment(88).is_none());
        assert!(environment(-1).is_none());
    }

    #[test]
    fn values_from_24_up_fall_back_to_preset_zero() {
        assert_eq!(resolve(0).name, "generic");
        assert_eq!(resolve(12).name, "hallway");
        assert_eq!(resolve(23).name, ENVIRONMENTS[23].name);
        for id in [24, 25, 40, 60, 68, 72, 88, -1, i64::MAX] {
            assert_eq!(resolve(id).name, "generic", "EnvAudio {id}");
        }
    }

    #[test]
    fn every_environment_maps_inside_godots_ranges() {
        for e in &ENVIRONMENTS {
            let p = ReverbParams::from_environment(e);
            assert!((0.1..=0.95).contains(&p.room_size), "{}: {p:?}", e.name);
            assert!((0.1..=0.95).contains(&p.damping), "{}: {p:?}", e.name);
            assert!(
                (1.0..=150.0).contains(&p.predelay_msec),
                "{}: {p:?}",
                e.name
            );
            assert!((0.0..=1.0).contains(&p.spread), "{}: {p:?}", e.name);
            assert!((0.05..=0.35).contains(&p.wet), "{}: {p:?}", e.name);
        }
    }

    #[test]
    fn longer_decay_means_a_larger_room_and_a_dull_one_more_damping() {
        let hangar = ReverbParams::from_environment(&ENVIRONMENTS[10]);
        let room = ReverbParams::from_environment(&ENVIRONMENTS[2]);
        assert!(hangar.room_size > room.room_size);
        let padded = ReverbParams::from_environment(&ENVIRONMENTS[1]);
        let generic = ReverbParams::from_environment(&ENVIRONMENTS[0]);
        assert!(padded.damping > generic.damping);
    }

    #[test]
    fn a_rooms_ambient_scale_is_read_and_defaults_to_one() {
        let mut scaled = room("m01aa_01a", Some(0));
        scaled.push("AmbientScale", Value::Float(0.25));
        let bytes = are_bytes(vec![scaled, room("m01aa_02a", Some(0))]);
        let table = RoomEnvTable::from_are(&bytes);
        assert_eq!(table.ambient_scale_of("M01AA_01A"), 0.25);
        assert_eq!(table.ambient_scale_of("m01aa_02a"), 1.0);
        assert_eq!(table.ambient_scale_of("nowhere"), 1.0);
    }

    #[test]
    fn rooms_are_read_by_name_and_unknown_values_are_counted() {
        let bytes = are_bytes(vec![
            room("M01AA_01A", Some(12)),
            room("m01aa_02a", Some(0)),
            room("m01aa_03a", Some(88)),
            room("m01aa_04a", Some(88)),
            room("m01aa_05a", None),
        ]);
        let table = RoomEnvTable::from_are(&bytes);
        assert_eq!(table.len(), 4);
        assert_eq!(table.env_of("m01aa_01a"), Some(12));
        assert_eq!(table.env_of("M01AA_02A"), Some(0));
        assert_eq!(table.env_of("m01aa_05a"), None);
        assert_eq!(table.env_of("nowhere"), None);
        assert_eq!(table.unknown().get(&88), Some(&2));
        assert_eq!(table.unknown().len(), 1);
    }

    #[test]
    fn a_malformed_are_gives_an_empty_table() {
        assert!(RoomEnvTable::from_are(b"not a gff").is_empty());
        assert!(RoomEnvTable::from_are(&[]).is_empty());
    }
}
