// SPDX-License-Identifier: GPL-3.0-or-later

//! Stores and the party's credits (ADR-0037, `specs/stores.md`).
//!
//! # The model in one place
//!
//! * A **store is an entity** of kind `Store` (the GIT `StoreList`), as it
//!   has been since module loading was built. What it sells is **stock**: items
//!   in the item store whose place is the store's inventory, listed in order
//!   by a [`StockEntry`] that also says whether the entry is *infinite* (the
//!   store never runs out). The store's rates and trade flags come from the
//!   UTM ([`cotoroid_formats::utm::Utm`]) and are plain integers here.
//! * **Credits are the party's**: one number in [`Commerce::credits`]. A world
//!   started from an original save takes them from `PT_GOLD`
//!   ([`crate::saveload::PartyRecord`]) until the first change.
//! * A script's `OpenStore` **opens** one store ([`OpenStoreSession`]); the
//!   leader trades with `Buy`, `Sell` and `CloseStore` ([`commands`]).
//! * **Prices** are integer arithmetic on the item's stored value
//!   (`Cost + AddCost` of the UTI), a percentage rate and, for `ChangeItemCost`,
//!   a per-mille factor per template ([`pricing`]).
//!
//! Nothing here names a module, tag or resref of the game, draws a random
//! number, reads a clock or iterates a hash container.

pub mod commands;
pub mod pricing;
pub mod view;

use std::collections::BTreeMap;

use cotoroid_protocol::{CoreEvent, EntityId, EntityKind, ItemId};
use serde::{Deserialize, Serialize};

use crate::world::World;

/// One entry of a store's stock: an item held by the store, and whether the
/// store never runs out of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockEntry {
    /// The item (its place is `Inventory(store)`).
    pub item: ItemId,
    /// `Infinite` of the UTM entry: a purchase takes a copy.
    pub infinite: bool,
}

/// What a store is: its rates, what it trades, and its stock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreState {
    /// The UTM the store was made from (lowercase), when it had one.
    pub template: Option<String>,
    /// `MarkUp`: the percentage of an item's value the player pays.
    pub mark_up: i32,
    /// `MarkDown`: the percentage of an item's value the store pays.
    pub mark_down: i32,
    /// `BuySellFlag` bit 0: the store sells to the player. Saved under the
    /// bit's earlier reading, `buys`, so a save written before ADR-0037
    /// amendment 1 keeps its bytes and now means the right thing.
    #[serde(rename = "buys")]
    pub sells: bool,
    /// `BuySellFlag` bit 1: the store buys from the player. Saved as `sells`
    /// for the same reason.
    #[serde(rename = "sells")]
    pub buys: bool,
    /// The stock, in order.
    pub stock: Vec<StockEntry>,
}

/// The store that is open (a script's `OpenStore`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenStoreSession {
    /// The store entity.
    pub store: EntityId,
    /// Who it opened for.
    pub customer: EntityId,
    /// `nBonusMarkUp` of the call, added to the store's `MarkUp`.
    pub bonus_mark_up: i32,
    /// `nBonusMarkDown` of the call, added to the store's `MarkDown`.
    pub bonus_mark_down: i32,
}

/// Store and credit counters (tooling; saved so a resumed run's report
/// continues, not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreStats {
    /// Stores opened.
    pub opened: u64,
    /// Stores closed (by command, by another open, or by a module change).
    pub closed: u64,
    /// `OpenStore` calls refused, by reason.
    pub open_refused: BTreeMap<String, u64>,
    /// `OpenStore` calls whose customer was not a party member (the leader
    /// was used).
    pub customer_defaulted: u64,
    /// `OpenStore` calls with a non-zero bonus.
    pub bonus_calls: u64,
    /// Units bought.
    pub units_bought: u64,
    /// Units sold.
    pub units_sold: u64,
    /// Credits paid to stores.
    pub credits_spent: u64,
    /// Credits received from stores.
    pub credits_earned: u64,
    /// Trade commands by `command:accepted` or `command:rejected:reason`.
    pub commands: BTreeMap<String, u64>,
    /// Credits given by `GiveGoldToCreature`.
    pub gold_given: u64,
    /// Credits taken by `TakeGoldFromCreature`.
    pub gold_taken: u64,
    /// `TakeGoldFromCreature` calls whose gold returns to a party caller
    /// (`bDestroy` false): no change.
    pub gold_returned: u64,
    /// Gold routine calls on something that is not a party member, by
    /// routine.
    pub gold_not_party: BTreeMap<String, u64>,
    /// `TakeGoldFromCreature` asked for more than the party had.
    pub gold_take_clamped: u64,
    /// `ChangeItemCost` calls.
    pub cost_changes: u64,
    /// `ChangeItemCost` calls with a value that could not be used.
    pub cost_changes_refused: u64,
    /// Items of the credits base item that became credits on reaching the
    /// party (ADR-0037 decision 7), and the units they stood for.
    pub credit_items_absorbed: u64,
    pub credit_units_absorbed: u64,
    /// Items priced at 0 because no value is known for them.
    pub unpriced_items: u64,
    /// Stores the module load made.
    pub stores_loaded: u64,
    /// Stock entries the module load made.
    pub stock_entries_loaded: u64,
}

fn is_zero_credits(v: &Option<u32>) -> bool {
    v.is_none()
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_pool(v: &u32) -> bool {
    *v == 0
}

/// The commerce part of a world: credits, stores, the open store.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commerce {
    /// The party's credits; `None` until something sets them (then the
    /// credits of the original save's party record, else 0).
    #[serde(default, skip_serializing_if = "is_zero_credits")]
    pub credits: Option<u32>,
    /// The stores of the module, by entity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stores: BTreeMap<EntityId, StoreState>,
    /// The open store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenStoreSession>,
    /// The party's components. Left out at 0.
    #[serde(default, skip_serializing_if = "is_zero_pool")]
    pub components: u32,
    /// The party's chemicals. Left out at 0.
    #[serde(default, skip_serializing_if = "is_zero_pool")]
    pub chemicals: u32,
    /// `ChangeItemCost`: per-mille factor by template (lowercase).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cost_per_mille: BTreeMap<String, i32>,
    /// Counters.
    #[serde(skip)] // ADR-0059: in the debug section
    pub stats: StoreStats,
}

impl Commerce {
    /// Whether nothing was ever stored here: a world that never met a store
    /// or a credit change saves no commerce state at all (ADR-0031
    /// amendment 4), so its checkpoint bytes are those of the schema before
    /// stores.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Moves the item handles of every store's stock up by `offset` (a world
    /// just loaded, ADR-0025 amendment 3).
    pub(crate) fn shift_item_ids(&mut self, offset: u32) {
        if offset == 0 {
            return;
        }
        for store in self.stores.values_mut() {
            for entry in &mut store.stock {
                entry.item = ItemId(entry.item.0.saturating_add(offset));
            }
        }
    }

    /// Carries the part of the commerce state that is not a module's own
    /// from the world being left (`old`): the credits, the item cost
    /// factors and the counters. The stores and the open store stay with
    /// their module.
    pub(crate) fn carry_from(&mut self, old: &Self) {
        self.credits = old.credits;
        self.components = old.components;
        self.chemicals = old.chemicals;
        self.cost_per_mille = old.cost_per_mille.clone();
        let mut stats = old.stats.clone();
        // The module load of this world made its own stores.
        // A world kept from an earlier visit brings the totals it carried
        // then, so back and forth between two modules the sum grows like a
        // Fibonacci sequence and passes u64 after about ninety changes: the
        // counters saturate (they are diagnostics, not game state).
        stats.stores_loaded = stats.stores_loaded.saturating_add(self.stats.stores_loaded);
        stats.stock_entries_loaded = stats
            .stock_entries_loaded
            .saturating_add(self.stats.stock_entries_loaded);
        self.stats = stats;
    }
}

impl World {
    /// The party's credits.
    #[must_use]
    pub fn credits(&self) -> u32 {
        self.commerce
            .credits
            .unwrap_or_else(|| self.party_record.as_ref().map_or(0, |r| r.gold))
    }

    pub(crate) fn set_credits(&mut self, credits: u32) {
        self.commerce.credits = Some(credits);
    }

    /// The commerce state (credits, stores, counters).
    #[must_use]
    pub fn commerce(&self) -> &Commerce {
        &self.commerce
    }

    /// Store and credit counters (not hashed).
    #[must_use]
    pub fn store_stats(&self) -> &StoreStats {
        &self.commerce.stats
    }

    /// The state of a store entity.
    #[must_use]
    pub fn store_state(&self, store: EntityId) -> Option<&StoreState> {
        self.commerce.stores.get(&store)
    }

    /// The open store.
    #[must_use]
    pub fn open_store_session(&self) -> Option<&OpenStoreSession> {
        self.commerce.open.as_ref()
    }

    /// The store entities of the module, in handle order.
    #[must_use]
    pub fn store_entities(&self) -> Vec<EntityId> {
        self.commerce.stores.keys().copied().collect()
    }

    /// Opens `store` for `customer` (`OpenStore`). Another open store is
    /// closed first. A customer that is not a party member is replaced by the
    /// leader (counted). Reports [`CoreEvent::StoreClosed`] for the store it
    /// replaced and [`CoreEvent::StoreOpened`].
    ///
    /// Returns `false` (counted, nothing changes) when `store` is not a store
    /// of this module or the party has no leader.
    pub fn open_store(
        &mut self,
        store: EntityId,
        customer: Option<EntityId>,
        bonus_mark_up: i32,
        bonus_mark_down: i32,
    ) -> bool {
        let is_store = self
            .entities
            .get(&store)
            .is_some_and(|e| e.kind == EntityKind::Store)
            && self.commerce.stores.contains_key(&store);
        if !is_store {
            *self
                .commerce
                .stats
                .open_refused
                .entry("not_a_store".to_owned())
                .or_insert(0) += 1;
            return false;
        }
        let Some(leader) = self.control.leader() else {
            *self
                .commerce
                .stats
                .open_refused
                .entry("no_leader".to_owned())
                .or_insert(0) += 1;
            return false;
        };
        let customer = match customer {
            Some(c) if self.control.in_party(c) && self.entities.contains_key(&c) => c,
            _ => {
                self.commerce.stats.customer_defaulted += 1;
                leader
            }
        };
        if self.commerce.open.is_some() {
            self.close_store();
        }
        if bonus_mark_up != 0 || bonus_mark_down != 0 {
            self.commerce.stats.bonus_calls += 1;
        }
        self.commerce.open = Some(OpenStoreSession {
            store,
            customer,
            bonus_mark_up,
            bonus_mark_down,
        });
        self.commerce.stats.opened += 1;
        let tick = self.tick();
        if let Some(view) = self.store_view(store) {
            // The event carries the references, never the resolved strings.
            let mut stock = view.stock;
            for entry in &mut stock {
                entry.item.text = entry.item.text.without_resolved();
            }
            self.out.push(CoreEvent::StoreOpened {
                tick,
                store,
                customer,
                credits: view.credits,
                buys: view.buys,
                sells: view.sells,
                stock,
            });
        }
        true
    }

    /// Closes the open store, if any. Reports [`CoreEvent::StoreClosed`].
    /// Returns whether a store was open.
    pub fn close_store(&mut self) -> bool {
        let Some(session) = self.commerce.open.take() else {
            return false;
        };
        self.commerce.stats.closed += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::StoreClosed {
            tick,
            store: session.store,
        });
        true
    }

    /// Whether `entity` is a creature of the party (the player, a member):
    /// the gold routines see the party's credits through it.
    pub(crate) fn is_party_creature(&self, entity: EntityId) -> bool {
        self.entities.contains_key(&entity) && self.control.in_party(entity)
    }

    /// Called when a module is left: a store that was open is closed (its
    /// event comes with the events the old world carries into the new one).
    pub(crate) fn close_store_for_transition(&mut self) {
        let _ = self.close_store();
    }
}

impl World {
    /// The row of `baseitems.2da` the registry names `BASE_ITEM_CREDITS`
    /// (57 in K1 when the registry lacks the constant). An item of this base
    /// item that reaches a party member's pack is not an item: it becomes the
    /// party's credits (KotOR.js `InventoryManager.addItem`; ADR-0037
    /// decision 7).
    #[must_use]
    pub(crate) fn credits_base_item(&self) -> i32 {
        use cotoroid_ncs::nss::ConstValue;
        self.script
            .as_ref()
            .and_then(
                |s| match s.engine.registry().resolve_const("BASE_ITEM_CREDITS") {
                    Some(ConstValue::Int(v)) => Some(*v),
                    _ => None,
                },
            )
            .unwrap_or(57)
    }

    /// Adds the units of a credits item to the party's credits and reports
    /// [`CoreEvent::CreditsChanged`].
    pub(crate) fn absorb_credit_units(&mut self, units: u32) {
        let before = self.credits();
        let after = before.saturating_add(units);
        self.set_credits(after);
        let stats = &mut self.commerce.stats;
        stats.credit_items_absorbed += 1;
        stats.credit_units_absorbed += u64::from(after - before);
        let tick = self.tick();
        self.out.push(CoreEvent::CreditsChanged {
            tick,
            credits: after,
            delta: i64::from(after - before),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store saved when bit 0 was read as "buys" (ADR-0037 amendment 1):
    /// flag 1 comes back as a store that sells, and saves the same bytes.
    #[test]
    fn a_store_saved_under_the_old_flag_reading_restores_as_selling() {
        let saved = r#"{"template":null,"mark_up":100,"mark_down":65,"buys":true,"sells":false,"stock":[]}"#;
        let state: StoreState = serde_json::from_str(saved).unwrap();
        assert!(state.sells && !state.buys);
        assert_eq!(serde_json::to_string(&state).unwrap(), saved);
    }

    /// Two modules entered in turn, each kept and brought back with the
    /// totals it carried (what `swap_in` does with a kept world): the counters
    /// grow like a Fibonacci sequence, and must not panic where they pass u64.
    #[test]
    fn counters_carried_back_and_forth_saturate_instead_of_overflowing() {
        let mut a = Commerce::default();
        a.stats.stores_loaded = 1;
        a.stats.stock_entries_loaded = 30;
        let mut b = Commerce::default();
        b.stats.stores_loaded = 1;
        b.stats.stock_entries_loaded = 12;
        for _ in 0..200 {
            // Enter b from a: b is the kept world, a the old one.
            b.carry_from(&a);
            // And back: a is the kept world.
            a.carry_from(&b);
        }
        assert_eq!(a.stats.stock_entries_loaded, u64::MAX);
        assert_eq!(b.stats.stores_loaded, u64::MAX);
    }
}
