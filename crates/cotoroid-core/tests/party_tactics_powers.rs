// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056, phase 2: the party tactician values hostile powers, grenades
//! and item powers by what their impact scripts do, and uses them where they
//! pay.
//!
//! The companion `SYN_M` joins the party at load and sees the hostile
//! `SYN_H` (factions 2 and 1 of the synthetic `repute.2da`). Its perception
//! hook either attacks (`ActionAttack`) or asks for its best talent of the
//! attack-power category and uses it, attacking when there is none. The
//! synthetic `spells.2da` below has a stun with a Will save, a droid-only
//! power, a grenade's blast, a heal, a heavy bolt and a spark; each power's
//! meaning is only in its synthetic impact script, never in the code under
//! test (no row is named there). Synthetic content only.

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::probe::ProbeAim;
use cotoroid_core::ai::tactics::{
    LandOdds, MAX_PROBE_RUNS_PER_TICK, TalentUse, foe_round_damage, heal_reserve, heals,
    hostile_talents, land_chance, margin_over, mode_score, talent_instead, talent_value, will_odds,
};
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, ItemProp, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EffectDuration, EntityId, ItemId, PartyTactics,
};
use cotoroid_save::native::NativeSave;

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use perception_common::{add_creature, by_tag, set_creature};
use scripts_common::{E, St, TestModule, call, d};

// ---- the synthetic powers -------------------------------------------------------

/// Row 0: a stun (Will save against the caster's DC, held 12 s).
const STUN: i32 = 0;
/// Row 1: 20 damage to a droid, nothing to anything else.
const DROID: i32 = 1;
/// Row 2: a grenade's blast: 15 damage to every creature in a sphere around
/// the target (blank category, as the profile's grenades).
const BLAST: i32 = 2;
/// Row 3: heals its target 10 hit points (not hostile).
const HEAL: i32 = 3;
/// Row 4: 40 damage to the target, 10 Force points.
const BOLT: i32 = 4;
/// Row 5: 1 damage to the target, 1 Force point.
const SPARK: i32 = 5;
/// The attack-power category the companion's hook asks for.
const POWER_CATEGORY: i32 = 0x1101;
/// The synthetic activation property (`ITEM_PROPERTY_ACTIVATE_ITEM`).
const ACTIVATE: i32 = 10;
/// A base item without equipment slots (a consumable).
const CONSUMABLE: i32 = 3;
/// `RACIAL_TYPE_DROID` (the declarations' fallback).
const RACE_DROID: u8 = 5;

fn spells_2da() -> Vec<u8> {
    let row = |label: &'static str,
               points: &'static str,
               category: &'static str,
               range: &'static str,
               impact: &'static str,
               hostile: &'static str| {
        [
            label, "50", points, "****", "1", "ip0", category, "3", range, impact, "170", "1330",
            "0", "hand", hostile, "0x00",
        ]
    };
    let rows = [
        row("Stun", "2", "0x1101", "M", "syn_stun", "1"),
        row("Droid", "2", "0x1101", "M", "syn_droid", "1"),
        row("Blast", "0", "****", "L", "syn_blast", "1"),
        row("Heal", "5", "0x1408", "P", "syn_heal", "0"),
        row("Bolt", "10", "0x1101", "M", "syn_bolt", "1"),
        row("Spark", "1", "0x1101", "M", "syn_spark", "1"),
    ];
    let refs: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "category",
            "maxcr",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "conjanim",
            "hostilesetting",
            "exclusion",
        ],
        &refs,
    )
    .to_binary()
    .expect("2da")
}

fn target() -> E {
    call("GetSpellTargetObject", vec![])
}

fn apply(duration: i32, effect: E, on: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, on, E::F(seconds)],
    )
}

fn damage(n: i32) -> E {
    call("EffectDamage", vec![E::I(n)])
}

/// A sphere search of `radius` metres around the spell's target location:
/// `first` or next.
fn shape(first: bool, radius: f32) -> E {
    call(
        if first {
            "GetFirstObjectInShape"
        } else {
            "GetNextObjectInShape"
        },
        vec![
            E::I(4),
            E::F(radius),
            call("GetSpellTargetLocation", vec![]),
            E::I(0),
            E::I(1),
            E::V(0.0, 0.0, 0.0),
        ],
    )
}

/// What the companion's perception hook does with the enemy it sees.
#[derive(Clone, Copy)]
enum Hook {
    /// `ActionAttack(enemy)`.
    Plain,
    /// `t = GetCreatureTalentBest(POWER_CATEGORY, ...)`; if valid,
    /// `ActionUseTalentOnObject(t, enemy)`, else `ActionAttack(enemy)`.
    Query,
}

/// The module: the companion `SYN_M` at (1.5, 1.5) and the hostile `SYN_H`
/// at (1.5, 3.5), 500 hit points each; the blast reaches `blast` metres
/// around its target (the companion stands 2 m from the hostile, the player
/// about 3.2 m).
fn module(hook: Hook, blast: f32) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("spells.2da", spells_2da());
    m.file("syn_mc.mdl", combat_model());
    add_creature(&mut m, "syn_m", "SYN_M", (1.5, 1.5, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, Some(3));
    for t in ["syn_m", "syn_h"] {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(500));
        }
    }
    m.script(
        "syn_stun",
        vec![St::If(
            E::EqI(
                Box::new(call(
                    "WillSave",
                    vec![
                        target(),
                        call("GetSpellSaveDC", vec![]),
                        E::I(0),
                        E::SelfObj,
                    ],
                )),
                Box::new(E::I(0)),
            ),
            vec![apply(1, call("EffectStunned", vec![]), target(), 12.0)],
            vec![],
        )],
    );
    m.script(
        "syn_droid",
        vec![St::If(
            E::EqI(
                Box::new(call("GetRacialType", vec![target()])),
                Box::new(E::I(i32::from(RACE_DROID))),
            ),
            vec![apply(0, damage(20), target(), 0.0)],
            vec![],
        )],
    );
    m.script(
        "syn_blast",
        vec![
            St::Local(shape(true, blast)),
            apply(0, damage(15), E::Var(0), 0.0),
            St::Local(shape(false, blast)),
            apply(0, damage(15), E::Var(1), 0.0),
            St::Local(shape(false, blast)),
            apply(0, damage(15), E::Var(2), 0.0),
            St::Local(shape(false, blast)),
            apply(0, damage(15), E::Var(3), 0.0),
        ],
    );
    m.script(
        "syn_heal",
        vec![apply(0, call("EffectHeal", vec![E::I(10)]), target(), 0.0)],
    );
    m.script("syn_bolt", vec![apply(0, damage(40), target(), 0.0)]);
    m.script("syn_spark", vec![apply(0, damage(1), target(), 0.0)]);

    let perceived = || call("GetLastPerceived", vec![]);
    let enemy = |act: Vec<St>| {
        St::If(
            call("GetLastPerceptionSeen", vec![]),
            vec![St::If(
                call("GetIsEnemy", vec![perceived(), E::SelfObj]),
                act,
                vec![],
            )],
            vec![],
        )
    };
    let attack = || d("ActionAttack", vec![perceived(), E::I(0)]);
    let body = match hook {
        Hook::Plain => vec![enemy(vec![attack()])],
        Hook::Query => vec![
            St::Local(call(
                "GetCreatureTalentBest",
                vec![
                    E::I(POWER_CATEGORY),
                    E::I(20),
                    E::SelfObj,
                    E::I(0),
                    E::I(-1),
                    E::I(-1),
                ],
            )),
            enemy(vec![St::If(
                call("GetIsTalentValid", vec![E::Var(0)]),
                vec![d("ActionUseTalentOnObject", vec![E::Var(0), perceived()])],
                vec![attack()],
            )]),
        ],
    };
    m.script("syn_pt_notice", body);
    m.hook("syn_m.utc", "ScriptOnNotice", "syn_pt_notice");
    m.script(
        "syn_pt_join",
        vec![d(
            "AddPartyMember",
            vec![E::I(2), perception_common::obj("SYN_M")],
        )],
    );
    m.on_module_load("syn_pt_join");
    m
}

fn load(m: &TestModule, seed: u64) -> World {
    let mut world = m
        .load_seeded(
            ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
            seed,
        )
        .world;
    perception_common::engage_hostiles(&mut world);
    world
}

fn set(world: &mut World, tactics: PartyTactics) {
    let (events, _) = world.step(&[cmd(900, CoreCommand::SetPartyTactics { tactics })]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
}

/// A world of `hook` in which the companion knows `powers` and has `force`
/// Force points, the hostile is a droid when `droid`; the companion and the
/// hostile. The setting is `tactics` (one tick stepped).
fn setup(
    hook: Hook,
    blast: f32,
    powers: &[i32],
    force: i32,
    droid: bool,
    tactics: PartyTactics,
    seed: u64,
) -> (World, EntityId, EntityId) {
    let mut m = module(hook, blast);
    if droid {
        set_creature(&mut m, "syn_h", "Race", Value::Byte(RACE_DROID));
    }
    let mut world = load(&m, seed);
    let (c, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
    for p in powers {
        world.learn_power(c, *p);
    }
    world.test_set_points(c, 500, force, force.max(1));
    set(&mut world, tactics);
    (world, c, h)
}

fn force(t: i32) -> TalentUse {
    TalentUse {
        spell: t,
        item: None,
        special: false,
    }
}

/// A grenade (one unit) whose activation power is [`BLAST`] in `owner`'s
/// pack.
fn grenade(world: &mut World, owner: EntityId) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_NADE".into(),
            base_item: CONSUMABLE,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: false,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: BLAST,
                uses_per_day: None,
                upgrade: None,
                ..Default::default()
            }],
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(owner),
        })
        .expect("the companion holds items")
}

/// Raises `id`'s saves by `amount` (every save, every type).
fn tough_will(world: &mut World, id: EntityId, amount: i32) {
    world.test_apply_effect(
        id,
        EffectKind::SaveIncrease {
            save: 0,
            amount,
            save_type: 0,
        },
        EffectDuration::Permanent,
        0,
        None,
    );
}

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// The powers `caster` started casting, in order.
fn casts(events: &[CoreEvent], caster: EntityId) -> Vec<i32> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                caster: c, spell, ..
            } if *c == caster => Some(*spell),
            _ => None,
        })
        .collect()
}

/// How many attacks `attacker` resolved.
fn attacks(events: &[CoreEvent], attacker: EntityId) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::AttackResolved { attacker: a, .. } if *a == attacker))
        .count()
}

// ---- chance to land ---------------------------------------------------------------

#[test]
fn the_odds_are_whole_numbers_adr0056() {
    let odds = |save_fail_faces, removed_percent| LandOdds {
        save_fail_faces,
        removed_percent,
    };
    assert_eq!(odds(20, 0).permille(), 1000);
    assert_eq!(odds(9, 0).permille(), 450);
    assert_eq!(odds(10, 50).permille(), 250);
    assert_eq!(odds(0, 0).permille(), 0);
    assert_eq!(odds(25, 120).permille(), 0, "clamped");
    // The margin: a quarter more, at least one hit point.
    assert_eq!(margin_over(10_000), 12_500);
    assert_eq!(margin_over(2_000), 3_000);
    assert_eq!(margin_over(-500), 500);
}

#[test]
fn the_chance_to_land_follows_the_save_the_script_asks_adr0056() {
    let (mut world, c, h) = setup(
        Hook::Plain,
        1.0,
        &[STUN, DROID],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    let plain = will_odds(&world, c, h, STUN);
    assert_eq!(plain.removed_percent, 0);
    let chance = land_chance(&world, c, h, STUN);
    assert_eq!(chance, i64::from(plain.save_fail_faces) * 50, "a Will save");
    assert!(chance > 0, "the stun can land: {plain:?}");
    // A droid-only power does nothing to an organic target.
    assert_eq!(land_chance(&world, c, h, DROID), 0);
    // A Will the DC cannot reach: no chance.
    tough_will(&mut world, h, 60);
    assert_eq!(will_odds(&world, c, h, STUN).save_fail_faces, 0);
    assert_eq!(land_chance(&world, c, h, STUN), 0);
    // On a droid the droid power always lands (no save).
    let (world, c, h) = setup(Hook::Plain, 1.0, &[DROID], 50, true, PartyTactics::Smart, 0);
    assert_eq!(land_chance(&world, c, h, DROID), 1000);
}

// ---- values ---------------------------------------------------------------------

#[test]
fn a_damage_power_is_worth_the_damage_it_deals_adr0056() {
    let (world, c, h) = setup(
        Hook::Plain,
        1.0,
        &[BOLT, SPARK],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    assert_eq!(talent_value(&world, c, force(BOLT), h), Some(40_000));
    assert_eq!(talent_value(&world, c, force(SPARK), h), Some(1_000));
    // Pure: asking changed nothing.
    assert_eq!(world.sheet(h).unwrap().hit_points, 500);
    assert_eq!(world.sheet(c).unwrap().force_points, 50);
    // The probe saw the script's work.
    let probe = world
        .probe_talent(
            c,
            BOLT,
            ProbeAim {
                target: h,
                hurt: false,
                canonical: false,
            },
        )
        .expect("a script to ask");
    assert_eq!(probe.failed.get(&h).map(|t| t.lost), Some(40));
    assert!(probe.saves.is_empty());
    assert!(probe.area.is_none());
    let (_, runs) = world.probe_talent_runs(
        c,
        BOLT,
        ProbeAim {
            target: h,
            hurt: false,
            canonical: true,
        },
    );
    assert_eq!(runs, 1, "no save asked: one copy");
}

#[test]
fn a_droid_power_is_used_on_a_droid_and_not_on_an_organic_adr0056() {
    let (world, c, h) = setup(
        Hook::Plain,
        1.0,
        &[DROID],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    assert_eq!(talent_value(&world, c, force(DROID), h), None);
    let (world, c, h) = setup(Hook::Plain, 1.0, &[DROID], 50, true, PartyTactics::Smart, 0);
    assert_eq!(talent_value(&world, c, force(DROID), h), Some(20_000));

    // In a fight: the script's attack becomes the droid power on a droid
    // only.
    for droid in [false, true] {
        let (mut world, c, _) = setup(
            Hook::Plain,
            1.0,
            &[DROID],
            50,
            droid,
            PartyTactics::Smart,
            0,
        );
        let events = run(&mut world, 600);
        let cast = casts(&events, c);
        if droid {
            assert_eq!(cast.first(), Some(&DROID), "used on the droid");
            assert!(world.ai_stats().tactics_attacks_replaced >= 1);
        } else {
            assert!(cast.is_empty(), "never on an organic: {cast:?}");
            assert_eq!(world.ai_stats().tactics_attacks_replaced, 0);
            assert!(attacks(&events, c) > 0, "it attacks instead");
        }
    }
}

/// Makes the hostile `h` worth holding: a Will the companion's DC beats on
/// every face and an attack that hits on every face.
fn dangerous(world: &mut World, h: EntityId) {
    world.test_apply_effect(
        h,
        EffectKind::SaveDecrease {
            save: 0,
            amount: 30,
            save_type: 0,
        },
        EffectDuration::Permanent,
        0,
        None,
    );
    world.test_apply_effect(
        h,
        EffectKind::AttackIncrease {
            amount: 30,
            modifier_type: 0,
        },
        EffectDuration::Permanent,
        0,
        None,
    );
}

#[test]
fn a_stun_is_cast_where_it_lands_and_not_where_the_will_resists_adr0056() {
    let (mut world, c, h) = setup(Hook::Plain, 1.0, &[STUN], 50, false, PartyTactics::Smart, 0);
    dangerous(&mut world, h);
    let fail = i64::from(will_odds(&world, c, h, STUN).save_fail_faces) * 50;
    assert_eq!(fail, 1000, "the Will fails on every face");
    // Held 12 s: four rounds at most, the hostile's round of damage each.
    let expected = foe_round_damage(&world, h, c) * 4;
    assert_eq!(talent_value(&world, c, force(STUN), h), Some(expected));
    let attack = mode_score(&world, c, h, None);
    assert!(
        expected > margin_over(attack),
        "the stun pays: {expected} against an attack of {attack}"
    );
    assert_eq!(
        talent_instead(&mut world, c, h, None),
        Some((force(STUN), h))
    );
    // A Will the DC cannot reach: the stun is wasted.
    tough_will(&mut world, h, 90);
    assert_eq!(land_chance(&world, c, h, STUN), 0);
    assert_eq!(talent_value(&world, c, force(STUN), h), None);
    assert_eq!(talent_instead(&mut world, c, h, None), None);

    // In a fight.
    let (mut world, c, h) = setup(Hook::Plain, 1.0, &[STUN], 50, false, PartyTactics::Smart, 0);
    dangerous(&mut world, h);
    let events = run(&mut world, 300);
    assert_eq!(casts(&events, c).first(), Some(&STUN));
    let (mut world, c, h) = setup(Hook::Plain, 1.0, &[STUN], 50, false, PartyTactics::Smart, 0);
    dangerous(&mut world, h);
    tough_will(&mut world, h, 90);
    let events = run(&mut world, 300);
    assert!(casts(&events, c).is_empty());
    assert!(attacks(&events, c) > 0);
}

#[test]
fn a_held_foe_is_not_held_again_adr0056() {
    let (mut world, c, h) = setup(Hook::Plain, 1.0, &[STUN], 50, false, PartyTactics::Smart, 0);
    assert!(talent_value(&world, c, force(STUN), h).is_some());
    world.test_apply_effect(
        h,
        EffectKind::State(cotoroid_core::effects::kind::StateKind::Paralyze),
        EffectDuration::Permanent,
        0,
        None,
    );
    assert_eq!(
        talent_value(&world, c, force(STUN), h),
        None,
        "already held"
    );
}

#[test]
fn an_area_power_is_used_only_when_the_blast_spares_the_party_adr0056() {
    // (Decision 12: grenades are the player's, so the area talent here is
    // the companion's own power; the party's grenade of the same row is
    // never offered and stays in the pack.)
    // A 0.3 m blast around the hostile reaches nobody else, even with the
    // 1 m friendly-fire margin (decision 11.8) once it has closed to melee
    // range (1.42 m).
    let (mut world, c, h) = setup(Hook::Plain, 0.3, &[BLAST], 0, false, PartyTactics::Smart, 0);
    let item = grenade(&mut world, c);
    let nade = TalentUse {
        spell: BLAST,
        item: None,
        special: false,
    };
    assert_eq!(hostile_talents(&world, c), vec![nade], "no grenade offered");
    assert_eq!(talent_value(&world, c, nade, h), Some(15_000));
    let events = run(&mut world, 300);
    assert_eq!(casts(&events, c).first(), Some(&BLAST), "cast");
    assert!(world.item(item).is_some(), "the grenade is kept");
    assert!(
        world.sheet(h).unwrap().hit_points <= 500 - 15,
        "it hit the hostile"
    );

    // A 2.5 m blast reaches the companion too: never cast.
    let (mut world, c, h) = setup(Hook::Plain, 2.5, &[BLAST], 0, false, PartyTactics::Smart, 0);
    let nade = TalentUse {
        spell: BLAST,
        item: None,
        special: false,
    };
    assert_eq!(talent_value(&world, c, nade, h), None);
    let events = run(&mut world, 300);
    assert!(casts(&events, c).is_empty());
    assert_eq!(world.ai_stats().tactics_attacks_replaced, 0);
}

#[test]
fn a_healer_keeps_force_points_for_one_heal_adr0056() {
    let (world, c, _) = setup(
        Hook::Plain,
        1.0,
        &[HEAL, BOLT],
        12,
        false,
        PartyTactics::Smart,
        0,
    );
    assert!(heals(&world, c, HEAL), "the heal is told by its script");
    assert!(!heals(&world, c, BOLT));
    assert_eq!(heal_reserve(&world, c), 5);
    // 12 - 10 leaves 2, under the heal's 5: refused.
    let h = by_tag(&world, "SYN_H");
    assert_eq!(talent_value(&world, c, force(BOLT), h), None);
    // With 20 points it leaves 10: allowed.
    let (world, c, h) = setup(
        Hook::Plain,
        1.0,
        &[HEAL, BOLT],
        20,
        false,
        PartyTactics::Smart,
        0,
    );
    assert_eq!(talent_value(&world, c, force(BOLT), h), Some(40_000));
    // A member who knows no heal keeps nothing.
    let (world, c, h) = setup(Hook::Plain, 1.0, &[BOLT], 12, false, PartyTactics::Smart, 0);
    assert_eq!(heal_reserve(&world, c), 0);
    assert_eq!(talent_value(&world, c, force(BOLT), h), Some(40_000));
    // Without the points at all: refused.
    let (world, c, h) = setup(Hook::Plain, 1.0, &[BOLT], 9, false, PartyTactics::Smart, 0);
    assert_eq!(talent_value(&world, c, force(BOLT), h), None);
}

#[test]
fn an_attack_is_replaced_only_by_a_talent_worth_the_margin_adr0056() {
    let (mut world, c, h) = setup(
        Hook::Plain,
        1.0,
        &[SPARK],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    let attack = mode_score(&world, c, h, None);
    assert!(
        attack > 1_000,
        "the attack is worth more than a spark: {attack}"
    );
    assert_eq!(talent_instead(&mut world, c, h, None), None);
    let events = run(&mut world, 300);
    assert!(casts(&events, c).is_empty(), "the spark is not worth it");
    let (mut world, c, h) = setup(
        Hook::Plain,
        1.0,
        &[SPARK, BOLT],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    assert_eq!(
        talent_instead(&mut world, c, h, None),
        Some((force(BOLT), h))
    );
}

// ---- the talent searches --------------------------------------------------------

#[test]
fn a_search_answers_invalid_when_every_talent_is_wasted_adr0056() {
    // Smart: the droid power is wasted on an organic, the search answers
    // invalid and the script's next branch attacks.
    let (mut world, c, _) = setup(
        Hook::Query,
        1.0,
        &[DROID],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    let events = run(&mut world, 300);
    assert!(casts(&events, c).is_empty());
    assert!(attacks(&events, c) > 0, "the script attacked instead");
    assert!(world.ai_stats().tactics_talents_refused >= 1);
    // Classic: the search hands the script the power, which it casts.
    let (mut world, c, _) = setup(
        Hook::Query,
        1.0,
        &[DROID],
        50,
        false,
        PartyTactics::Classic,
        0,
    );
    let events = run(&mut world, 300);
    assert_eq!(casts(&events, c).first(), Some(&DROID));
    let stats = world.ai_stats();
    assert_eq!(
        (stats.tactics_talents_refused, stats.tactics_talents_chosen),
        (0, 0)
    );
}

#[test]
fn a_search_answers_the_best_valued_talent_adr0056() {
    // The bolt comes first in neither list order nor maxcr; Smart picks it
    // by value.
    let (mut world, c, _) = setup(
        Hook::Query,
        1.0,
        &[SPARK, BOLT, DROID],
        50,
        false,
        PartyTactics::Smart,
        0,
    );
    let events = run(&mut world, 300);
    assert_eq!(casts(&events, c).first(), Some(&BOLT));
    assert!(world.ai_stats().tactics_talents_chosen >= 1);
}

// ---- Classic, determinism and saves ---------------------------------------------

#[test]
fn classic_is_the_fight_of_a_world_never_given_the_setting_adr0056() {
    let fight = |given: bool| {
        let m = module(Hook::Query, 1.0);
        let mut world = load(&m, 3);
        let c = by_tag(&world, "SYN_M");
        for p in [SPARK, BOLT, DROID, STUN] {
            world.learn_power(c, p);
        }
        world.test_set_points(c, 500, 50, 50);
        let first = if given {
            CoreCommand::SetPartyTactics {
                tactics: PartyTactics::Classic,
            }
        } else {
            CoreCommand::Wait
        };
        let mut events = world.step(&[cmd(900, first)]).0;
        events.extend(run(&mut world, 900));
        let events: Vec<CoreEvent> = events
            .into_iter()
            .filter(|e| !matches!(e, CoreEvent::CommandResult { .. }))
            .collect();
        (events, world.snapshot(), world.ai_stats().clone())
    };
    let (a, sa, xa) = fight(false);
    let (b, sb, xb) = fight(true);
    assert_eq!(a, b);
    assert_eq!(sa, sb);
    assert_eq!(xa, xb);
    assert_eq!(xa.tactics_talent_values, 0, "Classic values nothing");
}

#[test]
fn the_same_seed_gives_the_same_smart_fight_with_powers_adr0056() {
    let fight = |seed: u64| {
        let (mut world, c, _) = setup(
            Hook::Query,
            1.0,
            &[SPARK, BOLT, STUN],
            60,
            false,
            PartyTactics::Smart,
            seed,
        );
        grenade(&mut world, c);
        let events = run(&mut world, 900);
        (events, world.ai_stats().clone(), world.snapshot())
    };
    let (e1, s1, n1) = fight(5);
    let (e2, s2, n2) = fight(5);
    assert!(s1.tactics_talent_values > 0, "the tactician valued talents");
    assert_eq!(e1, e2);
    assert_eq!(s1, s2);
    assert_eq!(n1, n2);
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn bytes_of(world: &World) -> Vec<u8> {
    save_world(world, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restored(m: &TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}

#[test]
fn a_smart_fight_with_powers_survives_a_save_and_restore_adr0056() {
    let m = module(Hook::Query, 1.0);
    let mut world = load(&m, 2);
    let c = by_tag(&world, "SYN_M");
    for p in [SPARK, BOLT, STUN] {
        world.learn_power(c, p);
    }
    world.test_set_points(c, 500, 60, 60);
    set(&mut world, PartyTactics::Smart);
    run(&mut world, 200);
    assert!(world.ai_stats().tactics_talent_values > 0);
    let bytes = bytes_of(&world);
    let mut back = restored(&m, &bytes);
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&bytes),
        "byte for byte"
    );
    let ahead = run(&mut world, 600);
    let again = run(&mut back, 600);
    assert_eq!(ahead, again, "the restored fight goes on the same");
    assert_eq!(world.snapshot(), back.snapshot());
}

#[test]
fn the_tactician_copies_the_world_a_bounded_number_of_times_adr0056() {
    // Five hostile talents and a heal; a long fight.
    let (mut world, c, _) = setup(
        Hook::Query,
        1.0,
        &[SPARK, BOLT, STUN, DROID, HEAL],
        200,
        false,
        PartyTactics::Smart,
        1,
    );
    grenade(&mut world, c);
    let mut last = 0;
    for _ in 0..1800 {
        world.step(&[]);
        let runs = world.ai_stats().tactics_probe_runs;
        assert!(
            runs - last <= u64::from(MAX_PROBE_RUNS_PER_TICK),
            "{} copies in one tick",
            runs - last
        );
        last = runs;
    }
    let stats = world.ai_stats();
    assert!(stats.tactics_talent_values > 0, "the tactician decided");
    // Profiles are kept: one or two runs per talent and target class (one
    // class here) and one per heal check, however long the fight.
    assert!(last <= 2 * 6, "{last} copies over the fight");
    assert!(
        stats.tactics_talent_values > last,
        "values reuse profiles: {} values, {last} copies",
        stats.tactics_talent_values
    );
}
