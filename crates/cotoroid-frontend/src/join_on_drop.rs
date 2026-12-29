// SPDX-License-Identifier: GPL-3.0-or-later

//! A worker thread that is waited for when its owner goes.
//!
//! Godot unloads the extension at exit. A thread still running the extension's
//! code then (even one that has sent its result and is only on its way out)
//! crashes the process with an access violation; the mods smoke did, under
//! load. So no thread the extension starts may outlive the object that started
//! it: hold its handle in a [`JoinOnDrop`].
//!
//! The same goes for a thread pool: rayon's global pool never stops, so nothing
//! the extension calls may use it. `cotoroid-assets` builds run on workers of
//! their own that end with the build (`cotoroid_assets` `workers.rs`).

use std::thread::JoinHandle;

/// A thread's handle, joined when dropped (at once if it has ended).
pub struct JoinOnDrop<T>(Option<JoinHandle<T>>);

impl<T> JoinOnDrop<T> {
    pub const fn new(handle: JoinHandle<T>) -> Self {
        Self(Some(handle))
    }

    /// Whether the thread has ended, so that `join` need not wait.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.0.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits for the thread and takes its value (`Err` when it panicked).
    pub fn join(mut self) -> std::thread::Result<T> {
        match self.0.take() {
            Some(handle) => handle.join(),
            None => unreachable!("the handle is only taken here and in drop"),
        }
    }
}

impl<T> Drop for JoinOnDrop<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            // A panic was the thread's; nothing is left to report to anyone.
            let _ = handle.join();
        }
    }
}

impl<T> std::fmt::Debug for JoinOnDrop<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JoinOnDrop")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[test]
    fn dropping_waits_for_the_thread() {
        let ended = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ended);
        let job = JoinOnDrop::new(std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            flag.store(true, Ordering::SeqCst);
        }));
        drop(job);
        assert!(
            ended.load(Ordering::SeqCst),
            "drop returned before the thread ended"
        );
        // The thread's clone of the flag is gone with it.
        assert_eq!(Arc::strong_count(&ended), 1);
    }

    #[test]
    fn join_gives_the_value_and_a_panic_is_an_error() {
        assert_eq!(JoinOnDrop::new(std::thread::spawn(|| 7)).join().unwrap(), 7);
        let panicked = JoinOnDrop::new(std::thread::spawn(|| -> u8 { panic!("boom") }));
        assert!(panicked.join().is_err());
        // Dropping a panicked thread does not panic either.
        drop(JoinOnDrop::new(std::thread::spawn(|| panic!("boom"))));
    }
}
