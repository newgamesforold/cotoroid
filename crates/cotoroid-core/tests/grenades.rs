// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Grenades end to end (ADR-0030 amendment 4)
//! on the synthetic combat module: a
//! thrown item needs a clear line, can be thrown at a floor point
//! (`UseItemAt`), releases and lands on the distance-dependent schedule of
//! And its blast spares doors and placeables.
//! Nothing here comes from game content.

use crate::combat_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::World;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CastFailure, CommandOutcome, CoreCommand, CoreEvent, DamageCause, Position, QueueMode,
    RejectReason, UseRefusal,
};

use combat_common::{creature, player};
use interact_common::{door, move_object, plc};
use scripts_common::{E, TestModule, call, d};

use use_common::*;

const SPHERE: i32 = 4;
const CREATURES: i32 = 1;

fn search() -> E {
    call(
        "GetFirstObjectInShape",
        vec![
            E::I(SPHERE),
            E::F(4.0),
            call("GetSpellTargetLocation", vec![]),
            E::I(0),
            E::I(CREATURES),
            E::V(0.0, 0.0, 0.0),
        ],
    )
}

/// The use module with a blast script: it searches a 4 m sphere around the
/// spell's target location for creatures and gives the nearest one a damage
/// effect of `damage` (none when `damage` is `None`). The creature stands at
/// `(2.0, 0.5)`; the door (hit points 20, hardness 3) and the placeable
/// (15, hardness 2) are within the sphere around that point.
fn blast_module(damage: Option<i32>) -> TestModule {
    let mut m = module();
    locked_container(&mut m);
    m.set("syn_d.utd", "HP", Value::Short(20));
    m.set("syn_d.utd", "CurrentHP", Value::Short(20));
    m.set("syn_d.utd", "Hardness", Value::Byte(3));
    move_object(&mut m, "Creature List", 0, 2.0, 0.5);
    let body = match damage {
        Some(n) => vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(n)]),
                search(),
                E::F(0.0),
            ],
        )],
        None => vec![d(
            "GetFirstObjectInShape",
            vec![
                E::I(SPHERE),
                E::F(4.0),
                call("GetSpellTargetLocation", vec![]),
                E::I(0),
                E::I(CREATURES),
                E::V(0.0, 0.0, 0.0),
            ],
        )],
    };
    m.script("syn_nade", body);
    m
}

fn throw_at(item: cotoroid_protocol::ItemId, x_mm: i64, y_mm: i64) -> CoreCommand {
    CoreCommand::UseItemAt {
        actor: player(),
        item,
        point: Position::new(x_mm, y_mm, 0),
        queue: QueueMode::Replace,
    }
}

fn started(events: &[CoreEvent]) -> Vec<(u64, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                tick, impact_tick, ..
            } => Some((tick.0, impact_tick.0)),
            _ => None,
        })
        .collect()
}

fn object_hits(events: &[CoreEvent]) -> Vec<(cotoroid_protocol::EntityId, i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                target,
                cause: DamageCause::Effect,
                applied,
                hit_points,
                ..
            } if *target == plc() || *target == door() => Some((*target, *applied, *hit_points)),
            _ => None,
        })
        .collect()
}

// ---- the throw at a point ------------------------------------------------

#[test]
fn a_grenade_thrown_at_a_floor_point_takes_effect_after_the_cast_time() {
    let m = blast_module(Some(8));
    let mut world = load(&m);
    let item = give(&mut world, GRENADE, 2, 0);
    let (outcome, mut events) = send(&mut world, 1, throw_at(item, 2_000, 500));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    events.extend(run(&mut world, 130));
    let s = started(&events);
    assert_eq!(s.len(), 1);
    // 1.5 m: released at 700 ms, then 1000 * 1.5 / (2 + 3 ln 1.5) = 466 ms
    // (28 ticks) of flight.
    assert_eq!(s[0].1 - s[0].0, 42 + 28);
    let used = item_used(&events);
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].0, s[0].0 + 42, "the unit goes at the release");
    assert_eq!(world.item(item).unwrap().stack_size, 1);
    assert_eq!(
        hp(&world, creature()),
        12,
        "the creature in the shape took 8"
    );
}

#[test]
fn a_point_off_the_floor_is_refused_and_the_floor_height_is_taken() {
    let m = blast_module(Some(8));
    let mut world = load(&m);
    let item = give(&mut world, GRENADE, 1, 0);
    // 500 m from any floor.
    let (outcome, _) = send(&mut world, 1, throw_at(item, 500_000, 500_000));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotUse(UseRefusal::NotOnFloor)
    );
    assert_eq!(world.item(item).unwrap().stack_size, 1);
    // A point on the floor keeps its x and y and takes the floor's height.
    let on = world.throw_point(Position::new(2_000, 500, 7_000)).unwrap();
    assert_eq!((on.x_mm, on.y_mm), (2_000, 500));
    assert_eq!(on.z_mm, 0);
    assert!(
        world
            .throw_point(Position::new(500_000, 500_000, 0))
            .is_none()
    );
}

#[test]
fn a_throw_is_refused_like_use_item_for_a_missing_item() {
    let m = blast_module(Some(8));
    let mut world = load(&m);
    let (outcome, _) = send(
        &mut world,
        1,
        throw_at(cotoroid_protocol::ItemId(9_999), 2_000, 500),
    );
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotUse(UseRefusal::NoSuchItem)
    );
}

// ---- the line -------------------------------------------------------------------

fn walled() -> World {
    let mut m = module();
    m.file("surfacemat.2da", perception_common::surfacemat());
    m.file("syn_r0.wok", perception_common::room0_with_wall());
    move_object(&mut m, "Creature List", 0, 6.5, 1.5);
    load(&m)
}

fn open() -> World {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 6.5, 1.5);
    load(&m)
}

#[test]
fn a_grenade_in_range_behind_a_wall_waits_for_a_clear_line() {
    let mut w = walled();
    assert_eq!(w.line_of_sight(player(), creature()), Some(false));
    let item = give(&mut w, GRENADE, 1, 0);
    let (_, mut events) = send(&mut w, 1, use_item(item, creature()));
    events.extend(run(&mut w, 700));
    let s = started(&events);
    assert_eq!(s.len(), 1, "{events:?}");
    assert!(
        s[0].0 > 20,
        "the throw waited for the walk: tick {}",
        s[0].0
    );
    assert!(w.power_stats().throw_blocked_ticks > 0);
}

#[test]
fn a_grenade_in_the_open_is_thrown_at_once() {
    let mut w = open();
    let item = give(&mut w, GRENADE, 1, 0);
    let (_, mut events) = send(&mut w, 1, use_item(item, creature()));
    events.extend(run(&mut w, 150));
    let s = started(&events);
    assert_eq!(s.len(), 1);
    assert!(s[0].0 <= 3, "tick {}", s[0].0);
    assert_eq!(w.power_stats().throw_blocked_ticks, 0);
}

#[test]
fn a_force_power_is_not_held_by_the_throw_rule() {
    // The rule is for thrown items: a Force power keeps the range-only rule
    // of ADR-0022 amendment 8.
    let mut w = walled();
    let (_, mut events) = send(&mut w, 1, cast_power(ZAP, creature()));
    events.extend(run(&mut w, 150));
    assert_eq!(started(&events).len(), 1);
    assert_eq!(w.power_stats().throw_blocked_ticks, 0);
}

// ---- the blast spares doors and placeables ----------------------

#[test]
fn a_blast_does_not_hurt_doors_and_placeables_in_its_shape() {
    let m = blast_module(Some(8));
    let mut world = load(&m);
    let item = give(&mut world, GRENADE, 1, 0);
    let (_, mut events) = send(&mut world, 1, throw_at(item, 2_000, 500));
    events.extend(run(&mut world, 160));
    // The creature in the shape took 8 (the blast did run) ...
    assert_eq!(hp(&world, creature()), 12);
    // ... and neither the placeable nor the door in the same shape did.
    assert!(
        object_hits(&events).is_empty(),
        "{:?}",
        object_hits(&events)
    );
    assert_eq!(world.durability(plc()).unwrap().hp, 15);
    assert_eq!(world.durability(door()).unwrap().hp, 20);
}

#[test]
fn a_huge_blast_still_destroys_no_object() {
    let m = blast_module(Some(40));
    let mut world = load(&m);
    let item = give(&mut world, GRENADE, 1, 0);
    let (_, _) = send(&mut world, 1, throw_at(item, 2_000, 500));
    run(&mut world, 160);
    assert!(!world.object_destroyed(plc()));
    assert!(!world.object_destroyed(door()));
    assert_eq!(world.use_stats().objects_destroyed, 0);
}

#[test]
fn a_script_damage_effect_on_an_object_still_does_nothing_outside_a_blast() {
    // Is unchanged for a script that aims a damage effect at an
    // object by itself.
    let mut m = module();
    locked_container(&mut m);
    m.script(
        "syn_direct",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(9)]),
                scripts_common::tag("SYN_PLC"),
                E::F(0.0),
            ],
        )],
    );
    m.on_module_load("syn_direct");
    let mut world = load(&m);
    run(&mut world, 5);
    assert_eq!(world.durability(plc()).unwrap().hp, 15);
}

// ---- release, flight and the unit --------------------------------

fn ticks_of(events: &[CoreEvent], want: fn(&CoreEvent) -> bool) -> Vec<u64> {
    events
        .iter()
        .filter(|e| want(e))
        .map(|e| match e {
            CoreEvent::CastStarted { tick, .. }
            | CoreEvent::CastCompleted { tick, .. }
            | CoreEvent::ItemUsed { tick, .. }
            | CoreEvent::CastFailed { tick, .. } => tick.0,
            _ => unreachable!(),
        })
        .collect()
}

fn start_ticks(e: &[CoreEvent]) -> Vec<u64> {
    ticks_of(e, |e| matches!(e, CoreEvent::CastStarted { .. }))
}
fn release_ticks(e: &[CoreEvent]) -> Vec<u64> {
    ticks_of(e, |e| matches!(e, CoreEvent::ItemUsed { .. }))
}
fn impact_ticks(e: &[CoreEvent]) -> Vec<u64> {
    ticks_of(e, |e| matches!(e, CoreEvent::CastCompleted { .. }))
}
fn failures(e: &[CoreEvent]) -> Vec<CastFailure> {
    e.iter()
        .filter_map(|e| match e {
            CoreEvent::CastFailed { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect()
}

fn position_of(w: &World, id: cotoroid_protocol::EntityId) -> Position {
    w.snapshot()
        .entities
        .iter()
        .find(|e| e.id == id)
        .unwrap()
        .position
}

#[test]
fn a_close_throw_releases_at_700_ms_and_lands_about_608_ms_later() {
    // The thrower stands at (0.5, 0.5): a point 3.5 m east is on the floor
    // at the same height.
    let mut w = open();
    let item = give(&mut w, GRENADE, 2, 0);
    let (_, mut events) = send(&mut w, 1, throw_at(item, 4_000, 500));
    events.extend(run(&mut w, 200));
    let (s, r, i) = (
        start_ticks(&events),
        release_ticks(&events),
        impact_ticks(&events),
    );
    assert_eq!((s.len(), r.len(), i.len()), (1, 1, 1), "{events:?}");
    assert_eq!(r[0] - s[0], 42, "700 ms below 10 m");
    // 1000 * 3.5 / (2 + 3 ln 3.5) = 607 ms: 36 ticks (the research's 3.50892 m
    // gives 608 ms).
    assert_eq!(i[0] - r[0], 36, "about 608 ms of flight");
    // The cast announced the same timing at its start.
    assert_eq!(started(&events)[0].1, i[0]);
}

#[test]
fn a_far_throw_releases_at_800_ms_and_flies_longer() {
    let mut w = open();
    let here = position_of(&w, player());
    let point = w
        .throw_point(Position::new(here.x_mm + 11_000, here.y_mm, 0))
        .expect("floor");
    let item = give(&mut w, GRENADE, 1, 0);
    let (_, mut events) = send(&mut w, 1, throw_at(item, point.x_mm, point.y_mm));
    events.extend(run(&mut w, 300));
    let (s, r, i) = (
        start_ticks(&events),
        release_ticks(&events),
        impact_ticks(&events),
    );
    assert_eq!((s.len(), r.len(), i.len()), (1, 1, 1), "{events:?}");
    assert_eq!(r[0] - s[0], 48, "800 ms from 10 m");
    // The flight is the formula's at the measured distance (about 11 m).
    let sq = (point.x_mm - here.x_mm).pow(2)
        + (point.y_mm - here.y_mm).pow(2)
        + (point.z_mm - here.z_mm).pow(2);
    #[allow(clippy::cast_precision_loss)]
    let metres = (sq as f64).sqrt() / 1000.0;
    #[allow(clippy::disallowed_methods)]
    let want = 1000.0 * metres / (2.0 + 3.0 * metres.ln()) * 0.06;
    #[allow(clippy::cast_precision_loss)]
    let got = (i[0] - r[0]) as f64;
    assert!((want - got).abs() <= 1.0, "{want} vs {got}");
    assert!(i[0] - r[0] > 36);
}

#[test]
fn the_unit_is_spent_when_the_release_is_processed_not_at_the_impact() {
    let mut w = open();
    let item = give(&mut w, GRENADE, 2, 0);
    let (_, mut events) = send(&mut w, 1, throw_at(item, 4_000, 500));
    let s = start_ticks(&events)[0];
    // Just before the release: nothing spent.
    events.extend(run(&mut w, 38));
    assert!(release_ticks(&events).is_empty());
    assert_eq!(w.item(item).unwrap().stack_size, 2);
    // After it: one unit is gone, the blast has not landed.
    events.extend(run(&mut w, 8));
    assert_eq!(release_ticks(&events), vec![s + 42]);
    assert!(impact_ticks(&events).is_empty());
    assert_eq!(w.item(item).unwrap().stack_size, 1);
    // The impact spends nothing more.
    events.extend(run(&mut w, 80));
    assert_eq!(impact_ticks(&events).len(), 1);
    assert_eq!(item_used(&events).len(), 1);
    assert_eq!(w.item(item).unwrap().stack_size, 1);
}

#[test]
fn the_last_unit_leaves_the_inventory_at_the_release() {
    let mut w = open();
    let item = give(&mut w, GRENADE, 1, 0);
    let (_, mut events) = send(&mut w, 1, throw_at(item, 4_000, 500));
    events.extend(run(&mut w, 46));
    assert_eq!(release_ticks(&events).len(), 1);
    assert!(impact_ticks(&events).is_empty());
    assert!(w.item(item).is_none(), "gone before the blast");
    // The blast still lands.
    events.extend(run(&mut w, 80));
    assert_eq!(impact_ticks(&events).len(), 1);
}

#[test]
fn an_invalid_target_before_the_release_leaves_the_unit_unspent() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 6.5, 1.5);
    m.script(
        "syn_kill",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.3),
                scripts_common::act(vec![d(
                    "DestroyObject",
                    vec![scripts_common::tag("SYN_CREATURE")],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_kill");
    let mut w = load(&m);
    let item = give(&mut w, GRENADE, 1, 0);
    let (_, mut events) = send(&mut w, 1, use_item(item, creature()));
    events.extend(run(&mut w, 120));
    assert_eq!(start_ticks(&events).len(), 1, "the throw began");
    assert!(release_ticks(&events).is_empty(), "no release: {events:?}");
    assert!(impact_ticks(&events).is_empty());
    assert_eq!(failures(&events), vec![CastFailure::TargetGone]);
    assert_eq!(w.item(item).unwrap().stack_size, 1, "unspent");
}

#[test]
fn an_interrupt_after_the_release_does_not_refund() {
    let mut w = open();
    let item = give(&mut w, GRENADE, 2, 0);
    let (_, mut events) = send(&mut w, 1, throw_at(item, 4_000, 500));
    events.extend(run(&mut w, 46));
    assert_eq!(w.item(item).unwrap().stack_size, 1);
    let (_, more) = send(
        &mut w,
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(500, 1_500, 0),
        },
    );
    events.extend(more);
    events.extend(run(&mut w, 120));
    assert_eq!(w.item(item).unwrap().stack_size, 1, "nothing is given back");
    assert_eq!(item_used(&events).len(), 1);
}

// ---- the line -----------------------------------------------------------

#[test]
fn a_floor_throw_through_a_wall_is_not_held_for_a_line() {
    let mut w = walled();
    // The wall is between the thrower and the point.
    let here = position_of(&w, player());
    assert_eq!(
        w.line_of_sight_between(here, Position::new(6_500, 1_500, 0)),
        Some(false)
    );
    let item = give(&mut w, GRENADE, 1, 0);
    let (outcome, mut events) = send(&mut w, 1, throw_at(item, 6_500, 1_500));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    events.extend(run(&mut w, 200));
    let s = start_ticks(&events);
    assert_eq!(s.len(), 1);
    assert!(s[0] <= 3, "thrown at once: tick {}", s[0]);
    assert_eq!(w.power_stats().throw_blocked_ticks, 0);
    // It lands at the aimed point on the schedule.
    let (r, i) = (release_ticks(&events), impact_ticks(&events));
    assert_eq!((r.len(), i.len()), (1, 1));
    assert_eq!(r[0] - s[0], 42);
}

#[test]
fn an_object_throw_behind_a_wall_still_walks_round_for_a_line() {
    let mut w = walled();
    let item = give(&mut w, GRENADE, 1, 0);
    let (_, mut events) = send(&mut w, 1, use_item(item, creature()));
    events.extend(run(&mut w, 700));
    let s = start_ticks(&events);
    assert_eq!(s.len(), 1);
    assert!(s[0] > 20, "waited for the walk: tick {}", s[0]);
    assert!(w.power_stats().throw_blocked_ticks > 0);
}

// ---- the save DC and the feats are the content's business -------------

#[test]
fn the_engine_answers_the_feat_checks_a_blast_script_makes() {
    // The content's blast script lowers the save DC for two feats and adds
    // damage for a third: it asks `GetHasFeat` of the thrower. The engine
    // supplies that answer (nothing of the DC is hard-coded here).
    let mut m = module();
    m.script(
        "syn_nade",
        vec![
            module_local(0, call("GetHasFeat", vec![E::I(3), E::SelfObj])),
            module_local(1, call("GetHasFeat", vec![E::I(99), E::SelfObj])),
        ],
    );
    let mut s = spec(10, 10);
    s.feats = vec![3];
    let mut w = load_with(&m, &s, 0);
    let item = give(&mut w, GRENADE, 1, 0);
    send(&mut w, 1, throw_at(item, 4_000, 500));
    run(&mut w, 200);
    assert_eq!(module_slot(&w, 0), 1, "the thrower has feat 3");
    assert_eq!(module_slot(&w, 1), 0, "and not feat 99");
}

// ---- determinism ----------------------------------------------------------------

#[test]
fn the_same_throw_gives_the_same_events() {
    let go = || {
        let m = blast_module(Some(8));
        let mut world = load(&m);
        let item = give(&mut world, GRENADE, 1, 0);
        let (_, mut events) = send(&mut world, 1, throw_at(item, 2_000, 500));
        events.extend(run(&mut world, 130));
        events
    };
    let (a, b) = (go(), go());
    assert_eq!(a, b);
    assert!(a.iter().any(|e| matches!(e, CoreEvent::ItemUsed { .. })));
}

fn area(world: &World, power: i32) -> Option<cotoroid_protocol::PowerAreaView> {
    let answers = world.query(&[cotoroid_protocol::Query::PowerArea {
        actor: player(),
        power,
    }]);
    match answers.as_slice() {
        [cotoroid_protocol::QueryResult::PowerArea(a)] => *a,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_area_of_a_grenade_is_the_sphere_its_script_searches() {
    let world = load(&blast_module(Some(5)));
    let view = area(&world, GRENADE).expect("a sphere");
    assert_eq!(view.radius_mm, 4_000);
    assert_eq!(view.centre, cotoroid_protocol::PowerAreaCentre::Target);
}

#[test]
fn a_sphere_around_the_user_is_centred_on_the_caster() {
    let mut m = module();
    m.script(
        "syn_nade",
        vec![d(
            "GetFirstObjectInShape",
            vec![
                E::I(SPHERE),
                E::F(6.0),
                call("GetLocation", vec![E::SelfObj]),
                E::I(0),
                E::I(CREATURES),
                E::V(0.0, 0.0, 0.0),
            ],
        )],
    );
    let view = area(&load(&m), GRENADE).expect("a sphere");
    assert_eq!(view.radius_mm, 6_000);
    assert_eq!(view.centre, cotoroid_protocol::PowerAreaCentre::Caster);
}

#[test]
fn a_power_on_one_target_has_no_area() {
    assert_eq!(area(&load(&module()), ZAP), None);
}

#[test]
fn a_friendly_power_has_no_area() {
    let mut m = module();
    m.script(
        "syn_heal",
        vec![d(
            "GetFirstObjectInShape",
            vec![
                E::I(SPHERE),
                E::F(30.0),
                call("GetLocation", vec![E::SelfObj]),
                E::I(0),
                E::I(CREATURES),
                E::V(0.0, 0.0, 0.0),
            ],
        )],
    );
    assert_eq!(
        area(&load(&m), MEDPAC),
        None,
        "a search for friends is no blast"
    );
}

#[test]
fn asking_for_an_area_changes_nothing() {
    let mut world = load(&blast_module(Some(5)));
    let mut twin = world.clone();
    let creature_hp = hp(&world, creature());
    assert!(area(&world, GRENADE).is_some());
    assert_eq!(
        hp(&world, creature()),
        creature_hp,
        "the blast was only a question"
    );
    let (a, _) = world.step(&[]);
    let (b, _) = twin.step(&[]);
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

#[test]
fn a_floor_throw_can_be_an_order_and_shows_its_place() {
    let mut world = load(&blast_module(Some(5)));
    let item = give(&mut world, GRENADE, 2, 0);
    send(
        &mut world,
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    );
    let throw = CoreCommand::UseItemAt {
        actor: player(),
        item,
        point: Position::new(2_000, 500, 0),
        queue: QueueMode::Order,
    };
    let (outcome, _) = send(&mut world, 2, throw);
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    let answers = world.query(&[cotoroid_protocol::Query::CombatStatus]);
    let [cotoroid_protocol::QueryResult::CombatStatus(members)] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    let order = &members[0].orders[0];
    assert_eq!(order.item, Some(item));
    assert_eq!(order.target, None);
    assert!(order.point.is_some(), "the place shows in the plan");
}

// ---- a released grenade always lands -------------------------------------

/// The blast module, a unit thrown at (2.0, 0.5) and the tick it was
/// released on; the blast takes 8 from the creature.
fn thrown_blast() -> (World, cotoroid_protocol::ItemId, Vec<CoreEvent>, u64) {
    thrown_blast_with(false)
}

/// As [`thrown_blast`]; with `kill` the module kills the thrower 1 s after
/// the load, between the release and the impact.
fn thrown_blast_with(kill: bool) -> (World, cotoroid_protocol::ItemId, Vec<CoreEvent>, u64) {
    let mut m = blast_module(Some(8));
    if kill {
        m.script(
            "syn_kill",
            vec![d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    scripts_common::act(vec![d(
                        "ApplyEffectToObject",
                        vec![
                            E::I(0),
                            call("EffectDeath", vec![E::I(0), E::I(0)]),
                            pc(),
                            E::F(0.0),
                        ],
                    )]),
                ],
            )],
        );
        m.on_module_load("syn_kill");
    }
    let mut w = load(&m);
    let item = give(&mut w, GRENADE, 2, 0);
    let (_, mut events) = send(&mut w, 1, throw_at(item, 2_000, 500));
    events.extend(run(&mut w, 44));
    let released = release_ticks(&events);
    assert_eq!(released.len(), 1);
    assert!(impact_ticks(&events).is_empty());
    (w, item, events, released[0])
}

/// The tick the same throw lands on when nothing disturbs it.
fn scheduled_impact() -> u64 {
    let (mut w, _, mut events, _) = thrown_blast();
    events.extend(run(&mut w, 120));
    let i = impact_ticks(&events);
    assert_eq!(i.len(), 1);
    i[0]
}

#[test]
fn a_move_order_after_the_release_does_not_stop_the_blast() {
    let want = scheduled_impact();
    let (mut w, _, mut events, _) = thrown_blast();
    let (_, more) = send(
        &mut w,
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(500, 1_500, 0),
        },
    );
    events.extend(more);
    events.extend(run(&mut w, 120));
    assert_eq!(impact_ticks(&events), vec![want], "once, on schedule");
    assert_eq!(hp(&w, creature()), 12, "the creature took the blast");
}

#[test]
fn the_throwers_death_after_the_release_does_not_stop_the_blast() {
    let want = scheduled_impact();
    let (mut w, _, mut events, _) = thrown_blast_with(true);
    events.extend(run(&mut w, 120));
    assert!(w.is_dead(player()), "the thrower died");
    assert_eq!(impact_ticks(&events), vec![want], "once, on schedule");
    assert_eq!(hp(&w, creature()), 12);
}

#[test]
fn a_save_between_the_release_and_the_impact_keeps_the_blast() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    let want = scheduled_impact();
    let (w, _, mut events, _) = thrown_blast();
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("grenade"),
        driver: None,
        mod_set: None,
    };
    let saved = save_world(&w, &info).expect("save");
    let mut manager = blast_module(Some(8)).manager();
    let mut restored = restore_world(
        &saved,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restore")
    .world;
    events.extend(run(&mut restored, 120));
    assert_eq!(impact_ticks(&events), vec![want], "once, on schedule");
    assert_eq!(hp(&restored, creature()), 12);
}

// ---- who a throw would hit ----------------------------------------------

#[test]
fn who_a_throw_would_hit_is_whom_its_script_harms_there() {
    let world = load(&blast_module(Some(8)));
    let hash = || cotoroid_core::world_save::state_hash(&world, None).expect("hash");
    let before = hash();
    let struck = |x_mm, y_mm| {
        let place = Position::new(x_mm, y_mm, 0);
        let struck = world.struck_at(player(), GRENADE, place);
        struck.into_iter().collect::<Vec<_>>()
    };
    // The script harms the first creature it finds, the nearest: an enemy
    // near the place, or the thrower at their own feet.
    assert_eq!(struck(2_000, 500), [creature()]);
    let feet = position_of(&world, player());
    assert_eq!(struck(feet.x_mm, feet.y_mm), [player()]);
    assert!(struck(60_000, 60_000).is_empty(), "nobody is there");
    assert_eq!(hash(), before, "asking changes nothing");
}

#[test]
fn a_blast_that_harms_nobody_strikes_nobody() {
    let world = load(&blast_module(None));
    let place = Position::new(2_000, 500, 0);
    assert!(world.struck_at(player(), GRENADE, place).is_empty());
    assert!(world.struck_at(player(), 99_999, place).is_empty());
}
