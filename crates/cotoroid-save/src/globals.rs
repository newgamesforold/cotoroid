// SPDX-License-Identifier: GPL-3.0-or-later

//! `GLOBALVARS.res` (GFF `GVT `): the global variables, and their packing.
//!
//! `specs/saves.md` section 5 is normative. The file holds four name
//! catalogues (`CatBoolean`, `CatNumber`, `CatLocation`, `CatString`, each a
//! list of structs with one `Name`) and the values, matched to the names **by
//! position**:
//!
//! | Kind | Field | Packing |
//! |---|---|---|
//! | boolean | `ValBoolean` (VOID) | bit array, **MSB first**: boolean `i` is bit `7 - i % 8` of byte `i / 8`; length `floor(n / 8) + 1` bytes |
//! | number | `ValNumber` (VOID) | one unsigned byte each |
//! | location | `ValLocation` (VOID) | 24-byte slots, six little-endian `f32` (position x y z, orientation x y z); the game writes 100 slots, only the first `n` are meaningful |
//! | string | `ValString` (list) | one struct with a `String` per name |
//!
//! The reader accepts the value fields being longer than needed (the extra
//! bytes are opaque and kept for the rewrite) and rejects them being shorter.
//! Names are matched case-insensitively (lowercased at lookup, the original
//! spelling is kept).

use std::collections::BTreeMap;

use cotoroid_formats::gff::{Gff, Struct, Value};

use crate::error::{FileKind, SaveError, Warning};
use crate::gffutil::{lower, new_gff, opt_list, parse_gff, req_list};
use crate::limits::{
    LOCATION_SLOT_BYTES, MAX_GLOBAL_NAMES, MAX_GLOBAL_STRINGS, MAX_VAL_BOOLEAN_BYTES,
    MAX_VAL_LOCATION_BYTES, MAX_VAL_NUMBER_BYTES, MAX_VARIABLE_NAME_LEN,
};

const FILE: FileKind = FileKind::GlobalVars;
const TAG: &[u8; 4] = b"GVT ";
/// Slots the game writes for `ValLocation`.
const GAME_LOCATION_SLOTS: usize = 100;

/// Bytes of `ValBoolean` for `n` booleans in the game's own files:
/// `floor(n / 8) + 1`.
#[must_use]
pub const fn boolean_bytes(n: usize) -> usize {
    n / 8 + 1
}

/// Number of variables per type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GlobalCounts {
    /// Booleans.
    pub booleans: usize,
    /// Numbers.
    pub numbers: usize,
    /// Locations.
    pub locations: usize,
    /// Strings.
    pub strings: usize,
}

impl GlobalCounts {
    /// The sum over all types.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.booleans + self.numbers + self.locations + self.strings
    }
}

/// A location value: position and an orientation vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    /// Position x, y, z.
    pub position: [f32; 3],
    /// Orientation vector x, y, z.
    pub orientation: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Names {
    names: Vec<String>,
    index: BTreeMap<String, usize>,
}

impl Names {
    fn push(&mut self, name: String) -> usize {
        let i = self.names.len();
        self.index.entry(lower(&name)).or_insert(i);
        self.names.push(name);
        i
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.index.get(&lower(name)).copied()
    }
}

/// The typed view of `GLOBALVARS.res`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalVars {
    booleans: Names,
    val_boolean: Vec<u8>,
    numbers: Names,
    val_number: Vec<u8>,
    locations: Names,
    val_location: Vec<u8>,
    strings: Names,
    string_values: Vec<String>,
    /// Non-fatal observations (duplicate or unnamed variables).
    pub warnings: Vec<Warning>,
}

impl Default for GlobalVars {
    fn default() -> Self {
        Self::new()
    }
}

fn name_of(s: &Struct, key: &'static str, what: &'static str, w: &mut Vec<Warning>) -> String {
    match s.get(key) {
        Some(Value::ExoString(n)) => n.clone(),
        _ => {
            w.push(Warning::new(
                "unnamed-variable",
                format!("a {what} has no `{key}`"),
            ));
            String::new()
        }
    }
}

fn read_names(
    root: &Struct,
    label: &'static str,
    what: &'static str,
    max: usize,
    required: bool,
    warnings: &mut Vec<Warning>,
) -> Result<Names, SaveError> {
    let list = if required {
        Some(req_list(root, FILE, label, max)?)
    } else {
        opt_list(root, FILE, label, max)?
    };
    let mut out = Names::default();
    for s in list.unwrap_or(&[]) {
        let name = name_of(s, "Name", what, warnings);
        if name.len() > MAX_VARIABLE_NAME_LEN {
            return Err(SaveError::Inconsistent {
                file: FILE,
                reason: "a variable name is longer than 255 bytes",
            });
        }
        if !name.is_empty() && out.find(&name).is_some() {
            warnings.push(Warning::new(
                "duplicate-variable",
                format!("a {what} name repeats an earlier one (case-insensitive)"),
            ));
        }
        out.push(name);
    }
    Ok(out)
}

fn read_void<'a>(
    root: &'a Struct,
    label: &'static str,
    max: usize,
    min: usize,
) -> Result<&'a [u8], SaveError> {
    match root.get(label) {
        None => Err(SaveError::MissingField { file: FILE, label }),
        Some(Value::Void(b)) => {
            if b.len() > max {
                Err(SaveError::TooMany {
                    file: FILE,
                    what: label,
                    count: b.len(),
                    max,
                })
            } else if b.len() < min {
                Err(SaveError::Inconsistent {
                    file: FILE,
                    reason: "a value block is shorter than its name list needs",
                })
            } else {
                Ok(b)
            }
        }
        Some(_) => Err(SaveError::WrongFieldType { file: FILE, label }),
    }
}

impl GlobalVars {
    /// An empty set with the game's block sizes (one boolean byte, 100
    /// location slots).
    #[must_use]
    pub fn new() -> Self {
        Self {
            booleans: Names::default(),
            val_boolean: vec![0; boolean_bytes(0)],
            numbers: Names::default(),
            val_number: Vec::new(),
            locations: Names::default(),
            val_location: vec![0; GAME_LOCATION_SLOTS * LOCATION_SLOT_BYTES],
            strings: Names::default(),
            string_values: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Read the typed view from `GLOBALVARS.res` bytes.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the GFF is malformed, has the wrong tag, lacks a
    /// field, or a count or block size is over its limit or too small.
    pub fn parse(bytes: &[u8]) -> Result<Self, SaveError> {
        Self::from_gff(&parse_gff(bytes, FILE, TAG)?)
    }

    /// Read the typed view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// As [`GlobalVars::parse`], without the parse errors.
    pub fn from_gff(gff: &Gff) -> Result<Self, SaveError> {
        let root = &gff.root;
        let mut warnings = Vec::new();
        let booleans = read_names(
            root,
            "CatBoolean",
            "boolean",
            MAX_GLOBAL_NAMES,
            true,
            &mut warnings,
        )?;
        let numbers = read_names(
            root,
            "CatNumber",
            "number",
            MAX_GLOBAL_NAMES,
            true,
            &mut warnings,
        )?;
        let locations = read_names(
            root,
            "CatLocation",
            "location",
            MAX_VAL_LOCATION_BYTES / LOCATION_SLOT_BYTES,
            true,
            &mut warnings,
        )?;
        let strings = read_names(
            root,
            "CatString",
            "string",
            MAX_GLOBAL_STRINGS,
            false,
            &mut warnings,
        )?;

        let val_boolean = read_void(
            root,
            "ValBoolean",
            MAX_VAL_BOOLEAN_BYTES,
            booleans.names.len().div_ceil(8),
        )?
        .to_vec();
        let val_number =
            read_void(root, "ValNumber", MAX_VAL_NUMBER_BYTES, numbers.names.len())?.to_vec();
        let val_location = read_void(
            root,
            "ValLocation",
            MAX_VAL_LOCATION_BYTES,
            locations.names.len() * LOCATION_SLOT_BYTES,
        )?
        .to_vec();

        let mut string_values = Vec::new();
        for s in opt_list(root, FILE, "ValString", MAX_GLOBAL_STRINGS)?.unwrap_or(&[]) {
            string_values.push(match s.get("String") {
                Some(Value::ExoString(v)) => v.clone(),
                _ => {
                    warnings.push(Warning::new(
                        "unnamed-variable",
                        "a string value has no `String`",
                    ));
                    String::new()
                }
            });
        }
        if string_values.len() < strings.names.len() {
            return Err(SaveError::Inconsistent {
                file: FILE,
                reason: "fewer string values than string names",
            });
        }
        Ok(Self {
            booleans,
            val_boolean,
            numbers,
            val_number,
            locations,
            val_location,
            strings,
            string_values,
            warnings,
        })
    }

    /// Variables per type.
    #[must_use]
    pub fn counts(&self) -> GlobalCounts {
        GlobalCounts {
            booleans: self.booleans.names.len(),
            numbers: self.numbers.names.len(),
            locations: self.locations.names.len(),
            strings: self.strings.names.len(),
        }
    }

    /// Boolean names in catalogue order (original spelling).
    #[must_use]
    pub fn boolean_names(&self) -> &[String] {
        &self.booleans.names
    }

    /// Number names in catalogue order.
    #[must_use]
    pub fn number_names(&self) -> &[String] {
        &self.numbers.names
    }

    /// Location names in catalogue order.
    #[must_use]
    pub fn location_names(&self) -> &[String] {
        &self.locations.names
    }

    /// String names in catalogue order.
    #[must_use]
    pub fn string_names(&self) -> &[String] {
        &self.strings.names
    }

    fn bit(&self, i: usize) -> bool {
        self.val_boolean
            .get(i / 8)
            .is_some_and(|b| (b >> (7 - i % 8)) & 1 == 1)
    }

    /// The boolean called `name` (case-insensitive).
    #[must_use]
    pub fn boolean(&self, name: &str) -> Option<bool> {
        self.booleans.find(name).map(|i| self.bit(i))
    }

    /// The boolean at catalogue position `i`.
    #[must_use]
    pub fn boolean_at(&self, i: usize) -> Option<bool> {
        (i < self.booleans.names.len()).then(|| self.bit(i))
    }

    /// The number called `name` (case-insensitive), one unsigned byte.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<u8> {
        self.numbers
            .find(name)
            .and_then(|i| self.val_number.get(i).copied())
    }

    /// The location called `name` (case-insensitive).
    #[must_use]
    pub fn location(&self, name: &str) -> Option<Location> {
        self.locations.find(name).and_then(|i| self.location_at(i))
    }

    /// The location at catalogue position `i`.
    #[must_use]
    pub fn location_at(&self, i: usize) -> Option<Location> {
        let start = i.checked_mul(LOCATION_SLOT_BYTES)?;
        let slot = self.val_location.get(start..start + LOCATION_SLOT_BYTES)?;
        let mut f = [0f32; 6];
        for (dst, src) in f.iter_mut().zip(slot.as_chunks::<4>().0.iter()) {
            *dst = f32::from_le_bytes(*src);
        }
        Some(Location {
            position: [f[0], f[1], f[2]],
            orientation: [f[3], f[4], f[5]],
        })
    }

    /// The string called `name` (case-insensitive).
    #[must_use]
    pub fn string(&self, name: &str) -> Option<&str> {
        self.strings
            .find(name)
            .and_then(|i| self.string_values.get(i))
            .map(String::as_str)
    }

    fn check_new(&self, names: &Names, max: usize) -> bool {
        names.names.len() < max
    }

    /// Append a boolean. Returns `false` (and does nothing) at the limit.
    pub fn push_boolean(&mut self, name: &str, value: bool) -> bool {
        if !self.check_new(&self.booleans, MAX_GLOBAL_NAMES) {
            return false;
        }
        let i = self.booleans.push(name.to_owned());
        if self.val_boolean.len() < boolean_bytes(i + 1) {
            self.val_boolean.resize(boolean_bytes(i + 1), 0);
        }
        self.set_bit(i, value);
        true
    }

    fn set_bit(&mut self, i: usize, value: bool) {
        if let Some(b) = self.val_boolean.get_mut(i / 8) {
            let mask = 0x80u8 >> (i % 8);
            if value {
                *b |= mask;
            } else {
                *b &= !mask;
            }
        }
    }

    /// Set an existing boolean. Returns `false` if there is none called `name`.
    pub fn set_boolean(&mut self, name: &str, value: bool) -> bool {
        match self.booleans.find(name) {
            Some(i) => {
                self.set_bit(i, value);
                true
            }
            None => false,
        }
    }

    /// Append a number. Returns `false` at the limit.
    pub fn push_number(&mut self, name: &str, value: u8) -> bool {
        if !self.check_new(&self.numbers, MAX_GLOBAL_NAMES) {
            return false;
        }
        let i = self.numbers.push(name.to_owned());
        if self.val_number.len() <= i {
            self.val_number.resize(i + 1, 0);
        }
        if let Some(b) = self.val_number.get_mut(i) {
            *b = value;
        }
        true
    }

    /// Append a location. Returns `false` at the limit.
    pub fn push_location(&mut self, name: &str, value: Location) -> bool {
        if !self.check_new(
            &self.locations,
            MAX_VAL_LOCATION_BYTES / LOCATION_SLOT_BYTES,
        ) {
            return false;
        }
        let i = self.locations.push(name.to_owned());
        let end = (i + 1) * LOCATION_SLOT_BYTES;
        if self.val_location.len() < end {
            self.val_location.resize(end, 0);
        }
        let floats = value.position.into_iter().chain(value.orientation);
        if let Some(slot) = self.val_location.get_mut(i * LOCATION_SLOT_BYTES..end) {
            for (dst, f) in slot.as_chunks_mut::<4>().0.iter_mut().zip(floats) {
                dst.copy_from_slice(&f.to_le_bytes());
            }
        }
        true
    }

    /// Append a string. Returns `false` at the limit.
    pub fn push_string(&mut self, name: &str, value: &str) -> bool {
        if !self.check_new(&self.strings, MAX_GLOBAL_STRINGS) {
            return false;
        }
        self.strings.push(name.to_owned());
        self.string_values.push(value.to_owned());
        true
    }

    /// Build the GFF with the game's field order. The value blocks are written
    /// exactly as held, so a view read from a file and written back is equal
    /// to the file's model.
    #[must_use]
    pub fn to_gff(&self) -> Gff {
        let cat = |names: &Names| {
            Value::List(
                names
                    .names
                    .iter()
                    .map(|n| {
                        let mut s = Struct::new(0);
                        s.push("Name", Value::ExoString(n.clone()));
                        s
                    })
                    .collect(),
            )
        };
        let mut gff = new_gff(TAG);
        let r = &mut gff.root;
        r.push("CatBoolean", cat(&self.booleans));
        r.push("CatNumber", cat(&self.numbers));
        r.push("CatLocation", cat(&self.locations));
        r.push("CatString", cat(&self.strings));
        r.push("ValBoolean", Value::Void(self.val_boolean.clone()));
        r.push("ValNumber", Value::Void(self.val_number.clone()));
        r.push("ValLocation", Value::Void(self.val_location.clone()));
        r.push(
            "ValString",
            Value::List(
                self.string_values
                    .iter()
                    .map(|v| {
                        let mut s = Struct::new(0);
                        s.push("String", Value::ExoString(v.clone()));
                        s
                    })
                    .collect(),
            ),
        );
        gff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(x: f32) -> Location {
        Location {
            position: [x, 2.0, 3.0],
            orientation: [0.0, 1.0, 0.0],
        }
    }

    #[test]
    fn boolean_bits_are_msb_first() {
        let mut g = GlobalVars::new();
        for i in 0..10 {
            assert!(g.push_boolean(&format!("B{i}"), i == 0 || i == 7 || i == 8));
        }
        let gff = g.to_gff();
        let Some(Value::Void(bytes)) = gff.root.get("ValBoolean") else {
            panic!("ValBoolean");
        };
        // Bit 0 is the top bit of byte 0; bit 7 the bottom bit of byte 0; bit 8
        // the top bit of byte 1.
        assert_eq!(bytes, &vec![0b1000_0001, 0b1000_0000]);
        assert_eq!(g.boolean("b0"), Some(true));
        assert_eq!(g.boolean("B1"), Some(false));
        assert_eq!(g.boolean("b7"), Some(true));
        assert_eq!(g.boolean("b8"), Some(true));
        assert_eq!(g.boolean("b9"), Some(false));
        assert_eq!(g.boolean("nope"), None);
    }

    #[test]
    fn boolean_length_is_floor_n_over_8_plus_1() {
        assert_eq!(boolean_bytes(0), 1);
        assert_eq!(boolean_bytes(7), 1);
        assert_eq!(boolean_bytes(8), 2);
        assert_eq!(boolean_bytes(809), 102);
        let mut g = GlobalVars::new();
        for i in 0..809 {
            g.push_boolean(&format!("b{i}"), i % 3 == 0);
        }
        let gff = g.to_gff();
        let Some(Value::Void(bytes)) = gff.root.get("ValBoolean") else {
            panic!("ValBoolean");
        };
        assert_eq!(bytes.len(), 102);
        // Only the top bit of the last byte can be used (809 % 8 == 1).
        assert_eq!(bytes[101] & 0x7F, 0);
        let back = GlobalVars::from_gff(&gff).unwrap();
        for i in 0..809 {
            assert_eq!(back.boolean_at(i), Some(i % 3 == 0), "bit {i}");
        }
    }

    #[test]
    fn a_tolerant_reader_accepts_ceil_length() {
        // 8 booleans in exactly one byte (ceil) is accepted; the writer's
        // floor + 1 form has two.
        let mut g = GlobalVars::new();
        for i in 0..8 {
            g.push_boolean(&format!("b{i}"), true);
        }
        let mut gff = g.to_gff();
        for f in &mut gff.root.fields {
            if f.label == "ValBoolean" {
                f.value = Value::Void(vec![0xFF]);
            }
        }
        let back = GlobalVars::from_gff(&gff).unwrap();
        assert_eq!(back.boolean("b7"), Some(true));
        // One byte fewer than ceil(n / 8) is refused.
        for f in &mut gff.root.fields {
            if f.label == "ValBoolean" {
                f.value = Value::Void(vec![]);
            }
        }
        assert!(matches!(
            GlobalVars::from_gff(&gff),
            Err(SaveError::Inconsistent { .. })
        ));
    }

    #[test]
    fn numbers_locations_and_strings() {
        let mut g = GlobalVars::new();
        g.push_number("N_ONE", 200);
        g.push_number("n_two", 7);
        g.push_location("Spot", loc(1.5));
        g.push_string("Greeting", "hello");
        assert_eq!(g.number("n_one"), Some(200));
        assert_eq!(g.number("N_TWO"), Some(7));
        assert_eq!(g.location("spot"), Some(loc(1.5)));
        assert_eq!(g.string("GREETING"), Some("hello"));
        assert_eq!(
            g.counts(),
            GlobalCounts {
                booleans: 0,
                numbers: 2,
                locations: 1,
                strings: 1
            }
        );
        assert_eq!(g.counts().total(), 4);
        let bytes = g.to_gff().to_bytes().unwrap();
        let back = GlobalVars::parse(&bytes).unwrap();
        assert_eq!(back, g);
        assert_eq!(back.to_gff(), g.to_gff());
    }

    #[test]
    fn location_slot_is_six_floats_of_24_bytes() {
        let mut g = GlobalVars::new();
        g.push_location("a", loc(1.0));
        g.push_location("b", loc(9.0));
        let gff = g.to_gff();
        let Some(Value::Void(bytes)) = gff.root.get("ValLocation") else {
            panic!("ValLocation");
        };
        assert_eq!(bytes.len(), 2400);
        assert_eq!(&bytes[24..28], &9.0f32.to_le_bytes());
        assert_eq!(&bytes[40..44], &1.0f32.to_le_bytes()); // second slot, y of orientation? index 4
    }

    #[test]
    fn extra_bytes_are_kept_for_the_rewrite() {
        let mut g = GlobalVars::new();
        g.push_boolean("a", true);
        let mut gff = g.to_gff();
        for f in &mut gff.root.fields {
            match f.label.as_str() {
                "ValBoolean" => f.value = Value::Void(vec![0x80, 0xAB, 0xCD]),
                "ValNumber" => f.value = Value::Void(vec![9, 9, 9]),
                _ => {}
            }
        }
        let back = GlobalVars::from_gff(&gff).unwrap();
        assert_eq!(back.to_gff(), gff);
    }

    #[test]
    fn short_value_blocks_and_missing_fields_are_errors() {
        let mut g = GlobalVars::new();
        g.push_number("n", 1);
        g.push_location("l", loc(0.0));
        let good = g.to_gff();
        let mut gff = good.clone();
        for f in &mut gff.root.fields {
            if f.label == "ValNumber" {
                f.value = Value::Void(vec![]);
            }
        }
        assert!(matches!(
            GlobalVars::from_gff(&gff),
            Err(SaveError::Inconsistent { .. })
        ));
        let mut gff = good.clone();
        for f in &mut gff.root.fields {
            if f.label == "ValLocation" {
                f.value = Value::Void(vec![0; 23]);
            }
        }
        assert!(matches!(
            GlobalVars::from_gff(&gff),
            Err(SaveError::Inconsistent { .. })
        ));
        let mut gff = good;
        gff.root.fields.retain(|f| f.label != "CatNumber");
        assert!(matches!(
            GlobalVars::from_gff(&gff),
            Err(SaveError::MissingField {
                label: "CatNumber",
                ..
            })
        ));
    }

    #[test]
    fn name_count_boundary() {
        let make = |n: usize| {
            let mut gff = GlobalVars::new().to_gff();
            for f in &mut gff.root.fields {
                if f.label == "CatNumber" {
                    f.value = Value::List((0..n).map(|_| Struct::new(0)).collect());
                }
                if f.label == "ValNumber" {
                    f.value = Value::Void(vec![0; n.min(MAX_VAL_NUMBER_BYTES)]);
                }
            }
            gff
        };
        assert!(GlobalVars::from_gff(&make(MAX_GLOBAL_NAMES)).is_ok());
        assert!(matches!(
            GlobalVars::from_gff(&make(MAX_GLOBAL_NAMES + 1)),
            Err(SaveError::TooMany { .. })
        ));
        // Value block over its limit.
        let mut gff = GlobalVars::new().to_gff();
        for f in &mut gff.root.fields {
            if f.label == "ValNumber" {
                f.value = Value::Void(vec![0; MAX_VAL_NUMBER_BYTES + 1]);
            }
        }
        assert!(matches!(
            GlobalVars::from_gff(&gff),
            Err(SaveError::TooMany { .. })
        ));
    }

    #[test]
    fn duplicate_and_unnamed_variables_warn() {
        let mut g = GlobalVars::new();
        g.push_number("Same", 1);
        g.push_number("SAME", 2);
        let mut gff = g.to_gff();
        for f in &mut gff.root.fields {
            if f.label == "CatNumber"
                && let Value::List(l) = &mut f.value
            {
                l.push(Struct::new(0));
            }
            if f.label == "ValNumber" {
                f.value = Value::Void(vec![1, 2, 3]);
            }
        }
        let back = GlobalVars::from_gff(&gff).unwrap();
        assert_eq!(back.warnings.len(), 2);
        // Lookup returns the first of the duplicates.
        assert_eq!(back.number("same"), Some(1));
    }

    #[test]
    fn overlong_name_is_an_error() {
        let mut g = GlobalVars::new();
        g.push_number(&"x".repeat(MAX_VARIABLE_NAME_LEN), 1);
        assert!(GlobalVars::from_gff(&g.to_gff()).is_ok());
        let mut g = GlobalVars::new();
        g.push_number(&"x".repeat(MAX_VARIABLE_NAME_LEN + 1), 1);
        assert!(matches!(
            GlobalVars::from_gff(&g.to_gff()),
            Err(SaveError::Inconsistent { .. })
        ));
    }

    #[test]
    fn missing_string_pair_is_an_empty_set() {
        let mut gff = GlobalVars::new().to_gff();
        gff.root
            .fields
            .retain(|f| f.label != "CatString" && f.label != "ValString");
        assert_eq!(GlobalVars::from_gff(&gff).unwrap().counts().strings, 0);
    }
}
