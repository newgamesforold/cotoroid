// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-creature walk and run speeds from `creaturespeed.2da`, and the
//! start-up ramp (ADR-0015 section 5, amendment 6).
//!
//! The column chain is the one xoreos and KotOR.js use (ADR-0015 context):
//! `appearance.2da` `moverate` names a row of `creaturespeed.2da` (by row
//! number, else `2daname`, else `label`), whose `walkrate` and `runrate` are
//! speeds in metres per second. Measured authored walk and run clips match those rates within about 3%, and
//! observation of the original game puts the walking reference rate at
//! 1.70 units per second, which is the Normal row.
//!
//! The core converts a rate once, at load, to whole millimetres per tick
//! at [`crate::TICK_RATE_HZ`], rounded to nearest: 1.70 m/s is 28 mm per tick
//! (1.68 m/s, 1.2% under) and 5.40 m/s is exactly 90 mm per tick. No float
//! reaches the simulation.
//!
//! **Provisional choices** (not in the research): a row whose rate is not
//! positive keeps the fallback constants; a creature whose row has both rates
//! zero (the immobile appearances) never moves instead, its scripted moves
//! ending where it stands (ADR-0015 amendment 15, [`immobile_appearances`]); a creature template's
//! own movement-rate override (xoreos) is not read; the 0.2 s start-up ramp
//! is our design ([`START_UP_RAMP_TICKS`]).

use crate::perception::ranges::parse_metres_mm;
use crate::world::TICK_RATE_HZ;

/// The start-up ramp: for this many ticks (0.2 s at 60 Hz) after a creature
/// starts to move, its speed rises linearly from `1 / N` to the full speed.
/// **Provisional, our design.** Observation of the original game says only that it
/// accelerates (short run averages include "acceleration and destination
/// approach"); the shape and length of its ramp are unknown.
pub const START_UP_RAMP_TICKS: u8 = 12;

/// A creature's gait speeds in whole millimetres per tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GaitSpeeds {
    /// `walkrate` as millimetres per tick.
    pub walk_mm_per_tick: i64,
    /// `runrate` as millimetres per tick.
    pub run_mm_per_tick: i64,
}

/// A `creaturespeed.2da` rate cell (metres per second, decimal text) as
/// whole millimetres per tick, rounded to nearest. `None` when the cell is
/// not a number or the rate is not positive.
#[must_use]
pub fn rate_to_mm_per_tick(cell: &str) -> Option<i64> {
    let mm_per_second = parse_metres_mm(cell)?;
    if mm_per_second <= 0 {
        return None;
    }
    let hz = i64::from(TICK_RATE_HZ);
    Some((mm_per_second + hz / 2) / hz)
}

/// Both rates of a `creaturespeed.2da` row, or `None` when either is not a
/// positive number (the creature then keeps the fallback constants).
#[must_use]
pub fn gait_speeds_of_cells(walkrate: &str, runrate: &str) -> Option<GaitSpeeds> {
    let walk = rate_to_mm_per_tick(walkrate)?;
    let run = rate_to_mm_per_tick(runrate)?;
    // A rate below half a millimetre per tick rounds to zero; keep it a
    // speed of at least 1 so the creature is not made immobile by rounding.
    Some(GaitSpeeds {
        walk_mm_per_tick: walk.max(1),
        run_mm_per_tick: run.max(1),
    })
}

/// The `appearance.2da` rows whose `moverate` names a `creaturespeed.2da` row
/// with both rates exactly zero (the immobile rows: turrets and the like). A
/// creature of such an appearance never moves (ADR-0015 amendment 15): static
/// content, read at module load and at restore, not saved.
#[must_use]
pub fn immobile_appearances(
    appearance: Option<&cotoroid_formats::twoda::TwoDa>,
    speeds: Option<&cotoroid_formats::twoda::TwoDa>,
) -> std::collections::BTreeSet<i64> {
    let mut out = std::collections::BTreeSet::new();
    let (Some(appearance), Some(speeds)) = (appearance, speeds) else {
        return out;
    };
    let cell = |t: &cotoroid_formats::twoda::TwoDa, row: usize, col: &str| {
        t.cell_by_name(row, col)
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty() && v != "****")
    };
    let zero = |row: usize| {
        ["walkrate", "runrate"]
            .iter()
            .all(|c| cell(speeds, row, c).and_then(|v| parse_metres_mm(&v)) == Some(0))
    };
    let row_named = |name: &str| -> Option<usize> {
        if let Ok(i) = name.parse::<usize>() {
            return Some(i);
        }
        ["2daname", "label"].iter().find_map(|col| {
            (0..speeds.row_count()).find(|r| cell(speeds, *r, col).as_deref() == Some(name))
        })
    };
    for row in 0..appearance.row_count() {
        if let Some(rate) = cell(appearance, row, "moverate")
            && row_named(&rate).is_some_and(zero)
            && let Ok(r) = i64::try_from(row)
        {
            out.insert(r);
        }
    }
    out
}

/// What the loader found about gait speeds (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GaitReport {
    /// Creatures (the player included) whose speeds came from
    /// `creaturespeed.2da`.
    pub from_content: usize,
    /// Creatures that kept the fallback constants (a missing table, row or
    /// cell, or a rate that is not positive).
    pub fallback: usize,
    /// Creatures by their `(walk, run)` speeds in mm per tick.
    pub by_speeds: std::collections::BTreeMap<(i64, i64), usize>,
}

impl GaitReport {
    /// Counts one creature.
    pub fn record(&mut self, speeds: Option<GaitSpeeds>) {
        match speeds {
            Some(s) => {
                self.from_content += 1;
                *self
                    .by_speeds
                    .entry((s.walk_mm_per_tick, s.run_mm_per_tick))
                    .or_default() += 1;
            }
            None => self.fallback += 1,
        }
    }
}

/// `speed` during the start-up ramp, after `ticks_moving` ticks of
/// continuous movement: `ceil(speed * k / N)` with `k = min(ticks_moving + 1,
/// N)` and `N = START_UP_RAMP_TICKS`. The first tick moves at `1 / N` of the
/// speed and the `N`th at the full speed; a positive speed stays at least 1.
/// Integer and monotone.
#[must_use]
pub fn ramped_speed(speed: i64, ticks_moving: u8) -> i64 {
    if speed <= 0 {
        return speed;
    }
    let n = i64::from(START_UP_RAMP_TICKS);
    let k = (i64::from(ticks_moving) + 1).min(n);
    (speed.saturating_mul(k) + n - 1) / n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_normal_row_is_28_and_90_mm_per_tick() {
        // Normal: walkrate 1.70, runrate 5.40 (`creaturespeed.2da`).
        let s = gait_speeds_of_cells("1.70", "5.40").expect("speeds");
        assert_eq!(s.walk_mm_per_tick, 28);
        assert_eq!(s.run_mm_per_tick, 90);
    }

    #[test]
    fn rates_round_to_nearest_and_bad_cells_are_none() {
        assert_eq!(rate_to_mm_per_tick("2.00"), Some(33));
        assert_eq!(rate_to_mm_per_tick("6.00"), Some(100));
        assert_eq!(rate_to_mm_per_tick("0.70"), Some(12));
        assert_eq!(rate_to_mm_per_tick("0"), None);
        assert_eq!(rate_to_mm_per_tick("0.00"), None);
        assert_eq!(rate_to_mm_per_tick("-1.5"), None);
        assert_eq!(rate_to_mm_per_tick("fast"), None);
        assert_eq!(rate_to_mm_per_tick(""), None);
        assert_eq!(gait_speeds_of_cells("0", "0"), None);
        assert_eq!(gait_speeds_of_cells("1.7", "x"), None);
    }

    #[test]
    fn the_ramp_is_linear_monotone_and_ends_at_full_speed() {
        let full = 90;
        let n = START_UP_RAMP_TICKS;
        let steps: Vec<i64> = (0..n + 3).map(|k| ramped_speed(full, k)).collect();
        assert_eq!(steps[0], 8, "ceil(90 / 12)");
        assert_eq!(steps[usize::from(n) - 1], full);
        assert!(steps.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(steps[usize::from(n) + 2], full, "stays at full speed");
        // A slow creature still moves on the first tick.
        assert_eq!(ramped_speed(3, 0), 1);
        // Not moving stays not moving.
        assert_eq!(ramped_speed(0, 0), 0);
    }
}
