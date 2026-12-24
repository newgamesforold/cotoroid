// SPDX-License-Identifier: GPL-3.0-or-later

//! GFF V3.2 reader.
//!
//! The reader walks the struct graph from struct 0 with an explicit bound on
//! nesting depth. A struct may be reached at most once and a field may be
//! listed by at most one struct; this makes cycles and shared sub-trees
//! errors, and bounds the amount of work to the sizes of the input sections.
//! Bytes materialised from the field-data section (strings, blobs) are bounded
//! by a budget proportional to the input size, because the format allows
//! several fields to point at the same data.

use super::{
    FieldType, FileType, Gff, GffError, HEADER_SIZE, LocString, LocSubstring, ResRef, Struct, Value,
};
use crate::text;

/// Deepest struct nesting accepted (the root is depth 0).
pub const MAX_DEPTH: usize = 64;
/// Size of a label slot: up to 16 bytes, NUL-padded.
pub const MAX_LABEL_LEN: usize = 16;

const STRUCT_SIZE: usize = 12;
const FIELD_SIZE: usize = 12;

/// Fixed part of the budget for decoded variable-length data.
const BUDGET_BASE: usize = 1 << 20;
/// Per-input-byte part of the budget.
const BUDGET_PER_INPUT_BYTE: usize = 16;

pub(super) fn parse(data: &[u8]) -> Result<Gff, GffError> {
    if data.len() < HEADER_SIZE {
        return Err(GffError::TooShort(data.len()));
    }
    let file_type = FileType([data[0], data[1], data[2], data[3]]);
    if &data[4..8] != b"V3.2" {
        return Err(GffError::UnsupportedVersion([
            data[4], data[5], data[6], data[7],
        ]));
    }
    let h = |i: usize| -> u32 {
        let at = 8 + i * 4;
        u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
    };

    let structs = section(data, "structs", h(0), h(1), STRUCT_SIZE)?;
    let fields = section(data, "fields", h(2), h(3), FIELD_SIZE)?;
    let labels = section(data, "labels", h(4), h(5), MAX_LABEL_LEN)?;
    let field_data = section(data, "field data", h(6), h(7), 1)?;
    let field_indices = section(data, "field indices", h(8), h(9), 1)?;
    let list_indices = section(data, "list indices", h(10), h(11), 1)?;

    let struct_count = structs.len() / STRUCT_SIZE;
    if struct_count == 0 {
        return Err(GffError::NoRoot);
    }
    let field_count = fields.len() / FIELD_SIZE;
    let label_table: Vec<String> = labels
        .as_chunks::<MAX_LABEL_LEN>()
        .0
        .iter()
        .map(|slot| {
            let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
            text::decode(&slot[..end])
        })
        .collect();

    let mut parser = Parser {
        structs,
        fields,
        labels: label_table,
        field_data,
        field_indices,
        list_indices,
        state: vec![State::Unvisited; struct_count],
        field_used: vec![false; field_count],
        budget: BUDGET_BASE.saturating_add(data.len().saturating_mul(BUDGET_PER_INPUT_BYTE)),
    };
    let root = parser.read_struct(0, 0)?;
    Ok(Gff { file_type, root })
}

/// Slice out `count * elem` bytes at `offset`, checking against the input.
fn section<'a>(
    data: &'a [u8],
    name: &'static str,
    offset: u32,
    count: u32,
    elem: usize,
) -> Result<&'a [u8], GffError> {
    let start = u64::from(offset);
    let len = u64::from(count) * elem as u64;
    let end = start + len;
    if end > data.len() as u64 {
        return Err(GffError::SectionOutOfRange(name));
    }
    // Both are bounded by data.len(), so the casts cannot truncate.
    #[allow(clippy::cast_possible_truncation)]
    Ok(&data[start as usize..end as usize])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Unvisited,
    OnPath,
    Done,
}

struct Parser<'a> {
    structs: &'a [u8],
    fields: &'a [u8],
    labels: Vec<String>,
    field_data: &'a [u8],
    field_indices: &'a [u8],
    list_indices: &'a [u8],
    state: Vec<State>,
    field_used: Vec<bool>,
    budget: usize,
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

impl<'a> Parser<'a> {
    fn spend(&mut self, n: usize) -> Result<(), GffError> {
        // A fixed overhead per item keeps the number of items bounded too.
        let cost = n.saturating_add(16);
        self.budget = self
            .budget
            .checked_sub(cost)
            .ok_or(GffError::BudgetExceeded)?;
        Ok(())
    }

    fn read_struct(&mut self, index: u32, depth: usize) -> Result<Struct, GffError> {
        if depth > MAX_DEPTH {
            return Err(GffError::DepthExceeded);
        }
        let i = usize::try_from(index).map_err(|_| GffError::StructIndexOutOfRange(index))?;
        match self.state.get(i).copied() {
            None => return Err(GffError::StructIndexOutOfRange(index)),
            Some(State::OnPath) => return Err(GffError::StructCycle(index)),
            Some(State::Done) => return Err(GffError::StructReused(index)),
            Some(State::Unvisited) => {}
        }
        self.state[i] = State::OnPath;

        let at = i * STRUCT_SIZE;
        let id = le32(self.structs, at);
        let data = le32(self.structs, at + 4);
        let count = le32(self.structs, at + 8);

        let field_ids: Vec<u32> = match count {
            0 => Vec::new(),
            1 => vec![data],
            n => {
                let start = u64::from(data);
                let end = start + u64::from(n) * 4;
                if end > self.field_indices.len() as u64 {
                    return Err(GffError::FieldIndicesOutOfRange {
                        offset: data,
                        count: n,
                    });
                }
                // Bounded by the section length, checked above.
                #[allow(clippy::cast_possible_truncation)]
                let slice = &self.field_indices[start as usize..end as usize];
                slice
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_le_bytes(*c))
                    .collect()
            }
        };

        let mut out = Vec::with_capacity(field_ids.len());
        for field_id in field_ids {
            out.push(self.read_field(field_id, depth)?);
        }
        self.state[i] = State::Done;
        Ok(Struct { id, fields: out })
    }

    fn read_field(&mut self, field_id: u32, depth: usize) -> Result<super::Field, GffError> {
        let fi = usize::try_from(field_id).map_err(|_| GffError::FieldIndexOutOfRange(field_id))?;
        let used = self
            .field_used
            .get_mut(fi)
            .ok_or(GffError::FieldIndexOutOfRange(field_id))?;
        if *used {
            return Err(GffError::FieldReused(field_id));
        }
        *used = true;

        let at = fi * FIELD_SIZE;
        let type_id = le32(self.fields, at);
        let label_id = le32(self.fields, at + 4);
        let data = le32(self.fields, at + 8);

        let label = usize::try_from(label_id)
            .ok()
            .and_then(|l| self.labels.get(l))
            .ok_or(GffError::LabelIndexOutOfRange(label_id))?
            .clone();
        let ty = FieldType::from_id(type_id).ok_or(GffError::UnknownFieldType(type_id))?;
        let value = self.read_value(ty, data, depth)?;
        Ok(super::Field { label, value })
    }

    /// `len` bytes of the field-data section at `offset`.
    fn fd(&self, offset: u32, len: usize) -> Result<&'a [u8], GffError> {
        let start = usize::try_from(offset).map_err(|_| GffError::FieldDataOutOfRange(offset))?;
        let end = start
            .checked_add(len)
            .ok_or(GffError::FieldDataOutOfRange(offset))?;
        self.field_data
            .get(start..end)
            .ok_or(GffError::FieldDataOutOfRange(offset))
    }

    /// `len` bytes at `offset + skip` of the field-data section.
    fn fd_after(&self, offset: u32, skip: u32, len: usize) -> Result<&'a [u8], GffError> {
        let start = offset
            .checked_add(skip)
            .ok_or(GffError::FieldDataOutOfRange(offset))?;
        self.fd(start, len)
    }

    fn fd_u32(&self, offset: u32) -> Result<u32, GffError> {
        let b = self.fd(offset, 4)?;
        Ok(le32(b, 0))
    }

    fn read_value(&mut self, ty: FieldType, data: u32, depth: usize) -> Result<Value, GffError> {
        // Narrowing is intended: small types occupy the low bytes of the slot.
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let v = match ty {
            FieldType::Byte => Value::Byte(data as u8),
            FieldType::Char => Value::Char(data as u8 as i8),
            FieldType::Word => Value::Word(data as u16),
            FieldType::Short => Value::Short(data as u16 as i16),
            FieldType::Dword => Value::Dword(data),
            FieldType::Int => Value::Int(data as i32),
            FieldType::Float => Value::Float(f32::from_bits(data)),
            FieldType::Dword64 => {
                let b = self.fd(data, 8)?;
                Value::Dword64(u64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ]))
            }
            FieldType::Int64 => {
                let b = self.fd(data, 8)?;
                Value::Int64(i64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ]))
            }
            FieldType::Double => {
                let b = self.fd(data, 8)?;
                Value::Double(f64::from_bits(u64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])))
            }
            FieldType::ExoString => {
                let len = self.fd_u32(data)? as usize;
                let bytes = self.fd_after(data, 4, len)?;
                self.spend(len)?;
                Value::ExoString(text::decode(bytes))
            }
            FieldType::ResRef => {
                let len = usize::from(self.fd(data, 1)?[0]);
                let bytes = self.fd_after(data, 1, len)?;
                self.spend(len)?;
                Value::ResRef(ResRef::new(&text::decode(bytes)))
            }
            FieldType::LocString => Value::LocString(self.read_locstring(data)?),
            FieldType::Void => {
                let len = self.fd_u32(data)? as usize;
                let bytes = self.fd_after(data, 4, len)?;
                self.spend(len)?;
                Value::Void(bytes.to_vec())
            }
            FieldType::Struct => Value::Struct(Box::new(self.read_struct(data, depth + 1)?)),
            FieldType::List => Value::List(self.read_list(data, depth)?),
            FieldType::Orientation => {
                let b = self.fd(data, 16)?;
                Value::Orientation([
                    f32::from_bits(le32(b, 0)),
                    f32::from_bits(le32(b, 4)),
                    f32::from_bits(le32(b, 8)),
                    f32::from_bits(le32(b, 12)),
                ])
            }
            FieldType::Vector => {
                let b = self.fd(data, 12)?;
                Value::Vector([
                    f32::from_bits(le32(b, 0)),
                    f32::from_bits(le32(b, 4)),
                    f32::from_bits(le32(b, 8)),
                ])
            }
            FieldType::StrRef => {
                let b = self.fd(data, 8)?;
                if le32(b, 0) != 4 {
                    return Err(GffError::BadStrRef);
                }
                Value::StrRef(le32(b, 4))
            }
        };
        Ok(v)
    }

    fn read_list(&mut self, offset: u32, depth: usize) -> Result<Vec<Struct>, GffError> {
        // KotOR.js writes (and reads) an empty list as offset 0xFFFFFFFF. No
        // real list-indices section can be that large, so this is unambiguous.
        if offset == u32::MAX {
            return Ok(Vec::new());
        }
        let start = usize::try_from(offset).map_err(|_| GffError::ListIndicesOutOfRange(offset))?;
        let head = self
            .list_indices
            .get(start..start.saturating_add(4))
            .filter(|s| s.len() == 4)
            .ok_or(GffError::ListIndicesOutOfRange(offset))?;
        let count = le32(head, 0) as usize;
        let body_end = count
            .checked_mul(4)
            .and_then(|n| n.checked_add(start + 4))
            .ok_or(GffError::ListIndicesOutOfRange(offset))?;
        let body = self
            .list_indices
            .get(start + 4..body_end)
            .ok_or(GffError::ListIndicesOutOfRange(offset))?;
        let ids: Vec<u32> = body
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.push(self.read_struct(id, depth + 1)?);
        }
        Ok(out)
    }

    fn read_locstring(&mut self, offset: u32) -> Result<LocString, GffError> {
        let total = self.fd_u32(offset)? as usize;
        let region = self.fd_after(offset, 4, total)?;
        if region.len() < 8 {
            return Err(GffError::BadLocString("shorter than its fixed header"));
        }
        let strref_raw = le32(region, 0);
        let count = le32(region, 4) as usize;
        let mut rest = &region[8..];
        // Each substring needs at least its 8-byte header.
        if count > rest.len() / 8 {
            return Err(GffError::BadLocString("substring count exceeds the data"));
        }
        let mut substrings = Vec::with_capacity(count);
        let mut pending = Vec::with_capacity(count);
        for _ in 0..count {
            if rest.len() < 8 {
                return Err(GffError::BadLocString("substring header truncated"));
            }
            let id = le32(rest, 0);
            let len = le32(rest, 4) as usize;
            let body = rest
                .get(8..)
                .and_then(|r| r.get(..len))
                .ok_or(GffError::BadLocString("substring overflows the string"))?;
            pending.push((id, body));
            rest = &rest[8 + len..];
        }
        let total_bytes: usize = pending.iter().map(|(_, b)| b.len()).sum();
        self.spend(total_bytes)?;
        for (id, body) in pending {
            substrings.push(LocSubstring {
                id,
                text: text::decode(body),
            });
        }
        Ok(LocString {
            strref: if strref_raw == u32::MAX {
                None
            } else {
                Some(strref_raw)
            },
            substrings,
        })
    }
}
