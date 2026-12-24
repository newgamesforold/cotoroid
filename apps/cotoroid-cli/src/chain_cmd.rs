// SPDX-License-Identifier: GPL-3.0-or-later

//! `cotoroid-cli chain`: the canonical chain cut into segments.
//!
//! The chain's directory (kept outside the repository) holds:
//!
//! ```text
//! segments.txt          profile k1-patched
//!                       start end_m01aa
//!                       common --minigame=win
//!                       segment NAME FIRST LAST [BUDGET]    stretches FIRST..=LAST, in order
//! w/wNN-*.txt           the words, one "--option value" per line; '#' starts a comment line
//! w/lib/NAME.txt        lines `%use NAME` brings in
//! replies.txt           DIALOGUE NODE IDX [@VISIT], or DIALOGUE skip; `%segment NAME` starts a
//!                       segment's rules
//! ```
//!
//! A segment's last word is `--seam after:...:NAME`. It saves the world as `seam-NAME` and writes
//! a record beside it (`seam-NAME.cotsav.seam`) that says what made it: the digest of every word
//! and rule of this segment and of those before it, the binary, the save's own hash and the state
//! of the party. A segment starts from the record of the segment before it. **Any difference
//! refuses the run** and says what differs: nothing runs from a start that no longer follows from
//! the words before it. `chain status` shows the same check for every segment without running.
//!
//! The run from a new game with every word (`chain run` with no `--segment`) is the merge check.
//! It writes the same records; where it and a segment run had the same words and the same binary,
//! a different world is a failure of the run.
//!
//! Nothing here simulates: a chain run builds a `module run` and runs it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use cotoroid_save::native::NativeSave;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `chain`.
#[derive(Debug, Args)]
pub struct ChainArgs {
    #[command(subcommand)]
    kind: ChainKind,
}

#[derive(Debug, Subcommand)]
enum ChainKind {
    /// Run the chain, or a run of its segments, and check what comes out at each seam.
    Run(RunChain),
    /// Show, for each segment, whether its seam still follows from the words before it.
    Status(StatusChain),
}

/// `chain run`.
#[derive(Debug, Args)]
struct RunChain {
    /// The chain's directory.
    #[arg(long)]
    dir: PathBuf,
    /// Start at this segment, from the seam of the one before it. Without it: a new game.
    #[arg(long)]
    segment: Option<String>,
    /// The last segment to run. Default: `--segment` alone, or the whole chain without it.
    #[arg(long)]
    through: Option<String>,
    /// Inside the segment: start from this save word's save (its words before it are checked).
    #[arg(long = "from-save")]
    from_save: Option<String>,
    /// Put this before the name of every save, for a scratch copy of the chain.
    #[arg(long = "save-prefix", default_value = "")]
    save_prefix: String,
    /// Fire the seams and saves but write nothing.
    #[arg(long = "dry-saves")]
    dry_saves: bool,
    /// Run from a start that fails the check, on purpose. The refusal is printed as a warning,
    /// and every seam this run writes is marked as made from a stale start.
    #[arg(long = "accept-stale")]
    accept_stale: bool,
    /// The most ticks to run; default the segments' budgets. Reaching it without the last seam
    /// fails the run.
    #[arg(long)]
    budget: Option<u64>,
    /// A run stopped short on purpose (`module run --partial`).
    #[arg(long)]
    partial: bool,
    /// End the run this long after the first failed word.
    #[arg(long = "fail-fast", default_value_t = 300)]
    fail_fast: u64,
    /// End the run when the sequence has not moved for this long.
    #[arg(long, default_value_t = 60_000)]
    stall: u64,
    /// Compute a snapshot hash per tick for the `chain=` of the resume checks (doubles the time).
    #[arg(long = "tick-hashes")]
    tick_hashes: bool,
    /// Flags for `module run` itself (traces, `--events-out`, ...), after `--`.
    #[arg(last = true)]
    extra: Vec<String>,
}

/// `chain status`.
#[derive(Debug, Args)]
struct StatusChain {
    /// The chain's directory.
    #[arg(long)]
    dir: PathBuf,
    /// As in `chain run`.
    #[arg(long = "save-prefix", default_value = "")]
    save_prefix: String,
}

/// One word line as written and as it goes to `module run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The flag.
    pub opt: String,
    /// The value as written (macros not expanded).
    pub raw: String,
    /// The value with the macros expanded.
    pub val: String,
}

impl Line {
    /// A save word: it does not change the play, so it is not part of a digest.
    fn is_save(&self) -> bool {
        self.opt == "--save-at"
    }

    fn is_seam(&self) -> bool {
        self.opt == "--seam"
    }

    /// The name a mark carries (after the last `:`).
    fn mark_name(&self) -> Option<&str> {
        (self.is_save() || self.is_seam())
            .then(|| self.val.rsplit(':').next())
            .flatten()
    }

    /// A standing word carries over into later segments.
    fn stands(&self) -> bool {
        self.raw.contains("@every")
    }
}

/// One segment.
#[derive(Debug, Clone)]
pub struct Segment {
    /// Its name, and its seam's.
    pub name: String,
    /// The first and last stretch.
    pub stretches: (u32, u32),
    /// The most ticks it takes.
    pub budget: u64,
    /// Its words, in the order they are written.
    pub lines: Vec<Line>,
    /// Its reply rules.
    pub rules: Vec<String>,
    /// The digest of everything up to and including this segment.
    pub digest: String,
    /// The hash of the lines of this segment's files that a word's digest reads (level-up files).
    extra_files: BTreeMap<String, String>,
}

/// The chain as its files say.
#[derive(Debug, Clone)]
pub struct Chain {
    /// The profile.
    pub profile: Option<String>,
    /// The module a new game starts in.
    pub start: String,
    /// Arguments of every run.
    pub common: Vec<String>,
    /// In order.
    pub segments: Vec<Segment>,
    /// The digest before the first segment.
    pub base_digest: String,
}

fn sha(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update(b"\n");
    }
    h.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// What a file a word names (a level-up file) contributes to the digest.
fn referenced_file(dir: &Path, raw: &str) -> Option<(String, String)> {
    let at = raw.find("@CL@/")?;
    let rel = raw[at + 5..].split(['@', ':']).next()?;
    let text = std::fs::read_to_string(dir.join(rel)).unwrap_or_default();
    Some((rel.to_owned(), sha(&[&text])))
}

fn expand_line(n: u32, ln: u32, dir: &str, opt: &str, raw: &str) -> Line {
    let seq = format!("@o={}", u64::from(n) * 1_000_000_000 + u64::from(ln) * 100);
    let val = raw
        .replace("@CL@", dir)
        .replace("@@", &seq)
        .replace("@F:", "@fight=30,heal=50:")
        .replace("@G:", "@fight=30,heal=50,go=1:")
        .replace("@P", ":role=leader:patch=60");
    Line {
        opt: opt.to_owned(),
        raw: raw.to_owned(),
        val,
    }
}

fn read_lines(path: &Path) -> anyhow::Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

/// The words of stretch `n` from its file's text.
fn stretch_lines(dir: &Path, n: u32, text: &str) -> anyhow::Result<Vec<Line>> {
    let shown = dir.to_string_lossy().replace('\\', "/");
    let mut out = Vec::new();
    let mut ln = 0_u32;
    let mut push = |line: &str, out: &mut Vec<Line>| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return;
        }
        let (opt, raw) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        ln += 1;
        out.push(expand_line(n, ln, &shown, opt, raw.trim()));
    };
    for line in text.lines() {
        if let Some(name) = line.trim().strip_prefix("%use ") {
            let lib = read_lines(
                &dir.join("w")
                    .join("lib")
                    .join(format!("{}.txt", name.trim())),
            )?;
            for l in lib.lines() {
                push(l, &mut out);
            }
        } else {
            push(line, &mut out);
        }
    }
    Ok(out)
}

/// The stretch files of the directory, by number.
fn stretch_files(dir: &Path) -> anyhow::Result<BTreeMap<u32, PathBuf>> {
    let w = dir.join("w");
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(&w).with_context(|| format!("cannot read {}", w.display()))? {
        let path = e?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix('w') else {
            continue;
        };
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("txt"))
        {
            continue;
        }
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u32>() {
            out.insert(n, path);
        }
    }
    Ok(out)
}

/// The rules of `replies.txt` by segment name.
fn read_rules(text: &str, names: &[String]) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
    let first = names.first().context("the chain has no segments")?;
    let mut current = first.clone();
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix("%segment ") {
            let name = name.trim();
            if !names.iter().any(|n| n == name) {
                bail!("replies.txt names a segment `{name}` that segments.txt does not have");
            }
            name.clone_into(&mut current);
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let rule = match parts.as_slice() {
            [d, "skip"] => format!("{d}:skip"),
            [d, n, i] => format!("{d}:{n}:{i}"),
            [d, n, i, v] => format!("{d}:{n}:{i}{v}"),
            _ => bail!("replies.txt: `{line}` is not DIALOGUE NODE IDX [@VISIT] or DIALOGUE skip"),
        };
        out.entry(current.clone()).or_default().push(rule);
    }
    Ok(out)
}

/// The digest of a segment up to line `upto` of it (all when `None`). Save words do not count:
/// they do not change the play.
fn segment_digest(before: &str, s: &Segment, upto: Option<usize>) -> String {
    let mut parts: Vec<String> = vec![before.to_owned(), s.name.clone()];
    parts.extend(s.rules.iter().map(|r| format!("rule {r}")));
    let lines = &s.lines[..upto.unwrap_or(s.lines.len()).min(s.lines.len())];
    for l in lines.iter().filter(|l| !l.is_save()) {
        parts.push(format!("{} {}", l.opt, l.raw));
    }
    for (name, hash) in &s.extra_files {
        parts.push(format!("file {name} {hash}"));
    }
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    sha(&refs)
}

impl Chain {
    /// Reads the chain's files.
    ///
    /// # Errors
    ///
    /// A file that is missing or malformed, or a segment that does not end in its seam.
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let mut profile = None;
        let mut start = None;
        let mut common = Vec::new();
        let mut planned: Vec<(String, u32, u32, u64)> = Vec::new();
        for line in read_lines(&dir.join("segments.txt"))?.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["profile", p] => profile = Some((*p).to_owned()),
                ["start", m] => start = Some((*m).to_owned()),
                ["common", rest @ ..] => common.extend(rest.iter().map(|s| (*s).to_owned())),
                ["segment", name, a, b] => {
                    planned.push(((*name).to_owned(), a.parse()?, b.parse()?, 400_000));
                }
                ["segment", name, a, b, budget] => {
                    planned.push(((*name).to_owned(), a.parse()?, b.parse()?, budget.parse()?));
                }
                _ => bail!("segments.txt: cannot read `{line}`"),
            }
        }
        let start = start.context("segments.txt has no `start MODULE`")?;
        if planned.is_empty() {
            bail!("segments.txt has no segments");
        }
        let names: Vec<String> = planned.iter().map(|p| p.0.clone()).collect();
        let replies = dir.join("replies.txt");
        let rules = if replies.is_file() {
            read_rules(&read_lines(&replies)?, &names)?
        } else {
            BTreeMap::new()
        };
        let files = stretch_files(dir)?;
        let base_digest = sha(&[
            "cotoroid-chain-1",
            &start,
            &common.join(" "),
            profile.as_deref().unwrap_or(""),
        ]);
        let mut segments: Vec<Segment> = Vec::new();
        let mut before = base_digest.clone();
        for (name, a, b, budget) in planned {
            let mut lines = Vec::new();
            for (n, path) in files.range(a..=b) {
                lines.extend(stretch_lines(dir, *n, &read_lines(path)?)?);
            }
            let mut extra_files = BTreeMap::new();
            for l in &lines {
                if let Some((k, v)) = referenced_file(dir, &l.raw) {
                    extra_files.insert(k, v);
                }
            }
            let mut s = Segment {
                rules: rules.get(&name).cloned().unwrap_or_default(),
                name,
                stretches: (a, b),
                budget,
                lines,
                digest: String::new(),
                extra_files,
            };
            let seams: Vec<&Line> = s.lines.iter().filter(|l| l.is_seam()).collect();
            match seams.as_slice() {
                [only] if only.mark_name() == Some(s.name.as_str()) => {}
                _ => bail!(
                    "segment `{}` must hold exactly one word `--seam after:...:{}`, as the last of its sequence",
                    s.name,
                    s.name
                ),
            }
            s.digest = segment_digest(&before, &s, None);
            before.clone_from(&s.digest);
            segments.push(s);
        }
        Ok(Self {
            profile,
            start,
            common,
            segments,
            base_digest,
        })
    }

    fn index(&self, name: &str) -> anyhow::Result<usize> {
        self.segments
            .iter()
            .position(|s| s.name == name)
            .with_context(|| {
                format!(
                    "the chain has no segment `{name}`; it has {}",
                    self.segments
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }

    /// The digest everything before segment `i` comes to.
    fn digest_before(&self, i: usize) -> &str {
        if i == 0 {
            &self.base_digest
        } else {
            &self.segments[i - 1].digest
        }
    }
}

/// The name of a segment's seam save.
#[must_use]
pub fn seam_save_name(prefix: &str, segment: &str) -> String {
    format!("{prefix}seam-{segment}")
}

/// What is written beside a seam's or save word's save: where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeamRecord {
    /// The format.
    pub version: u32,
    /// The save's bare name.
    pub name: String,
    /// The tick the world was saved after.
    pub tick: u64,
    /// The module.
    pub module: String,
    /// The hash of the snapshot.
    pub snapshot_hash: String,
    /// The hash of the world and the driver: this is what must come out the same.
    pub state_sha256: String,
    /// The hash of the save's payload: the state and the list of content to read again.
    pub payload_sha256: String,
    /// The hash of the save file.
    pub file_sha256: String,
    /// The digest of the words and rules that made it.
    pub digest: String,
    /// The binary that made it.
    pub build: String,
    /// Made by a run that accepted a stale start.
    pub tainted: bool,
    /// The party when saved (`--state-report`): for the report of what moved.
    pub state: Vec<String>,
}

/// What the run hands the save code for its marks.
#[derive(Debug, Clone, Default)]
pub struct MarkRecords {
    /// The digest of each mark by name.
    pub digests: BTreeMap<String, String>,
    /// The binary.
    pub build: String,
    /// `--accept-stale`.
    pub tainted: bool,
}

/// The path of the record of a save.
#[must_use]
pub fn record_path(save: &Path) -> PathBuf {
    let mut s = save.as_os_str().to_owned();
    s.push(".seam");
    PathBuf::from(s)
}

/// The record beside a save, if any.
///
/// # Errors
///
/// A record that cannot be read.
pub fn read_record(save: &Path) -> anyhow::Result<Option<SeamRecord>> {
    let path = record_path(save);
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    Ok(Some(serde_json::from_str(&text).with_context(|| {
        format!("{} is not a seam record", path.display())
    })?))
}

/// Writes a record beside its save.
///
/// # Errors
///
/// The file cannot be written.
pub fn write_record(save: &Path, record: &SeamRecord) -> anyhow::Result<()> {
    let path = record_path(save);
    let text = serde_json::to_string_pretty(record).context("cannot encode a seam record")?;
    std::fs::write(&path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// The binary that is running.
///
/// # Errors
///
/// The executable cannot be read.
pub fn build_id() -> anyhow::Result<String> {
    let exe = std::env::current_exe().context("cannot find the running binary")?;
    let bytes = std::fs::read(&exe).with_context(|| format!("cannot read {}", exe.display()))?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Ok(h.finalize().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    }))
}

/// Why a start cannot be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stale {
    /// No save or no record.
    Missing(String),
    /// The words before it are not the ones that made it.
    Words {
        /// The digest in the record.
        made_with: String,
        /// The digest of the words as they are now.
        now: String,
    },
    /// Another binary made it.
    Build {
        /// The binary in the record.
        made_with: String,
        /// This binary.
        now: String,
    },
    /// The save file is not the one the record describes.
    SaveChanged,
    /// It was itself made from a stale start.
    Tainted,
}

impl Stale {
    /// The sentence for the refusal.
    #[must_use]
    pub fn text(&self) -> String {
        let short = |h: &str| h.chars().take(12).collect::<String>();
        match self {
            Self::Missing(what) => format!("{what} is missing"),
            Self::Words { made_with, now } => format!(
                "the words before it changed (it was made with {}, they now come to {})",
                short(made_with),
                short(now)
            ),
            Self::Build { made_with, now } => format!(
                "another binary made it (it was {}, this one is {})",
                short(made_with),
                short(now)
            ),
            Self::SaveChanged => "the save file is not the one its record describes".to_owned(),
            Self::Tainted => "it was made by a run from a stale start (--accept-stale)".to_owned(),
        }
    }
}

/// Checks a record against the words and binary as they are now and the save's hash.
#[must_use]
pub fn check_record(
    record: &SeamRecord,
    digest: &str,
    build: &str,
    file_sha256: &str,
) -> Option<Stale> {
    if record.file_sha256 != file_sha256 {
        return Some(Stale::SaveChanged);
    }
    if record.tainted {
        return Some(Stale::Tainted);
    }
    if record.digest != digest {
        return Some(Stale::Words {
            made_with: record.digest.clone(),
            now: digest.to_owned(),
        });
    }
    if record.build != build {
        return Some(Stale::Build {
            made_with: record.build.clone(),
            now: build.to_owned(),
        });
    }
    None
}

/// Checks the save called `name` and its record.
fn check_save(
    saves: &Path,
    name: &str,
    digest: &str,
    build: &str,
) -> anyhow::Result<(Option<SeamRecord>, Option<Stale>)> {
    let path = saves.join(format!("{name}.{}", cotoroid_save::native::EXTENSION));
    if !path.is_file() {
        return Ok((None, Some(Stale::Missing(format!("the save `{name}`")))));
    }
    let Some(record) = read_record(&path)? else {
        return Ok((
            None,
            Some(Stale::Missing(format!(
                "the record of the save `{name}` (it was not made by `chain run`)"
            ))),
        ));
    };
    let save = NativeSave::read(&path)
        .map_err(|e| anyhow::anyhow!("{}: refused ({}): {e}", path.display(), e.code()))?;
    let stale = check_record(&record, digest, build, &save.file_sha256);
    Ok((Some(record), stale))
}

/// The arguments of a `module run` over the given segments.
fn words_of(chain: &Chain, first: usize, last: usize, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let word = |l: &Line, out: &mut Vec<String>| {
        out.push(l.opt.clone());
        let val = match l.mark_name() {
            Some(n) if l.is_seam() => {
                let cut = l.val.len() - n.len();
                format!("{}{}", &l.val[..cut], seam_save_name(prefix, n))
            }
            Some(n) => {
                let cut = l.val.len() - n.len();
                format!("{}{prefix}{n}", &l.val[..cut])
            }
            None => l.val.clone(),
        };
        if !val.is_empty() {
            out.push(val);
        }
    };
    for s in &chain.segments[..first] {
        for l in s.lines.iter().filter(|l| l.stands()) {
            word(l, &mut out);
        }
    }
    for s in &chain.segments[first..=last] {
        for l in &s.lines {
            word(l, &mut out);
        }
    }
    out
}

/// The digests of the marks of the segments, by the name the save gets.
fn mark_digests(
    chain: &Chain,
    first: usize,
    last: usize,
    prefix: &str,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (i, s) in chain.segments.iter().enumerate().take(last + 1).skip(first) {
        for (k, l) in s.lines.iter().enumerate() {
            match l.mark_name() {
                Some(_) if l.is_seam() => {
                    out.insert(seam_save_name(prefix, &s.name), s.digest.clone());
                }
                Some(n) => {
                    out.insert(
                        format!("{prefix}{n}"),
                        segment_digest(chain.digest_before(i), s, Some(k)),
                    );
                }
                None => {}
            }
        }
    }
    out
}

/// The module run's own parser.
#[derive(Debug, Parser)]
#[command(no_binary_name = true)]
struct Inner {
    #[command(flatten)]
    module: crate::module_cmd::ModuleArgs,
}

fn describe(record: &SeamRecord) -> String {
    format!(
        "tick {} module {} state {}",
        record.tick,
        record.module,
        record.state_sha256.chars().take(12).collect::<String>()
    )
}

fn state_diff(old: &SeamRecord, new: &SeamRecord) -> Vec<String> {
    let mut out = Vec::new();
    for l in &old.state {
        if !new.state.contains(l) {
            out.push(format!("    was {l}"));
        }
    }
    for l in &new.state {
        if !old.state.contains(l) {
            out.push(format!("    now {l}"));
        }
    }
    out
}

/// `chain ...`.
///
/// # Errors
///
/// The chain's files, or a start that fails the check and was not accepted.
pub fn run(args: &ChainArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match &args.kind {
        ChainKind::Run(r) => run_chain(r, config_args),
        ChainKind::Status(s) => status(s, config_args),
    }
}

fn config_for(chain: &Chain, config_args: &ConfigArgs) -> ConfigArgs {
    let mut c = config_args.clone();
    if c.profile.is_none() {
        c.profile.clone_from(&chain.profile);
    }
    c
}

fn status(s: &StatusChain, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let chain = Chain::load(&s.dir)?;
    let config = config_for(&chain, config_args);
    let saves = load_from_cwd(&config)?.config.cotoroid_saves;
    let build = build_id()?;
    let mut bad = 0;
    for seg in &chain.segments {
        let name = seam_save_name(&s.save_prefix, &seg.name);
        let (record, stale) = check_save(&saves, &name, &seg.digest, &build)?;
        let words = seg.lines.iter().filter(|l| !l.is_save()).count();
        let at = record.as_ref().map_or_else(|| "-".to_owned(), describe);
        match stale {
            None => println!(
                "fresh  {:<16} stretches {}..{} words {words:<4} rules {:<3} {at}",
                seg.name,
                seg.stretches.0,
                seg.stretches.1,
                seg.rules.len()
            ),
            Some(why) => {
                bad += 1;
                println!(
                    "STALE  {:<16} stretches {}..{} words {words:<4} rules {:<3} {at}: {}",
                    seg.name,
                    seg.stretches.0,
                    seg.stretches.1,
                    seg.rules.len(),
                    why.text()
                );
            }
        }
    }
    println!(
        "chain status: {} segments, {bad} stale",
        chain.segments.len()
    );
    Ok(if bad == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Which segment a run starts from and what it starts with.
struct Start {
    /// `--from-cotoroid-save NAME`, or a new game.
    save: Option<String>,
    /// The tick it starts after.
    tick: u64,
}

fn check_start(
    r: &RunChain,
    chain: &Chain,
    first: usize,
    saves: &Path,
    build: &str,
) -> anyhow::Result<(Start, bool)> {
    let (name, digest) = if let Some(from) = &r.from_save {
        let seg = &chain.segments[first];
        let at = seg
            .lines
            .iter()
            .position(|l| l.is_save() && l.mark_name() == Some(from.as_str()))
            .with_context(|| {
                format!(
                    "segment `{}` has no save word that makes `{from}`",
                    seg.name
                )
            })?;
        (
            format!("{}{from}", r.save_prefix),
            segment_digest(chain.digest_before(first), seg, Some(at)),
        )
    } else if first == 0 {
        return Ok((
            Start {
                save: None,
                tick: 0,
            },
            false,
        ));
    } else {
        (
            seam_save_name(&r.save_prefix, &chain.segments[first - 1].name),
            chain.segments[first - 1].digest.clone(),
        )
    };
    let (record, stale) = check_save(saves, &name, &digest, build)?;
    if let Some(why) = stale {
        let text = format!(
            "the start `{name}` of segment `{}` is stale: {}",
            chain.segments[first].name,
            why.text()
        );
        if !r.accept_stale {
            bail!(
                "{text}. Run the segments before it again (`chain status` shows which), or pass --accept-stale to run from it anyway; the seams of such a run are marked stale"
            );
        }
        println!("WARNING: {text}. Running from it because of --accept-stale.");
        let Some(record) = record else {
            bail!("{text}: there is nothing to run from");
        };
        return Ok((
            Start {
                save: Some(name),
                tick: record.tick,
            },
            true,
        ));
    }
    let record = record.context("a fresh start has a record")?;
    println!("start: {name} checked ({})", describe(&record));
    Ok((
        Start {
            save: Some(name),
            tick: record.tick,
        },
        false,
    ))
}

fn run_chain(r: &RunChain, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let chain = Chain::load(&r.dir)?;
    let config = config_for(&chain, config_args);
    let saves = load_from_cwd(&config)?.config.cotoroid_saves;
    let build = build_id()?;
    let first = r.segment.as_deref().map_or(Ok(0), |s| chain.index(s))?;
    if r.from_save.is_some() && r.segment.is_none() {
        bail!("--from-save needs --segment");
    }
    let last = match (&r.through, &r.segment) {
        (Some(t), _) => chain.index(t)?,
        (None, Some(_)) => first,
        (None, None) => chain.segments.len() - 1,
    };
    if last < first {
        bail!("--through comes before --segment");
    }
    let (start, tainted) = check_start(r, &chain, first, &saves, &build)?;
    let budget = r.budget.unwrap_or_else(|| {
        chain.segments[first..=last]
            .iter()
            .map(|s| s.budget)
            .sum::<u64>()
    });
    let digests = mark_digests(&chain, first, last, &r.save_prefix);
    let path_of = |name: &str| saves.join(format!("{name}.{}", cotoroid_save::native::EXTENSION));
    let mut before: BTreeMap<String, SeamRecord> = BTreeMap::new();
    for name in digests.keys() {
        if let Some(old) = read_record(&path_of(name))? {
            before.insert(name.clone(), old);
        }
    }

    let mut argv: Vec<String> = vec!["run".to_owned()];
    match &start.save {
        Some(name) => {
            argv.extend(["--from-cotoroid-save".to_owned(), name.clone()]);
            argv.push("--segment-resume".to_owned());
        }
        None => argv.push(chain.start.clone()),
    }
    argv.extend(["--ticks".to_owned(), (start.tick + budget).to_string()]);
    argv.extend(chain.common.iter().cloned());
    for (i, s) in chain.segments.iter().enumerate().take(last + 1) {
        for rule in &s.rules {
            argv.extend(["--choose".to_owned(), rule.clone()]);
            if i < first {
                argv.extend(["--rule-elsewhere".to_owned(), rule.clone()]);
            }
        }
    }
    argv.extend(words_of(&chain, first, last, &r.save_prefix));
    argv.extend([
        "--end-seam".to_owned(),
        seam_save_name(&r.save_prefix, &chain.segments[last].name),
    ]);
    argv.extend(["--fail-fast".to_owned(), r.fail_fast.to_string()]);
    argv.extend(["--stall".to_owned(), r.stall.to_string()]);
    if !r.dry_saves {
        for (k, v) in &digests {
            argv.extend(["--mark-digest".to_owned(), format!("{k}={v}")]);
        }
        argv.extend(["--mark-build".to_owned(), build.clone()]);
    } else {
        argv.push("--dry-saves".to_owned());
    }
    if tainted {
        argv.push("--mark-tainted".to_owned());
    }
    if r.partial {
        argv.push("--partial".to_owned());
    }
    if r.tick_hashes {
        argv.push("--tick-hashes".to_owned());
    }
    argv.extend(r.extra.iter().cloned());
    let inner = Inner::try_parse_from(&argv).map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "chain run: segments {} to {} from {} ({} words)",
        chain.segments[first].name,
        chain.segments[last].name,
        start.save.as_deref().unwrap_or("a new game"),
        chain.segments[first..=last]
            .iter()
            .map(|s| s.lines.len())
            .sum::<usize>()
    );
    let mut exit = crate::module_cmd::run(&inner.module, &config)?;
    if r.dry_saves {
        return Ok(exit);
    }

    // What came out at the seams.
    let mut all_ok = exit == ExitCode::SUCCESS;
    let mut moved_any = false;
    for s in &chain.segments[first..=last] {
        let name = seam_save_name(&r.save_prefix, &s.name);
        let Some(new) = read_record(&path_of(&name))? else {
            continue;
        };
        if new.digest != s.digest {
            println!(
                "seam {}: not reached by this run (its record is from an earlier run)",
                s.name
            );
            continue;
        }
        match before.get(&name) {
            // The whole payload, content list included: a straight run and a resumed one hold
            // the same save (ADR-0027 amendment 12).
            Some(old) if old.payload_sha256 == new.payload_sha256 => {
                println!("seam {}: {} unchanged", s.name, describe(&new));
            }
            Some(old) => {
                moved_any = true;
                let same_inputs = old.digest == new.digest && old.build == new.build;
                if same_inputs && !old.tainted && !new.tainted {
                    all_ok = false;
                    println!(
                        "SEAM MISMATCH {}: the same words and the same binary gave another world: {} before, {} now",
                        s.name,
                        describe(old),
                        describe(&new)
                    );
                } else {
                    let shift = i128::from(new.tick) - i128::from(old.tick);
                    println!(
                        "seam {}: moved, tick {shift:+}, {} (was {})",
                        s.name,
                        describe(&new),
                        describe(old)
                    );
                }
                for l in state_diff(old, &new) {
                    println!("{l}");
                }
            }
            None => println!("seam {}: {} (first record)", s.name, describe(&new)),
        }
    }
    if moved_any {
        let later: Vec<&str> = chain.segments[last + 1..]
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        if !later.is_empty() {
            println!(
                "stale now, to run again in order: {}. Their words may need no change.",
                later.join(", ")
            );
        }
    }
    if !all_ok {
        exit = ExitCode::FAILURE;
    }
    // The list of saves of a whole run, by tick, for the tools that walk it.
    if first == 0
        && last == chain.segments.len() - 1
        && r.save_prefix.is_empty()
        && exit == ExitCode::SUCCESS
        && !r.partial
    {
        let mut list: Vec<(u64, String)> = Vec::new();
        for s in &chain.segments {
            for l in s.lines.iter().filter(|l| l.is_save()) {
                let Some(n) = l.mark_name() else { continue };
                if let Some(rec) = read_record(&path_of(n))? {
                    list.push((rec.tick, n.to_owned()));
                }
            }
        }
        list.sort();
        let text: String = list.iter().fold(String::new(), |mut t, (tick, n)| {
            let _ = writeln!(t, "{tick} {n}");
            t
        });
        std::fs::write(r.dir.join("saves.txt"), text).context("cannot write saves.txt")?;
    }
    Ok(exit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_chain(dir: &Path, w2: &str) {
        std::fs::create_dir_all(dir.join("w").join("lib")).unwrap();
        std::fs::create_dir_all(dir.join("lvl")).unwrap();
        std::fs::write(
            dir.join("segments.txt"),
            "profile k1-patched\nstart syn_mod\ncommon --minigame=win\nsegment one 1 1\nsegment two 2 3 5000\n",
        )
        .unwrap();
        std::fs::write(dir.join("lvl").join("a.json"), "{}").unwrap();
        std::fs::write(
            dir.join("w").join("w01-a.txt"),
            "--level-up after:level-pending@@@every:@CL@/lvl/a.json\n--move after:prev+1@@:1,1\n\n# a note\n%use t\n--save-at after:prev+5@@:keep-one\n--seam after:prev@@:one\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("w").join("lib").join("t.txt"),
            "--move after:prev+2@@:2,2\n",
        )
        .unwrap();
        std::fs::write(dir.join("w").join("w02-b.txt"), w2).unwrap();
        std::fs::write(dir.join("w").join("w03-c.txt"), "--seam after:prev@@:two\n").unwrap();
        std::fs::write(
            dir.join("replies.txt"),
            "d_a 1 2\n%segment two\nd_b 3 4 @2\nd_c skip\n",
        )
        .unwrap();
    }

    #[test]
    fn a_chain_reads_its_segments_macros_and_rules() {
        let t = tempfile::tempdir().unwrap();
        write_chain(t.path(), "--move after:prev@F:3,3\n");
        let c = Chain::load(t.path()).unwrap();
        assert_eq!(c.start, "syn_mod");
        assert_eq!(c.profile.as_deref(), Some("k1-patched"));
        assert_eq!(c.segments.len(), 2);
        assert_eq!(c.segments[0].budget, 400_000);
        assert_eq!(c.segments[1].budget, 5000);
        assert_eq!(c.segments[0].rules, vec!["d_a:1:2"]);
        assert_eq!(c.segments[1].rules, vec!["d_b:3:4@2", "d_c:skip"]);
        // One line number per word (a comment and a blank take none), and `%use` takes its place.
        let l = &c.segments[0].lines;
        assert_eq!(l[1].val, "after:prev+1@o=1000000200:1,1");
        assert_eq!(l[2].val, "after:prev+2@o=1000000300:2,2");
        assert!(l[0].val.ends_with("/lvl/a.json"), "{}", l[0].val);
        assert_eq!(
            c.segments[1].lines[0].val,
            "after:prev@fight=30,heal=50:3,3"
        );
    }

    #[test]
    fn a_change_moves_the_digest_of_that_segment_and_every_later_one_only() {
        let t = tempfile::tempdir().unwrap();
        write_chain(t.path(), "--move after:prev+1:3,3\n");
        let a = Chain::load(t.path()).unwrap();
        write_chain(t.path(), "--move after:prev+2:3,3\n");
        let b = Chain::load(t.path()).unwrap();
        assert_eq!(a.segments[0].digest, b.segments[0].digest);
        assert_ne!(a.segments[1].digest, b.segments[1].digest);
        // An earlier segment's change moves the later digest with no change in its own words.
        let w1 = t.path().join("w").join("w01-a.txt");
        let text = std::fs::read_to_string(&w1).unwrap();
        std::fs::write(&w1, text.replace("+1@@", "+9@@")).unwrap();
        let c = Chain::load(t.path()).unwrap();
        assert_ne!(b.segments[0].digest, c.segments[0].digest);
        assert_ne!(b.segments[1].digest, c.segments[1].digest);
        std::fs::write(&w1, text).unwrap();
        // A level-up file counts; a save word and a comment do not.
        std::fs::write(t.path().join("lvl").join("a.json"), "{\"x\":1}").unwrap();
        let d = Chain::load(t.path()).unwrap();
        assert_ne!(b.segments[0].digest, d.segments[0].digest);
        std::fs::write(t.path().join("lvl").join("a.json"), "{}").unwrap();
        let text = std::fs::read_to_string(&w1).unwrap();
        std::fs::write(
            &w1,
            format!("# another note\n{}", text.replace("keep-one", "keep-two")),
        )
        .unwrap();
        let e = Chain::load(t.path()).unwrap();
        assert_eq!(b.segments[0].digest, e.segments[0].digest);
    }

    #[test]
    fn a_segment_with_no_seam_of_its_name_is_refused() {
        let t = tempfile::tempdir().unwrap();
        write_chain(t.path(), "--move after:prev+1:3,3\n");
        std::fs::write(
            t.path().join("w").join("w03-c.txt"),
            "--seam after:prev@@:other\n",
        )
        .unwrap();
        let e = Chain::load(t.path()).unwrap_err().to_string();
        assert!(e.contains("segment `two`"), "{e}");
        std::fs::write(
            t.path().join("w").join("w03-c.txt"),
            "--move after:prev:3,3\n",
        )
        .unwrap();
        assert!(Chain::load(t.path()).is_err());
    }

    #[test]
    fn a_rule_for_a_segment_the_chain_does_not_have_is_refused() {
        let t = tempfile::tempdir().unwrap();
        write_chain(t.path(), "--move after:prev+1:3,3\n");
        std::fs::write(t.path().join("replies.txt"), "%segment nine\nd 1 1\n").unwrap();
        let e = Chain::load(t.path()).unwrap_err().to_string();
        assert!(e.contains("nine"), "{e}");
    }

    #[test]
    fn a_later_run_carries_the_standing_words_and_names_the_saves() {
        let t = tempfile::tempdir().unwrap();
        write_chain(t.path(), "--move after:prev+1:3,3\n");
        let c = Chain::load(t.path()).unwrap();
        let words = words_of(&c, 1, 1, "x-");
        // The standing word of segment one, then segment two's words; its seam under its save name.
        assert_eq!(words[0], "--level-up");
        assert!(
            words.contains(&"after:prev@o=3000000100:x-seam-two".to_owned()),
            "{words:?}"
        );
        assert!(!words.iter().any(|w| w.contains("keep-one")));
        let whole = words_of(&c, 0, 1, "");
        assert!(whole.iter().any(|w| w.ends_with(":keep-one")), "{whole:?}");
        assert!(whole.iter().any(|w| w.ends_with(":seam-one")), "{whole:?}");
        let marks = mark_digests(&c, 0, 1, "x-");
        assert_eq!(marks.get("x-seam-two"), Some(&c.segments[1].digest));
        assert!(marks.contains_key("x-keep-one"));
    }

    fn record() -> SeamRecord {
        SeamRecord {
            version: 1,
            name: "seam-one".to_owned(),
            tick: 5,
            module: "m".to_owned(),
            snapshot_hash: "s".to_owned(),
            state_sha256: "w".to_owned(),
            payload_sha256: "p".to_owned(),
            file_sha256: "f".to_owned(),
            digest: "d".to_owned(),
            build: "b".to_owned(),
            tainted: false,
            state: vec!["hp 3".to_owned()],
        }
    }

    #[test]
    fn a_start_is_refused_for_each_way_it_can_be_stale() {
        let r = record();
        assert_eq!(check_record(&r, "d", "b", "f"), None);
        assert!(matches!(
            check_record(&r, "other", "b", "f"),
            Some(Stale::Words { .. })
        ));
        assert!(matches!(
            check_record(&r, "d", "other", "f"),
            Some(Stale::Build { .. })
        ));
        assert_eq!(
            check_record(&r, "d", "b", "other"),
            Some(Stale::SaveChanged)
        );
        let mut t = record();
        t.tainted = true;
        assert_eq!(check_record(&t, "d", "b", "f"), Some(Stale::Tainted));
    }

    #[test]
    fn a_missing_save_or_record_is_stale_and_a_record_round_trips() {
        let t = tempfile::tempdir().unwrap();
        let (none, stale) = check_save(t.path(), "seam-one", "d", "b").unwrap();
        assert!(none.is_none());
        assert!(matches!(stale, Some(Stale::Missing(_))));
        let save = t.path().join("seam-one.cotsav");
        std::fs::write(&save, b"not a save").unwrap();
        let (none, stale) = check_save(t.path(), "seam-one", "d", "b").unwrap();
        assert!(none.is_none());
        assert!(matches!(stale, Some(Stale::Missing(ref m)) if m.contains("record")));
        write_record(&save, &record()).unwrap();
        assert_eq!(read_record(&save).unwrap(), Some(record()));
        assert!(check_save(t.path(), "seam-one", "d", "b").is_err());
    }

    #[test]
    fn the_report_of_a_moved_seam_names_what_moved() {
        let old = record();
        let mut new = record();
        new.state = vec!["hp 4".to_owned()];
        assert_eq!(state_diff(&old, &new), vec!["    was hp 3", "    now hp 4"]);
        assert!(state_diff(&old, &old).is_empty());
    }
}
