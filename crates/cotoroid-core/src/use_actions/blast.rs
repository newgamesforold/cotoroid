// SPDX-License-Identifier: GPL-3.0-or-later

//! Blasting a lock open with a mine (KotOR II,
//! ADR-0030 amendment 27). `GameTraits::lock_blast` says whether the game has
//! it and what each mine adds.
//!
//! 1. **Attach.** A Demolitions action of [`super::trap`]: a walk to the lock,
//!    the Set Mine hold, then one check of the mine's `setdc` plus the
//!    difficulty setting, at least 1. A success puts the mine on the lock. A
//!    miss keeps the mine. A miss by more than [`ATTACH_BAD_FAILURE_MARGIN`]
//!    sets it off as a trap where the actor stands.
//! 2. **Blast**, [`BLAST_DELAY_TICKS`] later, whatever the actor has done
//!    since: 20 + a share of Demolitions + the mine's strength against
//!    [`World::unlock_dc`], in and out of combat alike.
//! 3. **Open.** A door unlocks, queues `OnUnlock` and opens
//!    [`DOOR_OPEN_DELAY_TICKS`] later with `OnOpen`. A container only unlocks.
//!
//! The mine is spent whatever the blast does, and nothing here gives
//! experience. `NotBlastable` is not read.
//!
//! Provisional (the research is silent): a lock that needs its key refuses a
//! mine, as it refuses Security; a mine put on an object whose trap nobody has
//! found is not attached and is kept.

use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, ExtraAction, ItemId, LockRefusal, ObjectAction, Position,
    RejectReason, ScriptHook, SkillEffect, UnlockMethod,
};

use super::skill::SkillAction;
use super::trap::{MINE_RANKS_BONUS, MINE_RANKS_NEEDED, TrapOp};
use super::{FIXED_SKILL_ROLL, bump};
use crate::script::Job;
use crate::world::World;

/// From the attached mine to its blast: 3 s.
pub const BLAST_DELAY_TICKS: u64 = 180;
/// From the blast to the opening of the door: 1 s.
pub const DOOR_OPEN_DELAY_TICKS: u64 = 60;
/// A check more than this far under its difficulty sets the mine off.
pub const ATTACH_BAD_FAILURE_MARGIN: i32 = 10;
/// The fixed part of a blast.
const BLAST_BASE: i32 = 20;
/// The part of Demolitions that counts against a door: one half.
const DOOR_SKILL_SHARE: i32 = 2;
/// The part that counts against a container: one twentieth.
const CONTAINER_SKILL_SHARE: i32 = 20;

impl World {
    /// What a mine of `trap_type` adds to its blast; `None` in a game without
    /// the action.
    fn blast_strength(&self, trap_type: i32) -> Option<i32> {
        let mines = self.game.traits().lock_blast?;
        Some(
            mines
                .iter()
                .find(|(row, _)| *row == trap_type)
                .map_or(0, |(_, strength)| *strength),
        )
    }

    /// The share of `actor`'s Demolitions that counts against `target`.
    fn blast_skill(&self, actor: EntityId, target: EntityId) -> i32 {
        let door = self
            .entities
            .get(&target)
            .is_some_and(|e| e.kind == EntityKind::Door);
        let share = if door {
            DOOR_SKILL_SHARE
        } else {
            CONTAINER_SKILL_SHARE
        };
        self.skill_value(actor, self.demolitions_row()).unwrap_or(0) / share
    }

    /// What attaching a mine of `trap_type` asks for.
    fn attach_dc(&self, trap_type: i32) -> i32 {
        self.trap_row(trap_type)
            .map_or(0, |r| r.set_dc)
            .saturating_add(self.lock_difficulty_step())
            .max(1)
    }

    /// Whether a mine on the lock of `target` has yet to go off.
    pub(crate) fn blast_waits_on(&self, target: EntityId) -> bool {
        self.script.as_deref().is_some_and(|s| {
            s.queue
                .values()
                .any(|j| matches!(j, Job::LockBlast { target: t, .. } if *t == target))
        })
    }

    /// Why no mine can go on this lock, whatever the mine and the actor.
    pub(crate) fn blast_refusal(&self, target: EntityId) -> Option<LockRefusal> {
        let kind = self.entities.get(&target).map(|e| e.kind);
        let Some(data) = self.interactable(target).filter(|i| {
            !i.is_static && matches!(kind, Some(EntityKind::Door | EntityKind::Placeable))
        }) else {
            return Some(LockRefusal::NotLockable);
        };
        if !self.is_locked(target) || (kind == Some(EntityKind::Door) && data.open) {
            return Some(LockRefusal::NotLocked);
        }
        data.lock
            .as_ref()
            .is_some_and(|l| l.key_required)
            .then_some(LockRefusal::KeyRequired)
    }

    /// The eligibility function of `AttachMine` (command and affordance).
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_attach_mine(
        &self,
        actor: EntityId,
        item: ItemId,
        target: EntityId,
    ) -> Result<(), RejectReason> {
        if self.game.traits().lock_blast.is_none() {
            return Err(RejectReason::UnsupportedCommand);
        }
        self.check_player_action(actor, target)?;
        if let Some(r) = self.blast_refusal(target) {
            return Err(RejectReason::CannotUnlock(r));
        }
        match self.trap_op_refusal(actor, TrapOp::Attach, target, Some(item)) {
            Some(r) => Err(RejectReason::CannotTrap(r)),
            None => Ok(()),
        }
    }

    /// The mine a locked object offers `actor` beside Security and Bash: the
    /// weakest of the party's that opens the lock outside combat, else the
    /// strongest the actor can attach, else the easiest to attach. `None` in a
    /// game without the action or a party without a mine.
    pub(crate) fn mine_offer(&self, actor: EntityId, target: EntityId) -> Option<ExtraAction> {
        self.game.traits().lock_blast?;
        let row = self.demolitions_row();
        let mut hand = BLAST_BASE.saturating_add(self.skill_value(actor, row).unwrap_or(0));
        if self.skill_ranks(actor, row) >= MINE_RANKS_NEEDED {
            hand = hand.saturating_add(MINE_RANKS_BONUS);
        }
        let blast = BLAST_BASE.saturating_add(self.blast_skill(actor, target));
        let dc = self.unlock_dc(target);
        let (_, item, opens) = self
            .party_pack_holders()
            .iter()
            .flat_map(|m| self.items.store.inventory(*m).iter().copied())
            .filter_map(|item| {
                let trap_type = self.kit_trap_type(item)?;
                let strength = self.blast_strength(trap_type)?;
                let set_dc = self.attach_dc(trap_type);
                let fits = hand >= set_dc;
                let opens = fits && blast.saturating_add(strength) >= dc;
                let order = match (opens, fits) {
                    (true, _) => (0, strength, set_dc),
                    (false, true) => (1, -strength, set_dc),
                    (false, false) => (2, set_dc, -strength),
                };
                Some((order, item, opens))
            })
            .min()?;
        Some(ExtraAction {
            action: ObjectAction::AttachMine { item, opens },
            unavailable: self.validate_attach_mine(actor, item, target).err(),
        })
    }

    /// The check that puts a mine on a lock.
    pub(super) fn attempt_attach(
        &mut self,
        actor: EntityId,
        a: &SkillAction,
        target: EntityId,
        bonus: i32,
    ) -> (i32, u32, SkillEffect) {
        let Some((item, trap_type)) = a.item.and_then(|i| Some((i, self.kit_trap_type(i)?))) else {
            return (0, 0, SkillEffect::Failed);
        };
        let dc = self.attach_dc(trap_type);
        let roll = self.demolitions_roll(actor, target, TrapOp::Attach.purpose());
        let total = i64::from(roll) + i64::from(bonus);
        if total >= i64::from(dc) {
            if self.is_trapped(target) {
                // A trap nobody has found holds the place.
                self.traps.count("attach_trapped");
                return (dc, roll, SkillEffect::Failed);
            }
            self.spend_unit(item);
            self.traps.count("attached");
            let due = self.now().saturating_add(BLAST_DELAY_TICKS);
            self.queue_job(
                due,
                Job::LockBlast {
                    actor,
                    target,
                    trap_type,
                },
            );
            return (dc, roll, SkillEffect::MineAttached);
        }
        if total >= i64::from(dc) - i64::from(ATTACH_BAD_FAILURE_MARGIN) {
            self.traps.count("failed");
            return (dc, roll, SkillEffect::Failed);
        }
        self.traps.count("bad_failure");
        self.spend_unit(item);
        // Where the actor stands, as a mine laid badly: the script's blast
        // looks for a clear line, and the lock is in a wall.
        let at = self
            .entities
            .get(&actor)
            .map_or(Position::new(0, 0, 0), |e| e.position);
        let fired = self
            .make_mine(actor, trap_type, at)
            .is_some_and(|trap| self.fire_trap_forced(trap, actor));
        let effect = if fired {
            SkillEffect::TrapSetOff
        } else {
            SkillEffect::Failed
        };
        (dc, roll, effect)
    }

    /// The mine on the lock of `target` goes off. A lock
    /// opened meanwhile leaves nothing to blast.
    pub(crate) fn blast_lock(&mut self, actor: EntityId, target: EntityId, trap_type: i32) {
        if !self.entities.contains_key(&target) || !self.is_locked(target) {
            self.traps.count("blast_moot");
            return;
        }
        let strength = self.blast_strength(trap_type).unwrap_or(0);
        let bonus = self.blast_skill(actor, target);
        let dc = self.unlock_dc(target);
        let success = BLAST_BASE.saturating_add(bonus).saturating_add(strength) >= dc;
        let tick = self.tick();
        self.out.push(CoreEvent::UnlockAttempted {
            tick,
            actor,
            target,
            method: UnlockMethod::Mine { strength },
            roll: Some(FIXED_SKILL_ROLL),
            bonus,
            dc,
            success,
        });
        bump(
            &mut self.use_stats.unlocks,
            if success {
                "mine:opened"
            } else {
                "mine:failed"
            },
        );
        if !success {
            return;
        }
        self.unlock(target, Some(actor));
        let now = self.now();
        self.run_object_hook(target, ScriptHook::Unlock);
        if self
            .entities
            .get(&target)
            .is_some_and(|e| e.kind == EntityKind::Door)
        {
            self.queue_job(
                now.saturating_add(DOOR_OPEN_DELAY_TICKS),
                Job::BlastedDoorOpens {
                    actor,
                    door: target,
                },
            );
        }
    }

    /// The blasted door opens and runs its `OnOpen`, unless it was
    /// opened or locked again within the second. An exit run by scripts stays
    /// shut, as when it is opened by hand (ADR-0023 amendment 8).
    pub(crate) fn open_blasted_door(&mut self, actor: EntityId, door: EntityId) {
        let Some(data) = self.interactable(door) else {
            return;
        };
        let scripted_exit = data.scripted_exit;
        if data.open || self.is_locked(door) {
            return;
        }
        if scripted_exit {
            if let Some(i) = self
                .entities
                .get_mut(&door)
                .and_then(|e| e.interact.as_deref_mut())
            {
                i.last_opened_by = Some(actor);
            }
        } else {
            self.set_open(door, actor, true);
        }
        self.run_object_hook(door, ScriptHook::Open);
    }
}
