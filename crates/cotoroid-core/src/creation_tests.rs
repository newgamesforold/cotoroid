// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit tests of character creation (ADR-0044) on synthetic tables: every
//! name and number is invented for the test (no game content). The classes
//! carry the three creation labels so the creation-class rule applies; a
//! fourth player class (`JediX`) is not a creation class.
//!
//! | class | codes | hit die | skill base | defaults (str dex con int wis cha) | points |
//! |---|---|---|---|---|---|
//! | Soldier (0) | AA | 10 | 2 | 16 14 14 10 12 10 | 30 |
//! | Scout (1) | BB | 8 | 6 | 12 16 12 14 12 10 | 30 |
//! | Scoundrel (2) | CC | 6 | 8 | 10 14 10 16 12 12 | 28 |
//!
//! Skills (as `cotoroid_rules::testing`): SkillOne is a class skill of AA
//! (reco 1), SkillTwo of BB (reco 1), SkillThree of AA (reco 2); every class
//! can use every skill. Feats: Basic (0; AA, BB list 0; AA recom 1),
//! Advanced (1; level 2, needs Basic), Master (2), GrantA (3; granted to AA
//! at 1), GrantB (4), Chain (5; AA, BB, CC list 0, needs Basic). `featgain`
//! gives AA and BB one regular pick at level 1, CC none.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EntityKind, Facing, Position};
use cotoroid_rules::testing::{synthetic_source, table};
use cotoroid_rules::{FeatId, FeatRefusal, RulesTables, SkillId};
use proptest::prelude::*;

use super::*;
use crate::creature::{
    AbilityScores, ClassTable, PlayerClass, PlayerName, PlayerSpec, PortraitTable,
};
use crate::world::World;
use cotoroid_resources::GameId;

const SOLDIER: i32 = 0;
const SCOUT: i32 = 1;
const SCOUNDREL: i32 = 2;
const JEDI: i32 = 3;

fn classes_2da_with_jedi(jedi_label: &str) -> TwoDa {
    let columns = [
        "label",
        "name",
        "description",
        "hitdie",
        "attackbonustable",
        "featstable",
        "savingthrowtable",
        "skillstable",
        "skillpointbase",
        "spellgaintable",
        "spellknowntable",
        "playerclass",
        "spellcaster",
        "str",
        "dex",
        "con",
        "wis",
        "int",
        "cha",
        "primaryabil",
        "alignrestrict",
        "forcedie",
        "armorclasscolumn",
        "featgain",
        "effcrlvl01",
    ];
    table(
        &columns,
        &[
            &[
                "Soldier", "100", "200", "10", "T_ATK_A", "AA", "T_ST_A", "AA", "2", "****",
                "****", "1", "0", "16", "14", "14", "12", "10", "10", "STR", "0x00", "0", "AA",
                "AA", "1",
            ],
            &[
                "Scout", "101", "201", "8", "T_ATK_B", "BB", "T_ST_B", "BB", "6", "****", "****",
                "1", "0", "12", "16", "12", "12", "14", "10", "DEX", "0x00", "0", "BB", "BB", "1",
            ],
            &[
                "Scoundrel",
                "102",
                "202",
                "6",
                "T_ATK_B",
                "CC",
                "T_ST_C",
                "CC",
                "8",
                "****",
                "****",
                "1",
                "0",
                "10",
                "14",
                "10",
                "12",
                "16",
                "12",
                "INT",
                "0x00",
                "0",
                "****",
                "CC",
                "1",
            ],
            &[
                jedi_label, "103", "203", "10", "T_ATK_A", "AA", "T_ST_A", "AA", "2", "****",
                "****", "1", "0", "16", "14", "14", "12", "10", "10", "STR", "0x00", "0", "AA",
                "AA", "1",
            ],
        ],
    )
}

fn feat_2da() -> TwoDa {
    let mut t = cotoroid_rules::testing::feat();
    // Row 5 (a placeholder in the shared table) becomes "Chain": on every
    // list, needs Basic.
    let row = [
        "Chain", "11", "12", "ic5", "****", "0", "****", "****", "****", "****", "****", "0",
        "F_CHAIN", "0", "-1", "****", "0", "-1", "****", "0", "-1", "****",
    ];
    let mut fixed = TwoDa::new(t.columns.clone());
    for r in 0..5 {
        fixed.push_row(
            (0..t.columns.len())
                .map(|c| t.cell(r, c).map(str::to_owned))
                .collect(),
        );
    }
    fixed.push_row(
        row.iter()
            .map(|c| (*c != "****").then(|| (*c).to_owned()))
            .collect(),
    );
    t = fixed;
    t
}

fn portraits_2da() -> TwoDa {
    table(
        &[
            "baseresref",
            "sex",
            "race",
            "forpc",
            "appearancenumber",
            "appearance_s",
            "appearance_l",
        ],
        &[
            &["po_f0", "1", "6", "1", "10", "11", "12"],
            &["po_x", "1", "6", "0", "20", "21", "22"],
            &["po_m0", "0", "6", "1", "30", "31", "32"],
            &["po_other", "1", "5", "1", "40", "41", "42"],
            &["po_f1", "1", "6", "1", "50", "****", "52"],
        ],
    )
}

struct Fixture {
    rules: RulesTables,
    classes: ClassTable,
    portraits: PortraitTable,
    filter: NameFilter,
}

impl Fixture {
    fn new() -> Self {
        Self::for_game(GameId::K1, "JediX")
    }

    fn for_game(game: GameId, jedi_label: &str) -> Self {
        let mut source = synthetic_source();
        source
            .insert("classes", classes_2da_with_jedi(jedi_label))
            .insert("feat", feat_2da());
        Self {
            rules: RulesTables::load(&source).unwrap(),
            classes: ClassTable::from_twoda_for(&classes_2da_with_jedi(jedi_label), game.traits()),
            portraits: PortraitTable::from_twoda(&portraits_2da()),
            filter: NameFilter::from_twoda(&table(&["name"], &[&["Bad"], &["****"]])),
        }
    }

    fn tables(&self) -> CreationTables<'_> {
        CreationTables {
            rules: &self.rules,
            classes: &self.classes,
            portraits: &self.portraits,
            name_filter: &self.filter,
            talk: None,
        }
    }

    fn check(&self, spec: &PlayerSpec) -> Result<(), Vec<CreationIssue>> {
        spec.check_creation_in(&self.classes, &self.rules, &self.portraits, &self.filter)
    }

    /// "Start as" for a class, female, named.
    fn start(&self, class: i32) -> PlayerSpec {
        start_as_spec(
            &self.rules,
            &self.portraits,
            class,
            1,
            Some(PlayerName {
                first: "Ana".into(),
                last: "Vel".into(),
            }),
        )
    }
}

fn issues(r: Result<(), Vec<CreationIssue>>) -> Vec<CreationIssue> {
    r.err().unwrap_or_default()
}

#[test]
fn the_recommended_build_is_legal_for_each_creation_class() {
    let f = Fixture::new();
    for class in [SOLDIER, SCOUT, SCOUNDREL] {
        let start = f.start(class);
        assert_eq!(f.check(&start), Ok(()), "class {class}");
        // Naming the recommended picks explicitly is legal too, and builds
        // the same sheet as letting the fill choose them.
        let view = creation_view(&f.tables(), &start);
        let rec = view.recommended.clone().unwrap();
        let named = PlayerSpec {
            skills: rec.skills.clone(),
            feats: rec.feats.clone(),
            ..start.clone()
        };
        assert_eq!(f.check(&named), Ok(()), "class {class} named");
        let a = build_player_sheet(&f.tables(), &start).unwrap();
        let b = build_player_sheet(&f.tables(), &named).unwrap();
        assert_eq!(a.progression, b.progression, "class {class}");
        assert!(view.issues.is_empty());
    }
    // The scout: 20 points at Int 14; SkillTwo (class) to 4, then the two
    // cross-class skills to 2, 8 points left; the pick is Basic.
    let scout = build_player_sheet(&f.tables(), &f.start(SCOUT)).unwrap();
    assert_eq!(scout.progression.skills, vec![2, 4, 2]);
    assert_eq!(scout.progression.skill_points, 8);
    assert_eq!(scout.progression.feats, vec![0]);
    // The soldier: 4 points at Int 10, SkillOne to 4; GrantA granted, then
    // Basic picked beside it.
    let soldier = build_player_sheet(&f.tables(), &f.start(SOLDIER)).unwrap();
    assert_eq!(soldier.progression.skills, vec![4]);
    assert_eq!(soldier.progression.skill_points, 0);
    assert_eq!(soldier.progression.feats, vec![3, 0]);
    // The scoundrel has no level-1 pick.
    let scoundrel = build_player_sheet(&f.tables(), &f.start(SCOUNDREL)).unwrap();
    assert!(scoundrel.progression.feats.is_empty());
    assert_eq!(scoundrel.progression.feat_picks, [0, 0]);
}

#[test]
fn point_buy_costs_and_the_view_cc_2() {
    let f = Fixture::new();
    let expected = [0, 1, 2, 3, 4, 5, 6, 8, 10, 13, 16];
    for (score, cost) in (8..=18).zip(expected) {
        assert_eq!(cotoroid_rules::ability_score_cost(score), Some(cost));
        let spec = PlayerSpec {
            abilities: Some(AbilityScores::from_array([score, 8, 8, 8, 8, 8])),
            ..f.start(SCOUT)
        };
        let v = creation_view(&f.tables(), &spec);
        assert_eq!(v.point_buy.spent, Some(cost), "score {score}");
        assert_eq!(v.point_buy.left, Some(30 - cost));
        let a = v.point_buy.abilities[0];
        assert_eq!(a.can_lower, score > 8);
        assert_eq!(
            a.raise_cost,
            (score < 18).then(|| [1, 1, 1, 1, 1, 1, 2, 2, 3, 3][(score - 8) as usize])
        );
    }
    // Over the pool, and out of range.
    let over = PlayerSpec {
        abilities: Some(AbilityScores::from_array([18, 18, 8, 8, 8, 8])),
        ..f.start(SCOUT)
    };
    assert!(issues(f.check(&over)).contains(&CreationIssue::PointBuyOverBudget { cost: 32 }));
    let v = creation_view(&f.tables(), &over);
    assert_eq!(v.point_buy.left, Some(-2));
    assert!(!v.point_buy.abilities[2].can_raise);
    let low = PlayerSpec {
        abilities: Some(AbilityScores::from_array([7, 8, 8, 8, 8, 19])),
        ..f.start(SCOUT)
    };
    let found = issues(f.check(&low));
    assert!(found.contains(&CreationIssue::AbilityOutOfRange {
        ability: 0,
        score: 7
    }));
    assert!(found.contains(&CreationIssue::AbilityOutOfRange {
        ability: 5,
        score: 19
    }));
    assert_eq!(creation_view(&f.tables(), &low).point_buy.spent, None);
}

#[test]
fn intelligence_sets_the_skill_budget_cc_3() {
    let f = Fixture::new();
    let with_int = |int: i32| PlayerSpec {
        abilities: Some(AbilityScores::from_array([12, 14, 12, int, 12, 10])),
        ..f.start(SCOUT)
    };
    let points = |spec: &PlayerSpec| {
        let v = creation_view(&f.tables(), spec);
        v.options
            .unwrap()
            .classes
            .iter()
            .find(|c| c.class.row == SCOUT)
            .unwrap()
            .skill_points
    };
    // (6 / 2 + Int modifier) × 4.
    assert_eq!(points(&with_int(10)), 12);
    assert_eq!(points(&with_int(14)), 20);
    assert_eq!(points(&with_int(16)), 24);
    // 16 points of skills: legal at Int 14, over the budget at Int 10.
    let skills = vec![(1, 4), (0, 2), (2, 2)];
    let at = |int| PlayerSpec {
        skills: skills.clone(),
        ..with_int(int)
    };
    assert_eq!(f.check(&at(14)), Ok(()));
    assert_eq!(f.check(&at(10)), Ok(()), "12 points buy exactly these");
    let at8 = PlayerSpec {
        skills: skills.clone(),
        abilities: Some(AbilityScores::from_array([12, 14, 12, 8, 12, 10])),
        ..f.start(SCOUT)
    };
    assert!(
        issues(f.check(&at8)).contains(&CreationIssue::SkillsOverBudget {
            cost: 12,
            points: 8
        })
    );
    // The template follows the budget: at Int 10 the scout keeps nothing.
    let built = build_player_sheet(&f.tables(), &with_int(10)).unwrap();
    assert_eq!(built.progression.skills, vec![2, 4, 2]);
    assert_eq!(built.progression.skill_points, 0);
}

#[test]
fn cross_class_skills_cap_at_two_and_class_skills_at_four() {
    let f = Fixture::new();
    let spec = |skills: Vec<(i32, i32)>| PlayerSpec {
        skills,
        ..f.start(SCOUT)
    };
    assert!(
        issues(f.check(&spec(vec![(0, 3)]))).contains(&CreationIssue::SkillOverCap {
            skill: 0,
            ranks: 3,
            cap: 2
        })
    );
    assert_eq!(f.check(&spec(vec![(0, 2)])), Ok(()));
    assert!(
        issues(f.check(&spec(vec![(1, 5)]))).contains(&CreationIssue::SkillOverCap {
            skill: 1,
            ranks: 5,
            cap: 4
        })
    );
    // Repeats add up.
    assert!(!issues(f.check(&spec(vec![(0, 1), (0, 2)]))).is_empty());
    assert!(issues(f.check(&spec(vec![(9, 1)]))).contains(&CreationIssue::SkillNotTrainable(9)));
    let v = creation_view(&f.tables(), &f.start(SCOUT));
    let scout = v
        .options
        .unwrap()
        .classes
        .into_iter()
        .find(|c| c.class.row == SCOUT)
        .unwrap();
    let terms: Vec<(i32, bool, i32, i32)> = scout
        .skills
        .iter()
        .map(|s| (s.skill.row, s.class_skill, s.cost, s.max_rank))
        .collect();
    assert_eq!(
        terms,
        vec![(0, false, 2, 2), (1, true, 1, 4), (2, false, 2, 2)]
    );
}

#[test]
fn a_feat_whose_prerequisite_is_missing_is_refused_with_the_reason() {
    let f = Fixture::new();
    let spec = |feats: Vec<i32>| PlayerSpec {
        feats,
        ..f.start(SOLDIER)
    };
    assert!(
        issues(f.check(&spec(vec![5]))).contains(&CreationIssue::FeatNotPickable {
            feat: 5,
            reason: FeatRefusal::NeedsFeat(FeatId(0))
        })
    );
    assert!(
        issues(f.check(&spec(vec![1]))).contains(&CreationIssue::FeatNotPickable {
            feat: 1,
            reason: FeatRefusal::NeedsLevel(2)
        })
    );
    assert!(
        issues(f.check(&spec(vec![3]))).contains(&CreationIssue::FeatNotPickable {
            feat: 3,
            reason: FeatRefusal::Held
        })
    );
    assert!(
        issues(f.check(&spec(vec![2]))).contains(&CreationIssue::FeatNotPickable {
            feat: 2,
            reason: FeatRefusal::NotOnList
        })
    );
    assert!(
        issues(f.check(&spec(vec![0, 5]))).contains(&CreationIssue::TooManyFeats {
            picked: 2,
            picks: 1
        })
    );
    assert_eq!(f.check(&spec(vec![0])), Ok(()));
    // The view greys the same feats with the same reasons; the granted feat
    // is left out.
    let v = creation_view(&f.tables(), &f.start(SOLDIER));
    let reasons: Vec<(i32, Option<FeatRefusal>)> = v
        .feat_candidates
        .iter()
        .map(|c| (c.feat.row, c.refusal.clone()))
        .collect();
    assert_eq!(
        reasons,
        vec![
            (0, None),
            (1, Some(FeatRefusal::NeedsLevel(2))),
            (5, Some(FeatRefusal::NeedsFeat(FeatId(0))))
        ]
    );
}

#[test]
fn the_explained_feat_check_agrees_with_the_level_up_check() {
    let f = Fixture::new();
    let ranks_sets: [&[i32]; 2] = [&[], &[1, 1, 1]];
    let feat_sets: [&[i32]; 3] = [&[], &[0], &[0, 3]];
    for class in 0..4u32 {
        for feat in 0..7u32 {
            for level in 0..4 {
                for ranks in ranks_sets {
                    for feats in feat_sets {
                        for bonus in [false, true] {
                            let state = cotoroid_rules::PickState {
                                character_level: level,
                                feats,
                                ranks,
                                powers: &[],
                                player: true,
                            };
                            let c = cotoroid_rules::ClassId(class);
                            assert_eq!(
                                f.rules
                                    .feat_pick_refusal(c, FeatId(feat), bonus, &state)
                                    .is_none(),
                                f.rules
                                    .check_feat_pick(c, FeatId(feat), bonus, &state)
                                    .is_ok()
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn class_level_gender_portrait_and_other_fields_are_checked() {
    let f = Fixture::new();
    let base = f.start(SCOUT);
    let check = |s: PlayerSpec| issues(f.check(&s));
    assert!(
        check(PlayerSpec {
            classes: vec!["1:2".parse::<PlayerClass>().unwrap()],
            ..base.clone()
        })
        .contains(&CreationIssue::NotLevelOne(2))
    );
    assert!(
        check(PlayerSpec {
            classes: vec!["1".parse().unwrap(), "0".parse().unwrap()],
            ..base.clone()
        })
        .contains(&CreationIssue::MultipleClasses(2))
    );
    assert!(
        check(PlayerSpec {
            classes: vec!["jedix".parse().unwrap()],
            ..base.clone()
        })
        .contains(&CreationIssue::NotACreationClass(JEDI))
    );
    assert!(
        check(PlayerSpec {
            classes: vec!["nosuch".parse().unwrap()],
            ..base.clone()
        })
        .contains(&CreationIssue::UnknownClass)
    );
    assert!(
        check(PlayerSpec {
            gender: Some(4),
            ..base.clone()
        })
        .contains(&CreationIssue::BadGender(4))
    );
    let portrait = |row| {
        check(PlayerSpec {
            portrait: Some(row),
            ..base.clone()
        })
    };
    assert_eq!(portrait(0), Vec::new());
    assert!(portrait(1).contains(&CreationIssue::PortraitNotForPlayer(1)));
    assert!(portrait(2).contains(&CreationIssue::PortraitWrongSex(2)));
    assert!(portrait(3).contains(&CreationIssue::PortraitNotHuman(3)));
    assert!(portrait(9).contains(&CreationIssue::PortraitUnknown(9)));
    // Portrait 4 has no small build: fine for the scout, not the scoundrel.
    assert_eq!(portrait(4), Vec::new());
    assert!(
        check(PlayerSpec {
            portrait: Some(4),
            ..f.start(SCOUNDREL)
        })
        .contains(&CreationIssue::PortraitNoBody(4))
    );
    assert!(
        check(PlayerSpec {
            appearance: Some(10),
            ..base.clone()
        })
        .contains(&CreationIssue::AppearanceGiven)
    );
    assert!(check(base.clone().with_force(vec![0], 3)).contains(&CreationIssue::ForceGiven));
    // The portrait strip: the female human rows for the player, with the
    // body of the class's build.
    let v = creation_view(&f.tables(), &f.start(SCOUNDREL));
    let rows: Vec<(i32, i32)> = v.portraits.iter().map(|p| (p.row, p.appearance)).collect();
    assert_eq!(rows, vec![(0, 11)]);
    let v = creation_view(&f.tables(), &base);
    let rows: Vec<(i32, i32)> = v.portraits.iter().map(|p| (p.row, p.appearance)).collect();
    assert_eq!(rows, vec![(0, 10), (4, 50)]);
    assert_eq!(v.portraits[0].base_resref.as_deref(), Some("po_f0"));
    // Only the creation classes, in table order.
    let labels: Vec<String> = v.classes.iter().map(|c| c.class.label.clone()).collect();
    assert_eq!(labels, vec!["Soldier", "Scout", "Scoundrel"]);
    assert_eq!(
        v.classes
            .iter()
            .map(|c| (c.hit_die, c.skill_points, c.granted_feats))
            .collect::<Vec<_>>(),
        vec![(10, 4, 1), (8, 20, 0), (6, 28, 0)]
    );
    // Later levels: max(1, (base + Intelligence modifier) / 2), at the class's default Intelligence.
    let per_level: Vec<i32> = v.classes.iter().map(|c| c.skill_points_per_level).collect();
    let expected: Vec<i32> = v
        .classes
        .iter()
        .map(|c| {
            let id = ClassId(u32::try_from(c.class.row).unwrap());
            f.rules
                .skill_points_for_level(id, ability_modifier(c.default_abilities[3]), false)
                .unwrap()
        })
        .collect();
    assert_eq!(per_level, expected);
    assert!(per_level.iter().all(|&p| p >= 1));
    // A named portrait gives the body of its row.
    let b = build_player_sheet(
        &f.tables(),
        &PlayerSpec {
            portrait: Some(4),
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(b.appearance, 50);
}

#[test]
fn name_rules_cc_7() {
    let f = Fixture::new();
    let named = |first: &str, last: &str| {
        issues(f.check(&PlayerSpec {
            name: Some(PlayerName {
                first: first.into(),
                last: last.into(),
            }),
            ..f.start(SCOUT)
        }))
    };
    assert_eq!(named("Ana", ""), Vec::new());
    assert_eq!(named("Anastasia", "Velorinn"), Vec::new()); // 18 with the space
    assert!(named("Anastasiaa", "Velorinna").contains(&CreationIssue::NameTooLong(20)));
    assert!(named("", "Vel").contains(&CreationIssue::NameEmpty));
    assert!(named(" Ana", "Vel").contains(&CreationIssue::NameNotTrimmed));
    assert!(named("A\u{7}na", "").contains(&CreationIssue::NameNotPrintable));
    assert!(named("Ana", "Badger").contains(&CreationIssue::NameFiltered));
    assert!(named("ABAD", "").contains(&CreationIssue::NameFiltered));
    assert!(
        issues(f.check(&PlayerSpec {
            name: None,
            ..f.start(SCOUT)
        }))
        .contains(&CreationIssue::NameMissing)
    );
    assert_eq!(f.filter.entries(), ["bad"]);
}

fn world_with(rules: &RulesTables, sheet: CreatureSheet) -> (World, cotoroid_protocol::EntityId) {
    let mut world = World::new(0);
    let id = world.spawn(
        EntityKind::Player,
        Position::new(0, 0, 0),
        Facing(0),
        0,
        None,
    );
    assert!(world.set_sheet(id, sheet));
    world.set_rules(Arc::new(rules.clone()));
    (world, id)
}

#[test]
fn creation_and_level_up_agree_on_the_level_one_step() {
    let f = Fixture::new();
    let spec = f.start(SCOUT);
    let view = creation_view(&f.tables(), &spec);
    let options = view.options.unwrap();
    // A creature with no class level at the same abilities, asked the
    // level-up query in a world.
    let sheet = CreatureSheet {
        abilities: spec.abilities.unwrap(),
        origin: SheetOrigin::Player(spec.clone()),
        ..CreatureSheet::default()
    };
    let (world, id) = world_with(&f.rules, sheet);
    let mut from_world = world.level_up_options(id).unwrap();
    from_world
        .classes
        .retain(|c| is_creation_class_label(&c.class.label));
    from_world.actor = CREATION_ACTOR;
    assert_eq!(options, from_world);
    assert_eq!((options.level, options.new_level), (0, 1));
    // The level-up options list the same skill points the fill spends from.
    let scout = options
        .classes
        .iter()
        .find(|c| c.class.row == SCOUT)
        .unwrap();
    assert_eq!(scout.skill_points, 20);
    assert_eq!(scout.feat_picks, [1, 0]);
}

#[test]
fn the_preview_numbers_are_the_worlds_sheet_numbers() {
    let f = Fixture::new();
    for class in [SOLDIER, SCOUT, SCOUNDREL] {
        let spec = f.start(class);
        let v = creation_view(&f.tables(), &spec);
        let preview = v.preview.unwrap();
        let (world, id) = world_with(&f.rules, v.sheet.unwrap());
        let sheet = world.character_sheet_view(id).unwrap();
        assert_eq!(preview.vitality, sheet.max_hit_points);
        assert_eq!(preview.defence, sheet.defence);
        assert_eq!(preview.saves, sheet.saves);
        assert_eq!(preview.melee_attack_bonus, sheet.melee_attack_bonus);
        assert_eq!(preview.ranged_attack_bonus, sheet.ranged_attack_bonus);
        assert_eq!(preview.force_points, 0);
        let totals: Vec<i32> = preview.skills.iter().map(|s| s.total).collect();
        let values: Vec<i32> = sheet.skills.iter().map(|s| s.value).collect();
        assert_eq!(totals, values);
        assert_eq!(sheet.name.as_deref(), Some("Ana Vel"));
    }
}

#[test]
fn the_world_fill_equals_the_preview_and_does_not_repeat() {
    let f = Fixture::new();
    let spec = f.start(SCOUT);
    let preview = build_player_sheet(&f.tables(), &spec).unwrap();
    let built = spec
        .build_full(
            Some(&f.classes),
            Some(&f.portraits),
            &mut SheetReport::default(),
        )
        .unwrap();
    let (mut world, id) = world_with(&f.rules, built.sheet);
    crate::effects::progression::fill_player(&mut world, id, true);
    assert_eq!(world.sheet(id).unwrap(), &preview);
    // A carried or restored sheet is not filled again.
    crate::effects::progression::fill_player(&mut world, id, false);
    assert_eq!(world.sheet(id).unwrap(), &preview);
    assert_eq!(preview.progression.skills, vec![2, 4, 2]);
    let _ = SkillId(0);
}

fn arb_spec() -> impl Strategy<Value = PlayerSpec> {
    (
        prop::collection::vec((-2i32..6, -1i32..4), 0..3),
        prop::option::of(-1i32..3),
        prop::option::of(prop::array::uniform6(5i32..21)),
        prop::collection::vec((-1i32..5, -2i32..6), 0..4),
        prop::collection::vec(-1i32..8, 0..3),
        prop::option::of(-1i32..6),
        prop::option::of(("[A-Za-z ]{0,12}", "[a-z\u{7}]{0,10}")),
        any::<bool>(),
    )
        .prop_map(
            |(classes, gender, abilities, skills, feats, portrait, name, creation)| PlayerSpec {
                classes: classes
                    .into_iter()
                    .map(|(c, l)| PlayerClass {
                        class: crate::creature::ClassRef::Row(c),
                        level: l,
                    })
                    .collect(),
                gender,
                abilities: abilities.map(AbilityScores::from_array),
                skills,
                feats,
                portrait,
                name: name.map(|(first, last)| PlayerName { first, last }),
                creation,
                ..PlayerSpec::default()
            },
        )
}

/// A legal draft: a creation class, female or male, a point spread within
/// the pool, skills within the template or empty, the recommended feat or
/// none, a matching portrait or none.
fn arb_legal() -> impl Strategy<Value = (i32, i32, [i32; 6], bool, bool, bool)> {
    (
        0i32..3,
        0i32..2,
        prop::array::uniform6(8i32..15),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
}

proptest! {
    #[test]
    fn the_query_and_the_check_never_panic(spec in arb_spec()) {
        let f = Fixture::new();
        let v = creation_view(&f.tables(), &spec);
        let checked = f.check(&spec);
        prop_assert_eq!(checked.err().unwrap_or_default(), v.issues);
        let _ = build_player_sheet(&f.tables(), &spec);
    }

    #[test]
    fn an_accepted_draft_builds_the_previewed_player(
        (class, gender, scores, name_skills, name_feat, with_portrait) in arb_legal()
    ) {
        let f = Fixture::new();
        prop_assume!(cotoroid_rules::point_buy_cost(scores).is_some_and(|c| c <= 30));
        let mut spec = PlayerSpec {
            abilities: Some(AbilityScores::from_array(scores)),
            portrait: None,
            ..start_as_spec(&f.rules, &f.portraits, class, gender, Some(PlayerName {
                first: "Kel".into(),
                last: String::new(),
            }))
        };
        if with_portrait {
            spec.portrait = f
                .portraits
                .rows()
                .find(|(_, p)| p.for_pc && p.sex == Some(gender) && p.race == Some(6))
                .map(|(r, _)| r);
        }
        let view = creation_view(&f.tables(), &spec);
        let rec = view.recommended.clone().unwrap();
        if name_skills {
            spec.skills = rec.skills.clone();
        }
        if name_feat {
            spec.feats = rec.feats.clone();
        }
        prop_assert_eq!(f.check(&spec), Ok(()));
        let view = creation_view(&f.tables(), &spec);
        // The world path: build the spec and fill it as the module load does.
        let built = spec
            .build_full(Some(&f.classes), Some(&f.portraits), &mut SheetReport::default())
            .unwrap();
        let (mut world, id) = world_with(&f.rules, built.sheet);
        crate::effects::progression::fill_player(&mut world, id, true);
        prop_assert_eq!(Some(world.sheet(id).unwrap()), view.sheet.as_ref());
        let sheet = world.character_sheet_view(id).unwrap();
        let preview = view.preview.unwrap();
        prop_assert_eq!(preview.vitality, sheet.max_hit_points);
        prop_assert_eq!(preview.defence, sheet.defence);
        prop_assert_eq!(preview.saves, sheet.saves);
    }
}

#[test]
fn kotor_one_keeps_its_creation_classes_and_default_player() {
    let f = Fixture::new();
    assert_eq!(f.classes.default_label(), "scout");
    for label in ["soldier", "Scout", "SCOUNDREL"] {
        assert!(f.classes.is_creation_class_label(label));
    }
    assert!(!f.classes.is_creation_class_label("jediguardian"));
    assert_eq!(f.classes.default_player_class(), Some((SCOUT, false)));
    assert_eq!(f.check(&f.start(SCOUT)), Ok(()));
    let jedi = f.start(JEDI);
    assert_eq!(
        issues(f.check(&jedi)),
        vec![CreationIssue::NotACreationClass(JEDI)]
    );
    // The K1-only wrapper agrees.
    assert_eq!(
        jedi.check_creation(&f.rules, &f.portraits, &f.filter),
        f.check(&jedi)
    );
}

#[test]
fn kotor_two_creation_offers_the_jedi_classes_and_refuses_the_soldier() {
    let f = Fixture::for_game(GameId::K2, "JediGuardian");
    assert_eq!(f.classes.default_label(), "jediguardian");
    assert_eq!(f.check(&f.start(JEDI)), Ok(()));
    assert_eq!(
        issues(f.check(&f.start(SOLDIER))),
        vec![CreationIssue::NotACreationClass(SOLDIER)]
    );
    // The view lists only the game's classes.
    let view = creation_view(&f.tables(), &PlayerSpec::default());
    let labels: Vec<&str> = view
        .classes
        .iter()
        .map(|c| c.class.label.as_str())
        .collect();
    assert_eq!(labels.len(), 1);
    assert!(labels[0].eq_ignore_ascii_case("jediguardian"));
    // A Jedi player builds through the same path without error.
    let sheet = build_player_sheet(&f.tables(), &f.start(JEDI)).unwrap();
    assert_eq!(sheet.classes.len(), 1);
}

#[test]
fn the_default_player_class_follows_the_game() {
    let k2 = Fixture::for_game(GameId::K2, "JediGuardian");
    assert_eq!(k2.classes.default_player_class(), Some((JEDI, false)));
    // A spec naming no class resolves to the JediGuardian row in creation.
    let view = creation_view(&k2.tables(), &PlayerSpec::default());
    assert_eq!(view.class, Some(JEDI));
    // A K2 table without the label falls back to the first player class.
    let k1_table_in_k2 = Fixture::for_game(GameId::K2, "JediX");
    assert_eq!(
        k1_table_in_k2.classes.default_player_class(),
        Some((SOLDIER, true))
    );
    // And the header note names the label that was looked for.
    let mut report = SheetReport::default();
    PlayerSpec::default()
        .build_full(Some(&k1_table_in_k2.classes), None, &mut report)
        .unwrap();
    assert!(report.player_class_fallback);
    assert!(report.header_notes()[0].contains("`jediguardian`"));
}
