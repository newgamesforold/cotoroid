// SPDX-License-Identifier: GPL-3.0-or-later

//! Items as world objects (ADR-0025 decisions 1 and 2): [`ItemId`], [`Item`]
//! and the [`ItemStore`] that owns every item, its place in an inventory or
//! an equipment slot, and the order of each inventory.
//!
//! The store is **saved state** and a serde type. Its invariants (every item
//! has exactly one place; a slot holds at most one item; an inventory lists
//! each of its items once, in the order a script walks them) are kept by the move
//! methods; reading it back from serde rebuilds the indexes from the items'
//! own locations, so a stale list in a file cannot break them.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_formats::uti::Uti;
use cotoroid_protocol::EntityId;
use serde::{Deserialize, Serialize};

// The handle of an item (never reused within a world) is the protocol's
// [`ItemId`] since protocol v9, so a frontend can name an item.
pub use cotoroid_protocol::ItemId;

/// Where an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemLocation {
    /// In the inventory of a creature, the player or a container.
    Inventory(EntityId),
    /// In an equipment slot of a creature or the player.
    Equipped {
        /// The creature wearing or wielding it.
        owner: EntityId,
        /// The `INVENTORY_SLOT_*` number ([`super::slots`]).
        slot: u8,
    },
}

impl ItemLocation {
    /// The creature or container that holds the item.
    #[must_use]
    pub fn owner(self) -> EntityId {
        match self {
            Self::Inventory(o) | Self::Equipped { owner: o, .. } => o,
        }
    }
}

const fn default_model_variation() -> u8 {
    1
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

/// One item (ADR-0025 decision 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// The template the item was made from (lowercase); `None` for an item
    /// read from a save, which carries its fields instead.
    pub template: Option<String>,
    /// The script tag, as stored.
    pub tag: String,
    /// The row of `baseitems.2da`.
    pub base_item: i32,
    /// How many the item stands for (at least 1).
    pub stack_size: u32,
    /// Charges left.
    pub charges: i32,
    /// The plot flag.
    pub plot: bool,
    /// The identified flag.
    pub identified: bool,
    /// The stolen flag.
    pub stolen: bool,
    /// Whether the item may be dropped (`Dropable` of the list entry that
    /// placed it; true for an item made any other way).
    pub droppable: bool,
    /// `SetItemNonEquippable`.
    pub non_equippable: bool,
    /// The number of item properties (counted, not modelled).
    pub properties: u32,
    /// (ADR-0030) The decoded properties (only the activation property is
    /// acted on; the rest stay inert).
    #[serde(default)]
    pub props: Vec<crate::use_actions::ItemProp>,
    /// (ADR-0010, ADR-0022) The item's model variation number.
    #[serde(default = "default_model_variation")]
    pub model_variation: u8,
    /// The texture variation of a body item (`TextureVar`): the
    /// two-digit number appended to the appearance row's body texture. 0 when
    /// the template names none (the rule then uses 1). Left out of a
    /// checkpoint when 0 (ADR-0031 amendment 10).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub texture_variation: u8,
    /// (ADR-0037) The value of one unit in credits (`Cost + AddCost`) for an
    /// item that carries its own fields (a saved item, which has no template
    /// to look the value up in); 0 for an item made from a template, whose
    /// value is read from the template. Left out of a checkpoint when 0.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub value: u32,
    /// (ADR-0025 amendment 2) The name and descriptions of an item that carries
    /// its own fields (a saved item, which has no template to read them from);
    /// `None` for an item made from a template, whose text is the template's,
    /// and for an item with no text. Left out of a checkpoint when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Box<super::text::ItemTexts>>,
    /// The upgrades installed in the item, by ascending slot type (ADR-0030
    /// amendment 5). Left out of a checkpoint while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upgrades: Vec<super::upgrades::InstalledUpgrade>,
    /// (ADR-0025 amendment 26) When the item reached the party's pack, counted
    /// up from 1: the pack is not in the order things arrived, and the screen's
    /// "recent" sort is. 0 for an item that was there before this was kept or
    /// is not in that pack. Left out of a checkpoint when 0.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub arrived: u32,
    /// Where the item is.
    pub location: ItemLocation,
}

impl Item {
    /// An item with the fields of a template, at `location`.
    #[must_use]
    pub fn from_uti(uti: &Uti, location: ItemLocation) -> Self {
        let model_variation = uti.model_variation.filter(|v| *v > 0).unwrap_or(1);
        Self {
            template: uti.resref.clone(),
            tag: uti.tag.clone().unwrap_or_default(),
            base_item: uti.base_item,
            stack_size: uti.stack_size.unwrap_or(1).max(1),
            charges: uti.charges.unwrap_or(0),
            plot: uti.plot.unwrap_or(false),
            identified: uti.identified.unwrap_or(false),
            stolen: uti.stolen.unwrap_or(false),
            droppable: true,
            non_equippable: false,
            properties: u32::try_from(uti.property_count).unwrap_or(u32::MAX),
            props: crate::use_actions::decode_properties(&uti.fields),
            model_variation,
            texture_variation: uti.texture_variation.unwrap_or(0),
            value: if uti.resref.is_none() {
                uti.cost
                    .unwrap_or(0)
                    .saturating_add(uti.add_cost.unwrap_or(0))
            } else {
                0
            },
            text: if uti.resref.is_none() {
                super::text::ItemTexts::from_uti(uti).map(Box::new)
            } else {
                None
            },
            upgrades: super::upgrades::installed_in_save(&uti.fields, location),
            arrived: 0,
            location,
        }
    }
}

/// Every item of a world and where each one is.
#[derive(Debug, Clone, Default)]
pub struct ItemStore {
    next: u32,
    items: BTreeMap<ItemId, Item>,
    inventories: BTreeMap<EntityId, Vec<ItemId>>,
    equipped: BTreeMap<(EntityId, u8), ItemId>,
    cursors: BTreeMap<EntityId, usize>,
    /// The holders whose items changed since the last
    /// [`ItemStore::take_changed`] (ADR-0025 amendment 17): an item placed,
    /// moved, removed or edited through [`ItemStore::get_mut`]. Not state:
    /// not saved and not compared.
    changed: BTreeSet<EntityId>,
}

impl PartialEq for ItemStore {
    fn eq(&self, other: &Self) -> bool {
        self.next == other.next
            && self.items == other.items
            && self.inventories == other.inventories
            && self.equipped == other.equipped
            && self.cursors == other.cursors
    }
}

impl Eq for ItemStore {}

/// The serde shape of an [`ItemStore`]: lists, because a struct cannot be a
/// JSON object key (ADR-0019 decision 7).
#[derive(Serialize, Deserialize)]
struct StoreRepr {
    next: u32,
    items: Vec<(ItemId, Item)>,
    inventories: Vec<(EntityId, Vec<ItemId>)>,
    cursors: Vec<(EntityId, usize)>,
}

impl From<ItemStore> for StoreRepr {
    fn from(s: ItemStore) -> Self {
        Self {
            next: s.next,
            items: s.items.into_iter().collect(),
            inventories: s.inventories.into_iter().collect(),
            cursors: s.cursors.into_iter().collect(),
        }
    }
}

impl From<StoreRepr> for ItemStore {
    fn from(r: StoreRepr) -> Self {
        let mut store = Self {
            next: r.next,
            items: r.items.into_iter().collect(),
            ..Self::default()
        };
        // A handle is never reused: the counter is above every item.
        let floor = store
            .items
            .keys()
            .next_back()
            .map_or(0, |id| id.0.saturating_add(1));
        store.next = store.next.max(floor);
        // The saved order first, for the items that are still where the list
        // says; then any inventory item the lists missed, by handle.
        let mut listed: BTreeMap<EntityId, Vec<ItemId>> = BTreeMap::new();
        for (owner, ids) in r.inventories {
            for id in ids {
                let there = store
                    .items
                    .get(&id)
                    .is_some_and(|i| i.location == ItemLocation::Inventory(owner));
                let again = listed.get(&owner).is_some_and(|l| l.contains(&id));
                if there && !again {
                    listed.entry(owner).or_default().push(id);
                }
            }
        }
        for (id, item) in &store.items {
            match item.location {
                ItemLocation::Inventory(owner) => {
                    let l = listed.entry(owner).or_default();
                    if !l.contains(id) {
                        l.push(*id);
                    }
                }
                ItemLocation::Equipped { owner, slot } => {
                    // Two items claiming a slot: the lower handle keeps it,
                    // the other is moved to the inventory below.
                    store.equipped.entry((owner, slot)).or_insert(*id);
                }
            }
        }
        store.inventories = listed;
        let displaced: Vec<(ItemId, EntityId)> = store
            .items
            .iter()
            .filter_map(|(id, item)| match item.location {
                ItemLocation::Equipped { owner, slot }
                    if store.equipped.get(&(owner, slot)) != Some(id) =>
                {
                    Some((*id, owner))
                }
                _ => None,
            })
            .collect();
        for (id, owner) in displaced {
            store.move_to_inventory(id, owner);
        }
        store.cursors = r.cursors.into_iter().collect();
        store
    }
}

impl Serialize for ItemStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        StoreRepr::from(self.clone()).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ItemStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        StoreRepr::deserialize(deserializer).map(Self::from)
    }
}

impl ItemStore {
    /// Number of items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there are no items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// One item.
    #[must_use]
    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.items.get(&id)
    }

    /// One item to edit; its holder counts as changed.
    pub(crate) fn get_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        if let Some(owner) = self.items.get(&id).map(|i| i.location.owner()) {
            self.changed.insert(owner);
        }
        self.items.get_mut(&id)
    }

    /// The holders whose items changed since the last call, in entity
    /// order, and forgets them (ADR-0025 amendment 17).
    pub(crate) fn take_changed(&mut self) -> Vec<EntityId> {
        std::mem::take(&mut self.changed).into_iter().collect()
    }

    /// Every item in handle order.
    pub fn iter(&self) -> impl Iterator<Item = (ItemId, &Item)> {
        self.items.iter().map(|(id, item)| (*id, item))
    }

    /// The items in an inventory (not the equipped ones), in the order a
    /// script walks them (ADR-0025 amendment 26).
    #[must_use]
    pub fn inventory(&self, owner: EntityId) -> &[ItemId] {
        self.inventories.get(&owner).map_or(&[], Vec::as_slice)
    }

    /// The item in an equipment slot.
    #[must_use]
    pub fn equipped(&self, owner: EntityId, slot: u8) -> Option<ItemId> {
        self.equipped.get(&(owner, slot)).copied()
    }

    /// The equipped items of an owner as `(slot, item)`, by slot.
    #[must_use]
    pub fn equipment(&self, owner: EntityId) -> Vec<(u8, ItemId)> {
        self.equipped
            .range((owner, 0)..=(owner, u8::MAX))
            .map(|((_, slot), id)| (*slot, *id))
            .collect()
    }

    /// Who holds an item, in its inventory or in a slot.
    #[must_use]
    pub fn owner_of(&self, id: ItemId) -> Option<EntityId> {
        self.items.get(&id).map(|i| i.location.owner())
    }

    /// Every owner that holds an item, in handle order.
    #[must_use]
    pub fn owners(&self) -> Vec<EntityId> {
        let mut v: Vec<EntityId> = self.items.values().map(|i| i.location.owner()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Adds an item at the place its `location` names and returns its new
    /// handle. A slot that is already taken sends the new item to the
    /// owner's inventory instead.
    pub(crate) fn insert(&mut self, item: Item) -> ItemId {
        let id = ItemId(self.next);
        self.place(id, item)
    }

    /// The next handle [`ItemStore::insert`] would give (the store's part of
    /// the run's high-water mark, ADR-0025 amendment 3).
    #[must_use]
    pub(crate) fn next_id(&self) -> u32 {
        self.next
    }

    /// Raises the counter to at least `floor` (never lowers it).
    pub(crate) fn raise_next(&mut self, floor: u32) {
        self.next = self.next.max(floor);
    }

    /// Adds an item that keeps the handle it had in another world
    /// (ADR-0025 amendment 3). Returns the handle the item now has and
    /// whether it is `id`: if this store already holds `id` (which the
    /// rule rules out), the item gets a fresh handle instead and the second
    /// value is `false`. The counter ends above `id` (`place`).
    pub(crate) fn insert_with_id(&mut self, id: ItemId, item: Item) -> (ItemId, bool) {
        if self.items.contains_key(&id) {
            return (self.insert(item), false);
        }
        (self.place(id, item), true)
    }

    /// Moves every handle up by `offset` and the counter with it (a world
    /// just loaded, before anything ran, being put above the run's
    /// high-water mark, ADR-0025 amendment 3).
    pub(crate) fn shift_ids(&mut self, offset: u32) {
        if offset == 0 {
            return;
        }
        let up = |id: ItemId| ItemId(id.0.saturating_add(offset));
        self.next = self.next.saturating_add(offset);
        self.items = std::mem::take(&mut self.items)
            .into_iter()
            .map(|(id, item)| (up(id), item))
            .collect();
        for list in self.inventories.values_mut() {
            for id in list.iter_mut() {
                *id = up(*id);
            }
        }
        for id in self.equipped.values_mut() {
            *id = up(*id);
        }
    }

    fn place(&mut self, id: ItemId, mut item: Item) -> ItemId {
        if id.0 >= self.next {
            self.next = id.0.saturating_add(1);
        }
        let location = item.location;
        // Place it as an inventory item first, then move it to its slot.
        let owner = location.owner();
        item.location = ItemLocation::Inventory(owner);
        self.changed.insert(owner);
        self.items.insert(id, item);
        self.inventories.entry(owner).or_default().push(id);
        if let ItemLocation::Equipped { slot, .. } = location {
            self.move_to_slot(id, owner, slot);
        }
        id
    }

    fn unlink(&mut self, id: ItemId) {
        let Some(item) = self.items.get(&id) else {
            return;
        };
        self.changed.insert(item.location.owner());
        match item.location {
            ItemLocation::Inventory(owner) => {
                if let Some(list) = self.inventories.get_mut(&owner) {
                    list.retain(|i| *i != id);
                    if list.is_empty() {
                        self.inventories.remove(&owner);
                        self.cursors.remove(&owner);
                    }
                }
            }
            ItemLocation::Equipped { owner, slot } => {
                if self.equipped.get(&(owner, slot)) == Some(&id) {
                    self.equipped.remove(&(owner, slot));
                }
            }
        }
    }

    /// Moves an item to the end of an owner's inventory. `false` for an
    /// unknown item.
    pub(crate) fn move_to_inventory(&mut self, id: ItemId, owner: EntityId) -> bool {
        if !self.items.contains_key(&id) {
            return false;
        }
        self.unlink(id);
        if let Some(item) = self.items.get_mut(&id) {
            item.location = ItemLocation::Inventory(owner);
        }
        self.changed.insert(owner);
        self.inventories.entry(owner).or_default().push(id);
        true
    }

    /// Puts an item that is in `owner`'s inventory at place `at` of it. A walk
    /// under way that has passed that place goes on where it was, so it gives
    /// no item twice.
    pub(crate) fn move_within(&mut self, id: ItemId, owner: EntityId, at: usize) {
        let Some(list) = self.inventories.get_mut(&owner) else {
            return;
        };
        let Some(from) = list.iter().position(|i| *i == id) else {
            return;
        };
        list.remove(from);
        let at = at.min(list.len());
        list.insert(at, id);
        if let Some(cursor) = self.cursors.get_mut(&owner)
            && at < *cursor
            && from >= *cursor
        {
            *cursor += 1;
        }
    }

    /// Moves an item into an empty equipment slot. `false` for an unknown
    /// item or a slot another item holds.
    pub(crate) fn move_to_slot(&mut self, id: ItemId, owner: EntityId, slot: u8) -> bool {
        if !self.items.contains_key(&id) {
            return false;
        }
        if self.equipped.get(&(owner, slot)).is_some_and(|i| *i != id) {
            return false;
        }
        self.unlink(id);
        if let Some(item) = self.items.get_mut(&id) {
            item.location = ItemLocation::Equipped { owner, slot };
        }
        self.changed.insert(owner);
        self.equipped.insert((owner, slot), id);
        true
    }

    /// Removes an item for good.
    pub(crate) fn remove(&mut self, id: ItemId) -> Option<Item> {
        self.unlink(id);
        self.items.remove(&id)
    }

    /// Removes every item an owner holds; returns how many.
    pub(crate) fn drop_owner(&mut self, owner: EntityId) -> usize {
        let ids: Vec<ItemId> = self
            .items
            .iter()
            .filter(|(_, i)| i.location.owner() == owner)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            self.remove(*id);
        }
        self.cursors.remove(&owner);
        ids.len()
    }

    /// `GetFirstItemInInventory`: starts the owner's walk and returns the
    /// first item.
    pub(crate) fn first(&mut self, owner: EntityId) -> Option<ItemId> {
        self.cursors.insert(owner, 0);
        self.next_item(owner)
    }

    /// `GetNextItemInInventory`: the next item of the owner's walk.
    pub(crate) fn next_item(&mut self, owner: EntityId) -> Option<ItemId> {
        let at = self.cursors.get(&owner).copied().unwrap_or(0);
        let id = self.inventories.get(&owner)?.get(at).copied()?;
        self.cursors.insert(owner, at + 1);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(i: u32) -> EntityId {
        EntityId::new(i, 0)
    }

    fn item(base: i32, location: ItemLocation) -> Item {
        Item {
            template: Some(format!("t{base}")),
            tag: String::new(),
            base_item: base,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location,
        }
    }

    #[test]
    fn insert_move_remove_keep_one_place_per_item() {
        let mut s = ItemStore::default();
        let a = s.insert(item(1, ItemLocation::Inventory(e(1))));
        let b = s.insert(item(2, ItemLocation::Inventory(e(1))));
        let c = s.insert(item(
            3,
            ItemLocation::Equipped {
                owner: e(1),
                slot: 4,
            },
        ));
        assert_eq!((a, b, c), (ItemId(0), ItemId(1), ItemId(2)));
        assert_eq!(s.inventory(e(1)), &[a, b]);
        assert_eq!(s.equipped(e(1), 4), Some(c));
        assert_eq!(s.equipment(e(1)), vec![(4, c)]);
        // A taken slot refuses a move and an insert falls back to the inventory.
        assert!(!s.move_to_slot(a, e(1), 4));
        let d = s.insert(item(
            4,
            ItemLocation::Equipped {
                owner: e(1),
                slot: 4,
            },
        ));
        assert_eq!(s.get(d).unwrap().location, ItemLocation::Inventory(e(1)));
        assert_eq!(s.inventory(e(1)), &[a, b, d]);
        // Moving between owners and places.
        assert!(s.move_to_inventory(c, e(2)));
        assert_eq!(s.equipped(e(1), 4), None);
        assert_eq!(s.inventory(e(2)), &[c]);
        assert!(s.move_to_slot(a, e(1), 4));
        assert_eq!(s.inventory(e(1)), &[b, d]);
        assert_eq!(s.owner_of(a), Some(e(1)));
        assert_eq!(s.owners(), vec![e(1), e(2)]);
        // Removal.
        assert!(s.remove(b).is_some() && s.remove(b).is_none());
        assert_eq!(s.inventory(e(1)), &[d]);
        assert_eq!(s.drop_owner(e(1)), 2);
        assert!(s.inventory(e(1)).is_empty() && s.equipped(e(1), 4).is_none());
        assert_eq!(s.len(), 1);
        // Handles are never reused.
        let n = s.insert(item(9, ItemLocation::Inventory(e(3))));
        assert_eq!(n, ItemId(4));
    }

    #[test]
    fn the_inventory_walk_is_per_owner() {
        let mut s = ItemStore::default();
        let a = s.insert(item(1, ItemLocation::Inventory(e(1))));
        let b = s.insert(item(2, ItemLocation::Inventory(e(1))));
        let c = s.insert(item(3, ItemLocation::Inventory(e(2))));
        assert_eq!(s.first(e(1)), Some(a));
        assert_eq!(s.first(e(2)), Some(c));
        assert_eq!(s.next_item(e(1)), Some(b));
        assert_eq!(s.next_item(e(1)), None);
        assert_eq!(s.next_item(e(2)), None);
        assert_eq!(s.first(e(1)), Some(a), "first restarts the walk");
        assert_eq!(s.first(e(9)), None);
    }

    #[test]
    fn an_item_put_before_the_walk_is_not_a_reason_to_repeat_one() {
        let mut s = ItemStore::default();
        let here = ItemLocation::Inventory(e(1));
        let a = s.insert(item(1, here));
        let b = s.insert(item(2, here));
        assert_eq!(s.first(e(1)), Some(a));
        let c = s.insert(item(0, here));
        s.move_within(c, e(1), 0);
        assert_eq!(s.inventory(e(1)), &[c, a, b]);
        assert_eq!(s.next_item(e(1)), Some(b));
        assert_eq!(s.next_item(e(1)), None);
        // One put behind it is still to come.
        assert_eq!(s.first(e(1)), Some(c));
        let d = s.insert(item(3, here));
        s.move_within(d, e(1), 1);
        assert_eq!(s.next_item(e(1)), Some(d));
    }

    #[test]
    fn serde_round_trips_and_repairs_stale_lists() {
        let mut s = ItemStore::default();
        let a = s.insert(item(1, ItemLocation::Inventory(e(1))));
        let _ = s.insert(item(
            2,
            ItemLocation::Equipped {
                owner: e(1),
                slot: 4,
            },
        ));
        let c = s.insert(item(3, ItemLocation::Inventory(e(1))));
        s.first(e(1));
        let json = serde_json::to_string(&s).unwrap();
        let back: ItemStore = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        assert_eq!(serde_json::to_string(&back).unwrap(), json);

        // A list that names a missing item, repeats one and omits another.
        let mut repr: serde_json::Value = serde_json::from_str(&json).unwrap();
        repr["inventories"] = serde_json::json!([[{"index": 1, "generation": 0}, [99, 0, 0]]]);
        let fixed: ItemStore = serde_json::from_value(repr).unwrap();
        assert_eq!(fixed.inventory(e(1)), &[a, c]);
        assert_eq!(fixed.equipped(e(1), 4), Some(ItemId(1)));
    }

    #[test]
    fn an_item_keeps_the_handle_it_is_given_and_the_counter_ends_above_it() {
        let mut s = ItemStore::default();
        let (id, kept) = s.insert_with_id(ItemId(40), item(1, ItemLocation::Inventory(e(1))));
        assert_eq!((id, kept), (ItemId(40), true));
        assert_eq!(s.next_id(), 41);
        // The next new item is above it; an older handle does not lower the counter.
        assert_eq!(s.insert(item(2, ItemLocation::Inventory(e(1)))), ItemId(41));
        let (low, kept) = s.insert_with_id(ItemId(3), item(3, ItemLocation::Inventory(e(1))));
        assert_eq!((low, kept), (ItemId(3), true));
        assert_eq!(s.next_id(), 42);
        assert_eq!(s.inventory(e(1)), &[ItemId(40), ItemId(41), ItemId(3)]);
    }

    #[test]
    fn a_handle_the_store_already_holds_gives_a_fresh_one_and_says_so() {
        let mut s = ItemStore::default();
        let a = s.insert(item(1, ItemLocation::Inventory(e(1))));
        let (id, kept) = s.insert_with_id(a, item(2, ItemLocation::Inventory(e(2))));
        assert!(!kept);
        assert_ne!(id, a);
        assert_eq!(
            s.get(a).unwrap().base_item,
            1,
            "the first item is untouched"
        );
        assert_eq!(s.get(id).unwrap().base_item, 2);
    }

    #[test]
    fn shifting_moves_every_handle_and_every_index_with_it() {
        let mut s = ItemStore::default();
        let a = s.insert(item(1, ItemLocation::Inventory(e(1))));
        let b = s.insert(item(
            2,
            ItemLocation::Equipped {
                owner: e(1),
                slot: 4,
            },
        ));
        let c = s.insert(item(3, ItemLocation::Inventory(e(2))));
        s.shift_ids(100);
        let up = |i: ItemId| ItemId(i.0 + 100);
        assert_eq!(s.inventory(e(1)), &[up(a)]);
        assert_eq!(s.equipped(e(1), 4), Some(up(b)));
        assert_eq!(s.inventory(e(2)), &[up(c)]);
        assert!(s.get(a).is_none() && s.get(up(a)).unwrap().base_item == 1);
        assert_eq!(s.next_id(), 103);
        assert_eq!(s.owner_of(up(b)), Some(e(1)));
        // The shifted store is a valid store: it round-trips unchanged.
        let json = serde_json::to_string(&s).unwrap();
        let back: ItemStore = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        // Shifting by nothing changes nothing.
        let before = s.clone();
        s.shift_ids(0);
        assert_eq!(s, before);
    }
    #[test]
    fn two_items_claiming_a_slot_are_repaired() {
        let json = serde_json::json!({
            "next": 0,
            "items": [
                [0, serde_json::to_value(item(1, ItemLocation::Equipped { owner: e(1), slot: 4 })).unwrap()],
                [1, serde_json::to_value(item(2, ItemLocation::Equipped { owner: e(1), slot: 4 })).unwrap()],
            ],
            "inventories": [],
            "cursors": [],
        });
        let s: ItemStore = serde_json::from_value(json).unwrap();
        assert_eq!(s.equipped(e(1), 4), Some(ItemId(0)));
        assert_eq!(s.inventory(e(1)), &[ItemId(1)]);
        assert_eq!(
            s.insert_floor_for_test(),
            2,
            "the counter is above every handle"
        );
    }

    impl ItemStore {
        fn insert_floor_for_test(&self) -> u32 {
            self.next
        }
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;
    use crate::items::text::{ItemTexts, LocText};

    fn bare() -> Item {
        Item {
            template: None,
            tag: String::new(),
            base_item: 0,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: false,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(EntityId::new(1, 0)),
        }
    }

    #[test]
    fn an_item_without_text_saves_the_bytes_it_saved_before() {
        let json = serde_json::to_string(&bare()).unwrap();
        assert!(!json.contains("text"), "{json}");
        let back: Item = serde_json::from_str(&json).unwrap();
        assert_eq!(back, bare());
    }

    #[test]
    fn an_item_without_a_texture_variation_saves_the_bytes_it_saved_before() {
        let json = serde_json::to_string(&bare()).unwrap();
        assert!(!json.contains("texture_variation"), "{json}");
        // A payload written before the field existed reads with 0.
        let back: Item = serde_json::from_str(&json).unwrap();
        assert_eq!(back.texture_variation, 0);
        assert_eq!(back, bare());
    }

    #[test]
    fn an_item_with_a_texture_variation_round_trips() {
        let mut item = bare();
        item.texture_variation = 7;
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains("\"texture_variation\":7"), "{json}");
        let back: Item = serde_json::from_str(&json).unwrap();
        assert_eq!(back, item);
    }

    #[test]
    fn an_item_with_its_own_text_round_trips() {
        let mut item = bare();
        item.text = Some(Box::new(ItemTexts {
            name: LocText {
                strref: Some(5),
                embedded: vec![(0, "syn".into())],
            },
            ..ItemTexts::default()
        }));
        let json = serde_json::to_string(&item).unwrap();
        let back: Item = serde_json::from_str(&json).unwrap();
        assert_eq!(back, item);
    }
}
