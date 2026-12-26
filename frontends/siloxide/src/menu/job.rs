// SPDX-License-Identifier: GPL-3.0-or-later
//! Slow work on threads of their own.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use cotoroid_frontend::session::SessionError;

/// Tells work that nobody wants what it does any more.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    #[must_use]
    pub fn is_wanted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Work on a thread. If it is dropped, the thread is told to stop, and nobody waits for it.
#[derive(Debug)]
pub struct Job<T> {
    thread: Option<JoinHandle<Result<T, SessionError>>>,
    stop: Stop,
}

impl<T: Send + 'static> Job<T> {
    /// Begin to work. `name` is the thread's.
    pub fn start(
        name: &str,
        work: impl FnOnce(&Stop) -> Result<T, SessionError> + Send + 'static,
    ) -> Result<Self, SessionError> {
        let stop = Stop::default();
        let told = stop.clone();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || work(&told))
            .map_err(|error| SessionError(format!("cannot begin to {name}: {error}")))?;
        Ok(Self {
            thread: Some(thread),
            stop,
        })
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// What came of it. Waits until it is done.
    pub fn finish(mut self) -> Result<T, SessionError> {
        let broken = || Err(SessionError("the program made a mistake there".to_owned()));
        match self.thread.take() {
            Some(thread) => thread.join().unwrap_or_else(|_| broken()),
            None => broken(),
        }
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.0.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_that_nobody_wants_is_told_so() -> Result<(), SessionError> {
        let (tell, told) = std::sync::mpsc::channel();
        let job = Job::start("wait", move |stop| {
            while !stop.is_wanted() {
                std::thread::yield_now();
            }
            tell.send(true)
                .map_err(|error| SessionError(error.to_string()))
        })?;
        assert!(!job.is_done());
        drop(job);
        assert_eq!(told.recv(), Ok(true));
        assert_eq!(Job::start("work", |_| Ok(3))?.finish()?, 3);
        Ok(())
    }
}
