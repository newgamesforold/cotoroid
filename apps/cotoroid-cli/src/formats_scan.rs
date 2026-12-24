// SPDX-License-Identifier: GPL-3.0-or-later

//! `formats scan <dir>`: parse every loose 2DA, GFF-family (DLG and JRL through
//! their typed views), TLK, LYT, VIS, WAV, LIP, SSF and
//! walkmesh (WOK, PWK, DWK) file under a directory and print per-type counts.
//! Only counts, extensions, relative paths of failing files and error kinds
//! are printed, never content.
//!
//! Optional outputs for the PyKotor cross-check (`tooling/crosscheck`):
//!
//! * `--hashes FILE`: one line per file, `relpath TAB kind TAB sha256` of the
//!   canonical JSON (or `ERR` if parsing failed);
//! * `--dump-dir DIR`: the canonical JSON of each file at `DIR/relpath.json`.
//!
//! Both contain game content (JSON) or content hashes. Write them under
//! `private/logs/`, never into the repository.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Subcommand};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::ncs::Ncs;
use cotoroid_formats::twoda::TwoDa;
use sha2::{Digest, Sha256};

use crate::canonical_json;
use crate::context::ConfigArgs;
use crate::profile_scan;

/// Extensions (lowercase) parsed as GFF.
pub const GFF_EXTENSIONS: &[&str] = &[
    "are", "bic", "dlg", "fac", "gff", "git", "gui", "ifo", "itp", "jrl", "pth", "ptm", "ptt",
    "res", "utc", "utd", "ute", "uti", "utm", "utp", "uts", "utt", "utw",
];

/// Raw resource type ids parsed as GFF when they occur inside archives (the
/// GFF family of `specs/resources.md` section 2; the same list as the T1
/// archive test in `cotoroid-formats`).
pub const GFF_TYPE_IDS: &[u16] = &[
    0, 2012, 2014, 2015, 2023, 2024, 2025, 2026, 2027, 2029, 2030, 2032, 2035, 2037, 2038, 2040,
    2042, 2044, 2046, 2047, 2051, 2056, 2058, 2065, 2066, 3003,
];

/// Raw type id of a 2DA.
pub const TWODA_TYPE_ID: u16 = 2017;

/// Extensions (lowercase) of the talk table and layout formats: talk table, layout,
/// visibility and the three walkmeshes.
pub const TLK_EXTENSIONS: &[&str] = &["tlk"];
/// Walkmesh extensions (`bwm` is registered for completeness).
pub const WALKMESH_EXTENSIONS: &[&str] = &["wok", "pwk", "dwk", "bwm"];

/// Raw type ids of the talk table and layout formats: tlk, lyt, vis, wok, dwk, pwk, bwm.
pub const TLK_TYPE_ID: u16 = 2018;
/// Raw type id of a LYT.
pub const LYT_TYPE_ID: u16 = 3000;
/// Raw type id of a VIS.
pub const VIS_TYPE_ID: u16 = 3001;
/// Raw type ids of walkmeshes: wok, dwk, pwk, bwm.
pub const WALKMESH_TYPE_IDS: &[u16] = &[2016, 2052, 2053, 3005];
/// Raw type id of an NCS script.
pub const NCS_TYPE_ID: u16 = 2010;

// Dialogue, journal and audio type ids: wav, lip, ssf, dlg, jrl.
/// Raw type id of a WAV.
pub const WAV_TYPE_ID: u16 = 4;
/// Raw type id of a LIP.
pub const LIP_TYPE_ID: u16 = 3004;
/// Raw type id of an SSF.
pub const SSF_TYPE_ID: u16 = 2060;
/// Raw type id of a DLG.
pub const DLG_TYPE_ID: u16 = 2029;
/// Raw type id of a JRL.
pub const JRL_TYPE_ID: u16 = 2056;

/// Files larger than this are reported as failures without being read.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Arguments of `formats`.
#[derive(Debug, Args)]
pub struct FormatsArgs {
    #[command(subcommand)]
    kind: FormatsKind,
}

#[derive(Debug, Subcommand)]
enum FormatsKind {
    /// Parse every loose 2DA, GFF-family, TLK, LYT, VIS, walkmesh, WAV, LIP and SSF file under a directory.
    Scan(ScanArgs),
}

#[derive(Debug, Args)]
struct ScanArgs {
    /// Directory to scan recursively. Omit it to scan a content profile instead
    /// (`--profile k1-vanilla|k1-patched|k1-modded`, default: the configured profile).
    dir: Option<PathBuf>,
    /// Write `relpath<TAB>kind<TAB>sha256-of-canonical-json` lines here.
    #[arg(long)]
    hashes: Option<PathBuf>,
    /// Write canonical JSON dumps (one file per input) under this directory.
    #[arg(long)]
    dump_dir: Option<PathBuf>,
    /// Profile mode: also open and scan this module's capsules (`.mod`, `.rim`,
    /// `_s.rim`, `lips/<module>_loc.mod`).
    #[arg(long, value_name = "NAME", conflicts_with = "all_modules")]
    module: Option<String>,
    /// Profile mode: scan the capsules of every module.
    #[arg(long)]
    all_modules: bool,
    /// Profile mode: quality texture pack (high, medium, low or 2, 1, 0).
    #[arg(long, value_name = "QUALITY")]
    texture_quality: Option<String>,
    /// Profile mode: write the full failure list (provider, resource, error)
    /// to this file (game-derived names: keep it under private/logs/).
    #[arg(long, value_name = "FILE")]
    failures_out: Option<PathBuf>,
}

/// Which parser a file goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A 2DA table.
    TwoDa,
    /// A GFF file.
    Gff,
    /// A TLK talk table.
    Tlk,
    /// A LYT area layout.
    Lyt,
    /// A VIS visibility list.
    Vis,
    /// A BWM walkmesh (WOK, PWK, DWK).
    Bwm,
    /// A compiled NCS script.
    Ncs,
    /// A WAV header (audio is never decoded).
    Wav,
    /// A LIP lip-sync file.
    Lip,
    /// An SSF sound set.
    Ssf,
    /// A DLG dialogue (typed view over GFF).
    Dlg,
    /// A JRL journal (typed view over GFF).
    Jrl,
}

impl Kind {
    /// The kind for a lowercase extension, if it is one we parse.
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        if ext == "2da" {
            Some(Self::TwoDa)
        } else if let Some(kind) = Self::session12_extension(ext) {
            Some(kind)
        } else if GFF_EXTENSIONS.contains(&ext) {
            Some(Self::Gff)
        } else if TLK_EXTENSIONS.contains(&ext) {
            Some(Self::Tlk)
        } else if ext == "lyt" {
            Some(Self::Lyt)
        } else if ext == "vis" {
            Some(Self::Vis)
        } else if WALKMESH_EXTENSIONS.contains(&ext) {
            Some(Self::Bwm)
        } else if ext == "ncs" {
            Some(Self::Ncs)
        } else {
            None
        }
    }

    /// The kind for a raw resource type id, if it is one we parse.
    #[must_use]
    pub fn from_type_id(id: u16) -> Option<Self> {
        if id == TWODA_TYPE_ID {
            Some(Self::TwoDa)
        } else if let Some(kind) = Self::session12_type_id(id) {
            Some(kind)
        } else if GFF_TYPE_IDS.contains(&id) {
            Some(Self::Gff)
        } else if id == TLK_TYPE_ID {
            Some(Self::Tlk)
        } else if id == LYT_TYPE_ID {
            Some(Self::Lyt)
        } else if id == VIS_TYPE_ID {
            Some(Self::Vis)
        } else if WALKMESH_TYPE_IDS.contains(&id) {
            Some(Self::Bwm)
        } else if id == NCS_TYPE_ID {
            Some(Self::Ncs)
        } else {
            None
        }
    }

    /// The dialogue, journal and audio kinds by lowercase extension. DLG and JRL are checked
    /// before the generic GFF list so they get their typed readers.
    fn session12_extension(ext: &str) -> Option<Self> {
        match ext {
            "wav" => Some(Self::Wav),
            "lip" => Some(Self::Lip),
            "ssf" => Some(Self::Ssf),
            "dlg" => Some(Self::Dlg),
            "jrl" => Some(Self::Jrl),
            _ => None,
        }
    }

    /// The dialogue, journal and audio kinds by raw resource type id.
    fn session12_type_id(id: u16) -> Option<Self> {
        match id {
            WAV_TYPE_ID => Some(Self::Wav),
            LIP_TYPE_ID => Some(Self::Lip),
            SSF_TYPE_ID => Some(Self::Ssf),
            DLG_TYPE_ID => Some(Self::Dlg),
            JRL_TYPE_ID => Some(Self::Jrl),
            _ => None,
        }
    }

    /// The label in `--hashes` files: DLG and JRL are GFF to the PyKotor
    /// cross-check (`tooling/crosscheck/gff_2da_dump.py`), whose hashes are of
    /// the canonical GFF JSON.
    #[must_use]
    pub fn crosscheck_label(self) -> &'static str {
        match self {
            Self::Dlg | Self::Jrl => "gff",
            other => other.label(),
        }
    }

    /// Short label (`2da` or `gff`).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::TwoDa => "2da",
            Self::Gff => "gff",
            Self::Tlk => "tlk",
            Self::Lyt => "lyt",
            Self::Vis => "vis",
            Self::Bwm => "bwm",
            Self::Ncs => "ncs",
            Self::Wav => "wav",
            Self::Lip => "lip",
            Self::Ssf => "ssf",
            Self::Dlg => "dlg",
            Self::Jrl => "jrl",
        }
    }
}

/// Counters for one extension.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TypeStats {
    /// Files seen.
    pub files: usize,
    /// Files that parsed.
    pub ok: usize,
    /// Files that failed to parse.
    pub failed: usize,
    /// Parsed files for which `write(parse(x))` equals `x` byte for byte.
    pub byte_exact: usize,
    /// Parsed files for which `parse(write(parse(x)))` differs from `parse(x)`
    /// (must be zero) or the model could not be written.
    pub roundtrip_broken: usize,
}

/// Result of a scan.
#[derive(Debug, Default)]
pub struct ScanReport {
    /// Counters by lowercase extension.
    pub by_ext: BTreeMap<String, TypeStats>,
    /// `(relative path, error text)` of every failure.
    pub failures: Vec<(String, String)>,
    /// `(relative path, kind, sha256 or "ERR")` for every scanned file.
    pub hashes: Vec<(String, Kind, String)>,
    /// Files with other extensions that were not parsed.
    pub ignored: usize,
    /// Files affected by each oddity, keyed `ext:code` (TLK, LYT, VIS and
    /// walkmesh files only).
    pub notes: BTreeMap<String, usize>,
}

impl ScanReport {
    /// Total files that failed to parse.
    #[must_use]
    pub fn failed(&self) -> usize {
        self.by_ext.values().map(|s| s.failed).sum()
    }

    /// Total parsed files whose model round trip is broken.
    #[must_use]
    pub fn roundtrip_broken(&self) -> usize {
        self.by_ext.values().map(|s| s.roundtrip_broken).sum()
    }

    /// Fixed-width text table.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{:<6} {:>7} {:>7} {:>7} {:>11} {:>16}",
            "type", "files", "ok", "fail", "byte_exact", "roundtrip_broken"
        );
        let mut total = TypeStats::default();
        for (ext, s) in &self.by_ext {
            let _ = writeln!(
                out,
                "{:<6} {:>7} {:>7} {:>7} {:>11} {:>16}",
                ext, s.files, s.ok, s.failed, s.byte_exact, s.roundtrip_broken
            );
            total.files += s.files;
            total.ok += s.ok;
            total.failed += s.failed;
            total.byte_exact += s.byte_exact;
            total.roundtrip_broken += s.roundtrip_broken;
        }
        let _ = writeln!(
            out,
            "{:<6} {:>7} {:>7} {:>7} {:>11} {:>16}",
            "total", total.files, total.ok, total.failed, total.byte_exact, total.roundtrip_broken
        );
        let _ = writeln!(out, "ignored (other extensions): {}", self.ignored);
        if !self.notes.is_empty() {
            let _ = writeln!(out, "format notes (files affected):");
            for (code, n) in &self.notes {
                let _ = writeln!(out, "  {n:>6}  {code}");
            }
        }
        for (path, err) in &self.failures {
            let _ = writeln!(out, "FAIL {path}: {err}");
        }
        out
    }
}

/// Outcome of parsing one file's bytes.
#[derive(Debug)]
pub struct Parsed {
    /// Canonical JSON (empty when it was not requested).
    pub json: String,
    /// `write(parse(x)) == x`.
    pub byte_exact: bool,
    /// `parse(write(parse(x))) == parse(x)`.
    pub roundtrip_ok: bool,
    /// Oddity codes found while parsing (one per kind per file); only the
    /// TLK, LYT, VIS and walkmesh readers produce them.
    pub notes: Vec<String>,
}

/// Parses one 2DA or GFF from bytes. The canonical JSON is built only when
/// `with_json` is set (it is wasted work for a plain count).
///
/// # Errors
///
/// The parser's error text.
pub fn parse_one(kind: Kind, bytes: &[u8], with_json: bool) -> Result<Parsed, String> {
    parse_one_with(kind, bytes, with_json, None)
}

/// [`parse_one`] with the surface-material table of the installation, which
/// the walkmesh checks need to know which faces are walkable.
///
/// # Errors
///
/// The parser's error text.
pub fn parse_one_with(
    kind: Kind,
    bytes: &[u8],
    with_json: bool,
    surface: Option<&crate::formats_extra::SurfaceTable>,
) -> Result<Parsed, String> {
    match kind {
        Kind::Wav | Kind::Lip | Kind::Ssf => {
            crate::formats_audio::parse_audio(kind, bytes, with_json)
        }
        Kind::Dlg | Kind::Jrl => crate::formats_dlg::parse_dlg_jrl(kind, bytes, with_json),
        Kind::Tlk | Kind::Lyt | Kind::Vis | Kind::Bwm => {
            crate::formats_extra::parse_extra(kind, bytes, with_json, surface)
        }
        Kind::TwoDa => {
            let model = TwoDa::parse(bytes).map_err(|e| e.to_string())?;
            let rewritten = model.to_binary();
            let (byte_exact, roundtrip_ok) = match &rewritten {
                Ok(w) => (w == bytes, TwoDa::parse(w).is_ok_and(|m| m == model)),
                Err(_) => (false, false),
            };
            Ok(Parsed {
                json: if with_json {
                    canonical_json::twoda_to_json(&model)
                } else {
                    String::new()
                },
                byte_exact,
                roundtrip_ok,
                notes: Vec::new(),
            })
        }
        Kind::Gff => {
            let model = Gff::parse(bytes).map_err(|e| e.to_string())?;
            let rewritten = model.to_bytes();
            let (byte_exact, roundtrip_ok) = match &rewritten {
                Ok(w) => (w == bytes, Gff::parse(w).is_ok_and(|m| m == model)),
                Err(_) => (false, false),
            };
            Ok(Parsed {
                json: if with_json {
                    canonical_json::gff_to_json(&model)
                } else {
                    String::new()
                },
                byte_exact,
                roundtrip_ok,
                notes: Vec::new(),
            })
        }
        Kind::Ncs => {
            let model = Ncs::parse(bytes).map_err(|e| e.to_string())?;
            let rewritten = model.to_bytes();
            let (byte_exact, roundtrip_ok) = match &rewritten {
                Ok(w) => (w == bytes, Ncs::parse(w).is_ok_and(|m| m == model)),
                Err(_) => (false, false),
            };
            Ok(Parsed {
                json: if with_json {
                    ncs_json(&model)
                } else {
                    String::new()
                },
                byte_exact,
                roundtrip_ok,
                notes: Vec::new(),
            })
        }
    }
}

/// Canonical JSON of an NCS: its disassembly without action names.
fn ncs_json(ncs: &Ncs) -> String {
    let text = ncs.disassemble(None);
    format!(
        "{{\"format\":\"ncs\",\"disassembly\":{}}}",
        serde_json::to_string(&text).unwrap_or_default()
    )
}

fn collect(dir: &Path, rel: &str, out: &mut BTreeMap<String, PathBuf>) -> anyhow::Result<()> {
    let mut entries = std::fs::read_dir(dir)
        .with_context(|| format!("cannot read directory {}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .with_context(|| format!("cannot list directory {}", dir.display()))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel_path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        // `file_type` does not follow symlinks, so links are skipped.
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect(&entry.path(), &rel_path, out)?;
        } else if ft.is_file() {
            out.insert(rel_path, entry.path());
        }
    }
    Ok(())
}

/// Scan `dir`. When `dump_dir` is given, canonical JSON is written there.
///
/// # Errors
///
/// Fails if the directory cannot be listed or a dump cannot be written.
/// Per-file parse failures are reported in the result, not as errors.
pub fn scan(dir: &Path, dump_dir: Option<&Path>) -> anyhow::Result<ScanReport> {
    let mut files = BTreeMap::new();
    collect(dir, "", &mut files)?;
    let mut report = ScanReport::default();
    for (rel, path) in &files {
        let ext = Path::new(rel)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let Some(kind) = Kind::from_extension(&ext) else {
            report.ignored += 1;
            continue;
        };
        let stats = report.by_ext.entry(ext.clone()).or_default();
        stats.files += 1;

        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(u64::MAX);
        let outcome = if size > MAX_FILE_BYTES {
            Err(format!("file too large to scan ({size} bytes)"))
        } else {
            match std::fs::read(path) {
                Ok(bytes) => parse_one(kind, &bytes, true),
                Err(e) => Err(format!("read error: {e}")),
            }
        };
        match outcome {
            Ok(p) => {
                for note in &p.notes {
                    *report.notes.entry(format!("{ext}:{note}")).or_default() += 1;
                }
                stats.ok += 1;
                stats.byte_exact += usize::from(p.byte_exact);
                stats.roundtrip_broken += usize::from(!p.roundtrip_ok);
                let digest = Sha256::digest(p.json.as_bytes());
                let hex = digest.iter().fold(String::new(), |mut s, b| {
                    let _ = write!(s, "{b:02x}");
                    s
                });
                report.hashes.push((rel.clone(), kind, hex));
                if let Some(dump) = dump_dir {
                    let target = dump.join(format!("{rel}.json"));
                    if let Some(parent) = target.parent() {
                        std::fs::create_dir_all(parent)
                            .with_context(|| format!("cannot create {}", parent.display()))?;
                    }
                    std::fs::write(&target, p.json.as_bytes())
                        .with_context(|| format!("cannot write {}", target.display()))?;
                }
            }
            Err(e) => {
                stats.failed += 1;
                report.failures.push((rel.clone(), e));
                report.hashes.push((rel.clone(), kind, "ERR".to_string()));
            }
        }
    }
    Ok(report)
}

/// Run `formats`.
///
/// With a directory argument the loose files under it are scanned. Without one,
/// the content profile selected by `--profile` (or the configuration) is
/// scanned through the resource stack; see [`crate::profile_scan`].
///
/// # Errors
///
/// Fails if the directory or profile cannot be scanned or an output cannot be
/// written.
pub fn run(args: &FormatsArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match &args.kind {
        FormatsKind::Scan(a) => {
            let Some(dir) = &a.dir else {
                return run_profile_scan(a, config_args);
            };
            if a.module.is_some()
                || a.all_modules
                || a.texture_quality.is_some()
                || a.failures_out.is_some()
            {
                anyhow::bail!(
                    "--module, --all-modules, --texture-quality and --failures-out apply to profile scans (omit the directory)"
                );
            }
            let report = scan(dir, a.dump_dir.as_deref())?;
            if let Some(path) = &a.hashes {
                let mut text = String::new();
                for (rel, kind, hash) in &report.hashes {
                    let _ = writeln!(text, "{rel}\t{}\t{hash}", kind.crosscheck_label());
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(path, text)
                    .with_context(|| format!("cannot write {}", path.display()))?;
            }
            print!("{}", report.render());
            if report.failed() == 0 && report.roundtrip_broken() == 0 {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::FAILURE)
            }
        }
    }
}

fn run_profile_scan(a: &ScanArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    if a.hashes.is_some() || a.dump_dir.is_some() {
        anyhow::bail!("--hashes and --dump-dir apply to directory scans only");
    }
    let loaded = crate::context::load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let modules = if a.all_modules {
        profile_scan::ModuleSelection::All
    } else if let Some(name) = &a.module {
        profile_scan::ModuleSelection::One(name.clone())
    } else {
        profile_scan::ModuleSelection::None
    };
    let options = crate::resources_cmd::stack_options(a.texture_quality.as_deref(), false)?;
    let report = profile_scan::scan_profile(
        &profile,
        &profile_scan::ScanOptions {
            modules,
            stack: options,
        },
    )?;
    print!("{}", report.render(&profile));
    if let Some(path) = &a.failures_out {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, report.render_failures())
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    if report.is_clean() {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{FileType, Value};

    fn sample_gff() -> Vec<u8> {
        let mut g = Gff::new(FileType::from_tag("UTC ").unwrap());
        g.root.push("Tag", Value::Byte(1));
        g.to_bytes().unwrap()
    }

    fn sample_2da() -> Vec<u8> {
        let mut t = TwoDa::new(vec!["A".into()]);
        t.push_row(vec![Some("x".into())]);
        t.to_binary().unwrap()
    }

    #[test]
    fn counts_by_extension_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("a.2DA"), sample_2da()).unwrap();
        std::fs::write(root.join("b.utc"), sample_gff()).unwrap();
        std::fs::write(root.join("sub").join("c.UTC"), sample_gff()).unwrap();
        std::fs::write(root.join("sub").join("bad.dlg"), b"not a gff").unwrap();
        std::fs::write(root.join("sub").join("bad.2da"), b"2DA V2.b\n").unwrap();
        std::fs::write(root.join("skip.txt"), b"x").unwrap();
        std::fs::write(root.join("skip.mdl"), b"x").unwrap();

        let r = scan(root, None).unwrap();
        assert_eq!(r.by_ext["2da"].files, 2);
        assert_eq!(r.by_ext["2da"].ok, 1);
        assert_eq!(r.by_ext["2da"].failed, 1);
        assert_eq!(r.by_ext["utc"].ok, 2);
        assert_eq!(r.by_ext["utc"].byte_exact, 2);
        assert_eq!(r.by_ext["dlg"].failed, 1);
        assert_eq!(r.ignored, 2);
        assert_eq!(r.failed(), 2);
        assert_eq!(r.roundtrip_broken(), 0);
        let failing: Vec<&str> = r.failures.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(failing, vec!["sub/bad.2da", "sub/bad.dlg"]);
        let text = r.render();
        assert!(text.contains("FAIL sub/bad.dlg"));
    }

    #[test]
    fn hashes_and_dumps_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.2da"), sample_2da()).unwrap();
        std::fs::write(dir.path().join("b.dlg"), b"junk").unwrap();
        let r = scan(dir.path(), Some(out.path())).unwrap();
        assert_eq!(r.hashes.len(), 2);
        assert_eq!(r.hashes[0].0, "a.2da");
        assert_eq!(r.hashes[0].2.len(), 64);
        assert_eq!(r.hashes[1].2, "ERR");
        let json = std::fs::read_to_string(out.path().join("a.2da.json")).unwrap();
        assert!(json.starts_with("{\"format\":\"2da\""));
        assert!(!out.path().join("b.dlg.json").exists());
    }

    #[test]
    fn talk_tables_layouts_and_walkmeshes_are_counted_with_notes() {
        use cotoroid_formats::tlk::{Tlk, TlkRecord};
        use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut tlk = Tlk::new(0);
        tlk.push(TlkRecord::with_text("hello").unwrap());
        std::fs::write(root.join("dialog.TLK"), tlk.to_bytes().unwrap()).unwrap();
        std::fs::write(
            root.join("a.lyt"),
            b"beginlayout\n roomcount 1\n  ****  0 0 0\n",
        )
        .unwrap();
        std::fs::write(root.join("b.vis"), b"a 1\n  b\n").unwrap();
        std::fs::write(root.join("c.vis"), b"  orphan\n").unwrap();
        let mut mesh = Walkmesh::new(WalkmeshKind::Object);
        mesh.vertices = vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.push_face([0, 1, 2], 1);
        std::fs::write(root.join("d.pwk"), mesh.to_bytes().unwrap()).unwrap();
        std::fs::write(root.join("e.wok"), b"BWM V1.0").unwrap();

        let r = scan(root, None).unwrap();
        assert_eq!(r.by_ext["tlk"].ok, 1);
        assert_eq!(r.by_ext["tlk"].byte_exact, 1);
        assert_eq!(r.by_ext["lyt"].ok, 1);
        assert_eq!(r.by_ext["vis"].files, 2);
        assert_eq!(r.by_ext["vis"].failed, 1);
        assert_eq!(r.by_ext["pwk"].byte_exact, 1);
        assert_eq!(r.by_ext["wok"].failed, 1);
        assert_eq!(r.notes["lyt:placeholder-name"], 1);
        assert_eq!(r.notes["lyt:missing-donelayout"], 1);
        // Object meshes are exempt from the zero-normal check.
        assert!(!r.notes.contains_key("pwk:check:normals-zero"));
        let text = r.render();
        assert!(text.contains("format notes (files affected):"));
        assert!(text.contains("FAIL c.vis"));
        assert!(!text.contains("hello"));
        assert_eq!(r.roundtrip_broken(), 0);
    }

    #[test]
    fn extension_table() {
        assert_eq!(Kind::from_extension("tlk"), Some(Kind::Tlk));
        assert_eq!(Kind::from_extension("lyt"), Some(Kind::Lyt));
        assert_eq!(Kind::from_extension("vis"), Some(Kind::Vis));
        for ext in ["wok", "pwk", "dwk", "bwm"] {
            assert_eq!(Kind::from_extension(ext), Some(Kind::Bwm));
        }
        for (id, kind) in [
            (2018, Kind::Tlk),
            (3000, Kind::Lyt),
            (3001, Kind::Vis),
            (2016, Kind::Bwm),
            (2052, Kind::Bwm),
            (2053, Kind::Bwm),
        ] {
            assert_eq!(Kind::from_type_id(id), Some(kind));
        }
        assert_eq!(Kind::from_extension("2da"), Some(Kind::TwoDa));
        assert_eq!(Kind::from_extension("utc"), Some(Kind::Gff));
        assert_eq!(Kind::from_extension("mdl"), None);
        assert_eq!(Kind::from_extension(""), None);
    }
}
