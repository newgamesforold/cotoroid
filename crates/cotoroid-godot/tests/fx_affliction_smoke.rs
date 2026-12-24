// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the Slow, Affliction and Plague looks (`scripts/fx_redesign/families/
//! dark_affliction.gd`, brief section 11.4): the slow afterimage and clock, the veins on the body,
//! their pulse on a damage tick, hiding while enveloped, and the tendril's arm hold.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_affliction_runs_and_passes() {
    run_smoke_args("fx_affliction_smoke", &[], "FX_AFFLICTION_OK");
}
