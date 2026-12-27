// SPDX-License-Identifier: GPL-3.0-or-later
//! The echo of the room that the party's leader is in. The rules are those of `frontends/godot/scripts/room_reverb.gd`.

use cotoroid_frontend::room_reverb::{ReverbParams, RoomEnvTable, resolve};
use cotoroid_resources::ResourceType;
use siloxide::audio::{Reverb, ReverbControl, ReverbSettings};

use super::desk::Desk;
use crate::play::Play;

/// How long it takes to go over from one room to the next, in seconds.
const GLIDE: f32 = 1.0;
/// How often the room is looked up, in seconds.
const EVERY: f32 = 0.2;
/// The echo of voices, compared to that of other sounds: one has to understand them.
const VOICES: f32 = 0.5;

const SILENT: ReverbParams = ReverbParams {
    room_size: 0.5,
    damping: 0.5,
    predelay_msec: 20.0,
    spread: 1.0,
    wet: 0.0,
};

#[derive(Debug)]
pub struct Echo {
    /// That of the effects, and that of the voices.
    controls: [ReverbControl; 2],
    rooms: RoomEnvTable,
    /// Which kind of room it is now.
    kind: Option<i64>,
    /// How loud what comes from no place is in this room.
    scale: f32,
    wanted_scale: f32,
    since: f32,
}

fn settings(params: &ReverbParams, share: f32) -> ReverbSettings {
    ReverbSettings {
        room_size: params.room_size,
        damping: params.damping,
        predelay_msec: params.predelay_msec,
        spread: params.spread,
        dry: 1.0,
        wet: (params.wet * share).clamp(0.0, 1.0),
        ..ReverbSettings::default()
    }
}

impl Echo {
    pub fn new(desk: &Desk) -> Self {
        let controls = [(&desk.effects, 1.0), (&desk.voices, VOICES)].map(|(bus, share)| {
            let reverb = Reverb::new(settings(&SILENT, share));
            let control = reverb.control();
            bus.add_effect(reverb);
            control
        });
        Self {
            controls,
            rooms: RoomEnvTable::default(),
            kind: None,
            scale: 1.0,
            wanted_scale: 1.0,
            since: EVERY,
        }
    }

    /// Begin with another module.
    pub fn begin(&mut self, play: &Play) {
        self.end();
        let area = play.module().map(|module| module.area.as_str());
        let file = area.and_then(|area| play.audio.read(area, ResourceType::Are).ok().flatten());
        self.rooms = file.map_or_else(RoomEnvTable::default, |file| RoomEnvTable::from_are(&file));
    }

    /// Let the last echo die away.
    pub fn end(&mut self) {
        self.kind = None;
        self.wanted_scale = 1.0;
        self.since = EVERY;
        for control in &self.controls {
            let now = control.settings();
            control.glide(ReverbSettings { wet: 0.0, ..now }, GLIDE);
        }
    }

    /// How loud sounds are now that come from no place.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn update(&mut self, play: &Play, delta: f32) {
        // A long frame must not be heard.
        let step = delta.min(0.1) / GLIDE;
        self.scale += (self.wanted_scale - self.scale).clamp(-step, step);
        self.since += delta;
        if self.since < EVERY {
            return;
        }
        self.since = 0.0;
        // Where there is no ground or no such room, it goes on as in the last one.
        let room = play
            .focus()
            .and_then(|index| play.stepper.footstep_room(index));
        let room = room.and_then(|room| play.module()?.rooms.get(room as usize));
        let Some(name) = room.map(|room| room.model.as_str()) else {
            return;
        };
        self.wanted_scale = self.rooms.ambient_scale_of(name);
        let kind = self.rooms.env_of(name);
        if kind.is_none() || kind == self.kind {
            return;
        }
        self.kind = kind;
        let params = ReverbParams::from_environment(resolve(kind.unwrap_or(0)));
        for (control, share) in self.controls.iter().zip([1.0, VOICES]) {
            control.glide(settings(&params, share), GLIDE);
        }
    }
}
