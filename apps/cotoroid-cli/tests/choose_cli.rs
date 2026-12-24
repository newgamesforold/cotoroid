// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]
#![allow(dead_code)]

//! Keyed reply choice (`--choose DIALOGUE:NODE:IDX[@VISIT]`, chain restart), on the
//! synthetic conversation. No game content, no simulation crate touched.

use crate::dialogue_common;

use std::cell::RefCell;
use std::rc::Rc;

use cotoroid_cli::live_words::{Engine, Sidecar, parse_choose, summarize};
use cotoroid_cli::module_deferred::Pending;
use cotoroid_core::world_save::DriverState;
use cotoroid_core::world_save::run::{RunPlan, run_resumable_watched};
use cotoroid_protocol::{CoreEvent, WorldSnapshot};
use dialogue_common::{DLG, load, module_with, two_step};

/// A run of the synthetic conversation answered by keyed rules only (no dialogue plan);
/// returns the events and the engine.
fn play(rules: &[String], end: u64) -> (Vec<CoreEvent>, Rc<RefCell<Engine>>) {
    play_skipping(rules, &[], end)
}

fn play_skipping(
    rules: &[String],
    skips: &[String],
    end: u64,
) -> (Vec<CoreEvent>, Rc<RefCell<Engine>>) {
    let loaded = load(&module_with(&two_step()));
    let mut engine = Engine::new(&[], &[], Pending::default()).unwrap();
    engine.chatty = false;
    engine.set_rules(rules.iter().map(|r| parse_choose(r).unwrap()).collect());
    engine.set_skips(skips.to_vec());
    let shared = Rc::new(RefCell::new(engine));
    let e1 = shared.clone();
    let mut frontend = move |t: u64, w: &cotoroid_core::World, s: &WorldSnapshot| {
        let mut e = e1.borrow_mut();
        let mut v = e.step(t, w);
        v.extend(e.answer(s));
        v
    };
    let e2 = shared.clone();
    let mut watch = move |t: u64, ev: &[CoreEvent]| e2.borrow_mut().watch(t, ev);
    let out = run_resumable_watched::<cotoroid_core::CoreError>(
        loaded.world,
        RunPlan {
            script: &[],
            end_tick: end,
            plan: None,
            forced: &[],
            tick_hashes: false,
        },
        DriverState::starting_at(1),
        &mut frontend,
        &mut watch,
        &mut |_, _, _| Ok(()),
    )
    .unwrap();
    (out.report.events, shared)
}

/// The entry of the prompt, from what the engine counted.
fn prompt_entry() -> u64 {
    let (_, e) = play(&["unrelated:0:0".to_owned()], 600);
    let e = e.borrow();
    let key = e.keyed.visits.keys().next().expect("a prompt").clone();
    key.rsplit('/').next().unwrap().parse().unwrap()
}

fn chosen(events: &[CoreEvent]) -> Vec<u32> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueReplyChosen {
                automatic: false,
                index,
                ..
            } => Some(*index),
            _ => None,
        })
        .collect()
}

#[test]
fn a_keyed_rule_picks_the_reply_of_its_node_and_other_prompts_take_the_first() {
    // No rule: the engine answers nothing and the conversation waits.
    let (events, _) = play(&[], 600);
    let node = prompt_entry();
    assert!(chosen(&events).is_empty());
    // A rule for this node and conversation.
    let (events, _) = play(&[format!("{DLG}:{node}:1")], 600);
    assert_eq!(chosen(&events), vec![1]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueEnded { .. }))
    );
    // Rules for another node, another conversation, or a later visit change nothing: the
    // prompt takes the first reply.
    for rule in [
        format!("{DLG}:{}:1", node + 100),
        format!("other:{node}:1"),
        format!("{DLG}:{node}:1@2"),
    ] {
        let (events, _) = play(std::slice::from_ref(&rule), 600);
        assert_eq!(chosen(&events), vec![0], "{rule}");
    }
    // The first visit, named, and an index the prompt does not offer (falls back to the first).
    let (events, _) = play(&[format!("{DLG}:{node}:1@1")], 600);
    assert_eq!(chosen(&events), vec![1]);
    let (events, _) = play(&[format!("{DLG}:{node}:9")], 600);
    assert_eq!(chosen(&events), vec![0]);
}

#[test]
fn a_keyed_run_gives_the_same_hash_twice_and_its_state_rides_in_the_sidecar() {
    let node = prompt_entry();
    let rule = format!("{DLG}:{node}:1");
    let (a2, e1) = play(std::slice::from_ref(&rule), 600);
    let (b2, _) = play(std::slice::from_ref(&rule), 600);
    assert_eq!(a2, b2);
    let json = serde_json::to_string(&e1.borrow().sidecar(600)).unwrap();
    let side: Sidecar = serde_json::from_str(&json).unwrap();
    assert_eq!(side.keyed.visits.get(&format!("{DLG}/{node}")), Some(&1));
    assert!(side.keyed.dialogues.values().any(|d| d == DLG));
}

/// A rule that answered nothing is counted: a stale reply must not pass silently.
#[test]
fn a_rule_that_never_answered_is_reported_and_one_that_did_is_not() {
    let node = prompt_entry();
    let used = format!("{DLG}:{node}:1");
    let later = format!("{DLG}:{node}:1@2");
    let not_offered = format!("{DLG}:{}:0", node + 100);
    let (_, e) = play(&[used.clone(), later.clone(), not_offered.clone()], 600);
    assert_eq!(e.borrow().unused_rules(), vec![later, not_offered]);
    // An index the prompt does not offer answered nothing either.
    let stale = format!("{DLG}:{node}:9");
    let (_, e) = play(std::slice::from_ref(&stale), 600);
    assert_eq!(e.borrow().unused_rules(), vec![stale]);
    // It rides in the sidecar, so a resumed run knows.
    let (_, e) = play(std::slice::from_ref(&used), 600);
    let side = e.borrow().sidecar(600);
    assert!(side.keyed.used.contains(&used));
    let sum = summarize(&[], &[], Some(&e.borrow()), &[], 600);
    assert_eq!((sum.bad, sum.unfinished), (0, 0));
    let (_, e) = play(&[format!("{DLG}:{node}:1@2")], 600);
    let sum = summarize(&[], &[], Some(&e.borrow()), &[], 600);
    assert_eq!((sum.bad, sum.unfinished), (0, 1));
    assert!(sum.text.contains("reply rule never used"), "{}", sum.text);
}

/// `--choose DIALOGUE:skip` skips each line as soon as it may be, and one that met no such
/// conversation is reported like a rule that answered nothing.
#[test]
fn a_skip_rule_cuts_the_lines_short_and_one_never_used_is_reported() {
    let awaited = |events: &[CoreEvent]| {
        events
            .iter()
            .find_map(|e| match e {
                CoreEvent::DialogueAwaitingReply { tick, .. } => Some(tick.0),
                _ => None,
            })
            .expect("a prompt")
    };
    let (slow, _) = play(&[], 600);
    let (fast, e) = play_skipping(&[], &[DLG.to_ascii_lowercase()], 600);
    assert!(awaited(&fast) < awaited(&slow));
    assert!(e.borrow().unused_rules().is_empty());
    let (_, e) = play_skipping(&[], &["other".to_owned()], 600);
    assert_eq!(e.borrow().unused_rules(), vec!["other:skip".to_owned()]);
}

#[test]
fn choose_words_parse() {
    let r = parse_choose("Tar02_Larrim:18:1").unwrap();
    assert_eq!(
        (r.dialogue.as_str(), r.node, r.reply, r.visit),
        ("tar02_larrim", 18, 1, None)
    );
    assert_eq!(parse_choose("d:5:2@3").unwrap().visit, Some(3));
    for bad in ["", "d:1", "d:x:1", "d:1:y", ":1:1", "d:1:1@z", "d:1:1:1"] {
        assert!(parse_choose(bad).is_err(), "{bad}");
    }
}
