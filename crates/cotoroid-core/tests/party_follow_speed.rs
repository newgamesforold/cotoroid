// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A following member's speed scales with its distance to
//! the leader (0.9 / 1.2 / 1.5), and a follower stranded off the walkable
//! mesh within 5 m goes back onto it. Synthetic module (room 0 is a flat
//! 6 x 4 m grid; the whole mesh is 12 m long, so the 15 m band is checked on
//! the pure scale function).

use crate::party_common::*;

use cotoroid_core::{FOLLOW_FAR_MM, FOLLOW_NEAR_MM, FOLLOW_SNAP_MM, follow_scaled_speed};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, LeaderCause, Position};

fn tagged(tag: &str, at: [f32; 3]) -> (cotoroid_core::World, EntityId) {
    let mut m = module();
    add_creature(&mut m, tag, at);
    let mut w = load(&m);
    let e = by_tag(&w, tag);
    w.party_add_member(2, e).expect("joins");
    (w, e)
}

/// The XY distance each of `n` ticks moved `e`.
fn steps(w: &mut cotoroid_core::World, e: EntityId, n: usize) -> Vec<i64> {
    let mut prev = at(w, e);
    let mut out = Vec::new();
    for _ in 0..n {
        w.step(&[]);
        let now = at(w, e);
        out.push(ground(prev, now));
        prev = now;
    }
    out
}

#[test]
fn the_scale_has_three_bands() {
    let o = Position::new(0, 0, 0);
    let run = 100;
    let d = |mm: i64| follow_scaled_speed(run, Position::new(mm, 0, 5_000), o);
    assert_eq!(d(0), 90);
    assert_eq!(d(FOLLOW_NEAR_MM - 1), 90);
    assert_eq!(d(FOLLOW_NEAR_MM), 120);
    assert_eq!(d(FOLLOW_FAR_MM - 1), 120);
    assert_eq!(d(FOLLOW_FAR_MM), 150);
    assert_eq!(d(40_000), 150);
}

#[test]
fn a_mid_distance_follower_runs_at_one_point_two_times_its_speed() {
    let (mut w, b) = tagged("PA_F", [5.5, 3.5, 0.0]);
    let run = w.gait_speeds(b).expect("speeds").run_mm_per_tick;
    assert!(ground(at(&w, b), at(&w, player())) > 1_000);
    let s = steps(&mut w, b, 22);
    // After the start-up ramp (12 ticks) the straight run is 1.2 x run.
    let want = run * 12 / 10;
    for (i, step) in s.iter().enumerate().skip(13).take(6) {
        assert!((step - want).abs() <= 2, "tick {i}: {step} vs {want}");
    }
}

#[test]
fn the_leader_is_never_scaled() {
    let mut m = module();
    catalogue(&mut m);
    let mut w = load(&m);
    let b = w
        .party_add_member(2, by_tag(&w, B.0))
        .map(|()| by_tag(&w, B.0));
    assert!(b.is_ok());
    let run = w.gait_speeds(player()).expect("speeds").run_mm_per_tick;
    w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(5_500, 3_500, 0),
        },
    )]);
    let s = steps(&mut w, player(), 20);
    let top = s.iter().copied().max().unwrap();
    assert!(top <= run + 2, "leader stepped {top} > run {run}");
}

#[test]
fn a_follower_stranded_within_five_metres_snaps_back() {
    let (mut w, b) = tagged("PA_F", [-2.0, 1.0, 0.0]);
    let off = at(&w, b);
    assert!(
        w.walkmesh()
            .unwrap()
            .locate_walkable([-2_000, 1_000, 0])
            .is_none()
    );
    let events = w.step(&[]).0;
    let now = at(&w, b);
    assert_ne!(now, off, "moved");
    assert!(
        w.walkmesh()
            .unwrap()
            .locate_walkable([
                i32::try_from(now.x_mm).unwrap(),
                i32::try_from(now.y_mm).unwrap(),
                i32::try_from(now.z_mm).unwrap()
            ])
            .is_some(),
        "back on the mesh at {now:?}"
    );
    assert!(ground(off, now) <= FOLLOW_SNAP_MM + 10);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityMoved { entity, .. } if *entity == b))
    );
    assert_eq!(w.party().stats().follow_snaps, 1);
}

#[test]
fn a_follower_stranded_farther_than_five_metres_stays() {
    let (mut w, b) = tagged("PA_F", [-8.0, 1.0, 0.0]);
    let off = at(&w, b);
    run(&mut w, 5);
    assert_eq!(at(&w, b), off);
    assert_eq!(w.party().stats().follow_snaps, 0);
}

#[test]
fn a_stranded_leader_is_not_snapped() {
    let (mut w, b) = tagged("PA_F", [-2.0, 1.0, 0.0]);
    // Take the lead before the first tick.
    assert_eq!(w.party_set_leader(b, LeaderCause::Command), Ok(true));
    let off = at(&w, b);
    run(&mut w, 3);
    assert_eq!(at(&w, b), off);
}

/// No snap while a conversation is open; it comes once
/// the conversation ends.
#[test]
fn a_stranded_follower_waits_for_the_conversation_to_end() {
    use crate::dialogue_common::{
        DLG, bytes, cmd as dcmd, select, start_from_creature, two_step, until_awaiting,
    };
    let mut m = module();
    add_creature(&mut m, "PA_F", [-2.0, 1.0, 0.0]);
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script("syn_start", start_from_creature(DLG));
    m.on_module_load("syn_start");
    let mut w = load(&m);
    let (_, snap) = until_awaiting(&mut w, 600);
    let node = snap.dialogue.as_ref().expect("a dialogue").node;
    let b = by_tag(&w, "PA_F");
    w.party_add_member(2, b).expect("joins");
    let off = at(&w, b);
    run(&mut w, 30);
    assert_eq!(at(&w, b), off, "held in the conversation");
    assert_eq!(w.party().stats().follow_snaps, 0);
    w.step(&[dcmd(1, select(node, 1))]);
    run(&mut w, 2);
    assert_ne!(at(&w, b), off, "snapped once it ended");
    assert_eq!(w.party().stats().follow_snaps, 1);
}
