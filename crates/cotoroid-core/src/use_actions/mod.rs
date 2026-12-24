// SPDX-License-Identifier: GPL-3.0-or-later

//! Player actions: items, locks and powers (ADR-0030,
//! `specs/items.md` section 10, `specs/interaction.md` section 8).
//!
//! # The model in one place
//!
//! Four commands of the leader (protocol v11) queue four things the core
//! already knows how to run:
//!
//! | Command | Queues | What gives the effect |
//! |---|---|---|
//! | `UseItem { actor, item, target }` | the ADR-0028 **cast** of the power the item carries (`item` on the cast, no cost, no knowledge needed) | the power's impact script; then [`World::item_cast_effect`] spends a charge or a unit and queues the module's item-activation hook |
//! | `CastPower { actor, power, target }` | the ADR-0028 cast | the power's impact script; the Force points are spent when it takes effect |
//! | `Security { actor, target }` | an `Interact` with the act `Security` | a skill check against the lock's DC ([`locks`]); on success `OnUnlock` and the default act (open) |
//! | `Bash { actor, target }` | an **attack** on the object (source `Bash`) | the ADR-0022 rounds; the hit takes hit points off through [`World::damage_object`] ([`durability`]) |
//!
//! KotOR II's `AttachMine { actor, item, target }` queues a Demolitions action
//! that puts a mine on a lock; it goes off three seconds later ([`blast`]).
//!
//! A key in the party's pack opens a door or container that names it when
//! the default act is to open it ([`World::try_key`]); no command is needed.
//!
//! Every refusal is a `CommandResult` ([`cotoroid_protocol::UseRefusal`],
//! [`cotoroid_protocol::CastRefusal`], [`cotoroid_protocol::LockRefusal`]);
//! the validators are the same functions the `Affordances` query and
//! `Query::Powers` call, so a frontend never offers what the command would
//! refuse.
//!
//! Nothing here names a tag, resref, power, item or module of the game.

pub mod blast;
pub mod durability;
pub mod item;
pub mod locks;
pub mod player;
pub mod props;
pub mod skill;
pub(crate) mod timing;
pub mod trap;

use std::collections::BTreeMap;

pub use durability::Durability;
pub use item::ActivationEvent;
pub use locks::LockInfo;
pub(crate) use player::PlayerPlan;
pub(crate) use props::decode_saved_upgrades;
pub use props::{ItemProp, decode as decode_properties};
pub use skill::{SkillAction, SkillSource};
pub(crate) use timing::stacks_with;

/// the roll of a Security or Demolitions check outside
/// combat. No die is opened or drawn for it.
pub const FIXED_SKILL_ROLL: u32 = 20;

/// Counters of the player actions (tooling; not hashed; saved with the world,
/// ADR-0031).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UseStats {
    /// The four commands by `command:accepted|rejected`.
    pub commands: BTreeMap<String, u64>,
    /// Refusals by `command:reason`.
    pub refusals: BTreeMap<String, u64>,
    /// Lock openings and failures by `method:opened|failed`.
    pub unlocks: BTreeMap<String, u64>,
    /// Key checks that found no key in the party.
    pub keys_missing: u64,
    /// Security checks made without a derived view (the skill counted 0).
    pub rules_unavailable: u64,
    /// Items used (their power took effect).
    pub items_used: u64,
    /// Charges spent.
    pub charges_spent: u64,
    /// Units of a stack spent (the last one included).
    pub units_spent: u64,
    /// Items destroyed because their last unit was spent.
    pub items_consumed: u64,
    /// Item-activation hooks by `queued|no_hook`.
    pub activation_hooks: BTreeMap<String, u64>,
    /// Item cast attempts that found the item gone at the effect.
    pub items_gone: u64,
    /// Hits on doors and placeables.
    pub object_hits: u64,
    /// Hit points taken off them.
    pub object_damage: i64,
    /// Doors and placeables destroyed.
    pub objects_destroyed: u64,
    /// Hits on an already destroyed object (dropped).
    pub damage_to_destroyed: u64,
    /// Damage effects of scripts aimed at an object with hit points (ignored).
    pub effect_damage_ignored: u64,
    /// Hits on a door with a door-cutting weapon (its hardness ignored).
    /// Left out of a save while zero.
    #[serde(default, skip_serializing_if = "count_is_zero")]
    pub door_cutting_hits: u64,
    /// Properties and features not modelled that a use met, by name
    /// (`uses_per_day`, `upgrade_gated`).
    pub unmodelled: BTreeMap<String, u64>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes the field by reference
fn count_is_zero(n: &u64) -> bool {
    *n == 0
}

pub(crate) fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

/// A stable name of a `UseItem` refusal (counters, the CLI).
#[must_use]
pub const fn use_refusal_name(r: cotoroid_protocol::UseRefusal) -> &'static str {
    use cotoroid_protocol::UseRefusal;
    match r {
        UseRefusal::NoSuchItem => "no_such_item",
        UseRefusal::NotPossessed => "not_possessed",
        UseRefusal::NotUsable => "not_usable",
        UseRefusal::UnknownPower => "unknown_power",
        _ => "other",
    }
}

/// A stable name of a `CastPower` refusal.
#[must_use]
pub const fn cast_refusal_name(r: cotoroid_protocol::CastRefusal) -> &'static str {
    use cotoroid_protocol::CastRefusal;
    match r {
        CastRefusal::NotAPower => "not_a_power",
        CastRefusal::NotKnown => "not_known",
        CastRefusal::NotEnoughForcePoints { .. } => "not_enough_force_points",
        CastRefusal::MissingEquipment => "missing_equipment",
        CastRefusal::ForbiddenEquipment => "forbidden_equipment",
        CastRefusal::DroidsOnly => "droids_only",
        CastRefusal::NotOnDroids => "not_on_droids",
        _ => "other",
    }
}

/// A stable name of a `UseSkill` refusal.
#[must_use]
pub const fn skill_refusal_name(r: cotoroid_protocol::SkillRefusal) -> &'static str {
    use cotoroid_protocol::SkillRefusal;
    match r {
        SkillRefusal::NotASkill => "not_a_skill",
        SkillRefusal::Passive => "passive",
        SkillRefusal::Deferred => "deferred",
        SkillRefusal::Untrained => "untrained",
        SkillRefusal::WrongTarget => "wrong_target",
        SkillRefusal::NeedsItem => "needs_item",
        SkillRefusal::WrongItem => "wrong_item",
        SkillRefusal::NothingToDo => "nothing_to_do",
        SkillRefusal::StealthBlocked => "stealth_blocked",
        _ => "other",
    }
}

/// A stable name of a `Security` or `Bash` refusal.
#[must_use]
pub const fn lock_refusal_name(r: cotoroid_protocol::LockRefusal) -> &'static str {
    use cotoroid_protocol::LockRefusal;
    match r {
        LockRefusal::NotLockable => "not_lockable",
        LockRefusal::NotLocked => "not_locked",
        LockRefusal::KeyRequired => "key_required",
        LockRefusal::Untrained => "untrained",
        LockRefusal::Plot => "plot",
        LockRefusal::Unbreakable => "unbreakable",
        LockRefusal::Destroyed => "destroyed",
        _ => "other",
    }
}

/// What the module load found about locks, hit points and traps
/// (ADR-0030): counts only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UseLoadReport {
    /// Doors and placeables with lock data.
    pub lock_data: usize,
    /// Of those, locked at the load (the `Locked` field).
    pub locked: usize,
    /// Locked and naming a key (`KeyName`).
    pub keyed: usize,
    /// Locked and needing the key (`KeyRequired`).
    pub key_required: usize,
    /// Locked, with hit points, not plot and not static: bashable.
    pub bashable: usize,
    /// Doors and placeables with hit points.
    pub with_hit_points: usize,
    /// Objects with `TrapFlag` set, by kind (`door`, `placeable`,
    /// `trigger`).
    pub traps: BTreeMap<&'static str, usize>,
    /// (ADR-0030 amendment 3) The structure of the trap objects.
    pub trap_detail: crate::traps::TrapLoadReport,
}

impl UseLoadReport {
    /// Counts one GIT object (`kind`, its template and instance fields and
    /// the interaction data the load read for it).
    pub(crate) fn record(
        &mut self,
        kind: cotoroid_protocol::EntityKind,
        template: Option<&cotoroid_formats::gff::Struct>,
        instance: &cotoroid_formats::gff::Struct,
        interactable: Option<&crate::interact::Interactable>,
    ) {
        use cotoroid_protocol::EntityKind;
        let flag = |label: &str| {
            instance
                .get_integer(label)
                .or_else(|| template.and_then(|t| t.get_integer(label)))
                .is_some_and(|v| v != 0)
        };
        self.trap_detail.record(kind, template, instance);
        if flag("TrapFlag") {
            let name = match kind {
                EntityKind::Door => "door",
                EntityKind::Placeable => "placeable",
                EntityKind::Trigger => "trigger",
                _ => "other",
            };
            *self.traps.entry(name).or_insert(0) += 1;
        }
        let Some(i) = interactable else {
            return;
        };
        if i.lock.is_some() {
            self.lock_data += 1;
        }
        if i.durability.is_some() {
            self.with_hit_points += 1;
        }
        if i.locked_at_load {
            self.locked += 1;
            if let Some(l) = &i.lock {
                self.keyed += usize::from(l.key_tag.is_some());
                self.key_required += usize::from(l.key_required);
            }
            if i.durability.is_some() && !i.is_static && !flag("Plot") {
                self.bashable += 1;
            }
        }
    }

    /// Total objects with a trap.
    #[must_use]
    pub fn trap_total(&self) -> usize {
        self.traps.values().sum()
    }
}
