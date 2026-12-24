// SPDX-License-Identifier: GPL-3.0-or-later

//! Progress and cancel of the long jobs: a rescan (hashing, unpacking, reading)
//! and a resolve. Counts only ever go up and end at the total; a cancelled
//! extraction leaves no `.partial` directory and no extraction behind.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cotoroid_mods::progress::{Phase, Progress};
use cotoroid_mods::{Error, ModManager};

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let fx = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        write(&fx.base().join("Override/base.tga"), b"base");
        fx
    }
    fn base(&self) -> PathBuf {
        self.dir.path().join("base")
    }
    fn mods(&self) -> PathBuf {
        self.dir.path().join("mods")
    }
    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }
    fn manager(&self, progress: &Arc<Progress>) -> ModManager {
        fs::create_dir_all(self.mods()).unwrap();
        let mut mgr = ModManager::new(
            Some(&self.mods()),
            &self.cache(),
            &self.dir.path().join("config/mods.toml"),
        );
        mgr.progress = Some(Arc::clone(progress));
        mgr
    }
    fn folder_mod(&self, name: &str, file: &str, body: &[u8]) {
        write(&self.mods().join(name).join("Override").join(file), body);
    }
    fn zip_mod(&self, name: &str, files: &[(&str, &[u8])]) {
        fs::create_dir_all(self.mods()).unwrap();
        let f = fs::File::create(self.mods().join(name)).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }
}

fn write(path: &Path, body: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn partials(cache: &Path) -> Vec<PathBuf> {
    let dir = cache.join("mods").join("extract");
    fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.to_string_lossy().ends_with(".partial"))
                .collect()
        })
        .unwrap_or_default()
}

fn extracted(cache: &Path) -> usize {
    fs::read_dir(cache.join("mods").join("extract")).map_or(0, |rd| rd.flatten().count())
}

#[test]
fn a_rescan_counts_up_through_every_mod_and_ends_at_the_total() {
    let fx = Fx::new();
    fx.folder_mod("001 a", "a.tga", b"a");
    fx.zip_mod(
        "002 b.zip",
        &[("Override/b.tga", b"bb"), ("readme.txt", b"hi")],
    );
    fx.folder_mod("003 c", "c.tga", b"c");
    let progress = Progress::new();
    progress.reset();
    let mgr = fx.manager(&progress);

    // Sample at every checkpoint of the archive tool, and again at the end.
    let seen = Arc::new(Mutex::new(Vec::new()));
    {
        let (p, seen) = (Arc::clone(&progress), Arc::clone(&seen));
        progress.set_tick_hook(move || {
            let s = p.snapshot();
            seen.lock().unwrap().push((s.done, s.total));
        });
    }
    let status = mgr.status().unwrap();

    assert_eq!(status.mods.len(), 3);
    let end = progress.snapshot();
    assert_eq!((end.done, end.total), (3, 3), "{end:?}");
    assert_eq!(end.fraction(), Some(1.0));
    // The zip (second of three) was met with one mod done, and counts never fall.
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|s| *s == (1, 3)), "{seen:?}");
}

#[test]
fn the_step_names_each_mod_and_the_zip_is_unpacked() {
    let fx = Fx::new();
    fx.folder_mod("001 a", "a.tga", b"a");
    fx.zip_mod("002 b.zip", &[("Override/b.tga", b"bb")]);
    let progress = Progress::new();
    progress.reset();
    let mgr = fx.manager(&progress);
    let steps = Arc::new(Mutex::new(Vec::new()));
    {
        // The hook runs while the archive tool runs: the step then names the zip.
        let (p, steps) = (Arc::clone(&progress), Arc::clone(&steps));
        progress.set_tick_hook(move || steps.lock().unwrap().push(p.snapshot().step()));
    }
    mgr.status().unwrap();
    let steps = steps.lock().unwrap();
    assert!(
        steps.iter().any(|s| s == "Unpacking 002 b.zip (2 of 2)"),
        "{steps:?}"
    );
}

#[test]
fn a_resolve_reports_applying_per_mod_and_ends_at_the_total() {
    let fx = Fx::new();
    fx.folder_mod("001 a", "a.tga", b"a");
    fx.folder_mod("002 b", "b.tga", b"b");
    fx.folder_mod("003 c", "c.tga", b"c");
    let progress = Progress::new();
    progress.reset();
    let mgr = fx.manager(&progress);
    mgr.plan(&fx.base(), None).unwrap();
    let end = progress.snapshot();
    assert_eq!(end.phase, Phase::Applying);
    assert_eq!((end.done, end.total), (3, 3), "{end:?}");
    assert_eq!(end.step(), "Applying 003 c (3 of 3)");
}

#[test]
fn an_apply_ends_in_the_saving_step() {
    let fx = Fx::new();
    fx.folder_mod("001 a", "a.tga", b"a");
    let progress = Progress::new();
    progress.reset();
    let mgr = fx.manager(&progress);
    mgr.apply(&fx.base(), None, false).unwrap();
    assert_eq!(progress.snapshot().phase, Phase::Saving);
}

#[test]
fn a_cancel_before_the_scan_returns_cancelled_and_writes_nothing() {
    let fx = Fx::new();
    fx.folder_mod("001 a", "a.tga", b"a");
    let progress = Progress::new();
    progress.reset();
    progress.cancel();
    let mgr = fx.manager(&progress);
    assert!(matches!(mgr.status(), Err(Error::Cancelled)));
    assert!(!fx.cache().join("mods/scan-cache.json").exists());
}

#[test]
fn a_cancel_during_an_extraction_leaves_no_partial_and_no_extraction() {
    let fx = Fx::new();
    fx.zip_mod("001 first.zip", &[("Override/a.tga", b"aaaa")]);
    fx.zip_mod("002 second.zip", &[("Override/b.tga", b"bbbb")]);
    let progress = Progress::new();
    progress.reset();
    let mgr = fx.manager(&progress);
    // Cancel at the first checkpoint of the running archive tool: deterministic.
    {
        let p = Arc::clone(&progress);
        let fired = std::sync::atomic::AtomicBool::new(false);
        progress.set_tick_hook(move || {
            if !fired.swap(true, std::sync::atomic::Ordering::SeqCst) {
                p.cancel();
            }
        });
    }
    let result = mgr.status();
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert!(
        partials(&fx.cache()).is_empty(),
        "{:?}",
        partials(&fx.cache())
    );
    assert_eq!(extracted(&fx.cache()), 0);
    // The list was not written and the next job is not poisoned.
    assert!(!fx.dir.path().join("config/mods.toml").exists());
    progress.reset();
    let again = fx.manager(&progress).status().unwrap();
    assert_eq!(again.mods.len(), 2);
    assert!(partials(&fx.cache()).is_empty());
}

#[test]
fn a_cancel_between_mods_stops_a_resolve_and_nothing_is_saved() {
    let fx = Fx::new();
    fx.folder_mod("001 a", "a.tga", b"a");
    let progress = Progress::new();
    progress.reset();
    let mgr = fx.manager(&progress);
    // Make the cancel land after the scan: cancel from the planning step on.
    let status_ok = mgr.status().is_ok();
    assert!(status_ok);
    progress.reset();
    progress.cancel();
    assert!(matches!(
        mgr.apply(&fx.base(), None, false),
        Err(Error::Cancelled)
    ));
    assert!(!fx.cache().join("mods/resolved/APPLIED").exists());
}
