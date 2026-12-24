// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A ranged attack needs a clear line (ADR-0022 amendment 8,
//! `specs/combat.md`) on the synthetic module with a
//! wall between the shooter and the target: a shooter in range behind the
//! wall does not fire, walks until the line is clear and then fires; with
//! no wall the first round starts at once. Nothing here comes from game
//! content.

use crate::combat_common;
use crate::interact_common;
use crate::perception_common;

use cotoroid_core::World;
use cotoroid_core::combat::{MELEE_RANGE_MM, RANGED_RANGE_MM, WeaponProfile};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

use cotoroid_protocol::{CoreEvent, QueueMode, WeaponSource};

use combat_common::{attack, cmd, creature, module, player, queued, until_end};
use interact_common::move_object;

fn blaster(ranged: bool) -> WeaponProfile {
    WeaponProfile {
        source: WeaponSource::Test,
        dice: 1,
        sides: 6,
        damage_type: 4,
        threat: 2,
        multiplier: 2,
        ranged,
        range_mm: if ranged {
            RANGED_RANGE_MM
        } else {
            MELEE_RANGE_MM
        },
        gap_mm: None,
        base_factor: 1,
    }
}

/// The combat module with the wall of `perception_common` between the
/// player (entry `(0.5, 0.5)`) and the creature, moved to `(6.5, 1.5)`: 6 m
/// away, behind the wall that stands on `x = 3.5 m`.
fn walled() -> World {
    let mut m = module();
    m.file("surfacemat.2da", perception_common::surfacemat());
    m.file("syn_r0.wok", perception_common::room0_with_wall());
    move_object(&mut m, "Creature List", 0, 6.5, 1.5);
    let mut w = combat_common::load(&m, 0);
    w.set_test_weapon(player(), blaster(true));
    w
}

fn open() -> World {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 6.5, 1.5);
    let mut w = combat_common::load(&m, 0);
    w.set_test_weapon(player(), blaster(true));
    w
}

/// The player attacks at tick 1; returns every event until the attack ends
/// or `limit` ticks.
fn shoot(w: &mut World, limit: u64) -> Vec<CoreEvent> {
    w.force_combat_rolls(&[15, 4]);
    let (events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&events, 1).unwrap_or_else(|| panic!("accepted: {events:?}"));
    let mut all = events;
    all.extend(until_end(w, action, limit));
    all
}

fn first_round(events: &[CoreEvent]) -> Option<u64> {
    events.iter().find_map(|e| match e {
        CoreEvent::AttackResolved { tick, .. } => Some(tick.0),
        _ => None,
    })
}

#[test]
fn without_a_wall_a_ranged_attacker_in_range_fires_at_once() {
    let mut w = open();
    assert_eq!(w.line_of_sight(player(), creature()), Some(true));
    let events = shoot(&mut w, 400);
    assert!(first_round(&events).expect("a round") <= 3);
    assert_eq!(w.combat_stats().sight_blocked_ticks, 0);
}

#[test]
fn behind_a_wall_a_ranged_attacker_in_range_does_not_fire_through_it() {
    let mut w = walled();
    assert_eq!(w.line_of_sight(player(), creature()), Some(false));
    let start = w.placement(player()).unwrap().0;
    let events = shoot(&mut w, 600);
    let tick = first_round(&events).expect("a round after the walk");
    assert!(
        tick > 20,
        "the first round waited for the walk: tick {tick}"
    );
    // At the first round the line was clear and the shooter had moved.
    assert_eq!(w.line_of_sight(player(), creature()), Some(true));
    assert_ne!(w.placement(player()).unwrap().0, start);
    assert!(w.combat_stats().sight_blocked_ticks > 0);
    // Where it stood when the round began is past the wall (x > 3.5 m): the
    // walkmesh has no wall to walk round, so the line clears on crossing.
    assert!(w.placement(player()).unwrap().0.x_mm > 3_500);
}

#[test]
fn a_melee_attacker_is_not_held_by_the_line() {
    // The rule is for ranged attacks: a melee fighter's reach is a few
    // metres and its approach brings it to the target in any case.
    let mut m = module();
    m.file("surfacemat.2da", perception_common::surfacemat());
    m.file("syn_r0.wok", perception_common::room0_with_wall());
    let mut w = combat_common::load(&m, 0);
    w.set_test_weapon(player(), blaster(false));
    let events = shoot(&mut w, 600);
    assert!(first_round(&events).is_some());
    assert_eq!(w.combat_stats().sight_blocked_ticks, 0);
}

#[test]
fn the_hold_is_deterministic() {
    let run = || {
        let mut w = walled();
        let ev = shoot(&mut w, 600);
        cotoroid_core::determinism_hash(&ev, &w.snapshot()).unwrap()
    };
    assert_eq!(run(), run());
}

/// The combat module of [`open`] with the attack clip's `hit` event taken
/// out, as on the shipped blaster clips.
fn open_without_hit_event() -> World {
    let mut m = module();
    let mut model = SyntheticModel::new("syn_mc");
    for (name, length) in [("g8a1", 1.5), ("g8d1", 1.0), ("g8g1", 1.0), ("die", 2.0)] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    move_object(&mut m, "Creature List", 0, 6.5, 1.5);
    let mut w = combat_common::load(&m, 0);
    w.set_test_weapon(player(), blaster(true));
    w
}

fn hit_offsets(events: &[CoreEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved { tick, hit_tick, .. } => Some(hit_tick.0 - tick.0),
            _ => None,
        })
        .collect()
}

/// A blaster round whose clip has no `hit` event and no discharge profile
/// (a `g8a1` clip, no blaster wield) fires one shot 0.5 s into the round and
/// lands its damage when the bolt arrives; a melee
/// round on the same clip keeps the half-round default; a clip with a `hit`
/// event keeps its event.
#[test]
fn a_ranged_round_hits_when_the_bolt_arrives() {
    let mut w = open_without_hit_event();
    let from = w.placement(player()).unwrap().0;
    let to = w.placement(creature()).unwrap().0;
    let fire = cotoroid_core::combat::RANGED_FIRE_TICK;
    let expected = cotoroid_core::combat::ranged::shot_hit_offset(fire, from, to);
    // 6.1 m: fired at 30, 9 ticks of flight.
    assert_eq!(expected, 39);
    let events = shoot(&mut w, 400);
    let offsets = hit_offsets(&events);
    assert_eq!(offsets.first(), Some(&expected), "{offsets:?}");
    let shots = events.iter().find_map(|e| match e {
        CoreEvent::AttackResolved {
            tick,
            shots,
            roll_shot,
            ..
        } => Some((
            shots.iter().map(|t| t.0 - tick.0).collect::<Vec<_>>(),
            *roll_shot,
        )),
        _ => None,
    });
    assert_eq!(
        shots,
        Some((vec![fire], Some(0))),
        "one shot carries the roll"
    );

    let mut w = open_without_hit_event();
    w.set_test_weapon(player(), blaster(false));
    let offsets = hit_offsets(&shoot(&mut w, 2_000));
    assert_eq!(
        offsets.first(),
        Some(&cotoroid_core::combat::DEFAULT_HIT_TICK),
        "{offsets:?}"
    );

    let mut w = open();
    let offsets = hit_offsets(&shoot(&mut w, 400));
    assert_eq!(
        offsets.first(),
        Some(&combat_common::HIT_TICKS),
        "{offsets:?}"
    );
}
