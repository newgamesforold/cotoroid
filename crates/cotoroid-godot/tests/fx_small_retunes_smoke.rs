// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the small retunes of the effects redesign (typed hits, beams, grenades;
//! brief sections 5 to 7): style "current" draws as before, style "new" changes what the brief asks.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_small_retunes_run_and_pass() {
    run_smoke_args("fx_small_retunes", &[], "FX_SMALL_RETUNES_OK");
}
