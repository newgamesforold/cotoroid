// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules on the
//! synthetic combat module: the combat modes' defence penalty, a linked
//! group's expiry, what a held creature does, a confusion that holds like a
//! state, the immunity table, instant and expiring effects, and the effect
//! iterator. Hand-built scripts and models; no game content.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::combat::rounds::mode_values;
use cotoroid_core::effects::StateKind;
use cotoroid_core::effects::pose::{CONFUSED_CLIP, PARALYZED_CLIP, SLEEP_CLIP};
use cotoroid_core::effects::rules::immunities_blocking;
use cotoroid_core::{EffectKind, World};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    AttackMode, CoreCommand, CoreEvent, EffectDuration, EffectEnd, EntityId, Position,
};

use combat_common::*;
use scripts_common::{E, St, TestModule, call, d, s, tag};

const TEMPORARY: i32 = 1;
const PERMANENT: i32 = 2;

#[test]
fn a_modes_defence_penalty_is_fixed_by_rank_and_never_a_running_total() {
    let k1 = &cotoroid_resources::GameId::K1.traits().combat;
    // Flurry and Rapid Shot: -4, -2, -1 by rank (which
    // summarises as "4"); Critical Strike and Sniper Shot -5
    // at every rank; the damage trades carry none.
    for mode in [AttackMode::Flurry, AttackMode::RapidShot] {
        let got: Vec<i32> = (1..=3).map(|r| mode_values(k1, mode, r).defence).collect();
        assert_eq!(got, vec![-4, -2, -1], "{mode:?}");
    }
    for mode in [AttackMode::CriticalStrike, AttackMode::SniperShot] {
        let got: Vec<i32> = (1..=3).map(|r| mode_values(k1, mode, r).defence).collect();
        assert_eq!(got, vec![-5, -5, -5], "{mode:?}");
    }
    assert_eq!(mode_values(k1, AttackMode::PowerAttack, 1).defence, 0);
    // The penalty is read from the round in progress each time it is asked
    // (`mode_defence`), never stored, so two rounds cannot add up and it is
    // gone when the round ends (the world-level check is
    // `flurry_adds_an_attack_and_costs_attack_and_defence_for_one_round`).
}

// ---- helpers ----------------------------------------------------------------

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

fn apply(duration: i32, effect: E, target: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, target, E::F(seconds)],
    )
}

fn eff(name: &'static str, args: Vec<i32>) -> E {
    call(name, args.into_iter().map(E::I).collect())
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn removed(events: &[CoreEvent]) -> Vec<(u64, EffectEnd)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved { tick, reason, .. } => Some((tick.0, *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_temporary_linked_group_expires_together() {
    let body = vec![apply(
        TEMPORARY,
        call(
            "EffectLinkEffects",
            vec![
                eff("EffectAttackIncrease", vec![2]),
                eff("EffectAbilityIncrease", vec![0, 2]),
            ],
        ),
        tag("SYN_CREATURE"),
        1.0,
    )];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    assert!(removed(&first).is_empty());
    let list = world.effects_of(creature()).to_vec();
    assert_eq!(list.len(), 2);
    assert!(list[0].link.is_some() && list[0].link == list[1].link);
    let later = idle(&mut world, 120);
    let gone = removed(&later);
    assert_eq!(gone.len(), 2, "{gone:?}");
    assert_eq!(gone[0].0, gone[1].0, "in the same tick");
    assert!(gone.iter().all(|(_, r)| *r == EffectEnd::Expired));
    assert!(world.effects_of(creature()).is_empty());
}

#[test]
fn a_state_is_refused_by_its_immunity_before_anything_is_rolled_and_a_cutscene_variant_never_is() {
    for (state, immunity) in [
        (StateKind::Paralyze, vec!["IMMUNITY_TYPE_PARALYSIS"]),
        (
            StateKind::Stunned,
            vec!["IMMUNITY_TYPE_STUN", "IMMUNITY_TYPE_MIND_SPELLS"],
        ),
        // Mind immunity stops sleep too.
        (
            StateKind::Sleep,
            vec!["IMMUNITY_TYPE_SLEEP", "IMMUNITY_TYPE_MIND_SPELLS"],
        ),
        (
            StateKind::Horrified,
            vec!["IMMUNITY_TYPE_FEAR", "IMMUNITY_TYPE_MIND_SPELLS"],
        ),
    ] {
        let named: Vec<&str> = immunities_blocking(&EffectKind::State(state))
            .iter()
            .map(|(n, _)| *n)
            .collect();
        assert_eq!(named, immunity, "{state:?}");
    }
    for state in [
        StateKind::CutSceneParalyze,
        StateKind::CutSceneStunned,
        StateKind::CutSceneHorrified,
    ] {
        assert!(
            immunities_blocking(&EffectKind::State(state)).is_empty(),
            "{state:?}"
        );
    }
}

#[test]
fn a_confused_creature_stops_attacking_and_stays_put() {
    let mut world = load(&module(), 0);
    world.force_combat_rolls(&[15, 3, 15, 3]);
    world.step(&[cmd(
        1,
        attack(creature(), cotoroid_protocol::QueueMode::Replace),
    )]);
    world
        .test_apply_effect(
            player(),
            EffectKind::Confused,
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    let events = idle(&mut world, 400);
    // The round in progress finishes (it is committed); no new one starts and
    // nothing is aimed at a friend.
    assert_eq!(damaged(&events).len(), 1, "the started round lands its hit");
    assert!(resolved(&events).is_empty(), "no new round starts");
    assert!(world.is_confused(player()));

    // It does not walk either.
    let start = world.placement(player()).expect("placed").0;
    let target = Position::new(start.x_mm, start.y_mm + 3_000, start.z_mm);
    world.step(&[cmd(
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target,
        },
    )]);
    idle(&mut world, 20);
    assert_eq!(world.placement(player()).expect("placed").0, start);

    // Lifted, it moves again.
    let id = world.effects_of(player())[0].id;
    assert_eq!(world.test_remove_effect(player(), id), 1);
    idle(&mut world, 5);
    assert_ne!(world.placement(player()).expect("placed").0, start);
}

#[test]
fn a_confusion_holds_actions_but_is_not_a_debilitating_state() {
    let mut world = load(&module(), 0);
    world.step(&[]);
    assert!(world.effects_of(creature()).is_empty());
    world
        .test_apply_effect(
            creature(),
            EffectKind::Confused,
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    assert!(world.is_confused(creature()));
    assert!(
        !world.is_debilitated(creature()),
        "`GetIsDebilitated` answers for the states"
    );
}

fn confused_model(clips: &[&str]) -> Vec<u8> {
    let mut m = SyntheticModel::new("syn_mc");
    let mut names = vec!["g8a1", "g8d1", "g8g1", "die"];
    names.extend_from_slice(clips);
    for name in names {
        m.animations.push(SynAnimation {
            name: name.to_owned(),
            length: 1.0,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.build().0
}

fn pose_world(clips: &[&str]) -> World {
    let mut m = module();
    m.file("syn_mc.mdl", confused_model(clips));
    let mut w = load(&m, 0);
    w.step(&[]);
    w
}

fn clip_cues(events: &[CoreEvent], who: EntityId) -> Vec<(String, bool, Option<u64>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                animation,
                looping,
                ticks,
                ..
            } if *entity == who => Some((animation.clone(), *looping, *ticks)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_confused_creature_shows_a_confused_posture_and_the_next_posture_follows() {
    let mut world = pose_world(&[CONFUSED_CLIP, PARALYZED_CLIP, SLEEP_CLIP]);
    world.test_take_events();
    let confusion = world
        .test_apply_effect(
            creature(),
            EffectKind::Confused,
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    let events = world.test_take_events();
    assert_eq!(
        clip_cues(&events, creature()),
        vec![("confused".to_owned(), true, None)]
    );
    assert_eq!(world.held_pose(creature()), Some("confused"));

    // A state effect outranks it; when the state ends the confusion's
    // posture returns, and when that ends the pose ends.
    let sleep = world
        .test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Sleep),
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    let events = world.test_take_events();
    assert_eq!(
        clip_cues(&events, creature()),
        vec![("sleep".to_owned(), true, None)]
    );
    assert_eq!(world.test_remove_effect(creature(), sleep), 1);
    let events = world.test_take_events();
    assert_eq!(
        clip_cues(&events, creature()),
        vec![("confused".to_owned(), true, None)]
    );
    assert_eq!(world.test_remove_effect(creature(), confusion), 1);
    let events = world.test_take_events();
    assert_eq!(
        clip_cues(&events, creature()),
        vec![("confused".to_owned(), false, Some(0))]
    );
    assert_eq!(world.held_pose(creature()), None);
}

#[test]
fn a_model_without_the_confused_clip_uses_the_generic_held_pose() {
    let mut world = pose_world(&[PARALYZED_CLIP]);
    world
        .test_apply_effect(
            creature(),
            EffectKind::Confused,
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    assert_eq!(world.held_pose(creature()), Some("paralyzed"));
}

#[test]
fn an_instant_effect_acts_and_is_not_kept_and_a_temporary_one_ends_at_its_timestamp() {
    let mut world = load(&module(), 0);
    world.step(&[]);
    let kept = world.test_apply_effect(
        player(),
        EffectKind::Heal { amount: 1 },
        EffectDuration::Instant,
        0,
        None,
    );
    assert!(kept.is_none(), "an instant effect is not kept");
    assert!(world.effects_of(player()).is_empty());

    let t = world.tick().0;
    world
        .test_apply_effect(
            player(),
            EffectKind::AttackIncrease {
                amount: 1,
                modifier_type: 0,
            },
            EffectDuration::Temporary,
            30,
            None,
        )
        .expect("kept");
    assert_eq!(world.effects_of(player())[0].expires, Some(t + 30));
    let mut gone_at = None;
    for _ in 0..40 {
        let (events, _) = world.step(&[]);
        if gone_at.is_none() && !removed(&events).is_empty() {
            gone_at = Some(world.tick().0);
        }
    }
    assert_eq!(gone_at, Some(t + 30), "removed when the clock reaches it");
}

#[test]
fn removing_the_effect_just_returned_passes_over_the_adjacent_one() {
    // List: attack, skill, ability. GetFirstEffect returns the first; it is
    // removed; the later ones shift down and GetNextEffect gives the one
    // after the one that moved into the removed position.
    let body = vec![
        apply(
            PERMANENT,
            eff("EffectAttackIncrease", vec![1]),
            tag("SYN_CREATURE"),
            0.0,
        ),
        apply(
            PERMANENT,
            eff("EffectSkillIncrease", vec![0, 1]),
            tag("SYN_CREATURE"),
            0.0,
        ),
        apply(
            PERMANENT,
            eff("EffectAbilityIncrease", vec![0, 1]),
            tag("SYN_CREATURE"),
            0.0,
        ),
        St::Local(call("GetFirstEffect", vec![tag("SYN_CREATURE")])),
        d("RemoveEffect", vec![tag("SYN_CREATURE"), E::Var(0)]),
        set(
            0,
            call(
                "GetEffectType",
                vec![call("GetNextEffect", vec![tag("SYN_CREATURE")])],
            ),
        ),
        // The one passed over is still on the list: the first now.
        set(
            1,
            call(
                "GetEffectType",
                vec![call("GetFirstEffect", vec![tag("SYN_CREATURE")])],
            ),
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    // `EFFECT_TYPE_ABILITY_INCREASE` 38, `EFFECT_TYPE_SKILL_INCREASE` 54 in
    // the synthetic declarations.
    assert_eq!(
        num(&world, "n0"),
        Some(38),
        "the skill increase is passed over"
    );
    assert_eq!(num(&world, "n1"), Some(54));
    assert_eq!(world.effects_of(creature()).len(), 2);
}

#[test]
fn droid_stun_is_blocked_by_the_stun_and_dazed_channels() {
    let named: Vec<(&str, i32)> =
        immunities_blocking(&EffectKind::State(StateKind::DroidStun)).to_vec();
    assert_eq!(
        named,
        vec![("IMMUNITY_TYPE_STUN", 12), ("IMMUNITY_TYPE_DAZED", 18)]
    );
    // A plain stun is stopped by its own channel and the mind channel.
    let named: Vec<i32> = immunities_blocking(&EffectKind::State(StateKind::Stunned))
        .iter()
        .map(|(_, f)| *f)
        .collect();
    assert_eq!(named, vec![12, 1]);
}
