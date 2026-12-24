// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the dark-side set of the effects redesign (`scripts/fx_redesign/families/dark_*.gd`,
//! `fx_ink.gd`): Fear, Horror, Insanity, Slow, Affliction, Plague, Wound, Choke, Kill, Drain Life and
//! Death Field on a stub world.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_dark_runs_and_passes() {
    run_smoke_args("fx_dark_smoke", &[], "FX_DARK_OK");
}
