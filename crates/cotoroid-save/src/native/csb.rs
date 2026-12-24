// SPDX-License-Identifier: GPL-3.0-or-later

//! CSB, the Cotoroid serde binary encoding of a Cotoroid save's payload
//! (ADR-0031 decision 4, `specs/saves.md` section 13).
//!
//! A self-describing, deterministic binary encoding of the serde data model:
//! every value starts with a one-byte tag, so a reader can skip what it does
//! not know and name what it misses; struct fields and enum variants are
//! named, so a field added with `#[serde(default)]` keeps older saves
//! readable and a reordered field changes nothing. Names are interned: the
//! blob starts with the table of every field and variant name in the order
//! they were first written, and values refer to them by index.
//!
//! ```text
//! blob   = count(names) name* value          (the whole input is used)
//! name   = varint(len) utf8-bytes
//! value  = UNIT | FALSE | TRUE | NONE | SOME value
//!        | U varint | I zigzag-varint | U128 16 bytes | I128 16 bytes
//!        | F32 4 bytes | F64 8 bytes | CHAR varint | STR varint(len) bytes
//!        | BYTES varint(len) bytes | SEQ varint(n) value{n}
//!        | MAP varint(n) (value value){n} | STRUCT varint(n) (name-index value){n}
//!        | IDENT name-index                     (a unit variant)
//!        | ENUM name-index value                (a variant with data)
//! ```
//!
//! Integers are little-endian; varints are LEB128 and must be canonical (no
//! redundant trailing group). Floats are their exact bits, so every value,
//! NaN included, comes back unchanged. A newtype struct is its inner value.
//! Maps are pairs, so any key type works (struct keys included), in the
//! order the map iterates (sorted for `BTreeMap`). The same value always
//! gives the same bytes.
//!
//! **Untrusted input.** Decoding never panics: every count is checked
//! against the bytes left before anything is allocated from it, nesting is
//! bounded by [`MAX_DEPTH`], names by [`MAX_NAMES`] and [`MAX_NAME_LEN`],
//! strings are checked UTF-8, and trailing bytes are an error.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, DeserializeSeed, Visitor};
use serde::ser::{self, Serialize};

pub mod size;
pub use size::{PathSize, Repeat, SizeProfile, size_profile, size_profile_grouped};

/// Deepest nesting of containers (sequences, maps, structs, options,
/// variants) a blob may have.
pub const MAX_DEPTH: usize = 256;
/// Most distinct names (fields and variants) in one blob.
pub const MAX_NAMES: usize = 65_536;
/// Longest name, in bytes.
pub const MAX_NAME_LEN: usize = 1_024;

const T_UNIT: u8 = 0x00;
const T_FALSE: u8 = 0x01;
const T_TRUE: u8 = 0x02;
const T_NONE: u8 = 0x03;
const T_SOME: u8 = 0x04;
const T_U: u8 = 0x05;
const T_I: u8 = 0x06;
const T_U128: u8 = 0x07;
const T_I128: u8 = 0x08;
const T_F32: u8 = 0x09;
const T_F64: u8 = 0x0A;
const T_CHAR: u8 = 0x0B;
const T_STR: u8 = 0x0C;
const T_BYTES: u8 = 0x0D;
const T_SEQ: u8 = 0x0E;
const T_MAP: u8 = 0x0F;
const T_STRUCT: u8 = 0x10;
const T_IDENT: u8 = 0x11;
const T_ENUM: u8 = 0x12;

/// An encoding or decoding error. The message names positions, tags and
/// counts, never data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsbError {
    message: String,
}

impl CsbError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    fn at(pos: usize, message: impl fmt::Display) -> Self {
        Self::new(format!("byte {pos}: {message}"))
    }

    /// The message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CsbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CsbError {}

impl ser::Error for CsbError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg.to_string())
    }
}

impl de::Error for CsbError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg.to_string())
    }
}

type Result<T> = std::result::Result<T, CsbError>;

/// Encodes `value`.
///
/// # Errors
///
/// [`CsbError`] when the value's `Serialize` reports one, a sequence or map
/// produces another number of elements than it announced, or the names
/// exceed [`MAX_NAMES`] or [`MAX_NAME_LEN`].
pub fn to_vec<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let mut enc = Encoder::default();
    value.serialize(&mut enc)?;
    let mut out = Vec::with_capacity(enc.out.len() + 16 * enc.names.len() + 8);
    put_varint(&mut out, enc.names.len() as u64);
    for name in &enc.names {
        put_varint(&mut out, name.len() as u64);
        out.extend_from_slice(name.as_bytes());
    }
    out.extend_from_slice(&enc.out);
    Ok(out)
}

/// Decodes a `T` from the whole of `bytes`.
///
/// # Errors
///
/// [`CsbError`] when the bytes are not a well-formed blob, do not fit `T`,
/// or have bytes left over.
pub fn from_slice<'a, T: de::Deserialize<'a>>(bytes: &'a [u8]) -> Result<T> {
    let mut dec = Decoder::new(bytes)?;
    let value = T::deserialize(&mut dec)?;
    if dec.pos != dec.input.len() {
        return Err(CsbError::at(
            dec.pos,
            format!("{} trailing bytes", dec.input.len() - dec.pos),
        ));
    }
    Ok(value)
}

/// Checks that `bytes` is one well-formed blob (every tag, count, name and
/// string), without a target type. Returns the number of values.
///
/// # Errors
///
/// [`CsbError`] as [`from_slice`].
pub fn validate(bytes: &[u8]) -> Result<u64> {
    let mut dec = Decoder::new(bytes)?;
    let mut count = 0;
    dec.skip_value(&mut count)?;
    if dec.pos != dec.input.len() {
        return Err(CsbError::at(
            dec.pos,
            format!("{} trailing bytes", dec.input.len() - dec.pos),
        ));
    }
    Ok(count)
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

const fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

const fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

// ---------------------------------------------------------------- encoder

#[derive(Debug, Default)]
struct Encoder {
    names: Vec<String>,
    index: BTreeMap<String, u64>,
    out: Vec<u8>,
}

impl Encoder {
    fn name(&mut self, name: &str) -> Result<u64> {
        if let Some(i) = self.index.get(name) {
            return Ok(*i);
        }
        if name.len() > MAX_NAME_LEN {
            return Err(CsbError::new(format!(
                "a name of {} bytes is longer than {MAX_NAME_LEN}",
                name.len()
            )));
        }
        if self.names.len() >= MAX_NAMES {
            return Err(CsbError::new(format!("more than {MAX_NAMES} names")));
        }
        let i = self.names.len() as u64;
        self.names.push(name.to_owned());
        self.index.insert(name.to_owned(), i);
        Ok(i)
    }

    fn tag(&mut self, tag: u8) {
        self.out.push(tag);
    }

    fn varint(&mut self, v: u64) {
        put_varint(&mut self.out, v);
    }

    fn name_ref(&mut self, name: &str) -> Result<()> {
        let i = self.name(name)?;
        self.varint(i);
        Ok(())
    }
}

/// A sequence, map or struct being written: elements go to a side buffer
/// when the length was not announced, and the count is checked at the end.
#[derive(Debug)]
struct Compound<'a> {
    enc: &'a mut Encoder,
    announced: Option<usize>,
    written: usize,
    /// The encoder's output while elements of an unannounced length are
    /// written to a fresh buffer.
    parked: Option<Vec<u8>>,
    /// The kind of container, for messages.
    kind: &'static str,
}

impl<'a> Compound<'a> {
    fn open(enc: &'a mut Encoder, tag: u8, len: Option<usize>, kind: &'static str) -> Self {
        enc.tag(tag);
        let parked = match len {
            Some(n) => {
                enc.varint(n as u64);
                None
            }
            None => Some(std::mem::take(&mut enc.out)),
        };
        Self {
            enc,
            announced: len,
            written: 0,
            parked,
            kind,
        }
    }

    fn close(self) -> Result<()> {
        if let Some(mut outer) = self.parked {
            let body = std::mem::take(&mut self.enc.out);
            put_varint(&mut outer, self.written as u64);
            outer.extend_from_slice(&body);
            self.enc.out = outer;
            return Ok(());
        }
        match self.announced {
            Some(n) if n != self.written => Err(CsbError::new(format!(
                "a {} announced {n} elements and wrote {}",
                self.kind, self.written
            ))),
            _ => Ok(()),
        }
    }
}

impl<'a> ser::Serializer for &'a mut Encoder {
    type Ok = ();
    type Error = CsbError;
    type SerializeSeq = Compound<'a>;
    type SerializeTuple = Tuple<'a>;
    type SerializeTupleStruct = Tuple<'a>;
    type SerializeTupleVariant = Tuple<'a>;
    type SerializeMap = Compound<'a>;
    type SerializeStruct = Compound<'a>;
    type SerializeStructVariant = Compound<'a>;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn serialize_bool(self, v: bool) -> Result<()> {
        self.tag(if v { T_TRUE } else { T_FALSE });
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> Result<()> {
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i16(self, v: i16) -> Result<()> {
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i32(self, v: i32) -> Result<()> {
        self.serialize_i64(i64::from(v))
    }
    fn serialize_i64(self, v: i64) -> Result<()> {
        self.tag(T_I);
        self.varint(zigzag(v));
        Ok(())
    }
    fn serialize_i128(self, v: i128) -> Result<()> {
        self.tag(T_I128);
        self.out.extend_from_slice(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<()> {
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u16(self, v: u16) -> Result<()> {
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u32(self, v: u32) -> Result<()> {
        self.serialize_u64(u64::from(v))
    }
    fn serialize_u64(self, v: u64) -> Result<()> {
        self.tag(T_U);
        self.varint(v);
        Ok(())
    }
    fn serialize_u128(self, v: u128) -> Result<()> {
        self.tag(T_U128);
        self.out.extend_from_slice(&v.to_le_bytes());
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<()> {
        self.tag(T_F32);
        self.out.extend_from_slice(&v.to_bits().to_le_bytes());
        Ok(())
    }
    fn serialize_f64(self, v: f64) -> Result<()> {
        self.tag(T_F64);
        self.out.extend_from_slice(&v.to_bits().to_le_bytes());
        Ok(())
    }
    fn serialize_char(self, v: char) -> Result<()> {
        self.tag(T_CHAR);
        self.varint(u64::from(u32::from(v)));
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<()> {
        self.tag(T_STR);
        self.varint(v.len() as u64);
        self.out.extend_from_slice(v.as_bytes());
        Ok(())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<()> {
        self.tag(T_BYTES);
        self.varint(v.len() as u64);
        self.out.extend_from_slice(v);
        Ok(())
    }
    fn serialize_none(self) -> Result<()> {
        self.tag(T_NONE);
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<()> {
        self.tag(T_SOME);
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<()> {
        self.tag(T_UNIT);
        Ok(())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<()> {
        self.serialize_unit()
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<()> {
        self.tag(T_IDENT);
        self.name_ref(variant)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<()> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<()> {
        self.tag(T_ENUM);
        self.name_ref(variant)?;
        value.serialize(self)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Compound<'a>> {
        Ok(Compound::open(self, T_SEQ, len, "sequence"))
    }
    fn serialize_tuple(self, len: usize) -> Result<Tuple<'a>> {
        Ok(Tuple(Compound::open(self, T_SEQ, Some(len), "tuple")))
    }
    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Tuple<'a>> {
        self.serialize_tuple(len)
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Tuple<'a>> {
        self.tag(T_ENUM);
        self.name_ref(variant)?;
        self.serialize_tuple(len)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Compound<'a>> {
        Ok(Compound::open(self, T_MAP, len, "map"))
    }
    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<Compound<'a>> {
        Ok(Compound::open(self, T_STRUCT, Some(len), "struct"))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Compound<'a>> {
        self.tag(T_ENUM);
        self.name_ref(variant)?;
        self.serialize_struct("", len)
    }
}

/// A tuple: a sequence whose length was announced.
#[derive(Debug)]
struct Tuple<'a>(Compound<'a>);

impl ser::SerializeSeq for Compound<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.written += 1;
        value.serialize(&mut *self.enc)
    }
    fn end(self) -> Result<()> {
        self.close()
    }
}

impl ser::SerializeTuple for Tuple<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        ser::SerializeSeq::serialize_element(&mut self.0, value)
    }
    fn end(self) -> Result<()> {
        self.0.close()
    }
}

impl ser::SerializeTupleStruct for Tuple<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        ser::SerializeSeq::serialize_element(&mut self.0, value)
    }
    fn end(self) -> Result<()> {
        self.0.close()
    }
}

impl ser::SerializeTupleVariant for Tuple<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        ser::SerializeSeq::serialize_element(&mut self.0, value)
    }
    fn end(self) -> Result<()> {
        self.0.close()
    }
}

impl ser::SerializeMap for Compound<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<()> {
        self.written += 1;
        key.serialize(&mut *self.enc)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        value.serialize(&mut *self.enc)
    }
    fn end(self) -> Result<()> {
        self.close()
    }
}

impl ser::SerializeStruct for Compound<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<()> {
        self.written += 1;
        self.enc.name_ref(key)?;
        value.serialize(&mut *self.enc)
    }
    fn end(self) -> Result<()> {
        self.close()
    }
}

impl ser::SerializeStructVariant for Compound<'_> {
    type Ok = ();
    type Error = CsbError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<()> {
        ser::SerializeStruct::serialize_field(self, key, value)
    }
    fn end(self) -> Result<()> {
        self.close()
    }
}

// ---------------------------------------------------------------- decoder

#[derive(Debug)]
struct Decoder<'de> {
    input: &'de [u8],
    pos: usize,
    names: Vec<&'de str>,
    depth: usize,
}

impl<'de> Decoder<'de> {
    fn new(input: &'de [u8]) -> Result<Self> {
        let mut dec = Self {
            input,
            pos: 0,
            names: Vec::new(),
            depth: 0,
        };
        let count = dec.count(1, "names")?;
        if count > MAX_NAMES {
            return Err(CsbError::at(
                0,
                format!("{count} names, more than {MAX_NAMES}"),
            ));
        }
        dec.names.reserve(count);
        for _ in 0..count {
            let at = dec.pos;
            let len = dec.count(1, "name length")?;
            if len > MAX_NAME_LEN {
                return Err(CsbError::at(at, format!("a name of {len} bytes")));
            }
            let bytes = dec.take(len)?;
            let name =
                std::str::from_utf8(bytes).map_err(|_| CsbError::at(at, "a name is not UTF-8"))?;
            dec.names.push(name);
        }
        Ok(dec)
    }

    fn left(&self) -> usize {
        self.input.len().saturating_sub(self.pos)
    }

    fn byte(&mut self) -> Result<u8> {
        let b = *self
            .input
            .get(self.pos)
            .ok_or_else(|| CsbError::at(self.pos, "unexpected end"))?;
        self.pos += 1;
        Ok(b)
    }

    fn peek(&self) -> Result<u8> {
        self.input
            .get(self.pos)
            .copied()
            .ok_or_else(|| CsbError::at(self.pos, "unexpected end"))
    }

    fn take(&mut self, n: usize) -> Result<&'de [u8]> {
        let start = self.pos;
        let end = start
            .checked_add(n)
            .filter(|e| *e <= self.input.len())
            .ok_or_else(|| CsbError::at(start, format!("{n} bytes past the end")))?;
        let s = self
            .input
            .get(start..end)
            .ok_or_else(|| CsbError::at(start, "out of range"))?;
        self.pos = end;
        Ok(s)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let s = self.take(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        Ok(a)
    }

    fn varint(&mut self) -> Result<u64> {
        let at = self.pos;
        let mut v: u64 = 0;
        for i in 0..10u32 {
            let b = self.byte()?;
            let bits = u64::from(b & 0x7F);
            if i == 9 && bits > 1 {
                return Err(CsbError::at(at, "varint overflows 64 bits"));
            }
            v |= bits << (7 * i);
            if b & 0x80 == 0 {
                if i > 0 && b == 0 {
                    return Err(CsbError::at(at, "varint is not canonical"));
                }
                return Ok(v);
            }
        }
        Err(CsbError::at(at, "varint longer than 10 bytes"))
    }

    /// A count of items that each need at least `min_bytes` bytes, checked
    /// against the bytes left.
    fn count(&mut self, min_bytes: usize, what: &str) -> Result<usize> {
        let at = self.pos;
        let n = self.varint()?;
        let n = usize::try_from(n).map_err(|_| CsbError::at(at, format!("{what}: {n}")))?;
        if n.saturating_mul(min_bytes) > self.left() {
            return Err(CsbError::at(
                at,
                format!("{what}: {n} does not fit in the {} bytes left", self.left()),
            ));
        }
        Ok(n)
    }

    fn name(&mut self) -> Result<&'de str> {
        let at = self.pos;
        let i = self.varint()?;
        usize::try_from(i)
            .ok()
            .and_then(|i| self.names.get(i).copied())
            .ok_or_else(|| CsbError::at(at, format!("name index {i} is not in the table")))
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(CsbError::at(
                self.pos,
                format!("nested deeper than {MAX_DEPTH}"),
            ));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn str_body(&mut self) -> Result<&'de str> {
        let at = self.pos;
        let n = self.count(1, "string length")?;
        let bytes = self.take(n)?;
        std::str::from_utf8(bytes).map_err(|_| CsbError::at(at, "a string is not UTF-8"))
    }

    fn unexpected(&self, tag: u8, wanted: &str) -> CsbError {
        CsbError::at(
            self.pos.saturating_sub(1),
            format!("tag 0x{tag:02x} where {wanted} was expected"),
        )
    }

    fn char_body(&mut self) -> Result<char> {
        let at = self.pos;
        let v = self.varint()?;
        u32::try_from(v)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| CsbError::at(at, "not a char"))
    }

    /// Skips one value, counting the values seen (for [`validate`]).
    fn skip_value(&mut self, count: &mut u64) -> Result<()> {
        *count += 1;
        let tag = self.byte()?;
        match tag {
            T_UNIT | T_FALSE | T_TRUE | T_NONE => Ok(()),
            T_SOME => {
                self.enter()?;
                self.skip_value(count)?;
                self.leave();
                Ok(())
            }
            T_U | T_I => self.varint().map(|_| ()),
            T_U128 | T_I128 => self.take(16).map(|_| ()),
            T_F32 => self.take(4).map(|_| ()),
            T_F64 => self.take(8).map(|_| ()),
            T_CHAR => self.char_body().map(|_| ()),
            T_STR => self.str_body().map(|_| ()),
            T_BYTES => {
                let n = self.count(1, "byte length")?;
                self.take(n).map(|_| ())
            }
            T_SEQ | T_MAP | T_STRUCT => {
                let per = if tag == T_SEQ { 1 } else { 2 };
                let n = self.count(per, "elements")?;
                self.enter()?;
                for _ in 0..n {
                    if tag == T_STRUCT {
                        self.name()?;
                    } else if tag == T_MAP {
                        self.skip_value(count)?;
                    }
                    self.skip_value(count)?;
                }
                self.leave();
                Ok(())
            }
            T_IDENT => self.name().map(|_| ()),
            T_ENUM => {
                self.name()?;
                self.enter()?;
                self.skip_value(count)?;
                self.leave();
                Ok(())
            }
            other => Err(self.unexpected(other, "a value")),
        }
    }

    fn any<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value> {
        let tag = self.byte()?;
        match tag {
            T_UNIT => visitor.visit_unit(),
            T_FALSE => visitor.visit_bool(false),
            T_TRUE => visitor.visit_bool(true),
            T_NONE => visitor.visit_none(),
            T_SOME => {
                self.enter()?;
                let v = visitor.visit_some(&mut *self)?;
                self.leave();
                Ok(v)
            }
            T_U => {
                let v = self.varint()?;
                visitor.visit_u64(v)
            }
            T_I => {
                let v = self.varint()?;
                visitor.visit_i64(unzigzag(v))
            }
            T_U128 => {
                let v = u128::from_le_bytes(self.array::<16>()?);
                visitor.visit_u128(v)
            }
            T_I128 => {
                let v = i128::from_le_bytes(self.array::<16>()?);
                visitor.visit_i128(v)
            }
            T_F32 => {
                let v = f32::from_bits(u32::from_le_bytes(self.array::<4>()?));
                visitor.visit_f32(v)
            }
            T_F64 => {
                let v = f64::from_bits(u64::from_le_bytes(self.array::<8>()?));
                visitor.visit_f64(v)
            }
            T_CHAR => {
                let c = self.char_body()?;
                visitor.visit_char(c)
            }
            T_STR => {
                let s = self.str_body()?;
                visitor.visit_borrowed_str(s)
            }
            T_BYTES => {
                let n = self.count(1, "byte length")?;
                let b = self.take(n)?;
                visitor.visit_borrowed_bytes(b)
            }
            T_SEQ => {
                let n = self.count(1, "sequence length")?;
                self.with_seq(n, visitor)
            }
            T_MAP => {
                let n = self.count(2, "map length")?;
                self.with_map(n, false, visitor)
            }
            T_STRUCT => {
                let n = self.count(2, "struct fields")?;
                self.with_map(n, true, visitor)
            }
            T_IDENT => {
                let s = self.name()?;
                visitor.visit_borrowed_str(s)
            }
            T_ENUM => {
                // Seen without a target enum type: a one-entry map, as JSON
                // shows a variant with data.
                self.enter()?;
                let v = visitor.visit_map(VariantAsMap {
                    dec: &mut *self,
                    state: 0,
                })?;
                self.leave();
                Ok(v)
            }
            other => Err(self.unexpected(other, "a value")),
        }
    }

    fn with_seq<V: Visitor<'de>>(&mut self, n: usize, visitor: V) -> Result<V::Value> {
        self.enter()?;
        let mut access = Seq {
            dec: &mut *self,
            left: n,
        };
        let v = visitor.visit_seq(&mut access)?;
        let left = access.left;
        if left != 0 {
            return Err(CsbError::at(
                self.pos,
                format!("{left} sequence elements were not read"),
            ));
        }
        self.leave();
        Ok(v)
    }

    fn with_map<V: Visitor<'de>>(&mut self, n: usize, named: bool, visitor: V) -> Result<V::Value> {
        self.enter()?;
        let mut access = Map {
            dec: &mut *self,
            left: n,
            named,
        };
        let v = visitor.visit_map(&mut access)?;
        let left = access.left;
        if left != 0 {
            return Err(CsbError::at(
                self.pos,
                format!("{left} map entries were not read"),
            ));
        }
        self.leave();
        Ok(v)
    }
}

#[derive(Debug)]
struct Seq<'a, 'de> {
    dec: &'a mut Decoder<'de>,
    left: usize,
}

impl<'de> de::SeqAccess<'de> for Seq<'_, 'de> {
    type Error = CsbError;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(&mut *self.dec).map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.left.min(self.dec.left()))
    }
}

#[derive(Debug)]
struct Map<'a, 'de> {
    dec: &'a mut Decoder<'de>,
    left: usize,
    /// Struct fields: the keys are name indices.
    named: bool,
}

impl<'de> de::MapAccess<'de> for Map<'_, 'de> {
    type Error = CsbError;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        if self.named {
            let name = self.dec.name()?;
            seed.deserialize(de::value::BorrowedStrDeserializer::<CsbError>::new(name))
                .map(Some)
        } else {
            seed.deserialize(&mut *self.dec).map(Some)
        }
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        seed.deserialize(&mut *self.dec)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.left.min(self.dec.left()))
    }
}

/// A variant with data seen through `deserialize_any`: `{name: value}`.
#[derive(Debug)]
struct VariantAsMap<'a, 'de> {
    dec: &'a mut Decoder<'de>,
    state: u8,
}

impl<'de> de::MapAccess<'de> for VariantAsMap<'_, 'de> {
    type Error = CsbError;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        if self.state != 0 {
            return Ok(None);
        }
        self.state = 1;
        let name = self.dec.name()?;
        seed.deserialize(de::value::BorrowedStrDeserializer::<CsbError>::new(name))
            .map(Some)
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        self.state = 2;
        seed.deserialize(&mut *self.dec)
    }
}

/// A variant read for a target enum type.
#[derive(Debug)]
struct Variant<'a, 'de> {
    dec: &'a mut Decoder<'de>,
    /// The variant carries data (`ENUM`), not only its name (`IDENT`).
    data: bool,
}

impl<'de> de::EnumAccess<'de> for Variant<'_, 'de> {
    type Error = CsbError;
    type Variant = Self;
    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self)> {
        let name = self.dec.name()?;
        let v = seed.deserialize(de::value::BorrowedStrDeserializer::<CsbError>::new(name))?;
        Ok((v, self))
    }
}

impl<'de> de::VariantAccess<'de> for Variant<'_, 'de> {
    type Error = CsbError;
    fn unit_variant(self) -> Result<()> {
        if self.data {
            // A unit variant written with data: accept an explicit unit.
            let tag = self.dec.byte()?;
            if tag != T_UNIT {
                return Err(self.dec.unexpected(tag, "a unit variant"));
            }
        }
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value> {
        if !self.data {
            return Err(CsbError::at(
                self.dec.pos,
                "a variant without data where data was expected",
            ));
        }
        seed.deserialize(&mut *self.dec)
    }
    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value> {
        if !self.data {
            return Err(CsbError::at(
                self.dec.pos,
                "a variant without data where a tuple was expected",
            ));
        }
        de::Deserializer::deserialize_seq(&mut *self.dec, visitor)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        if !self.data {
            return Err(CsbError::at(
                self.dec.pos,
                "a variant without data where fields were expected",
            ));
        }
        de::Deserializer::deserialize_map(&mut *self.dec, visitor)
    }
}

macro_rules! forward_any {
    ($($name:ident)*) => {
        $(
            fn $name<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
                self.any(visitor)
            }
        )*
    };
}

impl<'de> de::Deserializer<'de> for &mut Decoder<'de> {
    type Error = CsbError;

    fn is_human_readable(&self) -> bool {
        false
    }

    forward_any! {
        deserialize_any deserialize_bool deserialize_i8 deserialize_i16 deserialize_i32
        deserialize_i64 deserialize_i128 deserialize_u8 deserialize_u16 deserialize_u32
        deserialize_u64 deserialize_u128 deserialize_f32 deserialize_f64 deserialize_char
        deserialize_str deserialize_string deserialize_bytes deserialize_byte_buf
        deserialize_unit deserialize_identifier deserialize_ignored_any
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.peek()? {
            T_NONE | T_SOME | T_UNIT => self.any(visitor),
            other => {
                self.pos += 1;
                Err(self.unexpected(other, "an option"))
            }
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        self.any(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        self.enter()?;
        let v = visitor.visit_newtype_struct(&mut *self)?;
        self.leave();
        Ok(v)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.peek()? {
            T_SEQ | T_BYTES => self.any(visitor),
            other => {
                self.pos += 1;
                Err(self.unexpected(other, "a sequence"))
            }
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.peek()? {
            T_MAP | T_STRUCT => self.any(visitor),
            other => {
                self.pos += 1;
                Err(self.unexpected(other, "a map"))
            }
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        match self.peek()? {
            T_STRUCT | T_MAP | T_SEQ => self.any(visitor),
            other => {
                self.pos += 1;
                Err(self.unexpected(other, "a struct"))
            }
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        let tag = self.byte()?;
        let data = match tag {
            T_IDENT => false,
            T_ENUM => true,
            other => return Err(self.unexpected(other, "an enum")),
        };
        self.enter()?;
        let v = visitor.visit_enum(Variant {
            dec: &mut *self,
            data,
        })?;
        self.leave();
        Ok(v)
    }
}

// ------------------------------------------------------------ value tree

/// A CSB blob as a tree, without a target type: what a save migration
/// (ADR-0055) reads, rewrites and writes back. Struct fields and enum
/// variants keep their names; struct type names are not in the encoding,
/// so a value is found by its path, not by its Rust type.
///
/// [`to_value`] then [`from_value`] gives back the very bytes of any blob
/// [`to_vec`] wrote: the name table is rebuilt in the order the names are
/// first met, which is the order the encoder writes them.
#[derive(Debug, Clone, PartialEq)]
pub enum CsbValue {
    /// `()`, a unit struct.
    Unit,
    /// A bool.
    Bool(bool),
    /// `None`.
    None,
    /// `Some(value)`.
    Some(Box<CsbValue>),
    /// An unsigned integer of up to 64 bits.
    U(u64),
    /// A signed integer of up to 64 bits.
    I(i64),
    /// A `u128`.
    U128(u128),
    /// An `i128`.
    I128(i128),
    /// An `f32`, as its bits.
    F32(u32),
    /// An `f64`, as its bits.
    F64(u64),
    /// A char.
    Char(char),
    /// A string.
    Str(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A sequence, tuple or tuple struct.
    Seq(Vec<CsbValue>),
    /// A map, as its pairs in order.
    Map(Vec<(CsbValue, CsbValue)>),
    /// A struct (or struct variant's body), as its named fields in order.
    Struct(Vec<(String, CsbValue)>),
    /// A unit variant.
    Ident(String),
    /// A variant with data.
    Enum(String, Box<CsbValue>),
}

impl CsbValue {
    /// The field `name` of a struct.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Struct(fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The field `name` of a struct, to change.
    pub fn field_mut(&mut self, name: &str) -> Option<&mut Self> {
        match self {
            Self::Struct(fields) => fields.iter_mut().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value at a path of struct field names.
    #[must_use]
    pub fn path(&self, path: &[&str]) -> Option<&Self> {
        path.iter().try_fold(self, |v, name| v.field(name))
    }

    /// The value at a path of struct field names, to change.
    pub fn path_mut(&mut self, path: &[&str]) -> Option<&mut Self> {
        let mut v = self;
        for name in path {
            v = v.field_mut(name)?;
        }
        Some(v)
    }

    /// Renames the field `from` of a struct to `to`. True when it was there.
    pub fn rename_field(&mut self, from: &str, to: &str) -> bool {
        match self {
            Self::Struct(fields) => fields
                .iter_mut()
                .find(|(n, _)| n == from)
                .map(|(n, _)| *n = to.to_owned())
                .is_some(),
            _ => false,
        }
    }

    /// Removes the field `name` of a struct and returns its value.
    pub fn remove_field(&mut self, name: &str) -> Option<Self> {
        match self {
            Self::Struct(fields) => {
                let at = fields.iter().position(|(n, _)| n == name)?;
                Some(fields.remove(at).1)
            }
            _ => None,
        }
    }

    /// Sets the field `name` of a struct: replaces it where it is, or adds
    /// it at the end (decoding is by name, so the place does not matter).
    /// False when `self` is not a struct.
    pub fn set_field(&mut self, name: &str, value: Self) -> bool {
        match self {
            Self::Struct(fields) => {
                if let Some((_, v)) = fields.iter_mut().find(|(n, _)| n == name) {
                    *v = value;
                } else {
                    fields.push((name.to_owned(), value));
                }
                true
            }
            _ => false,
        }
    }

    /// Calls `f` on this value and every value inside it, parents first.
    pub fn walk_mut(&mut self, f: &mut dyn FnMut(&mut Self)) {
        f(self);
        match self {
            Self::Some(v) | Self::Enum(_, v) => v.walk_mut(f),
            Self::Seq(items) => items.iter_mut().for_each(|v| v.walk_mut(f)),
            Self::Map(pairs) => {
                for (k, v) in pairs {
                    k.walk_mut(f);
                    v.walk_mut(f);
                }
            }
            Self::Struct(fields) => fields.iter_mut().for_each(|(_, v)| v.walk_mut(f)),
            _ => {}
        }
    }
}

impl Decoder<'_> {
    fn value(&mut self) -> Result<CsbValue> {
        let tag = self.byte()?;
        Ok(match tag {
            T_UNIT => CsbValue::Unit,
            T_FALSE => CsbValue::Bool(false),
            T_TRUE => CsbValue::Bool(true),
            T_NONE => CsbValue::None,
            T_SOME => {
                self.enter()?;
                let v = self.value()?;
                self.leave();
                CsbValue::Some(Box::new(v))
            }
            T_U => CsbValue::U(self.varint()?),
            T_I => CsbValue::I(unzigzag(self.varint()?)),
            T_U128 => CsbValue::U128(u128::from_le_bytes(self.array()?)),
            T_I128 => CsbValue::I128(i128::from_le_bytes(self.array()?)),
            T_F32 => CsbValue::F32(u32::from_le_bytes(self.array()?)),
            T_F64 => CsbValue::F64(u64::from_le_bytes(self.array()?)),
            T_CHAR => CsbValue::Char(self.char_body()?),
            T_STR => CsbValue::Str(self.str_body()?.to_owned()),
            T_BYTES => {
                let n = self.count(1, "byte length")?;
                CsbValue::Bytes(self.take(n)?.to_vec())
            }
            T_SEQ => {
                let n = self.count(1, "elements")?;
                self.enter()?;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(self.value()?);
                }
                self.leave();
                CsbValue::Seq(items)
            }
            T_MAP => {
                let n = self.count(2, "elements")?;
                self.enter()?;
                let mut pairs = Vec::with_capacity(n);
                for _ in 0..n {
                    let k = self.value()?;
                    let v = self.value()?;
                    pairs.push((k, v));
                }
                self.leave();
                CsbValue::Map(pairs)
            }
            T_STRUCT => {
                let n = self.count(2, "elements")?;
                self.enter()?;
                let mut fields = Vec::with_capacity(n);
                for _ in 0..n {
                    let name = self.name()?.to_owned();
                    let v = self.value()?;
                    fields.push((name, v));
                }
                self.leave();
                CsbValue::Struct(fields)
            }
            T_IDENT => CsbValue::Ident(self.name()?.to_owned()),
            T_ENUM => {
                let name = self.name()?.to_owned();
                self.enter()?;
                let v = self.value()?;
                self.leave();
                CsbValue::Enum(name, Box::new(v))
            }
            other => return Err(self.unexpected(other, "a value")),
        })
    }
}

impl Encoder {
    fn value(&mut self, v: &CsbValue, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(CsbError::new(format!("nested deeper than {MAX_DEPTH}")));
        }
        match v {
            CsbValue::Unit => self.tag(T_UNIT),
            CsbValue::Bool(false) => self.tag(T_FALSE),
            CsbValue::Bool(true) => self.tag(T_TRUE),
            CsbValue::None => self.tag(T_NONE),
            CsbValue::Some(inner) => {
                self.tag(T_SOME);
                self.value(inner, depth + 1)?;
            }
            CsbValue::U(n) => {
                self.tag(T_U);
                self.varint(*n);
            }
            CsbValue::I(n) => {
                self.tag(T_I);
                self.varint(zigzag(*n));
            }
            CsbValue::U128(n) => {
                self.tag(T_U128);
                self.out.extend_from_slice(&n.to_le_bytes());
            }
            CsbValue::I128(n) => {
                self.tag(T_I128);
                self.out.extend_from_slice(&n.to_le_bytes());
            }
            CsbValue::F32(bits) => {
                self.tag(T_F32);
                self.out.extend_from_slice(&bits.to_le_bytes());
            }
            CsbValue::F64(bits) => {
                self.tag(T_F64);
                self.out.extend_from_slice(&bits.to_le_bytes());
            }
            CsbValue::Char(c) => {
                self.tag(T_CHAR);
                self.varint(u64::from(u32::from(*c)));
            }
            CsbValue::Str(s) => {
                self.tag(T_STR);
                self.varint(s.len() as u64);
                self.out.extend_from_slice(s.as_bytes());
            }
            CsbValue::Bytes(b) => {
                self.tag(T_BYTES);
                self.varint(b.len() as u64);
                self.out.extend_from_slice(b);
            }
            CsbValue::Seq(items) => {
                self.tag(T_SEQ);
                self.varint(items.len() as u64);
                for item in items {
                    self.value(item, depth + 1)?;
                }
            }
            CsbValue::Map(pairs) => {
                self.tag(T_MAP);
                self.varint(pairs.len() as u64);
                for (k, item) in pairs {
                    self.value(k, depth + 1)?;
                    self.value(item, depth + 1)?;
                }
            }
            CsbValue::Struct(fields) => {
                self.tag(T_STRUCT);
                self.varint(fields.len() as u64);
                for (name, item) in fields {
                    self.name_ref(name)?;
                    self.value(item, depth + 1)?;
                }
            }
            CsbValue::Ident(name) => {
                self.tag(T_IDENT);
                self.name_ref(name)?;
            }
            CsbValue::Enum(name, inner) => {
                self.tag(T_ENUM);
                self.name_ref(name)?;
                self.value(inner, depth + 1)?;
            }
        }
        Ok(())
    }
}

/// Decodes the whole of `bytes` as a [`CsbValue`] tree.
///
/// # Errors
///
/// [`CsbError`] as [`validate`].
pub fn to_value(bytes: &[u8]) -> Result<CsbValue> {
    let mut dec = Decoder::new(bytes)?;
    let value = dec.value()?;
    if dec.pos != dec.input.len() {
        return Err(CsbError::at(
            dec.pos,
            format!("{} trailing bytes", dec.input.len() - dec.pos),
        ));
    }
    Ok(value)
}

/// Encodes a [`CsbValue`] tree as a blob, as [`to_vec`] encodes a typed
/// value.
///
/// # Errors
///
/// [`CsbError`] when the names exceed [`MAX_NAMES`] or [`MAX_NAME_LEN`] or
/// the tree is nested deeper than [`MAX_DEPTH`].
pub fn from_value(value: &CsbValue) -> Result<Vec<u8>> {
    let mut enc = Encoder::default();
    enc.value(value, 0)?;
    let mut out = Vec::with_capacity(enc.out.len() + 16 * enc.names.len() + 8);
    put_varint(&mut out, enc.names.len() as u64);
    for name in &enc.names {
        put_varint(&mut out, name.len() as u64);
        out.extend_from_slice(name.as_bytes());
    }
    out.extend_from_slice(&enc.out);
    Ok(out)
}

#[cfg(test)]
mod value_tests {
    use super::*;
    use proptest::prelude::*;
    use serde::Serialize;
    use std::collections::BTreeMap;

    #[derive(Debug, Clone, Serialize)]
    enum Shape {
        Dot,
        Circle(f32),
        Rect { w: i32, h: i64 },
        Pair(u8, char),
    }

    #[derive(Debug, Clone, Serialize)]
    struct Sample {
        name: String,
        shapes: Vec<Shape>,
        by_key: BTreeMap<(u32, u32), Option<Shape>>,
        bytes: serde_bytes_like::Bytes,
        wide: u128,
        neg: i128,
        f: f64,
        unit: (),
    }

    /// `serde_bytes` without the crate: serialises as bytes.
    mod serde_bytes_like {
        #[derive(Debug, Clone)]
        pub(super) struct Bytes(pub(super) Vec<u8>);
        impl serde::Serialize for Bytes {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_bytes(&self.0)
            }
        }
    }

    fn shape() -> impl Strategy<Value = Shape> {
        prop_oneof![
            Just(Shape::Dot),
            any::<f32>().prop_map(Shape::Circle),
            (any::<i32>(), any::<i64>()).prop_map(|(w, h)| Shape::Rect { w, h }),
            (any::<u8>(), any::<char>()).prop_map(|(a, b)| Shape::Pair(a, b)),
        ]
    }

    fn sample() -> impl Strategy<Value = Sample> {
        (
            ".{0,12}",
            proptest::collection::vec(shape(), 0..6),
            proptest::collection::btree_map(
                (any::<u32>(), any::<u32>()),
                proptest::option::of(shape()),
                0..5,
            ),
            proptest::collection::vec(any::<u8>(), 0..16),
            any::<u128>(),
            any::<i128>(),
            any::<f64>(),
        )
            .prop_map(|(name, shapes, by_key, bytes, wide, neg, f)| Sample {
                name,
                shapes,
                by_key,
                bytes: serde_bytes_like::Bytes(bytes),
                wide,
                neg,
                f,
                unit: (),
            })
    }

    proptest! {
        #[test]
        fn a_tree_writes_back_the_bytes_it_was_read_from(s in sample()) {
            let bytes = to_vec(&s).expect("encodes");
            let tree = to_value(&bytes).expect("decodes");
            prop_assert_eq!(from_value(&tree).expect("encodes"), bytes);
        }

        #[test]
        fn arbitrary_bytes_never_panic_the_tree_reader(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let _ = to_value(&bytes);
        }
    }

    #[test]
    fn fields_are_renamed_set_and_removed_by_path() {
        let s = Sample {
            name: "a".into(),
            shapes: vec![Shape::Rect { w: 1, h: 2 }],
            by_key: BTreeMap::new(),
            bytes: serde_bytes_like::Bytes(vec![]),
            wide: 0,
            neg: 0,
            f: 0.0,
            unit: (),
        };
        let mut tree = to_value(&to_vec(&s).expect("encodes")).expect("decodes");
        assert_eq!(tree.path(&["name"]), Some(&CsbValue::Str("a".into())));
        assert!(tree.rename_field("name", "title"));
        assert!(tree.field("name").is_none());
        assert!(tree.set_field("extra", CsbValue::U(7)));
        assert_eq!(tree.remove_field("extra"), Some(CsbValue::U(7)));
        let mut seen = 0;
        tree.walk_mut(&mut |v| {
            if let CsbValue::Enum(name, _) = v
                && name == "Rect"
            {
                seen += 1;
            }
        });
        assert_eq!(seen, 1);
        let again = to_value(&from_value(&tree).expect("encodes")).expect("decodes");
        assert_eq!(again, tree);
    }

    #[test]
    fn a_tree_deeper_than_the_limit_is_refused() {
        let mut v = CsbValue::Unit;
        for _ in 0..=MAX_DEPTH + 1 {
            v = CsbValue::Some(Box::new(v));
        }
        assert!(from_value(&v).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde::{Deserialize, Serialize};
    use std::collections::{BTreeSet, VecDeque};

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    struct Key {
        index: u32,
        generation: u32,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "type", content = "value", rename_all = "lowercase")]
    enum Adjacent {
        Void,
        Int(i32),
        Pair(i32, i32),
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    enum Shape {
        Empty,
        Point(i64),
        Line(i64, i64),
        Box { w: u16, h: u16 },
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Wrapper(u64);

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Everything {
        flag: bool,
        small: i8,
        big: u128,
        neg: i128,
        f: f32,
        d: f64,
        c: char,
        s: String,
        bytes: Vec<u8>,
        none: Option<u8>,
        some: Option<Box<Everything>>,
        keyed: BTreeMap<Key, Shape>,
        set: BTreeSet<(u64, u64)>,
        queue: VecDeque<Adjacent>,
        wrapped: Wrapper,
        unit: (),
        tuple: (u8, i16, String),
        arc: std::sync::Arc<str>,
    }

    fn sample() -> Everything {
        let mut keyed = BTreeMap::new();
        keyed.insert(
            Key {
                index: 1,
                generation: 0,
            },
            Shape::Empty,
        );
        keyed.insert(
            Key {
                index: 2,
                generation: 3,
            },
            Shape::Point(-5),
        );
        keyed.insert(
            Key {
                index: 9,
                generation: 0,
            },
            Shape::Line(i64::MIN, i64::MAX),
        );
        keyed.insert(
            Key {
                index: 10,
                generation: 0,
            },
            Shape::Box { w: 3, h: 4 },
        );
        let inner = Everything {
            flag: false,
            small: -128,
            big: u128::MAX,
            neg: i128::MIN,
            f: f32::NAN,
            d: -0.0,
            c: '\u{10FFFF}',
            s: String::new(),
            bytes: vec![],
            none: None,
            some: None,
            keyed: BTreeMap::new(),
            set: BTreeSet::new(),
            queue: VecDeque::new(),
            wrapped: Wrapper(0),
            unit: (),
            tuple: (0, 0, String::new()),
            arc: std::sync::Arc::from(""),
        };
        Everything {
            flag: true,
            small: 7,
            big: 1 << 100,
            neg: -(1 << 90),
            f: 1.5,
            d: f64::INFINITY,
            c: '\u{e9}',
            s: "h\u{e9}llo".into(),
            bytes: vec![0, 1, 255],
            none: None,
            some: Some(Box::new(inner)),
            keyed,
            set: [(1, 2), (3, 4)].into_iter().collect(),
            queue: [Adjacent::Void, Adjacent::Int(-3), Adjacent::Pair(1, 2)]
                .into_iter()
                .collect(),
            wrapped: Wrapper(u64::MAX),
            unit: (),
            tuple: (1, -2, "t".into()),
            arc: std::sync::Arc::from("shared"),
        }
    }

    fn encoded(v: &Everything) -> Vec<u8> {
        to_vec(v).expect("encodes")
    }

    #[test]
    fn every_kind_of_value_round_trips_exactly() {
        let v = sample();
        let bytes = encoded(&v);
        let back: Everything = from_slice(&bytes).expect("decodes");
        // NaN is not equal to itself: compare the encodings, then parts.
        assert_eq!(encoded(&back), bytes);
        assert_eq!(back.keyed, v.keyed);
        assert_eq!(back.queue, v.queue);
        let inner = back.some.as_ref().expect("inner");
        assert!(inner.f.is_nan());
        assert_eq!(inner.d.to_bits(), (-0.0f64).to_bits());
        assert!(validate(&bytes).is_ok());
    }

    #[test]
    fn the_encoding_is_deterministic_and_reencodes_byte_for_byte() {
        let v = sample();
        let a = encoded(&v);
        let b = encoded(&v.clone());
        assert_eq!(a, b);
        let back: Everything = from_slice(&a).expect("decodes");
        assert_eq!(encoded(&back), a);
    }

    #[test]
    fn names_are_interned_once() {
        let many: Vec<Key> = (0..100)
            .map(|i| Key {
                index: i,
                generation: 0,
            })
            .collect();
        let bytes = to_vec(&many).expect("encodes");
        assert_eq!(bytes.windows(10).filter(|w| w == b"generation").count(), 1);
    }

    #[test]
    fn a_struct_reads_with_a_new_defaulted_field_and_ignores_an_unknown_one() {
        #[derive(Serialize)]
        struct Old {
            a: u8,
            gone: String,
        }
        #[derive(Deserialize, Debug)]
        struct New {
            a: u8,
            #[serde(default)]
            added: Vec<u8>,
        }
        let bytes = to_vec(&Old {
            a: 4,
            gone: "x".into(),
        })
        .expect("encodes");
        let new: New = from_slice(&bytes).expect("decodes");
        assert_eq!(new.a, 4);
        assert!(new.added.is_empty());

        #[derive(Deserialize, Debug)]
        #[allow(dead_code)]
        struct Strict {
            a: u8,
            required: u8,
        }
        let err = from_slice::<Strict>(&bytes).expect_err("missing field");
        assert!(err.message().contains("required"), "{err}");
    }

    #[test]
    fn an_unannounced_sequence_length_is_counted() {
        struct Unsized;
        impl Serialize for Unsized {
            fn serialize<S: ser::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
                s.collect_seq((0..5u8).filter(|x| x % 2 == 0))
            }
        }
        let bytes = to_vec(&Unsized).expect("encodes");
        let back: Vec<u8> = from_slice(&bytes).expect("decodes");
        assert_eq!(back, vec![0, 2, 4]);
    }

    #[test]
    fn malformed_input_is_an_error() {
        let bytes = encoded(&sample());
        // Every truncation fails cleanly.
        for n in 0..bytes.len() {
            assert!(from_slice::<Everything>(&bytes[..n]).is_err(), "prefix {n}");
            assert!(validate(&bytes[..n]).is_err(), "prefix {n}");
        }
        // Trailing bytes.
        let mut long = bytes.clone();
        long.push(0);
        assert!(from_slice::<Everything>(&long).is_err());
        assert!(validate(&long).is_err());
        // A non-canonical varint and an overflowing one.
        assert!(from_slice::<u64>(&[0, T_U, 0x80, 0x00]).is_err());
        assert!(
            from_slice::<u64>(&[
                0, T_U, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02
            ])
            .is_err()
        );
        // A huge count.
        assert!(from_slice::<Vec<u8>>(&[0, T_SEQ, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F]).is_err());
        // Deep nesting.
        let mut deep = vec![0u8];
        deep.extend(std::iter::repeat_n(T_SOME, MAX_DEPTH + 10));
        deep.push(T_UNIT);
        assert!(validate(&deep).is_err());
        // A name index outside the table.
        assert!(from_slice::<Shape>(&[0, T_IDENT, 3]).is_err());
        // An invalid string.
        assert!(from_slice::<String>(&[0, T_STR, 1, 0xFF]).is_err());
        // A value of the wrong kind.
        assert!(from_slice::<Vec<u8>>(&[0, T_U, 1]).is_err());
    }

    /// A recursive shape that nests several container kinds per level.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum Tree {
        Leaf,
        List(Vec<Tree>),
        Wrap { inner: Option<Box<Tree>> },
    }

    fn tree(levels: usize) -> Tree {
        let mut t = Tree::Leaf;
        for i in 0..levels {
            t = if i % 2 == 0 {
                Tree::Wrap {
                    inner: Some(Box::new(t)),
                }
            } else {
                Tree::List(vec![t])
            };
        }
        t
    }

    /// `levels` containers of `open` (each is one level), then a unit.
    fn nested(open: &[u8], levels: usize) -> Vec<u8> {
        let mut blob = vec![1u8, 5, b'i', b'n', b'n', b'e', b'r'];
        for _ in 0..levels {
            blob.extend_from_slice(open);
        }
        blob.push(T_UNIT);
        blob
    }

    /// Measured: nesting at `MAX_DEPTH` is decoded, skipped and validated on a
    /// thread with a 1 MB stack, the least a caller could have, through every
    /// recursive path (typed decode, untyped skip, validate).
    #[test]
    fn the_deepest_accepted_nesting_fits_a_one_megabyte_stack() {
        let handle = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                for open in [&[T_SOME][..], &[T_SEQ, 1], &[T_STRUCT, 1, 0]] {
                    let blob = nested(open, MAX_DEPTH);
                    assert!(validate(&blob).is_ok(), "validate at MAX_DEPTH");
                    assert!(
                        from_slice::<serde::de::IgnoredAny>(&blob).is_ok(),
                        "skip at MAX_DEPTH"
                    );
                    assert!(validate(&nested(open, MAX_DEPTH + 1)).is_err());
                }
                // The deepest typed tree the limit accepts round-trips.
                let deepest = (1..=MAX_DEPTH)
                    .rev()
                    .find(|n| {
                        to_vec(&tree(*n))
                            .ok()
                            .is_some_and(|b| from_slice::<Tree>(&b).is_ok())
                    })
                    .expect("some depth is accepted");
                assert!(deepest > MAX_DEPTH / 4, "deepest typed tree: {deepest}");
                let bytes = to_vec(&tree(deepest)).expect("encodes");
                assert_eq!(from_slice::<Tree>(&bytes).expect("decodes"), tree(deepest));
                // One level more is refused with an error, not an overflow.
                if let Ok(b) = to_vec(&tree(deepest + 1)) {
                    assert!(from_slice::<Tree>(&b).is_err());
                }
            })
            .expect("spawns");
        handle.join().expect("no stack overflow and no panic");
    }

    proptest! {
        #[test]
        fn mutated_blobs_never_panic(
            flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..8)
        ) {
            let mut bytes = encoded(&sample());
            for (at, value) in flips {
                let i = at % bytes.len();
                bytes[i] = value;
            }
            let _ = from_slice::<Everything>(&bytes);
            let _ = validate(&bytes);
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
            let _ = from_slice::<Everything>(&bytes);
            let _ = from_slice::<BTreeMap<Key, Vec<Shape>>>(&bytes);
            let _ = validate(&bytes);
        }

        #[test]
        fn integers_and_floats_round_trip(
            a in any::<i64>(),
            b in any::<u64>(),
            c in any::<i128>(),
            d in any::<u32>()
        ) {
            let v = (a, b, c, d, f32::from_bits(d), f64::from_bits(b));
            let bytes = to_vec(&v).expect("encodes");
            let back: (i64, u64, i128, u32, f32, f64) = from_slice(&bytes).expect("decodes");
            prop_assert_eq!(back.0, a);
            prop_assert_eq!(back.1, b);
            prop_assert_eq!(back.2, c);
            prop_assert_eq!(back.3, d);
            prop_assert_eq!(back.4.to_bits(), d);
            prop_assert_eq!(back.5.to_bits(), b);
        }
    }
}
