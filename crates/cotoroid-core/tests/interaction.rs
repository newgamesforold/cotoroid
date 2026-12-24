// SPDX-License-Identifier: GPL-3.0-or-later

//! `Interact`, the approach-and-act action, door and container state and
//! `Affordances` (ADR-0020, `specs/interaction.md`) on the synthetic
//! module. Tests that pin a provisional choice say so in their doc comment.

use crate::control_common;
use crate::dialogue_common;
use crate::interact_common;
use crate::scripts_common;

use cotoroid_core::interact::{Act, InteractAction, InteractSource, Interactable};
use cotoroid_core::script::Action;
use cotoroid_core::{DOOR_RANGE_MM, PLACEABLE_RANGE_MM, TALK_RANGE_MM, World};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_protocol::{
    ActionId, CancelCause, CommandClass, CommandId, CommandOutcome, CoreCommand, CoreEvent,
    DefaultAction, DialogueStartSource, EntityKind, Facing, Gait, InteractEffect,
    InteractionFailure, LockKind, Position, Query, QueryResult, QueueMode, RejectReason,
    ScriptHook, ScriptObject, ScriptSource, SteerStopReason, Unavailable,
};

use control_common::{consequences, probe};
use interact_common::*;
use scripts_common::{E, TestModule, act, call, d, h, s, tag};

fn ground(a: Position, b: Position) -> i128 {
    let dx = i128::from(a.x_mm - b.x_mm);
    let dy = i128::from(a.y_mm - b.y_mm);
    dx * dx + dy * dy
}

fn position(world: &World, id: cotoroid_protocol::EntityId) -> Position {
    world.placement(id).expect("entity").0
}

/// Sends `Interact` at tick 1 and runs to its outcome.
fn run_interaction(
    world: &mut World,
    target: cotoroid_protocol::EntityId,
    limit: u64,
) -> (ActionId, Vec<CoreEvent>) {
    let (first, _) = world.step(&[cmd(1, interact(target, QueueMode::Replace))]);
    let action = queued_action(&first, 1).unwrap_or_else(|| panic!("accepted: {first:?}"));
    let mut events = first;
    events.extend(until_outcome(world, action, limit));
    (action, events)
}

fn completed(
    events: &[CoreEvent],
    action: ActionId,
) -> Option<(DefaultAction, InteractEffect, u64, Vec<ScriptHook>)> {
    events.iter().find_map(|e| match e {
        CoreEvent::InteractionCompleted {
            action: a,
            act,
            effect,
            approach_ticks,
            hooks,
            ..
        } if *a == action => Some((*act, *effect, *approach_ticks, hooks.clone())),
        _ => None,
    })
}

fn tick_of(e: &CoreEvent) -> Option<u64> {
    match e {
        CoreEvent::InteractionCompleted { tick, .. }
        | CoreEvent::DialogueStarted { tick, .. }
        | CoreEvent::ScriptRan { tick, .. } => Some(tick.0),
        _ => None,
    }
}

#[test]
fn talk_to_a_creature_approaches_then_starts_its_conversation() {
    let mut world = load(&module());
    let start = position(&world, player());
    assert!(ground(start, position(&world, creature())) > i128::from(TALK_RANGE_MM).pow(2));
    let (action, events) = run_interaction(&mut world, creature(), 2_000);
    let (act, effect, approach, hooks) = completed(&events, action).expect("acted");
    assert_eq!(act, DefaultAction::Talk);
    assert_eq!(effect, InteractEffect::ConversationRequested);
    assert!(hooks.is_empty());
    assert!(approach > 0, "it walked first");
    // The approach is a path with this action as its cause.
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PathPlanned { entity, .. } if *entity == player()))
    );
    // In range at the act, not before.
    let here = position(&world, player());
    assert!(ground(here, position(&world, creature())) <= i128::from(TALK_RANGE_MM).pow(2));
    // The conversation starts in the dialogue phase of the act's tick, the
    // start path of `specs/dialogue.md` section 3 step 3.
    world.step(&[]);
    let started = events
        .iter()
        .chain(world.step(&[]).0.iter())
        .find_map(|e| match e {
            CoreEvent::DialogueStarted {
                owner,
                listener,
                source,
                ..
            } => Some((*owner, *listener, *source)),
            _ => None,
        });
    let (owner, listener, source) = started.expect("conversation started");
    assert_eq!(owner, ScriptObject::Entity(creature()));
    assert_eq!(listener, Some(player()));
    assert_eq!(
        source,
        DialogueStartSource::Action {
            caller: ScriptObject::Entity(player())
        }
    );
    // The player stopped and faces the creature.
    assert!(
        world
            .locomotion(player())
            .is_some_and(|l| l.goal().is_none())
    );
}

#[test]
fn the_act_and_the_conversation_start_in_the_same_tick() {
    let mut world = load(&module());
    let (action, events) = run_interaction(&mut world, creature(), 2_000);
    let act_tick = events
        .iter()
        .find(|e| matches!(e, CoreEvent::InteractionCompleted { action: a, .. } if *a == action))
        .and_then(tick_of)
        .expect("act");
    let started = events
        .iter()
        .find(|e| matches!(e, CoreEvent::DialogueStarted { .. }))
        .and_then(tick_of);
    assert_eq!(started, Some(act_tick));
}

#[test]
fn open_an_unlocked_door() {
    let mut world = load(&module());
    let (action, events) = run_interaction(&mut world, door(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(
        (act, effect),
        (DefaultAction::Open, InteractEffect::DoorOpened)
    );
    assert_eq!(hooks, vec![ScriptHook::Open]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::OpenStateChanged { entity, open: true, by: Some(b), .. }
            if *entity == door() && *b == player()
    )));
    // The hook ran on the door in the act's tick and saw the player.
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ScriptRan { source: ScriptSource::Hook(ScriptHook::Open), caller, .. }
            if *caller == ScriptObject::Entity(door())
    )));
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert!(world.interactable(door()).is_some_and(|i| i.open));
    assert!(
        ground(position(&world, player()), position(&world, door()))
            <= i128::from(DOOR_RANGE_MM).pow(2)
    );
    // An open door offers nothing more.
    let (again, _) = world.step(&[cmd(2, interact(door(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&again, 2),
        Some(CommandOutcome::Rejected(RejectReason::CannotInteract(
            Unavailable::AlreadyOpen
        )))
    );
}

#[test]
fn a_locked_door_fires_on_fail_to_open_and_stays_closed() {
    let mut m = module();
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, door(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!((act, effect), (DefaultAction::Open, InteractEffect::Locked));
    assert_eq!(hooks, vec![ScriptHook::FailToOpen]);
    assert_eq!(num(&world, "syn_num"), Some(7));
    assert!(world.interactable(door()).is_some_and(|i| !i.open));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::OpenStateChanged { .. }))
    );
    assert_eq!(
        world.interactable(door()).and_then(|i| i.last_used_by),
        Some(player())
    );
}

#[test]
fn use_a_placeable_fires_on_used_with_get_last_used_by() {
    let mut world = load(&module());
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, approach, hooks) = completed(&events, action).expect("acted");
    assert_eq!((act, effect), (DefaultAction::Use, InteractEffect::Used));
    assert_eq!(hooks, vec![ScriptHook::Used]);
    assert!(approach > 0);
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert!(
        ground(position(&world, player()), position(&world, plc()))
            <= i128::from(PLACEABLE_RANGE_MM).pow(2)
    );
}

/// A placeable that has a conversation and an `OnUsed` script is used: the
/// script decides whether a conversation starts (the
/// K1CP force field terminal starts its own talk from `OnUsed`).
#[test]
fn a_placeable_with_a_conversation_and_an_onused_script_is_used_not_talked_to() {
    let mut m = module();
    m.set(
        "syn_p.utp",
        "Conversation",
        Value::ResRef(ResRef::new("syn_dlg")),
    );
    let mut world = load(&m);
    assert_eq!(
        world.default_action(player(), plc()),
        Ok(DefaultAction::Use)
    );
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!((act, effect), (DefaultAction::Use, InteractEffect::Used));
    assert_eq!(hooks, vec![ScriptHook::Used]);
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    // No conversation was requested by the act itself.
    let later = world.step(&[]).0;
    assert!(
        !events
            .iter()
            .chain(later.iter())
            .any(|e| matches!(e, CoreEvent::DialogueStarted { .. })),
        "the OnUsed script did not start one"
    );
}

/// Without an `OnUsed` script the click talks, as before.
#[test]
fn a_placeable_with_a_conversation_and_no_onused_script_talks() {
    let mut m = module();
    m.set(
        "syn_p.utp",
        "Conversation",
        Value::ResRef(ResRef::new("syn_dlg")),
    );
    m.set("syn_p.utp", "OnUsed", Value::ResRef(ResRef::new("")));
    let mut world = load(&m);
    assert_eq!(
        world.default_action(player(), plc()),
        Ok(DefaultAction::Talk)
    );
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(
        (act, effect),
        (DefaultAction::Talk, InteractEffect::ConversationRequested)
    );
    assert!(hooks.is_empty());
}

#[test]
fn a_container_opens_and_is_counted() {
    let mut m = module();
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    m.script("syn_opened", record_pc("GetLastOpenedBy"));
    m.hook("syn_p.utp", "OnOpen", "syn_opened");
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(
        (act, effect),
        (
            DefaultAction::OpenContainer,
            InteractEffect::ContainerOpened
        )
    );
    // A container's OnUsed runs after its OnOpen (KotOR.js).
    assert_eq!(hooks, vec![ScriptHook::Open, ScriptHook::Used]);
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert_eq!(world.interact_stats().containers_opened, 1);
}

/// `OnUsed` alone knows who clicked, on the first click and on a later one
/// at a container already open.
#[test]
fn an_unlocked_container_runs_on_used_on_every_click() {
    let mut m = module();
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (_, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(effect, InteractEffect::ContainerOpened);
    assert_eq!(hooks, vec![ScriptHook::Used]);
    assert_eq!(flag(&world, "syn_flag"), Some(true));

    let mut world = load(&m);
    world.test_set_open(plc(), true);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (_, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(effect, InteractEffect::ContainerAlreadyOpen);
    assert_eq!(hooks, vec![ScriptHook::Used]);
}

#[test]
fn the_target_destroyed_mid_approach_fails_target_gone() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d("DestroyObject", vec![tag("SYN_CREATURE")])]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, creature(), 2_000);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::TargetGone)
    );
    assert!(completed(&events, action).is_none());
    // The approach stopped.
    let (more, _) = world.step(&[]);
    assert!(
        !more
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityMoved { entity, .. } if *entity == player()))
    );
}

#[test]
fn a_target_out_of_reach_fails_unreachable() {
    let mut m = module();
    // Far outside the walkmesh: its nearest walkable point is metres away.
    move_object(&mut m, "Placeable List", 0, 30.0, 30.0);
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 50);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Unreachable)
    );
    // It did not walk toward a point it could not use.
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityMoved { entity, .. } if *entity == player()))
    );
}

#[test]
fn a_placeable_inside_a_wall_is_approached_from_the_nearest_walkable_point() {
    let mut m = module();
    // Inside the non-walkable wall block (column 3), half a metre from its
    // edge: the approach point is on the edge, within range.
    move_object(&mut m, "Placeable List", 0, 3.5, 1.5);
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    assert!(completed(&events, action).is_some(), "{events:?}");
}

#[test]
fn refused_in_a_conversation_under_no_clicks_and_for_a_non_leader() {
    // In a conversation: the context row (ADR-0018 decision 7).
    let mut m = module();
    m.script(
        "syn_start",
        dialogue_common::start_from_creature(dialogue_common::DLG),
    );
    m.on_module_load("syn_start");
    let mut world = load(&m);
    idle(&mut world, 3);
    assert!(world.dialogue().is_some_and(|d| d.active.is_some()));
    let (events, _) = world.step(&[cmd(1, interact(door(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Rejected(RejectReason::WrongContext))
    );

    // Under NoClicks (its provisional scope holds Interaction).
    let mut world = load(&module());
    world.take_test_lock(LockKind::NoClicks, &[CommandClass::Interaction], None);
    let (events, _) = world.step(&[cmd(1, interact(door(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Rejected(RejectReason::InputLocked(
            LockKind::NoClicks
        )))
    );

    // A non-leader party member (the original moves the leader).
    let mut world = load(&module());
    world.set_test_party(creature(), vec![creature(), player()]);
    let (events, _) = world.step(&[cmd(1, interact(door(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Rejected(RejectReason::NotLeader))
    );
}

#[test]
fn rejected_interactions_change_nothing() {
    let mut m = module();
    m.set(
        "syn_d.utd",
        "LinkedToModule",
        Value::ResRef(ResRef::new("syn_other")),
    );
    m.set("syn_d.utd", "LinkedToFlags", Value::Byte(2));
    let base = load(&m);
    let mut plain = TestModule::new();
    plain.set("syn_p.utp", "Useable", Value::Byte(1));
    let no_dialogue = load(&plain);
    let cases: Vec<(RejectReason, World, CoreCommand)> = vec![
        (
            RejectReason::UnknownTarget,
            base.clone(),
            interact(ent(99), QueueMode::Replace),
        ),
        (
            RejectReason::CannotInteract(Unavailable::SelfTarget),
            base.clone(),
            interact(player(), QueueMode::Replace),
        ),
        (
            RejectReason::CannotInteract(Unavailable::NoAction),
            base.clone(),
            interact(ent(h::WAYPOINT), QueueMode::Replace),
        ),
        (
            RejectReason::CannotInteract(Unavailable::NotUseable),
            base.clone(),
            interact(plc2(), QueueMode::Append),
        ),
        (
            RejectReason::CannotInteract(Unavailable::TransitionNotBuilt),
            base.clone(),
            interact(door(), QueueMode::Replace),
        ),
        (
            RejectReason::CannotInteract(Unavailable::NoDialogue),
            no_dialogue,
            interact(creature(), QueueMode::Replace),
        ),
        (
            RejectReason::UnknownEntity,
            base.clone(),
            CoreCommand::Interact {
                actor: ent(98),
                target: plc(),
                queue: QueueMode::Replace,
            },
        ),
        (
            RejectReason::NotInParty,
            base.clone(),
            CoreCommand::Interact {
                actor: creature(),
                target: plc(),
                queue: QueueMode::Replace,
            },
        ),
    ];
    for (reason, world, command) in cases {
        let mut with = world.clone();
        let mut without = world;
        let (ev_with, snap_with) = with.step(&[cmd(1, command)]);
        let (ev_without, snap_without) = without.step(&[]);
        assert_eq!(
            outcome(&ev_with, 1),
            Some(CommandOutcome::Rejected(reason)),
            "{reason:?}"
        );
        assert_eq!(consequences(&ev_with), ev_without, "{reason:?}");
        assert_eq!(
            probe(&with, snap_with),
            probe(&without, snap_without),
            "{reason:?}"
        );
    }
}

#[test]
fn a_steer_cancels_the_approach() {
    let mut world = load(&module());
    let (first, _) = world.step(&[cmd(1, interact(creature(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    idle(&mut world, 5);
    let (events, _) = world.step(&[cmd(
        2,
        CoreCommand::Steer {
            actor: player(),
            heading: Facing(0),
            gait: Gait::Run,
        },
    )]);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Cancelled(CancelCause::Steer))
    );
    assert!(world.locomotion(player()).is_some_and(|l| l.is_steer()));
    let rest = idle(&mut world, 200);
    assert!(!rest.iter().any(|e| is_outcome_of(e, action)));
}

#[test]
fn clear_all_actions_and_a_move_intent_cancel_it() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.25),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![d("ClearAllActions", vec![])]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, creature(), 100);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Cancelled(CancelCause::ClearAllActions))
    );

    let mut world = load(&module());
    let (first, _) = world.step(&[cmd(1, interact(creature(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let (events, _) = world.step(&[cmd(
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(1_000, 1_000, 0),
        },
    )]);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Cancelled(CancelCause::MoveIntent))
    );
}

#[test]
fn replace_cancels_and_append_queues_behind() {
    let mut world = load(&module());
    let (e1, _) = world.step(&[cmd(1, interact(creature(), QueueMode::Replace))]);
    let first = queued_action(&e1, 1).expect("accepted");
    let (e2, _) = world.step(&[cmd(2, interact(plc(), QueueMode::Replace))]);
    let second = queued_action(&e2, 2).expect("accepted");
    assert_eq!(
        failure(&e2, first),
        Some(InteractionFailure::Cancelled(CancelCause::Replaced))
    );
    let (e3, _) = world.step(&[cmd(3, interact(door(), QueueMode::Append))]);
    let third = queued_action(&e3, 3).expect("accepted");
    assert!(third > second);
    let events = until_outcome(&mut world, third, 3_000);
    let order: Vec<ActionId> = events
        .iter()
        .chain(e3.iter())
        .filter_map(|e| match e {
            CoreEvent::InteractionCompleted { action, .. } => Some(*action),
            _ => None,
        })
        .collect();
    assert_eq!(order, vec![second, third], "{events:?}");
}

#[test]
fn a_conversation_started_meanwhile_cancels_a_players_interaction() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(dialogue_common::start_from_creature(dialogue_common::DLG)),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, door(), 200);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Cancelled(CancelCause::Conversation))
    );
}

#[test]
fn a_lock_taken_during_the_approach_does_not_end_it() {
    // ADR-0014 decision 4: a lock never cancels an approach under way.
    let mut world = load(&module());
    let (first, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    world.take_test_lock(
        LockKind::NoClicks,
        &[CommandClass::Movement, CommandClass::Interaction],
        None,
    );
    let events = until_outcome(&mut world, action, 2_000);
    assert!(completed(&events, action).is_some());
}

#[test]
fn in_range_acts_at_once_and_faces_the_target() {
    let mut m = module();
    // The placeable one metre north of the entry point.
    move_object(&mut m, "Placeable List", 0, 0.5, 1.5);
    let mut world = load(&m);
    let (events, snap) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    let (_, _, approach, _) = completed(&events, action).expect("acted in the same tick");
    assert_eq!(approach, 0);
    let me = snap
        .entities
        .iter()
        .find(|e| e.id == player())
        .expect("player");
    assert_eq!(me.facing, Facing(0), "facing +Y, toward the placeable");
}

#[test]
fn ranges_are_pinned() {
    assert_eq!(TALK_RANGE_MM, 4_000);
    assert_eq!(DOOR_RANGE_MM, 2_000);
    assert_eq!(PLACEABLE_RANGE_MM, 1_500);
    assert_eq!(
        cotoroid_core::interact::range_of(DefaultAction::OpenContainer),
        1_500
    );
}

#[test]
fn affordances_agree_with_interact_on_every_object() {
    let mut m = module();
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    for world in [load(&m), load(&TestModule::new())] {
        let list = world.affordances(player());
        assert!(
            list.windows(2)
                .all(|w| (w[0].distance_mm, w[0].target) <= (w[1].distance_mm, w[1].target))
        );
        let view = world.module_view().expect("module");
        for desc in &view.entities {
            let entry = list.iter().find(|a| a.target == desc.id);
            let listed = matches!(
                desc.kind,
                EntityKind::Creature | EntityKind::Door | EntityKind::Placeable
            );
            assert_eq!(entry.is_some(), listed, "{:?}", desc.kind);
            let mut probe_world = world.clone();
            let (events, _) = probe_world.step(&[cmd(1, interact(desc.id, QueueMode::Append))]);
            let got = outcome(&events, 1).expect("result");
            let expected = world.validate_interact(player(), desc.id);
            match (got, expected) {
                (CommandOutcome::Accepted { action }, Ok(_)) => assert!(action.is_some()),
                (CommandOutcome::Rejected(r), Err(e)) => assert_eq!(r, e),
                other => panic!("{:?}: {other:?}", desc.kind),
            }
            if let Some(entry) = entry {
                assert_eq!(entry.unavailable, expected.err(), "{:?}", desc.kind);
                assert_eq!(entry.action, world.default_action(player(), desc.id).ok());
                assert_eq!(entry.line_of_sight, world.line_of_sight(player(), desc.id));
            }
        }
        // The query is the same through `World::query`, and pure.
        let before = probe(&world, world.snapshot());
        let via = world.query(&[Query::Affordances { actor: player() }]);
        assert_eq!(via, vec![QueryResult::Affordances(list)]);
        assert_eq!(probe(&world, world.snapshot()), before);
        assert_eq!(
            world.query(&[Query::Affordances { actor: ent(99) }]),
            vec![QueryResult::Affordances(Vec::new())]
        );
    }
}

#[test]
fn script_routines_open_close_and_use() {
    let mut m = module();
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    m.script(
        "syn_load",
        vec![
            // The door opens itself, ignoring its lock (reone, KotOR.js).
            d(
                "AssignCommand",
                vec![
                    tag("SYN_DOOR"),
                    act(vec![d("ActionOpenDoor", vec![tag("SYN_DOOR")])]),
                ],
            ),
            // The creature walks over and uses the placeable.
            d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![d("ActionInteractObject", vec![tag("SYN_PLC")])]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    idle(&mut world, 3);
    assert!(world.interactable(door()).is_some_and(|i| i.open));
    assert_eq!(
        world.interactable(door()).and_then(|i| i.last_opened_by),
        Some(door())
    );
    let events = idle(&mut world, 1_500);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::InteractionCompleted { actor, target, effect: InteractEffect::Used, .. }
            if *actor == creature() && *target == plc()
    )));
    assert_eq!(
        world.interactable(plc()).and_then(|i| i.last_used_by),
        Some(creature())
    );
}

#[test]
fn a_placeable_far_from_a_door_opens_and_closes_it_where_it_stands() {
    let mut m = module();
    // Locked, as the keyless vault door a solved puzzle opens.
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    // Far off the walkmesh: the placeable could never walk to the door.
    move_object(&mut m, "Placeable List", 0, 30.0, 30.0);
    m.script(
        "syn_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_PLC"),
                act(vec![d("ActionOpenDoor", vec![tag("SYN_DOOR")])]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let events = idle(&mut world, 3);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::InteractionFailed { .. })),
        "no Unreachable failure"
    );
    assert!(world.interactable(door()).is_some_and(|i| i.open));
    assert_eq!(
        world.interactable(door()).and_then(|i| i.last_opened_by),
        Some(plc())
    );
    // And closes it the same way.
    let mut m2 = module();
    move_object(&mut m2, "Placeable List", 0, 30.0, 30.0);
    m2.script(
        "syn_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_PLC"),
                act(vec![
                    d("ActionOpenDoor", vec![tag("SYN_DOOR")]),
                    d("ActionCloseDoor", vec![tag("SYN_DOOR")]),
                ]),
            ],
        )],
    );
    m2.on_module_load("syn_load");
    let mut world = load(&m2);
    idle(&mut world, 5);
    assert!(world.interactable(door()).is_some_and(|i| !i.open));
    assert_eq!(
        world.interactable(door()).and_then(|i| i.last_closed_by),
        Some(plc())
    );
}

#[test]
fn get_is_open_and_door_action_possible() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![
            d(
                "SetGlobalNumber",
                vec![
                    s("syn_num"),
                    call("GetIsDoorActionPossible", vec![tag("SYN_DOOR"), E::I(0)]),
                ],
            ),
            d(
                "AssignCommand",
                vec![
                    tag("SYN_DOOR"),
                    act(vec![
                        d("ActionOpenDoor", vec![E::SelfObj]),
                        d("ActionCloseDoor", vec![E::SelfObj]),
                    ]),
                ],
            ),
        ],
    );
    m.script(
        "syn_closed",
        vec![d(
            "SetGlobalBoolean",
            vec![s("syn_flag"), call("GetIsOpen", vec![E::SelfObj])],
        )],
    );
    m.hook("syn_d.utd", "OnClosed", "syn_closed");
    m.on_module_load("syn_load");
    let mut world = load(&m);
    let events = idle(&mut world, 5);
    assert_eq!(num(&world, "syn_num"), Some(1), "open is possible");
    let opened = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::OpenStateChanged { .. }))
        .count();
    assert_eq!(opened, 2, "opened then closed");
    assert!(world.interactable(door()).is_some_and(|i| !i.open));
    assert_eq!(
        flag(&world, "syn_flag"),
        Some(false),
        "OnClosed saw it closed"
    );
    assert_eq!(
        world.interactable(door()).and_then(|i| i.last_closed_by),
        Some(door())
    );
}

#[test]
fn steer_stops_for_a_replace_interaction() {
    let mut world = load(&module());
    world.step(&[cmd(
        1,
        CoreCommand::Steer {
            actor: player(),
            heading: Facing(0),
            gait: Gait::Run,
        },
    )]);
    let (events, _) = world.step(&[cmd(2, interact(door(), QueueMode::Replace))]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::SteerStopped {
            reason: SteerStopReason::Interaction,
            ..
        }
    )));
}

#[test]
fn interaction_state_round_trips_through_serde() {
    let data = Interactable {
        conversation: Some("syn_dlg".into()),
        useable: true,
        open: true,
        last_used_by: Some(player()),
        ..Interactable::default()
    };
    let json = serde_json::to_string(&data).expect("json");
    assert_eq!(
        serde_json::from_str::<Interactable>(&json).expect("back"),
        data
    );
    let action = Action::Interact(InteractAction {
        target: door(),
        act: Act::Default,
        source: InteractSource::Player(CommandId(4)),
        first_step: Some(3),
        approach: Some(Position::new(1, 2, 3)),
        plans: 1,
        opening_until: None,
    });
    let json = serde_json::to_string(&action).expect("json");
    assert_eq!(serde_json::from_str::<Action>(&json).expect("back"), action);
}

#[test]
fn interaction_runs_are_deterministic() {
    let script = |w: &mut World| {
        let mut all = Vec::new();
        for (i, target) in [creature(), door(), plc()].into_iter().enumerate() {
            let id = u64::try_from(i).unwrap_or(0) + 1;
            all.extend(w.step(&[cmd(id, interact(target, QueueMode::Append))]).0);
        }
        all.extend(idle(w, 2_000));
        (all, w.snapshot())
    };
    let mut a = load(&module());
    let mut b = load(&module());
    assert_eq!(script(&mut a), script(&mut b));
}

#[test]
fn locks_on_placeables_i8() {
    // A locked container fails to open; a used placeable ignores its lock.
    let mut m = module();
    m.set("syn_p.utp", "Locked", Value::Byte(1));
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    m.hook("syn_p.utp", "OnFailToOpen", "syn_fail");
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(
        (act, effect),
        (DefaultAction::OpenContainer, InteractEffect::Locked)
    );
    assert_eq!(hooks, vec![ScriptHook::FailToOpen, ScriptHook::Used]);
    assert!(world.interactable(plc()).is_some_and(|i| !i.open));

    let mut m = module();
    m.set("syn_p.utp", "Locked", Value::Byte(1));
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!((act, effect), (DefaultAction::Use, InteractEffect::Used));
    assert_eq!(hooks, vec![ScriptHook::Used]);
}

/// A locked container's `OnUsed` runs and knows who clicked (a lock puzzle
/// starts its conversation from there), while the container stays shut.
#[test]
fn a_locked_container_runs_on_used_i8() {
    let mut m = module();
    m.set("syn_p.utp", "Locked", Value::Byte(1));
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(
        (act, effect),
        (DefaultAction::OpenContainer, InteractEffect::Locked)
    );
    assert_eq!(hooks, vec![ScriptHook::Used]);
    for _ in 0..5 {
        world.step(&[]);
    }
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert!(world.interactable(plc()).is_some_and(|i| !i.open));
    assert_eq!(world.interact_stats().containers_opened, 0);
}

/// A walkable island 1 m beyond the last room, not connected to it (a shop
/// counter's far side).
fn counter_island_wok() -> Vec<u8> {
    use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for [x, y] in [[13.0_f32, 0.0], [15.0, 0.0], [15.0, 4.0], [13.0, 4.0]] {
        m.vertices.push([x, y, 1.0]);
    }
    m.push_face([0, 1, 2], cotoroid_core::synthetic::WALKABLE_MATERIAL);
    m.push_face([0, 2, 3], cotoroid_core::synthetic::WALKABLE_MATERIAL);
    m.to_bytes().expect("wok")
}

/// A talker on walkable ground the player cannot walk to (a shopkeeper
/// behind a counter) is approached at the reachable point nearest to it, and
/// the talk starts from there when that point is within talk range.
#[test]
fn a_talker_across_an_unwalkable_gap_is_approached_at_the_nearest_reachable_point() {
    let mut m = module();
    m.file("syn_r2.wok", counter_island_wok());
    move_object(&mut m, "Creature List", 0, 14.0, 2.0);
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, creature(), 3_000);
    let done = completed(&events, action).expect("the talk is carried out");
    assert_eq!(done.0, DefaultAction::Talk);
    assert_eq!(done.1, InteractEffect::ConversationRequested);
    assert!(done.2 > 0, "the player walked");
    let here = position(&world, player());
    let there = position(&world, creature());
    assert!(ground(here, there) <= i128::from(TALK_RANGE_MM).pow(2));
    assert!(
        here.x_mm < 13_000,
        "the player stayed on its own side: {here:?}"
    );
}

/// When even the nearest reachable point is out of talk range the
/// talk still fails as unreachable, and the player does not walk.
#[test]
fn a_talker_far_beyond_the_reachable_ground_still_fails_unreachable() {
    let mut m = module();
    m.file("syn_r2.wok", counter_island_wok());
    move_object(&mut m, "Creature List", 0, 14.0, 2.0);
    // Room 2 is replaced by an island 8 m beyond: nothing reachable is near.
    let mut far =
        cotoroid_formats::walkmesh::Walkmesh::new(cotoroid_formats::walkmesh::WalkmeshKind::Area);
    for [x, y] in [[20.0_f32, 0.0], [22.0, 0.0], [22.0, 2.0], [20.0, 2.0]] {
        far.vertices.push([x, y, 1.0]);
    }
    far.push_face([0, 1, 2], cotoroid_core::synthetic::WALKABLE_MATERIAL);
    far.push_face([0, 2, 3], cotoroid_core::synthetic::WALKABLE_MATERIAL);
    m.file("syn_r2.wok", far.to_bytes().expect("wok"));
    move_object(&mut m, "Creature List", 0, 21.0, 1.0);
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, creature(), 100);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Unreachable)
    );
}

/// A walkable island half a metre beyond room 1 (which ends at `x = 10`), not
/// connected to it (a crystal formation in a cave).
fn near_island_wok() -> Vec<u8> {
    use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for [x, y] in [[10.5_f32, 0.0], [12.5, 0.0], [12.5, 4.0], [10.5, 4.0]] {
        m.vertices.push([x, y, 1.0]);
    }
    m.push_face([0, 1, 2], cotoroid_core::synthetic::WALKABLE_MATERIAL);
    m.push_face([0, 2, 3], cotoroid_core::synthetic::WALKABLE_MATERIAL);
    m.to_bytes().expect("wok")
}

/// A placeable that stands on its own island of the walkmesh (the
/// crystal formations of a cave) is used from the reachable point nearest to
/// it when that point is within use range.
#[test]
fn a_placeable_on_an_unwalkable_island_is_used_from_the_nearest_reachable_point() {
    let mut m = module();
    m.file("syn_r2.wok", near_island_wok());
    move_object(&mut m, "Placeable List", 0, 10.9, 2.0);
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 3_000);
    let done = completed(&events, action)
        .unwrap_or_else(|| panic!("the use is carried out: {:?}", failure(&events, action)));
    assert_eq!(done.0, DefaultAction::Use);
    assert!(done.2 > 0, "the player walked");
    let here = position(&world, player());
    assert!(
        here.x_mm < 10_000,
        "the player stayed on its own side: {here:?}"
    );
}

/// When the nearest reachable point is beyond use range, the use
/// still fails as unreachable.
#[test]
fn a_placeable_beyond_use_range_of_the_reachable_ground_still_fails_unreachable() {
    let mut m = module();
    m.file("syn_r2.wok", near_island_wok());
    move_object(&mut m, "Placeable List", 0, 12.2, 2.0);
    let mut world = load(&m);
    let (action, events) = run_interaction(&mut world, plc(), 3_000);
    assert_eq!(
        failure(&events, action),
        Some(InteractionFailure::Unreachable)
    );
}

/// A placeable's `AnimationState`: 0 and 2 are the ordinary state and
/// are not kept; 1 starts open; 3, 4 and 5 are kept for the pose; any other
/// value is kept as it is.
#[test]
fn counters_at_zero_add_nothing_to_an_older_saves_bytes() {
    let text = serde_json::to_string(&cotoroid_core::interact::InteractStats::default())
        .expect("counters encode");
    assert!(!text.contains("placeable_states"), "{text}");
}

#[test]
fn the_rebuildable_template_reading_leaves_the_animation_state_out() {
    use cotoroid_core::interact::{read_interactable, read_placed_interactable};
    use cotoroid_formats::gff::{Field, Struct};
    let mut template = Struct::new(0);
    template
        .fields
        .push(Field::new("AnimationState", Value::Byte(1)));
    let instance = Struct::new(0);
    // Saves made before the state was read hold templates without it.
    let rebuilt =
        read_interactable(EntityKind::Placeable, Some(&template), &instance).expect("placeable");
    assert_eq!((rebuilt.animation_state, rebuilt.open), (0, false));
    let placed = read_placed_interactable(EntityKind::Placeable, Some(&template), &instance)
        .expect("placeable");
    assert_eq!((placed.animation_state, placed.open), (1, true));
}

#[test]
fn a_placeable_keeps_its_animation_state() {
    for (state, kept, open) in [
        (None, 0, false),
        (Some(0), 0, false),
        (Some(2), 0, false),
        (Some(1), 1, true),
        (Some(3), 3, false),
        (Some(4), 4, false),
        (Some(5), 5, false),
        (Some(9), 9, false),
    ] {
        let mut m = module();
        if let Some(state) = state {
            m.set("syn_p.utp", "AnimationState", Value::Byte(state));
        }
        let world = load(&m);
        assert_eq!(world.placeable_animation_state(plc()), kept, "{state:?}");
        assert_eq!(
            world.interactable(plc()).map(|i| i.open),
            Some(open),
            "{state:?}"
        );
        let counted = world.interact_stats().placeable_states.get(&kept);
        assert_eq!(counted.copied(), (kept != 0).then_some(1), "{state:?}");
    }
    // A door has no such state.
    let mut m = module();
    m.set("syn_p.utp", "AnimationState", Value::Byte(4));
    let world = load(&m);
    assert_eq!(world.placeable_animation_state(door()), 0);
}

/// `Static` defaults to "not `Useable`", forces `Plot`, and
/// an `Open` placeable starts open whatever its `AnimationState`.
#[test]
fn a_static_placeable_is_plot_and_open_overrides_the_animation_state() {
    use cotoroid_core::interact::{placeable_is_static, read_placed_interactable};
    use cotoroid_formats::gff::{Field, Struct};
    let with = |fields: &[(&str, u8)]| {
        let mut s = Struct::new(0);
        for (label, v) in fields {
            s.fields.push(Field::new(*label, Value::Byte(*v)));
        }
        s
    };
    // The "absent Static is not Useable" default is held (off): an absent
    // field is not static; an explicit field wins.
    assert!(!placeable_is_static(None, &with(&[])));
    assert!(!placeable_is_static(None, &with(&[("Useable", 0)])));
    assert!(!placeable_is_static(None, &with(&[("Useable", 1)])));
    assert!(!placeable_is_static(None, &with(&[("Static", 0)])));
    assert!(placeable_is_static(
        None,
        &with(&[("Static", 1), ("Useable", 1)])
    ));
    // A template's Static is read when the instance has none.
    assert!(placeable_is_static(
        Some(&with(&[("Static", 1)])),
        &with(&[("Useable", 1)])
    ));
    // Open beats AnimationState (3 is the destroyed pose).
    let open = read_placed_interactable(
        EntityKind::Placeable,
        None,
        &with(&[("Open", 1), ("AnimationState", 3), ("Useable", 1)]),
    )
    .expect("placeable");
    assert_eq!((open.animation_state, open.open), (0, true));
    let closed = read_placed_interactable(
        EntityKind::Placeable,
        None,
        &with(&[("Open", 0), ("AnimationState", 3), ("Useable", 1)]),
    )
    .expect("placeable");
    assert_eq!((closed.animation_state, closed.open), (3, false));
}

/// A static placeable's script state is plot (`GetPlotFlag`), a useable one's
/// is not.
#[test]
fn static_forces_the_plot_flag_of_a_placeable() {
    for (static_flag, plot_flag, expect) in
        [(1u8, 0u8, true), (0, 0, false), (0, 1, true), (1, 1, true)]
    {
        let mut m = module();
        m.set("syn_p.utp", "Static", Value::Byte(static_flag));
        m.set("syn_p.utp", "Useable", Value::Byte(1));
        m.set("syn_p.utp", "Plot", Value::Byte(plot_flag));
        let world = load(&m);
        let plot = world
            .scripts()
            .and_then(|s| s.objects.get(&plc()))
            .map(|o| o.plot);
        assert_eq!(plot, Some(expect), "{static_flag} {plot_flag}");
    }
}

/// A placeable's `OnUsed` that plays activate (200) leaves it activated, and
/// one that plays deactivate (201) leaves it deactivated: it rests in that
/// clip afterwards (the hologram pedestals of the Taris apartments start
/// deactivated and are lit this way). A save keeps the state.
#[test]
fn activate_and_deactivate_leave_a_placeable_in_that_state() {
    for (start, animation, want) in [(5u8, 200, 4u8), (4, 201, 5), (0, 200, 4)] {
        let mut m = module();
        m.set("syn_p.utp", "AnimationState", Value::Byte(start));
        m.script(
            "syn_used",
            vec![d(
                "ActionPlayAnimation",
                vec![E::I(animation), E::F(1.0), E::F(0.0)],
            )],
        );
        let mut world = load(&m);
        assert_eq!(world.placeable_animation_state(plc()), start);
        let (events, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
        let action = queued_action(&events, 1).expect("accepted");
        until_outcome(&mut world, action, 2_000);
        idle(&mut world, 120);
        assert_eq!(
            world.placeable_animation_state(plc()),
            want,
            "start {start}, animation {animation}"
        );
        let saved =
            serde_json::to_value(world.interactable(plc()).expect("placeable")).expect("serialise");
        assert_eq!(saved["animation_state"], u64::from(want));
    }
    // Another animation leaves the state as it was (below).
    another_animation_leaves_the_state();
}

/// The clips a placeable switching on or off plays: the
/// switching clip (`off2on`, `on2off`) when the model has it and the
/// placeable is not yet in that state, else the resting clip (`on`, `off`).
/// The star map cutscenes wait the length of `off2on` after activating.
#[test]
fn activate_and_deactivate_play_the_switching_clip_when_the_model_has_it() {
    let both = &["on", "off", "off2on", "on2off"][..];
    let rest_only = &["on", "off"][..];
    for (clips, start, animation, want) in [
        (both, 0u8, 200, "off2on"),
        (both, 5, 200, "off2on"),
        (both, 4, 200, "on"),
        (both, 0, 201, "on2off"),
        (both, 4, 201, "on2off"),
        (both, 5, 201, "off"),
        (rest_only, 0, 200, "on"),
        (rest_only, 4, 201, "off"),
    ] {
        let mut m = module();
        m.set("syn_p.utp", "AnimationState", Value::Byte(start));
        m.script(
            "syn_used",
            vec![d(
                "ActionPlayAnimation",
                vec![E::I(animation), E::F(1.0), E::F(0.0)],
            )],
        );
        let mut world = load(&m);
        assert!(world.test_set_model_clips(plc(), clips));
        let (events, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
        let action = queued_action(&events, 1).expect("accepted");
        let mut all = until_outcome(&mut world, action, 2_000);
        all.extend(idle(&mut world, 120));
        let played: Vec<&str> = all
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AnimationStarted {
                    entity, animation, ..
                } if *entity == plc() => Some(animation.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            played,
            [want],
            "clips {clips:?}, start {start}, animation {animation}"
        );
        let rest = if animation == 200 { 4 } else { 5 };
        assert_eq!(world.placeable_animation_state(plc()), rest);
    }
}

/// A script opening or closing a placeable plays
/// `close2open` or `open2close` when the model has it and the placeable is
/// not already shown so, then rests in the open pose (`AnimationState` 1) or
/// the closed one (2). The open flag is not changed.
#[test]
fn scripted_open_and_close_play_the_transition_and_keep_the_pose() {
    let both = &["open", "close", "close2open", "open2close"][..];
    let rest_only = &["open", "close"][..];
    for (clips, start, animation, want, rest) in [
        (both, 0u8, 202, "close2open", 1u8),
        (both, 1, 202, "open", 1),
        (both, 1, 203, "open2close", 2),
        (both, 0, 203, "close", 2),
        (both, 2, 202, "close2open", 1),
        (both, 2, 203, "close", 2),
        (both, 4, 202, "close2open", 1),
        (rest_only, 0, 202, "open", 1),
        (rest_only, 1, 203, "close", 2),
    ] {
        let mut m = module();
        m.script(
            "syn_used",
            vec![d(
                "ActionPlayAnimation",
                vec![E::I(animation), E::F(1.0), E::F(0.0)],
            )],
        );
        let mut world = load(&m);
        world.test_set_animation_state(plc(), start);
        assert!(world.test_set_model_clips(plc(), clips));
        let (events, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
        let action = queued_action(&events, 1).expect("accepted");
        let mut all = until_outcome(&mut world, action, 2_000);
        all.extend(idle(&mut world, 120));
        let played: Vec<&str> = all
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AnimationStarted {
                    entity, animation, ..
                } if *entity == plc() => Some(animation.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            played,
            [want],
            "clips {clips:?}, start {start}, animation {animation}"
        );
        assert_eq!(world.placeable_animation_state(plc()), rest);
        assert_eq!(world.interactable(plc()).map(|i| i.open), Some(false));
    }
    // A placeable whose open flag is set (it starts open) still shows a
    // scripted close: `open2close`, then the closed pose. (Using an open
    // placeable closes it, so the script runs from its heartbeat.)
    let mut m = module();
    m.set("syn_p.utp", "AnimationState", Value::Byte(1));
    m.script(
        "syn_hb",
        vec![d(
            "ActionPlayAnimation",
            vec![E::I(203), E::F(1.0), E::F(0.0)],
        )],
    );
    m.hook("syn_p.utp", "OnHeartbeat", "syn_hb");
    let mut world = load(&m);
    assert!(world.test_set_model_clips(plc(), both));
    let all = idle(&mut world, 600);
    assert!(all.iter().any(
        |e| matches!(e, CoreEvent::AnimationStarted { entity, animation, .. }
        if *entity == plc() && animation == "open2close")
    ));
    assert_eq!(world.placeable_animation_state(plc()), 2);
    assert_eq!(world.interactable(plc()).map(|i| i.open), Some(true));
}

/// A container a script closed (the closed pose) that the player then opens
/// shows open again: the open supersedes the pose.
#[test]
fn opening_a_script_closed_container_clears_the_closed_pose() {
    let mut m = module();
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut world = load(&m);
    world.test_set_animation_state(plc(), 2);
    let (events, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    until_outcome(&mut world, action, 2_000);
    assert_eq!(world.interactable(plc()).map(|i| i.open), Some(true));
    assert_eq!(world.placeable_animation_state(plc()), 0);
}

fn another_animation_leaves_the_state() {
    let mut m = module();
    m.set("syn_p.utp", "AnimationState", Value::Byte(5));
    m.script(
        "syn_used",
        vec![d(
            "ActionPlayAnimation",
            vec![E::I(204), E::F(1.0), E::F(0.0)],
        )],
    );
    let mut world = load(&m);
    let (events, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    until_outcome(&mut world, action, 2_000);
    idle(&mut world, 120);
    assert_eq!(world.placeable_animation_state(plc()), 5);
}

/// A creature held by a state effect offers no conversation while the
/// effect lasts, and talks again when it ends (provisional): the
/// party frozen in a cut-scene stasis is not there to chat. The paralysis
/// is temporary, one second.
#[test]
fn a_held_creature_cannot_be_talked_to_until_the_effect_ends() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(1),
                call("EffectCutSceneParalyze", vec![]),
                tag("SYN_CREATURE"),
                E::F(1.0),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m);
    world.step(&[]);
    assert!(world.is_debilitated(creature()));
    assert_eq!(
        world.default_action(player(), creature()),
        Err(RejectReason::CannotInteract(Unavailable::Held))
    );
    let mut probe = world.clone();
    let (events, _) = probe.step(&[cmd(1, interact(creature(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Rejected(RejectReason::CannotInteract(
            Unavailable::Held
        )))
    );
    for _ in 0..120 {
        world.step(&[]);
    }
    assert!(!world.is_debilitated(creature()));
    assert_eq!(
        world.default_action(player(), creature()),
        Ok(DefaultAction::Talk)
    );
}

fn completed_tick(events: &[CoreEvent]) -> Option<u64> {
    events.iter().find_map(|e| match e {
        CoreEvent::InteractionCompleted { tick, .. } => Some(tick.0),
        _ => None,
    })
}

fn open_events(events: &[CoreEvent]) -> Vec<(u64, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::OpenStateChanged {
                tick, entity, open, ..
            } if *entity == plc() => Some((tick.0, *open)),
            _ => None,
        })
        .collect()
}

/// A container whose model has an opening clip is asked to open first and
/// the use (contents, `OnOpen`, `OnUsed`) takes effect when the clip's length
/// has passed; a container without the clip is used at once.
#[test]
fn a_container_with_an_opening_clip_is_used_after_the_clip() {
    let mut m = module();
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut plain = load(&m);
    let (action, events) = run_interaction(&mut plain, plc(), 2_000);
    let at_once = completed_tick(&events).expect("acted");
    assert_eq!(open_events(&events), vec![(at_once, true)]);
    assert!(completed(&events, action).is_some());

    let mut world = load(&m);
    assert!(world.test_set_model_clips(plc(), &["close2open", "open"]));
    let (action, events) = run_interaction(&mut world, plc(), 2_000);
    let opened = open_events(&events);
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(opened[0].1);
    assert_eq!(
        opened[0].0, at_once,
        "the opening is asked for when the user is in reach"
    );
    // The clip is one second (60 ticks) long.
    let acted = completed_tick(&events).expect("acted");
    assert_eq!(acted, at_once + 60);
    let (act, effect, _, hooks) = completed(&events, action).expect("acted");
    assert_eq!(
        (act, effect),
        (
            DefaultAction::OpenContainer,
            InteractEffect::ContainerOpened
        )
    );
    assert_eq!(hooks, vec![ScriptHook::Used]);
    assert_eq!(world.interact_stats().containers_opened, 1);
}

/// A container that is already open is used at once, with no stage.
#[test]
fn an_open_container_is_used_without_an_opening_stage() {
    let mut m = module();
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut plain = load(&m);
    plain.test_set_open(plc(), true);
    let (_, events) = run_interaction(&mut plain, plc(), 2_000);
    let at_once = completed_tick(&events).expect("acted");

    let mut world = load(&m);
    assert!(world.test_set_model_clips(plc(), &["close2open"]));
    world.test_set_open(plc(), true);
    let (_, events) = run_interaction(&mut world, plc(), 2_000);
    assert_eq!(completed_tick(&events), Some(at_once));
    assert!(open_events(&events).is_empty());
}

/// Cancelling the use while the opening stage is held ends the stage and
/// closes the container again.
#[test]
fn cancelling_a_use_during_the_opening_stage_closes_the_container() {
    let mut m = module();
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut world = load(&m);
    assert!(world.test_set_model_clips(plc(), &["close2open"]));
    let (first, _) = world.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let mut events = first;
    for _ in 0..2_000 {
        if open_events(&events).iter().any(|(_, open)| *open) {
            break;
        }
        events.extend(world.step(&[]).0);
    }
    assert!(open_events(&events).iter().any(|(_, open)| *open));
    assert_eq!(world.interactable(plc()).map(|i| i.open), Some(true));
    let (cancel, _) = world.step(&[cmd(
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(1_000, 1_000, 0),
        },
    )]);
    assert_eq!(
        failure(&cancel, action),
        Some(InteractionFailure::Cancelled(CancelCause::MoveIntent))
    );
    assert_eq!(world.interactable(plc()).map(|i| i.open), Some(false));
    let closes: Vec<bool> = open_events(&cancel)
        .into_iter()
        .map(|(_, open)| open)
        .collect();
    assert_eq!(closes, vec![false]);
    // Nothing is used afterwards.
    let rest = idle(&mut world, 200);
    assert!(completed_tick(&rest).is_none());
    assert_eq!(world.interact_stats().containers_opened, 0);
}
