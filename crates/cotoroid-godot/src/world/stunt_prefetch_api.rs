// SPDX-License-Identifier: GPL-3.0-or-later

//! A read-only look at which stunt variant models the loaded module's
//! conversations may stage, so `scripts/module.gd` can resolve (and convert)
//! them while the module loads instead of at the first cutscene.
//!
//! * [`CotoroidWorld::module_stunt_models`]: `"body_model|stunt_model"` pairs,
//!   the arguments of `stunt_model_path`.
//!
//! Nothing here changes the world, steps it, or touches a hash, a save or the
//! protocol. Best effort: a participant the module does not hold (an `owner`,
//! or a creature that only arrives later) is left out.

use cotoroid_frontend::stunt_pairs::world_stunt_pairs;
use godot::prelude::*;

use super::CotoroidWorld;
use crate::join_on_drop::JoinOnDrop;

/// A value opened from a cache directory on a background thread (the stunt
/// variants: reading the cache's `index.json`, tens of megabytes, took 80 ms
/// warm and about 0.4 s cold on the main thread at the first stunt lookup of a
/// load). [`Self::prepare`] starts the open as
/// soon as the cache directory is known; [`Self::get`] waits for it at the
/// first use. Kept while the directory stays the same, so a later load of the
/// same cache does not read the index again. A background open replaced or
/// dropped is waited for: no thread may outlive the extension (see
/// [`crate::join_on_drop`]).
pub(crate) struct CacheOpenSlot<V> {
    dir: Option<std::path::PathBuf>,
    state: SlotState<V>,
}

enum SlotState<V> {
    Empty,
    Opening(JoinOnDrop<V>),
    Ready(V),
}

impl<V> std::fmt::Debug for CacheOpenSlot<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = match self.state {
            SlotState::Empty => "empty",
            SlotState::Opening(_) => "opening",
            SlotState::Ready(_) => "ready",
        };
        f.debug_struct("CacheOpenSlot")
            .field("dir", &self.dir)
            .field("state", &state)
            .finish()
    }
}

impl<V> CacheOpenSlot<V> {
    /// An empty slot.
    pub(crate) const fn new() -> Self {
        Self {
            dir: None,
            state: SlotState::Empty,
        }
    }
}

impl<V: Send + 'static> CacheOpenSlot<V> {
    /// Starts opening `dir` with `open` on a background thread, unless the
    /// slot already holds (or is opening) that directory. When no thread can
    /// be started, [`Self::get`] opens it.
    pub(crate) fn prepare(
        &mut self,
        dir: &std::path::Path,
        open: impl FnOnce(&std::path::Path) -> V + Send + 'static,
    ) {
        if self.dir.as_deref() == Some(dir) {
            return;
        }
        let owned = dir.to_path_buf();
        let thread_dir = owned.clone();
        // An open of another directory still running is waited for first.
        self.state = SlotState::Empty;
        self.state = std::thread::Builder::new()
            .name("cotoroid-stunt-index".into())
            .spawn(move || open(&thread_dir))
            .map_or(SlotState::Empty, |handle| {
                SlotState::Opening(JoinOnDrop::new(handle))
            });
        self.dir = Some(owned);
    }

    /// The value of `dir` and whether this call produced it (so a caller can
    /// report an error once): waits for a background open of `dir`, or opens
    /// it here with `open` when none was prepared (or the thread panicked).
    pub(crate) fn get(
        &mut self,
        dir: &std::path::Path,
        open: impl FnOnce(&std::path::Path) -> V,
    ) -> (&mut V, bool) {
        if self.dir.as_deref() != Some(dir) {
            self.dir = Some(dir.to_path_buf());
            self.state = SlotState::Empty;
        }
        let (state, fresh) = match std::mem::replace(&mut self.state, SlotState::Empty) {
            SlotState::Opening(handle) => (
                SlotState::Ready(handle.join().unwrap_or_else(|_| open(dir))),
                true,
            ),
            SlotState::Empty => (SlotState::Ready(open(dir)), true),
            ready @ SlotState::Ready(_) => (ready, false),
        };
        self.state = state;
        match &mut self.state {
            SlotState::Ready(value) => (value, fresh),
            SlotState::Empty | SlotState::Opening(_) => unreachable!("set to Ready above"),
        }
    }
}

/// The stunt variants of a cache directory: `Ok(None)` when the cache takes no
/// conversions, `Err` (the message) when its index could not be read.
pub(crate) type OpenedStuntVariants =
    Result<Option<cotoroid_assets::convert::StuntVariants>, String>;

/// Opens the stunt variants of cache directory `dir`. Runs off the main
/// thread: it calls nothing of Godot's.
fn open_stunt_variants(dir: &std::path::Path) -> OpenedStuntVariants {
    cotoroid_assets::convert::StuntVariants::open(dir).map_err(|e| e.to_string())
}

/// The stunt variants of the cache shown, one for the process: the title's
/// world opens the profile, a separate world plays it, and both use the same
/// cache directory.
static STUNT_VARIANTS: std::sync::Mutex<CacheOpenSlot<OpenedStuntVariants>> =
    std::sync::Mutex::new(CacheOpenSlot::new());

/// Lets go of the stunt variants, waiting for a background read of them. Called
/// when the extension unloads: the slot is a `static`, never dropped, and its
/// thread must not be running when the library goes.
pub(crate) fn release_stunt_variants() {
    let mut slot = STUNT_VARIANTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = CacheOpenSlot::new();
}

/// Starts reading the stunt variants of cache directory `dir` on a background
/// thread (nothing when they are held or being read already).
pub(crate) fn prepare_stunt_variants(dir: &std::path::Path) {
    STUNT_VARIANTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .prepare(dir, open_stunt_variants);
}

/// Calls `f` with the stunt variants of cache directory `dir` (waiting for a
/// background read of them) and whether this call produced them.
pub(crate) fn with_stunt_variants<R>(
    dir: &std::path::Path,
    f: impl FnOnce(&mut OpenedStuntVariants, bool) -> R,
) -> R {
    let mut slot = STUNT_VARIANTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (opened, fresh) = slot.get(dir, open_stunt_variants);
    f(opened, fresh)
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The `"body_model|stunt_model"` pairs (lower-case, sorted, without
    /// duplicates) that the module's conversations may stage: the arguments of
    /// `stunt_model_path(body, stunt)`, for the body and the head of each
    /// participant the module holds. Empty when unknown. Read-only.
    #[func]
    fn module_stunt_models(&self) -> PackedStringArray {
        let Some(stepper) = self.stepper.as_ref() else {
            return PackedStringArray::new();
        };
        world_stunt_pairs(&stepper.world)
            .iter()
            .map(|p| GString::from(p.as_str()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_open_slot_opens_each_directory_once_off_the_calling_thread() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let opens = Arc::new(AtomicUsize::new(0));
        let main = std::thread::current().id();
        let opener = |opens: &Arc<AtomicUsize>| {
            let opens = Arc::clone(opens);
            move |dir: &std::path::Path| {
                opens.fetch_add(1, Ordering::SeqCst);
                (dir.to_path_buf(), std::thread::current().id())
            }
        };
        let a = std::path::Path::new("cache/a");
        let b = std::path::Path::new("cache/b");
        let mut slot = CacheOpenSlot::new();
        slot.prepare(a, opener(&opens));
        // The same directory again starts nothing.
        slot.prepare(a, opener(&opens));
        let (value, fresh) = slot.get(a, |_| panic!("prepared: no open here"));
        assert!(fresh);
        assert_eq!(value.0, a);
        assert_ne!(value.1, main, "opened on a background thread");
        let (_, fresh) = slot.get(a, |_| panic!("kept: no open here"));
        assert!(!fresh);
        // Kept for the same directory: preparing it again after the open reads nothing.
        slot.prepare(a, opener(&opens));
        assert!(!slot.get(a, |_| panic!("kept")).1);
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        // Another directory, never prepared: opened at the first use, here.
        let (value, fresh) = slot.get(b, |d| (d.to_path_buf(), std::thread::current().id()));
        assert!(fresh);
        assert_eq!((value.0.as_path(), value.1), (b, main));
        // A new directory prepared replaces the old.
        slot.prepare(a, opener(&opens));
        assert_eq!(slot.get(a, |_| panic!("prepared")).0.0, a);
        assert_eq!(opens.load(Ordering::SeqCst), 2);
    }

    /// A slot replaced or dropped while its open runs waits for that thread.
    #[test]
    fn cache_open_slot_waits_for_a_running_open_when_dropped_or_replaced() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let ended = Arc::new(AtomicUsize::new(0));
        let slow = |ended: &Arc<AtomicUsize>| {
            let ended = Arc::clone(ended);
            move |_: &std::path::Path| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                ended.fetch_add(1, Ordering::SeqCst);
            }
        };
        let mut slot = CacheOpenSlot::new();
        slot.prepare(std::path::Path::new("cache/a"), slow(&ended));
        slot.prepare(std::path::Path::new("cache/b"), slow(&ended));
        // The replaced open has ended (the new one may have, too).
        assert!(
            ended.load(Ordering::SeqCst) >= 1,
            "the replaced open was waited for"
        );
        drop(slot);
        assert_eq!(
            ended.load(Ordering::SeqCst),
            2,
            "the dropped open was waited for"
        );
        assert_eq!(Arc::strong_count(&ended), 1);
    }

    #[test]
    fn cache_open_slot_opens_here_when_the_background_open_panics() {
        let dir = std::path::Path::new("cache/x");
        let mut slot = CacheOpenSlot::new();
        slot.prepare(dir, |_| -> u32 { panic!("background open failed") });
        let (value, fresh) = slot.get(dir, |_| 7);
        assert_eq!((*value, fresh), (7, true));
    }
}
