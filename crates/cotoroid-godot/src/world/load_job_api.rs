// SPDX-License-Identifier: GPL-3.0-or-later

//! A save loaded on a worker thread, so the
//! loading screen keeps moving while the core restores it. The same restore
//! as `load_saved`, in three steps: `load_saved_start` starts it,
//! `load_saved_done` says whether it has ended, `load_saved_finish` installs
//! the restored world (on the main thread, as `load_saved` does). Nothing
//! reads or steps the world meanwhile: the thread builds a new one and the
//! running world, if any, is replaced only by `load_saved_finish`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use cotoroid_core::world_save::RestorePhases;
use cotoroid_save::native::NativeHeader;

use super::*;
use crate::load_progress::{LoadProgress, RestoreProgress};
use crate::session::ModuleSession;
use crate::session_save::{self, LoadMode};

/// The restore running on its thread. Dropped (the game closing), it waits
/// for the thread, which must not outlive the library.
pub(crate) struct LoadJob {
    thread: Option<JoinHandle<Result<ModuleSession, SessionError>>>,
    progress: Arc<LoadProgress>,
    request: LoadRequest,
}

/// What a load opens: the save and how, on what content.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LoadRequest {
    config: cotoroid_resources::ResolvedConfig,
    file: String,
    path: String,
    mode: LoadMode,
}

/// The load the title began for the game scene (`load_saved_ahead`), until
/// that scene takes it. One at a time.
static AHEAD: Mutex<Option<LoadJob>> = Mutex::new(None);

fn ahead() -> MutexGuard<'static, Option<LoadJob>> {
    AHEAD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Drops the load begun ahead, if any, waiting for its thread: another world
/// was loaded (what it read may be out of date), or the library unloads.
pub(super) fn forget_ahead() {
    let job = ahead().take();
    drop(job);
}

/// The load begun ahead when it is `request`; another one is dropped.
fn take_ahead(request: &LoadRequest) -> Option<LoadJob> {
    let job = ahead().take();
    job.filter(|job| job.request == *request)
}

impl LoadJob {
    fn start(request: LoadRequest) -> Result<Self, SessionError> {
        let progress = Arc::new(LoadProgress::default());
        let shared = progress.clone();
        let LoadRequest {
            config, path, mode, ..
        } = request.clone();
        // What the check before it brought forward (ADR-0031 amendment 42).
        let checked = check_job_api::take_checked();
        let mut observe = move |header: Option<&NativeHeader>, restored: bool| {
            let (worlds, kept) = if restored {
                (1, 0)
            } else {
                session_save::worlds_to_build(header, mode)
            };
            let forward = mode == LoadMode::BringForward;
            Box::new(RestoreProgress::new(shared.clone(), worlds, kept, forward))
                as Box<dyn RestorePhases>
        };
        let thread = std::thread::Builder::new()
            .name("save-load".into())
            .spawn(move || {
                session_save::open_saved_observed(
                    &config,
                    &path,
                    false,
                    0,
                    mode,
                    checked,
                    &mut observe,
                )
            })
            .map_err(|e| SessionError(format!("cannot start the load: {e}")))?;
        Ok(Self {
            thread: Some(thread),
            progress,
            request,
        })
    }

    fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    fn join(mut self) -> Result<ModuleSession, SessionError> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(SessionError("the load thread panicked".into())),
            None => Err(SessionError("no load is running".into())),
        }
    }
}

impl Drop for LoadJob {
    fn drop(&mut self) {
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl std::fmt::Debug for LoadJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoadJob")
    }
}

impl CotoroidWorld {
    fn load_request(
        &self,
        profile: &GString,
        file: &GString,
        mode: &GString,
    ) -> Result<LoadRequest, SessionError> {
        let mode = LoadMode::parse(&mode.to_string())
            .ok_or_else(|| SessionError(format!("no load mode `{mode}`: exact, forward or own")))?;
        let file = file.to_string();
        let path = session_save::saved_file(&file)?;
        let config = self.save_configuration(&profile.to_string())?;
        Ok(LoadRequest {
            config,
            file,
            path,
            mode,
        })
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Starts loading the save the menu listed, `file` (a name from
    /// `list_saves`, never a path), on a worker thread, exactly as
    /// `load_saved_mode` does in `mode`. Goes on with the load
    /// `load_saved_ahead` began when it is the same one. False, with
    /// `last_error()` set, when it cannot start (an unknown profile, name or
    /// mode, a load already running).
    #[func]
    fn load_saved_start(&mut self, profile: GString, file: GString, mode: GString) -> bool {
        if self.load_job.is_some() {
            return self.saved_error(Err(SessionError("a load is already running".into())));
        }
        let started =
            self.load_request(&profile, &file, &mode)
                .and_then(|request| match take_ahead(&request) {
                    Some(job) => Ok(job),
                    None => LoadJob::start(request),
                });
        match started {
            Ok(job) => {
                self.load_job = Some(job);
                self.saved_error(Ok(()))
            }
            Err(e) => self.saved_error(Err(e)),
        }
    }

    /// Starts the same load before the scene that will show it exists: the
    /// title calls it when the player chooses a save, and the game scene's
    /// world goes on with it (`load_saved_start`), so the restore runs while
    /// the menu fades and the scene changes. False when it cannot start;
    /// `load_saved_start` then says why. This world takes nothing from it.
    #[func]
    fn load_saved_ahead(&mut self, profile: GString, file: GString, mode: GString) -> bool {
        forget_ahead();
        let Ok(job) = self
            .load_request(&profile, &file, &mode)
            .and_then(LoadJob::start)
        else {
            return false;
        };
        *ahead() = Some(job);
        true
    }

    /// How much of the load `load_saved_start` began is done, 0 to 1
    /// (1 when none runs). It never goes back.
    #[func]
    fn load_saved_progress(&self) -> f64 {
        self.load_job
            .as_ref()
            .map_or(1.0, |job| job.progress.fraction())
    }

    /// About how many milliseconds that whole load takes, to give it its
    /// share of a progress bar; 0 until the save's header is read.
    #[func]
    fn load_saved_expected_ms(&self) -> i64 {
        self.load_job
            .as_ref()
            .map_or(0, |job| i64::from(job.progress.expected_ms()))
    }

    /// Whether the load `load_saved_start` began has ended (true when none
    /// runs).
    #[func]
    fn load_saved_done(&self) -> bool {
        self.load_job.as_ref().is_none_or(LoadJob::finished)
    }

    /// Waits for the load `load_saved_start` began and installs its world,
    /// as `load_saved_mode` would have. False, with `last_error()` set, when the
    /// load failed: the current world is left as it was.
    #[func]
    fn load_saved_finish(&mut self) -> bool {
        let Some(job) = self.load_job.take() else {
            return self.saved_error(Err(SessionError("no load is running".into())));
        };
        let (mode, file) = (job.request.mode, job.request.file.clone());
        let result = job.join();
        self.install_saved(result, mode, &file)
    }
}
