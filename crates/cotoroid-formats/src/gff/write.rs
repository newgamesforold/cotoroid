// SPDX-License-Identifier: GPL-3.0-or-later

//! GFF V3.2 writer.
//!
//! Layout choices (chosen to match the files shipped with the game, see
//! `specs/formats/gff.md`):
//!
//! * Structs are numbered in depth-first pre-order; the root is struct 0.
//! * Fields are numbered in the order they are visited, depth first: a nested
//!   struct's fields follow the field that holds it.
//! * Labels are stored once, in order of first use.
//! * A struct with several fields gets a contiguous run in the field-indices
//!   section, allocated when the struct is visited; a list likewise gets a
//!   contiguous `[count, indices...]` run in the list-indices section.
//! * Field data is not deduplicated.
//! * `CHAR` and `SHORT` are stored sign-extended to 32 bits (as the xoreos and
//!   PyKotor writers do); the reader only looks at the low bytes.
//!
//! The recursion is bounded by [`MAX_DEPTH`], the same limit the reader
//! enforces, so anything this writer produces can be read back.

use std::collections::BTreeMap;

use super::{
    Field, Gff, GffError, HEADER_SIZE, LocString, MAX_DEPTH, MAX_LABEL_LEN, Struct, Value,
};
use crate::text;

/// Written for the data slot of a struct without fields.
const EMPTY_STRUCT_DATA: u32 = u32::MAX;

pub(super) fn write(gff: &Gff) -> Result<Vec<u8>, GffError> {
    let mut w = Writer::default();
    w.write_struct(&gff.root, 0)?;
    w.finish(gff.file_type.0)
}

#[derive(Default)]
struct Writer {
    structs: Vec<u8>,
    fields: Vec<u8>,
    labels: Vec<u8>,
    label_index: BTreeMap<Vec<u8>, u32>,
    field_data: Vec<u8>,
    field_indices: Vec<u8>,
    list_indices: Vec<u8>,
    struct_count: u32,
    field_count: u32,
}

fn push32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn patch32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn len32(n: usize, what: &'static str) -> Result<u32, GffError> {
    u32::try_from(n).map_err(|_| GffError::TooLarge(what))
}

fn encode(s: &str, what: &'static str) -> Result<Vec<u8>, GffError> {
    text::encode(s).map_err(|_| GffError::Unwritable {
        what,
        reason: "not representable in Windows-1252",
    })
}

impl Writer {
    fn write_struct(&mut self, s: &Struct, depth: usize) -> Result<(), GffError> {
        if depth > MAX_DEPTH {
            return Err(GffError::DepthExceeded);
        }
        self.struct_count = self
            .struct_count
            .checked_add(1)
            .ok_or(GffError::TooLarge("struct count"))?;
        let count = len32(s.fields.len(), "field count")?;

        push32(&mut self.structs, s.id);
        // Offset (in the field-indices section) of this struct's index run.
        let mut run_at = None;
        match count {
            0 => push32(&mut self.structs, EMPTY_STRUCT_DATA),
            // The single field is the next one to be visited.
            1 => push32(&mut self.structs, self.field_count),
            _ => {
                let at = self.field_indices.len();
                push32(&mut self.structs, len32(at, "field indices")?);
                self.field_indices.resize(at + s.fields.len() * 4, 0);
                run_at = Some(at);
            }
        }
        push32(&mut self.structs, count);

        for (k, field) in s.fields.iter().enumerate() {
            if let Some(at) = run_at {
                patch32(&mut self.field_indices, at + k * 4, self.field_count);
            }
            self.write_field(field, depth)?;
        }
        Ok(())
    }

    fn label(&mut self, label: &str) -> Result<u32, GffError> {
        let bytes = encode(label, "label")?;
        if bytes.len() > MAX_LABEL_LEN {
            return Err(GffError::LabelTooLong);
        }
        if bytes.contains(&0) {
            return Err(GffError::Unwritable {
                what: "label",
                reason: "contains NUL",
            });
        }
        if let Some(&i) = self.label_index.get(&bytes) {
            return Ok(i);
        }
        let i = len32(self.label_index.len(), "label count")?;
        self.labels.extend_from_slice(&bytes);
        self.labels
            .resize(self.labels.len() + (MAX_LABEL_LEN - bytes.len()), 0);
        self.label_index.insert(bytes, i);
        Ok(i)
    }

    fn write_field(&mut self, field: &Field, depth: usize) -> Result<(), GffError> {
        let label = self.label(&field.label)?;
        self.field_count = self
            .field_count
            .checked_add(1)
            .ok_or(GffError::TooLarge("field count"))?;
        let ty = field.value.field_type().id();
        let data_off = len32(self.field_data.len(), "field data")?;

        // The field entry goes in before any nested content so that the field
        // numbering is depth first.
        let (data, nested): (u32, Option<&Value>) = match &field.value {
            Value::Byte(v) => (u32::from(*v), None),
            Value::Char(v) => (i32::from(*v).cast_unsigned(), None),
            Value::Word(v) => (u32::from(*v), None),
            Value::Short(v) => (i32::from(*v).cast_unsigned(), None),
            Value::Dword(v) => (*v, None),
            Value::Int(v) => (v.cast_unsigned(), None),
            Value::Float(v) => (v.to_bits(), None),
            Value::Dword64(v) => {
                self.field_data.extend_from_slice(&v.to_le_bytes());
                (data_off, None)
            }
            Value::Int64(v) => {
                self.field_data.extend_from_slice(&v.to_le_bytes());
                (data_off, None)
            }
            Value::Double(v) => {
                self.field_data
                    .extend_from_slice(&v.to_bits().to_le_bytes());
                (data_off, None)
            }
            Value::ExoString(s) => {
                let bytes = encode(s, "CExoString")?;
                push32(&mut self.field_data, len32(bytes.len(), "string length")?);
                self.field_data.extend_from_slice(&bytes);
                (data_off, None)
            }
            Value::ResRef(r) => {
                let bytes = encode(r.as_str(), "CResRef")?;
                let len = u8::try_from(bytes.len()).map_err(|_| GffError::ResRefTooLong)?;
                self.field_data.push(len);
                self.field_data.extend_from_slice(&bytes);
                (data_off, None)
            }
            Value::LocString(l) => {
                self.write_locstring(l)?;
                (data_off, None)
            }
            Value::Void(b) => {
                push32(&mut self.field_data, len32(b.len(), "void length")?);
                self.field_data.extend_from_slice(b);
                (data_off, None)
            }
            Value::Orientation(v) => {
                for x in v {
                    push32(&mut self.field_data, x.to_bits());
                }
                (data_off, None)
            }
            Value::Vector(v) => {
                for x in v {
                    push32(&mut self.field_data, x.to_bits());
                }
                (data_off, None)
            }
            Value::StrRef(v) => {
                push32(&mut self.field_data, 4);
                push32(&mut self.field_data, *v);
                (data_off, None)
            }
            // The nested struct receives the next struct index.
            Value::Struct(_) => (self.struct_count, Some(&field.value)),
            Value::List(_) => (
                len32(self.list_indices.len(), "list indices")?,
                Some(&field.value),
            ),
        };

        push32(&mut self.fields, ty);
        push32(&mut self.fields, label);
        push32(&mut self.fields, data);

        match nested {
            Some(Value::Struct(child)) => self.write_struct(child, depth + 1)?,
            Some(Value::List(items)) => {
                let at = self.list_indices.len();
                push32(&mut self.list_indices, len32(items.len(), "list length")?);
                self.list_indices.resize(at + 4 + items.len() * 4, 0);
                for (k, item) in items.iter().enumerate() {
                    patch32(&mut self.list_indices, at + 4 + k * 4, self.struct_count);
                    self.write_struct(item, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn write_locstring(&mut self, l: &LocString) -> Result<(), GffError> {
        if l.strref == Some(u32::MAX) {
            return Err(GffError::Unwritable {
                what: "CExoLocString StrRef",
                reason: "0xFFFFFFFF is the marker for no StrRef; use None",
            });
        }
        let mut body = Vec::new();
        push32(&mut body, l.strref.unwrap_or(u32::MAX));
        push32(&mut body, len32(l.substrings.len(), "substring count")?);
        for sub in &l.substrings {
            let bytes = encode(&sub.text, "CExoLocString substring")?;
            push32(&mut body, sub.id);
            push32(&mut body, len32(bytes.len(), "substring length")?);
            body.extend_from_slice(&bytes);
        }
        push32(&mut self.field_data, len32(body.len(), "locstring length")?);
        self.field_data.extend_from_slice(&body);
        Ok(())
    }

    fn finish(self, file_type: [u8; 4]) -> Result<Vec<u8>, GffError> {
        let struct_offset = HEADER_SIZE;
        let field_offset = struct_offset + self.structs.len();
        let label_offset = field_offset + self.fields.len();
        let data_offset = label_offset + self.labels.len();
        let indices_offset = data_offset + self.field_data.len();
        let lists_offset = indices_offset + self.field_indices.len();
        let total = lists_offset + self.list_indices.len();
        len32(total, "file size")?;

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&file_type);
        out.extend_from_slice(b"V3.2");
        push32(&mut out, len32(struct_offset, "offset")?);
        push32(&mut out, self.struct_count);
        push32(&mut out, len32(field_offset, "offset")?);
        push32(&mut out, self.field_count);
        push32(&mut out, len32(label_offset, "offset")?);
        push32(&mut out, len32(self.label_index.len(), "label count")?);
        push32(&mut out, len32(data_offset, "offset")?);
        push32(&mut out, len32(self.field_data.len(), "field data")?);
        push32(&mut out, len32(indices_offset, "offset")?);
        push32(&mut out, len32(self.field_indices.len(), "field indices")?);
        push32(&mut out, len32(lists_offset, "offset")?);
        push32(&mut out, len32(self.list_indices.len(), "list indices")?);
        out.extend_from_slice(&self.structs);
        out.extend_from_slice(&self.fields);
        out.extend_from_slice(&self.labels);
        out.extend_from_slice(&self.field_data);
        out.extend_from_slice(&self.field_indices);
        out.extend_from_slice(&self.list_indices);
        Ok(out)
    }
}
