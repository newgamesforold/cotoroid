// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid's level-up advice (`cotoroid_rules::advice`, ADR-0026 amendment
//! 26) against hand-computed expectations from small synthetic tables that
//! carry script constants. Nothing here is game content: the names are the
//! public script constants the advice keys on.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_rules::levelup::BuildStats;
use cotoroid_rules::testing::{classes, synthetic_source, table};
use cotoroid_rules::{ClassId, FeatId, FeatSlots, Held, PickState, RulesTables, SkillId};

const ALPHA: ClassId = ClassId(0);

/// The synthetic classes with Alpha's feat and skill tables renamed `JGD`,
/// so the Guardian's advice applies to it.
fn advised_classes() -> TwoDa {
    let base = classes();
    let mut out = TwoDa::new(base.columns.clone());
    for row in 0..base.row_count() {
        let cells = (0..base.column_count())
            .map(|col| {
                let name = base.columns[col].as_str();
                if row == 0 && (name == "featstable" || name == "skillstable") {
                    Some("JGD".to_owned())
                } else {
                    base.cell(row, col).map(str::to_owned)
                }
            })
            .collect();
        out.push_row(cells);
    }
    out
}

const FEAT_COLUMNS: [&str; 22] = [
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
    "jgd_list",
    "jgd_granted",
    "jgd_recom",
    "bb_list",
    "bb_granted",
    "bb_recom",
    "cc_list",
    "cc_granted",
    "cc_recom",
];

fn feat_row<'a>(constant: &'a str, recom: &'a str, prereq: &'a str) -> [&'a str; 22] {
    [
        constant, "1", "2", "ic", "****", prereq, "****", "****", "****", "****", "****", "0",
        constant, "0", "-1", recom, "4", "-1", "****", "4", "-1", "****",
    ]
}

fn skill_row<'a>(constant: &'a str, class_skill: &'a str, reco: &'a str) -> [&'a str; 18] {
    [
        constant,
        "1",
        "1",
        "i",
        "1",
        "INT",
        "0",
        "1",
        "0",
        constant,
        class_skill,
        reco,
        "0",
        "****",
        "0",
        "****",
        "1",
        "1",
    ]
}

fn tables(advised: bool) -> RulesTables {
    let mut source = synthetic_source();
    if advised {
        source.insert("classes", advised_classes());
    }
    let code = if advised { "jgd" } else { "aa" };
    let feat_columns: Vec<String> = FEAT_COLUMNS
        .iter()
        .map(|c| c.replace("jgd", code))
        .collect();
    let feat_columns: Vec<&str> = feat_columns.iter().map(String::as_str).collect();
    // The columns rank Cautious first and Gear Head second; the advice
    // lists Two-Weapon Fighting, then Toughness, then Two-Weapon Advanced
    // (which needs Two-Weapon Fighting), and neither of the others.
    source.insert(
        "feat",
        table(
            &feat_columns,
            &[
                &feat_row("FEAT_CAUTIOUS", "1", "****"),
                &feat_row("FEAT_TOUGHNESS", "****", "****"),
                &feat_row("FEAT_TWO_WEAPON_FIGHTING", "5", "****"),
                &feat_row("FEAT_TWO_WEAPON_ADVANCED", "****", "2"),
                &feat_row("FEAT_GEAR_HEAD", "2", "****"),
            ],
        ),
    );
    let skill_columns: Vec<String> = [
        "label",
        "name",
        "description",
        "icon",
        "untrained",
        "keyability",
        "armorcheckpenalty",
        "allclassescanuse",
        "hostileskill",
        "constant",
        "jgd_class",
        "jgd_reco",
        "bb_class",
        "bb_reco",
        "cc_class",
        "cc_reco",
        "droidcanuse",
        "npccanuse",
    ]
    .iter()
    .map(|c| c.replace("jgd", code))
    .collect();
    let skill_columns: Vec<&str> = skill_columns.iter().map(String::as_str).collect();
    // Stealth (class, column rank 1), Persuade (class, no rank), Repair
    // (cross-class, rank 2), Treat Injury (class, rank 3).
    source.insert(
        "skills",
        table(
            &skill_columns,
            &[
                &skill_row("SKILL_STEALTH", "1", "1"),
                &skill_row("SKILL_PERSUADE", "1", "****"),
                &skill_row("SKILL_REPAIR", "0", "2"),
                &skill_row("SKILL_TREAT_INJURY", "1", "3"),
            ],
        ),
    );
    RulesTables::load(&source).expect("synthetic tables load")
}

fn state<'a>(feats: &'a [i32]) -> PickState<'a> {
    PickState {
        character_level: 1,
        feats,
        ranks: &[],
        powers: &[],
        player: true,
    }
}

const STATS: BuildStats = BuildStats {
    abilities: [14, 14, 14, 14, 14, 14],
    attack_bonus: 1,
};

#[test]
fn an_unadvised_class_keeps_the_columns() {
    let t = tables(false);
    assert!(!t.has_advice(ALPHA));
    assert!(
        t.auto_skill_picks_advised(ALPHA, Held::default(), 1, &[], 6, true)
            .is_none()
    );
    let slots = FeatSlots {
        regular: 1,
        bonus: 0,
    };
    assert!(
        t.auto_feat_picks_advised_level(ALPHA, &state(&[]), &STATS, slots)
            .is_none()
    );
}

#[test]
fn feats_follow_the_advice_then_the_columns() {
    let t = tables(true);
    assert!(t.has_advice(ALPHA));
    let slots = |regular| FeatSlots { regular, bonus: 0 };
    // Two-Weapon Fighting, Toughness; Two-Weapon Advanced waits for its
    // prerequisite (a level reads the feats held before it), so the third
    // pick falls to the columns: Cautious, then Gear Head.
    assert_eq!(
        t.auto_feat_picks_advised_level(ALPHA, &state(&[]), &STATS, slots(4)),
        Some(vec![
            (FeatId(2), false),
            (FeatId(1), false),
            (FeatId(0), false),
            (FeatId(4), false)
        ])
    );
    // With Two-Weapon Fighting held, Two-Weapon Advanced comes after
    // Toughness and before anything the advice does not list.
    assert_eq!(
        t.auto_feat_picks_advised_level(ALPHA, &state(&[2]), &STATS, slots(2)),
        Some(vec![(FeatId(1), false), (FeatId(3), false)])
    );
    // The columns alone would have started with Cautious.
    assert_eq!(
        t.auto_feat_picks_recommended_stats_level(ALPHA, &state(&[]), &STATS, slots(1)),
        vec![(FeatId(0), false)]
    );
}

#[test]
fn skills_fill_to_the_cap_in_the_advised_order() {
    let t = tables(true);
    // The player: Persuade to its cap (4 at level 1), then Repair
    // (cross-class, 2 points a rank) with the last 2 points.
    assert_eq!(
        t.auto_skill_picks_advised(ALPHA, Held::default(), 1, &[], 6, true),
        Some(vec![(SkillId(1), 4), (SkillId(2), 1)])
    );
    // A Guardian companion: Treat Injury to its cap, then Repair.
    assert_eq!(
        t.auto_skill_picks_advised(ALPHA, Held::default(), 1, &[], 6, false),
        Some(vec![(SkillId(2), 1), (SkillId(3), 4)])
    );
    // Ranks already held count against the cap.
    assert_eq!(
        t.auto_skill_picks_advised(ALPHA, Held::default(), 1, &[0, 3], 3, true),
        Some(vec![(SkillId(1), 1), (SkillId(2), 1)])
    );
    // What it buys is exactly what the check charges.
    let picks = t
        .auto_skill_picks_advised(ALPHA, Held::default(), 1, &[], 9, true)
        .expect("advised");
    let cost = t.check_skill_picks(ALPHA, 1, &[], &picks, 9).expect("fits");
    assert!(cost <= 9);
}
