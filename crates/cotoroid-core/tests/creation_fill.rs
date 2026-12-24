// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The player's level-1 picks (ADR-0044) and its name
//! (ADR-0044 piece b) on the synthetic module with the synthetic rules tables
//! of `cotoroid-rules`. No game content: every number is made up.
//!
//! The synthetic tables have no `scout` label, so the default player is the
//! first player class, `Alpha` (row 0; codes `aa`): Intelligence 10, skill
//! base 2, so `(2 / 2 + 0) × 4 = 4` points at level 1. Its class skills are
//! SkillOne (row 0, `aa_reco` 1) and SkillThree (row 2, `aa_reco` 2); it is
//! granted GrantA (feat 3) and has one regular pick, which the recommended
//! policy gives to Basic (feat 0, `aa_recom` 1).

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    AbilityScores, CreatureSheet, LoadOptions, PlayerName, PlayerSpec, SheetOrigin, World,
    determinism_hash, load_module_with_player,
};
use cotoroid_formats::twoda::TwoDa;

use combat_common::{module, num, player};
use scripts_common::{TestModule, call, d, s};

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
    }
}

fn load(m: &TestModule, spec: &PlayerSpec) -> World {
    load_module_with_player(&m.manager(), SYNTHETIC_MODULE, 0, &options(), spec)
        .expect("loads")
        .world
}

/// The spec of the other tests: the default with a model.
fn default_spec() -> PlayerSpec {
    PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    }
}

fn sheet(world: &World) -> CreatureSheet {
    world.sheet(player()).unwrap().clone()
}

/// The sheet with its origin taken off (the origin holds the spec itself).
fn without_origin(mut s: CreatureSheet) -> CreatureSheet {
    s.origin = SheetOrigin::Template;
    s
}

#[test]
fn the_default_player_holds_the_template_skills_and_the_recommended_feat_cc_10() {
    let world = load(&module(), &default_spec());
    let s = sheet(&world);
    assert_eq!(s.classes[0].class, 0);
    // SkillOne to its cap of 4: all 4 points.
    assert_eq!(s.progression.skills, vec![4]);
    assert_eq!(s.progression.skill_points, 0);
    // GrantA granted, then the pick: Basic.
    assert_eq!(s.progression.feats, vec![3, 0]);
    assert_eq!(s.progression.feat_picks, [0, 0]);
    // The picks are in the sheet, not in the spec's header.
    assert_eq!(
        default_spec().header(),
        r#"{"classes":[],"gender":null,"appearance":0,"abilities":null}"#
    );
}

#[test]
fn named_skills_win_and_the_feat_is_still_filled() {
    let spec = PlayerSpec {
        skills: vec![(2, 2)],
        ..default_spec()
    };
    let s = sheet(&load(&module(), &spec));
    assert_eq!(s.progression.skills, vec![0, 0, 2]);
    assert_eq!(s.progression.skill_points, 2, "2 of 4 points spent");
    assert_eq!(s.progression.feats, vec![3, 0]);
    // And the other way round: a named feat, the template skills.
    let spec = PlayerSpec {
        feats: vec![5],
        ..default_spec()
    };
    let s = sheet(&load(&module(), &spec));
    assert_eq!(s.progression.skills, vec![4]);
    assert_eq!(s.progression.feats, vec![3, 5]);
}

#[test]
fn the_default_spec_and_start_as_build_the_same_player() {
    // "Start as" the default class: the class named, the gender, the class's
    // default abilities, no picks named, no name, not a creation spec.
    let start = PlayerSpec {
        classes: vec!["0".parse().unwrap()],
        gender: Some(1),
        abilities: Some(AbilityScores::from_array([16, 14, 14, 10, 12, 10])),
        ..default_spec()
    };
    assert!(!start.creation && start.name.is_none());
    let a = load(&module(), &default_spec());
    let b = load(&module(), &start);
    assert_eq!(without_origin(sheet(&a)), without_origin(sheet(&b)));
}

#[test]
fn the_same_spec_gives_the_same_hash_twice() {
    let spec = PlayerSpec {
        name: Some(PlayerName {
            first: "Ana".into(),
            last: "Vel".into(),
        }),
        creation: true,
        ..default_spec()
    };
    let hash = || {
        let mut world = load(&module(), &spec);
        let mut last = String::new();
        for _ in 0..3 {
            let (events, snapshot) = world.step(&[]);
            last = determinism_hash(&events, &snapshot).unwrap();
        }
        (last, sheet(&world))
    };
    assert_eq!(hash(), hash());
    // The creation fields enter the header only when set.
    let header = spec.header();
    assert!(
        header.ends_with(r#""name":{"first":"Ana","last":"Vel"},"creation":true}"#),
        "{header}"
    );
}

#[test]
fn get_name_of_the_player_answers_the_spec_name() {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    cat.push_row(vec![Some("n0".into()), Some("Number".into())]);
    m.file("globalcat.2da", cat.to_binary().unwrap());
    m.script(
        "syn_load",
        vec![d(
            "SetGlobalNumber",
            vec![
                s("n0"),
                call(
                    "GetStringLength",
                    vec![call("GetName", vec![call("GetFirstPC", vec![])])],
                ),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let length = |name: Option<PlayerName>| {
        let spec = PlayerSpec {
            name,
            ..default_spec()
        };
        let mut world = load(&m, &spec);
        for _ in 0..2 {
            world.step(&[]);
        }
        (num(&world, "n0"), sheet(&world).name)
    };
    let name = PlayerName {
        first: "Ana".into(),
        last: "Vel".into(),
    };
    assert_eq!(length(Some(name.clone())), (Some(7), Some(name)));
    assert_eq!(length(None), (Some(0), None));
}
