// SPDX-License-Identifier: GPL-3.0-or-later

//! `savenfo.res` (GFF `NFO `): the summary shown in the load menu.
//!
//! Fields are looked up by label, not position (autosaves use a different
//! field order). Labels that references read but that no observed file has
//! (`PCNAME`, `TIMESTAMP`) are not required.

use cotoroid_formats::gff::{Gff, ResRef, Value};

use crate::error::{FileKind, SaveError, Warning};
use crate::gffutil::{lower, new_gff, opt_int, opt_string, parse_gff, req_int, req_string};
use crate::labels as l;

const FILE: FileKind = FileKind::SaveNfo;
const TAG: &[u8; 4] = b"NFO ";
/// Highest `PORTRAITn` index looked for.
const MAX_PORTRAITS: usize = 8;

/// The typed view of `savenfo.res`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveInfo {
    /// Display name of the area (`AREANAME`).
    pub area_name: String,
    /// Module the game is in (`LASTMODULE`), lowercased.
    pub last_module: String,
    /// Play time in **seconds** (`TIMEPLAYED`).
    pub time_played_seconds: u32,
    /// The cheat flag (`CHEATUSED`).
    pub cheat_used: bool,
    /// The user's save name (`SAVEGAMENAME`); absent in autosaves.
    pub save_name: Option<String>,
    /// `PORTRAIT0..`: the party's portrait resrefs, lowercased, in order,
    /// stopping at the first absent index. Index 0 is the player character.
    pub portraits: Vec<String>,
    /// `GAMEPLAYHINT`.
    pub gameplay_hint: u8,
    /// `STORYHINT`.
    pub story_hint: u8,
    /// Whether the file carries autosave-only fields (`PCAUTOSAVE` or
    /// `AUTOSAVEPARAMS`).
    pub has_autosave_fields: bool,
    /// `PCNAME` (KotOR II): the player character's name, shown in the load
    /// menu.
    pub player_name: Option<String>,
    /// `TIMESTAMP` (KotOR II): when the slot was written, as stored.
    pub time_stamp: Option<u64>,
    /// `REBOOTAUTOSAVE` (KotOR II).
    pub reboot_autosave: Option<bool>,
    /// `PCAUTOSAVE` (KotOR II), when it is a byte.
    pub pc_autosave: Option<bool>,
    /// `STORYHINT0..` (KotOR II): the values present, in order, stopping at
    /// the first absent index. Kept for a round trip; nothing reads them.
    pub story_hints: Vec<u8>,
    /// `LIVECONTENT` (KotOR II): the presence mask over `LIVE1..`. Kept;
    /// nothing reads it.
    pub live_content: Option<u8>,
    /// How many of `LIVE1..LIVE8` (the downloadable-content names) are
    /// present. The names are not read.
    pub live_entries: usize,
    /// Non-fatal observations.
    pub warnings: Vec<Warning>,
}

impl SaveInfo {
    /// Read the typed view from `savenfo.res` bytes.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the GFF is malformed, is not an `NFO `, or lacks
    /// `AREANAME`, `LASTMODULE` or `TIMEPLAYED`.
    pub fn parse(bytes: &[u8]) -> Result<Self, SaveError> {
        Self::from_gff(&parse_gff(bytes, FILE, TAG)?)
    }

    /// Read the typed view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// As [`SaveInfo::parse`], without the parse errors.
    pub fn from_gff(gff: &Gff) -> Result<Self, SaveError> {
        let root = &gff.root;
        let mut warnings = Vec::new();
        let mut portraits = Vec::new();
        for n in 0..MAX_PORTRAITS {
            let label = format!("PORTRAIT{n}");
            match root.get(&label) {
                Some(Value::ResRef(r)) => {
                    if r.is_empty() {
                        warnings.push(Warning::new("empty-portrait", format!("{label} is empty")));
                    }
                    portraits.push(r.as_str().to_owned());
                }
                Some(_) => warnings.push(Warning::new(
                    "portrait-type",
                    format!("{label} is not a resref"),
                )),
                None => break,
            }
        }
        let mut story_hints = Vec::new();
        for label in l::NFO_STORYHINT {
            match root.get(label).and_then(Value::as_integer) {
                Some(v) => match u8::try_from(v) {
                    Ok(v) => story_hints.push(v),
                    Err(_) => {
                        warnings.push(Warning::new(
                            "story-hint",
                            format!("{label} does not fit a byte"),
                        ));
                        break;
                    }
                },
                None => break,
            }
        }
        // Types are the research's, unverified: a field of
        // another kind is dropped with a warning, never an error.
        let mut lenient = |label: &'static str| -> Option<i128> {
            let v = root.get(label)?;
            let got = v.as_integer();
            if got.is_none() {
                warnings.push(Warning::new(
                    "k2-field",
                    format!("{label} is not an integer; ignored"),
                ));
            }
            got
        };
        let time_raw = lenient(l::NFO_TIMESTAMP);
        let reboot_autosave = lenient(l::NFO_REBOOTAUTOSAVE).map(|v| v != 0);
        // `PCAUTOSAVE` is a byte in KotOR II; a KotOR I autosave's is [UNV], so
        // a value of another kind is not a warning.
        let pc_autosave = root
            .get(l::NFO_PCAUTOSAVE)
            .and_then(Value::as_integer)
            .map(|v| v != 0);
        let live_raw = lenient(l::NFO_LIVECONTENT);
        let time_stamp = time_raw.and_then(|v| u64::try_from(v).ok());
        let live_content = live_raw.and_then(|v| u8::try_from(v).ok());
        for (raw, kept, label) in [
            (time_raw, time_stamp.is_some(), l::NFO_TIMESTAMP),
            (live_raw, live_content.is_some(), l::NFO_LIVECONTENT),
        ] {
            if raw.is_some() && !kept {
                warnings.push(Warning::new(
                    "k2-field",
                    format!("{label} is out of range; ignored"),
                ));
            }
        }
        let live_entries = l::NFO_LIVE
            .iter()
            .filter(|label| matches!(root.get(label), Some(Value::ExoString(_))))
            .count();
        let player_name = match root.get(l::NFO_PCNAME) {
            Some(Value::ExoString(n)) => Some(n.clone()),
            Some(_) => {
                warnings.push(Warning::new("k2-field", "PCNAME is not a string; ignored"));
                None
            }
            None => None,
        };
        Ok(Self {
            area_name: req_string(root, FILE, "AREANAME")?,
            last_module: lower(&req_string(root, FILE, "LASTMODULE")?),
            time_played_seconds: req_int(root, FILE, "TIMEPLAYED")?,
            cheat_used: opt_int::<u8>(root, FILE, "CHEATUSED")?.is_some_and(|v| v != 0),
            save_name: opt_string(root, FILE, "SAVEGAMENAME")?,
            portraits,
            gameplay_hint: opt_int(root, FILE, "GAMEPLAYHINT")?.unwrap_or(0),
            story_hint: opt_int(root, FILE, "STORYHINT")?.unwrap_or(0),
            has_autosave_fields: root.get("PCAUTOSAVE").is_some()
                || root.get("AUTOSAVEPARAMS").is_some(),
            player_name,
            time_stamp,
            reboot_autosave,
            pc_autosave,
            story_hints,
            live_content,
            live_entries,
            warnings,
        })
    }

    /// Build a GFF holding this view, in the field order of a normal save
    /// folder (without the Xbox Live leftovers).
    #[must_use]
    pub fn to_gff(&self) -> Gff {
        let mut gff = new_gff(TAG);
        let r = &mut gff.root;
        r.push("AREANAME", Value::ExoString(self.area_name.clone()));
        r.push("LASTMODULE", Value::ExoString(self.last_module.clone()));
        r.push("TIMEPLAYED", Value::Dword(self.time_played_seconds));
        r.push("CHEATUSED", Value::Byte(u8::from(self.cheat_used)));
        if let Some(name) = &self.save_name {
            r.push("SAVEGAMENAME", Value::ExoString(name.clone()));
        }
        r.push("GAMEPLAYHINT", Value::Byte(self.gameplay_hint));
        r.push("STORYHINT", Value::Byte(self.story_hint));
        for (i, p) in self.portraits.iter().enumerate() {
            r.push(format!("PORTRAIT{i}"), Value::ResRef(ResRef::new(p)));
        }
        // KotOR II's additions, only those set (a KotOR I summary writes none).
        if let Some(n) = &self.player_name {
            r.push(l::NFO_PCNAME, Value::ExoString(n.clone()));
        }
        if let Some(v) = self.time_stamp {
            r.push(l::NFO_TIMESTAMP, Value::Dword64(v));
        }
        if let Some(v) = self.reboot_autosave {
            r.push(l::NFO_REBOOTAUTOSAVE, Value::Byte(u8::from(v)));
        }
        if let Some(v) = self.pc_autosave {
            r.push(l::NFO_PCAUTOSAVE, Value::Byte(u8::from(v)));
        }
        for (label, v) in l::NFO_STORYHINT.iter().zip(&self.story_hints) {
            r.push(*label, Value::Byte(*v));
        }
        if let Some(v) = self.live_content {
            r.push(l::NFO_LIVECONTENT, Value::Byte(v));
        }
        gff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SaveInfo {
        SaveInfo {
            area_name: "Test Area".into(),
            last_module: "test_m01aa".into(),
            time_played_seconds: 3725,
            cheat_used: false,
            save_name: Some("Slot".into()),
            portraits: vec!["po_a".into(), "po_b".into()],
            gameplay_hint: 1,
            story_hint: 2,
            has_autosave_fields: false,
            player_name: None,
            time_stamp: None,
            reboot_autosave: None,
            pc_autosave: None,
            story_hints: Vec::new(),
            live_content: None,
            live_entries: 0,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn typed_round_trip() {
        let info = sample();
        let bytes = info.to_gff().to_bytes().unwrap();
        assert_eq!(SaveInfo::parse(&bytes).unwrap(), info);
    }

    #[test]
    fn module_is_lowercased_at_the_boundary() {
        let mut gff = sample().to_gff();
        gff.root
            .fields
            .iter_mut()
            .find(|f| f.label == "LASTMODULE")
            .unwrap()
            .value = Value::ExoString("TEST_M01AA".into());
        assert_eq!(SaveInfo::from_gff(&gff).unwrap().last_module, "test_m01aa");
    }

    #[test]
    fn missing_and_mistyped_fields_are_errors() {
        let mut gff = sample().to_gff();
        gff.root.fields.retain(|f| f.label != "TIMEPLAYED");
        assert!(matches!(
            SaveInfo::from_gff(&gff),
            Err(SaveError::MissingField {
                label: "TIMEPLAYED",
                ..
            })
        ));
        let mut gff = sample().to_gff();
        gff.root
            .fields
            .iter_mut()
            .find(|f| f.label == "AREANAME")
            .unwrap()
            .value = Value::Dword(1);
        assert!(matches!(
            SaveInfo::from_gff(&gff),
            Err(SaveError::WrongFieldType {
                label: "AREANAME",
                ..
            })
        ));
    }

    #[test]
    fn wrong_type_tag_is_rejected() {
        let mut gff = sample().to_gff();
        gff.file_type = cotoroid_formats::gff::FileType(*b"PT  ");
        let bytes = gff.to_bytes().unwrap();
        assert!(matches!(
            SaveInfo::parse(&bytes),
            Err(SaveError::WrongFileType { .. })
        ));
        assert!(matches!(
            SaveInfo::parse(b"not a gff"),
            Err(SaveError::Gff { .. })
        ));
    }

    #[test]
    fn autosave_fields_are_noticed() {
        let mut gff = sample().to_gff();
        gff.root.push("PCAUTOSAVE", Value::Byte(1));
        assert!(SaveInfo::from_gff(&gff).unwrap().has_autosave_fields);
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;

    fn k2() -> SaveInfo {
        SaveInfo {
            area_name: "Test Area".into(),
            last_module: "test_m01aa".into(),
            time_played_seconds: 5,
            cheat_used: false,
            save_name: Some("Slot".into()),
            portraits: vec!["po_a".into()],
            gameplay_hint: 1,
            story_hint: 0,
            has_autosave_fields: true,
            player_name: Some("Synthetic".into()),
            time_stamp: Some(0x0123_4567_89AB),
            reboot_autosave: Some(false),
            pc_autosave: Some(true),
            story_hints: vec![1, 0, 3],
            live_content: Some(0b101),
            live_entries: 0,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn a_kotor_ii_summary_round_trips() {
        let info = k2();
        let bytes = info.to_gff().to_bytes().unwrap();
        assert_eq!(SaveInfo::parse(&bytes).unwrap(), info);
    }

    #[test]
    fn a_kotor_i_summary_writes_none_of_the_additions() {
        let mut plain = k2();
        plain.player_name = None;
        plain.time_stamp = None;
        plain.reboot_autosave = None;
        plain.pc_autosave = None;
        plain.story_hints.clear();
        plain.live_content = None;
        plain.has_autosave_fields = false;
        let gff = plain.to_gff();
        for (research, label) in crate::labels::LABELS {
            if [
                "PCNAME",
                "TIMESTAMP",
                "REBOOTAUTOSAVE",
                "PCAUTOSAVE",
                "LIVE",
                "STORYHINT",
            ]
            .iter()
            .any(|p| research.starts_with(p))
            {
                assert!(gff.root.get(label).is_none(), "{label}");
            }
        }
        assert_eq!(SaveInfo::parse(&gff.to_bytes().unwrap()).unwrap(), plain);
    }

    #[test]
    fn additions_of_the_wrong_kind_are_dropped_with_a_warning_not_an_error() {
        let mut gff = k2().to_gff();
        for (label, value) in [
            ("PCNAME", Value::Int(3)),
            ("TIMESTAMP", Value::ExoString("x".into())),
            ("REBOOTAUTOSAVE", Value::Float(1.0)),
            ("LIVECONTENT", Value::Int(4096)),
            ("STORYHINT1", Value::Int(999)),
        ] {
            match gff.root.fields.iter_mut().find(|f| f.label == label) {
                Some(f) => f.value = value,
                None => gff.root.push(label, value),
            }
        }
        let info = SaveInfo::from_gff(&gff).unwrap();
        assert_eq!(info.player_name, None);
        assert_eq!(info.time_stamp, None);
        assert_eq!(info.reboot_autosave, None);
        assert_eq!(info.live_content, None);
        // Reading stops at the first value that is not a byte.
        assert_eq!(info.story_hints, vec![1]);
        assert_eq!(info.warnings.len(), 5, "{:?}", info.warnings);
    }

    #[test]
    fn live_entries_are_counted_by_name_not_read() {
        let mut gff = k2().to_gff();
        gff.root.push("LIVE1", Value::ExoString("a".into()));
        gff.root.push("LIVE3", Value::ExoString("b".into()));
        gff.root.push("LIVE4", Value::Int(1));
        assert_eq!(SaveInfo::from_gff(&gff).unwrap().live_entries, 2);
    }
}
