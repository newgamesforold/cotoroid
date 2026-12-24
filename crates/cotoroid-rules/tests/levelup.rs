// SPDX-License-Identifier: GPL-3.0-or-later

//! Level-up calculations (`cotoroid_rules::levelup`, ADR-0026 amendment 1)
//! against hand-computed expectations from the synthetic tables (see
//! `cotoroid_rules::testing`). Register ids name the provisional choices.

use cotoroid_rules::testing::{synthetic_source, table};
use cotoroid_rules::{
    CalcError, ClassId, ClassLevel, FeatId, FeatSlots, Held, PickError, PickState, RulesTables,
    Saves, SkillId, SpellId,
};

const ALPHA: ClassId = ClassId(0);
const BETA: ClassId = ClassId(1);
const GAMMA: ClassId = ClassId(2);

fn tables() -> RulesTables {
    RulesTables::load(&synthetic_source()).expect("synthetic tables load")
}

fn holding(classes: &[ClassId]) -> Held<'_> {
    Held {
        classes,
        feats: &[],
    }
}

fn cl(class: ClassId, levels: u32) -> ClassLevel {
    ClassLevel::new(class, levels)
}

/// The synthetic set with a `spells` table that has the columns the power
/// rules read: a level column named like the end of the class label `Beta`,
/// and a `prerequisites` column.
fn with_powers() -> RulesTables {
    let mut source = synthetic_source();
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
                "beta",
            ],
            &[
                &["PowerOne", "50", "1", "****", "1", "****", "0"],
                &["PowerTwo", "51", "3", "0", "1", "****", "3"],
                &["PowerThree", "52", "5", "****", "2", "****", "0"],
                &["PowerFour", "53", "5", "****", "1", "0_1", "1"],
                &["PowerFive", "54", "5", "****", "1", "1", "2"],
            ],
        ),
    );
    RulesTables::load(&source).expect("loads")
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

// ---- the gain of one level -----------------------------------------------------

#[test]
fn a_first_level_in_a_class_gives_the_hand_computed_gain() {
    let t = tables();
    // Alpha level 1: hit die 10 + Constitution modifier 2; attack table
    // 0 -> 1; fortitude 0 -> 2, reflex and will 0 -> 0; `aa_granted` 1 is
    // feat 3; `aa_reg` 1, `aa_bon` 0; half the skill base 2, plus intelligence 4,
    // times 4 for the first character level (ADR-0044).
    let g = t.level_gain(&[], ALPHA, 2, 4).expect("gain");
    assert_eq!((g.class_level, g.character_level), (1, 1));
    assert_eq!(g.hit_points, 12);
    assert_eq!(g.force_points, 0);
    assert_eq!(g.attack_bonus, 1);
    assert_eq!(
        g.saves,
        Saves {
            fortitude: 2,
            reflex: 0,
            will: 0
        }
    );
    assert_eq!(g.granted_feats, vec![FeatId(3)]);
    assert_eq!(
        g.feat_slots,
        FeatSlots {
            regular: 1,
            bonus: 0
        }
    );
    assert_eq!(g.skill_points, 20);
    assert_eq!(g.power_picks, 0);
}

#[test]
fn a_later_level_gives_the_difference_of_the_tables() {
    let t = tables();
    // Alpha 2 -> 3: attack 2 -> 3; fortitude 3 -> 3; reflex and will
    // 0 -> 1; feat 4 is granted at class level 3; `aa_reg` 1 at level 3;
    // half the skill base 2, plus 0, is 1.
    let g = t.level_gain(&[cl(ALPHA, 2)], ALPHA, 0, 0).expect("gain");
    assert_eq!((g.class_level, g.character_level), (3, 3));
    assert_eq!(g.hit_points, 10);
    assert_eq!(g.attack_bonus, 1);
    assert_eq!(
        g.saves,
        Saves {
            fortitude: 0,
            reflex: 1,
            will: 1
        }
    );
    assert_eq!(g.granted_feats, vec![FeatId(4)]);
    assert_eq!(g.feat_slots.regular, 1);
    assert_eq!(g.skill_points, 1);
}

#[test]
fn a_force_class_gains_its_force_die_and_powers() {
    let t = tables();
    // Beta 1 -> 2: hit die 8 - 1 = 7; Force die 6; attack 0 -> 1;
    // fortitude 0 -> 0, reflex and will 2 -> 3; feat 4 is granted to `bb` at
    // level 2; `classpowergain` row 2 is 1 power; (skill base 6 + 2) / 2 = 4.
    let g = t.level_gain(&[cl(BETA, 1)], BETA, -1, 2).expect("gain");
    assert_eq!(g.hit_points, 7);
    assert_eq!(g.force_points, 6);
    assert_eq!(g.attack_bonus, 1);
    assert_eq!(
        g.saves,
        Saves {
            fortitude: 0,
            reflex: 1,
            will: 1
        }
    );
    assert_eq!(g.granted_feats, vec![FeatId(4)]);
    assert_eq!(g.power_picks, 1);
    assert_eq!(g.skill_points, 4);
    // Level 3 gains 2 powers (the table's third row).
    let g = t.level_gain(&[cl(BETA, 2)], BETA, 0, 0).expect("gain");
    assert_eq!(g.power_picks, 2);
}

#[test]
fn a_new_class_starts_at_its_first_level_and_keeps_the_other_sums() {
    let t = tables();
    // Alpha 2 plus a first Beta level: attack 2 + 0 stays 2; saves gain the
    // Beta level-1 row (0, 2, 2); the class level is 1, the total 3.
    let g = t.level_gain(&[cl(ALPHA, 2)], BETA, 0, 0).expect("gain");
    assert_eq!((g.class_level, g.character_level), (1, 3));
    assert_eq!(g.attack_bonus, 0);
    assert_eq!(
        g.saves,
        Saves {
            fortitude: 0,
            reflex: 2,
            will: 2
        }
    );
    assert_eq!(g.power_picks, 1);
}

#[test]
fn a_gain_past_the_tables_or_for_an_unknown_class_is_an_error() {
    let t = tables();
    assert!(matches!(
        t.level_gain(&[cl(ALPHA, 6)], ALPHA, 0, 0),
        Err(CalcError::LevelOutOfRange { .. })
    ));
    assert!(matches!(
        t.level_gain(&[], ClassId(9), 0, 0),
        Err(CalcError::UnknownClass(9))
    ));
}

// ---- skills ------------------------------------------------------------------------

#[test]
fn skill_picks_are_checked_against_cost_cap_and_class_skills() {
    let t = tables();
    let alpha_skills = |picks: &[(SkillId, u32)], ranks: &[i32], points| {
        t.check_skill_picks(ALPHA, 1, ranks, picks, points)
    };
    // At character level 1 a class skill caps at 4 ranks and costs 1; a
    // cross-class skill caps at 2 and costs 2 (`calc.rs`).
    assert_eq!(
        alpha_skills(&[(SkillId(0), 3), (SkillId(1), 1)], &[], 5),
        Ok(5)
    );
    assert_eq!(
        alpha_skills(&[(SkillId(0), 3), (SkillId(1), 1)], &[], 4),
        Err(PickError::NotEnoughSkillPoints)
    );
    assert_eq!(
        alpha_skills(&[(SkillId(0), 5)], &[], 9),
        Err(PickError::BadSkill)
    );
    // Two picks of one skill add up against the cap; ranks held count too.
    assert_eq!(
        alpha_skills(&[(SkillId(0), 2), (SkillId(0), 3)], &[], 9),
        Err(PickError::BadSkill)
    );
    assert_eq!(
        alpha_skills(&[(SkillId(0), 2)], &[3], 9),
        Err(PickError::BadSkill)
    );
    assert_eq!(alpha_skills(&[(SkillId(0), 1)], &[3], 9), Ok(1));
    assert_eq!(
        alpha_skills(&[(SkillId(7), 1)], &[], 9),
        Err(PickError::BadSkill)
    );
    assert_eq!(alpha_skills(&[], &[], 0), Ok(0));
}

#[test]
fn a_skill_the_class_cannot_use_cannot_be_trained() {
    let mut source = synthetic_source();
    // Skill 1 is a cross-class skill for Alpha; make it unusable by every
    // class that does not list it (`allclassescanuse` 0).
    let skills = source.get_mut("skills").expect("skills");
    let column = skills.column_index("allclassescanuse").expect("column");
    skills.rows[1].cells[column] = Some("0".to_owned());
    let t = RulesTables::load(&source).expect("loads");
    assert!(!t.skill_trainable(ALPHA, SkillId(1)));
    assert!(t.skill_trainable(BETA, SkillId(1)), "its own class skill");
    assert!(t.skill_trainable(ALPHA, SkillId(0)));
    assert_eq!(
        t.check_skill_picks(ALPHA, 1, &[], &[(SkillId(1), 1)], 9),
        Err(PickError::BadSkill)
    );
}

#[test]
fn the_automatic_skill_policy_spreads_one_rank_a_pass_over_class_skills_first() {
    let t = tables();
    // Six points at level 1 for Alpha: skills 0 and 2 are class skills at
    // cost 1 (cap 4); three passes give each 3 ranks.
    assert_eq!(
        t.auto_skill_picks(ALPHA, 1, &[], 6),
        vec![(SkillId(0), 3), (SkillId(2), 3)]
    );
    // Ten points: the class skills reach the cap of 4 (8 points), the last
    // two go to the cross-class skill 1 (cost 2, one rank).
    assert_eq!(
        t.auto_skill_picks(ALPHA, 1, &[], 10),
        vec![(SkillId(0), 4), (SkillId(1), 1), (SkillId(2), 4)]
    );
    // Ranks held count against the cap: skill 0 has 3, skill 2 is at 4.
    assert_eq!(
        t.auto_skill_picks(ALPHA, 1, &[3, 0, 4], 3),
        vec![(SkillId(0), 1), (SkillId(1), 1)]
    );
    // No points, no picks; the policy is a pure function (twice the same).
    assert!(t.auto_skill_picks(ALPHA, 1, &[], 0).is_empty());
    assert_eq!(
        t.auto_skill_picks(BETA, 3, &[1], 7),
        t.auto_skill_picks(BETA, 3, &[1], 7)
    );
    // The cost is exactly what the check would charge.
    let picks = t.auto_skill_picks(ALPHA, 1, &[], 10);
    assert_eq!(t.check_skill_picks(ALPHA, 1, &[], &picks, 10), Ok(10));
}

// ---- feats ---------------------------------------------------------------------------

#[test]
fn feat_lists_and_prerequisites_decide_the_picks() {
    let t = tables();
    // Regular picks take `_list` 0 or 1, bonus picks 1 or 2. Alpha lists
    // feats 0 and 1 as 0; Beta lists feat 1 as 1; Gamma lists feat 2 as 0.
    assert!(t.feat_selectable(ALPHA, FeatId(0), false));
    assert!(!t.feat_selectable(ALPHA, FeatId(0), true));
    assert!(t.feat_selectable(BETA, FeatId(1), true));
    assert!(t.feat_selectable(BETA, FeatId(1), false));
    assert!(!t.feat_selectable(ALPHA, FeatId(2), false), "list 4");
    assert!(t.feat_selectable(GAMMA, FeatId(2), false));
    assert!(!t.feat_selectable(ALPHA, FeatId(3), false), "auto-granted");
    // Advanced (1): minimum character level 2 and feat 0.
    assert!(!t.feat_prerequisites_met(FeatId(1), &state(1, &[0], &[], &[])));
    assert!(!t.feat_prerequisites_met(FeatId(1), &state(2, &[], &[], &[])));
    assert!(t.feat_prerequisites_met(FeatId(1), &state(2, &[0], &[], &[])));
    // Master (2): level 4, feats 1 and 0, and a rank in skill 2.
    let master = |feats: &[i32], ranks: &[i32], level| {
        t.feat_prerequisites_met(FeatId(2), &state(level, feats, ranks, &[]))
    };
    assert!(master(&[1, 0], &[0, 0, 1], 4));
    assert!(!master(&[1, 0], &[0, 0, 0], 4));
    assert!(!master(&[1], &[0, 0, 1], 4));
    assert!(!master(&[1, 0], &[0, 0, 1], 3));
    // An "or" feat list needs one of them; a placeholder row never passes.
    assert!(!t.feat_prerequisites_met(FeatId(4), &state(9, &[], &[], &[])));
    assert!(t.feat_prerequisites_met(FeatId(4), &state(9, &[0], &[], &[])));
    assert!(!t.feat_prerequisites_met(FeatId(5), &state(9, &[0], &[], &[])));
    // A pick of a held feat is refused.
    assert_eq!(
        t.check_feat_pick(ALPHA, FeatId(0), false, &state(1, &[0], &[], &[])),
        Err(PickError::BadFeat)
    );
    assert_eq!(
        t.check_feat_pick(ALPHA, FeatId(0), false, &state(1, &[], &[], &[])),
        Ok(())
    );
}

#[test]
fn the_automatic_feat_policy_takes_the_first_allowed_feats_in_table_order() {
    let t = tables();
    let slots = |regular, bonus| FeatSlots { regular, bonus };
    // Beta at level 2 with two regular picks and one bonus pick: feat 0
    // first, then feat 1 (its prerequisite is the feat just picked); the
    // bonus list holds only feat 1, which is held by then.
    assert_eq!(
        t.auto_feat_picks(BETA, &state(2, &[], &[], &[]), slots(2, 1)),
        vec![(FeatId(0), false), (FeatId(1), false)]
    );
    // Beta with feat 0 held: one bonus pick takes feat 1.
    assert_eq!(
        t.auto_feat_picks(BETA, &state(2, &[0], &[], &[]), slots(0, 1)),
        vec![(FeatId(1), true)]
    );
    // Alpha at level 1: feat 0, then nothing allowed (feat 1 needs level 2).
    assert_eq!(
        t.auto_feat_picks(ALPHA, &state(1, &[], &[], &[]), slots(3, 0)),
        vec![(FeatId(0), false)]
    );
    // No picks, no feats.
    assert!(
        t.auto_feat_picks(ALPHA, &state(1, &[], &[], &[]), slots(0, 0))
            .is_empty()
    );
}

// ---- Force powers --------------------------------------------------------------------

#[test]
fn power_candidates_follow_usertype_level_master_and_prerequisites() {
    let t = with_powers();
    let candidates = |level, known: &[i32]| {
        t.power_candidates(BETA, &state(level, &[], &[], known))
            .into_iter()
            .map(|s| s.0)
            .collect::<Vec<_>>()
    };
    // Level 1: only PowerOne (level column 0); PowerTwo has level gate 3,
    // PowerThree is not a power (usertype 2), PowerFour needs 0 and 1,
    // PowerFive needs level 2.
    assert_eq!(candidates(1, &[]), vec![0]);
    // Known 0 at level 2: PowerTwo's level gate is 3, PowerFour needs 1,
    // PowerFive needs 1.
    assert_eq!(candidates(2, &[0]), Vec::<u32>::new());
    assert_eq!(candidates(3, &[0]), vec![1]);
    // Known 0 and 1 at level 3: PowerFour (prerequisites 0_1) and PowerFive
    // (prerequisite 1) open.
    assert_eq!(candidates(3, &[0, 1]), vec![3, 4]);
    // A class whose label no column ends with has no level gate (Alpha).
    let alpha: Vec<u32> = t
        .power_candidates(ALPHA, &state(1, &[], &[], &[0]))
        .into_iter()
        .map(|s| s.0)
        .collect();
    assert_eq!(alpha, vec![1]);
    assert!(t.power_learnable(BETA, SpellId(0), &state(1, &[], &[], &[])));
    assert!(!t.power_learnable(BETA, SpellId(0), &state(1, &[], &[], &[0])));
    assert!(!t.power_learnable(BETA, SpellId(99), &state(9, &[], &[], &[])));
}

#[test]
fn the_automatic_power_policy_takes_the_first_candidates_in_table_order() {
    let t = with_powers();
    let pick = |level, known: &[i32], n| {
        t.auto_power_picks(BETA, &state(level, &[], &[], known), n)
            .into_iter()
            .map(|s| s.0)
            .collect::<Vec<_>>()
    };
    // Known 0 at level 3, two picks: PowerTwo (1), then PowerFour (3) which
    // needs the power just picked.
    assert_eq!(pick(3, &[0], 2), vec![1, 3]);
    assert_eq!(pick(1, &[], 3), vec![0], "only one is learnable at level 1");
    assert!(pick(1, &[], 0).is_empty());
}

#[test]
fn the_synthetic_spells_table_without_columns_has_no_gate() {
    // The shared synthetic table: PowerOne and PowerTwo are powers
    // (usertype 1), PowerTwo upgrades PowerOne.
    let t = tables();
    let known: [i32; 0] = [];
    let picks = t.auto_power_picks(BETA, &state(1, &[], &[], &known), 2);
    assert_eq!(picks, vec![SpellId(0), SpellId(1)]);
}

/// The synthetic set with a `range` column: PowerOne has a range, PowerTwo
/// (no prerequisite) a blank one, and PowerThree upgrades PowerTwo with a
/// blank one too.
fn with_ranges() -> RulesTables {
    let mut source = synthetic_source();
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
                "range",
            ],
            &[
                &["PowerOne", "50", "1", "****", "1", "****", "M"],
                &["PowerTwo", "51", "0", "****", "1", "****", "****"],
                &["PowerThree", "52", "0", "****", "1", "1", "****"],
                &["AbilityFour", "53", "0", "****", "2", "****", "****"],
            ],
        ),
    );
    RulesTables::load(&source).expect("loads")
}

#[test]
fn a_conversation_power_is_for_the_player_character_only() {
    let t = with_ranges();
    // A blank `range` marks a conversation power, only among Force powers.
    assert!(!t.is_conversation_power(SpellId(0)));
    assert!(t.is_conversation_power(SpellId(1)));
    assert!(t.is_conversation_power(SpellId(2)));
    assert!(
        !t.is_conversation_power(SpellId(3)),
        "usertype 2 is no power"
    );
    let ids = |v: Vec<SpellId>| v.into_iter().map(|s| s.0).collect::<Vec<_>>();
    let player = state(1, &[], &[], &[]);
    let companion = PickState {
        player: false,
        ..player
    };
    assert_eq!(ids(t.power_candidates(BETA, &player)), vec![0, 1]);
    assert_eq!(ids(t.power_candidates(BETA, &companion)), vec![0]);
    // A companion that already knows the first (from its template) still
    // cannot take the upgrade.
    let knows = [1];
    let companion_knows = PickState {
        powers: &knows,
        ..companion
    };
    assert!(!t.power_learnable(BETA, SpellId(2), &companion_knows));
    assert!(t.power_learnable(
        BETA,
        SpellId(2),
        &PickState {
            player: true,
            ..companion_knows
        }
    ));
    // The automatic picks skip it for a companion and keep it for the player.
    assert_eq!(ids(t.auto_power_picks(BETA, &companion, 3)), vec![0]);
    assert_eq!(ids(t.auto_power_picks(BETA, &player, 3)), vec![0, 1, 2]);
    // A table without the column has no conversation power.
    assert!(!tables().is_conversation_power(SpellId(0)));
}

// ---- level-up ------------------------------------------

use cotoroid_rules::levelup::{BuildStats, FeatGap, FeatStanding};

/// The synthetic set with `minstr` (Basic needs 14) and `minattackbonus`
/// (Advanced needs 5) on `feat`.
fn with_feat_requirements() -> RulesTables {
    let mut source = synthetic_source();
    let feat = source.get_mut("feat").expect("feat");
    feat.columns.push("minstr".to_owned());
    feat.columns.push("minattackbonus".to_owned());
    for row in &mut feat.rows {
        row.cells.push(None);
        row.cells.push(None);
    }
    let strength = feat.column_index("minstr").expect("column");
    let attack = feat.column_index("minattackbonus").expect("column");
    feat.rows[0].cells[strength] = Some("14".to_owned());
    feat.rows[1].cells[attack] = Some("5".to_owned());
    RulesTables::load(&source).expect("loads")
}

fn stats(strength: i32, attack_bonus: i32) -> BuildStats {
    BuildStats {
        abilities: [strength, 10, 10, 10, 10, 10],
        attack_bonus,
    }
}

#[test]
fn the_rank_cap_follows_any_class_skill_but_the_cost_follows_the_advancing_class() {
    let t = tables();
    // SkillOne (0) is a class skill of Alpha, not of Beta. Advancing Beta
    // at character level 5: the cost is 2 (cross-class for Beta).
    assert_eq!(t.skill_terms(BETA, SkillId(0), 5), Some((2, 4)));
    // A character that also holds Alpha caps it at level + 3 = 8.
    assert_eq!(
        t.skill_terms_held(BETA, holding(&[ALPHA, BETA]), SkillId(0), 5),
        Some((2, 8))
    );
    // The advancing class's own skill is unchanged: cost 1, cap 8.
    assert_eq!(t.skill_terms(ALPHA, SkillId(0), 5), Some((1, 8)));
    // A skill no held class lists stays at half the cap (SkillTwo: Beta only).
    assert_eq!(
        t.skill_terms_held(ALPHA, holding(&[ALPHA, GAMMA]), SkillId(1), 5),
        Some((2, 4))
    );
    // The pick check and the automatic policy use the same cap.
    assert_eq!(
        t.check_skill_picks(BETA, 5, &[], &[(SkillId(0), 5)], 20),
        Err(PickError::BadSkill)
    );
    assert_eq!(
        t.check_skill_picks_held(
            BETA,
            holding(&[ALPHA, BETA]),
            5,
            &[],
            &[(SkillId(0), 5)],
            20
        ),
        Ok(10)
    );
    let auto = t.auto_skill_picks_held(BETA, holding(&[ALPHA, BETA]), 5, &[], 40);
    let one = auto.iter().find(|(s, _)| *s == SkillId(0)).map(|(_, n)| *n);
    assert_eq!(one, Some(8), "capped at 8, not 4");
}

#[test]
fn kotor_two_reads_every_class_and_the_class_skill_feats_for_the_cost() {
    let mut t = tables();
    t.set_game_traits(cotoroid_resources::GameId::K2.traits());
    // SkillOne is Alpha's: a Beta that also holds Alpha pays one point.
    assert_eq!(
        t.skill_terms_held(BETA, holding(&[ALPHA, BETA]), SkillId(0), 5),
        Some((1, 8))
    );
    assert_eq!(
        t.skill_terms_held(BETA, holding(&[BETA]), SkillId(0), 5),
        Some((2, 4))
    );
    // Row 184 makes skill row 0 a class skill, in cost and cap alike.
    let feat = Held {
        classes: &[BETA],
        feats: &[184],
    };
    assert_eq!(t.skill_terms_held(BETA, feat, SkillId(0), 5), Some((1, 8)));
    assert_eq!(
        t.check_skill_picks_held(BETA, feat, 5, &[], &[(SkillId(0), 8)], 8),
        Ok(8)
    );
    // KotOR I has neither rule.
    t.set_game_traits(cotoroid_resources::GameId::K1.traits());
    assert_eq!(t.skill_terms_held(BETA, feat, SkillId(0), 5), Some((2, 4)));
}

#[test]
fn a_feat_is_hidden_without_its_predecessor_and_greyed_for_unmet_numbers() {
    let t = with_feat_requirements();
    let st = |feat: u32, bonus, feats: &[i32], level, stats: &BuildStats| {
        t.feat_standing(
            ALPHA,
            FeatId(feat),
            bonus,
            &state(level, feats, &[], &[]),
            stats,
        )
    };
    // Basic needs strength 14: greyed with 10, selectable with 14.
    assert_eq!(
        st(0, false, &[], 1, &stats(10, 0)),
        FeatStanding::Greyed(FeatGap::Ability {
            ability: 0,
            minimum: 14
        })
    );
    assert_eq!(
        st(0, false, &[], 1, &stats(14, 0)),
        FeatStanding::Selectable
    );
    // Advanced needs feat Basic: hidden until it is held.
    assert_eq!(st(1, false, &[], 5, &stats(14, 9)), FeatStanding::Hidden);
    // Held, it is greyed by level, then by attack bonus, then selectable.
    assert_eq!(
        st(1, false, &[0], 1, &stats(14, 9)),
        FeatStanding::Greyed(FeatGap::Level(2))
    );
    assert_eq!(
        st(1, false, &[0], 2, &stats(14, 3)),
        FeatStanding::Greyed(FeatGap::AttackBonus(5))
    );
    assert_eq!(
        st(1, false, &[0], 2, &stats(14, 5)),
        FeatStanding::Selectable
    );
    // A held feat, a feat off the class's list and an auto-granted feat are
    // not listed.
    assert_eq!(st(0, false, &[0], 1, &stats(18, 9)), FeatStanding::Hidden);
    assert_eq!(
        st(2, false, &[0, 1], 9, &stats(18, 9)),
        FeatStanding::Hidden
    );
    assert_eq!(st(3, false, &[], 9, &stats(18, 9)), FeatStanding::Hidden);
    // The pick check agrees.
    let ok = |s: &BuildStats| {
        t.check_feat_pick_stats(ALPHA, FeatId(0), false, &state(1, &[], &[], &[]), s)
    };
    assert_eq!(ok(&stats(10, 0)), Err(PickError::BadFeat));
    assert_eq!(ok(&stats(14, 0)), Ok(()));
    // The automatic policy skips the greyed feat.
    let slots = FeatSlots {
        regular: 1,
        bonus: 0,
    };
    assert!(
        t.auto_feat_picks_stats(ALPHA, &state(1, &[], &[], &[]), &stats(10, 0), slots)
            .is_empty()
    );
    assert_eq!(
        t.auto_feat_picks_stats(ALPHA, &state(1, &[], &[], &[]), &stats(14, 0), slots),
        vec![(FeatId(0), false)]
    );
}

#[test]
fn feat_picks_may_stay_unspent_only_when_no_legal_feat_is_left() {
    let t = with_feat_requirements();
    let unspent = |strength, left: [i32; 2]| {
        t.feat_picks_unspent(ALPHA, &state(1, &[], &[], &[]), &stats(strength, 0), left)
    };
    // Strength 14: Basic is a legal regular pick, so a regular pick left is
    // unspent; no pick left is not.
    assert!(unspent(14, [1, 0]));
    assert!(!unspent(14, [0, 0]));
    // Strength 10: Basic is greyed and nothing else is listed, so the pick
    // may go.
    assert!(!unspent(10, [1, 0]));
    // Alpha lists no feat for a bonus pick: nothing to take there.
    assert!(!unspent(14, [0, 1]));
}

#[test]
fn the_ability_point_cannot_be_left_unspent() {
    let t = tables();
    assert!(t.ability_point_unspent(1, &[]));
    assert!(t.ability_point_unspent(1, &[(2, 0)]));
    assert!(!t.ability_point_unspent(1, &[(2, 1)]));
    assert!(!t.ability_point_unspent(0, &[]));
    // The automatic policy puts the point on the class's primary ability
    // (Alpha: strength, Beta: dexterity), not on the highest score.
    assert_eq!(t.auto_ability_picks(ALPHA, 1), vec![(0, 1)]);
    assert_eq!(t.auto_ability_picks(BETA, 1), vec![(1, 1)]);
}

#[test]
fn a_power_needs_its_whole_prerequisite_chain_and_not_the_master() {
    let mut source = synthetic_source();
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
                "beta",
            ],
            &[
                &["PowerOne", "50", "1", "****", "1", "****", "0"],
                // Names a master that is never required.
                &["PowerTwo", "51", "3", "0", "1", "****", "0"],
                &["PowerThree", "52", "3", "****", "1", "0", "0"],
                &["PowerFour", "53", "3", "****", "1", "2", "0"],
            ],
        ),
    );
    let t = RulesTables::load(&source).expect("loads");
    let can = |spell: u32, known: &[i32]| {
        t.power_learnable(BETA, SpellId(spell), &state(9, &[], &[], known))
    };
    // A power with a master listed is learnable without the master.
    assert!(can(1, &[]));
    // PowerFour's parent PowerThree is known but PowerThree's own parent
    // (PowerOne) is not: the chain is incomplete.
    assert!(!can(3, &[2]));
    assert!(can(3, &[0, 2]));
    assert!(!can(2, &[]));
    assert!(can(2, &[0]));
}

#[test]
fn a_power_line_is_the_first_power_of_its_prerequisite_chain() {
    let mut source = synthetic_source();
    source.insert(
        "spells",
        table(
            &["label", "name", "forcepoints", "usertype", "prerequisites"],
            &[
                // 0 -> 2 -> 3 (3 names both, joined by `_`, like the third tier
                // of a real line), 1 alone, 4 names an absent row and a
                // later root, 5 is that root, 6 and 7 name each other.
                &["PowerOne", "50", "1", "1", "****"],
                &["PowerAlone", "51", "1", "1", "****"],
                &["PowerTwo", "52", "1", "1", "0"],
                &["PowerThree", "53", "1", "1", "0_2"],
                &["PowerOdd", "54", "1", "1", "99_5"],
                &["PowerRoot", "55", "1", "1", "****"],
                &["LoopA", "56", "1", "1", "7"],
                &["LoopB", "57", "1", "1", "6"],
            ],
        ),
    );
    let t = RulesTables::load(&source).expect("loads");
    assert_eq!(t.power_line(SpellId(0)), (0, 0));
    assert_eq!(t.power_line(SpellId(2)), (0, 1));
    assert_eq!(t.power_line(SpellId(3)), (0, 2));
    assert_eq!(t.power_line(SpellId(1)), (1, 0));
    // An absent row names nothing, so it counts as a root, and the lowest
    // root wins: the line stays stable whichever tier asks.
    assert_eq!(t.power_line(SpellId(5)), (5, 0));
    assert_eq!(t.power_line(SpellId(4)), (5, 2));
    // A cycle ends: each loop power falls back to the lowest of its chain.
    assert_eq!(t.power_line(SpellId(6)).0, 7);
    assert_eq!(t.power_line(SpellId(7)).0, 6);
    // A row the table does not have is its own line.
    assert_eq!(t.power_line(SpellId(40)), (40, 0));
}

mod props {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// The automatic skill policy never overspends, never breaks a cap
        /// and always passes the pick check.
        #[test]
        fn the_automatic_skill_policy_is_always_a_valid_pick(
            class in 0u32..3,
            level in 1u32..7,
            points in 0i32..40,
            ranks in proptest::collection::vec(0i32..9, 0..4),
        ) {
            let t = tables();
            let class = ClassId(class);
            let picks = t.auto_skill_picks(class, level, &ranks, points);
            let cost = t.check_skill_picks(class, level, &ranks, &picks, points);
            prop_assert!(cost.is_ok(), "{cost:?} for {picks:?}");
            prop_assert!(cost.unwrap_or(i32::MAX) <= points);
        }

        /// Every automatic feat and power pick passes its own check, and
        /// the policy never repeats one.
        #[test]
        fn the_automatic_feat_and_power_policies_pick_only_allowed_rows(
            level in 1u32..7,
            held in proptest::collection::vec(0i32..6, 0..4),
            regular in 0i32..4,
            bonus in 0i32..3,
            known in proptest::collection::vec(0i32..5, 0..3),
            picks in 0i32..4,
        ) {
            let t = with_powers();
            for class in [ALPHA, BETA, GAMMA] {
                let s = state(level, &held, &[0, 1, 2], &known);
                let feats = t.auto_feat_picks(class, &s, FeatSlots { regular, bonus });
                let mut seen = held.clone();
                for (f, bonus_pick) in &feats {
                    let now = state(level, &seen, &[0, 1, 2], &known);
                    prop_assert!(t.check_feat_pick(class, *f, *bonus_pick, &now).is_ok());
                    prop_assert!(!seen.contains(&i32::try_from(f.0).unwrap_or(-1)));
                    seen.push(i32::try_from(f.0).unwrap_or(-1));
                }
                let regulars = i32::try_from(feats.iter().filter(|(_, b)| !*b).count()).unwrap_or(99);
                let bonuses = i32::try_from(feats.iter().filter(|(_, b)| *b).count()).unwrap_or(99);
                prop_assert!(regulars <= regular && bonuses <= bonus);
                let powers = t.auto_power_picks(class, &s, picks);
                prop_assert!(powers.len() <= usize::try_from(picks).unwrap_or(0));
                let mut seen = known.clone();
                for p in powers {
                    let now = state(level, &held, &[], &seen);
                    prop_assert!(t.power_learnable(class, p, &now));
                    seen.push(i32::try_from(p.0).unwrap_or(-1));
                }
            }
        }
    }
}
