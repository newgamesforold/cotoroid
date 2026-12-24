// SPDX-License-Identifier: GPL-3.0-or-later

//! The four player-action commands (ADR-0030): validation, the plan phase 1
//! queues, and the extra actions of a locked object's affordance.
//!
//! # Validation (first failure wins)
//!
//! 1. The actor checks of ADR-0014 decision 3 with the leader required
//!    (`UnknownEntity`, `NotInParty`, `NotLeader`, `ActorDead`,
//!    `NotCommandable`, `WrongContext`, `InputLocked`: the `Interaction`
//!    class); `NotMovable`; `UnsupportedCommand` when the world has no
//!    action queues.
//! 2. The target exists (`UnknownTarget`).
//! 3. The command's own checks:
//!    * `UseItem`: the item exists (`CannotUse(NoSuchItem)`), a party member
//!      holds it (`NotPossessed`), it has an activation property
//!      (`NotUsable`) whose power the profile's table has (`UnknownPower`),
//!      and the actor's body fits the base item (`DroidOnly`,
//!      `NotForDroids`; amendment 10);
//!    * `CastPower`: the power is a row of the table (`CannotCast(NotAPower)`),
//!      the actor knows it (`NotKnown`), it is for the target's kind
//!      (`DroidsOnly`, `NotOnDroids`) and the actor has the Force points
//!      (`NotEnoughForcePoints`);
//!    * `UseItem` and `CastPower`: a hostile power aimed at a creature that is
//!      not hostile to the actor is `CannotAttack(NotHostile)`, as `Attack`;
//!    * `Security`: [`World::security_refusal`] (`NotLockable`, `NotLocked`,
//!      `KeyRequired`, `Untrained`);
//!    * `Bash`: [`World::bash_refusal`] (`NotLockable`, `Destroyed`,
//!      `NotLocked`, `Plot`, `Unbreakable`).
//!
//!    * `AttachMine`: [`World::validate_attach_mine`].
//!
//! The `Affordances` query lists `Security`, `Bash` and, in KotOR II, one mine
//! for a locked object with the same refusals, so a frontend never offers what the command
//! would refuse.
//!
//! # Phase 1 (`apply_player_action`)
//!
//! `Replace` clears the actor's queue as `Interact` does (a started cast or
//! attack round is kept to its end); the action is queued behind
//! what is left. The result carries the action's id. `Order` joins the
//! actor's order list; `Free` (`UseItem` only) takes effect at once and
//! touches no queue, round or order (ADR-0047).
//!
//! Nothing here names a tag, resref, power or module of the game.

use cotoroid_protocol::{
    ActionId, CancelCause, CastRefusal, CommandClass, CommandId, CoreCommand, EntityId,
    ExtraAction, ObjectAction, Position, QueueMode, RejectReason, SteerStopReason, UseRefusal,
};

use super::bump;
use super::trap::TrapOp;
use crate::combat::{AttackAction, AttackSource};
use crate::interact::{Act, InteractAction, InteractSource};
use crate::powers::{CastAction, CastFlags, CastTarget};
use crate::script::{Action, LocationValue, QueuedAction};
use crate::world::{World, movable};

/// The furthest a thrown item is moved to reach the walkable floor (mm, provisional).
pub const THROW_SNAP_MM: i64 = 1_500;

/// What a validated player-action command will queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlayerKind {
    /// `UseItem`: the item and the power it carries.
    UseItem {
        item: cotoroid_protocol::ItemId,
        spell: i32,
        /// (67e) A place on the floor instead of the target object.
        point: Option<Position>,
    },
    /// `CastPower`.
    CastPower { spell: i32 },
    /// `Security`.
    Security,
    /// `Bash`.
    Bash,
    /// (v29) `DisarmTrap`, `RecoverTrap`, `SetTrap` and `AttachMine`: a
    /// Demolitions act.
    Trap {
        op: super::trap::TrapOp,
        item: Option<cotoroid_protocol::ItemId>,
    },
    /// (ADR-0042) `UseSkill`.
    Skill {
        skill: i32,
        item: Option<cotoroid_protocol::ItemId>,
    },
}

/// A validated player-action command (phase 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlayerPlan {
    pub(crate) actor: EntityId,
    pub(crate) target: EntityId,
    pub(crate) queue: QueueMode,
    pub(crate) kind: PlayerKind,
    /// Given when the result is emitted.
    pub(crate) action: ActionId,
}

impl World {
    /// The actor and target checks every player action shares.
    pub(crate) fn check_player_action(
        &self,
        actor: EntityId,
        target: EntityId,
    ) -> Result<(), RejectReason> {
        self.check_actor(actor, true, Some(CommandClass::Interaction), true)?;
        if !self.entities.get(&actor).is_some_and(|e| movable(e.kind)) {
            return Err(RejectReason::NotMovable);
        }
        if self.script.is_none() {
            return Err(RejectReason::UnsupportedCommand);
        }
        if !self.entities.contains_key(&target) {
            return Err(RejectReason::UnknownTarget);
        }
        Ok(())
    }

    /// Why the player may not aim the power `spell` at `target`: a hostile
    /// power (`spells.2da` `hostilesetting`) aimed at a creature that is not
    /// hostile to `actor` is refused as the player's `Attack` is
    /// (`CannotAttack(NotHostile)`). A power cast on oneself, a friendly
    /// power and a non-creature target are not judged here; scripts and the
    /// AI do not pass through this check.
    pub(crate) fn hostile_aim_refusal(
        &self,
        actor: EntityId,
        spell: i32,
        target: EntityId,
    ) -> Option<RejectReason> {
        if target == actor || !self.power(spell).is_some_and(|p| p.hostile) {
            return None;
        }
        let kind = self.entities.get(&target)?.kind;
        (crate::combat::fights(kind)
            && crate::combat::hostility(self, actor, target) != crate::combat::Hostility::Hostile)
            .then_some(RejectReason::CannotAttack(
                cotoroid_protocol::AttackRefusal::NotHostile,
            ))
    }

    /// The eligibility function of `Security` (command and affordance).
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_security(&self, actor: EntityId, target: EntityId) -> Result<(), RejectReason> {
        self.check_player_action(actor, target)?;
        match self.security_refusal(actor, target) {
            Some(r) => Err(RejectReason::CannotUnlock(r)),
            None => Ok(()),
        }
    }

    /// The eligibility function of `Bash` (command and affordance).
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_bash(&self, actor: EntityId, target: EntityId) -> Result<(), RejectReason> {
        self.check_player_action(actor, target)?;
        match self.bash_refusal(target) {
            Some(r) => Err(RejectReason::CannotUnlock(r)),
            None => Ok(()),
        }
    }

    /// The eligibility function of `UseItem`: the power the item casts.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_use_item(
        &self,
        actor: EntityId,
        item: cotoroid_protocol::ItemId,
        target: EntityId,
    ) -> Result<i32, RejectReason> {
        self.check_player_action(actor, target)?;
        let use_err = |r| Err(RejectReason::CannotUse(r));
        if self.item(item).is_none() {
            return use_err(UseRefusal::NoSuchItem);
        }
        if !self.party_holds_item(item) {
            return use_err(UseRefusal::NotPossessed);
        }
        let Some(spell) = self.item_activation_spell(item) else {
            return use_err(UseRefusal::NotUsable);
        };
        if self.power(spell).is_none() {
            return use_err(UseRefusal::UnknownPower);
        }
        if let Some(r) = self.use_body_refusal(actor, item) {
            return use_err(r);
        }
        // (ADR-0028 amendment 8) An item used on oneself goes on no one else.
        if target != actor && self.power(spell).is_some_and(|p| p.self_only) {
            return use_err(UseRefusal::SelfOnly);
        }
        // (ADR-0028 amendment 8) A friendly item whose
        // script acts on its user (a medpac: the content heals `OBJECT_SELF`)
        // is the user's alone even when its row allows other targets: aimed
        // at another member it would heal the user and leave that member as
        // it was. The script is asked, on a copy of the world, what it does to
        // the target; nothing at all is a refusal, not a silent misfire.
        if target != actor && self.serves_user_only(actor, spell, target) {
            return use_err(UseRefusal::SelfOnly);
        }
        // A hostile item (a grenade) is not used on a creature that is not an
        // enemy, as the player's attack is not.
        if let Some(r) = self.hostile_aim_refusal(actor, spell, target) {
            return Err(r);
        }
        Ok(spell)
    }

    /// (ADR-0028 amendment 8) Whether `actor`'s friendly
    /// power `spell` aimed at `target` does nothing there: its impact script,
    /// run on a copy of the world with the target brought down to 1 hit point
    /// ([`crate::ai::probe::ProbeAim`]), neither heals, harms, holds nor
    /// boosts it. A hostile power, one without a script, or a probe that
    /// cannot run is not judged here.
    #[must_use]
    pub fn serves_user_only(&self, actor: EntityId, spell: i32, target: EntityId) -> bool {
        if self
            .power(spell)
            .is_none_or(|p| p.hostile || p.impact_script.is_none())
        {
            return false;
        }
        let aim = crate::ai::probe::ProbeAim {
            target,
            hurt: true,
            canonical: true,
        };
        let Some(probe) = self.probe_talent(actor, spell, aim) else {
            return false;
        };
        probe
            .failed
            .get(&target)
            .is_none_or(|t| t.gained <= 0 && t.lost <= 0 && t.held_ticks == 0 && t.boost.is_empty())
    }

    /// (ADR-0030 amendment 10) Why `actor`'s body cannot use `item`: the
    /// base item's `droidorhuman` (`baseitems.2da`) is 2 and the actor is not
    /// a droid (`DroidOnly`), or it is 1 and the actor is a droid
    /// (`NotForDroids`). The content's healing scripts act on the item's
    /// user, so a droid repair kit is used by the droid itself. `None` when
    /// the table does not know the base item or the actor has no sheet.
    #[must_use]
    pub fn use_body_refusal(
        &self,
        actor: EntityId,
        item: cotoroid_protocol::ItemId,
    ) -> Option<UseRefusal> {
        let fit = self.item_body_fit(item)?;
        let sheet = self.sheet(actor)?;
        let droid = sheet.race == self.script_constant("RACIAL_TYPE_DROID", 5);
        match fit {
            2 if !droid => Some(UseRefusal::DroidOnly),
            1 if droid => Some(UseRefusal::NotForDroids),
            _ => None,
        }
    }

    /// The body `item`'s base item is made for: its `droidorhuman` cell
    /// (`baseitems.2da`), 1 the living only, 2 droids only, 0 anyone. `None`
    /// when the item or its base item is unknown. The same in both games.
    #[must_use]
    pub fn item_body_fit(&self, item: cotoroid_protocol::ItemId) -> Option<u8> {
        let it = self.item(item)?;
        let row = self.items.stat.table.get(it.base_item)?;
        Some(row.restrict.droid_or_human)
    }

    /// (ADR-0047 section 2) Why `actor` cannot use `item` on `target` as a
    /// free item: a hostile power or a target outside the party (`NotFree`),
    /// or, in combat, a free item within the last round (`ItemThisRound`).
    fn free_item_refusal(
        &self,
        actor: EntityId,
        item: cotoroid_protocol::ItemId,
        target: EntityId,
    ) -> Option<UseRefusal> {
        if self.item_power_is_hostile(item) || !self.control.in_party(target) {
            return Some(UseRefusal::NotFree);
        }
        self.free_item_spent(actor)
            .then_some(UseRefusal::ItemThisRound)
    }

    /// Whether `actor`, in combat, has used a free item within the last
    /// round. Out of combat there is no limit.
    pub(crate) fn free_item_spent(&self, actor: EntityId) -> bool {
        self.in_combat(actor)
            && self
                .combat
                .next_free_item_at
                .get(&actor)
                .is_some_and(|&at| self.tick().0 < at)
    }

    /// The eligibility function of `UseItemAt` (67e): the item checks of
    /// [`Self::validate_use_item`] with the actor as target, and the point
    /// snapped to the walkable floor ([`Self::throw_point`]). Returns the
    /// power and the point the cast aims at.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_use_item_at(
        &self,
        actor: EntityId,
        item: cotoroid_protocol::ItemId,
        point: Position,
    ) -> Result<(i32, Position), RejectReason> {
        let spell = self.validate_use_item(actor, item, actor)?;
        // (ADR-0028 amendment 8) Nor is it thrown at a place.
        if self.power(spell).is_some_and(|p| p.self_only) {
            return Err(RejectReason::CannotUse(UseRefusal::SelfOnly));
        }
        let point = self
            .throw_point(point)
            .ok_or(RejectReason::CannotUse(UseRefusal::NotOnFloor))?;
        Ok((spell, point))
    }

    /// Where a throw at `point` lands (provisional): the
    /// point itself on a world without a walkmesh; else the nearest
    /// walkable point on the ground, with the floor's height, when it is no
    /// further than [`THROW_SNAP_MM`] from `point` (`None` otherwise).
    #[must_use]
    pub fn throw_point(&self, point: Position) -> Option<Position> {
        let Some(mesh) = self.walkmesh() else {
            return Some(point);
        };
        let q = crate::interact::approach::approach_point(mesh, crate::world::to_mm3(point))
            .map(crate::world::from_mm3)?;
        let (dx, dy) = (q.x_mm - point.x_mm, q.y_mm - point.y_mm);
        (dx * dx + dy * dy <= THROW_SNAP_MM * THROW_SNAP_MM).then_some(q)
    }

    /// The eligibility function of `CastPower`.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub fn validate_cast_power(
        &self,
        actor: EntityId,
        power: i32,
        target: EntityId,
    ) -> Result<(), RejectReason> {
        self.check_player_action(actor, target)?;
        let cast_err = |r| Err(RejectReason::CannotCast(r));
        let Some(row) = self.power_for(actor, power) else {
            return cast_err(CastRefusal::NotAPower);
        };
        if !self.knows_power(actor, power) {
            return cast_err(CastRefusal::NotKnown);
        }
        // (ADR-0028 amendment 8) A personal power is cast on oneself.
        if target != actor && row.self_only {
            return cast_err(CastRefusal::SelfOnly);
        }
        // (ADR-0028 amendment 9) The gear must allow it: a lightsaber held,
        // no forbidden armour worn.
        if let Some(why) = self.equipment_refusal_for(actor, power) {
            return cast_err(why);
        }
        // A hostile power is not cast on a creature that is not an enemy, as
        // the player's attack is not.
        if let Some(r) = self.hostile_aim_refusal(actor, power, target) {
            return Err(r);
        }
        // (ADR-0028) The droid
        // powers are offered on droids, those of the living on the living. A
        // script's cast is not held to it.
        if target != actor
            && let Some(why) = self.kind_refusal(row.exclusion, target)
        {
            return cast_err(why);
        }
        // The Force points it asks now: what `EffectForceBody` has the
        // hit points pay is not asked of them.
        let needed = self.force_cost_split(actor, row.cost).force;
        let had = self.sheet(actor).map_or(0, |s| s.force_points);
        if had < needed {
            return cast_err(CastRefusal::NotEnoughForcePoints { needed, had });
        }
        Ok(())
    }

    /// Why a power of `exclusion` is not offered on the creature `target`.
    fn kind_refusal(&self, exclusion: i32, target: EntityId) -> Option<CastRefusal> {
        use crate::powers::table::{EXCLUDES_DROIDS, EXCLUDES_LIVING};
        self.sheet(target)?;
        if self.is_droid(target) {
            (exclusion & EXCLUDES_DROIDS != 0).then_some(CastRefusal::NotOnDroids)
        } else {
            (exclusion & EXCLUDES_LIVING != 0).then_some(CastRefusal::DroidsOnly)
        }
    }

    /// Validates a player-action command completely, without changing
    /// anything (see the module docs), and counts the result.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub(crate) fn validate_player_action(
        &self,
        body: &CoreCommand,
    ) -> Result<PlayerPlan, RejectReason> {
        let planned = match *body {
            CoreCommand::UseItem {
                actor,
                item,
                target,
                queue,
            } => self
                .validate_use_item(actor, item, target)
                .and_then(|spell| {
                    if queue == QueueMode::Free
                        && let Some(r) = self.free_item_refusal(actor, item, target)
                    {
                        return Err(RejectReason::CannotUse(r));
                    }
                    Ok((
                        actor,
                        target,
                        queue,
                        PlayerKind::UseItem {
                            item,
                            spell,
                            point: None,
                        },
                    ))
                }),
            CoreCommand::UseItemAt {
                actor,
                item,
                point,
                queue,
            } => self
                .validate_use_item_at(actor, item, point)
                .map(|(spell, point)| {
                    (
                        actor,
                        actor,
                        queue,
                        PlayerKind::UseItem {
                            item,
                            spell,
                            point: Some(point),
                        },
                    )
                }),
            CoreCommand::CastPower {
                actor,
                power,
                target,
                queue,
            } => self
                .validate_cast_power(actor, power, target)
                .map(|()| (actor, target, queue, PlayerKind::CastPower { spell: power })),
            CoreCommand::Security {
                actor,
                target,
                queue,
            } => self
                .validate_security(actor, target)
                .map(|()| (actor, target, queue, PlayerKind::Security)),
            CoreCommand::Bash {
                actor,
                target,
                queue,
            } => self
                .validate_bash(actor, target)
                .map(|()| (actor, target, queue, PlayerKind::Bash)),
            CoreCommand::UseSkill {
                actor,
                skill,
                target,
                item,
                queue,
            } => self
                .validate_use_skill(actor, skill, target, item)
                .map(|()| {
                    let kind = if self.skill_is_security(skill) {
                        PlayerKind::Security
                    } else {
                        PlayerKind::Skill { skill, item }
                    };
                    (actor, target, queue, kind)
                }),
            CoreCommand::DisarmTrap {
                actor,
                target,
                queue,
            } => self
                .validate_trap_command(actor, TrapOp::Disarm, target, None)
                .map(|()| {
                    let kind = PlayerKind::Trap {
                        op: TrapOp::Disarm,
                        item: None,
                    };
                    (actor, target, queue, kind)
                }),
            CoreCommand::RecoverTrap {
                actor,
                target,
                queue,
            } => self
                .validate_trap_command(actor, TrapOp::Recover, target, None)
                .map(|()| {
                    let kind = PlayerKind::Trap {
                        op: TrapOp::Recover,
                        item: None,
                    };
                    (actor, target, queue, kind)
                }),
            CoreCommand::SetTrap { actor, item, queue } => self
                .validate_trap_command(actor, TrapOp::Set, actor, Some(item))
                .map(|()| {
                    let kind = PlayerKind::Trap {
                        op: TrapOp::Set,
                        item: Some(item),
                    };
                    (actor, actor, queue, kind)
                }),
            CoreCommand::AttachMine {
                actor,
                item,
                target,
                queue,
            } => self.validate_attach_mine(actor, item, target).map(|()| {
                let kind = PlayerKind::Trap {
                    op: TrapOp::Attach,
                    item: Some(item),
                };
                (actor, target, queue, kind)
            }),
            _ => Err(RejectReason::UnsupportedCommand),
        };
        let planned = planned.and_then(|p| {
            // ADR-0047: where `Order` and `Free` are admissible.
            let admissible = matches!(
                (p.2, &p.3),
                (QueueMode::Replace | QueueMode::Append, _)
                    | (QueueMode::Free, PlayerKind::UseItem { point: None, .. })
                    | (
                        QueueMode::Order,
                        PlayerKind::UseItem { .. } | PlayerKind::CastPower { .. }
                    )
            );
            if admissible {
                Ok(p)
            } else {
                Err(RejectReason::UnsupportedCommand)
            }
        });
        planned.map(|(actor, target, queue, kind)| PlayerPlan {
            actor,
            target,
            queue,
            kind,
            action: ActionId(0),
        })
    }

    /// Phase 1: queues what an accepted player action stands for.
    pub(crate) fn apply_player_action(&mut self, command: CommandId, plan: PlayerPlan) {
        let actor = plan.actor;
        if plan.queue == QueueMode::Free {
            self.apply_free_item(&plan);
            return;
        }
        let name = match plan.kind {
            PlayerKind::UseItem { point: None, .. } => "use_item",
            PlayerKind::UseItem { point: Some(_), .. } => "use_item_at",
            PlayerKind::CastPower { .. } => "cast_power",
            PlayerKind::Security => "security",
            PlayerKind::Bash => "bash",
            PlayerKind::Skill { .. } => "use_skill",
            PlayerKind::Trap { .. } => "use_trap",
        };
        bump(&mut self.use_stats.commands, &format!("{name}:queued"));
        let stop = match plan.kind {
            PlayerKind::UseItem { .. } | PlayerKind::CastPower { .. } => SteerStopReason::Cast,
            PlayerKind::Security => SteerStopReason::Interaction,
            PlayerKind::Bash => SteerStopReason::Attack,
            PlayerKind::Skill { .. } | PlayerKind::Trap { .. } => SteerStopReason::Interaction,
        };
        if plan.queue == QueueMode::Replace {
            self.clear_for_player(actor, CancelCause::Replaced, stop);
            self.drop_orders(actor, cotoroid_protocol::OrderDropReason::Replaced);
        }
        let order = plan.queue == QueueMode::Order;
        match plan.kind {
            PlayerKind::UseItem { item, spell, point } => {
                let aim = point.map_or(CastTarget::Object(plan.target), |p| {
                    CastTarget::Location(LocationValue {
                        x_mm: p.x_mm,
                        y_mm: p.y_mm,
                        z_mm: p.z_mm,
                        facing: 0,
                    })
                });
                let mut cast = CastAction::new(
                    spell,
                    aim,
                    CastFlags {
                        cheat: true,
                        ..CastFlags::default()
                    },
                );
                cast.item = Some(item);
                cast.order = order;
                self.push_cast(actor, plan.action, cast, "use_item");
            }
            PlayerKind::CastPower { spell } => {
                let mut cast =
                    CastAction::new(spell, CastTarget::Object(plan.target), CastFlags::default());
                cast.order = order;
                self.push_cast(actor, plan.action, cast, "cast_power");
            }
            PlayerKind::Security => {
                let action = Action::Interact(InteractAction {
                    target: plan.target,
                    act: Act::Security,
                    source: InteractSource::Player(command),
                    first_step: None,
                    approach: None,
                    plans: 0,
                    opening_until: None,
                });
                self.push_front_action(actor, plan.action, action);
                self.interact_stats.queued += 1;
            }
            PlayerKind::Bash => {
                self.push_attack(
                    actor,
                    plan.action,
                    AttackAction::new(plan.target, AttackSource::Bash(command)),
                );
            }
            PlayerKind::Trap { op, item } => {
                let a = super::skill::SkillAction {
                    skill: self.demolitions_row(),
                    target: plan.target,
                    item,
                    source: super::skill::SkillSource::Player(command),
                    first_step: None,
                    approach: None,
                    plans: 0,
                    sub: op.sub(),
                    work_until: None,
                };
                self.push_skill(actor, plan.action, a);
            }
            PlayerKind::Skill { skill, item } => {
                let a = super::skill::SkillAction {
                    skill,
                    target: plan.target,
                    item,
                    source: super::skill::SkillSource::Player(command),
                    first_step: None,
                    approach: None,
                    plans: 0,
                    sub: 0,
                    work_until: None,
                };
                self.push_skill(actor, plan.action, a);
            }
        }
    }

    fn push_cast(&mut self, actor: EntityId, id: ActionId, cast: CastAction, via: &str) {
        if cast.order {
            self.push_order(actor, id, Action::Cast(cast));
        } else {
            self.push_front_action(actor, id, Action::Cast(cast));
        }
        bump(&mut self.powers.stats.queued, via);
    }

    /// (ADR-0047 section 2) The free use of an item: the power takes effect
    /// now. In combat the actor's next free item waits a round.
    fn apply_free_item(&mut self, plan: &PlayerPlan) {
        let PlayerKind::UseItem { item, spell, .. } = plan.kind else {
            return;
        };
        bump(&mut self.use_stats.commands, "use_item:free");
        let mut cast = CastAction::new(
            spell,
            CastTarget::Object(plan.target),
            CastFlags {
                cheat: true,
                ..CastFlags::default()
            },
        );
        cast.item = Some(item);
        let in_combat = self.in_combat(plan.actor);
        if self.free_cast(plan.actor, plan.action, &cast) && in_combat {
            let at = self.tick().0.saturating_add(crate::combat::ROUND_TICKS);
            self.combat.next_free_item_at.insert(plan.actor, at);
        }
    }

    fn push_front_action(&mut self, actor: EntityId, id: ActionId, action: Action) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&actor))
        {
            o.actions.push_back(QueuedAction {
                id,
                action,
                started: false,
                user: false,
            });
        }
    }

    /// The extra actions a locked door or placeable offers `actor` (the
    /// `Affordances` query): `Security` and `Bash`, and a mine where the game
    /// blasts locks and the party has one, each with the refusal its command
    /// would get. Empty for an object that is not locked or
    /// cannot be locked.
    #[must_use]
    pub fn extra_actions(&self, actor: EntityId, target: EntityId) -> Vec<ExtraAction> {
        let lockable = self.entities.get(&target).is_some_and(|e| {
            matches!(
                e.kind,
                cotoroid_protocol::EntityKind::Door | cotoroid_protocol::EntityKind::Placeable
            ) && e.interact.as_deref().is_some_and(|i| !i.is_static)
        });
        if !lockable || !self.is_locked(target) {
            return Vec::new();
        }
        let mut out = vec![
            ExtraAction {
                action: ObjectAction::Security,
                unavailable: self.validate_security(actor, target).err(),
            },
            ExtraAction {
                action: ObjectAction::Bash,
                unavailable: self.validate_bash(actor, target).err(),
            },
        ];
        out.extend(self.mine_offer(actor, target));
        out
    }
}
