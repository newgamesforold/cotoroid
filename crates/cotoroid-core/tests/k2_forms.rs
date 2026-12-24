// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II Force forms and the Force-point routines (`powers/forms.rs`,
//! `script/force_form_routines.rs`; `specs/powers.md` section 15).
//! Synthetic module and tables only; no game
//! content.

use crate::combat_common;
use crate::items_common::{baseitems_table, flagged_entry, set_itemtypes, tag_of, uti};
use crate::k2_common::K2Module;
use crate::scripts_common::{E, St, TestModule, act, call, d, s, tag};

use cotoroid_core::items::slots;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::Value as GffValue;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreCommand, CoreEvent, LevelUpChoices};
use cotoroid_save::native::NativeSave;

use combat_common::{attack, cmd, creature, module, num, outcome, player, queued};
use cotoroid_core::powers::forms::{
    ATARU, FORCE_AFFINITY, FORCE_FOCUS, FORCE_POTENCY, JUYO, MAKASHI, NIMAN, SHIEN, SORESU,
};
use cotoroid_protocol::QueueMode;
use cotoroid_resources::GameId;

/// Spell 0: a light power, 20 points, form mask `0x10`.
const LIGHT: i32 = 0;
/// Spell 1: a dark power, 20 points, a blank form mask.
const DARK: i32 = 1;
/// Spell 2: a neutral power, 7 points, form mask `0x800`.
const PLAIN: i32 = 2;

/// A lightsaber form and a Force form.
const SABER_FORM: i32 = 258;
const FORCE_FORM: i32 = 265;

fn spells_2da() -> Vec<u8> {
    let row = |label: &str, cost: &str, side: &str, mask: &str| {
        [
            label, "50", cost, "****", "1", "ip0", "P", "k2f_imp", "170", "170", "0", side, "0",
            mask,
        ]
        .map(str::to_owned)
    };
    let rows = [
        row("Light", "20", "G", "0x10"),
        row("Dark", "20", "E", "****"),
        row("Plain", "7", "-", "0x800"),
    ];
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let slices: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "goodevil",
            "hostilesetting",
            "formmask",
        ],
        &slices,
    )
    .to_binary()
    .expect("2da")
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn eq(a: E, b: i32) -> E {
    E::EqI(Box::new(a), Box::new(E::I(b)))
}

/// The combat module with the global numbers `n0`..`n9`, the K2
/// declarations, the synthetic powers and a lightsaber base item (row 8,
/// item type 41) the player may take.
fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.with_k2_nss();
    m.file("spells.2da", spells_2da());
    let mut items = baseitems_table();
    for label in ["syn_a", "syn_b", "syn_saber"] {
        // The saber (row 8) goes in either hand (the right hand is checked).
        let slots = if label == "syn_saber" { "0x30" } else { "0x10" };
        let cells = [label, slots, "1", "0", "1", "8", "2", "2", "1"];
        items.push_row(cells.iter().map(|c| Some((*c).to_owned())).collect());
    }
    set_itemtypes(&mut items, &[(8, 41)]);
    m.file("baseitems.2da", items.to_binary().expect("2da"));
    m.set(
        "syn_c.utc",
        "ItemList",
        GffValue::List(vec![flagged_entry("syn_saber")]),
    );
    m.file(
        "syn_saber.uti",
        uti(
            "syn_saber",
            vec![("BaseItem", GffValue::Int(8)), ("Tag", tag_of("syn_saber"))],
        ),
    );
    // The impact script records what the cast costs its caster.
    m.k2_script(
        "k2f_imp",
        vec![set(5, call("GetSpellForcePointCost", vec![]))],
    );
    m
}

fn with_load(mut m: TestModule, body: Vec<St>) -> TestModule {
    m.k2_script("k2f_load", body);
    m.on_module_load("k2f_load");
    m
}

fn spec(points: i32) -> PlayerSpec {
    PlayerSpec {
        classes: vec!["beta:1".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    }
    .with_force(vec![LIGHT, DARK, PLAIN], points)
}

/// Loads the module; `armed` equips the player with the lightsaber the
/// hostile creature carried.
fn load_with(m: &TestModule, points: i32, armed: bool) -> World {
    let mut world = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec(points),
    )
    .expect("loads")
    .world;
    if armed {
        let held = *world.inventory_of(creature()).first().expect("saber");
        let saber = world.transfer_item(held, player()).expect("saber");
        world
            .equip_item(player(), saber, slots::RIGHT_WEAPON)
            .expect("equipped");
    }
    world
}

fn run(world: &mut World, ticks: u32) -> Vec<CoreEvent> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        all.extend(world.step(&[]).0);
    }
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    all
}

fn globals(world: &World, n: usize) -> Vec<i8> {
    (0..n)
        .map(|i| num(world, &format!("n{i}")).unwrap_or(-100))
        .collect()
}

fn cast_self(spell: i32) -> St {
    d(
        "AssignCommand",
        vec![
            pc(),
            act(vec![d(
                "ActionCastSpellAtObject",
                vec![
                    E::I(spell),
                    pc(),
                    E::I(0),
                    E::I(0),
                    E::I(0),
                    E::I(0),
                    E::I(0),
                ],
            )]),
        ],
    )
}

fn max_force(world: &World) -> i32 {
    world.max_vitality(player()).expect("sheet").1
}

fn current_force(world: &World) -> i32 {
    world.sheet(player()).expect("sheet").force_points
}

// ---- the table -------------------------------------------------------------------

#[test]
fn base_cost_and_form_mask_are_read_from_the_table() {
    let body = vec![
        set(0, call("GetSpellBaseForcePointCost", vec![E::I(LIGHT)])),
        set(1, call("GetSpellBaseForcePointCost", vec![E::I(PLAIN)])),
        set(2, call("GetSpellBaseForcePointCost", vec![E::I(99)])),
        set(3, call("GetSpellBaseForcePointCost", vec![E::I(-1)])),
        // `0x10` is 16; `****` is 0; `0x800` is 2048 (too big for a stored
        // global, so it is compared).
        set(4, call("GetSpellFormMask", vec![E::I(LIGHT)])),
        set(5, call("GetSpellFormMask", vec![E::I(DARK)])),
        set(6, eq(call("GetSpellFormMask", vec![E::I(PLAIN)]), 0x800)),
        set(7, call("GetSpellFormMask", vec![E::I(99)])),
    ];
    let mut w = load_with(&with_load(base(), body), 10, false);
    run(&mut w, 3);
    assert_eq!(globals(&w, 8), vec![20, 7, 0, 0, 16, 0, 1, 0]);
    assert_eq!(w.spell_form_mask(PLAIN), 0x800);
    assert_eq!(w.spell_base_force_cost(DARK), 20, "no alignment here");
}

// ---- the cost in a cast ------------------------------------------------------------

#[test]
fn the_cost_in_a_cast_is_what_the_cast_spends_and_zero_outside() {
    for (good_evil, expected) in [(50, [20, 20, 7]), (100, [10, 35, 7]), (0, [35, 10, 7])] {
        for (i, spell) in [LIGHT, DARK, PLAIN].into_iter().enumerate() {
            let body = vec![
                d("SetGoodEvilValue", vec![pc(), E::I(good_evil)]),
                // Outside a cast.
                set(4, call("GetSpellForcePointCost", vec![])),
                cast_self(spell),
            ];
            let mut w = load_with(&with_load(base(), body), 100, false);
            let events = run(&mut w, 120);
            let started: Vec<i32> = events
                .iter()
                .filter_map(|e| match e {
                    CoreEvent::CastStarted { cost, .. } => Some(*cost),
                    _ => None,
                })
                .collect();
            assert_eq!(started, vec![expected[i]], "alignment {good_evil}");
            assert_eq!(
                num(&w, "n5"),
                Some(i8::try_from(expected[i]).unwrap()),
                "the impact script sees the cost paid, alignment {good_evil}"
            );
            assert_eq!(num(&w, "n4"), Some(0), "outside a cast");
            // The base cost is the table's, whatever the alignment.
            assert_eq!(w.spell_base_force_cost(spell), [20, 20, 7][i]);
        }
    }
}

// ---- the bonus pool ------------------------------------------------------------

#[test]
fn the_bonus_pool_raises_the_maximum_not_the_current_points() {
    let mut w = load_with(&with_load(base(), vec![]), 12, false);
    run(&mut w, 2);
    let (max0, cur0) = (max_force(&w), current_force(&w));
    assert_eq!(w.bonus_force_points(player()), 0);
    assert!(cur0 <= max0);
    assert!(w.set_bonus_force_points(player(), 10));
    assert_eq!(max_force(&w), max0 + 10);
    assert_eq!(current_force(&w), cur0, "a rise does not fill");
    assert!(w.add_bonus_force_points(player(), 5));
    assert_eq!(
        (w.bonus_force_points(player()), max_force(&w)),
        (15, max0 + 15)
    );
    // Set replaces.
    w.set_bonus_force_points(player(), 4);
    assert_eq!(max_force(&w), max0 + 4);
    // Signed and unclamped: the pool goes below 0, the
    // maximum it joins does not.
    w.set_bonus_force_points(player(), -3);
    assert_eq!(
        (w.bonus_force_points(player()), max_force(&w)),
        (-3, max0 - 3)
    );
    w.add_bonus_force_points(player(), -100);
    assert_eq!(w.bonus_force_points(player()), -103);
    assert!((0..max0 - 3).contains(&max_force(&w)), "{}", max_force(&w));
    // A creature without a sheet is refused.
    assert!(!w.set_bonus_force_points(cotoroid_protocol::EntityId::new(9_999, 9_999), 3));
}

#[test]
fn lowering_the_pool_cuts_the_current_points_to_the_new_maximum() {
    let mut w = load_with(&with_load(base(), vec![]), 12, false);
    run(&mut w, 2);
    let max0 = max_force(&w);
    w.set_bonus_force_points(player(), 10);
    w.test_set_points(player(), 10, max0 + 10, max0);
    assert_eq!(current_force(&w), max0 + 10);
    w.add_bonus_force_points(player(), -6);
    assert_eq!(max_force(&w), max0 + 4);
    assert_eq!(current_force(&w), max0 + 4);
    w.set_bonus_force_points(player(), 0);
    assert_eq!(current_force(&w), max0);
}

#[test]
fn the_routines_set_and_add_the_signed_pool() {
    let body = vec![
        d("SetBonusForcePoints", vec![pc(), E::I(8)]),
        d("AddBonusForcePoints", vec![pc(), E::I(5)]),
        d("GetBonusForcePoints", vec![pc()]),
        d("AddBonusForcePoints", vec![pc(), E::I(-100)]),
        // Not a creature: counted, nothing changes.
        d("SetBonusForcePoints", vec![E::Invalid, E::I(9)]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    run(&mut w, 3);
    assert_eq!(w.bonus_force_points(player()), 13 - 100, "not clamped");
    let counted = w
        .party()
        .stats()
        .routine_defaults
        .get("SetBonusForcePoints");
    assert_eq!(counted, Some(&1));
    let body = vec![
        d("SetBonusForcePoints", vec![pc(), E::I(8)]),
        d("AddBonusForcePoints", vec![pc(), E::I(5)]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    run(&mut w, 3);
    assert_eq!(w.bonus_force_points(player()), 13);
}

#[test]
fn the_pool_survives_a_save_and_a_level_and_is_not_saved_at_zero() {
    let mut m = base();
    m.k2_script(
        "k2f_load",
        vec![
            d("SetBonusForcePoints", vec![pc(), E::I(10)]),
            d("GiveXPToCreature", vec![pc(), E::I(1000)]),
        ],
    );
    m.on_module_load("k2f_load");
    let mut w = load_with(&m, 12, false);
    run(&mut w, 3);
    let max = max_force(&w);
    assert_eq!(w.bonus_force_points(player()), 10);
    // The pool appears in a saved sheet only while set (bytes unchanged
    // for a world that never uses it).
    let json = serde_json::to_string(w.sheet(player()).unwrap()).unwrap();
    assert!(json.contains("bonus_force_points"), "{json}");
    let plain = load_with(&base(), 12, false);
    let json = serde_json::to_string(plain.sheet(player()).unwrap()).unwrap();
    assert!(!json.contains("bonus_force_points"), "{json}");
    assert!(!json.contains("current_form"), "{json}");

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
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
    assert_eq!(restored.bonus_force_points(player()), 10);
    assert_eq!(max_force(&restored), max);

    // A level does not lose it: the maximum stays above the levelled base.
    let before = restored.sheet(player()).unwrap().max_force_points;
    let events = restored
        .step(&[cmd(
            1,
            CoreCommand::LevelUp {
                actor: player(),
                choices: LevelUpChoices {
                    fill_automatic: true,
                    ..LevelUpChoices::default()
                },
            },
        )])
        .0;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::LevelGained { .. })),
        "{events:?}"
    );
    assert_eq!(restored.bonus_force_points(player()), 10);
    let after = restored.sheet(player()).unwrap().max_force_points;
    assert!(after >= before);
    assert_eq!(max_force(&restored), after + 10);
}

// ---- forms ----------------------------------------------------------------------

#[test]
fn a_form_is_set_only_for_a_form_the_creature_knows_as_a_power() {
    let body = vec![
        // Not known yet.
        d("SetCurrentForm", vec![pc(), E::I(FORCE_FORM)]),
        // A power that is not a form id.
        d("GrantSpell", vec![E::I(300), pc()]),
        d("SetCurrentForm", vec![pc(), E::I(300)]),
        d("SetCurrentForm", vec![pc(), E::I(257)]),
        // A feat of the form's number is not the form.
        d("GrantFeat", vec![E::I(FORCE_FORM), pc()]),
        d("SetCurrentForm", vec![pc(), E::I(FORCE_FORM)]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    run(&mut w, 3);
    assert_eq!(w.current_form(player()), None);
    assert!(!w.is_form_active(player(), FORCE_FORM));
    assert_eq!(
        w.party().stats().routine_defaults.get("SetCurrentForm"),
        Some(&4)
    );
    // With the powers, from a script: the form.
    let body = vec![
        d("GrantSpell", vec![E::I(FORCE_FORM), pc()]),
        d("GrantSpell", vec![E::I(SABER_FORM), pc()]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    run(&mut w, 3);
    assert!(w.set_current_form(player(), FORCE_FORM));
    assert_eq!(w.current_form(player()), Some(FORCE_FORM));
    // Only one is current.
    assert!(w.set_current_form(player(), SABER_FORM));
    assert_eq!(w.current_form(player()), Some(SABER_FORM));
    assert!(!w.set_current_form(player(), 269));
    assert_eq!(w.current_form(player()), Some(SABER_FORM));
}

#[test]
fn a_lightsaber_form_needs_a_wielded_lightsaber_a_force_form_does_not() {
    // Read after the saber is in hand: both forms in turn, by script.
    let body = vec![
        d("GrantSpell", vec![E::I(SABER_FORM), pc()]),
        d("GrantSpell", vec![E::I(FORCE_FORM), pc()]),
        d("SetCurrentForm", vec![pc(), E::I(SABER_FORM)]),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![
                    set(0, call("IsFormActive", vec![pc(), E::I(SABER_FORM)])),
                    set(1, call("IsFormActive", vec![pc(), E::I(FORCE_FORM)])),
                    d("SetCurrentForm", vec![pc(), E::I(FORCE_FORM)]),
                    set(2, call("IsFormActive", vec![pc(), E::I(FORCE_FORM)])),
                    set(3, call("IsFormActive", vec![pc(), E::I(SABER_FORM)])),
                    set(4, call("IsFormActive", vec![pc(), E::I(300)])),
                    set(5, call("IsFormActive", vec![E::Invalid, E::I(FORCE_FORM)])),
                ]),
            ],
        ),
    ];
    let mut w = load_with(&with_load(base(), body), 12, true);
    run(&mut w, 60);
    // Saber form current and saber in hand: active; the Force form is not
    // current yet. Then the Force form: active, the saber form is not.
    assert_eq!(globals(&w, 6), vec![1, 0, 1, 0, 0, 0]);

    // Without a saber a saber form is not active, a Force form is.
    let body = vec![
        d("GrantSpell", vec![E::I(SABER_FORM), pc()]),
        d("GrantSpell", vec![E::I(FORCE_FORM), pc()]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    run(&mut w, 3);
    assert!(w.set_current_form(player(), SABER_FORM));
    assert!(!w.is_form_active(player(), SABER_FORM));
    assert!(w.set_current_form(player(), FORCE_FORM));
    assert!(w.is_form_active(player(), FORCE_FORM));
}

#[test]
fn the_form_survives_a_save() {
    let m = with_load(
        base(),
        vec![
            d("GrantSpell", vec![E::I(FORCE_FORM), pc()]),
            d("SetCurrentForm", vec![pc(), E::I(FORCE_FORM)]),
        ],
    );
    let mut w = load_with(&m, 12, false);
    run(&mut w, 3);
    assert_eq!(w.current_form(player()), Some(FORCE_FORM));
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
    assert_eq!(restored.current_form(player()), Some(FORCE_FORM));
}

#[test]
fn a_world_that_never_uses_them_has_no_pool_and_no_form() {
    let mut w = load_with(&base(), 12, true);
    run(&mut w, 3);
    assert_eq!(w.bonus_force_points(player()), 0);
    assert_eq!(w.current_form(player()), None);
    for form in [258, 262, 264, 265, 268] {
        assert!(!w.is_form_active(player(), form));
    }
}

// ---- KotOR II's rules ------------------------------------------------------

/// `forceadjust.2da`: every bin makes a light power cost 1.5 times and a dark
/// one half.
fn forceadjust_2da() -> Vec<u8> {
    let mut t = TwoDa::new(vec!["GoodCost".into(), "EvilCost".into()]);
    for _ in 0..=10 {
        t.push_row(vec![Some("1.5".into()), Some("0.5".into())]);
    }
    t.to_binary().expect("2da")
}

/// [`load_with`] in KotOR II (the traits switch the forms' rules on).
fn load_k2(m: &TestModule, points: i32, armed: bool) -> World {
    let mut w = load_with(m, points, armed);
    w.set_game_for_test(GameId::K2);
    w
}

/// Teaches the player `form` and makes it current.
fn take_form(w: &mut World, form: i32) {
    w.learn_power(player(), form);
    assert!(w.set_current_form(player(), form));
}

fn preview(
    w: &World,
    actor: cotoroid_protocol::EntityId,
    target: cotoroid_protocol::EntityId,
) -> cotoroid_protocol::AttackPreviewView {
    w.attack_preview(actor, target, None).expect("preview")
}

#[test]
fn k2_cost_reads_forceadjust_party_only_and_potency_raises_it() {
    let mut m = base();
    m.file("forceadjust.2da", forceadjust_2da());
    let mut w = load_k2(&m, 100, false);
    run(&mut w, 2);
    let cost = |w: &World, who, spell| w.power_for(who, spell).unwrap().cost;
    // A party member: light x1.5, dark x0.5, a neutral power its base.
    assert_eq!(
        [LIGHT, DARK, PLAIN].map(|s| cost(&w, player(), s)),
        [30, 10, 7]
    );
    // Outside the party no multiplier.
    assert_eq!(cost(&w, creature(), LIGHT), 20);
    // Force Potency (or Mastery) as the current form: x1.2, truncated.
    take_form(&mut w, FORCE_POTENCY);
    assert_eq!(
        [LIGHT, DARK, PLAIN].map(|s| cost(&w, player(), s)),
        [36, 12, 8]
    );
    // The base cost and the mask stay the table's.
    assert_eq!(w.spell_base_force_cost(LIGHT), 20);
}

#[test]
fn k2_cast_spends_and_reports_the_k2_cost() {
    let mut m = with_load(base(), vec![cast_self(LIGHT)]);
    m.file("forceadjust.2da", forceadjust_2da());
    let mut w = load_k2(&m, 100, false);
    let events = run(&mut w, 120);
    let started: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { cost, .. } => Some(*cost),
            _ => None,
        })
        .collect();
    assert_eq!(started, vec![30]);
    assert_eq!(num(&w, "n5"), Some(30), "GetSpellForcePointCost");
}

#[test]
fn k1_cost_and_combat_ignore_forms_and_forceadjust() {
    let mut m = base();
    m.file("forceadjust.2da", forceadjust_2da());
    let mut w = load_with(&m, 100, true);
    run(&mut w, 2);
    take_form(&mut w, FORCE_POTENCY);
    // KotOR I's alignment percent at 50: the table's cost.
    assert_eq!(w.power_for(player(), LIGHT).unwrap().cost, 20);
    let before = preview(&w, player(), creature());
    take_form(&mut w, SHIEN);
    assert!(w.is_form_active(player(), SHIEN), "the state is kept");
    assert_eq!(
        w.form_combat(player(), creature()),
        cotoroid_core::powers::forms::FormCombat::default()
    );
    assert_eq!(preview(&w, player(), creature()), before);
    take_form(&mut w, FORCE_AFFINITY);
    assert_eq!(w.form_combat_force_regen(player(), 1000, 100), 100);
}

#[test]
fn a_lightsaber_form_needs_the_saber_in_the_right_hand() {
    let mut w = load_k2(&base(), 12, false);
    run(&mut w, 2);
    take_form(&mut w, SHIEN);
    let held = *w.inventory_of(creature()).first().expect("saber");
    let saber = w.transfer_item(held, player()).expect("saber");
    w.equip_item(player(), saber, slots::LEFT_WEAPON)
        .expect("equipped left");
    assert!(!w.is_form_active(player(), SHIEN), "left hand only");
    assert_eq!(w.form_combat(player(), creature()).attack, 0);
    w.equip_item(player(), saber, slots::RIGHT_WEAPON)
        .expect("equipped right");
    assert!(w.is_form_active(player(), SHIEN));
    assert_eq!(w.form_combat(player(), creature()).attack, 2);
}

#[test]
fn the_attackers_form_changes_its_round() {
    let mut w = load_k2(&base(), 12, true);
    run(&mut w, 2);
    let base = preview(&w, player(), creature());
    let with = |w: &mut World, form| {
        take_form(w, form);
        preview(w, player(), creature())
    };
    // Shien: +2 attack, +1 multiplier.
    let p = with(&mut w, SHIEN);
    assert_eq!(p.attack_bonus, base.attack_bonus + 2);
    assert_eq!(p.critical_multiplier, base.critical_multiplier + 1);
    // Ataru widens the threat by a face, Soresu narrows it.
    assert_eq!(with(&mut w, ATARU).threat_from, base.threat_from - 1);
    assert_eq!(
        with(&mut w, SORESU).threat_from,
        (base.threat_from + 1).min(20)
    );
    // Juyo: one more main-hand attack.
    assert_eq!(with(&mut w, JUYO).attacks, base.attacks + 1);
    // Niman: +1 attack.
    assert_eq!(with(&mut w, NIMAN).attack_bonus, base.attack_bonus + 1);
    // Makashi: +3 damage; its +3 attack only against a defender with a
    // saber in the right hand.
    let p = with(&mut w, MAKASHI);
    assert_eq!(p.attack_bonus, base.attack_bonus);
    assert_eq!(p.damage.min, base.damage.min + 3);
    let saber = w.create_item_on("syn_saber", creature(), 1).expect("saber");
    w.equip_item(creature(), saber, slots::RIGHT_WEAPON)
        .expect("equipped");
    assert_eq!(
        preview(&w, player(), creature()).attack_bonus,
        base.attack_bonus + 3
    );
    // A Force form changes no attack.
    assert_eq!(with(&mut w, FORCE_FOCUS).attack_bonus, base.attack_bonus);
}

#[test]
fn the_defenders_form_splits_its_defence_by_its_primary_opponent() {
    let mut w = load_k2(&base(), 12, true);
    run(&mut w, 2);
    let base = preview(&w, creature(), player()).defence;
    take_form(&mut w, ATARU);
    // Not the player's target, never attacked it: another attacker, -2.
    assert_eq!(preview(&w, creature(), player()).defence, base - 2);
    assert_eq!(w.form_combat(creature(), player()).deflection, -4);
    // The player attacks it: its current target, +3.
    let events = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]).0;
    assert!(combat_common::queued(&events, 1).is_some(), "{events:?}");
    assert_eq!(w.attempted_attack_target(player()), Some(creature()));
    assert_eq!(preview(&w, creature(), player()).defence, base + 3);
    take_form(&mut w, SORESU);
    assert_eq!(preview(&w, creature(), player()).defence, base + 2);
    assert_eq!(w.form_combat(creature(), player()).deflection, 4);
}

#[test]
fn combat_force_recovery_follows_the_form() {
    let mut w = load_k2(&base(), 12, false);
    run(&mut w, 2);
    let regen = |w: &World| w.form_combat_force_regen(player(), 1000, 100);
    assert_eq!(regen(&w), 100, "no form: the in-combat base");
    take_form(&mut w, FORCE_AFFINITY);
    assert_eq!(regen(&w), 600, "0.6 of the out-of-combat base");
    take_form(&mut w, FORCE_FOCUS);
    assert_eq!(regen(&w), 600, "the in-combat base plus 0.5");
    take_form(&mut w, NIMAN);
    assert_eq!(regen(&w), 100, "Niman needs a right-hand saber");
    let held = *w.inventory_of(creature()).first().expect("saber");
    let saber = w.transfer_item(held, player()).expect("saber");
    w.equip_item(player(), saber, slots::RIGHT_WEAPON)
        .expect("equipped");
    assert_eq!(regen(&w), 300, "0.3 of the out-of-combat base");
}

#[test]
fn master_sense_adds_no_force_points_in_either_game() {
    // An earlier reading gave it 50; the saved Exiles that hold it have none.
    for game in [GameId::K2, GameId::K1] {
        let mut w = load_with(&base(), 12, false);
        w.set_game_for_test(game);
        run(&mut w, 2);
        let max0 = max_force(&w);
        w.grant_test_feats(player(), &[109]);
        assert_eq!(max_force(&w), max0, "{game:?}");
    }
}

#[test]
fn get_bonus_force_points_answers_under_an_int_prototype() {
    let nss = String::from_utf8(crate::k2_common::nss())
        .unwrap()
        .replace(
            "void GetBonusForcePoints(object oCreature);",
            "int GetBonusForcePoints(object oCreature);",
        )
        .into_bytes();
    let reg = cotoroid_ncs::ActionRegistry::from_nss_bytes(&nss).expect("parses");
    let mut m = base();
    m.file("nwscript.nss", nss);
    m.script_for(
        &reg,
        "k2f_load",
        vec![
            d("SetBonusForcePoints", vec![pc(), E::I(-7)]),
            set(0, call("GetBonusForcePoints", vec![pc()])),
            set(1, call("GetBonusForcePoints", vec![E::Invalid])),
        ],
    );
    m.on_module_load("k2f_load");
    let mut w = load_with(&m, 12, false);
    run(&mut w, 3);
    assert_eq!(globals(&w, 2), vec![-7, 0]);
}

// ---- the forms on screen: ADR-0066, protocol v46 ------------------------------------------------

/// A `spells.2da` with 269 rows: the three powers of [`spells_2da`], then
/// filler, then the forms 258 to 268 with a label and an icon each and no
/// name (so the name falls back to the label).
fn spells_with_forms() -> Vec<u8> {
    let cols = [
        "label",
        "name",
        "forcepoints",
        "masterspell",
        "usertype",
        "iconresref",
        "range",
        "impactscript",
        "conjtime",
        "casttime",
        "catchtime",
        "goodevil",
        "hostilesetting",
        "formmask",
    ];
    let mut t = TwoDa::new(cols.map(str::to_owned).to_vec());
    for i in 0..=268 {
        let (label, icon, cost) = match i {
            0 => ("Light".to_owned(), "ip0".to_owned(), "20"),
            1 => ("Dark".to_owned(), "ip0".to_owned(), "20"),
            2 => ("Plain".to_owned(), "ip0".to_owned(), "7"),
            258..=268 => (format!("form_{i}"), format!("IF_{i}"), "0"),
            _ => (format!("filler_{i}"), "****".to_owned(), "0"),
        };
        let cells = [
            label.as_str(),
            "****",
            cost,
            "****",
            "1",
            icon.as_str(),
            "P",
            "k2f_imp",
            "170",
            "170",
            "0",
            "-",
            "0",
            "****",
        ];
        t.push_row(
            cells
                .iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().expect("2da")
}

fn forms_base() -> TestModule {
    let mut m = base();
    m.file("spells.2da", spells_with_forms());
    m
}

fn sheet_forms(w: &World) -> Option<cotoroid_protocol::FormsView> {
    match &w.query(&[cotoroid_protocol::Query::CharacterSheet { actor: player() }])[0] {
        cotoroid_protocol::QueryResult::CharacterSheet(Some(v)) => v.forms.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_sheet_lists_the_known_forms_only_in_kotor_ii_adr0066() {
    // KotOR I: never, whatever the creature knows.
    let mut w = load_with(&forms_base(), 12, false);
    w.learn_power(player(), SABER_FORM);
    assert_eq!(sheet_forms(&w), None);
    // KotOR II, no form known: none.
    let mut w = load_k2(&forms_base(), 12, false);
    assert_eq!(sheet_forms(&w), None);
    // A power that is not a form does not count.
    w.learn_power(player(), PLAIN);
    assert_eq!(sheet_forms(&w), None);
    // Two forms known: listed in row order with name, icon and usability.
    w.learn_power(player(), FORCE_FORM);
    w.learn_power(player(), SABER_FORM);
    let v = sheet_forms(&w).expect("forms");
    assert_eq!(v.current, None);
    assert!(!v.active);
    let got: Vec<_> = v
        .known
        .iter()
        .map(|f| {
            (
                f.id,
                f.name.as_str(),
                f.icon.as_str(),
                f.lightsaber,
                f.usable,
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (258, "form_258", "if_258", true, false),
            (265, "form_265", "if_265", false, true),
        ]
    );
    // Current, but no lightsaber in hand: not active.
    assert!(w.set_current_form(player(), SABER_FORM));
    let v = sheet_forms(&w).unwrap();
    assert_eq!((v.current, v.active), (Some(SABER_FORM), false));
    // The Force form is active without a weapon.
    assert!(w.set_current_form(player(), FORCE_FORM));
    let v = sheet_forms(&w).unwrap();
    assert_eq!((v.current, v.active), (Some(FORCE_FORM), true));
}

#[test]
fn a_lightsaber_in_the_right_hand_makes_its_forms_usable_and_active_adr0066() {
    let mut w = load_k2(&forms_base(), 12, true);
    w.learn_power(player(), SABER_FORM);
    assert!(w.set_current_form(player(), SABER_FORM));
    let v = sheet_forms(&w).unwrap();
    assert!(v.active);
    assert!(v.known[0].usable);
}

#[test]
fn set_form_changes_the_form_and_tells_the_frontend_adr0066() {
    use cotoroid_protocol::{CommandOutcome, FormRefusal, RejectReason};
    let mut w = load_k2(&forms_base(), 12, false);
    w.learn_power(player(), FORCE_FORM);
    w.learn_power(player(), SABER_FORM);
    let send = |w: &mut World, id, creature, form| {
        let (events, _) = w.step(&[cmd(id, CoreCommand::SetForm { creature, form })]);
        let out = combat_common::outcome(&events, id).expect("result");
        (out, events)
    };
    let changed = |events: &[CoreEvent]| -> Vec<Option<i32>> {
        events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::FormChanged { creature, form, .. } if *creature == player() => {
                    Some(*form)
                }
                _ => None,
            })
            .collect()
    };
    let (out, events) = send(&mut w, 1, player(), FORCE_FORM);
    assert_eq!(out, CommandOutcome::Accepted { action: None });
    assert_eq!(changed(&events), vec![Some(FORCE_FORM)]);
    assert_eq!(w.current_form(player()), Some(FORCE_FORM));
    // The form that is current: accepted, nothing changes, nothing is sent.
    let (out, events) = send(&mut w, 2, player(), FORCE_FORM);
    assert_eq!(out, CommandOutcome::Accepted { action: None });
    assert!(changed(&events).is_empty());
    // Another form replaces it.
    let (_, events) = send(&mut w, 3, player(), SABER_FORM);
    assert_eq!(changed(&events), vec![Some(SABER_FORM)]);
    // Refusals change nothing.
    for (form, why) in [
        (ATARU, FormRefusal::NotKnown),
        (300, FormRefusal::NotAForm),
        (0, FormRefusal::NotAForm),
    ] {
        let (out, events) = send(&mut w, 4, player(), form);
        assert_eq!(
            out,
            CommandOutcome::Rejected(RejectReason::CannotSetForm(why))
        );
        assert!(changed(&events).is_empty());
    }
    assert_eq!(w.current_form(player()), Some(SABER_FORM));
    // A creature outside the party, and one that does not exist.
    let (out, _) = send(&mut w, 5, creature(), FORCE_FORM);
    assert_eq!(out, CommandOutcome::Rejected(RejectReason::NotInParty));
    let ghost = cotoroid_protocol::EntityId::new(900, 0);
    let (out, _) = send(&mut w, 6, ghost, FORCE_FORM);
    assert_eq!(out, CommandOutcome::Rejected(RejectReason::UnknownEntity));
    // KotOR I has no forms to set.
    let mut k1 = load_with(&forms_base(), 12, false);
    k1.learn_power(player(), FORCE_FORM);
    let (out, _) = send(&mut k1, 7, player(), FORCE_FORM);
    assert_eq!(
        out,
        CommandOutcome::Rejected(RejectReason::CannotSetForm(FormRefusal::NoForms))
    );
}

#[test]
fn a_scripts_set_current_form_tells_the_frontend_too_adr0066() {
    let body = vec![
        d("GrantSpell", vec![E::I(FORCE_FORM), pc()]),
        d("SetCurrentForm", vec![pc(), E::I(FORCE_FORM)]),
        d("SetCurrentForm", vec![pc(), E::I(FORCE_FORM)]),
    ];
    let mut w = load_with(&with_load(forms_base(), body), 12, false);
    let events = run(&mut w, 3);
    let changed: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::FormChanged { creature, form, .. } => Some((*creature, *form)),
            _ => None,
        })
        .collect();
    assert_eq!(changed, vec![(player(), Some(FORCE_FORM))]);
}

// ---- Force Body, provisional shares ------------------------------------

const PERMANENT: i32 = 2;

/// Gives the player a lasting `EffectForceBody` of `level` (the effect the
/// scripts' constructor makes).
fn body_effect(w: &mut World, level: i32) -> Option<u64> {
    w.test_apply_effect(
        player(),
        cotoroid_core::EffectKind::ForceBody { level },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    )
}

/// A KotOR II world, the player with `hp` hit points and `fp` Force points.
fn body_world(hp: i32, fp: i32) -> World {
    let mut w = load_k2(&base(), 100, false);
    run(&mut w, 2);
    w.test_set_points(player(), hp, fp, 100);
    w
}

fn hp(w: &World) -> i32 {
    w.sheet(player()).expect("sheet").hit_points
}

fn split(w: &World, spell: i32) -> (i32, i32) {
    let s = w.power_cost_split(player(), spell);
    (s.force, s.vitality)
}

#[test]
fn force_body_pays_a_share_of_the_cost_in_hit_points_by_level() {
    let mut w = body_world(100, 100);
    assert_eq!(split(&w, LIGHT), (20, 0), "no effect: Force points alone");
    // 20 points: 50, 40 and 30 per cent; 7 points: 3.5, 2.8 and 2.1,
    // truncated toward zero.
    for (level, light, plain) in [
        (0, (10, 10), (4, 3)),
        (1, (12, 8), (5, 2)),
        (2, (14, 6), (5, 2)),
    ] {
        let mut w = body_world(100, 100);
        assert!(body_effect(&mut w, level).is_some());
        assert_eq!(split(&w, LIGHT), light, "level {level}");
        assert_eq!(split(&w, PLAIN), plain, "level {level}");
        // `GetSpellForcePointCost` and the evaluated cost stay whole.
        assert_eq!(w.power_for(player(), LIGHT).unwrap().cost, 20);
    }
    // A cost of 0 (or less) stays free, with or without the effect.
    body_effect(&mut w, 0);
    assert_eq!(w.force_cost_split(player(), 0), Default::default());
    assert_eq!(w.force_cost_split(player(), -4), Default::default());
    // A one-point power gives hit points nothing to pay (1 x 50% = 0).
    assert_eq!(w.force_cost_split(player(), 1).vitality, 0);
}

#[test]
fn hit_points_leave_one_and_the_rest_is_paid_in_force_points() {
    let mut w = body_world(5, 100);
    body_effect(&mut w, 0);
    // 10 wanted, 4 payable leaving 1: 16 from the Force points.
    assert_eq!(split(&w, LIGHT), (16, 4));
    w.test_set_points(player(), 1, 100, 100);
    assert_eq!(
        split(&w, LIGHT),
        (20, 0),
        "at 1 hit point nothing is payable"
    );
    w.test_set_points(player(), 0, 100, 100);
    assert_eq!(split(&w, LIGHT), (20, 0));
    // The highest level held counts, and an effect that ends gives the full
    // cost back.
    let mut w = body_world(100, 100);
    let first = body_effect(&mut w, 0).unwrap();
    assert_eq!(split(&w, LIGHT), (10, 10));
    let master = body_effect(&mut w, 2).unwrap();
    assert_eq!(split(&w, LIGHT), (14, 6), "the highest level counts");
    w.test_remove_effect(player(), master);
    assert_eq!(split(&w, LIGHT), (10, 10));
    w.test_remove_effect(player(), first);
    assert_eq!(split(&w, LIGHT), (20, 0));
}

#[test]
fn temporary_hit_points_are_neither_counted_nor_spent() {
    let mut w = body_world(6, 100);
    body_effect(&mut w, 0);
    w.test_apply_effect(
        player(),
        cotoroid_core::EffectKind::TemporaryHitPoints {
            amount: 50,
            remaining: 50,
        },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    );
    assert_eq!(hp(&w), 56, "the sheet holds the temporary points");
    // 6 ordinary points leave 5 payable.
    assert_eq!(split(&w, LIGHT), (15, 5));
    assert_eq!(w.pay_vitality(player(), 5), 5);
    assert_eq!(hp(&w), 51);
    assert_eq!(w.effects_of(player()).len(), 2);
    assert_eq!(
        w.derived(player()).unwrap().temporary_hit_points,
        50,
        "the temporary points are all there"
    );
}

#[test]
fn the_check_the_refusal_and_the_payment_agree() {
    // 10 Force points: not enough for 20, enough for the 10 left by Force
    // Body of level 0.
    let mut w = body_world(100, 10);
    assert!(!w.can_afford(player(), LIGHT));
    assert_eq!(
        w.validate_cast_power(player(), LIGHT, player()),
        Err(cotoroid_protocol::RejectReason::CannotCast(
            cotoroid_protocol::CastRefusal::NotEnoughForcePoints {
                needed: 20,
                had: 10
            }
        ))
    );
    body_effect(&mut w, 0);
    assert!(w.can_afford(player(), LIGHT));
    assert_eq!(w.validate_cast_power(player(), LIGHT, player()), Ok(()));
    // The power list the HUD reads says the same.
    let view = w
        .power_views(player())
        .into_iter()
        .find(|p| p.spell == LIGHT)
        .expect("known");
    assert_eq!((view.cost, view.vitality, view.affordable), (10, 10, true));
    let plain = w
        .power_views(player())
        .into_iter()
        .find(|p| p.spell == PLAIN)
        .expect("known");
    assert_eq!((plain.cost, plain.vitality), (4, 3));
    // Cast: the Force points and the hit points each pay their part, and
    // nothing of it is damage.
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::CastPower {
            actor: player(),
            power: LIGHT,
            target: player(),
            queue: QueueMode::Replace,
        },
    )]);
    assert!(queued(&events, 1).is_some(), "{:?}", outcome(&events, 1));
    let mut all = events;
    all.extend(run(&mut w, 120));
    // (Force points regenerate over the 120 ticks: the spend is read from the stats.)
    assert_eq!(hp(&w), 90);
    assert!(
        !all.iter().any(|e| matches!(
            e,
            CoreEvent::Damaged { .. } | CoreEvent::Died { .. } | CoreEvent::CastFailed { .. }
        )),
        "{all:?}"
    );
    let started: Vec<i32> = all
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { cost, .. } => Some(*cost),
            _ => None,
        })
        .collect();
    assert_eq!(started, vec![20], "the cast reports the evaluated cost");
    assert_eq!(w.power_stats().points_spent, 10);
    assert_eq!(w.power_stats().vitality_spent, 10);
    // Neither of the two is enough now: the Force points.
    assert!(!w.can_afford(player(), LIGHT));
}

#[test]
fn a_cast_is_refused_when_even_the_share_is_not_enough() {
    // 5 hit points leave 4 to pay: 16 Force points are asked, 15 held.
    let mut w = body_world(5, 15);
    body_effect(&mut w, 0);
    assert!(!w.can_afford(player(), LIGHT));
    assert_eq!(
        w.validate_cast_power(player(), LIGHT, player()),
        Err(cotoroid_protocol::RejectReason::CannotCast(
            cotoroid_protocol::CastRefusal::NotEnoughForcePoints {
                needed: 16,
                had: 15
            }
        ))
    );
    let power = w
        .power_views(player())
        .into_iter()
        .find(|p| p.spell == LIGHT)
        .expect("known");
    assert!(!power.affordable);
    assert_eq!((power.cost, power.vitality), (16, 4));
}

#[test]
fn a_cast_that_loses_hit_points_before_its_payment_is_paid_by_what_is_left() {
    // Paid as conjuration completes (the check and the payment read the
    // split then): the hit points went down meanwhile, so the Force points
    // pay more of it.
    let mut w = body_world(100, 100);
    body_effect(&mut w, 0);
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::CastPower {
            actor: player(),
            power: LIGHT,
            target: player(),
            queue: QueueMode::Replace,
        },
    )]);
    assert!(queued(&events, 1).is_some());
    w.test_set_points(player(), 3, 100, 100);
    run(&mut w, 120);
    assert_eq!(hp(&w), 1, "left at 1");
    assert_eq!(
        (w.power_stats().points_spent, w.power_stats().vitality_spent),
        (18, 2),
        "20 less the 2 that hit points could pay"
    );
}

#[test]
fn a_scripts_force_body_pays_and_the_script_sees_the_whole_cost() {
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![
                E::I(PERMANENT),
                call("EffectForceBody", vec![E::I(1)]),
                pc(),
                E::F(0.0),
            ],
        ),
        cast_self(LIGHT),
    ];
    let mut w = load_k2(&with_load(base(), body), 100, false);
    w.test_set_points(player(), 100, 100, 100);
    let events = run(&mut w, 150);
    assert_eq!(num(&w, "n5"), Some(20), "GetSpellForcePointCost is whole");
    assert_eq!(hp(&w), 92, "40 per cent of 20");
    assert_eq!(
        (w.power_stats().points_spent, w.power_stats().vitality_spent),
        (12, 8)
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::Damaged { .. } | CoreEvent::CastFailed { .. })),
        "{events:?}"
    );
    assert_eq!(
        w.effects_of(player())[0].kind.tag(),
        cotoroid_protocol::EffectKind::ForceBody
    );
    assert_eq!(w.effects_of(player())[0].kind.values(), vec![1]);
    assert_eq!(
        w.effects_of(player())[0].kind.type_constant(),
        "EFFECT_TYPE_INVALIDEFFECT"
    );
}

#[test]
fn a_level_outside_the_table_or_an_instant_force_body_is_refused_and_counted() {
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![
                E::I(PERMANENT),
                call("EffectForceBody", vec![E::I(3)]),
                pc(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(PERMANENT),
                call("EffectForceBody", vec![E::I(-1)]),
                pc(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectForceBody", vec![E::I(0)]),
                pc(),
                E::F(0.0),
            ],
        ),
    ];
    let mut w = load_k2(&with_load(base(), body), 100, false);
    run(&mut w, 3);
    assert!(w.effects_of(player()).is_empty());
    let counted = &w.effect_stats().not_applied;
    assert_eq!(counted.get("EffectForceBody:level_out_of_range"), Some(&2));
    assert_eq!(counted.get("EffectForceBody:lasting_as_instant"), Some(&1));
    assert_eq!(split(&w, LIGHT), (20, 0));
    // Direct, too: no panic, nothing kept.
    assert!(body_effect(&mut w, 7).is_none());
    assert!(body_effect(&mut w, i32::MIN).is_none());
}

#[test]
fn force_body_survives_a_save_and_a_restore() {
    let body = vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(PERMANENT),
            call("EffectForceBody", vec![E::I(2)]),
            pc(),
            E::F(0.0),
        ],
    )];
    let m = with_load(base(), body);
    let mut w = load_k2(&m, 100, false);
    w.test_set_points(player(), 100, 100, 100);
    run(&mut w, 3);
    assert_eq!(split(&w, LIGHT), (14, 6));
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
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
    restored.set_game_for_test(GameId::K2);
    assert_eq!(restored.force_body_level(player()), Some(2));
    assert_eq!(split(&restored, LIGHT), (14, 6));
    assert_eq!(
        restored.effects_of(player())[0].kind,
        cotoroid_core::EffectKind::ForceBody { level: 2 }
    );
}

#[test]
fn a_kotor_one_world_without_the_effect_pays_in_force_points_alone() {
    let mut w = load_with(&base(), 100, false);
    run(&mut w, 2);
    assert_eq!(split(&w, LIGHT), (20, 0));
    let view = w
        .power_views(player())
        .into_iter()
        .find(|p| p.spell == LIGHT)
        .expect("known");
    assert_eq!((view.cost, view.vitality), (20, 0));
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("vitality"), "left out at 0: {json}");
    assert_eq!(w.power_stats().vitality_spent, 0);
}

// ---- bonus Force point notices ------------------------------------------

fn bonus_events(events: &[CoreEvent]) -> Vec<(cotoroid_protocol::EntityId, i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::BonusForcePointsChanged {
                creature,
                bonus,
                change,
                ..
            } => Some((*creature, *bonus, *change)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_players_bonus_points_tell_gained_and_lost() {
    let body = vec![
        d("SetBonusForcePoints", vec![pc(), E::I(10)]),
        // The same value again: no change, nothing.
        d("SetBonusForcePoints", vec![pc(), E::I(10)]),
        d("AddBonusForcePoints", vec![pc(), E::I(5)]),
        d("AddBonusForcePoints", vec![pc(), E::I(-20)]),
        // Zero: the original says "gained", Cotoroid says nothing.
        d("AddBonusForcePoints", vec![pc(), E::I(0)]),
        d("SetBonusForcePoints", vec![pc(), E::I(0)]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    let events = run(&mut w, 3);
    assert_eq!(
        bonus_events(&events),
        vec![
            (player(), 10, 10),
            (player(), 15, 5),
            (player(), -5, -20),
            (player(), 0, 5)
        ]
    );
}

#[test]
fn another_creatures_bonus_points_tell_nothing() {
    let hostile = tag("SYN_CREATURE");
    let body = vec![
        d("SetBonusForcePoints", vec![hostile.clone(), E::I(10)]),
        d("AddBonusForcePoints", vec![hostile, E::I(4)]),
    ];
    let mut w = load_with(&with_load(base(), body), 12, false);
    let events = run(&mut w, 3);
    assert_eq!(w.bonus_force_points(creature()), 14, "the pool is kept");
    assert!(bonus_events(&events).is_empty(), "{events:?}");
}
