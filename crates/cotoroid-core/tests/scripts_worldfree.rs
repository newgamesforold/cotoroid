// SPDX-License-Identifier: GPL-3.0-or-later

//! The core as the VM's host answers the world-free engine actions of
//! `cotoroid-ncs`, and animation actions take time (ADR-0012 amendment 1).
//! Synthetic module, hand-assembled scripts, a synthetic `nwscript.nss`.

use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::script::{ScriptConfig, ScriptEngine, ScriptMode};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{CoreEvent, EntityId, ScriptOutcome, Tick};
use scripts_common::{E, NSS, St, TestModule, act, call, d, h, print, s, tag};

fn ent(i: u32) -> EntityId {
    EntityId::new(i, 0)
}

fn run(world: &mut World, ticks: u64) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        let (e, _) = world.step(&[]);
        events.extend(e);
    }
    events
}

fn log(world: &World) -> Vec<(u64, String)> {
    world.scripts().expect("scripts on").log.clone()
}

fn texts(world: &World) -> Vec<String> {
    log(world).into_iter().map(|(_, t)| t).collect()
}

/// `PrintString(IntToString(<expr>))`.
fn print_int(e: E) -> St {
    d("PrintString", vec![call("IntToString", vec![e])])
}

#[derive(Debug, PartialEq)]
struct Anim {
    tick: u64,
    entity: EntityId,
    name: String,
    looping: bool,
    speed_milli: u32,
    ticks: Option<u64>,
}

fn animations(events: &[CoreEvent]) -> Vec<Anim> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                tick,
                entity,
                animation,
                looping,
                speed_milli,
                ticks,
            } => Some(Anim {
                tick: tick.0,
                entity: *entity,
                name: animation.clone(),
                looping: *looping,
                speed_milli: *speed_milli,
                ticks: *ticks,
            }),
            _ => None,
        })
        .collect()
}

fn synthetic_model(name: &str, supermodel: Option<&str>, animations: &[(&str, f32)]) -> Vec<u8> {
    let mut m = SyntheticModel::new(name);
    m.supermodel = supermodel.map(str::to_owned);
    for (n, length) in animations {
        m.animations.push(SynAnimation {
            name: (*n).to_owned(),
            length: *length,
            transition: 0.0,
            root: name.to_owned(),
            events: Vec::new(),
            nodes: vec![(name.to_owned(), None, Vec::new())],
        });
    }
    m.build().0
}

/// The synthetic module whose creature model has `bow` (1.5 s) and whose
/// supermodel has `tlknorm` (0.5 s) and `weld` (2 s).
fn animated() -> TestModule {
    let mut m = TestModule::new();
    m.file(
        "syn_mc.mdl",
        synthetic_model("syn_mc", Some("syn_sup"), &[("bow", 1.5)]),
    )
    .file(
        "syn_sup.mdl",
        synthetic_model("syn_sup", None, &[("tlknorm", 0.5), ("weld", 2.0)]),
    );
    m
}

/// A load script that gives the creature `body` as actions, followed by a
/// marker action that prints `after`.
fn creature_queue(m: &mut TestModule, mut body: Vec<St>) {
    body.push(d("ActionDoCommand", vec![act(vec![print("after")])]));
    m.script(
        "t_load",
        vec![d("AssignCommand", vec![tag("SYN_CREATURE"), act(body)])],
    )
    .on_module_load("t_load");
}

fn play(id: i32, speed: Option<f32>, duration: Option<f32>) -> St {
    let mut args = vec![E::I(id)];
    if speed.is_some() || duration.is_some() {
        args.push(E::F(speed.unwrap_or(1.0)));
    }
    if let Some(du) = duration {
        args.push(E::F(du));
    }
    d("ActionPlayAnimation", args)
}

// ---- world-free routines answered by the core ------------------------------------

#[test]
fn world_free_routines_are_answered_in_strict_mode() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            print_int(call("GetStringLength", vec![s("hello")])),
            print_int(call("GetStringLength", vec![s("")])),
            d("PrintInteger", vec![E::I(-7)]),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 2);
    assert_eq!(texts(&loaded.world), ["5", "0", "-7"]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.fallback_calls, 0);
    assert_eq!(
        stats.world_free_calls, 5,
        "2 GetStringLength + 2 IntToString + PrintInteger; PrintString is the core's"
    );
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, CoreEvent::ScriptActionUnimplemented { .. }))
    );
    assert_eq!(stats.aborted.len(), 0);
}

#[test]
fn a_loop_on_a_world_free_routine_ends() {
    // `while (GetStringLength(s) == 0) {}` hung on the old fallback (0): the
    // string is not empty, so the program continues.
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![St::If(
            call("GetStringLength", vec![s("x")]),
            vec![print("non-empty")],
            vec![St::Forever],
        )],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Fallback);
    let events = run(&mut loaded.world, 2);
    assert_eq!(texts(&loaded.world), ["non-empty"]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.budget_exhausted, 0);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ScriptRan {
            outcome: ScriptOutcome::Completed,
            ..
        }
    )));
}

#[test]
fn truly_unimplemented_routines_still_abort_in_strict_mode_and_count_in_fallback() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            print_int(call("GetStringLength", vec![s("abc")])),
            d("TestNotImplemented", vec![E::I(1)]),
            print("not reached in strict mode"),
        ],
    )
    .on_module_load("t_load");
    let mut strict = m.load(ScriptMode::Strict);
    let events = run(&mut strict.world, 1);
    assert_eq!(texts(&strict.world), ["3"]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ScriptRan { outcome: ScriptOutcome::Aborted { kind, .. }, .. } if kind == "unbound_action"
    )));
    let mut fallback = m.load(ScriptMode::Fallback);
    run(&mut fallback.world, 1);
    assert_eq!(texts(&fallback.world), ["3", "not reached in strict mode"]);
    let stats = fallback.world.script_stats().unwrap();
    assert_eq!(stats.fallback_calls, 1);
    assert_eq!(stats.fallback_by_routine["TestNotImplemented"], 1);
}

// ---- Random ----------------------------------------------------------------------

fn random_script(draws: usize) -> Vec<St> {
    (0..draws)
        .map(|_| print_int(call("Random", vec![E::I(1_000_000)])))
        .collect()
}

fn draws(seed: u64, draws: usize) -> (Vec<String>, u32) {
    let mut m = TestModule::new();
    m.script("t_load", random_script(draws))
        .on_module_load("t_load");
    let mut loaded = m.load_seeded(
        ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
        seed,
    );
    run(&mut loaded.world, 1);
    (texts(&loaded.world), loaded.world.script_rng_probe())
}

#[test]
fn random_is_deterministic_for_a_seed_and_differs_between_seeds() {
    let (a, next_a) = draws(42, 8);
    let (b, next_b) = draws(42, 8);
    assert_eq!(a.len(), 8);
    assert_eq!(a, b, "same seed, same results");
    assert_eq!(next_a, next_b, "and the same stream position");
    let (c, _) = draws(43, 8);
    assert_ne!(a, c, "another seed, other results");
    for v in &a {
        let n: i32 = v.parse().expect("an int");
        assert!((0..1_000_000).contains(&n), "{n}");
    }
    // The results are not all equal (the stream advances).
    assert!(a.iter().any(|v| *v != a[0]));
}

#[test]
fn random_draws_from_the_script_stream_and_not_the_movement_stream() {
    let mut m = TestModule::new();
    m.script("t_load", random_script(5))
        .on_module_load("t_load");
    let mut loaded = m.load_seeded(ScriptConfig::default(), 9);
    let movement_before = loaded.world.rng_probe();
    let script_before = loaded.world.script_rng_probe();
    run(&mut loaded.world, 1);
    assert_eq!(loaded.world.rng_probe(), movement_before);
    assert_ne!(loaded.world.script_rng_probe(), script_before);
}

#[test]
fn random_of_a_non_positive_bound_is_zero_and_draws_nothing() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            print_int(call("Random", vec![E::I(0)])),
            print_int(call("Random", vec![E::I(-5)])),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load_seeded(ScriptConfig::default(), 3);
    let before = loaded.world.script_rng_probe();
    run(&mut loaded.world, 1);
    assert_eq!(texts(&loaded.world), ["0", "0"]);
    assert_eq!(loaded.world.script_rng_probe(), before);
}

#[test]
fn a_scripted_world_with_random_has_a_reproducible_hash() {
    let hash = |seed: u64| {
        let mut m = TestModule::new();
        m.script(
            "t_beat",
            vec![
                d(
                    "AssignCommand",
                    vec![tag("SYN_CREATURE"), act(vec![play(0, None, Some(0.0))])],
                ),
                d(
                    "PrintString",
                    vec![call("IntToString", vec![call("Random", vec![E::I(100)])])],
                ),
            ],
        )
        .hook("module.ifo", "Mod_OnHeartbeat", "t_beat");
        let mut loaded = m.load_seeded(ScriptConfig::default(), seed);
        let mut events = Vec::new();
        let mut last = None;
        for _ in 0..1500 {
            let (e, snap) = loaded.world.step(&[] as &[cotoroid_core::Command]);
            events.extend(e);
            last = Some(snap);
        }
        (
            determinism_hash(&events, &last.unwrap()).unwrap(),
            texts(&loaded.world),
        )
    };
    let (h1, t1) = hash(5);
    let (h2, t2) = hash(5);
    assert_eq!(h1, h2);
    assert_eq!(t1, t2);
    assert!(t1.len() >= 4, "heartbeats fired: {t1:?}");
}

// ---- precedence ------------------------------------------------------------------

#[test]
fn the_cores_own_handlers_take_precedence_over_world_free_ones() {
    let engine = ScriptEngine::new(NSS, BTreeMap::new()).expect("binds");
    let id = |name: &str| engine.registry().routine_by_name(name).expect(name).id;
    // In both sets: the core's wins.
    for name in [
        "PrintString",
        "Location",
        "GetPositionFromLocation",
        "GetFacingFromLocation",
        "GetDistanceBetweenLocations",
        "GetDistanceBetweenLocations2D",
        "EventUserDefined",
    ] {
        let (_, world_free) = engine.dispatch_handler(id(name)).expect(name);
        assert!(!world_free, "{name} is the core's");
    }
    // World-free only.
    for name in [
        "Random",
        "IntToString",
        "GetStringLength",
        "PrintInteger",
        "EffectDeath",
        "TalentSpell",
        "EventSpellCastAt",
    ] {
        let (_, world_free) = engine.dispatch_handler(id(name)).expect(name);
        assert!(world_free, "{name} is world-free");
    }
    // Neither.
    assert!(engine.dispatch_handler(id("TestNotImplemented")).is_none());
    assert!(engine.location_event_hazards().is_empty());
    assert!(engine.implemented_count() > engine.bound_count());
}

#[test]
fn the_tools_count_implemented_routines_as_the_engine_does() {
    // One definition of "implemented": the core's handlers
    // and the world-free ones, whether a tool or an engine counts them.
    let engine = ScriptEngine::new(NSS, BTreeMap::new()).expect("binds");
    let ids = ScriptEngine::implemented_ids(engine.registry()).expect("binds");
    assert_eq!(ids.len(), engine.implemented_count());
    let (core, world_free_only) =
        ScriptEngine::implemented_split(engine.registry()).expect("binds");
    assert_eq!(core, engine.bound_count());
    assert_eq!(world_free_only, engine.world_free_count());
    assert_eq!(core + world_free_only, ids.len());
    let id = |name: &str| engine.registry().routine_by_name(name).expect(name).id;
    // A core routine, a world-free one, and one with neither.
    assert!(ids.contains(&id("ActionRandomWalk")));
    assert!(ids.contains(&id("Random")));
    assert!(!ids.contains(&id("TestNotImplemented")));
    // Every id the engine dispatches is in the set, and no other.
    for r in engine.registry().routines() {
        assert_eq!(
            ids.contains(&r.id),
            engine.dispatch_handler(r.id).is_some(),
            "{}",
            r.name
        );
    }
}

#[test]
fn core_routines_never_count_as_world_free_calls() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![
            d("PrintString", vec![s("core")]),
            d(
                "GetDistanceBetweenLocations",
                vec![
                    call("GetLocation", vec![tag("SYN_CREATURE")]),
                    call("GetLocation", vec![tag("SYN_WP")]),
                ],
            ),
        ],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.world_free_calls, 0);
    assert_eq!(
        stats.implemented_by_routine["GetDistanceBetweenLocations"],
        1
    );
    assert_eq!(texts(&loaded.world), ["core"]);
}

#[test]
fn world_free_structures_have_their_own_handle_space() {
    // TalentSpell and EventSpellCastAt come from the structure store; a
    // signalled EventSpellCastAt must not be mistaken for a user-defined
    // event of the core's event table, and a talent reads back its id.
    let mut m = TestModule::new();
    m.script("t_ud", vec![print("user-defined")])
        .hook("syn_c.utc", "ScriptUserDefine", "t_ud")
        .script(
            "t_load",
            vec![
                St::If(
                    call("GetIsTalentValid", vec![call("TalentSpell", vec![E::I(5)])]),
                    vec![print("valid")],
                    vec![print("invalid")],
                ),
                St::If(
                    E::EqI(
                        Box::new(call(
                            "GetIdFromTalent",
                            vec![call("TalentSpell", vec![E::I(11)])],
                        )),
                        Box::new(E::I(11)),
                    ),
                    vec![print("id 11")],
                    vec![print("wrong id")],
                ),
                d(
                    "SignalEvent",
                    vec![
                        tag("SYN_CREATURE"),
                        call("EventSpellCastAt", vec![tag("SYN_CREATURE"), E::I(1)]),
                    ],
                ),
                d(
                    "SignalEvent",
                    vec![tag("SYN_CREATURE"), call("EventUserDefined", vec![E::I(1)])],
                ),
                d("EffectDeath", vec![]),
            ],
        )
        .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    assert_eq!(
        texts(&loaded.world),
        ["valid", "id 11", "user-defined"],
        "only the user-defined event reached the hook"
    );
    assert_eq!(loaded.world.script_struct_count(), 4);
}

#[test]
fn print_routines_go_to_the_core_log_sink_and_not_the_event_stream() {
    let mut m = TestModule::new();
    m.script(
        "t_load",
        vec![print("a"), d("PrintInteger", vec![E::I(12)])],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 1);
    assert_eq!(
        log(&loaded.world),
        vec![(1, "a".to_owned()), (1, "12".to_owned())]
    );
    assert!(!format!("{events:?}").contains("12"));
}

// ---- animations ------------------------------------------------------------------

#[test]
fn a_fire_and_forget_animation_holds_the_queue_for_the_models_length() {
    let mut m = animated();
    // bow (105) is 1.5 s = 90 ticks in the creature's own model; a
    // duration argument is ignored for fire-and-forget animations.
    creature_queue(&mut m, vec![play(105, Some(1.0), Some(10.0))]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    assert_eq!(
        animations(&events),
        vec![Anim {
            tick: 2,
            entity: ent(h::CREATURE),
            name: "bow".into(),
            looping: false,
            speed_milli: 1000,
            ticks: Some(90),
        }]
    );
    // Started at tick 2, the next action's first step is 90 ticks later.
    assert_eq!(log(&loaded.world), vec![(92, "after".to_owned())]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.animations_started, 1);
    assert_eq!(stats.animation_length_unavailable, 0);
}

#[test]
fn speed_divides_a_one_cycle_animation_and_supermodel_animations_are_found() {
    let mut m = animated();
    // tlknorm (5) is a loop, 0.5 s, in the supermodel; no duration = one
    // cycle; at speed 2 that is 15 ticks.
    creature_queue(&mut m, vec![play(5, Some(2.0), Some(0.0))]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 100);
    let a = animations(&events);
    assert_eq!(a.len(), 1);
    assert_eq!(
        (
            a[0].name.as_str(),
            a[0].looping,
            a[0].speed_milli,
            a[0].ticks
        ),
        ("tlknorm", true, 2000, Some(15))
    );
    assert_eq!(log(&loaded.world), vec![(2 + 15, "after".to_owned())]);
}

#[test]
fn a_loop_with_a_duration_holds_the_queue_that_long() {
    let mut m = animated();
    creature_queue(&mut m, vec![play(25, Some(1.0), Some(3.0))]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 400);
    let a = animations(&events);
    assert_eq!(
        (a[0].name.as_str(), a[0].looping, a[0].ticks),
        ("weld", true, Some(180))
    );
    assert_eq!(log(&loaded.world), vec![(2 + 180, "after".to_owned())]);
}

#[test]
fn an_indefinite_loop_does_not_hold_the_queue() {
    // 116 (choke) is a looping creature constant above 32: the ordinary
    // path. The loop action is gone after its first step; the next action's
    // first step is the next tick.
    let mut m = animated();
    creature_queue(&mut m, vec![play(116, Some(1.0), Some(-1.0))]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 10);
    let a = animations(&events);
    assert_eq!((a[0].tick, a[0].looping, a[0].ticks), (2, true, None));
    assert_eq!(log(&loaded.world), vec![(3, "after".to_owned())]);
}

#[test]
fn an_indefinite_loop_of_0_to_32_starts_at_the_call_not_at_the_front() {
    // Weld (25) with a negative duration is requested at the tick of
    // the call (tick 1), before the action phase; the following action
    // starts in tick 2.
    let mut m = animated();
    creature_queue(&mut m, vec![play(25, Some(1.0), Some(-1.0))]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 10);
    let a = animations(&events);
    assert_eq!((a[0].tick, a[0].looping, a[0].ticks), (1, true, None));
    assert_eq!(log(&loaded.world), vec![(2, "after".to_owned())]);
}

#[test]
fn consecutive_animations_play_one_after_the_other() {
    let mut m = animated();
    creature_queue(
        &mut m,
        vec![play(105, None, None), play(5, None, Some(1.0))],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 400);
    let a = animations(&events);
    assert_eq!(a.len(), 2);
    assert_eq!((a[0].tick, a[0].name.as_str()), (2, "bow"));
    // The second starts when the first has held the queue for 90 ticks.
    assert_eq!(
        (a[1].tick, a[1].name.as_str(), a[1].ticks),
        (92, "tlknorm", Some(60))
    );
    assert_eq!(log(&loaded.world), vec![(152, "after".to_owned())]);
}

#[test]
fn a_missing_length_takes_one_second_and_is_counted() {
    let mut m = animated();
    // salute (104) is in neither the model nor its supermodel.
    creature_queue(&mut m, vec![play(104, None, None)]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!((a[0].name.as_str(), a[0].ticks), ("salute", Some(60)));
    assert_eq!(log(&loaded.world), vec![(62, "after".to_owned())]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.animation_length_unavailable, 1);
}

#[test]
fn an_unknown_constant_fails_at_once_without_an_event() {
    let mut m = animated();
    creature_queue(&mut m, vec![play(9999, None, None)]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 10);
    assert!(animations(&events).is_empty());
    assert_eq!(log(&loaded.world), vec![(3, "after".to_owned())]);
    let stats = loaded.world.script_stats().unwrap();
    assert_eq!(stats.animations_unknown[&9999], 1);
    assert_eq!(stats.animations_started, 0);
}

#[test]
fn a_door_uses_the_object_table_and_a_creature_constant_is_unknown_on_it() {
    let mut m = TestModule::new();
    // 203 closes (object table); 105 is a creature constant.
    m.file(
        "syn_md.mdl",
        synthetic_model("syn_md", None, &[("close", 0.5)]),
    );
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_DOOR"),
                act(vec![play(203, None, None), play(105, None, None)]),
            ],
        )],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 80);
    let a = animations(&events);
    assert_eq!(a.len(), 1);
    assert_eq!(
        (a[0].entity, a[0].name.as_str(), a[0].ticks),
        (ent(h::DOOR), "close", Some(30))
    );
    assert_eq!(
        loaded.world.script_stats().unwrap().animations_unknown[&105],
        1
    );
}

/// A module whose creature has `bow` (1.5 s), a zero-length `salute` and a
/// `default` clip (0.5 s), so a clip that is missing falls to the terminal.
fn animated_with_default() -> TestModule {
    let mut m = TestModule::new();
    m.file(
        "syn_mc.mdl",
        synthetic_model(
            "syn_mc",
            None,
            &[("bow", 1.5), ("salute", 0.0), ("default", 0.5)],
        ),
    );
    m
}

/// A load script that gives the creature `body` as actions.
fn assign_body(m: &mut TestModule, body: Vec<St>) {
    m.script(
        "t_load",
        vec![d("AssignCommand", vec![tag("SYN_CREATURE"), act(body)])],
    )
    .on_module_load("t_load");
}

fn play_now(id: i32, speed: Option<f32>, duration: Option<f32>) -> St {
    let mut args = vec![E::I(id)];
    if speed.is_some() || duration.is_some() {
        args.push(E::F(speed.unwrap_or(1.0)));
    }
    if let Some(du) = duration {
        args.push(E::F(du));
    }
    d("PlayAnimation", args)
}

fn after() -> St {
    d("ActionDoCommand", vec![act(vec![print("after")])])
}

fn counters(world: &World) -> cotoroid_core::script::animation::AnimationCounters {
    world.scripts().expect("scripts on").animation_counters
}

#[test]
fn play_animation_clears_the_queue_and_holds_it_for_the_clip() {
    // The clearing removes what is
    // queued, the animation takes the head and holds the queue like a
    // queued one. (It once acted at once and held nothing.)
    let mut m = animated();
    assign_body(
        &mut m,
        vec![
            d("ActionDoCommand", vec![act(vec![print("gone")])]),
            play_now(105, None, None),
            after(),
        ],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!(a.len(), 1);
    assert_eq!((a[0].name.as_str(), a[0].ticks), ("bow", Some(90)));
    // The earlier do-command never ran; the later one waited for the clip.
    assert_eq!(texts(&loaded.world), vec!["after".to_owned()]);
    let (at, _) = log(&loaded.world)[0].clone();
    assert_eq!(at, a[0].tick + 90, "held for the 90 ticks of the clip");
    let c = counters(&loaded.world);
    assert_eq!((c.immediate_plays, c.immediate_cleared), (1, 1));
}

#[test]
fn play_animation_with_nothing_queued_is_the_head_of_the_queue() {
    let mut m = animated();
    assign_body(&mut m, vec![play_now(105, None, None), after()]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!(a.len(), 1);
    assert_eq!(
        log(&loaded.world),
        vec![(a[0].tick + 90, "after".to_owned())]
    );
}

#[test]
fn a_second_play_animation_replaces_the_first() {
    // Clearing is what an immediate play does first: the second call ends
    // the first animation action and its followers.
    let mut m = animated();
    assign_body(
        &mut m,
        vec![
            play_now(105, None, None),
            after(),
            play_now(5, None, Some(1.0)),
        ],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].name, "tlknorm");
    assert!(texts(&loaded.world).is_empty());
}

#[test]
fn a_negative_duration_creature_animation_is_requested_directly() {
    // A creature constant of 0..=32 with a negative duration
    // starts at call time with no action, nothing cleared and the speed
    // argument not applied; the queued entry point takes the same path.
    let mut m = animated();
    assign_body(
        &mut m,
        vec![
            d("ActionDoCommand", vec![act(vec![print("kept")])]),
            play_now(25, Some(2.0), Some(-1.0)),
            play(25, Some(3.0), Some(-1.0)),
            after(),
        ],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 20);
    let a = animations(&events);
    assert_eq!(a.len(), 2, "{a:?}");
    for x in &a {
        assert_eq!(
            (x.name.as_str(), x.looping, x.speed_milli, x.ticks),
            ("weld", true, 1000, None)
        );
        assert_eq!(x.tick, a[0].tick, "both at the tick of the call");
    }
    // Nothing was cleared and nothing was queued by the animations.
    assert_eq!(texts(&loaded.world), vec!["kept", "after"]);
    let c = counters(&loaded.world);
    assert_eq!((c.direct_requests, c.immediate_plays), (2, 0));
}

#[test]
fn the_direct_path_is_for_creature_constants_up_to_32_only() {
    // 105 (bow) is a creature constant above 32: the ordinary path, a
    // one-shot that holds the queue.
    let mut m = animated();
    assign_body(&mut m, vec![play(105, Some(1.0), Some(-1.0)), after()]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!((a[0].name.as_str(), a[0].ticks), ("bow", Some(90)));
    assert_eq!(
        log(&loaded.world),
        vec![(a[0].tick + 90, "after".to_owned())]
    );
    assert_eq!(counters(&loaded.world).direct_requests, 0);
}

#[test]
fn a_direct_one_shot_plays_once_and_holds_nothing() {
    // Constant 10 (getfromgnd) is a one-shot creature constant in range.
    let mut m = TestModule::new();
    m.file(
        "syn_mc.mdl",
        synthetic_model("syn_mc", None, &[("getfromgnd", 1.0)]),
    );
    assign_body(&mut m, vec![play_now(10, None, Some(-1.0)), after()]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 100);
    let a = animations(&events);
    assert_eq!(
        (a[0].name.as_str(), a[0].looping, a[0].ticks),
        ("getfromgnd", false, Some(60))
    );
    let (at, _) = log(&loaded.world)[0].clone();
    assert!(at <= a[0].tick + 2, "the queue was not held: {at}");
}

#[test]
fn occupancy_uses_the_magnitude_of_the_speed_and_zero_gives_the_clip_length() {
    // Bow is 90 ticks. Speed -2 occupies 45 and plays forward
    // at the magnitude; speed 0 occupies the clip length and plays at 0.
    for (speed, occupies, milli) in [(-2.0_f32, 45, 2000), (0.0, 90, 0), (0.5, 180, 500)] {
        let mut m = animated();
        creature_queue(&mut m, vec![play(105, Some(speed), None)]);
        let mut loaded = m.load(ScriptMode::Strict);
        let events = run(&mut loaded.world, 300);
        let a = animations(&events);
        assert_eq!(a[0].speed_milli, milli, "speed {speed}");
        assert_eq!(a[0].ticks, Some(occupies), "speed {speed}");
        assert_eq!(
            log(&loaded.world),
            vec![(a[0].tick + occupies, "after".to_owned())],
            "speed {speed}"
        );
    }
    let mut m = animated();
    creature_queue(
        &mut m,
        vec![play(105, Some(-1.0), None), play(105, Some(0.0), None)],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 400);
    let c = counters(&loaded.world);
    assert_eq!((c.negative_speed, c.zero_speed), (1, 1));
}

#[test]
fn a_loop_duration_does_not_depend_on_the_speed() {
    // Weld with a 3 s duration holds 180 ticks at any speed.
    for speed in [0.5_f32, 1.0, 4.0, -2.0] {
        let mut m = animated();
        creature_queue(&mut m, vec![play(25, Some(speed), Some(3.0))]);
        let mut loaded = m.load(ScriptMode::Strict);
        let events = run(&mut loaded.world, 400);
        let a = animations(&events);
        assert_eq!(a[0].ticks, Some(180), "speed {speed}");
        assert_eq!(
            log(&loaded.world),
            vec![(a[0].tick + 180, "after".to_owned())]
        );
    }
}

#[test]
fn a_clip_length_that_is_not_positive_is_unavailable() {
    // A zero-length clip takes the one-second default
    // (it once took no time), counted.
    let mut m = animated_with_default();
    creature_queue(&mut m, vec![play(104, None, None)]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!((a[0].name.as_str(), a[0].ticks), ("salute", Some(60)));
    assert_eq!(
        log(&loaded.world),
        vec![(a[0].tick + 60, "after".to_owned())]
    );
    let s = loaded.world.script_stats().unwrap();
    assert_eq!(s.animation_length_unavailable, 1);
    assert_eq!(counters(&loaded.world).nonpositive_length, 1);
    // The default divides by the speed like a clip length.
    let mut m = animated_with_default();
    creature_queue(&mut m, vec![play(104, Some(2.0), None)]);
    let mut loaded = m.load(ScriptMode::Strict);
    let a = animations(&run(&mut loaded.world, 200));
    assert_eq!(a[0].ticks, Some(30));
}

#[test]
fn a_clip_the_model_lacks_falls_to_the_terminal_default() {
    // D5: the resolver is "the clip or the terminal default"; the length is
    // the default's (0.5 s = 30 ticks) and the event names it, so the core
    // and a frontend whose candidate list ends in "default" agree.
    let mut m = animated_with_default();
    // 106 (greeting) is not in the model.
    creature_queue(&mut m, vec![play(106, None, None)]);
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 200);
    let a = animations(&events);
    assert_eq!((a[0].name.as_str(), a[0].ticks), ("default", Some(30)));
    let s = loaded.world.script_stats().unwrap();
    assert_eq!(s.animation_length_unavailable, 0);
    assert_eq!(counters(&loaded.world).fell_back_to_default, 1);
}

#[test]
fn a_long_request_drops_its_identical_followers() {
    // Weld for 40 s (>= 30 s) makes the consecutive
    // followers with the same clip and speed redundant, whatever their
    // durations; the first that differs stops the scan.
    let mut m = animated();
    creature_queue(
        &mut m,
        vec![
            play(25, Some(1.0), Some(40.0)),
            play(25, Some(1.0), Some(5.0)),
            play(25, Some(1.0), Some(40.0)),
            play(25, Some(2.0), Some(40.0)),
            play(25, Some(1.0), Some(40.0)),
        ],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 2_400 * 3 + 100);
    let a = animations(&events);
    let speeds: Vec<u32> = a.iter().map(|x| x.speed_milli).collect();
    assert_eq!(speeds, vec![1000, 2000, 1000], "{a:?}");
    assert_eq!(counters(&loaded.world).followers_dropped, 2);
}

#[test]
fn a_short_request_drops_nothing() {
    let mut m = animated();
    creature_queue(
        &mut m,
        vec![
            play(25, Some(1.0), Some(29.0)),
            play(25, Some(1.0), Some(1.0)),
        ],
    );
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 29 * 60 + 100);
    assert_eq!(animations(&events).len(), 2);
    assert_eq!(counters(&loaded.world).followers_dropped, 0);
}

#[test]
fn the_queue_has_a_counted_cap() {
    let mut m = animated();
    let body: Vec<St> = (0..1_030)
        .map(|_| d("ActionWait", vec![E::F(1.0)]))
        .collect();
    assign_body(&mut m, body);
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 2);
    assert_eq!(counters(&loaded.world).queue_cap_refused, 1_030 - 1_024);
}

#[test]
fn objects_that_are_not_entities_cannot_animate() {
    let mut m = animated();
    m.script("t_load", vec![d("PlayAnimation", vec![E::I(0)])])
        .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 3);
    assert!(animations(&events).is_empty());
    assert_eq!(loaded.world.script_stats().unwrap().animation_no_entity, 1);
}

#[test]
fn a_non_commandable_entity_refuses_animation_actions() {
    let mut m = animated();
    m.script(
        "t_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![
                    d("SetCommandable", vec![E::I(0)]),
                    play(105, None, None),
                ]),
            ],
        )],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 10);
    assert!(animations(&events).is_empty());
    assert_eq!(
        loaded.world.script_stats().unwrap().refused_uncommandable,
        1
    );
}

#[test]
fn an_ambient_animation_loop_runs_once_per_animation_not_once_per_tick() {
    // The shape of an ambient script: play an animation, then signal the
    // user-defined event again. With animations that take time the loop
    // turns once per animation (here weld, 2 s = 120 ticks, plus the tick
    // in which the next action starts).
    let mut m = animated();
    m.script(
        "t_ambient",
        vec![
            play(25, Some(1.0), Some(2.0)),
            d(
                "ActionDoCommand",
                vec![act(vec![d(
                    "SignalEvent",
                    vec![E::SelfObj, call("EventUserDefined", vec![E::I(1)])],
                )])],
            ),
        ],
    )
    .hook("syn_c.utc", "ScriptUserDefine", "t_ambient")
    .script(
        "t_load",
        vec![d(
            "SignalEvent",
            vec![tag("SYN_CREATURE"), call("EventUserDefined", vec![E::I(1)])],
        )],
    )
    .on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Fallback);
    let events = run(&mut loaded.world, 1210);
    let a = animations(&events);
    let ticks: Vec<u64> = a.iter().map(|x| x.tick).collect();
    // Started in tick 2, then every 121 ticks.
    assert_eq!(
        ticks,
        (0..10).map(|k| 2 + 121 * k).collect::<Vec<u64>>(),
        "{ticks:?}"
    );
    let stats = loaded.world.script_stats().unwrap();
    assert!(stats.runs < 100, "{} runs", stats.runs);
    assert_eq!(stats.fallback_calls, 0);
    assert_eq!(
        stats.runs_by_source["hook:UserDefined"], 10,
        "the first signal, then one per finished animation"
    );
}

#[test]
fn animation_events_are_part_of_the_hash() {
    let hash = |length: f32| {
        let mut m = TestModule::new();
        m.file(
            "syn_mc.mdl",
            synthetic_model("syn_mc", None, &[("bow", length)]),
        );
        creature_queue(&mut m, vec![play(105, None, None)]);
        let mut loaded = m.load(ScriptMode::Strict);
        let mut events = Vec::new();
        let mut last = None;
        for _ in 0..50 {
            let (e, snap) = loaded.world.step(&[]);
            events.extend(e);
            last = Some(snap);
        }
        determinism_hash(&events, &last.unwrap()).unwrap()
    };
    assert_eq!(hash(1.0), hash(1.0));
    assert_ne!(hash(1.0), hash(0.5));
    let _ = Tick(0);
}
