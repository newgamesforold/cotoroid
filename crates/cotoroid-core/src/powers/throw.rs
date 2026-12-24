// SPDX-License-Identifier: GPL-3.0-or-later

//! Thrown items: the throw's line, release and flight (ADR-0030
//! amendment 4).
//! Every number here is **provisional**.
//!
//! # The throw
//!
//! A *thrown* cast is an item's cast of a hostile power (`hostilesetting`
//! 1 in `spells.2da`): a grenade, however it is aimed (at a creature, a
//! door, a placeable by `UseItem`; at a floor point by `UseItemAt`).
//!
//! * **The line.** A throw at an *object* needs a clear line from the
//!   thrower ([`World::throw_line_clear`], the sight rule of ADR-0024: walls
//!   and closed doors block it); in range behind an obstacle the thrower walks
//!   round to get a line, or the throw fails `Unreachable`. A throw at a
//!   *floor point* checks only the distance (the power's range) and the
//!   facing before release: no line, no walk-round.
//! * **Release and flight.** The item action nominally takes 1,500 ms.
//!   Release is processed 700 ms after the start when the thrower is nearer
//!   the aim than 10 m, else 800 ms. At release the distance `D` from the
//!   thrower to the resolved target position is measured and the impact is
//!   scheduled `1000 D / (2 + 3 ln D)` ms later ([`flight_ms`]), at that
//!   position even if the target moves on. The flight is not a physical
//!   contact: the deadline is the rule.
//! * **The unit.** One unit (or charge) is spent when the release is
//!   processed, not at the impact. A target that has become invalid before
//!   the release leaves the item unspent; nothing refunds it afterwards.
//! * **The blast.** The content's impact script finds the creatures
//!   in its shape and applies its effects to them. A grenade's blast does
//!   not touch doors or placeables (the engine adds nothing of its own).
//!
//! Nothing here names an item, tag, power or script of the game.

use cotoroid_protocol::{EntityId, Position};

use super::{CastAction, CastTarget, PowerRow};
use crate::script::Shape;
use crate::world::World;

/// One search of an impact script: shape, size (mm), centre, origin.
pub(crate) type BlastShape = (Shape, i64, Position, Position);

/// The shapes an impact script searched (transient: reset before and read
/// right after the run; never saved). The preview (`Query::PowerArea`) reads
/// it.
#[derive(Debug, Clone, Default)]
pub(crate) struct BlastRecord {
    /// The shapes the run searched.
    pub shapes: Vec<BlastShape>,
}

/// Below this distance (mm) release is at [`NEAR_RELEASE_MS`].
pub(crate) const NEAR_RANGE_MM: i64 = 10_000;
/// Release below [`NEAR_RANGE_MM`], ms after the start.
pub(crate) const NEAR_RELEASE_MS: i64 = 700;
/// Release at or beyond [`NEAR_RANGE_MM`], ms after the start.
pub(crate) const FAR_RELEASE_MS: i64 = 800;
/// **Provisional.** The flight formula's denominator is not positive for
/// 0.5 m < D < 1 m or so and the curve is not monotone below 1.5 m, so
/// distances under 1 m fly as 1 m does (500 ms).
const MIN_FLIGHT_MM: i64 = 1_000;
/// **Provisional.** Beyond this the distance is capped (the range of a
/// throw is 28 m; this only keeps the arithmetic in range).
const MAX_FLIGHT_MM: i64 = 200_000;

const Q: u32 = 30;
const ONE: i64 = 1 << Q;
/// `ln 2` in Q30.
const LN2_Q30: i64 = 744_261_118;

/// `ln(d_mm / 1000)` in Q30 for `d_mm >= 1000`: integers only, so every
/// platform agrees (no `f64::ln`, whose last bit is the platform's libm's).
/// Range reduction to `[1, 2)`, then `ln m = 2 atanh((m-1)/(m+1))`, a series
/// whose error here is below 1e-7.
fn ln_ratio_q30(d_mm: i64) -> i64 {
    let mut m = (i128::from(d_mm.max(MIN_FLIGHT_MM)) << Q) / 1000;
    let mut k = 0i64;
    while m >= i128::from(2 * ONE) {
        m >>= 1;
        k += 1;
    }
    let m = i64::try_from(m).unwrap_or(ONE);
    let z = ((m - ONE) << Q) / (m + ONE);
    let z2 = (z * z) >> Q;
    let mut term = z;
    let mut sum = 0i64;
    let mut n = 1i64;
    while n <= 13 {
        sum += term / n;
        term = (term * z2) >> Q;
        n += 2;
    }
    k * LN2_Q30 + 2 * sum
}

/// The flight of a thrown item over `d_mm`: `1000 D / (2 + 3 ln D)`
/// milliseconds for `D` metres, in integer arithmetic (a distance under 1 m
/// counts as 1 m, see [`MIN_FLIGHT_MM`]; the result is whole milliseconds,
/// rounded down).
#[must_use]
pub fn flight_ms(d_mm: i64) -> u64 {
    let d = d_mm.clamp(MIN_FLIGHT_MM, MAX_FLIGHT_MM);
    let denom = 2 * ONE + 3 * ln_ratio_q30(d);
    let ms = (i128::from(d) << Q) / i128::from(denom.max(1));
    u64::try_from(ms).unwrap_or(0)
}

/// The flight in ticks, at least one (see [`flight_ms`]).
#[must_use]
pub fn flight_ticks(d_mm: i64) -> u64 {
    super::ms_to_ticks(i64::try_from(flight_ms(d_mm)).unwrap_or(i64::MAX))
}

/// The tick count from the start of the item action to the release.
#[must_use]
pub fn release_ticks(d_mm: i64) -> u64 {
    super::ms_to_ticks(if d_mm < NEAR_RANGE_MM {
        NEAR_RELEASE_MS
    } else {
        FAR_RELEASE_MS
    })
}

/// The distance between two positions, mm (integers).
pub(crate) fn distance_mm(a: Position, b: Position) -> i64 {
    let (dx, dy, dz) = (
        i128::from(a.x_mm - b.x_mm),
        i128::from(a.y_mm - b.y_mm),
        i128::from(a.z_mm - b.z_mm),
    );
    let sq = dx * dx + dy * dy + dz * dz;
    let mut x = i128::from(i64::try_from(sq).unwrap_or(i64::MAX).isqrt());
    while x * x > sq {
        x -= 1;
    }
    i64::try_from(x).unwrap_or(i64::MAX)
}

impl World {
    /// Whether a cast is a thrown item: an item's cast of a ranged hostile
    /// power.
    pub(crate) fn is_thrown(a: &CastAction, row: Option<&PowerRow>) -> bool {
        a.item.is_some() && row.is_some_and(|r| r.hostile && r.range_mm.is_some())
    }

    /// Whether the line of a throw is clear (see the module docs). Always
    /// true for a cast that is not a thrown item, for a throw at a floor
    /// point (distance and facing only), or in a world without a
    /// sight index.
    pub(crate) fn throw_line_clear(
        &self,
        actor: EntityId,
        a: &CastAction,
        row: Option<&PowerRow>,
    ) -> bool {
        if !Self::is_thrown(a, row) {
            return true;
        }
        match a.target {
            CastTarget::Object(t) => t == actor || self.line_of_sight(actor, t).unwrap_or(true),
            CastTarget::Location(_) => true,
        }
    }

    /// Clears the record before an impact script runs.
    pub(crate) fn begin_blast_record(&mut self) {
        self.powers.blast = BlastRecord::default();
    }

    /// Notes a search of the running impact script.
    pub(crate) fn note_blast_shape(&mut self, shape: BlastShape) {
        if self.running_spell().is_some() {
            self.powers.blast.shapes.push(shape);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_at_the_researched_distance_is_608_ms() {
        assert_eq!(flight_ms(3_509), 608);
    }

    #[test]
    fn flight_is_clamped_below_one_metre() {
        assert_eq!(flight_ms(1_000), 500);
        assert_eq!(flight_ms(0), 500);
        assert_eq!(flight_ms(800), 500);
    }

    #[test]
    fn flight_at_28_metres() {
        // 28000 / (2 + 3 ln 28) = 2334 ms.
        let ms = flight_ms(28_000);
        assert!((2_333..=2_335).contains(&ms), "{ms}");
    }

    #[test]
    #[allow(clippy::cast_precision_loss, clippy::disallowed_methods)]
    fn flight_tracks_f64_within_a_millisecond() {
        for d in (1_000..60_000).step_by(137) {
            let m = d as f64 / 1000.0;
            let want = 1000.0 * m / (2.0 + 3.0 * m.ln());
            let got = flight_ms(d) as f64;
            assert!((want - got).abs() < 1.5, "{d}: {want} vs {got}");
        }
    }

    #[test]
    fn release_is_700_ms_near_and_800_far() {
        assert_eq!(release_ticks(9_999), 42);
        assert_eq!(release_ticks(10_000), 48);
    }

    #[test]
    fn distance_is_exact() {
        let a = Position::new(0, 0, 0);
        assert_eq!(distance_mm(a, Position::new(3_000, 4_000, 0)), 5_000);
        assert_eq!(distance_mm(a, a), 0);
    }
}
