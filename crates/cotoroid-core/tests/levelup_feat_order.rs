// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a set of feats fits the regular and bonus picks
//! of a level does not depend on the order they are named in. Synthetic
//! tables only: a regular-only feat (0) and a feat on both lists (1), one
//! regular and one bonus pick at Beta level 2.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{AbilityScores, LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, LevelUpChoices, LevelUpRefusal, RejectReason,
};

use combat_common::{cmd, module, outcome, player};
use scripts_common::{E, St, TestModule, call, d};

/// `table` with `(row, column, value)` cells replaced.
fn edited(table: &TwoDa, edits: &[(usize, &str, &str)]) -> TwoDa {
    let columns: Vec<String> = (0..table.column_count())
        .map(|c| {
            // Column names are not exposed by index; find by probing.
            [
                "label",
                "name",
                "description",
                "icon",
                "mincharlevel",
                "prereqfeat1",
                "prereqfeat2",
                "successor",
                "masterfeat",
                "orreqfeat0",
                "reqskill",
                "allclassescanuse",
                "constant",
                "aa_list",
                "aa_granted",
                "aa_recom",
                "bb_list",
                "bb_granted",
                "bb_recom",
                "cc_list",
                "cc_granted",
                "cc_recom",
                "aa_reg",
                "aa_bon",
                "bb_reg",
                "bb_bon",
                "cc_reg",
                "cc_bon",
            ]
            .iter()
            .find(|n| table.column_index(n) == Some(c))
            .expect("known column")
            .to_string()
        })
        .collect();
    let mut out = TwoDa::new(columns.clone());
    for r in 0..table.row_count() {
        let cells = columns
            .iter()
            .enumerate()
            .map(
                |(c, name)| match edits.iter().find(|(er, ec, _)| *er == r && ec == name) {
                    Some((_, _, v)) => (*v != "****").then(|| (*v).to_owned()),
                    None => table.cell(r, c).map(str::to_owned),
                },
            )
            .collect();
        out.push_row(cells);
    }
    out
}

fn tables() -> TestModule {
    tables_with(&[])
}

/// [`tables`] with `extra` cells of `feat.2da` set first (they win over the
/// defaults below).
fn tables_with(extra: &[(usize, &str, &str)]) -> TestModule {
    let mut m = module();
    m.file("globalcat.2da", {
        let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
        for i in 0..10 {
            cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
        }
        cat.to_binary().expect("2da")
    });

    let feat = &cotoroid_rules::testing::feat();
    let featgain = &cotoroid_rules::testing::featgain();
    // Feat 1 is on both lists of Beta and asks for nothing; Beta level 2
    // gains one regular and one bonus pick.
    let mut cells: Vec<(usize, &str, &str)> = extra.to_vec();
    cells.extend([
        (1, "bb_list", "1"),
        (1, "mincharlevel", "****"),
        (1, "prereqfeat1", "****"),
    ]);
    m.file("feat.2da", edited(feat, &cells).to_binary().expect("2da"));
    m.file(
        "featgain.2da",
        edited(featgain, &[(1, "bb_reg", "1"), (1, "bb_bon", "1")])
            .to_binary()
            .expect("2da"),
    );
    let load: Vec<St> = vec![d(
        "GiveXPToCreature",
        vec![call("GetFirstPC", vec![]), E::I(1000)],
    )];
    m.script("syn_load", load);
    m.on_module_load("syn_load");

    m
}

fn world() -> World {
    world_with(&tables(), &[], &[])
}

/// The level-up world on `m`, the player holding `feats` and `ranks` (skill
/// ranks by row) before the level.
fn world_with(m: &TestModule, feats: &[i32], ranks: &[i32]) -> World {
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
        &PlayerSpec {
            classes: vec!["beta:1".parse().expect("class")],
            appearance: Some(0),
            abilities: Some(AbilityScores::from_array([10, 10, 12, 14, 10, 10])),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world;
    let mut sheet = world.sheet(player()).cloned().expect("sheet");
    sheet.progression.skills = ranks.to_vec();
    sheet.progression.skill_points = 0;
    sheet.progression.feat_picks = [0, 0];
    sheet.progression.feats.retain(|f| *f != 0 && *f != 1);
    sheet.progression.feats.extend_from_slice(feats);
    assert_eq!(world.restore_sheets([(player(), sheet)]), 0);
    for _ in 0..2 {
        world.step(&[]);
    }
    world
}

fn try_level(feats: Vec<i32>) -> (Option<LevelUpRefusal>, [i32; 2], Vec<i32>) {
    try_level_in(world(), vec![(1, 4)], feats)
}

fn try_level_in(
    mut world: World,
    skills: Vec<(i32, u32)>,
    feats: Vec<i32>,
) -> (Option<LevelUpRefusal>, [i32; 2], Vec<i32>) {
    let events = world
        .step(&[cmd(
            1,
            CoreCommand::LevelUp {
                actor: player(),
                choices: LevelUpChoices {
                    skills,
                    powers: vec![0],
                    feats,
                    ..LevelUpChoices::default()
                },
            },
        )])
        .0;
    let refusal = match outcome(&events, 1) {
        Some(CommandOutcome::Rejected(RejectReason::CannotLevelUp(r))) => Some(r),
        _ => None,
    };
    let sheet = world.sheet(player()).expect("sheet");
    (
        refusal,
        sheet.progression.feat_picks,
        sheet.progression.feats.clone(),
    )
}

#[test]
fn the_order_of_feat_picks_does_not_decide_whether_they_fit() {
    let (a, picks_a, feats_a) = try_level(vec![0, 1]);
    assert_eq!(a, None, "regular-only first");
    let (b, picks_b, feats_b) = try_level(vec![1, 0]);
    assert_eq!(b, None, "the feat on both lists first");
    assert_eq!(picks_a, picks_b);
    assert_eq!(picks_a, [0, 0]);
    let (mut fa, mut fb) = (feats_a, feats_b);
    fa.sort_unstable();
    fb.sort_unstable();
    assert_eq!(fa, fb);
    assert!(fa.contains(&0) && fa.contains(&1));
}

#[test]
fn a_repeated_feat_is_still_refused() {
    // Feat 0 named twice holds once, then is held: refused whatever the
    // picks left.
    let (r, _, _) = try_level(vec![0, 0]);
    assert_eq!(r, Some(LevelUpRefusal::BadFeat));
}

// ---- Requirements read the values from before the level ----------------------

#[test]
fn a_feat_picked_in_the_level_does_not_unlock_its_successor() {
    // Feat 1 needs feat 0 (its table default); both are on the picks.
    let m = tables_with(&[(1, "prereqfeat1", "0")]);
    let (r, _, feats) = try_level_in(world_with(&m, &[], &[]), vec![(1, 4)], vec![0, 1]);
    assert_eq!(r, Some(LevelUpRefusal::BadFeat), "feat 0 is not held yet");
    assert!(!feats.contains(&1));
    // Held before the level, it opens the successor.
    let (r, _, feats) = try_level_in(world_with(&m, &[0], &[]), vec![(1, 4)], vec![1]);
    assert_eq!(r, None);
    assert!(feats.contains(&1));
}

#[test]
fn a_skill_rank_bought_in_the_level_does_not_unlock_a_feat() {
    // Feat 1 needs a rank in skill 1.
    let m = tables_with(&[(1, "reqskill", "1")]);
    let (r, _, feats) = try_level_in(world_with(&m, &[], &[]), vec![(1, 4)], vec![1]);
    assert_eq!(
        r,
        Some(LevelUpRefusal::BadFeat),
        "the ranks are this level's"
    );
    assert!(!feats.contains(&1));
    // A rank held before the level does.
    let (r, _, feats) = try_level_in(world_with(&m, &[], &[0, 1]), vec![(1, 4)], vec![1]);
    assert_eq!(r, None);
    assert!(feats.contains(&1));
}

#[test]
fn the_automatic_fill_does_not_chain_feats_within_the_level() {
    // Feat 1 needs feat 0; the fill takes the first selectable feat for
    // each pick, and feat 0 taken first does not open feat 1.
    let m = tables_with(&[(1, "prereqfeat1", "0")]);
    let mut world = world_with(&m, &[], &[]);
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::LevelUp {
            actor: player(),
            choices: LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        },
    )]);
    assert!(
        !matches!(outcome(&events, 1), Some(CommandOutcome::Rejected(_))),
        "the level is taken"
    );
    let sheet = world.sheet(player()).expect("sheet");
    assert!(sheet.progression.feats.contains(&0));
    assert!(
        !sheet.progression.feats.contains(&1),
        "feat 1 waits for the next level"
    );
}
