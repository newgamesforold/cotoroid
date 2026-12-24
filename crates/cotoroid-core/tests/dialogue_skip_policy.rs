// SPDX-License-Identifier: GPL-3.0-or-later

//! The skip policy, a host option of the frontend (ADR-0018 amendment 5):
//! `SkipNode` is refused `NotSkippable` for an unskippable conversation under
//! `Content` (the default) and accepted under `All`; the option is in no
//! snapshot, event or hash. Synthetic module and DLGs only.

use crate::dialogue_common;

use cotoroid_core::{SkipPolicy, determinism_hash};
use cotoroid_protocol::{CoreCommand, CoreEvent, DialoguePhase, RejectReason};

use dialogue_common::*;

fn unskippable() -> cotoroid_formats::dlg::Dlg {
    let mut dlg = two_step();
    dlg.header.skippable = Some(0);
    dlg
}

fn skip_once(policy: SkipPolicy, dlg: &cotoroid_formats::dlg::Dlg) -> Option<RejectReason> {
    let mut world = load(&module_with(dlg)).world;
    world.set_skip_policy(policy);
    let (_, snap) = run(&mut world, 3);
    let node = snap.dialogue.expect("a conversation").node;
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::SkipNode {
            actor: player(),
            node,
        },
    )]);
    rejected(&events, 1)
}

#[test]
fn the_default_policy_is_content() {
    let world = load(&module_with(&two_step())).world;
    assert_eq!(world.skip_policy(), SkipPolicy::Content);
}

#[test]
fn an_unskippable_conversation_is_refused_under_content() {
    assert_eq!(
        skip_once(SkipPolicy::Content, &unskippable()),
        Some(RejectReason::NotSkippable)
    );
}

#[test]
fn an_unskippable_conversation_is_skipped_under_all() {
    assert_eq!(skip_once(SkipPolicy::All, &unskippable()), None);
    let mut world = load(&module_with(&unskippable())).world;
    world.set_skip_policy(SkipPolicy::All);
    let (_, snap) = run(&mut world, 3);
    let view = snap.dialogue.expect("a conversation");
    assert!(!view.skippable, "the view still shows the file's flag");
    assert!(matches!(view.phase, DialoguePhase::Speaking { .. }));
    let (events, snap) = world.step(&[cmd(
        1,
        CoreCommand::SkipNode {
            actor: player(),
            node: view.node,
        },
    )]);
    assert!(
        events.iter().any(
            |e| matches!(e, CoreEvent::DialogueNodeSkipped { node, .. } if *node == view.node)
        )
    );
    assert_eq!(snap.dialogue.unwrap().phase, DialoguePhase::AwaitingReply);
}

#[test]
fn under_all_a_paused_or_awaiting_conversation_is_still_refused() {
    let mut world = load(&module_with(&unskippable())).world;
    world.set_skip_policy(SkipPolicy::All);
    let (_, snap) = until_awaiting(&mut world, 2_000);
    let node = snap.dialogue.expect("a conversation").node;
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::SkipNode {
            actor: player(),
            node,
        },
    )]);
    assert_eq!(rejected(&events, 1), Some(RejectReason::NotSkippable));
}

/// The option is a host setting: with it unused (no skip asked) the events and
/// snapshot, so the determinism hash, are the same under either policy, and a
/// clone keeps it while a snapshot carries nothing of it.
#[test]
fn the_policy_is_not_in_the_snapshot_or_the_hash_when_unused() {
    let hash = |policy: SkipPolicy| {
        let mut world = load(&module_with(&unskippable())).world;
        world.set_skip_policy(policy);
        let (events, snap) = run(&mut world, 120);
        determinism_hash(&events, &snap).expect("hash")
    };
    assert_eq!(hash(SkipPolicy::Content), hash(SkipPolicy::All));
}

// ---- NodeUnskippable (KotOR II, provisional) ---------------------------------

/// `two_step` with `NodeUnskippable` = `flag` on entry 0, in a conversation
/// the file marks skippable.
fn entry_marked(flag: Option<i32>) -> cotoroid_formats::dlg::Dlg {
    let mut dlg = two_step();
    dlg.header.skippable = Some(1);
    dlg.entries[0].node_unskippable = flag;
    dlg
}

fn first_line(
    dlg: &cotoroid_formats::dlg::Dlg,
    policy: SkipPolicy,
) -> (bool, Option<RejectReason>) {
    let mut world = load(&module_with(dlg)).world;
    world.set_skip_policy(policy);
    let (_, snap) = run(&mut world, 3);
    let view = snap.dialogue.expect("a conversation");
    assert!(matches!(view.phase, DialoguePhase::Speaking { .. }));
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::SkipNode {
            actor: player(),
            node: view.node,
        },
    )]);
    (view.skippable, rejected(&events, 1))
}

#[test]
fn a_line_marked_unskippable_cannot_be_skipped_in_a_skippable_conversation() {
    assert_eq!(
        first_line(&entry_marked(Some(1)), SkipPolicy::Content),
        (false, Some(RejectReason::NotSkippable))
    );
}

#[test]
fn a_line_without_the_mark_or_with_zero_skips_as_before() {
    for flag in [None, Some(0)] {
        assert_eq!(
            first_line(&entry_marked(flag), SkipPolicy::Content),
            (true, None),
            "{flag:?}"
        );
    }
}

#[test]
fn the_mark_survives_the_dlg_writer() {
    let dlg = entry_marked(Some(1));
    let bytes = dlg.to_bytes().expect("writes");
    let back = cotoroid_formats::dlg::Dlg::parse(&bytes).expect("reads");
    assert_eq!(back.entries[0].node_unskippable, Some(1));
}

#[test]
fn the_all_policy_skips_a_line_marked_unskippable() {
    assert_eq!(first_line(&entry_marked(Some(1)), SkipPolicy::All).1, None);
}
