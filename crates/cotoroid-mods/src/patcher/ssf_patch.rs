// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/mods/ssf.py, LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! `[SSFList]` application.
//!
//! PyKotor rewrites the whole sound set (28 slots plus 12 padding words);
//! here the file's own layout is kept and only the named slots change, so
//! the result equals PyKotor's by value. A table shorter than 28 slots is
//! extended with "none".

use cotoroid_formats::ssf::{NAMED_SLOTS, STRREF_NONE, Ssf};

use super::PatchError;
use super::log::{ListKind, PatchLog};
use super::memory::PatcherMemory;
use super::model::SsfMods;

/// Applies one `[SSFList]` file's assignments to `data`.
///
/// # Errors
///
/// An unreadable sound set, an undefined token, or a value that does not
/// fit 32 bits.
pub fn apply_ssf(
    mods: &SsfMods,
    data: &[u8],
    memory: &mut PatcherMemory,
    log: &mut PatchLog,
) -> Result<Vec<u8>, PatchError> {
    let mut ssf = Ssf::parse(data).map_err(|e| PatchError::Parse {
        what: mods.target.saveas.clone(),
        message: e.to_string(),
    })?;
    if ssf.slots.len() < NAMED_SLOTS {
        ssf.slots.resize(NAMED_SLOTS, STRREF_NONE);
    }
    for m in &mods.modifiers {
        let v = memory.resolve_int(&m.value)?;
        // PyKotor writes with `max_neg1`: -1 becomes 0xFFFFFFFF.
        let stored = u32::try_from(v)
            .ok()
            .or_else(|| i32::try_from(v).ok().map(i32::cast_unsigned))
            .ok_or_else(|| PatchError::Apply(format!("{}: {v} does not fit a StrRef", m.name)))?;
        if let Some(slot) = ssf.slots.get_mut(m.slot) {
            *slot = stored;
        }
    }
    log.note(
        ListKind::Ssf,
        Some(&mods.target.saveas),
        format!("{} sound(s) set", mods.modifiers.len()),
    );
    ssf.to_bytes().map_err(|e| PatchError::Write {
        what: mods.target.saveas.clone(),
        message: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::model::{PatchTarget, SsfModifier, TokenValue};

    #[test]
    fn slots_are_set_from_literals_and_tokens() {
        let mut short = Ssf::new_empty();
        short.slots.truncate(10);
        let data = short.to_bytes().unwrap();
        let mods = SsfMods {
            target: PatchTarget::new("a.ssf", false, "Override"),
            modifiers: vec![
                SsfModifier {
                    slot: 0,
                    name: "Battlecry 1".into(),
                    value: TokenValue::StrRef(1),
                },
                SsfModifier {
                    slot: 15,
                    name: "Death".into(),
                    value: TokenValue::Literal(-1),
                },
                SsfModifier {
                    slot: 27,
                    name: "Poisoned".into(),
                    value: TokenValue::Literal(77),
                },
            ],
        };
        let mut memory = PatcherMemory::default();
        memory.memory_str.insert(1, 50_123);
        let mut log = PatchLog::default();
        let out = Ssf::parse(&apply_ssf(&mods, &data, &mut memory, &mut log).unwrap()).unwrap();
        assert_eq!(out.slots.len(), NAMED_SLOTS);
        assert_eq!(out.slots[0], 50_123);
        assert_eq!(out.slots[15], STRREF_NONE);
        assert_eq!(out.slots[27], 77);
        assert_eq!(out.slots[1], STRREF_NONE);

        let undefined = SsfMods {
            modifiers: vec![SsfModifier {
                slot: 0,
                name: "Battlecry 1".into(),
                value: TokenValue::StrRef(9),
            }],
            ..mods
        };
        assert!(matches!(
            apply_ssf(&undefined, &data, &mut memory, &mut log),
            Err(PatchError::UndefinedToken(_))
        ));
    }
}
