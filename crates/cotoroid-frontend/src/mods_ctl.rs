// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine-free part of the Mods page (ADR-0054 phase M4): configuration,
//! the mod manager, and the three background jobs (refresh, plan, apply) that
//! the `CotoroidMods` class forwards to. Everything returned is a
//! `serde_json::Value` that `mods_api.rs` turns into Godot dictionaries, so
//! the shapes are tested here without Godot.
//!
//! A job runs on its own thread. The page polls [`ModsCtl::poll`], so it stays
//! responsive; a running apply can be cancelled between assets.
//!
//! Apply is the CLI's `mods apply` followed by the CLI's
//! `assets build --all` for the `k1-modded` profile (the same
//! [`cotoroid_assets::convert::all_targets`]). The applied-set pointer
//! (`APPLIED`) names the new set only when both succeed: a failed or
//! cancelled asset build puts the previous pointer back, so the game keeps
//! running the last applied set (decision 11).

// The elapsed time of a job is shown to the player only; this is the frontend adapter.
#![allow(clippy::disallowed_methods)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cotoroid_assets::AssetError;
use cotoroid_assets::convert::{BuildRequest, Converter, Progress, all_targets};
use cotoroid_mods::apply::{Conflict, ModStatus, Plan};
use cotoroid_mods::progress::{Phase, Progress as ModsProgress};
use cotoroid_mods::reconcile::Change;
use cotoroid_mods::{Badge, Error as ModsError, ModManager, ModView, Overview, Status};
use cotoroid_resources::overlay::{applied_path, read_applied, write_applied};
use cotoroid_resources::{ProfileId, ResourceManager, StackOptions, process_env};
use cotoroid_setup::layout::ShippedLayout;
use serde_json::{Value, json};

use crate::game_files;
use crate::session::resolve_config;

/// The paths a manager needs, from the resolved configuration.
#[derive(Debug, Clone)]
struct Paths {
    mgr: ModManager,
    base: PathBuf,
    manifest_root: PathBuf,
    cache_root: PathBuf,
    /// The game's mods cache (`ResolvedConfig::mods_cache_root`): APPLIED, blobs, scan cache.
    mods_cache: PathBuf,
    game: cotoroid_resources::GameId,
    lab_root: PathBuf,
}

/// What a job is doing, for [`ModsCtl::poll`].
#[derive(Debug, Default)]
struct Shared {
    /// `idle`, `running`, `done`, `failed` or `cancelled`.
    state: &'static str,
    /// `refresh`, `plan` or `apply` (empty before the first job).
    kind: &'static str,
    step: String,
    message: String,
    notes: Vec<String>,
    result: Option<Value>,
    /// `mods` while the mod manager works, `assets` once the asset build runs.
    assets_stage: bool,
    started: Option<Instant>,
}

/// The controller behind `CotoroidMods`.
#[derive(Debug)]
pub struct ModsCtl {
    config_file: Option<PathBuf>,
    search_from: PathBuf,
    shared: Arc<Mutex<Shared>>,
    progress: Arc<Progress>,
    mods_progress: Arc<ModsProgress>,
    running: Arc<AtomicBool>,
    /// Test hooks: milliseconds each archive-tool checkpoint waits, and a hold
    /// that keeps a running extraction at its checkpoint until released.
    test_delay_ms: Arc<AtomicU64>,
    test_hold: Arc<AtomicBool>,
    /// The thread of the last job. It is joined before the next job starts and when
    /// the controller goes: a job reports its end before its thread has finished
    /// running the extension's code, and a thread still in that code when Godot
    /// unloads the extension at exit crashes the process (an access violation
    /// after the last line, seen in the mods smoke under load).
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Drop for ModsCtl {
    /// A controller that goes away stops its job: a rescan or an extraction must
    /// not go on in the background once the page that started it is gone. Its
    /// thread is waited for, so none outlives the controller.
    fn drop(&mut self) {
        self.cancel();
        self.join_worker();
    }
}

impl ModsCtl {
    /// A controller. `config_file` is an explicit configuration file (else
    /// `config/local.paths.toml` is searched upward from `search_from`).
    #[must_use]
    pub fn new(config_file: Option<&Path>, search_from: &Path) -> Self {
        Self {
            config_file: config_file.map(Path::to_path_buf),
            search_from: search_from.to_path_buf(),
            shared: Arc::new(Mutex::new(Shared {
                state: "idle",
                ..Shared::default()
            })),
            progress: Arc::new(Progress::new()),
            mods_progress: ModsProgress::new(),
            running: Arc::new(AtomicBool::new(false)),
            test_delay_ms: Arc::new(AtomicU64::new(0)),
            test_hold: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
        }
    }

    /// The paths with the mod manager wired to this controller's progress, for
    /// a background job (synchronous edits must not reset a running job's counts).
    fn job_paths(&self) -> Result<Paths, String> {
        let mut p = self.paths()?;
        p.mgr.progress = Some(Arc::clone(&self.mods_progress));
        Ok(p)
    }

    fn paths(&self) -> Result<Paths, String> {
        let cfg =
            resolve_config(self.config_file.as_deref(), &self.search_from, "").map_err(|e| e.0)?;
        Ok(Paths {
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
            cache_root: cfg.cache_root.clone(),
            mods_cache: cfg.mods_cache_root(cfg.game),
            game: cfg.game,
            lab_root: cfg.lab_root.clone(),
        })
    }

    /// The list may change while a check (plan) runs, which only reads; it may
    /// not while a refresh, a folder choice or an apply runs.
    fn busy_error(&self) -> Option<String> {
        (self.running.load(Ordering::SeqCst) && lock(&self.shared).kind != "plan")
            .then(|| "a refresh or apply is running: wait for it, or cancel it".to_owned())
    }

    // ---- synchronous views and edits ----

    /// The configured asset cache root (`cache_root` of the lab configuration), where the
    /// profile folders and `fx-smoke/` live. Reads the configuration, touches no disk.
    ///
    /// # Errors
    ///
    /// The configuration cannot be read.
    pub fn cache_root(&self) -> Result<PathBuf, String> {
        Ok(self.paths()?.cache_root)
    }

    /// The page's model: the mods folder, the list, the fingerprint and
    /// whether the applied set is stale. Rescans; writes nothing.
    ///
    /// # Errors
    ///
    /// The configuration or the mod list cannot be read.
    pub fn status(&self) -> Result<Value, String> {
        let p = self.paths()?;
        Ok(model(&p))
    }

    /// Chooses the mods folder (a directory), then returns the model.
    ///
    /// # Errors
    ///
    /// Not a folder, unreadable, or a job is running.
    pub fn set_folder(&self, folder: &Path) -> Result<Value, String> {
        if let Some(e) = self.busy_error() {
            return Err(e);
        }
        let p = self.paths()?;
        p.mgr.set_mods_root(folder).map_err(|e| e.to_string())?;
        Ok(model(&p))
    }

    fn edit<F>(&self, f: F) -> Result<Value, String>
    where
        F: FnOnce(&ModManager) -> Result<Status, ModsError>,
    {
        if let Some(e) = self.busy_error() {
            return Err(e);
        }
        let p = self.paths()?;
        f(&p.mgr).map_err(|e| e.to_string())?;
        Ok(model(&p))
    }

    /// Moves `name` directly before (or after) `other`.
    ///
    /// # Errors
    ///
    /// Unknown names, a job running, I/O.
    pub fn move_mod(&self, name: &str, other: &str, after: bool) -> Result<Value, String> {
        self.edit(|m| {
            m.move_mod(
                name,
                if after {
                    cotoroid_mods::ops::Placement::After(other)
                } else {
                    cotoroid_mods::ops::Placement::Before(other)
                },
            )
        })
    }

    /// Enables or disables a mod.
    ///
    /// # Errors
    ///
    /// A mod that needs a choice or is missing cannot be enabled; a job
    /// running.
    pub fn set_enabled(&self, name: &str, on: bool) -> Result<Value, String> {
        self.edit(|m| if on { m.enable(name) } else { m.disable(name) })
    }

    /// Sets the chosen option ids of a mod (every other option off).
    ///
    /// # Errors
    ///
    /// Unknown options, an exclusive group without exactly one choice, a job
    /// running.
    pub fn set_options(&self, name: &str, ids: &[String]) -> Result<Value, String> {
        self.edit(|m| m.set_options(name, ids))
    }

    /// Acknowledges the *New* and *Updated* badges (writes the list).
    ///
    /// # Errors
    ///
    /// I/O, or a job running.
    pub fn acknowledge(&self) -> Result<Value, String> {
        self.edit(ModManager::acknowledge)
    }

    /// One readme of a mod as `{text, truncated}`.
    ///
    /// # Errors
    ///
    /// Unknown mod, a readme the mod does not list, I/O.
    pub fn readme(&self, name: &str, readme: &str) -> Result<Value, String> {
        let p = self.paths()?;
        let status = p.mgr.status().map_err(|e| e.to_string())?;
        let view = status
            .mods
            .iter()
            .find(|v| v.entry.name == name)
            .ok_or_else(|| format!("no mod named {name}"))?;
        let r = view.readme_text(readme).map_err(|e| e.to_string())?;
        Ok(json!({ "text": r.text, "truncated": r.truncated }))
    }

    /// Whether the `k1-modded` profile can be played now: a set is applied and
    /// its asset cache is built.
    ///
    /// # Errors
    ///
    /// The configuration cannot be read.
    pub fn modded_ready(&self) -> Result<Value, String> {
        let p = self.paths()?;
        Ok(applied_value(&p))
    }

    // ---- background jobs ----

    /// Starts a rescan in the background; the model arrives in `result`.
    /// While it runs `poll()` names the mod being checked and counts them.
    ///
    /// # Errors
    ///
    /// A job is already running, or the configuration cannot be read.
    pub fn start_refresh(&self) -> Result<(), String> {
        let p = self.job_paths()?;
        self.spawn("refresh", move |ctx| {
            ctx.step("Looking at the mods folder");
            let value = model(&p);
            if ctx.mods_progress.is_cancelled() {
                ctx.finish_cancelled("Cancelled. The list on the page is the one from before.");
            } else {
                ctx.finish_done(value, Vec::new());
            }
        })
    }

    /// Chooses the mods folder on a worker thread (the first scan extracts the
    /// archives, which takes a while); the model arrives in `result`. A cancel
    /// leaves the folder as it was.
    ///
    /// # Errors
    ///
    /// A job is already running, or the configuration cannot be read.
    pub fn start_set_folder(&self, folder: &Path) -> Result<(), String> {
        let p = self.job_paths()?;
        let folder = folder.to_path_buf();
        self.spawn("folder", move |ctx| {
            ctx.step("Looking at the mods folder");
            match p.mgr.set_mods_root(&folder) {
                Ok(_) => ctx.finish_done(model(&p), Vec::new()),
                Err(ModsError::Cancelled) => {
                    ctx.finish_cancelled("Cancelled. The mods folder is unchanged.");
                }
                Err(e) => ctx.finish_failed(e.to_string(), None),
            }
        })
    }

    /// Starts a plan (resolving the enabled mods without saving) in the
    /// background; `result` holds the report and the conflicts.
    ///
    /// # Errors
    ///
    /// A job is already running, or the configuration cannot be read.
    pub fn start_plan(&self) -> Result<(), String> {
        let p = self.job_paths()?;
        self.spawn("plan", move |ctx| {
            ctx.step("Checking the mods against each other");
            match p.mgr.plan(&p.base, Some(&p.manifest_root)) {
                Ok(resolved) => {
                    let value = plan_value(&resolved.plan, &resolved.fingerprint.sha256);
                    ctx.finish_done(value, Vec::new());
                }
                Err(ModsError::Cancelled) => ctx.finish_cancelled("Cancelled."),
                Err(e) => ctx.finish_failed(e.to_string(), None),
            }
        })
    }

    /// Starts an apply in the background: resolve (strict), then build the
    /// assets of the `k1-modded` profile (skipped when `build_assets` is false).
    ///
    /// # Errors
    ///
    /// A job is already running, or the configuration cannot be read.
    pub fn start_apply(&self, build_assets: bool) -> Result<(), String> {
        let p = self.job_paths()?;
        let config_file = self.config_file.clone();
        let search_from = self.search_from.clone();
        self.spawn("apply", move |ctx| {
            run_apply(&ctx, &p, config_file.as_deref(), &search_from, build_assets);
        })
    }

    /// Test hook: every checkpoint of a running archive tool waits `ms`
    /// milliseconds, so a smoke can watch a scan that would otherwise end in a
    /// blink. Zero removes it.
    pub fn set_test_delay_ms(&self, ms: u64) {
        self.test_delay_ms.store(ms, Ordering::SeqCst);
        self.install_test_hook();
    }

    /// Test hook: while `hold` is true, a running archive tool waits at its
    /// next checkpoint, so a smoke can observe a scan as running for as long as
    /// it needs, whatever the machine's load. Releasing it (or [`Self::cancel`])
    /// lets the job go on.
    pub fn set_test_hold(&self, hold: bool) {
        self.test_hold.store(hold, Ordering::SeqCst);
        self.install_test_hook();
    }

    fn install_test_hook(&self) {
        let delay = Arc::clone(&self.test_delay_ms);
        let hold = Arc::clone(&self.test_hold);
        self.mods_progress.set_tick_hook(move || {
            let ms = delay.load(Ordering::SeqCst);
            if ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            while hold.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
    }

    /// Asks a running job to stop. A rescan, a folder choice and the resolving
    /// step of an apply stop at the next mod (a running extraction is killed and
    /// its `.partial` removed); the asset build stops between assets. A test
    /// hold is released, so the job reaches its cancel check.
    pub fn cancel(&self) {
        self.test_hold.store(false, Ordering::SeqCst);
        self.progress.cancel();
        self.mods_progress.cancel();
    }

    /// The job's state: `{state, kind, step, detail, done, total, index,
    /// fraction, indeterminate, elapsed_ms, message, notes, result}`.
    ///
    /// `state` is `idle`, `running`, `done`, `failed` or `cancelled`; `result`
    /// is present for a finished job. `step` is plain words ("Unpacking
    /// 004 Pack.7z (3 of 9)"), `detail` a second line (bytes done, or an
    /// archive's size and the time spent when the bytes are not known).
    /// `fraction` is 0 to 1, or -1 when nothing can be counted yet;
    /// `indeterminate` is true while the share of the current mod cannot be
    /// told. `done` and `total` count mods (or assets while the cache builds).
    #[must_use]
    pub fn poll(&self) -> Value {
        let s = lock(&self.shared);
        let running = s.state == "running";
        let elapsed_ms = s.started.map_or(0, |t| {
            u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
        });
        let mut step = s.step.clone();
        let (mut detail, mut done, mut total) = (String::new(), 0u64, 0u64);
        let (mut fraction, mut indeterminate, mut index) = (-1.0f64, false, 0u64);
        if running {
            if s.assets_stage {
                done = self.progress.done() as u64;
                total = self.progress.total() as u64;
                step = self
                    .progress
                    .describe()
                    .unwrap_or_else(|| "Preparing the asset build".to_owned());
                index = done;
                if total > 0 {
                    #[allow(clippy::cast_precision_loss)]
                    {
                        fraction = (done as f64 / total as f64).clamp(0.0, 1.0);
                    }
                }
                detail = if self.progress.is_tidying() {
                    TIDYING_DETAIL
                } else {
                    "Models and textures converted for an earlier mod set are reused"
                }
                .to_owned();
            } else {
                let snap = self.mods_progress.snapshot();
                if snap.phase != Phase::Idle {
                    step = snap.step();
                    detail = snap.detail();
                    done = snap.done;
                    total = snap.total;
                    index = snap.index();
                    fraction = snap.fraction().unwrap_or(-1.0);
                    indeterminate = snap.item_unknown() || snap.total == 0;
                }
            }
        }
        json!({
            "state": s.state,
            "kind": s.kind,
            "step": step,
            "detail": detail,
            "done": done,
            "total": total,
            "index": index,
            "fraction": fraction,
            "indeterminate": indeterminate,
            "elapsed_ms": if running { elapsed_ms } else { 0 },
            "message": s.message,
            "notes": s.notes,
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
            return Err("a refresh, check or apply is already running".to_owned());
        }
        {
            let mut s = lock(&self.shared);
            *s = Shared {
                state: "running",
                kind,
                started: Some(Instant::now()),
                ..Shared::default()
            };
        }
        let ctx = JobCtx {
            shared: Arc::clone(&self.shared),
            progress: Arc::clone(&self.progress),
            mods_progress: Arc::clone(&self.mods_progress),
            running: Arc::clone(&self.running),
        };
        // The last job has ended (the running flag was free), but its thread may
        // still be on its way out.
        self.join_worker();
        self.progress.reset();
        self.mods_progress.reset();
        let handle = std::thread::Builder::new()
            .name(format!("mods-{kind}"))
            .spawn(move || {
                // Every job ends in one of the `finish_*` calls, which also clear the
                // running flag; a panic must not leave the page waiting for ever.
                let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    work(ctx.clone());
                }));
                if ended.is_err() {
                    ctx.finish_failed("the job stopped unexpectedly".to_owned(), None);
                }
            })
            .map_err(|e| {
                self.running.store(false, Ordering::SeqCst);
                format!("cannot start the {kind} job: {e}")
            })?;
        *self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handle);
        Ok(())
    }

    /// Waits for the last job's thread to finish (at once when there is none).
    fn join_worker(&self) {
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            // A panic is caught inside the job; nothing is left to report here.
            let _ = handle.join();
        }
    }
}

/// What a job's thread can report through.
#[derive(Debug, Clone)]
struct JobCtx {
    shared: Arc<Mutex<Shared>>,
    progress: Arc<Progress>,
    mods_progress: Arc<ModsProgress>,
    running: Arc<AtomicBool>,
}

impl JobCtx {
    fn step(&self, text: &str) {
        lock(&self.shared).step = text.to_owned();
    }

    fn assets_stage(&self) {
        lock(&self.shared).assets_stage = true;
    }

    fn finish_done(&self, result: Value, notes: Vec<String>) {
        let mut s = lock(&self.shared);
        s.state = "done";
        s.result = Some(result);
        s.notes = notes;
        // Still holding the lock: whoever sees the state may start the next job.
        self.running.store(false, Ordering::SeqCst);
    }

    fn finish_failed(&self, message: String, result: Option<Value>) {
        let mut s = lock(&self.shared);
        s.state = "failed";
        s.message = message;
        s.result = result;
        self.running.store(false, Ordering::SeqCst);
    }

    fn finish_cancelled(&self, message: &str) {
        let mut s = lock(&self.shared);
        s.state = "cancelled";
        s.message = message.to_owned();
        self.running.store(false, Ordering::SeqCst);
    }
}

pub fn restore_applied(cache_root: &Path, previous: Option<&str>) {
    match previous {
        Some(fp) => {
            let _ = write_applied(cache_root, fp);
        }
        None => {
            let _ = std::fs::remove_file(applied_path(cache_root));
        }
    }
}

fn run_apply(
    ctx: &JobCtx,
    p: &Paths,
    config_file: Option<&Path>,
    search_from: &Path,
    build_assets: bool,
) {
    ctx.step("Resolving the mods");
    let previous = read_applied(&p.mods_cache).ok().flatten();
    let applied = match p.mgr.apply(&p.base, Some(&p.manifest_root), false) {
        Ok(a) => a,
        Err(ModsError::Refused { plan, .. }) => {
            let value = plan_value(&plan, "");
            let message = ModsError::Refused {
                mods: plan.refusals().iter().map(|m| m.name.clone()).collect(),
                plan,
            }
            .to_string();
            ctx.finish_failed(message, Some(value));
            return;
        }
        Err(ModsError::Cancelled) => {
            ctx.finish_cancelled("Cancelled. Nothing was changed.");
            return;
        }
        Err(e) => {
            ctx.finish_failed(e.to_string(), None);
            return;
        }
    };
    let fingerprint = applied.resolved.fingerprint.sha256.clone();
    let mut notes = Vec::new();
    let mut encoder = None;
    if build_assets {
        ctx.step("Preparing the asset build");
        ctx.assets_stage();
        let built = if game_files::are_live() {
            prepare_modded_assets(ctx, config_file, search_from)
        } else {
            build_modded_assets(ctx, config_file, search_from)
        };
        match built {
            Ok((own, report)) => {
                notes.extend(own);
                encoder = report;
            }
            Err(AssetError::Cancelled) => {
                restore_applied(&p.mods_cache, previous.as_deref());
                ctx.finish_cancelled(
                    "Cancelled. The game keeps running the set applied before; applying again continues where this stopped.",
                );
                return;
            }
            Err(e) => {
                restore_applied(&p.mods_cache, previous.as_deref());
                ctx.finish_failed(format!("The asset build failed: {e}"), None);
                return;
            }
        }
    }
    // The new set is in force: acknowledge the New/Updated badges.
    // The rescan that acknowledges the badges is quick and must not rewind the bar.
    let mut quiet = p.mgr.clone();
    quiet.progress = None;
    if let Err(e) = quiet.acknowledge() {
        notes.push(format!("The mod list could not be saved: {e}"));
    }
    let mut result = plan_value(&applied.resolved.plan, &fingerprint);
    result["applied"] = json!(fingerprint);
    result["encoder"] = json!(encoder);
    ctx.finish_done(result, notes);
}

/// What a frontend without an asset cache needs of the modded profile
/// (ADR-0072), in the shape of [`build_modded_assets`].
fn prepare_modded_assets(
    ctx: &JobCtx,
    config_file: Option<&Path>,
    search_from: &Path,
) -> Result<(Vec<String>, Option<String>), AssetError> {
    // A fresh configuration, so the profile reads the APPLIED just written.
    let cfg =
        resolve_config(config_file, search_from, "").map_err(|e| AssetError::Resource(e.0))?;
    ctx.step("Preparing the large textures of the mods");
    let id = ProfileId::modded_of(cfg.game);
    let (note, encoder) = game_files::prepare(&cfg, id, &ctx.progress)?;
    Ok((vec![format!("Assets: {note}")], encoder))
}

/// The converter build of the modded profile, and the removal of what it
/// replaces. Returns the notes for the player and, when any texture was
/// encoded, the line on which BC7 encoder the build chose (ADR-0004 section
/// 39).
fn build_modded_assets(
    ctx: &JobCtx,
    config_file: Option<&Path>,
    search_from: &Path,
) -> Result<(Vec<String>, Option<String>), AssetError> {
    // A fresh configuration, so the profile reads the APPLIED just written.
    let cfg =
        resolve_config(config_file, search_from, "").map_err(|e| AssetError::Resource(e.0))?;
    let profile = cfg.profile(ProfileId::modded_of(cfg.game));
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
    ctx.step("Building the assets of the modded profile");
    let mut converter = Converter::open(
        &manager,
        &profile,
        &cfg.cache_root,
        Some(&cfg.manifest_root),
        quality,
    )?
    .with_gpu_bc7();
    let summary = converter.build_with_progress(&request, &ctx.progress)?;
    converter.save_index()?;
    let failed = summary.models.failed + summary.textures.failed;
    let built = converter.fingerprint().id.clone();
    let note = format!(
        "Assets: {} models and {} textures ({} converted now, {} from earlier builds); {} failed.",
        summary.models.requested,
        summary.textures.requested,
        summary.models_converted_fresh() + summary.textures_encoded(),
        summary.models.cached
            + summary.textures.cached
            + summary.model_store.from_store
            + summary.texture_store.from_store,
        failed
    );
    let encoder = converter.bc7_report();
    let mut notes = vec![note];
    notes.extend(release_superseded(
        &cfg.cache_root,
        &[ProfileId::modded_of(cfg.game)],
        &built,
        &ctx.progress,
    ));
    Ok((notes, encoder))
}

/// The second line of a job's progress while [`release_superseded`] runs.
pub(crate) const TIDYING_DETAIL: &str =
    "The game data is ready. This only frees disk space, and you can cancel it";

/// After a successful build: removes every cache directory of `profiles`
/// except `keep` (for the modded profile, only one cache folder of mod content
/// is kept; ADR-0004 §29) and releases the shared-store entries no cache refers
/// to any more. Prune is safe beside a concurrent builder: caches hold hard
/// links or copies of the store files, so a store entry removed here is only a
/// copy source, never a cache file. Never fails the build; the outcome comes
/// back as notes. The build is complete by now, so cancelling `progress` only
/// ends the tidying: the next build goes on with it.
pub fn release_superseded(
    cache_root: &Path,
    profiles: &[ProfileId],
    keep: &str,
    progress: &Progress,
) -> Vec<String> {
    let mut notes = Vec::new();
    for profile in profiles {
        notes.extend(remove_profile_caches(cache_root, *profile, keep, progress));
    }
    match cotoroid_assets::store::prune_with_progress(cache_root, true, progress) {
        Ok(p) if p.applied && p.orphans + p.model_orphans > 0 => {
            let n = p.orphans + p.model_orphans;
            notes.push(format!(
                "Released {} unused shared-store entr{} ({}).",
                n,
                if n == 1 { "y" } else { "ies" },
                human_bytes(p.orphan_bytes + p.model_orphan_bytes)
            ));
        }
        Ok(p) if p.unreadable_indexes > 0 => notes.push(format!(
            "The shared stores were not tidied: {} cache index(es) could not be read.",
            p.unreadable_indexes
        )),
        Ok(_) => {}
        Err(AssetError::Cancelled) => notes.push(
            "Removing files no longer needed was cancelled; the next build goes on with it."
                .to_owned(),
        ),
        Err(e) => notes.push(format!("The shared stores were not tidied: {e}")),
    }
    notes
}

fn remove_profile_caches(
    cache_root: &Path,
    profile: ProfileId,
    keep: &str,
    progress: &Progress,
) -> Vec<String> {
    let mut notes = Vec::new();
    let what = if profile == ProfileId::modded_of(profile.game()) {
        "mod-set cache"
    } else {
        "cache"
    };
    match cotoroid_assets::cache::remove_superseded_with_progress(
        cache_root,
        profile.as_str(),
        keep,
        progress,
    ) {
        Ok(r) => {
            if r.removed > 0 {
                notes.push(format!(
                    "Removed {} older {what}{} ({}).",
                    r.removed,
                    if r.removed == 1 { "" } else { "s" },
                    human_bytes(r.bytes_freed)
                ));
            }
            if !r.failures.is_empty() {
                notes.push(format!(
                    "{} older cache{} in use and will be removed next time.",
                    r.failures.len(),
                    if r.failures.len() == 1 {
                        " is"
                    } else {
                        "s are"
                    }
                ));
            }
        }
        // The prune that follows says so once.
        Err(AssetError::Cancelled) => {}
        Err(e) => notes.push(format!("Older {what}s were not removed: {e}")),
    }
    notes
}

fn human_bytes(b: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let x = b as f64;
    if x >= 1e9 {
        format!("{:.1} GB", x / 1e9)
    } else if x >= 1e6 {
        format!("{:.1} MB", x / 1e6)
    } else {
        format!("{:.0} KB", x / 1e3)
    }
}

// ---- JSON shapes ----

fn applied_value(p: &Paths) -> Value {
    let applied = read_applied(&p.mods_cache).ok().flatten();
    let cache_built =
        applied.is_some() && modded_cache_built(&p.cache_root, &p.mods_cache, &p.base, p.game);
    json!({
        "applied": applied,
        "cache_built": cache_built,
        // Without an asset cache it can always be played: what is not prepared is made then.
        "ready": applied.is_some() && (cache_built || game_files::are_live()),
        // The active game's modded profile (`k1-modded`, `k2-modded`): what the title opens when "Play with mods" is on.
        "profile": ProfileId::modded_of(p.game).as_str(),
    })
}

/// Whether the asset cache of the applied set has an index. Of live assets,
/// whether they are prepared.
pub fn modded_cache_built(
    cache_root: &Path,
    mods_cache: &Path,
    base: &Path,
    game: cotoroid_resources::GameId,
) -> bool {
    let profile = cotoroid_resources::ContentProfile {
        id: ProfileId::modded_of(game),
        install_root: base.to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: Some(cotoroid_resources::ModSet::applied(mods_cache, base)),
    };
    if game_files::are_live() {
        return game_files::is_mod_set_prepared(cache_root, &profile);
    }
    let quality = StackOptions::default().texture_quality;
    cotoroid_assets::cache::mod_set_cache_dir(cache_root, &profile, quality)
        .ok()
        .flatten()
        .is_some_and(|dir| dir.join("index.json").is_file())
}

/// The page's model.
fn model(p: &Paths) -> Value {
    let folder = p.mgr.mods_folder();
    let (status, fingerprint, problem) = match p.mgr.overview(&p.base, Some(&p.manifest_root)) {
        Ok(Overview {
            status,
            fingerprint,
        }) => (Some(status), Some(fingerprint.sha256), String::new()),
        Err(ModsError::NoModsFolder) => (None, None, String::new()),
        Err(ModsError::Vfs(e)) => match p.mgr.status() {
            Ok(s) => (
                Some(s),
                None,
                format!("The game install the mods go over is not readable: {e}"),
            ),
            Err(e) => (None, None, e.to_string()),
        },
        Err(e) => (None, None, e.to_string()),
    };
    let applied = applied_value(p);
    let enabled = status
        .as_ref()
        .is_some_and(|s| s.mods.iter().any(|m| m.entry.enabled && !m.entry.missing));
    let applied_fp = applied["applied"].as_str().map(str::to_owned);
    let cache_built = applied["cache_built"].as_bool().unwrap_or(false);
    let stale = match (&applied_fp, &fingerprint) {
        (None, _) => enabled,
        (Some(_), None) => false,
        (Some(a), Some(f)) => a != f || !cache_built,
    };
    let (folder_path, folder_source) = match &folder {
        Ok(f) => (
            Some(f.path.display().to_string()),
            Some(format!("{:?}", f.source)),
        ),
        Err(_) => (None, None),
    };
    let shipped_mods =
        ShippedLayout::from_env(&process_env()).map(|l| l.for_game(p.game).mods_root);
    // One folder per game (ADR-0064 amendment 6): `mods/k1`, `mods/k2`.
    let dev_mods = p.lab_root.join("mods").join(p.game.as_str());
    json!({
        "folder": folder_path,
        "folder_source": folder_source,
        "need_folder": folder.is_err(),
        "game": p.game.as_str(),
        "suggested_dev": dev_mods.display().to_string(),
        "suggested_dev_exists": dev_mods.is_dir(),
        "suggested_shipped": shipped_mods.as_ref().map(|m| m.display().to_string()),
        "mods": status.as_ref().map_or_else(Vec::new, |s| s.mods.iter().map(mod_value).collect()),
        "ignored": status.as_ref().map_or_else(Vec::new, |s| s.ignored.clone()),
        "changes": status.as_ref().map_or_else(Vec::new, |s| s.changes.iter().map(change_text).collect()),
        "fingerprint": fingerprint,
        "applied": applied_fp,
        "cache_built": cache_built,
        "stale": stale,
        // The mods that only wait for the .7z/.rar tool, and how to get it.
        "unpacker": status.as_ref().filter(|s| !s.needs_unpacker.is_empty()).map(|s| {
            let a = cotoroid_mods::unpacker::advice(s.needs_unpacker.len());
            json!({ "mods": s.needs_unpacker, "text": a.text, "command": a.command })
        }),
        "problem": problem,
    })
}

fn mod_value(v: &ModView) -> Value {
    let offered: Vec<Value> = v
        .offered()
        .iter()
        .map(|o| {
            json!({
                "id": o.id,
                "label": o.label,
                "description": o.description,
                "exclusive_group": o.exclusive_group,
                "default_on": o.default_on,
                "chosen": v.entry.options.contains(&o.id),
            })
        })
        .collect();
    let badges: Vec<Value> = v
        .badges
        .iter()
        .map(|b| {
            json!({
                "badge": b.label(),
                "detail": match b { Badge::Refused(r) | Badge::OtherGame(r) => r.as_str(), _ => "" },
            })
        })
        .collect();
    json!({
        "position": v.position,
        "name": v.entry.name,
        "kind": v.kind_label(),
        "enabled": v.entry.enabled,
        "missing": v.entry.missing,
        "size": v.entry.size,
        "badges": badges,
        "needs_choice": v.badges.contains(&Badge::NeedsChoice),
        "options": offered,
        "readmes": v.detection.as_ref().map_or_else(Vec::new, |d| d.readmes.clone()),
    })
}

/// A line for a change found by a rescan.
#[must_use]
pub fn change_text(change: &Change) -> String {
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
            format!("New: {name}{note}")
        }
        Change::Updated {
            name,
            dropped_options,
        } => {
            if dropped_options.is_empty() {
                format!("Updated: {name}")
            } else {
                format!(
                    "Updated: {name} (options no longer offered: {})",
                    dropped_options.join(", ")
                )
            }
        }
        Change::Reread {
            name,
            dropped_options,
        } => format!(
            "Read again: {name} (these choices are no longer offered; choose again: {})",
            dropped_options.join(", ")
        ),
        Change::Renamed { from, to } => format!("Renamed: {from} is now {to}"),
        Change::Missing { name } => format!("Missing: {name}"),
        Change::Restored { name } => format!("Back again: {name}"),
    }
}

/// A line for a conflict.
#[must_use]
pub fn conflict_text(c: &Conflict) -> String {
    match c {
        Conflict::Overwrite { path, mods } => {
            format!(
                "{path} is written by {}; the last one wins.",
                mods.join(", then ")
            )
        }
        Conflict::FileSkipped {
            path,
            r#mod: m,
            existing_from,
        } => format!(
            "{m}: {path} was left alone because {} already put one there.",
            existing_from.as_deref().unwrap_or("the game"),
        ),
        Conflict::ShadowDropped {
            dropped,
            by,
            r#mod: m,
            earlier,
        } => format!(
            "{m}: {by} replaces {earlier}'s {dropped} (a texture of another type would have hidden it)."
        ),
        Conflict::PatchesLost {
            path,
            r#mod: m,
            lost_from,
        } => format!(
            "{m}: replaces {path} whole, so the changes {} made to it are lost. Check the order.",
            lost_from.join(", ")
        ),
        Conflict::OverrideDropped {
            dropped,
            capsule_entry,
            r#mod: m,
            earlier,
        } => format!(
            "{m}: {capsule_entry} replaces {earlier}'s {dropped} (Override would have hidden it)."
        ),
        Conflict::ShadowKept {
            kept, by, r#mod: m, ..
        } => format!("{m}: {by} stays hidden by {kept} (the game's own order is kept)."),
        Conflict::OverrideType {
            capsule_entry,
            override_path,
            r#mod: m,
            ..
        } => format!("{m}: {override_path} in Override shadows the patched {capsule_entry}."),
        Conflict::ModRimShadow {
            rim,
            module,
            r#mod: m,
        } => {
            format!("{m}: patched {rim}, but the game loads {module} instead.")
        }
        Conflict::CapsuleReplaced {
            path,
            r#mod: m,
            earlier,
        } => format!(
            "{m}: replaces {path} whole, discarding what {} changed in it.",
            earlier.join(", ")
        ),
    }
}

fn conflict_kind(c: &Conflict) -> &'static str {
    match c {
        Conflict::Overwrite { .. } => "overwrite",
        Conflict::FileSkipped { .. } => "file_skipped",
        Conflict::ShadowDropped { .. } => "shadow_dropped",
        Conflict::PatchesLost { .. } => "patches_lost",
        Conflict::OverrideDropped { .. } => "override_dropped",
        Conflict::ShadowKept { .. } => "shadow_kept",
        Conflict::OverrideType { .. } => "override_type",
        Conflict::ModRimShadow { .. } => "mod_rim_shadow",
        Conflict::CapsuleReplaced { .. } => "capsule_replaced",
    }
}

fn status_label(s: &ModStatus) -> String {
    match s {
        ModStatus::Applied => "Applies".to_owned(),
        ModStatus::Errors => "Has errors".to_owned(),

        ModStatus::Refused(r) => format!("Refused: {r}"),
        ModStatus::Missing => "Missing".to_owned(),
    }
}

/// The plan as the page shows it.
fn plan_value(plan: &Plan, fingerprint: &str) -> Value {
    let mods: Vec<Value> = plan
        .mods
        .iter()
        .map(|m| {
            json!({
                "position": m.position,
                "name": m.name,
                "kind": m.kind,
                "status": status_label(&m.status),
                "blocks_apply": m.blocks_apply(),
                "ops": m.ops,
                "skips": m.skips,
                "warnings": m.warnings,
                "errors": m.errors,
                "conflicts": m.conflicts,
            })
        })
        .collect();
    let conflicts: Vec<Value> = plan
        .conflicts
        .iter()
        .map(|c| {
            json!({
                "kind": conflict_kind(c),
                "text": conflict_text(c),
                "mods": c.mods(),
            })
        })
        .collect();
    json!({
        "fingerprint": fingerprint,
        "mods": mods,
        "conflicts": conflicts,
        "conflict_count": plan.conflicts.len(),
        "refused": plan.refusals().iter().map(|m| m.name.clone()).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    struct Fx {
        _dir: tempfile::TempDir,
        mods: PathBuf,
        ctl: ModsCtl,
    }

    /// A synthetic lab: a config file with every path inside a temp dir, a
    /// base install that holds only a `chitin.key`, and plain-folder mods.
    fn fx() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let base = root.join("base");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("chitin.key"), "k").unwrap();
        let mods = root.join("mods");
        fs::create_dir_all(&mods).unwrap();
        let cfg = root.join("local.paths.toml");
        let esc = |p: &Path| p.display().to_string().replace('\\', "/");
        fs::write(
            &cfg,
            format!(
                "lab_root = \"{}\"\nvanilla_reference = \"{}\"\ncache_root = \"{}\"\nmanifest_root = \"{}\"\nmod_list = \"{}\"\n",
                esc(&root),
                esc(&base),
                esc(&root.join("cache")),
                esc(&root.join("manifests")),
                esc(&root.join("mods.toml")),
            ),
        )
        .unwrap();
        let ctl = ModsCtl::new(Some(&cfg), &root);
        Fx {
            _dir: dir,
            mods,
            ctl,
        }
    }

    fn put(fx: &Fx, rel: &str, body: &str) {
        let p = fx.mods.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn wait(ctl: &ModsCtl) -> Value {
        let mut tries = 0u32;
        loop {
            let v = ctl.poll();
            if v["state"] != "running" {
                return v;
            }
            tries += 1;
            assert!(tries < 6000, "job hangs");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn names(v: &Value) -> Vec<String> {
        v["mods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn without_a_folder_the_model_asks_for_one() {
        let fx = fx();
        let v = fx.ctl.status().unwrap();
        assert_eq!(v["need_folder"], true);
        assert_eq!(v["folder"], Value::Null);
        assert!(v["mods"].as_array().unwrap().is_empty());
        assert_eq!(v["stale"], false);
    }

    #[test]
    fn a_folder_lists_mods_in_name_order_and_edits_follow() {
        let fx = fx();
        put(&fx, "002 b/Override/b.tga", "b");
        put(&fx, "001 a/Override/a.tga", "a");
        put(&fx, "003 variants/A/dialog.tlk", "1");
        put(&fx, "003 variants/B/dialog.tlk", "2");
        put(&fx, "001 a/readme.txt", "read me");
        let v = fx.ctl.set_folder(&fx.mods).unwrap();
        assert_eq!(v["need_folder"], false);
        assert_eq!(names(&v), ["001 a", "002 b", "003 variants"]);
        // The unmade choice is shown and keeps the mod disabled.
        let third = &v["mods"][2];
        assert_eq!(third["needs_choice"], true);
        assert_eq!(third["enabled"], false);
        assert_eq!(third["options"].as_array().unwrap().len(), 2);
        assert_eq!(v["mods"][0]["readmes"].as_array().unwrap().len(), 1);
        // Something is enabled and nothing is applied.
        assert_eq!(v["stale"], true);
        assert!(v["fingerprint"].is_string());

        let v = fx.ctl.move_mod("002 b", "001 a", false).unwrap();
        assert_eq!(names(&v), ["002 b", "001 a", "003 variants"]);
        let v = fx.ctl.set_enabled("001 a", false).unwrap();
        assert_eq!(v["mods"][1]["enabled"], false);
        let v = fx
            .ctl
            .set_options("003 variants", &["B".to_owned()])
            .unwrap();
        assert_eq!(v["mods"][2]["needs_choice"], false);
        let chosen: Vec<bool> = v["mods"][2]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["chosen"].as_bool().unwrap())
            .collect();
        assert_eq!(chosen, [false, true]);
        assert!(fx.ctl.set_enabled("nothing", true).is_err());
        let r = fx.ctl.readme("001 a", "readme.txt").unwrap();
        assert_eq!(r["text"], "read me");
        assert!(fx.ctl.readme("001 a", "Override/a.tga").is_err());
    }

    #[test]
    fn refresh_picks_up_a_new_mod_and_marks_it_new() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        put(&fx, "000 first/Override/z.tga", "z");
        fx.ctl.start_refresh().unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done");
        assert_eq!(done["kind"], "refresh");
        let v = &done["result"];
        assert_eq!(names(v), ["000 first", "001 a"]);
        assert_eq!(v["mods"][0]["badges"][0]["badge"], "New");
        assert_eq!(v["changes"][0], "New: 000 first");
        let v = fx.ctl.acknowledge().unwrap();
        assert!(v["mods"][0]["badges"].as_array().unwrap().is_empty());
    }

    #[test]
    fn apply_needed_appears_and_clears_after_a_resolve_only_apply() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        put(&fx, "002 b/Override/b.tga", "b");
        let v = fx.ctl.set_folder(&fx.mods).unwrap();
        assert_eq!(v["stale"], true);
        assert_eq!(v["applied"], Value::Null);

        fx.ctl.start_plan().unwrap();
        let plan = wait(&fx.ctl);
        assert_eq!(plan["state"], "done", "{plan}");
        assert_eq!(plan["result"]["mods"].as_array().unwrap().len(), 2);
        assert_eq!(plan["result"]["conflict_count"], 0);

        fx.ctl.start_apply(false).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done", "{done}");
        // Resolve-only: the set is named, but its asset cache is not built,
        // so the page still says Apply needed and Play with mods is not ready.
        let v = fx.ctl.status().unwrap();
        assert_eq!(v["applied"], v["fingerprint"]);
        assert_eq!(v["cache_built"], false);
        assert_eq!(v["stale"], true);
        assert_eq!(fx.ctl.modded_ready().unwrap()["ready"], false);

        // With the cache index in place the set counts as applied.
        let fp = v["fingerprint"].as_str().unwrap();
        let cfg_dir = fx._dir.path().join("cache");
        let ctl_paths = fx.ctl.paths().unwrap();
        let profile = cotoroid_resources::ContentProfile {
            id: ProfileId::K1Modded,
            install_root: ctl_paths.base.clone(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: Some(cotoroid_resources::ModSet::applied(
                &cfg_dir,
                &ctl_paths.base,
            )),
        };
        let dir = cotoroid_assets::cache::mod_set_cache_dir(
            &cfg_dir,
            &profile,
            StackOptions::default().texture_quality,
        )
        .unwrap()
        .unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.json"), "{}").unwrap();
        let v = fx.ctl.status().unwrap();
        assert_eq!(v["cache_built"], true);
        assert_eq!(v["stale"], false, "applied {fp}");
        assert_eq!(fx.ctl.modded_ready().unwrap()["ready"], true);

        // Any change to the list makes it stale again.
        let v = fx.ctl.set_enabled("002 b", false).unwrap();
        assert_eq!(v["stale"], true);
    }

    #[test]
    fn edits_are_refused_while_a_job_runs_and_a_second_job_is_refused() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        // Hold the running flag the way a job does.
        fx.ctl.running.store(true, Ordering::SeqCst);
        assert!(fx.ctl.set_enabled("001 a", false).is_err());
        assert!(fx.ctl.start_apply(false).is_err());
        fx.ctl.running.store(false, Ordering::SeqCst);
        assert!(fx.ctl.set_enabled("001 a", false).is_ok());
    }

    #[test]
    fn choosing_the_folder_runs_as_a_job_and_a_plan_does_not_block_edits() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        put(&fx, "002 b/Override/b.tga", "b");
        fx.ctl.start_set_folder(&fx.mods).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(done["kind"], "folder");
        assert_eq!(names(&done["result"]), ["001 a", "002 b"]);
        let missing = fx.mods.join("nowhere");
        fx.ctl.start_set_folder(&missing).unwrap();
        let failed = wait(&fx.ctl);
        assert_eq!(failed["state"], "failed");
        // A check only reads, so the list may change under it.
        fx.ctl.running.store(true, Ordering::SeqCst);
        lock(&fx.ctl.shared).kind = "plan";
        assert!(fx.ctl.set_enabled("001 a", false).is_ok());
        fx.ctl.running.store(false, Ordering::SeqCst);
    }

    /// A KEY file with no BIFs and no entries: the smallest install the
    /// resource stack opens, so an apply can build assets for it (none).
    fn empty_key() -> Vec<u8> {
        let mut key = Vec::new();
        key.extend_from_slice(b"KEY V1  ");
        for word in [0u32, 0, 64, 64, 0, 0] {
            key.extend_from_slice(&word.to_le_bytes());
        }
        key.resize(64, 0);
        key
    }

    #[test]
    fn an_apply_with_assets_on_an_empty_install_builds_an_empty_cache_and_clears_apply_needed() {
        let fx = fx();
        fs::write(fx._dir.path().join("base").join("chitin.key"), empty_key()).unwrap();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        assert_eq!(fx.ctl.status().unwrap()["stale"], true);
        fx.ctl.start_apply(true).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done", "{done}");
        assert!(
            done["notes"][0].as_str().unwrap().starts_with("Assets:"),
            "{done}"
        );
        let v = fx.ctl.status().unwrap();
        assert_eq!(v["applied"], v["fingerprint"]);
        assert_eq!(v["cache_built"], true);
        assert_eq!(v["stale"], false);
        assert_eq!(fx.ctl.modded_ready().unwrap()["ready"], true);
        // The list was acknowledged by the apply.
        assert!(v["mods"][0]["badges"].as_array().unwrap().is_empty());
        let v = fx.ctl.set_enabled("001 a", false).unwrap();
        assert_eq!(v["stale"], true);
    }

    #[test]
    fn an_apply_chooses_the_quicker_encoder_and_says_which() {
        let fx = fx();
        fs::write(fx._dir.path().join("base").join("chitin.key"), empty_key()).unwrap();
        // 8x8, 24 bits, so its blocks have to be encoded.
        let mut tga = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 8, 0, 24, 0x20];
        tga.extend((0..8 * 8 * 3).map(|n: u8| n));
        put(&fx, "001 a/Override/a.tga", "");
        fs::write(fx.mods.join("001 a/Override/a.tga"), tga).unwrap();
        fx.ctl.set_folder(&fx.mods).unwrap();
        fx.ctl.start_apply(true).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done", "{done}");
        let encoder = done["result"]["encoder"].as_str().unwrap_or_default();
        assert!(encoder.starts_with("BC7 on the "), "{done}");
        // Nothing is left to encode, so nothing is chosen.
        fx.ctl.start_apply(true).unwrap();
        let again = wait(&fx.ctl);
        assert_eq!(again["state"], "done", "{again}");
        assert!(again["result"]["encoder"].is_null(), "{again}");
    }

    #[test]
    fn an_apply_with_assets_removes_older_modded_caches_only() {
        let fx = fx();
        fs::write(fx._dir.path().join("base").join("chitin.key"), empty_key()).unwrap();
        let assets = |p: &str, n: &str| fx._dir.path().join("cache").join(p).join("assets").join(n);
        for (p, n) in [
            ("k1-modded", "oldset"),
            ("k1-modded", "olderset"),
            ("k1-vanilla", "v1"),
            ("k1-patched", "k1"),
        ] {
            fs::create_dir_all(assets(p, n).join("models")).unwrap();
            fs::write(assets(p, n).join("models/a.glb"), b"x").unwrap();
        }
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        fx.ctl.start_apply(true).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done", "{done}");
        assert!(
            done["notes"]
                .to_string()
                .contains("Removed 2 older mod-set caches"),
            "{done}"
        );
        assert!(!assets("k1-modded", "oldset").exists());
        assert!(!assets("k1-modded", "olderset").exists());
        assert!(assets("k1-vanilla", "v1").is_dir());
        assert!(assets("k1-patched", "k1").is_dir());
        assert_eq!(fx.ctl.modded_ready().unwrap()["ready"], true);
    }

    #[test]
    fn a_failed_asset_build_keeps_older_modded_caches() {
        let fx = fx();
        let old = fx._dir.path().join("cache/k1-modded/assets/oldset");
        fs::create_dir_all(&old).unwrap();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        fx.ctl.start_apply(true).unwrap();
        assert_eq!(wait(&fx.ctl)["state"], "failed");
        assert!(old.is_dir());
    }
    #[test]
    fn a_failed_asset_build_puts_the_previous_applied_set_back() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        // The synthetic base has no readable chitin.key, so the asset build
        // cannot open the modded profile.
        fx.ctl.start_apply(true).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "failed", "{done}");
        assert!(
            done["message"]
                .as_str()
                .unwrap()
                .contains("asset build failed")
        );
        let v = fx.ctl.status().unwrap();
        assert_eq!(v["applied"], Value::Null, "nothing stays applied");
        assert_eq!(v["stale"], true);
        assert_eq!(fx.ctl.modded_ready().unwrap()["ready"], false);
    }

    /// A job says it is done before its thread has gone; the controller waits for
    /// that thread, so nothing of a job is left running once the controller (or
    /// the next job) has taken over. Godot unloading the extension under a
    /// thread still in its code crashed the mods smoke at exit.
    #[test]
    fn a_finished_jobs_thread_is_joined() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        fx.ctl.start_refresh().unwrap();
        assert_eq!(wait(&fx.ctl)["state"], "done");
        fx.ctl.join_worker();
        // The job's thread held clones of these; joined, only the controller's are left.
        assert_eq!(Arc::strong_count(&fx.ctl.shared), 1);
        assert_eq!(Arc::strong_count(&fx.ctl.running), 1);
        assert!(fx.ctl.worker.lock().unwrap().is_none());
        // A next job keeps its own thread, joined in turn.
        fx.ctl.start_refresh().unwrap();
        assert_eq!(wait(&fx.ctl)["state"], "done");
        assert!(fx.ctl.worker.lock().unwrap().is_some());
        fx.ctl.join_worker();
        assert_eq!(Arc::strong_count(&fx.ctl.shared), 1);
    }

    #[test]
    fn a_new_job_clears_an_earlier_cancel() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        fx.ctl.cancel();
        fx.ctl.start_refresh().unwrap();
        let done = wait(&fx.ctl);
        // Starting a job resets the cancel flag, so it is not poisoned.
        assert_eq!(done["state"], "done");
        assert_eq!(done["total"], 0);
    }

    fn put_zip(fx: &Fx, name: &str) {
        use std::io::Write as _;
        let f = fs::File::create(fx.mods.join(name)).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("Override/z.tga", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"zzzz").unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn a_rescan_polls_plain_step_words_and_counts_that_end_at_the_total() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        put_zip(&fx, "002 z.zip");
        fx.ctl.set_folder(&fx.mods).unwrap();
        // Force a re-extraction so the zip is unpacked inside the job.
        fs::remove_dir_all(fx._dir.path().join("cache/mods/extract")).unwrap();
        let steps = Arc::new(Mutex::new(Vec::<(String, u64, u64)>::new()));
        {
            let p = Arc::clone(&fx.ctl.mods_progress);
            let steps = Arc::clone(&steps);
            fx.ctl.mods_progress.set_tick_hook(move || {
                let s = p.snapshot();
                steps.lock().unwrap().push((s.step(), s.done, s.total));
            });
        }
        fx.ctl.start_refresh().unwrap();
        let mut polled = Vec::new();
        loop {
            let v = fx.ctl.poll();
            if v["state"] != "running" {
                polled.push(v);
                break;
            }
            polled.push(v);
            std::thread::sleep(Duration::from_millis(2));
        }
        let end = polled.last().unwrap();
        assert_eq!(end["state"], "done", "{end}");
        let hook = steps.lock().unwrap();
        assert!(
            hook.iter()
                .any(|s| s.0 == "Unpacking 002 z.zip (2 of 2)" && s.2 == 2),
            "{hook:?}"
        );
        // Every running poll is sane: done never above total, fraction in range.
        for v in &polled {
            if v["state"] == "running" {
                assert!(v["done"].as_u64() <= v["total"].as_u64() || v["total"] == 0);
                let f = v["fraction"].as_f64().unwrap();
                assert!((-1.0..=1.0).contains(&f), "{v}");
            }
        }
        // Not running any more: the counters read zero.
        assert_eq!(end["total"], 0);
        assert!(end["elapsed_ms"] == 0);
    }

    #[test]
    fn cancelling_a_folder_choice_keeps_the_old_folder_and_leaves_no_partial() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        fx.ctl.set_folder(&fx.mods).unwrap();
        let other = fx._dir.path().join("other");
        fs::create_dir_all(&other).unwrap();
        {
            let f = fs::File::create(other.join("big.zip")).unwrap();
            let mut z = zip::ZipWriter::new(f);
            z.start_file("Override/q.tga", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut z, b"qq").unwrap();
            z.finish().unwrap();
        }
        let p = Arc::clone(&fx.ctl.mods_progress);
        fx.ctl.mods_progress.set_tick_hook(move || p.cancel());
        fx.ctl.start_set_folder(&other).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "cancelled", "{done}");
        let v = fx.ctl.status().unwrap();
        assert_eq!(
            v["folder"].as_str().unwrap().replace('\\', "/"),
            fx.mods.display().to_string().replace('\\', "/")
        );
        let extract = fx._dir.path().join("cache/mods/extract");
        let partial = fs::read_dir(&extract)
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.file_name().to_string_lossy().ends_with(".partial"))
            })
            .unwrap_or(false);
        assert!(!partial);
    }

    #[test]
    fn a_plan_and_an_apply_say_which_mod_they_are_applying() {
        let fx = fx();
        put(&fx, "001 a/Override/a.tga", "a");
        put(&fx, "002 b/Override/b.tga", "b");
        fx.ctl.set_folder(&fx.mods).unwrap();
        fx.ctl.start_apply(false).unwrap();
        let done = wait(&fx.ctl);
        assert_eq!(done["state"], "done", "{done}");
        let snap = fx.ctl.mods_progress.snapshot();
        assert_eq!(snap.phase, Phase::Saving);
    }

    #[test]
    fn the_model_offers_the_development_default_folder_without_creating_it() {
        let fx = fx();
        let v = fx.ctl.status().unwrap();
        let suggested = v["suggested_dev"].as_str().unwrap().replace('\\', "/");
        assert!(suggested.ends_with("/mods/k1"), "{suggested}");
        assert_eq!(v["game"], "k1");
        assert_eq!(v["suggested_dev_exists"], false);
        assert!(!fx.mods.join("k1").exists());
        fs::create_dir(fx.mods.join("k1")).unwrap();
        assert_eq!(fx.ctl.status().unwrap()["suggested_dev_exists"], true);
    }

    #[test]
    fn change_and_conflict_lines_name_the_mods() {
        assert_eq!(
            change_text(&Change::Renamed {
                from: "a".into(),
                to: "b".into()
            }),
            "Renamed: a is now b"
        );
        let c = Conflict::Overwrite {
            path: "override/x.2da".into(),
            mods: vec!["001".into(), "002".into()],
        };
        assert_eq!(
            conflict_text(&c),
            "override/x.2da is written by 001, then 002; the last one wins."
        );
        assert_eq!(conflict_kind(&c), "overwrite");
    }
}
