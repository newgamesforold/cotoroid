// SPDX-License-Identifier: GPL-3.0-or-later

//! `rules check|show`: the 2DA-driven D20 data layer of `cotoroid-rules`.
//!
//! * `rules check [--verbose] [--strict]` loads every rules table of the
//!   active profile through the resource stack, prints per-table provenance,
//!   rows and columns, then the cross-reference findings (counted by kind;
//!   `--verbose` lists them). It prints table names, row indices and column
//!   names, never cell contents.
//! * `rules show class <label|row> [--levels N]` prints the progression of
//!   one class, level by level, as numbers only.
//!
//! The profile comes from the global `--profile` flag or the configuration.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Subcommand};
use cotoroid_resources::{ResourceManager, StackOptions};
use cotoroid_rules::{
    ClassId, ClassLevel, ClassRow, IssueCode, LoadReport, RulesTables, Severity, TableSource,
};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `rules`.
#[derive(Debug, Args)]
pub struct RulesArgs {
    #[command(subcommand)]
    kind: RulesKind,
}

#[derive(Debug, Subcommand)]
enum RulesKind {
    /// Load every rules table and report rows, columns, provenance and
    /// cross-reference findings.
    Check(CheckArgs),
    /// Print a progression table (numbers only).
    Show(ShowArgs),
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// List every finding instead of counting them by kind.
    #[arg(long)]
    verbose: bool,
    /// Exit non-zero on any error-level finding (default: only when a table
    /// fails to load).
    #[arg(long)]
    strict: bool,
}

#[derive(Debug, Args)]
struct ShowArgs {
    #[command(subcommand)]
    what: ShowKind,
}

#[derive(Debug, Subcommand)]
enum ShowKind {
    /// The progression of one class: BAB, saves, feat picks, skill points,
    /// hit die, Force powers and defence bonus per class level.
    Class(ClassArgs),
}

#[derive(Debug, Args)]
struct ClassArgs {
    /// The class: a row index of `classes` or its label (case-insensitive).
    class: String,
    /// How many levels to print (default: the level cap of the loaded tables).
    #[arg(long, value_name = "N")]
    levels: Option<u32>,
}

/// Renders the `rules check` report. Pure; prints no cell contents.
#[must_use]
pub fn render_check(profile: &str, report: &LoadReport, verbose: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "profile: {profile}");
    let _ = writeln!(
        out,
        "{:<20} {:<28} {:>6} {:>5}  status",
        "table", "provider", "rows", "cols"
    );
    for status in &report.statuses {
        let (provider, rows, cols) = status.meta.as_ref().map_or_else(
            || ("-".to_owned(), "-".to_owned(), "-".to_owned()),
            |m| {
                (
                    m.provider.clone(),
                    m.rows.to_string(),
                    m.columns.to_string(),
                )
            },
        );
        let verdict = status
            .error
            .as_ref()
            .map_or_else(|| "ok".to_owned(), |e| format!("FAILED {}: {e}", e.kind()));
        let _ = writeln!(
            out,
            "{:<20} {:<28} {:>6} {:>5}  {}",
            status.name, provider, rows, cols, verdict
        );
    }
    let loaded = report.statuses.iter().filter(|s| s.is_ok()).count();
    let _ = writeln!(
        out,
        "tables: {} attempted, {} loaded, {} failed",
        report.statuses.len(),
        loaded,
        report.statuses.len() - loaded
    );
    let t = &report.tables;
    let _ = writeln!(
        out,
        "typed rows: classes {}, feats {}, skills {}, baseitems {}, racialtypes {}, \
         creaturesize {}, appearance {}, spells {}, exptable {}",
        t.classes.len(),
        t.feats.len(),
        t.skills.len(),
        t.base_items.len(),
        t.racial_types.len(),
        t.creature_sizes.len(),
        t.appearances.len(),
        t.spells.len(),
        t.exp.entries().len()
    );
    let _ = writeln!(
        out,
        "xptable: {} levels, {} challenge ratings",
        t.xp_awards.levels.len(),
        t.xp_awards.challenge_ratings.len()
    );
    let _ = writeln!(
        out,
        "per-class tables: {} attack, {} saving throw; level cap {}",
        t.attack_tables.len(),
        t.save_tables.len(),
        t.level_cap()
    );

    let _ = writeln!(out);
    if report.issues.is_empty() {
        let _ = writeln!(out, "cross-references: no findings");
    } else {
        let mut counts: BTreeMap<(Severity, IssueCode, &str), usize> = BTreeMap::new();
        for issue in &report.issues {
            *counts
                .entry((issue.severity, issue.code, issue.table.as_str()))
                .or_insert(0) += 1;
        }
        let errors = report
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count();
        let warnings = report
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Warning)
            .count();
        let _ = writeln!(
            out,
            "cross-references: {} findings ({errors} errors, {warnings} warnings, {} notes)",
            report.issues.len(),
            report.issues.len() - errors - warnings
        );
        let _ = writeln!(
            out,
            "{:<8} {:<22} {:<20} {:>6}",
            "severity", "kind", "table", "count"
        );
        for ((severity, code, table), n) in counts.iter().rev() {
            let _ = writeln!(out, "{severity:<8} {:<22} {table:<20} {n:>6}", code.name());
        }
        if verbose {
            let _ = writeln!(out);
            for issue in &report.issues {
                let _ = writeln!(out, "{issue}");
            }
        }
    }
    out
}

/// Finds a class by row index or label.
///
/// # Errors
///
/// The selector matches no row.
pub fn find_class<'a>(tables: &'a RulesTables, selector: &str) -> anyhow::Result<&'a ClassRow> {
    let by_index = selector
        .trim()
        .parse::<u32>()
        .ok()
        .and_then(|n| tables.classes.get(ClassId(n)));
    by_index
        .or_else(|| tables.classes.by_label(selector.trim()))
        .with_context(|| {
            format!(
                "no class `{selector}` (`classes` has {} rows)",
                tables.classes.len()
            )
        })
}

/// Renders the progression of one class from level 1 to `levels`. A cell that
/// a table cannot answer prints as `-`; the reason is listed after the table.
/// Skill points are shown for an INT modifier of 0 and for a later level
/// (first-level multiplier not applied).
#[must_use]
pub fn render_class(tables: &RulesTables, class: &ClassRow, levels: u32) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "class row {}: hit die d{}, skill point base {}, force die {}, player class {}, \
         spellcaster {}",
        class.id.0,
        class.hit_die,
        class.skill_point_base,
        class.force_die,
        class.player_class,
        class.spellcaster
    );
    let _ = writeln!(
        out,
        "tables: attack `{}`, saves `{}`, feats `{}`, skills `{}`, featgain `{}`",
        class.attack_bonus_table,
        class.saving_throw_table,
        class.feats_table,
        class.skills_table,
        class.feat_gain
    );
    let skill_points = tables
        .skill_points_for_level(class.id, 0, false)
        .map_or_else(|_| "-".to_owned(), |p| p.to_string());
    let _ = writeln!(
        out,
        "skill points per level (INT modifier 0): {skill_points}; hit points per level at \
         CON modifier 0: {}",
        tables
            .hit_points_per_level(class.id, 0)
            .map_or_else(|_| "-".to_owned(), |h| h.to_string())
    );
    let _ = writeln!(
        out,
        "{:>5} {:>5} {:>5} {:>5} {:>5} {:>8} {:>8} {:>7} {:>8} {:>10} {:>10}",
        "level",
        "bab",
        "fort",
        "ref",
        "will",
        "feat_reg",
        "feat_bon",
        "granted",
        "powers",
        "defense",
        "xp_to_reach"
    );
    let dash = || "-".to_owned();
    let mut notes: BTreeMap<String, ()> = BTreeMap::new();
    let mut note = |e: &dyn std::fmt::Display| {
        notes.insert(e.to_string(), ());
    };
    for level in 1..=levels {
        let one = [ClassLevel::new(class.id, level)];
        let bab = match tables.base_attack_bonus(&one) {
            Ok(v) => v.to_string(),
            Err(e) => {
                note(&e);
                dash()
            }
        };
        let (fort, refl, will) = match tables.saving_throws(&one) {
            Ok(s) => (
                s.fortitude.to_string(),
                s.reflex.to_string(),
                s.will.to_string(),
            ),
            Err(e) => {
                note(&e);
                (dash(), dash(), dash())
            }
        };
        let (reg, bon) = match tables.feat_slots_at(class.id, level) {
            Ok(s) => (s.regular.to_string(), s.bonus.to_string()),
            Err(e) => {
                note(&e);
                (dash(), dash())
            }
        };
        let granted = match tables.feats_granted_at(class.id, level) {
            Ok(v) => v.len().to_string(),
            Err(e) => {
                note(&e);
                dash()
            }
        };
        let powers = match tables.powers_gained_at(class.id, level) {
            Ok(Some(v)) => v.to_string(),
            Ok(None) => dash(),
            Err(e) => {
                note(&e);
                dash()
            }
        };
        let defense = match tables.defense_bonus(class.id, level) {
            Ok(Some(v)) => v.to_string(),
            Ok(None) => dash(),
            Err(e) => {
                note(&e);
                dash()
            }
        };
        let xp = match tables.xp_for_level(level) {
            Ok(v) => v.to_string(),
            Err(e) => {
                note(&e);
                dash()
            }
        };
        let _ = writeln!(
            out,
            "{level:>5} {bab:>5} {fort:>5} {refl:>5} {will:>5} {reg:>8} {bon:>8} {granted:>7} \
             {powers:>8} {defense:>10} {xp:>10}"
        );
    }
    for message in notes.keys() {
        let _ = writeln!(out, "note: {message}");
    }
    out
}

/// Runs `rules`.
///
/// # Errors
///
/// Configuration and opening errors, and an unknown class.
pub fn run(args: &RulesArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (manager, _report) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    run_with(&args.kind, &profile.id.to_string(), &manager)
}

fn run_with(kind: &RulesKind, profile: &str, source: &dyn TableSource) -> anyhow::Result<ExitCode> {
    let report = RulesTables::load_report(source);
    match kind {
        RulesKind::Check(a) => {
            print!("{}", render_check(profile, &report, a.verbose));
            let table_failed = report.first_error().is_some();
            let error_findings = report.issues.iter().any(|i| i.severity == Severity::Error);
            Ok(if table_failed || (a.strict && error_findings) {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
        RulesKind::Show(ShowArgs {
            what: ShowKind::Class(a),
        }) => {
            let class = find_class(&report.tables, &a.class)?;
            let levels = a.levels.unwrap_or_else(|| report.tables.level_cap());
            println!("profile: {profile}");
            print!("{}", render_class(&report.tables, class, levels));
            Ok(ExitCode::SUCCESS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_rules::testing::synthetic_source;

    #[test]
    fn check_reports_every_table_and_no_failures_on_the_synthetic_set() {
        let report = RulesTables::load_report(&synthetic_source());
        let text = render_check("synthetic", &report, false);
        assert!(text.contains("profile: synthetic"));
        assert!(text.contains("0 failed"), "{text}");
        assert!(text.contains("classes"));
        assert!(text.contains("memory"));
    }

    #[test]
    fn check_names_a_missing_table_and_exits_non_zero() {
        let mut source = synthetic_source();
        source.remove("skills");
        let report = RulesTables::load_report(&source);
        let text = render_check("p", &report, false);
        assert!(text.contains("FAILED missing-table"), "{text}");
        assert!(text.contains("1 failed"), "{text}");
        let kind = RulesKind::Check(CheckArgs {
            verbose: false,
            strict: false,
        });
        assert_eq!(
            format!("{:?}", run_with(&kind, "p", &source).unwrap()),
            format!("{:?}", ExitCode::FAILURE)
        );
    }

    #[test]
    fn findings_are_counted_and_listed_only_when_verbose() {
        let mut source = synthetic_source();
        let t = source.get_mut("feat").unwrap();
        let c = t.column_index("prereqfeat1").unwrap();
        t.rows[2].cells[c] = Some("40".to_owned());
        let report = RulesTables::load_report(&source);
        let brief = render_check("p", &report, false);
        assert!(
            brief.contains("1 findings (1 errors, 0 warnings"),
            "{brief}"
        );
        assert!(brief.contains("unresolved-reference"), "{brief}");
        assert!(!brief.contains("row 2 column"), "{brief}");
        let long = render_check("p", &report, true);
        assert!(
            long.contains("in `feat` row 2 column `prereqfeat1`"),
            "{long}"
        );
        let strict = RulesKind::Check(CheckArgs {
            verbose: false,
            strict: true,
        });
        assert_eq!(
            format!("{:?}", run_with(&strict, "p", &source).unwrap()),
            format!("{:?}", ExitCode::FAILURE)
        );
        let lenient = RulesKind::Check(CheckArgs {
            verbose: false,
            strict: false,
        });
        assert_eq!(
            format!("{:?}", run_with(&lenient, "p", &source).unwrap()),
            format!("{:?}", ExitCode::SUCCESS)
        );
    }

    #[test]
    fn a_class_is_found_by_row_or_by_label_and_unknown_is_an_error() {
        let report = RulesTables::load_report(&synthetic_source());
        let by_row = find_class(&report.tables, "0").unwrap();
        let by_label = find_class(&report.tables, &by_row.label.to_uppercase()).unwrap();
        assert_eq!(by_row.id, by_label.id);
        assert!(find_class(&report.tables, "9999").is_err());
        assert!(find_class(&report.tables, "no such class").is_err());
    }

    #[test]
    fn show_class_prints_one_line_per_level_with_hand_computed_numbers() {
        let report = RulesTables::load_report(&synthetic_source());
        let class = find_class(&report.tables, "0").unwrap();
        let text = render_class(&report.tables, class, 3);
        let rows: Vec<&str> = text
            .lines()
            .filter(|l| l.trim_start().starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        assert_eq!(rows.len(), 3, "{text}");
        // Synthetic class 0 uses `t_atk_a` (BAB 1, 2, 3) and `t_st_a`
        // (fortitude 2, 3, 3).
        let first: Vec<&str> = rows[0].split_whitespace().collect();
        assert_eq!(&first[..3], ["1", "1", "2"], "{text}");
        let third: Vec<&str> = rows[2].split_whitespace().collect();
        assert_eq!(&third[..3], ["3", "3", "3"], "{text}");
    }

    #[test]
    fn levels_past_the_tables_print_dashes_and_a_note() {
        let report = RulesTables::load_report(&synthetic_source());
        let class = find_class(&report.tables, "0").unwrap();
        let text = render_class(&report.tables, class, 8);
        assert!(text.contains("note:"), "{text}");
        let last = text
            .lines()
            .rfind(|l| l.trim_start().starts_with('8'))
            .unwrap();
        assert!(last.contains('-'), "{last}");
    }
}
