// SPDX-License-Identifier: GPL-3.0-or-later

//! `skills.2da`.

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::ids::SkillId;
use crate::sheet::Sheet;
use crate::tables::classes::Ability;

/// What a class says about one skill (`<code>_class` and `<code>_reco`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct ClassSkillEntry {
    /// `<code>_class`: whether it is a class skill (non-zero).
    pub is_class_skill: bool,
    /// `<code>_reco`: recommendation order for the level-up helper.
    pub recommended: Option<i32>,
}

/// One row of `skills`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SkillRow {
    /// The row index.
    pub id: SkillId,
    /// `label`.
    pub label: Option<String>,
    /// `name`: talk-table string reference.
    pub name_strref: Option<i32>,
    /// `description`: talk-table string reference.
    pub description_strref: Option<i32>,
    /// `icon`.
    pub icon: Option<String>,
    /// `untrained`: whether the skill can be used with zero ranks.
    pub untrained: bool,
    /// `keyability`.
    pub key_ability: Option<Ability>,
    /// `armorcheckpenalty`.
    pub armor_check_penalty: bool,
    /// `allclassescanuse`.
    pub all_classes_can_use: bool,
    /// `hostileskill`.
    pub hostile: bool,
    /// `droidcanuse`.
    pub droid_can_use: bool,
    /// `npccanuse`.
    pub npc_can_use: bool,
    /// `constant`.
    pub constant: Option<String>,
    /// Per-class columns, keyed by lowercase class code.
    pub class_entries: BTreeMap<String, ClassSkillEntry>,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

/// The `skills` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Skills {
    rows: Vec<SkillRow>,
    class_codes: Vec<String>,
}

impl Skills {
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
    pub fn get(&self, id: SkillId) -> Option<&SkillRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &SkillRow> {
        self.rows.iter()
    }

    /// Whether the table has a `<code>_class` column for `code` (lowercase).
    #[must_use]
    pub fn has_class_code(&self, code: &str) -> bool {
        self.class_codes.iter().any(|c| c == code)
    }

    /// The class codes found in the column names, ascending.
    #[must_use]
    pub fn class_codes(&self) -> &[String] {
        &self.class_codes
    }

    /// Whether `skill` is a class skill for the class code. `None` when the
    /// skill or the code does not exist.
    #[must_use]
    pub fn is_class_skill(&self, skill: SkillId, code: &str) -> Option<bool> {
        Some(self.get(skill)?.class_entries.get(code)?.is_class_skill)
    }
}

pub(crate) fn load(sheet: &Sheet<'_>) -> Result<Skills, RulesError> {
    sheet.need(&["label"])?;
    let mut codes: Vec<String> = sheet
        .table
        .columns
        .iter()
        .filter_map(|c| {
            c.to_ascii_lowercase()
                .strip_suffix("_class")
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
        })
        .collect();
    codes.sort();
    codes.dedup();

    let mut known: Vec<String> = [
        "label",
        "name",
        "description",
        "icon",
        "untrained",
        "keyability",
        "armorcheckpenalty",
        "allclassescanuse",
        "hostileskill",
        "droidcanuse",
        "npccanuse",
        "constant",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for code in &codes {
        known.push(format!("{code}_class"));
        known.push(format!("{code}_reco"));
    }
    let known_refs: Vec<&str> = known.iter().map(String::as_str).collect();

    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = SkillId::from_index(row) else {
            break;
        };
        let key_ability = match sheet.text(row, "keyability") {
            None => None,
            Some(text) => Some(Ability::parse(text).ok_or_else(|| RulesError::BadCell {
                table: sheet.name.to_owned(),
                row,
                column: "keyability".to_owned(),
                value: text.to_owned(),
                expected: "an ability code",
            })?),
        };
        let mut class_entries = BTreeMap::new();
        for code in &codes {
            class_entries.insert(
                code.clone(),
                ClassSkillEntry {
                    is_class_skill: sheet.flag(row, &format!("{code}_class"))?,
                    recommended: sheet.int(row, &format!("{code}_reco"))?,
                },
            );
        }
        rows.push(SkillRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            name_strref: sheet.int(row, "name")?,
            description_strref: sheet.int(row, "description")?,
            icon: sheet.text(row, "icon").map(str::to_owned),
            untrained: sheet.flag(row, "untrained")?,
            key_ability,
            armor_check_penalty: sheet.flag(row, "armorcheckpenalty")?,
            all_classes_can_use: sheet.flag(row, "allclassescanuse")?,
            hostile: sheet.flag(row, "hostileskill")?,
            droid_can_use: sheet.flag(row, "droidcanuse")?,
            npc_can_use: sheet.flag(row, "npccanuse")?,
            constant: sheet.text(row, "constant").map(str::to_owned),
            class_entries,
            extra: sheet.extras(row, &known_refs),
        });
    }
    Ok(Skills {
        rows,
        class_codes: codes,
    })
}
