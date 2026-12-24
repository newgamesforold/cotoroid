// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the lightning, hold, droid and saber-throw families of the effects redesign
//! (`scripts/fx_redesign/families/`), on a stub world with synthetic spell names.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_lightning_family_runs_and_passes() {
    run_smoke_args("fx_lightning_family_smoke", &[], "FX_LIGHTNING_FAMILY_OK");
}
