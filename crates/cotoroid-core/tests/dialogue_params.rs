// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II dialogue fields: a link's `Active2`, `Not`, `Not2`
//! and `Logic`, the parameters of every script, and a node's `Script2`.
//! Synthetic DLGs and hand-assembled scripts only. The rules that are not
//! settled are provisional.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_formats::dlg::{DlgLink, ScriptParams};
use cotoroid_formats::gff::ResRef;
use cotoroid_protocol::CoreEvent;

use cotoroid_ncs::ActionRegistry;
use dialogue_common::*;
use scripts_common::{E, St, TestModule, call, d, s};

/// The synthetic `nwscript.nss` with the two KotOR II routines of this file
/// declared last, so every other routine keeps its id. (The shared synthetic
/// file cannot gain them: its fingerprint is baked into the save fixtures.)
fn k2_nss() -> Vec<u8> {
    let mut nss = scripts_common::NSS.to_vec();
    nss.extend_from_slice(
        b"
int GetScriptParameter(int nIndex);
string GetScriptStringParameter();
",
    );
    nss
}

/// Scripts of these tests are compiled against that file, and the module
/// carries it.
trait K2Module {
    fn k2_script(&mut self, name: &str, body: Vec<St>) -> &mut Self;
}

impl K2Module for TestModule {
    fn k2_script(&mut self, name: &str, body: Vec<St>) -> &mut Self {
        let nss = k2_nss();
        let reg = ActionRegistry::from_nss_bytes(&nss).expect("parses");
        self.file("nwscript.nss", nss);
        self.script_for(&reg, name, body)
    }
}

fn params(ints: [Option<i32>; 5], text: Option<&str>) -> ScriptParams {
    ScriptParams {
        ints,
        text: text.map(str::to_owned),
    }
}

fn number(world: &World, name: &str) -> Option<i8> {
    world
        .scripts()
        .expect("present")
        .globals
        .numbers
        .get(name)
        .copied()
}

fn text(world: &World, name: &str) -> Option<Vec<u8>> {
    world
        .scripts()
        .expect("present")
        .globals
        .strings
        .get(name)
        .map(|v| v.as_bytes().to_vec())
}

fn offered(events: &[CoreEvent]) -> Vec<Vec<u32>> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueNodeEntered { replies, .. } => {
                Some(replies.iter().map(|r| r.reply).collect())
            }
            _ => None,
        })
        .collect()
}

/// `GetScriptParameter(n)`.
fn p(n: i32) -> E {
    call("GetScriptParameter", vec![E::I(n)])
}

/// A script that copies the parameters it sees into globals
/// `<prefix>1`..`<prefix>5` and `<prefix>s`.
fn recorder(prefix: &'static str) -> Vec<St> {
    let names: [&'static str; 5] = match prefix {
        "a" => ["a1", "a2", "a3", "a4", "a5"],
        "b" => ["b1", "b2", "b3", "b4", "b5"],
        _ => ["c1", "c2", "c3", "c4", "c5"],
    };
    let mut body: Vec<St> = names
        .iter()
        .enumerate()
        .map(|(i, n)| d("SetGlobalNumber", vec![s(n), p(i as i32 + 1)]))
        .collect();
    let string_name = match prefix {
        "a" => "as",
        "b" => "bs",
        _ => "cs",
    };
    body.push(d(
        "SetGlobalString",
        vec![s(string_name), call("GetScriptStringParameter", vec![])],
    ));
    body
}

/// A link to reply `index` with both conditions and their flags.
fn two_cond_link(
    index: u32,
    a: Option<&str>,
    not: u8,
    b: Option<&str>,
    not2: u8,
    logic: i32,
) -> DlgLink {
    DlgLink {
        index: Some(index),
        active: a.map(ResRef::new),
        not: Some(not),
        active2: b.map(ResRef::new),
        not2: Some(not2),
        logic: Some(logic),
        ..DlgLink::default()
    }
}

fn offered_by(links: Vec<DlgLink>, m_setup: impl FnOnce(&mut TestModule)) -> Vec<u32> {
    let n = links.len();
    let dlg = conversation(
        vec![entry(strref(1), links)],
        (0..n)
            .map(|i| reply(strref(30 + i as u32), vec![]))
            .collect(),
        vec![link(0)],
    );
    let mut m = module_with(&dlg);
    m.k2_script("syn_t", const_condition(1));
    m.k2_script("syn_f", const_condition(0));
    m_setup(&mut m);
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    offered(&events).into_iter().next().expect("entry entered")
}

/// `Active` AND `Active2` (Logic 0): both must pass; `Not` negates its own
/// script only; a link with one script is that script alone.
#[test]
fn active2_and_not_combine_by_logic_and() {
    let got = offered_by(
        vec![
            two_cond_link(0, Some("syn_t"), 0, Some("syn_t"), 0, 0), // T and T
            two_cond_link(1, Some("syn_t"), 0, Some("syn_f"), 0, 0), // T and F
            two_cond_link(2, Some("syn_f"), 0, Some("syn_t"), 0, 0), // F and T
            two_cond_link(3, Some("syn_t"), 0, Some("syn_f"), 1, 0), // T and not F
            two_cond_link(4, Some("syn_t"), 1, Some("syn_t"), 0, 0), // not T and T
            two_cond_link(5, None, 0, Some("syn_f"), 1, 0),          // only not F
            two_cond_link(6, Some("syn_t"), 1, None, 0, 0),          // only not T
            two_cond_link(7, None, 1, None, 1, 0),                   // none: Not ignored
        ],
        |_| {},
    );
    assert_eq!(got, [0, 3, 5, 7]);
}

/// Any nonzero `Logic` is OR.
#[test]
fn active2_combines_by_logic_or() {
    let got = offered_by(
        vec![
            two_cond_link(0, Some("syn_t"), 0, Some("syn_t"), 0, 1), // T or T
            two_cond_link(1, Some("syn_t"), 0, Some("syn_f"), 0, 1), // T or F
            two_cond_link(2, Some("syn_f"), 0, Some("syn_t"), 0, 1), // F or T
            two_cond_link(3, Some("syn_f"), 0, Some("syn_f"), 0, 1), // F or F
            two_cond_link(4, Some("syn_f"), 1, Some("syn_f"), 0, 1), // not F or F
            two_cond_link(5, Some("syn_f"), 0, Some("syn_t"), 1, 1), // F or not T
        ],
        |_| {},
    );
    assert_eq!(got, [0, 1, 2, 4]);
}

/// The second populated slot runs even when the first settles the answer,
/// and the result still combines by `Logic`.
#[test]
fn the_second_condition_runs_even_when_settled() {
    let dlg = conversation(
        vec![entry(
            strref(1),
            vec![
                two_cond_link(0, Some("syn_f"), 0, Some("syn_mark_and"), 0, 0),
                two_cond_link(1, Some("syn_t"), 0, Some("syn_mark_or"), 0, 1),
                two_cond_link(2, Some("syn_t"), 0, Some("syn_mark_run"), 0, 0),
            ],
        )],
        (0..3).map(|i| reply(strref(30 + i), vec![])).collect(),
        vec![link(0)],
    );
    let mut m = module_with(&dlg);
    declare_globals(&mut m);
    m.k2_script("syn_t", const_condition(1));
    m.k2_script("syn_f", const_condition(0));
    for name in ["syn_mark_and", "syn_mark_or", "syn_mark_run"] {
        let mut body = vec![d("SetGlobalNumber", vec![s(name), E::I(1)])];
        body.push(St::Local(E::I(1)));
        m.k2_script(name, body);
    }
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(number(&world, "syn_mark_and"), Some(1));
    assert_eq!(number(&world, "syn_mark_or"), Some(1));
    assert_eq!(number(&world, "syn_mark_run"), Some(1));
    // F and 1 is false; T or 1 and T and 1 are true.
    assert_eq!(offered(&events), [vec![1, 2]]);
}

/// A failing condition is false even when its `Not` is set.
#[test]
fn a_failing_condition_is_not_turned_true_by_not() {
    let got = offered_by(
        vec![
            two_cond_link(0, Some("syn_missing"), 1, None, 0, 0),
            two_cond_link(1, Some("syn_f"), 1, None, 0, 0),
        ],
        |_| {},
    );
    assert_eq!(got, [1]);
}

/// A condition reads its own parameter set: `Param1`.. for `Active`, the
/// `b` set for `Active2`.
#[test]
fn conditions_read_their_own_parameters() {
    let eq = |n: i32, v: i32| St::Local(E::EqI(Box::new(p(n)), Box::new(E::I(v))));
    let mut l0 = two_cond_link(0, Some("syn_p3_is_7"), 0, None, 0, 0);
    l0.params = params([None, None, Some(7), None, None], None);
    let mut l1 = two_cond_link(1, Some("syn_p3_is_7"), 0, None, 0, 0);
    l1.params = params([None, None, Some(8), None, None], None);
    // Active2 reads the b set, and does not see the first set.
    let mut l2 = two_cond_link(2, Some("syn_t"), 0, Some("syn_p3_is_7"), 0, 0);
    l2.params = params([None, None, Some(8), None, None], None);
    l2.params2 = params([None, None, Some(7), None, None], None);
    let mut l3 = two_cond_link(3, Some("syn_t"), 0, Some("syn_p3_is_7"), 0, 0);
    l3.params = params([None, None, Some(7), None, None], None);
    let got = offered_by(vec![l0, l1, l2, l3], |m| {
        m.k2_script("syn_p3_is_7", vec![eq(3, 7)]);
    });
    assert_eq!(got, [0, 2]);
}

/// `Script` then `Script2`, each with its own parameters; a script the action
/// starts reads the tuple bound for it.
#[test]
fn node_scripts_run_in_order_with_their_own_parameters() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_act"));
    dlg.entries[0].script_params = params([Some(1), Some(2), None, None, None], Some("hello"));
    dlg.entries[0].script2 = Some(ResRef::new("syn_act2"));
    dlg.entries[0].script2_params = params([None, None, None, None, Some(9)], Some("two"));
    // The reply's action has no second script and no parameters.
    dlg.replies[0].script = Some(ResRef::new("syn_act3"));
    let mut m = module_with(&dlg);
    declare_globals(&mut m);
    let mut act = recorder("a");
    act.push(d(
        "ExecuteScript",
        vec![s("syn_inner"), E::SelfObj, E::I(-1)],
    ));
    m.k2_script("syn_act", act);
    m.k2_script("syn_act2", recorder("b"));
    m.k2_script("syn_act3", recorder("c"));
    m.k2_script("syn_inner", {
        vec![
            d("SetGlobalNumber", vec![s("inner1"), p(1)]),
            d(
                "SetGlobalString",
                vec![s("inners"), call("GetScriptStringParameter", vec![])],
            ),
        ]
    });
    let mut world = load(&m).world;
    let (events, snap) = until_awaiting(&mut world, 400);
    let node = snap.dialogue.as_ref().expect("present").node;
    let ran = scripts_run(&events);
    let at = |n: &str| ran.iter().position(|r| r == n);
    assert!(at("syn_act") < at("syn_act2"), "{ran:?}");
    assert!(at("syn_act2").is_some());
    assert_eq!(number(&world, "a1"), Some(1));
    assert_eq!(number(&world, "a2"), Some(2));
    assert_eq!(number(&world, "a3"), Some(0));
    assert_eq!(text(&world, "as").as_deref(), Some(&b"hello"[..]));
    // Script2 has its own set: nothing of Script's.
    assert_eq!(number(&world, "b1"), Some(0));
    assert_eq!(number(&world, "b2"), Some(0));
    assert_eq!(number(&world, "b5"), Some(9));
    assert_eq!(text(&world, "bs").as_deref(), Some(&b"two"[..]));
    // A script the action starts reads the tuple bound for `Script`.
    assert_eq!(number(&world, "inner1"), Some(1));
    assert_eq!(text(&world, "inners").as_deref(), Some(&b"hello"[..]));
    // The latest binding stays: `Script2`'s.
    let bound = &world.scripts().expect("present").dialogue.bound_params;
    assert_eq!(bound.ints, [0, 0, 0, 0, 9]);
    assert_eq!(bound.text, "two");
    // The reply's action binds its own (empty) tuple: the defaults.
    let (picked, _) = world.step(&[cmd(2, select(node, 0))]);
    let (later, _) = run(&mut world, 300);
    let ran = [scripts_run(&picked), scripts_run(&later)].concat();
    assert!(ran.contains(&"syn_act3".to_owned()), "{ran:?} {picked:?}");
    assert_eq!(number(&world, "c1"), Some(0));
    assert_eq!(text(&world, "cs").as_deref(), Some(&b""[..]));
    assert_eq!(
        world.scripts().expect("present").dialogue.bound_params,
        Default::default()
    );
}

/// Before any binding the routines read 0 and the empty string (the research
/// leaves the initial values open), whatever the index.
#[test]
fn before_any_binding_the_parameters_are_the_defaults() {
    let mut m = TestModule::new();
    declare_globals(&mut m);
    m.k2_script("syn_out", {
        vec![
            d("SetGlobalNumber", vec![s("o1"), p(1)]),
            d("SetGlobalNumber", vec![s("o0"), p(0)]),
            d("SetGlobalNumber", vec![s("o9"), p(9)]),
            d(
                "SetGlobalString",
                vec![s("os"), call("GetScriptStringParameter", vec![])],
            ),
        ]
    });
    m.on_module_load("syn_out");
    let mut world = load(&m).world;
    run(&mut world, 2);
    for n in ["o1", "o0", "o9"] {
        assert_eq!(number(&world, n), Some(0), "{n}");
    }
    assert_eq!(text(&world, "os").as_deref(), Some(&b""[..]));
}

/// A KotOR I conversation (no second fields) runs exactly as before: one
/// condition, one action.
#[test]
fn a_kotor1_shaped_conversation_is_unchanged() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_act"));
    dlg.entries[0].reply_links = Some(vec![cond_link(0, "syn_f"), cond_link(1, "syn_t")]);
    let mut m = module_with(&dlg);
    m.k2_script("syn_t", const_condition(1));
    m.k2_script("syn_f", const_condition(0));
    m.k2_script("syn_act", set_flag(1));
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(offered(&events), [vec![1]]);
    assert_eq!(
        world
            .scripts()
            .expect("present")
            .globals
            .booleans
            .get("syn_flag"),
        Some(&true)
    );
}

/// Declares the globals these tests record into (the synthetic module
/// declares only three).
fn declare_globals(m: &mut TestModule) {
    use cotoroid_formats::twoda::TwoDa;
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    let mut add = |n: &str, t: &str| cat.push_row(vec![Some(n.into()), Some(t.into())]);
    add("syn_flag", "Boolean");
    for prefix in ["a", "b", "c"] {
        for i in 1..=5 {
            add(&format!("{prefix}{i}"), "Number");
        }
        add(&format!("{prefix}s"), "String");
    }
    for n in [
        "inner1",
        "o0",
        "o1",
        "o9",
        "syn_mark_and",
        "syn_mark_or",
        "syn_mark_run",
    ] {
        add(n, "Number");
    }
    for n in ["inners", "os"] {
        add(n, "String");
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
}

/// A nested synchronous call reads the tuple bound for the script that made
/// it, and so does the caller after the call returns; a later binding
/// replaces it.
#[test]
fn a_nested_script_reads_the_bound_tuple() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_outer"));
    dlg.entries[0].script_params = params([Some(4), Some(5), None, None, None], Some("kept"));
    let mut m = module_with(&dlg);
    declare_globals(&mut m);
    m.k2_script("syn_outer", {
        let mut body = vec![d(
            "ExecuteScript",
            vec![s("syn_inner"), E::SelfObj, E::I(-1)],
        )];
        // After the call returns the caller still reads the tuple.
        body.extend(recorder("a"));
        body
    });
    m.k2_script("syn_inner", {
        vec![
            d("SetGlobalNumber", vec![s("inner1"), p(1)]),
            d(
                "SetGlobalString",
                vec![s("inners"), call("GetScriptStringParameter", vec![])],
            ),
        ]
    });
    let mut world = load(&m).world;
    until_awaiting(&mut world, 10);
    assert_eq!(number(&world, "inner1"), Some(4));
    assert_eq!(text(&world, "inners").as_deref(), Some(&b"kept"[..]));
    assert_eq!(number(&world, "a2"), Some(5));
    assert_eq!(text(&world, "as").as_deref(), Some(&b"kept"[..]));
    // Still bound once the node's scripts have returned (no `Script2`, so no
    // second binding).
    let bound = &world.scripts().expect("present").dialogue.bound_params;
    assert_eq!(bound.ints, [4, 5, 0, 0, 0]);
    assert_eq!(bound.text, "kept");
}

/// An integer index outside 1..=5 reads 0 whatever is bound.
#[test]
fn an_index_outside_one_to_five_reads_zero() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_idx"));
    dlg.entries[0].script_params = params([Some(7); 5], Some("x"));
    let mut m = module_with(&dlg);
    declare_globals(&mut m);
    m.k2_script(
        "syn_idx",
        vec![
            d("SetGlobalNumber", vec![s("o0"), p(0)]),
            d("SetGlobalNumber", vec![s("o9"), p(6)]),
            d("SetGlobalNumber", vec![s("o1"), p(5)]),
            d("SetGlobalNumber", vec![s("a1"), p(-3)]),
        ],
    );
    let mut world = load(&m).world;
    until_awaiting(&mut world, 10);
    assert_eq!(number(&world, "o0"), Some(0));
    assert_eq!(number(&world, "o9"), Some(0));
    assert_eq!(number(&world, "a1"), Some(0));
    assert_eq!(number(&world, "o1"), Some(7), "index 5 is in range");
}

/// `Script2` is attempted after `Script` without a check of the
/// conversation between them. The synthetic harness cannot
/// end a conversation from a script and keep `OBJECT_SELF` alive, so this
/// has `Script` destroy the player's speaker object and asserts `Script2`
/// still runs.
#[test]
fn script2_runs_after_script_ends_the_conversation() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_ends"));
    dlg.entries[0].script2 = Some(ResRef::new("syn_after"));
    let mut m = module_with(&dlg);
    declare_globals(&mut m);
    m.k2_script(
        "syn_ends",
        vec![d("DestroyObject", vec![call("GetPCSpeaker", vec![])])],
    );
    m.k2_script("syn_after", set_flag(1));
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 6);
    assert!(scripts_run(&events).contains(&"syn_after".to_owned()));
    let flag = world
        .scripts()
        .expect("present")
        .globals
        .booleans
        .get("syn_flag");
    assert_eq!(flag, Some(&true));
}

/// A synthetic `alienvo.2da` and `emotion.2da`: the
/// `emotion.2da` `LABEL` of row 1 names the `alienvo.2da` column `angry`;
/// race row 2 has voices for both columns, the others none.
fn alien_tables(m: &mut TestModule) {
    use cotoroid_formats::twoda::TwoDa;
    let c = |s: &str| Some(s.to_owned());
    let mut alienvo = TwoDa::new(vec!["label".into(), "neutral".into(), "angry".into()]);
    alienvo.push_row(vec![c("a"), None, None]);
    alienvo.push_row(vec![c("b"), None, None]);
    alienvo.push_row(vec![c("c"), c("syn_alien_n"), c("Syn_Alien_A")]);
    let mut emotion = TwoDa::new(vec!["label".into()]);
    emotion.push_row(vec![c("neutral")]);
    emotion.push_row(vec![c("angry")]);
    m.file("alienvo.2da", alienvo.to_binary().expect("2da"));
    m.file("emotion.2da", emotion.to_binary().expect("2da"));
}

/// The voice the first entry is spoken with, after `edit`.
fn alien_first_voice(
    edit: impl FnOnce(&mut cotoroid_formats::dlg::Dlg),
    tables: bool,
) -> (Option<String>, u64) {
    let mut dlg = two_step();
    dlg.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
    edit(&mut dlg);
    let mut m = module_with(&dlg);
    m.file("syn_vo.wav", wav(1500));
    m.file("syn_alien_n.wav", wav(500));
    m.file("syn_alien_a.wav", wav(700));
    if tables {
        alien_tables(&mut m);
    }
    let loaded = load(&m);
    let missing = loaded.report.scripts.dialogues.alien_voice_tables_missing as u64;
    let mut world = loaded.world;
    let (_, snap) = run(&mut world, 2);
    (snap.dialogue.and_then(|d| d.voice_resref), missing)
}

/// A positive `AlienRaceNode` picks the `alienvo.2da` row, the node's
/// `Emotion` label the column; the owner's race serves a blank `Speaker`; a
/// lookup without a name, or without tables, keeps the authored voice
#[test]
fn alien_voice_choice_and_fallback() {
    let by_node = |race: i32, emotion: i32| {
        move |d: &mut cotoroid_formats::dlg::Dlg| {
            d.entries[0].alien_race_node = Some(race);
            d.entries[0].emotion = Some(emotion);
        }
    };
    // Row 2, column "angry" (emotion row 1); the cell is lowercased.
    assert_eq!(
        alien_first_voice(by_node(2, 1), true).0.as_deref(),
        Some("syn_alien_a")
    );
    // Emotion row 0 is "neutral".
    assert_eq!(
        alien_first_voice(by_node(2, 0), true).0.as_deref(),
        Some("syn_alien_n")
    );
    // A row with an empty cell: the authored voice.
    assert_eq!(
        alien_first_voice(by_node(1, 1), true).0.as_deref(),
        Some("syn_vo")
    );
    // Race 0 asks for nothing.
    assert_eq!(
        alien_first_voice(by_node(0, 1), true).0.as_deref(),
        Some("syn_vo")
    );
    // Emotion outside the table: the authored voice.
    assert_eq!(
        alien_first_voice(by_node(2, 9), true).0.as_deref(),
        Some("syn_vo")
    );
    // The owner's race serves a blank Speaker, not a named one, and a
    // positive node race wins over it.
    let owner = |race: i32, speaker: Option<&'static str>| {
        move |d: &mut cotoroid_formats::dlg::Dlg| {
            d.header.alien_race_owner = Some(race);
            d.entries[0].emotion = Some(1);
            d.entries[0].speaker = speaker.map(str::to_owned);
        }
    };
    assert_eq!(
        alien_first_voice(owner(2, None), true).0.as_deref(),
        Some("syn_alien_a")
    );
    assert_eq!(
        alien_first_voice(owner(2, Some("")), true).0.as_deref(),
        Some("syn_alien_a")
    );
    assert_eq!(
        alien_first_voice(owner(2, Some("SYN_DOOR")), true)
            .0
            .as_deref(),
        Some("syn_vo")
    );
    let both = |d: &mut cotoroid_formats::dlg::Dlg| {
        owner(1, None)(d);
        d.entries[0].alien_race_node = Some(2);
    };
    assert_eq!(
        alien_first_voice(both, true).0.as_deref(),
        Some("syn_alien_a")
    );
    // No tables: the authored voice, counted.
    assert_eq!(
        alien_first_voice(by_node(2, 1), false),
        (Some("syn_vo".to_owned()), 1)
    );
    // KotOR I shape (no such fields): untouched, nothing counted.
    assert_eq!(
        alien_first_voice(|_| {}, true),
        (Some("syn_vo".to_owned()), 0)
    );
}
