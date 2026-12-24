// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit conversions: `RoundsToSeconds`, `TurnsToSeconds`,
//! `FeetToMeters` and `YardsToMeters`.
//!
//! Every result is one IEEE single-precision multiplication of the argument
//! (an `int` is converted to `f32` first, which rounds to nearest even above
//! 2^24) by a constant. The constants are decisions:
//!
//! * **A round is 3 seconds, a turn 30 seconds (ten rounds).** The comments
//!   in the game's `nwscript.nss` still say "6.0 seconds" and "60.0 seconds"
//!   (they were inherited from NWN); KotOR.js, the one reference engine that
//!   implements these routines, notes in its source that a round is actually
//!   3.0 seconds in KotOR and TSL, and implements a turn as `n * 3 * 10`.
//!   reone divides by 6 (and returns an `int` for the hour conversion, which
//!   its own type table contradicts), and leaves `TurnsToSeconds`,
//!   `FeetToMeters` and `YardsToMeters` unimplemented. This is the one
//!   place where the engines disagree with the declaration file; it is
//!   covered by the open risk and should be
//!   confirmed against a script whose timing is visible (an effect
//!   duration) before it is relied on.
//! * **`HoursToSeconds` is not here.** The declaration file says the result
//!   "will depend on how many minutes there are per hour (game-time)", i.e. on
//!   the module clock, which is world state; the core registers it (it is
//!   classified world-dependent in `specs/engine-actions.md`).
//! * **1 foot = 0.3048 m, 1 yard = 0.9144 m** (the international units;
//!   KotOR.js uses the same factors).
//!
//! No input can fail: out-of-range products saturate to infinity as in any
//! IEEE multiplication, and NaN propagates.

use crate::binding::BindError;
use crate::nss::NssType;
use crate::vm::{ActionCall, HostError, HostValue};

use super::{ActionBinder, ActionEnv, add, float_arg, int_arg};

/// Seconds in a combat round.
pub const SECONDS_PER_ROUND: f32 = 3.0;
/// Seconds in a turn (ten rounds).
pub const SECONDS_PER_TURN: f32 = 30.0;
/// Metres in a foot.
pub const METERS_PER_FOOT: f32 = 0.3048;
/// Metres in a yard.
pub const METERS_PER_YARD: f32 = 0.9144;

/// `RoundsToSeconds(rounds)`.
#[must_use]
pub fn rounds_to_seconds(rounds: i32) -> f32 {
    rounds as f32 * SECONDS_PER_ROUND
}

/// `TurnsToSeconds(turns)`.
#[must_use]
pub fn turns_to_seconds(turns: i32) -> f32 {
    turns as f32 * SECONDS_PER_TURN
}

/// `FeetToMeters(feet)`.
#[must_use]
pub fn feet_to_meters(feet: f32) -> f32 {
    feet * METERS_PER_FOOT
}

/// `YardsToMeters(yards)`.
#[must_use]
pub fn yards_to_meters(yards: f32) -> f32 {
    yards * METERS_PER_YARD
}

fn rounds_h<S: ActionEnv>(_env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(rounds_to_seconds(int_arg(&call, 0)?)))
}

fn turns_h<S: ActionEnv>(_env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(turns_to_seconds(int_arg(&call, 0)?)))
}

fn feet_h<S: ActionEnv>(_env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(feet_to_meters(float_arg(&call, 0)?)))
}

fn yards_h<S: ActionEnv>(_env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    Ok(HostValue::Float(yards_to_meters(float_arg(&call, 0)?)))
}

pub(super) fn register<S: ActionEnv>(binder: &mut ActionBinder<S>) -> Result<(), BindError> {
    use NssType::{Float, Int};
    add(binder, "RoundsToSeconds", Float, &[Int], rounds_h::<S>)?;
    add(binder, "TurnsToSeconds", Float, &[Int], turns_h::<S>)?;
    add(binder, "FeetToMeters", Float, &[Float], feet_h::<S>)?;
    add(binder, "YardsToMeters", Float, &[Float], yards_h::<S>)?;
    Ok(())
}
