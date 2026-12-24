// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/mods/gff.py, LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! `[GFFList]` application (`ModificationsGFF.patch_resource`).
//!
//! `data` is parsed with [`cotoroid_formats::gff`], the modifiers run in file
//! order against the root struct, and the result is serialised again with the
//! same file type. Nothing the modifiers do not touch changes.
//!
//! # Paths
//!
//! A [`GffPath`] walks field labels through structs and decimal indexes
//! through lists. Every modifier carries the path the ini reader gave it; a
//! nested modifier is applied at an *effective* path: PyKotor's
//! `zip_longest(child.parts, parent.parts)` rule (the parent's component wins
//! at every position it has one), so the [`GffPath::INDEX_IN_LIST`] slot a
//! child was written against becomes the index of the struct the parent just
//! added. The children of an `AddStructToList` are applied at
//! `<list>\<new index>` whatever path they carry, as in PyKotor.
//!
//! # Where this differs from PyKotor
//!
//! Each is a PyKotor behaviour that cannot be what a mod author meant (a
//! crash on write, a no-op, an off-by-one); everything else is kept as
//! PyKotor has it.
//!
//! * `TypeId=ListIndex` gives the new struct the index it got (the old list
//!   length). PyKotor computes `len - 1` *before* appending, one too small.
//! * An `AddField` of `FieldType=Struct` *with* a label and nested fields:
//!   PyKotor leaves the placeholder in the nested paths and the nested
//!   fields then fail to resolve. Here a placeholder that is still left when
//!   a path is walked stands for "no component", so the nested fields land
//!   inside the new struct.
//! * `2DAMEMORY#=2DAMEMORY#` copies the right side into the left when the
//!   left holds no field path (PyKotor writes the left's old value back, a
//!   no-op); when the left is a field path the *value* of the right side
//!   (the source field's value when the right is a path) is written into
//!   that field, where PyKotor stores the path object itself.
//! * A `!FieldPath` source is copied as a value of the target field's type
//!   (a locstring, struct or list is cloned whole); PyKotor only handles
//!   plain scalars there.
//! * `Binary` fields can be added and modified (PyKotor's tables lack them).
//! * An empty numeric string is `0` (PyKotor stores the string `"0"`).
//!
//! # Strictness
//!
//! As in PyKotor, a path that does not lead to a struct (or, for
//! `AddStructToList`, a list) is *logged* as an error and that modifier is
//! skipped; the file is still written. What PyKotor raises (a field that
//! does not exist, an undefined token, a value that does not fit the field,
//! a non-numeric list index) is a [`PatchError`] and nothing is written.
//! An `AddField` whose label already exists replaces that field in place
//! (PyKotor's struct is a dictionary), whatever its old type.

use cotoroid_formats::gff::{
    Field, FieldType, Gff, LocString, LocSubstring, ResRef, Struct, Value,
};

use super::PatchError;
use super::log::{ListKind, PatchLog};
use super::memory::{Memory2daValue, PatcherMemory};
use super::model::{
    FieldValue, GffConstant, GffFieldType, GffModifier, GffMods, GffPath, LocStringDelta,
};

/// Applies one `[GFFList]` file's modifiers to `data`.
///
/// # Errors
///
/// An unreadable GFF, an unserialisable result, or a modifier PyKotor would
/// raise on (see the module documentation). Path problems PyKotor merely logs
/// are logged on `log` and the modifier is skipped.
pub fn apply_gff(
    mods: &GffMods,
    data: &[u8],
    memory: &mut PatcherMemory,
    log: &mut PatchLog,
) -> Result<Vec<u8>, PatchError> {
    let file = mods.target.saveas.as_str();
    let mut gff = Gff::parse(data).map_err(|e| PatchError::Parse {
        what: file.to_owned(),
        message: e.to_string(),
    })?;
    let collapsed = collapse_duplicate_labels(&mut gff.root);
    if collapsed > 0 {
        log.note(
            ListKind::Gff,
            Some(file),
            format!("{collapsed} duplicate field label(s) collapsed, as HoloPatcher does"),
        );
    }
    let mut cx = Cx { memory, log, file };
    for m in &mods.modifiers {
        apply(&mut gff.root, m, own_path(m), &mut cx)?;
    }
    cx.log.note(
        ListKind::Gff,
        Some(file),
        format!("{} modifier(s) applied", mods.modifiers.len()),
    );
    gff.to_bytes().map_err(|e| PatchError::Write {
        what: file.to_owned(),
        message: e.to_string(),
    })
}

/// HoloPatcher reads a GFF struct into a dictionary keyed by label, so a struct
/// holding the same label twice comes out with one field: at the first one's
/// position, with the last one's value. Some K1CP dialogues repeat labels thousands
/// of times, and the reference install (made by HoloPatcher) has them collapsed,
/// so every GFF the patcher writes is collapsed the same way, at every depth.
/// Returns how many fields were dropped.
fn collapse_duplicate_labels(s: &mut Struct) -> usize {
    let mut dropped = 0;
    let mut kept: Vec<Field> = Vec::with_capacity(s.fields.len());
    for field in std::mem::take(&mut s.fields) {
        if let Some(existing) = kept.iter_mut().find(|f| f.label == field.label) {
            existing.value = field.value;
            dropped += 1;
        } else {
            kept.push(field);
        }
    }
    for field in &mut kept {
        match &mut field.value {
            Value::Struct(inner) => dropped += collapse_duplicate_labels(inner),
            Value::List(items) => {
                for item in items {
                    dropped += collapse_duplicate_labels(item);
                }
            }
            _ => {}
        }
    }
    s.fields = kept;
    dropped
}

#[cfg(test)]
mod collapse_tests {
    use super::*;

    #[test]
    fn duplicate_labels_keep_the_first_position_and_the_last_value() {
        let mut inner = Struct::default();
        inner.push("A", Value::Byte(1));
        inner.push("B", Value::Byte(2));
        inner.push("A", Value::Byte(3));
        let mut root = Struct::default();
        root.push("L", Value::List(vec![inner]));
        root.push("L", Value::List(Vec::new()));
        // The second `L` replaces the first one's value, so the inner duplicates go too.
        assert_eq!(collapse_duplicate_labels(&mut root), 1);
        assert_eq!(root.fields.len(), 1);

        let mut s = Struct::default();
        s.push("A", Value::Byte(1));
        s.push("B", Value::Byte(2));
        s.push("A", Value::Byte(3));
        assert_eq!(collapse_duplicate_labels(&mut s), 1);
        let labels: Vec<&str> = s.fields.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["A", "B"]);
        assert_eq!(s.get("A"), Some(&Value::Byte(3)));
    }
}

struct Cx<'a> {
    memory: &'a mut PatcherMemory,
    log: &'a mut PatchLog,
    file: &'a str,
}

impl Cx<'_> {
    fn error(&mut self, message: String) {
        self.log.error(ListKind::Gff, Some(self.file), message);
    }

    fn note(&mut self, message: String) {
        self.log.note(ListKind::Gff, Some(self.file), message);
    }
}

fn own_path(m: &GffModifier) -> &GffPath {
    match m {
        GffModifier::ModifyField { path, .. }
        | GffModifier::AddField { path, .. }
        | GffModifier::AddStructToList { path, .. }
        | GffModifier::Memory2da { path, .. } => path,
    }
}

fn err(message: impl Into<String>) -> PatchError {
    PatchError::Apply(message.into())
}

// ---------------------------------------------------------------- paths

fn is_index(part: &str) -> bool {
    part == GffPath::INDEX_IN_LIST
}

/// The path without any placeholder component.
fn clean(parts: &[String]) -> Vec<String> {
    parts.iter().filter(|p| !is_index(p)).cloned().collect()
}

fn show(parts: &[String]) -> String {
    GffPath(parts.to_vec()).display()
}

/// PyKotor's `zip_longest(child.parts, parent.parts)` resolution.
fn resolve_child_path(child: &GffPath, parent: &GffPath) -> GffPath {
    let n = child.0.len().max(parent.0.len());
    GffPath(
        (0..n)
            .filter_map(|i| parent.0.get(i).or_else(|| child.0.get(i)).cloned())
            .collect(),
    )
}

enum Node<'a> {
    Struct(&'a mut Struct),
    List(&'a mut Vec<Struct>),
}

fn list_index(step: &str, len: usize) -> Result<Option<usize>, PatchError> {
    let i: i64 = step
        .trim()
        .parse()
        .map_err(|_| err(format!("`{step}` is not a list index")))?;
    Ok(if i >= 0 {
        usize::try_from(i).ok().filter(|i| *i < len)
    } else {
        usize::try_from(i.unsigned_abs())
            .ok()
            .and_then(|back| len.checked_sub(back))
    })
}

/// `ModifyGFF._navigate_containers`: `None` when the path leaves the tree.
fn navigate<'a>(root: &'a mut Struct, parts: &[String]) -> Result<Option<Node<'a>>, PatchError> {
    let mut cur = Some(Node::Struct(root));
    for step in parts {
        cur = match cur {
            Some(Node::Struct(s)) => match s.fields.iter_mut().find(|f| f.label == *step) {
                Some(Field {
                    value: Value::Struct(b),
                    ..
                }) => Some(Node::Struct(b.as_mut())),
                Some(Field {
                    value: Value::List(l),
                    ..
                }) => Some(Node::List(l)),
                _ => None,
            },
            Some(Node::List(l)) => match list_index(step, l.len())? {
                Some(i) => l.get_mut(i).map(Node::Struct),
                None => None,
            },
            None => None,
        };
    }
    Ok(cur)
}

type StructAt<'a> = Result<&'a mut Struct, &'static str>;

/// The struct at `parts`, or why there is none.
fn struct_at<'a>(root: &'a mut Struct, parts: &[String]) -> Result<StructAt<'a>, PatchError> {
    Ok(match navigate(root, parts)? {
        Some(Node::Struct(s)) => Ok(s),
        Some(Node::List(_)) => Err("is not an instance of a GFFStruct."),
        None => Err("does not exist!"),
    })
}

fn split_label(parts: &[String]) -> (&[String], &str) {
    match parts.split_last() {
        Some((label, parent)) => (parent, label.as_str()),
        None => (&[], ""),
    }
}

/// The value of the field a path names, or why the parent is no struct.
/// A missing label is a [`PatchError`] (PyKotor's `KeyError`).
fn field_value(
    root: &mut Struct,
    path: &[String],
) -> Result<Result<Value, &'static str>, PatchError> {
    let (parent, label) = split_label(path);
    Ok(match struct_at(root, parent)? {
        Err(reason) => Err(reason),
        Ok(s) => Ok(s
            .get(label)
            .cloned()
            .ok_or_else(|| err(format!("there is no field `{}`", show(path))))?),
    })
}

fn set_value(s: &mut Struct, label: &str, value: Value) {
    if let Some(f) = s.fields.iter_mut().find(|f| f.label == label) {
        f.value = value;
    } else {
        s.fields.push(Field::new(label, value));
    }
}

// ---------------------------------------------------------------- values

/// A resolved right-hand side.
#[derive(Debug)]
enum Rv {
    Int(i128),
    Float(f64),
    Text(String),
    V3([f64; 3]),
    V4([f64; 4]),
    Bin(Vec<u8>),
    Loc(LocStringDelta),
    EmptyList,
    Struct(u32),
    ListIndex,
    /// A `!FieldPath` pointer, to be read before use.
    Path(GffPath),
    /// The value of a field read through a pointer.
    Field(Value),
}

impl Rv {
    fn kind(&self) -> &'static str {
        match self {
            Self::Int(_) => "an integer",
            Self::Float(_) => "a float",
            Self::Text(_) => "text",
            Self::V3(_) => "a vector",
            Self::V4(_) => "an orientation",
            Self::Bin(_) => "binary data",
            Self::Loc(_) => "a localized string",
            Self::EmptyList => "a list",
            Self::Struct(_) => "a struct",
            Self::ListIndex => "ListIndex",
            Self::Path(_) | Self::Field(_) => "a field value",
        }
    }
}

fn resolve_value(v: &FieldValue, memory: &PatcherMemory) -> Result<Rv, PatchError> {
    Ok(match v {
        FieldValue::Constant(c) => match c {
            GffConstant::Int(i) => Rv::Int(i128::from(*i)),
            GffConstant::Float(f) => Rv::Float(*f),
            GffConstant::String(s) | GffConstant::ResRef(s) => Rv::Text(s.clone()),
            GffConstant::Vector3(v) => Rv::V3(*v),
            GffConstant::Vector4(v) => Rv::V4(*v),
            GffConstant::Binary(b) => Rv::Bin(b.clone()),
            GffConstant::LocString(d) => Rv::Loc(d.clone()),
            GffConstant::EmptyList => Rv::EmptyList,
            GffConstant::Struct(id) => Rv::Struct(*id),
            GffConstant::Path(p) => Rv::Path(p.clone()),
        },
        FieldValue::Memory2da(t) => match memory.get_2da(*t)? {
            Memory2daValue::Text(s) => Rv::Text(s.clone()),
            Memory2daValue::FieldPath(p) => Rv::Path(p.clone()),
        },
        FieldValue::StrRef(t) => Rv::Int(i128::from(memory.get_str(*t)?)),
        FieldValue::ListIndex => Rv::ListIndex,
    })
}

/// Python's `int(str)` for the shapes a token or ini value takes; an empty
/// string is 0.
fn parse_int(s: &str) -> Result<i128, PatchError> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(0);
    }
    t.parse::<i128>()
        .map_err(|_| err(format!("`{s}` is not an integer")))
}

fn parse_float(s: &str) -> Result<f64, PatchError> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(0.0);
    }
    t.parse::<f64>()
        .map_err(|_| err(format!("`{s}` is not a number")))
}

fn rv_int(rv: &Rv) -> Result<i128, PatchError> {
    match rv {
        Rv::Int(i) => Ok(*i),
        Rv::Text(s) => parse_int(s),
        other => Err(err(format!(
            "{} cannot be stored in an integer field",
            other.kind()
        ))),
    }
}

#[expect(clippy::cast_precision_loss, reason = "Python's int-to-float rule")]
fn rv_float(rv: &Rv) -> Result<f64, PatchError> {
    match rv {
        Rv::Int(i) => Ok(*i as f64),
        Rv::Float(f) => Ok(*f),
        Rv::Text(s) => parse_float(s),
        other => Err(err(format!(
            "{} cannot be stored in a float field",
            other.kind()
        ))),
    }
}

/// Python's `str(float)`: `1.0`, `1.5`.
fn py_float_str(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 {
        format!("{f:.1}")
    } else {
        f.to_string()
    }
}

fn rv_text(rv: &Rv) -> Result<String, PatchError> {
    match rv {
        Rv::Text(s) => Ok(s.clone()),
        Rv::Int(i) => Ok(i.to_string()),
        Rv::Float(f) => Ok(py_float_str(*f)),
        other => Err(err(format!(
            "{} cannot be stored in a string field",
            other.kind()
        ))),
    }
}

fn int_value(target: FieldType, n: i128) -> Result<Value, PatchError> {
    let bad = || err(format!("{n} does not fit a {} field", target.name()));
    Ok(match target {
        FieldType::Byte => Value::Byte(u8::try_from(n).map_err(|_| bad())?),
        FieldType::Char => Value::Char(i8::try_from(n).map_err(|_| bad())?),
        FieldType::Word => Value::Word(u16::try_from(n).map_err(|_| bad())?),
        FieldType::Short => Value::Short(i16::try_from(n).map_err(|_| bad())?),
        FieldType::Dword => Value::Dword(u32::try_from(n).map_err(|_| bad())?),
        FieldType::Int => Value::Int(i32::try_from(n).map_err(|_| bad())?),
        FieldType::Dword64 => Value::Dword64(u64::try_from(n).map_err(|_| bad())?),
        FieldType::Int64 => Value::Int64(i64::try_from(n).map_err(|_| bad())?),
        // -1 is the "no string" StrRef.
        FieldType::StrRef if n == -1 => Value::StrRef(u32::MAX),
        _ => Value::StrRef(u32::try_from(n).map_err(|_| bad())?),
    })
}

/// A field read through a pointer, as a plain right-hand side.
fn from_value(v: Value) -> Result<Rv, PatchError> {
    if let Some(i) = v.as_integer() {
        return Ok(Rv::Int(i));
    }
    Ok(match v {
        Value::Float(f) => Rv::Float(f64::from(f)),
        Value::Double(f) => Rv::Float(f),
        Value::ExoString(s) => Rv::Text(s),
        Value::ResRef(r) => Rv::Text(r.as_str().to_owned()),
        Value::Vector([a, b, c]) => Rv::V3([f64::from(a), f64::from(b), f64::from(c)]),
        Value::Orientation([a, b, c, d]) => {
            Rv::V4([f64::from(a), f64::from(b), f64::from(c), f64::from(d)])
        }
        Value::Void(b) => Rv::Bin(b),
        other => {
            return Err(err(format!(
                "cannot convert a {} field to another field type",
                other.field_type().name()
            )));
        }
    })
}

fn to_target(t: GffFieldType) -> FieldType {
    match t {
        GffFieldType::Byte => FieldType::Byte,
        GffFieldType::Char => FieldType::Char,
        GffFieldType::Word => FieldType::Word,
        GffFieldType::Short => FieldType::Short,
        GffFieldType::Dword => FieldType::Dword,
        GffFieldType::Int => FieldType::Int,
        GffFieldType::Int64 => FieldType::Int64,
        GffFieldType::Float => FieldType::Float,
        GffFieldType::Double => FieldType::Double,
        GffFieldType::ExoString => FieldType::ExoString,
        GffFieldType::ResRef => FieldType::ResRef,
        GffFieldType::ExoLocString => FieldType::LocString,
        GffFieldType::Position => FieldType::Vector,
        GffFieldType::Orientation => FieldType::Orientation,
        GffFieldType::Struct => FieldType::Struct,
        GffFieldType::List => FieldType::List,
        GffFieldType::Binary => FieldType::Void,
    }
}

/// `LocalizedStringDelta.apply`.
fn apply_delta(
    loc: &mut LocString,
    delta: &LocStringDelta,
    memory: &PatcherMemory,
) -> Result<(), PatchError> {
    if let Some(fv) = &delta.stringref {
        let n = rv_int(&resolve_value(fv, memory)?)?;
        loc.strref = if n == -1 || n == i128::from(u32::MAX) {
            None
        } else {
            Some(u32::try_from(n).map_err(|_| err(format!("StrRef {n} out of range")))?)
        };
    }
    for (id, text) in &delta.substrings {
        if let Some(s) = loc.substrings.iter_mut().find(|s| s.id == *id) {
            s.text.clone_from(text);
        } else {
            loc.substrings.push(LocSubstring {
                id: *id,
                text: text.clone(),
            });
        }
    }
    Ok(())
}

/// Converts a right-hand side to a value of `target` (PyKotor's
/// `FieldValue.validate` plus the setter's own type rules).
#[expect(
    clippy::cast_possible_truncation,
    reason = "f64 to f32 rounds, as struct.pack('f')"
)]
fn coerce(
    target: FieldType,
    rv: Rv,
    existing_loc: Option<&LocString>,
    memory: &PatcherMemory,
) -> Result<Value, PatchError> {
    let rv = match rv {
        Rv::Field(v) => {
            if v.field_type() == target {
                return Ok(v);
            }
            from_value(v)?
        }
        other => other,
    };
    let mismatch = |rv: &Rv| {
        err(format!(
            "{} cannot be stored in a {} field",
            rv.kind(),
            target.name()
        ))
    };
    Ok(match target {
        FieldType::Byte
        | FieldType::Char
        | FieldType::Word
        | FieldType::Short
        | FieldType::Dword
        | FieldType::Int
        | FieldType::Dword64
        | FieldType::Int64
        | FieldType::StrRef => int_value(target, rv_int(&rv)?)?,
        FieldType::Float => Value::Float(rv_float(&rv)? as f32),
        FieldType::Double => Value::Double(rv_float(&rv)?),
        FieldType::ExoString => Value::ExoString(rv_text(&rv)?),
        FieldType::ResRef => {
            let s = rv_text(&rv)?;
            if s.chars().count() > 16 {
                return Err(err(format!("resref `{s}` is longer than 16 characters")));
            }
            Value::ResRef(ResRef::new(&s))
        }
        FieldType::Vector => match rv {
            Rv::V3([a, b, c]) => Value::Vector([a as f32, b as f32, c as f32]),
            other => return Err(mismatch(&other)),
        },
        FieldType::Orientation => match rv {
            Rv::V4([a, b, c, d]) => Value::Orientation([a as f32, b as f32, c as f32, d as f32]),
            other => return Err(mismatch(&other)),
        },
        FieldType::Void => match rv {
            Rv::Bin(b) => Value::Void(b),
            other => return Err(mismatch(&other)),
        },
        FieldType::Struct => match rv {
            Rv::Struct(id) => Value::Struct(Box::new(Struct::new(id))),
            other => return Err(mismatch(&other)),
        },
        FieldType::List => match rv {
            Rv::EmptyList => Value::List(Vec::new()),
            other => return Err(mismatch(&other)),
        },
        FieldType::LocString => match rv {
            Rv::Loc(d) => {
                let mut loc = existing_loc.cloned().unwrap_or_else(|| LocString {
                    strref: Some(0),
                    substrings: Vec::new(),
                });
                apply_delta(&mut loc, &d, memory)?;
                Value::LocString(loc)
            }
            other => return Err(mismatch(&other)),
        },
        _ => return Err(mismatch(&rv)),
    })
}

/// Reads a `!FieldPath` right-hand side. `None`: the pointer's parent is not
/// a struct (logged); the modifier is skipped, as in PyKotor.
fn load_pointer(
    root: &mut Struct,
    rv: Rv,
    what: &str,
    cx: &mut Cx<'_>,
) -> Result<Option<Rv>, PatchError> {
    let Rv::Path(p) = rv else {
        return Ok(Some(rv));
    };
    let parts = clean(&p.0);
    match field_value(root, &parts)? {
        Ok(v) => Ok(Some(Rv::Field(v))),
        Err(reason) => {
            cx.error(format!(
                "Unable to use !FieldPath from 2DAMEMORY ({what}). Parent field at '{}' {reason}",
                show(&parts)
            ));
            Ok(None)
        }
    }
}

// ---------------------------------------------------------------- modifiers

fn apply(
    root: &mut Struct,
    m: &GffModifier,
    eff: &GffPath,
    cx: &mut Cx<'_>,
) -> Result<(), PatchError> {
    match m {
        GffModifier::ModifyField {
            identifier, value, ..
        } => modify_field(root, eff, value, identifier, cx),
        GffModifier::AddField {
            identifier,
            label,
            field_type,
            value,
            modifiers,
            ..
        } => add_field(
            root,
            eff,
            &AddFieldSpec {
                identifier,
                label,
                field_type: *field_type,
                value,
                modifiers,
            },
            cx,
        ),
        GffModifier::AddStructToList {
            identifier,
            value,
            index_to_token,
            modifiers,
            ..
        } => add_struct_to_list(root, eff, value, *index_to_token, modifiers, identifier, cx),
        GffModifier::Memory2da {
            dst_token,
            src_token,
            ..
        } => memory2da(root, eff, *dst_token, *src_token, cx),
    }
}

/// `ModifyFieldGFF.apply`.
fn modify_field(
    root: &mut Struct,
    eff: &GffPath,
    value: &FieldValue,
    identifier: &str,
    cx: &mut Cx<'_>,
) -> Result<(), PatchError> {
    let parts = clean(&eff.0);
    let (parent, label) = split_label(&parts);
    let (target, existing_loc) = match struct_at(root, parent)? {
        Err(reason) => {
            cx.error(format!(
                "Unable to modify GFF field '{label}'. Path '{}' {reason}",
                show(&parts)
            ));
            return Ok(());
        }
        Ok(s) => {
            let v = s.get(label).ok_or_else(|| {
                err(format!(
                    "the field {} does not exist in [{identifier}]; use AddField to create fields",
                    show(&parts)
                ))
            })?;
            (
                v.field_type(),
                match v {
                    Value::LocString(l) => Some(l.clone()),
                    _ => None,
                },
            )
        }
    };
    let rv = resolve_value(value, cx.memory)?;
    let Some(rv) = load_pointer(root, rv, identifier, cx)? else {
        return Ok(());
    };
    let new = coerce(target, rv, existing_loc.as_ref(), cx.memory)
        .map_err(|e| err(format!("[{identifier}] {}: {e}", show(&parts))))?;
    if let Ok(s) = struct_at(root, parent)? {
        set_value(s, label, new);
    }
    Ok(())
}

struct AddFieldSpec<'a> {
    identifier: &'a str,
    label: &'a str,
    field_type: GffFieldType,
    value: &'a FieldValue,
    modifiers: &'a [GffModifier],
}

/// `AddFieldGFF.apply`.
fn add_field(
    root: &mut Struct,
    eff: &GffPath,
    spec: &AddFieldSpec<'_>,
    cx: &mut Cx<'_>,
) -> Result<(), PatchError> {
    let label = spec.label;
    let container = clean(&eff.0);
    if let Err(reason) = struct_at(root, &container)? {
        cx.error(format!(
            "Unable to add new GFF Field '{label}' at GFF Path '{}'! This {reason}",
            show(&container)
        ));
        return Ok(());
    }
    let rv = resolve_value(spec.value, cx.memory)?;
    let Some(rv) = load_pointer(root, rv, spec.identifier, cx)? else {
        return Ok(());
    };
    let new = coerce(to_target(spec.field_type), rv, None, cx.memory)
        .map_err(|e| err(format!("[{}] AddField {label}: {e}", spec.identifier)))?;
    if let Ok(s) = struct_at(root, &container)? {
        set_value(s, label, new);
    }
    for child in spec.modifiers {
        let ce = resolve_child_path(own_path(child), eff);
        apply(root, child, &ce, cx)?;
    }
    Ok(())
}

/// `AddStructToListGFF.apply`.
fn add_struct_to_list(
    root: &mut Struct,
    eff: &GffPath,
    value: &FieldValue,
    index_to_token: Option<u32>,
    modifiers: &[GffModifier],
    identifier: &str,
    cx: &mut Cx<'_>,
) -> Result<(), PatchError> {
    let mut list_path = eff.0.clone();
    if list_path.last().is_some_and(|p| is_index(p)) {
        list_path.pop();
    }
    let nav = clean(&list_path);
    let new_index = match navigate(root, &nav)? {
        Some(Node::List(l)) => {
            let index = l.len();
            let id = match resolve_value(value, cx.memory)? {
                Rv::ListIndex => u32::try_from(index)
                    .map_err(|_| err(format!("[{identifier}]: list too long")))?,
                Rv::Struct(id) => id,
                other => {
                    return Err(err(format!(
                        "[{identifier}]: bad lookup, expected 'listindex' or a struct, got {}",
                        other.kind()
                    )));
                }
            };
            l.push(Struct::new(id));
            index
        }
        other => {
            if nav.is_empty() {
                cx.note("GFF path '' not found, defaulting to the gff root struct.".to_owned());
            }
            let reason = if other.is_none() {
                "Does not exist"
            } else {
                "Path points to a struct, expected a list"
            };
            cx.error(format!(
                "Unable to add struct to list '{}': {reason}",
                if nav.is_empty() {
                    format!("[{identifier}]")
                } else {
                    show(&nav)
                }
            ));
            return Ok(());
        }
    };
    if let Some(token) = index_to_token {
        cx.memory
            .memory_2da
            .insert(token, Memory2daValue::Text(new_index.to_string()));
    }
    let mut child_path = list_path;
    child_path.push(new_index.to_string());
    let child_path = GffPath(child_path);
    for child in modifiers {
        apply(root, child, &child_path, cx)?;
    }
    Ok(())
}

/// `Memory2DAModifierGFF.apply`.
fn memory2da(
    root: &mut Struct,
    eff: &GffPath,
    dst: u32,
    src: Option<u32>,
    cx: &mut Cx<'_>,
) -> Result<(), PatchError> {
    let Some(src) = src else {
        cx.memory
            .memory_2da
            .insert(dst, Memory2daValue::FieldPath(GffPath(clean(&eff.0))));
        return Ok(());
    };
    let src_val = cx.memory.memory_2da.get(&src).cloned().ok_or_else(|| {
        err(format!(
            "Cannot assign 2DAMEMORY{dst}=2DAMEMORY{src} because the RIGHT side of the assignment is undefined"
        ))
    })?;
    let dest_path = match cx.memory.memory_2da.get(&dst) {
        Some(Memory2daValue::FieldPath(p)) => Some(clean(&p.0)),
        _ => None,
    };
    let Some(dest_path) = dest_path else {
        // The left side is no field pointer: plain token assignment.
        cx.memory.memory_2da.insert(dst, src_val);
        return Ok(());
    };
    let Ok(dest) = field_value(root, &dest_path)? else {
        return Err(err(format!(
            "Cannot assign 2DAMEMORY{dst}=2DAMEMORY{src}: LEFT side's path '{}' does not point to a valid GFF field",
            show(&dest_path)
        )));
    };
    let rv = match src_val {
        Memory2daValue::Text(t) => Rv::Text(t),
        Memory2daValue::FieldPath(p) => {
            let parts = clean(&p.0);
            let Ok(v) = field_value(root, &parts)? else {
                return Err(err(format!(
                    "Cannot assign 2DAMEMORY{dst}=2DAMEMORY{src}: RIGHT side's path '{}' does not point to a valid GFF field",
                    show(&parts)
                )));
            };
            if v.field_type() != dest.field_type() {
                return Err(err(format!(
                    "Cannot assign 2DAMEMORY{dst}=2DAMEMORY{src}: {} is not the type of {}",
                    show(&parts),
                    show(&dest_path)
                )));
            }
            Rv::Field(v)
        }
    };
    let existing_loc = match &dest {
        Value::LocString(l) => Some(l.clone()),
        _ => None,
    };
    let new = coerce(dest.field_type(), rv, existing_loc.as_ref(), cx.memory)?;
    let (parent, label) = split_label(&dest_path);
    if let Ok(s) = struct_at(root, parent)? {
        set_value(s, label, new);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(parts: &[&str]) -> GffPath {
        GffPath(parts.iter().map(|s| (*s).to_owned()).collect())
    }

    #[test]
    fn parent_components_win_and_the_child_tail_is_kept() {
        let child = p(&["EntryList", GffPath::INDEX_IN_LIST, "RepliesList"]);
        let parent = p(&["EntryList", "7"]);
        assert_eq!(
            resolve_child_path(&child, &parent).0,
            ["EntryList", "7", "RepliesList"]
        );
        // A longer parent extends the child, as zip_longest does.
        assert_eq!(
            resolve_child_path(&p(&["A"]), &p(&["A", "1"])).0,
            ["A", "1"]
        );
    }

    #[test]
    fn placeholders_are_dropped_for_navigation() {
        let parts = p(&["A", GffPath::INDEX_IN_LIST, "B"]).0;
        assert_eq!(clean(&parts), ["A", "B"]);
    }

    #[test]
    fn integers_are_range_checked() {
        let m = PatcherMemory::default();
        assert_eq!(
            coerce(FieldType::Byte, Rv::Int(255), None, &m).unwrap(),
            Value::Byte(255)
        );
        assert!(coerce(FieldType::Byte, Rv::Int(256), None, &m).is_err());
        assert!(coerce(FieldType::Int, Rv::Float(1.5), None, &m).is_err());
        assert_eq!(
            coerce(FieldType::Int, Rv::Text(" 12 ".into()), None, &m).unwrap(),
            Value::Int(12)
        );
        assert_eq!(
            coerce(FieldType::ExoString, Rv::Float(2.0), None, &m).unwrap(),
            Value::ExoString("2.0".into())
        );
        assert_eq!(
            coerce(FieldType::StrRef, Rv::Int(-1), None, &m).unwrap(),
            Value::StrRef(u32::MAX)
        );
    }

    #[test]
    fn list_indexes_count_from_the_end_when_negative() {
        assert_eq!(list_index("0", 2).unwrap(), Some(0));
        assert_eq!(list_index("2", 2).unwrap(), None);
        assert_eq!(list_index("-1", 2).unwrap(), Some(1));
        assert_eq!(list_index("-3", 2).unwrap(), None);
        assert!(list_index("x", 2).is_err());
    }
}
