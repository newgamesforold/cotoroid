// SPDX-License-Identifier: GPL-3.0-or-later

//! The danger window (ADR-0024 amendment 17): a creature
//! outside the party that loses a hostile it perceived keeps it perceived,
//! with no exit event, for 30 s; then it is lost. The party and creatures
//! that are not hostile lose what they stop perceiving at once. Synthetic
//! content only.

use crate::perception_common;

use cotoroid_core::perception::{DANGER_TICKS, PerceptionKind};
use cotoroid_core::{Command, CommandId, PERCEPTION_PERIOD_TICKS, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreCommand, EntityId, Position};

use perception_common::*;

const PERIOD: u64 = PERCEPTION_PERIOD_TICKS;

fn mm(x: f32, y: f32) -> Position {
    Position::new((x * 1000.0).round() as i64, (y * 1000.0).round() as i64, 0)
}

/// The synthetic module with `SYN_CREATURE` in `faction` (1 is hostile to the
/// player, 3 neutral) and the door open, so the player can walk round the
/// wall into its view.
fn module_with(faction: u16) -> crate::scripts_common::TestModule {
    let mut m = module();
    m.set("syn_d.utd", "OpenState", Value::Byte(1));
    m.set("syn_c.utc", "FactionID", Value::Word(faction));
    m
}

fn walk(w: &mut World, id: u64, to: Position) {
    let c = Command::new(
        CommandId(id),
        CoreCommand::MoveIntent {
            entity: PLAYER,
            target: to,
        },
    );
    w.step(std::slice::from_ref(&c));
}

/// The perception events `obs` raised about `other`, as `(tick, kind)`.
fn events_of(w: &World, obs: EntityId, other: EntityId) -> Vec<(u64, PerceptionKind)> {
    w.perception_stats()
        .trace
        .iter()
        .filter(|(_, o, x, _)| *o == obs && *x == other)
        .map(|(t, _, _, k)| (*t, *k))
        .collect()
}

/// Walks the player round the wall into the creature's view, then back
/// behind it. Returns the tick the walk back started.
fn in_and_out(w: &mut World) -> u64 {
    walk(w, 1, mm(7.5, 3.5));
    run(w, 10 * PERIOD);
    walk(w, 2, mm(0.5, 0.5));
    run(w, 10 * PERIOD);
    w.tick().0 - 10 * PERIOD
}

#[test]
fn a_hostile_that_loses_the_player_keeps_it_for_thirty_seconds() {
    let mut loaded = load(&module_with(1));
    let w = &mut loaded.world;
    let back = in_and_out(w);
    let mine = events_of(w, SYN_CREATURE, PLAYER);
    let entered = mine
        .iter()
        .filter(|(_, k)| matches!(k, PerceptionKind::Seen | PerceptionKind::Heard))
        .count();
    assert!(entered >= 1, "the creature perceived the player: {mine:?}");
    assert!(
        mine.iter()
            .all(|(_, k)| !matches!(k, PerceptionKind::Vanished | PerceptionKind::Inaudible)),
        "no exit while the window is open: {mine:?}"
    );
    let p = w.perceiver(SYN_CREATURE).expect("perceiver");
    assert!(
        p.seen.contains(&PLAYER) || p.heard.contains(&PLAYER),
        "still perceived"
    );
    assert!(p.danger.contains_key(&PLAYER), "on the danger list");
    assert!(w.perception_stats().danger_held > 0);
    // Out of view since the walk back; the entry runs out 30 s after it was last
    // refreshed, and the player is lost at the first pass after that.
    run(w, DANGER_TICKS + 2 * PERIOD);
    let mine = events_of(w, SYN_CREATURE, PLAYER);
    let exits: Vec<_> = mine
        .iter()
        .filter(|(_, k)| matches!(k, PerceptionKind::Vanished | PerceptionKind::Inaudible))
        .collect();
    assert!(!exits.is_empty(), "lost after the window: {mine:?}");
    assert!(
        exits
            .iter()
            .all(|(t, _)| *t >= back + DANGER_TICKS - 10 * PERIOD),
        "not before 30 s: {exits:?}, back at {back}"
    );
    let p = w.perceiver(SYN_CREATURE).expect("perceiver");
    assert!(!p.seen.contains(&PLAYER) && !p.heard.contains(&PLAYER));
    assert!(!p.danger.contains_key(&PLAYER), "the entry is gone");
}

#[test]
fn a_creature_that_is_not_hostile_loses_the_player_at_once() {
    let mut loaded = load(&module_with(3));
    let w = &mut loaded.world;
    in_and_out(w);
    let mine = events_of(w, SYN_CREATURE, PLAYER);
    assert!(
        mine.iter()
            .any(|(_, k)| matches!(k, PerceptionKind::Vanished | PerceptionKind::Inaudible)),
        "{mine:?}"
    );
    assert!(
        w.perceiver(SYN_CREATURE)
            .expect("perceiver")
            .danger
            .is_empty()
    );
}

#[test]
fn the_party_loses_a_hostile_at_once() {
    let mut loaded = load(&module_with(1));
    let w = &mut loaded.world;
    in_and_out(w);
    let mine = events_of(w, PLAYER, SYN_CREATURE);
    assert!(
        mine.iter()
            .any(|(_, k)| matches!(k, PerceptionKind::Vanished)),
        "{mine:?}"
    );
    assert!(w.perceiver(PLAYER).expect("perceiver").danger.is_empty());
}

#[test]
fn the_danger_list_is_saved_and_an_empty_one_is_omitted() {
    let mut loaded = load(&module_with(1));
    let w = &mut loaded.world;
    in_and_out(w);
    let p = w.perceiver(SYN_CREATURE).expect("perceiver").clone();
    assert!(!p.danger.is_empty());
    let text = serde_json::to_string(&p).expect("encode");
    let back: cotoroid_core::Perceiver = serde_json::from_str(&text).expect("decode");
    assert_eq!(back, p);
    // And through the world's own restore.
    let saved = w.perceivers();
    let mut fresh = load(&module_with(1));
    fresh.world.restore_perceivers(&saved);
    assert_eq!(
        fresh
            .world
            .perceiver(SYN_CREATURE)
            .expect("perceiver")
            .danger,
        p.danger
    );
    let empty = w.perceiver(PLAYER).expect("perceiver").clone();
    assert!(
        !serde_json::to_string(&empty)
            .expect("encode")
            .contains("danger")
    );
}
