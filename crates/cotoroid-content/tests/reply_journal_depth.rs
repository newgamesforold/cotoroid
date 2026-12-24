// SPDX-License-Identifier: GPL-3.0-or-later

//! `PlotGraph::reply_journal_depth` on hand-built synthetic graphs.

use cotoroid_content::plot::{EdgeKind, NodeKind, PlotGraph};

fn wants_syn_q(name: &str) -> bool {
    name.starts_with("journal:syn_q")
}

#[test]
fn a_reply_that_sets_a_wanted_entry_itself_is_at_depth_zero() {
    let mut g = PlotGraph::new("test");
    let r = g.node(NodeKind::DialogueNode, "dlg:syn#r0");
    let j = g.node(NodeKind::JournalEntry, "journal:syn_q#10");
    g.edge(r, EdgeKind::SetsJournal, j, "");
    assert_eq!(g.reply_journal_depth(r, 8, &wants_syn_q), Some(0));
    assert_eq!(g.reply_journal_depth(r, 0, &wants_syn_q), Some(0));
}

/// reply 0 -> entry 1 -> reply 2 -> entry 3 (sets the entry).
fn chain() -> (PlotGraph, cotoroid_content::plot::NodeId) {
    let mut g = PlotGraph::new("test");
    let r0 = g.node(NodeKind::DialogueNode, "dlg:syn#r0");
    let e1 = g.node(NodeKind::DialogueNode, "dlg:syn#e1");
    let r2 = g.node(NodeKind::DialogueNode, "dlg:syn#r2");
    let e3 = g.node(NodeKind::DialogueNode, "dlg:syn#e3");
    let j = g.node(NodeKind::JournalEntry, "journal:syn_q#20");
    g.edge(r0, EdgeKind::Next, e1, "");
    g.edge(e1, EdgeKind::Next, r2, "");
    g.edge(r2, EdgeKind::Next, e3, "");
    g.edge(e3, EdgeKind::SetsJournal, j, "");
    (g, r0)
}

#[test]
fn the_depth_counts_the_steps_along_the_chain() {
    let (g, r0) = chain();
    assert_eq!(g.reply_journal_depth(r0, 8, &wants_syn_q), Some(3));
}

#[test]
fn an_entry_beyond_the_limit_is_not_found() {
    let (g, r0) = chain();
    assert_eq!(g.reply_journal_depth(r0, 3, &wants_syn_q), Some(3));
    assert_eq!(g.reply_journal_depth(r0, 2, &wants_syn_q), None);
    assert_eq!(g.reply_journal_depth(r0, 0, &wants_syn_q), None);
}

#[test]
fn an_entry_the_filter_rejects_is_not_found() {
    let (g, r0) = chain();
    assert_eq!(g.reply_journal_depth(r0, 8, &|_| false), None);
    assert_eq!(
        g.reply_journal_depth(r0, 8, &|n| n.starts_with("journal:syn_other")),
        None
    );
}

#[test]
fn a_loop_in_the_graph_ends_the_search() {
    let mut g = PlotGraph::new("test");
    let r = g.node(NodeKind::DialogueNode, "dlg:syn#r0");
    let e = g.node(NodeKind::DialogueNode, "dlg:syn#e1");
    g.edge(r, EdgeKind::Next, e, "");
    g.edge(e, EdgeKind::Next, r, "");
    assert_eq!(g.reply_journal_depth(r, 8, &wants_syn_q), None);
}

#[test]
fn the_nearer_of_two_branches_gives_the_depth() {
    let (mut g, r0) = chain();
    let e9 = g.node(NodeKind::DialogueNode, "dlg:syn#e9");
    let j2 = g.node(NodeKind::JournalEntry, "journal:syn_q#30");
    g.edge(r0, EdgeKind::Next, e9, "");
    g.edge(e9, EdgeKind::SetsJournal, j2, "");
    assert_eq!(g.reply_journal_depth(r0, 8, &wants_syn_q), Some(1));
}

#[test]
fn an_action_script_that_sets_the_entry_counts() {
    let mut g = PlotGraph::new("test");
    let r = g.node(NodeKind::DialogueNode, "dlg:syn#r0");
    let s = g.node(NodeKind::Script, "script:syn_act");
    let j = g.node(NodeKind::JournalEntry, "journal:syn_q#10");
    g.edge(r, EdgeKind::RunsScript, s, "action");
    g.edge(s, EdgeKind::SetsJournal, j, "");
    assert_eq!(g.reply_journal_depth(r, 8, &wants_syn_q), Some(0));
}

#[test]
fn a_script_run_through_execute_script_counts() {
    let mut g = PlotGraph::new("test");
    let r = g.node(NodeKind::DialogueNode, "dlg:syn#r0");
    let e = g.node(NodeKind::DialogueNode, "dlg:syn#e1");
    let outer = g.node(NodeKind::Script, "script:syn_outer");
    let inner = g.node(NodeKind::Script, "script:syn_inner");
    let j = g.node(NodeKind::JournalEntry, "journal:syn_q#10");
    g.edge(r, EdgeKind::Next, e, "");
    g.edge(e, EdgeKind::RunsScript, outer, "action");
    g.edge(outer, EdgeKind::RunsScript, inner, "execute");
    g.edge(inner, EdgeKind::SetsJournal, j, "");
    assert_eq!(g.reply_journal_depth(r, 8, &wants_syn_q), Some(1));
    assert_eq!(g.reply_journal_depth(r, 8, &|_| false), None);
}

#[test]
fn a_script_that_is_only_a_condition_does_not_count() {
    let mut g = PlotGraph::new("test");
    let r = g.node(NodeKind::DialogueNode, "dlg:syn#r0");
    let s = g.node(NodeKind::Script, "script:syn_cond");
    let j = g.node(NodeKind::JournalEntry, "journal:syn_q#10");
    g.edge(r, EdgeKind::RunsScript, s, "condition");
    g.edge(s, EdgeKind::SetsJournal, j, "");
    assert_eq!(g.reply_journal_depth(r, 8, &wants_syn_q), None);
}
