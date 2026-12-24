// SPDX-License-Identifier: GPL-3.0-or-later

//! Stealth mode (ADR-0024 amendments 7, 8 and 13,
//! `specs/perception.md` section 9). Every value that the content does not
//! give is provisional.
//!
//! * **Who can enter.** A living creature with ranks in the Stealth skill
//!   **and** a worn stealth field generator: an item of the stealth unit's
//!   base item ([`GENERATOR_BASE_ITEM_LABEL`], read from `baseitems.2da`),
//!   or one with the activation property whose power is the cloaking device
//!   ([`GENERATOR_SPELL_LABEL`], read from `spells.2da`). In KotOR II a
//!   Force Camouflage power or the Personal Cloaking Shield feat stands in
//!   for both (`GameTraits::stealth_without_ranks`). Not while in combat or
//!   in a conversation. Leaving is always allowed. Entering engages Solo Mode and the followers stop
//!   following; leaving leaves Solo Mode as it is, on, and does not restore
//!   the earlier state (confidence low).
//! * **Movement.** A stealthed creature's run speed is limited to its walk
//!   speed.
//! * **What breaks it.** The creature's own attack, being damaged, its own
//!   entry into combat, a conversation that starts with it, and death.
//!   Ordinary movement and mundane tasks (skill use) coexist with stealth;
//!   combat that involves another member, or goes on nearby without it, does
//!   not cancel it.
//! * **Module change.** The party arrives out of stealth, without an event;
//!   Solo Mode stays on and the followers stay where they are placed. The
//!   earlier Solo state is not restored ([`World::stealth_leave_area`]).
//! * **Detection (v0.5.0).** The observer evaluates the target, sight and hearing each on their own. Sight needs
//!   the target within the observer's sight range with a clear line (eye
//!   height 1 m); hearing needs it within the hearing range (eye height
//!   1.5 m, no line needed). Each sense scores
//!   `stealth_term + awareness + observer roll + terms` (see
//!   [`World::stealth_sense_scores`]) and detects at 1 or more. The target's
//!   rolls are 11..20, the observer's 1..20 (1..10 and half Awareness while
//!   it moves in detect mode 0); every roll is held for 20 s per creature
//!   ([`STEALTH_ROLL_HOLD_TICKS`]). An active observer evaluates every
//!   300..699 ms (its own seeded timer, [`ScanRecord`]); the perception pass
//!   reads the last result. A creature already perceived stays perceived.
//!   Dice come from a hash of the world's seed, the creature and its 20 s
//!   window, so they need no saved stream (ADR-0051).
//! * **Stealth XP.** The area's pool (`SetMaxStealthXP`, the area file's
//!   `StealthXPCurrent` on a fresh entry), the enabled flag and the
//!   decrement (`SetStealthXPDecrement`); `AwardStealthXP` gives the pool
//!   when enabled and empties it. The pool is the area's own and is kept
//!   with it: returning to an area does not refill it.
//!   A hostile observer that newly sees a party creature in an area with
//!   stealth XP enabled arms a 6 s countdown of its own; when it runs out,
//!   or an attack on a party creature makes it due, the decrement is taken
//!   at the observer's next update.

use std::collections::BTreeSet;

use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, Gait, PlayContext, Position, RejectReason, StealthCause,
    StealthRefusal,
};
use serde::{Deserialize, Serialize};

use crate::faction::Hostility;
use crate::world::{World, to_mm3};

/// The label of the base item stealth field generators are made of. The
/// belts of both games carry no activation property: the base item alone
/// marks them (ADR-0024 amendment 23).
pub const GENERATOR_BASE_ITEM_LABEL: &str = "stealth_unit";
/// The label of the cloaking device power, which an item's activation
/// property may name instead.
pub const GENERATOR_SPELL_LABEL: &str = "item_ability_cloaking_device";
/// How long a creature's cached stealth and detection rolls are held before
/// they change: 20 s.
pub const STEALTH_ROLL_HOLD_TICKS: u64 = 20 * crate::survival::TICKS_PER_SECOND;
/// Eye height added for the sight line: 1 m.
pub const SIGHT_EYE_MM: i64 = 1_000;
/// Eye height added for the hearing line: 1.5 m.
pub const HEARING_EYE_MM: i64 = 1_500;
/// The shortest gap between two evaluations of an active observer: 300 ms.
pub const SCAN_MIN_MS: u64 = 300;
/// The jitter added to it: `uniform(0..399)` ms, so 300..699 ms in all.
pub const SCAN_JITTER_MS: u64 = 400;
/// Hearing succeeds at once when the TARGET's effective Stealth is 0 (a
/// target without the skill gains nothing from being stealthed; stealth
/// mode 0 is no stealth at all and is never evaluated here). ADR-0024
/// amendment 22.
pub const HEARING_AUTO_WHEN_TARGET_UNSKILLED: bool = true;

/// Stealth counters (not saved, not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StealthStats {
    /// Stealth mode entered.
    pub entered: u64,
    /// Stealth mode left, by cause name.
    pub left: std::collections::BTreeMap<&'static str, u64>,
    /// Opposed evaluations made (one per observer, target and scan).
    pub rolls: u64,
    /// Rolls that detected.
    pub detections: u64,
    /// Countdowns armed.
    pub countdowns_armed: u64,
    /// Stealth XP deductions applied.
    pub deductions: u64,
    /// Areas whose file set the stealth experience pool on a fresh entry (D7).
    pub area_xp_applied: u64,
    /// Area values that were negative or out of range and were clamped (D7).
    pub area_xp_clamped: u64,
}

/// The length of the observer countdown: 6 s at 60 ticks per second.
pub const DETECTION_COUNTDOWN_TICKS: u64 = 360;

/// An observer-side stealth XP countdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Countdown {
    pub(crate) observer: EntityId,
    /// The tick the countdown runs out.
    pub(crate) ends: u64,
    /// An attack on a party creature made the deduction due at the
    /// observer's next update.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) due: bool,
}

/// The stealth experience an area file declares (D7). Each area has its own
/// pool: the first entry sets the pool from these values (and `StealthXPCurrent`)
/// and a script may override them after; returning to the area keeps what is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaStealthXp {
    /// `StealthXPEnabled`.
    pub enabled: bool,
    /// `StealthXPMax`: the pool the area starts with.
    pub max: i32,
    /// `StealthXPLoss`: taken for a detection (the decrement).
    pub loss: i32,
}

/// The stealth state of a world (saved, left out while default).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StealthState {
    /// Creatures in stealth mode.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) active: BTreeSet<EntityId>,
    /// `SetStealthXPEnabled`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) xp_enabled: bool,
    /// `SetMaxStealthXP`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) max_xp: i32,
    /// `SetStealthXPDecrement`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) decrement: i32,
    /// Observer-side countdowns, in observer order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) countdowns: Vec<Countdown>,
    /// What the area file says about stealth experience (`StealthXPEnabled`, `StealthXPMax`,
    /// `StealthXPLoss`), kept so that re-entering the area sets the pool again. `None` when the
    /// area sets none of the three, and in a save written before this field existed (D7,
    /// provisional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) area: Option<AreaStealthXp>,
    /// Active observers' evaluation timers and their last results,
    /// in observer order. Empty while no creature is stealthed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) scans: Vec<ScanRecord>,
    /// Counters.
    #[serde(skip)]
    pub(crate) stats: StealthStats,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

impl StealthState {
    /// Whether nothing is set (the state is left out of a checkpoint).
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.active.is_empty()
            && !self.xp_enabled
            && self.max_xp == 0
            && self.decrement == 0
            && self.countdowns.is_empty()
            && self.area.is_none()
            && self.scans.is_empty()
    }
}

/// The numbers behind one detection, as `StealthDetected` reports them: the
/// observer's roll, the rest of the score, and the score needed (1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DetectRoll {
    pub(crate) roll: u32,
    pub(crate) bonus: i32,
    pub(crate) dc: i32,
}

/// What one evaluation of one target said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ScanResult {
    pub(crate) target: EntityId,
    /// Sight detects.
    pub(crate) see: bool,
    /// Hearing detects.
    pub(crate) hear: bool,
    /// The observer's roll of the sense that detected (sight first), 0 if none.
    #[serde(default)]
    pub(crate) roll: u32,
    /// The score less that roll.
    #[serde(default)]
    pub(crate) bonus: i32,
}

/// An active observer's timer and its last results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ScanRecord {
    pub(crate) observer: EntityId,
    /// The tick of its next evaluation.
    pub(crate) next: u64,
    /// One result per stealthed target it is hostile to, in target order.
    pub(crate) results: Vec<ScanResult>,
}

/// The two senses of one evaluation.
struct Sense {
    detected: bool,
    roll: u32,
    bonus: i32,
}

const fn cause_name(c: StealthCause) -> &'static str {
    match c {
        StealthCause::Command => "command",
        StealthCause::Attacked => "attacked",
        StealthCause::Hit => "hit",
        StealthCause::Conversation => "conversation",
        StealthCause::SkillUsed => "skill_used",
        StealthCause::Death => "death",
        StealthCause::Combat => "combat",
        _ => "other",
    }
}

pub(crate) fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

const SALT_TARGET_SEE: u64 = 1;
const SALT_TARGET_HEAR: u64 = 2;
const SALT_OBSERVER_SEE: u64 = 3;
const SALT_OBSERVER_HEAR: u64 = 4;

/// What lies on the line between two creatures.
enum Line {
    Clear,
    /// Blocked only by a closed door.
    Door,
    /// Blocked by a wall; the distance from the observer to it, in millimetres.
    Wall(i64),
}

/// The Awareness added to the score: all of it in full Awareness, half (toward zero) else.
const fn awareness_term(awareness: i32, full: bool) -> i32 {
    if full { awareness } else { awareness / 2 }
}

/// The sides of the observer's roll: 20 in full Awareness, 10 otherwise.
const fn roll_bound(full: bool) -> u32 {
    if full { 20 } else { 10 }
}

/// `see_dist_mod`: nothing within 6 m, then `-trunc(d / 3)` metres.
fn see_distance_mod(dist_mm: i64) -> i32 {
    if dist_mm <= 6_000 {
        0
    } else {
        -i32::try_from(dist_mm / 3_000).unwrap_or(i32::MAX)
    }
}

/// `size_mod` of the target's creature size, 1..5; other values 0.
const fn size_mod(size: u32) -> i32 {
    match size {
        1 => -8,
        2 => -4,
        4 => 4,
        5 => 8,
        _ => 0,
    }
}

/// Whether the target lies more than 135 degrees off the observer's facing: the dot product of
/// the facing and the direction to the target, both in the ground plane, is below -0.707.
fn facing_is_behind(facing: cotoroid_protocol::Facing, from: Position, to: Position) -> bool {
    let (fx, fy) = crate::angle::unit_vector(facing);
    let dx = i128::from(to.x_mm) - i128::from(from.x_mm);
    let dy = i128::from(to.y_mm) - i128::from(from.y_mm);
    let len = (dx * dx + dy * dy).isqrt();
    if len == 0 {
        return false;
    }
    let dot = i128::from(fx) * dx + i128::from(fy) * dy;
    // dot / (len * 2^30) < -0.707  <=>  dot * 1000 < -707 * len * 2^30
    dot * 1000 < -707 * len * (1_i128 << 30)
}

impl World {
    /// Reads the area file's stealth experience at a module load and sets the pool from it
    /// (D7). Not called for a restored save: a restore brings the saved state whole.
    pub(crate) fn init_area_stealth_xp(&mut self, fields: &cotoroid_formats::gff::Struct) {
        let enabled = fields.get_integer("StealthXPEnabled");
        let max = fields.get_integer("StealthXPMax");
        let loss = fields.get_integer("StealthXPLoss");
        if enabled.is_none()
            && max.is_none()
            && loss.is_none()
            && fields.get_integer("StealthXPCurrent").is_none()
        {
            return;
        }
        let mut clamped = 0_u64;
        let mut num = |v: Option<i128>| -> i32 {
            let v = v.unwrap_or(0);
            let c = i32::try_from(v.clamp(0, i128::from(i32::MAX))).unwrap_or(0);
            if i128::from(c) != v {
                clamped += 1;
            }
            c
        };
        let area = AreaStealthXp {
            enabled: enabled.is_some_and(|v| v != 0),
            max: num(max),
            loss: num(loss),
        };
        self.stealth.stats.area_xp_clamped += clamped;
        self.stealth.area = Some(area);
        self.stealth.stats.area_xp_applied += 1;
        // `StealthXPCurrent` is the area's own pool, kept with the area:
        // returning to the area does not refill it. An area file without the field starts
        // full (provisional); the pool never exceeds the maximum.
        let current = fields
            .get_integer("StealthXPCurrent")
            .map_or(area.max, |v| {
                i32::try_from(v.clamp(0, i128::from(i32::MAX))).unwrap_or(0)
            });
        self.set_pool_from_area(area, current);
    }

    fn set_pool_from_area(&mut self, area: AreaStealthXp, current: i32) {
        self.stealth.xp_enabled = area.enabled;
        self.stealth.max_xp = area.max;
        self.stealth.decrement = area.loss;
        self.objects.stealth_xp = current.clamp(0, area.max);
    }

    /// The area's stealth experience as the world holds it now: the enabled flag, the maximum,
    /// the decrement and the pool (D7).
    #[must_use]
    pub fn stealth_xp_state(&self) -> (bool, i32, i32, i32) {
        (
            self.stealth.xp_enabled,
            self.stealth.max_xp,
            self.stealth.decrement,
            self.objects.stealth_xp,
        )
    }

    /// What the area file declared about stealth experience, if anything (D7).
    #[must_use]
    pub fn area_stealth_xp(&self) -> Option<AreaStealthXp> {
        self.stealth.area
    }

    /// Whether `id` is in stealth mode.
    #[must_use]
    pub fn is_stealthed(&self, id: EntityId) -> bool {
        self.stealth.active.contains(&id)
    }

    /// The creatures in stealth mode, in handle order.
    #[must_use]
    pub fn stealthed(&self) -> Vec<EntityId> {
        self.stealth.active.iter().copied().collect()
    }

    /// Whether no observer countdown runs.
    #[must_use]
    pub fn stealth_countdowns_empty(&self) -> bool {
        self.stealth.countdowns.is_empty()
    }

    /// Arms the observer countdown of `observer` as a sighting would. For tests and tools only.
    #[doc(hidden)]
    pub fn test_arm_stealth_countdown(&mut self, observer: EntityId) {
        self.stealth_arm_countdown(observer);
    }

    /// Puts `actor` in or out of stealth mode without the rules' conditions
    /// (the skill, the generator). For tests and tools only.
    #[doc(hidden)]
    pub fn test_set_stealth(&mut self, actor: EntityId, active: bool) -> bool {
        self.set_stealth(actor, active, StealthCause::Command)
    }

    /// A kept module is entered again: its observer countdowns were frozen
    /// with its clock, so their end ticks move on by the time the player was
    /// away (as effects do, `effects::carry_over`). This concerns only the
    /// module's own observers; whether the player's stealth survives a
    /// change is research question STEALTH 1.
    pub(crate) fn stealth_shift_countdowns(&mut self, delta: u64) {
        for c in &mut self.stealth.countdowns {
            c.ends = c.ends.saturating_add(delta);
        }
    }

    /// The tick the countdown of `observer` runs out, if one runs. For tests
    /// and tools only.
    #[doc(hidden)]
    #[must_use]
    pub fn test_stealth_countdown_ends(&self, observer: EntityId) -> Option<u64> {
        self.stealth
            .countdowns
            .iter()
            .find(|c| c.observer == observer)
            .map(|c| c.ends)
    }

    /// The stealth counters.
    #[must_use]
    pub fn stealth_stats(&self) -> &StealthStats {
        &self.stealth.stats
    }

    /// Whether `id` wears a stealth field generator: an equipped item of the
    /// stealth unit's base item, or one whose activation property names the
    /// cloaking device power.
    #[must_use]
    pub fn has_stealth_generator(&self, id: EntityId) -> bool {
        let Some(rules) = self.rules.as_deref() else {
            return false;
        };
        let activate = self.script_constant("ITEM_PROPERTY_ACTIVATE_ITEM", 10);
        let is_unit = |base_item: i32| {
            u32::try_from(base_item)
                .ok()
                .and_then(|b| rules.base_items.get(cotoroid_rules::BaseItemId(b)))
                .and_then(|r| r.label.as_deref())
                .is_some_and(|l| l.eq_ignore_ascii_case(GENERATOR_BASE_ITEM_LABEL))
        };
        let cloaks = |p: &crate::ItemProp| {
            p.name == activate
                && u32::try_from(p.subtype)
                    .ok()
                    .and_then(|s| rules.spells.get(cotoroid_rules::SpellId(s)))
                    .and_then(|r| r.label.as_deref())
                    .is_some_and(|l| l.eq_ignore_ascii_case(GENERATOR_SPELL_LABEL))
        };
        self.items
            .store
            .equipment(id)
            .into_iter()
            .filter_map(|(_, item)| self.item(item))
            .any(|i| is_unit(i.base_item) || self.carried_props(i).any(cloaks))
    }

    /// Whether a power or feat of `id` stands in for ranks in Stealth and for
    /// a worn generator (`GameTraits::stealth_without_ranks`).
    #[must_use]
    pub fn has_innate_stealth(&self, id: EntityId) -> bool {
        let (powers, feats) = self.game.traits().stealth_without_ranks;
        powers.iter().any(|p| self.knows_power(id, *p))
            || feats.iter().any(|f| self.has_feat(id, *f))
    }

    /// What `id`'s powers add to its Stealth skill
    /// (`GameTraits::stealth_power_bonus`): the highest tier's bonus, plus
    /// one for a holder of a camouflage power with no rank in Stealth.
    #[must_use]
    pub fn stealth_power_bonus(&self, id: EntityId) -> i32 {
        let traits = self.game.traits();
        let tier = traits
            .stealth_power_bonus
            .iter()
            .filter(|(p, _)| self.knows_power(id, *p))
            .map(|(_, b)| *b)
            .max()
            .unwrap_or(0);
        let untrained = self.skill_ranks(id, self.stealth_skill_row()) <= 0
            && traits
                .stealth_without_ranks
                .0
                .iter()
                .any(|p| self.knows_power(id, *p));
        tier + i32::from(untrained)
    }

    pub(crate) fn stealth_skill_row(&self) -> i32 {
        self.script_constant("SKILL_STEALTH", 2)
    }

    /// Why `actor` cannot enter stealth mode now (`None`: it can, or it is
    /// in stealth mode already and may leave).
    #[must_use]
    pub fn stealth_refusal(&self, actor: EntityId) -> Option<StealthRefusal> {
        if self.is_stealthed(actor) {
            return None;
        }
        let creature = self
            .entities
            .get(&actor)
            .is_some_and(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player));
        if !creature || self.sheet(actor).is_none() || self.is_dead(actor) {
            return Some(StealthRefusal::NotACreature);
        }
        // Both are needed, unless a power or feat stands in for them.
        if !self.has_innate_stealth(actor)
            && !(self.stealth_skill_usable(actor) && self.has_stealth_generator(actor))
        {
            return Some(StealthRefusal::NotAllowed);
        }
        if self.in_combat(actor) {
            return Some(StealthRefusal::InCombat);
        }
        if !matches!(self.control.context(), PlayContext::World) {
            return Some(StealthRefusal::InConversation);
        }
        None
    }

    /// Whether the Stealth skill can be used by `actor` (ranks, or a row
    /// usable untrained).
    pub(crate) fn stealth_skill_usable(&self, actor: EntityId) -> bool {
        // Trained only: an untrained-usable row is not enough.
        u32::try_from(self.stealth_skill_row())
            .ok()
            .and_then(|row| {
                self.sheet(actor)
                    .and_then(|s| s.progression.skills.get(row as usize).copied())
            })
            .unwrap_or(0)
            > 0
    }

    /// The eligibility function of `SetStealth`.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_set_stealth(&self, actor: EntityId, enabled: bool) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            true,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        if enabled && let Some(r) = self.stealth_refusal(actor) {
            return Err(RejectReason::CannotStealth(r));
        }
        Ok(())
    }

    /// Puts `actor` in or out of stealth mode. Returns whether it changed.
    pub(crate) fn set_stealth(
        &mut self,
        actor: EntityId,
        active: bool,
        cause: StealthCause,
    ) -> bool {
        let changed = if active {
            self.stealth.active.insert(actor)
        } else {
            self.stealth.active.remove(&actor)
        };
        if !changed {
            return false;
        }
        if active {
            self.stealth_engage_solo(actor);
        }
        if active {
            self.stealth.stats.entered += 1;
        } else {
            *self
                .stealth
                .stats
                .left
                .entry(cause_name(cause))
                .or_insert(0) += 1;
        }
        let tick = self.tick();
        self.out.push(CoreEvent::StealthChanged {
            tick,
            entity: actor,
            active,
            cause,
        });
        // An active puppet of the creature does the same.
        self.puppet_mirror_stealth(actor, active, cause);
        true
    }

    /// Entering stealth engages Solo Mode so the followers stop following.
    /// Leaving stealth leaves Solo Mode as it is (confidence low): the earlier state is not restored. A manual Solo
    /// toggle while stealthed is allowed and does not end stealth.
    fn stealth_engage_solo(&mut self, actor: EntityId) {
        if self.control.in_party(actor) {
            self.party_set_solo(true);
        }
    }

    /// A module change: nobody arrives in stealth, and nothing is said about
    /// it. Solo Mode is the run's and stays as it is; the followers wait where
    /// they are placed. Clears what a kept module's world still held of the
    /// stealth it was left in.
    pub(crate) fn stealth_leave_area(&mut self) {
        self.stealth.active.clear();
        self.stealth.scans.clear();
    }

    /// The roll `observer` holds now for its sight check against stealthed `target` (tooling
    /// and tests; `None` when `target` is not stealthed or `observer` is not hostile to it).
    #[must_use]
    pub fn stealth_held_roll(&self, observer: EntityId, target: EntityId) -> Option<u32> {
        if !self.is_stealthed(target)
            || crate::faction::hostility(self, observer, target) != Hostility::Hostile
        {
            return None;
        }
        Some(self.stealth_observer_roll(observer, SALT_OBSERVER_SEE))
    }

    /// What `observer` makes of `target` now, evaluated at once: `(sight, hearing, roll,
    /// bonus)`. For tests and tools only.
    #[doc(hidden)]
    #[must_use]
    pub fn test_stealth_evaluate(
        &self,
        observer: EntityId,
        target: EntityId,
    ) -> Option<(bool, bool, u32, i32)> {
        self.stealth_evaluate(observer, target)
            .map(|r| (r.see, r.hear, r.roll, r.bonus))
    }

    /// The tick of `observer`'s next evaluation, once it has had one. For tests and tools only.
    #[doc(hidden)]
    #[must_use]
    pub fn test_stealth_scan_next(&self, observer: EntityId) -> Option<u64> {
        self.stealth
            .scans
            .iter()
            .find(|r| r.observer == observer)
            .map(|r| r.next)
    }

    /// The seed of the world's dice as one word (the hash input of every held roll).
    fn stealth_seed(&self) -> u64 {
        let seed = self.combat.dice.seed();
        u64::from_le_bytes([
            seed[0], seed[1], seed[2], seed[3], seed[4], seed[5], seed[6], seed[7],
        ])
    }

    /// A creature's cached random word of one kind: it changes every
    /// [`STEALTH_ROLL_HOLD_TICKS`], each creature on its own phase, and is drawn from the seed
    /// by hash, not from a stream, so it needs no saved state (ADR-0051).
    fn stealth_held_word(&self, id: EntityId, salt: u64) -> u64 {
        let ident = mix(self.stream_identity(id));
        let window = (self.tick().0 + ident % STEALTH_ROLL_HOLD_TICKS) / STEALTH_ROLL_HOLD_TICKS;
        mix(self.stealth_seed() ^ mix(window.wrapping_add(salt.wrapping_mul(0x9E37_79B9))) ^ ident)
    }

    /// The target's own stealth roll, 11..20 (target stealth mode 1).
    fn stealth_target_roll(&self, target: EntityId, salt: u64) -> i32 {
        11 + i32::try_from(self.stealth_held_word(target, salt) % 10).unwrap_or(0)
    }

    /// The detect mode of an observer: 0 normal, 1 active search, 2 forced. Nothing in the core
    /// sets one yet, so it is 0 (provisional).
    fn stealth_detect_mode(&self, _observer: EntityId) -> u8 {
        0
    }

    /// Whether the creature has no walk, steer or path under way.
    fn stealth_stationary(&self, id: EntityId) -> bool {
        self.entities
            .get(&id)
            .is_none_or(|e| e.locomotion.gait().is_none())
    }

    /// Full Awareness: detect mode 1 or 2, or stationary outside mode 1.
    fn stealth_full_awareness(&self, observer: EntityId) -> bool {
        self.stealth_detect_mode(observer) != 0 || self.stealth_stationary(observer)
    }

    /// The observer's roll: 1..20 in full Awareness, 1..10 otherwise.
    fn stealth_observer_roll(&self, observer: EntityId, salt: u64) -> u32 {
        let bound = roll_bound(self.stealth_full_awareness(observer));
        1 + u32::try_from(self.stealth_held_word(observer, salt) % u64::from(bound)).unwrap_or(0)
    }

    /// The Awareness the observer adds: all of it in full Awareness, half (toward zero) else.
    fn stealth_awareness_term(&self, observer: EntityId) -> i32 {
        let awareness = self
            .skill_value(observer, self.script_constant("SKILL_AWARENESS", 3))
            .unwrap_or(0);
        awareness_term(awareness, self.stealth_full_awareness(observer))
    }

    /// `appearance.2da` size category of a creature (`creaturesize.2da` row; 0 when unknown).
    fn stealth_target_size(&self, id: EntityId) -> u32 {
        self.sheet(id)
            .and_then(|s| cotoroid_rules::AppearanceId::from_cell(s.appearance))
            .and_then(|a| self.rules.as_ref()?.appearances.get(a))
            .and_then(|row| row.size_category)
            .and_then(|s| u32::try_from(s.index()).ok())
            .unwrap_or(0)
    }

    /// What lies between two points at an eye height.
    fn stealth_line(&self, a: Position, b: Position, eye_mm: i64) -> Line {
        let Some(index) = self.perception.sight.as_deref() else {
            return Line::Clear;
        };
        let eye = |p: Position| {
            let mut q = to_mm3(p);
            q[2] = q[2].saturating_add(i32::try_from(eye_mm).unwrap_or(0));
            q
        };
        let (ea, eb) = (eye(a), eye(b));
        let open = |d: EntityId| self.door_clear_to_sight(d);
        let never_closed = |_: EntityId| true;
        if index.blocked(ea, eb, &never_closed, &[]) {
            // The distance to the first wall, found by bisection on the prefix of the segment.
            let delta = [
                i128::from(eb[0]) - i128::from(ea[0]),
                i128::from(eb[1]) - i128::from(ea[1]),
                i128::from(eb[2]) - i128::from(ea[2]),
            ];
            let total = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).isqrt();
            let at = |t: i128| -> [i32; 3] {
                let c = |k: usize| {
                    let v = i128::from(ea[k]) + delta[k] * t / total.max(1);
                    i32::try_from(v).unwrap_or(0)
                };
                [c(0), c(1), c(2)]
            };
            let (mut lo, mut hi) = (0_i128, total);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if index.blocked(ea, at(mid), &never_closed, &[]) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            Line::Wall(i64::try_from(hi).unwrap_or(0))
        } else if index.blocked(ea, eb, &open, &[]) {
            Line::Door
        } else {
            Line::Clear
        }
    }

    /// What standing still is worth to each side: -5 for the target, +5 for
    /// the observer. Hearing reads it, and sight in KotOR II.
    fn stealth_posture(&self, observer: EntityId, target: EntityId) -> i32 {
        let still = |id, value| {
            if self.stealth_stationary(id) {
                value
            } else {
                0
            }
        };
        still(target, -5) + still(observer, 5)
    }

    /// Has `id` steer straight ahead at `gait`, with no other change (tests).
    #[doc(hidden)]
    pub fn test_steer_ahead(&mut self, id: EntityId, gait: Gait) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.locomotion = crate::locomotion::Locomotion::Steer {
                heading: e.facing,
                gait,
            };
        }
    }

    /// What a running observer loses from its sight in KotOR II.
    fn stealth_running_term(&self, observer: EntityId) -> i32 {
        let runs = self
            .entities
            .get(&observer)
            .is_some_and(|e| e.locomotion.gait() == Some(Gait::Run));
        if runs { -5 } else { 0 }
    }

    /// The opposed check of `observer` against stealthed `target`, each sense on its own. `None` when either is gone.
    fn stealth_evaluate(&self, observer: EntityId, target: EntityId) -> Option<ScanResult> {
        let (oe, te) = (self.entities.get(&observer)?, self.entities.get(&target)?);
        let own = self.perception.perceivers.get(&observer)?;
        let (sight_mm, hearing_mm) = self.perception_ranges(observer, own);
        let none = ScanResult {
            target,
            see: false,
            hear: false,
            roll: 0,
            bonus: 0,
        };
        let d2 = {
            let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
            let (dx, dy, dz) = (
                d(oe.position.x_mm, te.position.x_mm),
                d(oe.position.y_mm, te.position.y_mm),
                d(oe.position.z_mm, te.position.z_mm),
            );
            dx * dx + dy * dy + dz * dz
        };
        // The scan radius is the larger of the two ranges.
        let within = |range: i64| range > 0 && d2 <= i128::from(range) * i128::from(range);
        if !within(sight_mm.max(hearing_mm)) {
            return Some(none);
        }
        let dist_mm = i64::try_from(d2.isqrt()).unwrap_or(i64::MAX);
        let stealth_row = self.stealth_skill_row();
        let target_stealth = self.skill_value(target, stealth_row).unwrap_or(0);
        let combat = if self.in_combat(observer) { -10 } else { 0 };
        let awareness = self.stealth_awareness_term(observer);
        let see = within(sight_mm)
            && matches!(
                self.stealth_line(oe.position, te.position, SIGHT_EYE_MM),
                Line::Clear
            );
        let see = see.then(|| {
            let roll = self.stealth_observer_roll(observer, SALT_OBSERVER_SEE);
            let cone = if facing_is_behind(oe.facing, oe.position, te.position) {
                -5
            } else {
                0
            };
            let stealth_term =
                -(target_stealth + self.stealth_target_roll(target, SALT_TARGET_SEE));
            let posture = if self.game.traits().sight_reads_posture {
                self.stealth_posture(observer, target) + self.stealth_running_term(observer)
            } else {
                0
            };
            let score = cone
                + posture
                + stealth_term
                + awareness
                + i32::try_from(roll).unwrap_or(0)
                + combat
                + see_distance_mod(dist_mm);
            Sense {
                detected: score >= 1,
                roll,
                bonus: score - i32::try_from(roll).unwrap_or(0),
            }
        });
        let hear = within(hearing_mm).then(|| {
            let roll = self.stealth_observer_roll(observer, SALT_OBSERVER_HEAR);
            if HEARING_AUTO_WHEN_TARGET_UNSKILLED && target_stealth == 0 {
                return Sense {
                    detected: true,
                    roll,
                    bonus: 0,
                };
            }
            let los_base = match self.stealth_line(oe.position, te.position, HEARING_EYE_MM) {
                Line::Clear => 0,
                Line::Door => -2,
                Line::Wall(mm) => -5 * i32::try_from(mm / 1000).unwrap_or(0),
            };
            let posture = self.stealth_posture(observer, target);
            let stealth_term =
                -(target_stealth + self.stealth_target_roll(target, SALT_TARGET_HEAR));
            // `area_perception_modifier` has no source yet: 0.
            let score = los_base
                + stealth_term
                + awareness
                + i32::try_from(roll).unwrap_or(0)
                + combat
                + posture
                - i32::try_from(dist_mm / 3000).unwrap_or(0)
                + size_mod(self.stealth_target_size(target));
            Sense {
                detected: score >= 1,
                roll,
                bonus: score - i32::try_from(roll).unwrap_or(0),
            }
        });
        let shown = match (&see, &hear) {
            (Some(s), _) if s.detected => Some(s),
            (_, Some(h)) if h.detected => Some(h),
            _ => None,
        };
        Some(ScanResult {
            target,
            see: see.as_ref().is_some_and(|s| s.detected),
            hear: hear.as_ref().is_some_and(|s| s.detected),
            roll: shown.map_or(0, |s| s.roll),
            bonus: shown.map_or(0, |s| s.bonus),
        })
    }

    /// The ticks to an active observer's next evaluation: 300..699 ms, seeded per observer and
    /// moment.
    fn stealth_scan_interval(&self, observer: EntityId, now: u64) -> u64 {
        let h = mix(self.stealth_seed()
            ^ mix(self.stream_identity(observer))
            ^ mix(now.wrapping_add(0xA5A5_A5A5)));
        let ms = SCAN_MIN_MS + h % SCAN_JITTER_MS;
        (ms * crate::survival::TICKS_PER_SECOND / 1000).max(1)
    }

    /// The evaluation phase of the perception tick: each observer whose
    /// own timer has run out evaluates the stealthed creatures hostile to it, and keeps the
    /// result for the perception pass to read. Runs only while a creature is stealthed.
    pub(crate) fn stealth_scan_phase(&mut self) {
        if self.stealth.active.is_empty() {
            if !self.stealth.scans.is_empty() {
                self.stealth.scans.clear();
            }
            return;
        }
        let now = self.tick().0;
        {
            let entities = &self.entities;
            self.stealth
                .scans
                .retain(|r| entities.contains_key(&r.observer));
        }
        let targets: Vec<EntityId> = self.stealth.active.iter().copied().collect();
        let observers: Vec<EntityId> = self.perception.perceivers.keys().copied().collect();
        let mut fresh: Vec<ScanRecord> = Vec::new();
        let mut evaluations = 0_u64;
        for obs in observers {
            let due = self
                .stealth
                .scans
                .iter()
                .find(|r| r.observer == obs)
                .is_none_or(|r| now >= r.next);
            if !due || self.is_dead(obs) {
                continue;
            }
            let mut results = Vec::new();
            for &t in &targets {
                if t == obs || crate::faction::hostility(self, obs, t) != Hostility::Hostile {
                    continue;
                }
                if let Some(r) = self.stealth_evaluate(obs, t) {
                    evaluations += 1;
                    results.push(r);
                }
            }
            fresh.push(ScanRecord {
                observer: obs,
                next: now + self.stealth_scan_interval(obs, now),
                results,
            });
        }
        self.stealth.stats.rolls += evaluations;
        if !fresh.is_empty() {
            self.stealth
                .scans
                .retain(|r| !fresh.iter().any(|f| f.observer == r.observer));
            self.stealth.scans.extend(fresh);
            self.stealth.scans.sort_by_key(|r| r.observer);
        }
    }

    /// What `observer`'s last evaluation said of `target`, when `target` is stealthed and
    /// `observer` hostile to it (`None` otherwise: nothing hides it). Before the first
    /// evaluation, nothing is detected.
    pub(crate) fn stealth_scan_result(
        &self,
        observer: EntityId,
        target: EntityId,
    ) -> Option<ScanResult> {
        if !self.is_stealthed(target)
            || crate::faction::hostility(self, observer, target) != Hostility::Hostile
        {
            return None;
        }
        Some(
            self.stealth
                .scans
                .iter()
                .find(|r| r.observer == observer)
                .and_then(|r| r.results.iter().find(|x| x.target == target))
                .copied()
                .unwrap_or(ScanResult {
                    target,
                    see: false,
                    hear: false,
                    roll: 0,
                    bonus: 0,
                }),
        )
    }

    /// A detection of a party member by an observer: the event, the counter
    /// and the area's stealth XP decrement.
    pub(crate) fn stealth_detected(&mut self, observer: EntityId, target: EntityId, r: DetectRoll) {
        self.stealth.stats.detections += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::StealthDetected {
            tick,
            observer,
            target,
            roll: r.roll,
            bonus: r.bonus,
            dc: r.dc,
        });
    }

    /// A new visual acquisition of a party creature by `observer` arms its
    /// countdown. Provisional: a running countdown is
    /// restarted, a pending deduction is kept.
    pub(crate) fn stealth_arm_countdown(&mut self, observer: EntityId) {
        let ends = self.tick().0 + DETECTION_COUNTDOWN_TICKS;
        self.stealth.stats.countdowns_armed += 1;
        if let Some(c) = self
            .stealth
            .countdowns
            .iter_mut()
            .find(|c| c.observer == observer)
        {
            c.ends = ends;
            return;
        }
        self.stealth.countdowns.push(Countdown {
            observer,
            ends,
            due: false,
        });
        self.stealth.countdowns.sort_by_key(|c| c.observer);
    }

    /// The observers' update: a due deduction is
    /// applied, a spent countdown ends, and an attack on a party creature by
    /// an observer with a running countdown makes the deduction due at its
    /// next update.
    fn stealth_countdown_phase(&mut self) {
        if self.stealth.countdowns.is_empty() {
            return;
        }
        let now = self.tick().0;
        let decrement = self.stealth.decrement;
        let enabled = self.stealth.xp_enabled;
        let mut deducted = 0_u64;
        let entities = &self.entities;
        self.stealth.countdowns.retain(|c| {
            if !entities.contains_key(&c.observer) {
                return false;
            }
            // A spent countdown costs the decrement, as one an attack made due does
            // (the 6 s timer subtracts the loss when it expires).
            if c.due || now >= c.ends {
                deducted += 1;
                return false;
            }
            true
        });
        if deducted > 0 {
            if enabled {
                self.stealth.stats.deductions += deducted;
            }
            if enabled && decrement > 0 {
                let total = i32::try_from(deducted)
                    .unwrap_or(i32::MAX)
                    .saturating_mul(decrement);
                self.objects.stealth_xp = self.objects.stealth_xp.saturating_sub(total).max(0);
            }
        }
        let hits: Vec<EntityId> = self
            .out
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AttackResolved {
                    attacker, target, ..
                } if self.control.in_party(*target) => Some(*attacker),
                _ => None,
            })
            .collect();
        for c in &mut self.stealth.countdowns {
            if hits.contains(&c.observer) {
                c.due = true;
            }
        }
    }

    /// The end-of-step phase: what the tick's events say breaks stealth.
    pub(crate) fn stealth_phase(&mut self) {
        self.stealth_countdown_phase();
        if self.stealth.active.is_empty() {
            return;
        }
        let mut breaks: Vec<(EntityId, StealthCause)> = Vec::new();
        for e in &self.out {
            match e {
                CoreEvent::AttackResolved { attacker, .. } => {
                    breaks.push((*attacker, StealthCause::Attacked));
                }
                CoreEvent::Damaged {
                    target, applied, ..
                } if *applied > 0 => breaks.push((*target, StealthCause::Hit)),
                CoreEvent::DialogueStarted {
                    owner, listener, ..
                } => {
                    if let cotoroid_protocol::ScriptObject::Entity(o) = owner {
                        breaks.push((*o, StealthCause::Conversation));
                    }
                    if let Some(l) = listener {
                        breaks.push((*l, StealthCause::Conversation));
                    }
                }
                CoreEvent::Died { entity, .. } => breaks.push((*entity, StealthCause::Death)),
                CoreEvent::EntityDestroyed { entity, .. } => {
                    self.stealth.active.remove(entity);
                }
                _ => {}
            }
        }
        // Combat cancels stealth.
        for id in self.stealth.active.iter().copied().collect::<Vec<_>>() {
            if self.in_combat(id) {
                breaks.push((id, StealthCause::Combat));
            }
        }
        for (who, cause) in breaks {
            self.set_stealth(who, false, cause);
        }
    }
}

/// A stable name of a `SetStealth` refusal.
#[must_use]
pub const fn refusal_name(r: StealthRefusal) -> &'static str {
    match r {
        StealthRefusal::NotACreature => "not_a_creature",
        StealthRefusal::NotAllowed => "not_allowed",
        StealthRefusal::InCombat => "in_combat",
        StealthRefusal::InConversation => "in_conversation",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use cotoroid_protocol::Facing;

    fn at(x: i64, y: i64) -> Position {
        Position {
            x_mm: x,
            y_mm: y,
            z_mm: 0,
        }
    }

    /// No distance term within 6 m, then `-trunc(d / 3)`.
    #[test]
    fn the_sight_distance_term_starts_beyond_six_metres() {
        assert_eq!(see_distance_mod(0), 0);
        assert_eq!(see_distance_mod(6_000), 0);
        assert_eq!(see_distance_mod(6_001), -2);
        assert_eq!(see_distance_mod(8_999), -2);
        assert_eq!(see_distance_mod(9_000), -3);
        assert_eq!(see_distance_mod(20_000), -6);
    }

    /// Size codes 1..5 give -8, -4, 0, 4, 8; others 0.
    #[test]
    fn the_size_term_maps_codes_one_to_five() {
        let got: Vec<i32> = (0..=6).map(size_mod).collect();
        assert_eq!(got, vec![0, -8, -4, 0, 4, 8, 0]);
    }

    /// More than 135 degrees behind the observer's facing. Facing 0 looks
    /// along +Y.
    #[test]
    fn the_cone_term_is_behind_135_degrees() {
        let o = at(0, 0);
        let f = Facing(0);
        assert!(!facing_is_behind(f, o, at(0, 5_000)), "ahead");
        assert!(!facing_is_behind(f, o, at(5_000, 0)), "beside");
        assert!(!facing_is_behind(f, o, at(5_000, -4_900)), "just under 135");
        assert!(facing_is_behind(f, o, at(5_000, -5_100)), "just over 135");
        assert!(facing_is_behind(f, o, at(0, -5_000)), "straight behind");
        assert!(!facing_is_behind(f, o, o), "same spot: no direction");
    }

    /// An interval is 300..699 ms, in ticks 18..=41.
    #[test]
    fn awareness_halves_toward_zero_and_the_roll_halves_its_range() {
        assert_eq!((awareness_term(7, true), awareness_term(7, false)), (7, 3));
        assert_eq!(
            (awareness_term(-7, true), awareness_term(-7, false)),
            (-7, -3)
        );
        assert_eq!((roll_bound(true), roll_bound(false)), (20, 10));
    }

    #[test]
    fn the_interval_bounds_in_ticks() {
        let lo = SCAN_MIN_MS * crate::survival::TICKS_PER_SECOND / 1000;
        let hi = (SCAN_MIN_MS + SCAN_JITTER_MS - 1) * crate::survival::TICKS_PER_SECOND / 1000;
        assert_eq!((lo, hi), (18, 41));
    }
}
