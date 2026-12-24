// SPDX-License-Identifier: GPL-3.0-or-later

//! Script-relevant fields of GFF structs: event-script hooks, the flags
//! scripts read and write (`Plot`, `Min1HP`, `Locked`), and the local
//! variable table (`SWVarTable`).
//!
//! These helpers read an already parsed [`Struct`] (the root of an IFO, ARE or
//! template, or a GIT entry) and never panic. They work on the structs the
//! typed views keep ([`crate::ifo::Ifo::fields`], [`crate::are::Are::fields`],
//! [`crate::blueprint::Blueprint::fields`], [`crate::git::GitObject::fields`]),
//! so the views themselves are unchanged.
//!
//! # Hook labels per owner
//!
//! The label lists follow the reference engines at the commits in
//! `docs/UPSTREAM.md`: xoreos `src/engines/kotorbase/script/container.cpp`
//! L47-110 (one flat table), reone `include/reone/resource/parser/gff/*.h`
//! (per kind) and KotOR.js `src/enums/module/ModuleObjectScript.ts`. Where a
//! reference lists a label for a kind and another does not, the union is
//! read; reading a label that content does not use costs nothing.
//!
//! # `SWVarTable`
//!
//! A struct (KotOR.js reads a list with one struct; both are accepted)
//! holding `BitArray` (structs with a `DWORD` `Variable`, 32 booleans each:
//! bit `b` of entry `i` is boolean `32 i + b`) and `ByteArray` (structs with a `BYTE` `Variable`; entry `i` is number
//! `i`), as KotOR.js reads it (`src/module/ModuleObject.ts` L3566-3586). In
//! the 221 original saves on the owner's machine every table has 3 words
//! (96 booleans) and 8 bytes (counts only).

use crate::gff::{Struct, Value};

/// Whose hook labels to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HookOwner {
    /// `module.ifo`.
    Module,
    /// The area's `.are`.
    Area,
    /// UTC.
    Creature,
    /// UTD.
    Door,
    /// UTP.
    Placeable,
    /// UTT.
    Trigger,
    /// UTE.
    Encounter,
    /// UTM.
    Store,
    /// UTW (no hooks in any reference).
    Waypoint,
    /// UTS (no hooks in any reference).
    Sound,
}

const MODULE: &[&str] = &[
    "Mod_OnModLoad",
    "Mod_OnModStart",
    "Mod_OnClientEntr",
    "Mod_OnClientLeav",
    "Mod_OnHeartbeat",
    "Mod_OnUsrDefined",
    "Mod_OnAcquirItem",
    "Mod_OnActvtItem",
    "Mod_OnUnAqreItem",
    "Mod_OnPlrDeath",
    "Mod_OnPlrDying",
    "Mod_OnPlrLvlUp",
    "Mod_OnPlrRest",
    "Mod_OnSpawnBtnDn",
];

const AREA: &[&str] = &["OnEnter", "OnExit", "OnHeartbeat", "OnUserDefined"];

const CREATURE: &[&str] = &[
    "ScriptSpawn",
    "ScriptHeartbeat",
    "ScriptUserDefine",
    "ScriptOnNotice",
    "ScriptDeath",
    "ScriptDialogue",
    "ScriptAttacked",
    "ScriptDamaged",
    "ScriptDisturbed",
    "ScriptEndDialogu",
    "ScriptEndRound",
    "ScriptOnBlocked",
    "ScriptRested",
    "ScriptSpellAt",
];

const DOOR: &[&str] = &[
    "OnClick",
    "OnClosed",
    "OnDamaged",
    "OnDeath",
    "OnDisarm",
    "OnFailToOpen",
    "OnHeartbeat",
    "OnInvDisturbed",
    "OnLock",
    "OnMeleeAttacked",
    "OnOpen",
    "OnSpellCastAt",
    "OnTrapTriggered",
    "OnUnlock",
    "OnUserDefined",
];

const PLACEABLE: &[&str] = &[
    "OnClosed",
    "OnDamaged",
    "OnDeath",
    "OnDisarm",
    "OnEndDialogue",
    "OnFailToOpen",
    "OnHeartbeat",
    "OnInvDisturbed",
    "OnLock",
    "OnMeleeAttacked",
    "OnOpen",
    "OnSpellCastAt",
    "OnTrapTriggered",
    "OnUnlock",
    "OnUsed",
    "OnUserDefined",
];

const TRIGGER: &[&str] = &[
    "ScriptOnEnter",
    "ScriptOnExit",
    "ScriptHeartbeat",
    "ScriptUserDefine",
    "OnClick",
    "OnDisarm",
    "OnTrapTriggered",
];

const ENCOUNTER: &[&str] = &[
    "OnEntered",
    "OnExit",
    "OnExhausted",
    "OnHeartbeat",
    "OnUserDefined",
];

const STORE: &[&str] = &["OnOpenStore"];

impl HookOwner {
    /// The hook labels read for this owner, in a fixed order.
    #[must_use]
    pub fn labels(self) -> &'static [&'static str] {
        match self {
            Self::Module => MODULE,
            Self::Area => AREA,
            Self::Creature => CREATURE,
            Self::Door => DOOR,
            Self::Placeable => PLACEABLE,
            Self::Trigger => TRIGGER,
            Self::Encounter => ENCOUNTER,
            Self::Store => STORE,
            Self::Waypoint | Self::Sound => &[],
        }
    }

    /// Lowercase name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Area => "area",
            Self::Creature => "creature",
            Self::Door => "door",
            Self::Placeable => "placeable",
            Self::Trigger => "trigger",
            Self::Encounter => "encounter",
            Self::Store => "store",
            Self::Waypoint => "waypoint",
            Self::Sound => "sound",
        }
    }
}

/// One hook field with a script name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptField {
    /// The field label (one of [`HookOwner::labels`]).
    pub label: &'static str,
    /// The script resref, lowercase, non-empty.
    pub resref: String,
}

/// What [`script_fields`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptFields {
    /// Hook fields with a non-empty script, in [`HookOwner::labels`] order.
    pub fields: Vec<ScriptField>,
    /// Hook labels present with a type other than `ResRef` (ignored).
    pub mistyped: Vec<&'static str>,
}

/// The hook fields of `s` for `owner`. Empty resrefs are skipped; a hook
/// stored as a `CExoString` is accepted too (lowercased), any other type is
/// listed in [`ScriptFields::mistyped`].
#[must_use]
pub fn script_fields(s: &Struct, owner: HookOwner) -> ScriptFields {
    let mut out = ScriptFields::default();
    for &label in owner.labels() {
        match s.get(label) {
            None => {}
            Some(Value::ResRef(r)) => {
                if !r.is_empty() {
                    out.fields.push(ScriptField {
                        label,
                        resref: r.as_str().to_owned(),
                    });
                }
            }
            Some(Value::ExoString(text)) => {
                let lower = text.trim().to_ascii_lowercase();
                if !lower.is_empty() {
                    out.fields.push(ScriptField {
                        label,
                        resref: lower,
                    });
                }
            }
            Some(_) => out.mistyped.push(label),
        }
    }
    out
}

/// An integer field read as a flag (non-zero is true); `None` when absent or
/// not an integer.
#[must_use]
pub fn flag(s: &Struct, label: &str) -> Option<bool> {
    s.get_integer(label).map(|v| v != 0)
}

/// The local variables of an object, as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwVarTable {
    /// `BitArray` words, in list order (32 booleans each, bit 0 first).
    pub boolean_words: Vec<u32>,
    /// `ByteArray` values, in list order.
    pub numbers: Vec<u8>,
}

impl SwVarTable {
    /// Boolean `index` (bit `index % 32` of word `index / 32`).
    #[must_use]
    pub fn boolean(&self, index: usize) -> bool {
        self.boolean_words
            .get(index / 32)
            .is_some_and(|w| w >> (index % 32) & 1 == 1)
    }
}

/// The `SWVarTable` of `s`, when present. Entries whose `Variable` field is
/// missing or does not fit count as zero, so the positions of the others are
/// kept.
#[must_use]
pub fn sw_var_table(s: &Struct) -> Option<SwVarTable> {
    let table = match s.get("SWVarTable")? {
        Value::Struct(t) => &**t,
        Value::List(l) => l.first()?,
        _ => return None,
    };
    let read = |label: &str| -> Vec<i128> {
        table
            .get_list(label)
            .map(|l| {
                l.iter()
                    .map(|e| e.get_integer("Variable").unwrap_or(0))
                    .collect()
            })
            .unwrap_or_default()
    };
    Some(SwVarTable {
        boolean_words: read("BitArray")
            .into_iter()
            .map(|v| u32::try_from(v).unwrap_or(0))
            .collect(),
        numbers: read("ByteArray")
            .into_iter()
            .map(|v| u8::try_from(v).unwrap_or(0))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gff::ResRef;

    fn st(fields: Vec<(&str, Value)>) -> Struct {
        let mut s = Struct::new(0);
        for (l, v) in fields {
            s.push(l, v);
        }
        s
    }

    #[test]
    fn hooks_are_read_in_label_order_and_empty_ones_skipped() {
        let s = st(vec![
            ("ScriptHeartbeat", Value::ResRef(ResRef::new("HB"))),
            ("ScriptSpawn", Value::ResRef(ResRef::new("sp"))),
            ("ScriptDeath", Value::ResRef(ResRef::new(""))),
            ("ScriptDialogue", Value::ExoString(" Talk ".into())),
            ("ScriptOnNotice", Value::Int(3)),
            ("OnUsed", Value::ResRef(ResRef::new("not_a_creature_hook"))),
        ]);
        let f = script_fields(&s, HookOwner::Creature);
        let got: Vec<(&str, &str)> = f
            .fields
            .iter()
            .map(|x| (x.label, x.resref.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("ScriptSpawn", "sp"),
                ("ScriptHeartbeat", "hb"),
                ("ScriptDialogue", "talk")
            ]
        );
        assert_eq!(f.mistyped, vec!["ScriptOnNotice"]);
        assert!(script_fields(&s, HookOwner::Waypoint).fields.is_empty());
    }

    #[test]
    fn flags_and_var_table() {
        let words = |v: &[u32]| {
            Value::List(
                v.iter()
                    .map(|w| st(vec![("Variable", Value::Dword(*w))]))
                    .collect(),
            )
        };
        let bytes = |v: &[u8]| {
            Value::List(
                v.iter()
                    .map(|w| st(vec![("Variable", Value::Byte(*w))]))
                    .collect(),
            )
        };
        let s = st(vec![
            ("Plot", Value::Byte(1)),
            ("Locked", Value::Byte(0)),
            (
                "SWVarTable",
                Value::List(vec![st(vec![
                    ("BitArray", words(&[0b101, 1 << 31])),
                    ("ByteArray", bytes(&[7, 250])),
                ])]),
            ),
        ]);
        assert_eq!(flag(&s, "Plot"), Some(true));
        assert_eq!(flag(&s, "Locked"), Some(false));
        assert_eq!(flag(&s, "Min1HP"), None);
        let t = sw_var_table(&s).unwrap();
        assert!(t.boolean(0) && !t.boolean(1) && t.boolean(2) && t.boolean(63));
        assert!(!t.boolean(64) && !t.boolean(10_000));
        assert_eq!(t.numbers, vec![7, 250]);
        assert!(sw_var_table(&Struct::new(0)).is_none());
        // The form original saves use: a struct, not a list.
        let s = st(vec![(
            "SWVarTable",
            Value::Struct(Box::new(st(vec![("BitArray", words(&[0, 0, 1]))]))),
        )]);
        let t = sw_var_table(&s).unwrap();
        assert!(t.boolean(64) && !t.boolean(0));
        assert!(t.numbers.is_empty());
    }
}
