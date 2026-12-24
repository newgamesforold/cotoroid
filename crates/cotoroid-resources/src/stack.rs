// SPDX-License-Identifier: GPL-3.0-or-later

//! Building the layer stack from a content profile (spec section 7.1).
//!
//! # Plug-in points for archive-backed providers
//!
//! The engine here knows nothing about KEY, BIF, ERF or RIM bytes. Archive
//! support arrives through exactly one trait, [`ArchiveOpener`], which the
//! archive-provider glue (in this crate or the CLI, over `cotoroid-formats`
//! readers and [`crate::ArchiveProvider`]) implements:
//!
//! * [`ArchiveOpener::open_erf`] for `.mod` capsules, `lips/*.mod`,
//!   `patch.erf` and `swpc_tex_*.erf`;
//! * [`ArchiveOpener::open_rim`] for `modules/*.rim` and `rims/*.rim`;
//! * [`ArchiveOpener::open_chitin`] for `chitin.key` + BIFs.
//!
//! The real implementation is [`crate::FormatsArchiveOpener`];
//! [`crate::ResourceManager::open_profile`] uses it.
//!
//! Each returns [`ResourceProvider`](crate::ResourceProvider) objects that
//! already carry the right [`ProviderId`] and [`ProviderKind`] (the opener is
//! handed both). [`LayerStackBuilder::from_profile`] builds the directory-backed
//! layers itself (Override, streams, movies) and calls the opener for the rest;
//! with no opener the archive layers are left out and a
//! [`DiagnosticCode::LayerSkipped`] note is recorded per container that exists.
//!
//! Anything else can be injected with [`LayerStackBuilder::add_layer`] (any
//! provider, for any layer), so tests and tools can mix synthetic and real
//! providers without a profile at all.
//!
//! # The `k1-modded` profile's virtual install
//!
//! A profile with a mod set (ADR-0054) is read through its overlay instead
//! of the install root alone, with **no new layer and no change of order**
//! (the overlay amendment of ADR-0007):
//!
//! * the Override and stream folders are the base folder's files with the
//!   overlay applied ([`DirectoryProvider::scan_with_overlay`]);
//! * `modules/`, `lips/`, `rims/` and `texturepacks/` list the overlay's
//!   capsules beside (or instead of) the base's, so an overlay
//!   `modules/<m>.mod` takes part in the `.mod`-versus-RIM rule exactly as
//!   an installed file. A capsule the overlay holds as an entry list is
//!   served by [`OverlayCapsuleProvider`], one that is a whole file goes
//!   through the [`ArchiveOpener`] like any other;
//! * a path the overlay deletes is absent;
//! * overlay files where no layer reads are listed as
//!   [`DiagnosticCode::OverlayUnread`]; an overlay that would change
//!   `chitin.key` or `data/` is refused.
//!
//! Without a mod set every path below is the one it always was.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::directory::{DirScope, DirectoryProvider};
use crate::error::{Diagnostic, DiagnosticCode, ResourceError};
use crate::fixes::{FixSet, ScriptProvider, outcome_notes};
use crate::game::{GameId, GameTraits};
use crate::layout::{find_entry_ci, list_dir};
use crate::manager::{ResourceManager, SharedProvider};
use crate::overlay::{Node, Overlay, OverlayCapsuleProvider};
use crate::profile::ContentProfile;
use crate::provider::{ProviderId, ProviderKind, Result};
use crate::resref::ResRef;

/// Texture quality (profile option `texture_quality`, RL8). Selects exactly
/// one of the three quality packs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureQuality {
    /// `swpc_tex_tpa.erf`; numeric setting 2. The default.
    #[default]
    High,
    /// `swpc_tex_tpb.erf`; numeric setting 1.
    Medium,
    /// `swpc_tex_tpc.erf`; numeric setting 0.
    Low,
}

impl TextureQuality {
    /// All qualities, best first.
    pub const ALL: [TextureQuality; 3] = [Self::High, Self::Medium, Self::Low];

    /// The pack file name (lowercase).
    #[must_use]
    pub const fn pack_file_name(self) -> &'static str {
        match self {
            Self::High => "swpc_tex_tpa.erf",
            Self::Medium => "swpc_tex_tpb.erf",
            Self::Low => "swpc_tex_tpc.erf",
        }
    }

    /// Parses `high|medium|low` or the numeric setting `2|1|0`
    /// (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "high" | "2" => Some(Self::High),
            "medium" | "1" => Some(Self::Medium),
            "low" | "0" => Some(Self::Low),
            _ => None,
        }
    }
}

/// Typed profile options of the stack (ADR-0007 decision 6). Not part of
/// [`ContentProfile`]: the profile only selects the install root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackOptions {
    /// Quality pack (default High).
    pub texture_quality: TextureQuality,
    /// Which parts of `Override/` are indexed. `None` (the default) is the
    /// game's own rule ([`crate::GameTraits::override_scope`]): for KotOR I
    /// the top level and `Override/textures` (O2, ADR-0007 am. 2).
    pub override_scope: Option<DirScope>,
    /// Index `patch.erf` when the game does (default `true`, O4). KotOR II
    /// never indexes it ([`crate::GameTraits::patch_erf`], ADR-0064), so
    /// `true` means "as the game does".
    pub patch_erf: bool,
    /// Also include `rims/miniglobal.rim` and `rims/subglobal.rim` (default
    /// `false`, O8: only if probe P-RIMS shows unique keys).
    pub include_all_global_rims: bool,
    /// Apply the built-in Cotoroid Fixes (default `true`, ADR-0063): field
    /// fixes when a module is opened, pre-hook scripts at the end of layer 1.
    /// Off only for comparison runs against the unfixed content.
    pub content_fixes: bool,
}

impl Default for StackOptions {
    fn default() -> Self {
        Self {
            texture_quality: TextureQuality::High,
            override_scope: None,
            patch_erf: true,
            include_all_global_rims: false,
            content_fixes: true,
        }
    }
}

/// Opens archive containers as providers. Implemented by the
/// archive-provider glue over `cotoroid-formats`; see the module docs.
pub trait ArchiveOpener: std::fmt::Debug + Send + Sync {
    /// Opens an ERF-family container (`ERF `, `MOD `, `SAV ` signatures):
    /// `modules/*.mod`, `lips/*.mod`, `patch.erf`, `TexturePacks/*.erf`.
    /// The provider must report `id` and `kind` exactly as given.
    ///
    /// # Errors
    ///
    /// A malformed or unreadable container.
    fn open_erf(&self, id: ProviderId, kind: ProviderKind, path: &Path) -> Result<SharedProvider>;

    /// Opens a RIM container: `modules/*.rim`, `rims/*.rim`.
    ///
    /// # Errors
    ///
    /// A malformed or unreadable container.
    fn open_rim(&self, id: ProviderId, kind: ProviderKind, path: &Path) -> Result<SharedProvider>;

    /// Opens `chitin.key` and the BIFs it names (located relative to
    /// `game_root`, backslashes converted, matched case-insensitively). Returns
    /// one provider per BIF in **ascending BIF index** order, all of kind
    /// [`ProviderKind::Chitin`], with ids `chitin:<bif>`. Each provider holds
    /// the keys the KEY assigns to its BIF (every one of them, so `trace` shows
    /// a duplicate across BIFs as a shadowed candidate); inside one BIF a key
    /// listed twice resolves to the last key-table entry (O5;
    /// [`crate::EntryIndex`]). The stack builder reverses the order so later
    /// BIFs shadow earlier ones.
    ///
    /// # Errors
    ///
    /// A missing or malformed KEY, or a BIF named by the KEY that cannot be
    /// found (an error per RL11); BIFs in `data/` that the KEY does not name
    /// are ignored.
    fn open_chitin(&self, key_path: &Path, game_root: &Path) -> Result<Vec<SharedProvider>>;
}

/// The two module layers (2 and 3), as handed to
/// [`ResourceManager::set_module`].
#[derive(Debug, Clone, Default)]
pub struct ModuleProviders {
    /// Layer 2 members, highest first (`X.mod`, or `X_s.rim` then `X.rim`).
    pub capsules: Vec<SharedProvider>,
    /// Layer 3 members, highest first (`lips/X_loc.mod`).
    pub lips: Vec<SharedProvider>,
}

/// Notes from [`LayerStackBuilder::from_profile`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildReport {
    /// Skipped layers and other notes.
    pub diagnostics: Vec<Diagnostic>,
}

/// `rims/` files X loads, in ascending X priority (50 to 59). The layer lists
/// them highest first, i.e. reversed. The spec lists them in this order and
/// gives the priority range; the exact per-file priorities were not re-read, so
/// the order inside the layer is unobservable only if probe P-RIMS finds the
/// RIMs disjoint (O8).
const X_GLOBAL_RIMS: [&str; 10] = [
    "mainmenu",
    "mainmenudx",
    "legal",
    "legaldx",
    "global",
    "subglobaldx",
    "miniglobaldx",
    "globaldx",
    "chargen",
    "chargendx",
];

/// Extra RIMs added by [`StackOptions::include_all_global_rims`].
const EXTRA_GLOBAL_RIMS: [&str; 2] = ["miniglobal", "subglobal"];

/// The one global lips archive that is mounted, lowercase as
/// the directory index keys it.
const GLOBAL_LIPS_ARCHIVE: &str = "localization.mod";

/// Loose stream directories in precedence order (X: movies 103, music 102,
/// voice 101, sounds 100). The voice folder is the game's
/// ([`crate::GameTraits::voice_dir`]: `streamwaves` or `streamvoice`).
fn stream_dirs(traits: &GameTraits) -> [&'static str; 4] {
    ["movies", "streammusic", traits.voice_dir, "streamsounds"]
}

/// A container file found in one of the capsule folders.
#[derive(Debug, Clone)]
enum CapsuleFile {
    /// A file on disk (the base install's, or a whole overlay file), opened
    /// through the [`ArchiveOpener`].
    Path(PathBuf),
    /// An overlay capsule held as an entry list, at this game path.
    Entries(Arc<Overlay>, String),
    /// An overlay file that is a range inside another file: no opener can
    /// read it, and opening it is an error that says why.
    Unreadable(String),
}

/// Case-insensitive index of the files directly inside one directory.
#[derive(Debug, Clone, Default)]
struct DirIndex {
    /// Lowercased file name -> file.
    files: BTreeMap<String, CapsuleFile>,
}

impl DirIndex {
    fn scan(dir: &Path, diagnostics: &mut Vec<Diagnostic>) -> Result<Self> {
        let mut files: BTreeMap<String, CapsuleFile> = BTreeMap::new();
        let read =
            fs::read_dir(dir).map_err(|e| ResourceError::io(dir.display().to_string(), e))?;
        let mut entries = Vec::new();
        for entry in read {
            let entry = entry.map_err(|e| ResourceError::io(dir.display().to_string(), e))?;
            let file_type = entry
                .file_type()
                .map_err(|e| ResourceError::io(entry.path().display().to_string(), e))?;
            if !file_type.is_file() {
                continue; // directories, and symlinks (never followed)
            }
            if let Some(name) = entry.file_name().to_str() {
                entries.push((name.to_owned(), entry.path()));
            }
        }
        entries.sort();
        for (name, path) in entries {
            let lower = name.to_ascii_lowercase();
            if let std::collections::btree_map::Entry::Vacant(slot) = files.entry(lower) {
                slot.insert(CapsuleFile::Path(path));
            } else {
                diagnostics.push(Diagnostic::new(
                    DiagnosticCode::AmbiguousName,
                    format!(
                        "{}: `{name}` folds to an existing name; ignored",
                        dir.display()
                    ),
                ));
            }
        }
        Ok(Self { files })
    }

    /// Applies the overlay's files directly inside `game_dir`: a deletion
    /// removes the base file, anything else replaces or adds one.
    fn with_overlay(mut self, game_dir: &str, overlay: &Arc<Overlay>) -> Result<Self> {
        for (name, node) in overlay.under(game_dir) {
            if name.contains('/') {
                continue;
            }
            let file = match node {
                Node::Deleted => {
                    self.files.remove(name);
                    continue;
                }
                Node::File { content } if content.offset == 0 => {
                    CapsuleFile::Path(overlay.file_of(&content.source)?)
                }
                Node::File { content } => CapsuleFile::Unreadable(format!(
                    "{game_dir}/{name} is a range at offset {} inside another file; a capsule must be a whole file",
                    content.offset
                )),
                Node::Capsule { .. } => {
                    CapsuleFile::Entries(Arc::clone(overlay), format!("{game_dir}/{name}"))
                }
            };
            self.files.insert(name.to_owned(), file);
        }
        Ok(self)
    }

    fn get(&self, lower_name: &str) -> Option<&CapsuleFile> {
        self.files.get(lower_name)
    }
}

/// Opens a capsule file as a provider: an ERF-family or RIM container
/// through the opener, or an overlay entry list directly.
fn open_capsule(
    opener: &dyn ArchiveOpener,
    id: ProviderId,
    kind: ProviderKind,
    file: &CapsuleFile,
    rim: bool,
) -> Result<SharedProvider> {
    match file {
        CapsuleFile::Path(path) if rim => opener.open_rim(id, kind, path),
        CapsuleFile::Path(path) => opener.open_erf(id, kind, path),
        CapsuleFile::Entries(overlay, path) => match overlay.node(path) {
            Some(Node::Capsule { capsule }) => Ok(Arc::new(OverlayCapsuleProvider::new(
                id,
                kind,
                Arc::clone(overlay),
                capsule,
            ))),
            _ => Err(ResourceError::ModSet(format!(
                "{path} is no longer a capsule in the overlay"
            ))),
        },
        CapsuleFile::Unreadable(why) => Err(ResourceError::ModSet(why.clone())),
    }
}

/// What a manager keeps from the install so that it can switch module and
/// texture quality later by name.
#[derive(Debug, Clone)]
pub struct ProfileSource {
    root: PathBuf,
    opener: Option<Arc<dyn ArchiveOpener>>,
    modules: DirIndex,
    lips: DirIndex,
    texturepacks: DirIndex,
    /// The Cotoroid Fixes applied when a module is opened (ADR-0063).
    fixes: Option<Arc<FixSet>>,
    /// The pre-hook scripts the fixes compile (ADR-0063).
    scripts: Option<Arc<ScriptProvider>>,
    /// Whether a module's `X_dlg.erf` is one of its capsules (KotOR II,
    /// ADR-0064).
    module_dlg_erf: bool,
    /// Whether the base RIM outranks `_s.rim` (KotOR II).
    module_rim_before_s_rim: bool,
    /// The game the profile belongs to (ADR-0064).
    game: GameId,
}

impl ProfileSource {
    pub(crate) const fn game(&self) -> GameId {
        self.game
    }

    pub(crate) fn module_names(&self) -> Vec<ResRef> {
        let mut names = BTreeSet::new();
        for file in self.modules.files.keys() {
            let stem = if let Some(s) = file.strip_suffix(".mod") {
                Some(s)
            } else {
                file.strip_suffix(".rim").filter(|s| !s.ends_with("_s"))
            };
            if let Some(Ok(r)) = stem.map(ResRef::new) {
                names.insert(r);
            }
        }
        names.into_iter().collect()
    }

    pub(crate) fn module_providers(
        &self,
        name: &ResRef,
    ) -> Result<(ModuleProviders, Vec<Diagnostic>)> {
        let opener = self.opener.as_ref().ok_or_else(|| {
            ResourceError::Unavailable("no ArchiveOpener: cannot open module capsules".into())
        })?;
        let opener = opener.as_ref();
        let lower = name.to_string_lossy().into_owned();
        let mut notes = Vec::new();
        let mut capsules: Vec<SharedProvider> = Vec::new();
        let mod_name = format!("{lower}.mod");
        if let Some(file) = self.modules.get(&mod_name) {
            // RL3/RL6: the .mod replaces the RIM pair.
            capsules.push(open_capsule(
                opener,
                ProviderId::new(format!("module:{mod_name}")),
                ProviderKind::ModuleCapsule,
                file,
                false,
            )?);
        } else {
            let rim_name = format!("{lower}.rim");
            let rim_file = self
                .modules
                .get(&rim_name)
                .ok_or(ResourceError::ModuleNotFound(*name))?;
            let s_name = format!("{lower}_s.rim");
            let s_cap = if let Some(file) = self.modules.get(&s_name) {
                Some(open_capsule(
                    opener,
                    ProviderId::new(format!("module:{s_name}")),
                    ProviderKind::ModuleCapsule,
                    file,
                    true,
                )?)
            } else {
                notes.push(Diagnostic::new(
                    DiagnosticCode::MissingOptional,
                    format!("module `{lower}`: {s_name} is absent"),
                ));
                None
            };
            let rim_cap = open_capsule(
                opener,
                ProviderId::new(format!("module:{rim_name}")),
                ProviderKind::ModuleCapsule,
                rim_file,
                true,
            )?;
            // RL4: KotOR I puts `_s.rim` above the base RIM; KotOR II puts the
            // base RIM first.
            if self.module_rim_before_s_rim {
                capsules.push(rim_cap);
                capsules.extend(s_cap);
            } else {
                capsules.extend(s_cap);
                capsules.push(rim_cap);
            }
            // KotOR II keeps a module's conversations in `X_dlg.erf`, last
            // among the stock capsules. Only this branch reads it: a `.mod`
            // replaces it too (ADR-0007 amendment 5).
            let dlg_name = format!("{lower}_dlg.erf");
            if self.module_dlg_erf
                && let Some(file) = self.modules.get(&dlg_name)
            {
                capsules.push(open_capsule(
                    opener,
                    ProviderId::new(format!("module:{dlg_name}")),
                    ProviderKind::ModuleCapsule,
                    file,
                    false,
                )?);
            }
        }
        if let Some(fixes) = &self.fixes {
            // ADR-0063: the module's field fixes, in front of its capsules.
            let (fixed, outcomes) = fixes.patch_module(&lower, &capsules, self.scripts.as_deref());
            notes.extend(outcome_notes(&lower, &outcomes));
            if let Some(p) = fixed {
                capsules.insert(0, p);
            }
        }
        let mut lips = Vec::new();
        let loc_name = format!("{lower}_loc.mod");
        if let Some(file) = self.lips.get(&loc_name) {
            lips.push(open_capsule(
                opener,
                ProviderId::new(format!("lips:{loc_name}")),
                ProviderKind::ModuleLips,
                file,
                false,
            )?);
        }
        Ok((ModuleProviders { capsules, lips }, notes))
    }

    pub(crate) fn quality_pack(&self, quality: TextureQuality) -> Result<Vec<SharedProvider>> {
        let opener = self.opener.as_ref().ok_or_else(|| {
            ResourceError::Unavailable("no ArchiveOpener: cannot open texture packs".into())
        })?;
        open_quality_pack(&self.texturepacks, opener.as_ref(), quality)
    }

    /// The install root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// The overlay a profile reads through, if any (ADR-0054). A `k1-modded`
/// profile without a mod set is an error that names `cotoroid mods apply`.
fn profile_overlay(profile: &ContentProfile) -> Result<Option<Arc<Overlay>>> {
    match &profile.mod_set {
        Some(set) => set.overlay().map(Some),
        None if profile.id.is_modded() => Err(ResourceError::ModSet(format!(
            "the {} profile has no mod set: run `cotoroid mods apply`",
            profile.id
        ))),
        None => Ok(None),
    }
}

/// Folders of the game root the stack reads, besides the root files
/// `patch.erf`, `chitin.key` and `dialog.tlk` (read by the profile accessor).
/// The stream folders come from [`stream_dirs`].
const READ_DIRS: [&str; 5] = ["override", "modules", "lips", "rims", "texturepacks"];

/// Checks what the overlay touches: a change to `chitin.key` or `data/` is
/// refused (the stack reads them from the base install only), and files
/// where no layer reads are listed.
fn check_overlay_paths(
    overlay: &Overlay,
    traits: &GameTraits,
    report: &mut BuildReport,
) -> Result<()> {
    for (path, node) in &overlay.index().files {
        let top = path.split('/').next().unwrap_or(path);
        if path == "chitin.key" || (top == "data" && path.contains('/')) {
            return Err(ResourceError::ModSet(format!(
                "the applied mod set changes `{path}`; the key and BIF files are read from the base install only"
            )));
        }
        let read = (path == "patch.erf" && traits.patch_erf)
            || path == "dialog.tlk"
            || (path.contains('/')
                && (READ_DIRS.contains(&top) || stream_dirs(traits).contains(&top)));
        if !read && !matches!(node, Node::Deleted) {
            report.diagnostics.push(Diagnostic::new(
                DiagnosticCode::OverlayUnread,
                format!("overlay file `{path}` lies where no layer reads"),
            ));
        }
    }
    Ok(())
}

/// Assembles the layers of a [`ResourceManager`].
#[derive(Debug, Default)]
pub struct LayerStackBuilder {
    layers: BTreeMap<ProviderKind, Vec<SharedProvider>>,
    source: Option<ProfileSource>,
    quality: TextureQuality,
}

impl LayerStackBuilder {
    /// An empty builder, for tests and tools that supply every provider.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a provider to the layer of its own kind, below the members
    /// already added (call order is precedence order inside a layer).
    pub fn add(&mut self, provider: SharedProvider) -> &mut Self {
        self.layers
            .entry(provider.kind())
            .or_default()
            .push(provider);
        self
    }

    /// Replaces a whole layer with the given providers (highest first). This is
    /// the injection point for archive providers built outside the opener.
    ///
    /// # Errors
    ///
    /// [`ResourceError::WrongLayer`] when a provider's kind is not `kind`.
    pub fn add_layer(
        &mut self,
        kind: ProviderKind,
        providers: Vec<SharedProvider>,
    ) -> Result<&mut Self> {
        for p in &providers {
            if p.kind() != kind {
                return Err(ResourceError::WrongLayer {
                    id: p.id().to_string(),
                    actual: p.kind(),
                    expected: kind,
                });
            }
        }
        self.layers.insert(kind, providers);
        Ok(self)
    }

    /// Builds the layers a profile install can provide.
    ///
    /// * Directory-backed layers are built here: `Override/` (scope per
    ///   `options.override_scope`, else the game's), `movies`, `streammusic`,
    ///   the game's voice folder, `streamsounds` (recursive).
    /// * Archive layers (global lips, `patch.erf`, both texture packs,
    ///   `rims/*.rim`, chitin) are opened through `opener`. Without an opener
    ///   they are left out and noted in the report. With an opener, a missing
    ///   `chitin.key` is an error; every other container is optional (spec 7.1).
    /// * No module is loaded; call [`ResourceManager::set_module_by_name`].
    /// * A profile with a mod set is read through its overlay, in the same
    ///   layers and order (see the module docs).
    ///
    /// Directory names and file names are found case-insensitively under
    /// `profile.install_root`. The profile id plays no role in precedence: it
    /// selects the install root (ADR-0007 decision 5) and, for `k1-modded`, the
    /// overlay.
    ///
    /// # Errors
    ///
    /// I/O errors, a missing `chitin.key` when archives are enabled, any
    /// error from the opener, and for `k1-modded` a mod set that is not applied
    /// or cannot be read ([`ResourceError::ModSet`]).
    pub fn from_profile(
        profile: &ContentProfile,
        options: StackOptions,
        opener: Option<Arc<dyn ArchiveOpener>>,
    ) -> Result<(Self, BuildReport)> {
        let overlay = profile_overlay(profile)?;
        let traits = profile.game().traits();
        let root = profile.install_root.as_path();
        let entries =
            list_dir(root).map_err(|e| ResourceError::io(root.display().to_string(), e))?;
        let dir = |name: &str| find_entry_ci(&entries, name, true).map(|e| root.join(&e.name));
        let file = |name: &str| find_entry_ci(&entries, name, false).map(|e| root.join(&e.name));
        let mut report = BuildReport::default();
        let mut builder = Self {
            quality: options.texture_quality,
            ..Self::default()
        };
        if let Some(ov) = &overlay {
            check_overlay_paths(ov, traits, &mut report)?;
        }
        // A directory layer: the base folder, or the base folder with the
        // overlay applied when the overlay or the base has it.
        let scan_dir = |id: String, kind: ProviderKind, name: &str, scope: DirScope| {
            let base = dir(name);
            match &overlay {
                None => base
                    .map(|path| DirectoryProvider::scan(id, kind, &path, scope))
                    .transpose(),
                Some(ov) if base.is_some() || ov.under(name).next().is_some() => {
                    let root_dir = base.clone().unwrap_or_else(|| root.join(name));
                    DirectoryProvider::scan_with_overlay(
                        id,
                        kind,
                        &root_dir,
                        base.as_deref(),
                        name,
                        scope,
                        ov,
                    )
                    .map(Some)
                }
                Some(_) => Ok(None),
            }
        };

        // Layer 1: Override.
        if let Some(p) = scan_dir(
            "override".to_owned(),
            ProviderKind::Override,
            "override",
            options.override_scope.unwrap_or(traits.override_scope),
        )? {
            builder.add(Arc::new(p));
        }

        // Layer 7: loose streams and movies.
        for name in stream_dirs(traits) {
            let id = if name == "movies" {
                "movies".to_owned()
            } else {
                format!("stream:{name}")
            };
            if let Some(p) = scan_dir(id, ProviderKind::Stream, name, DirScope::Recursive)? {
                builder.add(Arc::new(p));
            }
        }

        let mut index = |name: &str| -> Result<DirIndex> {
            let base = match dir(name) {
                Some(p) => DirIndex::scan(&p, &mut report.diagnostics)?,
                None => DirIndex::default(),
            };
            match &overlay {
                Some(ov) => base.with_overlay(name, ov),
                None => Ok(base),
            }
        };
        let modules = index("modules")?;
        let lips = index("lips")?;
        let rims = index("rims")?;
        let texturepacks = index("texturepacks")?;

        // Archive layers.
        let skipped = |report: &mut BuildReport, what: &str| {
            report.diagnostics.push(Diagnostic::new(
                DiagnosticCode::LayerSkipped,
                format!("{what}: no ArchiveOpener"),
            ));
        };
        let patch_file = if options.patch_erf && traits.patch_erf {
            let base = file("patch.erf").map(CapsuleFile::Path);
            match overlay
                .as_ref()
                .and_then(|ov| ov.node("patch.erf").map(|n| (ov, n)))
            {
                None => base,
                Some((_, Node::Deleted)) => None,
                Some((ov, Node::File { content })) if content.offset == 0 => {
                    Some(CapsuleFile::Path(ov.file_of(&content.source)?))
                }
                Some((_, Node::File { .. })) => Some(CapsuleFile::Unreadable(
                    "patch.erf is a range inside another file".into(),
                )),
                Some((ov, Node::Capsule { .. })) => {
                    Some(CapsuleFile::Entries(Arc::clone(ov), "patch.erf".into()))
                }
            }
        } else {
            None
        };
        match &opener {
            None => {
                if lips.files.keys().any(|n| n.ends_with(".mod")) {
                    skipped(&mut report, "global lips");
                }
                if patch_file.is_some() {
                    skipped(&mut report, "patch.erf");
                }
                if texturepacks
                    .get(options.texture_quality.pack_file_name())
                    .is_some()
                {
                    skipped(&mut report, "quality texture pack");
                }
                if texturepacks.get("swpc_tex_gui.erf").is_some() {
                    skipped(&mut report, "GUI texture pack");
                }
                if !rims.files.is_empty() {
                    skipped(&mut report, "global rims");
                }
                if file("chitin.key").is_some() {
                    skipped(&mut report, "chitin");
                }
            }
            Some(opener) => {
                let opener = opener.as_ref();
                // Layer 4: global lips. Only `localization.mod` is mounted; the other `lips/*.mod` archives are never opened, and a module
                // mounts its own `<module>_loc.mod` (layer 3).
                let mut global_lips = Vec::new();
                for (name, capsule) in &lips.files {
                    if name == GLOBAL_LIPS_ARCHIVE {
                        global_lips.push(open_capsule(
                            opener,
                            ProviderId::new(format!("lips:{name}")),
                            ProviderKind::GlobalLips,
                            capsule,
                            false,
                        )?);
                    }
                }
                if !global_lips.is_empty() {
                    builder.add_layer(ProviderKind::GlobalLips, global_lips)?;
                }

                // Layer 5: patch.erf.
                if let Some(capsule) = &patch_file {
                    builder.add(open_capsule(
                        opener,
                        ProviderId::new("patch.erf"),
                        ProviderKind::PatchErf,
                        capsule,
                        false,
                    )?);
                }

                // Layer 6: quality pack. Layer 8: GUI pack.
                for p in open_quality_pack(&texturepacks, opener, options.texture_quality)? {
                    builder.add(p);
                }
                if let Some(capsule) = texturepacks.get("swpc_tex_gui.erf") {
                    builder.add(open_capsule(
                        opener,
                        ProviderId::new("texturepack:swpc_tex_gui.erf"),
                        ProviderKind::TexturePackGui,
                        capsule,
                        false,
                    )?);
                }

                // Layer 9: global rims, X order (reversed: highest first).
                let mut order: Vec<&str> = X_GLOBAL_RIMS.iter().rev().copied().collect();
                if options.include_all_global_rims {
                    order.extend(EXTRA_GLOBAL_RIMS);
                }
                for name in order {
                    let file_name = format!("{name}.rim");
                    if let Some(capsule) = rims.get(&file_name) {
                        builder.add(open_capsule(
                            opener,
                            ProviderId::new(format!("rims:{file_name}")),
                            ProviderKind::GlobalRim,
                            capsule,
                            true,
                        )?);
                    }
                }

                // Layer 10: chitin. A missing chitin.key is an error.
                let key_path = file("chitin.key")
                    .ok_or_else(|| ResourceError::MissingRequired("chitin.key".into()))?;
                let mut bifs = opener.open_chitin(&key_path, root)?;
                bifs.reverse(); // later BIF index shadows earlier (O5)
                builder.add_layer(ProviderKind::Chitin, bifs)?;
            }
        }

        // ADR-0063: the pre-hook scripts, last in layer 1 (their names are
        // their own), compiled against this stack's nwscript.nss when first
        // asked for.
        let scripts = options.content_fixes.then(|| {
            let below: Vec<SharedProvider> = builder.layers.values().flatten().cloned().collect();
            let scripts = Arc::new(ScriptProvider::builtin(traits.game, below));
            let shared: SharedProvider = Arc::clone(&scripts) as SharedProvider;
            builder
                .layers
                .entry(ProviderKind::Override)
                .or_default()
                .push(shared);
            scripts
        });
        builder.source = Some(ProfileSource {
            root: root.to_path_buf(),
            opener,
            modules,
            lips,
            texturepacks,
            fixes: options.content_fixes.then(|| FixSet::builtin(traits.game)),
            scripts,
            module_dlg_erf: traits.module_dlg_erf,
            module_rim_before_s_rim: traits.module_rim_before_s_rim,
            game: traits.game,
        });
        Ok((builder, report))
    }

    /// Finishes the manager. No module is loaded.
    ///
    /// # Errors
    ///
    /// [`ResourceError::WrongLayer`] (cannot happen for layers added through
    /// this builder's checked methods).
    pub fn build(self) -> Result<ResourceManager> {
        let quality = self.quality;
        let manager = ResourceManager::from_layers(self.layers)?;
        Ok(match self.source {
            Some(source) => manager.with_source(source, quality),
            None => manager,
        })
    }
}

fn open_quality_pack(
    texturepacks: &DirIndex,
    opener: &dyn ArchiveOpener,
    quality: TextureQuality,
) -> Result<Vec<SharedProvider>> {
    let file = quality.pack_file_name();
    match texturepacks.get(file) {
        Some(capsule) => Ok(vec![open_capsule(
            opener,
            ProviderId::new(format!("texturepack:{file}")),
            ProviderKind::TexturePackQuality,
            capsule,
            false,
        )?]),
        None => Ok(Vec::new()),
    }
}
