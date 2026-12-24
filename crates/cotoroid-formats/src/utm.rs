// SPDX-License-Identifier: GPL-3.0-or-later

//! UTM: store templates (typed view over a [`Gff`]).
//!
//! A UTM describes one merchant: what it stocks, how it prices what it sells
//! and buys, and what it will trade. The labels follow reone
//! (`include/reone/resource/parser/gff/utm.h`, `UTM_ItemList`, commit
//! 9417f636), KotOR.js (`ModuleStore`, commit 002dfe03) and the public
//! format notes of PyKotor (which says bit 0 of `BuySellFlag` is "the store
//! buys" and bit 1 "the store sells"; the two engines above only carry the
//! number).
//!
//! | label | type | use |
//! |-------|------|-----|
//! | `ResRef` | CResRef | the template's own name |
//! | `Tag` | CExoString | script tag (the name `GetObjectByTag` finds the store by) |
//! | `MarkUp` | INT | percentage added when the store sells |
//! | `MarkDown` | INT | percentage the store pays when it buys |
//! | `BuySellFlag` | BYTE | bit 0 the store buys, bit 1 the store sells |
//! | `OnOpenStore` | CResRef | script run when the store opens |
//! | `ItemList` | List | the stock: `InventoryRes` (CResRef), `Infinite` (BYTE), `Repos_PosX`, `Repos_Posy` |
//!
//! Every field is optional. One with an unexpected wire type is dropped with a
//! [`ViewNoteKind::UnexpectedFieldType`] note; a stock entry without a usable
//! `InventoryRes` is kept as an entry with no template and the entry's own
//! fields (a saved store carries whole items, like a creature's `ItemList`).
//! The whole root struct is kept in [`Utm::fields`]. The localized name is
//! not read: the core never shows text.

use crate::gff::{Gff, Struct, Value};
use crate::gffview::{ViewNote, ViewNoteKind, check_file_type, note};

/// One `ItemList` entry of a store.
#[derive(Debug, Clone, PartialEq)]
pub struct UtmItem {
    /// `InventoryRes`, lowercase; `None` when absent or empty (a saved
    /// store's entry carries the item's own fields instead).
    pub resref: Option<String>,
    /// `Infinite` (nonzero is true): the store never runs out of it.
    pub infinite: bool,
    /// The entry's struct, whole (the item's own fields in a save).
    pub fields: Struct,
}

/// A parsed UTM.
#[derive(Debug, Clone, PartialEq)]
pub struct Utm {
    /// `ResRef`, lowercase.
    pub resref: Option<String>,
    /// `Tag`, as stored.
    pub tag: Option<String>,
    /// `MarkUp`.
    pub mark_up: Option<i32>,
    /// `MarkDown`.
    pub mark_down: Option<i32>,
    /// `BuySellFlag`.
    pub buy_sell_flag: Option<u8>,
    /// `OnOpenStore`, lowercase.
    pub on_open_store: Option<String>,
    /// The stock, in file order.
    pub items: Vec<UtmItem>,
    /// The root struct (unknown fields kept).
    pub fields: Struct,
    /// Non-fatal observations.
    pub notes: Vec<ViewNote>,
}

const CONTEXT: &str = "utm";

/// Bit 0 of `BuySellFlag`: the store sells to the player (the player can buy).
pub const BUY_SELL_SELLS: u8 = 1;
/// Bit 1 of `BuySellFlag`: the store buys from the player (the player can sell).
pub const BUY_SELL_BUYS: u8 = 2;

fn lenient_int(s: &Struct, label: &str, notes: &mut Vec<ViewNote>) -> Option<i64> {
    let v = s.get(label)?;
    let parsed = v.as_integer().and_then(|n| i64::try_from(n).ok());
    if parsed.is_none() {
        note(notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
    }
    parsed
}

fn lenient_resref(s: &Struct, label: &str, notes: &mut Vec<ViewNote>) -> Option<String> {
    match s.get(label) {
        Some(Value::ResRef(r)) if !r.is_empty() => Some(r.as_str().to_ascii_lowercase()),
        Some(Value::ResRef(_)) | None => None,
        Some(_) => {
            note(notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
            None
        }
    }
}

impl Utm {
    /// Read a store template from a parsed GFF. A file type other than
    /// `UTM ` is only a note.
    #[must_use]
    pub fn from_gff(gff: &Gff) -> Self {
        let mut notes = Vec::new();
        check_file_type(gff, *b"UTM ", CONTEXT, &mut notes);
        let mut utm = Self::from_struct(&gff.root);
        notes.append(&mut utm.notes);
        utm.notes = notes;
        utm
    }

    /// Read a store from any struct that has the store fields (a template's
    /// root, or a store struct inside a save).
    #[must_use]
    pub fn from_struct(r: &Struct) -> Self {
        let mut notes = Vec::new();
        let tag = match r.get("Tag") {
            Some(Value::ExoString(t)) => Some(t.clone()),
            Some(_) => {
                note(&mut notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
                None
            }
            None => None,
        };
        let mark_up = lenient_int(r, "MarkUp", &mut notes).and_then(|v| i32::try_from(v).ok());
        let mark_down = lenient_int(r, "MarkDown", &mut notes).and_then(|v| i32::try_from(v).ok());
        let buy_sell_flag =
            lenient_int(r, "BuySellFlag", &mut notes).and_then(|v| u8::try_from(v).ok());
        let items = match r.get("ItemList") {
            Some(Value::List(list)) => list
                .iter()
                .map(|e| {
                    let mut entry_notes = Vec::new();
                    let item = UtmItem {
                        resref: lenient_resref(e, "InventoryRes", &mut entry_notes),
                        infinite: lenient_int(e, "Infinite", &mut entry_notes)
                            .is_some_and(|v| v != 0),
                        fields: e.clone(),
                    };
                    notes.append(&mut entry_notes);
                    item
                })
                .collect(),
            Some(_) => {
                note(&mut notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
                Vec::new()
            }
            None => Vec::new(),
        };
        Self {
            resref: lenient_resref(r, "ResRef", &mut notes),
            tag,
            mark_up,
            mark_down,
            buy_sell_flag,
            on_open_store: lenient_resref(r, "OnOpenStore", &mut notes),
            items,
            fields: r.clone(),
            notes,
        }
    }

    /// Whether the store buys from the player (`BuySellFlag` bit 1).
    #[must_use]
    pub fn buys(&self) -> bool {
        self.buy_sell_flag.unwrap_or(0) & BUY_SELL_BUYS != 0
    }

    /// Whether the store sells to the player (`BuySellFlag` bit 0).
    #[must_use]
    pub fn sells(&self) -> bool {
        self.buy_sell_flag.unwrap_or(0) & BUY_SELL_SELLS != 0
    }
}
