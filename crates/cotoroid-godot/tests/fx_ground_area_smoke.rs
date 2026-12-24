// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the redesign's arm-hold timing and ground area (`scripts/fx_redesign/
//! fx_ground_area.gd`, `power_fx.gd` `arm_hold_s`, brief section 11).

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_ground_area_runs_and_passes() {
    run_smoke_args("fx_ground_area_smoke", &[], "FX_GROUND_AREA_OK");
}
