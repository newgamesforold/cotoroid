// SPDX-License-Identifier: GPL-3.0-or-later

//! Property: random synthetic conversations (links in and out of range,
//! conditions that pass, fail, abort or are missing, empty texts, delays)
//! driven by random reply choices and random dialogue commands never panic,
//! keep the dialogue state settled between ticks and the context consistent
//! with the view, and are deterministic (ADR-0018).

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::{DialoguePlan, ScheduledCommand, number_commands, run_with_dialogue};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::ResRef;
use cotoroid_protocol::{CommandId, CoreCommand, DialogueKind, DialogueNodeId, PlayContext};
use proptest::prelude::*;

use dialogue_common::*;
use scripts_common::{E, St, call};

const CONDITIONS: [Option<&str>; 5] = [
    None,
    Some("syn_ct"),
    Some("syn_cf"),
    Some("syn_cmissing"),
    Some("syn_cabort"),
];

fn arb_link(targets: u32) -> impl Strategy<Value = DlgLink> {
    (0..targets + 2, 0..CONDITIONS.len()).prop_map(|(i, c)| DlgLink {
        index: Some(i),
        active: CONDITIONS[c].map(ResRef::new),
        ..DlgLink::default()
    })
}

fn arb_node(
    links: impl Strategy<Value = Vec<DlgLink>>,
    entry: bool,
) -> impl Strategy<Value = DlgNode> {
    (
        links,
        prop::option::of(0u32..40),
        prop::option::of(prop_oneof![Just(0u32), Just(1), Just(0xFFFF_FFFF)]),
        any::<bool>(),
    )
        .prop_map(move |(links, text, delay, script)| DlgNode {
            text: text.and_then(strref),
            delay,
            script: script.then(|| ResRef::new("syn_node")),
            quest: (text == Some(7)).then(|| "syn_q".to_owned()),
            quest_entry: text,
            reply_links: entry.then(|| links.clone()),
            entry_links: (!entry).then_some(links),
            ..DlgNode::default()
        })
}

fn arb_dlg() -> impl Strategy<Value = Dlg> {
    (1u32..5, 0u32..5).prop_flat_map(|(n, m)| {
        (
            prop::collection::vec(
                arb_node(prop::collection::vec(arb_link(m), 0..4), true),
                n as usize,
            ),
            prop::collection::vec(
                arb_node(prop::collection::vec(arb_link(n), 0..3), false),
                m as usize,
            ),
            prop::collection::vec(arb_link(n), 0..3),
            prop::option::of(0u8..2),
        )
            .prop_map(|(entries, replies, starting, skippable)| {
                let mut d = conversation(entries, replies, starting);
                d.header.skippable = skippable;
                d.header.end_conversation = Some(ResRef::new("syn_node"));
                d.header.end_conver_abort = Some(ResRef::new("syn_node"));
                d
            })
    })
}

fn arb_commands() -> impl Strategy<Value = Vec<(u64, u8, u64, u32)>> {
    prop::collection::vec((1u64..300, 0u8..4, 0u64..6, 0u32..4), 0..12)
}

fn module(dlg: &Dlg) -> scripts_common::TestModule {
    let mut m = module_with(dlg);
    m.script("syn_ct", const_condition(1));
    m.script("syn_cf", const_condition(0));
    m.script(
        "syn_cabort",
        vec![St::Local(call("TestNotImplemented", vec![E::I(1)]))],
    );
    m.script(
        "syn_node",
        vec![scripts_common::d(
            "SetGlobalNumber",
            vec![scripts_common::s("syn_num"), E::I(3)],
        )],
    );
    m
}

fn script(raw: &[(u64, u8, u64, u32)]) -> Vec<ScheduledCommand> {
    let mut out: Vec<ScheduledCommand> = raw
        .iter()
        .map(|&(tick, kind, node, reply)| {
            let node = DialogueNodeId(node);
            let command = match kind {
                0 => select(node, reply),
                1 => CoreCommand::SkipNode {
                    actor: player(),
                    node,
                },
                2 => CoreCommand::AbortConversation { actor: player() },
                _ => CoreCommand::Wait,
            };
            ScheduledCommand {
                tick,
                id: CommandId(0),
                command,
            }
        })
        .collect();
    number_commands(&mut out, 1);
    out
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, .. ProptestConfig::default() })]

    #[test]
    fn random_conversations_never_panic_and_are_deterministic(
        dlg in arb_dlg(),
        choices in prop::collection::vec(0u32..4, 0..6),
        raw in arb_commands(),
    ) {
        let m = module(&dlg);
        let plan = DialoguePlan { choices };
        let commands = script(&raw);
        let first = u64::try_from(commands.len()).unwrap() + 1;
        let (a, world, gen_a, _) =
            run_with_dialogue(load(&m).world, &commands, 400, &plan, first).unwrap();
        let (b, _, gen_b, _) =
            run_with_dialogue(load(&m).world, &commands, 400, &plan, first).unwrap();
        prop_assert_eq!(&a.hash, &b.hash);
        prop_assert_eq!(gen_a, gen_b);
        prop_assert!(world.dialogue().unwrap().is_settled());

        // Step by step: settled after every tick, and the context follows
        // the view.
        let mut world = load(&m).world;
        for tick in 1..=400u64 {
            let batch: Vec<_> = commands
                .iter()
                .filter(|c| c.tick == tick)
                .map(ScheduledCommand::envelope)
                .collect();
            let (_, snap) = world.step(&batch);
            prop_assert!(world.dialogue().unwrap().is_settled());
            let in_conversation = snap
                .dialogue
                .as_ref()
                .is_some_and(|d| d.kind != DialogueKind::Bark);
            prop_assert_eq!(
                in_conversation,
                matches!(snap.control.context, PlayContext::Conversation { .. })
            );
            if let Some(d) = &snap.dialogue {
                prop_assert!(d.replies.iter().all(|r| (r.reply as usize) < dlg.replies.len()));
                prop_assert!((d.entry as usize) < dlg.entries.len());
            }
        }
    }
}
