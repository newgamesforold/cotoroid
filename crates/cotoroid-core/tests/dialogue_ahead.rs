// SPDX-License-Identifier: GPL-3.0-or-later

//! The voiced lines that may be spoken next (ADR-0071 amendment 1). Synthetic module and hand-built DLGs only.

use crate::dialogue_common::*;

use cotoroid_core::dialogue::ahead::LineAhead;
use cotoroid_formats::dlg::DlgNode;
use cotoroid_formats::gff::{ResRef, Value};

fn voiced(node: DlgNode, voice: &str) -> DlgNode {
    DlgNode {
        vo_resref: Some(ResRef::new(voice)),
        ..node
    }
}

fn names(lines: &[LineAhead]) -> Vec<&str> {
    lines.iter().map(|line| line.voice.as_str()).collect()
}

#[test]
fn all_lines_that_may_follow_are_known_before_a_condition_is_asked() {
    let dlg = conversation(
        vec![
            voiced(entry(strref(10), vec![link(0), link(1), link(2)]), "Syn_A"),
            // Without a voice: what follows it counts.
            entry(strref(11), vec![link(3)]),
            voiced(entry(strref(12), vec![link(0)]), "syn_c"),
            voiced(entry(strref(13), vec![]), "syn_d"),
        ],
        vec![
            reply(strref(20), vec![link(1)]),
            reply(strref(21), vec![cond_link(3, "syn_false"), link(2)]),
            reply(strref(22), vec![]),
            reply(strref(23), vec![link(2), link(1)]),
        ],
        vec![link(0)],
    );
    let mut m = module_with(&dlg);
    m.script("syn_false", const_condition(0));
    m.set("syn_c.utc", "Conversation", Value::ResRef(ResRef::new(DLG)));
    let mut world = load(&m).world;

    // Nobody talks yet, but someone here can.
    assert_eq!(world.lines_after_this(), []);
    let opening = world.opening_lines();
    assert_eq!(names(&opening), ["syn_a"]);
    assert_eq!(opening[0].speaker, creature());
    assert_eq!(opening[0].text.strref, Some(10));

    let (events, _) = run(&mut world, 2);
    assert_eq!(entries_entered(&events), [0]);
    let next = world.lines_after_this();
    assert_eq!(names(&next), ["syn_d", "syn_c"], "each once, nearest first");
    assert!(next.iter().all(|line| line.speaker == creature()));
}

#[test]
fn a_reply_that_is_not_offered_leads_nowhere() {
    let dlg = conversation(
        vec![
            voiced(
                entry(strref(10), vec![cond_link(0, "syn_false"), link(1)]),
                "syn_a",
            ),
            voiced(entry(strref(11), vec![]), "syn_b"),
            voiced(entry(strref(12), vec![]), "syn_c"),
        ],
        vec![
            reply(strref(20), vec![link(1)]),
            reply(strref(21), vec![link(2)]),
        ],
        vec![link(0)],
    );
    let mut m = module_with(&dlg);
    m.script("syn_false", const_condition(0));
    let mut world = load(&m).world;
    run(&mut world, 2);
    assert_eq!(names(&world.lines_after_this()), ["syn_c"]);
}
