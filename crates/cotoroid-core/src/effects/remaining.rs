// SPDX-License-Identifier: GPL-3.0-or-later

//! The effect types K1CP constructs that were counted and refused until now
//! (ADR-0026 amendment 8, `specs/effects.md` section 13). **Every number here is provisional**:
//! the Force powers and droid abilities that use these effects have no
//! research behind them yet.
//!
//! | Constructor (K1CP sites) | What it does |
//! |---|---|
//! | `EffectForcePushed` (18) | knocks the holder down: it is thrown [`PUSH_DISTANCE_MM`] away from the effect's creator along the walkmesh, and held (cannot act or move) while the effect lasts; applied as `DURATION_TYPE_INSTANT` it only moves the target |
//! | `EffectForcePushTargeted` (31) | the same from the centre it names; `nIgnoreTestDirectLine` moves the target without the walkmesh edges stopping it |
//! | `EffectForceFizzle` (14), `EffectForceResisted` (4), `EffectLightsaberThrow` (4) | cues: an `EffectApplied` event for the frontend, counted, never kept. Their gameplay (a power's cost, a resist roll, the thrown saber's damage) is the script's own effects |
//! | `EffectForceShield` (5) | absorbs damage of the types in the row's `damageflags` up to its `amount` points (`forceshields.2da`), before resistance and reduction; a `permanent` row never runs out; a spent shield ends (`Depleted`); a new shield removes any the holder has |
//! | `EffectWhirlWind` (3) | lifts and holds the holder like a state effect |
//! | `EffectBodyFuel` (1) | a lasting effect: at every combat-round reset while it lasts (each [`crate::combat::ROUND_TICKS`] of its age) the holder's ordinary Force points are refilled to its maximum; it takes no hit points. Applied as `DURATION_TYPE_INSTANT` it does nothing (counted `lasting_as_instant`) |
//! | `EffectForceBody` (KotOR II; level 0 to 2) | a lasting effect: a Force power its holder casts is paid 50, 40 or 30 per cent in hit points (`World::force_cost_split`); applied with another level it is refused and counted (`level_out_of_range`) |
//! | `EffectPsychicStatic` (1) | the holder cannot cast a Force power (`CastFailure::Silenced`; items still work) |
//! | `EffectBlasterDeflectionIncrease` (1) and `Decrease` | an item's adds to the Jedi deflection roll; a script's adds nothing in KotOR I and counts in KotOR II (`effects::deflect`) |
//! | `EffectConfused` (0) | the holder's own attacks have a 50 per cent miss chance |
//!
//! An immunity to knockdown stops a push; nothing else here has an immunity.
//! Nothing here names a module, tag, resref or power of the game.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EntityId, Position};

use super::{EffectKind, bump};
use crate::world::{World, from_mm3, to_mm3};

/// How far a push throws its target, in mm. In the original game the
/// engine's push takes a requested distance and uses 5.0 m when it is zero;
/// neither push constructor of the script language passes one.
pub const PUSH_DISTANCE_MM: i64 = 5_000;

/// One row of `forceshields.2da`: the columns the core uses. The others
/// (the per-appearance `appearance_NN` /
/// `visualeffect_NN` pairs) are not modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShieldRow {
    /// `damageflags`: the `DAMAGE_TYPE_*` bits the shield absorbs.
    pub damage_flags: i32,
    /// `amount`: the points it absorbs.
    pub amount: i32,
    /// `permanent`: it never wears out.
    pub permanent: bool,
    /// `visualeffectdef`: the `visualeffects.2da` row the shield shows while it
    /// lasts (C7 of the effects-gaps audit; KotOR.js `EffectForceShield.ts`
    /// applies it for the shield's duration). `None` for a blank or negative
    /// cell. Provisional (question 15).
    pub visual: Option<i32>,
}

/// `forceshields.2da` (content, read at module load, never saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShieldTable {
    rows: Vec<ShieldRow>,
    /// Per row: the `resistance` column (the most one hit can have taken
    /// from it; 0 or blank is no cap) and the `vulnerflags` column (damage
    /// types that drain the pool at double rate).
    limits: Vec<(i32, i32)>,
}

impl ShieldTable {
    /// The table from a parsed 2DA. A cell that is not a number reads as 0.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let cell = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .and_then(|v| v.trim().parse::<i32>().ok())
                .unwrap_or(0)
        };
        let limits = (0..table.row_count())
            .map(|row| (cell(row, "resistance").max(0), cell(row, "vulnerflags")))
            .collect();
        let rows = (0..table.row_count())
            .map(|row| ShieldRow {
                damage_flags: cell(row, "damageflags"),
                amount: cell(row, "amount"),
                permanent: cell(row, "permanent") != 0,
                visual: table
                    .cell_by_name(row, "visualeffectdef")
                    .and_then(|v| v.trim().parse::<i32>().ok())
                    .filter(|v| *v >= 0),
            })
            .collect();
        Self { rows, limits }
    }

    /// A table of known rows (tests), without caps or vulnerable types.
    #[must_use]
    pub fn from_rows(rows: Vec<ShieldRow>) -> Self {
        let limits = vec![(0, 0); rows.len()];
        Self { rows, limits }
    }

    /// Sets the per-hit cap and the double-drain damage types of a row
    /// (tests).
    #[must_use]
    pub fn with_limits(mut self, shield: i32, resistance: i32, vulnerable: i32) -> Self {
        if let Some(l) = usize::try_from(shield)
            .ok()
            .and_then(|r| self.limits.get_mut(r))
        {
            *l = (resistance.max(0), vulnerable);
        }
        self
    }

    /// A row's per-hit cap and double-drain types.
    #[must_use]
    pub fn limits(&self, shield: i32) -> (i32, i32) {
        usize::try_from(shield)
            .ok()
            .and_then(|r| self.limits.get(r))
            .copied()
            .unwrap_or((0, 0))
    }

    /// A row, `None` for a number that is not a row.
    #[must_use]
    pub fn row(&self, shield: i32) -> Option<ShieldRow> {
        usize::try_from(shield)
            .ok()
            .and_then(|r| self.rows.get(r))
            .copied()
    }

    /// The row count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl World {
    /// Installs `forceshields.2da` (module loading, tests).
    #[doc(hidden)]
    pub fn set_shield_table(&mut self, table: ShieldTable) {
        self.shields = Some(Arc::new(table));
    }

    /// The points the shield `shield` starts with (`amount`), `None` when the
    /// table or the row is missing. Presentation only (ADR-0026 amendment 34:
    /// the HUD's "points left of"); no rule reads it through here.
    #[must_use]
    pub fn shield_amount(&self, shield: i32) -> Option<i32> {
        Some(self.shields.as_deref()?.row(shield)?.amount)
    }

    /// The `visualeffects.2da` row the shield `shield` shows (C7), if its row names one.
    pub(super) fn shield_visual(&self, shield: i32) -> Option<i32> {
        self.shields.as_deref()?.row(shield)?.visual
    }

    /// Reads the row of a shield effect when it is applied: `None`, counted
    /// as `EffectForceShield:no_row`, when the table or the row is missing.
    pub(super) fn prepare_shield(&mut self, kind: EffectKind) -> Option<EffectKind> {
        let EffectKind::ForceShield { shield, .. } = kind else {
            return Some(kind);
        };
        let Some(row) = self.shields.as_deref().and_then(|t| t.row(shield)) else {
            self.count_not_applied("EffectForceShield:no_row");
            return None;
        };
        Some(EffectKind::ForceShield {
            shield,
            mask: row.damage_flags,
            remaining: row.amount.max(0),
            permanent: row.permanent,
        })
    }

    /// Passes `left` points of `damage_type` through the shields of
    /// `target`, in id order (see the module docs), without changing them:
    /// `remaining` holds what each shield has left after the parts already
    /// planned (by its index in the target's list, with its id), and is
    /// updated with what this part takes. Returns the damage left; spent
    /// shields are added to `depleted` (a shield already spent is added
    /// again, as the single pass did).
    pub(super) fn shields_take(
        &self,
        target: EntityId,
        left: i64,
        damage_type: i32,
        remaining: &mut BTreeMap<usize, (u64, i32)>,
        depleted: &mut Vec<u64>,
    ) -> i64 {
        let mut left = left;
        for (n, e) in self.effects.of(target).iter().enumerate() {
            let EffectKind::ForceShield {
                mask,
                remaining: stored,
                permanent,
                shield,
            } = e.kind
            else {
                continue;
            };
            if left <= 0 || mask & damage_type == 0 {
                continue;
            }
            if permanent {
                left = 0;
                continue;
            }
            let have = remaining.get(&n).map_or(stored, |(_, r)| *r);
            // One hit gives up at most the row's `resistance`, never more
            // than the pool holds; a vulnerable type drains the pool twice
            // over what it absorbed.
            let (cap, vulnerable) = self.shields.as_deref().map_or((0, 0), |t| t.limits(shield));
            let mut take = left.min(i64::from(have.max(0)));
            if cap > 0 {
                take = take.min(i64::from(cap));
            }
            left -= take;
            let drain = if vulnerable & damage_type != 0 {
                take * 2
            } else {
                take
            };
            let now = have.saturating_sub(i32::try_from(drain).unwrap_or(i32::MAX));
            remaining.insert(n, (e.id, now));
            if now <= 0 {
                depleted.push(e.id);
            }
        }
        left
    }

    /// Turns `id` (tests and tools only).
    #[doc(hidden)]
    pub fn test_set_facing(&mut self, id: EntityId, facing: cotoroid_protocol::Facing) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.facing = facing;
        }
    }

    /// Sets the base maximum hit points of `id` (tests and tools only).
    #[doc(hidden)]
    pub fn test_set_max_hit_points(&mut self, id: EntityId, max: i32) {
        if let Some(s) = self.sheet_mut(id) {
            s.max_hit_points = max;
        }
    }

    /// Sets hit points, Force points and the Force maximum (tests and tools
    /// only).
    #[doc(hidden)]
    pub fn test_set_points(&mut self, id: EntityId, hit_points: i32, force: i32, max_force: i32) {
        if let Some(s) = self.sheet_mut(id) {
            s.hit_points = hit_points;
            s.force_points = force;
            s.max_force_points = max_force;
        }
    }

    /// The level of the strongest `EffectForceBody` `id` holds (the highest
    /// level counts when it holds several; provisional), `None`
    /// without one. A level outside 0 to 2 (a restored effect that no
    /// constructor makes) is not counted.
    #[must_use]
    pub fn force_body_level(&self, id: EntityId) -> Option<i32> {
        self.effects
            .of(id)
            .iter()
            .filter_map(|e| match e.kind {
                EffectKind::ForceBody { level }
                    if super::kind::force_body_percent(level).is_some() =>
                {
                    Some(level)
                }
                _ => None,
            })
            .max()
    }

    /// Whether `id` is confused.
    #[must_use]
    pub fn is_confused(&self, id: EntityId) -> bool {
        self.effects
            .of(id)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Confused))
    }

    /// Whether `id` is under psychic static and cannot cast a Force power.
    #[must_use]
    pub fn is_silenced(&self, id: EntityId) -> bool {
        self.effects
            .of(id)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::PsychicStatic))
    }

    /// Throws `target` away from the push's origin (see the module docs):
    /// the creator for `EffectForcePushed`, the centre for a targeted push.
    /// A dead target, an origin on the target, and a push the walkmesh stops
    /// at once move nothing (counted).
    pub(super) fn push_effect(
        &mut self,
        target: EntityId,
        kind: EffectKind,
        creator: Option<EntityId>,
    ) {
        let (origin, ignore_line) = match kind {
            EffectKind::ForcePushTargeted {
                centre,
                ignore_line,
            } => (
                centre.map(|[x, y]| (i64::from(x), i64::from(y))),
                ignore_line,
            ),
            _ => (
                creator
                    .and_then(|c| self.entities.get(&c))
                    .map(|e| (e.position.x_mm, e.position.y_mm)),
                false,
            ),
        };
        let counted = |w: &mut Self, what: &str| {
            bump(&mut w.effects.stats.remaining, &format!("push:{what}"));
        };
        if self.is_dead(target) {
            counted(self, "dead");
            return;
        }
        let (Some((ox, oy)), Some(here)) = (origin, self.entities.get(&target).map(|e| e.position))
        else {
            counted(self, "no_origin");
            return;
        };
        let (dx, dy) = (i128::from(here.x_mm - ox), i128::from(here.y_mm - oy));
        let len = i128::try_from((dx * dx + dy * dy).unsigned_abs().isqrt()).unwrap_or(0);
        if len == 0 {
            counted(self, "no_direction");
            return;
        }
        let step = |d: i128| i64::try_from(d * i128::from(PUSH_DISTANCE_MM) / len).unwrap_or(0);
        let (sx, sy) = (step(dx), step(dy));
        let wanted = Position::new(here.x_mm + sx, here.y_mm + sy, here.z_mm);
        let to = if ignore_line {
            wanted
        } else {
            match self.walkmesh() {
                None => wanted,
                // A target that is not on the walkmesh is not moved: there is
                // nothing to test its way against.
                Some(m) => m
                    .resolve_step(to_mm3(here), sx, sy)
                    .map_or(here, |r| from_mm3(r.end)),
            }
        };
        if to == here {
            counted(self, "blocked");
            return;
        }
        // The creature travels there over half a second and stops
        // at the first body in the way (`effects::flight`).
        if self.start_push_flight(target, here, to) {
            counted(self, "moved");
        }
    }

    /// `EffectBodyFuel` at a combat-round reset: the
    /// holder's ordinary Force points are refilled to its maximum, so its
    /// current points (ordinary plus temporary) become at least the maximum
    /// plus its temporary points. No hit points are taken.
    pub(super) fn body_fuel(&mut self, target: EntityId) {
        let full = self
            .max_force(target)
            .saturating_add(self.effects.temporary_force_points(target));
        let Some(s) = self.sheet_mut(target) else {
            return;
        };
        let refilled = s.force_points < full;
        if refilled {
            s.force_points = full;
        }
        bump(
            &mut self.effects.stats.remaining,
            if refilled {
                "body_fuel:refilled"
            } else {
                "body_fuel:full"
            },
        );
    }

    /// An effect from this file acting once on `target` (an instant cue, a
    /// push applied as instant).
    pub(super) fn act_remaining(
        &mut self,
        target: EntityId,
        kind: EffectKind,
        creator: Option<EntityId>,
    ) {
        bump(&mut self.effects.stats.remaining, kind.constructor());
        match kind {
            k if k.is_push() => self.push_effect(target, k, creator),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shield_table_reads_the_three_columns_it_uses() {
        let mut t = TwoDa::new(vec![
            "label".into(),
            "damageflags".into(),
            "amount".into(),
            "permanent".into(),
            "resistance".into(),
            "visualeffectdef".into(),
        ]);
        t.push_row(vec![
            Some("a".into()),
            Some("6272".into()),
            Some("20".into()),
            Some("0".into()),
            Some("300".into()),
            Some("2045".into()),
        ]);
        t.push_row(vec![
            Some("b".into()),
            Some("x".into()),
            None,
            Some("1".into()),
            None,
            Some("-1".into()),
        ]);
        let table = ShieldTable::from_twoda(&t);
        assert_eq!(table.len(), 2);
        assert_eq!(
            table.row(0),
            Some(ShieldRow {
                damage_flags: 6272,
                amount: 20,
                permanent: false,
                visual: Some(2045)
            })
        );
        assert_eq!(
            table.row(1),
            Some(ShieldRow {
                damage_flags: 0,
                amount: 0,
                permanent: true,
                visual: None
            }),
            "a bad or empty cell reads as 0, and a negative look is none"
        );
        assert_eq!(table.row(2), None);
        assert_eq!(table.row(-1), None);
        assert!(ShieldTable::default().is_empty());
    }
}
