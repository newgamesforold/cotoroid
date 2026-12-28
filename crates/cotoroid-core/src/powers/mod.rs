// SPDX-License-Identifier: GPL-3.0-or-later

//! Force powers (ADR-0028, `specs/powers.md`): the cast action, its cost in
//! Force points, the impact script that gives a power its effect, and what
//! a creature knows.
//!
//! # The model in one place
//!
//! * **Who knows what.** A creature's powers are on its sheet
//!   (`Progression::powers`): the `Spell` entries of the `KnownList0` to
//!   `KnownList9` lists of its UTC classes (and of a save's creature
//!   structs), and the powers of the player spec's `force` field. The one
//!   public store is [`World::known_powers`], [`World::knows_power`] and
//!   [`World::learn_power`] (level-up adds through the last).
//! * **The cast action** (`Action::Cast`, [`CastAction`]) is queued by
//!   `ActionCastSpellAtObject`, `ActionCastSpellAtLocation`,
//!   `ActionCastFakeSpellAt*` and a power talent
//!   (`ActionUseTalentOnObject`, `ActionUseTalentAtLocation`). At the front
//!   of the queue, one step per tick:
//!   1. the caster is dead: fail `CasterDead`; the target object is gone:
//!      `TargetGone`; a target creature is dead: `TargetDead`;
//!   2. out of the power's range (`spells.2da` `range`, [`table::RANGES_MM`])
//!      the caster approaches with the `Interact` approach
//!      ([`World::approach_step`], `SteerStopReason::Cast`), or fails
//!      `Unreachable`;
//!   3. in range (the power's range plus both creatures' radii less
//!      100 mm each): **the cast starts**: the caster stops,
//!      faces the target, its conjuration animation starts and
//!      `CastStarted` is emitted. Nothing is paid yet. The caster's hold
//!      loop and catch clip follow from the cast's round (`sequence.rs`).
//! * **A started cast is committed**: a steer or a
//!   `Replace` command waits for its last tick (`SteerSuppressed`); a
//!   script's `ClearAllActions`, a `MoveIntent` and the caster's death end
//!   it at once. Its approach is not committed. The use of an item that is
//!   not thrown outlives a script's clear ([`crate::script::clear_keeps`]).
//! * **Phases** (milliseconds to ticks,
//!   [`table::ms_to_ticks`]). Conjuration runs `conjtime` from the start. On
//!   the tick it completes the cost is **checked again and paid** (temporary
//!   points first); without the points the cast fails
//!   `NotEnoughForcePoints`. The power **takes effect** on the next tick,
//!   while the caster's animation runs on through `casttime` and
//!   `catchtime`: the action ends when all three are over (1,500 ms for the
//!   common powers, 3,000 ms for a saber throw). A cast ended before its
//!   conjuration completes costs nothing. An item's cast (ADR-0030) keeps its own times: the effect at `conjtime +
//!   casttime` or the throw's flight, the action one combat round
//!   ([`crate::combat::ROUND_TICKS`]) or its times when longer.
//!   An item that is not thrown has the clock of its family instead
//!   (`use_actions/timing.rs`); one outside the families,
//!   worn and used on its wearer, takes effect when a Force power does.
//!   `bInstantSpell` skips range, approach, the phases and the
//!   payment: it takes effect in the step it starts and holds the caster
//!   for [`INSTANT_COOLDOWN_TICKS`].
//! * **Taking effect.** The Force points were paid at conjuration and are
//!   not checked again (a drain after payment changes nothing).
//!   Admission to the queue checks them first.
//!   `CastCompleted` is emitted, and the
//!   power's `impactscript` runs with the caster as `OBJECT_SELF` and the
//!   spell context in its event data (`GetSpellId`, `GetSpellTargetObject`,
//!   `GetSpellTargetLocation`; the effects it applies carry the spell id).
//!   The content's script applies the ADR-0026 effects and rolls its saving
//!   throws: the engine adds nothing of its own, so no power is special.
//! * **The round's end.** The action ends; when the caster is in combat
//!   its `OnEndCombatRound` is queued (the content's AI picks its next
//!   action there, as after an attack round), and a waiting steer starts.
//!
//! Nothing here names a module, tag, resref, script or power of the game,
//! reads a clock or iterates a hash container.

pub mod table;

pub mod forms;

mod area;
mod throw;

pub(crate) use throw::BlastRecord;
pub use throw::{flight_ms, flight_ticks, release_ticks};

mod sequence;

pub use sequence::CastCue;

use std::collections::BTreeMap;

use cotoroid_protocol::{
    ActionId, CancelCause, CastFailure, CastRefusal, CoreEvent, EntityId, EntityKind, Position,
    ScriptHook, ScriptObject, ScriptSource, SteerStopReason, Tick,
};
use serde::{Deserialize, Serialize};

pub use table::{PowerRow, impact_scripts, ms_to_ticks, power_row};

use crate::angle::facing_from_direction;
use crate::combat::{Deferred, IN_COMBAT_TICKS, ROUND_TICKS, within};
use crate::effects::EffectKind;
use crate::interact::{ApproachGoal, ApproachStep};
use crate::locomotion::{Locomotion, MoveCause};
use crate::script::{Action, EventData, Job, LocationValue, QueuedAction};
use crate::use_actions::timing::ItemClock;
use crate::world::World;

/// The Force Focus tiers the power save DC adds, by the
/// constant name in `nwscript.nss`, the `feat.2da` row when the registry
/// lacks the name; only the highest held tier counts. What each adds is the
/// game's (`GameTraits::force_focus_dc`): KotOR I's third tier is verified,
/// its first two are not.
pub const FORCE_FOCUS_TIERS: [(&str, i32); 3] = [
    ("FEAT_FORCE_FOCUS_SENSE", 88),
    ("FEAT_FORCE_FOCUS_ADVANCED", 89),
    ("FEAT_FORCE_FOCUS_MASTERY", 90),
];

/// KotOR II's Force Scream powers, whose save DC is higher
/// (`GameTraits::force_scream_dc`).
const FORCE_SCREAMS: [(&str, i32); 3] = [
    ("FORCE_POWER_FORCE_SCREAM", 159),
    ("FORCE_POWER_IMPROVED_FORCE_SCREAM", 160),
    ("FORCE_POWER_MASTER_FORCE_SCREAM", 161),
];

/// How long an instant cast holds its caster after it took
/// effect: a 1,500 ms action round, in ticks.
pub const INSTANT_COOLDOWN_TICKS: u64 = 90;

/// What each creature's radius (its personal space for a `P` power) gives up
/// before it is added to a power's range, in mm (0.1 m).
pub const RANGE_RADIUS_ALLOWANCE_MM: i64 = 100;
/// The last equipment slot the mask reads (slots 0 to 17).
const EQUIPMENT_MASK_LAST_SLOT: u8 = 17;
/// `itemtype` 31 to 36 set bits 0 to 5.
const ITEM_TYPE_ARMOUR_FIRST: i32 = 31;
const ITEM_TYPE_ARMOUR_LAST: i32 = 36;
/// `itemtype` 39 to 41 (lightsabers) set bit 6.
const ITEM_TYPE_SABER_FIRST: i32 = 39;
const ITEM_TYPE_SABER_LAST: i32 = 41;

/// What a cast aims at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CastTarget {
    /// An object (a creature, the caster itself, a door, a placeable).
    Object(EntityId),
    /// A place.
    Location(LocationValue),
}

impl CastTarget {
    /// The object aimed at.
    #[must_use]
    pub const fn object(&self) -> Option<EntityId> {
        match self {
            Self::Object(e) => Some(*e),
            Self::Location(_) => None,
        }
    }

    /// The place aimed at.
    #[must_use]
    pub const fn location(&self) -> Option<LocationValue> {
        match self {
            Self::Object(_) => None,
            Self::Location(l) => Some(*l),
        }
    }
}

/// How a cast was asked for (the routine's flags).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastFlags {
    /// `bCheat`: the caster need not know the power, and it costs nothing.
    pub cheat: bool,
    /// `bInstantSpell`: it takes effect at once and takes no time.
    pub instant: bool,
    /// `ActionCastFakeSpellAt*`: the cast is shown (its times, its
    /// animation) and nothing else happens: no cost, no impact script.
    pub fake: bool,
    /// A use request for a power talent that found no item: the caster need not know the power, and it still pays for it
    /// and must afford it. Left out of a save while `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlearned: bool,
}

/// A cast in progress (the committed part of the action).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastRound {
    /// Its first tick.
    pub start: u64,
    /// The tick the power takes effect.
    pub impact_tick: u64,
    /// Its last tick.
    pub end_tick: u64,
    /// The Force points it costs.
    pub cost: i32,
    /// The power has taken effect (or failed at its impact tick).
    pub impacted: bool,
    /// A thrown item's release tick, until it is processed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_tick: Option<u64>,
    /// The release has been processed: the unit is spent and the impact is
    /// scheduled at `dest`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub released: bool,
    /// Where a released throw lands (the resolved target position).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest: Option<Position>,
    /// The tick conjuration completes, where the cost
    /// is checked again and paid, while that is still to come. `None`: paid,
    /// or nothing to pay. Left out of a save while `None`, so a cast saved
    /// before this field (paid at its start) is not paid again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pay_tick: Option<u64>,
}

/// A Force power cast on an actor's queue (saved with the queue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastAction {
    /// The power (`spells.2da` row).
    pub spell: i32,
    /// What it aims at.
    pub target: CastTarget,
    /// The routine's flags.
    pub flags: CastFlags,
    /// The approach point of the path last planned.
    pub approach: Option<Position>,
    /// Paths planned (an approach may plan
    /// [`crate::interact::MAX_APPROACH_PLANS`]).
    pub plans: u32,
    /// The cast in progress.
    pub round: Option<CastRound>,
    /// An end deferred to the cast's last tick (a steer, a `Replace`).
    pub deferred: Option<Deferred>,
    /// (ADR-0030) The item this cast is the use of: its charge or unit goes
    /// when the power takes effect.
    #[serde(default)]
    pub item: Option<cotoroid_protocol::ItemId>,
    /// (ADR-0047) Given as an order.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub order: bool,
}

impl CastAction {
    /// A new cast.
    #[must_use]
    pub const fn new(spell: i32, target: CastTarget, flags: CastFlags) -> Self {
        Self {
            spell,
            target,
            flags,
            approach: None,
            plans: 0,
            round: None,
            deferred: None,
            item: None,
            order: false,
        }
    }
}

/// The spell context of a script run (its event data): an impact script's
/// power and target, or the `EventSpellCastAt` an `OnSpellCastAt` hook
/// answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellEvent {
    /// The power.
    pub spell: i32,
    /// Who cast it.
    pub caster: Option<EntityId>,
    /// The target object.
    pub target: Option<EntityId>,
    /// The target location.
    pub location: Option<LocationValue>,
    /// `bHarmful` of `EventSpellCastAt` (the power's `hostilesetting` for an
    /// impact run).
    pub harmful: bool,
    /// The run is the power's impact script (`false`: an `OnSpellCastAt`
    /// hook).
    pub impact: bool,
}

/// What powers remember of one creature (saved state).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CasterRecord {
    /// The power of its last cast (`GetLastForcePowerUsed`).
    pub last_power: Option<i32>,
    /// The object of its last cast (`GetSpellTarget`).
    pub last_target: Option<EntityId>,
    /// The place of its last cast.
    pub last_location: Option<LocationValue>,
    /// Whether its last cast took effect (`GetWasForcePowerSuccessful`;
    /// `SetForcePowerUnsuccessful` clears it).
    pub successful: Option<bool>,
    /// Its last attack action was a cast, not a physical attack
    /// (`GetLastAttackAction` answers `ACTION_CASTSPELL`): set when a cast
    /// starts, cleared when it resolves a physical attack. Not written when
    /// false, so older saves load and re-save unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last_action_cast: bool,
    /// The creature's current spell, which `GetSpellId` answers: set when a cast starts and when a spell event is delivered to
    /// it, never cleared. Not what an effect is stamped with (see
    /// [`World::effect_spell_stamp`]). Not written while empty, so older
    /// saves load and re-save unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_spell: Option<i32>,
}

/// (ADR-0028 amendments 8 and 10) A self-only cast a script aimed elsewhere
/// (it lands where it was aimed).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelfOnlyTurn {
    /// The tick.
    pub tick: u64,
    /// The caster.
    pub caster: EntityId,
    /// The `spells.2da` row.
    pub spell: i32,
    /// What the script aimed it at.
    pub aimed: CastTarget,
    /// The routine that queued it (`talent`, `talent_item`, `script`, ...).
    pub via: String,
    /// The innermost running script, empty when none ran.
    pub script: String,
}

/// Power counters (tooling; not hashed, not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PowerStats {
    /// Casts queued, by the routine that queued them.
    pub queued: BTreeMap<String, u64>,
    /// Casts refused before queueing, by reason.
    pub refused: BTreeMap<String, u64>,
    /// Casts started, by power.
    pub started: BTreeMap<i32, u64>,
    /// Casts that took effect, by power.
    pub completed: BTreeMap<i32, u64>,
    /// Casts that failed, by reason.
    pub failed: BTreeMap<String, u64>,
    /// Casts cut short after they took effect, by reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cut: BTreeMap<String, u64>,
    /// Force points spent in all.
    pub points_spent: i64,
    /// Hit points paid as the vitality share of casts under
    /// `EffectForceBody`. Left out while 0.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub vitality_spent: i64,
    /// Force points spent, by caster.
    pub points_by_caster: BTreeMap<EntityId, i64>,
    /// Impact scripts run, by script.
    pub impact_scripts: BTreeMap<String, u64>,
    /// Powers that took effect without an impact script (none named, or not
    /// loaded), by power.
    pub impact_missing: BTreeMap<i32, u64>,
    /// Effects applied by impact scripts, by constructor.
    pub impact_effects: BTreeMap<String, u64>,
    /// Steers that waited for a cast.
    pub steers_suppressed: u64,
    /// Fake casts shown.
    pub fake: u64,
    /// (ADR-0028 amendments 8 and 10) Script casts of a self-only power
    /// aimed at something other than the caster. Since amendment 10 they land
    /// on the aimed creature; the name is kept for the
    /// saved shape. Left out while zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub self_only_turned: u64,
    /// (ADR-0028 amendments 8 and 10) Each such cast, printed by `module run`.
    /// The content's combat AI aims personal buffs at its foe; the party
    /// tactician never aims one elsewhere. Left out while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub self_only_turns: Vec<SelfOnlyTurn>,
    /// `SetForcePowerUnsuccessful` calls.
    pub marked_unsuccessful: u64,
    /// `EventSpellCastAt` signalled, and the hooks it fired.
    pub cast_at_signalled: u64,
    /// `OnSpellCastAt` hooks fired.
    pub cast_at_fired: u64,
    /// Talent searches that skipped a power the creature could not pay for.
    pub unaffordable_skipped: u64,
    /// `ResistForce` calls (never resisted: no Force resistance is
    /// modelled).
    pub resist_checks: u64,
    /// `GetIsLinkImmune` calls (never immune: no immunity is modelled).
    pub immunity_checks: u64,
    /// `DisplayFeedBackText` calls (presentation; nothing is shown).
    pub feedback_texts: u64,
    /// (67e) Ticks a thrown item in range waited for a clear line.
    #[serde(default)]
    pub throw_blocked_ticks: u64,
}

/// The powers part of a world.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PowerState {
    /// Per creature.
    pub(crate) casters: BTreeMap<EntityId, CasterRecord>,
    /// Counters (not state).
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: PowerStats,
    /// (67e) What the running impact script did that the blast on objects
    /// needs (transient).
    #[serde(skip)]
    pub(crate) blast: BlastRecord,
    /// (ADR-0056 phase 2) Set only in the throw-away copy of a world in
    /// which the party tactician runs an impact script: how its saving
    /// throws come out and what they asked (transient, never in a world
    /// that plays).
    #[serde(skip)]
    pub(crate) probe: Option<crate::ai::probe::ProbeRun>,
}

/// The mutable power state of a world as data (serde): what a save carries
/// besides the casts in the queues and the Force points on the sheets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerSnapshot {
    /// Per creature, in handle order.
    pub casters: Vec<(EntityId, CasterRecord)>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_zero_i64(n: &i64) -> bool {
    *n == 0
}

fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

/// A stable name of a cast failure.
#[must_use]
pub fn failure_name(f: CastFailure) -> String {
    match f {
        CastFailure::NotEnoughForcePoints { .. } => "not_enough_force_points".into(),
        CastFailure::TargetGone => "target_gone".into(),
        CastFailure::TargetDead => "target_dead".into(),
        CastFailure::Unreachable => "unreachable".into(),
        CastFailure::CasterDead => "caster_dead".into(),
        CastFailure::ItemGone => "item_gone".into(),
        CastFailure::MissingEquipment => "missing_equipment".into(),
        CastFailure::ForbiddenEquipment => "forbidden_equipment".into(),
        CastFailure::Cancelled(c) => format!("cancelled:{}", crate::combat::cancel_name(c)),
        _ => "other".into(),
    }
}

impl World {
    // ---- who knows what -------------------------------------------------------

    /// The Force powers `id` knows (`spells.2da` rows, ascending): the one
    /// store `GetHasSpell`, the talent API and level-up use.
    #[must_use]
    pub fn known_powers(&self, id: EntityId) -> Vec<i32> {
        let mut v = self
            .sheet(id)
            .map(|s| s.progression.powers.clone())
            .unwrap_or_default();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Whether `id` knows the power.
    #[must_use]
    pub fn knows_power(&self, id: EntityId, spell: i32) -> bool {
        self.sheet(id)
            .is_some_and(|s| s.progression.powers.contains(&spell))
    }

    /// Teaches `id` a power (level-up, tools). `false` when it has no sheet
    /// or already knew it.
    pub fn learn_power(&mut self, id: EntityId, spell: i32) -> bool {
        let Some(s) = self.sheet_mut(id) else {
            return false;
        };
        if s.progression.powers.contains(&spell) {
            return false;
        }
        s.progression.powers.push(spell);
        true
    }

    /// Fills `id`'s Force points to `points`, raising its maximum to match
    /// when that is lower (tools: the cast bench). `false` when it has no
    /// sheet.
    pub fn fill_force_points(&mut self, id: EntityId, points: i32) -> bool {
        let Some(s) = self.sheet_mut(id) else {
            return false;
        };
        let points = points.max(0);
        s.max_force_points = s.max_force_points.max(points);
        s.force_points = points;
        true
    }

    /// The power in row `spell` of the profile's table.
    #[must_use]
    pub fn power(&self, spell: i32) -> Option<PowerRow> {
        power_row(self.rules.as_deref()?, spell)
    }

    /// The power in row `spell` as `caster` pays for it: the row of
    /// [`Self::power`] with its cost changed by the caster's alignment
    /// against the power's side (provisional;
    /// [`crate::alignment::adjusted_power_cost`]). Only the player and the
    /// party's members are adjusted (this replaces the
    /// Jedi-class rule): any other creature, and one
    /// without a sheet, pays the table's cost.
    #[must_use]
    ///
    /// With [`cotoroid_resources::GameTraits::force_adjust_cost`]
    /// (KotOR II) the cost is [`Self::forms_power_cost`] instead, for every
    /// caster.
    pub fn power_for(&self, caster: EntityId, spell: i32) -> Option<PowerRow> {
        let mut row = self.power(spell)?;
        if self.game.traits().force_adjust_cost {
            row.cost = self.forms_power_cost(caster, row.cost, row.side);
        } else if let Some(sheet) = self.sheet(caster)
            && (self.control.in_party(caster) || self.player() == Some(caster))
        {
            row.cost = crate::alignment::adjusted_power_cost(row.cost, row.side, sheet.good_evil);
        }
        Some(row)
    }

    /// Whether `id` has the Force points `spell` costs it now.
    #[must_use]
    pub fn can_afford(&self, id: EntityId, spell: i32) -> bool {
        // What the Force points must pay: the cost less the share hit
        // points pay under `EffectForceBody`.
        let cost = self.power_cost_split(id, spell).force;
        cost <= 0 || self.sheet(id).is_some_and(|s| s.force_points >= cost)
    }

    // ---- state ------------------------------------------------------------------

    /// Power counters (tooling).
    #[must_use]
    pub fn power_stats(&self) -> &PowerStats {
        &self.powers.stats
    }

    pub(crate) fn power_stats_mut(&mut self) -> &mut PowerStats {
        &mut self.powers.stats
    }

    /// What powers remember of `id`.
    #[must_use]
    pub fn caster_record(&self, id: EntityId) -> Option<&CasterRecord> {
        self.powers.casters.get(&id)
    }

    pub(crate) fn caster_record_mut(&mut self, id: EntityId) -> &mut CasterRecord {
        self.powers.casters.entry(id).or_default()
    }

    /// The mutable power state as data (what a save carries).
    #[must_use]
    pub fn power_snapshot(&self) -> PowerSnapshot {
        PowerSnapshot {
            casters: self
                .powers
                .casters
                .iter()
                .filter(|(id, _)| self.entities.contains_key(id))
                .map(|(k, v)| (*k, v.clone()))
                .collect(),
        }
    }

    /// Replaces the mutable power state by a snapshot of it; records of
    /// entities that do not exist are skipped (the count is returned).
    pub fn restore_powers(&mut self, snapshot: &PowerSnapshot) -> usize {
        self.powers.casters.clear();
        let mut skipped = 0;
        for (id, r) in &snapshot.casters {
            if self.entities.contains_key(id) {
                self.powers.casters.insert(*id, r.clone());
            } else {
                skipped += 1;
            }
        }
        skipped
    }

    /// The spell context of the innermost running script, when it is a
    /// power's impact script (or a script it runs with `ExecuteScript`).
    #[must_use]
    pub(crate) fn running_spell(&self) -> Option<SpellEvent> {
        self.script
            .as_deref()?
            .current_data()
            .spell
            .filter(|s| s.impact)
    }

    /// The power a new effect stores as its spell id: the one
    /// whose impact script is running, or the one of a spell event addressed
    /// to a creature while that creature's script runs; -1 otherwise. An
    /// event addressed to a door or placeable stamps nothing.
    pub(crate) fn effect_spell_stamp(&self) -> i32 {
        let Some(event) = self.script.as_deref().and_then(|s| s.current_data().spell) else {
            return -1;
        };
        let to_creature = || {
            event
                .target
                .and_then(|t| self.entities.get(&t))
                .is_some_and(|e| matches!(e.kind, EntityKind::Player | EntityKind::Creature))
        };
        if event.impact || to_creature() {
            event.spell
        } else {
            -1
        }
    }

    /// Counts an effect an impact script applied (ADR-0026 calls it for
    /// every effect that carries a spell id).
    pub(crate) fn note_impact_effect(&mut self, constructor: &str) {
        bump(&mut self.powers.stats.impact_effects, constructor);
    }

    /// The save DC of `id`'s powers (`GetSpellSaveDC`): 5 plus its total level in **every** class (each class at
    /// least 0), plus its Wisdom and Charisma modifiers, plus the highest
    /// Force Focus tier it has ([`FORCE_FOCUS_TIERS`]), plus what the power
    /// whose script is running adds itself ([`World::power_save_dc`]).
    /// The level is the effective one: the core models no level
    /// reduction, and KotOR II's multiplier sets raise it. An object without a sheet answers the game's
    /// default (`GameTraits::save_dc_without_creature`).
    #[must_use]
    pub fn spell_save_dc(&self, id: EntityId) -> i32 {
        self.power_save_dc(id, self.running_spell().map_or(-1, |s| s.spell))
    }

    /// [`World::spell_save_dc`] of `id` for the power `spell`, running or not
    /// (-1: none): KotOR II's Force Scream powers add 5.
    #[must_use]
    pub fn power_save_dc(&self, id: EntityId, spell: i32) -> i32 {
        let traits = self.game.traits();
        let Some(sheet) = self.sheet(id) else {
            return traits.save_dc_without_creature;
        };
        let scream = if traits.force_scream_dc != 0
            && FORCE_SCREAMS
                .iter()
                .any(|(name, row)| self.script_constant(name, *row) == spell)
        {
            traits.force_scream_dc
        } else {
            0
        };
        let levels = sheet.effective_level();
        let (wisdom, charisma) = self
            .derived(id)
            .map_or((0, 0), |d| (d.values.modifiers.wis, d.values.modifiers.cha));
        let focus = FORCE_FOCUS_TIERS
            .iter()
            .zip(traits.force_focus_dc)
            .filter(|((name, row), _)| self.has_feat(id, self.script_constant(name, *row)))
            .map(|(_, bonus)| bonus)
            .max()
            .unwrap_or(0);
        5i32.saturating_add(levels)
            .saturating_add(wisdom)
            .saturating_add(charisma)
            .saturating_add(focus)
            .saturating_add(scream)
    }

    // ---- queueing ---------------------------------------------------------------

    /// The cast action at the front of `id`'s queue, with its id.
    pub(crate) fn front_cast(&self, id: EntityId) -> Option<(ActionId, &CastAction)> {
        let q = self.script.as_deref()?.objects.get(&id)?.actions.front()?;
        match &q.action {
            Action::Cast(a) => Some((q.id, a)),
            _ => None,
        }
    }

    /// Queues a cast on `owner` (a script routine or a power talent).
    /// Refused, counted, when the owner is not a living creature or other
    /// entity, is not commandable, the power is not in the table, the
    /// caster does not know it (unless `bCheat`, a fake cast or an innate
    /// power that costs no Force points), or the
    /// target object does not exist. `via` names the routine for the
    /// counters. Returns whether it was queued.
    pub(crate) fn queue_cast(
        &mut self,
        owner: Option<ScriptObject>,
        spell: i32,
        target: Option<CastTarget>,
        flags: CastFlags,
        via: &str,
    ) -> bool {
        self.queue_cast_with_item(owner, spell, target, flags, via, None)
    }

    /// [`World::queue_cast`] of an item's power: the cast carries `item`
    /// (ADR-0030), so its charge or unit is spent when it takes effect.
    pub(crate) fn queue_cast_with_item(
        &mut self,
        owner: Option<ScriptObject>,
        spell: i32,
        target: Option<CastTarget>,
        flags: CastFlags,
        via: &str,
        item: Option<cotoroid_protocol::ItemId>,
    ) -> bool {
        let refuse = |w: &mut Self, reason: &str| {
            bump(&mut w.powers.stats.refused, reason);
            false
        };
        let Some(ScriptObject::Entity(caster)) = owner else {
            return refuse(self, "no_caster");
        };
        if !self.entities.contains_key(&caster) || self.is_dead(caster) {
            return refuse(self, "caster_dead_or_gone");
        }
        let Some(target) = target else {
            return refuse(self, "no_target");
        };
        if let CastTarget::Object(t) = target
            && !self.entities.contains_key(&t)
        {
            return refuse(self, "no_target");
        }
        let Some(row) = self.power(spell) else {
            return refuse(self, "unknown_power");
        };
        // (ADR-0028 amendment 10) A script's cast lands
        // on what it aimed at, a self-only power too; the player's order and
        // the party tactician keep the owner's refusal (amendment 8). Each
        // such cast is recorded so a run can see it. A fake cast is a show.
        if row.self_only && !flags.fake && target != CastTarget::Object(caster) {
            let turn = SelfOnlyTurn {
                tick: self.tick().0,
                caster,
                spell,
                aimed: target,
                via: via.to_owned(),
                script: self
                    .script
                    .as_deref()
                    .map(|s| s.current_script().to_string())
                    .unwrap_or_default(),
            };
            self.powers.stats.self_only_turned += 1;
            self.powers.stats.self_only_turns.push(turn);
        }
        // A power that costs no Force points (an item ability such as a grenade
        // throw, a plot power) is innate: nothing is learned, so a script can
        // make any creature use it. A cutscene throws a grenade this way.
        let innate = row.cost <= 0;
        if !flags.cheat
            && !flags.fake
            && !flags.unlearned
            && !innate
            && !self.knows_power(caster, spell)
        {
            return refuse(self, "not_known");
        }
        let commandable = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&caster))
            .map(|o| o.commandable);
        match commandable {
            Some(true) => {}
            Some(false) => {
                if let Some(s) = self.script.as_deref_mut() {
                    s.stats.refused_uncommandable += 1;
                }
                return refuse(self, "not_commandable");
            }
            None => return refuse(self, "no_queue"),
        }
        let id = self.next_action_id();
        // The first affordability check, at
        // admission: the whole pool (temporary and ordinary points) must
        // reach the cost, equality suffices. A refusal queues nothing,
        // deducts nothing and reports `CastFailed` under an action id that
        // is never queued. `bCheat` and fake casts are exempt. Nothing
        // is reserved; conjuration's completion checks again. An
        // instant cast is checked here too, and never pays.
        if !flags.cheat && !flags.fake {
            // The Force point share: `EffectForceBody` pays the rest
            // from hit points.
            let cost = self.power_cost_split(caster, spell).force;
            let had = self.sheet(caster).map_or(0, |s| s.force_points);
            if cost > 0 && had < cost {
                self.report_cast_failure(
                    id,
                    caster,
                    spell,
                    CastFailure::NotEnoughForcePoints { needed: cost, had },
                );
                self.caster_record_mut(caster).successful = Some(false);
                return refuse(self, "not_enough_force_points_at_admission");
            }
        }
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&caster))
        {
            let mut cast = CastAction::new(spell, target, flags);
            cast.item = item;
            o.actions.push_back(QueuedAction {
                id,
                action: Action::Cast(cast),
                started: false,
                user: false,
            });
        }
        bump(&mut self.powers.stats.queued, via);
        true
    }

    // ---- ends -------------------------------------------------------------------

    fn report_cast_failure(
        &mut self,
        action: ActionId,
        caster: EntityId,
        spell: i32,
        reason: CastFailure,
    ) {
        let tick = self.tick();
        bump(&mut self.powers.stats.failed, &failure_name(reason));
        self.out.push(CoreEvent::CastFailed {
            tick,
            action,
            caster,
            spell,
            reason,
        });
    }

    /// Reports the casts on `actor`'s queue that `remove` selects as failed
    /// (called before they are removed): `Cancelled(cause)`, or `CasterDead`
    /// for a death. A cast that has already taken effect, and so still holds
    /// its caster in the pose, is reported as `CastCut` instead (ADR-0028 amendment 6): nothing is refunded and the effect stands, but
    /// the frontend learns the pose is over.
    pub(crate) fn report_cast_ends(
        &mut self,
        actor: EntityId,
        reason: CastFailure,
        remove: &dyn Fn(&QueuedAction) -> bool,
    ) {
        let ended: Vec<(ActionId, i32, bool)> = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&actor))
            .map(|o| {
                o.actions
                    .iter()
                    .filter(|q| remove(q))
                    .filter_map(|q| match &q.action {
                        Action::Cast(a) => {
                            Some((q.id, a.spell, a.round.is_some_and(|r| r.impacted)))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (action, spell, impacted) in ended {
            if impacted {
                let tick = self.tick();
                bump(&mut self.powers.stats.cut, &failure_name(reason));
                self.out.push(CoreEvent::CastCut {
                    tick,
                    action,
                    caster: actor,
                    spell,
                    reason,
                });
            } else {
                self.report_cast_failure(action, actor, spell, reason);
            }
        }
    }

    fn store_cast(&mut self, actor: EntityId, id: ActionId, a: CastAction) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            .and_then(|o| o.actions.front_mut())
            && q.id == id
        {
            q.action = Action::Cast(a);
        }
    }

    fn pop_cast(&mut self, actor: EntityId, id: ActionId) {
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            && o.actions.front().is_some_and(|q| q.id == id)
        {
            o.actions.pop_front();
        }
    }

    /// Ends a started cast whose equipment is gone: a cast not yet in
    /// effect fails (nothing paid is refunded), one in effect is cut.
    fn abort_cast_missing_equipment(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &CastAction,
        round: CastRound,
        reason: CastFailure,
    ) {
        if round.impacted {
            self.pop_cast(actor, id);
            let tick = self.tick();
            bump(&mut self.powers.stats.cut, &failure_name(reason));
            self.out.push(CoreEvent::CastCut {
                tick,
                action: id,
                caster: actor,
                spell: a.spell,
                reason,
            });
            if let Some(Deferred::Steer { heading, gait }) = a.deferred {
                self.apply_deferred_steer(actor, heading, gait);
            }
        } else {
            self.fail_cast(actor, id, a, reason);
        }
    }

    fn fail_cast(&mut self, actor: EntityId, id: ActionId, a: &CastAction, reason: CastFailure) {
        self.pop_cast(actor, id);
        self.report_cast_failure(id, actor, a.spell, reason);
        if !a.flags.fake {
            self.caster_record_mut(actor).successful = Some(false);
        }
        if let Some(Deferred::Steer { heading, gait }) = a.deferred {
            self.apply_deferred_steer(actor, heading, gait);
        }
    }

    // ---- the action ---------------------------------------------------------------

    fn target_position(&self, a: &CastAction) -> Option<Position> {
        match a.target {
            CastTarget::Object(e) => self.entities.get(&e).map(|e| e.position),
            CastTarget::Location(l) => Some(l.position()),
        }
    }

    /// Why the caster's gear refuses the power
    /// now, if it does: [`CastFailure::MissingEquipment`] when it requires
    /// equipment the caster does not hold (a lightsaber for a saber throw),
    /// else [`CastFailure::ForbiddenEquipment`] when the caster wears
    /// equipment the row's `forbiditemmask` forbids (armour). An item's cast,
    /// a fake cast and `bCheat` (the unrestricted cast) skip it.
    pub(crate) fn equipment_refusal(
        &self,
        caster: EntityId,
        a: &CastAction,
    ) -> Option<CastFailure> {
        if a.item.is_some() || a.flags.cheat || a.flags.fake {
            return None;
        }
        self.equipment_refusal_for(caster, a.spell)
            .map(|r| match r {
                CastRefusal::MissingEquipment => CastFailure::MissingEquipment,
                _ => CastFailure::ForbiddenEquipment,
            })
    }

    /// The gear refusal of `spell` for `caster` as a player command reports
    /// it (`MissingEquipment` or `ForbiddenEquipment`); `None` when the gear
    /// allows it or the table has no such row.
    #[must_use]
    pub fn equipment_refusal_for(&self, caster: EntityId, spell: i32) -> Option<CastRefusal> {
        let row = self.power(spell)?;
        let bits = self.equipment_bits(caster);
        if row.require_mask & table::REQUIRE_LIGHTSABER != 0
            && bits & table::REQUIRE_LIGHTSABER == 0
        {
            return Some(CastRefusal::MissingEquipment);
        }
        if row.forbid_mask != 0 && row.forbid_mask & bits != 0 {
            return Some(CastRefusal::ForbiddenEquipment);
        }
        None
    }

    /// The equipment bits of `id` that a power's
    /// `requireitemmask` and `forbiditemmask` are read against: the union of
    /// [`Self::base_item_equipment_bits`] over everything equipped in slots 0
    /// to 17. Item properties never change a bit.
    #[must_use]
    pub fn equipment_bits(&self, id: EntityId) -> i32 {
        self.items
            .store
            .equipment(id)
            .into_iter()
            .filter(|(slot, _)| *slot <= EQUIPMENT_MASK_LAST_SLOT)
            .filter_map(|(_, item)| self.items.store.get(item))
            .fold(0, |bits, it| {
                bits | self.base_item_equipment_bits(it.base_item)
            })
    }

    /// The equipment bit a base item sets, from
    /// its `baseitems.2da` `itemtype`: 31 to 36 set bits 0 to 5, 39 to 41
    /// (the lightsabers) set [`table::REQUIRE_LIGHTSABER`]; any other type
    /// (robes, clothing, droid plating, hides, weapons) sets none.
    #[must_use]
    pub fn base_item_equipment_bits(&self, base_item: i32) -> i32 {
        match self
            .items
            .stat
            .table
            .get(base_item)
            .and_then(|r| r.item_type)
        {
            Some(t @ ITEM_TYPE_ARMOUR_FIRST..=ITEM_TYPE_ARMOUR_LAST) => {
                1 << (t - ITEM_TYPE_ARMOUR_FIRST)
            }
            Some(ITEM_TYPE_SABER_FIRST..=ITEM_TYPE_SABER_LAST) => table::REQUIRE_LIGHTSABER,
            _ => 0,
        }
    }

    /// The powers `owner` knows, in [`Self::known_powers`] order, that an item
    /// of `base_item` would forbid (the inventory card's warning).
    #[must_use]
    pub fn powers_blocked_by_armour(&self, owner: EntityId, base_item: i32) -> Vec<i32> {
        let bits = self.base_item_equipment_bits(base_item);
        if bits == 0 {
            return Vec::new();
        }
        self.known_powers(owner)
            .into_iter()
            .filter(|s| {
                self.power_for(owner, *s)
                    .is_some_and(|r| r.forbid_mask & bits != 0)
            })
            .collect()
    }

    /// Why a cast that has not started fails now, if it does.
    fn before_cast(&self, actor: EntityId, a: &CastAction) -> Option<CastFailure> {
        if self.is_dead(actor) {
            return Some(CastFailure::CasterDead);
        }
        // No required equipment, or forbidden equipment worn, no cast.
        if let Some(why) = self.equipment_refusal(actor, a) {
            return Some(why);
        }
        // psychic static stops a Force power, not an item's use.
        if a.item.is_none() && self.is_silenced(actor) {
            return Some(CastFailure::Silenced);
        }
        // Gone, or no use of it left.
        if let Some(item) = a.item
            && !self.item_activation_spells(item).contains(&a.spell)
        {
            return Some(CastFailure::ItemGone);
        }
        if let CastTarget::Object(t) = a.target {
            if !self.entities.contains_key(&t) {
                return Some(CastFailure::TargetGone);
            }
            if t != actor && self.is_dead(t) {
                return Some(CastFailure::TargetDead);
            }
        }
        None
    }

    /// Phase 2: one step of the cast at the front of `owner`'s queue (see
    /// the module docs).
    pub(crate) fn step_cast(&mut self, owner: ScriptObject, id: ActionId, mut a: CastAction) {
        let ScriptObject::Entity(actor) = owner else {
            if let Some(o) = self.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
                o.actions.pop_front();
            }
            return;
        };
        let now = self.now();
        if let Some(mut round) = a.round {
            // The equipment is checked again every tick of the
            // action: a cast that lost it ends here, where it stands.
            if let Some(why) = self.equipment_refusal(actor, &a) {
                self.abort_cast_missing_equipment(actor, id, &a, round, why);
                return;
            }
            // The later cues of the caster's sequence due in this tick;
            // the conjure was emitted when the cast started.
            let due: Vec<CastCue> = if now > round.start {
                let row = self.power(a.spell);
                self.later_cues(actor, &a, &round, row.as_ref())
                    .into_iter()
                    .filter(|c| c.tick == now)
                    .collect()
            } else {
                Vec::new()
            };
            if round.pay_tick.is_some_and(|t| now >= t) {
                if !self.pay_for_cast(actor, id, &a, &mut round) {
                    return;
                }
                a.round = Some(round);
            }
            if !round.impacted
                && round.release_tick.is_some_and(|t| now >= t)
                && !self.release_throw(actor, id, &mut a, &mut round)
            {
                return;
            }
            if !round.impacted && now >= round.impact_tick {
                round.impacted = true;
                a.round = Some(round);
                self.store_cast(actor, id, a.clone());
                let out_mark = self.out.len();
                self.take_effect(actor, id, &a, round);
                self.power_victim_reactions(actor, &a, out_mark);
                // The impact script may have changed the caster's queue.
                match self.front_cast(actor) {
                    Some((front, now_a)) if front == id => a = now_a.clone(),
                    _ => {
                        for cue in &due {
                            self.emit_cast_cue(actor, cue);
                        }
                        return;
                    }
                }
            }
            for cue in &due {
                self.emit_cast_cue(actor, cue);
            }
            if now >= round.end_tick {
                self.end_cast(actor, id, &a);
                return;
            }
            self.store_cast(actor, id, a);
            return;
        }
        if let Some(reason) = self.before_cast(actor, &a) {
            self.fail_cast(actor, id, &a, reason);
            return;
        }
        let row = self.power_for(actor, a.spell);
        let (Some(here), Some(there)) = (
            self.entities.get(&actor).map(|e| e.position),
            self.target_position(&a),
        ) else {
            self.fail_cast(actor, id, &a, CastFailure::TargetGone);
            return;
        };
        let range = row.as_ref().and_then(|r| match r.range_mm {
            Some(m) => Some(self.cast_range_mm(actor, &a, m)),
            None if r.personal_range => self.personal_range_mm(actor, &a),
            None => None,
        });
        // A large creature's body keeps the caster off (ADR-0015 amendment 33).
        let range = range.map(|r| match a.target.object() {
            Some(t) => self.past_bodies_mm(actor, t, r),
            None => r,
        });
        let self_target = a.target.object() == Some(actor);
        // (provisional) A thrown item (an item's hostile
        // power) needs a clear line from the thrower to the object or the
        // point, as a ranged attack does (ADR-0022 amendment 8): in range
        // behind a wall or a closed door, the thrower walks round to get
        // one, or the throw fails `Unreachable`.
        // An instant cast checks no range and never walks.
        let in_range =
            a.flags.instant || self_target || range.is_none_or(|r| within(here, there, r));
        let clear = self.throw_line_clear(actor, &a, row.as_ref());
        if in_range && !clear {
            self.powers.stats.throw_blocked_ticks += 1;
        }
        if in_range && clear {
            // (ADR-0047) A released round's old end paces a cast as it does
            // the next round, so a release never gains time.
            // An item of a known family does not wait: it
            // runs inside the round.
            if !a.flags.instant
                && !a.flags.fake
                && self.cast_item_clock(&a, row.as_ref()).is_none()
                && self
                    .combat
                    .next_round_at
                    .get(&actor)
                    .is_some_and(|&at| self.now() < at)
            {
                self.combat.stats.round_gate_waits += 1;
                self.store_cast(actor, id, a);
                return;
            }
            // Nothing is checked or paid at the
            // start: a cast that pays checks again and pays when its
            // conjuration completes (`CastRound::pay_tick`). `bCheat`, fake
            // and instant casts pay nothing.
            let cost = if a.flags.cheat || a.flags.fake || a.flags.instant {
                0
            } else {
                row.as_ref().map_or(0, |r| r.cost)
            };
            a.plans = 0;
            // (ADR-0028, amendment "an instant cast restarts a started round") Where the game has it
            // (`GameTraits::instant_cast_restarts_round`), an instant cast
            // reaching execution while the caster's round is started
            // re-initiates it: the clock resets to the instant cast's
            // 1,500 ms, not the old round's end.
            let now = self.now();
            if a.flags.instant
                && self.game.traits().instant_cast_restarts_round
                && let Some(at) = self.combat.next_round_at.get_mut(&actor)
                && *at > now
            {
                *at = now.saturating_add(INSTANT_COOLDOWN_TICKS);
            }
            self.start_cast(actor, id, &mut a, row.as_ref(), cost);
            // An instant cast (or one whose times are zero) takes effect in
            // its first step.
            self.step_started(actor, id, a);
            return;
        }
        let Some(range) = range else {
            return;
        };
        let goal = ApproachGoal {
            target: a.target.object(),
            there,
            range,
            stop: SteerStopReason::Cast,
            chase: true,
            reach_across: false,
        };
        match self.approach_step(actor, id, goal, &mut a.approach, &mut a.plans) {
            ApproachStep::Walking | ApproachStep::Planned => self.store_cast(actor, id, a),
            ApproachStep::Unreachable => {
                self.fail_cast(actor, id, &a, CastFailure::Unreachable);
            }
        }
    }

    /// The reach of a `P` power aimed at another creature:
    /// touch ([`table::TOUCH_MM`]) plus each creature's personal space less
    /// 0.1 m, never below 0. `None` (no reach, no approach) when the aim is
    /// the caster, a place, or a creature that is gone.
    fn personal_range_mm(&self, actor: EntityId, a: &CastAction) -> Option<i64> {
        let target = a.target.object().filter(|t| *t != actor)?;
        let part = |id: EntityId| {
            let space = self.sheet(id).zip(self.rules()).map_or(0, |(s, rules)| {
                crate::placement::placement_radius_mm(rules, s.appearance)
            });
            space - RANGE_RADIUS_ALLOWANCE_MM
        };
        Some(
            table::TOUCH_MM
                .saturating_add(part(actor))
                .saturating_add(part(target))
                .max(0),
        )
    }

    /// The reach of a power of `range` mm cast by `actor` as `a` aims it:
    /// the range plus each creature's radius less
    /// [`RANGE_RADIUS_ALLOWANCE_MM`] (the target's only for a creature
    /// target), never below 0. An item's cast keeps the table's range.
    fn cast_range_mm(&self, actor: EntityId, a: &CastAction, range: i64) -> i64 {
        if a.item.is_some() {
            return range;
        }
        let part = |id: EntityId| {
            self.body_radius_mm(id)
                .map_or(0, |r| r - RANGE_RADIUS_ALLOWANCE_MM)
        };
        let target = a.target.object().map_or(0, part);
        range
            .saturating_add(part(actor))
            .saturating_add(target)
            .max(0)
    }

    /// The cast's conjuration has completed: the cost
    /// is checked again and paid, temporary points first, neither balance
    /// below zero; nothing later checks or undoes it. Without the
    /// points the cast fails `NotEnoughForcePoints` and costs nothing.
    /// Returns whether the cast goes on.
    ///
    /// The research also aborts a paid cast, with no refund, when the caster holds a
    /// spell-failure effect. No such effect exists here: the script language
    /// has no constructor for one (only the `EFFECT_TYPE_*` constant), so no
    /// content can make one, and psychic static stops a cast
    /// before it starts instead.
    fn pay_for_cast(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &CastAction,
        round: &mut CastRound,
    ) -> bool {
        round.pay_tick = None;
        // The split is read now, so that the check and the payment
        // agree: hit points may have changed since the cast began.
        let split = self.force_cost_split(actor, round.cost);
        let had = self.sheet(actor).map_or(0, |s| s.force_points);
        if had < split.force {
            self.fail_cast(
                actor,
                id,
                a,
                CastFailure::NotEnoughForcePoints {
                    needed: split.force,
                    had,
                },
            );
            return false;
        }
        self.pay_vitality(actor, split.vitality);
        self.spend_force_points(actor, split.force);
        true
    }

    /// Processes the release of a thrown item: a
    /// target that is no longer valid fails the cast with the item unspent;
    /// otherwise the unit is spent, the distance to the resolved position is
    /// measured and the impact is scheduled. Returns whether the cast goes
    /// on.
    fn release_throw(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &mut CastAction,
        round: &mut CastRound,
    ) -> bool {
        if let Some(reason) = self.before_cast(actor, a) {
            self.fail_cast(actor, id, a, reason);
            return false;
        }
        let (Some(here), Some(there)) = (
            self.entities.get(&actor).map(|e| e.position),
            self.target_position(a),
        ) else {
            self.fail_cast(actor, id, a, CastFailure::TargetGone);
            return false;
        };
        let d = throw::distance_mm(here, there);
        self.item_cast_effect(actor, id, a);
        round.release_tick = None;
        round.released = true;
        round.dest = Some(there);
        round.impact_tick = self.now().saturating_add(throw::flight_ticks(d));
        // The grenade is in the air: its impact no longer belongs to the cast
        // (an interrupt, a script clear or the thrower's death cannot stop it) but to a job that falls due on the scheduled tick.
        round.impacted = true;
        a.round = Some(*round);
        self.store_cast(actor, id, a.clone());
        self.queue_job(
            round.impact_tick,
            Job::GrenadeImpact {
                actor,
                action: id,
                cast: Box::new(a.clone()),
            },
        );
        true
    }

    /// A released throw lands (the job of [`Self::release_throw`]), whatever
    /// its thrower has done since. **Provisional:** a thrower that was
    /// destroyed meanwhile (not merely dead) no longer exists to be
    /// `OBJECT_SELF`, and the engine drops the continuations of a destroyed
    /// caller; a grenade in the air is no continuation, so the blast runs
    /// with the module as `OBJECT_SELF` instead. A dead thrower is still an
    /// entity and throws as before.
    pub(crate) fn grenade_lands(&mut self, actor: EntityId, id: ActionId, a: &CastAction) {
        let Some(round) = a.round else {
            return;
        };
        let out_mark = self.out.len();
        self.take_effect(actor, id, a, round);
        self.power_victim_reactions(actor, a, out_mark);
    }

    /// The rest of the starting step: the payment, the impact and the end
    /// when they are due at once.
    fn step_started(&mut self, actor: EntityId, id: ActionId, a: CastAction) {
        let now = self.now();
        match a.round {
            Some(r)
                if r.impact_tick <= now
                    || r.end_tick <= now
                    || r.pay_tick.is_some_and(|t| t <= now) =>
            {
                self.store_cast(actor, id, a.clone());
                self.step_cast(ScriptObject::Entity(actor), id, a);
            }
            _ => self.store_cast(actor, id, a),
        }
    }

    /// The clock of the item this cast uses; `None` for a
    /// Force power, an instant or fake cast and an item outside the
    /// research's families (a thrown one among them).
    fn cast_item_clock(&self, a: &CastAction, row: Option<&PowerRow>) -> Option<ItemClock> {
        if a.flags.instant || a.flags.fake {
            return None;
        }
        let base = self.item(a.item?)?.base_item;
        self.item_clock(base, row.map_or(0, |r| r.cast_ticks))
    }

    /// Whether the cast is the power of an item its caster wears, used on
    /// the caster itself (an energy shield).
    fn worn_on_self(&self, actor: EntityId, a: &CastAction) -> bool {
        a.target.object() == Some(actor)
            && a.item.and_then(|i| self.item(i)).is_some_and(|i| {
                matches!(
                    i.location,
                    crate::items::store::ItemLocation::Equipped { owner, .. } if owner == actor
                )
            })
    }

    fn start_cast(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &mut CastAction,
        row: Option<&PowerRow>,
        cost: i32,
    ) {
        let tick = self.tick();
        let now = tick.0;
        // (KotOR II) A duel's conditions read the cast.
        self.forfeit_on_cast(actor, a.item, a.flags.fake);
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
        // Face the target at once, as an attack does.
        if let (Some(h), Some(t)) = (
            self.entities.get(&actor).map(|e| e.position),
            self.target_position(a),
        ) && let Some(f) = facing_from_direction(t.x_mm - h.x_mm, t.y_mm - h.y_mm)
            && let Some(e) = self.entities.get_mut(&actor)
        {
            e.facing = f;
        }
        let (conj, cast, catch) = match (a.flags.instant, row) {
            (true, _) | (false, None) => (0, 0, 0),
            (false, Some(r)) => (r.conjure_ticks, r.cast_ticks, r.catch_ticks),
        };
        let all = conj.saturating_add(cast).saturating_add(catch);
        // (offset of the effect, span, offset of the payment)
        let (effect_at, span, pay_at) = if a.flags.instant {
            // At once, then a 1,500 ms action round.
            (0, INSTANT_COOLDOWN_TICKS, None)
        } else if a.item.is_none() {
            // Paid as conjuration completes, the
            // effect on the next tick, the action over when the three
            // phases are.
            let span = all.max(1);
            let effect_at = conj.saturating_add(1).min(span - 1);
            (effect_at, span, (cost > 0).then_some(conj.min(effect_at)))
        } else if let Some(clock) = self.cast_item_clock(a, row) {
            // Measured from its own start, also inside a
            // running round; with none running the use starts one, which
            // paces the next attack or power.
            let running = self
                .combat
                .next_round_at
                .get(&actor)
                .is_some_and(|&at| at > now);
            if !running {
                self.combat
                    .next_round_at
                    .insert(actor, now.saturating_add(ROUND_TICKS));
            }
            let span = clock.total.max(1);
            (clock.effect.min(span - 1), span, None)
        } else {
            // Another item's cast (ADR-0030): its old times, but
            // a worn item's power on its wearer takes effect as a Force
            // power does (provisional): the stock AI's other
            // decisions of the same sighting clear the queue within a second.
            let span = all.max(ROUND_TICKS);
            let effect_at = if self.worn_on_self(actor, a) {
                conj.saturating_add(1)
            } else {
                conj.saturating_add(cast)
            };
            (effect_at.min(span - 1), span, None)
        };
        let mut round = CastRound {
            start: now,
            impact_tick: now.saturating_add(effect_at),
            end_tick: now.saturating_add(span - 1),
            cost,
            impacted: false,
            release_tick: None,
            released: false,
            dest: None,
            pay_tick: pay_at.map(|p| now.saturating_add(p)),
        };
        // A thrown item releases after 700 or 800 ms and
        // lands after a flight that depends on the distance; this is the
        // estimate from the start (the release measures again). An instant
        // or fake cast has no release.
        if !a.flags.instant
            && !a.flags.fake
            && a.item.is_some_and(|i| self.item_is_thrown(i))
            && Self::is_thrown(a, row)
            && let (Some(here), Some(there)) = (
                self.entities.get(&actor).map(|e| e.position),
                self.target_position(a),
            )
        {
            let d = throw::distance_mm(here, there);
            let release = now.saturating_add(throw::release_ticks(d));
            round.release_tick = Some(release);
            round.impact_tick = release.saturating_add(throw::flight_ticks(d));
        }
        a.round = Some(round);
        let hostile = row.is_some_and(|r| r.hostile);
        if !a.flags.fake {
            *self.powers.stats.started.entry(a.spell).or_insert(0) += 1;
            let rec = self.caster_record_mut(actor);
            rec.last_power = Some(a.spell);
            rec.last_target = a.target.object();
            rec.last_location = a.target.location();
            rec.last_action_cast = true;
            rec.current_spell = Some(a.spell);
            if hostile
                && let Some(t) = a.target.object()
                && t != actor
                && self
                    .entities
                    .get(&t)
                    .is_some_and(|e| crate::combat::fights(e.kind))
            {
                let until = round.end_tick.saturating_add(IN_COMBAT_TICKS);
                for who in [actor, t] {
                    let c = self.combatant_mut(who);
                    c.combat_until = Some(c.combat_until.map_or(until, |u| u.max(until)));
                    c.fake_until = None;
                }
            }
        } else {
            self.powers.stats.fake += 1;
        }
        let conjure = self.conjure_cue(actor, &round, row);
        self.emit_cast_cue(actor, &conjure);
        self.out.push(CoreEvent::CastStarted {
            tick,
            action: id,
            caster: actor,
            spell: a.spell,
            target: a.target.object(),
            location: a.target.location().map(|l| l.position()),
            cost,
            impact_tick: Tick(round.impact_tick),
            end_tick: Tick(round.end_tick),
            fake: a.flags.fake,
        });
    }

    /// (ADR-0047 section 2) An item's power takes effect in the command
    /// phase: no `CastStarted`, no action, no range check and nothing done
    /// to any queue, round or order. What is left is the effect step of an
    /// ordinary cast, so the charge, the hook and the impact script are the
    /// same. A failure is reported as a cast's is, and spends nothing.
    /// Returns whether the power took effect.
    pub(crate) fn free_cast(&mut self, actor: EntityId, id: ActionId, a: &CastAction) -> bool {
        if let Some(reason) = self.before_cast(actor, a) {
            self.report_cast_failure(id, actor, a.spell, reason);
            return false;
        }
        let now = self.now();
        *self.powers.stats.started.entry(a.spell).or_insert(0) += 1;
        let rec = self.caster_record_mut(actor);
        rec.last_power = Some(a.spell);
        rec.last_target = a.target.object();
        rec.last_location = a.target.location();
        rec.last_action_cast = true;
        rec.current_spell = Some(a.spell);
        let round = CastRound {
            start: now,
            impact_tick: now,
            end_tick: now,
            cost: 0,
            impacted: true,
            release_tick: None,
            released: false,
            dest: None,
            pay_tick: None,
        };
        let out_mark = self.out.len();
        self.take_effect(actor, id, a, round);
        self.power_victim_reactions(actor, a, out_mark);
        true
    }

    /// The power takes effect: the impact script runs (see the module docs;
    /// the points were paid at conjuration).
    fn take_effect(&mut self, actor: EntityId, id: ActionId, a: &CastAction, round: CastRound) {
        let tick = self.tick();
        let completed = |w: &mut Self, spent: i32, ran: bool| {
            let force_points = w.sheet(actor).map_or(0, |s| s.force_points);
            w.out.push(CoreEvent::CastCompleted {
                tick,
                action: id,
                caster: actor,
                spell: a.spell,
                target: a.target.object(),
                location: a.target.location().map(|l| l.position()),
                spent,
                force_points,
                impact_ran: ran,
            });
        };
        if a.flags.fake {
            completed(self, 0, false);
            return;
        }
        // No Force point check here: the cost was paid when
        // conjuration completed, and a later drain neither cancels the cast
        // nor undoes the payment.
        if let CastTarget::Object(t) = a.target
            && !self.entities.contains_key(&t)
        {
            self.report_cast_failure(id, actor, a.spell, CastFailure::TargetGone);
            self.caster_record_mut(actor).successful = Some(false);
            return;
        }
        // An item's cast needs its item at the effect too (ADR-0030).
        // (A released throw has spent it already.)
        // And a use of it left.
        if let Some(item) = a.item
            && !round.released
            && !self.item_activation_spells(item).contains(&a.spell)
        {
            self.use_stats.items_gone += 1;
            self.report_cast_failure(id, actor, a.spell, CastFailure::ItemGone);
            self.caster_record_mut(actor).successful = Some(false);
            return;
        }
        self.caster_record_mut(actor).successful = Some(true);
        *self.powers.stats.completed.entry(a.spell).or_insert(0) += 1;
        let row = self.power(a.spell);
        let program = row
            .as_ref()
            .and_then(|r| r.impact_script.as_ref())
            .and_then(|name| {
                self.script
                    .as_deref()
                    .and_then(|s| s.engine.program(name).cloned())
            });
        completed(self, round.cost, program.is_some());
        // A saber throw marks its caster for 3.0 s.
        if row
            .as_ref()
            .is_some_and(|r| r.require_mask & table::REQUIRE_LIGHTSABER != 0)
        {
            self.apply_throw_marker(actor, a.spell);
        }
        // An item's charge or unit goes now, and the module's activation hook
        // is queued (ADR-0030); the impact script runs next.
        if !round.released {
            self.item_cast_effect(actor, id, a);
        }
        let Some(program) = program else {
            *self.powers.stats.impact_missing.entry(a.spell).or_insert(0) += 1;
            return;
        };
        bump(
            &mut self.powers.stats.impact_scripts,
            &program.script().name.clone(),
        );
        self.begin_blast_record();
        let data = EventData {
            spell: Some(SpellEvent {
                spell: a.spell,
                caster: Some(actor),
                target: a.target.object(),
                // A released throw lands where it was aimed.
                location: a.target.location().or_else(|| {
                    round.dest.map(|p| LocationValue {
                        x_mm: p.x_mm,
                        y_mm: p.y_mm,
                        z_mm: p.z_mm,
                        facing: 0,
                    })
                }),
                harmful: row.as_ref().is_some_and(|r| r.hostile),
                impact: true,
            }),
            ..EventData::default()
        };
        let caller = if self.entities.contains_key(&actor) {
            ScriptObject::Entity(actor)
        } else {
            ScriptObject::Module
        };
        let _ = self.run_program(&program, None, caller, ScriptSource::Spell(a.spell), data);
    }

    /// The victims of a power or grenade that took effect react (B3 of the
    /// combat-feel review, ADR-0036 amendment 1). A victim is a creature
    /// other than the caster that the impact script damaged in this step
    /// (`Damaged` events from `out_mark` on, caused by an effect of the
    /// caster); it plays the generic damage reaction at once, unless it is
    /// dead, staged or busy. Powers that deal no damage show no reaction.
    fn power_victim_reactions(&mut self, caster: EntityId, a: &CastAction, out_mark: usize) {
        if a.flags.fake {
            return;
        }
        let victims: std::collections::BTreeSet<EntityId> = self
            .out
            .get(out_mark..)
            .unwrap_or_default()
            .iter()
            .filter_map(|e| match e {
                CoreEvent::Damaged {
                    target,
                    source: Some(source),
                    cause: cotoroid_protocol::DamageCause::Effect,
                    amount,
                    ..
                } if *source == caster && *target != caster && *amount > 0 => Some(*target),
                _ => None,
            })
            .collect();
        let tick = self.tick();
        for victim in victims {
            if let Ok(rx) = self.schedule_reaction(
                crate::combat::ReactionOrigin::Power,
                victim,
                "",
                true,
                0,
                false,
            ) && rx.start_tick == tick
            {
                self.out.push(CoreEvent::AnimationStarted {
                    tick,
                    entity: victim,
                    animation: rx.clip,
                    looping: false,
                    speed_milli: 1000,
                    ticks: Some(rx.ticks),
                });
            }
        }
    }

    /// Spends `amount` Force points of `id`: the sheet's current points
    /// (which hold temporary points, ADR-0026), and the temporary points of
    /// its effects first, in effect order; a spent effect leaves
    /// (`Depleted`) **alone**: the rest of its link stays (so K1CP's boss buff keeps its ability increases). Spent temporary
    /// hit points and Force shields still end their whole link.
    pub(crate) fn spend_force_points(&mut self, id: EntityId, amount: i32) {
        if amount <= 0 {
            return;
        }
        if let Some(s) = self.sheet_mut(id) {
            s.force_points = s.force_points.saturating_sub(amount).max(0);
        }
        *self.powers.stats.points_by_caster.entry(id).or_insert(0) += i64::from(amount);
        self.powers.stats.points_spent += i64::from(amount);
        let mut left = amount;
        let mut spent = Vec::new();
        if let Some(list) = self.effects.lists.get_mut(&id) {
            for e in list.iter_mut() {
                if left <= 0 {
                    break;
                }
                if let EffectKind::TemporaryForcePoints { remaining, .. } = &mut e.kind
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
        }
        for e in spent {
            self.remove_effect_alone(id, e, cotoroid_protocol::EffectEnd::Depleted);
        }
    }

    /// The cast's last tick: the action ends, the caster's end-of-round
    /// hook is queued when it is in combat, and a waiting steer
    /// starts.
    fn end_cast(&mut self, actor: EntityId, id: ActionId, a: &CastAction) {
        // An item's action is over
        // before the round it runs in: the hook waits for the round's end.
        let round_end = a
            .item
            .and_then(|_| self.combat.next_round_at.get(&actor).copied())
            .map_or(0, |at| at.saturating_sub(1));
        self.pop_cast(actor, id);
        if !a.flags.fake && self.in_combat(actor) {
            self.queue_hook_at(round_end, actor, ScriptHook::EndRound);
        }
        if let Some(Deferred::Steer { heading, gait }) = a.deferred {
            self.apply_deferred_steer(actor, heading, gait);
        }
    }

    // ---- events -------------------------------------------------------------------

    /// `SignalEvent(oObject, EventSpellCastAt(oCaster, nSpell, bHarmful))`:
    /// the object's `OnSpellCastAt` hook runs at once, nested in the
    /// signalling script (as a user-defined event does), with the caster,
    /// the power and the harm flag in its event data.
    pub(crate) fn signal_spell_cast_at(
        &mut self,
        target: ScriptObject,
        caster: Option<EntityId>,
        spell: i32,
        harmful: bool,
    ) {
        self.powers.stats.cast_at_signalled += 1;
        // Delivered to a creature, the event sets its current spell whether
        // or not it has a script to answer it.
        if let ScriptObject::Entity(e) = target
            && self
                .entities
                .get(&e)
                .is_some_and(|x| matches!(x.kind, EntityKind::Player | EntityKind::Creature))
        {
            self.caster_record_mut(e).current_spell = Some(spell);
        }
        let has_hook = self
            .script
            .as_deref()
            .and_then(|s| s.obj(target))
            .is_some_and(|o| o.hooks.contains_key(&ScriptHook::SpellCastAt));
        if !has_hook {
            return;
        }
        self.powers.stats.cast_at_fired += 1;
        self.fire_hook(
            target,
            ScriptHook::SpellCastAt,
            EventData {
                spell: Some(SpellEvent {
                    spell,
                    caster,
                    target: match target {
                        ScriptObject::Entity(e) => Some(e),
                        _ => None,
                    },
                    location: None,
                    harmful,
                    impact: false,
                }),
                ..EventData::default()
            },
        );
    }
}

/// A module transition (ADR-0023): the player's power record and the
/// counters travel with the player.
pub(crate) fn carry_over(new: &mut World, old: &mut World) {
    new.powers.stats = std::mem::take(&mut old.powers.stats);
    if let (Some(p_new), Some(p_old)) = (new.player(), old.player()) {
        match old.powers.casters.remove(&p_old) {
            Some(r) => {
                new.powers.casters.insert(p_new, r);
            }
            None => {
                new.powers.casters.remove(&p_new);
            }
        }
    }
}

/// Why a queued cast ends when the queue is cleared for `reason` (the
/// attack end of the same clearing).
#[must_use]
pub(crate) const fn failure_for(reason: cotoroid_protocol::AttackEndReason) -> CastFailure {
    match reason {
        cotoroid_protocol::AttackEndReason::Cancelled(c) => CastFailure::Cancelled(c),
        cotoroid_protocol::AttackEndReason::ActorDead => CastFailure::CasterDead,
        _ => CastFailure::Cancelled(CancelCause::ClearAllActions),
    }
}
