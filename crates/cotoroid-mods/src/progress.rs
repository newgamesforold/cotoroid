// SPDX-License-Identifier: GPL-3.0-or-later

//! What a long mod-manager job is doing, readable from another thread.
//!
//! A job (a rescan, a conflict check, an apply) is given a [`Progress`] through
//! [`crate::ModManager::progress`]. The job writes counts into it (mods done and
//! to do, bytes of the item in hand) and the page reads a [`Snapshot`] of it a
//! few times a second. There is no global state: the caller owns the value and
//! shares it with an `Arc`.
//!
//! The same value carries the cancel request. A job checks it between mods, once
//! per chunk while hashing and about every 20 ms while the archive tool runs; a
//! cancelled extraction kills the tool and leaves no `.partial` directory.

// Elapsed time is shown to the player only; it never reaches a result, a fingerprint or a cache.
// This is not a simulation crate (no wall-clock rule applies to display timing).
#![allow(clippy::disallowed_methods)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;

/// What the current mod is going through.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Nothing has started.
    #[default]
    Idle,
    /// Listing the mods folder.
    Listing,
    /// Hashing a mod to recognise it again.
    Checking,
    /// Extracting an archive into the private cache.
    Unpacking,
    /// Working out what the mod does.
    Reading,
    /// Replaying a mod onto the virtual install.
    Applying,
    /// Writing the resolved set.
    Saving,
    /// Comparing the mods with the applied set.
    Comparing,
    /// Opening the game install to resolve onto.
    Opening,
}

/// Everything a [`Snapshot`] shows. It lives behind one lock and each change is
/// one critical section, so a reader never sees half of one (a mod closed but
/// not yet counted made the bar fall back for a frame).
#[derive(Debug, Default)]
struct Inner {
    phase: Phase,
    done: u64,
    total: u64,
    bytes_done: u64,
    /// Zero means unknown.
    bytes_total: u64,
    item: String,
    /// Size of the item in hand, for text when no byte count is known.
    item_size: u64,
    item_started: Option<Instant>,
    /// A mod is in hand (between `item` and `finish_item`).
    item_open: bool,
    started: Option<Instant>,
}

type Hook = Box<dyn Fn() + Send + Sync>;

/// Shared progress and cancel flag of one job.
#[derive(Default)]
pub struct Progress {
    cancel: AtomicBool,
    inner: Mutex<Inner>,
    hook: Mutex<Option<Hook>>,
}

impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Progress")
            .field("snapshot", &self.snapshot())
            .finish_non_exhaustive()
    }
}

/// One reading of a [`Progress`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    /// What the current item is going through.
    pub phase: Phase,
    /// The mod in hand (file or folder name); empty between mods.
    pub item: String,
    /// Mods finished.
    pub done: u64,
    /// Mods to do (zero before the folder is listed).
    pub total: u64,
    /// Bytes of the item in hand that are done.
    pub bytes_done: u64,
    /// Bytes of the item in hand; zero when not known.
    pub bytes_total: u64,
    /// The item's size on disk (an archive's own size), when known.
    pub item_size: u64,
    /// Milliseconds since the item began.
    pub item_elapsed_ms: u64,
    /// Milliseconds since the job began.
    pub elapsed_ms: u64,
    /// Whether a cancel was asked for.
    pub cancelled: bool,
    /// Whether a mod is in hand (false between mods and when all are done).
    pub item_open: bool,
}

impl Snapshot {
    /// Where the item in hand is in the list, 1-based, never above the total.
    #[must_use]
    pub fn index(&self) -> u64 {
        (self.done + 1).min(self.total.max(1))
    }

    /// The finished fraction, 0 to 1: finished mods plus the share of the
    /// current one that is known. `None` while there is nothing to count.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn fraction(&self) -> Option<f64> {
        if self.total == 0 {
            return None;
        }
        // One mod goes through its phases in turn; each owns a slice of the mod's share so the
        // fraction only ever grows (hashing, then unpacking, then reading).
        let (base, span) = match self.phase {
            Phase::Checking => (0.0, 0.3),
            Phase::Unpacking => (0.3, 0.65),
            Phase::Reading => (0.95, 0.05),
            _ => (0.0, 1.0),
        };
        let share = if self.bytes_total > 0 {
            (self.bytes_done.min(self.bytes_total) as f64) / (self.bytes_total as f64)
        } else {
            0.0
        };
        let sub = if self.item_open {
            base + span * share
        } else {
            0.0
        };
        Some(((self.done as f64 + sub) / self.total as f64).clamp(0.0, 1.0))
    }

    /// True when the share of the current item cannot be told (an archive
    /// whose listing gave no sizes), so the bar can only show finished mods.
    #[must_use]
    pub fn item_unknown(&self) -> bool {
        self.phase == Phase::Unpacking && self.bytes_total == 0
    }

    /// The step in plain words, for example `Unpacking 004 Pack.7z (3 of 9)`.
    #[must_use]
    pub fn step(&self) -> String {
        let n = format!("({} of {})", self.index(), self.total.max(1));
        let item = if self.item.is_empty() {
            "the mod"
        } else {
            self.item.as_str()
        };
        match self.phase {
            Phase::Idle => String::new(),
            Phase::Listing => "Looking at the mods folder".to_owned(),
            Phase::Checking => format!("Checking {item} {n}"),
            Phase::Unpacking => format!("Unpacking {item} {n}"),
            Phase::Reading => format!("Reading {item} {n}"),
            Phase::Applying => format!("Applying {item} {n}"),
            Phase::Saving => "Saving the resolved set".to_owned(),
            Phase::Comparing => "Comparing with the applied set".to_owned(),
            Phase::Opening => "Reading the game files".to_owned(),
        }
    }

    /// A second line: bytes done of the item, or its size and the time spent
    /// when the byte count is not known. Empty when there is nothing useful.
    #[must_use]
    pub fn detail(&self) -> String {
        if self.bytes_total > 0 {
            return format!(
                "{} of {}",
                human_bytes(self.bytes_done.min(self.bytes_total)),
                human_bytes(self.bytes_total)
            );
        }
        if self.item_unknown() {
            let size = if self.item_size > 0 {
                format!("{} archive, ", human_bytes(self.item_size))
            } else {
                String::new()
            };
            return format!("{size}{} so far", clock(self.item_elapsed_ms));
        }
        String::new()
    }
}

/// `1.5 GB`, `340 MB`, `12 KB`, `5 B`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn human_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    let v = n as f64;
    if v >= KB * KB * KB {
        format!("{:.1} GB", v / (KB * KB * KB))
    } else if v >= KB * KB {
        format!("{:.0} MB", v / (KB * KB))
    } else if v >= KB {
        format!("{:.0} KB", v / KB)
    } else {
        format!("{n} B")
    }
}

/// `0:07`, `2:30`, `1:02:03`.
#[must_use]
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Progress {
    /// A fresh, shareable progress value.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Clears the counters, the cancel flag and the step, for the next job.
    pub fn reset(&self) {
        self.cancel.store(false, Ordering::SeqCst);
        let mut inner = self.lock();
        *inner = Inner {
            started: Some(Instant::now()),
            ..Inner::default()
        };
    }

    /// Asks the job to stop at its next check.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Whether [`Progress::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Reads the counters.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let inner = self.lock();
        let ms = |t: Option<Instant>| {
            t.map_or(0, |t| {
                u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
            })
        };
        Snapshot {
            phase: inner.phase,
            item: inner.item.clone(),
            done: inner.done,
            total: inner.total,
            bytes_done: inner.bytes_done,
            bytes_total: inner.bytes_total,
            item_size: inner.item_size,
            item_elapsed_ms: ms(inner.item_started),
            elapsed_ms: ms(inner.started),
            cancelled: self.is_cancelled(),
            item_open: inner.item_open,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // ---- written by the jobs ----

    /// Starts a stage that goes through `total` mods.
    pub(crate) fn begin(&self, phase: Phase, total: u64) {
        let mut inner = self.lock();
        inner.phase = phase;
        inner.done = 0;
        inner.total = total;
        inner.bytes_done = 0;
        inner.bytes_total = 0;
        inner.item.clear();
        inner.item_size = 0;
        inner.item_open = false;
        inner.started.get_or_insert_with(Instant::now);
    }

    /// The next mod, `item_size` bytes on disk (zero when not known).
    pub(crate) fn item(&self, phase: Phase, name: &str, item_size: u64) {
        let mut inner = self.lock();
        inner.phase = phase;
        inner.bytes_done = 0;
        inner.bytes_total = 0;
        name.clone_into(&mut inner.item);
        inner.item_size = item_size;
        inner.item_started = Some(Instant::now());
        inner.item_open = true;
    }

    /// Changes what the current mod is going through (same mod, new bytes).
    pub(crate) fn phase(&self, phase: Phase) {
        let mut inner = self.lock();
        inner.phase = phase;
        inner.bytes_done = 0;
        inner.bytes_total = 0;
    }

    /// The bytes of the current stage of the current mod (`total` zero: unknown).
    pub(crate) fn bytes(&self, done: u64, total: u64) {
        let mut inner = self.lock();
        inner.bytes_done = done;
        inner.bytes_total = total;
    }

    /// The current mod is finished.
    pub(crate) fn finish_item(&self) {
        let mut inner = self.lock();
        inner.item_open = false;
        inner.done += 1;
        inner.bytes_done = 0;
        inner.bytes_total = 0;
    }

    /// Runs the test hook, if one is set (called once per poll of a running
    /// archive tool, before the cancel check).
    pub(crate) fn tick(&self) {
        if let Some(hook) = self
            .hook
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            hook();
        }
    }

    /// Test hook: `hook` runs at every checkpoint of a running archive tool,
    /// before the cancel flag is read, so a test can cancel at a known place.
    #[doc(hidden)]
    pub fn set_tick_hook(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self
            .hook
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(hook));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_names_the_mod_and_its_place() {
        let p = Progress::new();
        p.reset();
        p.begin(Phase::Checking, 9);
        for _ in 0..2 {
            p.finish_item();
        }
        p.item(Phase::Unpacking, "004 Big.7z", 3 << 20);
        let s = p.snapshot();
        assert_eq!(s.step(), "Unpacking 004 Big.7z (3 of 9)");
        assert!(s.item_unknown());
        assert!(
            s.detail().starts_with("3 MB archive, 0:0"),
            "{}",
            s.detail()
        );
        p.bytes(1 << 20, 4 << 20);
        let s = p.snapshot();
        assert_eq!(s.detail(), "1 MB of 4 MB");
        let f = s.fraction().expect("fraction");
        assert!((f - ((2.0 + 0.3 + 0.65 * 0.25) / 9.0)).abs() < 1e-9, "{f}");
    }

    #[test]
    fn the_index_never_passes_the_total() {
        let p = Progress::new();
        p.begin(Phase::Applying, 2);
        p.finish_item();
        p.finish_item();
        assert_eq!(p.snapshot().index(), 2);
        assert_eq!(p.snapshot().fraction(), Some(1.0));
    }

    #[test]
    fn sizes_and_times_read_plainly() {
        assert_eq!(human_bytes(5), "5 B");
        assert_eq!(human_bytes(2048), "2 KB");
        assert_eq!(human_bytes(5 << 20), "5 MB");
        assert_eq!(human_bytes(3 << 30), "3.0 GB");
        assert_eq!(clock(7_000), "0:07");
        assert_eq!(clock(150_000), "2:30");
        assert_eq!(clock(3_723_000), "1:02:03");
    }

    /// The bar of a scan, read from another thread at any moment, never falls
    /// and never loses its count: every change is seen whole.
    #[test]
    fn a_reader_never_sees_the_bar_fall() {
        const MODS: u64 = 200_000;
        let p = Progress::new();
        p.begin(Phase::Checking, MODS);
        let job = Arc::clone(&p);
        let writer = std::thread::spawn(move || {
            for _ in 0..MODS {
                job.item(Phase::Checking, "m", 8);
                job.bytes(8, 8);
                job.phase(Phase::Unpacking);
                job.bytes(0, 4);
                job.bytes(4, 4);
                job.phase(Phase::Reading);
                job.finish_item();
            }
        });
        let mut last = 0.0;
        while last < 1.0 {
            let s = p.snapshot();
            let f = s.fraction().expect("counted");
            assert!(f >= last, "fell from {last} to {f}: {s:?}");
            last = f;
        }
        writer.join().expect("the writer");
    }

    #[test]
    fn reset_clears_a_cancel() {
        let p = Progress::new();
        p.cancel();
        assert!(p.is_cancelled());
        p.reset();
        assert!(!p.is_cancelled());
    }
}
