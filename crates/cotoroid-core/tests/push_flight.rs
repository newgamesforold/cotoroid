// SPDX-License-Identifier: GPL-3.0-or-later

//! (Provisional) A pushed creature travels to the push's end point
//! over half a second and stops at the first body in the way, instead of
//! appearing there in one tick (`effects::flight`). Synthetic module and tables; no game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::effects::flight::PUSH_FLIGHT_TICKS;
use cotoroid_core::{EffectKind, World};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, EffectDuration, EntityId, Position, ScriptObject};

use combat_common::*;
use scripts_common::{TestModule, call, d};

fn pos(world: &World, id: EntityId) -> Position {
    world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == id)
        .expect("entity")
        .position
}

fn dist_mm(a: Position, b: Position) -> i64 {
    let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
    i64::try_from(u64::try_from(dx * dx + dy * dy).unwrap_or(0).isqrt()).unwrap_or(0)
}

fn moves_of(events: &[CoreEvent], id: EntityId) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::EntityMoved { entity, .. } if *entity == id))
        .count()
}

/// The push of `id` from `centre`, as an instant `EffectForcePushTargeted`
/// that ignores the walkmesh edges.
fn push_from(world: &mut World, id: EntityId, centre: [i32; 2]) -> Vec<CoreEvent> {
    world.test_apply_effect(
        id,
        EffectKind::ForcePushTargeted {
            centre: Some(centre),
            ignore_line: true,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    world.test_take_events()
}

/// The combat module with every creature's body `radius_m` metres
/// (`creperspace` added to the synthetic `appearance.2da`).
fn with_bodies(radius_m: &str) -> TestModule {
    let mut m = module();
    let current = m.current("appearance.2da").expect("appearance");
    let table = TwoDa::parse(&current).expect("2da");
    let mut columns: Vec<String> = table.columns.clone();
    columns.push("creperspace".into());
    let mut out = TwoDa::new(columns);
    for r in 0..table.row_count() {
        let mut row: Vec<Option<String>> = (0..table.columns.len())
            .map(|c| table.cell(r, c).map(str::to_owned))
            .collect();
        row.push(Some(radius_m.into()));
        out.push_row(row);
    }
    m.file("appearance.2da", out.to_binary().expect("2da"));
    m
}

#[test]
fn a_push_travels_to_its_end_point_over_half_a_second() {
    let mut world = load(&module(), 0);
    let c = pos(&world, creature());
    // Pushed 5 m north (+y), away from a point 1 m south of it.
    let events = push_from(
        &mut world,
        creature(),
        [
            i32::try_from(c.x_mm).unwrap(),
            i32::try_from(c.y_mm - 1_000).unwrap(),
        ],
    );
    assert_eq!(moves_of(&events, creature()), 1, "the first step now");
    let first = pos(&world, creature());
    assert!(
        (first.y_mm - c.y_mm - 5_000 / 30).abs() <= 1,
        "one thirtieth of the way: {c:?} -> {first:?}"
    );
    assert_eq!(first.x_mm, c.x_mm);
    assert!(world.push_flights().contains_key(&creature()));
    // One step a tick, the end point on the 30th.
    let mut moved = 0;
    for _ in 1..PUSH_FLIGHT_TICKS - 1 {
        moved += moves_of(&world.step(&[]).0, creature());
    }
    assert_eq!(moved, usize::try_from(PUSH_FLIGHT_TICKS).unwrap() - 2);
    assert!(
        pos(&world, creature()).y_mm < c.y_mm + 5_000,
        "not there yet"
    );
    world.step(&[]);
    assert_eq!(pos(&world, creature()).y_mm, c.y_mm + 5_000);
    assert!(world.push_flights().is_empty());
    assert_eq!(moves_of(&idle(&mut world, 10), creature()), 0, "it stays");
    assert_eq!(world.effect_stats().remaining.get("push:landed"), Some(&1));
}

#[test]
fn a_creature_thrown_at_another_stops_where_their_bodies_touch() {
    let mut world = load(&with_bodies("0.4"), 0);
    let (p, c) = (pos(&world, player()), pos(&world, creature()));
    let gap = dist_mm(p, c);
    assert!(gap > 800 && gap < 5_000, "the synthetic layout: {gap}");
    // The centre 100 mm beyond the creature, away from the player: the push
    // throws the creature at the player.
    let (dx, dy) = (c.x_mm - p.x_mm, c.y_mm - p.y_mm);
    let centre = [
        i32::try_from(c.x_mm + dx * 100 / gap).unwrap(),
        i32::try_from(c.y_mm + dy * 100 / gap).unwrap(),
    ];
    push_from(&mut world, creature(), centre);
    idle(&mut world, PUSH_FLIGHT_TICKS + 2);
    let end = dist_mm(pos(&world, player()), pos(&world, creature()));
    assert!(
        (800..800 + 60).contains(&end),
        "stopped at the player's body, not through it: {end}"
    );
    // Without bodies it flies the whole 5 m, through the player.
    let mut world = load(&module(), 0);
    push_from(&mut world, creature(), centre);
    idle(&mut world, PUSH_FLIGHT_TICKS + 2);
    assert!(dist_mm(c, pos(&world, creature())) > 4_900);
}

#[test]
fn a_jump_ends_a_flight_where_it_stands() {
    let mut m = module();
    m.script(
        "t_jump",
        vec![d(
            "JumpToLocation",
            vec![call("GetLocation", vec![call("GetFirstPC", vec![])])],
        )],
    );
    m.hook("syn_d.utd", "OnUnlock", "t_jump");
    let mut world = load(&m, 0);
    let c = pos(&world, creature());
    push_from(
        &mut world,
        creature(),
        [
            i32::try_from(c.x_mm).unwrap(),
            i32::try_from(c.y_mm - 1_000).unwrap(),
        ],
    );
    idle(&mut world, 5);
    let at = world.tick().0 + 1;
    assert!(world.force_script(at, "t_jump", ScriptObject::Entity(creature())));
    idle(&mut world, 4);
    assert!(world.push_flights().is_empty(), "the jump ended it");
    let after_jump = pos(&world, creature());
    assert!(
        dist_mm(after_jump, pos(&world, player())) < 2_000,
        "{after_jump:?}"
    );
    assert_eq!(
        moves_of(&idle(&mut world, PUSH_FLIGHT_TICKS), creature()),
        0
    );
    assert_eq!(
        world.effect_stats().remaining.get("push:flight_cut"),
        Some(&1)
    );
}

#[test]
fn a_save_made_in_flight_restores_the_rest_of_it() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let m = module();
    let start = |w: &mut World| {
        let c = pos(w, creature());
        push_from(
            w,
            creature(),
            [
                i32::try_from(c.x_mm).unwrap(),
                i32::try_from(c.y_mm - 1_000).unwrap(),
            ],
        );
        idle(w, 10);
    };
    let mut straight = load(&m, 0);
    start(&mut straight);
    let mut saved = load(&m, 0);
    start(&mut saved);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&saved, &info)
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
    assert_eq!(restored.push_flights(), straight.push_flights());
    for _ in 0..PUSH_FLIGHT_TICKS {
        straight.step(&[]);
        restored.step(&[]);
        assert_eq!(pos(&restored, creature()), pos(&straight, creature()));
    }
    assert!(restored.push_flights().is_empty());
}

/// The combat module with bodies of 0.4 m, the player entering at (5, 2) m
/// and the door's closed walkmesh: a wall on `x = 6 m` from `y = 1 m` to
/// `y = 3 m` (the layout of `tests/blocking.rs`). Room 0 has its wall of
/// non-walkable squares at `x = 3..4 m`, `y < 3 m`.
fn with_door() -> TestModule {
    use crate::perception_common::{door_dwk, room0_with_wall, surfacemat};
    use cotoroid_core::synthetic::WALL_MATERIAL;
    use cotoroid_formats::gff::Value;

    let mut m = with_bodies("0.4");
    m.file("surfacemat.2da", surfacemat());
    m.file("syn_r0.wok", room0_with_wall());
    m.file("syn_md0.dwk", door_dwk(WALL_MATERIAL));
    m.set("module.ifo", "Mod_Entry_X", Value::Float(5.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(2.0));
    m
}

/// Pushes `id` from `centre` and lets the flight end.
fn push_and_land(world: &mut World, id: EntityId, centre: [i32; 2], ignore_line: bool) -> Position {
    world.test_apply_effect(
        id,
        EffectKind::ForcePushTargeted {
            centre: Some(centre),
            ignore_line,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    idle(world, PUSH_FLIGHT_TICKS + 2);
    assert!(world.push_flights().is_empty());
    pos(world, id)
}

#[test]
fn a_push_stops_at_a_closed_door_whether_or_not_it_follows_the_walkmesh() {
    // A creature pushed at a closed door flew
    // through it into a room nobody could enter. The floor runs on under the
    // door, so the walkmesh does not stop it.
    for ignore_line in [true, false] {
        let mut world = load(&with_door(), 0);
        let p = pos(&world, player());
        assert_eq!((p.x_mm, p.y_mm), (5_000, 2_000));
        let end = push_and_land(&mut world, player(), [4_000, 2_000], ignore_line);
        // Its body (0.4 m) rests against the door at x = 6 m.
        assert!(
            (5_500..=5_600).contains(&end.x_mm) && end.y_mm == 2_000,
            "ignore_line {ignore_line}: {end:?}"
        );
        assert_eq!(
            world
                .effect_stats()
                .remaining
                .get("push:stopped_by_footprint"),
            Some(&1)
        );
    }
}

#[test]
fn a_push_passes_an_open_door() {
    use cotoroid_formats::gff::{Gff, Value};

    let mut m = with_door();
    let name = format!("{}.git", cotoroid_core::synthetic::SYNTHETIC_AREA);
    let mut g = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    let doors = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Door List")
        .expect("doors");
    let Value::List(items) = &mut doors.value else {
        panic!("not a list");
    };
    items[0].push("OpenState", Value::Byte(1));
    m.file(&name, g.to_bytes().expect("git"));
    let mut world = load(&m, 0);
    let end = push_and_land(&mut world, player(), [4_000, 2_000], true);
    assert_eq!(end.x_mm, 10_000, "{end:?}");
}

#[test]
fn a_creature_against_a_door_can_be_pushed_away_from_it() {
    let mut world = load(&with_door(), 0);
    // To the door first, then back west from a point beyond the door.
    let at_door = push_and_land(&mut world, player(), [4_000, 2_000], true);
    let end = push_and_land(&mut world, player(), [7_000, 2_000], true);
    assert!(end.x_mm < at_door.x_mm - 1_000, "{at_door:?} -> {end:?}");
}

#[test]
fn a_push_that_follows_the_walkmesh_still_ends_at_a_wall() {
    // Due west into the wall of non-walkable squares whose east side is
    // x = 4 m: the walkmesh ends the push there, as before.
    let mut world = load(&with_door(), 0);
    let end = push_and_land(&mut world, player(), [6_000, 2_000], false);
    assert!((4_000..=4_050).contains(&end.x_mm), "{end:?}");
    assert_eq!(end.y_mm, 2_000);
}

#[test]
fn a_creature_that_is_not_on_the_walkmesh_is_not_pushed_along_it() {
    let mut world = load(&with_door(), 0);
    // Thrown 5 m north out of room 0 (0..4 m) by a push that ignores the
    // walkmesh: it now stands on no floor.
    let off = push_and_land(&mut world, player(), [5_000, 1_000], true);
    assert_eq!((off.x_mm, off.y_mm), (5_000, 7_000));
    // A push that follows the walkmesh has no floor to test its way against
    // and moves nothing (before: the whole 5 m, unchecked).
    let end = push_and_land(&mut world, player(), [5_000, 6_000], false);
    assert_eq!(end, off);
    assert_eq!(world.effect_stats().remaining.get("push:blocked"), Some(&1));
}
