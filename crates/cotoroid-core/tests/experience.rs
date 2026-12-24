// SPDX-License-Identifier: GPL-3.0-or-later

//! Experience rules on the synthetic module with the synthetic rules tables of
//! `cotoroid-rules` (`exptable` levels 1 to 6 from 0, 1,000, 3,000, 6,000,
//! 10,000, 15,000; `xptable` columns c0..c2). The kill-side tests
//! (`a_death_with_no_killer_pays_the_player`, a killer outside
//! the party) are in `kill_experience.rs`. No game content.

use crate::combat_common;
use crate::party_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, EntityId, QueueMode};

use combat_common::{add_rules_tables, attack, cmd, creature, queued, until_end};
use party_common::{B, C, add_creature, by_tag, catalogue, player, run};
use scripts_common::{E, TestModule, call, d, s};

fn class_entry(class: i32, level: i16) -> Struct {
    let mut c = Struct::new(0);
    c.push("Class", Value::Int(class));
    c.push("ClassLevel", Value::Short(level));
    c
}

/// Two companions `B` and `C` (Betas of level 1), a plot table with
/// `plot_a` = 300.
fn module() -> TestModule {
    let mut m = TestModule::new();
    add_rules_tables(&mut m);
    for (tag, at) in [B, C] {
        add_creature(&mut m, tag, at);
    }
    catalogue(&mut m);
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(vec![class_entry(1, 1)]),
    );
    m.set("syn_c.utc", "Experience", Value::Int(0));
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, Value::Short(20));
    }
    let mut plot = TwoDa::new(vec!["xp".into(), "label".into()]);
    plot.push_row(vec![Some("300".into()), Some("plot_a".into())]);
    m.file("plot.2da", plot.to_binary().expect("2da"));
    m
}

fn load(m: &TestModule) -> World {
    let spec = PlayerSpec {
        classes: vec!["beta".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world
}

fn load_plain(m: &TestModule) -> World {
    let spec = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world
}

fn xp(w: &World, e: EntityId) -> i32 {
    w.sheet(e).expect("sheet").progression.experience
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn join_b() -> scripts_common::St {
    d(
        "AddPartyMember",
        vec![E::I(2), call("GetObjectByTag", vec![s(B.0)])],
    )
}

#[test]
fn a_plot_percentage_over_100_scales_without_a_clamp() {
    let mut m = module();
    m.script(
        "l_load",
        vec![join_b(), d("GivePlotXP", vec![s("plot_a"), E::I(150)])],
    );
    m.on_module_load("l_load");
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    // 300 x 150 / 100 = 450 for the player, floor(450 x 0.8) = 360 for B.
    assert_eq!((xp(&w, p), xp(&w, b)), (450, 360));
}

#[test]
fn an_unknown_plot_or_a_percentage_that_gives_nothing_awards_nothing() {
    let mut m = module();
    m.script(
        "l_load",
        vec![
            join_b(),
            d("GivePlotXP", vec![s("no_such_plot"), E::I(100)]),
            d("GivePlotXP", vec![s("plot_a"), E::I(0)]),
            d("GivePlotXP", vec![s("plot_a"), E::I(-50)]),
            // floor(300 x 0.3) = 90; floor(0.8 x 90) = 72.
            d("GivePlotXP", vec![s("plot_a"), E::I(30)]),
        ],
    );
    m.on_module_load("l_load");
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    assert_eq!((xp(&w, p), xp(&w, b)), (90, 72));
    assert_eq!(
        w.objects_stats().plot_unknown.get("no_such_plot").copied(),
        Some(1)
    );
}

#[test]
fn a_set_below_the_current_experience_is_rejected() {
    let m = module();
    let mut w = load(&m);
    let p = player();
    assert!(w.change_experience(p, 1_000, true));
    // A lower set, a set to zero, a negative set and a negative add leave it.
    for (value, set) in [
        (400, true),
        (0, true),
        (-5, true),
        (-1, false),
        (-5_000, false),
    ] {
        assert!(w.change_experience(p, value, set), "still a creature");
        let (events, _) = w.step(&[]);
        assert_eq!(xp(&w, p), 1_000, "value {value} set {set}");
        assert!(
            !events.iter().any(|e| matches!(
                e,
                CoreEvent::ExperienceChanged { creature, .. } if *creature == p
            )),
            "a rejected change emits no event"
        );
    }
    // Equal and higher values pass.
    w.change_experience(p, 1_000, true);
    assert_eq!(xp(&w, p), 1_000);
    w.change_experience(p, 2_500, true);
    assert_eq!(xp(&w, p), 2_500);
    w.change_experience(p, 0, false);
    assert_eq!(xp(&w, p), 2_500);
    // An add past the type's range saturates.
    w.change_experience(p, i32::MAX, false);
    assert_eq!(xp(&w, p), i32::MAX);
}

#[test]
fn a_member_below_the_share_is_not_caught_up_to_it() {
    // The player's experience is set past the member's (a set is not shared):
    // B stays at 0, and the next gain gives it only floor(0.8 x the gain),
    // not 80 per cent of the player's total.
    let mut m = module();
    m.script(
        "l_load",
        vec![
            join_b(),
            d("SetXP", vec![pc(), E::I(5_000)]),
            d("GiveXPToCreature", vec![pc(), E::I(100)]),
        ],
    );
    m.on_module_load("l_load");
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    assert_eq!((xp(&w, p), xp(&w, b)), (5_100, 80));
}

#[test]
fn a_companion_outside_the_party_gets_no_share() {
    // Would pay every roster companion 80 per cent. The
    // owner's saves contradict it (598 of 761 gains of available companions
    // outside the party were 0, 35 were 80 per cent), so the share stays
    // with the members of the party. C is on the module but not in the party.
    let mut m = module();
    m.script(
        "l_load",
        vec![join_b(), d("GiveXPToCreature", vec![pc(), E::I(1_000)])],
    );
    m.on_module_load("l_load");
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b, c) = (player(), by_tag(&w, B.0), by_tag(&w, C.0));
    assert_eq!((xp(&w, p), xp(&w, b), xp(&w, c)), (1_000, 800, 0));
}

#[test]
fn a_rating_past_the_last_column_pays_nothing() {
    // The synthetic table's last column is c2: a rating of 3 is past it.
    let mut m = combat_common::module();
    m.set("syn_c.utc", "ChallengeRating", Value::Float(3.0));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(5));
    m.set("syn_c.utc", "HitPoints", Value::Short(5));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(5));
    let mut w = load_plain(&m);
    w.force_combat_rolls(&[15, 4]);
    let (events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&events, 1).unwrap_or_else(|| panic!("accepted: {events:?}"));
    let mut all = events;
    all.extend(until_end(&mut w, action, 400));
    assert!(all.iter().any(|e| matches!(e, CoreEvent::Died { .. })));
    assert_eq!(xp(&w, player()), 0);
}
