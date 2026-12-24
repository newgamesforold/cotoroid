// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Safe-location resolution (ADR-0015 amendment 18) on the
//! synthetic module: a creature made on a taken point stands beside it, a
//! jump onto a creature lands beside it with its facing, a jump with nowhere
//! free fails, and without personal spaces nothing changes. Nothing here
//! comes from game content.
//!
//! The synthetic module: room 0 is `0..6 x 0..4 m` with a wall of
//! non-walkable squares at `x = 3..4 m`, `y < 3 m`; the first placeable is at
//! (1.5, 3.5) m.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::{LoadedModule, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{EntityId, Position};
use perception_common::{by_tag, load, module, obj, run, surfacemat, twoda};
use scripts_common::{E, St, TestModule, act, call, d, s};

const CREATURE: i32 = 1;

fn loc(x: f32, y: f32, facing: f32) -> E {
    call("Location", vec![E::V(x, y, 0.0), E::F(facing)])
}

fn create(template: &str, at: (f32, f32)) -> St {
    d(
        "CreateObject",
        vec![E::I(CREATURE), s(template), loc(at.0, at.1, 0.0), E::I(0)],
    )
}

/// A template `name` (a copy of the synthetic creature) with tag `tag`.
fn template(m: &mut TestModule, name: &str, tag: &str) {
    let file = format!("{name}.utc");
    let base = m.current("syn_c.utc").expect("template");
    m.file(&file, base);
    m.set(
        &file,
        "TemplateResRef",
        Value::ResRef(cotoroid_formats::gff::ResRef::new(name)),
    );
    m.set(&file, "Tag", Value::ExoString(tag.to_owned()));
}

/// The synthetic module, the player entering at (5.0, 3.5) m, with personal
/// space `perspace` metres for every creature (row 0), or no
/// `appearance.2da` at all.
fn base(perspace: Option<&str>) -> TestModule {
    let mut m = module();
    m.file("surfacemat.2da", surfacemat());
    if let Some(p) = perspace {
        m.file(
            "appearance.2da",
            twoda(
                &["label", "modeltype", "race", "modela", "perspace"],
                &[&["syn", "F", "syn_mc", "****", p]],
            ),
        );
    }
    m.set("module.ifo", "Mod_Entry_X", Value::Float(5.0));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(3.5));
    template(&mut m, "t_a", "T_A");
    template(&mut m, "t_b", "T_B");
    m
}

/// Runs `body` half a second after the module loads.
fn later(body: Vec<St>) -> St {
    d("DelayCommand", vec![E::F(0.5), act(body)])
}

fn run_script(mut m: TestModule, body: Vec<St>, ticks: u64) -> LoadedModule {
    m.script("t_make", body);
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, ticks);
    loaded
}

fn at(w: &World, id: EntityId) -> Position {
    w.placement(id).expect("placed").0
}

fn ground_mm(a: Position, b: Position) -> f64 {
    let (dx, dy) = ((a.x_mm - b.x_mm) as f64, (a.y_mm - b.y_mm) as f64);
    (dx * dx + dy * dy).sqrt()
}

/// The Ebon Hawk case: two creatures made at one
/// point. The second stands on the first ring, the nearest point east.
#[test]
fn a_creature_made_on_a_taken_point_stands_on_the_first_free_ring_point() {
    let loaded = run_script(
        base(Some("0.4")),
        vec![create("t_a", (1.0, 1.0)), create("t_b", (1.0, 1.0))],
        2,
    );
    let w = &loaded.world;
    let a = at(w, by_tag(w, "T_A"));
    let b = at(w, by_tag(w, "T_B"));
    assert_eq!((a.x_mm, a.y_mm), (1_000, 1_000));
    assert_eq!((b.x_mm, b.y_mm), (2_000, 1_000));
    assert_eq!(w.objects_stats().created_moved_off, 1);
}

/// Personal spaces add up; a point just outside both is free.
#[test]
fn a_point_outside_both_personal_spaces_is_not_taken() {
    let loaded = run_script(
        base(Some("0.4")),
        vec![create("t_a", (1.0, 1.0)), create("t_b", (1.0, 1.85))],
        2,
    );
    let w = &loaded.world;
    let b = at(w, by_tag(w, "T_B"));
    assert_eq!((b.x_mm, b.y_mm), (1_000, 1_850));
    assert_eq!(w.objects_stats().created_moved_off, 0);
}

/// A closed door's footprint is taken ground (the synthetic door
/// closes the line `x = 6 m`, `y = 1..3 m`).
#[test]
fn a_creature_made_in_a_closed_door_stands_off_it() {
    let loaded = run_script(
        base(Some("0.4")),
        vec![later(vec![create("t_a", (6.0, 2.0))])],
        60,
    );
    let w = &loaded.world;
    let a = at(w, by_tag(w, "T_A"));
    assert_ne!((a.x_mm, a.y_mm), (6_000, 2_000));
    assert!(
        ground_mm(a, Position::new(6_000, 2_000, 0)) <= 1_500.0,
        "{a:?}"
    );
    assert_eq!(w.objects_stats().created_moved_off, 1);
}

/// Without personal spaces (no `appearance.2da` row) nothing is taken: the
/// two stand on one point, as before.
#[test]
fn creatures_without_a_personal_space_take_no_room() {
    let loaded = run_script(
        base(None),
        vec![create("t_a", (1.0, 1.0)), create("t_b", (1.0, 1.0))],
        2,
    );
    let w = &loaded.world;
    assert_eq!(at(w, by_tag(w, "T_A")), at(w, by_tag(w, "T_B")));
}

/// A jump onto another creature lands beside it, facing as a
/// jump to a free point with the same location does.
#[test]
fn a_jump_onto_a_creature_lands_beside_it_with_its_facing() {
    let jump = d(
        "AssignCommand",
        vec![
            obj("T_B"),
            act(vec![d("JumpToLocation", vec![loc(1.0, 1.0, 90.0)])]),
        ],
    );
    let loaded = run_script(
        base(Some("0.4")),
        vec![
            create("t_a", (1.0, 1.0)),
            create("t_b", (5.0, 1.0)),
            later(vec![jump.clone()]),
        ],
        60,
    );
    let alone = run_script(
        base(Some("0.4")),
        vec![create("t_b", (5.0, 1.0)), later(vec![jump])],
        60,
    );
    let free = alone
        .world
        .placement(by_tag(&alone.world, "T_B"))
        .expect("placed");
    assert_eq!((free.0.x_mm, free.0.y_mm), (1_000, 1_000), "the premise");
    let w = &loaded.world;
    let (b, facing) = w.placement(by_tag(w, "T_B")).expect("placed");
    assert_eq!((b.x_mm, b.y_mm), (2_000, 1_000));
    assert_eq!(facing, free.1);
    assert_eq!(w.objects_stats().jumps_moved_off, 1);
}

/// A jump to a point with no free walkable ground within 20 m fails,
/// and the creature stays where it was.
#[test]
fn a_jump_with_nowhere_free_fails_and_the_creature_stays() {
    let jump = d(
        "AssignCommand",
        vec![
            obj("T_A"),
            act(vec![d("JumpToLocation", vec![loc(200.0, 200.0, 0.0)])]),
        ],
    );
    let loaded = run_script(base(Some("0.4")), vec![create("t_a", (1.0, 1.0)), jump], 4);
    let w = &loaded.world;
    let a = at(w, by_tag(w, "T_A"));
    assert_eq!((a.x_mm, a.y_mm), (1_000, 1_000));
    assert_eq!(w.objects_stats().jumps_failed, 1);
}

/// Two creatures that overlap at rest stay where they are.
#[test]
fn creatures_overlapping_at_rest_do_not_push_apart() {
    let mut loaded = run_script(
        base(None),
        vec![create("t_a", (1.0, 1.0)), create("t_b", (1.0, 1.0))],
        2,
    );
    let w = &mut loaded.world;
    let before = at(w, by_tag(w, "T_B"));
    run(w, 120);
    assert_eq!(at(w, by_tag(w, "T_B")), before);
}

/// A bar one metre high across all three rooms at `y = 3.4..3.6 m` (the
/// first placeable moved to (3.0, 3.5) m, given this object walkmesh): the
/// strip north of it is walkmesh but no creature can walk there.
fn barred(mut m: TestModule) -> TestModule {
    use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
    let mut w = Walkmesh::new(WalkmeshKind::Object);
    let (a, b, c, e) = (-3.5_f32, 9.5_f32, -0.1_f32, 0.1_f32);
    for (x, y, z) in [
        (a, c, 0.0),
        (b, c, 0.0),
        (b, e, 0.0),
        (a, e, 0.0),
        (a, c, 1.0),
        (b, c, 1.0),
        (b, e, 1.0),
        (a, e, 1.0),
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
        w.push_face(f, cotoroid_core::synthetic::WALL_MATERIAL);
    }
    m.file("syn_mp.pwk", w.to_bytes().expect("pwk"));
    crate::interact_common::move_object(&mut m, "Placeable List", 0, 3.0, 3.5);
    m
}

/// "reachable" goes round the placeables (such as a cage of
/// placeables). A jump onto a creature standing just south
/// of a bar does not land on the ring point north of the bar, which the
/// walkmesh alone reaches through it; it takes the next point the party
/// could walk to.
#[test]
fn a_jump_does_not_land_behind_a_placeable_it_cannot_walk_round() {
    let jump = d(
        "AssignCommand",
        vec![
            obj("T_B"),
            act(vec![d("JumpToLocation", vec![loc(5.5, 3.0, 0.0)])]),
        ],
    );
    // T_C takes the first ring point, east, so the next, north, is tried.
    let script = vec![
        create("t_a", (5.5, 3.0)),
        create("t_c", (6.5, 3.0)),
        create("t_b", (1.0, 1.0)),
        later(vec![jump]),
    ];
    let setup = |m: TestModule| {
        let mut m = m;
        template(&mut m, "t_c", "T_C");
        m.set("module.ifo", "Mod_Entry_Y", Value::Float(1.0));
        m
    };
    let open = setup(base(Some("0.4")));
    let open = run_script(open, script.clone(), 60);
    let premise = at(&open.world, by_tag(&open.world, "T_B"));
    assert_eq!(
        (premise.x_mm, premise.y_mm),
        (5_500, 4_000),
        "the premise: with no bar the ring point north wins"
    );
    let m = setup(barred(base(Some("0.4"))));
    let loaded = run_script(m, script, 60);
    let w = &loaded.world;
    assert!(w.blocking_index().is_some_and(|i| !i.is_empty()));
    let b = at(w, by_tag(w, "T_B"));
    assert!(b.y_mm < 3_400, "south of the bar: {b:?}");
    assert_eq!((b.x_mm, b.y_mm), (4_500, 3_000));
    assert_eq!(w.objects_stats().jumps_moved_off, 1);
}

/// Two creatures of personal space 0.75 m made on one point: KotOR I's ring
/// search steps 1.0 m, KotOR II's steps by the personal space, so the second
/// creature's candidates are 0.75 m apart and the first free one is the one
/// 2 steps east (1.5 m, as far as the two spaces add up).
#[test]
fn a_creature_made_on_a_taken_point_steps_out_by_its_personal_space_in_kotor_ii() {
    let made_at = |game: cotoroid_resources::GameId| {
        let mut m = base(Some("0.75"));
        m.script(
            "t_make",
            vec![create("t_a", (1.0, 1.0)), create("t_b", (1.0, 1.0))],
        );
        m.on_module_load("t_make");
        let mut loaded = load(&m);
        loaded.world.set_game_for_test(game);
        run(&mut loaded.world, 2);
        let w = &loaded.world;
        let p = at(w, by_tag(w, "T_B"));
        (p.x_mm, p.y_mm)
    };
    assert_eq!(made_at(cotoroid_resources::GameId::K2), (2_500, 1_000));
    assert_ne!(made_at(cotoroid_resources::GameId::K1), (2_500, 1_000));
}
