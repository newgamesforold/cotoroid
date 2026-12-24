// SPDX-License-Identifier: GPL-3.0-or-later

//! Getting up (`specs/presentation.md` section 9c;
//! ADR-0012 amendment 26): a creature shown lying stands up through a rise
//! clip instead of a cross-fade.
//!
//! A frontend steps from one clip to the next by blending over the incoming
//! clip's MDL transition time. From a lying pose to a standing loop that
//! lifts the whole body rigidly, like a board (`pause1` blends over 1 s).
//! The core therefore follows which creatures it has shown lying and, when a
//! standing cue replaces the lying one, plays the rise first:
//!
//! * **Lying clips and their rises** ([`RISES`]): `prone` (on the
//!   back) rises through the composed `__cotoroid_getup_back`
//!   (`cotoroid_formats::mdl::getup`); `die` and `dead` (face down) through
//!   the model's own `getupdead`, which starts on `die`'s last frame; `die1`
//!   and `dead1` through `getupdead1`. A model that lacks the rise clip keeps
//!   the blend.
//! * **The rise replaces the standing cue**: the rise is emitted in
//!   its place, once, for the rise clip's length; the standing cue waits and
//!   is emitted when the rise ends, shortened by the time it waited (a cue
//!   with a length that ran out meanwhile is dropped). A cue of zero ticks
//!   (the end of a held pose) only rises. While a creature rises, every new
//!   standing cue replaces the waiting one; a new lying cue ends the rise.
//! * **A timed lying cue that runs out**: the frontend would return
//!   to the creature's normal animation, so the rise is emitted on that tick
//!   (the scripted 6 s `prone` of a Force-thrown companion, then he gets up).
//! * **The rise holds the creature**: while it rises its action queue
//!   does not advance and it does not move, as under a state effect.
//! * **The dead and the staged**: a dead creature never rises; its
//!   lying record is kept, so one revived later rises from where its death
//!   left it. A staged actor of the conversation in progress (ADR-0033)
//!   never rises: its next clip is the scene's own (Saul Karath's death clip
//!   after his `prone`); its lying record is dropped.
//!
//! The Force-push fall is in `effects::pose`, the dialogue rule
//! in `dialogue::runtime`. Every rule is Cotoroid's own presentation
//! (provisional, not from research); only cues change, never an outcome.

use std::collections::BTreeMap;

use cotoroid_protocol::{CoreEvent, EntityId, Tick};
use serde::{Deserialize, Serialize};

use crate::script::animation::ModelAnimations;
use crate::world::World;

/// Each lying clip and the clip that gets up from it.
pub const RISES: &[(&str, &str)] = &[
    ("prone", cotoroid_formats::mdl::getup::GETUP_BACK_CLIP),
    ("die", "getupdead"),
    ("dead", "getupdead"),
    ("die1", "getupdead1"),
    ("dead1", "getupdead1"),
];

/// The rise clip of the lying clip `clip`, if it is one.
#[must_use]
pub fn rise_of(clip: &str) -> Option<&'static str> {
    RISES.iter().find(|(l, _)| *l == clip).map(|(_, r)| *r)
}

/// The length of a clip the asset converter composes on a model
/// that has its sources, from the same recipe
/// (`cotoroid_formats::mdl::getup`). Kept out of the model's clip list: that
/// list is part of what a save's content digest reads.
#[must_use]
pub fn composed_length(model: &ModelAnimations, clip: &str) -> Option<f32> {
    use cotoroid_formats::mdl::getup;
    if clip != getup::GETUP_BACK_CLIP || !model.contains(getup::LYING_SOURCE) {
        return None;
    }
    model
        .length(getup::CROUCH_SOURCE)
        .and_then(getup::getup_back_length)
}

/// A creature the core has shown lying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lying {
    /// The clip that gets it up.
    pub rise: String,
    /// The rise's length in ticks.
    pub rise_ticks: u64,
    /// The tick its lying cue runs out (`None`: until replaced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Tick>,
}

/// A standing cue that waits for a rise to end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingCue {
    /// The tick of the cue as emitted.
    pub tick: Tick,
    /// The clip.
    pub animation: String,
    /// Repeats.
    pub looping: bool,
    /// Speed in thousandths.
    pub speed_milli: u32,
    /// Its length from `tick` (`None`: until replaced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<u64>,
}

/// A creature getting up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rising {
    /// The tick the rise ends.
    pub until: Tick,
    /// The standing cue emitted when it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<WaitingCue>,
}

/// Counters (not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RiseStats {
    /// Rises emitted.
    pub rises: u64,
    /// Of those, for a timed lying cue that ran out.
    pub timed_out: u64,
    /// Standing cues that waited for a rise and were emitted.
    pub waited: u64,
    /// Waiting cues dropped (replaced, ran out, or a lying cue came).
    pub dropped: u64,
    /// Dialogue node animations not played on a lying participant.
    pub dialogue_skipped: u64,
    /// Force-push falls.
    pub falls: u64,
}

/// The rise state of a world (saved; every part omitted while empty).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiseState {
    /// Creatures shown lying.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) lying: BTreeMap<EntityId, Lying>,
    /// Creatures getting up.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) rising: BTreeMap<EntityId, Rising>,
    /// Counters.
    #[serde(skip)]
    pub(crate) stats: RiseStats,
}

impl RiseState {
    /// Whether nothing is recorded (the state is left out of a save).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lying.is_empty() && self.rising.is_empty()
    }

    /// Whether `id` is getting up now.
    #[must_use]
    pub fn is_rising(&self, id: EntityId) -> bool {
        self.rising.contains_key(&id)
    }

    /// Whether `id` is shown lying.
    #[must_use]
    pub fn is_lying(&self, id: EntityId) -> bool {
        self.lying.contains_key(&id)
    }

    /// The counters.
    #[must_use]
    pub fn stats(&self) -> &RiseStats {
        &self.stats
    }
}

impl World {
    /// The rise state (tests, tools).
    #[must_use]
    pub fn rise_state(&self) -> &RiseState {
        &self.rise
    }

    /// The rise clip of lying clip `clip` on `id`'s model and its length in
    /// ticks, when the model has both clips. A model whose animations are
    /// unknown has none.
    fn rise_on_model(&self, id: EntityId, clip: &str) -> Option<(&'static str, u64)> {
        let rise = rise_of(clip)?;
        let model = self.script.as_deref()?.animations.get(&id)?;
        if !model.contains(clip) {
            return None;
        }
        let length = composed_length(model, rise)
            .or_else(|| model.length(rise))
            .filter(|l| l.is_finite() && *l > 0.0)?;
        Some((rise, crate::script::animation::scaled_ticks(length, 1000)))
    }

    /// Records `id` as shown lying, rising through `rise` (for the tests of
    /// a frontend, which cannot load models with rise clips).
    #[doc(hidden)]
    pub fn note_lying_for_test(&mut self, id: EntityId, rise: &str) {
        self.rise.lying.insert(
            id,
            Lying {
                rise: rise.to_owned(),
                rise_ticks: 60,
                until: None,
            },
        );
    }

    /// Records that `id` was put down by `fall` (a held pose's fall
    /// clip, emitted by the caller), so the end of the pose rises.
    pub(crate) fn note_fall(&mut self, id: EntityId, fall: &str) {
        if let Some((rise, rise_ticks)) = self.rise_on_model(id, fall) {
            self.rise.rising.remove(&id);
            self.rise.lying.insert(
                id,
                Lying {
                    rise: rise.to_owned(),
                    rise_ticks,
                    until: None,
                },
            );
            self.rise.stats.falls += 1;
        }
    }

    fn rise_cue(&mut self, tick: Tick, id: EntityId, lying: &Lying) -> CoreEvent {
        self.rise.stats.rises += 1;
        self.rise.rising.insert(
            id,
            Rising {
                until: Tick(tick.0.saturating_add(lying.rise_ticks)),
                waiting: None,
            },
        );
        CoreEvent::AnimationStarted {
            tick,
            entity: id,
            animation: lying.rise.clone(),
            looping: false,
            speed_milli: 1000,
            ticks: Some(lying.rise_ticks),
        }
    }

    /// The last phase of a step that emits cues: rewrites
    /// this step's animation cues and emits the rises and the waiting cues
    /// that are due.
    pub(crate) fn rise_phase(&mut self) {
        let now = self.tick;
        let events = std::mem::take(&mut self.out);
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            let CoreEvent::AnimationStarted {
                tick,
                entity,
                animation,
                looping,
                speed_milli,
                ticks,
            } = event
            else {
                out.push(event);
                continue;
            };
            let lying_cue = ticks != Some(0) && rise_of(&animation).is_some();
            if lying_cue {
                if let Some(r) = self.rise.rising.remove(&entity)
                    && r.waiting.is_some()
                {
                    self.rise.stats.dropped += 1;
                }
                match self.rise_on_model(entity, &animation) {
                    Some((rise, rise_ticks)) => {
                        self.rise.lying.insert(
                            entity,
                            Lying {
                                rise: rise.to_owned(),
                                rise_ticks,
                                until: ticks.map(|t| Tick(tick.0.saturating_add(t))),
                            },
                        );
                    }
                    None => {
                        self.rise.lying.remove(&entity);
                    }
                }
                out.push(CoreEvent::AnimationStarted {
                    tick,
                    entity,
                    animation,
                    looping,
                    speed_milli,
                    ticks,
                });
                continue;
            }
            let waiting = WaitingCue {
                tick,
                animation,
                looping,
                speed_milli,
                ticks,
            };
            if let Some(r) = self.rise.rising.get_mut(&entity) {
                // A standing cue while it rises waits; the latest wins.
                if r.waiting.is_some() {
                    self.rise.stats.dropped += 1;
                }
                r.waiting = (waiting.ticks != Some(0)).then_some(waiting);
                continue;
            }
            if self.is_staged_actor(entity) {
                // A staged actor's clips are the scene's own (a
                // death clip from lying); none waits for a rise.
                self.rise.lying.remove(&entity);
            } else if !self.is_dead(entity)
                && let Some(lying) = self.rise.lying.remove(&entity)
            {
                let cue = self.rise_cue(tick, entity, &lying);
                out.push(cue);
                if waiting.ticks != Some(0)
                    && let Some(r) = self.rise.rising.get_mut(&entity)
                {
                    r.waiting = Some(waiting);
                }
                continue;
            }
            out.push(CoreEvent::AnimationStarted {
                tick: waiting.tick,
                entity,
                animation: waiting.animation,
                looping: waiting.looping,
                speed_milli: waiting.speed_milli,
                ticks: waiting.ticks,
            });
        }
        self.out = out;
        self.rise_expiry(now);
    }

    /// The end of a step: timed lying cues that ran out rise, and
    /// rises that ended emit their waiting cue. Records of creatures that are
    /// gone are dropped.
    fn rise_expiry(&mut self, now: Tick) {
        let gone: Vec<EntityId> = self
            .rise
            .lying
            .keys()
            .chain(self.rise.rising.keys())
            .filter(|id| !self.entities.contains_key(id))
            .copied()
            .collect();
        for id in gone {
            self.rise.lying.remove(&id);
            self.rise.rising.remove(&id);
        }
        let ended: Vec<EntityId> = self
            .rise
            .rising
            .iter()
            .filter(|(_, r)| r.until.0 <= now.0)
            .map(|(id, _)| *id)
            .collect();
        for id in ended {
            let Some(r) = self.rise.rising.remove(&id) else {
                continue;
            };
            let Some(w) = r.waiting else {
                continue;
            };
            let waited = now.0.saturating_sub(w.tick.0);
            let ticks = match w.ticks {
                None => None,
                Some(t) if t > waited => Some(t - waited),
                Some(_) => {
                    self.rise.stats.dropped += 1;
                    continue;
                }
            };
            self.rise.stats.waited += 1;
            self.out.push(CoreEvent::AnimationStarted {
                tick: now,
                entity: id,
                animation: w.animation,
                looping: w.looping,
                speed_milli: w.speed_milli,
                ticks,
            });
        }
        let timed_out: Vec<EntityId> = self
            .rise
            .lying
            .iter()
            .filter(|(_, l)| l.until.is_some_and(|u| u.0 <= now.0))
            .map(|(id, _)| *id)
            .collect();
        for id in timed_out {
            if self.is_dead(id) {
                continue;
            }
            if let Some(lying) = self.rise.lying.remove(&id) {
                self.rise.stats.timed_out += 1;
                let cue = self.rise_cue(now, id, &lying);
                self.out.push(cue);
            }
        }
    }
}
