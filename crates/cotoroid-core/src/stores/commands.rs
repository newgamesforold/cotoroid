// SPDX-License-Identifier: GPL-3.0-or-later

//! The store commands of protocol v19 (ADR-0037 decisions 3 and 5).
//!
//! `Buy`, `Sell` and `CloseStore` act **at once** in phase 1, in submission
//! order with the item commands, queue no action (`Accepted { action: None }`)
//! and are admissible while paused. A refused command changes nothing.
//!
//! The check order is the actor's (ADR-0014 decision 3: in the party, the
//! leader, alive, commandable, no `Interaction` lock), then the session (a
//! store is open, it is the one named), then the count, then the store's
//! flag, then the item, then the money.

use cotoroid_protocol::{
    CommandClass, CoreCommand, CoreEvent, EntityId, ItemId, RejectReason, TradeRefusal,
};

use crate::items::{Item, ItemLocation};
use crate::stores::StockEntry;
use crate::world::World;

/// Whether `body` is one of the three store commands.
#[must_use]
pub(crate) fn is_store_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::Buy { .. } | CoreCommand::Sell { .. } | CoreCommand::CloseStore { .. }
    )
}

fn trade(r: TradeRefusal) -> RejectReason {
    RejectReason::CannotTrade(r)
}

/// A stable name of a trade refusal (counters, the CLI).
#[must_use]
pub const fn trade_refusal_name(r: TradeRefusal) -> &'static str {
    match r {
        TradeRefusal::NoStoreOpen => "no_store_open",
        TradeRefusal::WrongStore => "wrong_store",
        TradeRefusal::BadCount => "bad_count",
        TradeRefusal::NoSuchItem => "no_such_item",
        TradeRefusal::StoreDoesNotSell => "store_does_not_sell",
        TradeRefusal::StoreDoesNotBuy => "store_does_not_buy",
        TradeRefusal::NotEnoughStock => "not_enough_stock",
        TradeRefusal::NotEnoughCredits => "not_enough_credits",
        TradeRefusal::PlotItem => "plot_item",
        TradeRefusal::NotPossessed => "not_possessed",
        TradeRefusal::NotInPack => "not_in_pack",
        _ => "other",
    }
}

/// Where units arriving in a store's stock go ([`World::stock_place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StockPlace {
    /// An infinite entry of the same item holds them already: they vanish.
    Vanish,
    /// They join this finite stack, which keeps its place.
    Grow(ItemId),
    /// They start a new finite entry.
    NewEntry,
}

impl World {
    /// Validates and applies one store command (see the module docs).
    ///
    /// # Errors
    ///
    /// The command's reject reason; nothing changed.
    pub(crate) fn run_store_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let (name, result) = match *body {
            CoreCommand::Buy {
                actor,
                store,
                item,
                count,
            } => ("buy", self.command_buy(actor, store, item, count)),
            CoreCommand::Sell {
                actor,
                store,
                item,
                count,
            } => ("sell", self.command_sell(actor, store, item, count)),
            CoreCommand::CloseStore { actor } => ("close_store", self.command_close_store(actor)),
            _ => ("other", Err(RejectReason::UnsupportedCommand)),
        };
        let key = match &result {
            Ok(()) => format!("{name}:accepted"),
            Err(RejectReason::CannotTrade(why)) => {
                format!("{name}:rejected:{}", trade_refusal_name(*why))
            }
            Err(_) => format!("{name}:rejected:actor"),
        };
        *self.commerce.stats.commands.entry(key).or_insert(0) += 1;
        result
    }

    fn check_trader(&self, actor: EntityId) -> Result<(), RejectReason> {
        self.check_actor(actor, true, Some(CommandClass::Interaction), true)
    }

    /// The session checks of `Buy` and `Sell`: a store is open and it is
    /// `store`.
    fn check_session(&self, store: EntityId) -> Result<(), RejectReason> {
        match &self.commerce.open {
            None => Err(trade(TradeRefusal::NoStoreOpen)),
            Some(s) if s.store != store => Err(trade(TradeRefusal::WrongStore)),
            Some(_) => Ok(()),
        }
    }

    fn command_close_store(&mut self, actor: EntityId) -> Result<(), RejectReason> {
        self.check_trader(actor)?;
        let _ = self.close_store();
        Ok(())
    }

    fn command_buy(
        &mut self,
        actor: EntityId,
        store: EntityId,
        item: ItemId,
        count: u32,
    ) -> Result<(), RejectReason> {
        self.check_trader(actor)?;
        self.check_session(store)?;
        if count == 0 {
            return Err(trade(TradeRefusal::BadCount));
        }
        let state = self
            .commerce
            .stores
            .get(&store)
            .ok_or(trade(TradeRefusal::WrongStore))?;
        if !state.sells {
            return Err(trade(TradeRefusal::StoreDoesNotSell));
        }
        let infinite = state
            .stock
            .iter()
            .find(|e| e.item == item)
            .map(|e| e.infinite)
            .ok_or(trade(TradeRefusal::NoSuchItem))?;
        let stock_item = self
            .items
            .store
            .get(item)
            .ok_or(trade(TradeRefusal::NoSuchItem))?
            .clone();
        let available = if infinite {
            self.max_stack_for(stock_item.base_item)
        } else {
            stock_item.stack_size
        };
        if count > available {
            return Err(trade(TradeRefusal::NotEnoughStock));
        }
        let unit = self.store_charges_each(store, item);
        let total = u64::from(unit) * u64::from(count);
        let credits = self.credits();
        if total > u64::from(credits) {
            return Err(trade(TradeRefusal::NotEnoughCredits));
        }
        if unit == 0 {
            self.commerce.stats.unpriced_items += 1;
        }
        // Validated: apply.
        let total = u32::try_from(total).unwrap_or(u32::MAX);
        self.set_credits(credits - total);
        let held = if infinite || count < stock_item.stack_size {
            // A copy of `count` units; the stock keeps the rest (or all).
            if !infinite && let Some(it) = self.items.store.get_mut(item) {
                it.stack_size -= count;
            }
            let mut unit_item: Item = stock_item;
            unit_item.stack_size = count;
            unit_item.location = ItemLocation::Inventory(actor);
            let id = self.items.store.insert(unit_item);
            self.items.stats.created += 1;
            self.add_to_inventory(id, actor)
        } else {
            // The whole entry goes to the buyer.
            if let Some(state) = self.commerce.stores.get_mut(&store) {
                state.stock.retain(|e| e.item != item);
            }
            self.add_to_inventory(item, actor)
        };
        let base_item = self.items.store.get(held).map_or(0, |i| i.base_item);
        self.item_holder_changed(held, Some(store), actor, Some(actor));
        let stats = &mut self.commerce.stats;
        stats.units_bought += u64::from(count);
        stats.credits_spent += u64::from(total);
        let tick = self.tick();
        let credits = self.credits();
        self.out.push(CoreEvent::ItemBought {
            tick,
            store,
            buyer: actor,
            item: held,
            base_item,
            units: count,
            price: total,
            credits,
        });
        Ok(())
    }

    fn command_sell(
        &mut self,
        actor: EntityId,
        store: EntityId,
        item: ItemId,
        count: u32,
    ) -> Result<(), RejectReason> {
        self.check_trader(actor)?;
        self.check_session(store)?;
        self.check_sale(store, actor, item, count).map_err(trade)?;
        let sold = self
            .items
            .store
            .get(item)
            .ok_or(trade(TradeRefusal::NoSuchItem))?
            .clone();
        let unit = self.store_pays_each(store, item);
        if unit == 0 {
            self.commerce.stats.unpriced_items += 1;
        }
        let total = u32::try_from(u64::from(unit) * u64::from(count)).unwrap_or(u32::MAX);
        // Validated: apply.
        let credits = self.credits().saturating_add(total);
        self.set_credits(credits);
        let from_owner = sold.location.owner();
        let whole = count == sold.stack_size;
        let held = self.stock_sold_units(store, item, &sold, count, whole);
        if let Some(held) = held {
            self.item_holder_changed(held, Some(from_owner), store, Some(actor));
        }
        let stats = &mut self.commerce.stats;
        stats.units_sold += u64::from(count);
        stats.credits_earned += u64::from(total);
        let tick = self.tick();
        self.out.push(CoreEvent::ItemSold {
            tick,
            store,
            seller: actor,
            item,
            base_item: sold.base_item,
            units: count,
            price: total,
            credits,
        });
        Ok(())
    }

    /// Where `count` units of `unit` go in a store's stock: nowhere when an
    /// infinite entry of the same template holds them already, onto a finite
    /// stack of it that has room (it grows in place), else a new entry. A
    /// partly used item is not the same, and an upgraded one joins no stack
    /// and is joined by none (ADR-0030 amendment 33).
    pub(crate) fn stock_place(&self, store: EntityId, unit: &Item, count: u32) -> StockPlace {
        let same = |w: &World, e: &StockEntry| {
            unit.template.is_some()
                && w.items.store.get(e.item).is_some_and(|x| {
                    x.template == unit.template
                        && x.base_item == unit.base_item
                        && crate::use_actions::stacks_with(
                            (x.charges, &x.props),
                            (unit.charges, &unit.props),
                            w.now(),
                        )
                })
        };
        let Some(state) = self.commerce.stores.get(&store) else {
            return StockPlace::NewEntry;
        };
        if state.stock.iter().any(|e| e.infinite && same(self, e)) {
            return StockPlace::Vanish;
        }
        let max = self.max_stack_for(unit.base_item);
        state
            .stock
            .iter()
            .find(|e| {
                !e.infinite
                    && max > 1
                    && unit.upgrades.is_empty()
                    && same(self, e)
                    && self
                        .items
                        .store
                        .get(e.item)
                        .is_some_and(|x| x.upgrades.is_empty() && x.stack_size + count <= max)
            })
            .map_or(StockPlace::NewEntry, |e| StockPlace::Grow(e.item))
    }

    /// Takes `count` units of the sold item `item` out of the pack and into
    /// the store: they vanish when the store has an infinite entry of the
    /// same template, join a finite stack of it that has room, or start a
    /// new finite entry. A partly used item is not the same. Returns the item that holds the units in the store
    /// (`None` when they vanished).
    fn stock_sold_units(
        &mut self,
        store: EntityId,
        item: ItemId,
        sold: &Item,
        count: u32,
        whole: bool,
    ) -> Option<ItemId> {
        let place = self.stock_place(store, sold, count);
        let host = match place {
            StockPlace::Grow(h) => Some(h),
            _ => None,
        };
        let infinite_match = place == StockPlace::Vanish;
        // The units leave the pack: the whole item or a part of its stack.
        let leave_whole = |w: &mut World| {
            if whole {
                w.destroy_item(item);
            } else if let Some(it) = w.items.store.get_mut(item) {
                it.stack_size -= count;
            }
        };
        if infinite_match {
            leave_whole(self);
            return None;
        }
        if let Some(host) = host {
            if let Some(h) = self.items.store.get_mut(host) {
                h.stack_size += count;
            }
            leave_whole(self);
            return Some(host);
        }
        // A new finite entry: the item itself when the whole stack goes,
        // else a copy of the units sold.
        let held = if whole {
            self.items.store.move_to_inventory(item, store);
            item
        } else {
            if let Some(it) = self.items.store.get_mut(item) {
                it.stack_size -= count;
            }
            let mut unit_item = sold.clone();
            unit_item.stack_size = count;
            unit_item.location = ItemLocation::Inventory(store);
            self.items.stats.created += 1;
            self.items.store.insert(unit_item)
        };
        if let Some(state) = self.commerce.stores.get_mut(&store) {
            state.stock.push(StockEntry {
                item: held,
                infinite: false,
            });
        }
        Some(held)
    }
}
