// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the light-side looks of the effects redesign
//! (`scripts/fx_redesign/families/light_*.gd`): the mind, healing, resistance, suppression, speed
//! and valor families on a stub world, at every tier.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_light_runs_and_passes() {
    run_smoke_args("fx_light_smoke", &[], "FX_LIGHT_OK");
}
