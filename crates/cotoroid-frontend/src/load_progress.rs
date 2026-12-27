// SPDX-License-Identifier: GPL-3.0-or-later

//! How far the restore of a save is, for the bar of the loading screen.
//!
//! The core says where a restore is ([`RestorePhases`]); this gives each
//! phase its usual cost, from `bench-load` measurements of saves of every
//! size, and counts the worlds the restore has to build. The costs only
//! place the bar: a phase that takes longer than usual makes the bar wait,
//! and nothing else reads them. Presentation only.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use cotoroid_core::world_save::RestorePhases;

/// The largest value of [`LoadProgress::done`].
const FULL: u32 = 10_000;

/// What the loading thread tells and the main thread reads.
#[derive(Debug, Default)]
pub struct LoadProgress {
    done: AtomicU32,
    expected_ms: AtomicU32,
}

impl LoadProgress {
    /// How much of the restore is done, 0 to 1. It never goes back.
    #[must_use]
    pub fn fraction(&self) -> f64 {
        f64::from(self.done.load(Ordering::Relaxed)) / f64::from(FULL)
    }

    /// About how long the whole restore takes (milliseconds on the machine
    /// the costs were measured on); 0 until the save's header is read.
    #[must_use]
    pub fn expected_ms(&self) -> u32 {
        self.expected_ms.load(Ordering::Relaxed)
    }
}

/// The phases before the worlds, in order: name, cost in ms. The first is
/// the profile's, opened before the core starts.
const BEFORE: [(&str, f64); 4] = [
    ("open profile", 90.0),
    ("migrate", 10.0),
    ("decode", 130.0),
    ("validate", 45.0),
];

/// The phases of a world after its programs, in order. A phase not named
/// here leaves the bar where it is.
const WORLD: [(&str, f64); 15] = [
    ("script engine", 5.0),
    ("conversations", 180.0),
    ("rules tables", 18.0),
    ("item templates", 35.0),
    ("load content (spawn, catalog, plot)", 0.0),
    ("load content: tables and names", 10.0),
    ("load content: spawn templates", 5.0),
    ("load content: spawn catalog", 20.0),
    ("load content: plot, bags, encounters", 20.0),
    ("load content: party kits", 290.0),
    ("geometry", 5.0),
    ("item table", 10.0),
    ("audio tracks", 1.0),
    ("spawn kits", 28.0),
    ("derived digests", 5.0),
];

/// The phases after the worlds, in order.
const AFTER: [(&str, f64); 7] = [
    ("select current module", 5.0),
    ("debug section", 1.0),
    ("manifest", 45.0),
    ("checks", 35.0),
    ("snapshot hash", 1.0),
    ("re-encode check", 185.0),
    ("finish", 60.0),
];

/// A world's programs: their own cost, and what each other module of the
/// save adds (a script carried from another module is looked for in them).
const PROGRAMS_MS: f64 = 30.0;
const PROGRAMS_PER_MODULE_MS: f64 = 5.0;
/// A world after the first: most of its content is shared with the others.
const LATER_WORLD_MS: f64 = 130.0;
/// The same when the content is brought forward: what changed is looked for
/// in every module.
const LATER_WORLD_FORWARD_MS: f64 = 440.0;

fn total(phases: &[(&str, f64)]) -> f64 {
    phases.iter().map(|(_, ms)| ms).sum()
}

/// What is done when `phase` of `phases` starts.
fn before(phases: &[(&str, f64)], phase: &str) -> Option<f64> {
    let at = phases.iter().position(|(name, _)| *name == phase)?;
    Some(total(&phases[..at]))
}

/// Follows one restore and writes how far it is to a [`LoadProgress`].
#[derive(Debug)]
pub struct RestoreProgress {
    shared: Arc<LoadProgress>,
    /// Worlds the restore builds, and how many it has started.
    worlds: usize,
    started: usize,
    programs_ms: f64,
    later_world_ms: f64,
}

impl RestoreProgress {
    /// A restore that builds `worlds` worlds of a save with `kept` kept
    /// modules, bringing its content forward or not.
    #[must_use]
    pub fn new(shared: Arc<LoadProgress>, worlds: usize, kept: usize, forward: bool) -> Self {
        let this = Self {
            shared,
            worlds: worlds.max(1),
            started: 0,
            programs_ms: PROGRAMS_MS + PROGRAMS_PER_MODULE_MS * kept as f64,
            later_world_ms: if forward {
                LATER_WORLD_FORWARD_MS
            } else {
                LATER_WORLD_MS
            },
        };
        this.shared
            .expected_ms
            .store(this.total_ms() as u32, Ordering::Relaxed);
        this
    }

    fn first_world_ms(&self) -> f64 {
        self.programs_ms + total(&WORLD)
    }

    fn worlds_ms(&self) -> f64 {
        self.first_world_ms() + self.later_world_ms * (self.worlds - 1) as f64
    }

    fn total_ms(&self) -> f64 {
        total(&BEFORE) + self.worlds_ms() + total(&AFTER)
    }

    /// `ms` of the restore's cost are behind it.
    fn reach(&self, ms: f64) {
        let done = (ms / self.total_ms()).clamp(0.0, 1.0) * f64::from(FULL);
        self.shared.done.fetch_max(done as u32, Ordering::Relaxed);
    }

    /// `ms` of a first world's cost are behind the world being built.
    fn reach_in_world(&self, ms: f64) {
        let Some(earlier) = self.started.min(self.worlds).checked_sub(1) else {
            return;
        };
        let base = total(&BEFORE);
        if earlier == 0 {
            self.reach(base + ms);
        } else {
            let share = ms / self.first_world_ms();
            self.reach(
                base + self.first_world_ms() + self.later_world_ms * ((earlier - 1) as f64 + share),
            );
        }
    }
}

impl RestorePhases for RestoreProgress {
    fn mark(&mut self, phase: &'static str) {
        if let Some(ms) = before(&BEFORE, phase) {
            self.reach(ms);
        } else if let Some(ms) = before(&WORLD, phase) {
            self.reach_in_world(self.programs_ms + ms);
        } else if let Some(ms) = before(&AFTER, phase) {
            self.reach(total(&BEFORE) + self.worlds_ms() + ms);
        }
    }

    fn world(&mut self, _module: Option<&str>) {
        self.started += 1;
        self.reach_in_world(0.0);
    }

    fn part(&mut self, done: usize, total: usize) {
        self.reach_in_world(self.programs_ms * done as f64 / total.max(1) as f64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAMS: [&str; 2] = ["select module", "programs"];

    /// Every phase of a restore of `worlds` worlds, and the fraction after each step.
    fn run(worlds: usize, kept: usize) -> Vec<f64> {
        let shared = Arc::new(LoadProgress::default());
        let mut p = RestoreProgress::new(shared.clone(), worlds, kept, false);
        let mut seen = vec![shared.fraction()];
        for (name, _) in BEFORE {
            p.mark(name);
            seen.push(shared.fraction());
        }
        for _ in 0..worlds {
            p.world(None);
            for name in PROGRAMS {
                p.mark(name);
            }
            for done in 0..10 {
                p.part(done, 10);
                seen.push(shared.fraction());
            }
            for (name, _) in WORLD {
                p.mark(name);
                seen.push(shared.fraction());
            }
        }
        for (name, _) in AFTER {
            p.mark(name);
            seen.push(shared.fraction());
        }
        seen
    }

    #[test]
    fn a_restore_moves_the_bar_forward_and_never_back() {
        for (worlds, kept) in [(1, 0), (1, 71), (11, 10), (55, 54)] {
            let seen = run(worlds, kept);
            assert_eq!(seen[0], 0.0);
            assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{worlds}: {seen:?}");
            let last = *seen.last().expect("steps");
            assert!((0.9..1.0).contains(&last), "{worlds} worlds end at {last}");
            let jump = seen.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
            assert!(jump < 0.4, "{worlds} worlds jump by {jump}");
        }
    }

    #[test]
    fn every_world_of_a_full_restore_takes_its_share() {
        let shared = Arc::new(LoadProgress::default());
        let mut p = RestoreProgress::new(shared.clone(), 41, 40, true);
        let mut last = 0.0;
        for i in 0..41 {
            p.world(None);
            let now = shared.fraction();
            assert!(i == 0 || now > last, "world {i} moves the bar");
            last = now;
        }
        // More worlds than announced do not run over the end.
        p.world(None);
        p.mark("load content: party kits");
        assert!(shared.fraction() < 1.0);
    }

    #[test]
    fn the_time_to_expect_grows_with_the_worlds_to_build() {
        let expected = |worlds, kept| {
            let shared = Arc::new(LoadProgress::default());
            let _p = RestoreProgress::new(shared.clone(), worlds, kept, false);
            shared.expected_ms()
        };
        assert!(expected(1, 0) < expected(1, 71));
        assert!(expected(1, 71) < expected(72, 71));
    }

    /// A phase the core renames would leave the bar standing: every name of
    /// the tables is one the core marks.
    #[test]
    fn every_phase_is_one_the_core_marks() {
        let core = [
            include_str!("../../cotoroid-core/src/world_save/mod.rs"),
            include_str!("../../cotoroid-core/src/world_save/content.rs"),
            include_str!("../../cotoroid-core/src/module.rs"),
        ];
        for (name, _) in BEFORE.iter().skip(1).chain(&WORLD).chain(&AFTER) {
            let mark = format!("phases.mark(\"{name}\")");
            assert!(
                core.iter().any(|s| s.contains(&mark)),
                "no phase `{name}` in the core"
            );
        }
    }

    #[test]
    fn an_unknown_phase_leaves_the_bar_alone() {
        let shared = Arc::new(LoadProgress::default());
        let mut p = RestoreProgress::new(shared.clone(), 1, 0, false);
        p.mark("validate");
        let at = shared.fraction();
        p.mark("a phase nobody measured");
        assert_eq!(shared.fraction(), at);
    }
}
