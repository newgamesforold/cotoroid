// SPDX-License-Identifier: GPL-3.0-or-later

//! Feats, the effects with a rule, and the Force resistance
//! roll (ADR-0026 amendment 6, ADR-0028 amendment, `specs/effects.md`
//! section 12). Synthetic module and tables; every
//! script is compiled by `Ncs::assemble`. No game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::{EffectKind, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreEvent, EffectDuration, EffectEnd, EffectKind as Tag, ModifierSource, QueueMode,
};

use combat_common::*;
use scripts_common::{E, St, TestModule, call, d, s, tag};

const INSTANT: i32 = 0;
const PERMANENT: i32 = 2;
const UNIVERSAL: i32 = 8;

fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m
}

fn with_load(mut m: TestModule, body: Vec<St>) -> TestModule {
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

fn creature_obj() -> E {
    tag("SYN_CREATURE")
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn apply(duration: i32, effect: E, target: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, target, E::F(seconds)],
    )
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn eff(name: &'static str, args: Vec<i32>) -> E {
    call(name, args.into_iter().map(E::I).collect())
}

fn feat_entry(n: u16) -> Struct {
    let mut s = Struct::new(0);
    s.push("Feat", Value::Word(n));
    s
}

fn kinds(world: &World, id: cotoroid_protocol::EntityId) -> Vec<Tag> {
    world.effects_of(id).iter().map(|e| e.kind.tag()).collect()
}

fn give(world: &mut World, id: cotoroid_protocol::EntityId, kind: EffectKind) -> Option<u64> {
    world.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None)
}

// ---- immunity, poison -----------------------------------------------------

/// The module with a `poison.2da` whose row 0 has difficulty 15 and takes 3
/// hit points every 6 seconds for 30 seconds.
fn base_with_poison_table() -> TestModule {
    let mut m = base();
    m.file(
        "poison.2da",
        cotoroid_rules::testing::table(
            &[
                "dc_save", "duration", "period", "dam_hp", "dam_fp", "dam_str", "dam_dex",
                "dam_con", "dam_int", "dam_wis", "dam_chr", "abil_dur",
            ],
            &[&["15", "30", "6", "3", "0", "0", "0", "0", "0", "0", "0", "0"]],
        )
        .to_binary()
        .expect("2da"),
    );
    m
}

/// That module and a script that poisons the creature.
fn poison_with_a_save() -> TestModule {
    with_load(
        base_with_poison_table(),
        vec![apply(
            PERMANENT,
            eff("EffectPoison", vec![0]),
            creature_obj(),
            0.0,
        )],
    )
}

#[test]
fn a_scripts_poison_is_refused_by_a_fortitude_save() {
    let mut world = load(&poison_with_a_save(), 0);
    world.force_combat_rolls(&[20]);
    idle(&mut world, 2);
    assert!(!world.is_poisoned(creature()));
    assert_eq!(hp(&world, creature()), 20);
    assert_eq!(
        world.effect_stats().not_applied.get("EffectPoison:saved"),
        Some(&1)
    );
}

#[test]
fn a_scripts_second_poison_makes_no_save_and_does_not_act() {
    let poison = || apply(PERMANENT, eff("EffectPoison", vec![0]), creature_obj(), 0.0);
    let m = with_load(base_with_poison_table(), vec![poison(), poison()]);
    let mut world = load(&m, 0);
    world.force_combat_rolls(&[1, 1]);
    idle(&mut world, 2);
    assert_eq!(world.effects_of(creature()).len(), 1);
    assert_eq!(hp(&world, creature()), 17, "one first act");
    assert_eq!(world.effect_stats().saves.values().sum::<u64>(), 1);
    assert_eq!(
        world
            .effect_stats()
            .not_applied
            .get("EffectPoison:already_poisoned"),
        Some(&1)
    );
}

/// That module and a script that applies a poison linked with a 50 per cent
/// slow, permanent (the shape of a Force power that poisons and slows).
fn poison_linked_with_a_slow() -> TestModule {
    with_load(
        base_with_poison_table(),
        vec![apply(
            PERMANENT,
            call(
                "EffectLinkEffects",
                vec![
                    eff("EffectPoison", vec![0]),
                    eff("EffectMovementSpeedDecrease", vec![50]),
                ],
            ),
            creature_obj(),
            0.0,
        )],
    )
}

#[test]
fn a_saved_poison_takes_its_link_partners_with_it_adr26_a22() {
    let mut world = load(&poison_linked_with_a_slow(), 0);
    world.force_combat_rolls(&[20]);
    idle(&mut world, 2);
    assert!(!world.is_poisoned(creature()));
    assert!(
        world.effects_of(creature()).is_empty(),
        "no slow is left behind: {:?}",
        kinds(&world, creature())
    );
    assert_eq!(
        world.derived(creature()).expect("derived").speed_percent,
        100
    );
    assert_eq!(
        world
            .effect_stats()
            .not_applied
            .get("EffectMovementSpeedDecrease:poison_link_refused"),
        Some(&1)
    );
}

#[test]
fn a_linked_slow_ends_with_the_poison_that_took_hold() {
    let mut world = load(&poison_linked_with_a_slow(), 0);
    world.force_combat_rolls(&[1]);
    idle(&mut world, 2);
    assert!(world.is_poisoned(creature()));
    assert_eq!(
        world.derived(creature()).expect("derived").speed_percent,
        50
    );
    // The row lasts 30 seconds: the slow goes with the poison.
    idle(&mut world, 31 * 60);
    assert!(!world.is_poisoned(creature()));
    assert_eq!(
        world.derived(creature()).expect("derived").speed_percent,
        100
    );
}

#[test]
fn a_scripts_poison_that_takes_hold_acts_at_once() {
    let mut world = load(&poison_with_a_save(), 0);
    world.force_combat_rolls(&[1]);
    idle(&mut world, 2);
    assert!(world.is_poisoned(creature()));
    assert_eq!(hp(&world, creature()), 17, "the first act comes at once");
    assert_eq!(world.effect_stats().over_time.get("poison"), Some(&1));
}

#[test]
fn a_poison_that_does_not_come_from_a_script_has_no_save() {
    let mut world = load(&base_with_poison_table(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Poison { poison_type: 0 },
    );
    assert!(world.is_poisoned(creature()));
    assert!(world.effect_stats().saves.is_empty(), "nothing is rolled");
    assert_eq!(hp(&world, creature()), 20, "and it does not act at once");
}

#[test]
fn poison_hurts_each_round_and_get_is_poisoned_answers() {
    let body = vec![
        set(0, call("GetIsPoisoned", vec![creature_obj()])),
        apply(PERMANENT, eff("EffectPoison", vec![3]), creature_obj(), 0.0),
        set(1, call("GetIsPoisoned", vec![creature_obj()])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(0));
    assert_eq!(num(&world, "n1"), Some(1));
    assert_eq!(hp(&world, creature()), 20, "nothing in the first round");
    // Rounds at ages 180 and 360 within 400 ticks: two points.
    idle(&mut world, 400);
    assert_eq!(hp(&world, creature()), 18, "mild poison: 1 a round");
    assert_eq!(world.effect_stats().over_time.get("poison"), Some(&2));
    // Removing it stops it.
    let id = world.effects_of(creature())[0].id;
    assert_eq!(world.test_remove_effect(creature(), id), 1);
    idle(&mut world, 400);
    assert_eq!(hp(&world, creature()), 18);
    assert!(!world.is_poisoned(creature()));
}

#[test]
fn an_ability_poison_lowers_constitution_while_it_lasts() {
    let mut world = load(&base(), 0);
    let con = |w: &World| w.derived(creature()).expect("derived").values.abilities.con;
    let before = con(&world);
    let id = give(
        &mut world,
        creature(),
        EffectKind::Poison { poison_type: 2 },
    )
    .expect("kept");
    assert_eq!(con(&world), before - 3, "virulent: 3");
    world.test_remove_effect(creature(), id);
    assert_eq!(con(&world), before);
}

#[test]
fn an_immune_creature_is_not_given_the_effect_and_the_routines_agree() {
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectImmunity", vec![2]),
            creature_obj(),
            0.0,
        ),
        apply(PERMANENT, eff("EffectPoison", vec![3]), creature_obj(), 0.0),
        set(0, call("GetIsImmune", vec![creature_obj(), E::I(2)])),
        set(1, call("GetIsImmune", vec![creature_obj(), E::I(4)])),
        set(2, call("GetIsPoisoned", vec![creature_obj()])),
        set(3, call("GetIsImmune", vec![pc(), E::I(2)])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(1));
    assert_eq!(num(&world, "n1"), Some(0), "only poison");
    assert_eq!(num(&world, "n2"), Some(0), "not poisoned");
    assert_eq!(num(&world, "n3"), Some(0));
    assert_eq!(kinds(&world, creature()), vec![Tag::Immunity]);
    assert_eq!(
        world.effect_stats().not_applied.get("EffectPoison:immune"),
        Some(&1)
    );
}

#[test]
fn immunity_stops_states_decreases_and_death_but_not_damage() {
    let mut world = load(&base(), 0);
    let who = creature();
    give(&mut world, who, EffectKind::Immunity { immunity: 12 }).expect("kept");
    give(&mut world, who, EffectKind::Immunity { immunity: 32 }).expect("kept");
    give(&mut world, who, EffectKind::Immunity { immunity: 4 }).expect("kept");
    for blocked in [
        EffectKind::State(cotoroid_core::effects::StateKind::Stunned),
        EffectKind::State(cotoroid_core::effects::StateKind::Horrified),
        EffectKind::Frightened,
    ] {
        assert!(give(&mut world, who, blocked).is_none(), "{blocked:?}");
    }
    // A cutscene state is never stopped.
    assert!(
        give(
            &mut world,
            who,
            EffectKind::State(cotoroid_core::effects::StateKind::CutSceneStunned)
        )
        .is_some()
    );
    assert!(world.blocked_by_immunity(who, &EffectKind::Death));
    assert!(!world.blocked_by_immunity(
        who,
        &EffectKind::Damage {
            amount: 1,
            damage_type: UNIVERSAL,
            power: 0
        }
    ));
    let before = hp(&world, who);
    world.test_apply_effect(who, EffectKind::Death, EffectDuration::Instant, 0, None);
    assert_eq!(hp(&world, who), before, "death is stopped");
}

#[test]
fn mind_immunity_stops_stun_fear_horror_confusion_and_sleep_but_not_paralysis() {
    use cotoroid_core::effects::StateKind;
    let mut world = load(&base(), 0);
    let who = creature();
    give(&mut world, who, EffectKind::Immunity { immunity: 1 }).expect("kept");
    for blocked in [
        EffectKind::State(StateKind::Horrified),
        EffectKind::Frightened,
        EffectKind::State(StateKind::Stunned),
        EffectKind::Confused,
        EffectKind::State(StateKind::Sleep),
    ] {
        assert!(give(&mut world, who, blocked).is_none(), "{blocked:?}");
    }
    for kept in [
        EffectKind::State(StateKind::CutSceneHorrified),
        EffectKind::State(StateKind::Paralyze),
        EffectKind::State(StateKind::DroidStun),
    ] {
        assert!(give(&mut world, who, kept).is_some(), "{kept:?}");
    }
}

#[test]
fn a_power_asks_whether_mind_immunity_stops_its_horror() {
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectImmunity", vec![1]),
            creature_obj(),
            0.0,
        ),
        set(
            0,
            call(
                "GetIsLinkImmune",
                vec![creature_obj(), eff("EffectHorrified", vec![])],
            ),
        ),
        set(
            1,
            call(
                "GetIsLinkImmune",
                vec![pc(), eff("EffectHorrified", vec![])],
            ),
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(1), "the power stops there");
    assert_eq!(num(&world, "n1"), Some(0));
}

#[test]
fn the_force_immunity_feats_make_a_creature_immune() {
    let mut m = base();
    // Fallback rows of the passive feat table: 98 is the fear immunity.
    m.set("syn_c.utc", "FeatList", Value::List(vec![feat_entry(98)]));
    let mut world = load(&m, 0);
    assert!(world.is_immune_to(creature(), 4));
    assert!(!world.is_immune_to(creature(), 12));
    assert!(give(&mut world, creature(), EffectKind::Frightened).is_none());
    assert!(!world.is_immune_to(player(), 4));
}

// ---- damage ---------------------------------------------------------------

#[test]
fn a_resistance_removes_points_from_each_hit_up_to_its_limit() {
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectDamageResistance", vec![UNIVERSAL, 3, 4]),
            creature_obj(),
            0.0,
        ),
        apply(INSTANT, eff("EffectDamage", vec![5]), creature_obj(), 0.0),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 2);
    assert_eq!(hp(&world, creature()), 18, "5 less 3");
    assert_eq!(
        world.effects_of(creature())[0].kind,
        EffectKind::DamageResistance {
            damage_type: UNIVERSAL,
            amount: 3,
            limit: 4,
            absorbed: 3
        }
    );
    let _ = events;
    world.test_apply_effect(
        creature(),
        EffectKind::Damage {
            amount: 5,
            damage_type: UNIVERSAL,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    // One point of room was left: 5 less 1.
    assert_eq!(hp(&world, creature()), 14);
    assert!(world.effects_of(creature()).is_empty(), "spent, it ended");
    let events = world.test_take_events();
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EffectRemoved {
            reason: EffectEnd::Depleted,
            kind: Tag::DamageResistance,
            ..
        }
    )));
    assert_eq!(world.effect_stats().damage_mitigated, 4);
}

#[test]
fn immunity_comes_before_resistance_and_reduction_and_a_decrease_is_a_weakness() {
    let mut world = load(&base(), 0);
    let who = creature();
    give(
        &mut world,
        who,
        EffectKind::DamageImmunityIncrease {
            damage_type: UNIVERSAL,
            percent: 50,
        },
    );
    give(
        &mut world,
        who,
        EffectKind::DamageReduction {
            amount: 2,
            power: 1,
            limit: 0,
            absorbed: 0,
        },
    );
    let hit = |w: &mut World| {
        w.test_apply_effect(
            creature(),
            EffectKind::Damage {
                amount: 10,
                damage_type: UNIVERSAL,
                power: 0,
            },
            EffectDuration::Instant,
            0,
            None,
        );
    };
    hit(&mut world);
    assert_eq!(hp(&world, who), 17, "10, half is 5, less 2");
    // An unlimited reduction does not run out.
    hit(&mut world);
    assert_eq!(hp(&world, who), 14);
    assert_eq!(world.effects_of(who).len(), 2);
    // A decrease of 100 per cent nets -50: the hit is half again as big.
    give(
        &mut world,
        who,
        EffectKind::DamageImmunityDecrease {
            damage_type: UNIVERSAL,
            percent: 100,
        },
    );
    hit(&mut world);
    assert_eq!(hp(&world, who), 1, "net -50: 15, less 2, 13 from 14");
}

#[test]
fn damage_of_another_type_passes_a_typed_resistance() {
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::DamageResistance {
            damage_type: 1,
            amount: 5,
            limit: 0,
            absorbed: 0,
        },
    );
    world.test_apply_effect(
        creature(),
        EffectKind::Damage {
            amount: 4,
            damage_type: 2,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    assert_eq!(hp(&world, creature()), 16);
    world.test_apply_effect(
        creature(),
        EffectKind::Damage {
            amount: 4,
            damage_type: 1,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    assert_eq!(hp(&world, creature()), 16, "all four absorbed");
}

/// `DAMAGE_TYPE_UNIVERSAL` is one damage type, not every type: K1CP
/// gives ordinary foes (the Shadowlands Mandalorians) a permanent 50-point
/// universal resistance, which must not soak a lightsaber's energy damage.
/// It still soaks universal damage, and a universal immunity likewise.
#[test]
fn a_universal_resistance_or_immunity_does_not_cover_other_types() {
    const ENERGY: i32 = 4096;
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::DamageResistance {
            damage_type: UNIVERSAL,
            amount: 50,
            limit: 0,
            absorbed: 0,
        },
    );
    give(
        &mut world,
        creature(),
        EffectKind::DamageImmunityIncrease {
            damage_type: UNIVERSAL,
            percent: 100,
        },
    );
    let damage = |world: &mut World, damage_type: i32| {
        world.test_apply_effect(
            creature(),
            EffectKind::Damage {
                amount: 4,
                damage_type,
                power: 0,
            },
            EffectDuration::Instant,
            0,
            None,
        );
    };
    damage(&mut world, ENERGY);
    assert_eq!(hp(&world, creature()), 16, "energy passes both in full");
    damage(&mut world, UNIVERSAL);
    assert_eq!(hp(&world, creature()), 16, "universal is stopped");
}

// ---- attacks --------------------------------------------------------------

fn attack_once(world: &mut World, rolls: &[u32]) -> Vec<CoreEvent> {
    world.force_combat_rolls(rolls);
    let (mut events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events.extend(idle(world, 200));
    events
}

#[test]
fn concealment_misses_a_hit_when_the_percentile_is_within_it() {
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 30 },
    );
    let events = attack_once(&mut world, &[15, 30, 3]);
    let r = resolved(&events);
    assert!(!r[0].4, "30 <= 30: concealed");
    assert_eq!(hp(&world, creature()), 20);

    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 30 },
    );
    let events = attack_once(&mut world, &[15, 31, 3]);
    assert!(resolved(&events)[0].4, "31 > 30: it hits");
    assert!(hp(&world, creature()) < 20);
}

#[test]
fn a_miss_chance_of_the_attacker_and_an_unseen_target_combine() {
    let mut world = load(&base(), 0);
    give(&mut world, player(), EffectKind::MissChance { percent: 50 });
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 50 },
    );
    let fx = world.attack_effects(player(), creature(), false);
    assert_eq!(fx.miss_percent, 50, "the higher of the two");
    give(
        &mut world,
        creature(),
        EffectKind::Invisibility { invisibility: 1 },
    );
    let fx = world.attack_effects(player(), creature(), false);
    assert_eq!(
        fx.miss_percent, 50,
        "and 50 for the unseen target, rounded down"
    );
    give(&mut world, player(), EffectKind::SeeInvisible);
    let fx = world.attack_effects(player(), creature(), false);
    assert_eq!(fx.miss_percent, 50);
    assert!(world.can_see_target(player(), creature()));
}

#[test]
fn an_assured_hit_hits_on_a_natural_one_and_deflection_stops_only_ranged() {
    let mut world = load(&base(), 0);
    give(&mut world, player(), EffectKind::AssuredHit);
    let events = attack_once(&mut world, &[1, 3]);
    assert!(resolved(&events)[0].4, "a natural 1 still hits");
    assert!(hp(&world, creature()) < 20);

    // Assured deflection needs what the roll needs (`deflection.rs`): without
    // a saber and the feat it does nothing.
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::AssuredDeflection { returns: 0 },
    );
    assert!(!world.attack_effects(player(), creature(), false).deflected);
    assert!(!world.attack_effects(player(), creature(), true).deflected);
    let events = attack_once(&mut world, &[20, 3]);
    assert!(resolved(&events)[0].4, "a melee hit is not deflected");
}

#[test]
fn haste_and_modified_attacks_add_attacks_and_slow_takes_haste_away() {
    let mut world = load(&base(), 0);
    assert_eq!(world.effect_extra_attacks(player()), 0);
    give(&mut world, player(), EffectKind::Haste);
    assert_eq!(world.effect_extra_attacks(player()), 1);
    give(
        &mut world,
        player(),
        EffectKind::ModifyAttacks { attacks: 2 },
    );
    assert_eq!(world.effect_extra_attacks(player()), 3);
    give(&mut world, player(), EffectKind::Slow);
    assert_eq!(world.effect_extra_attacks(player()), 2);

    let mut world = load(&base(), 0);
    give(&mut world, player(), EffectKind::Haste);
    let events = attack_once(&mut world, &[15, 3, 15, 3]);
    assert_eq!(
        resolved(&events).len(),
        4,
        "two attacks in each of two rounds"
    );
}

#[test]
fn entangle_frightened_haste_and_slow_change_the_derived_view() {
    let mut world = load(&base(), 0);
    let view = |w: &World| {
        let v = w.derived(creature()).expect("derived").values;
        (
            v.attack_effects,
            v.defence.effects,
            v.reflex.effects,
            v.will.effects,
        )
    };
    assert_eq!(view(&world), (0, 0, 0, 0));
    give(&mut world, creature(), EffectKind::Entangle);
    // Entangle: Dexterity -4, not a dodge penalty.
    assert_eq!(view(&world), (-2, 0, 0, 0));
    assert!(
        world
            .effects_of(creature())
            .iter()
            .any(|e| e.kind == EffectKind::Entangle)
    );
    give(&mut world, creature(), EffectKind::Frightened);
    assert_eq!(view(&world), (-4, 0, -2, -2));
    give(&mut world, creature(), EffectKind::Haste);
    assert_eq!(view(&world), (-3, 4, -2, -2));
    give(&mut world, creature(), EffectKind::Slow);
    assert_eq!(view(&world), (-4, 0, -2, -2));
}

// ---- over time ------------------------------------------------------------

#[test]
fn regenerate_heals_each_interval_and_stops_at_the_maximum() {
    let mut world = load(&base(), 0);
    world.test_apply_effect(
        creature(),
        EffectKind::Damage {
            amount: 10,
            damage_type: UNIVERSAL,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    give(
        &mut world,
        creature(),
        EffectKind::Regenerate {
            amount: 4,
            interval_ticks: 60,
        },
    );
    idle(&mut world, 61);
    assert_eq!(hp(&world, creature()), 14);
    idle(&mut world, 60);
    assert_eq!(hp(&world, creature()), 18);
    idle(&mut world, 600);
    assert_eq!(hp(&world, creature()), 20, "never past the maximum");
}

// ---- Force resistance and the power DC ------------------------------------

#[test]
fn resist_force_rolls_only_against_a_resistance() {
    let body = vec![
        set(0, call("ResistForce", vec![pc(), creature_obj()])),
        apply(
            PERMANENT,
            eff("EffectForceResistanceIncrease", vec![40]),
            creature_obj(),
            0.0,
        ),
        set(1, call("ResistForce", vec![pc(), creature_obj()])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let before = world.combat_draws();
    world.force_combat_rolls(&[1]);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(0), "no resistance: no roll");
    assert_eq!(num(&world, "n1"), Some(1), "1 + level < 40: resisted");
    assert_eq!(world.combat_draws(), before + 1, "one die in all");
    let stats = &world.effect_stats().force_resistance;
    assert_eq!(stats.get("no_resistance"), Some(&1));
    assert_eq!(stats.get("resisted"), Some(&1));
}

#[test]
fn a_high_roll_overcomes_a_low_resistance_and_a_decrease_lowers_it() {
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::ForceResistanceIncrease { value: 15 },
    );
    assert_eq!(world.force_resistance(creature()), 15);
    world.force_combat_rolls(&[20]);
    assert!(
        !world.resist_force(Some(player()), creature()),
        "20 + level >= 15"
    );
    give(
        &mut world,
        creature(),
        EffectKind::ForceResistanceDecrease { value: 30 },
    );
    assert_eq!(world.force_resistance(creature()), 0, "never below 0");
    let draws = world.combat_draws();
    assert!(!world.resist_force(Some(player()), creature()));
    assert_eq!(world.combat_draws(), draws, "no roll");
}

#[test]
fn a_spell_immunity_resists_without_a_roll() {
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::SpellImmunity { power: -1 },
    );
    let draws = world.combat_draws();
    assert!(world.resist_force(Some(player()), creature()));
    assert_eq!(world.combat_draws(), draws);
    assert!(world.spell_immune_to(creature(), 7));
    assert!(!world.spell_immune_to(player(), 7));
}

#[test]
fn the_power_save_dc_adds_the_wisdom_modifier() {
    let mut world = load(&base(), 0);
    let dc = world.spell_save_dc(player());
    let wis = world
        .derived(player())
        .expect("derived")
        .values
        .modifiers
        .wis;
    // 5 + the levels + the modifiers: raising Wisdom by 4
    // raises the DC by 2.
    give(
        &mut world,
        player(),
        EffectKind::AbilityIncrease {
            ability: 4,
            amount: 4,
        },
    );
    assert_eq!(world.spell_save_dc(player()), dc + 2);
    assert!(wis >= 0);
}

fn class_entry(class: i32, level: i16) -> Struct {
    let mut s = Struct::new(0);
    s.push("Class", Value::Int(class));
    s.push("ClassLevel", Value::Short(level));
    s
}

/// The power save DC of `syn_c.utc` built with these classes, Wisdom,
/// Charisma and feats.
fn dc_of(classes: &[(i32, i16)], wis: u8, cha: u8, feats: &[u16]) -> i32 {
    let mut m = base();
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(classes.iter().map(|(c, l)| class_entry(*c, *l)).collect()),
    );
    m.set("syn_c.utc", "Wis", Value::Byte(wis));
    m.set("syn_c.utc", "Cha", Value::Byte(cha));
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(feats.iter().map(|f| feat_entry(*f)).collect()),
    );
    load(&m, 0).spell_save_dc(creature())
}

#[test]
fn the_power_save_dc_is_five_plus_every_level_wisdom_charisma_and_focus() {
    // Class 3 and 4 stand for a Jedi class, 0 for Soldier; the rule counts
    // every class (the fixture has no classes.2da).
    for (level, wis, expected) in [
        (1, 10, 6),
        (1, 16, 9),
        (4, 10, 9),
        (4, 16, 12),
        (8, 10, 13),
        (8, 16, 16),
    ] {
        assert_eq!(
            dc_of(&[(3, level)], wis, 10, &[]),
            expected,
            "level {level} wis {wis}"
        );
    }
    // Charisma 16 at level 8.
    assert_eq!(dc_of(&[(3, 8)], 10, 16, &[]), 16);
    // The highest Force Focus tier only (fallback rows 88, 89, 90).
    assert_eq!(dc_of(&[(3, 8)], 10, 10, &[90]), 17);
    assert_eq!(dc_of(&[(3, 8)], 10, 10, &[88, 89, 90]), 17);
    assert_eq!(dc_of(&[(3, 8)], 10, 10, &[88]), 14);
    assert_eq!(dc_of(&[(3, 8)], 10, 10, &[88, 89]), 15);
    // Four Jedi and four Soldier levels, or eight Soldier levels.
    assert_eq!(dc_of(&[(3, 4), (0, 4)], 10, 10, &[]), 13);
    assert_eq!(dc_of(&[(0, 8)], 10, 10, &[]), 13);
}

// ---- feats ----------------------------------------------------------------

#[test]
fn passive_feats_change_saves_and_hit_points_on_the_derived_sheet() {
    // Rows 13, 21 and 22 are the conditioning chain (a Fortitude point each),
    // 13 and 21 ranks 1 and 2 of Conditioning, 84 Toughness, 123 Improved
    // Toughness (no hit points), 55 a Jedi Defense feat (nothing here).
    let plain = load(&base(), 0);
    let d0 = plain.derived(creature()).expect("derived");
    let mut m = base();
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(vec![
            feat_entry(13),
            feat_entry(21),
            feat_entry(84),
            feat_entry(123),
            feat_entry(55),
        ]),
    );
    let world = load(&m, 0);
    let d1 = world.derived(creature()).expect("derived");
    assert_eq!(d1.values.fortitude.total() - d0.values.fortitude.total(), 2);
    assert_eq!(d1.values.reflex.total() - d0.values.reflex.total(), 2);
    assert_eq!(d1.values.will.total() - d0.values.will.total(), 2);
    let dice = world.sheet(creature()).expect("sheet").hit_dice();
    assert_eq!(d1.max_hit_points - d0.max_hit_points, dice);
    assert_eq!(d1.feats, 5);
    assert_eq!(world.passive_feats(creature()).len(), 4);
    assert!(world.passive_feats(player()).is_empty());
}

#[test]
fn weapon_focus_and_specialisation_come_from_the_base_item_row() {
    // The synthetic blade (row 0) names feat 1 as its focus and feat 2 as its
    // specialisation.
    let mut m = base();
    m.set("syn_c.utc", "FeatList", Value::List(vec![feat_entry(1)]));
    let world = load(&m, 0);
    assert_eq!(world.weapon_feat_bonuses(creature(), 0), (1, 0));
    assert_eq!(
        world.weapon_feat_bonuses(creature(), 99),
        (0, 0),
        "no such item"
    );
    let mut m = base();
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(vec![feat_entry(1), feat_entry(2)]),
    );
    let world = load(&m, 0);
    assert_eq!(world.weapon_feat_bonuses(creature(), 0), (1, 2));
    assert_eq!(world.weapon_feat_bonuses(player(), 0), (0, 0));
    // The modifier source exists for the combat log.
    let _ = ModifierSource::Feat;
}

#[test]
fn proficiency_is_a_gate_from_the_required_feats() {
    // The synthetic blade requires feat 0.
    let mut m = base();
    m.set("syn_c.utc", "FeatList", Value::List(vec![feat_entry(0)]));
    let mut world = load(&m, 0);
    assert!(world.is_proficient(creature(), 0));
    // The default player takes feat 0 as its level-1 pick (ADR-0044), so it is proficient; without the feat it is not.
    assert!(world.is_proficient(player(), 0));
    let mut s = world.sheet(player()).expect("sheet").clone();
    s.progression.feats.retain(|f| *f != 0);
    assert_eq!(world.restore_sheets([(player(), s)]), 0);
    assert!(!world.is_proficient(player(), 0));
    assert!(world.is_proficient(player(), 99), "no row, no requirement");
}

#[test]
fn the_highest_implant_feat_sets_the_implant_level() {
    let mut m = base();
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(vec![feat_entry(14), feat_entry(15)]),
    );
    let world = load(&m, 0);
    assert_eq!(world.implant_level(creature()), 2);
    assert_eq!(world.implant_level(player()), 0);
}

// ---- save and restore, determinism ----------------------------------------

#[test]
fn the_new_kinds_survive_a_save_of_the_effect_state_and_run_on_identically() {
    let kinds_to_give = [
        EffectKind::Poison { poison_type: 4 },
        EffectKind::Immunity { immunity: 12 },
        EffectKind::DamageResistance {
            damage_type: 1,
            amount: 2,
            limit: 9,
            absorbed: 3,
        },
        EffectKind::DamageReduction {
            amount: 1,
            power: 0,
            limit: 0,
            absorbed: 0,
        },
        EffectKind::DamageImmunityIncrease {
            damage_type: 4,
            percent: 25,
        },
        EffectKind::Regenerate {
            amount: 1,
            interval_ticks: 90,
        },
        EffectKind::Haste,
        EffectKind::Concealment { percent: 20 },
        EffectKind::Disguise { appearance: 7 },
        EffectKind::TrueSeeing,
        EffectKind::ForceResistanceIncrease { value: 12 },
        EffectKind::SpellImmunity { power: -1 },
        EffectKind::ModifyAttacks { attacks: 1 },
        EffectKind::State(cotoroid_core::effects::StateKind::Choked),
    ];
    let make = || {
        let mut w = load(&base(), 5);
        for k in kinds_to_give {
            give(&mut w, creature(), k).expect("kept");
        }
        w
    };
    let mut a = make();
    let saved = a.saved_effects();
    let json = serde_json::to_string(&saved).expect("encodes");
    let back: cotoroid_core::SavedEffects = serde_json::from_str(&json).expect("decodes");
    assert_eq!(back, saved);
    let mut b = make();
    b.restore_effects(back);
    assert_eq!(a.saved_effects(), b.saved_effects());
    // Run on: the same events and the same hit points.
    let ea = idle(&mut a, 700);
    let eb = idle(&mut b, 700);
    assert_eq!(ea, eb);
    assert_eq!(hp(&a, creature()), hp(&b, creature()));
    assert!(
        hp(&a, creature()) < 20 + 1,
        "poison ticked, regeneration healed"
    );
    // A choke holds like any state effect.
    assert!(a.is_debilitated(creature()));
}

#[test]
fn a_run_with_the_new_effects_is_deterministic() {
    let run = || {
        let mut w = load(&base(), 11);
        give(&mut w, creature(), EffectKind::Poison { poison_type: 5 });
        give(&mut w, creature(), EffectKind::Concealment { percent: 40 });
        give(&mut w, player(), EffectKind::Haste);
        let mut events = Vec::new();
        events.extend(w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]).0);
        events.extend(idle(&mut w, 1_500));
        (events, w.sheet(creature()).map(|s| s.hit_points))
    };
    assert_eq!(run(), run());
}

#[test]
fn an_unmodelled_type_still_answers_its_effect_type() {
    // What content constructs is modelled; the rest keeps its listed type.
    let names: Vec<&str> = cotoroid_core::effects::kind::UNMODELLED_TYPES
        .iter()
        .map(|(n, _)| *n)
        .collect();
    for built in [
        "EffectPoison",
        "EffectImmunity",
        "EffectDamageResistance",
        "EffectAssuredHit",
        "EffectDisguise",
        "EffectDamageImmunityIncrease",
        "EffectEntangle",
        "EffectTrueSeeing",
        "EffectForceResistanceIncrease",
        "EffectRegenerate",
        "EffectInvisibility",
        "EffectHaste",
        "EffectSlow",
        "EffectConcealment",
        "EffectMissChance",
    ] {
        assert!(!names.contains(&built), "{built} is modelled");
    }
}

// ---- effects at death -----------------------------

#[test]
fn death_ends_every_lasting_effect_but_cutscene_states_a_disguise_and_beams() {
    use cotoroid_core::effects::StateKind;
    let mut world = load(&base(), 0);
    let who = creature();
    for kind in [
        EffectKind::Poison { poison_type: 3 },
        EffectKind::AttackDecrease {
            amount: 2,
            modifier_type: 0,
        },
        EffectKind::State(StateKind::Stunned),
        EffectKind::AbilityIncrease {
            ability: 0,
            amount: 2,
        },
        EffectKind::State(StateKind::CutSceneParalyze),
        EffectKind::Disguise { appearance: 7 },
        // A beam, a visual effect with a beam look and a plain one.
        EffectKind::Beam {
            vfx: 2026,
            effector: who,
            body_part: 0,
            miss: false,
        },
        EffectKind::Visual { vfx: 2026 },
        EffectKind::Visual { vfx: 1006 },
    ] {
        give(&mut world, who, kind).expect("kept");
    }
    world.test_take_events();
    world.test_apply_effect(who, EffectKind::Death, EffectDuration::Instant, 0, None);
    let events = world.test_take_events();
    let cleared = events
        .iter()
        .filter(|e| {
            matches!(e, CoreEvent::EffectRemoved { target, reason: EffectEnd::Cleared, .. }
                if *target == who)
        })
        .count();
    assert_eq!(cleared, 5, "{events:?}");
    let spared = vec![Tag::CutSceneParalyze, Tag::Disguise, Tag::Beam, Tag::Visual];
    assert_eq!(kinds(&world, who), spared);
    assert_eq!(world.disguise_of(who), Some(7), "the body keeps its look");
    assert!(!world.is_poisoned(who));
    assert_eq!(world.effect_stats().removed.get("death"), Some(&5));
    // Up again with 1 hit point: no poison round takes it.
    world.test_apply_effect(
        who,
        EffectKind::Resurrection,
        EffectDuration::Instant,
        0,
        None,
    );
    idle(&mut world, 400);
    assert_eq!(hp(&world, who), 1);
    assert_eq!(kinds(&world, who), spared, "revival takes nothing away");
}

#[test]
fn a_body_keeps_only_the_beam_looks_of_its_game() {
    use cotoroid_resources::GameId;
    for (game, left) in [
        (GameId::K1, vec![2026, 6000]),
        (GameId::K2, vec![2026, 6000, 2068, 2069]),
    ] {
        let mut world = load(&base(), 0);
        world.set_game_for_test(game);
        let who = creature();
        for vfx in [2026, 6000, 2068, 2069, 2030, 1006] {
            give(&mut world, who, EffectKind::Visual { vfx }).expect("kept");
        }
        world.test_apply_effect(who, EffectKind::Death, EffectDuration::Instant, 0, None);
        assert!(world.is_dead(who));
        let looks: Vec<i32> = world
            .effects_of(who)
            .iter()
            .filter_map(|e| match e.kind {
                EffectKind::Visual { vfx } => Some(vfx),
                _ => None,
            })
            .collect();
        assert_eq!(looks, left, "{game:?}");
    }
}

#[test]
fn a_beam_and_a_disguise_run_out_on_a_body_at_their_own_time() {
    let mut world = load(&base(), 0);
    let who = creature();
    idle(&mut world, 5);
    for (kind, ticks) in [
        (
            EffectKind::Beam {
                vfx: 2026,
                effector: player(),
                body_part: 0,
                miss: false,
            },
            60,
        ),
        (EffectKind::Disguise { appearance: 7 }, 90),
    ] {
        world
            .test_apply_effect(who, kind, EffectDuration::Temporary, ticks, None)
            .expect("kept");
    }
    let due: Vec<u64> = world
        .effects_of(who)
        .iter()
        .filter_map(|e| e.expires)
        .collect();
    world.test_apply_effect(who, EffectKind::Death, EffectDuration::Instant, 0, None);
    assert_eq!(world.snapshot().presentation.kept_visuals.len(), 1);
    let ended: Vec<(u64, Tag, EffectEnd)> = idle(&mut world, 120)
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved {
                tick, kind, reason, ..
            } => Some((tick.0, *kind, *reason)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ended,
        vec![
            (due[0], Tag::Beam, EffectEnd::Expired),
            (due[1], Tag::Disguise, EffectEnd::Expired),
        ]
    );
    assert!(world.snapshot().presentation.kept_visuals.is_empty());
    assert_eq!(world.disguise_of(who), None, "its own look again");
}

#[test]
fn the_table_says_what_a_body_keeps() {
    let mut t = TwoDa::new(vec!["label".into(), "effecttype".into()]);
    t.push_row(vec![Some("syn".into()), Some("21".into())]);
    let mut m = base();
    m.file("removefxondeath.2da", t.to_binary().expect("2da"));
    let mut world = load(&m, 0);
    let who = creature();
    give(&mut world, who, EffectKind::Disguise { appearance: 7 }).expect("kept");
    give(&mut world, who, EffectKind::Visual { vfx: 2026 }).expect("kept");
    world.test_apply_effect(who, EffectKind::Death, EffectDuration::Instant, 0, None);
    assert_eq!(kinds(&world, who), vec![Tag::Visual]);
}

#[test]
fn kotor_two_power_save_dc_adds_its_own_force_focus_and_the_screams_five() {
    let dc = |game, feats: &[u16], spell: i32| {
        let mut m = base();
        m.set(
            "syn_c.utc",
            "FeatList",
            Value::List(feats.iter().map(|f| feat_entry(*f)).collect()),
        );
        let mut w = load(&m, 0);
        w.set_game_for_test(game);
        w.power_save_dc(creature(), spell)
    };
    use cotoroid_resources::GameId::{K1, K2};
    let plain = dc(K2, &[], 7);
    assert_eq!(dc(K2, &[88], 7) - plain, 2);
    assert_eq!(dc(K2, &[88, 89], 7) - plain, 3);
    assert_eq!(dc(K2, &[88, 89, 90], 7) - plain, 4);
    for scream in [159, 160, 161] {
        assert_eq!(dc(K2, &[], scream) - plain, 5);
        assert_eq!(dc(K1, &[], scream), dc(K1, &[], 7));
    }
}

#[test]
fn a_source_that_is_no_creature_answers_the_games_default_save_dc() {
    let mut w = load(&base(), 0);
    assert_eq!(w.spell_save_dc(door()), 10);
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    assert_eq!(w.spell_save_dc(door()), 14);
}
