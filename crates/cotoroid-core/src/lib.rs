// SPDX-License-Identifier: GPL-3.0-or-later

//! Authoritative headless simulation core.
//!
//! The core is a pure function of its seed and the commands it is given:
//! `step(commands) -> (events, snapshot)` at a fixed tick. It has no clock, no
//! global state and no unseeded randomness, and it knows nothing about any
//! frontend.
//!
//! Module worlds: [`module::load_module`] reads a module
//! through the resource stack into a [`World`] with an integer
//! [`walkmesh::AreaWalkmesh`] (ADR-0010).
//!
//! Starts from original saves: [`saveload::load_from_save`]
//! lays a save over the module load (ADR-0021).
//!
//! Module transitions: a door, a trigger or a script leaves
//! the module, the module left is kept, and the module entered is loaded or
//! restored (ADR-0023, [`transition`]).

pub mod ai;
pub mod alignment;
pub mod angle;
pub mod blocking;
pub mod combat;
pub mod control;
pub mod corpse;
pub mod creation;
pub mod creature;
pub mod debug;
pub mod debug_actions;
pub mod derived;
pub mod detour;
pub mod dialogue;
pub mod effects;
pub mod encounter;
pub mod faction;
pub mod gait;
pub mod galaxy;
pub mod geometry;
pub mod interact;
pub mod items;
pub mod levelup;
pub mod locomotion;
pub mod mastery;
pub mod minigame;
pub mod module;
pub mod module_saves;
pub mod open_loops;
pub mod party;
pub mod pazaak;
pub mod perception;
pub mod placement;
pub mod player_screens;
pub mod playtest_queries;
pub mod powers;
pub mod presentation;
pub(crate) mod prestige;
pub mod replay;
pub mod rise;
pub mod saveload;
pub mod script;
pub(crate) mod settings;
pub mod spawn;
pub mod stealth;
pub mod stores;
pub mod survival;
pub mod synthetic;
pub mod transit;
pub mod transition;
pub mod traps;
pub mod use_actions;
pub mod walkmesh;
pub mod world;
pub mod world_save;

pub use blocking::{
    BlockerKind, BlockingIndex, BlockingReport, BlockingStats, GIVE_UP_TICKS, NO_PROGRESS_TICKS,
    PARTY_YIELD_TICKS,
};
pub use combat::{
    AttackAction, AttackSource, CombatStats, Combatant, DEFAULT_HIT_TICK, DUEL_PHASE_TICKS,
    MAX_ORDERS, MELEE_GAP_MM, MELEE_RANGE_MM, ROUND_TICKS, WeaponProfile,
};
pub use control::{ControlState, ControlStats, NO_CLICKS_SCOPE, RESTRICT_MODE_SCOPE};
pub use creature::{
    AbilityScores, BuiltPlayer, ClassEntry, ClassRef, ClassRow, ClassTable, CreatureSheet,
    DEFAULT_PLAYER_CLASS_LABEL, PlayerArgsError, PlayerClass, PlayerClassParseError, PlayerForce,
    PlayerName, PlayerSpec, PlayerSpecError, PortraitColumn, PortraitRow, PortraitTable,
    SheetOrigin, SheetReport,
};
pub use derived::Derived;
pub use dialogue::{DialogueLibrary, DialogueState, DialogueStats, SkipPolicy, TalkTable};
pub use effects::{
    Effect, EffectKind, EffectStats, RUN_FLOOR_MM_PER_TICK, SPEED_PERMILLE_RANGE, SavedEffects,
    WALK_CUTOFF_MM_PER_SECOND,
};
pub use faction::{FactionReport, FactionState, Hostility, ReputeTable, hostility};
pub use gait::{GaitSpeeds, START_UP_RAMP_TICKS, ramped_speed};
pub use geometry::{
    Orientation, Point2, Triangle, orient2d, orient2d_wide, orientation, polygon_contains,
    quantise_mm, round_half_even_saturating, segments_cross, segments_intersect,
};
pub use interact::{DOOR_RANGE_MM, InteractStats, Interactable, PLACEABLE_RANGE_MM, TALK_RANGE_MM};
pub use levelup::{LevelUpPolicy, LevelUpStats, default_class};
pub use locomotion::{Locomotion, MoveCause, PLAYER_WALK_MM_PER_TICK, STEER_TURN_UNITS_PER_TICK};
pub use module::{
    HeadStats, LoadOptions, LoadReport, LoadedModule, ModuleError, ReadRecord, load_module,
    load_module_with, load_module_with_player, load_module_with_scripts,
};
pub use party::{
    DEFAULT_PUPPET_RANGE_MM, FOLLOW_FAR_MM, FOLLOW_NEAR_MM, FOLLOW_REPLAN_TICKS, FOLLOW_SNAP_MM,
    FOLLOW_START_MM, FOLLOW_STOP_MM, FORMATION_BACK_MM, FORMATION_SIDE_MM, INFLUENCE_RANGE,
    INFLUENCE_SLOTS, INFLUENCE_UNSET, MAX_NPC_ID, MAX_PARTY, MAX_PICKS, MAX_PUP_ID, NPC_PLAYER,
    NpcSlot, PartyRefusal, PartyScreen, PartyState, PartyStats, Puppet, SpawnRefusal,
    drifted_alignment, follow_scaled_speed, formation_point, prestige_tier,
};
pub use perception::{
    PERCEPTION_PERIOD_TICKS, Perceived, Perceiver, PerceptionKind, PerceptionReport,
    PerceptionStats, RangeTable, SIGHT_EYE_HEIGHT_MM, SightIndex, SightTable,
};
pub use powers::{CastAction, CastFlags, CastTarget, PowerSnapshot, PowerStats};
pub use replay::{
    AnsweredPrompt, DialoguePlan, DrivenRun, Driver, RunReport, ScheduledCommand, determinism_hash,
    number_commands, run_scheduled, run_scheduled_keep, run_synthetic, run_with_dialogue,
    run_with_dialogue_driven, run_with_dialogue_forced, synthetic_command_id, synthetic_script,
    version_neutral_hash,
};
pub use saveload::{
    K2Report, PartyRecord, RunStart, SaveLoadError, SaveLoadReport, SaveLoaded, VitalityCheck,
    VitalityRole, check_save_game, load_from_save,
};
pub use spawn::{CreateRefusal, CreatedRecord, ObjectsStats, PlotTable, SpawnCatalog};
pub use transition::{
    Arrival, DeferredContent, Entered, FilesModuleSource, ForcedTransition, Link,
    ManagerModuleSource, ModuleSource, SourceError, TransitionRequest, TransitionState,
    TransitionStats, read_link, run_scheduled_forced, start_module_sites,
};
pub use use_actions::{ActivationEvent, Durability, ItemProp, LockInfo, UseStats};
pub use walkmesh::{AreaWalkmesh, Path, PathError, PointClass, StepResult, WalkmeshStats};
pub use world::{
    EXPLORED_CELL_MM, MAX_ABS_COORD_MM, PLAYER_SPEED_MM_PER_TICK, SYNTHETIC_ENTITY,
    SYNTHETIC_SPEED_MM_PER_TICK, TICK_RATE_HZ, World,
};

pub use cotoroid_protocol::{Command, CommandId};

/// Errors raised by the core's helper APIs. `World::step` itself never fails:
/// bad input becomes a rejected `CommandResult`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    /// Serialising events or a snapshot for hashing failed.
    #[error("failed to serialise simulation output: {0}")]
    Serialize(#[from] serde_json::Error),
}
