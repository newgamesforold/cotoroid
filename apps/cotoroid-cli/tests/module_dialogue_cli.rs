// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialogue reports of `module run` and `content dialogue` on the
//! synthetic module with a hand-built DLG and hand-assembled scripts
//! (ADR-0018). No game content.

// The core's synthetic script module and statement compiler (test-only).
use crate::scripts_common;

use cotoroid_cli::module_dialogue::{
    globals_changed, parse_reply, render_answers, render_content, render_state_changes,
    render_stats, render_trace,
};
use cotoroid_core::script::ScriptMode;
use cotoroid_core::{DialoguePlan, number_commands, run_scheduled_keep, run_with_dialogue};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::{LocString, ResRef};
use scripts_common::{E, TestModule, act, call, d, s, tag};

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

/// One entry (sets a global, updates a quest), two replies that end it.
fn dlg() -> Dlg {
    let mut d = Dlg::default();
    d.entries.push(DlgNode {
        text: text(5),
        script: Some(ResRef::new("syn_node")),
        quest: Some("syn_quest".into()),
        quest_entry: Some(10),
        reply_links: Some(vec![link(0), link(1)]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        text: text(6),
        entry_links: Some(vec![]),
        ..DlgNode::default()
    });
    d.replies.push(DlgNode {
        text: text(7),
        entry_links: Some(vec![]),
        ..DlgNode::default()
    });
    d.starting.push(link(0));
    d.header.end_conversation = Some(ResRef::new("syn_end"));
    d
}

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
                    vec![call("GetFirstPC", vec![]), s("syn_dlg")],
                )]),
            ],
        )],
    )
    .script(
        "syn_node",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    )
    .script(
        "syn_end",
        vec![d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)])],
    )
    .file("syn_dlg.dlg", dlg().to_bytes().expect("dlg bytes"))
    .on_module_load("syn_start");
    m
}

#[test]
fn a_chosen_reply_runs_to_the_end_and_the_reports_agree() {
    let loaded = module().load(ScriptMode::Fallback);
    let report = &loaded.report.scripts.dialogues;
    assert_eq!(report.loaded, 1, "{report:?}");
    let before = loaded.world.scripts().map(|s| s.globals.clone()).unwrap();
    let (run, world, generated, prompts) = run_with_dialogue(
        loaded.world.clone(),
        &[],
        500,
        &DialoguePlan { choices: vec![1] },
        1,
    )
    .expect("run");

    // One prompt, answered with reply 1.
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert_eq!((prompts[0].offered, prompts[0].chosen), (2, 1));
    let words = render_answers(&generated, &prompts);
    assert!(words.starts_with("reply words (1): --reply "), "{words}");
    assert!(words.contains("prompt 0: node "), "{words}");

    // The trace names ids and numbers, not text.
    let trace = render_trace(&run.events);
    println!("{trace}");
    assert!(trace.contains("started #1 syn_dlg owner #"), "{trace}");
    assert!(
        trace.contains("strref 5 replies [0:r0 1:r1] 180 ticks default"),
        "{trace}"
    );
    assert!(trace.contains("reply chosen index 1 (reply 1)"), "{trace}");
    assert!(
        trace.contains("journal syn_quest 10 (was absent) dialogue"),
        "{trace}"
    );
    assert!(trace.contains("role node"), "{trace}");
    assert!(trace.contains("role end"), "{trace}");
    assert!(trace.contains("ended #1 finished"), "{trace}");

    // Summary lines.
    let stats = render_stats(world.dialogue_stats().unwrap());
    assert!(stats.contains("started (action=1)"), "{stats}");
    assert!(stats.contains("ended (finished=1); nodes 1"), "{stats}");
    assert!(stats.contains("replies chosen 1, automatic 0"), "{stats}");
    assert!(stats.contains("quest updates 1"), "{stats}");
    let changed = globals_changed(&before, &world.scripts().unwrap().globals);
    assert_eq!(changed, vec!["syn_num 0->7", "syn_flag false->true"]);
    let state = render_state_changes(world.journal().unwrap(), &changed);
    assert!(state.contains("journal (1): syn_quest=10"), "{state}");

    // The printed `--reply` words replay to the same hash.
    let player = world.player().expect("player");
    let mut again: Vec<_> = generated
        .iter()
        .map(|g| {
            let word = match g.command {
                cotoroid_protocol::CoreCommand::SelectReply { node, reply, .. } => {
                    format!("{}:{}:{}", g.tick, node.0, reply)
                }
                _ => panic!("not a reply"),
            };
            parse_reply(&word, player).expect("word")
        })
        .collect();
    number_commands(&mut again, 1);
    let (replayed, _) = run_scheduled_keep(loaded.world, &again, 500).expect("replay");
    assert_eq!(replayed.hash, run.hash);
}

#[test]
fn content_dialogue_lists_the_conversation_with_its_counts() {
    let loaded = module().load(ScriptMode::Fallback);
    let text = render_content(
        &loaded.report.module,
        &loaded.report.scripts.dialogues,
        loaded.world.dialogue_library(),
    );
    println!("{text}");
    assert!(text.contains("named by scripts (1): syn_dlg"), "{text}");
    assert!(
        text.contains("conversation syn_dlg (script, cinematic): starting links 1 (0 conditional), entries 1, replies 2, voiced entries 0, scripts named 2, missing 0"),
        "{text}"
    );
    assert!(
        text.contains("dialogues: named by objects 0, by scripts 1; loaded 1"),
        "{text}"
    );
}
