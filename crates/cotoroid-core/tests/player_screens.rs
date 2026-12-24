// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The queries behind the player screens (ADR-0038, protocol v21) on the
//! synthetic module with the synthetic rules tables of `cotoroid-rules`:
//! `Query::LevelUpOptions` against the `LevelUp` command, the ability-score
//! point, `Query::CharacterSheet` and `Query::JournalText`. Tests that pin a
//! provisional choice say so. No game content: every
//! name, string and number is made up for the test.

use crate::combat_common;
use crate::scripts_common;

use std::sync::Arc;

use cotoroid_core::ai::{CreatureName, NamePart};
use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    AbilityScores, CreatureSheet, LevelUpPolicy, LoadOptions, PlayerSpec, World, determinism_hash,
    load_module_with_player,
};
use cotoroid_formats::gff::{LocString, LocSubstring};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, LevelUpChoices, LevelUpOptionsView,
    LevelUpRefusal, Query, QueryResult, RejectReason,
};
use cotoroid_resources::ResourceManager;
use cotoroid_save::native::NativeSave;

use combat_common::{cmd, creature, module, outcome, player};
use scripts_common::{E, St, TestModule, call, d, s};

// ---- fixtures ----------------------------------------------------------------------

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

fn spec(classes: &[&str]) -> PlayerSpec {
    PlayerSpec {
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([10, 10, 12, 14, 10, 10])),
        ..PlayerSpec::default()
    }
}

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
    }
}

fn load(m: &TestModule, classes: &[&str]) -> World {
    let mut world = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &options(),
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

/// A world whose module-load script gives the player `xp`, stepped twice so
/// the script has run.
fn with_xp(xp: i32, classes: &[&str]) -> World {
    with_xp_in(base(), xp, classes)
}

fn with_xp_in(m: TestModule, xp: i32, classes: &[&str]) -> World {
    let mut world = load(&with_load(m, vec![give_xp(xp)]), classes);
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

/// Whether the command takes `choices` on a copy of `world`.
fn accepted(world: &World, choices: LevelUpChoices) -> bool {
    let mut copy = world.clone();
    let events = level_up(&mut copy, 1, choices);
    matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    )
}

fn options_of(world: &World, actor: EntityId) -> Result<LevelUpOptionsView, LevelUpRefusal> {
    match world.query(&[Query::LevelUpOptions { actor }]).remove(0) {
        QueryResult::LevelUpOptions(r) => r,
        other => panic!("unexpected answer {other:?}"),
    }
}

fn sheet_of(world: &World, actor: EntityId) -> Option<cotoroid_protocol::CharacterSheetView> {
    match world.query(&[Query::CharacterSheet { actor }]).remove(0) {
        QueryResult::CharacterSheet(r) => r,
        other => panic!("unexpected answer {other:?}"),
    }
}

fn journal_text(world: &World) -> Vec<cotoroid_protocol::JournalTextView> {
    match world.query(&[Query::JournalText]).remove(0) {
        QueryResult::JournalText(r) => r,
        other => panic!("unexpected answer {other:?}"),
    }
}

fn talk(texts: &[&str]) -> Arc<TalkTable> {
    let mut tlk = Tlk::new(0);
    for t in texts {
        tlk.push(TlkRecord::with_text(t).unwrap());
    }
    Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap())
}

/// Every scenario: classes held, experience (so one level is pending). The
/// levels reached are 2, 4 (one ability point), 6 (the cap's level, with a
/// bonus feat pick and two power picks in the second class), and 4 again
/// with two classes held.
const SCENARIOS: [(&[&str], i32); 5] = [
    (&["beta:1"], 1000),
    (&["beta:3"], 6000),
    (&["beta:5"], 15000),
    (&["beta:2", "alpha:1"], 6000),
    (&["alpha:3"], 6000),
];

// ---- the options are the command's ---------------------------------------------------

/// The synthetic module, or (`bonus_only`) with the first feat made a bonus-pick
/// feat for the second class (its `bb_list` is 2, which the synthetic table
/// never has), so a bonus-feat choice exists to be offered.
fn variant_module(bonus_only: bool) -> TestModule {
    let mut m = base();
    if bonus_only {
        let mut t = cotoroid_rules::testing::feat();
        let column = t.column_index("bb_list").expect("column");
        t.rows[0].cells[column] = Some("2".into());
        m.file("feat.2da", t.to_binary().expect("2da"));
    }
    m
}

#[test]
fn every_single_pick_the_options_offer_is_accepted_and_no_other_is() {
    let mut offered_feats = 0;
    let mut offered_powers = 0;
    let mut bonus_only = 0;
    let mut classes_seen = 0;
    for (classes, xp, bonus_variant) in SCENARIOS
        .iter()
        .map(|(c, x)| (*c, *x, false))
        .chain(SCENARIOS.iter().map(|(c, x)| (*c, *x, true)))
    {
        let world = with_xp_in(variant_module(bonus_variant), xp, classes);
        let view = options_of(&world, player()).expect("a level is pending");
        assert_eq!(view.new_level, view.level + 1, "{classes:?}");
        // Every class row of the table: offered exactly when the command
        // takes the level in it.
        for class in 0..4 {
            let offered = view.classes.iter().any(|c| c.class.row == class);
            let ok = accepted(
                &world,
                LevelUpChoices {
                    class: Some(class),
                    fill_automatic: true,
                    ..LevelUpChoices::default()
                },
            );
            assert_eq!(offered, ok, "{classes:?} class {class}");
        }
        for class in &view.classes {
            classes_seen += 1;
            let only = |c: LevelUpChoices| LevelUpChoices {
                class: Some(class.class.row),
                ..c
            };
            // Skills: the listed skills the class can train, one rank each,
            // accepted when below the cap and affordable.
            for skill in 0..5 {
                let listed = class.skills.iter().find(|s| s.skill.row == skill);
                let expect =
                    listed.is_some_and(|s| s.ranks < s.max_rank && s.cost <= class.skill_points);
                assert_eq!(
                    accepted(
                        &world,
                        only(LevelUpChoices {
                            skills: vec![(skill, 1)],
                            fill_automatic: true,
                            ..LevelUpChoices::default()
                        })
                    ),
                    expect,
                    "{classes:?} class {} skill {skill}",
                    class.class.row
                );
            }
            // Feats: offered exactly when a single pick of it is accepted.
            for feat in 0..8 {
                // Greyed feats are listed but cannot be picked.
                let listed = class
                    .feats
                    .iter()
                    .find(|f| f.feat.row == feat && (f.regular || f.bonus));
                assert_eq!(
                    accepted(
                        &world,
                        only(LevelUpChoices {
                            feats: vec![feat],
                            fill_automatic: true,
                            ..LevelUpChoices::default()
                        })
                    ),
                    listed.is_some(),
                    "{classes:?} class {} feat {feat}",
                    class.class.row
                );
                if let Some(f) = listed {
                    assert!(f.regular || f.bonus);
                    offered_feats += 1;
                    bonus_only += usize::from(f.bonus && !f.regular);
                }
            }
            // Powers likewise.
            for power in 0..5 {
                let listed = class.powers.iter().any(|p| p.row == power);
                assert_eq!(
                    accepted(
                        &world,
                        only(LevelUpChoices {
                            powers: vec![power],
                            fill_automatic: true,
                            ..LevelUpChoices::default()
                        })
                    ),
                    listed,
                    "{classes:?} class {} power {power}",
                    class.class.row
                );
                offered_powers += usize::from(listed);
            }
        }
    }
    // The scenarios exercise every list (a vacuous pass would hide a bug).
    assert!(classes_seen >= 8, "{classes_seen}");
    assert!(offered_feats > 0, "no feat was ever offered");
    assert!(offered_powers > 0, "no power was ever offered");
    assert!(bonus_only > 0, "no bonus-feat choice was ever offered");
}

#[test]
fn the_costs_caps_and_numbers_of_a_level_are_the_tables() {
    // Beta 1 -> 2 (the numbers of `levelup.rs`'s first test): hit die 8 plus
    // Constitution +1 is 9, Force die 6, attack +1, saves 0, +1, +1, four
    // skill points, a power pick, feat 4 granted.
    let world = with_xp(1000, &["beta:1"]);
    let view = options_of(&world, player()).unwrap();
    assert_eq!((view.level, view.new_level, view.ability_points), (1, 2, 0));
    assert_eq!(view.abilities, [10, 10, 12, 14, 10, 10]);
    let beta = &view.classes[0];
    assert_eq!(
        (beta.class.row, beta.held_levels, beta.class_level),
        (1, 1, 2)
    );
    assert_eq!(
        (
            beta.hit_points,
            beta.force_points,
            beta.attack_bonus,
            beta.saves
        ),
        (9, 6, 1, [0, 1, 1])
    );
    assert_eq!(beta.skill_points, 4);
    assert_eq!(beta.power_picks, 1);
    assert_eq!(beta.feat_picks, [0, 0]);
    assert_eq!(
        beta.granted_feats.iter().map(|f| f.row).collect::<Vec<_>>(),
        vec![4]
    );
    // Skill two is a beta class skill: one point per rank; the others cost
    // two. The rank cap is level + 3 for a class skill, half that
    // (rounded down) for a cross-class one.
    let skill = |row: i32| beta.skills.iter().find(|s| s.skill.row == row).unwrap();
    assert_eq!(
        (skill(1).class_skill, skill(1).cost, skill(1).max_rank),
        (true, 1, 5)
    );
    assert_eq!(
        (skill(0).class_skill, skill(0).cost, skill(0).max_rank),
        (false, 2, 2)
    );
    // Added classes follow the held ones; the class a character cannot take
    // (`playerclass` 0) is not offered.
    let rows: Vec<i32> = view.classes.iter().map(|c| c.class.row).collect();
    assert_eq!(rows, vec![1, 0]);
    assert_eq!(view.classes[1].held_levels, 0);
    assert_eq!(view.classes[1].class_level, 1);
}

#[test]
fn the_query_refuses_as_the_command_does_before_any_pick() {
    // No pending level.
    let world = with_xp(500, &["beta:1"]);
    assert_eq!(
        options_of(&world, player()).unwrap_err(),
        LevelUpRefusal::NoPendingLevel
    );
    let mut copy = world.clone();
    let events = level_up(&mut copy, 1, LevelUpChoices::default());
    assert_eq!(refused(&events, 1), Some(LevelUpRefusal::NoPendingLevel));
    // At the level cap (the cap of the synthetic tables is 6).
    let capped = with_xp(20000, &["beta:6"]);
    assert_eq!(
        options_of(&capped, player()).unwrap_err(),
        LevelUpRefusal::AtLevelCap
    );
    // No creature sheet: the door has none.
    assert_eq!(
        options_of(&world, combat_common::door()).unwrap_err(),
        LevelUpRefusal::NotACreature
    );
    // The world without rules tables has nothing to offer.
    let bare = World::new(1);
    assert!(matches!(
        options_of(&bare, EntityId::new(0, 0)),
        Err(LevelUpRefusal::NotACreature | LevelUpRefusal::NoRules)
    ));
}

#[test]
fn two_held_classes_offer_only_the_last_one() {
    // Levels stay in the last class once a second is on the list (ADR-0052).
    let world = with_xp(6000, &["alpha:1", "beta:2"]);
    let view = options_of(&world, player()).unwrap();
    let rows: Vec<i32> = view.classes.iter().map(|c| c.class.row).collect();
    assert_eq!(rows, vec![1]);
}

#[test]
fn the_options_are_read_only() {
    let mut a = with_xp(6000, &["beta:3"]);
    let mut b = a.clone();
    for _ in 0..3 {
        let _ = options_of(&a, player());
        let _ = sheet_of(&a, player());
        let _ = journal_text(&a);
    }
    let (ea, sa) = a.step(&[]);
    let (eb, sb) = b.step(&[]);
    assert_eq!(
        determinism_hash(&ea, &sa).unwrap(),
        determinism_hash(&eb, &sb).unwrap()
    );
}

// ---- names ---------------------------------------------------------------------------

#[test]
fn rows_carry_their_references_always_and_their_names_when_a_talk_table_has_text() {
    let mut world = with_xp(1000, &["beta:1"]);
    let skill_name_ref = |w: &World| {
        let v = options_of(w, player()).unwrap();
        v.classes[0].skills[0].skill.clone()
    };
    // Without a talk table: the reference, the label, no name.
    let bare = skill_name_ref(&world);
    assert_eq!(bare.label, "SkillOne");
    assert_eq!((bare.name_ref, bare.name), (Some(20), None));
    // With one that has text for it: the same reference and the text.
    let texts: Vec<String> = (0..110).map(|i| format!("text {i}")).collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    world.attach_talk_table(talk(&refs));
    let named = skill_name_ref(&world);
    assert_eq!(named.name_ref, Some(20));
    assert_eq!(named.name.as_deref(), Some("text 20"));
    // The class names resolve the same way, and the feat and power rows.
    let v = options_of(&world, player()).unwrap();
    assert_eq!(v.classes[0].class.name.as_deref(), Some("text 101"));
    assert_eq!(v.classes[0].powers[0].name.as_deref(), Some("text 50"));
    // A reference past the table's end has no text, not an error.
    world.attach_talk_table(talk(&["only one"]));
    let short = skill_name_ref(&world);
    assert_eq!((short.name_ref, short.name), (Some(20), None));
}

// ---- the ability-score point ---------------------------------------------------

#[test]
fn a_level_grants_an_ability_point_at_the_interval_the_rules_name() {
    // The interval is one constant of `cotoroid-rules`: every
    // fourth character level, read only through `ability_points_at`.
    let rules = cotoroid_rules::RulesTables::default();
    let grants: Vec<u32> = (1..=9)
        .filter(|l| rules.ability_points_at(*l) > 0)
        .collect();
    assert_eq!(grants, vec![4, 8]);
    assert_eq!(rules.ability_points_at(0), 0);
    assert_eq!(cotoroid_rules::ABILITY_POINT_INTERVAL, 4);
    // The view reports the level the actor reaches: none at 2, one at 4.
    let two = options_of(&with_xp(1000, &["beta:1"]), player()).unwrap();
    assert_eq!((two.new_level, two.ability_points), (2, 0));
    let four = options_of(&with_xp(6000, &["beta:3"]), player()).unwrap();
    assert_eq!((four.new_level, four.ability_points), (4, 1));
}

#[test]
fn the_point_is_spent_by_the_pick_reported_and_lost_when_not_spent() {
    // Beta 3 -> 4: the level grants one point.
    let world = with_xp(6000, &["beta:3"]);
    let view = options_of(&world, player()).unwrap();
    assert_eq!((view.new_level, view.ability_points), (4, 1));
    let before = sheet(&world).abilities.to_array();

    // Spent on charisma (5), the rest filled by the policy.
    let mut w = world.clone();
    let events = level_up(
        &mut w,
        1,
        LevelUpChoices {
            abilities: vec![(5, 1)],
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    assert!(accepted(
        &world,
        LevelUpChoices {
            abilities: vec![(5, 1)],
            fill_automatic: true,
            ..LevelUpChoices::default()
        }
    ));
    let mut expect = before;
    expect[5] += 1;
    assert_eq!(sheet(&w).abilities.to_array(), expect);
    let reported: Vec<Vec<(u8, u32)>> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LevelGained { abilities, .. } => Some(abilities.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(reported, vec![vec![(5, 1)]]);

    // Not spent: the point cannot be left. Without the
    // automatic fill the level is refused and nothing changes; with it the
    // point goes to the class's primary ability (Beta: dexterity, 1).
    let mut w = world.clone();
    let events = level_up(
        &mut w,
        1,
        LevelUpChoices {
            feats: vec![0],
            ..LevelUpChoices::default()
        },
    );
    assert!(refused(&events, 1).is_some(), "an ability point is left");
    assert_eq!(sheet(&w).abilities.to_array(), before);
    let mut w = world.clone();
    let events = level_up(
        &mut w,
        1,
        LevelUpChoices {
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    assert_eq!(refused(&events, 1), None);
    let mut expect = before;
    expect[1] += 1;
    assert_eq!(sheet(&w).abilities.to_array(), expect);
}

#[test]
fn bad_ability_picks_are_refused_and_change_nothing() {
    let world = with_xp(6000, &["beta:3"]);
    let before = sheet(&world);
    for (picks, why) in [
        (vec![(6u8, 1u32)], "no such ability"),
        (vec![(0, 2)], "more than the level grants"),
        (vec![(0, 1), (1, 1)], "two points where one is granted"),
        (vec![(255, 1)], "far outside"),
    ] {
        let mut w = world.clone();
        let events = level_up(
            &mut w,
            1,
            LevelUpChoices {
                abilities: picks,
                ..LevelUpChoices::default()
            },
        );
        assert_eq!(
            refused(&events, 1),
            Some(LevelUpRefusal::BadAbility),
            "{why}"
        );
        assert_eq!(sheet(&w), before, "{why}: a refused level changes nothing");
    }
    // A level that grants none refuses any point.
    let low = with_xp(1000, &["beta:1"]);
    let mut w = low.clone();
    let events = level_up(
        &mut w,
        1,
        LevelUpChoices {
            abilities: vec![(0, 1)],
            ..LevelUpChoices::default()
        },
    );
    assert_eq!(refused(&events, 1), Some(LevelUpRefusal::BadAbility));
    // A pick of zero points is no pick.
    assert!(accepted(
        &low,
        LevelUpChoices {
            abilities: vec![(0, 0)],
            ..LevelUpChoices::default()
        }
    ));
    // Checked last: a bad skill is reported before a bad ability.
    let mut w = world.clone();
    let events = level_up(
        &mut w,
        1,
        LevelUpChoices {
            skills: vec![(99, 1)],
            abilities: vec![(9, 1)],
            ..LevelUpChoices::default()
        },
    );
    assert_eq!(refused(&events, 1), Some(LevelUpRefusal::BadSkill));
}

#[test]
fn the_automatic_fill_puts_the_point_on_the_primary_ability_of_the_class() {
    // Beta's primary ability is dexterity (1), alpha's strength (0).
    let world = with_xp(6000, &["beta:3"]);
    let before = sheet(&world).abilities.to_array();
    let mut w = world.clone();
    level_up(
        &mut w,
        1,
        LevelUpChoices {
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    let mut expect = before;
    expect[1] += 1;
    assert_eq!(sheet(&w).abilities.to_array(), expect, "beta: dexterity");

    let mut w = world.clone();
    level_up(
        &mut w,
        1,
        LevelUpChoices {
            class: Some(0),
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    let mut expect = before;
    expect[0] += 1;
    assert_eq!(sheet(&w).abilities.to_array(), expect, "alpha: strength");

    // A point the command named is not given twice.
    let mut w = world.clone();
    level_up(
        &mut w,
        1,
        LevelUpChoices {
            abilities: vec![(2, 1)],
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    let mut expect = before;
    expect[2] += 1;
    assert_eq!(
        sheet(&w).abilities.to_array(),
        expect,
        "named, then none left"
    );

    // The default choices carry the same point and the command takes them
    // to the same sheet.
    let QueryResult::DefaultLevelUpChoices(Ok(defaults)) = world
        .query(&[Query::DefaultLevelUpChoices { actor: player() }])
        .remove(0)
    else {
        panic!("defaults");
    };
    assert_eq!(defaults.abilities, vec![(1, 1)]);
    let mut by_defaults = world.clone();
    level_up(&mut by_defaults, 1, defaults);
    let mut by_fill = world.clone();
    level_up(
        &mut by_fill,
        1,
        LevelUpChoices {
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    assert_eq!(sheet(&by_defaults), sheet(&by_fill));
}

#[test]
fn the_automatic_policy_of_a_run_takes_the_point_too() {
    let mut world = with_xp(6000, &["beta:3"]);
    let before = sheet(&world).abilities.to_array();
    world.set_level_up_policy(LevelUpPolicy::Automatic);
    let (events, _) = world.step(&[]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::LevelGained { automatic: true, abilities, .. } if abilities == &vec![(1, 1)]
    )));
    let mut expect = before;
    expect[1] += 1;
    assert_eq!(sheet(&world).abilities.to_array(), expect);
}

#[test]
fn old_command_files_still_parse_and_act_as_before() {
    let old = r#"{"class":1,"skills":[[1,4]],"feats":[],"powers":[0],"fill_automatic":false}"#;
    let choices: LevelUpChoices = serde_json::from_str(old).unwrap();
    assert!(choices.abilities.is_empty());
    let world = with_xp(1000, &["beta:1"]);
    assert!(accepted(&world, choices));
}

// ---- the character sheet ---------------------------------------------------------------

#[test]
fn the_sheet_is_the_derived_view_with_rows_and_references() {
    let mut world = with_xp(1000, &["beta:1"]);
    world.attach_talk_table(talk(&["x"; 3]));
    let view = sheet_of(&world, player()).expect("a creature");
    let sh = sheet(&world);
    let derived = world.derived(player()).unwrap();
    assert_eq!(view.actor, player());
    assert_eq!(view.level, 1);
    assert_eq!(view.classes.len(), 1);
    assert_eq!((view.classes[0].class.row, view.classes[0].level), (1, 1));
    assert_eq!(view.classes[0].class.label, "Beta");
    assert_eq!(view.classes[0].class.name_ref, Some(101));
    assert_eq!(view.experience, 1000);
    assert_eq!(view.pending_level, Some(2));
    // Experience to the next level is the table's row for level 2.
    assert_eq!(view.next_level_experience, Some(1000));
    for (i, a) in view.abilities.iter().enumerate() {
        assert_eq!(a.base, sh.abilities.to_array()[i]);
        assert_eq!(
            a.modifier,
            cotoroid_rules::ability_modifier(a.effective),
            "ability {i}"
        );
    }
    assert_eq!(
        view.abilities.map(|a| a.effective),
        [
            derived.values.abilities.str,
            derived.values.abilities.dex,
            derived.values.abilities.con,
            derived.values.abilities.int,
            derived.values.abilities.wis,
            derived.values.abilities.cha,
        ]
    );
    assert_eq!(view.hit_points, sh.hit_points);
    assert_eq!(view.max_hit_points, derived.max_hit_points);
    assert_eq!(view.force_points, sh.force_points);
    assert_eq!(view.max_force_points, sh.max_force_points);
    assert_eq!(view.defence, derived.values.defence.total());
    assert_eq!(view.base_attack_bonus, derived.values.base_attack_bonus);
    assert_eq!(
        view.melee_attack_bonus,
        derived.values.base_attack_bonus
            + derived.values.modifiers.str
            + derived.values.attack_effects
    );
    assert_eq!(
        view.ranged_attack_bonus,
        derived.values.base_attack_bonus
            + derived.values.modifiers.dex
            + derived.values.attack_effects
    );
    assert_eq!(
        view.saves,
        [
            derived.values.fortitude.total(),
            derived.values.reflex.total(),
            derived.values.will.total()
        ]
    );
    // Every skill row of the table, with the value the status query gives.
    assert_eq!(view.skills.len(), 3);
    let status = match world
        .query(&[Query::CharacterStatus { actor: player() }])
        .remove(0)
    {
        QueryResult::CharacterStatus(Some(s)) => s,
        other => panic!("{other:?}"),
    };
    for s in &view.skills {
        assert_eq!(
            s.value, status.skills[&s.skill.row],
            "skill {}",
            s.skill.row
        );
    }
    assert_eq!(view.alignment, 50);
    assert_eq!(
        view.feats.iter().map(|f| f.row).collect::<Vec<_>>(),
        sh.progression.feats
    );
}

#[test]
fn the_sheet_follows_a_level_taken_with_skills_feats_powers_and_the_cap() {
    let mut world = with_xp(1000, &["beta:1"]);
    level_up(
        &mut world,
        1,
        LevelUpChoices {
            skills: vec![(1, 4)],
            powers: vec![0],
            ..LevelUpChoices::default()
        },
    );
    let view = sheet_of(&world, player()).unwrap();
    assert_eq!(view.level, 2);
    assert_eq!(view.pending_level, None);
    assert_eq!(view.next_level_experience, Some(3000));
    let skill_two = view.skills.iter().find(|s| s.skill.row == 1).unwrap();
    assert_eq!(skill_two.ranks, 4);
    assert!(
        skill_two.value >= skill_two.ranks,
        "key ability may only add"
    );
    assert!(view.feats.iter().any(|f| f.row == 4), "the granted feat");
    assert_eq!(view.powers.len(), 1);
    assert_eq!((view.powers[0].spell.row, view.powers[0].cost), (0, 1));
    assert_eq!(view.powers[0].spell.label, "PowerOne");
    assert_eq!(view.powers[0].spell.name_ref, Some(50));
    // At the cap there is no next level.
    let capped = with_xp(20000, &["beta:6"]);
    assert_eq!(
        sheet_of(&capped, player()).unwrap().next_level_experience,
        None
    );
}

#[test]
fn the_sheet_shows_effective_scores_apart_from_the_base() {
    // A permanent +4 to strength: base 10, effective 14.
    let body = vec![
        give_xp(0),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(2),
                call("EffectAbilityIncrease", vec![E::I(0), E::I(4)]),
                pc(),
                E::F(0.0),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), &["beta:1"]);
    world.step(&[]);
    world.step(&[]);
    let view = sheet_of(&world, player()).unwrap();
    assert_eq!(view.abilities[0].base, 10);
    assert_eq!(view.abilities[0].effective, 14);
    assert_eq!(view.abilities[0].modifier, 2);
    assert_eq!(view.abilities[1].base, view.abilities[1].effective);
}

#[test]
fn the_sheet_is_none_without_a_creature_sheet() {
    let world = with_xp(0, &["beta:1"]);
    assert!(sheet_of(&world, combat_common::door()).is_none());
    assert!(sheet_of(&world, EntityId::new(9999, 0)).is_none());
}

#[test]
fn a_creatures_name_is_the_references_and_the_joined_text() {
    let mut world = with_xp(0, &["beta:1"]);
    let part = |strref, text: &str| NamePart {
        strref,
        text: Some(text.to_owned()),
    };
    world.set_creature_name(
        creature(),
        CreatureName {
            first: part(Some(2), "embedded first"),
            last: part(None, "embedded last"),
        },
    );
    // Without a table: the embedded text. The references stay.
    let v = sheet_of(&world, creature()).unwrap();
    assert_eq!(v.name_refs, [Some(2), None]);
    assert_eq!(v.name.as_deref(), Some("embedded first embedded last"));
    // With a table that has the text: the table's.
    world.attach_talk_table(talk(&["zero", "one", "two"]));
    let v = sheet_of(&world, creature()).unwrap();
    assert_eq!(v.name.as_deref(), Some("two embedded last"));
    // The player has no name part: none, not an empty string.
    let v = sheet_of(&world, player()).unwrap();
    assert_eq!((v.name_refs, v.name), ([None, None], None));
}

// ---- the journal -----------------------------------------------------------------------

fn loc(strref: Option<u32>, text: &str) -> Option<LocString> {
    Some(LocString {
        strref,
        substrings: if text.is_empty() {
            vec![]
        } else {
            vec![LocSubstring {
                id: 0,
                text: text.to_owned(),
            }]
        },
    })
}

fn entry(id: u32, end: bool, strref: Option<u32>, text: &str) -> JrlEntry {
    JrlEntry {
        id: Some(id),
        end: Some(u16::from(end)),
        text: loc(strref, text),
        ..JrlEntry::default()
    }
}

/// A journal of three quests (the first tag has capitals, as the files do).
fn jrl_bytes() -> Vec<u8> {
    let jrl = Jrl {
        categories: vec![
            JrlCategory {
                tag: Some("Syn_Quest_A".into()),
                name: loc(Some(1), "Quest A"),
                priority: Some(2),
                entries: vec![
                    entry(10, false, Some(3), "embedded ten"),
                    entry(20, true, None, "embedded twenty"),
                ],
                ..JrlCategory::default()
            },
            JrlCategory {
                tag: Some("syn_quest_b".into()),
                name: loc(None, "Quest B"),
                priority: Some(0),
                entries: vec![entry(1, true, Some(2), "")],
                ..JrlCategory::default()
            },
            JrlCategory {
                tag: None,
                name: loc(None, "no tag"),
                ..JrlCategory::default()
            },
        ],
        ..Jrl::default()
    };
    jrl.to_gff().to_bytes().expect("gff bytes")
}

fn journal_module() -> TestModule {
    let mut m = base();
    m.file("global.jrl", jrl_bytes());
    let body = vec![
        d(
            "AddJournalQuestEntry",
            vec![s("Syn_Quest_A"), E::I(10), E::I(0)],
        ),
        d(
            "AddJournalQuestEntry",
            vec![s("syn_quest_b"), E::I(1), E::I(0)],
        ),
        // A quest the journal does not define and a state it has no entry for.
        d(
            "AddJournalQuestEntry",
            vec![s("syn_unlisted"), E::I(5), E::I(0)],
        ),
        d(
            "AddJournalQuestEntry",
            vec![s("syn_quest_z"), E::I(99), E::I(0)],
        ),
    ];
    with_load(m, body)
}

fn journal_world() -> World {
    let m = journal_module();
    let mut world = load(&m, &["beta:1"]);
    for _ in 0..2 {
        world.step(&[]);
    }
    world
}

#[test]
fn the_journal_text_follows_the_journal_query_and_resolves_names_and_entries() {
    let mut world = journal_world();
    world.attach_talk_table(talk(&["t0", "talk one", "talk two", "talk three"]));
    let plain = match world.query(&[Query::Journal]).remove(0) {
        QueryResult::Journal(j) => j,
        other => panic!("{other:?}"),
    };
    assert_eq!(plain.len(), 4);
    let texts = journal_text(&world);
    // The same order and the same tags and states as `Query::Journal`.
    assert_eq!(
        texts
            .iter()
            .map(|t| (t.tag.clone(), t.state))
            .collect::<Vec<_>>(),
        plain
            .iter()
            .map(|j| (j.tag.clone(), j.state))
            .collect::<Vec<_>>()
    );
    let by = |tag: &str| texts.iter().find(|t| t.tag == tag).unwrap();
    // A quest A entry 10: name and text from the talk table (references 1
    // and 3), no end.
    let a = by("syn_quest_a");
    assert_eq!(a.priority, Some(2));
    assert_eq!((a.name_ref, a.name.as_deref()), (Some(1), Some("talk one")));
    assert_eq!(
        (a.text_ref, a.text.as_deref(), a.ends_quest),
        (Some(3), Some("talk three"), false)
    );
    // Quest B entry 1: the name is embedded, the text is the table's, the
    // entry ends the quest.
    let b = by("syn_quest_b");
    assert_eq!((b.name_ref, b.name.as_deref()), (None, Some("Quest B")));
    assert_eq!(
        (b.text_ref, b.text.as_deref(), b.ends_quest),
        (Some(2), Some("talk two"), true)
    );
    // A tag the journal does not define: no name, no text, not an end.
    let unlisted = by("syn_unlisted");
    assert_eq!(unlisted.priority, None);
    assert_eq!((unlisted.name_ref, unlisted.name.as_deref()), (None, None));
    assert_eq!((unlisted.text_ref, unlisted.text.as_deref()), (None, None));
    assert!(!unlisted.ends_quest);
    // A quest the journal defines with a state it has no entry for.
    let z = by("syn_quest_z");
    assert!(z.name.is_none() && z.text.is_none() && !z.ends_quest);

    // Without a talk table the embedded text answers, the references stay.
    let mut bare = journal_world();
    bare.step(&[]);
    let a = journal_text(&bare)
        .into_iter()
        .find(|t| t.tag == "syn_quest_a")
        .unwrap();
    assert_eq!(a.name.as_deref(), Some("Quest A"));
    assert_eq!(
        (a.text_ref, a.text.as_deref()),
        (Some(3), Some("embedded ten"))
    );
}

#[test]
fn a_later_state_shows_its_own_entry_and_an_end() {
    let mut m = base();
    m.file("global.jrl", jrl_bytes());
    let m = with_load(
        m,
        vec![d(
            "AddJournalQuestEntry",
            vec![s("syn_quest_a"), E::I(20), E::I(0)],
        )],
    );
    let mut world = load(&m, &["beta:1"]);
    world.step(&[]);
    world.step(&[]);
    let a = journal_text(&world).remove(0);
    assert_eq!(
        (a.state, a.text.as_deref(), a.ends_quest),
        (20, Some("embedded twenty"), true)
    );
}

#[test]
fn a_world_without_a_journal_answers_tags_and_states_only() {
    let mut m = base();
    m.script(
        "syn_q",
        vec![d(
            "AddJournalQuestEntry",
            vec![s("syn_q"), E::I(3), E::I(0)],
        )],
    );
    m.on_module_load("syn_q");
    let mut world = load(&m, &["beta:1"]);
    world.step(&[]);
    world.step(&[]);
    let texts = journal_text(&world);
    assert_eq!(texts.len(), 1);
    assert_eq!((texts[0].tag.as_str(), texts[0].state), ("syn_q", 3));
    assert!(texts[0].name.is_none() && texts[0].text.is_none());
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

#[test]
fn a_restored_world_answers_the_same_journal_text() {
    let m = journal_module();
    let mut world = load(&m, &["beta:1"]);
    for _ in 0..2 {
        world.step(&[]);
    }
    world.attach_talk_table(talk(&["t0", "talk one", "talk two", "talk three"]));
    let before = journal_text(&world);
    let bytes = save_world(&world, &info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager: ResourceManager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: Some(talk(&["t0", "talk one", "talk two", "talk three"])),
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(journal_text(&restored), before);
    assert!(before.iter().any(|t| t.text.is_some()));
}
