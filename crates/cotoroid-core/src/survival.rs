// SPDX-License-Identifier: GPL-3.0-or-later

//! Survival (ADR-0027 amendment 8, `specs/party.md` section 15,
//! `specs/powers.md` section 11, `specs/creature.md` section 10): a downed party member, the party down, regeneration over
//! time and resting.
//!
//! # A downed member
//!
//! A party member at 0 hit points is **dead** exactly as any creature is
//! (`Died`, `OnDeath`, `GetIsDead`; its body is never faded, ADR-0025
//! amendment 6). There is no separate unconscious state: the original's
//! companions lie down and get up again, and a dead member that is raised
//! looks the same on the wire as one that never fell. Two rules follow:
//!
//! * **Revival after the fight** ([`World::revival_step`]): while the play
//!   context is the world, at least one member is alive and no living member
//!   is in combat and no hostile is in sight, every dead member gets up with [`REVIVE_HIT_POINTS`]
//!   (`Revived`). Nothing is saved for this: it reads the sheets and the
//!   combat window, so a downed companion restored from a save gets up the
//!   same way as in the run that was not interrupted.
//!   A hostile is in sight when a living one sees a party member or is seen
//!   by one ([`World::party_sees_hostile`]), or when a living creature outside
//!   the party is in combat with a party member, a dead one included
//!   A dead hostile never blocks, and a stale record ends with the
//!   combat window.
//! * **The party down** ([`World::party_down`]): when every member is dead
//!   the game is over. `PartyDown` is sent once and nobody gets up.
//!
//! The player character dying runs the module's `Mod_OnPlrDeath` hook with
//! `GetLastPlayerDied` set ([`World::last_player_died`]); a companion dying
//! does not.
//!
//! # Regeneration
//!
//! `regeneration.2da` has two rows (0 in combat, 1 out of combat) and the
//! columns `healthregen` and `forceregen`. Every [`REGEN_INTERVAL_TICKS`]
//! (a tick that is a multiple of the interval, so that nothing needs saving)
//! each living creature with hit-point data gains the row's amounts, whole
//! points (fractions round to the nearest). The table gives 0.0 hit points
//! in both rows (no innate hit-point recovery) and 1.0 Force point
//! out of combat only. The interval is **provisional**: KotOR.js
//! uses 6 s with no source.
//!
//! # Timed hit-point recovery of the second table shape (provisional)
//!
//! KotOR II's `regeneration.2da` has one `value` column keyed by row label
//! (`timeperhp`, `outofcombathpbase`, `incombathpbase`, `conmodbonus`,
//! `skillrankbonus` (read but not used), and the Force rows `fpregentime`, `outofcombatfpbase`,
//! `incombatfpbase`, `wismodbonus`, `roomforcebonus`). The shape is told
//! by its columns, not by the game: a table with a `healthregen` or
//! `forceregen` column is read as above, one with a `value` column and a
//! `timeperhp` row as this. Every `timeperhp` seconds of simulated time (a
//! tick that is a multiple of `timeperhp x 60`) each living party member with
//! positive hit points and no temporary hit points (area
//! creatures and dismissed companions do not recover; the same check admits
//! the Force rule below) gains `base + conmodbonus x (effective Constitution
//! modifier)` hit points (Treat Injury ranks add nothing), `base`
//! being `outofcombathpbase` or, in combat ([`World::in_combat`]),
//! `incombathpbase`. The Constitution term is added in both states, so
//! with KotOR II's `incombathpbase` 0.0 a fight returns `0.3 x modifier` a
//! step; the Regenerate Vitality Points feat adds half a point a step; a negative sum gives nothing (open). The sum is kept in thousandths of a point (integers
//! only, never below 0) and added to a per-creature remainder
//! (`SurvivalState::hp_regen`, saved while non-empty); every 1000 is one
//! whole point, credited up to the maximum. A full creature, a dead one
//! clears its remainder. `DisableHealthRegen(nDisable)` sets a saved flag
//! (`SurvivalState::health_regen_disabled`) that stops all table hit-point
//! recovery while set (a nonzero value suppresses the update;
//! the original's party table saves it as `PT_DISABLEREGEN`, absent = 0; no
//! KotOR II save reader exists yet to map it). The Force rows are read too: with a positive `fpregentime`, a
//! living party member gains `maximum x base / fpregentime` Force points a
//! second, `base` being `outofcombatfpbase` or, in combat, `incombatfpbase`
//! (so Force returns in a fight too, at a tenth with the shipped values); the
//! fraction is kept per member as below, and `DisableHealthRegen` does not
//! stop it. The Regenerate Force Points feat adds 0.25 to the multiplier, in
//! combat too and before the room's rating. Wisdom adds nothing (`wismodbonus` is 0 and it does not
//! alter the multiplier). The room Force rating (the ARE `Rooms`
//! entry's `ForceRating` for the layout room under the member) scales the
//! multiplier by `1 + rating / 100` at alignment 60 or above and by
//! `1 - rating / 100` at 40 or below ([`room_force_multiplier`]). Whether the
//! bonuses apply in combat and the first step are open; the skill term, the
//! elapsed-time scaling (the fixed step equals it at `timeperhp`) and the disable
//! flag are settled. Force regeneration, creature eligibility and the first update after a
//! load stay open.
//!
//! # Base Force-point recovery (base rule)
//!
//! Without KotOR II's Force rows, a living party member with a positive maximum Force points, out of combat
//! ([`World::in_combat`], open), recovers 1 % of its maximum plus its
//! temporary Force points a second of simulated time. Each
//! tick adds that sum to a per-member accumulator (integers only); every
//! [`FORCE_REGEN_UNIT`] (6000) of it is one whole point, credited up to the
//! maximum plus the temporary points (the sheet's current points hold
//! both), and the remainder is kept across ticks and saved
//! (`SurvivalState::force_regen`). The research's in-combat floor of
//! 0.0001 points a second is not modelled. Combat pauses the accumulator
//! without clearing it; death, leaving the party or a full pool clears it.
//! The `forceregen` column of `regeneration.2da` does **not** scale this rate:
//! it still drives creatures outside the party, and a party member takes
//! the base rule only, so the two never add up. Hit points have no recovery.
//!
//! # Resting
//!
//! `CoreCommand::Rest` (a Cotoroid addition, the original has no rest) is
//! refused outside the world context, with every member down, in an area with
//! `NoRest`, with a living member in combat, and with a hostile in sight of a
//! member. On success every living member's hit points and Force points are
//! restored to their maxima and no game time passes (`Rest`).

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, EntityKind, PlayContext, RejectReason, RestRefusal,
    RestedMember, ReviveCause, ScriptHook, ScriptObject,
};
use serde::{Deserialize, Serialize};

use crate::creature::NEUTRAL_GOOD_EVIL;
use crate::items::properties::{DARK_AT_OR_BELOW, LIGHT_AT_OR_ABOVE};
use crate::script::{EventData, Job};
use crate::world::World;

/// **Provisional** hit points a downed member gets up with after the fight: one, the rule of `EffectResurrection`. No source gives
/// the original's.
pub const REVIVE_HIT_POINTS: i32 = 1;

/// **Provisional** ticks between regeneration steps: 6 s (KotOR.js
/// `regenTimerMax`, unsourced).
pub const REGEN_INTERVAL_TICKS: u64 = 360;

/// Ticks in a second of simulated time (the fixed tick rate).
pub const TICKS_PER_SECOND: u64 = 60;

/// The feat that raises the Force recovery of KotOR II's table rule.
pub const REGENERATE_FORCE_FEAT: (&str, i32) = ("FEAT_REGENERATE_FORCE_POINTS", 143);

/// What it adds to the recovery multiplier, in thousandths.
pub const REGENERATE_FORCE_FEAT_MILLI: i64 = 250;

/// The feat that raises the hit-point recovery of KotOR II's table rule.
pub const REGENERATE_VITALITY_FEAT: (&str, i32) = ("FEAT_REGENERATE_VITALITY_POINTS", 196);

/// What it adds to each step, in thousandths of a point.
pub const REGENERATE_VITALITY_FEAT_MILLI: i64 = 500;

/// Base Force-point recovery of a party member out of combat: this many percent of its maximum per second, so a
/// maximum of 100 gives one point a second. Progress is kept in units of
/// maximum x ticks ([`FORCE_REGEN_UNIT`]).
pub const FORCE_REGEN_PERCENT_PER_SECOND: u64 = 1;

/// Accumulator units that make one Force point: 100 / percent x ticks a
/// second (6000 at 1 % and 60 ticks), so each tick adds the maximum and a
/// point is credited whenever the sum reaches this.
pub const FORCE_REGEN_UNIT: u64 = 100 * TICKS_PER_SECOND / FORCE_REGEN_PERCENT_PER_SECOND;

/// The timed hit-point rule of KotOR II's table shape (module docs): every amount in thousandths of a hit point.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimedHealth {
    /// Ticks between steps (`timeperhp` x 60, at least 1).
    pub interval_ticks: u64,
    /// `outofcombathpbase`.
    pub out_of_combat_milli: i64,
    /// `incombathpbase`.
    pub in_combat_milli: i64,
    /// `conmodbonus`, per point of Constitution modifier.
    pub con_modifier_milli: i64,
}

/// The timed Force rule of KotOR II's table shape:
/// a living party member gains `maximum x base / fpregentime` Force points a
/// second, `base` by combat state; amounts in thousandths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimedForce {
    /// `fpregentime`, in thousandths of a second (positive).
    pub period_milli: i64,
    /// `outofcombatfpbase`.
    pub out_of_combat_milli: i64,
    /// `incombatfpbase`.
    pub in_combat_milli: i64,
}

/// The rates of `regeneration.2da`: whole points per step, `(hit points,
/// Force points)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegenRates {
    /// Row 0: in combat.
    pub in_combat: (i32, i32),
    /// Row 1: out of combat.
    pub out_of_combat: (i32, i32),
    /// The second table shape's hit-point rule, when the table has it.
    pub timed_health: Option<TimedHealth>,
    /// The second table shape's Force rule, when the table has a positive
    /// `fpregentime`.
    pub timed_force: Option<TimedForce>,
}

impl RegenRates {
    /// Reads the table (rows 0 and 1, columns `healthregen` and
    /// `forceregen`); `None` when it has fewer than two rows or lacks both
    /// columns. A cell that does not parse as a number counts as 0.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Option<Self> {
        if table.column_index("healthregen").is_none() && table.column_index("forceregen").is_none()
        {
            return Self::from_value_rows(table);
        }
        if table.row_count() < 2 {
            return None;
        }
        let cell = |row: usize, column: &str| -> Option<i32> {
            let raw = table.cell_by_name(row, column)?.trim();
            let value: f64 = raw.parse().unwrap_or(0.0);
            if !value.is_finite() {
                return Some(0);
            }
            #[allow(clippy::cast_possible_truncation)]
            Some(value.abs().round().min(1.0e6) as i32)
        };
        let health = |row| cell(row, "healthregen");
        let force = |row| cell(row, "forceregen");
        if health(0).is_none() && force(0).is_none() {
            return None;
        }
        Some(Self {
            in_combat: (health(0).unwrap_or(0), force(0).unwrap_or(0)),
            out_of_combat: (health(1).unwrap_or(0), force(1).unwrap_or(0)),
            timed_health: None,
            timed_force: None,
        })
    }

    /// The second shape: a `value` column keyed by row label. `None` without
    /// a positive `timeperhp`; a missing or unreadable other row counts as 0.
    fn from_value_rows(table: &TwoDa) -> Option<Self> {
        let column = table.column_index("value")?;
        let milli = |label: &str| -> Option<i64> {
            let row = table
                .rows
                .iter()
                .find(|r| r.label.trim().eq_ignore_ascii_case(label))?;
            let value: f64 = row.cells.get(column)?.as_deref()?.trim().parse().ok()?;
            if !value.is_finite() {
                return None;
            }
            #[allow(clippy::cast_possible_truncation)]
            Some((value.clamp(-1.0e6, 1.0e6) * 1000.0).round() as i64)
        };
        let seconds_milli = milli("timeperhp").filter(|m| *m > 0)?;
        let ticks = seconds_milli * i64::try_from(TICKS_PER_SECOND).unwrap_or(60) / 1000;
        Some(Self {
            timed_health: Some(TimedHealth {
                interval_ticks: u64::try_from(ticks).unwrap_or(1).max(1),
                out_of_combat_milli: milli("outofcombathpbase").unwrap_or(0),
                in_combat_milli: milli("incombathpbase").unwrap_or(0),
                con_modifier_milli: milli("conmodbonus").unwrap_or(0),
            }),
            timed_force: milli("fpregentime")
                .filter(|m| *m > 0)
                .map(|period_milli| TimedForce {
                    period_milli,
                    out_of_combat_milli: milli("outofcombatfpbase").unwrap_or(0),
                    in_combat_milli: milli("incombatfpbase").unwrap_or(0),
                }),
            ..Self::default()
        })
    }
}

/// Counters of the survival rules (not saved, not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SurvivalStats {
    /// Members that got up after a fight.
    pub revived: u64,
    /// Times the party went down.
    pub party_down: u64,
    /// Regeneration steps taken (one per creature that gained something).
    pub regen_steps: u64,
    /// `Rest` commands accepted.
    pub rests: u64,
    /// `Rest` commands refused, by refusal name.
    pub rest_refused: std::collections::BTreeMap<&'static str, u64>,
}

/// The survival state of a world. Saved only while not at its default
/// (ADR-0031 amendment 22).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurvivalState {
    /// The area forbids resting (the ARE `NoRest` byte).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_rest: bool,
    /// Who died last among the player characters (`GetLastPlayerDied`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_player_died: Option<EntityId>,
    /// Fractional progress of the base Force-point recovery, per party member
    /// (units of maximum x ticks, always below [`FORCE_REGEN_UNIT`]).
    /// Saved only while a member has some (ADR-0031 amendment 22).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) force_regen: std::collections::BTreeMap<EntityId, u64>,
    /// Fractional progress of the timed hit-point recovery, per creature, in
    /// thousandths of a point (always below 1000). Saved only while a
    /// creature has some (ADR-0031 amendment 22).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) hp_regen: std::collections::BTreeMap<EntityId, i64>,
    /// `DisableHealthRegen` is in force.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) health_regen_disabled: bool,
    /// `regeneration.2da`: content, read again on a load and a restore.
    #[serde(skip)]
    pub(crate) regen: Option<RegenRates>,
    /// The signed Force rating of each layout room of the area, by `.lyt`
    /// index (the ARE `Rooms` entry of the same name; 0 when it has none):
    /// content, read again on a load and a restore.
    #[serde(skip)]
    pub(crate) room_force: Vec<i32>,
    /// `Rest` is allowed past the `NotInGame` refusal (tests of the kept
    /// rest rules only).
    #[serde(skip)]
    pub(crate) rest_allowed: bool,
    /// `PartyDown` was sent for the present state.
    #[serde(skip)]
    pub(crate) party_down_sent: bool,
    /// Counters.
    #[serde(skip)]
    pub(crate) stats: SurvivalStats,
}

impl SurvivalState {
    /// Whether nothing is set (the state is left out of a checkpoint).
    #[must_use]
    pub fn is_default(&self) -> bool {
        !self.no_rest
            && self.last_player_died.is_none()
            && self.force_regen.is_empty()
            && self.hp_regen.is_empty()
            && !self.health_regen_disabled
    }
}

/// A stable name of a `Rest` refusal (counters, the CLI, the bot).
#[must_use]
pub const fn rest_refusal_name(r: RestRefusal) -> &'static str {
    match r {
        RestRefusal::NotInWorld => "not_in_world",
        RestRefusal::PartyDown => "party_down",
        RestRefusal::NoRestHere => "no_rest_here",
        RestRefusal::InCombat => "in_combat",
        RestRefusal::HostileInSight => "hostile_in_sight",
        RestRefusal::NotInGame => "not_in_game",
        _ => "other",
    }
}

/// Whether `body` is the rest command.
#[must_use]
pub(crate) fn is_rest_command(body: &CoreCommand) -> bool {
    matches!(body, CoreCommand::Rest)
}

impl World {
    /// Sets the area's `NoRest` flag (module load).
    pub(crate) fn init_no_rest(&mut self, no_rest: bool) {
        self.survival.no_rest = no_rest;
    }

    /// Lets `Rest` past the `NotInGame` refusal, for the tests of the kept
    /// rest rules (not saved; a restore refuses it again).
    #[doc(hidden)]
    pub fn allow_rest_for_tests(&mut self) {
        self.survival.rest_allowed = true;
    }

    /// Installs the regeneration table (module load and restore).
    pub(crate) fn set_regen_rates(&mut self, rates: Option<RegenRates>) {
        self.survival.regen = rates;
    }

    /// Sets the Force rating of each layout room.
    pub(crate) fn set_room_force_ratings(&mut self, ratings: Vec<i32>) {
        self.survival.room_force = ratings;
    }

    /// The Force rating of the room under a creature: 0
    /// off the walkable mesh, in a room the ARE does not rate, or in an area
    /// with no ratings (all of KotOR I).
    #[must_use]
    pub fn room_force_rating(&self, id: EntityId) -> i32 {
        if self.survival.room_force.iter().all(|r| *r == 0) {
            return 0;
        }
        let Some(p) = self.entity_position(id) else {
            return 0;
        };
        let clamp = |v: i64| i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX });
        self.walkmesh()
            .and_then(|w| w.room_at([clamp(p.x_mm), clamp(p.y_mm), clamp(p.z_mm)]))
            .and_then(|room| self.survival.room_force.get(room as usize).copied())
            .unwrap_or(0)
    }

    /// Whether a creature passes the shared admission check of the timed
    /// recovery of KotOR II's table: a living party member
    /// (the main character or an active companion, selected or not) with
    /// positive hit points and no temporary hit points. Area creatures and
    /// dismissed companions do not pass.
    fn timed_regen_admits(&self, id: EntityId) -> bool {
        self.control.party().contains(&id)
            && !self.is_dead(id)
            && self.sheet(id).is_some_and(|s| s.hit_points > 0)
            && self.effects.temporary_hit_points(id) <= 0
    }

    /// Whether the area forbids resting.
    #[must_use]
    pub fn area_no_rest(&self) -> bool {
        self.survival.no_rest
    }

    /// `DisableHealthRegen`: stops (or resumes) the table's hit-point
    /// recovery.
    pub fn set_health_regen_disabled(&mut self, disabled: bool) {
        self.survival.health_regen_disabled = disabled;
    }

    /// Whether `DisableHealthRegen` is in force.
    #[must_use]
    pub fn health_regen_disabled(&self) -> bool {
        self.survival.health_regen_disabled
    }

    /// The regeneration rates in force, if the profile has the table.
    #[must_use]
    pub fn regen_rates(&self) -> Option<RegenRates> {
        self.survival.regen
    }

    /// The player character that died last (`GetLastPlayerDied`).
    #[must_use]
    pub fn last_player_died(&self) -> Option<EntityId> {
        self.survival.last_player_died
    }

    /// Counters of the survival rules.
    #[must_use]
    pub fn survival_stats(&self) -> &SurvivalStats {
        &self.survival.stats
    }

    /// Whether every member of the party is dead (the game is over). False
    /// for a world with no party.
    #[must_use]
    pub fn party_down(&self) -> bool {
        let party = self.control.party();
        !party.is_empty() && party.iter().all(|m| self.is_dead(*m))
    }

    /// A player character died ([`Self::kill`](crate::world::World)): the
    /// record for `GetLastPlayerDied` and the module's `Mod_OnPlrDeath`.
    pub(crate) fn note_player_death(&mut self, entity: EntityId) {
        let is_player = self
            .entities
            .get(&entity)
            .is_some_and(|e| e.kind == EntityKind::Player);
        if !is_player {
            return;
        }
        self.survival.last_player_died = Some(entity);
        let present = self
            .script
            .as_deref()
            .and_then(|s| s.obj(ScriptObject::Module))
            .is_some_and(|o| o.hooks.contains_key(&ScriptHook::PlayerDeath));
        if present {
            let now = self.now();
            self.queue_job(
                now,
                Job::Hook {
                    owner: ScriptObject::Module,
                    hook: ScriptHook::PlayerDeath,
                    data: EventData::default(),
                },
            );
        }
    }

    /// The survival phase: the party down, regeneration, revival.
    pub(crate) fn survival_phase(&mut self) {
        self.party_down_check();
        self.regeneration_step();
        self.revival_step();
    }

    fn party_down_check(&mut self) {
        if self.party_down() {
            if !self.survival.party_down_sent {
                self.survival.party_down_sent = true;
                self.survival.stats.party_down += 1;
                let tick = self.tick();
                self.out.push(CoreEvent::PartyDown { tick });
            }
        } else {
            self.survival.party_down_sent = false;
        }
    }

    /// Regeneration over time (module docs).
    fn regeneration_step(&mut self) {
        self.base_force_recovery();
        self.table_regeneration_step();
        self.timed_health_step();
    }

    /// The timed hit-point step of the second table shape (module docs).
    fn timed_health_step(&mut self) {
        let Some(rule) = self.survival.regen.and_then(|r| r.timed_health) else {
            return;
        };
        let now = self.tick().0;
        if now == 0 || !now.is_multiple_of(rule.interval_ticks) {
            return;
        }
        let ids: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, e)| e.sheet.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if self.is_dead(id) || self.sheet(id).is_none_or(|s| s.max_hit_points <= 0) {
                self.survival.hp_regen.remove(&id);
                continue;
            }
            // Only the party recovers by this table: area
            // creatures and dismissed companions keep no progress.
            if !self.control.party().contains(&id) {
                self.survival.hp_regen.remove(&id);
                continue;
            }
            if !self.timed_regen_admits(id) || self.survival.health_regen_disabled {
                continue;
            }
            let Some(d) = self.derived(id) else {
                continue;
            };
            let base = if self.in_combat(id) {
                rule.in_combat_milli
            } else {
                rule.out_of_combat_milli
            };
            let (name, row) = REGENERATE_VITALITY_FEAT;
            let feat = if self.has_feat(id, self.script_constant(name, row)) {
                REGENERATE_VITALITY_FEAT_MILLI
            } else {
                0
            };
            // The Constitution term is added in both
            // states, so a fight with `incombathpbase` 0.0 still returns
            // `0.3 x modifier` a step. A negative sum gives nothing: what a
            // negative amount does is open (provisional).
            let gain = base
                .saturating_add(
                    rule.con_modifier_milli
                        .saturating_mul(i64::from(d.values.modifiers.con)),
                )
                .saturating_add(feat)
                .max(0);
            let max_hp = d.max_hit_points;
            let carried = self.survival.hp_regen.get(&id).copied().unwrap_or(0);
            let Some(s) = self.sheet_mut(id) else {
                continue;
            };
            if s.hit_points >= max_hp {
                self.survival.hp_regen.remove(&id);
                continue;
            }
            let total = carried.saturating_add(gain);
            let whole = i32::try_from(total / 1000).unwrap_or(i32::MAX);
            s.hit_points = s.hit_points.saturating_add(whole).min(max_hp);
            let full = s.hit_points >= max_hp;
            if whole > 0 {
                self.survival.stats.regen_steps += 1;
            }
            let rest = total % 1000;
            if rest == 0 || full {
                self.survival.hp_regen.remove(&id);
            } else {
                self.survival.hp_regen.insert(id, rest);
            }
        }
    }

    /// Base Force-point recovery (module docs).
    fn base_force_recovery(&mut self) {
        let party: Vec<EntityId> = self.control.party().to_vec();
        // A member who left the party or died keeps no progress.
        let stale: Vec<EntityId> = self
            .survival
            .force_regen
            .keys()
            .copied()
            .filter(|id| !party.contains(id) || self.is_dead(*id))
            .collect();
        for id in stale {
            self.survival.force_regen.remove(&id);
        }
        // KotOR II's table names the rate, in combat too.
        let timed = self.survival.regen.and_then(|r| r.timed_force);
        for id in party {
            if self.is_dead(id) || (timed.is_none() && self.in_combat(id)) {
                continue;
            }
            // The table's rule shares the admission check
            // of hit points: no Force returns while temporary hit points last.
            if timed.is_some() && !self.timed_regen_admits(id) {
                continue;
            }
            let max_fp = self.derived(id).map_or(0, |d| d.max_force_points);
            let Some(s) = self.sheet(id) else {
                continue;
            };
            if max_fp <= 0 {
                continue;
            }
            // The rate and the cap count the temporary
            // points too.
            let cap = max_fp.saturating_add(self.effects.temporary_force_points(id));
            if s.force_points >= cap {
                self.survival.force_regen.remove(&id);
                continue;
            }
            // Per tick, `rate / unit` points: the base rule's 1 % a second,
            // or the table's `cap x base / period` a second (the room
            // rating is not read yet and counts as 0).
            let (rate, unit) = match timed {
                Some(t) => {
                    // A form changes the in-combat base.
                    let base = if self.in_combat(id) {
                        self.form_combat_force_regen(id, t.out_of_combat_milli, t.in_combat_milli)
                    } else {
                        t.out_of_combat_milli
                    };
                    let base = base.saturating_add(self.force_regen_feat_milli(id));
                    let base = room_force_multiplier(
                        base,
                        self.room_force_rating(id),
                        self.sheet(id).map_or(NEUTRAL_GOOD_EVIL, |s| s.good_evil),
                    );
                    let rate = u64::try_from(i64::from(cap).saturating_mul(base)).unwrap_or(0);
                    let unit = u64::try_from(t.period_milli)
                        .unwrap_or(1)
                        .saturating_mul(TICKS_PER_SECOND)
                        .max(1);
                    (rate, unit)
                }
                None => (u64::try_from(cap).unwrap_or(0), FORCE_REGEN_UNIT),
            };
            if rate == 0 {
                continue;
            }
            let acc = self
                .survival
                .force_regen
                .get(&id)
                .copied()
                .unwrap_or(0)
                .saturating_add(rate);
            let whole = acc / unit;
            let rest = acc % unit;
            if let Some(s) = self.sheet_mut(id) {
                let gain = i32::try_from(whole).unwrap_or(i32::MAX);
                s.force_points = s.force_points.saturating_add(gain).min(cap);
                if s.force_points >= cap {
                    self.survival.force_regen.remove(&id);
                    continue;
                }
            }
            if rest == 0 {
                self.survival.force_regen.remove(&id);
            } else {
                self.survival.force_regen.insert(id, rest);
            }
        }
    }

    /// What the Regenerate Force Points feat adds to the Force recovery
    /// multiplier of the table's rule, in and out of combat.
    fn force_regen_feat_milli(&self, id: EntityId) -> i64 {
        let (name, row) = REGENERATE_FORCE_FEAT;
        if self.has_feat(id, self.script_constant(name, row)) {
            REGENERATE_FORCE_FEAT_MILLI
        } else {
            0
        }
    }

    /// The `regeneration.2da` step (module docs).
    fn table_regeneration_step(&mut self) {
        let Some(rates) = self.survival.regen else {
            return;
        };
        let now = self.tick().0;
        if now == 0 || !now.is_multiple_of(REGEN_INTERVAL_TICKS) {
            return;
        }
        let ids: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, e)| e.sheet.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if self.is_dead(id) {
                continue;
            }
            let party_member = self.control.party().contains(&id);
            let (hp, fp) = if self.in_combat(id) {
                rates.in_combat
            } else {
                rates.out_of_combat
            };
            // A party member's Force points come from the base rule.
            let fp = if party_member { 0 } else { fp };
            let hp = if self.survival.health_regen_disabled {
                0
            } else {
                hp
            };
            if hp <= 0 && fp <= 0 {
                continue;
            }
            let (max_hp, max_fp) = self
                .derived(id)
                .map_or((0, 0), |d| (d.max_hit_points, d.max_force_points));
            let Some(s) = self.sheet_mut(id) else {
                continue;
            };
            if s.max_hit_points <= 0 {
                continue;
            }
            let before = (s.hit_points, s.force_points);
            if hp > 0 && s.hit_points < max_hp {
                s.hit_points = s.hit_points.saturating_add(hp).min(max_hp);
            }
            if fp > 0 && s.force_points < max_fp {
                s.force_points = s.force_points.saturating_add(fp).min(max_fp);
            }
            if (s.hit_points, s.force_points) != before {
                self.survival.stats.regen_steps += 1;
            }
        }
    }

    /// Revival after the fight (module docs).
    fn revival_step(&mut self) {
        if self.control.context() != PlayContext::World {
            return;
        }
        let party: Vec<EntityId> = self.control.party().to_vec();
        let alive: Vec<EntityId> = party
            .iter()
            .copied()
            .filter(|m| !self.is_dead(*m))
            .collect();
        // (ADR-0027 amendment 47) A fallen puppet gets up with the party.
        let puppets: Vec<EntityId> = self.active_puppets().filter(|p| self.is_dead(*p)).collect();
        if alive.is_empty() || alive.len() == party.len() && puppets.is_empty() {
            return;
        }
        if alive.iter().any(|m| self.in_combat(*m)) {
            return;
        }
        if self.party_sees_hostile() || self.hostile_fights_party(&party) {
            return;
        }
        for m in party.into_iter().chain(puppets) {
            if !self.is_dead(m) {
                continue;
            }
            self.revive_member(m, REVIVE_HIT_POINTS, ReviveCause::FightOver);
        }
    }

    /// Whether a living creature outside the party is in combat and its last
    /// target or its last attacker is a party member, dead ones included.
    /// Stale records do not block: the combat window of a living creature
    /// runs out, and a dead creature never counts.
    fn hostile_fights_party(&self, party: &[EntityId]) -> bool {
        self.combat.combatants.iter().any(|(&id, c)| {
            !party.contains(&id)
                && self.in_combat(id)
                && (c.last_target.is_some_and(|t| party.contains(&t))
                    || c.last_hostile_actor.is_some_and(|t| party.contains(&t)))
        }) || party.iter().any(|m| {
            self.combatant(*m)
                .and_then(|c| c.last_attacker)
                .is_some_and(|a| !party.contains(&a) && self.in_combat(a))
        })
    }

    /// Gets a dead member up with `hit_points` (at most its maximum).
    fn revive_member(&mut self, member: EntityId, hit_points: i32, cause: ReviveCause) {
        let max = self.derived(member).map_or(0, |d| d.max_hit_points);
        let Some(s) = self.sheet_mut(member) else {
            return;
        };
        let cap = if max > 0 { max } else { s.max_hit_points };
        let hp = hit_points.min(cap).max(1);
        s.hit_points = hp;
        self.survival.stats.revived += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::Revived {
            tick,
            entity: member,
            hit_points: hp,
            cause,
        });
        if let Some(cue) = self.held_pose_cue(member) {
            self.out.push(cue);
        }
    }

    /// Validates and applies `Rest` (phase 1; the command acts at once).
    pub(crate) fn run_rest_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        if !is_rest_command(body) {
            return Err(RejectReason::UnsupportedCommand);
        }
        let result = self.try_rest();
        match result {
            Ok(()) => {
                self.survival.stats.rests += 1;
                Ok(())
            }
            Err(r) => {
                *self
                    .survival
                    .stats
                    .rest_refused
                    .entry(rest_refusal_name(r))
                    .or_insert(0) += 1;
                Err(RejectReason::CannotRest(r))
            }
        }
    }

    fn try_rest(&mut self) -> Result<(), RestRefusal> {
        // The original has no rest (a Cotoroid addition).
        if !self.survival.rest_allowed {
            return Err(RestRefusal::NotInGame);
        }
        if self.control.context() != PlayContext::World {
            return Err(RestRefusal::NotInWorld);
        }
        let living: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| !self.is_dead(*m))
            .collect();
        if living.is_empty() {
            return Err(RestRefusal::PartyDown);
        }
        if self.survival.no_rest {
            return Err(RestRefusal::NoRestHere);
        }
        if living.iter().any(|m| self.in_combat(*m)) {
            return Err(RestRefusal::InCombat);
        }
        let party = self.control.party().to_vec();
        let hostile = self
            .hostile_seen_pairs()
            .into_iter()
            .any(|(observer, other)| party.contains(&observer) || party.contains(&other));
        if hostile {
            return Err(RestRefusal::HostileInSight);
        }
        let tick = self.tick();
        let mut members = Vec::with_capacity(living.len());
        for m in living {
            let (max_hp, max_fp) = self
                .derived(m)
                .map_or((0, 0), |d| (d.max_hit_points, d.max_force_points));
            let Some(s) = self.sheet_mut(m) else {
                continue;
            };
            if s.max_hit_points > 0 {
                let cap = if max_hp > 0 { max_hp } else { s.max_hit_points };
                s.hit_points = s.hit_points.max(cap);
            }
            s.force_points = s.force_points.max(max_fp.max(s.max_force_points));
            members.push(RestedMember {
                entity: m,
                hit_points: s.hit_points,
                force_points: s.force_points,
            });
        }
        self.out.push(CoreEvent::Rested { tick, members });
        Ok(())
    }

    /// Whether a creature that a party member sees is hostile: used by the
    /// bot's policy to decide whether a rest can succeed. Same test as the
    /// refusal.
    #[must_use]
    pub fn party_sees_hostile(&self) -> bool {
        let party = self.control.party();
        self.hostile_seen_pairs()
            .into_iter()
            .any(|(observer, other)| party.contains(&observer) || party.contains(&other))
    }
}

/// The Force recovery multiplier (thousandths) after the room's signed Force
/// rating: at alignment 60 or above it is scaled by
/// `1 + rating / 100`, at 40 or below by `1 - rating / 100`, and in between it
/// is kept. A scaled multiplier below 0 gives nothing (what a negative one
/// does is open).
#[must_use]
pub fn room_force_multiplier(base_milli: i64, rating: i32, good_evil: i32) -> i64 {
    let factor = if good_evil >= LIGHT_AT_OR_ABOVE {
        100 + i64::from(rating)
    } else if good_evil <= DARK_AT_OR_BELOW {
        100 - i64::from(rating)
    } else {
        return base_milli;
    };
    (base_milli.saturating_mul(factor) / 100).max(0)
}

#[cfg(test)]
mod room_force_tests {
    use super::room_force_multiplier;

    #[test]
    fn the_room_rating_scales_by_alignment() {
        // A light-side character in a +20 room: 1.0 -> 1.2.
        assert_eq!(room_force_multiplier(1000, 20, 60), 1200);
        // A dark-side one there: 1.0 -> 0.8; and in a -20 room: 1.2.
        assert_eq!(room_force_multiplier(1000, 20, 40), 800);
        assert_eq!(room_force_multiplier(1000, -20, 0), 1200);
        // Neutral (41 to 59) is kept.
        assert_eq!(room_force_multiplier(1000, 50, 41), 1000);
        assert_eq!(room_force_multiplier(1000, 50, 59), 1000);
        // In combat the multiplier is 0.1 before the rating: 0.1 x 1.5.
        assert_eq!(room_force_multiplier(100, 50, 100), 150);
        // A rating past 100 against the character gives nothing, not less.
        assert_eq!(room_force_multiplier(1000, 150, 0), 0);
        // A zero rating keeps the base at any alignment.
        assert_eq!(room_force_multiplier(1000, 0, 100), 1000);
    }
}
