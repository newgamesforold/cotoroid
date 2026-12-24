// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Live words (chain tools): words that wait for an event and
//! words that name what they act on, on the synthetic module. No game
//! content.

use crate::scripts_common;

use std::cell::RefCell;
use std::rc::Rc;

use cotoroid_cli::live_words::{Engine, Rewriter, Shared, Sidecar, State, is_live_tick, summarize};
use cotoroid_cli::module_cmd::parse_move;
use cotoroid_cli::module_combat::parse_attack;
use cotoroid_cli::module_deferred::Pending;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::DriverState;
use cotoroid_core::world_save::run::{RunOutcome, RunPlan, run_resumable_watched};
use cotoroid_core::{LoadedModule, ScheduledCommand, World, number_commands};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, WorldSnapshot};
use scripts_common::{E, TestModule, act, call, d, s};

fn module() -> LoadedModule {
    let at = call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]);
    let make = call("CreateObject", vec![E::I(1), s("t_new"), at, E::I(0)]);
    let mut m = TestModule::new();
    let base = m.current("syn_c.utc").expect("template");
    m.file("t_new.utc", base);
    m.set(
        "t_new.utc",
        "TemplateResRef",
        Value::ResRef(ResRef::new("t_new")),
    );
    m.set("t_new.utc", "Tag", Value::ExoString("T_NEW".to_owned()));
    m.script(
        "t_make",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d("SetLocalNumber", vec![make, E::I(0), E::I(7)])]),
            ],
        )],
    );
    m.on_module_load("t_make");
    m.load(ScriptMode::Strict)
}

/// Words to a script and an engine, the way `module run` does it.
fn build(loaded: &LoadedModule, words: &[(&str, String)]) -> (Vec<ScheduledCommand>, Shared) {
    let view = loaded.world.module_view().unwrap();
    let player = view.player;
    let mut rw = Rewriter::default();
    let mut pending = Pending::default();
    let mut script = Vec::new();
    for (flag, word) in words {
        let w = rw.word(word).unwrap();
        script.push(match *flag {
            "--attack" => parse_attack(&w, view, &mut pending).unwrap(),
            "--move" => parse_move(&w, player, view.entry.z_mm).unwrap(),
            other => panic!("{other}"),
        });
    }
    let (live, mut plain): (Vec<_>, Vec<_>) =
        script.into_iter().partition(|c| is_live_tick(c.tick));
    number_commands(&mut plain, 1);
    let mut engine = Engine::new(&rw.specs, &live, pending).unwrap();
    engine.chatty = false;
    (plain, Rc::new(RefCell::new(engine)))
}

fn run(
    world: World,
    script: &[ScheduledCommand],
    engine: &Shared,
    driver: DriverState,
    end: u64,
) -> RunOutcome {
    let e1 = engine.clone();
    let mut frontend = move |t: u64, w: &World, _: &WorldSnapshot| e1.borrow_mut().step(t, w);
    let e2 = engine.clone();
    let mut watch = move |t: u64, ev: &[CoreEvent]| e2.borrow_mut().watch(t, ev);
    run_resumable_watched::<cotoroid_core::CoreError>(
        world,
        RunPlan {
            script,
            end_tick: end,
            plan: None,
            forced: &[],
            tick_hashes: false,
        },
        driver,
        &mut frontend,
        &mut watch,
        &mut |_, _, _| Ok(()),
    )
    .unwrap()
}

fn made(loaded: &LoadedModule) -> EntityId {
    let (script, engine) = build(loaded, &[]);
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(1),
        250,
    );
    out.world.created_descriptors()[0].id
}

fn point(x: i64, y: i64) -> String {
    format!("{x},{y}")
}

#[test]
fn a_name_resolves_at_the_tick_the_word_fires() {
    let loaded = module();
    let made = made(&loaded);
    let (script, engine) = build(&loaded, &[("--attack", "300:#0:tag=T_NEW".to_owned())]);
    assert!(script.is_empty());
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(1),
        320,
    );
    let e = engine.borrow();
    assert_eq!(e.words[0].state, State::Fired(300));
    assert!(matches!(
        e.emitted[0].2,
        CoreCommand::Attack { target, .. } if target == made
    ));
    assert_eq!(out.driven.len(), 1);
    let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 320);
    assert!(sum.text.contains("1 live (1 sent)"), "{}", sum.text);
}

#[test]
fn a_name_that_resolves_to_nothing_fails_loudly_and_counts() {
    let loaded = module();
    let (script, engine) = build(
        &loaded,
        &[
            ("--attack", "300:#0:tag=NOPE".to_owned()),
            ("--attack", "5:#0:tag=T_NEW".to_owned()),
            ("--attack", "300:#0:tag=T_NEW/2".to_owned()),
        ],
    );
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(1),
        320,
    );
    let e = engine.borrow();
    assert_eq!(e.failed().len(), 3);
    let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 320);
    assert_eq!(sum.bad, 3);
    assert!(sum.text.contains("live failed 3"), "{}", sum.text);
}

#[test]
fn a_word_waits_for_an_arrival_and_is_sent_n_ticks_later() {
    let loaded = module();
    let entry = loaded.world.module_view().unwrap().entry;
    let there = point(entry.x_mm + 2000, entry.y_mm);
    let back = point(entry.x_mm, entry.y_mm);
    let (script, engine) = build(
        &loaded,
        &[
            ("--move", format!("10:{there}")),
            ("--move", format!("after:arrived:role=player+7:{back}")),
        ],
    );
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(10),
        2000,
    );
    let reached = out
        .report
        .events
        .iter()
        .find_map(|e| match e {
            CoreEvent::TargetReached { tick, .. } => Some(tick.0),
            _ => None,
        })
        .expect("the first move reaches its target");
    let e = engine.borrow();
    assert_eq!(
        e.words[0].state,
        State::Fired(reached + 7),
        "{:?}",
        e.words[0]
    );
}

#[test]
fn a_wait_that_never_comes_times_out_and_is_reported() {
    let loaded = module();
    let (script, engine) = build(
        &loaded,
        &[(
            "--attack",
            "after:conversation-end@timeout=40:#0:#0".to_owned(),
        )],
    );
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(1),
        100,
    );
    {
        let e = engine.borrow();
        assert!(
            matches!(e.words[0].state, State::Failed { tick: 41, .. }),
            "{:?}",
            e.words[0].state
        );
        let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 100);
        assert_eq!(sum.bad, 1);
        // A failed word fails the run, short or not.
        assert!(sum.fails(0, false));
        assert!(sum.fails(0, true));
    }
    // Without a timeout the word is "never sent" at the end of the run.
    let (script, engine) = build(
        &loaded,
        &[("--attack", "after:conversation-end:#0:#0".to_owned())],
    );
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(1),
        100,
    );
    let e = engine.borrow();
    let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 100);
    assert!(sum.text.contains("never sent"), "{}", sum.text);
    // A word still waiting fails a whole run; only a run that says it is short lets it by.
    assert_eq!((sum.bad, sum.unfinished), (0, 1));
    assert!(sum.fails(0, false));
    assert!(!sum.fails(0, true));
    // A refused deferred word fails it either way.
    assert!(sum.fails(1, true));
}

#[test]
fn live_words_give_the_same_hash_twice_and_across_a_resume() {
    let loaded = module();
    let entry = loaded.world.module_view().unwrap().entry;
    let there = point(entry.x_mm + 2000, entry.y_mm);
    let back = point(entry.x_mm, entry.y_mm);
    let words = [
        ("--move", format!("10:{there}")),
        ("--move", format!("after:arrived:role=player+40:{back}")),
        ("--attack", "300:#0:tag=T_NEW".to_owned()),
    ];
    let end = 3000;
    let first_id = 10;
    let uninterrupted = || {
        let (script, engine) = build(&loaded, &words);
        run(
            loaded.world.clone(),
            &script,
            &engine,
            DriverState::starting_at(first_id),
            end,
        )
    };
    let full = uninterrupted();
    assert_eq!(full.report.hash, uninterrupted().report.hash);
    assert_eq!(full.driven.len(), 2, "both live words were sent");
    // Stopped at `at` and resumed from the world, the driver and the saved
    // wait state: before the arrival, inside the wait, between the two live
    // words and after both.
    for at in [30, 200, 280, 1500] {
        let (script, engine_a) = build(&loaded, &words);
        let part = run(
            loaded.world.clone(),
            &script,
            &engine_a,
            DriverState::starting_at(first_id),
            at,
        );
        let json = serde_json::to_string(&engine_a.borrow().sidecar(at)).unwrap();
        let side: Sidecar = serde_json::from_str(&json).unwrap();
        let (script_b, engine_b) = build(&loaded, &words);
        engine_b.borrow_mut().begin(at, Some(&side)).unwrap();
        let rest = run(part.world, &script_b, &engine_b, part.driver, end);
        assert_eq!(
            rest.report.hash,
            full.tail_hash(at).unwrap(),
            "resume at {at}"
        );
    }
}

#[test]
fn a_resume_without_a_wait_state_refuses_words_it_cannot_place() {
    let loaded = module();
    let (_, engine) = build(
        &loaded,
        &[("--attack", "after:combat-end:#0:#0".to_owned())],
    );
    assert!(engine.borrow_mut().begin(500, None).is_err());
    // A floor at or after the save, or a tick word before it, is fine.
    let (_, engine) = build(
        &loaded,
        &[("--attack", "after:combat-end@from=500:#0:#0".to_owned())],
    );
    assert!(engine.borrow_mut().begin(500, None).is_ok());
    let (_, engine) = build(&loaded, &[("--attack", "100:#0:tag=T_NEW".to_owned())]);
    engine.borrow_mut().begin(500, None).unwrap();
    assert_eq!(engine.borrow().words[0].state, State::Skipped);
}

#[test]
fn a_sequence_gates_each_word_on_the_ones_before_it() {
    let loaded = module();
    let entry = loaded.world.module_view().unwrap().entry;
    let there = point(entry.x_mm + 2000, entry.y_mm);
    let back = point(entry.x_mm, entry.y_mm);
    // Written out of order on purpose: the sequence, not the list, orders them.
    let words = [
        ("--attack", "after:prev+20@o=3:#0:tag=T_NEW".to_owned()),
        ("--move", format!("after:prev+50@o=1:{there}")),
        ("--move", format!("after:arrived:role=player+5@o=2:{back}")),
    ];
    let (script, engine) = build(&loaded, &words);
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(10),
        3000,
    );
    let reached = out
        .report
        .events
        .iter()
        .find_map(|e| match e {
            CoreEvent::TargetReached { tick, .. } => Some(tick.0),
            _ => None,
        })
        .expect("the first move reaches its target");
    let e = engine.borrow();
    let at: Vec<State> = e.words.iter().map(|w| w.state.clone()).collect();
    assert_eq!(
        at,
        vec![
            State::Fired(reached + 5 + 20),
            State::Fired(50),
            State::Fired(reached + 5)
        ]
    );
}

/// Words that wait for a level, a death or a journal entry (chain restart): the
/// engine is fed the events by hand and stepped in a world that has the creature.
#[test]
fn a_word_waits_for_a_pending_level_a_death_or_a_journal_entry() {
    use cotoroid_protocol::{DeathCause, JournalSource, Tick};
    let loaded = module();
    let player = loaded.world.module_view().unwrap().player;
    let made = made(&loaded);
    let (_, none) = build(&loaded, &[]);
    let world = run(
        loaded.world.clone(),
        &[],
        &none,
        DriverState::starting_at(1),
        250,
    )
    .world;
    let words = [
        (
            "--move",
            "after:level-pending:role=player+3@o=1:0,0".to_owned(),
        ),
        ("--move", "after:died:tag=T_NEW+4@o=2:0,0".to_owned()),
        ("--move", "after:journal:q_one/20+5@o=3:0,0".to_owned()),
        ("--move", "after:journal:q_two+6@o=4:0,0".to_owned()),
    ];
    let (_, engine) = build(&loaded, &words);
    let xp = |level_pending| CoreEvent::ExperienceChanged {
        tick: Tick(100),
        creature: player,
        experience: 1000,
        change: 75,
        level_pending,
    };
    let journal = |quest: &str, state| CoreEvent::JournalUpdated {
        tick: Tick(100),
        quest: quest.to_owned(),
        state,
        previous: None,
        source: JournalSource::Script,
    };
    let mut e = engine.borrow_mut();
    // A gain that leaves no level pending is no anchor.
    e.watch(100, &[xp(false)]);
    let _ = e.step(101, &world);
    assert_eq!(e.words[0].state, State::Waiting);
    e.watch(110, &[xp(true)]);
    let _ = e.step(111, &world);
    assert!(matches!(
        e.words[0].state,
        State::Armed { fire_at: 113, .. }
    ));
    let _ = e.step(113, &world);
    assert_eq!(e.words[0].state, State::Fired(113));
    // The death of the named creature, after the level word was sent.
    e.watch(
        200,
        &[CoreEvent::Died {
            tick: Tick(200),
            entity: made,
            killer: None,
            cause: DeathCause::Damage,
        }],
    );
    let _ = e.step(201, &world);
    assert!(matches!(
        e.words[1].state,
        State::Armed { fire_at: 204, .. }
    ));
    let _ = e.step(204, &world);
    assert_eq!(e.words[1].state, State::Fired(204));
    // A journal entry of another state does not count, the right one does (the quest name
    // is compared in lower case); a quest with no state wanted takes any.
    e.watch(300, &[journal("q_one", 10)]);
    let _ = e.step(301, &world);
    assert_eq!(e.words[2].state, State::Waiting);
    e.watch(310, &[journal("Q_ONE", 20)]);
    let _ = e.step(311, &world);
    assert!(matches!(
        e.words[2].state,
        State::Armed { fire_at: 315, .. }
    ));
    let _ = e.step(315, &world);
    assert_eq!(e.words[2].state, State::Fired(315));
    e.watch(320, &[journal("q_two", 1)]);
    let _ = e.step(321, &world);
    assert!(matches!(
        e.words[3].state,
        State::Armed { fire_at: 326, .. }
    ));
}

/// (ADR-0027 amendment 14) A companion outside the party gains plot experience and may have a
/// level pending, but only a party member can take one: a word waiting for that creature's level
/// does not fire while it is outside the party.
#[test]
fn a_pending_level_does_not_fire_the_word_while_the_member_lies_dead() {
    use cotoroid_protocol::Tick;
    let loaded = module();
    let (_, none) = build(&loaded, &[]);
    let mut world = run(
        loaded.world.clone(),
        &[],
        &none,
        DriverState::starting_at(1),
        250,
    )
    .world;
    let p = world.player().unwrap();
    assert!(world.test_edit_sheet(p, |s| {
        s.max_hit_points = 10;
        s.hit_points = 0;
    }));
    assert!(world.is_dead(p));
    let words = [("--move", "after:level-pending+3@o=1:0,0".to_owned())];
    let (_, engine) = build(&loaded, &words);
    let mut e = engine.borrow_mut();
    e.watch(
        110,
        &[CoreEvent::ExperienceChanged {
            tick: Tick(110),
            creature: p,
            experience: 1000,
            change: 75,
            level_pending: true,
        }],
    );
    for t in 111..120 {
        let _ = e.step(t, &world);
    }
    assert_eq!(e.words[0].state, State::Waiting, "not sent to the dead");
}

#[test]
fn a_pending_level_of_a_creature_outside_the_party_does_not_fire_the_word() {
    use cotoroid_protocol::Tick;
    let loaded = module();
    let made = made(&loaded);
    let (_, none) = build(&loaded, &[]);
    let world = run(
        loaded.world.clone(),
        &[],
        &none,
        DriverState::starting_at(1),
        250,
    )
    .world;
    assert!(!world.control().party().contains(&made));
    let words = [(
        "--move",
        "after:level-pending:tag=T_NEW+3@o=1:0,0".to_owned(),
    )];
    let (_, engine) = build(&loaded, &words);
    let mut e = engine.borrow_mut();
    e.watch(
        110,
        &[CoreEvent::ExperienceChanged {
            tick: Tick(110),
            creature: made,
            experience: 1000,
            change: 75,
            level_pending: true,
        }],
    );
    for t in 111..120 {
        let _ = e.step(t, &world);
    }
    assert_eq!(e.words[0].state, State::Waiting);
}

/// The synthetic module with a `NoClicksFor(seconds)` taken at module load.
fn locked_module(seconds: f32) -> LoadedModule {
    let mut m = TestModule::new();
    m.script("t_lock", vec![d("NoClicksFor", vec![E::F(seconds)])]);
    m.on_module_load("t_lock");
    m.load(ScriptMode::Strict)
}

/// The first tick at which the world holds no `NoClicks` lock.
fn released(world: &World, from: u64, limit: u64) -> u64 {
    use cotoroid_protocol::LockKind;
    let mut w = world.clone();
    for _ in 0..limit {
        let (_, snap) = w.step(&[]);
        if snap.tick.0 >= from
            && !snap
                .control
                .locks
                .iter()
                .any(|l| l.kind == LockKind::NoClicks)
        {
            return snap.tick.0;
        }
    }
    panic!("the lock was not released within {limit} ticks");
}

/// A one-shot word due under a script's `NoClicksFor` waits for the lock to
/// run out instead of being sent, refused and lost (chain re-run, w23).
#[test]
fn a_one_shot_word_waits_for_a_script_click_lock() {
    let loaded = locked_module(2.0);
    let entry = loaded.world.module_view().unwrap().entry;
    let there = point(entry.x_mm + 2000, entry.y_mm);
    let words = [("--move", format!("after:prev+20@o=1:{there}"))];
    let (script, engine) = build(&loaded, &words);
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(10),
        400,
    );
    let free = released(&loaded.world, 1, 400);
    let e = engine.borrow();
    let State::Fired(at) = e.words[0].state else {
        panic!("{:?}", e.words[0]);
    };
    assert!(
        at >= free && at > 30,
        "sent at {at}, lock released at {free}"
    );
    let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 400);
    assert_eq!(sum.bad, 0, "{}", sum.text);
    assert!(sum.text.contains("accepted 1"), "{}", sum.text);
}

/// A goal walk whose orders are refused under a long `NoClicksFor` is not
/// failed for being refused 60 times in a row: the lock runs out and the walk
/// goes on (chain re-run, w23).
#[test]
fn a_goal_walk_outlasts_a_script_click_lock() {
    let loaded = locked_module(40.0);
    let entry = loaded.world.module_view().unwrap().entry;
    let there = point(entry.x_mm + 2000, entry.y_mm);
    let words = [("--move", format!("after:prev+20@o=1@fight=30:{there}"))];
    let (script, engine) = build(&loaded, &words);
    let out = run(
        loaded.world.clone(),
        &script,
        &engine,
        DriverState::starting_at(10),
        6000,
    );
    let e = engine.borrow();
    assert!(e.failed().is_empty(), "{:?}", e.words[0]);
    assert!(
        out.report
            .events
            .iter()
            .any(|ev| matches!(ev, CoreEvent::TargetReached { .. })),
        "the walk reaches its goal after the lock"
    );
}
