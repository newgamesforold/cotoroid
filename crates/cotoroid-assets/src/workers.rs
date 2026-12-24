// SPDX-License-Identifier: GPL-3.0-or-later

//! Worker threads that end with the work they were started for.
//!
//! rayon's global pool starts its threads on first use and never stops them.
//! That is fine in the CLI, but the Godot extension is unloaded while the
//! process still runs: a pool thread that is in our code at that moment (a
//! worker between two polls for work is enough) crashes the process with an
//! access violation. Dropping a [`rayon::ThreadPool`] is not enough either, as
//! it only asks its threads to stop. So a build runs on a pool of its own, whose
//! threads are joined before the build returns.

use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use crate::AssetError;

/// A pool and the handles of its threads, which are joined when this is dropped.
#[derive(Default)]
struct Workers {
    pool: Option<rayon::ThreadPool>,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

impl Workers {
    fn start() -> Result<Self, AssetError> {
        // Made before the threads: if one cannot be started, those that were are
        // joined when this goes (rayon tells them to stop).
        let mut workers = Self::default();
        let pool = rayon::ThreadPoolBuilder::new()
            .spawn_handler(|thread| {
                let handle = std::thread::Builder::new()
                    .name(format!("assets-{}", thread.index()))
                    .spawn(|| thread.run())?;
                workers
                    .handles
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(handle);
                Ok(())
            })
            .build()
            .map_err(|e| AssetError::Workers(e.to_string()))?;
        workers.pool = Some(pool);
        Ok(workers)
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // Dropping the pool tells its threads to stop; then each is waited for.
        self.pool = None;
        let handles = self
            .handles
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for handle in handles.drain(..) {
            // rayon aborts on a panic outside a job, and hands one inside a job to
            // the caller, so there is nothing to report here.
            let _ = handle.join();
        }
    }
}

/// Runs `op` with rayon's parallel iterators on threads of its own, which have
/// all ended when this returns (or unwinds). Called on a rayon thread already,
/// it runs `op` there.
///
/// # Errors
///
/// The threads cannot be started.
pub(crate) fn on_own_workers<R: Send>(op: impl FnOnce() -> R + Send) -> Result<R, AssetError> {
    if rayon::current_thread_index().is_some() {
        return Ok(op());
    }
    let workers = Workers::start()?;
    let pool = workers.pool.as_ref().expect("set by start");
    Ok(pool.install(op))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts a thread when it has really ended: thread locals are dropped at
    /// the very end of the thread.
    struct CountsItsEnd;
    static ENDED: AtomicUsize = AtomicUsize::new(0);
    impl Drop for CountsItsEnd {
        fn drop(&mut self) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            ENDED.fetch_add(1, Ordering::SeqCst);
        }
    }
    thread_local!(static MARK: CountsItsEnd = const { CountsItsEnd });

    #[test]
    fn every_worker_has_ended_when_the_work_returns() {
        let threads = on_own_workers(|| {
            rayon::broadcast(|_| MARK.with(|_| ()));
            assert_eq!((0..1000).into_par_iter().sum::<usize>(), 499_500);
            rayon::current_num_threads()
        })
        .expect("workers");
        assert_eq!(ENDED.load(Ordering::SeqCst), threads);
    }

    #[test]
    fn work_on_a_pool_stays_on_it() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("pool");
        let n = pool.install(|| on_own_workers(rayon::current_num_threads));
        assert_eq!(n.expect("workers"), 1);
    }

    #[test]
    fn a_panic_in_the_work_reaches_the_caller() {
        let r = std::panic::catch_unwind(|| on_own_workers(|| panic!("boom")).map(|(): ()| ()));
        assert!(r.is_err());
    }
}
