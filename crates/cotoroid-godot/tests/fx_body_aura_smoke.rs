// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke of the Force aura on a body (`scripts/fx_redesign/fx_body_aura.gd`, brief section
//! 10): twins of the creature's own meshes, head and neck masks, hiding while something envelops
//! the creature, and `PARTS.rim`'s capsule kind drawn on the body instead of a capsule.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_body_aura_runs_and_passes() {
    run_smoke_args("fx_body_aura_smoke", &[], "FX_BODY_AURA_OK");
}
