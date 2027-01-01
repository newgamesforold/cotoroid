// SPDX-License-Identifier: GPL-3.0-or-later

//! Objects made at run time (ADR-0012 amendment 5, `specs/scheduler.md`
//! section 15): `CreateObject`, and the plot table `GivePlotXP` reads.
//!
//! A created creature or placeable goes through the same steps as one the
//! area's GIT places, in the same order (`module.rs`): the entity, its
//! interaction data, its sheet, perception, talents and name, its items, its
//! script state (tag, flags, locals, conversation, hooks), its animation
//! timing, and its place in the order of entities. The data it needs is read
//! once, at module load, into a [`SpawnCatalog`] of [`Prepared`] templates
//! (the templates a loaded program names as constants, found by
//! `script/spawn_scan.rs`); nothing is read from the resource stack at run
//! time, so a run cannot depend on what was read before.
//!
//! # Ids and order
//!
//! Handles are never reused (generation 0): a created entity takes the next
//! index, after the module's own. Creation happens inside scripts, which run
//! in the fixed order of the tick, so the index a created object gets is a
//! function of the content, the seed and the commands. The `OnSpawn` hook is
//! queued due now (it runs in the same script phase, after the script that
//! created the object returns) and the first heartbeat falls due one period
//! after the creation.
//!
//! # Saved state
//!
//! [`CreatedRecord`]s (serde) say which entities were made at run time and
//! from what; [`World::restore_created`] makes them again at their handles on
//! a freshly loaded module. Their dynamic state (hit points, position,
//! effects, items) is the generic entity state a save carries.
//!
//! Nothing here names a module, tag or resref of the game.

use std::collections::BTreeMap;

use crate::combat::streams::created_identity;
use std::sync::Arc;

use cotoroid_formats::gff::Struct;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, EntityDescriptor, EntityId, EntityKind, Facing, Position};
use serde::{Deserialize, Serialize};

use crate::ai::{CreatureName, KnownTalents};
use crate::creature::CreatureSheet;
use crate::interact::Interactable;
use crate::items::ItemLoader;
use crate::items::load::UtiSource;
use crate::script::animation::ModelAnimations;
use crate::script::{EventData, Job, ObjState};
use crate::transition::Link;
use crate::world::{PLAYER_SPEED_MM_PER_TICK, World, from_mm3, to_mm3};
use cotoroid_protocol::{ScriptHook, ScriptObject};

/// The most objects one world creates at run time (a script that creates
/// without end is refused beyond this, counted).
pub const MAX_CREATED: usize = 2048;

/// A template ready to become an entity: everything a GIT placement
/// resolves from content, resolved at module load (see the module docs).
#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    pub(crate) kind: EntityKind,
    /// The template resref (lowercase).
    pub(crate) resref: String,
    pub(crate) tag: String,
    pub(crate) template: Struct,
    pub(crate) model: Option<String>,
    pub(crate) head: Option<String>,
    pub(crate) interactable: Option<Interactable>,
    pub(crate) link: Option<Link>,
    pub(crate) sheet: Option<CreatureSheet>,
    /// Sight and hearing ranges (mm) of a creature.
    pub(crate) perception: Option<(i64, i64)>,
    /// Gait speeds from `creaturespeed.2da` (not part of the content digest:
    /// a created creature stores its speeds in its entity).
    pub(crate) gait: Option<crate::gait::GaitSpeeds>,
    pub(crate) talents: Option<KnownTalents>,
    pub(crate) name: Option<CreatureName>,
    pub(crate) animations: Option<Arc<ModelAnimations>>,
}

/// The templates a world can create from, by kind and lowercase resref
/// (static after the load, shared between clones of a world).
#[derive(Debug, Clone, Default)]
pub struct SpawnCatalog {
    pub(crate) entries: BTreeMap<(EntityKind, String), Prepared>,
}

impl SpawnCatalog {
    /// Number of templates.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No templates.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The templates, as `(kind, resref)`, in order.
    pub fn templates(&self) -> impl Iterator<Item = (EntityKind, &str)> {
        self.entries.keys().map(|(k, n)| (*k, n.as_str()))
    }
}

/// `plot.2da`: experience by plot name (`GivePlotXP`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlotTable {
    /// `(lowercase label, xp)` in row order.
    rows: Vec<(String, i64)>,
    /// The experience of every raw row of the file, by row index (`None`
    /// for a row with no number): a dialogue node's `PlotIndex` addresses
    /// the file's rows, not the labelled ones.
    by_row: Vec<Option<i64>>,
}

impl PlotTable {
    /// Reads the table: the `label` column names the plot, the `xp` column
    /// holds its experience (the columns of the owner's table). A row with
    /// no label or no number is skipped.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let mut rows = Vec::new();
        let mut by_row = Vec::new();
        for row in 0..table.row_count() {
            let label = table
                .cell_by_name(row, "label")
                .map(|l| l.trim().to_ascii_lowercase())
                .filter(|l| !l.is_empty() && l != "****");
            let xp = table
                .cell_by_name(row, "xp")
                .and_then(|x| x.trim().parse::<i64>().ok());
            by_row.push(xp);
            if let (Some(label), Some(xp)) = (label, xp) {
                rows.push((label, xp));
            }
        }
        Self { rows, by_row }
    }

    /// A table from rows (tests).
    #[must_use]
    pub fn from_rows(rows: Vec<(String, i64)>) -> Self {
        let by_row = rows.iter().map(|(_, x)| Some(*x)).collect();
        Self { rows, by_row }
    }

    /// The experience of the first row labelled `name` (case ignored).
    #[must_use]
    pub fn xp(&self, name: &str) -> Option<i64> {
        let key = name.trim().to_ascii_lowercase();
        self.rows.iter().find(|(l, _)| *l == key).map(|(_, x)| *x)
    }

    /// The experience of row `index` of the file (a dialogue node's
    /// `PlotIndex`); `None` for a negative or unknown index or a row with
    /// no number.
    #[must_use]
    pub fn xp_at(&self, index: i32) -> Option<i64> {
        let i = usize::try_from(index).ok()?;
        self.by_row.get(i).copied().flatten()
    }

    /// The award of a plot row: floor(`xp` x `percent` /
    /// 100), nothing below zero, as many points as an `i32` holds. The one
    /// rule of `GivePlotXP` and of a dialogue node's plot award.
    #[must_use]
    pub fn award(xp: i64, percent: i64) -> i32 {
        Self::award_ratio(xp, percent, 100)
    }

    /// [`Self::award`] for a share given as `numerator / denominator` of the
    /// row (a dialogue node's fraction in millionths): floor(`xp` x
    /// `numerator` / `denominator`).
    #[must_use]
    pub fn award_ratio(xp: i64, numerator: i64, denominator: i64) -> i32 {
        let points = xp.saturating_mul(numerator).div_euclid(denominator.max(1));
        i32::try_from(points.clamp(0, i64::from(i32::MAX))).unwrap_or(0)
    }

    /// The rows, `(lowercase label, xp)` in order.
    #[must_use]
    pub fn rows(&self) -> &[(String, i64)] {
        &self.rows
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// No rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// An object made at run time, as a save records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedRecord {
    /// The entity handle (never reused).
    pub id: EntityId,
    /// What it is.
    pub kind: EntityKind,
    /// The template resref (lowercase), or the tag of a waypoint.
    pub template: String,
    /// Where it was made.
    pub position: Position,
    /// How it faced.
    pub facing: Facing,
    /// The tick it was made.
    pub tick: u64,
}

/// Why a `CreateObject` made nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum CreateRefusal {
    /// The world has no scripts or no module.
    NoModule,
    /// The object type is not one `CreateObject` makes here.
    UnsupportedType,
    /// The location argument is not a valid location.
    InvalidLocation,
    /// A store: not built.
    Store,
    /// The template is not in the catalog (no program names it as a
    /// constant, or the stack lacks it).
    NotInCatalog,
    /// The world already created [`MAX_CREATED`] objects.
    LimitReached,
}

impl CreateRefusal {
    /// A short stable name for counters.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoModule => "no_module",
            Self::UnsupportedType => "unsupported_type",
            Self::InvalidLocation => "invalid_location",
            Self::Store => "store",
            Self::NotInCatalog => "not_in_catalog",
            Self::LimitReached => "limit_reached",
        }
    }
}

/// Counters of the object routines (tooling; not part of the determinism
/// hash; saved with the world, ADR-0031).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectsStats {
    /// `CreateObject` calls.
    pub create_calls: u64,
    /// Objects made, by kind name.
    pub created: BTreeMap<String, u64>,
    /// Objects made, by template (lowercase resref; a waypoint is `tag`).
    pub created_by_template: BTreeMap<String, u64>,
    /// Calls that made nothing, by reason; a template not in the catalog is
    /// `not_in_catalog:<name>`.
    pub refused: BTreeMap<String, u64>,
    /// Calls with `bUseAppearAnimation` set (the appear animation is not
    /// modelled).
    pub appear_animation_ignored: u64,
    /// Created placeables that block nothing (their walkmesh is not added
    /// to the blocking index at run time).
    pub placeables_unblocked: u64,
    /// Item entries of created creatures that the static data lacked.
    pub item_entries_missing: u64,
    /// Items placed into created creatures.
    pub items_loaded: u64,
    /// `ApplyEffectAtLocation` calls.
    pub effect_at_location_calls: u64,
    /// Visual effects reported by `ApplyEffectAtLocation`.
    pub visual_effects: u64,
    /// Effects of `ApplyEffectAtLocation` that are not visual, by
    /// constructor name: nothing is applied.
    pub effect_at_location_other: BTreeMap<String, u64>,
    /// `ApplyEffectAtLocation` calls with an effect that is not valid.
    pub effect_at_location_invalid: u64,
    /// `GivePlotXP` calls.
    pub plot_calls: u64,
    /// Plot experience given: the sum over the party of what each member
    /// received.
    pub plot_xp_given: i64,
    /// `GivePlotXP` calls naming a plot the table does not have, by name.
    pub plot_unknown: BTreeMap<String, u64>,
    /// `RevealMap` calls.
    pub reveal_map_calls: u64,
    /// `GetSubScreenID` calls (always the default).
    pub sub_screen_reads: u64,
    /// `SetIsDestroyable` calls kept on a creature, and ignored (the caller
    /// is not a creature).
    pub destroyable_set: u64,
    /// See `destroyable_set`.
    pub destroyable_ignored: u64,
    /// `GetAttemptedMovementTarget` calls.
    pub attempted_movement_reads: u64,
    /// `GetFirstObjectInShape` calls and objects they found.
    pub shape_first_calls: u64,
    /// `GetNextObjectInShape` calls.
    pub shape_next_calls: u64,
    /// `GetNextObjectInShape` calls without a running iteration.
    pub shape_next_without_first: u64,
    /// Shape queries with a shape number the registry does not know.
    pub shape_unknown: u64,
    /// Objects in the shapes' result lists, summed.
    pub shape_objects: u64,
    /// Cylinders and cones whose zero `vOrigin` became the caller's position.
    pub shape_origin_from_caller: u64,
    /// `GetFirstInPersistentObject` calls and the `Next` calls.
    pub resident_first_calls: u64,
    /// See `resident_first_calls`.
    pub resident_next_calls: u64,
    /// `GetNextInPersistentObject` calls without a running iteration.
    pub resident_next_without_first: u64,
    /// Persistent-object queries whose object is not a trigger or an
    /// encounter.
    pub resident_not_a_zone: u64,
    /// Forced moves queued.
    pub forced_queued: u64,
    /// Forced moves that planned a path.
    pub forced_started: u64,
    /// Forced moves whose plan failed (the move waits for its timeout).
    pub forced_unplannable: u64,
    /// Forced moves that ran out of time and placed the subject.
    pub forced_timeouts: u64,
    /// `ActionMoveAwayFromObject` calls queued.
    pub move_away_queued: u64,
    /// Of those, ended at once: the subject was far enough away, or no
    /// point on the walkmesh lay further away.
    pub move_away_nothing: u64,
    /// (Not saved) Creatures `CreateObject` placed off the
    /// requested point because it was taken.
    #[serde(skip)]
    pub created_moved_off: u64,
    /// (Not saved) Creatures `CreateObject` placed on the
    /// requested point because nothing within the search was free.
    #[serde(skip)]
    pub created_no_free_point: u64,
    /// (Not saved) Jumps that landed off the requested point
    /// because it was taken.
    #[serde(skip)]
    pub jumps_moved_off: u64,
    /// (Not saved) Jumps that failed: nothing free within the
    /// search, so the creature stayed.
    #[serde(skip)]
    pub jumps_failed: u64,
    /// (Not saved) `ActionRandomWalk` calls.
    #[serde(skip)]
    pub random_walk_queued: u64,
    /// Of those, ignored because the last queued action was one already.
    #[serde(skip)]
    pub random_walk_redundant: u64,
    /// Legs started (a path planned to a drawn point).
    #[serde(skip)]
    pub random_walk_legs_started: u64,
    /// Legs that ended, and of those the ones that arrived.
    #[serde(skip)]
    pub random_walk_legs_ended: u64,
    /// See `random_walk_legs_ended`.
    #[serde(skip)]
    pub random_walk_legs_arrived: u64,
    /// Legs for which no candidate point was reachable.
    #[serde(skip)]
    pub random_walk_legs_unplannable: u64,
    /// Walks ended because another action was queued or the creature died.
    #[serde(skip)]
    pub random_walk_yielded: u64,
    /// Steps a walk held for a conversation.
    #[serde(skip)]
    pub random_walk_held: u64,
    /// Walks ended by another action, by the kind of the action behind it.
    #[serde(skip)]
    pub random_walk_behind: BTreeMap<String, u64>,
    /// `GetStringByStrRef` calls. The counters below are not saved, so older
    /// saves still restore.
    #[serde(skip)]
    pub strref_calls: u64,
    /// `GetStringByStrRef` calls that found no text.
    #[serde(skip)]
    pub strref_missing: u64,
    /// `AwardStealthXP` calls.
    #[serde(skip)]
    pub stealth_calls: u64,
    /// Stealth experience given: the sum over the targets.
    #[serde(skip)]
    pub stealth_xp_given: i64,
    /// `AwardStealthXP` calls on a creature that gave nothing (the area had
    /// 0).
    #[serde(skip)]
    pub stealth_zero: u64,
    /// `AwardStealthXP` calls whose target is not a creature.
    #[serde(skip)]
    pub stealth_not_creature: u64,
    /// `GetLoadFromSaveGame` calls.
    #[serde(skip)]
    pub load_from_save_reads: u64,
    /// `GetLoadFromSaveGame` calls answered TRUE.
    #[serde(skip)]
    pub load_from_save_true: u64,
    /// (Not saved) `GetFirstObjectInArea` calls.
    #[serde(skip)]
    pub area_first_calls: u64,
    /// `GetNextObjectInArea` calls.
    #[serde(skip)]
    pub area_next_calls: u64,
    /// `GetNextObjectInArea` calls without a running iteration.
    #[serde(skip)]
    pub area_next_without_first: u64,
    /// Objects in the area queries' result lists, summed.
    #[serde(skip)]
    pub area_objects: u64,
    /// Area queries naming an object that is neither an area nor a live
    /// entity (answered `OBJECT_INVALID`).
    #[serde(skip)]
    pub area_unknown: u64,
    /// (Not saved) The remaining routines (`script/remaining_routines.rs`),
    /// counted by `routine` or `routine:outcome`.
    #[serde(skip)]
    pub remaining: BTreeMap<String, u64>,
}

impl ObjectsStats {
    pub(crate) fn refuse(&mut self, reason: CreateRefusal, template: &str) {
        let key = if reason == CreateRefusal::NotInCatalog {
            format!("not_in_catalog:{template}")
        } else {
            reason.name().to_owned()
        };
        *self.refused.entry(key).or_insert(0) += 1;
    }
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(v: &bool) -> bool {
    !*v
}

/// The state of the object routines (a field of the world).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ObjectsState {
    /// The objects made at run time, in creation order (saved).
    pub(crate) created: Vec<CreatedRecord>,
    /// How many of each template this world has made, for their dice-stream
    /// identities (ADR-0051 decision 3). Saved.
    #[serde(default)]
    pub(crate) created_ordinals: BTreeMap<u64, u64>,
    /// The bodies whose removal has begun and whose bag is yet to appear
    /// (not saved: a load starts the removal again).
    #[serde(skip)]
    pub(crate) bag_pending: std::collections::BTreeSet<EntityId>,
    /// The templates a world can create from (static; rebuilt by the load).
    #[serde(skip)]
    pub(crate) catalog: Arc<SpawnCatalog>,
    /// The tags of the waypoint templates the scripts name, by lowercase
    /// template name (static; rebuilt by the load; ADR-0012 amendment 37).
    #[serde(skip)]
    pub(crate) waypoint_tags: Arc<BTreeMap<String, String>>,
    /// Descriptors of the created entities, for frontends (derived from
    /// `created` and the catalog).
    #[serde(skip)]
    pub(crate) descriptors: Vec<EntityDescriptor>,
    /// `plot.2da` (static).
    #[serde(skip)]
    pub(crate) plot: Arc<PlotTable>,
    /// The stealth experience the area has available
    /// (`SetCurrentStealthXP`, `AwardStealthXP`). Saved, but left out of the
    /// payload while 0, so saves written before it was added still restore.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub(crate) stealth_xp: i32,
    /// The world was started from a save and its module-load
    /// tick has not ended: `GetLoadFromSaveGame` is TRUE. Set by the save
    /// start, cleared at the end of the first step; never saved.
    #[serde(skip)]
    pub(crate) load_from_save: bool,
    /// `PauseGame` was called with TRUE and not yet
    /// with FALSE. Saved, left out of the payload while clear. Nothing in the
    /// core reads it: the simulation has no pause (the frontend decides).
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) paused: bool,
    /// `SetButtonMashCheck` (`GetButtonMashCheck`). Saved,
    /// left out of the payload while 0.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub(crate) button_mash: i32,
    /// The containers of floor items (`CreateItemOnFloor`,
    /// ADR-0025 amendment 5), by entity. Saved, and left out of the payload
    /// while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) floor_items: BTreeMap<EntityId, crate::items::floor::FloorItem>,
    /// The body-bag rows of the content (static; rebuilt by
    /// the load).
    #[serde(skip)]
    pub(crate) body_bags: Arc<crate::corpse::BodyBagTable>,
    /// (ADR-0025 amendment 27) `appearance.2da` `equipslotslocked` by row: the
    /// slots (bit n is slot n) the player can neither fill nor empty. Static;
    /// rebuilt by the load and the restore.
    #[serde(skip)]
    pub(crate) locked_slots: Arc<BTreeMap<i64, u32>>,
    /// (ADR-0015 amendment 15) The immobile appearances (static; rebuilt by
    /// the load and the restore).
    #[serde(skip)]
    pub(crate) immobile: Arc<std::collections::BTreeSet<i64>>,
    /// What the body fade did (tooling; saved, left out while
    /// untouched).
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) corpses: crate::corpse::CorpseStats,
    /// (ADR-0053) What the encounters have done, by encounter. Saved; empty
    /// in a world where none has spawned, so older saves restore to the same
    /// bytes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) encounters: BTreeMap<EntityId, crate::encounter::EncounterRuntime>,
    /// (ADR-0053) Encounter counters. Saved, left out while untouched.
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) encounter_stats: crate::encounter::EncounterStats,
    /// (ADR-0053) The encounters' content (static; rebuilt by the load).
    #[serde(skip)]
    pub(crate) encounter_static: Arc<crate::encounter::EncounterStatic>,
    /// Counters (tooling).
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: ObjectsStats,
    /// Scripts a tool asked to run at a tick (test-only; not saved).
    #[serde(skip)]
    pub(crate) forced: Vec<(u64, String, ScriptObject)>,
    /// Credits a tool asked to give at a tick (test-only; not saved).
    #[serde(skip)]
    pub(crate) forced_credits: Vec<(u64, u32)>,
}

/// A source that reads nothing: the item templates of a created object are
/// in the world's static data already.
struct NoResources;

impl UtiSource<()> for NoResources {
    fn read_uti(&mut self, _name: &str) -> Result<Option<Vec<u8>>, ()> {
        Ok(None)
    }

    fn uti_exists(&mut self, _name: &str) -> bool {
        false
    }

    fn uti_numbered(&mut self, _prefix: &str) -> Vec<String> {
        Vec::new()
    }
}

impl World {
    /// Installs the body-bag rows (module loading).
    pub(crate) fn set_body_bags(&mut self, table: crate::corpse::BodyBagTable) {
        self.objects.body_bags = Arc::new(table);
    }

    /// Installs the locked equipment slots of the appearances (ADR-0025
    /// amendment 27): `appearance.2da` row to slot mask.
    pub fn set_locked_slots(&mut self, rows: BTreeMap<i64, u32>) {
        self.objects.locked_slots = Arc::new(rows);
    }

    /// Installs the immobile appearances (module loading and restore).
    pub(crate) fn set_immobile_appearances(&mut self, rows: std::collections::BTreeSet<i64>) {
        self.objects.immobile = Arc::new(rows);
    }

    /// Whether the creature never moves: its appearance's `moverate` row has
    /// both rates zero (ADR-0015 amendment 15).
    #[must_use]
    pub fn is_immobile(&self, id: EntityId) -> bool {
        self.entities
            .get(&id)
            .and_then(|e| e.sheet.as_ref())
            .is_some_and(|s| self.objects.immobile.contains(&i64::from(s.appearance)))
    }

    /// What the body fade did (tooling).
    #[must_use]
    pub fn corpse_stats(&self) -> &crate::corpse::CorpseStats {
        &self.objects.corpses
    }

    /// Adds tags of waypoint templates; one already known stays.
    pub(crate) fn add_waypoint_tags(&mut self, tags: BTreeMap<String, String>) {
        let known = Arc::make_mut(&mut self.objects.waypoint_tags);
        for (name, tag) in tags {
            known.entry(name).or_insert(tag);
        }
    }

    /// Installs the catalog and the plot table (module loading).
    pub(crate) fn set_object_data(&mut self, catalog: SpawnCatalog, plot: PlotTable) {
        self.objects.catalog = Arc::new(catalog);
        self.objects.plot = Arc::new(plot);
    }

    /// **Test-only.** Loads the compiled script `bytes` as `name`, for a tool that sets up a scene. Returns whether it is one,
    /// and there is none of that name yet.
    #[doc(hidden)]
    pub fn test_add_script(&mut self, name: &str, bytes: &[u8]) -> bool {
        let Ok(program) = cotoroid_ncs::vm::Program::from_bytes(name, bytes) else {
            return false;
        };
        self.script.as_deref_mut().is_some_and(|script| {
            Arc::make_mut(&mut script.engine).add_program(name, Arc::new(program))
        })
    }

    /// **Test-only.** Runs the loaded script `name` with `target` as
    /// `OBJECT_SELF` at the start of tick `tick` (before the tick's commands),
    /// as if a hook had fired it. For runs of content scripts the chain of
    /// events would reach later. Returns whether the script is loaded. A tick
    /// the world has already stepped past queues nothing, so a run resumed
    /// from a Cotoroid save can install the same words as the run that saved
    /// (ADR-0031; the queue itself is caller input and not saved).
    #[doc(hidden)]
    /// Like [`World::force_script`] but queues the word even when the program
    /// is not loaded yet (a script of a module the run reaches later); the
    /// phase skips a word whose program is still missing when it is due.
    /// Test-only (`--run-script` of a script named by `--load-script`).
    #[doc(hidden)]
    pub fn force_script_later(&mut self, tick: u64, name: &str, target: ScriptObject) {
        let key = name.trim().to_ascii_lowercase();
        if self.tick.0 == 0 || tick > self.tick.0 {
            self.objects.forced.push((tick, key, target));
        }
    }

    pub fn force_script(&mut self, tick: u64, name: &str, target: ScriptObject) -> bool {
        let key = name.trim().to_ascii_lowercase();
        let loaded = self
            .script
            .as_deref()
            .is_some_and(|s| s.engine.program(&key).is_some());
        if loaded && (self.tick.0 == 0 || tick > self.tick.0) {
            self.objects.forced.push((tick, key, target));
        }
        loaded
    }

    /// **Test-only.** Adds `amount` credits to the party's at the start of
    /// tick `tick`, as a script's `GiveGoldToCreature` would (for runs whose
    /// scripted player has not earned the money the content asks for).
    #[doc(hidden)]
    pub fn force_credits(&mut self, tick: u64, amount: u32) {
        if self.tick.0 == 0 || tick > self.tick.0 {
            self.objects.forced_credits.push((tick, amount));
        }
    }

    /// Runs the scripts a tool forced for this tick.
    pub(crate) fn forced_script_phase(&mut self) {
        if !self.objects.forced_credits.is_empty() {
            let now = self.tick.0;
            let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.objects.forced_credits)
                .into_iter()
                .partition(|(t, _)| *t <= now);
            self.objects.forced_credits = later;
            for (_, amount) in due {
                let credits = self.credits().saturating_add(amount);
                self.set_credits(credits);
            }
        }
        if self.objects.forced.is_empty() {
            return;
        }
        let now = self.tick.0;
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.objects.forced)
            .into_iter()
            .partition(|(t, _, _)| *t <= now);
        self.objects.forced = later;
        for (_, name, target) in due {
            let Some(program) = self
                .script
                .as_deref()
                .and_then(|s| s.engine.program(&name).cloned())
            else {
                continue;
            };
            if self.object_exists(target) {
                let _ = self.run_program(
                    &program,
                    None,
                    target,
                    cotoroid_protocol::ScriptSource::Assign,
                    EventData::default(),
                );
            }
        }
    }

    /// The loaded programs that call `routine`, with the number of call
    /// sites in each, by script name (a tool's question: which scripts of the
    /// loaded set reach a routine). Empty when scripts are off or the
    /// routine is unknown.
    #[must_use]
    pub fn call_sites(&self, routine: &str) -> Vec<(String, usize)> {
        use cotoroid_formats::ncs::{Opcode, Operands};
        let Some(state) = self.script.as_deref() else {
            return Vec::new();
        };
        let Some(id) = state
            .engine
            .registry()
            .routine_by_name(routine)
            .map(|r| r.id)
        else {
            return Vec::new();
        };
        state
            .engine
            .programs()
            .iter()
            .filter_map(|(name, program)| {
                let n = program
                    .instructions()
                    .iter()
                    .filter(|x| {
                        x.opcode == Opcode::Action
                            && matches!(&x.operands, Operands::Action { routine: r, .. } if *r == id)
                    })
                    .count();
                (n > 0).then(|| (name.clone(), n))
            })
            .collect()
    }

    /// The templates this world can create objects from.
    #[must_use]
    pub fn spawn_catalog(&self) -> &SpawnCatalog {
        &self.objects.catalog
    }

    /// The plot table of the profile (`plot.2da`).
    #[must_use]
    pub fn plot_table(&self) -> &PlotTable {
        &self.objects.plot
    }

    /// Counters of the object routines.
    #[must_use]
    pub fn objects_stats(&self) -> &ObjectsStats {
        &self.objects.stats
    }

    /// The objects made at run time, in creation order.
    #[must_use]
    pub fn created_objects(&self) -> &[CreatedRecord] {
        &self.objects.created
    }

    /// The static descriptors of the objects made at run time, in creation
    /// order (what [`CoreEvent::ObjectCreated`] carried).
    #[must_use]
    pub fn created_descriptors(&self) -> &[EntityDescriptor] {
        &self.objects.descriptors
    }

    /// Builds the descriptors of the objects made at run time again from the
    /// records and the catalog (a restore from a Cotoroid save: they are
    /// derived, not saved, ADR-0031).
    pub(crate) fn rebuild_created_descriptors(&mut self) {
        let descriptors = self
            .objects
            .created
            .iter()
            .map(|r| {
                let wanted = (r.kind, r.template.clone());
                let prepared = self
                    .objects
                    .catalog
                    .entries
                    .get(&wanted)
                    .or_else(|| self.objects.encounter_static.catalog.entries.get(&wanted));
                if let Some(model) = self.mine_model(r.id) {
                    return EntityDescriptor {
                        id: r.id,
                        kind: r.kind,
                        tag: None,
                        template: None,
                        model,
                        head: None,
                        git_index: None,
                        sound_audio: None,
                    };
                }
                if let Some(f) = self.objects.floor_items.get(&r.id) {
                    return EntityDescriptor {
                        id: r.id,
                        kind: r.kind,
                        tag: None,
                        template: None,
                        model: f.model.clone(),
                        head: None,
                        git_index: None,
                        sound_audio: None,
                    };
                }
                match (r.kind, prepared) {
                    (EntityKind::Waypoint, _) => EntityDescriptor {
                        id: r.id,
                        kind: r.kind,
                        tag: Some(r.template.clone()),
                        template: None,
                        model: None,
                        head: None,
                        git_index: None,
                        sound_audio: None,
                    },
                    (_, Some(p)) => EntityDescriptor {
                        id: r.id,
                        kind: r.kind,
                        tag: Some(p.tag.clone()),
                        template: Some(p.resref.clone()),
                        model: p.model.clone(),
                        head: p.head.clone(),
                        git_index: None,
                        sound_audio: None,
                    },
                    (_, None) => EntityDescriptor {
                        id: r.id,
                        kind: r.kind,
                        tag: None,
                        template: Some(r.template.clone()),
                        model: None,
                        head: None,
                        git_index: None,
                        sound_audio: None,
                    },
                }
            })
            .collect();
        self.objects.descriptors = descriptors;
    }

    /// The index the next entity takes (a save stores it so that handles of
    /// destroyed entities are not reused after a restore).
    #[must_use]
    pub fn next_entity_index(&self) -> u32 {
        self.next_index
    }

    /// Raises the index the next entity takes (a restore; never lowers it).
    pub fn raise_next_entity_index(&mut self, index: u32) {
        self.next_index = self.next_index.max(index);
    }

    /// The static description of an entity for a frontend: the module's
    /// descriptor, or that of an object made at run time.
    #[must_use]
    pub fn descriptor_of(&self, id: EntityId) -> Option<&EntityDescriptor> {
        self.module_view()
            .and_then(|v| v.entities.iter().find(|d| d.id == id))
            .or_else(|| self.objects.descriptors.iter().find(|d| d.id == id))
    }

    /// `CreateObject` for a template of `kind` named `name` (see the module
    /// docs). A waypoint is made from a tag, not a template. The new entity
    /// is announced by [`CoreEvent::ObjectCreated`], and a creature's
    /// `OnSpawn` is queued.
    ///
    /// # Errors
    ///
    /// [`CreateRefusal`] when nothing was made; nothing changes then.
    pub fn create_object(
        &mut self,
        kind: EntityKind,
        name: &str,
        at: Position,
        facing: Facing,
        creator: Option<EntityId>,
    ) -> Result<EntityId, CreateRefusal> {
        self.create_inner(kind, name, at, facing, creator, false, false)
    }

    /// A creature of an encounter's group (ADR-0053): the encounter is its
    /// creator. Its template comes from the `CreateObject` catalog or the
    /// encounters' own.
    ///
    /// # Errors
    ///
    /// [`CreateRefusal`] when nothing was made.
    pub(crate) fn create_encounter_creature(
        &mut self,
        template: &str,
        at: Position,
        facing: Facing,
        encounter: EntityId,
    ) -> Result<EntityId, CreateRefusal> {
        self.create_inner(
            EntityKind::Creature,
            template,
            at,
            facing,
            Some(encounter),
            false,
            true,
        )
    }

    /// Whether a creature template can be made for an encounter.
    pub(crate) fn encounter_template_known(&self, template: &str) -> bool {
        let key = (EntityKind::Creature, template.to_owned());
        self.objects.catalog.entries.contains_key(&key)
            || self
                .objects
                .encounter_static
                .catalog
                .entries
                .contains_key(&key)
    }

    #[allow(clippy::too_many_arguments)]
    fn create_inner(
        &mut self,
        kind: EntityKind,
        name: &str,
        at: Position,
        facing: Facing,
        creator: Option<EntityId>,
        restoring: bool,
        from_encounter: bool,
    ) -> Result<EntityId, CreateRefusal> {
        if self.script.is_none() || self.module.is_none() {
            return Err(CreateRefusal::NoModule);
        }
        if self.objects.created.len() >= MAX_CREATED {
            return Err(CreateRefusal::LimitReached);
        }
        let key = name.trim().to_ascii_lowercase();
        // A waypoint bears its template's tag, or the name itself where there
        // is no such template. The record of a save holds the tag.
        let waypoint_tag = (!restoring)
            .then(|| self.objects.waypoint_tags.get(&key).cloned())
            .flatten()
            .unwrap_or_else(|| name.trim().to_owned());
        let (id, descriptor) = match kind {
            EntityKind::Waypoint => self.instantiate_waypoint(&waypoint_tag, at, facing),
            EntityKind::Creature | EntityKind::Placeable => {
                let wanted = (kind, key.clone());
                let main = self.objects.catalog.entries.get(&wanted);
                // Encounters have a catalog of their own (ADR-0053); only
                // they, and a restore of what they made, look in it.
                let own = (main.is_none() && (from_encounter || restoring))
                    .then(|| self.objects.encounter_static.catalog.entries.get(&wanted))
                    .flatten();
                let encounter_only = own.is_some();
                let Some(prepared) = main.or(own) else {
                    return Err(CreateRefusal::NotInCatalog);
                };
                let prepared = prepared.clone();
                // A script's creature goes to the free point
                // nearest the one asked for, or that point when none is free.
                // A restore keeps the saved point; an encounter places its
                // own (ADR-0053).
                let at = if kind == EntityKind::Creature && !restoring && !from_encounter {
                    let (radius, body) = prepared.sheet.as_ref().map_or((0, 0), |s| {
                        (
                            self.placement_radius_for(s.appearance),
                            self.body_radius_for(s.appearance),
                        )
                    });
                    match self.safe_location(
                        None,
                        radius,
                        body,
                        at,
                        crate::placement::CREATE_SEARCH_MM,
                    ) {
                        Some(p) => {
                            if p.x_mm != at.x_mm || p.y_mm != at.y_mm {
                                self.objects.stats.created_moved_off += 1;
                            }
                            p
                        }
                        None => {
                            self.objects.stats.created_no_free_point += 1;
                            at
                        }
                    }
                } else {
                    at
                };
                self.instantiate(&prepared, at, facing, !restoring, encounter_only)
            }
            _ => return Err(CreateRefusal::UnsupportedType),
        };
        let module = self.transit_module_id();
        let of_template = created_identity(module, kind, &key, 0);
        let ordinal = self
            .objects
            .created_ordinals
            .entry(of_template)
            .or_insert(0);
        let identity = created_identity(module, kind, &key, *ordinal);
        *ordinal = ordinal.saturating_add(1);
        self.set_stream_identity(id, identity);
        let tick = self.tick();
        self.objects.created.push(CreatedRecord {
            id,
            kind,
            template: if kind == EntityKind::Waypoint {
                waypoint_tag
            } else {
                key.clone()
            },
            position: self.entities.get(&id).map_or(at, |e| e.position),
            facing,
            tick: tick.0,
        });
        let stats = &mut self.objects.stats;
        *stats.created.entry(kind_name(kind).to_owned()).or_insert(0) += 1;
        *stats
            .created_by_template
            .entry(if kind == EntityKind::Waypoint {
                "tag".to_owned()
            } else {
                key
            })
            .or_insert(0) += 1;
        self.objects.descriptors.push(descriptor.clone());
        if !restoring {
            self.out.push(CoreEvent::ObjectCreated {
                tick,
                descriptor,
                creator,
            });
        }
        Ok(id)
    }

    /// Makes the entity of a prepared template, step by step as the module
    /// load does for a GIT placement (see the module docs). `schedule`
    /// queues the creature's `OnSpawn` and the first heartbeat.
    fn instantiate(
        &mut self,
        p: &Prepared,
        at: Position,
        facing: Facing,
        schedule: bool,
        encounter_only: bool,
    ) -> (EntityId, EntityDescriptor) {
        let position = if p.kind == EntityKind::Creature {
            self.walkmesh()
                .and_then(|w| w.snap(to_mm3(at)))
                .map_or(at, from_mm3)
        } else {
            at
        };
        let speed = if p.kind == EntityKind::Creature {
            PLAYER_SPEED_MM_PER_TICK
        } else {
            0
        };
        let id = self.spawn(p.kind, position, facing, speed, None);
        if let Some(speeds) = p.gait {
            self.set_gait_speeds(id, speeds);
        }
        // A created placeable starts in its template's `AnimationState` as a
        // placed one does . Applied here, not in the
        // prepared template, whose bytes the saves fingerprint.
        let mut interactable = p.interactable.clone();
        if p.kind == EntityKind::Placeable
            && let Some(data) = interactable.as_mut()
        {
            crate::interact::start_in_placed_state(data, &p.template, None);
        }
        self.set_interactable(id, interactable);
        if let Some(link) = &p.link {
            self.set_link(id, link.clone());
        }
        if p.kind == EntityKind::Creature {
            if let Some(sheet) = &p.sheet {
                let mut sheet = sheet.clone();
                sheet.settle_template_vitality(self.rules.as_deref());
                self.set_sheet(id, sheet);
            }
            if let Some((sight, hearing)) = p.perception {
                self.set_perceiver(id, sight, hearing);
            }
            self.set_known_talents(id, p.talents.clone().unwrap_or_default());
            if let Some(name) = &p.name {
                self.set_creature_name(id, name.clone());
            }
        } else if p.kind == EntityKind::Placeable {
            self.objects.stats.placeables_unblocked += 1;
        }
        // Items: the lists of the template, from the world's static data.
        let empty = Struct::new(u32::MAX);
        let stat = if encounter_only {
            self.objects.encounter_static.items.clone()
        } else {
            self.items.stat.clone()
        };
        let mut loader = ItemLoader::for_object(&stat, Some(&p.template), &empty);
        // An item keeps no text or properties of its own, so its template
        // joins the world when the creature first exists; a world where no
        // encounter spawned names none of them (ADR-0053).
        if encounter_only && schedule {
            self.adopt_item_templates(&stat, loader.template_names());
        }
        let _ = loader.load_object(
            self,
            id,
            p.kind,
            Some(&p.template),
            &empty,
            &mut NoResources,
        );
        let (loaded, missing) = {
            let r = loader.report();
            (r.items_loaded, r.templates_missing.len())
        };
        self.objects.stats.items_loaded += loaded as u64;
        self.apply_equipped_properties(id);
        self.settle_balance(id);
        self.settle_lock_level(id);
        self.settle_template_current(id);
        self.objects.stats.item_entries_missing += missing as u64;

        let tick = self.tick().0;
        let key = (p.kind, p.resref.clone());
        let beat_period = self.heartbeat_period(ScriptObject::Entity(id), tick);
        if let Some(state) = self.script.as_deref_mut() {
            let object = state
                .spawn_templates
                .get(&key)
                .or_else(|| {
                    encounter_only
                        .then(|| self.objects.encounter_static.templates.get(&key))
                        .flatten()
                })
                .map_or_else(
                    || ObjState::new(p.tag.clone()),
                    |t| {
                        let mut o = t.object.clone();
                        crate::script::static_forces_plot(
                            &mut o,
                            p.kind,
                            Some(&t.blueprint.fields),
                            None,
                        );
                        o
                    },
                );
            if !p.tag.is_empty() {
                state
                    .tags
                    .entry(p.tag.to_ascii_lowercase())
                    .or_default()
                    .push(id);
            }
            let owner = ScriptObject::Entity(id);
            let spawn_hook =
                p.kind == EntityKind::Creature && object.hooks.contains_key(&ScriptHook::Spawn);
            let beat = object.hooks.contains_key(&ScriptHook::Heartbeat);
            state.objects.insert(id, object);
            if let Some(a) = &p.animations {
                state.animations.insert(id, a.clone());
            }
            if schedule && spawn_hook {
                state.push(
                    tick,
                    Job::Hook {
                        owner,
                        hook: ScriptHook::Spawn,
                        data: EventData::default(),
                    },
                );
            }
            if schedule && beat {
                state.push(tick.saturating_add(beat_period), Job::Heartbeat { owner });
            }
        }
        let descriptor = EntityDescriptor {
            id,
            kind: p.kind,
            tag: Some(p.tag.clone()),
            template: Some(p.resref.clone()),
            model: p.model.clone(),
            head: p.head.clone(),
            git_index: None,
            sound_audio: None,
        };
        (id, descriptor)
    }

    /// A waypoint made by `CreateObject`: a tag at a place.
    fn instantiate_waypoint(
        &mut self,
        tag: &str,
        at: Position,
        facing: Facing,
    ) -> (EntityId, EntityDescriptor) {
        let id = self.spawn(EntityKind::Waypoint, at, facing, 0, None);
        if let Some(state) = self.script.as_deref_mut() {
            state.objects.insert(id, ObjState::new(tag.to_owned()));
            if !tag.is_empty() {
                state
                    .tags
                    .entry(tag.to_ascii_lowercase())
                    .or_default()
                    .push(id);
            }
        }
        let descriptor = EntityDescriptor {
            id,
            kind: EntityKind::Waypoint,
            tag: Some(tag.to_owned()),
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: None,
        };
        (id, descriptor)
    }

    /// Makes the objects of a save again, at their handles, on a freshly
    /// loaded module (see the module docs). Records are applied in handle
    /// order; one whose template is no longer in the catalog, or whose
    /// handle is taken, is skipped. Returns the number restored. A restore
    /// announces nothing and queues no work: the save carries the queue.
    pub fn restore_created(&mut self, records: &[CreatedRecord]) -> usize {
        let mut sorted: Vec<&CreatedRecord> = records.iter().collect();
        sorted.sort_by_key(|r| r.id);
        let mut restored = 0;
        for r in sorted {
            if self.entities.contains_key(&r.id) || self.next_index > r.id.index {
                continue;
            }
            // Handles of entities destroyed before the save stay unused.
            self.next_index = r.id.index;
            let made =
                self.create_inner(r.kind, &r.template, r.position, r.facing, None, true, false);
            if let Ok(id) = made {
                debug_assert_eq!(id, r.id);
                if let Some(last) = self.objects.created.last_mut() {
                    last.tick = r.tick;
                }
                restored += 1;
            }
        }
        restored
    }
}

fn kind_name(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Creature => "creature",
        EntityKind::Placeable => "placeable",
        EntityKind::Waypoint => "waypoint",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plot_table_reads_xp_and_label_and_ignores_case() {
        let mut t = TwoDa::new(vec!["xp".into(), "label".into()]);
        t.push_row(vec![Some("100".into()), Some("Plot_One".into())]);
        t.push_row(vec![Some("x".into()), Some("plot_bad".into())]);
        t.push_row(vec![Some("7".into()), None]);
        t.push_row(vec![Some("250".into()), Some("plot_two".into())]);
        t.push_row(vec![Some("999".into()), Some("PLOT_ONE".into())]);
        let plot = PlotTable::from_twoda(&t);
        assert_eq!(plot.len(), 3);
        assert_eq!(plot.xp("plot_one"), Some(100), "the first row wins");
        assert_eq!(plot.xp(" PLOT_TWO "), Some(250));
        assert_eq!(plot.xp("plot_bad"), None);
        assert_eq!(plot.xp(""), None);
        assert!(PlotTable::default().is_empty());
    }

    #[test]
    fn a_refusal_has_a_stable_name_and_counts_missing_templates_by_name() {
        let mut stats = ObjectsStats::default();
        stats.refuse(CreateRefusal::NotInCatalog, "t_x");
        stats.refuse(CreateRefusal::NotInCatalog, "t_x");
        stats.refuse(CreateRefusal::InvalidLocation, "ignored");
        assert_eq!(stats.refused["not_in_catalog:t_x"], 2);
        assert_eq!(stats.refused["invalid_location"], 1);
        assert_eq!(CreateRefusal::LimitReached.name(), "limit_reached");
    }

    #[test]
    fn a_world_without_a_module_creates_nothing() {
        let mut world = World::new(1);
        let made = world.create_object(
            EntityKind::Creature,
            "t",
            Position::default(),
            Facing(0),
            None,
        );
        assert_eq!(made, Err(CreateRefusal::NoModule));
        assert!(world.created_objects().is_empty());
        assert!(!world.force_script(1, "x", ScriptObject::Module));
        assert!(world.call_sites("CreateObject").is_empty());
        assert_eq!(world.next_entity_index(), 0);
        world.raise_next_entity_index(5);
        world.raise_next_entity_index(3);
        assert_eq!(world.next_entity_index(), 5, "never lowered");
    }
}
