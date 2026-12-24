// SPDX-License-Identifier: GPL-3.0-or-later

//! The power-holds call of `CotoroidWorld`: the lasting effects each power gave
//! each creature, so the redesigned power looks are drawn again after an area
//! change or a restore. Glue only: derived from the world's effect list
//! (`stepper/power_holds.rs`).

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The powers (`spells.2da` rows, ascending) the area's living creatures and
    /// the party know. For `scripts/power_rehearsal.gd`.
    #[func]
    fn powers_present(&self) -> PackedInt32Array {
        self.stepper
            .as_ref()
            .map(|s| s.powers_present().into_iter().collect())
            .unwrap_or_default()
    }

    /// The model of a lightsaber in the area or the party's pack, "" for none.
    /// For `scripts/power_rehearsal.gd`.
    #[func]
    fn lightsaber_model_present(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(|s| s.lightsaber_model_present())
            .map_or_else(GString::new, |m| GString::from(m.as_str()))
    }

    /// Every lasting effect a power applied, one dictionary each: `index` (the
    /// holder's slot), `effect` (the effect id), `spell` (the `spells.2da` row),
    /// `creator` (its slot, -1 when it has none here), `permanent` and
    /// `ticks_left` (0 when permanent). For `scripts/fx_redesign/power_fx.gd`
    /// `resync`.
    #[func]
    fn power_holds(&self) -> VarArray {
        let mut out = VarArray::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        for h in stepper.power_holds() {
            let mut d = VarDictionary::new();
            d.set("index", i64::try_from(h.index).unwrap_or(-1));
            d.set("effect", saturating_i64(h.effect));
            d.set("spell", i64::from(h.spell));
            d.set(
                "creator",
                h.creator.and_then(|c| i64::try_from(c).ok()).unwrap_or(-1),
            );
            d.set("permanent", h.permanent);
            d.set("ticks_left", saturating_i64(h.ticks_left));
            out.push(&d.to_variant());
        }
        out
    }
}
