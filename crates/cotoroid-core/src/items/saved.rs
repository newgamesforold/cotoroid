// SPDX-License-Identifier: GPL-3.0-or-later

//! Saved inventories (ADR-0025 amendment 1, ADR-0021 decision 3).
//!
//! A save start has three item sources the module load does not read:
//!
//! * `INVENTORY.res` of `SAVEGAME.sav`: the party's pack. It becomes the
//!   **player's pack**, in file order (the party is the player alone until
//!   the party session, so there is no one else to hold it).
//! * the player's own `ItemList`, appended to the pack after it (a save
//!   normally has none);
//! * the player's `Equip_ItemList`: the player's **equipment**. The struct
//!   id is the slot flag (`1 << slot`, as for creatures at module load); a
//!   struct id that is not one slot puts the item in the first slot its base
//!   item allows; an item whose slot is taken, or that has none, goes to the
//!   pack (all counted).
//!
//! The items of the saved GIT's creatures and containers are read by the
//! module load itself (`items/load.rs`: an instance's inline list replaces
//! the template's), so they are not repeated here. Nothing is an error: a
//! save is untrusted input and everything that cannot be placed is counted.
//!
//! Companions' items (`AVAILNPC*.utc`) wait for the party session.

use cotoroid_save::SavedItemList;

use super::{Item, ItemLocation, slots};
use crate::world::World;

/// What applying the saved player items did (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedItemsReport {
    /// The save has an `INVENTORY.res` (readable).
    pub inventory_res: bool,
    /// Entries read from `INVENTORY.res`.
    pub inventory_res_entries: usize,
    /// Entries of the player's own `ItemList`.
    pub player_pack_entries: usize,
    /// Entries of the player's `Equip_ItemList`.
    pub player_equip_entries: usize,
    /// Items now in the player's pack from those lists.
    pub pack_items: usize,
    /// Of the equipment entries, how many ended up equipped.
    pub equipped: usize,
    /// Equipment entries whose struct id is not one slot (the first allowed
    /// slot was used).
    pub slot_inferred: usize,
    /// Equipment entries put in the pack because the slot was taken or no
    /// slot could take them.
    pub equip_unplaceable: usize,
    /// Entries without a usable `BaseItem`, over all lists.
    pub unusable: usize,
    /// Entries beyond the reader's limit, over all lists.
    pub truncated: usize,
    /// Items whose base item has no `baseitems.2da` row.
    pub unknown_base_item: usize,
    /// No player to hold the items.
    pub no_player: bool,
}

/// Puts the saved player items in the world (see the module docs).
pub fn apply_player_items(
    world: &mut World,
    inventory_res: Option<&SavedItemList>,
    player_pack: &SavedItemList,
    player_equip: &SavedItemList,
) -> SavedItemsReport {
    let mut r = SavedItemsReport::default();
    for l in [Some(player_pack), Some(player_equip), inventory_res]
        .into_iter()
        .flatten()
    {
        r.unusable += l.unusable;
        r.truncated += l.truncated;
    }
    r.inventory_res = inventory_res.is_some();
    r.inventory_res_entries = inventory_res.map_or(0, |l| l.items.len());
    r.player_pack_entries = player_pack.items.len();
    r.player_equip_entries = player_equip.items.len();
    let Some(player) = world.player() else {
        r.no_player = true;
        return r;
    };
    // Equipment first, so a taken slot is known when a duplicate comes
    // (the order `ItemLoader::load_object` uses).
    for saved in &player_equip.items {
        let mut item = Item::from_uti(&saved.uti, ItemLocation::Inventory(player));
        name_upgrades(world, &mut item);
        item.droppable = saved.droppable.unwrap_or(true);
        note_base(world, &item, &mut r);
        let mask = world
            .items
            .stat
            .table
            .get(item.base_item)
            .map_or(0, |row| row.equipable_slots);
        let slot = match slots::slot_of_flag(saved.struct_id) {
            Some(s) => Some(s),
            None => {
                let inferred = slots::first_slot(mask);
                if inferred.is_some() {
                    r.slot_inferred += 1;
                }
                inferred
            }
        };
        match slot {
            Some(s) if world.items.store.equipped(player, s).is_none() => {
                item.location = ItemLocation::Equipped {
                    owner: player,
                    slot: s,
                };
                world.items.store.insert(item);
                r.equipped += 1;
            }
            _ => {
                r.equip_unplaceable += 1;
                world.items.store.insert(item);
                r.pack_items += 1;
            }
        }
    }
    for saved in inventory_res
        .into_iter()
        .flat_map(|l| l.items.iter())
        .chain(&player_pack.items)
    {
        let mut item = Item::from_uti(&saved.uti, ItemLocation::Inventory(player));
        name_upgrades(world, &mut item);
        item.droppable = saved.droppable.unwrap_or(true);
        note_base(world, &item, &mut r);
        world.items.store.insert(item);
        r.pack_items += 1;
    }
    r
}

fn note_base(world: &World, item: &Item, r: &mut SavedItemsReport) {
    let table = &world.items.stat.table;
    if !table.is_empty() && table.get(item.base_item).is_none() {
        r.unknown_base_item += 1;
    }
}

/// Gives the upgrades an item's `Upgrades` mask restored their templates.
fn name_upgrades(world: &World, item: &mut Item) {
    if item.upgrades.is_empty() {
        return;
    }
    let stat = &world.items.stat;
    super::upgrades::name_installed(&mut item.upgrades, stat.table.upgrades(), &|t| {
        stat.templates.get(t).map(|u| u.base_item)
    });
}
