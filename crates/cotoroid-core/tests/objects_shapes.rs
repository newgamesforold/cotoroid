// SPDX-License-Identifier: GPL-3.0-or-later

//! `GetFirstObjectInShape` / `GetNextObjectInShape`, the persistent-object
//! iteration and `RevealMap`, `GetSubScreenID` (ADR-0012 amendment 5,
//! `specs/scheduler.md` sections 16 and 18) on the synthetic module with
//! hand-assembled scripts. Nothing here comes from game content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::{LoadedModule, World};
use cotoroid_protocol::{CoreEvent, EntityId, Position, PresentationChange};
use perception_common::{add_creature, by_tag, load, module, run};
use scripts_common::{E, St, TestModule, call, d, h};

fn loc(x: f32, y: f32, z: f32) -> E {
    call("Location", vec![E::V(x, y, z), E::F(0.0)])
}

/// `SetLocalNumber(<object>, 0, k)`.
fn mark(object: E, k: i32) -> St {
    d("SetLocalNumber", vec![object, E::I(0), E::I(k)])
}

fn first(shape: i32, size: f32, at: E, los: i32, filter: i32, origin: E) -> E {
    call(
        "GetFirstObjectInShape",
        vec![E::I(shape), E::F(size), at, E::I(los), E::I(filter), origin],
    )
}

fn next(shape: i32, size: f32, at: E, los: i32, filter: i32, origin: E) -> E {
    call(
        "GetNextObjectInShape",
        vec![E::I(shape), E::F(size), at, E::I(los), E::I(filter), origin],
    )
}

const SPHERE: i32 = 4;
const CUBE: i32 = 2;
const CYLINDER: i32 = 0;
const CONE: i32 = 1;
const CREATURES: i32 = 1;
const DOORS: i32 = 8;

fn zero() -> E {
    E::V(0.0, 0.0, 0.0)
}

/// The order marks of every entity (`k` set by [`mark`]), by handle.
fn order(world: &World) -> Vec<(EntityId, i8)> {
    world
        .scripts()
        .expect("scripts on")
        .objects
        .iter()
        .filter_map(|(id, o)| o.locals.numbers.get(&0).map(|k| (*id, *k)))
        .collect()
}

/// A module whose load script runs `body`; returns the world after a tick.
fn run_once(mut m: TestModule, body: Vec<St>) -> LoadedModule {
    m.script("t_shape", body);
    m.on_module_load("t_shape");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    loaded
}

/// Four creatures in a row on `y = 1`; the player stands at `(0.5, 0.5)`.
fn row() -> TestModule {
    let mut m = module();
    add_creature(&mut m, "t_a", "T_A", (2.5, 1.0, 0.0), 1, Some(0));
    add_creature(&mut m, "t_b", "T_B", (1.0, 1.0, 0.0), 1, Some(0));
    add_creature(&mut m, "t_c", "T_C", (3.4, 1.0, 0.0), 1, Some(0));
    add_creature(&mut m, "t_d", "T_D", (4.0, 1.0, 0.0), 1, Some(0));
    m
}

#[test]
fn a_sphere_lists_what_is_inside_nearest_first_and_ends_with_invalid() {
    let at = || loc(2.0, 1.0, 0.0);
    let body = vec![
        mark(first(SPHERE, 1.5, at(), 0, CREATURES, zero()), 1),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 2),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 3),
        // The fourth answer is invalid: a mark on it changes nothing.
        d(
            "SetGlobalNumber",
            vec![
                scripts_common::s("syn_num"),
                call(
                    "GetIsObjectValid",
                    vec![next(SPHERE, 1.5, at(), 0, CREATURES, zero())],
                ),
            ],
        ),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    let (a, b, c) = (by_tag(w, "T_A"), by_tag(w, "T_B"), by_tag(w, "T_C"));
    // A is 0.5 m from the centre, B 1.0 m, C 1.4 m; D (2.0 m) and the
    // player (1.58 m) are outside.
    assert_eq!(order(w), vec![(a, 1), (b, 2), (c, 3)]);
    assert_eq!(w.scripts().unwrap().globals.numbers["syn_num"], 0);
    let stats = w.objects_stats();
    assert_eq!(stats.shape_first_calls, 1);
    assert_eq!(stats.shape_next_calls, 3);
    assert_eq!(stats.shape_objects, 3);
}

#[test]
fn the_object_filter_selects_kinds_by_bit() {
    // Around the door at (6, 2): the creature at (8.5, 2.5) is 2.55 m away.
    let at = || loc(6.0, 2.0, 0.0);
    // A door-only query finds the door and has no second answer; the
    // combined query finds the door (0 m) and then the creature (2.55 m).
    let body = vec![
        mark(first(SPHERE, 3.0, at(), 0, DOORS, zero()), 1),
        mark(next(SPHERE, 3.0, at(), 0, DOORS, zero()), 9),
        mark(first(SPHERE, 3.0, at(), 0, CREATURES | DOORS, zero()), 2),
        mark(next(SPHERE, 3.0, at(), 0, CREATURES | DOORS, zero()), 3),
        mark(next(SPHERE, 3.0, at(), 0, CREATURES | DOORS, zero()), 4),
    ];
    let loaded = run_once(module(), body);
    let w = &loaded.world;
    let door = by_tag(w, "SYN_DOOR");
    let creature = by_tag(w, "SYN_CREATURE");
    // The door was marked 1, then 2 by the combined query; the creature 3.
    let mut got = order(w);
    got.sort_by_key(|(id, _)| *id);
    assert_eq!(got, vec![(creature, 3), (door, 2)]);
    // Nothing was marked by the `9` (a door-only query ends after the door).
    assert!(!got.iter().any(|(_, k)| *k == 9));
}

#[test]
fn a_cube_takes_half_a_side_on_every_axis() {
    let at = || loc(2.0, 1.0, 0.0);
    let body = vec![
        mark(first(CUBE, 0.6, at(), 0, CREATURES, zero()), 1),
        mark(next(CUBE, 0.6, at(), 0, CREATURES, zero()), 2),
        mark(next(CUBE, 0.6, at(), 0, CREATURES, zero()), 3),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    // Only A (dx 0.5) is inside 0.6 m on every axis: B is 1.0 m away.
    assert_eq!(order(w), vec![(by_tag(w, "T_A"), 1)]);
}

#[test]
fn a_cylinder_and_a_cone_use_the_origin_and_the_ground_plane() {
    // Axis from (0, 1) to (4, 1) along +X: A, B, C and D are on it.
    let origin = || E::V(0.0, 1.0, 0.0);
    let target = || loc(4.0, 1.0, 0.0);
    let body = vec![
        mark(first(CYLINDER, 0.5, target(), 0, CREATURES, origin()), 1),
        mark(next(CYLINDER, 0.5, target(), 0, CREATURES, origin()), 2),
        mark(next(CYLINDER, 0.5, target(), 0, CREATURES, origin()), 3),
        mark(next(CYLINDER, 0.5, target(), 0, CREATURES, origin()), 4),
        mark(next(CYLINDER, 0.5, target(), 0, CREATURES, origin()), 5),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    let (a, b, c, dd) = (
        by_tag(w, "T_A"),
        by_tag(w, "T_B"),
        by_tag(w, "T_C"),
        by_tag(w, "T_D"),
    );
    // Nearest to the target (4, 1) first: D (0), C (0.6), A (1.5), B (3.0).
    // The player at (0.5, 0.5) is inside the tube too (0.5 m off the axis,
    // 3.5 m from the target), so it comes last.
    let player = EntityId::new(h::PLAYER, 0);
    assert_eq!(order(w), vec![(player, 5), (a, 3), (b, 4), (c, 2), (dd, 1)]);

    // A cone from (0, 1) to (4, 1) with a widest radius of 0.6 m at x = 4
    // is 0.3 m wide at x = 2: the player (0.5 m off axis at x = 0.5) and
    // nothing at the apex side is out; D at the base is in.
    let body = vec![
        mark(first(CONE, 0.6, target(), 0, CREATURES, origin()), 1),
        mark(next(CONE, 0.6, target(), 0, CREATURES, origin()), 2),
        mark(next(CONE, 0.6, target(), 0, CREATURES, origin()), 3),
        mark(next(CONE, 0.6, target(), 0, CREATURES, origin()), 4),
        mark(next(CONE, 0.6, target(), 0, CREATURES, origin()), 5),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    let (a, b, c, dd) = (
        by_tag(w, "T_A"),
        by_tag(w, "T_B"),
        by_tag(w, "T_C"),
        by_tag(w, "T_D"),
    );
    assert_eq!(order(w), vec![(a, 3), (b, 4), (c, 2), (dd, 1)]);
}

/// A cylinder or cone with the default `vOrigin` (the zero
/// vector) starts at the calling creature, as Force Lightning's script needs;
/// a script with no creature caller keeps the zero vector.
#[test]
fn a_cylinder_with_no_origin_starts_at_the_calling_creature() {
    let target = || loc(4.0, 1.0, 0.0);
    let query = |k0: i32| {
        vec![
            mark(first(CYLINDER, 0.5, target(), 0, CREATURES, zero()), k0),
            mark(next(CYLINDER, 0.5, target(), 0, CREATURES, zero()), k0 + 1),
            mark(next(CYLINDER, 0.5, target(), 0, CREATURES, zero()), k0 + 2),
            mark(next(CYLINDER, 0.5, target(), 0, CREATURES, zero()), k0 + 3),
            mark(next(CYLINDER, 0.5, target(), 0, CREATURES, zero()), k0 + 4),
        ]
    };
    // Run by B at (1, 1): the axis is (1, 1)..(4, 1). D, C, A and B itself are
    // on it; the player at (0.5, 0.5) is behind B and out.
    let mut m = row();
    m.script("t_inner", query(1));
    let body = vec![d(
        "ExecuteScript",
        vec![
            scripts_common::s("t_inner"),
            call("GetObjectByTag", vec![scripts_common::s("T_B"), E::I(0)]),
        ],
    )];
    let loaded = run_once(m, body);
    let w = &loaded.world;
    let (a, b, c, dd) = (
        by_tag(w, "T_A"),
        by_tag(w, "T_B"),
        by_tag(w, "T_C"),
        by_tag(w, "T_D"),
    );
    assert_eq!(order(w), vec![(a, 3), (b, 4), (c, 2), (dd, 1)]);
    assert_eq!(w.objects_stats().shape_origin_from_caller, 1);

    // Run by the module: the axis is (0, 0)..(4, 1), which passes 0.36 m from
    // the player, so the player is in and nothing is taken from a caller.
    let loaded = run_once(row(), query(1));
    let w = &loaded.world;
    let player = EntityId::new(h::PLAYER, 0);
    assert!(order(w).iter().any(|(id, _)| *id == player));
    assert_eq!(w.objects_stats().shape_origin_from_caller, 0);
}

/// A dead creature is in no shape, so an area power
/// strikes no body.
#[test]
fn a_dead_creature_is_in_no_shape() {
    let at = || loc(2.0, 1.0, 0.0);
    let b = || call("GetObjectByTag", vec![scripts_common::s("T_B"), E::I(0)]);
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDeath", vec![]), b()],
        ),
        mark(first(SPHERE, 1.5, at(), 0, CREATURES, zero()), 1),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 2),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 3),
    ];
    let mut m = row();
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("t_b.utc", label, cotoroid_formats::gff::Value::Short(10));
    }
    let loaded = run_once(m, body);
    let w = &loaded.world;
    let (a, bb, c) = (by_tag(w, "T_A"), by_tag(w, "T_B"), by_tag(w, "T_C"));
    assert!(w.is_dead(bb), "the death effect killed B");
    // As in the sphere test, but B (1.0 m from the centre) is a body: A, then C.
    assert_eq!(order(w), vec![(a, 1), (c, 2)]);
}

#[test]
fn line_of_sight_leaves_out_what_a_wall_hides() {
    // The wall stands at x = 3.5 for y in 0..3. A at (2.5, 1) is in front of
    // it, C at (3.4, 1) too (just), D at (4.0, 1) is behind it. A sphere
    // around (2.0, 1) of 2.5 m reaches all of them.
    let at = || loc(2.0, 1.0, 0.0);
    let all = || {
        vec![
            mark(first(SPHERE, 2.5, at(), 0, CREATURES, zero()), 1),
            mark(next(SPHERE, 2.5, at(), 0, CREATURES, zero()), 2),
            mark(next(SPHERE, 2.5, at(), 0, CREATURES, zero()), 3),
            mark(next(SPHERE, 2.5, at(), 0, CREATURES, zero()), 4),
            mark(next(SPHERE, 2.5, at(), 0, CREATURES, zero()), 5),
        ]
    };
    let loaded = run_once(row(), all());
    let w = &loaded.world;
    let dd = by_tag(w, "T_D");
    assert!(order(w).iter().any(|(id, _)| *id == dd), "no wall check");

    let los = || {
        vec![
            mark(first(SPHERE, 2.5, at(), 1, CREATURES, zero()), 1),
            mark(next(SPHERE, 2.5, at(), 1, CREATURES, zero()), 2),
            mark(next(SPHERE, 2.5, at(), 1, CREATURES, zero()), 3),
            mark(next(SPHERE, 2.5, at(), 1, CREATURES, zero()), 4),
            mark(next(SPHERE, 2.5, at(), 1, CREATURES, zero()), 5),
        ]
    };
    let loaded = run_once(row(), los());
    let w = &loaded.world;
    let dd = by_tag(w, "T_D");
    assert!(
        !order(w).iter().any(|(id, _)| *id == dd),
        "T_D is behind the wall"
    );
    assert!(order(w).iter().any(|(id, _)| *id == by_tag(w, "T_A")));
}

#[test]
fn next_without_first_answers_invalid_and_each_run_has_its_own_iteration() {
    let at = || loc(2.0, 1.0, 0.0);
    // A run that asks `Next` first gets nothing (and the counter says so).
    let loaded = run_once(
        row(),
        vec![mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 1)],
    );
    assert!(order(&loaded.world).is_empty());
    assert_eq!(loaded.world.objects_stats().shape_next_without_first, 1);

    // A nested run (ExecuteScript) does not disturb the outer iteration:
    // the outer run's `Next` continues where its `First` stopped.
    let mut m = row();
    m.script(
        "t_inner",
        vec![mark(
            first(SPHERE, 1.5, loc(2.0, 1.0, 0.0), 0, CREATURES, zero()),
            7,
        )],
    );
    let body = vec![
        mark(first(SPHERE, 1.5, at(), 0, CREATURES, zero()), 1),
        d(
            "ExecuteScript",
            vec![scripts_common::s("t_inner"), E::SelfObj],
        ),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 2),
    ];
    let loaded = run_once(m, body);
    let w = &loaded.world;
    let (a, b) = (by_tag(w, "T_A"), by_tag(w, "T_B"));
    // The inner run marked A with 7 (its own first), then the outer `Next`
    // marked B with 2: the inner run did not advance the outer cursor, and
    // the outer `Next` did not continue the inner list.
    assert_eq!(order(w), vec![(a, 7), (b, 2)]);
}

#[test]
fn destruction_is_deferred_so_the_run_still_walks_the_whole_list() {
    let at = || loc(2.0, 1.0, 0.0);
    let body = vec![
        mark(first(SPHERE, 1.5, at(), 0, CREATURES, zero()), 1),
        d(
            "DestroyObject",
            vec![call("GetObjectByTag", vec![scripts_common::s("T_B")])],
        ),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 2),
        mark(next(SPHERE, 1.5, at(), 0, CREATURES, zero()), 3),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    // B (second in the list) was still alive when `Next` reached it, so C
    // was third; the destruction then removed B from the world.
    let (a, c) = (by_tag(w, "T_A"), by_tag(w, "T_C"));
    assert_eq!(order(w), vec![(a, 1), (c, 3)]);
    assert!(
        !w.scripts().unwrap().tags.contains_key("t_b"),
        "T_B is gone"
    );
}

// ---- persistent objects -------------------------------------------------------

#[test]
fn a_trigger_lists_the_creatures_inside_it() {
    // The trigger SYN_TRIG covers x 4.5..5.5, y 1..2. Put two creatures in
    // it and one outside; the load script walks the occupants after the
    // occupancy is known (the trigger phase of the first tick).
    let mut m = module();
    add_creature(&mut m, "t_in1", "T_IN1", (4.8, 1.2, 0.0), 1, Some(0));
    add_creature(&mut m, "t_in2", "T_IN2", (5.2, 1.6, 0.0), 1, Some(0));
    add_creature(&mut m, "t_out", "T_OUT", (7.0, 1.0, 0.0), 1, Some(0));
    let zone = || call("GetObjectByTag", vec![scripts_common::s("SYN_TRIG")]);
    let body = vec![d(
        "DelayCommand",
        vec![
            E::F(0.5),
            scripts_common::act(vec![
                mark(call("GetFirstInPersistentObject", vec![zone(), E::I(1)]), 1),
                mark(call("GetNextInPersistentObject", vec![zone(), E::I(1)]), 2),
                mark(call("GetNextInPersistentObject", vec![zone(), E::I(1)]), 3),
            ]),
        ],
    )];
    let loaded = run_once_ticks(m, body, 60);
    let w = &loaded.world;
    let (i1, i2) = (by_tag(w, "T_IN1"), by_tag(w, "T_IN2"));
    assert_eq!(order(w), vec![(i1, 1), (i2, 2)]);
    let stats = w.objects_stats();
    assert_eq!(stats.resident_first_calls, 1);
    assert_eq!(stats.resident_next_calls, 2);
}

fn run_once_ticks(mut m: TestModule, body: Vec<St>, ticks: u64) -> LoadedModule {
    m.script("t_shape", body);
    m.on_module_load("t_shape");
    let mut loaded = load(&m);
    run(&mut loaded.world, ticks);
    loaded
}

#[test]
fn an_object_that_is_not_a_zone_has_no_residents() {
    let loaded = run_once(
        module(),
        vec![
            mark(
                call(
                    "GetFirstInPersistentObject",
                    vec![call("GetObjectByTag", vec![scripts_common::s("SYN_DOOR")])],
                ),
                1,
            ),
            mark(call("GetNextInPersistentObject", vec![E::Invalid]), 2),
        ],
    );
    assert!(order(&loaded.world).is_empty());
    let stats = loaded.world.objects_stats();
    assert_eq!(stats.resident_not_a_zone, 1);
    assert_eq!(stats.resident_next_without_first, 1);
}

// ---- RevealMap and GetSubScreenID ----------------------------------------------

#[test]
fn reveal_map_is_state_and_an_event() {
    let mut m = module();
    m.script(
        "t_map",
        vec![
            d("RevealMap", vec![E::V(1.0, 2.0, 0.0), E::I(4)]),
            d("RevealMap", vec![]),
            d(
                "SetGlobalNumber",
                vec![scripts_common::s("syn_num"), call("GetSubScreenID", vec![])],
            ),
        ],
    );
    m.on_module_load("t_map");
    let mut loaded = load(&m);
    let (events, snapshot) = loaded.world.step(&[]);
    let map = &snapshot.presentation.map;
    assert!(map.all, "no point and the default radius reveal it all");
    assert_eq!(map.reveals.len(), 1);
    assert_eq!(map.reveals[0].position, Position::new(1000, 2000, 0));
    assert_eq!(map.reveals[0].radius, 4);
    let changes: Vec<&PresentationChange> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation { change, .. } => Some(change),
            _ => None,
        })
        .collect();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(matches!(
        changes[0],
        PresentationChange::MapReveal {
            position: Some(_),
            radius: 4
        }
    ));
    assert!(matches!(
        changes[1],
        PresentationChange::MapReveal {
            position: None,
            radius: -1
        }
    ));
    // The core knows no open screen: `SUBSCREEN_ID_NONE`.
    assert_eq!(
        loaded.world.scripts().unwrap().globals.numbers["syn_num"],
        0
    );
    assert_eq!(loaded.world.objects_stats().sub_screen_reads, 1);
    assert_eq!(loaded.world.objects_stats().reveal_map_calls, 2);
}

// ---- the area (ADR-0012 amendment 7) --------------------------------------------

fn area_first(area: E, filter: i32) -> E {
    call("GetFirstObjectInArea", vec![area, E::I(filter)])
}

fn area_next(area: E, filter: i32) -> E {
    call("GetNextObjectInArea", vec![area, E::I(filter)])
}

/// The area lists every entity of the filtered kinds, in handle order (the
/// player first), and then answers `OBJECT_INVALID`; the area named by
/// `OBJECT_INVALID` (the caller's), by the area object and by a live entity
/// is the same one.
#[test]
fn the_area_lists_the_creatures_in_handle_order_and_ends_with_invalid() {
    let body = vec![
        mark(area_first(E::Invalid, CREATURES), 1),
        mark(area_next(E::Invalid, CREATURES), 2),
        mark(area_next(E::Invalid, CREATURES), 3),
        mark(area_next(E::Invalid, CREATURES), 4),
        mark(area_next(E::Invalid, CREATURES), 5),
        mark(area_next(E::Invalid, CREATURES), 6),
        // The seventh answer is invalid: a mark on it changes nothing.
        mark(area_next(E::Invalid, CREATURES), 9),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    let player = w.player().expect("a player");
    let ids = [
        player,
        by_tag(w, "SYN_CREATURE"),
        by_tag(w, "T_A"),
        by_tag(w, "T_B"),
        by_tag(w, "T_C"),
        by_tag(w, "T_D"),
    ];
    let mut got = order(w);
    got.sort_by_key(|(_, k)| *k);
    assert_eq!(
        got,
        ids.iter()
            .zip(1..)
            .map(|(id, k)| (*id, k))
            .collect::<Vec<_>>()
    );
    let stats = w.objects_stats();
    assert_eq!(stats.area_first_calls, 1);
    assert_eq!(stats.area_next_calls, 6);
    assert_eq!(stats.area_objects, 6);
    assert_eq!(stats.area_unknown, 0);
}

/// ADR-0012 amendment 38 (`AREA-DEAD-001`): a dead creature is not in the
/// area's list, from its death on. The death script of the last foe counts the
/// hostile creatures left, and the battle is won at none.
#[test]
fn the_area_does_not_list_a_dead_creature() {
    let b = || call("GetObjectByTag", vec![scripts_common::s("T_B"), E::I(0)]);
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDeath", vec![]), b()],
        ),
        mark(area_first(E::Invalid, CREATURES), 1),
        mark(area_next(E::Invalid, CREATURES), 2),
        mark(area_next(E::Invalid, CREATURES), 3),
        mark(area_next(E::Invalid, CREATURES), 4),
        mark(area_next(E::Invalid, CREATURES), 5),
        // The sixth answer is invalid: a mark on it changes nothing.
        mark(area_next(E::Invalid, CREATURES), 9),
    ];
    let mut m = row();
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("t_b.utc", label, cotoroid_formats::gff::Value::Short(10));
    }
    let loaded = run_once(m, body);
    let w = &loaded.world;
    let bb = by_tag(w, "T_B");
    assert!(w.is_dead(bb), "the death effect killed B");
    let mut got = order(w);
    got.sort_by_key(|(_, k)| *k);
    assert_eq!(
        got,
        vec![
            (w.player().expect("a player"), 1),
            (by_tag(w, "SYN_CREATURE"), 2),
            (by_tag(w, "T_A"), 3),
            (by_tag(w, "T_C"), 4),
            (by_tag(w, "T_D"), 5),
        ]
    );
}

#[test]
fn the_area_filter_selects_kinds_and_any_live_object_names_the_area() {
    let door_then_creature = vec![
        mark(area_first(call("GetArea", vec![E::SelfObj]), DOORS), 1),
        // A door-only query has no second answer.
        mark(area_next(call("GetArea", vec![E::SelfObj]), DOORS), 9),
        // A live entity names the area it stands in.
        mark(
            area_first(
                call("GetObjectByTag", vec![scripts_common::s("T_A")]),
                DOORS,
            ),
            2,
        ),
    ];
    let loaded = run_once(row(), door_then_creature);
    let w = &loaded.world;
    let door = by_tag(w, "SYN_DOOR");
    // The second query marked the door again with 2; nothing got a 9.
    assert_eq!(order(w), vec![(door, 2)]);
}

#[test]
fn the_module_names_no_area_and_a_next_without_a_first_answers_invalid() {
    let loaded = run_once(
        row(),
        vec![
            mark(area_first(call("GetModule", vec![]), CREATURES), 1),
            mark(area_next(E::Invalid, CREATURES), 2),
        ],
    );
    let w = &loaded.world;
    assert!(order(w).is_empty());
    let stats = w.objects_stats();
    assert_eq!(stats.area_unknown, 1);
    assert_eq!(stats.area_next_without_first, 1);
}

/// A script that walks the area and destroys what it finds sees the whole
/// list (destruction is deferred, as in the shape queries).
#[test]
fn a_walk_over_the_area_may_destroy_what_it_finds() {
    let body = vec![
        mark(area_first(E::Invalid, CREATURES), 1),
        d(
            "DestroyObject",
            vec![call("GetObjectByTag", vec![scripts_common::s("T_B")])],
        ),
        mark(area_next(E::Invalid, CREATURES), 2),
        mark(area_next(E::Invalid, CREATURES), 3),
        mark(area_next(E::Invalid, CREATURES), 4),
        mark(area_next(E::Invalid, CREATURES), 5),
        mark(area_next(E::Invalid, CREATURES), 6),
    ];
    let loaded = run_once(row(), body);
    let w = &loaded.world;
    assert!(
        !w.scripts().unwrap().tags.contains_key("t_b"),
        "T_B is gone"
    );
    // Player 1, SYN_CREATURE 2, T_A 3, (T_B 4 destroyed after the mark),
    // T_C 5, T_D 6.
    let got: Vec<i8> = {
        let mut v = order(w);
        v.sort_by_key(|(_, k)| *k);
        v.into_iter().map(|(_, k)| k).collect()
    };
    assert_eq!(got, vec![1, 2, 3, 5, 6]);
}
