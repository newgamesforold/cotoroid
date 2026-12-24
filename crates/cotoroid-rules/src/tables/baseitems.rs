// SPDX-License-Identifier: GPL-3.0-or-later

//! `baseitems.2da`: weapon and armour base properties.

use std::collections::BTreeMap;

use crate::dice::DiceSpec;
use crate::error::RulesError;
use crate::ids::{BaseItemId, FeatId};
use crate::sheet::Sheet;

macro_rules! raw_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $value:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
            /// A value this version does not name; the raw number is kept.
            Unknown(i32),
        }

        impl $name {
            /// Maps a cell value to the enum.
            #[must_use]
            pub fn from_raw(value: i32) -> Self {
                match value {
                    $($value => Self::$variant,)+
                    other => Self::Unknown(other),
                }
            }

            /// The cell value.
            #[must_use]
            pub fn raw(self) -> i32 {
                match self {
                    $(Self::$variant => $value,)+
                    Self::Unknown(other) => other,
                }
            }
        }
    };
}

raw_enum!(
    /// The `weapontype` column (damage type of the weapon). Source: KotOR.js
    /// `WeaponType`.
    WeaponType {
        /// 1
        Piercing = 1,
        /// 2
        Bludgeoning = 2,
        /// 3
        Slashing = 3,
        /// 4
        SlashingAndPiercing = 4,
        /// 5
        PierceAndBludgeoning = 5,
    }
);

raw_enum!(
    /// The `weaponsize` column. Source: KotOR.js `WeaponSize`.
    WeaponSize {
        /// 1
        Tiny = 1,
        /// 2
        Small = 2,
        /// 3
        Medium = 3,
        /// 4
        Large = 4,
        /// 5
        Huge = 5,
    }
);

raw_enum!(
    /// The `weaponwield` column. Source: KotOR.js `WeaponWield`.
    WeaponWield {
        /// 1
        StunBaton = 1,
        /// 2
        OneHandedSword = 2,
        /// 3
        TwoHandedSword = 3,
        /// 4
        BlasterPistol = 4,
        /// 5
        BlasterRifle = 5,
        /// 6
        BlasterHeavy = 6,
    }
);

/// One row of `baseitems`. Unused rows have a blank label and almost every
/// field empty.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BaseItemRow {
    /// The row index.
    pub id: BaseItemId,
    /// `label`.
    pub label: Option<String>,
    /// `name`: talk-table string reference.
    pub name_strref: Option<i32>,
    /// `equipableslots`: slot bit mask (usually written in hex).
    pub equipable_slots: Option<i64>,
    /// `itemclass`.
    pub item_class: Option<String>,
    /// `weapontype`.
    pub weapon_type: Option<WeaponType>,
    /// `weaponsize`.
    pub weapon_size: Option<WeaponSize>,
    /// `weaponwield`.
    pub weapon_wield: Option<WeaponWield>,
    /// `damageflags`.
    pub damage_flags: Option<i64>,
    /// `rangedweapon`.
    pub ranged: bool,
    /// `numdice` and `dietoroll` together; `None` unless both are present.
    pub damage: Option<DiceSpec>,
    /// `critthreat`: how many natural d20 values threaten a critical (1 = only
    /// a natural 20).
    pub critical_threat: Option<i32>,
    /// `crithitmult`: damage multiplier on a critical hit.
    pub critical_multiplier: Option<i32>,
    /// `maxattackrange` in thousandths of the table's unit.
    pub max_attack_range_x1000: Option<i32>,
    /// `prefattackdist` in thousandths of the table's unit.
    pub preferred_attack_distance_x1000: Option<i32>,
    /// `minrange` in thousandths.
    pub min_range_x1000: Option<i32>,
    /// `maxrange` in thousandths.
    pub max_range_x1000: Option<i32>,
    /// `ammunitiontype`.
    pub ammunition_type: Option<i32>,
    /// `reqfeat0`..`reqfeat4`: feats needed to use the item without penalty
    /// (the proficiency feats), in column order. Negative cells are read as
    /// none.
    pub required_feats: Vec<FeatId>,
    /// The column number `n` of each `reqfeat<n>` in `required_feats`, same
    /// length and order (blank cells are skipped, so positions differ).
    pub required_feat_columns: Vec<u8>,
    /// `focfeat`: the weapon focus feat.
    pub focus_feat: Option<FeatId>,
    /// `specfeat`: the weapon specialisation feat.
    pub specialization_feat: Option<FeatId>,
    /// `baseac`.
    pub base_ac: Option<i32>,
    /// `dexbonus`: the Dexterity bonus cap for armour (`-1` = none given).
    pub dex_bonus: Option<i32>,
    /// `itemtype`.
    pub item_type: Option<i32>,
    /// `droidorhuman`.
    pub droid_or_human: Option<i32>,
    /// Every other column.
    pub extra: BTreeMap<String, Option<String>>,
}

impl BaseItemRow {
    /// The natural d20 values that threaten a critical, as `(lowest, 20)`.
    /// A `critthreat` of 1 gives `(20, 20)`, 2 gives `(19, 20)`. `None` when
    /// the item has no critical data. Counts above 20 clamp to `(1, 20)`.
    /// Source: KotOR.js `ModuleItem.getCriticalThreatRangeMin`; reone
    /// `determineAttackResult` and KotOR.js `isCritical` agree (see `specs/rules-data.md`).
    #[must_use]
    pub fn critical_threat_range(&self) -> Option<(i32, i32)> {
        let n = self.critical_threat?.clamp(1, 20);
        Some((21 - n, 20))
    }

    /// The Dexterity bonus cap of armour: `dexbonus` when it gives one. A
    /// negative cell (`-1`, as clothing has) gives none, so it is no cap.
    pub fn dex_cap(&self) -> Option<i32> {
        self.dex_bonus.filter(|&c| c >= 0)
    }
}

/// The `baseitems` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct BaseItems {
    rows: Vec<BaseItemRow>,
}

impl BaseItems {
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
    pub fn get(&self, id: BaseItemId) -> Option<&BaseItemRow> {
        self.rows.get(id.index())
    }

    /// All rows in table order.
    pub fn iter(&self) -> impl Iterator<Item = &BaseItemRow> {
        self.rows.iter()
    }
}

const KNOWN: &[&str] = &[
    "label",
    "name",
    "equipableslots",
    "itemclass",
    "weapontype",
    "weaponsize",
    "weaponwield",
    "damageflags",
    "rangedweapon",
    "numdice",
    "dietoroll",
    "critthreat",
    "crithitmult",
    "maxattackrange",
    "prefattackdist",
    "minrange",
    "maxrange",
    "ammunitiontype",
    "reqfeat0",
    "reqfeat1",
    "reqfeat2",
    "reqfeat3",
    "reqfeat4",
    "focfeat",
    "specfeat",
    "baseac",
    "dexbonus",
    "itemtype",
    "droidorhuman",
];

pub(crate) fn load(sheet: &Sheet<'_>) -> Result<BaseItems, RulesError> {
    sheet.need(&["label"])?;
    let mut rows = Vec::with_capacity(sheet.rows());
    for row in 0..sheet.rows() {
        let Some(id) = BaseItemId::from_index(row) else {
            break;
        };
        let numdice = sheet.int(row, "numdice")?;
        let sides = sheet.int(row, "dietoroll")?;
        let damage = match (numdice, sides) {
            (Some(count), Some(sides)) => {
                if count < 0 || sides <= 0 {
                    let (column, value) = if sides <= 0 {
                        ("dietoroll", sides)
                    } else {
                        ("numdice", count)
                    };
                    return Err(RulesError::BadCell {
                        table: sheet.name.to_owned(),
                        row,
                        column: column.to_owned(),
                        value: value.to_string(),
                        expected: "a positive die size with a non-negative dice count",
                    });
                }
                Some(DiceSpec {
                    count: count.unsigned_abs(),
                    sides: sides.unsigned_abs(),
                    bonus: 0,
                })
            }
            _ => None,
        };
        let mut required = Vec::new();
        let mut required_columns = Vec::new();
        for n in 0u8..5 {
            if let Some(f) = sheet
                .int(row, &format!("reqfeat{n}"))?
                .and_then(FeatId::from_cell)
            {
                required.push(f);
                required_columns.push(n);
            }
        }
        rows.push(BaseItemRow {
            id,
            label: sheet.text(row, "label").map(str::to_owned),
            name_strref: sheet.int(row, "name")?,
            equipable_slots: sheet.int64(row, "equipableslots")?,
            item_class: sheet.text(row, "itemclass").map(str::to_owned),
            weapon_type: sheet.int(row, "weapontype")?.map(WeaponType::from_raw),
            weapon_size: sheet.int(row, "weaponsize")?.map(WeaponSize::from_raw),
            weapon_wield: sheet.int(row, "weaponwield")?.map(WeaponWield::from_raw),
            damage_flags: sheet.int64(row, "damageflags")?,
            ranged: sheet.flag(row, "rangedweapon")?,
            damage,
            critical_threat: sheet.int(row, "critthreat")?,
            critical_multiplier: sheet.int(row, "crithitmult")?,
            max_attack_range_x1000: sheet.milli(row, "maxattackrange")?,
            preferred_attack_distance_x1000: sheet.milli(row, "prefattackdist")?,
            min_range_x1000: sheet.milli(row, "minrange")?,
            max_range_x1000: sheet.milli(row, "maxrange")?,
            ammunition_type: sheet.int(row, "ammunitiontype")?,
            required_feats: required,
            required_feat_columns: required_columns,
            focus_feat: sheet.int(row, "focfeat")?.and_then(FeatId::from_cell),
            specialization_feat: sheet.int(row, "specfeat")?.and_then(FeatId::from_cell),
            base_ac: sheet.int(row, "baseac")?,
            dex_bonus: sheet.int(row, "dexbonus")?,
            item_type: sheet.int(row, "itemtype")?,
            droid_or_human: sheet.int(row, "droidorhuman")?,
            extra: sheet.extras(row, KNOWN),
        });
    }
    Ok(BaseItems { rows })
}
