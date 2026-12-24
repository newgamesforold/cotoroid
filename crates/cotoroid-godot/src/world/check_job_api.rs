// SPDX-License-Identifier: GPL-3.0-or-later

//! The check of a save made with other content (`check_saved`) on a worker
//! thread. It restores the save once or twice to see how it fits, which on a
//! late save takes as long as loading it; on the main thread the game stood
//! still meanwhile, before the player was asked anything. The same check, in
//! steps: `check_saved_start` starts it, `check_saved_done` says whether it
//! has ended, `check_saved_finish` gives what `check_saved` would have.
//! Nothing of the running world is read or changed.
//!
//! What a check brought forward is kept until the player has chosen
//! (`keep_checked`; ADR-0031 amendment 42): the load of that save takes it in
//! place of restoring the save again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use cotoroid_core::world_save::RestorePhases;

use super::*;
use crate::load_progress::{LoadProgress, RestoreProgress};
use crate::session_save::{self, CheckedForward, SaveCheck};

/// What a check answers, with the world it brought forward.
pub(super) type Checked = (SaveCheck, Option<CheckedForward>);

/// What the last check brought forward, until the load that follows takes it
/// or the player chooses something else. A static: the question may be asked
/// on the title after the game scene checked, and the load then starts in
/// another world node.
static KEPT: Mutex<Option<CheckedForward>> = Mutex::new(None);

/// Keeps what a check brought forward (`None` forgets the one before).
pub(super) fn keep_checked(checked: Option<CheckedForward>) {
    let before = std::mem::replace(
        &mut *KEPT.lock().unwrap_or_else(PoisonError::into_inner),
        checked,
    );
    drop(before);
}

/// Takes it for a load. The load itself sees whether it serves.
pub(super) fn take_checked() -> Option<CheckedForward> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// The exact trial's share of the bar. It mostly ends at the first script
/// that differs, early in the first world.
const EXACT_SHARE: f64 = 0.15;

/// How far the two trials are.
#[derive(Debug, Default)]
struct CheckProgress {
    exact: Arc<LoadProgress>,
    forward: Arc<LoadProgress>,
}

impl CheckProgress {
    /// How much of the check is done, 0 to 1. It never goes back: the second
    /// trial starts only when the first has ended, wherever that was.
    fn fraction(&self) -> f64 {
        let forward = self.forward.fraction();
        if forward > 0.0 {
            EXACT_SHARE + (1.0 - EXACT_SHARE) * forward
        } else {
            EXACT_SHARE * self.exact.fraction()
        }
    }
}

/// Follows a trial, and stops it when the check is no longer wanted.
#[derive(Debug)]
struct Stoppable {
    inner: RestoreProgress,
    stop: Arc<AtomicBool>,
}

impl RestorePhases for Stoppable {
    fn mark(&mut self, phase: &'static str) {
        self.inner.mark(phase);
    }

    fn world(&mut self, module: Option<&str>) {
        self.inner.world(module);
    }

    fn part(&mut self, done: usize, total: usize) {
        self.inner.part(done, total);
    }

    fn stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// The check running on its thread. Dropped (cancelled, or the game
/// closing), it stops before the next module of the save and waits for the
/// thread, which must not outlive the library.
#[derive(Debug)]
pub(crate) struct CheckJob {
    thread: Option<JoinHandle<Result<Checked, SessionError>>>,
    progress: Arc<CheckProgress>,
    stop: Arc<AtomicBool>,
}

impl CheckJob {
    fn start(
        config: cotoroid_resources::ResolvedConfig,
        path: String,
    ) -> Result<Self, SessionError> {
        let progress = Arc::new(CheckProgress::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopped) = (progress.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("save-check".into())
            .spawn(move || {
                session_save::check_saved_observed(&config, &path, &mut |header| {
                    let kept = header.kept_modules.len();
                    let follow = |to: &Arc<LoadProgress>, forward| {
                        Box::new(Stoppable {
                            inner: RestoreProgress::new(to.clone(), kept + 1, kept, forward),
                            stop: stopped.clone(),
                        })
                    };
                    (follow(&shared.exact, false), follow(&shared.forward, true))
                })
            })
            .map_err(|e| SessionError(format!("cannot start the check: {e}")))?;
        Ok(Self {
            thread: Some(thread),
            progress,
            stop,
        })
    }

    fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    fn join(mut self) -> Result<Checked, SessionError> {
        match self.thread.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(SessionError("the check's thread panicked".into())),
            None => Err(SessionError("no check is running".into())),
        }
    }
}

impl Drop for CheckJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Starts `check_saved(profile, file)` on a worker thread. One that was
    /// cancelled and still runs is waited for (it stops at the next module
    /// of its save). False, with `last_error()` set, when it cannot start.
    #[func]
    fn check_saved_start(&mut self, profile: GString, file: GString) -> bool {
        self.check_job = None;
        keep_checked(None);
        let started = session_save::saved_file(&file.to_string()).and_then(|path| {
            let config = self.save_configuration(&profile.to_string())?;
            CheckJob::start(config, path)
        });
        match started {
            Ok(job) => {
                self.check_job = Some(job);
                self.saved_error(Ok(()))
            }
            Err(e) => self.saved_error(Err(e)),
        }
    }

    /// How much of the check is done, 0 to 1 (1 when none runs). It never
    /// goes back.
    #[func]
    fn check_saved_progress(&self) -> f64 {
        self.check_job
            .as_ref()
            .map_or(1.0, |job| job.progress.fraction())
    }

    /// Whether the check has ended (true when none runs).
    #[func]
    fn check_saved_done(&self) -> bool {
        self.check_job.as_ref().is_none_or(CheckJob::finished)
    }

    /// The answer of the check `check_saved_start` began, as `check_saved`
    /// gives it; waits for it when it has not ended.
    #[func]
    fn check_saved_finish(&mut self) -> VarDictionary {
        let checked = match self.check_job.take() {
            Some(job) => job.join(),
            None => Err(SessionError("no check is running".into())),
        };
        self.checked_dictionary(checked)
    }

    /// The check is no longer wanted: it stops at the next module of the
    /// save, and nobody waits for it here.
    #[func]
    fn check_saved_cancel(&mut self) {
        if let Some(job) = &self.check_job {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    /// The player chose not to load the save that was checked: what the
    /// check brought forward is let go.
    #[func]
    fn check_saved_forget(&mut self) {
        keep_checked(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_goes_on_when_the_second_trial_starts() {
        let p = CheckProgress::default();
        let mut exact = RestoreProgress::new(p.exact.clone(), 3, 2, false);
        let mut seen = vec![p.fraction()];
        exact.world(None);
        seen.push(p.fraction());
        let mut forward = RestoreProgress::new(p.forward.clone(), 3, 2, true);
        seen.push(p.fraction());
        for _ in 0..3 {
            forward.world(None);
            seen.push(p.fraction());
        }
        assert_eq!(seen[0], 0.0);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
        assert!(seen[1] < EXACT_SHARE && seen[5] > 0.5, "{seen:?}");
    }

    #[test]
    fn a_check_no_longer_wanted_stops() {
        let stop = Arc::new(AtomicBool::new(false));
        let phases = Stoppable {
            inner: RestoreProgress::new(Arc::new(LoadProgress::default()), 1, 0, true),
            stop: stop.clone(),
        };
        assert!(!phases.stop());
        stop.store(true, Ordering::Relaxed);
        assert!(phases.stop());
    }
}
