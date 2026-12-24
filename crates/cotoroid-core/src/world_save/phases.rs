// SPDX-License-Identifier: GPL-3.0-or-later

//! Phase marks of a restore, so that a caller with a clock can time it.
//!
//! The core has no clock (AGENTS.md rule 6): a restore only says where it
//! is. The CLI's `saves cotoroid bench-load` and the Godot adapter put a
//! clock behind these marks; every other caller passes [`NoPhases`]. The
//! marks change nothing a restore does or returns.

/// Where a restore is. Each call starts a phase and ends the one before.
pub trait RestorePhases {
    /// The next phase of the restore starts.
    fn mark(&mut self, _phase: &'static str) {}
    /// The next world of the save starts (its module, `None` for a world
    /// without one); the phases marked until the next call belong to it.
    fn world(&mut self, _module: Option<&str>) {}
    /// `done` of the `total` items the current phase goes through are done
    /// (a world's scripts, its longest phase on a late save).
    fn part(&mut self, _done: usize, _total: usize) {}

    /// Whether the restore should stop before its next world (a build
    /// after the load whose game is closing). It then returns
    /// `RestoreError::Stopped`.
    fn stop(&self) -> bool {
        false
    }
}

/// Marks nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPhases;

impl RestorePhases for NoPhases {}
