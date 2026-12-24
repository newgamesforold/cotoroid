// SPDX-License-Identifier: GPL-3.0-or-later

//! Formula tests against hand-computed expectations from the synthetic tables
//! (see `cotoroid_rules::testing` for the numbers) and `specs/rules-data.md`.

use cotoroid_rules::testing::synthetic_source;
use cotoroid_rules::{
    BaseItemId, CalcError, ClassId, ClassLevel, FeatId, FeatSlots, RulesTables, Saves, SkillId,
    ability_modifier, hit_points_from_dice, max_skill_rank, skill_rank_cost,
};

const ALPHA: ClassId = ClassId(0);
const BETA: ClassId = ClassId(1);
const GAMMA: ClassId = ClassId(2);

fn tables() -> RulesTables {
    RulesTables::load(&synthetic_source()).expect("synthetic tables load")
}

fn cl(class: ClassId, levels: u32) -> ClassLevel {
    ClassLevel::new(class, levels)
}

#[test]
fn ability_modifier_is_the_floor_of_half_the_distance_from_ten() {
    let expected = [
        (1, -5),
        (3, -4),
        (6, -2),
        (7, -2),
        (8, -1),
        (9, -1),
        (10, 0),
        (11, 0),
        (12, 1),
        (13, 1),
        (14, 2),
        (15, 2),
        (16, 3),
        (18, 4),
        (19, 4),
        (20, 5),
        (30, 10),
    ];
    for (score, modifier) in expected {
        assert_eq!(ability_modifier(score), modifier, "score {score}");
    }
    // Extremes must not overflow.
    assert_eq!(ability_modifier(i32::MAX), 1_073_741_818);
    assert_eq!(ability_modifier(i32::MIN), -1_073_741_829);
}

#[test]
fn base_attack_bonus_single_class() {
    let t = tables();
    let alpha = [1, 2, 3, 4, 5, 6];
    let beta = [0, 1, 2, 3, 3, 4];
    for level in 1..=6u32 {
        let i = level as usize - 1;
        assert_eq!(t.base_attack_bonus(&[cl(ALPHA, level)]), Ok(alpha[i]));
        assert_eq!(t.base_attack_bonus(&[cl(BETA, level)]), Ok(beta[i]));
        assert_eq!(t.base_attack_bonus(&[cl(GAMMA, level)]), Ok(beta[i]));
    }
}

#[test]
fn base_attack_bonus_multiclass_sums_each_class_at_its_own_levels() {
    let t = tables();
    // alpha 3 -> 3, beta 2 -> 1.
    assert_eq!(t.base_attack_bonus(&[cl(ALPHA, 3), cl(BETA, 2)]), Ok(4));
    // alpha 2 -> 2, beta 4 -> 3, gamma 1 -> 0.
    assert_eq!(
        t.base_attack_bonus(&[cl(ALPHA, 2), cl(BETA, 4), cl(GAMMA, 1)]),
        Ok(5)
    );
}

#[test]
fn entries_of_the_same_class_are_merged_before_the_table_lookup() {
    let t = tables();
    // 2 + 3 levels of alpha is five levels: BAB 5, not 2 + 3.
    assert_eq!(t.base_attack_bonus(&[cl(ALPHA, 2), cl(ALPHA, 3)]), Ok(5));
    assert_eq!(
        t.saving_throws(&[cl(ALPHA, 2), cl(ALPHA, 3)]),
        t.saving_throws(&[cl(ALPHA, 5)])
    );
}

#[test]
fn zero_levels_and_empty_lists_contribute_nothing() {
    let t = tables();
    assert_eq!(t.base_attack_bonus(&[]), Ok(0));
    assert_eq!(t.base_attack_bonus(&[cl(ALPHA, 0)]), Ok(0));
    assert_eq!(t.saving_throws(&[]), Ok(Saves::default()));
    assert_eq!(t.hit_points(&[], 3), Ok(0));
    // A zero-level entry of an unknown class is still an error.
    assert_eq!(
        t.base_attack_bonus(&[cl(ClassId(99), 0)]),
        Err(CalcError::UnknownClass(99))
    );
}

#[test]
fn levels_past_the_table_are_errors_not_clamps() {
    let t = tables();
    let err = t.base_attack_bonus(&[cl(ALPHA, 7)]).unwrap_err();
    assert_eq!(
        err,
        CalcError::LevelOutOfRange {
            table: "t_atk_a".into(),
            level: 7,
            max: 6
        }
    );
    let err = t.saving_throws(&[cl(BETA, 7)]).unwrap_err();
    assert!(matches!(
        err,
        CalcError::LevelOutOfRange {
            level: 7,
            max: 6,
            ..
        }
    ));
    // Several entries that together pass the cap fail as well (merged).
    assert!(t.base_attack_bonus(&[cl(ALPHA, 4), cl(ALPHA, 3)]).is_err());
}

#[test]
fn saving_throws_single_class_and_multiclass() {
    let t = tables();
    assert_eq!(
        t.saving_throws(&[cl(ALPHA, 1)]),
        Ok(Saves {
            fortitude: 2,
            reflex: 0,
            will: 0
        })
    );
    assert_eq!(
        t.saving_throws(&[cl(ALPHA, 6)]),
        Ok(Saves {
            fortitude: 5,
            reflex: 2,
            will: 2
        })
    );
    // alpha 3: 3,1,1 + beta 2: 0,3,3 + gamma 4: 1,1,1  => 4,5,5
    assert_eq!(
        t.saving_throws(&[cl(ALPHA, 3), cl(BETA, 2), cl(GAMMA, 4)]),
        Ok(Saves {
            fortitude: 4,
            reflex: 5,
            will: 5
        })
    );
}

#[test]
fn hit_points_are_the_full_die_plus_constitution_modifier_per_level() {
    let t = tables();
    assert_eq!(t.hit_points_per_level(ALPHA, 0), Ok(10));
    assert_eq!(t.hit_points_per_level(ALPHA, 2), Ok(12));
    assert_eq!(t.hit_points_per_level(BETA, -1), Ok(7));
    // No floor: a very low Constitution can make a level cost hit points.
    assert_eq!(t.hit_points_per_level(GAMMA, -9), Ok(-3));
    // alpha 3 * (10+1) + beta 2 * (8+1) = 33 + 18
    assert_eq!(t.hit_points(&[cl(ALPHA, 3), cl(BETA, 2)], 1), Ok(51));
    // Merged entries.
    assert_eq!(
        t.hit_points(&[cl(ALPHA, 1), cl(ALPHA, 1)], 0),
        t.hit_points(&[cl(ALPHA, 2)], 0)
    );
    // Huge level counts saturate instead of overflowing.
    assert_eq!(t.hit_points(&[cl(ALPHA, u32::MAX)], 0), Ok(i32::MAX));
    assert_eq!(
        t.hit_points_per_level(ClassId(7), 0),
        Err(CalcError::UnknownClass(7))
    );
}

#[test]
fn force_die_is_the_table_value() {
    let t = tables();
    assert_eq!(t.force_die(ALPHA), Ok(0));
    assert_eq!(t.force_die(BETA), Ok(6));
}

#[test]
fn skill_points_are_half_the_base_plus_the_int_modifier_at_level_one_and_half_the_sum_later() {
    let t = tables();
    // alpha: base 2. 2 / 2 + 0 = 1; first level x4.
    assert_eq!(t.skill_points_for_level(ALPHA, 0, false), Ok(1));
    assert_eq!(t.skill_points_for_level(ALPHA, 0, true), Ok(4));
    // beta: base 6, as the scout. INT 14 (+2): 3 + 2 = 5, 20 at the first
    // level (seen in the original); a later level is (6 + 2) / 2 = 4.
    assert_eq!(t.skill_points_for_level(BETA, 2, false), Ok(4));
    assert_eq!(t.skill_points_for_level(BETA, 2, true), Ok(20));
    assert_eq!(t.skill_points_for_level(BETA, 3, false), Ok(4));
    // gamma: base 8, as the scoundrel. INT 14: 24 at the first level
    // (owner-observed); int +5 => (8 + 5) / 2 = 6 a later level.
    assert_eq!(t.skill_points_for_level(GAMMA, 2, true), Ok(24));
    assert_eq!(t.skill_points_for_level(GAMMA, 5, false), Ok(6));
    // The minimum is 1 even with a crippling Intelligence.
    assert_eq!(t.skill_points_for_level(ALPHA, -4, false), Ok(1));
    assert_eq!(t.skill_points_for_level(ALPHA, -4, true), Ok(4));
    assert_eq!(t.skill_points_for_level(ALPHA, i32::MIN, false), Ok(1));
}

#[test]
fn a_later_level_uses_half_of_base_plus_int() {
    let t = tables();
    // gamma (base 8): Int +1 gives floor(9 / 2) = 4, not 4 + 1 = 5.
    assert_eq!(t.skill_points_for_level(GAMMA, 1, false), Ok(4));
    // An odd sum floors: beta (base 6) with Int +1 is floor(7 / 2) = 3.
    assert_eq!(t.skill_points_for_level(BETA, 1, false), Ok(3));
    // Level 1 stays as seen in the original: 3 + 1 = 4, times 4.
    assert_eq!(t.skill_points_for_level(BETA, 1, true), Ok(16));
    // A negative sum floors and the minimum is 1: base 6, Int -7.
    assert_eq!(t.skill_points_for_level(BETA, -7, false), Ok(1));
}

#[test]
fn kotor_two_skill_points_are_not_halved() {
    let mut t = tables();
    t.set_game_traits(cotoroid_resources::GameId::K2.traits());
    // beta: base 6, Int +2.
    assert_eq!(t.skill_points_for_level(BETA, 2, false), Ok(8));
    assert_eq!(t.skill_points_for_level(BETA, 2, true), Ok(32));
    // The sum is at least 1, before the first level's four.
    assert_eq!(t.skill_points_for_level(ALPHA, -4, false), Ok(1));
    assert_eq!(t.skill_points_for_level(ALPHA, -4, true), Ok(4));
}

#[test]
fn skill_costs_and_rank_caps() {
    assert_eq!(skill_rank_cost(true), 1);
    assert_eq!(skill_rank_cost(false), 2);
    // Level 1: class skills 4, cross-class 2 (the values reone's chargen uses).
    assert_eq!(max_skill_rank(true, 1), 4);
    assert_eq!(max_skill_rank(false, 1), 2);
    assert_eq!(max_skill_rank(true, 20), 23);
    assert_eq!(max_skill_rank(false, 20), 11);
    assert_eq!(max_skill_rank(true, u32::MAX), u32::MAX);
}

#[test]
fn class_skills_come_from_the_skills_table() {
    let t = tables();
    assert_eq!(t.is_class_skill(ALPHA, SkillId(0)), Ok(true));
    assert_eq!(t.is_class_skill(ALPHA, SkillId(1)), Ok(false));
    assert_eq!(t.is_class_skill(BETA, SkillId(1)), Ok(true));
    assert_eq!(t.is_class_skill(GAMMA, SkillId(2)), Ok(false));
    assert!(matches!(
        t.is_class_skill(ALPHA, SkillId(9)),
        Err(CalcError::NotLoaded { .. })
    ));
    assert_eq!(
        t.is_class_skill(ClassId(9), SkillId(0)),
        Err(CalcError::UnknownClass(9))
    );
}

#[test]
fn automatically_granted_feats() {
    let t = tables();
    // alpha ("aa"): feat 3 at level 1, feat 4 at level 3.
    assert_eq!(t.feats_granted_at(ALPHA, 1), Ok(vec![FeatId(3)]));
    assert_eq!(t.feats_granted_at(ALPHA, 2), Ok(vec![]));
    assert_eq!(t.feats_granted_at(ALPHA, 3), Ok(vec![FeatId(4)]));
    assert_eq!(t.feats_granted_through(ALPHA, 2), Ok(vec![FeatId(3)]));
    assert_eq!(
        t.feats_granted_through(ALPHA, 6),
        Ok(vec![FeatId(3), FeatId(4)])
    );
    // beta ("bb"): feat 4 at level 2 only (feat 3 is unavailable to it).
    assert_eq!(t.feats_granted_at(BETA, 2), Ok(vec![FeatId(4)]));
    assert_eq!(t.feats_granted_through(BETA, 1), Ok(vec![]));
    // gamma ("cc") is granted nothing.
    assert_eq!(t.feats_granted_through(GAMMA, 6), Ok(vec![]));
    // Level 0 grants nothing; a granted level of -1 never matches.
    assert_eq!(t.feats_granted_through(ALPHA, 0), Ok(vec![]));
}

#[test]
fn feat_availability_per_class() {
    let t = tables();
    let basic = t.feats.get(FeatId(0)).unwrap();
    assert!(basic.class_entries["aa"].is_available());
    assert!(!basic.class_entries["aa"].is_auto_granted());
    assert!(!basic.class_entries["cc"].is_available());
    let grant = t.feats.get(FeatId(3)).unwrap();
    assert!(grant.class_entries["aa"].is_auto_granted());
}

#[test]
fn feat_picks_per_level() {
    let t = tables();
    assert_eq!(
        t.feat_slots_at(ALPHA, 1),
        Ok(FeatSlots {
            regular: 1,
            bonus: 0
        })
    );
    assert_eq!(
        t.feat_slots_at(ALPHA, 4),
        Ok(FeatSlots {
            regular: 0,
            bonus: 1
        })
    );
    assert_eq!(
        t.feat_slots_at(GAMMA, 4),
        Ok(FeatSlots {
            regular: 1,
            bonus: 1
        })
    );
    assert!(matches!(
        t.feat_slots_at(ALPHA, 0),
        Err(CalcError::LevelOutOfRange { level: 0, .. })
    ));
    assert!(matches!(
        t.feat_slots_at(ALPHA, 7),
        Err(CalcError::LevelOutOfRange {
            level: 7,
            max: 6,
            ..
        })
    ));
}

#[test]
fn force_power_gain_and_defense_bonus() {
    let t = tables();
    assert_eq!(t.powers_gained_at(BETA, 3), Ok(Some(2)));
    assert_eq!(t.powers_gained_at(BETA, 4), Ok(Some(1)));
    // Classes without a power table gain none.
    assert_eq!(t.powers_gained_at(ALPHA, 3), Ok(None));
    assert!(t.powers_gained_at(BETA, 7).is_err());
    // acbonus: row n is level n.
    assert_eq!(t.defense_bonus(ALPHA, 0), Ok(Some(0)));
    assert_eq!(t.defense_bonus(ALPHA, 3), Ok(Some(1)));
    assert_eq!(t.defense_bonus(BETA, 6), Ok(Some(5)));
    assert_eq!(t.defense_bonus(GAMMA, 3), Ok(None));
    assert!(t.defense_bonus(ALPHA, 7).is_err());
}

#[test]
fn experience_levels() {
    let t = tables();
    assert_eq!(t.level_cap(), 6);
    for (level, xp) in [
        (1, 0),
        (2, 1000),
        (3, 3000),
        (4, 6000),
        (5, 10_000),
        (6, 15_000),
    ] {
        assert_eq!(t.xp_for_level(level), Ok(xp), "level {level}");
    }
    // The seventh row is a hex sentinel.
    assert_eq!(t.xp_for_level(7), Ok(0x7FFF_FFFF));
    assert!(matches!(
        t.xp_for_level(8),
        Err(CalcError::LevelOutOfRange {
            level: 8,
            max: 7,
            ..
        })
    ));
    assert!(t.xp_for_level(0).is_err());

    for (xp, level) in [
        (-5, 1),
        (0, 1),
        (999, 1),
        (1000, 2),
        (2999, 2),
        (3000, 3),
        (5999, 3),
        (6000, 4),
        (9999, 4),
        (10_000, 5),
        (14_999, 5),
        (15_000, 6),
        // Capped at the level cap even though the table has a seventh row.
        (i64::from(i32::MAX), 6),
        (i64::MAX, 6),
    ] {
        assert_eq!(t.level_for_xp(xp), Ok(level), "xp {xp}");
    }
}

#[test]
fn level_for_xp_is_monotonic_and_inverse_of_xp_for_level() {
    let t = tables();
    let mut previous = 1;
    for xp in (0..20_000).step_by(37) {
        let level = t.level_for_xp(xp).unwrap();
        assert!(level >= previous);
        previous = level;
        assert!(t.xp_for_level(level).unwrap() <= xp);
    }
    for level in 1..=6 {
        assert_eq!(t.level_for_xp(t.xp_for_level(level).unwrap()), Ok(level));
    }
}

#[test]
fn xp_awards_by_challenge_rating() {
    let t = tables();
    assert_eq!(t.xp_awards.award(1, 0), Some(20));
    assert_eq!(t.xp_awards.award(1, 2), Some(80));
    assert_eq!(t.xp_awards.award(2, 1), Some(30));
    assert_eq!(t.xp_awards.award(2, 2), None); // blank
    assert_eq!(t.xp_awards.award(3, 0), None);
    assert_eq!(t.xp_awards.award(1, 9), None);
}

#[test]
fn kill_experience_reads_the_row_of_the_killers_experience_level() {
    // exptable: level 1 from 0, level 2 from 1,000 (levels 2 up read the
    // second and last row of the synthetic xptable); xptable columns c0..c2.
    let t = tables();
    // Rating 1.0 is column 1: level 1 gives 40, level 2 gives 30.
    assert_eq!(t.kill_experience(0, 100), Some(40));
    assert_eq!(t.kill_experience(999, 100), Some(40));
    assert_eq!(t.kill_experience(1_000, 100), Some(30));
    // The row is the level the experience reaches, not the level a creature
    // holds: 15,000 experience is level 6, which reads the last row.
    assert_eq!(t.kill_experience(15_000, 100), Some(30));
    assert_eq!(t.kill_experience(i64::MAX, 100), Some(30));
}

#[test]
fn kill_experience_rounds_the_rating_down_and_pays_nothing_past_the_last_column() {
    let t = tables();
    // Fractions fall into the column below: 0.33, 0.5 and 0.99 are column 0.
    for centi in [0, 1, 33, 50, 99] {
        assert_eq!(t.kill_experience(0, centi), Some(20), "rating {centi}/100");
    }
    assert_eq!(t.kill_experience(0, 199), Some(40));
    assert_eq!(t.kill_experience(0, 200), Some(80));
    // Above the last column (c2 here, c20 in the game) pays nothing
    // (the column index is out of bounds).
    assert_eq!(t.kill_experience(0, 300), None);
    assert_eq!(t.kill_experience(0, 6_500), None);
    assert_eq!(t.kill_experience(0, i32::MAX), None);
}

#[test]
fn a_rating_of_zero_and_below_one_pay_at_column_zero() {
    let t = tables();
    assert_eq!(t.kill_experience(0, 0), Some(20));
    assert_eq!(t.kill_experience(0, 25), Some(20));
    assert_eq!(t.kill_experience(1_000, 50), t.kill_experience(1_000, 0));
}

#[test]
fn kill_experience_gives_nothing_for_a_negative_rating_or_a_blank_cell() {
    let t = tables();
    // Rating 0 pays at column 0; only a negative one pays
    // nothing.
    assert_eq!(t.kill_experience(0, 0), Some(20));
    assert_eq!(t.kill_experience(0, -100), None);
    // Level 2 has no cell for rating 2 (blank).
    assert_eq!(t.kill_experience(1_000, 200), None);
    // No table at all.
    let empty = RulesTables::default();
    assert_eq!(empty.kill_experience(0, 100), None);
    assert_eq!(empty.xp_awards.award_clamped(1, 1), None);
}

#[test]
fn base_item_properties() {
    let t = tables();
    let blade = t.base_item(BaseItemId(0)).unwrap();
    let damage = blade.damage.unwrap();
    assert_eq!((damage.count, damage.sides), (1, 8));
    assert_eq!(blade.critical_threat_range(), Some((19, 20)));
    assert_eq!(blade.critical_multiplier, Some(2));
    assert_eq!(
        blade.weapon_type.map(|w| w.raw()),
        Some(3),
        "raw value kept"
    );
    assert_eq!(blade.weapon_size.map(|s| s.raw()), Some(3));
    assert_eq!(blade.weapon_wield.map(|s| s.raw()), Some(2));
    assert_eq!(blade.equipable_slots, Some(0x10));
    assert_eq!(blade.preferred_attack_distance_x1000, Some(1500));
    assert_eq!(blade.max_range_x1000, Some(100_000));
    assert!(!blade.ranged);
    assert_eq!(
        t.proficiency_feats(BaseItemId(0)),
        Some([FeatId(0)].as_slice())
    );
    assert_eq!(blade.specialization_feat, Some(FeatId(2)));
    assert_eq!(blade.focus_feat, Some(FeatId(1)));
    // Unknown columns are kept.
    assert_eq!(blade.extra.get("basecost"), Some(&Some("2.5".to_owned())));

    let rifle = t.base_item(BaseItemId(1)).unwrap();
    let damage = rifle.damage.unwrap();
    assert_eq!((damage.count, damage.sides), (2, 6));
    assert_eq!(rifle.critical_threat_range(), Some((20, 20)));
    assert_eq!(rifle.critical_multiplier, Some(3));
    assert!(rifle.ranged);
    assert_eq!(rifle.max_range_x1000, Some(-46_000));
    assert_eq!(
        t.proficiency_feats(BaseItemId(1)),
        Some([FeatId(1), FeatId(2)].as_slice())
    );

    // Armour has no damage dice and no critical data.
    let plate = t.base_item(BaseItemId(2)).unwrap();
    assert_eq!(plate.damage, None);
    assert_eq!(plate.critical_threat_range(), None);
    assert_eq!(plate.base_ac, Some(5));
    assert_eq!(plate.dex_bonus, Some(2));
    assert_eq!(plate.required_feats, vec![]);

    // The placeholder row is all blanks.
    let blank = t.base_item(BaseItemId(3)).unwrap();
    assert_eq!(blank.label, None);
    assert_eq!(blank.damage, None);
    // Clothing: `dexbonus` -1 is read as is and gives no cap.
    let clothes = t.base_item(BaseItemId(4)).unwrap();
    assert_eq!((clothes.dex_bonus, clothes.dex_cap()), (Some(-1), None));
    assert_eq!(plate.dex_cap(), Some(2));
    assert_eq!(t.base_item(BaseItemId(5)), None);
}

#[test]
fn creature_tables() {
    let t = tables();
    let sizes: Vec<Option<i32>> = t.creature_sizes.iter().map(|s| s.ac_attack_mod).collect();
    assert_eq!(sizes, vec![Some(1), None, Some(-1)]);
    let app = t.appearances.get(cotoroid_rules::AppearanceId(0)).unwrap();
    assert_eq!(app.hit_radius_x1000, Some(400));
    assert_eq!(app.per_space_x1000, Some(500));
    assert_eq!(app.creature_per_space_x1000, Some(250));
    assert_eq!(app.hit_distance_x1000, Some(1250));
    assert_eq!(app.size_category, Some(cotoroid_rules::CreatureSizeId(1)));
    assert_eq!(app.extra.get("modela"), Some(&Some("ma".to_owned())));
    let app1 = t.appearances.get(cotoroid_rules::AppearanceId(1)).unwrap();
    assert!(app1.abort_on_parry);
    let race = t.racial_types.get(cotoroid_rules::RacialTypeId(0)).unwrap();
    assert_eq!(race.endurance, Some(30));
    assert_eq!(race.default_class, Some(ClassId(0)));
    assert!(race.player_race);
    let machine = t.racial_types.get(cotoroid_rules::RacialTypeId(1)).unwrap();
    assert_eq!(machine.default_class, None);
}

#[test]
fn class_rows_keep_every_column() {
    let t = tables();
    let alpha = t.classes.by_label("ALPHA").unwrap();
    assert_eq!(alpha.id, ALPHA);
    assert_eq!(alpha.attack_bonus_table, "t_atk_a");
    assert_eq!(alpha.feats_table, "aa");
    assert_eq!(alpha.abilities.str, 16);
    assert_eq!(alpha.abilities.con, 14);
    assert_eq!(alpha.align_restrict, Some(0));
    assert!(alpha.player_class);
    assert!(!alpha.spellcaster);
    assert_eq!(alpha.extra.get("effcrlvl01"), Some(&Some("1".to_owned())));
    let beta = t.classes.get(BETA).unwrap();
    assert_eq!(beta.primary_ability, Some(cotoroid_rules::Ability::Dex));
    assert_eq!(beta.spell_gain_table.as_deref(), Some("bb"));
    assert!(beta.spellcaster);
    let gamma = t.classes.get(GAMMA).unwrap();
    assert_eq!(gamma.armor_class_column, None);
    assert_eq!(gamma.abilities.get(cotoroid_rules::Ability::Int), 16);
    assert!(t.classes.by_label("nope").is_none());
}

#[test]
fn hit_points_from_dice_is_the_rule_of_the_tables() {
    let t = tables();
    for con in [-3, -1, 0, 2, 5] {
        for levels in [vec![cl(ALPHA, 1)], vec![cl(ALPHA, 3), cl(BETA, 2)], vec![]] {
            let dice: Vec<(i32, u32)> = levels
                .iter()
                .map(|l| (t.class(l.class).unwrap().hit_die, l.levels))
                .collect();
            assert_eq!(
                hit_points_from_dice(&dice, con),
                t.hit_points(&levels, con).unwrap(),
                "{levels:?} con {con}"
            );
        }
    }
    assert_eq!(hit_points_from_dice(&[(i32::MAX, u32::MAX)], 5), i32::MAX);
}
