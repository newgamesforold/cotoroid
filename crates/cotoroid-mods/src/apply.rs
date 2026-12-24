// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/patcher.py (ModInstaller.install,
// handle_capsule_and_backup, should_patch, lookup_resource,
// handle_override_type, get_tlk_patches), LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! The apply engine (ADR-0054 decisions 6, 7, 9 and 10).
//!
//! [`resolve`] replays the enabled mods, in list order, onto a
//! [`VirtualInstall`]:
//!
//! * **Loose mods** write each chosen group's files to their destinations;
//!   a loose install always overwrites.
//! * **Patcher mods** run each chosen namespace with a fresh
//!   [`PatcherMemory`], in HoloPatcher's order: `[InstallList]`, `[TLKList]`
//!   (plus `dialogf.tlk` when the install has one), `[2DAList]`,
//!   `[GFFList]`, `[CompileList]`, `[HACKList]`, `[SSFList]`. (TSLPatcher
//!   ran the TLK list before the install list; HoloPatcher, which made the
//!   reference install, swapped them.) A mod whose ini has errors is not
//!   applied at all. `[CompileList]` scripts compile with `cotoroid-nsc`.
//! * **Format shadowing**: a texture written to Override drops an earlier
//!   mod's texture of the same name and another type (`tpc`, `tga`, `dds`),
//!   unless the writing mod has `strict_shadowing`. Either way it is
//!   reported.
//! * **Override shadowing**: a resource written into a module drops an
//!   earlier mod's copy of it in Override, which the game would load first,
//!   with the same `strict_shadowing` exception; base-install files are kept.
//!
//! Everything noteworthy is a [`Conflict`]; every operation is logged.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_resources::GameId;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::archive::hex;
use crate::detect::{Destination, Detection, LooseGroup, ModKind, Namespace};
use crate::patcher::gff_patch::apply_gff;
use crate::patcher::model::{OverrideType, PatchTarget, PatcherConfig, TlkMods};
use crate::patcher::ncs_hack::apply_hack;
use crate::patcher::reader::read_config_bytes;
use crate::patcher::ssf_patch::apply_ssf;
use crate::patcher::tlk_patch::apply_tlk;
use crate::patcher::twoda_patch::apply_2da;
use crate::patcher::{ListKind, PatchError, PatchLog, PatcherMemory};
use crate::progress::{Phase, Progress};
use crate::scripts::{
    BaseGame, ModIncludeResolver, PreparedScripts, nwscript_for, substitute_tokens,
};
use crate::vfs::{
    Content, VirtualInstall, ext_of_type, extension, is_capsule_path, module_root, normalize,
    resource_ident,
};

/// Version of the patch engine; part of the mod-set fingerprint. Bump it
/// whenever the engine's output can change (the 2DA and GFF patchers will).
pub const PATCHER_VERSION: u32 = 5;

/// Texture types that shadow one another in Override.
pub const TEXTURE_EXTENSIONS: [&str; 3] = ["tpc", "tga", "dds"];

/// Capsules HoloPatcher patches as RIMs without warning (TSLRCM's).
const RIM_WARNING_EXEMPT: [&str; 2] = ["702kor", "401dxn"];

/// One enabled mod handed to [`resolve`].
#[derive(Debug, Clone)]
pub struct ActiveMod {
    /// Its name in the mods folder.
    pub name: String,
    /// Archive or folder SHA-256.
    pub sha256: String,
    /// The tree top (extraction directory or plain folder); `None` when the
    /// mod is missing from the folder.
    pub root: Option<PathBuf>,
    /// What detection found; `None` when missing.
    pub detection: Option<Detection>,
    /// Chosen option ids.
    pub options: Vec<String>,
    /// Keep the game's strict shadowing rule for this mod's writes.
    pub strict_shadowing: bool,
}

/// What became of a mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum ModStatus {
    /// Applied without errors.
    Applied,
    /// Applied, but some operations failed.
    Errors,
    /// Not applied, with the reason.
    Refused(String),
    /// Enabled but gone from the mods folder: out of the active set.
    Missing,
}

/// The report of one mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModReport {
    /// 1-based position among the enabled mods.
    pub position: usize,
    /// Its name.
    pub name: String,
    /// Kind label (`patcher`, `loose`, ...).
    pub kind: String,
    /// Outcome.
    pub status: ModStatus,
    /// Namespaces run (patcher mods).
    pub namespaces: Vec<String>,
    /// Operations that wrote something.
    pub ops: usize,
    /// `File#` entries skipped because the file existed.
    pub skips: usize,
    /// Warnings logged.
    pub warnings: usize,
    /// Errors logged.
    pub errors: usize,
    /// Conflicts this mod is part of.
    pub conflicts: usize,
    /// The full log.
    pub log: PatchLog,
}

impl ModReport {
    /// True when a strict apply must refuse because of this mod.
    #[must_use]
    pub fn blocks_apply(&self) -> bool {
        matches!(self.status, ModStatus::Refused(_)) || self.errors > 0
    }
}

/// Why a shadowing texture was kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeptBecause {
    /// The writing mod has `strict_shadowing`.
    Strict,
    /// The shadowing file is part of the base install, not a mod.
    BaseFile,
}

/// Something the owner should see before applying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "conflict", rename_all = "snake_case")]
pub enum Conflict {
    /// The same path was written by several mods; the last one wins.
    Overwrite {
        /// The path (`modules/x.mod/y.dlg` for a capsule entry).
        path: String,
        /// The writers in order.
        mods: Vec<String>,
    },
    /// A `File#` entry was skipped because the file existed.
    FileSkipped {
        /// The path.
        path: String,
        /// The skipping mod.
        r#mod: String,
        /// Who wrote the existing file (`None`: the base install).
        existing_from: Option<String>,
    },
    /// An earlier mod's texture of another type was dropped (decision 9).
    ShadowDropped {
        /// The dropped path.
        dropped: String,
        /// The path written.
        by: String,
        /// The writing mod.
        r#mod: String,
        /// The mod that wrote the dropped file.
        earlier: String,
    },
    /// A texture of another type was kept although it shadows the new one.
    ShadowKept {
        /// The kept path.
        kept: String,
        /// The path written.
        by: String,
        /// The writing mod.
        r#mod: String,
        /// The mod that wrote the kept file (`None`: the base install).
        earlier: Option<String>,
        /// Why it was kept.
        because: KeptBecause,
    },
    /// A whole-file write discarded edits earlier mods had patched into the
    /// file (usually an order mistake).
    PatchesLost {
        /// The path (`modules/x.mod/y.dlg` for a capsule entry).
        path: String,
        /// The replacing mod.
        r#mod: String,
        /// The mods whose edits were lost, in order.
        lost_from: Vec<String>,
    },
    /// An earlier mod's Override file was dropped because a later mod wrote
    /// the same resource into a module (decision 9).
    OverrideDropped {
        /// The dropped Override path.
        dropped: String,
        /// The capsule entry written.
        capsule_entry: String,
        /// The writing mod.
        r#mod: String,
        /// The mod that wrote the dropped file.
        earlier: String,
    },
    /// A file in Override shadows a capsule patch (`!OverrideType`).
    OverrideType {
        /// The capsule entry patched.
        capsule_entry: String,
        /// The Override file.
        override_path: String,
        /// The patching mod.
        r#mod: String,
        /// `warn` or `rename` (the file was then renamed to `renamed_to`).
        action: String,
        /// The new name of a renamed file.
        renamed_to: Option<String>,
    },
    /// A patch into a `.rim` while the module's `.mod` exists, which the game
    /// loads instead.
    ModRimShadow {
        /// The RIM patched.
        rim: String,
        /// The shadowing `.mod`.
        module: String,
        /// The patching mod.
        r#mod: String,
    },
    /// A capsule was replaced wholesale after earlier mods patched entries in it.
    CapsuleReplaced {
        /// The capsule.
        path: String,
        /// The replacing mod.
        r#mod: String,
        /// The mods whose entries were discarded.
        earlier: Vec<String>,
    },
}

impl Conflict {
    /// The mods this conflict names.
    #[must_use]
    pub fn mods(&self) -> Vec<&str> {
        match self {
            Self::Overwrite { mods, .. } => mods.iter().map(String::as_str).collect(),
            Self::FileSkipped {
                r#mod,
                existing_from,
                ..
            } => std::iter::once(r#mod.as_str())
                .chain(existing_from.as_deref())
                .collect(),
            Self::ShadowDropped { r#mod, earlier, .. }
            | Self::OverrideDropped { r#mod, earlier, .. } => vec![r#mod, earlier],
            Self::ShadowKept { r#mod, earlier, .. } => std::iter::once(r#mod.as_str())
                .chain(earlier.as_deref())
                .collect(),
            Self::OverrideType { r#mod, .. } | Self::ModRimShadow { r#mod, .. } => vec![r#mod],
            Self::CapsuleReplaced { r#mod, earlier, .. } => std::iter::once(r#mod.as_str())
                .chain(earlier.iter().map(String::as_str))
                .collect(),
            Self::PatchesLost {
                r#mod, lost_from, ..
            } => std::iter::once(r#mod.as_str())
                .chain(lost_from.iter().map(String::as_str))
                .collect(),
        }
    }
}

/// The result of resolving a mod set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// One report per enabled mod, in order.
    pub mods: Vec<ModReport>,
    /// Conflicts in the order found (overwrites last, by path).
    pub conflicts: Vec<Conflict>,
}

impl Plan {
    /// The mods that make a strict apply refuse.
    #[must_use]
    pub fn refusals(&self) -> Vec<&ModReport> {
        self.mods.iter().filter(|m| m.blocks_apply()).collect()
    }
}

/// The mod-set fingerprint (decision 10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModSetFingerprint {
    /// SHA-256 of the inputs, hex.
    pub sha256: String,
    /// Its first 16 characters: the folder name under `mods/resolved/`.
    pub id: String,
}

/// One enabled mod as the fingerprint sees it. Names are not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FingerprintMod {
    /// Archive or folder SHA-256.
    pub sha256: String,
    /// Chosen options.
    pub options: Vec<String>,
    /// SHA-256 of the recipe file, when there is one (recipes come later).
    pub recipe: Option<String>,
    /// The shadowing switch, which changes the result.
    pub strict_shadowing: bool,
}

/// The mod-set fingerprint over the base digest, the enabled mods in order
/// and [`PATCHER_VERSION`].
#[must_use]
pub fn modset_fingerprint(base_digest: &str, mods: &[FingerprintMod]) -> ModSetFingerprint {
    let mut text = format!("cotoroid mod set v1\nbase {base_digest}\npatcher {PATCHER_VERSION}\n");
    for m in mods {
        let options = serde_json::to_string(&m.options).unwrap_or_default();
        text.push_str(&format!(
            "mod {} options {options} recipe {} strict {}\n",
            m.sha256,
            m.recipe.as_deref().unwrap_or("-"),
            u8::from(m.strict_shadowing)
        ));
    }
    let sha256 = hex(&Sha256::digest(text.as_bytes()));
    ModSetFingerprint {
        id: sha256.chars().take(16).collect(),
        sha256,
    }
}

/// The base install digest: the manifest `<manifest_root>/<base folder
/// name>.sha256` when there is one (as the asset cache uses), else the
/// listing digest of the virtual install.
///
/// # Errors
///
/// An unreadable manifest.
pub fn base_digest(vfs: &VirtualInstall, manifest_root: Option<&Path>) -> std::io::Result<String> {
    if let Some((root, name)) = manifest_root.zip(vfs.base_root().file_name()) {
        let file = format!("{}.sha256", name.to_string_lossy());
        let path = root.join(&file);
        if path.is_file() {
            let bytes = fs::read(&path)?;
            return Ok(format!("manifest:{file}:{}", hex(&Sha256::digest(&bytes))));
        }
    }
    Ok(vfs.stat_digest())
}

/// Resolves the mods onto the virtual install.
pub fn resolve(vfs: &mut VirtualInstall, mods: &[ActiveMod]) -> Plan {
    resolve_with(vfs, mods, None)
}

/// [`resolve`] that reports "Applying <name> (n of N)" and stops before the
/// next mod when `progress` is cancelled (the plan then lists only the mods
/// done; the caller must treat it as cancelled).
pub fn resolve_with(
    vfs: &mut VirtualInstall,
    mods: &[ActiveMod],
    progress: Option<&Progress>,
) -> Plan {
    resolve_for(vfs, mods, progress, GameId::K1)
}

/// [`resolve_with`] for the game being modded (ADR-0064): a TSLPatcher mod
/// whose `LookupGameNumber` names the other game is refused.
pub fn resolve_for(
    vfs: &mut VirtualInstall,
    mods: &[ActiveMod],
    progress: Option<&Progress>,
    game: GameId,
) -> Plan {
    if let Some(p) = progress {
        p.begin(Phase::Applying, mods.len() as u64);
    }
    let base_game = BaseGame::new(vfs.base_root());
    let mut engine = Engine {
        vfs,
        game,
        base_game,
        names: mods.iter().map(|m| m.name.clone()).collect(),
        strict: mods.iter().map(|m| m.strict_shadowing).collect(),
        writers: BTreeMap::new(),
        patched_by: BTreeMap::new(),
        conflicts: Vec::new(),
    };
    let mut reports = Vec::new();
    for (i, m) in mods.iter().enumerate() {
        if let Some(p) = progress {
            if p.is_cancelled() {
                break;
            }
            p.item(Phase::Applying, &m.name, 0);
        }
        let mut report = ModReport {
            position: i + 1,
            name: m.name.clone(),
            kind: m
                .detection
                .as_ref()
                .map_or("-", |d| d.kind.label())
                .to_owned(),
            status: ModStatus::Applied,
            namespaces: Vec::new(),
            ops: 0,
            skips: 0,
            warnings: 0,
            errors: 0,
            conflicts: 0,
            log: PatchLog::default(),
        };
        match (&m.root, &m.detection) {
            (Some(root), Some(det)) => match &det.kind {
                ModKind::Loose { groups } => {
                    engine.apply_loose(i, root, det, groups, &m.options, &mut report)
                }
                ModKind::Patcher {
                    namespaces, single, ..
                } => {
                    engine.apply_patcher(i, root, namespaces, *single, &m.options, &mut report);
                }
                ModKind::Unknown { reason } => {
                    report.status = ModStatus::Refused(reason.clone());
                }
            },
            _ => {
                report.status = ModStatus::Missing;
                report.log.warning(
                    ListKind::Config,
                    None,
                    "the mod is missing from the mods folder; it is not applied",
                );
            }
        }
        report.ops = report.log.applied;
        report.skips = report.log.skipped;
        report.warnings = report.log.warnings();
        report.errors = report.log.errors();
        if report.status == ModStatus::Applied && report.errors > 0 {
            report.status = ModStatus::Errors;
        }
        reports.push(report);
        if let Some(p) = progress {
            p.finish_item();
        }
    }
    let mut conflicts = std::mem::take(&mut engine.conflicts);
    for (path, writers) in &engine.writers {
        let distinct: BTreeSet<usize> = writers.iter().copied().collect();
        if distinct.len() > 1 {
            conflicts.push(Conflict::Overwrite {
                path: path.clone(),
                mods: writers.iter().map(|&w| engine.names[w].clone()).collect(),
            });
        }
    }
    // Lost edits are usually an order mistake: list them first.
    conflicts.sort_by_key(|c| !matches!(c, Conflict::PatchesLost { .. }));
    for r in &mut reports {
        r.conflicts = conflicts
            .iter()
            .filter(|c| c.mods().contains(&r.name.as_str()))
            .count();
    }
    Plan {
        mods: reports,
        conflicts,
    }
}

/// Where a loose file goes in an install of `game`.
fn loose_dest(path: &str, dest: Destination, game: GameId) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts.last().copied().unwrap_or(path);
    match dest {
        Destination::GameRoot => name.to_owned(),
        Destination::Modules => format!("modules/{name}"),
        Destination::Override => format!("override/{name}"),
        Destination::StreamWaves => {
            let at = parts
                .iter()
                .rposition(|c| {
                    crate::detect::VOICE_FOLDERS
                        .iter()
                        .any(|v| c.eq_ignore_ascii_case(v))
                })
                .unwrap_or(parts.len().saturating_sub(1));
            format!("{}/{}", game.traits().voice_dir, parts[at + 1..].join("/"))
        }
    }
}

/// Finds a mod file by case-insensitive path below the tree top: the ini's
/// folder, then `folder`, then `file` (both may hold `\`, `.` and `..`, but
/// never leave the tree top).
fn resolve_source(
    index: &BTreeMap<String, String>,
    mod_path: &str,
    folder: &str,
    file: &str,
) -> Option<String> {
    let mut parts: Vec<String> = mod_path
        .split('/')
        .filter(|p| !p.is_empty())
        .map(str::to_lowercase)
        .collect();
    for p in folder.split(['/', '\\']).chain(file.split(['/', '\\'])) {
        let p = p.trim();
        if p.is_empty() || p == "." {
            continue;
        }
        if p == ".." {
            parts.pop()?;
        } else {
            parts.push(p.to_lowercase());
        }
    }
    index.get(&parts.join("/")).cloned()
}

enum JobKind<'c> {
    Install,
    Tlk(&'c TlkMods),
    TwoDa(&'c crate::patcher::model::TwoDaMods),
    Gff(&'c crate::patcher::model::GffMods),
    Compile,
    Hack(&'c crate::patcher::model::HackEntry),
    Ssf(&'c crate::patcher::model::SsfMods),
}

struct Job<'c> {
    list: ListKind,
    target: PatchTarget,
    kind: JobKind<'c>,
}

enum Input {
    ModFile(PathBuf),
    Bytes(Vec<u8>),
}

struct ModCtx<'a> {
    root: &'a Path,
    index: &'a BTreeMap<String, String>,
    mod_path: &'a str,
}

struct Engine<'v> {
    vfs: &'v mut VirtualInstall,
    /// The game being modded.
    game: GameId,
    /// The base game's KEY/BIF, for `#include` sources of `[CompileList]` scripts.
    base_game: BaseGame,
    names: Vec<String>,
    strict: Vec<bool>,
    /// Path → the mods that wrote it, in order (consecutive repeats merged).
    writers: BTreeMap<String, Vec<usize>>,
    /// Path → the mods whose edits (TLK, 2DA, GFF, SSF patches) it holds;
    /// cleared by a whole-file write, which discards them.
    patched_by: BTreeMap<String, BTreeSet<usize>>,
    conflicts: Vec<Conflict>,
}

impl Engine<'_> {
    /// `ModificationsNSS.patch_resource`: compiles one `[CompileList]`
    /// script. The source is the prepared (token-replaced) copy of the mod's
    /// top-level script when there is one, else the file found by the target,
    /// with its tokens replaced. Includes resolve from the mod's prepared
    /// scripts, then the virtual install's Override, then the base game.
    fn compile_script(
        &self,
        sourcefile: &str,
        raw: &[u8],
        memory: &PatcherMemory,
        prepared: Option<&PreparedScripts>,
    ) -> Result<Vec<u8>, PatchError> {
        let empty = PreparedScripts::from_scripts(std::iter::empty());
        let scripts = prepared.unwrap_or(&empty);
        let stem = sourcefile
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(sourcefile)
            .to_ascii_lowercase();
        let stem = stem.strip_suffix(".nss").unwrap_or(&stem).to_owned();
        let source = match scripts.get(&stem) {
            Some(s) => s.bytes.clone(),
            None => substitute_tokens(raw, memory, sourcefile)
                .map_err(|e| PatchError::Apply(e.to_string()))?,
        };
        let resolver = ModIncludeResolver::new(scripts, Some(&*self.vfs), Some(&self.base_game));
        let nwscript = nwscript_for(&resolver).map_err(|e| PatchError::Apply(e.to_string()))?;
        let options = cotoroid_nsc::Options { name: stem };
        cotoroid_nsc::compile(&source, &resolver, &nwscript, &options)
            .map_err(|e| PatchError::Apply(format!("compile failed: {e}")))
    }

    fn record(&mut self, path: String, i: usize) {
        let w = self.writers.entry(path).or_default();
        if w.last() != Some(&i) {
            w.push(i);
        }
    }

    fn last_writer(&self, path: &str) -> Option<usize> {
        self.writers.get(path).and_then(|w| w.last().copied())
    }

    /// Writes a whole file, applying format shadowing and noting a capsule
    /// replaced wholesale.
    fn write_file(
        &mut self,
        i: usize,
        path: &str,
        content: Content,
        list: ListKind,
        log: &mut PatchLog,
    ) -> Result<(), crate::vfs::VfsError> {
        let key = normalize(path)?;
        let ext = extension(&key).to_ascii_lowercase();
        if key.starts_with("override/") && TEXTURE_EXTENSIONS.contains(&ext.as_str()) {
            let stem = &key[..key.len() - ext.len() - 1];
            for other in TEXTURE_EXTENSIONS.iter().filter(|e| **e != ext) {
                let other_path = format!("{stem}.{other}");
                if !self.vfs.exists(&other_path) {
                    continue;
                }
                match self.last_writer(&other_path) {
                    Some(j) if j == i => {}
                    Some(j) if !self.strict[i] => {
                        self.vfs.delete(&other_path)?;
                        log.warning(
                            list,
                            Some(&key),
                            format!(
                                "dropped {other_path} from {} (later mod wins)",
                                self.names[j]
                            ),
                        );
                        self.conflicts.push(Conflict::ShadowDropped {
                            dropped: other_path,
                            by: key.clone(),
                            r#mod: self.names[i].clone(),
                            earlier: self.names[j].clone(),
                        });
                    }
                    earlier => {
                        let because = if earlier.is_some() {
                            KeptBecause::Strict
                        } else {
                            KeptBecause::BaseFile
                        };
                        log.warning(
                            list,
                            Some(&key),
                            format!("{other_path} is kept and shadows it in the game's order"),
                        );
                        self.conflicts.push(Conflict::ShadowKept {
                            kept: other_path,
                            by: key.clone(),
                            r#mod: self.names[i].clone(),
                            earlier: earlier.map(|j| self.names[j].clone()),
                            because,
                        });
                    }
                }
            }
        }
        if is_capsule_path(&key) {
            let prefix = format!("{key}/");
            let earlier: BTreeSet<String> = self
                .writers
                .range(prefix.clone()..)
                .take_while(|(p, _)| p.starts_with(&prefix))
                .flat_map(|(_, w)| w.iter().copied())
                .filter(|&w| w != i)
                .map(|w| self.names[w].clone())
                .collect();
            if !earlier.is_empty() {
                log.warning(list, Some(&key), "replaces a capsule earlier mods patched");
                self.conflicts.push(Conflict::CapsuleReplaced {
                    path: key.clone(),
                    r#mod: self.names[i].clone(),
                    earlier: earlier.into_iter().collect(),
                });
            }
        }
        self.vfs.write_content(&key, content)?;
        self.record(key, i);
        Ok(())
    }

    fn apply_loose(
        &mut self,
        i: usize,
        root: &Path,
        det: &Detection,
        groups: &[LooseGroup],
        options: &[String],
        report: &mut ModReport,
    ) {
        let log = &mut report.log;
        for g in groups {
            let on = det.options.is_empty() || g.id.is_empty() || options.contains(&g.id);
            if !on {
                continue;
            }
            for f in &g.files {
                let dest = loose_dest(&f.path, f.dest, self.game);
                let content = match VirtualInstall::external(&root.join(&f.path)) {
                    Ok(c) => c,
                    Err(e) => {
                        log.error(ListKind::Loose, Some(&f.path), e.to_string());
                        continue;
                    }
                };
                self.track_edits(i, &dest, true, ListKind::Loose, log);
                match self.write_file(i, &dest, content, ListKind::Loose, log) {
                    Ok(()) => log.applied += 1,
                    Err(e) => log.error(ListKind::Loose, Some(&f.path), e.to_string()),
                }
            }
        }
    }

    fn apply_patcher(
        &mut self,
        i: usize,
        root: &Path,
        namespaces: &[Namespace],
        single: bool,
        options: &[String],
        report: &mut ModReport,
    ) {
        let chosen: Vec<&Namespace> = namespaces
            .iter()
            .filter(|ns| single || options.contains(&ns.id))
            .collect();
        if chosen.is_empty() {
            report
                .log
                .warning(ListKind::Config, None, "no option chosen; nothing to apply");
            return;
        }
        let mut configs: Vec<(&Namespace, PatcherConfig)> = Vec::new();
        for ns in chosen {
            report.namespaces.push(ns.id.clone());
            let bytes = match fs::read(root.join(&ns.ini)) {
                Ok(b) => b,
                Err(e) => {
                    report
                        .log
                        .error(ListKind::Config, Some(&ns.ini), format!("cannot read: {e}"));
                    continue;
                }
            };
            let cfg = read_config_bytes(&bytes);
            for n in &cfg.notes {
                report.log.note(ListKind::Config, Some(&ns.ini), n.clone());
            }
            for w in &cfg.warnings {
                report
                    .log
                    .warning(ListKind::Config, Some(&ns.ini), w.clone());
            }
            for e in &cfg.errors {
                report.log.error(ListKind::Config, Some(&ns.ini), e.clone());
            }
            // TSLPatcher uses the number only to find the game folder, so it counts
            // only with LookupGameFolder=1; otherwise it is template leftover.
            if let Some(n) = cfg
                .settings
                .game_number
                .filter(|_| cfg.settings.lookup_game_folder)
            {
                let names = if n == 2 { GameId::K2 } else { GameId::K1 };
                if names != self.game {
                    report.log.error(
                        ListKind::Config,
                        Some(&ns.ini),
                        format!(
                            "LookupGameNumber={n} names {}, but the game being modded is {}; this mod is not for it",
                            names.title(),
                            self.game.title()
                        ),
                    );
                }
            }
            configs.push((ns, cfg));
        }
        if report.log.errors() > 0 {
            report.status =
                ModStatus::Refused("its changes.ini cannot be used; nothing was applied".into());
            return;
        }
        let index: BTreeMap<String, String> = match crate::detect::walk_files(root) {
            Ok(files) => files.into_iter().map(|f| (f.to_lowercase(), f)).collect(),
            Err(e) => {
                report.log.error(ListKind::Config, None, e.to_string());
                return;
            }
        };
        for (ns, cfg) in &configs {
            let mod_path = ns.ini.rsplit_once('/').map_or("", |(d, _)| d);
            let ctx = ModCtx {
                root,
                index: &index,
                mod_path,
            };
            self.run_namespace(i, &ctx, cfg, &mut report.log);
        }
    }

    /// `ModInstaller.install` for one namespace.
    fn run_namespace(
        &mut self,
        i: usize,
        ctx: &ModCtx<'_>,
        cfg: &PatcherConfig,
        log: &mut PatchLog,
    ) {
        let mut memory = PatcherMemory::default();
        for (k, files) in cfg.settings.required_files.iter().enumerate() {
            for f in files {
                if !self.vfs.exists(&format!("override/{f}")) {
                    let msg = cfg
                        .settings
                        .required_messages
                        .get(k)
                        .map(|m| m.trim())
                        .filter(|m| !m.is_empty())
                        .unwrap_or("cannot install - missing a required mod");
                    log.error(
                        ListKind::Config,
                        Some(f),
                        format!("required file override/{f} is missing: {msg}"),
                    );
                    return;
                }
            }
        }
        let mut jobs: Vec<Job<'_>> = cfg
            .install_list
            .iter()
            .map(|f| Job {
                list: ListKind::Install,
                target: f.target.clone(),
                kind: JobKind::Install,
            })
            .collect();
        if let Some(tlk) = &cfg.tlk {
            jobs.push(Job {
                list: ListKind::Tlk,
                target: tlk.target.clone(),
                kind: JobKind::Tlk(tlk),
            });
            if self.vfs.exists("dialogf.tlk") {
                let mut target = tlk.target.clone();
                if resolve_source(ctx.index, ctx.mod_path, "", &tlk.sourcefile_f).is_some() {
                    target.sourcefile.clone_from(&tlk.sourcefile_f);
                }
                target.saveas = "dialogf.tlk".to_owned();
                jobs.push(Job {
                    list: ListKind::Tlk,
                    target,
                    kind: JobKind::Tlk(tlk),
                });
            }
        }
        jobs.extend(cfg.twoda.iter().map(|m| Job {
            list: ListKind::TwoDa,
            target: m.target.clone(),
            kind: JobKind::TwoDa(m),
        }));
        jobs.extend(cfg.gff.iter().map(|m| Job {
            list: ListKind::Gff,
            target: m.target.clone(),
            kind: JobKind::Gff(m),
        }));
        // HoloPatcher runs [CompileList] after GFF and before [HACKList]
        // (TSLPatcher itself ran it after [HACKList]).
        jobs.extend(cfg.compile.iter().map(|m| Job {
            list: ListKind::Compile,
            target: m.target.clone(),
            kind: JobKind::Compile,
        }));
        jobs.extend(cfg.hack.iter().map(|m| Job {
            list: ListKind::Hack,
            target: m.target.clone(),
            kind: JobKind::Hack(m),
        }));
        jobs.extend(cfg.ssf.iter().map(|m| Job {
            list: ListKind::Ssf,
            target: m.target.clone(),
            kind: JobKind::Ssf(m),
        }));
        // `_prepare_compilelist`: the mod's top-level scripts with their
        // tokens replaced, made once, just before the first compile, so the
        // TLK and 2DA steps have filled the memory. HoloPatcher also appends
        // the mod's nwscript.nss to the install list at this point, but after
        // that list has run, so it is never installed; neither is it here.
        let mut prepared: Option<PreparedScripts> = None;
        for job in &jobs {
            if matches!(job.kind, JobKind::Compile) && prepared.is_none() {
                let dir = ctx.root.join(ctx.mod_path);
                match PreparedScripts::prepare(&dir, &memory) {
                    Ok(p) => prepared = Some(p),
                    Err(e) => {
                        log.error(ListKind::Compile, None, e.to_string());
                        prepared = Some(PreparedScripts::from_scripts(std::iter::empty()));
                    }
                }
            }
            self.run_job(i, ctx, job, &mut memory, prepared.as_ref(), log);
        }
    }

    /// One patch: `handle_capsule_and_backup`, `should_patch`,
    /// `lookup_resource`, `patch_resource` and the write.
    #[allow(clippy::too_many_lines)]
    fn run_job(
        &mut self,
        i: usize,
        ctx: &ModCtx<'_>,
        job: &Job<'_>,
        memory: &mut PatcherMemory,
        prepared: Option<&PreparedScripts>,
        log: &mut PatchLog,
    ) {
        let t = &job.target;
        let list = job.list;
        let file = Some(t.sourcefile.as_str());
        let dest_norm = normalize(&t.destination).ok();
        let capsule = dest_norm.as_deref().is_some_and(is_capsule_path);

        // Where the result goes, and whether it exists already.
        let (exists, cap, path) = if capsule {
            let cap = dest_norm.clone().unwrap_or_default();
            let ext = extension(&cap).to_ascii_lowercase();
            if ext == "rim" && !RIM_WARNING_EXEMPT.contains(&module_root(&cap).as_str()) {
                log.warning(
                    list,
                    file,
                    format!("this mod patches the RIM file {cap}; patching RIMs is discouraged"),
                );
            }
            if !self.vfs.exists(&cap) {
                if ext == "mod" {
                    log.note(
                        list,
                        file,
                        format!(
                            "the module {cap} did not exist; building it from {}.rim and {}_s.rim",
                            module_root(&cap),
                            module_root(&cap)
                        ),
                    );
                    if let Err(e) = self.vfs.build_mod_from_rims(&cap) {
                        log.error(list, file, format!("failed to build module {cap}: {e}"));
                        return;
                    }
                } else {
                    log.error(
                        list,
                        file,
                        format!("the capsule {cap} did not exist; skipping the file"),
                    );
                    return;
                }
            }
            let (resref, res_type) = match resource_ident(&t.saveas) {
                Ok(r) => r,
                Err(e) => {
                    log.error(list, file, e.to_string());
                    return;
                }
            };
            match self.vfs.capsule_contains(&cap, &resref, res_type) {
                Ok(exists) => {
                    let entry = format!("{cap}/{resref}.{}", ext_of_type(res_type));
                    (exists, Some((cap, resref, res_type)), entry)
                }
                Err(e) => {
                    log.error(list, file, e.to_string());
                    return;
                }
            }
        } else {
            match normalize(&format!("{}/{}", t.destination, t.saveas)) {
                Ok(p) => (self.vfs.exists(&p), None, p),
                Err(e) => {
                    log.error(list, file, e.to_string());
                    return;
                }
            }
        };

        // `should_patch`.
        if t.replace_file && exists {
            log.note(list, file, format!("replacing the existing {path}"));
        } else if !t.skip_if_not_replace && !t.replace_file && exists {
            log.note(list, file, format!("patching the existing {path}"));
        } else if t.skip_if_not_replace && !t.replace_file && exists {
            log.note(
                list,
                file,
                format!("{path} already exists; skipping the file"),
            );
            log.skipped += 1;
            // An entry of a capsule installed wholesale belongs to that capsule's writer.
            let existing_from = self
                .last_writer(&path)
                .or_else(|| cap.as_ref().and_then(|(c, _, _)| self.last_writer(c)))
                .map(|w| self.names[w].clone());
            self.conflicts.push(Conflict::FileSkipped {
                path,
                r#mod: self.names[i].clone(),
                existing_from,
            });
            return;
        } else {
            log.note(list, file, format!("writing {path}"));
        }

        // `lookup_resource`.
        let input = if t.replace_file || !exists {
            match resolve_source(ctx.index, ctx.mod_path, &t.sourcefolder, &t.sourcefile) {
                Some(rel) => Input::ModFile(ctx.root.join(rel)),
                None => {
                    log.error(
                        list,
                        file,
                        format!("could not locate the resource to patch: {}", t.sourcefile),
                    );
                    return;
                }
            }
        } else {
            let read = match &cap {
                Some((c, r, ty)) => self.vfs.capsule_read(c, r, *ty),
                None => self.vfs.read(&path),
            };
            match read {
                Ok(Some(b)) => Input::Bytes(b),
                Ok(None) => {
                    log.error(
                        list,
                        file,
                        format!("could not locate the resource to patch: {path}"),
                    );
                    return;
                }
                Err(e) => {
                    log.error(list, file, e.to_string());
                    return;
                }
            }
        };

        // `patch_resource`.
        let content = match &job.kind {
            JobKind::Install => match input {
                Input::ModFile(p) => match VirtualInstall::external(&p) {
                    Ok(c) => c,
                    Err(e) => {
                        log.error(list, file, e.to_string());
                        return;
                    }
                },
                Input::Bytes(b) => self.vfs.put_blob(b),
            },
            kind => {
                let bytes = match input {
                    Input::Bytes(b) => b,
                    Input::ModFile(p) => match fs::read(&p) {
                        Ok(b) => b,
                        Err(e) => {
                            log.error(list, file, format!("cannot read {}: {e}", p.display()));
                            return;
                        }
                    },
                };
                if bytes.is_empty() {
                    log.note(list, file, format!("{} is empty", t.sourcefile));
                }
                let result = match kind {
                    JobKind::Tlk(tlk) => {
                        let mut load = |rel: &str| -> Result<Vec<u8>, PatchError> {
                            let found = resolve_source(ctx.index, ctx.mod_path, "", rel)
                                .ok_or_else(|| {
                                    PatchError::Apply(format!(
                                        "cannot find the source talk table {rel}"
                                    ))
                                })?;
                            fs::read(ctx.root.join(found))
                                .map_err(|e| PatchError::Apply(format!("cannot read {rel}: {e}")))
                        };
                        apply_tlk(tlk, &bytes, &mut load, memory, log)
                    }
                    JobKind::TwoDa(m) => apply_2da(m, &bytes, memory, log),
                    JobKind::Gff(m) => apply_gff(m, &bytes, memory, log),
                    JobKind::Compile => {
                        self.compile_script(&t.sourcefile, &bytes, memory, prepared)
                    }
                    JobKind::Hack(m) => apply_hack(&bytes, &m.edits, memory)
                        .inspect(|_| {
                            log.note(
                                list,
                                file,
                                format!("{} byte edit(s) applied", m.edits.len()),
                            );
                        })
                        .map_err(PatchError::from),
                    JobKind::Ssf(m) => apply_ssf(m, &bytes, memory, log),
                    JobKind::Install => Ok(bytes),
                };
                match result {
                    Ok(b) => self.vfs.put_blob(b),
                    Err(e) => {
                        log.error(list, file, format!("{path}: {e}"));
                        return;
                    }
                }
            }
        };

        // The write. An install, or a patch with `!ReplaceFile`, replaces the
        // whole file; any other patch edits what is there.
        let whole = matches!(job.kind, JobKind::Install) || t.replace_file;
        self.track_edits(i, &path, whole, list, log);
        let written = match cap {
            Some((c, resref, res_type)) => {
                self.drop_earlier_override(i, t, &path, list, log);
                self.override_type(i, t, &c, &path, list, log);
                self.modrim_shadow(i, &c, list, log);
                let r = self
                    .vfs
                    .capsule_write_content(&c, &resref, res_type, content);
                if r.is_ok() {
                    self.record(path.clone(), i);
                }
                r
            }
            None => self.write_file(i, &path, content, list, log),
        };
        match written {
            Ok(()) => log.applied += 1,
            Err(e) => log.error(list, file, e.to_string()),
        }
    }

    /// Keeps `patched_by` and reports a whole-file write that discards earlier
    /// mods' edits ([`Conflict::PatchesLost`]): usually an order mistake, such as
    /// a complete `dialog.tlk` placed after a mod that appended to it.
    fn track_edits(
        &mut self,
        i: usize,
        path: &str,
        whole: bool,
        list: ListKind,
        log: &mut PatchLog,
    ) {
        let Ok(key) = normalize(path) else {
            return;
        };
        if !whole {
            self.patched_by.entry(key).or_default().insert(i);
            return;
        }
        let Some(by) = self.patched_by.remove(&key) else {
            return;
        };
        let lost: Vec<String> = by
            .into_iter()
            .filter(|&j| j != i)
            .map(|j| self.names[j].clone())
            .collect();
        if lost.is_empty() {
            return;
        }
        log.warning(
            list,
            Some(&key),
            format!(
                "replaces {key} whole, losing the changes {} made to it (check the order)",
                lost.join(", ")
            ),
        );
        self.conflicts.push(Conflict::PatchesLost {
            path: key,
            r#mod: self.names[i].clone(),
            lost_from: lost,
        });
    }

    /// Decision 9, second rule: a later mod that writes a resource into a
    /// module beats an earlier mod's loose copy of it in Override, which the
    /// game would otherwise load first. The earlier copy is dropped and
    /// reported, unless the writing mod has `strict_shadowing`. A copy from the
    /// base install, or one this mod wrote itself, is left to `override_type`.
    fn drop_earlier_override(
        &mut self,
        i: usize,
        t: &PatchTarget,
        entry: &str,
        list: ListKind,
        log: &mut PatchLog,
    ) {
        let Ok(ov) = normalize(&format!("override/{}", t.saveas)) else {
            return;
        };
        if self.strict[i] || !self.vfs.exists(&ov) {
            return;
        }
        let Some(j) = self.last_writer(&ov) else {
            return;
        };
        if j == i {
            return;
        }
        if let Err(e) = self.vfs.delete(&ov) {
            log.error(
                list,
                Some(&t.sourcefile),
                format!("could not drop {ov}: {e}"),
            );
            return;
        }
        log.warning(
            list,
            Some(&t.sourcefile),
            format!(
                "dropped {ov} from {} (later mod wins over Override)",
                self.names[j]
            ),
        );
        self.conflicts.push(Conflict::OverrideDropped {
            dropped: ov,
            capsule_entry: entry.to_owned(),
            r#mod: self.names[i].clone(),
            earlier: self.names[j].clone(),
        });
    }

    /// `ModInstaller.handle_override_type`.
    fn override_type(
        &mut self,
        i: usize,
        t: &PatchTarget,
        cap: &str,
        entry: &str,
        list: ListKind,
        log: &mut PatchLog,
    ) {
        let Ok(ov) = normalize(&format!("override/{}", t.saveas)) else {
            return;
        };
        let action = match &t.override_type {
            OverrideType::Warn => "warn",
            OverrideType::Rename => "rename",
            OverrideType::Ignore | OverrideType::Other(_) => return,
        };
        if !self.vfs.exists(&ov) {
            return;
        }
        let mut renamed_to = None;
        if action == "rename" {
            let name = ov.rsplit('/').next().unwrap_or(&ov);
            let first = format!("override/old_{name}");
            let (stem, ext) = first
                .rsplit_once('.')
                .map_or((first.as_str(), ""), |(s, e)| (s, e));
            let mut target = first.clone();
            let mut n = 2;
            while self.vfs.exists(&target) {
                target = if ext.is_empty() {
                    format!("{stem} ({n})")
                } else {
                    format!("{stem} ({n}).{ext}")
                };
                n += 1;
            }
            match self.vfs.rename(&ov, &target) {
                Ok(()) => {
                    log.note(
                        list,
                        Some(&t.sourcefile),
                        format!("renamed {ov} to {target}"),
                    );
                    renamed_to = Some(target);
                }
                Err(e) => {
                    log.error(
                        list,
                        Some(&t.sourcefile),
                        format!("could not rename {ov}: {e}"),
                    );
                    return;
                }
            }
        } else {
            log.warning(
                list,
                Some(&t.sourcefile),
                format!("{ov} shadows this mod's change in {cap}"),
            );
        }
        self.conflicts.push(Conflict::OverrideType {
            capsule_entry: entry.to_owned(),
            override_path: ov,
            r#mod: self.names[i].clone(),
            action: action.to_owned(),
            renamed_to,
        });
    }

    /// The intent of `ModInstaller.handle_modrim_shadow`: a `.rim` patch is
    /// hidden by the module's `.mod`.
    fn modrim_shadow(&mut self, i: usize, cap: &str, list: ListKind, log: &mut PatchLog) {
        if !extension(cap).eq_ignore_ascii_case("rim") {
            return;
        }
        let dir = cap.rsplit_once('/').map_or("", |(d, _)| d);
        let module = if dir.is_empty() {
            format!("{}.mod", module_root(cap))
        } else {
            format!("{dir}/{}.mod", module_root(cap))
        };
        if self.vfs.exists(&module) {
            log.warning(
                list,
                None,
                format!("{cap} is patched, but the existing {module} is loaded instead"),
            );
            self.conflicts.push(Conflict::ModRimShadow {
                rim: cap.to_owned(),
                module,
                r#mod: self.names[i].clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_ignores_names_and_tracks_options_order_and_shadowing() {
        let m = |sha: &str, opts: &[&str]| FingerprintMod {
            sha256: sha.into(),
            options: opts.iter().map(|s| (*s).to_owned()).collect(),
            recipe: None,
            strict_shadowing: false,
        };
        let a = modset_fingerprint("base", &[m("aa", &["x"]), m("bb", &[])]);
        assert_eq!(
            a,
            modset_fingerprint("base", &[m("aa", &["x"]), m("bb", &[])])
        );
        assert_eq!(a.id.len(), 16);
        assert_ne!(
            a,
            modset_fingerprint("base", &[m("aa", &["y"]), m("bb", &[])])
        );
        assert_ne!(
            a,
            modset_fingerprint("base", &[m("bb", &[]), m("aa", &["x"])])
        );
        assert_ne!(
            a,
            modset_fingerprint("other", &[m("aa", &["x"]), m("bb", &[])])
        );
        let mut strict = m("bb", &[]);
        strict.strict_shadowing = true;
        assert_ne!(a, modset_fingerprint("base", &[m("aa", &["x"]), strict]));
    }

    #[test]
    fn loose_destinations() {
        assert_eq!(
            loose_dest("M/Override/sub/a.tga", Destination::Override, GameId::K1),
            "override/a.tga"
        );
        assert_eq!(
            loose_dest("M/dialog.tlk", Destination::GameRoot, GameId::K1),
            "dialog.tlk"
        );
        assert_eq!(
            loose_dest(
                "M/StreamWaves/x/y.wav",
                Destination::StreamWaves,
                GameId::K1
            ),
            "streamwaves/x/y.wav"
        );
        assert_eq!(
            loose_dest(
                "M/StreamVoice/x/y.wav",
                Destination::StreamWaves,
                GameId::K2
            ),
            "streamvoice/x/y.wav"
        );
        assert_eq!(
            loose_dest("M/a.mod", Destination::Modules, GameId::K1),
            "modules/a.mod"
        );
    }

    #[test]
    fn sources_resolve_case_insensitively_inside_the_tree() {
        let index: BTreeMap<String, String> =
            [("m/tslpatchdata/tex/a.tga", "M/tslpatchdata/Tex/A.tga")]
                .into_iter()
                .map(|(a, b)| (a.to_owned(), b.to_owned()))
                .collect();
        assert_eq!(
            resolve_source(&index, "M/tslpatchdata", "Tex", "a.TGA").as_deref(),
            Some("M/tslpatchdata/Tex/A.tga")
        );
        assert_eq!(
            resolve_source(&index, "M/tslpatchdata/x", "..\\tex", "a.tga").as_deref(),
            Some("M/tslpatchdata/Tex/A.tga")
        );
        assert_eq!(resolve_source(&index, "", "..", "a.tga"), None);
    }
}
