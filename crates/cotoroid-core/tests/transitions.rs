// SPDX-License-Identifier: GPL-3.0-or-later

//! Module transitions (ADR-0023, `specs/transitions.md`) on two synthetic
//! modules: a door, a trigger and `StartNewModule` leave one for the other,
//! going back restores the module left, the load events fire in order for
//! the player who entered, and a missing module or waypoint is refused with
//! a reason. Tests that pin a provisional choice say so.

use crate::control_common;
use crate::interact_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, DefaultAction, DialogueEndReason, EntityKind,
    InteractEffect, LockKind, Position, PresentationChange, QueueMode, RejectReason, ScriptHook,
    TransitionRefusal, TransitionSource, Unavailable,
};

use interact_common::{cmd, door, interact, queued_action, until_outcome};
use scripts_common::{E, TestModule, act, call, d, s, tag};
use transition_common::*;

/// Runs `Interact` on the door and steps until the module changes (at most
/// `limit` ticks); returns every event.
fn through_the_door(world: &mut World, limit: u64) -> Vec<CoreEvent> {
    let (mut events, _) = world.step(&[cmd(1, interact(door(), QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    events.extend(until_outcome(world, action, limit));
    events
}

fn go(module: &str, waypoint: &str) -> Vec<scripts_common::St> {
    vec![d("StartNewModule", vec![s(module), s(waypoint)])]
}

// ---- the three sources ------------------------------------------------------

/// A `Static` door that leads to another module is an exit all the same; one
/// that leads nowhere offers nothing (ADR-0020 amendment 7).
#[test]
fn a_static_door_that_leads_to_a_module_is_an_exit_adr0020_a7() {
    let mut a = module_a();
    let b = module_b();
    a.set("syn_d.utd", "Static", Value::Byte(1));
    assert_eq!(
        world(&a, &b).default_action(player(), door()),
        Err(RejectReason::CannotInteract(Unavailable::NotUseable))
    );
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    let mut w = world(&a, &b);
    let events = through_the_door(&mut w, 900);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
    );
    // Locked, it holds until something unlocks it.
    a.set("syn_d.utd", "Locked", Value::Byte(1));
    let mut w = world(&a, &b);
    let events = through_the_door(&mut w, 900);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::InteractionCompleted {
            effect: InteractEffect::Locked,
            ..
        }
    )));
}

#[test]
fn a_door_leaves_for_the_linked_module_and_arrives_at_its_waypoint() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    let mut w = world(&a, &b);
    assert_eq!(
        w.default_action(player(), door()),
        Ok(DefaultAction::Transition)
    );
    let affordance = w
        .affordances(player())
        .into_iter()
        .find(|x| x.target == door())
        .expect("the door is listed");
    assert_eq!(affordance.action, Some(DefaultAction::Transition));
    assert_eq!(affordance.unavailable, None);

    let events = through_the_door(&mut w, 900);
    let completed = events.iter().find_map(|e| match e {
        CoreEvent::InteractionCompleted { act, effect, .. } => Some((*act, *effect)),
        _ => None,
    });
    assert_eq!(
        completed,
        Some((
            DefaultAction::Transition,
            InteractEffect::TransitionRequested
        ))
    );
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(
        change(moved[0]),
        (
            MOD_A.to_owned(),
            MOD_B.to_owned(),
            TransitionSource::Door,
            false,
            "wp_b_in".to_owned()
        )
    );
    // The event is last in its tick, and the world is module B's.
    assert!(matches!(
        events.last(),
        Some(CoreEvent::ModuleChanged { .. })
    ));
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.kept_modules(), vec![MOD_A]);
    let (at, facing) = player_at(&w);
    assert_eq!((at.x_mm, at.y_mm), (8_000, 1_000));
    assert_eq!(at.z_mm, 500, "snapped to the ramp");
    assert_eq!(facing.0, 0);
    // The snapshot a frontend gets is B's: its twelve entities.
    assert_eq!(w.snapshot().entities.len(), 12);
    assert_eq!(w.module_view().expect("view").entities[0].id, player());
}

/// The player walks to `(7, 3.5)` m: round the wall at `y = 3`, through the
/// synthetic door's doorway (its plane `x = 6`, its width `y` -0.5..4.5).
/// Steps at most `limit` ticks, until the module changes.
fn walk_past_the_door(w: &mut World, limit: u64) -> Vec<CoreEvent> {
    let (mut events, _) = w.step(&[cmd(1, control_common::move_intent(player(), 7_000, 3_500))]);
    for _ in 0..limit {
        let (e, _) = w.step(&[]);
        let moved = e
            .iter()
            .any(|x| matches!(x, CoreEvent::ModuleChanged { .. }));
        events.extend(e);
        if moved {
            break;
        }
    }
    events
}

#[test]
fn walking_through_an_open_transition_door_leaves_by_it() {
    // ADR-0023 amendment 7: KotOR.js leaves when the leader crosses an open
    // door that leads to a module, with no click.
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    let mut w = world(&a, &b);
    w.test_set_open(door(), true);
    let events = walk_past_the_door(&mut w, 900);
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{:?}", w.placement(player()));
    assert_eq!(
        change(moved[0]),
        (
            MOD_A.to_owned(),
            MOD_B.to_owned(),
            TransitionSource::Door,
            false,
            "wp_b_in".to_owned()
        )
    );
    assert_eq!(w.transition_stats().doorways_walked, 1);
}

#[test]
fn walking_at_a_closed_transition_door_or_through_an_open_plain_one_stays() {
    // Closed: the door is left by using it, as before.
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    let mut w = world(&a, &b);
    assert!(changes(&walk_past_the_door(&mut w, 900)).is_empty());
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.transition_stats().doorways_walked, 0);

    // Open, but its link has flags 0 (not a transition, amendment 1).
    let mut a = module_a();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 0);
    let mut w = world(&a, &b);
    w.test_set_open(door(), true);
    assert!(changes(&walk_past_the_door(&mut w, 900)).is_empty());
    let (at, _) = player_at(&w);
    assert!(at.x_mm > 6_000, "the player did walk through: {at:?}");
    assert_eq!(w.transition_stats().doorways_walked, 0);
}

#[test]
fn a_door_names_where_it_leads_from_its_transition_destination() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    set_git_field(
        &mut a,
        "Door List",
        0,
        "TransitionDestin",
        Value::LocString(cotoroid_formats::gff::LocString {
            strref: None,
            substrings: vec![cotoroid_formats::gff::LocSubstring {
                id: 0,
                text: " Somewhere Else ".to_owned(),
            }],
        }),
    );
    // A link that does not leave (flags 0) names nothing, whatever the field says.
    let mut stays = a.clone();
    link(&mut stays, "Door List", 0, MOD_B, WP_B_IN, 0);
    assert_eq!(world(&stays, &b).door_destination(door()), None);
    // The door is closed here: the name does not wait for it to open
    // (ADR-0023 amendment 9).
    let mut w = world(&a, &b);
    assert_eq!(
        w.door_destination(door()).as_deref(),
        Some("Somewhere Else")
    );
    w.test_set_open(door(), true);
    assert_eq!(
        w.door_destination(door()).as_deref(),
        Some("Somewhere Else")
    );
    // Without one (the synthetic door's own), nothing.
    let plain = world(&module_a(), &b);
    assert_eq!(plain.door_destination(door()), None);
}

#[test]
fn a_trigger_that_leads_away_is_named_when_the_leader_is_near_it() {
    // ADR-0023 amendment 10. The synthetic trigger spans x 4.5..5.5, y 1..2.
    let named = |flags: u8| {
        let mut a = module_a();
        link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, flags);
        set_git_field(
            &mut a,
            "TriggerList",
            0,
            "TransitionDestin",
            Value::LocString(cotoroid_formats::gff::LocString {
                strref: None,
                substrings: vec![cotoroid_formats::gff::LocSubstring {
                    id: 0,
                    text: "Over There".to_owned(),
                }],
            }),
        );
        world(&a, &module_b())
    };
    let w = named(2);
    let (at, _) = player_at(&w);
    // The ground distance from the player to that rectangle.
    let gap = |v: i64, low: i64, high: i64| (low - v).max(v - high).max(0);
    let (dx, dy) = (gap(at.x_mm, 4_500, 5_500), gap(at.y_mm, 1_000, 2_000));
    let expected = (dx * dx + dy * dy).isqrt();
    assert!(
        expected > 0,
        "the player starts outside the trigger: {at:?}"
    );
    let (_, distance, name) = w.trigger_exit_near(expected + 1).expect("in reach");
    assert_eq!(name, "Over There");
    assert!((distance - expected).abs() <= 1, "{distance} vs {expected}");
    // Out of reach: nothing.
    assert_eq!(w.trigger_exit_near(expected - 2), None);
    // A link that does not leave (flags 0) names nothing.
    assert_eq!(named(0).trigger_exit_near(1_000_000), None);
    // Without a name, nothing.
    let mut a = module_a();
    link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, 2);
    assert_eq!(world(&a, &module_b()).trigger_exit_near(1_000_000), None);
}

#[test]
fn a_locked_transition_door_fails_to_open_and_stays() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 2);
    a.set("syn_d.utd", "Locked", Value::Byte(1));
    a.script(
        "fail",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    a.hook("syn_d.utd", "OnFailToOpen", "fail");
    let mut w = world(&a, &b);
    let events = through_the_door(&mut w, 900);
    assert!(changes(&events).is_empty());
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::InteractionCompleted {
            effect: InteractEffect::Locked,
            ..
        }
    )));
    run(&mut w, 2);
    assert_eq!(num(&w, "syn_num"), Some(7));
    assert_eq!(w.module_name(), Some(MOD_A));
}

#[test]
fn without_a_module_source_the_door_is_refused_as_before() {
    let mut a = module_a();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 2);
    let w = a.load(ScriptMode::Strict).world;
    assert_eq!(
        w.default_action(player(), door()),
        Err(RejectReason::CannotInteract(
            Unavailable::TransitionNotBuilt
        ))
    );
}

#[test]
fn a_trigger_leaves_when_the_leader_enters_it_and_does_not_run_its_on_enter() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, 2);
    a.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    a.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    let mut w = world(&a, &b);
    let (mut events, _) = w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(5_000, 1_500, 0),
        },
    )]);
    for _ in 0..1_500 {
        if !changes(&events).is_empty() {
            break;
        }
        events.extend(w.step(&[]).0);
    }
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "the player reached the trigger");
    let (_, module, source, reentered, _) = change(moved[0]);
    assert_eq!(
        (module.as_str(), source, reentered),
        (MOD_B, TransitionSource::Trigger, false)
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::TriggerEntered { .. }))
    );
    assert_eq!(runs_of(&events, "trig_enter"), 0);
    run(&mut w, 3);
    assert_ne!(
        num(&w, "syn_num"),
        Some(5),
        "OnEnter did not run later either"
    );
}

#[test]
fn a_creature_entering_a_transition_trigger_does_not_change_module() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, 2);
    // The creature jumps onto the waypoint inside the trigger; the leader
    // stays where it is.
    a.script(
        "walk_in",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d("ActionJumpToObject", vec![tag(WP_A_IN_TRIGGER)])]),
            ],
        )],
    );
    a.on_module_load("walk_in");
    let mut w = world(&a, &b);
    let events = run(&mut w, 20);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::TriggerEntered { entity, .. } if *entity == interact_common::creature()
        )),
        "the creature entered the trigger: {events:?}"
    );
    assert!(changes(&events).is_empty());
    assert_eq!(w.module_name(), Some(MOD_A));
}

#[test]
fn start_new_module_from_a_script_changes_module_at_the_end_of_its_tick() {
    let mut a = module_a();
    let b = module_b();
    a.script("go_b", go(MOD_B, "WP_B_IN"));
    a.on_module_load("go_b");
    let mut w = world(&a, &b);
    let (events, snapshot) = w.step(&[]);
    assert_eq!(runs_of(&events, "go_b"), 1);
    let moved = changes(&events);
    assert_eq!(moved.len(), 1);
    assert_eq!(
        change(moved[0]),
        (
            MOD_A.to_owned(),
            MOD_B.to_owned(),
            TransitionSource::Script,
            false,
            "wp_b_in".to_owned()
        )
    );
    assert!(matches!(
        events.last(),
        Some(CoreEvent::ModuleChanged { .. })
    ));
    assert_eq!(snapshot.entities.len(), 12);
    assert_eq!(snapshot.tick.0, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.tick().0, 1, "the clock is the world's, not the module's");
    let (at, _) = player_at(&w);
    assert_eq!((at.x_mm, at.y_mm), (8_000, 1_000));
    // Further arguments are accepted and ignored.
    let stats = w.transition_stats();
    assert_eq!(stats.requested.get("script"), Some(&1));
    assert_eq!(stats.first_entries, 1);
}

#[test]
fn start_new_module_plays_its_movie_names_in_order_as_presentation_events_and_still_transitions() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "go_b",
        vec![d(
            "StartNewModule",
            vec![
                s(MOD_B),
                s("WP_B_IN"),
                s("Movie_One"),
                s(""),
                s("movie_two"),
            ],
        )],
    );
    a.on_module_load("go_b");
    let mut w = world(&a, &b);
    let (events, _) = w.step(&[]);
    let movies: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation {
                change: PresentationChange::Movie { name },
                ..
            } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(movies, ["movie_one", "movie_two"]);
    assert_eq!(changes(&events).len(), 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    let first_movie = events
        .iter()
        .position(|e| {
            matches!(
                e,
                CoreEvent::Presentation {
                    change: PresentationChange::Movie { .. },
                    ..
                }
            )
        })
        .expect("a movie");
    let moved = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
        .expect("the change");
    assert!(
        first_movie < moved,
        "the movies come before the module change"
    );
}

#[test]
fn start_new_module_without_a_waypoint_arrives_at_the_entry_point() {
    let mut a = module_a();
    let mut b = module_b();
    b.set("module.ifo", "Mod_Entry_X", Value::Float(2.5));
    a.script("go_b", go(MOD_B, ""));
    a.on_module_load("go_b");
    let mut w = world(&a, &b);
    let (events, _) = w.step(&[]);
    assert_eq!(change(changes(&events)[0]).4, "");
    let (at, facing) = player_at(&w);
    assert_eq!((at.x_mm, at.y_mm), (2_500, 500));
    assert_eq!(facing.0, 0);
    assert_eq!(w.transition_stats().arrived_at_entry, 1);
}

#[test]
fn get_module_file_name_and_get_transition_target() {
    let mut a = module_a();
    let b = module_b();
    // The door links inside the module: no transition, a target.
    link(&mut a, "Door List", 0, "", WP_A_IN_TRIGGER, 0);
    a.script(
        "probe",
        vec![
            d(
                "SetGlobalString",
                vec![s("SYN_Text"), call("GetModuleFileName", vec![])],
            ),
            d(
                "SetGlobalBoolean",
                vec![
                    s("syn_flag"),
                    call(
                        "GetIsObjectValid",
                        vec![call("GetTransitionTarget", vec![tag("SYN_DOOR")])],
                    ),
                ],
            ),
            d(
                "SetGlobalNumber",
                vec![
                    s("syn_num"),
                    call(
                        "GetStringLength",
                        vec![call(
                            "GetTag",
                            vec![call("GetTransitionTarget", vec![tag("SYN_DOOR")])],
                        )],
                    ),
                ],
            ),
        ],
    );
    a.on_module_load("probe");
    let mut w = world(&a, &b);
    run(&mut w, 2);
    let text = w
        .scripts()
        .and_then(|s| s.globals.strings.get("syn_text"))
        .map(|t| t.as_bytes().to_vec());
    assert_eq!(text.as_deref(), Some(MOD_A.as_bytes()));
    assert_eq!(flag(&w, "syn_flag"), Some(true));
    assert_eq!(num(&w, "syn_num"), Some(9), "the target is the waypoint");
    // A link to another module has no target in this one.
    let mut a2 = module_a();
    link(&mut a2, "Door List", 0, MOD_B, WP_B_IN, 2);
    a2.script(
        "probe2",
        vec![d(
            "SetGlobalBoolean",
            vec![
                s("syn_flag"),
                call(
                    "GetIsObjectValid",
                    vec![call("GetTransitionTarget", vec![tag("SYN_DOOR")])],
                ),
            ],
        )],
    );
    a2.on_module_load("probe2");
    let mut w2 = world(&a2, &b);
    run(&mut w2, 2);
    assert_eq!(flag(&w2, "syn_flag"), Some(false));
}

// ---- the arrival -------------------------------------------------------------

#[test]
fn the_load_events_fire_in_order_for_the_player_who_entered() {
    let mut a = module_a();
    let mut b = module_b();
    a.script("go_b", go(MOD_B, "WP_B_IN"));
    a.on_module_load("go_b");
    b.script(
        "b_load",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    b.script(
        "b_client",
        vec![d(
            "SetGlobalBoolean",
            vec![
                s("syn_flag"),
                call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
            ],
        )],
    );
    b.script(
        "b_area",
        vec![d(
            "SetGlobalNumber",
            vec![
                s("syn_num"),
                call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
            ],
        )],
    );
    b.on_module_load("b_load");
    b.hook("module.ifo", "Mod_OnClientEntr", "b_client");
    b.hook(&scripts_common::are_file(), "OnEnter", "b_area");
    let mut w = world(&a, &b);
    let first = run(&mut w, 1);
    assert_eq!(changes(&first).len(), 1);
    // Nothing of module B runs in the tick of the transition...
    assert_eq!(runs_of(&first, "b_load"), 0);
    // ...the load events follow in the next one, in the engine's order.
    let next = run(&mut w, 1);
    let order: Vec<&str> = next
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan { script, .. } => Some(script.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(order, vec!["b_load", "b_client", "b_area"]);
    assert_eq!(
        hook_runs(&next, ScriptHook::ModuleLoad),
        vec![(2, "b_load".into())]
    );
    assert_eq!(
        hook_runs(&next, ScriptHook::ClientEnter),
        vec![(2, "b_client".into())]
    );
    assert_eq!(
        hook_runs(&next, ScriptHook::Enter),
        vec![(2, "b_area".into())]
    );
    assert_eq!(
        flag(&w, "syn_flag"),
        Some(true),
        "GetEnteringObject is the player"
    );
    assert_eq!(
        num(&w, "syn_num"),
        Some(1),
        "the area saw the player enter too"
    );
}

#[test]
fn the_area_exit_hook_runs_with_the_player_as_the_exiting_object() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "a_exit",
        vec![d(
            "SetGlobalBoolean",
            vec![
                s("syn_flag"),
                call("GetIsPC", vec![call("GetExitingObject", vec![])]),
            ],
        )],
    );
    a.hook(&scripts_common::are_file(), "OnExit", "a_exit");
    let mut w = world(&a, &b);
    run(&mut w, 3);
    w.force_transition(MOD_B, "");
    let events = run(&mut w, 1);
    let exit = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ScriptRan { script, .. } if script == "a_exit"))
        .expect("the exit script ran");
    let moved = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
        .expect("and the module changed");
    assert!(exit < moved);
    assert_eq!(flag(&w, "syn_flag"), Some(true));
    assert_eq!(w.transition_stats().exit_hooks_run, 1);
}

// ---- links with flags 0 (ADR-0023 amendment 1) ------------------------

#[test]
fn a_door_link_with_flags_zero_is_an_ordinary_door_that_runs_its_on_open() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 0);
    a.script(
        "opened",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])],
    );
    a.hook("syn_d.utd", "OnOpen", "opened");
    let mut w = world(&a, &b);
    assert_eq!(w.default_action(player(), door()), Ok(DefaultAction::Open));
    let mut events = through_the_door(&mut w, 900);
    events.extend(run(&mut w, 3));
    assert!(changes(&events).is_empty(), "no transition of its own");
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::InteractionCompleted {
            effect: InteractEffect::DoorOpened,
            ..
        }
    )));
    assert_eq!(runs_of(&events, "opened"), 1);
    assert_eq!(num(&w, "syn_num"), Some(9));
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.transition_stats().flagged_links, 0);
    // The door stays shut (ADR-0023 amendment 11): no open state, and a
    // second use runs `OnOpen` again, so a cancelled exit can be retried.
    assert!(!w.interactable(door()).expect("door").open);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::OpenStateChanged { open: true, .. }))
    );
    assert_eq!(w.default_action(player(), door()), Ok(DefaultAction::Open));
    let (mut again, _) = w.step(&[cmd(2, interact(door(), QueueMode::Replace))]);
    let action = queued_action(&again, 2).expect("accepted");
    again.extend(until_outcome(&mut w, action, 900));
    again.extend(run(&mut w, 3));
    assert_eq!(runs_of(&again, "opened"), 1, "OnOpen runs on every use");
    assert!(!w.interactable(door()).expect("door").open);
}

#[test]
fn a_door_link_with_flags_zero_leaves_when_its_script_starts_the_module() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 0);
    a.script("opened", go(MOD_B, WP_B_IN));
    a.hook("syn_d.utd", "OnOpen", "opened");
    let mut w = world(&a, &b);
    let mut events = through_the_door(&mut w, 900);
    events.extend(run(&mut w, 3));
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    let (from, module, source, reentered, waypoint) = change(moved[0]);
    assert_eq!(
        (from.as_str(), module.as_str(), waypoint.as_str()),
        (MOD_A, MOD_B, WP_B_IN.to_ascii_lowercase().as_str())
    );
    assert_eq!((source, reentered), (TransitionSource::Script, false));
}

#[test]
fn a_trigger_link_with_flags_zero_runs_its_on_enter_and_stays() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, 0);
    a.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    a.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    let mut w = world(&a, &b);
    let (mut events, _) = w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(5_000, 1_500, 0),
        },
    )]);
    events.extend(run(&mut w, 600));
    assert!(changes(&events).is_empty());
    assert_eq!(runs_of(&events, "trig_enter"), 1);
    assert_eq!(num(&w, "syn_num"), Some(5));
}

// ---- the player's placement and the triggers it stands in (ADR-0012 amendment 6) ---

/// Module A with its entry point inside the synthetic trigger (x 4.5..5.5,
/// y 1..2) whose `OnEnter` sets `syn_num` to 5 and counts as `trig_enter`.
fn module_with_entry_in_trigger() -> TestModule {
    let mut a = module_a();
    a.set("module.ifo", "Mod_Entry_X", Value::Float(5.0));
    a.set("module.ifo", "Mod_Entry_Y", Value::Float(1.5));
    a.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    a.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    a
}

#[test]
fn a_player_placed_at_the_entry_point_inside_a_trigger_enters_it() {
    let a = module_with_entry_in_trigger();
    let b = module_b();
    let mut w = world(&a, &b);
    assert_eq!(
        player_at(&w).0,
        Position::new(5_000, 1_500, 0),
        "the entry point is inside the trigger"
    );
    let events = run(&mut w, 5);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::TriggerEntered { entity, .. } if *entity == player()
    )));
    assert_eq!(runs_of(&events, "trig_enter"), 1);
    assert_eq!(num(&w, "syn_num"), Some(5));
    // Staying inside does not enter it again.
    assert_eq!(runs_of(&run(&mut w, 60), "trig_enter"), 0);
}

#[test]
fn an_entry_point_arrival_after_a_module_change_enters_the_trigger_too() {
    let mut a = module_a();
    let mut b = module_with_entry_in_trigger();
    b.set(
        "module.ifo",
        "Mod_Tag",
        Value::ExoString("SYN_MOD_B".into()),
    );
    add_waypoint(&mut b, WP_B_IN, [8.0, 1.0, 0.5]);
    a.script("go", go(MOD_B, ""));
    a.hook("module.ifo", "Mod_OnClientEntr", "go");
    let mut w = world(&a, &b);
    let events = run(&mut w, 8);
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(change(moved[0]).1, MOD_B);
    assert_eq!(runs_of(&events, "trig_enter"), 1, "B's trigger was entered");
    assert_eq!(num(&w, "syn_num"), Some(5));
}

#[test]
fn a_waypoint_arrival_inside_a_trigger_enters_it() {
    // The first load of B at a waypoint inside its trigger: the player
    // enters it on the first trigger phase (ADR-0012 amendment 8).
    let mut a = module_a();
    let mut b = module_b();
    const WP: &str = "WP_B_TRIG";
    add_waypoint(&mut b, WP, [5.0, 1.5, 0.0]);
    b.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    b.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    link(&mut a, "Door List", 0, MOD_B, WP, 2);
    let mut w = world(&a, &b);
    let mut events = through_the_door(&mut w, 900);
    events.extend(run(&mut w, 30));
    assert_eq!(changes(&events).len(), 1);
    assert_eq!(player_at(&w).0, Position::new(5_000, 1_500, 0));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::TriggerEntered { entity, .. } if *entity == player()
    )));
    assert_eq!(runs_of(&events, "trig_enter"), 1);
    assert_eq!(num(&w, "syn_num"), Some(5));
    // Staying inside does not enter it again.
    assert_eq!(runs_of(&run(&mut w, 60), "trig_enter"), 0);
}

#[test]
fn the_trigger_script_of_a_waypoint_arrival_runs_before_the_areas_on_enter() {
    // The placement's trigger enter runs after the module's load and before
    // the area's OnEnter (ADR-0012 amendment 40; amendment 8 had it behind
    // every load job).
    let mut a = module_a();
    let mut b = module_b();
    const WP: &str = "WP_B_TRIG";
    add_waypoint(&mut b, WP, [5.0, 1.5, 0.0]);
    b.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    b.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    b.script(
        "b_load",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(3)])],
    );
    b.hook("module.ifo", "Mod_OnModLoad", "b_load");
    b.script(
        "b_area",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    b.hook(&scripts_common::are_file(), "OnEnter", "b_area");
    link(&mut a, "Door List", 0, MOD_B, WP, 2);
    let mut w = world(&a, &b);
    let mut events = through_the_door(&mut w, 900);
    events.extend(run(&mut w, 30));
    let order: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan { script, .. }
                if ["b_load", "trig_enter", "b_area"].contains(&script.as_str()) =>
            {
                Some(script.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(order, ["b_load", "trig_enter", "b_area"], "{events:?}");
    assert_eq!(num(&w, "syn_num"), Some(7), "the area's OnEnter ran last");
}

#[test]
fn an_entry_point_placement_enters_its_trigger_before_the_areas_on_enter() {
    // The first load of a module (a new game) places the player too.
    let mut a = module_with_entry_in_trigger();
    a.script(
        "a_area",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    a.hook(&scripts_common::are_file(), "OnEnter", "a_area");
    let b = module_b();
    let mut w = world(&a, &b);
    let events = run(&mut w, 5);
    let order: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan { script, .. }
                if ["trig_enter", "a_area"].contains(&script.as_str()) =>
            {
                Some(script.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(order, ["trig_enter", "a_area"], "{events:?}");
    assert_eq!(num(&w, "syn_num"), Some(7));
}

#[test]
fn a_waypoint_arrival_inside_a_transition_trigger_does_not_send_the_player_away() {
    // The polygon that links to another module keeps the arriving player as
    // an occupant, at a waypoint as at the entry point (KotOR.js does the
    // same for its link polygons).
    let mut a = module_a();
    let mut b = module_b();
    const WP: &str = "WP_B_TRIG";
    add_waypoint(&mut b, WP, [5.0, 1.5, 0.0]);
    b.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    b.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    link(&mut b, "TriggerList", 0, MOD_A, WP_A_IN_TRIGGER, 2);
    link(&mut a, "Door List", 0, MOD_B, WP, 2);
    let mut w = world(&a, &b);
    let mut events = through_the_door(&mut w, 900);
    events.extend(run(&mut w, 120));
    assert_eq!(changes(&events).len(), 1, "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(runs_of(&events, "trig_enter"), 0);
}

#[test]
fn an_entry_point_inside_a_transition_trigger_does_not_send_the_player_away() {
    let mut a = module_with_entry_in_trigger();
    let b = module_b();
    link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, 2);
    let mut w = world(&a, &b);
    let events = run(&mut w, 60);
    assert!(changes(&events).is_empty(), "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(runs_of(&events, "trig_enter"), 0);
}

#[test]
fn arriving_in_a_restored_module_inside_a_trigger_enters_it() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    a.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    let mut w = world(&a, &b);
    run(&mut w, 2);
    w.force_transition(MOD_B, "");
    run(&mut w, 5);
    // Back into A at a waypoint inside the trigger's polygon.
    w.force_transition(MOD_A, WP_A_IN_TRIGGER);
    let mut events = run(&mut w, 1);
    assert!(change(changes(&events)[0]).3, "restored, not loaded");
    events.extend(run(&mut w, 30));
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::TriggerEntered { entity, .. } if *entity == player()
        )),
        "the player placed inside it enters it (ADR-0012 amendment 8)"
    );
    assert_eq!(runs_of(&events, "trig_enter"), 1);
    // Staying does not enter it again.
    assert_eq!(runs_of(&run(&mut w, 60), "trig_enter"), 0);
    // Leaving the polygon and coming back fires it once more.
    let out = Position::new(5_000, 2_600, 0);
    let back = Position::new(5_000, 1_500, 0);
    let mut seen = Vec::new();
    for (id, target) in [(1, out), (2, back)] {
        let (mut e, _) = w.step(&[cmd(
            id,
            CoreCommand::MoveIntent {
                entity: player(),
                target,
            },
        )]);
        for _ in 0..200 {
            e.extend(w.step(&[]).0);
        }
        seen.extend(e);
    }
    assert!(
        seen.iter()
            .any(|e| matches!(e, CoreEvent::TriggerExited { .. }))
    );
    assert!(
        seen.iter()
            .any(|e| matches!(e, CoreEvent::TriggerEntered { .. }))
    );
    assert_eq!(runs_of(&seen, "trig_enter"), 1);
}

#[test]
fn an_arrival_in_the_same_module_inside_a_trigger_enters_it() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    a.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    let mut w = world(&a, &b);
    run(&mut w, 2);
    assert_ne!(num(&w, "syn_num"), Some(5), "the entry point is outside");
    w.force_transition(MOD_A, WP_A_IN_TRIGGER);
    let events = run(&mut w, 6);
    assert_eq!(changes(&events).len(), 1);
    assert_eq!(runs_of(&events, "trig_enter"), 1);
    assert_eq!(num(&w, "syn_num"), Some(5));
}

#[test]
fn a_player_who_left_a_module_inside_a_trigger_enters_it_again_on_return() {
    // The kept world remembers the player as an occupant; arriving again at
    // a waypoint inside the polygon is entering it again, so a script
    // without a guard of its own runs again (the scripts' own guards stop
    // the ones that must run once).
    let mut a = module_a();
    let b = module_b();
    a.script(
        "trig_enter",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    a.hook("syn_t.utt", "ScriptOnEnter", "trig_enter");
    let mut w = world(&a, &b);
    run(&mut w, 2);
    w.force_transition(MOD_A, WP_A_IN_TRIGGER);
    let first = run(&mut w, 6);
    assert_eq!(runs_of(&first, "trig_enter"), 1);
    w.force_transition(MOD_B, "");
    run(&mut w, 5);
    w.force_transition(MOD_A, WP_A_IN_TRIGGER);
    let again = run(&mut w, 6);
    assert!(change(changes(&again)[0]).3, "restored, not loaded");
    assert_eq!(runs_of(&again, "trig_enter"), 1);
}

// ---- what carries over -------------------------------------------------------

#[test]
fn the_player_globals_journal_clock_and_locks_travel() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "a_load",
        vec![
            d("SetGlobalNumber", vec![s("syn_num"), E::I(3)]),
            d("AddJournalQuestEntry", vec![s("q_syn"), E::I(2)]),
            d("NoClicksFor", vec![E::F(50.0)]),
            d(
                "SetLocalNumber",
                vec![call("GetFirstPC", vec![]), E::I(1), E::I(4)],
            ),
        ],
    );
    a.on_module_load("a_load");
    let mut w = world_with_player(&a, &b);
    run(&mut w, 10);
    let sheet = w.sheet(player()).cloned().expect("sheet");
    // The reply record (ADR-0046) covers the whole game.
    let mut dialogue = w.dialogue().cloned().expect("dialogue state");
    dialogue
        .reply_records
        .entry("syn_dlg".into())
        .or_default()
        .chosen
        .insert(3);
    w.restore_dialogue(dialogue);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.tick().0, 11);
    assert!(
        w.dialogue().expect("dialogue state").reply_records["syn_dlg"]
            .chosen
            .contains(&3)
    );
    assert!(
        w.kept_module(MOD_A)
            .and_then(World::dialogue)
            .expect("the module left is kept")
            .reply_records
            .is_empty(),
        "one record, not a copy per module"
    );
    // (ADR-0023 amendment 11) Nor a copy of the globals, the journal or the
    // combat streams: the run's are carried, and the kept world's are
    // overwritten on return.
    let kept = w.kept_module(MOD_A).expect("kept");
    let kept_scripts = kept.scripts().expect("scripts");
    assert!(kept_scripts.globals.numbers.is_empty());
    assert!(kept_scripts.globals.booleans.is_empty());
    assert!(kept_scripts.journal.is_empty());
    assert!(kept_scripts.log.is_empty());
    assert_eq!(kept.combat_stream_positions(), (0, 0));
    assert_eq!(
        w.sheet(player()).cloned(),
        Some(sheet.clone()),
        "the same character"
    );
    assert_eq!(num(&w, "syn_num"), Some(3));
    assert_eq!(w.journal().and_then(|j| j.get("q_syn")).copied(), Some(2));
    assert!(w.control().locks().contains_key(&LockKind::NoClicks));
    assert_eq!(w.control().leader(), Some(player()));
    assert_eq!(w.control().party(), &[player()]);
    // The player's script locals travel with it.
    let locals = w
        .scripts()
        .and_then(|s| s.objects.get(&player()))
        .map(|o| o.locals.numbers.get(&1).copied());
    assert_eq!(locals, Some(Some(4)));
    // The player's model: B resolved the carried appearance row.
    let model = w.module_view().and_then(|v| v.entities[0].model.clone());
    assert_eq!(model.as_deref(), Some("syn_mc"));
    // Back in A, the run's values are there, not the emptied kept copy's.
    w.force_transition(MOD_A, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(num(&w, "syn_num"), Some(3));
    assert_eq!(w.journal().and_then(|j| j.get("q_syn")).copied(), Some(2));
    assert!(
        w.dialogue().expect("dialogue state").reply_records["syn_dlg"]
            .chosen
            .contains(&3)
    );
}

#[test]
fn going_back_restores_the_module_left() {
    let mut a = module_a();
    let b = module_b();
    // Creature: at its first spawn, a local, uncommandable, and a delayed
    // command. Module load: destroys the second placeable.
    a.script(
        "a_spawn",
        vec![
            d("SetLocalNumber", vec![E::SelfObj, E::I(0), E::I(5)]),
            d("SetCommandable", vec![E::I(0)]),
            d(
                "DelayCommand",
                vec![
                    E::F(5.0),
                    act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])]),
                ],
            ),
        ],
    );
    a.hook("syn_c.utc", "ScriptSpawn", "a_spawn");
    a.script(
        "a_load",
        vec![d(
            "DestroyObject",
            vec![call("GetObjectByTag", vec![s("SYN_PLC"), E::I(1)])],
        )],
    );
    a.on_module_load("a_load");
    let mut w = world(&a, &b);
    let mut all = run(&mut w, 100);
    assert!(!w.contains(interact_common::plc2()), "destroyed at load");
    w.force_transition(MOD_B, "");
    all.extend(run(&mut w, 1));
    assert_eq!(w.tick().0, 101);
    all.extend(run(&mut w, 400));
    w.force_transition(MOD_A, "SYN_WP");
    let back = run(&mut w, 1);
    assert_eq!(w.tick().0, 502);
    assert_eq!(
        change(changes(&back)[0]),
        (
            MOD_B.to_owned(),
            MOD_A.to_owned(),
            TransitionSource::Script,
            true,
            "syn_wp".to_owned()
        )
    );
    all.extend(back);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.kept_modules(), vec![MOD_B]);
    let (at, _) = player_at(&w);
    assert_eq!((at.x_mm, at.y_mm, at.z_mm), (11_000, 2_000, 1_000));

    // What the module was when it was left is what it is again.
    assert!(!w.contains(interact_common::plc2()), "still destroyed");
    let creature = w
        .scripts()
        .and_then(|s| s.objects.get(&interact_common::creature()))
        .expect("creature");
    assert_eq!(creature.locals.numbers.get(&0), Some(&5));
    assert!(!creature.commandable);
    assert_eq!(
        runs_of(&all, "a_spawn"),
        1,
        "spawn scripts do not run again"
    );

    // Its load events do: the module was loaded again.
    let more = run(&mut w, 1);
    all.extend(more);
    assert_eq!(runs_of(&all, "a_load"), 2);

    // The delayed command pending when the module was left was kept with it
    // and holds its deadline on the run's clock (ADR-0023
    // amendment 13): queued at tick 1 for tick 301, the module was left at
    // tick 101 and entered again at tick 502, so it fell due while the player
    // was away and runs on the first pass back, not 200 ticks later.
    assert_eq!(num(&w, "syn_num"), Some(9), "due while away: runs at once");
    assert_eq!(w.transition_stats().not_kept, 0);
    assert_eq!(w.transition_stats().kept_dropped, 0);
}

/// The restrict mode is the area's: entering another module leaves it behind
/// and coming back finds it as it was. KotOR II's space walk turns it on and
/// nothing turns it off, and its combat AI does nothing while it is on
/// (ADR-0014 amendment 3).
#[test]
fn the_restrict_mode_stays_with_its_area_adr14() {
    let mut a = module_a();
    let b = module_b();
    a.script("a_suit", vec![d("SetPlayerRestrictMode", vec![E::I(1)])]);
    a.hook("syn_c.utc", "ScriptSpawn", "a_suit");
    let mut w = world(&a, &b);
    run(&mut w, 5);
    let locks = |w: &World| w.snapshot().control.locks.len();
    assert_eq!((w.control().restrict_mode(), locks(&w)), (1, 1));
    w.force_transition(MOD_B, "");
    run(&mut w, 5);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!((w.control().restrict_mode(), locks(&w)), (0, 0));
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 5);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!((w.control().restrict_mode(), locks(&w)), (1, 1));
}

/// `modulesave.2da` for the two synthetic modules: `(module, includeinsave,
/// savegroup, deletesavegrouponenter)`.
pub(crate) fn module_saves(m: &mut TestModule, rows: &[(&str, &str, &str, &str)]) {
    let mut t = cotoroid_formats::twoda::TwoDa::new(
        [
            "modulename",
            "includeinsave",
            "savegroup",
            "deletesavegrouponenter",
        ]
        .map(String::from)
        .to_vec(),
    );
    for row in rows {
        t.push_row(
            [row.0, row.1, row.2, row.3]
                .map(|c| (c != "****").then(|| c.to_owned()))
                .to_vec(),
        );
    }
    m.file("modulesave.2da", t.to_binary().expect("2da"));
}

#[test]
fn a_module_never_kept_is_dropped_on_leaving_and_loaded_fresh() {
    let mut a = module_a();
    let b = module_b();
    module_saves(&mut a, &[(MOD_A, "0", "****", "****")]);
    a.script(
        "a_spawn",
        vec![d(
            "DelayCommand",
            vec![
                E::F(5.0),
                act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])]),
            ],
        )],
    );
    a.hook("syn_c.utc", "ScriptSpawn", "a_spawn");
    let mut w = world(&a, &b);
    let mut all = run(&mut w, 100);
    w.force_transition(MOD_B, "");
    all.extend(run(&mut w, 1));
    assert!(w.kept_modules().is_empty(), "not kept");
    assert_eq!(w.transition_stats().not_kept, 1);
    all.extend(run(&mut w, 400));
    assert_ne!(num(&w, "syn_num"), Some(9), "its delay went with it");
    w.force_transition(MOD_A, "SYN_WP");
    let back = run(&mut w, 1);
    assert!(!change(changes(&back)[0]).3, "loaded, not restored");
    all.extend(back);
    all.extend(run(&mut w, 100));
    assert_eq!(runs_of(&all, "a_spawn"), 2, "spawned again");
    assert_ne!(
        num(&w, "syn_num"),
        Some(9),
        "the left visit's delay never runs; the new one is not due yet"
    );
}

#[test]
fn entering_a_module_drops_the_save_group_its_row_names() {
    let mut a = module_a();
    let b = module_b();
    let rows = [(MOD_A, "1", "3", "****"), (MOD_B, "1", "****", "3")];
    module_saves(&mut a, &rows);
    let mut w = world(&a, &b);
    run(&mut w, 10);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert!(w.kept_modules().is_empty(), "group 3 dropped on entering B");
    assert_eq!(w.transition_stats().kept_dropped, 1);
    assert_eq!(w.transition_stats().not_kept, 0);
    w.force_transition(MOD_A, "SYN_WP");
    let back = run(&mut w, 1);
    assert!(!change(changes(&back)[0]).3, "loaded, not restored");
    assert_eq!(w.kept_modules(), vec![MOD_B], "B has no group: kept");
}

#[test]
fn a_kept_modules_heartbeat_starts_a_fresh_cycle_on_return() {
    let mut a = module_a();
    let b = module_b();
    a.script("a_beat", vec![]);
    a.hook("module.ifo", "Mod_OnHeartbeat", "a_beat");
    let mut w = world(&a, &b);
    // Loaded at tick 0: the module beats at 360, 720, ...; left at 400.
    let before = run(&mut w, 400);
    assert_eq!(runs_of(&before, "a_beat"), 1);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    // Away long enough that the next beat (due at 720) fell due meanwhile.
    run(&mut w, 1_000);
    w.force_transition(MOD_A, "SYN_WP");
    let back = run(&mut w, 1);
    assert!(change(changes(&back)[0]).3, "restored");
    let returned = w.tick().0;
    let mut after = back;
    after.extend(run(&mut w, 359));
    assert_eq!(runs_of(&after, "a_beat"), 0, "no beat at once on return");
    after.extend(run(&mut w, 2));
    assert_eq!(
        runs_of(&after, "a_beat"),
        1,
        "the first beat one period after return (tick {returned})"
    );
}

/// A creature's heartbeat restarts a fresh cycle on
/// return; the beats missed while away are not replayed and the delay it had
/// left is not kept.
#[test]
fn a_kept_modules_creature_heartbeat_starts_a_fresh_cycle_on_return() {
    let mut a = module_a();
    let b = module_b();
    a.script("a_cbeat", vec![]);
    a.hook("syn_c.utc", "ScriptHeartbeat", "a_cbeat");
    let mut w = world(&a, &b);
    let before = run(&mut w, 400);
    assert!(runs_of(&before, "a_cbeat") >= 1, "it beat while here");
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    run(&mut w, 1_000);
    w.force_transition(MOD_A, "SYN_WP");
    let back = run(&mut w, 1);
    assert!(change(changes(&back)[0]).3, "restored");
    let mut after = back;
    // A creature beats every 3.0 to 4.2 s (180 to 252 ticks): none at once,
    // none before the shortest period, none replayed for the time away.
    after.extend(run(&mut w, 170));
    assert_eq!(runs_of(&after, "a_cbeat"), 0, "no beat before a period");
    after.extend(run(&mut w, 90));
    assert_eq!(runs_of(&after, "a_cbeat"), 1, "one beat, no replay");
}
/// Work already due at the tick of a module change runs before the module
/// is left; work due later stays queued with the kept module (ADR-0023
/// amendment 19). An entry's script, which runs after the tick's script
/// phase, delays one global by nothing and another by a second, then leaves.
#[test]
fn work_due_at_the_tick_of_a_module_change_runs_before_the_module_is_left() {
    use crate::dialogue_common::{DLG, bytes, conversation, entry, link, strref};
    let number = |name: &str, value: i32| d("SetGlobalNumber", vec![s(name), E::I(value)]);
    let delay = |seconds: f32, body| d("DelayCommand", vec![E::F(seconds), act(vec![body])]);
    let mut a = module_a();
    let mut dlg = conversation(vec![entry(strref(10), vec![])], vec![], vec![link(0)]);
    dlg.entries[0].script = Some(cotoroid_formats::gff::ResRef::new("a_leave"));
    a.file(&format!("{DLG}.dlg"), bytes(&dlg));
    a.script(
        "a_leave",
        vec![
            delay(0.0, number("syn_num", 1)),
            delay(1.0, d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)])),
            d("StartNewModule", vec![s(MOD_B), s("")]),
        ],
    );
    a.script("a_load", crate::dialogue_common::start_from_creature(DLG));
    a.on_module_load("a_load");
    let b = module_b();
    let mut w = world(&a, &b);
    let events = run(&mut w, 5);
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_B));
    let globals = &w.scripts().expect("scripts").globals;
    assert_eq!(
        globals.numbers.get("syn_num"),
        Some(&1),
        "ran before leaving"
    );
    assert_ne!(globals.booleans.get("syn_flag"), Some(&true), "still waits");
    let kept = w.kept_module(MOD_A).expect("kept");
    let waiting = kept
        .scripts()
        .expect("scripts")
        .queue
        .values()
        .filter(|j| matches!(j, cotoroid_core::script::Job::Continuation { .. }))
        .count();
    assert_eq!(waiting, 1, "the later one stays with the module left");
}

#[test]
fn a_conversation_in_progress_ends_when_the_module_is_left() {
    let mut a = interact_common::module();
    add_waypoint(&mut a, WP_A_IN_TRIGGER, [5.0, 1.5, 0.0]);
    let b = module_b();
    let mut w = world(&a, &b);
    let creature = interact_common::creature();
    let (mut events, _) = w.step(&[cmd(1, interact(creature, QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    events.extend(until_outcome(&mut w, action, 900));
    run(&mut w, 120);
    assert!(
        w.dialogue().is_some_and(|d| d.active.is_some()),
        "a conversation is in progress"
    );
    w.force_transition(MOD_B, "");
    let events = run(&mut w, 1);
    let ended = events.iter().position(|e| {
        matches!(
            e,
            CoreEvent::DialogueEnded {
                reason: DialogueEndReason::OwnerGone,
                ..
            }
        )
    });
    let moved = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ModuleChanged { .. }));
    assert!(
        ended.is_some() && moved.is_some() && ended < moved,
        "{events:?}"
    );
    assert!(w.snapshot().dialogue.is_none());
    assert_eq!(w.transition_stats().conversations_ended, 1);
}

/// ADR-0018 amendment 23: a conversation start waiting behind a running
/// conversation when the module is left does not fire when
/// the player comes back. Content: the Dantooine enclave, where a council
/// start left waiting by the first visit ran ahead of the start of the
/// return visit's arrival and moved that one across the map.
#[test]
fn a_conversation_start_left_waiting_does_not_fire_on_return() {
    let mut a = interact_common::module();
    add_waypoint(&mut a, WP_A_IN_TRIGGER, [5.0, 1.5, 0.0]);
    let start = |dialogue| {
        d(
            "ActionStartConversation",
            vec![call("GetFirstPC", vec![]), s(dialogue)],
        )
    };
    // At its first spawn the creature queues two starts: the first starts,
    // the second (another conversation: ADR-0018 amendment 36) waits while
    // that conversation runs.
    a.script(
        "a_spawn",
        vec![start(crate::dialogue_common::DLG), start("syn_other")],
    );
    a.hook("syn_c.utc", "ScriptSpawn", "a_spawn");
    let b = module_b();
    let mut w = world(&a, &b);
    let first = run(&mut w, 120);
    let started = |events: &[CoreEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, CoreEvent::DialogueStarted { .. }))
            .count()
    };
    assert_eq!(started(&first), 1, "{first:?}");
    assert!(w.dialogue().is_some_and(|d| d.active.is_some()));
    let waiting = |w: &World| {
        w.scripts()
            .and_then(|s| s.objects.get(&interact_common::creature()))
            .and_then(|o| o.actions.front())
            .is_some_and(|q| {
                matches!(
                    q.action,
                    cotoroid_core::script::Action::StartConversation { .. }
                )
            })
    };
    assert!(waiting(&w), "the second start waits");

    w.force_transition(MOD_B, "");
    run(&mut w, 50);
    assert!(
        w.kept_module(MOD_A).is_some_and(waiting),
        "the kept module still holds the waiting start"
    );
    w.force_transition(MOD_A, "SYN_WP");
    let back = run(&mut w, 300);
    assert_eq!(started(&back), 0, "{back:?}");
    assert!(!waiting(&w));
    assert_eq!(w.transition_stats().stale_starts_dropped, 1);
}

#[test]
fn the_first_request_of_a_tick_wins() {
    let a = module_a();
    let b = module_b();
    let mut w = world(&a, &b);
    w.force_transition(MOD_B, "");
    w.force_transition(MOD_A, "");
    let events = run(&mut w, 1);
    let moved = changes(&events);
    assert_eq!(moved.len(), 1);
    assert_eq!(change(moved[0]).1, MOD_B);
    assert_eq!(w.transition_stats().ignored_while_pending, 1);
}

// ---- refusals ----------------------------------------------------------------

#[test]
fn a_missing_module_is_refused_and_nothing_changes() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "exit",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(8)])],
    );
    a.hook(&scripts_common::are_file(), "OnExit", "exit");
    let mut w = world(&a, &b);
    run(&mut w, 3);
    let before = w.snapshot();
    w.force_transition("syn_nope", "");
    let events = run(&mut w, 1);
    assert_eq!(refusals(&events), vec![TransitionRefusal::ModuleNotFound]);
    assert!(changes(&events).is_empty());
    assert_eq!(w.module_name(), Some(MOD_A));
    assert!(w.kept_modules().is_empty());
    assert_eq!(w.snapshot().entities, before.entities);
    assert_ne!(num(&w, "syn_num"), Some(8), "the exit hook did not run");
    assert_eq!(w.transition_stats().exit_hooks_run, 0);
    assert_eq!(
        w.transition_stats().refused.get("module_not_found"),
        Some(&1)
    );
}

#[test]
fn a_script_transition_to_a_missing_waypoint_arrives_at_the_entry_point_tf62() {
    // ADR-0023 amendment 4: `StartNewModule` naming a waypoint the target
    // module does not have arrives at the module's entry point, in a fresh
    // module, in a kept one and in the module the world is already in.
    let a = module_a();
    let mut b = module_b();
    b.set("module.ifo", "Mod_Entry_X", Value::Float(2.5));
    let mut w = world(&a, &b);
    run(&mut w, 2);
    w.force_transition(MOD_B, "NO_SUCH_WP");
    let events = run(&mut w, 1);
    assert!(refusals(&events).is_empty(), "{events:?}");
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    let (from, module, source, reentered, waypoint) = change(moved[0]);
    assert_eq!(
        (from.as_str(), module.as_str(), source, reentered),
        (MOD_A, MOD_B, TransitionSource::Script, false)
    );
    assert_eq!(waypoint, "", "the event names the entry point, not the tag");
    assert_eq!(w.module_name(), Some(MOD_B));
    let (at, _) = player_at(&w);
    assert_eq!((at.x_mm, at.y_mm), (2_500, 500));
    assert_eq!(w.transition_stats().arrived_at_entry, 1);
    assert!(w.transition_stats().refused.is_empty());

    // Back into a module that is kept.
    w.force_transition(MOD_A, "NO_SUCH_WP");
    let events = run(&mut w, 1);
    assert!(refusals(&events).is_empty(), "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.kept_modules(), vec![MOD_B]);
    // The same module again.
    w.force_transition(MOD_A, "NO_SUCH_WP");
    let events = run(&mut w, 1);
    assert!(refusals(&events).is_empty(), "{events:?}");
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.transition_stats().arrived_at_entry, 3);
    assert!(w.transition_stats().refused.is_empty());
}

#[test]
fn a_door_to_a_missing_waypoint_arrives_at_the_entry_point_adr23_a16() {
    // ADR-0023 amendment 16: a link of the module's data falls back as a
    // script's call does. KotOR II's own exits name such waypoints.
    let mut a = module_a();
    let mut b = module_b();
    b.set("module.ifo", "Mod_Entry_X", Value::Float(2.5));
    link(&mut a, "Door List", 0, MOD_B, "NO_SUCH_WP", 1);
    let mut w = world(&a, &b);
    let events = through_the_door(&mut w, 900);
    assert!(refusals(&events).is_empty(), "{events:?}");
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    let (_, module, source, _, waypoint) = change(moved[0]);
    assert_eq!((module.as_str(), source), (MOD_B, TransitionSource::Door));
    assert_eq!(waypoint, "", "the event names the entry point, not the tag");
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.transition_stats().arrived_at_entry, 1);
    assert!(w.transition_stats().refused.is_empty());
}

#[test]
fn a_waypoint_a_script_made_is_an_arrival_point_when_the_module_is_kept_adr23_a17() {
    // ADR-0023 amendment 17: KotOR II drops a waypoint where the main
    // character stands, leaves for a vision, and comes back to it.
    let a = module_a();
    let b = module_b();
    let mut w = world(&a, &b);
    run(&mut w, 1);
    let at = Position::new(2_200, 1_100, 0);
    w.create_object(
        EntityKind::Waypoint,
        "syn_back",
        at,
        cotoroid_protocol::Facing(16_384),
        None,
    )
    .expect("made");
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    w.force_transition(MOD_A, "SYN_BACK");
    let back = run(&mut w, 1);
    let (_, module, _, reentered, waypoint) = change(changes(&back)[0]);
    assert_eq!((module.as_str(), reentered), (MOD_A, true));
    assert_eq!(waypoint, "syn_back");
    assert_eq!(player_at(&w), (at, cotoroid_protocol::Facing(16_384)));
    // Only the move to B, which names no waypoint, arrived at the entry.
    assert_eq!(w.transition_stats().arrived_at_entry, 1);
}

#[test]
fn an_invalid_name_and_a_world_without_a_source_are_refused() {
    let a = module_a();
    let b = module_b();
    let mut w = world(&a, &b);
    w.force_transition("", "");
    assert_eq!(
        refusals(&run(&mut w, 1)),
        vec![TransitionRefusal::InvalidName]
    );
    w.force_transition("name_far_too_long_for_a_resref", "");
    assert_eq!(
        refusals(&run(&mut w, 1)),
        vec![TransitionRefusal::InvalidName]
    );
    let mut bare = a.load(ScriptMode::Strict).world;
    assert!(!bare.has_module_source());
    bare.force_transition(MOD_B, "");
    assert_eq!(
        refusals(&run(&mut bare, 1)),
        vec![TransitionRefusal::NoModuleSource]
    );
    assert_eq!(bare.module_name(), Some(MOD_A));
}

#[test]
fn start_new_module_to_a_missing_module_is_refused_with_the_scripts_source() {
    let mut a = module_a();
    let b = module_b();
    a.script("go_nope", go("syn_nope", ""));
    a.on_module_load("go_nope");
    let mut w = world(&a, &b);
    let events = run(&mut w, 1);
    assert_eq!(runs_of(&events, "go_nope"), 1);
    let source = events.iter().find_map(|e| match e {
        CoreEvent::ModuleTransitionRefused { source, .. } => Some(*source),
        _ => None,
    });
    assert_eq!(source, Some(TransitionSource::Script));
}

#[test]
fn the_same_module_again_places_the_player_and_fires_the_load_events() {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "a_load",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    a.on_module_load("a_load");
    let mut w = world(&a, &b);
    run(&mut w, 3);
    w.force_transition(MOD_A, "SYN_WP");
    let events = run(&mut w, 1);
    let moved = changes(&events);
    assert_eq!(change(moved[0]).0, MOD_A);
    assert_eq!(change(moved[0]).1, MOD_A);
    assert!(change(moved[0]).3);
    assert!(w.kept_modules().is_empty());
    let (at, _) = player_at(&w);
    assert_eq!((at.x_mm, at.y_mm), (11_000, 2_000));
    assert_eq!(w.transition_stats().in_place, 1);
    let next = run(&mut w, 1);
    assert_eq!(runs_of(&next, "a_load"), 1);
}

// ---- determinism --------------------------------------------------------------

fn round_trip(seed: u64) -> (String, Vec<CoreEvent>) {
    let mut a = module_a();
    let mut b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 2);
    link(&mut b, "TriggerList", 0, MOD_A, "SYN_WP", 2);
    a.script(
        "a_load",
        vec![d(
            "DestroyObject",
            vec![call("GetObjectByTag", vec![s("SYN_PLC"), E::I(1)])],
        )],
    );
    a.on_module_load("a_load");
    let mut w = a
        .load_seeded(
            cotoroid_core::script::ScriptConfig {
                mode: ScriptMode::Strict,
                ..Default::default()
            },
            seed,
        )
        .world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    let mut events = Vec::new();
    let mut snapshot = w.snapshot();
    let mut script: Vec<(u64, CoreCommand)> = vec![(1, interact(door(), QueueMode::Replace))];
    // After arriving in B (at about tick 130), walk into its trigger.
    script.push((
        400,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(5_000, 1_500, 0),
        },
    ));
    for tick in 1..=1_200_u64 {
        let commands: Vec<_> = script
            .iter()
            .filter(|(t, _)| *t == tick)
            .map(|(_, c)| cmd(tick, c.clone()))
            .collect();
        let (e, s) = w.step(&commands);
        events.extend(e);
        snapshot = s;
    }
    (determinism_hash(&events, &snapshot).expect("hash"), events)
}

#[test]
fn a_round_trip_through_a_door_and_a_trigger_is_deterministic() {
    let (hash, events) = round_trip(7);
    let moved = changes(&events);
    assert_eq!(moved.len(), 2, "there and back");
    let first = change(moved[0]);
    let second = change(moved[1]);
    assert_eq!(
        (first.1.as_str(), first.2, first.3),
        (MOD_B, TransitionSource::Door, false)
    );
    assert_eq!(
        (second.1.as_str(), second.2, second.3),
        (MOD_A, TransitionSource::Trigger, true)
    );
    assert_eq!(round_trip(7).0, hash);
    assert_eq!(round_trip(7).1, events);
}

#[test]
fn a_cloned_world_runs_on_to_the_same_events_after_a_transition() {
    let mut a = module_a();
    let b = module_b();
    a.script("go_b", go(MOD_B, "WP_B_IN"));
    a.on_module_load("go_b");
    let mut w = world(&a, &b);
    run(&mut w, 30);
    let mut copy = w.clone();
    assert_eq!(run(&mut w, 300), run(&mut copy, 300));
    // The kept module came along in the copy.
    assert_eq!(w.kept_modules(), copy.kept_modules());
    w.force_transition(MOD_A, "");
    copy.force_transition(MOD_A, "");
    assert_eq!(run(&mut w, 400), run(&mut copy, 400));
}

#[test]
fn the_entity_handles_of_the_new_module_start_again_and_the_player_is_zero() {
    let mut a = module_a();
    let b = module_b();
    a.script("go_b", go(MOD_B, ""));
    a.on_module_load("go_b");
    let mut w = world(&a, &b);
    run(&mut w, 1);
    let view = w.module_view().expect("view");
    assert_eq!(view.module, MOD_B);
    assert_eq!(view.player, player());
    let kinds: Vec<EntityKind> = view.entities.iter().map(|e| e.kind).collect();
    assert_eq!(kinds[0], EntityKind::Player);
    assert_eq!(kinds.len(), 12, "the player and B's eleven objects");
    // Not an outcome of the command layer: commands still need ids.
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(2_500, 500, 0),
        },
    )]);
    assert!(matches!(
        events[0],
        CoreEvent::CommandResult {
            outcome: CommandOutcome::Accepted { .. },
            ..
        }
    ));
}

/// A locked transition door whose failed-to-open script opens it (the shape of
/// the Upper City's cantina door for a disguised player): the first use
/// reports the lock and the hook opens the door, and the same use carries on
/// into the module (ADR-0023 amendment 6; before it a second click was needed,
/// and before amendment 2 the open door still answered "locked").
#[test]
fn a_locked_transition_door_a_script_has_opened_lets_the_player_through() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    a.set("syn_d.utd", "Locked", Value::Byte(1));
    a.script("opener", vec![d("ActionOpenDoor", vec![E::SelfObj])]);
    a.hook("syn_d.utd", "OnFailToOpen", "opener");
    let mut w = world(&a, &b);
    let first = through_the_door(&mut w, 900);
    assert!(first.iter().any(|e| matches!(
        e,
        CoreEvent::InteractionCompleted {
            effect: InteractEffect::Locked,
            ..
        }
    )));
    let rest = run(&mut w, 5);
    let all: Vec<CoreEvent> = first.into_iter().chain(rest).collect();
    assert_eq!(changes(&all).len(), 1, "the opened door went on: {all:?}");
    assert_eq!(w.module_name(), Some(MOD_B));
}

/// A door that is locked and closed still refuses the transition.
#[test]
fn a_locked_closed_transition_door_still_refuses_twice() {
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    a.set("syn_d.utd", "Locked", Value::Byte(1));
    let mut w = world(&a, &b);
    for _ in 0..2 {
        let events = through_the_door(&mut w, 900);
        assert!(changes(&events).is_empty());
    }
    assert_eq!(w.module_name(), Some(MOD_A));
}

#[test]
fn the_level_up_policy_and_the_experience_still_to_be_forced_travel_with_the_player() {
    // ADR-0026 amendment 2: both are the run's, not the module's. Before this
    // a module change reset the policy to manual and dropped the forced
    // experience, so a run that crossed a door lost both.
    let mut a = module_a();
    let b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 1);
    let mut w = world(&a, &b);
    w.set_level_up_policy(cotoroid_core::LevelUpPolicy::Automatic);
    w.force_experience(3_000, player(), 250);
    let before = w.sheet(player()).expect("sheet").progression.experience;
    through_the_door(&mut w, 900);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert!(
        w.tick().0 < 3_000,
        "the door was taken before the forced tick"
    );
    assert_eq!(w.level_up_policy(), cotoroid_core::LevelUpPolicy::Automatic);
    let left = 3_100 - w.tick().0;
    run(&mut w, left);
    let after = w.sheet(player()).expect("sheet").progression.experience;
    assert_eq!(after, before + 250, "the experience was given in module B");
    assert_eq!(w.level_up_stats().forced_experience, 1);
}

// ---- the combat streams travel (ADR-0023 amendment 3) -----------------------

/// A world of module A seeded with `seed`, with the module source attached.
fn seeded_world(a: &TestModule, b: &TestModule, seed: u64) -> World {
    let mut w = cotoroid_core::load_module_with_player(
        &a.manager(),
        MOD_A,
        seed,
        &cotoroid_core::LoadOptions::default(),
        &custom_player(),
    )
    .expect("loads")
    .world;
    w.attach_module_source(source(a, b, ScriptMode::Fallback));
    w
}

#[test]
fn the_combat_dice_and_variant_stream_continue_across_two_transitions() {
    let a = module_a();
    let b = module_b();
    let mut moved = seeded_world(&a, &b, 7);
    let mut reference = seeded_world(&a, &b, 7);
    let mut other_seed = seeded_world(&a, &b, 8);
    let start = moved.combat_stream_positions();
    for w in [&mut moved, &mut reference, &mut other_seed] {
        for _ in 0..5 {
            w.test_draw_combat_streams(20, 4);
        }
    }
    let advanced = moved.combat_stream_positions();
    assert_ne!(advanced, start, "the draws moved both streams");

    // A to B: the module is new, the streams are not.
    moved.force_transition(MOD_B, "");
    run(&mut moved, 1);
    assert_eq!(moved.module_name(), Some(MOD_B));
    assert_eq!(moved.combat_stream_positions(), advanced);
    for w in [&mut moved, &mut reference] {
        for _ in 0..3 {
            w.test_draw_combat_streams(20, 4);
        }
    }

    // B back to A (the module left is restored): still the same two streams.
    moved.force_transition(MOD_A, "");
    run(&mut moved, 1);
    assert_eq!(moved.module_name(), Some(MOD_A));
    assert_eq!(
        moved.combat_stream_positions(),
        reference.combat_stream_positions()
    );

    // They go on with the seed's own sequence, not seed 0's and not another
    // seed's.
    let next = |w: &mut World| -> Vec<(u32, usize)> {
        (0..8).map(|_| w.test_draw_combat_streams(20, 4)).collect()
    };
    let after = next(&mut moved);
    assert_eq!(after, next(&mut reference));
    let mut fresh = seeded_world(&a, &b, 0);
    assert_ne!(after, next(&mut fresh), "not the stream of seed 0");
    assert_ne!(after, next(&mut other_seed), "not another seed's stream");
}

#[test]
fn a_script_forced_for_a_later_tick_follows_the_player_into_the_next_module() {
    // `--run-script` words are the run's: one due after a module change runs
    // in the new module (module B has the script too; the player is the
    // target and keeps its handle).
    let mut a = module_a();
    let mut b = module_b();
    for m in [&mut a, &mut b] {
        m.script("fs_say", vec![scripts_common::print("forced ran")]);
        // A hook that never fires here names the script, so it is loaded.
        m.hook("syn_c.utc", "ScriptDeath", "fs_say");
    }
    let mut w = world(&a, &b);
    let player = w.player().expect("player");
    assert!(w.force_script(
        50,
        "fs_say",
        cotoroid_protocol::ScriptObject::Entity(player)
    ));
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    run(&mut w, 100);
    let said = w
        .scripts()
        .expect("scripts")
        .log
        .iter()
        .filter(|(_, t)| t == "forced ran")
        .count();
    assert_eq!(said, 1);
}

// ---- the area's stealth experience (provisional) ----

fn with_stealth_xp(m: &mut TestModule) {
    let are = scripts_common::are_file();
    m.set(&are, "StealthXPEnabled", Value::Byte(1));
    m.set(&are, "StealthXPMax", Value::Dword(300));
    m.set(&are, "StealthXPLoss", Value::Dword(75));
}

#[test]
fn an_area_that_sets_no_stealth_experience_leaves_the_pool_alone() {
    let a = module_a();
    let b = module_b();
    let w = world(&a, &b);
    assert_eq!(w.stealth_xp_state(), (false, 0, 0, 0));
    assert_eq!(w.area_stealth_xp(), None);
}

#[test]
fn the_area_file_sets_the_pool_on_entry_and_returning_keeps_what_is_left() {
    let mut a = module_a();
    with_stealth_xp(&mut a);
    let b = module_b();
    // A script spends the pool at load, as the game's own scripts set it.
    a.script("a_load", vec![d("SetCurrentStealthXP", vec![E::I(10)])]);
    a.on_module_load("a_load");
    let mut w = world(&a, &b);
    // Entering: the area's values are in before any script runs.
    assert_eq!(w.stealth_xp_state(), (true, 300, 75, 300));
    run(&mut w, 3);
    assert_eq!(
        w.stealth_xp_state(),
        (true, 300, 75, 10),
        "the script spent it"
    );
    // Away to an area that sets none: that world has its own, empty state.
    w.force_transition(MOD_B, "NO_SUCH_WP");
    run(&mut w, 3);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.stealth_xp_state(), (false, 0, 0, 0));
    // Back: the area's pool is its own and was kept with it, so returning
    // does not refill it.
    w.force_transition(MOD_A, "NO_SUCH_WP");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(
        w.stealth_xp_state(),
        (true, 300, 75, 10),
        "returning keeps what is left"
    );
}

/// A fresh entry starts the pool from the area's `StealthXPCurrent`, never above
/// `StealthXPMax`; without the field it starts full (provisional).
#[test]
fn the_pool_starts_from_the_areas_current_value() {
    let are = scripts_common::are_file();
    let b = module_b();
    let mut a = module_a();
    with_stealth_xp(&mut a);
    a.set(&are, "StealthXPCurrent", Value::Dword(120));
    assert_eq!(world(&a, &b).stealth_xp_state(), (true, 300, 75, 120));
    let mut a = module_a();
    with_stealth_xp(&mut a);
    a.set(&are, "StealthXPCurrent", Value::Dword(900));
    assert_eq!(
        world(&a, &b).stealth_xp_state().3,
        300,
        "clamped to the maximum"
    );
    let mut a = module_a();
    with_stealth_xp(&mut a);
    a.set(&are, "StealthXPCurrent", Value::Dword(0));
    assert_eq!(
        world(&a, &b).stealth_xp_state().3,
        0,
        "an empty pool stays empty"
    );
    // The field alone is enough to set the pool state.
    let mut a = module_a();
    a.set(&are, "StealthXPCurrent", Value::Dword(5));
    assert_eq!(
        world(&a, &b).stealth_xp_state(),
        (false, 0, 0, 0),
        "clamped to a maximum of 0"
    );
    assert!(world(&a, &b).area_stealth_xp().is_some());
}

#[test]
fn a_restored_save_keeps_its_stealth_pool_and_an_older_one_still_loads() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;
    let save_bytes = |w: &World| {
        let info = SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        };
        save_world(w, &info)
            .expect("saves")
            .to_bytes()
            .expect("writes")
    };
    let has = |bytes: &[u8], needle: &[u8]| {
        // ADR-0060: the file stores a zstd frame; search the payload.
        let p = NativeSave::parse(bytes).map_or_else(|_| bytes.to_vec(), |s| s.payload);
        p.windows(needle.len()).any(|x| x == needle)
    };
    // An area that sets nothing writes no stealth state: the bytes of an older save.
    let plain = module_a();
    let b = module_b();
    let w = world(&plain, &b);
    assert!(!has(&save_bytes(&w), b"max_xp"));
    // An area that does, with the pool spent by a script: the restore brings it back as it was
    // and does not read the area again.
    let mut a = module_a();
    with_stealth_xp(&mut a);
    a.script("a_load", vec![d("SetCurrentStealthXP", vec![E::I(10)])]);
    a.on_module_load("a_load");
    let mut w = world(&a, &b);
    run(&mut w, 3);
    let bytes = save_bytes(&w);
    assert!(has(&bytes, b"max_xp"));
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = a.manager();
    let restored = restore_world(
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
    assert_eq!(restored.stealth_xp_state(), (true, 300, 75, 10));
    assert_eq!(
        without_debug(&save_bytes(&restored)),
        without_debug(&bytes),
        "re-encodes to the same bytes"
    );
}

/// ADR-0024 amendment 10: reputation is the game's, not the module's. What
/// scripts adjusted holds in the next module, and going back to a kept
/// module brings the current adjustments, not the ones it was left with.
#[test]
fn faction_adjustments_travel_and_replace_a_kept_modules_own() {
    let a = module_a();
    let b = module_b();
    let mut w = world_with_player(&a, &b);
    run(&mut w, 10);
    w.restore_faction_adjustments(&[((7, 0), 80)]);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.factions().adjustments(), vec![((7, 0), 80)]);
    // In B the faction cools again and another one changes.
    w.restore_faction_adjustments(&[((7, 0), 30), ((8, 0), 90)]);
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(
        w.factions().adjustments(),
        vec![((7, 0), 30), ((8, 0), 90)],
        "the kept module's own (7, 0) = 80 is replaced"
    );
}

/// The player's run-wide settings (difficulty, party tactics, a companion
/// stance, enemy tactics) survive a module change and the way back to a kept
/// module: they belong to the run, not to a module (`settings.rs`).
#[test]
fn player_settings_carry_across_area_changes() {
    use cotoroid_protocol::{CompanionItems, Difficulty, EnemyTactics, PartyStance, PartyTactics};

    const ITEMS: CompanionItems = CompanionItems {
        healing: false,
        buffs: true,
    };

    fn check(w: &World, when: &str) {
        let s = w.snapshot();
        assert_eq!(s.companion_items, ITEMS, "{when}");
        assert_eq!(s.difficulty, Difficulty::Difficult, "{when}");
        assert_eq!(s.party_tactics, PartyTactics::Smart, "{when}");
        assert_eq!(s.enemy_tactics, EnemyTactics::Smart, "{when}");
        assert_eq!(
            s.party_stances
                .iter()
                .map(|v| (v.member, v.stance))
                .collect::<Vec<_>>(),
            vec![(player(), PartyStance::Aggressive)],
            "{when}"
        );
    }

    let a = module_a();
    let b = module_b();
    let mut w = world(&a, &b);
    run(&mut w, 5);
    let (_, _) = w.step(&[
        cmd(
            1,
            CoreCommand::SetDifficulty {
                difficulty: Difficulty::Difficult,
            },
        ),
        cmd(
            2,
            CoreCommand::SetPartyTactics {
                tactics: PartyTactics::Smart,
            },
        ),
        cmd(
            3,
            CoreCommand::SetEnemyTactics {
                tactics: EnemyTactics::Smart,
            },
        ),
        cmd(
            4,
            CoreCommand::SetPartyStance {
                member: player(),
                stance: PartyStance::Aggressive,
            },
        ),
        cmd(5, CoreCommand::SetCompanionItems { items: ITEMS }),
    ]);
    check(&w, "before leaving");

    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    check(&w, "in the new module");

    run(&mut w, 20);
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.kept_modules(), vec![MOD_B]);
    check(&w, "back in the kept module");
}

/// The host options (the dialogue skip policy, ADR-0018 amendment 5; the
/// minigame stand-in, ADR-0041) are carried across area changes with the
/// player settings, and are still never saved: a save's bytes do not change
/// with them, and a restore brings back the defaults.
#[test]
fn host_options_carry_across_area_changes_and_are_not_saved() {
    use cotoroid_core::SkipPolicy;
    use cotoroid_core::minigame::MinigameStandIn;
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let payload = |w: &World| {
        let info = SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        };
        save_world(w, &info).expect("saves").payload
    };
    let check = |w: &World, when: &str| {
        assert_eq!(w.skip_policy(), SkipPolicy::All, "{when}");
        assert_eq!(w.minigame_stand_in(), MinigameStandIn::Win, "{when}");
    };

    let a = module_a();
    let b = module_b();
    let mut w = world(&a, &b);
    run(&mut w, 5);
    let plain = payload(&w);
    w.set_skip_policy(SkipPolicy::All);
    w.set_minigame_stand_in(MinigameStandIn::Win);
    assert_eq!(payload(&w), plain, "host options are not saved");

    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    check(&w, "in the new module");
    run(&mut w, 20);
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    check(&w, "back in the kept module");

    let mut with = w.clone();
    with.set_skip_policy(SkipPolicy::Content);
    with.set_minigame_stand_in(MinigameStandIn::Off);
    assert_eq!(payload(&w), payload(&with), "host options are not saved");

    let mut bytes_save = save_world(
        &w,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .expect("saves");
    let save = NativeSave::parse(&bytes_save.to_bytes().expect("writes")).expect("parses");
    let mut manager = a.manager();
    let restored = restore_world(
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
    assert_eq!(restored.skip_policy(), SkipPolicy::Content);
    assert_eq!(restored.minigame_stand_in(), MinigameStandIn::Off);
}

/// (ADR-0031 amendment 29) A save leaves out the geometry (the area walkmesh,
/// the sight and blocking indexes) of the current and every kept world; the
/// restore builds it again from the profile, the area and the doors and
/// placeables as the load placed them (a placeable destroyed since included),
/// and checks it against the load's digest. Other geometry in the profile is
/// refused, or taken when the save is brought forward.
#[test]
fn the_geometry_is_built_again_on_restore_and_checked() {
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, SaveInfo, restore_world, restore_world_with, save_world,
    };
    use cotoroid_save::native::NativeSave;
    let destroy = || {
        vec![d(
            "DestroyObject",
            vec![call("GetObjectByTag", vec![s("SYN_PLC"), E::I(1)])],
        )]
    };
    let mut a = module_a();
    a.script("a_load", destroy());
    a.on_module_load("a_load");
    // One profile holds both modules' scripts (the restore reads every
    // world's from it).
    let mut b = module_b();
    b.script("a_load", destroy());
    let mut w = world(&a, &b);
    run(&mut w, 20);
    assert!(!w.contains(interact_common::plc2()), "destroyed at load");
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    let here = w.geometry_digests().expect("a module");
    let kept = w
        .kept_module(MOD_A)
        .and_then(World::geometry_digests)
        .expect("kept");
    assert_eq!(
        here.0, here.1,
        "the load recorded the digest of what it built"
    );
    assert_eq!(kept.0, kept.1);

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let ctx = |manager| RestoreContext {
        manager,
        profile: "synthetic",
        talk: None,
        module_source: None,
    };
    let mut manager = b.manager();
    let restored = restore_world(&save, ctx(&mut manager)).expect("restores");
    assert_eq!(
        restored.content.geometry, 2,
        "the current world and the kept one"
    );
    assert!(restored.content.geometry_changed.is_empty());
    let mut back = restored.world;
    assert_eq!(back.geometry_digests(), Some(here));
    assert_eq!(
        back.kept_module(MOD_A).and_then(World::geometry_digests),
        Some(kept)
    );
    assert_eq!(back.blocking_index(), w.blocking_index());
    // Both go back to A and on alike.
    back.attach_module_source(source(&a, &b, ScriptMode::Strict));
    for x in [&mut w, &mut back] {
        x.force_transition(MOD_A, "");
    }
    assert_eq!(run(&mut back, 60), run(&mut w, 60));
    assert_eq!(back.snapshot(), w.snapshot());

    // A profile with another room walkmesh: refused exactly, taken forward.
    let mut other = module_b();
    other.script("a_load", destroy());
    other.file("syn_r0.wok", crate::perception_common::room0_with_wall());
    let mut manager = other.manager();
    let err = restore_world(&save, ctx(&mut manager)).expect_err("other geometry");
    assert!(err.content_differs(), "{err}");
    assert!(err.to_string().contains("geometry"), "{err}");
    let mut manager = other.manager();
    let forward = restore_world_with(&save, ctx(&mut manager), RestoreMode::BringForward)
        .expect("brought forward");
    assert!(!forward.content.geometry_changed.is_empty());
    let moved = forward.brought_forward.expect("a new run");
    assert!(moved.changed.iter().any(|c| c.kind == "geometry"));
}

/// (ADR-0031 amendment 32) A save leaves out the item table (`baseitems.2da`
/// and the property tables) of the current and every kept world; the
/// restore builds it again from the profile and checks it against the
/// load's digest. Another table in the profile is refused, or taken when the
/// save is brought forward.
#[test]
fn the_item_table_is_built_again_on_restore_and_checked() {
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, SaveInfo, restore_world, restore_world_with, save_world,
    };
    use cotoroid_save::native::NativeSave;
    let mut a = module_a();
    a.file("baseitems.2da", crate::items_common::baseitems());
    let mut b = module_b();
    b.file("baseitems.2da", crate::items_common::baseitems());
    let mut w = world(&a, &b);
    run(&mut w, 5);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    let here = w.item_table_digests();
    let kept = w.kept_module(MOD_A).expect("kept").item_table_digests();
    assert_eq!(
        here.0, here.1,
        "the load recorded the digest of what it built"
    );
    assert_eq!(kept.0, kept.1);
    let bare = module_a()
        .load(ScriptMode::Strict)
        .world
        .item_table_digests();
    assert_ne!(here.0, bare.0, "a table was read");

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let mut save = save_world(&w, &info).expect("saves");
    let tree = cotoroid_save::native::csb::to_value(&save.payload).expect("tree");
    assert!(
        tree.path(&["world", "items", "stat", "table"]).is_none(),
        "the table is not saved"
    );
    let bytes = save.to_bytes().expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let ctx = |manager| RestoreContext {
        manager,
        profile: "synthetic",
        talk: None,
        module_source: None,
    };
    let mut manager = b.manager();
    let restored = restore_world(&save, ctx(&mut manager)).expect("restores");
    assert_eq!(
        restored.content.item_tables, 2,
        "the current world and the kept one"
    );
    assert!(restored.content.item_table_changed.is_empty());
    let back = restored.world;
    assert_eq!(back.item_table_digests(), here);
    assert_eq!(
        back.kept_module(MOD_A).expect("kept").item_table_digests(),
        kept
    );

    // A profile with an `upgrade.2da` the load did not have (a table of
    // the item layer only; another `baseitems.2da` is refused by the rules
    // digest first): refused exactly, taken forward.
    let mut other = module_b();
    other.file("baseitems.2da", crate::items_common::baseitems());
    other.file(
        "upgrade.2da",
        crate::upgrades_common::table(
            &["label", "template", "upgradetype"],
            &[&["Scope", "syn_scope", "4"]],
        ),
    );
    let mut manager = other.manager();
    let err = restore_world(&save, ctx(&mut manager)).expect_err("another table");
    assert!(err.content_differs(), "{err}");
    assert!(err.to_string().contains("item table"), "{err}");
    let mut manager = other.manager();
    let forward = restore_world_with(&save, ctx(&mut manager), RestoreMode::BringForward)
        .expect("brought forward");
    assert!(!forward.content.item_table_changed.is_empty());
    let moved = forward.brought_forward.expect("a new run");
    assert!(moved.changed.iter().any(|c| c.kind == "item table"));
}

/// (ADR-0031 amendment 33) A save writes each distinct animation table of
/// all its worlds once, in a pool ahead of the world, and leaves out the
/// audio track lists, which the restore reads again from the profile and
/// checks. Another track table in the profile is refused, or taken when the
/// save is brought forward.
#[test]
fn animation_tables_are_pooled_and_audio_tracks_read_again() {
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, SaveInfo, restore_world, restore_world_with, save_world,
    };
    use cotoroid_save::native::{CsbValue, NativeSave, csb};
    let music = |rows: &[&[&str]]| crate::upgrades_common::table(&["label", "resource"], rows);
    let mut a = module_a();
    a.file("syn_mc.mdl", crate::combat_common::combat_model());
    a.file("ambientmusic.2da", music(&[&["One", "mus_one"]]));
    let mut b = module_b();
    b.file("syn_mc.mdl", crate::combat_common::combat_model());
    b.file("ambientmusic.2da", music(&[&["One", "mus_one"]]));
    let mut w = world(&a, &b);
    run(&mut w, 5);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let mut save = save_world(&w, &info).expect("saves");
    let tree = csb::to_value(&save.payload).expect("tree");
    let Some(CsbValue::Seq(pool)) = tree.field("animations") else {
        panic!("the pool");
    };
    for (i, t) in pool.iter().enumerate() {
        assert!(!pool[..i].contains(t), "each table once in the pool");
    }
    let script_of = |world: &CsbValue| -> CsbValue {
        match world.field("script") {
            Some(CsbValue::Some(s)) => (**s).clone(),
            _ => panic!("scripts"),
        }
    };
    let world_tree = tree.field("world").expect("world");
    let Some(CsbValue::Map(kept)) = world_tree.path(&["transit", "kept"]) else {
        panic!("kept");
    };
    let mut refs = 0;
    for w in [world_tree, &kept[0].1] {
        let animations = script_of(w);
        let animations = animations.field("animations").expect("animations");
        assert!(animations.field("tables").is_none(), "no tables of its own");
        let Some(CsbValue::Map(entities)) = animations.field("entities") else {
            panic!("entities");
        };
        assert!(!entities.is_empty());
        refs += entities.len();
    }
    assert!(refs > pool.len(), "the worlds share tables of the pool");
    let Some(CsbValue::Some(module)) = world_tree.field("module") else {
        panic!("module");
    };
    assert_eq!(
        module.path(&["view", "audio", "music_tracks"]),
        Some(&CsbValue::Seq(Vec::new())),
        "the track list is not saved"
    );

    let bytes = save.to_bytes().expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let ctx = |manager| RestoreContext {
        manager,
        profile: "synthetic",
        talk: None,
        module_source: None,
    };
    let mut manager = b.manager();
    let restored = restore_world(&save, ctx(&mut manager)).expect("restores exactly");
    assert_eq!(restored.content.audio_tracks, 2);
    let back = restored.world;
    let tracks = |w: &World| w.module_view().expect("view").audio.music_tracks.clone();
    assert_eq!(tracks(&back), tracks(&w));
    assert_eq!(tracks(&back).len(), 1);
    assert_eq!(
        tracks(back.kept_module(MOD_A).expect("kept")),
        tracks(w.kept_module(MOD_A).expect("kept"))
    );

    // Another `ambientmusic.2da`: refused exactly, taken forward.
    let mut other = module_b();
    other.file("syn_mc.mdl", crate::combat_common::combat_model());
    other.file("ambientmusic.2da", music(&[&["Two", "mus_two"]]));
    let mut manager = other.manager();
    let err = restore_world(&save, ctx(&mut manager)).expect_err("other tracks");
    assert!(err.content_differs(), "{err}");
    assert!(err.to_string().contains("audio tracks"), "{err}");
    let mut manager = other.manager();
    let forward = restore_world_with(&save, ctx(&mut manager), RestoreMode::BringForward)
        .expect("brought forward");
    assert!(!forward.content.audio_tracks_changed.is_empty());
    let moved = forward.brought_forward.expect("a new run");
    assert!(moved.changed.iter().any(|c| c.kind == "audio tracks"));
}

/// A creature spawns with `ActionWait(10.0)` (600 ticks) and a marker after
/// it; the player leaves at tick 101 and comes back after `away` ticks. Runs
/// `after` more ticks and says whether the marker was set.
fn marker_after_wait(away: u64, after: u64) -> bool {
    let mut a = module_a();
    let b = module_b();
    a.script(
        "a_spawn",
        vec![
            d("ActionWait", vec![E::F(10.0)]),
            d(
                "ActionDoCommand",
                vec![act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])])],
            ),
        ],
    );
    a.hook("syn_c.utc", "ScriptSpawn", "a_spawn");
    let mut w = world(&a, &b);
    run(&mut w, 100);
    w.force_transition(MOD_B, "");
    run(&mut w, 1 + away);
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 1 + after);
    num(&w, "syn_num") == Some(9)
}

/// An `ActionWait` in progress in a kept module ends at its original deadline
/// on the run's clock: the time away counts (ADR-0023 amendment 18).
#[test]
fn a_wait_in_progress_ends_at_its_original_deadline_after_a_return_adr23_a18() {
    // Due at about tick 601: away 400 ticks (back at 502), it ends about 100
    // ticks after the return, not 500 ticks (the delay it had left).
    assert!(!marker_after_wait(400, 40), "not yet due");
    assert!(marker_after_wait(400, 160), "ends when it was due");
}

/// A wait whose deadline passed while the party was away is over at the first
/// update back (ADR-0023 amendment 18).
#[test]
fn a_wait_that_fell_due_while_away_is_over_at_the_first_update_back_adr23_a18() {
    assert!(marker_after_wait(800, 4));
}

/// (ADR-0012 amendment 42) An arrival point that is not on the walkmesh: in
/// both games the leader stands on the nearest walkable point within 20 m
/// (KotOR II: ADR-0012 amendment 45). The synthetic wall of room 0 covers
/// `x = 3..4 m`, `y < 3 m`. The module is left and entered again, so that the
/// kept world's own game decides.
#[test]
fn an_arrival_point_off_the_walkmesh_moves_to_the_nearest_walkable_point_in_both_games() {
    let arrive = |game: cotoroid_resources::GameId| {
        let mut a = module_a();
        add_waypoint(&mut a, "WP_A_WALL", [3.5, 1.5, 0.0]);
        let b = module_b();
        let mut w = world(&a, &b);
        w.set_game_for_test(game);
        run(&mut w, 1);
        w.force_transition(MOD_B, "");
        run(&mut w, 1);
        w.force_transition(MOD_A, "WP_A_WALL");
        run(&mut w, 2);
        assert_eq!(w.module_name(), Some(MOD_A));
        let (at, _) = player_at(&w);
        (at.x_mm, at.y_mm)
    };
    for game in [
        cotoroid_resources::GameId::K1,
        cotoroid_resources::GameId::K2,
    ] {
        let (x, y) = arrive(game);
        let off = (((x - 3_500).pow(2) + (y - 1_500).pow(2)) as f64).sqrt();
        assert!(
            off > 0.0 && off <= 20_000.0,
            "{game:?} moved by {off} mm to ({x}, {y})"
        );
    }
}

/// The same for a module loaded for the first time (KotOR I).
#[test]
fn a_module_loaded_at_an_arrival_point_off_the_walkmesh_stands_the_leader_on_it() {
    let a = module_a();
    let mut b = module_b();
    add_waypoint(&mut b, "WP_B_WALL", [3.5, 1.5, 0.0]);
    let mut w = world(&a, &b);
    w.force_transition(MOD_B, "WP_B_WALL");
    run(&mut w, 2);
    assert_eq!(w.module_name(), Some(MOD_B));
    let (at, _) = player_at(&w);
    assert_ne!((at.x_mm, at.y_mm), (3_500, 1_500));
    assert!(w.placement(player()).is_some());
}
