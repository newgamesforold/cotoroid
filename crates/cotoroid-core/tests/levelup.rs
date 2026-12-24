// SPDX-License-Identifier: GPL-3.0-or-later

//! Level-up (ADR-0026 amendment 1, `specs/creature.md` section 8) on the
//! synthetic module with the synthetic rules tables of `cotoroid-rules`
//! (see `cotoroid_rules::testing` for the numbers every expectation below
//! was computed from by hand). Every script is compiled by `Ncs::assemble`.
//! Tests that pin a provisional choice say so. No game content.
//!
//! The player is a Beta (class row 1; hit die 8, Force die 6) with
//! Constitution 12 (+1) and Intelligence 14 (+2).

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    AbilityScores, CreatureSheet, LevelUpPolicy, LoadOptions, PlayerSpec, World,
    load_module_with_player,
};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, LevelUpChoices, LevelUpRefusal, RejectReason,
};

use combat_common::{cmd, creature, module, num, outcome, player};
use scripts_common::{E, St, TestModule, call, d, s};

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

fn with_load(mut m: TestModule, body: Vec<St>) -> TestModule {
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn give_xp(amount: i32) -> St {
    d("GiveXPToCreature", vec![pc(), E::I(amount)])
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn spec(classes: &[&str]) -> PlayerSpec {
    PlayerSpec {
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([10, 10, 12, 14, 10, 10])),
        ..PlayerSpec::default()
    }
}

fn load(m: &TestModule, classes: &[&str]) -> World {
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
        &spec(classes),
    )
    .expect("loads")
    .world;
    without_level_one_picks(&mut world);
    world
}

/// Takes the player's level-1 picks (ADR-0044) off again: the
/// level-up arithmetic of this file was computed by hand from a level-1 sheet
/// with no skill ranks and only its granted feats. Feat 0 is the pick the
/// synthetic classes take; the module tests of `creation_fill.rs` pin the
/// picks themselves.
fn without_level_one_picks(world: &mut World) {
    let Some(mut s) = world.sheet(player()).cloned() else {
        return;
    };
    s.progression.skills.clear();
    s.progression.skill_points = 0;
    s.progression.feat_picks = [0, 0];
    s.progression.feats.retain(|f| *f != 0);
    assert_eq!(world.restore_sheets([(player(), s)]), 0);
}

/// A world whose module-load script gives the player `xp`, loaded and
/// stepped twice so the script has run.
fn with_xp(xp: i32, classes: &[&str]) -> World {
    let mut world = load(&with_load(base(), vec![give_xp(xp)]), classes);
    for _ in 0..2 {
        world.step(&[]);
    }
    world
}

fn sheet(world: &World) -> CreatureSheet {
    world.sheet(player()).expect("sheet").clone()
}

fn level_up(world: &mut World, id: u64, choices: LevelUpChoices) -> Vec<CoreEvent> {
    world
        .step(&[cmd(
            id,
            CoreCommand::LevelUp {
                actor: player(),
                choices,
            },
        )])
        .0
}

fn refused(events: &[CoreEvent], id: u64) -> Option<LevelUpRefusal> {
    match outcome(events, id)? {
        CommandOutcome::Rejected(RejectReason::CannotLevelUp(r)) => Some(r),
        _ => None,
    }
}

/// One `LevelGained`, field by field.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Gain {
    /// Class row, class level, level, hit points gained, maximum hit
    /// points, Force points gained, attack bonus change.
    head: [i32; 7],
    saves: [i32; 3],
    skill_points: i32,
    skills: Vec<(i32, u32)>,
    feat_picks: [i32; 2],
    feats: Vec<i32>,
    power_picks: i32,
    powers: Vec<i32>,
    automatic: bool,
}

/// The expected gain: `head` as in [`Gain`].
#[allow(clippy::too_many_arguments)]
fn gain(
    head: [i32; 7],
    saves: [i32; 3],
    skill_points: i32,
    skills: &[(i32, u32)],
    feat_picks: [i32; 2],
    feats: &[i32],
    power_picks: i32,
    powers: &[i32],
    automatic: bool,
) -> Gain {
    Gain {
        head,
        saves,
        skill_points,
        skills: skills.to_vec(),
        feat_picks,
        feats: feats.to_vec(),
        power_picks,
        powers: powers.to_vec(),
        automatic,
    }
}

/// Every `LevelGained`.
fn gains(events: &[CoreEvent]) -> Vec<Gain> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LevelGained {
                class,
                class_level,
                level,
                hit_points,
                max_hit_points,
                force_points,
                attack_bonus,
                saves,
                skill_points,
                skills,
                feat_picks,
                feats,
                power_picks,
                powers,
                automatic,
                ..
            } => Some(Gain {
                head: [
                    *class,
                    *class_level,
                    *level,
                    *hit_points,
                    *max_hit_points,
                    *force_points,
                    *attack_bonus,
                ],
                saves: *saves,
                skill_points: *skill_points,
                skills: skills.clone(),
                feat_picks: *feat_picks,
                feats: feats.clone(),
                power_picks: *power_picks,
                powers: powers.clone(),
                automatic: *automatic,
            }),
            _ => None,
        })
        .collect()
}

fn choices() -> LevelUpChoices {
    LevelUpChoices::default()
}

// ---- experience, pending, taken ------------------------------------------------------

#[test]
fn experience_makes_a_level_pending_and_the_command_takes_it() {
    let mut world = with_xp(1000, &["beta:1"]);
    let before = sheet(&world);
    assert_eq!((before.hit_dice(), before.max_hit_points), (1, 9));
    assert_eq!(before.progression.experience, 1000);
    assert_eq!(world.pending_level(player()), Some(2), "level 2 at 1000");
    // The creature with no sheet-experience change has none pending.
    assert_eq!(world.pending_level(creature()), None);

    // Beta 1 -> 2 by hand: hit die 8 + Constitution 1 = 9; Force die 6;
    // attack 0 -> 1; fortitude 0 -> 0, reflex 2 -> 3, will 2 -> 3; feat 4
    // is granted at class level 2; no feat picks; (skill base 6 + 2) / 2 is
    // 4 points, all spent; one power pick.
    let events = level_up(
        &mut world,
        1,
        LevelUpChoices {
            skills: vec![(1, 4)],
            powers: vec![0],
            ..choices()
        },
    );
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(
        gains(&events),
        vec![gain(
            [1, 2, 2, 9, 18, 6, 1],
            [0, 1, 1],
            4,
            &[(1, 4)],
            [0, 0],
            &[4],
            1,
            &[0],
            false
        )]
    );
    let after = sheet(&world);
    assert_eq!(after.hit_dice(), 2);
    assert_eq!(after.level_by_class(1), 2);
    assert_eq!((after.max_hit_points, after.hit_points), (18, 18));
    assert_eq!((after.max_force_points, after.force_points), (6, 6));
    assert_eq!(after.progression.skills, vec![0, 4]);
    assert!(after.progression.has_feat(4));
    // The powers taken at level-up are in the one known-powers store
    // (ADR-0028), which the casts and `GetHasSpell` read.
    assert_eq!(world.known_level_up_powers(player()), vec![0]);
    assert_eq!(world.known_powers(player()), vec![0]);
    assert!(world.knows_power(player(), 0));
    assert_eq!(after.progression.skill_points, 0);
    assert_eq!(after.progression.power_picks, 0);
    assert_eq!(world.pending_level(player()), None);

    // A second level is refused: nothing pending, nothing changed.
    let events = level_up(&mut world, 2, choices());
    assert_eq!(refused(&events, 2), Some(LevelUpRefusal::NoPendingLevel));
    assert_eq!(sheet(&world), after);
    let stats = world.level_up_stats();
    assert_eq!((stats.taken_by_command, stats.taken_by_policy), (1, 0));
    assert_eq!(stats.commands.get("accepted"), Some(&1));
    assert_eq!(stats.commands.get("rejected:no_pending_level"), Some(&1));
}

#[test]
fn the_content_sees_the_new_level() {
    // The load script gives 1000 XP and, two seconds later, stores what
    // the content's routines answer.
    let body = vec![
        give_xp(1000),
        d(
            "DelayCommand",
            vec![
                E::F(2.0),
                scripts_common::act(vec![
                    set(0, call("GetHitDice", vec![pc()])),
                    set(1, call("GetLevelByClass", vec![E::I(1), pc()])),
                    set(2, call("GetMaxHitPoints", vec![pc()])),
                    set(3, call("GetHasFeat", vec![E::I(4), pc()])),
                    set(4, call("GetMaxForcePoints", vec![pc()])),
                    set(5, call("GetFortitudeSavingThrow", vec![pc()])),
                    set(6, call("GetReflexSavingThrow", vec![pc()])),
                    set(7, call("GetWillSavingThrow", vec![pc()])),
                ]),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), &["beta:1"]);
    world.step(&[]);
    level_up(
        &mut world,
        1,
        LevelUpChoices {
            powers: vec![0],
            fill_automatic: true,
            ..choices()
        },
    );
    for _ in 0..150 {
        world.step(&[]);
    }
    // Hit dice 2, two Beta levels, 18 hit points (the Constitution
    // modifier is the base one), feat 4, 6 Force points; the saves are the
    // class table (fortitude 0, reflex 3, will 3) plus Constitution 1,
    // Dexterity 0 and Wisdom 0.
    assert_eq!(num(&world, "n0"), Some(2));
    assert_eq!(num(&world, "n1"), Some(2));
    assert_eq!(num(&world, "n2"), Some(18));
    assert_eq!(num(&world, "n3"), Some(1));
    assert_eq!(num(&world, "n4"), Some(6));
    assert_eq!(num(&world, "n5"), Some(1));
    assert_eq!(num(&world, "n6"), Some(3));
    assert_eq!(num(&world, "n7"), Some(3));
}

#[test]
fn a_new_class_keeps_unspent_skill_points_but_not_feat_picks() {
    // 3000 XP: level 3 is reached, two levels pending.
    let mut world = with_xp(3000, &["beta:1"]);
    assert_eq!(world.pending_level(player()), Some(3));
    // First level: Alpha (class 0), a new class for the player. Alpha 1 by
    // hand: 10 + 1 hit points, no Force die, attack 0 -> 1, saves
    // 2/0/0, feat 3 granted, one regular feat pick, (2 + 2) / 2 = 2 skill
    // points. Spend one point and the feat pick (feat 0):
    // a feat pick cannot be left while a legal feat remains;
    // a second class is a separate case.
    let unspent = level_up(
        &mut world,
        1,
        LevelUpChoices {
            class: Some(0),
            skills: vec![(0, 1)],
            ..choices()
        },
    );
    assert!(
        gains(&unspent).is_empty(),
        "an unspent feat pick is refused"
    );
    assert_eq!(sheet(&world).hit_dice(), 1);
    let events = level_up(
        &mut world,
        2,
        LevelUpChoices {
            class: Some(0),
            skills: vec![(0, 1)],
            feats: vec![0],
            ..choices()
        },
    );
    assert_eq!(
        gains(&events),
        vec![gain(
            [0, 1, 2, 11, 20, 0, 1],
            [2, 0, 0],
            2,
            &[(0, 1)],
            [1, 0],
            &[3, 0],
            0,
            &[],
            false
        )]
    );
    let mid = sheet(&world);
    assert_eq!(
        mid.classes
            .iter()
            .map(|c| (c.class, c.level))
            .collect::<Vec<_>>(),
        vec![(1, 1), (0, 1)]
    );
    assert_eq!(mid.progression.skill_points, 1, "one point is unspent");
    assert_eq!(
        mid.progression.feat_picks,
        [0, 0],
        "no feat pick carries over"
    );
    // Second level: Alpha 2 (the last class). By hand: 11 hit
    // points, attack 1 -> 2, fortitude 2 -> 3, no new grants, no new feat
    // picks (`aa_reg` is 0 at level 2), 2 more skill points: 3 to spend, 3 spent.
    let events = level_up(
        &mut world,
        3,
        LevelUpChoices {
            skills: vec![(0, 3)],
            ..choices()
        },
    );
    assert_eq!(
        gains(&events),
        vec![gain(
            [0, 2, 3, 11, 31, 0, 1],
            [1, 0, 0],
            2,
            &[(0, 3)],
            [0, 0],
            &[],
            0,
            &[],
            false
        )]
    );
    let after = sheet(&world);
    assert_eq!(after.hit_dice(), 3);
    assert_eq!(after.progression.skills, vec![4]);
    assert_eq!(after.progression.skill_points, 0);
    assert_eq!(after.progression.feat_picks, [0, 0]);
    assert!(after.progression.has_feat(3) && after.progression.has_feat(0));
    assert_eq!(world.pending_level(player()), None);
}

// ---- refusals -------------------------------------------------------------------------

#[test]
fn every_refusal_leaves_the_sheet_unchanged() {
    let mut world = with_xp(1000, &["beta:1"]);
    let before = sheet(&world);
    let cases: Vec<(LevelUpChoices, LevelUpRefusal)> = vec![
        // A class that is not a row; a class a character cannot take
        // (Gamma, `playerclass` 0).
        (
            LevelUpChoices {
                class: Some(99),
                ..choices()
            },
            LevelUpRefusal::BadClass,
        ),
        (
            LevelUpChoices {
                class: Some(-1),
                ..choices()
            },
            LevelUpRefusal::BadClass,
        ),
        (
            LevelUpChoices {
                class: Some(2),
                ..choices()
            },
            LevelUpRefusal::BadClass,
        ),
        // Skill 9 does not exist; six ranks pass the cap of 5; four ranks and
        // a cross-class rank cost 6 of the 5 points.
        (
            LevelUpChoices {
                skills: vec![(9, 1)],
                ..choices()
            },
            LevelUpRefusal::BadSkill,
        ),
        (
            LevelUpChoices {
                skills: vec![(1, 6)],
                ..choices()
            },
            LevelUpRefusal::BadSkill,
        ),
        (
            LevelUpChoices {
                skills: vec![(1, 4), (0, 1)],
                ..choices()
            },
            // 4 + 2 (cross-class) = 6 > 5.
            LevelUpRefusal::NotEnoughSkillPoints,
        ),
        // Beta has no feat pick at level 2.
        (
            LevelUpChoices {
                feats: vec![0],
                ..choices()
            },
            LevelUpRefusal::BadFeat,
        ),
        // Power 2 is not a power (usertype 2); power 0 twice; two powers
        // for one pick; a row that is not there.
        (
            LevelUpChoices {
                powers: vec![2],
                ..choices()
            },
            LevelUpRefusal::BadPower,
        ),
        (
            LevelUpChoices {
                powers: vec![0, 0],
                ..choices()
            },
            LevelUpRefusal::BadPower,
        ),
        (
            LevelUpChoices {
                powers: vec![0, 1],
                ..choices()
            },
            LevelUpRefusal::BadPower,
        ),
        (
            LevelUpChoices {
                powers: vec![-4],
                ..choices()
            },
            LevelUpRefusal::BadPower,
        ),
    ];
    for (i, (c, why)) in cases.into_iter().enumerate() {
        let id = 10 + u64::try_from(i).unwrap_or(0);
        let events = level_up(&mut world, id, c.clone());
        assert_eq!(refused(&events, id), Some(why), "{c:?}");
        assert_eq!(sheet(&world), before, "{c:?} changed the sheet");
        assert!(gains(&events).is_empty());
    }
    // And the same level goes through after all of them.
    let events = level_up(&mut world, 99, choices());
    assert_eq!(gains(&events).len(), 1);
}

#[test]
fn the_actor_checks_come_first_and_the_cap_and_the_dead_are_refused() {
    let mut world = with_xp(1000, &["beta:1"]);
    // Not in the party; not an entity.
    let r = world
        .step(&[cmd(
            1,
            CoreCommand::LevelUp {
                actor: creature(),
                choices: choices(),
            },
        )])
        .0;
    assert_eq!(
        outcome(&r, 1),
        Some(CommandOutcome::Rejected(RejectReason::NotInParty))
    );
    let r = world
        .step(&[cmd(
            2,
            CoreCommand::LevelUp {
                actor: EntityId::new(999, 0),
                choices: choices(),
            },
        )])
        .0;
    assert_eq!(
        outcome(&r, 2),
        Some(CommandOutcome::Rejected(RejectReason::UnknownEntity))
    );
    // Dead: the hit points are gone.
    let mut dead = sheet(&world);
    dead.hit_points = 0;
    world.restore_sheets([(player(), dead)]);
    let r = level_up(&mut world, 3, choices());
    assert_eq!(refused(&r, 3), Some(LevelUpRefusal::Dead));
    // The cap: six Alpha levels is the end of every table.
    let mut world = with_xp(20_000, &["alpha:6"]);
    let r = level_up(&mut world, 4, choices());
    assert_eq!(refused(&r, 4), Some(LevelUpRefusal::AtLevelCap));
    assert_eq!(world.pending_level(player()), None);
    // A world with no rules and no sheets.
    let mut synthetic = World::synthetic(0);
    let actor = cotoroid_core::world::SYNTHETIC_ENTITY;
    let r = synthetic
        .step(&[cmd(
            5,
            CoreCommand::LevelUp {
                actor,
                choices: choices(),
            },
        )])
        .0;
    assert_eq!(
        outcome(&r, 5),
        Some(CommandOutcome::Rejected(RejectReason::CannotLevelUp(
            LevelUpRefusal::NotACreature
        )))
    );
}

#[test]
fn a_level_can_be_taken_while_paused() {
    let mut world = with_xp(1000, &["beta:1"]);
    let tick = world.tick();
    let (events, _) = world.apply(&[cmd(
        1,
        CoreCommand::LevelUp {
            actor: player(),
            choices: choices(),
        },
    )]);
    assert_eq!(world.tick(), tick, "no time passed");
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(gains(&events).len(), 1);
    assert_eq!(sheet(&world).hit_dice(), 2);
}

// ---- the automatic policy -------------------------------------------------------------

#[test]
fn the_automatic_policy_takes_every_pending_level_with_the_documented_picks() {
    let m = with_load(base(), vec![give_xp(6000)]);
    let mut world = load(&m, &["beta:1"]);
    world.set_level_up_policy(LevelUpPolicy::Automatic);
    let mut events = Vec::new();
    for _ in 0..3 {
        events.extend(world.step(&[]).0);
    }
    // 6000 XP is level 4: three levels, all in Beta (the last class),
    // taken by the recommended picks (ADR-0026 amendment 25). Hand
    // computation (character level L, class skill SkillTwo only, cross-class
    // SkillOne and SkillThree; the synthetic tables rank no skill, so each
    // pass buys one rank of the skill with the fewest ranks, at its cost):
    // Each level gives (6 + 2) / 2 = 4 skill points.
    // * every level: one rank in skill 0 (cross-class, cost 2), then two in
    //   skill 1 (cost 1 each); skill 2 cannot be bought;
    // * level 2: feat 4 granted; power pick 1 -> power 0; attack +1, saves
    //   0/1/1.
    // * level 3: two power picks: only power 1 qualifies, the other pick is
    //   kept; attack +1, saves 1/0/0.
    // * level 4: a regular feat pick takes feat 0; the power picks (1 + 1
    //   kept) find no power; attack +1, saves 0/1/1.
    let got = gains(&events);
    assert_eq!(got.len(), 3);
    assert!(got.iter().all(|g| g.automatic), "all automatic");
    assert_eq!(
        got[0],
        gain(
            [1, 2, 2, 9, 18, 6, 1],
            [0, 1, 1],
            4,
            &[(0, 1), (1, 2)],
            [0, 0],
            &[4],
            1,
            &[0],
            true
        )
    );
    assert_eq!(
        got[1],
        gain(
            [1, 3, 3, 9, 27, 6, 1],
            [1, 0, 0],
            4,
            &[(0, 1), (1, 2)],
            [0, 0],
            &[],
            2,
            &[1],
            true
        )
    );
    assert_eq!(
        got[2],
        gain(
            [1, 4, 4, 9, 36, 6, 1],
            [0, 1, 1],
            4,
            &[(0, 1), (1, 2)],
            [1, 0],
            &[0],
            1,
            &[],
            true
        )
    );
    let end = sheet(&world);
    assert_eq!(end.hit_dice(), 4);
    assert_eq!(end.progression.skills, vec![3, 6]);
    assert_eq!(end.progression.skill_points, 0);
    assert_eq!(end.progression.power_picks, 2);
    assert_eq!(world.known_level_up_powers(player()), vec![0, 1]);
    assert_eq!(world.pending_level(player()), None);
    let stats = world.level_up_stats();
    assert_eq!((stats.taken_by_policy, stats.taken_by_command), (3, 0));
    assert_eq!(stats.by_class.get(&1), Some(&3));
    // A policy with nothing pending does nothing, whatever the ticks.
    assert!(
        (0..5)
            .flat_map(|_| world.step(&[]).0)
            .all(|e| !matches!(e, CoreEvent::LevelGained { .. }))
    );
}

#[test]
fn the_manual_policy_leaves_the_level_pending() {
    let mut world = with_xp(1000, &["beta:1"]);
    assert_eq!(world.level_up_policy(), LevelUpPolicy::Manual);
    for _ in 0..5 {
        assert!(
            world
                .step(&[])
                .0
                .iter()
                .all(|e| !matches!(e, CoreEvent::LevelGained { .. }))
        );
    }
    assert_eq!(world.pending_level(player()), Some(2));
}

#[test]
fn the_automatic_runs_are_deterministic() {
    let run = || {
        let m = with_load(base(), vec![give_xp(10_000)]);
        let mut world = load(&m, &["beta:1"]);
        world.set_level_up_policy(LevelUpPolicy::Automatic);
        let mut events = Vec::new();
        let mut snapshot = None;
        for _ in 0..4 {
            let (e, snap) = world.step(&[]);
            events.extend(e);
            snapshot = Some(snap);
        }
        let snapshot = snapshot.expect("a snapshot");
        (
            cotoroid_core::determinism_hash(&events, &snapshot).expect("hash"),
            sheet(&world),
            world.known_level_up_powers(player()),
        )
    };
    let (h1, s1, p1) = run();
    let (h2, s2, p2) = run();
    assert_eq!(h1, h2);
    assert_eq!(s1, s2);
    assert_eq!(p1, p2);
    assert_eq!(s1.hit_dice(), 5, "10000 XP is level 5");
}

#[test]
fn forced_experience_gives_the_experience_at_its_tick() {
    let mut world = load(&base(), &["beta:1"]);
    world.force_experience(3, player(), 1000);
    let mut at = None;
    for t in 1..=4u64 {
        for e in world.step(&[]).0 {
            if let CoreEvent::ExperienceChanged {
                tick,
                experience,
                level_pending,
                ..
            } = e
            {
                at = Some((t, tick.0, experience, level_pending));
            }
        }
    }
    assert_eq!(at, Some((3, 3, 1000, true)));
    assert_eq!(world.level_up_stats().forced_experience, 1);
    assert_eq!(world.pending_level(player()), Some(2));
}

// ---- ShowLevelUpGUI, serde ----------------------------------------------------------

#[test]
fn show_level_up_gui_answers_true_only_with_a_pending_level() {
    let body = vec![
        set(0, call("ShowLevelUpGUI", vec![])),
        give_xp(1000),
        set(1, call("ShowLevelUpGUI", vec![])),
    ];
    let mut world = load(&with_load(base(), body), &["beta:1"]);
    for _ in 0..2 {
        world.step(&[]);
    }
    assert_eq!(num(&world, "n0"), Some(0));
    assert_eq!(num(&world, "n1"), Some(1));
    let stats = world.level_up_stats();
    assert_eq!((stats.gui_calls, stats.gui_pending), (2, 1));
}

#[test]
fn the_progression_round_trips_through_serde_and_an_older_sheet_reads() {
    let mut world = with_xp(1000, &["beta:1"]);
    level_up(
        &mut world,
        1,
        LevelUpChoices {
            powers: vec![0],
            skills: vec![(1, 3)],
            ..choices()
        },
    );
    let s = sheet(&world);
    assert_eq!(s.progression.skill_points, 1);
    let json = serde_json::to_string(&s).expect("json");
    assert!(!json.contains('.'), "no float: {json}");
    let back: CreatureSheet = serde_json::from_str(&json).expect("back");
    assert_eq!(back, s);
    // A progression saved before this amendment has no level-up fields.
    let old: CreatureSheet =
        serde_json::from_str(r#"{"progression":{"feats":[1],"experience":5}}"#).expect("old");
    assert_eq!(old.progression.feats, vec![1]);
    assert_eq!(old.progression.skill_points, 0);
    assert!(old.progression.powers.is_empty());
}
