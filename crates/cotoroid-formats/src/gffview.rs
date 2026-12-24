// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared plumbing for the typed GFF views.
//!
//! Two helper families live here, one per group of views; unifying them is a
//! follow-up.
//!
//! **Required/optional fields** ([`crate::git`], [`crate::are`],
//! [`crate::ifo`], [`crate::blueprint`]): a view reads an already parsed
//! [`Gff`] and never panics. Fields a view cannot do without are *required*:
//! when one is missing or has the wrong wire type the view fails with a
//! [`ViewError`] naming the struct (for example `Door List[3]`) and the label.
//! Oddities that do not stop a view from being useful are collected as
//! [`ViewNote`]s next to the model; notes carry a context and a kind, never
//! content, so callers can count them freely.
//!
//! **Lenient fields with anomalies** ([`crate::dlg`], [`crate::jrl`]): a view
//! reads the fields it knows into plain Rust values and keeps everything else.
//! Nothing is dropped and nothing is trusted:
//!
//! * A label the view does not know goes to [`Extra::fields`] unchanged.
//! * A label the view knows but whose value has the wrong type (or does not
//!   fit the target integer), or that appears a second time in the same
//!   struct, also goes to [`Extra::fields`], and a [`FieldAnomaly`] says why.
//!   The first well-typed occurrence wins, matching [`Struct::get`].
//!
//! Integer fields are read leniently: any GFF integer type is accepted if the
//! value fits the target type (a `BYTE` stored where the reference engines
//! write a `WORD` is not an error).

use crate::gff::{Field, FileType, Gff, LocString, ResRef, Struct, Value};

/// A required field is missing or has the wrong type.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ViewError {
    /// A required field is not present.
    #[error("{context}: required field `{field}` is missing")]
    MissingField {
        /// Where: the struct the field belongs to, for example `Door List[3]`.
        context: String,
        /// The field label.
        field: &'static str,
    },
    /// A field is present but has a different wire type than expected.
    #[error("{context}: field `{field}` has type {found}, expected {expected}")]
    WrongType {
        /// Where: the struct the field belongs to, for example `Door List[3]`.
        context: String,
        /// The field label.
        field: &'static str,
        /// The type the view needs.
        expected: &'static str,
        /// The wire type name found (see [`crate::gff::FieldType::name`]).
        found: &'static str,
    },
}

/// A non-fatal observation made while reading a view.
///
/// Callers count these; they never contain file content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewNote {
    /// Where: the struct the observation is about, for example `Door List[3]`.
    pub context: String,
    /// What was observed.
    pub kind: ViewNoteKind,
}

/// The kinds of [`ViewNote`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ViewNoteKind {
    /// The GFF file-type tag is not the one the view expects.
    FileTypeMismatch,
    /// An object that normally has an orientation has none (or an incomplete one).
    MissingOrientation,
    /// A template resref field is present but empty.
    EmptyTemplate,
    /// An optional field is present with an unexpected wire type and was ignored.
    UnexpectedFieldType,
    /// A list entry is an empty struct (no field at all): it names nothing
    /// and places nothing, so the view skips it.
    EmptyEntry,
}

pub(crate) fn note(notes: &mut Vec<ViewNote>, context: &str, kind: ViewNoteKind) {
    notes.push(ViewNote {
        context: context.to_owned(),
        kind,
    });
}

/// Add a [`ViewNoteKind::FileTypeMismatch`] note when the file type differs.
pub(crate) fn check_file_type(
    gff: &Gff,
    expected: [u8; 4],
    context: &str,
    notes: &mut Vec<ViewNote>,
) {
    if gff.file_type != FileType(expected) {
        note(notes, context, ViewNoteKind::FileTypeMismatch);
    }
}

fn missing(ctx: &str, field: &'static str) -> ViewError {
    ViewError::MissingField {
        context: ctx.to_owned(),
        field,
    }
}

fn wrong(ctx: &str, field: &'static str, expected: &'static str, found: &Value) -> ViewError {
    ViewError::WrongType {
        context: ctx.to_owned(),
        field,
        expected,
        found: found.field_type().name(),
    }
}

/// Look up `label`; `Ok(None)` when absent, `WrongType` when `pick` rejects it.
fn typed<'a, T>(
    s: &'a Struct,
    label: &'static str,
    ctx: &str,
    expected: &'static str,
    pick: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, ViewError> {
    match s.get(label) {
        None => Ok(None),
        Some(v) => pick(v)
            .map(Some)
            .ok_or_else(|| wrong(ctx, label, expected, v)),
    }
}

fn required<T>(
    found: Result<Option<T>, ViewError>,
    label: &'static str,
    ctx: &str,
) -> Result<T, ViewError> {
    found?.ok_or_else(|| missing(ctx, label))
}

fn pick_f32(v: &Value) -> Option<f32> {
    match v {
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// A required `FLOAT` field.
pub(crate) fn req_f32(s: &Struct, label: &'static str, ctx: &str) -> Result<f32, ViewError> {
    required(opt_f32(s, label, ctx), label, ctx)
}

/// An optional `FLOAT` field.
pub(crate) fn opt_f32(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<f32>, ViewError> {
    typed(s, label, ctx, "float", pick_f32)
}

fn pick_resref(v: &Value) -> Option<Option<String>> {
    match v {
        Value::ResRef(r) if r.is_empty() => Some(None),
        Value::ResRef(r) => Some(Some(r.as_str().to_owned())),
        _ => None,
    }
}

/// A required `CResRef` field, lowercase. An empty resref gives `None`.
pub(crate) fn req_resref_lower(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<String>, ViewError> {
    required(typed(s, label, ctx, "resref", pick_resref), label, ctx)
}

/// An optional `CResRef` field, lowercase. Absent and empty both give `None`.
pub(crate) fn opt_resref_lower(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<String>, ViewError> {
    Ok(typed(s, label, ctx, "resref", pick_resref)?.flatten())
}

fn pick_string(v: &Value) -> Option<String> {
    match v {
        Value::ExoString(t) => Some(t.clone()),
        _ => None,
    }
}

/// A required `CExoString` field.
pub(crate) fn req_string(s: &Struct, label: &'static str, ctx: &str) -> Result<String, ViewError> {
    required(opt_string(s, label, ctx), label, ctx)
}

/// An optional `CExoString` field.
pub(crate) fn opt_string(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<String>, ViewError> {
    typed(s, label, ctx, "cexostring", pick_string)
}

fn pick_locstring(v: &Value) -> Option<LocString> {
    match v {
        Value::LocString(l) => Some(l.clone()),
        _ => None,
    }
}

/// A required `CExoLocString` field.
pub(crate) fn req_locstring(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<LocString, ViewError> {
    required(opt_locstring(s, label, ctx), label, ctx)
}

/// An optional `CExoLocString` field.
pub(crate) fn opt_locstring(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<LocString>, ViewError> {
    typed(s, label, ctx, "cexolocstring", pick_locstring)
}

fn pick_i64(v: &Value) -> Option<i64> {
    i64::try_from(v.as_integer()?).ok()
}

/// A required integer field of any width, as `i64`.
pub(crate) fn req_int(s: &Struct, label: &'static str, ctx: &str) -> Result<i64, ViewError> {
    required(opt_int(s, label, ctx), label, ctx)
}

/// An optional integer field of any width, as `i64`.
pub(crate) fn opt_int(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<i64>, ViewError> {
    typed(s, label, ctx, "integer", pick_i64)
}

/// An optional integer field that must fit `u32`.
pub(crate) fn opt_u32(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<u32>, ViewError> {
    typed(s, label, ctx, "dword", |v| {
        u32::try_from(v.as_integer()?).ok()
    })
}

/// An optional integer field read as a flag (nonzero is true).
pub(crate) fn opt_bool(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<Option<bool>, ViewError> {
    Ok(opt_int(s, label, ctx)?.map(|v| v != 0))
}

/// A required `VECTOR` field.
pub(crate) fn req_vector(
    s: &Struct,
    label: &'static str,
    ctx: &str,
) -> Result<[f32; 3], ViewError> {
    required(
        typed(s, label, ctx, "vector", |v| match v {
            Value::Vector(x) => Some(*x),
            _ => None,
        }),
        label,
        ctx,
    )
}

fn pick_list(v: &Value) -> Option<&[Struct]> {
    match v {
        Value::List(l) => Some(l),
        _ => None,
    }
}

/// An optional list field; an absent list is the empty slice.
pub(crate) fn opt_list<'a>(
    s: &'a Struct,
    label: &'static str,
    ctx: &str,
) -> Result<&'a [Struct], ViewError> {
    Ok(typed(s, label, ctx, "list", pick_list)?.unwrap_or(&[]))
}

/// A required list field.
pub(crate) fn req_list<'a>(
    s: &'a Struct,
    label: &'static str,
    ctx: &str,
) -> Result<&'a [Struct], ViewError> {
    required(typed(s, label, ctx, "list", pick_list), label, ctx)
}

/// The `Tag` field, leniently: a tag of the wrong type is ignored with a
/// [`ViewNoteKind::UnexpectedFieldType`] note.
pub(crate) fn lenient_string(
    s: &Struct,
    label: &'static str,
    ctx: &str,
    notes: &mut Vec<ViewNote>,
) -> Option<String> {
    match s.get(label) {
        Some(Value::ExoString(t)) => Some(t.clone()),
        Some(_) => {
            note(notes, ctx, ViewNoteKind::UnexpectedFieldType);
            None
        }
        None => None,
    }
}

/// Why a known field was not taken into its typed slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum AnomalyKind {
    /// The value has a type (or a magnitude) that the slot cannot hold.
    WrongType,
    /// The label occurs more than once in the struct; the first one won.
    Duplicate,
}

/// A known field that could not be taken into its slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldAnomaly {
    /// The field label.
    pub label: String,
    /// What was wrong.
    pub kind: AnomalyKind,
}

/// Fields a typed struct did not take: unknown labels and rejected fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extra {
    /// The untouched fields, in file order.
    pub fields: Vec<Field>,
    /// One entry per rejected known field (a subset of `fields`).
    pub anomalies: Vec<FieldAnomaly>,
}

impl Extra {
    /// True if nothing was left over.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// The first extra field called `label`.
    #[must_use]
    pub fn get(&self, label: &str) -> Option<&Value> {
        self.fields
            .iter()
            .find(|f| f.label == label)
            .map(|f| &f.value)
    }

    /// Keep an unknown field.
    pub(crate) fn keep(&mut self, field: &Field) {
        self.fields.push(field.clone());
    }

    /// Keep a field the view knows but could not use.
    pub(crate) fn reject(&mut self, field: &Field, kind: AnomalyKind) {
        self.fields.push(field.clone());
        self.anomalies.push(FieldAnomaly {
            label: field.label.clone(),
            kind,
        });
    }

    /// Put `value` into `slot` unless the slot is taken or the value is `None`.
    pub(crate) fn take<T>(&mut self, slot: &mut Option<T>, field: &Field, value: Option<T>) {
        if slot.is_some() {
            self.reject(field, AnomalyKind::Duplicate);
        } else if let Some(v) = value {
            *slot = Some(v);
        } else {
            self.reject(field, AnomalyKind::WrongType);
        }
    }
}

pub(crate) fn as_u32(v: &Value) -> Option<u32> {
    u32::try_from(v.as_integer()?).ok()
}

pub(crate) fn as_i32(v: &Value) -> Option<i32> {
    i32::try_from(v.as_integer()?).ok()
}

pub(crate) fn as_u16(v: &Value) -> Option<u16> {
    u16::try_from(v.as_integer()?).ok()
}

pub(crate) fn as_u8(v: &Value) -> Option<u8> {
    u8::try_from(v.as_integer()?).ok()
}

pub(crate) fn as_f32(v: &Value) -> Option<f32> {
    match v {
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

pub(crate) fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::ExoString(s) => Some(s.clone()),
        _ => None,
    }
}

pub(crate) fn as_resref(v: &Value) -> Option<ResRef> {
    match v {
        Value::ResRef(r) => Some(r.clone()),
        _ => None,
    }
}

pub(crate) fn as_loc(v: &Value) -> Option<LocString> {
    match v {
        Value::LocString(l) => Some(l.clone()),
        _ => None,
    }
}

pub(crate) fn as_vec3(v: &Value) -> Option<[f32; 3]> {
    match v {
        Value::Vector(x) => Some(*x),
        _ => None,
    }
}

pub(crate) fn as_list(v: &Value) -> Option<&[crate::gff::Struct]> {
    match v {
        Value::List(l) => Some(l),
        _ => None,
    }
}

/// Push `value` under `label` when present.
pub(crate) fn push_opt(s: &mut crate::gff::Struct, label: &str, value: Option<Value>) {
    if let Some(v) = value {
        s.push(label, v);
    }
}

/// Random GFF trees for the no-panic property tests of the typed views.
#[cfg(test)]
pub(crate) mod arbitrary {
    use crate::gff::{Field, FileType, Gff, LocString, ResRef, Struct, Value};
    use proptest::prelude::*;

    fn leaf() -> impl Strategy<Value = Value> {
        prop_oneof![
            any::<u8>().prop_map(Value::Byte),
            any::<u16>().prop_map(Value::Word),
            any::<u32>().prop_map(Value::Dword),
            any::<i32>().prop_map(Value::Int),
            any::<i16>().prop_map(Value::Short),
            any::<f32>().prop_map(Value::Float),
            "[a-z0-9_ ]{0,8}".prop_map(Value::ExoString),
            "[a-z0-9_]{0,16}".prop_map(|s| Value::ResRef(ResRef::new(&s))),
            (proptest::option::of(any::<u32>())).prop_map(|strref| Value::LocString(LocString {
                strref,
                substrings: Vec::new()
            })),
            any::<[f32; 3]>().prop_map(Value::Vector),
        ]
    }

    /// Labels the DLG and JRL views know, plus a stranger.
    const LABELS: &[&str] = &[
        "EntryList",
        "ReplyList",
        "StartingList",
        "StuntList",
        "RepliesList",
        "EntriesList",
        "AnimList",
        "Categories",
        "Index",
        "Active",
        "IsChild",
        "Text",
        "Script",
        "Quest",
        "QuestEntry",
        "VO_ResRef",
        "Sound",
        "Tag",
        "ID",
        "End",
        "Skippable",
        "EndConversation",
        "Delay",
        "Participant",
        "Animation",
        "Mystery",
    ];

    fn strukt(depth: u32) -> BoxedStrategy<Struct> {
        let field = (
            proptest::sample::select(LABELS),
            if depth == 0 {
                leaf().boxed()
            } else {
                prop_oneof![
                    3 => leaf(),
                    2 => proptest::collection::vec(strukt(depth - 1), 0..4).prop_map(Value::List),
                ]
                .boxed()
            },
        )
            .prop_map(|(l, v)| Field::new(l, v));
        (any::<u32>(), proptest::collection::vec(field, 0..10))
            .prop_map(|(id, fields)| Struct { id, fields })
            .boxed()
    }

    /// A GFF with the given tag and a random tree.
    pub(crate) fn gff(tag: &'static str) -> impl Strategy<Value = Gff> {
        strukt(3).prop_map(move |root| Gff {
            file_type: FileType::from_tag(tag).expect("four characters"),
            root,
        })
    }
}
