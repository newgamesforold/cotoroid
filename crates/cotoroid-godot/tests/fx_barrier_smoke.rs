// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the redesigned Force barriers (Aura, Shield, Armour: `families/barrier.gd`) and of
//! how a designed hold hides a status look, on a stub world.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_barrier_runs_and_passes() {
    run_smoke_args("fx_barrier_smoke", &[], "FX_BARRIER_OK");
}
