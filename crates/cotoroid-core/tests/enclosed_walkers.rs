// SPDX-License-Identifier: GPL-3.0-or-later

//! Walkers that placeables shut in (ADR-0015 amendment 38, `specs/movement.md`
//! section 12) on the synthetic module: who stands inside bars that not even
//! its middle gets out of does not set off to a place outside. Whoever walks
//! up to the bars from outside is not affected, nor is one who still gets
//! out. Nothing here comes from game content.
//!
//! Room 0 is `0..6 x 0..4 m` with a wall at `x = 3..4 m`, `y < 3 m`. The cage
//! stands at (1.5, 1.5) m.

use crate::combat_common;
use crate::control_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::World;
use cotoroid_core::interact::TALK_RANGE_MM;
use cotoroid_core::synthetic::WALL_MATERIAL;
use cotoroid_formats::gff::Value;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{CoreEvent, DefaultAction, EntityId, Position, QueueMode, RejectReason};

use control_common::{cmd, move_intent, only_result, rejected};
use interact_common::{creature, interact, move_object, player, plc, queued_action, until_outcome};
use perception_common::{surfacemat, twoda};
use scripts_common::{E, TestModule, act, d, tag};

/// The middle of the cage, metres.
const CAGE: (f32, f32) = (1.5, 1.5);
/// The middle of the cage, millimetres.
const CAGE_MM: (i64, i64) = (1_500, 1_500);
/// The inner sides of the bars, millimetres from the middle.
const INSIDE_MM: i64 = 600;

type Slab = (f32, f32, f32, f32);

/// Four walls of bars round a square of 1.2 m, with nothing in the middle.
const BARS: [Slab; 4] = [
    (-0.7, -0.7, 0.7, -0.6),
    (-0.7, 0.6, 0.7, 0.7),
    (-0.7, -0.6, -0.6, 0.6),
    (0.6, -0.6, 0.7, 0.6),
];

/// The same with a gap of 0.2 m in the northern side: too narrow for the
/// body and for the way of 0.3 m that is looked for, but not for its middle.
const BARS_WITH_A_GAP: [Slab; 5] = [
    (-0.7, -0.7, 0.7, -0.6),
    (-0.7, 0.6, -0.1, 0.7),
    (0.1, 0.6, 0.7, 0.7),
    (-0.7, -0.6, -0.6, 0.6),
    (0.6, -0.6, 0.7, 0.6),
];

/// The solid faces of `slabs` `(x0, y0, x1, y1)` metres, one metre high.
fn bars(slabs: &[Slab]) -> Vec<u8> {
    let mut w = Walkmesh::new(WalkmeshKind::Object);
    for &(x0, y0, x1, y1) in slabs {
        let base = u32::try_from(w.vertices.len()).expect("vertices");
        for z in [0.0, 1.0] {
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                w.vertices.push([x, y, z]);
            }
        }
        for f in [
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
            [4, 5, 6],
            [4, 6, 7],
        ] {
            w.push_face(f.map(|v| v + base), WALL_MATERIAL);
        }
    }
    w.to_bytes().expect("pwk")
}

/// `m` with the bars of `slabs`, the creature at `caged` and the player
/// entering at `entry` (metres), and bodies of 0.35 m.
fn caged(mut m: TestModule, slabs: &[Slab], caged: (f32, f32), entry: (f32, f32)) -> TestModule {
    m.file("surfacemat.2da", surfacemat());
    m.file(
        "appearance.2da",
        twoda(
            &["label", "modeltype", "race", "modela", "creperspace"],
            &[&["syn", "F", "syn_mc", "****", "0.35"]],
        ),
    );
    m.file("syn_mp.pwk", bars(slabs));
    move_object(&mut m, "Placeable List", 0, CAGE.0, CAGE.1);
    move_object(&mut m, "Creature List", 0, caged.0, caged.1);
    m.set("module.ifo", "Mod_Entry_X", Value::Float(entry.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(entry.1));
    m
}

fn at(w: &World, id: EntityId) -> Position {
    w.placement(id).expect("entity").0
}

fn in_the_cage(p: Position) -> bool {
    (p.x_mm - CAGE_MM.0).abs() < INSIDE_MM && (p.y_mm - CAGE_MM.1).abs() < INSIDE_MM
}

/// Whether talking to the creature starts its conversation, and how long the
/// player walked for it.
fn talk(w: &mut World) -> Option<u64> {
    let (mut events, _) = w.step(&[cmd(1, interact(creature(), QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    events.extend(until_outcome(w, action, 3_000));
    events.iter().find_map(|e| match e {
        CoreEvent::InteractionCompleted {
            action: a,
            act: DefaultAction::Talk,
            approach_ticks,
            ..
        } if *a == action => Some(*approach_ticks),
        _ => None,
    })
}

#[test]
fn someone_behind_bars_is_walked_up_to_and_talked_to() {
    let m = caged(interact_common::module(), &BARS, CAGE, (5.5, 0.5));
    let mut w = interact_common::load(&m);
    assert_eq!(w.blocking_index().map(|i| i.len()), Some(1), "the cage");
    let ticks = talk(&mut w).expect("the talk is carried out");
    assert!(ticks > 0, "the player walked");
    let (here, there) = (at(&w, player()), at(&w, creature()));
    let (dx, dy) = (here.x_mm - there.x_mm, here.y_mm - there.y_mm);
    assert!(dx * dx + dy * dy <= TALK_RANGE_MM.pow(2));
    assert!(!in_the_cage(here));
}

#[test]
fn someone_behind_bars_does_not_set_off_to_a_fight_and_still_talks() {
    let m = caged(combat_common::module(), &BARS, CAGE, (5.5, 0.5));
    let mut w = combat_common::load(&m, 0);
    let start = at(&w, creature());
    w.queue_reciprocal_attack_for_test(creature(), player());
    for _ in 0..600 {
        w.step(&[]);
        assert_eq!(at(&w, creature()), start, "it stays where it stands");
    }

    let m = caged(interact_common::module(), &BARS, CAGE, (5.5, 0.5));
    let mut w = interact_common::load(&m);
    w.test_follow_object(creature(), player(), 500);
    for _ in 0..600 {
        w.step(&[]);
        assert_eq!(at(&w, creature()), start, "it stays where it stands");
    }
    assert!(talk(&mut w).is_some(), "and is talked to");
}

#[test]
fn an_order_out_of_the_bars_is_refused_and_one_within_them_is_not() {
    let m = caged(interact_common::module(), &BARS, (5.5, 3.5), CAGE);
    let mut w = interact_common::load(&m);
    let start = at(&w, player());
    let (events, _) = w.step(&[cmd(1, move_intent(player(), 2_800, 1_500))]);
    assert_eq!(only_result(&events), rejected(RejectReason::Unreachable));
    for _ in 0..120 {
        w.step(&[]);
    }
    assert_eq!(at(&w, player()), start);

    w.step(&[cmd(2, move_intent(player(), 1_600, 1_700))]);
    for _ in 0..120 {
        w.step(&[]);
    }
    assert_ne!(at(&w, player()), start, "there is room for a step");
    assert!(in_the_cage(at(&w, player())));
}

#[test]
fn whoever_gets_out_with_its_middle_only_still_gets_out() {
    let m = caged(
        interact_common::module(),
        &BARS_WITH_A_GAP,
        (5.5, 3.5),
        CAGE,
    );
    let mut w = interact_common::load(&m);
    w.step(&[cmd(1, move_intent(player(), 1_500, 3_300))]);
    for _ in 0..600 {
        w.step(&[]);
    }
    let here = at(&w, player());
    assert!(here.y_mm > 2_800, "still in the cage: {here:?}");
}

#[test]
fn whoever_is_freed_sets_off() {
    let mut m = caged(interact_common::module(), &BARS, (5.5, 3.5), CAGE);
    m.script(
        "syn_free",
        vec![d(
            "DelayCommand",
            vec![
                E::F(2.0),
                act(vec![d("DestroyObject", vec![tag("SYN_PLC")])]),
            ],
        )],
    )
    .on_module_load("syn_free");
    let mut w = interact_common::load(&m);
    let (events, _) = w.step(&[cmd(1, move_intent(player(), 2_800, 1_500))]);
    assert_eq!(only_result(&events), rejected(RejectReason::Unreachable));
    for _ in 0..180 {
        w.step(&[]);
    }
    w.step(&[cmd(2, move_intent(player(), 2_800, 1_500))]);
    for _ in 0..300 {
        w.step(&[]);
    }
    assert!(!in_the_cage(at(&w, player())), "it walks out");
}

#[test]
fn what_is_in_reach_through_the_bars_is_still_walked_to() {
    // Talking reaches 4 m. No place in the cage is that near to the first.
    let m = caged(interact_common::module(), &BARS, (5.9, 3.7), (1.05, 1.05));
    let mut w = interact_common::load(&m);
    let (a, b) = (at(&w, player()), at(&w, creature()));
    assert!((a.x_mm - b.x_mm).pow(2) + (a.y_mm - b.y_mm).pow(2) > TALK_RANGE_MM.pow(2));
    assert!(talk(&mut w).is_none(), "not from anywhere in the cage");

    let m = caged(interact_common::module(), &BARS, (5.7, 1.2), (1.05, 1.5));
    let mut w = interact_common::load(&m);
    let (a, b) = (at(&w, player()), at(&w, creature()));
    assert!((a.x_mm - b.x_mm).pow(2) + (a.y_mm - b.y_mm).pow(2) > TALK_RANGE_MM.pow(2));
    assert!(talk(&mut w).is_some(), "a step nearer is near enough");
    assert!(in_the_cage(at(&w, player())));
}

#[test]
fn a_companion_behind_bars_still_tries_to_get_to_the_leader() {
    let m = caged(interact_common::module(), &BARS, CAGE, (5.5, 0.5));
    let mut w = interact_common::load(&m);
    let start = at(&w, creature());
    w.party_add_member(1, creature()).expect("joins");
    for _ in 0..300 {
        w.step(&[]);
    }
    let here = at(&w, creature());
    assert_ne!(here, start, "it goes as far as it can");
    assert!(in_the_cage(here));
}

#[test]
fn whoever_is_behind_bars_walks_up_to_them_to_break_them() {
    // The bars belong to an object that stands 2.1 m north of the player,
    // outside of them and beyond the 2 m that a bare hand reaches.
    let beyond = BARS.map(|(x0, y0, x1, y1)| (x0, y0 - 2.1, x1, y1 - 2.1));
    let mut m = caged(use_common::module(), &beyond, (5.5, 3.5), CAGE);
    use_common::locked_container(&mut m);
    move_object(&mut m, "Placeable List", 0, CAGE.0, CAGE.1 + 2.1);
    let mut w = use_common::load(&m);
    let start = at(&w, player());
    let (events, _) = w.step(&[cmd(1, move_intent(player(), 1_500, 3_600))]);
    assert_eq!(only_result(&events), rejected(RejectReason::Unreachable));
    w.step(&[cmd(2, use_common::bash(plc()))]);
    let mut events = Vec::new();
    for _ in 0..600 {
        events.extend(w.step(&[]).0);
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::AttackResolved { target, .. } if *target == plc())),
        "it strikes the bars"
    );
    assert_ne!(at(&w, player()), start, "from a step nearer");
}
