// SPDX-License-Identifier: GPL-3.0-or-later

//! The operations on a world's items (ADR-0025 decisions 3 to 6): create,
//! destroy, stack, equip, unequip, transfer, and the container open.
//!
//! Every operation validates first and changes nothing when it refuses
//! ([`ItemRefusal`]); a refusal is counted in [`ItemStats`]. None draws a
//! random number or reads a clock.

use std::sync::Arc;

use cotoroid_protocol::{CoreEvent, EntityId, EntityKind, ItemPlace};

use super::{
    BaseItemRow, BaseItemTable, CONTAINER_LOG_CAPACITY, ContainerOpened, Item, ItemId,
    ItemLocation, ItemRefusal, ItemStats, ItemStore, slots,
};
use crate::stores::StockEntry;
use crate::stores::commands::StockPlace;
use crate::use_actions::stacks_with;
use crate::world::World;

/// The longest template name the engine reads (a resref is at most 16
/// characters).
pub const MAX_TEMPLATE_NAME: usize = 16;

/// Normalises a template argument the way the engine reads a resref:
/// trimmed, lowercase, cut at 16 characters.
#[must_use]
pub fn template_key(raw: &str) -> String {
    let mut name = raw.trim().to_ascii_lowercase();
    if name.len() > MAX_TEMPLATE_NAME {
        let mut cut = MAX_TEMPLATE_NAME;
        while !name.is_char_boundary(cut) {
            cut -= 1;
        }
        name.truncate(cut);
    }
    name
}

/// How an item reaches a pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrival {
    /// Made, taken, given or bought.
    Gained,
    /// Taken off by its wearer.
    TakenOff,
}

impl World {
    /// Every item of the world and where it is (ADR-0025 decision 6: part
    /// of the saved state).
    #[must_use]
    pub fn items(&self) -> &ItemStore {
        &self.items.store
    }

    /// One item.
    #[must_use]
    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.store.get(id)
    }

    /// The items in the inventory of a creature, the player or a container
    /// (not the equipped ones), in the order of `settle_in_pack`.
    #[must_use]
    pub fn inventory_of(&self, owner: EntityId) -> &[ItemId] {
        self.items.store.inventory(owner)
    }

    /// Whose pack an item that reaches `e` goes into (ADR-0058): the
    /// player's for a party member, since K1's party has one inventory;
    /// `e`'s own for anyone else (and for the player).
    #[must_use]
    pub fn pack_holder(&self, e: EntityId) -> EntityId {
        // The player character of the module, not a switched-in one
        // (ADR-0027 amendment 15): the pack stays with the party.
        match self.module_view().map(|v| v.player) {
            Some(p) if e != p && self.control.in_party(e) => p,
            _ => e,
        }
    }

    /// Whose packs hold the party's items, the pack holder first, then any
    /// member that still holds a pack of its own (ADR-0058). The holder is
    /// listed even while a switch keeps it out of the roster.
    #[must_use]
    pub fn party_pack_holders(&self) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = self.module_view().map(|v| v.player).into_iter().collect();
        for m in self.control.party() {
            if !out.contains(m) {
                out.push(*m);
            }
        }
        out
    }

    /// Whether `o` holds part of the party's pack: the pack holder or a
    /// party member.
    #[must_use]
    pub fn holds_party_pack(&self, o: EntityId) -> bool {
        self.control.in_party(o) || self.module_view().is_some_and(|v| v.player == o)
    }

    /// The pack `e` uses: the party's for a party member (ADR-0058).
    #[must_use]
    pub fn pack_of(&self, e: EntityId) -> &[ItemId] {
        self.items.store.inventory(self.pack_holder(e))
    }

    /// Moves what the party members other than the player hold in their own
    /// packs into the party's pack, merging stacks (ADR-0058). Nothing does
    /// this to a pack that keeps the rule; it gathers a joining creature's
    /// pack and the split packs of runs made before the rule. Each move is
    /// an `ItemMoved`; no script hook runs (the items stay in the party).
    pub(crate) fn pool_party_packs(&mut self) {
        let Some(player) = self.module_view().map(|v| v.player) else {
            return;
        };
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != player)
            .collect();
        for m in members {
            self.move_pack(m, player);
        }
    }

    /// Moves everything in `from`'s pack into `to`'s, merging stacks, each
    /// move an `ItemMoved` and no script hook (the items stay in the party:
    /// ADR-0058, and the new player creature of a switch, ADR-0027
    /// amendment 23).
    pub(crate) fn move_pack(&mut self, from: EntityId, to: EntityId) {
        let pack: Vec<ItemId> = self.items.store.inventory(from).to_vec();
        for item in pack {
            let units = self.items.store.get(item).map_or(0, |i| i.stack_size);
            let held = self.add_to_inventory(item, to);
            self.items.stats.pooled += 1;
            let tick = self.tick();
            self.out.push(CoreEvent::ItemMoved {
                tick,
                item,
                held_as: held,
                from: ItemPlace::Inventory(from),
                to: ItemPlace::Inventory(to),
                units,
            });
        }
    }

    /// The item in an equipment slot of a creature.
    #[must_use]
    pub fn item_in_slot(&self, creature: EntityId, slot: u8) -> Option<ItemId> {
        self.items.store.equipped(creature, slot)
    }

    /// The `baseitems.2da` rows the module load read (empty when the profile
    /// has none).
    #[must_use]
    pub fn base_item_table(&self) -> &BaseItemTable {
        &self.items.stat.table
    }

    /// The `baseitems.2da` row of an item's base item.
    #[must_use]
    pub fn base_item_of(&self, id: ItemId) -> Option<&BaseItemRow> {
        let item = self.items.store.get(id)?;
        self.items.stat.table.get(item.base_item)
    }

    /// Item counters (not hashed).
    #[must_use]
    pub fn item_stats(&self) -> &ItemStats {
        &self.items.stats
    }

    /// The item part of the saved state (ADR-0025 decision 6).
    #[must_use]
    pub fn saved_items(&self) -> ItemStore {
        self.items.store.clone()
    }

    /// Replaces the items with a saved store. Items held by an entity that
    /// does not exist are dropped; the count of those is returned.
    pub fn restore_items(&mut self, store: ItemStore) -> usize {
        let mut store = store;
        let mut dropped = 0;
        for owner in store.owners() {
            if !self.entities.contains_key(&owner) {
                dropped += store.drop_owner(owner);
            }
        }
        self.items.store = store;
        dropped
    }

    /// Adds a ready-made item to its owner (a save loader, tests). `None`
    /// when the owner is not an entity that can hold items.
    pub fn add_item(&mut self, item: Item) -> Option<ItemId> {
        let owner = item.location.owner();
        self.holder(owner)?;
        Some(self.items.store.insert(item))
    }

    /// Edits the fields of an item (a save loader, tests). The item's
    /// location cannot be changed this way; the move methods keep the
    /// indexes. `false` for an unknown item.
    pub fn update_item(&mut self, id: ItemId, edit: impl FnOnce(&mut Item)) -> bool {
        let Some(item) = self.items.store.get_mut(id) else {
            return false;
        };
        let location = item.location;
        edit(item);
        item.location = location;
        true
    }

    fn holder(&self, id: EntityId) -> Option<EntityKind> {
        self.entities.get(&id).map(|e| e.kind).filter(|k| {
            matches!(
                k,
                EntityKind::Creature | EntityKind::Player | EntityKind::Placeable
            )
        })
    }

    fn wearer(&self, id: EntityId) -> bool {
        self.entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player))
    }

    /// The largest stack of a base item (1 for a row the table lacks), without
    /// counting anything. A store sells at most this many units of an unlimited
    /// stock entry in one trade.
    #[must_use]
    pub fn max_stack_for(&self, base_item: i32) -> u32 {
        self.items
            .stat
            .table
            .get(base_item)
            .map_or(1, |r| r.max_stack)
    }

    fn max_stack_of(&mut self, base_item: i32) -> u32 {
        match self.items.stat.table.get(base_item) {
            Some(r) => r.max_stack,
            None => {
                self.items.stats.unknown_base_item += 1;
                1
            }
        }
    }

    pub(super) fn refused<T>(
        &mut self,
        operation: &str,
        why: ItemRefusal,
    ) -> Result<T, ItemRefusal> {
        self.items.stats.refuse(operation, why);
        Err(why)
    }

    /// `CreateItemOnObject`: puts `stack` of the template on `target`. A
    /// stackable item fills the target's partial stacks of the same
    /// template, charges and properties first and starts new stacks (up to the base item's
    /// `stacking`) for the rest; a non-stackable item is made once whatever
    /// `stack` says (counted). Returns the first item touched.
    ///
    /// # Errors
    ///
    /// `BadTarget` when `target` cannot hold items; `TemplateUnavailable`
    /// when the world does not have the template.
    pub fn create_item_on(
        &mut self,
        template: &str,
        target: EntityId,
        stack: i32,
    ) -> Result<ItemId, ItemRefusal> {
        let is_store = self
            .entities
            .get(&target)
            .is_some_and(|e| e.kind == EntityKind::Store);
        if self.holder(target).is_none() && !is_store {
            return self.refused("create", ItemRefusal::BadTarget);
        }
        let key = template_key(template);
        let stat = Arc::clone(&self.items.stat);
        let Some(uti) = stat.templates.get(&key) else {
            *self
                .items
                .stats
                .template_unavailable
                .entry(key)
                .or_insert(0) += 1;
            return self.refused("create", ItemRefusal::TemplateUnavailable);
        };
        // Credits are not items once they reach the party (ADR-0037 decision 7).
        if uti.base_item == self.credits_base_item() && self.is_party_creature(target) {
            let units = u32::try_from(stack.max(1)).unwrap_or(1);
            self.absorb_credit_units(units);
            return Err(ItemRefusal::CreditsAbsorbed);
        }
        // Nor are components and chemicals: they are pools.
        if self.is_party_creature(target) && self.craft_piece_of_base_item(uti.base_item).is_some()
        {
            let units = u32::try_from(stack.max(1)).unwrap_or(1);
            self.absorb_craft_piece_item(uti.base_item, units);
            return Err(ItemRefusal::CreditsAbsorbed);
        }
        let target = self.pack_holder(target);
        let max = self.max_stack_of(uti.base_item);
        let want = u32::try_from(stack.max(1)).unwrap_or(1);
        let mut left = if max == 1 {
            if want > 1 {
                self.items.stats.stack_clamped += 1;
            }
            1
        } else {
            want
        };
        let mut first: Option<ItemId> = None;
        let now = self.now();
        let mut made = Item::from_uti(uti, ItemLocation::Inventory(target));
        made.template = Some(key.clone());
        // The value of an item made from a template is the template's.
        made.value = 0;
        if is_store {
            return self.create_in_store(target, &made, left, max);
        }
        if max > 1 {
            let hosts: Vec<ItemId> = self.items.store.inventory(target).to_vec();
            for id in hosts {
                if left == 0 {
                    break;
                }
                let Some(it) = self.items.store.get_mut(id) else {
                    continue;
                };
                if it.template.as_deref() == Some(key.as_str())
                    && it.base_item == uti.base_item
                    && it.upgrades.is_empty()
                    && it.stack_size < max
                    && stacks_with((it.charges, &it.props), (made.charges, &made.props), now)
                {
                    let add = (max - it.stack_size).min(left);
                    it.stack_size += add;
                    left -= add;
                    self.items.stats.merged_units += u64::from(add);
                    first.get_or_insert(id);
                }
            }
        }
        while left > 0 {
            let n = left.min(max);
            let mut item = made.clone();
            item.stack_size = n;
            let id = self.items.store.insert(item);
            self.settle_in_pack(id, target, Arrival::Gained);
            self.items.stats.created += 1;
            first.get_or_insert(id);
            left -= n;
        }
        match first {
            Some(id) => {
                // A created item is an acquisition by a party member (it has
                // no previous holder).
                self.item_holder_changed(id, None, target, None);
                Ok(id)
            }
            None => self.refused("create", ItemRefusal::NoSuchItem),
        }
    }

    /// Units made on a store join its stock: an identical finite stack grows
    /// in place, an infinite entry of the same item absorbs them (they are
    /// discarded), anything else becomes a new finite entry (ADR-0025
    /// amendment 30). Returns the first item touched; refused when every
    /// unit was discarded.
    fn create_in_store(
        &mut self,
        store: EntityId,
        made: &Item,
        mut left: u32,
        max: u32,
    ) -> Result<ItemId, ItemRefusal> {
        let mut first: Option<ItemId> = None;
        while left > 0 {
            let n = left.min(max);
            left -= n;
            match self.stock_place(store, made, n) {
                StockPlace::Vanish => {
                    self.items.stats.refuse("create", ItemRefusal::NoSuchItem);
                }
                StockPlace::Grow(host) => {
                    if let Some(h) = self.items.store.get_mut(host) {
                        h.stack_size += n;
                    }
                    self.items.stats.merged_units += u64::from(n);
                    first.get_or_insert(host);
                }
                StockPlace::NewEntry => {
                    let mut item = made.clone();
                    item.stack_size = n;
                    item.location = ItemLocation::Inventory(store);
                    let id = self.items.store.insert(item);
                    self.commerce
                        .stores
                        .entry(store)
                        .or_default()
                        .stock
                        .push(StockEntry {
                            item: id,
                            infinite: false,
                        });
                    self.items.stats.created += 1;
                    first.get_or_insert(id);
                }
            }
        }
        first.ok_or(ItemRefusal::NoSuchItem)
    }

    /// Destroys an item. `false` for an unknown item.
    pub fn destroy_item(&mut self, id: ItemId) -> bool {
        self.remove_item_properties(id);
        if self.items.store.remove(id).is_some() {
            self.items.stats.destroyed += 1;
            true
        } else {
            false
        }
    }

    /// Tells the frontend that `units` of `item` came or went and that the
    /// script asked for no notice (ADR-0025 amendment 24).
    pub(crate) fn hide_item_notice(&mut self, item: ItemId, units: u32, gained: bool) {
        let tick = self.tick();
        self.out.push(CoreEvent::ItemNoticeHidden {
            tick,
            item,
            units,
            gained,
        });
    }

    /// Destroys every item an entity holds (called when the entity is
    /// destroyed).
    pub(crate) fn drop_items_of(&mut self, owner: EntityId) {
        let granted: Vec<ItemId> = self
            .items
            .granted
            .iter()
            .filter(|(_, g)| g.owner == owner)
            .map(|(i, _)| *i)
            .collect();
        for id in granted {
            self.remove_item_properties(id);
        }
        let n = self.items.store.drop_owner(owner) as u64;
        self.items.stats.destroyed += n;
        self.items.stats.destroyed_with_owner += n;
    }

    /// `SetItemStackSize`: sets the size, clamped to `1..=` the base item's
    /// `stacking` (counted when clamped). `false` for an unknown item.
    pub fn set_stack_size(&mut self, id: ItemId, size: i32) -> bool {
        let Some(base) = self.items.store.get(id).map(|i| i.base_item) else {
            return false;
        };
        let max = self.max_stack_of(base);
        let wanted = u32::try_from(size).unwrap_or(0);
        let clamped = wanted.clamp(1, max);
        if clamped != wanted {
            self.items.stats.stack_size_clamped += 1;
        }
        if let Some(i) = self.items.store.get_mut(id) {
            i.stack_size = clamped;
        }
        true
    }

    /// Puts an item that has just reached `owner`'s inventory at its place in
    /// it (ADR-0025 amendment 26).
    ///
    /// The party's pack is kept by base item and then by name; one taken off
    /// goes by its name alone where the game does so
    /// (`GameTraits::unequipped_items_go_by_name`). In any other creature's
    /// pack and in a container the newest item comes first. A store keeps the
    /// order of its stock.
    pub(super) fn settle_in_pack(&mut self, id: ItemId, owner: EntityId, how: Arrival) {
        let arrived = if self.holds_party_pack(owner) {
            let pack = self.items.store.inventory(owner).iter();
            let last = pack
                .filter(|i| **i != id)
                .filter_map(|i| self.items.store.get(*i))
                .map(|i| i.arrived)
                .max();
            last.unwrap_or(0).saturating_add(1)
        } else {
            0
        };
        if let Some(item) = self.items.store.get_mut(id) {
            item.arrived = arrived;
        }
        let at = match self.holder(owner) {
            None => return,
            Some(_) if !self.holds_party_pack(owner) => 0,
            Some(_) => {
                let Some(base) = self.items.store.get(id).map(|i| i.base_item) else {
                    return;
                };
                let by_name_alone =
                    how == Arrival::TakenOff && self.game.traits().unequipped_items_go_by_name;
                let name = self.item_text(id).name;
                // An item without a name sorts after its equals.
                let named_after = |other: ItemId| {
                    let other = self.item_text(other).name;
                    matches!((&other, &name), (Some(o), Some(n)) if o > n)
                };
                let pack = self.items.store.inventory(owner);
                let others = || pack.iter().copied().filter(|i| *i != id);
                others()
                    .position(|other| {
                        if by_name_alone {
                            return named_after(other);
                        }
                        let Some(o) = self.items.store.get(other) else {
                            return false;
                        };
                        o.base_item > base || (o.base_item == base && named_after(other))
                    })
                    .unwrap_or_else(|| others().count())
            }
        };
        self.items.store.move_within(id, owner, at);
    }

    /// Moves `id` into `owner`'s inventory, as
    /// [`World::add_to_inventory_as`] does for an item gained.
    pub(crate) fn add_to_inventory(&mut self, id: ItemId, owner: EntityId) -> ItemId {
        self.add_to_inventory_as(id, owner, Arrival::Gained)
    }

    /// Moves `id` into `owner`'s inventory, to its place there
    /// ([`World::settle_in_pack`]), unless it merges into a stack that is
    /// there already, which keeps its place. Returns the item that now holds
    /// the units, as `merge_into_inventory` does.
    pub(crate) fn add_to_inventory_as(
        &mut self,
        id: ItemId,
        owner: EntityId,
        how: Arrival,
    ) -> ItemId {
        let owner = self.pack_holder(owner);
        let held = self.merge_into_inventory(id, owner);
        if held == id {
            self.settle_in_pack(id, owner, how);
        }
        held
    }

    /// Moves `id` to the end of `owner`'s inventory and merges it into the
    /// owner's partial stacks of the same template when it is stackable.
    /// Returns the item that now holds the units (`id`, or the stack it
    /// merged into, in which case `id` is gone).
    ///
    /// An item with upgrades installed never merges, and nothing merges into
    /// one: the upgrades are that item's own, and a merge would destroy them
    /// with it. Units merge only between items of the same identified state,
    /// so a merge never changes the name the party sees an item by (and the
    /// item notices tell nothing for one), and of the same charges and
    /// properties: a partly used shield stays apart.
    fn merge_into_inventory(&mut self, id: ItemId, owner: EntityId) -> ItemId {
        self.items.store.move_to_inventory(id, owner);
        let Some((template, base, mut qty, identified, upgraded, charges, props)) =
            self.items.store.get(id).map(|i| {
                (
                    i.template.clone(),
                    i.base_item,
                    i.stack_size,
                    i.identified,
                    !i.upgrades.is_empty(),
                    i.charges,
                    i.props.clone(),
                )
            })
        else {
            return id;
        };
        let now = self.now();
        let max = self.max_stack_of(base);
        if max <= 1 || template.is_none() {
            return id;
        }
        if upgraded {
            self.items.stats.upgraded_not_merged += 1;
            return id;
        }
        let hosts: Vec<ItemId> = self.items.store.inventory(owner).to_vec();
        for host in hosts {
            if host == id {
                continue;
            }
            let Some(h) = self.items.store.get_mut(host) else {
                continue;
            };
            if h.template == template
                && h.base_item == base
                && h.identified == identified
                && h.upgrades.is_empty()
                && h.stack_size < max
                && stacks_with((h.charges, &h.props), (charges, &props), now)
            {
                let add = (max - h.stack_size).min(qty);
                h.stack_size += add;
                qty -= add;
                self.items.stats.merged_units += u64::from(add);
                if qty == 0 {
                    self.items.store.remove(id);
                    self.items.stats.destroyed += 1;
                    return host;
                }
            }
        }
        if let Some(i) = self.items.store.get_mut(id) {
            i.stack_size = qty;
        }
        id
    }

    /// The checks of an equip, without counting or changing anything: the
    /// owner is a creature or the player, the item exists and is in the
    /// owner's possession (pack, or another slot), is not non-equippable,
    /// the slot number is 0..=31 and the base item allows the slot.
    ///
    /// # Errors
    ///
    /// The [`ItemRefusal`] equipping would give.
    pub fn check_equip(&self, owner: EntityId, item: ItemId, slot: u8) -> Result<(), ItemRefusal> {
        if !self.wearer(owner) {
            return Err(ItemRefusal::NotACreature);
        }
        let Some(it) = self.items.store.get(item) else {
            return Err(ItemRefusal::NoSuchItem);
        };
        // The party shares one pack (K1's party inventory): a member may
        // equip an item in another member's pack, but not one another
        // member wears.
        let pooled = matches!(it.location, ItemLocation::Inventory(o)
            if o == self.pack_holder(owner)
                || (self.control.in_party(o) && self.control.in_party(owner)));
        if it.location.owner() != owner && !pooled {
            return Err(ItemRefusal::NotPossessed);
        }
        self.check_fits(owner, item, slot)
    }

    /// The checks of [`World::check_equip`] that do not ask whose the item
    /// is: whether `owner` could put it in `slot` if it were theirs (an item
    /// a store offers, ADR-0035 amendment 4).
    ///
    /// # Errors
    ///
    /// The [`ItemRefusal`] equipping would give.
    pub fn check_fits(&self, owner: EntityId, item: ItemId, slot: u8) -> Result<(), ItemRefusal> {
        if !self.wearer(owner) {
            return Err(ItemRefusal::NotACreature);
        }
        let Some(it) = self.items.store.get(item) else {
            return Err(ItemRefusal::NoSuchItem);
        };
        if it.non_equippable {
            return Err(ItemRefusal::NonEquippable);
        }
        if slot > slots::MAX_SLOT {
            return Err(ItemRefusal::BadSlot);
        }
        if !self
            .items
            .stat
            .table
            .get(it.base_item)
            .is_some_and(|r| r.allows(slot))
        {
            return Err(ItemRefusal::SlotNotAllowed);
        }
        self.check_restrictions(owner, item, slot)
    }

    /// The checks of an unequip, without counting or changing anything: the
    /// owner is a creature or the player, the item exists, is held by the
    /// owner and is in a slot.
    ///
    /// # Errors
    ///
    /// The [`ItemRefusal`] unequipping would give.
    pub fn check_unequip(&self, owner: EntityId, item: ItemId) -> Result<(), ItemRefusal> {
        if !self.wearer(owner) {
            return Err(ItemRefusal::NotACreature);
        }
        match self.items.store.get(item).map(|i| i.location) {
            None => Err(ItemRefusal::NoSuchItem),
            Some(ItemLocation::Equipped { owner: o, .. }) if o == owner => Ok(()),
            Some(ItemLocation::Equipped { .. }) => Err(ItemRefusal::NotPossessed),
            Some(ItemLocation::Inventory(o)) if o == owner || o == self.pack_holder(owner) => {
                Err(ItemRefusal::NotEquipped)
            }
            Some(ItemLocation::Inventory(_)) => Err(ItemRefusal::NotPossessed),
        }
    }

    /// (ADR-0025 amendment 27) Whether the player may neither fill nor empty
    /// `slot` of `owner`: its appearance locks it. Scripts are not bound by it.
    #[must_use]
    pub fn slot_locked(&self, owner: EntityId, slot: u8) -> bool {
        let row = self.sheet(owner).map_or(0, |s| i64::from(s.appearance));
        let mask = self.objects.locked_slots.get(&row).copied().unwrap_or(0);
        1_u32
            .checked_shl(u32::from(slot))
            .is_some_and(|b| mask & b != 0)
    }

    /// The same for the slot `item` is worn in.
    pub(crate) fn worn_in_locked_slot(&self, owner: EntityId, item: ItemId) -> bool {
        matches!(
            self.items.store.get(item).map(|i| i.location),
            Some(ItemLocation::Equipped { owner: o, slot }) if o == owner && self.slot_locked(o, slot)
        )
    }

    /// Equips `item` in `slot` of `owner`: the item must be in the owner's
    /// possession (inventory, or another slot), not marked non-equippable,
    /// and its base item must allow the slot ([`World::check_equip`]). An
    /// item already in the slot goes back to the inventory, into an equal
    /// stack when there is one (ADR-0025 amendment 29). Equipping the
    /// item that is already in the slot does nothing. Reports
    /// [`CoreEvent::ItemEquipped`].
    ///
    /// # Errors
    ///
    /// The [`ItemRefusal`]; nothing changes.
    pub fn equip_item(
        &mut self,
        owner: EntityId,
        item: ItemId,
        slot: u8,
    ) -> Result<(), ItemRefusal> {
        if let Err(why) = self.check_equip(owner, item, slot) {
            return self.refused("equip", why);
        }
        let old = self.items.store.equipped(owner, slot);
        if old == Some(item) {
            return Ok(());
        }
        // One unit is worn (ADR-0025 amendment 14): a stack in a pack keeps
        // the rest, and the unit is a copy of one, as `PutItem` moves one.
        let item = match self.items.store.get_mut(item) {
            Some(it) if it.stack_size > 1 && matches!(it.location, ItemLocation::Inventory(_)) => {
                it.stack_size -= 1;
                let mut one = it.clone();
                one.stack_size = 1;
                one.upgrades.clear();
                self.items.stats.created += 1;
                self.items.store.insert(one)
            }
            _ => item,
        };
        if let Some(old) = old {
            self.remove_item_properties(old);
            let pack = self.pack_holder(owner);
            self.items.store.move_to_inventory(old, pack);
        }
        // The item may come from another slot: what it gave there goes.
        self.remove_item_properties(item);
        self.items.store.move_to_slot(item, owner, slot);
        self.items.stats.equips += 1;
        // The item pushed out joins an equal stack. Only
        // now: the new one has left the pack, so the two cannot merge.
        let displaced = old.map(|old| self.add_to_inventory_as(old, owner, Arrival::TakenOff));
        // A weapon that uses both hands empties the off hand.
        self.empty_off_hand_for(owner, item, slot);
        self.apply_item_properties(owner, item, slot);
        let tick = self.tick();
        self.out.push(CoreEvent::ItemEquipped {
            tick,
            owner,
            item,
            slot,
            displaced,
        });
        // (KotOR II) A duel's conditions read what is worn.
        self.forfeit_on_equip(owner, item, slot);
        // The body rebuilds: a row that points elsewhere is stored anew.
        if slot == slots::BODY {
            self.follow_appearance_pointer(owner);
        }
        Ok(())
    }

    /// Takes `item` out of its slot and into the inventory of `owner`
    /// (merging into a partial stack). Reports [`CoreEvent::ItemUnequipped`].
    ///
    /// # Errors
    ///
    /// The [`ItemRefusal`]; nothing changes.
    pub fn unequip_item(&mut self, owner: EntityId, item: ItemId) -> Result<(), ItemRefusal> {
        if let Err(why) = self.check_unequip(owner, item) {
            return self.refused("unequip", why);
        }
        let slot = match self.items.store.get(item).map(|i| i.location) {
            Some(ItemLocation::Equipped { slot, .. }) => slot,
            _ => 0,
        };
        self.remove_item_properties(item);
        let held = self.add_to_inventory_as(item, owner, Arrival::TakenOff);
        self.items.stats.unequips += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::ItemUnequipped {
            tick,
            owner,
            item,
            slot,
            held_as: held,
        });
        if slot == slots::BODY {
            self.follow_appearance_pointer(owner);
        }
        Ok(())
    }

    /// Moves `item` from whoever holds it (equipped or not) to the end of
    /// `to`'s inventory, merging into a partial stack. Returns the item
    /// that holds the units afterwards.
    ///
    /// # Errors
    ///
    /// `NoSuchItem`, or `BadTarget` when `to` cannot hold items; nothing
    /// changes.
    pub fn transfer_item(&mut self, item: ItemId, to: EntityId) -> Result<ItemId, ItemRefusal> {
        self.transfer_item_by(item, to, None)
    }

    /// [`World::transfer_item`] done by a creature (`by`), which a
    /// container's `OnInvDisturbed` reads as `GetLastDisturbed`. Reports
    /// [`CoreEvent::ItemMoved`] and queues the item hooks
    /// (`items/hooks.rs`).
    ///
    /// # Errors
    ///
    /// `NoSuchItem`, or `BadTarget` when `to` cannot hold items; nothing
    /// changes.
    pub fn transfer_item_by(
        &mut self,
        item: ItemId,
        to: EntityId,
        by: Option<EntityId>,
    ) -> Result<ItemId, ItemRefusal> {
        let Some(it) = self.items.store.get(item) else {
            return self.refused("transfer", ItemRefusal::NoSuchItem);
        };
        let (from, units) = (it.location, it.stack_size);
        if self.holder(to).is_none() {
            return self.refused("transfer", ItemRefusal::BadTarget);
        }
        // Credits are not items once they reach the party (ADR-0037 decision 7).
        let piece_item =
            self.is_party_creature(to) && self.craft_piece_of_base_item(it.base_item).is_some();
        let base_item = it.base_item;
        let credits = it.base_item == self.credits_base_item() && self.is_party_creature(to);
        if credits || piece_item {
            self.remove_item_properties(item);
            self.items.store.remove(item);
            self.items.stats.destroyed += 1;
            if piece_item {
                self.absorb_craft_piece_item(base_item, units);
            } else {
                self.absorb_credit_units(units);
            }
            let tick = self.tick();
            self.out.push(CoreEvent::ItemMoved {
                tick,
                item,
                held_as: item,
                from: super::commands::place_of(from),
                to: ItemPlace::Inventory(to),
                units,
            });
            return Ok(item);
        }
        self.remove_item_properties(item);
        let held = self.add_to_inventory(item, to);
        self.items.stats.transfers += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::ItemMoved {
            tick,
            item,
            held_as: held,
            from: super::commands::place_of(from),
            to: ItemPlace::Inventory(to),
            units,
        });
        self.item_holder_changed(held, Some(from.owner()), to, by);
        Ok(held)
    }

    /// The most damaging weapon in the inventory of `creature` that is
    /// ranged (`ranged`) or melee, or `None` (ADR-0025 decision 4):
    /// the highest [`BaseItemRow::damage_halves`], ties to the
    /// earlier item in the inventory; items marked non-equippable and
    /// base items that cannot go in the main hand are skipped.
    #[must_use]
    pub fn most_damaging_weapon(&self, creature: EntityId, ranged: bool) -> Option<ItemId> {
        let mut best: Option<(u64, ItemId)> = None;
        for id in self.pack_of(creature) {
            let Some(item) = self.items.store.get(*id) else {
                continue;
            };
            let Some(row) = self.items.stat.table.get(item.base_item) else {
                continue;
            };
            if item.non_equippable || !row.allows(slots::RIGHT_WEAPON) || row.ranged != ranged {
                continue;
            }
            let score = row.damage_halves();
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, *id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Whether `id` is remains that can be looted (ADR-0025 amendment 4): a
    /// creature that is dead, not a party member, with something in its pack.
    /// The body is the container; no entity is made.
    #[must_use]
    pub fn has_remains(&self, id: EntityId) -> bool {
        self.is_body(id)
            && (self
                .items
                .store
                .inventory(id)
                .iter()
                .any(|item| self.items.store.get(*item).is_some_and(|i| i.droppable))
                || !self.worn_droppables(id).is_empty())
    }

    /// Whether `id` is a dead creature outside the party.
    fn is_body(&self, id: EntityId) -> bool {
        self.entities
            .get(&id)
            .is_some_and(|e| e.kind == EntityKind::Creature)
            && self.is_dead(id)
            && !self.control.in_party(id)
    }

    /// The worn items a body gives up, in slot order (ADR-0025 amendment 7).
    fn worn_droppables(&self, id: EntityId) -> Vec<ItemId> {
        self.items
            .store
            .equipment(id)
            .into_iter()
            .filter(|(_, item)| self.items.store.get(*item).is_some_and(|i| i.droppable))
            .map(|(_, item)| item)
            .collect()
    }

    /// Moves a dead body's droppable worn items into its pack, behind what
    /// is there: the moment it is opened, looted or faded (ADR-0025
    /// amendment 7). A move with no event and no hook, as the bag's is. A
    /// party member or the living give up nothing.
    pub(crate) fn release_remains(&mut self, id: EntityId) {
        // A body with nothing to give still loses what it does not give up, or its fade
        // would carry the pack into a bag (ADR-0025 amendment 10).
        if !self.is_body(id) {
            return;
        }
        let kept: Vec<ItemId> = self
            .items
            .store
            .inventory(id)
            .iter()
            .copied()
            .filter(|item| self.items.store.get(*item).is_some_and(|i| !i.droppable))
            .collect();
        for item in kept {
            self.destroy_item(item);
        }
        for item in self.worn_droppables(id) {
            self.add_to_inventory(item, id);
        }
    }

    /// Records the contents of a container an interaction opened
    /// (ADR-0025 decision 5): ids and counts, no transfer.
    pub(crate) fn note_container_opened(&mut self, container: EntityId, actor: EntityId) {
        self.release_remains(container);
        self.push_container_opened(container, actor, false);
        let tick = self.tick().0;
        let items: Vec<(ItemId, i32, u32)> = self
            .items
            .store
            .inventory(container)
            .iter()
            .filter_map(|id| {
                let i = self.items.store.get(*id)?;
                Some((*id, i.base_item, i.stack_size))
            })
            .collect();
        let stats = &mut self.items.stats;
        stats.containers_opened += 1;
        stats.container_items_listed += items.len() as u64;
        if stats.container_log.len() < CONTAINER_LOG_CAPACITY {
            stats.container_log.push(ContainerOpened {
                tick,
                container,
                actor,
                items,
            });
        }
    }
}
