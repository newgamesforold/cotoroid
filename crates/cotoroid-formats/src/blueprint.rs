// SPDX-License-Identifier: GPL-3.0-or-later

//! Object blueprints (UTC, UTP, UTD, UTW, UTT, UTS, UTE, UTM): a typed view of
//! the template fields a module loader needs.
//!
//! All eight templates are GFFs that share a handful of fields: the resref the
//! template is stored under (`TemplateResRef`; stores use `ResRef`), a `Tag`
//! and a localized name. Beyond that this view reads the one field that picks
//! the visual (an appearance or generic-type row), and for triggers and
//! encounters the `Geometry` polygon. The whole struct is kept in
//! [`Blueprint::fields`] for everything else.
//!
//! | kind | file type | appearance field | name field |
//! |------|-----------|------------------|------------|
//! | UTC | `UTC ` | `Appearance_Type` (required) | `FirstName` |
//! | UTP | `UTP ` | `Appearance` (required) | `LocName` |
//! | UTD | `UTD ` | `GenericType` (required) | `LocName` |
//! | UTW | `UTW ` | `Appearance` (optional) | `LocalizedName` |
//! | UTT | `UTT ` | none | `LocalizedName` |
//! | UTS | `UTS ` | none | `LocName` |
//! | UTE | `UTE ` | none | `LocalizedName` |
//! | UTM | `UTM ` | none | `LocName` |
//!
//! The name is the first of `LocalizedName`, `LocName`, `FirstName` that is
//! present. Labels follow reone (`include/reone/resource/parser/gff/ut*.h`,
//! commit 9417f636) and xoreos (commit 6774724d).

use crate::gff::{Gff, LocString, Struct};
use crate::gffview::{
    ViewError, ViewNote, ViewNoteKind, check_file_type, note, opt_int, opt_list, opt_locstring,
    opt_resref_lower, opt_string, req_f32, req_int,
};

/// The template kinds a blueprint view reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlueprintKind {
    /// `UTC `, creature.
    Utc,
    /// `UTP `, placeable.
    Utp,
    /// `UTD `, door.
    Utd,
    /// `UTW `, waypoint.
    Utw,
    /// `UTT `, trigger.
    Utt,
    /// `UTS `, sound.
    Uts,
    /// `UTE `, encounter.
    Ute,
    /// `UTM `, store (merchant).
    Utm,
}

impl BlueprintKind {
    /// The GFF file-type tag, for example `b"UTC "`.
    #[must_use]
    pub fn file_type(self) -> [u8; 4] {
        match self {
            Self::Utc => *b"UTC ",
            Self::Utp => *b"UTP ",
            Self::Utd => *b"UTD ",
            Self::Utw => *b"UTW ",
            Self::Utt => *b"UTT ",
            Self::Uts => *b"UTS ",
            Self::Ute => *b"UTE ",
            Self::Utm => *b"UTM ",
        }
    }

    /// The lowercase resource extension, for example `"utc"`.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Utc => "utc",
            Self::Utp => "utp",
            Self::Utd => "utd",
            Self::Utw => "utw",
            Self::Utt => "utt",
            Self::Uts => "uts",
            Self::Ute => "ute",
            Self::Utm => "utm",
        }
    }

    fn resref_label(self) -> &'static str {
        match self {
            Self::Utm => "ResRef",
            _ => "TemplateResRef",
        }
    }
}

/// A parsed blueprint.
#[derive(Debug, Clone, PartialEq)]
pub struct Blueprint {
    /// Which template this is.
    pub kind: BlueprintKind,
    /// `TemplateResRef` (UTM: `ResRef`), lowercase; `None` when absent or
    /// empty.
    pub resref: Option<String>,
    /// `Tag`, as stored.
    pub tag: Option<String>,
    /// The first present of `LocalizedName`, `LocName`, `FirstName`.
    pub name: Option<LocString>,
    /// The talk-table reference of [`Blueprint::name`].
    pub name_strref: Option<u32>,
    /// UTC: `Appearance_Type` (required); UTP: `Appearance` (required); UTD:
    /// `GenericType` (required); UTW: `Appearance` (optional); others `None`.
    pub appearance: Option<i64>,
    /// The `Geometry` list if the template has one (`PointX`/`PointY`/`PointZ`
    /// or `X`/`Y`/`Z`, as stored), else empty.
    pub geometry: Vec<[f32; 3]>,
    /// The whole struct (unknown fields kept).
    pub fields: Struct,
    /// Non-fatal observations.
    pub notes: Vec<ViewNote>,
}

const NAME_LABELS: [&str; 3] = ["LocalizedName", "LocName", "FirstName"];

impl Blueprint {
    /// Read a blueprint view of the given `kind` from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`ViewError`] when a required field (see [`Blueprint::appearance`]) is
    /// missing, or a field this view reads has the wrong type. A file type
    /// other than the kind's is only a note.
    pub fn from_gff(gff: &Gff, kind: BlueprintKind) -> Result<Self, ViewError> {
        let ctx = kind.extension();
        let mut notes = Vec::new();
        check_file_type(gff, kind.file_type(), ctx, &mut notes);
        let r = &gff.root;

        let label = kind.resref_label();
        let resref = opt_resref_lower(r, label, ctx)?;
        if resref.is_none() && r.get(label).is_some() {
            note(&mut notes, ctx, ViewNoteKind::EmptyTemplate);
        }

        let name = match NAME_LABELS.iter().find(|l| r.get(l).is_some()) {
            Some(&l) => opt_locstring(r, l, ctx)?,
            None => None,
        };
        let name_strref = name.as_ref().and_then(|n| n.strref);

        let appearance = match kind {
            BlueprintKind::Utc => Some(req_int(r, "Appearance_Type", ctx)?),
            BlueprintKind::Utp => Some(req_int(r, "Appearance", ctx)?),
            BlueprintKind::Utd => Some(req_int(r, "GenericType", ctx)?),
            BlueprintKind::Utw => opt_int(r, "Appearance", ctx)?,
            _ => None,
        };

        let mut geometry = Vec::new();
        for (i, p) in opt_list(r, "Geometry", ctx)?.iter().enumerate() {
            let pctx = format!("{ctx}.Geometry[{i}]");
            geometry.push(if p.get("PointX").is_some() {
                [
                    req_f32(p, "PointX", &pctx)?,
                    req_f32(p, "PointY", &pctx)?,
                    req_f32(p, "PointZ", &pctx)?,
                ]
            } else {
                [
                    req_f32(p, "X", &pctx)?,
                    req_f32(p, "Y", &pctx)?,
                    req_f32(p, "Z", &pctx)?,
                ]
            });
        }

        Ok(Self {
            kind,
            resref,
            tag: opt_string(r, "Tag", ctx)?,
            name,
            name_strref,
            appearance,
            geometry,
            fields: r.clone(),
            notes,
        })
    }
}
