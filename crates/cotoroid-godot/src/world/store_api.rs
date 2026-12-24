// SPDX-License-Identifier: GPL-3.0-or-later

//! The store panel's part of the `CotoroidWorld` node (protocol v19,
//! ADR-0037): the panel reads the store the core reports (flags, credits,
//! stock with prices, what the store pays for the leader's pack) and sends
//! `Buy`, `Sell` and `CloseStore`; the verification script schedules the same
//! three commands. Glue only: the stepper holds the logic
//! (`stepper/store.rs`) and the core validates every command and decides every
//! price. A row carries the core's item text since protocol v20 (`name`,
//! `description`, `identified`: see `inventory_api::item_dict`); the panel falls
//! back to the script tag, then the base item row, when the core has no name.

use cotoroid_core::stores::commands::trade_refusal_name;
use cotoroid_protocol::ItemId;
use godot::prelude::*;

use super::inventory_api::item_dict;
use super::{CotoroidWorld, saturating_i64};

fn command_id<E>(r: Result<cotoroid_protocol::CommandId, E>) -> i64 {
    r.map_or(-1, |id| saturating_i64(id.0))
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Counts store openings (0 before the first): a panel shows itself and
    /// rebuilds its rows when it changes.
    #[func]
    fn store_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.store_serial()))
    }

    /// Whether a store is shown (opened by a script's `OpenStore` and not
    /// closed).
    #[func]
    fn store_open(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.store_shown().is_some())
    }

    /// The entity index of the shown store (-1 when none or when it has no
    /// index).
    #[func]
    fn store_index(&self) -> i64 {
        let Some(stepper) = self.stepper.as_ref() else {
            return -1;
        };
        stepper
            .store_shown()
            .and_then(|s| stepper.index_of(s.store))
            .map_or(-1, |i| saturating_i64(i as u64))
    }

    /// The tag of the shown store entity (empty when none).
    #[func]
    fn store_tag(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        stepper
            .store_shown()
            .and_then(|s| stepper.index_of(s.store))
            .and_then(|i| stepper.entity_descriptor(i))
            .and_then(|d| d.tag.clone())
            .map_or_else(GString::new, |t| GString::from(t.as_str()))
    }

    /// The party's credits as the core reports them now.
    #[func]
    fn store_credits(&self) -> i64 {
        self.stepper.as_ref().map_or(0, |s| i64::from(s.credits()))
    }

    /// Whether the shown store buys from the player (`BuySellFlag`).
    #[func]
    fn store_buys(&self) -> bool {
        self.stepper
            .as_ref()
            .and_then(|s| s.store_shown())
            .is_some_and(|s| s.view.buys)
    }

    /// Whether the shown store sells to the player (`BuySellFlag`).
    #[func]
    fn store_sells(&self) -> bool {
        self.stepper
            .as_ref()
            .and_then(|s| s.store_shown())
            .is_some_and(|s| s.view.sells)
    }

    /// The stock of the shown store, in the store's order, one row each: the
    /// item row of the container panel (`item`, `base_item`, `stack`, `tag`,
    /// `equip_slots`, `usable`) plus `infinite` and `price` (credits for one
    /// unit). Empty without a store.
    #[func]
    fn store_stock(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref()
            && let Some(shown) = s.store_shown()
        {
            for entry in &shown.view.stock {
                let mut d = item_dict(s, &entry.item);
                d.set("infinite", entry.infinite);
                d.set("price", i64::from(entry.price));
                out.push(&d);
            }
        }
        out
    }

    /// The leader's pack with what the shown store pays, one row each: the
    /// item row plus `price` (credits for one unit, 0 when refused) and
    /// `refusal` (the core's name for why a sale would be refused, for
    /// example `plot_item`, empty when it would not). Empty without a store.
    #[func]
    fn store_pack(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let (Some(shown), Some(leader)) = (stepper.store_shown(), stepper.leader()) else {
            return out;
        };
        for item in &stepper.inventory(leader) {
            let mut d = item_dict(stepper, item);
            let offer = shown.view.pack.iter().find(|o| o.item == item.item);
            d.set("price", offer.map_or(0, |o| i64::from(o.price)));
            let refusal = offer.and_then(|o| o.refusal).map_or("", trade_refusal_name);
            d.set("refusal", &GString::from(refusal).to_variant());
            out.push(&d);
        }
        out
    }

    /// The panel's one-line message: the last trade (`bought 1 of base 0 for
    /// 4`) or the last refusal (`buy refused: cannot_trade:not_enough_credits`).
    /// Empty after an opening or a close.
    #[func]
    fn store_message(&self) -> GString {
        self.stepper
            .as_ref()
            .map_or_else(GString::new, |s| GString::from(s.store_message()))
    }

    /// Counts changes of `store_message`.
    #[func]
    fn store_message_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.store_message_serial()))
    }

    /// Queues `Buy` of `count` units of the stock item `item` from the shown
    /// store for the leader. Returns the command's id, or -1 when no store is
    /// shown. The core decides (credits, stock, flags; HUD: last result).
    #[func]
    fn buy_item(&mut self, item: i64, count: i64) -> i64 {
        let (Some(s), Ok(item), Ok(count)) = (
            self.stepper.as_mut(),
            u32::try_from(item),
            u32::try_from(count),
        ) else {
            return -1;
        };
        command_id(s.buy(ItemId(item), count))
    }

    /// Queues `Sell` of `count` units of the pack item `item` to the shown
    /// store for the leader. Returns the command's id, or -1.
    #[func]
    fn sell_item(&mut self, item: i64, count: i64) -> i64 {
        let (Some(s), Ok(item), Ok(count)) = (
            self.stepper.as_mut(),
            u32::try_from(item),
            u32::try_from(count),
        ) else {
            return -1;
        };
        command_id(s.sell(ItemId(item), count))
    }

    /// Queues `CloseStore` for the leader. Returns the command's id, or -1
    /// without a leader.
    #[func]
    fn close_store(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| command_id(s.close_store()))
    }

    /// Schedules a `Buy` of the leader from the store at entity index
    /// `store_index` at core tick `tick` (verification scripts; same meaning
    /// as `cotoroid-cli module run --buy TICK:STORE:ITEM[:COUNT]`). Ids
    /// continue in call order. Returns the command's id, or -1.
    #[func]
    fn schedule_buy(&mut self, tick: i64, store_index: i64, item: i64, count: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(store), Ok(item), Ok(count)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(store_index),
            u32::try_from(item),
            u32::try_from(count),
        ) else {
            return -1;
        };
        command_id(s.schedule_buy(tick, store, ItemId(item), count))
    }

    /// Schedules a `Sell` of the leader to the store at entity index
    /// `store_index` at core tick `tick` (same meaning as `--sell
    /// TICK:STORE:ITEM[:COUNT]`). Returns the command's id, or -1.
    #[func]
    fn schedule_sell(&mut self, tick: i64, store_index: i64, item: i64, count: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(store), Ok(item), Ok(count)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(store_index),
            u32::try_from(item),
            u32::try_from(count),
        ) else {
            return -1;
        };
        command_id(s.schedule_sell(tick, store, ItemId(item), count))
    }

    /// Schedules a `CloseStore` of the leader at core tick `tick` (same
    /// meaning as `--close-store TICK`). Returns the command's id, or -1.
    #[func]
    fn schedule_close_store(&mut self, tick: i64) -> i64 {
        let (Some(s), Ok(tick)) = (self.stepper.as_mut(), u64::try_from(tick)) else {
            return -1;
        };
        command_id(s.schedule_close_store(tick))
    }
}
