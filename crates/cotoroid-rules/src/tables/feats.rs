// SPDX-License-Identifier: GPL-3.0-or-later

//! `feat.2da`.

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::ids::{FeatId, SkillId};
use crate::sheet::Sheet;

/// What a class says about one feat, from the `<code>_list`, `<code>_granted`
/// and `<code>_recom` columns of `feat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct ClassFeatEntry {
    /// `<code>_list`: how the class treats the feat (see the associated
    /// constants for the two values the sources agree on).
    pub list: Option<i32>,
    /// `<code>_granted`: the class level at which the feat is granted, `-1`
    /// (or blank) when it never is.
    pub granted: Option<i32>,
    /// `<code>_pc_granted` (KotOR II): the class level at which the **main
    /// character** is granted the feat, `-1` or blank when never. Left out of
    /// the serialised form (the content digest of saved worlds).
    #[serde(skip)]
    pub main_granted: Option<i32>,
    /// `<code>_recom`: recommendation order for the level-up helper.
    pub recommended: Option<i32>,
}

impl ClassFeatEntry {
    /// `list` value of a feat the class grants automatically at `granted`.
    /// Source: KotOR.js `CharGenFeats.addGrantedFeats` (single reference).
    pub const LIST_AUTO_GRANTED: i32 = 3;
    /// `list` value of a feat unavailable to the class. Source: KotOR.js
    /// `CreatureClass.isFeatAvailable` (single reference).
    pub const LIST_UNAVAILABLE: i32 = 4;

    /// Whether the class can ever have the feat (a `list` value other than
    /// [`Self::LIST_UNAVAILABLE`]; blank counts as not available).
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.list.is_some_and(|l| l != Self::LIST_UNAVAILABLE)
    }

    /// Whether the class grants the feat automatically.
    #[must_use]
    pub fn is_auto_granted(&self) -> bool {
        self.list == Some(Self::LIST_AUTO_GRANTED)
    }
}

/// One row of `feat`. Placeholder rows (blank label) have almost every field
/// empty.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FeatRow {
    /// The row index.
    pub id: FeatId,
    /// `label`.
    pub label: Option<String>,
    /// `name`: talk-table string reference.
    pub name_strref: Option<i32>,
    /// `description`: talk-table string reference.
    pub description_strref: Option<i32>,
    /// `icon`.
    pub icon: Option<String>,
    /// `mincharlevel`.
    pub min_char_level: Option<i32>,
    /// `prereqfeat1` (negative values are read as none).
    pub prereq_feat1: Option<FeatId>,
    /// `prereqfeat2`.
    pub prereq_feat2: Option<FeatId>,
    /// `successor`: the next feat in a chain.
    pub successor: Option<FeatId>,
    /// `masterfeat`.
    pub master_feat: Option<i32>,
    /// `orreqfeat0`..`orreqfeat4`.
    pub or_required_feats: Vec<FeatId>,
    /// The column number `n` of each `orreqfeat<n>` in `or_required_feats`,
    /// same length and order (blank cells are skipped).
    pub or_required_columns: Vec<u8>,
    /// `reqskill`.
    pub required_skill: Option<SkillId>,
    /// `allclassescanuse`.
    pub all_classes_can_use: bool,
    /// `constant`.
    pub constant: Option<String>,
    /// Per-class columns, keyed by lowercase class code.
    pub class_entries: BTreeMap<String, ClassFeatEntry>,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

/// The `feat` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Feats {
    rows: Vec<FeatRow>,
    class_codes: Vec<String>,
}

impl Feats {
    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row for an id.
    #[must_use]
    pub fn get(&self, id: FeatId) -> Option<&FeatRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &FeatRow> {
        self.rows.iter()
    }

    /// Whether the table has `<code>_list` columns for `code` (lowercase).
    #[must_use]
    pub fn has_class_code(&self, code: &str) -> bool {
        self.class_codes.iter().any(|c| c == code)
    }

    /// The class codes found in the column names, ascending.
    #[must_use]
    pub fn class_codes(&self) -> &[String] {
        &self.class_codes
    }
}

/// Class codes: every `X` for which the table has a column `X_list`.
fn class_codes(sheet: &Sheet<'_>) -> Vec<String> {
    let mut codes: Vec<String> = sheet
        .table
        .columns
        .iter()
        .filter_map(|c| {
            let lower = c.to_ascii_lowercase();
            lower
                .strip_suffix("_list")
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
        })
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

fn feat_ref(sheet: &Sheet<'_>, row: usize, column: &str) -> Result<Option<FeatId>, RulesError> {
    Ok(sheet.int(row, column)?.and_then(FeatId::from_cell))
}

pub(crate) fn load(sheet: &Sheet<'_>) -> Result<Feats, RulesError> {
    sheet.need(&["label"])?;
    let codes = class_codes(sheet);
    let mut known: Vec<String> = [
        "label",
        "name",
        "description",
        "icon",
        "mincharlevel",
        "prereqfeat1",
        "prereqfeat2",
        "successor",
        "masterfeat",
        "orreqfeat0",
        "orreqfeat1",
        "orreqfeat2",
        "orreqfeat3",
        "orreqfeat4",
        "reqskill",
        "allclassescanuse",
        "constant",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for code in &codes {
        for suffix in ["list", "granted", "recom"] {
            known.push(format!("{code}_{suffix}"));
        }
    }
    let known_refs: Vec<&str> = known.iter().map(String::as_str).collect();

    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = FeatId::from_index(row) else {
            break;
        };
        let mut or_required = Vec::new();
        let mut or_columns = Vec::new();
        for n in 0u8..5 {
            if let Some(f) = feat_ref(sheet, row, &format!("orreqfeat{n}"))? {
                or_required.push(f);
                or_columns.push(n);
            }
        }
        let mut class_entries = BTreeMap::new();
        for code in &codes {
            class_entries.insert(
                code.clone(),
                ClassFeatEntry {
                    list: sheet.int(row, &format!("{code}_list"))?,
                    granted: sheet.int(row, &format!("{code}_granted"))?,
                    main_granted: sheet.int(row, &format!("{code}_pc_granted")).ok().flatten(),
                    recommended: sheet.int(row, &format!("{code}_recom"))?,
                },
            );
        }
        rows.push(FeatRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            name_strref: sheet.int(row, "name")?,
            description_strref: sheet.int(row, "description")?,
            icon: sheet.text(row, "icon").map(str::to_owned),
            min_char_level: sheet.int(row, "mincharlevel")?,
            prereq_feat1: feat_ref(sheet, row, "prereqfeat1")?,
            prereq_feat2: feat_ref(sheet, row, "prereqfeat2")?,
            successor: feat_ref(sheet, row, "successor")?,
            master_feat: sheet.int(row, "masterfeat")?,
            or_required_feats: or_required,
            or_required_columns: or_columns,
            required_skill: sheet.int(row, "reqskill")?.and_then(SkillId::from_cell),
            all_classes_can_use: sheet.flag(row, "allclassescanuse")?,
            constant: sheet.text(row, "constant").map(str::to_owned),
            class_entries,
            extra: sheet.extras(row, &known_refs),
        });
    }
    Ok(Feats {
        rows,
        class_codes: codes,
    })
}
