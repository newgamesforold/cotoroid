// SPDX-License-Identifier: GPL-3.0-or-later

//! The screen fade a conversation line carries (ADR-0029 amendment 5): the
//! `FadeType`, `FadeColor`, `FadeDelay` and `FadeLength` of a DLG node, on
//! synthetic conversations. Nothing here comes from game content.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_formats::dlg::{Dlg, DlgNode};
use cotoroid_formats::gff::ResRef;
use cotoroid_protocol::{CoreEvent, FadeDirection, FadePhase, PresentationChange};

use dialogue_common::{conversation, embedded, entry, link, load, module_with, reply};
use scripts_common::{E, d};

const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

fn with_fade(mut node: DlgNode, kind: u8, delay: f32, length: f32, colour: [f32; 3]) -> DlgNode {
    node.fade_type = Some(kind);
    node.fade_delay = Some(delay);
    node.fade_length = Some(length);
    node.fade_color = Some(colour);
    node
}

fn one_line(node: DlgNode) -> Dlg {
    conversation(vec![node], vec![], vec![link(0)])
}

fn plain_line() -> DlgNode {
    entry(embedded("line"), vec![])
}

fn fades(events: &[CoreEvent]) -> Vec<PresentationChange> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation { change, .. }
                if matches!(change, PresentationChange::Fade { .. }) =>
            {
                Some(change.clone())
            }
            _ => None,
        })
        .collect()
}

/// Steps until a fade is reported, within `limit` ticks.
fn until_fade(world: &mut World, limit: u64) -> PresentationChange {
    for _ in 0..limit {
        let (events, _) = world.step(&[]);
        if let Some(change) = fades(&events).pop() {
            return change;
        }
    }
    panic!("no fade in {limit} ticks");
}

fn alpha_after(world: &mut World, ticks: u64) -> u16 {
    for _ in 0..ticks {
        world.step(&[]);
    }
    world.snapshot().presentation.fade.alpha_permille
}

#[test]
fn a_timed_in_covers_at_once_and_clears_after_its_delay() {
    let dlg = one_line(with_fade(plain_line(), 3, 0.5, 1.0, WHITE));
    let mut w = load(&module_with(&dlg)).world;
    assert_eq!(
        until_fade(&mut w, 30),
        PresentationChange::Fade {
            direction: FadeDirection::In,
            // The delay less the 0.1 s the fade's clock starts at.
            wait_ticks: 24,
            length_ticks: 60,
            colour: [1000, 1000, 1000],
        }
    );
    assert_eq!(w.snapshot().presentation.fade.alpha_permille, 1000);
    assert_eq!(alpha_after(&mut w, 24), 1000, "covered for the whole hold");
    assert_eq!(alpha_after(&mut w, 30), 500, "half way through the length");
    assert_eq!(alpha_after(&mut w, 30), 0);
    assert_eq!(w.snapshot().presentation.fade.phase, FadePhase::Clear);
}

#[test]
fn a_timed_out_ends_covered_and_stays() {
    let dlg = one_line(with_fade(plain_line(), 4, 0.0, 0.5, [0.0; 3]));
    let mut w = load(&module_with(&dlg)).world;
    assert_eq!(
        until_fade(&mut w, 30),
        PresentationChange::Fade {
            direction: FadeDirection::Out,
            wait_ticks: 0,
            length_ticks: 30,
            colour: [0, 0, 0],
        }
    );
    assert_eq!(alpha_after(&mut w, 30), 1000);
    assert_eq!(w.snapshot().presentation.fade.phase, FadePhase::Held);
}

#[test]
fn the_instant_kinds_ignore_the_length() {
    for (kind, direction) in [(1, FadeDirection::Out), (2, FadeDirection::In)] {
        let dlg = one_line(with_fade(plain_line(), kind, 0.25, 3.0, [0.0; 3]));
        let mut w = load(&module_with(&dlg)).world;
        assert_eq!(
            until_fade(&mut w, 30),
            PresentationChange::Fade {
                direction,
                wait_ticks: 9,
                length_ticks: 0,
                colour: [0, 0, 0],
            },
            "type {kind}"
        );
    }
}

#[test]
fn a_line_with_no_fade_or_an_unknown_type_leaves_the_screen_alone() {
    for node in [
        plain_line(),
        with_fade(plain_line(), 0, 1.0, 1.0, WHITE),
        with_fade(plain_line(), 9, 1.0, 1.0, WHITE),
    ] {
        let mut w = load(&module_with(&one_line(node))).world;
        for _ in 0..30 {
            let (events, snap) = w.step(&[]);
            assert!(fades(&events).is_empty());
            assert_eq!(snap.presentation.fade.alpha_permille, 0);
        }
    }
}

#[test]
fn a_fade_asked_for_by_the_lines_own_script_wins() {
    let mut node = with_fade(plain_line(), 3, 0.5, 1.0, WHITE);
    node.script = Some(ResRef::new("syn_fade"));
    let mut m = module_with(&one_line(node));
    m.script(
        "syn_fade",
        vec![d(
            "SetGlobalFadeOut",
            vec![E::F(0.0), E::F(0.0), E::F(0.0), E::F(0.0), E::F(0.0)],
        )],
    );
    let mut w = load(&m).world;
    assert!(matches!(
        until_fade(&mut w, 30),
        PresentationChange::Fade {
            direction: FadeDirection::Out,
            ..
        }
    ));
    assert_eq!(w.snapshot().presentation.fade.phase, FadePhase::Held);
}

/// Steps until the conversation has ended, within `limit` ticks.
fn until_ended(world: &mut World, limit: u64) {
    for _ in 0..limit {
        let (events, _) = world.step(&[]);
        if events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueEnded { .. }))
        {
            return;
        }
    }
    panic!("no end in {limit} ticks");
}

#[test]
fn a_screen_a_line_left_covered_clears_after_the_conversation() {
    let dlg = one_line(with_fade(plain_line(), 4, 0.0, 0.1, [0.0; 3]));
    let mut w = load(&module_with(&dlg)).world;
    until_ended(&mut w, 1200);
    let snap = w.snapshot();
    assert_eq!(snap.presentation.fade.direction, FadeDirection::In);
    assert_eq!(snap.presentation.fade.alpha_permille, 1000);
    assert_eq!(alpha_after(&mut w, 120), 1000, "held for the wait");
    assert_eq!(alpha_after(&mut w, 30), 0, "then clear");
}

/// (ADR-0029 amendment 32): a conversation that opens while the last one's
/// fade out still covers the screen is seen from its first line.
#[test]
fn a_new_conversation_clears_what_the_last_ones_line_left() {
    let mut dlg = one_line(with_fade(plain_line(), 4, 0.0, 0.1, [0.0; 3]));
    dlg.header.end_conversation = Some(ResRef::new("syn_again"));
    let mut m = module_with(&dlg);
    m.file(
        "syn_next.dlg",
        dialogue_common::bytes(&one_line(plain_line())),
    );
    m.script(
        "syn_again",
        dialogue_common::start_from_creature("syn_next"),
    );
    let mut w = load(&m).world;
    until_ended(&mut w, 1200);
    let mut started = false;
    for _ in 0..60 {
        let (events, snap) = w.step(&[]);
        started |= events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueStarted { .. }));
        if started {
            assert_eq!(snap.presentation.fade.alpha_permille, 0);
            return;
        }
        assert_eq!(snap.presentation.fade.alpha_permille, 1000);
    }
    panic!("the next conversation never came");
}

#[test]
fn a_scripts_own_fade_out_outlives_the_conversation() {
    let mut node = plain_line();
    node.script = Some(ResRef::new("syn_fade"));
    let mut m = module_with(&one_line(node));
    m.script(
        "syn_fade",
        vec![d(
            "SetGlobalFadeOut",
            vec![E::F(0.0), E::F(0.0), E::F(0.0), E::F(0.0), E::F(0.0)],
        )],
    );
    let mut w = load(&m).world;
    until_ended(&mut w, 1200);
    assert_eq!(alpha_after(&mut w, 300), 1000);
    assert_eq!(w.snapshot().presentation.fade.phase, FadePhase::Held);
}

#[test]
fn a_reply_carries_a_fade_too() {
    // A reply with no text is taken when the line ends.
    let reply = with_fade(reply(None, vec![]), 3, 0.0, 0.5, WHITE);
    let dlg = conversation(
        vec![entry(embedded("line"), vec![link(0)])],
        vec![reply],
        vec![link(0)],
    );
    let mut w = load(&module_with(&dlg)).world;
    assert_eq!(
        until_fade(&mut w, 1200),
        PresentationChange::Fade {
            direction: FadeDirection::In,
            wait_ticks: 0,
            length_ticks: 30,
            colour: [1000, 1000, 1000],
        }
    );
}

/// The ticks of the first line's start and of the conversation's end.
fn line_start_and_end(world: &mut World, limit: u64) -> (u64, u64) {
    let mut start = None;
    for _ in 0..limit {
        let (events, _) = world.step(&[]);
        for e in &events {
            match e {
                CoreEvent::DialogueNodeEntered { tick, .. } if start.is_none() => {
                    start = Some(tick.0);
                }
                CoreEvent::DialogueEnded { tick, .. } => {
                    return (start.expect("a line started"), tick.0);
                }
                _ => {}
            }
        }
    }
    panic!("no end in {limit} ticks");
}

fn fade_waiting_line(wait_flags: Option<u32>) -> Dlg {
    // 180 ticks of text under a 300-tick fade in.
    let mut node = with_fade(entry(embedded("abc"), vec![]), 3, 0.1, 5.0, [0.0; 3]);
    node.wait_flags = wait_flags;
    one_line(node)
}

#[test]
fn a_line_with_wait_flag_8_ends_only_when_its_fade_has_finished() {
    let mut w = load(&module_with(&fade_waiting_line(Some(8)))).world;
    let (start, end) = line_start_and_end(&mut w, 1200);
    assert_eq!(
        end - start,
        300,
        "held past its 180 ticks until the fade ends"
    );

    let mut w = load(&module_with(&fade_waiting_line(None))).world;
    let (start, end) = line_start_and_end(&mut w, 1200);
    assert_eq!(
        end - start,
        180,
        "without the flag the fade runs on beside it"
    );
}

#[test]
fn wait_flag_8_waits_for_nothing_when_no_fade_runs() {
    let mut node = entry(embedded("abc"), vec![]);
    node.wait_flags = Some(8);
    let mut w = load(&module_with(&one_line(node))).world;
    let (start, end) = line_start_and_end(&mut w, 1200);
    assert_eq!(end - start, 180);
}

#[test]
fn a_skip_still_ends_a_line_held_for_its_fade() {
    use cotoroid_protocol::CoreCommand;
    use dialogue_common::{cmd, player};
    let mut w = load(&module_with(&fade_waiting_line(Some(8)))).world;
    let mut start = None;
    while start.is_none() {
        let (events, _) = w.step(&[]);
        start = events.iter().find_map(|e| match e {
            CoreEvent::DialogueNodeEntered { tick, .. } => Some(tick.0),
            _ => None,
        });
    }
    let start = start.unwrap();
    let mut node = None;
    for _ in 0..200 {
        node = w.step(&[]).1.dialogue.map(|v| v.node);
    }
    let node = node.expect("still held at 200 ticks");
    let mut ended = None;
    for i in 0..5 {
        let cmds = if i == 0 {
            vec![cmd(
                1,
                CoreCommand::SkipNode {
                    actor: player(),
                    node,
                },
            )]
        } else {
            vec![]
        };
        let (events, _) = w.step(&cmds);
        if let Some(t) = events.iter().find_map(|e| match e {
            CoreEvent::DialogueEnded { tick, .. } => Some(tick.0),
            _ => None,
        }) {
            ended = Some(t);
            break;
        }
    }
    assert!(ended.is_some_and(|t| t - start < 300), "the skip ended it");
}

#[test]
fn a_lines_fade_out_starts_from_clear_even_on_a_covered_screen() {
    // An instant fade out covers the screen, then a timed fade out clears it
    // at once, holds clear for its delay and darkens again.
    let first = with_fade(entry(embedded("abc"), vec![link(0)]), 1, 0.0, 0.0, [0.0; 3]);
    let second = with_fade(entry(embedded("abc"), vec![]), 4, 0.6, 0.5, [0.0; 3]);
    let dlg = conversation(
        vec![first, second],
        vec![reply(None, vec![link(1)])],
        vec![link(0)],
    );
    let mut w = load(&module_with(&dlg)).world;
    until_fade(&mut w, 30);
    assert_eq!(
        alpha_after(&mut w, 1),
        1000,
        "the first line covers the screen"
    );
    let second_fade = until_fade(&mut w, 400);
    assert_eq!(
        second_fade,
        PresentationChange::Fade {
            direction: FadeDirection::Out,
            wait_ticks: 30,
            length_ticks: 30,
            colour: [0, 0, 0],
        }
    );
    assert_eq!(
        w.snapshot().presentation.fade.alpha_permille,
        0,
        "cleared at once"
    );
    assert_eq!(alpha_after(&mut w, 29), 0, "clear for the hold");
    assert_eq!(alpha_after(&mut w, 16), 500, "half way");
    assert_eq!(alpha_after(&mut w, 15), 1000);
}

/// Line 0 fades out over 0.1 s; a blank reply, itself an instant fade out,
/// leads to `next` (the Sunry trial's recess before its verdict).
fn faded_then(next: DlgNode, script: Option<&str>) -> Dlg {
    let mut first = with_fade(entry(embedded("abc"), vec![link(0)]), 4, 0.0, 0.1, [0.0; 3]);
    first.script = script.map(ResRef::new);
    let through = with_fade(reply(None, vec![link(1)]), 1, 0.0, 0.0, [0.0; 3]);
    conversation(vec![first, next], vec![through], vec![link(0)])
}

/// Steps to the second entry; the alpha on the tick it is entered.
fn alpha_at_second_entry(world: &mut World) -> u16 {
    let mut seen = 0;
    for _ in 0..1200 {
        let (events, snap) = world.step(&[]);
        seen += events
            .iter()
            .filter(|e| matches!(e, CoreEvent::DialogueNodeEntered { .. }))
            .count();
        if seen >= 2 {
            return snap.presentation.fade.alpha_permille;
        }
    }
    panic!("the second entry never came");
}

#[test]
fn a_timed_line_without_a_fade_lifts_a_lines_fade_out() {
    let mut w = load(&module_with(&faded_then(
        entry(embedded("abc"), vec![]),
        None,
    )))
    .world;
    assert_eq!(alpha_at_second_entry(&mut w), 0, "clear at once");
    assert_eq!(alpha_after(&mut w, 30), 0);
    assert_eq!(w.snapshot().presentation.fade.phase, FadePhase::Clear);
}

/// (ADR-0029 amendment 16): a blank entry with FadeType 0
/// clears a line's fade out too.
#[test]
fn a_blank_fade_type_0_entry_clears_a_lines_fade_out() {
    let mut w = load(&module_with(&faded_then(entry(None, vec![]), None))).world;
    assert_eq!(alpha_at_second_entry(&mut w), 0);
    assert_eq!(w.presentation_stats().count("line_fade_lifted"), 1);
}

/// A reply with FadeType 0 clears nothing (here the reply has
/// none, and the next entry carries a fade of its own, so no lift happens).
#[test]
fn a_reply_with_fade_type_0_clears_nothing() {
    let next = with_fade(entry(embedded("abc"), vec![]), 4, 5.0, 1.0, [0.0; 3]);
    let mut dlg = faded_then(next, None);
    dlg.replies[0].fade_type = None;
    let mut w = load(&module_with(&dlg)).world;
    let _ = alpha_at_second_entry(&mut w);
    assert_eq!(w.presentation_stats().count("line_fade_lifted"), 0);
}

#[test]
fn a_scripts_fade_out_is_not_lifted_by_the_next_line() {
    // The first line's script fades out; the reply carries no fade, so the
    // script's fade is still the one in force when the second line comes.
    let mut dlg = faded_then(entry(embedded("abc"), vec![]), Some("syn_fade"));
    dlg.replies[0].fade_type = None;
    let mut m = module_with(&dlg);
    m.script(
        "syn_fade",
        vec![d(
            "SetGlobalFadeOut",
            vec![E::F(0.0), E::F(0.0), E::F(0.0), E::F(0.0), E::F(0.0)],
        )],
    );
    let mut w = load(&m).world;
    assert_eq!(alpha_at_second_entry(&mut w), 1000);
}
