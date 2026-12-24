// SPDX-License-Identifier: GPL-3.0-or-later

//! `report open <zip> [--to <name>]`: triage of an in-game report (ADR-0069).
//!
//! The zip is untrusted input. It may hold `report.txt` and at most one `*.cotsav`, both as
//! plain top-level names; anything else is refused. The details block of `report.txt` is
//! printed, and the save (when there is one) is installed as a named Cotoroid save in the
//! folder of the save's own game, then inspected as `saves cotoroid inspect --actions` would.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_resources::ResolvedConfig;
use cotoroid_save::native::{EXTENSION, NativeSave};

use crate::cotoroid_saves::{destination, print_actions, render_inspect};

/// The largest `report.txt` read.
pub const MAX_REPORT_BYTES: u64 = 4 * 1024 * 1024;
/// The largest save read.
pub const MAX_SAVE_BYTES: u64 = 256 * 1024 * 1024;
/// The most entries a report zip may hold.
const MAX_ENTRIES: usize = 8;

/// Arguments of `report`.
#[derive(Debug, Args)]
pub struct ReportArgs {
    #[command(subcommand)]
    command: ReportCommand,
}

#[derive(Debug, Subcommand)]
enum ReportCommand {
    /// Print a report zip's details and install its save as a named Cotoroid save.
    Open {
        /// The `cotoroid-report-<id>.zip` the game wrote.
        zip: PathBuf,
        /// The save's name (default `report-<id>`); a bare name, no folders.
        #[arg(long, value_name = "NAME")]
        to: Option<String>,
    },
}

/// What a report zip holds, after the checks.
#[derive(Debug)]
pub struct Opened {
    /// `report.txt`.
    pub text: String,
    /// The save's file name and bytes, when there is one.
    pub save: Option<(String, Vec<u8>)>,
}

/// Reads the zip: `report.txt` and at most one `*.cotsav`, nothing else.
///
/// # Errors
///
/// Not a zip, an entry that is not one of the two (or is named like a path), a second save, a
/// missing `report.txt`, or an entry over its size cap.
pub fn read_zip(path: &Path) -> anyhow::Result<Opened> {
    let file =
        std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| anyhow::anyhow!("{} is not a zip: {e}", path.display()))?;
    if archive.len() > MAX_ENTRIES {
        bail!("the report holds {} entries; refused", archive.len());
    }
    let mut text: Option<String> = None;
    let mut save: Option<(String, Vec<u8>)> = None;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| anyhow::anyhow!("entry {index} cannot be read: {e}"))?;
        if entry.encrypted() || entry.is_dir() {
            bail!("entry {index} is encrypted or a folder; refused");
        }
        let name = entry
            .name()
            .map_err(|_| anyhow::anyhow!("entry {index} has a name that is not text; refused"))?
            .into_owned();
        if !plain_name(&name) {
            bail!(
                "entry `{}` is not a plain file name; refused",
                name.escape_debug()
            );
        }
        let (cap, is_save) = if name == "report.txt" {
            (MAX_REPORT_BYTES, false)
        } else if name.len() > EXTENSION.len() + 1 && name.ends_with(&format!(".{EXTENSION}")) {
            (MAX_SAVE_BYTES, true)
        } else {
            bail!("entry `{name}` is neither report.txt nor a .{EXTENSION} save; refused");
        };
        if entry.size() > cap {
            bail!("entry `{name}` is over {cap} bytes; refused");
        }
        let mut bytes = Vec::new();
        entry
            .take(cap + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("cannot read entry `{name}`"))?;
        if bytes.len() as u64 > cap {
            bail!("entry `{name}` is over {cap} bytes; refused");
        }
        if is_save {
            if save.is_some() {
                bail!("the report holds more than one save; refused");
            }
            save = Some((name, bytes));
        } else {
            if text.is_some() {
                bail!("the report holds report.txt twice; refused");
            }
            text = Some(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    let text = text.context("the report has no report.txt")?;
    Ok(Opened { text, save })
}

/// A top-level file name with nothing path-like in it.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The details block of `report.txt`: from the `Report:` line to the first blank line after it.
#[must_use]
pub fn details_block(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if !inside {
            if line.starts_with("Report:") {
                inside = true;
            } else {
                continue;
            }
        } else if line.trim().is_empty() {
            break;
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The report's id: the `Report:` line's value, else the save's file stem. Letters, digits,
/// `-` and `_` only (it becomes part of a file name).
fn report_id(details: &str, save_name: Option<&str>) -> Option<String> {
    let from_line = details
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("Report:"))
        .map(|v| v.trim().to_owned());
    let from_save =
        save_name.and_then(|n| n.strip_suffix(&format!(".{EXTENSION}")).map(str::to_owned));
    [from_line, from_save]
        .into_iter()
        .flatten()
        .find(|id| valid_name(id))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !name.starts_with('.')
}

/// `report ...`.
///
/// # Errors
///
/// The zip or the save is refused, the name is taken, or the write fails.
pub fn run(args: &ReportArgs, cfg: &ResolvedConfig) -> anyhow::Result<ExitCode> {
    match &args.command {
        ReportCommand::Open { zip, to } => open(zip, to.as_deref(), cfg),
    }
}

fn open(zip: &Path, to: Option<&str>, cfg: &ResolvedConfig) -> anyhow::Result<ExitCode> {
    let opened = read_zip(zip)?;
    let details = details_block(&opened.text);
    if details.is_empty() {
        println!("(report.txt has no details block)");
    } else {
        print!("{details}");
    }
    let Some((save_name, bytes)) = opened.save else {
        println!("no save in this report");
        return Ok(ExitCode::SUCCESS);
    };
    let save = NativeSave::parse(&bytes)
        .map_err(|e| anyhow::anyhow!("the report's save is refused ({}): {e}", e.code()))?;
    let name = match to {
        Some(n) if valid_name(n) => n.to_owned(),
        Some(n) => bail!("`{n}` is not a plain save name (letters, digits, `-`, `_`, `.`)"),
        None => {
            let id = report_id(&details, Some(&save_name))
                .context("the report has no usable id; pass --to <name>")?;
            format!("report-{id}")
        }
    };
    let game = save.header.game;
    if !cfg.game_enabled(game) {
        bail!(
            "the save is of {} and that game is not enabled (`[k2] enabled = true`)",
            game.as_str()
        );
    }
    // The folder of the save's own game, through the same resolver as `--save-at`.
    let mut for_game = cfg.clone();
    for_game.cotoroid_saves = cfg.game_paths(game).cotoroid_saves.clone();
    let path = destination(&for_game, &name)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => bail!(
            "a save named `{name}` already exists ({}); pass --to <other name>",
            path.display()
        ),
        Err(e) => return Err(e).with_context(|| format!("cannot write {}", path.display())),
    };
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("cannot write {}", path.display()))?;
    drop(file);
    println!("installed: {} ({} bytes)", path.display(), bytes.len());
    print!("{}", render_inspect(&path, &save));
    print_actions(&save);
    let game_flag = if save.header.game == cotoroid_resources::GameId::K2 {
        "--game k2 "
    } else {
        ""
    };
    println!(
        "resume: cotoroid-cli {game_flag}module run --from-cotoroid-save {name} --ticks {}",
        save.header.tick
    );
    Ok(ExitCode::SUCCESS)
}
