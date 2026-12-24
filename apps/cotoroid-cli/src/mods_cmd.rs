// SPDX-License-Identifier: GPL-3.0-or-later

//! `mods scan|status|move|enable|disable|option|folder|plan|apply|diff`: the mod manager's CLI (M1, M2).
//!
//! `scan` and `status` only read (apart from the hash and extraction caches);
//! the other commands write the mod list (`mod_list` in the configuration).
//! `folder <path>` writes the chosen folder into the mod list. `plan` resolves
//! the enabled mods onto `vanilla_reference` without saving; `apply` also
//! writes the resolved index. `diff <install-dir>` resolves like `plan` and
//! compares the virtual install with a real game folder (read-only); exit 1
//! on any difference. The mods folder itself is never written to.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_mods::apply::{ModStatus, Plan};
use cotoroid_mods::detect::ModKind;
use cotoroid_mods::diff::{self, Counts, DiffOptions, DiffReport};
use cotoroid_mods::ops::Placement;
use cotoroid_mods::reconcile::Change;
use cotoroid_mods::{Badge, Error as ModsError, FolderSource, ModManager, ModView, Status};
use cotoroid_resources::ProfileId;

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `mods`.
#[derive(Debug, Args)]
pub struct ModsArgs {
    #[command(subcommand)]
    kind: ModsKind,
}

#[derive(Debug, Subcommand)]
enum ModsKind {
    /// List the mods in the mods folder as the mod list sees them.
    Scan(ViewArgs),
    /// Like `scan`, plus what changed in the folder since the stored list.
    Status(ViewArgs),
    /// Move a mod before or after another (writes the mod list).
    Move(MoveArgs),
    /// Enable a mod (writes the mod list).
    Enable(NameArgs),
    /// Disable a mod; it keeps its place and options (writes the mod list).
    Disable(NameArgs),
    /// Choose a mod's options by id (writes the mod list).
    Option(OptionArgs),
    /// Show the mods folder, or choose it (writes the mod list).
    Folder(FolderArgs),
    /// Resolve the enabled mods onto the vanilla install without saving.
    Plan(ViewArgs),
    /// Resolve the enabled mods and write the resolved index.
    Apply(ApplyArgs),
    /// Compare the resolved install with a real installed game folder (read-only).
    Diff(DiffArgs),
}

#[derive(Debug, Args)]
struct ViewArgs {
    /// Print JSON instead of a table.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct FolderArgs {
    /// The new mods folder; omit to show the current one.
    #[arg(value_name = "PATH")]
    path: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct ApplyArgs {
    /// Apply even when some mods have errors (they are
    /// left out or partly applied, and reported).
    #[arg(long)]
    partial: bool,
    /// Print the plan as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct DiffArgs {
    /// The installed game folder to compare with (read-only), for example
    /// `private/installs/k1cp-reference`.
    #[arg(value_name = "INSTALL_DIR")]
    install: PathBuf,
    /// Print JSON instead of a table.
    #[arg(long)]
    json: bool,
    /// Show at most this many differences.
    #[arg(long, value_name = "N", default_value_t = 50)]
    limit: usize,
}

#[derive(Debug, Args)]
struct NameArgs {
    /// The mod: its exact name or a unique prefix (e.g. `006`).
    #[arg(value_name = "MOD")]
    name: String,
}

#[derive(Debug, Args)]
struct MoveArgs {
    /// The mod to move.
    #[arg(value_name = "MOD")]
    name: String,
    /// Put it directly before this mod.
    #[arg(
        long,
        value_name = "MOD",
        conflicts_with = "after",
        required_unless_present = "after"
    )]
    before: Option<String>,
    /// Put it directly after this mod.
    #[arg(long, value_name = "MOD")]
    after: Option<String>,
}

#[derive(Debug, Args)]
struct OptionArgs {
    /// The mod.
    #[arg(value_name = "MOD")]
    name: String,
    /// The chosen option ids (every other option is turned off).
    #[arg(value_name = "OPTION_ID")]
    ids: Vec<String>,
}

struct Ctx {
    mgr: ModManager,
    base: PathBuf,
    manifest_root: PathBuf,
}

fn context(config_args: &ConfigArgs) -> anyhow::Result<Ctx> {
    let loaded = load_from_cwd(config_args)?;
    let cfg = &loaded.config;
    Ok(Ctx {
        mgr: ModManager::new(
            cfg.mods_root.as_deref(),
            &cfg.mods_cache_root(cfg.game),
            &cfg.mod_list,
        )
        .with_game(cfg.game),
        base: cfg
            .install_root(ProfileId::modded_of(cfg.game))
            .to_path_buf(),
        manifest_root: cfg.manifest_root.clone(),
    })
}

fn badge_text(view: &ModView) -> String {
    view.badges
        .iter()
        .map(|b| match b {
            Badge::Refused(reason) => format!("Refused ({reason})"),
            Badge::OtherGame(why) => format!("Other game? ({why})"),
            other => other.label().to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn options_text(view: &ModView) -> String {
    let offered = view.offered();
    if offered.is_empty() {
        return "-".to_owned();
    }
    let chosen: Vec<&str> = offered
        .iter()
        .filter(|o| view.entry.options.contains(&o.id))
        .map(|o| o.id.as_str())
        .collect();
    let available: Vec<String> = offered
        .iter()
        .filter(|o| !view.entry.options.contains(&o.id))
        .map(|o| match &o.exclusive_group {
            Some(_) => format!("{} (pick one)", o.id),
            None => o.id.clone(),
        })
        .collect();
    let mut text = format!("chosen [{}]", chosen.join(", "));
    if !available.is_empty() {
        let _ = write!(text, " available [{}]", available.join(", "));
    }
    text
}

fn kind_text(view: &ModView) -> String {
    match view.detection.as_ref().map(|d| &d.kind) {
        Some(ModKind::Patcher {
            single: true,
            window_caption: Some(c),
            ..
        }) => format!("{} \"{c}\"", view.kind_label()),
        _ => view.kind_label().to_owned(),
    }
}

fn change_text(change: &Change) -> String {
    match change {
        Change::New {
            name,
            needs_choice,
            refused,
        } => {
            let note = if *refused {
                " (refused, disabled)"
            } else if *needs_choice {
                " (needs a choice, disabled)"
            } else {
                ""
            };
            format!("new      {name}{note}")
        }
        Change::Updated {
            name,
            dropped_options,
        } => {
            if dropped_options.is_empty() {
                format!("updated  {name}")
            } else {
                format!(
                    "updated  {name} (options no longer offered: {})",
                    dropped_options.join(", ")
                )
            }
        }
        Change::Reread {
            name,
            dropped_options,
        } => format!(
            "reread   {name} (choices no longer offered, choose again: {})",
            dropped_options.join(", ")
        ),
        Change::Renamed { from, to } => format!("renamed  {from} -> {to}"),
        Change::Missing { name } => format!("missing  {name}"),
        Change::Restored { name } => format!("restored {name}"),
    }
}

/// Renders a status as text.
#[must_use]
pub fn render(status: &Status, show_changes: bool) -> String {
    let mut out = String::new();
    if status.mods.is_empty() {
        out.push_str("no mods found\n");
    } else {
        let _ = writeln!(
            out,
            "{:>3}  {:<3}  {:<40}  {:<14}  {:<9}  options / status",
            "#", "on", "name", "kind", "readmes"
        );
        for v in &status.mods {
            let on = if v.entry.enabled { "yes" } else { "no" };
            let badges = badge_text(v);
            let _ = writeln!(
                out,
                "{:>3}  {:<3}  {:<40}  {:<14}  {:<9}  {}{}{}",
                v.position,
                on,
                v.entry.name,
                kind_text(v),
                v.readme_count(),
                options_text(v),
                if badges.is_empty() { "" } else { "  [" },
                if badges.is_empty() {
                    String::new()
                } else {
                    format!("{badges}]")
                },
            );
        }
    }
    if !status.ignored.is_empty() {
        let _ = writeln!(out, "\nignored files: {}", status.ignored.join(", "));
    }
    if show_changes {
        if status.changes.is_empty() {
            out.push_str("\nno changes since the stored mod list\n");
        } else {
            out.push_str("\nchanges since the stored mod list:\n");
            for c in &status.changes {
                let _ = writeln!(out, "  {}", change_text(c));
            }
        }
    }
    out
}

fn print(status: &Status, json: bool, show_changes: bool) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(status)?);
    } else {
        print!("{}", render(status, show_changes));
    }
    Ok(())
}

/// Renders a plan as a table of per-mod counts plus the conflicts.
#[must_use]
pub fn render_plan(plan: &Plan) -> String {
    let mut out = String::new();
    if plan.mods.is_empty() {
        out.push_str("no enabled mods\n");
    } else {
        let _ = writeln!(
            out,
            "{:>3}  {:<40}  {:<14}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  status",
            "#", "name", "kind", "ops", "skips", "warn", "err", "confl"
        );
        for m in &plan.mods {
            let status = match &m.status {
                ModStatus::Applied => "applied".to_owned(),
                ModStatus::Errors => "applied with errors".to_owned(),

                ModStatus::Refused(r) => format!("refused: {r}"),
                ModStatus::Missing => "missing from the folder; not applied".to_owned(),
            };
            let _ = writeln!(
                out,
                "{:>3}  {:<40}  {:<14}  {:>5}  {:>5}  {:>5}  {:>5}  {:>5}  {status}",
                m.position, m.name, m.kind, m.ops, m.skips, m.warnings, m.errors, m.conflicts
            );
        }
        for m in plan.mods.iter().filter(|m| m.errors > 0) {
            let _ = writeln!(out, "\nerrors in {}:", m.name);
            for e in m
                .log
                .entries
                .iter()
                .filter(|e| e.level == cotoroid_mods::patcher::LogLevel::Error)
            {
                let file = e
                    .file
                    .as_deref()
                    .map(|f| format!("{f}: "))
                    .unwrap_or_default();
                let _ = writeln!(out, "  {file}{}", e.message);
            }
        }
    }
    if plan.conflicts.is_empty() {
        out.push_str("\nno conflicts\n");
    } else {
        let _ = writeln!(out, "\n{} conflict(s):", plan.conflicts.len());
        for c in &plan.conflicts {
            let _ = writeln!(out, "  {}", serde_json::to_string(c).unwrap_or_default());
        }
    }
    out
}

/// Runs a `mods` command.
///
/// # Errors
///
/// Missing configuration, no mods folder chosen, an unreadable folder or
/// list, an invalid edit, or a refused apply.
/// Renders a diff report: the counts, then the kept differences.
pub fn render_diff(report: &DiffReport, fingerprint: &str, limit: usize) -> String {
    let mut out = String::new();
    let line = |out: &mut String, label: &str, c: &Counts| {
        let _ = writeln!(
            out,
            "  {label:<14} identical {:>6}  by value {:>6}  different {:>6}  only virtual {:>6}  only install {:>6}",
            c.identical, c.equal_by_value, c.different, c.only_in_virtual, c.only_in_install
        );
    };
    let _ = writeln!(
        out,
        "virtual install (mod-set {fingerprint}) against the installed folder:"
    );
    line(&mut out, "files", &report.files);
    for (area, c) in &report.areas {
        line(&mut out, &format!("  {area}"), c);
    }
    line(&mut out, "capsule entries", &report.capsule_entries);
    if report.differences.is_empty() {
        let _ = writeln!(out, "\nno differences");
        return out;
    }
    let shown = report.differences.len().min(limit);
    let _ = writeln!(
        out,
        "\n{} difference(s), showing {shown}:",
        report.differences_total
    );
    for d in report.differences.iter().take(limit) {
        let _ = writeln!(out, "  {} [{:?}/{}] {}", d.path, d.kind, d.format, d.detail);
    }
    out
}

pub fn run(args: &ModsArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let ctx = context(config_args)?;
    let mgr = &ctx.mgr;
    match &args.kind {
        ModsKind::Scan(v) => print(&mgr.status().context("scan failed")?, v.json, false)?,
        ModsKind::Status(v) => print(&mgr.status().context("status failed")?, v.json, true)?,
        ModsKind::Move(m) => {
            let placement = match (&m.before, &m.after) {
                (Some(t), None) => Placement::Before(t),
                (None, Some(t)) => Placement::After(t),
                _ => bail!("give exactly one of --before and --after"),
            };
            print(&mgr.move_mod(&m.name, placement)?, false, false)?;
        }
        ModsKind::Enable(n) => print(&mgr.enable(&n.name)?, false, false)?,
        ModsKind::Disable(n) => print(&mgr.disable(&n.name)?, false, false)?,
        ModsKind::Option(o) => print(&mgr.set_options(&o.name, &o.ids)?, false, false)?,
        ModsKind::Folder(f) => {
            if let Some(path) = &f.path {
                let status = mgr.set_mods_root(path)?;
                println!("mods folder set to {}", mgr.mods_folder()?.path.display());
                print(&status, false, false)?;
            } else {
                match mgr.mods_folder() {
                    Ok(folder) => {
                        let from = match folder.source {
                            FolderSource::ModList => "chosen in Cotoroid (mod list)",
                            FolderSource::Config => "configuration key mods_root",
                        };
                        println!("{}\n  from: {from}", folder.path.display());
                    }
                    Err(ModsError::NoModsFolder) => {
                        println!("no mods folder chosen: run `cotoroid mods folder <path>`");
                        return Ok(ExitCode::from(1));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        }
        ModsKind::Plan(v) => {
            let resolved = mgr
                .plan(&ctx.base, Some(&ctx.manifest_root))
                .context("plan failed")?;
            if v.json {
                println!("{}", serde_json::to_string_pretty(&resolved.plan)?);
            } else {
                print!("{}", render_plan(&resolved.plan));
                println!(
                    "\nmod-set fingerprint {} (not saved; run `mods apply`)",
                    resolved.fingerprint.id
                );
            }
        }
        ModsKind::Apply(a) => match mgr.apply(&ctx.base, Some(&ctx.manifest_root), a.partial) {
            Ok(applied) => {
                if a.json {
                    println!("{}", serde_json::to_string_pretty(&applied.resolved.plan)?);
                } else {
                    print!("{}", render_plan(&applied.resolved.plan));
                }
                println!(
                    "\nmod-set fingerprint {}\nindex {}",
                    applied.resolved.fingerprint.sha256,
                    applied.index_path.display()
                );
            }
            Err(ModsError::Refused { mods, plan }) => {
                if a.json {
                    println!("{}", serde_json::to_string_pretty(&plan)?);
                } else {
                    print!("{}", render_plan(&plan));
                }
                let e = ModsError::Refused { mods, plan };
                eprintln!("\n{e}");
                return Ok(ExitCode::from(2));
            }
            Err(e) => return Err(anyhow::Error::new(e).context("apply failed")),
        },
        ModsKind::Diff(d) => {
            let resolved = mgr
                .plan(&ctx.base, Some(&ctx.manifest_root))
                .context("plan failed")?;
            let report =
                diff::diff_install(&resolved.vfs, &d.install, &DiffOptions { keep: d.limit })
                    .context("diff failed")?;
            if d.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!(
                    "{}",
                    render_diff(&report, resolved.fingerprint.id.as_str(), d.limit)
                );
            }
            if !report.is_clean() {
                return Ok(ExitCode::from(1));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Debug, Parser)]
    struct Wrap {
        #[command(flatten)]
        args: ModsArgs,
    }

    fn parse(args: &[&str]) -> Result<Wrap, clap::Error> {
        Wrap::try_parse_from(std::iter::once("mods").chain(args.iter().copied()))
    }

    #[test]
    fn subcommands_parse() {
        assert!(parse(&["scan"]).is_ok());
        assert!(parse(&["status", "--json"]).is_ok());
        assert!(parse(&["enable", "006"]).is_ok());
        assert!(parse(&["disable", "006"]).is_ok());
        assert!(parse(&["folder"]).is_ok());
        let w = parse(&["folder", "D:/mods"]).expect("parse");
        let ModsKind::Folder(f) = w.args.kind else {
            panic!()
        };
        assert_eq!(f.path, Some(PathBuf::from("D:/mods")));
        assert!(parse(&["plan", "--json"]).is_ok());
        let w = parse(&["diff", "D:/inst", "--json", "--limit", "5"]).expect("parse");
        let ModsKind::Diff(d) = w.args.kind else {
            panic!()
        };
        assert!(d.json && d.limit == 5 && d.install.as_os_str() == "D:/inst");
        assert!(parse(&["diff"]).is_err());
        let w = parse(&["apply", "--partial"]).expect("parse");
        let ModsKind::Apply(a) = w.args.kind else {
            panic!()
        };
        assert!(a.partial && !a.json);
        let w = parse(&["option", "006", "main", "k1cp"]).expect("parse");
        let ModsKind::Option(o) = w.args.kind else {
            panic!()
        };
        assert_eq!(o.ids, ["main", "k1cp"]);
        let w = parse(&["move", "009", "--before", "007"]).expect("parse");
        let ModsKind::Move(m) = w.args.kind else {
            panic!()
        };
        assert_eq!(m.before.as_deref(), Some("007"));
        assert_eq!(m.after, None);
    }

    #[test]
    fn render_diff_lists_counts_and_limits_rows() {
        use cotoroid_mods::diff::{DiffKind, Difference};
        let mut r = DiffReport::default();
        r.files.only_in_install = 3;
        r.differences_total = 3;
        for i in 0..3 {
            r.differences.push(Difference {
                path: format!("override/f{i}.tga"),
                kind: DiffKind::OnlyInInstall,
                format: "file".into(),
                detail: "not in the virtual install".into(),
            });
        }
        let text = render_diff(&r, "abc", 2);
        assert!(text.contains("3 difference(s), showing 2"));
        assert!(text.contains("override/f1.tga") && !text.contains("override/f2.tga"));
        assert!(render_diff(&DiffReport::default(), "abc", 5).contains("no differences"));
    }

    #[test]
    fn move_needs_exactly_one_placement() {
        assert!(parse(&["move", "a"]).is_err());
        assert!(parse(&["move", "a", "--before", "b", "--after", "c"]).is_err());
        assert!(parse(&["move", "a", "--after", "c"]).is_ok());
        assert!(parse(&["enable"]).is_err());
        assert!(parse(&["bogus"]).is_err());
    }
}
