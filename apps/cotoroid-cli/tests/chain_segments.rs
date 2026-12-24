// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Segments of a chain: a seam is a place in the word sequence, and the words after
//! it give the same run from its save as they do in one long run. On the synthetic module; no
//! game content.

use crate::scripts_common;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use cotoroid_cli::live_words::{
    Engine, Mark, Rewriter, Shared, Sidecar, State, Trigger, is_live_tick, parse_after,
    parse_choose,
};
use cotoroid_cli::module_cmd::parse_move;
use cotoroid_cli::module_combat::parse_attack;
use cotoroid_cli::module_deferred::Pending;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::DriverState;
use cotoroid_core::world_save::run::{RunOutcome, RunPlan, run_resumable_until};
use cotoroid_core::{LoadedModule, ScheduledCommand, World, number_commands};
use cotoroid_protocol::{CommandId, CoreCommand, CoreEvent, EntityId, WorldSnapshot};
use scripts_common::TestModule;

type Words = Vec<(&'static str, String, Option<Mark>)>;

fn module() -> LoadedModule {
    TestModule::new().load(ScriptMode::Strict)
}

fn seam(name: &str) -> Mark {
    Mark::Seam {
        name: name.to_owned(),
        path: PathBuf::from(name),
    }
}

fn save(name: &str) -> Mark {
    Mark::Save {
        name: name.to_owned(),
        path: PathBuf::from(name),
    }
}

/// Words to a script and an engine, the way `module run` does it. A word with a mark sends
/// nothing; a segment's later words are the same list without the earlier ones.
fn build(
    loaded: &LoadedModule,
    words: &[(&str, String, Option<Mark>)],
) -> (Vec<ScheduledCommand>, Shared) {
    let view = loaded.world.module_view().unwrap();
    let player = view.player;
    let mut rw = Rewriter::default();
    let mut pending = Pending::default();
    let mut script = Vec::new();
    let mut marks = Vec::new();
    for (flag, word, mark) in words {
        let w = rw.word(word).unwrap();
        if let Some(m) = mark {
            let tick: u64 = w.parse().unwrap();
            marks.push((tick, m.clone()));
            script.push(ScheduledCommand {
                tick,
                id: CommandId(0),
                command: CoreCommand::SetLeader {
                    actor: EntityId::new(0, 0),
                },
            });
            continue;
        }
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
    for (place, m) in marks {
        engine.set_mark(place, m);
    }
    (plain, Rc::new(RefCell::new(engine)))
}

/// What a run looks like at a mark: the world, the driver and the wait state after its tick.
struct AtMark {
    name: String,
    tick: u64,
    world: World,
    driver: DriverState,
    side: Sidecar,
}

/// As `module run` does it: marks are taken after their tick's step, and the engine may end the
/// run.
fn run(
    world: World,
    script: &[ScheduledCommand],
    engine: &Shared,
    driver: DriverState,
    end: u64,
) -> (RunOutcome, Vec<AtMark>) {
    let e1 = engine.clone();
    let mut frontend = move |t: u64, w: &World, _: &WorldSnapshot| e1.borrow_mut().step(t, w);
    let e2 = engine.clone();
    let mut watch = move |t: u64, ev: &[CoreEvent]| e2.borrow_mut().watch(t, ev);
    let e3 = engine.clone();
    let mut at_marks = Vec::new();
    let mut observe =
        |tick: u64, w: &World, d: &DriverState| -> Result<(), cotoroid_core::CoreError> {
            let due = e3.borrow_mut().take_due();
            for (mark, _) in due {
                // Through the file format, as a save does it.
                let json = serde_json::to_string(&e3.borrow().sidecar(tick)).unwrap();
                at_marks.push(AtMark {
                    name: mark.name().to_owned(),
                    tick,
                    world: w.clone(),
                    driver: d.clone(),
                    side: serde_json::from_str(&json).unwrap(),
                });
            }
            Ok(())
        };
    let e4 = engine.clone();
    let mut stop = move |t: u64| e4.borrow_mut().wants_stop(t);
    let out = run_resumable_until::<cotoroid_core::CoreError>(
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
        &mut observe,
        &mut stop,
    )
    .unwrap();
    (out, at_marks)
}

fn start() -> DriverState {
    DriverState::starting_at(10)
}

fn fired(engine: &Shared, i: usize) -> u64 {
    match engine.borrow().words[i].state {
        State::Fired(t) => t,
        ref other => panic!("word {i}: {other:?}"),
    }
}

fn points(loaded: &LoadedModule) -> (String, String) {
    let entry = loaded.world.module_view().unwrap().entry;
    (
        format!("{},{}", entry.x_mm + 2000, entry.y_mm),
        format!("{},{}", entry.x_mm, entry.y_mm),
    )
}

/// There, a seam on arrival, and back: the walk back is the part after the seam.
fn walk_words(loaded: &LoadedModule) -> Words {
    let (there, back) = points(loaded);
    vec![
        ("--move", format!("after:prev+1@o=100:{there}"), None),
        (
            "--seam",
            "after:arrived:role=player+40@o=200".to_owned(),
            Some(seam("one")),
        ),
        ("--move", format!("after:prev+5@o=300:{back}"), None),
        (
            "--move",
            format!("after:arrived:role=player+20@o=400:{there}"),
            None,
        ),
    ]
}

fn walk(
    loaded: &LoadedModule,
    words: &[(&str, String, Option<Mark>)],
) -> (RunOutcome, Vec<AtMark>, Shared) {
    let (script, engine) = build(loaded, words);
    let (out, marks) = run(loaded.world.clone(), &script, &engine, start(), 3000);
    (out, marks, engine)
}

#[test]
fn a_seam_releases_what_follows_from_the_next_tick() {
    let loaded = module();
    let words = walk_words(&loaded);
    let (_, marks, engine) = walk(&loaded, &words);
    assert_eq!(marks.len(), 1);
    let at = marks[0].tick;
    assert_eq!(fired(&engine, 1), at);
    assert_eq!(engine.borrow().floor, at + 1);
    assert_eq!(marks[0].side.floor, at + 1);
    // `prev` counts from the tick the seam lets go of it.
    assert_eq!(fired(&engine, 2), at + 1 + 5);

    // A word that would go in the seam's own tick goes in the next one.
    let mut plus0 = words;
    plus0[2].1 = plus0[2].1.replace("prev+5", "prev");
    let (_, marks, engine) = walk(&loaded, &plus0);
    assert_eq!(
        fired(&engine, 2),
        marks[0].tick + 1,
        "not in the seam's tick"
    );
}

/// The heart of a segment: the words after the seam alone, from what was saved at it, are the
/// run the long run went on with. Both ways: the whole list passed again, and only the later
/// words.
#[test]
fn the_words_after_a_seam_alone_give_the_same_run_from_its_save() {
    let loaded = module();
    let words = walk_words(&loaded);
    let (full, marks, full_engine) = walk(&loaded, &words);
    let m = &marks[0];
    assert_eq!(m.name, "one");
    assert_eq!(full.driven.len(), 3);

    let (script, engine) = build(&loaded, &words);
    engine.borrow_mut().begin(m.tick, Some(&m.side)).unwrap();
    let (rest, _) = run(m.world.clone(), &script, &engine, m.driver.clone(), 3000);
    assert_eq!(rest.report.hash, full.tail_hash(m.tick).unwrap());

    let (script, engine) = build(&loaded, &words[2..]);
    {
        let mut e = engine.borrow_mut();
        e.lenient = true;
        e.begin(m.tick, Some(&m.side)).unwrap();
    }
    let (alone, _) = run(m.world.clone(), &script, &engine, m.driver.clone(), 3000);
    assert_eq!(alone.report.hash, full.tail_hash(m.tick).unwrap());
    assert_eq!(fired(&engine, 0), fired(&full_engine, 2));
    assert_eq!(fired(&engine, 1), fired(&full_engine, 3));
}

#[test]
fn a_later_word_is_refused_unless_the_resume_is_a_segment() {
    let loaded = module();
    let words = walk_words(&loaded);
    let (_, marks, _) = walk(&loaded, &words);
    let m = &marks[0];
    let (there, _) = points(&loaded);
    let mut more = words;
    // Not of the sequence: nothing says what became of it before the save.
    more.push((
        "--move",
        format!("after:arrived:role=player+5:{there}"),
        None,
    ));
    let (_, engine) = build(&loaded, &more);
    assert!(engine.borrow_mut().begin(m.tick, Some(&m.side)).is_err());
    let (_, engine) = build(&loaded, &more);
    engine.borrow_mut().lenient = true;
    assert!(engine.borrow_mut().begin(m.tick, Some(&m.side)).is_ok());
}

#[test]
fn a_save_word_holds_nobody_up_and_changes_nothing() {
    let loaded = module();
    let plain = walk_words(&loaded);
    let (without, _, _) = walk(&loaded, &plain);

    let mut far = plain.clone();
    far.insert(
        2,
        (
            "--save-at",
            "after:prev+100000@o=250".to_owned(),
            Some(save("far")),
        ),
    );
    let (out, marks, engine) = walk(&loaded, &far);
    assert_eq!(
        out.report.hash, without.report.hash,
        "a far save holds nothing up"
    );
    assert_eq!(marks.iter().filter(|m| m.name == "far").count(), 0);
    assert!(matches!(
        engine.borrow().words[2].state,
        State::Armed { .. } | State::Waiting
    ));

    let mut near = plain;
    near.insert(
        2,
        (
            "--save-at",
            "after:prev+7@o=250".to_owned(),
            Some(save("near")),
        ),
    );
    let (out, marks, _) = walk(&loaded, &near);
    assert_eq!(out.report.hash, without.report.hash, "nor does a near one");
    let seam_tick = marks.iter().find(|m| m.name == "one").unwrap().tick;
    let save_tick = marks.iter().find(|m| m.name == "near").unwrap().tick;
    assert_eq!(save_tick, seam_tick + 1 + 7);
}

#[test]
fn a_wait_word_sends_nothing_and_holds_up_what_follows() {
    let loaded = module();
    let (there, back) = points(&loaded);
    let words: Words = vec![
        ("--move", format!("after:prev+1@o=100:{there}"), None),
        (
            "--wait",
            "after:arrived:role=player@o=200".to_owned(),
            Some(Mark::Wait),
        ),
        ("--move", format!("after:prev+3@o=300:{back}"), None),
    ];
    let (out, marks, engine) = walk(&loaded, &words);
    assert!(marks.is_empty(), "a wait saves nothing");
    assert_eq!(out.driven.len(), 2, "a wait sends nothing");
    assert!(
        fired(&engine, 1) > fired(&engine, 0) + 10,
        "held up until the arrival"
    );
    assert_eq!(fired(&engine, 2), fired(&engine, 1) + 3);
}

#[test]
fn the_end_seam_ends_the_run_after_its_tick() {
    let loaded = module();
    let words = walk_words(&loaded);
    let (script, engine) = build(&loaded, &words);
    engine.borrow_mut().end_seam = Some("one".to_owned());
    let (out, marks) = run(loaded.world.clone(), &script, &engine, start(), 3000);
    assert_eq!(marks.len(), 1);
    assert_eq!(
        out.world.tick().0,
        marks[0].tick,
        "the world ends at the seam"
    );
    assert_eq!(engine.borrow().words[2].state, State::Waiting);
}

#[test]
fn a_failed_word_ends_the_run_when_asked() {
    let loaded = module();
    let words: Words = vec![(
        "--attack",
        "after:prev+1@o=100:#0:tag=NOBODY".to_owned(),
        None,
    )];
    let (script, engine) = build(&loaded, &words);
    engine.borrow_mut().fail_fast = Some(50);
    let (out, _) = run(loaded.world.clone(), &script, &engine, start(), 3000);
    assert!(out.world.tick().0 < 200, "{}", out.world.tick().0);
    assert_eq!(engine.borrow().failed().len(), 1);
}

#[test]
fn a_stalled_sequence_ends_the_run_when_asked() {
    let loaded = module();
    let words: Words = vec![(
        "--attack",
        "after:journal:never_comes/1@o=100:#0:#0".to_owned(),
        None,
    )];
    let (script, engine) = build(&loaded, &words);
    engine.borrow_mut().stall = Some(100);
    let (out, _) = run(loaded.world.clone(), &script, &engine, start(), 3000);
    assert!(out.world.tick().0 <= 110, "{}", out.world.tick().0);
    let (script, engine) = build(&loaded, &words);
    let (out, _) = run(loaded.world.clone(), &script, &engine, start(), 300);
    assert_eq!(out.world.tick().0, 300, "not asked, it runs on");
}

#[test]
fn a_rule_of_another_segment_is_not_unused_here() {
    let loaded = module();
    let (_, engine) = build(&loaded, &[]);
    let rule = parse_choose("dlg_x:1:1").unwrap();
    let key = rule.key();
    engine.borrow_mut().set_rules(vec![rule]);
    assert_eq!(engine.borrow().unused_rules(), vec![key.clone()]);
    engine.borrow_mut().foreign.insert(key);
    assert!(engine.borrow().unused_rules().is_empty());
}

#[test]
fn the_new_options_of_a_word_parse() {
    let (t, rest) = parse_after("after:level-pending@every@atleast=3@upto=4:x").unwrap();
    assert_eq!(rest, "x");
    assert!(matches!(
        t,
        Trigger::After {
            every: true,
            atleast: Some(3),
            upto: Some(4),
            ..
        }
    ));
    let (t, _) = parse_after("after:prev@fight=30,heal=50,finish=1:y").unwrap();
    assert!(matches!(t, Trigger::After { fight: Some(_), .. }));
    let (t, _) = parse_after("after:prev@until=dlg_x:y").unwrap();
    assert!(matches!(t, Trigger::After { until: Some(_), .. }));
    assert!(parse_after("after:prev@atleast=lots:y").is_err());
}

/// A standing word that says `@until-seam` ends with the first seam after it in the list; a plain
/// `@every` word, and a standing word after the seam, go on. The ending is in the wait state, so
/// a resume from the seam's save does not bring the word back.
#[test]
fn a_standing_word_with_until_seam_ends_at_the_next_seam() {
    let loaded = module();
    let (there, _) = points(&loaded);
    let mut words = walk_words(&loaded);
    // Never met in this module: the words only stand.
    let standing = |extra: &str| {
        (
            "--move",
            format!("after:died:role=player@every{extra}:{there}"),
            None,
        )
    };
    words.insert(0, standing("@until-seam"));
    words.insert(0, standing(""));
    words.push(standing("@until-seam"));
    let (_, marks, engine) = walk(&loaded, &words);
    let at = marks[0].tick;
    let e = engine.borrow();
    assert_eq!(e.words[1].state, State::Fired(at), "ended by the seam");
    assert_eq!(e.words[0].state, State::Waiting, "plain @every stands on");
    assert_eq!(e.words[6].state, State::Waiting, "after the seam: stands");
    drop(e);

    // Through the wait-state file of the seam's save.
    let json = serde_json::to_string(&marks[0].side).unwrap();
    let side: Sidecar = serde_json::from_str(&json).unwrap();
    let (_, engine) = build(&loaded, &words);
    engine.borrow_mut().begin(at, Some(&side)).unwrap();
    let e = engine.borrow();
    assert_eq!(e.words[1].state, State::Fired(at));
    assert_eq!(e.words[0].state, State::Waiting);
    assert_eq!(e.words[6].state, State::Waiting);
}

#[test]
fn until_seam_without_every_is_refused() {
    assert!(parse_after("after:died:role=player@until-seam").is_err());
    assert!(parse_after("after:died:role=player@every@until-seam").is_ok());
}
