// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine-free part of the first-run setup and the Game files page
//! (ADR-0061, `specs/installer.md` sections 4 and 6): a controller over
//! `cotoroid-setup` that returns `serde_json::Value`s, which `setup_api.rs`
//! turns into Godot dictionaries. Tested here without Godot, with temp dirs, a
//! fake registry and `ShippedLayout::under`.
//!
//! Two jobs run on their own thread and are polled: adding a K1CP archive to
//! the mod manager (extraction can take a while) and the cache build. The K1CP
//! apply itself is the Mods page's job (`CotoroidMods.start_apply`), pointed at
//! this setup's `paths.toml`; the build here is the same converter call, for
//! the stored profile.
//!
//! Nothing here writes to the game folder. Every root (the data folder, the
//! registry, the environment, the drives) is injectable.

// The elapsed time of a job is shown to the player only; this is the frontend adapter.
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cotoroid_assets::AssetError;
use cotoroid_assets::convert::{BuildRequest, Converter, Progress, all_targets};
use cotoroid_mods::progress::{Phase, Progress as ModsProgress};
use cotoroid_resources::{
    GameId, ProfileId, ResourceManager, StackOptions, find_config_file, installed_config_file,
    process_env,
};
use cotoroid_setup::check::{InstallCheck, check_install, resolve_picked};
use cotoroid_setup::discover::{Candidate, FoundBy, discover, fixed_drives, normalize_path};
use cotoroid_setup::identify::{Identity, IdentityManifest, K1cpState, identify};
use cotoroid_setup::layout::ShippedLayout;
use cotoroid_setup::original_saves;
use cotoroid_setup::override_scan::{FileInfo, OverrideReport, scan_override};
use cotoroid_setup::registry::Registry;
use cotoroid_setup::saves_folders::separate_saves;
use cotoroid_setup::space::{estimate_cache_bytes, free_space};
use cotoroid_setup::stored::{
    Profile, Refresh, StoredInstall, read_install, read_install_for, refresh_with, write_all,
};
use serde_json::{Value, json};

use crate::game_files;
use crate::join_on_drop::JoinOnDrop;
use crate::session::resolve_config;

mod games;
mod patches;

/// Where the identity manifest is looked for, relative to a search root.
const IDENTITIES_RELATIVE: [&str; 2] = ["config", "install-identities.toml"];

/// About what the sounds of one game take, with room for a few hundred large
/// textures of mods.
const LIVE_BYTES: u64 = 1_000_000_000;

/// The same manifest as it was when the program was built, for a program that is
/// started where no file of it is found.
const BUILT_IN_IDENTITIES: &str = include_str!("../../../config/install-identities.toml");

/// How to start a controller.
#[derive(Debug, Clone, Default)]
pub struct SetupOptions {
    /// Keep every Cotoroid folder under this one instead of `%LOCALAPPDATA%`
    /// (the `--setup-root=` argument; tests and screenshots).
    pub layout_root: Option<PathBuf>,
    /// Treat the setup as needed whatever is configured (`--first-run`).
    pub force_first_run: bool,
    /// The Godot project folder, where a developer checkout's config is
    /// searched upward from.
    pub project_dir: PathBuf,
    /// An explicit identity manifest (else searched for, else the built-in one).
    pub identities: Option<PathBuf>,
    /// The patches' own installers do not run here but under Wine (Linux):
    /// Cotoroid applies K1CP and K2CP from their downloads (ADR-0061 amendments
    /// 11 and 12), and TSLRCM's installer gets the folder as Wine names it.
    pub patch_archives: bool,
}

/// What a job is doing, for [`SetupCtl::poll`].
#[derive(Debug, Default)]
struct Shared {
    /// `idle`, `running`, `done`, `failed` or `cancelled`.
    state: &'static str,
    /// `k1cp`, `build` or `import` (empty before the first job).
    kind: &'static str,
    step: String,
    message: String,
    result: Option<Value>,
    started: Option<Instant>,
    /// An import job: (1-based index, total, save name).
    import: Option<(usize, usize, String)>,
}

/// The registry, with a `Debug` of its own (the trait has none).
struct Reg(Box<dyn Registry + Send + Sync>);

impl std::fmt::Debug for Reg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Registry")
    }
}

/// The controller behind `CotoroidSetup`.
#[derive(Debug)]
pub struct SetupCtl {
    options: SetupOptions,
    layout: Option<ShippedLayout>,
    registry: Reg,
    env: BTreeMap<String, String>,
    drives: Vec<PathBuf>,
    manifest: IdentityManifest,
    manifest_note: String,
    candidates: Vec<Candidate>,
    /// KotOR II (ADR-0064): the candidates of the last scan and the stored install.
    candidates_k2: Vec<Candidate>,
    /// Shared with the job that applies K2CP, as `stored` is with K1CP's.
    stored_k2: Arc<Mutex<Option<StoredInstall>>>,
    /// A configuration file named by the caller (`--config=`); else searched for.
    explicit_config: Option<PathBuf>,
    stored: Arc<Mutex<Option<StoredInstall>>>,
    reason: String,
    saves_note: Option<String>,
    shared: Arc<Mutex<Shared>>,
    progress: Arc<Progress>,
    mods_progress: Arc<ModsProgress>,
    running: Arc<AtomicBool>,
    /// The thread of the last job, joined before the next job starts and when
    /// the controller goes: a job reports its end before its thread has left
    /// the extension's code, and Godot unloading the extension under it
    /// crashes the process (see `join_on_drop`).
    worker: Mutex<Option<JoinOnDrop<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Drop for SetupCtl {
    /// A controller that goes away stops its job, and waits for its thread.
    fn drop(&mut self) {
        self.cancel();
        self.join_worker();
    }
}

#[cfg(windows)]
fn real_registry() -> Box<dyn Registry + Send + Sync> {
    Box::new(cotoroid_setup::registry::WindowsRegistry)
}

#[cfg(not(windows))]
fn real_registry() -> Box<dyn Registry + Send + Sync> {
    Box::new(cotoroid_setup::registry::FakeRegistry::new())
}

impl SetupCtl {
    /// A controller on the real registry, environment and drives.
    #[must_use]
    pub fn new(options: SetupOptions) -> Self {
        Self::with_environment(options, real_registry(), process_env(), fixed_drives())
    }

    /// A controller with everything injected, for tests.
    #[must_use]
    pub fn with_environment(
        options: SetupOptions,
        registry: Box<dyn Registry + Send + Sync>,
        env: BTreeMap<String, String>,
        drives: Vec<PathBuf>,
    ) -> Self {
        let layout = match &options.layout_root {
            Some(root) => Some(ShippedLayout::under(root)),
            None => ShippedLayout::from_env(&env),
        };
        let (manifest, manifest_note) = read_manifest(&manifest_places(&options));
        let stored = layout.as_ref().and_then(|l| read_install(l).ok().flatten());
        let stored_k2 = layout
            .as_ref()
            .and_then(|l| read_install_for(l, GameId::K2).ok().flatten());
        Self {
            options,
            layout,
            registry: Reg(registry),
            env,
            drives,
            manifest,
            manifest_note,
            candidates: Vec::new(),
            candidates_k2: Vec::new(),
            stored_k2: Arc::new(Mutex::new(stored_k2)),
            explicit_config: None,
            stored: Arc::new(Mutex::new(stored)),
            reason: String::new(),
            saves_note: None,
            shared: Arc::new(Mutex::new(Shared {
                state: "idle",
                ..Shared::default()
            })),
            progress: Arc::new(Progress::new()),
            mods_progress: ModsProgress::new(),
            running: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
        }
    }

    fn layout(&self) -> Result<&ShippedLayout, String> {
        self.layout.as_ref().ok_or_else(|| {
            "Cotoroid's data folder cannot be found (check LOCALAPPDATA/USERPROFILE on Windows or HOME/XDG_* on Linux)".to_owned()
        })
    }

    fn stored(&self) -> Option<StoredInstall> {
        lock(&self.stored).clone()
    }

    fn stored_k2(&self) -> Option<StoredInstall> {
        lock(&self.stored_k2).clone()
    }

    /// Without an identity manifest nothing in a game folder is recognised, so what
    /// would be stored of its edition and patches is not known.
    fn require_manifest(&self) -> Result<(), String> {
        if self.manifest.is_empty() {
            return Err(format!(
                "The game's version and patches cannot be recognised. {}",
                self.manifest_note
            ));
        }
        Ok(())
    }

    fn require_stored(&self) -> Result<StoredInstall, String> {
        self.stored()
            .ok_or_else(|| "no game install has been chosen yet".to_owned())
    }

    /// The `paths.toml` the runtime reads for this setup (the Mods page and the
    /// world are pointed at it).
    ///
    /// # Errors
    ///
    /// The data folder cannot be found.
    pub fn paths_file(&self) -> Result<PathBuf, String> {
        Ok(self.layout()?.paths_file())
    }

    // ---- is setup needed? ----

    /// Whether the first-run screen must open. False in a developer checkout
    /// (a `config/local.paths.toml` upward from the project, or in the main
    /// checkout of its worktree) and when an installed `paths.toml` exists
    /// whose stored install still passes its check, or was found again (and
    /// re-recorded). True with `--first-run`. A source checkout without its own
    /// config file is set up like an installed copy (ADR-0061 amendment 9).
    pub fn needs_setup(&mut self) -> bool {
        self.reason.clear();
        if self.options.force_first_run {
            "forced by --first-run".clone_into(&mut self.reason);
            return true;
        }
        if find_config_file(&self.options.project_dir).is_some() {
            "developer checkout".clone_into(&mut self.reason);
            return false;
        }
        let Some(layout) = self.layout.clone() else {
            "no data folder".clone_into(&mut self.reason);
            return true;
        };
        let installed = match &self.options.layout_root {
            Some(_) => layout.paths_file().is_file(),
            None => installed_config_file(&self.env).is_some(),
        };
        if !installed {
            "no installed configuration".clone_into(&mut self.reason);
            return true;
        }
        // An updated copy may still keep KotOR I's saves straight in the saves
        // folder (ADR-0064 amendment 7). On a failure the old folder stays in
        // use, every save in it.
        self.saves_note = match separate_saves(&layout) {
            Ok(0) => None,
            Ok(n) => Some(format!(
                "moved {n} KotOR I save files to {}",
                layout.saves_dir.display()
            )),
            Err(e) => Some(format!(
                "KotOR I's saves stay in {}: {e}",
                layout.saves_parent().display()
            )),
        };
        match self.heal(&layout) {
            Some(why) => {
                self.reason = why;
                true
            }
            None => {
                "configured".clone_into(&mut self.reason);
                false
            }
        }
    }

    /// What the last [`Self::needs_setup`] did with saves of the older folder
    /// layout, for the log; `None` when there was nothing to move.
    #[must_use]
    pub fn saves_note(&self) -> Option<&str> {
        self.saves_note.as_deref()
    }

    /// Why the last [`Self::needs_setup`] answered as it did.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Re-checks the stored install; `Some(reason)` when the setup must run.
    fn heal(&mut self, layout: &ShippedLayout) -> Option<String> {
        let stored = match read_install(layout) {
            Ok(Some(s)) => s,
            // A hand-written paths.toml without a stored install: leave it be.
            Ok(None) => return None,
            Err(e) => return Some(format!("the stored install is unreadable: {e}")),
        };
        match refresh_with(
            &stored,
            &self.manifest,
            self.registry.0.as_ref(),
            &self.env,
            &self.drives,
        ) {
            Refresh::StillValid => None,
            Refresh::Moved(c) => self
                .record_candidate(&c, stored.profile == Profile::Modded)
                .err(),
            Refresh::Lost => Some("the game folder is gone and was not found again".to_owned()),
        }
    }

    // ---- requirements, scan, choose ----

    /// What the welcome page shows: platform facts and where things will go.
    /// The GPU is the front end's to report.
    #[must_use]
    pub fn requirements(&self) -> Value {
        let layout = self.layout.as_ref();
        let path = |p: &Path| p.to_string_lossy().into_owned();
        json!({
            "os": std::env::consts::OS,
            "supported_os": cfg!(any(windows, target_os = "linux")),
            "windows": cfg!(windows),
            "bits64": cfg!(target_pointer_width = "64"),
            "data_root": layout.map(|l| path(&l.data_root)),
            "saves_dir": layout.map(|l| path(&l.saves_parent())),
            "cache_root": layout.map(|l| path(&l.cache_root)),
            "identities_loaded": !self.manifest.is_empty(),
            "identities_note": self.manifest_note,
            "reason": self.reason,
        })
    }

    /// Discovers installs (in `specs/installer.md` section 3.1 order) and
    /// describes each: the check, the identity and K1CP state. The suggested
    /// one is K1CP found, then the newest K1CP, then discovery order.
    pub fn scan(&mut self) -> Value {
        self.candidates = discover(self.registry.0.as_ref(), &self.env, &self.drives);
        let rows: Vec<Value> = self.candidates.iter().map(|c| self.describe(c)).collect();
        let suggested = suggest(&self.candidates, &self.manifest);
        json!({
            "candidates": rows,
            "suggested": suggested.map_or(-1, |i| i64::try_from(i).unwrap_or(-1)),
        })
    }

    /// The folder the player picked: any folder at or inside the game folder.
    ///
    /// # Errors
    ///
    /// Nothing there looks like KotOR I, or the check fails (the message
    /// names the missing file).
    pub fn pick_folder(&mut self, picked: &Path) -> Result<Value, String> {
        let candidate = picked_candidate(picked)?;
        let row = self.describe(&candidate);
        let key = normalize_path(&candidate.path);
        self.candidates.retain(|c| normalize_path(&c.path) != key);
        self.candidates.push(candidate);
        Ok(row)
    }

    /// Chooses the install at `path` (one scanned, or picked) and writes the
    /// stored install and `paths.toml`.
    ///
    /// # Errors
    ///
    /// Not a usable install, no identity manifest, or the files cannot be written.
    pub fn choose(&mut self, path: &Path) -> Result<Value, String> {
        let key = normalize_path(path);
        let candidate = match self
            .candidates
            .iter()
            .find(|c| normalize_path(&c.path) == key)
        {
            Some(c) => c.clone(),
            None => picked_candidate(path)?,
        };
        check_install(&candidate.path).map_err(|e| e.to_string())?;
        // The same folder chosen again keeps the K1CP Cotoroid applied over it.
        let modded = self.stored().is_some_and(|s| {
            s.profile == Profile::Modded
                && normalize_path(&s.root) == normalize_path(&candidate.path)
        });
        self.record_candidate(&candidate, modded)?;
        // Nothing is converted for this choice yet: until its build clears the
        // mark (`built`, `rebuild_done`), the title asks for one before play.
        let stored = self.stored();
        if let Some(mut next) = stored {
            next.rebuild = true;
            write_all(&self.layout()?.clone(), &next).map_err(|e| e.to_string())?;
            *lock(&self.stored) = Some(next);
        }
        Ok(self.install_value())
    }

    /// Identifies `candidate` and writes the stored install for it. `k1-modded`
    /// keeps a K1CP applied through the mod manager. Without an identity manifest
    /// nothing is written.
    fn record_candidate(&mut self, candidate: &Candidate, modded: bool) -> Result<(), String> {
        self.require_manifest()?;
        let layout = self.layout()?.clone();
        let old = self.stored();
        let mut next = StoredInstall::from_candidate(candidate, &self.manifest, modded);
        // A build still to be done stays to be done.
        next.rebuild = old.as_ref().is_some_and(|o| o.rebuild);
        // A K1CP applied through the mod manager is not in the folder: keep its state.
        if let Some(old) = old.filter(|o| modded && o.profile == Profile::Modded)
            && !next.k1cp.is_present()
        {
            next.k1cp = old.k1cp;
        }
        write_all(&layout, &next).map_err(|e| e.to_string())?;
        *lock(&self.stored) = Some(next);
        Ok(())
    }

    fn install_value(&self) -> Value {
        let Some(s) = self.stored() else {
            return json!({ "chosen": false });
        };
        json!({
            "chosen": true,
            "root": s.root.to_string_lossy(),
            "found_by": found_by_value(&s.found_by),
            "found_by_text": found_by_text(&s.found_by),
            "edition": s.edition,
            "language_id": s.language_id,
            "language": s.language_id.map(language_name),
            "profile": s.profile.as_str(),
            "k1cp": k1cp_value(&s.k1cp),
            "paths_file": self.paths_file().ok().map(|p| p.to_string_lossy().into_owned()),
        })
    }

    /// The chosen install, as stored (`{chosen: false}` before a choice).
    #[must_use]
    pub fn install(&self) -> Value {
        self.install_value()
    }

    fn describe(&self, c: &Candidate) -> Value {
        let (check, id) = match check_install(&c.path) {
            Ok(ch) => (check_value(&ch), Some(identify(&c.path, &self.manifest))),
            Err(e) => (json!({ "ok": false, "error": e.to_string() }), None),
        };
        let identity = id.as_ref().map_or(Value::Null, identity_value);
        json!({
            "path": c.path.to_string_lossy(),
            "found_by": found_by_value(&c.found_by),
            "found_by_text": found_by_text(&c.found_by),
            "check": check,
            "identity": identity,
        })
    }

    // ---- the game folder's own mods ----

    /// Counts of what `override\` holds, for the first-run summary.
    ///
    /// # Errors
    ///
    /// No install chosen.
    pub fn override_summary(&self) -> Result<Value, String> {
        let s = self.require_stored()?;
        Ok(override_counts(&scan_override(&s.root)))
    }

    // ---- space ----

    /// Free space on the cache drive against the estimated cache size.
    ///
    /// # Errors
    ///
    /// No install chosen, or the install no longer passes its check.
    pub fn space(&self) -> Result<Value, String> {
        let s = self.require_stored()?;
        let layout = self.layout()?;
        let check = check_install(&s.root).map_err(|e| e.to_string())?;
        let estimate = estimate_bytes(&check);
        let free = free_space(&layout.cache_root);
        Ok(json!({
            "cache_root": layout.cache_root.to_string_lossy(),
            "free_bytes": free,
            "estimate_bytes": estimate,
            "enough": free.is_none_or(|f| f >= estimate),
            "known": free.is_some(),
        }))
    }

    /// The configuration in use when it is not setup's own, such as one that a
    /// tool names (`--config`): then nothing stored by the setup is what is played.
    fn other_config(&self) -> Result<Option<cotoroid_resources::ResolvedConfig>, String> {
        let Some(used) = &self.explicit_config else {
            return Ok(None);
        };
        let own = self.layout.as_ref().map(ShippedLayout::paths_file);
        if own.is_some_and(|own| normalize_path(&own) == normalize_path(used)) {
            return Ok(None);
        }
        self.resolve_for(None).map(Some)
    }

    /// Bytes under the cache folder (walks it; can take a second on a big one).
    ///
    /// # Errors
    ///
    /// The data folder cannot be found, or the configuration cannot be read.
    pub fn cache_size(&self) -> Result<Value, String> {
        let root = match self.other_config()? {
            Some(cfg) => cfg.cache_root,
            None => self.layout()?.cache_root.clone(),
        };
        Ok(json!({
            "cache_root": root.to_string_lossy(),
            "exists": root.is_dir(),
            "bytes": dir_bytes(&root),
        }))
    }

    // ---- game files page ----

    /// The Game files page: the install and how it was found, edition,
    /// language, K1CP, the cache location, and the files in `override\` that
    /// Cotoroid did not use, with a plain-text report (names, types and sizes,
    /// never contents).
    ///
    /// # Errors
    ///
    /// Neither a stored install nor a configuration file names a game folder.
    pub fn game_files(&self) -> Result<Value, String> {
        let Source {
            root,
            found_by,
            edition,
            language_id,
            k1cp,
            profile,
            cache_root,
            configured_by,
        } = self.source()?;
        let report = scan_override(&root);
        let text = report_text(edition.as_deref(), language_id, &k1cp, &profile, &report);
        Ok(json!({
            "root": root.to_string_lossy(),
            "found_by_text": found_by,
            "configured_by": configured_by,
            "edition": edition,
            "language_id": language_id,
            "language": language_id.map(language_name),
            "k1cp": k1cp,
            "profile": profile,
            "cache_root": cache_root.to_string_lossy(),
            "still_valid": check_install(&root).is_ok(),
            "override": override_counts(&report),
            "unused": unused_value(&report),
            "report": text,
        }))
    }

    /// What the page describes: the configuration file the caller named, else the
    /// stored install, else the configuration file a developer checkout reads.
    fn source(&self) -> Result<Source, String> {
        let other = self.other_config()?;
        if let (Some(s), Some(l), None) = (self.stored(), &self.layout, &other) {
            return Ok(Source {
                root: s.root.clone(),
                found_by: found_by_text(&s.found_by),
                edition: s.edition.clone(),
                language_id: s.language_id,
                k1cp: k1cp_model(&s, &self.manifest),
                profile: s.profile.as_str().to_owned(),
                cache_root: l.cache_root.clone(),
                configured_by: "the stored install".to_owned(),
            });
        }
        let named = other.is_some();
        let configured_by = if named {
            "a configuration file"
        } else {
            "a configuration file (a developer checkout)"
        };
        let cfg = match other {
            Some(cfg) => cfg,
            None => resolve_config(None, &self.options.project_dir, "").map_err(|e| e.0)?,
        };
        let root = if named {
            kotor_i_root(&cfg)
        } else {
            cfg.vanilla_reference.clone()
        };
        let id = identify(&root, &self.manifest);
        let model = json!({
            "state": if id.k1cp.is_present() { "found" } else { "missing" },
            "version": cfg.k1cp_version,
            "hotfix": cfg.k1cp_hotfix,
            "via": "configuration",
        });
        Ok(Source {
            root,
            found_by: "configuration file".to_owned(),
            edition: id.edition.or(cfg.edition.clone()),
            language_id: id.language_id,
            k1cp: model,
            profile: cfg.content_profile.as_str().to_owned(),
            cache_root: cfg.cache_root.clone(),
            configured_by: configured_by.to_owned(),
        })
    }

    /// Re-checks the stored install (finding it again if it moved), re-identifies
    /// it and re-records it; returns [`Self::game_files`]. A configuration that is
    /// not setup's own is only read again.
    ///
    /// # Errors
    ///
    /// No stored install, no identity manifest, or it is lost and was not found again.
    pub fn rescan(&mut self) -> Result<Value, String> {
        if self.other_config()?.is_some() {
            return self.game_files();
        }
        self.layout()?;
        let s = self.require_stored()?;
        let modded = s.profile == Profile::Modded;
        match refresh_with(
            &s,
            &self.manifest,
            self.registry.0.as_ref(),
            &self.env,
            &self.drives,
        ) {
            Refresh::StillValid => {
                let c = Candidate {
                    path: s.root.clone(),
                    found_by: s.found_by.clone(),
                };
                self.record_candidate(&c, modded)?;
            }
            Refresh::Moved(c) => self.record_candidate(&c, modded)?,
            Refresh::Lost => {
                return Err(format!(
                    "{} no longer passes the check and the game was not found again",
                    layout_free(&s.root)
                ));
            }
        }
        self.game_files()
    }

    // ---- the cache build job ----

    /// Starts the cache build for the stored profile on a worker thread.
    /// Resumes from what is already built; Cancel stops it between assets.
    ///
    /// # Errors
    ///
    /// No install chosen, or a job is already running.
    pub fn start_build(&self) -> Result<(), String> {
        let stored = self.require_stored()?;
        let paths = self.layout()?.paths_file();
        let search_from = self.options.project_dir.clone();
        let progress = Arc::clone(&self.progress);
        self.spawn("build", move |ctx| {
            ctx.step("Preparing the build");
            match build_profile(stored.game, &paths, &search_from, stored.profile, &progress) {
                Ok((note, encoder)) => ctx.finish_done(json!({ "note": note, "encoder": encoder })),
                Err(AssetError::Cancelled) => {
                    ctx.finish_cancelled("Cancelled. Building again continues where this stopped.");
                }
                Err(e) => ctx.finish_failed(format!("The build failed: {e}")),
            }
        })
    }

    // ---- importing the original saves ----

    /// Where the stored install's original saves are and what is in them, in
    /// the shape of `CotoroidSetup.original_saves()`:
    /// `{folders: [{path, source, exists}], saves: [{path, folder_name, name,
    /// area, module, time_played_seconds, kind, slot_number, readable, reason,
    /// import_name, imported}], notes}`. Read only. Locations are PROVISIONAL.
    ///
    /// # Errors
    ///
    /// No install chosen, or no data folder.
    pub fn original_saves(&self) -> Result<Value, String> {
        let (root, saves_dir) = match self.other_config()? {
            Some(cfg) => (kotor_i_root(&cfg), cfg.cotoroid_saves),
            None => (
                self.require_stored()?.root,
                self.layout()?.saves_dir.clone(),
            ),
        };
        let local = self.env.get("LOCALAPPDATA").map(PathBuf::from);
        let listing = original_saves::list_saves(&root, local.as_deref(), &saves_dir);
        serde_json::to_value(&listing).map_err(|e| e.to_string())
    }

    /// Imports the original saves in `paths` (folders of the listing) as
    /// Cotoroid saves, on the job thread (kind `import`). Never overwrites a
    /// save; one that exists is reported as skipped. Cancel stops between
    /// saves. The result is `{imported: [{path, name, file, not_applied}],
    /// failed: [{path, name, reason}], skipped: [{path, name, reason}]}`.
    ///
    /// # Errors
    ///
    /// No install chosen, or a job is already running.
    pub fn start_import(&self, paths: &[PathBuf]) -> Result<(), String> {
        let (root, paths_file) = match (self.other_config()?, &self.explicit_config) {
            (Some(cfg), Some(file)) => (kotor_i_root(&cfg), file.clone()),
            _ => (self.require_stored()?.root, self.layout()?.paths_file()),
        };
        let local = self.env.get("LOCALAPPDATA").map(PathBuf::from);
        let allowed: Vec<String> = original_saves::save_folders(&root, local.as_deref())
            .iter()
            .map(|f| normalize_path(&f.path))
            .collect();
        let paths = paths.to_vec();
        let progress = Arc::clone(&self.progress);
        self.spawn("import", move |ctx| {
            ctx.step("Preparing the import");
            // Only folders of this install's save locations are converted.
            let (ok, refused): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| {
                p.parent()
                    .is_some_and(|d| allowed.contains(&normalize_path(d)))
            });
            let cfg = match original_saves::resolve_paths(&paths_file) {
                Ok(c) => c,
                Err(e) => return ctx.finish_failed(format!("The import failed: {e}")),
            };
            let result = original_saves::import(
                &cfg,
                &ok,
                || progress.is_cancelled(),
                |p| ctx.import_progress(p.index, p.total, &p.name),
            );
            match result {
                Ok(mut report) => {
                    for p in refused {
                        report.failed.push(original_saves::NotImported {
                            name: p
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            path: p,
                            reason: "not an original save of this install".to_owned(),
                        });
                    }
                    let cancelled = report.cancelled;
                    let value = serde_json::to_value(&report).unwrap_or(Value::Null);
                    if cancelled {
                        ctx.finish_cancelled_with(
                            "Cancelled. Saves already imported are kept.",
                            value,
                        );
                    } else {
                        ctx.finish_done(value);
                    }
                }
                Err(e) => ctx.finish_failed(format!("The import failed: {e}")),
            }
        })
    }

    /// Asks the running job to stop.
    pub fn cancel(&self) {
        self.progress.cancel();
        self.mods_progress.cancel();
    }

    /// The job's state: `{state, kind, step, detail, done, total, fraction (0..1,
    /// -1 when unknown), indeterminate, elapsed_ms, message, result}`.
    #[must_use]
    pub fn poll(&self) -> Value {
        let s = lock(&self.shared);
        let running = s.state == "running";
        let elapsed_ms = s.started.map_or(0, |t| {
            u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
        });
        let mut step = s.step.clone();
        let (mut detail, mut done, mut total) = (String::new(), 0u64, 0u64);
        let (mut fraction, mut indeterminate) = (-1.0f64, false);
        if running && s.kind == "build" {
            done = self.progress.done() as u64;
            total = self.progress.total() as u64;
            step = self
                .progress
                .describe()
                .unwrap_or_else(|| "Preparing the build".to_owned());
            if total > 0 {
                #[allow(clippy::cast_precision_loss)]
                {
                    fraction = (done as f64 / total as f64).clamp(0.0, 1.0);
                }
            }
            indeterminate = total == 0;
            if self.progress.is_tidying() {
                crate::mods_ctl::TIDYING_DETAIL
            } else {
                "Assets already built for this content are reused"
            }
            .clone_into(&mut detail);
        } else if running && s.kind == "import" {
            if let Some((index, n, name)) = &s.import {
                step = format!("Importing {index} of {n}");
                detail.clone_from(name);
                done = (*index as u64).saturating_sub(1);
                total = *n as u64;
                #[allow(clippy::cast_precision_loss)]
                {
                    fraction = (done as f64 / total.max(1) as f64).clamp(0.0, 1.0);
                }
            } else {
                "Preparing the import".clone_into(&mut step);
                indeterminate = true;
            }
        } else if running && s.kind == "patch" {
            let snap = self.mods_progress.snapshot();
            if snap.phase != Phase::Idle {
                step = snap.step();
                detail = snap.detail();
                done = snap.done;
                total = snap.total;
                fraction = snap.fraction().unwrap_or(-1.0);
                indeterminate = snap.item_unknown() || snap.total == 0;
            }
        }
        json!({
            "state": s.state,
            "kind": s.kind,
            "step": step,
            "detail": detail,
            "done": done,
            "total": total,
            "fraction": fraction,
            "indeterminate": indeterminate,
            "elapsed_ms": elapsed_ms,
            "message": s.message,
            "result": s.result,
        })
    }

    fn spawn<F>(&self, kind: &'static str, work: F) -> Result<(), String>
    where
        F: FnOnce(JobCtx) + Send + 'static,
    {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("a job is already running".to_owned());
        }
        *lock(&self.shared) = Shared {
            state: "running",
            kind,
            started: Some(Instant::now()),
            ..Shared::default()
        };
        let ctx = JobCtx {
            shared: Arc::clone(&self.shared),
            running: Arc::clone(&self.running),
        };
        // The last job has ended (the running flag was free), but its thread may
        // still be on its way out.
        self.join_worker();
        self.progress.reset();
        self.mods_progress.reset();
        let handle = std::thread::Builder::new()
            .name(format!("setup-{kind}"))
            .spawn(move || {
                let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    work(ctx.clone());
                }));
                if ended.is_err() {
                    ctx.finish_failed("the job stopped unexpectedly".to_owned());
                }
            })
            .map_err(|e| {
                self.running.store(false, Ordering::SeqCst);
                format!("cannot start the {kind} job: {e}")
            })?;
        *lock(&self.worker) = Some(JoinOnDrop::new(handle));
        Ok(())
    }

    /// Waits for the last job's thread to finish (at once when there is none).
    fn join_worker(&self) {
        let worker = lock(&self.worker).take();
        drop(worker);
    }
}

/// What a job's thread reports through.
#[derive(Debug, Clone)]
struct JobCtx {
    shared: Arc<Mutex<Shared>>,
    running: Arc<AtomicBool>,
}

impl JobCtx {
    fn step(&self, text: &str) {
        lock(&self.shared).step = text.to_owned();
    }

    fn finish_done(&self, result: Value) {
        let mut s = lock(&self.shared);
        s.state = "done";
        s.result = Some(result);
        self.running.store(false, Ordering::SeqCst);
    }

    fn finish_failed(&self, message: String) {
        let mut s = lock(&self.shared);
        s.state = "failed";
        s.message = message;
        self.running.store(false, Ordering::SeqCst);
    }

    fn import_progress(&self, index: usize, total: usize, name: &str) {
        lock(&self.shared).import = Some((index, total, name.to_owned()));
    }

    fn finish_cancelled_with(&self, message: &str, result: Value) {
        let mut s = lock(&self.shared);
        s.state = "cancelled";
        s.message = message.to_owned();
        s.result = Some(result);
        self.running.store(false, Ordering::SeqCst);
    }

    fn finish_cancelled(&self, message: &str) {
        let mut s = lock(&self.shared);
        s.state = "cancelled";
        s.message = message.to_owned();
        self.running.store(false, Ordering::SeqCst);
    }
}

// ---- free functions ----

/// What the Game files page describes.
struct Source {
    root: PathBuf,
    found_by: String,
    edition: Option<String>,
    language_id: Option<u32>,
    k1cp: Value,
    profile: String,
    cache_root: PathBuf,
    configured_by: String,
}

/// A candidate ranking key: K1CP present, version, hotfix.
type SuggestKey = (bool, Vec<u32>, Vec<u32>);

/// The KotOR I install that a configuration plays, or would play while it is on KotOR II.
fn kotor_i_root(cfg: &cotoroid_resources::ResolvedConfig) -> PathBuf {
    let profile = match cfg.game {
        GameId::K1 => cfg.content_profile,
        GameId::K2 => ProfileId::K1Vanilla,
    };
    cfg.install_root(profile).to_path_buf()
}

fn layout_free(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}

fn picked_candidate(picked: &Path) -> Result<Candidate, String> {
    let root = resolve_picked(picked).ok_or_else(|| {
        format!(
            "{} does not look like a KotOR I folder (no swkotor.exe or chitin.key at or above it)",
            picked.display()
        )
    })?;
    check_install(&root).map_err(|e| e.to_string())?;
    Ok(Candidate {
        path: root,
        found_by: FoundBy::Picked,
    })
}

/// Where a file of the identity manifest may be, the first that is wanted first.
fn manifest_places(options: &SetupOptions) -> Vec<PathBuf> {
    let relative = |dir: &Path| {
        IDENTITIES_RELATIVE
            .iter()
            .fold(dir.to_path_buf(), |p, s| p.join(s))
    };
    let mut places: Vec<PathBuf> = options.identities.iter().cloned().collect();
    // The folders above a relative one, such as `.`, are found only from the whole path.
    let project_dir =
        std::path::absolute(&options.project_dir).unwrap_or_else(|_| options.project_dir.clone());
    places.extend(project_dir.ancestors().map(relative));
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        places.extend(exe_dir.ancestors().take(4).map(relative));
    }
    places
}

/// The first manifest among `places` that names something, else the built-in one,
/// and what the player is told about a file that is of no use.
fn read_manifest(places: &[PathBuf]) -> (IdentityManifest, String) {
    let mut notes = Vec::new();
    for p in places.iter().filter(|p| p.is_file()) {
        match IdentityManifest::load(p) {
            Ok(m) if m.is_empty() => notes.push(format!(
                "The identity manifest {} names no version of a game.",
                p.display()
            )),
            Ok(m) => return (m, notes.join(" ")),
            Err(e) => notes.push(format!(
                "The identity manifest {} could not be read: {e}",
                p.display()
            )),
        }
    }
    let built_in = IdentityManifest::parse(BUILT_IN_IDENTITIES).unwrap_or_else(|e| {
        notes.push(format!("The built-in identity manifest is malformed: {e}"));
        IdentityManifest::default()
    });
    (built_in, notes.join(" "))
}

/// The suggested candidate: K1CP in the folder, then the newest K1CP, then
/// discovery order (Steam, GOG, retail, common folders).
fn suggest(candidates: &[Candidate], manifest: &IdentityManifest) -> Option<usize> {
    let mut best: Option<(usize, SuggestKey)> = None;
    for (i, c) in candidates.iter().enumerate() {
        let k1cp = identify(&c.path, manifest).k1cp;
        let key = match &k1cp {
            K1cpState::Found { version, hotfix } => (
                true,
                version_key(version),
                hotfix.as_deref().map(version_key).unwrap_or_default(),
            ),
            K1cpState::FoundUnknownVersion => (true, Vec::new(), Vec::new()),
            K1cpState::NotFound => (false, Vec::new(), Vec::new()),
        };
        // Strictly greater: an earlier candidate wins a tie.
        if best.as_ref().is_none_or(|(_, b)| key > *b) {
            best = Some((i, key));
        }
    }
    best.map(|(i, _)| i)
}

/// `1.10.1` as `[1, 10, 1]`; text that is not numbers sorts first.
fn version_key(v: &str) -> Vec<u32> {
    v.trim_start_matches(['v', 'V'])
        .split(['.', '-', '_'])
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

fn latest_k1cp(manifest: &IdentityManifest) -> Option<(String, Option<String>)> {
    let entries = manifest
        .k1cp
        .iter()
        .map(|e| (e.version.clone(), e.hotfix.clone()))
        .chain(
            manifest
                .k1cp_archives
                .iter()
                .map(|e| (e.version.clone(), e.hotfix.clone())),
        );
    entries.max_by_key(|(v, h)| {
        (
            version_key(v),
            h.as_deref().map(version_key).unwrap_or_default(),
        )
    })
}

fn k1cp_model(s: &StoredInstall, manifest: &IdentityManifest) -> Value {
    let latest = latest_k1cp(manifest);
    let latest_text = latest.as_ref().map(|(v, h)| match h {
        Some(h) => format!("{v} + hotfix {h}"),
        None => v.clone(),
    });
    let via = if s.profile == Profile::Modded {
        Some("mod_manager")
    } else if s.k1cp.is_present() {
        Some("game_folder")
    } else {
        None
    };
    let (version, hotfix) = match &s.k1cp {
        K1cpState::Found { version, hotfix } => (Some(version.clone()), hotfix.clone()),
        _ => (None, None),
    };
    let older = match (&version, &latest) {
        (Some(v), Some((lv, lh))) => {
            (
                version_key(v),
                hotfix.as_deref().map(version_key).unwrap_or_default(),
            ) < (
                version_key(lv),
                lh.as_deref().map(version_key).unwrap_or_default(),
            )
        }
        _ => false,
    };
    let state = match (via, &s.k1cp) {
        (Some("mod_manager"), _) => "applied",
        (Some(_), K1cpState::FoundUnknownVersion) => "unknown_version",
        (Some(_), _) if older => "older",
        (Some(_), _) => "found",
        _ => "missing",
    };
    json!({
        "state": state,
        "via": via,
        "version": version,
        "hotfix": hotfix,
        "latest": latest_text,
        "newer_available": older && via == Some("game_folder"),
        "profile": s.profile.as_str(),
    })
}

fn k1cp_value(k: &K1cpState) -> Value {
    match k {
        K1cpState::Found { version, hotfix } => {
            json!({ "state": "found", "version": version, "hotfix": hotfix })
        }
        K1cpState::FoundUnknownVersion => json!({ "state": "unknown_version" }),
        K1cpState::NotFound => json!({ "state": "missing" }),
    }
}

fn identity_value(i: &Identity) -> Value {
    json!({
        "edition": i.edition,
        "edition_language": i.edition_language,
        "language_id": i.language_id,
        "language": i.language_id.map(language_name),
        "k1cp": k1cp_value(&i.k1cp),
    })
}

fn check_value(c: &InstallCheck) -> Value {
    json!({
        "ok": true,
        "module_count": c.module_count,
        "folders": c.optional_folders.keys().collect::<Vec<_>>(),
        "has_executable": c.has_executable,
    })
}

fn found_by_value(f: &FoundBy) -> Value {
    serde_json::to_value(f).unwrap_or(Value::Null)
}

/// How an install was found, in words.
#[must_use]
pub fn found_by_text(f: &FoundBy) -> String {
    match f {
        FoundBy::Steam { library } => format!("Steam library {}", library.display()),
        FoundBy::Gog { key } => {
            if cfg!(windows) {
                format!("GOG (registry, product {key})")
            } else {
                format!("GOG (product {key})")
            }
        }
        FoundBy::Retail => {
            if cfg!(windows) {
                "Retail install (registry)".to_owned()
            } else {
                "Retail install".to_owned()
            }
        }
        FoundBy::CommonFolder => "A common install folder".to_owned(),
        FoundBy::Picked => "Picked by hand".to_owned(),
    }
}

/// The language named by `dialog.tlk`'s header id.
#[must_use]
pub fn language_name(id: u32) -> String {
    match id {
        0 => "English",
        1 => "French",
        2 => "German",
        3 => "Italian",
        4 => "Spanish",
        5 => "Polish",
        128 => "Korean",
        129 => "Chinese (Traditional)",
        130 => "Chinese (Simplified)",
        131 => "Japanese",
        other => return format!("language {other}"),
    }
    .to_owned()
}

fn files_value(list: &[FileInfo]) -> Value {
    Value::Array(
        list.iter()
            .map(|f| json!({ "name": f.name, "size": f.size, "type": file_type(&f.name) }))
            .collect(),
    )
}

fn file_type(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default()
}

fn override_counts(r: &OverrideReport) -> Value {
    json!({
        "present": r.present,
        "used": r.used.len(),
        "ignored_by_game": r.ignored_by_game.len(),
        "unsupported": r.unsupported.len(),
        "in_subfolders": r.in_subfolders.len(),
        "long_names": r.long_names.len(),
        "case_duplicates": r.case_duplicates.len(),
        "total": r.used.len() + r.ignored_by_game.len() + r.unsupported.len() + r.in_subfolders.len(),
    })
}

fn unused_value(r: &OverrideReport) -> Value {
    json!({
        "unsupported": files_value(&r.unsupported),
        "in_subfolders": files_value(&r.in_subfolders),
        "long_names": files_value(&r.long_names),
        "case_duplicates": r.case_duplicates,
    })
}

/// The Copy report text: names, types and sizes only.
fn report_text(
    edition: Option<&str>,
    language_id: Option<u32>,
    k1cp: &Value,
    profile: &str,
    r: &OverrideReport,
) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("Cotoroid game files report\n");
    let _ = writeln!(out, "Edition: {}", edition.unwrap_or("unknown"));
    let _ = writeln!(
        out,
        "Language: {}",
        language_id.map_or_else(|| "unknown".to_owned(), language_name)
    );
    let _ = writeln!(
        out,
        "K1CP: {} ({})",
        k1cp.get("state")
            .and_then(Value::as_str)
            .unwrap_or("unknown"),
        k1cp.get("via").and_then(Value::as_str).unwrap_or("none")
    );
    let _ = writeln!(out, "Profile: {profile}");
    let _ = writeln!(
        out,
        "override: {} used, {} ignored by the game, {} unsupported, {} in subfolders",
        r.used.len(),
        r.ignored_by_game.len(),
        r.unsupported.len(),
        r.in_subfolders.len()
    );
    let section = |out: &mut String, title: &str, list: &[FileInfo]| {
        if list.is_empty() {
            return;
        }
        let _ = writeln!(out, "\n{title} ({})", list.len());
        for f in list {
            let t = file_type(&f.name);
            let _ = writeln!(
                out,
                "  {} [{}] {} bytes",
                f.name,
                if t.is_empty() { "none" } else { &t },
                f.size
            );
        }
    };
    section(&mut out, "Unsupported types (not used)", &r.unsupported);
    section(&mut out, "In subfolders (not read)", &r.in_subfolders);
    section(
        &mut out,
        "Names over 16 characters (read; the original game shortens them)",
        &r.long_names,
    );
    if !r.case_duplicates.is_empty() {
        let _ = writeln!(
            out,
            "\nNames that differ only in case ({})",
            r.case_duplicates.len()
        );
        for group in &r.case_duplicates {
            let _ = writeln!(out, "  {}", group.join(" | "));
        }
    }
    out
}

/// What the game will need beside its install: the asset cache, or without one
/// mostly sounds, which are converted when they are first heard.
fn estimate_bytes(check: &InstallCheck) -> u64 {
    if game_files::are_live() {
        return LIVE_BYTES;
    }
    estimate_cache_bytes(check)
}

fn dir_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                total = total.saturating_add(entry.metadata().map_or(0, |m| m.len()));
            }
        }
    }
    total
}

/// The converter build of `profile`, as the Mods page's apply does it for
/// `k1-modded` (the APPLIED pointer must already name the set). Returns the note
/// for the player and, when any texture was encoded, the line on which BC7
/// encoder the build chose (ADR-0004 section 39), for the job result.
fn build_profile(
    game: GameId,
    paths_file: &Path,
    search_from: &Path,
    profile: Profile,
    progress: &Progress,
) -> Result<(String, Option<String>), AssetError> {
    let cfg =
        resolve_config(Some(paths_file), search_from, "").map_err(|e| AssetError::Resource(e.0))?;
    let id = games::profile_id(game, profile);
    if game_files::are_live() {
        return game_files::prepare(&cfg, id, progress);
    }
    let profile = cfg.profile(id);
    let options = StackOptions::default();
    let quality = options.texture_quality;
    let (manager, _report) = ResourceManager::open_profile(&profile, options)
        .map_err(|e| AssetError::Resource(e.to_string()))?;
    let (models, textures) = all_targets(&manager)?;
    let request = BuildRequest {
        models,
        textures,
        dependencies: true,
        ..BuildRequest::default()
    };
    let mut converter = Converter::open(
        &manager,
        &profile,
        &cfg.cache_root,
        Some(&cfg.manifest_root),
        quality,
    )?
    .with_gpu_bc7();
    let summary = converter.build_with_progress(&request, progress)?;
    converter.save_index()?;
    let failed = summary.models.failed + summary.textures.failed;
    let built = converter.fingerprint().id.clone();
    let mut note = format!(
        "{} models and {} textures; {} failed.",
        summary.models.requested, summary.textures.requested, failed
    );
    for line in crate::mods_ctl::release_superseded(
        &cfg.cache_root,
        &stale_bases(&cfg, id),
        &built,
        progress,
    ) {
        note.push(' ');
        note.push_str(&line);
    }
    Ok((note, converter.bc7_report()))
}

/// The base profiles whose converted files are stale once `built` is built
/// (ADR-0061 amendment 8 point 6): `built` itself (its older fingerprints) and
/// the same game's other base profile when both read the same folder, as a
/// player's install does. A mod set keeps its own rule (ADR-0004 §29), and a
/// developer's separate reference folders keep both bases.
fn stale_bases(cfg: &cotoroid_resources::ResolvedConfig, built: ProfileId) -> Vec<ProfileId> {
    let game = built.game();
    if built == ProfileId::modded_of(game) {
        return Vec::new();
    }
    let (vanilla, patched) = match game {
        GameId::K1 => (ProfileId::K1Vanilla, ProfileId::K1Patched),
        GameId::K2 => (ProfileId::K2Vanilla, ProfileId::K2Patched),
    };
    let other = if built == vanilla { patched } else { vanilla };
    let mut out = vec![built];
    if normalize_path(cfg.install_root(other)) == normalize_path(cfg.install_root(built)) {
        out.push(other);
    }
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use cotoroid_formats::key::{KeyBifEntry, KeyFile};
    use cotoroid_setup::registry::{FakeRegistry, Hive};
    use std::time::Duration;

    /// A minimal synthetic install: a KEY naming one BIF, the BIF, a TLK header
    /// and one module. No game content.
    pub(super) fn make_install(root: &Path) {
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("modules")).unwrap();
        let key = KeyFile {
            build_year: 103,
            build_day: 1,
            bifs: vec![KeyBifEntry {
                file_size: 0,
                name: "data\\a.bif".to_owned(),
                drives: 1,
            }],
            resources: Vec::new(),
        };
        fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
        fs::write(root.join("data").join("a.bif"), b"bif").unwrap();
        let mut tlk = b"TLK V3.0".to_vec();
        tlk.extend_from_slice(&3u32.to_le_bytes());
        tlk.extend_from_slice(&[0; 8]);
        fs::write(root.join("dialog.tlk"), tlk).unwrap();
        fs::write(root.join("modules").join("a.rim"), b"rim").unwrap();
        fs::write(root.join("swkotor.exe"), b"exe").unwrap();
    }

    struct Fx {
        dir: tempfile::TempDir,
    }

    impl Fx {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        fn game(&self) -> PathBuf {
            self.dir
                .path()
                .join("pf")
                .join("GOG Games")
                .join("Star Wars - KotOR")
        }

        fn ctl(&self, force: bool) -> SetupCtl {
            let mut env = BTreeMap::new();
            env.insert(
                "ProgramFiles(x86)".to_owned(),
                self.dir.path().join("pf").to_string_lossy().into_owned(),
            );
            SetupCtl::with_environment(
                SetupOptions {
                    layout_root: Some(self.dir.path().join("root")),
                    force_first_run: force,
                    project_dir: self.dir.path().join("project"),
                    identities: None,
                    patch_archives: false,
                },
                Box::new(FakeRegistry::new()),
                env,
                Vec::new(),
            )
        }
    }

    #[test]
    fn the_identity_manifest_is_found_wherever_the_program_is_started() {
        let shipped = IdentityManifest::parse(BUILT_IN_IDENTITIES).unwrap();
        assert!(!shipped.is_empty());
        // No file of it anywhere: the built-in one, and nothing to tell.
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        let found = read_manifest(std::slice::from_ref(&missing));
        assert_eq!(found, (shipped.clone(), String::new()));
        // A file that cannot be read does not hide the built-in one, and is named.
        let broken = dir.path().join("broken.toml");
        fs::write(&broken, "[[edition]]\nname = 3").unwrap();
        let (manifest, note) = read_manifest(&[missing, broken.clone()]);
        assert_eq!(manifest, shipped);
        assert!(note.contains("broken.toml"), "{note}");
        // Nor does one with nothing in it.
        let empty = dir.path().join("empty.toml");
        fs::write(&empty, "").unwrap();
        let (manifest, note) = read_manifest(&[empty]);
        assert_eq!(manifest, shipped);
        assert!(note.contains("empty.toml"), "{note}");
        // A file that can be read comes before it.
        let own = dir.path().join("own.toml");
        fs::write(&own, "[[edition]]\nname = \"mine\"").unwrap();
        let (manifest, _) = read_manifest(&[broken, own]);
        assert_eq!(manifest.editions[0].name, "mine");
    }

    #[test]
    fn a_fresh_machine_needs_setup_and_a_chosen_install_does_not() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        assert!(ctl.needs_setup());
        assert_eq!(ctl.reason(), "no installed configuration");
        let scan = ctl.scan();
        let rows = scan["candidates"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["found_by"]["kind"], "common_folder");
        assert_eq!(rows[0]["check"]["ok"], true);
        assert_eq!(rows[0]["identity"]["language"], "Italian");
        assert_eq!(scan["suggested"], 0);
        let chosen = ctl.choose(&fx.game()).unwrap();
        assert_eq!(chosen["profile"], "k1-vanilla");
        assert!(ctl.paths_file().unwrap().is_file());
        // A new controller on the same folders: configured, nothing to do.
        let mut again = fx.ctl(false);
        assert!(!again.needs_setup());
        assert_eq!(again.reason(), "configured");
        assert_eq!(again.saves_note(), None);
        // --first-run forces it.
        assert!(fx.ctl(true).needs_setup());
    }

    #[test]
    fn an_updated_copy_moves_its_kotor_i_saves_at_the_start() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        ctl.scan();
        ctl.choose(&fx.game()).unwrap();
        // As an older version left it: the save and the configured folder.
        let layout = ctl.layout().unwrap().clone();
        let file = layout.paths_file();
        let old = layout.saves_parent();
        fs::write(&file, format!("cotoroid_saves = '{}'\n", old.display())).unwrap();
        fs::write(layout.saves_parent().join("old.cotsav"), "x").unwrap();
        let mut updated = fx.ctl(false);
        assert!(!updated.needs_setup());
        assert!(layout.saves_dir.join("old.cotsav").is_file());
        assert!(updated.saves_note().unwrap().starts_with("moved 1 "));
        let mut next = fx.ctl(false);
        assert!(!next.needs_setup());
        assert_eq!(next.saves_note(), None);
    }

    #[test]
    fn a_developer_checkout_never_needs_setup_unless_forced() {
        let fx = Fx::new();
        let cfg = fx.dir.path().join("project").join("config");
        fs::create_dir_all(&cfg).unwrap();
        fs::write(cfg.join("local.paths.toml"), "").unwrap();
        let mut ctl = fx.ctl(false);
        assert!(!ctl.needs_setup());
        assert_eq!(ctl.reason(), "developer checkout");
        assert!(fx.ctl(true).needs_setup());
    }

    #[test]
    fn a_source_checkout_without_a_config_file_is_set_up_like_an_installed_copy() {
        // A fresh clone has a workspace manifest and no `config/local.paths.toml`.
        let fx = Fx::new();
        fs::write(
            fx.dir.path().join("Cargo.toml"),
            "[workspace]
members = []
",
        )
        .unwrap();
        let mut ctl = fx.ctl(false);
        assert!(ctl.needs_setup());
        assert_eq!(ctl.reason(), "no installed configuration");
    }

    #[test]
    fn a_stored_install_that_moved_is_found_again_through_the_registry() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        ctl.scan();
        ctl.choose(&fx.game()).unwrap();
        // The game moves to where the (fake) retail key says.
        let moved = fx.dir.path().join("elsewhere");
        fs::rename(fx.game(), &moved).unwrap();
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            r"SOFTWARE\WOW6432Node\BioWare\SW\KOTOR",
            "Path",
            &moved.to_string_lossy(),
        );
        let mut again = SetupCtl::with_environment(
            ctl.options.clone(),
            Box::new(reg),
            ctl.env.clone(),
            Vec::new(),
        );
        assert!(!again.needs_setup());
        assert_eq!(again.install()["root"], moved.to_string_lossy().as_ref());
        // Lost: nothing found.
        fs::remove_dir_all(&moved).unwrap();
        let mut lost = fx.ctl(false);
        assert!(lost.needs_setup());
    }

    #[test]
    fn a_picked_folder_may_be_inside_the_game_and_a_bad_one_names_the_problem() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        let row = ctl.pick_folder(&fx.game().join("modules")).unwrap();
        assert_eq!(row["found_by"]["kind"], "picked");
        assert_eq!(row["path"], fx.game().to_string_lossy().as_ref());
        let empty = fx.dir.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(ctl.pick_folder(&empty).unwrap_err().contains("KotOR I"));
        // swkotor.exe present but no chitin.key: the check names the file.
        let half = fx.dir.path().join("half");
        fs::create_dir_all(&half).unwrap();
        fs::write(half.join("swkotor.exe"), b"x").unwrap();
        assert!(ctl.pick_folder(&half).unwrap_err().contains("chitin.key"));
    }

    #[test]
    fn the_override_report_lists_what_was_not_used_and_copies_names_only() {
        let fx = Fx::new();
        make_install(&fx.game());
        let ov = fx.game().join("override");
        fs::create_dir_all(ov.join("sub")).unwrap();
        fs::write(ov.join("a.tga"), b"12345").unwrap();
        fs::write(ov.join("notes.txt"), b"x").unwrap();
        fs::write(ov.join("weird.xyz"), b"xyz").unwrap();
        fs::write(ov.join("sub").join("b.tga"), b"b").unwrap();
        fs::write(ov.join("a_very_long_resource_name.tga"), b"b").unwrap();
        let mut ctl = fx.ctl(false);
        ctl.choose(&fx.game()).unwrap();
        let counts = ctl.override_summary().unwrap();
        assert_eq!(counts["used"], 2);
        assert_eq!(counts["unsupported"], 1);
        assert_eq!(counts["in_subfolders"], 1);
        assert_eq!(counts["long_names"], 1);
        let page = ctl.game_files().unwrap();
        assert_eq!(page["unused"]["unsupported"][0]["name"], "weird.xyz");
        assert_eq!(page["unused"]["unsupported"][0]["type"], "xyz");
        let report = page["report"].as_str().unwrap();
        assert!(report.contains("weird.xyz [xyz] 3 bytes"));
        assert!(report.contains("sub/b.tga"));
        // Names, types and sizes only: no folder of the player's in it.
        assert!(!report.contains(fx.dir.path().to_string_lossy().as_ref()));
        assert_eq!(page["still_valid"], true);
        assert_eq!(page["configured_by"], "the stored install");
    }

    #[test]
    fn space_compares_free_bytes_with_the_estimate() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        ctl.choose(&fx.game()).unwrap();
        let s = ctl.space().unwrap();
        // 3-byte BIF + 3-byte module, times 1.5.
        assert_eq!(s["estimate_bytes"], 9);
        assert!(s["enough"].as_bool().unwrap());
        assert_eq!(ctl.cache_size().unwrap()["bytes"], 0);
    }

    #[test]
    fn a_build_of_the_patched_base_removes_the_unpatched_caches_of_the_same_folder() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        ctl.choose(&fx.game()).unwrap();
        let cfg = ctl.resolve_for(None).unwrap();
        // A player's install: both bases read the game folder.
        assert_eq!(
            stale_bases(&cfg, ProfileId::K1Patched),
            vec![ProfileId::K1Patched, ProfileId::K1Vanilla]
        );
        assert_eq!(
            stale_bases(&cfg, ProfileId::K1Vanilla),
            vec![ProfileId::K1Vanilla, ProfileId::K1Patched]
        );
        // A mod set keeps its own rule.
        assert!(stale_bases(&cfg, ProfileId::K1Modded).is_empty());
        // A developer's separate reference folders keep both bases.
        let mut dev = cfg.clone();
        dev.k1cp_reference = fx.dir.path().join("elsewhere");
        assert_eq!(
            stale_bases(&dev, ProfileId::K1Patched),
            vec![ProfileId::K1Patched]
        );
        // What the cleanup then removes: the old base and older fingerprints,
        // never the build just made or the mod set's cache.
        let root = fx.dir.path().join("caches");
        for (profile, fp) in [
            ("k1-vanilla", "old"),
            ("k1-patched", "older"),
            ("k1-patched", "new"),
            ("k1-modded", "set"),
        ] {
            fs::create_dir_all(root.join(profile).join("assets").join(fp)).unwrap();
        }
        crate::mods_ctl::release_superseded(
            &root,
            &stale_bases(&cfg, ProfileId::K1Patched),
            "new",
            &Progress::new(),
        );
        let a = |p: &str, f: &str| root.join(p).join("assets").join(f).exists();
        // Cancelled, it says so and leaves the rest to the next build.
        fs::create_dir_all(root.join("k1-vanilla").join("assets").join("later")).unwrap();
        let cancelled = Progress::new();
        cancelled.cancel();
        let bases = stale_bases(&cfg, ProfileId::K1Patched);
        let notes = crate::mods_ctl::release_superseded(&root, &bases, "new", &cancelled);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("was cancelled"), "{notes:?}");
        assert!(a("k1-vanilla", "later"));
        assert!(!a("k1-vanilla", "old"));
        assert!(!a("k1-patched", "older"));
        assert!(a("k1-patched", "new"));
        assert!(a("k1-modded", "set"));
    }

    #[test]
    fn the_job_runner_reports_one_job_at_a_time() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        ctl.choose(&fx.game()).unwrap();
        ctl.start_build().unwrap();
        let mut last = ctl.poll();
        for _ in 0..400 {
            if last["state"] != "running" {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            last = ctl.poll();
        }
        assert_ne!(last["state"], "running", "{last}");
        // Nothing running: a second job may start.
        assert!(ctl.start_build().is_ok());
        let _ = ctl.poll();
    }

    fn make_original_save(parent: &Path, folder: &str, name: &str) {
        use cotoroid_save::synthetic::SyntheticSave;
        use cotoroid_save::synthetic_state::SyntheticModuleState;
        let mut s = SyntheticSave::new("syn_m01aa");
        s.folder_name = folder.to_owned();
        s.info.save_name = Some(name.to_owned());
        SyntheticModuleState::minimal("syn_area", &[(4, 2)])
            .write_save(&s, parent)
            .unwrap();
    }

    #[test]
    fn original_saves_are_listed_newest_first_and_need_an_install() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        assert!(ctl.original_saves().is_err());
        ctl.choose(&fx.game()).unwrap();
        let none = ctl.original_saves().unwrap();
        assert_eq!(none["saves"].as_array().unwrap().len(), 0);
        assert_eq!(none["folders"][0]["source"], "game_folder");
        assert_eq!(none["folders"][0]["exists"], false);
        let saves = fx.game().join("saves");
        make_original_save(&saves, "000002 - Game1", "Early");
        make_original_save(&saves, "000007 - Game6", "Late");
        let listed = ctl.original_saves().unwrap();
        let rows = listed["saves"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["name"], "Late");
        assert_eq!(rows[0]["import_name"], "KotOR 000007 Late");
        assert_eq!(rows[0]["kind"], "game");
        assert_eq!(rows[0]["readable"], true);
        assert_eq!(rows[0]["imported"], false);
        assert_eq!(listed["folders"][0]["exists"], true);
    }

    #[test]
    fn a_configuration_that_the_caller_names_is_what_the_page_describes() {
        let fx = Fx::new();
        make_install(&fx.game());
        let lab = fx.dir.path().join("lab");
        let config = fx.dir.path().join("custom.toml");
        let text = |path: &Path| path.to_string_lossy().replace('\\', "/");
        let write = |game: &Path| {
            let lines = [
                format!("lab_root = \"{}\"", text(&lab)),
                format!("vanilla_reference = \"{}\"", text(game)),
                format!("cache_root = \"{}\"", text(&lab.join("cache"))),
                "content_profile = \"k1-vanilla\"".to_owned(),
            ];
            fs::write(&config, lines.join("\n")).unwrap();
        };
        write(&fx.game());
        fs::create_dir_all(lab.join("cache")).unwrap();
        fs::write(lab.join("cache").join("a"), b"12345").unwrap();
        make_original_save(&fx.game().join("saves"), "000002 - Game1", "Early");
        let mut ctl = fx.ctl(false);
        assert!(ctl.original_saves().is_err(), "nothing is set up");
        ctl.use_config_file(Some(config.clone()));
        let page = ctl.game_files().unwrap();
        assert_eq!(
            page["root"]
                .as_str()
                .map(|root| normalize_path(Path::new(root))),
            Some(normalize_path(&fx.game()))
        );
        assert_eq!(page["still_valid"], true);
        assert_eq!(page["profile"], "k1-vanilla");
        assert_eq!(page["configured_by"], "a configuration file");
        assert_eq!(ctl.cache_size().unwrap()["bytes"], 5);
        assert_eq!(
            ctl.original_saves().unwrap()["saves"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(ctl.rescan().unwrap()["root"], page["root"]);
        assert!(!fx.dir.path().join("root").join("install.toml").exists());

        // It goes before what the setup has stored, and setup's own file does not.
        let other = fx.dir.path().join("other");
        make_install(&other);
        ctl.choose(&fx.game()).unwrap();
        write(&other);
        let root = ctl.game_files().unwrap()["root"]
            .as_str()
            .map(|root| normalize_path(Path::new(root)));
        assert_eq!(root, Some(normalize_path(&other)));
        ctl.use_config_file(Some(ctl.paths_file().unwrap()));
        assert_eq!(
            ctl.game_files().unwrap()["configured_by"],
            "the stored install"
        );
    }

    #[test]
    fn an_import_job_fails_cleanly_when_the_content_cannot_be_opened() {
        let fx = Fx::new();
        make_install(&fx.game());
        let mut ctl = fx.ctl(false);
        ctl.choose(&fx.game()).unwrap();
        let saves = fx.game().join("saves");
        make_original_save(&saves, "000002 - Game1", "Early");
        let elsewhere = fx.dir.path().join("elsewhere");
        make_original_save(&elsewhere, "000003 - Game2", "Stray");
        ctl.start_import(&[
            saves.join("000002 - Game1"),
            elsewhere.join("000003 - Game2"),
        ])
        .unwrap();
        let mut last = ctl.poll();
        for _ in 0..400 {
            if last["state"] != "running" {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            last = ctl.poll();
        }
        assert_eq!(last["kind"], "import");
        // The synthetic install has no readable content (empty BIF): the job
        // fails with a message, nothing is written, nothing panics.
        assert_eq!(last["state"], "failed", "{last}");
        assert!(
            last["message"]
                .as_str()
                .unwrap()
                .contains("game content cannot be opened")
        );
        // Nothing was written into the game folder.
        assert!(!saves.join("000002 - Game1").join("x").exists());
        // The job's thread is waited for: once joined, nothing of it holds the
        // controller's state (a thread outliving the library crashes Godot at exit).
        ctl.join_worker();
        assert!(lock(&ctl.worker).is_none());
        assert_eq!(Arc::strong_count(&ctl.shared), 1);
        assert_eq!(Arc::strong_count(&ctl.running), 1);
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(version_key("1.10.0") > version_key("1.9.9"));
        assert!(version_key("v2.0") > version_key("1.99"));
        assert_eq!(version_key("x"), vec![0]);
    }

    #[test]
    fn language_ids_are_named() {
        assert_eq!(language_name(0), "English");
        assert_eq!(language_name(131), "Japanese");
        assert_eq!(language_name(77), "language 77");
    }
}
