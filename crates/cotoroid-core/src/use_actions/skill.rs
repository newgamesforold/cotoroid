// SPDX-License-Identifier: GPL-3.0-or-later

//! Skills as player actions (ADR-0042, `specs/skills.md`).
//!
//! `UseSkill { actor, skill, target, item }` and `ActionUseSkill` queue an
//! [`Action::Skill`]: a walk to [`SKILL_RANGE_MM`], then one attempt.
//!
//! * **Computer Use**: a useable placeable; one Programming Spikes unit is
//!   spent; `d20 + skill >= DC` (DC: the target's `OpenLockDC`, else 0); a
//!   success queues the placeable's `Used` hook.
//! * **Repair**: a droid below its maximum hit points; one Droid Repair
//!   Equipment unit; heals.
//! * **Treat Injury**: a living non-droid creature below its maximum; one
//!   Medical Equipment unit; heals.
//! * **Security**: the existing lock path (`Security` act).
//! * **Awareness, Persuade**: passive (`Passive`): their effect is the rank
//!   scripts read. **Demolitions** (traps, `use_actions::trap`, protocol v29). **Stealth** (67c): the actor toggles its stealth mode (target: itself).
//!
//! The heal amount is that of the lowest kit tier:
//! Treat Injury `10 + S + W`, Repair `15 + S + I`, with `S` the actor's
//! effective skill, `W` its Wisdom modifier and `I` its Intelligence
//! modifier ([`SKILL_TREAT_BASE`], [`SKILL_REPAIR_BASE`]). The computer DC
//! and one unit per attempt are provisional.
//!
//! Nothing here names a tag, resref or module of the game.

use crate::combat::dice::StreamDomain;
use cotoroid_protocol::{
    ActionId, CommandId, CoreEvent, EntityId, EntityKind, InteractionFailure, ItemId, Position,
    RejectReason, ScriptHook, ScriptObject, SkillEffect, SkillRefusal, SteerStopReason,
    Unavailable,
};
use serde::{Deserialize, Serialize};

use super::bump;
use crate::interact::{ApproachGoal, ApproachStep, PLACEABLE_RANGE_MM};
use crate::locomotion::{Locomotion, MoveCause};
use crate::script::{Action, EventData, Job, QueuedAction};
use crate::world::{World, movable};

/// Reach of a skill (ground distance, mm).
pub const SKILL_RANGE_MM: i64 = PLACEABLE_RANGE_MM;
/// the base of a Treat Injury heal, `10 + S + W` (the
/// lowest medpac tier).
pub const SKILL_TREAT_BASE: i32 = 10;
/// the base of a Repair heal, `15 + S + I` (the lowest
/// repair-kit tier).
pub const SKILL_REPAIR_BASE: i32 = 15;
/// What each kit tier above the first adds to a repair kit's base (15, 25, 35).
pub const SKILL_KIT_STEP: i32 = 10;

/// Who queued a skill action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillSource {
    /// The `UseSkill` command.
    Player(CommandId),
    /// `ActionUseSkill`.
    Script,
}

/// A skill attempt on an actor's queue (saved with the queue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAction {
    /// The skill (a row of `skills.2da`).
    pub skill: i32,
    /// The object it is used on.
    pub target: EntityId,
    /// The item named (`None`: the first fitting stack of the party).
    pub item: Option<ItemId>,
    /// Who queued it.
    pub source: SkillSource,
    /// The tick of its first step.
    pub first_step: Option<u64>,
    /// The approach point of the path last planned.
    pub approach: Option<Position>,
    /// Paths planned so far.
    pub plans: u32,
    /// (v29) The sub-skill of `ActionUseSkill` (`SUBSKILL_*`); 0 for none.
    /// Demolitions reads it: 0 disarms (or lays a mine when an item is
    /// named), 101 recovers.
    #[serde(default, skip_serializing_if = "super::trap::is_zero_i32")]
    pub sub: i32,
    /// The tick the 4.5 s staged animation ends; set when
    /// Disable Mine or Recover Mine starts it, `None` before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_until: Option<u64>,
}

/// The skills the core knows by the registry's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Known {
    ComputerUse,
    Demolitions,
    Stealth,
    Awareness,
    Persuade,
    Repair,
    Security,
    TreatInjury,
}

impl World {
    pub(crate) fn known_skill(&self, skill: i32) -> Option<Known> {
        let c = |n: &str, f: i32| self.script_constant(n, f);
        [
            (c("SKILL_COMPUTER_USE", 0), Known::ComputerUse),
            (c("SKILL_DEMOLITIONS", 1), Known::Demolitions),
            (c("SKILL_STEALTH", 2), Known::Stealth),
            (c("SKILL_AWARENESS", 3), Known::Awareness),
            (c("SKILL_PERSUADE", 4), Known::Persuade),
            (c("SKILL_REPAIR", 5), Known::Repair),
            (c("SKILL_SECURITY", 6), Known::Security),
            (c("SKILL_TREAT_INJURY", 7), Known::TreatInjury),
        ]
        .into_iter()
        .find(|(v, _)| *v == skill)
        .map(|(_, k)| k)
    }

    /// The actor's value in skill row `skill`.
    #[must_use]
    pub fn skill_value(&self, actor: EntityId, skill: i32) -> Option<i32> {
        let row = usize::try_from(skill).ok()?;
        self.derived(actor)?.values.skills.get(row).copied()
    }

    /// The trained ranks the actor has in a skill (not the derived value).
    pub(crate) fn skill_ranks(&self, actor: EntityId, skill: i32) -> i32 {
        let Ok(row) = usize::try_from(skill) else {
            return 0;
        };
        self.sheet(actor)
            .and_then(|s| s.progression.skills.get(row).copied())
            .unwrap_or(0)
    }

    /// Whether `actor` can use a skill of the table: it has a rank in it, or
    /// the skill needs no training (`skills.2da` `untrained`), or it is
    /// Stealth and a power or feat stands in for the rank
    /// (`GameTraits::stealth_without_ranks`).
    pub(crate) fn can_use_skill(&self, actor: EntityId, skill: i32) -> bool {
        if self
            .sheet(actor)
            .is_some_and(|s| s.progression.ranks(skill) > 0)
        {
            return true;
        }
        if skill == self.script_constant("SKILL_STEALTH", 2) && self.has_innate_stealth(actor) {
            return true;
        }
        u32::try_from(skill)
            .ok()
            .and_then(|row| {
                self.rules
                    .as_deref()?
                    .skills
                    .get(cotoroid_rules::SkillId(row))
            })
            .is_some_and(|s| s.untrained)
    }

    pub(crate) fn skill_untrained_blocked(&self, actor: EntityId, skill: i32) -> bool {
        let Ok(row) = u32::try_from(skill) else {
            return false;
        };
        let ranks = self
            .sheet(actor)
            .and_then(|s| s.progression.skills.get(row as usize).copied())
            .unwrap_or(0);
        let usable = self
            .rules
            .as_deref()
            .and_then(|r| r.skills.get(cotoroid_rules::SkillId(row)))
            .is_none_or(|s| s.untrained);
        ranks <= 0 && !usable
    }

    /// Whether `id` is a droid (`RACIAL_TYPE_DROID`).
    #[must_use]
    pub fn is_droid(&self, id: EntityId) -> bool {
        let droid = self.script_constant("RACIAL_TYPE_DROID", 5);
        self.sheet(id).is_some_and(|s| s.race == droid)
    }

    fn below_max_hp(&self, id: EntityId) -> bool {
        let max = self.derived(id).map_or(0, |d| d.max_hit_points);
        self.sheet(id)
            .is_some_and(|s| !s.is_dead() && s.hit_points < max)
    }

    /// The base item a skill spends.
    fn skill_base_item(&self, k: Known) -> Option<i32> {
        let c = |n: &str, f: i32| self.script_constant(n, f);
        match k {
            Known::ComputerUse => Some(c("BASE_ITEM_PROGRAMMING_SPIKES", 60)),
            Known::Repair => Some(c("BASE_ITEM_DROID_REPAIR_EQUIPMENT", 56)),
            Known::TreatInjury => Some(c("BASE_ITEM_MEDICAL_EQUIPMENT", 55)),
            _ => None,
        }
    }

    /// The tier (1 to 3) of a medical or droid repair kit: the position of
    /// its cast-spell power among the kit rows of its skill (medical 64, 65,
    /// 66; droid repair 84, 127, 128). Any other power is tier 1.
    fn kit_tier(&self, k: Known, item: ItemId) -> i32 {
        let rows: [i32; 3] = if k == Known::Repair {
            [84, 127, 128]
        } else {
            [64, 65, 66]
        };
        self.item_activation_spells(item)
            .iter()
            .find_map(|s| rows.iter().position(|r| r == s))
            .map_or(1, |p| i32::try_from(p).unwrap_or(0) + 1)
    }

    /// The item an attempt spends: the one named (held by the party, of the
    /// right base item) or the first fitting one.
    fn skill_item(&self, k: Known, named: Option<ItemId>) -> Result<ItemId, SkillRefusal> {
        let Some(base) = self.skill_base_item(k) else {
            return Err(SkillRefusal::WrongItem);
        };
        if let Some(id) = named {
            let ok =
                self.item(id).is_some_and(|i| i.base_item == base) && self.party_holds_item(id);
            return if ok {
                Ok(id)
            } else {
                Err(SkillRefusal::WrongItem)
            };
        }
        self.party_pack_holders()
            .iter()
            .flat_map(|m| self.items.store.inventory(*m).iter().copied())
            .find(|id| self.item(*id).is_some_and(|i| i.base_item == base))
            .ok_or(SkillRefusal::NeedsItem)
    }

    /// Why `UseSkill` is refused (after the actor and target checks), in
    /// check order; Security is not handled here.
    pub(crate) fn skill_refusal(
        &self,
        actor: EntityId,
        skill: i32,
        target: EntityId,
        item: Option<ItemId>,
    ) -> Option<SkillRefusal> {
        let in_table = self.rules.as_deref().map_or(skill >= 0, |r| {
            u32::try_from(skill).is_ok_and(|s| r.skills.get(cotoroid_rules::SkillId(s)).is_some())
        });
        let Some(k) = self.known_skill(skill).filter(|_| in_table) else {
            return Some(SkillRefusal::NotASkill);
        };
        match k {
            Known::Awareness | Known::Persuade => return Some(SkillRefusal::Passive),
            Known::Demolitions => return self.demolitions_refusal(actor, target, item),
            Known::Stealth => return self.stealth_skill_refusal(actor, target),
            _ => {}
        }
        if self.skill_untrained_blocked(actor, skill) {
            return Some(SkillRefusal::Untrained);
        }
        let kind = self.entities.get(&target).map(|e| e.kind);
        let wrong = Some(SkillRefusal::WrongTarget);
        match k {
            Known::ComputerUse => {
                let ok = kind == Some(EntityKind::Placeable)
                    && self
                        .interactable(target)
                        .is_some_and(|i| i.useable && !i.is_static);
                if !ok {
                    return wrong;
                }
            }
            Known::Repair | Known::TreatInjury => {
                if !matches!(kind, Some(EntityKind::Creature | EntityKind::Player))
                    || self.is_dead(target)
                {
                    return wrong;
                }
                if self.is_droid(target) != (k == Known::Repair) {
                    return wrong;
                }
                if !self.below_max_hp(target) {
                    return Some(SkillRefusal::NothingToDo);
                }
            }
            _ => {}
        }
        self.skill_item(k, item).err()
    }

    /// The eligibility function of `UseSkill`. A Security use returns the
    /// lock path's refusal.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_use_skill(
        &self,
        actor: EntityId,
        skill: i32,
        target: EntityId,
        item: Option<ItemId>,
    ) -> Result<(), RejectReason> {
        self.check_player_action(actor, target)?;
        if self.known_skill(skill) == Some(Known::Security) {
            return self.validate_security(actor, target);
        }
        match self.skill_refusal(actor, skill, target, item) {
            Some(r) => Err(RejectReason::CannotUseSkill(r)),
            None => Ok(()),
        }
    }

    /// Whether `skill` is Security (routed to the lock path).
    pub(crate) fn skill_is_security(&self, skill: i32) -> bool {
        self.known_skill(skill) == Some(Known::Security)
    }

    /// Queues a skill action from a script on `owner`.
    pub(crate) fn queue_script_skill(
        &mut self,
        owner: ScriptObject,
        skill: i32,
        target: EntityId,
        item: Option<ItemId>,
        sub: i32,
    ) {
        let ScriptObject::Entity(id) = owner else {
            return;
        };
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        match s.objects.get(&id).map(|o| o.commandable) {
            None => return,
            Some(false) => {
                s.stats.refused_uncommandable += 1;
                return;
            }
            Some(true) => {}
        }
        let action = self.next_action_id();
        let a = SkillAction {
            skill,
            target,
            item,
            source: SkillSource::Script,
            first_step: None,
            approach: None,
            plans: 0,
            sub,
            work_until: None,
        };
        self.push_skill(id, action, a);
    }

    pub(crate) fn push_skill(&mut self, actor: EntityId, id: ActionId, a: SkillAction) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
        {
            o.actions.push_back(QueuedAction {
                id,
                action: Action::Skill(a),
                started: false,
                user: false,
            });
            bump(&mut self.use_stats.commands, "use_skill:queued");
        }
    }

    pub(super) fn skill_front(&mut self, actor: EntityId, id: ActionId, a: SkillAction) {
        if let Some(q) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            .and_then(|o| o.actions.front_mut())
            && q.id == id
        {
            q.action = Action::Skill(a);
        }
    }

    pub(super) fn skill_stop_path(&mut self, actor: EntityId, id: ActionId) {
        if let Some(e) = self.entities.get_mut(&actor)
            && e.locomotion.cause() == Some(MoveCause::Action(id))
        {
            e.locomotion = Locomotion::Idle;
        }
    }

    pub(super) fn skill_pop(&mut self, actor: EntityId, id: ActionId) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
            && o.actions.front().is_some_and(|q| q.id == id)
        {
            o.actions.pop_front();
        }
    }

    pub(super) fn skill_fail(
        &mut self,
        actor: EntityId,
        id: ActionId,
        target: EntityId,
        why: InteractionFailure,
    ) {
        self.skill_stop_path(actor, id);
        self.skill_pop(actor, id);
        let tick = self.tick();
        self.out.push(CoreEvent::InteractionFailed {
            tick,
            action: id,
            actor,
            target,
            reason: why,
        });
    }

    /// Phase 2: one step of the skill action at the front of `owner`'s queue.
    pub(crate) fn step_skill(&mut self, owner: ScriptObject, id: ActionId, mut a: SkillAction) {
        let ScriptObject::Entity(actor) = owner else {
            if let Some(o) = self.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
                o.actions.pop_front();
            }
            return;
        };
        let now = self.now();
        a.first_step.get_or_insert(now);
        let target = a.target;
        if self.known_skill(a.skill) == Some(Known::Demolitions) {
            self.step_demolitions(actor, id, a);
            return;
        }
        if !self.entities.contains_key(&target) {
            self.skill_fail(actor, id, target, InteractionFailure::TargetGone);
            return;
        }
        if self.skill_refusal(actor, a.skill, target, a.item).is_some() {
            self.skill_fail(
                actor,
                id,
                target,
                InteractionFailure::NotAvailable(Unavailable::NoAction),
            );
            return;
        }
        let Some(there) = self.entities.get(&target).map(|e| e.position) else {
            return;
        };
        if actor == target || self.in_reach_of(actor, target, SKILL_RANGE_MM) {
            self.perform_skill(actor, id, &a);
            return;
        }
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            self.skill_fail(actor, id, target, InteractionFailure::Unreachable);
            return;
        }
        let goal = ApproachGoal {
            target: Some(target),
            there,
            range: SKILL_RANGE_MM,
            stop: SteerStopReason::Interaction,
            chase: false,
            reach_across: false,
        };
        match self.approach_step(actor, id, goal, &mut a.approach, &mut a.plans) {
            ApproachStep::Walking | ApproachStep::Planned => self.skill_front(actor, id, a),
            ApproachStep::Unreachable => {
                self.skill_fail(actor, id, target, InteractionFailure::Unreachable);
            }
        }
    }

    fn perform_skill(&mut self, actor: EntityId, id: ActionId, a: &SkillAction) {
        let target = a.target;
        self.skill_stop_path(actor, id);
        self.skill_pop(actor, id);
        let Some(k) = self.known_skill(a.skill) else {
            return;
        };
        let value = self.skill_value(actor, a.skill).unwrap_or_else(|| {
            self.use_stats.rules_unavailable += 1;
            0
        });
        let tier = match self.skill_item(k, a.item) {
            Ok(item) => {
                let tier = self.kit_tier(k, item);
                self.spend_unit(item);
                tier
            }
            Err(_) => 1,
        };
        let tick = self.tick();
        let (roll, dc, effect) = match k {
            Known::ComputerUse => {
                let dc = self.lock_info(target).map_or(0, |l| l.open_dc);
                self.open_pair_die(StreamDomain::Computer, actor, target);
                let roll = self.combat.dice.roll(20);
                let ok = i64::from(roll) + i64::from(value) >= i64::from(dc);
                if ok {
                    if let Some(i) = self
                        .entities
                        .get_mut(&target)
                        .and_then(|e| e.interact.as_deref_mut())
                    {
                        i.last_used_by = Some(actor);
                    }
                    let present = self
                        .script
                        .as_deref()
                        .and_then(|s| s.objects.get(&target))
                        .is_some_and(|o| o.hooks.contains_key(&ScriptHook::Used));
                    if present {
                        let now = self.now();
                        self.queue_job(
                            now,
                            Job::Hook {
                                owner: ScriptObject::Entity(target),
                                hook: ScriptHook::Used,
                                data: EventData::default(),
                            },
                        );
                    }
                }
                let effect = if ok {
                    SkillEffect::ComputerAccessed
                } else {
                    SkillEffect::Failed
                };
                (Some(roll), dc, effect)
            }
            Known::Repair | Known::TreatInjury => {
                let modifiers = self.derived(actor).map(|d| d.values.modifiers);
                let amount = match k {
                    Known::Repair => {
                        SKILL_REPAIR_BASE
                            + SKILL_KIT_STEP * (tier - 1)
                            + tier * value
                            + modifiers.map_or(0, |m| m.int)
                    }
                    _ => SKILL_TREAT_BASE * tier + tier * value + modifiers.map_or(0, |m| m.wis),
                }
                .max(0);
                let max = self.derived(target).map_or(0, |d| d.max_hit_points);
                let healed = self.sheet_mut(target).map_or(0, |s| {
                    let before = s.hit_points;
                    s.hit_points = before.saturating_add(amount).min(max);
                    s.hit_points - before
                });
                (None, 0, SkillEffect::Healed { amount: healed })
            }
            Known::Stealth => {
                let active = !self.is_stealthed(actor);
                self.set_stealth(actor, active, cotoroid_protocol::StealthCause::Command);
                (None, 0, SkillEffect::Stealth { active })
            }
            _ => return,
        };
        bump(
            &mut self.use_stats.commands,
            match effect {
                SkillEffect::Failed => "use_skill:failed",
                _ => "use_skill:done",
            },
        );
        self.out.push(CoreEvent::SkillUsed {
            tick,
            actor,
            skill: a.skill,
            target,
            roll,
            bonus: value,
            dc,
            effect,
        });
    }
}

impl World {
    /// Why the Stealth skill is refused for `actor` on `target` (67c): the
    /// target is the actor itself, and entering needs what
    /// [`Self::stealth_refusal`] asks for. Leaving is never refused.
    pub(crate) fn stealth_skill_refusal(
        &self,
        actor: EntityId,
        target: EntityId,
    ) -> Option<SkillRefusal> {
        use cotoroid_protocol::StealthRefusal as R;
        if actor != target {
            return Some(SkillRefusal::WrongTarget);
        }
        match self.stealth_refusal(actor) {
            None => None,
            Some(R::NotAllowed) => Some(SkillRefusal::Untrained),
            Some(R::NotACreature) => Some(SkillRefusal::WrongTarget),
            Some(_) => Some(SkillRefusal::StealthBlocked),
        }
    }
}
