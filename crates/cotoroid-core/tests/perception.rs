// SPDX-License-Identifier: GPL-3.0-or-later

//! Line of sight and perception (ADR-0024, `specs/perception.md`) on the
//! synthetic module: walls, closed doors, the perception phase and its
//! events in order, the `OnPerception` routines, `GetObjectSeen`,
//! `GetObjectHeard`, `GetNearestCreature` and `GetNearestObject`, the
//! `Affordances` flag, serde and determinism. Nothing here comes from game
//! content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::perception::{PerceptionKind, door_triangles};
use cotoroid_core::synthetic;
use cotoroid_core::{Command, CommandId, PERCEPTION_PERIOD_TICKS, SIGHT_EYE_HEIGHT_MM, World};
use cotoroid_formats::gff::Value;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, Facing, Position, ScriptHook};

use perception_common::*;
use scripts_common::{E, call, h};

const PERIOD: u64 = PERCEPTION_PERIOD_TICKS;
/// One second of ticks, for the tests that wait on a script delay in seconds.
const SECOND: u64 = 60;

fn mm(x: f32, y: f32, z: f32) -> Position {
    Position::new(
        (x * 1000.0).round() as i64,
        (y * 1000.0).round() as i64,
        (z * 1000.0).round() as i64,
    )
}

// ---- line of sight -----------------------------------------------------------------

#[test]
fn sight_in_an_open_room_is_clear_and_symmetric() {
    let w = load(&module()).world;
    let (a, b) = (mm(0.5, 3.5, 0.0), mm(5.5, 3.5, 0.0));
    assert_eq!(w.line_of_sight_between(a, b), Some(true));
    assert_eq!(w.line_of_sight_between(b, a), Some(true));
}

#[test]
fn a_vertical_wall_blocks_sight_and_the_gap_beside_it_does_not() {
    let w = load(&module()).world;
    let (a, b) = (mm(0.5, 1.5, 0.0), mm(5.5, 1.5, 0.0));
    assert_eq!(w.line_of_sight_between(a, b), Some(false));
    assert_eq!(w.line_of_sight_between(b, a), Some(false), "symmetric");
    // Round the end of the wall (y > 3 m) the line is clear.
    let (c, d) = (mm(0.5, 3.5, 0.0), mm(5.5, 3.5, 0.0));
    assert_eq!(w.line_of_sight_between(c, d), Some(true));
    // A segment that stops short of the wall is clear.
    assert_eq!(w.line_of_sight_between(a, mm(3.0, 1.5, 0.0)), Some(true));
}

#[test]
fn a_segment_between_points_is_blocked_by_the_wall_without_eye_heights() {
    let w = load(&module()).world;
    // The test wall is 3 m high: a segment at 1 m crosses it, one at 3.5 m
    // passes over, and none adds the eye height of a creature.
    let (a, b) = (mm(0.5, 1.5, 1.0), mm(5.5, 1.5, 1.0));
    assert_eq!(w.segment_blocked(a, b), Some(true));
    assert_eq!(w.segment_blocked(b, a), Some(true), "symmetric");
    let (high_a, high_b) = (mm(0.5, 1.5, 3.5), mm(5.5, 1.5, 3.5));
    assert_eq!(w.segment_blocked(high_a, high_b), Some(false));
    // Round the end of the wall, and short of it, the segment is clear.
    assert_eq!(
        w.segment_blocked(mm(0.5, 3.5, 1.0), mm(5.5, 3.5, 1.0)),
        Some(false)
    );
    assert_eq!(w.segment_blocked(a, mm(3.0, 1.5, 1.0)), Some(false));
}

#[test]
fn the_wall_blocks_by_its_height_not_by_its_footprint() {
    let w = load(&module()).world;
    let eye = SIGHT_EYE_HEIGHT_MM as f32 / 1000.0;
    assert!(eye < 3.0, "the test wall is higher than the eye");
    // Both ends higher than the wall (3 m) once the 1 m eye is added: the line
    // passes over.
    let z = 3.5 - eye;
    let (a, b) = (mm(0.5, 1.5, z), mm(5.5, 1.5, z));
    assert_eq!(w.line_of_sight_between(a, b), Some(true));
}

#[test]
fn a_flat_non_walkable_region_does_not_block_sight() {
    // The synthetic walkmesh's own obstruction: flat non-walkable faces at
    // z = 0 in column 3. A line at eye height passes over them.
    let mut m = module();
    m.file(
        "syn_r0.wok",
        synthetic::room_walkmeshes()[0].to_bytes().expect("wok"),
    );
    let w = load(&m).world;
    assert_eq!(
        w.line_of_sight_between(mm(0.5, 1.5, 0.0), mm(5.5, 1.5, 0.0)),
        Some(true)
    );
}

#[test]
fn a_material_that_clears_the_flag_does_not_block() {
    let mut m = module();
    m.file("syn_r0.wok", room0_with_wall_of(TRANSPARENT_MATERIAL));
    let w = load(&m).world;
    assert_eq!(
        w.line_of_sight_between(mm(0.5, 1.5, 0.0), mm(5.5, 1.5, 0.0)),
        Some(true)
    );
}

#[test]
fn a_closed_door_blocks_sight_and_an_open_door_does_not() {
    let (a, b) = (mm(5.0, 2.0, 0.0), mm(7.0, 2.0, 0.25));
    let closed = load(&module()).world;
    assert_eq!(closed.line_of_sight_between(a, b), Some(false));
    assert_eq!(closed.line_of_sight_between(b, a), Some(false));
    // The door's walkmesh spans y 1 to 3 m on the plane x = 6 m: beside it
    // the line is clear.
    assert_eq!(
        closed.line_of_sight_between(mm(5.0, 3.6, 0.0), mm(7.0, 3.6, 0.25)),
        Some(true)
    );
    let mut m = module();
    m.set("syn_d.utd", "OpenState", Value::Byte(1));
    let open = load(&m).world;
    assert_eq!(open.line_of_sight_between(a, b), Some(true));
}

/// (ADR-0024 amendment 18) A door removed by
/// `DestroyObject` no longer blocks sight. The sight index keeps its mesh
/// from load; the query drops it, as blocking does.
#[test]
fn a_destroyed_door_does_not_block_sight() {
    let (a, b) = (mm(5.0, 2.0, 0.0), mm(7.0, 2.0, 0.25));
    let mut m = module();
    m.script(
        "t_kill",
        vec![scripts_common::d(
            "DelayCommand",
            vec![
                E::F(0.5),
                scripts_common::act(vec![scripts_common::d(
                    "DestroyObject",
                    vec![obj("SYN_DOOR"), E::F(0.0), E::I(0), E::F(0.0)],
                )]),
            ],
        )],
    );
    m.on_module_load("t_kill");
    let mut w = load(&m).world;
    let door = by_tag(&w, "SYN_DOOR");
    assert_eq!(w.line_of_sight_between(a, b), Some(false), "closed");
    assert_eq!(w.segment_blocked(a, b), Some(true), "closed");
    run(&mut w, 2 * SECOND);
    assert!(!w.contains(door), "destroyed");
    assert_eq!(w.line_of_sight_between(a, b), Some(true));
    assert_eq!(w.line_of_sight_between(b, a), Some(true));
    assert_eq!(w.segment_blocked(a, b), Some(false));
}

#[test]
fn a_door_never_blocks_its_own_sight() {
    // The player stands at (4.5, 2.0), the door at (6.0, 2.0): the door's
    // eye point lies on its own closed walkmesh.
    let mut m = module();
    m.set("module.ifo", "Mod_Entry_X", Value::Float(4.5));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(2.0));
    let w = load(&m).world;
    let door = by_tag(&w, "SYN_DOOR");
    assert_eq!(w.line_of_sight(PLAYER, door), Some(true));
    assert_eq!(w.line_of_sight(door, PLAYER), Some(true));
}

#[test]
fn opening_the_door_by_interaction_clears_the_line() {
    let mut m = module();
    m.set("module.ifo", "Mod_Entry_X", Value::Float(4.5));
    m.set("module.ifo", "Mod_Entry_Y", Value::Float(3.5));
    let mut w = load(&m).world;
    let door = by_tag(&w, "SYN_DOOR");
    // A creature on the far side of the door, which stands between.
    let beyond = mm(7.0, 2.0, 0.25);
    assert_eq!(
        w.line_of_sight_between(mm(5.0, 2.0, 0.0), beyond),
        Some(false)
    );
    let cmd = Command::new(
        CommandId(1),
        CoreCommand::Interact {
            actor: PLAYER,
            target: door,
            queue: cotoroid_protocol::QueueMode::Replace,
        },
    );
    w.step(&[cmd]);
    run(&mut w, 600);
    assert!(w.interactable(door).is_some_and(|i| i.open), "door opened");
    assert_eq!(
        w.line_of_sight_between(mm(5.0, 2.0, 0.0), beyond),
        Some(true)
    );
}

#[test]
fn door_triangles_are_placed_by_facing_and_position() {
    let mut mesh = Walkmesh::new(WalkmeshKind::Object);
    mesh.vertices.push([1.0, 0.0, 0.0]);
    mesh.vertices.push([0.0, 1.0, 0.0]);
    mesh.vertices.push([0.0, 0.0, 2.0]);
    mesh.push_face([0, 1, 2], 1);
    mesh.push_face([0, 1, 2], 2);
    let table = cotoroid_core::SightTable::from_flags(vec![None, Some(true), Some(false)]);
    let at = mm(10.0, 20.0, 1.0);
    let mut report = cotoroid_core::perception::SightReport::default();
    // No turn: translation only.
    let t = door_triangles(&mesh, &table, at, Facing(0), &mut report);
    assert_eq!(
        t,
        vec![[
            [11_000, 20_000, 1_000],
            [10_000, 21_000, 1_000],
            [10_000, 20_000, 3_000]
        ]]
    );
    assert_eq!(report.door_faces, 2);
    assert_eq!(
        report.door_faces_blocking, 1,
        "the second material does not block"
    );
    // A quarter turn counter-clockwise: local +X goes to world +Y, +Y to -X.
    let t = door_triangles(&mesh, &table, at, Facing(16_384), &mut report);
    assert_eq!(t[0][0], [10_000, 21_000, 1_000]);
    assert_eq!(t[0][1], [9_000, 20_000, 1_000]);
    // A half turn: both horizontal axes flip.
    let t = door_triangles(&mesh, &table, at, Facing(32_768), &mut report);
    assert_eq!(t[0][0], [9_000, 20_000, 1_000]);
    assert_eq!(t[0][1], [10_000, 19_000, 1_000]);
}

#[test]
fn the_load_report_counts_the_sight_index() {
    let r = load(&module()).report;
    let s = &r.perception.sight;
    assert_eq!(s.table_rows, 31);
    assert!(s.blocking > 0 && s.blocking <= s.faces);
    assert_eq!(s.doors, 1);
    assert_eq!(s.doors_with_mesh, 1);
    assert_eq!(s.door_faces, 2);
    assert_eq!(s.door_faces_blocking, 2);
    assert!(r.perception.ranges_read);
    assert_eq!(r.perception.range_rows, 4);
    assert_eq!(r.perception.perceivers, 2, "the player and the creature");
    assert_eq!(r.perception.by_source.get("player"), Some(&1));
    assert_eq!(r.perception.by_source.get("template"), Some(&1));
    assert!(r.factions.table_read);
    assert_eq!(r.factions.factions, 4);
    assert_eq!(r.factions.creatures_outside_table, 0);
}

#[test]
fn a_door_without_a_walkmesh_never_blocks_and_is_counted() {
    let mut m = module();
    m.remove("syn_md0.dwk");
    let loaded = load(&m);
    assert_eq!(loaded.report.perception.sight.doors_without_mesh, 1);
    assert_eq!(
        loaded
            .world
            .line_of_sight_between(mm(5.0, 2.0, 0.0), mm(7.0, 2.0, 0.25)),
        Some(true)
    );
}

#[test]
fn a_world_without_ranges_or_tables_still_loads_and_perceives_nothing() {
    let plain = scripts_common::TestModule::new();
    let mut loaded = plain.load(cotoroid_core::script::ScriptMode::Strict);
    assert!(!loaded.report.perception.ranges_read);
    assert!(!loaded.report.factions.table_read);
    run(&mut loaded.world, 200);
    assert!(loaded.world.perception_stats().trace.is_empty());
    assert_eq!(
        loaded.world.line_of_sight(PLAYER, SYN_CREATURE),
        Some(true),
        "no wall is known"
    );
    assert_eq!(
        cotoroid_core::hostility(&loaded.world, PLAYER, SYN_CREATURE),
        cotoroid_core::Hostility::Neutral
    );
}

// ---- the perception phase ----------------------------------------------------------

/// Player at (0.5, 0.5); SYN_CREATURE at (8.5, 2.5) behind the wall (short
/// range: sight 10 m, hearing 5 m); `SYN_C2` at (1.5, 3.5) on the open side
/// (default range: 20 m, 20 m).
fn two_creature_module() -> scripts_common::TestModule {
    let mut m = module();
    add_creature(&mut m, "syn_c2", "SYN_C2", (1.5, 3.5, 0.0), 2, None);
    m
}

#[test]
fn the_first_pass_reports_events_in_observer_then_other_then_hearing_then_sight_order() {
    let mut loaded = load(&two_creature_module());
    let c2 = by_tag(&loaded.world, "SYN_C2");
    run(&mut loaded.world, PERIOD - 1);
    assert!(trace(&loaded.world).is_empty(), "no pass before tick 60");
    run(&mut loaded.world, 1);
    // The player hears SYN_CREATURE through the wall (15 m hearing, 8.3 m
    // away) but does not see it; it hears and sees SYN_C2. SYN_C2 hears and
    // sees the player, and hears SYN_CREATURE (7 m) without seeing it: the
    // closed door stands in the line. SYN_CREATURE (5 m hearing) perceives
    // nothing.
    assert_eq!(
        trace(&loaded.world),
        vec![
            (PERIOD, PLAYER, SYN_CREATURE, "heard"),
            (PERIOD, PLAYER, c2, "heard"),
            (PERIOD, PLAYER, c2, "seen"),
            (PERIOD, c2, PLAYER, "heard"),
            (PERIOD, c2, PLAYER, "seen"),
            (PERIOD, c2, SYN_CREATURE, "heard"),
        ]
    );
    let p = loaded.world.perceiver(PLAYER).expect("player");
    assert!(p.seen.contains(&c2) && !p.seen.contains(&SYN_CREATURE));
    assert!(p.heard.contains(&c2) && p.heard.contains(&SYN_CREATURE));
    let stats = loaded.world.perception_stats();
    assert_eq!(stats.passes, 1);
    assert!(
        stats.los_blocked >= 1,
        "the wall blocked the player-creature line"
    );
}

#[test]
fn a_second_pass_with_nothing_changed_reports_nothing() {
    let mut loaded = load(&two_creature_module());
    run(&mut loaded.world, 3 * PERIOD);
    assert_eq!(loaded.world.perception_stats().passes, 3);
    assert!(
        trace(&loaded.world).iter().all(|e| e.0 == PERIOD),
        "all events belong to the first pass"
    );
}

#[test]
fn a_creature_walking_into_range_round_a_wall_and_out_again() {
    let mut m = module();
    // The door (x = 6 m, y 1 to 3 m) would stand in the line; open it.
    m.set("syn_d.utd", "OpenState", Value::Byte(1));
    notice_script(&mut m, "syn_notice", &["syn_c.utc"]);
    let mut loaded = load(&m);
    let w = &mut loaded.world;
    // The player walks round the wall to (7.5, 3.5), then back to the start.
    let go = Command::new(
        CommandId(1),
        CoreCommand::MoveIntent {
            entity: PLAYER,
            target: mm(7.5, 3.5, 0.0),
        },
    );
    let back = Command::new(
        CommandId(2),
        CoreCommand::MoveIntent {
            entity: PLAYER,
            target: mm(0.5, 0.5, 0.0),
        },
    );
    let mut events = w.step(std::slice::from_ref(&go)).0;
    events.extend(run(w, 10 * PERIOD));
    let t = trace(w);
    let mine: Vec<_> = t
        .iter()
        .filter(|(_, o, x, _)| *o == SYN_CREATURE && *x == PLAYER)
        .collect();
    // Standing at the start, the player is behind the wall for the creature
    // (sight blocked, hearing 5 m shorter than 8.3 m): no events yet. After
    // the walk round the gap the creature is within 5 m with a clear line:
    // heard, then seen.
    assert!(
        mine.iter().all(|e| e.0 % PERIOD == 0),
        "events fall on pass ticks"
    );
    // Which of the two comes first depends on where the walk is at a pass
    // (the start-up ramp of 45b moved the walk by a few ticks): the sight
    // range is longer than the hearing range, so it may be seen a pass
    // before it is heard.
    let mut kinds = mine.iter().map(|e| e.3).collect::<Vec<_>>();
    kinds.sort_unstable();
    assert_eq!(kinds, vec!["heard", "seen"], "{mine:?}");
    let came = mine.iter().map(|e| e.0).max().expect("events");
    // Walk back behind the wall.
    let mut events_back = w.step(std::slice::from_ref(&back)).0;
    events_back.extend(run(w, 10 * PERIOD));
    let t = trace(w);
    let mine: Vec<_> = t
        .iter()
        .filter(|(_, o, x, _)| *o == SYN_CREATURE && *x == PLAYER)
        .map(|e| (e.0, e.3))
        .collect();
    assert_eq!(mine.len(), 4, "{mine:?}");
    let mut first: Vec<_> = mine[..2].iter().map(|e| e.1).collect();
    first.sort_unstable();
    assert_eq!(first, vec!["heard", "seen"]);
    let mut last: Vec<_> = mine[2..].iter().map(|e| e.1).collect();
    last.sort_unstable();
    assert_eq!(last, vec!["inaudible", "vanished"]);
    assert!(mine[2].0 > came && mine[3].0 > came);
    // The hook ran for each of the four events, with the right routine.
    let runs = notice_runs(&events)
        .into_iter()
        .chain(notice_runs(&events_back))
        .filter(|(_, id)| *id == SYN_CREATURE)
        .count();
    assert_eq!(runs, 4);
    for f in [
        flags::SEEN,
        flags::HEARD,
        flags::VANISHED,
        flags::INAUDIBLE,
        flags::PERCEIVED_PC,
        flags::RAN,
    ] {
        assert!(local_flag(w, SYN_CREATURE, f), "flag {f}");
    }
    assert!(!local_flag(w, SYN_CREATURE, flags::EXCLUSIVITY_BROKEN));
}

#[test]
fn the_hook_runs_in_the_tick_of_the_pass_and_not_without_a_script() {
    let mut m = two_creature_module();
    notice_script(&mut m, "syn_notice", &["syn_c2.utc"]);
    let mut loaded = load(&m);
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, PERIOD);
    // SYN_C2 heard and saw the player: two runs, in the pass tick.
    assert_eq!(
        notice_runs(&events),
        vec![(PERIOD, c2), (PERIOD, c2), (PERIOD, c2)],
        "it heard the player, saw the player and heard the creature"
    );
    // The player and SYN_CREATURE have no script: their events queue nothing.
    assert_eq!(loaded.world.perception_stats().hooks_queued, 3);
    assert_eq!(loaded.world.perception_stats().events.len(), 2);
}

#[test]
fn perception_runs_without_scripts() {
    let m = two_creature_module();
    let mut loaded = m.load(cotoroid_core::script::ScriptMode::Off);
    run(&mut loaded.world, PERIOD);
    let c2 = by_tag_off(&loaded.world);
    assert!(loaded.world.object_seen(PLAYER, c2));
    assert!(loaded.world.object_heard(PLAYER, SYN_CREATURE));
    assert!(!loaded.world.object_seen(PLAYER, SYN_CREATURE));
}

fn by_tag_off(world: &World) -> EntityId {
    // Scripts are off, so there is no tag index: the third creature entity.
    world
        .snapshot()
        .entities
        .iter()
        .filter(|e| e.kind == cotoroid_protocol::EntityKind::Creature)
        .map(|e| e.id)
        .nth(1)
        .expect("second creature")
}

#[test]
fn dead_observers_perceive_nothing_but_can_be_perceived() {
    let mut m = two_creature_module();
    set_creature(&mut m, "syn_c2", "MaxHitPoints", Value::Short(10));
    set_creature(&mut m, "syn_c2", "HitPoints", Value::Short(10));
    set_creature(&mut m, "syn_c2", "CurrentHitPoints", Value::Short(0));
    let mut loaded = load(&m);
    let c2 = by_tag(&loaded.world, "SYN_C2");
    assert!(loaded.world.sheet(c2).expect("sheet").is_dead());
    run(&mut loaded.world, PERIOD);
    let t = trace(&loaded.world);
    assert!(t.iter().all(|(_, o, _, _)| *o != c2), "no dead observer");
    assert!(
        t.contains(&(PERIOD, PLAYER, c2, "seen")),
        "the dead are seen"
    );
}

#[test]
fn a_destroyed_creature_is_dropped_from_everyones_sets() {
    let mut m = two_creature_module();
    // Destroyed 1.5 s in, after the first pass has seen it. The pass runs every
    // PERIOD ticks, so one has seen it long before.
    m.script(
        "t_kill",
        vec![scripts_common::d(
            "DelayCommand",
            vec![
                E::F(1.5),
                scripts_common::act(vec![scripts_common::d(
                    "DestroyObject",
                    vec![obj("SYN_C2"), E::F(0.0), E::I(0), E::F(0.0)],
                )]),
            ],
        )],
    );
    m.on_module_load("t_kill");
    let mut loaded = load(&m);
    let c2 = by_tag(&loaded.world, "SYN_C2");
    run(&mut loaded.world, PERIOD);
    assert!(loaded.world.object_seen(PLAYER, c2));
    run(&mut loaded.world, 2 * SECOND);
    assert!(!loaded.world.contains(c2), "destroyed");
    assert!(!loaded.world.object_seen(PLAYER, c2));
    assert!(loaded.world.perceiver(c2).is_none());
    assert_eq!(loaded.world.perception_stats().dropped, 1);
}

#[test]
fn the_player_perceives_by_the_player_row_and_creatures_by_their_own() {
    let loaded = load(&two_creature_module());
    let p = loaded.world.perceiver(PLAYER).expect("player");
    assert_eq!((p.sight_mm, p.hearing_mm), (30_000, 15_000));
    let c = loaded.world.perceiver(SYN_CREATURE).expect("creature");
    assert_eq!((c.sight_mm, c.hearing_mm), (10_000, 5_000));
    let c2 = loaded
        .world
        .perceiver(by_tag(&loaded.world, "SYN_C2"))
        .expect("c2");
    assert_eq!(
        (c2.sight_mm, c2.hearing_mm),
        (20_000, 20_000),
        "template row 1"
    );
}

#[test]
fn the_appearance_column_is_the_second_source() {
    // A creature template without PerceptionRange takes the appearance
    // row's perceptiondist (row 3: 100 m / 100 m).
    let mut m = module();
    add_creature(&mut m, "syn_c3", "SYN_C3", (1.5, 3.5, 0.0), 2, None);
    let bytes = m.current("syn_c3.utc").expect("utc");
    let mut g = cotoroid_formats::gff::Gff::parse(&bytes).expect("gff");
    g.root.fields.retain(|f| f.label != "PerceptionRange");
    m.file("syn_c3.utc", g.to_bytes().expect("bytes"));
    m.file(
        "appearance.2da",
        twoda(
            &["label", "modeltype", "race", "modela", "perceptiondist"],
            &[&["syn", "F", "syn_mc", "****", "3"]],
        ),
    );
    let loaded = load(&m);
    let c3 = by_tag(&loaded.world, "SYN_C3");
    let p = loaded.world.perceiver(c3).expect("c3");
    assert_eq!((p.sight_mm, p.hearing_mm), (100_000, 100_000));
    assert_eq!(
        loaded.report.perception.by_source.get("appearance"),
        Some(&1)
    );
}

#[test]
fn neither_template_nor_appearance_falls_back_to_the_default_row() {
    let mut m = module();
    add_creature(&mut m, "syn_c3", "SYN_C3", (1.5, 3.5, 0.0), 2, None);
    let bytes = m.current("syn_c3.utc").expect("utc");
    let mut g = cotoroid_formats::gff::Gff::parse(&bytes).expect("gff");
    g.root.fields.retain(|f| f.label != "PerceptionRange");
    m.file("syn_c3.utc", g.to_bytes().expect("bytes"));
    let loaded = load(&m);
    let c3 = by_tag(&loaded.world, "SYN_C3");
    let p = loaded.world.perceiver(c3).expect("c3");
    assert_eq!((p.sight_mm, p.hearing_mm), (20_000, 20_000));
    assert_eq!(loaded.report.perception.by_source.get("default"), Some(&1));
}

// ---- routines ------------------------------------------------------------------------

#[test]
fn get_object_seen_and_heard_read_the_last_pass() {
    let mut m = two_creature_module();
    // After the passes (1.5 s = 90 ticks, a pass every PERIOD): the player sees SYN_C2, hears
    // SYN_CREATURE, does not see it; SYN_C2 sees the player.
    let (_, n) = probe_after(
        &mut m,
        vec![
            call("GetObjectSeen", vec![obj("SYN_C2"), pc()]),
            call("GetObjectSeen", vec![obj("SYN_CREATURE"), pc()]),
            call("GetObjectHeard", vec![obj("SYN_CREATURE"), pc()]),
            call("GetObjectHeard", vec![obj("SYN_C2"), pc()]),
            call("GetObjectSeen", vec![pc(), obj("SYN_C2")]),
            call("GetObjectSeen", vec![pc(), obj("SYN_CREATURE")]),
            call("GetObjectSeen", vec![E::Invalid, pc()]),
            call("GetObjectHeard", vec![pc(), E::Invalid]),
        ],
    );
    assert_eq!(n, vec![1, 0, 1, 1, 1, 0, 0, 0]);
}

/// Like [`probe`] but the expressions run 1.5 s into the world.
fn probe_after(
    m: &mut scripts_common::TestModule,
    exprs: Vec<E>,
) -> (cotoroid_core::LoadedModule, Vec<i8>) {
    let body: Vec<_> = exprs
        .iter()
        .enumerate()
        .map(|(i, e)| {
            scripts_common::d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(i32::try_from(i).expect("small")),
                    e.clone(),
                ],
            )
        })
        .collect();
    m.script(
        "t_probe",
        vec![scripts_common::d(
            "DelayCommand",
            vec![E::F(1.5), scripts_common::act(body)],
        )],
    );
    m.on_module_load("t_probe");
    let mut loaded = load(m);
    run(&mut loaded.world, 2 * SECOND);
    let st = loaded.world.scripts().expect("scripts");
    let n = (0..exprs.len())
        .map(|i| {
            st.module
                .locals
                .numbers
                .get(&u8::try_from(i).expect("small"))
                .copied()
                .unwrap_or(0)
        })
        .collect();
    (loaded, n)
}

#[test]
fn the_last_perception_routines_outside_a_hook_answer_the_callers_last_event() {
    let mut m = two_creature_module();
    // The module is not a creature: no event, FALSE and OBJECT_INVALID.
    let (_, n) = probe_after(
        &mut m,
        vec![
            call("GetLastPerceptionSeen", vec![]),
            call("GetIsObjectValid", vec![call("GetLastPerceived", vec![])]),
        ],
    );
    assert_eq!(n, vec![0, 0]);
}

// ---- GetNearestCreature and GetNearestObject -------------------------------------------

/// Player at (0.5, 0.5, 0). K1 (faction 1, enemy) at 1.0 m; K2 (faction 2,
/// friend, race 6) at 2.0 m north; K3 (faction 3, neutral, class 1) at 2.0 m
/// east (ties K2 on distance; K2 has the lower handle); K4 (faction 1,
/// dead) at 3.2 m; SYN_CREATURE (faction 3) at 8.3 m behind the wall.
fn nearest_module() -> scripts_common::TestModule {
    let mut m = module();
    add_creature(&mut m, "syn_k1", "SYN_K1", (1.5, 0.5, 0.0), 1, Some(3));
    set_creature(&mut m, "syn_k1", "Race", Value::Byte(5));
    add_creature(&mut m, "syn_k2", "SYN_K2", (0.5, 2.5, 0.0), 2, Some(3));
    set_creature(&mut m, "syn_k2", "Race", Value::Byte(6));
    add_creature(&mut m, "syn_k3", "SYN_K3", (2.5, 0.5, 0.0), 3, Some(3));
    let mut class = cotoroid_formats::gff::Struct::new(0xFFFF_FFFF);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    set_creature(&mut m, "syn_k3", "ClassList", Value::List(vec![class]));
    add_creature(&mut m, "syn_k4", "SYN_K4", (1.5, 3.5, 0.0), 1, Some(3));
    set_creature(&mut m, "syn_k4", "MaxHitPoints", Value::Short(10));
    set_creature(&mut m, "syn_k4", "HitPoints", Value::Short(10));
    set_creature(&mut m, "syn_k4", "CurrentHitPoints", Value::Short(0));
    m
}

fn nearest(first: (i32, i32), target: E, nth: i32, second: (i32, i32), third: (i32, i32)) -> E {
    call(
        "GetNearestCreature",
        vec![
            E::I(first.0),
            E::I(first.1),
            target,
            E::I(nth),
            E::I(second.0),
            E::I(second.1),
            E::I(third.0),
            E::I(third.1),
        ],
    )
}

const NONE: (i32, i32) = (-1, -1);
const REPUTATION: i32 = 3;
const ENEMY: i32 = 1;
const FRIEND: i32 = 0;
const NEUTRAL: i32 = 2;
const IS_ALIVE: i32 = 4;
const PERCEPTION: i32 = 7;

/// The tags of the creatures marked by call `k`.
fn marked(world: &World, k: u8) -> Vec<String> {
    let mut v: Vec<String> = world
        .scripts()
        .expect("scripts")
        .objects
        .iter()
        .filter(|(_, o)| o.locals.numbers.get(&k) == Some(&1))
        .map(|(_, o)| o.tag.clone())
        .collect();
    v.sort();
    v
}

fn tags(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn nearest_creature_by_reputation_orders_by_distance_then_handle() {
    let mut m = nearest_module();
    let w = mark(
        &mut m,
        vec![
            nearest((REPUTATION, ENEMY), pc(), 1, NONE, NONE),
            nearest((REPUTATION, ENEMY), pc(), 2, NONE, NONE),
            // Asking for the dead by name returns the corpse.
            nearest((REPUTATION, ENEMY), pc(), 1, (IS_ALIVE, 0), NONE),
            nearest((REPUTATION, FRIEND), pc(), 1, NONE, NONE),
            nearest((REPUTATION, NEUTRAL), pc(), 1, NONE, NONE),
            nearest((REPUTATION, NEUTRAL), pc(), 2, NONE, NONE),
            nearest((REPUTATION, NEUTRAL), pc(), 3, NONE, NONE),
        ],
        None,
        3,
    )
    .world;
    assert_eq!(marked(&w, 1), tags(&["SYN_K1"]));
    // A search by reputation leaves the corpse (K4, faction 1) out unless it
    // says `IS_ALIVE, FALSE`: one living enemy.
    assert!(marked(&w, 2).is_empty(), "the dead are not candidates");
    assert_eq!(marked(&w, 3), tags(&["SYN_K4"]), "unless asked for");
    assert_eq!(marked(&w, 4), tags(&["SYN_K2"]));
    assert_eq!(marked(&w, 5), tags(&["SYN_K3"]));
    assert_eq!(marked(&w, 6), tags(&["SYN_CREATURE"]));
    assert!(marked(&w, 7).is_empty());
}

#[test]
fn equal_distances_break_by_handle() {
    let mut m = nearest_module();
    let w = mark(
        &mut m,
        vec![
            nearest((IS_ALIVE, 1), pc(), 1, NONE, NONE),
            nearest((IS_ALIVE, 1), pc(), 2, NONE, NONE),
            nearest((IS_ALIVE, 1), pc(), 3, NONE, NONE),
            nearest((IS_ALIVE, 1), pc(), 4, NONE, NONE),
            nearest((IS_ALIVE, 1), pc(), 5, NONE, NONE),
            nearest((IS_ALIVE, 0), pc(), 1, NONE, NONE),
        ],
        None,
        3,
    )
    .world;
    // K1 1.0 m, then K2 and K3 (both 2.0 m; K2 was added first), then the
    // far creature; the fifth does not exist. The only dead one is K4.
    assert_eq!(marked(&w, 1), tags(&["SYN_K1"]));
    assert_eq!(marked(&w, 2), tags(&["SYN_K2"]));
    assert_eq!(marked(&w, 3), tags(&["SYN_K3"]));
    assert_eq!(marked(&w, 4), tags(&["SYN_CREATURE"]));
    assert!(marked(&w, 5).is_empty());
    assert_eq!(marked(&w, 6), tags(&["SYN_K4"]));
}

#[test]
fn criteria_combine_and_the_target_is_not_a_candidate() {
    let mut m = nearest_module();
    let w = mark(
        &mut m,
        vec![
            // Enemies that are alive: K1 only.
            nearest((REPUTATION, ENEMY), pc(), 1, (IS_ALIVE, 1), NONE),
            nearest((REPUTATION, ENEMY), pc(), 2, (IS_ALIVE, 1), NONE),
            // Racial type, and the "all races" value.
            nearest((0, 5), pc(), 1, NONE, NONE),
            nearest((0, 6), pc(), 1, NONE, NONE),
            nearest((0, 7), pc(), 1, NONE, NONE),
            // Class, and three criteria together.
            nearest((2, 1), pc(), 1, NONE, NONE),
            nearest((REPUTATION, NEUTRAL), pc(), 1, (IS_ALIVE, 1), (2, 1)),
        ],
        None,
        3,
    )
    .world;
    assert_eq!(marked(&w, 1), tags(&["SYN_K1"]));
    assert!(marked(&w, 2).is_empty());
    assert_eq!(marked(&w, 3), tags(&["SYN_K1"]));
    assert_eq!(marked(&w, 4), tags(&["SYN_K2"]));
    assert_eq!(marked(&w, 5), tags(&["SYN_K1"]));
    assert_eq!(marked(&w, 6), tags(&["SYN_K3"]));
    assert_eq!(marked(&w, 7), tags(&["SYN_K3"]));
}

#[test]
fn player_criterion_spell_effects_and_unknown_criteria() {
    let mut m = nearest_module();
    let loaded = mark(
        &mut m,
        vec![
            // The nearest player character to a creature is the player; the
            // nearest non-player to the player is K1.
            nearest((1, 1), obj("SYN_K2"), 1, NONE, NONE),
            nearest((1, 0), pc(), 1, NONE, NONE),
            // No effects exist: nothing has one; everything lacks one.
            nearest((5, 1), pc(), 1, NONE, NONE),
            nearest((6, 1), pc(), 1, NONE, NONE),
            // A criterion type the core does not know is ignored.
            nearest((99, 1), pc(), 1, NONE, NONE),
            // An invalid target and nNth below 1.
            nearest((IS_ALIVE, 1), E::Invalid, 1, NONE, NONE),
            nearest((IS_ALIVE, 1), pc(), 0, NONE, NONE),
        ],
        None,
        3,
    );
    let w = &loaded.world;
    assert_eq!(marks_of(w, PLAYER), vec![1]);
    assert_eq!(marked(w, 2), tags(&["SYN_K1"]));
    assert!(marked(w, 3).is_empty());
    assert_eq!(marked(w, 4), tags(&["SYN_K1"]));
    assert_eq!(marked(w, 5), tags(&["SYN_K1"]));
    assert!(marked(w, 6).is_empty());
    assert!(marked(w, 7).is_empty());
    assert_eq!(w.perception_stats().nearest_unknown.get(&99), Some(&1));
    assert_eq!(w.perception_stats().nearest_calls, 7);
}

#[test]
fn nearest_creature_by_perception_reads_what_the_target_perceives() {
    let mut m = nearest_module();
    // 1.5 s in: the first pass is over. The player sees everyone on the
    // open side (K1..K4) and hears the creature behind the wall.
    let w = mark(
        &mut m,
        vec![
            nearest((PERCEPTION, 7), pc(), 1, NONE, NONE),
            nearest((PERCEPTION, 6), pc(), 1, NONE, NONE),
            nearest((PERCEPTION, 2), pc(), 1, NONE, NONE),
            nearest((PERCEPTION, 0), pc(), 4, NONE, NONE),
            nearest((PERCEPTION, 1), pc(), 1, NONE, NONE),
            nearest((REPUTATION, ENEMY), pc(), 1, (PERCEPTION, 7), NONE),
            nearest((PERCEPTION, 5), pc(), 5, NONE, NONE),
        ],
        Some(1.5),
        2 * SECOND,
    )
    .world;
    assert_eq!(marked(&w, 1), tags(&["SYN_K1"]), "seen");
    assert_eq!(marked(&w, 2), tags(&["SYN_CREATURE"]), "not seen");
    assert_eq!(marked(&w, 3), tags(&["SYN_CREATURE"]), "heard, not seen");
    assert_eq!(
        marked(&w, 4),
        tags(&["SYN_K4"]),
        "seen and heard, 4th nearest"
    );
    assert!(
        marked(&w, 5).is_empty(),
        "nothing is neither seen nor heard"
    );
    assert_eq!(marked(&w, 6), tags(&["SYN_K1"]));
    assert_eq!(
        marked(&w, 7),
        tags(&["SYN_CREATURE"]),
        "heard: fifth nearest"
    );
}

#[test]
fn nearest_object_filters_by_type_and_orders_by_distance() {
    let mut m = nearest_module();
    let w = mark(
        &mut m,
        vec![
            call("GetNearestObject", vec![E::I(8), pc(), E::I(1)]),
            call("GetNearestObject", vec![E::I(8), pc(), E::I(2)]),
            call("GetNearestObject", vec![E::I(64), pc(), E::I(1)]),
            call("GetNearestObject", vec![E::I(64), pc(), E::I(2)]),
            call("GetNearestObject", vec![E::I(1), pc(), E::I(1)]),
            call("GetNearestObject", vec![E::I(8 | 64), pc(), E::I(1)]),
            call("GetNearestObject", vec![E::I(1), pc(), E::I(0)]),
        ],
        None,
        3,
    )
    .world;
    // Four creatures were added, so the door and the placeables moved up by
    // four handles. The second placeable (0.5, 2.5) is nearer than the
    // first (1.5, 3.5).
    let door = EntityId::new(h::DOOR + 4, 0);
    let (plc, plc2) = (EntityId::new(h::PLC + 4, 0), EntityId::new(h::PLC2 + 4, 0));
    assert_eq!(by_tag(&w, "SYN_DOOR"), door);
    assert_eq!(marks_of(&w, door), vec![1]);
    assert_eq!(marks_of(&w, plc2), vec![3, 6]);
    assert_eq!(marks_of(&w, plc), vec![4]);
    assert_eq!(marked(&w, 5), tags(&["SYN_K1"]));
    assert!(marked(&w, 2).is_empty(), "one door only");
    assert!(marked(&w, 7).is_empty(), "nNth below 1");
}

// ---- Affordances -----------------------------------------------------------------------

#[test]
fn affordances_report_line_of_sight_from_the_actor() {
    let loaded = load(&nearest_module());
    let w = &loaded.world;
    let list = w.affordances(PLAYER);
    assert!(!list.is_empty());
    for a in &list {
        assert_eq!(
            a.line_of_sight,
            w.line_of_sight(PLAYER, a.target),
            "{:?}",
            a.kind
        );
        assert!(a.line_of_sight.is_some());
    }
    let behind = list
        .iter()
        .find(|a| a.target == SYN_CREATURE)
        .expect("creature");
    assert_eq!(behind.line_of_sight, Some(false), "behind the wall");
    let near = list
        .iter()
        .find(|a| a.target == by_tag(w, "SYN_K1"))
        .expect("k1");
    assert_eq!(near.line_of_sight, Some(true));
    // The query is pure: asking twice gives the same answer.
    assert_eq!(w.affordances(PLAYER), list);
}

// ---- serde and determinism ---------------------------------------------------------------

#[test]
fn perceivers_round_trip_through_serde_and_restore() {
    let mut loaded = load(&two_creature_module());
    run(&mut loaded.world, PERIOD);
    let saved = loaded.world.perceivers();
    let json = serde_json::to_string(&saved).expect("json");
    let back: Vec<(EntityId, cotoroid_core::Perceiver)> =
        serde_json::from_str(&json).expect("back");
    assert_eq!(back, saved);
    let mut fresh = load(&two_creature_module());
    assert!(fresh.world.perceiver(PLAYER).expect("p").seen.is_empty());
    assert_eq!(fresh.world.restore_perceivers(&back), 3);
    assert_eq!(fresh.world.perceivers(), saved);
    // Sets naming entities that do not exist are dropped.
    let mut bogus = saved.clone();
    bogus[0].1.seen.insert(EntityId::new(999, 0));
    let mut again = load(&two_creature_module());
    again.world.restore_perceivers(&bogus);
    assert!(
        !again
            .world
            .perceiver(PLAYER)
            .expect("p")
            .seen
            .contains(&EntityId::new(999, 0))
    );
    // The restored world goes on without repeating the old events.
    run(&mut fresh.world, PERIOD);
    assert!(trace(&fresh.world).is_empty());
}

#[test]
fn the_same_seed_gives_the_same_events_and_the_same_perception() {
    let run_once = || {
        let mut m = two_creature_module();
        notice_script(&mut m, "syn_notice", &["syn_c.utc", "syn_c2.utc"]);
        let mut loaded = load(&m);
        let mut events: Vec<CoreEvent> = Vec::new();
        events.extend(
            loaded
                .world
                .step(&[Command::new(
                    CommandId(1),
                    CoreCommand::MoveIntent {
                        entity: PLAYER,
                        target: mm(7.5, 3.5, 0.0),
                    },
                )])
                .0,
        );
        events.extend(run(&mut loaded.world, 6 * PERIOD));
        (events, trace(&loaded.world), loaded.world.snapshot())
    };
    assert_eq!(run_once(), run_once());
    // The hook's runs are part of the events (and so of the hash).
    let (events, _, _) = run_once();
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ScriptRan {
            source: cotoroid_protocol::ScriptSource::Hook(ScriptHook::Perception),
            ..
        }
    )));
}

#[test]
fn a_cloned_world_continues_identically() {
    let mut loaded = load(&two_creature_module());
    run(&mut loaded.world, PERIOD / 2);
    let mut other = loaded.world.clone();
    let a = run(&mut loaded.world, 3 * PERIOD);
    let b = run(&mut other, 3 * PERIOD);
    assert_eq!(a, b);
    assert_eq!(trace(&loaded.world), trace(&other));
}

#[test]
fn the_kind_names_are_stable() {
    assert_eq!(PerceptionKind::Seen.name(), "seen");
    assert_eq!(PerceptionKind::Vanished.name(), "vanished");
    assert_eq!(PerceptionKind::Heard.name(), "heard");
    assert_eq!(PerceptionKind::Inaudible.name(), "inaudible");
}

#[test]
fn undiscovered_offscreen_creatures_perceive_each_other_area_wide() {
    let mut m = module();
    m.file(
        "ranges.2da",
        twoda(
            &["label", "primaryrange", "secondaryrange"],
            &[
                &["short", "10", "5"],
                &["percepRngDefault", "20", "20"],
                &["percepRngPlayer", "8", "6"],
                &["long", "100", "100"],
            ],
        ),
    );
    add_creature(&mut m, "syn_c1", "SYN_C1", (11.0, 1.0, 1.0), 1, Some(0));
    add_creature(&mut m, "syn_c2", "SYN_C2", (11.8, 1.0, 1.0), 2, Some(0));

    let mut loaded = load(&m);
    let c1 = by_tag(&loaded.world, "SYN_C1");
    let c2 = by_tag(&loaded.world, "SYN_C2");

    assert!(loaded.world.is_discovered(PLAYER));
    assert!(!loaded.world.is_discovered(c1));
    assert!(!loaded.world.is_discovered(c2));

    // The party-discovery gate of ADR-0024 amendment 1
    // is gone. Creatures outside the party perceive each
    // other whether or not the party has discovered them.
    run(&mut loaded.world, PERIOD);

    assert!(loaded.world.object_seen(c1, c2));
    assert!(loaded.world.object_seen(c2, c1));
    assert!(loaded.world.object_heard(c1, c2));
    assert!(loaded.world.object_heard(c2, c1));
    // Perceiving each other does not discover them for the party.
    assert!(!loaded.world.is_discovered(c1));
    assert!(!loaded.world.is_discovered(c2));
    for (a, b) in [(c1, c2), (c2, c1)] {
        assert!(
            trace(&loaded.world)
                .iter()
                .any(|(tick, obs, other, kind)| *tick == PERIOD
                    && *obs == a
                    && *other == b
                    && *kind == "seen"),
            "{a:?} is told it sees {b:?} in the first pass"
        );
    }
}

// ---- a creature on a wall's plane ---------------------------------------------

#[test]
fn an_end_on_the_walls_plane_is_not_behind_the_wall() {
    let w = load(&module()).world;
    // The wall is the plane x = 3.5 m, y 0 to 3 m, z 0 to 3 m.
    let on_wall = mm(3.5, 1.5, 0.0);
    let near_side = mm(2.0, 1.5, 0.0);
    let far_side = mm(5.0, 1.5, 0.0);
    assert_eq!(w.line_of_sight_between(on_wall, near_side), Some(true));
    assert_eq!(w.line_of_sight_between(near_side, on_wall), Some(true));
    // Across the wall still blocks, whichever way round.
    assert_eq!(w.line_of_sight_between(near_side, far_side), Some(false));
    assert_eq!(w.line_of_sight_between(far_side, near_side), Some(false));
    // A point on the plane belongs to neither side: it sees both. This is the
    // price of the rule, and a position exactly on the plane is the only case.
    assert_eq!(w.line_of_sight_between(on_wall, far_side), Some(true));
    // One millimetre behind the plane the wall is in the way again.
    let behind = Position::new(3_501, 1_500, 0);
    assert_eq!(w.line_of_sight_between(behind, near_side), Some(false));
    // Off the wall's extent (y > 3 m) the plane holds no face: nothing changes.
    assert_eq!(
        w.line_of_sight_between(mm(3.5, 3.5, 0.0), mm(2.0, 3.5, 0.0)),
        Some(true)
    );
}

#[test]
fn a_creature_held_against_a_wall_still_sees_the_room() {
    // `SYN_C3` stands on the wall's plane (as a creature held by the wall
    // does), `SYN_C2` on the open side. Before the rule the first was blind.
    let mut m = two_creature_module();
    add_creature(&mut m, "syn_c3", "SYN_C3", (3.5, 1.5, 0.0), 2, None);
    let mut loaded = load(&m);
    let (c2, c3) = (
        by_tag(&loaded.world, "SYN_C2"),
        by_tag(&loaded.world, "SYN_C3"),
    );
    run(&mut loaded.world, PERIOD);
    let t = trace(&loaded.world);
    for (observer, other) in [(c3, c2), (c2, c3), (PLAYER, c3), (c3, PLAYER)] {
        assert!(
            t.contains(&(PERIOD, observer, other, "seen")),
            "{observer:?} sees {other:?}: {t:?}"
        );
    }
    assert!(loaded.world.object_seen(c3, c2) && loaded.world.object_seen(c2, c3));
}
