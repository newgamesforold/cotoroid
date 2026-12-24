// SPDX-License-Identifier: GPL-3.0-or-later

//! Item activation: the clock of an item that is not thrown, and what one
//! use costs (both games; ADR-0028).
//!
//! # The clock
//!
//! An item's power takes effect when the action's clock reaches a time of
//! the item's family, and the action ends at another. The family is the
//! item's base item, by the constants of the profile's `nwscript.nss`; the
//! recovery kit has no constant and is known by its `baseitems.2da` label
//! (its row differs between the games). A base item outside the families
//! (plot items, a shield carried by a creature's hide) is not in the
//! research and keeps the times of `powers`.
//!
//! # The cost
//!
//! The activation property's row of `iprp_chargecost.2da` ([`UseCost`]):
//! one unit of the stack, one to five charges, nothing at all, or one use
//! of a counted or timed allowance that switches the property off
//! ([`super::ItemProp::spent`]).
//!
//! One unit of a stack pays, and the others keep what they had, so a stack is
//! worth its units times their charges. A rule that has the last charge
//! take the whole stack was rejected, and how a stack is used at all is
//! still open. A timed property works
//! again after its one to five minutes. The original looks at that in
//! an update of the item whose rhythm is not known; here it holds from
//! the tick the interval is over, wherever the item is. Nothing is known to
//! give a counted use back.

use super::ItemProp;
use crate::powers::table::ms_to_ticks;
use crate::world::World;

/// `iprp_costtable.2da`: the row of the charge costs.
const CHARGE_COST_TABLE: i32 = 3;
/// `baseitems.2da`: the label of the squad recovery kit.
const RECOVERY_KIT_LABEL: &str = "squad_recovery_kit";

/// What one use of an activation property costs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UseCost {
    /// One unit of the stack, whatever the charges: the single-use row.
    Unit,
    /// One charge of an item that has charges, else one unit of the stack: a
    /// property that names no known row.
    UnitOrCharge,
    /// This many charges at once.
    Charges(i32),
    /// Nothing: the rows "0 charges" and "unlimited".
    Free,
    /// One of this many counted uses; the property is off after the last.
    Counted(i32),
    /// One use in this many minutes.
    Timed(u64),
}

impl UseCost {
    pub(crate) fn of(p: &ItemProp) -> Self {
        if p.cost_table != Some(CHARGE_COST_TABLE) {
            return Self::UnitOrCharge;
        }
        match p.cost_value {
            Some(1) => Self::Unit,
            Some(v @ 2..=6) => Self::Charges(7 - v),
            Some(7 | 13) => Self::Free,
            Some(v @ 8..=12) => Self::Counted(v - 7),
            Some(v @ 14..=18) => Self::Timed(u64::from(v.unsigned_abs()) - 13),
            _ => Self::UnitOrCharge,
        }
    }
}

/// `minutes` in ticks.
pub(crate) fn minutes_to_ticks(minutes: u64) -> u64 {
    minutes * 60 * u64::from(crate::world::TICK_RATE_HZ)
}

/// The property as it stands at tick `now`: a timed one whose interval is
/// over is on again. One that was read switched off
/// without its time (an original save does not keep it) is on at once.
pub(crate) fn at(p: &ItemProp, now: u64) -> ItemProp {
    let mut p = *p;
    if p.spent && matches!(UseCost::of(&p), UseCost::Timed(_)) && p.ready_at.unwrap_or(0) <= now {
        p.spent = false;
        p.ready_at = None;
    }
    p
}

/// Whether two items of one template may share a stack:
/// the same charges and the same properties.
pub(crate) fn stacks_with(a: (i32, &[ItemProp]), b: (i32, &[ItemProp]), now: u64) -> bool {
    a.0 == b.0
        && a.1.len() == b.1.len()
        && a.1.iter().zip(b.1).all(|(x, y)| at(x, now) == at(y, now))
}

/// Whether the property can be used at tick `now`, on an item with
/// `charges`. No template of either game has a charge row and no charges; a
/// save made by an earlier build can hold a stack left so, and each of its
/// units gives one use.
pub(crate) fn has_use_left(p: &ItemProp, charges: i32, now: u64) -> bool {
    !at(p, now).spent
        && match UseCost::of(p) {
            UseCost::Charges(n) => charges <= 0 || charges >= n,
            _ => true,
        }
}

/// The clock of an item family, in ticks from the action's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ItemClock {
    /// The effect, and the cost right after it.
    pub effect: u64,
    /// How long the action holds its user.
    pub total: u64,
}

impl World {
    /// The clock of a base item, `None` outside the families.
    /// `cast_ticks` is the power's `casttime`.
    pub(crate) fn item_clock(&self, base_item: i32, cast_ticks: u64) -> Option<ItemClock> {
        let ms = |effect, total| {
            Some(ItemClock {
                effect: ms_to_ticks(effect),
                total: ms_to_ticks(total),
            })
        };
        let is = |name, fallback| base_item == self.script_constant(name, fallback);
        if is("BASE_ITEM_DROID_SHIELD", 75) {
            // 1 ms: the step the action starts in.
            return Some(ItemClock {
                effect: ms_to_ticks(1),
                total: cast_ticks.max(1),
            });
        }
        if is("BASE_ITEM_FOREARM_BANDS", 46) {
            return ms(600, 1000);
        }
        if self.is_droid_device(base_item) {
            return ms(300, 1500);
        }
        if is("BASE_ITEM_ADRENALINE", 53)
            || is("BASE_ITEM_COMBAT_SHOTS", 54)
            || is("BASE_ITEM_MEDICAL_EQUIPMENT", 55)
            || is("BASE_ITEM_DROID_REPAIR_EQUIPMENT", 56)
            || self
                .items
                .stat
                .table
                .get(base_item)
                .is_some_and(|b| b.label.eq_ignore_ascii_case(RECOVERY_KIT_LABEL))
        {
            return ms(750, 1500);
        }
        None
    }

    /// Whether the base item is a droid's utility device (stun ray, flame
    /// thrower): hostile and ranged like a grenade, but not thrown.
    pub(crate) fn is_droid_device(&self, base_item: i32) -> bool {
        base_item == self.script_constant("BASE_ITEM_DROID_UTILITY_DEVICE", 76)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop(value: i32) -> ItemProp {
        ItemProp {
            cost_table: Some(CHARGE_COST_TABLE),
            cost_value: Some(value),
            ..ItemProp::default()
        }
    }

    #[test]
    fn the_charge_cost_rows() {
        let of = |v| UseCost::of(&prop(v));
        assert_eq!(of(1), UseCost::Unit);
        assert_eq!(of(2), UseCost::Charges(5));
        assert_eq!(of(6), UseCost::Charges(1));
        assert_eq!((of(7), of(13)), (UseCost::Free, UseCost::Free));
        assert_eq!((of(8), of(12)), (UseCost::Counted(1), UseCost::Counted(5)));
        assert_eq!((of(14), of(18)), (UseCost::Timed(1), UseCost::Timed(5)));
        assert_eq!(UseCost::of(&ItemProp::default()), UseCost::UnitOrCharge);
    }

    #[test]
    fn charges_that_do_not_cover_a_use_refuse_it() {
        assert!(has_use_left(&prop(2), 5, 0));
        assert!(!has_use_left(&prop(2), 4, 0));
        assert!(has_use_left(&prop(16), 0, 0));
    }

    #[test]
    fn a_timed_property_is_on_again_after_its_minutes() {
        assert_eq!(minutes_to_ticks(3), 10_800);
        let off = ItemProp {
            spent: true,
            ready_at: Some(10_800),
            ..prop(16)
        };
        assert!(!has_use_left(&off, 0, 10_799));
        assert!(has_use_left(&off, 0, 10_800));
        assert_eq!(at(&off, 10_800), prop(16));
        // A counted one stays off.
        let counted = ItemProp {
            spent: true,
            ..prop(8)
        };
        assert!(!has_use_left(&counted, 0, u64::MAX));
    }
}
