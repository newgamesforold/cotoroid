// SPDX-License-Identifier: GPL-3.0-or-later

//! `content check [--module NAME ... | --all]`: the T2 content invariants
//! over the active content profile (`cotoroid-content`).
//!
//! The output is counts, invariant ids and up to five example names and
//! indices per failing invariant (resrefs of conversations, scripts, WAVs and
//! journal tags). No dialogue or journal text is ever read into the report.
//! Findings never change the exit status unless `--strict` is given: a
//! failing invariant on K1CP content is a measurement, not a crash.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Subcommand};
use cotoroid_content::plot::{self, export};
use cotoroid_content::{ProfileRun, RunOptions, ScopeReport, Selection, report, run_profile_with};
use cotoroid_resources::{ResourceManager, StackOptions};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `content`.
#[derive(Debug, Args)]
pub struct ContentArgs {
    #[command(subcommand)]
    kind: ContentKind,
}

#[derive(Debug, Subcommand)]
enum ContentKind {
    /// Check dialogues and the journal against the resource stack.
    Check(CheckArgs),
    /// Build the plot-route graph (quests, dialogue, globals, transitions)
    /// and report what is reachable from the start of the game.
    Plot(PlotArgs),
    /// List the conversations a module's objects can start:
    /// starting links, entries, replies, voiced entries and scripts per
    /// conversation, as resref names and counts.
    Dialogue(DialogueArgs),
    /// List each kind's interactable objects (ADR-0020): default action
    /// or the reason there is none, lock and open flags, the gap to the
    /// nearest walkable point and the path length from the entry, as
    /// entity ids, resref names and numbers.
    Interact(DialogueArgs),
    /// List a module's outgoing links (ADR-0023): the doors and
    /// triggers that lead to a module, with the target module and waypoint
    /// resrefs, whether they exist, the path length from the entry, and the
    /// `StartNewModule` call sites with a constant module in the module's
    /// loaded scripts.
    Transitions(DialogueArgs),
    /// The store templates (UTM) of the profile as counts and numbers
    /// (ADR-0037): flags, mark-up and mark-down histograms,
    /// stock entries, and how the stocked items' stored cost relates to the
    /// base item table.
    Stores(crate::content_stores::StoresArgs),
    /// Where an item comes from: the UTI templates with a tag,
    /// the UTC, UTP, UTM, UTD, UTT and GIT files that carry them, and the
    /// scripts whose bytes name them. Resrefs and field paths only.
    Holders(crate::content_holders::HoldersArgs),
    /// How the creature templates set their starting hit points:
    /// counts per faction of full, at-base and below-base templates.
    Vitality(crate::content_vitality::VitalityArgs),
    /// The encounters of the profile, as counts (ADR-0053).
    Encounters(crate::content_encounters::EncountersArgs),
    /// The item properties of the profile's item templates: per property id the
    /// templates that carry it, how many are equippable and how many need an upgrade.
    ItemProps(crate::content_itemprops::ItemPropsArgs),
    /// The activation-property items grouped by the power they cast: spell row, labels, impact script, counts.
    Grenades(crate::content_grenades::GrenadesArgs),
    /// The upgrade slots and items of the profile, as counts.
    Upgrades(crate::content_upgrades::UpgradesArgs),
    /// The Pazaak side-deck card items: tags and property triples.
    Pazaak(crate::content_pazaak::PazaakArgs),
}

#[derive(Debug, Args)]
struct DialogueArgs {
    /// Module name (for example the stem of `modules/<name>.rim`).
    module: String,
    /// Seed of the world RNG.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

#[derive(Debug, Args)]
struct PlotArgs {
    /// Write the full graph and its analysis as JSON to this file. The graph
    /// is derived from game content: the path must be under the private root
    /// (private/logs/), and it must never be committed.
    #[arg(long, value_name = "FILE", global = true)]
    json: Option<PathBuf>,
    /// Start from this module instead of deriving the start from the module
    /// graph.
    #[arg(long, value_name = "MODULE", global = true)]
    from: Option<String>,
    #[command(subcommand)]
    sub: Option<PlotSub>,
}

#[derive(Debug, Subcommand)]
enum PlotSub {
    /// Print the chain of node ids that makes a journal entry reachable (or
    /// say why it is not).
    Why(WhyArgs),
}

#[derive(Debug, Args)]
struct WhyArgs {
    /// The journal category tag.
    tag: String,
    /// The entry id.
    entry: u32,
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// Check the conversations of this module (case-insensitive; repeatable).
    #[arg(long, value_name = "NAME", conflicts_with = "all")]
    module: Vec<String>,
    /// Check the `(global)` scope and every module of the install.
    #[arg(long)]
    all: bool,
    /// Also print one line per scope (modules with no conversations are
    /// counted but not listed).
    #[arg(long)]
    per_module: bool,
    /// Write the full result (every scope) as JSON to this file. Game-derived
    /// names: keep it under private/logs/.
    #[arg(long, value_name = "FILE")]
    json: Option<PathBuf>,
    /// With `--all`, skip the plot-route graph (it reads every script of the
    /// install).
    #[arg(long)]
    no_plot: bool,
    /// With `--all`, start the plot-route analysis at this module instead of
    /// at every root of the module graph.
    #[arg(long, value_name = "MODULE")]
    plot_from: Option<String>,
    /// Exit non-zero if any error-severity invariant failed.
    #[arg(long)]
    strict: bool,
}

/// Run `content`.
///
/// # Errors
///
/// Fails if neither `--module` nor `--all` is given, the profile cannot be
/// opened, a module is unknown, or the JSON file cannot be written.
pub fn run(args: &ContentArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match &args.kind {
        ContentKind::Check(a) => check(a, config_args),
        ContentKind::Plot(a) => plot_cmd(a, config_args),
        ContentKind::Dialogue(a) => dialogue(a, config_args),
        ContentKind::Stores(a) => crate::content_stores::run(a, config_args),
        ContentKind::Holders(a) => crate::content_holders::run(a, config_args),
        ContentKind::Encounters(a) => crate::content_encounters::run(a, config_args),
        ContentKind::Vitality(a) => crate::content_vitality::run(a, config_args),
        ContentKind::ItemProps(a) => crate::content_itemprops::run(a, config_args),
        ContentKind::Upgrades(a) => crate::content_upgrades::run(a, config_args),
        ContentKind::Grenades(a) => crate::content_grenades::run(a, config_args),
        ContentKind::Pazaak(a) => crate::content_pazaak::run(a, config_args),
        ContentKind::Transitions(a) => {
            let (loaded, profile, source) =
                crate::module_cmd::load_with_source(config_args, &a.module, a.seed)?;
            println!("profile: {profile}");
            print!(
                "{}",
                crate::module_transition::render_content(&loaded, Some(&source))
            );
            Ok(ExitCode::SUCCESS)
        }
        ContentKind::Interact(a) => {
            let (loaded, profile) = crate::module_cmd::load_named(config_args, &a.module, a.seed)?;
            println!("profile: {profile}");
            print!("{}", crate::module_interact::render_content(&loaded));
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn dialogue(a: &DialogueArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let (loaded, profile) = crate::module_cmd::load_named(config_args, &a.module, a.seed)?;
    println!("profile: {profile}");
    print!(
        "{}",
        crate::module_dialogue::render_content(
            &loaded.report.module,
            &loaded.report.scripts.dialogues,
            loaded.world.dialogue_library(),
        )
    );
    Ok(ExitCode::SUCCESS)
}

fn check(a: &CheckArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let selection = if a.all {
        Selection::All
    } else if a.module.is_empty() {
        anyhow::bail!("give --module NAME (repeatable) or --all");
    } else {
        Selection::Modules(a.module.clone())
    };
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let run = run_profile_with(
        &profile,
        &selection,
        StackOptions::default(),
        &RunOptions {
            plot: a.all && !a.no_plot,
            plot_from: a.plot_from.clone(),
        },
    )
    .with_context(|| format!("content check failed on the {} profile", profile.id))?;
    print!("{}", render(&run, a.per_module));
    if let Some(path) = &a.json {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&to_json(&run))?;
        std::fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))?;
    }
    let failed = run.journal.error_failures()
        + run.total.error_failures()
        + run.plot.as_ref().map_or(0, |p| p.report.error_failures());
    if a.strict && failed > 0 {
        Ok(ExitCode::FAILURE)
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn plot_cmd(a: &PlotArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let run = plot::run_plot(&mut manager, &profile.id.to_string(), a.from.as_deref())
        .with_context(|| format!("plot analysis failed on the {} profile", profile.id))?;
    match &a.sub {
        Some(PlotSub::Why(w)) => {
            let text = run
                .analysis
                .why_entry(&run.graph, &w.tag, w.entry)
                .map_err(|e| anyhow::anyhow!(e))?;
            print!("{text}");
        }
        None => {
            print!("{}", run.summary.render());
            // (route-v51) The creatures the playtest bot keeps clear of.
            let bursting = run.graph.bursting_templates();
            println!(
                "
bursting creature templates: {}",
                bursting.len()
            );
            for (template, reach) in &bursting {
                println!("  {template:<20} reach {reach} mm");
            }
        }
    }
    if let Some(path) = &a.json {
        write_graph(path, &loaded.config.private_root, &run)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Write the graph JSON, but only under the private root: it is derived from
/// game content and must never end up in the repository.
fn write_graph(
    path: &std::path::Path,
    private_root: &std::path::Path,
    run: &plot::PlotRun,
) -> anyhow::Result<()> {
    use std::path::Path;
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let file = absolute
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("no file name in {}", path.display()))?
        .to_owned();
    let parent = absolute
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    // Decide before creating anything: the nearest existing ancestor, with
    // the not-yet-existing tail appended, must lie under the private root.
    let mut existing = parent.as_path();
    while !existing.exists() {
        existing = existing.parent().unwrap_or_else(|| Path::new("."));
    }
    let tail = parent
        .strip_prefix(existing)
        .unwrap_or_else(|_| Path::new(""));
    let resolved = existing.canonicalize()?.join(tail);
    let private = private_root
        .canonicalize()
        .with_context(|| format!("private root {} does not exist", private_root.display()))?;
    anyhow::ensure!(
        resolved.starts_with(&private) && !tail.components().any(|c| c.as_os_str() == ".."),
        "the graph is derived from game content: write it under {} (private/logs/), not {}",
        private.display(),
        resolved.display()
    );
    std::fs::create_dir_all(&resolved)?;
    let target = resolved.join(file);
    let mut w = std::io::BufWriter::new(
        std::fs::File::create(&target)
            .with_context(|| format!("cannot write {}", target.display()))?,
    );
    export::write_json(&run.graph, &run.analysis, &run.summary, &mut w)?;
    std::io::Write::flush(&mut w)?;
    println!("graph written to {}", target.display());
    Ok(())
}

fn to_json(run: &ProfileRun) -> serde_json::Value {
    serde_json::json!({
        "profile": run.profile,
        "notes": run.notes,
        "journal": run.journal.to_json(),
        "total": run.total.to_json(),
        "plot": run.plot.as_ref().map(|p| serde_json::json!({
            "report": p.report.to_json(),
            "summary": p.summary.to_json(),
        })),
        "scopes": run.scopes.iter().map(ScopeReport::to_json).collect::<Vec<_>>(),
    })
}

/// The per-scope summary line columns: failed counts of the error
/// invariants plus unreachable nodes.
const SUMMARY_COLUMNS: &[(&str, &str)] = &[
    ("links", report::DLG_LINKS_IN_RANGE),
    ("scripts", report::DLG_SCRIPTS_RESOLVE),
    ("strrefs", report::DLG_STRREFS_RESOLVE),
    ("vo", report::DLG_VO_RESOLVE),
    ("sound", report::DLG_SOUND_RESOLVE),
    ("quest", report::DLG_QUEST_CATEGORY),
    ("q-entry", report::DLG_QUEST_ENTRY),
    ("unreach", report::DLG_NODES_REACHABLE),
];

fn failed(r: &ScopeReport, id: &str) -> u64 {
    r.results.get(id).map_or(0, |x| x.failed)
}

/// The text report.
#[must_use]
pub fn render(run: &ProfileRun, per_module: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "content check: profile {}   scopes: {}",
        run.profile,
        run.scopes.len()
    );
    for n in &run.notes {
        let _ = writeln!(out, "note: {n}");
    }
    let _ = writeln!(out, "\n== journal (global.jrl)");
    out.push_str(&run.journal.render_table());
    out.push_str(&run.journal.render_counters());

    let with_dlgs = run
        .scopes
        .iter()
        .filter(|s| s.counters.get("dlg.files").copied().unwrap_or(0) > 0 || has_checked(s))
        .count();
    let title = if run.scopes.len() == 1 {
        format!("scope {}", run.scopes[0].scope)
    } else {
        format!(
            "total over {} scopes ({} with conversations)",
            run.scopes.len(),
            with_dlgs
        )
    };
    let _ = writeln!(out, "\n== {title}");
    out.push_str(&run.total.render_table());
    let _ = writeln!(out, "counters:");
    out.push_str(&run.total.render_counters());

    if let Some(p) = &run.plot {
        let _ = writeln!(
            out,
            "
== plot-route graph (start {}; {})",
            p.summary.start.modules.join(", "),
            p.summary.start.how
        );
        out.push_str(&p.report.render_table());
        let _ = writeln!(
            out,
            "quest end states reachable: {} of {}; categories with an end reached: {} of {}",
            p.summary.end_entries_reached,
            p.summary.end_entries,
            p.summary.categories_end_reached,
            p.summary.categories_with_end
        );
        let _ = writeln!(out, "(run `content plot` for the full summary)");
    }

    if per_module && run.scopes.len() > 1 {
        let _ = writeln!(out, "\n== per scope (failed counts)");
        let _ = write!(out, "{:<22} {:>5} {:>7}", "scope", "dlgs", "nodes");
        for (label, _) in SUMMARY_COLUMNS {
            let _ = write!(out, " {label:>8}");
        }
        let _ = writeln!(out);
        let mut hidden = 0;
        for s in &run.scopes {
            let dlgs = s.counters.get("dlg.files").copied().unwrap_or(0);
            if dlgs == 0 && !has_checked(s) {
                hidden += 1;
                continue;
            }
            let nodes = s.counters.get("dlg.entries").copied().unwrap_or(0)
                + s.counters.get("dlg.replies").copied().unwrap_or(0);
            let _ = write!(out, "{:<22} {dlgs:>5} {nodes:>7}", s.scope);
            for (_, id) in SUMMARY_COLUMNS {
                let _ = write!(out, " {:>8}", failed(s, id));
            }
            let _ = writeln!(out);
        }
        let _ = writeln!(out, "({hidden} scopes with no conversations not listed)");
    }
    out
}

fn has_checked(s: &ScopeReport) -> bool {
    s.results
        .get(report::DLG_PARSE)
        .is_some_and(|r| r.checked > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(name: &str, dlgs: u64, bad_scripts: u64) -> ScopeReport {
        let mut s = ScopeReport::new(name);
        if dlgs > 0 {
            s.pass_many(report::DLG_PARSE, dlgs);
            s.count("dlg.files", dlgs);
        }
        for i in 0..bad_scripts {
            s.record(report::DLG_SCRIPTS_RESOLVE, false, || format!("d: {i}"));
        }
        s
    }

    #[test]
    fn renders_totals_and_a_per_scope_table_without_empty_scopes() {
        let mut run = ProfileRun {
            profile: "k1-patched".into(),
            notes: vec!["dialog.tlk not found in the install root".into()],
            scopes: vec![scope("m_a", 2, 1), scope("m_b", 0, 0), scope("m_c", 3, 0)],
            ..ProfileRun::default()
        };
        run.journal = ScopeReport::new("journal");
        for s in &run.scopes.clone() {
            run.total.merge(s);
        }
        let text = render(&run, true);
        assert!(text.starts_with("content check: profile k1-patched   scopes: 3\n"));
        assert!(text.contains("note: dialog.tlk not found"));
        assert!(text.contains("total over 3 scopes (2 with conversations)"));
        assert!(text.contains("dlg.scripts.resolve examples (1 failed):"));
        assert!(text.contains("m_a/d: 0"), "merged examples name the scope");
        assert!(text.contains("m_a"));
        assert!(!text.lines().any(|l| l.starts_with("m_b")));
        assert!(text.contains("(1 scopes with no conversations not listed)"));
        let j = to_json(&run);
        assert_eq!(j["scopes"].as_array().unwrap().len(), 3);
        assert_eq!(j["profile"], "k1-patched");
    }

    #[test]
    fn a_single_scope_is_titled_by_its_name() {
        let run = ProfileRun {
            profile: "k1-vanilla".into(),
            scopes: vec![scope("end_m01aa", 4, 0)],
            total: scope("end_m01aa", 4, 0),
            ..ProfileRun::default()
        };
        let text = render(&run, true);
        assert!(text.contains("== scope end_m01aa"));
        assert!(!text.contains("per scope"));
    }
}
