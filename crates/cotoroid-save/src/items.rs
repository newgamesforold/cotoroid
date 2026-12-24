// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed item structs of a save (ADR-0025 amendment 1, `specs/saves.md`).
//!
//! A saved item is a whole item struct (a UTI's fields inline, usually with
//! no template resref). They appear in four places: `INVENTORY.res` (the
//! party's pack), the `ItemList` and `Equip_ItemList` of the player in
//! `Mod_PlayerList`, and of every creature and container of the saved GIT.
//! This module reads a list of such structs into [`SavedItem`]s through
//! `Uti::from_struct`; what the world does with them is the core's loader
//! (`cotoroid-core` `items/saved.rs`).
//!
//! A save is untrusted input: a list longer than [`MAX_SAVED_ITEMS`] is cut
//! (and counted in [`SavedItemList::truncated`]), an entry without a usable
//! `BaseItem` is dropped (and counted in [`SavedItemList::unusable`]), and
//! nothing panics.

use cotoroid_formats::gff::{Gff, Struct};
use cotoroid_formats::uti::Uti;

use crate::container::TYPE_RES;
use crate::error::{FileKind, SaveError};
use crate::savegame::SaveGame;

/// Most item structs read from one list (the original's largest inventory
/// in the owner's saves is far below this; the limit only bounds a hostile
/// file).
pub const MAX_SAVED_ITEMS: usize = 4096;

/// One item struct of a save.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedItem {
    /// The struct id: for an `Equip_ItemList` entry the slot **flag**
    /// (`1 << slot`); 0 for an inventory entry.
    pub struct_id: u32,
    /// `Dropable` of the list entry, when present.
    pub droppable: Option<bool>,
    /// The item's fields.
    pub uti: Uti,
}

/// A list of saved items and what was dropped on the way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedItemList {
    /// The usable entries, in list order.
    pub items: Vec<SavedItem>,
    /// Entries without a usable `BaseItem`.
    pub unusable: usize,
    /// Entries beyond [`MAX_SAVED_ITEMS`] that were not read.
    pub truncated: usize,
}

impl SavedItemList {
    /// Reads a list of item structs.
    #[must_use]
    pub fn from_structs(list: &[Struct]) -> Self {
        let mut out = Self::default();
        for (i, s) in list.iter().enumerate() {
            if i >= MAX_SAVED_ITEMS {
                out.truncated = list.len() - MAX_SAVED_ITEMS;
                break;
            }
            match Uti::from_struct(s) {
                Ok(uti) => out.items.push(SavedItem {
                    struct_id: s.id,
                    droppable: s.get_integer("Dropable").map(|v| v != 0),
                    uti,
                }),
                Err(_) => out.unusable += 1,
            }
        }
        out
    }

    /// Reads the list `label` of a struct (a creature's `ItemList`, ...);
    /// empty when absent.
    #[must_use]
    pub fn from_label(s: &Struct, label: &str) -> Self {
        Self::from_structs(s.get_list(label).unwrap_or(&[]))
    }

    /// Whether the list holds nothing, usable or not.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.unusable == 0 && self.truncated == 0
    }
}

impl SaveGame {
    /// The items of `INVENTORY.res`, when the file is present.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if `INVENTORY.res` cannot be read or is not a GFF.
    pub fn inventory_items(&self) -> Result<Option<SavedItemList>, SaveError> {
        let Some(i) = self.find("inventory", TYPE_RES) else {
            return Ok(None);
        };
        let bytes = self.read_entry(i)?;
        let gff = Gff::parse(&bytes).map_err(|source| SaveError::Gff {
            file: FileKind::SaveGame,
            source,
        })?;
        Ok(Some(SavedItemList::from_label(&gff.root, "ItemList")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::Value;

    fn item(id: u32, base: Option<i32>) -> Struct {
        let mut s = Struct::new(id);
        if let Some(b) = base {
            s.push("BaseItem", Value::Int(b));
        }
        s.push("Tag", Value::ExoString("T".into()));
        s
    }

    #[test]
    fn usable_entries_keep_their_slot_flag_and_unusable_ones_are_counted() {
        let mut dropable = item(0x10, Some(3));
        dropable.push("Dropable", Value::Byte(0));
        let list = SavedItemList::from_structs(&[dropable, item(0, None), item(0x2, Some(9))]);
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.unusable, 1);
        assert_eq!(list.items[0].struct_id, 0x10);
        assert_eq!(list.items[0].droppable, Some(false));
        assert_eq!(list.items[0].uti.base_item, 3);
        assert_eq!(list.items[1].droppable, None);
        assert!(!list.is_empty());
        assert!(SavedItemList::from_structs(&[]).is_empty());
    }

    #[test]
    fn a_hostile_list_is_cut_at_the_limit() {
        let many: Vec<Struct> = (0..MAX_SAVED_ITEMS + 7).map(|_| item(0, Some(1))).collect();
        let list = SavedItemList::from_structs(&many);
        assert_eq!(list.items.len(), MAX_SAVED_ITEMS);
        assert_eq!(list.truncated, 7);
    }
}
