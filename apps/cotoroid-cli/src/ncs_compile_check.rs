// SPDX-License-Identifier: GPL-3.0-or-later

//! `ncs compile-check`: the oracle of the NSS compiler (`cotoroid-nsc`,
//! ADR-0054 phase M5).
//!
//! Mods often ship a script's source (`.nss`) beside the `.ncs` the original
//! compiler made from it. This command compiles every such source found in
//! the mod extraction cache and compares the result with the shipped file.
//! Includes resolve from the script's own folder, then the base install's
//! Override, then its KEY/BIF (`--base`, default the K1CP reference install).
//!
//! Each pair lands in one tier:
//! * `identical`: the same bytes;
//! * `same-shape`: the same opcode sequence, some operands differ;
//! * `different`: the code differs;
//! * `failed`: our compiler refused the source (error kind recorded);
//! * `tokens`: the source holds TSLPatcher tokens and is not compilable as is;
//! * `unreadable`: the shipped `.ncs` does not decode.
//!
//! Only counts are printed. The per-file list (game-derived names) goes to
//! `<private>/logs/ncs/compile-check.tsv`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_formats::ncs::Ncs;
use cotoroid_mods::scripts::{BaseGame, PreparedScripts, nwscript_for};
use cotoroid_nsc::{CompileError, IncludeResolver};
use rayon::prelude::*;

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `ncs compile-check`.
#[derive(Debug, Args)]
pub struct CompileCheckArgs {
    /// Folder of extracted mods (default: <cache_root>/mods/extract).
    #[arg(long, value_name = "DIR")]
    extract: Option<PathBuf>,
    /// Install whose Override and KEY/BIF provide includes and nwscript.nss
    /// (default: the K1CP reference install).
    #[arg(long, value_name = "DIR")]
    base: Option<PathBuf>,
    /// Only pairs whose path contains this text (case-insensitive).
    #[arg(long, value_name = "TEXT")]
    filter: Option<String>,
    /// Per-file list (default: <private>/logs/ncs/compile-check.tsv).
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

/// The tier of one pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// The same bytes.
    Identical,
    /// The same opcode sequence; some operands differ.
    SameShape,
    /// The code differs.
    Different,
    /// Our compiler refused the source.
    Failed,
    /// The source holds TSLPatcher tokens.
    Tokens,
    /// The shipped NCS does not decode.
    Unreadable,
}

impl Tier {
    const ALL: [Tier; 6] = [
        Tier::Identical,
        Tier::SameShape,
        Tier::Different,
        Tier::Failed,
        Tier::Tokens,
        Tier::Unreadable,
    ];

    fn name(self) -> &'static str {
        match self {
            Tier::Identical => "identical",
            Tier::SameShape => "same-shape",
            Tier::Different => "different",
            Tier::Failed => "failed",
            Tier::Tokens => "tokens",
            Tier::Unreadable => "unreadable",
        }
    }
}

/// One source/compiled pair in a folder.
#[derive(Debug, Clone)]
struct Pair {
    /// Index of the mod in [`Sources::mods`].
    mod_ix: usize,
    dir: PathBuf,
    nss: PathBuf,
    ncs: PathBuf,
}

/// Every `.nss` paired with a `.ncs` of the same stem from the same mod (a
/// child folder of `root`): in the same folder when there is one there, else
/// the first by path (K1CP keeps sources in `Source/` and the compiled
/// scripts in `tslpatchdata/`).
/// Every `.nss` of the extraction cache by lowercase stem: per mod, and over
/// all mods (the first by path), for includes a script takes from elsewhere
/// in its mod or from another mod (K1CP's `cp_inc_k1`).
#[derive(Debug, Default)]
struct Sources {
    mods: Vec<BTreeMap<String, PathBuf>>,
    all: BTreeMap<String, PathBuf>,
}

fn find_pairs(root: &Path) -> anyhow::Result<(Vec<Pair>, Sources)> {
    let mut pairs = Vec::new();
    let mut sources = Sources::default();
    let mut mods: Vec<PathBuf> = fs::read_dir(root)
        .with_context(|| format!("reading {}", root.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    mods.sort();
    for m in mods {
        let mod_ix = sources.mods.len();
        let mut nss: Vec<(String, PathBuf)> = Vec::new();
        let mut ncs: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        let mut stack = vec![m];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
                let path = entry?.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let (Some(stem), Some(ext)) = (path.file_stem(), path.extension()) else {
                    continue;
                };
                let stem = stem.to_string_lossy().to_lowercase();
                match ext.to_string_lossy().to_lowercase().as_str() {
                    "nss" => nss.push((stem, path)),
                    "ncs" => ncs.entry(stem).or_default().push(path),
                    _ => {}
                }
            }
        }
        nss.sort_by(|a, b| a.1.cmp(&b.1));
        let mut by_stem = BTreeMap::new();
        for (stem, path) in &nss {
            by_stem.entry(stem.clone()).or_insert_with(|| path.clone());
            sources
                .all
                .entry(stem.clone())
                .or_insert_with(|| path.clone());
        }
        sources.mods.push(by_stem);
        for (stem, source) in nss {
            let Some(candidates) = ncs.get_mut(&stem) else {
                continue;
            };
            candidates.sort();
            let dir = source.parent().map(Path::to_path_buf).unwrap_or_default();
            let compiled = candidates
                .iter()
                .find(|c| c.parent() == Some(dir.as_path()))
                .or_else(|| candidates.first())
                .cloned();
            if let Some(compiled) = compiled {
                pairs.push(Pair {
                    mod_ix,
                    dir,
                    nss: source,
                    ncs: compiled,
                });
            }
        }
    }
    pairs.sort_by(|a, b| a.nss.cmp(&b.nss));
    Ok((pairs, sources))
}

/// Every top-level `.nss` of `dir`, by lowercase stem, untouched.
fn folder_scripts(dir: &Path) -> PreparedScripts {
    let mut items = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            let is_nss = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("nss"));
            if !is_nss || !path.is_file() {
                continue;
            }
            if let (Some(name), Ok(bytes)) = (path.file_name(), fs::read(&path)) {
                items.push((name.to_string_lossy().into_owned(), bytes));
            }
        }
    }
    PreparedScripts::from_scripts(items)
}

/// The script's folder, then elsewhere in its mod, then `<base>/override`,
/// then the base KEY/BIF, then any other mod's sources.
struct CheckResolver<'a> {
    in_mod: &'a BTreeMap<String, PathBuf>,
    everywhere: &'a BTreeMap<String, PathBuf>,
    override_dir: PathBuf,
    base: &'a BaseGame,
    scripts: &'a PreparedScripts,
}

impl IncludeResolver for CheckResolver<'_> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        let name = name.to_ascii_lowercase();
        if let Some(s) = self.scripts.get(&name) {
            return Some(s.bytes.clone());
        }
        if let Some(b) = self.in_mod.get(&name).and_then(|p| fs::read(p).ok()) {
            return Some(b);
        }
        if let Some(b) = read_ci(&self.override_dir, &format!("{name}.nss")) {
            return Some(b);
        }
        self.base
            .read_nss(&name)
            .or_else(|| self.everywhere.get(&name).and_then(|p| fs::read(p).ok()))
    }
}

/// Reads `dir/name`, matching the file name without regard to ASCII case.
fn read_ci(dir: &Path, name: &str) -> Option<Vec<u8>> {
    if let Ok(b) = fs::read(dir.join(name)) {
        return Some(b);
    }
    let rd = fs::read_dir(dir).ok()?;
    for entry in rd.flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
        {
            return fs::read(entry.path()).ok();
        }
    }
    None
}

/// The class of a compile error, for the counts.
fn error_kind(e: &CompileError) -> &'static str {
    match e {
        CompileError::IncludeNotFound { .. } => "include-not-found",
        CompileError::Preprocess { .. } => "preprocess",
        CompileError::Lex { .. } => "lex",
        CompileError::Parse { .. } => "parse",
        CompileError::Semantic { .. } => "semantic",
        CompileError::Codegen { .. } => "codegen",
        CompileError::NoEntryPoint => "no-entry-point",
        CompileError::Limit(_) => "limit",
    }
}

/// Classifies our output against the shipped file.
fn compare(ours: &[u8], theirs: &[u8]) -> (Tier, String) {
    if ours == theirs {
        return (Tier::Identical, String::new());
    }
    let Ok(t) = Ncs::parse(theirs) else {
        return (Tier::Unreadable, String::new());
    };
    let Ok(o) = Ncs::parse(ours) else {
        return (Tier::Different, "our output does not decode".to_owned());
    };
    let first = o
        .instructions
        .iter()
        .zip(&t.instructions)
        .position(|(a, b)| a.opcode != b.opcode)
        .or_else(|| {
            (o.instructions.len() != t.instructions.len())
                .then_some(o.instructions.len().min(t.instructions.len()))
        });
    match first {
        None => {
            let operand = o
                .instructions
                .iter()
                .zip(&t.instructions)
                .position(|(a, b)| a.operands != b.operands);
            (
                Tier::SameShape,
                format!(
                    "{} instructions; first operand difference at #{}",
                    o.instructions.len(),
                    operand.map_or_else(|| "-".to_owned(), |i| i.to_string())
                ),
            )
        }
        Some(i) => {
            let m = |n: &Ncs| {
                n.instructions
                    .get(i)
                    .map_or("<end>", |x| x.opcode.mnemonic())
                    .to_owned()
            };
            (
                Tier::Different,
                format!(
                    "ours {} / theirs {} instructions; first difference at #{i}: {} vs {}",
                    o.instructions.len(),
                    t.instructions.len(),
                    m(&o),
                    m(&t)
                ),
            )
        }
    }
}

/// The result for one pair.
struct Outcome {
    tier: Tier,
    detail: String,
}

fn check_pair(pair: &Pair, sources: &Sources, override_dir: &Path, base: &BaseGame) -> Outcome {
    let source = match fs::read(&pair.nss) {
        Ok(b) => b,
        Err(e) => {
            return Outcome {
                tier: Tier::Failed,
                detail: format!("io: {e}"),
            };
        }
    };
    let theirs = match fs::read(&pair.ncs) {
        Ok(b) => b,
        Err(e) => {
            return Outcome {
                tier: Tier::Unreadable,
                detail: format!("io: {e}"),
            };
        }
    };
    if contains(&source, b"#2DAMEMORY") || contains(&source, b"#StrRef") {
        return Outcome {
            tier: Tier::Tokens,
            detail: String::new(),
        };
    }
    let scripts = folder_scripts(&pair.dir);
    let empty = BTreeMap::new();
    let resolver = CheckResolver {
        in_mod: sources.mods.get(pair.mod_ix).unwrap_or(&empty),
        everywhere: &sources.all,
        override_dir: override_dir.to_path_buf(),
        base,
        scripts: &scripts,
    };
    let nwscript = match nwscript_for(&resolver) {
        Ok(n) => n,
        Err(e) => {
            return Outcome {
                tier: Tier::Failed,
                detail: format!("nwscript: {e}"),
            };
        }
    };
    let name = pair
        .nss
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let options = cotoroid_nsc::Options { name };
    match cotoroid_nsc::compile(&source, &resolver, &nwscript, &options) {
        Ok(ours) => {
            let (tier, detail) = compare(&ours, &theirs);
            Outcome { tier, detail }
        }
        Err(e) => Outcome {
            tier: Tier::Failed,
            detail: format!("{}: {e}", error_kind(&e)),
        },
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Runs `ncs compile-check`.
///
/// # Errors
///
/// Configuration and I/O errors.
pub fn run(args: &CompileCheckArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let cfg = &loaded.config;
    let extract = args
        .extract
        .clone()
        .unwrap_or_else(|| cfg.mods_cache_root(cfg.game).join("mods").join("extract"));
    let base_root = args
        .base
        .clone()
        .unwrap_or_else(|| cfg.k1cp_reference.clone());
    let out = args.out.clone().unwrap_or_else(|| {
        cfg.private_root
            .join("logs")
            .join("ncs")
            .join("compile-check.tsv")
    });
    let base = BaseGame::new(&base_root);
    let override_dir = base_root.join("override");
    let filter = args.filter.as_ref().map(|f| f.to_lowercase());
    let (pairs, sources) = find_pairs(&extract)?;
    let pairs: Vec<Pair> = pairs
        .into_iter()
        .filter(|p| {
            filter
                .as_ref()
                .is_none_or(|f| p.nss.to_string_lossy().to_lowercase().contains(f))
        })
        .collect();
    let outcomes: Vec<Outcome> = pairs
        .par_iter()
        .map(|p| check_pair(p, &sources, &override_dir, &base))
        .collect();

    let mut counts: BTreeMap<Tier, usize> = BTreeMap::new();
    let mut failures: BTreeMap<String, usize> = BTreeMap::new();
    let mut tsv = String::from("tier\tpath\tdetail\n");
    for (p, o) in pairs.iter().zip(&outcomes) {
        *counts.entry(o.tier).or_default() += 1;
        if o.tier == Tier::Failed {
            let kind = o.detail.split(':').next().unwrap_or("").to_owned();
            *failures.entry(kind).or_default() += 1;
        }
        let rel = p.nss.strip_prefix(&extract).unwrap_or(&p.nss);
        let _ = writeln!(
            tsv,
            "{}\t{}\t{}",
            o.tier.name(),
            rel.display(),
            o.detail.replace(['\t', '\n'], " ")
        );
    }
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    fs::write(&out, tsv).with_context(|| format!("writing {}", out.display()))?;

    println!("pairs: {}", pairs.len());
    for t in Tier::ALL {
        println!("{:>11}: {}", t.name(), counts.get(&t).copied().unwrap_or(0));
    }
    for (kind, n) in &failures {
        println!("  failed {kind}: {n}");
    }
    println!("per-file list: {}", out.display());
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::ncs::{Opcode, Operands};

    fn ncs(ops: &[(Opcode, Operands)]) -> Vec<u8> {
        Ncs::assemble(ops.iter().cloned())
            .expect("assemble")
            .to_bytes()
            .expect("encode")
    }

    #[test]
    fn tiers_from_synthetic_programs() {
        let a = ncs(&[
            (Opcode::ConstI, Operands::Int(1)),
            (Opcode::Retn, Operands::None),
        ]);
        let b = ncs(&[
            (Opcode::ConstI, Operands::Int(2)),
            (Opcode::Retn, Operands::None),
        ]);
        let c = ncs(&[(Opcode::Retn, Operands::None)]);
        assert_eq!(compare(&a, &a).0, Tier::Identical);
        assert_eq!(compare(&a, &b).0, Tier::SameShape);
        assert_eq!(compare(&a, &c).0, Tier::Different);
        assert_eq!(compare(&a, b"junk").0, Tier::Unreadable);
    }

    #[test]
    fn pairs_need_both_files_and_match_case() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sub = dir.path().join("m");
        fs::create_dir_all(&sub).expect("mkdir");
        fs::write(sub.join("A.nss"), b"void main(){}").expect("write");
        fs::write(sub.join("a.NCS"), b"x").expect("write");
        fs::write(sub.join("b.nss"), b"void main(){}").expect("write");
        let (pairs, _) = find_pairs(dir.path()).expect("pairs");
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0].nss.ends_with("A.nss"));
    }
}
