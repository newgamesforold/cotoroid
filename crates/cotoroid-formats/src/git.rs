// SPDX-License-Identifier: GPL-3.0-or-later

//! GIT: the dynamic object list of an area (typed view over a [`Gff`]).
//!
//! A `GIT ` file lists every instance placed in an area, one list per kind
//! (creatures, doors, placeables, waypoints, triggers, sounds, encounters,
//! stores, cameras) plus an `AreaProperties` struct. Each entry names its
//! blueprint (`TemplateResRef`; stores use `ResRef`), a position and, for most
//! kinds, an orientation. This view keeps the placement and keeps the whole
//! entry struct for everything else, so nothing is lost.
//!
//! Field labels follow the reference engines: reone
//! `include/reone/resource/parser/gff/git.h` (commit 9417f636) and
//! `src/libs/resource/parser/gff/git.cpp`; KotOR.js and xoreos (commit
//! 6774724d) read the same labels.
//!
//! # Placement per kind
//!
//! | kind | list label | position | orientation |
//! |------|------------|----------|-------------|
//! | creature, waypoint, store, trigger | `Creature List`, `WaypointList`, `StoreList`, `TriggerList` | `XPosition`, `YPosition`, `ZPosition` | `XOrientation`, `YOrientation` |
//! | door, placeable | `Door List`, `Placeable List` | `X`, `Y`, `Z` | `Bearing` |
//! | sound, encounter | `SoundList`, `Encounter List` | `XPosition`, `YPosition`, `ZPosition` | none |
//! | camera | `CameraList` | `Position` (vector) | `Orientation` (quaternion) |
//!
//! Required: the position fields and, except for cameras, the template field.
//! A missing list is an empty list. A missing orientation is reported as a
//! [`ViewNoteKind::MissingOrientation`] note, an empty template as
//! [`ViewNoteKind::EmptyTemplate`]. A list entry that is an empty struct (no
//! field at all, seen once in a KotOR II module) is skipped with a
//! [`ViewNoteKind::EmptyEntry`] note; the entries after it keep their list
//! index. The `Tag` of an entry is read leniently: a
//! tag of the wrong type is dropped with a
//! [`ViewNoteKind::UnexpectedFieldType`] note, as is a wrong-typed orientation.

use crate::gff::{Field, Gff, Struct, Value};
use crate::gffview::{
    ViewError, ViewNote, ViewNoteKind, check_file_type, lenient_string, note, opt_list, req_f32,
    req_resref_lower, req_vector,
};

/// The kinds of object a GIT lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GitKind {
    /// `Creature List`.
    Creature,
    /// `Door List`.
    Door,
    /// `Placeable List`.
    Placeable,
    /// `WaypointList`.
    Waypoint,
    /// `TriggerList`.
    Trigger,
    /// `SoundList`.
    Sound,
    /// `Encounter List`.
    Encounter,
    /// `StoreList`.
    Store,
    /// `CameraList`.
    Camera,
}

impl GitKind {
    /// Every kind in the fixed order used for [`Git::objects`] (this
    /// declaration order); the core numbers entities in it.
    pub const ALL: [GitKind; 9] = [
        GitKind::Creature,
        GitKind::Door,
        GitKind::Placeable,
        GitKind::Waypoint,
        GitKind::Trigger,
        GitKind::Sound,
        GitKind::Encounter,
        GitKind::Store,
        GitKind::Camera,
    ];

    /// The GFF list label of this kind.
    #[must_use]
    pub fn list_label(self) -> &'static str {
        match self {
            Self::Creature => "Creature List",
            Self::Door => "Door List",
            Self::Placeable => "Placeable List",
            Self::Waypoint => "WaypointList",
            Self::Trigger => "TriggerList",
            Self::Sound => "SoundList",
            Self::Encounter => "Encounter List",
            Self::Store => "StoreList",
            Self::Camera => "CameraList",
        }
    }

    /// Lowercase short name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Creature => "creature",
            Self::Door => "door",
            Self::Placeable => "placeable",
            Self::Waypoint => "waypoint",
            Self::Trigger => "trigger",
            Self::Sound => "sound",
            Self::Encounter => "encounter",
            Self::Store => "store",
            Self::Camera => "camera",
        }
    }

    /// The template field of this kind, or `None` for cameras.
    fn template_label(self) -> Option<&'static str> {
        match self {
            Self::Camera => None,
            Self::Store => Some("ResRef"),
            _ => Some("TemplateResRef"),
        }
    }
}

/// How an object is oriented, as stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GitOrientation {
    /// No orientation field present (or the kind has none).
    None,
    /// `Bearing` (radians about +Z): doors, placeables.
    Bearing(f32),
    /// `XOrientation`, `YOrientation` (a direction vector): creatures,
    /// waypoints, stores, triggers.
    Vector([f32; 2]),
    /// `Orientation` quaternion as stored in the GFF `Orientation` field:
    /// cameras.
    Quaternion([f32; 4]),
}

/// One entry of a GIT list.
#[derive(Debug, Clone, PartialEq)]
pub struct GitObject {
    /// Which list the entry came from.
    pub kind: GitKind,
    /// Index within its GIT list.
    pub index: usize,
    /// `TemplateResRef` (stores: `ResRef`), lowercase; `None` for cameras or
    /// when the field is empty.
    pub template: Option<String>,
    /// `Tag` when the entry has one (doors, triggers and waypoints do;
    /// creatures usually do not), as stored.
    pub tag: Option<String>,
    /// Creatures, waypoints, triggers, sounds, encounters, stores:
    /// `XPosition`/`YPosition`/`ZPosition`; doors, placeables: `X`/`Y`/`Z`;
    /// cameras: the `Position` vector.
    pub position: [f32; 3],
    /// The orientation, per kind.
    pub orientation: GitOrientation,
    /// Triggers: `Geometry` list `PointX`/`PointY`/`PointZ`; encounters:
    /// `Geometry` list `X`/`Y`/`Z`. As stored: relative to `position` in
    /// both. Empty otherwise.
    pub geometry: Vec<[f32; 3]>,
    /// Encounters: `SpawnPointList` `X`, `Y`, `Z`, `Orientation`. Empty
    /// otherwise.
    pub spawn_points: Vec<[f32; 4]>,
    /// The whole entry struct (unknown fields kept).
    pub fields: Struct,
}

/// A parsed GIT.
#[derive(Debug, Clone, PartialEq)]
pub struct Git {
    /// Every object, in [`GitKind::ALL`] order, then list order.
    pub objects: Vec<GitObject>,
    /// The `AreaProperties` struct, if present.
    pub area_properties: Option<Struct>,
    /// Root fields other than the nine lists and `AreaProperties`, in file
    /// order.
    pub other_fields: Vec<Field>,
    /// Non-fatal observations.
    pub notes: Vec<ViewNote>,
}

const CONTEXT: &str = "GIT";

impl Git {
    /// Read a GIT view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`ViewError`] when a list label has a non-list type, or a required
    /// field of an entry is missing or has the wrong type. A file type other
    /// than `GIT ` is only a note.
    pub fn from_gff(gff: &Gff) -> Result<Self, ViewError> {
        let mut notes = Vec::new();
        check_file_type(gff, *b"GIT ", CONTEXT, &mut notes);
        let root = &gff.root;
        let mut objects = Vec::new();
        for kind in GitKind::ALL {
            for (index, entry) in opt_list(root, kind.list_label(), CONTEXT)?
                .iter()
                .enumerate()
            {
                if entry.fields.is_empty() {
                    let ctx = format!("{}[{index}]", kind.list_label());
                    note(&mut notes, &ctx, ViewNoteKind::EmptyEntry);
                    continue;
                }
                objects.push(read_object(kind, index, entry, &mut notes)?);
            }
        }
        let area_properties = match root.get("AreaProperties") {
            None => None,
            Some(Value::Struct(s)) => Some((**s).clone()),
            Some(other) => {
                return Err(ViewError::WrongType {
                    context: CONTEXT.to_owned(),
                    field: "AreaProperties",
                    expected: "struct",
                    found: other.field_type().name(),
                });
            }
        };
        let other_fields = root
            .fields
            .iter()
            .filter(|f| {
                f.label != "AreaProperties"
                    && !GitKind::ALL.iter().any(|k| k.list_label() == f.label)
            })
            .cloned()
            .collect();
        Ok(Self {
            objects,
            area_properties,
            other_fields,
            notes,
        })
    }

    /// Number of objects of `kind`.
    #[must_use]
    pub fn count(&self, kind: GitKind) -> usize {
        self.of_kind(kind).count()
    }

    /// The objects of `kind`, in list order.
    pub fn of_kind(&self, kind: GitKind) -> impl Iterator<Item = &GitObject> {
        self.objects.iter().filter(move |o| o.kind == kind)
    }
}

fn read_object(
    kind: GitKind,
    index: usize,
    s: &Struct,
    notes: &mut Vec<ViewNote>,
) -> Result<GitObject, ViewError> {
    let ctx = format!("{}[{index}]", kind.list_label());
    let ctx = ctx.as_str();

    let template = match kind.template_label() {
        None => None,
        Some(label) => {
            let t = req_resref_lower(s, label, ctx)?;
            if t.is_none() {
                note(notes, ctx, ViewNoteKind::EmptyTemplate);
            }
            t
        }
    };
    let tag = lenient_string(s, "Tag", ctx, notes);
    let position = match kind {
        GitKind::Camera => req_vector(s, "Position", ctx)?,
        GitKind::Door | GitKind::Placeable => [
            req_f32(s, "X", ctx)?,
            req_f32(s, "Y", ctx)?,
            req_f32(s, "Z", ctx)?,
        ],
        _ => [
            req_f32(s, "XPosition", ctx)?,
            req_f32(s, "YPosition", ctx)?,
            req_f32(s, "ZPosition", ctx)?,
        ],
    };
    let orientation = match kind {
        GitKind::Door | GitKind::Placeable => match s.get("Bearing") {
            Some(Value::Float(b)) => GitOrientation::Bearing(*b),
            other => orientation_problem(other.is_some(), ctx, notes),
        },
        GitKind::Creature | GitKind::Waypoint | GitKind::Store | GitKind::Trigger => {
            match (s.get("XOrientation"), s.get("YOrientation")) {
                (Some(Value::Float(x)), Some(Value::Float(y))) => GitOrientation::Vector([*x, *y]),
                (x, y) => {
                    // Present-but-wrong-typed is a different observation from
                    // absent.
                    let wrong_type = [x, y]
                        .iter()
                        .any(|v| matches!(v, Some(v) if !matches!(v, Value::Float(_))));
                    orientation_problem(wrong_type, ctx, notes)
                }
            }
        }
        GitKind::Camera => match s.get("Orientation") {
            Some(Value::Orientation(q)) => GitOrientation::Quaternion(*q),
            other => orientation_problem(other.is_some(), ctx, notes),
        },
        GitKind::Sound | GitKind::Encounter => GitOrientation::None,
    };

    let geometry = match kind {
        GitKind::Trigger => read_points(s, ctx, ["PointX", "PointY", "PointZ"])?,
        GitKind::Encounter => read_points(s, ctx, ["X", "Y", "Z"])?,
        _ => Vec::new(),
    };
    let spawn_points = if kind == GitKind::Encounter {
        read_spawn_points(s, ctx)?
    } else {
        Vec::new()
    };

    Ok(GitObject {
        kind,
        index,
        template,
        tag,
        position,
        orientation,
        geometry,
        spawn_points,
        fields: s.clone(),
    })
}

/// Record an orientation that could not be read and return "none".
fn orientation_problem(wrong_type: bool, ctx: &str, notes: &mut Vec<ViewNote>) -> GitOrientation {
    let kind = if wrong_type {
        ViewNoteKind::UnexpectedFieldType
    } else {
        ViewNoteKind::MissingOrientation
    };
    note(notes, ctx, kind);
    GitOrientation::None
}

fn read_points(
    s: &Struct,
    ctx: &str,
    labels: [&'static str; 3],
) -> Result<Vec<[f32; 3]>, ViewError> {
    let mut out = Vec::new();
    for (i, p) in opt_list(s, "Geometry", ctx)?.iter().enumerate() {
        let pctx = format!("{ctx}.Geometry[{i}]");
        out.push([
            req_f32(p, labels[0], &pctx)?,
            req_f32(p, labels[1], &pctx)?,
            req_f32(p, labels[2], &pctx)?,
        ]);
    }
    Ok(out)
}

fn read_spawn_points(s: &Struct, ctx: &str) -> Result<Vec<[f32; 4]>, ViewError> {
    let mut out = Vec::new();
    for (i, p) in opt_list(s, "SpawnPointList", ctx)?.iter().enumerate() {
        let pctx = format!("{ctx}.SpawnPointList[{i}]");
        out.push([
            req_f32(p, "X", &pctx)?,
            req_f32(p, "Y", &pctx)?,
            req_f32(p, "Z", &pctx)?,
            req_f32(p, "Orientation", &pctx)?,
        ]);
    }
    Ok(out)
}
