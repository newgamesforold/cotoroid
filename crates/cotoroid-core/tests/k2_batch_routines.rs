// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The KotOR II batch routines
//! (`k2_batch_routines.rs`, the ones of `k2_ai_routines.rs` and
//! `plain_routines.rs` it corrected, and what it settled of
//! `k2_world_routines.rs`). Synthetic module only; no game content.

use crate::combat_common;
use crate::k2_common::{self, K2Module, saved};
use crate::scripts_common::{E, St, TestModule, act, call, d, s, tag};
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_ncs::ActionRegistry;
use cotoroid_protocol::TransitRefusal;

use combat_common::{creature, hp, idle, num, player};

fn base() -> TestModule {
    let mut m = combat_common::module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.with_k2_nss();
    m
}

fn run(m: &mut TestModule, body: Vec<St>) -> World {
    m.k2_script("k2_load", body);
    m.on_module_load("k2_load");
    let mut w = combat_common::load(m, 1);
    idle(&mut w, 3);
    clean(&w);
    w
}

fn clean(w: &World) {
    let stats = &w.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    assert!(
        stats.fallback_by_routine.is_empty(),
        "{:?}",
        stats.fallback_by_routine
    );
}

fn cr() -> E {
    tag("SYN_CREATURE")
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn numbers(w: &World, n: usize) -> Vec<i8> {
    (0..n).map(|i| num(w, &format!("n{i}")).unwrap()).collect()
}

#[test]
fn a_fake_fighter_counts_only_where_fake_combat_does() {
    let mut m = base();
    // The KotOR II prototype, with its second argument.
    let nss = String::from_utf8(k2_common::nss()).unwrap();
    let line = nss
        .lines()
        .find(|l| l.starts_with("int GetIsInCombat("))
        .unwrap()
        .to_owned();
    let nss = nss
        .replace(
            &line,
            "int GetIsInCombat(object oCreature = OBJECT_SELF, int bOnlyCountReal = FALSE);",
        )
        .into_bytes();
    let reg = ActionRegistry::from_nss_bytes(&nss).expect("parses");
    let ask = |n, real| set(n, call("GetIsInCombat", vec![cr(), E::I(real)]));
    m.script_for(
        &reg,
        "k2_load",
        vec![
            ask(0, 0),
            d("SetFakeCombatState", vec![cr(), E::I(1)]),
            ask(1, 0),
            ask(2, 1),
            d("SetFakeCombatState", vec![cr(), E::I(0)]),
            ask(3, 0),
            d("SetFakeCombatState", vec![cr(), E::I(1)]),
        ],
    );
    m.file("nwscript.nss", nss);
    m.on_module_load("k2_load");
    let mut w = combat_common::load(&m, 1);
    idle(&mut w, 3);
    clean(&w);
    assert_eq!(numbers(&w, 4), [0, 1, 0, 0]);
    // It is no fight for the rules, and the frontend draws the pose.
    assert!(w.in_fake_combat(creature()) && !w.in_combat(creature()));
    let view = |w: &World| {
        w.snapshot()
            .entities
            .iter()
            .find(|e| e.id == creature())
            .unwrap()
            .in_combat
    };
    assert!(view(&w));
    // Real combat takes its place.
    w.force_in_combat(creature());
    assert!(!w.in_fake_combat(creature()) && w.in_combat(creature()));
    assert!(view(&w));
}

#[test]
fn an_action_on_the_queue_is_pending() {
    let mut m = base();
    let w = run(
        &mut m,
        vec![
            set(0, call("GetCombatActionsPending", vec![cr()])),
            d(
                "AssignCommand",
                vec![cr(), act(vec![d("ActionWait", vec![E::F(5.0)])])],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.02),
                    act(vec![set(1, call("GetCombatActionsPending", vec![cr()]))]),
                ],
            ),
            set(2, call("GetCombatActionsPending", vec![tag("SYN_DOOR")])),
            set(3, call("GetCombatActionsPending", vec![E::Invalid])),
        ],
    );
    assert_eq!(numbers(&w, 4), [0, 1, 0, 0]);
}

#[test]
fn nobody_meditates_and_the_counted_routines_do_nothing() {
    let mut m = base();
    let w = run(
        &mut m,
        vec![
            set(0, call("IsMeditating", vec![cr()])),
            d("SetInputClass", vec![E::I(0)]),
            d("SetInputClass", vec![E::I(6)]),
            d("PlayOverlayAnimation", vec![cr(), E::I(123)]),
        ],
    );
    assert_eq!(numbers(&w, 1), [0]);
    let counts = &w.party().stats().routine_defaults;
    assert_eq!(counts.get("SetInputClass"), Some(&1), "6 is no class");
    assert_eq!(counts.get("PlayOverlayAnimation"), Some(&1));
}

#[test]
fn the_map_and_the_transit_are_turned_off_and_stay_off_in_a_save() {
    let mut m = base();
    let w = run(
        &mut m,
        vec![
            d("DisableMap", vec![E::I(1)]),
            d("SetDisableTransit", vec![E::I(1)]),
        ],
    );
    let w = saved(&w, &m);
    assert!(w.map_disabled());
    assert!(!w.return_button_shown());
    assert_eq!(
        w.return_button_refusal(),
        Some(TransitRefusal::NoReturnButton)
    );
    let mut m = base();
    let w = run(
        &mut m,
        vec![
            d("DisableMap", vec![E::I(1)]),
            d("SetDisableTransit", vec![E::I(1)]),
            d("DisableMap", vec![E::I(0)]),
            d("SetDisableTransit", vec![E::I(0)]),
        ],
    );
    assert!(!w.map_disabled());
    assert!(w.return_button_shown());
}

#[test]
fn an_attribute_moves_as_a_byte_and_constitution_moves_the_hit_points() {
    let strength = || call("GetAbilityScore", vec![cr(), E::I(0)]);
    let adjust = |a, n| d("AdjustCreatureAttributes", vec![cr(), E::I(a), E::I(n)]);
    // Three levels of the first class.
    let classed = || {
        let mut m = base();
        let mut class = Struct::new(2);
        class.push("Class", Value::Int(0));
        class.push("ClassLevel", Value::Short(3));
        m.set("syn_c.utc", "ClassList", Value::List(vec![class]));
        m
    };
    let mut plain = classed();
    let before = run(&mut plain, vec![set(0, strength())]);
    let mut m = classed();
    let w = run(
        &mut m,
        vec![
            set(0, strength()),
            adjust(0, 4),
            set(1, strength()),
            // No such attribute; not a creature.
            adjust(6, 4),
            d(
                "AdjustCreatureAttributes",
                vec![tag("SYN_DOOR"), E::I(0), E::I(4)],
            ),
            adjust(2, 4),
        ],
    );
    let n = numbers(&w, 2);
    assert_eq!(n[1] - n[0], 4);
    let max = |w: &World| w.derived(creature()).unwrap().max_hit_points;
    let step = max(&w) - max(&before);
    assert_eq!(step, 6, "a modifier two higher for three levels");
    assert_eq!(hp(&w, creature()) - hp(&before, creature()), step);
    // The byte wraps.
    let score = i32::from(n[0]);
    let mut m = base();
    let w = run(&mut m, vec![adjust(0, 256 - score), set(0, E::I(1))]);
    assert_eq!(w.sheet(creature()).unwrap().abilities.strength, 0);
}

#[test]
fn a_changed_appearance_shows_the_body_of_its_row() {
    let columns = ["label", "modeltype", "race", "modela", "texa"];
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in [
        ["own", "F", "syn_mc", "****", "****"],
        ["full", "F", "syn_full", "****", "****"],
        ["split", "B", "****", "syn_split", "syn_skin"],
    ] {
        t.push_row(
            row.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    let change = |row| d("ChangeObjectAppearance", vec![cr(), E::I(row)]);
    let world = |body: Vec<St>| {
        let mut m = base();
        m.file("appearance.2da", t.to_binary().unwrap());
        let w = run(&mut m, body);
        saved(&w, &m)
    };
    let w = world(vec![change(1)]);
    let shown = w.body_appearance(creature()).unwrap();
    assert_eq!(shown.model, "syn_full");
    assert!(
        w.disguise_hides_head(creature()),
        "a full model has its head"
    );
    assert_eq!(w.sheet(creature()).unwrap().appearance, 1);

    let w = world(vec![change(2)]);
    let shown = w.body_appearance(creature()).unwrap();
    assert_eq!(shown.model, "syn_split");
    assert_eq!(shown.texture.as_deref(), Some("syn_skin01"));
    assert!(!w.disguise_hides_head(creature()));

    // A row the table lacks and an object that is no creature: unchanged.
    let w = world(vec![
        change(900),
        d("ChangeObjectAppearance", vec![tag("SYN_DOOR"), E::I(1)]),
    ]);
    assert_eq!(w.body_appearance(creature()), None);
    assert!(!w.sheet(creature()).unwrap().appearance_changed);
}

#[test]
fn rebuilding_the_table_binds_a_slot_to_the_creature_with_its_tag() {
    let mut m = base();
    let utc = m.current("syn_c.utc").expect("template");
    m.file("syn_mate.utc", utc);
    m.set(
        "syn_mate.utc",
        "Tag",
        Value::ExoString("SYN_CREATURE".into()),
    );
    let w = run(
        &mut m,
        vec![
            d("AddAvailableNPCByTemplate", vec![E::I(3), s("syn_mate")]),
            d("RebuildPartyTable", vec![]),
        ],
    );
    assert_eq!(
        w.party().slot(3).and_then(|s| s.entity),
        Some(creature()),
        "the one that stands in the module"
    );
    assert_eq!(w.control().party(), [player()], "nobody joined");
}

#[test]
fn what_a_script_turned_off_goes_with_the_party_to_the_next_module() {
    let mut a = transition_common::module_a();
    a.with_k2_nss();
    a.k2_script(
        "k2_load",
        vec![
            d("DisableMap", vec![E::I(1)]),
            d("DisableHealthRegen", vec![E::I(1)]),
            d("SetForfeitConditions", vec![E::I(6)]),
            d("SetDisableTransit", vec![E::I(1)]),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d(
                        "StartNewModule",
                        vec![
                            s(transition_common::MOD_B),
                            s(transition_common::WP_B_IN),
                            s(""),
                            s(""),
                            s(""),
                            s(""),
                            s(""),
                            s(""),
                        ],
                    )]),
                ],
            ),
        ],
    );
    a.on_module_load("k2_load");
    let b = transition_common::module_b();
    let mut w = transition_common::world(&a, &b);
    let events = transition_common::run(&mut w, 60);
    assert_eq!(transition_common::changes(&events).len(), 1);
    assert!(w.map_disabled());
    assert!(w.health_regen_disabled());
    assert_eq!(w.forfeit_conditions(), 6);
    assert!(!w.transit_disabled(), "the switch is the area's");
}
