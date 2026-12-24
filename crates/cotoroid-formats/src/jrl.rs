// SPDX-License-Identifier: GPL-3.0-or-later

//! JRL: a typed view over a parsed [`Gff`] holding the quest journal.
//!
//! A journal is a list of **categories** (quests). Each category has a tag
//! (the name scripts and conversations use), a name, a priority and a list
//! of **entries**; an entry is one state of the quest, with an id, text and
//! an `End` flag that marks a state that completes the quest. KotOR I has a
//! single journal, `global.jrl`. The field inventory and the survey of the
//! real files are in `specs/formats/jrl.md`.
//!
//! The same guarantees as [`crate::dlg`] apply: nothing panics, nothing is
//! dropped (unknown or ill-typed fields stay in [`Extra`]), and nothing is
//! trusted until [`Jrl::validate`].

use std::collections::BTreeMap;
use std::fmt;

use crate::gff::{FileType, Gff, GffError, LocString, Struct, Value};
use crate::gffview::{
    AnomalyKind, Extra, as_f32, as_i32, as_list, as_loc, as_string, as_u16, as_u32, push_opt,
};

/// The GFF file-type tag of a journal.
pub const FILE_TYPE_TAG: &str = "JRL ";

/// Errors from reading a journal.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum JrlError {
    /// The bytes are not a valid GFF.
    #[error("JRL: {0}")]
    Gff(#[from] GffError),
    /// The GFF has another file-type tag.
    #[error("JRL: file type is {0:?}, not \"JRL \"")]
    WrongFileType(String),
    /// A field that must be a list of structs has another type.
    #[error("JRL: `{0}` is present but is not a list")]
    NotAList(&'static str),
}

/// One state of a quest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JrlEntry {
    /// The GFF struct id.
    pub struct_id: u32,
    /// `ID`: the number conversations and scripts use to set this state.
    pub id: Option<u32>,
    /// `End`: non-zero for a state that completes the quest.
    pub end: Option<u16>,
    /// `Text`: the journal text.
    pub text: Option<LocString>,
    /// `XP_Percentage`: share of the category's XP awarded on reaching it.
    pub xp_percentage: Option<f32>,
    /// Fields not taken above.
    pub extra: Extra,
}

impl JrlEntry {
    /// True if the `End` flag is set.
    #[must_use]
    pub fn is_end(&self) -> bool {
        self.end.is_some_and(|e| e != 0)
    }
}

/// A quest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JrlCategory {
    /// The GFF struct id.
    pub struct_id: u32,
    /// `Tag`: the quest's name for scripts and conversations.
    pub tag: Option<String>,
    /// `Name`: the displayed title.
    pub name: Option<LocString>,
    /// `Priority`: sort order in the journal.
    pub priority: Option<u32>,
    /// `PlotIndex`: plot (XP) index; `-1` none.
    pub plot_index: Option<i32>,
    /// `PlanetID`: the planet the quest is filed under; `-1` none.
    pub planet_id: Option<i32>,
    /// `Comment`: an editor comment.
    pub comment: Option<String>,
    /// `Picture`.
    pub picture: Option<u16>,
    /// `XP`: XP awarded for the quest.
    pub xp: Option<u32>,
    /// `EntryList`: the quest's states.
    pub entries: Vec<JrlEntry>,
    /// Fields not taken above.
    pub extra: Extra,
}

impl JrlCategory {
    /// The first entry with this id.
    #[must_use]
    pub fn entry(&self, id: u32) -> Option<&JrlEntry> {
        self.entries.iter().find(|e| e.id == Some(id))
    }
}

/// A parsed journal.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Jrl {
    /// The root struct's id.
    pub struct_id: u32,
    /// `Categories`.
    pub categories: Vec<JrlCategory>,
    /// Root fields not taken above.
    pub extra: Extra,
}

fn parse_entry(s: &Struct) -> JrlEntry {
    let mut e = JrlEntry {
        struct_id: s.id,
        ..JrlEntry::default()
    };
    for f in &s.fields {
        let v = &f.value;
        match f.label.as_str() {
            "ID" => e.extra.take(&mut e.id, f, as_u32(v)),
            "End" => e.extra.take(&mut e.end, f, as_u16(v)),
            "Text" => e.extra.take(&mut e.text, f, as_loc(v)),
            "XP_Percentage" => e.extra.take(&mut e.xp_percentage, f, as_f32(v)),
            _ => e.extra.keep(f),
        }
    }
    e
}

fn parse_category(s: &Struct) -> Result<JrlCategory, JrlError> {
    let mut c = JrlCategory {
        struct_id: s.id,
        ..JrlCategory::default()
    };
    let mut seen_entries = false;
    for f in &s.fields {
        let v = &f.value;
        let x = &mut c.extra;
        match f.label.as_str() {
            "Tag" => x.take(&mut c.tag, f, as_string(v)),
            "Name" => x.take(&mut c.name, f, as_loc(v)),
            "Priority" => x.take(&mut c.priority, f, as_u32(v)),
            "PlotIndex" => x.take(&mut c.plot_index, f, as_i32(v)),
            "PlanetID" => x.take(&mut c.planet_id, f, as_i32(v)),
            "Comment" => x.take(&mut c.comment, f, as_string(v)),
            "Picture" => x.take(&mut c.picture, f, as_u16(v)),
            "XP" => x.take(&mut c.xp, f, as_u32(v)),
            "EntryList" => {
                let items = as_list(v).ok_or(JrlError::NotAList("EntryList"))?;
                if seen_entries {
                    x.reject(f, AnomalyKind::Duplicate);
                } else {
                    seen_entries = true;
                    c.entries = items.iter().map(parse_entry).collect();
                }
            }
            _ => x.keep(f),
        }
    }
    Ok(c)
}

impl Jrl {
    /// Read the view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`JrlError::WrongFileType`] if the tag is not `JRL `;
    /// [`JrlError::NotAList`] if `Categories` or a category's `EntryList` is
    /// present but is not a list.
    pub fn from_gff(gff: &Gff) -> Result<Self, JrlError> {
        if gff.file_type.to_text() != FILE_TYPE_TAG {
            return Err(JrlError::WrongFileType(gff.file_type.to_text()));
        }
        let mut j = Self {
            struct_id: gff.root.id,
            ..Self::default()
        };
        let mut seen = false;
        for f in &gff.root.fields {
            if f.label == "Categories" {
                let items = as_list(&f.value).ok_or(JrlError::NotAList("Categories"))?;
                if seen {
                    j.extra.reject(f, AnomalyKind::Duplicate);
                } else {
                    seen = true;
                    j.categories = items.iter().map(parse_category).collect::<Result<_, _>>()?;
                }
            } else {
                j.extra.keep(f);
            }
        }
        Ok(j)
    }

    /// Parse a binary JRL.
    ///
    /// # Errors
    ///
    /// A [`JrlError`]; never panics.
    pub fn parse(data: &[u8]) -> Result<Self, JrlError> {
        Self::from_gff(&Gff::parse(data)?)
    }

    /// The first category whose tag equals `tag` exactly.
    #[must_use]
    pub fn category(&self, tag: &str) -> Option<&JrlCategory> {
        self.categories
            .iter()
            .find(|c| c.tag.as_deref() == Some(tag))
    }

    /// The first category whose tag equals `tag` ignoring ASCII case.
    #[must_use]
    pub fn category_ignore_case(&self, tag: &str) -> Option<&JrlCategory> {
        self.categories.iter().find(|c| {
            c.tag
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(tag))
        })
    }

    /// Write the view as a GFF in a fixed field order (extras appended). A
    /// convenience for synthetic files, not a byte-preserving writer.
    #[must_use]
    pub fn to_gff(&self) -> Gff {
        let mut root = Struct::new(self.struct_id);
        let cats = self
            .categories
            .iter()
            .map(|c| {
                let mut s = Struct::new(c.struct_id);
                push_opt(&mut s, "Name", c.name.clone().map(Value::LocString));
                push_opt(&mut s, "Tag", c.tag.clone().map(Value::ExoString));
                push_opt(&mut s, "Priority", c.priority.map(Value::Dword));
                push_opt(&mut s, "PlotIndex", c.plot_index.map(Value::Int));
                push_opt(&mut s, "PlanetID", c.planet_id.map(Value::Int));
                push_opt(&mut s, "Comment", c.comment.clone().map(Value::ExoString));
                push_opt(&mut s, "Picture", c.picture.map(Value::Word));
                push_opt(&mut s, "XP", c.xp.map(Value::Dword));
                s.push(
                    "EntryList",
                    Value::List(
                        c.entries
                            .iter()
                            .map(|e| {
                                let mut t = Struct::new(e.struct_id);
                                push_opt(&mut t, "ID", e.id.map(Value::Dword));
                                push_opt(&mut t, "End", e.end.map(Value::Word));
                                push_opt(&mut t, "Text", e.text.clone().map(Value::LocString));
                                push_opt(
                                    &mut t,
                                    "XP_Percentage",
                                    e.xp_percentage.map(Value::Float),
                                );
                                t.fields.extend(e.extra.fields.iter().cloned());
                                t
                            })
                            .collect(),
                    ),
                );
                s.fields.extend(c.extra.fields.iter().cloned());
                s
            })
            .collect();
        root.push("Categories", Value::List(cats));
        root.fields.extend(self.extra.fields.iter().cloned());
        Gff {
            file_type: FileType::from_tag(FILE_TYPE_TAG).unwrap_or(FileType(*b"JRL ")),
            root,
        }
    }

    /// Serialise as a binary JRL.
    ///
    /// # Errors
    ///
    /// The GFF writer's error.
    pub fn to_bytes(&self) -> Result<Vec<u8>, GffError> {
        self.to_gff().to_bytes()
    }
}

/// A position in a journal: indices only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JrlSite {
    /// Index into [`Jrl::categories`].
    pub category: usize,
    /// Index into the category's entries, for an entry.
    pub entry: Option<usize>,
}

impl fmt::Display for JrlSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.entry {
            Some(e) => write!(f, "category {} entry {e}", self.category),
            None => write!(f, "category {}", self.category),
        }
    }
}

/// A problem found by [`Jrl::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum JrlIssueKind {
    /// A category has no `Tag` (or an empty one).
    CategoryWithoutTag,
    /// Another category already has this tag (the site is the later one).
    DuplicateTag,
    /// An entry has no `ID`.
    EntryWithoutId,
    /// Another entry of the category already has this id (the site is the
    /// later one).
    DuplicateEntryId,
    /// No entry of the category has the `End` flag.
    NoEndEntry,
}

/// A problem with where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JrlIssue {
    /// Where.
    pub site: JrlSite,
    /// What.
    pub kind: JrlIssueKind,
}

/// The result of [`Jrl::validate`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JrlValidation {
    /// Every problem, categories in order, entries in order.
    pub issues: Vec<JrlIssue>,
    /// Categories examined.
    pub categories_checked: usize,
    /// Entries examined.
    pub entries_checked: usize,
    /// Categories with at least one end entry.
    pub categories_with_end: usize,
    /// Categories whose entry ids are all present and unique.
    pub categories_with_unique_ids: usize,
}

impl JrlValidation {
    /// Issues of one kind.
    #[must_use]
    pub fn count(&self, kind: JrlIssueKind) -> usize {
        self.issues.iter().filter(|i| i.kind == kind).count()
    }
}

impl Jrl {
    /// Check ids, tags and end entries.
    #[must_use]
    pub fn validate(&self) -> JrlValidation {
        let mut v = JrlValidation::default();
        let mut tags: BTreeMap<&str, usize> = BTreeMap::new();
        for (ci, c) in self.categories.iter().enumerate() {
            v.categories_checked += 1;
            let site = JrlSite {
                category: ci,
                entry: None,
            };
            match c.tag.as_deref().filter(|t| !t.is_empty()) {
                None => v.issues.push(JrlIssue {
                    site,
                    kind: JrlIssueKind::CategoryWithoutTag,
                }),
                Some(t) => {
                    if tags.insert(t, ci).is_some() {
                        v.issues.push(JrlIssue {
                            site,
                            kind: JrlIssueKind::DuplicateTag,
                        });
                    }
                }
            }
            let mut ids = std::collections::BTreeSet::new();
            let mut ids_ok = true;
            for (ei, e) in c.entries.iter().enumerate() {
                v.entries_checked += 1;
                let esite = JrlSite {
                    category: ci,
                    entry: Some(ei),
                };
                match e.id {
                    None => {
                        ids_ok = false;
                        v.issues.push(JrlIssue {
                            site: esite,
                            kind: JrlIssueKind::EntryWithoutId,
                        });
                    }
                    Some(id) => {
                        if !ids.insert(id) {
                            ids_ok = false;
                            v.issues.push(JrlIssue {
                                site: esite,
                                kind: JrlIssueKind::DuplicateEntryId,
                            });
                        }
                    }
                }
            }
            if ids_ok {
                v.categories_with_unique_ids += 1;
            }
            if c.entries.iter().any(JrlEntry::is_end) {
                v.categories_with_end += 1;
            } else {
                v.issues.push(JrlIssue {
                    site,
                    kind: JrlIssueKind::NoEndEntry,
                });
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u32, end: u16) -> JrlEntry {
        JrlEntry {
            id: Some(id),
            end: Some(end),
            text: Some(LocString {
                strref: Some(100 + id),
                substrings: Vec::new(),
            }),
            xp_percentage: Some(0.5),
            ..JrlEntry::default()
        }
    }

    fn category(tag: &str, entries: Vec<JrlEntry>) -> JrlCategory {
        JrlCategory {
            tag: Some(tag.into()),
            name: Some(LocString::default()),
            priority: Some(3),
            plot_index: Some(-1),
            planet_id: Some(-1),
            comment: Some(String::new()),
            entries,
            ..JrlCategory::default()
        }
    }

    fn sample() -> Jrl {
        Jrl {
            struct_id: u32::MAX,
            categories: vec![
                category("quest_a", vec![entry(10, 0), entry(20, 1)]),
                category("quest_b", vec![entry(1, 1)]),
            ],
            extra: Extra::default(),
        }
    }

    #[test]
    fn round_trips_through_gff_bytes() {
        let mut j = sample();
        j.categories[0].picture = Some(4);
        j.categories[0].xp = Some(500);
        j.categories[1]
            .extra
            .fields
            .push(crate::gff::Field::new("Mystery", Value::Byte(1)));
        let bytes = j.to_bytes().unwrap();
        let back = Jrl::parse(&bytes).unwrap();
        assert_eq!(back, j);
        assert_eq!(back.to_bytes().unwrap(), bytes);
        assert!(back.categories[1].extra.get("Mystery").is_some());
    }

    #[test]
    fn lookups() {
        let j = sample();
        assert!(j.category("quest_a").is_some());
        assert!(j.category("QUEST_A").is_none());
        assert!(j.category_ignore_case("QUEST_A").is_some());
        assert!(j.category("quest_a").unwrap().entry(20).unwrap().is_end());
        assert!(j.category("quest_a").unwrap().entry(21).is_none());
    }

    #[test]
    fn a_clean_journal_validates() {
        let v = sample().validate();
        assert!(v.issues.is_empty());
        assert_eq!(v.categories_checked, 2);
        assert_eq!(v.entries_checked, 3);
        assert_eq!(v.categories_with_end, 2);
        assert_eq!(v.categories_with_unique_ids, 2);
    }

    #[test]
    fn problems_are_found() {
        let mut j = sample();
        j.categories[0].entries.push(entry(10, 0)); // duplicate id
        j.categories[0].entries.push(JrlEntry::default()); // no id
        j.categories.push(category("quest_a", vec![entry(5, 0)])); // dup tag, no end
        j.categories.push(JrlCategory::default()); // no tag, no entries
        let v = j.validate();
        assert_eq!(v.count(JrlIssueKind::DuplicateEntryId), 1);
        assert_eq!(v.count(JrlIssueKind::EntryWithoutId), 1);
        assert_eq!(v.count(JrlIssueKind::DuplicateTag), 1);
        assert_eq!(v.count(JrlIssueKind::CategoryWithoutTag), 1);
        assert_eq!(v.count(JrlIssueKind::NoEndEntry), 2);
        assert_eq!(v.categories_with_unique_ids, 3);
        assert!(v.issues.contains(&JrlIssue {
            site: JrlSite {
                category: 0,
                entry: Some(2)
            },
            kind: JrlIssueKind::DuplicateEntryId
        }));
        assert_eq!(
            JrlSite {
                category: 0,
                entry: Some(2)
            }
            .to_string(),
            "category 0 entry 2"
        );
    }

    #[test]
    fn structural_errors_and_oddities() {
        let gff = Gff::new(FileType::from_tag("DLG ").unwrap());
        assert!(matches!(
            Jrl::from_gff(&gff),
            Err(JrlError::WrongFileType(_))
        ));
        let mut gff = Gff::new(FileType::from_tag("JRL ").unwrap());
        gff.root.push("Categories", Value::Byte(0));
        assert_eq!(Jrl::from_gff(&gff), Err(JrlError::NotAList("Categories")));

        let mut cat = Struct::new(0);
        cat.push("Tag", Value::Int(4));
        cat.push("Tag", Value::ExoString("ok".into()));
        cat.push("Tag", Value::ExoString("again".into()));
        cat.push("EntryList", Value::Byte(0));
        let mut gff = Gff::new(FileType::from_tag("JRL ").unwrap());
        gff.root.push("Categories", Value::List(vec![cat.clone()]));
        assert_eq!(Jrl::from_gff(&gff), Err(JrlError::NotAList("EntryList")));
        cat.fields.pop();
        let mut gff = Gff::new(FileType::from_tag("JRL ").unwrap());
        gff.root.push("Categories", Value::List(vec![cat]));
        gff.root.push("Other", Value::Byte(0));
        let j = Jrl::from_gff(&gff).unwrap();
        assert_eq!(j.categories[0].tag.as_deref(), Some("ok"));
        let kinds: Vec<AnomalyKind> = j.categories[0]
            .extra
            .anomalies
            .iter()
            .map(|a| a.kind)
            .collect();
        assert_eq!(kinds, vec![AnomalyKind::WrongType, AnomalyKind::Duplicate]);
        assert!(j.extra.get("Other").is_some());
    }
}

#[cfg(test)]
mod property_tests {
    use super::*;
    use crate::gffview::arbitrary;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Any tree: the view reads it or errors; validation never panics.
        #[test]
        fn random_trees_never_panic(gff in arbitrary::gff("JRL ")) {
            if let Ok(j) = Jrl::from_gff(&gff) {
                let v = j.validate();
                prop_assert_eq!(v.categories_checked, j.categories.len());
                prop_assert!(v.categories_with_end <= v.categories_checked);
                if let Ok(bytes) = j.to_bytes() {
                    prop_assert!(Jrl::parse(&bytes).is_ok());
                }
            }
        }

        /// Arbitrary bytes are an error or a view, never a panic.
        #[test]
        fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = Jrl::parse(&data);
        }

        /// Single-byte mutations of a valid file never panic.
        #[test]
        fn mutated_valid_files_never_panic(pos in 0usize..4096, byte in any::<u8>()) {
            let j = Jrl {
                categories: vec![JrlCategory {
                    tag: Some("t".into()),
                    entries: vec![JrlEntry { id: Some(1), end: Some(1), ..JrlEntry::default() }],
                    ..JrlCategory::default()
                }],
                ..Jrl::default()
            };
            let mut bytes = j.to_bytes().expect("writable");
            let at = pos % bytes.len();
            bytes[at] = byte;
            if let Ok(j) = Jrl::parse(&bytes) {
                let _ = j.validate();
            }
        }
    }
}
