// SPDX-License-Identifier: GPL-3.0-or-later

//! Door, placeable and creature blocking (ADR-0015 amendment 4,
//! `specs/movement.md` section 7) on the synthetic module: a closed door
//! stops a steer and a path and opening it frees both, a placeable stops a
//! walk, two creatures cannot overlap, the approach of `Interact` and
//! `Attack` still reaches its range, a mover that starts inside a blocker
//! can leave, and the runs are deterministic. Nothing here comes from game
//! content.
//!
//! The synthetic module: the door is at (6.0, 2.0) m turned a quarter turn,
//! so its closed walkmesh is a wall on the line `x = 6 m` from `y = 1 m` to
//! `y = 3 m`; room 0 is `0..6 x 0..4 m` with a wall of non-walkable squares
//! at `x = 3..4 m`, `y < 3 m`; the first placeable is at (1.5, 3.5) m.

use crate::combat_common;
use crate::control_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::synthetic::{SYNTHETIC_AREA, WALL_MATERIAL};
use cotoroid_core::{BlockerKind, GIVE_UP_TICKS, Locomotion, World, determinism_hash};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{
    AttackEndReason, CoreCommand, CoreEvent, EntityId, Gait, Position, QueueMode,
};

use control_common::{EAST, NORTH, WEST, cmd, idle, move_intent, player, steer};
use perception_common::{module, surfacemat, twoda};
use scripts_common::{TestModule, h};

const NORTH_EAST: u16 = 57_344;

fn creature() -> EntityId {
    EntityId::new(h::CREATURE, 0)
}

fn door() -> EntityId {
    EntityId::new(h::DOOR, 0)
}

fn plc() -> EntityId {
    EntityId::new(h::PLC, 0)
}

/// `appearance.2da` with the creature personal space `creperspace` in the
/// first (only) row: every creature of the synthetic module uses row 0.
fn appearance_with(creperspace: &str) -> Vec<u8> {
    twoda(
        &["label", "modeltype", "race", "modela", "creperspace"],
        &[&["syn", "F", "syn_mc", "****", creperspace]],
    )
}

/// The synthetic module with the player entering at `(x, y)` metres and
/// creature bodies of radius `radius_m` metres.
fn base(entry: (f32, f32), radius_m: &str) -> TestModule {
    let mut m = module();
    m.file("surfacemat.2da", surfacemat());
    m.file("appearance.2da", appearance_with(radius_m));
    m.set("module.ifo", "Mod_Entry_X", Value::Float(entry.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(entry.1));
    m
}

fn locked(m: &mut TestModule) {
    m.set("syn_d.utd", "Locked", Value::Byte(1));
}

/// Sets `label` on the GIT entry `index` of `list`.
fn set_git(m: &mut TestModule, list: &str, index: usize, label: &str, value: Value) {
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut g = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    let f = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == list)
        .expect("list");
    let Value::List(items) = &mut f.value else {
        panic!("not a list");
    };
    let item = items.get_mut(index).expect("entry");
    if let Some(field) = item.fields.iter_mut().find(|f| f.label == label) {
        field.value = value;
    } else {
        item.push(label, value);
    }
    m.file(&name, g.to_bytes().expect("git"));
}

fn move_git(m: &mut TestModule, list: &str, index: usize, x: f32, y: f32) {
    interact_common::move_object(m, list, index, x, y);
}

/// A closed box walkmesh `[-half, half]^2` metres, of solid faces: four
/// vertical sides and a top.
fn box_pwk(half: f32, material: u32) -> Vec<u8> {
    let mut w = Walkmesh::new(WalkmeshKind::Object);
    let (a, b) = (-half, half);
    for (x, y, z) in [
        (a, a, 0.0),
        (b, a, 0.0),
        (b, b, 0.0),
        (a, b, 0.0),
        (a, a, 1.0),
        (b, a, 1.0),
        (b, b, 1.0),
        (a, b, 1.0),
    ] {
        w.vertices.push([x, y, z]);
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
        w.push_face(f, material);
    }
    w.to_bytes().expect("pwk")
}

fn world(m: &TestModule) -> World {
    interact_common::load(m)
}

/// Holds `id` where it stands: nobody pushes it (amendment 32).
fn hold(w: &mut World, id: EntityId) {
    use cotoroid_core::EffectKind;
    use cotoroid_core::effects::StateKind;
    use cotoroid_protocol::EffectDuration;
    w.test_apply_effect(
        id,
        EffectKind::State(StateKind::Paralyze),
        EffectDuration::Permanent,
        0,
        None,
    );
}

/// [`world`] with the creature held where it stands.
fn busy_world(m: &TestModule) -> World {
    let mut w = world(m);
    hold(&mut w, creature());
    w
}

fn pos_of(w: &World, id: EntityId) -> Position {
    w.placement(id).expect("entity").0
}

fn ground(a: Position, b: Position) -> i128 {
    let (dx, dy) = (i128::from(a.x_mm - b.x_mm), i128::from(a.y_mm - b.y_mm));
    dx * dx + dy * dy
}

/// Steps with no commands, collecting the positions of `id` after each tick.
fn walk(w: &mut World, id: EntityId, ticks: u64) -> (Vec<Position>, Vec<CoreEvent>) {
    let mut positions = Vec::new();
    let mut events = Vec::new();
    for _ in 0..ticks {
        events.extend(w.step(&[]).0);
        positions.push(pos_of(w, id));
    }
    (positions, events)
}

fn opened(events: &[CoreEvent], entity: EntityId) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            CoreEvent::OpenStateChanged { entity: x, open: true, .. } if *x == entity
        )
    })
}

fn reached(events: &[CoreEvent], entity: EntityId) -> bool {
    events
        .iter()
        .any(|e| matches!(e, CoreEvent::TargetReached { entity: x, .. } if *x == entity))
}

// ---- doors --------------------------------------------------------------------

#[test]
fn the_load_report_counts_the_door_and_placeable_footprints() {
    let mut m = base((5.0, 2.0), "0.4");
    m.file("syn_mp.pwk", box_pwk(0.5, WALL_MATERIAL));
    let loaded = m.load(cotoroid_core::script::ScriptMode::Strict);
    let b = &loaded.report.blocking;
    assert_eq!(
        (b.doors, b.doors_with_mesh, b.door_faces, b.door_faces_solid),
        (1, 1, 2, 2)
    );
    assert_eq!(b.door_footprints, 1);
    // Two placeables; only the first has a model with a walkmesh.
    assert_eq!(
        (
            b.placeables,
            b.placeables_with_mesh,
            b.placeables_without_mesh
        ),
        (2, 1, 1)
    );
    assert_eq!(
        (
            b.placeable_faces,
            b.placeable_faces_solid,
            b.placeable_footprints
        ),
        (10, 10, 1)
    );
    assert_eq!(b.walkable_faces, 0);
    let index = loaded.world.blocking_index().expect("index");
    assert_eq!(index.len(), 2);
    assert_eq!(index.footprints()[0].kind, BlockerKind::Door);
    assert_eq!(
        index.footprints()[0].bounds(),
        ([6_000, 1_000], [6_000, 3_000])
    );
    assert_eq!(index.footprints()[1].kind, BlockerKind::Placeable);
    assert_eq!(
        index.footprints()[1].bounds(),
        ([1_000, 3_000], [2_000, 4_000])
    );
}

#[test]
fn a_door_without_a_walkmesh_never_blocks() {
    let mut m = base((5.0, 2.0), "0.4");
    m.remove("syn_md0.dwk");
    let mut w = world(&m);
    assert_eq!(
        w.blocking_index().map(cotoroid_core::BlockingIndex::len),
        Some(0)
    );
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 40);
    assert!(positions.last().expect("ticks").x_mm > 6_500);
    assert_eq!(w.blocking_stats().blocked[0], 0);
}

#[test]
fn a_closed_locked_door_stops_a_steer_at_its_face_adr15_a34() {
    let mut m = base((5.0, 2.0), "0.4");
    locked(&mut m);
    let mut w = world(&m);
    assert!(w.is_locked(door()));
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, events) = walk(&mut w, player(), 80);
    for p in &positions {
        assert!(p.x_mm < 6_000, "{p:?} reached the door line");
    }
    // The run steps are 75 mm once the start-up ramp is over (45b); head-on
    // at the inside of the door the body is not held at its personal space
    // (amendment 34) and stops within one step of the line.
    let last = positions.last().map(|p| p.x_mm).expect("ticks");
    assert!((5_900..=5_999).contains(&last), "{last}");
    assert!(!opened(&events, door()), "a locked door does not open");
    let stats = w.blocking_stats();
    assert!(stats.blocked[0] > 0 && stats.held[0] > 0);
    assert_eq!(stats.auto_opens, 0);
    assert_eq!(stats.steer_held, stats.held[0]);
    assert!(!w.interactable(door()).expect("door").open);
}

#[test]
fn a_steer_slants_along_a_closed_door_and_ends_beside_it() {
    let mut m = base((5.0, 2.0), "0.4");
    locked(&mut m);
    let mut w = world(&m);
    w.step(&[cmd(1, steer(player(), NORTH_EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 200);
    let last = *positions.last().expect("ticks");
    // The door is the wall x = 6 m for y in 1..3 m: nobody is ever on it.
    for p in &positions {
        assert!(
            p.x_mm < 6_000 || p.y_mm > 3_000 || p.y_mm < 1_000,
            "{p:?} is in the door"
        );
    }
    // The slide goes north along the wall and then, past its end, the
    // heading carries the player through the gap that the door leaves open
    // at y > 3 m.
    assert!(last.y_mm > 3_000, "{last:?}");
    assert!(w.blocking_stats().slid[0] > 0);
    assert!(
        last.x_mm > 6_000,
        "through the gap beside the door: {last:?}"
    );
}

/// A closed door walkmesh: one upright wall of half length `half` metres.
fn wall_dwk(half: f32) -> Vec<u8> {
    let mut w = Walkmesh::new(WalkmeshKind::Object);
    for (x, z) in [(-half, 0.0), (half, 0.0), (half, 2.0), (-half, 2.0)] {
        w.vertices.push([x, 0.0, z]);
    }
    w.push_face([0, 1, 2], WALL_MATERIAL);
    w.push_face([0, 2, 3], WALL_MATERIAL);
    w.to_bytes().expect("dwk")
}

/// Walks the player north-east into the locked door, whose closed walkmesh
/// is `half` metres to each side of y = 2 m in a doorway 4 m wide.
fn slants_into_a_locked_door(half: f32, radius: &str) -> (usize, Position) {
    let mut m = base((5.0, 2.0), radius);
    locked(&mut m);
    m.file("syn_md0.dwk", wall_dwk(half));
    let loaded = m.load(cotoroid_core::script::ScriptMode::Strict);
    let sealed = loaded.report.blocking.doors_sealed;
    let mut w = loaded.world;
    w.step(&[cmd(1, steer(player(), NORTH_EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 300);
    (sealed, *positions.last().expect("ticks"))
}

#[test]
fn nobody_slips_through_the_slit_between_a_shut_door_and_the_wall() {
    // 6 mm short of the wall at each end, as in the game's own doorways.
    let (sealed, last) = slants_into_a_locked_door(1.994, "0.4");
    assert_eq!(sealed, 1);
    assert!(last.x_mm < 6_000, "{last:?}");
    // Its personal space (0.4 m) off the wall at y = 4 m.
    assert!(last.y_mm > 3_590, "it slid to the door's end: {last:?}");
    // A gap of half a metre lets a small body through and no larger one
    // (amendment 26).
    let (sealed, last) = slants_into_a_locked_door(1.5, "0.2");
    assert_eq!(sealed, 1);
    assert!(last.x_mm > 6_000, "{last:?}");
    let (_, last) = slants_into_a_locked_door(1.5, "0.4");
    assert!(last.x_mm < 6_000, "{last:?}");
}

#[test]
fn a_path_ends_at_a_locked_door_with_a_slit_beside_it() {
    let mut m = base((5.0, 2.0), "0.4");
    locked(&mut m);
    m.file("syn_md0.dwk", wall_dwk(1.994));
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 7_000, 3_900))]);
    let (positions, events) = walk(&mut w, player(), u64::from(GIVE_UP_TICKS) + 300);
    assert!(positions.iter().all(|p| p.x_mm < 6_000));
    assert!(!reached(&events, player()));
}

#[test]
fn an_unlocked_closed_door_opens_when_walked_into() {
    let m = base((5.0, 2.0), "0.4");
    let mut w = world(&m);
    assert!(!w.is_locked(door()));
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, events) = walk(&mut w, player(), 80);
    assert!(opened(&events, door()));
    assert!(w.interactable(door()).expect("door").open);
    assert!(
        positions.last().expect("ticks").x_mm > 6_500,
        "walked on through"
    );
    assert_eq!(w.blocking_stats().auto_opens, 1);
    // The player opened it.
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::OpenStateChanged { entity, by: Some(by), .. } if *entity == door() && *by == player()
    )));
}

#[test]
fn a_door_that_is_open_at_load_blocks_nothing() {
    let mut m = base((5.0, 2.0), "0.4");
    locked(&mut m);
    set_git(&mut m, "Door List", 0, "OpenState", Value::Byte(1));
    let mut w = world(&m);
    assert!(w.interactable(door()).expect("door").open);
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 40);
    assert!(positions.last().expect("ticks").x_mm > 6_500);
    assert_eq!(w.blocking_stats().blocked[0], 0);
}

#[test]
fn a_closed_door_stops_a_path_and_the_follower_gives_up() {
    let mut m = base((5.0, 2.0), "0.4");
    locked(&mut m);
    let mut w = world(&m);
    let (events, _) = w.step(&[cmd(1, move_intent(player(), 7_000, 2_000))]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PathPlanned { .. }))
    );
    let (positions, events) = walk(&mut w, player(), u64::from(GIVE_UP_TICKS) + 200);
    for p in &positions {
        assert!(p.x_mm < 6_000, "{p:?}");
    }
    assert!(!reached(&events, player()), "the goal was not reached");
    assert_eq!(w.blocking_stats().path_give_ups, 1);
    assert!(matches!(w.locomotion(player()), Some(Locomotion::Idle)));
    // `step_blocked_by` names the door for a follower that plans its own way.
    let from = pos_of(&w, player());
    assert_eq!(
        w.step_blocked_by(player(), from, Position::new(7_000, 2_000, 0)),
        Some((door(), BlockerKind::Door))
    );
    assert_eq!(
        w.step_blocked_by(player(), from, Position::new(5_000, 0, 0)),
        None
    );
    assert_eq!(
        w.blocker_at(player(), Position::new(6_000, 2_000, 0)),
        Some((door(), BlockerKind::Door))
    );
}

#[test]
fn opening_the_door_frees_a_path() {
    let mut m = base((5.0, 2.0), "0.4");
    set_git(&mut m, "Door List", 0, "OpenState", Value::Byte(1));
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 7_000, 2_000))]);
    let (_, events) = walk(&mut w, player(), 120);
    assert!(reached(&events, player()));
    assert_eq!(pos_of(&w, player()).x_mm, 7_000);
    assert_eq!(w.blocking_stats().path_give_ups, 0);
}

#[test]
fn an_interact_opens_a_closed_door_and_the_walk_after_it_passes() {
    // The player stands 1 m from the door: `Interact` acts at once.
    let m = base((5.0, 2.0), "0.4");
    let mut w = world(&m);
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::Interact {
            actor: player(),
            target: door(),
            queue: QueueMode::Replace,
        },
    )]);
    let (_, more) = walk(&mut w, player(), 5);
    assert!(opened(&events, door()) || opened(&more, door()));
    assert_eq!(w.blocking_stats().auto_opens, 0, "opened by the action");
    w.step(&[cmd(2, move_intent(player(), 7_000, 2_000))]);
    let (_, events) = walk(&mut w, player(), 120);
    assert!(reached(&events, player()));
}

#[test]
fn a_mover_inside_a_closed_door_can_walk_out() {
    // The player enters on the door's wall line: the door never holds a mover
    // that stands in it.
    let mut m = base((6.0, 2.0), "0.4");
    locked(&mut m);
    let mut w = world(&m);
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 40);
    assert!(positions.last().expect("ticks").x_mm > 6_500);
    assert_eq!(w.blocking_stats().blocked[0], 0);
}

// ---- placeables ---------------------------------------------------------------

fn with_box() -> TestModule {
    let mut m = base((0.5, 3.5), "0.4");
    m.file("syn_mp.pwk", box_pwk(0.5, WALL_MATERIAL));
    m
}

#[test]
fn a_placeable_stops_a_steer_at_its_face_adr15_a34() {
    let mut w = world(&with_box());
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 60);
    // The box is x 1..2 m, y 3..4 m: the player (y = 3.5 m) comes at the
    // middle of its side head-on, so it is not held at its personal space
    // (amendment 34) and stops within one 75 mm step of 1 m (the start-up
    // ramp of 45b moves the lattice the steps fall on).
    let last = positions.last().map(|p| p.x_mm).expect("ticks");
    assert!((900..=999).contains(&last), "{last}");
    assert!(w.blocking_stats().blocked[1] > 0);
}

#[test]
fn a_walk_into_a_placeable_goes_round_it() {
    let mut w = world(&with_box());
    w.step(&[cmd(1, move_intent(player(), 3_000, 3_500))]);
    let (positions, events) = walk(&mut w, player(), 400);
    let inside =
        |p: &Position| (1_000..=2_000).contains(&p.x_mm) && (3_000..=4_000).contains(&p.y_mm);
    assert!(positions.iter().all(|p| !inside(p)), "never inside the box");
    // Planned round the box (ADR-0015 amendment 14), so it never bumps it.
    assert_eq!(w.blocking_stats().blocked[1], 0, "the box stopped no step");
    assert!(reached(&events, player()), "went round to the goal");
    assert_eq!(pos_of(&w, player()), Position::new(3_000, 3_500, 0));
}

#[test]
fn a_missing_placeable_walkmesh_blocks_nothing() {
    let mut m = base((0.5, 3.5), "0.4");
    m.file("syn_mp.pwk", box_pwk(0.5, 1)); // walkable material: not solid
    let mut w = world(&m);
    assert_eq!(
        w.blocking_index().map(cotoroid_core::BlockingIndex::len),
        Some(1)
    );
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 40);
    assert!(positions.last().expect("ticks").x_mm > 2_000);
}

// ---- creatures ----------------------------------------------------------------

fn two_creatures() -> TestModule {
    // The player at (0.5, 2.0), the creature at (2.0, 2.0), in the open part
    // of room 0, bodies of 0.4 m each.
    let mut m = base((0.5, 2.0), "0.4");
    move_git(&mut m, "Creature List", 0, 2.0, 2.0);
    m
}

#[test]
fn a_creature_stops_a_steer_at_the_sum_of_the_radii() {
    // Hostile: the leader walks through anything else once held.
    let mut m = two_creatures();
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    let mut w = world(&m);
    assert_eq!(w.body_radius_mm(player()), Some(400));
    assert_eq!(w.body_radius_mm(creature()), Some(400));
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 60);
    for p in &positions {
        assert!(ground(*p, there) >= 800 * 800, "{p:?}");
    }
    // The last position that keeps 800 mm from 2,000 is 1,200; the next 75 mm
    // step would be nearer (the start-up ramp of 45b moves the lattice).
    let last = positions.last().map(|p| p.x_mm).expect("ticks");
    assert!((1_126..=1_200).contains(&last), "{last}");
    assert_eq!(
        pos_of(&w, creature()),
        there,
        "the standing creature is not pushed"
    );
    assert!(w.blocking_stats().blocked[2] > 0);
}

#[test]
fn two_creatures_walking_at_each_other_pass_without_overlapping() {
    // They start 1.9 m apart and each walks to the other's side.
    let mut m = base((0.5, 2.0), "0.4");
    move_git(&mut m, "Creature List", 0, 2.4, 2.0);
    let mut w = world(&m);
    w.set_test_party(player(), vec![player(), creature()]);
    w.step(&[
        cmd(1, move_intent(player(), 2_800, 2_000)),
        cmd(2, move_intent(creature(), 200, 2_000)),
    ]);
    let mut min = i128::MAX;
    let mut reached_both = (false, false);
    for _ in 0..900 {
        let (events, _) = w.step(&[]);
        min = min.min(ground(pos_of(&w, player()), pos_of(&w, creature())));
        reached_both.0 |= reached(&events, player());
        reached_both.1 |= reached(&events, creature());
    }
    assert!(min >= 800 * 800, "closest approach {} mm", min.isqrt());
    assert_eq!(reached_both, (true, true), "both got round the other");
    assert!(w.blocking_stats().slid[2] > 0);
    assert_eq!(w.blocking_stats().path_give_ups, 0);
}

#[test]
fn a_path_follower_waits_behind_a_creature_it_cannot_pass_then_gives_up() {
    // The wall of squares leaves a lane at x 3..4 m that is 1 m wide
    // (y 3..4 m). A creature standing in it is 0.8 m from either side, so
    // nobody can pass. The creature is hostile to the player (faction 1 of
    // the synthetic repute.2da): a creature that is not would be walked
    // through (ADR-0015 amendment 9). It is at an action, so it is not
    // pushed either (amendment 32).
    let mut m = base((1.0, 3.5), "0.4");
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = busy_world(&m);
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (positions, events) = walk(&mut w, player(), 900);
    for p in &positions {
        assert!(ground(*p, there) >= 810 * 810, "{p:?}");
    }
    assert!(!reached(&events, player()));
    // A count of bumps ends it, not the three seconds of a door or a crate
    // (amendment 32).
    assert_eq!(w.blocking_stats().path_give_ups, 1);
    assert_eq!(w.blocking_stats().bumped_out, 1);
    let waited = w.blocking_stats().path_wait_ticks;
    assert!((60..120).contains(&waited), "{waited}");
    assert!(matches!(w.locomotion(player()), Some(Locomotion::Idle)));
}

#[test]
fn a_walk_ordered_again_to_the_same_spot_is_tried_afresh() {
    // The lane of the test above: the first walk is given up.
    let mut m = base((1.0, 3.5), "0.4");
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = busy_world(&m);
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    walk(&mut w, player(), 900);
    assert_eq!(w.blocking_stats().path_give_ups, 1);
    // The same order again waits its full time before it is given up too: it
    // does not end in its first tick on the count of the walk before.
    w.step(&[cmd(2, move_intent(player(), 5_500, 3_500))]);
    walk(&mut w, player(), 60);
    assert_eq!(w.blocking_stats().path_give_ups, 1);
    assert!(matches!(
        w.locomotion(player()),
        Some(Locomotion::Path { .. })
    ));
    walk(&mut w, player(), 900);
    assert_eq!(w.blocking_stats().path_give_ups, 2);
    assert!(matches!(w.locomotion(player()), Some(Locomotion::Idle)));
}

#[test]
fn the_interact_approach_still_reaches_its_range() {
    // The useable placeable at (1.5, 3.5) m has a one-metre box: the actor
    // 3.2 m away walks to within 1.5 m (the placeable range) and uses it,
    // well before the box would stop it.
    let mut m = base((0.5, 0.5), "0.4");
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    m.file("syn_mp.pwk", box_pwk(0.5, WALL_MATERIAL));
    let mut w = world(&m);
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::Interact {
            actor: player(),
            target: plc(),
            queue: QueueMode::Replace,
        },
    )]);
    let (_, more) = walk(&mut w, player(), 400);
    let all: Vec<&CoreEvent> = events.iter().chain(&more).collect();
    assert!(
        all.iter().any(
            |e| matches!(e, CoreEvent::InteractionCompleted { target, .. } if *target == plc())
        ),
        "used"
    );
    assert!(
        !all.iter()
            .any(|e| matches!(e, CoreEvent::InteractionFailed { .. }))
    );
    let here = pos_of(&w, player());
    assert!(ground(here, pos_of(&w, plc())) <= 1_500 * 1_500);
}

#[test]
fn the_attack_approach_still_reaches_melee_range_with_bodies() {
    // The combat module with creature bodies of 0.4 m: the attacker walks
    // up to the target and the round starts within melee range, with the
    // two bodies not overlapping.
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with("0.4"));
    interact_common::move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    let mut w = combat_common::load(&m, 0);
    assert_eq!(w.body_radius_mm(player()), Some(400));
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let mut all = events;
    let mut min = i128::MAX;
    for _ in 0..600 {
        let (e, _) = w.step(&[]);
        min = min.min(ground(pos_of(&w, player()), pos_of(&w, creature())));
        let started = !combat_common::resolved(&e).is_empty();
        all.extend(e);
        if started {
            break;
        }
    }
    assert_eq!(combat_common::resolved(&all).len(), 1, "a round started");
    let d = ground(pos_of(&w, player()), pos_of(&w, creature()));
    // The reach is the gap plus the two radii, not the old 2 m.
    let reach = i128::from(cotoroid_core::MELEE_GAP_MM) + 800;
    assert!(d <= reach * reach, "{}", d.isqrt());
    assert!(
        min >= 800 * 800,
        "never closer than the bodies: {}",
        min.isqrt()
    );
}

/// An object walkmesh of solid slabs `(x0, y0, x1, y1)` metres, one metre
/// high (the four sides and the top of each).
fn slabs_pwk(slabs: &[(f32, f32, f32, f32)], material: u32) -> Vec<u8> {
    let mut w = Walkmesh::new(WalkmeshKind::Object);
    for &(a, c, b, d) in slabs {
        let base = u32::try_from(w.vertices.len()).expect("vertices");
        for (x, y, z) in [
            (a, c, 0.0),
            (b, c, 0.0),
            (b, d, 0.0),
            (a, d, 0.0),
            (a, c, 1.0),
            (b, c, 1.0),
            (b, d, 1.0),
            (a, d, 1.0),
        ] {
            w.vertices.push([x, y, z]);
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
            w.push_face(f.map(|v| v + base), material);
        }
    }
    w.to_bytes().expect("pwk")
}

/// The combat module with the player at (0.5, 2.0) m, the hostile creature
/// at (2.5, 2.0) m and, between them, a placeable shaped like a cup that
/// opens toward the player: a back wall at x 1.8..2.0 m and two arms along
/// y 1.0..1.2 and 2.8..3.0 m from x 1.0 m. The walkmesh path is the straight
/// line into the cup.
fn cup_between() -> TestModule {
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with("0.4"));
    m.file("surfacemat.2da", surfacemat());
    m.set("module.ifo", "Mod_Entry_X", Value::Float(0.5));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(2.0));
    interact_common::move_object(&mut m, "Creature List", 0, 2.5, 2.0);
    interact_common::move_object(&mut m, "Placeable List", 0, 1.5, 2.0);
    m.file(
        "syn_mp.pwk",
        slabs_pwk(
            &[
                (0.3, -1.0, 0.5, 1.0),
                (-0.5, -1.0, 0.5, -0.8),
                (-0.5, 0.8, 0.5, 1.0),
            ],
            WALL_MATERIAL,
        ),
    );
    m
}

#[test]
fn an_attack_walks_round_a_placeable_on_the_straight_line() {
    // The walkmesh path runs into the cup; a walker that only slides is
    // held in its corner and gives up. The detour (ADR-0015 amendment 14)
    // goes round an arm and the round starts.
    let mut w = combat_common::load(&cup_between(), 0);
    assert_eq!(w.blocking_index().map(|i| i.len()), Some(1));
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let mut all = events;
    for _ in 0..900 {
        let (e, _) = w.step(&[]);
        let here = pos_of(&w, player());
        assert!(
            !((1_000..=2_000).contains(&here.x_mm)
                && (1_000..=3_000).contains(&here.y_mm)
                && (here.x_mm >= 1_800 || here.y_mm <= 1_200 || here.y_mm >= 2_800)),
            "inside the cup's walls: {here:?}"
        );
        let started = !combat_common::resolved(&e).is_empty();
        all.extend(e);
        if started {
            break;
        }
    }
    assert!(
        !all.iter()
            .any(|e| matches!(e, CoreEvent::InteractionFailed { .. })),
        "no failure"
    );
    assert_eq!(combat_common::resolved(&all).len(), 1, "a round started");
    let corners = all
        .iter()
        .find_map(|e| match e {
            CoreEvent::PathPlanned {
                entity, corners, ..
            } if *entity == player() => Some(corners.clone()),
            _ => None,
        })
        .expect("a path");
    assert!(
        corners.len() >= 2,
        "a detour, not the straight line: {corners:?}"
    );
}

/// The module of [`cup_between`] without the cup: six more creatures stand
/// close together between the player and the target, in a cup that opens
/// toward the player, so a walker that only slides is caught in it.
fn ring_between() -> TestModule {
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with("0.2"));
    m.set("module.ifo", "Mod_Entry_X", Value::Float(0.5));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(2.0));
    interact_common::move_object(&mut m, "Creature List", 0, 2.6, 2.0);
    let git = format!("{SYNTHETIC_AREA}.git");
    let mut gff = Gff::parse(&m.current(&git).expect("git")).expect("gff");
    let list = gff
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        .expect("the creatures");
    let Value::List(creatures) = &mut list.value else {
        panic!("a list");
    };
    for _ in 0..6 {
        let one = creatures[0].clone();
        creatures.push(one);
    }
    m.file(&git, gff.to_bytes().expect("git"));
    for (i, (x, y)) in [
        (1.6, 1.85),
        (1.6, 2.15),
        (1.35, 1.65),
        (1.35, 2.35),
        (1.05, 1.5),
        (1.05, 2.5),
    ]
    .into_iter()
    .enumerate()
    {
        interact_common::move_object(&mut m, "Creature List", i + 1, x, y);
    }
    m
}

#[test]
fn an_attack_on_one_behind_a_ring_of_others_walks_round_them() {
    let mut w = combat_common::load(&ring_between(), 0);
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let mut all = events;
    for _ in 0..900 {
        let (e, _) = w.step(&[]);
        let started = !combat_common::resolved(&e).is_empty();
        all.extend(e);
        if started {
            break;
        }
    }
    assert_eq!(w.blocking_stats().path_give_ups, 0, "never held");
    assert_eq!(combat_common::resolved(&all).len(), 1, "a round started");
}

#[test]
fn the_detour_round_a_placeable_is_deterministic() {
    let run = || {
        let mut w = combat_common::load(&cup_between(), 0);
        let (mut events, mut last) = w.step(&[cmd(
            1,
            combat_common::attack(creature(), QueueMode::Replace),
        )]);
        for _ in 0..300 {
            let (e, s) = w.step(&[]);
            events.extend(e);
            last = s;
        }
        determinism_hash(&events, &last).expect("hash")
    };
    assert_eq!(run(), run());
}

/// Walks the player into melee reach of the creature (bodies of `radius`
/// metres, a creature 3.5 m away) and returns the ground distance in
/// millimetres at the tick its round starts.
fn melee_stop_distance(radius: &str) -> i64 {
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with(radius));
    interact_common::move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    let mut w = combat_common::load(&m, 0);
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let mut all = events;
    for _ in 0..600 {
        let (e, _) = w.step(&[]);
        let started = !combat_common::resolved(&e).is_empty();
        all.extend(e);
        if started {
            break;
        }
    }
    assert_eq!(combat_common::resolved(&all).len(), 1, "a round started");
    ground(pos_of(&w, player()), pos_of(&w, creature())).isqrt() as i64
}

#[test]
fn two_melee_fighters_stop_at_the_gap_plus_their_radii_so_the_blades_meet() {
    // Bodies of 0.4 m: the reach is 0.62 m + 2 x 0.4 m = 1.42 m. The approach
    // steps by up to 90 mm, so it stops within that of the reach (before 52d
    // the fighters stood a hand short of 2 m apart, a gap between the
    // swords of the paired clips).
    let d = melee_stop_distance("0.4");
    assert!((1_320..=1_420).contains(&d), "{d}");
    // Bodies of 0.5 m: 0.62 m + 1.0 m = 1.62 m. The reach follows the size of
    // the fighters.
    let d = melee_stop_distance("0.5");
    assert!((1_520..=1_620).contains(&d), "{d}");
    // Bodies of 0.75 m: 0.62 m + 1.5 m = 2.12 m. Until amendment 33 of
    // ADR-0015 the reach was 2 m at most.
    let d = melee_stop_distance("0.75");
    assert!((2_020..=2_120).contains(&d), "{d}");
}

#[test]
fn without_a_body_radius_the_melee_reach_stays_the_old_two_metres() {
    // The combat module has no `appearance.2da`: no radius, so no gap rule.
    let mut m = combat_common::module();
    interact_common::move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    let w = combat_common::load(&m, 0);
    assert_eq!(w.body_radius_mm(player()), None);
    let weapon = w.weapon_profile(player());
    assert_eq!(
        w.attack_range_mm(player(), creature(), &weapon),
        cotoroid_core::MELEE_RANGE_MM
    );
}

#[test]
fn a_ranged_weapon_keeps_its_own_reach_whatever_the_bodies() {
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with("0.4"));
    let w = combat_common::load(&m, 0);
    let mut weapon = w.weapon_profile(player());
    weapon.ranged = true;
    weapon.gap_mm = None;
    weapon.range_mm = 15_000;
    assert_eq!(w.attack_range_mm(player(), creature(), &weapon), 15_000);
    // The same weapon as a melee one with a gap: the radii count.
    weapon.ranged = false;
    weapon.gap_mm = Some(600);
    weapon.range_mm = cotoroid_core::MELEE_RANGE_MM;
    assert_eq!(w.attack_range_mm(player(), creature(), &weapon), 1_400);
}

#[test]
fn the_interact_approach_to_a_locked_door_ends_within_range_and_fails_the_lock() {
    let mut m = base((2.0, 2.0), "0.4");
    // Behind the wall of squares (x 3..4 m, y < 3 m) the path runs round
    // through the gap at y > 3 m to the door at x = 6 m.
    locked(&mut m);
    let mut w = world(&m);
    w.step(&[cmd(
        1,
        CoreCommand::Interact {
            actor: player(),
            target: door(),
            queue: QueueMode::Replace,
        },
    )]);
    let (_, events) = walk(&mut w, player(), 900);
    let acted = events
        .iter()
        .any(|e| matches!(e, CoreEvent::InteractionCompleted { effect, .. } if format!("{effect:?}").contains("Locked")));
    assert!(
        acted,
        "the actor reached the door's range and found it locked"
    );
    assert!(pos_of(&w, player()).x_mm < 6_000);
}

/// The player at (5, 2), a creature with a conversation at (7, 2) and the
/// closed door that fills the doorway between them. Returns whether the
/// conversation started, whether the door opened and the failure, if any.
fn talks_across_the_door(shut_fast: bool, see_through: bool) -> (bool, bool, Option<String>) {
    let mut m = interact_common::module();
    m.file("surfacemat.2da", surfacemat());
    m.set("module.ifo", "Mod_Entry_X", Value::Float(5.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(2.0));
    m.file("syn_md0.dwk", wall_dwk(1.994));
    move_git(&mut m, "Creature List", 0, 7.0, 2.0);
    m.set("syn_d.utd", "Locked", Value::Byte(u8::from(shut_fast)));
    if see_through {
        m.file(
            "genericdoors.2da",
            twoda(
                &["label", "modelname", "blocksight"],
                &[&["syn", "Syn_MD", "0"]],
            ),
        );
    }
    let mut w = world(&m);
    let (mut events, _) = w.step(&[cmd(
        1,
        interact_common::interact(creature(), QueueMode::Replace),
    )]);
    events.extend(walk(&mut w, player(), 400).1);
    let talked = events
        .iter()
        .any(|e| matches!(e, CoreEvent::DialogueStarted { .. }));
    let failed = events.iter().find_map(|e| match e {
        CoreEvent::InteractionFailed { reason, .. } => Some(format!("{reason:?}")),
        _ => None,
    });
    (talked, opened(&events, door()), failed)
}

#[test]
fn nobody_talks_across_a_shut_door() {
    // Two metres apart, well inside the talk range.
    let unreachable = Some("Unreachable".to_owned());
    assert_eq!(
        talks_across_the_door(true, false),
        (false, false, unreachable)
    );
    // A door that is only shut opens on the way.
    assert_eq!(talks_across_the_door(false, false), (true, true, None));
    // A prisoner behind a force field is talked to through it.
    assert_eq!(talks_across_the_door(true, true), (true, false, None));
}

/// ADR-0020 amendment 6: the hand does not reach through
/// a force field, only the voice.
#[test]
fn nobody_reaches_through_a_force_field() {
    let mut m = interact_common::module();
    m.file("surfacemat.2da", surfacemat());
    m.set("module.ifo", "Mod_Entry_X", Value::Float(5.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(2.0));
    m.file("syn_md0.dwk", wall_dwk(1.994));
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    m.file(
        "genericdoors.2da",
        twoda(
            &["label", "modelname", "blocksight"],
            &[&["syn", "Syn_MD", "0"]],
        ),
    );
    let w = world(&m);
    let (a, b) = (
        cotoroid_protocol::Position::new(5_000, 2_000, 0),
        cotoroid_protocol::Position::new(7_000, 2_000, 0),
    );
    assert_eq!(w.test_shut_door_between(a, b, true), None);
    assert_eq!(w.test_shut_door_between(a, b, false), Some(door()));
}

#[test]
fn a_dead_creature_does_not_block() {
    // A creature with no hit points left is not a body.
    let mut m = two_creatures();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    let mut w = world(&m);
    if w.is_dead(creature()) {
        assert_eq!(w.body_radius_mm(creature()), None);
        w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
        let (positions, _) = walk(&mut w, player(), 60);
        assert!(positions.last().expect("ticks").x_mm > 2_000);
    }
}

// ---- determinism ----------------------------------------------------------------

fn scripted_run() -> String {
    let mut m = two_creatures();
    locked(&mut m);
    m.file("syn_mp.pwk", box_pwk(0.5, WALL_MATERIAL));
    let mut w = world(&m);
    let mut events = Vec::new();
    let mut last = None;
    for t in 0..1_500_u64 {
        let commands = match t {
            1 => vec![
                cmd(1, move_intent(player(), 2_000, 2_000)),
                cmd(2, move_intent(creature(), 500, 2_000)),
            ],
            400 => vec![cmd(3, steer(player(), NORTH, Gait::Run))],
            460 => vec![cmd(4, steer(player(), WEST, Gait::Walk))],
            520 => vec![cmd(5, move_intent(player(), 5_900, 2_000))],
            _ => vec![],
        };
        let (e, snap) = w.step(&commands);
        events.extend(e);
        last = Some(snap);
    }
    determinism_hash(&events, &last.expect("snapshot")).expect("hash")
}

#[test]
fn a_blocked_run_is_deterministic() {
    assert_eq!(scripted_run(), scripted_run());
}

#[test]
fn idle_never_changes_anything_without_blockers_in_play() {
    // A world with a footprint index but nobody moving does nothing.
    let mut w = world(&base((5.0, 2.0), "0.4"));
    let before = pos_of(&w, player());
    idle(&mut w, 30);
    assert_eq!(pos_of(&w, player()), before);
    assert_eq!(w.blocking_stats().blocked_total(), 0);
}

#[test]
fn the_body_radius_follows_the_content_however_large() {
    let w = world(&base((5.0, 2.0), "1.2"));
    assert_eq!(w.body_radius_mm(player()), Some(1_200));
    let w = world(&base((5.0, 2.0), "9.5"));
    assert_eq!(w.body_radius_mm(player()), Some(9_500));
    // No such column value: the personal space (perspace) is not set either,
    // so the creature has no body.
    let mut m = base((5.0, 2.0), "0.4");
    m.file(
        "appearance.2da",
        twoda(
            &["label", "modeltype", "race", "modela"],
            &[&["syn", "F", "syn_mc", "****"]],
        ),
    );
    let w = world(&m);
    assert_eq!(w.body_radius_mm(player()), None);
    assert_eq!(w.body_radius_mm(creature()), None);
}

#[test]
fn a_plc_helper_is_the_first_placeable() {
    // Guards the constants the layout comments above rely on.
    let w = world(&base((5.0, 2.0), "0.4"));
    assert_eq!(pos_of(&w, plc()), Position::new(1_500, 3_500, 0));
    assert_eq!(pos_of(&w, door()), Position::new(6_000, 2_000, 0));
}

#[test]
fn a_transition_door_and_a_static_door_are_not_opened_by_walking() {
    // And the static rule of the auto-open: both stay closed and stop
    // the walker.
    for (label, value) in [
        (
            "LinkedToModule",
            Value::ResRef(cotoroid_formats::gff::ResRef::new("other_mod")),
        ),
        ("Static", Value::Byte(1)),
    ] {
        let mut m = base((5.0, 2.0), "0.4");
        m.set("syn_d.utd", "LinkedToFlags", Value::Byte(2));
        m.set("syn_d.utd", label, value);
        let mut w = world(&m);
        assert!(!w.is_locked(door()));
        w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
        let (positions, events) = walk(&mut w, player(), 60);
        assert!(positions.last().expect("ticks").x_mm < 6_000, "{label}");
        assert!(!opened(&events, door()), "{label}");
        assert_eq!(w.blocking_stats().auto_opens, 0, "{label}");
    }
}

// ---- the leader and a party member in its way (ADR-0015 amendment 7) ---------

#[test]
fn a_steered_leader_walks_through_a_party_member_in_half_a_second_pt12_3() {
    // Direction keys held into a companion standing in the lane: there is no
    // path to stall, but the leader must still get through, and soon.
    let mut m = base((1.0, 3.5), "0.4");
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = world(&m);
    w.set_test_party(player(), vec![player(), creature()]);
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 240);
    assert!(
        positions.last().expect("ticks").x_mm > there.x_mm + 500,
        "the leader got past: {:?}",
        positions.last()
    );
    assert!(w.blocking_stats().party_passes > 0);
}

#[test]
fn a_steered_leader_is_still_stopped_by_a_hostile_creature_pt12_3() {
    let mut m = base((1.0, 3.5), "0.4");
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = world(&m);
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 240);
    assert!(
        positions.iter().all(|p| p.x_mm < there.x_mm),
        "a hostile body is never walked through"
    );
}

#[test]
fn an_idle_party_member_that_holds_the_leader_in_a_lane_is_walked_through() {
    // The same lane as the give-up test, but the creature is a party member
    // standing idle in it: after PARTY_YIELD_TICKS the leader walks through
    // it instead of waiting until its path gives up.
    let mut m = base((1.0, 3.5), "0.4");
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = world(&m);
    w.set_test_party(player(), vec![player(), creature()]);
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(reached(&events, player()), "the leader got through");
    assert_eq!(w.blocking_stats().path_give_ups, 0);
    assert!(w.blocking_stats().party_passes > 0);
    assert!(
        w.blocking_stats().path_wait_ticks <= u64::from(GIVE_UP_TICKS),
        "it waited two seconds, not three: {}",
        w.blocking_stats().path_wait_ticks
    );
}

// ---- a creature that is not hostile, in the leader's way (amendment 9) -------

/// The lane test world: the player at (1.0, 3.5) m, the creature standing in
/// the one-metre lane at (3.5, 3.5) m, `faction` its faction (1 is hostile to
/// the player, 3 neutral).
fn lane(faction: u16) -> TestModule {
    let mut m = base((1.0, 3.5), "0.4");
    m.set("syn_c.utc", "FactionID", Value::Word(faction));
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    m
}

#[test]
fn a_neutral_creature_standing_in_the_lane_is_walked_through_before_the_walk_gives_up() {
    let mut w = world(&lane(3));
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(reached(&events, player()), "the leader got through");
    assert_eq!(w.blocking_stats().path_give_ups, 0);
    assert!(w.blocking_stats().npc_passes > 0);
    assert_eq!(w.blocking_stats().party_passes, 0, "it is not the party");
    assert!(
        w.blocking_stats().path_wait_ticks < u64::from(GIVE_UP_TICKS),
        "it waited two seconds, not three: {}",
        w.blocking_stats().path_wait_ticks
    );
    assert_eq!(pos_of(&w, creature()), there, "nobody was pushed");
}

#[test]
fn a_friendly_creature_is_walked_through_too() {
    let mut w = world(&lane(2));
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(reached(&events, player()));
    assert_eq!(w.blocking_stats().path_give_ups, 0);
}

#[test]
fn a_hostile_creature_still_blocks_the_leader() {
    let mut w = busy_world(&lane(1));
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (positions, events) = walk(&mut w, player(), 900);
    assert!(!reached(&events, player()));
    for p in &positions {
        assert!(ground(*p, there) >= 800 * 800, "{p:?}");
    }
    assert_eq!(w.blocking_stats().path_give_ups, 1);
    assert_eq!(w.blocking_stats().npc_passes, 0);
    assert_eq!(w.blocking_stats().party_passes, 0);
}

#[test]
fn a_dead_creature_in_the_lane_never_blocked_in_the_first_place() {
    // A dead creature has no body (see `a_dead_creature_does_not_block`), so
    // the pass rule is not what lets the leader by: no wait at all.
    let mut m = lane(1);
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    let mut w = world(&m);
    assert!(w.is_dead(creature()));
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(reached(&events, player()));
    assert_eq!(w.blocking_stats().path_wait_ticks, 0);
}

#[test]
fn only_the_leader_walks_through_a_neutral_creature() {
    // The creature is the leader and the player a follower: the follower's
    // walk is held and gives up as before.
    let mut w = world(&lane(3));
    w.set_test_party(creature(), vec![creature(), player()]);
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(!reached(&events, player()));
    assert_eq!(w.blocking_stats().npc_passes, 0);
}

/// The lane with a second creature, both of `faction`, the player at
/// `(at.0, 3.5)` m and the second creature at `(at.1, 3.5)` m.
fn two_in_the_lane(faction: u16, at: (f32, f32)) -> (World, EntityId) {
    (
        world(&lane_of_two(faction, at)),
        EntityId::new(h::CREATURE + 1, 0),
    )
}

fn lane_of_two(faction: u16, at: (f32, f32)) -> TestModule {
    let mut m = lane(faction);
    m.set("module.ifo", "Mod_Entry_X", Value::Float(at.0));
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut g = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    let list = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        .expect("list");
    let Value::List(items) = &mut list.value else {
        panic!("not a list");
    };
    let second = items.first().expect("entry").clone();
    items.push(second);
    m.file(&name, g.to_bytes().expect("git"));
    move_git(&mut m, "Creature List", 1, at.1, 3.5);
    m
}

/// The player follows the second creature, which stands beyond the first.
fn follow_lane(faction: u16) -> (World, EntityId) {
    let (mut w, leader) = two_in_the_lane(faction, (1.0, 6.5));
    w.set_test_party(leader, vec![leader, player()]);
    (w, leader)
}

#[test]
fn a_companion_that_follows_walks_through_a_neutral_creature() {
    let (mut w, leader) = follow_lane(3);
    let there = pos_of(&w, creature());
    for _ in 0..900 {
        w.step(&[]);
    }
    let at = pos_of(&w, player());
    assert!(
        ground(at, pos_of(&w, leader)) < 3_500 * 3_500,
        "it got to the leader: {at:?}"
    );
    assert!(w.blocking_stats().follower_passes > 0);
    assert_eq!(pos_of(&w, creature()), there, "nobody was pushed");
}

#[test]
fn a_companion_that_plans_anew_keeps_the_ticks_it_was_held() {
    // The leader steps to and fro, so the companion's goal is another point
    // at every replan, well within the two seconds of the wait.
    let (mut w, leader) = follow_lane(3);
    let home = pos_of(&w, leader);
    for t in 0..900_i64 {
        let mut to = home;
        to.x_mm += if t / 20 % 2 == 0 { 0 } else { 60 };
        assert!(w.test_set_position(leader, to));
        w.step(&[]);
    }
    let at = pos_of(&w, player());
    assert!(ground(at, home) < 3_700 * 3_700, "{at:?}");
}

#[test]
fn a_creature_hostile_to_the_leader_still_holds_a_companion() {
    // The player leads beyond the creature that is hostile to it.
    let (mut w, member) = two_in_the_lane(1, (6.5, 1.0));
    hold(&mut w, creature());
    w.set_test_party(player(), vec![player(), member]);
    let there = pos_of(&w, creature());
    for _ in 0..900 {
        w.step(&[]);
        assert!(ground(pos_of(&w, member), there) >= 790 * 790);
    }
    assert!(pos_of(&w, member).x_mm < there.x_mm);
}

#[test]
fn the_pass_through_run_is_deterministic() {
    let run = || {
        let mut w = world(&lane(3));
        let mut events = Vec::new();
        let mut last = None;
        w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
        for _ in 0..600 {
            let (e, snap) = w.step(&[]);
            events.extend(e);
            last = Some(snap);
        }
        determinism_hash(&events, &last.expect("snapshot")).expect("hash")
    };
    assert_eq!(run(), run());
}

#[test]
fn a_save_taken_while_the_leader_waits_resumes_to_the_same_pass() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let m = lane(3);
    let finish = |w: &mut World| {
        let mut events = Vec::new();
        for _ in 0..400 {
            events.extend(w.step(&[]).0);
        }
        (reached(&events, player()), pos_of(w, player()))
    };
    let mut straight = world(&m);
    straight.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let mut resumed = world(&m);
    resumed.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    for _ in 0..200 {
        straight.step(&[]);
        resumed.step(&[]);
    }
    // 200 ticks in, the leader has been held for part of the wait.
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&resumed, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(finish(&mut straight), finish(&mut restored));
}

#[test]
fn a_party_member_walks_through_nobody_but_the_leader_does() {
    // The member (not the leader) is held by the other party creature: only
    // the leader gets the pass.
    let mut m = base((1.0, 3.5), "0.4");
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = world(&m);
    w.set_test_party(creature(), vec![creature(), player()]);
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(!reached(&events, player()));
    assert_eq!(w.blocking_stats().party_passes, 0);
}

// ---- the creature the leader walks through is flagged (amendment 10) ---------

/// Walks the player along the lane and returns, per tick, whether the
/// creature was in the snapshot's `passing` list, and the final snapshot.
fn passing_trace(w: &mut World, ticks: usize) -> (Vec<bool>, cotoroid_protocol::WorldSnapshot) {
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let mut trace = Vec::new();
    let mut last = w.snapshot();
    for _ in 0..ticks {
        let (_, snap) = w.step(&[]);
        trace.push(snap.passing.contains(&creature()));
        last = snap;
    }
    (trace, last)
}

#[test]
fn the_creature_is_flagged_from_the_pass_until_the_bodies_part() {
    let mut w = world(&lane(3));
    let (trace, last) = passing_trace(&mut w, 900);
    let first = trace.iter().position(|p| *p).expect("it was flagged");
    let end = trace.iter().rposition(|p| *p).expect("it was flagged");
    assert!(
        trace[first..=end].iter().all(|p| *p),
        "one unbroken stretch"
    );
    assert!(first >= 100, "not before the wait: tick {first}");
    assert!(end < trace.len() - 1, "cleared while the walk goes on");
    assert!(last.passing.is_empty(), "cleared at the end");
    // Never flagged while the leader is still outside the body.
    assert!(trace[..first].iter().all(|p| !*p));
}

/// A save made in the middle of a pass loads, with the creature still flagged:
/// the snapshot lists it and a save is checked against the snapshot.
#[test]
fn a_save_made_while_the_leader_walks_through_a_creature_loads() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;
    let m = lane(3);
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    let passing = (0..900).any(|_| !w.step(&[]).1.passing.is_empty());
    assert!(passing, "a pass began");
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut back = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("the save loads")
    .world;
    assert_eq!(back.snapshot().passing, vec![creature()]);
    for _ in 0..300 {
        assert_eq!(w.step(&[]).1, back.step(&[]).1);
    }
}

#[test]
fn a_hostile_creature_is_never_flagged() {
    let mut w = world(&lane(1));
    let (trace, _) = passing_trace(&mut w, 900);
    assert!(trace.iter().all(|p| !*p));
}

#[test]
fn a_pass_through_a_party_member_flags_it_too() {
    let mut m = base((1.0, 3.5), "0.4");
    move_git(&mut m, "Creature List", 0, 3.5, 3.5);
    let mut w = world(&m);
    w.set_test_party(player(), vec![player(), creature()]);
    let (trace, last) = passing_trace(&mut w, 900);
    assert!(trace.iter().any(|p| *p));
    assert!(last.passing.is_empty());
}

// ---- no progress toward the goal ----------------------------------------------
/// A closed door wall of `half` metres each side of its centre, for a door
/// with bearing 0: the wall runs along x.
fn wide_door_dwk(half: f32) -> Vec<u8> {
    let mut dwk = Walkmesh::new(WalkmeshKind::Object);
    dwk.vertices.push([-half, 0.0, 0.0]);
    dwk.vertices.push([half, 0.0, 0.0]);
    dwk.vertices.push([half, 0.0, 3.0]);
    dwk.vertices.push([-half, 0.0, 3.0]);
    dwk.push_face([0, 1, 2], WALL_MATERIAL);
    dwk.push_face([0, 2, 3], WALL_MATERIAL);
    dwk.to_bytes().expect("dwk")
}

/// The combat module on room 0 with a locked closed door, a wall along
/// `y = 2 m` wide enough to cover the room, between the player at
/// `(1, 0.4)` m and the hostile at `(1, 3.8)` m. The straight walk on the
/// walkmesh is free: only the door stops it.
fn hostile_behind_door() -> TestModule {
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with("0.4"));
    m.file("surfacemat.2da", surfacemat());
    m.file("syn_r0.wok", perception_common::room0_with_wall());
    m.file("syn_md0.dwk", wide_door_dwk(6.0));
    m.set("module.ifo", "Mod_Entry_X", Value::Float(1.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(0.4));
    interact_common::move_object(&mut m, "Creature List", 0, 1.0, 3.8);
    interact_common::move_object(&mut m, "Door List", 0, 1.0, 2.0);
    set_git(&mut m, "Door List", 0, "Bearing", Value::Float(0.0));
    locked(&mut m);
    m
}

#[test]
fn an_attack_on_a_hostile_behind_a_locked_door_ends_unreachable_at_once() {
    let mut w = combat_common::load(&hostile_behind_door(), 0);
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let action = combat_common::queued(&events, 1).expect("queued");
    let mut all = events;
    all.extend(combat_common::until_end(&mut w, action, 1_200));
    let (tick, reason, _) = combat_common::ended(&all, action).expect("the attack ended");
    assert!(tick <= 3, "ended at tick {tick}");
    assert_eq!(reason, cotoroid_protocol::AttackEndReason::Unreachable);
    assert!(pos_of(&w, player()).x_mm < 1_800);
}

#[test]
fn an_attack_through_a_door_that_opens_when_walked_into_still_walks_up_to_it() {
    let mut m = hostile_behind_door();
    m.set("syn_d.utd", "Locked", Value::Byte(0));
    let mut w = combat_common::load(&m, 0);
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let action = combat_common::queued(&events, 1).expect("queued");
    let all = combat_common::until_end(&mut w, action, 120);
    assert!(
        combat_common::ended(&all, action)
            .is_none_or(|(_, r, _)| r != cotoroid_protocol::AttackEndReason::Unreachable),
        "an openable door is no reason to refuse"
    );
    assert!(opened(&all, door()), "the walk opened the door");
}

#[test]
fn a_locked_door_that_is_open_blocks_no_attack_approach() {
    let mut m = hostile_behind_door();
    set_git(&mut m, "Door List", 0, "OpenState", Value::Byte(1));
    let mut w = combat_common::load(&m, 0);
    let (events, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let action = combat_common::queued(&events, 1).expect("queued");
    let all = combat_common::until_end(&mut w, action, 300);
    assert!(
        combat_common::ended(&all, action)
            .is_none_or(|(_, r, _)| r != cotoroid_protocol::AttackEndReason::Unreachable)
    );
}

// ---- a static door is a wall to the planner (ADR-0015 amendment 20) ------------

/// The player at `(2, 0.4)` m and a closed door along `y = 2 m`, `half`
/// metres each side of `x = 2 m`, between it and `(2, 3.8)` m.
fn door_between(half: f32, label: &str) -> TestModule {
    let mut m = base((2.0, 0.4), "0.2");
    m.file("syn_md0.dwk", wide_door_dwk(half));
    interact_common::move_object(&mut m, "Door List", 0, 2.0, 2.0);
    set_git(&mut m, "Door List", 0, "Bearing", Value::Float(0.0));
    m.set("syn_d.utd", label, Value::Byte(1));
    m
}

/// Walks the player to the far side: the planned corners, whether it arrived
/// and whether the door opened.
fn walk_past(m: &TestModule) -> (Vec<Position>, bool, bool) {
    let mut w = world(m);
    let (mut events, _) = w.step(&[cmd(1, move_intent(player(), 2_000, 3_800))]);
    events.extend(walk(&mut w, player(), u64::from(GIVE_UP_TICKS) + 300).1);
    let corners = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::PathPlanned { corners, .. } => Some(corners.clone()),
            _ => None,
        })
        .expect("a path");
    (corners, reached(&events, player()), opened(&events, door()))
}

#[test]
fn a_path_goes_round_a_closed_static_door_nobody_can_open() {
    let (corners, arrived, opened) = walk_past(&door_between(0.9, "Static"));
    assert!(corners.len() > 1, "not the straight line: {corners:?}");
    assert!(arrived, "{corners:?}");
    assert!(!opened);
}

#[test]
fn with_no_way_round_a_static_door_the_path_stays_as_it_was() {
    let (corners, arrived, _) = walk_past(&door_between(40.0, "Static"));
    assert_eq!(corners.last(), Some(&Position::new(2_000, 3_800, 0)));
    assert!(!arrived);
}

/// ADR-0015 amendment 21 (provisional).
#[test]
fn a_path_goes_round_a_locked_door_when_there_is_a_way() {
    let (corners, arrived, opened) = walk_past(&door_between(0.9, "Locked"));
    assert!(corners.len() > 1, "not the straight line: {corners:?}");
    assert!(arrived, "{corners:?}");
    assert!(!opened);
}

#[test]
fn with_no_way_round_a_locked_door_the_walk_still_goes_up_to_it() {
    let (corners, arrived, opened) = walk_past(&door_between(40.0, "Locked"));
    assert_eq!(corners, vec![Position::new(2_000, 3_800, 0)]);
    assert!(!arrived && !opened);
}

/// (both games; ADR-0015 amendment 25).
#[test]
fn a_path_goes_round_a_door_that_would_open_when_there_is_a_way() {
    let shut = |half| {
        let mut m = door_between(half, "Locked");
        m.set("syn_d.utd", "Locked", Value::Byte(0));
        walk_past(&m)
    };
    let (corners, arrived, opened) = shut(0.9);
    assert!(corners.len() > 1, "not the straight line: {corners:?}");
    assert!(arrived && !opened);
    // With no way round it is walked into and opens.
    let (corners, arrived, opened) = shut(40.0);
    assert_eq!(corners, vec![Position::new(2_000, 3_800, 0)]);
    assert!(arrived && opened);
}

#[test]
fn a_walk_to_the_locked_door_itself_is_not_sent_round_it() {
    let mut w = world(&door_between(0.9, "Locked"));
    let (events, _) = w.step(&[cmd(1, move_intent(player(), 2_000, 2_000))]);
    let corners = events.iter().find_map(|e| match e {
        CoreEvent::PathPlanned { corners, .. } => Some(corners.clone()),
        _ => None,
    });
    assert_eq!(corners, Some(vec![Position::new(2_000, 2_000, 0)]));
}

// ---- personal space from the edges of the floor (ADR-0015 amendment 24) ----------------

/// The distance from `p` to the nearest edge of the test floor, up to 1 m.
fn edge_gap(w: &World, p: Position) -> i64 {
    let mm = [p.x_mm as i32, p.y_mm as i32, p.z_mm as i32];
    w.walkmesh().expect("a walkmesh").wall_gap(mm, 1_000)
}

#[test]
fn a_steered_body_slides_along_a_wall_its_personal_space_away() {
    let mut w = world(&base((1.0, 1.0), "0.4"));
    w.step(&[cmd(1, steer(player(), 24_576, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 60);
    assert!(positions.len() > 40);
    for p in &positions {
        assert!(edge_gap(&w, *p) >= 400, "{p:?}");
    }
    // Held against the wall, it stands still.
    let n = positions.len();
    assert_eq!(positions[n - 1], positions[n - 2]);
}

#[test]
fn a_path_rounds_a_corner_and_ends_its_personal_space_off_the_walls() {
    let mut w = world(&base((2.0, 2.0), "0.4"));
    w.step(&[cmd(1, move_intent(player(), 5_000, 100))]);
    let (positions, events) = walk(&mut w, player(), 900);
    assert!(reached(&events, player()));
    for p in &positions {
        assert!(edge_gap(&w, *p) >= 395, "{p:?}");
    }
}

// ---- personal space from placeables and closed doors (ADR-0015 amendment 26) ----------------

/// The distance on the ground from `p` to the footprint of `of`.
fn side_gap(w: &World, of: EntityId, p: Position) -> i64 {
    let at = [p.x_mm, p.y_mm];
    w.blocking_index()
        .expect("footprints")
        .footprints()
        .iter()
        .find(|f| f.entity == of)
        .expect("the footprint")
        .gap(at, at)
}

/// The box at `(1.5, 2.0)` m in the first room, the player at `(0.4, 0.5)` m.
fn box_in_the_room(half: f32, radius: &str) -> TestModule {
    let mut m = base((0.4, 0.5), radius);
    m.file("syn_mp.pwk", box_pwk(half, WALL_MATERIAL));
    move_git(&mut m, "Placeable List", 0, 1.5, 2.0);
    m
}

#[test]
fn a_steered_body_walks_up_to_a_placeable_head_on_adr15_a34() {
    // Straight at the middle of a side: judged by the rim, not by the plane,
    // so it comes as near as one step allows.
    let mut w = world(&with_box());
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 120);
    let end = *positions.last().expect("positions");
    assert!(side_gap(&w, plc(), end) <= 100, "{end:?}");
    assert!(side_gap(&w, plc(), end) > 0, "{end:?}");
}

#[test]
fn a_steered_body_keeps_its_personal_space_from_a_placeable() {
    // Slanting past it, it slides along at that distance and gets on.
    let mut w = world(&box_in_the_room(0.5, "0.2"));
    w.step(&[cmd(1, steer(player(), NORTH_EAST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 120);
    for p in &positions {
        assert!(side_gap(&w, plc(), *p) >= 198, "{p:?}");
    }
    let end = positions.last().expect("positions");
    assert!(end.x_mm > 2_000, "held at the box: {end:?}");
}

#[test]
fn a_path_keeps_its_personal_space_from_a_placeable() {
    // The straight way passes the box 0.1 m off its side.
    let mut m = box_in_the_room(0.5, "0.3");
    m.set("module.ifo", "Mod_Entry_X", Value::Float(0.9));
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 900, 3_600))]);
    let (positions, events) = walk(&mut w, player(), 400);
    assert!(reached(&events, player()));
    for p in &positions {
        assert!(side_gap(&w, plc(), *p) >= 298, "{p:?}");
    }
}

#[test]
fn a_path_that_ends_beside_a_placeable_ends_its_personal_space_off_it() {
    let mut w = world(&box_in_the_room(0.5, "0.3"));
    w.step(&[cmd(1, move_intent(player(), 1_500, 1_450))]);
    let (positions, events) = walk(&mut w, player(), 400);
    assert!(reached(&events, player()));
    let end = *positions.last().expect("positions");
    let gap = side_gap(&w, plc(), end);
    assert!((300..=310).contains(&gap), "{end:?}: {gap}");
}

#[test]
fn a_path_goes_on_through_a_gap_the_body_does_not_fit() {
    // The box leaves 0.2 m on one side and the wall on the other: no way
    // round has the room, and the walk still arrives.
    let mut m = base((0.2, 0.5), "0.35");
    m.file(
        "syn_mp.pwk",
        slabs_pwk(&[(-0.9, -0.5, 2.0, 0.5)], WALL_MATERIAL),
    );
    move_git(&mut m, "Placeable List", 0, 1.3, 2.0);
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 1_500, 3_600))]);
    let (_, events) = walk(&mut w, player(), 900);
    assert!(reached(&events, player()), "{:?}", pos_of(&w, player()));
}

#[test]
fn a_walker_comes_away_from_a_placeable_it_stands_too_near_to() {
    // 0.1 m from the side of the box, the goal is on the far side of it.
    let mut m = box_in_the_room(0.5, "0.3");
    m.set("module.ifo", "Mod_Entry_X", Value::Float(1.5));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(1.4));
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 1_500, 3_500))]);
    let (positions, events) = walk(&mut w, player(), 400);
    assert!(reached(&events, player()));
    for p in &positions {
        assert!(side_gap(&w, plc(), *p) >= 98, "{p:?}");
    }
}

#[test]
fn a_large_container_is_used_from_its_side() {
    // The middle of the box is farther from its side than the range of use
    // leaves for a body: 1.4 m and 0.35 m against 1.5 m.
    let mut m = base((0.4, 0.4), "0.35");
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    m.file(
        "syn_mp.pwk",
        slabs_pwk(&[(-1.4, -1.4, 0.4, 0.4)], WALL_MATERIAL),
    );
    move_git(&mut m, "Placeable List", 0, 2.4, 3.4);
    let mut w = world(&m);
    let use_it = CoreCommand::Interact {
        actor: player(),
        target: plc(),
        queue: QueueMode::Replace,
    };
    let (first, _) = w.step(&[cmd(1, use_it)]);
    let (_, mut events) = walk(&mut w, player(), 400);
    events.extend(first);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::InteractionCompleted { .. })),
        "{events:?}"
    );
}

#[test]
fn a_body_comes_head_on_up_to_a_locked_door_adr15_a34() {
    let mut m = base((5.0, 2.0), "0.4");
    locked(&mut m);
    let mut w = world(&m);
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, events) = walk(&mut w, player(), 60);
    let end = *positions.last().expect("positions");
    assert!(side_gap(&w, door(), end) <= 100, "{end:?}");
    assert!(!opened(&events, door()));
}

#[test]
fn a_door_opens_when_walked_into_and_not_when_passed() {
    // Along the door line at 0.45 m, then nearer than its room allows: the
    // door beside the way stays shut.
    let mut w = world(&base((5.65, 0.6), "0.4"));
    w.step(&[cmd(1, steer(player(), NORTH, Gait::Run))]);
    let (positions, events) = walk(&mut w, player(), 40);
    assert!(positions.last().expect("positions").y_mm > 2_500);
    assert!(!opened(&events, door()));
    // Straight into it, it opens and the body walks through.
    let mut w = world(&base((5.0, 2.0), "0.4"));
    w.step(&[cmd(1, steer(player(), EAST, Gait::Run))]);
    let (positions, events) = walk(&mut w, player(), 60);
    assert!(opened(&events, door()));
    assert!(positions.last().expect("positions").x_mm > 6_500);
}

/// The personal space of a large body counts in full, and so does the disc
/// that stops other creatures (amendment 33).
#[test]
fn a_large_body_keeps_its_whole_personal_space() {
    let mut m = base((1.5, 1.5), "0.4");
    m.file(
        "appearance.2da",
        twoda(
            &["label", "modeltype", "race", "modela", "perspace"],
            &[&["syn", "F", "syn_mc", "****", "1.1"]],
        ),
    );
    let mut w = world(&m);
    assert_eq!(w.body_radius_mm(player()), Some(1_100));
    w.step(&[cmd(1, steer(player(), WEST, Gait::Run))]);
    let (positions, _) = walk(&mut w, player(), 60);
    let end = *positions.last().expect("positions");
    assert!((1_100..=1_102).contains(&end.x_mm), "{end:?}");
}

// ---- walks planned round creatures (amendment 32) --------------

/// Both games: the rule is the same in each.
const GAMES: [cotoroid_resources::GameId; 2] = [
    cotoroid_resources::GameId::K1,
    cotoroid_resources::GameId::K2,
];

#[test]
fn a_walk_is_planned_round_a_standing_creature_from_the_start() {
    for game in GAMES {
        // The creature stands on the straight line, with floor on both sides.
        let mut m = base((0.5, 2.0), "0.2");
        move_git(&mut m, "Creature List", 0, 1.5, 2.0);
        let mut w = world(&m);
        w.set_game_for_test(game);
        let there = pos_of(&w, creature());
        w.step(&[cmd(1, move_intent(player(), 2_500, 2_000))]);
        let (positions, events) = walk(&mut w, player(), 300);
        assert!(reached(&events, player()), "{game:?}");
        assert_eq!(w.blocking_stats().blocked_total(), 0, "{game:?}");
        // The sum of both radii and 0.01 m.
        for p in &positions {
            assert!(ground(*p, there) >= 410 * 410, "{game:?} {p:?}");
        }
    }
}

#[test]
fn an_attack_gets_through_a_ring_of_foes_in_both_games() {
    for game in GAMES {
        let mut w = combat_common::load(&ring_between(), 0);
        w.set_game_for_test(game);
        let (mut all, _) = w.step(&[cmd(
            1,
            combat_common::attack(creature(), QueueMode::Replace),
        )]);
        let mut ticks = 0;
        while combat_common::resolved(&all).is_empty() && ticks < 900 {
            all.extend(w.step(&[]).0);
            ticks += 1;
        }
        assert!(ticks < 180, "{game:?}: no standstill, {ticks} ticks");
        assert_eq!(w.blocking_stats().path_give_ups, 0, "{game:?}");
    }
}

#[test]
fn an_attack_on_one_nobody_can_get_to_ends_after_two_approaches() {
    // The lane, with a second creature beyond the one that fills it.
    let (mut w, target) = two_in_the_lane(1, (1.0, 5.5));
    hold(&mut w, creature());
    let (mut all, _) = w.step(&[cmd(1, combat_common::attack(target, QueueMode::Replace))]);
    for _ in 0..600 {
        all.extend(w.step(&[]).0);
    }
    assert!(combat_common::resolved(&all).is_empty());
    assert_eq!(w.blocking_stats().bumped_out, 2);
    assert!(matches!(w.locomotion(player()), Some(Locomotion::Idle)));
}

#[test]
fn an_attack_on_one_who_moves_to_and_fro_behind_another_ends_too() {
    for game in GAMES {
        // The lane, with the target beyond the one that fills it. It moves on
        // before the walk after it has been held for long.
        let (mut w, target) = two_in_the_lane(1, (1.0, 5.5));
        w.set_game_for_test(game);
        hold(&mut w, creature());
        hold(&mut w, target);
        let (mut all, _) = w.step(&[cmd(1, combat_common::attack(target, QueueMode::Replace))]);
        for tick in 0..900 {
            if tick % 40 == 0 {
                let x = if tick % 80 == 0 { 6_500 } else { 5_500 };
                assert!(w.test_set_position(target, Position::new(x, 3_500, 0)));
            }
            all.extend(w.step(&[]).0);
        }
        assert!(combat_common::resolved(&all).is_empty(), "{game:?}");
        assert!(
            all.iter().any(|e| matches!(
                e,
                CoreEvent::AttackEnded { actor, reason: AttackEndReason::Unreachable, .. }
                    if *actor == player()
            )),
            "{game:?}: it gives up"
        );
    }
}

#[test]
fn a_walk_after_one_who_runs_away_goes_on_while_it_gets_on() {
    // Nobody in between: the target keeps its distance for a while, then stops.
    let mut m = lane(1);
    move_git(&mut m, "Creature List", 0, 4.0, 3.5);
    let mut w = world(&m);
    hold(&mut w, creature());
    let (mut all, _) = w.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    for tick in 0..300 {
        if tick < 30 {
            let x = 4_000 + 80 * tick;
            assert!(w.test_set_position(creature(), Position::new(x, 3_500, 0)));
        }
        all.extend(w.step(&[]).0);
    }
    assert!(!combat_common::resolved(&all).is_empty(), "it got there");
}

#[test]
fn a_standing_companion_does_not_shut_a_corridor_in_either_game() {
    for game in GAMES {
        let mut w = world(&lane(2));
        w.set_game_for_test(game);
        w.set_test_party(player(), vec![player(), creature()]);
        let there = pos_of(&w, creature());
        w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
        // The owner's two seconds, and no longer: the walk itself is 4.5 m.
        let mut ticks = 0;
        let mut done = false;
        while !done && ticks < 400 {
            let (_, events) = walk(&mut w, player(), 1);
            done = reached(&events, player());
            ticks += 1;
        }
        assert!(ticks < 260, "{game:?}: {ticks} ticks");
        assert_eq!(w.blocking_stats().pushes, 0, "{game:?}");
        assert_eq!(pos_of(&w, creature()), there, "{game:?}: it kept its place");
    }
}

#[test]
fn a_creature_standing_idle_is_pushed_a_little_by_one_that_does_not_lead() {
    for game in GAMES {
        // The creature beyond leads; the player walks the lane as anyone else.
        let (mut w, leader) = two_in_the_lane(3, (1.0, 7.5));
        w.set_game_for_test(game);
        w.set_test_party(leader, vec![leader, player()]);
        let there = pos_of(&w, creature());
        w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
        walk(&mut w, player(), 900);
        let pushed = ground(pos_of(&w, creature()), there).isqrt();
        let pushes = w.blocking_stats().pushes;
        assert!((1..=5).contains(&pushes), "{game:?}: {pushes}");
        assert!(pushed > 50, "{game:?}: {pushed} mm");
        assert!(pushed <= 1_000, "{game:?}: {pushed} mm");
    }
}

#[test]
fn nobody_pushes_the_leader_or_one_that_is_held() {
    // The creature in the lane leads the party.
    let mut w = world(&lane(3));
    w.set_test_party(creature(), vec![creature(), player()]);
    let there = pos_of(&w, creature());
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    walk(&mut w, player(), 300);
    assert_eq!(pos_of(&w, creature()), there);
    assert_eq!(w.blocking_stats().pushes, 0);
    // A hostile one under an effect that holds it.
    let mut w = busy_world(&lane(1));
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    walk(&mut w, player(), 300);
    assert_eq!(pos_of(&w, creature()), there);
    assert_eq!(w.blocking_stats().pushes, 0);
}

#[test]
fn a_creature_that_comes_onto_the_path_later_is_gone_round() {
    let mut m = base((0.5, 2.0), "0.2");
    move_git(&mut m, "Creature List", 0, 1.5, 0.5);
    let mut w = world(&m);
    w.step(&[cmd(1, move_intent(player(), 2_500, 2_000))]);
    // It stands in the way once the walk has begun.
    assert!(w.test_set_position(creature(), Position::new(1_500, 2_000, 0)));
    let (positions, events) = walk(&mut w, player(), 300);
    assert!(reached(&events, player()));
    for p in &positions {
        assert!(ground(*p, pos_of(&w, creature())) >= 410 * 410, "{p:?}");
    }
    assert!(w.blocking_stats().path_wait_ticks < 60);
}

#[test]
fn a_save_made_while_a_creature_holds_a_walk_goes_on_the_same() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let m = lane(1);
    let mut w = busy_world(&m);
    w.step(&[cmd(1, move_intent(player(), 5_500, 3_500))]);
    while w.blocking_stats().path_wait_ticks < 40 {
        w.step(&[]);
    }
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let mut again = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    for tick in 0..200 {
        let (a, sa) = w.step(&[]);
        let (b, sb) = again.step(&[]);
        assert_eq!((a, sa), (b, sb), "{tick}");
    }
    assert!(matches!(w.locomotion(player()), Some(Locomotion::Idle)));
}

#[test]
fn walks_round_creatures_are_deterministic() {
    let run = || {
        let mut w = combat_common::load(&ring_between(), 0);
        let (mut events, mut last) = w.step(&[cmd(
            1,
            combat_common::attack(creature(), QueueMode::Replace),
        )]);
        for _ in 0..300 {
            let (e, s) = w.step(&[]);
            events.extend(e);
            last = s;
        }
        determinism_hash(&events, &last).expect("hash")
    };
    assert_eq!(run(), run());
}

// ---- large bodies (amendment 33) ---------------------------------------------

/// `m` with people of 0.4 m (the player) and the synthetic creature on a row
/// of its own with a body of `body` metres that fits where `walls` metres do.
fn with_a_large_creature(m: &mut TestModule, body: &str, walls: &str) {
    m.file(
        "appearance.2da",
        twoda(
            &[
                "label",
                "modeltype",
                "race",
                "modela",
                "perspace",
                "creperspace",
            ],
            &[
                &["syn", "F", "syn_mc", "****", "0.35", "0.4"],
                &["large", "F", "syn_mc", "****", walls, body],
            ],
        ),
    );
    m.set("syn_c.utc", "Appearance_Type", Value::Word(1));
}

/// The combat module with a creature of `body` metres 5 m from the player.
fn large_foe(body: &str) -> TestModule {
    let mut m = combat_common::module();
    with_a_large_creature(&mut m, body, "0.5");
    interact_common::move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    m
}

/// Steps until a round resolves; the ground distance of the two then (mm).
fn struck_at(w: &mut World, mut all: Vec<CoreEvent>) -> Option<i64> {
    for _ in 0..600 {
        if !combat_common::resolved(&all).is_empty() {
            let apart = ground(pos_of(w, player()), pos_of(w, creature()));
            return i64::try_from(apart.isqrt()).ok();
        }
        all.extend(w.step(&[]).0);
    }
    None
}

#[test]
fn a_large_creature_is_struck_from_outside_its_body_in_both_games() {
    for game in GAMES {
        for (body, radius) in [("1.2", 1_200), ("2.2", 2_200)] {
            let mut w = combat_common::load(&large_foe(body), 0);
            w.set_game_for_test(game);
            let (events, _) = w.step(&[cmd(
                1,
                combat_common::attack(creature(), QueueMode::Replace),
            )]);
            let apart = struck_at(&mut w, events).expect("the blow fell");
            // Outside both bodies, and within the gap of two fighters.
            assert!(
                (radius + 410..=radius + 400 + cotoroid_core::MELEE_GAP_MM).contains(&apart),
                "{game:?} {body}: {apart}"
            );
        }
    }
}

#[test]
fn a_large_creature_strikes_from_where_its_body_ends_in_both_games() {
    use scripts_common::{E, act, call, d, tag};
    for game in GAMES {
        let mut m = large_foe("2.2");
        m.script(
            "syn_load",
            vec![d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![d(
                        "ActionAttack",
                        vec![call("GetFirstPC", vec![]), E::I(0)],
                    )]),
                ],
            )],
        );
        m.on_module_load("syn_load");
        let mut w = combat_common::load(&m, 0);
        w.set_game_for_test(game);
        let apart = struck_at(&mut w, Vec::new()).expect("the blow fell");
        assert!((2_610..=3_220).contains(&apart), "{game:?}: {apart}");
    }
}

#[test]
fn a_walk_past_a_large_creature_keeps_its_whole_body_away_in_both_games() {
    for game in GAMES {
        // The room is 3 m wide: 0.9 m and 0.4 m leave a way on one side.
        let mut m = base((0.5, 2.4), "0.4");
        with_a_large_creature(&mut m, "0.9", "0.35");
        move_git(&mut m, "Creature List", 0, 1.5, 1.0);
        let mut w = world(&m);
        w.set_game_for_test(game);
        let there = pos_of(&w, creature());
        w.step(&[cmd(1, move_intent(player(), 2_600, 2_400))]);
        let (positions, events) = walk(&mut w, player(), 300);
        assert!(reached(&events, player()), "{game:?}");
        for p in &positions {
            assert!(ground(*p, there) >= 1_310 * 1_310, "{game:?} {p:?}");
        }
    }
}

#[test]
fn a_large_creature_walks_a_corridor_narrower_than_its_body_in_both_games() {
    for game in GAMES {
        // The lane is 1 m wide. What it keeps from walls is another column.
        let mut m = lane(2);
        with_a_large_creature(&mut m, "1.2", "0.45");
        m.set("module.ifo", "Mod_Entry_X", Value::Float(0.5));
        m.set("module.ifo", "Mod_Entry_Y", Value::Float(0.5));
        let mut w = world(&m);
        w.set_game_for_test(game);
        w.set_test_party(creature(), vec![creature(), player()]);
        w.step(&[cmd(1, move_intent(creature(), 7_000, 3_500))]);
        let (_, events) = walk(&mut w, creature(), 300);
        assert!(reached(&events, creature()), "{game:?}");
    }
}

#[test]
fn a_large_creature_is_in_range_of_a_talk_or_a_skill_from_where_its_body_ends() {
    let mut m = large_foe("4.0");
    interact_common::move_object(&mut m, "Creature List", 0, 5.0, 0.5);
    let w = combat_common::load(&m, 0);
    let apart = ground(pos_of(&w, player()), pos_of(&w, creature())).isqrt();
    assert_eq!(apart, 4_500);
    // Farther than a talk reaches (4 m), but as near as the bodies come.
    assert_eq!(w.past_bodies_mm(player(), creature(), 4_000), 5_020);
    assert!(w.in_reach_of(player(), creature(), 4_000));
    assert!(w.in_reach_of(player(), creature(), 1_500));
    // Two people are in no range they were not in before.
    let mut m = combat_common::module();
    m.file("appearance.2da", appearance_with("0.4"));
    let w = combat_common::load(&m, 0);
    for range in [1_500, 2_000, 4_000] {
        assert_eq!(w.past_bodies_mm(player(), creature(), range), range);
    }
}

/// The second creature attacks the player, with the first one between.
fn a_foe_behind_another() -> TestModule {
    use scripts_common::{E, act, call, d, s};
    let mut m = lane_of_two(1, (1.0, 5.5));
    m.script(
        "syn_load",
        vec![d(
            "AssignCommand",
            vec![
                call("GetObjectByTag", vec![s("SYN_CREATURE"), E::I(1)]),
                act(vec![d(
                    "ActionAttack",
                    vec![call("GetFirstPC", vec![]), E::I(0)],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    m
}

#[test]
fn a_foe_kept_off_by_another_attacks_when_that_one_is_gone_in_both_games() {
    for game in GAMES {
        let mut w = busy_world(&a_foe_behind_another());
        w.set_game_for_test(game);
        let second = EntityId::new(h::CREATURE + 1, 0);
        let mut all = Vec::new();
        for _ in 0..900 {
            all.extend(w.step(&[]).0);
        }
        assert!(combat_common::resolved(&all).is_empty(), "{game:?}");
        assert!(w.combat_stats().held_retries >= 2, "{game:?}");
        assert!(
            !all.iter()
                .any(|e| matches!(e, CoreEvent::AttackEnded { .. })),
            "{game:?}: it still wants to"
        );
        assert!(w.test_set_position(creature(), Position::new(7_500, 3_500, 0)));
        for _ in 0..300 {
            all.extend(w.step(&[]).0);
        }
        assert!(
            all.iter().any(|e| matches!(
                e,
                CoreEvent::AttackResolved { attacker, target, .. }
                    if *attacker == second && *target == player()
            )),
            "{game:?}: its turn"
        );
    }
}

#[test]
fn a_save_made_while_a_foe_waits_its_turn_goes_on_the_same() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;
    let m = a_foe_behind_another();
    let mut w = busy_world(&m);
    while w.combat_stats().held_retries == 0 {
        assert!(w.tick().0 < 900, "it never waited");
        w.step(&[]);
    }
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let mut again = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    for tick in 0..300 {
        assert_eq!(w.step(&[]), again.step(&[]), "{tick}");
    }
}

// ---- the range of using a placeable (amendment 34) --------------

/// KotOR I: personal space plus 0.75 m; KotOR II keeps its fixed 1.5 m.
#[test]
fn the_range_of_using_a_placeable_follows_the_body_in_kotor_i_only_adr15_a34() {
    for (game, want) in [
        (cotoroid_resources::GameId::K1, 400 + 750),
        (cotoroid_resources::GameId::K2, 1_500),
    ] {
        let mut w = world(&with_box());
        w.set_game_for_test(game);
        assert_eq!(w.body_radius_mm(player()), Some(400), "{game:?}");
        assert_eq!(w.placeable_range_mm(player()), want, "{game:?}");
        assert_eq!(
            w.act_range_mm(player(), cotoroid_protocol::DefaultAction::OpenContainer),
            want,
            "{game:?}"
        );
        // Doors and talks keep their own ranges.
        assert_eq!(
            w.act_range_mm(player(), cotoroid_protocol::DefaultAction::Open),
            2_000
        );
    }
}
