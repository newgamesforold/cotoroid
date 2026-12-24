// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smokes of the row looks of ADR-0062 V4: a script visual or beam with no live cast behind
//! it that a family draws with its power's look, target only (`fx_family.row_looks`,
//! `power_fx.gd` `_row_look`). One smoke per group of families, on a stub world.

use crate::effects_gaps_c_smoke::run_smoke_args;

#[test]
fn godot_fx_rows_lightning_and_holds_run_and_pass() {
    run_smoke_args("fx_rows_lightning_smoke", &[], "FX_ROWS_LIGHTNING_OK");
}

#[test]
fn godot_fx_rows_telekinesis_and_barrier_run_and_pass() {
    run_smoke_args("fx_rows_telekinesis_smoke", &[], "FX_ROWS_TELEKINESIS_OK");
}

#[test]
fn godot_fx_rows_light_run_and_pass() {
    run_smoke_args("fx_rows_light_smoke", &[], "FX_ROWS_LIGHT_OK");
}

#[test]
fn godot_fx_rows_dark_and_droid_run_and_pass() {
    run_smoke_args("fx_rows_dark_smoke", &[], "FX_ROWS_DARK_OK");
}
