// SPDX-License-Identifier: GPL-3.0-or-later

//! The few `baseitems.2da` columns the item layer reads (ADR-0025
//! decision 4; ADR-0019 decision 5: the core does not depend on
//! `cotoroid-rules`, so it reads its own small view the way it reads
//! `classes.2da`).
//!
//! | column | use |
//! |--------|-----|
//! | `label` | reports |
//! | `equipableslots` | the slots the base item can be equipped in (a bit mask, decimal or `0x` hex) |
//! | `stacking` | the largest stack (1 when blank or below 1) |
//! | `rangedweapon` | ranged against melee, for the "most damaging" routines |
//! | `numdice`, `dietoroll` | the weapon's damage dice |
//! | `critthreat`, `crithitmult` | the weapon's critical data (carried for combat) |
//! | `weapontype` | the damage type (carried for combat) |
//!
//! Unreadable cells become `None` or the default; nothing here panics.

use cotoroid_formats::twoda::TwoDa;

use super::slots;

/// The families that the weapon feats know, for lists that are cut down to
/// one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WeaponFamily {
    Lightsaber,
    Melee,
    Pistol,
    Rifle,
    Heavy,
}

impl WeaponFamily {
    /// The family of a `weaponwield`. A lightsaber has that of a sword, so it
    /// is told apart by its base item.
    #[must_use]
    pub const fn of_wield(wield: i32) -> Option<Self> {
        match wield {
            1..=3 => Some(Self::Melee),
            4 => Some(Self::Pistol),
            5 => Some(Self::Rifle),
            6 => Some(Self::Heavy),
            _ => None,
        }
    }
}

/// One row of `baseitems.2da`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BaseItemRow {
    /// `label`, lowercase.
    pub label: String,
    /// `equipableslots`: a mask of slot flags (0: not equippable).
    pub equipable_slots: u32,
    /// `stacking`: the largest stack, at least 1.
    pub max_stack: u32,
    /// `rangedweapon`.
    pub ranged: bool,
    /// `numdice` and `dietoroll` together; `None` unless both are present
    /// and positive.
    pub dice: Option<(u32, u32)>,
    /// `critthreat`.
    pub critical_threat: Option<i32>,
    /// `crithitmult`.
    pub critical_multiplier: Option<i32>,
    /// `weapontype`.
    pub weapon_type: Option<i32>,
    /// `itemclass`, lowercase.
    #[serde(default)]
    pub item_class: Option<String>,
    /// `weaponwield`.
    #[serde(default)]
    pub weapon_wield: Option<i32>,
    /// `itemtype`: the column the equipment
    /// mask reads (31 to 36 body armour classes, 39 to 41 lightsabers). Not
    /// saved: the table is read again from the profile on restore.
    #[serde(skip)]
    pub item_type: Option<i32>,
    /// `itemmultiplier` as a per-mille integer (1.0 is
    /// 1000): the factor of a base piece value. Not saved, like `item_type`.
    #[serde(skip)]
    pub cost_per_mille: Option<i32>,
    /// Who may wear or wield it ([`super::restrict::ItemRestrict`]);
    /// left out of a checkpoint while empty.
    #[serde(
        default,
        skip_serializing_if = "super::restrict::ItemRestrict::is_empty"
    )]
    pub restrict: super::restrict::ItemRestrict,
}

impl BaseItemRow {
    /// Whether the base item can be worn or wielded in `slot`.
    #[must_use]
    pub fn allows(&self, slot: u8) -> bool {
        self.equipable_slots & slots::flag(slot) != 0
    }

    /// Whether the base item can be wielded in a main-hand slot: the
    /// definition of a weapon this layer uses.
    #[must_use]
    pub fn is_weapon(&self) -> bool {
        self.allows(slots::RIGHT_WEAPON)
            || self.allows(slots::RIGHT_WEAPON_2)
            || slots::NATURAL_WEAPON_ORDER.iter().any(|s| self.allows(*s))
    }

    /// The weapon's average damage in halves of a point (`numdice *
    /// (dietoroll + 1)`), 0 without dice: the order key of the "most
    /// damaging" routines.
    #[must_use]
    pub fn damage_halves(&self) -> u64 {
        self.dice
            .map_or(0, |(n, s)| u64::from(n) * (u64::from(s) + 1))
    }
}

/// The `baseitems.2da` rows the item layer reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BaseItemTable {
    rows: Vec<BaseItemRow>,
    /// The cost tables item properties read.
    #[serde(default, skip_serializing_if = "super::restrict::PropCosts::is_empty")]
    costs: super::restrict::PropCosts,
    /// The upgrade items of `upgrade.2da`.
    #[serde(
        default,
        skip_serializing_if = "super::upgrades::UpgradeTable::is_empty"
    )]
    upgrades: super::upgrades::UpgradeTable,
    /// The name references of item properties.
    #[serde(default, skip_serializing_if = "super::propnames::PropNames::is_empty")]
    names: super::propnames::PropNames,
    /// What the subtype and parameter rows of the immunity and on-hit
    /// properties mean.
    #[serde(
        default,
        skip_serializing_if = "super::meaning::PropMeanings::is_empty"
    )]
    meanings: super::meaning::PropMeanings,
    /// (ADR-0065) The recipes of `itemcreate.2da` (KotOR II item creation).
    /// Not saved and not in the table digest: the table is read again from
    /// the profile on restore, and leaving it out keeps the digest of every
    /// earlier save (the recipes hold no state of a run).
    #[serde(skip)]
    crafting: super::crafting::CraftTables,
}

fn parse_mask(text: &str) -> Option<u32> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u32>().ok()
    }
}

impl BaseItemTable {
    /// Reads the table. Unreadable cells become the defaults above.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let cell = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != "****")
        };
        let int = |row: usize, column: &str| cell(row, column).and_then(|v| v.parse::<i32>().ok());
        let rows = (0..table.row_count())
            .map(|row| {
                let dice = match (int(row, "numdice"), int(row, "dietoroll")) {
                    (Some(n), Some(s)) if n > 0 && s > 0 => {
                        Some((n.unsigned_abs(), s.unsigned_abs()))
                    }
                    _ => None,
                };
                BaseItemRow {
                    label: cell(row, "label")
                        .map(str::to_ascii_lowercase)
                        .unwrap_or_default(),
                    equipable_slots: cell(row, "equipableslots")
                        .and_then(parse_mask)
                        .unwrap_or(0),
                    max_stack: int(row, "stacking")
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or(1)
                        .max(1),
                    ranged: int(row, "rangedweapon").is_some_and(|v| v != 0),
                    dice,
                    critical_threat: int(row, "critthreat"),
                    critical_multiplier: int(row, "crithitmult"),
                    weapon_type: int(row, "weapontype"),
                    item_class: cell(row, "itemclass").map(str::to_ascii_lowercase),
                    weapon_wield: int(row, "weaponwield"),
                    item_type: int(row, "itemtype"),
                    cost_per_mille: cell(row, "itemmultiplier")
                        .and_then(|v| v.parse::<f64>().ok())
                        .and_then(|f| {
                            (f.is_finite() && (0.0..1_000_000.0).contains(&f)).then(|| {
                                #[allow(clippy::cast_possible_truncation)]
                                let pm = (f * 1000.0).round() as i32;
                                pm
                            })
                        }),
                    restrict: super::restrict::ItemRestrict::from_row(&|c| cell(row, c)),
                }
            })
            .collect();
        Self {
            rows,
            costs: super::restrict::PropCosts::default(),
            upgrades: super::upgrades::UpgradeTable::default(),
            names: super::propnames::PropNames::default(),
            meanings: super::meaning::PropMeanings::default(),
            crafting: super::crafting::CraftTables::default(),
        }
    }

    /// Builds a table from rows (tests and tools).
    #[must_use]
    pub fn from_rows(rows: Vec<BaseItemRow>) -> Self {
        Self {
            rows,
            costs: super::restrict::PropCosts::default(),
            upgrades: super::upgrades::UpgradeTable::default(),
            names: super::propnames::PropNames::default(),
            meanings: super::meaning::PropMeanings::default(),
            crafting: super::crafting::CraftTables::default(),
        }
    }

    /// The row of a base item.
    #[must_use]
    pub fn get(&self, base_item: i32) -> Option<&BaseItemRow> {
        usize::try_from(base_item)
            .ok()
            .and_then(|i| self.rows.get(i))
    }

    /// The cost tables item properties read.
    #[must_use]
    pub const fn costs(&self) -> &super::restrict::PropCosts {
        &self.costs
    }

    /// The upgrade items.
    #[must_use]
    pub const fn upgrades(&self) -> &super::upgrades::UpgradeTable {
        &self.upgrades
    }

    /// The name references of item properties.
    #[must_use]
    pub const fn names(&self) -> &super::propnames::PropNames {
        &self.names
    }

    /// What the immunity and on-hit rows mean.
    #[must_use]
    pub const fn meanings(&self) -> &super::meaning::PropMeanings {
        &self.meanings
    }

    /// Installs the meanings (the module load, tests).
    pub fn set_meanings(&mut self, meanings: super::meaning::PropMeanings) {
        self.meanings = meanings;
    }

    /// Installs the property names (the module load, tests).
    pub fn set_names(&mut self, names: super::propnames::PropNames) {
        self.names = names;
    }

    /// (ADR-0065) The item creation recipes.
    #[must_use]
    pub const fn crafting(&self) -> &super::crafting::CraftTables {
        &self.crafting
    }

    /// (ADR-0065) Installs the item creation recipes (the module load,
    /// tests).
    pub fn set_crafting(&mut self, crafting: super::crafting::CraftTables) {
        self.crafting = crafting;
    }

    /// The first row whose `itemtype` is `item_type`.
    #[must_use]
    pub fn row_by_item_type(&self, item_type: i32) -> Option<i32> {
        self.rows
            .iter()
            .position(|r| r.item_type == Some(item_type))
            .and_then(|i| i32::try_from(i).ok())
    }

    /// The first row whose `label` is `label`, ignoring ASCII case.
    #[must_use]
    pub fn row_by_label(&self, label: &str) -> Option<i32> {
        self.rows
            .iter()
            .position(|r| r.label.eq_ignore_ascii_case(label))
            .and_then(|i| i32::try_from(i).ok())
    }

    /// Installs the upgrade items (the module load, tests).
    pub fn set_upgrades(&mut self, upgrades: super::upgrades::UpgradeTable) {
        self.upgrades = upgrades;
    }

    /// Installs the cost tables (the module load, tests).
    pub fn set_costs(&mut self, costs: super::restrict::PropCosts) {
        self.costs = costs;
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table has no rows (it was not available).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TwoDa {
        let mut t = TwoDa::new(
            [
                "label",
                "equipableslots",
                "stacking",
                "rangedweapon",
                "numdice",
                "dietoroll",
                "critthreat",
                "crithitmult",
                "weapontype",
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        );
        let row = |cells: &[&str]| {
            cells
                .iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect::<Vec<_>>()
        };
        t.push_row(row(&["Sword", "0x10", "1", "0", "1", "8", "2", "2", "3"]));
        t.push_row(row(&[
            "Blaster", "16", "****", "1", "2", "6", "1", "3", "1",
        ]));
        t.push_row(row(&[
            "Grenade", "0", "20", "0", "****", "****", "****", "****", "****",
        ]));
        t.push_row(row(&[
            "Odd", "0xZZ", "-3", "x", "0", "6", "****", "****", "****",
        ]));
        t
    }

    #[test]
    fn reads_the_columns_and_defaults_the_rest() {
        let t = BaseItemTable::from_twoda(&table());
        assert_eq!(t.len(), 4);
        let sword = t.get(0).unwrap();
        assert_eq!(sword.label, "sword");
        assert_eq!(sword.equipable_slots, 0x10);
        assert!(sword.allows(slots::RIGHT_WEAPON) && !sword.allows(slots::LEFT_WEAPON));
        assert!(sword.is_weapon());
        assert_eq!(sword.dice, Some((1, 8)));
        assert_eq!(sword.damage_halves(), 9);
        assert!(!sword.ranged);
        let blaster = t.get(1).unwrap();
        assert!(blaster.ranged);
        assert_eq!(blaster.equipable_slots, 16, "decimal mask");
        assert_eq!(blaster.max_stack, 1, "blank stacking");
        assert_eq!(blaster.damage_halves(), 14);
        let grenade = t.get(2).unwrap();
        assert_eq!(grenade.max_stack, 20);
        assert!(!grenade.is_weapon());
        assert_eq!(grenade.dice, None);
        let odd = t.get(3).unwrap();
        assert_eq!(odd.equipable_slots, 0);
        assert_eq!(odd.max_stack, 1);
        assert_eq!(odd.dice, None, "a zero die count is no dice");
        assert!(t.get(4).is_none() && t.get(-1).is_none());
    }

    #[test]
    fn an_empty_table_has_no_rows() {
        let t = BaseItemTable::default();
        assert!(t.is_empty() && t.get(0).is_none());
    }
}
