// SPDX-License-Identifier: GPL-3.0-or-later

//! The recommended automatic level-up (`cotoroid_rules::recommended`,
//! ADR-0027 amendment 4, register rows `CP-4` to `CP-7`) against
//! hand-computed expectations from small synthetic tables.

use cotoroid_rules::testing::{synthetic_source, table};
use cotoroid_rules::{
    ClassId, FeatId, FeatSlots, PickState, RulesTables, SkillId, SpellId,
    auto_ability_picks_highest,
};

const ALPHA: ClassId = ClassId(0);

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
    "aa_list",
    "aa_granted",
    "aa_recom",
    "bb_list",
    "bb_granted",
    "bb_recom",
    "cc_list",
    "cc_granted",
    "cc_recom",
];

/// A feat row for class `aa`: list 0 (a regular pick), the given
/// recommendation and prerequisite feat; the other classes cannot take it.
fn feat_row<'a>(label: &'a str, recom: &'a str, prereq: &'a str) -> [&'a str; 22] {
    [
        label, "1", "2", "ic", "****", prereq, "****", "****", "****", "****", "****", "0", label,
        "0", "-1", recom, "4", "-1", "****", "4", "-1", "****",
    ]
}

fn tables() -> RulesTables {
    let mut source = synthetic_source();
    // Four feats for `aa`: "Plain" (no rank), "Late" (rank 5), "Early"
    // (rank 2) and "Chain" (rank 1, needs "Early").
    source.insert(
        "feat",
        table(
            &FEAT_COLUMNS,
            &[
                &feat_row("Plain", "****", "****"),
                &feat_row("Late", "5", "****"),
                &feat_row("Early", "2", "****"),
                &feat_row("Chain", "1", "2"),
            ],
        ),
    );
    // Four skills: class skills 0 (rank 3), 1 (rank 1) and 2 (no rank), and
    // a cross-class skill 3 (rank 2, usable by every class).
    source.insert(
        "skills",
        table(
            &[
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
                "aa_class",
                "aa_reco",
                "bb_class",
                "bb_reco",
                "cc_class",
                "cc_reco",
                "droidcanuse",
                "npccanuse",
            ],
            &[
                &[
                    "S0", "1", "1", "i", "1", "INT", "0", "1", "0", "S0", "1", "3", "0", "****",
                    "0", "****", "1", "1",
                ],
                &[
                    "S1", "1", "1", "i", "1", "INT", "0", "1", "0", "S1", "1", "1", "0", "****",
                    "0", "****", "1", "1",
                ],
                &[
                    "S2", "1", "1", "i", "1", "INT", "0", "1", "0", "S2", "1", "****", "0", "****",
                    "0", "****", "1", "1",
                ],
                &[
                    "S3", "1", "1", "i", "1", "INT", "0", "1", "0", "S3", "0", "2", "0", "****",
                    "0", "****", "1", "1",
                ],
            ],
        ),
    );
    // Three Force powers for the class label `Alpha`.
    source.insert(
        "spells",
        table(
            &[
                "label",
                "name",
                "forcepoints",
                "masterspell",
                "usertype",
                "prerequisites",
                "alpha",
                "light_recom",
                "dark_recom",
            ],
            &[
                &["P0", "1", "1", "****", "1", "****", "0", "3", "1"],
                &["P1", "2", "1", "****", "1", "****", "0", "1", "****"],
                &["P2", "3", "1", "****", "1", "****", "0", "****", "2"],
            ],
        ),
    );
    RulesTables::load(&source).expect("synthetic tables load")
}

fn state<'a>(level: u32, feats: &'a [i32], ranks: &'a [i32], powers: &'a [i32]) -> PickState<'a> {
    PickState {
        character_level: level,
        feats,
        ranks,
        powers,
        player: true,
    }
}

#[test]
fn skills_are_bought_a_rank_a_pass_in_recommendation_order_cp_5() {
    let t = tables();
    // Order: S1 (rank 1), S3 (rank 2, cross-class, cost 2), S0 (3), S2 (none).
    // Five points: one pass costs 1 + 2 + 1 + 1.
    assert_eq!(
        t.auto_skill_picks_recommended(ALPHA, 1, &[], 5),
        vec![
            (SkillId(0), 1),
            (SkillId(1), 1),
            (SkillId(2), 1),
            (SkillId(3), 1)
        ]
    );
    // Three points: S1, then S3 (2) and nothing else.
    assert_eq!(
        t.auto_skill_picks_recommended(ALPHA, 1, &[], 3),
        vec![(SkillId(1), 1), (SkillId(3), 1)]
    );
    // One point: the top-ranked skill only.
    assert_eq!(
        t.auto_skill_picks_recommended(ALPHA, 1, &[], 1),
        vec![(SkillId(1), 1)]
    );
    // The plain policy would have started with the first class skill.
    assert_eq!(t.auto_skill_picks(ALPHA, 1, &[], 1), vec![(SkillId(0), 1)]);
    // A skill at its cap is passed over: S1 has 4 ranks (class cap 4).
    assert_eq!(
        t.auto_skill_picks_recommended(ALPHA, 1, &[0, 4], 1),
        vec![(SkillId(0), 1)]
    );
    // No points, no picks; twice the same.
    assert!(t.auto_skill_picks_recommended(ALPHA, 1, &[], 0).is_empty());
    let picks = t.auto_skill_picks_recommended(ALPHA, 1, &[], 7);
    assert_eq!(picks, t.auto_skill_picks_recommended(ALPHA, 1, &[], 7));
    // What it buys is exactly what the check charges.
    let cost = t.check_skill_picks(ALPHA, 1, &[], &picks, 7).expect("fits");
    assert!(cost <= 7);
}

#[test]
fn feats_follow_the_recommendation_rank_then_table_order_cp_4() {
    let t = tables();
    let slots = |regular, bonus| FeatSlots { regular, bonus };
    // "Chain" (rank 1) needs "Early" first, so "Early" (rank 2) goes first,
    // then "Chain", then "Late" (5), then the unranked "Plain".
    assert_eq!(
        t.auto_feat_picks_recommended(ALPHA, &state(1, &[], &[], &[]), slots(4, 0)),
        vec![
            (FeatId(2), false),
            (FeatId(3), false),
            (FeatId(1), false),
            (FeatId(0), false)
        ]
    );
    // The plain policy goes by table order.
    assert_eq!(
        t.auto_feat_picks(ALPHA, &state(1, &[], &[], &[]), slots(1, 0)),
        vec![(FeatId(0), false)]
    );
    // A held feat is skipped; fewer feats come back when the table runs out.
    assert_eq!(
        t.auto_feat_picks_recommended(ALPHA, &state(1, &[2], &[], &[]), slots(2, 0)),
        vec![(FeatId(3), false), (FeatId(1), false)]
    );
    // No picks, no feats.
    assert!(
        t.auto_feat_picks_recommended(ALPHA, &state(1, &[], &[], &[]), slots(0, 0))
            .is_empty()
    );
}

#[test]
fn powers_follow_the_light_or_dark_rank_cp_6() {
    let t = tables();
    let st = state(1, &[], &[], &[]);
    // Light: P1 (1), P0 (3), then the unranked P2.
    assert_eq!(
        t.auto_power_picks_recommended(ALPHA, &st, 3, true),
        vec![SpellId(1), SpellId(0), SpellId(2)]
    );
    // Dark: P0 (1), P2 (2), then the unranked P1.
    assert_eq!(
        t.auto_power_picks_recommended(ALPHA, &st, 3, false),
        vec![SpellId(0), SpellId(2), SpellId(1)]
    );
    // Known powers are not offered again.
    assert_eq!(
        t.auto_power_picks_recommended(ALPHA, &state(1, &[], &[], &[1]), 1, true),
        vec![SpellId(0)]
    );
    assert!(
        t.auto_power_picks_recommended(ALPHA, &st, 0, true)
            .is_empty()
    );
}

#[test]
fn ability_points_go_to_the_highest_base_ability_cp_7() {
    assert_eq!(
        auto_ability_picks_highest(1, [13, 16, 12, 13, 10, 12]),
        vec![(1, 1)]
    );
    // A tie goes to the first (script order).
    assert_eq!(
        auto_ability_picks_highest(1, [20, 14, 20, 10, 12, 8]),
        vec![(0, 1)]
    );
    assert_eq!(
        auto_ability_picks_highest(2, [10, 10, 10, 10, 10, 15]),
        vec![(5, 2)]
    );
    assert!(auto_ability_picks_highest(0, [10; 6]).is_empty());
    assert!(auto_ability_picks_highest(-1, [10; 6]).is_empty());
}

#[test]
fn the_creation_template_fills_each_skill_to_its_cap_in_recommendation_order_cc_4() {
    let t = tables();
    // Order: S1 (rank 1), S3 (rank 2, cross-class: cost 2, cap 2), S0 (3),
    // S2 (no rank, last). Class caps 4 at level 1.
    // 13 points: S1 to 4 (4), S3 to 2 (4), S0 to 4 (4), then S2 takes the
    // one point left: the unranked skill comes last.
    assert_eq!(
        t.auto_skill_picks_template(ALPHA, 1, &[], 13),
        vec![
            (SkillId(0), 4),
            (SkillId(1), 4),
            (SkillId(2), 1),
            (SkillId(3), 2)
        ]
    );
    // 20 points: everything at its cap (16), 4 points left unspent.
    let all = t.auto_skill_picks_template(ALPHA, 1, &[], 20);
    assert_eq!(
        all,
        vec![
            (SkillId(0), 4),
            (SkillId(1), 4),
            (SkillId(2), 4),
            (SkillId(3), 2)
        ]
    );
    assert_eq!(t.check_skill_picks(ALPHA, 1, &[], &all, 20), Ok(16));
    // 6 points: S1 to 4, then S3 takes the one rank 2 points still buy
    // (a partial fill when the points run short).
    assert_eq!(
        t.auto_skill_picks_template(ALPHA, 1, &[], 6),
        vec![(SkillId(1), 4), (SkillId(3), 1)]
    );
    // 5 points: S1 to 4; one point does not buy S3 (cost 2), so S0 takes it.
    assert_eq!(
        t.auto_skill_picks_template(ALPHA, 1, &[], 5),
        vec![(SkillId(0), 1), (SkillId(1), 4)]
    );
    // Ranks already held count against the cap; a point nothing can use is
    // left unspent: S0..S2 full, 3 points buy one rank of S3 and leave 1.
    assert_eq!(
        t.auto_skill_picks_template(ALPHA, 1, &[4, 4, 4], 3),
        vec![(SkillId(3), 1)]
    );
    // No points or negative points: nothing.
    assert!(t.auto_skill_picks_template(ALPHA, 1, &[], 0).is_empty());
    assert!(t.auto_skill_picks_template(ALPHA, 1, &[], -3).is_empty());
    // The round-robin policy spreads the same 13 points differently.
    assert_ne!(
        t.auto_skill_picks_recommended(ALPHA, 1, &[], 13),
        t.auto_skill_picks_template(ALPHA, 1, &[], 13)
    );
}
