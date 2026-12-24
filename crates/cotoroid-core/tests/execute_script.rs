// SPDX-License-Identifier: GPL-3.0-or-later

//! `ExecuteScript` and `GetRunScriptVar` (ADR-0012 amendment 4,
//! `specs/scheduler.md` section 9) on the synthetic module with
//! hand-assembled scripts: `OBJECT_SELF`, the run variable, the return to the
//! caller, nested runs and the depth limit, missing scripts and targets, a
//! call inside a continuation and inside a dialogue node, a nested
//! `ActionStartConversation`, and a creature's dialogue hook that hands off
//! to another script (the shape of the `end_m01aa` hook). No game content.

use crate::dialogue_common;
use crate::interact_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::dlg::Dlg;
use cotoroid_formats::gff::ResRef;
use cotoroid_protocol::{
    CoreEvent, DialogueStartSource, DropReason, QueueMode, ScriptHook, ScriptObject, ScriptOutcome,
    ScriptSource,
};

use dialogue_common::{DLG, bytes, conversation, entry, link, reply, strref, two_step};
use interact_common::{creature, interact, player};
use scripts_common::{E, St, TestModule, act, call, d, h, print, s, tag};

fn ent(i: u32) -> cotoroid_protocol::EntityId {
    cotoroid_protocol::EntityId::new(i, 0)
}

/// What the scripts printed (the engine's own warning lines left out).
fn texts(world: &World) -> Vec<String> {
    log_lines(world)
        .into_iter()
        .filter(|t| !t.starts_with("warning: "))
        .collect()
}

fn log_lines(world: &World) -> Vec<String> {
    world
        .scripts()
        .expect("scripts on")
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect()
}

fn run(world: &mut World, ticks: u64) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        events.extend(world.step(&[]).0);
    }
    events
}

/// `(script, caller, source, outcome)` of every `ScriptRan`, in order.
fn ran(events: &[CoreEvent]) -> Vec<(String, ScriptObject, ScriptSource, ScriptOutcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                script,
                caller,
                source,
                outcome,
                ..
            } => Some((script.clone(), *caller, *source, outcome.clone())),
            _ => None,
        })
        .collect()
}

/// `ExecuteScript(name, target, var)`.
fn exec(name: &str, target: E, var: i32) -> St {
    d("ExecuteScript", vec![s(name), target, E::I(var)])
}

/// `PrintString(IntToString(GetRunScriptVar()))`.
fn print_var() -> St {
    d(
        "PrintString",
        vec![call("IntToString", vec![call("GetRunScriptVar", vec![])])],
    )
}

fn module_with(f: impl FnOnce(&mut TestModule)) -> TestModule {
    let mut m = TestModule::new();
    f(&mut m);
    m
}

#[test]
fn runs_the_named_script_on_the_target_and_returns_to_the_caller() {
    let m = module_with(|m| {
        m.script(
            "syn_main",
            vec![
                print("before"),
                exec("syn_child", tag("SYN_CREATURE"), 7),
                print("after"),
            ],
        )
        .script(
            "syn_child",
            vec![
                d("PrintString", vec![call("GetTag", vec![E::SelfObj])]),
                print_var(),
            ],
        )
        .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    // The child is named only inside another script: the closure found it.
    let load = &loaded.report.scripts.execute;
    assert_eq!(
        (load.sites, load.sites_constant, load.named, load.loaded),
        (1, 1, 1, 1),
        "{load:?}"
    );
    assert!(load.missing.is_empty() && load.unreadable.is_empty());
    let events = run(&mut loaded.world, 1);
    let log = texts(&loaded.world);
    assert_eq!(log.len(), 4, "{log:?}");
    assert_eq!(log[0], "before");
    assert!(log[1].eq_ignore_ascii_case("syn_creature"), "{log:?}");
    assert_eq!(log[2..], ["7", "after"]);
    // The child ran first (it finishes first), on the creature, and was
    // reported as an assigned run; the caller completed after it.
    let r = ran(&events);
    assert_eq!(r.len(), 2, "{r:?}");
    assert_eq!(r[0].0, "syn_child");
    assert_eq!(r[0].1, ScriptObject::Entity(ent(h::CREATURE)));
    assert_eq!(r[0].2, ScriptSource::Assign);
    assert_eq!(r[1].0, "syn_main");
    assert_eq!(r[1].1, ScriptObject::Module);
    assert!(r.iter().all(|x| x.3 == ScriptOutcome::Completed));
    let st = &loaded.world.script_stats().expect("stats").execute;
    assert_eq!((st.calls, st.started, st.failed, st.refused), (1, 1, 0, 0));
    assert_eq!(st.by_depth.get(&2), Some(&1));
    assert_eq!(st.run_var_reads, 1);
}

#[test]
fn the_run_variable_defaults_to_minus_one_and_is_per_run() {
    let m = module_with(|m| {
        m.script(
            "syn_main",
            vec![
                print_var(),
                // No third argument: the declaration's default, -1.
                d("ExecuteScript", vec![s("syn_a"), E::SelfObj]),
                print_var(),
                exec("syn_a", E::SelfObj, 5),
            ],
        )
        // Prints its variable, runs `syn_b` with another one, prints its own
        // again: the nested run does not change it.
        .script(
            "syn_a",
            vec![print_var(), exec("syn_b", E::SelfObj, 9), print_var()],
        )
        .script("syn_b", vec![print_var()])
        .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    assert_eq!(
        texts(&loaded.world),
        // main: -1; a(-1): -1, b: 9, a: -1; main: -1; a(5): 5, b: 9, a: 5
        ["-1", "-1", "9", "-1", "-1", "5", "9", "5"]
    );
}

#[test]
fn the_nested_script_sees_the_callers_event_data() {
    let m = module_with(|m| {
        m.script(
            "syn_send",
            vec![d(
                "SignalEvent",
                vec![
                    tag("SYN_CREATURE"),
                    call("EventUserDefined", vec![E::I(1004)]),
                ],
            )],
        )
        .script("syn_ud", vec![exec("syn_see", E::SelfObj, 3)])
        .script(
            "syn_see",
            vec![d(
                "PrintString",
                vec![call(
                    "IntToString",
                    vec![call("GetUserDefinedEventNumber", vec![])],
                )],
            )],
        )
        .hook("syn_c.utc", "ScriptUserDefine", "syn_ud")
        .on_module_load("syn_send");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    assert_eq!(texts(&loaded.world), ["1004"]);
}

#[test]
fn a_chain_stops_at_the_nesting_limit_and_the_callers_resume() {
    let m = module_with(|m| {
        m.script(
            "syn_loop",
            vec![print("x"), exec("syn_loop", E::SelfObj, 1), print("up")],
        )
        .on_module_load("syn_loop");
    });
    // The default limit is 8 runs in a chain, the outermost included.
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 1);
    let log = texts(&loaded.world);
    assert_eq!(log.iter().filter(|t| *t == "x").count(), 8, "{log:?}");
    assert_eq!(log.iter().filter(|t| *t == "up").count(), 8, "{log:?}");
    assert_eq!(log[..8], ["x"; 8]);
    let dropped: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ContinuationDropped { script, reason, .. } => {
                Some((script.clone(), *reason))
            }
            _ => None,
        })
        .collect();
    assert_eq!(dropped, [("syn_loop".to_owned(), DropReason::NestingLimit)]);
    let st = loaded.world.script_stats().expect("stats");
    assert_eq!(st.execute.refused, 1);
    assert_eq!(st.execute.started, 7);
    assert_eq!(st.execute.by_depth.keys().copied().max(), Some(8));
    assert_eq!(st.continuations_dropped.get("nesting_limit"), Some(&1));
    assert!(
        r_all_completed(&events),
        "every run, refused or not, ends cleanly"
    );

    // A smaller configured limit applies.
    let mut loaded = m.load_with(ScriptConfig {
        mode: ScriptMode::Strict,
        max_nesting: 3,
        ..ScriptConfig::default()
    });
    run(&mut loaded.world, 1);
    let log = texts(&loaded.world);
    assert_eq!(log.iter().filter(|t| *t == "x").count(), 3, "{log:?}");
}

fn r_all_completed(events: &[CoreEvent]) -> bool {
    ran(events).iter().all(|r| r.3 == ScriptOutcome::Completed)
}

#[test]
fn a_missing_script_an_invalid_target_and_a_dynamic_name_do_nothing() {
    let m = module_with(|m| {
        m.script(
            "syn_main",
            vec![
                print("a"),
                exec("syn_nope", E::SelfObj, 1),
                exec("syn_child", E::Invalid, 1),
                // A computed name (a global string, empty here): the world
                // cannot have loaded it.
                d(
                    "ExecuteScript",
                    vec![call("GetGlobalString", vec![s("SYN_Text")]), E::SelfObj],
                ),
                // A name longer than a resref is cut at 16 characters.
                exec("SYN_CHILD_WITH_A_VERY_LONG_NAME", E::SelfObj, 2),
                print("b"),
            ],
        )
        .script("syn_child", vec![print("child")])
        .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    let load = &loaded.report.scripts.execute;
    assert_eq!(load.sites, 4);
    assert_eq!(load.sites_constant, 3, "{load:?}");
    assert_eq!(
        load.missing,
        ["syn_child_with_a", "syn_nope"].map(String::from)
    );
    let events = run(&mut loaded.world, 1);
    // Strict mode: no abort. The caller ran to its end.
    assert_eq!(texts(&loaded.world), ["a", "b"]);
    assert!(r_all_completed(&events));
    let st = &loaded.world.script_stats().expect("stats").execute;
    assert_eq!(st.calls, 4);
    assert_eq!(st.started, 0);
    assert_eq!(st.invalid_target, 1);
    assert_eq!(st.missing.get("syn_nope"), Some(&1));
    assert_eq!(st.missing.get(""), Some(&1));
    assert_eq!(st.missing.get("syn_child_with_a"), Some(&1));
}

#[test]
fn an_unreadable_script_is_counted_and_skipped() {
    let m = module_with(|m| {
        m.script(
            "syn_main",
            vec![print("a"), exec("syn_junk", E::SelfObj, 1)],
        )
        .raw_script("syn_junk", vec![1, 2, 3])
        .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    assert_eq!(loaded.report.scripts.execute.unreadable, ["syn_junk"]);
    run(&mut loaded.world, 1);
    assert_eq!(texts(&loaded.world), ["a"]);
    let st = &loaded.world.script_stats().expect("stats").execute;
    assert_eq!(st.missing.get("syn_junk"), Some(&1));
}

#[test]
fn a_nested_script_that_aborts_does_not_stop_the_caller() {
    let m = module_with(|m| {
        m.script(
            "syn_main",
            vec![print("a"), exec("syn_bad", E::SelfObj, 1), print("b")],
        )
        .script(
            "syn_bad",
            vec![
                print("bad"),
                St::Local(call("TestNotImplemented", vec![E::I(1)])),
            ],
        )
        .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 1);
    assert_eq!(texts(&loaded.world), ["a", "bad", "b"]);
    let r = ran(&events);
    assert!(matches!(r[0].3, ScriptOutcome::Aborted { .. }), "{r:?}");
    assert_eq!(r[1].3, ScriptOutcome::Completed);
    let st = &loaded.world.script_stats().expect("stats").execute;
    assert_eq!((st.started, st.failed), (1, 1));
}

#[test]
fn inside_a_delay_continuation_the_target_and_the_variable_hold() {
    let m = module_with(|m| {
        m.script(
            "syn_main",
            vec![d(
                "DelayCommand",
                vec![E::F(1.0), act(vec![exec("syn_child", tag("SYN_PLC"), 3)])],
            )],
        )
        // The child makes a continuation of its own: it keeps the run
        // variable of the run that made it.
        .script(
            "syn_child",
            vec![
                print_var(),
                d(
                    "DelayCommand",
                    vec![
                        E::F(0.5),
                        act(vec![
                            print_var(),
                            d("PrintString", vec![call("GetTag", vec![E::SelfObj])]),
                        ]),
                    ],
                ),
            ],
        )
        .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    let events = run(&mut loaded.world, 61);
    assert_eq!(texts(&loaded.world), ["3"], "the delay is 60 ticks");
    let r = ran(&events);
    let child = r.iter().find(|x| x.0 == "syn_child").expect("child ran");
    assert_eq!(child.1, ScriptObject::Entity(ent(h::PLC)));
    // The continuation of the nested run comes due 30 ticks later.
    let more = run(&mut loaded.world, 30);
    let log = texts(&loaded.world);
    assert_eq!(log[..2], ["3", "3"], "{log:?}");
    assert!(log[2].eq_ignore_ascii_case("syn_plc"), "{log:?}");
    assert!(ran(&more).iter().any(|x| x.2 == ScriptSource::Delay));
}

#[test]
fn inside_a_dialogue_node_script_it_runs_nested_at_top_level() {
    let dlg: Dlg = {
        let mut dlg = conversation(
            vec![entry(strref(10), vec![link(0)])],
            vec![reply(strref(20), vec![])],
            vec![link(0)],
        );
        dlg.entries[0].script = Some(ResRef::new("syn_node"));
        dlg
    };
    let mut m = dialogue_common::module_with(&dlg);
    m.script("syn_node", vec![exec("syn_child", E::SelfObj, 4)]);
    m.script("syn_child", vec![print_var()]);
    let loaded = m.load(ScriptMode::Strict);
    // `syn_child` is named only by a script the conversation names.
    assert_eq!(loaded.report.scripts.execute.loaded, 1);
    let mut world = loaded.world;
    let (events, _) = dialogue_common::until_awaiting(&mut world, 50);
    assert_eq!(texts(&world), ["4"]);
    let r = ran(&events);
    let names: Vec<_> = r.iter().map(|x| x.0.as_str()).collect();
    let child = names.iter().position(|n| *n == "syn_child").expect("child");
    let node = names.iter().position(|n| *n == "syn_node").expect("node");
    assert!(child < node, "the nested script finishes first: {names:?}");
    assert!(
        matches!(r[node].2, ScriptSource::Dialogue(_)),
        "{:?}",
        r[node]
    );
}

#[test]
fn a_nested_action_start_conversation_reaches_the_dialogue_start_path() {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script("syn_main", vec![exec("syn_talk", tag("SYN_CREATURE"), 1)])
        .script(
            "syn_talk",
            vec![d(
                "ActionStartConversation",
                // Where it stands: the start range is not this test's rule.
                vec![
                    call("GetFirstPC", vec![]),
                    s(DLG),
                    E::I(0),
                    E::I(0),
                    E::I(1),
                ],
            )],
        )
        .on_module_load("syn_main");
    let mut world = m.load(ScriptMode::Strict).world;
    let events = run(&mut world, 3);
    let started: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStarted {
                owner,
                listener,
                source,
                ..
            } => Some((*owner, *listener, *source)),
            _ => None,
        })
        .collect();
    assert_eq!(
        started,
        [(
            ScriptObject::Entity(creature()),
            Some(player()),
            DialogueStartSource::Action {
                caller: ScriptObject::Entity(creature())
            }
        )]
    );
}

/// The shape of the `end_m01aa` creature hook: the dialogue hook hands off
/// to a generic script through `ExecuteScript` with an event number, and
/// that script begins the conversation when no listen pattern matched.
fn handing_off_module() -> TestModule {
    let mut m = interact_common::module();
    m.script("syn_ondlg", vec![exec("syn_hand", E::SelfObj, 1004)])
        .script(
            "syn_hand",
            vec![St::If(
                E::EqI(
                    Box::new(call("GetRunScriptVar", vec![])),
                    Box::new(E::I(1004)),
                ),
                vec![St::If(
                    E::EqI(
                        Box::new(call("GetListenPatternNumber", vec![])),
                        Box::new(E::I(-1)),
                    ),
                    vec![d("BeginConversation", vec![])],
                    vec![],
                )],
                vec![],
            )],
        )
        .hook("syn_c.utc", "ScriptDialogue", "syn_ondlg");
    m
}

fn click(world: &mut World, ticks: u64) -> Vec<CoreEvent> {
    let (mut events, _) = world.step(&[interact_common::cmd(
        1,
        interact(creature(), QueueMode::Replace),
    )]);
    for _ in 0..ticks {
        events.extend(world.step(&[]).0);
        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueStarted { .. }))
        {
            break;
        }
    }
    events
}

#[test]
fn an_interaction_whose_dialogue_hook_hands_off_starts_the_conversation() {
    let mut world = handing_off_module().load(ScriptMode::Strict).world;
    let events = click(&mut world, 2_000);
    let started: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStarted {
                owner,
                listener,
                source,
                ..
            } => Some((*owner, *listener, *source)),
            _ => None,
        })
        .collect();
    assert_eq!(
        started,
        [(
            ScriptObject::Entity(creature()),
            Some(player()),
            DialogueStartSource::Begin {
                caller: ScriptObject::Entity(creature()),
                in_dialog_hook: true
            }
        )]
    );
    let r = ran(&events);
    let hook = r.iter().position(|x| x.0 == "syn_ondlg").expect("hook ran");
    let hand = r
        .iter()
        .position(|x| x.0 == "syn_hand")
        .expect("hand-off ran");
    assert!(hand < hook, "the hand-off finishes inside the hook");
    assert_eq!(r[hook].2, ScriptSource::Hook(ScriptHook::Dialogue));
    assert_eq!(r[hand].1, ScriptObject::Entity(creature()));
    let st = &world.script_stats().expect("stats").execute;
    assert_eq!(st.listen_pattern_reads, 1);
}

#[test]
fn the_same_interaction_with_the_hand_off_script_missing_starts_nothing() {
    let mut m = handing_off_module();
    m.remove("syn_hand.ncs");
    let mut world = m.load(ScriptMode::Strict).world;
    let events = click(&mut world, 400);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueStarted { .. }))
    );
    assert!(ran(&events).iter().any(|x| x.0 == "syn_ondlg"));
    let st = &world.script_stats().expect("stats").execute;
    assert_eq!(st.missing.get("syn_hand"), Some(&1));
}

#[test]
fn runs_with_execute_script_are_deterministic() {
    let hash = || {
        let mut world = handing_off_module().load(ScriptMode::Strict).world;
        let mut events = click(&mut world, 2_000);
        events.extend(run(&mut world, 200));
        determinism_hash(&events, &world.snapshot()).expect("hash")
    };
    assert_eq!(hash(), hash());
}

#[test]
fn a_script_left_unrun_or_cut_off_is_written_to_the_log() {
    // Nested deeper than the limit: the refused run is named.
    let m = module_with(|m| {
        m.script(
            "syn_loop",
            vec![print("x"), exec("syn_loop", E::SelfObj, 1)],
        )
        .on_module_load("syn_loop");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    let warnings: Vec<String> = log_lines(&loaded.world)
        .into_iter()
        .filter(|t| t.starts_with("warning: "))
        .collect();
    assert_eq!(
        warnings,
        ["warning: script syn_loop not run: nested deeper than 8 runs"]
    );

    // A name the world did not load.
    let m = module_with(|m| {
        m.script("syn_main", vec![exec("syn_nope", E::SelfObj, 1)])
            .on_module_load("syn_main");
    });
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    assert_eq!(
        log_lines(&loaded.world),
        ["warning: script syn_nope not run: not found"]
    );

    // An endless script stops at the instruction cap and says so.
    let mut m = TestModule::new();
    m.script("syn_endless", vec![St::Forever])
        .on_module_load("syn_endless");
    let mut loaded = m.load(ScriptMode::Strict);
    run(&mut loaded.world, 1);
    assert_eq!(
        log_lines(&loaded.world),
        ["warning: script syn_endless stopped after 131071 instructions"]
    );
}
