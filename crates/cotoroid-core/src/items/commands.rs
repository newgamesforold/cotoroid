// SPDX-License-Identifier: GPL-3.0-or-later

//! The item commands, views and queries of protocol v9 (ADR-0025
//! amendment 1, `specs/items.md` section 9).
//!
//! * `TakeItem`, `TakeAll`, `PutItem` (v33, ADR-0045), `CloseContainer` (v47,
//!   ADR-0045 amendment 1), `Equip` and `Unequip` act **at once**, in phase
//!   1 of the step or of a paused `apply`, in submission order among
//!   themselves; none queues an action, so their result is
//!   `Accepted { action: None }`. A refused command changes nothing.
//! * Each is validated just before it is applied, so a command of a batch
//!   sees the items an earlier command of the same batch moved. Their
//!   events follow the batch's results and come before the consequences of
//!   the other commands (`World::command_phase`).
//! * The check order is the one of ADR-0014 decision 3 (the actor), then the
//!   container, then the item.
//! * [`World::inventory_view`] and [`World::equipment_view`] answer
//!   `Query::Inventory` and `Query::Equipment`.
//!
//! Nothing here names a module, tag or resref of the game, draws a random
//! number or reads a clock.

use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, EntityKind, EquipRefusal, EquippedView, ItemId, ItemPlace,
    ItemView, RejectReason, TakeRefusal,
};

use super::{ItemLocation, ItemRefusal};
use crate::world::World;

/// Whether `body` is one of the item commands.
#[must_use]
pub(crate) fn is_item_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::TakeItem { .. }
            | CoreCommand::TakeAll { .. }
            | CoreCommand::PutItem { .. }
            | CoreCommand::CloseContainer { .. }
            | CoreCommand::Equip { .. }
            | CoreCommand::Unequip { .. }
    )
}

/// The protocol's place of a core location.
#[must_use]
pub(crate) fn place_of(location: ItemLocation) -> ItemPlace {
    match location {
        ItemLocation::Inventory(owner) => ItemPlace::Inventory(owner),
        ItemLocation::Equipped { owner, slot } => ItemPlace::Equipped { owner, slot },
    }
}

fn equip_refusal(r: ItemRefusal) -> EquipRefusal {
    match r {
        ItemRefusal::NoSuchItem => EquipRefusal::NoSuchItem,
        ItemRefusal::NotPossessed => EquipRefusal::NotPossessed,
        ItemRefusal::NotEquipped => EquipRefusal::NotEquipped,
        ItemRefusal::NonEquippable => EquipRefusal::NonEquippable,
        ItemRefusal::BadSlot => EquipRefusal::BadSlot,
        ItemRefusal::SlotNotAllowed => EquipRefusal::SlotNotAllowed,
        ItemRefusal::NotProficient => EquipRefusal::NotProficient,
        ItemRefusal::WrongBody => EquipRefusal::WrongBody,
        ItemRefusal::ClassLimit => EquipRefusal::ClassLimit,
        ItemRefusal::FeatLimit => EquipRefusal::FeatLimit,
        ItemRefusal::AlignmentLimit => EquipRefusal::AlignmentLimit,
        ItemRefusal::AbilityLimit => EquipRefusal::AbilityLimit,
        ItemRefusal::OffHandBlocked => EquipRefusal::OffHandBlocked,
        ItemRefusal::InCombat => EquipRefusal::InCombat,
        // `BadTarget`, `TemplateUnavailable` and `NotACreature` all mean the
        // actor cannot hold the item.
        _ => EquipRefusal::NotACreature,
    }
}

fn take(r: TakeRefusal) -> RejectReason {
    RejectReason::CannotTake(r)
}

/// A stable name of a take refusal (counters, the CLI).
#[must_use]
pub const fn take_refusal_name(r: TakeRefusal) -> &'static str {
    match r {
        TakeRefusal::NotAContainer => "not_a_container",
        TakeRefusal::NotOpen => "not_open",
        TakeRefusal::Locked => "locked",
        TakeRefusal::OutOfRange => "out_of_range",
        TakeRefusal::NoSuchItem => "no_such_item",
        TakeRefusal::NotInContainer => "not_in_container",
        TakeRefusal::Empty => "empty",
        TakeRefusal::NotInPack => "not_in_pack",
        TakeRefusal::PlotItem => "plot_item",
        _ => "other",
    }
}

/// A stable name of an equip refusal (counters, the CLI).
#[must_use]
pub const fn equip_refusal_name(r: EquipRefusal) -> &'static str {
    match r {
        EquipRefusal::NotACreature => "not_a_creature",
        EquipRefusal::NoSuchItem => "no_such_item",
        EquipRefusal::NotPossessed => "not_possessed",
        EquipRefusal::NotEquipped => "not_equipped",
        EquipRefusal::NonEquippable => "non_equippable",
        EquipRefusal::BadSlot => "bad_slot",
        EquipRefusal::SlotNotAllowed => "slot_not_allowed",
        EquipRefusal::NotProficient => "not_proficient",
        EquipRefusal::WrongBody => "wrong_body",
        EquipRefusal::ClassLimit => "class_limit",
        EquipRefusal::FeatLimit => "feat_limit",
        EquipRefusal::AlignmentLimit => "alignment_limit",
        EquipRefusal::AbilityLimit => "ability_limit",
        EquipRefusal::OffHandBlocked => "off_hand_blocked",
        EquipRefusal::InCombat => "in_combat",
        _ => "other",
    }
}

impl World {
    /// Validates and applies one item command (see the module docs).
    ///
    /// # Errors
    ///
    /// The command's reject reason; nothing changed.
    pub(crate) fn run_item_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let result = match *body {
            CoreCommand::TakeItem {
                actor,
                container,
                item,
            } => self.command_take_item(actor, container, item),
            CoreCommand::TakeAll { actor, container } => self.command_take_all(actor, container),
            CoreCommand::PutItem {
                actor,
                container,
                item,
            } => self.command_put_item(actor, container, item),
            CoreCommand::CloseContainer { actor, container } => {
                self.command_close_container(actor, container)
            }
            CoreCommand::Equip { actor, item, slot } => self.command_equip(actor, item, slot),
            CoreCommand::Unequip { actor, item } => self.command_unequip(actor, item),
            _ => Err(RejectReason::UnsupportedCommand),
        };
        let name = match body {
            CoreCommand::TakeItem { .. } => "take_item",
            CoreCommand::TakeAll { .. } => "take_all",
            CoreCommand::PutItem { .. } => "put_item",
            CoreCommand::CloseContainer { .. } => "close_container",
            CoreCommand::Equip { .. } => "equip",
            _ => "unequip",
        };
        let key = format!(
            "{name}:{}",
            if result.is_ok() {
                "accepted"
            } else {
                "rejected"
            }
        );
        *self.items.stats.commands.entry(key).or_insert(0) += 1;
        result
    }

    /// The container checks shared by `TakeItem`, `TakeAll` and `PutItem`, in
    /// order:
    /// exists, is a container, is open, is not locked, is in range.
    fn check_container(&self, actor: EntityId, container: EntityId) -> Result<(), RejectReason> {
        let c = self
            .entities
            .get(&container)
            .ok_or(RejectReason::UnknownTarget)?;
        // A placeable with an inventory, or the body of a dead creature that
        // is no party member (ADR-0025 amendment 4).
        let has_inventory = (c.kind == EntityKind::Placeable
            && c.interact.as_deref().is_some_and(|i| i.has_inventory))
            || (c.kind == EntityKind::Creature
                && self.is_dead(container)
                && !self.control.in_party(container));
        if !has_inventory {
            return Err(take(TakeRefusal::NotAContainer));
        }
        if !c.interact.as_deref().is_some_and(|i| i.open) {
            return Err(take(TakeRefusal::NotOpen));
        }
        if self.is_locked(container) {
            return Err(take(TakeRefusal::Locked));
        }
        if !self.in_reach_of(actor, container, self.placeable_range_mm(actor)) {
            return Err(take(TakeRefusal::OutOfRange));
        }
        Ok(())
    }

    fn command_take_item(
        &mut self,
        actor: EntityId,
        container: EntityId,
        item: ItemId,
    ) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            true,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        self.check_container(actor, container)?;
        match self.items.store.get(item) {
            None => return Err(take(TakeRefusal::NoSuchItem)),
            Some(it) if it.location != ItemLocation::Inventory(container) => {
                return Err(take(TakeRefusal::NotInContainer));
            }
            Some(_) => {}
        }
        self.transfer_item_by(item, actor, Some(actor))
            .map(|_| ())
            .map_err(|_| take(TakeRefusal::NoSuchItem))
    }

    fn command_take_all(
        &mut self,
        actor: EntityId,
        container: EntityId,
    ) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            true,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        self.check_container(actor, container)?;
        self.release_remains(container);
        let items: Vec<ItemId> = self.items.store.inventory(container).to_vec();
        if items.is_empty() {
            return Err(take(TakeRefusal::Empty));
        }
        for item in items {
            // Cannot fail: the container holds the item and the actor is a
            // creature or the player.
            let _ = self.transfer_item_by(item, actor, Some(actor));
        }
        Ok(())
    }

    /// `PutItem` (ADR-0045): one unit goes from the party's pack to the
    /// end of the container (a stack keeps the rest), and the container's `OnInvDisturbed` reads
    /// the actor as `GetLastDisturbed`. A plot item is refused: the original
    /// keeps plot items in the pack, and a container's `OnOpen` can mark the
    /// items it does not want as plot for the time it is open.
    fn command_put_item(
        &mut self,
        actor: EntityId,
        container: EntityId,
        item: ItemId,
    ) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            true,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        self.check_container(actor, container)?;
        match self.items.store.get(item) {
            None => return Err(take(TakeRefusal::NoSuchItem)),
            // The pack is the party's (ADR-0037 decision 5): any member's
            // unequipped item.
            Some(it)
                if !matches!(it.location, ItemLocation::Inventory(o)
                    if o == actor || self.is_party_creature(o)) =>
            {
                return Err(take(TakeRefusal::NotInPack));
            }
            Some(it) if it.plot => return Err(take(TakeRefusal::PlotItem)),
            Some(_) => {}
        }
        // One unit goes in: a stack leaves a copy of one unit,
        // which is what moves.
        let unit = match self.items.store.get_mut(item) {
            Some(it) if it.stack_size > 1 => {
                it.stack_size -= 1;
                let mut one = it.clone();
                one.stack_size = 1;
                one.upgrades.clear();
                self.items.stats.created += 1;
                self.items.store.insert(one)
            }
            _ => item,
        };
        self.transfer_item_by(unit, container, Some(actor))
            .map(|_| ())
            .map_err(|_| take(TakeRefusal::NoSuchItem))
    }

    /// `CloseContainer` (ADR-0045 amendment 1): the player leaves the
    /// container's screen. An open placeable container closes and its
    /// `OnClosed` runs, with the container's last disturbance for the
    /// `GetInventoryDisturb*` routines. A closed container, or a body (which
    /// has no lid), changes nothing.
    fn command_close_container(
        &mut self,
        actor: EntityId,
        container: EntityId,
    ) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            true,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        let c = self
            .entities
            .get(&container)
            .ok_or(RejectReason::UnknownTarget)?;
        match (c.kind, c.interact.as_deref()) {
            (EntityKind::Creature, _) => Ok(()),
            (EntityKind::Placeable, Some(i)) if i.has_inventory => {
                if i.open {
                    self.close_container_now(container, actor);
                }
                Ok(())
            }
            _ => Err(take(TakeRefusal::NotAContainer)),
        }
    }

    fn command_equip(
        &mut self,
        actor: EntityId,
        item: ItemId,
        slot: u8,
    ) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            false,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        self.check_equip(actor, item, slot)
            .map_err(|r| RejectReason::CannotEquip(equip_refusal(r)))?;
        if self.slot_locked(actor, slot) || self.worn_in_locked_slot(actor, item) {
            return Err(RejectReason::CannotEquip(EquipRefusal::SlotNotAllowed));
        }
        // The player cannot change body armour in combat; a script can
        // (observed).
        if slot == super::slots::BODY
            && self.in_combat(actor)
            && self.item_in_slot(actor, slot) != Some(item)
        {
            return self
                .refused("equip", ItemRefusal::InCombat)
                .map_err(|r| RejectReason::CannotEquip(equip_refusal(r)));
        }
        self.equip_item(actor, item, slot)
            .map_err(|r| RejectReason::CannotEquip(equip_refusal(r)))
    }

    fn command_unequip(&mut self, actor: EntityId, item: ItemId) -> Result<(), RejectReason> {
        self.check_actor(
            actor,
            false,
            Some(cotoroid_protocol::CommandClass::Interaction),
            true,
        )?;
        self.check_unequip(actor, item)
            .map_err(|r| RejectReason::CannotEquip(equip_refusal(r)))?;
        if self.worn_in_locked_slot(actor, item) {
            return Err(RejectReason::CannotEquip(EquipRefusal::SlotNotAllowed));
        }
        self.unequip_item(actor, item)
            .map_err(|r| RejectReason::CannotEquip(equip_refusal(r)))
    }

    /// One item as a query lists it, its text resolved through the attached
    /// talk table (ADR-0025 amendment 2). An event strips the strings first
    /// ([`cotoroid_protocol::ItemText::without_resolved`]).
    #[must_use]
    pub fn item_view(&self, id: ItemId) -> Option<ItemView> {
        let item = self.items.store.get(id)?;
        let equip_slots = self
            .items
            .stat
            .table
            .get(item.base_item)
            .map_or(0, |r| r.equipable_slots);
        Some(ItemView {
            item: id,
            base_item: item.base_item,
            stack: item.stack_size,
            tag: item.tag.clone(),
            equip_slots,
            usable: self.item_usable(id),
            text: self.item_text(id),
        })
    }

    /// `Query::Inventory`: the pack of a creature or the player, or the
    /// contents of a container, in order. Empty for an owner that holds
    /// nothing or does not exist.
    #[must_use]
    pub fn inventory_view(&self, owner: EntityId) -> Vec<ItemView> {
        self.items
            .store
            .inventory(owner)
            .iter()
            .filter_map(|id| self.item_view(*id))
            .collect()
    }

    /// `Query::Equipment`: what the owner wears or wields, by slot.
    #[must_use]
    pub fn equipment_view(&self, owner: EntityId) -> Vec<EquippedView> {
        self.items
            .store
            .equipment(owner)
            .into_iter()
            .filter_map(|(slot, id)| {
                Some(EquippedView {
                    slot,
                    item: self.item_view(id)?,
                })
            })
            .collect()
    }

    /// Pushes the `ContainerOpened` event for an open (`reopened` false) or
    /// for an `Interact` that reached an open container (`reopened`).
    pub(crate) fn push_container_opened(
        &mut self,
        container: EntityId,
        actor: EntityId,
        reopened: bool,
    ) {
        let tick = self.tick();
        // An event carries the references, never the resolved strings.
        let items = self
            .inventory_view(container)
            .into_iter()
            .map(|mut v| {
                v.text = v.text.without_resolved();
                v
            })
            .collect();
        self.out.push(CoreEvent::ContainerOpened {
            tick,
            container,
            actor,
            reopened,
            items,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_commands_are_item_commands_and_nothing_else_is() {
        let a = EntityId::new(0, 0);
        assert!(is_item_command(&CoreCommand::Unequip {
            actor: a,
            item: ItemId(1)
        }));
        assert!(!is_item_command(&CoreCommand::Wait));
    }

    #[test]
    fn places_map_one_to_one() {
        let o = EntityId::new(2, 0);
        assert_eq!(
            place_of(ItemLocation::Inventory(o)),
            ItemPlace::Inventory(o)
        );
        assert_eq!(
            place_of(ItemLocation::Equipped { owner: o, slot: 4 }),
            ItemPlace::Equipped { owner: o, slot: 4 }
        );
    }
}
