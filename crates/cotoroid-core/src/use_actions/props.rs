// SPDX-License-Identifier: GPL-3.0-or-later

//! The item properties the player actions read (ADR-0030 decision 1).
//!
//! A UTI's `PropertiesList` was only counted until now (ADR-0025 decision
//! 2). The entries are decoded here into [`ItemProp`]: the property id, its
//! subtype, the uses per day and the upgrade the property needs. Nothing but
//! the **activation** property is acted on (the id the registry names
//! `ITEM_PROPERTY_ACTIVATE_ITEM`, subtype a row of `spells.2da`); every other
//! property stays counted and inert, as before.
//!
//! The fields follow the UTI property struct (reone `Item::loadUTI`,
//! KotOR.js `ItemProperty`): `PropertyName`, `Subtype`, `UsesPerDay`,
//! `UpgradeType`. An absent field is `None`; an `UpgradeType` of 255 (the
//! byte for -1) or absent means the property needs no upgrade.

use cotoroid_formats::gff::Struct;
use serde::{Deserialize, Serialize};

/// At most this many properties are decoded per item (a hostile save could
/// carry thousands).
pub const MAX_PROPERTIES: usize = 64;

/// One decoded item property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ItemProp {
    /// `PropertyName`: a row of `itempropdef.2da`.
    pub name: i32,
    /// `Subtype`: for the activation property, a row of `spells.2da`.
    pub subtype: i32,
    /// `UsesPerDay` (255, 0 and absent: none): the uses left of a property
    /// whose cost row counts uses. A limit of 1 to 254 on
    /// any other row is not modelled and counted.
    pub uses_per_day: Option<i32>,
    /// The upgrade the property needs (`None`: none).
    pub upgrade: Option<i32>,
    /// `CostTable`: a row of `iprp_costtable.2da`; `None` when
    /// absent or 255. Left out of a checkpoint when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_table: Option<i32>,
    /// `CostValue`: a row of the cost table; `None` when absent
    /// or 255.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_value: Option<i32>,
    /// `Param1`: a row of `iprp_paramtable.2da`; `None` when
    /// absent or 255.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param1: Option<i32>,
    /// `Param1Value`: a row of the table `Param1` names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param1_value: Option<i32>,
    /// The property's counted or timed uses are gone: it
    /// can no longer be activated (`Useable` 0 in an original save). Left
    /// out of a save while `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spent: bool,
    /// The tick a spent timed property works again. Left
    /// out of a save while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_at: Option<u64>,
}

fn int(s: &Struct, label: &str) -> Option<i32> {
    s.get_integer(label).and_then(|v| i32::try_from(v).ok())
}

/// A byte-like field where 255 (and anything outside 0..255) means none.
fn byte(s: &Struct, label: &str) -> Option<i32> {
    int(s, label).filter(|v| (0..255).contains(v))
}

/// The decoded `PropertiesList` of an item struct (at most
/// [`MAX_PROPERTIES`] entries; an entry without a property id is skipped).
#[must_use]
pub fn decode(fields: &Struct) -> Vec<ItemProp> {
    let Some(list) = fields.get_list("PropertiesList") else {
        return Vec::new();
    };
    list.iter()
        .take(MAX_PROPERTIES)
        .filter(|p| upgrade_link(fields, p).is_none())
        .filter_map(decode_one)
        .collect()
}

fn decode_one(p: &Struct) -> Option<ItemProp> {
    Some(ItemProp {
        name: int(p, "PropertyName")?,
        subtype: int(p, "Subtype").unwrap_or(0),
        uses_per_day: int(p, "UsesPerDay"),
        upgrade: int(p, "UpgradeType").filter(|u| (0..255).contains(u)),
        cost_table: byte(p, "CostTable"),
        cost_value: byte(p, "CostValue"),
        param1: byte(p, "Param1"),
        param1_value: byte(p, "Param1Value"),
        spent: int(p, "Useable") == Some(0),
        ready_at: None,
    })
}

/// The upgrade slots an original KotOR II save item has (`UpgradeSlot0` to
/// `UpgradeSlot5`).
const SAVED_UPGRADE_SLOTS: u8 = 6;

/// The row of `upgrade.2da` in slot `slot` (0 to 5) of a saved item.
fn saved_slot(fields: &Struct, slot: u8) -> Option<u16> {
    fields
        .get_integer(&format!("UpgradeSlot{slot}"))
        .and_then(|v| u16::try_from(v).ok())
}

/// The slot whose upgrade brought the property `p` to a saved item: its
/// `PropUpgrade` is the slot's number plus one. `None` for the item's own
/// properties, and for a link to a slot that holds nothing.
fn upgrade_link(fields: &Struct, p: &Struct) -> Option<u8> {
    let slot = u8::try_from(int(p, "PropUpgrade")?.checked_sub(1)?).ok()?;
    (slot < SAVED_UPGRADE_SLOTS && saved_slot(fields, slot).is_some()).then_some(slot)
}

/// (ADR-0030 amendment 25) The upgrades in an item of an original KotOR II
/// save, as `(row of upgrade.2da, the properties it brought)` in slot order.
/// The save keeps those properties in the item's own list, each linked to its
/// slot; [`decode`] leaves them out, so taking the upgrade out takes them too.
#[must_use]
pub(crate) fn decode_saved_upgrades(fields: &Struct) -> Vec<(u16, Vec<ItemProp>)> {
    let list = fields.get_list("PropertiesList").unwrap_or_default();
    (0..SAVED_UPGRADE_SLOTS)
        .filter_map(|slot| {
            let props = list
                .iter()
                .take(MAX_PROPERTIES)
                .filter(|p| upgrade_link(fields, p) == Some(slot))
                .filter_map(decode_one)
                .collect();
            Some((saved_slot(fields, slot)?, props))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::Value;

    fn prop(name: u16, subtype: u16, extra: Vec<(&str, Value)>) -> Struct {
        let mut s = Struct::new(0);
        s.push("PropertyName", Value::Word(name));
        s.push("Subtype", Value::Word(subtype));
        for (l, v) in extra {
            s.push(l, v);
        }
        s
    }

    #[test]
    fn properties_decode_in_order_with_optional_fields() {
        let mut root = Struct::new(0);
        root.push(
            "PropertiesList",
            Value::List(vec![
                prop(10, 64, vec![]),
                prop(
                    10,
                    65,
                    vec![
                        ("UsesPerDay", Value::Byte(3)),
                        ("UpgradeType", Value::Byte(255)),
                    ],
                ),
                prop(37, 0, vec![("UpgradeType", Value::Byte(4))]),
            ]),
        );
        let p = decode(&root);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].name, p[0].subtype, p[0].uses_per_day), (10, 64, None));
        assert_eq!(p[1].uses_per_day, Some(3));
        assert_eq!(p[1].upgrade, None, "255 is no upgrade");
        assert_eq!(p[2].upgrade, Some(4));
    }

    #[test]
    fn no_list_and_a_long_list_are_safe() {
        assert!(decode(&Struct::new(0)).is_empty());
        let mut root = Struct::new(0);
        root.push(
            "PropertiesList",
            Value::List((0..200).map(|i| prop(i, 0, vec![])).collect()),
        );
        assert_eq!(decode(&root).len(), MAX_PROPERTIES);
    }
}
