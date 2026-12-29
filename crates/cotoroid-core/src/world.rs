// SPDX-License-Identifier: GPL-3.0-or-later

//! The world: a fixed-tick, seeded, deterministic entity store.
//!
//! A world is either the synthetic one (one wandering entity, no content) or
//! a module world built by [`crate::module`], which adds an area walkmesh and
//! a static [`ModuleView`]. On a walkmesh world a `MoveIntent` is planned
//! through the walkmesh and the entity walks the planned corners, its height
//! snapped to the walkmesh every tick; a steer resolves each step on the
//! walkmesh with the slide rule (`specs/movement.md`). On a world without a
//! walkmesh both move in a straight line, as in protocol v1.
//!
//! # Phase 1: commands (ADR-0013, ADR-0014)
//!
//! [`World::step`] first releases the locks that expire at this tick, then
//! validates **every** command completely without mutating anything, then
//! emits exactly one [`CoreEvent::CommandResult`] per command in submission
//! order, and only then applies the accepted commands in order (their
//! consequence events, such as `PathPlanned` and `SteerStopped`, follow the
//! results). Validation reads only state that phase 1 does not change
//! (positions, the party, locks, the commandable flags), so validating all
//! commands first gives the same outcomes as validating each just before it
//! is applied. A rejected command changes nothing: no queue, locomotion,
//! flag, counter that reaches the hash, or random draw.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_protocol::{
    ActionId, CommandId, CommandOutcome, CoreCommand, CoreEvent, Difficulty, EntityId, EntityKind,
    EntityView, Facing, Gait, LockKind, ModuleView, PROTOCOL_VERSION, PartyTactics, Position,
    QueueMode, RejectReason, SteerStopReason, Tick, WorldSnapshot,
};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore, SeedableRng};
use serde::{Deserialize, Serialize};

use crate::angle::facing_from_direction;
use crate::blocking::{
    BlockerKind, Blockers, BlockingState, GIVE_UP_TICKS, NO_PROGRESS_TICKS, PARTY_YIELD_TICKS,
    Progress, STEER_YIELD_TICKS, StepFate, resolve_steer,
};
use crate::control::{
    Acquired, ControlState, ControlStats, LockRelease, lock_name, reject_name, scope_of,
};
use crate::dialogue::{DialogueInput, TalkTable};
use crate::gait::{START_UP_RAMP_TICKS, ramped_speed};
use crate::locomotion::{
    Locomotion, MoveCause, PLAYER_WALK_MM_PER_TICK, STEER_TURN_UNITS_PER_TICK, half_the_way,
    heading_step, steer_clear, steer_step, turn_toward, walk_path_gated,
};
use crate::script::{ScriptEnv, ScriptState, ScriptStats, steer_cancels};
use crate::walkmesh::{AreaWalkmesh, Path, PathError};

use cotoroid_protocol::Command;

/// Fixed simulation rate. One [`World::step`] advances exactly one tick, i.e.
/// `1 / TICK_RATE_HZ` seconds of game time. Matches Godot's default physics
/// rate so a frontend can step the core once per physics frame.
pub const TICK_RATE_HZ: u32 = 60;

/// Distance the synthetic entity travels per tick (50 mm/tick = 3 m/s).
pub const SYNTHETIC_SPEED_MM_PER_TICK: i64 = 50;

/// **Fallback** run speed: 75 mm/tick = 4.5 m/s. A creature
/// (the player included) takes its own run and walk speeds from
/// `creaturespeed.2da` through its `appearance.2da` `moverate` (ADR-0015
/// amendment 6, `crate::gait`); this constant and
/// [`PLAYER_WALK_MM_PER_TICK`] stay for a world with no such content (a
/// synthetic module, a missing table or row, an immobile row) and stay
/// provisional there. It is the `Run` gait of a steer and the speed on every
/// path.
pub const PLAYER_SPEED_MM_PER_TICK: i64 = 75;

/// Largest permitted absolute coordinate on any axis (1000 km). Targets beyond
/// this are rejected, which keeps all intermediate integer maths in range.
pub const MAX_ABS_COORD_MM: i64 = 1_000_000_000;

/// Handle of the single entity spawned by [`World::synthetic`].
pub const SYNTHETIC_ENTITY: EntityId = EntityId::new(0, 0);

/// Half-extent of the square the synthetic entity spawns and wanders in.
/// A shut door this near the point walked to is the target, not an obstacle
/// (ADR-0015 amendment 21): the walk goes up to it.
const DOOR_TARGET_MM: i64 = 250;

/// The farthest the end of a path is moved to give a body its room (mm). A
/// body that would need more takes [`END_ROOM_MM`] there (ADR-0015
/// amendment 26).
const END_SHIFT_MM: i64 = 1_000;

/// The room a body takes at the end of a path where its own would move that
/// end too far (mm).
const END_ROOM_MM: i64 = 750;

/// The corners of a planned path, each moved to where the body has its room
/// from the edges of the floor, the placeables and the closed doors; where
/// that does not fit, from the edges alone, else as it is.
fn clear_corners(mesh: &AreaWalkmesh, gate: &Blockers<'_>, corners: &[Position]) -> Vec<Position> {
    let moved = |c: Position, room: i64| {
        gate.clear_point(mesh, c, room, DOOR_TARGET_MM)
            .or_else(|| mesh.clear_of_walls(to_mm3(c), room).map(from_mm3))
    };
    let room = gate.room();
    let mut out: Vec<Position> = corners
        .iter()
        .map(|&c| {
            moved(c, room)
                .filter(|p| crate::interact::within(*p, c, END_SHIFT_MM))
                .or_else(|| moved(c, room.min(END_ROOM_MM)))
                .unwrap_or(c)
        })
        .collect();
    out.dedup();
    out
}

const SYNTHETIC_RADIUS_MM: i64 = 10_000;

/// `skip_serializing_if` for the ramp counter.
fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Entity {
    pub(crate) kind: EntityKind,
    pub(crate) position: Position,
    pub(crate) facing: Facing,
    /// The one movement owner (ADR-0015 decision 1).
    pub(crate) locomotion: Locomotion,
    /// Run speed (paths and the `Run` gait).
    pub(crate) speed_mm_per_tick: i64,
    /// Walk speed (the `Walk` gait).
    pub(crate) walk_mm_per_tick: i64,
    /// Ticks the entity has been moving without a stop, for the start-up
    /// ramp (`crate::gait::START_UP_RAMP_TICKS`). Zero while idle, held or
    /// just arrived; skipped when zero so a world that never moved encodes as
    /// before (ADR-0031 amendment 5).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub(crate) ramp_ticks: u8,
    /// The cause of the last path that reached its goal (tells a `MoveTo`
    /// whose goal object moved from an interrupted one; counters only).
    pub(crate) arrived: Option<MoveCause>,
    /// When idle, pick a new random target from the world RNG.
    wander_radius_mm: Option<i64>,
    /// Interaction data of creatures, doors and placeables (ADR-0020).
    pub(crate) interact: Option<Box<crate::interact::Interactable>>,
    /// The creature sheet (ADR-0019): creatures and the player.
    pub(crate) sheet: Option<crate::creature::CreatureSheet>,
    /// A path follower's progress while blocked (ADR-0015 amendment 4).
    pub(crate) progress: Progress,
    /// The cause of the last path that ended unreached because blockers
    /// held the follower for [`GIVE_UP_TICKS`] (like `arrived`).
    pub(crate) gave_up: Option<MoveCause>,
    /// The identity its dice streams are keyed by (ADR-0051 decision 3): it
    /// moves with the creature between modules, as its handle does not. 0 is
    /// none (the handle stands in).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub(crate) stream_id: u64,
    /// A script told a frontend not to draw it (`EnableRendering`, ADR-0029
    /// amendment 28; save schema 2). No rule reads it. Left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) hidden: bool,
    /// The looping clip a script left it in (`crate::open_loops`; save schema 3).
    /// No rule reads it. Left out while there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) open_loop: Option<Box<crate::open_loops::OpenLoop>>,
}

/// Static data of a loaded module, shared between clones of a world.
///
/// (ADR-0031 amendment 29) The geometry is not saved: the area walkmesh,
/// its copy in the view, and the sight and blocking indexes (in
/// `PerceptionState` and `BlockingState`) are built again on restore from
/// the profile, the area and `blockers`, and checked against `geometry`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ModuleStatic {
    #[serde(skip)]
    pub(crate) walkmesh: AreaWalkmesh,
    #[serde(serialize_with = "view_without_walkmesh")]
    pub(crate) view: ModuleView,
    /// The doors and placeables as the module load placed them: what the
    /// sight and blocking indexes are built from.
    #[serde(default)]
    pub(crate) blockers: Vec<GeometryBlocker>,
    /// The digest of the geometry the load built (`module::geometry_digest`);
    /// empty for a world migrated from before amendment 29.
    #[serde(default)]
    pub(crate) geometry: String,
    /// (ADR-0031 amendment 33) The digest of the view's audio track lists
    /// (`ambientmusic.2da`, `ambientsound.2da`), which a save leaves out
    /// ([`audio_tracks_digest`]); empty for a world migrated from before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) audio_tracks: String,
    /// The module's display name (the IFO's `Mod_Name`), for
    /// `GetModuleName`. Read again from the profile on load and on
    /// restore, never saved.
    #[serde(skip)]
    pub(crate) display_name: crate::items::text::LocText,
    /// The `baseinfluence` column of
    /// `influence.2da` by companion tag (lowercase). Content, read again on
    /// load and on restore, never saved; empty where the game has no drift
    /// or the table is absent.
    #[serde(skip)]
    pub(crate) influence_base: BTreeMap<String, i32>,
}

/// The digest of an area's audio track lists (ADR-0031 amendment 33): the
/// two lists as CSB, SHA-256 in hex.
pub(crate) fn audio_tracks_digest(audio: &cotoroid_protocol::AreaAudioView) -> String {
    cotoroid_save::native::csb::to_vec(&(&audio.music_tracks, &audio.ambient_tracks))
        .map(|b| crate::dialogue::library::sha256_hex(&b))
        .unwrap_or_default()
}

/// A door or placeable as the module load placed it (ADR-0031 amendment 29).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GeometryBlocker {
    pub(crate) id: EntityId,
    pub(crate) kind: cotoroid_protocol::EntityKind,
    pub(crate) model: Option<String>,
    pub(crate) placement: Option<(Position, Facing)>,
}

/// The view as saved: without its walkmesh, which is the area walkmesh's
/// and is built again on restore (ADR-0031 amendment 29), and without the
/// audio track lists, read again from the profile (amendment 33).
fn view_without_walkmesh<S: serde::Serializer>(view: &ModuleView, s: S) -> Result<S::Ok, S::Error> {
    let mut saved = view.clone();
    saved.walkmesh = cotoroid_protocol::WalkmeshView::default();
    saved.audio.music_tracks = Vec::new();
    saved.audio.ambient_tracks = Vec::new();
    saved.serialize(s)
}

/// The side of a cell of [`World::explored_ground`], in millimetres (ADR-0048).
pub const EXPLORED_CELL_MM: i64 = 2000;

/// The authoritative world state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    pub(crate) tick: Tick,
    /// The movement stream (saved as seed, stream and word position;
    /// ADR-0031).
    #[serde(with = "crate::world_save::rng_serde")]
    pub(crate) rng: ChaCha8Rng,
    pub(crate) entities: BTreeMap<EntityId, Entity>,
    pub(crate) next_index: u32,
    pub(crate) module: Option<Arc<ModuleStatic>>,
    /// Script state (ADR-0012); `None` when scripts are off.
    pub(crate) script: Option<Box<ScriptState>>,
    /// What the world-free engine actions run against: the script random
    /// stream, the engine-structure store (ADR-0012 amendment 1).
    pub(crate) env: ScriptEnv,
    /// Control authority (ADR-0014).
    pub(crate) control: ControlState,
    /// Command and lock counters (not hashed).
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) control_stats: ControlStats,
    /// The last [`ActionId`] handed out (ids start at 1).
    pub(crate) last_action_id: u64,
    /// The steering turn rate ([`STEER_TURN_UNITS_PER_TICK`]; tests vary it).
    pub(crate) steer_turn_units: u32,
    /// Events of the step in progress.
    /// Empty between steps; not saved (ADR-0031).
    #[serde(skip)]
    pub(crate) out: Vec<CoreEvent>,
    /// The profile's talk table (text-length rule, text queries; ADR-0018).
    /// Content: re-attached on restore (ADR-0031).
    #[serde(skip)]
    pub(crate) talk: Option<Arc<TalkTable>>,
    /// The journal's texts (quest names, entry texts; ADR-0038). Content:
    /// read again from the profile on a load and a restore.
    #[serde(skip)]
    pub(crate) journal_defs: Option<Arc<crate::player_screens::JournalDefs>>,
    /// Interaction counters (not hashed; ADR-0020).
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) interact_stats: crate::interact::InteractStats,
    /// Items, inventories and equipment (ADR-0025).
    pub(crate) items: crate::items::ItemWorld,
    /// Combat: dice, combatants, counters (ADR-0022).
    pub(crate) combat: crate::combat::CombatState,
    /// The rules handle (ADR-0022 decision 1): the profile's rules tables,
    /// loaded with the module; `None` for the synthetic world.
    /// Content: re-read on restore (ADR-0031).
    #[serde(skip)]
    pub(crate) rules: Option<Arc<cotoroid_rules::RulesTables>>,
    /// Factions: the reputation matrix and its adjustments (ADR-0024).
    pub(crate) faction: crate::faction::FactionState,
    /// Perception: sight index, perceivers and counters (ADR-0024).
    pub(crate) perception: crate::perception::PerceptionState,
    /// Party facts of a world started from an original save (ADR-0021).
    pub(crate) party_record: Option<crate::saveload::PartyRecord>,
    /// Module transitions: the module source, the links of the loaded
    /// module, the request of the tick and the kept modules (ADR-0023).
    pub(crate) transit: crate::transition::TransitionState,
    /// The party table: available NPCs, the follow default and members
    /// arriving through a transition (ADR-0027).
    pub(crate) party: crate::party::PartyState,
    /// Effects on creatures (ADR-0026).
    pub(crate) effects: crate::effects::EffectWorld,
    /// Creatures shown lying and getting up (left out of a
    /// save while empty).
    #[serde(default, skip_serializing_if = "crate::rise::RiseState::is_empty")]
    pub(crate) rise: crate::rise::RiseState,
    /// Who has spoken, listened or been given a clip by a line of the
    /// conversation in progress (`crate::open_loops`; there is no saving in one).
    #[serde(skip)]
    pub(crate) line_cast: std::collections::BTreeSet<EntityId>,
    /// Hostile AI: known talents, AI styles, listen patterns (ADR-0022
    /// amendment 1).
    pub(crate) ai: crate::ai::AiState,
    /// Force powers: what casters remember, counters (ADR-0028).
    pub(crate) powers: crate::powers::PowerState,
    /// Door, placeable and creature blocking (ADR-0015 amendment 4).
    pub(crate) blocking: BlockingState,
    /// Level-up: the run policy, counters and forced experience (ADR-0026
    /// amendment 1).
    pub(crate) levelup: crate::levelup::LevelUpWorld,
    /// Presentation state: the fade, the area flags, the camera, sound
    /// switches (ADR-0029).
    pub(crate) presentation: crate::presentation::PresentationState,
    /// Where the party has stood in this area, in cells of
    /// [`EXPLORED_CELL_MM`] (ADR-0048). Saved, not in the snapshot. Only the Smart
    /// party tactician reads it (ADR-0056 phase 4: a safety move ends on
    /// explored ground).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) explored: BTreeSet<(i32, i32)>,
    /// Player actions: items, locks and bashing; counters (ADR-0030).
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) use_stats: crate::use_actions::UseStats,
    /// Objects made at run time, the templates they come from and the plot
    /// table (ADR-0012 amendment 5).
    pub(crate) objects: crate::spawn::ObjectsState,
    /// Stores, credits and the open store (ADR-0037). Left out of a
    /// checkpoint while it is at its default, so a world that never met a
    /// store saves the bytes it saved before stores (ADR-0031 amendment 4).
    #[serde(default, skip_serializing_if = "crate::stores::Commerce::is_default")]
    pub(crate) commerce: crate::stores::Commerce,
    /// The galaxy map: the planets drawn and selectable, the selected one and
    /// the screen (ADR-0040). Left out of a checkpoint while it is at its
    /// default, so a world that never met the map saves the bytes it saved
    /// before it (ADR-0031 amendment 12).
    #[serde(
        default,
        skip_serializing_if = "crate::galaxy::GalaxyState::is_default"
    )]
    pub(crate) galaxy: crate::galaxy::GalaxyState,
    /// (68d) The upgrade screen, when one is asked for or open (ADR-0030
    /// amendment 5). Left out of a checkpoint while none is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) upgrade_screen: Option<crate::items::upgrades::UpgradeScreenState>,
    /// (v46, ADR-0066) The swoop upgrade screen, when one is asked for or
    /// open. Left out of a checkpoint while none is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) swoop_screen: Option<crate::minigame::SwoopScreenState>,
    /// The planet table (`planetary.2da`): content, read again on a load and a
    /// restore, never saved.
    #[serde(skip)]
    pub(crate) planets: Option<Arc<crate::galaxy::PlanetTable>>,
    /// `modulesave.2da`: which modules are kept when left (ADR-0023
    /// amendment 13). Content, read again on a load and a restore,
    /// never saved.
    #[serde(skip)]
    pub(crate) module_saves: Option<Arc<crate::module_saves::ModuleSaveTable>>,
    /// Pazaak: the match, the last result, the draw counter (ADR-0043). Left
    /// out of a checkpoint while at its default (ADR-0031 amendment 21).
    #[serde(
        default,
        skip_serializing_if = "crate::pazaak::PazaakState::is_default"
    )]
    pub(crate) pazaak: crate::pazaak::PazaakState,
    /// The opponents' decks (`pazaakdecks.2da`): content, never saved.
    #[serde(skip)]
    pub(crate) pazaak_decks: Option<Arc<crate::pazaak::cards::DeckTable>>,
    /// `CU_PB_Range` of `dialoganimations.2da` in millimetres by row, for the
    /// rows that set one: content, never saved.
    #[serde(skip)]
    pub(crate) dialog_pullbacks: Option<Arc<std::collections::BTreeMap<u32, i32>>>,
    /// The game of the profile the module was loaded from (ADR-0064): the
    /// engine differences of [`cotoroid_resources::GameTraits`]. Read again
    /// on load and restore, never saved; KotOR I for a synthetic world.
    #[serde(skip, default = "kotor_one")]
    pub(crate) game: cotoroid_resources::GameId,
    /// The minigame host: what the area declares and the session (the
    /// stand-in option itself is a player setting, `settings`),
    /// not saved, hashed or in a snapshot (ADR-0041).
    #[serde(skip)]
    pub(crate) minigame: crate::minigame::MinigameHost,
    /// The tick a script ended the game at (`EndGame`, ADR-0041 amendment
    /// 1); `None` while it goes on. Not saved: nothing can be saved over a
    /// game-over screen, and a load starts a game that goes on.
    #[serde(skip)]
    pub(crate) game_ended: Option<(Tick, cotoroid_protocol::GameEndKind)>,
    /// The tick a script started the credit sequence at (`StartCreditSequence`,
    /// ADR-0050); `None` before. What tells the campaign's end from a loss when
    /// `EndGame` comes. Not saved, as `game_ended` is not.
    #[serde(skip)]
    pub(crate) credits_started: Option<Tick>,
    /// Stealth mode and the area's stealth XP flags (67c, ADR-0024
    /// amendment 7). Left out of a checkpoint while at its default.
    #[serde(
        default,
        skip_serializing_if = "crate::stealth::StealthState::is_default"
    )]
    pub(crate) stealth: crate::stealth::StealthState,
    /// Survival: the area's `NoRest` flag, the last player character that
    /// died, the regeneration table (69a, ADR-0027 amendment 8). Left out of a
    /// checkpoint while at its default.
    #[serde(
        default,
        skip_serializing_if = "crate::survival::SurvivalState::is_default"
    )]
    pub(crate) survival: crate::survival::SurvivalState,
    /// Traps and mines: `traps.2da`, the trap objects, the passive search
    /// (ADR-0030 amendment 3). Left out of a checkpoint while empty.
    #[serde(default, skip_serializing_if = "crate::traps::TrapState::is_default")]
    pub(crate) traps: crate::traps::TrapState,
    /// `forceshields.2da`: content, read again on a load and a
    /// restore, never saved.
    #[serde(skip)]
    pub(crate) shields: Option<Arc<crate::effects::remaining::ShieldTable>>,
    /// `removefxondeath.2da`: content, read again on a load and a restore,
    /// never saved.
    #[serde(skip)]
    pub(crate) death_spares: Option<crate::effects::death::DeathSpares>,
    /// `forceadjust.2da`: content, read again on a load
    /// and a restore, never saved.
    #[serde(skip)]
    pub(crate) force_adjust: Option<Arc<crate::powers::forms::ForceAdjust>>,
    /// The settings the player chose for the whole run (`settings.rs`):
    /// carried across every module change by one clone. Saved as one nested
    /// struct (protocol 40), left out while every saved field is at its
    /// default; the host options in it are never saved.
    #[serde(
        default,
        skip_serializing_if = "crate::settings::PlayerSettings::is_default"
    )]
    pub(crate) settings: crate::settings::PlayerSettings,
    /// (ADR-0059) The run's history, refusals, recent conversations and
    /// commands, investigation entries: written in a save's debug section,
    /// not with the world.
    #[serde(skip)]
    pub(crate) debug: crate::debug::DebugState,
}

/// Whether entities of this kind can be moved by a `MoveIntent`.
pub(crate) fn movable(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Generic | EntityKind::Player | EntityKind::Creature
    )
}

pub(crate) fn to_mm3(p: Position) -> [i32; 3] {
    let c = |v: i64| i32::try_from(v.clamp(-MAX_ABS_COORD_MM, MAX_ABS_COORD_MM)).unwrap_or(0);
    [c(p.x_mm), c(p.y_mm), c(p.z_mm)]
}

pub(crate) fn from_mm3(p: [i32; 3]) -> Position {
    Position::new(i64::from(p[0]), i64::from(p[1]), i64::from(p[2]))
}

fn reject_reason(error: PathError) -> RejectReason {
    match error {
        PathError::StartOffMesh => RejectReason::EntityOffMesh,
        PathError::GoalOffMesh => RejectReason::TargetOffMesh,
        PathError::Unreachable => RejectReason::Unreachable,
    }
}

/// A planned move, computed without changing state.
#[derive(Debug, Clone)]
pub(crate) struct PlannedMove {
    pub(crate) corners: Vec<Position>,
    pub(crate) goal: Position,
    /// Planned on a walkmesh (a `PathPlanned` event is due).
    pub(crate) on_mesh: bool,
}

/// What a validated command will do.
#[derive(Debug, Clone)]
enum Plan {
    Nothing,
    Move {
        entity: EntityId,
        planned: PlannedMove,
    },
    Steer {
        actor: EntityId,
        heading: Facing,
        gait: Gait,
    },
    /// A dialogue command (ADR-0018), applied in the dialogue phase.
    Dialogue(DialogueInput),
    /// An interaction (ADR-0020), queued in phase 1.
    Interact(crate::interact::InteractPlan),
    /// An attack (ADR-0022), queued in phase 1.
    Attack(crate::combat::AttackPlan),
    /// A leader switch (ADR-0027), applied in phase 1.
    SetLeader(EntityId),
    /// An item use, a power cast, a Security attempt or a bash (ADR-0030),
    /// queued in phase 1.
    Player(crate::use_actions::PlayerPlan),
    /// Stealth mode on or off (67c), applied in phase 1.
    Stealth(EntityId, bool),
    /// Removes one order or all of an actor's (ADR-0047).
    ClearOrders(EntityId, Option<ActionId>),
}

/// A `UseItem` with `QueueMode::Free` (ADR-0047).
const fn is_free_item(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::UseItem {
            queue: QueueMode::Free,
            ..
        }
    )
}

fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

fn steer_stop_name(reason: SteerStopReason) -> String {
    match reason {
        SteerStopReason::MoveIntent => "move_intent".into(),
        SteerStopReason::Teleport => "teleport".into(),
        SteerStopReason::ClearAllActions => "clear_all_actions".into(),
        SteerStopReason::Destroyed => "destroyed".into(),
        SteerStopReason::InputLocked(kind) => format!("input_locked:{}", lock_name(kind)),
        SteerStopReason::LeaderChanged => "leader_changed".into(),
        SteerStopReason::ScriptedMove => "scripted_move".into(),
        SteerStopReason::Conversation => "conversation".into(),
        SteerStopReason::Interaction => "interaction".into(),
        SteerStopReason::Attack => "attack".into(),
        SteerStopReason::Death => "death".into(),
        SteerStopReason::PartyScreen => "party_screen".into(),
        SteerStopReason::GalaxyMap => "galaxy_map".into(),
        SteerStopReason::UpgradeScreen => "upgrade_screen".into(),
        SteerStopReason::SwoopUpgradeScreen => "swoop_upgrade_screen".into(),
        SteerStopReason::Pazaak => "pazaak".into(),
        SteerStopReason::Minigame => "minigame".into(),
        _ => "other".into(),
    }
}

impl World {
    /// Creates an empty world whose RNG is seeded from `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            tick: Tick(0),
            rng: ChaCha8Rng::seed_from_u64(seed),
            entities: BTreeMap::new(),
            next_index: 0,
            module: None,
            script: None,
            env: ScriptEnv::new(seed),
            control: ControlState::default(),
            control_stats: ControlStats::default(),
            last_action_id: 0,
            steer_turn_units: STEER_TURN_UNITS_PER_TICK,
            out: Vec::new(),
            talk: None,
            journal_defs: None,
            interact_stats: crate::interact::InteractStats::default(),
            items: crate::items::ItemWorld::default(),
            combat: crate::combat::CombatState::new(seed),
            rules: None,
            faction: crate::faction::FactionState::default(),
            perception: crate::perception::PerceptionState::default(),
            party_record: None,
            transit: crate::transition::TransitionState::default(),
            party: crate::party::PartyState::default(),
            effects: crate::effects::EffectWorld::default(),
            rise: crate::rise::RiseState::default(),
            line_cast: std::collections::BTreeSet::new(),
            ai: crate::ai::AiState::default(),
            powers: crate::powers::PowerState::default(),
            blocking: BlockingState::default(),
            levelup: crate::levelup::LevelUpWorld::default(),
            presentation: crate::presentation::PresentationState::default(),
            explored: BTreeSet::new(),
            use_stats: crate::use_actions::UseStats::default(),
            objects: crate::spawn::ObjectsState::default(),
            commerce: crate::stores::Commerce::default(),
            galaxy: crate::galaxy::GalaxyState::default(),
            upgrade_screen: None,
            swoop_screen: None,
            planets: None,
            module_saves: None,
            pazaak: crate::pazaak::PazaakState::default(),
            pazaak_decks: None,
            dialog_pullbacks: None,
            game: cotoroid_resources::GameId::K1,
            minigame: crate::minigame::MinigameHost::default(),
            game_ended: None,
            credits_started: None,
            stealth: crate::stealth::StealthState::default(),
            survival: crate::survival::SurvivalState::default(),
            traps: crate::traps::TrapState::default(),
            shields: None,
            death_spares: None,
            force_adjust: None,
            settings: crate::settings::PlayerSettings::default(),
            debug: crate::debug::DebugState::default(),
        }
    }

    /// Creates a world containing one wandering entity ([`SYNTHETIC_ENTITY`]),
    /// which is also the leader of a party of one. Its spawn position and
    /// first target are drawn from the seeded RNG, so different seeds produce
    /// different worlds.
    #[must_use]
    pub fn synthetic(seed: u64) -> Self {
        let mut world = Self::new(seed);
        let spawn = draw_position(&mut world.rng, SYNTHETIC_RADIUS_MM, 0);
        let first_target = draw_position(&mut world.rng, SYNTHETIC_RADIUS_MM, 0);
        let id = world.spawn(
            EntityKind::Generic,
            spawn,
            Facing(0),
            SYNTHETIC_SPEED_MM_PER_TICK,
            Some(SYNTHETIC_RADIUS_MM),
        );
        if let Some(entity) = world.entities.get_mut(&id) {
            entity.locomotion = Locomotion::Path {
                corners: vec![first_target],
                goal: first_target,
                cause: MoveCause::Wander,
                walk: false,
            };
        }
        world.control = ControlState::party_of_one(id);
        world
    }

    /// Adds an entity with the next free handle. Handles are never reused
    /// in this protocol version (generation 0).
    pub(crate) fn spawn(
        &mut self,
        kind: EntityKind,
        position: Position,
        facing: Facing,
        speed_mm_per_tick: i64,
        wander_radius_mm: Option<i64>,
    ) -> EntityId {
        let id = EntityId::new(self.next_index, 0);
        self.next_index = self.next_index.saturating_add(1);
        self.spawn_as(
            id,
            kind,
            position,
            facing,
            speed_mm_per_tick,
            wander_radius_mm,
        )
    }

    /// Adds an entity under a given handle: the slot of a destroyed entity
    /// with the next generation (ADR-0025 amendment 6, a body bag), which
    /// takes no new index.
    pub(crate) fn spawn_as(
        &mut self,
        id: EntityId,
        kind: EntityKind,
        position: Position,
        facing: Facing,
        speed_mm_per_tick: i64,
        wander_radius_mm: Option<i64>,
    ) -> EntityId {
        self.entities.insert(
            id,
            Entity {
                kind,
                position,
                facing,
                locomotion: Locomotion::Idle,
                speed_mm_per_tick,
                walk_mm_per_tick: PLAYER_WALK_MM_PER_TICK.min(speed_mm_per_tick),
                ramp_ticks: 0,
                arrived: None,
                wander_radius_mm,
                interact: None,
                sheet: None,
                progress: Progress::default(),
                gave_up: None,
                stream_id: 0,
                hidden: false,
                open_loop: None,
            },
        );
        id
    }

    /// The base walk and run speeds of an entity in whole millimetres per
    /// tick, before speed effects and the start-up ramp (`crate::gait`):
    /// content-derived or the fallback constants. `None` for an unknown handle.
    #[must_use]
    pub fn gait_speeds(&self, id: EntityId) -> Option<crate::gait::GaitSpeeds> {
        self.entities.get(&id).map(|e| crate::gait::GaitSpeeds {
            walk_mm_per_tick: e.walk_mm_per_tick,
            run_mm_per_tick: e.speed_mm_per_tick,
        })
    }

    /// Gives a creature its own gait speeds from content (`crate::gait`),
    /// replacing the fallback constants it was spawned with.
    pub(crate) fn set_gait_speeds(&mut self, id: EntityId, speeds: crate::gait::GaitSpeeds) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.speed_mm_per_tick = speeds.run_mm_per_tick;
            entity.walk_mm_per_tick = speeds.walk_mm_per_tick;
        }
    }

    /// Installs the static data of a loaded module.
    pub(crate) fn set_module(
        &mut self,
        walkmesh: AreaWalkmesh,
        view: ModuleView,
        blockers: Vec<GeometryBlocker>,
        geometry: String,
        display_name: crate::items::text::LocText,
    ) {
        let audio_tracks = audio_tracks_digest(&view.audio);
        self.module = Some(Arc::new(ModuleStatic {
            walkmesh,
            view,
            blockers,
            geometry,
            audio_tracks,
            display_name,
            influence_base: BTreeMap::new(),
        }));
    }

    /// Installs the control state (module loading: the player leads a party
    /// of one).
    pub(crate) fn set_control(&mut self, control: ControlState) {
        self.control = control;
    }

    /// The current tick.
    #[must_use]
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// The rules handle (ADR-0022 decision 1): the profile's rules tables,
    /// `None` when the world has none.
    #[must_use]
    pub fn rules(&self) -> Option<&cotoroid_rules::RulesTables> {
        self.rules.as_deref()
    }

    /// Sets which conversations `SkipNode` is accepted for. A host option of
    /// the frontend (ADR-0018 amendment 5): not saved, hashed or in a
    /// snapshot, so a frontend applies it again after a load or a restore.
    pub fn set_skip_policy(&mut self, policy: crate::dialogue::SkipPolicy) {
        self.settings.skip_policy = policy;
    }

    /// The skip policy (default [`crate::dialogue::SkipPolicy::Content`]).
    #[must_use]
    pub fn skip_policy(&self) -> crate::dialogue::SkipPolicy {
        self.settings.skip_policy
    }

    /// Installs the rules handle (module loading, tests).
    pub fn set_rules(&mut self, rules: Arc<cotoroid_rules::RulesTables>) {
        self.rules = Some(rules);
    }

    /// The static description of the loaded module, if this is a module
    /// world. Read-only and constant for the world's lifetime: a frontend asks
    /// for it once.
    #[must_use]
    pub fn module_view(&self) -> Option<&ModuleView> {
        self.module.as_deref().map(|m| &m.view)
    }

    /// The game of the profile the world was loaded from (ADR-0064).
    #[must_use]
    pub const fn game(&self) -> cotoroid_resources::GameId {
        self.game
    }

    /// Sets the game of a synthetic world, for tests of a game difference
    /// (a world loaded from a profile takes the profile's).
    #[doc(hidden)]
    pub fn set_game_for_test(&mut self, game: cotoroid_resources::GameId) {
        self.game = game;
    }

    /// The loaded module's display name, as `GetModuleName` answers it: the
    /// talk-table entry the IFO's `Mod_Name` refers to, else its embedded text
    /// in the talk table's language (English without a table), else empty. Read
    /// from the profile on load and on restore, not saved. `None` without a
    /// module.
    #[must_use]
    pub fn module_display_name(&self) -> Option<String> {
        let name = &self.module.as_deref()?.display_name;
        Some(name.in_language(self.talk_table()).unwrap_or_default())
    }

    /// The area walkmesh, if this is a module world.
    #[must_use]
    pub fn walkmesh(&self) -> Option<&AreaWalkmesh> {
        self.module.as_deref().map(|m| &m.walkmesh)
    }

    /// The player entity, if this is a module world: the creature a script
    /// switched to while `SwitchPlayerCharacter` has given it control
    /// (ADR-0027 amendment 15), else the module's player character.
    #[must_use]
    pub fn player(&self) -> Option<EntityId> {
        let view = self.module_view()?;
        Some(
            self.party
                .switched
                .as_ref()
                .map_or(view.player, |s| s.entity),
        )
    }

    /// The control state (ADR-0014).
    #[must_use]
    pub fn control(&self) -> &ControlState {
        &self.control
    }

    /// Command and lock counters (not hashed).
    #[must_use]
    pub fn control_stats(&self) -> &ControlStats {
        &self.control_stats
    }

    /// An entity's locomotion (ADR-0015 decision 1).
    #[must_use]
    pub fn locomotion(&self, entity: EntityId) -> Option<&Locomotion> {
        self.entities.get(&entity).map(|e| &e.locomotion)
    }

    /// The last action id handed out (0 before the first).
    #[must_use]
    pub fn last_action_id(&self) -> ActionId {
        ActionId(self.last_action_id)
    }

    /// The next action id (ADR-0015 decision 2).
    pub(crate) fn next_action_id(&mut self) -> ActionId {
        self.last_action_id = self.last_action_id.saturating_add(1);
        ActionId(self.last_action_id)
    }

    /// Replaces the steering turn rate (facing units per tick). For tests
    /// that prove positions do not depend on it; the rule is
    /// [`STEER_TURN_UNITS_PER_TICK`].
    #[doc(hidden)]
    pub fn set_steer_turn_rate(&mut self, units_per_tick: u32) {
        self.steer_turn_units = units_per_tick;
    }

    /// Takes a lock with an arbitrary scope, as a content routine would.
    /// For tests of independent lock scopes (ADR-0014 decision 2); content
    /// locks go through their routines.
    #[doc(hidden)]
    pub fn take_test_lock(
        &mut self,
        kind: LockKind,
        scope: &[cotoroid_protocol::CommandClass],
        until_tick: Option<u64>,
    ) {
        let release = until_tick.map_or(LockRelease::Explicit, LockRelease::AtTick);
        self.take_lock(kind, scope, release);
    }

    /// Replaces the party (locks, context and restrict mode are kept). A
    /// leader change stops the old leader's steer (`LeaderChanged`, ADR-0015
    /// decision 3). The party system does not exist yet (party of one); this
    /// is for tests of the party and leader checks of ADR-0014 decision 3.
    #[doc(hidden)]
    pub fn set_test_party(&mut self, leader: EntityId, party: Vec<EntityId>) {
        let old = self.control.leader();
        let mut next = ControlState::with_party(leader, party);
        for (kind, lock) in self.control.locks() {
            next.acquire(*kind, &lock.scope, lock.release);
        }
        let _ = next.set_restrict_mode(self.control.restrict_mode());
        self.control = next;
        if let Some(old) = old
            && old != leader
        {
            self.stop_steer(old, SteerStopReason::LeaderChanged);
        }
    }

    /// Plans a path on the walkmesh without changing state (for tools).
    /// `None` when the world has no walkmesh.
    #[must_use]
    pub fn plan_path(&self, from: Position, to: Position) -> Option<Result<Path, PathError>> {
        self.walkmesh()
            .map(|w| w.find_path(to_mm3(from), to_mm3(to)))
    }

    /// Replaces the key of every dice stream of the world (movement, scripts,
    /// random walks, combat dice, attack variants; the pure draws of
    /// initiative, traps, Pazaak and minigames take the combat key) with the
    /// one of `seed`. Every stream stays on its stream at its place, so what
    /// was drawn stays drawn and what comes is that seed's: a restored world
    /// carries the key of the run that saved it, and this is how a sweep gives
    /// its seeds different luck. Call it before the first step; the same seed
    /// on the same world gives the same rolls.
    pub fn reseed_dice(&mut self, seed: u64) {
        self.rng = crate::combat::dice::rekey(&self.rng, seed);
        self.env.reseed(seed);
        self.combat.dice.reseed(seed);
        self.combat.variants.reseed(seed);
    }

    /// A fingerprint of the RNG's current position: the next value it would
    /// produce. Does not advance the world's RNG. Used to prove that different
    /// seeds give different RNG streams.
    #[must_use]
    pub fn rng_probe(&self) -> u64 {
        self.rng.clone().next_u64()
    }

    /// The game difficulty now in force.
    #[must_use]
    pub fn difficulty(&self) -> Difficulty {
        self.settings.difficulty
    }

    /// (ADR-0056) The party tactics setting now in force.
    #[must_use]
    pub fn party_tactics(&self) -> PartyTactics {
        self.settings.party_tactics
    }

    /// (ADR-0056 decision 13) The enemy tactics setting now in force.
    #[must_use]
    pub fn enemy_tactics(&self) -> cotoroid_protocol::EnemyTactics {
        self.settings.enemy_tactics
    }

    /// (ADR-0056 decision 17) Which pack items companions may use.
    #[must_use]
    pub fn companion_items(&self) -> cotoroid_protocol::CompanionItems {
        self.settings.companion_items
    }

    /// An immutable view of the current state, entities sorted by id.
    #[must_use]
    pub fn snapshot(&self) -> WorldSnapshot {
        WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: self.tick,
            entities: self
                .entities
                .iter()
                .map(|(id, e)| EntityView {
                    id: *id,
                    kind: e.kind,
                    position: e.position,
                    facing: e.facing,
                    target: e.locomotion.goal(),
                    gait: e.locomotion.gait(),
                    dead: self.is_dead(*id),
                    open: matches!(e.kind, EntityKind::Door | EntityKind::Placeable)
                        .then(|| e.interact.as_deref().is_some_and(|i| i.open)),
                    in_combat: self.in_combat(*id) || self.in_fake_combat(*id),
                    right_weapon_model: self
                        .equipped_weapon_model(*id, crate::items::slots::RIGHT_WEAPON),
                    left_weapon_model: self
                        .equipped_weapon_model(*id, crate::items::slots::LEFT_WEAPON),
                    combat_wield: self.combat_wield(*id),
                })
                .collect(),
            control: self.control.view(),
            dialogue: self.dialogue_view(),
            presentation: self.presentation_view(),
            passing: self.blocking.passing.iter().copied().collect(),
            stealthed: self.stealthed(),
            traps: self.trap_views(),
            minigame: self.minigame_view(),
            difficulty: self.settings.difficulty,
            party_tactics: self.settings.party_tactics,
            party_stances: self.party_stance_views(),
            party_intents: self.party_intents(),
            enemy_tactics: self.settings.enemy_tactics,
            companion_items: self.settings.companion_items,
        }
    }

    /// Plans moving `entity` towards `target` without changing state: on a
    /// walkmesh world a path through the walkmesh, otherwise a straight line.
    /// `Unreachable` also for one that placeables shut in and that is sent
    /// out of them (ADR-0015 amendment 38).
    pub(crate) fn plan_move(
        &self,
        entity: EntityId,
        target: Position,
    ) -> Result<PlannedMove, RejectReason> {
        self.plan_move_for(entity, target, None)
    }

    /// Whether `entity` is a companion of the party and not its leader. It wants
    /// to its leader, or into the leader's fight, in every tick, so that a
    /// refused walk would be planned again in each (ADR-0015 amendment 38).
    fn follows_the_leader(&self, entity: EntityId) -> bool {
        self.control.leader() != Some(entity) && self.control.party().contains(&entity)
    }

    /// [`World::plan_move`] on an errand. What the walker goes to does not shut
    /// it in, and with a `reach` one that is shut in still walks when it gets to
    /// a place from which that is in reach ([`World::in_reach_from`]).
    pub(crate) fn plan_move_for(
        &self,
        entity: EntityId,
        target: Position,
        errand: Option<crate::interact::Errand>,
    ) -> Result<PlannedMove, RejectReason> {
        if !in_bounds(&target) {
            return Err(RejectReason::TargetOutOfBounds);
        }
        let e = self
            .entities
            .get(&entity)
            .ok_or(RejectReason::UnknownEntity)?;
        if !movable(e.kind) {
            return Err(RejectReason::NotMovable);
        }
        let Some(module) = self.module.as_deref() else {
            return Ok(PlannedMove {
                corners: vec![target],
                goal: target,
                on_mesh: false,
            });
        };
        let path = module
            .walkmesh
            .find_path(to_mm3(e.position), to_mm3(target))
            .map_err(reject_reason)?;
        let mut corners: Vec<Position> = path.corners.iter().copied().map(from_mm3).collect();
        if let Some(way) = self.way_round_shut_doors(module, entity, e.position, target, &corners) {
            corners = way;
        }
        // The body keeps its personal space from the edges of the floor, the
        // placeables and the closed doors, at the corners and at the end
        // (ADR-0015 amendments 24 and 26). The walkmesh does not know the
        // crates and closed doors on it: go round them when the path runs
        // into one or the body does not fit past it (amendments 14 and 26).
        let room = self.walking_room_of(entity);
        let empty = crate::blocking::BlockingIndex::new();
        let index = self.blocking.index.as_deref().unwrap_or(&empty);
        let (active, bodies) = self.blocking_context(index);
        let gate = Blockers::new(index, &active, &bodies, entity).with_room(room);
        if room > 0 {
            corners = clear_corners(&module.walkmesh, &gate, &corners);
        }
        if let Some(way) = crate::detour::detour(&module.walkmesh, &gate, e.position, &corners) {
            corners = way;
        } else if !self.follows_the_leader(entity)
            && crate::detour::shut_in(
                &module.walkmesh,
                &gate,
                e.position,
                &corners,
                errand.and_then(|x| x.target),
                |here| {
                    errand.is_some_and(|x| {
                        x.target
                            .zip(x.reach)
                            .is_some_and(|(t, r)| self.in_reach_from(here, entity, t, r))
                    })
                },
            )
        {
            return Err(RejectReason::Unreachable);
        }
        // Then round the creatures on it, standing or walking (amendment 32).
        if let Some(way) = crate::detour::round_bodies(
            &module.walkmesh,
            &gate,
            &crate::ai::safety::mines_on_the_way(self, entity, e.position, &corners, errand),
            e.position,
            &corners,
            crate::detour::BODY_CLEARANCE_MM,
        ) {
            corners = way;
        }
        let goal = corners.last().copied().unwrap_or(target);
        Ok(PlannedMove {
            corners,
            goal,
            on_mesh: true,
        })
    }

    /// Another walkmesh path to `target` when `corners` runs into a closed
    /// door that does not open when walked into: static, locked, or one that
    /// leads to another module (ADR-0015 amendments 20 and 21; provisional).
    /// To the planner it is a wall, unless `target` is the
    /// door itself. `None` when no such door is in the way, or no way avoids
    /// them all (the path stays as it was, and ends at the door).
    ///
    /// First it looks for a way round every closed door, one that opens when
    /// walked into included (both games, amendment 25).
    fn way_round_shut_doors(
        &self,
        module: &ModuleStatic,
        entity: EntityId,
        from: Position,
        target: Position,
        corners: &[Position],
    ) -> Option<Vec<Position>> {
        self.way_round_doors(module, entity, from, target, corners, true)
            .or_else(|| self.way_round_doors(module, entity, from, target, corners, false))
    }

    /// [`Self::way_round_shut_doors`] for every closed door (`round_all`) or
    /// only for those that stay shut.
    fn way_round_doors(
        &self,
        module: &ModuleStatic,
        entity: EntityId,
        from: Position,
        target: Position,
        corners: &[Position],
        round_all: bool,
    ) -> Option<Vec<Position>> {
        let goal = [target.x_mm, target.y_mm];
        let room = self.walking_room_of(entity);
        let doors: Vec<_> = self
            .blocking
            .index
            .as_deref()?
            .footprints()
            .iter()
            .filter(|f| {
                f.kind == crate::blocking::BlockerKind::Door
                    && self
                        .entities
                        .get(&f.entity)
                        .and_then(|e| e.interact.as_deref())
                        .is_some_and(|i| !i.open)
                    && (round_all || !self.opens_when_walked_into(f.entity))
                    && !f.near_segment(goal, goal, DOOR_TARGET_MM)
            })
            .collect();
        let shut = |p: [i64; 2], q: [i64; 2]| doors.iter().any(|f| f.stops_body(p, q, room));
        let clear = |corners: &[Position]| {
            let mut at = [from.x_mm, from.y_mm];
            corners.iter().all(|c| {
                let next = [c.x_mm, c.y_mm];
                let free = !shut(at, next);
                at = next;
                free
            })
        };
        if doors.is_empty() || clear(corners) {
            return None;
        }
        let path = module
            .walkmesh
            .find_path_avoiding(to_mm3(from), to_mm3(target), &shut)
            .ok()?;
        let way: Vec<Position> = path.corners.iter().copied().map(from_mm3).collect();
        clear(&way).then_some(way)
    }

    /// Starts a planned move at the run rate: replaces the locomotion and
    /// reports the path.
    pub(crate) fn begin_move(
        &mut self,
        entity: EntityId,
        planned: PlannedMove,
        cause: MoveCause,
        steer_stop: SteerStopReason,
    ) {
        self.begin_move_at(entity, planned, cause, steer_stop, false);
    }

    /// Starts a planned move, walked when `walk` (a scripted move whose
    /// `bRun` was false), else run.
    pub(crate) fn begin_move_at(
        &mut self,
        entity: EntityId,
        planned: PlannedMove,
        cause: MoveCause,
        steer_stop: SteerStopReason,
        walk: bool,
    ) {
        let tick = self.tick;
        let corners = planned.on_mesh.then(|| planned.corners.clone());
        // A new order starts with a clean count of ticks without progress,
        // also when it leads to the same spot as the last one (ADR-0015
        // amendment 27). The same action planning again keeps its count, and
        // so does following, which is one order for as long as it lasts.
        if cause != MoveCause::Follow
            && let Some(e) = self.entities.get_mut(&entity)
            && e.locomotion.cause() != Some(cause)
            && e.gave_up != Some(cause)
        {
            e.progress = Progress::default();
        }
        self.replace_locomotion(
            entity,
            Locomotion::Path {
                corners: planned.corners,
                goal: planned.goal,
                cause,
                walk,
            },
            Some(steer_stop),
        );
        if let Some(corners) = corners {
            self.out.push(CoreEvent::PathPlanned {
                tick,
                entity,
                corners,
            });
        }
    }

    /// Replaces an entity's locomotion. A replaced `MoveTo` path counts as
    /// an interruption; a replaced steer emits `SteerStopped` with
    /// `steer_stop` (none for the frontend's own `Steer`).
    pub(crate) fn replace_locomotion(
        &mut self,
        id: EntityId,
        new: Locomotion,
        steer_stop: Option<SteerStopReason>,
    ) {
        let tick = self.tick;
        let Some(e) = self.entities.get_mut(&id) else {
            return;
        };
        let new_cause = new.cause();
        let old = std::mem::replace(&mut e.locomotion, new);
        let now_steer = e.locomotion.is_steer();
        if let Some(MoveCause::Action(_)) = old.cause()
            && old.cause() != new_cause
            && let Some(s) = self.script.as_mut()
        {
            s.stats.moves_interrupted += 1;
        }
        if old.is_steer()
            && !now_steer
            && let Some(reason) = steer_stop
        {
            bump(
                &mut self.control_stats.steer_stops,
                &steer_stop_name(reason),
            );
            self.out.push(CoreEvent::SteerStopped {
                tick,
                actor: id,
                reason,
            });
        }
    }

    /// Ends an entity's steer, if it is steering, with `reason`.
    pub(crate) fn stop_steer(&mut self, id: EntityId, reason: SteerStopReason) {
        if self
            .entities
            .get(&id)
            .is_some_and(|e| e.locomotion.is_steer())
        {
            self.replace_locomotion(id, Locomotion::Idle, Some(reason));
        }
    }

    /// A walk the player ordered ends when a conversation starts (both
    /// engines that stop anything at this point stop the leader's movement). Walks by a script are its own and stay.
    pub(crate) fn stop_ordered_walk(&mut self, id: EntityId) {
        if self.entities.get(&id).is_some_and(|e| {
            matches!(
                e.locomotion,
                Locomotion::Path {
                    cause: MoveCause::Player(_),
                    ..
                }
            )
        }) {
            self.replace_locomotion(id, Locomotion::Idle, None);
        }
    }

    /// Takes a lock (content routines, tests). A lock whose scope contains
    /// `Movement` stops the leader's steer (ADR-0014 decision 4); queued
    /// actions and paths are never touched by a lock.
    pub(crate) fn take_lock(
        &mut self,
        kind: LockKind,
        scope: &[cotoroid_protocol::CommandClass],
        release: LockRelease,
    ) {
        let acquired = self.control.acquire(kind, scope, release);
        let stats = &mut self.control_stats;
        match acquired {
            Acquired::New => bump(&mut stats.locks_taken, lock_name(kind)),
            Acquired::Extended => bump(&mut stats.locks_extended, lock_name(kind)),
            Acquired::Unchanged => bump(&mut stats.locks_unchanged, lock_name(kind)),
        }
        if scope.contains(&cotoroid_protocol::CommandClass::Movement)
            && let Some(leader) = self.control.leader()
        {
            self.stop_steer(leader, SteerStopReason::InputLocked(kind));
        }
    }

    /// `NoClicksFor`: a `NoClicks` lock until `now + ticks`, with the scope of
    /// its table row.
    pub(crate) fn no_clicks_for(&mut self, ticks: u64) {
        let until = self.tick.0.saturating_add(ticks);
        self.take_lock(
            LockKind::NoClicks,
            scope_of(LockKind::NoClicks),
            LockRelease::AtTick(until),
        );
    }

    /// `SetPlayerRestrictMode`: stores the value; the `RestrictMode` lock is
    /// held while it is non-zero (and blocks nothing, ADR-0014 decision 2).
    pub(crate) fn set_restrict_mode(&mut self, value: i32) {
        match self.control.set_restrict_mode(value) {
            Some(true) => {
                // Taken through the common path for the counters and the
                // (empty-scope) steer rule.
                self.control.release(LockKind::RestrictMode);
                self.take_lock(
                    LockKind::RestrictMode,
                    scope_of(LockKind::RestrictMode),
                    LockRelease::Explicit,
                );
            }
            Some(false) => bump(
                &mut self.control_stats.locks_released,
                lock_name(LockKind::RestrictMode),
            ),
            None => {}
        }
    }

    pub(crate) fn commandable(&self, id: EntityId) -> bool {
        self.script
            .as_ref()
            .and_then(|s| s.objects.get(&id))
            .is_none_or(|o| o.commandable)
    }

    /// The actor checks of ADR-0014 decision 3, in order: exists, party,
    /// leader (when `needs_leader`), commandable, context, locks. `full`
    /// false stops after the leader check (a `Steer` with `Stop`).
    pub(crate) fn check_actor(
        &self,
        actor: EntityId,
        needs_leader: bool,
        class: Option<cotoroid_protocol::CommandClass>,
        full: bool,
    ) -> Result<(), RejectReason> {
        if !self.entities.contains_key(&actor) {
            return Err(RejectReason::UnknownEntity);
        }
        if !self.control.in_party(actor) {
            return Err(RejectReason::NotInParty);
        }
        if needs_leader && self.control.leader() != Some(actor) {
            return Err(RejectReason::NotLeader);
        }
        if !full {
            return Ok(());
        }
        // A dead actor is commanded by nobody (ADR-0022 amends ADR-0014
        // decision 3 with this step).
        if self.is_dead(actor) {
            return Err(RejectReason::ActorDead);
        }
        if !self.commandable(actor) {
            return Err(RejectReason::NotCommandable);
        }
        self.control.check_class(class)
    }

    /// Validates one command completely, without changing anything.
    fn validate(&self, body: &CoreCommand) -> Result<Plan, RejectReason> {
        match body {
            CoreCommand::Wait => Ok(Plan::Nothing),
            CoreCommand::MoveIntent { entity, target } => {
                self.check_actor(*entity, false, body.class(), true)?;
                let planned = self.plan_move(*entity, *target)?;
                Ok(Plan::Move {
                    entity: *entity,
                    planned,
                })
            }
            CoreCommand::Steer {
                actor,
                heading,
                gait,
            } => {
                // Ending one's own steer never adds movement, so `Stop` is
                // refused only for an actor the player does not lead
                // (ADR-0015 amendment 1).
                let full = *gait != Gait::Stop;
                self.check_actor(*actor, true, body.class(), full)?;
                let kind = self.entities.get(actor).map(|e| e.kind);
                if full && !kind.is_some_and(movable) {
                    return Err(RejectReason::NotMovable);
                }
                Ok(Plan::Steer {
                    actor: *actor,
                    heading: *heading,
                    gait: *gait,
                })
            }
            CoreCommand::SelectReply { actor, .. }
            | CoreCommand::SkipNode { actor, .. }
            | CoreCommand::AbortConversation { actor } => {
                // Exists, party, leader (ADR-0014 decision 3, steps 1-3);
                // dialogue commands do not touch the queue or movement, so
                // the commandable flag does not apply (step 4).
                self.check_actor(*actor, true, body.class(), false)?;
                self.validate_dialogue(body).map(Plan::Dialogue)
            }
            CoreCommand::ClearOrders { actor, action } => {
                self.check_actor(*actor, false, None, false)?;
                Ok(Plan::ClearOrders(*actor, *action))
            }
            CoreCommand::Interact {
                actor,
                target,
                queue,
            } => {
                if matches!(queue, QueueMode::Order | QueueMode::Free) {
                    return Err(RejectReason::UnsupportedCommand);
                }
                self.validate_interact(*actor, *target)?;
                Ok(Plan::Interact(crate::interact::InteractPlan {
                    actor: *actor,
                    target: *target,
                    queue: *queue,
                    action: ActionId(0),
                }))
            }
            CoreCommand::Attack {
                actor,
                target,
                queue,
            } => {
                if *queue == QueueMode::Free {
                    return Err(RejectReason::UnsupportedCommand);
                }
                self.validate_attack(*actor, *target)?;
                Ok(Plan::Attack(crate::combat::AttackPlan {
                    actor: *actor,
                    target: *target,
                    queue: *queue,
                    action: ActionId(0),
                    mode: None,
                }))
            }
            // (66a, ADR-0022 amendment 12) `Attack` with a mode for its first
            // round: the `Attack` checks, then the mode's.
            CoreCommand::ModeAttack {
                actor,
                target,
                mode,
                queue,
            } => {
                if *queue == QueueMode::Free {
                    return Err(RejectReason::UnsupportedCommand);
                }
                self.validate_attack(*actor, *target)?;
                let mode = self.validate_mode(*actor, *mode)?;
                Ok(Plan::Attack(crate::combat::AttackPlan {
                    actor: *actor,
                    target: *target,
                    queue: *queue,
                    action: ActionId(0),
                    mode: Some(mode),
                }))
            }
            CoreCommand::SetStealth { actor, enabled } => {
                self.validate_set_stealth(*actor, *enabled)?;
                Ok(Plan::Stealth(*actor, *enabled))
            }
            CoreCommand::SetLeader { actor } => {
                self.validate_set_leader(*actor)?;
                Ok(Plan::SetLeader(*actor))
            }
            CoreCommand::UseItem { .. }
            | CoreCommand::UseItemAt { .. }
            | CoreCommand::CastPower { .. }
            | CoreCommand::UseSkill { .. }
            | CoreCommand::DisarmTrap { .. }
            | CoreCommand::RecoverTrap { .. }
            | CoreCommand::SetTrap { .. }
            | CoreCommand::AttachMine { .. }
            | CoreCommand::Security { .. }
            | CoreCommand::Bash { .. } => self.validate_player_action(body).map(Plan::Player),
            #[allow(unreachable_patterns)]
            _ => Err(RejectReason::UnsupportedCommand),
        }
    }

    fn apply_plan(&mut self, id: CommandId, plan: Plan) {
        // (ADR-0022 amendment 31) What a command queues on its actor is the
        // player's: the actions of that actor numbered from the command's own.
        let ordered = match &plan {
            Plan::Interact(p) => Some((p.actor, p.action)),
            Plan::Attack(p) => Some((p.actor, p.action)),
            Plan::Player(p) => Some((p.actor, p.action)),
            _ => None,
        };
        self.apply_plan_inner(id, plan);
        if let Some((actor, first)) = ordered
            && let Some(o) = self.script.as_mut().and_then(|s| s.objects.get_mut(&actor))
        {
            for q in o.actions.iter_mut().filter(|q| q.id >= first) {
                q.user = true;
            }
        }
    }

    fn apply_plan_inner(&mut self, id: CommandId, plan: Plan) {
        match plan {
            Plan::Nothing => {}
            Plan::ClearOrders(actor, Some(action)) => self.drop_order(actor, action),
            Plan::ClearOrders(actor, None) => {
                self.drop_orders(actor, cotoroid_protocol::OrderDropReason::ClearOrders);
            }
            Plan::Dialogue(input) => self.apply_dialogue_input(input),
            Plan::Interact(plan) => self.apply_interact(id, plan),
            Plan::Attack(plan) => self.apply_attack(id, plan),
            Plan::Player(plan) => self.apply_player_action(id, plan),
            Plan::Stealth(actor, enabled) => {
                self.set_stealth(actor, enabled, cotoroid_protocol::StealthCause::Command);
            }
            Plan::SetLeader(actor) => {
                let _ = self.party_set_leader(actor, cotoroid_protocol::LeaderCause::Command);
            }
            Plan::Move { entity, planned } => {
                // A frontend command replaces what the entity was doing; the
                // queue is cleared only now, after validation (ADR-0013
                // decision 3). A tool
                // command: it ends a committed round too (ADR-0022).
                self.drop_orders(entity, cotoroid_protocol::OrderDropReason::MoveIntent);
                self.cancel_interactions(entity, cotoroid_protocol::CancelCause::MoveIntent);
                self.report_attacks(
                    entity,
                    cotoroid_protocol::AttackEndReason::Cancelled(
                        cotoroid_protocol::CancelCause::MoveIntent,
                    ),
                    |_| true,
                );
                self.debug_actions_cleared(
                    cotoroid_protocol::ScriptObject::Entity(entity),
                    "player_move",
                    |_| true,
                );
                if let Some(obj) = self
                    .script
                    .as_mut()
                    .and_then(|s| s.objects.get_mut(&entity))
                {
                    obj.actions.clear();
                }
                self.begin_move(
                    entity,
                    planned,
                    MoveCause::Player(id),
                    SteerStopReason::MoveIntent,
                );
            }
            Plan::Steer {
                actor,
                gait: Gait::Stop,
                ..
            } => {
                if self
                    .entities
                    .get(&actor)
                    .is_some_and(|e| e.locomotion.is_steer())
                {
                    self.replace_locomotion(actor, Locomotion::Idle, None);
                }
                // A steer waiting for a committed round is withdrawn.
                self.drop_deferred_steer(actor);
            }
            Plan::Steer {
                actor,
                heading,
                gait,
            } => {
                self.drop_orders(actor, cotoroid_protocol::OrderDropReason::Steer);
                // A committed round keeps the steer waiting.
                if self.suppress_steer(actor, heading, gait) {
                    return;
                }
                // Interactions are not committed: a steer cancels them all.
                self.cancel_interactions(actor, cotoroid_protocol::CancelCause::Steer);
                self.report_attacks(
                    actor,
                    cotoroid_protocol::AttackEndReason::Cancelled(
                        cotoroid_protocol::CancelCause::Steer,
                    ),
                    steer_cancels,
                );
                self.debug_actions_cleared(
                    cotoroid_protocol::ScriptObject::Entity(actor),
                    "steer",
                    steer_cancels,
                );
                if let Some(state) = self.script.as_mut()
                    && let Some(obj) = state.objects.get_mut(&actor)
                {
                    let before = obj.actions.len();
                    obj.actions.retain(|a| !steer_cancels(a));
                    let cancelled = before - obj.actions.len();
                    state.stats.actions_cancelled_by_steer += cancelled as u64;
                }
                self.replace_locomotion(actor, Locomotion::Steer { heading, gait }, None);
            }
        }
    }

    /// Applies commands without advancing time (ADR-0013 decision 6, built
    /// with combat, ADR-0022): phase 1 only, at the current tick. A frontend
    /// calls it instead of [`World::step`] while the game is paused. A
    /// command outside the paused-command table
    /// ([`CoreCommand::admissible_while_paused`]: the queueing commands in
    /// both queue modes, ADR-0013 amendment 2) is refused with `NotWhilePaused`, atomically, and the
    /// others are validated and applied as in a step. For command lists
    /// `a` (all admissible) and `b`, `apply(a)` then `step(b)` leaves
    /// the state `step(a ++ b)` leaves; only the tick stamps of `a`'s
    /// results differ (`paused_apply_then_step_equals_one_step`), and
    /// `ItemsChanged`, which `apply` reports for its own changes at once,
    /// so it comes earlier and may be split in two (the same holders,
    /// ADR-0025 amendment 17).
    pub fn apply(&mut self, commands: &[Command]) -> (Vec<CoreEvent>, WorldSnapshot) {
        self.out.clear();
        // What changed outside a step (a load, a restore) is not reported.
        self.items.store.take_changed();
        let tick = self.tick;
        let mut admissible = Vec::new();
        let mut refused = Vec::new();
        for (i, c) in commands.iter().enumerate() {
            if c.body.admissible_while_paused() {
                admissible.push(c.clone());
            } else {
                refused.push(i);
            }
        }
        if refused.is_empty() {
            self.command_phase(commands, true);
        } else {
            // Results stay in submission order: refused commands report
            // `NotWhilePaused` where they stand, the rest are validated and
            // applied together after the results, as in a step.
            let mut events = Vec::new();
            self.command_phase(&admissible, true);
            let mut results: std::collections::VecDeque<CoreEvent> = self
                .out
                .iter()
                .filter(|e| matches!(e, CoreEvent::CommandResult { .. }))
                .cloned()
                .collect();
            let rest: Vec<CoreEvent> = self
                .out
                .drain(..)
                .filter(|e| !matches!(e, CoreEvent::CommandResult { .. }))
                .collect();
            for (i, c) in commands.iter().enumerate() {
                if refused.contains(&i) {
                    bump(
                        &mut self.control_stats.results,
                        &format!("rejected:{}", reject_name(RejectReason::NotWhilePaused)),
                    );
                    events.push(CoreEvent::CommandResult {
                        tick,
                        id: c.id,
                        outcome: CommandOutcome::Rejected(RejectReason::NotWhilePaused),
                    });
                } else if let Some(r) = results.pop_front() {
                    events.push(r);
                }
            }
            events.extend(rest);
            self.out = events;
        }
        self.items_changed_phase();
        // (ADR-0059) What the debug section records.
        self.debug_observe(commands);
        (std::mem::take(&mut self.out), self.snapshot())
    }

    /// Runs `f` as of the tick about to run, which is where a free item
    /// given through `apply` belongs (ADR-0047): what it stamps, the
    /// expiry of an effect and the next free item alike, is what the same
    /// command stamps in the next step, so `apply(a); step(b)` stays
    /// `step(a ++ b)`. Its script gets a whole tick's instruction budget, as
    /// a command phase has.
    fn as_of_next_tick<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let tick = self.tick;
        self.tick = Tick(tick.0.saturating_add(1));
        if let Some(state) = self.script.as_mut() {
            state.tick_instructions = 0;
        }
        let result = f(self);
        self.tick = tick;
        result
    }

    /// What one batch of commands has done to the limits a later command of
    /// the batch is held to, so that a batch reads as the commands one by
    /// one: the order lists' lengths and who has used a free item. The limit
    /// refusals of ADR-0047 are made here.
    fn batch_limits(
        &self,
        plan: Result<Plan, RejectReason>,
        orders: &mut BTreeMap<EntityId, usize>,
        free: &mut std::collections::BTreeSet<EntityId>,
    ) -> Result<Plan, RejectReason> {
        let plan = plan?;
        let mut count = |actor: EntityId| -> Result<(), RejectReason> {
            let n = orders
                .entry(actor)
                .or_insert_with(|| self.order_count(actor));
            if *n >= crate::combat::MAX_ORDERS {
                return Err(RejectReason::OrdersFull);
            }
            *n += 1;
            Ok(())
        };
        match &plan {
            Plan::Attack(p) if p.queue == QueueMode::Order => count(p.actor)?,
            Plan::Player(p) if p.queue == QueueMode::Order => count(p.actor)?,
            Plan::Player(p) if p.queue == QueueMode::Free => {
                if self.in_combat(p.actor) && !free.insert(p.actor) {
                    return Err(RejectReason::CannotUse(
                        cotoroid_protocol::UseRefusal::ItemThisRound,
                    ));
                }
            }
            Plan::Player(p) if p.queue == QueueMode::Replace => {
                orders.insert(p.actor, 0);
            }
            Plan::Interact(p) if p.queue == QueueMode::Replace => {
                orders.insert(p.actor, 0);
            }
            Plan::ClearOrders(actor, None) => {
                orders.insert(*actor, 0);
            }
            Plan::ClearOrders(actor, Some(action)) if self.has_order(*actor, *action) => {
                let n = orders
                    .entry(*actor)
                    .or_insert_with(|| self.order_count(*actor));
                *n = n.saturating_sub(1);
            }
            Plan::Move { entity, .. } => {
                orders.insert(*entity, 0);
            }
            Plan::Steer { actor, gait, .. } if *gait != Gait::Stop => {
                orders.insert(*actor, 0);
            }
            _ => {}
        }
        Ok(plan)
    }

    /// Phase 1: lock expiry, validation, results, then the accepted commands.
    /// `paused`: called by `apply`, between ticks.
    fn command_phase(&mut self, commands: &[Command], paused: bool) {
        let tick = self.tick;
        for kind in self.control.expire(tick.0) {
            bump(&mut self.control_stats.locks_released, lock_name(kind));
        }
        // The item commands (protocol v9) are validated and applied one by
        // one, in submission order, so a command sees what an earlier one of
        // the batch moved; their events are held back until the results are
        // out (ADR-0025 amendment 1, `items/commands.rs`).
        let mut plans: Vec<Result<Plan, RejectReason>> = Vec::with_capacity(commands.len());
        let mut batch_orders: BTreeMap<EntityId, usize> = BTreeMap::new();
        let mut batch_free = std::collections::BTreeSet::new();
        for c in commands {
            plans.push(if crate::items::commands::is_item_command(&c.body) {
                self.run_item_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::stores::commands::is_store_command(&c.body) {
                // (v19) Buy, Sell and CloseStore (ADR-0037), in submission order
                // with the item commands.
                self.run_store_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::levelup::is_level_command(&c.body) {
                self.run_level_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::party::is_screen_command(&c.body) {
                // (v11) The party selection screen (ADR-0027 amendment 1).
                self.run_screen_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::items::upgrades::is_upgrade_command(&c.body) {
                // (v30) The workbench (ADR-0030 amendment 5).
                self.run_upgrade_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::minigame::is_swoop_command(&c.body) {
                // (v46) The swoop upgrade screen (ADR-0066).
                self.run_swoop_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::items::crafting::is_craft_command(&c.body) {
                // (v44) KotOR II item creation and breakdown (ADR-0065).
                self.run_craft_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::galaxy::is_galaxy_command(&c.body) {
                // (v25) The galaxy map (ADR-0040).
                self.run_galaxy_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::transit::is_transit_command(&c.body) {
                // The map screen's return button (ADR-0048 amendment 1).
                self.run_transit_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::pazaak::is_pazaak_command(&c.body) {
                // (v30) Pazaak (ADR-0043).
                self.run_pazaak_command(&c.body).map(|()| Plan::Nothing)
            } else if crate::minigame::is_minigame_command(&c.body) {
                // (v36) The real minigames (ADR-0049).
                self.run_minigame_command(&c.body).map(|()| Plan::Nothing)
            } else if let CoreCommand::SetDifficulty { difficulty } = &c.body {
                // Acts at once; accepted whatever the context.
                self.settings.difficulty = *difficulty;
                Ok(Plan::Nothing)
            } else if let CoreCommand::SetPartyTactics { tactics } = &c.body {
                // (ADR-0056) Acts at once; accepted whatever the context.
                self.settings.party_tactics = *tactics;
                Ok(Plan::Nothing)
            } else if let CoreCommand::SetPartyStance { member, stance } = &c.body {
                // (ADR-0056 decision 13) Acts at once.
                self.set_party_stance(*member, *stance)
                    .map(|()| Plan::Nothing)
            } else if let CoreCommand::SetSlotStance { npc, stance } = &c.body {
                // (ADR-0056 decision 14) Acts at once.
                self.set_slot_stance(*npc, *stance).map(|()| Plan::Nothing)
            } else if let CoreCommand::SetEnemyTactics { tactics } = &c.body {
                // (ADR-0056 decision 13) Acts at once; accepted whatever the context.
                self.settings.enemy_tactics = *tactics;
                Ok(Plan::Nothing)
            } else if let CoreCommand::SetForm { creature, form } = &c.body {
                // (v46, ADR-0066) Acts at once; accepted whatever the context.
                self.command_set_form(*creature, *form)
                    .map(|()| Plan::Nothing)
            } else if let CoreCommand::SetCompanionItems { items } = &c.body {
                // (ADR-0056 decision 17) Acts at once; accepted whatever the
                // context.
                self.settings.companion_items = *items;
                Ok(Plan::Nothing)
            } else if crate::survival::is_rest_command(&c.body) {
                // (v31) Rest (ADR-0027 amendment 8).
                self.run_rest_command(&c.body).map(|()| Plan::Nothing)
            } else if paused && is_free_item(&c.body) {
                self.as_of_next_tick(|w| {
                    let plan = w.validate(&c.body);
                    w.batch_limits(plan, &mut batch_orders, &mut batch_free)
                })
            } else {
                let plan = self.validate(&c.body);
                self.batch_limits(plan, &mut batch_orders, &mut batch_free)
            });
        }
        let item_events = std::mem::take(&mut self.out);
        // Only the first accepted dialogue command of a batch acts on the
        // node; later ones are stale (ADR-0018 decision 4).
        let mut dialogue_taken = false;
        for plan in &mut plans {
            if matches!(plan, Ok(Plan::Dialogue(_))) {
                if dialogue_taken {
                    *plan = Err(RejectReason::StaleNode);
                }
                dialogue_taken = true;
            }
        }
        // Supersession (ADR-0013 decision 5): the last accepted steer per
        // actor applies.
        let mut last_steer: BTreeMap<EntityId, usize> = BTreeMap::new();
        for (i, plan) in plans.iter().enumerate() {
            if let Ok(Plan::Steer { actor, .. }) = plan {
                last_steer.insert(*actor, i);
            }
        }
        let mut accepted = Vec::new();
        for (i, (command, plan)) in commands.iter().zip(plans).enumerate() {
            let outcome = match plan {
                Err(reason) => {
                    bump(
                        &mut self.control_stats.results,
                        &format!("rejected:{}", reject_name(reason)),
                    );
                    CommandOutcome::Rejected(reason)
                }
                Ok(Plan::Steer { actor, .. }) if last_steer.get(&actor) != Some(&i) => {
                    bump(&mut self.control_stats.results, "superseded");
                    CommandOutcome::Superseded
                }
                Ok(mut plan) => {
                    bump(&mut self.control_stats.results, "accepted");
                    // A command that queues an action names it in its
                    // result (ADR-0013 decision 2, ADR-0020).
                    let action = match &mut plan {
                        Plan::Interact(p) => {
                            p.action = self.next_action_id();
                            Some(p.action)
                        }
                        Plan::Attack(p) => {
                            p.action = self.next_action_id();
                            Some(p.action)
                        }
                        Plan::Player(p) => {
                            p.action = self.next_action_id();
                            Some(p.action)
                        }
                        _ => None,
                    };
                    accepted.push((command.id, plan));
                    CommandOutcome::Accepted { action }
                }
            };
            self.out.push(CoreEvent::CommandResult {
                tick,
                id: command.id,
                outcome,
            });
        }
        self.out.extend(item_events);
        for (id, plan) in accepted {
            let free = matches!(&plan, Plan::Player(p) if p.queue == QueueMode::Free);
            if paused && free {
                self.as_of_next_tick(|w| w.apply_plan(id, plan));
            } else {
                self.apply_plan(id, plan);
            }
        }
    }

    /// Phase 3: every moving entity, in handle order. On a world with
    /// blockers (ADR-0015 amendment 4) each step is also tested against the
    /// closed doors, the placeables and the creature bodies; an entity that
    /// moved is seen at its new place by the entities after it.
    fn movement_phase(&mut self) {
        let tick = self.tick;
        let module = self.module.clone();
        let walkmesh = module.as_deref().map(|m| &m.walkmesh);
        let turn_rate = self.steer_turn_units;
        let index = self.blocking.index.clone();
        let anyone_moving = self
            .entities
            .values()
            .any(|e| !matches!(e.locomotion, Locomotion::Idle) || e.wander_radius_mm.is_some());
        let mut context = match (&index, walkmesh) {
            (Some(index), Some(_)) if anyone_moving => {
                let ctx = self.blocking_context(index);
                self.blocking.stats.max_bodies = self.blocking.stats.max_bodies.max(ctx.1.len());
                Some(ctx)
            }
            _ => None,
        };
        // Closed doors that stopped a mover this tick, to be opened after the
        // phase when they may be (ADR-0015 amendment 4).
        let mut opens: Vec<(EntityId, EntityId)> = Vec::new();
        let leader = self.control.leader();
        // The leader's place at the start of the phase: the follow speed scale
        // reads it, so the order of iteration does not matter.
        let leader_start = leader
            .and_then(|l| self.entities.get(&l))
            .map(|e| e.position);
        // The bodies the party leader walks through when its walk is held: its
        // party and every creature that neither side is hostile to (ADR-0015
        // amendment 9). A companion that
        // follows it walks through the same bodies (amendment 28). Only a
        // moving leader or follower needs the list.
        let follows = |e: &Entity| e.locomotion.cause() == Some(MoveCause::Follow);
        let (party_pass, party_len): (Vec<EntityId>, usize) = match (leader, &context) {
            (Some(l), Some((_, bodies)))
                if self
                    .entities
                    .get(&l)
                    .is_some_and(|e| !matches!(e.locomotion, Locomotion::Idle))
                    || self.entities.values().any(follows) =>
            {
                let party = self.control.party();
                let mut pass: Vec<EntityId> = party.to_vec();
                for b in bodies {
                    if b.id != l
                        && !party.contains(&b.id)
                        && crate::faction::hostility(self, l, b.id)
                            != crate::faction::Hostility::Hostile
                        && crate::faction::hostility(self, b.id, l)
                            != crate::faction::Hostility::Hostile
                    {
                        pass.push(b.id);
                    }
                }
                (pass, party.len())
            }
            _ => (Vec::new(), 0),
        };
        let party: &[EntityId] = &party_pass;
        let mut leader_stalled = false;
        // Followers whose walk to the leader gave up against a door
        // (ADR-0015 amendment 8).
        let mut stuck: Vec<(EntityId, EntityId, BlockerKind)> = Vec::new();
        // Walkers that bumped into a creature (ADR-0015 amendment 32).
        let mut bumps: Vec<(EntityId, EntityId, bool)> = Vec::new();
        // Walkers that look for creatures on the next stretch of their path.
        let mut looks: Vec<EntityId> = Vec::new();
        let immobile = Arc::clone(&self.objects.immobile);
        let rules = self.rules.clone();
        for (id, entity) in &mut self.entities {
            if matches!(entity.locomotion, Locomotion::Idle)
                && let Some(radius) = entity.wander_radius_mm
            {
                let target = draw_position(&mut self.rng, radius, entity.position.z_mm);
                entity.locomotion = Locomotion::Path {
                    corners: vec![target],
                    goal: target,
                    cause: MoveCause::Wander,
                    walk: false,
                };
            }
            // A body does not move, whatever gave it a path (ADR-0022
            // amendment 30), nor does an immobile creature (ADR-0015
            // amendment 15).
            if entity
                .sheet
                .as_ref()
                .is_some_and(|s| s.is_dead() || immobile.contains(&i64::from(s.appearance)))
            {
                entity.locomotion = Locomotion::Idle;
                entity.ramp_ticks = 0;
                continue;
            }
            // A state effect holds the creature still; speed effects scale its
            // speeds (ADR-0026).
            if self.effects.holds(*id) || self.rise.is_rising(*id) {
                entity.ramp_ticks = 0;
                continue;
            }
            // The start-up ramp: a creature that moves without a stop rises
            // linearly to its full speed over `START_UP_RAMP_TICKS` ticks
            // (provisional, our design). Idle, held and arrived
            // creatures start again from rest.
            let ramp = entity.ramp_ticks;
            entity.ramp_ticks = if matches!(entity.locomotion, Locomotion::Idle) {
                0
            } else {
                ramp.saturating_add(1).min(START_UP_RAMP_TICKS)
            };
            let run = ramped_speed(
                self.effects.scaled_run_speed(*id, entity.speed_mm_per_tick),
                ramp,
            );
            let walk = ramped_speed(
                self.effects.scaled_walk_speed(*id, entity.walk_mm_per_tick),
                ramp,
            );
            // A follower scales its run by its distance to the leader
            // after the effects scaling and before the
            // stealth cap, so the cap below still wins.
            let run = match (leader_start, entity.locomotion.cause()) {
                (Some(at), Some(MoveCause::Follow)) if leader != Some(*id) => {
                    crate::party::follow_scaled_speed(run, entity.position, at)
                }
                _ => run,
            };
            // Stealth mode: no running faster than the walk.
            let run = if walk > 0 && self.stealth.active.contains(id) {
                run.min(walk)
            } else {
                run
            };
            let from = entity.position;
            // The personal space the body keeps from the edges of the floor,
            // the placeables and the closed doors (ADR-0015 amendments 24, 26).
            let room = match (&rules, entity.sheet.as_ref()) {
                (Some(rules), Some(sheet)) => {
                    crate::placement::walking_room_mm(rules, sheet.appearance)
                }
                _ => 0,
            };
            let gate = match (&index, &context) {
                (Some(index), Some((active, bodies)))
                    if !matches!(entity.locomotion, Locomotion::Idle) =>
                {
                    let gate = Blockers::new(index, active, bodies, *id)
                        .with_room(room)
                        .with_handed(entity.progress.handed);
                    // The party leader walks through a party member that
                    // holds it (ADR-0015 amendment 7).
                    Some(if leader == Some(*id) {
                        // A steered walk has the player holding the key
                        // toward the spot now: it yields sooner than a path.
                        let yield_after = if matches!(entity.locomotion, Locomotion::Steer { .. }) {
                            STEER_YIELD_TICKS
                        } else {
                            PARTY_YIELD_TICKS
                        };
                        let stalled = entity.progress.stalled_ticks() >= yield_after;
                        leader_stalled = stalled;
                        if stalled && party_len > 1 {
                            self.blocking.stats.party_passes += 1;
                        }
                        if stalled && party.len() > party_len.max(1) {
                            self.blocking.stats.npc_passes += 1;
                        }
                        gate.with_party_pass(party, stalled)
                    } else if follows(entity) {
                        // (Amendment 28) A companion held on its way to the
                        // leader goes through what the leader would.
                        let stalled = entity.progress.stalled_ticks() >= PARTY_YIELD_TICKS;
                        if stalled {
                            self.blocking.stats.follower_passes += 1;
                        }
                        gate.with_party_pass(party, stalled)
                    } else {
                        gate
                    })
                }
                _ => None,
            };
            let following = follows(entity);
            let mut gave_up = false;
            let mut blocked_by: Option<(EntityId, BlockerKind)> = None;
            let (to, arrived) = match &mut entity.locomotion {
                Locomotion::Idle => continue,
                Locomotion::Path {
                    corners,
                    goal,
                    walk: walked_path,
                    ..
                } => {
                    // A scripted walk (`bRun` false) goes at the walk rate.
                    let pace = if *walked_path && walk > 0 { walk } else { run };
                    let goal = *goal;
                    let to = match walkmesh {
                        Some(mesh) => {
                            let next = corners.first().copied();
                            let stalled = entity.progress.stalled_ticks();
                            let gate = gate.map(|g| g.squeezing(from, next, stalled));
                            let walked = walk_path_gated(from, corners, pace, mesh, gate.as_ref());
                            if let Some(hit) = &walked.blocked {
                                self.blocking.stats.record(hit, walked.slid);
                                self.blocking.note(*id, hit);
                                blocked_by = Some((hit.by, hit.kind));
                                if hit.kind == BlockerKind::Door && hit.contact {
                                    opens.push((*id, hit.by));
                                }
                            }
                            if gate.is_some() {
                                if following {
                                    entity.progress.keep_stall(goal);
                                }
                                let distance = corners.first().map_or(0, |c| {
                                    let dx = i128::from(c.x_mm) - i128::from(walked.pos.x_mm);
                                    let dy = i128::from(c.y_mm) - i128::from(walked.pos.y_mm);
                                    dx * dx + dy * dy
                                });
                                let stalled = entity.progress.tick(
                                    goal,
                                    corners.len(),
                                    distance,
                                    walked.blocked.is_some(),
                                );
                                if stalled > 0 {
                                    self.blocking.stats.path_wait_ticks += 1;
                                }
                                if pace <= 0 {
                                    entity.progress.rest();
                                }
                                gave_up = stalled >= GIVE_UP_TICKS
                                    || entity.progress.idle_ticks() >= NO_PROGRESS_TICKS;
                                let creature =
                                    blocked_by.filter(|(_, kind)| *kind == BlockerKind::Creature);
                                if entity.progress.bump(creature.is_some(), walked.slid)
                                    && let Some((by, _)) = creature
                                {
                                    // One it will walk through does not end
                                    // the walk: it waits for that.
                                    let waits = gate.is_some_and(|g| g.will_pass(by));
                                    if entity.progress.bumped_out() && !waits {
                                        self.blocking.stats.bumped_out += 1;
                                        gave_up = true;
                                        // Following goes on with a new plan,
                                        // which starts its own count.
                                        if following {
                                            entity.progress = Progress::default();
                                        }
                                    } else {
                                        bumps.push((*id, by, waits));
                                    }
                                }
                                if walked.handed != 0 {
                                    entity.progress.handed = walked.handed;
                                }
                            }
                            let kept = from_mm3(mesh.keep_path_clear(
                                to_mm3(from),
                                to_mm3(walked.pos),
                                corners.first().copied().map(to_mm3),
                                room,
                                pace,
                            ));
                            let meets = |g: &Blockers<'_>| g.hit(walked.pos, kept).is_some();
                            if kept == walked.pos {
                                walked.pos
                            } else if half_the_way(from, walked.pos, kept) {
                                if gate.as_ref().is_some_and(meets) {
                                    walked.pos
                                } else {
                                    kept
                                }
                            } else if walked.blocked.is_some() {
                                // The way past the blocker runs into a wall:
                                // the body waits, or it is pushed to and fro
                                // between the two.
                                from
                            } else {
                                // A gap the path leads through and the body
                                // does not fit: no wall ends a path.
                                walked.pos
                            }
                        }
                        None => step_toward(from, goal, pace),
                    };
                    if to != from
                        && let Some(facing) =
                            facing_from_direction(to.x_mm - from.x_mm, to.y_mm - from.y_mm)
                    {
                        entity.facing = facing;
                    }
                    (to, to == goal)
                }
                Locomotion::Steer { heading, gait } => {
                    let speed = if *gait == Gait::Walk { walk } else { run };
                    // The step follows the heading from the first tick; only
                    // the facing lags (ADR-0015 decision 3), so no position
                    // depends on the turn rate.
                    let step = heading_step(*heading, speed);
                    let resolved = match (walkmesh, gate.as_ref()) {
                        (Some(mesh), Some(gate)) => resolve_steer(mesh, gate, from, step),
                        _ => steer_step(walkmesh, from, step)
                            .map(|(to, blocks)| (to, blocks, StepFate::Free)),
                    };
                    let resolved = resolved.map(|(to, blocks, fate)| match walkmesh {
                        Some(mesh) if room > 0 => {
                            let kept = steer_clear(mesh, gate.as_ref(), from, to, room, speed);
                            (kept, if kept == to { blocks } else { blocks.max(1) }, fate)
                        }
                        _ => (to, blocks, fate),
                    });
                    let to = match resolved {
                        Some((to, blocks, fate)) => {
                            // Held: a creature stopped the step, or bent it so
                            // that it went less than half its length forward.
                            let held = match &fate {
                                StepFate::Free => false,
                                StepFate::Slid(hit) | StepFate::Held(hit) => {
                                    let forward = i128::from(to.x_mm - from.x_mm)
                                        * i128::from(step.0)
                                        + i128::from(to.y_mm - from.y_mm) * i128::from(step.1);
                                    let full = i128::from(step.0) * i128::from(step.0)
                                        + i128::from(step.1) * i128::from(step.1);
                                    hit.kind == BlockerKind::Creature && forward * 2 < full
                                }
                            };
                            entity.progress.steer_tick(held);
                            match fate {
                                StepFate::Free => {
                                    if blocks > 0 {
                                        self.control_stats.steer_slides += 1;
                                    }
                                    if blocks > 1 {
                                        self.control_stats.steer_second_blocks += 1;
                                    }
                                }
                                StepFate::Slid(hit) => {
                                    self.blocking.stats.record(&hit, true);
                                    self.blocking.note(*id, &hit);
                                    if hit.kind == BlockerKind::Door && hit.contact {
                                        opens.push((*id, hit.by));
                                    }
                                }
                                StepFate::Held(hit) => {
                                    self.blocking.stats.record(&hit, false);
                                    self.blocking.note(*id, &hit);
                                    self.blocking.stats.steer_held += 1;
                                    if hit.kind == BlockerKind::Door && hit.contact {
                                        opens.push((*id, hit.by));
                                    }
                                }
                            }
                            to
                        }
                        None => {
                            self.control_stats.steer_off_mesh_ticks += 1;
                            from
                        }
                    };
                    entity.facing = turn_toward(entity.facing, *heading, turn_rate);
                    (to, false)
                }
            };
            if to != from {
                if matches!(entity.locomotion, Locomotion::Path { .. })
                    && (tick.0 + u64::from(id.index))
                        .is_multiple_of(crate::detour::LOOK_AGAIN_TICKS)
                {
                    looks.push(*id);
                }
                entity.position = to;
                if let Some((_, bodies)) = context.as_mut()
                    && let Ok(i) = bodies.binary_search_by_key(id, |b| b.id)
                {
                    bodies[i].at = [to.x_mm, to.y_mm];
                }
                self.out.push(CoreEvent::EntityMoved {
                    tick,
                    entity: *id,
                    from,
                    to,
                });
            }
            if arrived {
                let cause = entity.locomotion.cause();
                entity.arrived = cause;
                entity.ramp_ticks = 0;
                entity.locomotion = Locomotion::Idle;
                // A party member that finished following the leader reports
                // nothing (ADR-0027: the follow default is not an order).
                if cause != Some(MoveCause::Follow) {
                    self.out
                        .push(CoreEvent::TargetReached { tick, entity: *id });
                }
            } else if gave_up {
                // Held by a blocker for too long: the path ends unreached
                // (no `TargetReached`); the action that planned it sees its
                // path gone.
                entity.gave_up = entity.locomotion.cause();
                if entity.locomotion.cause() == Some(MoveCause::Follow)
                    && let Some((by, kind)) = blocked_by
                {
                    stuck.push((*id, by, kind));
                }
                entity.locomotion = Locomotion::Idle;
                self.blocking.stats.path_give_ups += 1;
            }
        }
        self.update_passing(
            leader_stalled,
            context.as_ref().map(|(_, bodies)| bodies.as_slice()),
        );
        for walker in looks {
            self.go_round(walker, crate::detour::BODY_CLEARANCE_MM);
        }
        for (walker, other, waits) in bumps {
            self.answer_bump(walker, other, waits);
        }
        for (mover, door) in opens {
            if self.auto_open_door(mover, door) {
                self.blocking.stats.auto_opens += 1;
            }
        }
        for (member, by, kind) in stuck {
            if self.holds_followers(by, kind)
                || (kind == BlockerKind::Door && self.follower_cannot_open_doors(member))
            {
                self.rejoin_leader(member);
            }
        }
    }

    /// Where the party has stood in this area, in cells of
    /// [`EXPLORED_CELL_MM`] (ADR-0048).
    #[must_use]
    pub fn explored_ground(&self) -> &BTreeSet<(i32, i32)> {
        &self.explored
    }

    /// What `SetMapPinEnabled` said of the waypoints it was called on, by tag.
    #[must_use]
    pub fn map_pin_overrides(&self) -> BTreeMap<String, bool> {
        let Some(script) = self.script.as_deref() else {
            return BTreeMap::new();
        };
        self.entities
            .iter()
            .filter(|(_, e)| e.kind == EntityKind::Waypoint)
            .filter_map(|(id, _)| script.obj(cotoroid_protocol::ScriptObject::Entity(*id)))
            .filter_map(|o| o.map_pin_enabled.map(|on| (o.tag.clone(), on)))
            .collect()
    }

    /// Records where the party stands (ADR-0048): changes nothing a script,
    /// rule or snapshot can see.
    fn explored_phase(&mut self) {
        for id in self.control.party() {
            if let Some(e) = self.entities.get(id) {
                let cell =
                    |mm: i64| i32::try_from(mm.div_euclid(EXPLORED_CELL_MM)).unwrap_or(i32::MAX);
                self.explored
                    .insert((cell(e.position.x_mm), cell(e.position.y_mm)));
            }
        }
    }

    /// Advances the world by exactly one tick.
    ///
    /// Phase 1 handles the commands (see the module docs): one
    /// `CommandResult` per command, in order, and a rejected command leaves
    /// the state unchanged. On a scripted world the action phase follows;
    /// then entities move in id order; then triggers are tested, due
    /// scripts run (ADR-0012 section 3) and the dialogue phase runs
    /// (ADR-0018). Never panics on any input.
    pub fn step(&mut self, commands: &[Command]) -> (Vec<CoreEvent>, WorldSnapshot) {
        self.tick = Tick(self.tick.0.saturating_add(1));
        self.out.clear();
        // What changed outside a step (a load, a restore) is not reported.
        self.items.store.take_changed();
        if let Some(state) = self.script.as_mut() {
            state.tick_instructions = 0;
        }

        // Effect expiry (ADR-0026): first, before the commands.
        self.effects_phase();

        // Forced experience (level-up, test-only): before the commands.
        self.levelup_start_phase();

        // Scripts a tool forced for this tick (test-only).
        self.forced_script_phase();

        self.command_phase(commands, false);

        // A floor item that was taken leaves nothing behind (ADR-0025
        // amendment 5).
        self.floor_item_phase();

        if self.script.is_some() {
            // The player's orders (ADR-0047): the free actors' next ones.
            self.order_phase();
            self.action_phase();
        }

        // The party (ADR-0027): a dead leader hands over, and members with
        // nothing to do follow the leader. Before movement, so a follow path
        // planned now is walked now.
        self.party_phase();

        // The galaxy map (ADR-0040): the selection script of a pick, and the
        // opening of a screen that waits.
        self.galaxy_phase();
        // The workbench (ADR-0030 amendment 5): the opening of a screen that
        // waits.
        self.upgrade_phase();
        self.swoop_phase();
        // The script after the notice of an alignment shift (ADR-0027
        // amendment 45).
        self.alignment_notice_phase();

        // Pazaak (ADR-0043): the opening of a match that waits, the
        // opponent's turns, the end script.
        self.pazaak_phase();

        let leader_before = self.leader_before_move();
        // Pushed creatures on their way: before the walkers.
        self.push_flight_phase();
        self.movement_phase();
        // The leader walking through an open door that leads away (ADR-0023
        // amendment 7): a request, like a use of the door.
        self.doorway_phase(leader_before);

        self.explored_phase();

        // Perception (ADR-0024): after movement, before the trigger tests,
        // so its hooks run in this tick's script phase.
        self.perception_phase();

        if self.script.is_some() {
            self.trigger_phase();
            self.trap_phase();
            self.script_phase();
            self.dialogue_phase();
            self.presentation_phase();
            self.minigame_phase();
        }

        // The module-load tick of a world started from a save
        // is over: `GetLoadFromSaveGame` answers FALSE from now on.
        self.objects.load_from_save = false;

        // (ADR-0036) Defender combat reactions due this tick.
        self.combat_reaction_phase();

        // The automatic level-up policy (ADR-0026 amendment 1): after the
        // scripts that gave the experience.
        self.levelup_end_phase();

        // Stealth mode (67c): what this tick's events break.
        self.stealth_phase();

        // Survival (69a): the party down, regeneration, revival after the
        // fight.
        self.survival_phase();

        // Getting up: after every phase that emits a cue.
        self.rise_phase();
        self.open_loops_phase();

        // The last phase: a requested module transition (ADR-0023).
        self.transition_phase();

        self.items_changed_phase();
        // Engine structures nothing refers to are released (ADR-0012
        // amendment 24).
        self.reclaim_structures();
        // (ADR-0059) What the debug section records.
        self.debug_observe(commands);
        (std::mem::take(&mut self.out), self.snapshot())
    }

    /// The tick's last event (ADR-0025 amendment 17): the holders whose items
    /// changed in it, created, destroyed, moved, restacked or edited, by any
    /// path. Nothing when none did.
    fn items_changed_phase(&mut self) {
        let holders = self.items.store.take_changed();
        if !holders.is_empty() {
            self.out.push(CoreEvent::ItemsChanged {
                tick: self.tick,
                holders,
            });
        }
    }

    /// Whether the entity exists (a destroyed or stale handle does not).
    #[must_use]
    pub fn contains(&self, entity: EntityId) -> bool {
        self.entities.contains_key(&entity)
    }

    /// The script state, when scripts are enabled.
    #[must_use]
    pub fn scripts(&self) -> Option<&ScriptState> {
        self.script.as_deref()
    }

    /// Script counters, when scripts are enabled.
    #[must_use]
    pub fn script_stats(&self) -> Option<&ScriptStats> {
        self.script.as_deref().map(|s| &s.stats)
    }

    /// Installs script state (module loading and tests).
    pub(crate) fn set_scripts(&mut self, state: ScriptState) {
        self.script = Some(Box::new(state));
    }

    /// The current position and facing of an entity.
    #[must_use]
    pub fn placement(&self, entity: EntityId) -> Option<(Position, Facing)> {
        self.entities.get(&entity).map(|e| (e.position, e.facing))
    }
}

pub(crate) fn in_bounds(p: &Position) -> bool {
    [p.x_mm, p.y_mm, p.z_mm]
        .iter()
        .all(|c| c.unsigned_abs() <= MAX_ABS_COORD_MM.unsigned_abs())
}

/// Uniform-ish value in `[-radius, radius]`. Implemented here (not via an
/// external distribution) so results never change with a dependency upgrade.
fn draw_coord(rng: &mut ChaCha8Rng, radius: i64) -> i64 {
    let radius = radius.clamp(0, MAX_ABS_COORD_MM);
    let span = radius.unsigned_abs().saturating_mul(2).saturating_add(1);
    let offset = i64::try_from(rng.next_u64() % span).unwrap_or(0);
    offset - radius
}

fn draw_position(rng: &mut ChaCha8Rng, radius: i64, z_mm: i64) -> Position {
    let x_mm = draw_coord(rng, radius);
    let y_mm = draw_coord(rng, radius);
    Position::new(x_mm, y_mm, z_mm)
}

/// Moves `from` towards `to` by at most `speed` millimetres, clamping on
/// arrival. Pure integer maths in `i128`; coordinates are bounded by
/// [`MAX_ABS_COORD_MM`] so nothing overflows.
///
/// The distance is rounded *up* so a step is never longer than `speed` and
/// arrival is exact (`distance <= speed` snaps to `to`). Components truncate
/// towards zero; if that would stall a positive-speed mover, it advances 1 mm
/// along the dominant axis instead.
fn step_toward(from: Position, to: Position, speed: i64) -> Position {
    let dx = i128::from(to.x_mm) - i128::from(from.x_mm);
    let dy = i128::from(to.y_mm) - i128::from(from.y_mm);
    let dz = i128::from(to.z_mm) - i128::from(from.z_mm);
    let dist_sq = dx * dx + dy * dy + dz * dz;
    let floor = dist_sq.isqrt();
    let dist = if floor * floor < dist_sq {
        floor + 1
    } else {
        floor
    };
    let speed = i128::from(speed.max(0));
    if dist <= speed {
        return to;
    }
    let advance = |origin: i64, delta: i128| -> i64 {
        let moved = delta * speed / dist;
        i64::try_from(i128::from(origin) + moved).unwrap_or(origin)
    };
    let stepped = Position::new(
        advance(from.x_mm, dx),
        advance(from.y_mm, dy),
        advance(from.z_mm, dz),
    );
    if stepped != from || speed == 0 {
        return stepped;
    }
    let nudge = |origin: i64, delta: i128| -> i64 { origin + if delta > 0 { 1 } else { -1 } };
    let (ax, ay, az) = (dx.abs(), dy.abs(), dz.abs());
    if ax >= ay && ax >= az {
        Position::new(nudge(from.x_mm, dx), from.y_mm, from.z_mm)
    } else if ay >= az {
        Position::new(from.x_mm, nudge(from.y_mm, dy), from.z_mm)
    } else {
        Position::new(from.x_mm, from.y_mm, nudge(from.z_mm, dz))
    }
}

impl World {
    /// The digest of this world's geometry as it stands (the area walkmesh,
    /// the sight and blocking indexes; ADR-0031 amendment 29), and the one
    /// the module load recorded. Tests and tools.
    #[doc(hidden)]
    #[must_use]
    pub fn geometry_digests(&self) -> Option<(String, String)> {
        let module = self.module.as_ref()?;
        let empty_sight = crate::perception::SightIndex::default();
        let empty_blocking = crate::blocking::BlockingIndex::new();
        let now = crate::module::geometry_digest(
            &module.walkmesh,
            self.perception.sight.as_deref().unwrap_or(&empty_sight),
            self.blocking.index.as_deref().unwrap_or(&empty_blocking),
        );
        Some((now, module.geometry.clone()))
    }

    /// The digest of this world's item table as it stands (ADR-0031
    /// amendment 32), and the one the module load recorded. Tests and tools.
    #[doc(hidden)]
    #[must_use]
    pub fn item_table_digests(&self) -> (String, String) {
        (
            crate::items::table_digest(&self.items.stat.table),
            self.items.stat.table_digest.clone(),
        )
    }
}

/// The game a world without a profile belongs to (serde default).
const fn kotor_one() -> cotoroid_resources::GameId {
    cotoroid_resources::GameId::K1
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::CommandId;

    use super::*;

    fn cmd(body: CoreCommand) -> Command {
        Command::new(CommandId(1), body)
    }

    fn move_to(target: Position) -> Command {
        cmd(CoreCommand::MoveIntent {
            entity: SYNTHETIC_ENTITY,
            target,
        })
    }

    fn position_of(world: &World) -> Position {
        world.snapshot().entities[0].position
    }

    fn rejection(events: &[CoreEvent]) -> Option<RejectReason> {
        events.iter().find_map(|e| match e {
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(r),
                ..
            } => Some(*r),
            _ => None,
        })
    }

    #[test]
    fn new_world_is_empty_at_tick_zero() {
        let snap = World::new(1).snapshot();
        assert_eq!(snap.tick, Tick(0));
        assert_eq!(snap.protocol_version, PROTOCOL_VERSION);
        assert!(snap.entities.is_empty());
        assert_eq!(snap.control.leader, None);
    }

    #[test]
    fn synthetic_spawn_depends_on_seed() {
        let a = World::synthetic(1).snapshot();
        let b = World::synthetic(2).snapshot();
        assert_ne!(a.entities, b.entities);
        assert_eq!(a.entities, World::synthetic(1).snapshot().entities);
        assert_eq!(a.control.leader, Some(SYNTHETIC_ENTITY));
        assert_eq!(a.control.party, [SYNTHETIC_ENTITY]);
    }

    #[test]
    fn different_seeds_give_different_rng_streams() {
        assert_ne!(World::new(1).rng_probe(), World::new(2).rng_probe());
        assert_eq!(World::new(7).rng_probe(), World::new(7).rng_probe());
    }

    fn reseeded_rolls(seed: u64, reseed: Option<u64>) -> (u64, u32, [u8; 32], Vec<u32>) {
        let mut w = World::new(seed);
        if let Some(s) = reseed {
            w.reseed_dice(s);
        }
        w.combat.dice.open_next(77);
        let rolls = (0..8).map(|_| w.combat.dice.roll(20)).collect();
        (
            w.rng_probe(),
            w.script_rng_probe(),
            w.combat.dice.seed(),
            rolls,
        )
    }

    #[test]
    fn reseeding_dice_moves_every_stream_to_the_new_seed_and_is_repeatable() {
        // A fresh world reseeded is the world of the new seed.
        assert_eq!(reseeded_rolls(1, Some(2)), reseeded_rolls(2, None));
        // Two seeds diverge; the same seed reproduces.
        assert_ne!(reseeded_rolls(1, Some(2)), reseeded_rolls(1, Some(3)));
        assert_eq!(reseeded_rolls(1, Some(3)), reseeded_rolls(9, Some(3)));
    }

    #[test]
    fn reseeding_keeps_the_place_of_a_stream_already_drawn_from() {
        let mut a = World::new(1);
        a.combat.dice.open_next(5);
        a.combat.dice.roll(20);
        a.reseed_dice(4);
        let mut b = World::new(4);
        b.combat.dice.open_next(5);
        b.combat.dice.roll(20);
        // Same place under the same key: the next die agrees.
        assert_eq!(a.combat.dice.roll(100), b.combat.dice.roll(100));
    }

    #[test]
    fn rng_probe_does_not_advance_the_rng() {
        let w = World::new(5);
        assert_eq!(w.rng_probe(), w.rng_probe());
    }

    #[test]
    fn step_advances_tick_by_one() {
        let mut w = World::synthetic(3);
        let (_, snap) = w.step(&[]);
        assert_eq!(snap.tick, Tick(1));
        assert_eq!(w.tick(), Tick(1));
    }

    #[test]
    fn entity_moves_at_fixed_speed_and_clamps_on_arrival() {
        let mut w = World::synthetic(9);
        let goal = Position::new(0, 0, 0);
        w.step(&[move_to(goal)]);
        let mut events_total = Vec::new();
        for _ in 0..10_000 {
            let (events, _) = w.step(&[]);
            events_total.extend(events);
            if position_of(&w) == goal {
                break;
            }
        }
        assert_eq!(position_of(&w), goal);
        assert!(
            events_total
                .iter()
                .any(|e| matches!(e, CoreEvent::TargetReached { .. }))
        );
        let max = i128::from(SYNTHETIC_SPEED_MM_PER_TICK);
        for e in &events_total {
            if let CoreEvent::EntityMoved { from, to, .. } = e {
                let dx = i128::from(to.x_mm - from.x_mm);
                let dy = i128::from(to.y_mm - from.y_mm);
                let dz = i128::from(to.z_mm - from.z_mm);
                assert!(dx * dx + dy * dy + dz * dz <= max * max, "step too long");
            }
        }
    }

    #[test]
    fn step_toward_clamps_and_never_overshoots() {
        let from = Position::new(0, 0, 0);
        let near = Position::new(30, 40, 0); // distance exactly 50
        assert_eq!(step_toward(from, near, 50), near);
        assert_eq!(step_toward(from, near, 100), near);
        let far = Position::new(1000, 0, 0);
        assert_eq!(step_toward(from, far, 50), Position::new(50, 0, 0));
        assert_eq!(step_toward(from, from, 50), from);
        assert_eq!(step_toward(from, far, 0), from);
        assert_eq!(step_toward(from, far, -5), from);
        // Slow mover on a diagonal must still make progress, never overshoot.
        let diag = Position::new(1, 1, 0);
        let slow = step_toward(from, diag, 1);
        assert_ne!(slow, from);
        assert!(slow.x_mm.abs() <= 1 && slow.y_mm.abs() <= 1);
    }

    #[test]
    fn unknown_entity_is_rejected_and_state_unchanged() {
        let mut w = World::synthetic(4);
        let mut reference = w.clone();
        let (_, before) = reference.step(&[]);
        let ghost = cmd(CoreCommand::MoveIntent {
            entity: EntityId::new(99, 0),
            target: Position::new(1, 2, 3),
        });
        let (events, after) = w.step(std::slice::from_ref(&ghost));
        assert_eq!(
            events[0],
            CoreEvent::CommandResult {
                tick: Tick(1),
                id: CommandId(1),
                outcome: CommandOutcome::Rejected(RejectReason::UnknownEntity),
            }
        );
        assert_eq!(after.entities, before.entities);
    }

    #[test]
    fn stale_generation_is_rejected() {
        let mut w = World::synthetic(4);
        let stale = cmd(CoreCommand::MoveIntent {
            entity: EntityId::new(0, 1),
            target: Position::new(0, 0, 0),
        });
        let (events, _) = w.step(&[stale]);
        assert_eq!(rejection(&events), Some(RejectReason::UnknownEntity));
    }

    #[test]
    fn out_of_bounds_target_is_rejected() {
        let mut w = World::synthetic(4);
        let (events, _) = w.step(&[move_to(Position::new(i64::MAX, 0, 0))]);
        assert_eq!(rejection(&events), Some(RejectReason::TargetOutOfBounds));
    }

    #[test]
    fn wait_is_accepted_and_changes_nothing() {
        let mut a = World::synthetic(6);
        let mut b = a.clone();
        let (ea, sa) = a.step(&[cmd(CoreCommand::Wait)]);
        let (eb, sb) = b.step(&[]);
        assert_eq!(
            ea[0],
            CoreEvent::CommandResult {
                tick: Tick(1),
                id: CommandId(1),
                outcome: CommandOutcome::Accepted { action: None },
            }
        );
        assert_eq!(&ea[1..], &eb[..]);
        assert_eq!(sa, sb);
    }

    #[test]
    fn wandering_entity_keeps_picking_targets() {
        let mut w = World::synthetic(11);
        let mut reached = 0;
        for _ in 0..5_000 {
            let (events, _) = w.step(&[]);
            reached += events
                .iter()
                .filter(|e| matches!(e, CoreEvent::TargetReached { .. }))
                .count();
        }
        assert!(reached >= 2, "expected several wander legs, got {reached}");
    }

    #[test]
    fn extreme_coordinates_do_not_panic() {
        let mut w = World::synthetic(1);
        let far = Position::new(MAX_ABS_COORD_MM, -MAX_ABS_COORD_MM, MAX_ABS_COORD_MM);
        for _ in 0..10 {
            w.step(&[move_to(far)]);
        }
        let steer = cmd(CoreCommand::Steer {
            actor: SYNTHETIC_ENTITY,
            heading: Facing(8_000),
            gait: Gait::Run,
        });
        for _ in 0..10 {
            w.step(std::slice::from_ref(&steer));
        }
    }

    #[test]
    fn synthetic_steer_moves_in_a_straight_line() {
        let mut w = World::synthetic(2);
        let start = position_of(&w);
        let (events, snap) = w.step(&[cmd(CoreCommand::Steer {
            actor: SYNTHETIC_ENTITY,
            heading: Facing(0),
            gait: Gait::Run,
        })]);
        assert!(matches!(
            events[0],
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Accepted { .. },
                ..
            }
        ));
        assert_eq!(
            snap.entities[0].position,
            Position::new(
                start.x_mm,
                start.y_mm + ramped_speed(SYNTHETIC_SPEED_MM_PER_TICK, 0),
                0
            )
        );
        assert_eq!(snap.entities[0].gait, Some(Gait::Run));
        assert_eq!(snap.entities[0].target, None);
        // The start-up ramp ends after START_UP_RAMP_TICKS ticks, then each
        // tick moves the full speed.
        let mut last = snap.entities[0].position;
        for _ in 1..=START_UP_RAMP_TICKS {
            last = w.step(&[]).1.entities[0].position;
        }
        let next = w.step(&[]).1.entities[0].position;
        assert_eq!(next.y_mm - last.y_mm, SYNTHETIC_SPEED_MM_PER_TICK);
    }
}
