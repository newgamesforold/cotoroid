// SPDX-License-Identifier: GPL-3.0-or-later

//! Values of the NCS virtual machine.
//!
//! The stack holds 4-byte **cells** ([`Value`]): an int, a float, a string
//! handle, an object id, or a handle to one of the four KotOR I engine
//! structures. A vector is three float cells (x deepest, z on top) and a
//! structure is the run of its members' cells. Values that cross the host
//! boundary ([`HostValue`]) add `void`, whole vectors and `action`
//! continuations, which never live in a single stack cell.
//!
//! Equality on these types is **data equality**: floats compare by bit
//! pattern, so `NaN == NaN` and `0.0 != -0.0`. That keeps continuations and
//! saved values comparable and hashable. The VM's own comparison opcodes use
//! IEEE semantics instead (see `specs/ncs-vm.md`).

use std::fmt;
use std::sync::Arc;

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::nss::NssType;

use super::continuation::Continuation;

/// An object id as scripts see it: an opaque handle owned by the host.
///
/// The VM gives meaning to exactly one value, [`ObjectId::INVALID`]
/// (`OBJECT_INVALID`, the value an `RSADDO` cell starts with). `OBJECT_SELF`
/// is not a value: `CONSTO 0` pushes the caller of the running script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub u32);

impl ObjectId {
    /// `OBJECT_INVALID`. The value follows the Aurora convention
    /// (`0x7F000000`); the host maps it to "no object".
    pub const INVALID: Self = Self(0x7F00_0000);

    /// Whether this is [`ObjectId::INVALID`].
    #[must_use]
    pub const fn is_invalid(self) -> bool {
        self.0 == Self::INVALID.0
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_invalid() {
            f.write_str("OBJECT_INVALID")
        } else {
            write!(f, "object#{:08x}", self.0)
        }
    }
}

/// The four engine structures of KotOR I.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineType {
    /// `effect`.
    Effect,
    /// `event`.
    Event,
    /// `location`.
    Location,
    /// `talent`.
    Talent,
}

impl EngineType {
    /// The script type of this engine structure.
    #[must_use]
    pub const fn nss_type(self) -> NssType {
        match self {
            Self::Effect => NssType::Effect,
            Self::Event => NssType::Event,
            Self::Location => NssType::Location,
            Self::Talent => NssType::Talent,
        }
    }

    /// The engine structure for a script type, if it is one.
    #[must_use]
    pub const fn from_nss_type(ty: NssType) -> Option<Self> {
        match ty {
            NssType::Effect => Some(Self::Effect),
            NssType::Event => Some(Self::Event),
            NssType::Location => Some(Self::Location),
            NssType::Talent => Some(Self::Talent),
            _ => None,
        }
    }
}

/// A handle to an engine structure owned by the host. The VM never looks
/// inside; it copies handles and asks the host to compare them.
///
/// [`EngineHandle::EMPTY`] (0) is the handle an `RSADDEFF`/`RSADDEVT`/
/// `RSADDLOC`/`RSADDTAL` cell starts with: the host must treat it as a
/// default-constructed structure of the cell's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
// Not `serde(transparent)`: serialised as a newtype struct named
// `EngineHandle`, which every format here (CSB, JSON) writes as the bare
// number, so the reclaim scan of the core can tell a handle from any other
// number (ADR-0012 amendment 24).
pub struct EngineHandle(pub u64);

impl EngineHandle {
    /// The default-constructed structure.
    pub const EMPTY: Self = Self(0);
}

/// An immutable script string: raw bytes (the game uses a single-byte code
/// page), cheap to copy between cells.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ScriptString(Arc<[u8]>);

impl ScriptString {
    /// A string with these bytes.
    #[must_use]
    pub fn new(bytes: &[u8]) -> Self {
        Self(Arc::from(bytes))
    }

    /// The raw bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the string is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for ScriptString {
    fn from(s: &str) -> Self {
        Self::new(s.as_bytes())
    }
}

impl From<Vec<u8>> for ScriptString {
    fn from(v: Vec<u8>) -> Self {
        Self(Arc::from(v))
    }
}

impl fmt::Debug for ScriptString {
    /// Length only: script strings can be game content.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScriptString({} bytes)", self.0.len())
    }
}

impl Serialize for ScriptString {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for ScriptString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BytesVisitor;
        impl<'de> Visitor<'de> for BytesVisitor {
            type Value = ScriptString;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a byte string")
            }
            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                Ok(ScriptString::new(v))
            }
            fn visit_byte_buf<E: de::Error>(self, v: Vec<u8>) -> Result<Self::Value, E> {
                Ok(ScriptString::from(v))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1 << 16));
                while let Some(b) = seq.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(ScriptString::from(out))
            }
        }
        deserializer.deserialize_bytes(BytesVisitor)
    }
}

/// `f32` serialised as its IEEE bit pattern, so NaN payloads and the sign of
/// zero survive a round trip through any serde format.
pub(crate) mod f32_bits {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u32(v.to_bits())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
        u32::deserialize(d).map(f32::from_bits)
    }
}

/// One stack cell.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum Value {
    /// `int`, 32-bit two's complement.
    Int(i32),
    /// `float`, IEEE-754 single precision.
    Float(#[serde(with = "f32_bits")] f32),
    /// `string`.
    String(ScriptString),
    /// `object`.
    Object(ObjectId),
    /// An engine structure.
    Engine(EngineType, EngineHandle),
}

impl Value {
    /// The script type of the cell.
    #[must_use]
    pub const fn ty(&self) -> NssType {
        match self {
            Self::Int(_) => NssType::Int,
            Self::Float(_) => NssType::Float,
            Self::String(_) => NssType::String,
            Self::Object(_) => NssType::Object,
            Self::Engine(t, _) => t.nss_type(),
        }
    }

    /// The value an `RSADD` of type `ty` pushes, or `None` for types that do
    /// not fit one cell.
    #[must_use]
    pub fn default_of(ty: NssType) -> Option<Self> {
        Some(match ty {
            NssType::Int => Self::Int(0),
            NssType::Float => Self::Float(0.0),
            NssType::String => Self::String(ScriptString::default()),
            NssType::Object => Self::Object(ObjectId::INVALID),
            other => Self::Engine(EngineType::from_nss_type(other)?, EngineHandle::EMPTY),
        })
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Object(a), Self::Object(b)) => a == b,
            (Self::Engine(t, a), Self::Engine(u, b)) => t == u && a == b,
            _ => false,
        }
    }
}

impl Eq for Value {}

/// A vector: three floats. Equality is by bit pattern.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Vector {
    /// x.
    #[serde(with = "f32_bits")]
    pub x: f32,
    /// y.
    #[serde(with = "f32_bits")]
    pub y: f32,
    /// z.
    #[serde(with = "f32_bits")]
    pub z: f32,
}

impl Vector {
    /// A vector from its components.
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

impl PartialEq for Vector {
    fn eq(&self, other: &Self) -> bool {
        self.x.to_bits() == other.x.to_bits()
            && self.y.to_bits() == other.y.to_bits()
            && self.z.to_bits() == other.z.to_bits()
    }
}

impl Eq for Vector {}

/// A value crossing the host boundary: an engine-action argument or return
/// value.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum HostValue {
    /// No value (the return of a `void` routine).
    Void,
    /// `int`.
    Int(i32),
    /// `float`.
    Float(#[serde(with = "f32_bits")] f32),
    /// `string`.
    String(ScriptString),
    /// `object`.
    Object(ObjectId),
    /// `vector`.
    Vector(Vector),
    /// An engine structure.
    Engine(EngineType, EngineHandle),
    /// `action`: a captured continuation (`STORE_STATE`).
    Action(Box<Continuation>),
}

impl HostValue {
    /// The script type of the value.
    #[must_use]
    pub const fn ty(&self) -> NssType {
        match self {
            Self::Void => NssType::Void,
            Self::Int(_) => NssType::Int,
            Self::Float(_) => NssType::Float,
            Self::String(_) => NssType::String,
            Self::Object(_) => NssType::Object,
            Self::Vector(_) => NssType::Vector,
            Self::Engine(t, _) => t.nss_type(),
            Self::Action(_) => NssType::Action,
        }
    }

    /// The typed default for a return type: `0`, `0.0`, `""`,
    /// `OBJECT_INVALID`, the zero vector, an empty engine structure, or
    /// `Void`. `None` for `action`, which no routine returns.
    #[must_use]
    pub fn default_of(ty: NssType) -> Option<Self> {
        Some(match ty {
            NssType::Void => Self::Void,
            NssType::Vector => Self::Vector(Vector::default()),
            NssType::Action => return None,
            other => Self::from(Value::default_of(other)?),
        })
    }
}

impl From<Value> for HostValue {
    fn from(v: Value) -> Self {
        match v {
            Value::Int(i) => Self::Int(i),
            Value::Float(f) => Self::Float(f),
            Value::String(s) => Self::String(s),
            Value::Object(o) => Self::Object(o),
            Value::Engine(t, h) => Self::Engine(t, h),
        }
    }
}

impl PartialEq for HostValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Void, Self::Void) => true,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Object(a), Self::Object(b)) => a == b,
            (Self::Vector(a), Self::Vector(b)) => a == b,
            (Self::Engine(t, a), Self::Engine(u, b)) => t == u && a == b,
            (Self::Action(a), Self::Action(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for HostValue {}
