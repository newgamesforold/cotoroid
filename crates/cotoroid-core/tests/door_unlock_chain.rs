// SPDX-License-Identifier: GPL-3.0-or-later

//! The kind of unlock chain the opening module relies on:
//! a key-locked plot
//! door with no hook of its own is opened by the user-defined handler of a
//! creature, which runs when the creature's death script signals user event
//! 1007 and counts deaths in a global. Synthetic content only: one creature,
//! one door, hand-assembled scripts. The engine owes nothing here beyond the
//! generic pieces (death hook, `SignalEvent`, `SetLocked`, globals, the
//! lock check of `Interact`), so these tests pin that those pieces compose.

use crate::combat_common;
use crate::interact_common;
use crate::scripts_common;

use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CoreEvent, DefaultAction, InteractEffect, QueueMode, ScriptHook, ScriptOutcome,
};

use combat_common::*;
use interact_common::{interact, queued_action, until_outcome};
use scripts_common::{E, St, TestModule, call, d, s, tag};

/// A key-locked plot door and a creature whose death script signals user
/// event 1007 on itself; the creature's user-defined script is the "second
/// death unlocks the door" counter. `dead_at_start` is the global's value
/// the module-load script writes before it kills the creature (1: one
/// enemy of the group has already died).
fn chain(dead_at_start: i32) -> TestModule {
    let mut m = module();
    m.script(
        "syn_fail",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    m.hook("syn_d.utd", "OnFailToOpen", "syn_fail");
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    m.set("syn_d.utd", "KeyRequired", Value::Byte(1));
    m.set("syn_d.utd", "Plot", Value::Byte(1));
    m.script(
        "syn_c_death",
        vec![d(
            "SignalEvent",
            vec![E::SelfObj, call("EventUserDefined", vec![E::I(1007)])],
        )],
    );
    m.script(
        "syn_c_ud",
        vec![St::If(
            E::EqI(
                Box::new(call("GetUserDefinedEventNumber", vec![])),
                Box::new(E::I(1007)),
            ),
            vec![St::If(
                E::EqI(
                    Box::new(call("GetGlobalNumber", vec![s("syn_num")])),
                    Box::new(E::I(1)),
                ),
                vec![
                    d("SetLocked", vec![tag("SYN_DOOR"), E::I(0)]),
                    d("SetGlobalNumber", vec![s("syn_num"), E::I(2)]),
                ],
                vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
            )],
            vec![],
        )],
    );
    m.script(
        "syn_kill",
        vec![
            d("SetGlobalNumber", vec![s("syn_num"), E::I(dead_at_start)]),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectDeath", vec![E::I(0), E::I(1)]),
                    tag("SYN_CREATURE"),
                ],
            ),
        ],
    );
    m.hook("syn_c.utc", "ScriptDeath", "syn_c_death");
    m.hook("syn_c.utc", "ScriptUserDefine", "syn_c_ud");
    m.on_module_load("syn_kill");
    m
}

fn user_defined_ran(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                CoreEvent::ScriptRan {
                    script,
                    outcome: ScriptOutcome::Completed,
                    ..
                } if script == "syn_c_ud"
            )
        })
        .count()
}

#[test]
fn the_second_death_unlocks_a_key_locked_plot_door_with_no_hook() {
    let mut world = load(&chain(1), 0);
    let events = idle(&mut world, 5);
    assert!(world.is_dead(creature()));
    // The death script signalled 1007 and the user-defined script ran.
    assert_eq!(user_defined_ran(&events), 1);
    assert_eq!(num(&world, "syn_num"), Some(2));
    let st = world.scripts().expect("scripts on");
    assert!(st.objects[&door()].plot);
    assert!(!st.objects[&door()].locked, "SetLocked(door, FALSE) ran");
    // A click now opens it: no key and no Security.
    let (action, events) = run_interaction(&mut world, door(), 2_000);
    let done = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::InteractionCompleted {
                action: a,
                act,
                effect,
                ..
            } if *a == action => Some((*act, *effect)),
            _ => None,
        })
        .expect("the interaction completed");
    assert_eq!(done, (DefaultAction::Open, InteractEffect::DoorOpened));
    assert!(world.interactable(door()).is_some_and(|i| i.open));
}

#[test]
fn the_first_death_only_counts_and_the_door_stays_locked() {
    let mut world = load(&chain(0), 0);
    let events = idle(&mut world, 5);
    assert!(world.is_dead(creature()));
    assert_eq!(user_defined_ran(&events), 1);
    assert_eq!(num(&world, "syn_num"), Some(1));
    assert!(world.scripts().expect("scripts on").objects[&door()].locked);
    // A click runs the door's fail-to-open hook and leaves it closed.
    let (action, events) = run_interaction(&mut world, door(), 2_000);
    let (effect, hooks) = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::InteractionCompleted {
                action: a,
                effect,
                hooks,
                ..
            } if *a == action => Some((*effect, hooks.clone())),
            _ => None,
        })
        .expect("the interaction completed");
    assert_eq!(effect, InteractEffect::Locked);
    assert_eq!(hooks, vec![ScriptHook::FailToOpen]);
    assert!(world.interactable(door()).is_some_and(|i| !i.open));
}

/// Sends `Interact` at tick 1 and runs to its outcome (the helper of
/// `interaction.rs`, which is not shared).
fn run_interaction(
    world: &mut cotoroid_core::World,
    target: cotoroid_protocol::EntityId,
    limit: u64,
) -> (cotoroid_protocol::ActionId, Vec<CoreEvent>) {
    let (first, _) = world.step(&[cmd(1, interact(target, QueueMode::Replace))]);
    let action = queued_action(&first, 1).unwrap_or_else(|| panic!("accepted: {first:?}"));
    let mut events = first;
    events.extend(until_outcome(world, action, limit));
    (action, events)
}
