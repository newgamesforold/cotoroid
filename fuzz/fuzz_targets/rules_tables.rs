// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary 2DA bytes into the typed rules loader.
//!
//! The first input byte picks which table of an otherwise valid synthetic set
//! is replaced by the remaining bytes (any of the top-level rules tables or one
//! of the per-class sub-tables). Loading, the cross-reference checks and every
//! pure calculation over the result must not panic, and loading twice must
//! give the same statuses and findings.

#![no_main]

use cotoroid_formats::twoda::TwoDa;
use cotoroid_rules::load::names;
use cotoroid_rules::testing::synthetic_source;
use cotoroid_rules::{ClassId, ClassLevel, RulesTables, SkillId};
use libfuzzer_sys::fuzz_target;

/// Per-class sub-tables of the synthetic set.
const SUB_TABLES: [&str; 5] = ["t_atk_a", "t_atk_b", "t_st_a", "t_st_b", "t_st_c"];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let all = names::ALL.len() + SUB_TABLES.len();
    let index = usize::from(pick) % all;
    let name = if index < names::ALL.len() {
        names::ALL[index]
    } else {
        SUB_TABLES[index - names::ALL.len()]
    };
    let Ok(table) = TwoDa::parse(rest) else {
        return;
    };
    let mut source = synthetic_source();
    source.insert(name, table);

    let report = RulesTables::load_report(&source);
    let again = RulesTables::load_report(&source);
    assert_eq!(report.statuses, again.statuses);
    assert_eq!(report.issues, again.issues);

    let tables = &report.tables;
    for class in 0..4u32 {
        let id = ClassId(class);
        let _ = tables.force_die(id);
        let _ = tables.skill_points_for_level(id, -3, true);
        let _ = tables.hit_points_per_level(id, 2);
        let _ = tables.is_class_skill(id, SkillId(0));
        for level in 0..=25u32 {
            let one = [ClassLevel::new(id, level)];
            let _ = tables.base_attack_bonus(&one);
            let _ = tables.saving_throws(&one);
            let _ = tables.hit_points(&one, -1);
            let _ = tables.feats_granted_at(id, level);
            let _ = tables.feats_granted_through(id, level);
            let _ = tables.feat_slots_at(id, level);
            let _ = tables.powers_gained_at(id, level);
            let _ = tables.defense_bonus(id, level);
            let _ = tables.xp_for_level(level);
        }
    }
    let _ = tables.level_for_xp(i64::MIN);
    let _ = tables.level_for_xp(0);
    let _ = tables.level_for_xp(1_000_000);
    let _ = tables.level_cap();
});
