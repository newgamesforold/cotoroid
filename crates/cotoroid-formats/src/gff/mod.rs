// SPDX-License-Identifier: GPL-3.0-or-later

//! GFF V3.2 (BioWare's generic file format).
//!
//! A GFF file is a tree of [`Struct`]s. Each struct has an `id` and an ordered
//! list of labelled [`Field`]s; a field holds one [`Value`], which may itself
//! be a nested struct or a list of structs. The file-type tag (`UTC `, `DLG `,
//! `GIT `, ...) says what the tree means; this crate does not interpret it.
//!
//! [`Gff::parse`] reads and [`Gff::to_bytes`] writes. See
//! `specs/formats/gff.md` for the byte layout, the limits and the
//! decisions taken where the reference implementations disagree.
//!
//! # Model guarantees
//!
//! * Floats are compared by bit pattern (so NaNs compare equal to themselves).
//! * [`ResRef`] values are lowercased ASCII-wise on construction. A file
//!   containing `Foo` therefore re-serialises as `foo`.
//! * Strings are Windows-1252 decoded through a bijective table, so every byte
//!   string survives a read/write round trip.

mod read;
mod write;

use crate::text;

pub use read::{MAX_DEPTH, MAX_LABEL_LEN};

/// Size of the file header: type, version and twelve `u32` section fields.
pub const HEADER_SIZE: usize = 56;

/// Errors from reading or writing a GFF.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GffError {
    /// The input is shorter than the header.
    #[error("input too short for a GFF header ({0} bytes)")]
    TooShort(usize),
    /// The version tag is not `V3.2`.
    #[error("unsupported GFF version {0:?}")]
    UnsupportedVersion([u8; 4]),
    /// A section (named) extends beyond the end of the input.
    #[error("GFF section `{0}` extends beyond the end of the input")]
    SectionOutOfRange(&'static str),
    /// The file declares no structs, so there is no root.
    #[error("GFF has no root struct")]
    NoRoot,
    /// A struct index is not smaller than the struct count.
    #[error("struct index {0} out of range")]
    StructIndexOutOfRange(u32),
    /// A field index is not smaller than the field count.
    #[error("field index {0} out of range")]
    FieldIndexOutOfRange(u32),
    /// A label index is not smaller than the label count.
    #[error("label index {0} out of range")]
    LabelIndexOutOfRange(u32),
    /// A struct's field-index array lies outside the field-indices section.
    #[error("field-indices range out of bounds (offset {offset}, count {count})")]
    FieldIndicesOutOfRange {
        /// Byte offset into the field-indices section.
        offset: u32,
        /// Number of indices.
        count: u32,
    },
    /// A list lies outside the list-indices section.
    #[error("list-indices range out of bounds (offset {0})")]
    ListIndicesOutOfRange(u32),
    /// A field's data lies outside the field-data section.
    #[error("field data out of bounds (offset {0})")]
    FieldDataOutOfRange(u32),
    /// A field has a type id this crate does not know.
    #[error("unknown field type {0}")]
    UnknownFieldType(u32),
    /// A struct is reachable through more than one path.
    #[error("struct {0} is referenced more than once")]
    StructReused(u32),
    /// A struct is its own ancestor.
    #[error("struct {0} is part of a reference cycle")]
    StructCycle(u32),
    /// A field is listed by more than one struct.
    #[error("field {0} is referenced more than once")]
    FieldReused(u32),
    /// Nesting is deeper than [`MAX_DEPTH`].
    #[error("struct nesting deeper than {MAX_DEPTH}")]
    DepthExceeded,
    /// The decoded content would exceed the memory budget for this input.
    #[error("decoded content exceeds the memory budget for this input")]
    BudgetExceeded,
    /// A localized string is internally inconsistent.
    #[error("malformed CExoLocString: {0}")]
    BadLocString(&'static str),
    /// A StrRef field has an unexpected size prefix.
    #[error("malformed StrRef field")]
    BadStrRef,
    /// A label is longer than [`MAX_LABEL_LEN`] bytes (writer).
    #[error("label is longer than {MAX_LABEL_LEN} bytes")]
    LabelTooLong,
    /// A string cannot be written (writer).
    #[error("{what} cannot be written: {reason}")]
    Unwritable {
        /// Which kind of string.
        what: &'static str,
        /// Why.
        reason: &'static str,
    },
    /// A `CResRef` is longer than 255 bytes (writer).
    #[error("resref is longer than 255 bytes")]
    ResRefTooLong,
    /// The model does not fit the format's 32-bit size fields (writer).
    #[error("model too large for the GFF format: {0}")]
    TooLarge(&'static str),
}

/// Wire type ids, as stored in a field entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum FieldType {
    /// `BYTE`, unsigned 8-bit.
    Byte = 0,
    /// `CHAR`, signed 8-bit.
    Char = 1,
    /// `WORD`, unsigned 16-bit.
    Word = 2,
    /// `SHORT`, signed 16-bit.
    Short = 3,
    /// `DWORD`, unsigned 32-bit.
    Dword = 4,
    /// `INT`, signed 32-bit.
    Int = 5,
    /// `DWORD64`, unsigned 64-bit.
    Dword64 = 6,
    /// `INT64`, signed 64-bit.
    Int64 = 7,
    /// `FLOAT`, IEEE 32-bit.
    Float = 8,
    /// `DOUBLE`, IEEE 64-bit.
    Double = 9,
    /// `CExoString`.
    ExoString = 10,
    /// `CResRef`.
    ResRef = 11,
    /// `CExoLocString`.
    LocString = 12,
    /// `VOID`, length-prefixed bytes.
    Void = 13,
    /// Nested struct.
    Struct = 14,
    /// List of structs.
    List = 15,
    /// Orientation, four floats.
    Orientation = 16,
    /// Vector, three floats.
    Vector = 17,
    /// String reference (talk-table index) stored in field data.
    StrRef = 18,
}

impl FieldType {
    /// Decode a wire type id.
    #[must_use]
    pub fn from_id(id: u32) -> Option<Self> {
        Some(match id {
            0 => Self::Byte,
            1 => Self::Char,
            2 => Self::Word,
            3 => Self::Short,
            4 => Self::Dword,
            5 => Self::Int,
            6 => Self::Dword64,
            7 => Self::Int64,
            8 => Self::Float,
            9 => Self::Double,
            10 => Self::ExoString,
            11 => Self::ResRef,
            12 => Self::LocString,
            13 => Self::Void,
            14 => Self::Struct,
            15 => Self::List,
            16 => Self::Orientation,
            17 => Self::Vector,
            18 => Self::StrRef,
            _ => return None,
        })
    }

    /// The wire type id.
    #[must_use]
    pub fn id(self) -> u32 {
        self as u32
    }

    /// Canonical lowercase name used in dumps.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Byte => "byte",
            Self::Char => "char",
            Self::Word => "word",
            Self::Short => "short",
            Self::Dword => "dword",
            Self::Int => "int",
            Self::Dword64 => "dword64",
            Self::Int64 => "int64",
            Self::Float => "float",
            Self::Double => "double",
            Self::ExoString => "cexostring",
            Self::ResRef => "resref",
            Self::LocString => "cexolocstring",
            Self::Void => "void",
            Self::Struct => "struct",
            Self::List => "list",
            Self::Orientation => "orientation",
            Self::Vector => "vector",
            Self::StrRef => "strref",
        }
    }
}

/// The four-byte file type tag, for example `UTC ` or `DLG `.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileType(pub [u8; 4]);

impl FileType {
    /// Build from a string of exactly four Windows-1252 characters.
    #[must_use]
    pub fn from_tag(tag: &str) -> Option<Self> {
        let bytes = text::encode(tag).ok()?;
        let arr: [u8; 4] = bytes.try_into().ok()?;
        Some(Self(arr))
    }

    /// The tag as text (always four characters).
    #[must_use]
    pub fn to_text(self) -> String {
        text::decode(&self.0)
    }
}

/// A resource reference. Always ASCII-lowercase.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ResRef(String);

impl ResRef {
    /// Normalise `s` (ASCII lowercase) into a resref.
    #[must_use]
    pub fn new(s: &str) -> Self {
        Self(text::ascii_lowercase(s))
    }

    /// The normalised text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True for the empty resref (a blank reference).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One substring of a localized string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocSubstring {
    /// `language * 2 + gender` (gender 0 = male/neuter, 1 = female).
    pub id: u32,
    /// The text, decoded as Windows-1252 regardless of language.
    pub text: String,
}

impl LocSubstring {
    /// The language id (`id / 2`).
    #[must_use]
    pub fn language(&self) -> u32 {
        self.id / 2
    }

    /// The gender (`id % 2`).
    #[must_use]
    pub fn gender(&self) -> u32 {
        self.id % 2
    }
}

/// A `CExoLocString`: a talk-table reference plus embedded substrings.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LocString {
    /// Talk-table string reference. `None` is stored as `0xFFFFFFFF`.
    pub strref: Option<u32>,
    /// Embedded substrings in file order.
    pub substrings: Vec<LocSubstring>,
}

/// A field value.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Value {
    /// `BYTE`
    Byte(u8),
    /// `CHAR`
    Char(i8),
    /// `WORD`
    Word(u16),
    /// `SHORT`
    Short(i16),
    /// `DWORD`
    Dword(u32),
    /// `INT`
    Int(i32),
    /// `DWORD64`
    Dword64(u64),
    /// `INT64`
    Int64(i64),
    /// `FLOAT`
    Float(f32),
    /// `DOUBLE`
    Double(f64),
    /// `CExoString`
    ExoString(String),
    /// `CResRef`
    ResRef(ResRef),
    /// `CExoLocString`
    LocString(LocString),
    /// `VOID`
    Void(Vec<u8>),
    /// Nested struct
    Struct(Box<Struct>),
    /// List of structs
    List(Vec<Struct>),
    /// Orientation (four floats, in file order)
    Orientation([f32; 4]),
    /// Vector (three floats, in file order)
    Vector([f32; 3]),
    /// Talk-table string reference stored as a field-data value
    StrRef(u32),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Byte(a), Self::Byte(b)) => a == b,
            (Self::Char(a), Self::Char(b)) => a == b,
            (Self::Word(a), Self::Word(b)) => a == b,
            (Self::Short(a), Self::Short(b)) => a == b,
            (Self::Dword(a), Self::Dword(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Dword64(a), Self::Dword64(b)) => a == b,
            (Self::Int64(a), Self::Int64(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            (Self::Double(a), Self::Double(b)) => a.to_bits() == b.to_bits(),
            (Self::ExoString(a), Self::ExoString(b)) => a == b,
            (Self::ResRef(a), Self::ResRef(b)) => a == b,
            (Self::LocString(a), Self::LocString(b)) => a == b,
            (Self::Void(a), Self::Void(b)) => a == b,
            (Self::Struct(a), Self::Struct(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Orientation(a), Self::Orientation(b)) => {
                a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
            }
            (Self::Vector(a), Self::Vector(b)) => {
                a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
            }
            (Self::StrRef(a), Self::StrRef(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Value {}

impl Value {
    /// The wire type of this value.
    #[must_use]
    pub fn field_type(&self) -> FieldType {
        match self {
            Self::Byte(_) => FieldType::Byte,
            Self::Char(_) => FieldType::Char,
            Self::Word(_) => FieldType::Word,
            Self::Short(_) => FieldType::Short,
            Self::Dword(_) => FieldType::Dword,
            Self::Int(_) => FieldType::Int,
            Self::Dword64(_) => FieldType::Dword64,
            Self::Int64(_) => FieldType::Int64,
            Self::Float(_) => FieldType::Float,
            Self::Double(_) => FieldType::Double,
            Self::ExoString(_) => FieldType::ExoString,
            Self::ResRef(_) => FieldType::ResRef,
            Self::LocString(_) => FieldType::LocString,
            Self::Void(_) => FieldType::Void,
            Self::Struct(_) => FieldType::Struct,
            Self::List(_) => FieldType::List,
            Self::Orientation(_) => FieldType::Orientation,
            Self::Vector(_) => FieldType::Vector,
            Self::StrRef(_) => FieldType::StrRef,
        }
    }

    /// Any integer variant (including `StrRef`) widened to `i128`.
    #[must_use]
    pub fn as_integer(&self) -> Option<i128> {
        Some(match self {
            Self::Byte(v) => i128::from(*v),
            Self::Char(v) => i128::from(*v),
            Self::Word(v) => i128::from(*v),
            Self::Short(v) => i128::from(*v),
            Self::Dword(v) | Self::StrRef(v) => i128::from(*v),
            Self::Int(v) => i128::from(*v),
            Self::Dword64(v) => i128::from(*v),
            Self::Int64(v) => i128::from(*v),
            _ => return None,
        })
    }
}

/// A labelled value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Field label (at most [`MAX_LABEL_LEN`] bytes).
    pub label: String,
    /// The value.
    pub value: Value,
}

impl Field {
    /// Convenience constructor.
    #[must_use]
    pub fn new(label: impl Into<String>, value: Value) -> Self {
        Self {
            label: label.into(),
            value,
        }
    }
}

/// A struct: an id and an ordered list of fields.
///
/// Labels are not required to be unique; lookups return the first match.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Struct {
    /// The struct id (`0xFFFFFFFF` is common for top-level structs).
    pub id: u32,
    /// Fields in file order.
    pub fields: Vec<Field>,
}

macro_rules! typed_getter {
    ($(#[$doc:meta])* $name:ident, $variant:ident, $ty:ty) => {
        $(#[$doc])*
        #[must_use]
        pub fn $name(&self, label: &str) -> Option<$ty> {
            match self.get(label)? {
                Value::$variant(v) => Some(*v),
                _ => None,
            }
        }
    };
}

impl Struct {
    /// A struct with the given id and no fields.
    #[must_use]
    pub fn new(id: u32) -> Self {
        Self {
            id,
            fields: Vec::new(),
        }
    }

    /// Append a field.
    pub fn push(&mut self, label: impl Into<String>, value: Value) {
        self.fields.push(Field::new(label, value));
    }

    /// The value of the first field called `label` (case-sensitive).
    #[must_use]
    pub fn get(&self, label: &str) -> Option<&Value> {
        self.fields
            .iter()
            .find(|f| f.label == label)
            .map(|f| &f.value)
    }

    typed_getter!(
        /// A `BYTE` field.
        get_byte,
        Byte,
        u8
    );
    typed_getter!(
        /// A `CHAR` field.
        get_char,
        Char,
        i8
    );
    typed_getter!(
        /// A `WORD` field.
        get_word,
        Word,
        u16
    );
    typed_getter!(
        /// A `SHORT` field.
        get_short,
        Short,
        i16
    );
    typed_getter!(
        /// A `DWORD` field.
        get_dword,
        Dword,
        u32
    );
    typed_getter!(
        /// An `INT` field.
        get_int,
        Int,
        i32
    );
    typed_getter!(
        /// A `DWORD64` field.
        get_dword64,
        Dword64,
        u64
    );
    typed_getter!(
        /// An `INT64` field.
        get_int64,
        Int64,
        i64
    );
    typed_getter!(
        /// A `FLOAT` field.
        get_float,
        Float,
        f32
    );
    typed_getter!(
        /// A `DOUBLE` field.
        get_double,
        Double,
        f64
    );
    typed_getter!(
        /// A `StrRef` field.
        get_strref,
        StrRef,
        u32
    );
    typed_getter!(
        /// An `Orientation` field.
        get_orientation,
        Orientation,
        [f32; 4]
    );
    typed_getter!(
        /// A `Vector` field.
        get_vector,
        Vector,
        [f32; 3]
    );

    /// A `CExoString` field.
    #[must_use]
    pub fn get_string(&self, label: &str) -> Option<&str> {
        match self.get(label)? {
            Value::ExoString(s) => Some(s),
            _ => None,
        }
    }

    /// A `CResRef` field.
    #[must_use]
    pub fn get_resref(&self, label: &str) -> Option<&ResRef> {
        match self.get(label)? {
            Value::ResRef(r) => Some(r),
            _ => None,
        }
    }

    /// A `CExoLocString` field.
    #[must_use]
    pub fn get_locstring(&self, label: &str) -> Option<&LocString> {
        match self.get(label)? {
            Value::LocString(s) => Some(s),
            _ => None,
        }
    }

    /// A `VOID` field.
    #[must_use]
    pub fn get_void(&self, label: &str) -> Option<&[u8]> {
        match self.get(label)? {
            Value::Void(b) => Some(b),
            _ => None,
        }
    }

    /// A nested struct field.
    #[must_use]
    pub fn get_struct(&self, label: &str) -> Option<&Struct> {
        match self.get(label)? {
            Value::Struct(s) => Some(s),
            _ => None,
        }
    }

    /// A list field.
    #[must_use]
    pub fn get_list(&self, label: &str) -> Option<&[Struct]> {
        match self.get(label)? {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    /// Any integer field widened to `i128`.
    #[must_use]
    pub fn get_integer(&self, label: &str) -> Option<i128> {
        self.get(label)?.as_integer()
    }
}

/// A parsed GFF file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gff {
    /// The four-byte file type tag.
    pub file_type: FileType,
    /// The root struct.
    pub root: Struct,
}

impl Gff {
    /// A GFF with an empty root struct (id `0xFFFFFFFF`).
    #[must_use]
    pub fn new(file_type: FileType) -> Self {
        Self {
            file_type,
            root: Struct::new(u32::MAX),
        }
    }

    /// Parse a binary GFF V3.2 file.
    ///
    /// # Errors
    ///
    /// Returns a [`GffError`] for any malformed input. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, GffError> {
        read::parse(data)
    }

    /// Serialise as GFF V3.2.
    ///
    /// # Errors
    ///
    /// Returns a [`GffError`] if the model cannot be represented, for example a
    /// label longer than 16 bytes or a character outside Windows-1252.
    pub fn to_bytes(&self) -> Result<Vec<u8>, GffError> {
        write::write(self)
    }
}
