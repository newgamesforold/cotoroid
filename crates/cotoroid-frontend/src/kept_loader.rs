// SPDX-License-Identifier: GPL-3.0-or-later

//! The kept modules' content after a save load (ADR-0031 amendment 34).
//!
//! `session_save::open_saved_with` restores the current world at once and
//! leaves the kept modules' content for later
//! (`world_save::restore_world_deferring`). A [`KeptLoader`] builds it on a
//! thread of its own while the game runs (`world_save::attach_deferred`, on
//! copies of the kept worlds and its own resource stack), and
//! `CotoroidWorld` puts it in between ticks once it is built. Until then:
//!
//! * a module change into a kept module waits for it ([`DeferredContent`]);
//! * a save waits for it (`CotoroidWorld::finish_kept`);
//! * a build that fails (the install changed since the save) leaves the
//!   kept modules without content: entering one and saving are refused, and
//!   the reason is in the log, `last_error` and `kept_failure`, from which
//!   the frontend ends the run with the bring-forward choice (ADR-0031
//!   amendment 35).
//!
//! The content is what the files give, so when it arrives changes nothing
//! the run does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use cotoroid_core::DeferredContent;
use cotoroid_core::World;
use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::world_save::{DeferredKept, RestoreContext, RestorePhases, attach_deferred};
use cotoroid_resources::ResourceManager;

/// What the build thread has made.
#[derive(Debug)]
enum State {
    Building,
    Built(Result<BTreeMap<String, Arc<World>>, String>),
}

/// Builds the kept modules' content of one restore on a thread of its own.
#[derive(Debug)]
pub struct KeptLoader {
    state: Mutex<State>,
    ready: Condvar,
    originals: BTreeMap<String, Arc<World>>,
    modules: BTreeSet<String>,
    /// Set when the game closes or loads again: the build stops before its
    /// next module.
    stop: AtomicBool,
}

/// The build thread of a [`KeptLoader`]. Dropping it stops the build before
/// its next module and waits for the thread, so that it never runs while
/// the game unloads the library its code is in.
#[derive(Debug)]
pub struct KeptJob {
    loader: Arc<KeptLoader>,
    handle: Option<JoinHandle<()>>,
}

impl KeptJob {
    /// The loader the thread builds for.
    #[must_use]
    pub fn loader(&self) -> &Arc<KeptLoader> {
        &self.loader
    }
}

impl Drop for KeptJob {
    fn drop(&mut self) {
        self.loader.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Asks the build to stop between modules.
struct StopWhen<'a>(&'a AtomicBool);

impl RestorePhases for StopWhen<'_> {
    fn stop(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

impl KeptLoader {
    /// Starts building `deferred` with `manager` (a stack over the
    /// profile's providers, its own: the thread switches its module) and the
    /// run's talk table.
    #[must_use]
    pub fn start(
        deferred: DeferredKept,
        mut manager: ResourceManager,
        profile: String,
        talk: Option<Arc<TalkTable>>,
    ) -> KeptJob {
        let originals = deferred.originals().clone();
        let loader = Arc::new(Self {
            state: Mutex::new(State::Building),
            ready: Condvar::new(),
            modules: originals.keys().cloned().collect(),
            originals,
            stop: AtomicBool::new(false),
        });
        let worker = Arc::clone(&loader);
        let spawned = std::thread::Builder::new()
            .name("kept-modules".into())
            .spawn(move || {
                let built = attach_deferred(
                    &deferred,
                    RestoreContext {
                        manager: &mut manager,
                        profile: &profile,
                        talk,
                        module_source: None,
                    },
                    &mut StopWhen(&worker.stop),
                )
                .map_err(|e| format!("{} ({})", e, e.code()));
                worker.finish(built);
            });
        let handle = match spawned {
            Ok(h) => Some(h),
            Err(e) => {
                loader.finish(Err(format!("the kept modules' thread did not start: {e}")));
                None
            }
        };
        KeptJob { loader, handle }
    }

    fn finish(&self, built: Result<BTreeMap<String, Arc<World>>, String>) {
        if let Ok(mut state) = self.state.lock() {
            *state = State::Built(built);
        }
        self.ready.notify_all();
    }

    /// The kept modules as the restore left them (what the built ones
    /// replace).
    #[must_use]
    pub fn originals(&self) -> &BTreeMap<String, Arc<World>> {
        &self.originals
    }

    /// The build's result once it is done (`None` while it runs).
    #[must_use]
    pub fn try_result(&self) -> Option<Result<BTreeMap<String, Arc<World>>, String>> {
        match &*self.state.lock().ok()? {
            State::Building => None,
            State::Built(r) => Some(r.clone()),
        }
    }

    /// The build's result, waiting for it.
    pub fn wait(&self) -> Result<BTreeMap<String, Arc<World>>, String> {
        let Ok(mut state) = self.state.lock() else {
            return Err("the kept modules' lock is poisoned".into());
        };
        loop {
            if let State::Built(r) = &*state {
                return r.clone();
            }
            state = match self.ready.wait(state) {
                Ok(s) => s,
                Err(_) => return Err("the kept modules' lock is poisoned".into()),
            };
        }
    }
}

impl DeferredContent for KeptLoader {
    fn pending(&self, module: &str) -> bool {
        self.modules.contains(module)
    }

    fn attached(&self, module: &str, kept: &Arc<World>) -> Result<Arc<World>, String> {
        let same = self
            .originals
            .get(module)
            .is_some_and(|o| Arc::ptr_eq(o, kept));
        if !same {
            return Err(format!(
                "kept module `{module}` is not the one the load left"
            ));
        }
        let built = self.wait()?;
        built
            .get(module)
            .cloned()
            .ok_or_else(|| format!("kept module `{module}` was not built"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loader(modules: &[&str]) -> (Arc<KeptLoader>, BTreeMap<String, Arc<World>>) {
        let originals: BTreeMap<String, Arc<World>> = modules
            .iter()
            .map(|m| ((*m).to_owned(), Arc::new(World::new(0))))
            .collect();
        let l = Arc::new(KeptLoader {
            state: Mutex::new(State::Building),
            ready: Condvar::new(),
            modules: originals.keys().cloned().collect(),
            originals: originals.clone(),
            stop: AtomicBool::new(false),
        });
        (l, originals)
    }

    #[test]
    fn a_module_change_waits_for_the_build_and_takes_the_built_world() {
        let (l, originals) = loader(&["a", "b"]);
        assert!(l.pending("a") && !l.pending("c"));
        assert!(l.try_result().is_none());
        let built: BTreeMap<String, Arc<World>> = originals
            .keys()
            .map(|k| (k.clone(), Arc::new(World::new(1))))
            .collect();
        let worker = Arc::clone(&l);
        let expected = Arc::clone(&built["a"]);
        let t = std::thread::spawn(move || worker.finish(Ok(built)));
        let got = l.attached("a", &originals["a"]).expect("built");
        t.join().expect("joins");
        assert!(Arc::ptr_eq(&got, &expected));
        assert!(l.try_result().is_some_and(|r| r.is_ok()));
    }

    #[test]
    fn a_failed_build_or_another_world_refuses_the_module_change() {
        let (l, originals) = loader(&["a"]);
        let other = Arc::new(World::new(0));
        assert!(
            l.attached("a", &other).is_err(),
            "not the world the load left"
        );
        l.finish(Err("content differs".into()));
        assert_eq!(
            l.attached("a", &originals["a"]).expect_err("failed"),
            "content differs"
        );
    }
}
