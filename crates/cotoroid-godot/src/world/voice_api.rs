// SPDX-License-Identifier: GPL-3.0-or-later

//! The creature voice calls of `CotoroidWorld`: what creature `i` says for
//! each sound-set slot, and how many voices the mixer lets play at once.
//! A second `#[godot_api]` block; glue only. `scripts/creature_voice.gd`
//! decides when a line is heard, which one, and what is dropped (provisional until
//! confirmed against the original game).

use godot::prelude::*;

use super::CotoroidWorld;
use crate::voice_sets::{self, VoiceSet};
use cotoroid_protocol::EntityKind;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The voice of creature `i`: `lines` (slot name from `SLOT_NAMES`, such
    /// as `pain_grunt_1`, to a lowercase WAV resref; a slot without a sound
    /// is absent), `unresolved` (named slots with a StrRef and nothing to
    /// play), and `is_creature`, and `has_template` (false for the player and for any creature
    /// the core made without a template). The player's set follows their gender
    /// (`voice_sets::player_ssf`); no sound set is known for the others.
    /// Reads a template, two 2DAs and an SSF from the audio resource stack:
    /// the caller caches the answer.
    #[func]
    fn creature_voice(&self, i: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        let creature = self
            .descriptor(i)
            .filter(|d| matches!(d.kind, EntityKind::Creature | EntityKind::Player));
        let template = creature.and_then(|d| d.template.clone());
        let is_player = creature.is_some_and(|d| matches!(d.kind, EntityKind::Player));
        let set: VoiceSet = match (self.audio_resources.as_ref(), self.stepper.as_ref()) {
            (Some(resources), Some(stepper)) => {
                let talk = stepper.world.talk_table();
                match template.as_deref() {
                    Some(template) => voice_sets::resolve(&resources.manager, talk, template),
                    None if is_player => stepper
                        .world
                        .player()
                        .and_then(|player| stepper.world.sheet(player))
                        .map_or_else(VoiceSet::default, |sheet| {
                            voice_sets::resolve_player(&resources.manager, talk, sheet.gender)
                        }),
                    None => VoiceSet::default(),
                }
            }
            _ => VoiceSet::default(),
        };
        let mut lines = VarDictionary::new();
        for (slot, resref) in &set.lines {
            lines.set(
                &GString::from(slot.as_str()),
                &GString::from(resref.as_str()),
            );
        }
        let soundapptype = match (
            self.audio_resources.as_ref(),
            self.stepper.as_ref(),
            Self::index(i),
        ) {
            (Some(resources), Some(stepper), Some(index)) => stepper
                .entity_appearance_row(index)
                .and_then(|row| voice_sets::soundapptype(&resources.manager, row)),
            _ => None,
        };
        out.set("soundapptype", soundapptype.map_or(-1, i64::from));
        out.set("lines", &lines);
        out.set("unresolved", set.unresolved as i64);
        out.set("has_template", template.is_some());
        out.set("is_creature", creature.is_some());
        out
    }

    /// The maximum hit points of creature `i` as the core reports them now, or
    /// -1 when `i` is not a creature with a sheet. `Damaged` carries the hit points
    /// left; with this the frontend knows the fraction.
    #[func]
    fn creature_max_hp(&self, i: i64) -> i64 {
        Self::index(i)
            .and_then(|i| {
                let s = self.stepper.as_ref()?;
                s.character_status(s.entity_id(i)?)
            })
            .map_or(-1, |status| i64::from(status.max_hp))
    }

    /// The voice priority groups of `prioritygroups.2da`, by name
    /// (`player_chat`, `non_player_chat`, `large_creature`,
    /// `small_creature`), each `{max_playing, volume, no_interrupt}`. Empty
    /// when the profile has no such table.
    #[func]
    fn voice_priority_groups(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(resources) = self.audio_resources.as_ref() else {
            return out;
        };
        for (name, group) in voice_sets::resolve_priority_groups(&resources.manager) {
            let mut d = VarDictionary::new();
            d.set("max_playing", i64::from(group.max_playing));
            d.set("volume", i64::from(group.volume));
            d.set("no_interrupt", group.no_interrupt);
            d.set("interrupt", group.no_interrupt);
            if let Some((_, full, cutoff)) = voice_sets::CHANNEL_RADII
                .iter()
                .find(|(n, _, _)| *n == name.as_str())
            {
                d.set("full_radius_m", f64::from(*full));
                d.set("cutoff_radius_m", f64::from(*cutoff));
            }
            d.set("variance_permille", i64::from(group.variance_permille));
            out.set(&GString::from(name.as_str()), &d);
        }
        out
    }
}
