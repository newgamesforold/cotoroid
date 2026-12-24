// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Loading: provenance through a real `ResourceManager`, typed errors naming
//! table / row / column, `****` cells, unknown columns and cross-reference
//! findings. All tables are synthetic.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_formats::twoda::{TwoDa, TwoDaError};
use cotoroid_resources::{MemoryProvider, ProviderKind, ResourceManager, SharedProvider};
use cotoroid_rules::testing::{synthetic_source, table};
use cotoroid_rules::{
    ClassId, ClassLevel, FeatId, IssueCode, MapSource, RulesError, RulesTables, Severity,
    TableSource,
};

fn set(source: &mut MapSource, name: &str, t: TwoDa) {
    source.insert(name, t);
}

fn modified(name: &str, edit: impl FnOnce(&mut TwoDa)) -> MapSource {
    let mut source = synthetic_source();
    let t = source.get_mut(name).expect("table exists");
    edit(t);
    source
}

fn set_cell(t: &mut TwoDa, row: usize, column: &str, value: Option<&str>) {
    let c = t.column_index(column).expect("column");
    t.rows[row].cells[c] = value.map(str::to_owned);
}

// ---- provenance through the resource stack -------------------------------

type Layer<'a> = (ProviderKind, &'a str, Vec<(String, Vec<u8>)>);

fn manager_with(layers: Vec<Layer<'_>>) -> ResourceManager {
    let mut map: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    for (kind, id, entries) in layers {
        let mut p = MemoryProvider::new(id, kind);
        for (name, bytes) in entries {
            p.push(name.parse().expect("key"), bytes);
        }
        map.entry(kind).or_default().push(Arc::new(p));
    }
    ResourceManager::from_layers(map).expect("layers")
}

fn all_tables_as_bytes() -> Vec<(String, Vec<u8>)> {
    // Fetch every synthetic table back out of the source as bytes.
    let source = synthetic_source();
    let mut names = vec![
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "appearance",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ];
    names.sort_unstable();
    names
        .into_iter()
        .map(|n| {
            let fetched = source.fetch(n).unwrap().unwrap();
            (format!("{n}.2da"), fetched.table.to_binary().unwrap())
        })
        .collect()
}

#[test]
fn loads_through_the_resource_stack_and_reports_the_winning_provider() {
    // The chitin layer holds everything; the override layer replaces `exptable`
    // with a table whose thresholds are doubled.
    let mut doubled = cotoroid_rules::testing::exptable();
    for row in 1..6 {
        let xp: i64 = doubled.cell(row, 1).unwrap().parse().unwrap();
        set_cell(&mut doubled, row, "xp", Some(&(xp * 2).to_string()));
    }
    let manager = manager_with(vec![
        (
            ProviderKind::Chitin,
            "chitin:data/x.bif",
            all_tables_as_bytes(),
        ),
        (
            ProviderKind::Override,
            "override",
            vec![("exptable.2da".to_owned(), doubled.to_binary().unwrap())],
        ),
    ]);

    let report = RulesTables::load_report(&manager);
    assert!(report.first_error().is_none(), "{:?}", report.first_error());
    let status = |name: &str| {
        report
            .statuses
            .iter()
            .find(|s| s.name == name)
            .and_then(|s| s.meta.clone())
            .expect(name)
    };
    let exp = status("exptable");
    assert_eq!(exp.provider, "override");
    assert_eq!(exp.layer, ProviderKind::Override.to_string());
    assert_eq!(exp.shadowed, vec!["chitin:data/x.bif".to_owned()]);
    assert_eq!(exp.rows, 7);
    assert_eq!(exp.columns, 2);
    let classes = status("classes");
    assert_eq!(classes.provider, "chitin:data/x.bif");
    assert!(classes.shadowed.is_empty());
    // The override's values are the ones in use.
    assert_eq!(report.tables.xp_for_level_for_test(2), Some(2000));
    // 13 top-level tables + 3 attack/save tables... 2 attack + 3 save.
    assert_eq!(report.statuses.len(), 13 + 2 + 3);
    assert!(report.statuses.iter().all(|s| s.is_ok()));
}

trait XpForTest {
    fn xp_for_level_for_test(&self, level: u32) -> Option<i64>;
}

impl XpForTest for RulesTables {
    fn xp_for_level_for_test(&self, level: u32) -> Option<i64> {
        self.xp_for_level(level).ok()
    }
}

#[test]
fn table_names_are_matched_case_insensitively_in_the_stack() {
    let mut entries = all_tables_as_bytes();
    for entry in &mut entries {
        entry.0 = entry.0.to_ascii_uppercase();
    }
    let manager = manager_with(vec![(ProviderKind::Override, "override", entries)]);
    assert!(RulesTables::load(&manager).is_ok());
}

// ---- strict load: typed errors ------------------------------------------

#[test]
fn the_synthetic_set_loads_cleanly() {
    let report = RulesTables::load_report(&synthetic_source());
    assert!(report.first_error().is_none());
    assert_eq!(report.issues, vec![], "{:#?}", report.issues);
    let tables = report.tables;
    assert_eq!(tables.classes.len(), 3);
    assert_eq!(tables.feats.len(), 6);
    assert_eq!(tables.skills.len(), 3);
    assert_eq!(tables.base_items.len(), 5);
    assert_eq!(tables.level_cap(), 6);
    assert_eq!(tables.feats.class_codes(), ["aa", "bb", "cc"]);
}

#[test]
fn a_missing_top_level_table_is_a_typed_error() {
    for name in [
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "appearance",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
    ] {
        let mut source = synthetic_source();
        source.remove(name);
        let err = RulesTables::load(&source).unwrap_err();
        assert_eq!(
            err,
            RulesError::MissingTable { table: name.into() },
            "{name}"
        );
        assert_eq!(err.table(), name);
        assert_eq!(err.kind(), "missing-table");
        assert!(err.to_string().contains(name));
    }
}

#[test]
fn a_missing_class_sub_table_names_the_table_and_the_class_row() {
    let mut source = synthetic_source();
    source.remove("t_st_b");
    let report = RulesTables::load_report(&source);
    let failed: Vec<_> = report.statuses.iter().filter(|s| !s.is_ok()).collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].name, "t_st_b");
    assert_eq!(
        failed[0].needed_by.as_deref(),
        Some("classes row 1 column savingthrowtable")
    );
    assert_eq!(
        failed[0].error,
        Some(RulesError::MissingTable {
            table: "t_st_b".into()
        })
    );
    // Strict load fails, lenient load keeps going and calculations that need
    // the table say so.
    assert!(RulesTables::load(&source).is_err());
    let tables = report.tables;
    assert!(
        tables
            .saving_throws(&[ClassLevel::new(ClassId(1), 1)])
            .is_err()
    );
    assert!(
        tables
            .saving_throws(&[ClassLevel::new(ClassId(0), 1)])
            .is_ok()
    );
    assert_eq!(
        tables.base_attack_bonus(&[ClassLevel::new(ClassId(1), 2)]),
        Ok(1)
    );
}

#[test]
fn a_shared_sub_table_is_loaded_once() {
    let report = RulesTables::load_report(&synthetic_source());
    let count = report
        .statuses
        .iter()
        .filter(|s| s.name == "t_atk_b")
        .count();
    assert_eq!(count, 1, "beta and gamma share t_atk_b");
}

#[test]
fn a_missing_required_column_names_table_and_column() {
    let source = modified("classes", |t| {
        let at = t.column_index("hitdie").unwrap();
        t.columns.remove(at);
        for row in &mut t.rows {
            row.cells.remove(at);
        }
    });
    assert_eq!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::MissingColumn {
            table: "classes".into(),
            column: "hitdie".into()
        }
    );
    for (table, column) in [
        ("exptable", "xp"),
        ("t_atk_a", "bab"),
        ("t_st_a", "fortsave"),
        ("creaturesize", "acattackmod"),
        ("feat", "label"),
        ("skills", "label"),
        ("baseitems", "label"),
    ] {
        let source = modified(table, |t| {
            let at = t.column_index(column).unwrap();
            t.columns.remove(at);
            for row in &mut t.rows {
                row.cells.remove(at);
            }
        });
        assert_eq!(
            RulesTables::load(&source).unwrap_err(),
            RulesError::MissingColumn {
                table: table.into(),
                column: column.into()
            },
            "{table}.{column}"
        );
    }
}

#[test]
fn a_malformed_cell_names_table_row_column_and_value() {
    let source = modified("classes", |t| set_cell(t, 1, "skillpointbase", Some("six")));
    assert_eq!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::BadCell {
            table: "classes".into(),
            row: 1,
            column: "skillpointbase".into(),
            value: "six".into(),
            expected: "an integer"
        }
    );

    let source = modified("t_atk_b", |t| set_cell(t, 4, "bab", Some("1.5")));
    let err = RulesTables::load(&source).unwrap_err();
    assert!(matches!(
        &err,
        RulesError::BadCell { table, row: 4, column, .. } if table == "t_atk_b" && column == "bab"
    ));
    assert!(err.to_string().contains("t_atk_b"));
    assert!(err.to_string().contains("row 4"));

    // Out of the 32-bit range.
    let source = modified("classes", |t| set_cell(t, 0, "hitdie", Some("4294967296")));
    assert!(matches!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::BadCell {
            expected: "an integer that fits 32 bits",
            ..
        }
    ));

    // A decimal column that is not a decimal.
    let source = modified("baseitems", |t| {
        set_cell(t, 0, "prefattackdist", Some("1e3"))
    });
    assert!(matches!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::BadCell {
            expected: "a decimal number",
            ..
        }
    ));

    // An ability code that is not one.
    let source = modified("skills", |t| set_cell(t, 2, "keyability", Some("LUCK")));
    assert!(matches!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::BadCell {
            expected: "an ability code",
            row: 2,
            ..
        }
    ));
}

#[test]
fn a_blank_required_cell_is_a_blank_cell_error() {
    for (table, row, column) in [
        ("classes", 2, "hitdie"),
        ("classes", 0, "attackbonustable"),
        ("classes", 1, "featgain"),
        ("t_atk_a", 3, "bab"),
        ("t_st_c", 1, "willsave"),
        ("exptable", 2, "xp"),
    ] {
        let source = modified(table, |t| set_cell(t, row, column, None));
        assert_eq!(
            RulesTables::load(&source).unwrap_err(),
            RulesError::BlankCell {
                table: table.into(),
                row,
                column: column.into()
            },
            "{table} {row} {column}"
        );
    }
}

#[test]
fn a_zero_sided_hit_die_or_weapon_die_is_rejected() {
    let source = modified("classes", |t| set_cell(t, 0, "hitdie", Some("0")));
    assert!(matches!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::BadCell {
            expected: "a positive die size",
            ..
        }
    ));
    let source = modified("baseitems", |t| set_cell(t, 0, "dietoroll", Some("0")));
    assert!(matches!(
        RulesTables::load(&source).unwrap_err(),
        RulesError::BadCell { .. }
    ));
}

#[test]
fn bytes_that_are_not_a_2da_are_a_parse_error_naming_the_table() {
    let manager = manager_with(vec![
        (
            ProviderKind::Override,
            "override",
            vec![("classes.2da".to_owned(), b"not a table".to_vec())],
        ),
        (
            ProviderKind::Chitin,
            "chitin:data/x.bif",
            all_tables_as_bytes(),
        ),
    ]);
    let err = RulesTables::load(&manager).unwrap_err();
    assert_eq!(
        err,
        RulesError::Parse {
            table: "classes".into(),
            source: TwoDaError::BadSignature
        }
    );
    assert_eq!(err.kind(), "malformed-2da");
}

#[test]
fn blank_cells_in_optional_columns_are_none_not_errors() {
    let tables = RulesTables::load(&synthetic_source()).unwrap();
    // Gamma has no `armorclasscolumn`; feat 5 is a placeholder with every cell blank.
    assert_eq!(
        tables.classes.get(ClassId(2)).unwrap().armor_class_column,
        None
    );
    let placeholder = tables.feats.get(FeatId(5)).unwrap();
    assert_eq!(placeholder.label, None);
    assert_eq!(placeholder.name_strref, None);
    assert!(placeholder.class_entries.values().all(|e| e.list.is_none()));
    assert!(!placeholder.class_entries["aa"].is_available());
}

#[test]
fn unknown_extra_columns_are_kept() {
    let source = modified("feat", |t| {
        t.columns.push("zz_unknown".into());
        for (i, row) in t.rows.iter_mut().enumerate() {
            row.cells.push(Some(format!("v{i}")));
        }
    });
    let tables = RulesTables::load(&source).unwrap();
    assert_eq!(
        tables.feats.get(FeatId(2)).unwrap().extra.get("zz_unknown"),
        Some(&Some("v2".to_owned()))
    );
    // Known columns are not duplicated into `extra`.
    assert!(
        !tables
            .feats
            .get(FeatId(2))
            .unwrap()
            .extra
            .contains_key("label")
    );
    assert!(
        !tables
            .feats
            .get(FeatId(2))
            .unwrap()
            .extra
            .contains_key("aa_list")
    );
}

#[test]
fn column_names_and_codes_are_case_insensitive_and_codes_are_lowercased() {
    let source = modified("classes", |t| {
        for c in &mut t.columns {
            *c = c.to_ascii_uppercase();
        }
    });
    let tables = RulesTables::load(&source).unwrap();
    assert_eq!(tables.classes.get(ClassId(0)).unwrap().feats_table, "aa");
    assert_eq!(
        tables.classes.get(ClassId(0)).unwrap().attack_bonus_table,
        "t_atk_a"
    );
}

#[test]
fn hex_cells_are_accepted_in_integer_columns() {
    let source = modified("classes", |t| set_cell(t, 0, "hitdie", Some("0x0A")));
    let tables = RulesTables::load(&source).unwrap();
    assert_eq!(tables.classes.get(ClassId(0)).unwrap().hit_die, 10);
}

// ---- cross-reference findings -------------------------------------------

type Finding = (Severity, IssueCode, String, Option<usize>, Option<String>);

fn issues_of(source: &MapSource) -> Vec<Finding> {
    RulesTables::load_report(source)
        .issues
        .into_iter()
        .map(|i| (i.severity, i.code, i.table, i.row, i.column))
        .collect()
}

#[test]
fn a_feat_prerequisite_past_the_table_is_an_unresolved_reference() {
    let source = modified("feat", |t| set_cell(t, 2, "prereqfeat1", Some("40")));
    assert_eq!(
        issues_of(&source),
        vec![(
            Severity::Error,
            IssueCode::UnresolvedReference,
            "feat".to_owned(),
            Some(2),
            Some("prereqfeat1".to_owned())
        )]
    );
}

#[test]
fn a_feat_that_refers_to_itself_is_flagged() {
    let source = modified("feat", |t| set_cell(t, 1, "successor", Some("1")));
    let issues = issues_of(&source);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].1, IssueCode::SelfReference);
    assert_eq!(issues[0].0, Severity::Warning);
}

#[test]
fn negative_references_mean_none() {
    let source = modified("feat", |t| set_cell(t, 2, "prereqfeat1", Some("-1")));
    assert_eq!(issues_of(&source), vec![]);
    let tables = RulesTables::load(&source).unwrap();
    assert_eq!(tables.feats.get(FeatId(2)).unwrap().prereq_feat1, None);
}

#[test]
fn a_required_skill_past_the_skills_table_is_flagged() {
    let source = modified("feat", |t| set_cell(t, 2, "reqskill", Some("3")));
    let issues = issues_of(&source);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].3, Some(2));
    assert_eq!(issues[0].4.as_deref(), Some("reqskill"));
}

#[test]
fn a_base_item_proficiency_feat_that_does_not_exist_is_flagged() {
    let source = modified("baseitems", |t| set_cell(t, 1, "reqfeat1", Some("99")));
    assert_eq!(
        issues_of(&source),
        vec![(
            Severity::Error,
            IssueCode::UnresolvedReference,
            "baseitems".to_owned(),
            Some(1),
            Some("reqfeat1".to_owned())
        )]
    );
    let source = modified("baseitems", |t| set_cell(t, 0, "focfeat", Some("6")));
    let issues = issues_of(&source);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].4.as_deref(), Some("focfeat"));
}

#[test]
fn a_class_whose_code_has_no_column_is_flagged_in_each_shared_table() {
    let mut source = synthetic_source();
    {
        let classes = source.get_mut("classes").unwrap();
        set_cell(classes, 0, "featstable", Some("ZZ"));
        set_cell(classes, 0, "skillstable", Some("ZZ"));
        set_cell(classes, 0, "featgain", Some("ZZ"));
        set_cell(classes, 1, "spellgaintable", Some("ZZ"));
        set_cell(classes, 1, "armorclasscolumn", Some("ZZ"));
    }
    let issues = issues_of(&source);
    let find = |table: &str, column: &str| {
        issues.iter().any(|i| {
            i.1 == IssueCode::ClassColumnMissing && i.2 == table && i.4.as_deref() == Some(column)
        })
    };
    assert!(find("feat", "zz_list"));
    assert!(find("skills", "zz_class"));
    assert!(find("featgain", "zz_reg"));
    assert!(find("featgain", "zz_bon"));
    assert!(find("classpowergain", "zz"));
    assert!(find("acbonus", "zz"));
    // Missing `_bon` is a warning; the others are errors.
    for i in &issues {
        if i.4.as_deref() == Some("zz_bon") {
            assert_eq!(i.0, Severity::Warning);
        } else {
            assert_eq!(i.0, Severity::Error, "{i:?}");
        }
    }
}

#[test]
fn a_short_per_level_table_is_a_warning_and_lowers_the_level_cap() {
    let source = modified("t_atk_a", |t| {
        t.rows.truncate(4);
    });
    let report = RulesTables::load_report(&source);
    assert_eq!(report.tables.level_cap(), 4);
    // Alpha's table now ends at 4, so the other class tables are "too long",
    // which is fine; nothing is short relative to the new cap.
    assert!(
        report
            .issues
            .iter()
            .all(|i| i.code != IssueCode::ClassTableShort)
    );
    // Level 5 in alpha is out of range.
    assert!(
        report
            .tables
            .base_attack_bonus(&[ClassLevel::new(ClassId(0), 5)])
            .is_err()
    );
    // The experience table now bounds nothing below 4.
    assert_eq!(report.tables.level_for_xp(100_000), Ok(4));
}

#[test]
fn a_class_table_shorter_than_the_cap_is_reported() {
    // The experience table caps at 7 levels but the attack table only has 3
    // rows: the cap is 3 and no table is short. To get a *short* table the
    // cap must come from elsewhere; shorten the experience table instead.
    let source = modified("exptable", |t| t.rows.truncate(3));
    let report = RulesTables::load_report(&source);
    assert_eq!(report.tables.level_cap(), 3);
    assert!(report.issues.is_empty(), "{:?}", report.issues);

    // featgain shorter than the cap is the case that is reported.
    let source = modified("featgain", |t| t.rows.truncate(2));
    let issues = issues_of(&source);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].1, IssueCode::ClassTableShort);
    assert_eq!(issues[0].2, "featgain");
}

#[test]
fn saving_throw_tables_are_looked_up_by_the_level_column() {
    let source = modified("t_st_a", |t| {
        // Shuffle: swap rows 0 and 1 (labels stay with their data).
        let first = t.rows[0].clone();
        t.rows[0] = t.rows[1].clone();
        t.rows[1] = first;
    });
    let report = RulesTables::load_report(&source);
    // The order warning fires for the first row that is not index + 1 ...
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.code == IssueCode::LevelOrder)
    );
    // ... but lookups still find the right level.
    assert_eq!(
        report
            .tables
            .saving_throws(&[ClassLevel::new(ClassId(0), 1)])
            .map(|s| s.fortitude),
        Ok(2)
    );
}

#[test]
fn experience_thresholds_must_ascend() {
    let source = modified("exptable", |t| set_cell(t, 3, "xp", Some("100")));
    let issues = issues_of(&source);
    assert!(
        issues
            .iter()
            .any(|i| i.1 == IssueCode::ExperienceOrder && i.3 == Some(3))
    );
}

#[test]
fn creature_and_spell_references_are_checked() {
    let source = modified("appearance", |t| set_cell(t, 1, "sizecategory", Some("9")));
    assert_eq!(issues_of(&source).len(), 1);
    let source = modified("racialtypes", |t| set_cell(t, 0, "appearance", Some("9")));
    assert_eq!(issues_of(&source).len(), 1);
    let source = modified("racialtypes", |t| {
        set_cell(t, 0, "toolsetdefaultclass", Some("9"))
    });
    assert_eq!(issues_of(&source).len(), 1);
    let source = modified("spells", |t| set_cell(t, 2, "masterspell", Some("9")));
    assert_eq!(issues_of(&source).len(), 1);
}

#[test]
fn a_table_that_failed_to_load_does_not_cascade_into_findings() {
    let mut source = synthetic_source();
    source.remove("feat");
    let report = RulesTables::load_report(&source);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert!(!report.tables.is_loaded("feat"));
    assert!(report.tables.is_loaded("classes"));
    assert!(report.first_error().is_some());
}

#[test]
fn load_order_is_stable() {
    let report = RulesTables::load_report(&synthetic_source());
    let names: Vec<&str> = report.statuses.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(&names[..3], ["classes", "exptable", "xptable"]);
    // Sub-tables follow, sorted by name: attack tables, then save tables.
    assert_eq!(
        &names[13..],
        ["t_atk_a", "t_atk_b", "t_st_a", "t_st_b", "t_st_c"]
    );
}

#[test]
fn synthetic_table_helper_treats_empty_and_stars_as_blank() {
    let t = table(&["a", "b"], &[&["", "****"], &["x", "y"]]);
    assert_eq!(t.cell(0, 0), None);
    assert_eq!(t.cell(0, 1), None);
    assert_eq!(t.cell(1, 1), Some("y"));
    let mut source = MapSource::new();
    set(&mut source, "Foo", t);
    assert!(source.fetch("FOO").unwrap().is_some());
    assert!(source.fetch("bar").unwrap().is_none());
}

#[test]
fn an_award_table_without_challenge_rating_columns_is_a_warning() {
    let mut source = synthetic_source();
    set(
        &mut source,
        "xptable",
        table(&["level", "cr0"], &[&["1", "20"]]),
    );
    assert_eq!(
        issues_of(&source),
        vec![(
            Severity::Warning,
            IssueCode::ValueRange,
            "xptable".to_owned(),
            None,
            None
        )]
    );
}

fn add_column(t: &mut TwoDa, name: &str) {
    t.columns.push(name.to_owned());
    for row in &mut t.rows {
        row.cells.push(None);
    }
}

#[test]
fn reference_findings_name_the_real_column_when_earlier_cells_are_blank() {
    let source = modified("baseitems", |t| {
        for n in 0..4 {
            let name = format!("reqfeat{n}");
            if t.column_index(&name).is_none() {
                add_column(t, &name);
            }
        }
        for n in 0..3 {
            set_cell(t, 1, &format!("reqfeat{n}"), None);
        }
        set_cell(t, 1, "reqfeat3", Some("99"));
    });
    let findings = issues_of(&source);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].1, IssueCode::UnresolvedReference);
    assert_eq!(findings[0].4.as_deref(), Some("reqfeat3"));

    let source = modified("feat", |t| {
        add_column(t, "orreqfeat2");
        set_cell(t, 2, "orreqfeat0", None);
        set_cell(t, 2, "orreqfeat2", Some("77"));
    });
    let findings = issues_of(&source);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].4.as_deref(), Some("orreqfeat2"));
}

#[test]
fn a_negative_dice_count_is_reported_on_numdice() {
    let source = modified("baseitems", |t| set_cell(t, 0, "numdice", Some("-2")));
    match RulesTables::load(&source).unwrap_err() {
        RulesError::BadCell { column, row, .. } => {
            assert_eq!(column, "numdice");
            assert_eq!(row, 0);
        }
        other => panic!("unexpected {other:?}"),
    }
}
