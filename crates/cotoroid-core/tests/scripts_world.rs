// SPDX-License-Identifier: GPL-3.0-or-later

//! Scripts in the world (ADR-0012): load order, heartbeats, triggers,
//! continuations, action queues, destruction, locals and globals, strict and
//! fallback mode, budgets and determinism, on the synthetic module with
//! hand-assembled scripts.

use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode, decode_object, encode_object};
use cotoroid_core::{LoadOptions, World, determinism_hash, load_module_with};
use cotoroid_ncs::vm::ObjectId;
use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, DropReason, EntityId, Facing,
    Position, RejectReason, ScriptHook, ScriptObject, ScriptOutcome, ScriptSource,
};
use cotoroid_resources::GameId;
use scripts_common::{E, St, TestModule, act, call, d, h, print, s, tag};

fn ent(i: u32) -> EntityId {
    EntityId::new(i, 0)
}

/// Steps `world` for `ticks` ticks, handing `(tick, command)` pairs to their
/// tick; returns every event.
fn run(world: &mut World, ticks: u64, commands: &[(u64, CoreCommand)]) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        let next = world.tick().0 + 1;
        let cmds: Vec<Command> = commands
            .iter()
            .filter(|(t, _)| *t == next)
            .enumerate()
            .map(|(i, (_, c))| Command::new(CommandId(next * 16 + i as u64), c.clone()))
            .collect();
        let (e, _) = world.step(&cmds);
        events.extend(e);
    }
    events
}

fn log(world: &World) -> Vec<(u64, String)> {
    world.scripts().expect("scripts on").log.clone()
}

/// What the scripts printed (the engine's own warning lines left out).
fn texts(world: &World) -> Vec<String> {
    log(world)
        .into_iter()
        .map(|(_, t)| t)
        .filter(|t| !t.starts_with("warning: "))
        .collect()
}

/// `(tick, script, caller, source, outcome)` of every `ScriptRan`.
fn runs(events: &[CoreEvent]) -> Vec<(u64, String, ScriptObject, ScriptSource, ScriptOutcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                script,
                caller,
                source,
                outcome,
                ..
            } => Some((tick.0, script.clone(), *caller, *source, outcome.clone())),
            _ => None,
        })
        .collect()
}

fn move_player(x: i64, y: i64) -> CoreCommand {
    CoreCommand::MoveIntent {
        entity: ent(h::PLAYER),
        target: Position::new(x, y, 0),
    }
}

#[test]
fn without_nwscript_scripts_are_off_and_the_world_is_unchanged() {
    let mut m = TestModule::new();
    m.remove("nwscript.nss");
    let loaded = m.load(ScriptMode::Fallback);
    assert!(!loaded.report.scripts.enabled);
    assert!(loaded.world.scripts().is_none());
    let off = TestModule::new().load(ScriptMode::Off);
    assert!(off.world.scripts().is_none());
}

#[test]
fn module_load_order_is_load_spawn_client_enter_area_enter() {
    let mut m = TestModule::new();
    m.script("t_load", vec![print("load")])
        .script("t_spawn", vec![print("spawn")])
        .script("t_client", vec![print("client")])
        .script("t_enter", vec![print("enter")])
        .on_module_load("t_load")
        .hook("module.ifo", "Mod_OnClientEntr", "t_client")
        .hook(&scripts_common::are_file(), "OnEnter", "t_enter")
        .hook("syn_c.utc", "ScriptSpawn", "t_spawn");
    let mut loaded = m.load(ScriptMode::Strict);
    let report = &loaded.report.scripts;
    assert!(report.enabled, "{report:?}");
    assert_eq!(report.scripts_loaded, 4);
    assert_eq!(report.queued_at_load, 4);
    let events = run(&mut loaded.world, 1, &[]);
    assert_eq!(texts(&loaded.world), ["load", "spawn", "client", "enter"]);
    let r = runs(&events);
    assert_eq!(r.len(), 4);
    assert!(
        r.iter()
            .all(|x| x.0 == 1 && x.4 == ScriptOutcome::Completed)
    );
    assert_eq!(r[0].2, ScriptObject::Module);
    assert_eq!(r[1].2, ScriptObject::Entity(ent(h::CREATURE)));
    assert_eq!(r[1].3, ScriptSource::Hook(ScriptHook::Spawn));
    assert_eq!(r[3].2, ScriptObject::Area);
}

#[test]
fn entering_object_is_the_player_on_client_enter_and_invalid_elsewhere() {
    let mut m = TestModule::new();
    let check = |yes: &str, no: &str| {
        vec![St::If(
            call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
            vec![print(yes)],
            vec![print(no)],
        )]
    };
    m.script("t_client", check("pc", "nobody"))
        .script("t_load", check("pc?", "none at load"))
        .on_module_load("t_load")
        .hook("module.ifo", "Mod_OnClientEntr", "t_client");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1, &[]);
    assert_eq!(texts(&loaded.world), ["none at load", "pc"]);
}

#[test]
fn heartbeats_fire_every_360_ticks_for_objects_and_staggered_for_creatures() {
    let mut m = TestModule::new();
    m.script("t_hb_c", vec![print("creature")])
        .script("t_hb_p", vec![print("placeable")])
        .script("t_hb_m", vec![print("module")])
        .hook("syn_c.utc", "ScriptHeartbeat", "t_hb_c")
        .hook("syn_p.utp", "OnHeartbeat", "t_hb_p")
        .hook("module.ifo", "Mod_OnHeartbeat", "t_hb_m");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1_081, &[]);
    let l = log(&loaded.world);
    // The second placeable has a template of its own, without the hook. The module and the
    // placeable keep 6 s; the creature draws 180..=251 ticks each beat
    // (`heartbeat_period.rs` covers its spread).
    let at = |what: &str| -> Vec<u64> { l.iter().filter(|x| x.1 == what).map(|x| x.0).collect() };
    assert_eq!(at("module"), [360, 720, 1080]);
    assert_eq!(at("placeable"), [360, 720, 1080]);
    let c = at("creature");
    assert!((180..=251).contains(&c[0]), "{c:?}");
    assert!(
        c.windows(2).all(|w| (180..=251).contains(&(w[1] - w[0]))),
        "{c:?}"
    );
    // At tick 360 the module comes first, then the placeable, in handle order.
    let at_360: Vec<&str> = l
        .iter()
        .filter(|x| x.0 == 360 && x.1 != "creature")
        .map(|x| x.1.as_str())
        .collect();
    assert_eq!(at_360, ["module", "placeable"]);
}

#[test]
fn trigger_enter_and_exit_fire_for_the_player_crossing_the_polygon() {
    let mut m = TestModule::new();
    m.script(
        "t_tenter",
        vec![St::If(
            call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
            vec![print("enter pc")],
            vec![print("enter other")],
        )],
    )
    .script(
        "t_texit",
        vec![St::If(
            call("GetIsPC", vec![call("GetExitingObject", vec![])]),
            vec![print("exit pc")],
            vec![print("exit other")],
        )],
    )
    .hook("syn_t.utt", "ScriptOnEnter", "t_tenter")
    .hook("syn_t.utt", "ScriptOnExit", "t_texit");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(
        &mut loaded.world,
        900,
        &[(1, move_player(5_000, 1_500)), (500, move_player(500, 500))],
    );
    assert_eq!(texts(&loaded.world), ["enter pc", "exit pc"]);
    let entered: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::TriggerEntered {
                tick,
                trigger,
                entity,
            } if *trigger == ent(h::TRIGGER) && *entity == ent(h::PLAYER) => Some(tick.0),
            _ => None,
        })
        .collect();
    assert_eq!(entered.len(), 1);
    // The script runs in the tick of the crossing.
    assert_eq!(log(&loaded.world)[0].0, entered[0]);
}

#[test]
fn delay_command_orders_by_due_tick_then_creation() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d("DelayCommand", vec![E::F(1.0), act(vec![print("b")])]),
            d("DelayCommand", vec![E::F(0.5), act(vec![print("a")])]),
            d("DelayCommand", vec![E::F(1.0), act(vec![print("c")])]),
            d("DelayCommand", vec![E::F(0.0), act(vec![print("now")])]),
            print("first"),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 100, &[]);
    assert_eq!(
        log(&loaded.world),
        [
            (1, "first".to_owned()),
            (1, "now".to_owned()),
            (31, "a".to_owned()),
            (61, "b".to_owned()),
            (61, "c".to_owned()),
        ]
    );
    let delayed = runs(&events)
        .into_iter()
        .filter(|r| r.3 == ScriptSource::Delay)
        .count();
    assert_eq!(delayed, 4);
}

#[test]
fn assign_command_runs_after_the_caller_with_the_assignee_as_self() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![
                        d("SetLocalBoolean", vec![E::SelfObj, E::I(3), E::I(1)]),
                        St::If(
                            call("GetIsPC", vec![E::SelfObj]),
                            vec![print("self is pc")],
                            vec![print("self is creature")],
                        ),
                    ]),
                ],
            ),
            print("caller done"),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 1, &[]);
    assert_eq!(texts(&loaded.world), ["caller done", "self is creature"]);
    let st = loaded.world.scripts().unwrap();
    assert_eq!(st.objects[&ent(h::CREATURE)].locals.booleans, 1 << 3);
    assert_eq!(st.module.locals.booleans, 0);
    let r = runs(&events);
    assert_eq!(r[1].2, ScriptObject::Entity(ent(h::CREATURE)));
    assert_eq!(r[1].3, ScriptSource::Assign);
}

/// The module's local number 0, the value the caller and the assigned body
/// share in [`assignment_trace`].
fn g() -> E {
    call("GetLocalNumber", vec![call("GetModule", vec![]), E::I(0)])
}

/// Prints `yes` or `no` by whether the creature's current action is
/// `action`.
fn print_action(action: i32, yes: &str, no: &str) -> St {
    St::If(
        E::EqI(
            Box::new(call("GetCurrentAction", vec![tag("SYN_CREATURE")])),
            Box::new(E::I(action)),
        ),
        vec![print(yes)],
        vec![print(no)],
    )
}

/// Prints `one` or `two` by the shared value.
fn print_g(one: &str, two: &str) -> St {
    St::If(
        E::EqI(Box::new(g()), Box::new(E::I(1))),
        vec![print(one)],
        vec![print(two)],
    )
}

/// The assignment trace: half a second in, the module assigns a body to the
/// creature that reads and changes the shared value from 1 to 2, reads it
/// back itself, and checks it again a second later. With `wait`, the creature
/// is in a five-second `ActionWait` followed by a queued marker. Returns the
/// log and the local booleans of the module and the creature: bit 3 is set
/// by the assigned body on its `OBJECT_SELF`, bits 4 and 5 by the caller
/// right after assigning and in its later callback.
fn assignment_trace(wait: bool) -> (Vec<(u64, String)>, u128, u128) {
    let (action, idle) = if wait { (36, "wait") } else { (65534, "empty") };
    let entry = format!("entry {idle}");
    let exit = format!("exit {idle}");
    let later = format!("later {idle}");
    let mut load = vec![d(
        "SetLocalNumber",
        vec![call("GetModule", vec![]), E::I(0), E::I(1)],
    )];
    if wait {
        load.push(d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![
                    d("ActionWait", vec![E::F(5.0)]),
                    d("ActionDoCommand", vec![act(vec![print("wait end")])]),
                ]),
            ],
        ));
    }
    load.push(d(
        "DelayCommand",
        vec![
            E::F(0.5),
            act(vec![
                d(
                    "AssignCommand",
                    vec![
                        tag("SYN_CREATURE"),
                        act(vec![
                            print_action(action, &entry, "entry other"),
                            print_g("entry 1", "entry 2"),
                            d(
                                "SetLocalNumber",
                                vec![call("GetModule", vec![]), E::I(0), E::I(2)],
                            ),
                            d("SetLocalBoolean", vec![E::SelfObj, E::I(3), E::I(1)]),
                            print_g("exit 1", "exit 2"),
                            print_action(action, &exit, "exit other"),
                        ]),
                    ],
                ),
                print_g("caller 1", "caller 2"),
                d("SetLocalBoolean", vec![E::SelfObj, E::I(4), E::I(1)]),
                d(
                    "DelayCommand",
                    vec![
                        E::F(1.0),
                        act(vec![
                            print_g("later 1", "later 2"),
                            print_action(action, &later, "later other"),
                            d("SetLocalBoolean", vec![E::SelfObj, E::I(5), E::I(1)]),
                        ]),
                    ],
                ),
                print("caller final"),
            ]),
        ],
    ));
    let mut m = TestModule::new();
    m.script("t_load", load).on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 400, &[]);
    let st = loaded.world.scripts().expect("scripts on");
    let module = st.module.locals.booleans;
    let creature = st.objects[&ent(h::CREATURE)].locals.booleans;
    (log(&loaded.world), module, creature)
}

/// ADR-0012 decision 2: the caller reads the old value and reaches its last
/// statement before the assigned body enters on the assignee; its later
/// callback reads the new value, in its own context.
#[test]
fn an_assignment_to_an_idle_creature_enters_after_the_caller_in_its_own_context() {
    let (log, module, creature) = assignment_trace(false);
    let texts: Vec<&str> = log.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(
        texts,
        [
            "caller 1",
            "caller final",
            "entry empty",
            "entry 1",
            "exit 2",
            "exit empty",
            "later 2",
            "later empty",
        ]
    );
    // The caller and the assigned body run in the same tick, the later
    // callback a second after.
    assert_eq!(log[0].0, log[2].0);
    assert_eq!(log[6].0, log[0].0 + 60);
    assert_eq!((module, creature), (0b11_0000, 0b1000));
}

/// An active `ActionWait` on the assignee does not hold back
/// the assigned body (`AssignCommand` does not go through the action queue);
/// the wait is still the current action at entry, at exit and at the
/// caller's later callback, and its end comes last.
#[test]
fn an_assignment_enters_during_the_assignees_active_wait() {
    let (log, module, creature) = assignment_trace(true);
    let texts: Vec<&str> = log.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(
        texts,
        [
            "caller 1",
            "caller final",
            "entry wait",
            "entry 1",
            "exit 2",
            "exit wait",
            "later 2",
            "later wait",
            "wait end",
        ]
    );
    assert_eq!((module, creature), (0b11_0000, 0b1000));
}

/// A zero-delay child of a delayed parent enters
/// after the parent returns, in the same tick, and after a job already due in
/// that tick (an exact tie keeps submission order).
#[test]
fn a_zero_delay_child_of_a_delayed_parent_runs_in_the_same_tick_after_it() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![
                        print("parent entry"),
                        d("DelayCommand", vec![E::F(0.0), act(vec![print("child")])]),
                        print("parent final"),
                    ]),
                ],
            ),
            d("DelayCommand", vec![E::F(0.5), act(vec![print("sibling")])]),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 100, &[]);
    assert_eq!(
        log(&loaded.world),
        [
            (31, "parent entry".to_owned()),
            (31, "parent final".to_owned()),
            (31, "sibling".to_owned()),
            (31, "child".to_owned()),
        ]
    );
    let delayed: Vec<u64> = runs(&events)
        .into_iter()
        .filter(|r| r.3 == ScriptSource::Delay)
        .map(|r| r.0)
        .collect();
    assert_eq!(delayed, [31, 31, 31]);
}

#[test]
fn action_do_command_waits_for_the_move_before_it() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![
                    d(
                        "ActionMoveToObject",
                        vec![
                            call("GetWaypointByTag", vec![s("syn_wp")]),
                            E::I(0),
                            E::F(0.5),
                        ],
                    ),
                    d("ActionDoCommand", vec![act(vec![print("arrived")])]),
                ]),
            ],
        )],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 400, &[]);
    let l = log(&loaded.world);
    assert_eq!(l.len(), 1, "{l:?}");
    let at = l[0].0;
    // The creature walked first.
    let last_move = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EntityMoved {
                tick, entity, to, ..
            } if *entity == ent(h::CREATURE) => Some((tick.0, *to)),
            _ => None,
        })
        .next_back()
        .expect("the creature moved");
    assert!(last_move.0 < at, "moved until {}, ran at {at}", last_move.0);
    let (wp, _) = loaded.world.placement(ent(h::WAYPOINT)).unwrap();
    let dx = (last_move.1.x_mm - wp.x_mm) as i128;
    let dy = (last_move.1.y_mm - wp.y_mm) as i128;
    assert!(dx * dx + dy * dy <= 500 * 500, "stopped within the range");
    assert!(events.iter().any(
        |e| matches!(e, CoreEvent::PathPlanned { entity, .. } if *entity == ent(h::CREATURE))
    ));
}

#[test]
fn clear_all_actions_drops_queued_actions_but_not_delays() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![
                        d("ActionWait", vec![E::F(2.0)]),
                        d("ActionDoCommand", vec![act(vec![print("never")])]),
                        d("DelayCommand", vec![E::F(3.0), act(vec![print("delayed")])]),
                    ]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![d(
                        "AssignCommand",
                        vec![tag("SYN_CREATURE"), act(vec![d("ClearAllActions", vec![])])],
                    )]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 400, &[]);
    assert_eq!(log(&loaded.world), [(181, "delayed".to_owned())]);
}

/// The destruction request leaves the target valid, and the work it queued
/// before its removal is dropped without running.
#[test]
fn stale_handles_are_invalid_and_destroyed_callers_drop_their_continuations() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            St::Local(tag("SYN_PLC")),
            d(
                "AssignCommand",
                vec![
                    E::Var(0),
                    act(vec![d(
                        "DelayCommand",
                        vec![E::F(2.0), act(vec![print("from the destroyed")])],
                    )]),
                ],
            ),
            d("DestroyObject", vec![E::Var(0), E::F(1.0)]),
            d(
                "DelayCommand",
                vec![
                    E::F(1.5),
                    act(vec![St::If(
                        call("GetIsObjectValid", vec![E::Var(0)]),
                        vec![print("alive")],
                        vec![print("stale")],
                    )]),
                ],
            ),
            St::If(
                call("GetIsObjectValid", vec![E::Var(0)]),
                vec![print("valid now")],
                vec![print("invalid now")],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200, &[]);
    assert_eq!(texts(&loaded.world), ["valid now", "stale"]);
    assert!(events.contains(&CoreEvent::EntityDestroyed {
        tick: cotoroid_protocol::Tick(61),
        entity: ent(h::PLC),
    }));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ContinuationDropped {
            reason: DropReason::CallerGone,
            ..
        }
    )));
    let snap = loaded.world.snapshot();
    assert!(snap.entities.iter().all(|e| e.id != ent(h::PLC)));
    assert!(!loaded.world.contains(ent(h::PLC)));
    // The other placeable with the same tag is now the first match.
    assert_eq!(
        loaded.world.scripts().unwrap().tags["syn_plc"],
        vec![ent(h::PLC2)]
    );
    // A handle with another generation is stale too.
    let stale = encode_object(ScriptObject::Entity(EntityId::new(h::CREATURE, 1)));
    assert_eq!(
        decode_object(stale),
        Some(ScriptObject::Entity(EntityId::new(h::CREATURE, 1)))
    );
    assert!(!loaded.world.contains(EntityId::new(h::CREATURE, 1)));
    assert!(decode_object(ObjectId::INVALID).is_none());
}

#[test]
fn the_player_cannot_be_destroyed() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d("DestroyObject", vec![call("GetFirstPC", vec![])])],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 5, &[]);
    assert!(loaded.world.contains(ent(h::PLAYER)));
    assert_eq!(loaded.world.script_stats().unwrap().destroy_refused, 1);
}

#[test]
fn kotor_ii_has_160_booleans_and_32_numbers() {
    // As many as the original saves of each game hold (ADR-0012 amendment 29).
    let mut m = TestModule::new();
    let set = |routine, i| d(routine, vec![E::SelfObj, E::I(i), E::I(1)]);
    let mut body: Vec<St> = [96, 128, 159, 160]
        .map(|i| set("SetLocalBoolean", i))
        .to_vec();
    body.extend([12, 31, 32].map(|i| set("SetLocalNumber", i)));
    body.push(St::If(
        call("GetLocalBoolean", vec![E::SelfObj, E::I(159)]),
        vec![print("159")],
        vec![],
    ));
    body.push(St::If(
        call("GetLocalNumber", vec![E::SelfObj, E::I(31)]),
        vec![print("31")],
        vec![],
    ));
    m.script("t_load", body).on_module_load("t_load");
    let load = |game| {
        let mut manager = m.manager();
        manager.set_game_for_test(game);
        let mut w = load_module_with(
            &manager,
            cotoroid_core::synthetic::SYNTHETIC_MODULE,
            0,
            &LoadOptions {
                scripts: ScriptConfig {
                    mode: ScriptMode::Strict,
                    ..ScriptConfig::default()
                },
            },
        )
        .expect("loads")
        .world;
        run(&mut w, 1, &[]);
        w
    };
    let k2 = load(GameId::K2);
    assert_eq!(texts(&k2), ["159", "31"]);
    let state = k2.scripts().unwrap();
    let l = &state.module.locals;
    let set: Vec<i32> = (0..200).filter(|i| l.boolean(*i)).collect();
    assert_eq!(set, [96, 128, 159]);
    assert_eq!(l.numbers.keys().copied().collect::<Vec<_>>(), [12, 31]);
    assert_eq!(state.stats.local_boolean_out_of_range[&160], 1);
    assert_eq!(state.stats.local_number_out_of_range, 1);
    let k1 = load(GameId::K1);
    assert!(texts(&k1).is_empty());
    let l = &k1.scripts().unwrap().module.locals;
    assert_eq!((l.booleans, l.booleans_high, l.numbers.len()), (0, 0, 0));
}

#[test]
fn globals_and_locals_round_trip_with_declared_ranges() {
    let mut m = TestModule::new();
    let eq = |a: E, b: i32| E::EqI(Box::new(a), Box::new(E::I(b)));
    m.script(
        "t_load",
        vec![
            d("SetGlobalNumber", vec![s("SYN_NUM"), E::I(300)]),
            d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)]),
            d("SetGlobalString", vec![s("syn_text"), s("hello")]),
            d("SetGlobalNumber", vec![s("not_declared"), E::I(5)]),
            d("SetLocalNumber", vec![E::SelfObj, E::I(7), E::I(-1)]),
            d("SetLocalNumber", vec![E::SelfObj, E::I(8), E::I(9)]),
            d("SetLocalBoolean", vec![E::SelfObj, E::I(95), E::I(1)]),
            d("SetLocalBoolean", vec![E::SelfObj, E::I(96), E::I(1)]),
            St::If(
                eq(call("GetGlobalNumber", vec![s("syn_num")]), 44),
                vec![print("number wrapped to 44")],
                vec![],
            ),
            St::If(
                call("GetGlobalBoolean", vec![s("syn_flag")]),
                vec![print("flag set")],
                vec![],
            ),
            St::If(
                eq(call("GetGlobalNumber", vec![s("not_declared")]), 0),
                vec![print("undeclared reads 0")],
                vec![],
            ),
            St::If(
                eq(call("GetLocalNumber", vec![E::SelfObj, E::I(7)]), -1),
                vec![print("local -1")],
                vec![],
            ),
            St::If(
                call("GetLocalBoolean", vec![E::SelfObj, E::I(95)]),
                vec![print("bool 95")],
                vec![],
            ),
            St::If(
                call("GetLocalBoolean", vec![E::SelfObj, E::I(96)]),
                vec![print("bool 96?")],
                vec![],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    assert_eq!(loaded.report.scripts.globals["number"], 1);
    assert_eq!(loaded.report.scripts.globals["string"], 1);
    run(&mut loaded.world, 1, &[]);
    assert_eq!(
        texts(&loaded.world),
        [
            "number wrapped to 44",
            "flag set",
            "undeclared reads 0",
            "local -1",
            "bool 95"
        ]
    );
    let st = loaded.world.scripts().unwrap();
    assert_eq!(st.globals.numbers["syn_num"], 44);
    assert_eq!(
        st.globals.strings["syn_text"].as_bytes(),
        b"hello",
        "the catalogue name is lowercased"
    );
    assert_eq!(st.globals.undeclared["not_declared"], 2);
    assert_eq!(st.module.locals.numbers[&7], -1);
    assert_eq!(st.module.locals.booleans, 1 << 95);
    let stats = &st.stats;
    assert_eq!(stats.global_number_wrapped, 1);
    assert_eq!(stats.local_number_out_of_range, 1);
    assert_eq!(stats.local_boolean_out_of_range[&96], 2);
}

#[test]
fn strict_mode_aborts_on_unimplemented_routines_and_fallback_continues() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            print("before"),
            d("TestNotImplemented", vec![E::I(1)]),
            print("after"),
        ],
    )
    .on_module_load("t_load");
    let mut strict = m.load(ScriptMode::Strict);
    let ev = run(&mut strict.world, 1, &[]);
    assert_eq!(texts(&strict.world), ["before"]);
    let r = runs(&ev);
    assert!(
        matches!(&r[0].4, ScriptOutcome::Aborted { kind, .. } if kind == "unbound_action"),
        "{r:?}"
    );
    let mut fallback = m.load(ScriptMode::Fallback);
    let ev = run(&mut fallback.world, 1, &[]);
    assert_eq!(texts(&fallback.world), ["before", "after"]);
    assert!(ev.contains(&CoreEvent::ScriptActionUnimplemented {
        tick: cotoroid_protocol::Tick(1),
        script: "t_load".into(),
        routine: "TestNotImplemented".into(),
    }));
    let stats = fallback.world.script_stats().unwrap();
    assert_eq!(stats.fallback_by_routine["TestNotImplemented"], 1);
    assert_eq!(stats.implemented_calls, 2);
}

#[test]
fn a_continuation_passed_to_an_unimplemented_routine_is_counted_as_lost() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d("TestTakesAction", vec![act(vec![print("never")])])],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Fallback);
    run(&mut loaded.world, 10, &[]);
    assert!(texts(&loaded.world).is_empty());
    assert_eq!(
        loaded.world.script_stats().unwrap().continuations_dropped["unimplemented_routine"],
        1
    );
}

#[test]
fn per_script_budget_stops_an_endless_script() {
    let mut m = TestModule::new();
    m.script("t_load", vec![print("start"), St::Forever])
        .on_module_load("t_load");
    let mut loaded = m.load_with(ScriptConfig {
        mode: ScriptMode::Strict,
        script_instructions: 1_000,
        ..ScriptConfig::default()
    });
    let ev = run(&mut loaded.world, 1, &[]);
    assert_eq!(runs(&ev)[0].4, ScriptOutcome::BudgetExhausted);
    assert_eq!(loaded.world.script_stats().unwrap().budget_exhausted, 1);
}

#[test]
fn per_tick_budget_defers_due_work_in_order() {
    let mut m = TestModule::new();
    let mut body = Vec::new();
    for i in 0..6 {
        body.push(d(
            "DelayCommand",
            vec![E::F(1.0), act(vec![print(&format!("job {i}"))])],
        ));
    }
    m.script("t_load", body).on_module_load("t_load");
    let mut loaded = m.load_with(ScriptConfig {
        mode: ScriptMode::Strict,
        tick_instructions: 1,
        ..ScriptConfig::default()
    });
    let ev = run(&mut loaded.world, 70, &[]);
    let l = log(&loaded.world);
    let order: Vec<&str> = l.iter().map(|x| x.1.as_str()).collect();
    assert_eq!(
        order,
        ["job 0", "job 1", "job 2", "job 3", "job 4", "job 5"]
    );
    let ticks: Vec<u64> = l.iter().map(|x| x.0).collect();
    assert_eq!(ticks, [61, 62, 63, 64, 65, 66], "one run per tick");
    let hits: Vec<u32> = ev
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptBudgetHit { deferred, .. } => Some(*deferred),
            _ => None,
        })
        .collect();
    assert_eq!(hits, [5, 4, 3, 2, 1]);
}

#[test]
fn signal_event_runs_user_defined_synchronously_with_the_number() {
    let mut m = TestModule::new();
    let eq = |a: E, b: i32| E::EqI(Box::new(a), Box::new(E::I(b)));
    m.script(
        "t_ud",
        vec![St::If(
            eq(call("GetUserDefinedEventNumber", vec![]), 7),
            vec![print("ud 7")],
            vec![print("ud other")],
        )],
    )
    .script(
        "t_load",
        vec![
            print("before"),
            d(
                "SignalEvent",
                vec![tag("SYN_CREATURE"), call("EventUserDefined", vec![E::I(7)])],
            ),
            print("after"),
        ],
    )
    .hook("syn_c.utc", "ScriptUserDefine", "t_ud")
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let ev = run(&mut loaded.world, 1, &[]);
    assert_eq!(texts(&loaded.world), ["before", "ud 7", "after"]);
    let r = runs(&ev);
    // The nested run ends (and is reported) first.
    assert_eq!(r[0].1, "t_ud");
    assert_eq!(r[0].2, ScriptObject::Entity(ent(h::CREATURE)));
    assert_eq!(r[0].3, ScriptSource::Hook(ScriptHook::UserDefined));
}

#[test]
fn signal_loops_stop_at_the_nesting_limit() {
    let mut m = TestModule::new();
    m.script(
        "t_ud",
        vec![
            print("ud"),
            d(
                "SignalEvent",
                vec![E::SelfObj, call("EventUserDefined", vec![E::I(1)])],
            ),
        ],
    )
    .script(
        "t_load",
        vec![d(
            "SignalEvent",
            vec![tag("SYN_CREATURE"), call("EventUserDefined", vec![E::I(1)])],
        )],
    )
    .hook("syn_c.utc", "ScriptUserDefine", "t_ud")
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let ev = run(&mut loaded.world, 1, &[]);
    // The load script is level 1; seven nested user-defined runs fit.
    assert_eq!(texts(&loaded.world).len(), 7);
    assert!(ev.iter().any(|e| matches!(
        e,
        CoreEvent::ContinuationDropped {
            reason: DropReason::NestingLimit,
            ..
        }
    )));
}

#[test]
fn nested_fan_out_stops_at_the_tick_budget() {
    // Each user-defined run signals itself twice: 2^0 + ... + 2^6 = 127 runs
    // under the nesting limit alone. A spent tick budget refuses the rest.
    let signal = || {
        d(
            "SignalEvent",
            vec![E::SelfObj, call("EventUserDefined", vec![E::I(1)])],
        )
    };
    let mut m = TestModule::new();
    m.script("t_ud", vec![print("ud"), signal(), signal()])
        .script(
            "t_load",
            vec![d(
                "SignalEvent",
                vec![tag("SYN_CREATURE"), call("EventUserDefined", vec![E::I(1)])],
            )],
        )
        .hook("syn_c.utc", "ScriptUserDefine", "t_ud")
        .on_module_load("t_load");
    let unbounded = {
        let mut loaded = m.load(ScriptMode::Strict);
        run(&mut loaded.world, 1, &[]);
        texts(&loaded.world).len()
    };
    assert_eq!(unbounded, 127);
    let mut loaded = m.load_with(ScriptConfig {
        mode: ScriptMode::Strict,
        tick_instructions: 200,
        ..ScriptConfig::default()
    });
    let ev = run(&mut loaded.world, 1, &[]);
    let ran = texts(&loaded.world).len();
    assert!(ran > 0 && ran < unbounded, "{ran}");
    assert!(ev.iter().any(|e| matches!(
        e,
        CoreEvent::ContinuationDropped {
            reason: DropReason::TickBudget,
            ..
        }
    )));
    assert!(loaded.world.script_stats().unwrap().continuations_dropped["tick_budget"] > 0);
}

/// How a script puts work off for no time.
#[derive(Clone, Copy)]
enum ZeroDelay {
    /// `DelayCommand(0.0, ...)`.
    Delay,
    /// `AssignCommand(OBJECT_SELF, ...)`.
    Assign,
}

impl ZeroDelay {
    fn queue(self, body: Vec<St>) -> St {
        match self {
            ZeroDelay::Delay => d("DelayCommand", vec![E::F(0.0), act(body)]),
            ZeroDelay::Assign => d("AssignCommand", vec![E::SelfObj, act(body)]),
        }
    }
}

/// A user-defined event that signals itself again with no delay (`how`),
/// `fan` times. Each signal comes from a fresh run, so the nesting limit never
/// applies. The module-load script also queues 0.5 s of other work.
fn endless_signals_with(how: ZeroDelay, fan: usize) -> TestModule {
    let mut m = TestModule::new();
    let signal = |to: E| {
        d(
            "SignalEvent",
            vec![to, call("EventUserDefined", vec![E::I(1)])],
        )
    };
    m.script(
        "t_ud",
        (0..fan)
            .map(|_| how.queue(vec![signal(E::SelfObj)]))
            .collect(),
    )
    .script(
        "t_load",
        vec![
            signal(tag("SYN_CREATURE")),
            d(
                "DelayCommand",
                vec![E::F(0.5), act(vec![print("other work")])],
            ),
        ],
    )
    .hook("syn_c.utc", "ScriptUserDefine", "t_ud")
    .on_module_load("t_load");
    m
}

fn endless_signals() -> TestModule {
    endless_signals_with(ZeroDelay::Delay, 1)
}

/// Continuations that ran in each of `ticks` ticks.
fn continuations_per_tick(world: &mut World, ticks: u64) -> Vec<u64> {
    let mut out = Vec::new();
    let mut before = world.script_stats().expect("scripts on").continuations_run;
    for _ in 0..ticks {
        run(world, 1, &[]);
        let now = world.script_stats().expect("scripts on").continuations_run;
        out.push(now - before);
        before = now;
    }
    out
}

/// What one tick's chain of zero-delay work runs: the job that starts it
/// (a hook, 0 hops) and the continuations of hops 1 to the limit, then one
/// job put off; the put-off job starts the next tick's chain.
const HOPS: u64 = cotoroid_core::script::MAX_ZERO_DELAY_HOPS as u64;

/// The continuations of the endless loop in each of `ticks` ticks: the limit
/// in tick 1, one more in each later tick (the job put off), and the 0.5 s
/// work of the module-load script on tick 31.
fn expected_per_tick(ticks: usize) -> Vec<u64> {
    (1..=ticks)
        .map(|t| match t {
            1 => HOPS,
            31 => HOPS + 2,
            _ => HOPS + 1,
        })
        .collect()
}

#[test]
fn an_endless_zero_delay_loop_runs_a_bounded_chain_each_tick_and_starves_nothing() {
    // A zero delay is not a yield to the next tick (docs/kb, script-vm), so a
    // chain of them runs on within its tick, up to the hop limit; the next
    // link waits for the next tick and the chain goes on from there.
    let mut loaded = endless_signals().load(ScriptMode::Strict);
    let per_tick = continuations_per_tick(&mut loaded.world, 60);
    // Tick 1: the hook and the hops 1..=limit. Every later tick: the job put
    // off (0 hops) and the hops 1..=limit after it.
    assert_eq!(per_tick, expected_per_tick(60), "{per_tick:?}");
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.tick_budget_hits, 0, "the budget is not what holds it");
    assert!(
        stats.max_tick_instructions < 2 * 131_071,
        "far from the budget"
    );
    assert_eq!(stats.zero_delay_put_off, 60);
    assert!(stats.continuations_dropped.is_empty());
    // Work of another script still runs, on its own tick.
    let l = texts(&loaded.world);
    assert_eq!(l, ["other work"], "{l:?}");
    let when: Vec<u64> = log(&loaded.world)
        .into_iter()
        .filter(|(_, t)| t == "other work")
        .map(|(tick, _)| tick)
        .collect();
    assert_eq!(when, [31]);
}

#[test]
fn an_endless_loop_through_assign_command_is_held_the_same_way() {
    let m = endless_signals_with(ZeroDelay::Assign, 1);
    let mut loaded = m.load(ScriptMode::Strict);
    let per_tick = continuations_per_tick(&mut loaded.world, 40);
    assert_eq!(per_tick, expected_per_tick(40), "{per_tick:?}");
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.tick_budget_hits, 0);
    assert_eq!(stats.zero_delay_put_off, 40);
    assert!(stats.runs_by_source["assign"] > 40 * HOPS);
    assert_eq!(texts(&loaded.world), ["other work"]);
}

#[test]
fn the_budget_still_holds_a_loop_the_hop_limit_lets_through() {
    // The tick budget is the second line of defence: with room for only a few
    // runs, the chain is cut by it, and the work waits for the next tick.
    let budget = 50;
    let mut loaded = endless_signals().load_with(ScriptConfig {
        mode: ScriptMode::Strict,
        tick_instructions: budget,
        ..ScriptConfig::default()
    });
    let mut hits = 0;
    for tick in 1..=60 {
        let ev = run(&mut loaded.world, 1, &[]);
        let hit = ev.iter().find_map(|e| match e {
            CoreEvent::ScriptBudgetHit { deferred, .. } => Some(*deferred),
            _ => None,
        });
        assert!(hit.is_none_or(|n| n <= 2), "tick {tick}: {hit:?}");
        hits += u32::from(hit.is_some());
    }
    assert!(hits > 50, "the budget cut only {hits} ticks");
    let stats = loaded.world.script_stats().unwrap();
    assert!(
        stats.max_tick_instructions < budget + 2 * stats.max_run_instructions,
        "{} in one tick",
        stats.max_tick_instructions
    );
    let l = log(&loaded.world);
    assert!(
        l.iter()
            .any(|(t, x)| x == "other work" && (31..=32).contains(t))
    );
}

/// A chain of `depth` zero-delay hops from the module-load script: hop `i`
/// prints `h<i>` and queues hop `i + 1`.
fn chain_module(depth: u64, how: ZeroDelay) -> TestModule {
    fn hop(i: u64, depth: u64, how: ZeroDelay) -> Vec<St> {
        let mut body = vec![print(&format!("h{i}"))];
        if i < depth {
            body.push(how.queue(hop(i + 1, depth, how)));
        }
        body
    }
    let mut m = TestModule::new();
    m.script("t_load", hop(0, depth, how))
        .on_module_load("t_load");
    m
}

#[test]
fn a_chain_of_exactly_the_limit_finishes_in_its_tick_and_the_next_hop_waits() {
    for how in [ZeroDelay::Delay, ZeroDelay::Assign] {
        let m = chain_module(HOPS + 3, how);
        let mut loaded = m.load(ScriptMode::Strict);
        run(&mut loaded.world, 3, &[]);
        let l = log(&loaded.world);
        let at = |tick: u64| -> Vec<&str> {
            l.iter()
                .filter(|(t, x)| *t == tick && !x.starts_with("warning"))
                .map(|(_, x)| x.as_str())
                .collect()
        };
        // Hops 0..=limit in tick 1, the rest (a fresh chain from the put-off
        // hop) in tick 2, in order and with nothing lost.
        let first: Vec<String> = (0..=HOPS).map(|i| format!("h{i}")).collect();
        let second: Vec<String> = (HOPS + 1..=HOPS + 3).map(|i| format!("h{i}")).collect();
        assert_eq!(at(1), first);
        assert_eq!(at(2), second);
        assert!(at(3).is_empty());
        assert_eq!(loaded.world.script_stats().unwrap().zero_delay_put_off, 1);
        // Exactly the limit: nothing is put off.
        let mut exact = chain_module(HOPS, how).load(ScriptMode::Strict);
        run(&mut exact.world, 3, &[]);
        let all: Vec<String> = (0..=HOPS).map(|i| format!("h{i}")).collect();
        let got: Vec<(u64, String)> = log(&exact.world);
        assert_eq!(got, all.iter().map(|x| (1, x.clone())).collect::<Vec<_>>());
        assert_eq!(exact.world.script_stats().unwrap().zero_delay_put_off, 0);
    }
}

#[test]
fn a_chain_one_hop_past_the_limit_is_put_off_once_and_written_to_the_log() {
    let m = chain_module(HOPS + 1, ZeroDelay::Delay);
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 3, &[]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.zero_delay_put_off, 1);
    let warnings: Vec<_> = log(&loaded.world)
        .into_iter()
        .filter(|(_, x)| x.starts_with("warning: script t_load put off"))
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].0, 1);
    assert!(
        warnings[0]
            .1
            .contains(&format!("more than {HOPS} zero-delay hops"))
    );
}

#[test]
fn the_put_off_warning_is_written_once_per_script_however_often_it_happens() {
    let mut loaded = endless_signals().load(ScriptMode::Strict);
    run(&mut loaded.world, 50, &[]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.zero_delay_put_off, 50);
    let warnings: Vec<_> = log(&loaded.world)
        .into_iter()
        .filter(|(_, x)| x.starts_with("warning: script") && x.contains("put off"))
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].0, 1);
    // The script is named: the continuation the hop limit put off came from t_ud.
    assert!(warnings[0].1.contains("script t_ud"), "{warnings:?}");
}

#[test]
fn a_fan_out_of_zero_delay_work_is_still_bounded() {
    // Every run queues two more: the hop limit bounds the tree of one tick,
    // the tick budget bounds what the put-off jobs may do on later ticks.
    let budget = 20_000;
    let m = endless_signals_with(ZeroDelay::Delay, 2);
    let mut loaded = m.load_with(ScriptConfig {
        mode: ScriptMode::Strict,
        tick_instructions: budget,
        ..ScriptConfig::default()
    });
    let per_tick = continuations_per_tick(&mut loaded.world, 12);
    // Tick 1 is the tree of the limit's depth, at most 2^(limit+1) - 2 nodes.
    assert!(per_tick[0] <= (2u64 << HOPS) - 2, "{per_tick:?}");
    let stats = loaded.world.script_stats().unwrap();
    assert!(stats.zero_delay_put_off > 0);
    assert!(
        stats.max_tick_instructions < budget + 2 * stats.max_run_instructions,
        "{} in one tick",
        stats.max_tick_instructions
    );
}

#[test]
fn tag_lookups_ignore_case_count_nth_and_exclude_the_origin_for_nearest() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            St::If(
                call(
                    "GetIsObjectValid",
                    vec![call("GetObjectByTag", vec![s("syn_plc"), E::I(1)])],
                ),
                vec![print("second plc")],
                vec![],
            ),
            St::If(
                call(
                    "GetIsObjectValid",
                    vec![call("GetObjectByTag", vec![s("syn_plc"), E::I(2)])],
                ),
                vec![print("third plc?")],
                vec![],
            ),
            // The nearest SYN_PLC to the first placeable is the other one.
            d(
                "AssignCommand",
                vec![
                    call("GetNearestObjectByTag", vec![s("SYN_PLC"), tag("SYN_PLC")]),
                    act(vec![d(
                        "SetLocalBoolean",
                        vec![E::SelfObj, E::I(1), E::I(1)],
                    )]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1, &[]);
    assert_eq!(texts(&loaded.world), ["second plc"]);
    let st = loaded.world.scripts().unwrap();
    assert_eq!(st.objects[&ent(h::PLC2)].locals.booleans, 1 << 1);
    assert_eq!(st.objects[&ent(h::PLC)].locals.booleans, 0);
    assert_eq!(
        st.stats.tag_case_mismatches, 1,
        "only the lowercase lookup that matched"
    );
}

#[test]
fn an_empty_tag_finds_the_player_for_any_nth() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d(
                "AssignCommand",
                vec![
                    call("GetObjectByTag", vec![s(""), E::I(0)]),
                    act(vec![d(
                        "SetLocalBoolean",
                        vec![E::SelfObj, E::I(1), E::I(1)],
                    )]),
                ],
            ),
            d(
                "AssignCommand",
                vec![
                    call("GetObjectByTag", vec![s(""), E::I(3)]),
                    act(vec![d(
                        "SetLocalBoolean",
                        vec![E::SelfObj, E::I(2), E::I(1)],
                    )]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1, &[]);
    let player = loaded.world.player().expect("a player");
    let st = loaded.world.scripts().unwrap();
    assert_eq!(st.objects[&player].locals.booleans, (1 << 1) | (1 << 2));
    assert_eq!(st.stats.tag_case_mismatches, 0);
}

#[test]
fn not_commandable_refuses_actions_clears_and_player_moves() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d("SetCommandable", vec![E::I(0), call("GetFirstPC", vec![])]),
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![
                        d("ActionDoCommand", vec![act(vec![print("refused")])]),
                        d("ClearAllActions", vec![]),
                    ]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let ev = run(&mut loaded.world, 10, &[(5, move_player(1_500, 1_500))]);
    assert!(texts(&loaded.world).is_empty());
    assert_eq!(
        loaded.world.script_stats().unwrap().refused_uncommandable,
        2
    );
    assert!(ev.iter().any(|e| matches!(
        e,
        CoreEvent::CommandResult {
            outcome: CommandOutcome::Rejected(RejectReason::NotCommandable),
            ..
        }
    )));
}

/// `SYN_CREATURE` made uncommandable, then told `orders` by `AssignCommand`.
fn told_while_uncommandable(orders: Vec<St>, ticks: u64) -> World {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d("SetCommandable", vec![E::I(0), tag("SYN_CREATURE")]),
            d("AssignCommand", vec![tag("SYN_CREATURE"), act(orders)]),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, ticks, &[]);
    loaded.world
}

fn waypoint() -> E {
    call("GetWaypointByTag", vec![s("SYN_WP")])
}

#[test]
fn an_uncommandable_creature_refuses_every_jump() {
    // The clear and the jump of the surrendered creature are both refused: it
    // keeps the place and facing it fell with (ADR-0012 amendment 28).
    let still = TestModule::new()
        .load(ScriptMode::Strict)
        .world
        .placement(ent(h::CREATURE))
        .unwrap();
    let at = || call("GetLocation", vec![waypoint()]);
    let jumps: [(&str, E); 4] = [
        ("ActionJumpToLocation", at()),
        ("JumpToLocation", at()),
        ("ActionJumpToObject", waypoint()),
        ("JumpToObject", waypoint()),
    ];
    for (routine, goal) in jumps {
        let w = told_while_uncommandable(
            vec![d("ClearAllActions", vec![]), d(routine, vec![goal])],
            3,
        );
        assert_eq!(w.placement(ent(h::CREATURE)).unwrap(), still, "{routine}");
        assert_eq!(
            w.script_stats().unwrap().refused_uncommandable,
            2,
            "{routine}: the clear and the jump"
        );
    }
}

#[test]
fn an_uncommandable_creature_takes_a_move_to_a_point_only() {
    let at = || call("GetLocation", vec![waypoint()]);
    for (routine, goal, refused) in [
        ("ActionMoveToLocation", at(), 0),
        ("ActionForceMoveToLocation", at(), 0),
        ("ActionMoveToObject", waypoint(), 1),
        ("ActionForceMoveToObject", waypoint(), 1),
    ] {
        let w = told_while_uncommandable(vec![d(routine, vec![goal])], 3);
        assert_eq!(
            w.script_stats().unwrap().refused_uncommandable,
            refused,
            "{routine}"
        );
        let queued = w.scripts().unwrap().objects[&ent(h::CREATURE)]
            .actions
            .len();
        assert_eq!(queued, usize::from(refused == 0), "{routine}");
    }
}

#[test]
fn facing_and_jumps_change_the_snapshot() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![
                    d("SetFacing", vec![E::F(0.0)]),
                    d(
                        "ActionJumpToObject",
                        vec![call("GetWaypointByTag", vec![s("SYN_WP")])],
                    ),
                ]),
            ],
        )],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let before = loaded.world.placement(ent(h::CREATURE)).unwrap();
    run(&mut loaded.world, 1, &[]);
    let (_, f) = loaded.world.placement(ent(h::CREATURE)).unwrap();
    assert_eq!(f, Facing(49_152), "0 degrees is east");
    let ev = run(&mut loaded.world, 1, &[]);
    let (wp, wf) = loaded.world.placement(ent(h::WAYPOINT)).unwrap();
    let (p, f) = loaded.world.placement(ent(h::CREATURE)).unwrap();
    assert_eq!((p.x_mm, p.y_mm), (wp.x_mm, wp.y_mm));
    assert_eq!(f, wf, "a jump to an object takes its facing");
    assert!(ev.contains(&CoreEvent::EntityMoved {
        tick: cotoroid_protocol::Tick(2),
        entity: ent(h::CREATURE),
        from: before.0,
        to: p,
    }));
}

#[test]
fn locations_and_distances_cross_the_float_boundary_by_quantisation() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            // Jump the player to the waypoint's location (position and
            // facing), through a location value.
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d(
                        "JumpToLocation",
                        vec![call(
                            "GetLocation",
                            vec![call("GetWaypointByTag", vec![s("syn_wp")])],
                        )],
                    )]),
                ],
            ),
            d("SetPlotFlag", vec![tag("SYN_DOOR"), E::I(1)]),
            d("SetLocked", vec![tag("SYN_DOOR"), E::I(1)]),
            d("SetMinOneHP", vec![tag("SYN_CREATURE"), E::I(1)]),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1, &[]);
    let (wp, wf) = loaded.world.placement(ent(h::WAYPOINT)).unwrap();
    let (p, f) = loaded.world.placement(ent(h::PLAYER)).unwrap();
    assert_eq!((p, f), (wp, wf));
    let st = loaded.world.scripts().unwrap();
    assert!(st.objects[&ent(h::DOOR)].plot && st.objects[&ent(h::DOOR)].locked);
    // A creature's flags live in its sheet (ADR-0019 decision 3).
    assert!(loaded.world.sheet(ent(h::CREATURE)).unwrap().min_one_hp);
}

fn busy_module() -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "t_hb",
        vec![
            d("ClearAllActions", vec![]),
            d(
                "ActionMoveToObject",
                vec![
                    call("GetWaypointByTag", vec![s("SYN_WP")]),
                    E::I(0),
                    E::F(0.5),
                ],
            ),
            d("ActionWait", vec![E::F(0.25)]),
            d(
                "ActionDoCommand",
                vec![act(vec![d(
                    "SignalEvent",
                    vec![E::SelfObj, call("EventUserDefined", vec![E::I(2)])],
                )])],
            ),
        ],
    )
    .script(
        "t_ud",
        vec![d(
            "ActionJumpToObject",
            vec![call("GetNearestObjectByTag", vec![s("SYN_PLC")])],
        )],
    )
    .script("t_trig", vec![print("trigger")])
    .hook("syn_c.utc", "ScriptHeartbeat", "t_hb")
    .hook("syn_c.utc", "ScriptUserDefine", "t_ud")
    .hook("syn_t.utt", "ScriptOnEnter", "t_trig");
    m
}

#[test]
fn reloading_and_cloning_give_the_same_hash() {
    let m = busy_module();
    let commands = [
        (1, move_player(5_000, 1_500)),
        (900, move_player(500, 3_500)),
    ];
    let mut hashes = Vec::new();
    for _ in 0..2 {
        let mut loaded = m.load(ScriptMode::Fallback);
        let ev = run(&mut loaded.world, 1_500, &commands);
        hashes.push(determinism_hash(&ev, &loaded.world.snapshot()).unwrap());
    }
    assert_eq!(hashes[0], hashes[1]);
    // A clone taken mid-run continues identically.
    let mut a = m.load(ScriptMode::Fallback).world;
    run(&mut a, 700, &commands);
    let mut b = a.clone();
    let ea = run(&mut a, 800, &commands);
    let eb = run(&mut b, 800, &commands);
    assert_eq!(ea, eb);
    assert_eq!(a.snapshot(), b.snapshot());
    // Scripts did something.
    let stats = a.script_stats().unwrap();
    assert!(stats.runs > 4, "{stats:?}");
}

#[test]
fn script_events_carry_no_floats() {
    let m = busy_module();
    let mut loaded = m.load(ScriptMode::Fallback);
    let ev = run(&mut loaded.world, 800, &[(1, move_player(5_000, 1_500))]);
    let json = serde_json::to_string(&ev).unwrap();
    assert!(
        !json.contains('.'),
        "events are integers and names only (ADR-0006)"
    );
}

/// `SetGlobalLocation` keeps a place under a name (case-folded), the next
/// `GetGlobalLocation` gives it back to jump to, and a name never stored
/// gives the empty location (ADR-0012 amendment 9).
#[test]
fn a_global_location_keeps_the_place_a_script_stored() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d(
                "SetGlobalLocation",
                vec![
                    s("Syn_Place"),
                    call(
                        "GetLocation",
                        vec![call("GetWaypointByTag", vec![s("syn_wp")])],
                    ),
                ],
            ),
            // The empty location is not a place: it does not replace it.
            d(
                "SetGlobalLocation",
                vec![
                    s("syn_place"),
                    call("GetGlobalLocation", vec![s("never_stored")]),
                ],
            ),
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d(
                        "JumpToLocation",
                        vec![call("GetGlobalLocation", vec![s("SYN_PLACE")])],
                    )]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1, &[]);
    let (wp, wf) = loaded.world.placement(ent(h::WAYPOINT)).unwrap();
    assert_eq!(loaded.world.placement(ent(h::PLAYER)).unwrap(), (wp, wf));
    let st = loaded.world.scripts().unwrap();
    assert_eq!(st.globals.locations.len(), 1);
    assert!(st.globals.locations.contains_key("syn_place"));
    // Nothing stored: nothing written to a save.
    let json = serde_json::to_string(
        &TestModule::new()
            .load(ScriptMode::Strict)
            .world
            .scripts()
            .unwrap()
            .globals,
    )
    .unwrap();
    assert!(!json.contains("locations"), "{json}");
}

/// A trigger script that tests `GetIsPC(GetEnteringObject())`, crossed by
/// the creature after a jump: a party member when `join`.
fn creature_crosses_the_trigger(join: bool) -> Vec<String> {
    let mut m = TestModule::new();
    let jump = d(
        "DelayCommand",
        vec![
            E::F(0.5),
            act(vec![d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![d(
                        "JumpToLocation",
                        vec![call("Location", vec![E::V(5.0, 1.5, 0.0), E::F(0.0)])],
                    )]),
                ],
            )]),
        ],
    );
    let mut load = Vec::new();
    if join {
        load.push(d(
            "AddToParty",
            vec![tag("SYN_CREATURE"), call("GetFirstPC", vec![])],
        ));
    }
    load.push(jump);
    m.script(
        "t_tenter",
        vec![St::If(
            call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
            vec![print("enter pc")],
            vec![print("enter other")],
        )],
    )
    .script("t_load", load)
    .hook("syn_t.utt", "ScriptOnEnter", "t_tenter")
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 120, &[]);
    texts(&loaded.world)
}

/// (ADR-0027 amendment 21) A trigger's `OnEnter` runs for each
/// creature that crosses it, and `GetIsPC(GetEnteringObject())` inside it is
/// true only for the controlled leader: a party member that follows and a
/// creature outside the party both answer false; the leader answers true.
#[test]
fn a_follower_entering_a_trigger_is_not_the_player_in_its_on_enter() {
    assert_eq!(creature_crosses_the_trigger(true), ["enter other"]);
    assert_eq!(creature_crosses_the_trigger(false), ["enter other"]);

    let mut m = TestModule::new();
    m.script("t_tenter", vec![entrant_check("enter pc", "enter other")])
        .hook("syn_t.utt", "ScriptOnEnter", "t_tenter");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 200, &[(1, move_player(5_000, 1_500))]);
    assert_eq!(texts(&loaded.world), ["enter pc"]);
}

/// `if (GetIsPC(GetEnteringObject())) print(yes) else print(no)`.
fn entrant_check(yes: &str, no: &str) -> St {
    St::If(
        call("GetIsPC", vec![call("GetEnteringObject", vec![])]),
        vec![print(yes)],
        vec![print(no)],
    )
}

/// (ADR-0012 amendment 25, provisional) A trigger's `OnEnter` that hands its
/// entrant check to later work: a `DelayCommand` running `ExecuteScript` on
/// the trigger (the shape of a released mod's Leviathan prison script), a
/// plain `DelayCommand` and an `AssignCommand` all read the player.
#[test]
fn a_trigger_continuation_reads_the_entrant() {
    let mut m = TestModule::new();
    m.script(
        "t_inner",
        vec![entrant_check("executed pc", "executed none")],
    )
    .script(
        "t_tenter",
        vec![
            d(
                "DelayCommand",
                vec![
                    E::F(0.25),
                    act(vec![d("ExecuteScript", vec![s("t_inner"), E::SelfObj])]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![entrant_check("delayed pc", "delayed none")]),
                ],
            ),
            d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![entrant_check("assigned pc", "assigned none")]),
                ],
            ),
        ],
    )
    .hook("syn_t.utt", "ScriptOnEnter", "t_tenter");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 200, &[(1, move_player(5_000, 1_500))]);
    let mut got = texts(&loaded.world);
    got.sort();
    assert_eq!(got, ["assigned pc", "delayed pc", "executed pc"]);
}
