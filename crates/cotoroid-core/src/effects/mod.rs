// SPDX-License-Identifier: GPL-3.0-or-later

//! Effects (ADR-0026, `specs/effects.md`): the effect list of every
//! creature, how scripts apply and remove effects, and when they expire.
//!
//! # The model in one place
//!
//! * An **effect** ([`Effect`]) is world state: what it does
//!   ([`EffectKind`]), who made it, its spell id, its duration and, for a
//!   temporary effect, the tick at whose start it expires. Effects live in
//!   one list per creature, in the order they arrived; their ids come from
//!   one counter per world and are never reused.
//! * **Applying** (`ApplyEffectToObject`, [`World::apply_effect_record`]):
//!   the record a constructor made is read ([`kind::parse`]); an *instant*
//!   kind (heal, damage, death, resurrection, Force points) acts at once and
//!   is not kept, whatever duration type the script gives it; a *lasting*
//!   kind is kept with the duration type: `DURATION_TYPE_TEMPORARY` until
//!   `now + round_half_even(fDuration × 60)` ticks, `DURATION_TYPE_PERMANENT`
//!   until removed. A lasting kind applied as `DURATION_TYPE_INSTANT` does
//!   nothing and is counted. The effects of one
//!   `EffectLinkEffects` form a link group: removing or expiring one
//!   removes the group.
//! * **Stacking.** Every kept effect counts; there is no replacement rule.
//!   The derived view sums the bonuses, except that defence bonuses of one
//!   kind other than dodge count only their highest (
//!   `cotoroid_rules::derive`).
//! * **Expiry** is the first thing a tick does (before the commands of
//!   ADR-0012 section 3, as the locks of ADR-0014 expire): every effect whose
//!   expiry tick has come is removed, creature by creature in handle order,
//!   effect by effect in id order, with `EffectRemoved { Expired }`. An
//!   effect applied at tick `t` for `d` ticks is therefore in force for the
//!   rest of tick `t` and the ticks `t + 1 .. t + d - 1`.
//! * **Temporary points.** `EffectTemporaryHitpoints` adds its points to the
//!   current hit points (ADR-0019 decision 6: effects write the sheet's
//!   current values) and remembers how many are left; damage spends them
//!   first; spent, the effect leaves (`Depleted`); removed or expired, the
//!   points left are taken off again. `EffectTemporaryForcePoints` does the
//!   same with Force points (nothing spends them yet).
//! * **States.** While a paralyse, stun, sleep or horror effect is on a
//!   creature it does not move and its action queue does not advance,
//!   except that a combat round already in progress finishes (it is
//!   committed); its positive Dexterity does not count
//!   for its defence. It plays a held pose while it does
//!   ([`pose`]; presentation only).
//!
//! The derived view reads the list ([`crate::derived`]). Nothing here reads
//! a clock, iterates a hash container or draws a random number.

pub mod death;
pub mod deflect;
pub mod flight;
pub mod kill_xp;
pub mod kind;
pub mod mitigation;
pub mod pose;
pub mod progression;
pub mod remaining;
pub mod rules;
pub mod saber_throw;
pub mod saved;
pub mod saves;
pub mod speed;

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_ncs::actions::StructRecord;
use cotoroid_ncs::vm::{EngineHandle, EngineType, HostValue};
use cotoroid_protocol::{
    CoreEvent, DamageCause, EffectDuration, EffectEnd, EntityId, SaveKind, SaveResult, Tick,
};
use serde::{Deserialize, Serialize};

pub use kind::{EffectKind, Leaf, Parsed, StateKind};

use crate::world::World;

/// The movement multiplier a set of speed effects leaves, in thousandths of
/// the creature's own speed: `(100 + increases - decreases) * 10`, clamped to
/// this range, 0.125 to 1.5 times (which
/// replace the former 0 to 400% range; ADR-0015 amendment 6).
pub const SPEED_PERMILLE_RANGE: (i64, i64) = (125, 1_500);

/// The lower bound of a run speed after the multiplier: 1.0 m/s, which is
/// 17 mm per tick at 60 Hz (16.67 rounded to nearest). It
/// applies to a creature that can move (a positive base speed).
pub const RUN_FLOOR_MM_PER_TICK: i64 = 17;

/// A walk speed after the multiplier at or below this many millimetres per
/// second is zero: 0.1 m/s ("around 0.1 configured rate unit
/// or below yields zero"; the exact comparison is unspecified, so the cutoff
/// is inclusive here, a provisional choice). There is no run-style floor.
pub const WALK_CUTOFF_MM_PER_SECOND: i64 = 100;

/// One effect on a creature (saved state).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    /// The id (one counter per world, from 1).
    pub id: u64,
    /// What it does.
    pub kind: EffectKind,
    /// Who applied it.
    pub creator: Option<EntityId>,
    /// The spell id: the power whose impact script applied it (ADR-0028),
    /// `-1` for none.
    pub spell_id: i32,
    /// Temporary or permanent (kept effects are never instant).
    pub duration: EffectDuration,
    /// The tick at whose start a temporary effect is removed.
    pub expires: Option<u64>,
    /// `SUBTYPE_*`.
    pub sub_type: i32,
    /// The link group (the id of the group's first effect).
    pub link: Option<u64>,
    /// The engine handle the script applied (`RemoveEffect` with the same
    /// handle removes it).
    pub source: Option<u64>,
    /// The tick it arrived.
    pub applied: u64,
    /// (C8, within v39) The `effecticon.2da` row a script's `SetEffectIcon` gave
    /// it, for a HUD. Presentation only: no rule reads it. Not written when
    /// there is none, so saves made without one re-encode as they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<i32>,
}

impl Effect {
    /// Whether it is a state effect.
    #[must_use]
    pub const fn is_state(&self) -> bool {
        self.kind.held_state().is_some()
    }
}

/// Effect, saving-throw and experience counters (tooling; not hashed, but
/// they travel in the save payload: a new field changes the save bytes).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EffectStats {
    /// Effects applied, by constructor (instant and kept).
    pub applied: BTreeMap<String, u64>,
    /// Effects applied, by duration (`instant`, `temporary`, `permanent`).
    pub applied_by_duration: BTreeMap<String, u64>,
    /// Constructors not applied, as `constructor:reason`.
    pub not_applied: BTreeMap<String, u64>,
    /// Kept effects removed, by reason. A `refused:` key counts removals
    /// refused (`refused:worn_item`: an effect a worn item gives, ADR-0026
    /// amendment 38).
    pub removed: BTreeMap<String, u64>,
    /// Instant kinds applied with a temporary or permanent duration (they
    /// acted once).
    pub instant_with_duration: u64,
    /// `EffectHeal` on a dead creature (ignored).
    pub heal_on_dead: u64,
    /// `EffectResurrection` on a living creature (nothing to do).
    pub resurrect_living: u64,
    /// `EffectDamageIncrease`/`Decrease` with a dice bonus
    /// (`DAMAGE_BONUS_1d4` and up; counted, adds nothing).
    pub damage_bonus_dice: u64,
    /// `RemoveEffect` calls that matched no effect.
    pub remove_unmatched: u64,
    /// `GetFirstEffect`/`GetNextEffect` answers lost because the structure
    /// store was full.
    pub handles_unavailable: u64,
    /// Saving throws, as `save:result`.
    pub saves: BTreeMap<String, u64>,
    /// `GetReflexAdjustedDamage` calls.
    pub reflex_adjusted: u64,
    /// Experience given by `GiveXPToCreature` (sum of the changes).
    pub xp_given: i64,
    /// Of that, to the player.
    pub xp_to_player: i64,
    /// `GiveXPToCreature` calls on a creature.
    pub xp_calls: u64,
    /// `SetXP` calls on a creature.
    pub xp_set_calls: u64,
    /// Experience routines on something that is not a creature (ignored).
    pub xp_no_creature: u64,
    /// Experience changes that left a level pending (level-up is not built).
    pub levels_pending: u64,
    /// Held poses started, by clip.
    #[serde(default)]
    pub held_poses: BTreeMap<String, u64>,
    /// Force resistance rolls, as `result`.
    #[serde(default)]
    pub force_resistance: BTreeMap<String, u64>,
    /// Damage points removed by immunity, resistance and reduction.
    #[serde(default)]
    pub damage_mitigated: i64,
    /// Poison and regeneration ticks, by kind.
    #[serde(default)]
    pub over_time: BTreeMap<String, u64>,
    /// The effect types of [`remaining`] acting, by what happened
    /// (counters, not saved).
    #[serde(skip)]
    pub remaining: BTreeMap<String, u64>,
    /// Deaths seen by the kill-experience rule (counters, not
    /// saved: they restart at zero after a restore).
    #[serde(skip)]
    pub kill_xp_deaths: u64,
    /// Deaths with no killer.
    #[serde(skip)]
    pub kill_xp_no_killer: u64,
    /// Deaths whose killer is not in the party.
    #[serde(skip)]
    pub kill_xp_killer_outside_party: u64,
    /// Deaths of a party member.
    #[serde(skip)]
    pub kill_xp_party_victim: u64,
    /// Deaths of a creature that was not hostile to the killer.
    #[serde(skip)]
    pub kill_xp_not_hostile: u64,
    /// Hostile deaths by the party that paid nothing (no rating, no table,
    /// a blank cell).
    #[serde(skip)]
    pub kill_xp_no_award: u64,
    /// Kills that paid an award.
    #[serde(skip)]
    pub kill_xp_awards: u64,
    /// Experience paid for kills (the player's share, before the party's 80 per cent).
    #[serde(skip)]
    pub kill_xp_given: i64,
}

fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

/// The effect lists of a world and what the effect routines remember.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct EffectWorld {
    /// The lists, per creature.
    pub(crate) lists: BTreeMap<EntityId, Vec<Effect>>,
    /// The last id given.
    pub(crate) next_id: u64,
    /// `GetFirstEffect`/`GetNextEffect`: the list position last returned per creature.
    pub(crate) cursors: BTreeMap<EntityId, u64>,
    /// The handle an applied effect was given to scripts.
    pub(crate) handles: BTreeMap<(EntityId, u64), EngineHandle>,
    /// The applied effect behind a handle.
    pub(crate) owners: BTreeMap<EngineHandle, (EntityId, u64)>,
    /// Counters.
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: EffectStats,
    /// The movement rate factor per creature, in
    /// thousandths ([`speed`]). Absent means it was never changed: it is
    /// then read from the effects on the creature.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) speed_factors: BTreeMap<EntityId, i64>,
    /// The pushed creatures on their way ([`flight`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) flights: BTreeMap<EntityId, flight::PushFlight>,
}

impl EffectWorld {
    /// The effects on `id`, in order (empty for none).
    #[must_use]
    pub fn of(&self, id: EntityId) -> &[Effect] {
        self.lists.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Whether a state effect holds `id` or a confusion does:
    /// neither moves, and the action queue does not
    /// advance, except that a round or cast in progress finishes. This is the
    /// hold on actions and locomotion; the defence of a helpless creature
    /// reads [`Self::helpless`] (a confused creature keeps its Dexterity).
    #[must_use]
    pub fn holds(&self, id: EntityId) -> bool {
        self.helpless(id) || self.confused(id)
    }

    /// Whether a debilitating state effect holds `id`: the
    /// states `GetIsDebilitated` answers for, which also strip the positive
    /// Dexterity from its defence. A confusion is not one.
    #[must_use]
    pub fn helpless(&self, id: EntityId) -> bool {
        self.of(id).iter().any(Effect::is_state)
    }

    /// Whether a confusion effect is on `id`. A droid
    /// scramble is the same effect (`EffectConfused`).
    #[must_use]
    pub fn confused(&self, id: EntityId) -> bool {
        self.of(id)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Confused))
    }

    /// The multiplier in whole percent, toward zero (12 at the 0.125 floor,
    /// 150 at the cap); what the creature sheet reports.
    #[must_use]
    pub fn speed_percent(&self, id: EntityId) -> i64 {
        self.speed_permille(id) / 10
    }

    /// The run speed of `id` in mm per tick: `base` times the multiplier
    /// (integer, toward zero), at least [`RUN_FLOOR_MM_PER_TICK`] when `base`
    /// is positive.
    #[must_use]
    pub fn scaled_run_speed(&self, id: EntityId, base: i64) -> i64 {
        if self.entangled(id) {
            return 0;
        }
        if base <= 0 {
            return base.max(0);
        }
        let v = base.saturating_mul(self.speed_permille(id)) / 1_000;
        v.max(RUN_FLOOR_MM_PER_TICK)
    }

    /// The walk speed of `id` in mm per tick: `base` times the multiplier
    /// (integer, toward zero), or 0 when that rate is at or below
    /// [`WALK_CUTOFF_MM_PER_SECOND`], compared before rounding. No lower bound otherwise.
    #[must_use]
    pub fn scaled_walk_speed(&self, id: EntityId, base: i64) -> i64 {
        if self.entangled(id) || base <= 0 {
            return 0;
        }
        let m = self.speed_permille(id);
        // mm per second times 1000.
        let rate = base
            .saturating_mul(m)
            .saturating_mul(i64::from(crate::world::TICK_RATE_HZ));
        if rate <= WALK_CUTOFF_MM_PER_SECOND * 1_000 {
            return 0;
        }
        base.saturating_mul(m) / 1_000
    }

    /// Whether an entangle effect holds `id` in place: it can
    /// act but not move.
    #[must_use]
    pub fn entangled(&self, id: EntityId) -> bool {
        self.of(id)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Entangle))
    }

    /// The temporary hit points still held by `id`.
    #[must_use]
    pub fn temporary_hit_points(&self, id: EntityId) -> i32 {
        self.of(id).iter().fold(0i32, |s, e| match e.kind {
            EffectKind::TemporaryHitPoints { remaining, .. } => s.saturating_add(remaining),
            _ => s,
        })
    }

    /// The temporary Force points still held by `id` (the
    /// sheet's current Force points include them).
    #[must_use]
    pub fn temporary_force_points(&self, id: EntityId) -> i32 {
        self.of(id).iter().fold(0i32, |s, e| match e.kind {
            EffectKind::TemporaryForcePoints { remaining, .. } => s.saturating_add(remaining),
            _ => s,
        })
    }

    /// Counters.
    #[must_use]
    pub const fn stats(&self) -> &EffectStats {
        &self.stats
    }
}

/// The saved form of a world's effects (ADR-0026 decision 7): lists, because
/// a struct cannot be a JSON object key (ADR-0019 decision 7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedEffects {
    /// The last id given.
    pub next_id: u64,
    /// The lists, in handle order.
    pub lists: Vec<(EntityId, Vec<Effect>)>,
    /// The iteration cursors.
    pub cursors: Vec<(EntityId, u64)>,
    /// The movement rate factors that were set. Not
    /// written when there are none, so older saves re-encode as they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed_factors: Vec<(EntityId, i64)>,
    /// The pushes still in flight. Not written when there are
    /// none (every save but one made in the half second of a push).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flights: Vec<(EntityId, flight::PushFlight)>,
}

/// A duration type of the interface, as read from the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Instant,
    Temporary,
    Permanent,
}

impl World {
    /// The effects on `id`.
    #[must_use]
    pub fn effects_of(&self, id: EntityId) -> &[Effect] {
        self.effects.of(id)
    }

    /// Whether a state effect (paralyse, stun, sleep, horror) holds `id`:
    /// the answer of `GetIsDebilitated`. The routine itself is
    /// registered by the AI routines of ADR-0022 amendment 1,
    /// which call this.
    #[must_use]
    pub fn is_debilitated(&self, id: EntityId) -> bool {
        self.effects.helpless(id)
    }

    /// Whether `id`'s sheet has `feat` (ADR-0026 decision 4): the one feat
    /// list, read by `GetHasFeat` and by the talent API's `knows_feat`.
    #[must_use]
    pub fn has_feat(&self, id: EntityId, feat: i32) -> bool {
        self.sheet(id).is_some_and(|s| s.progression.has_feat(feat))
    }

    /// Effect counters.
    #[must_use]
    pub fn effect_stats(&self) -> &EffectStats {
        &self.effects.stats
    }

    /// The effect state to save (ADR-0026 decision 7).
    #[must_use]
    pub fn saved_effects(&self) -> SavedEffects {
        SavedEffects {
            next_id: self.effects.next_id,
            lists: self
                .effects
                .lists
                .iter()
                .filter(|(id, l)| self.entities.contains_key(id) && !l.is_empty())
                .map(|(id, l)| (*id, l.clone()))
                .collect(),
            cursors: self
                .effects
                .cursors
                .iter()
                .map(|(id, c)| (*id, *c))
                .collect(),
            speed_factors: self
                .effects
                .speed_factors
                .iter()
                .filter(|(id, _)| self.entities.contains_key(id))
                .map(|(id, f)| (*id, *f))
                .collect(),
            flights: self
                .effects
                .flights
                .iter()
                .filter(|(id, _)| self.entities.contains_key(id))
                .map(|(id, f)| (*id, *f))
                .collect(),
        }
    }

    /// Puts saved effect state back; lists of entities that do not exist are
    /// skipped and counted (the return value). The handles scripts held are
    /// not restored: an effect gets a new handle when a script asks for it.
    pub fn restore_effects(&mut self, saved: SavedEffects) -> usize {
        let mut skipped = 0;
        self.effects.lists.clear();
        self.effects.cursors.clear();
        self.effects.handles.clear();
        self.effects.owners.clear();
        self.effects.speed_factors.clear();
        let mut highest = saved.next_id;
        for (id, list) in saved.lists {
            if !self.entities.contains_key(&id) {
                skipped += 1;
                continue;
            }
            highest = list.iter().map(|e| e.id).fold(highest, u64::max);
            self.effects.lists.insert(id, list);
        }
        for (id, c) in saved.cursors {
            if self.entities.contains_key(&id) {
                self.effects.cursors.insert(id, c);
            }
        }
        for (id, f) in saved.speed_factors {
            if self.entities.contains_key(&id) {
                self.effects.speed_factors.insert(id, f);
            }
        }
        self.effects.flights.clear();
        for (id, f) in saved.flights {
            if self.entities.contains_key(&id) {
                self.effects.flights.insert(id, f);
            }
        }
        self.effects.next_id = highest;
        skipped
    }

    /// Applies one effect as a script's `ApplyEffectToObject` would (tests
    /// and tools only; content goes through the routine). Returns the id of
    /// the kept effect.
    #[doc(hidden)]
    pub fn test_apply_effect(
        &mut self,
        target: EntityId,
        kind: EffectKind,
        duration: EffectDuration,
        ticks: u64,
        creator: Option<EntityId>,
    ) -> Option<u64> {
        let asked = match duration {
            EffectDuration::Instant => Asked::Instant,
            EffectDuration::Temporary => Asked::Temporary,
            EffectDuration::Permanent => Asked::Permanent,
        };
        let leaf = Leaf {
            kind,
            sub_type: None,
            icon: None,
        };
        self.apply_leaves(target, &[leaf], asked, ticks, creator, -1, None, false)
            .first()
            .copied()
    }

    /// As [`Self::test_apply_effect`], temporary and made by power `spell` (tests and tools
    /// only).
    #[doc(hidden)]
    pub fn test_apply_power_effect(
        &mut self,
        target: EntityId,
        kind: EffectKind,
        ticks: u64,
        spell: i32,
    ) -> Option<u64> {
        let leaf = Leaf {
            kind,
            sub_type: None,
            icon: None,
        };
        self.apply_leaves(
            target,
            &[leaf],
            Asked::Temporary,
            ticks,
            None,
            spell,
            None,
            false,
        )
        .first()
        .copied()
    }

    /// The events made outside a step (by [`Self::test_apply_effect`] and
    /// [`Self::test_remove_effect`]), taken (tests and tools only; a step
    /// clears them).
    #[doc(hidden)]
    pub fn test_take_events(&mut self) -> Vec<CoreEvent> {
        std::mem::take(&mut self.out)
    }

    /// Removes effect `id` of `target` and its link group, as `RemoveEffect`
    /// does (tests and tools only).
    #[doc(hidden)]
    pub fn test_remove_effect(&mut self, target: EntityId, id: u64) -> usize {
        self.remove_effect_group(target, id, EffectEnd::Removed)
    }

    /// `ClearAllEffects` run by `target` (tests and tools only).
    #[doc(hidden)]
    pub fn test_clear_all_effects(&mut self, target: EntityId) -> usize {
        self.clear_effects(target)
    }

    /// The effects a script's `GetFirstEffect`/`GetNextEffect` loop sees
    /// (tests and tools only).
    #[doc(hidden)]
    pub fn test_enumerate_effects(&mut self, target: EntityId) -> Vec<u64> {
        let mut ids = Vec::new();
        let mut h = self.step_effect_cursor(target, true);
        while let Some((_, e)) = self.applied_effect(h) {
            ids.push(e.id);
            h = self.step_effect_cursor(target, false);
        }
        ids
    }

    /// `RemoveEffect(target, h)` with the handle a script's `GetFirstEffect`
    /// loop would hold for effect `id` (tests and tools only).
    #[doc(hidden)]
    pub fn test_remove_effect_by_script(&mut self, target: EntityId, id: u64) {
        let h = self.effect_handle(target, id);
        self.remove_effect_by_handle(target, h);
    }

    fn duration_asked(&self, value: i32) -> Option<Asked> {
        if value == self.script_constant("DURATION_TYPE_INSTANT", 0) {
            Some(Asked::Instant)
        } else if value == self.script_constant("DURATION_TYPE_TEMPORARY", 1) {
            Some(Asked::Temporary)
        } else if value == self.script_constant("DURATION_TYPE_PERMANENT", 2) {
            Some(Asked::Permanent)
        } else {
            None
        }
    }

    /// The lasting visual effects on creatures, placeables and doors (ADR-0026
    /// amendments 15 and 59), in holder then id order, for the snapshot's presentation view.
    #[must_use]
    pub fn kept_visual_views(&self) -> Vec<cotoroid_protocol::KeptVisualView> {
        self.effects
            .lists
            .iter()
            .flat_map(|(entity, list)| {
                list.iter().filter_map(move |e| match e.kind {
                    EffectKind::Visual { vfx } => Some(cotoroid_protocol::KeptVisualView {
                        entity: *entity,
                        effect: vfx,
                        kept: e.id,
                        permanent: e.duration == EffectDuration::Permanent,
                        expires: e.expires.map(cotoroid_protocol::Tick),
                        beam: None,
                    }),
                    // C7: a force shield shows the look its table row names, for as long as it lasts.
                    EffectKind::ForceShield { shield, .. } => {
                        self.shield_visual(shield)
                            .map(|vfx| cotoroid_protocol::KeptVisualView {
                                entity: *entity,
                                effect: vfx,
                                kept: e.id,
                                permanent: e.duration == EffectDuration::Permanent,
                                expires: e.expires.map(cotoroid_protocol::Tick),
                                beam: None,
                            })
                    }
                    EffectKind::Beam {
                        vfx,
                        effector,
                        body_part,
                        miss,
                    } => Some(cotoroid_protocol::KeptVisualView {
                        entity: *entity,
                        effect: vfx,
                        kept: e.id,
                        permanent: e.duration == EffectDuration::Permanent,
                        expires: e.expires.map(cotoroid_protocol::Tick),
                        beam: Some(cotoroid_protocol::KeptBeamView {
                            source: effector,
                            body_part,
                            miss,
                        }),
                    }),
                    _ => None,
                })
            })
            .collect()
    }

    /// The effects on creatures that carry a `SetEffectIcon` icon (C8), in holder then
    /// id order, for the snapshot's presentation view.
    #[must_use]
    pub fn effect_icon_views(&self) -> Vec<cotoroid_protocol::EffectIconView> {
        self.effects
            .lists
            .iter()
            .flat_map(|(entity, list)| {
                list.iter().filter_map(move |e| {
                    e.icon.map(|icon| cotoroid_protocol::EffectIconView {
                        entity: *entity,
                        icon,
                        effect: e.id,
                        permanent: e.duration == EffectDuration::Permanent,
                        expires: e.expires.map(cotoroid_protocol::Tick),
                    })
                })
            })
            .collect()
    }

    /// Whether an `EffectVisualEffect` or `EffectBeam` applied to `target` as
    /// `asked` is kept as an effect: temporary or permanent, on a creature, a
    /// placeable or a door (ADR-0026 amendment 59). Otherwise it is only shown.
    fn keeps_visual(&self, target: EntityId, asked: Asked) -> bool {
        asked != Asked::Instant && self.holds_effects(target)
    }

    /// Whether `id` can hold effects: a creature any kind, a placeable or a
    /// door lasting looks only (ADR-0026 amendment 59).
    pub(crate) fn holds_effects(&self, id: EntityId) -> bool {
        self.sheet(id).is_some()
            || self.entities.get(&id).is_some_and(|e| {
                matches!(
                    e.kind,
                    cotoroid_protocol::EntityKind::Placeable | cotoroid_protocol::EntityKind::Door
                )
            })
    }

    /// [`Self::keeps_visual`] for the duration type a script passed: the
    /// caller of `ApplyEffectToObject` shows the visuals that are not kept
    /// (the effect system shows the kept ones, naming their effect).
    pub(crate) fn keeps_visual_for(&self, target: EntityId, duration_type: i32) -> bool {
        self.duration_asked(duration_type)
            .is_some_and(|asked| self.keeps_visual(target, asked))
    }

    fn count_not_applied(&mut self, reason: &str) {
        bump(&mut self.effects.stats.not_applied, reason);
        let constructor = reason.split(':').next().unwrap_or(reason);
        bump(&mut self.combat.stats.effects_unmodelled, constructor);
    }

    /// `ApplyEffectToObject(nDurationType, eEffect, oTarget, fDuration)`
    /// (see the module docs).
    pub(crate) fn apply_effect_record(
        &mut self,
        duration_type: i32,
        record: Option<EngineHandle>,
        target: Option<EntityId>,
        seconds: f32,
        creator: Option<EntityId>,
    ) {
        let Some(h) = record.filter(|h| *h != EngineHandle::EMPTY) else {
            self.count_not_applied("invalid:no_record");
            return;
        };
        let parsed = kind::parse(self, h);
        for reason in &parsed.refused {
            self.count_not_applied(reason);
        }
        if parsed.leaves.is_empty() {
            return;
        }
        let Some(target) = target else {
            for _ in &parsed.leaves {
                self.count_not_applied("no_target:no_target");
            }
            return;
        };
        let Some(asked) = self.duration_asked(duration_type) else {
            for leaf in &parsed.leaves {
                self.count_not_applied(&format!(
                    "{}:unknown_duration_type",
                    leaf.kind.constructor()
                ));
            }
            return;
        };
        let ticks = crate::script::delay_ticks_of(seconds);
        let source = Some(h.0);
        // The power being processed when the effect was made (ADR-0028),
        // else -1: fixed at creation, so an effect made in an
        // impact script and applied from its `DelayCommand` keeps the power.
        let spell = self.env.structs.spell_of(h);
        // A script's poison is saved against first. An
        // item's poison goes the other way in and has no save.
        let mut poison_refused = false;
        let mut leaves: Vec<_> = parsed
            .leaves
            .into_iter()
            .filter(|l| {
                // One poison at a time: no save, no act.
                if self.already_poisoned(target, &l.kind) {
                    poison_refused = true;
                    return false;
                }
                let saved = self.poison_saved_against(target, &l.kind);
                let immune = matches!(l.kind, EffectKind::Poison { .. })
                    && self.blocked_by_immunity(target, &l.kind);
                poison_refused |= saved || immune;
                !saved
            })
            .collect();
        // (ADR-0026 amendment 22) A link lives and ends
        // as one: a poison that does not take hold (saved against, the
        // target is immune or already poisoned) takes its link partners with it, as its expiry or
        // removal would. Otherwise a power such as one linking a poison with a
        // slow would leave the slow on for good with nothing to end it.
        if parsed.linked && poison_refused && !leaves.is_empty() {
            for l in &leaves {
                self.count_not_applied(&format!("{}:poison_link_refused", l.kind.constructor()));
            }
            leaves.clear();
        }
        let kept = self.apply_leaves(
            target,
            &leaves,
            asked,
            ticks,
            creator,
            spell,
            source,
            parsed.linked,
        );
        // A poison that takes hold acts at once.
        for id in kept {
            let poison = self
                .effects
                .of(target)
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| match e.kind {
                    EffectKind::Poison { poison_type } => Some(poison_type),
                    _ => None,
                });
            if let Some(poison_type) = poison
                && self.poison_row(poison_type).is_some()
            {
                self.poison_act(target, poison_type, creator);
            }
        }
    }

    /// Whether `kind` is a poison and `target` already carries one:
    /// the arriving one is dropped, whoever sent it
    /// and whatever its row, with no save and no act, and the one at work
    /// keeps its own time. Counted.
    pub(crate) fn already_poisoned(&mut self, target: EntityId, kind: &EffectKind) -> bool {
        let refused = matches!(kind, EffectKind::Poison { .. }) && self.is_poisoned(target);
        if refused {
            self.count_not_applied("EffectPoison:already_poisoned");
        }
        refused
    }

    /// Whether `target` shakes off a script's poison on its Fortitude save.
    /// An immune target rolls nothing: the immunity
    /// refuses the effect afterwards. A row without a difficulty has no save.
    pub(crate) fn poison_saved_against(&mut self, target: EntityId, kind: &EffectKind) -> bool {
        let EffectKind::Poison { poison_type } = *kind else {
            return false;
        };
        if self.blocked_by_immunity(target, kind) {
            return false;
        }
        let Some(dc) = self.poison_row(poison_type).and_then(|r| r.dc) else {
            return false;
        };
        let save_type = self.script_constant("SAVING_THROW_TYPE_POISON", 12);
        let saved = matches!(
            self.saving_throw(target, SaveKind::Fortitude, dc, save_type),
            Some(SaveResult::Succeeded | SaveResult::Immune)
        );
        if saved {
            self.count_not_applied("EffectPoison:saved");
        }
        saved
    }

    /// Applies `leaves` to `target` (one link group when `linked`). Returns
    /// the ids of the effects kept.
    #[allow(clippy::too_many_arguments)]
    fn apply_leaves(
        &mut self,
        target: EntityId,
        leaves: &[Leaf],
        asked: Asked,
        ticks: u64,
        creator: Option<EntityId>,
        spell_id: i32,
        source: Option<u64>,
        linked: bool,
    ) -> Vec<u64> {
        let mut kept = Vec::new();
        let mut group: Option<u64> = None;
        for leaf in leaves {
            let constructor = leaf.kind.constructor();
            if self.already_poisoned(target, &leaf.kind) {
                continue;
            }
            // A look is kept only as a lasting effect on a creature, a
            // placeable or a door; otherwise it is presentation only (the
            // caller shows it) and counted as before.
            let is_look = matches!(
                leaf.kind,
                EffectKind::Visual { .. } | EffectKind::Beam { .. }
            );
            if is_look && !self.keeps_visual(target, asked) {
                self.count_not_applied(&format!("{constructor}:presentation"));
                continue;
            }
            if let EffectKind::Beam { effector, .. } = leaf.kind
                && !self.contains(effector)
            {
                // A beam from nothing shows nothing; counted like the unkept case.
                self.presentation.stats.bump("beam_no_effector");
                self.count_not_applied(&format!("{constructor}:no_effector"));
                continue;
            }
            // Every other kind acts on a creature.
            if !is_look && self.sheet(target).is_none() {
                self.count_not_applied(&format!("{constructor}:no_sheet"));
                continue;
            }
            if self.blocked_by_immunity(target, &leaf.kind) {
                self.count_not_applied(&format!("{constructor}:immune"));
                continue;
            }
            if leaf.kind.is_instant() {
                if asked != Asked::Instant {
                    self.effects.stats.instant_with_duration += 1;
                }
                self.act_instant(target, leaf.kind, creator, spell_id);
                continue;
            }
            let duration = match asked {
                // A push applied as instant throws its target and is not kept.
                Asked::Instant if leaf.kind.is_push() => {
                    self.act_instant(target, leaf.kind, creator, spell_id);
                    continue;
                }
                Asked::Instant => {
                    self.count_not_applied(&format!("{constructor}:lasting_as_instant"));
                    continue;
                }
                Asked::Temporary => EffectDuration::Temporary,
                Asked::Permanent => EffectDuration::Permanent,
            };
            let Some(kind) = self.prepare_lasting(target, leaf.kind) else {
                continue;
            };
            // Force shields do not stack: a new one removes
            // any the target holds (with their links).
            if matches!(kind, EffectKind::ForceShield { .. }) {
                let old: Vec<u64> = self
                    .effects
                    .of(target)
                    .iter()
                    .filter(|e| matches!(e.kind, EffectKind::ForceShield { .. }))
                    .map(|e| e.id)
                    .collect();
                for id in old {
                    if self.remove_effect_group(target, id, EffectEnd::Removed) > 0 {
                        bump(&mut self.effects.stats.remaining, "force_shield:replaced");
                    }
                }
            }
            // A poison lasts what its table row says.
            let (duration, ticks) = match kind {
                EffectKind::Poison { poison_type } => {
                    self.poison_row(poison_type).map_or((duration, ticks), |r| {
                        (EffectDuration::Temporary, r.total_ticks())
                    })
                }
                _ => (duration, ticks),
            };

            let sub_type = leaf
                .sub_type
                .unwrap_or_else(|| self.script_constant("SUBTYPE_MAGICAL", 8));
            let now = self.tick().0;
            self.effects.next_id = self.effects.next_id.saturating_add(1);
            let id = self.effects.next_id;
            if linked && group.is_none() {
                group = Some(id);
            }
            let expires =
                (duration == EffectDuration::Temporary).then(|| now.saturating_add(ticks));
            let effect = Effect {
                id,
                kind,
                creator,
                spell_id,
                duration,
                expires,
                sub_type,
                link: if linked { group } else { None },
                source,
                applied: now,
                icon: leaf.icon,
            };
            // A confusion shows a posture too.
            let shows_pose = kind.held_state().is_some() || matches!(kind, EffectKind::Confused);
            let pose_before = shows_pose.then(|| self.held_pose(target)).flatten();
            // A Constitution change moves the current hit
            // points with the maximum.
            let max_before = self.constitution_watch(target, &kind);
            // What the movement rate factor was.
            let speed = self.effects.speed_watch(target, &kind);
            self.effects.lists.entry(target).or_default().push(effect);
            self.note_applied(target, id, kind, creator, spell_id, duration, expires);
            self.constitution_followed(target, max_before);
            if let Some(watch) = speed {
                self.effects.speed_applied(target, kind, watch);
            }
            if matches!(kind, EffectKind::Entangle) {
                // An entangle stops what the creature is
                // doing when it lands; a round or cast in progress finishes.
                self.clear_actions_keeping_committed(
                    cotoroid_protocol::ScriptObject::Entity(target),
                    false,
                    "entangle",
                );
            }
            if let EffectKind::Visual { vfx } = kind {
                // Its look follows its `EffectApplied` and names it.
                let permanent = duration == EffectDuration::Permanent;
                let look_ticks = if permanent { 0 } else { ticks };
                let cause = self.visual_cause(creator);
                self.visual_effect_on(vfx, target, permanent, look_ticks, Some(id), cause);
            }
            if let EffectKind::ForceShield { shield, .. } = kind {
                // C7: the shield's table row names its look (no script adds one: the
                // five K1CP scripts that build a shield build no visual effect).
                if let Some(vfx) = self.shield_visual(shield) {
                    let permanent = duration == EffectDuration::Permanent;
                    let look_ticks = if permanent { 0 } else { ticks };
                    let cause = self.visual_cause(creator);
                    self.visual_effect_on(vfx, target, permanent, look_ticks, Some(id), cause);
                }
            }
            if let EffectKind::Beam {
                vfx,
                effector,
                body_part,
                miss,
            } = kind
            {
                // C4: the beam is drawn from its effector for as long as this effect lasts.
                let permanent = duration == EffectDuration::Permanent;
                let look_ticks = if permanent { 0 } else { ticks };
                self.beam_on(
                    vfx,
                    effector,
                    target,
                    body_part,
                    miss,
                    permanent,
                    look_ticks,
                    Some(id),
                    self.visual_cause(creator),
                );
            }
            if shows_pose {
                self.note_pose_change(target, pose_before);
            }
            if kind.is_push() {
                // The push moves its target when it arrives.
                bump(&mut self.effects.stats.remaining, kind.constructor());
                self.push_effect(target, kind, creator);
            }
            kept.push(id);
        }
        kept
    }

    #[allow(clippy::too_many_arguments)]
    fn note_applied(
        &mut self,
        target: EntityId,
        id: u64,
        kind: EffectKind,
        creator: Option<EntityId>,
        spell: i32,
        duration: EffectDuration,
        expires: Option<u64>,
    ) {
        let tick = self.tick();
        bump(&mut self.effects.stats.applied, kind.constructor());
        bump(
            &mut self.effects.stats.applied_by_duration,
            match duration {
                EffectDuration::Instant => "instant",
                EffectDuration::Temporary => "temporary",
                EffectDuration::Permanent => "permanent",
            },
        );
        bump(&mut self.combat.stats.effects_applied, kind.constructor());
        if spell >= 0 {
            self.note_impact_effect(kind.constructor());
        }
        self.out.push(CoreEvent::EffectApplied {
            tick,
            target,
            effect: id,
            kind: kind.tag(),
            values: kind.values(),
            creator,
            spell,
            duration,
            expires: expires.map(Tick),
        });
    }

    /// Checks and prepares a lasting kind before it is kept: temporary
    /// points are added to the sheet; `None` (counted) when it cannot apply.
    fn prepare_lasting(&mut self, target: EntityId, kind: EffectKind) -> Option<EffectKind> {
        let constructor = kind.constructor();
        match kind {
            EffectKind::TemporaryHitPoints { amount, .. } => {
                if amount <= 0 {
                    self.count_not_applied(&format!("{constructor}:no_points"));
                    return None;
                }
                if self.is_dead(target) {
                    self.count_not_applied(&format!("{constructor}:dead"));
                    return None;
                }
                let s = self.sheet_mut(target)?;
                s.hit_points = s.hit_points.saturating_add(amount);
                Some(EffectKind::TemporaryHitPoints {
                    amount,
                    remaining: amount,
                })
            }
            EffectKind::TemporaryForcePoints { amount, .. } => {
                if amount <= 0 {
                    self.count_not_applied(&format!("{constructor}:no_points"));
                    return None;
                }
                let s = self.sheet_mut(target)?;
                s.force_points = s.force_points.saturating_add(amount);
                Some(EffectKind::TemporaryForcePoints {
                    amount,
                    remaining: amount,
                })
            }
            // (provisional) A level the table does not have (0 to 2)
            // is refused and counted: no share can be named for it.
            EffectKind::ForceBody { level } if kind::force_body_percent(level).is_none() => {
                self.count_not_applied(&format!("{constructor}:level_out_of_range"));
                None
            }
            EffectKind::ForceShield { .. } => self.prepare_shield(kind),
            EffectKind::SpeedDecrease { percent } if percent >= 100 => {
                // The declaration: "if a number >= 100 is supplied then the
                // effect is deleted".
                self.count_not_applied(&format!("{constructor}:deleted_by_value"));
                None
            }
            EffectKind::SpeedDecrease { .. } if self.sheet(target).is_some_and(|s| s.plot) => {
                // A plot-protected creature refuses it.
                self.count_not_applied(&format!("{constructor}:plot"));
                None
            }
            EffectKind::DamageIncrease { bonus: b, .. }
            | EffectKind::DamageDecrease { penalty: b, .. } => {
                if crate::derived::flat_damage_bonus(self, b).is_none() {
                    self.effects.stats.damage_bonus_dice += 1;
                }
                Some(kind)
            }
            _ => Some(kind),
        }
    }

    /// An instant kind acts on `target`.
    fn act_instant(
        &mut self,
        target: EntityId,
        kind: EffectKind,
        creator: Option<EntityId>,
        spell: i32,
    ) {
        // A chained throw keeps the extras that qualify.
        let kind = match kind {
            EffectKind::LightsaberThrow { targets, advanced } => EffectKind::LightsaberThrow {
                targets: self.chained_throw_targets(target, targets),
                advanced,
            },
            k => k,
        };
        self.effects.next_id = self.effects.next_id.saturating_add(1);
        let id = self.effects.next_id;
        self.note_applied(
            target,
            id,
            kind,
            creator,
            spell,
            EffectDuration::Instant,
            None,
        );
        match kind {
            EffectKind::Heal { amount } => {
                if self.is_dead(target) {
                    self.effects.stats.heal_on_dead += 1;
                    return;
                }
                let max = self.derived(target).map_or(0, |d| d.max_hit_points);
                if let Some(s) = self.sheet_mut(target)
                    && s.hit_points < max
                {
                    s.hit_points = s.hit_points.saturating_add(amount.max(0)).min(max);
                }
            }
            EffectKind::Resurrection => {
                if !self.is_dead(target) {
                    self.effects.stats.resurrect_living += 1;
                    return;
                }
                // One hit point (the NWN rule; no reference gives
                // K1's).
                if let Some(s) = self.sheet_mut(target) {
                    s.hit_points = 1;
                }
                // Beneficial effects and cutscene states are kept across
                // death: a creature that rises under a kept state
                // effect shows its pose again.
                if let Some(cue) = self.held_pose_cue(target) {
                    self.out.push(cue);
                }
            }
            EffectKind::Damage {
                amount,
                damage_type,
                power,
            } => {
                self.apply_damage_powered(
                    target,
                    creator,
                    amount,
                    damage_type,
                    power,
                    DamageCause::Effect,
                );
            }
            EffectKind::Death => {
                self.apply_death_effect(target, creator);
            }
            EffectKind::HealForcePoints { amount } => {
                let max = self.max_force(target);
                if let Some(s) = self.sheet_mut(target)
                    && s.force_points < max
                {
                    s.force_points = s.force_points.saturating_add(amount.max(0)).min(max);
                }
            }
            EffectKind::DamageForcePoints { amount } => {
                if let Some(s) = self.sheet_mut(target) {
                    s.force_points = s.force_points.saturating_sub(amount.max(0)).max(0);
                }
            }
            // Cues, a push applied as instant, body fuel.
            _ => self.act_remaining(target, kind, creator),
        }
    }

    /// Removes effect `id` of `target` and every effect of its link group,
    /// in id order. Returns how many left.
    pub(crate) fn remove_effect_group(
        &mut self,
        target: EntityId,
        id: u64,
        reason: EffectEnd,
    ) -> usize {
        let pose = self.held_pose(target);
        let n = self.remove_group_quietly(target, id, reason);
        self.note_pose_change(target, pose);
        n
    }

    /// Removes effect `id` of `target` alone, leaving the rest of its link
    /// group (spent temporary Force points).
    pub(crate) fn remove_effect_alone(&mut self, target: EntityId, id: u64, reason: EffectEnd) {
        let pose = self.held_pose(target);
        self.remove_one(target, id, reason);
        self.note_pose_change(target, pose);
    }

    /// [`Self::remove_effect_group`] without the pose cue (the caller notes
    /// the pose once for everything it removes).
    fn remove_group_quietly(&mut self, target: EntityId, id: u64, reason: EffectEnd) -> usize {
        let Some(list) = self.effects.lists.get(&target) else {
            return 0;
        };
        let Some(link) = list.iter().find(|e| e.id == id).map(|e| e.link) else {
            return 0;
        };
        let ids: Vec<u64> = list
            .iter()
            .filter(|e| e.id == id || (link.is_some() && e.link == link))
            .map(|e| e.id)
            .collect();
        for one in &ids {
            self.remove_one(target, *one, reason);
        }
        ids.len()
    }

    fn remove_one(&mut self, target: EntityId, id: u64, reason: EffectEnd) {
        let key = match reason {
            EffectEnd::Expired => "expired",
            EffectEnd::Removed => "removed",
            EffectEnd::Cleared => "cleared",
            EffectEnd::Depleted => "depleted",
            _ => "other",
        };
        self.remove_one_counted(target, id, reason, key);
    }

    /// [`Self::remove_one`], counted under `key` in the removal counters.
    fn remove_one_counted(&mut self, target: EntityId, id: u64, reason: EffectEnd, key: &str) {
        let max_before = self
            .effects
            .of(target)
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| self.constitution_watch(target, &e.kind));
        let speed = self
            .effects
            .of(target)
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| self.effects.speed_watch(target, &e.kind));
        let Some(list) = self.effects.lists.get_mut(&target) else {
            return;
        };
        let Some(index) = list.iter().position(|e| e.id == id) else {
            return;
        };
        let effect = list.remove(index);
        if list.is_empty() {
            self.effects.lists.remove(&target);
        }
        if let Some(watch) = speed {
            self.effects.speed_left(target, effect.kind, watch);
        }
        match effect.kind {
            EffectKind::TemporaryHitPoints { remaining, .. } if remaining > 0 => {
                if let Some(s) = self.sheet_mut(target) {
                    let floor = if s.hit_points > 0 { 1 } else { 0 };
                    s.hit_points = s.hit_points.saturating_sub(remaining).max(floor);
                }
            }
            EffectKind::TemporaryForcePoints { remaining, .. } if remaining > 0 => {
                if let Some(s) = self.sheet_mut(target) {
                    s.force_points = s.force_points.saturating_sub(remaining).max(0);
                }
            }
            _ => {}
        }
        bump(&mut self.effects.stats.removed, key);
        let tick = self.tick();
        self.out.push(CoreEvent::EffectRemoved {
            tick,
            target,
            effect: id,
            kind: effect.kind.tag(),
            reason,
        });
        self.constitution_followed(target, max_before);
    }

    /// The maximum hit points of `target` before an effect
    /// of `kind` arrives or leaves, when that effect changes the Constitution
    /// (`None` for any other).
    fn constitution_watch(&self, target: EntityId, kind: &EffectKind) -> Option<i32> {
        let con = self.script_constant("ABILITY_CONSTITUTION", 2);
        match kind {
            EffectKind::AbilityIncrease { ability, .. }
            | EffectKind::AbilityDecrease { ability, .. }
                if *ability == con =>
            {
                self.derived(target).map(|d| d.max_hit_points)
            }
            _ => None,
        }
    }

    /// Moves the current hit points of `target` by the
    /// change of its maximum since `before` ([`Self::constitution_watch`]).
    fn constitution_followed(&mut self, target: EntityId, before: Option<i32>) {
        let Some(before) = before else {
            return;
        };
        let Some(after) = self.derived(target).map(|d| d.max_hit_points) else {
            return;
        };
        self.shift_hit_points(target, after.saturating_sub(before));
    }

    /// The ids of the effects `target`'s worn items give (ADR-0026
    /// amendment 38): they last while the item is worn, and only taking the
    /// item off removes them.
    pub(crate) fn worn_item_effects(&self, target: EntityId) -> BTreeSet<u64> {
        self.items
            .granted
            .values()
            .filter(|g| g.owner == target)
            .flat_map(|g| g.effects.iter().copied())
            .collect()
    }

    /// Counts `n` removals refused because the effects are a worn item's.
    pub(crate) fn count_worn_kept(&mut self, n: usize) {
        if n > 0 {
            *self
                .effects
                .stats
                .removed
                .entry("refused:worn_item".to_owned())
                .or_insert(0) += n as u64;
        }
    }

    /// Removes every effect of `target` (`ClearAllEffects`) but those its
    /// worn items give (ADR-0026 amendment 38).
    pub(crate) fn clear_effects(&mut self, target: EntityId) -> usize {
        let pose = self.held_pose(target);
        let worn = self.worn_item_effects(target);
        let ids: Vec<u64> = self
            .effects
            .of(target)
            .iter()
            .map(|e| e.id)
            .filter(|id| !worn.contains(id))
            .collect();
        self.count_worn_kept(worn.len());
        for id in &ids {
            self.remove_one(target, *id, EffectEnd::Cleared);
        }
        self.note_pose_change(target, pose);
        ids.len()
    }

    /// A surrender's or a party removal's bulk clear (ADR-0012 amendment 41):
    /// every ordinary effect of `target` goes, those its worn items give and
    /// the cutscene states stay (a disguise and beams go: they outlive only
    /// death, ADR-0026 amendment 51), and with `spare_creator` those that creature
    /// applied (the retain-buffs form spares the surrenderer's own). Returns
    /// how many.
    pub(crate) fn clear_ordinary_effects(
        &mut self,
        target: EntityId,
        spare_creator: Option<EntityId>,
    ) -> usize {
        let pose = self.held_pose(target);
        let worn = self.worn_item_effects(target);
        let ids: Vec<u64> = self
            .effects
            .of(target)
            .iter()
            .filter(|e| {
                !e.kind.is_cutscene_state()
                    && !worn.contains(&e.id)
                    && !(spare_creator.is_some() && e.creator == spare_creator)
            })
            .map(|e| e.id)
            .collect();
        for id in &ids {
            self.remove_one(target, *id, EffectEnd::Cleared);
        }
        self.note_pose_change(target, pose);
        ids.len()
    }

    /// Ends the effects death ends ([`World::ends_at_death`])
    /// on `target`, reported as `Cleared` and counted as `death` in the removal
    /// counters (a key, not a field: a new field would change the save bytes);
    /// returns how many. What worn items give stays (ADR-0026 amendment 38).
    pub(crate) fn clear_effects_at_death(&mut self, target: EntityId) -> usize {
        let worn = self.worn_item_effects(target);
        let ids: Vec<u64> = self
            .effects
            .of(target)
            .iter()
            .filter(|e| self.ends_at_death(&e.kind) && !worn.contains(&e.id))
            .map(|e| e.id)
            .collect();
        for id in &ids {
            self.remove_one_counted(target, *id, EffectEnd::Cleared, "death");
        }
        ids.len()
    }

    /// The expiry phase (see the module docs): first in the tick.
    pub(crate) fn effects_phase(&mut self) {
        if self.effects.lists.is_empty() {
            return;
        }
        let gone: Vec<EntityId> = self
            .effects
            .lists
            .keys()
            .filter(|id| !self.entities.contains_key(id))
            .copied()
            .collect();
        for id in gone {
            self.effects.lists.remove(&id);
            self.effects.cursors.remove(&id);
            self.effects.speed_factors.remove(&id);
        }
        let now = self.tick().0;
        let due: Vec<(EntityId, u64)> = self
            .effects
            .lists
            .iter()
            .flat_map(|(owner, list)| {
                list.iter()
                    .filter(|e| e.expires.is_some_and(|t| t <= now))
                    .map(|e| (*owner, e.id))
            })
            .collect();
        // `due` is in handle order: the pose of a creature is noted once for
        // everything that leaves it in this tick.
        let mut pose: Option<(EntityId, Option<&'static str>)> = None;
        for (owner, id) in due {
            if pose.is_none_or(|(who, _)| who != owner) {
                if let Some((who, before)) = pose {
                    self.note_pose_change(who, before);
                }
                pose = Some((owner, self.held_pose(owner)));
            }
            // An earlier removal of its link group may have taken it.
            self.remove_group_quietly(owner, id, EffectEnd::Expired);
        }
        if let Some((who, before)) = pose {
            self.note_pose_change(who, before);
        }
        self.effect_ticks();
    }

    /// Damage of `amount` hit points was applied to `target`: its temporary
    /// hit points are spent first (in effect order); a spent effect leaves.
    pub(crate) fn spend_temporary_hit_points(&mut self, target: EntityId, amount: i32) {
        if amount <= 0 {
            return;
        }
        let Some(list) = self.effects.lists.get_mut(&target) else {
            return;
        };
        let mut left = amount;
        let mut spent = Vec::new();
        for e in list.iter_mut() {
            if left <= 0 {
                break;
            }
            if let EffectKind::TemporaryHitPoints { remaining, .. } = &mut e.kind
                && *remaining > 0
            {
                let take = (*remaining).min(left);
                *remaining -= take;
                left -= take;
                if *remaining == 0 {
                    spent.push(e.id);
                }
            }
        }
        for id in spent {
            self.remove_effect_group(target, id, EffectEnd::Depleted);
        }
    }

    /// The handle scripts see for effect `id` of `target` (one per effect,
    /// made on first use; `EMPTY` when the structure store is full).
    pub(crate) fn effect_handle(&mut self, target: EntityId, id: u64) -> EngineHandle {
        if let Some(h) = self.effects.handles.get(&(target, id)) {
            return *h;
        }
        let Some((kind, spell)) = self
            .effects
            .of(target)
            .iter()
            .find(|e| e.id == id)
            .map(|e| (e.kind, e.spell_id))
        else {
            return EngineHandle::EMPTY;
        };
        let record = StructRecord {
            ty: EngineType::Effect,
            constructor: kind.constructor().to_owned(),
            args: kind.values().into_iter().map(HostValue::Int).collect(),
        };
        // The handle of an applied effect keeps that effect's spell id.
        match self.env.structs.create_with_spell(record, spell) {
            Some(h) => {
                self.effects.handles.insert((target, id), h);
                self.effects.owners.insert(h, (target, id));
                h
            }
            None => {
                self.effects.stats.handles_unavailable += 1;
                EngineHandle::EMPTY
            }
        }
    }

    /// The applied effect behind a handle, if it is still on its creature.
    #[must_use]
    pub(crate) fn applied_effect(&self, h: EngineHandle) -> Option<(EntityId, &Effect)> {
        let (owner, id) = *self.effects.owners.get(&h)?;
        self.effects
            .of(owner)
            .iter()
            .find(|e| e.id == id)
            .map(|e| (owner, e))
    }

    /// `GetFirstEffect` / `GetNextEffect`: the next effect of `target` after
    /// the last one returned (`first` starts over). The cursor is the position
    /// in the list of the effect last returned:
    /// removing an effect shifts the later ones down, so after removing the
    /// effect just returned the next call gives the one after the one that
    /// moved into its place (the adjacent effect is passed over).
    pub(crate) fn step_effect_cursor(&mut self, target: EntityId, first: bool) -> EngineHandle {
        let at = if first {
            Some(0)
        } else {
            match self.effects.cursors.get(&target) {
                Some(c) => usize::try_from(*c).ok().and_then(|c| c.checked_add(1)),
                None => return EngineHandle::EMPTY,
            }
        };
        // What a worn item gives is never answered.
        let worn = self.worn_item_effects(target);
        let next = at.and_then(|at| {
            let mut rest = self.effects.of(target).iter().enumerate().skip(at);
            rest.find(|(_, e)| !worn.contains(&e.id))
                .map(|(at, e)| (at, e.id))
        });
        match next {
            Some((at, id)) => {
                self.effects
                    .cursors
                    .insert(target, u64::try_from(at).unwrap_or(u64::MAX));
                self.effect_handle(target, id)
            }
            None => {
                self.effects.cursors.insert(target, u64::MAX);
                EngineHandle::EMPTY
            }
        }
    }

    /// `RemoveEffect(oCreature, eEffect)`: the effect behind the handle (and
    /// its link group), or every effect of `target` applied from that handle.
    /// An effect a worn item gives is not removed (ADR-0026 amendment 38,
    /// provisional).
    pub(crate) fn remove_effect_by_handle(&mut self, target: EntityId, h: EngineHandle) {
        if let Some((owner, e)) = self.applied_effect(h)
            && owner == target
        {
            let id = e.id;
            if self.worn_item_effects(target).contains(&id) {
                self.count_worn_kept(1);
                return;
            }
            self.remove_effect_group(target, id, EffectEnd::Removed);
            return;
        }
        let ids: Vec<u64> = self
            .effects
            .of(target)
            .iter()
            .filter(|e| e.source == Some(h.0))
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            self.effects.stats.remove_unmatched += 1;
            return;
        }
        for id in ids {
            self.remove_effect_group(target, id, EffectEnd::Removed);
        }
    }
}

/// A module transition (ADR-0023): the world entered keeps its own effects,
/// their expiry ticks kept on the run's clock when it is a module restored
/// (shifted by the time away when it is loaded fresh), and the player's effects travel with the player.
pub(crate) fn carry_over(new: &mut World, old: &mut World, delta: u64, returning: bool) {
    // A kept module's timed effects keep their deadline on the run's clock:
    // one that ran out while the player was away ends
    // on the first pass back, one still to run ends when it was due. A module
    // loaded fresh has no time away to count: its own are shifted.
    if !returning {
        for list in new.effects.lists.values_mut() {
            for e in list.iter_mut() {
                if let Some(t) = e.expires.as_mut() {
                    *t = t.saturating_add(delta);
                }
            }
        }
    }
    new.effects.next_id = new.effects.next_id.max(old.effects.next_id);
    new.effects.stats = std::mem::take(&mut old.effects.stats);
    if let (Some(p_new), Some(p_old)) = (new.player(), old.player()) {
        new.effects.cursors.remove(&p_new);
        new.effects.speed_factors.remove(&p_new);
        if let Some(f) = old.effects.speed_factors.remove(&p_old) {
            new.effects.speed_factors.insert(p_new, f);
        }
        match old.effects.lists.remove(&p_old) {
            Some(mut list) => {
                // With what is linked to it, as when it ends.
                if old.game.traits().player_poison_ends_on_travel {
                    let is_poison = |e: &Effect| matches!(e.kind, EffectKind::Poison { .. });
                    let links: BTreeSet<_> = list
                        .iter()
                        .filter(|e| is_poison(e))
                        .filter_map(|e| e.link)
                        .collect();
                    list.retain(|e| !is_poison(e) && e.link.is_none_or(|l| !links.contains(&l)));
                }
                new.effects.lists.insert(p_new, list);
            }
            None => {
                new.effects.lists.remove(&p_new);
            }
        }
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;

    fn with(kinds: &[EffectKind]) -> (EffectWorld, EntityId) {
        let id = EntityId::new(1, 0);
        let mut w = EffectWorld::default();
        let list = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| Effect {
                id: i as u64 + 1,
                kind: *kind,
                creator: None,
                spell_id: -1,
                duration: EffectDuration::Permanent,
                expires: None,
                sub_type: 0,
                link: None,
                source: None,
                applied: 0,
                icon: None,
            })
            .collect();
        w.lists.insert(id, list);
        (w, id)
    }

    fn up(percent: i32) -> EffectKind {
        EffectKind::SpeedIncrease { percent }
    }

    fn down(percent: i32) -> EffectKind {
        EffectKind::SpeedDecrease { percent }
    }

    #[test]
    fn haste_slow_and_entangle_change_the_speed() {
        let (w, id) = with(&[EffectKind::Haste]);
        assert_eq!(w.speed_percent(id), 150);
        let (w, id) = with(&[EffectKind::Slow]);
        assert_eq!(w.speed_percent(id), 50);
        let (w, id) = with(&[EffectKind::Haste, EffectKind::Slow]);
        assert_eq!(w.speed_percent(id), 100);
        let (w, id) = with(&[EffectKind::Entangle]);
        assert!(w.entangled(id));
        assert_eq!(w.scaled_run_speed(id, 90), 0);
        assert_eq!(w.scaled_walk_speed(id, 28), 0);
        assert!(!EffectWorld::default().entangled(id));
    }

    #[test]
    fn a_run_is_at_least_one_metre_a_second_while_a_creature_can_move() {
        // 75 mm per tick = 4.5 m/s; at 1/8 it would be 9 mm, under the floor.
        let (w, id) = with(&[down(99)]);
        assert_eq!(w.scaled_run_speed(id, 75), RUN_FLOOR_MM_PER_TICK);
        assert_eq!(RUN_FLOOR_MM_PER_TICK, 17, "1 m/s at 60 Hz rounded");
        // Above the floor the multiplier is plain.
        let (w, id) = with(&[down(50)]);
        assert_eq!(w.scaled_run_speed(id, 90), 45);
        // Capped at one and a half times.
        let (w, id) = with(&[up(400)]);
        assert_eq!(w.scaled_run_speed(id, 90), 135);
        // No effects: unchanged; an immobile creature stays immobile.
        let none = EffectWorld::default();
        assert_eq!(none.scaled_run_speed(id, 90), 90);
        assert_eq!(none.scaled_run_speed(id, 0), 0);
        assert_eq!(w.scaled_run_speed(id, 0), 0);
    }

    #[test]
    fn a_walk_has_no_floor_and_is_zero_at_a_tenth_of_a_metre_a_second() {
        // 28 mm per tick (1.68 m/s) at 1/8: 3 mm per tick = 0.18 m/s, moves.
        let (w, id) = with(&[down(99)]);
        assert_eq!(w.scaled_walk_speed(id, 28), 3);
        // A walk of 12 mm per tick (0.72 m/s) at 1/8 is 0.09 m/s: zero.
        assert_eq!(w.scaled_walk_speed(id, 12), 0);
        // At the cutoff (100 mm/s, 5/3 mm per tick) and under it the walk is
        // zero; over it, whole millimetres per tick are kept.
        let none = EffectWorld::default();
        assert_eq!(none.scaled_walk_speed(id, 1), 0, "60 mm/s");
        assert_eq!(none.scaled_walk_speed(id, 2), 2, "120 mm/s");
        let (w, id) = with(&[up(50)]);
        assert_eq!(w.scaled_walk_speed(id, 1), 0, "1.5 mm per tick is 90 mm/s");
        assert_eq!(w.scaled_walk_speed(id, 2), 3);
    }
}
