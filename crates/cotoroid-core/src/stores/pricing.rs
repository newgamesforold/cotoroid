// SPDX-License-Identifier: GPL-3.0-or-later

//! Prices (ADR-0037 decision 4, `specs/stores.md` section 3).
//!
//! * **Value of one unit** of an item: the UTI's `Cost + AddCost` (what
//!   `GetGoldPieceValue` answers in KotOR.js), read from the item's own
//!   fields when it carries them (a saved item) and from the template the
//!   load read otherwise, times the `ChangeItemCost` factor of its template
//!   (per mille, rounded once when the call is made). An item the world has
//!   no value for is worth 0 (counted).
//! * **The player pays** `value * (MarkUp + bonus) / 100` per unit, rounded
//!   down, at least 1 when the value is above 0.
//! * **The store pays** `value * (MarkDown + bonus) / 100` per unit, rounded
//!   down, at least 1 when the value is above 0.
//!
//! The rates are the UTM's percentages; the bonuses are the `OpenStore`
//! arguments and only apply to the store that call opened. Everything is
//! integer arithmetic.

use cotoroid_protocol::{EntityId, ItemId};

use crate::world::World;

/// `percent` of `value`, rounded down, with a floor of 1 when both are
/// positive. A negative rate pays nothing.
#[must_use]
pub fn percent_of(value: u32, percent: i64) -> u32 {
    if value == 0 || percent <= 0 {
        return 0;
    }
    let p = u64::try_from(percent).unwrap_or(0);
    let scaled = u64::from(value).saturating_mul(p) / 100;
    u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
}

/// The per-mille factor of a `ChangeItemCost` multiplier: `None` when it is
/// not a finite non-negative number below 1000.
#[must_use]
pub fn per_mille(multiplier: f32) -> Option<i32> {
    if !multiplier.is_finite() || !(0.0..1000.0).contains(&multiplier) {
        return None;
    }
    // Rounded once, here; the factor is an integer from now on.
    #[allow(clippy::cast_possible_truncation)]
    Some((multiplier * 1000.0).round() as i32)
}

impl World {
    /// The value of one unit of the item, in credits, before any store rate;
    /// 0 when the world knows no value for it.
    #[must_use]
    pub fn item_unit_value(&self, id: ItemId) -> u32 {
        let Some(item) = self.items.store.get(id) else {
            return 0;
        };
        let base = if item.value > 0 {
            u64::from(item.value)
        } else {
            item.template
                .as_deref()
                .map_or(0, |t| self.template_base_value(t))
        };
        self.factored_value(base, item.template.as_deref())
    }

    /// (ADR-0065) The value of one unit of an item made from `template`
    /// (lowercase), as [`Self::item_unit_value`] gives it for such an item;
    /// 0 when the world does not have the template.
    #[must_use]
    pub fn template_unit_value(&self, template: &str) -> u32 {
        self.factored_value(self.template_base_value(template), Some(template))
    }

    /// `Cost + AddCost` of a template the world has, else 0.
    fn template_base_value(&self, template: &str) -> u64 {
        self.items.stat.templates.get(template).map_or(0, |u| {
            u64::from(u.cost.unwrap_or(0)) + u64::from(u.add_cost.unwrap_or(0))
        })
    }

    /// `base` times the `ChangeItemCost` factor of `template`.
    fn factored_value(&self, base: u64, template: Option<&str>) -> u32 {
        let per_mille = template
            .and_then(|t| self.commerce.cost_per_mille.get(t))
            .copied()
            .unwrap_or(1000);
        let factored = base.saturating_mul(u64::try_from(per_mille.max(0)).unwrap_or(0)) / 1000;
        u32::try_from(factored).unwrap_or(u32::MAX)
    }

    /// The bonuses of the open store, when `store` is it.
    fn bonuses(&self, store: EntityId) -> (i64, i64) {
        match &self.commerce.open {
            Some(s) if s.store == store => {
                (i64::from(s.bonus_mark_up), i64::from(s.bonus_mark_down))
            }
            _ => (0, 0),
        }
    }

    /// What the player pays `store` for one unit of the item.
    #[must_use]
    pub fn store_charges_each(&self, store: EntityId, item: ItemId) -> u32 {
        let Some(state) = self.commerce.stores.get(&store) else {
            return 0;
        };
        let (up, _) = self.bonuses(store);
        percent_of(self.item_unit_value(item), i64::from(state.mark_up) + up)
    }

    /// What `store` pays the player for one unit of the item.
    #[must_use]
    pub fn store_pays_each(&self, store: EntityId, item: ItemId) -> u32 {
        let Some(state) = self.commerce.stores.get(&store) else {
            return 0;
        };
        let (_, down) = self.bonuses(store);
        percent_of(
            self.item_unit_value(item),
            i64::from(state.mark_down) + down,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_of_rounds_down_with_a_floor_of_one() {
        assert_eq!(percent_of(100, 100), 100);
        assert_eq!(percent_of(100, 25), 25);
        assert_eq!(percent_of(99, 25), 24);
        assert_eq!(percent_of(3, 25), 1, "a floor of one credit");
        assert_eq!(percent_of(0, 150), 0, "no value, no price");
        assert_eq!(percent_of(100, 0), 0);
        assert_eq!(percent_of(100, -20), 0, "a negative rate pays nothing");
        assert_eq!(percent_of(u32::MAX, 400), u32::MAX, "saturates");
        assert_eq!(percent_of(250, 110), 275);
    }

    #[test]
    fn a_change_item_cost_factor_is_an_integer_per_mille() {
        assert_eq!(per_mille(1.0), Some(1000));
        assert_eq!(per_mille(0.5), Some(500));
        assert_eq!(per_mille(0.0), Some(0));
        assert_eq!(per_mille(1.2345), Some(1235));
        assert_eq!(per_mille(-1.0), None);
        assert_eq!(per_mille(f32::NAN), None);
        assert_eq!(per_mille(f32::INFINITY), None);
        assert_eq!(per_mille(5000.0), None);
    }
}
