// SPDX-License-Identifier: GPL-3.0-or-later

//! The immutable part of a scripted world: the profile's engine-action
//! registry, the bound handlers and the loaded programs.
//!
//! Two sets of handlers are bound by name and signature (ADR-0009): the
//! core's own world routines ([`super::routines`]) and the world-free
//! routines of `cotoroid-ncs` ([`cotoroid_ncs::actions`], ADR-0012
//! amendment 1). The core's take precedence when a name is in both.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use cotoroid_ncs::actions::world_free_binder;
use cotoroid_ncs::vm::{ActionHandler, Program};
use cotoroid_ncs::{ActionRegistry, BindReport, Binding, Fingerprint, NssType};

use super::read_trace::{self, ReadKind};
use super::routines;
use crate::world::World;

/// Why a script engine could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// `nwscript.nss` did not parse.
    #[error("nwscript.nss: {0}")]
    Registry(String),
    /// A handler's name is not in the registry, or its signature differs
    /// (ADR-0009 decision 5: the engine refuses to start).
    #[error(
        "the handlers do not fit this nwscript.nss: {extra} extra, {mismatched} mismatched ({names})"
    )]
    Binding {
        /// Handlers whose routine is not in the registry.
        extra: usize,
        /// Handlers with another signature.
        mismatched: usize,
        /// The offending names.
        names: String,
    },
    /// The world-free handlers could not be registered.
    #[error("world-free handlers: {0}")]
    WorldFree(String),
}

/// Registry, binding and programs. Shared by clones of a world.
#[derive(Clone)]
pub struct ScriptEngine {
    registry: ActionRegistry,
    binding: Binding<ActionHandler<World>>,
    world_free: Binding<ActionHandler<World>>,
    /// World-free handlers of `cotoroid-ncs` whose routine is not in this
    /// registry (the synthetic declaration files of tests have few).
    world_free_extra: usize,
    /// Routines served by a world-free handler that take a `location` or an
    /// `event` argument: the core keeps both in tables of its own (see
    /// `env.rs`), so such a handler would read the wrong table. (Constructors
    /// that return them are fine: their handles are in the structure store's
    /// separate space.) Empty for both shipped profiles (a local test checks
    /// it).
    location_event_hazards: Vec<String>,
    /// How each routine counts for a dialogue read trace (ADR-0046
    /// amendment 2); a routine not listed is [`ReadKind::Other`].
    read_kinds: BTreeMap<u16, ReadKind>,
    programs: BTreeMap<String, Arc<Program>>,
}

impl fmt::Debug for ScriptEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptEngine")
            .field("fingerprint", &self.registry.fingerprint().to_hex())
            .field("bound", &self.binding.bound_count())
            .field("world_free", &self.world_free_count())
            .field("programs", &self.programs.len())
            .finish()
    }
}

fn names_of(report: &BindReport) -> (usize, usize, String) {
    let mut names: Vec<String> = report.extra.clone();
    names.extend(report.mismatched.iter().map(|m| m.name.clone()));
    (
        report.extra.len(),
        report.mismatched.len(),
        names.join(", "),
    )
}

impl ScriptEngine {
    /// Builds the registry from `nss` and binds the core's handlers and the
    /// world-free handlers of `cotoroid-ncs`.
    ///
    /// # Errors
    ///
    /// [`EngineError`] when the file does not parse or a handler does not
    /// fit it. World-free handlers for routines the file does not declare
    /// are not an error (they are counted); a world-free handler whose
    /// signature differs from the file's is.
    pub fn new(nss: &[u8], programs: BTreeMap<String, Arc<Program>>) -> Result<Self, EngineError> {
        let registry = ActionRegistry::from_nss_bytes(nss)
            .map_err(|e| EngineError::Registry(e.to_string()))?;
        let binding = routines::binder().bind(&registry);
        let report = binding.report();
        if report.has_errors() {
            let (extra, mismatched, names) = names_of(report);
            return Err(EngineError::Binding {
                extra,
                mismatched,
                names,
            });
        }
        let world_free = world_free_binder::<World>(&registry)
            .map_err(|e| EngineError::WorldFree(e.to_string()))?
            .bind(&registry);
        let wf_report = world_free.report();
        if !wf_report.mismatched.is_empty() {
            let (_, mismatched, names) = names_of(wf_report);
            return Err(EngineError::Binding {
                extra: 0,
                mismatched,
                names,
            });
        }
        let world_free_extra = wf_report.extra.len();
        let mentions_core_table = |t: NssType| matches!(t, NssType::Location | NssType::Event);
        let location_event_hazards = world_free
            .bound_ids()
            .filter(|id| binding.handler(*id).is_none())
            .filter_map(|id| registry.routine(id))
            // A constructor only stores its arguments (a core handle in its
            // record is never read by a world-free handler).
            .filter(|r| !matches!(r.ret, NssType::Effect | NssType::Event | NssType::Talent))
            .filter(|r| r.params.iter().any(|p| mentions_core_table(p.ty)))
            .map(|r| r.name.clone())
            .collect();
        let pure: BTreeSet<String> = cotoroid_ncs::actions::pure_routine_names()
            .map_err(|e| EngineError::WorldFree(e.to_string()))?
            .into_iter()
            .collect();
        let read_kinds = registry
            .routines()
            .iter()
            .filter_map(|r| {
                let core = binding.handler(r.id).is_some();
                let world_free = world_free.handler(r.id).is_some();
                (core || world_free).then(|| (r.id, read_trace::kind_of(&r.name, core, &pure)))
            })
            .collect();
        Ok(Self {
            registry,
            binding,
            world_free,
            world_free_extra,
            location_event_hazards,
            read_kinds,
            programs,
        })
    }

    /// An engine with an empty registry, no handlers and no programs: the
    /// placeholder a deserialised world holds until the restore rebuilds its
    /// engine from the profile (ADR-0031). It runs no script.
    #[must_use]
    pub(crate) fn detached() -> Self {
        let registry = ActionRegistry::empty();
        let binding = cotoroid_ncs::Binder::new().bind(&registry);
        let world_free = cotoroid_ncs::Binder::new().bind(&registry);
        Self {
            registry,
            binding,
            world_free,
            world_free_extra: 0,
            location_event_hazards: Vec::new(),
            read_kinds: BTreeMap::new(),
            programs: BTreeMap::new(),
        }
    }

    /// How routine `id` counts for a dialogue read trace.
    #[must_use]
    pub fn read_kind(&self, id: u16) -> ReadKind {
        self.read_kinds.get(&id).copied().unwrap_or(ReadKind::Other)
    }

    /// The registry.
    #[must_use]
    pub fn registry(&self) -> &ActionRegistry {
        &self.registry
    }

    /// The registry's fingerprint (ADR-0009 decision 4).
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        self.registry.fingerprint()
    }

    /// The binding report of the core's handlers (missing routines are the
    /// fallback set unless a world-free handler serves them).
    #[must_use]
    pub fn bind_report(&self) -> &BindReport {
        self.binding.report()
    }

    /// Routines with a core handler.
    #[must_use]
    pub fn bound_count(&self) -> usize {
        self.binding.bound_count()
    }

    /// Routines served by a world-free handler of `cotoroid-ncs` (those the
    /// core also implements are counted under [`Self::bound_count`]).
    #[must_use]
    pub fn world_free_count(&self) -> usize {
        self.world_free
            .bound_ids()
            .filter(|id| self.binding.handler(*id).is_none())
            .count()
    }

    /// World-free handlers whose routine is not in this registry.
    #[must_use]
    pub fn world_free_extra(&self) -> usize {
        self.world_free_extra
    }

    /// Routines with a handler of either kind.
    #[must_use]
    pub fn implemented_count(&self) -> usize {
        self.bound_count() + self.world_free_count()
    }

    /// Routines served by a world-free handler that take a `location` or
    /// `event` argument (should be empty).
    #[must_use]
    pub fn location_event_hazards(&self) -> &[String] {
        &self.location_event_hazards
    }

    /// The core's handler of routine `id`, if any.
    #[must_use]
    pub fn handler(&self, id: u16) -> Option<ActionHandler<World>> {
        self.binding.handler(id).copied()
    }

    /// The world-free handler of routine `id`, if any (the core's handler
    /// takes precedence; see [`Self::dispatch_handler`]).
    #[must_use]
    pub fn world_free_handler(&self, id: u16) -> Option<ActionHandler<World>> {
        self.world_free.handler(id).copied()
    }

    /// The handler a call of routine `id` runs, and whether it is a
    /// world-free one: the core's own handler first, then the world-free
    /// one.
    #[must_use]
    pub fn dispatch_handler(&self, id: u16) -> Option<(ActionHandler<World>, bool)> {
        self.handler(id)
            .map(|h| (h, false))
            .or_else(|| self.world_free_handler(id).map(|h| (h, true)))
    }

    /// A loaded program by resref.
    #[must_use]
    pub fn program(&self, name: &str) -> Option<&Arc<Program>> {
        self.programs.get(name)
    }

    /// The program a suspended continuation resumes in: the one of its name
    /// when that still has the digest it was captured from, else the first
    /// loaded program (by resref) with that digest. The same bytes are the
    /// same code, whatever they are called: a Cotoroid Fix that wraps a
    /// script serves the original under an alias (ADR-0063), and a
    /// continuation captured in the original resumes there (ADR-0031
    /// amendment 38).
    #[must_use]
    pub fn program_with_digest(
        &self,
        name: &str,
        digest: &cotoroid_ncs::vm::ScriptDigest,
    ) -> Option<&Arc<Program>> {
        self.programs
            .get(name)
            .filter(|p| p.script().digest == *digest)
            .or_else(|| {
                self.programs
                    .values()
                    .find(|p| p.script().digest == *digest)
            })
    }

    /// Adds the programs of `other` that this engine does not have, when
    /// both were built from the same registry (equal fingerprints); returns
    /// how many were added. A party member that crosses a module transition
    /// brings the scripts it runs along (ADR-0027 decision 4).
    pub(crate) fn merge_programs(&mut self, other: &ScriptEngine) -> usize {
        if self.registry.fingerprint() != other.registry.fingerprint() {
            return 0;
        }
        let mut added = 0;
        for (name, program) in &other.programs {
            if !self.programs.contains_key(name) {
                self.programs.insert(name.clone(), program.clone());
                added += 1;
            }
        }
        added
    }

    /// Adds one program the engine lacks (a spawn kit's hook scripts,
    /// ADR-0027 amendment 1); `false` when a program of that name is loaded.
    pub(crate) fn add_program(&mut self, name: &str, program: Arc<Program>) -> bool {
        if self.programs.contains_key(name) {
            return false;
        }
        self.programs.insert(name.to_owned(), program);
        true
    }

    /// Every loaded program, by resref.
    #[must_use]
    pub fn programs(&self) -> &BTreeMap<String, Arc<Program>> {
        &self.programs
    }

    /// Names of the routines that have a core handler, sorted.
    #[must_use]
    pub fn implemented_names() -> Vec<&'static str> {
        routines::names()
    }

    /// The ids of the routines of `registry` that have a handler of either
    /// kind: one of the core's own (this crate's tables) or a world-free one
    /// (`cotoroid-ncs`). The one definition of "implemented" the tools use
    /// (`ncs frequency`, `ncs actions`); a script engine built from the same
    /// registry counts the same ([`Self::implemented_count`]).
    ///
    /// # Errors
    ///
    /// [`EngineError::WorldFree`] when the world-free handlers cannot be
    /// registered. Handlers whose routine the registry lacks are ignored.
    pub fn implemented_ids(registry: &ActionRegistry) -> Result<BTreeSet<u16>, EngineError> {
        let core = routines::binder().bind(registry);
        let world_free = world_free_binder::<World>(registry)
            .map_err(|e| EngineError::WorldFree(e.to_string()))?
            .bind(registry);
        Ok(core.bound_ids().chain(world_free.bound_ids()).collect())
    }

    /// Of [`Self::implemented_ids`], how many are the core's own handlers
    /// and how many are world-free only, as `(core, world_free_only)`.
    ///
    /// # Errors
    ///
    /// As [`Self::implemented_ids`].
    pub fn implemented_split(registry: &ActionRegistry) -> Result<(usize, usize), EngineError> {
        let core = routines::binder().bind(registry);
        let world_free = world_free_binder::<World>(registry)
            .map_err(|e| EngineError::WorldFree(e.to_string()))?
            .bind(registry);
        let only = world_free
            .bound_ids()
            .filter(|id| core.handler(*id).is_none())
            .count();
        Ok((core.bound_count(), only))
    }
}
