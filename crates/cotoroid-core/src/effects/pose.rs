// SPDX-License-Identifier: GPL-3.0-or-later

//! Held poses (ADR-0026 amendment 1, `specs/effects.md`): the looping pose a creature plays while a state effect holds
//! it.
//!
//! A creature under a paralyse, stun, sleep or horror effect (or one of their
//! cutscene variants) neither acts nor moves. Its presentation is a
//! looping clip from the moment the effect is applied until the last holding
//! effect leaves:
//!
//! * **Which clip** ([`pose_candidates`]): paralysis and stun
//!   `paralyzed`, sleep `sleep`, horror `horror`, droid stun `spasm`. A model
//!   that lacks the clip uses `paralyzed` (the generic "frozen" pose); a model
//!   with animations that has neither shows no pose and plays its normal
//!   animation. A model whose animations are unknown (no timing was loaded)
//!   gets the first candidate: the frontend ignores a clip its model lacks.
//! * **Which wins when two hold** ([`pose_rank`]): a fixed rank, not
//!   the order of arrival, so applying a weaker effect never changes the pose
//!   and the pose of the effects that remain returns when the stronger one
//!   leaves. Paralysis first, then stun, droid stun, sleep and horror last.
//! * **The cues**: a pose is an `AnimationStarted` cue, `looping`,
//!   with no duration (it plays until the next cue on the entity), emitted
//!   right after the `EffectApplied` or `EffectRemoved` event that changed
//!   which pose shows. When no pose is left, a cue of zero ticks with the
//!   clip that ended ends it; the frontend falls back to the creature's
//!   normal animation. A state effect is never given a duration in the cue,
//!   so a removal before the expiry (a dispel, `RemoveEffect`) needs no
//!   special case, and nothing is saved: after a load the cue is derived from
//!   the saved effect list ([`World::held_pose_cues`]).
//! * **A reaction**: the pose wins. A creature that shows a pose
//!   plays no hit, dodge or parry reaction (the reaction is skipped as
//!   `BusyReactionActive`), so a power that stuns and damages in one step
//!   does not lose the pose to a flinch.
//! * **Death** takes over as before: a dead creature shows no pose, its die
//!   cue replaces the pose, and an effect that leaves a corpse emits nothing.
//!
//! Presentation only. Whether a creature is held never reads this.

use cotoroid_protocol::{CoreEvent, EntityId};

use super::{StateKind, bump};
use crate::world::World;

/// Provisional: the clip of paralysis, stun and their cutscene
/// variants, and the generic fallback of every other state.
pub const PARALYZED_CLIP: &str = "paralyzed";
/// The clip of sleep.
pub const SLEEP_CLIP: &str = "sleep";
/// The clip of horror.
pub const HORROR_CLIP: &str = "horror";
/// The clip of a droid stun.
pub const DROID_STUN_CLIP: &str = "spasm";
/// Provisional clip name: the posture of a confused creature
/// (and a droid scramble), held in place. A model without it shows the
/// generic [`PARALYZED_CLIP`].
pub const CONFUSED_CLIP: &str = "confused";
/// Provisional: the clip of a Force push (knocked down).
pub const KNOCKDOWN_CLIP: &str = "knockdown";
/// Provisional: the lying loop of a Force push on a model without
/// [`KNOCKDOWN_CLIP`] (every KotOR humanoid): face down, as `die` ends. The
/// push's arrival plays [`KNOCKED_DOWN_FALL`] into it.
pub const KNOCKED_DOWN_CLIP: &str = "dead";
/// The fall a push plays into [`KNOCKED_DOWN_CLIP`].
pub const KNOCKED_DOWN_FALL: &str = "die";
/// Provisional: the clip of a whirlwind; no model is known to have
/// one, so the generic held pose shows.
pub const WHIRLWIND_CLIP: &str = "whirlwind";

/// The clips a state plays, preferred first. Every list ends in the
/// generic [`PARALYZED_CLIP`].
#[must_use]
pub const fn pose_candidates(state: StateKind) -> &'static [&'static str] {
    match state {
        StateKind::Paralyze
        | StateKind::Stunned
        | StateKind::CutSceneParalyze
        | StateKind::CutSceneStunned
        | StateKind::Choked => &[PARALYZED_CLIP],
        StateKind::DroidStun => &[DROID_STUN_CLIP, PARALYZED_CLIP],
        StateKind::Pushed => &[KNOCKDOWN_CLIP, KNOCKED_DOWN_CLIP, PARALYZED_CLIP],
        StateKind::Whirlwind => &[WHIRLWIND_CLIP, PARALYZED_CLIP],
        StateKind::Sleep => &[SLEEP_CLIP, PARALYZED_CLIP],
        StateKind::Horrified | StateKind::CutSceneHorrified => &[HORROR_CLIP, PARALYZED_CLIP],
    }
}

/// Provisional: the rank of a state when two hold at once; the
/// higher rank shows its pose. A cutscene variant ranks as its plain state.
#[must_use]
pub const fn pose_rank(state: StateKind) -> u8 {
    match state {
        StateKind::Whirlwind => 8,
        StateKind::Pushed => 7,
        StateKind::Choked => 6,
        StateKind::Paralyze | StateKind::CutSceneParalyze => 5,
        StateKind::Stunned | StateKind::CutSceneStunned => 4,
        StateKind::DroidStun => 3,
        StateKind::Sleep => 2,
        StateKind::Horrified | StateKind::CutSceneHorrified => 1,
    }
}

/// The clips a confusion plays, preferred first. It ranks
/// below every state effect: the next posture follows when a state ends.
#[must_use]
pub const fn confused_candidates() -> &'static [&'static str] {
    &[CONFUSED_CLIP, PARALYZED_CLIP]
}

/// Whether `clip` is one of the held poses (the frontend keeps such a cue
/// across the events that drop other open loops).
#[must_use]
pub fn is_pose_clip(clip: &str) -> bool {
    [
        PARALYZED_CLIP,
        SLEEP_CLIP,
        HORROR_CLIP,
        DROID_STUN_CLIP,
        CONFUSED_CLIP,
        KNOCKDOWN_CLIP,
        WHIRLWIND_CLIP,
    ]
    .contains(&clip)
}

impl World {
    /// The clip of the pose `id` shows now, if any: the
    /// holding effect of the highest rank, with the first of its clips the
    /// model has. A dead creature shows none.
    #[must_use]
    pub fn held_pose(&self, id: EntityId) -> Option<&'static str> {
        if self.is_dead(id) {
            return None;
        }
        let mut states: Vec<StateKind> = self
            .effects
            .of(id)
            .iter()
            .filter_map(|e| e.kind.held_state())
            .collect();
        let confused = self.effects.confused(id);
        if states.is_empty() && !confused {
            return None;
        }
        states.sort_by_key(|s| std::cmp::Reverse(pose_rank(*s)));
        let model = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&id))
            .filter(|m| !m.is_empty());
        let has = |c: &&'static str| model.is_none_or(|m| m.contains(c));
        states
            .iter()
            .find_map(|s| pose_candidates(*s).iter().copied().find(has))
            .or_else(|| {
                confused
                    .then(|| confused_candidates().iter().copied().find(has))
                    .flatten()
            })
    }

    /// Whether `id`'s model is known to have `clip`.
    fn has_clip(&self, id: EntityId, clip: &str) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.animations.get(&id))
            .is_some_and(|m| m.contains(clip))
    }

    /// The cue that shows `clip` on `id` from now on.
    fn pose_cue(&self, id: EntityId, clip: &'static str) -> CoreEvent {
        CoreEvent::AnimationStarted {
            tick: self.tick(),
            entity: id,
            animation: clip.to_owned(),
            looping: true,
            speed_milli: 1000,
            ticks: None,
        }
    }

    /// The pose cue of `id` as of now (`None` when it shows no pose).
    #[must_use]
    pub fn held_pose_cue(&self, id: EntityId) -> Option<CoreEvent> {
        self.held_pose(id).map(|clip| self.pose_cue(id, clip))
    }

    /// The pose cues of every creature that shows a pose now, in handle
    /// order. A frontend that took a world from a save, or entered a module
    /// with effects that travelled, plays these: the pose is derived from the
    /// effect list and nothing about it is saved.
    #[must_use]
    pub fn held_pose_cues(&self) -> Vec<CoreEvent> {
        self.effects
            .lists
            .keys()
            .filter_map(|id| self.held_pose_cue(*id))
            .collect()
    }

    /// The pose of `id` changed from `before` (taken before the effects
    /// changed) to what it shows now: emits the cue.
    pub(crate) fn note_pose_change(&mut self, id: EntityId, before: Option<&'static str>) {
        let after = self.held_pose(id);
        if before == after {
            return;
        }
        match (after, before) {
            // A push puts a standing creature down with the fall the
            // model has (its last frame is the lying loop's pose), held on
            // its last frame; the end of the pose rises (`crate::rise`).
            (Some(KNOCKED_DOWN_CLIP), before)
                if before != Some(KNOCKED_DOWN_CLIP) && self.has_clip(id, KNOCKED_DOWN_FALL) =>
            {
                self.out.push(CoreEvent::AnimationStarted {
                    tick: self.tick(),
                    entity: id,
                    animation: KNOCKED_DOWN_FALL.to_owned(),
                    looping: false,
                    speed_milli: 1000,
                    ticks: None,
                });
                self.note_fall(id, KNOCKED_DOWN_FALL);
                bump(&mut self.effects.stats.held_poses, KNOCKED_DOWN_CLIP);
            }
            (Some(clip), _) => {
                let cue = self.pose_cue(id, clip);
                self.out.push(cue);
                bump(&mut self.effects.stats.held_poses, clip);
            }
            (None, Some(old)) => {
                // The pose ends: a cue of no length, so the entity's normal
                // animation shows again.
                self.out.push(CoreEvent::AnimationStarted {
                    tick: self.tick(),
                    entity: id,
                    animation: old.to_owned(),
                    looping: false,
                    speed_milli: 1000,
                    ticks: Some(0),
                });
            }
            (None, None) => {}
        }
    }
}
