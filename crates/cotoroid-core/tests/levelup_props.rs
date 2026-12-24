// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests of level-up (ADR-0026 amendment 1): random sequences of
//! `LevelUp` commands with random choices never panic, a refused command
//! leaves the sheet unchanged, an accepted one adds exactly one level and
//! never lowers the hit points, and the same sequence gives the same sheet
//! twice. No game content.

use crate::combat_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    AbilityScores, CreatureSheet, LoadOptions, PlayerSpec, World, load_module_with_player,
};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, LevelUpChoices};
use proptest::prelude::*;

use combat_common::{cmd, module, outcome, player};

fn world(xp: i32, classes: &[&str], constitution: i32) -> World {
    let mut world = load_module_with_player(
        &module().manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
            appearance: Some(0),
            abilities: Some(AbilityScores::from_array([
                10,
                10,
                constitution,
                14,
                10,
                10,
            ])),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world;
    world.force_experience(1, player(), xp);
    world.step(&[]);
    world
}

fn sheet(world: &World) -> CreatureSheet {
    world.sheet(player()).expect("sheet").clone()
}

fn arb_choices() -> impl Strategy<Value = LevelUpChoices> {
    (
        proptest::option::of(-1i32..4),
        proptest::collection::vec((-1i32..5, 0u32..9), 0..4),
        proptest::collection::vec(-1i32..7, 0..4),
        proptest::collection::vec(-1i32..4, 0..3),
        any::<bool>(),
        proptest::collection::vec((0u8..7, 0u32..3), 0..3),
    )
        .prop_map(
            |(class, skills, feats, powers, fill_automatic, abilities)| LevelUpChoices {
                class,
                skills,
                feats,
                powers,
                fill_automatic,
                abilities,
            },
        )
}

fn run(xp: i32, classes: &[&str], attempts: &[LevelUpChoices]) -> (CreatureSheet, Vec<bool>) {
    let mut world = world(xp, classes, 12);
    let mut results = Vec::new();
    for (i, c) in attempts.iter().enumerate() {
        let before = sheet(&world);
        let id = u64::try_from(i).unwrap_or(0) + 10;
        let (events, _) = world.step(&[cmd(
            id,
            CoreCommand::LevelUp {
                actor: player(),
                choices: c.clone(),
            },
        )]);
        let accepted = matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. }));
        let after = sheet(&world);
        let gained = events
            .iter()
            .filter(|e| matches!(e, CoreEvent::LevelGained { .. }))
            .count();
        assert_eq!(gained, usize::from(accepted));
        if accepted {
            assert_eq!(after.hit_dice(), before.hit_dice() + 1);
            assert!(after.max_hit_points > before.max_hit_points);
            assert!(after.hit_points > before.hit_points);
            assert!(after.progression.skill_points >= 0);
            assert!(after.progression.feat_picks.iter().all(|p| *p >= 0));
            assert!(after.progression.power_picks >= 0);
            assert!(after.progression.skills.iter().all(|r| *r >= 0));
            assert!(after.classes.len() <= 3);
            // Feats and powers never repeat.
            let mut feats = after.progression.feats.clone();
            feats.sort_unstable();
            feats.dedup();
            assert_eq!(feats.len(), after.progression.feats.len());
            let mut powers = after.progression.powers.clone();
            powers.sort_unstable();
            powers.dedup();
            assert_eq!(powers.len(), after.progression.powers.len());
        } else {
            assert_eq!(after, before, "a refused level changed the sheet");
        }
        results.push(accepted);
    }
    (sheet(&world), results)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_level_up_sequences_hold_the_invariants_and_are_deterministic(
        xp in 0i32..20_000,
        class in prop::sample::select(vec!["alpha:1", "beta:1", "gamma:1", "beta:2", "alpha:3"]),
        attempts in proptest::collection::vec(arb_choices(), 1..6),
    ) {
        let first = run(xp, &[class], &attempts);
        let second = run(xp, &[class], &attempts);
        prop_assert_eq!(first, second);
    }
}

#[test]
fn a_level_never_lowers_the_hit_points() {
    // Constitution -20 is a modifier of -15: Beta's die of 8 would give
    // -7. The sheet gains 1.
    let mut world = world(1000, &["beta:1"], -20);
    let before = sheet(&world);
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::LevelUp {
            actor: player(),
            choices: LevelUpChoices::default(),
        },
    )]);
    let gained = events.iter().find_map(|e| match e {
        CoreEvent::LevelGained { hit_points, .. } => Some(*hit_points),
        _ => None,
    });
    assert_eq!(gained, Some(1));
    let after = sheet(&world);
    assert_eq!(after.max_hit_points, before.max_hit_points + 1);
    assert_eq!(world.level_up_stats().hit_point_floor, 1);
}
