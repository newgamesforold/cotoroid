// SPDX-License-Identifier: GPL-3.0-or-later

//! Mutations of a CSB payload for the restore tests and the `world_restore`
//! fuzz target: find every entity id in a payload and rewrite it.
//!
//! The walker reads the CSB layout (`cotoroid_save::native::csb`): a name
//! table, then a value tree. An entity id is a struct of two unsigned
//! fields, `index` then `generation`.

#![allow(dead_code, unreachable_pub)]

const T_SOME: u8 = 0x04;
const T_U: u8 = 0x05;
const T_I: u8 = 0x06;
const T_STR: u8 = 0x0C;
const T_BYTES: u8 = 0x0D;
const T_SEQ: u8 = 0x0E;
const T_MAP: u8 = 0x0F;
const T_STRUCT: u8 = 0x10;
const T_IDENT: u8 = 0x11;
const T_ENUM: u8 = 0x12;
const T_CHAR: u8 = 0x0B;

/// The byte spans (start, end) of the `index` and `generation` varints of
/// one entity id.
#[derive(Debug, Clone, Copy)]
pub struct IdSpan {
    pub index: (usize, usize),
    pub generation: (usize, usize),
}

fn varint(b: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let byte = *b.get(*pos)?;
        *pos += 1;
        if shift >= 64 {
            return None;
        }
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
}

fn walk(
    b: &[u8],
    pos: &mut usize,
    names: &[String],
    field: &str,
    out: &mut Walked,
    depth: usize,
) -> Option<()> {
    if depth > 200 {
        return None;
    }
    let tag = *b.get(*pos)?;
    *pos += 1;
    match tag {
        0x00..=0x03 => {}
        T_SOME => walk(b, pos, names, field, out, depth + 1)?,
        T_U => {
            let start = *pos;
            varint(b, pos)?;
            out.uints.push((start, *pos));
            out.fields.push(field.to_owned());
        }
        T_I => {
            let start = *pos;
            varint(b, pos)?;
            out.ints.push((start, *pos));
            out.int_fields.push(field.to_owned());
        }
        T_CHAR => {
            varint(b, pos)?;
        }
        0x07 | 0x08 => *pos += 16,
        0x09 => *pos += 4,
        0x0A => *pos += 8,
        T_STR | T_BYTES => {
            let n = usize::try_from(varint(b, pos)?).ok()?;
            *pos = pos.checked_add(n)?;
        }
        T_SEQ => {
            let n = varint(b, pos)?;
            for _ in 0..n {
                walk(b, pos, names, field, out, depth + 1)?;
            }
        }
        T_MAP => {
            let n = varint(b, pos)?;
            for _ in 0..n {
                walk(b, pos, names, field, out, depth + 1)?;
                walk(b, pos, names, field, out, depth + 1)?;
            }
        }
        T_STRUCT => {
            let n = varint(b, pos)?;
            let mut spans: Vec<(usize, usize, bool)> = Vec::new();
            let mut fields: Vec<&str> = Vec::new();
            for _ in 0..n {
                let name = usize::try_from(varint(b, pos)?).ok()?;
                let fname = names.get(name)?.as_str();
                fields.push(fname);
                let is_u = *b.get(*pos)? == T_U;
                let start = *pos + 1;
                walk(b, pos, names, fname, out, depth + 1)?;
                spans.push((start, *pos, is_u));
            }
            if fields == ["index", "generation"] && spans.iter().all(|s| s.2) {
                out.ids.push(IdSpan {
                    index: (spans[0].0, spans[0].1),
                    generation: (spans[1].0, spans[1].1),
                });
            }
        }
        T_IDENT => {
            varint(b, pos)?;
        }
        T_ENUM => {
            varint(b, pos)?;
            walk(b, pos, names, field, out, depth + 1)?;
        }
        _ => return None,
    }
    Some(())
}

/// What a walk of the payload found.
#[derive(Debug, Default)]
pub struct Walked {
    /// Every entity id, in payload order.
    pub ids: Vec<IdSpan>,
    /// The byte span of every unsigned integer's varint, in payload order.
    pub uints: Vec<(usize, usize)>,
    /// The name of the struct field each of those integers sits in (the
    /// nearest one above it).
    pub fields: Vec<String>,
    /// The byte span of every signed integer's varint (zigzag), in payload order.
    pub ints: Vec<(usize, usize)>,
    /// The struct field each of those sits in.
    pub int_fields: Vec<String>,
}

/// Walks the payload; empty when it does not walk.
pub fn walk_payload(payload: &[u8]) -> Walked {
    let mut pos = 0;
    let mut names = Vec::new();
    let Some(count) = varint(payload, &mut pos) else {
        return Walked::default();
    };
    for _ in 0..count {
        let Some(len) = varint(payload, &mut pos).and_then(|l| usize::try_from(l).ok()) else {
            return Walked::default();
        };
        let Some(raw) = payload.get(pos..pos.saturating_add(len)) else {
            return Walked::default();
        };
        names.push(String::from_utf8_lossy(raw).into_owned());
        pos += len;
    }
    let mut out = Walked::default();
    if walk(payload, &mut pos, &names, "", &mut out, 0).is_none() {
        return Walked::default();
    }
    out
}

/// Every entity id in the payload, in payload order. Empty when the payload
/// does not walk.
pub fn entity_id_spans(payload: &[u8]) -> Vec<IdSpan> {
    walk_payload(payload).ids
}

/// The payload with the unsigned integer at `spans[which]` set to `value`.
pub fn set_uint(payload: &[u8], spans: &[(usize, usize)], which: usize, value: u64) -> Vec<u8> {
    let Some(span) = spans.get(which) else {
        return payload.to_vec();
    };
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.extend_from_slice(&payload[..span.0]);
    put_varint(value, &mut out);
    out.extend_from_slice(&payload[span.1..]);
    out
}

fn put_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The payload with the entity id at `spans[which]` rewritten to
/// (`index`, `generation`). Other ids are untouched.
pub fn retarget(
    payload: &[u8],
    spans: &[IdSpan],
    which: usize,
    index: u32,
    generation: u32,
) -> Vec<u8> {
    let Some(span) = spans.get(which) else {
        return payload.to_vec();
    };
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.extend_from_slice(&payload[..span.index.0]);
    put_varint(u64::from(index), &mut out);
    out.extend_from_slice(&payload[span.index.1..span.generation.0]);
    put_varint(u64::from(generation), &mut out);
    out.extend_from_slice(&payload[span.generation.1..]);
    out
}

/// The value of the unsigned integer at `span`.
pub fn uint_value(payload: &[u8], span: (usize, usize)) -> u64 {
    let mut pos = span.0;
    varint(payload, &mut pos).unwrap_or(0)
}

/// The payload with the signed integer at `spans[which]` set to `value`.
pub fn set_int(payload: &[u8], spans: &[(usize, usize)], which: usize, value: i64) -> Vec<u8> {
    let zigzag = ((value << 1) ^ (value >> 63)) as u64;
    set_uint(payload, spans, which, zigzag)
}
