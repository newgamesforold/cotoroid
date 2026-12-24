// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe-location resolution (ADR-0015 amendment 18): where a
//! creature made by `CreateObject`, or moved by a `JumpTo*`, stands when the
//! point it was given is taken or cannot be stood on.
//!
//! * The requested point is tested first; when it is walkable,
//!   unoccupied and not inside a closed door or a placeable, it is the
//!   answer. Otherwise square rings around it are searched, from
//!   [`RING_STEP_MM`] out to the caller's search radius, one ring every
//!   [`RING_STEP_MM`], with candidates [`RING_STEP_MM`] apart along each ring
//!   ([`ring_offsets`]); each candidate's height is snapped to the walkmesh,
//!   and the first one that is walkable, unoccupied and reachable from the
//!   requested point wins; reachable round the placeables too, with the
//!   creature's blocking radius (ADR-0015 amendment 19). The spacing and the order along a ring are
//!   Cotoroid's (equivalent to the original, not identical): nearest first,
//!   ties counter-clockwise from east.
//! * `CreateObject` searches [`CREATE_SEARCH_MM`]; when nothing is
//!   free it places the creature on the requested point anyway.
//! * `JumpToLocation`, `ActionJumpToLocation`, `JumpToObject` and
//!   `ActionJumpToObject` search [`JUMP_SEARCH_MM`]; when nothing is free the
//!   jump fails and the creature stays.
//! * A point is occupied when it is closer than the sum of two
//!   personal spaces (`appearance.2da` `perspace`, [`placement_radius_mm`])
//!   to a live creature, or when it lies in an active footprint (a closed
//!   door, a placeable).
//! * Creatures that overlap at rest stay where they are: nothing
//!   here runs except at a create or a jump.
//! * A moved creature keeps the facing it was given.
//!
//! **Not built:** the party placement on module entry and on a leader
//! jump (5 m); party members keep their formation rule. Whether a
//! creature is incapacitated is not tested: only the dead stop occupying a
//! point. Encounter spawns keep their own placement (ADR-0053).

use cotoroid_protocol::{EntityId, EntityKind, Position};

use crate::blocking::body_radius_mm;
use crate::world::{World, from_mm3, to_mm3};

/// The search radius of `CreateObject`, millimetres.
pub const CREATE_SEARCH_MM: i64 = 20_000;
/// The search radius of the `JumpTo*` routines, millimetres.
pub const JUMP_SEARCH_MM: i64 = 20_000;
/// The distance between two rings, and between two candidates on a ring,
/// millimetres (the first ring has radius 1.0).
pub const RING_STEP_MM: i64 = 1_000;
/// The least ring step a game that steps by personal space uses,
/// millimetres (a bound on the work of one failed search).
pub const MIN_RING_STEP_MM: i64 = 500;
/// How many candidates of one placement may need a walk round the placeables
/// before the rest whose walkmesh path runs into one count as unreachable
/// (each such test is a bounded grid search, [`crate::detour`]).
pub const PLACEMENT_DETOURS: u32 = 16;

/// A creature's personal space for placement, millimetres: the
/// appearance's `perspace`, else the blocking radius ([`body_radius_mm`]:
/// `creperspace`, `hitradius`) when the row has no `perspace`; `0` without
/// a row.
#[must_use]
pub fn placement_radius_mm(rules: &cotoroid_rules::RulesTables, appearance: i32) -> i64 {
    let per_space = cotoroid_rules::AppearanceId::from_cell(appearance)
        .and_then(|id| rules.appearances.get(id))
        .and_then(|row| row.per_space_x1000)
        .filter(|v| *v > 0);
    per_space.map_or_else(|| body_radius_mm(rules, appearance), i64::from)
}

/// What a walking body keeps from the edges of the floor, the placeables and
/// the closed doors, millimetres (ADR-0015 amendments 24 and 26): as
/// [`placement_radius_mm`], but a `perspace` counts as it is, however large.
#[must_use]
pub fn walking_room_mm(rules: &cotoroid_rules::RulesTables, appearance: i32) -> i64 {
    cotoroid_rules::AppearanceId::from_cell(appearance)
        .and_then(|id| rules.appearances.get(id))
        .and_then(|row| row.per_space_x1000)
        .filter(|v| *v > 0)
        .map_or_else(|| body_radius_mm(rules, appearance), i64::from)
}

/// The candidate offsets of ring `n` (1-based, half-size `n` ×
/// [`RING_STEP_MM`]): the points of the square's outline [`RING_STEP_MM`]
/// apart, `8n` of them, nearest the centre first, ties counter-clockwise from
/// east (+x). Empty for ring 0.
#[must_use]
pub fn ring_offsets(n: i64) -> Vec<[i64; 2]> {
    ring_offsets_stepped(n, RING_STEP_MM)
}

/// [] with  millimetres between rings and between
/// candidates on a ring (a step of [] gives ).
#[must_use]
pub fn ring_offsets_stepped(n: i64, step: i64) -> Vec<[i64; 2]> {
    if n <= 0 || step <= 0 {
        return Vec::new();
    }
    let mut points = Vec::new();
    for i in -n..=n {
        for j in -n..=n {
            if i.abs() == n || j.abs() == n {
                points.push([i * step, j * step]);
            }
        }
    }
    // Counter-clockwise angle from east, as an integer-free order: the
    // quadrant, then the cross product within it.
    let half = |p: &[i64; 2]| u8::from(!(p[1] > 0 || (p[1] == 0 && p[0] > 0)));
    points.sort_by(|a, b| {
        let da = a[0] * a[0] + a[1] * a[1];
        let db = b[0] * b[0] + b[1] * b[1];
        da.cmp(&db)
            .then_with(|| half(a).cmp(&half(b)))
            .then_with(|| (b[0] * a[1]).cmp(&(a[0] * b[1])))
    });
    points
}

impl World {
    /// The personal space of `id` for placement, millimetres: `0` for an
    /// entity that is not a live creature or has no appearance row.
    pub(crate) fn placement_radius_of(&self, id: EntityId) -> i64 {
        let Some(e) = self.entities.get(&id) else {
            return 0;
        };
        if !matches!(e.kind, EntityKind::Player | EntityKind::Creature) {
            return 0;
        }
        match (e.sheet.as_ref(), self.rules()) {
            (Some(sheet), Some(rules)) if !sheet.is_dead() => {
                placement_radius_mm(rules, sheet.appearance)
            }
            _ => 0,
        }
    }

    /// What `id` keeps from walls, placeables and closed doors when it walks
    /// ([`walking_room_mm`]), millimetres: `0` for an entity that is not a
    /// creature or has no appearance row.
    pub(crate) fn walking_room_of(&self, id: EntityId) -> i64 {
        match (
            self.entities.get(&id).and_then(|e| e.sheet.as_ref()),
            self.rules(),
        ) {
            (Some(sheet), Some(rules)) => walking_room_mm(rules, sheet.appearance),
            _ => 0,
        }
    }

    /// The personal space of a creature with appearance `appearance` that
    /// does not exist yet, millimetres.
    pub(crate) fn placement_radius_for(&self, appearance: i32) -> i64 {
        self.rules()
            .map_or(0, |rules| placement_radius_mm(rules, appearance))
    }

    /// The blocking body radius of a creature with appearance `appearance`
    /// ([`body_radius_mm`]), millimetres: `0` without a row.
    pub(crate) fn body_radius_for(&self, appearance: i32) -> i64 {
        self.rules()
            .map_or(0, |rules| body_radius_mm(rules, appearance))
    }

    /// Where a creature of personal space `radius` stands when asked to stand
    /// at `at`: `at` itself, snapped to the walkmesh, when it is
    /// free, else the first free reachable candidate within `search_mm`, else
    /// `None`. `mover` (the creature moving, if it exists) never occupies a
    /// point for itself. `body` is its blocking radius, with which a candidate
    /// must be reachable round the placeables, as the creature walks. Without a walkmesh only the bodies are tested and
    /// heights are left as they are.
    #[must_use]
    pub(crate) fn safe_location(
        &self,
        mover: Option<EntityId>,
        radius: i64,
        body: i64,
        at: Position,
        search_mm: i64,
    ) -> Option<Position> {
        let bodies: Vec<([i64; 2], i64)> = self
            .entities
            .keys()
            .filter(|id| Some(**id) != mover)
            .filter_map(|id| {
                let r = self.placement_radius_of(*id);
                let e = self.entities.get(id)?;
                (r > 0).then_some(([e.position.x_mm, e.position.y_mm], r))
            })
            .collect();
        let footprints: Vec<&crate::blocking::Footprint> =
            self.blocking_index().map_or_else(Vec::new, |index| {
                index
                    .footprints()
                    .iter()
                    .filter(|f| self.footprint_active(f))
                    .collect()
            });
        let occupied = |p: Position| {
            bodies.iter().any(|(q, r)| {
                let dx = i128::from(p.x_mm - q[0]);
                let dy = i128::from(p.y_mm - q[1]);
                let reach = i128::from(radius + r);
                dx * dx + dy * dy < reach * reach
            }) || footprints.iter().any(|f| f.contains([p.x_mm, p.y_mm]))
        };
        let mesh = self.walkmesh();
        let start = mesh.and_then(|m| m.snap(to_mm3(at)));
        // Reachable means walkable round the placeables too, with the
        // creature's body: a point behind a cage's
        // bars is not reachable from inside it. A placeable that holds `at`
        // itself does not count (a creature put inside a crate walks out of
        // it, as the blocking rule lets it).
        let index = self.blocking_index();
        let active: Vec<bool> = index.map_or_else(Vec::new, |index| {
            index
                .footprints()
                .iter()
                .map(|f| self.footprint_active(f) && !f.contains([at.x_mm, at.y_mm]))
                .collect()
        });
        let own = [crate::blocking::Body {
            id: mover.unwrap_or(EntityId::new(u32::MAX, u32::MAX)),
            at: [at.x_mm, at.y_mm],
            radius: body.max(1),
        }];
        let gate =
            index.map(|index| crate::blocking::Blockers::new(index, &active, &own, own[0].id));
        let detours = std::cell::Cell::new(0_u32);
        let stand = |p: Position| -> Option<Position> {
            let snapped = match mesh {
                Some(m) => from_mm3(m.snap(to_mm3(p))?),
                None => p,
            };
            if occupied(snapped) {
                return None;
            }
            if let (Some(m), Some(s)) = (mesh, start)
                && snapped != from_mm3(s)
            {
                let path = m.find_path(s, to_mm3(snapped)).ok()?;
                let corners: Vec<Position> = path.corners.iter().copied().map(from_mm3).collect();
                if let Some(gate) = gate.as_ref()
                    && crate::detour::path_blocked(gate, from_mm3(s), &corners)
                {
                    // Each walk round is a bounded grid search; so is how
                    // many one placement runs.
                    if detours.get() >= PLACEMENT_DETOURS {
                        return None;
                    }
                    detours.set(detours.get() + 1);
                    crate::detour::detour(m, gate, from_mm3(s), &corners)?;
                }
            }
            Some(snapped)
        };
        if let Some(p) = stand(at) {
            return Some(p);
        }
        let step = self.ring_step_mm(radius);
        let rings = search_mm / step;
        (1..=rings).find_map(|n| {
            ring_offsets_stepped(n, step)
                .into_iter()
                .find_map(|[dx, dy]| stand(Position::new(at.x_mm + dx, at.y_mm + dy, at.z_mm)))
        })
    }

    /// The first point `usable` accepts within `radius_mm` of `at`, on the
    /// square rings of [`ring_offsets`] (1.0 m apart, nearest first), `at`
    /// itself first; `None` when there is none. The search of an arrival
    /// whose point cannot be stood on (ADR-0012 amendment 42).
    pub(crate) fn nearest_usable(
        at: Position,
        radius_mm: i64,
        usable: impl Fn(Position) -> Option<Position>,
    ) -> Option<Position> {
        if let Some(p) = usable(at) {
            return Some(p);
        }
        (1..=radius_mm / RING_STEP_MM).find_map(|n| {
            ring_offsets(n)
                .into_iter()
                .find_map(|[dx, dy]| usable(Position::new(at.x_mm + dx, at.y_mm + dy, at.z_mm)))
        })
    }

    /// The distance between two search rings, and between two candidates on
    /// a ring, for a creature of personal space `radius`: the personal space
    /// where the game steps by it (`GameTraits::placement_steps_by_personal_space`,
    /// ADR-0015 amendment 35), but never under [`MIN_RING_STEP_MM`] so a
    /// slim body does not cost a search of thousands of points; else
    /// [`RING_STEP_MM`].
    fn ring_step_mm(&self, radius: i64) -> i64 {
        if self.game.traits().placement_steps_by_personal_space {
            radius.max(MIN_RING_STEP_MM)
        } else {
            RING_STEP_MM
        }
    }

    /// Moves creature `id` to the free point nearest `to` by the jump rule:
    /// the jump fails, and `id` stays, when there is none
    /// within [`JUMP_SEARCH_MM`].
    pub(crate) fn jump_safely(
        &mut self,
        id: EntityId,
        to: Position,
        facing: Option<cotoroid_protocol::Facing>,
    ) {
        let creature = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, EntityKind::Player | EntityKind::Creature));
        if !creature {
            self.teleport(id, to, facing);
            return;
        }
        let radius = self.placement_radius_of(id);
        let body = self
            .entities
            .get(&id)
            .and_then(|e| e.sheet.as_ref())
            .map_or(0, |s| self.body_radius_for(s.appearance));
        match self.safe_location(Some(id), radius, body, to, JUMP_SEARCH_MM) {
            Some(p) => {
                if p.x_mm != to.x_mm || p.y_mm != to.y_mm {
                    self.objects.stats.jumps_moved_off += 1;
                }
                self.teleport(id, p, facing);
            }
            None => self.objects.stats.jumps_failed += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_ring_is_eight_points_nearest_first_counter_clockwise_from_east() {
        let ring = ring_offsets(1);
        assert_eq!(
            ring,
            vec![
                [1_000, 0],
                [0, 1_000],
                [-1_000, 0],
                [0, -1_000],
                [1_000, 1_000],
                [-1_000, 1_000],
                [-1_000, -1_000],
                [1_000, -1_000],
            ]
        );
    }

    #[test]
    fn ring_offsets_stepped_scale_with_the_step() {
        assert_eq!(ring_offsets_stepped(2, RING_STEP_MM), ring_offsets(2));
        let wide = ring_offsets_stepped(2, 750);
        assert_eq!(wide.len(), 16);
        assert!(wide.iter().all(|p| p[0].abs().max(p[1].abs()) == 1_500));
        assert_eq!(wide[0], [1_500, 0], "nearest first, east first");
        assert!(ring_offsets_stepped(1, 0).is_empty());
    }

    #[test]
    fn ring_n_has_8n_points_on_its_square() {
        for n in 1..=5 {
            let ring = ring_offsets(n);
            assert_eq!(ring.len(), usize::try_from(8 * n).unwrap());
            assert!(
                ring.iter()
                    .all(|p| p[0].abs().max(p[1].abs()) == n * RING_STEP_MM)
            );
        }
        assert!(ring_offsets(0).is_empty());
    }
}
