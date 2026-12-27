// SPDX-License-Identifier: GPL-3.0-or-later

//! Module transitions (ADR-0023, `specs/transitions.md`).
//!
//! A transition leaves the current module for another one, through the same
//! module load a start uses, and keeps the module it left in memory so that
//! going back restores it.
//!
//! # Sources
//!
//! * a **door** whose `LinkedToModule` names a module, acted on by the
//!   leader ([`DefaultAction::Transition`](cotoroid_protocol::DefaultAction));
//!   An **open** one is also left by walking through its doorway
//!   (ADR-0023 amendment 7, KotOR.js);
//! * a **trigger** whose `LinkedToModule` names a module, entered by the
//!   leader (its `OnEnter` does not run, as in reone and KotOR.js);
//! * `StartNewModule` from a script.
//!
//! All three only *request*: `World::request_transition` stores the first
//! request of a tick. The change itself is the last phase of the tick
//! (`World::transition_phase`), after the dialogue phase, so no script is
//! cut off half-way and the snapshot returned by the step is the new
//! module's.
//!
//! # What happens
//!
//! 1. The target is made ready **before** anything of the old module is
//!    touched: from the module's kept state, or by loading it through the
//!    world's [`ModuleSource`]; the arrival waypoint must exist (but a
//!    script's `StartNewModule` to a waypoint the target lacks arrives at
//!    its entry point, ADR-0023 amendment 4). If either
//!    fails the request is refused ([`CoreEvent::ModuleTransitionRefused`])
//!    and nothing has changed.
//! 2. The old module is left: a conversation in progress ends (`OwnerGone`,
//!    no script), the area's `OnExit` runs with the player as the exiting
//!    object.
//! 3. What is not the module's is carried over: the player's sheet and
//!    script locals, the globals, the journal and custom tokens, the clock
//!    (the tick), the random streams, the party facts, the control locks and
//!    the counters. The old world, with everything else, becomes the kept
//!    state of its module, unless `modulesave.2da` says the module is never
//!    kept: then it is dropped, its pending work with it (ADR-0023 amendment 13). Entering a module whose row names a save group
//!    drops the kept modules of that group (`module_saves.rs`).
//! 4. A freshly loaded module's work queue is shifted to the current tick.
//!    A kept module's pending script work (`DelayCommand`, `AssignCommand`,
//!    signalled events, timed destroys) keeps its deadline on the run's
//!    clock, so the time away counts and work that fell due meanwhile runs
//!    on the first pass; its module and area heartbeats start a fresh
//!    cycle; its creatures' heartbeats start a fresh cycle too, and its timed
//!    effects keep their deadline on the run's clock, so one that ran out
//!    meanwhile ends on the first pass; an action wait in progress ends at its
//!    original deadline on the run's clock (amendment 18); the rest of its timed work
//!    (the engine's own timers) resumes with the delay it had left (whether
//!    that is right is open). The player is placed at the waypoint (or the module's entry point) without
//!    firing any trigger, and the module load events are queued for the
//!    next tick: `OnModuleLoad`, `OnClientEnter`, the area's `OnEnter`.
//!
//! Nothing here names a module, area, waypoint or tag of the game, reads a
//! clock or iterates a hash container.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use cotoroid_formats::gff::Struct;
use cotoroid_ncs::vm::Program;
use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, Facing, LockKind, PlayContext, Position, ScriptHook,
    ScriptObject, TransitionRefusal, TransitionSource,
};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResRef, ResourceError, ResourceKey, ResourceManager,
    SharedProvider,
};

use crate::control::ControlState;
use crate::creature::BuiltPlayer;
use crate::geometry::{Point2, polygon_contains};
use crate::module::{LoadOptions, LoadedModule, ModuleError, load_module_arriving};
use crate::script::{Action, EventData, Job, ScriptState};
use crate::world::{World, from_mm3, to_mm3};

/// What a door or trigger says about leaving: the GIT fields `LinkedToModule`
/// (the module to enter; empty for a link inside the module), `LinkedTo` (the
/// tag of the object to arrive at) and `LinkedToFlags` (reone, KotOR.js and
/// xoreos read it and none of them interprets it; counted).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Link {
    /// `LinkedToModule` (lowercase), when it names a module.
    pub module: Option<String>,
    /// `LinkedTo` (lowercase), when set.
    pub target: Option<String>,
    /// `LinkedToFlags`.
    pub flags: u8,
}

impl Link {
    /// Whether the link is a transition to another module: it names a
    /// module and `LinkedToFlags` is not 0. Flags 0 is "not linked" (the
    /// NWN convention); the door or trigger then does only what its scripts
    /// do (ADR-0023 amendment 1).
    #[must_use]
    pub fn leaves(&self) -> bool {
        self.module.is_some() && self.flags != 0
    }
}

fn read_text(s: &Struct, label: &str) -> Option<String> {
    s.get_resref(label)
        .map(|r| r.as_str().to_owned())
        .or_else(|| s.get_string(label).map(str::to_owned))
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
}

/// The link of a GIT door or trigger: the instance's fields, else the
/// template's. `None` for other kinds and for objects with no link field set.
#[must_use]
pub fn read_link(kind: EntityKind, template: Option<&Struct>, instance: &Struct) -> Option<Link> {
    if !matches!(kind, EntityKind::Door | EntityKind::Trigger) {
        return None;
    }
    let text = |label: &str| {
        read_text(instance, label).or_else(|| template.and_then(|t| read_text(t, label)))
    };
    let module = text("LinkedToModule");
    let target = text("LinkedTo");
    let flags = instance
        .get_integer("LinkedToFlags")
        .or_else(|| template.and_then(|t| t.get_integer("LinkedToFlags")))
        .and_then(|v| u8::try_from(v).ok())
        .unwrap_or(0);
    (module.is_some() || target.is_some()).then_some(Link {
        module,
        target,
        flags,
    })
}

/// A stable name of a transition source (counters, CLI).
#[must_use]
pub const fn source_name(source: TransitionSource) -> &'static str {
    match source {
        TransitionSource::Door => "door",
        TransitionSource::Trigger => "trigger",
        TransitionSource::Script => "script",
        _ => "other",
    }
}

/// A stable name of a refusal (counters, CLI).
#[must_use]
pub const fn refusal_name(reason: TransitionRefusal) -> &'static str {
    match reason {
        TransitionRefusal::NoModuleSource => "no_module_source",
        TransitionRefusal::InvalidName => "invalid_name",
        TransitionRefusal::ModuleNotFound => "module_not_found",
        TransitionRefusal::WaypointNotFound => "waypoint_not_found",
        TransitionRefusal::LoadFailed => "load_failed",
        _ => "other",
    }
}

/// A request for a transition, stored until the end of the tick.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransitionRequest {
    /// What asked.
    pub source: TransitionSource,
    /// The module to enter (as given).
    pub module: String,
    /// The waypoint tag to arrive at (as given; empty: the entry point).
    pub waypoint: String,
}

/// What the module load needs to know about the player's arrival.
#[derive(Debug, Clone)]
pub struct Arrival {
    /// The waypoint tag (lowercase; empty: the module's entry point).
    pub waypoint: String,
    /// The player's sheet and appearance row (ADR-0019), carried from the
    /// module being left.
    pub player: BuiltPlayer,
}

/// Why a [`ModuleSource`] could not hand over a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// No module of that name.
    NoSuchModule,
    /// The name is not a valid resource name.
    InvalidName,
    /// The arrival waypoint is not in the module.
    NoSuchWaypoint,
    /// Anything else (a resource or parse error; the text names no content).
    Failed(String),
}

/// Where a world gets the modules it transitions to (ADR-0023 decision 2).
///
/// A source loads a module as a content start does (the player arrives per
/// the [`Arrival`]). It is shared by the worlds of a run, so it must give the
/// same module for the same name every time.
pub trait ModuleSource: Send + Sync + fmt::Debug {
    /// Loads `module` (lowercase).
    ///
    /// # Errors
    ///
    /// [`SourceError`].
    fn load(&self, module: &str, arrival: &Arrival) -> Result<LoadedModule, SourceError>;

    /// Builds the spawn kits of `templates` again with the resources of `module`, as a restore
    /// does (ADR-0027 amendment 12); those it cannot give stay as they are. A source with no
    /// resources to read leaves them all.
    ///
    /// # Errors
    ///
    /// [`SourceError`].
    fn rebuild_kits(
        &self,
        _module: &str,
        _world: &mut World,
        _templates: &[String],
    ) -> Result<(), SourceError> {
        Ok(())
    }

    /// Gives `world`, which is in `module`, the conversations of that module that `scripts` name
    /// and it lacks (ADR-0027 amendment 27); returns how many. A source with no resources to
    /// read adds none.
    ///
    /// # Errors
    ///
    /// [`SourceError`].
    fn adopt_conversations(
        &self,
        _module: &str,
        _world: &mut World,
        _scripts: &BTreeSet<String>,
    ) -> Result<usize, SourceError> {
        Ok(0)
    }

    /// Whether module `module` (lowercase) is installed: what `GetIsLiveContentAvailable`
    /// asks (ADR-0040 amendment 1). A source that cannot tell answers false.
    fn has_module(&self, _module: &str) -> bool {
        false
    }
}

fn source_error(e: ModuleError) -> SourceError {
    match e {
        ModuleError::BadName(_) => SourceError::InvalidName,
        ModuleError::NoWaypoint(_) => SourceError::NoSuchWaypoint,
        other => SourceError::Failed(other.to_string()),
    }
}

/// What gives a kept module the content a save restore left for later
/// (save load times, ADR-0031 amendment 34): the restore builds the current
/// world at once and the kept ones after the load. The implementation (the
/// frontend adapter) builds them away from the step; the core only asks, at a
/// module change into one, and waits for the answer. The content is what the
/// files give, so when it arrives changes nothing the run does.
pub trait DeferredContent: Send + Sync + fmt::Debug {
    /// Whether kept module `module` still waits for its content.
    fn pending(&self, module: &str) -> bool;

    /// Kept module `module` with its content, built from `kept` (the world
    /// the restore left without it); waits until it is built.
    ///
    /// # Errors
    ///
    /// The content does not read as the save's (the install changed), or the
    /// build failed: the module change is refused.
    fn attached(&self, module: &str, kept: &Arc<World>) -> Result<Arc<World>, String>;
}

/// A [`ModuleSource`] over a profile's resource manager: it makes the module
/// current (`set_module_by_name`) and loads it.
#[derive(Debug)]
pub struct ManagerModuleSource {
    manager: Mutex<ResourceManager>,
    options: LoadOptions,
    /// The installed module names, read once (`has_module`).
    names: std::sync::OnceLock<std::collections::BTreeSet<String>>,
}

impl ManagerModuleSource {
    /// A source over `manager` (built from a profile) that loads modules
    /// with `options`.
    #[must_use]
    pub fn new(manager: ResourceManager, options: LoadOptions) -> Self {
        Self {
            manager: Mutex::new(manager),
            options,
            names: std::sync::OnceLock::new(),
        }
    }
}

impl ModuleSource for ManagerModuleSource {
    fn has_module(&self, module: &str) -> bool {
        let names = self.names.get_or_init(|| {
            self.manager
                .lock()
                .ok()
                .and_then(|m| m.module_names().ok())
                .map(|v| {
                    v.iter()
                        .map(|r| r.to_string().to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default()
        });
        names.contains(&module.to_ascii_lowercase())
    }

    fn load(&self, module: &str, arrival: &Arrival) -> Result<LoadedModule, SourceError> {
        let name = ResRef::new(module).map_err(|_| SourceError::InvalidName)?;
        let mut manager = self
            .manager
            .lock()
            .map_err(|_| SourceError::Failed("the resource manager lock is poisoned".into()))?;
        match manager.set_module_by_name(Some(&name)) {
            Ok(_) => {}
            Err(ResourceError::ModuleNotFound(_)) => return Err(SourceError::NoSuchModule),
            Err(e) => return Err(SourceError::Failed(e.to_string())),
        }
        load_module_arriving(&manager, module, 0, &self.options, arrival).map_err(source_error)
    }

    fn rebuild_kits(
        &self,
        module: &str,
        world: &mut World,
        templates: &[String],
    ) -> Result<(), SourceError> {
        let mut manager = self
            .manager
            .lock()
            .map_err(|_| SourceError::Failed("the resource manager lock is poisoned".into()))?;
        let name = ResRef::new(module).map_err(|_| SourceError::InvalidName)?;
        manager
            .set_module_by_name(Some(&name))
            .map_err(|e| SourceError::Failed(e.to_string()))?;
        crate::module::rebuild_spawn_kits(
            world,
            &manager,
            templates,
            &mut crate::module::KitCache::default(),
        )
        .map_err(source_error)?;
        Ok(())
    }

    fn adopt_conversations(
        &self,
        module: &str,
        world: &mut World,
        scripts: &BTreeSet<String>,
    ) -> Result<usize, SourceError> {
        let mut manager = self
            .manager
            .lock()
            .map_err(|_| SourceError::Failed("the resource manager lock is poisoned".into()))?;
        let name = ResRef::new(module).map_err(|_| SourceError::InvalidName)?;
        manager
            .set_module_by_name(Some(&name))
            .map_err(|e| SourceError::Failed(e.to_string()))?;
        Ok(crate::module::adopt_conversations(world, &manager, scripts))
    }
}

/// A [`ModuleSource`] over modules held in memory: each module is a list of
/// `name.ext` files over a set of files they share (for synthetic fixtures
/// and tools; nothing in it is read from a file system).
#[derive(Debug, Clone, Default)]
pub struct FilesModuleSource {
    shared: Vec<(String, Vec<u8>)>,
    modules: BTreeMap<String, Vec<(String, Vec<u8>)>>,
    options: LoadOptions,
}

impl FilesModuleSource {
    /// A source whose modules all see `shared`, loaded with `options`.
    #[must_use]
    pub fn new(shared: Vec<(String, Vec<u8>)>, options: LoadOptions) -> Self {
        Self {
            shared,
            modules: BTreeMap::new(),
            options,
        }
    }

    /// Adds module `name` (lowercased) with its own files, which replace
    /// shared files of the same name.
    pub fn add(&mut self, name: &str, files: Vec<(String, Vec<u8>)>) {
        self.modules.insert(name.to_ascii_lowercase(), files);
    }
}

impl FilesModuleSource {
    fn manager(&self, module: &str) -> Result<ResourceManager, SourceError> {
        let own = self.modules.get(module).ok_or(SourceError::NoSuchModule)?;
        let mut provider = MemoryProvider::new("modules", ProviderKind::Override);
        for (name, bytes) in self.shared.iter().chain(own) {
            let key = ResourceKey::parse(name).map_err(|e| SourceError::Failed(e.to_string()))?;
            provider.push(key, bytes.clone());
        }
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
        ResourceManager::from_layers(layers).map_err(|e| SourceError::Failed(e.to_string()))
    }
}

impl ModuleSource for FilesModuleSource {
    fn has_module(&self, module: &str) -> bool {
        self.modules.contains_key(&module.to_ascii_lowercase())
    }

    fn load(&self, module: &str, arrival: &Arrival) -> Result<LoadedModule, SourceError> {
        let manager = self.manager(module)?;
        load_module_arriving(&manager, module, 0, &self.options, arrival).map_err(source_error)
    }

    fn rebuild_kits(
        &self,
        module: &str,
        world: &mut World,
        templates: &[String],
    ) -> Result<(), SourceError> {
        let manager = self.manager(module)?;
        crate::module::rebuild_spawn_kits(
            world,
            &manager,
            templates,
            &mut crate::module::KitCache::default(),
        )
        .map_err(source_error)?;
        Ok(())
    }

    fn adopt_conversations(
        &self,
        module: &str,
        world: &mut World,
        scripts: &BTreeSet<String>,
    ) -> Result<usize, SourceError> {
        let manager = self.manager(module)?;
        Ok(crate::module::adopt_conversations(world, &manager, scripts))
    }
}

/// One module entered (counts only).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entered {
    /// The tick of the transition.
    pub tick: u64,
    /// What asked.
    pub source: TransitionSource,
    /// The module left.
    pub from: String,
    /// The module entered.
    pub module: String,
    /// Its area.
    pub area: String,
    /// Restored from kept state (or the same module again).
    pub reentered: bool,
    /// Entities in the module (player included).
    pub entities: usize,
    /// Scripts the load decoded (0 for a restored module).
    pub scripts_loaded: usize,
    /// Jobs the load queued (0 for a restored module).
    pub queued_at_load: usize,
}

/// Transition counters (tooling; not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TransitionStats {
    /// Requests stored, by source name.
    pub requested: BTreeMap<String, u64>,
    /// Requests dropped because one was already stored in the tick.
    pub ignored_while_pending: u64,
    /// Transitions done.
    pub performed: u64,
    /// Of those, to a module loaded from content.
    pub first_entries: u64,
    /// To a module restored from its kept state.
    pub reentries: u64,
    /// To the module the world was already in (the player is placed again).
    pub in_place: u64,
    /// Requests refused, by reason name.
    pub refused: BTreeMap<String, u64>,
    /// Conversations ended by leaving.
    pub conversations_ended: u64,
    /// Area `OnExit` hooks run.
    pub exit_hooks_run: u64,
    /// Arrivals at a module entry point (no waypoint asked for).
    pub arrived_at_entry: u64,
    /// Arrivals at a waypoint tag.
    pub arrived_at_waypoint: u64,
    /// Links met with a non-zero `LinkedToFlags` when a door or trigger
    /// asked for a transition (the flags are not interpreted).
    pub flagged_links: u64,
    /// Every module entered, in order.
    pub entered: Vec<Entered>,
    /// Door transitions asked for by the leader walking through the doorway
    /// of an open door (ADR-0023 amendment 7). Left out while zero, so a
    /// save that never did it keeps its bytes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub doorways_walked: u64,
    /// Conversation starts found waiting at the front of a queue of a module
    /// restored from its kept state, and dropped (ADR-0018 amendment 23).
    /// Left out while zero, so a save that never did it keeps its bytes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stale_starts_dropped: u64,
    /// Modules left and not kept, because `modulesave.2da` never keeps them.
    /// Left out while zero, so a save that never did it
    /// keeps its bytes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub not_kept: u64,
    /// Kept modules dropped on a change: never kept by `modulesave.2da`, or
    /// of the save group the module entered drops. Left
    /// out while zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kept_dropped: u64,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// Half the width of a doorway, along the door's own width: a crossing of
/// the door's plane farther from its middle is not a walk through it
/// (ADR-0023 amendment 7; KotOR.js's first transition line, provisional).
pub const DOORWAY_HALF_WIDTH_MM: i64 = 2_500;
/// The most the leader may move across a door's plane in one tick for the
/// move to be a walk through it (a jump by script is not).
pub const DOORWAY_MAX_STEP_MM: i64 = 1_000;
/// How far above or below the door the leader may stand.
pub const DOORWAY_HEIGHT_MM: i64 = 2_000;

/// Whether a move from `from` to `to` walks through the doorway of a door
/// standing at `door` with `facing`: it crosses the door's plane (through
/// the door's position, along its width, which is the facing turned back a
/// quarter turn, the model's X axis) within [`DOORWAY_HALF_WIDTH_MM`] of
/// its middle, by at most [`DOORWAY_MAX_STEP_MM`], within
/// [`DOORWAY_HEIGHT_MM`] of its height. Integers only.
#[must_use]
pub fn crosses_doorway(door: Position, facing: Facing, from: Position, to: Position) -> bool {
    through_doorway(door, facing, from, to, Some(DOORWAY_MAX_STEP_MM))
}

/// [`crosses_doorway`] for a line of any length (`longest` none).
fn through_doorway(
    door: Position,
    facing: Facing,
    from: Position,
    to: Position,
    longest: Option<i64>,
) -> bool {
    let (wx, wy) = crate::angle::unit_vector(Facing(facing.0.wrapping_sub(Facing::QUARTER_TURN)));
    let (nx, ny) = crate::angle::unit_vector(facing);
    let scale = i128::from(crate::angle::UNIT_VECTOR_SCALE);
    let local = |p: Position| {
        let dx = i128::from(p.x_mm) - i128::from(door.x_mm);
        let dy = i128::from(p.y_mm) - i128::from(door.y_mm);
        (
            (dx * i128::from(wx) + dy * i128::from(wy)) / scale,
            (dx * i128::from(nx) + dy * i128::from(ny)) / scale,
        )
    };
    let (u0, v0) = local(from);
    let (u1, v1) = local(to);
    if (v0 < 0) == (v1 < 0) || longest.is_some_and(|l| (v1 - v0).abs() > i128::from(l)) {
        return false;
    }
    if (i128::from(to.z_mm) - i128::from(door.z_mm)).abs() > i128::from(DOORWAY_HEIGHT_MM) {
        return false;
    }
    // Where the move meets the plane, along the width (v1 != v0: the signs
    // differ).
    let u = u0 + (u1 - u0) * (-v0) / (v1 - v0);
    u.abs() <= i128::from(DOORWAY_HALF_WIDTH_MM)
}

/// A door's `TransitionDestin` (the name of where it leads, shown near an
/// open one): the instance's, unless it says nothing, else the template's.
#[must_use]
pub fn read_destination(
    template: Option<&Struct>,
    instance: Option<&Struct>,
) -> crate::ai::NamePart {
    let part = |s: Option<&Struct>| {
        crate::ai::NamePart::from_loc(s.and_then(|s| s.get_locstring("TransitionDestin")))
    };
    let own = part(instance);
    if own.says_something() {
        own
    } else {
        part(template)
    }
}

/// The ground distance, mm (rounded down), from `p` to a polygon: 0 inside
/// it or on its edge, else to the nearest point of its edges. Integers only.
fn polygon_distance_mm(poly: &[Point2], p: Point2) -> i64 {
    if poly.is_empty() {
        return i64::MAX;
    }
    if polygon_contains(poly, p) {
        return 0;
    }
    let mut best = i128::MAX;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let (abx, aby) = (
            i128::from(b.x) - i128::from(a.x),
            i128::from(b.y) - i128::from(a.y),
        );
        let (apx, apy) = (
            i128::from(p.x) - i128::from(a.x),
            i128::from(p.y) - i128::from(a.y),
        );
        let len2 = abx * abx + aby * aby;
        let t = apx * abx + apy * aby;
        // Squared: to an end of the edge, or to its line between the ends.
        let d2 = if t <= 0 {
            apx * apx + apy * apy
        } else if t >= len2 {
            let (bpx, bpy) = (apx - abx, apy - aby);
            bpx * bpx + bpy * bpy
        } else {
            let cross = apx * aby - apy * abx;
            cross.saturating_mul(cross) / len2
        };
        best = best.min(d2);
    }
    i64::try_from(best.isqrt()).unwrap_or(i64::MAX)
}

/// The transition state of a world: its source, the links of the loaded
/// module, the request of the tick, the kept modules and the counters.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TransitionState {
    /// Re-attached by the caller on restore (ADR-0031).
    #[serde(skip)]
    pub(crate) source: Option<Arc<dyn ModuleSource>>,
    /// (Save load times) The kept modules a restore left without their
    /// content, built after the load ([`DeferredContent`]); `None` once all
    /// are in. Never saved: a save waits for them.
    #[serde(skip)]
    pub(crate) deferred: Option<Arc<dyn DeferredContent>>,
    /// Door and trigger links of the loaded module (static).
    pub(crate) links: BTreeMap<EntityId, Link>,
    pub(crate) pending: Option<TransitionRequest>,
    /// The modules left, by name: each a whole world frozen at the tick it
    /// was left (its own `kept` is empty). Shared, copied on write (`Arc::make_mut`), so a
    /// copy of the world (the party tactician's probes, ADR-0056 phase 2) does not
    /// copy every kept module.
    pub(crate) kept: BTreeMap<String, Arc<World>>,
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: TransitionStats,
    /// Per door: its `TransitionDestin`, read from content at load and again
    /// on a restore. Presentation (the area-transition panel): not saved,
    /// so the bytes of a save do not change.
    #[serde(skip)]
    pub(crate) destinations: BTreeMap<EntityId, crate::ai::NamePart>,
}

/// Shifts every due time of the queue by `delta` ticks.
fn shift_queue(state: &mut ScriptState, delta: u64) {
    if delta == 0 {
        return;
    }
    let old = std::mem::take(&mut state.queue);
    state.queue = old
        .into_iter()
        .map(|((due, seq), job)| ((due.saturating_add(delta), seq), job))
        .collect();
}

/// Brings the work queue of a kept module, just entered again, onto the
/// run's clock: `delta` is the time away, `now`
/// the current tick. Script work the original keeps in a module's event
/// queue holds its deadline, so what fell due meanwhile runs on the first
/// pass; the module and area heartbeats start a fresh cycle; an action wait
/// in progress ends at its original deadline on the run's clock (the time
/// away counts, ADR-0023 amendment 18); everything else (the engine's own
/// timed work: fades, landing grenades and shots) resumes with the delay it
/// had left.
/// The heartbeats of creatures restart a fresh cycle too, from `fresh_beats`
/// (queue key to new due tick): missed beats are not
/// replayed and the delay left is not kept.
fn resume_kept_queue(
    state: &mut ScriptState,
    delta: u64,
    now: u64,
    fresh_beats: &BTreeMap<(u64, u64), u64>,
) {
    // A wait in progress keeps its deadline on the run's clock: the time away
    // counts, so one that fell due meanwhile ends on the first update.
    for obj in state.objects.values_mut() {
        for queued in &mut obj.actions {
            if let Action::Wait { ticks_left } = &mut queued.action {
                *ticks_left = ticks_left.saturating_sub(delta);
            }
        }
    }
    let old = std::mem::take(&mut state.queue);
    state.queue = old
        .into_iter()
        .map(|((due, seq), job)| {
            let due = match &job {
                Job::Heartbeat { .. } if fresh_beats.contains_key(&(due, seq)) => {
                    fresh_beats[&(due, seq)]
                }
                Job::Continuation { .. }
                | Job::Hook { .. }
                | Job::Destroy { .. }
                | Job::DestroyItem { .. } => due,
                Job::Heartbeat {
                    owner: ScriptObject::Module | ScriptObject::Area,
                } => now.saturating_add(crate::script::HEARTBEAT_TICKS),
                _ => due.saturating_add(delta),
            };
            ((due, seq), job)
        })
        .collect();
}

impl World {
    /// The new due tick of every heartbeat of a creature (or the player) in
    /// the work queue, a fresh cycle from `now` with the period its own
    /// stream gives, by queue key.
    fn fresh_creature_beats(&self, now: u64) -> BTreeMap<(u64, u64), u64> {
        let Some(script) = self.script.as_deref() else {
            return BTreeMap::new();
        };
        script
            .queue
            .iter()
            .filter_map(|(key, job)| match job {
                Job::Heartbeat {
                    owner: owner @ ScriptObject::Entity(id),
                } if self.entities.get(id).is_some_and(|e| {
                    matches!(e.kind, EntityKind::Player | EntityKind::Creature)
                }) =>
                {
                    Some((*key, now.saturating_add(self.heartbeat_period(*owner, now))))
                }
                _ => None,
            })
            .collect()
    }

    /// Gives the world the source it loads other modules from. Without one
    /// every transition is refused (`NoModuleSource`) and a door that leads
    /// to another module offers nothing (`TransitionNotBuilt`).
    pub fn attach_module_source(&mut self, source: Arc<dyn ModuleSource>) {
        self.transit.source = Some(source);
    }

    /// (Save load times) Hands the world what gives its kept modules the
    /// content a restore left for later (`world_save::restore_world_deferring`);
    /// `None` once every one is in.
    pub fn set_deferred_content(&mut self, deferred: Option<Arc<dyn DeferredContent>>) {
        self.transit.deferred = deferred;
    }

    /// Whether kept modules still wait for content the restore left for later.
    #[must_use]
    pub fn has_deferred_content(&self) -> bool {
        self.transit.deferred.is_some()
    }

    /// (Save load times) Puts in the kept modules built after the load: each
    /// of `attached` replaces the kept module of its name when that is still
    /// the very world the restore left (`originals`, the same `Arc`); one the
    /// run has entered or replaced since is left as it is. Returns how many
    /// were put in.
    pub fn install_deferred_kept(
        &mut self,
        originals: &BTreeMap<String, Arc<World>>,
        attached: BTreeMap<String, Arc<World>>,
    ) -> usize {
        let mut put = 0;
        for (name, world) in attached {
            let same = match (self.transit.kept.get(&name), originals.get(&name)) {
                (Some(live), Some(original)) => Arc::ptr_eq(live, original),
                _ => false,
            };
            if same {
                self.transit.kept.insert(name, world);
                put += 1;
            }
        }
        // Every kept module the restore left is in now, or was entered (and
        // got its content then).
        self.transit.deferred = None;
        put
    }

    /// Whether the world can enter other modules.
    #[must_use]
    pub fn has_module_source(&self) -> bool {
        self.transit.source.is_some()
    }

    /// The loaded module's name (lowercase).
    #[must_use]
    pub fn module_name(&self) -> Option<&str> {
        self.module_view().map(|v| v.module.as_str())
    }

    /// The modules left and kept, by name.
    #[must_use]
    pub fn kept_modules(&self) -> Vec<&str> {
        self.transit.kept.keys().map(String::as_str).collect()
    }

    /// A kept module's world (frozen at the tick it was left).
    #[must_use]
    pub fn kept_module(&self, name: &str) -> Option<&World> {
        self.transit.kept.get(name).map(|w| &**w)
    }

    /// Transition counters (not hashed).
    #[must_use]
    pub fn transition_stats(&self) -> &TransitionStats {
        &self.transit.stats
    }

    /// The link of a door or trigger of the loaded module.
    #[must_use]
    pub fn link_of(&self, id: EntityId) -> Option<&Link> {
        self.transit.links.get(&id)
    }

    /// Every link of the loaded module, in handle order.
    pub fn links(&self) -> impl Iterator<Item = (EntityId, &Link)> {
        self.transit.links.iter().map(|(id, l)| (*id, l))
    }

    /// The request stored for the end of this tick, if any.
    #[must_use]
    pub fn pending_transition(&self) -> Option<&TransitionRequest> {
        self.transit.pending.as_ref()
    }

    /// Installs a link (module loading).
    pub(crate) fn set_link(&mut self, id: EntityId, link: Link) {
        self.transit.links.insert(id, link);
    }

    /// Records a door's destination name (module loading, a restore); a
    /// name that says nothing is not kept.
    pub(crate) fn set_door_destination(&mut self, id: EntityId, name: crate::ai::NamePart) {
        if name.says_something() {
            self.transit.destinations.insert(id, name);
        }
    }

    /// The name of where a door leads (`TransitionDestin`) as text, through
    /// the attached talk table else the embedded substring; `None` when it
    /// has none or its link does not leave the module (`Link::leaves`), open
    /// or closed (ADR-0023 amendment 9). Presentation only: never in an
    /// event or a hash.
    #[must_use]
    pub fn door_destination(&self, id: EntityId) -> Option<String> {
        if !self.transit.links.get(&id).is_some_and(Link::leaves) {
            return None;
        }
        let part = self.transit.destinations.get(&id)?;
        let text = part
            .strref
            .and_then(|s| self.talk.as_ref().and_then(|t| t.text(s)))
            .filter(|t| !t.trim().is_empty())
            .or_else(|| part.own_text(self.talk.as_deref()))?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// The trigger that leads to another module, names a destination and
    /// whose polygon is nearest the leader on the ground, within `reach_mm`:
    /// the trigger, that distance (0 inside it) and the name (ADR-0023
    /// amendment 10). Presentation only: never in an event or a hash.
    #[must_use]
    pub fn trigger_exit_near(&self, reach_mm: i64) -> Option<(EntityId, i64, String)> {
        let leader = self.control.leader()?;
        let at = self.entities.get(&leader)?.position;
        let state = self.script.as_deref()?;
        let c = |v: i64| i32::try_from(v).unwrap_or(0);
        let point = Point2::new(c(at.x_mm), c(at.y_mm));
        let mut best: Option<(EntityId, i64, String)> = None;
        for (trigger, polygon) in &state.polygons {
            let d = polygon_distance_mm(polygon, point);
            if d > reach_mm || best.as_ref().is_some_and(|b| b.1 <= d) {
                continue;
            }
            if let Some(name) = self.door_destination(*trigger) {
                best = Some((*trigger, d, name));
            }
        }
        best
    }

    /// The leader and where it stood before this tick's movement (the
    /// doorway test compares it with where it stands after).
    pub(crate) fn leader_before_move(&self) -> Option<(EntityId, Position)> {
        let leader = self.control.leader()?;
        Some((leader, self.entities.get(&leader)?.position))
    }

    /// Whether the doorway of a door that leads to another module lies between
    /// `from` and `to`, the door open or not. Nobody who arrives is placed
    /// beyond it: a leader's first step from there would leave again
    /// (ADR-0023 amendment 18).
    pub(crate) fn exit_door_between(&self, from: Position, to: Position) -> bool {
        self.transit
            .links
            .iter()
            .filter(|(_, link)| link.leaves())
            .filter_map(|(id, _)| self.entities.get(id))
            .any(|e| {
                e.kind == EntityKind::Door && through_doorway(e.position, e.facing, from, to, None)
            })
    }

    /// After movement: the leader who walked through the doorway of an open
    /// door that leads to another module, in free play, leaves through it,
    /// as a use of the door does (ADR-0023 amendment 7; KotOR.js
    /// `ModuleDoor::transitNPC`). A closed door blocks the way and is left
    /// by using it, as before.
    pub(crate) fn doorway_phase(&mut self, before: Option<(EntityId, Position)>) {
        let Some((leader, from)) = before else {
            return;
        };
        if self.control.leader() != Some(leader)
            || !matches!(self.control.context(), PlayContext::World)
            || self.transit.pending.is_some()
            || !self.has_module_source()
        {
            return;
        }
        let Some(to) = self.entities.get(&leader).map(|e| e.position) else {
            return;
        };
        if to == from {
            return;
        }
        let through = self
            .transit
            .links
            .iter()
            .filter(|(_, link)| link.leaves())
            .map(|(id, _)| *id)
            .find(|id| {
                self.entities.get(id).is_some_and(|e| {
                    e.kind == EntityKind::Door
                        && e.interact.as_deref().is_some_and(|i| i.open)
                        && crosses_doorway(e.position, e.facing, from, to)
                })
            });
        if let Some(door) = through {
            self.transit.stats.doorways_walked += 1;
            self.request_door_transition(door);
        }
    }

    /// Stores a request for the end of the tick. The first request of a tick
    /// wins (both reference engines ignore a transition while one is
    /// loading); a later one is counted.
    pub(crate) fn request_transition(&mut self, request: TransitionRequest) {
        if self.transit.pending.is_some() {
            self.transit.stats.ignored_while_pending += 1;
            return;
        }
        *self
            .transit
            .stats
            .requested
            .entry(source_name(request.source).to_owned())
            .or_insert(0) += 1;
        self.transit.pending = Some(request);
    }

    /// Requests the transition of a door the actor acted on.
    pub(crate) fn request_door_transition(&mut self, door: EntityId) {
        let Some(link) = self.transit.links.get(&door).cloned() else {
            return;
        };
        let Some(module) = link.module else {
            return;
        };
        if link.flags != 0 {
            self.transit.stats.flagged_links += 1;
        }
        self.request_transition(TransitionRequest {
            source: TransitionSource::Door,
            module,
            waypoint: link.target.unwrap_or_default(),
        });
    }

    /// Whether `mover` entering `trigger` leaves the module: the leader
    /// enters a trigger that links to a module, out of a conversation.
    pub(crate) fn leads_away(
        control: &ControlState,
        links: &BTreeMap<EntityId, Link>,
        trigger: EntityId,
        mover: EntityId,
    ) -> bool {
        control.leader() == Some(mover)
            && matches!(control.context(), PlayContext::World)
            && links.get(&trigger).is_some_and(Link::leaves)
    }

    /// Requests the transition of a trigger the leader entered.
    pub(crate) fn request_trigger_transition(&mut self, trigger: EntityId) {
        let Some(link) = self.transit.links.get(&trigger).cloned() else {
            return;
        };
        let Some(module) = link.module else {
            return;
        };
        if link.flags != 0 {
            self.transit.stats.flagged_links += 1;
        }
        self.request_transition(TransitionRequest {
            source: TransitionSource::Trigger,
            module,
            waypoint: link.target.unwrap_or_default(),
        });
    }

    /// Requests a transition as `StartNewModule` does. For tools and tests
    /// that force a transition without content that asks for one.
    #[doc(hidden)]
    pub fn force_transition(&mut self, module: &str, waypoint: &str) {
        self.request_transition(TransitionRequest {
            source: TransitionSource::Script,
            module: module.to_owned(),
            waypoint: waypoint.to_owned(),
        });
    }

    /// Whether a player could arrive at `waypoint` (a tag, any case; empty:
    /// the module's entry point) in the loaded module.
    #[must_use]
    pub fn can_arrive_at(&self, waypoint: &str) -> bool {
        self.resolve_arrival(&waypoint.trim().to_ascii_lowercase())
            .is_some()
    }

    /// Where the player would arrive: the waypoint's placement, or the
    /// module's entry point when `waypoint` is empty. Waypoints are looked up
    /// first, then any other object, by lowercase tag, in handle order.
    fn resolve_arrival(&self, waypoint: &str) -> Option<(Position, Facing)> {
        let view = self.module_view()?;
        if waypoint.is_empty() {
            return Some((view.entry, view.entry_facing));
        }
        for waypoints_only in [true, false] {
            // An object a script made is an arrival point like any other
            // (ADR-0023 amendment 17).
            for d in view.entities.iter().chain(self.objects.descriptors.iter()) {
                if d.id == view.player
                    || (d.kind == EntityKind::Waypoint) != waypoints_only
                    || !self.entities.contains_key(&d.id)
                {
                    continue;
                }
                if d.tag
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(waypoint))
                {
                    return self.placement(d.id);
                }
            }
        }
        None
    }

    /// The trigger polygons of the module, each with the mean of its points (mm) and whether it
    /// links to another module, in handle order. For host tools: nothing changes.
    #[must_use]
    pub fn trigger_centres(&self) -> Vec<(EntityId, i32, i32, bool)> {
        let Some(state) = self.script.as_deref() else {
            return Vec::new();
        };
        state
            .polygons
            .iter()
            .map(|(trigger, polygon)| {
                let n = i64::try_from(polygon.len().max(1)).unwrap_or(1);
                let mean = |f: fn(&Point2) -> i32| {
                    i32::try_from(polygon.iter().map(|p| i64::from(f(p))).sum::<i64>() / n)
                        .unwrap_or(0)
                };
                (
                    *trigger,
                    mean(|p| p.x),
                    mean(|p| p.y),
                    self.transit.links.get(trigger).is_some_and(Link::leaves),
                )
            })
            .collect()
    }

    /// Puts an arriving `player` (the main character, or the companion that
    /// leads) at a point: snapped to the walkmesh, idle. Nothing
    /// fires here. It is counted as already inside only the trigger
    /// polygons that link to another module (arriving inside one must not
    /// send it straight back); every other polygon that contains it is
    /// entered by the next trigger phase (ADR-0012 amendment 8). Returns
    /// where it stands.
    pub(crate) fn place_arriving(
        &mut self,
        player: EntityId,
        at: Position,
        facing: Facing,
    ) -> Option<Position> {
        // A point that is not on the walkmesh is replaced by the nearest
        // one that is, within the game's arrival search (ADR-0012
        // amendment 42); with none, the point is kept.
        let reach = self.game.traits().arrival_search_mm.0;
        let snapped = self.walkmesh().map_or(at, |w| {
            Self::nearest_usable(at, reach, |p| w.snap(to_mm3(p)).map(from_mm3)).unwrap_or(at)
        });
        let e = self.entities.get_mut(&player)?;
        e.position = snapped;
        e.facing = facing;
        e.locomotion = crate::locomotion::Locomotion::Idle;
        e.arrived = None;
        self.arrive_in_polygons(player, snapped);
        Some(snapped)
    }

    /// A creature an arrival places at `at` (the leader, the main character
    /// or a follower) counts as inside only the polygons there that link to
    /// another module, so that nobody arriving in one is sent straight back;
    /// every other polygon that contains it is entered by the next trigger
    /// phase, as a walk in would be (ADR-0012 amendments 8 and 40).
    pub(crate) fn arrive_in_polygons(&mut self, id: EntityId, at: Position) {
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        let c = |v: i64| i32::try_from(v).unwrap_or(0);
        let point = Point2::new(c(at.x_mm), c(at.y_mm));
        for (trigger, polygon) in &state.polygons {
            let leaves = self.transit.links.get(trigger).is_some_and(Link::leaves);
            let inside = leaves && polygon_contains(polygon, point);
            let occupants = state.occupants.entry(*trigger).or_default();
            if inside {
                occupants.insert(id);
            } else {
                occupants.remove(&id);
            }
        }
    }

    /// Queues the module load events of an arrival in a module that was not
    /// just loaded: `OnModuleLoad`, `OnClientEnter` and the area's `OnEnter`,
    /// due next tick (a fresh load queued its own).
    fn queue_arrival_events(&mut self) {
        let next = self.now().saturating_add(1);
        let Some(player) = self.player() else {
            return;
        };
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        let has = |s: &ScriptState, o: ScriptObject, h: ScriptHook| {
            s.obj(o).is_some_and(|x| x.hooks.contains_key(&h))
        };
        let entering = EventData {
            entering: Some(ScriptObject::Entity(player)),
            ..EventData::default()
        };
        let jobs = [
            (
                ScriptObject::Module,
                ScriptHook::ModuleLoad,
                EventData::default(),
            ),
            (ScriptObject::Module, ScriptHook::ClientEnter, entering),
            (ScriptObject::Area, ScriptHook::Enter, entering),
        ];
        for (owner, hook, data) in jobs {
            if has(state, owner, hook) {
                state.push(next, Job::Hook { owner, hook, data });
            }
        }
    }

    /// Carries what is not a module's own from the module being left (`old`)
    /// into this world, which has just been loaded or restored (module docs,
    /// step 3). The old world's events of the tick come along.
    fn carry_from(&mut self, old: &mut World, returning: bool) {
        // A store that was open is closed by leaving the module; its event
        // travels with the old world's events (ADR-0037 decision 6).
        old.close_store_for_transition();
        old.close_upgrade_for_transition();
        old.close_swoop_for_transition();
        old.drop_orders_for_transition();
        // (ADR-0027 amendment 22) The switch is the arriving table's: a kept
        // module's own record (the creature it was switched to when left)
        // does not decide who arrives.
        self.party.switched = None;
        let player = self.player();
        self.out = std::mem::take(&mut old.out);
        let delta = old.tick.0.saturating_sub(self.tick.0);
        self.tick = old.tick;
        self.rng = old.rng.clone();
        // The combat dice and the attack-variant stream are the run's too
        // (ADR-0023 amendment 3): a new module world is built with seed 0,
        // and without this every fight after a module change would draw
        // the same rolls whatever the run's seed.
        self.combat.dice = old.combat.dice.clone();
        self.combat.variants = old.combat.variants.clone();
        self.env = old.env.clone();
        self.last_action_id = old.last_action_id;
        self.steer_turn_units = old.steer_turn_units;
        self.talk = old.talk.clone();
        if self.journal_defs.is_none() {
            self.journal_defs = old.journal_defs.clone();
        }
        self.party_record = old.party_record.clone();
        // The player's settings (difficulty, party and enemy tactics, the
        // companions' stances, and the host options: the skip policy and the
        // minigame stand-in) are the run's, not the module's: the whole set
        // moves in one clone, so a setting added later is carried too
        // (`settings.rs`).
        self.settings = old.settings.clone();
        // (ADR-0059) The run's debug records follow the run.
        self.debug = old.debug.clone();
        self.control_stats = old.control_stats.clone();
        self.interact_stats = old.interact_stats.clone();
        self.transit.source = old.transit.source.clone();
        self.transit.deferred = old.transit.deferred.take();
        self.transit.kept = std::mem::take(&mut old.transit.kept);
        self.transit.stats = std::mem::take(&mut old.transit.stats);
        self.transit.pending = None;
        crate::effects::carry_over(self, old, delta, returning);
        self.stealth_shift_countdowns(delta);
        // Nobody arrives in stealth; Solo Mode travels as it is.
        self.stealth_leave_area();
        crate::powers::carry_over(self, old);
        crate::presentation::carry_over(self, old);
        // The level-up policy and the experience still to be forced are the
        // run's, not the module's (ADR-0026 amendment 2).
        self.levelup = old.levelup.clone();
        self.minigame.stats = std::mem::take(&mut old.minigame.stats);
        if let (Some(new_player), Some(old_player)) = (player, old.player()) {
            for forced in &mut self.levelup.forced {
                if forced.1 == old_player {
                    forced.1 = new_player;
                }
            }
        }

        // Scripts a tool forced for later ticks (test-only, `--run-script`)
        // are the run's, not the module's: they follow the player into the
        // next module; one aimed at another entity of the old module is
        // dropped.
        self.objects.forced_credits = std::mem::take(&mut old.objects.forced_credits);
        self.objects.forced = std::mem::take(&mut old.objects.forced)
            .into_iter()
            .filter_map(|(tick, name, target)| match target {
                ScriptObject::Entity(e) if Some(e) == old.player() => {
                    player.map(|p| (tick, name, ScriptObject::Entity(p)))
                }
                ScriptObject::Entity(_) => None,
                other => Some((tick, name, other)),
            })
            .collect();

        // The player leads a party of one; the locks are the player's, not
        // the module's. The restrict mode is the area's (ADR-0014 amendment
        // 3): off in a module entered for the first time, and what it was in
        // one returned to.
        if let Some(p) = player {
            let restrict = self.control.restrict_mode();
            let mut control = ControlState::party_of_one(p);
            for (kind, lock) in old.control.locks() {
                if *kind != LockKind::RestrictMode {
                    control.acquire(*kind, &lock.scope, lock.release);
                }
            }
            let _ = control.set_restrict_mode(restrict);
            self.control = control;
            if let Some(sheet) = old_player_sheet(old) {
                self.set_sheet(p, sheet);
            }
            // (ADR-0029 amendment 28) Whether it is drawn is its own state, as
            // a member's is, whatever a kept module last saw of it.
            let hidden = old
                .player()
                .is_some_and(|o| old.entities.get(&o).is_some_and(|e| e.hidden));
            if let Some(e) = self.entities.get_mut(&p) {
                e.hidden = hidden;
            }
            // The party table, solo mode and the members travel too; the
            // members wait for `arrive_party` (ADR-0027 decision 4).
            self.receive_party(old);
        }
        self.carry_player_items(old);
        // (ADR-0027 amendment 22) A switched character arriving in a kept
        // module takes the player creature's looks there too (a module loaded
        // fresh builds them from its sheet). The main character takes their
        // own back in a module a switched character was in (amendment 38).
        if (self.party.switched.is_some() || returning)
            && let (Some(p), Some(o)) = (player, old.player())
            && let Some(theirs) = old
                .module_view()
                .and_then(|v| v.entities.iter().find(|d| d.id == o))
                .cloned()
        {
            if let Some(module) = self.module.as_mut()
                && let Some(mine) = std::sync::Arc::make_mut(module)
                    .view
                    .entities
                    .iter_mut()
                    .find(|d| d.id == p)
            {
                mine.model = theirs.model;
                mine.head = theirs.head;
            }
            // Scripts find it by its own tag.
            let tag = old
                .script
                .as_deref()
                .and_then(|s| s.objects.get(&o))
                .map(|obj| obj.tag.clone())
                .or(theirs.tag);
            if let Some(tag) = tag {
                self.retag(p, &tag);
            }
        }
        // Reputation is the game's, not the module's (ADR-0024 amendment 10):
        // what scripts adjusted holds in the next module, over the table.
        self.carry_faction_adjustments(old);
        self.commerce.carry_from(&old.commerce);
        self.galaxy.carry_from(&old.galaxy);
        self.pazaak.carry_from(&old.pazaak);
        if self.pazaak_decks.is_none() {
            self.pazaak_decks.clone_from(&old.pazaak_decks);
        }
        if self.dialog_pullbacks.is_none() {
            self.dialog_pullbacks.clone_from(&old.dialog_pullbacks);
        }
        if self.planets.is_none() {
            self.planets.clone_from(&old.planets);
        }
        if self.module_saves.is_none() {
            self.module_saves.clone_from(&old.module_saves);
        }
        if self.shields.is_none() {
            self.shields.clone_from(&old.shields);
        }
        if self.death_spares.is_none() {
            self.death_spares = old.death_spares;
        }
        if self.minigame.swoop_upgrades.is_none() {
            self.minigame
                .swoop_upgrades
                .clone_from(&old.minigame.swoop_upgrades);
        }

        let beats = if returning {
            self.fresh_creature_beats(old.tick.0)
        } else {
            BTreeMap::new()
        };
        let old_player = old.player();
        if let (Some(new), Some(prev)) = (self.script.as_deref_mut(), old.script.as_deref()) {
            new.globals = prev.globals.clone();
            new.journal = prev.journal.clone();
            new.dialogue.custom_tokens = prev.dialogue.custom_tokens.clone();
            new.dialogue.reply_records = prev.dialogue.reply_records.clone();
            new.log = prev.log.clone();
            new.stats = prev.stats.clone();
            new.dialogue_stats = prev.dialogue_stats.clone();
            if let (Some(p), Some(o)) = (player, old_player)
                && let Some(mut carried) = prev.objects.get(&o).cloned()
            {
                carried.actions.clear();
                carried.commandable = true;
                new.objects.insert(p, carried);
                // The player spawned once, in the first module.
                new.queue.retain(|_, job| {
                    !matches!(
                        job,
                        Job::Hook { owner, hook: ScriptHook::Spawn, .. }
                            if *owner == ScriptObject::Entity(p)
                    )
                });
            }
            if returning {
                resume_kept_queue(new, delta, old.tick.0, &beats);
            } else {
                shift_queue(new, delta);
            }
        }
        // The player's AI state travels as a member's does (`party/carry.rs`).
        if let (Some(p), Some(o)) = (player, old_player) {
            if let Some(v) = old.ai.known.get(&o) {
                self.ai.known.insert(p, v.clone());
            }
            // What the one arriving lacks is cleared: in a module kept from a
            // visit of a switched character, the player creature still has
            // that character's (ADR-0027 amendment 30).
            copy_or_clear(&old.ai.names, o, &mut self.ai.names, p);
            copy_or_clear(&old.ai.listeners, o, &mut self.ai.listeners, p);
            copy_or_clear(&old.ai.npc_style, o, &mut self.ai.npc_style, p);
            copy_or_clear(&old.ai.last_feat, o, &mut self.ai.last_feat, p);
        }

        // (ADR-0027 amendment 22) A switched character that was a creature of
        // its own in the module left (not that module's player creature) has
        // gone on as the player: it leaves that module.
        if let Some(o) = old_player
            && old.party.switched.is_some()
            && old.module_view().is_some_and(|v| v.player != o)
        {
            old.remove_quietly(o);
        }
    }

    /// The last phase of a tick: performs the transition requested during
    /// it, or refuses it (module docs).
    pub(crate) fn transition_phase(&mut self) {
        if self.transit.pending.is_none() {
            return;
        }
        // Script work already due at this tick runs before the module is
        // left (ADR-0023 amendment 19): what a conversation or a later phase
        // queued with no delay after this tick's script phase. The request is
        // still pending, so one made by that work is a later request and is
        // counted. Work due later stays queued for the kept module.
        if self.script.is_some() {
            self.script_phase();
        }
        let Some(request) = self.transit.pending.take() else {
            return;
        };
        let module = request.module.trim().to_ascii_lowercase();
        let requested = request.waypoint.trim().to_ascii_lowercase();
        // The waypoint the player arrives at: the one asked for, or, for a
        // script's `StartNewModule` naming a waypoint the target module does
        // not have, the module's entry point (ADR-0023 amendment 4).
        let mut waypoint = requested.clone();
        let source = request.source;
        let refuse = |w: &mut World, reason: TransitionRefusal| {
            let tick = w.tick();
            *w.transit
                .stats
                .refused
                .entry(refusal_name(reason).to_owned())
                .or_insert(0) += 1;
            w.out.push(CoreEvent::ModuleTransitionRefused {
                tick,
                source,
                module: module.clone(),
                waypoint: requested.clone(),
                reason,
            });
        };
        // A waypoint the target does not have is its entry point, whoever asks
        // (ADR-0023 amendments 4 and 16).

        // A character switch that waits for the end of a scene comes first:
        // the change of module ends the scene, and the one switched to
        // arrives (ADR-0027 amendment 34).
        if self.party.pending_switch.is_some() {
            if self.dialogue().is_some_and(|d| d.active.is_some()) {
                self.end_conversation(cotoroid_protocol::DialogueEndReason::OwnerGone);
                self.transit.stats.conversations_ended += 1;
            }
            self.apply_pending_switch();
        }

        let (Some(loader), Some(view), Some(player)) = (
            self.transit.source.clone(),
            self.module_view(),
            self.player(),
        ) else {
            refuse(self, TransitionRefusal::NoModuleSource);
            return;
        };
        let from = view.module.clone();
        let player_has_model = view.entities.first().is_some_and(|d| d.model.is_some());
        if ResRef::new(&module).is_err() {
            refuse(self, TransitionRefusal::InvalidName);
            return;
        }

        // Step 1: make the target ready without touching the old module.
        enum Target {
            InPlace,
            Kept(Arc<World>),
            Loaded(Box<LoadedModule>),
        }
        // Whether a module's state may be entered again: `modulesave.2da`
        // keeps it, and entering the target does not drop its save group.
        // A state that may not is dropped once the change is made.
        let saves = self.module_saves.clone();
        let reusable = |m: &str| {
            saves
                .as_deref()
                .is_none_or(|t| t.kept(m) && !t.entry_drops(&module, m))
        };
        let target = if module == from && reusable(&from) {
            if self.resolve_arrival(&waypoint).is_none() {
                waypoint.clear();
            }
            Target::InPlace
        } else if module != from
            && reusable(&module)
            && let Some(kept) = self.transit.kept.remove(&module)
        {
            // A kept module whose content the restore left for later gets it
            // now, before anything of it runs (it waits for it if need be).
            let kept = match self.transit.deferred.clone() {
                Some(d) if d.pending(&module) => match d.attached(&module, &kept) {
                    Ok(attached) => attached,
                    Err(_) => {
                        self.transit.kept.insert(module.clone(), kept);
                        refuse(self, TransitionRefusal::LoadFailed);
                        return;
                    }
                },
                _ => kept,
            };
            if kept.resolve_arrival(&waypoint).is_none() {
                waypoint.clear();
            }
            Target::Kept(kept)
        } else {
            let sheet = self.sheet(player).cloned();
            let Some(sheet) = sheet else {
                refuse(self, TransitionRefusal::LoadFailed);
                return;
            };
            let appearance = player_has_model.then_some(sheet.appearance);
            let mut arrival = Arrival {
                waypoint: waypoint.clone(),
                player: BuiltPlayer { sheet, appearance },
            };
            let mut attempt = loader.load(&module, &arrival);
            if !waypoint.is_empty() && matches!(attempt, Err(SourceError::NoSuchWaypoint)) {
                waypoint.clear();
                arrival.waypoint.clear();
                attempt = loader.load(&module, &arrival);
            }
            match attempt {
                Ok(loaded) => Target::Loaded(Box::new(loaded)),
                Err(error) => {
                    refuse(
                        self,
                        match error {
                            SourceError::NoSuchModule => TransitionRefusal::ModuleNotFound,
                            SourceError::InvalidName => TransitionRefusal::InvalidName,
                            SourceError::NoSuchWaypoint => TransitionRefusal::WaypointNotFound,
                            SourceError::Failed(_) => TransitionRefusal::LoadFailed,
                        },
                    );
                    return;
                }
            }
        };

        // Step 2: leave the old module.
        // A real minigame session dies with the module (ADR-0049).
        self.close_minigame_session();
        if self.dialogue().is_some_and(|d| d.active.is_some()) {
            self.end_conversation(cotoroid_protocol::DialogueEndReason::OwnerGone);
            self.transit.stats.conversations_ended += 1;
        }
        let exiting = EventData {
            exiting: Some(ScriptObject::Entity(player)),
            ..EventData::default()
        };
        let has_exit = self
            .script
            .as_deref()
            .and_then(|s| s.obj(ScriptObject::Area))
            .is_some_and(|a| a.hooks.contains_key(&ScriptHook::Exit));
        if has_exit {
            self.transit.stats.exit_hooks_run += 1;
        }
        self.fire_hook(ScriptObject::Area, ScriptHook::Exit, exiting);
        // A request made by an exit script is dropped (the first one won).
        if self.transit.pending.take().is_some() {
            self.transit.stats.ignored_while_pending += 1;
        }
        if let Some(e) = self.entities.get_mut(&player) {
            e.locomotion = crate::locomotion::Locomotion::Idle;
        }

        // Steps 3 and 4: swap the worlds.
        let tick = self.tick();
        let (reentered, fresh) = match target {
            Target::InPlace => {
                // The module is left and entered again as a kept one is:
                // no time away, the heartbeats restart.
                let beats = self.fresh_creature_beats(tick.0);
                if let Some(script) = self.script.as_deref_mut() {
                    resume_kept_queue(script, 0, tick.0, &beats);
                }
                self.fade_in_covered_arrival();
                (true, None)
            }
            Target::Kept(world) => {
                self.swap_in(Arc::unwrap_or_clone(world), &from, true);
                self.drop_waiting_conversation_starts();
                (true, None)
            }
            Target::Loaded(loaded) => {
                let LoadedModule { mut world, report } = *loaded;
                let summary = (
                    report.entities,
                    report.scripts.scripts_loaded,
                    report.scripts.queued_at_load,
                );
                // A module met for the first time is numbered above every item
                // handle of the run (ADR-0025 amendment 3).
                world.rebase_items_above(self.item_high_water());
                self.swap_in(world, &from, false);
                (false, Some(summary))
            }
        };
        self.drop_unkept_modules(&module);
        if reentered {
            let (at, facing) = self.resolve_arrival(&waypoint).unwrap_or_default();
            if let Some(player) = self.player() {
                self.place_arriving(player, at, facing);
            }
            self.queue_arrival_events();
            // The area's stealth pool is its own and was kept with it.
        }
        // The party arrives with the player (ADR-0027 decision 4).
        self.arrive_party();
        self.adopt_companion_conversations();

        // Asked again: the new world can hold the main character under another
        // handle than the old one did (ADR-0027 amendment 23). The leader
        // is the one at the arrival point (amendment 31).
        let (position, facing) = self
            .control
            .leader()
            .or_else(|| self.player())
            .and_then(|p| self.placement(p))
            .unwrap_or_default();
        let (area, entities) = self
            .module_view()
            .map_or((String::new(), 0), |v| (v.area.clone(), v.entities.len()));
        let stats = &mut self.transit.stats;
        stats.performed += 1;
        if fresh.is_some() {
            stats.first_entries += 1;
        } else if module == from {
            stats.in_place += 1;
        } else {
            stats.reentries += 1;
        }
        if waypoint.is_empty() {
            stats.arrived_at_entry += 1;
        } else {
            stats.arrived_at_waypoint += 1;
        }
        let (scripts_loaded, queued_at_load) = fresh.map_or((0, 0), |s| (s.1, s.2));
        stats.entered.push(Entered {
            tick: tick.0,
            source,
            from: from.clone(),
            module: module.clone(),
            area: area.clone(),
            reentered,
            entities,
            scripts_loaded,
            queued_at_load,
        });
        self.out.push(CoreEvent::ModuleChanged {
            tick,
            source,
            from,
            module,
            area,
            reentered,
            waypoint,
            arrival: position,
            facing,
        });
    }

    /// The kits that came from other modules are read again under this one (ADR-0027 amendment
    /// 12): a companion's conversation can name a script only this module holds, and a restore
    /// here finds it, so a straight run must too.
    fn rebuild_carried_kits(&mut self, resident: &BTreeSet<String>) {
        let carried: Vec<String> = self
            .party
            .kits
            .keys()
            .filter(|k| !resident.contains(*k))
            .cloned()
            .collect();
        let (Some(source), Some(module)) = (
            self.transit.source.clone(),
            self.module_view().map(|v| v.module.clone()),
        ) else {
            return;
        };
        if !carried.is_empty() && source.rebuild_kits(&module, self, &carried).is_err() {
            self.party.stats.kits_failed += 1;
        }
    }

    /// The conversations of this module that the companions' own scripts name (ADR-0027
    /// amendment 27). KotOR II's companions choose their conversation by the module they are in,
    /// and the load of a module looks only at the scripts its own objects name. The members and
    /// those who wait on the bench both count: a script puts the crew about the ship from there.
    fn adopt_companion_conversations(&mut self) {
        let (Some(source), Some(module), Some(state)) = (
            self.transit.source.clone(),
            self.module_view().map(|v| v.module.clone()),
            self.script.as_deref(),
        ) else {
            return;
        };
        let player = self.player();
        let scripts: BTreeSet<String> = self
            .control
            .party()
            .iter()
            .filter(|m| Some(**m) != player)
            .filter_map(|m| state.objects.get(m))
            .chain(self.party.benched.values().filter_map(|c| c.obj.as_ref()))
            .flat_map(|o| o.hooks.values().cloned())
            .collect();
        if !scripts.is_empty() && source.adopt_conversations(&module, self, &scripts).is_err() {
            self.party.stats.kits_failed += 1;
        }
    }

    /// Drops every `ActionStartConversation` at the front of a queue of this
    /// world, just restored from its kept state (ADR-0018 amendment 23). A
    /// start at the front is one waiting for a running conversation to end;
    /// the module change ended that conversation while the
    /// player, its target, left the module, so the start's moment has passed.
    /// Kept, it would fire on the next visit ahead of whatever that visit's
    /// arrival starts. A start further back in a queue is left alone.
    fn drop_waiting_conversation_starts(&mut self) {
        let Some(script) = self.script.as_deref_mut() else {
            return;
        };
        let mut dropped = 0_u64;
        for state in script.objects.values_mut() {
            if state.actions.front().is_some_and(|q| {
                matches!(q.action, crate::script::Action::StartConversation { .. })
            }) {
                state.actions.pop_front();
                dropped += 1;
            }
        }
        self.transit.stats.stale_starts_dropped += dropped;
    }

    /// Drops, once a change is made, the kept modules that may not be entered
    /// again: those `modulesave.2da` never keeps
    /// (a save made before the table was read may hold one) and those of the
    /// save group that entering `entered` drops.
    fn drop_unkept_modules(&mut self, entered: &str) {
        let Some(saves) = self.module_saves.clone() else {
            return;
        };
        let before = self.transit.kept.len();
        self.transit
            .kept
            .retain(|name, _| saves.kept(name) && !saves.entry_drops(entered, name));
        let dropped = before - self.transit.kept.len();
        self.transit.stats.kept_dropped += u64::try_from(dropped).unwrap_or(u64::MAX);
    }

    /// Makes `next` the world: the old world is carried from and, unless
    /// `modulesave.2da` says its module is never kept, kept under `from`.
    /// `returning`: `next` is a kept module entered again.
    fn swap_in(&mut self, next: World, from: &str, returning: bool) {
        let resident: BTreeSet<String> = next.party.kits.keys().cloned().collect();
        let mut old = std::mem::replace(self, next);
        old.cleanup_dialogue_staging();
        self.carry_from(&mut old, returning);
        self.rebuild_carried_kits(&resident);
        // One record for the whole game (ADR-0046): a kept world needs no copy,
        // the next carry overwrites it.
        // The same for the rest of the run's state (ADR-0023 amendment 11):
        // see `shed_run_state`. The handles the kept world holds are pinned
        // in the run's structure store by the next sweep (ADR-0012
        // amendment 24); a pin from an earlier stay is out of date.
        self.env.structs.unpin(from);
        self.arm_minigame();
        if self.module_saves.as_deref().is_some_and(|t| !t.kept(from)) {
            // Never kept: the module and its pending work end here.
            self.transit.stats.not_kept += 1;
            return;
        }
        old.shed_run_state();
        self.transit.kept.insert(from.to_owned(), Arc::new(old));
    }
}
impl World {
    /// Empties, in a world about to be kept, the run's state that
    /// `carry_from` copied into the next world, and the module's own
    /// debug trace (ADR-0023 amendment 11). A kept world's copy of the run's
    /// state is overwritten by `carry_from` when the party returns, before
    /// anything reads it, so keeping it only made saves larger: the script
    /// environment (structure store and streams, ADR-0012 amendment 24), the
    /// combat dice and attack-variant streams, the script globals, journal,
    /// custom tokens, dialogue reply records, log and counters, the item,
    /// control, interaction and commerce counters, the level-up state, the
    /// galaxy and pazaak state and the faction adjustments. The perception
    /// trace is tooling output of the module itself; its counters stay.
    ///
    /// Not touched, because a return reads them: the tick (the time-away
    /// shift), the party table and kits, and the player's AI, script object
    /// and sheet entries.
    pub(crate) fn shed_run_state(&mut self) {
        self.env = crate::script::ScriptEnv::new(0);
        self.combat.dice = crate::combat::dice::CombatDice::new(0);
        self.combat.variants = crate::combat::dice::VariantStream::new(0);
        if let Some(s) = self.script.as_deref_mut() {
            s.globals = Default::default();
            s.journal = Default::default();
            s.dialogue.custom_tokens = Default::default();
            s.dialogue.reply_records = Default::default();
            s.log = Default::default();
            s.stats = Default::default();
            s.dialogue_stats = Default::default();
        }
        self.items.stats = Default::default();
        self.debug = Default::default();
        self.control_stats = Default::default();
        self.interact_stats = Default::default();
        self.commerce.stats = Default::default();
        self.levelup = Default::default();
        self.galaxy = Default::default();
        self.pazaak = Default::default();
        self.faction.adjustments = Default::default();
        self.perception.stats.trace = Default::default();
    }
}

fn old_player_sheet(old: &World) -> Option<crate::creature::CreatureSheet> {
    old.player().and_then(|p| old.sheet(p)).cloned()
}

/// The `StartNewModule` call sites of a program whose module argument is a
/// string constant: `(module, waypoint)` (lowercase; the waypoint is empty
/// when the call leaves it out or computes it). `routine` is the id of
/// `StartNewModule` in the registry. A call whose module is computed is
/// counted in the second value.
#[must_use]
pub fn start_module_sites(program: &Program, routine: u16) -> (Vec<(String, String)>, usize) {
    use cotoroid_formats::ncs::{Opcode, Operands};
    let ins = program.instructions();
    let constant = |i: Option<usize>| -> Option<String> {
        let x = ins.get(i?)?;
        match (&x.opcode, &x.operands) {
            (Opcode::ConstS, Operands::Str(s)) => {
                Some(String::from_utf8_lossy(s).trim().to_ascii_lowercase())
            }
            _ => None,
        }
    };
    let mut found = Vec::new();
    let mut computed = 0;
    for (i, x) in ins.iter().enumerate() {
        let Operands::Action {
            routine: r,
            arg_count,
        } = &x.operands
        else {
            continue;
        };
        if x.opcode != Opcode::Action || *r != routine {
            continue;
        }
        // Arguments are pushed last first: the module is the instruction
        // before the call; the waypoint (the second argument) the one
        // before that, when the call gives one.
        let module = constant(i.checked_sub(1));
        let waypoint = if *arg_count >= 2 {
            constant(i.checked_sub(2))
        } else {
            None
        };
        match module {
            Some(m) => found.push((m, waypoint.unwrap_or_default())),
            None => computed += 1,
        }
    }
    (found, computed)
}

/// Whether a program calls the routine `routine` anywhere (the minigame
/// stand-in asks it of `StartNewModule`: a continuation of such a program may
/// change the module).
#[must_use]
pub fn program_calls(program: &Program, routine: u16) -> bool {
    use cotoroid_formats::ncs::{Opcode, Operands};
    program.instructions().iter().any(|x| {
        x.opcode == Opcode::Action
            && matches!(&x.operands, Operands::Action { routine: r, .. } if *r == routine)
    })
}

/// A transition a tool forces at a tick, as a script's `StartNewModule`
/// would request it (test-only: `module run --force-transition`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForcedTransition {
    /// The tick whose step receives the request (it is performed at the end
    /// of that step).
    pub tick: u64,
    /// The module to enter.
    pub module: String,
    /// The waypoint tag (empty: the entry point).
    pub waypoint: String,
}

/// [`crate::run_scheduled_keep`] that also forces `forced` transitions: each
/// is requested just before its tick's step. For tools that need a
/// transition real content does not offer a way to; the request is the one
/// `StartNewModule` makes, so everything after it is the real path.
///
/// # Errors
///
/// [`crate::CoreError::Serialize`] if hashing fails.
pub fn run_scheduled_forced(
    mut world: World,
    script: &[crate::ScheduledCommand],
    forced: &[ForcedTransition],
    ticks: u64,
) -> Result<(crate::RunReport, World), crate::CoreError> {
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    for tick in 1..=ticks {
        for f in forced.iter().filter(|f| f.tick == tick) {
            world.force_transition(&f.module, &f.waypoint);
        }
        let commands: Vec<crate::Command> = script
            .iter()
            .filter(|c| c.tick == tick)
            .map(crate::ScheduledCommand::envelope)
            .collect();
        let (step_events, step_snapshot) = world.step(&commands);
        events.extend(step_events);
        snapshot = step_snapshot;
    }
    let hash = crate::determinism_hash(&events, &snapshot)?;
    Ok((
        crate::RunReport {
            events,
            snapshot,
            hash,
        },
        world,
    ))
}

/// The [`DeferredContent`] a deferring restore leaves in place until its
/// caller hands the world its own (`world_save::restore_world_deferring`):
/// nothing builds the kept modules, so entering one is refused, and a save
/// refuses while it is set.
#[derive(Debug)]
pub(crate) struct NotBuilt(pub(crate) std::collections::BTreeSet<String>);

impl DeferredContent for NotBuilt {
    fn pending(&self, module: &str) -> bool {
        self.0.contains(module)
    }

    fn attached(&self, module: &str, _kept: &Arc<World>) -> Result<Arc<World>, String> {
        Err(format!("kept module `{module}` has no content yet"))
    }
}

/// Makes `to[p]` what `from[o]` is, nothing included.
fn copy_or_clear<V: Clone>(
    from: &BTreeMap<EntityId, V>,
    o: EntityId,
    to: &mut BTreeMap<EntityId, V>,
    p: EntityId,
) {
    match from.get(&o) {
        Some(v) => {
            to.insert(p, v.clone());
        }
        None => {
            to.remove(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::Value;

    fn at(x: i64, y: i64) -> Position {
        Position::new(x, y, 0)
    }

    #[test]
    fn a_doorway_is_crossed_through_its_width_by_a_step_not_a_jump() {
        // A door at the origin facing +Y (facing 0): its width runs along X
        // (the model's X axis), its plane is y = 0.
        let door = at(0, 0);
        let f = Facing(0);
        assert!(crosses_doorway(door, f, at(0, -100), at(0, 100)));
        assert!(crosses_doorway(door, f, at(2_000, 100), at(2_000, -100)));
        assert!(
            !crosses_doorway(door, f, at(2_600, -100), at(2_600, 100)),
            "beside the doorway"
        );
        assert!(
            !crosses_doorway(door, f, at(0, 100), at(0, 300)),
            "same side"
        );
        assert!(
            !crosses_doorway(door, f, at(0, -800), at(0, 800)),
            "a jump of 1.6 m"
        );
        assert!(
            !crosses_doorway(door, f, at(0, -100), Position::new(0, 100, 2_500)),
            "a floor above"
        );
        // Turned a quarter turn (facing +X... the synthetic door's bearing
        // pi/2): the width runs along Y, the plane is x = 0.
        let q = Facing(Facing::QUARTER_TURN);
        assert!(crosses_doorway(door, q, at(-100, 1_500), at(100, 1_500)));
        assert!(!crosses_doorway(door, q, at(-100, 3_000), at(100, 3_000)));
        assert!(!crosses_doorway(door, q, at(0, -100), at(0, 100)));
    }

    fn st(fields: Vec<(&str, Value)>) -> Struct {
        let mut s = Struct::new(0);
        for (l, v) in fields {
            s.push(l, v);
        }
        s
    }

    #[test]
    fn links_come_from_the_instance_then_the_template() {
        let instance = st(vec![
            (
                "LinkedToModule",
                Value::ResRef(cotoroid_formats::gff::ResRef::new("Mod_B")),
            ),
            ("LinkedTo", Value::ExoString("WP_In".into())),
            ("LinkedToFlags", Value::Byte(2)),
        ]);
        let link = read_link(EntityKind::Door, None, &instance).expect("link");
        assert_eq!(link.module.as_deref(), Some("mod_b"));
        assert_eq!(link.target.as_deref(), Some("wp_in"));
        assert_eq!(link.flags, 2);

        let template = st(vec![("LinkedTo", Value::ExoString("wp_t".into()))]);
        let bare = st(vec![]);
        let link = read_link(EntityKind::Trigger, Some(&template), &bare).expect("template");
        assert_eq!(link.module, None);
        assert_eq!(link.target.as_deref(), Some("wp_t"));
        assert_eq!(read_link(EntityKind::Door, None, &bare), None);
        assert_eq!(read_link(EntityKind::Creature, None, &instance), None);
        assert_eq!(read_link(EntityKind::Placeable, None, &instance), None);
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(source_name(TransitionSource::Door), "door");
        assert_eq!(source_name(TransitionSource::Trigger), "trigger");
        assert_eq!(source_name(TransitionSource::Script), "script");
        for r in [
            TransitionRefusal::NoModuleSource,
            TransitionRefusal::InvalidName,
            TransitionRefusal::ModuleNotFound,
            TransitionRefusal::WaypointNotFound,
            TransitionRefusal::LoadFailed,
        ] {
            assert_ne!(refusal_name(r), "other");
        }
    }
}
