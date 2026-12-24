// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid's mod manager.
//!
//! Phase M1: a [`ModManager`] scans the owner's mods folder ([`scan`]),
//! extracts new archives into the private cache ([`archive`]), recognises
//! what each mod is ([`detect`]) and reconciles the result with the owner's
//! mod list ([`reconcile`], [`list`]). [`ModManager::status`] never writes the
//! list; the edit functions do. The mods folder is never written to.
//!
//! Phase M2: [`ModManager::plan`] and [`ModManager::apply`] replay the
//! enabled mods onto a [`vfs::VirtualInstall`] over the vanilla install
//! ([`apply`], [`patcher`]).
//!
//! The mods folder is chosen in Cotoroid ([`ModManager::set_mods_root`],
//! stored in the mod list); the configuration key `mods_root` is the
//! fallback.
//!
//! This is not a simulation crate: it reads files and runs the system tar.

pub mod apply;
pub mod archive;
pub mod detect;
pub mod diff;
pub mod game_hint;
pub mod ini;
mod install;
pub mod list;
pub mod ops;
pub mod patcher;
pub mod progress;
pub mod readme;
pub mod reconcile;
pub mod scan;
pub mod scripts;
pub mod unpacker;
pub mod vfs;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use apply::{ActiveMod, FingerprintMod, ModSetFingerprint, Plan};
use archive::{ArchiveError, ExtractLimits, TarTool};
use detect::{Detection, ModKind, ModOption};
use list::{ModEntry, ModList};
use ops::Placement;
use progress::{Phase, Progress};
use reconcile::{Change, ObservedMod, needs_choice};
use scan::EntryKind;
use vfs::{VfsError, VirtualInstall};

/// Any error of the mod manager.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No mods folder has been chosen (neither in the mod list nor in the
    /// configuration). The Mods page asks for one.
    #[error(
        "no mods folder chosen: choose one with `cotoroid mods folder <path>` (or set `mods_root` in config/local.paths.toml)"
    )]
    NoModsFolder,
    /// The folder given to [`ModManager::set_mods_root`] is not a directory.
    #[error("{0} is not an existing folder")]
    NotAFolder(PathBuf),
    /// Scanning the folder.
    #[error(transparent)]
    Scan(#[from] scan::ScanError),
    /// The mod list file.
    #[error(transparent)]
    List(#[from] list::ListError),
    /// A list edit.
    #[error(transparent)]
    Op(#[from] ops::OpError),
    /// The virtual install.
    #[error(transparent)]
    Vfs(#[from] VfsError),
    /// Recording the applied set (`<cache_root>/mods/resolved/APPLIED`).
    #[error(transparent)]
    Applied(#[from] cotoroid_resources::ResourceError),
    /// I/O outside the other cases.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// The source given to [`ModManager::add_archive`] is neither a `.zip`,
    /// `.7z` or `.rar` file nor a folder.
    #[error("{0} is not a mod archive or folder")]
    NotAMod(PathBuf),
    /// The mods folder already holds a different mod of this name.
    #[error("the mods folder already has a different mod named {name:?}")]
    NameTaken {
        /// The clashing name.
        name: String,
    },
    /// The mod has no readable tree (missing, or refused).
    #[error("{0:?} has no readable tree")]
    NoTree(String),
    /// The job was cancelled; nothing was written.
    #[error("cancelled")]
    Cancelled,
    /// A strict apply found mods with errors.
    #[error(
        "apply refused: {} would not apply cleanly ({}); fix them, disable them, or apply with --partial",
        if .mods.len() == 1 { "1 mod".to_owned() } else { format!("{} mods", .mods.len()) },
        .mods.join(", ")
    )]
    Refused {
        /// The mods at fault.
        mods: Vec<String>,
        /// The plan, for display.
        plan: Box<Plan>,
    },
}

/// A status badge of one mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "badge", content = "detail", rename_all = "snake_case")]
pub enum Badge {
    /// First seen by the last rescan.
    New,
    /// Same name, new bytes.
    Updated,
    /// Gone from the mods folder.
    Missing,
    /// An exclusive choice is pending.
    NeedsChoice,
    /// Detection refused the mod (the reason).
    Refused(String),
    /// It looks made for the other game (why). A warning: the mod can still
    /// be enabled.
    OtherGame(String),
}

impl Badge {
    /// A short label for tables.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Updated => "Updated",
            Self::Missing => "Missing",
            Self::NeedsChoice => "Needs choice",
            Self::Refused(_) => "Refused",
            Self::OtherGame(_) => "Other game?",
        }
    }
}

/// One mod as shown to the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModView {
    /// 1-based position in the list.
    pub position: usize,
    /// The list entry.
    pub entry: ModEntry,
    /// What detection found; `None` for a missing mod.
    pub detection: Option<Detection>,
    /// Badges, in a fixed order.
    pub badges: Vec<Badge>,
    /// The top of the mod's tree (its extraction directory or its folder),
    /// which the readme paths are relative to; `None` for a missing or
    /// unreadable mod.
    #[serde(skip)]
    pub tree_top: Option<PathBuf>,
}

impl ModView {
    /// The options the mod offers now (empty when unknown).
    #[must_use]
    pub fn offered(&self) -> &[ModOption] {
        self.detection.as_ref().map_or(&[], |d| &d.options)
    }

    /// A short kind label (`-` when unknown).
    #[must_use]
    pub fn kind_label(&self) -> &'static str {
        self.detection.as_ref().map_or("-", |d| d.kind.label())
    }

    /// Number of readmes.
    #[must_use]
    pub fn readme_count(&self) -> usize {
        self.detection.as_ref().map_or(0, |d| d.readmes.len())
    }

    /// The text of one of this mod's readmes. `readme` must be one of the
    /// paths in the detection's readme list, so a caller cannot read other
    /// files through it.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when the readme is not listed, the mod has no readable
    /// tree, or the file cannot be read.
    pub fn readme_text(&self, readme: &str) -> Result<readme::ReadmeText, Error> {
        let fail = |message: &str| Error::Io {
            context: format!("readme {readme}"),
            source: std::io::Error::other(message.to_owned()),
        };
        let listed = self
            .detection
            .as_ref()
            .is_some_and(|d| d.readmes.iter().any(|r| r == readme));
        if !listed {
            return Err(fail("not a readme of this mod"));
        }
        let top = self
            .tree_top
            .as_ref()
            .ok_or_else(|| fail("the mod is not available"))?;
        readme::read(&top.join(readme)).map_err(|source| Error::Io {
            context: format!("cannot read readme {readme}"),
            source,
        })
    }
}

/// The result of a rescan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    /// The mods in list order.
    pub mods: Vec<ModView>,
    /// Top-level files of the mods folder that are not mods.
    pub ignored: Vec<String>,
    /// What the rescan changed against the stored list.
    pub changes: Vec<Change>,
    /// The mods refused only because this system has no tool for `.7z` and
    /// `.rar` archives ([`unpacker::advice`] says how to get it).
    pub needs_unpacker: Vec<String>,
}

/// What the Mods page needs on every refresh: the rescan and the fingerprint
/// of the set it would apply, without resolving anything.
#[derive(Debug, Clone)]
pub struct Overview {
    /// The rescan.
    pub status: Status,
    /// The mod-set fingerprint of the enabled mods as listed now.
    pub fingerprint: ModSetFingerprint,
}
/// Where the active mods folder came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderSource {
    /// Chosen in Cotoroid (stored in the mod list).
    ModList,
    /// The configuration key `mods_root`.
    Config,
}

/// The active mods folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModsFolder {
    /// The folder.
    pub path: PathBuf,
    /// Where it came from.
    pub source: FolderSource,
}

/// A resolved mod set (not saved).
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The virtual install with the overlay.
    pub vfs: VirtualInstall,
    /// What happened to each mod, and the conflicts.
    pub plan: Plan,
    /// The mod-set fingerprint.
    pub fingerprint: ModSetFingerprint,
    /// The base install digest that went into it.
    pub base_digest: String,
}

/// The outcome of [`ModManager::apply`].
#[derive(Debug, Clone)]
pub struct Applied {
    /// The resolved set.
    pub resolved: Resolved,
    /// The index written.
    pub index_path: PathBuf,
    /// `APPLIED`, which now names this set.
    pub applied_path: PathBuf,
}

/// The mod manager over a mods folder, a cache and a list file.
#[derive(Debug, Clone)]
pub struct ModManager {
    /// The configuration's `mods_root`, the fallback when the mod list
    /// names no folder.
    pub config_mods_root: Option<PathBuf>,
    /// The game's mods cache root (`ResolvedConfig::mods_cache_root`).
    pub cache_root: PathBuf,
    /// The game being modded (ADR-0064); `LookupGameNumber` is checked against it.
    pub game: cotoroid_resources::GameId,
    /// The mod list file.
    pub list_path: PathBuf,
    /// Extraction limits.
    pub limits: ExtractLimits,
    /// Where long jobs report their progress and read a cancel request
    /// (none: they run silently and cannot be cancelled).
    pub progress: Option<Arc<Progress>>,
    /// The outcome of looking for the archive tool, set by a test; `None`
    /// looks for it when the first archive needs it.
    unpacker: Option<Result<TarTool, String>>,
}

struct Snapshot {
    list: ModList,
    changes: Vec<Change>,
    ignored: Vec<String>,
    details: BTreeMap<String, Detection>,
    /// Tree top of each present mod (extraction directory or folder).
    roots: BTreeMap<String, PathBuf>,
    needs_unpacker: Vec<String>,
}

impl Snapshot {
    fn status(&self, game: cotoroid_resources::GameId) -> Status {
        let mods = self
            .list
            .mods
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let detection = if entry.missing {
                    None
                } else {
                    self.details.get(&entry.name).cloned()
                };
                let mut badges = Vec::new();
                let has = |f: &dyn Fn(&Change) -> bool| self.changes.iter().any(f);
                if has(&|c| matches!(c, Change::New { name, .. } if *name == entry.name)) {
                    badges.push(Badge::New);
                }
                if has(&|c| matches!(c, Change::Updated { name, .. } if *name == entry.name)) {
                    badges.push(Badge::Updated);
                }
                if entry.missing {
                    badges.push(Badge::Missing);
                }
                if let Some(d) = &detection {
                    if let ModKind::Unknown { reason } = &d.kind {
                        badges.push(Badge::Refused(reason.clone()));
                    } else if needs_choice(&d.options, &entry.options) {
                        badges.push(Badge::NeedsChoice);
                    }
                }
                if let Some(d) = &detection
                    && let Some(why) = game_hint::other_game(
                        &entry.name,
                        d,
                        self.roots.get(&entry.name).map(PathBuf::as_path),
                        game,
                    )
                {
                    badges.push(Badge::OtherGame(why));
                }
                ModView {
                    position: i + 1,
                    entry: entry.clone(),
                    detection,
                    badges,
                    tree_top: (!entry.missing)
                        .then(|| self.roots.get(&entry.name).cloned())
                        .flatten(),
                }
            })
            .collect();
        Status {
            mods,
            ignored: self.ignored.clone(),
            changes: self.changes.clone(),
            needs_unpacker: self.needs_unpacker.clone(),
        }
    }

    fn offered(&self, name: &str) -> Option<&[ModOption]> {
        let entry = self.list.mods.iter().find(|m| m.name == name)?;
        if entry.missing {
            return None;
        }
        self.details.get(name).map(|d| d.options.as_slice())
    }

    /// The enabled mods, in order, for the apply engine.
    fn active(&self) -> Vec<ActiveMod> {
        self.list
            .mods
            .iter()
            .filter(|e| e.enabled)
            .map(|e| ActiveMod {
                name: e.name.clone(),
                sha256: e.sha256.clone(),
                root: (!e.missing)
                    .then(|| self.roots.get(&e.name).cloned())
                    .flatten(),
                detection: (!e.missing)
                    .then(|| self.details.get(&e.name).cloned())
                    .flatten(),
                options: e.options.clone(),
                strict_shadowing: e.strict_shadowing,
            })
            .collect()
    }

    /// The fingerprint inputs: enabled mods present in the folder.
    fn fingerprint_mods(&self) -> Vec<FingerprintMod> {
        self.list
            .mods
            .iter()
            .filter(|e| e.enabled && !e.missing)
            .map(|e| FingerprintMod {
                sha256: e.sha256.clone(),
                options: e.options.clone(),
                recipe: None,
                strict_shadowing: e.strict_shadowing,
            })
            .collect()
    }
}

fn scan_err(e: scan::ScanError) -> Error {
    match e {
        scan::ScanError::Cancelled => Error::Cancelled,
        other => Error::Scan(other),
    }
}

fn refused(reason: String) -> Detection {
    Detection {
        root: String::new(),
        kind: ModKind::Unknown { reason },
        options: Vec::new(),
        readmes: Vec::new(),
    }
}

/// Resolves the active mods folder: the mod list's, else the configuration's.
fn folder_of(list: &ModList, config: Option<&Path>) -> Result<ModsFolder, Error> {
    if let Some(path) = &list.mods_root {
        return Ok(ModsFolder {
            path: path.clone(),
            source: FolderSource::ModList,
        });
    }
    config
        .map(|p| ModsFolder {
            path: p.to_path_buf(),
            source: FolderSource::Config,
        })
        .ok_or(Error::NoModsFolder)
}

impl ModManager {
    /// A manager with default limits. `config_mods_root` is the
    /// configuration's `mods_root`, used when the mod list names no folder.
    #[must_use]
    pub fn new(config_mods_root: Option<&Path>, cache_root: &Path, list_path: &Path) -> Self {
        Self {
            config_mods_root: config_mods_root.map(Path::to_path_buf),
            cache_root: cache_root.to_path_buf(),
            game: cotoroid_resources::GameId::K1,
            list_path: list_path.to_path_buf(),
            limits: ExtractLimits::default(),
            progress: None,
            unpacker: None,
        }
    }

    /// The same manager for `game`: its mods cache is `cache_root` (pass
    /// `ResolvedConfig::mods_cache_root(game)`), and a TSLPatcher mod for the
    /// other game is refused.
    #[must_use]
    pub const fn with_game(mut self, game: cotoroid_resources::GameId) -> Self {
        self.game = game;
        self
    }

    /// The active mods folder and where it came from.
    ///
    /// # Errors
    ///
    /// [`Error::NoModsFolder`] when none is chosen; an unreadable list.
    pub fn mods_folder(&self) -> Result<ModsFolder, Error> {
        folder_of(
            &ModList::load(&self.list_path)?,
            self.config_mods_root.as_deref(),
        )
    }

    fn snapshot(&self) -> Result<Snapshot, Error> {
        self.snapshot_from(ModList::load(&self.list_path)?)
    }

    fn snapshot_from(&self, stored: ModList) -> Result<Snapshot, Error> {
        let folder = folder_of(&stored, self.config_mods_root.as_deref())?;
        let progress = self.progress.as_deref();
        if let Some(p) = progress {
            p.begin(Phase::Listing, 0);
        }
        let found = scan::discover(&folder.path).map_err(scan_err)?;
        if let Some(p) = progress {
            p.begin(Phase::Checking, found.candidates.len() as u64);
        }
        let mut cache = scan::ScanCache::load(&self.cache_root);
        let mut tool = self.unpacker.clone();
        let mut needs_unpacker = Vec::new();
        let mut details = BTreeMap::new();
        let mut roots = BTreeMap::new();
        let mut observed = Vec::new();
        // One pass over the mods, each going through hashing, unpacking and
        // reading, so the count the page shows only ever goes up.
        for candidate in &found.candidates {
            if let Some(p) = progress {
                if p.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                p.item(Phase::Checking, &candidate.name, candidate.size);
            }
            let entry = cache.entry(candidate, progress).map_err(scan_err)?;
            if let Some(p) = progress {
                p.phase(match entry.kind {
                    EntryKind::Archive => Phase::Unpacking,
                    EntryKind::Folder => Phase::Reading,
                });
            }
            let read = match entry.kind {
                EntryKind::Folder => detect::detect(&entry.path)
                    .map(|d| (d, entry.path.clone()))
                    .map_err(|e| e.to_string()),
                EntryKind::Archive => {
                    match archive::extract_archive_with(
                        &entry.path,
                        &entry.sha256,
                        &self.cache_root,
                        self.limits,
                        progress,
                        &mut tool,
                    ) {
                        Err(ArchiveError::Cancelled) => return Err(Error::Cancelled),
                        Err(e @ ArchiveError::NoTool(_)) => {
                            needs_unpacker.push(entry.name.clone());
                            Err(e.to_string())
                        }
                        other => other.map_err(|e| e.to_string()).and_then(|dir| {
                            if let Some(p) = progress {
                                p.phase(Phase::Reading);
                            }
                            detect::detect(&dir)
                                .map(|d| (d, dir))
                                .map_err(|e| e.to_string())
                        }),
                    }
                }
            };
            let detection = match read {
                Ok((d, root)) => {
                    roots.insert(entry.name.clone(), root);
                    d
                }
                Err(reason) => refused(format!("cannot read the mod: {reason}")),
            };
            observed.push(ObservedMod {
                name: entry.name.clone(),
                sha256: entry.sha256.clone(),
                size: entry.size,
                mtime: entry.mtime,
                options: detection.options.clone(),
                refused: matches!(detection.kind, ModKind::Unknown { .. }),
            });
            details.insert(entry.name.clone(), detection);
            if let Some(p) = progress {
                p.finish_item();
            }
        }
        cache.save(&self.cache_root).map_err(scan_err)?;
        let reconciled = reconcile::reconcile(&stored, &observed);
        Ok(Snapshot {
            list: reconciled.list,
            changes: reconciled.changes,
            ignored: found.ignored,
            details,
            roots,
            needs_unpacker,
        })
    }

    /// Rescans and reconciles without writing the list.
    ///
    /// # Errors
    ///
    /// No mods folder chosen, or an unreadable mods folder or list file. A
    /// mod that cannot be extracted or recognised is reported as refused,
    /// not as an error.
    pub fn status(&self) -> Result<Status, Error> {
        Ok(self.snapshot()?.status(self.game))
    }

    /// [`ModManager::status`] plus the fingerprint of the enabled mods as
    /// listed, so a caller can tell whether the applied set is stale without
    /// resolving the mods. Writes nothing.
    ///
    /// # Errors
    ///
    /// As [`ModManager::status`]; an unreadable base install.
    pub fn overview(
        &self,
        base_root: &Path,
        manifest_root: Option<&Path>,
    ) -> Result<Overview, Error> {
        let snap = self.snapshot()?;
        if let Some(p) = self.progress.as_deref() {
            p.begin(Phase::Comparing, 0);
        }
        let vfs = VirtualInstall::open(base_root, &self.cache_root)?;
        let base_digest = apply::base_digest(&vfs, manifest_root).map_err(|source| Error::Io {
            context: "cannot read the base install manifest".into(),
            source,
        })?;
        let fingerprint = apply::modset_fingerprint(&base_digest, &snap.fingerprint_mods());
        Ok(Overview {
            status: snap.status(self.game),
            fingerprint,
        })
    }

    /// Writes the reconciled list, so the *New* and *Updated* badges of the
    /// last rescan are acknowledged (they last until the list is next
    /// written).
    ///
    /// # Errors
    ///
    /// As [`ModManager::status`]; I/O writing the list.
    pub fn acknowledge(&self) -> Result<Status, Error> {
        self.edit(|_, _| Ok(()))
    }

    fn edit<F>(&self, edit: F) -> Result<Status, Error>
    where
        F: FnOnce(&mut ModList, &Snapshot) -> Result<(), ops::OpError>,
    {
        let mut snap = self.snapshot()?;
        let mut list = snap.list.clone();
        edit(&mut list, &snap)?;
        list.save(&self.list_path)?;
        snap.list = list;
        // The edit wrote the whole reconciled list: the "since last view"
        // badges have been acknowledged.
        snap.changes.clear();
        Ok(snap.status(self.game))
    }

    /// Chooses the mods folder: checks that it is an existing directory,
    /// stores it as an absolute path in the mod list, rescans it and writes
    /// the reconciled list. Mods with the same bytes keep their place and
    /// options (by name, or as renamed by hash); the others are marked
    /// missing or new.
    ///
    /// # Errors
    ///
    /// [`Error::NotAFolder`], an unreadable folder, I/O.
    pub fn set_mods_root(&self, path: &Path) -> Result<Status, Error> {
        if !fs::metadata(path).is_ok_and(|m| m.is_dir()) {
            return Err(Error::NotAFolder(path.to_path_buf()));
        }
        let abs = std::path::absolute(path).map_err(|source| Error::Io {
            context: format!("cannot make {} absolute", path.display()),
            source,
        })?;
        let mut stored = ModList::load(&self.list_path)?;
        stored.mods_root = Some(abs);
        let mut snap = self.snapshot_from(stored)?;
        snap.list.save(&self.list_path)?;
        snap.changes.clear();
        Ok(snap.status(self.game))
    }

    /// Copies a `.zip`, `.7z` or `.rar` archive, or a folder (recursively),
    /// into the mods folder, creating the folder if needed. The copy keeps
    /// the source's file name, which is the mod's name in the list. A copy
    /// already there with the same bytes (SHA-256) is reused; a different one
    /// of the same name is [`Error::NameTaken`]. Writes no list; the new mod
    /// is "new" at the next scan. Returns the name the list knows the mod by.
    ///
    /// # Errors
    ///
    /// [`Error::NoModsFolder`], [`Error::NotAMod`], [`Error::NameTaken`], I/O.
    pub fn add_archive(&self, src: &Path) -> Result<String, Error> {
        let folder = self.mods_folder()?;
        let name = install::copy_into(src, &folder.path)?;
        let status = self.status()?;
        status
            .mods
            .iter()
            .find(|m| m.entry.name == name)
            .map(|m| m.entry.name.clone())
            .ok_or(Error::Op(ops::OpError::NotFound(name)))
    }

    /// The tree of a mod: its extraction directory (extracted now if it has
    /// not been yet) or its folder. Paths inside it, such as
    /// `tslpatchdata/changes.ini`, may sit under the detection's `root`.
    /// `name` is an exact name or a unique prefix. Writes no list.
    ///
    /// # Errors
    ///
    /// Name errors, [`Error::NoTree`], and those of [`ModManager::status`].
    pub fn mod_tree(&self, name: &str) -> Result<PathBuf, Error> {
        let snap = self.snapshot()?;
        let i = ops::resolve_name(&snap.list, name)?;
        let found = &snap.list.mods[i].name;
        snap.roots
            .get(found)
            .filter(|_| !snap.list.mods[i].missing)
            .cloned()
            .ok_or_else(|| Error::NoTree(found.clone()))
    }

    /// Moves a mod; writes the list.
    ///
    /// # Errors
    ///
    /// Name errors and I/O.
    pub fn move_mod(&self, name: &str, placement: Placement<'_>) -> Result<Status, Error> {
        self.edit(|list, _| ops::move_mod(list, name, placement))
    }

    /// Enables a mod; writes the list.
    ///
    /// # Errors
    ///
    /// Name errors, a pending choice, a missing mod, I/O.
    pub fn enable(&self, name: &str) -> Result<Status, Error> {
        self.edit(|list, snap| {
            let entry = list
                .mods
                .get(ops::resolve_name(list, name)?)
                .map(|m| m.name.clone());
            let offered = entry.as_deref().and_then(|n| snap.offered(n));
            ops::set_enabled(list, name, true, offered)
        })
    }

    /// Disables a mod; writes the list.
    ///
    /// # Errors
    ///
    /// Name errors and I/O.
    pub fn disable(&self, name: &str) -> Result<Status, Error> {
        self.edit(|list, _| ops::set_enabled(list, name, false, None))
    }

    /// Sets a mod's chosen options; writes the list.
    ///
    /// # Errors
    ///
    /// Name errors, invalid option sets, I/O.
    pub fn set_options(&self, name: &str, ids: &[String]) -> Result<Status, Error> {
        self.edit(|list, snap| {
            let entry = list
                .mods
                .get(ops::resolve_name(list, name)?)
                .map(|m| m.name.clone());
            let offered = entry.as_deref().and_then(|n| snap.offered(n));
            ops::set_options(list, name, ids, offered)
        })
    }

    /// Resolves the enabled mods onto `base_root` without saving anything
    /// (apart from the scan and extraction caches). `manifest_root` holds the
    /// base install's `.sha256` manifest, when there is one.
    ///
    /// # Errors
    ///
    /// No mods folder, an unreadable folder, list or base install. Problems
    /// of single mods are in the plan, not errors.
    pub fn plan(&self, base_root: &Path, manifest_root: Option<&Path>) -> Result<Resolved, Error> {
        let snap = self.snapshot()?;
        if let Some(p) = self.progress.as_deref() {
            p.begin(Phase::Opening, 0);
        }
        let mut vfs = VirtualInstall::open(base_root, &self.cache_root)?;
        let base_digest = apply::base_digest(&vfs, manifest_root).map_err(|source| Error::Io {
            context: "cannot read the base install manifest".into(),
            source,
        })?;
        let fingerprint = apply::modset_fingerprint(&base_digest, &snap.fingerprint_mods());
        let plan = apply::resolve_for(
            &mut vfs,
            &snap.active(),
            self.progress.as_deref(),
            self.game,
        );
        if self.progress.as_deref().is_some_and(Progress::is_cancelled) {
            return Err(Error::Cancelled);
        }
        Ok(Resolved {
            vfs,
            plan,
            fingerprint,
            base_digest,
        })
    }

    /// Resolves the enabled mods and writes the result to
    /// `<cache_root>/mods/resolved/<fingerprint id>/index.json` (with its
    /// blobs), then names the set in `<cache_root>/mods/resolved/APPLIED`, the
    /// set the `k1-modded` profile reads. Strict by default: refuses when any
    /// enabled mod has errors, unless `partial`.
    ///
    /// # Errors
    ///
    /// As [`ModManager::plan`], [`Error::Refused`], or I/O while writing.
    pub fn apply(
        &self,
        base_root: &Path,
        manifest_root: Option<&Path>,
        partial: bool,
    ) -> Result<Applied, Error> {
        let resolved = self.plan(base_root, manifest_root)?;
        let refusals: Vec<String> = resolved
            .plan
            .refusals()
            .iter()
            .map(|m| m.name.clone())
            .collect();
        if !partial && !refusals.is_empty() {
            return Err(Error::Refused {
                mods: refusals,
                plan: Box::new(resolved.plan),
            });
        }
        let dir = self
            .cache_root
            .join("mods")
            .join("resolved")
            .join(&resolved.fingerprint.id);
        if let Some(p) = self.progress.as_deref() {
            p.begin(Phase::Saving, 0);
        }
        let index_path =
            resolved
                .vfs
                .save_index(&dir, &resolved.fingerprint.sha256, &resolved.base_digest)?;
        // Only now does the `k1-modded` profile see the new set (ADR-0054
        // decision 11): the index and its blobs are complete first.
        let applied_path = cotoroid_resources::overlay::write_applied(
            &self.cache_root,
            &resolved.fingerprint.sha256,
        )?;
        Ok(Applied {
            resolved,
            index_path,
            applied_path,
        })
    }
}

#[cfg(test)]
mod tests;
