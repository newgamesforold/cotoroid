// SPDX-License-Identifier: GPL-3.0-or-later

//! The store as a frontend sees it (`Query::Store`, `Query::Credits`, the
//! `StoreOpened` event), ADR-0037 decision 6.

use cotoroid_protocol::{EntityId, ItemId, PackOffer, StockView, StoreView, TradeRefusal};

use crate::world::World;

impl World {
    /// The stock of a store with its prices, in the store's order. Entries
    /// whose item has gone are skipped.
    #[must_use]
    pub fn stock_view(&self, store: EntityId) -> Vec<StockView> {
        let Some(state) = self.commerce.stores.get(&store) else {
            return Vec::new();
        };
        state
            .stock
            .iter()
            .filter_map(|e| {
                Some(StockView {
                    item: self.item_view(e.item)?,
                    infinite: e.infinite,
                    price: self.store_charges_each(store, e.item),
                })
            })
            .collect()
    }

    /// Why the store would refuse to buy `count` units of `item` from
    /// `seller`, in check order (the checks of `Sell` after the session
    /// ones). `Ok` carries nothing: the price is
    /// [`World::store_pays_each`] times the count.
    ///
    /// # Errors
    ///
    /// The [`TradeRefusal`].
    pub(crate) fn check_sale(
        &self,
        store: EntityId,
        seller: EntityId,
        item: ItemId,
        count: u32,
    ) -> Result<(), TradeRefusal> {
        let state = self
            .commerce
            .stores
            .get(&store)
            .ok_or(TradeRefusal::WrongStore)?;
        if count == 0 {
            return Err(TradeRefusal::BadCount);
        }
        if !state.buys {
            return Err(TradeRefusal::StoreDoesNotBuy);
        }
        let it = self.items.store.get(item).ok_or(TradeRefusal::NoSuchItem)?;
        let owner = it.location.owner();
        // The pack is the party's: an item in the pack of any member is the
        // seller's to sell (ADR-0037 decision 5).
        if owner != seller && !(self.is_party_creature(seller) && self.holds_party_pack(owner)) {
            return Err(TradeRefusal::NotPossessed);
        }
        if matches!(it.location, crate::items::ItemLocation::Equipped { .. }) {
            return Err(TradeRefusal::NotInPack);
        }
        if it.plot {
            return Err(TradeRefusal::PlotItem);
        }
        if count > it.stack_size {
            return Err(TradeRefusal::NotInPack);
        }
        Ok(())
    }

    /// What `store` would pay for each item in the leader's pack.
    #[must_use]
    pub fn pack_offers(&self, store: EntityId) -> Vec<PackOffer> {
        let Some(leader) = self.control.leader() else {
            return Vec::new();
        };
        self.items
            .store
            .inventory(self.pack_holder(leader))
            .iter()
            .map(|&item| match self.check_sale(store, leader, item, 1) {
                Ok(()) => PackOffer {
                    item,
                    price: self.store_pays_each(store, item),
                    refusal: None,
                },
                Err(why) => PackOffer {
                    item,
                    price: 0,
                    refusal: Some(why),
                },
            })
            .collect()
    }

    /// `Query::Store`: the store, or `None` when the entity is not a store of
    /// this module.
    #[must_use]
    pub fn store_view(&self, store: EntityId) -> Option<StoreView> {
        let state = self.commerce.stores.get(&store)?;
        Some(StoreView {
            store,
            open: self
                .commerce
                .open
                .as_ref()
                .is_some_and(|s| s.store == store),
            buys: state.buys,
            sells: state.sells,
            credits: self.credits(),
            stock: self.stock_view(store),
            pack: self.pack_offers(store),
        })
    }
}
