// SPDX-License-Identifier: GPL-3.0-or-later

//! The calls of `CotoroidWorld` behind the sound gaps: the reverb of the room an entity stands in, and the music
//! a conversation brings. A second `#[godot_api]` block; glue only.
//! `scripts/room_reverb.gd` and `scripts/audio_frontend.gd` decide when
//! either is heard. Presentation only.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::dialogue_music;
use crate::room_reverb::{self, ReverbParams, RoomEnvTable};
use cotoroid_resources::ResourceType;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The reverb of the room entity `i` stands in. `ok` is true when a room
    /// with a known EAX environment was found; then `env` (the `EnvAudio`
    /// number), `name` (the environment), `room_size`, `damping`,
    /// `predelay_msec`, `spread` and `wet` are set. Otherwise `ok` is false
    /// and `reason` says why: `no_world`, `no_entity`, `off_mesh` (not over a
    /// walkable face), `no_room` (the room has no `EnvAudio`) or
    /// `unknown_env` (no longer given: a value outside 0 to 23 plays preset 0, `fallback` true).
    /// Reads the area file once per module.
    #[func]
    fn entity_room_reverb(&mut self, i: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("ok", false);
        let (Some(index), Some((module, area))) = (
            usize::try_from(i).ok(),
            self.view().map(|v| (v.module.clone(), v.area.clone())),
        ) else {
            out.set("reason", "no_world");
            return out;
        };
        if self
            .room_env_cache
            .as_ref()
            .is_none_or(|(m, _)| *m != module)
        {
            let table = self
                .audio_resources
                .as_ref()
                .and_then(|r| r.read(&area, ResourceType::Are).ok().flatten())
                .map(|bytes| RoomEnvTable::from_are(&bytes))
                .unwrap_or_default();
            self.room_env_cache = Some((module, table));
        }
        let Some(stepper) = self.stepper.as_ref() else {
            out.set("reason", "no_world");
            return out;
        };
        if stepper.entity_view(index).is_none() {
            out.set("reason", "no_entity");
            return out;
        }
        let room = stepper
            .footstep_room(index)
            .and_then(|r| usize::try_from(r).ok());
        let Some(room) = room else {
            out.set("reason", "off_mesh");
            return out;
        };
        let name = self
            .view()
            .and_then(|v| v.rooms.get(room))
            .map(|r| r.model.clone());
        // The room's `AmbientScale` (1.0 by default), whatever its environment.
        let scale = name.as_deref().map_or(1.0, |n| {
            self.room_env_cache
                .as_ref()
                .map_or(1.0, |(_, table)| table.ambient_scale_of(n))
        });
        out.set("ambient_scale", f64::from(scale));
        let env = name.and_then(|n| {
            self.room_env_cache
                .as_ref()
                .and_then(|(_, table)| table.env_of(&n))
        });
        let Some(env) = env else {
            out.set("reason", "no_room");
            return out;
        };
        out.set("env", env);
        // A value of 24 or more plays preset 0.
        let preset = room_reverb::resolve(env);
        out.set(
            "fallback",
            !(0..room_reverb::EAX2_PRESET_COUNT).contains(&env),
        );
        let p = ReverbParams::from_environment(preset);
        out.set("ok", true);
        out.set("name", preset.name);
        out.set("room_size", f64::from(p.room_size));
        out.set("damping", f64::from(p.damping));
        out.set("predelay_msec", f64::from(p.predelay_msec));
        out.set("spread", f64::from(p.spread));
        out.set("wet", f64::from(p.wet));
        out
    }

    /// The `EnvAudio` values of the current area that are not EAX
    /// environments, each to the number of rooms that carry it (`{}` when
    /// there are none or no area file was read yet).
    #[func]
    fn reverb_unknown_environments(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        if let Some((_, table)) = self.room_env_cache.as_ref() {
            for (value, rooms) in table.unknown() {
                out.set(*value, *rooms as i64);
            }
        }
        out
    }

    /// The music resref a conversation brings (its DLG's `AmbientTrack`,
    /// lowercase), "" when it brings none or the file is unreadable. Cached
    /// per resref.
    #[func]
    fn dialogue_ambient_track(&mut self, dialogue: GString) -> GString {
        let key = dialogue.to_string().to_ascii_lowercase();
        if key.is_empty() {
            return GString::new();
        }
        if !self.dialogue_music_cache.contains_key(&key) {
            let track = self
                .audio_resources
                .as_ref()
                .and_then(|r| r.read(&key, ResourceType::Dlg).ok().flatten())
                .and_then(|bytes| dialogue_music::ambient_track(&bytes))
                .unwrap_or_default();
            self.dialogue_music_cache.insert(key.clone(), track);
        }
        GString::from(self.dialogue_music_cache[&key].as_str())
    }
}
