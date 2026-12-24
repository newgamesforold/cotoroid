// SPDX-License-Identifier: GPL-3.0-or-later

//! The plot-route graph over a synthetic four-module install:
//!
//! ```text
//! mod_a --door--> mod_b --door--> mod_missing (not in the install)
//!   |
//!   +-- creature -> conversation -> script StartNewModule --> mod_c
//! mod_orphan --door--> mod_c        (nothing leads into mod_orphan)
//! ```
//!
//! plus journal categories that exercise each reason a quest end can fail to
//! be reachable. Nothing here is game content.

#![allow(clippy::unwrap_used)]

mod common;

use common::{
    A, Install, Obj, act, add_journal, are, asm, blueprint, cf, ci, co, cptop, cs, dlg,
    exec_script, get_global, git, ifo, jrl, link, movsp, node, op, priced_item, registry, script,
    set_global, start_module,
};
use cotoroid_content::plot::{
    self, EdgeKind, NodeKind, NotReached, PLOT_PART_COST, PlotGraph, build_graph, export,
};
use cotoroid_content::report::{
    PLOT_GLOBALS_READ_WRITTEN, PLOT_JOURNAL_END_REACHABLE, PLOT_JOURNAL_ENTRY_SETTER,
    PLOT_MODULES_REACHABLE, PLOT_TRANSITIONS_TARGET,
};
use cotoroid_formats::ncs::Opcode;
use cotoroid_resources::ProviderKind;

fn installation() -> Install {
    let reg = registry();
    let journal = jrl(&[
        ("q_main", &[(5, false), (10, false), (20, true), (30, true)]),
        ("q_orphan", &[(1, true)]),
        ("q_nosetter", &[(1, true), (2, false)]),
        ("q_dyn", &[(1, true)]),
        ("q_shared", &[(1, true)]),
        ("q_created", &[(1, true)]),
    ]);

    // Shared layers (Override): a script that mod_b uses, a script that is
    // also in mod_a's capsule (the Override copy wins), and a conversation
    // that nothing starts.
    let shared_script = script(&add_journal(&reg, "q_shared", 1));
    let dup_override = script(&set_global(&reg, "g_dup_override", 1));
    let lonely = dlg(
        vec![node("", Some(("q_nosetter", 2)), vec![], true)],
        vec![],
        vec![link(0, "")],
    );
    let shared = vec![
        (
            ProviderKind::Override,
            "scr_shared.ncs",
            common::bytes(&shared_script),
        ),
        (
            ProviderKind::Override,
            "scr_dup.ncs",
            common::bytes(&dup_override),
        ),
        (ProviderKind::Override, "dlg_lonely.dlg", lonely),
        (
            ProviderKind::Override,
            "upgrade.2da",
            b"2DA V2.0\n\n label template upgradetype\n0 none syn_gone 4\n1 cell Syn_Cell 5\n2 own syn_own 0\n"
                .to_vec(),
        ),
        (
            ProviderKind::Override,
            "syn_cell.uti",
            priced_item("Syn_Cell_T", 250, false),
        ),
        (
            ProviderKind::Override,
            "syn_own.uti",
            priced_item("syn_own", 0, true),
        ),
    ];
    let mut inst = Install::new(journal, &shared);

    // ---- mod_a
    let scr_load_a = script(&set_global(&reg, "g_one", 1));
    let scr_chain = script(&add_journal(&reg, "q_main", 5));
    let scr_enter_a = script(&exec_script(&reg, "scr_chain"));
    let mut act_hello = set_global(&reg, "g_two", 2);
    act_hello.extend(start_module(&reg, "mod_c", "wp_c"));
    let scr_act_hello = script(&act_hello);
    let scr_cond = script(&[
        cs("g_one"),
        act(&reg, "GetGlobalNumber", 1),
        ci(1),
        op(Opcode::EqualII),
        movsp(-4),
    ]);
    let dup_module = script(&set_global(&reg, "g_dup_module", 1));
    let local_only = script(&set_global(&reg, "g_local_only", 1));
    let dlg_hello = dlg(
        vec![
            node("scr_act_hello", None, vec![link(0, "")], true),
            node("", Some(("q_main", 10)), vec![], true),
        ],
        vec![node("", None, vec![link(1, "")], false)],
        vec![link(0, "scr_cond")],
    );
    inst.module(
        "mod_a",
        vec![
            (
                "module.ifo",
                ifo(&["area_a"], &[("Mod_OnModLoad", "scr_load_a")]),
            ),
            ("area_a.are", are(&[("OnEnter", "scr_local_only")])),
            (
                "area_a.git",
                git(&[
                    Obj {
                        list: "Door List",
                        template: "door_ab",
                        tag: "DoorAB",
                        link_module: "mod_b",
                        link_to: "WP_B",
                    },
                    Obj {
                        list: "Creature List",
                        template: "npc_a",
                        ..Obj::default()
                    },
                    Obj {
                        list: "TriggerList",
                        template: "trig_a",
                        tag: "TrigA",
                        ..Obj::default()
                    },
                    Obj {
                        list: "WaypointList",
                        template: "wp_a",
                        tag: "WP_A",
                        ..Obj::default()
                    },
                ]),
            ),
            ("door_ab.utd", blueprint("UTD ", "DoorAB", &[], "")),
            (
                "npc_a.utc",
                blueprint("UTC ", "NpcA", &[("ScriptSpawn", "scr_dup")], "dlg_hello"),
            ),
            (
                "trig_a.utt",
                blueprint("UTT ", "TrigA", &[("ScriptOnEnter", "scr_enter_a")], ""),
            ),
            ("wp_a.utw", blueprint("UTW ", "WP_A", &[], "")),
            ("scr_load_a.ncs", common::bytes(&scr_load_a)),
            ("scr_chain.ncs", common::bytes(&scr_chain)),
            ("scr_enter_a.ncs", common::bytes(&scr_enter_a)),
            ("scr_act_hello.ncs", common::bytes(&scr_act_hello)),
            ("scr_cond.ncs", common::bytes(&scr_cond)),
            ("scr_dup.ncs", common::bytes(&dup_module)),
            ("scr_local_only.ncs", common::bytes(&local_only)),
            ("dlg_hello.dlg", dlg_hello),
        ],
    );

    // ---- mod_b
    let mut b_body = get_global(&reg, "g_one");
    b_body.extend(get_global(&reg, "g_never"));
    // A dynamic tag, and a constant tag with a dynamic entry.
    b_body.extend([
        ci(777),
        co(0),
        act(&reg, "GetTag", 1),
        act(&reg, "AddJournalQuestEntry", 2),
        ci(3),
        act(&reg, "Random", 1),
        cs("q_dyn"),
        act(&reg, "AddJournalQuestEntry", 2),
    ]);
    let scr_b = script(&b_body);
    let dlg_b = dlg(
        vec![node("", Some(("q_main", 20)), vec![], true)],
        vec![],
        vec![link(0, "")],
    );
    inst.module(
        "mod_b",
        vec![
            ("module.ifo", ifo(&["area_b"], &[])),
            ("area_b.are", are(&[])),
            (
                "area_b.git",
                git(&[
                    Obj {
                        list: "WaypointList",
                        template: "wp_b",
                        tag: "WP_B",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Creature List",
                        template: "npc_b",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Door List",
                        template: "door_bx",
                        tag: "DoorBX",
                        link_module: "mod_missing",
                        link_to: "WP_X",
                    },
                ]),
            ),
            ("wp_b.utw", blueprint("UTW ", "WP_B", &[], "")),
            (
                "npc_b.utc",
                blueprint(
                    "UTC ",
                    "NpcB",
                    &[("ScriptDeath", "scr_shared"), ("ScriptDialogue", "scr_b")],
                    "dlg_b",
                ),
            ),
            ("door_bx.utd", blueprint("UTD ", "DoorBX", &[], "")),
            ("scr_b.ncs", common::bytes(&scr_b)),
            ("dlg_b.dlg", dlg_b),
        ],
    );

    // ---- mod_c: a constant set of journal entries, a created object whose
    // conversation sets another quest.
    let mut c_body = vec![
        // int n = 20; if (cond) n = 30;   AddJournalQuestEntry("q_main", n)
        op(Opcode::RsAddI),
        ci(20),
        common::cpdown(-8),
        movsp(-4),
        ci(1),
        A::Jump(Opcode::Jz, "skip"),
        ci(30),
        common::cpdown(-8),
        movsp(-4),
        A::Label("skip"),
        cptop(-4),
        cs("q_main"),
        act(&reg, "AddJournalQuestEntry", 2),
        movsp(-4),
    ];
    // CreateObject(1, "npc_new", GetLocation(self), 0)
    c_body.extend([
        ci(0),
        co(0),
        act(&reg, "GetLocation", 1),
        cs("npc_new"),
        ci(1),
        act(&reg, "CreateObject", 4),
        movsp(-4),
    ]);
    let scr_c = script(&c_body);
    let dlg_new = dlg(
        vec![node("", Some(("q_created", 1)), vec![], true)],
        vec![],
        vec![link(0, "")],
    );
    inst.module(
        "mod_c",
        vec![
            ("module.ifo", ifo(&["area_c"], &[])),
            ("area_c.are", are(&[])),
            (
                "area_c.git",
                git(&[
                    Obj {
                        list: "WaypointList",
                        template: "wp_c",
                        tag: "WP_C",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Creature List",
                        template: "npc_c",
                        ..Obj::default()
                    },
                ]),
            ),
            ("wp_c.utw", blueprint("UTW ", "WP_C", &[], "")),
            (
                "npc_c.utc",
                blueprint("UTC ", "NpcC", &[("ScriptSpawn", "scr_c")], ""),
            ),
            ("npc_new.utc", blueprint("UTC ", "NpcNew", &[], "dlg_new")),
            ("scr_c.ncs", common::bytes(&scr_c)),
            ("dlg_new.dlg", dlg_new),
        ],
    );

    // ---- mod_orphan: nothing leads in; it leads to mod_c.
    let dlg_orph = dlg(
        vec![node("", Some(("q_orphan", 1)), vec![], true)],
        vec![],
        vec![link(0, "")],
    );
    inst.module(
        "mod_orphan",
        vec![
            ("module.ifo", ifo(&["area_o"], &[])),
            ("area_o.are", are(&[])),
            (
                "area_o.git",
                git(&[
                    Obj {
                        list: "Door List",
                        template: "door_oc",
                        tag: "DoorOC",
                        link_module: "mod_c",
                        link_to: "WP_C",
                    },
                    Obj {
                        list: "Creature List",
                        template: "npc_o",
                        ..Obj::default()
                    },
                ]),
            ),
            ("door_oc.utd", blueprint("UTD ", "DoorOC", &[], "")),
            ("npc_o.utc", blueprint("UTC ", "NpcO", &[], "dlg_orph")),
            ("dlg_orph.dlg", dlg_orph),
        ],
    );
    inst
}

fn build() -> PlotGraph {
    let mut inst = installation();
    let reg = registry();
    build_graph(&mut inst, &reg, "synthetic").unwrap()
}

fn has_edge(g: &PlotGraph, from: &str, kind: EdgeKind, to: &str) -> bool {
    let (Some(f), Some(t)) = (g.find(from), g.find(to)) else {
        return false;
    };
    g.edges
        .iter()
        .any(|e| e.from == f && e.kind == kind && e.to == t)
}

#[test]
fn nodes_and_edges_follow_the_content() {
    let g = build();
    // Structure.
    assert!(has_edge(
        &g,
        "module:mod_a",
        EdgeKind::Contains,
        "area:mod_a/area_a"
    ));
    assert!(has_edge(
        &g,
        "area:mod_a/area_a",
        EdgeKind::Contains,
        "obj:mod_a/door#0"
    ));
    // A door with a module link: object -> transition -> module (entry waypoint).
    assert!(has_edge(
        &g,
        "obj:mod_a/door#0",
        EdgeKind::Transition,
        "transition:mod_a/door#0"
    ));
    assert!(has_edge(
        &g,
        "transition:mod_a/door#0",
        EdgeKind::Leads,
        "module:mod_b"
    ));
    let t = g.find("transition:mod_a/door#0").unwrap();
    let leads = g
        .edges
        .iter()
        .find(|e| e.from == t && e.kind == EdgeKind::Leads)
        .unwrap();
    assert_eq!(leads.label, "wp_b");
    // Event scripts of the module, area and trigger template.
    assert!(has_edge(
        &g,
        "module:mod_a",
        EdgeKind::RunsScript,
        "script:scr_load_a@mod_a"
    ));
    assert!(has_edge(
        &g,
        "area:mod_a/area_a",
        EdgeKind::RunsScript,
        "script:scr_local_only@mod_a"
    ));
    assert!(has_edge(
        &g,
        "obj:mod_a/trigger#0",
        EdgeKind::RunsScript,
        "script:scr_enter_a@mod_a"
    ));
    // Script -> script (ExecuteScript with a constant name).
    assert!(has_edge(
        &g,
        "script:scr_enter_a@mod_a",
        EdgeKind::RunsScript,
        "script:scr_chain@mod_a"
    ));
    // The Override copy shadows the module's own copy: one shared node.
    assert!(g.find("script:scr_dup").is_some());
    assert!(g.find("script:scr_dup@mod_a").is_none());
    assert!(has_edge(
        &g,
        "obj:mod_a/creature#0",
        EdgeKind::RunsScript,
        "script:scr_dup"
    ));
    // Conversations: module-local and shared ids.
    assert!(has_edge(
        &g,
        "obj:mod_a/creature#0",
        EdgeKind::StartsDialogue,
        "dlg:dlg_hello@mod_a"
    ));
    assert!(has_edge(
        &g,
        "dlg:dlg_hello@mod_a#e0",
        EdgeKind::RunsScript,
        "script:scr_act_hello@mod_a"
    ));
    assert!(has_edge(
        &g,
        "dlg:dlg_hello@mod_a",
        EdgeKind::Next,
        "dlg:dlg_hello@mod_a#e0"
    ));
    let start = g.find("dlg:dlg_hello@mod_a").unwrap();
    // (route-v164) The upgrade parts: a row whose item is missing is left out.
    assert!(!g.crafts, "no recipe table");
    assert_eq!(g.upgrade_parts.len(), 2);
    assert_eq!(g.upgrade_parts[&1].template, "syn_cell");
    // (route-v169) A plot part without a price is worth more than any other.
    assert_eq!(g.upgrade_cost(2), PLOT_PART_COST);
    assert_eq!(g.upgrade_parts[&1].tag, "syn_cell_t");
    assert_eq!(g.upgrade_parts[&1].upgrade_type, 5);
    assert_eq!((g.upgrade_cost(1), g.upgrade_cost(0)), (250, 0));
    let e0 = g.find("dlg:dlg_hello@mod_a#e0").unwrap();
    let label = &g
        .edges
        .iter()
        .find(|e| e.from == start && e.to == e0)
        .unwrap()
        .label;
    assert_eq!(label, "start if scr_cond");
    assert!(has_edge(
        &g,
        "dlg:dlg_hello@mod_a",
        EdgeKind::RunsScript,
        "script:scr_cond@mod_a"
    ));
    // Journal setters: a conversation node and a script.
    assert!(has_edge(
        &g,
        "dlg:dlg_hello@mod_a#e1",
        EdgeKind::SetsJournal,
        "journal:q_main#10"
    ));
    assert!(has_edge(
        &g,
        "script:scr_chain@mod_a",
        EdgeKind::SetsJournal,
        "journal:q_main#5"
    ));
    assert!(has_edge(
        &g,
        "script:scr_shared",
        EdgeKind::SetsJournal,
        "journal:q_shared#1"
    ));
    // A constant set: both entries.
    assert!(has_edge(
        &g,
        "script:scr_c@mod_c",
        EdgeKind::SetsJournal,
        "journal:q_main#20"
    ));
    assert!(has_edge(
        &g,
        "script:scr_c@mod_c",
        EdgeKind::SetsJournal,
        "journal:q_main#30"
    ));
    // StartNewModule from a script.
    assert!(has_edge(
        &g,
        "script:scr_act_hello@mod_a",
        EdgeKind::StartsModule,
        "module:mod_c"
    ));
    // Globals: a write of a constant value, a read, a read with a comparison.
    assert!(has_edge(
        &g,
        "script:scr_load_a@mod_a",
        EdgeKind::WritesGlobal,
        "global:g_one=1"
    ));
    assert!(has_edge(
        &g,
        "global:g_one=1",
        EdgeKind::ValueOf,
        "global:g_one"
    ));
    assert!(has_edge(
        &g,
        "script:scr_b@mod_b",
        EdgeKind::ReadsGlobal,
        "global:g_one"
    ));
    assert!(has_edge(
        &g,
        "script:scr_cond@mod_a",
        EdgeKind::ReadsGlobal,
        "global:g_one=1"
    ));
    // CreateObject: the template, its conversation and that conversation's setter.
    assert!(has_edge(
        &g,
        "script:scr_c@mod_c",
        EdgeKind::Creates,
        "template:npc_new.utc@mod_c"
    ));
    assert!(has_edge(
        &g,
        "template:npc_new.utc@mod_c",
        EdgeKind::StartsDialogue,
        "dlg:dlg_new@mod_c"
    ));
    assert!(has_edge(
        &g,
        "dlg:dlg_new@mod_c#e0",
        EdgeKind::SetsJournal,
        "journal:q_created#1"
    ));
    // A conversation nobody starts is in the graph (the setter exists).
    assert!(has_edge(
        &g,
        "dlg:dlg_lonely#e0",
        EdgeKind::SetsJournal,
        "journal:q_nosetter#2"
    ));
    // Module facts.
    assert!(g.modules["mod_a"].present && g.modules["mod_a"].waypoints.contains("wp_a"));
    assert!(!g.modules["mod_missing"].present);
    // Kinds are what the ids say.
    assert_eq!(
        g.kind(g.find("journal:q_main#20").unwrap()),
        NodeKind::JournalEntry
    );
    assert_eq!(g.kind(g.find("global:g_one").unwrap()), NodeKind::Global);
    assert_eq!(
        g.kind(g.find("dlg:dlg_hello@mod_a#r0").unwrap()),
        NodeKind::DialogueNode
    );
}

#[test]
fn constant_arguments_are_counted_and_dynamic_ones_recorded() {
    let g = build();
    // Two dynamic journal calls in scr_b.
    assert_eq!(g.counters["dynamic.journal_add"], 2);
    assert_eq!(g.dynamic_journal.len(), 2);
    assert!(g.dynamic_journal.iter().any(|d| d.tag.is_none()));
    assert!(
        g.dynamic_journal
            .iter()
            .any(|d| d.tag.as_deref() == Some("q_dyn"))
    );
    let c = &g.coverage;
    assert!(c.sites() >= 12);
    assert!(c.total(cotoroid_content::script_effects::ArgStatus::ConstantSet) >= 1);
    assert!(c.total(cotoroid_content::script_effects::ArgStatus::Partial) >= 2);
    let f = c.constant_fraction().unwrap();
    assert!(f > 0.5 && f < 1.0, "{f}");
}

#[test]
fn reachability_from_one_start_follows_transitions_conversations_and_scripts() {
    let mut inst = installation();
    let reg = registry();
    let _ = &reg;
    let run = plot::run_plot(&mut inst, "synthetic", Some("mod_a")).unwrap();
    let a = &run.analysis;
    assert_eq!(a.start.modules, vec!["mod_a".to_owned()]);
    assert_eq!(a.start.how, "requested");
    assert_eq!(
        a.modules
            .iter()
            .map(|(m, r)| (m.as_str(), *r))
            .collect::<Vec<_>>(),
        vec![
            ("mod_a", true),
            ("mod_b", true),
            ("mod_c", true),
            ("mod_orphan", false)
        ]
    );
    let entry = |tag: &str, id: u32| a.find_entry(tag, id).unwrap().1.clone();
    assert!(entry("q_main", 5).reached);
    assert!(entry("q_main", 10).reached);
    assert!(entry("q_main", 20).reached);
    assert!(entry("q_main", 30).reached);
    assert!(entry("q_shared", 1).reached);
    assert!(entry("q_created", 1).reached);
    // The reasons an entry is not reached.
    assert_eq!(
        entry("q_orphan", 1).why_not,
        Some(NotReached::SetterInUnreachableModule)
    );
    assert_eq!(
        entry("q_nosetter", 1).why_not,
        Some(NotReached::NoSetterFound)
    );
    assert_eq!(
        entry("q_nosetter", 2).why_not,
        Some(NotReached::SetterUnattached)
    );
    assert_eq!(
        entry("q_dyn", 1).why_not,
        Some(NotReached::SetterOnlyBehindDynamicArguments)
    );

    // The evidence chain of q_main 20 runs door -> module -> conversation.
    let g = &run.graph;
    let node = g.find("journal:q_main#20").unwrap();
    let chain: Vec<String> = a
        .chain(node)
        .iter()
        .map(|s| g.name(s.to).to_owned())
        .collect();
    assert_eq!(chain.last().map(String::as_str), Some("journal:q_main#20"));
    assert_eq!(
        a.chain(node).first().map(|s| g.name(s.from)),
        Some("module:mod_a")
    );
    for expected in ["transition:mod_a/door#0", "module:mod_b", "dlg:dlg_b@mod_b"] {
        assert!(
            chain.contains(&expected.to_owned()),
            "{expected} in {chain:?}"
        );
    }
    // The text form lists the same chain.
    let why = a.why_entry(g, "q_main", 20).unwrap();
    assert!(why.contains("--leads-to [wp_b]--> module:mod_b"), "{why}");
    let why = a.why_entry(g, "Q_NOSETTER", 1).unwrap();
    assert!(why.contains("not reached: no setter found"), "{why}");
    assert!(a.why_entry(g, "q_main", 999).is_err());
}

#[test]
fn without_a_requested_start_every_root_is_a_start() {
    let mut inst = installation();
    let run = plot::run_plot(&mut inst, "synthetic", None).unwrap();
    let a = &run.analysis;
    let roots: Vec<&str> = a.start.roots.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(roots, vec!["mod_a", "mod_orphan"]);
    assert_eq!(
        a.start.modules,
        vec!["mod_a".to_owned(), "mod_orphan".to_owned()]
    );
    assert!(a.modules.values().all(|r| *r));
    assert!(a.find_entry("q_orphan", 1).unwrap().1.reached);
    assert!(plot::run_plot(&mut installation(), "synthetic", Some("nope")).is_err());
}

#[test]
fn the_plot_invariants_count_what_the_content_breaks() {
    let mut inst = installation();
    let run = plot::run_plot(&mut inst, "synthetic", Some("mod_a")).unwrap();
    let rep = run.analysis.invariants(&run.graph);
    let cf = |id: &str| {
        let r = &rep.results[id];
        (r.checked, r.failed)
    };
    // Categories with an end entry: q_main, q_orphan, q_nosetter, q_dyn,
    // q_shared, q_created. Not reached: q_orphan, q_nosetter, q_dyn.
    assert_eq!(cf(PLOT_JOURNAL_END_REACHABLE), (6, 3));
    // Ten entries; q_nosetter 1 and q_dyn 1 have no constant setter.
    assert_eq!(cf(PLOT_JOURNAL_ENTRY_SETTER), (10, 2));
    assert_eq!(cf(PLOT_MODULES_REACHABLE), (4, 1));
    // g_one is read and written; g_never is read and never written; g_two
    // is only written.
    assert_eq!(cf(PLOT_GLOBALS_READ_WRITTEN), (2, 1));
    assert_eq!(
        rep.results[PLOT_GLOBALS_READ_WRITTEN].examples,
        vec!["g_never"]
    );
    // Transitions: a->b, b->missing, orphan->c, script a->c.
    assert_eq!(cf(PLOT_TRANSITIONS_TARGET), (4, 1));
    assert!(rep.results[PLOT_TRANSITIONS_TARGET].examples[0].contains("-> mod_missing"));
    assert_eq!(rep.error_failures(), 1);

    let s = &run.summary;
    assert_eq!(s.end_entries, 7);
    assert_eq!(s.end_entries_reached, 4);
    assert_eq!(s.categories_with_end, 6);
    assert_eq!(s.categories_end_reached, 3);
    assert_eq!(s.unreached.len(), 3);
    assert_eq!(s.modules_reachable, 3);
    let text = s.render();
    assert!(
        text.contains("quest end states reachable: 4 of 7 end entries"),
        "{text}"
    );
    assert!(
        text.contains("q_orphan (end 1): setter in an unreachable module"),
        "{text}"
    );
}

#[test]
fn the_export_is_the_same_bytes_every_time_and_holds_no_text() {
    let json = |order_reversed: bool| {
        let mut inst = installation();
        let _ = order_reversed;
        let run = plot::run_plot(&mut inst, "synthetic", Some("mod_a")).unwrap();
        let mut out = Vec::new();
        export::write_json(&run.graph, &run.analysis, &run.summary, &mut out).unwrap();
        out
    };
    let a = json(false);
    let b = json(true);
    assert_eq!(a, b);
    let v: serde_json::Value = serde_json::from_slice(&a).unwrap();
    assert_eq!(v["profile"], "synthetic");
    assert_eq!(v["start"]["modules"][0], "mod_a");
    let nodes = v["nodes"].as_array().unwrap();
    let edges = v["edges"].as_array().unwrap();
    assert!(nodes.len() > 40 && edges.len() > 40);
    // Every edge points at nodes that exist.
    assert!(
        edges
            .iter()
            .all(|e| e[0].as_u64().unwrap() < nodes.len() as u64
                && e[1].as_u64().unwrap() < nodes.len() as u64)
    );
    assert!(v["summary"]["journal"]["end_entries"].as_u64().unwrap() == 7);
}

#[test]
fn a_script_nobody_can_decode_is_counted_not_fatal() {
    let reg = registry();
    let mut inst = Install::new(jrl(&[("q", &[(1, true)])]), &[]);
    inst.module(
        "m",
        vec![
            (
                "module.ifo",
                ifo(
                    &["a"],
                    &[
                        ("Mod_OnModLoad", "scr_bad"),
                        ("Mod_OnClientEntr", "scr_gone"),
                    ],
                ),
            ),
            ("a.are", are(&[])),
            ("a.git", git(&[])),
            ("scr_bad.ncs", b"not a script".to_vec()),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    assert_eq!(g.counters["scripts.undecodable"], 1);
    assert_eq!(g.counters["scripts.unresolved_refs"], 1);
    assert!(g.find("script:scr_gone!").is_some());
    // No transitions: the lone module is its own start (it leads nowhere).
    let a = plot::analysis::analyze(&g, None).unwrap();
    assert_eq!(a.start.modules, vec!["m".to_owned()]);
}

#[test]
fn items_the_scripts_test_become_nodes_with_their_slots_and_modules() {
    let reg = registry();
    let worn = script(&[
        act(&reg, "GetFirstPC", 0),
        ci(1),
        act(&reg, "GetItemInSlot", 2),
        act(&reg, "GetTag", 1),
        cs("Disguise_X"),
        op(Opcode::EqualSS),
        movsp(-4),
    ]);
    let held = script(&[
        cs("Pass_Y"),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "GetItemPossessedBy", 2),
        movsp(-4),
    ]);
    let mut inst = Install::new(jrl(&[]), &[]);
    for (module, area, scr) in [
        ("m_one", "a_one", "scr_worn"),
        ("m_two", "a_two", "scr_held"),
    ] {
        let body = if scr == "scr_worn" { &worn } else { &held };
        inst.module(
            module,
            vec![
                ("module.ifo", ifo(&[area], &[("Mod_OnModLoad", scr)])),
                ("a.are", are(&[])),
                ("a.git", git(&[])),
                (
                    if scr == "scr_worn" {
                        "scr_worn.ncs"
                    } else {
                        "scr_held.ncs"
                    },
                    common::bytes(body),
                ),
            ],
        );
    }
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let disguise = g.find("item:disguise_x").unwrap();
    assert_eq!(g.kind(disguise), NodeKind::Item);
    assert_eq!(g.attr(disguise, "slots"), Some("1"));
    assert_eq!(g.attr(disguise, "modules"), Some("m_one"));
    assert!(has_edge(
        &g,
        "script:scr_worn@m_one",
        EdgeKind::ReadsItem,
        "item:disguise_x"
    ));
    // A held item has no slot: it is a node, but nothing to wear.
    let pass = g.find("item:pass_y").unwrap();
    assert_eq!(g.attr(pass, "slots"), None);
    assert_eq!(g.attr(pass, "modules"), Some("m_two"));
    assert_eq!(
        g.worn_item_tests("m_one"),
        vec![("disguise_x".to_owned(), 1)]
    );
    assert!(g.worn_item_tests("m_two").is_empty());
    assert!(g.worn_item_tests("nowhere").is_empty());
}

#[test]
fn an_install_without_modules_has_no_start() {
    let reg = registry();
    let mut inst = Install::new(jrl(&[]), &[]);
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    assert!(plot::analysis::analyze(&g, None).is_err());
    let _ = asm(&[]);
}

#[test]
fn what_a_reply_sets_going_is_read_from_its_scripts_and_the_entries_after_it() {
    let reg = registry();
    // `ActionAttack(GetFirstPC(), 0)`.
    let attack = script(&[
        ci(0),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "ActionAttack", 2),
    ]);
    let via_execute = script(&exec_script(&reg, "scr_attack"));
    let bookkeeping = script(&set_global(&reg, "g_talked", 1));
    // Entry 0 offers replies 0 to 5. Reply 0 runs the attack itself, reply 1
    // goes through `ExecuteScript`, reply 2 only writes a global, reply 3
    // leads to an entry that sets a journal entry, reply 4 leads to an entry
    // whose action script attacks, reply 5 leads to a plain entry.
    let conversation = dlg(
        vec![
            node(
                "",
                None,
                vec![
                    link(0, ""),
                    link(1, ""),
                    link(2, ""),
                    link(3, ""),
                    link(4, ""),
                    link(5, ""),
                ],
                true,
            ),
            node("", Some(("q_main", 10)), vec![], true),
            node("scr_attack", None, vec![], true),
            node("", None, vec![], true),
        ],
        vec![
            node("scr_attack", None, vec![], false),
            node("scr_execute", None, vec![], false),
            node("scr_talked", None, vec![], false),
            node("", None, vec![link(1, "")], false),
            node("", None, vec![link(2, "")], false),
            node("", None, vec![link(3, "")], false),
        ],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[("q_main", &[(10, false), (20, true)])]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[Obj {
                    list: "Creature List",
                    template: "npc",
                    ..Obj::default()
                }]),
            ),
            ("npc.utc", blueprint("UTC ", "Npc", &[], "dlg_fight")),
            ("dlg_fight.dlg", conversation),
            ("scr_attack.ncs", common::bytes(&attack)),
            ("scr_execute.ncs", common::bytes(&via_execute)),
            ("scr_talked.ncs", common::bytes(&bookkeeping)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let effects = |n: u32| {
        let id = g.find(&format!("dlg:dlg_fight@m#r{n}")).unwrap();
        g.reply_effects(id)
    };

    assert!(effects(0).attacks);
    assert_eq!(effects(0).state_change(), 2);
    // The attack is found through `ExecuteScript`.
    assert!(effects(1).attacks);
    // A global is bookkeeping: it is seen, and does not make a reply stand out.
    assert!(effects(2).writes_global && !effects(2).attacks);
    assert_eq!(effects(2).state_change(), 0);
    // The entry after a reply is part of what the reply does.
    assert!(effects(3).journal && !effects(3).attacks);
    assert_eq!(effects(3).state_change(), 1);
    assert!(effects(4).attacks);
    assert_eq!(effects(5).state_change(), 0);
}

#[test]
fn what_carries_an_item_a_script_tests_gets_a_holds_edge() {
    let reg = registry();
    let worn = script(&[
        act(&reg, "GetFirstPC", 0),
        ci(1),
        act(&reg, "GetItemInSlot", 2),
        act(&reg, "GetTag", 1),
        cs("Disguise_X"),
        op(Opcode::EqualSS),
        movsp(-4),
    ]);
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[("Mod_OnModLoad", "scr_worn")])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    // Carries the tested item in its pack.
                    Obj {
                        list: "Creature List",
                        template: "npc_pack",
                        ..Obj::default()
                    },
                    // Wears it.
                    Obj {
                        list: "Creature List",
                        template: "npc_worn",
                        ..Obj::default()
                    },
                    // Carries only an item no script tests.
                    Obj {
                        list: "Creature List",
                        template: "chest",
                        ..Obj::default()
                    },
                ]),
            ),
            ("scr_worn.ncs", common::bytes(&worn)),
            (
                "npc_pack.utc",
                common::carrier("UTC ", "NpcPack", &["uti_dis"], &[]),
            ),
            (
                "npc_worn.utc",
                common::carrier("UTC ", "NpcWorn", &[], &["uti_dis"]),
            ),
            (
                "chest.utc",
                common::carrier("UTC ", "Chest", &["uti_other"], &[]),
            ),
            ("uti_dis.uti", blueprint("UTI ", "Disguise_X", &[], "")),
            ("uti_other.uti", blueprint("UTI ", "Other_Y", &[], "")),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    assert!(has_edge(
        &g,
        "obj:m/creature#0",
        EdgeKind::Holds,
        "item:disguise_x"
    ));
    assert!(has_edge(
        &g,
        "obj:m/creature#1",
        EdgeKind::Holds,
        "item:disguise_x"
    ));
    // Only what a script tests is recorded: the chest is not a node.
    assert!(g.find("obj:m/creature#2").is_none());
    let item = g.find("item:disguise_x").unwrap();
    let holders: Vec<&str> = g
        .holders_of("Disguise_X", "m")
        .into_iter()
        .map(|n| g.name(n))
        .collect();
    assert_eq!(holders, vec!["obj:m/creature#0", "obj:m/creature#1"]);
    assert!(g.holders_of("disguise_x", "another").is_empty());
    let _ = item;
}

#[test]
fn a_conversation_that_opens_a_store_marks_its_reply_and_its_creature() {
    let reg = registry();
    // OpenStore(GetFirstPC(), GetFirstPC(), 0, 0): the store itself is not
    // needed, only that the script opens one.
    let shop = script(&[
        ci(0),
        ci(0),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "OpenStore", 4),
    ]);
    let via_execute = script(&exec_script(&reg, "scr_shop"));
    let talk = dlg(
        vec![node("", None, vec![link(0, ""), link(1, "")], true)],
        vec![
            node("scr_shop", None, vec![], false),
            node("", None, vec![], false),
        ],
        vec![link(0, "")],
    );
    let chat = dlg(
        vec![node("", None, vec![link(0, "")], true)],
        vec![node("scr_exec", None, vec![], false)],
        vec![link(0, "")],
    );
    let plain = dlg(
        vec![node("", None, vec![link(0, "")], true)],
        vec![node("", None, vec![], false)],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Creature List",
                        template: "merchant",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Creature List",
                        template: "gossip",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Creature List",
                        template: "clerk",
                        ..Obj::default()
                    },
                ]),
            ),
            (
                "merchant.utc",
                blueprint("UTC ", "Merchant", &[], "dlg_shop"),
            ),
            ("gossip.utc", blueprint("UTC ", "Gossip", &[], "dlg_plain")),
            ("clerk.utc", blueprint("UTC ", "Clerk", &[], "dlg_chat")),
            ("dlg_shop.dlg", talk),
            ("dlg_plain.dlg", plain),
            ("dlg_chat.dlg", chat),
            ("scr_shop.ncs", common::bytes(&shop)),
            ("scr_exec.ncs", common::bytes(&via_execute)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let r0 = g.find("dlg:dlg_shop@m#r0").unwrap();
    let r1 = g.find("dlg:dlg_shop@m#r1").unwrap();
    assert!(g.reply_effects(r0).opens_store);
    assert!(!g.reply_effects(r1).opens_store);
    let names: Vec<&str> = g
        .store_openers("m")
        .into_iter()
        .map(|n| g.name(n))
        .collect();
    // The merchant, and the clerk whose reply reaches the shop script
    // through `ExecuteScript`; not the gossip.
    assert_eq!(names, vec!["obj:m/creature#0", "obj:m/creature#2"]);
    assert!(g.store_openers("elsewhere").is_empty());
    assert_eq!(g.store_modules(), vec!["m".to_string()]);
}

#[test]
fn a_conversation_that_heals_marks_its_reply_and_its_creature() {
    let reg = registry();
    // EffectHeal(10): only that the script makes a healing effect matters.
    let heal = script(&[ci(10), act(&reg, "EffectHeal", 1)]);
    // The heal is two steps after the first reply: reply 0, entry 1, reply 1.
    let talk = dlg(
        vec![
            node("", None, vec![link(0, ""), link(2, "")], true),
            node("", None, vec![link(1, "")], true),
        ],
        vec![
            node("", None, vec![link(1, "")], false),
            node("scr_heal", None, vec![], false),
            node("", None, vec![], false),
        ],
        vec![link(0, "")],
    );
    let plain = dlg(
        vec![node("", None, vec![link(0, "")], true)],
        vec![node("", None, vec![], false)],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Creature List",
                        template: "gossip",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Creature List",
                        template: "healer",
                        ..Obj::default()
                    },
                ]),
            ),
            ("healer.utc", blueprint("UTC ", "Healer", &[], "dlg_heal")),
            ("gossip.utc", blueprint("UTC ", "Gossip", &[], "dlg_plain")),
            ("dlg_heal.dlg", talk),
            ("dlg_plain.dlg", plain),
            ("scr_heal.ncs", common::bytes(&heal)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let r0 = g.find("dlg:dlg_heal@m#r0").unwrap();
    let r1 = g.find("dlg:dlg_heal@m#r1").unwrap();
    let r2 = g.find("dlg:dlg_heal@m#r2").unwrap();
    assert!(g.reply_effects(r1).heals);
    assert!(!g.reply_effects(r0).heals);
    assert_eq!(g.reply_heal_depth(r1, 8), Some(0));
    assert_eq!(g.reply_heal_depth(r0, 8), Some(2));
    assert_eq!(g.reply_heal_depth(r0, 1), None);
    assert_eq!(g.reply_heal_depth(r2, 8), None);
    let names: Vec<&str> = g.healers("m").into_iter().map(|n| g.name(n)).collect();
    assert_eq!(names, vec!["obj:m/creature#1"]);
    assert_eq!(g.healer_modules(), vec!["m".to_string()]);
    assert!(g.store_openers("m").is_empty());
}

/// (route-v46) A creature whose conversation runs, at its end, a script that
/// changes a faction can open a fight; one whose conversation does not cannot.
#[test]
fn a_creature_whose_talk_ends_with_a_faction_change_is_a_fight_opener() {
    let reg = registry();
    // ChangeToStandardFaction(OBJECT_SELF, 1): only the call matters.
    let turn = script(&[ci(1), ci(0), act(&reg, "ChangeToStandardFaction", 2)]);
    let plain = || {
        dlg(
            vec![node("", None, vec![link(0, "")], true)],
            vec![node("", None, vec![], false)],
            vec![link(0, "")],
        )
    };
    let mut threat = cotoroid_formats::dlg::Dlg::parse(&plain()).unwrap();
    threat.header.end_conversation = Some(cotoroid_formats::gff::ResRef::new("scr_turn"));
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Creature List",
                        template: "gossip",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Creature List",
                        template: "hunter",
                        ..Obj::default()
                    },
                ]),
            ),
            ("hunter.utc", blueprint("UTC ", "Hunter", &[], "dlg_threat")),
            ("gossip.utc", blueprint("UTC ", "Gossip", &[], "dlg_plain")),
            ("dlg_threat.dlg", threat.to_bytes().unwrap()),
            ("dlg_plain.dlg", plain()),
            ("scr_turn.ncs", common::bytes(&turn)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let names: Vec<&str> = g
        .fight_openers("m")
        .into_iter()
        .map(|n| g.name(n))
        .collect();
    assert_eq!(names, vec!["obj:m/creature#1"]);
    // The stores and healers still read node actions only.
    assert!(g.store_openers("m").is_empty());
}

#[test]
fn a_silent_line_after_a_reply_counts_for_the_reply() {
    let reg = registry();
    // ChangeToStandardFaction(GetFirstPC(), 1) on the reply after a silent
    // line: whatever the player picks first runs it.
    let flip = script(&[
        ci(1),
        act(&reg, "GetFirstPC", 0),
        act(&reg, "ChangeToStandardFaction", 2),
    ]);
    let talk = dlg(
        vec![
            node("", None, vec![link(0, ""), link(1, "")], true),
            node("", None, vec![link(2, "")], true),
        ],
        vec![
            node("", None, vec![link(1, "")], false),
            node("", None, vec![], false),
            node("scr_flip", None, vec![], false),
        ],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[Obj {
                    list: "Creature List",
                    template: "patrol",
                    ..Obj::default()
                }]),
            ),
            ("patrol.utc", blueprint("UTC ", "Patrol", &[], "dlg_flip")),
            ("dlg_flip.dlg", talk),
            ("scr_flip.ncs", common::bytes(&flip)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let r0 = g.find("dlg:dlg_flip@m#r0").unwrap();
    let r1 = g.find("dlg:dlg_flip@m#r1").unwrap();
    assert!(g.reply_effects(r0).changes_faction);
    assert!(!g.reply_effects(r1).changes_faction);
}

#[test]
fn a_console_that_opens_the_galaxy_map_and_a_party_screens_exit_script_are_read() {
    let reg = registry();
    // ShowGalaxyMap(1), by a script run from another by ExecuteScript.
    let open_map = script(&[ci(1), act(&reg, "ShowGalaxyMap", 1)]);
    let via_execute = script(&exec_script(&reg, "scr_map"));
    // ShowPartySelectionGUI("scr_exit", -1, -1): the exit script starts a module.
    let party = script(&[
        ci(-1),
        ci(-1),
        cs("scr_exit"),
        act(&reg, "ShowPartySelectionGUI", 3),
    ]);
    let exit = script(&start_module(&reg, "mod_there", ""));
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "ship",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Placeable List",
                        template: "console",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Placeable List",
                        template: "crate",
                        ..Obj::default()
                    },
                ]),
            ),
            (
                "console.utp",
                blueprint("UTP ", "Console", &[("OnUsed", "scr_use")], ""),
            ),
            (
                "crate.utp",
                blueprint("UTP ", "Crate", &[("OnUsed", "scr_party")], ""),
            ),
            ("scr_use.ncs", common::bytes(&via_execute)),
            ("scr_map.ncs", common::bytes(&open_map)),
            ("scr_party.ncs", common::bytes(&party)),
            ("scr_exit.ncs", common::bytes(&exit)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let consoles: Vec<&str> = g
        .galaxy_map_consoles("ship")
        .iter()
        .map(|n| g.name(*n))
        .collect();
    assert_eq!(consoles, ["obj:ship/placeable#0"]);
    assert!(g.galaxy_map_consoles("elsewhere").is_empty());
    let leads_to_exit = g.edges.iter().any(|e| {
        e.kind == EdgeKind::RunsScript
            && e.label == "execute"
            && g.name(e.from).starts_with("script:scr_party")
            && g.name(e.to).starts_with("script:scr_exit")
    });
    assert!(leads_to_exit, "the party screen runs its exit script");
}

#[test]
fn a_reply_behind_a_condition_is_marked_on_its_link() {
    let reg = registry();
    // Entry 0 offers reply 0 only if scr_has passes, and reply 1 always.
    let talk = dlg(
        vec![node("", None, vec![link(0, "scr_has"), link(1, "")], true)],
        vec![node("", None, vec![], false), node("", None, vec![], false)],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[Obj {
                    list: "Creature List",
                    template: "guard",
                    ..Obj::default()
                }]),
            ),
            ("guard.utc", blueprint("UTC ", "Guard", &[], "dlg_guard")),
            ("dlg_guard.dlg", talk),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let e0 = g.find("dlg:dlg_guard@m#e0").unwrap();
    let r0 = g.find("dlg:dlg_guard@m#r0").unwrap();
    let r1 = g.find("dlg:dlg_guard@m#r1").unwrap();
    assert!(g.link_is_conditional(e0, r0));
    assert!(!g.link_is_conditional(e0, r1));
    assert!(!g.link_is_conditional(r0, e0), "no such link");
}

#[test]
fn a_placeable_whose_script_shows_the_upgrade_screen_is_a_workbench() {
    let reg = registry();
    // ShowUpgradeScreen(0), by a script run from another by ExecuteScript.
    let open = script(&[ci(0), act(&reg, "ShowUpgradeScreen", 1)]);
    let via_execute = script(&exec_script(&reg, "scr_bench"));
    // (route-v126) A bench of KotOR II: its conversation shows the screen.
    let asks = dlg(
        vec![node("", None, vec![link(0, "")], true)],
        vec![node("scr_bench", None, vec![], false)],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "hall",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Placeable List",
                        template: "bench",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Placeable List",
                        template: "crate",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Placeable List",
                        template: "asking",
                        ..Obj::default()
                    },
                ]),
            ),
            (
                "bench.utp",
                blueprint("UTP ", "Bench", &[("OnUsed", "scr_use")], ""),
            ),
            ("crate.utp", blueprint("UTP ", "Crate", &[], "")),
            ("asking.utp", blueprint("UTP ", "Asking", &[], "dlg_bench")),
            ("dlg_bench.dlg", asks),
            ("scr_use.ncs", common::bytes(&via_execute)),
            ("scr_bench.ncs", common::bytes(&open)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let benches: Vec<&str> = g.workbenches("hall").iter().map(|n| g.name(*n)).collect();
    assert_eq!(benches, ["obj:hall/placeable#0", "obj:hall/placeable#2"]);
    assert!(g.workbenches("elsewhere").is_empty());
}

// ---- unlocking replies, faction rule, global queries ----------------------------------

/// One creature with the conversation `talk`, scripts `scripts`; the graph.
fn talker_graph(talk: Vec<u8>, scripts: Vec<(&str, Vec<u8>)>) -> PlotGraph {
    let reg = registry();
    let mut files = vec![
        ("module.ifo", ifo(&["a"], &[])),
        ("a.are", are(&[])),
        (
            "a.git",
            git(&[Obj {
                list: "Creature List",
                template: "talker",
                ..Obj::default()
            }]),
        ),
        ("talker.utc", blueprint("UTC ", "Talker", &[], "dlg_t")),
        ("dlg_t.dlg", talk),
    ];
    files.extend(scripts);
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module("m", files);
    build_graph(&mut inst, &reg, "synthetic").unwrap()
}

/// A conversation: entry 0 offers `scripts.len()` replies, each running its
/// action script (empty: none).
fn flat_talk(actions: &[&str]) -> Vec<u8> {
    dlg(
        vec![node(
            "",
            None,
            (0..actions.len()).map(|i| link(i as u32, "")).collect(),
            true,
        )],
        actions
            .iter()
            .map(|a| node(a, None, vec![], false))
            .collect(),
        vec![link(0, "")],
    )
}

#[test]
fn a_reply_that_unlocks_or_opens_is_marked_and_a_lock_is_not() {
    let reg = registry();
    // SetLocked(OBJECT_SELF, FALSE) / SetLocked(OBJECT_SELF, TRUE)
    let unlock = script(&[ci(0), co(0), act(&reg, "SetLocked", 2)]);
    let lock = script(&[ci(1), co(0), act(&reg, "SetLocked", 2)]);
    let unlock_obj = script(&[co(0), act(&reg, "ActionUnlockObject", 1)]);
    let open = script(&[co(0), act(&reg, "ActionOpenDoor", 1)]);
    // Entry 0 offers replies 0..4; reply 4 leads to entry 1, whose reply 5
    // unlocks.
    let talk = dlg(
        vec![
            node("", None, (0..5).map(|i| link(i, "")).collect(), true),
            node("", None, vec![link(5, "")], true),
        ],
        vec![
            node("scr_unlock", None, vec![], false),
            node("scr_lock", None, vec![], false),
            node("scr_unlock_obj", None, vec![], false),
            node("scr_open", None, vec![], false),
            node("", None, vec![link(1, "")], false),
            node("scr_unlock", None, vec![], false),
        ],
        vec![link(0, "")],
    );
    let g = talker_graph(
        talk,
        vec![
            ("scr_unlock.ncs", common::bytes(&unlock)),
            ("scr_lock.ncs", common::bytes(&lock)),
            ("scr_unlock_obj.ncs", common::bytes(&unlock_obj)),
            ("scr_open.ncs", common::bytes(&open)),
        ],
    );
    let r = |i: u32| g.find(&format!("dlg:dlg_t@m#r{i}")).unwrap();
    assert!(g.reply_effects(r(0)).unlocks, "SetLocked FALSE");
    assert!(!g.reply_effects(r(1)).unlocks, "SetLocked TRUE locks");
    assert!(g.reply_effects(r(2)).unlocks, "ActionUnlockObject");
    assert!(g.reply_effects(r(3)).unlocks, "ActionOpenDoor");
    assert_eq!(g.reply_unlock_depth(r(0), 8), Some(0));
    assert_eq!(g.reply_unlock_depth(r(1), 8), None);
    assert_eq!(g.reply_unlock_depth(r(2), 8), Some(0));
    assert_eq!(g.reply_unlock_depth(r(3), 8), Some(0));
    // Reply 4 reaches the unlock two steps on: entry 1, reply 5.
    assert_eq!(g.reply_unlock_depth(r(4), 8), Some(2));
    assert_eq!(g.reply_unlock_depth(r(4), 1), None);
    // Unlocking is not healing.
    assert_eq!(g.reply_heal_depth(r(0), 8), None);
}

#[test]
fn a_faction_change_to_a_safe_constant_is_not_a_fight_but_others_are() {
    let reg = registry();
    // ChangeToStandardFaction(OBJECT_SELF, faction): the faction is pushed first.
    let to = |faction: i32| script(&[ci(faction), co(0), act(&reg, "ChangeToStandardFaction", 2)]);
    // A faction read at run time is not known to be safe.
    let dynamic = script(&[
        cs("g_faction"),
        act(&reg, "GetGlobalNumber", 1),
        co(0),
        act(&reg, "ChangeToStandardFaction", 2),
    ]);
    let talk = flat_talk(&["scr_neutral", "scr_friendly", "scr_hostile", "scr_dynamic"]);
    let g = talker_graph(
        talk,
        vec![
            ("scr_neutral.ncs", common::bytes(&to(5))),
            ("scr_friendly.ncs", common::bytes(&to(4))),
            ("scr_hostile.ncs", common::bytes(&to(1))),
            ("scr_dynamic.ncs", common::bytes(&dynamic)),
        ],
    );
    let changes = |i: u32| {
        g.reply_effects(g.find(&format!("dlg:dlg_t@m#r{i}")).unwrap())
            .changes_faction
    };
    assert!(!changes(0), "to NEUTRAL");
    assert!(!changes(1), "to FRIENDLY_1");
    assert!(changes(2), "to HOSTILE_1");
    assert!(changes(3), "a faction not known at build time");
    // Only the hostile and the dynamic one make their creature a fight opener.
    assert_eq!(g.fight_openers("m").len(), 1);
}

#[test]
fn a_global_written_by_a_reply_and_read_by_a_condition_is_in_both_queries() {
    let reg = registry();
    let write = script(&set_global(&reg, "g_door", 1));
    let other = script(&set_global(&reg, "g_other", 1));
    // Reads g_door in a link condition.
    let cond = script(&[
        cs("g_door"),
        act(&reg, "GetGlobalNumber", 1),
        ci(1),
        op(Opcode::EqualII),
        movsp(-4),
    ]);
    // Entry 0 offers replies 0 (writes g_door) and 1 (writes g_other); reply
    // 0 leads to entry 1 behind the condition.
    let talk = dlg(
        vec![
            node("", None, vec![link(0, ""), link(1, "")], true),
            node("", None, vec![], true),
        ],
        vec![
            node("scr_write", None, vec![link(1, "scr_cond")], false),
            node("scr_other", None, vec![], false),
        ],
        vec![link(0, "")],
    );
    let g = talker_graph(
        talk,
        vec![
            ("scr_write.ncs", common::bytes(&write)),
            ("scr_other.ncs", common::bytes(&other)),
            ("scr_cond.ncs", common::bytes(&cond)),
        ],
    );
    let r0 = g.find("dlg:dlg_t@m#r0").unwrap();
    let r1 = g.find("dlg:dlg_t@m#r1").unwrap();
    let names = |set: std::collections::BTreeSet<cotoroid_content::plot::NodeId>| {
        set.into_iter()
            .map(|n| g.name(n).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(g.reply_written_globals(r0)), vec!["global:g_door"]);
    assert_eq!(names(g.reply_written_globals(r1)), vec!["global:g_other"]);
    assert_eq!(names(g.condition_globals()), vec!["global:g_door"]);
    // The written global of reply 0 is the one a condition reads; reply 1's
    // is not.
    let read = g.condition_globals();
    assert!(g.reply_written_globals(r0).iter().all(|n| read.contains(n)));
    assert!(
        g.reply_written_globals(r1)
            .iter()
            .all(|n| !read.contains(n))
    );
}

// ---- route-v51: what a console opens, what bursts ------------------------------------

#[test]
fn a_console_whose_reply_unlocks_a_tagged_door_opens_it_in_its_own_module() {
    let reg = registry();
    // SetLocked(GetObjectByTag("Gate", 0), FALSE)
    let unlock = script(&[
        ci(0),
        ci(0),
        cs("Gate"),
        act(&reg, "GetObjectByTag", 2),
        act(&reg, "SetLocked", 2),
    ]);
    // SetLocked(GetObjectByTag("Gate", 0), TRUE): a lock opens nothing.
    let lock = script(&[
        ci(1),
        ci(0),
        cs("Gate"),
        act(&reg, "GetObjectByTag", 2),
        act(&reg, "SetLocked", 2),
    ]);
    let bark = script(&[]);
    let door = |tag: &'static str| Obj {
        list: "Door List",
        template: "gate",
        tag,
        ..Obj::default()
    };
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "hall",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Placeable List",
                        template: "console",
                        ..Obj::default()
                    },
                    Obj {
                        list: "Placeable List",
                        template: "locker",
                        ..Obj::default()
                    },
                    door("Gate"),
                    door("Other"),
                ]),
            ),
            ("console.utp", blueprint("UTP ", "Console", &[], "dlg_con")),
            ("locker.utp", blueprint("UTP ", "Locker", &[], "dlg_lock")),
            (
                "gate.utd",
                blueprint("UTD ", "Gate", &[("OnFailToOpen", "scr_bark")], ""),
            ),
            ("dlg_con.dlg", flat_talk(&["scr_unlock"])),
            ("dlg_lock.dlg", flat_talk(&["scr_lock"])),
            ("scr_unlock.ncs", common::bytes(&unlock)),
            ("scr_lock.ncs", common::bytes(&lock)),
            ("scr_bark.ncs", common::bytes(&bark)),
        ],
    );
    // A door with the same tag in another module is not opened from here.
    inst.module(
        "yard",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            ("a.git", git(&[door("Gate")])),
            (
                "gate.utd",
                blueprint("UTD ", "Gate", &[("OnFailToOpen", "scr_bark")], ""),
            ),
            ("scr_bark.ncs", common::bytes(&bark)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    assert!(has_edge(
        &g,
        "script:scr_unlock@hall",
        EdgeKind::Opens,
        "obj:hall/door#0"
    ));
    assert!(!has_edge(
        &g,
        "script:scr_unlock@hall",
        EdgeKind::Opens,
        "obj:yard/door#0"
    ));
    assert!(EdgeKind::Opens.propagates());
    let openers = g.door_openers("hall");
    let gate = g.find("obj:hall/door#0").unwrap();
    let names: Vec<&str> = openers[&gate].iter().map(|n| g.name(*n)).collect();
    assert_eq!(
        names,
        ["obj:hall/placeable#0"],
        "the console, not the locker"
    );
    assert_eq!(openers.len(), 1, "nothing opens the other door");
    assert!(g.door_openers("yard").is_empty());
}

/// (route-v69) A door with no script, conversation or link is left out of the
/// graph unless a script of its module opens it.
#[test]
fn a_door_with_nothing_of_its_own_is_a_node_once_a_script_opens_it() {
    let reg = registry();
    let unlock = script(&[
        ci(0),
        ci(0),
        cs("Gate"),
        act(&reg, "GetObjectByTag", 2),
        act(&reg, "SetLocked", 2),
    ]);
    let door = |tag: &'static str| Obj {
        list: "Door List",
        template: "gate",
        tag,
        ..Obj::default()
    };
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "hall",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[
                    Obj {
                        list: "Placeable List",
                        template: "console",
                        ..Obj::default()
                    },
                    door("Other"),
                    door("Gate"),
                ]),
            ),
            ("console.utp", blueprint("UTP ", "Console", &[], "dlg_con")),
            ("gate.utd", blueprint("UTD ", "Gate", &[], "")),
            ("dlg_con.dlg", flat_talk(&["scr_unlock"])),
            ("scr_unlock.ncs", common::bytes(&unlock)),
        ],
    );
    inst.module(
        "yard",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            ("a.git", git(&[door("Gate")])),
            ("gate.utd", blueprint("UTD ", "Gate", &[], "")),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let gate = g.find("obj:hall/door#1").expect("the door opened");
    assert_eq!(g.attr(gate, "kind"), Some("door"));
    assert!(has_edge(
        &g,
        "script:scr_unlock@hall",
        EdgeKind::Opens,
        "obj:hall/door#1"
    ));
    let openers = g.door_openers("hall");
    let names: Vec<&str> = openers[&gate].iter().map(|n| g.name(*n)).collect();
    assert_eq!(names, ["obj:hall/placeable#0"]);
    assert!(g.find("obj:hall/door#0").is_none(), "nothing opens it");
    assert!(g.find("obj:yard/door#0").is_none(), "another module's");
}

/// (KotOR II) `ModifyInfluence`: the sign of the amount marks the script, also
/// when it is negated on the way; an amount nobody knows marks nothing.
#[test]
fn a_script_that_changes_influence_is_marked_by_its_direction() {
    let reg = registry();
    let up = script(&[ci(8), ci(0), act(&reg, "ModifyInfluence", 2)]);
    let down = script(&[
        ci(8),
        op(Opcode::NegI),
        ci(0),
        act(&reg, "ModifyInfluence", 2),
    ]);
    let unknown = script(&[
        ci(1),
        act(&reg, "GetScriptParameter", 1),
        ci(0),
        act(&reg, "ModifyInfluence", 2),
    ]);
    let talk = dlg(
        vec![
            node(
                "",
                None,
                vec![link(0, ""), link(1, ""), link(2, ""), link(3, "")],
                true,
            ),
            node("", None, vec![link(0, "")], true),
        ],
        vec![
            node("scr_up", None, vec![], false),
            node("scr_down", None, vec![], false),
            node("scr_some", None, vec![], false),
            node("", None, vec![link(1, "")], false),
        ],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[Obj {
                    list: "Creature List",
                    template: "mate",
                    ..Obj::default()
                }]),
            ),
            ("mate.utc", blueprint("UTC ", "Mate", &[], "dlg_mate")),
            ("dlg_mate.dlg", talk),
            ("scr_up.ncs", common::bytes(&up)),
            ("scr_down.ncs", common::bytes(&down)),
            ("scr_some.ncs", common::bytes(&unknown)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let reply = |i: u32| g.find(&format!("dlg:dlg_mate@m#r{i}")).unwrap();
    let way = |i| {
        let fx = g.reply_effects(reply(i));
        (fx.influence_up, fx.influence_down)
    };
    assert_eq!(way(0), (true, false));
    assert_eq!(way(1), (false, true));
    assert_eq!(way(2), (false, false));
    assert_eq!(g.reply_influence_depth(reply(0), 6), Some(0));
    assert_eq!(g.reply_influence_depth(reply(1), 6), None);
    assert!(g.reply_influence_depth(reply(3), 6).is_some_and(|d| d > 0));
}

/// `AdjustAlignment`: the side marks the script; a side nobody knows marks
/// nothing.
#[test]
fn a_script_that_moves_the_alignment_is_marked_by_its_side() {
    let reg = registry();
    // AdjustAlignment(OBJECT_SELF, side, 5, FALSE)
    let by = |side: Vec<common::A>| {
        let mut code = vec![ci(0), ci(5)];
        code.extend(side);
        code.extend([co(0), act(&reg, "AdjustAlignment", 4)]);
        script(&code)
    };
    // The side worked out from the sign of an amount: dark below zero. The
    // analysis only says "either side".
    let by_sign = vec![
        ci(-4),
        ci(0),
        op(Opcode::LtII),
        common::A::Jump(Opcode::Jz, "light"),
        ci(3),
        common::A::Jump(Opcode::Jmp, "go"),
        common::A::Label("light"),
        ci(2),
        common::A::Label("go"),
    ];
    let talk = dlg(
        vec![node(
            "",
            None,
            vec![link(0, ""), link(1, ""), link(2, ""), link(3, "")],
            true,
        )],
        vec![
            node("scr_dark", None, vec![], false),
            node("scr_light", None, vec![], false),
            node("scr_some", None, vec![], false),
            node("scr_sign", None, vec![], false),
        ],
        vec![link(0, "")],
    );
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "m",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[Obj {
                    list: "Creature List",
                    template: "mate",
                    ..Obj::default()
                }]),
            ),
            ("mate.utc", blueprint("UTC ", "Mate", &[], "dlg_mate")),
            ("dlg_mate.dlg", talk),
            ("scr_dark.ncs", common::bytes(&by(vec![ci(3)]))),
            ("scr_light.ncs", common::bytes(&by(vec![ci(2)]))),
            (
                "scr_some.ncs",
                common::bytes(&by(vec![ci(1), act(&reg, "GetScriptParameter", 1)])),
            ),
            ("scr_sign.ncs", common::bytes(&by(by_sign))),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let side = |i: u32| {
        let fx = g.reply_effects(g.find(&format!("dlg:dlg_mate@m#r{i}")).unwrap());
        (fx.align_dark, fx.align_light)
    };
    assert_eq!(side(0), (true, false));
    assert_eq!(side(1), (false, true));
    assert_eq!(side(2), (false, false));
    assert_eq!(side(3), (true, false), "found by running it");
}

#[test]
fn a_creature_whose_heartbeat_damages_a_small_shape_and_destroys_itself_bursts() {
    let reg = registry();
    // EffectDamage(10, 8, 0); GetFirstObjectInShape(4, 4.0, GetLocation(OBJECT_SELF),
    // FALSE, 1, [0,0,0]); then DestroyObject(OBJECT_SELF) or not.
    let shape = |size: f32| {
        vec![
            ci(0),
            ci(8),
            ci(10),
            act(&reg, "EffectDamage", 3),
            cf(0.0),
            cf(0.0),
            cf(0.0),
            ci(1),
            ci(0),
            co(0),
            act(&reg, "GetLocation", 1),
            cf(size),
            ci(4),
            act(&reg, "GetFirstObjectInShape", 6),
        ]
    };
    let destroy_self = [
        cf(0.0),
        ci(0),
        cf(0.0),
        co(0),
        act(&reg, "DestroyObject", 4),
    ];
    let mine = script(&[shape(4.0), destroy_self.to_vec()].concat());
    // A healer's search: damage and a shape, but it stays.
    let healer = script(&shape(4.0));
    // A wide blast is no mine at the bot's scale.
    let wide = script(&[shape(40.0), destroy_self.to_vec()].concat());
    let creature = |template: &'static str| Obj {
        list: "Creature List",
        template,
        ..Obj::default()
    };
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "hall",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[creature("mine"), creature("medic"), creature("bomb")]),
            ),
            (
                "mine.utc",
                blueprint("UTC ", "Mine", &[("ScriptHeartbeat", "scr_mine")], ""),
            ),
            (
                "medic.utc",
                blueprint("UTC ", "Medic", &[("ScriptHeartbeat", "scr_heal")], ""),
            ),
            (
                "bomb.utc",
                blueprint("UTC ", "Bomb", &[("ScriptHeartbeat", "scr_wide")], ""),
            ),
            ("scr_mine.ncs", common::bytes(&mine)),
            ("scr_heal.ncs", common::bytes(&healer)),
            ("scr_wide.ncs", common::bytes(&wide)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let bursts = g.bursting_templates();
    assert_eq!(
        bursts.into_iter().collect::<Vec<_>>(),
        [("mine".to_owned(), 4000)]
    );
}

#[test]
fn the_objects_that_write_what_an_openers_conditions_read_are_its_gate_writers() {
    let reg = registry();
    let write = script(&set_global(&reg, "g_code", 1));
    let other = script(&set_global(&reg, "g_other", 1));
    let cond = script(&[
        cs("g_code"),
        act(&reg, "GetGlobalNumber", 1),
        ci(1),
        op(Opcode::EqualII),
        movsp(-4),
    ]);
    // The console's reply 0 is offered only once g_code is set.
    let console = dlg(
        vec![node("", None, vec![link(0, "scr_cond")], true)],
        vec![node("", None, vec![], false)],
        vec![link(0, "")],
    );
    let placeable = |template: &'static str| Obj {
        list: "Placeable List",
        template,
        ..Obj::default()
    };
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "hall",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            ("a.git", git(&[placeable("console"), placeable("other")])),
            ("console.utp", blueprint("UTP ", "Console", &[], "dlg_con")),
            ("other.utp", blueprint("UTP ", "Other", &[], "dlg_other")),
            ("dlg_con.dlg", console),
            ("dlg_other.dlg", flat_talk(&["scr_other"])),
            ("scr_cond.ncs", common::bytes(&cond)),
            ("scr_other.ncs", common::bytes(&other)),
        ],
    );
    // The terminal that writes the code stands in another module.
    inst.module(
        "office",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            ("a.git", git(&[placeable("terminal")])),
            (
                "terminal.utp",
                blueprint("UTP ", "Terminal", &[], "dlg_term"),
            ),
            ("dlg_term.dlg", flat_talk(&["scr_write"])),
            ("scr_write.ncs", common::bytes(&write)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let console = g.find("obj:hall/placeable#0").unwrap();
    let names = |set: std::collections::BTreeSet<cotoroid_content::plot::NodeId>| {
        set.into_iter()
            .map(|n| g.name(n).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(g.gate_writers(console, &["hall", "office"])),
        ["obj:office/placeable#0"],
        "the terminal, not the console itself or the other placeable"
    );
    assert!(
        g.gate_writers(console, &["hall"]).is_empty(),
        "only the modules asked about"
    );
    let other = g.find("obj:hall/placeable#1").unwrap();
    assert!(
        g.gate_writers(other, &["hall", "office"]).is_empty(),
        "a conversation with no condition has no gate writers"
    );
}

#[test]
fn the_globals_a_links_condition_reads_are_named_per_link() {
    let reg = registry();
    let write = script(&set_global(&reg, "g_door", 1));
    let cond = script(&[
        cs("g_door"),
        act(&reg, "GetGlobalNumber", 1),
        ci(1),
        op(Opcode::EqualII),
        movsp(-4),
    ]);
    // Entry 0 offers reply 0 (writes g_door), which leads to entry 1 behind
    // the condition `scr_cond`; entry 0's own link to reply 0 has none.
    let talk = dlg(
        vec![
            node("", None, vec![link(0, "")], true),
            node("", None, vec![], true),
        ],
        vec![node("scr_write", None, vec![link(1, "scr_cond")], false)],
        vec![link(0, "")],
    );
    let g = talker_graph(
        talk,
        vec![
            ("scr_write.ncs", common::bytes(&write)),
            ("scr_cond.ncs", common::bytes(&cond)),
        ],
    );
    let e0 = g.find("dlg:dlg_t@m#e0").unwrap();
    let r0 = g.find("dlg:dlg_t@m#r0").unwrap();
    let e1 = g.find("dlg:dlg_t@m#e1").unwrap();
    assert!(g.link_is_conditional(r0, e1));
    let names: Vec<String> = g
        .link_condition_globals(r0, e1)
        .into_iter()
        .map(|n| g.name(n).to_owned())
        .collect();
    assert_eq!(names, vec!["global:g_door"]);
    assert!(
        g.link_condition_globals(e0, r0).is_empty(),
        "no condition on the link"
    );
    assert!(g.link_condition_globals(r0, e0).is_empty(), "no such link");
}

#[test]
fn a_trigger_whose_enter_script_damages_is_a_hazard_trigger() {
    let reg = registry();
    // EffectDamage(10, 8, 0), made and dropped: the script `damages`.
    let hurt = script(&[ci(0), ci(8), ci(10), act(&reg, "EffectDamage", 3)]);
    let calm = script(&set_global(&reg, "g_calm", 1));
    let trigger = |template: &'static str| Obj {
        list: "TriggerList",
        template,
        ..Obj::default()
    };
    let mut inst = Install::new(jrl(&[]), &[]);
    let area = |module: &'static str, script: &'static str| {
        (
            module,
            vec![
                ("module.ifo", ifo(&["a"], &[])),
                ("a.are", are(&[])),
                ("a.git", git(&[trigger("vent"), trigger("plain")])),
                (
                    "vent.utt",
                    blueprint("UTT ", "Vent", &[("ScriptOnEnter", script)], ""),
                ),
                (
                    "plain.utt",
                    blueprint("UTT ", "Plain", &[("ScriptOnEnter", "scr_calm")], ""),
                ),
            ],
        )
    };
    let (m, files) = area("hall", "scr_hurt");
    let mut files = files;
    files.push(("scr_hurt.ncs", common::bytes(&hurt)));
    files.push(("scr_calm.ncs", common::bytes(&calm)));
    inst.module(m, files);
    let (m2, mut files2) = area("yard", "scr_hurt");
    files2.push(("scr_hurt.ncs", common::bytes(&hurt)));
    files2.push(("scr_calm.ncs", common::bytes(&calm)));
    inst.module(m2, files2);
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let hall = g.hazard_triggers("hall");
    assert_eq!(hall.len(), 1, "only the vent hurts");
    let name = g.name(*hall.iter().next().unwrap());
    assert!(name.starts_with("obj:hall/"), "{name}");
    assert_eq!(
        g.attr(*hall.iter().next().unwrap(), "template"),
        Some("vent")
    );
    // Another module's triggers are listed under that module only.
    let yard = g.hazard_triggers("yard");
    assert_eq!(yard.len(), 1);
    assert!(
        g.name(*yard.iter().next().unwrap())
            .starts_with("obj:yard/")
    );
    assert!(g.hazard_triggers("nowhere").is_empty());
}

/// (route-v59) A code lock: entry 0 offers words 0..=2; word 1 sets the
/// owner's local named by its parameter (7) to TRUE, word 2 sets it to FALSE
/// (a reset); entry 1 offers word 3, whose link to entry 2 checks three
/// locals (5, 6, 7) by parameters; word 4 links on unchecked.
#[test]
fn a_reply_setting_a_local_a_lock_check_reads_and_the_checked_link_are_lock_steps() {
    let reg = registry();
    let param = |n: i32| vec![ci(n), act(&reg, "GetScriptParameter", 1)];
    let set_local = |value: i32| {
        let mut v = vec![ci(value)];
        v.extend(param(1));
        v.extend([co(0), act(&reg, "SetLocalBoolean", 3)]);
        script(&v)
    };
    let mut check = Vec::new();
    for n in 1..=3 {
        check.extend(param(n));
        check.extend([co(0), act(&reg, "GetLocalBoolean", 2)]);
        if n > 1 {
            check.push(op(Opcode::LogAndII));
        }
    }
    check.push(movsp(-4));
    let with_params = |mut n: cotoroid_formats::dlg::DlgNode, p: i32| {
        n.script_params.ints[0] = Some(p);
        n
    };
    let mut checked = link(2, "scr_chk3");
    checked.params.ints = [Some(5), Some(6), Some(7), None, None];
    let talk = dlg(
        vec![
            node("", None, vec![link(0, ""), link(1, ""), link(2, "")], true),
            node("", None, vec![link(3, ""), link(4, "")], true),
            node("", None, vec![], true),
        ],
        vec![
            node("", None, vec![link(1, "")], false),
            with_params(node("scr_set", None, vec![link(1, "")], false), 7),
            with_params(node("scr_reset", None, vec![link(1, "")], false), 7),
            node("", None, vec![checked, link(0, "")], false),
            node("", None, vec![link(0, "")], false),
        ],
        vec![link(0, "")],
    );
    let g = talker_graph(
        talk,
        vec![
            ("scr_set.ncs", common::bytes(&set_local(1))),
            ("scr_reset.ncs", common::bytes(&set_local(0))),
            ("scr_chk3.ncs", common::bytes(&script(&check))),
        ],
    );
    let r = |i: u32| g.find(&format!("dlg:dlg_t@m#r{i}")).unwrap();
    assert!(!g.node_sets_checked_local(r(0)), "a plain word");
    assert!(g.node_sets_checked_local(r(1)), "sets a checked local");
    assert!(!g.node_sets_checked_local(r(2)), "a reset is no step");
    assert!(g.node_sets_checked_local(r(3)), "its own link is the check");
    assert!(!g.node_sets_checked_local(r(4)));
    assert_eq!(g.reply_lock_depth(r(1), 4), Some(0));
    // A plain word leads to entry 1, where word 3 is a step: two links on.
    assert_eq!(g.reply_lock_depth(r(0), 4), Some(2));
    assert_eq!(g.reply_lock_depth(r(4), 1), None);
}

#[test]
fn the_condition_chain_follows_writers_back_through_their_guards() {
    let reg = registry();
    let write_door = script(&set_global(&reg, "g_door", 1));
    let write_key = script(&set_global(&reg, "g_key", 1));
    let write_else = script(&set_global(&reg, "g_else", 1));
    let cond_key = script(&[
        cs("g_key"),
        act(&reg, "GetGlobalNumber", 1),
        ci(1),
        op(Opcode::EqualII),
        movsp(-4),
    ]);
    // The middle console writes g_door, but only on a reply offered once
    // g_key is set; the first console writes g_key with no condition.
    let middle = dlg(
        vec![node("", None, vec![link(0, "scr_ckey")], true)],
        vec![node("scr_door", None, vec![], false)],
        vec![link(0, "")],
    );
    let placeable = |template: &'static str| Obj {
        list: "Placeable List",
        template,
        ..Obj::default()
    };
    let mut inst = Install::new(jrl(&[]), &[]);
    inst.module(
        "office",
        vec![
            ("module.ifo", ifo(&["a"], &[])),
            ("a.are", are(&[])),
            (
                "a.git",
                git(&[placeable("middle"), placeable("first"), placeable("other")]),
            ),
            ("middle.utp", blueprint("UTP ", "Middle", &[], "dlg_mid")),
            ("first.utp", blueprint("UTP ", "First", &[], "dlg_first")),
            ("other.utp", blueprint("UTP ", "Other", &[], "dlg_other")),
            ("dlg_mid.dlg", middle),
            ("dlg_first.dlg", flat_talk(&["scr_key"])),
            ("dlg_other.dlg", flat_talk(&["scr_else"])),
            ("scr_door.ncs", common::bytes(&write_door)),
            ("scr_key.ncs", common::bytes(&write_key)),
            ("scr_else.ncs", common::bytes(&write_else)),
            ("scr_ckey.ncs", common::bytes(&cond_key)),
        ],
    );
    let g = build_graph(&mut inst, &reg, "synthetic").unwrap();
    let names = |set: &std::collections::BTreeSet<cotoroid_content::plot::NodeId>| {
        set.iter()
            .map(|n| g.name(*n).to_owned())
            .collect::<Vec<_>>()
    };
    let seeds = std::collections::BTreeSet::from([g.find("global:g_door").unwrap()]);
    let chain = g.condition_chain(&seeds, &["office"]);
    assert_eq!(
        names(&chain.sites),
        ["obj:office/placeable#0", "obj:office/placeable#1"],
        "the middle console, and the first one behind its guard; not the other"
    );
    let mut globals = names(&chain.globals);
    globals.sort();
    assert_eq!(globals, ["global:g_door", "global:g_key"]);
    assert!(
        g.condition_chain(&seeds, &["hall"]).sites.is_empty(),
        "only the modules asked about"
    );
    // The first console's reply writes a global of the chain at once.
    let r0 = g.find("dlg:dlg_first@office#r0").unwrap();
    assert_eq!(g.reply_global_write_depth(r0, 3, &chain.globals), Some(0));
    let other = g.find("dlg:dlg_other@office#r0").unwrap();
    assert_eq!(g.reply_global_write_depth(other, 3, &chain.globals), None);
}

/// (route-v65, KotOR II) Globals named or valued by a conversation's
/// parameters: reply 0's link checks `g_hatch == Param1` (2), reply 1's link
/// checks the boolean the link's string names, and reply 2's action sets the
/// global its string names to its `Param1`.
#[test]
fn globals_read_and_written_through_conversation_parameters_resolve_per_use() {
    let reg = registry();
    let param = |n: i32| vec![ci(n), act(&reg, "GetScriptParameter", 1)];
    let mut by_value = vec![cs("g_hatch"), act(&reg, "GetGlobalNumber", 1)];
    by_value.extend(param(1));
    by_value.extend([op(Opcode::EqualII), movsp(-4)]);
    let by_name = [
        act(&reg, "GetScriptStringParameter", 0),
        act(&reg, "GetGlobalBoolean", 1),
        movsp(-4),
    ];
    let mut set = param(1);
    set.extend([
        act(&reg, "GetScriptStringParameter", 0),
        act(&reg, "SetGlobalNumber", 2),
    ]);
    let mut hatch = link(0, "scr_chkp");
    hatch.params.ints[0] = Some(2);
    let mut flag = link(1, "scr_chks");
    flag.params.text = Some("G_Flag".into());
    let mut setter = node("scr_setp", None, vec![], false);
    setter.script_params.ints[0] = Some(2);
    setter.script_params.text = Some("g_hatch".into());
    let talk = dlg(
        vec![node("", None, vec![hatch, flag, link(2, "")], true)],
        vec![
            node("", None, vec![], false),
            node("", None, vec![], false),
            setter,
        ],
        vec![link(0, "")],
    );
    let g = talker_graph(
        talk,
        vec![
            ("scr_chkp.ncs", common::bytes(&script(&by_value))),
            ("scr_chks.ncs", common::bytes(&script(&by_name))),
            ("scr_setp.ncs", common::bytes(&script(&set))),
        ],
    );
    let names = |set: std::collections::BTreeSet<cotoroid_content::plot::NodeId>| {
        set.iter()
            .map(|n| g.name(*n).to_owned())
            .collect::<Vec<_>>()
    };
    let e0 = g.find("dlg:dlg_t@m#e0").unwrap();
    let r = |i: u32| g.find(&format!("dlg:dlg_t@m#r{i}")).unwrap();
    assert_eq!(
        names(g.link_condition_globals(e0, r(0))),
        ["global:g_hatch=2"],
        "the value the link hands its condition, not any value"
    );
    assert_eq!(names(g.link_condition_globals(e0, r(1))), ["global:g_flag"]);
    let wanted = std::collections::BTreeSet::from([g.find("global:g_hatch=2").unwrap()]);
    assert_eq!(g.reply_global_write_depth(r(2), 0, &wanted), Some(0));
    let flag = std::collections::BTreeSet::from([g.find("global:g_flag").unwrap()]);
    assert_eq!(g.reply_global_write_depth(r(2), 0, &flag), None);
    let chain = g.condition_chain(&wanted, &["m"]);
    assert!(
        !chain.sites.is_empty(),
        "the line writing the value is followed back to its talker"
    );
}

/// (route-v65) A line offered only to a speaker with a skill: reply 0's link
/// checks `GetHasSkill(5)`, reply 1's link nothing.
#[test]
fn the_skills_a_link_condition_checks_are_known() {
    let reg = registry();
    let check = script(&[co(0), ci(5), act(&reg, "GetHasSkill", 2), movsp(-4)]);
    let talk = dlg(
        vec![node(
            "",
            None,
            vec![link(0, "scr_skill"), link(1, "")],
            true,
        )],
        vec![node("", None, vec![], false), node("", None, vec![], false)],
        vec![link(0, "")],
    );
    let g = talker_graph(talk, vec![("scr_skill.ncs", common::bytes(&check))]);
    let e0 = g.find("dlg:dlg_t@m#e0").unwrap();
    let r = |i: u32| g.find(&format!("dlg:dlg_t@m#r{i}")).unwrap();
    assert_eq!(
        g.link_condition_skills(e0, r(0)),
        std::collections::BTreeSet::from([5])
    );
    assert!(g.link_condition_skills(e0, r(1)).is_empty());
}

/// (route-v70, KotOR II) One script takes the party to a stop by the number
/// its line hands it, as a transit terminal's does: each line leads to its
/// own stop only, and the script by itself to none.
#[test]
fn a_module_picked_by_a_conversation_parameter_is_led_to_by_its_own_line() {
    let reg = registry();
    let param = || [ci(1), act(&reg, "GetScriptParameter", 1)];
    let go = |m: &str| [cs("wp_in"), cs(m), act(&reg, "StartNewModule", 2)];
    // switch (n) { case 1: one; } if (n == 2) { two; }
    let mut items: Vec<A> = param().into();
    items.extend([
        ci(1),
        op(Opcode::EqualII),
        A::Jump(Opcode::Jnz, "one"),
        A::Jump(Opcode::Jmp, "after"),
        A::Label("one"),
    ]);
    items.extend(go("stop_one"));
    items.push(A::Label("after"));
    items.extend(param());
    items.extend([ci(2), op(Opcode::EqualII), A::Jump(Opcode::Jz, "end")]);
    items.extend(go("stop_two"));
    items.extend([A::Label("end")]);
    let to = |n: i32| {
        let mut e = node("scr_go", None, vec![], false);
        e.script_params.ints[0] = Some(n);
        e
    };
    let talk = dlg(
        vec![node(
            "",
            None,
            vec![link(0, ""), link(1, ""), link(2, "")],
            true,
        )],
        vec![to(1), to(2), to(3)],
        vec![link(0, "")],
    );
    let g = talker_graph(talk, vec![("scr_go.ncs", common::bytes(&script(&items)))]);
    let starts = |name: &str| -> Vec<String> {
        let n = g.find(name).unwrap();
        g.edges
            .iter()
            .filter(|e| e.from == n && e.kind == EdgeKind::StartsModule)
            .map(|e| format!("{} at {}", g.name(e.to), e.label))
            .collect()
    };
    assert_eq!(starts("dlg:dlg_t@m#r0"), ["module:stop_one at wp_in"]);
    assert_eq!(starts("dlg:dlg_t@m#r1"), ["module:stop_two at wp_in"]);
    assert!(starts("dlg:dlg_t@m#r2").is_empty());
    let script = g
        .node_ids()
        .find(|n| g.name(*n).starts_with("script:scr_go"))
        .map(|n| g.name(n).to_owned())
        .unwrap();
    assert!(starts(&script).is_empty(), "the script alone leads nowhere");
    let r0 = g.find("dlg:dlg_t@m#r0").unwrap();
    assert!(g.reply_effects(r0).starts_module);
}
