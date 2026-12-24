// SPDX-License-Identifier: GPL-3.0-or-later

//! The status-look call of `CotoroidWorld` (ADR-0026 amendment 29): which
//! conditions (poison, ...) each creature shows on its body now. Glue only:
//! the looks are derived from the world's effect list (`stepper/status_looks.rs`).

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Every status look now, one dictionary each: `index` (the creature's
    /// slot), `look` (its name, e.g. `"poison"`), `permanent`, and
    /// `ticks_left` (0 when permanent). For `scripts/status_looks.gd`, which
    /// draws what is listed and ends what is not.
    #[func]
    fn status_looks(&self) -> VarArray {
        let mut out = VarArray::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        for v in stepper.status_looks() {
            let mut d = VarDictionary::new();
            d.set("index", i64::try_from(v.index).unwrap_or(-1));
            d.set("look", &GString::from(v.look.name()));
            d.set("permanent", v.permanent);
            d.set("ticks_left", saturating_i64(v.ticks_left));
            out.push(&d.to_variant());
        }
        out
    }
}
