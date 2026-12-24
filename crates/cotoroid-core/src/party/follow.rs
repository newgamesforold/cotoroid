// SPDX-License-Identifier: GPL-3.0-or-later

//! The party phase of the tick (ADR-0027 decisions 2 and 3): a dead leader
//! hands over, and every non-leader member with nothing else to do follows
//! the leader. It runs after the action phase and before movement, so a
//! path planned now is walked now. It is a no-op for a party of one.
//!
//! # The follow default
//!
//! The original's members trail the leader; their own scripts (heartbeat,
//! perception, combat rounds) decide everything else. The core therefore
//! supplies only the default: a member follows while it has **no queued
//! action**, is alive and commandable, solo mode is off and no conversation
//! is in progress, and its locomotion is idle or its own follow path. It
//! sets out when it is farther than [`FOLLOW_START_MM`] from the leader and
//! walks a path to its **formation point**, a spot behind the leader
//! ([`FORMATION_BACK_MM`]) and to one side ([`FORMATION_SIDE_MM`], left for
//! the first member, right for the second). A following member replans every
//! [`FOLLOW_REPLAN_TICKS`] ticks (staggered by member index) so the path
//! tracks the leader, and stops as soon as it is within [`FOLLOW_STOP_MM`].
//! When the formation point is off the walkable mesh or not connected, the
//! member walks to the leader's own position instead; when that fails too it
//! stays where it is and the attempt is counted.
//!
//! Every number is **provisional**: the references disagree
//! (reone 5.0, KotOR.js 5 with a 1.5 offset, xoreos 1.0 for the follow
//! distance), and none of it is evidence about the original.
//!
//! Nothing here reads a clock or draws a random number.

use cotoroid_protocol::{EntityId, FaceClass, LeaderCause, PlayContext, Position};

use super::bump;
use crate::angle::unit_vector;
use crate::locomotion::{Locomotion, MoveCause};
use crate::world::{World, from_mm3, to_mm3};

/// A member sets out when it is farther than this (millimetres, ground
/// distance) from the leader. **Provisional**.
pub const FOLLOW_START_MM: i64 = 3_500;

/// A following member stops as soon as it is within this distance of the
/// leader. **Provisional**.
pub const FOLLOW_STOP_MM: i64 = 2_000;

/// How far behind the leader a member's formation point is. **Provisional**
pub const FORMATION_BACK_MM: i64 = 2_500;

/// How far to the side of the leader's line a member's formation point is
/// (left for the first member, right for the second). **Provisional**
pub const FORMATION_SIDE_MM: i64 = 1_200;

/// A following member replans every this many ticks (half a second).
/// **Provisional**.
pub const FOLLOW_REPLAN_TICKS: u64 = 30;

/// The formation point of the `index`-th non-leader member (0-based, in
/// join order) behind a leader at `leader` looking along `facing`.
#[must_use]
pub fn formation_point(
    leader: Position,
    facing: cotoroid_protocol::Facing,
    index: usize,
) -> Position {
    let side: i64 = if index.is_multiple_of(2) { -1 } else { 1 };
    offset_point(leader, facing, FORMATION_BACK_MM, side * FORMATION_SIDE_MM)
}

/// The point `back` millimetres behind and `right` millimetres to the right
/// of `from`, for a heading `facing` (negative values go the other way).
#[must_use]
pub fn offset_point(
    from: Position,
    facing: cotoroid_protocol::Facing,
    back: i64,
    right: i64,
) -> Position {
    let (fx, fy) = unit_vector(facing);
    // Right of the heading: (fy, -fx).
    let scale = |v: i64, mm: i64| -> i64 {
        i64::try_from((i128::from(v) * i128::from(mm)) >> 30).unwrap_or(0)
    };
    Position::new(
        from.x_mm - scale(fx, back) + scale(fy, right),
        from.y_mm - scale(fy, back) - scale(fx, right),
        from.z_mm,
    )
}

fn ground_dist2(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    dx * dx + dy * dy
}

/// Ground distance below which a follower slows to [`FOLLOW_NEAR_NUM`] /
/// [`FOLLOW_SCALE_DEN`] of its run speed.
pub const FOLLOW_NEAR_MM: i64 = 1_000;

/// Ground distance from which a follower runs at 1.5 times its speed.
pub const FOLLOW_FAR_MM: i64 = 15_000;

/// The longest way, in millimetres, a stranded follower is put back onto the
/// walkable mesh (5.0 units).
pub const FOLLOW_SNAP_MM: i64 = 5_000;

const FOLLOW_SCALE_DEN: i64 = 10;
const FOLLOW_NEAR_NUM: i64 = 9;
const FOLLOW_MID_NUM: i64 = 12;
const FOLLOW_FAR_NUM: i64 = 15;

/// The speed a following member moves at, given its unscaled run speed, its
/// place and the leader's: 0.9 times under 1.0 m, 1.2 times
/// from 1.0 m up to 15.0 m, 1.5 times from 15.0 m. Ground distance, integer
/// maths (the product rounds down).
#[must_use]
pub fn follow_scaled_speed(speed: i64, at: Position, leader: Position) -> i64 {
    let d2 = ground_dist2(at, leader);
    let num = if d2 < i128::from(FOLLOW_NEAR_MM) * i128::from(FOLLOW_NEAR_MM) {
        FOLLOW_NEAR_NUM
    } else if d2 < i128::from(FOLLOW_FAR_MM) * i128::from(FOLLOW_FAR_MM) {
        FOLLOW_MID_NUM
    } else {
        FOLLOW_FAR_NUM
    };
    speed.saturating_mul(num) / FOLLOW_SCALE_DEN
}

/// The point of the 2-D segment `a..b` closest to `p`, rounded to the
/// millimetre.
fn closest_on_segment(p: [i64; 2], a: [i64; 2], b: [i64; 2]) -> [i64; 2] {
    let (abx, aby) = (i128::from(b[0] - a[0]), i128::from(b[1] - a[1]));
    let len2 = abx * abx + aby * aby;
    if len2 == 0 {
        return a;
    }
    let t = (i128::from(p[0] - a[0]) * abx + i128::from(p[1] - a[1]) * aby).clamp(0, len2);
    let at = |s: i64, d: i128| -> i64 {
        let half = len2 / 2;
        let off = (d * t + if d * t >= 0 { half } else { -half }) / len2;
        s + i64::try_from(off).unwrap_or(0)
    };
    [at(a[0], abx), at(a[1], aby)]
}

fn dist2_2d(a: [i64; 2], b: [i64; 2]) -> i128 {
    let dx = i128::from(a[0] - b[0]);
    let dy = i128::from(a[1] - b[1]);
    dx * dx + dy * dy
}

impl World {
    /// The walkable point nearest to `at` within `max_mm` (ground distance),
    /// at the walkmesh height there, or `None` when there is none. Ties go to
    /// the lowest face, then the first edge. The point is nudged 10 mm into
    /// its face so rounding cannot leave it just outside.
    fn nearest_walkable_within(&self, at: Position, max_mm: i64) -> Option<Position> {
        let mesh = self.walkmesh()?;
        let p = [at.x_mm, at.y_mm];
        let max2 = i128::from(max_mm) * i128::from(max_mm);
        let mut best: Option<(i128, [i64; 2], [i64; 2])> = None;
        for face in 0..u32::try_from(mesh.face_count()).unwrap_or(u32::MAX) {
            if mesh.face_class(face) != Some(FaceClass::Walkable) {
                continue;
            }
            let Some(c) = mesh.face_corners(face) else {
                continue;
            };
            let c2 = c.map(|v| [i64::from(v[0]), i64::from(v[1])]);
            let centroid = [
                (c2[0][0] + c2[1][0] + c2[2][0]) / 3,
                (c2[0][1] + c2[1][1] + c2[2][1]) / 3,
            ];
            for e in 0..3 {
                let q = closest_on_segment(p, c2[e], c2[(e + 1) % 3]);
                let d2 = dist2_2d(p, q);
                if d2 <= max2 && best.is_none_or(|(b, _, _)| d2 < b) {
                    best = Some((d2, q, centroid));
                }
            }
        }
        let (_, q, centroid) = best?;
        // 10 mm toward the face's centroid (less when it is nearer).
        let (dx, dy) = (centroid[0] - q[0], centroid[1] - q[1]);
        let len = i64::try_from(i128::from(dx * dx + dy * dy).isqrt()).unwrap_or(0);
        let step = |d: i64| if len > 10 { d * 10 / len } else { d };
        let nudged = [q[0] + step(dx), q[1] + step(dy)];
        let wanted = [
            i32::try_from(nudged[0]).ok()?,
            i32::try_from(nudged[1]).ok()?,
            to_mm3(at)[2],
        ];
        mesh.snap(wanted).map(from_mm3)
    }

    /// A follower stranded off the walkable mesh goes back to the nearest
    /// walkable point within [`FOLLOW_SNAP_MM`]; beyond that it stays.
    /// The leader and the dead are left alone. A jump, so
    /// the frontend snaps (`EntityMoved`).
    ///
    /// **Not built:** a second recovery, a warp when a blocked path
    /// outlasts the forced-follow timeout. The research gives no timeout
    /// value (timeout unknown), so none is invented.
    fn snap_stranded_followers(&mut self) {
        // Not during a conversation; a stranded follower
        // is put back when it ends.
        if matches!(self.control.context(), PlayContext::Conversation { .. }) {
            return;
        }
        let leader = self.control.leader();
        let stranded: Vec<(EntityId, Position)> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| Some(*m) != leader && !self.is_dead(*m))
            .filter_map(|m| {
                let at = self.entities.get(&m)?.position;
                let mesh = self.walkmesh()?;
                mesh.locate_walkable(to_mm3(at))
                    .is_none()
                    .then_some((m, at))
            })
            .collect();
        for (m, at) in stranded {
            if let Some(to) = self.nearest_walkable_within(at, FOLLOW_SNAP_MM) {
                self.teleport(m, to, None);
                self.party.stats.follow_snaps += 1;
            }
        }
    }
}

impl World {
    /// The party phase (module docs). A no-op for a party of one.
    pub(crate) fn party_phase(&mut self) {
        // The party selection screen: the exit script of one that closed,
        // and the opening of one that waits (ADR-0027 amendment 1).
        self.party_screen_phase();
        if self.control.party().len() < 2 {
            return;
        }
        self.leader_succession();
        // (ADR-0056 phase 3) Smart party tactics: idle companions join the
        // party's fight (nothing with Classic).
        self.tactics_join_phase();
        // (ADR-0030 amendment 15) Idle companions join the leader's bash.
        self.bash_join_phase();
        self.snap_stranded_followers();
        self.follow_members();
    }

    /// A dead leader hands the lead to the first living member in join
    /// order. With nobody alive nothing changes.
    fn leader_succession(&mut self) {
        let Some(leader) = self.control.leader() else {
            return;
        };
        if !self.is_dead(leader) {
            return;
        }
        let next = self
            .control
            .party()
            .iter()
            .copied()
            .find(|m| *m != leader && !self.is_dead(*m));
        if let Some(next) = next {
            let _ = self.party_set_leader(next, LeaderCause::Succession);
        }
    }

    /// Why member `m` does not follow now, if it does not.
    pub(super) fn follow_hold(
        &self,
        m: EntityId,
        solo: bool,
        conversation: bool,
    ) -> Option<&'static str> {
        if solo {
            return Some("solo");
        }
        if conversation {
            return Some("conversation");
        }
        if self.is_dead(m) {
            return Some("dead");
        }
        if !self.commandable(m) {
            return Some("not_commandable");
        }
        // (ADR-0056 phase 4) A companion holding in a retreat stays put.
        if self.safety_holds(m) {
            return Some("retreat");
        }
        let queued = self
            .script
            .as_ref()
            .and_then(|s| s.objects.get(&m))
            .is_some_and(|o| !o.actions.is_empty());
        queued.then_some("queue")
    }

    fn follow_members(&mut self) {
        let Some(leader) = self.control.leader() else {
            return;
        };
        let Some((leader_at, leader_facing)) = self.placement(leader) else {
            return;
        };
        let solo = self.control.solo();
        let conversation = !matches!(self.control.context(), PlayContext::World);
        let tick = self.tick.0;
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != leader)
            .collect();
        for (i, m) in members.into_iter().enumerate() {
            let Some(e) = self.entities.get(&m) else {
                continue;
            };
            let at = e.position;
            let following = e.locomotion.cause() == Some(MoveCause::Follow);
            let idle = matches!(e.locomotion, Locomotion::Idle);
            if let Some(reason) = self.follow_hold(m, solo, conversation) {
                bump(&mut self.party.stats.follow_held, reason);
                if following {
                    self.stop_follow(m);
                }
                continue;
            }
            if !idle && !following {
                // Another order moves it (a script's move, a tool command).
                bump(&mut self.party.stats.follow_held, "other_movement");
                continue;
            }
            let d2 = ground_dist2(at, leader_at);
            if following && d2 <= i128::from(FOLLOW_STOP_MM) * i128::from(FOLLOW_STOP_MM) {
                self.stop_follow(m);
                self.party.stats.follow_stops += 1;
                continue;
            }
            let stagger = u64::try_from(i).unwrap_or(0).saturating_mul(11);
            let due = tick.saturating_add(stagger) % FOLLOW_REPLAN_TICKS == 0;
            let far = d2 > i128::from(FOLLOW_START_MM) * i128::from(FOLLOW_START_MM);
            if (idle && far) || (following && due) {
                self.plan_follow(m, i, leader_at, leader_facing, following);
            }
        }
    }

    /// Plans member `m`'s path to its formation point (or the leader's own
    /// position) and starts it, silently (no `PathPlanned`: the follow
    /// default is not an order a frontend draws).
    fn plan_follow(
        &mut self,
        m: EntityId,
        index: usize,
        leader_at: Position,
        leader_facing: cotoroid_protocol::Facing,
        following: bool,
    ) {
        let target = formation_point(leader_at, leader_facing, index);
        let planned = match self.plan_move_party(m, target) {
            Ok(p) => Ok(p),
            Err(_) => {
                self.party.stats.follow_fallbacks += 1;
                self.plan_move_party(m, leader_at)
            }
        };
        match planned {
            Ok(p) => {
                self.party.stats.follow_plans += 1;
                self.replace_locomotion(
                    m,
                    Locomotion::Path {
                        corners: p.corners,
                        goal: p.goal,
                        cause: MoveCause::Follow,
                        walk: false,
                    },
                    None,
                );
            }
            Err(_) => {
                self.party.stats.follow_unreachable += 1;
                if following {
                    self.stop_follow(m);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::Facing;

    #[test]
    fn the_formation_is_behind_and_to_the_sides() {
        let at = Position::new(10_000, 10_000, 0);
        // Facing 0 looks along +Y: behind is -Y, the right side is +X.
        let left = formation_point(at, Facing(0), 0);
        let right = formation_point(at, Facing(0), 1);
        assert_eq!(
            left,
            Position::new(10_000 - FORMATION_SIDE_MM, 10_000 - FORMATION_BACK_MM, 0)
        );
        assert_eq!(
            right,
            Position::new(10_000 + FORMATION_SIDE_MM, 10_000 - FORMATION_BACK_MM, 0)
        );
        // A half turn mirrors both through the leader.
        let half = formation_point(at, Facing(Facing::QUARTER_TURN * 2), 0);
        assert_eq!(
            half,
            Position::new(10_000 + FORMATION_SIDE_MM, 10_000 + FORMATION_BACK_MM, 0)
        );
    }

    #[test]
    fn the_thresholds_leave_room_to_stop_before_starting_again() {
        const { assert!(FOLLOW_STOP_MM < FOLLOW_START_MM) };
        let at = Position::new(0, 0, 0);
        let p = formation_point(at, Facing(0), 0);
        let d2 = ground_dist2(p, at);
        // A member standing on its formation point is not far enough away
        // to set out again.
        assert!(d2 < i128::from(FOLLOW_START_MM) * i128::from(FOLLOW_START_MM));
    }
}
