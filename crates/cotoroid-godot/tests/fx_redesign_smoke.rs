// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the effects redesign foundation (`scripts/fx_redesign/`): the palette, the
//! family registry, the power-look runner and visual_fx's suppression hook on a stub world.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_redesign_runs_and_passes() {
    run_smoke_args("fx_redesign_smoke", &[], "FX_REDESIGN_OK");
}

#[test]
fn godot_effects_board_with_the_redesign_runs_and_passes() {
    run_smoke_args("effects_board", &["--smoke"], "EFFECTS_BOARD_OK");
}
