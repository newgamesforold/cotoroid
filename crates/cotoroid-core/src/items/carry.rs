// SPDX-License-Identifier: GPL-3.0-or-later

//! The player's items across a module transition (ADR-0023 decision 3,
//! ADR-0025 amendments 1 and 3).
//!
//! The player is entity 0 of every module world, but its items live in the
//! world they were taken in. Leaving a module therefore moves them: the new
//! world's player (a fresh load, or a kept module restored) holds exactly
//! what the old world's player held, pack in order, then the equipment by
//! slot. **Each item keeps its handle** (amendment 3): a handle names one
//! item for the whole run, so a protocol consumer that remembered it in the
//! module left finds the same item in the module entered. The item counters
//! continue. Nothing else changes hands: creatures and containers keep
//! their items in their module.
//!
//! No handle is ever reused within a run. The run's high-water mark is the
//! current world's counter ([`World::item_high_water`]): a module loaded for
//! the first time is numbered above it ([`World::rebase_items_above`]),
//! and a world entered takes the larger of its counter and the old world's
//! ([`World::carry_player_items`]).

use cotoroid_protocol::EntityId;

use super::{Item, ItemId, ItemLocation};
use crate::world::World;

impl World {
    /// The run's item high-water mark as this world sees it: every handle
    /// given so far in the run, in this world or any kept one, is below it.
    #[must_use]
    pub fn item_high_water(&self) -> u32 {
        self.items.store.next_id()
    }

    /// Puts a world that was just loaded (nothing has run in it) above
    /// `mark`, the run's high-water mark: its own items, and the stock lists
    /// of its stores, are numbered from `mark` up instead of from 0
    /// (amendment 3).
    pub(crate) fn rebase_items_above(&mut self, mark: u32) {
        self.items.store.shift_ids(mark);
        self.commerce.shift_item_ids(mark);
    }

    /// Adds `item` with the handle `id` it had in another world (a carried
    /// item). If this world already holds `id` the item gets a fresh handle
    /// and the collision is counted; the rule makes that impossible.
    pub(crate) fn insert_carried_item(&mut self, id: ItemId, item: Item) -> ItemId {
        let (placed, kept) = self.items.store.insert_with_id(id, item);
        if !kept {
            self.items.stats.id_collisions += 1;
        }
        placed
    }

    /// Carries the items of `old`'s player into this world's player
    /// (replacing what the player held here, which a kept module
    /// remembers from when it was left), with their handles, and the item
    /// counters and the high-water mark.
    pub(crate) fn carry_player_items(&mut self, old: &World) {
        self.items.stats = old.items.stats.clone();
        self.items.store.raise_next(old.items.store.next_id());
        let (Some(here), Some(there)) = (self.player(), old.player()) else {
            return;
        };
        // What the old player's equipment gave travels with the effects it
        // applied (`effects::carry_over` moves the player's list).
        self.items.granted.retain(|_, g| g.owner != here);
        self.items.store.drop_owner(here);
        let carried = old.player_items_with_ids(there, here);
        self.adopt_templates_of(old, carried.iter().map(|(_, i)| i));
        for (id, item) in carried {
            self.insert_carried_item(id, item);
        }
        for (id, grant) in &old.items.granted {
            if grant.owner == there {
                let mut grant = grant.clone();
                grant.owner = here;
                self.items.granted.insert(*id, grant);
            }
        }
    }

    /// What `owner` holds, pack in order then equipment by slot, with the
    /// handles, each item's location pointed at `new_owner`.
    pub(crate) fn player_items_with_ids(
        &self,
        owner: EntityId,
        new_owner: EntityId,
    ) -> Vec<(ItemId, Item)> {
        let store = &self.items.store;
        let mut out = Vec::new();
        for id in store.inventory(owner) {
            if let Some(item) = store.get(*id) {
                let mut item = item.clone();
                item.location = ItemLocation::Inventory(new_owner);
                out.push((*id, item));
            }
        }
        for (slot, id) in store.equipment(owner) {
            if let Some(item) = store.get(id) {
                let mut item = item.clone();
                item.location = ItemLocation::Equipped {
                    owner: new_owner,
                    slot,
                };
                out.push((id, item));
            }
        }
        out
    }
}

impl World {
    /// Copies the templates `names` from `from` into this world's static
    /// data, those it does not hold yet (a creature of an encounter's own
    /// catalog, ADR-0053).
    pub(crate) fn adopt_item_templates(&mut self, from: &super::ItemStatic, names: Vec<String>) {
        let missing: Vec<(String, _)> = names
            .into_iter()
            .filter(|n| !self.items.stat.templates.contains_key(n))
            .filter_map(|n| from.templates.get(&n).cloned().map(|u| (n, u)))
            .collect();
        if missing.is_empty() {
            return;
        }
        let mut templates = self.items.stat.templates.clone();
        templates.extend(missing);
        self.items.stat = std::sync::Arc::new(super::ItemStatic {
            table: self.items.stat.table.clone(),
            table_digest: self.items.stat.table_digest.clone(),
            templates,
        });
    }

    /// The templates the party's items and their fitted upgrades name that
    /// this world does not hold, the companions waiting on the bench
    /// included: such an item has no name or description of its own.
    #[must_use]
    pub fn carried_without_template(&self) -> std::collections::BTreeSet<String> {
        let player = self.player();
        let ours = |o: EntityId| Some(o) == player || self.control.in_party(o);
        let held = self.items.store.iter().map(|(_, item)| item).filter(|i| {
            ours(match i.location {
                ItemLocation::Inventory(owner) | ItemLocation::Equipped { owner, .. } => owner,
            })
        });
        let benched = self
            .party
            .benched
            .values()
            .flat_map(|c| c.items.iter().map(|(_, i)| i));
        held.chain(benched)
            .flat_map(|item| {
                item.template.iter().chain(
                    item.upgrades
                        .iter()
                        .filter_map(|u| u.item.template.as_ref()),
                )
            })
            .filter(|name| !self.items.stat.templates.contains_key(*name))
            .cloned()
            .collect()
    }

    /// Copies into this world's static data the templates of `items` that
    /// only `old` holds. An item made from a template keeps no text of its
    /// own (`text.rs`), so an item carried out of the module whose load read
    /// its template would otherwise lose its name and description here (without
    /// this, inventory rows showed the tag). The templates stay
    /// content: a save lists them by name and a restore reads them again.
    pub(crate) fn adopt_templates_of<'a>(
        &mut self,
        old: &World,
        items: impl Iterator<Item = &'a Item>,
    ) {
        let mut missing = std::collections::BTreeMap::new();
        // An upgrade fitted into an item travels inside it and is named by
        // its own template too (a fitted upgrade was shown
        // under its base item's name after a module change).
        let names = items.flat_map(|item| {
            item.template.iter().chain(
                item.upgrades
                    .iter()
                    .filter_map(|u| u.item.template.as_ref()),
            )
        });
        for name in names {
            if self.items.stat.templates.contains_key(name) {
                continue;
            }
            if let Some(uti) = old.items.stat.templates.get(name) {
                missing.insert(name.clone(), uti.clone());
            }
        }
        if missing.is_empty() {
            return;
        }
        let mut templates = self.items.stat.templates.clone();
        templates.extend(missing);
        self.items.stat = std::sync::Arc::new(super::ItemStatic {
            table: self.items.stat.table.clone(),
            table_digest: self.items.stat.table_digest.clone(),
            templates,
        });
    }
}
