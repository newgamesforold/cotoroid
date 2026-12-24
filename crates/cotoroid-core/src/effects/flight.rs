// SPDX-License-Identifier: GPL-3.0-or-later

//! The flight of a pushed creature (provisional; seen in a scene
//! where a captive pulls a guard to
//! her).
//!
//! The end point of a push is known from the original game (the creature's position
//! plus [`PUSH_DISTANCE_MM`] away from the push's origin, adjusted by the
//! walkmesh unless the script bypasses it) and leaves the movement that
//! follows unspecified. Before this module the core put the creature at the
//! end point in one tick, which a frontend draws as the creature vanishing
//! and appearing up to 5 m away. Now:
//!
//! - the creature travels in a straight line from where it stood to the end
//!   point over [`PUSH_FLIGHT_TICKS`] ticks, the first step in the tick of the
//!   push and the last [`PUSH_FLIGHT_TICKS`]` - 1` ticks later, one
//!   `EntityMoved` a tick;
//! - the flight stops where the creature's body would first touch the body of
//!   another live creature in the way (a creature it touched already is
//!   passed), whether or not the walkmesh is bypassed: a creature thrown at
//!   another does not pass through it;
//! - it stops in the same way at a **closed door** and at a **placeable**
//!   (the footprints of [`crate::blocking`]), whether or not the walkmesh is
//!   bypassed: the floor of the area runs on under a closed door, so the
//!   walkmesh alone lets a creature be thrown through one into a room nobody
//!   can enter. A footprint the creature stands
//!   inside does not hold it (the rule of a walking step); one its body
//!   already touches stops it only when its centre would cross it. A wall of
//!   the area walkmesh is met as before: the end point is the walking step's,
//!   slid along the wall;
//! - a script jump, a transition or any other teleport ends the flight where
//!   it stands; so does the creature leaving the world.
//!
//! These rules are our design, not research: the speed (5 m in half a
//! second) and the stops. Nothing here names a module,
//! tag, resref or power of the game.
//!
//! [`PUSH_DISTANCE_MM`]: super::remaining::PUSH_DISTANCE_MM

use cotoroid_protocol::{CoreEvent, EntityId, Position};
use serde::{Deserialize, Serialize};

use super::bump;
use crate::blocking::Footprint;
use crate::locomotion::Locomotion;
use crate::world::World;

/// Provisional: the ticks a push takes from start to end point
/// (half a second at 60 Hz, 10 m/s over the full 5 m).
pub const PUSH_FLIGHT_TICKS: u64 = 30;

/// The step, in mm, at which the path of a flight is tested for bodies.
const BODY_PROBE_MM: i64 = 50;

/// A pushed creature on its way (saved: a save in the half second of a push
/// restores the rest of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushFlight {
    /// Where the creature stood when it was pushed.
    pub from: Position,
    /// The end point (after the walkmesh and the body stop).
    pub to: Position,
    /// The tick of the push (the first step).
    pub start: u64,
}

impl PushFlight {
    /// The position of the flight `step` steps in (1 is the push's own tick;
    /// [`PUSH_FLIGHT_TICKS`] and later is the end point).
    #[must_use]
    pub fn at_step(&self, step: u64) -> Position {
        if step >= PUSH_FLIGHT_TICKS {
            return self.to;
        }
        let lerp = |a: i64, b: i64| {
            let d = i128::from(b - a) * i128::from(step) / i128::from(PUSH_FLIGHT_TICKS);
            a + i64::try_from(d).unwrap_or(0)
        };
        Position::new(
            lerp(self.from.x_mm, self.to.x_mm),
            lerp(self.from.y_mm, self.to.y_mm),
            lerp(self.from.z_mm, self.to.z_mm),
        )
    }
}

/// The squared distance between two points in the plane.
fn dist2(a: [i64; 2], b: [i64; 2]) -> i128 {
    let dx = i128::from(a[0] - b[0]);
    let dy = i128::from(a[1] - b[1]);
    dx * dx + dy * dy
}

impl World {
    /// Starts the flight of `target` from `here` to `to` (see the module
    /// docs): the end point is cut short at the first body in the way, the
    /// creature stops walking and takes the first step now. Returns whether
    /// it moves at all.
    pub(super) fn start_push_flight(
        &mut self,
        target: EntityId,
        here: Position,
        to: Position,
    ) -> bool {
        let (to, stopped_by) = self.cut_at_first_obstacle(target, here, to);
        if let Some(what) = stopped_by {
            bump(
                &mut self.effects.stats.remaining,
                &format!("push:stopped_by_{what}"),
            );
        }
        if to == here {
            bump(&mut self.effects.stats.remaining, "push:body_stop_at_once");
            return false;
        }
        self.replace_locomotion(target, Locomotion::Idle, None);
        let flight = PushFlight {
            from: here,
            to,
            start: self.tick().0,
        };
        self.effects.flights.insert(target, flight);
        self.place_in_flight(target, flight.at_step(1));
        if PUSH_FLIGHT_TICKS <= 1 {
            self.effects.flights.remove(&target);
        }
        true
    }

    /// The flight phase: before movement, every creature in flight takes its
    /// step; a flight whose creature is gone is dropped.
    pub(crate) fn push_flight_phase(&mut self) {
        if self.effects.flights.is_empty() {
            return;
        }
        let now = self.tick().0;
        let flights: Vec<(EntityId, PushFlight)> = self
            .effects
            .flights
            .iter()
            .map(|(id, f)| (*id, *f))
            .collect();
        for (id, flight) in flights {
            if !self.entities.contains_key(&id) {
                self.effects.flights.remove(&id);
                continue;
            }
            let step = now.saturating_sub(flight.start).saturating_add(1);
            if let Some(e) = self.entities.get_mut(&id) {
                e.locomotion = Locomotion::Idle;
            }
            self.place_in_flight(id, flight.at_step(step));
            if step >= PUSH_FLIGHT_TICKS {
                self.effects.flights.remove(&id);
                bump(&mut self.effects.stats.remaining, "push:landed");
            }
        }
    }

    /// Ends the flight of `id`, if any, where it stands (a teleport).
    pub(crate) fn end_push_flight(&mut self, id: EntityId) {
        if self.effects.flights.remove(&id).is_some() {
            bump(&mut self.effects.stats.remaining, "push:flight_cut");
        }
    }

    /// The flights in progress (tests and tools).
    #[must_use]
    pub fn push_flights(&self) -> &std::collections::BTreeMap<EntityId, PushFlight> {
        &self.effects.flights
    }

    /// Moves `id` to `to` without ending its flight, snapped to the walkmesh
    /// height where the point is on it.
    fn place_in_flight(&mut self, id: EntityId, to: Position) {
        let tick = self.tick();
        let snapped = self
            .walkmesh()
            .and_then(|w| w.snap(crate::world::to_mm3(to)))
            .map_or(to, crate::world::from_mm3);
        let Some(e) = self.entities.get_mut(&id) else {
            return;
        };
        let from = e.position;
        if from == snapped {
            return;
        }
        e.position = snapped;
        self.out.push(CoreEvent::EntityMoved {
            tick,
            entity: id,
            from,
            to: snapped,
        });
    }

    /// The last point of `here -> to`, probed every [`BODY_PROBE_MM`], at
    /// which `target`'s body touches neither another live creature's body
    /// that it did not touch at `here`, nor a closed door or a placeable (see
    /// the module docs); and what stopped it, `None` for a free flight.
    fn cut_at_first_obstacle(
        &self,
        target: EntityId,
        here: Position,
        to: Position,
    ) -> (Position, Option<&'static str>) {
        let own = self.body_radius_mm(target).unwrap_or(0);
        let start = [here.x_mm, here.y_mm];
        let bodies: Vec<([i64; 2], i128)> = self
            .entities
            .iter()
            .filter(|(id, _)| **id != target)
            .filter_map(|(id, e)| {
                let r = self.body_radius_mm(*id)?;
                let at = [e.position.x_mm, e.position.y_mm];
                let reach = i128::from(own + r);
                (dist2(start, at) >= reach * reach).then_some((at, reach * reach))
            })
            .collect();
        // The footprints that can stop it, each with the distance the
        // creature's centre keeps from it: its radius, or nothing for a
        // footprint its body touches already.
        let index = self.blocking_index();
        let walls: Vec<(&Footprint, i64)> = index.map_or_else(Vec::new, |index| {
            let (active, _) = self.blocking_context(index);
            index
                .footprints()
                .iter()
                .zip(active)
                .filter(|(f, active)| *active && !f.contains(start))
                .map(|(f, _)| {
                    let touching = f.near_segment(start, start, own);
                    (f, if touching { 0 } else { own })
                })
                .collect()
        });
        if bodies.is_empty() && walls.is_empty() {
            return (to, None);
        }
        let (dx, dy) = (to.x_mm - here.x_mm, to.y_mm - here.y_mm);
        let len = i64::try_from((dist2([dx, dy], [0, 0]).unsigned_abs()).isqrt()).unwrap_or(0);
        if len == 0 {
            return (to, None);
        }
        let steps = (len + BODY_PROBE_MM - 1) / BODY_PROBE_MM;
        let point = |k: i64| {
            let f = |a: i64, d: i64| {
                a + i64::try_from(i128::from(d) * i128::from(k) / i128::from(steps)).unwrap_or(0)
            };
            Position::new(
                f(here.x_mm, dx),
                f(here.y_mm, dy),
                f(here.z_mm, to.z_mm - here.z_mm),
            )
        };
        let mut last = here;
        for k in 1..=steps {
            let p = point(k);
            let (from, at) = ([last.x_mm, last.y_mm], [p.x_mm, p.y_mm]);
            if walls.iter().any(|(f, r)| f.near_segment(from, at, *r)) {
                return (last, Some("footprint"));
            }
            if bodies.iter().any(|(c, reach2)| dist2(at, *c) < *reach2) {
                return (last, Some("body"));
            }
            last = p;
        }
        (to, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flight_moves_in_equal_steps_and_ends_on_its_point() {
        let f = PushFlight {
            from: Position::new(0, 0, 0),
            to: Position::new(3_000, -1_500, 60),
            start: 10,
        };
        assert_eq!(f.at_step(0), f.from);
        assert_eq!(f.at_step(1), Position::new(100, -50, 2));
        assert_eq!(f.at_step(15), Position::new(1_500, -750, 30));
        assert_eq!(f.at_step(PUSH_FLIGHT_TICKS), f.to);
        assert_eq!(f.at_step(PUSH_FLIGHT_TICKS + 5), f.to);
    }
}
