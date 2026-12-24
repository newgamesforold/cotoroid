// SPDX-License-Identifier: GPL-3.0-or-later

//! Alignment and what it does (ADR-0019 amendment 3,
//! `specs/creature.md` section 9).
//!
//! The sheet's `good_evil` runs from 0 (the dark side) to 100 (the light
//! side), 50 neutral (ADR-0019 amendment 2). This module holds the pure rules
//! on that value; the routines that read and write it are in
//! `script/sheet.rs`.
//!
//! * **Shifts** ([`shifted`]): `AdjustAlignment`'s arithmetic, bounded to
//!   0..=100, a neutral shift never passing 50.
//! * **Bands** ([`AlignmentBand`]): dark to [`DARK_AT_OR_BELOW`], light from
//!   [`LIGHT_AT_OR_ABOVE`], neutral between. An item's
//!   alignment limit, the recommended powers and
//!   `GetAlignmentGoodEvil` all read this one split.
//! * **Force-power cost** ([`adjusted_power_cost`]): the `spells.2da` column
//!   `goodevil` marks a power light (`G`), dark (`E`) or neither (`-`). The
//!   cost steps every ten points of alignment, apart
//!   from the classification above. The research gives the debit as a single
//!   precision product; whole-number percent gives the ideal value instead,
//!   at most one point off where the research leaves the result open,
//!   and the screens show this same number rather than the original's
//!   description, which can read one higher (a deliberate difference).
//!
//! Nothing here names a module, tag or resref of the game.

pub use crate::items::properties::{DARK_AT_OR_BELOW, LIGHT_AT_OR_ABOVE};

use crate::creature::{MAX_GOOD_EVIL, NEUTRAL_GOOD_EVIL};

/// The percent of the table's cost a light power costs, by `floor(A / 10)`
/// (as observed in the original game).
const LIGHT_POWER_PERCENT: [i32; 11] = [175, 150, 150, 125, 125, 100, 90, 85, 80, 70, 50];
/// The percent of the table's cost a dark power costs, by `floor(A / 10)`.
const DARK_POWER_PERCENT: [i32; 11] = [50, 70, 80, 85, 90, 100, 125, 125, 150, 150, 175];

/// Which side of the scale a value is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlignmentBand {
    /// At or below [`DARK_AT_OR_BELOW`].
    Dark,
    /// Between the two.
    Neutral,
    /// At or above [`LIGHT_AT_OR_ABOVE`].
    Light,
}

impl AlignmentBand {
    /// The band of a `GoodEvil` value.
    #[must_use]
    pub const fn of(good_evil: i32) -> Self {
        if good_evil >= LIGHT_AT_OR_ABOVE {
            Self::Light
        } else if good_evil <= DARK_AT_OR_BELOW {
            Self::Dark
        } else {
            Self::Neutral
        }
    }
}

/// How many dark looks the tables have for a face and a portrait.
pub const DARK_STAGES: u8 = 4;

/// The dark look a creature of `good_evil` shows: 1 (31 to 40) to
/// [`DARK_STAGES`] (0 to 10), 0 for its usual one (the same for the face and the portrait, in both games). There is no look
/// for the light side.
#[must_use]
pub fn dark_stage(good_evil: i32) -> u8 {
    let stage = (50 - good_evil.clamp(0, MAX_GOOD_EVIL)) / 10;
    u8::try_from(stage).map_or(0, |s| s.min(DARK_STAGES))
}

/// The side a Force power is on (`spells.2da` `goodevil`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PowerSide {
    /// `-`, blank or anything else.
    #[default]
    Neutral,
    /// `G`: a light-side power.
    Light,
    /// `E`: a dark-side power.
    Dark,
}

impl PowerSide {
    /// The side a `goodevil` cell names (ASCII case-insensitive).
    #[must_use]
    pub fn from_cell(cell: Option<&str>) -> Self {
        match cell.map(str::trim) {
            Some(c) if c.eq_ignore_ascii_case("g") => Self::Light,
            Some(c) if c.eq_ignore_ascii_case("e") => Self::Dark,
            _ => Self::Neutral,
        }
    }
}

/// The direction of an `AdjustAlignment` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    /// `ALIGNMENT_LIGHT_SIDE`: add.
    Light,
    /// `ALIGNMENT_DARK_SIDE`: subtract.
    Dark,
    /// `ALIGNMENT_NEUTRAL`: towards 50, never past it.
    Neutral,
    /// Anything else (`ALIGNMENT_ALL`): no change.
    None,
}

/// `AdjustAlignment`'s arithmetic: `now` moved by the magnitude of `amount`
/// in `direction`, kept between 0 and 100. A neutral shift moves towards 50
/// by at most `amount` and never past it.
#[must_use]
pub fn shifted(now: i32, direction: Shift, amount: i32) -> i32 {
    let amount = amount.saturating_abs();
    let next = match direction {
        Shift::Light => now.saturating_add(amount),
        Shift::Dark => now.saturating_sub(amount),
        Shift::Neutral if now > NEUTRAL_GOOD_EVIL => {
            now.saturating_sub(amount).max(NEUTRAL_GOOD_EVIL)
        }
        Shift::Neutral => now.saturating_add(amount).min(NEUTRAL_GOOD_EVIL),
        Shift::None => now,
    };
    next.clamp(0, MAX_GOOD_EVIL)
}

/// What a Force power costs a caster of `good_evil` (observed in the original game):
/// the table's `base` times the band's percent, truncated. A neutral power
/// and a free power cost what the table says. There is no minimum of one.
#[must_use]
pub fn adjusted_power_cost(base: i32, side: PowerSide, good_evil: i32) -> i32 {
    if base <= 0 || side == PowerSide::Neutral {
        return base.max(0);
    }
    let band = usize::try_from(good_evil.clamp(0, MAX_GOOD_EVIL) / 10).unwrap_or(0);
    let table = match side {
        PowerSide::Light => &LIGHT_POWER_PERCENT,
        PowerSide::Dark => &DARK_POWER_PERCENT,
        PowerSide::Neutral => return base,
    };
    let percent = table.get(band).copied().unwrap_or(100);
    i32::try_from(i64::from(base) * i64::from(percent) / 100).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_are_bounded_and_neutral_stops_at_fifty() {
        assert_eq!(shifted(95, Shift::Light, 20), 100);
        assert_eq!(shifted(5, Shift::Dark, 20), 0);
        assert_eq!(shifted(40, Shift::Neutral, 15), 50);
        assert_eq!(shifted(70, Shift::Neutral, 15), 55);
        assert_eq!(shifted(50, Shift::Neutral, 15), 50);
        assert_eq!(shifted(30, Shift::Light, -5), 35, "the magnitude");
        assert_eq!(shifted(30, Shift::None, 99), 30);
        assert_eq!(shifted(30, Shift::Light, i32::MIN), 100);
        assert_eq!(shifted(30, Shift::Dark, i32::MAX), 0);
    }

    #[test]
    fn bands_split_the_scale_like_the_item_groups() {
        assert_eq!(AlignmentBand::of(0), AlignmentBand::Dark);
        assert_eq!(AlignmentBand::of(DARK_AT_OR_BELOW), AlignmentBand::Dark);
        assert_eq!(AlignmentBand::of(50), AlignmentBand::Neutral);
        assert_eq!(AlignmentBand::of(LIGHT_AT_OR_ABOVE), AlignmentBand::Light);
        assert_eq!(AlignmentBand::of(100), AlignmentBand::Light);
    }

    #[test]
    fn the_dark_look_steps_every_ten_points() {
        for (good_evil, stage) in [
            (-5, 4),
            (0, 4),
            (10, 4),
            (11, 3),
            (20, 3),
            (21, 2),
            (30, 2),
            (31, 1),
            (40, 1),
            (41, 0),
            (50, 0),
            (100, 0),
            (200, 0),
        ] {
            assert_eq!(dark_stage(good_evil), stage, "{good_evil}");
        }
    }

    #[test]
    fn the_cost_by_alignment_by_hand() {
        let light = |a| adjusted_power_cost(20, PowerSide::Light, a);
        let dark = |a| adjusted_power_cost(20, PowerSide::Dark, a);
        // Every step of the research's table, at both ends of each band.
        for (a, l, d) in [
            (0, 35, 10),
            (9, 35, 10),
            (10, 30, 14),
            (20, 30, 16),
            (30, 25, 17),
            (40, 25, 18),
            (49, 25, 18),
            (50, 20, 20),
            (59, 20, 20),
            (60, 18, 25),
            (70, 17, 25),
            (80, 16, 30),
            (90, 14, 30),
            (99, 14, 30),
            (100, 10, 35),
        ] {
            assert_eq!((light(a), dark(a)), (l, d), "alignment {a}");
        }
        // The research's robust example: truncated, not rounded.
        assert_eq!(adjusted_power_cost(25, PowerSide::Light, 100), 12);
        assert_eq!(adjusted_power_cost(25, PowerSide::Light, 0), 43);
        // A neutral power and a free one are not touched; a cost can reach 0.
        assert_eq!(adjusted_power_cost(20, PowerSide::Neutral, 100), 20);
        assert_eq!(adjusted_power_cost(0, PowerSide::Light, 100), 0);
        assert_eq!(adjusted_power_cost(1, PowerSide::Light, 100), 0);
        // Out-of-range alignments are clamped.
        assert_eq!(light(500), 10);
        assert_eq!(light(-5), 35);
    }

    #[test]
    fn a_goodevil_cell_names_a_side() {
        assert_eq!(PowerSide::from_cell(Some("G")), PowerSide::Light);
        assert_eq!(PowerSide::from_cell(Some(" e ")), PowerSide::Dark);
        assert_eq!(PowerSide::from_cell(Some("-")), PowerSide::Neutral);
        assert_eq!(PowerSide::from_cell(None), PowerSide::Neutral);
    }
}
