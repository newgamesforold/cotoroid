// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free frame-to-tick driver for the authoritative core.
//!
//! [`Stepper`] owns a [`World`] and turns variable frame deltas into zero or
//! more fixed core ticks (a classic fixed-step accumulator), keeps the two most
//! recent snapshots for render interpolation, batches queued commands so they
//! reach the core once per tick, and converts between the core's coordinate
//! system and the frontend's. Nothing here depends on Godot, so everything is
//! unit-tested headlessly; the GDExtension class in `world.rs` only forwards
//! calls.
//!
//! The stepper never decides outcomes. It decides *when* to call
//! [`World::step`] and *what to hand it*; the core decides what happens. The
//! walkmesh pick ([`Stepper::pick`]) only turns a click into a target point;
//! whether the target is walkable and how to get there is the core's answer
//! to the `MoveIntent`.
//!
//! # Accumulator
//!
//! Time is accumulated as an integer in units of nanosecond-hertz: a frame of
//! `delta` seconds adds `round(delta * 1e9) * TICK_RATE_HZ`, and one core tick
//! costs `1e9` units. Integer arithmetic means that a steady
//! `1 / TICK_RATE_HZ` frame always yields exactly one tick, with no
//! floating-point drift deciding between 0 and 2.
//!
//! A frame owes `acc / 1e9` ticks. At most [`StepperConfig::max_steps_per_frame`]
//! are run; any excess whole ticks are discarded (and counted in
//! [`StepBatch::dropped_ticks`]) so a long stall cannot snowball into a
//! "spiral of death". The sub-tick remainder is always kept; it is the
//! interpolation alpha.
//!
//! # Coordinate systems (the single place they are defined)
//!
//! | quantity | core                              | Godot                         |
//! |----------|-----------------------------------|-------------------------------|
//! | unit     | integer millimetres               | metres (`f32` in `Vector3`)   |
//! | ground   | X, Y plane                        | X, Z plane                    |
//! | up       | +Z                                | +Y                            |
//! | facing   | binary angle, 65536 per turn, CCW about +Z | radians about +Y     |
//!
//! Core `(x, y, z)` maps to Godot `(x, z, -y)`: core +X is Godot +X, core +Y
//! is Godot -Z (Godot's "forward"), core +Z (up) is Godot +Y. This is a pure
//! rotation, so handedness is preserved (no mirrored scenes), and a rotation
//! about core +Z by an angle is the rotation about Godot +Y by the same angle.
//! The inverse is `(x, y, z)_godot -> (x, -z, y)_core`. Frontend metres go
//! back to millimetres with the core's rounding rule (half to even, ADR-0006).

use std::cell::RefCell;
use std::collections::BTreeMap;

use cotoroid_core::angle::facing_from_direction;
use cotoroid_core::{
    CoreError, ScheduledCommand, TICK_RATE_HZ, World, determinism_hash, round_half_even_saturating,
    synthetic_script,
};
use cotoroid_protocol::{
    Affordance, CameraOwner, Command, CommandClass, CommandId, CommandOutcome, ControlView,
    CoreCommand, CoreEvent, DialogueKind, DialogueNodeId, DialoguePhase, DialogueTextView,
    DialogueView, EntityId, EntityKind, EntityView, Facing, Gait, LockKind, ModuleView,
    PlayContext, Position, Query, QueryResult, QueueMode, RejectReason, Tick, WorldSnapshot,
};

use crate::combat_fx::CombatFx;
use crate::gait_speeds::GaitSpeeds;
use crate::held_item_clips::HeldItemClips;

mod ahead;
mod drawn_weapons;
mod party;

mod combat_log;

mod combat_hint;
mod combat_ui;

// The combat effects query: tables plus the entities in play.
mod fx_query;

// The party selection screen and the clock hold (protocol v11, ADR-0027 amendment 1).
mod party_screen;

mod shown_models;
pub use shown_models::world_models;

// The movie queue and its clock hold (ADR-0029 amendment 3).
mod movies;

// The galaxy map (protocol v25, ADR-0040), held like the party selection screen.
mod galaxy_map;

// The game difficulty.
mod difficulty;
// The party tactics setting (ADR-0056).
mod party_tactics;
// Rapid transit from the map screen (ADR-0048 amendment 1).
mod transit;

// The Pazaak screen (protocol v30, ADR-0043); the clock is never held.
mod minigame;
mod pazaak;

// Objects made at run time by `CreateObject` (protocol v11, ADR-0012 amendment 5).
mod created;

// Where the player's camera would go through a wall of the core.
mod camera_walls;
// The content camera directive in force (protocol v11, ADR-0029 amendment 1).
mod camera_track;

// Stride, idle phase and stale-loop bookkeeping of the animation state.
mod stride;

// Conversation poses, yaw ease and held weapons.
mod conversation_pose;

// The turn law, turn clips and slope tilt of the drawn body.
pub mod turning;

// The ready stance of scripted fighters.
mod scripted_ready;

// The head-slot item and the combat flag the scene draws gear from.
mod gear;

// The poses of creatures held by state effects.
mod pose;

// The status looks a creature shows on its body (ADR-0026 amendment 29).
pub mod status_looks;

// The lasting power effects each creature holds, for designed looks drawn again after an area change.
pub mod power_holds;

// The effect groups a creature is under, for the effects row.
pub mod active_effects;

// The engine names of visual effects and damage types (ADR-0026 amendment 30).
mod fx_names;

pub use ahead::VoicesAhead;
pub use camera_track::ActiveShot;
use conversation_pose::ConversationRole;
pub use stride::{
    MAX_STRIDE_SCALE, MIN_STRIDE_SCALE, STALL_TICKS, StrideCycle, StrideTrack, idle_phase_offset,
};

pub use galaxy_map::{GalaxyMapOutcome, planet_display_name};
pub use minigame::{STEER_MAX, minigame_mode_for, quantise_mdeg};
pub use party::LeaderError;
pub use party_screen::holds_clock;
pub use party_tactics::{IntentRow, intent_kind_word, intent_line};
pub use pazaak::{
    PazaakEnded, PazaakOutcome, SIDE_DECK_SIZE, card_help, card_kind_name, card_text,
    table_card_text,
};
pub use transit::{ReturnButton, TransitOutcome};
// Items, containers and module changes (protocol v9, ADR-0025 amendment 1).
mod inventory;
// Player actions: items, powers, locks (protocol v11, ADR-0030).
mod actions;

// Detected mines and traps for the frontend (protocol v29, ADR-0030 amendment 3).
mod traps;

pub use actions::{ActionUiError, ModeOption, OffHandState};
pub use combat_hint::{HintBetter, HintRow, HintUse, damage_type_name, hint_line, verdict_word};
pub use combat_ui::{
    ActionRow, CombatNotice, CombatRow, NOTICE_CAP, PreviewRow, QuickbarRow, RoundRow, StrikeWatch,
    TermRow, queue_of,
};
pub use traps::{FALLBACK_NAME as TRAP_FALLBACK_NAME, MineRow, TrapAction, TrapMarker};

pub use inventory::{
    ContainerShown, GROUP_FROM, GROUP_NAMES, ItemNotice, ItemNoticeKind, ItemUiError,
    group_item_notices,
};

// The store panel (protocol v19, ADR-0037).
mod store;

pub use store::{StoreShown, StoreUiError};

// The upgrade screen (protocol v30, ADR-0030 amendment 5).
mod upgrades;

pub use upgrades::UpgradeUiError;

// The swoop upgrade screen and Force forms (protocol v46, ADR-0066).
mod forms;
mod swoop_upgrade;

// Entity words that name an entity made later, and the automatic level-up policy.
mod words;

pub use words::EntityWord;

// The level-up wizard, the character sheet and the journal (protocol v21, ADR-0038).
mod player_screens;

// The creature and surface under a footstep.
mod footsteps;

// How the game ended and the credits to roll (protocol v37, ADR-0050).
mod ending;

// Preview-only: the cast bench marks the world and puts it back before each cast.
mod bench;
mod recorded_run;

pub use player_screens::{
    LevelUpOutcome, PartyMember, level_up_choices, level_up_refusal_sentence, row_display,
};

/// One entry of the command log: the tick whose `step` received the
/// commands (1 is the first step) and the commands in submission order
/// (ADR-0013 decision 7).
pub type CommandLogEntry = (Tick, Vec<Command>);

/// How many command results the stepper remembers (the oldest are dropped).
pub const RESULT_HISTORY: usize = 1024;

/// The `Steer` heading for a frontend ground direction `[x, z]` (Godot
/// metres axes, any non-zero length): the core direction is `(x, -z)`
/// (module docs, coordinate table), turned into a facing by the core's
/// integer `facing_from_direction`. Godot -Z (forward) is facing 0, +X is
/// 49152, +Z is 32768 and -X is 16384. `None` for a zero or non-finite
/// direction.
///
/// The direction is normalised and scaled by 2^20 before rounding, so only
/// its direction matters and the integer arithmetic has far more resolution
/// than a facing unit (1/65536 turn).
#[must_use]
pub fn heading_from_frontend_dir(dir: [f64; 2]) -> Option<Facing> {
    const SCALE: f64 = 1_048_576.0;
    let [x, z] = dir;
    if !x.is_finite() || !z.is_finite() {
        return None;
    }
    // Scale down first so that squaring cannot overflow for huge inputs.
    let big = x.abs().max(z.abs());
    if big == 0.0 {
        return None;
    }
    let (x, z) = (x / big, z / big);
    let len = (x * x + z * z).sqrt();
    let cx = round_half_even_saturating(x / len * SCALE);
    let cy = round_half_even_saturating(-z / len * SCALE);
    facing_from_direction(cx, cy)
}

/// `snake_case` name of a lock kind, for text shown to the user.
#[must_use]
pub fn lock_name(kind: LockKind) -> &'static str {
    match kind {
        LockKind::NoClicks => "no_clicks",
        LockKind::RestrictMode => "restrict_mode",
        _ => "unknown_lock",
    }
}

/// `snake_case` name of a command class, for text shown to the user.
#[must_use]
pub fn class_name(class: CommandClass) -> &'static str {
    match class {
        CommandClass::Movement => "movement",
        CommandClass::Interaction => "interaction",
        CommandClass::Dialogue => "dialogue",
        CommandClass::Party => "party",
        _ => "unknown_class",
    }
}

/// `snake_case` name of a reject reason (`input_locked:no_clicks` for a
/// lock), for text shown to the user.
#[must_use]
pub fn reject_name(reason: RejectReason) -> String {
    let name = match reason {
        RejectReason::UnknownEntity => "unknown_entity",
        RejectReason::TargetOutOfBounds => "target_out_of_bounds",
        RejectReason::UnsupportedCommand => "unsupported_command",
        RejectReason::TargetOffMesh => "target_off_mesh",
        RejectReason::EntityOffMesh => "entity_off_mesh",
        RejectReason::Unreachable => "unreachable",
        RejectReason::NotMovable => "not_movable",
        RejectReason::NotCommandable => "not_commandable",
        RejectReason::NotInParty => "not_in_party",
        RejectReason::NotLeader => "not_leader",
        RejectReason::WrongContext => "wrong_context",
        RejectReason::NoConversation => "no_conversation",
        RejectReason::NotAwaitingReply => "not_awaiting_reply",
        RejectReason::StaleNode => "stale_node",
        RejectReason::NoSuchReply => "no_such_reply",
        RejectReason::NotSkippable => "not_skippable",
        RejectReason::DialoguePaused => "dialogue_paused",
        RejectReason::UnknownTarget => "unknown_target",
        RejectReason::InputLocked(kind) => return format!("input_locked:{}", lock_name(kind)),
        RejectReason::CannotInteract(u) => {
            return format!(
                "cannot_interact:{}",
                cotoroid_core::interact::unavailable_name(u)
            );
        }
        RejectReason::CannotAttack(r) => {
            return format!("cannot_attack:{}", cotoroid_core::combat::refusal_name(r));
        }
        RejectReason::ActorDead => "actor_dead",
        RejectReason::NotWhilePaused => "not_while_paused",
        RejectReason::CannotTake(r) => {
            return format!(
                "cannot_take:{}",
                cotoroid_core::items::commands::take_refusal_name(r)
            );
        }
        RejectReason::CannotEquip(r) => {
            return format!(
                "cannot_equip:{}",
                cotoroid_core::items::commands::equip_refusal_name(r)
            );
        }
        // Player actions (protocol v11, ADR-0030).
        // Level-up (protocol v10, ADR-0026 amendment 1).
        r @ (RejectReason::CannotUse(_)
        | RejectReason::CannotCast(_)
        | RejectReason::CannotUnlock(_)
        | RejectReason::CannotUseSkill(_)
        | RejectReason::CannotStealth(_)
        | RejectReason::CannotTrap(_)
        | RejectReason::CannotLevelUp(_)
        | RejectReason::NoSwoopUpgradeScreen
        | RejectReason::CannotEquipSwoopPart(_)
        | RejectReason::CannotSetForm(_)) => {
            return cotoroid_core::control::reject_name(r);
        }
        // Stores (protocol v19, ADR-0037).
        RejectReason::CannotTrade(r) => {
            return format!(
                "cannot_trade:{}",
                cotoroid_core::stores::commands::trade_refusal_name(r)
            );
        }
        RejectReason::NoPartySelection => "no_party_selection",
        RejectReason::CannotChooseParty(r) => {
            return format!(
                "cannot_choose_party:{}",
                cotoroid_core::party::choice_refusal_name(r)
            );
        }
        // The galaxy map (protocol v25, ADR-0040).
        RejectReason::NoGalaxyMap => "no_galaxy_map",
        RejectReason::CannotChoosePlanet(r) => {
            return format!(
                "cannot_choose_planet:{}",
                cotoroid_core::galaxy::planet_refusal_name(r)
            );
        }
        // The workbench (protocol v30, ADR-0030 amendment 5).
        RejectReason::NoUpgradeScreen => "no_upgrade_screen",
        RejectReason::CannotUpgrade(r) => {
            return format!(
                "cannot_upgrade:{}",
                cotoroid_core::items::upgrades::refusal_name(r)
            );
        }
        // KotOR II crafting (protocol v44, ADR-0065).
        RejectReason::CannotCraft(r) => {
            return format!(
                "cannot_craft:{}",
                cotoroid_core::items::crafting::refusal_name(r)
            );
        }
        // Pazaak (protocol v30, ADR-0043).
        RejectReason::NoPazaakMatch => "no_pazaak_match",
        RejectReason::CannotPlayPazaak(r) => {
            return format!(
                "cannot_play_pazaak:{}",
                cotoroid_core::pazaak::refusal_name(r)
            );
        }
        _ => "unknown_reason",
    };
    name.to_owned()
}

/// A command result as one line: `#12 accepted`, `#13 rejected:
/// input_locked:no_clicks`, `#14 superseded`.
#[must_use]
pub fn outcome_text(id: CommandId, outcome: &CommandOutcome) -> String {
    match outcome {
        CommandOutcome::Accepted { action: None } => format!("#{} accepted", id.0),
        CommandOutcome::Accepted { action: Some(a) } => {
            format!("#{} accepted (action {})", id.0, a.0)
        }
        CommandOutcome::Rejected(reason) => format!("#{} rejected: {}", id.0, reject_name(*reason)),
        CommandOutcome::Superseded => format!("#{} superseded", id.0),
        _ => format!("#{} unknown outcome", id.0),
    }
}

/// The control state as one line: the leader and each active lock with the
/// command classes it blocks, for example
/// `leader 0:0  locks: no_clicks[movement,interaction]` or
/// `leader 0:0  locks: none`. While a conversation is in progress the line
/// continues with `  context: conversation` and, when content owns the
/// camera, `  camera: content`.
#[must_use]
pub fn control_text(control: &ControlView) -> String {
    let leader = control.leader.map_or_else(
        || "none".to_owned(),
        |l| format!("{}:{}", l.index, l.generation),
    );
    let locks = if control.locks.is_empty() {
        "none".to_owned()
    } else {
        control
            .locks
            .iter()
            .map(|l| {
                let blocks: Vec<&str> = l.blocks.iter().map(|c| class_name(*c)).collect();
                format!("{}[{}]", lock_name(l.kind), blocks.join(","))
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut text = format!("leader {leader}  locks: {locks}");
    if matches!(control.context, PlayContext::Conversation { .. }) {
        text.push_str("  context: conversation");
    }
    if control.camera == CameraOwner::Content {
        text.push_str("  camera: content");
    }
    text
}

/// `snake_case` name of a dialogue kind, for text shown to the user.
#[must_use]
pub fn dialogue_kind_name(kind: DialogueKind) -> &'static str {
    match kind {
        DialogueKind::Cinematic => "cinematic",
        DialogueKind::Computer => "computer",
        DialogueKind::Bark => "bark",
        _ => "unknown_kind",
    }
}

/// Text for a line of a conversation that has none: a placeholder naming
/// the talk-table reference, or `[no text]`. Never content text.
#[must_use]
pub fn text_placeholder(strref: Option<u32>) -> String {
    strref.map_or_else(|| "[no text]".to_owned(), |s| format!("[strref {s}]"))
}

/// The placeholder of a reply with no text, the player's way on.
pub const CONTINUE_REPLY: &str = "[Continue]";

/// The reply row's text: the resolved text, `[Continue]` when that is blank (K1CP's own
/// conversations store an empty embedded string for a wordless reply, which the core rightly
/// does not take for a reply with no text field), or the marker of an unresolved reference.
#[must_use]
pub fn reply_display_text(resolved: Option<String>, strref: Option<u32>) -> String {
    match resolved {
        Some(text) if text.trim().is_empty() => CONTINUE_REPLY.to_owned(),
        Some(text) => text,
        None => text_placeholder(strref),
    }
}

/// The skill of a computer-style conversation: `repair` when a creature holds it (the
/// droids' repair menus: the content's terminals are placeables), else `computer`. The
/// conversation file names no skill.
#[must_use]
pub fn terminal_skill_of(owner_kind: Option<EntityKind>) -> &'static str {
    if owner_kind == Some(EntityKind::Creature) {
        "repair"
    } else {
        "computer"
    }
}

/// The spoken line the conversation panel shows: the resolved text, or
/// nothing (the panel hides the line) when the core resolved none.
#[must_use]
pub fn spoken_line(resolved: Option<String>) -> String {
    resolved.unwrap_or_default()
}

/// The page break of a subtitle. A talk-table string with breaks holds the
/// transcript of a whole voice clip (cutscene narration: 35 strings of
/// K1CP's table, the Dantooine training montage among them); the line shows
/// its first page, and the later pages are, in most of those strings, the
/// text of the lines that follow while the clip plays on (KotOR.js shows the
/// first page too). Never shown.
pub const SUBTITLE_PAGE_BREAK: &str = "##";

/// The pages of a line, trimmed, empty ones dropped; one page for a line
/// without a break (and none for an empty line).
#[must_use]
pub fn subtitle_pages(text: &str) -> Vec<String> {
    text.split(SUBTITLE_PAGE_BREAK)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What a line shows: its first page (the whole line when it has no break).
#[must_use]
pub fn subtitle_first_page(text: &str) -> String {
    if text.contains(SUBTITLE_PAGE_BREAK) {
        subtitle_pages(text).into_iter().next().unwrap_or_default()
    } else {
        text.to_owned()
    }
}

/// The pages after the first, their breaks kept (empty when there are none):
/// what a line without text of its own shows while the voice of the line
/// before it plays on (Cotoroid's choice, so the speech is never untitled).
#[must_use]
pub fn subtitle_rest(text: &str) -> String {
    subtitle_pages(text)
        .into_iter()
        .skip(1)
        .collect::<Vec<_>>()
        .join(" ## ")
}

/// Which of `pages` shows `elapsed` into `total` (milliseconds of a voice,
/// say): each page holds the screen for a share by its number of characters
/// (provisional: the original's page timing is not documented).
#[must_use]
pub fn subtitle_page_index(pages: &[String], elapsed: u64, total: u64) -> usize {
    if pages.len() <= 1 || total == 0 {
        return 0;
    }
    let weights: Vec<u64> = pages
        .iter()
        .map(|p| p.chars().count().max(1) as u64)
        .collect();
    let sum: u64 = weights.iter().sum();
    let mut until = 0u64;
    for (i, w) in weights.iter().enumerate() {
        until += w;
        // Page i ends at total * until / sum (u128: no overflow).
        let end = (u128::from(total) * u128::from(until) / u128::from(sum)) as u64;
        if elapsed < end {
            return i;
        }
    }
    pages.len() - 1
}

/// The page of `text` to show `elapsed` into `total`.
#[must_use]
pub fn subtitle_page(text: &str, elapsed: u64, total: u64) -> String {
    let pages = subtitle_pages(text);
    let i = subtitle_page_index(&pages, elapsed, total);
    pages.get(i).cloned().unwrap_or_default()
}

/// A warning for a line that names a talk-table reference the table has no
/// text for (a content gap); `None` when the line resolved or names none.
#[must_use]
pub fn missing_line_warning(resolved: Option<&str>, strref: Option<u32>) -> Option<String> {
    match (resolved, strref) {
        (None, Some(s)) => Some(format!("no text for strref {s}")),
        _ => None,
    }
}

/// Why an interaction could not be queued (ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InteractError {
    /// No entity at that index.
    #[error("no entity at that index")]
    UnknownEntity,
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
    /// The affordance set has no available entry.
    #[error("nothing to interact with")]
    NothingAvailable,
}

/// Why a dialogue command could not be queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DialogueError {
    /// No conversation is in the latest snapshot.
    #[error("no conversation in progress")]
    NoConversation,
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
}

/// The name of a gait: `stop`, `walk` or `run`.
#[must_use]
pub fn gait_name(gait: Gait) -> &'static str {
    match gait {
        Gait::Stop => "stop",
        Gait::Walk => "walk",
        Gait::Run => "run",
    }
}

/// Parses a gait name (`stop`, `walk`, `run`, case-insensitive).
#[must_use]
pub fn gait_from_name(name: &str) -> Option<Gait> {
    match name.trim().to_ascii_lowercase().as_str() {
        "stop" => Some(Gait::Stop),
        "walk" => Some(Gait::Walk),
        "run" => Some(Gait::Run),
        _ => None,
    }
}

/// The recorded command log as JSON: `{"format": "cotoroid-command-log/1",
/// "protocol": <version>, "entries": [{"tick": T, "commands": [...]}]}`,
/// the commands in their protocol serde form.
///
/// # Errors
///
/// Serialisation errors (not expected for protocol types).
pub fn command_log_json(log: &[CommandLogEntry]) -> Result<String, serde_json::Error> {
    let entries: Result<Vec<serde_json::Value>, _> = log
        .iter()
        .map(|(tick, commands)| {
            Ok::<_, serde_json::Error>(serde_json::json!({
                "tick": tick.0,
                "commands": serde_json::to_value(commands)?,
            }))
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "format": "cotoroid-command-log/1",
        "protocol": cotoroid_protocol::PROTOCOL_VERSION,
        "entries": entries?,
    }))
}

/// Why a command log could not be read.
#[derive(Debug, thiserror::Error)]
pub enum CommandLogError {
    /// Not valid JSON, or a command did not match the protocol.
    #[error("command log JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Valid JSON of the wrong shape.
    #[error("malformed command log: {0}")]
    Shape(&'static str),
}

/// Reads a log written by [`command_log_json`].
///
/// # Errors
///
/// Malformed JSON or a wrong shape.
pub fn parse_command_log(text: &str) -> Result<Vec<CommandLogEntry>, CommandLogError> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    let entries = value
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or(CommandLogError::Shape("missing `entries` array"))?;
    entries
        .iter()
        .map(|entry| {
            let tick = entry
                .get("tick")
                .and_then(serde_json::Value::as_u64)
                .ok_or(CommandLogError::Shape("entry without a `tick`"))?;
            let commands = serde_json::from_value(
                entry
                    .get("commands")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
            )?;
            Ok((Tick(tick), commands))
        })
        .collect()
}

/// Replays `log` on `world` for `ticks` ticks (each logged entry goes to the
/// `step` of its tick) and returns the determinism hash of every event plus
/// the final snapshot: the same hash the recording stepper reports when it
/// recorded events.
///
/// # Errors
///
/// Propagates the core's serialisation error (not expected).
pub fn replay_command_log(
    mut world: World,
    log: &[CommandLogEntry],
    ticks: u64,
) -> Result<String, CoreError> {
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    for tick in 1..=ticks {
        let commands: Vec<Command> = log
            .iter()
            .filter(|(t, _)| t.0 == tick)
            .flat_map(|(_, c)| c.iter().cloned())
            .collect();
        let (step_events, step_snapshot) = world.step(&commands);
        events.extend(step_events);
        snapshot = step_snapshot;
    }
    determinism_hash(&events, &snapshot)
}

/// Millimetres per metre.
pub const MM_PER_METRE: f64 = 1000.0;

/// Default clamp on core ticks run in a single frame.
pub const DEFAULT_MAX_STEPS_PER_FRAME: u32 = 8;

const NANOS_PER_SEC: f64 = 1_000_000_000.0;
/// Accumulator cost of one core tick, in nanosecond-hertz.
const TICK_COST: u64 = 1_000_000_000;

/// Ticks a timed animation cue keeps showing after its length (presentation
/// only). A script that loops `ActionPlayAnimation` through `ActionDoCommand`
/// (the Taris broken-droid bays) queues the next clip one zero-cost tick after
/// the last one ends; the original chains such actions in the same pass
/// (`specs/scheduler.md`), so the creature is never idle in between. The
/// core keeps one step per object per tick, and without this tick of grace the
/// frontend showed the resting idle for one tick in every chain link, which
/// beat against the render rate as a periodic jump out of the pose.
pub const CUE_CHAIN_GAP_TICKS: u64 = 1;

/// The loop a placeable rests in when its model has none of a placeable's
/// resting clips and no script has looped one of its `animloop*` clips since
/// this stepper began: the creature supermodels'
/// seated loop, which the lodges' scripts play on their seated patrons, and
/// the first swim loop of the Manaan sea floor's sharks.
pub const SEATED_LOOP: &str = "animloop01";

/// Whether `animation` is one of the model loop clips (`animloop1`..,
/// `animloop01`..) a placeable may rest in.
#[must_use]
pub fn is_model_loop(animation: &str) -> bool {
    animation.starts_with("animloop")
}

/// Converts a core position (mm, Z up) to metres in the frontend's axes
/// (Y up, -Z forward). See the module docs for the mapping.
#[must_use]
pub fn core_to_frontend_m(p: Position) -> [f64; 3] {
    // i64 -> f64 is exact below 2^53 mm (9 million km); coordinates are bounded
    // by the core to 1000 km.
    [
        p.x_mm as f64 / MM_PER_METRE,
        p.z_mm as f64 / MM_PER_METRE,
        -(p.y_mm as f64) / MM_PER_METRE,
    ]
}

/// Converts frontend metres to a core position in millimetres, rounding to the
/// nearest millimetre with ties to even (the core's rule, ADR-0006 decision
/// 3). Returns `None` if any component is NaN or infinite. Out-of-range
/// finite values saturate; the core rejects those as out of bounds, which
/// keeps the "is this legal" decision in the core.
#[must_use]
pub fn frontend_m_to_core(v: [f64; 3]) -> Option<Position> {
    if !v.iter().all(|c| c.is_finite()) {
        return None;
    }
    let mm = |metres: f64| round_half_even_saturating(metres * MM_PER_METRE);
    Some(Position::new(mm(v[0]), mm(-v[2]), mm(v[1])))
}

/// A core facing as a frontend yaw in radians about the up axis.
#[must_use]
pub fn facing_to_yaw(facing: Facing) -> f64 {
    f64::from(facing.0) / f64::from(Facing::UNITS_PER_TURN) * std::f64::consts::TAU
}

/// Linear interpolation in frontend metres between two core positions.
#[must_use]
pub fn lerp_frontend_m(from: Position, to: Position, alpha: f64) -> [f64; 3] {
    let a = core_to_frontend_m(from);
    let b = core_to_frontend_m(to);
    [
        a[0] + (b[0] - a[0]) * alpha,
        a[1] + (b[1] - a[1]) * alpha,
        a[2] + (b[2] - a[2]) * alpha,
    ]
}

/// Construction parameters for a [`Stepper`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepperConfig {
    /// Seed for `World::synthetic`.
    pub seed: u64,
    /// Drive the core with `cotoroid_core::synthetic_script` (same command
    /// script as the CLI) and record events so the determinism hash is
    /// available. Intended for verification runs of the synthetic world.
    pub scripted: bool,
    /// Record every event (without the synthetic script) so the determinism
    /// hash is available; for verification runs of a module world.
    pub record: bool,
    /// Upper bound on ticks per [`Stepper::advance`] call.
    pub max_steps_per_frame: u32,
    /// Stop stepping once the core has reached this tick. `None` = unlimited.
    pub tick_limit: Option<u64>,
}

impl StepperConfig {
    /// Defaults for `seed`: unscripted, unrecorded, default clamp, no tick
    /// limit.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            seed,
            scripted: false,
            record: false,
            max_steps_per_frame: DEFAULT_MAX_STEPS_PER_FRAME,
            tick_limit: None,
        }
    }
}

/// Counts of events produced by one batch of ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventCounts {
    /// `EntityMoved` events.
    pub moved: u64,
    /// `TargetReached` events.
    pub reached: u64,
    /// `CommandResult` events whose outcome is `Rejected`.
    pub rejected: u64,
}

impl EventCounts {
    fn add(&mut self, event: &CoreEvent) {
        match event {
            CoreEvent::EntityMoved { .. } => self.moved += 1,
            CoreEvent::TargetReached { .. } => self.reached += 1,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(_),
                ..
            } => self.rejected += 1,
            // `CoreEvent` is non-exhaustive: other kinds are not counted here.
            _ => {}
        }
    }
}

/// What one [`Stepper::advance`] call did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StepBatch {
    /// Core ticks run during this call.
    pub ticks: u32,
    /// Whole ticks discarded by the max-steps clamp.
    pub dropped_ticks: u64,
    /// Every event raised by those ticks, in order.
    pub events: Vec<CoreEvent>,
    /// Per-kind event counts.
    pub counts: EventCounts,
}

/// Why [`Stepper::move_to`] refused to queue a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    /// No entity at that index in the current snapshot.
    #[error("no entity at that index")]
    UnknownEntity,
    /// The target had a NaN or infinite component.
    #[error("target has a non-finite component")]
    NonFiniteTarget,
}

/// What condition keeps a transition cue active before it expires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueCondition {
    /// Active while within its duration.
    Any,
    /// Active while within its duration and the entity remains dead.
    Dead,
    /// Active while within its duration and the entity's open state matches.
    Open(bool),
}

/// The animation a frontend should play on an entity: the latest
/// `AnimationStarted` event for it (protocol v4) or an active transition cue.
/// Presentation only; the core already decided how long the animation holds
/// the entity's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationCue {
    /// Counts cues (1, 2, ...) so a frontend sees a repeated animation as
    /// new.
    pub serial: u64,
    /// Core tick in which the animation started.
    pub tick: Tick,
    /// Animation name in the entity's model (first candidate).
    pub animation: String,
    /// Candidate animation names, preferred first.
    pub candidates: Vec<String>,
    /// Play in a loop.
    pub looping: bool,
    /// Speed in thousandths (1000 is normal).
    pub speed_milli: u32,
    /// Duration in ticks; `None` until the next animation or, for a cue with a
    /// [`CueCondition`] other than `Any` (death, a door or placeable changing
    /// state, `D2`), until the condition stops holding: the frontend plays the
    /// model's clip for its own length and holds the last frame.
    pub ticks: Option<u64>,
    /// Condition under which this cue remains active.
    pub condition: CueCondition,
}

/// Where a new stepper's world-change count starts: each stepper (a load, a new game) gets its
/// own range, so a key kept from an earlier stepper's world never matches a later one's.
fn next_world_changes_base() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1 << 32, std::sync::atomic::Ordering::Relaxed)
}

/// How many plain ticks old the leader's affordances may be for what is only drawn
/// (`Stepper::with_display_affordances`): a tenth of a second at 60 ticks a second.
pub const DISPLAY_AFFORDANCE_TICKS: u32 = 6;

/// Presentation animation state of an entity.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityAnimationState {
    /// Serial counter: 0 when in resting baseline state, or the transition
    /// cue's serial when an active transition cue is playing.
    pub serial: u64,
    /// Ordered candidate clip names for the body `AnimationPlayer`.
    pub body_candidates: Vec<String>,
    /// Ordered candidate clip names for the attached head `AnimationPlayer`.
    pub head_candidates: Vec<String>,
    /// Whether the animation loops.
    pub looping: bool,
    /// Playback speed multiplier (1.0 is normal).
    pub speed: f32,
    /// Authoritative playback elapsed seconds for active cues (0.0 for resting baseline state).
    pub elapsed_seconds: f32,
    /// Whether the presentation playback clock is held (frozen). While it is,
    /// every body and head loop freezes (A3), not only the cues; the mouth
    /// stays on the audio clock.
    pub is_held: bool,
    /// The body clip is a walk or run loop (A2, A5): it plays at the stride
    /// rate in `speed`, and a switch between two such clips carries the
    /// normalised phase across.
    pub locomotion: bool,
    /// Where in its loop a resting clip starts, as a fraction of its length
    /// in `[0, 1)` (A4); 0 for everything that is not a creature's resting
    /// loop.
    pub phase_offset: f32,
    /// While a cue plays (`serial != 0`): the body candidates of the state the
    /// entity would be in without it (idle, ready, a conversation pose, a
    /// door's rest). A frontend whose model has none of the cue's clips plays
    /// these as a resting loop instead of stopping on the bind pose
    /// (`pausebrd` on most humanoids, `tlklaugh` on a Gammorean). Empty at rest.
    pub rest_body_candidates: Vec<String>,
    /// The head candidates of that resting state (empty at rest).
    pub rest_head_candidates: Vec<String>,
}

impl Default for EntityAnimationState {
    fn default() -> Self {
        Self {
            serial: 0,
            body_candidates: Vec::new(),
            head_candidates: Vec::new(),
            looping: true,
            speed: 1.0,
            elapsed_seconds: 0.0,
            is_held: false,
            locomotion: false,
            phase_offset: 0.0,
            rest_body_candidates: Vec::new(),
            rest_head_candidates: Vec::new(),
        }
    }
}

impl EntityAnimationState {
    /// The state as numbers, for one call per entity and frame from the
    /// frontend (`CotoroidWorld.entity_anim_frame`):
    /// serial, looping, speed, elapsed seconds, held, locomotion, phase offset,
    /// and [`Self::clips_key`]. Flags are 0 or 1. The serial and the key fit an
    /// `f64` exactly (the key is 52 bits; a serial past 2^53 is not reached).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn frame_numbers(&self) -> [f64; 8] {
        [
            self.serial as f64,
            f64::from(u8::from(self.looping)),
            f64::from(self.speed),
            f64::from(self.elapsed_seconds),
            f64::from(u8::from(self.is_held)),
            f64::from(u8::from(self.locomotion)),
            f64::from(self.phase_offset),
            self.clips_key() as f64,
        ]
    }

    /// A 52-bit key of the four candidate lists (body, head, and the resting
    /// pair under a cue): equal lists give equal keys, so a frontend can keep
    /// the clip it chose from them until the key changes. FNV-1a, with each
    /// list and each name ended by a separator so that `["ab"]` and `["a",
    /// "b"]` differ.
    #[must_use]
    pub fn clips_key(&self) -> u64 {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0100_0000_01b3;
        let mut hash = OFFSET;
        let mut feed = |byte: u8| {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(PRIME);
        };
        for list in [
            &self.body_candidates,
            &self.head_candidates,
            &self.rest_body_candidates,
            &self.rest_head_candidates,
        ] {
            for name in list {
                for byte in name.bytes() {
                    feed(byte);
                }
                feed(0);
            }
            feed(1);
        }
        hash & ((1 << 52) - 1)
    }
}

impl EntityAnimationState {
    /// A resting loop of the first of `body` the model has, with the head's
    /// `head` clips. Both lists are the core's candidate lists (`D5`): the
    /// names in order, each once, then the terminal `default` that
    /// `ModelAnimations::resolve` ends in; an empty list stays empty.
    fn resting(body: &[&str], head: &[&str]) -> Self {
        let list = |names: &[&str]| {
            if names.is_empty() {
                Vec::new()
            } else {
                cotoroid_core::script::animation::candidate_list(names)
            }
        };
        Self {
            body_candidates: list(body),
            head_candidates: list(head),
            ..Self::default()
        }
    }
}

/// Owns the world and the frame-to-tick accumulator. See the module docs.
#[derive(Debug)]
pub struct Stepper {
    pub world: World,
    config: StepperConfig,
    /// Accumulated time in nanosecond-hertz; always `< TICK_COST` after `advance`.
    accumulator: u64,
    previous: WorldSnapshot,
    current: WorldSnapshot,
    pending: Vec<Command>,
    /// Commands handed to the core at given ticks (verification scripts).
    schedule: Vec<ScheduledCommand>,
    /// Replies whose actor is the leader of the tick they are sent in
    /// (`tick`, `id`, `node`, `reply`); see [`Stepper::schedule_reply_by_leader`].
    deferred_replies: Vec<(u64, CommandId, DialogueNodeId, u32)>,
    /// **Tool-only.** The run played instead of a player's commands
    /// (`recorded_run`).
    recorded_run: Option<recorded_run::RecordedRun>,
    /// The id the next queued or scheduled command gets (starts at 1).
    next_command_id: u64,
    /// Every command handed to the core, per tick that had any (ADR-0013
    /// decision 7). Always recorded, in memory only.
    command_log: Vec<CommandLogEntry>,
    /// The latest results by command id (the last [`RESULT_HISTORY`]).
    results: BTreeMap<CommandId, (Tick, CommandOutcome)>,
    /// The latest result of any command.
    last_result: Option<(CommandId, Tick, CommandOutcome)>,
    /// Every event since tick 0; only kept for scripted or recorded runs.
    event_log: Option<Vec<CoreEvent>>,
    /// The latest planned path per entity (from `PathPlanned`), dropped on
    /// arrival. Presentation only.
    paths: BTreeMap<EntityId, Vec<Position>>,
    /// The latest animation cue per entity (from `AnimationStarted`).
    /// Presentation only.
    animations: BTreeMap<EntityId, AnimationCue>,
    /// The last `animloop*` clip a script looped on each entity: a
    /// placeable whose model has none of the resting clips rests in it
    /// once the cue is gone (its time ran out, a conversation line dropped it).
    /// Not saved: after a load the fallback is [`SEATED_LOOP`]. Presentation only.
    model_loops: BTreeMap<EntityId, String>,
    /// The tick each started, unfinished Force-power cast began, by caster
    /// (see `note_cast_events`). Presentation only.
    casts: BTreeMap<EntityId, Tick>,
    /// Casts that took effect and still hold their caster in the
    /// pose: the start tick, so a `CastCut` can drop the pose it began.
    cast_holds: BTreeMap<EntityId, Tick>,
    /// Until when (tick) a scripted attack holds each fighter in the ready
    /// stance (see the `scripted_ready` module). Presentation only.
    scripted_ready: BTreeMap<EntityId, scripted_ready::ScriptedReady>,
    /// The player keeps the party's weapons out (`drawn_weapons`).
    /// Presentation only.
    weapons_drawn: bool,
    /// The stride track per moving entity (see the `stride` module).
    /// Presentation only.
    stride: BTreeMap<EntityId, StrideTrack>,
    /// The leader's affordances until the world next changes: the core's query
    /// walks every creature, door and placeable, and a frame asks many times.
    affordance_cache: RefCell<Option<(EntityId, Vec<Affordance>)>>,
    /// The hit-point bars worked out from those affordances, kept and emptied with them.
    hp_bar_cache: RefCell<Option<(EntityId, Vec<crate::input::HpBar>)>>,
    /// Plain ticks (no command applied) since the kept affordances were worked out: a fresh
    /// caller works them out again after any, a display caller only after
    /// [`DISPLAY_AFFORDANCE_TICKS`].
    affordance_age: std::cell::Cell<u32>,
    /// Counts the times those caches were emptied: an adapter keeps what it built from them
    /// (the hit-point bar dictionaries) while this and the leader are unchanged.
    world_changes: u64,
    /// The natural walk and run speeds per appearance row (the stride
    /// reference, see the `gait_speeds` module). Empty until a session sets it.
    gait_speeds: GaitSpeeds,
    /// The animations that hide the held items. Empty until a session sets it.
    held_item_clips: HeldItemClips,
    /// The projectile and sound content of combat (see the `combat_fx` module).
    /// Empty until a session sets it.
    combat_fx: CombatFx,
    /// The rows of the credits table (see the `credits` module). Empty until a
    /// session sets it.
    credits: crate::credits::CreditRows,
    /// Last opened/closed side per door entity (1 or 2, default 1). Presentation only.
    door_sides: BTreeMap<EntityId, u8>,
    /// Cues made so far.
    cues: u64,
    /// The latest rejection.
    last_reject: Option<(Tick, RejectReason)>,
    /// Walkmesh triangles in frontend metres, for [`Stepper::pick`].
    pick_triangles: Vec<[[f64; 3]; 3]>,
    /// The entity behind each frontend index: the module's descriptors in
    /// order, or the first snapshot's entities for the synthetic world. A
    /// destroyed entity keeps its index (see [`Stepper::entity_alive`]).
    slots: Vec<EntityId>,
    /// Container panel state, item counters and the module serial.
    items: inventory::ItemUi,
    /// Recent combat lines for the HUD. Presentation only.
    combat: combat_log::CombatLog,
    /// Order commands and notices of the combat interface (ADR-0047).
    combat_ui: combat_ui::CombatUi,
    /// The party selection screen: the clock hold flag and the screen counter.
    screen: party_screen::ScreenUi,
    /// The camera directive in force. Presentation only.
    camera: camera_track::CameraTrack,
    /// Who has spoken, listened or been given a clip by a line in the
    /// conversation in progress: the ones whose open loops a new line ends.
    line_cast: std::collections::BTreeSet<EntityId>,
    /// The store panel's state (protocol v19). Presentation only.
    store: store::StoreUi,
    /// The upgrade screen's state (protocol v30). Presentation only.
    upgrades: upgrades::UpgradeUi,
    /// The swoop upgrade screen's state (protocol v46). Presentation only.
    swoop: swoop_upgrade::SwoopUi,
    /// Counts what can change a creature's Force forms (protocol v46).
    forms_changes: u64,
    /// The Pazaak screen's counters and narration (protocol v30). Presentation only.
    pazaak_ui: pazaak::PazaakUi,
    minigame_ui: minigame::MinigameUi,
    /// Movies the core announced and the frontend has still to show. Presentation only.
    movies: movies::MovieQueue,
}

impl Stepper {
    /// Creates a synthetic world at tick 0.
    #[must_use]
    pub fn new(config: StepperConfig) -> Self {
        Self::with_world(World::synthetic(config.seed), config)
    }

    /// Wraps an existing world (for example a loaded module). `config.seed`
    /// is not used; `scripted` only makes sense for the synthetic world.
    #[must_use]
    pub fn with_world(world: World, config: StepperConfig) -> Self {
        let snapshot = world.snapshot();
        let (pick_triangles, slots) = inventory::module_caches(&world, &snapshot);
        let mut camera = camera_track::CameraTrack::default();
        if let Some(active_cam) = snapshot
            .dialogue
            .as_ref()
            .and_then(|d| d.active_camera.as_ref())
        {
            camera.hydrate(active_cam);
        }
        let mut stepper = Self {
            world,
            config,
            accumulator: 0,
            previous: snapshot.clone(),
            current: snapshot,
            pending: Vec::new(),
            schedule: Vec::new(),
            deferred_replies: Vec::new(),
            recorded_run: None,
            next_command_id: 1,
            command_log: Vec::new(),
            results: BTreeMap::new(),
            last_result: None,
            event_log: (config.scripted || config.record).then(Vec::new),
            paths: BTreeMap::new(),
            animations: BTreeMap::new(),
            model_loops: BTreeMap::new(),
            casts: BTreeMap::new(),
            cast_holds: BTreeMap::new(),
            scripted_ready: BTreeMap::new(),
            weapons_drawn: false,
            stride: BTreeMap::new(),
            affordance_cache: RefCell::new(None),
            hp_bar_cache: RefCell::new(None),
            affordance_age: std::cell::Cell::new(0),
            world_changes: next_world_changes_base(),
            gait_speeds: GaitSpeeds::none(),
            held_item_clips: HeldItemClips::default(),
            combat_fx: CombatFx::none(),
            credits: crate::credits::CreditRows::none(),
            door_sides: BTreeMap::new(),
            cues: 0,
            last_reject: None,
            pick_triangles,
            slots,
            items: inventory::ItemUi::default(),
            combat: combat_log::CombatLog::default(),
            combat_ui: combat_ui::CombatUi::default(),
            screen: party_screen::ScreenUi::default(),
            camera,
            line_cast: std::collections::BTreeSet::new(),
            store: store::StoreUi::default(),
            upgrades: upgrades::UpgradeUi::default(),
            swoop: swoop_upgrade::SwoopUi::default(),
            forms_changes: 0,
            pazaak_ui: pazaak::PazaakUi::default(),
            minigame_ui: minigame::MinigameUi::default(),
            movies: movies::MovieQueue::default(),
        };
        // A world restored with a store open shows its panel at once.
        stepper.prime_item_tally();
        stepper.hydrate_store();
        stepper.hydrate_casts();
        // A world restored with creatures held by state effects shows their
        // poses at once, and those a script left in a loop their loop.
        stepper.restore_poses();
        stepper.restore_open_loops();
        stepper
    }

    /// The core tick of the latest snapshot.
    #[must_use]
    pub fn tick(&self) -> Tick {
        self.current.tick
    }

    /// Number of entity indices: the module's entity descriptors (the
    /// synthetic world: its entities). Destroyed entities keep their index,
    /// so the count never shrinks and an index always names one entity.
    #[must_use]
    pub fn entity_count(&self) -> usize {
        self.slots.len()
    }

    /// The latest snapshot's view of entity `index`, if it still exists.
    #[must_use]
    pub fn entity_view(&self, index: usize) -> Option<&EntityView> {
        let id = *self.slots.get(index)?;
        Self::view_of(&self.current, id)
    }

    /// Open state of a door or placeable (`Some(open)`), `None` for other kinds
    /// and for an entity that no longer exists (ADR-0010 amendment 4).
    #[must_use]
    pub fn entity_open(&self, index: usize) -> Option<bool> {
        self.entity_view(index)?.open
    }

    /// (66f, ADR-0015 amendment 10) Whether the party leader is walking through
    /// entity `index` now: a frontend fades it. False for unknown indices.
    #[must_use]
    pub fn entity_passed_through(&self, index: usize) -> bool {
        self.slots
            .get(index)
            .is_some_and(|id| self.current.passing.contains(id))
    }

    /// (67c, ADR-0024 amendment 8) Whether entity `index` is in stealth mode
    /// now (the snapshot's `stealthed` list); a frontend may tint or fade it.
    #[must_use]
    pub fn entity_stealthed(&self, index: usize) -> bool {
        self.slots
            .get(index)
            .is_some_and(|id| self.current.stealthed.contains(id))
    }

    /// (ADR-0029 amendment 28) Whether a script told entity `index` not to be
    /// drawn (`EnableRendering`; the snapshot's `presentation.hidden` list).
    #[must_use]
    pub fn entity_hidden(&self, index: usize) -> bool {
        self.slots
            .get(index)
            .is_some_and(|id| self.current.presentation.hidden.contains(id))
    }

    /// The leader's stealth toggle, for the HUD's Stealth button
    /// (ADR-0024 amendment 8): whether the leader is in
    /// stealth mode now (the snapshot), whether it wears a stealth field
    /// generator or has a power or feat in its place, and the core's word for why entering is refused now
    /// (`stealth::refusal_name`, "" when it would be allowed or when the
    /// leader is stealthed). `None` without a leader. Presentation only: the
    /// toggle itself is the `UseSkill` Stealth command, which the core
    /// accepts or refuses.
    #[must_use]
    pub fn leader_stealth(&self) -> Option<(bool, bool, &'static str)> {
        let leader = self.current.control.leader?;
        let stealthed = self.current.stealthed.contains(&leader);
        let generator =
            self.world.has_stealth_generator(leader) || self.world.has_innate_stealth(leader);
        let refusal = if stealthed {
            ""
        } else {
            self.world
                .stealth_refusal(leader)
                .map_or("", cotoroid_core::stealth::refusal_name)
        };
        Some((stealthed, generator, refusal))
    }

    /// Whether entity `index` is in the latest snapshot (false once a
    /// script destroyed it, and for unknown indices).
    #[must_use]
    pub fn entity_alive(&self, index: usize) -> bool {
        self.entity_view(index).is_some()
    }

    /// (v15, ADR-0033) Whether entity `index` is currently staged in an animated conversation.
    #[must_use]
    pub fn entity_is_staged(&self, index: usize) -> bool {
        let Some(id) = self.entity_id(index) else {
            return false;
        };
        self.current
            .dialogue
            .as_ref()
            .and_then(|d| d.staging.as_ref())
            .is_some_and(|st| st.actors.iter().any(|a| a.entity == id))
    }

    /// (v15, ADR-0033) Authoritative staging view for entity `index`, if staged.
    #[must_use]
    pub fn entity_staged_view(&self, index: usize) -> Option<&cotoroid_protocol::StagedActorView> {
        let id = self.entity_id(index)?;
        self.current
            .dialogue
            .as_ref()
            .and_then(|d| d.staging.as_ref())
            .and_then(|st| st.actors.iter().find(|a| a.entity == id))
    }

    /// The kind of entity `index`: from the snapshot while it exists, else
    /// from the module's descriptor.
    #[must_use]
    pub fn entity_kind(&self, index: usize) -> Option<EntityKind> {
        self.entity_view(index)
            .map(|e| e.kind)
            .or_else(|| self.entity_descriptor(index).map(|d| d.kind))
    }

    fn view_of(snapshot: &WorldSnapshot, id: EntityId) -> Option<&EntityView> {
        // Snapshots list entities in handle order.
        snapshot
            .entities
            .binary_search_by_key(&id, |e| e.id)
            .ok()
            .and_then(|i| snapshot.entities.get(i))
            .or_else(|| snapshot.entities.iter().find(|e| e.id == id))
    }

    /// The latest snapshot.
    #[must_use]
    pub fn snapshot(&self) -> &WorldSnapshot {
        &self.current
    }

    /// The snapshot before the latest tick.
    #[must_use]
    pub fn previous_snapshot(&self) -> &WorldSnapshot {
        &self.previous
    }

    /// The static module description, if the world is a module world.
    #[must_use]
    pub fn module_view(&self) -> Option<&ModuleView> {
        self.world.module_view()
    }

    /// Index of the player (see [`Stepper::entity_count`]), if any.
    #[must_use]
    pub fn player_index(&self) -> Option<usize> {
        let player = self.world.player()?;
        self.slots.iter().position(|id| *id == player)
    }

    /// Entity ID of the player, if any.
    #[must_use]
    pub fn player_id(&self) -> Option<EntityId> {
        self.world.player()
    }

    /// Commands queued for the next tick.
    #[must_use]
    pub fn pending_commands(&self) -> &[Command] {
        &self.pending
    }

    /// The latest rejection reported by the core, if any.
    #[must_use]
    pub fn last_reject(&self) -> Option<(Tick, RejectReason)> {
        self.last_reject
    }

    /// The latest result of command `id`: the tick it was decided in and the
    /// outcome (ADR-0013). `None` until the command has been stepped (and
    /// once it is older than [`RESULT_HISTORY`] results).
    #[must_use]
    pub fn result(&self, id: CommandId) -> Option<(Tick, CommandOutcome)> {
        self.results.get(&id).copied()
    }

    /// One word for the outcome of command `id`, for a frontend that only has to
    /// tell them apart (the "Will use when unpaused" toast):
    /// `accepted`, `rejected`, `superseded`, `unknown` for an outcome this
    /// adapter does not know, or `pending` until the command has been stepped.
    #[must_use]
    pub fn outcome_word(&self, id: CommandId) -> &'static str {
        match self.result(id) {
            None => "pending",
            Some((_, CommandOutcome::Accepted { .. })) => "accepted",
            Some((_, CommandOutcome::Rejected(_))) => "rejected",
            Some((_, CommandOutcome::Superseded)) => "superseded",
            Some(_) => "unknown",
        }
    }

    /// The latest result of any command: its id, tick and outcome.
    #[must_use]
    pub fn last_result(&self) -> Option<(CommandId, Tick, CommandOutcome)> {
        self.last_result
    }

    /// The control state (leader, party, locks) of the latest snapshot
    /// (ADR-0014 decision 8).
    #[must_use]
    pub fn control(&self) -> &ControlView {
        &self.current.control
    }

    /// Every command handed to the core so far, as `(tick, commands)` for
    /// each tick that had any (scripted, scheduled and queued commands, in
    /// the order `step` received them). Always recorded.
    #[must_use]
    pub fn command_log(&self) -> &[CommandLogEntry] {
        &self.command_log
    }

    /// Writes the command log to `path` as JSON ([`command_log_json`]). Only
    /// this explicit call writes a file.
    ///
    /// # Errors
    ///
    /// Serialisation or I/O errors, as text.
    pub fn write_command_log(&self, path: &std::path::Path) -> Result<(), String> {
        let text = command_log_json(&self.command_log).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Fraction of a tick left in the accumulator, in `[0, 1)`.
    #[must_use]
    pub fn alpha(&self) -> f64 {
        self.accumulator as f64 / TICK_COST as f64
    }

    /// Interpolation alpha for a render frame that happens `extra_secs` after
    /// the last `advance`, clamped to `[0, 1]`. Lets renders between physics
    /// frames keep moving smoothly instead of holding the last tick. While the
    /// clock is held no time passes, so the render time is ignored: the
    /// physics fraction keeps running 0..1 every physics frame, and adding it
    /// drew everyone who moved on the last tick (and every cue clip) sliding
    /// back and forth under the pause.
    #[must_use]
    pub fn alpha_after(&self, extra_secs: f64) -> f64 {
        let extra = if !self.clock_is_held() && extra_secs.is_finite() && extra_secs > 0.0 {
            extra_secs * f64::from(TICK_RATE_HZ)
        } else {
            0.0
        };
        (self.alpha() + extra).clamp(0.0, 1.0)
    }

    /// Queues a `MoveIntent` for entity `index` (see
    /// [`Stepper::entity_count`]) towards `target_m` (frontend metres). The command
    /// is applied by the first tick of the next batch; the core decides whether
    /// it is legal.
    ///
    /// # Errors
    ///
    /// [`MoveError::UnknownEntity`] if `index` is out of range or the entity
    /// no longer exists; [`MoveError::NonFiniteTarget`] for NaN/infinite
    /// components.
    pub fn move_to(&mut self, index: usize, target_m: [f64; 3]) -> Result<CommandId, MoveError> {
        let entity = self.entity_view(index).ok_or(MoveError::UnknownEntity)?.id;
        let target = frontend_m_to_core(target_m).ok_or(MoveError::NonFiniteTarget)?;
        let id = self.fresh_id();
        self.pending
            .push(Command::new(id, CoreCommand::MoveIntent { entity, target }));
        Ok(id)
    }

    /// Queues a `Steer` for entity `index` (see [`Stepper::entity_count`]):
    /// walk or run along `heading` until the intent changes, or stop
    /// (`Gait::Stop`). It reaches the core with the next tick batch; the core
    /// decides whether the entity may be steered (the party leader, not
    /// locked). Returns the command's id.
    ///
    /// # Errors
    ///
    /// [`MoveError::UnknownEntity`] if `index` is out of range or the entity
    /// no longer exists.
    pub fn steer(
        &mut self,
        index: usize,
        heading: Facing,
        gait: Gait,
    ) -> Result<CommandId, MoveError> {
        let actor = self.entity_view(index).ok_or(MoveError::UnknownEntity)?.id;
        let id = self.fresh_id();
        self.pending.push(Command::new(
            id,
            CoreCommand::Steer {
                actor,
                heading,
                gait,
            },
        ));
        Ok(id)
    }

    /// The next command id (1, 2, ...), shared by queued and scheduled
    /// commands.
    fn fresh_id(&mut self) -> CommandId {
        let id = CommandId(self.next_command_id);
        self.next_command_id = self.next_command_id.saturating_add(1);
        id
    }

    /// Schedules a `MoveIntent` for entity `index` towards `target` (core
    /// millimetres) at core tick `tick` (verification scripts).
    ///
    /// # Errors
    ///
    /// [`MoveError::UnknownEntity`] if `index` is out of range.
    pub fn schedule_move(
        &mut self,
        tick: u64,
        index: usize,
        target: Position,
    ) -> Result<CommandId, MoveError> {
        let entity = *self.slots.get(index).ok_or(MoveError::UnknownEntity)?;
        Ok(self.schedule_command(tick, CoreCommand::MoveIntent { entity, target }))
    }

    /// Schedules a `Steer` for entity `index` at core tick `tick`
    /// (verification scripts; same meaning as `cotoroid-cli module run
    /// --steer TICK:FACING:GAIT`).
    ///
    /// # Errors
    ///
    /// [`MoveError::UnknownEntity`] if `index` is out of range.
    pub fn schedule_steer(
        &mut self,
        tick: u64,
        index: usize,
        heading: Facing,
        gait: Gait,
    ) -> Result<CommandId, MoveError> {
        let actor = *self.slots.get(index).ok_or(MoveError::UnknownEntity)?;
        Ok(self.schedule_command(
            tick,
            CoreCommand::Steer {
                actor,
                heading,
                gait,
            },
        ))
    }

    /// The conversation in the latest snapshot, if one is in progress
    /// (ADR-0016 decision 6, ADR-0018).
    #[must_use]
    pub fn dialogue(&self) -> Option<&DialogueView> {
        self.current.dialogue.as_ref()
    }

    /// Drops the open looping cues (no length) older than `tick` of those in
    /// the conversation (`line_cast`) at a new line or its end: a line's own
    /// looping clip lasts until its line ends (ADR-0018 amendment 33). Anyone
    /// else keeps the loop a script gave them (amendment 49: the body in the
    /// medical bay lies through the scene that shows it). A looping cue with a
    /// length, a script's `ActionPlayAnimation` for so many seconds, runs out
    /// on its own (amendment 34: Carth kneels by the dying Saul Karath for
    /// 40 s, across his last lines, under a camera placed over his back). A
    /// held creature keeps its pose, and a creature the core
    /// shows lying keeps its lying clip: the core gives a lying participant
    /// no line gestures, so the script's endless `prone` of the
    /// dying Saul Karath is all that keeps him down.
    fn drop_looping_cues(&mut self, tick: Tick) {
        let world = &self.world;
        let cast = &self.line_cast;
        self.animations.retain(|entity, cue| {
            !(cue.looping && cue.ticks.is_none() && cue.tick < tick && cast.contains(entity))
                || world.held_pose(*entity).is_some_and(|c| c == cue.animation)
                || (world.rise_state().is_lying(*entity)
                    && cotoroid_core::rise::rise_of(&cue.animation).is_some())
        });
    }

    /// Whether the latest snapshot has a conversation that takes over the
    /// play context (a bark does not).
    #[must_use]
    pub fn dialogue_active(&self) -> bool {
        matches!(
            self.current.control.context,
            PlayContext::Conversation { .. }
        ) || self
            .dialogue()
            .is_some_and(|d| d.kind != DialogueKind::Bark)
    }

    /// Sets the host option "stand in for the minigames" on the core world
    /// (ADR-0041).
    pub fn set_minigame_stand_in(&mut self, option: cotoroid_core::minigame::MinigameStandIn) {
        self.world.set_minigame_stand_in(option);
        self.forget_affordances();
    }

    /// The host skip option (ADR-0018 amendment 5).
    pub fn set_skip_policy(&mut self, policy: cotoroid_core::SkipPolicy) {
        self.world.set_skip_policy(policy);
        self.forget_affordances();
    }

    /// Whether a `SkipNode` would be accepted now: a conversation that takes
    /// over the play context, its line being spoken and not paused, and the
    /// content's flag (the view's `skippable`) or the host option `All`.
    #[must_use]
    pub fn dialogue_can_skip(&self) -> bool {
        if !self.dialogue_active() {
            return false;
        }
        self.dialogue().is_some_and(|d| {
            d.skippable
                || (self.world.skip_policy() == cotoroid_core::SkipPolicy::All
                    && !d.paused
                    && matches!(d.phase, DialoguePhase::Speaking { .. }))
        })
    }

    /// Whether the current entry's line has ended and a reply is awaited.
    #[must_use]
    pub fn dialogue_awaiting_reply(&self) -> bool {
        self.dialogue()
            .is_some_and(|d| d.phase == DialoguePhase::AwaitingReply && !d.paused)
    }

    /// The resolved text of the conversation in progress (the entry and the
    /// offered replies), from the core's pure `Query::DialogueText`. `None`
    /// without a conversation.
    #[must_use]
    pub fn dialogue_text(&self) -> Option<DialogueTextView> {
        self.world
            .query(&[Query::DialogueText])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::DialogueText(view) => view,
                _ => None,
            })
    }

    /// The current node and the leader: what a dialogue command needs.
    fn dialogue_target(&self) -> Result<(EntityId, DialogueNodeId), DialogueError> {
        let node = self.dialogue().ok_or(DialogueError::NoConversation)?.node;
        let actor = self.current.control.leader.ok_or(DialogueError::NoLeader)?;
        Ok((actor, node))
    }

    /// Queues a `SelectReply` for the current node of the latest snapshot,
    /// by the leader (`reply` is the 0-based index into the offered
    /// replies). It reaches the core with the next tick batch; the core
    /// validates it.
    ///
    /// # Errors
    ///
    /// No conversation in the latest snapshot, or no leader.
    pub fn select_reply(&mut self, reply: u32) -> Result<CommandId, DialogueError> {
        let (actor, node) = self.dialogue_target()?;
        let id = self.fresh_id();
        self.pending.push(Command::new(
            id,
            CoreCommand::SelectReply { actor, node, reply },
        ));
        Ok(id)
    }

    /// Queues a `SkipNode` for the current node, by the leader.
    ///
    /// # Errors
    ///
    /// No conversation in the latest snapshot, or no leader.
    pub fn skip_node(&mut self) -> Result<CommandId, DialogueError> {
        let (actor, node) = self.dialogue_target()?;
        let id = self.fresh_id();
        self.pending
            .push(Command::new(id, CoreCommand::SkipNode { actor, node }));
        Ok(id)
    }

    /// Queues an `AbortConversation` by the leader.
    ///
    /// # Errors
    ///
    /// No conversation in the latest snapshot, or no leader.
    pub fn abort_conversation(&mut self) -> Result<CommandId, DialogueError> {
        let (actor, _) = self.dialogue_target()?;
        let id = self.fresh_id();
        self.pending
            .push(Command::new(id, CoreCommand::AbortConversation { actor }));
        Ok(id)
    }

    /// Schedules a `SelectReply` of the leader for node number `node` with
    /// offered-reply index `reply` at core tick `tick` (verification
    /// scripts; same meaning as `cotoroid-cli module run --reply
    /// TICK:NODE:IDX`). Ids are assigned in call order, like
    /// [`Stepper::schedule_move`] and [`Stepper::schedule_steer`].
    ///
    /// # Errors
    ///
    /// [`DialogueError::NoLeader`] if the latest snapshot has no leader.
    pub fn schedule_reply(
        &mut self,
        tick: u64,
        node: u64,
        reply: u32,
    ) -> Result<CommandId, DialogueError> {
        let actor = self.current.control.leader.ok_or(DialogueError::NoLeader)?;
        Ok(self.schedule_command(
            tick,
            CoreCommand::SelectReply {
                actor,
                node: DialogueNodeId(node),
                reply,
            },
        ))
    }

    /// Schedules a `SelectReply` for node number `node` with offered-reply
    /// index `reply` at core tick `tick`, sent by **the leader of that tick**,
    /// not the leader now. This is what `cotoroid-cli module run
    /// --dialogue-choose` does (its driver answers as `snapshot.control.leader`),
    /// so the `reply words` it prints replay to the same hash when a
    /// `SetLeader` put another member in front (the opening of the Endar
    /// Spire has the leader switch to Trask). It is the same command and id
    /// as [`Stepper::schedule_reply`] whenever the leader has not changed.
    /// Without a leader at the tick nothing is sent (the id stays used).
    pub fn schedule_reply_by_leader(&mut self, tick: u64, node: u64, reply: u32) -> CommandId {
        let id = self.fresh_id();
        self.deferred_replies
            .push((tick, id, DialogueNodeId(node), reply));
        id
    }

    /// The frontend index of entity `id` (see [`Stepper::entity_count`]).
    #[must_use]
    pub fn index_of(&self, id: EntityId) -> Option<usize> {
        self.slots.iter().position(|s| *s == id)
    }

    /// The frontend index of the entity in core slot `slot` (an entity as an
    /// event's `values` name it, generation unsaid): the newest frontend
    /// index with that slot, as the slots only grow.
    #[must_use]
    pub fn index_of_slot(&self, slot: u32) -> Option<usize> {
        self.slots.iter().rposition(|s| s.index == slot)
    }

    /// The leader's affordances (ADR-0016 decision 5, ADR-0020), from the
    /// core's pure `Query::Affordances`, in its canonical order. Empty
    /// without a leader. A creature that is not drawn is left out (ADR-0029
    /// amendment 36): nobody can point at it, and its name stays unsaid.
    #[must_use]
    pub fn affordances(&self) -> Vec<Affordance> {
        self.with_affordances(<[Affordance]>::to_vec)
    }

    /// Runs `f` on the leader's affordances, which are worked out once until
    /// the world changes.
    pub fn with_affordances<R>(&self, f: impl FnOnce(&[Affordance]) -> R) -> R {
        self.affordances_within(0, f)
    }

    /// [`Self::with_affordances`] for what is only drawn (the hover outline, the hit-point bars,
    /// whether a creature is attackable or in sight for the HUD): a list worked out up to
    /// [`DISPLAY_AFFORDANCE_TICKS`] plain ticks ago will do. Working the list out walks every
    /// creature, door and placeable with a line-of-sight test each; done every tick for the HUD it
    /// was a large part of a frame. Commands are built from the fresh list.
    pub fn with_display_affordances<R>(&self, f: impl FnOnce(&[Affordance]) -> R) -> R {
        self.affordances_within(DISPLAY_AFFORDANCE_TICKS, f)
    }

    fn affordances_within<R>(&self, max_age: u32, f: impl FnOnce(&[Affordance]) -> R) -> R {
        let Some(actor) = self.current.control.leader else {
            return f(&[]);
        };
        let mut cache = self.affordance_cache.borrow_mut();
        if self.affordance_age.get() > max_age
            || !matches!(cache.as_ref(), Some((leader, _)) if *leader == actor)
        {
            // Whoever works the list out makes it fresh for every caller.
            *cache = None;
        }
        if cache.is_none() {
            let mut list = self
                .world
                .query(&[Query::Affordances { actor }])
                .into_iter()
                .find_map(|r| match r {
                    QueryResult::Affordances(list) => Some(list),
                    _ => None,
                })
                .unwrap_or_default();
            list.retain(|one| {
                one.kind != EntityKind::Creature || self.world.object_rendered(one.target)
            });
            *cache = Some((actor, list));
            self.affordance_age.set(0);
        }
        f(cache.as_ref().map_or(&[], |(_, list)| list.as_slice()))
    }

    /// The hit-point bars of the creatures the leader regards as hostile
    /// (affordances' `hostile`), with the core's status of each. Empty without
    /// a leader.
    #[must_use]
    pub fn hp_bars(&self) -> Vec<crate::input::HpBar> {
        let Some(actor) = self.current.control.leader else {
            return Vec::new();
        };
        if let Some((leader, bars)) = self.hp_bar_cache.borrow().as_ref()
            && *leader == actor
        {
            return bars.clone();
        }
        let list = self.with_display_affordances(<[Affordance]>::to_vec);
        let bars: Vec<crate::input::HpBar> = list
            .iter()
            .filter_map(|a| {
                let index = self.index_of(a.target)?;
                let view = self.entity_view(index)?;
                if view.kind != EntityKind::Creature || view.dead {
                    return None;
                }
                let s = self.character_status(a.target)?;
                crate::input::hp_bar_of(
                    index,
                    a.hostile,
                    s.alive,
                    s.current_hp,
                    s.max_hp,
                    view.in_combat,
                )
            })
            .collect();
        *self.hp_bar_cache.borrow_mut() = Some((actor, bars.clone()));
        bars
    }

    /// Empties what was worked out from the world as it was: every call that can change the world ends here.
    fn forget_affordances(&mut self) {
        self.affordance_cache.get_mut().take();
        self.affordance_age.set(0);
        self.hp_bar_cache.get_mut().take();
        self.world_changes = self.world_changes.wrapping_add(1);
    }

    /// After a plain tick (no command applied): the kept affordances grow a tick older (a display
    /// caller may still use them, `with_display_affordances`); what depends on every tick is
    /// emptied as by [`Self::forget_affordances`].
    fn age_affordances(&mut self) {
        self.affordance_age
            .set(self.affordance_age.get().saturating_add(1));
        self.hp_bar_cache.get_mut().take();
        self.world_changes = self.world_changes.wrapping_add(1);
    }

    /// How many plain ticks old the kept affordances are (0 when fresh or none are kept).
    #[must_use]
    pub fn affordance_age(&self) -> u32 {
        self.affordance_age.get()
    }

    /// How many times the world changed in a way that empties the affordance and hit-point bar
    /// caches (`forget_affordances`); with the leader, the key of anything built from them.
    #[must_use]
    pub fn world_changes(&self) -> u64 {
        self.world_changes
    }

    /// The party leader now, if any (the key of the hit-point bars with `world_changes`).
    #[must_use]
    pub fn leader_id(&self) -> Option<EntityId> {
        self.current.control.leader
    }

    /// Queues `command` (an interaction built by an input adapter) for the
    /// next tick. The core validates it.
    pub fn queue(&mut self, command: CoreCommand) -> CommandId {
        let id = self.fresh_id();
        self.pending.push(Command::new(id, command));
        id
    }

    /// Queues the Classic object click on entity `index`
    /// ([`crate::input::click_command`]): `Attack` of the leader when the
    /// core's affordances make attacking its default action (a hostile,
    /// ADR-0022), else `Interact`; both replace the leader's queue.
    ///
    /// # Errors
    ///
    /// No entity at `index`, or no leader.
    pub fn interact(&mut self, index: usize) -> Result<CommandId, InteractError> {
        let target = *self.slots.get(index).ok_or(InteractError::UnknownEntity)?;
        let list = self.affordances();
        let command = crate::input::click_command(&self.current.control, &list, target)
            .ok_or(InteractError::NoLeader)?;
        Ok(self.queue(command))
    }

    /// Schedules an `Attack` of the leader on entity `index` at core tick
    /// `tick` (verification scripts; same meaning as `cotoroid-cli module
    /// run --attack TICK:#LEADER:#INDEX[:append]`). Ids continue in call
    /// order.
    ///
    /// # Errors
    ///
    /// No entity at `index`, or no leader.
    pub fn schedule_attack(
        &mut self,
        tick: u64,
        index: usize,
        append: bool,
    ) -> Result<CommandId, InteractError> {
        let target = *self.slots.get(index).ok_or(InteractError::UnknownEntity)?;
        let actor = self.current.control.leader.ok_or(InteractError::NoLeader)?;
        let queue = if append {
            QueueMode::Append
        } else {
            QueueMode::Replace
        };
        Ok(self.schedule_command(
            tick,
            CoreCommand::Attack {
                actor,
                target,
                queue,
            },
        ))
    }

    /// Queues the modern contextual key ([`crate::input::contextual_interact`]):
    /// `Interact` of the leader with the nearest available affordance.
    ///
    /// # Errors
    ///
    /// No leader, or nothing available.
    pub fn interact_nearest(&mut self) -> Result<CommandId, InteractError> {
        let list = self.affordances();
        let command = crate::input::contextual_interact(&self.current.control, &list)
            .ok_or(InteractError::NothingAvailable)?;
        Ok(self.queue(command))
    }

    /// Schedules an `Interact` of the leader with entity `index` at core
    /// tick `tick` (verification scripts; same meaning as `cotoroid-cli
    /// module run --interact TICK:#INDEX[:append]`). Ids continue in call
    /// order.
    ///
    /// # Errors
    ///
    /// No entity at `index`, or no leader.
    pub fn schedule_interact(
        &mut self,
        tick: u64,
        index: usize,
        append: bool,
    ) -> Result<CommandId, InteractError> {
        let target = *self.slots.get(index).ok_or(InteractError::UnknownEntity)?;
        let actor = self.current.control.leader.ok_or(InteractError::NoLeader)?;
        let queue = if append {
            QueueMode::Append
        } else {
            QueueMode::Replace
        };
        Ok(self.schedule_command(
            tick,
            CoreCommand::Interact {
                actor,
                target,
                queue,
            },
        ))
    }

    fn schedule_command(&mut self, tick: u64, command: CoreCommand) -> CommandId {
        let id = self.fresh_id();
        self.schedule.push(ScheduledCommand { tick, id, command });
        id
    }

    /// The nearest walkmesh point hit by the ray `origin + t * dir` (`t > 0`,
    /// frontend metres), over every face including non-walkable ones (so a
    /// click on a wall becomes a target the core rejects). `None` when the ray
    /// hits nothing or the world has no walkmesh.
    #[must_use]
    pub fn pick(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<[f64; 3]> {
        let mut best: Option<f64> = None;
        for tri in &self.pick_triangles {
            if let Some(t) = ray_triangle(origin, dir, tri)
                && best.is_none_or(|b| t < b)
            {
                best = Some(t);
            }
        }
        best.map(|t| {
            [
                origin[0] + dir[0] * t,
                origin[1] + dir[1] * t,
                origin[2] + dir[2] * t,
            ]
        })
    }

    /// The latest planned path of entity `index` in frontend metres (empty
    /// when it has none).
    #[must_use]
    pub fn path_m(&self, index: usize) -> Vec<[f64; 3]> {
        self.entity_view(index)
            .filter(|e| e.target.is_some())
            .and_then(|e| self.paths.get(&e.id))
            .map(|p| p.iter().map(|q| core_to_frontend_m(*q)).collect())
            .unwrap_or_default()
    }

    /// Adds `delta_secs` of frame time and runs the ticks it owes (see the
    /// module docs). Non-finite or negative deltas count as zero. Queued
    /// commands are handed to the first tick of the batch; if no tick runs they
    /// stay queued.
    pub fn advance(&mut self, delta_secs: f64) -> StepBatch {
        // The party selection screen is open and the scene holds the clock:
        // no time passes, queued commands are applied at the current tick.
        if self.clock_is_held() {
            return self.advance_held();
        }
        let mut batch = StepBatch::default();
        let delta_ns = if delta_secs.is_finite() && delta_secs > 0.0 {
            // Saturating float->int cast.
            (delta_secs * NANOS_PER_SEC).round() as u64
        } else {
            0
        };
        self.accumulator = self
            .accumulator
            .saturating_add(delta_ns.saturating_mul(u64::from(TICK_RATE_HZ)));

        let due = self.accumulator / TICK_COST;
        let remaining = self
            .config
            .tick_limit
            .map_or(u64::MAX, |limit| limit.saturating_sub(self.current.tick.0));
        let clamp = u64::from(self.config.max_steps_per_frame);
        let to_run = due.min(clamp).min(remaining);

        let mut ran = 0_u64;
        for _ in 0..to_run {
            // A screen that opened in this batch holds the rest of it.
            if self.clock_is_held() {
                break;
            }
            self.run_one_tick(&mut batch);
            ran += 1;
        }
        batch.ticks = u32::try_from(ran).unwrap_or(u32::MAX);

        if remaining == 0 || to_run == remaining {
            // Limit reached: nothing more will run, so don't bank time.
            self.accumulator = 0;
        } else {
            batch.dropped_ticks = due.saturating_sub(to_run);
            // Keep the sub-tick remainder only; discard owed-but-clamped ticks.
            self.accumulator %= TICK_COST;
        }
        batch
    }

    fn run_one_tick(&mut self, batch: &mut StepBatch) {
        let next = self.world.tick().0.saturating_add(1);
        // Held (a screen is open): only what was queued, applied without time.
        let held = self.clock_is_held();
        let mut commands = if self.config.scripted && !held {
            synthetic_script(next)
        } else {
            Vec::new()
        };
        if !held {
            commands.extend(
                self.schedule
                    .iter()
                    .filter(|c| c.tick == next)
                    .map(ScheduledCommand::envelope),
            );
            // A reply the CLI's `--dialogue-choose` driver would send: by the
            // leader of this tick, after the scripted commands.
            if let Some(actor) = self.current.control.leader {
                for (_, id, node, reply) in self.deferred_replies.iter().filter(|r| r.0 == next) {
                    commands.push(Command::new(
                        *id,
                        CoreCommand::SelectReply {
                            actor,
                            node: *node,
                            reply: *reply,
                        },
                    ));
                }
            }
        }
        commands.append(&mut self.pending);
        if let Some(run) = &self.recorded_run {
            commands = run.get(&self.world.tick().0).cloned().unwrap_or_default();
        }
        if !commands.is_empty() {
            self.command_log.push((Tick(next), commands.clone()));
        }
        let plain = !held && commands.is_empty();
        let (events, snapshot) = if held {
            self.world.apply(&commands)
        } else {
            self.world.step(&commands)
        };
        if plain {
            self.age_affordances();
        } else {
            self.forget_affordances();
        }
        // A line's own clips come right after it, before anything a script does.
        let mut line_clips = false;
        for event in &events {
            batch.counts.add(event);
            line_clips = match event {
                CoreEvent::DialogueNodeEntered { .. } => true,
                CoreEvent::DialogueCamera { .. } | CoreEvent::AnimationStarted { .. } => line_clips,
                _ => false,
            };
            self.note_cleared_actions(event);
            self.note_cast_events(event);
            match event {
                CoreEvent::PathPlanned {
                    entity, corners, ..
                } => {
                    self.paths.insert(*entity, corners.clone());
                }
                CoreEvent::TargetReached { entity, .. } => {
                    self.paths.remove(entity);
                }
                CoreEvent::EntityDestroyed { entity, .. } => {
                    self.paths.remove(entity);
                    self.animations.remove(entity);
                    self.model_loops.remove(entity);
                    self.door_sides.remove(entity);
                }
                CoreEvent::AnimationStarted {
                    tick,
                    entity,
                    animation,
                    looping,
                    speed_milli,
                    ticks,
                } => {
                    if line_clips {
                        self.line_cast.insert(*entity);
                    }
                    self.note_animation_started(
                        *tick,
                        *entity,
                        animation,
                        *looping,
                        *speed_milli,
                        *ticks,
                    );
                }
                CoreEvent::Died { tick, entity, .. } => self.note_died(*tick, *entity),
                CoreEvent::OpenStateChanged {
                    tick,
                    entity,
                    open,
                    by,
                } => self.note_open_state(*tick, *entity, *open, *by, &snapshot),
                CoreEvent::CommandResult { tick, id, outcome } => {
                    self.results.insert(*id, (*tick, *outcome));
                    if self.results.len() > RESULT_HISTORY {
                        self.results.pop_first();
                    }
                    self.last_result = Some((*id, *tick, *outcome));
                    if let CommandOutcome::Rejected(reason) = outcome {
                        self.last_reject = Some((*tick, *reason));
                    }
                }
                CoreEvent::DialogueNodeEntered {
                    tick,
                    speaker,
                    listener,
                    ..
                } => {
                    self.line_cast.extend(speaker.iter().chain(listener));
                    self.drop_looping_cues(*tick);
                }
                CoreEvent::DialogueEnded { tick, .. } => {
                    self.drop_looping_cues(*tick);
                    self.line_cast.clear();
                }
                _ => {}
            }
        }
        self.note_item_events(&events, &commands, &snapshot.control.party);
        self.note_store_events(&events);
        self.note_upgrade_events(&events);
        self.note_swoop_events(&events);
        self.note_forms_events(&events);
        self.note_combat_events(&events);
        self.note_combat_ui_events(&events);
        self.note_scripted_ready_events(&events);
        self.note_message_events(&events);
        self.note_player_messages();
        self.note_party_screen_events(&events);
        self.note_movie_events(&events);
        self.note_galaxy_map_events(&events);
        self.note_pazaak_events(&events);
        self.note_minigame_events(&events);
        self.note_created_events(&events);
        self.note_camera_events(&events);
        let module_changed = events
            .iter()
            .any(|e| matches!(e, CoreEvent::ModuleChanged { .. }));
        if let Some(log) = &mut self.event_log {
            log.extend(events.iter().cloned());
        }
        batch.events.extend(events);
        self.previous = std::mem::replace(&mut self.current, snapshot);
        self.note_locomotion(held);
        self.camera.sync(
            self.current
                .dialogue
                .as_ref()
                .and_then(|d| d.active_camera.as_ref()),
        );

        let prev_staged: std::collections::BTreeSet<cotoroid_protocol::EntityId> = self
            .previous
            .dialogue
            .as_ref()
            .and_then(|d| d.staging.as_ref())
            .map(|st| st.actors.iter().map(|a| a.entity).collect())
            .unwrap_or_default();
        let curr_staged: std::collections::BTreeSet<cotoroid_protocol::EntityId> = self
            .current
            .dialogue
            .as_ref()
            .and_then(|d| d.staging.as_ref())
            .map(|st| st.actors.iter().map(|a| a.entity).collect())
            .unwrap_or_default();
        for entity in prev_staged.symmetric_difference(&curr_staged) {
            self.animations.remove(entity);
        }
        self.drop_stunt_driven_cues();
        // A held creature shows its pose again.
        self.restore_poses();

        if module_changed {
            self.follow_module_change();
        }
    }

    /// A stunt clip that drives a staged actor ends its own cue (ADR-0033
    /// amendment 2): without one the actor takes cues, drawn in its own place.
    fn drop_stunt_driven_cues(&mut self) {
        let driven: Vec<cotoroid_protocol::EntityId> = self
            .current
            .dialogue
            .as_ref()
            .and_then(|d| d.staging.as_ref())
            .map(|st| {
                st.actors
                    .iter()
                    .filter(|a| a.clip.is_some())
                    .map(|a| a.entity)
                    .collect()
            })
            .unwrap_or_default();
        for entity in &driven {
            self.animations.remove(entity);
        }
    }

    /// Frontend-space position of entity `index`, interpolated between the
    /// previous and current snapshots by `alpha` (clamped to `[0, 1]`).
    /// `None` if there is no such entity.
    #[must_use]
    pub fn interpolated_position_m(&self, index: usize, alpha: f64) -> Option<[f64; 3]> {
        let now: &EntityView = self.entity_view(index)?;
        // A sound object a script placed elsewhere (`SoundObjectSetPosition`)
        // is there at once: what it plays in that tick starts there.
        let before = Self::view_of(&self.previous, now.id)
            .filter(|_| now.kind != EntityKind::Sound)
            .map_or(now.position, |e| e.position);
        Some(lerp_frontend_m(before, now.position, alpha.clamp(0.0, 1.0)))
    }

    /// Frontend yaw (radians about up) of entity `index`, interpolated along
    /// the shorter arc between the previous and current snapshots.
    #[must_use]
    pub fn interpolated_yaw(&self, index: usize, alpha: f64) -> Option<f64> {
        let now: &EntityView = self.entity_view(index)?;
        let before = Self::view_of(&self.previous, now.id).map_or(now.facing, |e| e.facing);
        // Signed shortest difference in facing units, as an i16 wrap.
        let diff = f64::from(now.facing.0.wrapping_sub(before.0) as i16);
        let units = f64::from(before.0) + diff * alpha.clamp(0.0, 1.0);
        let turns = (units / f64::from(Facing::UNITS_PER_TURN)).rem_euclid(1.0);
        Some(turns * std::f64::consts::TAU)
    }

    /// The latest animation cue of entity `index`, if a script started an
    /// animation on it.
    #[must_use]
    pub fn animation_cue(&self, index: usize) -> Option<&AnimationCue> {
        self.animations.get(self.slots.get(index)?)
    }

    /// Presentation animation state of entity `index`.
    #[must_use]
    pub fn entity_animation_state(&self, index: usize) -> Option<EntityAnimationState> {
        self.entity_animation_state_at(index, self.alpha())
    }

    /// Presentation animation state of entity `index` with an explicit render interpolation fraction.
    #[must_use]
    pub fn entity_animation_state_at(
        &self,
        index: usize,
        render_alpha: f64,
    ) -> Option<EntityAnimationState> {
        let view = self.entity_view(index)?;
        let mut state = self.pick_animation_state(view, render_alpha);
        if state.serial != 0 {
            let rest = self.pick_state(view, render_alpha, false);
            state.rest_body_candidates = rest.body_candidates;
            state.rest_head_candidates = rest.head_candidates;
        }
        // A3: while the clock is held (a panel is open) every loop freezes,
        // not only the cues.
        state.is_held = self.clock_is_held();
        // A4: a creature's resting loop starts at its own phase.
        if state.serial == 0
            && !state.locomotion
            && !view.dead
            && matches!(view.kind, EntityKind::Creature | EntityKind::Player)
        {
            state.phase_offset = idle_phase_offset(view.id);
        }
        Some(state)
    }

    /// The clip choice by priority: dead, moving, an active cue, a door or
    /// placeable at rest, a conversation pose, ready (in combat or with the
    /// weapon drawn), idle.
    fn pick_animation_state(&self, view: &EntityView, render_alpha: f64) -> EntityAnimationState {
        self.pick_state(view, render_alpha, true)
    }

    /// [`Self::pick_animation_state`], with the entity's cue left out when
    /// `with_cue` is false (the resting state under a cue).
    /// Whether a placeable destroyed by damage plays `die` and rests in
    /// `dead`. A destroyed container does not: it stays open to be
    /// emptied, and the footlocker and box models' `die`/`dead` clips move
    /// the whole model about a metre below the floor, which left it unseen
    /// but still picked. It rests in its open pose instead.
    pub fn shows_wrecked(&self, id: EntityId) -> bool {
        self.world.object_destroyed(id) && !self.world.destroyed_container(id)
    }

    fn pick_state(
        &self,
        view: &EntityView,
        render_alpha: f64,
        with_cue: bool,
    ) -> EntityAnimationState {
        // 1. Dead: a dead creature, or a placeable destroyed by damage
        // (`die`, then the `dead` loop; a model without them keeps its open
        // pose, as before). A bashed container is not wrecked here: it rests
        // open (see `shows_wrecked`).
        let wrecked = view.kind == EntityKind::Placeable && self.shows_wrecked(view.id);
        if view.dead || wrecked {
            if with_cue
                && let Some(cue) = self.animations.get(&view.id)
                && cue.condition == CueCondition::Dead
                && cue
                    .ticks
                    .is_none_or(|d| self.current.tick.0 < cue.tick.0.saturating_add(d))
            {
                return EntityAnimationState {
                    head_candidates: Vec::new(),
                    speed: 1.0,
                    ..self.cue_state(
                        cue,
                        if wrecked {
                            &["die", "dead", "open"]
                        } else {
                            &["die", "cdie"]
                        },
                        render_alpha,
                    )
                };
            }
            if wrecked {
                return EntityAnimationState::resting(&["dead", "open"], &[]);
            }
            return EntityAnimationState::resting(&["dead", "cdead"], &[]);
        }

        // 2. Moving. The clip plays at the stride rate of the measured ground
        // speed (A2); an entity held against a blocker plays its idle.
        if let Some(gait) = view.gait {
            let clips: Option<&[&str]> = match gait {
                Gait::Run => Some(&["run", "crun"]),
                Gait::Walk => Some(&["walk", "cwalk"]),
                Gait::Stop => None,
            };
            let track = self.stride.get(&view.id).filter(|t| t.gait == gait);
            if let Some(clips) = clips
                && !track.is_some_and(StrideTrack::is_stalled)
            {
                return EntityAnimationState {
                    speed: track.map_or(1.0, |t| t.ratio),
                    locomotion: true,
                    ..EntityAnimationState::resting(clips, &["pause1"])
                };
            }
        }

        // 3. Active Cue (a timed cue lasts one tick past its length: see
        // `CUE_CHAIN_GAP_TICKS`):
        if with_cue && let Some(cue) = self.animations.get(&view.id) {
            let active = cue.ticks.is_none_or(|d| {
                self.current.tick.0
                    < cue
                        .tick
                        .0
                        .saturating_add(d)
                        .saturating_add(CUE_CHAIN_GAP_TICKS)
            }) && match cue.condition {
                CueCondition::Any => true,
                CueCondition::Dead => view.dead,
                CueCondition::Open(target) => view.open == Some(target),
            };
            if active {
                let candidates: Vec<&str> = cue.candidates.iter().map(String::as_str).collect();
                return self.cue_state(cue, &candidates, render_alpha);
            }
        }

        // 4. Door or Placeable Resting State:
        if let Some(open) = view.open {
            match view.kind {
                EntityKind::Door => {
                    let clips: &[&str] = if open {
                        if self.door_sides.get(&view.id) == Some(&2) {
                            &["opened2", "opened1", "open"]
                        } else {
                            &["opened1", "opened2", "open"]
                        }
                    } else {
                        &["closed", "default"]
                    };
                    return EntityAnimationState::resting(clips, &[]);
                }
                EntityKind::Placeable => {
                    // A placeable that starts destroyed, activated or deactivated
                    // rests in that state's looping clip (animations.2da rows dead, on,
                    // off); the rest as before. One a script opened with
                    // `ANIMATION_PLACEABLE_OPEN` rests open, one it closed with
                    // `_CLOSE` rests closed.
                    let state = self.world.placeable_animation_state(view.id);
                    let clips: &[&str] = if state != 2 && (open || state == 1) {
                        &["open", "default"]
                    } else {
                        match state {
                            3 => &["dead", "default"],
                            4 => &["on", "default"],
                            5 => &["off", "default"],
                            _ => &["close", "default", "off"],
                        }
                    };
                    // A placeable shown with a creature body (the seated patrons of
                    // the Tatooine lodges) has none of these clips. A script loops its
                    // seated `animloop01` at load for a set time, and that cue is gone
                    // after a conversation line, a load or the time running out; the
                    // body then stood in its bind pose. It rests in that loop instead.
                    // So does any placeable whose model has none of
                    // the resting clips but has loops (the Manaan sea floor's sharks,
                    // looped for one 20 s cycle on entry, then stopped mid-water): it
                    // rests in the loop a script last looped on it, else the first.
                    if let Some(rest) = self.resting_model_loop(view.id, clips) {
                        return EntityAnimationState::resting(&[rest], &[]);
                    }
                    return EntityAnimationState::resting(clips, &[]);
                }
                _ => {}
            }
        }

        // 5. Conversation Speaker / Listener (A7): the speaker talks while a
        // line is spoken and listens while the player chooses a reply; the
        // owner, the node's listener and the player listen. A fighter that a
        // cutscene holds in the ready stance (`scripted_ready`) keeps the
        // ready body loop in any of these roles; the speaker's head layer
        // still talks.
        let scripted_ready = self.scripted_ready_now(view.id);
        match self.conversation_role(view) {
            Some(ConversationRole::Speaking) => {
                let mut state = EntityAnimationState::resting(
                    &["tlknorm", "pause1", "cpause1"],
                    &["tlknorm", "pause1"],
                );
                if scripted_ready {
                    state.body_candidates = Self::ready_stance(view).body_candidates;
                }
                return state;
            }
            Some(ConversationRole::Listening) if !scripted_ready => {
                return EntityAnimationState::resting(
                    &["listen", "pause1", "cpause1"],
                    &["listen", "pause1"],
                );
            }
            Some(ConversationRole::Listening) | None => {}
        }

        // 6. Default Creature / Player Resting Idle:
        if view.in_combat || scripted_ready || self.weapon_drawn_now(view.id) {
            Self::ready_stance(view)
        } else {
            EntityAnimationState::resting(&["pause1", "cpause1", "default"], &["pause1"])
        }
    }

    /// The loop a placeable `id` rests in when its model has none of `clips`:
    /// the `animloop*` clip a script last looped on
    /// it if the model has it, else [`SEATED_LOOP`] if the model has that;
    /// `None` when the model has a resting clip or neither loop.
    fn resting_model_loop(&self, id: EntityId, clips: &[&str]) -> Option<&str> {
        let has = |c: &str| self.world.entity_has_clip(id, c);
        if clips.iter().any(|c| has(c)) {
            return None;
        }
        self.model_loops
            .get(&id)
            .map(String::as_str)
            .filter(|c| has(c))
            .or_else(|| has(SEATED_LOOP).then_some(SEATED_LOOP))
    }

    /// The combat ready loop for the wield of `view`.
    fn ready_stance(view: &EntityView) -> EntityAnimationState {
        if view.combat_wield == 0 {
            EntityAnimationState::resting(&["creadyr", "cpause1", "pause1"], &["pause1"])
        } else {
            let w = view.combat_wield;
            let ready = format!("g{w}r1");
            EntityAnimationState::resting(
                &[&ready, "g8r1", "creadyr", "pause1", "cpause1"],
                &["pause1"],
            )
        }
    }

    /// The state of an active cue: the core's elapsed time (frozen while the
    /// clock is held) at the cue's speed.
    fn cue_state(
        &self,
        cue: &AnimationCue,
        body: &[&str],
        render_alpha: f64,
    ) -> EntityAnimationState {
        let is_held = self.clock_is_held();
        let elapsed_ticks = self.current.tick.0.saturating_sub(cue.tick.0);
        let alpha = if is_held { 0.0 } else { render_alpha };
        let base_seconds = (elapsed_ticks as f64 + alpha) / 60.0;
        let elapsed_seconds = (base_seconds * (cue.speed_milli as f64 / 1000.0)) as f32;
        EntityAnimationState {
            serial: cue.serial,
            looping: cue.looping,
            speed: (cue.speed_milli as f32) / 1000.0,
            elapsed_seconds,
            is_held,
            ..EntityAnimationState::resting(body, &["pause1"])
        }
    }

    /// Sets the animations that hide the held items, read once when a session
    /// opens.
    pub fn set_held_item_clips(&mut self, clips: HeldItemClips) {
        self.held_item_clips = clips;
    }

    /// Whether the held items are hidden while a body plays `clip`
    /// (ADR-0033 amendment 5).
    #[must_use]
    pub fn clip_hides_held_items(&self, clip: &str) -> bool {
        self.held_item_clips.hides(clip)
    }

    /// (ADR-0031) Equipped right-hand weapon model resref for entity `index`, if any.
    #[must_use]
    pub fn entity_right_weapon_model(&self, index: usize) -> Option<&str> {
        self.entity_view(index)?.right_weapon_model.as_deref()
    }

    /// (ADR-0031) Equipped left-hand weapon model resref for entity `index`, if any.
    #[must_use]
    pub fn entity_left_weapon_model(&self, index: usize) -> Option<&str> {
        self.entity_view(index)?.left_weapon_model.as_deref()
    }

    /// Handle of entity `index` (also after it was destroyed).
    #[must_use]
    pub fn entity_id(&self, index: usize) -> Option<EntityId> {
        self.slots.get(index).copied()
    }

    /// Determinism hash of every event since tick 0 plus the latest snapshot,
    /// computed by the core's own `determinism_hash`. `Ok(None)` unless the
    /// stepper was created `scripted` or `record` (only those keep the event
    /// log).
    ///
    /// # Errors
    ///
    /// Propagates the core's serialisation error (not expected).
    pub fn determinism_hash(&self) -> Result<Option<String>, CoreError> {
        self.event_log
            .as_ref()
            .map(|log| determinism_hash(log, &self.current))
            .transpose()
    }
}

/// Möller-Trumbore ray/triangle intersection (frontend floats; presentation
/// only). Returns the ray parameter `t > 0` of the hit, both faces count.
fn ray_triangle(origin: [f64; 3], dir: [f64; 3], tri: &[[f64; 3]; 3]) -> Option<f64> {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let e1 = sub(tri[1], tri[0]);
    let e2 = sub(tri[2], tri[0]);
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(origin, tri[0]);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t > 1e-9).then_some(t)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_core_slot_finds_its_frontend_index() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        let stepper = super::Stepper::with_world(loaded.world, super::StepperConfig::new(0));
        assert!(stepper.entity_count() > 1);
        for (i, id) in stepper.slots.iter().enumerate() {
            assert_eq!(stepper.index_of_slot(id.index), Some(i));
        }
        assert_eq!(stepper.index_of_slot(u32::MAX), None);
    }

    #[test]
    fn the_clips_key_follows_the_candidate_lists_only() {
        let a = EntityAnimationState {
            body_candidates: vec!["walk".into(), "pause1".into()],
            head_candidates: vec!["pause1".into()],
            ..EntityAnimationState::default()
        };
        let mut b = a.clone();
        b.serial = 7;
        b.elapsed_seconds = 1.5;
        b.speed = 2.0;
        assert_eq!(
            a.clips_key(),
            b.clips_key(),
            "timing does not change the key"
        );
        let mut c = a.clone();
        c.body_candidates = vec!["walkpause1".into()];
        assert_ne!(a.clips_key(), c.clips_key(), "names are kept apart");
        let mut d = a.clone();
        d.rest_body_candidates = vec!["pause1".into()];
        assert_ne!(a.clips_key(), d.clips_key(), "the resting lists count");
        let mut e = a.clone();
        e.head_candidates = vec![];
        e.rest_head_candidates = vec!["pause1".into()];
        assert_ne!(a.clips_key(), e.clips_key(), "each list is its own");
        assert!(a.clips_key() < 1 << 52);
    }

    #[test]
    fn the_frame_numbers_hold_the_whole_state() {
        let s = EntityAnimationState {
            serial: 42,
            looping: false,
            speed: 1.25,
            elapsed_seconds: 0.5,
            is_held: true,
            locomotion: true,
            phase_offset: 0.25,
            body_candidates: vec!["run".into()],
            ..EntityAnimationState::default()
        };
        let n = s.frame_numbers();
        assert_eq!(n[..7], [42.0, 0.0, 1.25, 0.5, 1.0, 1.0, 0.25]);
        #[allow(clippy::cast_precision_loss)]
        let key = s.clips_key() as f64;
        assert_eq!(n[7], key);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let back = n[7] as u64;
        assert_eq!(back, s.clips_key(), "the key survives the f64");
    }
    use cotoroid_core::run_synthetic;
    use cotoroid_protocol::ScriptObject;

    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn stepper(seed: u64) -> Stepper {
        Stepper::new(StepperConfig::new(seed))
    }

    fn scripted(seed: u64, limit: u64) -> Stepper {
        Stepper::new(StepperConfig {
            scripted: true,
            tick_limit: Some(limit),
            ..StepperConfig::new(seed)
        })
    }

    // ---- axis mapping and units ----

    #[test]
    fn axis_mapping_is_x_to_x_z_to_y_and_y_to_minus_z() {
        assert_eq!(
            core_to_frontend_m(Position::new(1000, 0, 0)),
            [1.0, 0.0, 0.0]
        );
        assert_eq!(
            core_to_frontend_m(Position::new(0, 0, 2000)),
            [0.0, 2.0, 0.0]
        );
        assert_eq!(
            core_to_frontend_m(Position::new(0, 3000, 0)),
            [0.0, 0.0, -3.0]
        );
    }

    #[test]
    fn axis_mapping_preserves_handedness() {
        // cross(core X, core Y) must equal core Z after mapping.
        let x = core_to_frontend_m(Position::new(1000, 0, 0));
        let y = core_to_frontend_m(Position::new(0, 1000, 0));
        let z = core_to_frontend_m(Position::new(0, 0, 1000));
        let cross = [
            x[1] * y[2] - x[2] * y[1],
            x[2] * y[0] - x[0] * y[2],
            x[0] * y[1] - x[1] * y[0],
        ];
        assert_eq!(cross, z);
    }

    #[test]
    fn mm_metre_round_trip_is_exact_for_whole_millimetres() {
        for p in [
            Position::new(0, 0, 0),
            Position::new(1, -1, 1),
            Position::new(-9_999, 12_345, -777),
            Position::new(999_999_999, -999_999_999, 123_456_789),
        ] {
            assert_eq!(frontend_m_to_core(core_to_frontend_m(p)), Some(p));
        }
    }

    #[test]
    fn frontend_to_core_rounds_to_nearest_mm() {
        assert_eq!(
            frontend_m_to_core([0.0014, 0.0, 0.0]),
            Some(Position::new(1, 0, 0))
        );
        assert_eq!(
            frontend_m_to_core([0.0016, 0.0, 0.0]),
            Some(Position::new(2, 0, 0))
        );
    }

    #[test]
    fn frontend_to_core_rounds_exact_halves_to_even() {
        // 0.0625 m = 62.5 mm and 0.1875 m = 187.5 mm are exact binary
        // fractions, so these are true ties (ADR-0006 decision 3).
        let x = |m: f64| frontend_m_to_core([m, 0.0, 0.0]).unwrap().x_mm;
        assert_eq!(x(0.0625), 62);
        assert_eq!(x(0.1875), 188);
        assert_eq!(x(-0.0625), -62);
        assert_eq!(x(-0.1875), -188);
        assert_eq!(x(0.0005), 0, "0.0005 * 1000 rounds to exactly 0.5");
        assert_eq!(x(0.0015), 2, "1.5 mm rounds to even 2");
        assert_eq!(x(0.0025), 2, "2.5 mm rounds to even 2");
        // Same rule on the other axes (y comes from -z, z from y).
        let p = frontend_m_to_core([0.0, 0.0625, -0.1875]).unwrap();
        assert_eq!((p.y_mm, p.z_mm), (188, 62));
        // The shared helper agrees with the content quantiser for f32 input.
        for m in [0.0625_f32, 0.1875, -2.5e-3, 1.234_567, 123.456_79] {
            assert_eq!(
                frontend_m_to_core([f64::from(m), 0.0, 0.0]).unwrap().x_mm,
                i64::from(cotoroid_core::quantise_mm(m)),
                "{m}"
            );
        }
    }

    // ---- module worlds ----

    fn synthetic_module_stepper(record: bool) -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(
            loaded.world,
            StepperConfig {
                record,
                ..StepperConfig::new(0)
            },
        )
    }

    #[test]
    fn pick_hits_the_walkmesh_from_above() {
        let s = synthetic_module_stepper(false);
        // Godot (x, y, z) = core (x, -z, y): straight down onto core (1.5, 2.5).
        let hit = s.pick([1.5, 10.0, -2.5], [0.0, -1.0, 0.0]).unwrap();
        assert!((hit[0] - 1.5).abs() < 1e-9 && (hit[2] + 2.5).abs() < 1e-9);
        assert!(hit[1].abs() < 1e-9, "floor of room 0 is at height 0");
        // On the ramp the hit height follows the slope.
        let ramp = s.pick([8.0, 10.0, -2.0], [0.0, -1.0, 0.0]).unwrap();
        assert!((ramp[1] - 0.5).abs() < 1e-6, "{ramp:?}");
        assert!(s.pick([1.5, 10.0, -2.5], [0.0, 1.0, 0.0]).is_none());
        assert!(
            stepper(1)
                .pick([0.0, 10.0, 0.0], [0.0, -1.0, 0.0])
                .is_none()
        );
        assert_eq!(s.player_index(), Some(0));
    }

    #[test]
    fn click_to_move_reaches_the_target_and_matches_the_core_reference() {
        let mut s = synthetic_module_stepper(true);
        let target = s.pick([11.5, 10.0, -3.5], [0.0, -1.0, 0.0]).unwrap();
        s.move_to(0, target).unwrap();
        for _ in 0..600 {
            s.advance(DT);
        }
        let player = &s.snapshot().entities[0];
        assert_eq!(player.position, Position::new(11_500, 3_500, 1_000));
        assert!(s.path_m(0).is_empty(), "path dropped on arrival");
        // Pure-Rust reference: the same command at tick 1.
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let world =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap()
                .world;
        let script = [ScheduledCommand {
            tick: 1,
            id: CommandId(1),
            command: CoreCommand::MoveIntent {
                entity: EntityId::new(0, 0),
                target: frontend_m_to_core(target).unwrap(),
            },
        }];
        let expected = cotoroid_core::run_scheduled(world, &script, 600).unwrap();
        assert_eq!(
            s.determinism_hash().unwrap().as_deref(),
            Some(expected.hash.as_str())
        );
    }

    #[test]
    fn scheduled_moves_and_rejections_are_reported() {
        let mut s = synthetic_module_stepper(true);
        s.schedule_move(2, 0, Position::new(3_500, 500, 0)).unwrap();
        s.schedule_move(3, 0, Position::new(2_000, 3_500, 0))
            .unwrap();
        assert_eq!(
            s.schedule_move(1, 99, Position::new(0, 0, 0)),
            Err(MoveError::UnknownEntity)
        );
        s.advance(DT);
        s.advance(DT);
        assert_eq!(
            s.last_reject(),
            Some((Tick(2), RejectReason::TargetOffMesh))
        );
        s.advance(DT);
        assert!(!s.path_m(0).is_empty(), "path planned at tick 3");
        let yaw = s.interpolated_yaw(0, 1.0).unwrap();
        assert!((0.0..std::f64::consts::TAU).contains(&yaw));
    }

    #[test]
    fn yaw_interpolates_along_the_short_arc() {
        assert_eq!(facing_to_yaw(Facing(0)), 0.0);
        assert!((facing_to_yaw(Facing(16_384)) - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let s = stepper(1);
        assert_eq!(s.interpolated_yaw(0, 0.5), Some(0.0));
        assert_eq!(s.interpolated_yaw(5, 0.5), None);
    }

    #[test]
    fn non_finite_targets_are_refused_and_huge_ones_saturate() {
        assert_eq!(frontend_m_to_core([f64::NAN, 0.0, 0.0]), None);
        assert_eq!(frontend_m_to_core([0.0, f64::INFINITY, 0.0]), None);
        assert_eq!(frontend_m_to_core([0.0, 0.0, f64::NEG_INFINITY]), None);
        let huge = frontend_m_to_core([1e30, 0.0, 0.0]).unwrap();
        assert_eq!(huge.x_mm, i64::MAX);
    }

    #[test]
    fn negative_zero_maps_to_zero() {
        assert_eq!(
            frontend_m_to_core([-0.0, -0.0, 0.0]),
            Some(Position::new(0, 0, 0))
        );
    }

    // ---- accumulator ----

    #[test]
    fn steady_sixty_hz_frames_give_exactly_one_tick_each() {
        let mut s = stepper(1);
        for frame in 1..=10_000u64 {
            let batch = s.advance(DT);
            assert_eq!(batch.ticks, 1, "frame {frame}");
            assert_eq!(batch.dropped_ticks, 0);
        }
        assert_eq!(s.tick(), Tick(10_000));
    }

    #[test]
    fn double_rate_frames_give_a_tick_every_other_frame() {
        let mut s = stepper(1);
        let ticks: Vec<u32> = (0..6).map(|_| s.advance(DT / 2.0).ticks).collect();
        // 0.5 tick per frame. The half-tick delta rounds down to whole
        // nanoseconds, so the third tick lands a frame later than ideal;
        // time is never invented, only deferred.
        assert!((2..=3).contains(&ticks.iter().sum::<u32>()), "{ticks:?}");
        assert!(ticks.iter().all(|&t| t <= 1));
    }

    #[test]
    fn irregular_frames_conserve_total_time() {
        let mut s = stepper(1);
        let deltas = [0.005, 0.031, 0.0, 0.016, 0.050, 0.007, 0.0201, 0.012];
        let mut ran = 0u64;
        let mut total = 0.0;
        for d in deltas.iter().cycle().take(400) {
            total += d;
            ran += u64::from(s.advance(*d).ticks);
        }
        let expected = (total * 60.0).floor() as u64;
        assert!(
            ran.abs_diff(expected) <= 1,
            "ran {ran}, expected ~{expected}"
        );
        assert!(s.alpha() >= 0.0 && s.alpha() < 1.0);
    }

    #[test]
    fn long_stall_is_clamped_and_does_not_spiral() {
        let mut s = Stepper::new(StepperConfig {
            max_steps_per_frame: 5,
            ..StepperConfig::new(1)
        });
        let batch = s.advance(10.0); // owes 600 ticks
        assert_eq!(batch.ticks, 5);
        assert_eq!(batch.dropped_ticks, 595);
        // The backlog is gone: the next normal frame runs one tick, not more.
        let next = s.advance(DT);
        assert_eq!(next.ticks, 1);
        assert_eq!(next.dropped_ticks, 0);
        assert!(s.alpha() < 1.0);
    }

    #[test]
    fn bad_deltas_count_as_zero() {
        let mut s = stepper(1);
        for d in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0] {
            assert_eq!(s.advance(d).ticks, 0, "{d}");
        }
        assert_eq!(s.tick(), Tick(0));
    }

    #[test]
    fn tick_limit_stops_stepping_exactly() {
        let mut s = Stepper::new(StepperConfig {
            tick_limit: Some(7),
            ..StepperConfig::new(1)
        });
        let first = s.advance(1.0); // owes 60 but clamp is 8, limit is 7
        assert_eq!(first.ticks, 7);
        assert_eq!(s.tick(), Tick(7));
        assert_eq!(s.advance(1.0).ticks, 0);
        assert_eq!(s.tick(), Tick(7));
    }

    // ---- interpolation ----

    #[test]
    fn alpha_tracks_the_sub_tick_remainder() {
        let mut s = stepper(1);
        s.advance(DT * 1.5);
        assert!((s.alpha() - 0.5).abs() < 1e-6, "{}", s.alpha());
        s.advance(DT * 0.25);
        assert!((s.alpha() - 0.75).abs() < 1e-6, "{}", s.alpha());
    }

    #[test]
    fn alpha_after_adds_elapsed_render_time_and_clamps() {
        let mut s = stepper(1);
        s.advance(DT * 1.25); // alpha 0.25
        assert!((s.alpha_after(0.0) - 0.25).abs() < 1e-6);
        assert!((s.alpha_after(DT * 0.5) - 0.75).abs() < 1e-6);
        assert_eq!(s.alpha_after(10.0), 1.0);
        assert!((s.alpha_after(-5.0) - 0.25).abs() < 1e-6);
        assert!((s.alpha_after(f64::NAN) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn alpha_after_ignores_render_time_while_the_clock_is_held() {
        let mut s = stepper(1);
        s.advance(DT * 1.25); // alpha 0.25
        s.set_hold_clock_for_screens(true);
        s.set_tactical_pause(true);
        assert!(s.clock_is_held());
        for extra in [0.0, DT * 0.3, DT * 0.6, DT * 0.9] {
            assert!((s.alpha_after(extra) - 0.25).abs() < 1e-6, "{extra}");
        }
        s.set_tactical_pause(false);
        assert!((s.alpha_after(DT * 0.5) - 0.75).abs() < 1e-6);
    }

    #[test]
    fn interpolation_blends_previous_and_current_snapshots() {
        let mut s = stepper(2);
        s.advance(DT); // tick 1; entity is moving (wander target set at spawn)
        let prev = s.previous_snapshot().entities[0].position;
        let cur = s.snapshot().entities[0].position;
        assert_ne!(prev, cur, "synthetic entity should be moving");
        let at0 = s.interpolated_position_m(0, 0.0).unwrap();
        let at1 = s.interpolated_position_m(0, 1.0).unwrap();
        let mid = s.interpolated_position_m(0, 0.5).unwrap();
        assert_eq!(at0, core_to_frontend_m(prev));
        assert_eq!(at1, core_to_frontend_m(cur));
        for axis in 0..3 {
            assert!((mid[axis] - (at0[axis] + at1[axis]) / 2.0).abs() < 1e-12);
        }
        // Out-of-range alpha is clamped, unknown entity is None.
        assert_eq!(s.interpolated_position_m(0, 5.0).unwrap(), at1);
        assert_eq!(s.interpolated_position_m(0, -5.0).unwrap(), at0);
        assert!(s.interpolated_position_m(1, 0.5).is_none());
    }

    #[test]
    fn before_any_tick_position_is_the_spawn_position() {
        let s = stepper(3);
        let spawn = s.snapshot().entities[0].position;
        assert_eq!(
            s.interpolated_position_m(0, 0.7).unwrap(),
            core_to_frontend_m(spawn)
        );
        assert_eq!(s.previous_snapshot(), s.snapshot());
    }

    // ---- commands ----

    #[test]
    fn move_to_is_batched_and_applied_on_the_next_tick() {
        let mut s = stepper(4);
        s.move_to(0, [2.0, 0.0, -3.0]).unwrap();
        s.move_to(0, [4.0, 0.0, -1.0]).unwrap();
        assert_eq!(s.pending_commands().len(), 2);
        // No tick owed: commands stay queued.
        assert_eq!(s.advance(0.0).ticks, 0);
        assert_eq!(s.pending_commands().len(), 2);
        s.advance(DT);
        assert!(s.pending_commands().is_empty());
        // Last command wins: target is (4 m, 1 m) in core X/Y.
        assert_eq!(
            s.snapshot().entities[0].target,
            Some(Position::new(4000, 1000, 0))
        );
    }

    #[test]
    fn move_to_validates_index_and_finiteness_without_queueing() {
        let mut s = stepper(4);
        assert_eq!(s.move_to(1, [0.0; 3]), Err(MoveError::UnknownEntity));
        assert_eq!(
            s.move_to(0, [f64::NAN, 0.0, 0.0]),
            Err(MoveError::NonFiniteTarget)
        );
        assert!(s.pending_commands().is_empty());
    }

    #[test]
    fn core_rejection_is_reported_not_decided_here() {
        let mut s = stepper(4);
        s.move_to(0, [1e30, 0.0, 0.0]).unwrap(); // saturates, core rejects
        let batch = s.advance(DT);
        assert_eq!(batch.counts.rejected, 1);
        assert!(matches!(
            batch.events[0],
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(_),
                ..
            }
        ));
    }

    #[test]
    fn event_counts_match_the_event_list() {
        let mut s = stepper(5);
        let mut counts = EventCounts::default();
        let mut events = 0;
        for _ in 0..300 {
            let b = s.advance(DT);
            counts.moved += b.counts.moved;
            counts.reached += b.counts.reached;
            counts.rejected += b.counts.rejected;
            events += b.events.len() as u64;
        }
        assert_eq!(counts.moved + counts.reached + counts.rejected, events);
        assert!(counts.moved > 0);
    }

    // ---- hash parity with the CLI / core replay ----

    #[test]
    fn unscripted_stepper_has_no_hash() {
        let mut s = stepper(1);
        s.advance(DT);
        assert_eq!(s.determinism_hash().unwrap(), None);
    }

    #[test]
    fn scripted_steady_run_matches_core_replay_hash() {
        for (seed, ticks) in [(42u64, 600u64), (7, 1_000), (1, 0), (9, 1)] {
            let mut s = scripted(seed, ticks);
            for _ in 0..ticks {
                s.advance(DT);
            }
            let expected = run_synthetic(seed, ticks).unwrap().hash;
            assert_eq!(
                s.determinism_hash().unwrap().as_deref(),
                Some(expected.as_str()),
                "seed {seed} ticks {ticks}"
            );
            assert_eq!(s.tick(), Tick(ticks));
        }
    }

    #[test]
    fn scripted_hash_is_independent_of_frame_timing() {
        let (seed, ticks) = (42u64, 800u64);
        let expected = run_synthetic(seed, ticks).unwrap().hash;
        // Irregular deltas, including stalls that hit the per-frame clamp and
        // frames with no ticks: the limit makes the run stop at exactly `ticks`.
        let deltas = [0.0, 0.004, 0.016, 0.2, 0.033, 0.0167, 1.5, 0.001];
        let mut s = scripted(seed, ticks);
        let mut frames = 0;
        while s.tick().0 < ticks {
            s.advance(deltas[frames % deltas.len()]);
            frames += 1;
            assert!(frames < 100_000, "never reached the tick limit");
        }
        assert_eq!(s.tick(), Tick(ticks));
        assert_eq!(
            s.determinism_hash().unwrap().as_deref(),
            Some(expected.as_str())
        );
        // Stepping further does nothing.
        s.advance(5.0);
        assert_eq!(s.tick(), Tick(ticks));
    }

    #[test]
    fn scripted_hash_differs_for_different_seeds() {
        let hash = |seed| {
            let mut s = scripted(seed, 300);
            for _ in 0..300 {
                s.advance(DT);
            }
            s.determinism_hash().unwrap().unwrap()
        };
        assert_ne!(hash(1), hash(2));
    }

    // ---- v5: command identity, results, steering ----

    fn fresh_module_world() -> World {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .unwrap()
            .world
    }

    #[test]
    fn stepper_command_ids_increase_from_one() {
        let mut s = synthetic_module_stepper(true);
        let a = s.move_to(0, [1.5, 0.0, -2.5]).unwrap();
        let b = s.steer(0, Facing(0), Gait::Run).unwrap();
        let c = s
            .schedule_move(5, 0, Position::new(2_000, 2_000, 0))
            .unwrap();
        let d = s.schedule_steer(6, 0, Facing(100), Gait::Walk).unwrap();
        assert_eq!(
            [a, b, c, d],
            [CommandId(1), CommandId(2), CommandId(3), CommandId(4)]
        );
        // Refused calls queue nothing and use no id.
        assert!(s.move_to(99, [0.0; 3]).is_err());
        assert!(s.steer(99, Facing(0), Gait::Run).is_err());
        assert!(s.schedule_steer(1, 99, Facing(0), Gait::Run).is_err());
        assert_eq!(s.steer(0, Facing(0), Gait::Stop), Ok(CommandId(5)));
        assert_eq!(s.pending_commands().len(), 3);
        assert_eq!(s.pending_commands()[0].id, CommandId(1));
    }

    #[test]
    fn results_are_kept_per_command_id() {
        let mut s = synthetic_module_stepper(true);
        let creature = (0..s.entity_count())
            .find(|&i| s.entity_kind(i) == Some(EntityKind::Creature))
            .expect("the synthetic module has a creature");
        let ok = s.steer(0, Facing(0), Gait::Run).unwrap();
        let refused = s.steer(creature, Facing(0), Gait::Run).unwrap();
        assert_eq!(s.result(ok), None, "not stepped yet");
        s.advance(DT);
        assert!(matches!(
            s.result(ok),
            Some((Tick(1), CommandOutcome::Accepted { .. }))
        ));
        assert_eq!(
            s.result(refused),
            Some((Tick(1), CommandOutcome::Rejected(RejectReason::NotInParty)))
        );
        assert_eq!(s.last_reject(), Some((Tick(1), RejectReason::NotInParty)));
        assert_eq!(s.last_result().map(|(id, ..)| id), Some(refused));
        assert_eq!(s.entity_view(0).unwrap().gait, Some(Gait::Run));
        assert_eq!(s.control().leader, s.entity_id(0));
        assert_eq!(
            outcome_text(refused, &s.result(refused).unwrap().1),
            format!("#{} rejected: not_in_party", refused.0)
        );
        assert_eq!(control_text(s.control()), "leader 0:0  locks: none");
    }

    #[test]
    fn locks_and_rejections_have_readable_text() {
        assert_eq!(
            reject_name(RejectReason::InputLocked(LockKind::NoClicks)),
            "input_locked:no_clicks"
        );
        let control = ControlView {
            leader: Some(EntityId::new(3, 1)),
            party: vec![EntityId::new(3, 1)],
            solo: false,
            context: cotoroid_protocol::PlayContext::World,
            locks: vec![
                cotoroid_protocol::LockView {
                    kind: LockKind::NoClicks,
                    blocks: vec![CommandClass::Movement, CommandClass::Interaction],
                },
                cotoroid_protocol::LockView {
                    kind: LockKind::RestrictMode,
                    blocks: vec![],
                },
            ],
            camera: CameraOwner::Player,
        };
        assert_eq!(
            control_text(&control),
            "leader 3:1  locks: no_clicks[movement,interaction] restrict_mode[]"
        );
        assert_eq!(gait_from_name(" Walk "), Some(Gait::Walk));
        assert_eq!(gait_from_name("sprint"), None);
    }

    #[test]
    fn heading_from_frontend_dir_maps_the_four_axes() {
        // Godot -Z is "forward" (core +Y, facing 0).
        assert_eq!(heading_from_frontend_dir([0.0, -1.0]), Some(Facing(0)));
        assert_eq!(heading_from_frontend_dir([1.0, 0.0]), Some(Facing(49_152)));
        assert_eq!(heading_from_frontend_dir([-1.0, 0.0]), Some(Facing(16_384)));
        assert_eq!(heading_from_frontend_dir([0.0, 1.0]), Some(Facing(32_768)));
        // Only the direction matters.
        assert_eq!(heading_from_frontend_dir([0.0, -0.001]), Some(Facing(0)));
        assert_eq!(
            heading_from_frontend_dir([1e300, 0.0]),
            Some(Facing(49_152))
        );
        assert_eq!(heading_from_frontend_dir([-0.0, -1.0]), Some(Facing(0)));
    }

    #[test]
    fn heading_from_frontend_dir_maps_the_diagonals_to_the_odd_eighths() {
        // forward-right, forward-left, back-left, back-right.
        assert_eq!(heading_from_frontend_dir([1.0, -1.0]), Some(Facing(57_344)));
        assert_eq!(heading_from_frontend_dir([-1.0, -1.0]), Some(Facing(8_192)));
        assert_eq!(heading_from_frontend_dir([-1.0, 1.0]), Some(Facing(24_576)));
        assert_eq!(heading_from_frontend_dir([1.0, 1.0]), Some(Facing(40_960)));
    }

    #[test]
    fn heading_from_frontend_dir_refuses_zero_and_non_finite() {
        for dir in [
            [0.0, 0.0],
            [-0.0, 0.0],
            [f64::NAN, 1.0],
            [1.0, f64::NAN],
            [f64::INFINITY, 0.0],
            [0.0, f64::NEG_INFINITY],
        ] {
            assert_eq!(heading_from_frontend_dir(dir), None, "{dir:?}");
        }
    }

    #[test]
    fn recorded_command_log_replays_to_the_same_hash() {
        let mut s = synthetic_module_stepper(true);
        let target = s.pick([11.5, 10.0, -3.5], [0.0, -1.0, 0.0]).unwrap();
        s.schedule_steer(4, 0, Facing(16_384), Gait::Walk).unwrap();
        let ticks = 400_u64;
        for frame in 0..ticks {
            match frame {
                10 => {
                    s.steer(0, Facing(49_152), Gait::Run).unwrap();
                }
                120 => {
                    s.steer(0, Facing(57_344), Gait::Walk).unwrap();
                }
                200 => {
                    s.move_to(0, target).unwrap();
                }
                300 => {
                    s.steer(0, Facing(0), Gait::Stop).unwrap();
                }
                _ => {}
            }
            s.advance(DT);
        }
        assert_eq!(s.tick(), Tick(ticks));
        let log = s.command_log().to_vec();
        assert_eq!(log.len(), 5, "one entry per tick that had commands");
        assert!(log.windows(2).all(|w| w[0].0 < w[1].0));
        let hash = s.determinism_hash().unwrap().unwrap();
        assert_eq!(
            replay_command_log(fresh_module_world(), &log, ticks).unwrap(),
            hash
        );
        // Through the explicit file write and back.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands.json");
        assert!(!path.exists(), "nothing is written implicitly");
        s.write_command_log(&path).unwrap();
        let parsed = parse_command_log(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed, log);
        assert_eq!(
            replay_command_log(fresh_module_world(), &parsed, ticks).unwrap(),
            hash
        );
    }

    #[test]
    fn the_command_log_is_recorded_without_the_event_log() {
        let mut s = synthetic_module_stepper(false);
        s.steer(0, Facing(0), Gait::Run).unwrap();
        s.advance(DT);
        s.advance(DT);
        assert_eq!(s.command_log().len(), 1);
        assert_eq!(s.determinism_hash().unwrap(), None, "events are not kept");
        assert!(matches!(
            parse_command_log("{}"),
            Err(CommandLogError::Shape(_))
        ));
        assert!(parse_command_log("not json").is_err());
    }

    #[test]
    fn scripted_synthetic_commands_are_logged_with_their_ids() {
        let mut s = scripted(42, 300);
        for _ in 0..300 {
            s.advance(DT);
        }
        let logged: usize = s.command_log().iter().map(|(_, c)| c.len()).sum();
        let expected: usize = (1..=300).map(|t| synthetic_script(t).len()).sum();
        assert_eq!(logged, expected);
        assert!(logged > 0);
        let (tick, commands) = &s.command_log()[0];
        assert_eq!(commands, &synthetic_script(tick.0));
    }

    // ---- dialogue (protocol v6, ADR-0018) ----

    #[test]
    fn dialogue_commands_need_a_conversation_and_a_reply_can_be_scheduled() {
        let mut s = synthetic_module_stepper(true);
        assert!(s.dialogue().is_none());
        assert!(!s.dialogue_active());
        assert!(!s.dialogue_awaiting_reply());
        assert_eq!(s.dialogue_text(), None);
        // Nothing to answer, skip or abort: nothing is queued.
        assert_eq!(s.select_reply(0), Err(DialogueError::NoConversation));
        assert_eq!(s.skip_node(), Err(DialogueError::NoConversation));
        assert_eq!(s.abort_conversation(), Err(DialogueError::NoConversation));
        assert!(s.pending_commands().is_empty());
        // A scheduled reply takes the next id after the moves and steers,
        // in call order, and its envelope equals the core's.
        let mv = s.schedule_move(2, 0, Position::new(3_000, 500, 0)).unwrap();
        let steer = s.schedule_steer(3, 0, Facing(0), Gait::Run).unwrap();
        let reply = s.schedule_reply(7, 42, 1).unwrap();
        assert_eq!(
            (mv, steer, reply),
            (CommandId(1), CommandId(2), CommandId(3))
        );
        let actor = s.control().leader.unwrap();
        let expected = ScheduledCommand {
            tick: 7,
            id: CommandId(3),
            command: CoreCommand::SelectReply {
                actor,
                node: DialogueNodeId(42),
                reply: 1,
            },
        };
        for _ in 0..7 {
            s.advance(DT);
        }
        let (tick, commands) = s.command_log().last().unwrap();
        assert_eq!(*tick, Tick(7));
        assert_eq!(commands, &vec![expected.envelope()]);
        // With no conversation the core refuses the reply.
        assert_eq!(
            s.result(reply),
            Some((
                Tick(7),
                CommandOutcome::Rejected(RejectReason::NoConversation)
            ))
        );
    }

    #[test]
    fn scheduled_commands_of_a_tick_keep_their_schedule_order() {
        let mut s = synthetic_module_stepper(true);
        // Scheduled out of tick order, two in the same tick: the tick's
        // commands go to the core in the order they were scheduled, as the
        // CLI hands them over.
        s.schedule_reply(2, 9, 0).unwrap();
        s.schedule_steer(2, 0, Facing(0), Gait::Stop).unwrap();
        s.schedule_reply(1, 9, 0).unwrap();
        s.advance(DT);
        s.advance(DT);
        let log = s.command_log();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].0, Tick(1));
        let ids: Vec<u64> = log[1].1.iter().map(|c| c.id.0).collect();
        assert_eq!(ids, vec![1, 2]);
    }

    #[test]
    fn a_subtitle_page_break_is_never_shown() {
        // Synthetic narration with two breaks (the shape of K1CP's cutscene lines).
        let text = "First part here. ## Second. ##  Third and last part.";
        assert_eq!(
            subtitle_pages(text),
            vec!["First part here.", "Second.", "Third and last part."]
        );
        assert_eq!(subtitle_first_page(text), "First part here.");
        assert_eq!(subtitle_rest(text), "Second. ## Third and last part.");
        assert_eq!(subtitle_first_page("No break."), "No break.");
        assert_eq!(subtitle_rest("No break."), "");
        assert_eq!(subtitle_pages("No break."), vec!["No break."]);
        assert!(subtitle_pages(" ## ").is_empty());
        assert_eq!(subtitle_page(" ## ", 0, 10), "");
    }

    #[test]
    fn subtitle_pages_share_the_line_by_length() {
        // 16 + 7 + 20 = 43 characters over 430 ms: ends at 160, 230, 430.
        let pages = subtitle_pages("First part here. ## Second. ## Third and last part.");
        let at = |elapsed| subtitle_page_index(&pages, elapsed, 430);
        assert_eq!(at(0), 0);
        assert_eq!(at(159), 0);
        assert_eq!(at(160), 1);
        assert_eq!(at(229), 1);
        assert_eq!(at(230), 2);
        assert_eq!(at(429), 2);
        // Past the end (awaiting a reply) and an unknown length.
        assert_eq!(at(u64::MAX), 2);
        assert_eq!(subtitle_page_index(&pages, 5, 0), 0);
        assert_eq!(subtitle_page("A ## B", 1, 2), "B");
    }

    #[test]
    fn a_line_without_text_is_empty_not_a_placeholder() {
        assert_eq!(spoken_line(None), "");
        assert_eq!(spoken_line(Some("Hello".to_owned())), "Hello");
        assert_eq!(
            missing_line_warning(None, Some(42)).as_deref(),
            Some("no text for strref 42")
        );
        assert_eq!(missing_line_warning(None, None), None);
        assert_eq!(missing_line_warning(Some("x"), Some(42)), None);
    }

    #[test]
    fn dialogue_names_and_control_text_cover_the_new_variants() {
        for (reason, name) in [
            (RejectReason::NoConversation, "no_conversation"),
            (RejectReason::NotAwaitingReply, "not_awaiting_reply"),
            (RejectReason::StaleNode, "stale_node"),
            (RejectReason::NoSuchReply, "no_such_reply"),
            (RejectReason::NotSkippable, "not_skippable"),
            (RejectReason::DialoguePaused, "dialogue_paused"),
        ] {
            assert_eq!(reject_name(reason), name);
        }
        assert_eq!(class_name(CommandClass::Dialogue), "dialogue");
        assert_eq!(dialogue_kind_name(DialogueKind::Computer), "computer");
        assert_eq!(text_placeholder(Some(1234)), "[strref 1234]");
        assert_eq!(text_placeholder(None), "[no text]");
        assert_eq!(terminal_skill_of(Some(EntityKind::Creature)), "repair");
        assert_eq!(terminal_skill_of(Some(EntityKind::Placeable)), "computer");
        assert_eq!(terminal_skill_of(None), "computer");
        assert_eq!(reply_display_text(Some(String::new()), None), "[Continue]");
        assert_eq!(reply_display_text(Some("  \n".into()), None), "[Continue]");
        assert_eq!(reply_display_text(Some("Yes.".into()), Some(7)), "Yes.");
        assert_eq!(reply_display_text(None, Some(7)), "[strref 7]");
        let control = ControlView {
            leader: Some(EntityId::new(0, 0)),
            party: vec![EntityId::new(0, 0)],
            solo: false,
            context: PlayContext::Conversation {
                owner: cotoroid_protocol::ScriptObject::Entity(EntityId::new(2, 0)),
                speaker: None,
            },
            locks: vec![],
            camera: CameraOwner::Content,
        };
        assert_eq!(
            control_text(&control),
            "leader 0:0  locks: none  context: conversation  camera: content"
        );
    }

    // ---- presentation and animation state machine (protocol v12) ----

    #[test]
    fn animation_state_machine_gait_idle_walk_run_transitions() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();

        // 1. Idle
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["pause1", "cpause1", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(state.looping);
        assert_eq!(state.speed, 1.0);

        // 2. Steer Walk
        s.steer(player, Facing(0), Gait::Walk).unwrap();
        s.advance(DT);
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["walk", "cwalk", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(state.looping);

        // 3. Steer Run
        s.steer(player, Facing(0), Gait::Run).unwrap();
        s.advance(DT);
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["run", "crun", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(state.looping);

        // 4. Steer Stop -> Idle
        s.steer(player, Facing(0), Gait::Stop).unwrap();
        s.advance(DT);
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["pause1", "cpause1", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
    }

    /// The first of `list` the model has: what a frontend's player assigns.
    fn first_present(
        list: &[String],
        model: &cotoroid_core::script::animation::ModelAnimations,
    ) -> Option<String> {
        list.iter().find(|c| model.contains(c)).cloned()
    }

    #[test]
    fn a_death_cue_has_no_fixed_length_and_holds_while_dead() {
        // D2: the 90-tick length is gone. The cue lasts while the entity is
        // dead; the frontend plays `die` for the model's own length and holds
        // the last frame (module.gd clamps a cue that ran past its clip).
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let id = s.entity_id(player).unwrap();
        let tick = s.tick();
        s.note_died(tick, id);
        let cue = s.animation_cue(player).unwrap().clone();
        assert_eq!((cue.ticks, cue.looping), (None, false));
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.dead = true;
        }
        for _ in 0..1_000 {
            s.current.tick.0 += 1;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, cue.serial);
        assert_eq!(state.body_candidates, vec!["die", "cdie", "default"]);
        assert!(!state.looping);
        assert!(state.elapsed_seconds > 16.0, "{}", state.elapsed_seconds);
        // Raised: the cue no longer applies.
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.dead = false;
        }
        assert_eq!(s.entity_animation_state(player).unwrap().serial, 0);
    }

    #[test]
    fn a_door_and_a_placeable_cue_last_while_they_stay_in_the_new_state() {
        let mut s = synthetic_module_stepper(false);
        let idx = s
            .current
            .entities
            .iter()
            .position(|e| e.kind == EntityKind::Door)
            .expect("synthetic module has a door");
        let id = s.current.entities[idx].id;
        let tick = s.tick();
        let snapshot = s.current.clone();
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.open = Some(true);
        }
        s.note_open_state(tick, id, true, None, &snapshot);
        let cue = s.animation_cue(idx).unwrap().clone();
        assert_eq!((cue.ticks, cue.looping), (None, false));
        for _ in 0..1_000 {
            s.current.tick.0 += 1;
        }
        let state = s.entity_animation_state(idx).unwrap();
        assert_eq!(state.serial, cue.serial);
        assert_eq!(
            state.body_candidates,
            vec!["opening1", "opening2", "default"]
        );
        // It closes: the open cue no longer applies, the resting pose does.
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.open = Some(false);
        }
        let state = s.entity_animation_state(idx).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["closed", "default"]);

        // A placeable, by changing the door's kind in the view.
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.kind = EntityKind::Placeable;
            view.open = Some(true);
        }
        let snapshot = s.current.clone();
        s.note_open_state(tick, id, true, None, &snapshot);
        let state = s.entity_animation_state(idx).unwrap();
        assert_eq!(state.body_candidates, vec!["close2open", "open", "default"]);
        assert_eq!(s.animation_cue(idx).unwrap().ticks, None);
    }

    /// A placeable that starts destroyed, activated or deactivated rests in that
    /// state's clip; an ordinary one rests as before.
    #[test]
    fn a_placeable_rests_in_the_state_it_starts_in() {
        let mut s = synthetic_module_stepper(false);
        let idx = s
            .current
            .entities
            .iter()
            .position(|e| e.kind == EntityKind::Door)
            .expect("synthetic module has a door");
        let id = s.current.entities[idx].id;
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.kind = EntityKind::Placeable;
            view.open = Some(false);
        }
        for (state, first) in [
            (0, "close"),
            (1, "open"),
            (2, "close"),
            (3, "dead"),
            (4, "on"),
            (5, "off"),
            (9, "close"),
        ] {
            s.world.test_set_animation_state(id, state);
            let got = s.entity_animation_state(idx).unwrap();
            assert_eq!(got.body_candidates[0], first, "state {state}");
        }
    }

    /// A placeable destroyed by damage plays `die` (the open event of
    /// the same step does not replace it) and then rests in `dead`, whatever
    /// its open state.
    #[test]
    fn a_bashed_placeable_plays_die_and_rests_dead() {
        let mut s = synthetic_module_stepper(false);
        let idx = s
            .current
            .entities
            .iter()
            .position(|e| e.kind == EntityKind::Door)
            .expect("synthetic module has a door");
        let id = s.current.entities[idx].id;
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.kind = EntityKind::Placeable;
            view.open = Some(true);
        }
        s.world.test_set_destroyed(id);
        let tick = s.tick();
        s.note_died(tick, id);
        let snapshot = s.current.clone();
        s.note_open_state(tick, id, true, None, &snapshot);
        let state = s.entity_animation_state(idx).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["die", "dead", "open", "default"]
        );
        assert!(!state.looping);
        // Restored from a save: no cue, the resting `dead` loop.
        s.animations.remove(&id);
        let state = s.entity_animation_state(idx).unwrap();
        assert_eq!(state.body_candidates, vec!["dead", "open", "default"]);
        assert!(state.looping);
    }

    /// A bashed container gets no `die` cue and rests in its open
    /// pose (the footlocker's `dead` sinks it below the floor), both just
    /// bashed and restored from a save.
    #[test]
    fn a_bashed_container_rests_open_not_dead_pt98_1() {
        let mut s = synthetic_module_stepper(false);
        let idx = s
            .current
            .entities
            .iter()
            .position(|e| e.kind == EntityKind::Door)
            .expect("synthetic module has a door");
        let id = s.current.entities[idx].id;
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == id) {
            view.kind = EntityKind::Placeable;
            view.open = Some(true);
        }
        s.world.test_set_has_inventory(id, true);
        s.world.test_set_destroyed(id);
        s.world.test_set_open(id, true);
        assert!(s.world.destroyed_container(id));
        let tick = s.tick();
        s.note_died(tick, id);
        let snapshot = s.current.clone();
        s.note_open_state(tick, id, true, None, &snapshot);
        let state = s.entity_animation_state(idx).unwrap();
        assert!(
            !state
                .body_candidates
                .iter()
                .any(|c| c == "die" || c == "dead"),
            "{:?}",
            state.body_candidates
        );
        assert_eq!(state.body_candidates[0], "close2open");
        s.animations.remove(&id);
        let state = s.entity_animation_state(idx).unwrap();
        assert!(
            !state
                .body_candidates
                .iter()
                .any(|c| c == "die" || c == "dead"),
            "{:?}",
            state.body_candidates
        );
    }

    #[test]
    fn an_entity_in_the_snapshots_passing_list_reads_as_passed_through() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let id = s.entity_id(player).unwrap();
        assert!(!s.entity_passed_through(player));
        s.current.passing = vec![id];
        assert!(s.entity_passed_through(player));
        assert!(!s.entity_passed_through(usize::MAX));
        s.current.passing.clear();
        assert!(!s.entity_passed_through(player));
    }

    #[test]
    fn an_entity_in_the_snapshots_stealthed_list_reads_as_stealthed() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let id = s.entity_id(player).unwrap();
        assert!(!s.entity_stealthed(player));
        s.current.stealthed = vec![id];
        assert!(s.entity_stealthed(player));
        assert!(!s.entity_stealthed(usize::MAX));
    }

    #[test]
    fn nobody_can_point_at_a_creature_that_is_not_drawn() {
        let mut s = synthetic_module_stepper(false);
        let creatures = |s: &Stepper| {
            let list = s.affordances().into_iter();
            list.filter(|one| one.kind == EntityKind::Creature)
                .map(|one| one.target)
                .collect::<Vec<_>>()
        };
        let id = *creatures(&s)
            .first()
            .expect("a creature with something to do");
        assert!(s.world.set_object_rendered(id, false));
        s.advance(DT);
        assert!(!creatures(&s).contains(&id));
        assert!(!s.is_attackable(s.index_of(id).unwrap()));
        assert!(s.world.set_object_rendered(id, true));
        s.advance(DT);
        assert!(creatures(&s).contains(&id));
    }

    #[test]
    fn an_object_a_script_hid_reads_as_hidden_until_it_is_shown_again() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let id = s.entity_id(player).unwrap();
        assert!(!s.entity_hidden(player));
        assert!(s.world.set_object_rendered(id, false));
        s.advance(DT);
        assert!(s.entity_hidden(player));
        assert!(!s.entity_hidden(usize::MAX));
        assert!(s.world.set_object_rendered(id, true));
        s.advance(DT);
        assert!(!s.entity_hidden(player));
    }

    #[test]
    fn the_leaders_stealth_toggle_reads_the_snapshot_and_the_cores_refusal() {
        let mut s = synthetic_module_stepper(false);
        let leader = s.current.control.leader.expect("a leader");
        // No generator and no ranks: the core refuses entry as not allowed.
        assert_eq!(s.leader_stealth(), Some((false, false, "not_allowed")));
        // Stealthed in the snapshot: on, and nothing to refuse.
        s.current.stealthed = vec![leader];
        assert_eq!(s.leader_stealth(), Some((true, false, "")));
        s.current.control.leader = None;
        assert_eq!(s.leader_stealth(), None);
    }

    #[test]
    fn every_candidate_list_ends_in_the_terminal_default_the_core_resolver_uses() {
        // D5: the core's `plan()` resolves a clip through
        // `ModelAnimations::resolve`; the frontend's lists are the same
        // names with the same terminal, so a model with only `default` plays
        // `default` in both, and a model with the second name plays that.
        use cotoroid_core::script::animation::ModelAnimations;
        let only_default = ModelAnimations::from_lengths([("default".to_owned(), 0.5)]);
        let s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let id = s.entity_id(player).unwrap();
        let states = |s: &Stepper| {
            let mut out = vec![s.entity_animation_state(player).unwrap()];
            if let Some(view) = s.current.entities.iter().find(|e| e.id == id) {
                let mut v = view.clone();
                v.dead = true;
                out.push(s.pick_animation_state(&v, 0.0));
                let mut v = view.clone();
                v.gait = Some(Gait::Walk);
                out.push(s.pick_animation_state(&v, 0.0));
                let mut v = view.clone();
                v.gait = Some(Gait::Run);
                out.push(s.pick_animation_state(&v, 0.0));
                let mut v = view.clone();
                v.in_combat = true;
                out.push(s.pick_animation_state(&v, 0.0));
            }
            out
        };
        for st in states(&s) {
            assert_eq!(
                st.body_candidates.last().map(String::as_str),
                Some("default")
            );
            assert_eq!(
                first_present(&st.body_candidates, &only_default).as_deref(),
                Some("default")
            );
            let once = st
                .body_candidates
                .iter()
                .filter(|c| *c == "default")
                .count();
            assert_eq!(once, 1, "{:?}", st.body_candidates);
            if !st.head_candidates.is_empty() {
                assert_eq!(
                    st.head_candidates.last().map(String::as_str),
                    Some("default")
                );
            }
        }
        // The idle list, resolved by the core's resolver on a model with only
        // the second name, gives the same clip as the list does.
        let cpause = ModelAnimations::from_lengths([("cpause1".to_owned(), 2.0)]);
        let idle = s.entity_animation_state(player).unwrap();
        let names: Vec<&str> = idle.body_candidates.iter().map(String::as_str).collect();
        assert_eq!(
            first_present(&idle.body_candidates, &cpause),
            cpause.resolve(&names).map(|r| r.name)
        );
    }

    #[test]
    fn animation_state_machine_one_shot_cue_expires_to_idle() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        // Start a one-shot animation cue for 30 ticks
        s.cues += 1;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: s.cues,
                tick: s.tick(),
                animation: "bow".to_string(),
                candidates: vec!["bow".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(30),
                condition: CueCondition::Any,
            },
        );

        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, s.cues);
        assert_eq!(state.body_candidates, vec!["bow", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(!state.looping);
        assert_eq!(state.speed, 1.0);

        // Advance past 30 ticks: cue expires and returns to resting idle
        for _ in 0..35 {
            s.advance(DT);
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["pause1", "cpause1", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(state.looping);
    }

    #[test]
    fn a_timed_cue_outlasts_its_length_by_the_chain_gap_pt8_5() {
        // A script chain (`ActionPlayAnimation` then `ActionDoCommand` of itself)
        // queues the next clip one tick after the last one ends. The frontend must
        // not show the resting idle in that one tick.
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        s.cues += 1;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: s.cues,
                tick: s.tick(),
                animation: "disabled".to_string(),
                candidates: vec!["disabled".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(2),
                condition: CueCondition::Any,
            },
        );
        let serial = s.cues;
        let mut serials = Vec::new();
        for _ in 0..4 {
            serials.push(s.entity_animation_state(player).unwrap().serial);
            s.advance(DT);
        }
        // Ticks 0 and 1 are the clip, tick 2 is the gap tick, tick 3 is idle.
        assert_eq!(serials, vec![serial, serial, serial, 0]);
    }

    #[test]
    fn animation_state_machine_authoritative_cue_elapsed_time_and_clock_hold() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        // 1. Initial resting state: serial 0, elapsed 0.0, is_held false
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.elapsed_seconds, 0.0);
        assert!(!state.is_held);

        // 2. Start a one-shot animation cue at 1000 speed (1.0x)
        s.cues += 1;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: s.cues,
                tick: s.tick(),
                animation: "g8a1".to_string(),
                candidates: vec!["g8a1".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(60),
                condition: CueCondition::Any,
            },
        );

        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, s.cues);
        assert_eq!(state.elapsed_seconds, 0.0);
        assert!(!state.is_held);

        // Advance 15 ticks (15 / 60 = 0.25 s)
        for _ in 0..15 {
            s.advance(DT);
        }
        let state = s.entity_animation_state(player).unwrap();
        assert!((state.elapsed_seconds - 0.25).abs() < 1e-4);
        assert!(!state.is_held);

        // 3. Speed 2000 applies exactly once
        s.cues += 1;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: s.cues,
                tick: s.tick(),
                animation: "g8a1".to_string(),
                candidates: vec!["g8a1".to_string()],
                looping: false,
                speed_milli: 2000,
                ticks: Some(60),
                condition: CueCondition::Any,
            },
        );
        for _ in 0..15 {
            s.advance(DT);
        }
        let state = s.entity_animation_state(player).unwrap();
        // 15 ticks at 2.0x speed = 15/60 * 2.0 = 0.50 s
        assert!((state.elapsed_seconds - 0.50).abs() < 1e-4);

        // Render interpolation: intermediate render_alpha smoothly scales elapsed_seconds
        let state_alpha_0 = s.entity_animation_state_at(player, 0.0).unwrap();
        let state_alpha_5 = s.entity_animation_state_at(player, 0.5).unwrap();
        let state_alpha_1 = s.entity_animation_state_at(player, 1.0).unwrap();
        assert!((state_alpha_0.elapsed_seconds - 0.50).abs() < 1e-4);
        assert!((state_alpha_5.elapsed_seconds - 0.5166667).abs() < 1e-4);
        assert!((state_alpha_1.elapsed_seconds - 0.5333333).abs() < 1e-4);

        // 4. Clock hold freezes elapsed time without wall-clock drift
        s.screen.hold_clock = true;
        s.items.inventory_open = true;
        assert!(s.clock_is_held());

        let frozen_elapsed = s.entity_animation_state(player).unwrap().elapsed_seconds;
        let state = s.entity_animation_state(player).unwrap();
        assert!(state.is_held);
        assert_eq!(state.elapsed_seconds, frozen_elapsed);

        // When clock is held, render interpolation alpha is ignored (frozen at 0.0)
        let held_state_with_alpha = s.entity_animation_state_at(player, 0.8).unwrap();
        assert_eq!(held_state_with_alpha.elapsed_seconds, frozen_elapsed);

        // Trying to advance while clock is held produces 0 steps and preserves elapsed time
        s.advance(DT);
        s.advance(DT);
        let state = s.entity_animation_state(player).unwrap();
        assert!(state.is_held);
        assert_eq!(state.elapsed_seconds, frozen_elapsed);

        // Release hold: clock resumes
        s.items.inventory_open = false;
        assert!(!s.clock_is_held());
        s.advance(DT);
        let state = s.entity_animation_state(player).unwrap();
        assert!(!state.is_held);
        assert!(state.elapsed_seconds > frozen_elapsed);
    }

    #[test]
    fn animation_state_machine_died_transition_resting_dead_and_resurrection() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        // Simulate entity death event cue
        s.cues += 1;
        let cue_serial = s.cues;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: cue_serial,
                tick: s.tick(),
                animation: "die".to_string(),
                candidates: vec!["die".to_string(), "cdie".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(90),
                condition: CueCondition::Dead,
            },
        );
        // Set dead in snapshot
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.dead = true;
        }

        // Active death transition
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, cue_serial);
        assert_eq!(state.body_candidates, vec!["die", "cdie", "default"]);
        assert!(state.head_candidates.is_empty());
        assert!(!state.looping);

        // Advance past 90 ticks: resting dead
        for _ in 0..95 {
            s.current.tick.0 += 1;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["dead", "cdead", "default"]);
        assert!(state.head_candidates.is_empty());
        assert!(state.looping);

        // Dead at load without event (no cue in self.animations):
        s.animations.remove(&player_id);
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["dead", "cdead", "default"]);

        // Resurrection: view.dead becomes false -> returns immediately to idle!
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.dead = false;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["pause1", "cpause1", "default"]);
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(state.looping);
    }

    #[test]
    fn animation_state_machine_door_open_close_sides_and_resting_state() {
        let mut s = synthetic_module_stepper(false);
        let door_idx = s
            .current
            .entities
            .iter()
            .position(|e| e.kind == EntityKind::Door)
            .expect("synthetic module has a door");
        let door_id = s.current.entities[door_idx].id;

        // Door initially closed
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == door_id) {
            view.open = Some(false);
        }
        let state = s.entity_animation_state(door_idx).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(state.body_candidates, vec!["closed", "default"]);
        assert!(state.head_candidates.is_empty());
        assert!(state.looping);

        // Open transition from side 1
        s.cues += 1;
        let open_cue_serial = s.cues;
        s.door_sides.insert(door_id, 1);
        s.animations.insert(
            door_id,
            AnimationCue {
                serial: open_cue_serial,
                tick: s.tick(),
                animation: "opening1".to_string(),
                candidates: vec!["opening1".to_string(), "opening2".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(60),
                condition: CueCondition::Open(true),
            },
        );
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == door_id) {
            view.open = Some(true);
        }
        let state = s.entity_animation_state(door_idx).unwrap();
        assert_eq!(state.serial, open_cue_serial);
        assert_eq!(
            state.body_candidates,
            vec!["opening1", "opening2", "default"]
        );
        assert!(!state.looping);

        // Advance 65 ticks -> resting open side 1
        for _ in 0..65 {
            s.current.tick.0 += 1;
        }
        let state = s.entity_animation_state(door_idx).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(
            state.body_candidates,
            vec!["opened1", "opened2", "open", "default"]
        );
        assert!(state.looping);

        // Side 2 opening test
        s.door_sides.insert(door_id, 2);
        let state = s.entity_animation_state(door_idx).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(
            state.body_candidates,
            vec!["opened2", "opened1", "open", "default"]
        );

        // Door starting open at load without event
        s.animations.remove(&door_id);
        s.door_sides.remove(&door_id); // default side 1
        let state = s.entity_animation_state(door_idx).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(
            state.body_candidates,
            vec!["opened1", "opened2", "open", "default"]
        );
        assert!(state.looping);
    }

    #[test]
    fn animation_state_machine_in_combat_resting_pose() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        // 1. Humanoid wield 8 (default)
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.in_combat = true;
            view.combat_wield = 8;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(
            state.body_candidates,
            vec!["g8r1", "creadyr", "pause1", "cpause1", "default"]
        );
        assert_eq!(state.head_candidates, vec!["pause1", "default"]);
        assert!(state.looping);

        // 2. Pistol wield 5 -> g5r1
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.combat_wield = 5;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["g5r1", "g8r1", "creadyr", "pause1", "cpause1", "default"]
        );

        // 3. Single sword wield 2 -> g2r1
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.combat_wield = 2;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["g2r1", "g8r1", "creadyr", "pause1", "cpause1", "default"]
        );

        // 4. Creature wield 0 -> creadyr
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.combat_wield = 0;
        }
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(
            state.body_candidates,
            vec!["creadyr", "cpause1", "pause1", "default"]
        );
    }

    #[test]
    fn animation_state_machine_dialogue_node_entered_clears_earlier_looping_cue() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        // An earlier looping dialogue cue at tick 10
        s.cues += 1;
        let cue1 = s.cues;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: cue1,
                tick: Tick(10),
                animation: "tlknorm".into(),
                candidates: vec!["tlknorm".into()],
                looping: true,
                speed_milli: 1000,
                ticks: Some(60),
                condition: CueCondition::Any,
            },
        );

        // Simulate event processing at tick 15: clears looping cue from tick 10
        let tick15 = Tick(15);
        s.animations
            .retain(|_, cue| !(cue.looping && cue.tick < tick15));
        assert_eq!(s.animations.get(&player_id), None);

        // A new cue started at tick 15 is retained
        s.cues += 1;
        let cue2 = s.cues;
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: cue2,
                tick: tick15,
                animation: "bow".into(),
                candidates: vec!["bow".into()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(60),
                condition: CueCondition::Any,
            },
        );
        s.animations
            .retain(|_, cue| !(cue.looping && cue.tick < tick15));
        assert_eq!(s.animations.get(&player_id).unwrap().serial, cue2);
    }

    #[test]
    fn animation_state_machine_conversation_speaker_and_listener() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        let npc_idx = s
            .current
            .entities
            .iter()
            .position(|e| {
                e.id != player_id && matches!(e.kind, EntityKind::Creature | EntityKind::Player)
            })
            .expect("second creature");
        let npc_id = s.current.entities[npc_idx].id;

        // Set conversation context: NPC is speaker, player is listener
        s.current.control.context = PlayContext::Conversation {
            owner: ScriptObject::Entity(npc_id),
            speaker: Some(npc_id),
        };

        // Speaker (NPC)
        let state = s.entity_animation_state(npc_idx).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(
            state.body_candidates,
            vec!["tlknorm", "pause1", "cpause1", "default"]
        );
        assert_eq!(state.head_candidates, vec!["tlknorm", "pause1", "default"]);
        assert!(state.looping);

        // Listener (Player)
        let state = s.entity_animation_state(player).unwrap();
        assert_eq!(state.serial, 0);
        assert_eq!(
            state.body_candidates,
            vec!["listen", "pause1", "cpause1", "default"]
        );
        assert_eq!(state.head_candidates, vec!["listen", "pause1", "default"]);
        assert!(state.looping);
    }

    #[test]
    fn a_held_clock_marks_every_loop_as_held_and_a_release_clears_it() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        let door = (0..s.entity_count())
            .find(|i| s.entity_kind(*i) == Some(EntityKind::Door))
            .expect("a door");
        let all_held = |s: &Stepper| -> Vec<bool> {
            (0..s.entity_count())
                .filter_map(|i| s.entity_animation_state(i))
                .map(|st| st.is_held)
                .collect()
        };
        assert!(all_held(&s).iter().all(|h| !h));

        s.screen.hold_clock = true;
        s.items.inventory_open = true;
        assert!(s.clock_is_held());
        // Idle creatures, a door at rest: every resting loop freezes (A3).
        let states = all_held(&s);
        assert!(!states.is_empty() && states.iter().all(|h| *h));
        assert!(s.entity_animation_state(door).unwrap().is_held);
        // So do the walk loop and the dead pose.
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.gait = Some(Gait::Run);
        }
        assert!(s.entity_animation_state(player).unwrap().is_held);
        if let Some(view) = s.current.entities.iter_mut().find(|e| e.id == player_id) {
            view.gait = None;
            view.dead = true;
        }
        assert!(s.entity_animation_state(player).unwrap().is_held);

        s.items.inventory_open = false;
        assert!(all_held(&s).iter().all(|h| !h));
    }

    #[test]
    fn staged_actor_ignores_ordinary_animation_cues_and_cleans_up_on_release() {
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();

        assert!(!s.entity_is_staged(player));

        // Inject staging into current snapshot
        s.current.dialogue = Some(cotoroid_protocol::DialogueView {
            conversation: cotoroid_protocol::ConversationId(1),
            kind: cotoroid_protocol::DialogueKind::Cinematic,
            owner: ScriptObject::Entity(player_id),
            speaker: None,
            listener: None,
            node: cotoroid_protocol::DialogueNodeId(0),
            entry: 0,
            text: cotoroid_protocol::DialogueText::default(),
            voice_resref: None,
            lip_resrefs: Vec::new(),
            replies: Vec::new(),
            phase: cotoroid_protocol::DialoguePhase::Speaking { ticks_left: 60 },
            paused: false,
            skippable: false,
            staging: Some(cotoroid_protocol::DialogueStagingView {
                conversation: cotoroid_protocol::ConversationId(1),
                actors: vec![cotoroid_protocol::StagedActorView {
                    entity: player_id,
                    stunt_model: "stunt_test".to_string(),
                    clip: Some("cut001w".to_string()),
                    generation: 1,
                    start_tick: Tick(10),
                    elapsed_playback_ticks: 5,
                    duration_ticks: 120,
                    looping: false,
                    paused: false,
                }],
            }),
            active_camera: None,
            hides_held_items: false,
            hides_head_gear: false,
        });

        assert!(s.entity_is_staged(player));
        assert_eq!(
            s.entity_staged_view(player).unwrap().clip.as_deref(),
            Some("cut001w")
        );

        // Pre-insert an animation cue
        s.animations.insert(
            player_id,
            AnimationCue {
                serial: 1,
                tick: s.tick(),
                animation: "ordinary".to_string(),
                candidates: vec!["ordinary".to_string()],
                looping: false,
                speed_milli: 1000,
                ticks: Some(60),
                condition: CueCondition::Any,
            },
        );

        // Advance: the transition to staged clears the stale cue
        s.previous = s.snapshot().clone();
        s.advance(DT);
        assert!(
            s.animation_cue(player).is_none(),
            "cue cleared on staging acquisition"
        );
    }

    #[test]
    fn a_new_line_ends_open_loops_but_not_a_timed_script_loop() {
        // ADR-0018 amendment 34: Carth's 40 s kneel outlasts the line
        // it started in; a line's own looping clip (no length) does not.
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        let cue = |serial: u64, ticks: Option<u64>| AnimationCue {
            serial,
            tick: Tick(10),
            animation: "treatinjlp".into(),
            candidates: vec!["treatinjlp".into()],
            looping: true,
            speed_milli: 100,
            ticks,
            condition: CueCondition::Any,
        };
        s.animations.insert(player_id, cue(1, None));
        s.drop_looping_cues(Tick(15));
        assert!(
            s.animation_cue(player).is_some(),
            "one who is not in the conversation keeps a script's loop"
        );
        s.line_cast.insert(player_id);
        s.animations.insert(player_id, cue(1, Some(2400)));
        s.drop_looping_cues(Tick(15));
        assert!(s.animation_cue(player).is_some(), "the timed loop runs on");
        s.animations.insert(player_id, cue(2, None));
        s.drop_looping_cues(Tick(15));
        assert!(s.animation_cue(player).is_none(), "the open loop ends");
    }

    #[test]
    fn a_new_line_keeps_the_lying_clip_of_a_creature_the_core_shows_lying() {
        // The core gives the lying Saul Karath no line
        // gestures, so his script's endless `prone` must outlast the line.
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        let prone = |serial: u64| AnimationCue {
            serial,
            tick: Tick(10),
            animation: "prone".into(),
            candidates: vec!["prone".into()],
            looping: true,
            speed_milli: 1000,
            ticks: None,
            condition: CueCondition::Any,
        };
        s.line_cast.insert(player_id);
        s.animations.insert(player_id, prone(1));
        s.drop_looping_cues(Tick(15));
        assert!(
            s.animation_cue(player).is_none(),
            "not lying in the core: ends"
        );
        s.world
            .note_lying_for_test(player_id, "__cotoroid_getup_back");
        s.animations.insert(player_id, prone(2));
        s.drop_looping_cues(Tick(15));
        assert_eq!(
            s.animation_cue(player).map(|c| c.animation.as_str()),
            Some("prone"),
            "lying in the core: kept"
        );
    }

    #[test]
    fn a_staged_actor_without_a_stunt_clip_takes_its_own_cues() {
        // ADR-0033 amendment 2: an actor staged by an area-space stunt
        // model has no stunt clip until its death line; it is drawn in its own
        // place and must show the prone loop it is given meanwhile.
        let mut s = synthetic_module_stepper(false);
        let player = s.player_index().unwrap();
        let player_id = s.entity_id(player).unwrap();
        let staging = |clip: Option<&str>| cotoroid_protocol::DialogueView {
            conversation: cotoroid_protocol::ConversationId(1),
            kind: cotoroid_protocol::DialogueKind::Cinematic,
            owner: ScriptObject::Entity(player_id),
            speaker: None,
            listener: None,
            node: cotoroid_protocol::DialogueNodeId(0),
            entry: 0,
            text: cotoroid_protocol::DialogueText::default(),
            voice_resref: None,
            lip_resrefs: Vec::new(),
            replies: Vec::new(),
            phase: cotoroid_protocol::DialoguePhase::Speaking { ticks_left: 60 },
            paused: false,
            skippable: false,
            staging: Some(cotoroid_protocol::DialogueStagingView {
                conversation: cotoroid_protocol::ConversationId(1),
                actors: vec![cotoroid_protocol::StagedActorView {
                    entity: player_id,
                    stunt_model: "stunt_test".to_string(),
                    clip: clip.map(str::to_owned),
                    generation: u64::from(clip.is_some()),
                    start_tick: Tick(10),
                    elapsed_playback_ticks: 0,
                    duration_ticks: 750,
                    looping: false,
                    paused: false,
                }],
            }),
            active_camera: None,
            hides_held_items: false,
            hides_head_gear: false,
        };
        s.current.dialogue = Some(staging(None));
        let now = s.tick();
        s.note_animation_started(now, player_id, "prone", true, 1000, None);
        assert_eq!(
            s.animation_cue(player).map(|c| c.animation.as_str()),
            Some("prone"),
            "no stunt clip: the actor's own cue is kept"
        );

        // A stunt clip that starts driving it ends the cue, and further cues
        // are the staging record's.
        s.current.dialogue = Some(staging(Some("cut001w")));
        s.drop_stunt_driven_cues();
        assert!(
            s.animation_cue(player).is_none(),
            "the stunt clip owns the body"
        );
        let now = s.tick();
        s.note_animation_started(now, player_id, "prone", true, 1000, None);
        assert!(s.animation_cue(player).is_none());
    }

    #[test]
    fn stepper_sends_input_on_change_only() {
        let mut s = synthetic_module_stepper(false);
        assert!(
            s.set_minigame_input(0, false, false).is_some(),
            "first input is sent"
        );
        assert!(
            s.set_minigame_input(0, false, false).is_none(),
            "no change, nothing sent"
        );
        assert!(s.set_minigame_input(500, false, false).is_some());
        assert!(s.set_minigame_input(500, true, false).is_some());
        assert!(s.set_minigame_input(500, true, false).is_none());
        // Clamped to full deflection; 1000 and 5000 are the same input.
        assert!(s.set_minigame_input(1000, true, false).is_some());
        assert!(s.set_minigame_input(5000, true, false).is_none());
        assert!(s.set_minigame_input(1000, true, true).is_some(), "jump");
        assert!(s.set_minigame_input(1000, true, true).is_none());
        assert_eq!(s.pending_commands().len(), 5);
        // A sub-thousandth aim queues nothing and is carried.
        assert!(s.add_minigame_aim(0.0004, 0.0).is_none());
        assert!(
            s.add_minigame_aim(0.0004, 0.0).is_some(),
            "the carry reached a whole mdeg"
        );
    }

    #[test]
    fn the_minigame_context_never_holds_the_clock() {
        let mut s = synthetic_module_stepper(false);
        s.set_hold_clock_for_screens(true);
        s.current.control.context = PlayContext::Minigame {
            kind: cotoroid_protocol::MinigameKind::Race,
        };
        assert!(s.minigame_open());
        assert!(!s.clock_is_held());
    }
}
