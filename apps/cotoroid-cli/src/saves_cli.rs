// SPDX-License-Identifier: GPL-3.0-or-later

//! The `saves` subcommands: `scan`, `index`, `intake`, `query`.
//!
//! `scan` and `index` only read saves. They write quarantine **records**
//! (`<lab>/private/saves/quarantine/<save-id>/reason.txt`) for saves that
//! fail, and `index` writes `<lab>/private/saves/index/saves.json`. `intake`
//! takes a downloaded zip (or a directory someone else extracted) into
//! `<lab>/private/saves/community/<source>/<pack-id>/` and is the only
//! command that writes below `community/`.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_resources::ResolvedConfig;

use crate::saves_index::{SaveIndex, make_index, parse_query, query, read_index, write_index};
use crate::saves_intake::{self, DirInput, IntakeError, IntakeInput, IntakeRequest, Provenance};
use crate::saves_scan::{
    ScanOptions, ScanReport, build_catalogues, default_roots, render_stats, scan, write_quarantine,
};

/// Arguments of `saves`.
#[derive(Debug, Args)]
pub struct SavesArgs {
    #[command(subcommand)]
    command: SavesCommand,
}

#[derive(Debug, Subcommand)]
enum SavesCommand {
    /// Find, open, classify and count save folders (read-only; writes
    /// quarantine records for failures).
    Scan(ScanArgs),
    /// Scan and write `private/saves/index/saves.json`.
    Index(IndexArgs),
    /// Safely take a downloaded zip (or a directory extracted from another
    /// archive format) into `private/saves/community/`.
    Intake(Box<IntakeArgs>),
    /// Filter the index: `saves query class=k1cp-consistent module=end_m01aa`.
    Query(QueryArgs),
    /// Start a world from a save and print the load report (ADR-0021); with
    /// `--all`, every save of the index as counts.
    Load(crate::saves_load::LoadArgs),
    /// Cotoroid's own saves (ADR-0031): `saves cotoroid inspect PATH`.
    Cotoroid(crate::cotoroid_saves::CotoroidArgs),
}

#[derive(Debug, Args)]
struct ScanArgs {
    /// Directories to search (default: the saves root, each install's
    /// `saves/` and the source snapshot's `saves/`).
    dirs: Vec<PathBuf>,
    /// Also check the container and GFF round trips (reads every byte).
    #[arg(long)]
    roundtrip: bool,
    /// Do not write quarantine records.
    #[arg(long)]
    no_quarantine: bool,
}

#[derive(Debug, Args)]
struct IndexArgs {
    /// Directories to search (same defaults as `scan`).
    dirs: Vec<PathBuf>,
    /// Do not write quarantine records.
    #[arg(long)]
    no_quarantine: bool,
    /// Write the index here instead of `<saves root>/index/saves.json`.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[command(group(
    clap::ArgGroup::new("input")
        .required(true)
        .multiple(false)
        .args(["zip", "dir"])
))]
struct IntakeArgs {
    /// The zip archive (Cotoroid extracts it). Give this or `--dir`.
    #[arg(value_name = "ARCHIVE")]
    zip: Option<PathBuf>,
    /// A directory someone else already extracted (for example from a `.7z`).
    /// It is only read: validated like a zip, then copied. Give this or the
    /// zip archive.
    #[arg(long, value_name = "DIR")]
    dir: Option<PathBuf>,
    /// With `--dir`: the archive the directory was extracted from. It is
    /// hashed as bytes for provenance.toml and never opened as an archive.
    #[arg(
        long = "archive",
        value_name = "FILE",
        requires = "dir",
        conflicts_with = "archive_sha256"
    )]
    from_archive: Option<PathBuf>,
    /// With `--dir`: the SHA-256 (64 hex digits) of that archive, when the
    /// file is not at hand.
    #[arg(long, value_name = "HEX", requires = "dir")]
    archive_sha256: Option<String>,
    /// Validate and report what would be taken in, writing nothing (no
    /// destination, no staging, no quarantine record). A directory is read
    /// and hashed completely; a zip only has its central directory checked.
    #[arg(long)]
    dry_run: bool,
    /// Source slug, for example `deadlystream`.
    #[arg(long)]
    source: String,
    /// Pack slug (default: derived from the archive name and hash).
    #[arg(long)]
    pack_id: Option<String>,
    /// `source_url` for provenance.toml.
    #[arg(long, default_value = "")]
    source_url: String,
    /// `uploader` for provenance.toml.
    #[arg(long, default_value = "")]
    uploader: String,
    /// `claimed_edition`: steam, gog, disc or unknown.
    #[arg(long, default_value = "unknown")]
    claimed_edition: String,
    /// `claimed_k1cp`: a version, `none` or `unknown`.
    #[arg(long, default_value = "unknown")]
    claimed_k1cp: String,
    /// `claimed_mods` entry (repeatable).
    #[arg(long = "claimed-mod")]
    claimed_mods: Vec<String>,
    /// `playthrough_hint`.
    #[arg(long, default_value = "")]
    playthrough_hint: String,
    /// `notes`.
    #[arg(long, default_value = "")]
    notes: String,
    /// `downloaded` as YYYY-MM-DD (default: today, UTC).
    #[arg(long)]
    downloaded: Option<String>,
}

#[derive(Debug, Args)]
struct QueryArgs {
    /// Terms `key=value` or `key!=value`, all of which must hold.
    #[arg(required = true)]
    terms: Vec<String>,
    /// Read this index instead of `<saves root>/index/saves.json`.
    #[arg(long, value_name = "FILE")]
    index: Option<PathBuf>,
    /// Print the matching entries as JSON.
    #[arg(long)]
    json: bool,
}

/// Wall-clock time is allowed in the CLI (only the simulation crates ban it).
#[allow(clippy::disallowed_methods)]
fn now() -> std::time::Instant {
    std::time::Instant::now()
}

#[allow(clippy::disallowed_methods)]
fn today_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    saves_intake::civil_date(i64::try_from(secs / 86_400).unwrap_or(0))
}

fn run_scan(
    cfg: &ResolvedConfig,
    dirs: &[PathBuf],
    options: &ScanOptions,
) -> anyhow::Result<ScanReport> {
    let roots = if dirs.is_empty() {
        default_roots(cfg)
    } else {
        dirs.to_vec()
    };
    if roots.is_empty() {
        bail!("no save directories found; pass a directory or check the configuration");
    }
    let cats = build_catalogues(cfg);
    let mut report = scan(
        &cfg.lab_root,
        &roots,
        (cats.vanilla.as_ref(), cats.k1cp.as_ref()),
        options,
    );
    report.notes.extend(cats.notes);
    if let Some(q) = &options.quarantine_dir {
        let n = write_quarantine(q, &report)?;
        report
            .notes
            .push(format!("{n} quarantine record(s) written"));
    }
    Ok(report)
}

/// Run a `saves` subcommand.
///
/// # Errors
///
/// Anything the subcommand reports; the message never contains save content.
pub fn run(args: &SavesArgs, cfg: &ResolvedConfig) -> anyhow::Result<ExitCode> {
    let quarantine_dir = cfg.saves_root.join("quarantine");
    let index_path = cfg.saves_root.join("index").join("saves.json");
    match &args.command {
        SavesCommand::Scan(a) => {
            let started = now();
            let options = ScanOptions {
                roundtrip: a.roundtrip,
                quarantine_dir: (!a.no_quarantine).then_some(quarantine_dir),
            };
            let report = run_scan(cfg, &a.dirs, &options)?;
            print!("{}", render_stats(&report));
            println!("elapsed: {:.1} s", started.elapsed().as_secs_f64());
            Ok(ExitCode::SUCCESS)
        }
        SavesCommand::Index(a) => {
            let started = now();
            let options = ScanOptions {
                roundtrip: false,
                quarantine_dir: (!a.no_quarantine).then_some(quarantine_dir),
            };
            let report = run_scan(cfg, &a.dirs, &options)?;
            let out = a.out.clone().unwrap_or(index_path);
            let index = make_index(report.entries.clone());
            write_index(&out, &index)?;
            print!("{}", render_stats(&report));
            println!(
                "index: {} entries written to {}",
                index.count,
                out.display()
            );
            println!("elapsed: {:.1} s", started.elapsed().as_secs_f64());
            Ok(ExitCode::SUCCESS)
        }
        SavesCommand::Intake(a) => {
            let downloaded = match &a.downloaded {
                Some(d) if saves_intake::is_date(d) => d.clone(),
                Some(_) => bail!("--downloaded must be YYYY-MM-DD"),
                None => today_utc(),
            };
            let input = match (&a.zip, &a.dir) {
                (Some(_), None) if a.from_archive.is_some() || a.archive_sha256.is_some() => {
                    bail!("--archive and --archive-sha256 belong to --dir")
                }
                (Some(zip), None) => IntakeInput::Zip(zip.clone()),
                (None, Some(dir)) => IntakeInput::Dir(DirInput {
                    dir: dir.clone(),
                    archive: a.from_archive.clone(),
                    archive_sha256: a.archive_sha256.clone(),
                }),
                _ => bail!("give exactly one of the zip archive and --dir"),
            };
            let req = IntakeRequest {
                input,
                saves_root: cfg.saves_root.clone(),
                lab_root: cfg.lab_root.clone(),
                source: a.source.clone(),
                pack_id: a.pack_id.clone(),
                provenance: Provenance {
                    source_url: a.source_url.clone(),
                    uploader: a.uploader.clone(),
                    claimed_edition: a.claimed_edition.clone(),
                    claimed_k1cp: a.claimed_k1cp.clone(),
                    claimed_mods: a.claimed_mods.clone(),
                    playthrough_hint: a.playthrough_hint.clone(),
                    notes: a.notes.clone(),
                    downloaded,
                },
            };
            let refused = |e: IntakeError| match e {
                IntakeError::Unsafe { .. } | IntakeError::Limit(_) | IntakeError::BadZip(_) => {
                    eprintln!("intake refused: {e}");
                    Ok(ExitCode::FAILURE)
                }
                e => Err(e).context("intake failed"),
            };
            if a.dry_run {
                return match saves_intake::dry_run(&req) {
                    Ok(r) => {
                        println!("dry run: nothing was written");
                        println!("intake mode: {}", r.intake_mode);
                        println!(
                            "archive sha256: {}",
                            r.archive_sha256.as_deref().unwrap_or("(none)")
                        );
                        println!(
                            "tree sha256: {}",
                            r.tree_sha256.as_deref().unwrap_or("(not computed)")
                        );
                        println!(
                            "would take in: {} files, {} directories, {} bytes",
                            r.files, r.dirs, r.bytes
                        );
                        println!("destination: {}", r.destination.display());
                        if let Some(note) = r.note {
                            println!("note: {note}");
                        }
                        println!("validation: no refusals");
                        Ok(ExitCode::SUCCESS)
                    }
                    Err(e) => refused(e),
                };
            }
            match saves_intake::intake(&req) {
                Ok(r) => {
                    println!("intake mode: {}", r.intake_mode);
                    println!(
                        "archive sha256: {}",
                        r.archive_sha256.as_deref().unwrap_or("(none)")
                    );
                    println!("tree sha256: {}", r.tree_sha256);
                    println!(
                        "taken in: {} files, {} directories, {} bytes",
                        r.files, r.dirs, r.bytes
                    );
                    println!("destination: {}", r.destination.display());
                    print!("{}", render_stats(&r.scan));
                    println!("quarantine records: {}", r.quarantined);
                    println!("provenance.toml written; fill in the fields you know");
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => refused(e),
            }
        }
        SavesCommand::Load(a) => crate::saves_load::run(a, cfg),
        SavesCommand::Cotoroid(a) => crate::cotoroid_saves::run_cli(a, cfg),
        SavesCommand::Query(a) => {
            let terms = parse_query(&a.terms)?;
            let path = a.index.clone().unwrap_or(index_path);
            let index: SaveIndex = read_index(&path)?;
            let hits = query(&index, &terms);
            if a.json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
            } else {
                for e in &hits {
                    println!(
                        "{}\t{}\t{}\t{}",
                        e.id,
                        e.classification.class,
                        e.module.as_deref().unwrap_or("-"),
                        e.path
                    );
                }
                eprintln!("{} match(es)", hits.len());
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
