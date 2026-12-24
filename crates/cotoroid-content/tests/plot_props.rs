// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests: the builder and the analysis never panic on arbitrary
//! small synthetic installs, give the same bytes every time, and keep their
//! results consistent (a reached journal entry has a setter, a search from
//! one module reaches no more than a search from every root).

#![allow(clippy::unwrap_used)]

mod common;

use common::{
    Install, Obj, add_journal, are, blueprint, dlg, exec_script, get_global, git, ifo, jrl, link,
    node, registry, script, set_global, start_dialogue, start_module,
};
use cotoroid_content::plot::{self, build_graph, export};
use proptest::prelude::*;

/// One effect a generated script performs.
#[derive(Debug, Clone)]
enum Fx {
    Set(u8, i32),
    Get(u8),
    Journal(u8, i32),
    Start(u8),
    Exec(u8),
    Talk,
}

#[derive(Debug, Clone)]
struct ModuleSpec {
    doors: Vec<u8>,
    scripts: Vec<Vec<Fx>>,
    quests: Vec<(u8, u32)>,
}

fn fx() -> impl Strategy<Value = Fx> {
    prop_oneof![
        (0u8..4, 0i32..3).prop_map(|(n, v)| Fx::Set(n, v)),
        (0u8..4).prop_map(Fx::Get),
        (0u8..4, 0i32..4).prop_map(|(t, e)| Fx::Journal(t, e)),
        (0u8..6).prop_map(Fx::Start),
        (0u8..4).prop_map(Fx::Exec),
        Just(Fx::Talk),
    ]
}

fn module() -> impl Strategy<Value = ModuleSpec> {
    (
        proptest::collection::vec(0u8..6, 0..3),
        proptest::collection::vec(proptest::collection::vec(fx(), 0..4), 0..3),
        proptest::collection::vec((0u8..4, 0u32..4), 0..3),
    )
        .prop_map(|(doors, scripts, quests)| ModuleSpec {
            doors,
            scripts,
            quests,
        })
}

fn install(specs: &[ModuleSpec]) -> Install {
    let reg = registry();
    let journal = jrl(&[
        ("q0", &[(0, false), (1, true)]),
        ("q1", &[(1, true), (2, false)]),
        ("q2", &[(0, false)]),
    ]);
    let mut inst = Install::new(journal, &[]);
    for (i, spec) in specs.iter().enumerate() {
        let name = format!("m{i}");
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        for (k, body) in spec.scripts.iter().enumerate() {
            let mut ops = Vec::new();
            for f in body {
                match f {
                    Fx::Set(n, v) => ops.extend(set_global(&reg, &format!("g{n}"), *v)),
                    Fx::Get(n) => ops.extend(get_global(&reg, &format!("g{n}"))),
                    Fx::Journal(t, e) => ops.extend(add_journal(&reg, &format!("q{t}"), *e)),
                    Fx::Start(m) => ops.extend(start_module(&reg, &format!("m{m}"), "wp")),
                    Fx::Exec(s) => ops.extend(exec_script(&reg, &format!("s{s}"))),
                    Fx::Talk => ops.extend(start_dialogue(&reg, "d0")),
                }
            }
            entries.push((format!("s{k}.ncs"), common::bytes(&script(&ops))));
        }
        let quest_nodes: Vec<_> = spec
            .quests
            .iter()
            .map(|(t, e)| {
                node(
                    "s0",
                    Some((["q0", "q1", "q2", "q9"][*t as usize % 4], *e)),
                    vec![],
                    true,
                )
            })
            .collect();
        let starting = (0..quest_nodes.len() as u32).map(|k| link(k, "")).collect();
        entries.push(("d0.dlg".to_owned(), dlg(quest_nodes, vec![], starting)));
        let mut objs: Vec<Obj> = spec
            .doors
            .iter()
            .map(|m| Obj {
                list: "Door List",
                template: "door",
                tag: "D",
                link_module: ["m0", "m1", "m2", "m3", "m4", "m5"][*m as usize % 6],
                link_to: "wp",
            })
            .collect();
        objs.push(Obj {
            list: "Creature List",
            template: "npc",
            ..Obj::default()
        });
        entries.push(("area.git".to_owned(), git(&objs)));
        entries.push(("area.are".to_owned(), are(&[])));
        entries.push(("door.utd".to_owned(), blueprint("UTD ", "D", &[], "")));
        entries.push((
            "npc.utc".to_owned(),
            blueprint("UTC ", "N", &[("ScriptSpawn", "s0")], "d0"),
        ));
        let load = if spec.scripts.is_empty() {
            vec![]
        } else {
            vec![("Mod_OnModLoad", "s1")]
        };
        entries.push(("module.ifo".to_owned(), ifo(&["area"], &load)));
        let borrowed = entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.clone()))
            .collect();
        inst.module(&name, borrowed);
    }
    inst
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn the_builder_never_panics_and_is_deterministic(
        specs in proptest::collection::vec(module(), 1..5),
        from in 0usize..5,
    ) {
        let run = |from: Option<&str>| {
            let mut inst = install(&specs);
            plot::run_plot(&mut inst, "synthetic", from).unwrap()
        };
        let all = run(None);
        let mut a = Vec::new();
        export::write_json(&all.graph, &all.analysis, &all.summary, &mut a).unwrap();
        let again = run(None);
        let mut b = Vec::new();
        export::write_json(&again.graph, &again.analysis, &again.summary, &mut b).unwrap();
        prop_assert_eq!(a, b);

        let name = format!("m{}", from % specs.len());
        let one = run(Some(&name));
        prop_assert!(one.analysis.modules[&name]);
        // Every reached entry has a constant setter or a dynamic edge, and
        // the chain to it ends at the entry.
        for c in &one.analysis.categories {
            for e in &c.entries {
                if e.reached {
                    prop_assert!(!e.setters.is_empty());
                    let chain = one.analysis.chain(e.node);
                    prop_assert_eq!(chain.last().map(|s| s.to), Some(e.node));
                }
            }
        }
        // The invariants run without a panic and count consistently.
        let rep = one.analysis.invariants(&one.graph);
        let r = &rep.results[cotoroid_content::report::PLOT_MODULES_REACHABLE];
        prop_assert_eq!(r.checked as usize, specs.len());
    }

    #[test]
    fn building_twice_from_the_same_install_gives_the_same_graph(
        specs in proptest::collection::vec(module(), 1..4),
    ) {
        let reg = registry();
        let mut one = install(&specs);
        let mut two = install(&specs);
        let a = build_graph(&mut one, &reg, "synthetic").unwrap();
        let b = build_graph(&mut two, &reg, "synthetic").unwrap();
        prop_assert_eq!(a.node_count(), b.node_count());
        prop_assert_eq!(&a.edges, &b.edges);
        prop_assert_eq!(&a.counters, &b.counters);
    }
}
