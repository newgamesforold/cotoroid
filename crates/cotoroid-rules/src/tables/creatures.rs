// SPDX-License-Identifier: GPL-3.0-or-later

//! `racialtypes`, `creaturesize` and the combat columns of `appearance`.

use std::collections::BTreeMap;

use crate::error::RulesError;
use crate::ids::{AppearanceId, ClassId, CreatureSizeId, RacialTypeId};
use crate::sheet::Sheet;
use crate::tables::classes::AbilityScores;

/// One row of `racialtypes`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RacialTypeRow {
    /// The row index.
    pub id: RacialTypeId,
    /// `label`.
    pub label: Option<String>,
    /// `name`: talk-table string reference.
    pub name_strref: Option<i32>,
    /// `appearance`: default appearance row.
    pub appearance: Option<AppearanceId>,
    /// `stradjust`..`conadjust` (0 when blank).
    pub ability_adjust: AbilityScores,
    /// `endurance`.
    pub endurance: Option<i32>,
    /// `playerrace`.
    pub player_race: bool,
    /// `toolsetdefaultclass`.
    pub default_class: Option<ClassId>,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

/// The `racialtypes` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct RacialTypes {
    rows: Vec<RacialTypeRow>,
}

impl RacialTypes {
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
    pub fn get(&self, id: RacialTypeId) -> Option<&RacialTypeRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &RacialTypeRow> {
        self.rows.iter()
    }
}

pub(crate) fn load_racial(sheet: &Sheet<'_>) -> Result<RacialTypes, RulesError> {
    const KNOWN: &[&str] = &[
        "label",
        "name",
        "appearance",
        "stradjust",
        "dexadjust",
        "conadjust",
        "intadjust",
        "wisadjust",
        "chaadjust",
        "endurance",
        "playerrace",
        "toolsetdefaultclass",
    ];
    sheet.need(&["label"])?;
    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = RacialTypeId::from_index(row) else {
            break;
        };
        rows.push(RacialTypeRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            name_strref: sheet.int(row, "name")?,
            appearance: sheet
                .int(row, "appearance")?
                .and_then(AppearanceId::from_cell),
            ability_adjust: AbilityScores {
                str: sheet.int_or(row, "stradjust", 0)?,
                dex: sheet.int_or(row, "dexadjust", 0)?,
                con: sheet.int_or(row, "conadjust", 0)?,
                int: sheet.int_or(row, "intadjust", 0)?,
                wis: sheet.int_or(row, "wisadjust", 0)?,
                cha: sheet.int_or(row, "chaadjust", 0)?,
            },
            endurance: sheet.int(row, "endurance")?,
            player_race: sheet.flag(row, "playerrace")?,
            default_class: sheet
                .int(row, "toolsetdefaultclass")?
                .and_then(ClassId::from_cell),
            extra: sheet.extras(row, KNOWN),
        });
    }
    Ok(RacialTypes { rows })
}

/// One row of `creaturesize`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CreatureSizeRow {
    /// The row index.
    pub id: CreatureSizeId,
    /// `label`.
    pub label: Option<String>,
    /// `acattackmod`: the size modifier to armour class and attack rolls.
    pub ac_attack_mod: Option<i32>,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

/// The `creaturesize` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct CreatureSizes {
    rows: Vec<CreatureSizeRow>,
}

impl CreatureSizes {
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
    pub fn get(&self, id: CreatureSizeId) -> Option<&CreatureSizeRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &CreatureSizeRow> {
        self.rows.iter()
    }
}

pub(crate) fn load_sizes(sheet: &Sheet<'_>) -> Result<CreatureSizes, RulesError> {
    sheet.need(&["label", "acattackmod"])?;
    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = CreatureSizeId::from_index(row) else {
            break;
        };
        rows.push(CreatureSizeRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            ac_attack_mod: sheet.int(row, "acattackmod")?,
            extra: sheet.extras(row, &["label", "acattackmod"]),
        });
    }
    Ok(CreatureSizes { rows })
}

/// One row of `appearance`, combat-relevant columns only (the other ~70
/// presentation columns are kept in `extra`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AppearanceRow {
    /// The row index.
    pub id: AppearanceId,
    /// `label`.
    pub label: Option<String>,
    /// `racialtype`: the raw value. In the owner's tables it is the same
    /// number in every row and is not a row of `racialtypes`, so no meaning is
    /// attached to it here (still open).
    pub racial_type: Option<i32>,
    /// `sizecategory`: a row of `creaturesize`.
    pub size_category: Option<CreatureSizeId>,
    /// `hitradius` in thousandths.
    pub hit_radius_x1000: Option<i32>,
    /// `perspace` in thousandths.
    pub per_space_x1000: Option<i32>,
    /// `creperspace` in thousandths.
    pub creature_per_space_x1000: Option<i32>,
    /// `prefatckdist` in thousandths.
    pub preferred_attack_distance_x1000: Option<i32>,
    /// `hitdist` in thousandths.
    pub hit_distance_x1000: Option<i32>,
    /// `abortonparry`.
    pub abort_on_parry: bool,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

impl AppearanceRow {
    /// `modeltype` presentation column from `appearance.2da` (e.g. `"B"`, `"S"`, `"L"`, `"F"`).
    #[must_use]
    pub fn model_type(&self) -> Option<&str> {
        self.extra.get("modeltype").and_then(Option::as_deref)
    }

    /// Whether this is a simple creature model (`modeltype` `"S"` or `"L"`, case-insensitive).
    #[must_use]
    pub fn is_simple_creature(&self) -> bool {
        self.model_type()
            .is_some_and(|t| t.eq_ignore_ascii_case("S") || t.eq_ignore_ascii_case("L"))
    }
}

/// The `appearance` table (combat columns).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Appearances {
    rows: Vec<AppearanceRow>,
}

impl Appearances {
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
    pub fn get(&self, id: AppearanceId) -> Option<&AppearanceRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &AppearanceRow> {
        self.rows.iter()
    }
}

pub(crate) fn load_appearance(sheet: &Sheet<'_>) -> Result<Appearances, RulesError> {
    const KNOWN: &[&str] = &[
        "label",
        "racialtype",
        "sizecategory",
        "hitradius",
        "perspace",
        "creperspace",
        "prefatckdist",
        "hitdist",
        "abortonparry",
    ];
    sheet.need(&["label"])?;
    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = AppearanceId::from_index(row) else {
            break;
        };
        rows.push(AppearanceRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            racial_type: sheet.int(row, "racialtype")?,
            size_category: sheet
                .int(row, "sizecategory")?
                .and_then(CreatureSizeId::from_cell),
            hit_radius_x1000: sheet.milli(row, "hitradius")?,
            per_space_x1000: sheet.milli(row, "perspace")?,
            creature_per_space_x1000: sheet.milli(row, "creperspace")?,
            preferred_attack_distance_x1000: sheet.milli(row, "prefatckdist")?,
            hit_distance_x1000: sheet.milli(row, "hitdist")?,
            abort_on_parry: sheet.flag(row, "abortonparry")?,
            extra: sheet.extras(row, KNOWN),
        });
    }
    Ok(Appearances { rows })
}
