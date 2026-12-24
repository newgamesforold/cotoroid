// SPDX-License-Identifier: GPL-3.0-or-later

//! IFO: module information (typed view over a [`Gff`]).
//!
//! The `module.ifo` of a module names its areas and says where the party
//! enters: `Mod_Entry_Area`, `Mod_Entry_X`/`Y`/`Z` and `Mod_Entry_Dir_X`/`Y`.
//! The entry fields are the ones KotOR.js reads (`src/module/Module.ts`
//! lines 273-278, commit 002dfe03); the labels agree with reone
//! (`include/reone/resource/parser/gff/ifo.h`, commit 9417f636) and xoreos
//! (commit 6774724d).
//!
//! Required: the entry area, position and direction, and the `Mod_Area_list`
//! list (which may be empty) whose entries each need an `Area_Name`. The
//! `Mod_Tag` and `Mod_Name` fields are optional. The whole root struct is
//! kept in [`Ifo::fields`].

use crate::gff::{Gff, LocString, Struct};
use crate::gffview::{
    ViewError, ViewNote, ViewNoteKind, check_file_type, note, opt_locstring, opt_string, req_f32,
    req_list, req_resref_lower,
};

/// A parsed IFO.
#[derive(Debug, Clone, PartialEq)]
pub struct Ifo {
    /// `Mod_Entry_Area`, lowercase. Empty when the field is an empty resref
    /// (with a [`ViewNoteKind::EmptyTemplate`] note).
    pub entry_area: String,
    /// `Mod_Entry_X`, `Mod_Entry_Y`, `Mod_Entry_Z`.
    pub entry_position: [f32; 3],
    /// `Mod_Entry_Dir_X`, `Mod_Entry_Dir_Y`.
    pub entry_direction: [f32; 2],
    /// `Mod_Area_list[].Area_Name`, lowercase, in file order. An entry whose
    /// name is an empty resref is kept as an empty string.
    pub areas: Vec<String>,
    /// `Mod_Tag`.
    pub tag: Option<String>,
    /// `Mod_Name`.
    pub name: Option<LocString>,
    /// The root struct (unknown fields kept).
    pub fields: Struct,
    /// Non-fatal observations.
    pub notes: Vec<ViewNote>,
}

const CONTEXT: &str = "IFO";

impl Ifo {
    /// Read an IFO view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`ViewError`] when a required field is missing or has the wrong type. A
    /// file type other than `IFO ` is only a note.
    pub fn from_gff(gff: &Gff) -> Result<Self, ViewError> {
        let mut notes = Vec::new();
        check_file_type(gff, *b"IFO ", CONTEXT, &mut notes);
        let r = &gff.root;
        let entry_area = req_resref_lower(r, "Mod_Entry_Area", CONTEXT)?.unwrap_or_else(|| {
            note(&mut notes, CONTEXT, ViewNoteKind::EmptyTemplate);
            String::new()
        });
        let entry_position = [
            req_f32(r, "Mod_Entry_X", CONTEXT)?,
            req_f32(r, "Mod_Entry_Y", CONTEXT)?,
            req_f32(r, "Mod_Entry_Z", CONTEXT)?,
        ];
        let entry_direction = [
            req_f32(r, "Mod_Entry_Dir_X", CONTEXT)?,
            req_f32(r, "Mod_Entry_Dir_Y", CONTEXT)?,
        ];
        let mut areas = Vec::new();
        for (i, entry) in req_list(r, "Mod_Area_list", CONTEXT)?.iter().enumerate() {
            let ctx = format!("Mod_Area_list[{i}]");
            areas.push(req_resref_lower(entry, "Area_Name", &ctx)?.unwrap_or_default());
        }
        Ok(Self {
            entry_area,
            entry_position,
            entry_direction,
            areas,
            tag: opt_string(r, "Mod_Tag", CONTEXT)?,
            name: opt_locstring(r, "Mod_Name", CONTEXT)?,
            fields: r.clone(),
            notes,
        })
    }
}
