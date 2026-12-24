// SPDX-License-Identifier: GPL-3.0-or-later

//! The caster's sequence (ADR-0028 amendment 1): what the caster of a Force power shows from the
//! cast's start to its end, as `AnimationStarted` cues.
//!
//! * **Conjure** at the cast's first tick: the one-shot of the row's family
//!   (`castout1`, `castout3`, `throwgren`, `throwsab`; [`super::table`]),
//!   for the model's length of that clip.
//! * **Hold**, when the conjure clip ends before the cast phase does
//!   (`conjtime + casttime` for a Force power, which takes effect earlier,
//!   as conjuration completes; the impact tick for a
//!   thrown item) and the model has the family's loop (`castoutlp1`,
//!   `castoutlp3`, `throwsablp`): a looping cue that lasts until then. The
//!   cue's `ticks` end it, so a cast the sequence outlives (the creature is
//!   cleared, moves or dies) is ended by the frontend on `CastFailed`.
//! * **Release** when the cast phase ends: the hold ends with its cue. A row
//!   with a `catchanim` (a thrown saber) then plays its catch clip once,
//!   starting there (the recovery request at
//!   G+C), for the clip's length, at most `catchtime` (K).
//!
//! Every tick of the sequence is derived from the cast's saved round
//! (`CastRound`: start, impact, end), the row of `spells.2da` and the clip
//! lengths of the caster's model, so no later phase needs a saved field and
//! a restored cast knows which phase it is in ([`World::cast_cue_now`]).
//! A model without a clip shows no cue for it (the creature stays in its
//! ready or idle pose); nothing depends on a frontend's animation player.

use cotoroid_protocol::{CoreEvent, EntityId, Tick};

use super::{CastAction, CastRound, PowerRow};
use crate::script::animation::{UNAVAILABLE_ANIMATION_TICKS, scaled_ticks};
use crate::world::World;

/// The tick the caster's cast phase ends, where the hold gives way to the
/// release (and a catch starts): `conjtime + casttime` after the start for a
/// Force power, which took effect earlier, as conjuration completed, while
/// its animation runs on, and for an item that is not
/// thrown; the impact tick for a thrown one. Never after the cast's last
/// tick.
fn release_tick(round: &CastRound, row: &PowerRow) -> u64 {
    if round.released || round.release_tick.is_some() {
        return round.impact_tick;
    }
    round
        .start
        .saturating_add(row.conjure_ticks)
        .saturating_add(row.cast_ticks)
        .min(round.end_tick)
}

/// One cue of a cast's sequence for the caster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastCue {
    /// The tick it starts.
    pub tick: u64,
    /// The clip (lowercase, as in the model).
    pub clip: &'static str,
    /// Played in a loop.
    pub looping: bool,
    /// How long it plays, in ticks.
    pub ticks: u64,
}

impl World {
    /// The length in ticks of `clip` on `actor`'s model, if the model has it
    /// with a positive length.
    fn model_clip_ticks(&self, actor: EntityId, clip: &str) -> Option<u64> {
        let ticks = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&actor))
            .and_then(|m| m.length(clip))
            .map(|l| scaled_ticks(l, 1000))?;
        (ticks > 0).then_some(ticks)
    }

    /// The conjure cue of a cast that starts at `round.start`: the row's
    /// one-shot for the model's length (one second when the model has no
    /// usable length for it, as every other animation cue).
    pub(super) fn conjure_cue(
        &self,
        actor: EntityId,
        round: &CastRound,
        row: Option<&PowerRow>,
    ) -> CastCue {
        let clip = row.map_or(super::table::DEFAULT_CONJURE_ANIMATION, |r| {
            r.conjure_animation
        });
        let length = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&actor))
            .and_then(|m| m.length(clip))
            .map(|l| scaled_ticks(l, 1000));
        CastCue {
            tick: round.start,
            clip,
            looping: false,
            ticks: length.unwrap_or(UNAVAILABLE_ANIMATION_TICKS),
        }
    }

    /// The cues after the conjure, in tick order (see the module docs): the
    /// hold and the catch, each only where the row names the clip, the model
    /// has it and the times leave room for it. An instant cast has none.
    pub(super) fn later_cues(
        &self,
        actor: EntityId,
        a: &CastAction,
        round: &CastRound,
        row: Option<&PowerRow>,
    ) -> Vec<CastCue> {
        let mut cues = Vec::new();
        let Some(row) = row else {
            return cues;
        };
        if a.flags.instant {
            return cues;
        }
        let release = release_tick(round, row);
        if let Some(clip) = row.hold_animation
            && self.model_clip_ticks(actor, clip).is_some()
        {
            let conjure = self.conjure_cue(actor, round, Some(row));
            let from = conjure.tick.saturating_add(conjure.ticks.max(1));
            if from < release {
                cues.push(CastCue {
                    tick: from,
                    clip,
                    looping: true,
                    ticks: release - from,
                });
            }
        }
        if let Some(clip) = row.catch_animation
            && row.catch_ticks > 0
            && let Some(ticks) = self.model_clip_ticks(actor, clip)
        {
            // The recovery pose is requested for the
            // recovery interval K (`catchtime`): a longer clip is cut there.
            let ticks = ticks.min(row.catch_ticks);
            cues.push(CastCue {
                tick: release,
                clip,
                looping: false,
                ticks,
            });
        }
        cues
    }

    /// Emits `cue` as the caster's `AnimationStarted`.
    pub(super) fn emit_cast_cue(&mut self, actor: EntityId, cue: &CastCue) {
        self.out.push(CoreEvent::AnimationStarted {
            tick: Tick(cue.tick),
            entity: actor,
            animation: cue.clip.to_owned(),
            looping: cue.looping,
            speed_milli: 1000,
            ticks: Some(cue.ticks),
        });
    }

    /// The cue of `actor`'s started cast that is playing now, if there is
    /// one: the latest cue of the sequence that has started and not run out.
    /// For a frontend built on a restored world, which has seen none of the
    /// cast's events (the cue is derived from the saved round, the row and
    /// the model). `None` for an entity without a started cast, a
    /// power the table no longer has and a sequence that is over.
    #[must_use]
    pub fn cast_cue_now(&self, actor: EntityId) -> Option<CastCue> {
        let (_, a) = self.front_cast(actor)?;
        let round = a.round?;
        let now = self.now();
        let row = self.power(a.spell);
        let mut cues = vec![self.conjure_cue(actor, &round, row.as_ref())];
        cues.extend(self.later_cues(actor, a, &round, row.as_ref()));
        cues.into_iter()
            .filter(|c| c.tick <= now && now < c.tick.saturating_add(c.ticks))
            .max_by_key(|c| c.tick)
    }
}
