// SPDX-License-Identifier: GPL-3.0-or-later

//! Effects, the derived view, feats, skills, saving throws and experience
//! (ADR-0026, `specs/effects.md`) on the synthetic module with the
//! synthetic rules tables. Every script is compiled by `Ncs::assemble`.
//! Tests that pin a provisional choice say so in their doc comment.
//! No game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::{EffectKind, SavedEffects, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, EffectDuration, EffectEnd, EffectKind as Tag, ModifierSource, Position,
    QueueMode, SaveKind, SaveResult,
};

use combat_common::*;
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

const INSTANT: i32 = 0;
const TEMPORARY: i32 = 1;
const PERMANENT: i32 = 2;

/// The combat module with ten script globals `n0`..`n9` (numbers).
fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m
}

/// `m` with `body` as its module-load script.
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

fn tags(world: &World, id: cotoroid_protocol::EntityId) -> Vec<Tag> {
    world.effects_of(id).iter().map(|e| e.kind.tag()).collect()
}

fn applied(events: &[CoreEvent]) -> Vec<(Tag, EffectDuration)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectApplied { kind, duration, .. } => Some((*kind, *duration)),
            _ => None,
        })
        .collect()
}

fn removed(events: &[CoreEvent]) -> Vec<(u64, Tag, EffectEnd)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved {
                tick, kind, reason, ..
            } => Some((tick.0, *kind, *reason)),
            _ => None,
        })
        .collect()
}

/// Every lasting constructor, its arguments and its protocol tag.
fn lasting() -> Vec<(&'static str, Vec<i32>, Tag)> {
    vec![
        ("EffectAbilityIncrease", vec![0, 2], Tag::AbilityIncrease),
        ("EffectAbilityDecrease", vec![1, 1], Tag::AbilityDecrease),
        ("EffectACIncrease", vec![2], Tag::DefenceIncrease),
        ("EffectACDecrease", vec![1], Tag::DefenceDecrease),
        ("EffectAttackIncrease", vec![1], Tag::AttackIncrease),
        ("EffectAttackDecrease", vec![1], Tag::AttackDecrease),
        ("EffectDamageIncrease", vec![2], Tag::DamageIncrease),
        ("EffectDamageDecrease", vec![1], Tag::DamageDecrease),
        (
            "EffectSavingThrowIncrease",
            vec![0, 1],
            Tag::SavingThrowIncrease,
        ),
        (
            "EffectSavingThrowDecrease",
            vec![3, 1],
            Tag::SavingThrowDecrease,
        ),
        ("EffectSkillIncrease", vec![0, 2], Tag::SkillIncrease),
        ("EffectSkillDecrease", vec![1, 1], Tag::SkillDecrease),
        (
            "EffectMovementSpeedIncrease",
            vec![50],
            Tag::MovementSpeedIncrease,
        ),
        (
            "EffectMovementSpeedDecrease",
            vec![10],
            Tag::MovementSpeedDecrease,
        ),
        ("EffectTemporaryHitpoints", vec![5], Tag::TemporaryHitPoints),
        (
            "EffectTemporaryForcePoints",
            vec![3],
            Tag::TemporaryForcePoints,
        ),
        ("EffectParalyze", vec![], Tag::Paralyze),
        ("EffectStunned", vec![], Tag::Stunned),
        ("EffectDroidStun", vec![], Tag::DroidStun),
        ("EffectSleep", vec![], Tag::Sleep),
        ("EffectHorrified", vec![], Tag::Horrified),
        ("EffectCutSceneParalyze", vec![], Tag::CutSceneParalyze),
        ("EffectCutSceneStunned", vec![], Tag::CutSceneStunned),
        ("EffectCutSceneHorrified", vec![], Tag::CutSceneHorrified),
    ]
}

#[test]
fn every_lasting_constructor_is_kept_with_its_kind_and_reported() {
    let body = lasting()
        .into_iter()
        .map(|(name, args, _)| apply(PERMANENT, eff(name, args), creature_obj(), 0.0))
        .collect();
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 2);
    let want: Vec<Tag> = lasting().into_iter().map(|(_, _, t)| t).collect();
    assert_eq!(tags(&world, creature()), want);
    assert_eq!(
        applied(&events),
        want.iter()
            .map(|t| (*t, EffectDuration::Permanent))
            .collect::<Vec<_>>()
    );
    // Ids are one counter, in order; creator is OBJECT_SELF (the module: none).
    let ids: Vec<u64> = world.effects_of(creature()).iter().map(|e| e.id).collect();
    assert_eq!(ids, (1..=want.len() as u64).collect::<Vec<_>>());
    assert!(
        world
            .effects_of(creature())
            .iter()
            .all(|e| e.creator.is_none() && e.spell_id == -1 && e.sub_type == 8)
    );
    // Temporary points went onto the sheet.
    assert_eq!(hp(&world, creature()), 25);
}

#[test]
fn get_effect_type_and_the_accessors_read_applied_and_constructed_effects() {
    let body = vec![
        apply(
            TEMPORARY,
            call(
                "SupernaturalEffect",
                vec![eff("EffectAttackIncrease", vec![2])],
            ),
            creature_obj(),
            5.0,
        ),
        apply(
            PERMANENT,
            eff("EffectHorrified", vec![]),
            creature_obj(),
            0.0,
        ),
        set(
            0,
            call(
                "GetEffectType",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            1,
            call(
                "GetEffectType",
                vec![call("GetNextEffect", vec![creature_obj()])],
            ),
        ),
        set(
            2,
            call(
                "GetEffectType",
                vec![call("GetNextEffect", vec![creature_obj()])],
            ),
        ),
        set(
            3,
            call(
                "GetEffectDurationType",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            4,
            call(
                "GetEffectSubType",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            5,
            call("GetEffectType", vec![eff("EffectVisualEffect", vec![1])]),
        ),
        set(
            6,
            call(
                "GetEffectType",
                vec![eff("EffectSkillDecrease", vec![0, 1])],
            ),
        ),
        set(
            7,
            call(
                "GetEffectSpellId",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            8,
            call(
                "GetIsEffectValid",
                vec![call("GetFirstEffect", vec![tag("SYN_DOOR")])],
            ),
        ),
        set(9, call("GetHasSpellEffect", vec![E::I(-1), creature_obj()])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    // ATTACK_INCREASE 40, FRIGHTENED 25 (horror), the end: invalid 0.
    assert_eq!(num(&world, "n0"), Some(40));
    assert_eq!(num(&world, "n1"), Some(25));
    assert_eq!(num(&world, "n2"), Some(0));
    assert_eq!(num(&world, "n3"), Some(TEMPORARY as i8));
    assert_eq!(num(&world, "n4"), Some(16), "SUBTYPE_SUPERNATURAL");
    assert_eq!(num(&world, "n5"), Some(75), "a constructed visual effect");
    assert_eq!(num(&world, "n6"), Some(55));
    assert_eq!(num(&world, "n7"), Some(-1));
    assert_eq!(num(&world, "n8"), Some(0), "a door has no effects");
    assert_eq!(num(&world, "n9"), Some(0), "a negative spell never matches");
}

#[test]
fn instant_effects_act_once_and_are_not_kept() {
    let mut m = base();
    force_class(&mut m, "syn_c.utc");
    m.set("syn_c.utc", "ForcePoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentForce", Value::Short(4));
    let body = vec![
        apply(INSTANT, eff("EffectDamage", vec![10]), creature_obj(), 0.0),
        set(0, call("GetCurrentHitPoints", vec![creature_obj()])),
        apply(INSTANT, eff("EffectHeal", vec![4]), creature_obj(), 0.0),
        set(1, call("GetCurrentHitPoints", vec![creature_obj()])),
        // A duration does not make an instant kind last.
        apply(TEMPORARY, eff("EffectHeal", vec![100]), creature_obj(), 5.0),
        set(2, call("GetCurrentHitPoints", vec![creature_obj()])),
        apply(
            INSTANT,
            eff("EffectHealForcePoints", vec![3]),
            creature_obj(),
            0.0,
        ),
        set(3, call("GetCurrentForcePoints", vec![creature_obj()])),
        apply(
            INSTANT,
            eff("EffectDamageForcePoints", vec![50]),
            creature_obj(),
            0.0,
        ),
        set(4, call("GetCurrentForcePoints", vec![creature_obj()])),
        apply(INSTANT, eff("EffectDeath", vec![]), creature_obj(), 0.0),
        apply(INSTANT, eff("EffectHeal", vec![5]), creature_obj(), 0.0),
        set(5, call("GetIsDead", vec![creature_obj()])),
        apply(
            INSTANT,
            eff("EffectResurrection", vec![]),
            creature_obj(),
            0.0,
        ),
        set(6, call("GetCurrentHitPoints", vec![creature_obj()])),
        set(7, call("GetIsDead", vec![creature_obj()])),
    ];
    let mut world = load(&with_load(m, body), 0);
    let events = idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(10));
    assert_eq!(num(&world, "n1"), Some(14));
    assert_eq!(num(&world, "n2"), Some(20), "healing stops at the maximum");
    assert_eq!(num(&world, "n3"), Some(7));
    assert_eq!(num(&world, "n4"), Some(0));
    assert_eq!(num(&world, "n5"), Some(1), "healing does not revive");
    assert_eq!(num(&world, "n6"), Some(1), "resurrection gives 1 hit point");
    assert_eq!(num(&world, "n7"), Some(0));
    assert!(world.effects_of(creature()).is_empty());
    assert!(
        applied(&events)
            .iter()
            .all(|(_, d)| *d == EffectDuration::Instant)
    );
    let s = world.effect_stats();
    assert_eq!((s.instant_with_duration, s.heal_on_dead), (1, 1));
}

#[test]
fn a_lasting_kind_applied_as_instant_does_nothing() {
    let body = vec![
        apply(INSTANT, eff("EffectParalyze", vec![]), creature_obj(), 0.0),
        apply(7, eff("EffectStunned", vec![]), creature_obj(), 0.0),
        apply(
            PERMANENT,
            eff("EffectTimeStop", vec![]),
            creature_obj(),
            0.0,
        ),
        apply(
            PERMANENT,
            call(
                "VersusRacialTypeEffect",
                vec![eff("EffectSleep", vec![]), E::I(1)],
            ),
            creature_obj(),
            0.0,
        ),
        // An instant visual is only shown; a lasting one on a creature is kept
        // (tests/effects_visual_kept.rs).
        apply(
            INSTANT,
            eff("EffectVisualEffect", vec![3]),
            creature_obj(),
            0.0,
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert!(world.effects_of(creature()).is_empty());
    let n = &world.effect_stats().not_applied;
    for key in [
        "EffectParalyze:lasting_as_instant",
        "EffectStunned:unknown_duration_type",
        "EffectTimeStop:not_modelled",
        "VersusRacialTypeEffect:condition_not_modelled",
        "EffectVisualEffect:presentation",
    ] {
        assert_eq!(n.get(key), Some(&1), "{key}: {n:?}");
    }
}

#[test]
fn a_temporary_effect_expires_at_the_start_of_its_tick() {
    // Applied at tick 1 for 1.0 s = 60 ticks: in force through tick 60,
    // removed first thing in tick 61.
    let body = vec![apply(
        TEMPORARY,
        eff("EffectAbilityIncrease", vec![0, 4]),
        pc(),
        1.0,
    )];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 60);
    assert_eq!(world.effects_of(player()).len(), 1);
    assert_eq!(world.effects_of(player())[0].expires, Some(61));
    let score = world.derived(player()).expect("sheet").values.abilities.str;
    assert_eq!(score, 20);
    assert!(removed(&events).is_empty());
    let (events, _) = world.step(&[]);
    assert_eq!(
        removed(&events),
        vec![(61, Tag::AbilityIncrease, EffectEnd::Expired)]
    );
    // Expiry is the first event of the tick.
    assert!(matches!(
        events.first(),
        Some(CoreEvent::EffectRemoved { .. })
    ));
    assert!(world.effects_of(player()).is_empty());
    assert_eq!(
        world.derived(player()).expect("sheet").values.abilities.str,
        16
    );
}

#[test]
fn remove_effect_by_iteration_by_handle_by_link_and_clear_all() {
    // Iteration: removing the current effect, the next one is not skipped.
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectParalyze", vec![]),
            creature_obj(),
            0.0,
        ),
        apply(
            PERMANENT,
            eff("EffectAttackIncrease", vec![1]),
            creature_obj(),
            0.0,
        ),
        apply(
            PERMANENT,
            eff("EffectSkillIncrease", vec![0, 1]),
            creature_obj(),
            0.0,
        ),
        St::Local(call("GetFirstEffect", vec![creature_obj()])),
        d("RemoveEffect", vec![creature_obj(), E::Var(0)]),
        set(
            0,
            call(
                "GetEffectType",
                vec![call("GetNextEffect", vec![creature_obj()])],
            ),
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 2);
    assert_eq!(
        num(&world, "n0"),
        Some(54),
        "the removal shifts the list, so the iterator passes the next one"
    );
    assert_eq!(
        tags(&world, creature()),
        vec![Tag::AttackIncrease, Tag::SkillIncrease]
    );
    assert_eq!(
        removed(&events),
        vec![(1, Tag::Paralyze, EffectEnd::Removed)]
    );

    // The applied handle removes later; a link goes as a group; ClearAllEffects.
    let body = vec![
        St::Local(eff("EffectStunned", vec![])),
        apply(PERMANENT, E::Var(0), creature_obj(), 0.0),
        apply(
            PERMANENT,
            call(
                "EffectLinkEffects",
                vec![
                    eff("EffectParalyze", vec![]),
                    eff("EffectAbilityIncrease", vec![0, 2]),
                ],
            ),
            pc(),
            0.0,
        ),
        apply(PERMANENT, eff("EffectAttackIncrease", vec![1]), pc(), 0.0),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "RemoveEffect",
                    vec![tag("SYN_CREATURE"), E::Var(0)],
                )]),
            ],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d(
                    "RemoveEffect",
                    vec![
                        call("GetFirstPC", vec![]),
                        call("GetFirstEffect", vec![call("GetFirstPC", vec![])]),
                    ],
                )]),
            ],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(1.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![d("ClearAllEffects", vec![])]),
                    ],
                )]),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 120);
    let r = removed(&events);
    assert_eq!(
        r,
        vec![
            (31, Tag::Stunned, EffectEnd::Removed),
            (61, Tag::Paralyze, EffectEnd::Removed),
            (61, Tag::AbilityIncrease, EffectEnd::Removed),
            (91, Tag::AttackIncrease, EffectEnd::Cleared),
        ]
    );
    assert!(world.effects_of(player()).is_empty());
    assert!(world.effects_of(creature()).is_empty());
}

#[test]
fn bonuses_stack_except_defence_kinds_other_than_dodge() {
    let body = vec![
        apply(PERMANENT, eff("EffectACIncrease", vec![2]), pc(), 0.0),
        apply(PERMANENT, eff("EffectACIncrease", vec![1]), pc(), 0.0),
        apply(PERMANENT, eff("EffectACIncrease", vec![3, 4]), pc(), 0.0),
        apply(PERMANENT, eff("EffectACIncrease", vec![2, 4]), pc(), 0.0),
        apply(PERMANENT, eff("EffectACDecrease", vec![1, 4]), pc(), 0.0),
        apply(
            PERMANENT,
            eff("EffectAbilityIncrease", vec![0, 2]),
            pc(),
            0.0,
        ),
        apply(
            PERMANENT,
            eff("EffectAbilityIncrease", vec![0, 2]),
            pc(),
            0.0,
        ),
        set(0, call("GetAC", vec![pc()])),
        set(1, call("GetAbilityScore", vec![pc(), E::I(0)])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    // 10 + Dex 14 (+2) + class 0, then dodge 2 + 1, deflection max(3, 2), -1.
    assert_eq!(num(&world, "n0"), Some(12 + 3 + 3 - 1));
    assert_eq!(num(&world, "n1"), Some(20));
}

#[test]
fn derived_values_match_hand_computations_and_reach_the_routines() {
    // The default player: Alpha 1 (BAB 1; saves 2/0/0), Str 16 Dex 14 Con 14
    // Int 10 Wis 12 Cha 10, 12 hit points; the granted feat 3.
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectAbilityIncrease", vec![2, 4]),
            pc(),
            0.0,
        ),
        set(0, call("GetAbilityScore", vec![pc(), E::I(2)])),
        set(1, call("GetAbilityModifier", vec![E::I(2), pc()])),
        set(2, call("GetMaxHitPoints", vec![pc()])),
        set(3, call("GetFortitudeSavingThrow", vec![pc()])),
        set(4, call("GetReflexSavingThrow", vec![pc()])),
        set(5, call("GetWillSavingThrow", vec![pc()])),
        set(6, call("GetAC", vec![pc()])),
        set(7, call("GetHasFeat", vec![E::I(3), pc()])),
        set(8, call("GetHasFeat", vec![E::I(4), pc()])),
        set(9, call("GetAbilityScore", vec![tag("SYN_DOOR"), E::I(0)])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(18));
    assert_eq!(num(&world, "n1"), Some(4));
    assert_eq!(
        num(&world, "n2"),
        Some(12 + 2),
        "Con +2 modifier x 1 hit die"
    );
    assert_eq!(num(&world, "n3"), Some(2 + 4));
    assert_eq!(num(&world, "n4"), Some(2));
    assert_eq!(num(&world, "n5"), Some(1));
    assert_eq!(num(&world, "n6"), Some(12));
    assert_eq!(
        num(&world, "n7"),
        Some(1),
        "granted by the class at level 1"
    );
    assert_eq!(num(&world, "n8"), Some(0), "granted at level 3 only");
    assert_eq!(num(&world, "n9"), Some(0));
    let d = world.derived(player()).expect("sheet");
    assert_eq!(d.values.base_attack_bonus, 1);
    // The granted feat and the level-1 pick (ADR-0044).
    assert_eq!(d.feats, 2);
}

#[test]
fn combat_rolls_use_the_derived_view() {
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectAbilityIncrease", vec![0, 4]),
            pc(),
            0.0,
        ),
        apply(PERMANENT, eff("EffectAttackIncrease", vec![2]), pc(), 0.0),
        apply(PERMANENT, eff("EffectDamageIncrease", vec![2]), pc(), 0.0),
        // A dice bonus is counted and adds nothing.
        apply(PERMANENT, eff("EffectDamageIncrease", vec![6]), pc(), 0.0),
        apply(
            PERMANENT,
            eff("EffectACIncrease", vec![3]),
            creature_obj(),
            0.0,
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 1);
    world.force_combat_rolls(&[12, 3]);
    let (events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let r = resolved(&events);
    let (_, roll, bonus, defence, hit, _, damage, _, _) = r[0];
    // 1 + Str 20 (+5) + 2 against 10 + 0 + 0 + 3; 1d4 (3) + 5 + 2.
    assert_eq!(
        (roll, bonus, defence, hit, damage),
        (12, 8, 13, true, Some(10))
    );
    let (bm, dm, dmg) = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::AttackResolved {
                bonus_modifiers,
                defence_modifiers,
                damage,
                ..
            } => Some((
                bonus_modifiers.clone(),
                defence_modifiers.clone(),
                damage.clone(),
            )),
            _ => None,
        })
        .expect("resolved");
    let pairs = |m: &[cotoroid_protocol::Modifier]| {
        m.iter().map(|m| (m.source, m.value)).collect::<Vec<_>>()
    };
    assert_eq!(
        pairs(&bm),
        vec![
            (ModifierSource::BaseAttackBonus, 1),
            (ModifierSource::Strength, 5),
            (ModifierSource::Effect, 2)
        ]
    );
    assert_eq!(
        pairs(&dm),
        vec![
            (ModifierSource::DefenceBase, 10),
            (ModifierSource::Dexterity, 0),
            (ModifierSource::ClassDefence, 0),
            (ModifierSource::Effect, 3)
        ]
    );
    assert_eq!(
        pairs(&dmg.expect("damage").modifiers),
        vec![(ModifierSource::Strength, 5), (ModifierSource::Effect, 2)]
    );
    assert_eq!(world.effect_stats().damage_bonus_dice, 1);
}

#[test]
fn saving_throws_roll_the_combat_dice_with_the_d20_rules() {
    let body = vec![
        set(0, call("WillSave", vec![pc(), E::I(15)])),
        set(1, call("FortitudeSave", vec![pc(), E::I(20)])),
        set(2, call("ReflexSave", vec![pc(), E::I(0)])),
        set(3, call("WillSave", vec![pc(), E::I(99)])),
        set(
            4,
            call("GetReflexAdjustedDamage", vec![E::I(21), pc(), E::I(10)]),
        ),
        set(
            5,
            call("GetReflexAdjustedDamage", vec![E::I(21), pc(), E::I(30)]),
        ),
        apply(
            PERMANENT,
            eff("EffectSavingThrowIncrease", vec![3, 5, 8]),
            pc(),
            0.0,
        ),
        set(6, call("WillSave", vec![pc(), E::I(10), E::I(8)])),
        set(7, call("WillSave", vec![pc(), E::I(10)])),
        set(8, call("WillSave", vec![tag("SYN_DOOR"), E::I(1)])),
    ];
    let m = with_load(base(), body);
    let mut world = load(&m, 0);
    world.force_combat_rolls(&[14, 15, 1, 20, 8, 5, 4, 4]);
    let events = idle(&mut world, 2);
    // Will 0 + Wis 1; Fortitude 2 + Con 2; Reflex 0 + Dex 2.
    assert_eq!(num(&world, "n0"), Some(1), "14 + 1 >= 15");
    assert_eq!(num(&world, "n1"), Some(0), "15 + 4 < 20");
    assert_eq!(
        num(&world, "n2"),
        Some(1),
        "a natural 1 can succeed: 1 + 2 >= 0"
    );
    assert_eq!(
        num(&world, "n3"),
        Some(0),
        "a natural 20 can fail: 20 + 1 < 99"
    );
    assert_eq!(num(&world, "n4"), Some(10), "a save halves, rounded down");
    assert_eq!(num(&world, "n5"), Some(21));
    assert_eq!(
        num(&world, "n6"),
        Some(1),
        "the fear bonus counts against fear"
    );
    assert_eq!(num(&world, "n7"), Some(0), "but not against no type");
    assert_eq!(num(&world, "n8"), Some(0), "a door fails without a roll");
    assert_eq!(world.combat_draws(), 8);
    let rolls: Vec<(SaveKind, Option<u32>, i32, SaveResult)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SavingThrowRolled {
                save,
                roll,
                bonus,
                result,
                ..
            } => Some((*save, *roll, *bonus, *result)),
            _ => None,
        })
        .collect();
    assert_eq!(rolls.len(), 8);
    assert_eq!(
        rolls[0],
        (SaveKind::Will, Some(14), 1, SaveResult::Succeeded)
    );
    assert_eq!(
        rolls[6],
        (SaveKind::Will, Some(4), 6, SaveResult::Succeeded)
    );
    let first = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::SavingThrowRolled { modifiers, .. } => Some(modifiers.clone()),
            _ => None,
        })
        .expect("a save");
    assert_eq!(
        first
            .iter()
            .map(|m| (m.source, m.value))
            .collect::<Vec<_>>(),
        vec![(ModifierSource::ClassSave, 0), (ModifierSource::Wisdom, 1)]
    );
}

#[test]
fn experience_is_given_set_read_and_a_level_is_only_pending() {
    let body = vec![
        d("GiveXPToCreature", vec![pc(), E::I(1500)]),
        d("GiveXPToCreature", vec![creature_obj(), E::I(20)]),
        d("GiveXPToCreature", vec![tag("SYN_DOOR"), E::I(20)]),
        d("SetXP", vec![creature_obj(), E::I(-5)]),
        set(0, call("GetXP", vec![creature_obj()])),
        d("GiveXPToCreature", vec![creature_obj(), E::I(90)]),
        d("GiveXPToCreature", vec![creature_obj(), E::I(-200)]),
        set(1, call("GetXP", vec![creature_obj()])),
        d("SetXP", vec![creature_obj(), E::I(100)]),
        set(2, call("GetXP", vec![creature_obj()])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 2);
    assert_eq!(
        world.sheet(player()).expect("sheet").progression.experience,
        1500
    );
    // Experience never decreases: the set to -5, the add of
    // -200 and the set to 100 (below 110) are rejected.
    assert_eq!(num(&world, "n0"), Some(20));
    assert_eq!(num(&world, "n1"), Some(110));
    assert_eq!(num(&world, "n2"), Some(110));
    // The player reached level 2's threshold: pending, still level 1.
    let player_change = events.iter().find_map(|e| match e {
        CoreEvent::ExperienceChanged {
            creature,
            experience,
            change,
            level_pending,
            ..
        } if *creature == player() => Some((*experience, *change, *level_pending)),
        _ => None,
    });
    assert_eq!(player_change, Some((1500, 1500, true)));
    assert_eq!(world.sheet(player()).expect("sheet").hit_dice(), 1);
    let s = world.effect_stats();
    assert_eq!((s.xp_calls, s.xp_set_calls, s.xp_no_creature), (4, 2, 1));
    assert_eq!((s.xp_given, s.xp_to_player), (1500 + 20 + 90, 1500));
}

fn feat_entry(n: u16) -> Struct {
    let mut s = Struct::new(1);
    s.push("Feat", Value::Word(n));
    s
}

fn rank_entry(n: u8) -> Struct {
    let mut s = Struct::new(0);
    s.push("Rank", Value::Byte(n));
    s
}

#[test]
fn feats_and_skills_come_from_the_template() {
    let mut m = base();
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(vec![feat_entry(1), feat_entry(4)]),
    );
    m.set(
        "syn_c.utc",
        "SkillList",
        Value::List(vec![rank_entry(2), rank_entry(0), rank_entry(1)]),
    );
    m.set("syn_c.utc", "Dex", Value::Byte(16));
    m.set("syn_c.utc", "willbonus", Value::Short(2));
    m.set("syn_c.utc", "NaturalAC", Value::Byte(1));
    let body = vec![
        set(0, call("GetHasFeat", vec![E::I(4), creature_obj()])),
        set(1, call("GetHasFeat", vec![E::I(2), creature_obj()])),
        set(2, call("GetSkillRank", vec![E::I(0), creature_obj()])),
        set(3, call("GetSkillRank", vec![E::I(1), creature_obj()])),
        set(4, call("GetSkillRank", vec![E::I(7), creature_obj()])),
        set(5, call("GetHasSkill", vec![E::I(1), creature_obj()])),
        apply(
            PERMANENT,
            eff("EffectSkillIncrease", vec![1, 3]),
            creature_obj(),
            0.0,
        ),
        set(6, call("GetSkillRank", vec![E::I(1), creature_obj()])),
        set(7, call("GetWillSavingThrow", vec![creature_obj()])),
        set(8, call("GetAC", vec![creature_obj()])),
        set(9, call("GetSkillRank", vec![E::I(0), tag("SYN_DOOR")])),
    ];
    let mut world = load(&with_load(m, body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(1));
    assert_eq!(num(&world, "n1"), Some(0));
    assert_eq!(num(&world, "n2"), Some(2), "2 ranks + Int 10");
    assert_eq!(
        num(&world, "n3"),
        Some(0),
        "needs training and has no ranks"
    );
    assert_eq!(num(&world, "n4"), Some(-1), "no such skill");
    assert_eq!(num(&world, "n5"), Some(0), "no ranks");
    assert_eq!(num(&world, "n6"), Some(0), "an effect does not train it");
    assert_eq!(
        num(&world, "n7"),
        Some(2),
        "no class, Wis 10, the template's 2; feat 1 (Advanced Jedi Defense) gives no save"
    );
    assert_eq!(num(&world, "n8"), Some(10 + 3 + 1), "natural armour");
    assert_eq!(num(&world, "n9"), Some(-1));
    assert!(world.has_feat(creature(), 1));
}

/// ADR-0026 amendment 36 (provisional).
#[test]
fn a_skill_that_needs_no_training_is_had_without_ranks() {
    let body = vec![
        set(0, call("GetHasSkill", vec![E::I(0), creature_obj()])),
        set(1, call("GetHasSkill", vec![E::I(1), creature_obj()])),
        set(2, call("GetHasSkill", vec![E::I(7), creature_obj()])),
        set(3, call("GetHasSkill", vec![E::I(0), tag("SYN_DOOR")])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(
        world.sheet(creature()).expect("sheet").progression.ranks(0),
        0,
        "no ranks"
    );
    assert_eq!(num(&world, "n0"), Some(1), "usable untrained");
    assert_eq!(num(&world, "n1"), Some(0), "needs training");
    assert_eq!(num(&world, "n2"), Some(0), "no such skill");
    assert_eq!(num(&world, "n3"), Some(0), "not a creature");
}

/// KotOR II's Stealth is also had through a tier of
/// Force Camouflage or the Personal Cloaking Shield.
#[test]
fn kotor_two_has_stealth_through_its_powers_and_feat() {
    let has = |game: cotoroid_resources::GameId, power: Option<i32>, feat: Option<i32>| {
        let body = vec![set(0, call("GetHasSkill", vec![E::I(4), creature_obj()]))];
        let mut world = load(&with_load(base(), body), 0);
        world.set_game_for_test(game);
        world.test_edit_sheet(creature(), |s| {
            s.progression.powers.extend(power);
            s.progression.feats.extend(feat);
        });
        idle(&mut world, 2);
        num(&world, "n0")
    };
    use cotoroid_resources::GameId::{K1, K2};
    assert_eq!(has(K2, None, None), Some(0));
    assert_eq!(has(K2, Some(157), None), Some(1));
    assert_eq!(has(K2, None, Some(201)), Some(1));
    assert_eq!(has(K1, Some(157), Some(201)), Some(0));
}

#[test]
fn a_state_effect_holds_movement_and_the_queue_but_not_a_round_in_progress() {
    let body = vec![apply(PERMANENT, eff("EffectParalyze", vec![]), pc(), 0.0)];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 1);
    assert!(world.is_debilitated(player()));
    assert_eq!(
        world
            .derived(player())
            .expect("sheet")
            .values
            .defence
            .dexterity,
        0
    );
    let start = world.placement(player()).expect("placed").0;
    let target = Position::new(start.x_mm, start.y_mm + 3_000, start.z_mm);
    world.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target,
        },
    )]);
    idle(&mut world, 20);
    assert_eq!(world.placement(player()).expect("placed").0, start);
    let id = world.effects_of(player())[0].id;
    assert_eq!(world.test_remove_effect(player(), id), 1);
    idle(&mut world, 5);
    assert_ne!(world.placement(player()).expect("placed").0, start);

    // A round in progress finishes; the next does not start.
    let mut world = load(&base(), 0);
    world.force_combat_rolls(&[15, 3, 15, 3]);
    world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    world.test_apply_effect(
        player(),
        EffectKind::State(cotoroid_core::effects::StateKind::Stunned),
        EffectDuration::Permanent,
        0,
        None,
    );
    let events = idle(&mut world, 400);
    assert_eq!(damaged(&events).len(), 1, "the started round lands its hit");
    assert!(resolved(&events).is_empty(), "no new round starts");
}

#[test]
fn spent_temporary_hit_points_end_their_whole_link() {
    for (damage, abilities_after) in [(10, 0), (15, 0), (9, 4)] {
        let body = vec![apply(
            PERMANENT,
            call(
                "EffectLinkEffects",
                vec![
                    eff("EffectTemporaryHitpoints", vec![10]),
                    call(
                        "EffectLinkEffects",
                        vec![
                            eff("EffectAbilityIncrease", vec![0, 4]),
                            eff("EffectAbilityIncrease", vec![1, 4]),
                        ],
                    ),
                ],
            ),
            creature_obj(),
            0.0,
        )];
        let mut world = load(&with_load(base(), body), 0);
        idle(&mut world, 1);
        let before = world.derived(creature()).expect("sheet").values.abilities;
        world.test_apply_effect(
            creature(),
            EffectKind::Damage {
                amount: damage,
                damage_type: 8,
                power: 0,
            },
            EffectDuration::Instant,
            0,
            None,
        );
        idle(&mut world, 10);
        let after = world.derived(creature()).expect("sheet").values.abilities;
        assert_eq!(
            (before.str - after.str, before.dex - after.dex),
            (4 - abilities_after, 4 - abilities_after),
            "damage {damage}"
        );
        if abilities_after == 0 {
            assert!(world.effects_of(creature()).is_empty(), "damage {damage}");
        }
    }
}

#[test]
fn temporary_hit_points_are_spent_first_and_taken_back_at_expiry() {
    let body = vec![
        apply(
            TEMPORARY,
            eff("EffectTemporaryHitpoints", vec![5]),
            creature_obj(),
            2.0,
        ),
        set(0, call("GetCurrentHitPoints", vec![creature_obj()])),
        apply(INSTANT, eff("EffectDamage", vec![3]), creature_obj(), 0.0),
        set(1, call("GetCurrentHitPoints", vec![creature_obj()])),
        apply(
            TEMPORARY,
            eff("EffectTemporaryHitpoints", vec![4]),
            creature_obj(),
            1.0,
        ),
        set(2, call("GetCurrentHitPoints", vec![creature_obj()])),
        apply(INSTANT, eff("EffectDamage", vec![3]), creature_obj(), 0.0),
        set(3, call("GetCurrentHitPoints", vec![creature_obj()])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 1);
    assert_eq!(num(&world, "n0"), Some(25));
    assert_eq!(num(&world, "n1"), Some(22));
    assert_eq!(num(&world, "n2"), Some(26));
    assert_eq!(num(&world, "n3"), Some(23));
    // The first pool (2 left) was spent, the second gave 1.
    assert_eq!(
        removed(&events),
        vec![(1, Tag::TemporaryHitPoints, EffectEnd::Depleted)]
    );
    assert_eq!(
        world
            .derived(creature())
            .expect("sheet")
            .temporary_hit_points,
        3
    );
    let events = idle(&mut world, 60);
    assert_eq!(
        removed(&events),
        vec![(61, Tag::TemporaryHitPoints, EffectEnd::Expired)]
    );
    assert_eq!(hp(&world, creature()), 20);
}

/// The distance the player covers in one tick well after the start-up ramp
/// (13 ticks, ramp 12), with `body` applied; run gait (a path).
fn steady_run_step(body: Vec<St>) -> i64 {
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 1);
    let start = world.placement(player()).expect("placed").0;
    world.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(start.x_mm, start.y_mm + 3_000, start.z_mm),
        },
    )]);
    for _ in 0..13 {
        world.step(&[]);
    }
    let before = world.placement(player()).expect("placed").0;
    world.step(&[]);
    let after = world.placement(player()).expect("placed").0;
    assert!(after.y_mm < start.y_mm + 3_000, "still walking");
    after.y_mm - before.y_mm
}

#[test]
fn speed_effects_scale_movement() {
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectMovementSpeedDecrease", vec![50]),
            pc(),
            0.0,
        ),
        apply(
            PERMANENT,
            eff("EffectMovementSpeedDecrease", vec![150]),
            pc(),
            0.0,
        ),
    ];
    let mut world = load(&with_load(base(), body.clone()), 0);
    idle(&mut world, 1);
    assert_eq!(
        world.effects_of(player()).len(),
        1,
        "150 or more deletes it"
    );
    // The first tick is on the start-up ramp (1/12 of the speed, rounded up):
    // 37 mm at 50% of 75 is 4 mm.
    let start = world.placement(player()).expect("placed").0;
    world.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(start.x_mm, start.y_mm + 3_000, start.z_mm),
        },
    )]);
    let after = world.placement(player()).expect("placed").0;
    assert_eq!(after.y_mm - start.y_mm, 4);
    assert_eq!(world.derived(player()).expect("sheet").speed_percent, 50);
    // At full ramp the step is half the run speed.
    assert_eq!(
        steady_run_step(body),
        cotoroid_core::PLAYER_SPEED_MM_PER_TICK / 2
    );
}

#[test]
fn a_speed_increase_is_capped_at_one_and_a_half_times() {
    // `EffectMovementSpeedIncrease(300)` is a speed of 300%; the cap is 150%
    let body = vec![apply(
        PERMANENT,
        eff("EffectMovementSpeedIncrease", vec![300]),
        pc(),
        0.0,
    )];
    let mut world = load(&with_load(base(), body.clone()), 0);
    idle(&mut world, 1);
    let d = world.derived(player()).expect("sheet");
    assert_eq!(d.speed_percent, 150, "capped, not 300");
    assert_eq!(
        steady_run_step(body),
        cotoroid_core::PLAYER_SPEED_MM_PER_TICK * 3 / 2
    );
}

#[test]
fn a_big_decrease_is_floored_at_an_eighth_and_a_run_keeps_one_metre_a_second() {
    // 99% removed is 1% of the speed; the multiplier floor is 0.125 and the
    // run floor 1.0 m/s = 17 mm per tick.
    let body = vec![apply(
        PERMANENT,
        eff("EffectMovementSpeedDecrease", vec![99]),
        pc(),
        0.0,
    )];
    let mut world = load(&with_load(base(), body.clone()), 0);
    idle(&mut world, 1);
    assert_eq!(world.derived(player()).expect("sheet").speed_percent, 12);
    assert_eq!(steady_run_step(body), cotoroid_core::RUN_FLOOR_MM_PER_TICK);
}

fn scenario() -> TestModule {
    with_load(
        base(),
        vec![
            apply(
                TEMPORARY,
                eff("EffectAbilityIncrease", vec![0, 2]),
                pc(),
                2.0,
            ),
            apply(
                PERMANENT,
                eff("EffectACIncrease", vec![3]),
                creature_obj(),
                0.0,
            ),
            apply(TEMPORARY, eff("EffectStunned", vec![]), creature_obj(), 0.5),
            set(0, call("WillSave", vec![pc(), E::I(12)])),
            d("GiveXPToCreature", vec![pc(), E::I(50)]),
        ],
    )
}

#[test]
fn the_same_seed_gives_the_same_effects_events_and_rolls() {
    let run = |seed| {
        let mut world = load(&scenario(), seed);
        let mut events = idle(&mut world, 5);
        events.extend(
            world
                .step(&[cmd(1, attack(creature(), QueueMode::Replace))])
                .0,
        );
        events.extend(idle(&mut world, 400));
        (events, world.saved_effects())
    };
    assert_eq!(run(3), run(3));
}

#[test]
fn effect_state_round_trips_through_serde_and_resumes_the_same() {
    let mut world = load(&scenario(), 0);
    idle(&mut world, 10);
    let saved = world.saved_effects();
    let json = serde_json::to_string(&saved).expect("json");
    let back: SavedEffects = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, saved);
    let mut other = world.clone();
    assert_eq!(other.restore_effects(back), 0);
    assert_eq!(other.saved_effects(), saved);
    for _ in 0..200 {
        assert_eq!(world.step(&[]), other.step(&[]));
    }
    // A sheet with its progression round-trips too.
    let sheet = world.sheet(player()).expect("sheet").clone();
    let back: cotoroid_core::CreatureSheet =
        serde_json::from_str(&serde_json::to_string(&sheet).expect("json")).expect("parses");
    assert_eq!(back, sheet);
}

/// Gives the template one level of the synthetic Force class (row 1, Force
/// die 6), so the creature is a Force user and its Force points are kept
/// when the module settles them.
fn force_class(m: &mut TestModule, file: &str) {
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    m.set(file, "ClassList", Value::List(vec![class]));
}
