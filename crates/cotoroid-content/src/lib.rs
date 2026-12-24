// SPDX-License-Identifier: GPL-3.0-or-later

//! T2 content invariants: static checks over an installed content profile
//! (`docs/PLAN.md` section 6, item 1). They run no game logic. They read the
//! conversations (DLG) and the journal (JRL) through the typed views of
//! `cotoroid-formats`, follow every reference they hold through the
//! resource stack of `cotoroid-resources`, and count what does not resolve.
//!
//! This is a separate crate, not part of `cotoroid-conformance`, because it
//! reads the owner's installed content (local only, T2) and so depends on
//! the resource stack and does file I/O; `cotoroid-conformance` holds the
//! synthetic runners that run on every commit. It is not a simulation crate,
//! but it keeps their rules: no wall clock, no unordered iteration.
//!
//! * [`report`] lists the invariants and holds the results.
//! * [`dialogue`] is the checker for a set of conversations in one resource
//!   stack, plus the journal checks.
//! * [`script_effects`] finds, in a compiled script, the calls of the
//!   routines that move the plot and recovers their constant arguments.
//! * [`plot`] builds the plot-route graph of a profile from all of the above
//!   and answers reachability questions (`plot.*` invariants).
//! * [`profile`] opens a profile and runs the checkers per module.
//!
//! Failures are counted, never fixed: Classic K1CP content may legitimately
//! fail some invariants, and the point is to compare profiles.

mod alignment_probe;
pub mod dialogue;
pub mod plot;
pub mod profile;
pub mod report;
pub mod script_effects;

pub use dialogue::{Checker, JOURNAL_RESREF, TalkTable};
pub use profile::{
    ContentError, PlotCheck, ProfileRun, RunOptions, Selection, run_profile, run_profile_with,
};
pub use report::{
    INVARIANTS, InvariantInfo, InvariantResult, MAX_EXAMPLES, Percentiles, ScopeReport, Severity,
};
