// SPDX-License-Identifier: GPL-3.0-or-later

//! UTI: item templates (typed view over a [`Gff`]).
//!
//! A UTI describes one item: its base item row (`baseitems.2da`), its tag,
//! how many it stands for, its charges and its flags. The same fields appear
//! inline in the item structs of saved games (a creature's or container's
//! `ItemList` in a save carries the whole item, not a resref), so the view
//! can be read from a whole file ([`Uti::from_gff`]) or from any struct that
//! has the fields ([`Uti::from_struct`]).
//!
//! | label | type | use |
//! |-------|------|-----|
//! | `BaseItem` | INT | row of `baseitems.2da` (**required**) |
//! | `TemplateResRef` | CResRef | the template's own name |
//! | `Tag` | CExoString | script tag |
//! | `StackSize` | WORD | how many the item stands for |
//! | `Charges` | BYTE | charges left |
//! | `Plot` | BYTE | plot item flag |
//! | `Identified` | BYTE | identified flag |
//! | `Stolen` | BYTE | stolen flag |
//! | `PropertiesList` | List | item properties (counted, not decoded) |
//! | `Cost`, `AddCost` | DWORD | the stored value and what the properties add (stores) |
//! | `LocalizedName`, `Description`, `DescIdentified` | CExoLocString | the item's name and its two descriptions, kept as read (strref plus embedded substrings) |
//!
//! Labels follow reone (`include/reone/resource/parser/gff/uti.h`, commit
//! 9417f636, and `Item::loadUTI`) and xoreos (commit 6774724d). Only
//! `BaseItem` is required; every other field the view reads is optional, and
//! one with an unexpected wire type is dropped with a
//! [`ViewNoteKind::UnexpectedFieldType`] note. The labels of the optional
//! fields that were absent are listed in [`Uti::missing`], so a loader can
//! count them. The whole struct is kept in [`Uti::fields`].

use crate::gff::{Gff, LocString, Struct, Value};
use crate::gffview::{
    ViewError, ViewNote, ViewNoteKind, check_file_type, note, opt_resref_lower, req_int,
};

/// The optional labels whose absence [`Uti::missing`] reports, in the order
/// they are listed there.
pub const OPTIONAL_LABELS: [&str; 6] = [
    "Tag",
    "StackSize",
    "Charges",
    "Plot",
    "Identified",
    "PropertiesList",
];

/// A parsed UTI.
#[derive(Debug, Clone, PartialEq)]
pub struct Uti {
    /// `TemplateResRef`, lowercase; `None` when absent or empty (an item
    /// struct inside a save has none).
    pub resref: Option<String>,
    /// `Tag`, as stored.
    pub tag: Option<String>,
    /// `BaseItem`: the row of `baseitems.2da`.
    pub base_item: i32,
    /// `StackSize`.
    pub stack_size: Option<u32>,
    /// `Charges`.
    pub charges: Option<i32>,
    /// `Plot` (nonzero is true).
    pub plot: Option<bool>,
    /// `Identified` (nonzero is true).
    pub identified: Option<bool>,
    /// `Stolen` (nonzero is true).
    pub stolen: Option<bool>,
    /// `Cost` (the stored base value of the item).
    pub cost: Option<u32>,
    /// `AddCost` (the value the item's properties add).
    pub add_cost: Option<u32>,
    /// `ModelVariation` (or `BodyVariation` fallback), positive `1..=255`.
    pub model_variation: Option<u8>,
    /// `TextureVar` (the texture variation of a body item: the two-digit
    /// number appended to the appearance row's body texture), positive
    /// `1..=255`.
    pub texture_variation: Option<u8>,
    /// `LocalizedName`: the item's name, as stored.
    pub name: Option<LocString>,
    /// `Description`: the description shown while the item is not
    /// identified, as stored.
    pub description: Option<LocString>,
    /// `DescIdentified`: the description shown once the item is identified,
    /// as stored.
    pub desc_identified: Option<LocString>,
    /// The number of entries of `PropertiesList` (the entries are not
    /// decoded).
    pub property_count: usize,
    /// Which of [`OPTIONAL_LABELS`] were absent (or dropped for their wire
    /// type), in that order.
    pub missing: Vec<&'static str>,
    /// The whole struct (unknown fields kept).
    pub fields: Struct,
    /// Non-fatal observations.
    pub notes: Vec<ViewNote>,
}

const CONTEXT: &str = "uti";

/// An integer field read leniently: absent is `None`; a value of another
/// wire type, or one that does not fit, is `None` with a note.
fn lenient_int(s: &Struct, label: &str, notes: &mut Vec<ViewNote>) -> Option<i64> {
    let v = s.get(label)?;
    let parsed = v.as_integer().and_then(|n| i64::try_from(n).ok());
    if parsed.is_none() {
        note(notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
    }
    parsed
}

/// A `CExoLocString` field read leniently: absent is `None`; a value of
/// another wire type is `None` with a note.
fn lenient_loc(s: &Struct, label: &str, notes: &mut Vec<ViewNote>) -> Option<LocString> {
    match s.get(label)? {
        Value::LocString(l) => Some(l.clone()),
        _ => {
            note(notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
            None
        }
    }
}

impl Uti {
    /// Read an item template from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`ViewError`] when `BaseItem` is missing, has a non-integer type, or
    /// does not fit a 32-bit signed integer. A file type other than `UTI `
    /// is only a note.
    pub fn from_gff(gff: &Gff) -> Result<Self, ViewError> {
        let mut notes = Vec::new();
        check_file_type(gff, *b"UTI ", CONTEXT, &mut notes);
        let mut uti = Self::from_struct(&gff.root)?;
        notes.append(&mut uti.notes);
        uti.notes = notes;
        Ok(uti)
    }

    /// Read an item from any struct that has the item fields (a template's
    /// root, or an item struct inside a save).
    ///
    /// # Errors
    ///
    /// As [`Uti::from_gff`].
    pub fn from_struct(r: &Struct) -> Result<Self, ViewError> {
        let mut notes = Vec::new();
        let base = req_int(r, "BaseItem", CONTEXT)?;
        let base_item = i32::try_from(base).map_err(|_| ViewError::WrongType {
            context: CONTEXT.to_owned(),
            field: "BaseItem",
            expected: "int32",
            found: "integer out of range",
        })?;
        let resref = match opt_resref_lower(r, "TemplateResRef", CONTEXT) {
            Ok(v) => v,
            Err(_) => {
                note(&mut notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
                None
            }
        };
        let tag = match r.get("Tag") {
            Some(Value::ExoString(t)) => Some(t.clone()),
            Some(_) => {
                note(&mut notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
                None
            }
            None => None,
        };
        let stack_size =
            lenient_int(r, "StackSize", &mut notes).and_then(|v| u32::try_from(v).ok());
        let charges = lenient_int(r, "Charges", &mut notes).and_then(|v| i32::try_from(v).ok());
        let plot = lenient_int(r, "Plot", &mut notes).map(|v| v != 0);
        let identified = lenient_int(r, "Identified", &mut notes).map(|v| v != 0);
        let stolen = lenient_int(r, "Stolen", &mut notes).map(|v| v != 0);
        let cost = lenient_int(r, "Cost", &mut notes).and_then(|v| u32::try_from(v).ok());
        let add_cost = lenient_int(r, "AddCost", &mut notes).and_then(|v| u32::try_from(v).ok());
        let var_val = if r.get("ModelVariation").is_some() {
            lenient_int(r, "ModelVariation", &mut notes)
        } else if r.get("BodyVariation").is_some() {
            lenient_int(r, "BodyVariation", &mut notes)
        } else {
            None
        };
        let model_variation = var_val
            .and_then(|v| u8::try_from(v).ok())
            .filter(|v| *v > 0);
        let texture_variation = lenient_int(r, "TextureVar", &mut notes)
            .and_then(|v| u8::try_from(v).ok())
            .filter(|v| *v > 0);
        let name = lenient_loc(r, "LocalizedName", &mut notes);
        let description = lenient_loc(r, "Description", &mut notes);
        let desc_identified = lenient_loc(r, "DescIdentified", &mut notes);
        let (property_count, properties_ok) = match r.get("PropertiesList") {
            Some(Value::List(l)) => (l.len(), true),
            Some(_) => {
                note(&mut notes, CONTEXT, ViewNoteKind::UnexpectedFieldType);
                (0, false)
            }
            None => (0, false),
        };
        let present = [
            tag.is_some(),
            stack_size.is_some(),
            charges.is_some(),
            plot.is_some(),
            identified.is_some(),
            properties_ok,
        ];
        let missing = OPTIONAL_LABELS
            .iter()
            .zip(present)
            .filter(|(_, p)| !p)
            .map(|(l, _)| *l)
            .collect();
        Ok(Self {
            resref,
            tag,
            base_item,
            stack_size,
            charges,
            plot,
            identified,
            stolen,
            cost,
            add_cost,
            model_variation,
            texture_variation,
            name,
            description,
            desc_identified,
            property_count,
            missing,
            fields: r.clone(),
            notes,
        })
    }
}
