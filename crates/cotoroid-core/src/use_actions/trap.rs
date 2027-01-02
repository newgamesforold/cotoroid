// SPDX-License-Identifier: GPL-3.0-or-later

//! Disarming, recovering and laying traps with Demolitions (ADR-0030
//! amendment 3, `specs/traps.md`), the skill-checked interaction that
//! `UseSkill` on Demolitions and the commands `DisarmTrap`, `RecoverTrap`
//! and `SetTrap` queue. It follows the lock act ([`super::locks`]): a walk
//! into reach, then one attempt of `roll + skill` against a difficulty. The roll is a fixed
//! [`FIXED_SKILL_ROLL`] outside combat (no die is drawn) and one `d20` in
//! combat ([`World::in_combat`] of the actor).
//!
//! | Act | Target | Difficulty | Success | Failure |
//! |---|---|---|---|---|
//! | Disarm | a detected, armed, disarmable trap | the trap's `DisarmDC` | the trap is spent, `OnDisarm` is queued | nothing; a bad failure sets the trap off |
//! | Recover | the same | `DisarmDC` + [`RECOVER_DC_BONUS`] | spent, and the kit of its type goes into the pack | the same |
//! | Set | a trap kit in the pack (property `ITEM_PROPERTY_TRAP`, subtype a row of `traps.2da`) | the row's `setdc` | one kit is spent; a mine of the party's faction is laid at the actor | the kit is kept; a bad failure spends it and sets the mine off at the actor |
//!
//! Who disarms or recovers a mine on the floor stops [`MINE_REACH_MM`] and their
//! own personal space from its middle, whatever its size (ADR-0030 amendment 34).
//! That is outside the mines of the games, so nobody walks onto the mine they
//! work on. Nothing spares who does step on it.
//!
//! A **bad failure** of a disarm sets the mine off only when the total is strictly
//! under the difficulty by [`DISARM_BAD_FAILURE_MARGIN`] (Disable) or
//! [`RECOVER_BAD_FAILURE_MARGIN`] (Recover); a failure between that and the difficulty
//! does nothing (no natural-1 rule). Laying keeps its own rule: a natural 1 or a total
//! [`BAD_FAILURE_MARGIN`] or more under the difficulty. Retries are free (as for locks). Laying a mine adds [`MINE_RANKS_BONUS`] when the actor has
//! [`MINE_RANKS_NEEDED`] or more trained ranks of Demolitions (ranks, not the
//! derived value).
//!
//! A mine on a lock (KotOR II) is the same action with its own check:
//! [`super::blast`].
//!
//! A mine laid with the skill has `detectdcmod` and `disarmdcmod` of its row as its
//! difficulties, no arming time (it is live when it is laid) and a square
//! area of [`crate::traps::MINE_HALF_WIDTH_MM`] each side of its centre. The actor needs
//! ranks in Demolitions when `skills.2da` says the skill cannot be used
//! untrained.
//!
//! Set Mine waits [`SET_ANIMATION_TICKS`] (2.0 s) the same way,
//! the mine being registered at the actor's spot (the proximity within 1.5 m of
//! the research is the actor's own position, so there is no walk). A trap
//! immunity (`IMMUNITY_TYPE_TRAP`) blocks the forced activation of a bad
//! failure.
//!
//! Disable Mine and Recover Mine wait [`DISARM_ANIMATION_TICKS`] (4.5 s) in reach
//! before the check resolves; a queue replaced
//! meanwhile drops the action unresolved (provisional: interruption is
//! unresolved in the research).
//! While it waits the actor plays its model's disarm clip ([`DISARM_CLIP`], one
//! `AnimationStarted` at the start), where the model has it: the clip of the
//! humanoid models runs about as long as the wait. Which clip the original plays is not
//! researched (a design choice, provisional).
//! A Security attempt plays [`UNLOCK_DOOR_CLIP`] or [`UNLOCK_CONTAINER_CLIP`].
//! Laying a mine plays [`SET_CLIP`] through its 2 s wait. A frontend ends either clip when its actor walks
//! off ([`WORK_CLIPS`]).
//!
//! The disarm numbers and the laying numbers come from the research. Nothing here names a tag,
//! resref or module of the game.

use cotoroid_protocol::{
    ActionId, CoreEvent, EntityId, EntityKind, InteractionFailure, ItemId, Position, RejectReason,
    SkillEffect, SkillRefusal, SteerStopReason, TrapRefusal, Unavailable,
};

use super::FIXED_SKILL_ROLL;
use super::bump;
use super::skill::{SKILL_RANGE_MM, SkillAction};
use crate::interact::{ApproachGoal, ApproachStep, DOOR_RANGE_MM, within};
use crate::script::animation::scaled_ticks;
use crate::world::{World, movable};

/// added to the disarm difficulty to recover the kit.
pub const RECOVER_DC_BONUS: i32 = 10;
/// How far from the middle of a mine on the floor somebody works on it, their
/// own personal space not counted, millimetres.
pub const MINE_REACH_MM: i64 = 2_250;
/// a disable total strictly this far under the difficulty
/// sets the mine off (no natural-1 rule).
pub const DISARM_BAD_FAILURE_MARGIN: i32 = 10;
/// a recover total strictly this far under its own
/// difficulty (`DisarmDC` + [`RECOVER_DC_BONUS`]) sets the mine off.
pub const RECOVER_BAD_FAILURE_MARGIN: i32 = 5;
/// Placement only (unchanged): a total this far under the
/// difficulty is a bad failure (so is a natural 1).
pub const BAD_FAILURE_MARGIN: i32 = 5;
/// trained ranks of Demolitions that earn the placement
/// bonus.
pub const MINE_RANKS_NEEDED: i32 = 5;
/// the bonus on the placement check at
/// [`MINE_RANKS_NEEDED`] ranks.
pub const MINE_RANKS_BONUS: i32 = 2;
/// the animation action Disable Mine and Recover Mine queue
/// once the actor is in reach and facing, 4.5 s at 60 ticks per second.
pub const DISARM_ANIMATION_TICKS: u64 = 270;
/// Set Mine's hold after the proximity check (2.0 s at 60
/// ticks per second), before the check resolves and the mine is registered.
pub const SET_ANIMATION_TICKS: u64 = 120;
/// The clip played through that wait, where the actor's model has it
/// (provisional: a design choice, not researched).
pub const DISARM_CLIP: &str = "disablemine";
/// The clip played as a mine is laid, for its own length, where the actor's
/// model has it, through the Set Mine hold (provisional: a design choice,
/// not researched).
pub const SET_CLIP: &str = "setmine";
/// The clips of a Security attempt on a door and on a container, for their own
/// length (a behaviour description, medium confidence, for the clips). Nothing
/// waits on them: the lock is judged as the clip starts.
pub const UNLOCK_DOOR_CLIP: &str = "unlockdr";
/// See [`UNLOCK_DOOR_CLIP`].
pub const UNLOCK_CONTAINER_CLIP: &str = "unlockcntr";
/// The work clips of this module: a frontend ends one when its actor walks
/// off (the action was dropped).
pub const WORK_CLIPS: [&str; 4] = [
    DISARM_CLIP,
    SET_CLIP,
    UNLOCK_DOOR_CLIP,
    UNLOCK_CONTAINER_CLIP,
];
/// `SUBSKILL_FLAGTRAP`.
pub const SUBSKILL_FLAG: i32 = 100;
/// `SUBSKILL_RECOVERTRAP`.
pub const SUBSKILL_RECOVER: i32 = 101;
/// `SUBSKILL_EXAMINETRAP`.
pub const SUBSKILL_EXAMINE: i32 = 102;

/// The sub-skill of a mine being attached to a lock (ours: no script constant
/// has it; [`super::blast`]).
pub(crate) const SUBSKILL_ATTACH: i32 = 1_000;

/// `skip_serializing_if` for the sub-skill of a skill action.
#[must_use]
pub fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

/// What a Demolitions attempt does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrapOp {
    Disarm,
    Recover,
    Set,
    /// A mine on the lock of a door or container ([`super::blast`]).
    Attach,
    /// `SUBSKILL_FLAGTRAP`: marks a found trap as seen by the party.
    Flag,
    /// `SUBSKILL_EXAMINETRAP`: nothing to do (the snapshot lists the trap).
    Examine,
}

impl TrapOp {
    /// The sub-skill the queued action carries.
    pub(crate) const fn sub(self) -> i32 {
        match self {
            Self::Recover => SUBSKILL_RECOVER,
            Self::Flag => SUBSKILL_FLAG,
            Self::Examine => SUBSKILL_EXAMINE,
            Self::Attach => SUBSKILL_ATTACH,
            Self::Disarm | Self::Set => 0,
        }
    }

    pub(super) const fn purpose(self) -> u64 {
        match self {
            Self::Disarm => 2,
            Self::Recover => 3,
            Self::Set => 4,
            Self::Flag | Self::Examine => 5,
            Self::Attach => 6,
        }
    }
}

/// A stable name of a trap-command refusal.
#[must_use]
pub const fn trap_refusal_name(r: TrapRefusal) -> &'static str {
    match r {
        TrapRefusal::NotATrap => "not_a_trap",
        TrapRefusal::NotDetected => "not_detected",
        TrapRefusal::NotDisarmable => "not_disarmable",
        TrapRefusal::NotRecoverable => "not_recoverable",
        TrapRefusal::Untrained => "untrained",
        TrapRefusal::WrongItem => "wrong_item",
        TrapRefusal::NoScripts => "no_scripts",
        TrapRefusal::AlreadyMined => "already_mined",
        _ => "other",
    }
}

fn skill_refusal_of(r: TrapRefusal) -> SkillRefusal {
    match r {
        TrapRefusal::Untrained => SkillRefusal::Untrained,
        TrapRefusal::WrongItem => SkillRefusal::WrongItem,
        TrapRefusal::NoScripts => SkillRefusal::Deferred,
        _ => SkillRefusal::WrongTarget,
    }
}

impl World {
    /// Starts the work clip `clip` on `actor`, when its model has it, for
    /// `ticks` (`None`: the clip's own length). Presentation only: nothing
    /// waits on the clip ([`DISARM_CLIP`], [`SET_CLIP`]).
    pub(crate) fn emit_work_clip(
        &mut self,
        actor: EntityId,
        now: u64,
        clip: &str,
        ticks: Option<u64>,
    ) {
        let length = self
            .script
            .as_deref()
            .and_then(|s| s.animations.get(&actor))
            .and_then(|m| m.length(clip));
        let Some(length) = length else {
            return;
        };
        let ticks = ticks.unwrap_or_else(|| scaled_ticks(length, 1000));
        if ticks == 0 {
            return;
        }
        self.out.push(CoreEvent::AnimationStarted {
            tick: cotoroid_protocol::Tick(now),
            entity: actor,
            animation: clip.to_owned(),
            looping: false,
            speed_milli: 1000,
            ticks: Some(ticks),
        });
    }

    /// The row of the Demolitions skill (the registry's `SKILL_DEMOLITIONS`).
    pub(crate) fn demolitions_row(&self) -> i32 {
        self.script_constant("SKILL_DEMOLITIONS", 1)
    }

    /// The trap type a kit lays: the subtype of its `ITEM_PROPERTY_TRAP`
    /// property, when the item is a trap kit and the table has the row.
    #[must_use]
    pub fn kit_trap_type(&self, item: ItemId) -> Option<i32> {
        let kit = self.script_constant("BASE_ITEM_TRAP_KIT", 58);
        let prop = self.script_constant("ITEM_PROPERTY_TRAP", 46);
        let it = self.item(item)?;
        if it.base_item != kit {
            return None;
        }
        let ty = it
            .props
            .iter()
            .find(|p| p.name == prop && p.upgrade.is_none())?
            .subtype;
        self.trap_row(ty).map(|_| ty)
    }

    /// Whether `actor` cannot work on mines for want of training: no ranks in
    /// Demolitions, which cannot be used untrained. A menu greys out Disarm
    /// and Recover for them.
    #[must_use]
    pub fn demolitions_untrained(&self, actor: EntityId) -> bool {
        self.skill_untrained_blocked(actor, self.demolitions_row())
    }

    /// Why the act is refused for these arguments, in check order.
    pub(crate) fn trap_op_refusal(
        &self,
        actor: EntityId,
        op: TrapOp,
        target: EntityId,
        item: Option<ItemId>,
    ) -> Option<TrapRefusal> {
        if matches!(
            op,
            TrapOp::Disarm | TrapOp::Recover | TrapOp::Flag | TrapOp::Examine
        ) {
            let Some(info) = self.traps.traps.get(&target).filter(|i| i.armed) else {
                return Some(TrapRefusal::NotATrap);
            };
            if !(info.flagged || info.laid) {
                return Some(TrapRefusal::NotDetected);
            }
            if matches!(op, TrapOp::Flag | TrapOp::Examine) {
                return None;
            }
            if !info.disarmable {
                return Some(TrapRefusal::NotDisarmable);
            }
            if op == TrapOp::Recover
                && self
                    .trap_row(info.trap_type)
                    .and_then(|r| r.item.as_ref())
                    .is_none()
            {
                return Some(TrapRefusal::NotRecoverable);
            }
        } else {
            let ok =
                item.is_some_and(|i| self.kit_trap_type(i).is_some() && self.party_holds_item(i));
            if !ok {
                return Some(TrapRefusal::WrongItem);
            }
            if op == TrapOp::Attach && (self.trap_seen(target) || self.blast_waits_on(target)) {
                return Some(TrapRefusal::AlreadyMined);
            }
        }
        if self.demolitions_untrained(actor) {
            return Some(TrapRefusal::Untrained);
        }
        None
    }

    /// The eligibility function of `DisarmTrap`, `RecoverTrap` and
    /// `SetTrap` (for `SetTrap`, `target` is the actor).
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub(crate) fn validate_trap_command(
        &self,
        actor: EntityId,
        op: TrapOp,
        target: EntityId,
        item: Option<ItemId>,
    ) -> Result<(), RejectReason> {
        self.check_player_action(actor, target)?;
        match self.trap_op_refusal(actor, op, target, item) {
            Some(r) => Err(RejectReason::CannotTrap(r)),
            None => Ok(()),
        }
    }

    /// The Demolitions arm of `UseSkill`'s validation: an item names a mine
    /// to lay, otherwise the target is a trap to disarm.
    pub(crate) fn demolitions_refusal(
        &self,
        actor: EntityId,
        target: EntityId,
        item: Option<ItemId>,
    ) -> Option<SkillRefusal> {
        let (op, target) = if item.is_some() {
            (TrapOp::Set, actor)
        } else {
            (TrapOp::Disarm, target)
        };
        self.trap_op_refusal(actor, op, target, item)
            .map(skill_refusal_of)
    }

    /// Turns `actor` to look at `there` (nothing when it stands on it).
    fn face_point(&mut self, actor: EntityId, there: Position) {
        if let Some(e) = self.entities.get_mut(&actor)
            && let Some(f) = crate::angle::facing_from_direction(
                there.x_mm - e.position.x_mm,
                there.y_mm - e.position.y_mm,
            )
        {
            e.facing = f;
        }
    }

    fn op_of(a: &SkillAction) -> TrapOp {
        match a.sub {
            SUBSKILL_RECOVER => TrapOp::Recover,
            SUBSKILL_FLAG => TrapOp::Flag,
            SUBSKILL_EXAMINE => TrapOp::Examine,
            SUBSKILL_ATTACH => TrapOp::Attach,
            _ if a.item.is_some() => TrapOp::Set,
            _ => TrapOp::Disarm,
        }
    }

    /// Phase 2: one step of a Demolitions action at the front of the queue.
    pub(super) fn step_demolitions(&mut self, actor: EntityId, id: ActionId, mut a: SkillAction) {
        let op = Self::op_of(&a);
        let target = if op == TrapOp::Set { actor } else { a.target };
        if !self.entities.contains_key(&target) {
            self.skill_fail(actor, id, target, InteractionFailure::TargetGone);
            return;
        }
        let lock_gone = op == TrapOp::Attach && self.blast_refusal(target).is_some();
        if lock_gone || self.trap_op_refusal(actor, op, target, a.item).is_some() {
            self.skill_fail(
                actor,
                id,
                target,
                InteractionFailure::NotAvailable(Unavailable::NoAction),
            );
            return;
        }
        let (Some(here), Some(there)) = (
            self.entities.get(&actor).map(|e| e.position),
            self.trap_center(target),
        ) else {
            return;
        };
        // A mine goes on a lock from where the lock is picked.
        let range = match op {
            TrapOp::Attach
                if self
                    .entities
                    .get(&target)
                    .is_some_and(|e| e.kind == EntityKind::Door) =>
            {
                DOOR_RANGE_MM
            }
            TrapOp::Disarm | TrapOp::Recover | TrapOp::Flag | TrapOp::Examine
                if !self.trap_area(target).is_empty() =>
            {
                MINE_REACH_MM + self.placement_radius_of(actor)
            }
            _ => SKILL_RANGE_MM,
        };
        let reached = if op == TrapOp::Attach {
            self.in_reach_of(actor, target, range)
        } else {
            actor == target || within(here, there, range)
        };
        if reached {
            if matches!(
                op,
                TrapOp::Disarm | TrapOp::Recover | TrapOp::Set | TrapOp::Attach
            ) {
                let now = self.now();
                let (hold, clip) = if matches!(op, TrapOp::Set | TrapOp::Attach) {
                    (SET_ANIMATION_TICKS, SET_CLIP)
                } else {
                    (DISARM_ANIMATION_TICKS, DISARM_CLIP)
                };
                if a.work_until.is_none() {
                    // "Once approach and facing are complete":
                    // the actor turns to the mine before the staged action.
                    // The turn is immediate, as a melee approach's is
                    // (`combat::face`); no turn rate is stated.
                    self.face_point(actor, there);
                    self.emit_work_clip(actor, now, clip, Some(hold));
                }
                let until = *a.work_until.get_or_insert(now + hold);
                if now < until {
                    self.skill_stop_path(actor, id);
                    self.skill_front(actor, id, a);
                    return;
                }
            }
            self.perform_trap_op(actor, id, &a, op, target);
            return;
        }
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            self.skill_fail(actor, id, target, InteractionFailure::Unreachable);
            return;
        }
        let goal = ApproachGoal {
            target: Some(target),
            there,
            range,
            stop: SteerStopReason::Interaction,
            chase: false,
            reach_across: op == TrapOp::Attach,
        };
        match self.approach_step(actor, id, goal, &mut a.approach, &mut a.plans) {
            ApproachStep::Walking | ApproachStep::Planned => self.skill_front(actor, id, a),
            ApproachStep::Unreachable => {
                self.skill_fail(actor, id, target, InteractionFailure::Unreachable);
            }
        }
    }

    fn perform_trap_op(
        &mut self,
        actor: EntityId,
        id: ActionId,
        a: &SkillAction,
        op: TrapOp,
        target: EntityId,
    ) {
        self.skill_stop_path(actor, id);
        self.skill_pop(actor, id);
        if matches!(op, TrapOp::Flag | TrapOp::Examine) {
            if op == TrapOp::Flag
                && let Some(t) = self.traps.traps.get_mut(&target)
            {
                t.flagged = true;
            }
            return;
        }
        let row = self.demolitions_row();
        let mut bonus = self.skill_value(actor, row).unwrap_or_else(|| {
            self.use_stats.rules_unavailable += 1;
            0
        });
        if matches!(op, TrapOp::Set | TrapOp::Attach)
            && self.skill_ranks(actor, row) >= MINE_RANKS_NEEDED
        {
            bonus = bonus.saturating_add(MINE_RANKS_BONUS);
        }
        let (dc, roll, effect) = match op {
            TrapOp::Set => self.attempt_set(actor, a, bonus),
            TrapOp::Attach => self.attempt_attach(actor, a, target, bonus),
            _ => self.attempt_disarm(actor, op, target, bonus),
        };
        bump(
            &mut self.use_stats.commands,
            match effect {
                SkillEffect::Failed => "use_skill:failed",
                _ => "use_skill:done",
            },
        );
        let tick = self.tick();
        self.out.push(CoreEvent::SkillUsed {
            tick,
            actor,
            skill: row,
            target,
            roll: Some(roll),
            bonus,
            dc,
            effect,
        });
    }

    /// The roll of a Demolitions check: fixed outside combat (nothing drawn),
    /// one keyed `d20` of the trap stream in combat.
    pub(super) fn demolitions_roll(
        &mut self,
        actor: EntityId,
        trap: EntityId,
        purpose: u64,
    ) -> u32 {
        if self.in_combat(actor) {
            self.trap_roll(trap, actor, purpose)
        } else {
            FIXED_SKILL_ROLL
        }
    }

    /// Placement: a natural 1 or a total `BAD_FAILURE_MARGIN` or more under `dc`.
    fn bad_failure(roll: u32, bonus: i32, dc: i32) -> bool {
        roll == 1
            || dc.saturating_sub(i32::try_from(roll).unwrap_or(0).saturating_add(bonus))
                >= BAD_FAILURE_MARGIN
    }

    fn attempt_disarm(
        &mut self,
        actor: EntityId,
        op: TrapOp,
        target: EntityId,
        bonus: i32,
    ) -> (i32, u32, SkillEffect) {
        let (base, ty) = self
            .traps
            .traps
            .get(&target)
            .map_or((0, 0), |t| (t.disarm_dc, t.trap_type));
        let dc = base
            + if op == TrapOp::Recover {
                RECOVER_DC_BONUS
            } else {
                0
            };
        let margin = if op == TrapOp::Recover {
            RECOVER_BAD_FAILURE_MARGIN
        } else {
            DISARM_BAD_FAILURE_MARGIN
        };
        let roll = self.demolitions_roll(actor, target, op.purpose());
        if i64::from(roll) + i64::from(bonus) >= i64::from(dc) {
            self.disarm_trap_object(target, actor);
            let mut effect = SkillEffect::TrapDisarmed;
            if op == TrapOp::Recover {
                let kit = self.trap_row(ty).and_then(|r| r.item.clone());
                match kit.and_then(|k| self.create_item_on(&k, actor, 1).ok()) {
                    Some(_) => {
                        self.traps.count("recovered");
                        effect = SkillEffect::TrapRecovered;
                    }
                    None => self.traps.count("kit_missing"),
                }
            }
            (dc, roll, effect)
        } else if i64::from(roll) + i64::from(bonus) < i64::from(dc) - i64::from(margin) {
            self.traps.count("bad_failure");
            if self.fire_trap_forced(target, actor) {
                (dc, roll, SkillEffect::TrapSetOff)
            } else {
                (dc, roll, SkillEffect::Failed)
            }
        } else {
            self.traps.count("failed");
            (dc, roll, SkillEffect::Failed)
        }
    }

    fn attempt_set(
        &mut self,
        actor: EntityId,
        a: &SkillAction,
        bonus: i32,
    ) -> (i32, u32, SkillEffect) {
        let Some(item) = a.item else {
            return (0, 0, SkillEffect::Failed);
        };
        let Some(ty) = self.kit_trap_type(item) else {
            return (0, 0, SkillEffect::Failed);
        };
        let dc = self.trap_row(ty).map_or(0, |r| r.set_dc);
        let roll = self.demolitions_roll(actor, actor, TrapOp::Set.purpose());
        let at: Position = self
            .entities
            .get(&actor)
            .map_or(Position::new(0, 0, 0), |e| e.position);
        if i64::from(roll) + i64::from(bonus) >= i64::from(dc) {
            self.spend_unit(item);
            let effect = match self.make_mine(actor, ty, at) {
                Some(trap) => SkillEffect::MineLaid { trap },
                None => SkillEffect::Failed,
            };
            (dc, roll, effect)
        } else if Self::bad_failure(roll, bonus, dc) {
            self.traps.count("bad_failure");
            self.spend_unit(item);
            let fired = self
                .make_mine(actor, ty, at)
                .is_some_and(|trap| self.fire_trap_forced(trap, actor));
            let effect = if fired {
                SkillEffect::TrapSetOff
            } else {
                SkillEffect::Failed
            };
            (dc, roll, effect)
        } else {
            self.traps.count("failed");
            (dc, roll, SkillEffect::Failed)
        }
    }
}
