// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II companion influence and the alignment drift it drives
//! `GetInfluence`, `SetInfluence`,
//! `ModifyInfluence`, the notices they are due, and the drift of a
//! companion's alignment. Scripts are compiled against the synthetic
//! `nwscript.nss` with the routines declared last (`k2_common`). No game
//! content.

use std::collections::BTreeMap;

use crate::combat_common;
use crate::k2_common::{self, K2Module};
use crate::party_common;
use crate::scripts_common::{self, E, St, TestModule, call, d, s};

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    AbilityScores, INFLUENCE_SLOTS, LoadOptions, PlayerSpec, World, drifted_alignment,
    load_module_with_player, prestige_tier,
};
use cotoroid_ncs::ActionRegistry;
use cotoroid_protocol::{CoreCommand, EntityId, LevelUpChoices};
use cotoroid_resources::GameId;
use cotoroid_save::native::NativeSave;

use combat_common::{idle, num};

fn base() -> TestModule {
    let mut m = combat_common::module();
    let mut cat = cotoroid_formats::twoda::TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.with_k2_nss();
    m
}

fn on_load(m: &mut TestModule, body: Vec<St>) {
    m.k2_script("k2_load", body);
    m.on_module_load("k2_load");
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn gi(npc: i32) -> E {
    call("GetInfluence", vec![E::I(npc)])
}

fn world(m: &TestModule) -> World {
    combat_common::load(m, 1)
}

// ---- storage and the three routines ---------------------------

#[test]
fn a_script_reads_sets_modifies_and_clamps_influence() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(0, gi(3)), // never set: -1
            d("SetInfluence", vec![E::I(3), E::I(70)]),
            set(1, gi(3)),
            d("ModifyInfluence", vec![E::I(3), E::I(-30)]),
            set(2, gi(3)),
            d("ModifyInfluence", vec![E::I(3), E::I(500)]), // clamps to 100
            set(3, gi(3)),
            d("ModifyInfluence", vec![E::I(3), E::I(-500)]), // clamps to 0
            set(4, gi(3)),
            d("SetInfluence", vec![E::I(4), E::I(-9)]),
            set(5, gi(4)),
            d("SetInfluence", vec![E::I(4), E::I(1000)]),
            set(6, gi(4)),
            set(7, gi(5)), // another NPC is untouched: -1
            d("ModifyInfluence", vec![E::I(6), E::I(10)]), // from -1: 50 + 10
            set(8, gi(6)),
            d("ModifyInfluence", vec![E::I(7), E::I(0)]), // from -1: 50
            set(9, gi(7)),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    let got: Vec<_> = (0..10).map(|i| num(&w, &format!("n{i}"))).collect();
    assert_eq!(
        got,
        [-1, 70, 40, 100, 0, 0, 100, -1, 60, 50].map(Some),
        "{:?}",
        w.scripts().unwrap().stats.fallback_by_routine
    );
    let stats = &w.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    for r in ["GetInfluence", "SetInfluence", "ModifyInfluence"] {
        assert!(stats.implemented_by_routine.get(r).copied().unwrap_or(0) >= 1);
    }
}

#[test]
fn ids_outside_the_twelve_slots_read_zero_and_change_nothing() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(0, gi(-1)),
            set(1, gi(12)), // inside the party table, outside the influence table
            set(2, gi(-7)),
            d("SetInfluence", vec![E::I(-1), E::I(80)]),
            d("ModifyInfluence", vec![E::I(12), E::I(10)]),
            set(3, gi(-1)),
            set(4, gi(12)),
            set(5, gi(11)), // the last slot is real: -1 until set
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    let got: Vec<_> = (0..6).map(|i| num(&w, &format!("n{i}"))).collect();
    assert_eq!(got, [0, 0, 0, 0, 0, -1].map(Some));
    let defaults = &w.party().stats().routine_defaults;
    assert_eq!(defaults.get("GetInfluence"), Some(&5));
    assert_eq!(defaults.get("SetInfluence"), Some(&1));
    assert_eq!(defaults.get("ModifyInfluence"), Some(&1));
}

#[test]
fn influence_needs_no_slot_and_survives_its_removal() {
    let mut w = World::new(1);
    assert!(w.party().slot(3).is_none());
    assert_eq!(w.influence(3), Some(-1), "never set");
    assert!(w.set_influence(3, 61));
    assert_eq!(w.influence(3), Some(61), "held with no slot");
    assert!(!w.party_remove_available(3), "no slot to remove");
    assert_eq!(w.influence(3), Some(61));
    assert_eq!(w.influence(-1), None);
    assert_eq!(w.influence(INFLUENCE_SLOTS), None);
    assert_eq!(w.influence(INFLUENCE_SLOTS - 1), Some(-1));
    assert!(w.modify_influence(3, i32::MAX));
    assert_eq!(w.influence(3), Some(100), "saturating add, then clamp");
    assert!(w.modify_influence(3, i32::MIN));
    assert_eq!(w.influence(3), Some(0));
    assert!(!w.set_influence(INFLUENCE_SLOTS, 5));
    assert!(!w.modify_influence(-1, 5));
}

#[test]
fn modify_starts_an_unset_slot_at_fifty_and_zero_only_initialises() {
    let mut w = World::new(1);
    assert!(w.modify_influence(1, 0));
    assert_eq!(w.influence(1), Some(50), "-1 becomes 50");
    assert!(w.modify_influence(2, -20));
    assert_eq!(w.influence(2), Some(30));
    assert!(w.modify_influence(3, 80));
    assert_eq!(w.influence(3), Some(100), "50 + 80 clamps");
    // Set from -1 stores the value as it is.
    assert!(w.set_influence(4, 50));
    assert_eq!(w.influence(4), Some(50));
}

// ---- feedback -----------------------------------------------------------

#[test]
fn a_change_is_noticed_once_and_an_equal_value_not_at_all() {
    let mut w = World::new(1);
    let counts = |w: &World| {
        let s = w.party().stats();
        (s.influence_gained, s.influence_lost, s.influence_zeroed)
    };
    w.set_influence(3, 70); // -1 -> 70: gained
    assert_eq!(counts(&w), (1, 0, 0));
    w.set_influence(3, 70); // no change
    assert_eq!(counts(&w), (1, 0, 0));
    w.set_influence(3, 60); // lost
    assert_eq!(counts(&w), (1, 1, 0));
    w.modify_influence(3, 0); // no change
    assert_eq!(counts(&w), (1, 1, 0));
    w.modify_influence(3, 5); // gained
    assert_eq!(counts(&w), (2, 1, 0));
    w.modify_influence(3, -5); // lost
    assert_eq!(counts(&w), (2, 2, 0));
    w.set_influence(3, 100);
    w.modify_influence(3, 9); // clamped: the stored value did not change
    assert_eq!(counts(&w), (3, 2, 0));
    w.modify_influence(4, 0); // -1 -> 50 with a 0 modifier: no notice
    assert_eq!(counts(&w), (3, 2, 0));
    w.modify_influence(5, 7); // -1 -> 50 -> 57: gained
    assert_eq!(counts(&w), (4, 2, 0));
    w.set_influence(3, 0); // 100 -> 0: lost, and the achievement
    assert_eq!(counts(&w), (4, 3, 1));
    w.set_influence(99, 5); // outside the table: nothing
    assert_eq!(counts(&w), (4, 3, 1));
}

// ---- saved state ---------------------------------------------------------------

#[test]
fn influence_is_left_out_of_a_party_while_unset_and_round_trips() {
    let mut w = World::new(1);
    let json = serde_json::to_value(w.party()).unwrap();
    assert!(json.get("influence").is_none(), "{json}");
    w.set_influence(2, 80);
    let json = serde_json::to_value(w.party()).unwrap();
    assert!(json.get("influence").is_some());
    let sheet = cotoroid_core::CreatureSheet::default();
    let json = serde_json::to_value(&sheet).unwrap();
    assert!(json.get("base_good_evil").is_none(), "{json}");
}

#[test]
fn influence_survives_a_save_and_restore() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            d("SetInfluence", vec![E::I(1), E::I(15)]),
            d("SetInfluence", vec![E::I(9), E::I(95)]),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(w.influence(1), Some(15));
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert_eq!(restored.influence(1), Some(15));
    assert_eq!(restored.influence(9), Some(95));
    assert_eq!(restored.influence(4), Some(-1));
}

// ---- the drift formula ---------------------------------------------

#[test]
fn the_drift_formula_runs_both_ways_and_truncates() {
    // drift 1: all the way to the light end; drift -1: to the dark end.
    assert_eq!(drifted_alignment(50, 100, 0, 100, 0), 100);
    assert_eq!(drifted_alignment(50, 0, 0, 100, 0), 0);
    // A dark player with a loyal companion drifts the same way (-1 * 1).
    assert_eq!(drifted_alignment(50, 100, 0, 0, 0), 0);
    // Positive drift 0.5 * 0.5 = 0.25: 50 + 50 * 0.25 = 62.5, truncated.
    assert_eq!(drifted_alignment(50, 75, 0, 75, 0), 62);
    // Negative drift -0.25: 50 * 0.75 = 37.5, truncated toward zero.
    assert_eq!(drifted_alignment(50, 25, 0, 75, 0), 37);
    // No drift at the neutral point of either side.
    assert_eq!(drifted_alignment(33, 50, 0, 100, 0), 33);
    assert_eq!(drifted_alignment(33, 100, 0, 50, 0), 33);
    // The result stays between 0 and 100 whatever comes in.
    assert_eq!(drifted_alignment(100, 100, 0, 100, 5), 100);
    assert_eq!(drifted_alignment(0, 0, 0, 100, 5), 0);
    // Drift 2 at tier 5 would pass the end of the scale: clamped.
    assert_eq!(drifted_alignment(100, 0, 0, 100, 5), 0);
}

#[test]
fn the_players_charisma_moves_the_effective_influence_by_three_a_point() {
    // 60 + 3 * 2 = 66: drift (16 / 50) * 1 = 0.32 for a player at 100:
    // 40 + 60 * 0.32 = 59.2.
    assert_eq!(drifted_alignment(40, 60, 2, 100, 0), 59);
    // 60 - 3 * 2 = 54: drift 0.08: 40 + 4.8.
    assert_eq!(drifted_alignment(40, 60, -2, 100, 0), 44);
    // The effective influence is clamped to 0 to 100.
    assert_eq!(
        drifted_alignment(40, 99, 5, 100, 0),
        drifted_alignment(40, 100, 0, 100, 0)
    );
    assert_eq!(
        drifted_alignment(40, 2, -5, 100, 0),
        drifted_alignment(40, 0, 0, 100, 0)
    );
}

#[test]
fn the_prestige_tier_multiplies_the_drift_by_one_and_a_fifth_a_tier() {
    for (level, tier) in [
        (0, 0),
        (1, 1),
        (6, 1),
        (7, 2),
        (10, 2),
        (11, 3),
        (14, 3),
        (15, 4),
        (18, 4),
        (19, 5),
        (40, 5),
    ] {
        assert_eq!(prestige_tier(level), tier, "level {level}");
    }
    // Influence 70, player 90: base drift 0.8 * (20 / 50) = 0.32.
    assert_eq!(drifted_alignment(50, 70, 0, 90, 0), 66);
    // Tier 1: 0.8 * (20 * 1.2 / 50) = 0.384: 50 + 19.2.
    assert_eq!(drifted_alignment(50, 70, 0, 90, 1), 69);
    // Tier 5: 0.8 * (20 * 2 / 50) = 0.64: 40 + 60 * 0.64 = 78.4.
    assert_eq!(drifted_alignment(40, 70, 0, 90, 5), 78);
}

// ---- drift in a world ----------------------------------------------

const KREIA: (&str, [f32; 3]) = ("KREIA", [3.0, 2.0, 0.0]);

fn drift_module() -> TestModule {
    let mut m = party_common::module();
    party_common::add_creature(&mut m, KREIA.0, KREIA.1);
    m
}

fn drift_world(m: &TestModule, game: GameId) -> World {
    let mut w = party_common::load(m);
    w.set_game_for_test(game);
    w
}

fn join(w: &mut World, npc: i32, tag: &str) -> EntityId {
    let e = party_common::by_tag(w, tag);
    w.party_add_member(npc, e).expect("joins");
    e
}

fn alignment(w: &World, e: EntityId) -> i32 {
    w.sheet(e).unwrap().good_evil
}

#[test]
fn setting_influence_drifts_a_companion_in_the_area() {
    let mut w = drift_world(&drift_module(), GameId::K2);
    let player = party_common::player();
    let b = join(&mut w, 2, party_common::B.0);
    assert_eq!(w.derived(player).unwrap().values.modifiers.cha, 0);
    w.test_set_alignment(player, 100);
    // Joining with no influence and no table drifts nothing.
    assert_eq!(alignment(&w, b), 50);
    assert_eq!(w.influence(2), Some(-1));
    w.set_influence(2, 100);
    assert_eq!(alignment(&w, b), 100, "drift 1: the light end");
    assert_eq!(w.sheet(b).unwrap().base_good_evil, Some(50), "base stays");
    w.set_influence(2, 0);
    assert_eq!(alignment(&w, b), 0, "drift -1: the dark end, from the base");
    w.modify_influence(2, 75); // 0 + 75, the player at 100: drift 0.5
    assert_eq!(alignment(&w, b), 75);
    w.test_set_alignment(player, 75);
    w.set_influence(2, 25);
    assert_eq!(alignment(&w, b), 37);
    assert!(w.party().stats().influence_drifts >= 4);
}

#[test]
fn an_influence_set_before_the_companion_exists_drifts_when_it_joins() {
    let mut w = drift_world(&drift_module(), GameId::K2);
    let player = party_common::player();
    w.test_set_alignment(player, 100);
    w.set_influence(2, 100); // no creature for the slot yet
    let b = party_common::by_tag(&w, party_common::B.0);
    assert_eq!(alignment(&w, b), 50);
    w.party_add_member(2, b).expect("joins");
    assert_eq!(alignment(&w, b), 100, "added to the party");
}

#[test]
fn the_exempt_tag_stays_at_its_base_alignment() {
    let mut w = drift_world(&drift_module(), GameId::K2);
    let player = party_common::player();
    let k = party_common::by_tag(&w, KREIA.0);
    w.test_set_alignment(k, 30);
    w.party_add_member(3, k).expect("joins");
    w.test_set_alignment(player, 100);
    w.set_influence(3, 100);
    assert_eq!(alignment(&w, k), 30, "no drift");
    // Moved off its base, the next calculation clamps it back.
    w.test_set_alignment(k, 77);
    w.set_influence(3, 0);
    assert_eq!(alignment(&w, k), 30);
    // The influence itself is still kept.
    assert_eq!(w.influence(3), Some(0));
}

#[test]
fn an_unset_influence_starts_from_the_table_row_of_the_tag() {
    let mut w = drift_world(&drift_module(), GameId::K2);
    let player = party_common::player();
    w.test_set_influence_base(BTreeMap::from([("pa_b".to_owned(), 30)]));
    w.test_set_alignment(player, 100);
    let b = join(&mut w, 2, party_common::B.0);
    assert_eq!(w.influence(2), Some(30), "initialised and kept");
    // Drift (1.0) * ((30 - 50) / 50) = -0.4: 50 * 0.6.
    assert_eq!(alignment(&w, b), 30);
    // A tag with no row stays unset and does not drift.
    let c = join(&mut w, 4, party_common::C.0);
    assert_eq!(w.influence(4), Some(-1));
    assert_eq!(alignment(&w, c), 50);
}

#[test]
fn the_prestige_tier_of_the_player_is_read_from_its_feat_class_and_side() {
    let mut w = drift_world(&drift_module(), GameId::K2);
    let player = party_common::player();
    let b = join(&mut w, 2, party_common::B.0);
    // Player at 90, class level 11 of the light prestige class: tier 3
    // (1.6): 0.8 * (20 * 1.6 / 50) = 0.512: 50 + 25.6.
    w.test_edit_sheet(player, |s| {
        s.good_evil = 90;
        s.progression.feats.push(167);
        s.classes.push(cotoroid_core::ClassEntry {
            class: 12,
            level: 11,
        });
    });
    w.set_influence(2, 70);
    assert_eq!(alignment(&w, b), 75);
    // Without the feat the multiplier is 1.0: 0.8 * 0.4 = 0.32: 66.
    w.test_edit_sheet(player, |s| s.progression.feats.retain(|f| *f != 167));
    w.set_influence(2, 70);
    assert_eq!(alignment(&w, b), 66);
    // The feat on the wrong side of the scale gives nothing either.
    w.test_edit_sheet(player, |s| {
        s.progression.feats.push(167);
        s.good_evil = 55;
    });
    w.set_influence(2, 70);
    assert_eq!(alignment(&w, b), drifted_alignment(50, 70, 0, 55, 0));
    // The dark pair: feat 149, class 15, alignment at most 40.
    w.test_edit_sheet(player, |s| {
        s.progression.feats = vec![149];
        s.classes.clear();
        s.classes.push(cotoroid_core::ClassEntry {
            class: 15,
            level: 19,
        });
        s.good_evil = 10;
    });
    w.set_influence(2, 30);
    assert_eq!(alignment(&w, b), drifted_alignment(50, 30, 0, 10, 5));
}

#[test]
fn kotor_one_has_no_drift_and_no_base_alignment() {
    let mut w = drift_world(&drift_module(), GameId::K1);
    let player = party_common::player();
    let b = join(&mut w, 2, party_common::B.0);
    w.test_set_alignment(player, 100);
    w.set_influence(2, 100);
    assert_eq!(alignment(&w, b), 50);
    assert_eq!(w.sheet(b).unwrap().base_good_evil, None);
    assert_eq!(w.party().stats().influence_drifts, 0);
}

// ---- the other triggers --------------------------------------------------------

/// The K2 declarations with `AdjustAlignment`'s fourth argument.
fn nss_with_dont_modify() -> Vec<u8> {
    let text = String::from_utf8(k2_common::nss()).unwrap();
    let mut out = String::new();
    for line in text.lines() {
        if line.starts_with("void AdjustAlignment(") {
            out.push_str(
                "void AdjustAlignment(object oSubject, int nAlignment, int nShift, int bDontModifyNPCs = FALSE);\n",
            );
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.into_bytes()
}

fn script_module(body: Vec<St>) -> TestModule {
    let mut m = drift_module();
    let nss = nss_with_dont_modify();
    let reg = ActionRegistry::from_nss_bytes(&nss).expect("parses");
    m.file("nwscript.nss", nss);
    m.script_for(&reg, "k2_load", body);
    m.on_module_load("k2_load");
    m
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

#[test]
fn a_player_alignment_shift_recalculates_the_companions_unless_told_not_to() {
    for (dont_modify, expected) in [(0, 100), (1, 50)] {
        let m = script_module(vec![d(
            "AdjustAlignment",
            vec![pc(), E::I(2), E::I(50), E::I(dont_modify)],
        )]);
        let mut w = drift_world(&m, GameId::K2);
        let b = join(&mut w, 2, party_common::B.0);
        w.set_influence(2, 100); // the player is at 50: no drift yet
        assert_eq!(alignment(&w, b), 50);
        idle(&mut w, 3);
        assert_eq!(
            alignment(&w, party_common::player()),
            100,
            "the shift itself always applies"
        );
        assert_eq!(alignment(&w, b), expected, "bDontModifyNPCs {dont_modify}");
    }
}

#[test]
fn a_script_setting_a_companions_alignment_changes_its_base() {
    let m = script_module(vec![d(
        "SetGoodEvilValue",
        vec![scripts_common::tag(party_common::B.0), E::I(20)],
    )]);
    let mut w = drift_world(&m, GameId::K2);
    let b = join(&mut w, 2, party_common::B.0);
    w.test_set_alignment(party_common::player(), 100);
    w.set_influence(2, 100);
    assert_eq!(alignment(&w, b), 100);
    idle(&mut w, 3);
    assert_eq!(w.sheet(b).unwrap().base_good_evil, Some(20));
    assert_eq!(alignment(&w, b), 100, "drift 1 from the new base");
    w.set_influence(2, 50);
    assert_eq!(alignment(&w, b), 20, "no drift: the base");
}

#[test]
fn a_player_level_recalculates_the_companions() {
    let mut m = combat_common::module();
    m.script(
        "syn_load",
        vec![d("GiveXPToCreature", vec![pc(), E::I(1000)])],
    );
    m.on_module_load("syn_load");
    let spec = PlayerSpec {
        classes: vec!["beta:1".parse().expect("class")],
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([10, 10, 12, 14, 10, 10])),
        ..PlayerSpec::default()
    };
    let mut w = load_module_with_player(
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
    .world;
    w.set_game_for_test(GameId::K2);
    for _ in 0..2 {
        w.step(&[]);
    }
    let player = combat_common::player();
    let b = combat_common::creature();
    w.party_add_member(2, b).expect("joins");
    w.test_set_alignment(player, 100);
    w.set_influence(2, 100);
    assert_eq!(alignment(&w, b), 100);
    // Something moved the active alignment off the drift value.
    w.test_set_alignment(b, 10);
    let (events, _) = w.step(&[combat_common::cmd(
        1,
        CoreCommand::LevelUp {
            actor: player,
            choices: LevelUpChoices {
                powers: vec![0],
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        },
    )]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, cotoroid_protocol::CoreEvent::LevelGained { .. })),
        "a level was taken"
    );
    assert_eq!(alignment(&w, b), 100, "drift recalculated at level-up");
}
