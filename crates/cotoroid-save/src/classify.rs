// SPDX-License-Identifier: GPL-3.0-or-later

//! Classifying a save against the two content profiles.
//!
//! A save cannot prove which patch produced it, so every classification is
//! **inferred**. The method:
//!
//! 1. [`SaveEvidence::gather`] reads what the save references: the modules it
//!    visited, portrait resrefs, inventory base items, the global
//!    variable names and the player's class ids. This is the only part that
//!    does I/O.
//! 2. [`evaluate`] asks a [`ContentCatalogue`] (a profile's resources) whether
//!    each reference exists. The answer for one reference is
//!    [`Presence::Present`], [`Presence::Absent`] or [`Presence::Unknown`]
//!    (the catalogue cannot tell, for instance because the archives of the
//!    profile are not loaded). Unknown never counts against a profile.
//! 3. [`classify`] compares the two verdicts:
//!
//! | vanilla | k1cp | class |
//! |---|---|---|
//! | consistent | consistent | `either` |
//! | consistent | not | `vanilla-consistent` |
//! | not | consistent | `k1cp-consistent` |
//! | not | not | `references-unknown-content` |
//! | no evidence | any | `unclassified` |
//!
//! A profile is *consistent* when at least one reference could be checked and
//! none is absent. A folder with missing required files, or with a file that
//! failed to load, is `invalid` regardless of content.

use std::collections::BTreeSet;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType};

use crate::error::FileKind;
use crate::folder::{Completeness, OriginalSave, Part};

/// Whether a catalogue holds something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// It does.
    Present,
    /// It does not.
    Absent,
    /// The catalogue cannot tell.
    Unknown,
}

impl Presence {
    /// `Present` or `Absent` from a certain answer.
    #[must_use]
    pub const fn from_bool(b: bool) -> Self {
        if b { Self::Present } else { Self::Absent }
    }
}

/// What a content profile can be asked about.
pub trait ContentCatalogue {
    /// Whether the profile has a module called `name` (lowercase).
    fn has_module(&self, name: &str) -> Presence;
    /// Whether the profile resolves `key`.
    fn has_resource(&self, key: &ResourceKey) -> Presence;
    /// The bytes `key` resolves to (used for `globalcat.2da` and
    /// `classes.2da`); `None` if unavailable.
    fn read_resource(&self, _key: &ResourceKey) -> Option<Vec<u8>> {
        None
    }
}

impl ContentCatalogue for ResourceManager {
    fn has_module(&self, name: &str) -> Presence {
        let Ok(wanted) = ResRef::new(name) else {
            return Presence::Absent;
        };
        match self.module_names() {
            Ok(names) => Presence::from_bool(names.contains(&wanted)),
            Err(_) => Presence::Unknown,
        }
    }

    fn has_resource(&self, key: &ResourceKey) -> Presence {
        match self.lookup(key) {
            Ok(Some(_)) => Presence::Present,
            // Without the archive layers an absent answer means nothing.
            Ok(None) if self.layer(ProviderKind::Chitin).is_empty() => Presence::Unknown,
            Ok(None) => Presence::Absent,
            Err(_) => Presence::Unknown,
        }
    }

    fn read_resource(&self, key: &ResourceKey) -> Option<Vec<u8>> {
        self.resolve(key).ok().flatten().map(|r| r.bytes)
    }
}

/// What a save references.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveEvidence {
    /// Modules: `LASTMODULE` and every nested module archive's name, sorted,
    /// lowercase, distinct.
    pub modules: Vec<String>,
    /// Non-empty portrait resrefs, sorted, distinct.
    pub portraits: Vec<String>,
    /// `BaseItem` ids of the inventory items, sorted, distinct. `None` if the inventory
    /// could not be read.
    pub items: Option<Vec<i32>>,
    /// Global variable names (lowercase): booleans, numbers, locations,
    /// strings.
    pub globals: [Vec<String>; 4],
    /// Class ids of the player character, sorted, distinct.
    pub class_ids: Vec<i32>,
    /// Notes about references that could not be gathered (fixed text).
    pub notes: Vec<String>,
}

impl SaveEvidence {
    /// Read the references of `save`.
    #[must_use]
    pub fn gather(save: &OriginalSave) -> Self {
        let mut ev = Self::default();
        let mut modules = BTreeSet::new();
        let mut class_ids = BTreeSet::new();
        if let Part::Loaded(info) = &save.info {
            if !info.last_module.is_empty() {
                modules.insert(info.last_module.clone());
            }
            let set: BTreeSet<&String> = info.portraits.iter().filter(|p| !p.is_empty()).collect();
            ev.portraits = set.into_iter().cloned().collect();
        }
        if let Part::Loaded(g) = &save.globals {
            let lower = |v: &[String]| -> Vec<String> {
                v.iter().map(|n| n.to_ascii_lowercase()).collect()
            };
            ev.globals = [
                lower(g.boolean_names()),
                lower(g.number_names()),
                lower(g.location_names()),
                lower(g.string_names()),
            ];
        }
        if let Part::Loaded(sg) = &save.savegame {
            for (_, name) in sg.module_entries() {
                modules.insert(name);
            }
            match sg.inventory_base_items() {
                Ok(Some(items)) => {
                    let set: BTreeSet<i32> = items.into_iter().collect();
                    ev.items = Some(set.into_iter().collect());
                }
                Ok(None) => ev.items = Some(Vec::new()),
                Err(_) => ev.notes.push("inventory unreadable".into()),
            }
            if let Part::Loaded(info) = &save.info {
                match sg.module_summary_by_name(&info.last_module) {
                    Ok(Some(m)) => {
                        if let Some(p) = m.player {
                            class_ids.extend(p.classes.iter().map(|c| c.class));
                        }
                    }
                    Ok(None) => {}
                    Err(_) => ev.notes.push("last module unreadable".into()),
                }
            }
        }
        if let Part::Loaded(p) = &save.pifo
            && let Some(pl) = &p.player
        {
            class_ids.extend(pl.classes.iter().map(|c| c.class));
        }
        ev.modules = modules.into_iter().collect();
        ev.class_ids = class_ids.into_iter().collect();
        ev
    }
}

/// Which family of references a check covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckKind {
    /// Modules exist.
    Modules,
    /// Portrait textures exist.
    Portraits,
    /// Inventory base items are rows of `baseitems.2da`.
    Items,
    /// Global variable names are in `globalcat.2da`.
    Globals,
    /// Class ids are rows of `classes.2da`.
    Classes,
}

impl CheckKind {
    /// A short lowercase tag.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Modules => "modules",
            Self::Portraits => "portraits",
            Self::Items => "items",
            Self::Globals => "globals",
            Self::Classes => "classes",
        }
    }
}

/// The result of one check against one catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckOutcome {
    /// What was checked.
    pub kind: CheckKind,
    /// References the catalogue could answer for.
    pub checked: usize,
    /// Of those, the ones it does not have.
    pub missing: usize,
    /// References the catalogue could not answer for.
    pub unknown: usize,
}

/// The checks against one catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileVerdict {
    /// One outcome per check, in [`CheckKind`] order.
    pub outcomes: Vec<CheckOutcome>,
}

impl ProfileVerdict {
    /// `Some(true)` if something was checked and nothing is missing,
    /// `Some(false)` if something is missing, `None` if nothing could be
    /// checked.
    #[must_use]
    pub fn consistent(&self) -> Option<bool> {
        if self.outcomes.iter().any(|o| o.missing > 0) {
            Some(false)
        } else if self.outcomes.iter().any(|o| o.checked > 0) {
            Some(true)
        } else {
            None
        }
    }

    /// The checks that could answer at least one reference.
    #[must_use]
    pub fn evidence(&self) -> Vec<CheckKind> {
        self.outcomes
            .iter()
            .filter(|o| o.checked > 0)
            .map(|o| o.kind)
            .collect()
    }
}

fn key(name: &str, ty: ResourceType) -> Option<ResourceKey> {
    ResRef::new(name).ok().map(|r| ResourceKey::new(r, ty))
}

fn tally(kind: CheckKind, answers: impl IntoIterator<Item = Presence>) -> CheckOutcome {
    let mut o = CheckOutcome {
        kind,
        checked: 0,
        missing: 0,
        unknown: 0,
    };
    for a in answers {
        match a {
            Presence::Present => o.checked += 1,
            Presence::Absent => {
                o.checked += 1;
                o.missing += 1;
            }
            Presence::Unknown => o.unknown += 1,
        }
    }
    o
}

/// Whether `id` is a row of a table with `rows` rows (`None`: table unreadable).
fn row_presence(rows: Option<usize>, id: i32) -> Presence {
    match rows {
        Some(n) => Presence::from_bool(usize::try_from(id).is_ok_and(|i| i < n)),
        None => Presence::Unknown,
    }
}

fn read_2da(cat: &dyn ContentCatalogue, name: &str) -> Option<TwoDa> {
    let bytes = cat.read_resource(&key(name, ResourceType::TwoDa)?)?;
    TwoDa::parse(&bytes).ok()
}

/// Ask `catalogue` about everything in `evidence`.
#[must_use]
pub fn evaluate(evidence: &SaveEvidence, catalogue: &dyn ContentCatalogue) -> ProfileVerdict {
    let mut outcomes = Vec::new();

    outcomes.push(tally(
        CheckKind::Modules,
        evidence.modules.iter().map(|m| catalogue.has_module(m)),
    ));

    outcomes.push(tally(
        CheckKind::Portraits,
        evidence.portraits.iter().map(|p| {
            let one = |ty| key(p, ty).map_or(Presence::Absent, |k| catalogue.has_resource(&k));
            match (one(ResourceType::Tga), one(ResourceType::Tpc)) {
                (Presence::Present, _) | (_, Presence::Present) => Presence::Present,
                (Presence::Absent, Presence::Absent) => Presence::Absent,
                _ => Presence::Unknown,
            }
        }),
    ));

    let base_rows = read_2da(catalogue, "baseitems").map(|t| t.row_count());
    outcomes.push(tally(
        CheckKind::Items,
        evidence
            .items
            .iter()
            .flatten()
            .map(|&id| row_presence(base_rows, id)),
    ));

    // Globals: every save name must be a row of globalcat.2da of its type.
    let total_globals: usize = evidence.globals.iter().map(Vec::len).sum();
    let globals = match read_2da(catalogue, "globalcat") {
        Some(t) => {
            let (name_col, type_col) = (t.column_index("name"), t.column_index("type"));
            let mut known: [BTreeSet<String>; 4] = Default::default();
            if let (Some(nc), Some(tc)) = (name_col, type_col) {
                for row in 0..t.row_count() {
                    let (Some(n), Some(ty)) = (t.cell(row, nc), t.cell(row, tc)) else {
                        continue;
                    };
                    let slot = match ty.to_ascii_lowercase().as_str() {
                        "boolean" => 0,
                        "number" => 1,
                        "location" => 2,
                        "string" => 3,
                        _ => continue,
                    };
                    if let Some(set) = known.get_mut(slot) {
                        set.insert(n.to_ascii_lowercase());
                    }
                }
                tally(
                    CheckKind::Globals,
                    evidence
                        .globals
                        .iter()
                        .zip(&known)
                        .flat_map(|(names, set)| {
                            names.iter().map(|n| Presence::from_bool(set.contains(n)))
                        }),
                )
            } else {
                tally(
                    CheckKind::Globals,
                    std::iter::repeat_n(Presence::Unknown, total_globals),
                )
            }
        }
        None => tally(
            CheckKind::Globals,
            std::iter::repeat_n(Presence::Unknown, total_globals),
        ),
    };
    outcomes.push(globals);

    // Classes: ids must be rows of classes.2da.
    let rows = read_2da(catalogue, "classes").map(|t| t.row_count());
    outcomes.push(tally(
        CheckKind::Classes,
        evidence.class_ids.iter().map(|&id| row_presence(rows, id)),
    ));

    ProfileVerdict { outcomes }
}

/// The class of a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SaveClass {
    /// Consistent with the vanilla profile only.
    VanillaConsistent,
    /// Consistent with the K1CP profile only.
    K1cpConsistent,
    /// Consistent with both.
    Either,
    /// References something neither profile has (probably modded).
    ReferencesUnknownContent,
    /// Missing files or files that fail to load.
    Invalid,
    /// Not enough evidence to compare the profiles (a catalogue could not
    /// answer).
    Unclassified,
}

impl SaveClass {
    /// The stable name used in the index and in queries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VanillaConsistent => "vanilla-consistent",
            Self::K1cpConsistent => "k1cp-consistent",
            Self::Either => "either",
            Self::ReferencesUnknownContent => "references-unknown-content",
            Self::Invalid => "invalid",
            Self::Unclassified => "unclassified",
        }
    }
}

/// A classification and the evidence behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    /// The class.
    pub class: SaveClass,
    /// Always true: a save cannot prove which patch produced it.
    pub inferred: bool,
    /// For `invalid`: why (`incomplete: ...` or `unreadable: ...`).
    pub invalid_reason: Option<String>,
    /// The checks against the vanilla catalogue (empty if not evaluated).
    pub vanilla: ProfileVerdict,
    /// The checks against the K1CP catalogue (empty if not evaluated).
    pub k1cp: ProfileVerdict,
}

/// Why a save is invalid, if it is.
#[must_use]
pub fn invalid_reason(save: &OriginalSave) -> Option<String> {
    if let Completeness::Partial { missing } = &save.completeness {
        let list: Vec<&str> = missing.iter().map(|k| k.tag()).collect();
        return Some(format!("incomplete: missing {}", list.join(", ")));
    }
    let failures = save.failures();
    if failures.is_empty() {
        return None;
    }
    let list: Vec<String> = failures
        .iter()
        .map(|(k, e)| format!("{}: {}", k.tag(), e.code()))
        .collect();
    Some(format!("unreadable: {}", list.join(", ")))
}

/// Classify a save.
#[must_use]
pub fn classify(
    save: &OriginalSave,
    vanilla: &dyn ContentCatalogue,
    k1cp: &dyn ContentCatalogue,
) -> Classification {
    if let Some(reason) = invalid_reason(save) {
        return Classification {
            class: SaveClass::Invalid,
            inferred: true,
            invalid_reason: Some(reason),
            vanilla: ProfileVerdict::default(),
            k1cp: ProfileVerdict::default(),
        };
    }
    let evidence = SaveEvidence::gather(save);
    classify_evidence(&evidence, vanilla, k1cp)
}

/// Classify from gathered evidence (pure given the catalogues).
#[must_use]
pub fn classify_evidence(
    evidence: &SaveEvidence,
    vanilla: &dyn ContentCatalogue,
    k1cp: &dyn ContentCatalogue,
) -> Classification {
    let v = evaluate(evidence, vanilla);
    let k = evaluate(evidence, k1cp);
    let class = match (v.consistent(), k.consistent()) {
        (Some(true), Some(true)) => SaveClass::Either,
        (Some(true), Some(false)) => SaveClass::VanillaConsistent,
        (Some(false), Some(true)) => SaveClass::K1cpConsistent,
        (Some(false), Some(false)) => SaveClass::ReferencesUnknownContent,
        _ => SaveClass::Unclassified,
    };
    Classification {
        class,
        inferred: true,
        invalid_reason: None,
        vanilla: v,
        k1cp: k,
    }
}

/// Whether a file failure is the reason of an invalid classification (helper
/// for reports).
#[must_use]
pub fn failed_kinds(save: &OriginalSave) -> Vec<FileKind> {
    save.failures().into_iter().map(|(k, _)| k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A synthetic catalogue: explicit sets, plus an "answers" switch.
    #[derive(Default)]
    struct Fake {
        modules: BTreeSet<String>,
        resources: BTreeSet<String>,
        files: BTreeMap<String, Vec<u8>>,
        knows_absent: bool,
    }

    impl ContentCatalogue for Fake {
        fn has_module(&self, name: &str) -> Presence {
            Presence::from_bool(self.modules.contains(name))
        }
        fn has_resource(&self, key: &ResourceKey) -> Presence {
            if self.resources.contains(&key.to_string()) {
                Presence::Present
            } else if self.knows_absent {
                Presence::Absent
            } else {
                Presence::Unknown
            }
        }
        fn read_resource(&self, key: &ResourceKey) -> Option<Vec<u8>> {
            self.files.get(&key.to_string()).cloned()
        }
    }

    fn evidence() -> SaveEvidence {
        SaveEvidence {
            modules: vec!["m_a".into(), "m_b".into()],
            portraits: vec!["po_x".into()],
            items: Some(vec![0, 1]),
            globals: [vec!["gb".into()], vec!["gn".into()], vec![], vec![]],
            class_ids: vec![0, 2],
            notes: vec![],
        }
    }

    fn cat(mods: &[&str], res: &[&str]) -> Fake {
        Fake {
            modules: mods.iter().map(|s| (*s).into()).collect(),
            resources: res.iter().map(|s| (*s).into()).collect(),
            knows_absent: true,
            ..Fake::default()
        }
    }

    #[test]
    fn four_way_table() {
        let ev = evidence();
        let both = cat(&["m_a", "m_b"], &["po_x.tga", "it_1.uti"]);
        let only_a = cat(&["m_a"], &["po_x.tga", "it_1.uti"]);
        let c = |v: &Fake, k: &Fake| classify_evidence(&ev, v, k).class;
        assert_eq!(c(&both, &both), SaveClass::Either);
        assert_eq!(c(&both, &only_a), SaveClass::VanillaConsistent);
        assert_eq!(c(&only_a, &both), SaveClass::K1cpConsistent);
        assert_eq!(c(&only_a, &only_a), SaveClass::ReferencesUnknownContent);
        let r = classify_evidence(&ev, &both, &both);
        assert!(r.inferred);
        assert!(r.invalid_reason.is_none());
        assert_eq!(r.vanilla.consistent(), Some(true));
    }

    #[test]
    fn unknown_never_counts_against_a_profile() {
        let ev = evidence();
        // Modules only: this catalogue cannot answer resource questions.
        let mut modules_only = cat(&["m_a", "m_b"], &[]);
        modules_only.knows_absent = false;
        let r = classify_evidence(&ev, &modules_only, &modules_only);
        assert_eq!(r.class, SaveClass::Either);
        assert_eq!(r.vanilla.evidence(), vec![CheckKind::Modules]);
        let o = r.vanilla.outcomes[1];
        assert_eq!((o.kind, o.checked, o.unknown), (CheckKind::Portraits, 0, 1));
        // A catalogue that can answer nothing gives no class.
        struct Blind;
        impl ContentCatalogue for Blind {
            fn has_module(&self, _: &str) -> Presence {
                Presence::Unknown
            }
            fn has_resource(&self, _: &ResourceKey) -> Presence {
                Presence::Unknown
            }
        }
        assert_eq!(
            classify_evidence(&ev, &Blind, &Blind).class,
            SaveClass::Unclassified
        );
        assert_eq!(
            classify_evidence(&ev, &Blind, &modules_only).class,
            SaveClass::Unclassified
        );
    }

    #[test]
    fn portraits_accept_tga_or_tpc() {
        let ev = SaveEvidence {
            portraits: vec!["po_x".into()],
            ..SaveEvidence::default()
        };
        let tpc = cat(&[], &["po_x.tpc"]);
        let none = cat(&[], &[]);
        assert_eq!(evaluate(&ev, &tpc).consistent(), Some(true));
        assert_eq!(evaluate(&ev, &none).consistent(), Some(false));
    }

    fn twoda(cols: &[&str], rows: &[&[&str]]) -> Vec<u8> {
        let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
        for r in rows {
            t.push_row(r.iter().map(|c| Some((*c).to_owned())).collect());
        }
        t.to_binary().unwrap()
    }

    #[test]
    fn globals_and_classes_come_from_2das() {
        let ev = evidence();
        let mut c = cat(&["m_a", "m_b"], &["po_x.tga", "it_1.uti"]);
        c.files.insert(
            "globalcat.2da".into(),
            twoda(
                &["Name", "Type"],
                &[&["GB", "Boolean"], &["Gn", "Number"], &["Other", "String"]],
            ),
        );
        c.files.insert(
            "classes.2da".into(),
            twoda(&["label"], &[&["a"], &["b"], &["c"]]),
        );
        let v = evaluate(&ev, &c);
        assert_eq!(v.consistent(), Some(true));
        let by = |k| v.outcomes.iter().find(|o| o.kind == k).copied().unwrap();
        assert_eq!(by(CheckKind::Globals).checked, 2);
        assert_eq!(by(CheckKind::Classes).checked, 2);

        // A name of the wrong type, and a class id past the table, are missing.
        let mut ev2 = ev.clone();
        ev2.globals[1].push("gb".into()); // "gb" is a boolean, not a number
        ev2.class_ids.push(3);
        let v = evaluate(&ev2, &c);
        let by = |k| v.outcomes.iter().find(|o| o.kind == k).copied().unwrap();
        assert_eq!(by(CheckKind::Globals).missing, 1);
        assert_eq!(by(CheckKind::Classes).missing, 1);
        assert_eq!(v.consistent(), Some(false));

        // No 2DA: unknown, not missing.
        let plain = cat(&["m_a", "m_b"], &["po_x.tga", "it_1.uti"]);
        let v = evaluate(&ev, &plain);
        let by = |k| v.outcomes.iter().find(|o| o.kind == k).copied().unwrap();
        assert_eq!(
            (
                by(CheckKind::Globals).unknown,
                by(CheckKind::Globals).missing
            ),
            (2, 0)
        );
        assert_eq!(v.consistent(), Some(true));
    }

    #[test]
    fn resource_manager_is_a_catalogue() {
        use cotoroid_resources::{MemoryProvider, ProviderKind, SharedProvider};
        use std::sync::Arc;
        let build = |kind: ProviderKind| {
            let p: SharedProvider = Arc::new(
                MemoryProvider::new("test", kind)
                    .with("po_x.tga", vec![1])
                    .unwrap()
                    .with("classes.2da", twoda(&["label"], &[&["a"], &["b"]]))
                    .unwrap(),
            );
            let mut layers = BTreeMap::new();
            layers.insert(kind, vec![p]);
            ResourceManager::from_layers(layers).unwrap()
        };
        let k = |s: &str| ResourceKey::parse(s).unwrap();
        // With a chitin layer an absent key is Absent; without one, Unknown.
        let with_chitin = build(ProviderKind::Chitin);
        assert_eq!(with_chitin.has_resource(&k("po_x.tga")), Presence::Present);
        assert_eq!(with_chitin.has_resource(&k("nope.tga")), Presence::Absent);
        let without = build(ProviderKind::Override);
        assert_eq!(without.has_resource(&k("po_x.tga")), Presence::Present);
        assert_eq!(without.has_resource(&k("nope.tga")), Presence::Unknown);
        // No profile source: module names cannot be listed.
        assert_eq!(with_chitin.has_module("any"), Presence::Unknown);
        // 2DAs are readable through the catalogue.
        let ev = SaveEvidence {
            class_ids: vec![1, 2],
            ..SaveEvidence::default()
        };
        let v = evaluate(&ev, &with_chitin);
        let o = v
            .outcomes
            .iter()
            .find(|o| o.kind == CheckKind::Classes)
            .unwrap();
        assert_eq!((o.checked, o.missing), (2, 1));
    }

    #[test]
    fn class_names_round_trip_through_as_str() {
        let all = [
            SaveClass::VanillaConsistent,
            SaveClass::K1cpConsistent,
            SaveClass::Either,
            SaveClass::ReferencesUnknownContent,
            SaveClass::Invalid,
            SaveClass::Unclassified,
        ];
        let names: BTreeSet<&str> = all.iter().map(|c| c.as_str()).collect();
        assert_eq!(names.len(), 6);
        assert!(names.contains("references-unknown-content"));
    }
}
