// SPDX-License-Identifier: GPL-3.0-or-later

//! `classes.2da` and the per-class progression tables it names.

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::ids::ClassId;
use crate::sheet::Sheet;

/// One of the six abilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub enum Ability {
    /// Strength.
    Str,
    /// Dexterity.
    Dex,
    /// Constitution.
    Con,
    /// Intelligence.
    Int,
    /// Wisdom.
    Wis,
    /// Charisma.
    Cha,
}

impl Ability {
    /// The ability's number as scripts use it (`ABILITY_*`: strength 0 to
    /// charisma 5).
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::Str => 0,
            Self::Dex => 1,
            Self::Con => 2,
            Self::Int => 3,
            Self::Wis => 4,
            Self::Cha => 5,
        }
    }

    /// Parses the three-letter code used by the tables, ignoring ASCII case.
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        match code.trim_ascii().to_ascii_lowercase().as_str() {
            "str" => Some(Self::Str),
            "dex" => Some(Self::Dex),
            "con" => Some(Self::Con),
            "int" => Some(Self::Int),
            "wis" => Some(Self::Wis),
            "cha" => Some(Self::Cha),
            _ => None,
        }
    }
}

/// Six ability scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct AbilityScores {
    /// Strength.
    pub str: i32,
    /// Dexterity.
    pub dex: i32,
    /// Constitution.
    pub con: i32,
    /// Intelligence.
    pub int: i32,
    /// Wisdom.
    pub wis: i32,
    /// Charisma.
    pub cha: i32,
}

impl AbilityScores {
    /// The score of one ability.
    #[must_use]
    pub fn get(&self, ability: Ability) -> i32 {
        match ability {
            Ability::Str => self.str,
            Ability::Dex => self.dex,
            Ability::Con => self.con,
            Ability::Int => self.int,
            Ability::Wis => self.wis,
            Ability::Cha => self.cha,
        }
    }
}

/// One row of `classes`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ClassRow {
    /// The row index.
    pub id: ClassId,
    /// The `label` column as written.
    pub label: String,
    /// `name`: a talk-table string reference.
    pub name_strref: Option<i32>,
    /// `description`: a talk-table string reference.
    pub description_strref: Option<i32>,
    /// `icon`.
    pub icon: Option<String>,
    /// `hitdie`: sides of the hit die (always positive).
    pub hit_die: i32,
    /// `skillpointbase`.
    pub skill_point_base: i32,
    /// `attackbonustable`: the per-level BAB table (lowercase resref).
    pub attack_bonus_table: String,
    /// `savingthrowtable`: the per-level saves table (lowercase resref).
    pub saving_throw_table: String,
    /// `featstable`: the class code used by the `<code>_list|_granted|_recom`
    /// columns of `feat` (lowercase).
    pub feats_table: String,
    /// `skillstable`: the class code used by the `<code>_class|_reco` columns
    /// of `skills` (lowercase).
    pub skills_table: String,
    /// `featgain`: the class code used by the `<code>_reg|_bon` columns of
    /// `featgain` (lowercase).
    pub feat_gain: String,
    /// `spellgaintable`: the column of `classpowergain` (lowercase), if any.
    pub spell_gain_table: Option<String>,
    /// `spellknowntable` (lowercase), if any.
    pub spell_known_table: Option<String>,
    /// `armorclasscolumn`: the column of `acbonus` (lowercase), if any.
    pub armor_class_column: Option<String>,
    /// `playerclass`.
    pub player_class: bool,
    /// `spellcaster`.
    pub spellcaster: bool,
    /// `forcedie`: the Force die size, `0` when absent or blank.
    pub force_die: i32,
    /// `str`..`cha`: the class's default ability scores (0 when absent).
    pub abilities: AbilityScores,
    /// `primaryabil`.
    pub primary_ability: Option<Ability>,
    /// `alignrestrict`.
    pub align_restrict: Option<i64>,
    /// `alignrstrcttype`.
    pub align_restrict_type: Option<i64>,
    /// `constant`.
    pub constant: Option<String>,
    /// Every other column, lowercase name to cell.
    pub extra: BTreeMap<String, Option<String>>,
}

/// The `classes` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Classes {
    rows: Vec<ClassRow>,
}

impl Classes {
    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row for an id.
    #[must_use]
    pub fn get(&self, id: ClassId) -> Option<&ClassRow> {
        self.rows.get(id.index())
    }

    /// The first row whose label equals `label`, ignoring ASCII case.
    #[must_use]
    pub fn by_label(&self, label: &str) -> Option<&ClassRow> {
        self.rows
            .iter()
            .find(|r| r.label.eq_ignore_ascii_case(label))
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &ClassRow> {
        self.rows.iter()
    }
}

const KNOWN: &[&str] = &[
    "label",
    "name",
    "description",
    "icon",
    "hitdie",
    "skillpointbase",
    "attackbonustable",
    "savingthrowtable",
    "featstable",
    "skillstable",
    "featgain",
    "spellgaintable",
    "spellknowntable",
    "armorclasscolumn",
    "playerclass",
    "spellcaster",
    "forcedie",
    "str",
    "dex",
    "con",
    "int",
    "wis",
    "cha",
    "primaryabil",
    "alignrestrict",
    "alignrstrcttype",
    "constant",
];

fn req_code(sheet: &Sheet<'_>, row: usize, column: &str) -> Result<String, RulesError> {
    sheet
        .lower(row, column)
        .ok_or_else(|| RulesError::BlankCell {
            table: sheet.name.to_owned(),
            row,
            column: column.to_owned(),
        })
}

pub(crate) fn load(sheet: &Sheet<'_>) -> Result<Classes, RulesError> {
    sheet.need(&[
        "label",
        "hitdie",
        "skillpointbase",
        "attackbonustable",
        "savingthrowtable",
        "featstable",
        "skillstable",
        "featgain",
    ])?;
    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let hit_die = sheet.req_int(row, "hitdie")?;
        if hit_die <= 0 {
            return Err(RulesError::BadCell {
                table: sheet.name.to_owned(),
                row,
                column: "hitdie".to_owned(),
                value: hit_die.to_string(),
                expected: "a positive die size",
            });
        }
        let primary_ability = match sheet.text(row, "primaryabil") {
            None => None,
            Some(text) => Some(Ability::parse(text).ok_or_else(|| RulesError::BadCell {
                table: sheet.name.to_owned(),
                row,
                column: "primaryabil".to_owned(),
                value: text.to_owned(),
                expected: "an ability code",
            })?),
        };
        let Some(id) = ClassId::from_index(row) else {
            break;
        };
        rows.push(ClassRow {
            id,
            label: sheet.text(row, "label").unwrap_or_default().to_owned(),
            name_strref: sheet.int(row, "name")?,
            description_strref: sheet.int(row, "description")?,
            icon: sheet.text(row, "icon").map(str::to_owned),
            hit_die,
            skill_point_base: sheet.req_int(row, "skillpointbase")?,
            attack_bonus_table: req_code(sheet, row, "attackbonustable")?,
            saving_throw_table: req_code(sheet, row, "savingthrowtable")?,
            feats_table: req_code(sheet, row, "featstable")?,
            skills_table: req_code(sheet, row, "skillstable")?,
            feat_gain: req_code(sheet, row, "featgain")?,
            spell_gain_table: sheet.lower(row, "spellgaintable"),
            spell_known_table: sheet.lower(row, "spellknowntable"),
            armor_class_column: sheet.lower(row, "armorclasscolumn"),
            player_class: sheet.flag(row, "playerclass")?,
            spellcaster: sheet.flag(row, "spellcaster")?,
            force_die: sheet.int_or(row, "forcedie", 0)?,
            abilities: AbilityScores {
                str: sheet.int_or(row, "str", 0)?,
                dex: sheet.int_or(row, "dex", 0)?,
                con: sheet.int_or(row, "con", 0)?,
                int: sheet.int_or(row, "int", 0)?,
                wis: sheet.int_or(row, "wis", 0)?,
                cha: sheet.int_or(row, "cha", 0)?,
            },
            primary_ability,
            align_restrict: sheet.int64(row, "alignrestrict")?,
            align_restrict_type: sheet.int64(row, "alignrstrcttype")?,
            constant: sheet.text(row, "constant").map(str::to_owned),
            extra: sheet.extras(row, KNOWN),
        });
    }
    Ok(Classes { rows })
}

/// A per-level base attack bonus table (`cls_atk_*`): row `n` is level `n + 1`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct AttackBonusTable {
    /// The table's name (lowercase).
    pub name: String,
    /// `bab` per level, index 0 = level 1.
    pub bab: Vec<i32>,
    /// Unknown extra columns of each row.
    pub extra: Vec<BTreeMap<String, Option<String>>>,
}

impl AttackBonusTable {
    /// The highest level the table covers.
    #[must_use]
    pub fn max_level(&self) -> u32 {
        u32::try_from(self.bab.len()).unwrap_or(u32::MAX)
    }
}

pub(crate) fn load_attack(sheet: &Sheet<'_>) -> Result<AttackBonusTable, RulesError> {
    sheet.need(&["bab"])?;
    let mut bab = Vec::with_capacity(sheet.rows());
    let mut extra = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        bab.push(sheet.req_int(row, "bab")?);
        extra.push(sheet.extras(row, &["bab"]));
    }
    Ok(AttackBonusTable {
        name: sheet.name.to_owned(),
        bab,
        extra,
    })
}

/// The three base saving throws of one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Saves {
    /// Fortitude.
    pub fortitude: i32,
    /// Reflex.
    pub reflex: i32,
    /// Will.
    pub will: i32,
}

impl std::ops::Add for Saves {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self {
            fortitude: self.fortitude.saturating_add(rhs.fortitude),
            reflex: self.reflex.saturating_add(rhs.reflex),
            will: self.will.saturating_add(rhs.will),
        }
    }
}

/// A per-level saving throw table (`cls_st_*`). Looked up by the `level`
/// column, not by row position.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct SavingThrowTable {
    /// The table's name (lowercase).
    pub name: String,
    /// The `level` column of each row, in row order.
    pub levels: Vec<i32>,
    /// The saves of each row, in row order.
    pub saves: Vec<Saves>,
}

impl SavingThrowTable {
    /// The saves at `level` (the first row whose `level` column equals it).
    #[must_use]
    pub fn at_level(&self, level: u32) -> Option<Saves> {
        let level = i32::try_from(level).ok()?;
        let index = self.levels.iter().position(|l| *l == level)?;
        self.saves.get(index).copied()
    }

    /// The highest level in the `level` column (0 for an empty table).
    #[must_use]
    pub fn max_level(&self) -> u32 {
        self.levels
            .iter()
            .copied()
            .max()
            .and_then(|l| u32::try_from(l).ok())
            .unwrap_or(0)
    }
}

pub(crate) fn load_saves(sheet: &Sheet<'_>) -> Result<SavingThrowTable, RulesError> {
    sheet.need(&["level", "fortsave", "refsave", "willsave"])?;
    let mut levels = Vec::with_capacity(sheet.rows());
    let mut saves = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        levels.push(sheet.req_int(row, "level")?);
        saves.push(Saves {
            fortitude: sheet.req_int(row, "fortsave")?,
            reflex: sheet.req_int(row, "refsave")?,
            will: sheet.req_int(row, "willsave")?,
        });
    }
    Ok(SavingThrowTable {
        name: sheet.name.to_owned(),
        levels,
        saves,
    })
}
