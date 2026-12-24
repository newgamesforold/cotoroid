// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/mods/tlk.py (ModifyTLK,
// ModificationsTLK) and resource/formats/tlk/tlk_data.py (TLK.add,
// TLK.replace), LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! `[TLKList]` application: appends (storing `StrRef#` tokens) and
//! replacements, applied to whatever `dialog.tlk` is current.
//!
//! PyKotor rewrites every entry of the table with all three flag bits set
//! and the sound length zeroed. Here untouched entries keep their stored
//! fields; appended and replaced entries are written as PyKotor writes them
//! (flags `TEXT | SOUND | SOUND_LENGTH`, length 0, variances 0). Texts and
//! sounds are therefore equal to PyKotor's by value.

use std::collections::BTreeMap;

use cotoroid_formats::text::encode_char;
use cotoroid_formats::tlk::{Tlk, TlkRecord};

use super::PatchError;
use super::log::{ListKind, PatchLog};
use super::memory::PatcherMemory;
use super::model::TlkMods;

/// The flag bits PyKotor writes on every entry.
pub const PYKOTOR_TLK_FLAGS: u32 = 0x7;

/// Encodes text as Windows-1252, `?` for characters it lacks (PyKotor
/// writes with `errors="replace"`).
fn encode_lossy(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| encode_char(c).unwrap_or(b'?'))
        .collect()
}

fn sound_field(sound: &[u8]) -> Result<[u8; 16], PatchError> {
    if sound.len() > 16 {
        return Err(PatchError::Apply(format!(
            "sound resref `{}` is longer than 16 characters",
            String::from_utf8_lossy(sound)
        )));
    }
    let mut out = [0u8; 16];
    out[..sound.len()].copy_from_slice(sound);
    Ok(out)
}

/// The stored sound resref without its NUL padding.
fn sound_of(record: &TlkRecord) -> Vec<u8> {
    let end = record
        .sound_resref
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(16);
    record.sound_resref[..end].to_vec()
}

fn record(text: Vec<u8>, sound: &[u8]) -> Result<TlkRecord, PatchError> {
    Ok(TlkRecord {
        flags: PYKOTOR_TLK_FLAGS,
        sound_resref: sound_field(sound)?,
        volume_variance: 0,
        pitch_variance: 0,
        sound_length_bits: 0,
        text,
    })
}

/// Applies the `[TLKList]` modifiers to `data` (the current `dialog.tlk`).
///
/// `load_source` returns the bytes of a source talk table named relative to
/// the ini's folder (`append.tlk`, an `AppendFile` table, ...).
///
/// # Errors
///
/// An unreadable `dialog.tlk` or source table, a replacement of an entry
/// that does not exist (PyKotor's `IndexError`, which leaves the file
/// unwritten), or a table too large to write.
pub fn apply_tlk(
    mods: &TlkMods,
    data: &[u8],
    load_source: &mut dyn FnMut(&str) -> Result<Vec<u8>, PatchError>,
    memory: &mut PatcherMemory,
    log: &mut PatchLog,
) -> Result<Vec<u8>, PatchError> {
    let mut dialog = Tlk::parse(data).map_err(|e| PatchError::Parse {
        what: mods.target.saveas.clone(),
        message: e.to_string(),
    })?;
    let mut sources: BTreeMap<String, Tlk> = BTreeMap::new();
    let (mut appended, mut replaced) = (0usize, 0usize);
    for m in &mods.modifiers {
        let mut text = encode_lossy(&m.text);
        let mut sound = m.sound.as_bytes().to_vec();
        if let Some(src) = &m.source_tlk {
            if !sources.contains_key(src) {
                let bytes = load_source(src)?;
                let parsed = Tlk::parse(&bytes).map_err(|e| PatchError::Parse {
                    what: src.clone(),
                    message: e.to_string(),
                })?;
                sources.insert(src.clone(), parsed);
            }
            if let Some(entry) = sources.get(src).and_then(|t| t.get(m.mod_index)) {
                if text.is_empty() {
                    text.clone_from(&entry.text);
                }
                if sound.is_empty() {
                    sound = sound_of(entry);
                }
            }
        }
        if m.is_replacement {
            let index = usize::try_from(m.token_id).unwrap_or(usize::MAX);
            let Some(old) = dialog.entries.get(index) else {
                return Err(PatchError::Apply(format!(
                    "cannot replace nonexistent stringref in dialog.tlk: {}",
                    m.token_id
                )));
            };
            let new_text = if text.is_empty() {
                old.text.clone()
            } else {
                text
            };
            let new_sound = if sound.is_empty() {
                sound_of(old)
            } else {
                sound
            };
            dialog.entries[index] = record(new_text, &new_sound)?;
            replaced += 1;
        } else {
            let strref = dialog.push(record(text, &sound)?);
            memory.memory_str.insert(m.token_id, strref);
            appended += 1;
        }
    }
    log.note(
        ListKind::Tlk,
        Some(&mods.target.saveas),
        format!("{appended} string(s) appended, {replaced} replaced"),
    );
    dialog.to_bytes().map_err(|e| PatchError::Write {
        what: mods.target.saveas.clone(),
        message: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::model::{PatchTarget, TlkModifier};

    fn tlk(texts: &[&str]) -> Vec<u8> {
        let mut t = Tlk::new(0);
        for s in texts {
            t.push(TlkRecord::with_text(s).unwrap());
        }
        t.to_bytes().unwrap()
    }

    fn modifier(token_id: u32, mod_index: u32, replace: bool, src: Option<&str>) -> TlkModifier {
        TlkModifier {
            token_id,
            mod_index,
            is_replacement: replace,
            source_tlk: src.map(str::to_owned),
            text: String::new(),
            sound: String::new(),
        }
    }

    #[test]
    fn appends_store_tokens_and_replacements_keep_what_is_not_given() {
        let dialog = tlk(&["zero", "one"]);
        let append = {
            let mut t = Tlk::new(0);
            t.push(TlkRecord::with_text("new a").unwrap());
            t.push(
                TlkRecord::with_text("new b")
                    .unwrap()
                    .with_sound(cotoroid_formats::resref::ResRef16::new("vo_b").unwrap()),
            );
            t.to_bytes().unwrap()
        };
        let mut inline = modifier(0, 0, true, None);
        inline.sound = "vo_zero".into();
        let mods = TlkMods {
            target: PatchTarget::new("append.tlk", false, "."),
            sourcefile_f: "appendf.tlk".into(),
            modifiers: vec![
                modifier(10, 1, false, Some("append.tlk")),
                modifier(11, 0, false, Some("append.tlk")),
                modifier(1, 1, true, Some("append.tlk")),
                inline,
            ],
        };
        let mut memory = PatcherMemory::default();
        let mut log = PatchLog::default();
        let mut load = |name: &str| {
            assert_eq!(name, "append.tlk");
            Ok(append.clone())
        };
        let out = apply_tlk(&mods, &dialog, &mut load, &mut memory, &mut log).unwrap();
        let out = Tlk::parse(&out).unwrap();
        assert_eq!(out.entries.len(), 4);
        assert_eq!(memory.memory_str.get(&10), Some(&2));
        assert_eq!(memory.memory_str.get(&11), Some(&3));
        assert_eq!(out.entries[2].text, b"new b");
        assert_eq!(sound_of(&out.entries[2]), b"vo_b");
        assert_eq!(out.entries[2].flags, PYKOTOR_TLK_FLAGS);
        assert_eq!(out.entries[1].text, b"new b");
        // The inline sound replacement keeps the old text.
        assert_eq!(out.entries[0].text, b"zero");
        assert_eq!(sound_of(&out.entries[0]), b"vo_zero");
    }

    #[test]
    fn replacing_past_the_end_fails() {
        let mods = TlkMods {
            target: PatchTarget::new("append.tlk", false, "."),
            sourcefile_f: "appendf.tlk".into(),
            modifiers: vec![TlkModifier {
                text: "x".into(),
                ..modifier(5, 5, true, None)
            }],
        };
        let mut load = |_: &str| -> Result<Vec<u8>, PatchError> { unreachable!() };
        let err = apply_tlk(
            &mods,
            &tlk(&["a"]),
            &mut load,
            &mut PatcherMemory::default(),
            &mut PatchLog::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("nonexistent"), "{err}");
    }
}
