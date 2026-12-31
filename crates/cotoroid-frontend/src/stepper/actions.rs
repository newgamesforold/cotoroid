// SPDX-License-Identifier: GPL-3.0-or-later

//! Player actions in the stepper (protocol v11, ADR-0030): using an item,
//! casting a power, and the Security and Bash choices of a locked object.
//! Engine-free, like the rest of the stepper; `world/actions_api.rs`
//! forwards these calls to GDScript.
//!
//! Presentation only: every call builds a command for the leader (or for
//! the actor named by a verification script) and queues it; the core
//! validates it and answers with a `CommandResult`. What a frontend may
//! offer is read from the core (`Query::Powers`, the extra actions of an
//! `Affordance`, `ItemView::usable`); nothing here decides an outcome.

use cotoroid_core::items::slots;
use cotoroid_protocol::{
    AttackMode, CommandId, CoreCommand, DefaultAction, EntityId, ExtraAction, ItemId, ObjectAction,
    PowerView, Query, QueryResult, QueueMode,
};

use super::Stepper;

/// One attack mode of the menu over a hostile target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeOption {
    /// The mode.
    pub mode: AttackMode,
    /// The highest rank of its feat chain the leader has, 1 to 3.
    pub rank: u8,
    /// The weapon in hand is of the mode's kind, so `ModeAttack` would not be
    /// refused for the weapon.
    pub fits: bool,
    /// The feat of that rank (its row in `feats.2da`): the tooltip reads its
    /// description.
    pub feat: i32,
}

/// What the left-hand slot of the leader's equipment shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffHandState {
    /// Nothing in the left hand.
    Empty,
    /// An item is equipped in the left-weapon slot (it is in the equipment
    /// rows).
    Item,
    /// The other end of the double weapon in the right hand.
    DoubleWeapon,
}

/// Why a player-action command could not be queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ActionUiError {
    /// No entity at that index.
    #[error("no entity at that index")]
    UnknownEntity,
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
}

/// The command of a lock action.
fn lock_command(
    action: ObjectAction,
    actor: EntityId,
    target: EntityId,
    queue: QueueMode,
) -> CoreCommand {
    match action {
        ObjectAction::Bash => CoreCommand::Bash {
            actor,
            target,
            queue,
        },
        ObjectAction::AttachMine { item, .. } => CoreCommand::AttachMine {
            actor,
            item,
            target,
            queue,
        },
        _ => CoreCommand::Security {
            actor,
            target,
            queue,
        },
    }
}

impl Stepper {
    pub(super) fn leader_or(&self) -> Result<EntityId, ActionUiError> {
        self.current.control.leader.ok_or(ActionUiError::NoLeader)
    }

    pub(super) fn entity_at(&self, index: usize) -> Result<EntityId, ActionUiError> {
        self.slots
            .get(index)
            .copied()
            .ok_or(ActionUiError::UnknownEntity)
    }

    fn queue_mode(append: bool) -> QueueMode {
        if append {
            QueueMode::Append
        } else {
            QueueMode::Replace
        }
    }

    /// The icon of attack mode `mode` at the rank the leader has it: its feat's
    /// `icon` in `feats.2da`.
    #[must_use]
    pub fn mode_icon_resref(&self, mode: AttackMode) -> Option<String> {
        let leader = self.current.control.leader?;
        let used = self.world.mode_rank(leader, mode)?;
        let feat = cotoroid_rules::FeatId(u32::try_from(used.feat).ok()?);
        self.world.rules()?.feats.get(feat)?.icon.clone()
    }

    /// The icon of power `spell`: its `iconresref` in `spells.2da`.
    #[must_use]
    pub fn power_icon_resref(&self, spell: i32) -> Option<String> {
        let row = cotoroid_rules::SpellId(u32::try_from(spell).ok()?);
        let cell = self
            .world
            .rules()?
            .spells
            .get(row)?
            .extra
            .get("iconresref")?;
        cell.as_deref().map(str::to_ascii_lowercase)
    }

    /// The icon of feat `row`: its `icon` in `feats.2da`.
    #[must_use]
    pub fn feat_icon_resref(&self, row: i32) -> Option<String> {
        let feat = cotoroid_rules::FeatId(u32::try_from(row).ok()?);
        self.world.rules()?.feats.get(feat)?.icon.clone()
    }

    /// The icon of skill `row`: its `icon` in `skills.2da`.
    #[must_use]
    pub fn skill_icon_resref(&self, row: i32) -> Option<String> {
        let skill = cotoroid_rules::SkillId(u32::try_from(row).ok()?);
        self.world.rules()?.skills.get(skill)?.icon.clone()
    }

    /// The icon of class `row`: its `icon` in `classes.2da`.
    #[must_use]
    pub fn class_icon_resref(&self, row: i32) -> Option<String> {
        let class = cotoroid_rules::ClassId(u32::try_from(row).ok()?);
        self.world.rules()?.classes.get(class)?.icon.clone()
    }

    /// The icon of the weapon the leader holds, if any: what the Attack slot
    /// shows.
    #[must_use]
    pub fn leader_weapon_icon_resref(&self) -> Option<String> {
        self.weapon_icon_resref(self.current.control.leader?)
    }

    /// The icon of the weapon that anyone holds, if any.
    #[must_use]
    pub fn weapon_icon_resref(&self, actor: EntityId) -> Option<String> {
        let weapon = cotoroid_core::items::equipped_weapon(&self.world, actor)?;
        self.item_icon_resref(weapon)
    }

    /// The powers `owner` knows, from the core's pure [`Query::Powers`].
    #[must_use]
    pub fn powers(&self, owner: EntityId) -> Vec<PowerView> {
        self.world
            .query(&[Query::Powers { owner }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Powers(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The display names of the powers `owner` knows that worn armour of
    /// `base_item` would block (ADR-0028 amendment 9); empty for anything else.
    #[must_use]
    pub fn powers_blocked_by_armour(&self, owner: EntityId, base_item: i32) -> Vec<String> {
        self.world
            .powers_blocked_by_armour(owner, base_item)
            .into_iter()
            .map(|s| self.power_name(s).unwrap_or_else(|| format!("Power {s}")))
            .collect()
    }

    /// The extra actions (Security, Bash, a mine) the core lists for entity `index`
    /// in the leader's affordances, each with whether its command would be
    /// accepted now. Empty for an object that is not locked.
    #[must_use]
    pub fn object_actions(&self, index: usize) -> Vec<ExtraAction> {
        let Some(id) = self.slots.get(index).copied() else {
            return Vec::new();
        };
        self.affordances()
            .into_iter()
            .find(|a| a.target == id)
            .map(|a| a.extra)
            .unwrap_or_default()
    }

    /// The display name of a mine the core offers on a lock.
    #[must_use]
    pub fn mine_name(&self, item: ItemId) -> String {
        self.hint_item_name(item)
    }

    /// Whether using `item` needs a target the player chooses: its power is
    /// cast against an enemy (the profile's `hostilesetting`). A healing
    /// item does not: it is used on the leader.
    #[must_use]
    pub fn item_needs_target(&self, item: ItemId) -> bool {
        self.world.item_power_is_hostile(item)
    }

    /// Queues `UseItem` of the leader: `target` is the entity index the
    /// power is cast at, the leader itself when `None`. Replaces the
    /// leader's queue.
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `target`.
    pub fn use_item(
        &mut self,
        item: ItemId,
        target: Option<usize>,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = match target {
            Some(i) => self.entity_at(i)?,
            None => actor,
        };
        Ok(self.queue(CoreCommand::UseItem {
            actor,
            item,
            target,
            queue: QueueMode::Replace,
        }))
    }

    /// Queues `UseSkill` of the leader (protocol v28, ADR-0042): `target` is
    /// the entity index the skill is used on, the leader itself when `None`;
    /// the core picks the item to spend.
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `target`.
    pub fn use_skill(
        &mut self,
        skill: i32,
        target: Option<usize>,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = match target {
            Some(i) => self.entity_at(i)?,
            None => actor,
        };
        Ok(self.queue(CoreCommand::UseSkill {
            actor,
            skill,
            target,
            item: None,
            queue: QueueMode::Replace,
        }))
    }

    /// Queues `ModeAttack` of the leader on entity `index` (ADR-0022
    /// amendment 12): the attack of a click, with `mode` for its first
    /// round. The core refuses a mode the leader has no rank of, or one of
    /// the other kind than its weapon (`ModeUnavailable`).
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `index`.
    pub fn mode_attack(
        &mut self,
        mode: AttackMode,
        index: usize,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = self.entity_at(index)?;
        Ok(self.queue(CoreCommand::ModeAttack {
            actor,
            target,
            mode,
            queue: QueueMode::Replace,
        }))
    }

    /// Schedules a `ModeAttack` at core tick `tick` (`--mode-attack` words):
    /// `actor` and `target` are entity indices.
    ///
    /// # Errors
    ///
    /// No entity at `actor` or `target`.
    pub fn schedule_mode_attack(
        &mut self,
        tick: u64,
        actor: usize,
        target: usize,
        mode: AttackMode,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = (self.entity_at(actor)?, self.entity_at(target)?);
        Ok(self.schedule_command(
            tick,
            CoreCommand::ModeAttack {
                actor,
                target,
                mode,
                queue: QueueMode::Replace,
            },
        ))
    }

    /// Schedules a `UseSkill` at core tick `tick` (`--use-skill` words):
    /// `actor` and `target` are entity indices, `item` the item to spend
    /// (`None`: the core picks).
    ///
    /// # Errors
    ///
    /// No entity at `actor` or `target`.
    pub fn schedule_use_skill(
        &mut self,
        tick: u64,
        actor: usize,
        skill: i32,
        target: usize,
        item: Option<ItemId>,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = (self.entity_at(actor)?, self.entity_at(target)?);
        Ok(self.schedule_command(
            tick,
            CoreCommand::UseSkill {
                actor,
                skill,
                target,
                item,
                queue: QueueMode::Replace,
            },
        ))
    }

    /// The attack modes the leader has a rank in, for the menu over a hostile
    /// target: in `AttackMode::ALL` order, each with its highest rank and
    /// whether the weapon in hand fits it (melee modes a melee weapon, ranged
    /// modes a ranged one). Read from the core's own rule
    /// ([`cotoroid_core::World::validate_mode`] decides the command); the menu
    /// offers the fitting ones. Empty without a leader.
    #[must_use]
    pub fn attack_modes(&self) -> Vec<ModeOption> {
        let Some(leader) = self.current.control.leader else {
            return Vec::new();
        };
        AttackMode::ALL
            .into_iter()
            .filter_map(|mode| {
                let used = self.world.mode_rank(leader, mode)?;
                Some(ModeOption {
                    mode,
                    rank: used.rank,
                    fits: self.world.mode_fits_weapon(leader, mode),
                    feat: used.feat,
                })
            })
            .collect()
    }

    /// Whether the core's affordances make `Attack` the default action on
    /// entity `index` (a living hostile creature): where the menu of attack
    /// modes is offered.
    #[must_use]
    pub fn is_attackable(&self, index: usize) -> bool {
        let Some(&target) = self.slots.get(index) else {
            return false;
        };
        // What the HUD draws and offers; the command itself is checked by the core.
        self.with_display_affordances(|list| {
            list.iter()
                .any(|a| a.target == target && a.action == Some(DefaultAction::Attack))
        })
    }

    /// What the leader's left hand holds, for the equipment panel (the core's
    /// own off-hand rule, [`cotoroid_core::World::off_hand`]).
    #[must_use]
    pub fn leader_off_hand(&self) -> OffHandState {
        let Some(leader) = self.current.control.leader else {
            return OffHandState::Empty;
        };
        self.off_hand_of(leader)
    }

    /// What `actor`'s left hand holds (as [`Stepper::leader_off_hand`]).
    #[must_use]
    pub fn off_hand_of(&self, actor: EntityId) -> OffHandState {
        if self
            .equipment(actor)
            .iter()
            .any(|e| e.slot == slots::LEFT_WEAPON)
        {
            OffHandState::Item
        } else if self.world.off_hand(actor).is_some() {
            OffHandState::DoubleWeapon
        } else {
            OffHandState::Empty
        }
    }

    /// Queues `CastPower` of the leader (`target` as for [`Stepper::use_item`]).
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `target`.
    pub fn cast_power(
        &mut self,
        power: i32,
        target: Option<usize>,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = match target {
            Some(i) => self.entity_at(i)?,
            None => actor,
        };
        Ok(self.queue(CoreCommand::CastPower {
            actor,
            power,
            target,
            queue: QueueMode::Replace,
        }))
    }

    /// Queues the lock action `action` of the leader on entity `index`.
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `index`.
    pub fn lock_action(
        &mut self,
        action: ObjectAction,
        index: usize,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = self.entity_at(index)?;
        Ok(self.queue(lock_command(action, actor, target, QueueMode::Replace)))
    }

    /// Schedules a `UseItem` at core tick `tick` (verification scripts; the
    /// `use-item words` of `cotoroid-cli module run --use-item`): `actor`
    /// and `target` are entity indices.
    ///
    /// # Errors
    ///
    /// No entity at `actor` or `target`.
    pub fn schedule_use_item(
        &mut self,
        tick: u64,
        actor: usize,
        item: ItemId,
        target: usize,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = (self.entity_at(actor)?, self.entity_at(target)?);
        Ok(self.schedule_command(
            tick,
            CoreCommand::UseItem {
                actor,
                item,
                target,
                queue: QueueMode::Replace,
            },
        ))
    }

    /// Schedules a `CastPower` at core tick `tick` (`--cast` words).
    ///
    /// # Errors
    ///
    /// No entity at `actor` or `target`.
    pub fn schedule_cast(
        &mut self,
        tick: u64,
        actor: usize,
        power: i32,
        target: usize,
    ) -> Result<CommandId, ActionUiError> {
        let (actor, target) = (self.entity_at(actor)?, self.entity_at(target)?);
        Ok(self.schedule_command(
            tick,
            CoreCommand::CastPower {
                actor,
                power,
                target,
                queue: QueueMode::Replace,
            },
        ))
    }

    /// Schedules a `Security` or `Bash` of the leader on entity `index`
    /// (`--security` and `--bash` words).
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `index`.
    pub fn schedule_lock_action(
        &mut self,
        tick: u64,
        action: ObjectAction,
        index: usize,
        append: bool,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = self.entity_at(index)?;
        let queue = Self::queue_mode(append);
        Ok(self.schedule_command(tick, lock_command(action, actor, target, queue)))
    }
}

impl Stepper {
    /// The leader's current and maximum Force points, the maximum derived
    /// (`None` without a leader or a sheet).
    #[must_use]
    pub fn leader_force_points(&self) -> Option<(i32, i32)> {
        let leader = self.current.control.leader?;
        let current = self.world.sheet(leader)?.force_points;
        let (_, max) = self.world.max_vitality(leader)?;
        Some((current, max))
    }
}

impl Stepper {
    /// **Test-only.** Locks the door or container at entity `index` before a
    /// run (the `--lock` of `cotoroid-cli module run`, for content that has
    /// no locked container). `false` for anything that cannot be locked.
    pub fn lock_object(&mut self, index: usize) -> bool {
        let locked = self
            .slots
            .get(index)
            .copied()
            .is_some_and(|id| self.world.lock_object(id));
        self.affordance_cache.get_mut().take();
        locked
    }
}
