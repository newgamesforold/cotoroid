// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run --steer-follow` combined with `--dialogue-choose`
//! (ADR-0012 amendment 4) on the synthetic module with a hand-built DLG:
//! the two schedules merge in tick order, the follower holds while the
//! conversation holds control, a steer sent anyway gets ADR-0014's result,
//! and the printed `--steer` / `--reply` words replay to the same hash. No
//! game content.

// The core's synthetic script module and statement compiler (test-only).
use crate::scripts_common;

use cotoroid_cli::module_control::{
    FOLLOW_REACH_MM, parse_steer, run_follow_with_dialogue, steer_words,
};
use cotoroid_cli::module_dialogue::{parse_reply, reply_words};
use cotoroid_core::script::ScriptMode;
use cotoroid_core::{
    DialoguePlan, ScheduledCommand, number_commands, run_scheduled_keep, run_with_dialogue,
};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::LocString;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, Facing, Gait, Position, RejectReason,
};
use scripts_common::{TestModule, act, call, d, s, tag};

fn text(strref: u32) -> Option<LocString> {
    Some(LocString {
        strref: Some(strref),
        substrings: Vec::new(),
    })
}

fn link(index: u32) -> DlgLink {
    DlgLink {
        index: Some(index),
        ..DlgLink::default()
    }
}

/// One entry with two replies that end the conversation.
fn dlg() -> Dlg {
    let mut d = Dlg::default();
    d.entries.push(DlgNode {
        text: text(5),
        reply_links: Some(vec![link(0), link(1)]),
        ..DlgNode::default()
    });
    for n in [6, 7] {
        d.replies.push(DlgNode {
            text: text(n),
            entry_links: Some(vec![]),
            ..DlgNode::default()
        });
    }
    d.starting.push(link(0));
    d
}

/// The creature starts the conversation with the player at module load.
fn module() -> TestModule {
    let mut m = TestModule::new();
    m.script(
        "syn_start",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d(
                    "ActionStartConversation",
                    // Where it stands: the start range is not this test's rule.
                    vec![
                        call("GetFirstPC", vec![]),
                        s("syn_dlg"),
                        scripts_common::E::I(0),
                        scripts_common::E::I(0),
                        scripts_common::E::I(1),
                    ],
                )]),
            ],
        )],
    )
    .file("syn_dlg.dlg", dlg().to_bytes().expect("dlg bytes"))
    .on_module_load("syn_start");
    m
}

/// Round the wall to the far side of room 0 (`cotoroid_core::synthetic`).
const GOAL: Position = Position {
    x_mm: 5_000,
    y_mm: 1_500,
    z_mm: 0,
};

const TICKS: u64 = 1_500;

fn ended_tick(events: &[CoreEvent]) -> u64 {
    events
        .iter()
        .find_map(|e| match e {
            CoreEvent::DialogueEnded { tick, .. } => Some(tick.0),
            _ => None,
        })
        .expect("the conversation ended")
}

#[test]
fn steering_and_dialogue_replies_merge_in_tick_order() {
    let loaded = module().load(ScriptMode::Strict);
    let world = loaded.world;
    let player = world.player().expect("player");
    let run = run_follow_with_dialogue(
        world.clone(),
        &[],
        (1, GOAL),
        TICKS,
        &DialoguePlan { choices: vec![1] },
    )
    .expect("combined run");

    // One prompt, answered with reply 1; the conversation ended.
    assert_eq!(run.prompts.len(), 1, "{:?}", run.prompts);
    assert_eq!(run.prompts[0].chosen, 1);
    let ended = ended_tick(&run.report.events);
    let reply_tick = run.replies[0].tick;
    assert!(reply_tick < ended + 1, "the reply ends the conversation");

    // The follower sent nothing while the conversation held control, and
    // steered after it: every steer is after the end, the last one stops.
    assert!(run.steers.len() >= 2, "{}", steer_words(&run.steers));
    // (The first steer, in tick 1, precedes the start in tick 2.)
    let started = run
        .report
        .events
        .iter()
        .find_map(|e| match e {
            CoreEvent::DialogueStarted { tick, .. } => Some(tick.0),
            _ => None,
        })
        .expect("the conversation started");
    assert!(
        run.steers
            .iter()
            .all(|s| s.tick < started || s.tick > ended),
        "a steer inside the conversation ({started}..={ended}): {}",
        steer_words(&run.steers)
    );
    assert!(
        run.steers.iter().any(|s| s.tick > ended),
        "steering resumed"
    );
    assert!(matches!(
        run.steers.last().map(|s| &s.command),
        Some(CoreCommand::Steer {
            gait: Gait::Stop,
            ..
        })
    ));

    // No command was rejected: nothing was sent into the conversation.
    let rejected = run
        .report
        .events
        .iter()
        .filter(|e| {
            matches!(
                e,
                CoreEvent::CommandResult {
                    outcome: CommandOutcome::Rejected(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(rejected, 0);

    // The player ended at the goal, on the walkable mesh.
    let (p, _) = run.world.placement(player).expect("player");
    let (dx, dy) = (p.x_mm - GOAL.x_mm, p.y_mm - GOAL.y_mm);
    assert!(
        dx * dx + dy * dy <= FOLLOW_REACH_MM * FOLLOW_REACH_MM,
        "{p:?}"
    );

    // Ids: steers first (no script), then the reply.
    assert_eq!(run.steers[0].id.0, 1);
    assert_eq!(run.replies[0].id.0, run.steers.len() as u64 + 1);

    // The same flags give the same hash.
    let again = run_follow_with_dialogue(
        world.clone(),
        &[],
        (1, GOAL),
        TICKS,
        &DialoguePlan { choices: vec![1] },
    )
    .expect("again");
    assert_eq!(run.report.hash, again.report.hash);

    // The printed words replay to the same hash.
    let mut words: Vec<ScheduledCommand> = steer_words(&run.steers)
        .split(' ')
        .map(|w| parse_steer(w, player).expect("steer word"))
        .collect();
    for w in reply_words(&run.replies).split("--reply ").skip(1) {
        words.push(parse_reply(w.trim(), player).expect("reply word"));
    }
    number_commands(&mut words, 1);
    let (replayed, _) = run_scheduled_keep(world, &words, TICKS).expect("replay");
    assert_eq!(replayed.hash, run.report.hash);
}

#[test]
fn a_steer_sent_into_a_conversation_is_rejected_as_wrong_context() {
    let loaded = module().load(ScriptMode::Strict);
    let player = loaded.world.player().expect("player");
    // An explicit steer while the conversation holds control (it starts in
    // tick 2 and awaits a reply for a long while).
    let mut script = vec![ScheduledCommand {
        tick: 10,
        id: cotoroid_protocol::CommandId(0),
        command: CoreCommand::Steer {
            actor: player,
            heading: Facing(0),
            gait: Gait::Run,
        },
    }];
    number_commands(&mut script, 1);
    let run = run_follow_with_dialogue(
        loaded.world,
        &script,
        (1, GOAL),
        TICKS,
        &DialoguePlan { choices: vec![0] },
    )
    .expect("combined run");
    let outcome = run.report.events.iter().find_map(|e| match e {
        CoreEvent::CommandResult { id, outcome, .. } if id.0 == 1 => Some(*outcome),
        _ => None,
    });
    assert_eq!(
        outcome,
        Some(CommandOutcome::Rejected(RejectReason::WrongContext))
    );
    // The follower still reaches the goal after the conversation.
    let (p, _) = run.world.placement(player).expect("player");
    let (dx, dy) = (p.x_mm - GOAL.x_mm, p.y_mm - GOAL.y_mm);
    assert!(dx * dx + dy * dy <= FOLLOW_REACH_MM * FOLLOW_REACH_MM);
}

#[test]
fn without_a_follower_the_dialogue_driver_is_unchanged() {
    // `run_with_dialogue` is the driver with no driver: same hash as before
    // the combination existed for a conversation-only run.
    let loaded = module().load(ScriptMode::Strict);
    let plan = DialoguePlan { choices: vec![1] };
    let (a, _, replies, _) =
        run_with_dialogue(loaded.world.clone(), &[], TICKS, &plan, 1).expect("plain");
    let mut script = replies;
    number_commands(&mut script, 1);
    let (b, _) = run_scheduled_keep(loaded.world, &script, TICKS).expect("replay");
    assert_eq!(a.hash, b.hash);
}
