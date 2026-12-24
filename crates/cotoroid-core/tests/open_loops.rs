// SPDX-License-Identifier: GPL-3.0-or-later

//! The loops scripts leave running (`crate::open_loops` of the core,
//! ADR-0055 amendment 10): kept on the entity and given again to a frontend
//! that did not see them start. Synthetic content only.

use crate::combat_common;
use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_protocol::{CoreEvent, EntityId, ScriptObject};

use combat_common::{creature, idle, load, module, player};
use scripts_common::{E, St, act, call, d, s};

/// `PlayAnimation(animation, 1.0, seconds)`.
fn play(animation: i32, seconds: f32) -> Vec<St> {
    vec![d(
        "PlayAnimation",
        vec![E::I(animation), E::F(1.0), E::F(seconds)],
    )]
}

/// A world with the scripts of these tests, after its first tick.
fn world() -> World {
    let mut m = module();
    let walk = vec![d(
        "ActionMoveToLocation",
        vec![
            call("Location", vec![E::V(3.0, 1.0, 0.0), E::F(0.0)]),
            E::I(0),
        ],
    )];
    let aside = vec![d(
        "AssignCommand",
        vec![
            call("GetObjectByTag", vec![s("SYN_CREATURE"), E::I(0)]),
            act(vec![d("ClearAllActions", vec![])]),
        ],
    )];
    for (label, name, body) in [
        ("OnClosed", "syn_loop", play(0, -1.0)),
        ("OnOpen", "syn_hour", play(0, 3600.0)),
        ("OnDamaged", "syn_bow", play(102, 1.0)),
        ("OnDeath", "syn_walk", walk),
        ("OnLock", "syn_clear", aside),
    ] {
        m.script(name, body);
        m.hook("syn_d.utd", label, name);
    }
    let mut w = load(&m, 0);
    w.step(&[]);
    assert_eq!(w.open_loop_cues(), []);
    w
}

fn run_as(w: &mut World, name: &str, who: EntityId) {
    let at = w.tick().0 + 1;
    assert!(
        w.force_script(at, name, ScriptObject::Entity(who)),
        "{name}"
    );
    idle(w, 1);
}

/// The loops that would be shown: entity and ticks left.
fn loops(w: &World) -> Vec<(EntityId, Option<u64>)> {
    w.open_loop_cues()
        .into_iter()
        .map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                looping: true,
                ticks,
                ..
            } => (entity, ticks),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_loop_with_no_end_is_given_again_until_another_clip_replaces_it() {
    let mut w = world();
    run_as(&mut w, "syn_loop", creature());
    idle(&mut w, 500);
    assert_eq!(loops(&w), [(creature(), None)]);
    run_as(&mut w, "syn_bow", creature());
    assert_eq!(loops(&w), []);
}

#[test]
fn a_loop_with_a_time_is_given_again_for_what_is_left_of_it() {
    let mut w = world();
    run_as(&mut w, "syn_hour", creature());
    idle(&mut w, 599);
    assert_eq!(loops(&w), [(creature(), Some(3600 * 60 - 599))]);
}

#[test]
fn a_creature_that_walked_off_is_in_no_loop() {
    let mut w = world();
    run_as(&mut w, "syn_loop", creature());
    let at = w.snapshot().entities;
    run_as(&mut w, "syn_walk", creature());
    idle(&mut w, 120);
    assert_ne!(w.snapshot().entities, at, "it walked");
    assert_eq!(loops(&w), []);
}

#[test]
fn clearing_a_queue_with_nothing_to_stop_leaves_the_loop() {
    let mut w = world();
    run_as(&mut w, "syn_loop", creature());
    run_as(&mut w, "syn_clear", player());
    assert_eq!(loops(&w), [(creature(), None)]);
}

/// The next line ends the loop of its speaker, not that of a bystander.
#[test]
fn a_new_line_ends_the_loops_of_those_in_the_conversation() {
    use dialogue_common::{conversation, embedded, entry, link, module_with, reply};
    let dlg = conversation(
        vec![
            entry(embedded("One"), vec![link(0)]),
            entry(embedded("Two"), vec![]),
        ],
        vec![reply(None, vec![link(1)])],
        vec![link(0)],
    );
    let mut m = module_with(&dlg);
    m.script("syn_loop", play(0, -1.0));
    m.hook("syn_d.utd", "OnClosed", "syn_loop");
    let mut w = dialogue_common::load(&m).world;
    idle(&mut w, 10);
    let others: Vec<EntityId> = w
        .snapshot()
        .entities
        .iter()
        .filter(|e| e.kind == cotoroid_protocol::EntityKind::Placeable)
        .map(|e| e.id)
        .take(1)
        .collect();
    let speaker = dialogue_common::creature();
    run_as(&mut w, "syn_loop", speaker);
    w.test_start_loop(others[0], "animloop01", None);
    assert!(loops(&w).iter().any(|(id, _)| *id == speaker));
    let events = idle(&mut w, 1200);
    assert_eq!(dialogue_common::entries_entered(&events).last(), Some(&1));
    let left: Vec<EntityId> = loops(&w).into_iter().map(|(id, _)| id).collect();
    assert_eq!(left, others);
}
