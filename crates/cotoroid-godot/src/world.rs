// SPDX-License-Identifier: GPL-3.0-or-later

//! The `CotoroidWorld` GDExtension class: a `Node` that steps the core from
//! `_physics_process` and exposes interpolated snapshots to GDScript.
//!
//! This is glue only. Accumulating time, batching commands, interpolation,
//! picking and unit/axis conlet Some(l) = self.view().map(|v| &v.lighting) else {ersion live in [`crate::stepper`]; loading a
//! module and reading the asset cache in [`crate::session`]; outcomes live in
//! the core.

// The `#[godot_api]` macros generate helper types (signal collections) that do
// not implement `Debug`; that is not ours to fix.
#![allow(missing_debug_implementations)]

use cotoroid_frontend::join_on_drop::JoinOnDrop;
use cotoroid_frontend::lip_style::{self, LipStyle};
use cotoroid_frontend::speech::mouths::Mouths;
use cotoroid_frontend::speech::{self, Heard};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_assets::audio::{AudioCache, AudioOutputEncoding};
use cotoroid_core::PlayerSpec;
use cotoroid_protocol::{
    CameraOwner, DialogueText, EntityDescriptor, EntityId, EntityKind, Facing, ModuleView, Position,
};
use godot::classes::{Engine, INode, Node, ProjectSettings};
use godot::prelude::*;

use crate::stepper::EntityAnimationState;

// Items, containers and module changes (protocol v9, ADR-0025 amendment 1).
mod combat_api;
mod inventory_api;
// Player actions: items, powers, locks (protocol v11, ADR-0030).
mod actions_api;
// Detected mines and traps: their ground areas and the disarm and recover commands.
mod traps_api;
// The combat interface: orders, status, preview, quickbar, notices (protocol v35, ADR-0047).
mod combat_ui_api;
// The fade, camera orders and presentation flags (protocol v10, ADR-0029).
mod presentation_api;
// The movie queue (ADR-0029 amendment 3).
mod movie_api;
// Conversation and flyby cameras (protocol v11, ADR-0029 amendment 1).
mod camera_api;
// Test-only: content scripts loaded and run on purpose (ADR-0012 amendment 5).
mod script_api;
// Preview-only: the cast bench (smoke/cast_bench.tscn).
mod bench_api;
// Cotoroid saves: quicksave, quickload, load (ADR-0031).
mod report_api;
mod save_api;
// A save loaded on a worker thread under the loading screen.
mod check_job_api;
mod load_job_api;
// Stores and credits (protocol v19, ADR-0037).
mod store_api;

mod upgrades_api;
// The swoop upgrade screen and the Force forms (protocol v46, ADR-0066).
mod swoop_upgrade_api;
// Entity words for entities made later; the automatic level-up policy.
mod words_api;
// The level-up wizard, the character sheet and the journal (protocol v21, ADR-0038).
mod player_screens_api;
// The turn law, turn clips, slope tilt and the stride cycle.
mod turning_api;
// The head gear and combat flags the scene draws a mask and a lit blade from.
mod gear_api;
// The status looks (poison, ...) the scene draws on creatures (ADR-0026 amendment 29).
mod status_looks_api;
// The lasting power effects each creature holds (designed looks drawn again after an area change).
mod power_holds_api;
// The effect groups each creature is under, for the effects row.
mod active_effects_api;
// The footstep sound lookups.
mod footsteps_api;
// The open, close, use and locked sounds of doors and placeables.
mod menu_api;
mod object_sounds_api;
// Table rows, talk-table text and the video effect and tutorial lookups the script cues draw from (audit package A).
mod cues_api;
// The sound-set voice of a creature and the voice priority groups.
mod voice_api;
// The room reverb and the music a conversation brings (audit B3, B4).
mod audio_gaps_api;
mod rooms_api;
// Who a head follows in a conversation and what appearance.2da says about it (head turning).
mod head_turn_api;

use crate::audio_runtime::AudioRuntime;
use crate::input::{ClassicController, world_input_suspended};
use crate::session::{
    AudioResources, ModuleSession, SessionError, open_dir_module, open_profile_module,
    player_spec_from_options,
};
use crate::stepper::{
    CONTINUE_REPLY, DEFAULT_MAX_STEPS_PER_FRAME, Stepper, StepperConfig, VoicesAhead, control_text,
    core_to_frontend_m, dialogue_kind_name, facing_to_yaw, gait_from_name, gait_name,
    heading_from_frontend_dir, missing_line_warning, outcome_text, reply_display_text, spoken_line,
    subtitle_first_page, subtitle_page, subtitle_rest, terminal_skill_of,
};

/// Steps the authoritative core at its fixed tick rate and presents snapshots.
///
/// Set `seed`, `scripted`, `record`, `max_steps_per_frame` and `tick_limit`
/// before the node enters the scene tree; they are read once in `_ready`
/// (and again by `load_module`).
#[derive(GodotClass, Debug)]
#[class(base=Node)]
pub struct CotoroidWorld {
    /// Seed for the world RNG (reinterpreted as `u64`; non-negative values
    /// match `cotoroid-cli simulate --seed` and `module run --seed`).
    #[export]
    seed: i64,
    /// Drive the synthetic world with the same command script as the CLI,
    /// and record events so `determinism_hash()` is available.
    #[export]
    scripted: bool,
    /// Record every event so `determinism_hash()` is available (module runs).
    #[export]
    record: bool,
    /// Clamp on core ticks run in one physics frame (anti spiral-of-death).
    #[export]
    max_steps_per_frame: i64,
    /// Stop stepping once the core reaches this tick. 0 = never stop.
    #[export]
    tick_limit: i64,
    /// Config file for `load_module`; empty = search `config/local.paths.toml`
    /// upward from the project directory.
    #[export]
    config_file: GString,
    /// Player classes, each `<row|label>[:level]` (at most 2 distinct; empty =
    /// the default player). Same text as `cotoroid-cli module run --pc-class`.
    /// Read by `load_module*`; a bad value makes the load fail (`last_error()`).
    #[export]
    pc_class: PackedStringArray,
    /// Player gender: `male`, `female` or a number (empty = default);
    /// `--pc-gender`.
    #[export]
    pc_gender: GString,
    /// Row of `appearance.2da` for the player (empty = no model);
    /// `--pc-appearance`.
    #[export]
    pc_appearance: GString,
    /// Six base ability scores `S,D,C,I,W,CH` (empty = the class defaults);
    /// `--pc-abilities`.
    #[export]
    pc_abilities: GString,
    /// Force powers the player knows, each a `spells.2da` row; `--pc-power`.
    #[export]
    pc_power: PackedStringArray,
    /// The player's Force points, current and maximum; `--pc-force-points`.
    #[export]
    pc_force_points: GString,
    /// Skill ranks, each `ROW:RANKS`; `--pc-skill` (ADR-0030).
    #[export]
    pc_skill: PackedStringArray,
    /// The player's name, `First[:Last]` (empty = no name); `--pc-name`
    /// (ADR-0044).
    #[export]
    pc_name: GString,
    /// A row of `portraits.2da` (empty = the first for the gender);
    /// `--pc-portrait` (ADR-0044).
    #[export]
    pc_portrait: GString,
    /// Feats the player picked, each a `feat.2da` row (empty = the level-1
    /// picks by the recommended policy); `--pc-feat` (ADR-0044).
    #[export]
    pc_feat: PackedStringArray,
    /// The player was made by character creation (ADR-0044): the spec is marked
    /// `creation` and `load_module*` refuses one that fails
    /// `PlayerSpec::check_creation`, with the issues joined into
    /// `last_error()`. Default false (a spec from the CLI stays a tool input).
    #[export]
    pc_creation: bool,
    /// **Test-only.** Content scripts to load besides the module's own;
    /// `--load-script` of the CLI. Run them with `force_script`.
    #[export]
    test_scripts: PackedStringArray,

    stepper: Option<Stepper>,
    /// Who would be hit where the player aims.
    strikes: crate::stepper::StrikeWatch,
    /// The host skip option (ADR-0018 amendment 5): set by the frontend from its
    /// settings, applied to every world this adapter installs.
    skip_policy: cotoroid_core::SkipPolicy,
    /// The host option "stand in for the minigames" (ADR-0041): set from the
    /// frontend's settings, applied to every world this adapter installs.
    minigame_stand_in: cotoroid_core::minigame::MinigameStandIn,
    /// The Classic keyboard adapter and its steer filter (engine-free).
    classic: ClassicController,
    cache_dir: Option<PathBuf>,
    /// Icon files already found, by resref (`icon_file_path`).
    icon_paths: std::cell::RefCell<std::collections::BTreeMap<String, GString>>,
    /// The dynamic conversation camera's memory: the side cache, the shot in
    /// force. Presentation only; never saved or hashed.
    dialog_camera: std::cell::RefCell<crate::dialog_camera::DialogCamera>,
    /// The hit-point bar dictionaries, with the world-change count and leader they were built for.
    hp_bar_array: std::cell::RefCell<Option<(HpBarKey, VarArray)>>,
    /// The combat status rows, with the world-change count they were built for.
    combat_status_array: std::cell::RefCell<Option<(u64, Array<VarDictionary>)>>,
    /// The sight test's mesh rest data, by mesh instance id (`sight_bodies`).
    sight_meshes: std::cell::RefCell<crate::sight_bodies::MeshCache>,
    audio_resources: Option<AudioResources>,
    /// The visual-effect tables of a profile opened without a module (`open_profile`), so a
    /// preview such as the effects board can ask for an effect row's models; a module's
    /// stepper answers once one is loaded.
    profile_fx: Option<crate::combat_fx::CombatFx>,
    /// The world the cast bench puts back before each cast (`bench_mark`).
    bench_mark: Option<Box<cotoroid_core::World>>,
    /// The save list's area names, kept between lists.
    area_names: Option<crate::session_save::AreaNames>,
    /// The current module's map, read once per module (ADR-0048).
    area_map_cache: Option<(String, Option<crate::area_map::AreaMap>)>,
    /// The EAX environment of each room of the current area, read once per module (audit B3).
    room_env_cache: Option<(String, crate::room_reverb::RoomEnvTable)>,
    /// The music resref of each conversation seen, by DLG resref (audit B4).
    dialogue_music_cache: BTreeMap<String, String>,
    audio_cache: Option<AudioCache>,
    audio_runtime: AudioRuntime,
    lip_cache: BTreeMap<String, Option<CachedLip>>,
    /// The voices that are listened to, and what was found in them, by the key the mouth script gave.
    voices: BTreeMap<String, Listened>,
    /// The mouths of the games' voices that came with the program.
    mouths: Option<Arc<Mouths>>,
    /// Which voices were asked for before they are heard.
    ahead: VoicesAhead,
    /// Bumps whenever a complete session is installed, including same-module
    /// native save restores, so the frontend can rebuild presentation state.
    audio_install_serial: u64,
    models: BTreeMap<String, PathBuf>,
    /// The module serial `models` was read for (the index is read again
    /// when the core changes module).
    models_serial: u64,
    last_error: String,
    /// (ADR-0031 amendment 34) Builds the kept modules a save load left for
    /// later; `None` once they are in (`kept_loader.rs`).
    kept_loader: Option<crate::kept_loader::KeptJob>,
    /// Why the kept modules could not be built after a load (saving is
    /// refused with it).
    kept_failed: Option<String>,
    /// The save whose kept modules `kept_loader` builds, as the load named
    /// it: the frontend checks it again when the build fails
    /// (`kept_failure`).
    kept_save: String,
    /// A save loading on a worker thread (`load_saved_start`).
    load_job: Option<load_job_api::LoadJob>,
    /// The check of a save running on its worker (`check_saved_start`).
    check_job: Option<check_job_api::CheckJob>,
    /// What character creation reads from the profile (loaded on first use by
    /// `creation_api.rs`; dropped when another profile or module is installed).
    creation_data: Option<Box<crate::creation::CreationData>>,
    /// The profile id `open_profile` opened (empty before any).
    opened_profile: String,
    save_info: cotoroid_core::world_save::SaveInfo,
    /// (ADR-0067) The run this game saves into and the save it goes on from.
    save_origin: crate::session_save::SaveOrigin,
    /// The run's play time (ADR-0068): restarted by every load or start.
    play_clock: crate::play_clock::PlayClock,
    /// A thumbnail captured for the next save, and the core tick it shows.
    pending_thumbnail: Option<(u64, crate::play_clock::Picture)>,
    /// (ADR-0031 amendment 26) What the last restore says about its content
    /// (brought forward, or run on its own content); empty otherwise.
    content_note: String,
    base: Base<Node>,
}

fn kind_name(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Generic => "generic",
        EntityKind::Player => "player",
        EntityKind::Creature => "creature",
        EntityKind::Door => "door",
        EntityKind::Placeable => "placeable",
        EntityKind::Waypoint => "waypoint",
        EntityKind::Trigger => "trigger",
        EntityKind::Sound => "sound",
        EntityKind::Encounter => "encounter",
        EntityKind::Store => "store",
        EntityKind::Camera => "camera",
        _ => "unknown",
    }
}

fn to_vector3(p: [f64; 3]) -> Vector3 {
    Vector3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

pub(crate) fn core_point(p: Position) -> Vector3 {
    to_vector3(core_to_frontend_m(p))
}

/// Parsed and validated LIP resource ready for presentation.
#[derive(Debug, Clone)]
struct CachedLip {
    resref: String,
    length_seconds: f32,
    times: PackedFloat32Array,
    shapes: PackedByteArray,
}

/// A voice that is listened to for its lips.
#[derive(Debug)]
enum Listened {
    /// `None` comes of a voice that is known, but nobody who speaks has a mouth for it.
    Under(JoinOnDrop<Option<Heard>>),
    Done(Heard),
}

/// The converted models of who speaks, as the scripts name them. An empty name is none.
fn head_files(files: &PackedStringArray) -> Vec<Option<PathBuf>> {
    let file = |file: &GString| (!file.is_empty()).then(|| PathBuf::from(file.to_string()));
    files.as_slice().iter().map(file).collect()
}

fn lip_to_dict(lip: &CachedLip) -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("resref", &GString::from(lip.resref.as_str()).to_variant());
    result.set("length_seconds", f64::from(lip.length_seconds));
    result.set("times", &lip.times);
    result.set("shapes", &lip.shapes);
    result
}

// The area map (ADR-0048).
mod area_map_api;
mod difficulty_api;
mod party_api;
mod party_tactics_api;
// Character creation on the title's world (ADR-0044).
mod creation_api;
// The party selection screen (protocol v11, ADR-0027 amendment 1).
mod party_screen_api;
// The galaxy map (protocol v25, ADR-0040).
mod galaxy_map_api;
// The Pazaak screen (protocol v30, ADR-0043).
mod pazaak_api;
// The real minigames (protocol v36, ADR-0049).
mod minigame_api;
// Read-only looks at other modules, for parsing their models ahead (load-times.md).
mod module_peek_api;
mod stunt_prefetch_api;

/// What the world keeps in statics and must let go of before the extension
/// unloads (called from the extension's Scene deinit): a background read still
/// running then would crash the process.
pub(crate) fn release_on_unload() {
    load_job_api::forget_ahead();
    check_job_api::keep_checked(None);
    stunt_prefetch_api::release_stunt_variants();
}

/// The world-change count and the leader the kept hit-point bar dictionaries were built for.
type HpBarKey = (u64, Option<cotoroid_protocol::EntityId>);

#[godot_api]
impl INode for CotoroidWorld {
    fn init(base: Base<Node>) -> Self {
        Self {
            seed: 0,
            scripted: false,
            record: false,
            max_steps_per_frame: i64::from(DEFAULT_MAX_STEPS_PER_FRAME),
            tick_limit: 0,
            config_file: GString::new(),
            pc_class: PackedStringArray::new(),
            pc_gender: GString::new(),
            pc_appearance: GString::new(),
            pc_abilities: GString::new(),
            pc_power: PackedStringArray::new(),
            pc_force_points: GString::new(),
            pc_skill: PackedStringArray::new(),
            pc_name: GString::new(),
            pc_portrait: GString::new(),
            pc_feat: PackedStringArray::new(),
            pc_creation: false,
            test_scripts: PackedStringArray::new(),
            stepper: None,
            strikes: crate::stepper::StrikeWatch::default(),
            skip_policy: cotoroid_core::SkipPolicy::Content,
            minigame_stand_in: cotoroid_core::minigame::MinigameStandIn::Off,
            classic: ClassicController::new(),
            cache_dir: None,
            icon_paths: std::cell::RefCell::default(),
            dialog_camera: std::cell::RefCell::default(),
            hp_bar_array: std::cell::RefCell::default(),
            combat_status_array: std::cell::RefCell::default(),
            sight_meshes: std::cell::RefCell::default(),
            audio_resources: None,
            profile_fx: None,
            bench_mark: None,
            area_names: None,
            area_map_cache: None,
            room_env_cache: None,
            dialogue_music_cache: BTreeMap::new(),
            audio_cache: None,
            audio_runtime: AudioRuntime::default(),
            lip_cache: BTreeMap::new(),
            voices: BTreeMap::new(),
            mouths: None,
            ahead: VoicesAhead::default(),
            audio_install_serial: 0,
            models: BTreeMap::new(),
            models_serial: 0,
            last_error: String::new(),
            kept_loader: None,
            kept_failed: None,
            kept_save: String::new(),
            load_job: None,
            check_job: None,
            creation_data: None,
            opened_profile: String::new(),
            save_info: cotoroid_core::world_save::SaveInfo::default(),
            save_origin: crate::session_save::SaveOrigin::default(),
            play_clock: crate::play_clock::PlayClock::starting_now(0),
            pending_thumbnail: None,
            content_note: String::new(),
            base,
        }
    }

    fn ready(&mut self) {
        if self.stepper.is_none() {
            self.stepper = Some(Stepper::new(self.config()));
            self.apply_skip_policy();
            self.apply_minigame_stand_in();
            self.keep_recent_commands();
        }
    }

    fn physics_process(&mut self, delta: f64) {
        self.finish_kept(false);
        let (batch, tick) = {
            let Some(stepper) = self.stepper.as_mut() else {
                return;
            };
            let batch = stepper.advance(delta);
            let tick = stepper.tick().0;
            (batch, tick)
        };
        if !batch.events.is_empty() {
            match serde_json::to_string(&batch.events) {
                Ok(json) => self.signals().step_events().emit(json),
                Err(error) => godot_error!("CotoroidWorld: cannot serialize step events: {error}"),
            }
        }
        if batch.dropped_ticks > 0 {
            godot_warn!(
                "CotoroidWorld: frame stall, dropped {} owed tick(s)",
                batch.dropped_ticks
            );
        }
        if batch.ticks > 0 {
            if let Some(stepper) = self.stepper.as_ref()
                && let Some(module) = stepper.module_view()
            {
                let live_entities: BTreeSet<_> = stepper
                    .snapshot()
                    .entities
                    .iter()
                    .map(|entity| entity.id)
                    .collect();
                for sound in &stepper.snapshot().presentation.sounds {
                    self.audio_runtime.set_active(sound.entity, sound.playing);
                }
                let cues = self.audio_runtime.advance_with_live_entities(
                    module,
                    tick,
                    Some(&live_entities),
                );
                if !cues.is_empty() {
                    let json = serde_json::to_string(&cues.iter().map(|cue| serde_json::json!({
                            "entity": { "index": cue.entity.index, "generation": cue.entity.generation },
                            "entity_index": cue.entity_index,
                            "resources": cue.settings.resources,
                            "tick": cue.cue.tick,
                            "resource_index": cue.cue.resource_index,
                            "pitch_milli": cue.cue.pitch_milli,
                            "volume": cue.cue.volume,
                            "position_offset_mm": cue.cue.position_offset_mm,
                            "min_distance_mm": cue.min_distance_mm,
                            "max_distance_mm": cue.max_distance_mm,
                            "positional": cue.positional,
                            "elevation_mm": cue.elevation_mm
                        })).collect::<Vec<_>>());
                    if let Ok(json) = json {
                        self.signals().scheduled_audio().emit(json);
                    }
                }
            }
            self.signals().tick_batch().emit(
                saturating_i64(tick),
                i64::from(batch.ticks),
                saturating_i64(batch.counts.moved),
                saturating_i64(batch.counts.reached),
                saturating_i64(batch.counts.rejected),
            );
        }
    }
}

impl CotoroidWorld {
    fn steer_with(&mut self, entity_index: i64, heading: Facing, gait: &str) -> i64 {
        let (Some(stepper), Ok(index), Some(gait)) = (
            self.stepper.as_mut(),
            usize::try_from(entity_index),
            gait_from_name(gait),
        ) else {
            return -1;
        };
        stepper
            .steer(index, heading, gait)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    fn config(&self) -> StepperConfig {
        StepperConfig {
            seed: u64::from_ne_bytes(self.seed.to_ne_bytes()),
            scripted: self.scripted,
            record: self.record,
            max_steps_per_frame: u32::try_from(self.max_steps_per_frame.max(1))
                .unwrap_or(DEFAULT_MAX_STEPS_PER_FRAME),
            tick_limit: u64::try_from(self.tick_limit).ok().filter(|&n| n > 0),
        }
    }

    /// The player spec the `pc_*` properties describe.
    fn player_spec(&self) -> Result<PlayerSpec, SessionError> {
        let classes: Vec<String> = self
            .pc_class
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect();
        let spec = player_spec_from_options(
            &classes,
            &self.pc_gender.to_string(),
            &self.pc_appearance.to_string(),
            &self.pc_abilities.to_string(),
        )?;
        let strings = |a: &PackedStringArray| -> Vec<String> {
            a.as_slice().iter().map(ToString::to_string).collect()
        };
        let spec = crate::session::with_force_and_skills(
            spec,
            &strings(&self.pc_power),
            &self.pc_force_points.to_string(),
            &strings(&self.pc_skill),
        )?;
        // The creation options (ADR-0044), through the helper the CLI uses.
        let mut spec = spec
            .with_creation_args(
                Some(&self.pc_name.to_string()),
                Some(&self.pc_portrait.to_string()),
                &strings(&self.pc_feat),
            )
            .map_err(|e| SessionError(e.to_string()))?;
        spec.creation = self.pc_creation;
        Ok(spec)
    }

    /// Opens a module with the player spec and installs the result. Prints the
    /// run-header line of the spec on success, as `cotoroid-cli module run`
    /// does, so logs can be compared.
    fn open_and_install(
        &mut self,
        open: impl FnOnce(&PlayerSpec) -> Result<ModuleSession, SessionError>,
    ) -> bool {
        let result = self.player_spec().and_then(|spec| {
            let session = open(&spec)?;
            if spec.creation {
                crate::creation::refuse_illegal(&session.audio.manager, &spec)?;
            }
            godot_print!("{}", spec.header_line());
            for note in &session.notes {
                godot_print!("{note}");
            }
            Ok(session)
        });
        self.install(result)
    }

    /// Puts the host skip option into the world the stepper holds (every time
    /// a world is installed: a load or a restore replaces it, and the option
    /// is saved nowhere).
    fn apply_skip_policy(&mut self) {
        let policy = self.skip_policy;
        if let Some(stepper) = self.stepper.as_mut() {
            stepper.set_skip_policy(policy);
        }
    }

    /// Puts the host option "stand in for the minigames" into the world the
    /// stepper holds (every time a world is installed; saved nowhere).
    fn apply_minigame_stand_in(&mut self) {
        let option = self.minigame_stand_in;
        if let Some(stepper) = self.stepper.as_mut() {
            stepper.set_minigame_stand_in(option);
        }
    }

    /// (ADR-0031 amendment 34) Puts in the kept modules the load left for
    /// later once they are built (with `wait`, waiting for them: a save
    /// needs them). A build that failed leaves them out: entering one and
    /// saving are refused, with the reason in the log and `last_error`.
    pub(crate) fn finish_kept(&mut self, wait: bool) {
        let Some(loader) = self.kept_loader.as_ref().map(|j| j.loader().clone()) else {
            return;
        };
        let result = if wait {
            Some(loader.wait())
        } else {
            loader.try_result()
        };
        let Some(result) = result else {
            return;
        };
        self.kept_loader = None;
        match result {
            Ok(built) => {
                if let Some(stepper) = self.stepper.as_mut() {
                    let put = stepper
                        .world
                        .install_deferred_kept(loader.originals(), built);
                    stepper.world.set_deferred_content(None);
                    godot_print!("kept modules built after the load: {put} put in");
                }
            }
            Err(e) => {
                let text =
                    format!("the modules visited earlier could not be read in after the load: {e}");
                godot_error!("CotoroidWorld: {text}");
                self.last_error.clone_from(&text);
                self.kept_failed = Some(text);
            }
        }
    }

    fn install(&mut self, result: Result<ModuleSession, SessionError>) -> bool {
        load_job_api::forget_ahead();
        match result {
            Ok(session) => {
                self.save_info = session.save_info;
                self.play_clock =
                    crate::play_clock::PlayClock::starting_now(session.origin.play_seconds);
                self.save_origin = session.origin;
                self.content_note = session.content_note;
                self.creation_data = None;
                let serial = self.stepper.as_ref().map(Stepper::item_serial);
                self.stepper = Some(Stepper::with_world(session.world, self.config()));
                self.kept_loader = None;
                self.kept_failed = None;
                self.kept_save.clear();
                if let Some(kept) = session.kept
                    && let Some(stepper) = self.stepper.as_mut()
                {
                    self.kept_save = kept.file;
                    let job = crate::kept_loader::KeptLoader::start(
                        kept.deferred,
                        kept.manager,
                        kept.profile,
                        kept.talk,
                    );
                    stepper
                        .world
                        .set_deferred_content(Some(job.loader().clone()
                            as std::sync::Arc<dyn cotoroid_core::DeferredContent>));
                    self.kept_loader = Some(job);
                }
                if let (Some(serial), Some(stepper)) = (serial, self.stepper.as_mut()) {
                    stepper.continue_item_serial(serial);
                }
                self.apply_skip_policy();
                self.apply_minigame_stand_in();
                self.keep_recent_commands();
                if let Some(stepper) = self.stepper.as_mut() {
                    stepper.set_gait_speeds(session.gait_speeds);
                    stepper.set_held_item_clips(session.held_item_clips);
                    stepper.set_combat_fx(session.combat_fx);
                    stepper.set_credits(session.credits);
                }
                self.classic = ClassicController::new();
                stunt_prefetch_api::prepare_stunt_variants(&session.cache_dir);
                self.mouths = Mouths::shipped().map(Arc::new);
                self.cache_dir = Some(session.cache_dir);
                self.icon_paths.borrow_mut().clear();
                self.audio_resources = Some(session.audio);
                self.audio_cache = Some(session.audio_cache);
                if let Some(stepper) = self.stepper.as_ref()
                    && let Some(module) = stepper.module_view()
                {
                    let live_entities: BTreeSet<_> = stepper
                        .snapshot()
                        .entities
                        .iter()
                        .map(|entity| entity.id)
                        .collect();
                    self.audio_runtime.reset_with_live_entities(
                        module,
                        stepper.tick().0,
                        Some(&live_entities),
                    );
                    for sound in &stepper.snapshot().presentation.sounds {
                        self.audio_runtime.set_active(sound.entity, sound.playing);
                    }
                }
                self.audio_install_serial = self.audio_install_serial.saturating_add(1);
                self.lip_cache.clear();
                self.models = session.models;
                self.models_serial = 0;
                self.last_error.clear();
                true
            }
            Err(e) => {
                godot_error!("CotoroidWorld: {e}");
                self.last_error = e.0;
                false
            }
        }
    }

    fn view(&self) -> Option<&ModuleView> {
        self.stepper.as_ref()?.module_view()
    }

    /// The static description of entity `i`: a module entity, or an object
    /// the core made at run time (`CreateObject`).
    fn descriptor(&self, i: i64) -> Option<&EntityDescriptor> {
        self.stepper.as_ref()?.entity_descriptor(Self::index(i)?)
    }

    fn index(i: i64) -> Option<usize> {
        usize::try_from(i).ok()
    }

    fn alpha(&self) -> f64 {
        self.stepper
            .as_ref()
            .map_or(0.0, |s| s.alpha_after(self.seconds_since_physics_step()))
    }

    /// Render-side time since the last physics step, from Godot's own
    /// interpolation fraction. Only used to smooth rendering between ticks.
    fn seconds_since_physics_step(&self) -> f64 {
        let engine = Engine::singleton();
        let hz = engine.get_physics_ticks_per_second();
        if hz <= 0 {
            return 0.0;
        }
        engine.get_physics_interpolation_fraction() / f64::from(hz)
    }
}

#[godot_api]
impl CotoroidWorld {
    /// Emitted once per step batch with every core event in original order as
    /// protocol JSON. Presentation consumers must not infer state from the
    /// final snapshot when an intermediate cue could be lost.
    #[signal]
    fn step_events(events_json: String);

    /// Emitted with deterministic sound-object repeat cues due at the latest
    /// authoritative tick. The JSON array is in tick/entity order.
    #[signal]
    fn scheduled_audio(cues_json: String);

    /// Emitted once per physics frame in which the core ran at least one tick.
    /// `tick` is the core tick after the batch; the counts cover the whole
    /// batch (all ticks run this frame).
    #[signal]
    fn tick_batch(tick: i64, ticks: i64, moved: i64, reached: i64, rejected: i64);

    /// Loads `module` from content `profile` (`k1-vanilla`, `k1-patched`, or empty for
    /// the configured one) into the core and reads the profile's asset cache.
    /// The player is described by the `pc_class`, `pc_gender`, `pc_appearance`
    /// and `pc_abilities` properties (the options of `cotoroid-cli module run`);
    /// the spec's `run header: player spec ...` line is printed on success.
    /// Replaces the current world. Returns `false` (see `last_error()`) when
    /// content, configuration or cache are missing; never crashes.
    /// Also `false` for a malformed spec or a class the profile does not have.
    #[func]
    fn load_module(&mut self, profile: GString, module: GString) -> bool {
        let explicit = self.config_file.to_string();
        let explicit = (!explicit.is_empty()).then(|| PathBuf::from(&explicit));
        let project = ProjectSettings::singleton()
            .globalize_path("res://")
            .to_string();
        let seed = u64::from_ne_bytes(self.seed.to_ne_bytes());
        let scripts: Vec<String> = self
            .test_scripts
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect();
        self.open_and_install(|player| {
            open_profile_module(
                explicit.as_deref(),
                Path::new(&project),
                &profile.to_string(),
                &module.to_string(),
                seed,
                player,
                &scripts,
            )
        })
    }

    /// Loads `module` from loose files in `content_dir` (synthetic or test
    /// content), with the asset cache at `cache_dir` (a directory holding
    /// `index.json`, or an `assets` directory holding `LATEST`).
    #[func]
    fn load_module_dir(
        &mut self,
        content_dir: GString,
        cache_dir: GString,
        module: GString,
    ) -> bool {
        let seed = u64::from_ne_bytes(self.seed.to_ne_bytes());
        self.open_and_install(|player| {
            open_dir_module(
                Path::new(&content_dir.to_string()),
                Path::new(&cache_dir.to_string()),
                &module.to_string(),
                seed,
                player,
            )
        })
    }

    /// The error of the last failed `load_module*` call (empty after success).
    #[func]
    fn last_error(&self) -> GString {
        GString::from(self.last_error.as_str())
    }

    /// (ADR-0031 amendment 34) Empty while the kept modules a save load left
    /// for later are building or are in; once their build has failed (the
    /// content no longer reads as the save's), `{reason, file}`: why, and the
    /// save as the load named it, which the frontend checks again to offer
    /// bringing it forward. The run can then neither save nor enter a module
    /// visited earlier.
    #[func]
    fn kept_failure(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        if let Some(reason) = &self.kept_failed {
            out.set("reason", reason.as_str());
            out.set("file", self.kept_save.as_str());
        }
        out
    }

    /// True when a module world is loaded.
    #[func]
    fn has_module(&self) -> bool {
        self.view().is_some()
    }

    /// Keep the frontend's audio resource stack aligned with a core module
    /// transition. Called while dispatching the ordered ModuleChanged event.
    #[func]
    fn set_audio_module(&mut self, module: GString) -> bool {
        match self.audio_resources.as_mut() {
            Some(resources) => match resources.set_module(&module.to_string()) {
                Ok(()) => {
                    if let Some(stepper) = self.stepper.as_ref()
                        && let Some(view) = stepper.module_view()
                    {
                        let live_entities: BTreeSet<_> = stepper
                            .snapshot()
                            .entities
                            .iter()
                            .map(|entity| entity.id)
                            .collect();
                        self.audio_runtime.reset_with_live_entities(
                            view,
                            stepper.tick().0,
                            Some(&live_entities),
                        );
                        for sound in &stepper.snapshot().presentation.sounds {
                            self.audio_runtime.set_active(sound.entity, sound.playing);
                        }
                    }
                    self.lip_cache.clear();
                    true
                }
                Err(error) => {
                    godot_warn!(
                        "CotoroidWorld: audio resources for module could not be switched: {error}"
                    );
                    false
                }
            },
            None => false,
        }
    }

    /// Audio settings of sound-object entity `i`, as protocol JSON.
    #[func]
    fn sound_audio_json(&self, entity_index: i64) -> GString {
        self.descriptor(entity_index)
            .and_then(|d| d.sound_audio.as_ref())
            .and_then(|audio| serde_json::to_string(audio).ok())
            .map_or_else(GString::new, |json| GString::from(json.as_str()))
    }

    /// Serial for a complete audio session install, including same-module
    /// save restoration.
    #[func]
    fn audio_install_serial(&self) -> i64 {
        saturating_i64(self.audio_install_serial)
    }

    /// Whether the authoritative world clock is held (paused) by a modal screen
    /// or inventory.
    #[func]
    fn clock_held(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::clock_is_held)
    }

    /// Whether the player's tactical pause (Space) is on.
    #[func]
    fn tactical_pause(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::tactical_pause)
    }

    /// Turns the tactical pause on or off. It holds the clock only in a scene that
    /// holds it for screens (a headless run has none). A load or restore starts with
    /// it off.
    #[func]
    fn set_tactical_pause(&mut self, pause: bool) {
        if let Some(s) = self.stepper.as_mut() {
            s.set_tactical_pause(pause);
        }
    }

    /// Whether the authoritative world clock is held by a modal screen.
    #[func]
    fn audio_clock_held(&self) -> bool {
        self.clock_held()
    }

    /// Audio settings and exact entity identity for active sound objects in
    /// descriptor order. Used once after load to start native active clips.
    #[func]
    fn active_sound_objects_json(&self) -> GString {
        let Some(view) = self.view() else {
            return GString::new();
        };
        let sound_overrides = self
            .stepper
            .as_ref()
            .map(|stepper| &stepper.snapshot().presentation.sounds);
        let sounds: Vec<_> =
            view.entities
                .iter()
                .enumerate()
                .filter_map(|(index, entity)| {
                    if self
                        .stepper
                        .as_ref()
                        .is_some_and(|stepper| !stepper.entity_alive(index))
                    {
                        return None;
                    }
                    let audio = entity.sound_audio.as_ref()?;
                    let active = sound_overrides
                        .and_then(|sounds| sounds.iter().find(|sound| sound.entity == entity.id))
                        .map_or(audio.active, |sound| sound.playing);
                    (active && !audio.resources.is_empty()).then(|| serde_json::json!({
                "entity_index": index,
                "entity": { "index": entity.id.index, "generation": entity.id.generation },
                "audio": audio
            }))
                })
                .collect();
        serde_json::to_string(&sounds)
            .map_or_else(|_| GString::new(), |json| GString::from(json.as_str()))
    }

    /// Selects the initial seeded sound cue for an exact entity identity.
    /// Returns an empty string when the object is stale, inactive or empty.
    #[func]
    fn start_audio_object(&mut self, index: i64, generation: i64) -> GString {
        let (Ok(index), Ok(generation)) = (u32::try_from(index), u32::try_from(generation)) else {
            return GString::new();
        };
        let entity = EntityId::new(index, generation);
        let tick = self.stepper.as_ref().map_or(0, |stepper| stepper.tick().0);
        let Some(cue) = self.audio_runtime.start(entity, tick) else {
            return GString::new();
        };
        serde_json::to_string(&serde_json::json!({
            "entity": { "index": cue.entity.index, "generation": cue.entity.generation },
            "entity_index": cue.entity_index,
            "resources": cue.settings.resources,
            "tick": cue.cue.tick,
            "resource_index": cue.cue.resource_index,
            "pitch_milli": cue.cue.pitch_milli,
            "volume": cue.cue.volume,
            "position_offset_mm": cue.cue.position_offset_mm,
            "min_distance_mm": cue.min_distance_mm,
            "max_distance_mm": cue.max_distance_mm,
            "positional": cue.positional,
            "elevation_mm": cue.elevation_mm,
            "continuous": cue.settings.continuous,
            "looping": cue.settings.looping,
        }))
        .map_or_else(|_| GString::new(), |json| GString::from(json.as_str()))
    }

    /// The frontend index of the entity in core slot `slot`, as an effect's
    /// `values` name entities (no generation); -1 for none.
    #[func]
    fn entity_index_for_slot(&self, slot: i64) -> i64 {
        let Ok(slot) = u32::try_from(slot) else {
            return -1;
        };
        self.stepper
            .as_ref()
            .and_then(|stepper| stepper.index_of_slot(slot))
            .and_then(|i| i64::try_from(i).ok())
            .unwrap_or(-1)
    }

    /// Frontend slot for a generation-checked entity handle; -1 means stale.
    #[func]
    fn entity_index_for_id(&self, index: i64, generation: i64) -> i64 {
        let (Ok(index), Ok(generation)) = (u32::try_from(index), u32::try_from(generation)) else {
            return -1;
        };
        self.stepper
            .as_ref()
            .and_then(|stepper| stepper.index_of(EntityId::new(index, generation)))
            .and_then(|i| i64::try_from(i).ok())
            .unwrap_or(-1)
    }

    /// Tick at the last core step.
    #[func]
    fn audio_tick(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |stepper| saturating_i64(stepper.tick().0))
    }

    /// Arm an active sound object's deterministic repeat schedule after Godot
    /// starts one of its prepared clips.
    #[func]
    fn audio_playback_started(
        &mut self,
        entity_index: i64,
        generation: i64,
        resource_index: i64,
        duration_ticks: i64,
    ) -> bool {
        let (Ok(entity_index), Ok(generation), Ok(resource_index), Ok(duration_ticks)) = (
            u32::try_from(entity_index),
            u32::try_from(generation),
            usize::try_from(resource_index),
            u64::try_from(duration_ticks),
        ) else {
            return false;
        };
        let entity = EntityId::new(entity_index, generation);
        self.audio_runtime.playback_started(
            entity,
            self.stepper.as_ref().map_or(0, |stepper| stepper.tick().0),
            duration_ticks,
            resource_index,
        );
        true
    }

    /// Mark a selected object clip unavailable and advance/suppress its
    /// presentation schedule according to the playlist policy.
    #[func]
    fn audio_playback_failed(
        &mut self,
        entity_index: i64,
        generation: i64,
        resource_index: i64,
        tick: i64,
    ) -> bool {
        let (Ok(entity_index), Ok(generation), Ok(resource_index), Ok(tick)) = (
            u32::try_from(entity_index),
            u32::try_from(generation),
            usize::try_from(resource_index),
            u64::try_from(tick),
        ) else {
            return false;
        };
        let entity = EntityId::new(entity_index, generation);
        self.audio_runtime
            .playback_failed(entity, tick, resource_index);
        true
    }

    /// Enables or disables a sound object's repeat schedule after an explicit
    /// Play/Stop presentation cue. The entity generation must still match.
    #[func]
    fn set_audio_object_active(
        &mut self,
        entity_index: i64,
        generation: i64,
        active: bool,
    ) -> bool {
        let (Ok(entity_index), Ok(generation)) =
            (u32::try_from(entity_index), u32::try_from(generation))
        else {
            return false;
        };
        let entity = EntityId::new(entity_index, generation);
        if self.entity_index_for_id(i64::from(entity_index), i64::from(generation)) < 0 {
            return false;
        }
        self.audio_runtime.set_active(entity, active)
    }

    /// Resolve an area music/ambient table row to its audio resref.
    #[func]
    fn audio_track_resref(&self, kind: GString, id: i64) -> GString {
        let kind = kind.to_string();
        let Some(audio) = self.view().map(|v| &v.audio) else {
            return GString::new();
        };
        let tracks = if kind == "music" {
            &audio.music_tracks
        } else {
            &audio.ambient_tracks
        };
        tracks
            .iter()
            .find(|track| i64::from(track.id) == id)
            .and_then(|track| track.resource.as_deref())
            .map_or_else(GString::new, GString::from)
    }

    /// Serialized area audio defaults and current audio-state settings.
    #[func]
    fn area_audio_json(&self) -> GString {
        self.view()
            .and_then(|view| serde_json::to_string(&view.audio).ok())
            .map_or_else(GString::new, |json| GString::from(json.as_str()))
    }

    /// The effective script-controlled music, ambient and sound-object state
    /// restored with a save. Playback cursors and scheduler RNG stay frontend
    /// state and are intentionally rebuilt.
    #[func]
    fn audio_presentation_json(&self) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |stepper| {
            let state = serde_json::json!({
                "music": stepper.snapshot().presentation.music,
                "ambient": stepper.snapshot().presentation.ambient,
                "sounds": stepper.snapshot().presentation.sounds,
                "dialogue": stepper.dialogue(),
            });
            serde_json::to_string(&state)
                .map_or_else(|_| GString::new(), |json| GString::from(json.as_str()))
        })
    }

    /// Whether the core's effective battle-music state is active.
    #[func]
    fn audio_battle_music_active(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|stepper| stepper.snapshot().presentation.music.battle_music_active)
    }

    /// (v23) The area's lighting settings (ADR-0039), decoded for
    /// `scripts/area_lighting.gd`: `ambient`, `sun_ambient`, `sun_diffuse` and
    /// `fog_color` are colours (absent when the area has none), `fog_on` a
    /// bool, `fog_near` and `fog_far` metres, `wind_power` the ARE's `WindPower`, `default_envmap` (v24) the
    /// area's default environment map resref (absent when none). Empty without a module.
    #[func]
    fn area_lighting(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(l) = self.view().map(|v| &v.lighting) else {
            return d;
        };
        let colour = |w: u32| {
            let [r, g, b] = crate::lighting::decode_colour(w);
            Color::from_rgb(r, g, b)
        };
        for (key, word) in [
            ("ambient", l.dynamic_ambient),
            ("sun_ambient", l.sun_ambient),
            ("sun_diffuse", l.sun_diffuse),
            ("fog_color", l.fog_color),
        ] {
            if let Some(w) = word {
                d.set(key, colour(w));
            }
        }
        d.set("fog_on", l.fog_on);
        d.set("fog_near", crate::lighting::mm_to_m(l.fog_near_mm));
        d.set("fog_far", crate::lighting::mm_to_m(l.fog_far_mm));
        d.set("wind_power", i64::from(l.wind_power));
        if let Some(name) = &l.default_envmap {
            d.set("default_envmap", name.as_str());
        }
        d
    }

    /// (v39, additive) The area's grass (ADR-0039 amendment 2), empty when the
    /// ARE names no grass texture. Keys: `tex_name` (lowercase resref),
    /// `density` (tufts per square metre as stored), `quad_size` (metres),
    /// `ambient`, `diffuse` and `emissive` (colours), `probabilities`
    /// (PackedFloat32Array: upper-left, upper-right, lower-left, lower-right
    /// atlas quarter) and `materials` (PackedInt32Array: the `surfacemat.2da`
    /// rows flagged as grass). `scripts/grass.gd` draws it.
    #[func]
    fn area_grass(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(g) = self.view().and_then(|v| v.lighting.grass.as_ref()) else {
            return d;
        };
        let colour = |w: u32| {
            let [r, g, b] = crate::lighting::decode_colour(w);
            Color::from_rgb(r, g, b)
        };
        d.set("tex_name", g.tex_name.as_str());
        d.set("density", crate::lighting::mm_to_m(g.density_milli));
        d.set("quad_size", crate::lighting::mm_to_m(g.quad_size_mm));
        d.set("ambient", colour(g.ambient));
        d.set("diffuse", colour(g.diffuse));
        d.set("emissive", colour(g.emissive));
        let probabilities: PackedFloat32Array = g
            .probability_milli
            .iter()
            .map(|p| crate::lighting::mm_to_m(*p))
            .collect();
        d.set("probabilities", &probabilities);
        let materials: PackedInt32Array = g
            .materials
            .iter()
            .map(|m| i32::try_from(*m).unwrap_or(i32::MAX))
            .collect();
        d.set("materials", &materials);
        d
    }

    /// (v39, additive) The area's camera style (ADR-0039 amendment 3): the
    /// `camerastyle.2da` row the ARE names, empty when it names none or the row
    /// is unusable. Keys: `row`, `distance` and `height` (metres), `pitch` and
    /// `view_angle` (degrees). `scripts/camera_style.gd` turns it into the
    /// orbit camera's default framing.
    #[func]
    fn area_camera_style(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(s) = self.view().and_then(|v| v.lighting.camera_style.as_ref()) else {
            return d;
        };
        d.set("row", i64::from(s.row));
        d.set("distance", crate::lighting::mm_to_m(s.distance_mm));
        d.set("height", crate::lighting::mm_to_m(s.height_mm));
        // `mm_to_m` divides by 1000: thousandths of a degree too.
        d.set("pitch", crate::lighting::mm_to_m(s.pitch_millideg));
        d.set(
            "view_angle",
            crate::lighting::mm_to_m(s.view_angle_millideg),
        );
        d
    }

    /// The `surfacemat.2da` row of each walkmesh face, in core face order
    /// (see `walkmesh_triangles`).
    #[func]
    fn walkmesh_materials(&self) -> PackedInt32Array {
        let mut out = PackedInt32Array::new();
        if let Some(v) = self.view() {
            for f in &v.walkmesh.faces {
                out.push(i32::try_from(f.material).unwrap_or(i32::MAX));
            }
        }
        out
    }

    /// Resolve the area's default day music, battle music, or ambient sound.
    #[func]
    fn area_audio_default(&self, kind: GString) -> GString {
        let Some(audio) = self.view().map(|v| &v.audio) else {
            return GString::new();
        };
        let (id, tracks) = match kind.to_string().as_str() {
            "music" => (audio.music_day, &audio.music_tracks),
            "battle" => (audio.music_battle, &audio.music_tracks),
            "ambient" => (audio.ambient_day, &audio.ambient_tracks),
            _ => return GString::new(),
        };
        id.and_then(|id| tracks.iter().find(|track| track.id == id))
            .and_then(|track| track.resource.as_deref())
            .map_or_else(GString::new, GString::from)
    }

    /// The asset cache directory of the loaded module (empty if none).
    #[func]
    fn cache_dir(&self) -> GString {
        self.cache_dir.as_ref().map_or_else(GString::new, |p| {
            GString::from(p.to_string_lossy().as_ref())
        })
    }

    /// Resolve and lazily prepare a WAV/MP3 resource for Godot playback.
    /// This performs resource I/O and conversion on the frontend request path,
    /// outside core stepping. Empty means missing or unsupported audio.
    #[func]
    fn prepare_audio(&mut self, resref: GString) -> Dictionary<StringName, GString> {
        let name = resref.to_string().to_ascii_lowercase();
        let Some(resources) = self.audio_resources.as_mut() else {
            return Dictionary::new();
        };
        let Some(cache) = self.audio_cache.as_ref() else {
            return Dictionary::new();
        };
        let resolved = match resources.resolve(&name) {
            Ok(Some(resolved)) => resolved,
            Ok(None) => return Dictionary::new(),
            Err(error) => {
                godot_warn!("CotoroidWorld: audio `{name}` unavailable: {error}");
                return Dictionary::new();
            }
        };
        match cache.prepare(&name, &resolved.0, &resolved.1) {
            Ok(asset) => {
                let mut result = Dictionary::new();
                result.set(
                    "path",
                    &GString::from(asset.path.to_string_lossy().as_ref()),
                );
                result.set(
                    "encoding",
                    &GString::from(match asset.encoding {
                        AudioOutputEncoding::Mp3 => "mp3",
                        AudioOutputEncoding::WavPcm => "wav",
                    }),
                );
                result.set("provider", &GString::from(asset.provider.as_str()));
                result
            }
            Err(error) => {
                godot_warn!("CotoroidWorld: audio `{name}` unsupported: {error}");
                Dictionary::new()
            }
        }
    }

    /// Resolve, parse, admit, and prepare lip sync data from candidate resrefs.
    ///
    /// Evaluates candidates in order. A candidate that is missing, fails to
    /// parse, or is not admitted (`Lip::admit`) is
    /// skipped and cached as a tombstone (warned once). An admitted LIP keeps
    /// its keyframe order, duplicate timestamps and raw shape bytes; its last
    /// time is snapped to the length. Results are cached per resource context.
    ///
    /// Returns a Dictionary with `resref`, `length_seconds`, `times`, and `shapes`,
    /// or an empty Dictionary if no valid candidate is found.
    #[func]
    fn prepare_lip(&mut self, candidates: PackedStringArray) -> VarDictionary {
        let Some(resources) = self.audio_resources.as_mut() else {
            return VarDictionary::new();
        };

        for candidate_gstr in candidates.as_slice() {
            let resref = candidate_gstr.to_string().trim().to_ascii_lowercase();
            if resref.is_empty() {
                continue;
            }

            if let Some(cached) = self.lip_cache.get(&resref) {
                if let Some(lip) = cached {
                    return lip_to_dict(lip);
                }
                continue;
            }

            let resolved = match resources.resolve_lip(&resref) {
                Ok(Some(res)) => res,
                Ok(None) => {
                    self.lip_cache.insert(resref, None);
                    continue;
                }
                Err(error) => {
                    godot_warn!("CotoroidWorld: lip `{resref}` unavailable: {error}");
                    self.lip_cache.insert(resref, None);
                    continue;
                }
            };

            let parsed = match cotoroid_formats::lip::Lip::parse_optional(&resolved.1) {
                Ok(Some(lip)) => lip,
                Ok(None) => {
                    // A zero-byte LIP is no lip track: no mouth, nothing to warn about.
                    self.lip_cache.insert(resref, None);
                    continue;
                }
                Err(error) => {
                    godot_warn!("CotoroidWorld: lip `{resref}` parse failed: {error}");
                    self.lip_cache.insert(resref, None);
                    continue;
                }
            };

            let admitted = match parsed.admit() {
                Ok(admitted) => admitted,
                Err(reason) => {
                    godot_warn!("CotoroidWorld: lip `{resref}` rejected (no mouth): {reason}");
                    self.lip_cache.insert(resref, None);
                    continue;
                }
            };

            let times = PackedFloat32Array::from(admitted.times.as_slice());
            let shapes = PackedByteArray::from(admitted.shapes.as_slice());

            let cached = CachedLip {
                resref: resref.clone(),
                length_seconds: admitted.length,
                times,
                shapes,
            };

            let dict = lip_to_dict(&cached);
            self.lip_cache.insert(resref, Some(cached));
            return dict;
        }

        VarDictionary::new()
    }

    /// (v16, ADR-0034) Samples a LIP sequence at time `t` (seconds), returning a dictionary
    /// with `left_shape: int`, `right_shape: int`, and `blend: float`.
    #[func]
    fn sample_lip(
        &self,
        times: PackedFloat32Array,
        shapes: PackedByteArray,
        t: f64,
    ) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(sample) =
            cotoroid_formats::lip::sample_lip_slices(times.as_slice(), shapes.as_slice(), t as f32)
        {
            d.set("left_shape", sample.left_shape as i64);
            d.set("right_shape", sample.right_shape as i64);
            d.set("blend", sample.blend as f64);
        } else {
            d.set("left_shape", 0);
            d.set("right_shape", 0);
            d.set("blend", 0.0);
        }
        d
    }

    /// Enhanced lip sync (`cotoroid_frontend::lip_style`): where in a `talk` clip of `length` seconds the artist
    /// keyed mouth shape `shape`.
    #[func]
    fn keyed_lip_time(&self, shape: i64, length: f64) -> f64 {
        let shape = usize::try_from(shape).unwrap_or(0);
        f64::from(LipStyle::Enhanced.pose_time(shape, length as f32))
    }

    /// Enhanced lip sync: the mouth's phase after `delta` seconds, when `heard` seconds of its voice were heard.
    #[func]
    fn follow_voice(&self, phase: f64, delta: f64, heard: f64) -> f64 {
        f64::from(lip_style::follow(phase as f32, delta as f32, heard as f32))
    }

    /// Enhanced lip sync: what the voice of a line says, for `hear_voice`. Empty when that is not known.
    #[func]
    fn voice_text(&self, strref: i64, embedded: bool) -> GString {
        let text = DialogueText {
            strref: u32::try_from(strref).ok(),
            embedded,
        };
        let own = self.stepper.as_ref().and_then(|own| own.voice_text(text));
        own.map_or_else(GString::new, |own| GString::from(own.as_str()))
    }

    /// Enhanced lip sync: whether the mouth of `voice` came with the program (`speech::mouths`), so that it need not be
    /// listened to. `heard_voice` has it by `key` at once, or after the heads of `files` were measured on a thread.
    #[func]
    fn know_voice(&mut self, key: GString, voice: GString, files: PackedStringArray) -> bool {
        let (Some(mouths), Some(resources)) = (&self.mouths, &self.audio_resources) else {
            return false;
        };
        let Ok(Some((_, bytes))) = resources.resolve(&voice.to_string()) else {
            return false;
        };
        let own = speech::mouths::key(&cotoroid_assets::sha256_hex(&bytes));
        let Some(own) = own.filter(|own| mouths.knows(*own)) else {
            return false;
        };
        let files = head_files(&files);
        let listened = if speech::are_measured(&files) {
            match mouths.heard(own, &files) {
                Some(heard) => Listened::Done(heard),
                None => return false,
            }
        } else {
            let mouths = Arc::clone(mouths);
            Listened::Under(JoinOnDrop::new(std::thread::spawn(move || {
                mouths.heard(own, &files)
            })))
        };
        self.voices.insert(key.to_string(), listened);
        true
    }

    /// Enhanced lip sync: listens to a voice on a thread of its own (`cotoroid_frontend::speech`). `frames` is its
    /// decoded sound, `text` what it says, and `files` the converted models of who speaks. `key` names it from then on.
    #[func]
    fn hear_voice(
        &mut self,
        key: GString,
        frames: PackedVector2Array,
        rate: i64,
        text: GString,
        files: PackedStringArray,
    ) {
        let samples: Vec<f32> = frames
            .as_slice()
            .iter()
            .map(|frame| f32::midpoint(frame.x, frame.y))
            .collect();
        let files = head_files(&files);
        let text = Some(text.to_string()).filter(|text| !text.is_empty());
        let rate = u32::try_from(rate).unwrap_or(0);
        let listens = std::thread::spawn(move || {
            Some(speech::listen(text.as_deref(), &samples, rate, &files))
        });
        self.voices
            .insert(key.to_string(), Listened::Under(JoinOnDrop::new(listens)));
    }

    /// What was found in a voice: `said`, whether `mouth_pose` knows how it is said, its `length` in seconds, and else
    /// its `pauses` (x from, y to, seconds). Empty while it is still listened to. `unknown` if it has to be listened to
    /// after `know_voice`.
    #[func]
    fn heard_voice(&mut self, key: GString) -> VarDictionary {
        let key = key.to_string();
        let mut result = VarDictionary::new();
        let own = match self.voices.remove(&key) {
            Some(Listened::Under(listens)) if !listens.is_finished() => Listened::Under(listens),
            Some(Listened::Under(listens)) => match listens.join() {
                Ok(None) => {
                    result.set("unknown", true);
                    return result;
                }
                own => Listened::Done(own.ok().flatten().unwrap_or_default()),
            },
            Some(done) => done,
            None => Listened::Done(Heard::default()),
        };
        if let Listened::Done(heard) = &own {
            let length = heard.said.as_ref().map_or(0.0, |said| said.speech.length());
            let pauses: PackedVector2Array = heard
                .pauses
                .iter()
                .map(|(from, to)| Vector2::new(*from, *to))
                .collect();
            result.set("said", heard.said.is_some());
            result.set("length", f64::from(length));
            result.set("pauses", &pauses);
        }
        self.voices.insert(key, own);
        result
    }

    /// The bones of the mouth of model `part` (its place among the files of `hear_voice`) when `seconds` of the voice were
    /// heard: a `Vector3` for a place and a `Quaternion` for a turn, by the bone's name. Empty for a model without a mouth.
    #[func]
    fn mouth_pose(&self, key: GString, part: i64, seconds: f64) -> VarDictionary {
        let mut result = VarDictionary::new();
        let Some(Listened::Done(Heard {
            said: Some(said), ..
        })) = self.voices.get(&key.to_string())
        else {
            return result;
        };
        let part = usize::try_from(part)
            .ok()
            .and_then(|part| said.heads.get(part));
        let Some(head) = part.and_then(Option::as_ref) else {
            return result;
        };
        for pose in said.speech.pose(head, seconds as f32) {
            if let Some([x, y, z]) = pose.place {
                result.set(&*pose.bone, Vector3::new(x, y, z));
            } else if let Some([x, y, z, w]) = pose.turn {
                result.set(&*pose.bone, Quaternion::new(x, y, z, w));
            }
        }
        result
    }

    /// Forgets every voice, such as when another module may have others of the same names.
    #[func]
    fn forget_voices(&mut self) {
        self.voices.clear();
        self.ahead = VoicesAhead::default();
    }

    /// Enhanced lip sync: a line that may be spoken soon and was not named before, to be listened to when nothing else
    /// is: its `voice`, the `entity` that would speak, and `strref` and `embedded` as for `voice_text`. Empty when there
    /// is none for now.
    #[func]
    fn voice_ahead(&mut self) -> VarDictionary {
        let mut result = VarDictionary::new();
        let Some(stepper) = &self.stepper else {
            return result;
        };
        if let Some(line) = self.ahead.next(stepper)
            && let Some(entity) = stepper.index_of(line.speaker)
        {
            result.set("voice", line.voice.as_str());
            result.set("entity", entity as i64);
            result.set("strref", line.text.strref.map_or(-1, i64::from));
            result.set("embedded", line.text.embedded);
        }
        result
    }

    /// Lets the world stand still until a line that has just begun can be spoken (`Stepper::await_voice`).
    #[func]
    fn await_voice(&mut self, awaits: bool) {
        if let Some(stepper) = &mut self.stepper {
            stepper.await_voice(awaits);
        }
    }

    /// Enhanced lip sync: the keys of a LIP (`times`, `shapes`) with the mouth shut in `pauses`.
    #[func]
    fn shut_lip_in_pauses(
        &self,
        times: PackedFloat32Array,
        shapes: PackedByteArray,
        pauses: PackedVector2Array,
    ) -> VarDictionary {
        let pauses: Vec<_> = pauses
            .as_slice()
            .iter()
            .map(|pause| (pause.x, pause.y))
            .collect();
        let (times, shapes) =
            lip_style::shut_in_pauses(times.as_slice(), shapes.as_slice(), &pauses);
        let mut result = VarDictionary::new();
        result.set("times", &PackedFloat32Array::from(times));
        result.set("shapes", &PackedByteArray::from(shapes));
        result
    }

    /// Absolute path of the converted GLB of `model` (empty when the cache
    /// does not hold it).
    #[func]
    fn model_path(&self, model: GString) -> GString {
        self.models
            .get(&model.to_string().to_ascii_lowercase())
            .filter(|p| p.is_file())
            .map_or_else(GString::new, |p| {
                GString::from(p.to_string_lossy().as_ref())
            })
    }

    /// Number of layout rooms.
    #[func]
    fn room_count(&self) -> i64 {
        self.view()
            .map_or(0, |v| saturating_i64(v.rooms.len() as u64))
    }

    /// Model resref of room `i`.
    #[func]
    fn room_model(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.view()?.rooms.get(i))
            .map_or_else(GString::new, |r| GString::from(r.model.as_str()))
    }

    /// Where the layout places room `i` (Godot metres).
    #[func]
    fn room_position(&self, i: i64) -> Vector3 {
        Self::index(i)
            .and_then(|i| self.view()?.rooms.get(i))
            .map_or(Vector3::ZERO, |r| core_point(r.position))
    }

    /// Index of the player in the entity list (-1 without a module).
    #[func]
    fn player_index(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(Stepper::player_index)
            .map_or(-1, |i| saturating_i64(i as u64))
    }

    /// Kind of entity `i` (`player`, `creature`, `door`, ...). Entity
    /// indices are the module's entity descriptors in order; an index keeps
    /// naming the same entity after a script destroys it.
    #[func]
    fn entity_kind(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_kind(i))
            .map_or_else(GString::new, |k| GString::from(kind_name(k)))
    }

    /// Whether entity `i` still exists in the core (false once a script
    /// destroyed it). Dead entities should be hidden, not reindexed.
    #[func]
    fn entity_alive(&self, i: i64) -> bool {
        Self::index(i).is_some_and(|i| self.stepper.as_ref().is_some_and(|s| s.entity_alive(i)))
    }

    /// (66f) Whether the party leader is walking through entity `i` now (the
    /// snapshot's `passing` list); the frontend fades it. Presentation only.
    #[func]
    fn entity_passed_through(&self, i: i64) -> bool {
        Self::index(i).is_some_and(|i| {
            self.stepper
                .as_ref()
                .is_some_and(|s| s.entity_passed_through(i))
        })
    }

    /// The indices of the entities the party leader is walking through now
    /// (the snapshot's `passing` list), for one call a frame instead of one an
    /// entity.
    #[func]
    fn passing_indices(&self) -> PackedInt32Array {
        let Some(stepper) = self.stepper.as_ref() else {
            return PackedInt32Array::new();
        };
        stepper
            .snapshot()
            .passing
            .iter()
            .filter_map(|id| stepper.index_of(*id))
            .filter_map(|i| i32::try_from(i).ok())
            .collect()
    }

    /// (67c) Whether entity `i` is in stealth mode (the snapshot's
    /// `stealthed` list). Presentation only; the drawing is left for 67f.
    #[func]
    fn entity_stealthed(&self, i: i64) -> bool {
        Self::index(i).is_some_and(|i| self.stepper.as_ref().is_some_and(|s| s.entity_stealthed(i)))
    }

    /// (ADR-0029 amendment 28) Whether a script told entity `i` not to be
    /// drawn (`EnableRendering`). It is in the world as before.
    #[func]
    fn entity_hidden(&self, i: i64) -> bool {
        Self::index(i).is_some_and(|i| self.stepper.as_ref().is_some_and(|s| s.entity_hidden(i)))
    }

    /// Tag of entity `i` (empty if none).
    #[func]
    fn entity_tag(&self, i: i64) -> GString {
        self.descriptor(i)
            .and_then(|d| d.tag.clone())
            .map_or_else(GString::new, |t| GString::from(t.as_str()))
    }

    /// Display name of entity `i` (`GetName`: a creature's name, a
    /// placeable's `LocName`), else its tag.
    #[func]
    fn entity_name(&self, i: i64) -> GString {
        let name = self.stepper.as_ref().and_then(|s| {
            let id = s.entity_id(usize::try_from(i).ok()?)?;
            s.character_sheet(id)
                .and_then(|sheet| sheet.name)
                .filter(|n| !n.is_empty())
                .or_else(|| s.placeable_name(id))
        });
        match name {
            Some(n) if !n.is_empty() => GString::from(n.as_str()),
            _ => self.entity_tag(i),
        }
    }

    /// The name of where door `i` leads (its `TransitionDestin`), empty when
    /// it names none or does not leave the module: the area-transition panel's text (ADR-0023 amendment
    /// 7). Presentation only.
    #[func]
    fn entity_destination(&self, i: i64) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        usize::try_from(i)
            .ok()
            .and_then(|i| stepper.entity_id(i))
            .and_then(|id| stepper.door_destination(id))
            .map_or_else(GString::new, |t| GString::from(t.as_str()))
    }

    /// The trigger that leads to another module, names where, and is nearest
    /// the leader within `reach_m` metres on the ground: `index` (-1 when the
    /// frontend holds no slot for it), `distance` (metres, 0 inside it) and
    /// `text`. Empty when there is none (ADR-0023 amendment 10).
    /// Presentation only.
    #[func]
    fn trigger_exit_near(&self, reach_m: f64) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return d;
        };
        if !reach_m.is_finite() || reach_m < 0.0 {
            return d;
        }
        #[allow(clippy::cast_possible_truncation)]
        let reach_mm = (reach_m.min(1.0e6) * 1000.0) as i64;
        let Some((id, mm, text)) = stepper.trigger_exit_near(reach_mm) else {
            return d;
        };
        let index = stepper
            .index_of(id)
            .and_then(|i| i64::try_from(i).ok())
            .unwrap_or(-1);
        #[allow(clippy::cast_precision_loss)]
        let metres = mm as f64 / 1000.0;
        d.set("index", index);
        d.set("distance", metres);
        d.set("text", &GString::from(text.as_str()));
        d
    }

    /// Model resref of entity `i` (empty if none).
    #[func]
    fn entity_model(&self, i: i64) -> GString {
        self.descriptor(i)
            .and_then(|d| d.model.clone())
            .map_or_else(GString::new, |t| GString::from(t.as_str()))
    }

    /// Head model resref of entity `i` (empty if none): the model to attach
    /// at the body model's `headhook` node (`specs/module-loading.md`).
    /// Presentation only; the core decides which creatures have a head.
    #[func]
    fn entity_head(&self, i: i64) -> GString {
        self.head_model(i).map_or_else(GString::new, GString::from)
    }

    /// Yaw of entity `i` in radians about Godot +Y, interpolated.
    #[func]
    fn entity_yaw(&self, i: i64) -> f32 {
        let alpha = self.alpha();
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.interpolated_yaw(i, alpha))
            .unwrap_or(0.0) as f32
    }

    /// The module entry facing as a yaw in radians.
    #[func]
    fn entry_yaw(&self) -> f32 {
        self.view()
            .map_or(0.0, |v| facing_to_yaw(v.entry_facing) as f32)
    }

    /// Walkmesh triangles in Godot metres, three vertices per face, in core
    /// face order.
    #[func]
    fn walkmesh_triangles(&self) -> PackedVector3Array {
        let mut out = PackedVector3Array::new();
        let Some(v) = self.view() else {
            return out;
        };
        for f in &v.walkmesh.faces {
            for i in f.vertices {
                if let Some(p) = v.walkmesh.vertices.get(i as usize) {
                    out.push(core_point(*p));
                }
            }
        }
        out
    }

    /// Class of each walkmesh face: 0 walkable, 1 non-walkable, 2 degenerate.
    #[func]
    fn walkmesh_classes(&self) -> PackedInt32Array {
        let mut out = PackedInt32Array::new();
        if let Some(v) = self.view() {
            for f in &v.walkmesh.faces {
                out.push(match f.class {
                    cotoroid_protocol::FaceClass::Walkable => 0,
                    cotoroid_protocol::FaceClass::NonWalkable => 1,
                    cotoroid_protocol::FaceClass::Degenerate => 2,
                });
            }
        }
        out
    }

    /// Trigger and encounter polygons (Godot metres), one array each.
    #[func]
    fn polygons(&self) -> Array<PackedVector3Array> {
        let mut out = Array::new();
        if let Some(v) = self.view() {
            for p in &v.polygons {
                let mut pts = PackedVector3Array::new();
                for q in &p.points {
                    pts.push(core_point(*q));
                }
                out.push(&pts);
            }
        }
        out
    }

    /// The planned path of entity `i` (Godot metres; empty if none).
    #[func]
    fn path_points(&self, i: i64) -> PackedVector3Array {
        let mut out = PackedVector3Array::new();
        if let Some(path) = Self::index(i).and_then(|i| Some(self.stepper.as_ref()?.path_m(i))) {
            for p in path {
                out.push(to_vector3(p));
            }
        }
        out
    }

    /// The nearest walkmesh point under the ray `origin + t * dir` (Godot
    /// metres), or `null`. Presentation only: the core decides whether the
    /// point is a legal target.
    #[func]
    fn pick(&self, origin: Vector3, dir: Vector3) -> Variant {
        let o = [
            f64::from(origin.x),
            f64::from(origin.y),
            f64::from(origin.z),
        ];
        let d = [f64::from(dir.x), f64::from(dir.y), f64::from(dir.z)];
        self.stepper
            .as_ref()
            .and_then(|s| s.pick(o, d))
            .map_or_else(Variant::nil, |p| to_vector3(p).to_variant())
    }

    /// The latest rejection reason (empty if none), e.g. `TargetOffMesh`.
    #[func]
    fn last_reject(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(Stepper::last_reject)
            .map_or_else(GString::new, |(_, r)| {
                GString::from(format!("{r:?}").as_str())
            })
    }

    /// Queues a `MoveIntent` for entity `entity_index` towards `target`
    /// (Godot metres, Y up). It reaches the core with the next tick batch;
    /// the core decides whether it is legal. Returns the command's id (1,
    /// 2, ...), or -1 (and queues nothing) if the index is unknown or the
    /// target is not finite. Not a player gesture (ADR-0013 decision 10):
    /// tools, tests and the debug click use it.
    #[func]
    fn move_to(&mut self, entity_index: i64, target: Vector3) -> i64 {
        let Some(stepper) = self.stepper.as_mut() else {
            godot_warn!("CotoroidWorld.move_to called before the node is ready");
            return -1;
        };
        let Ok(index) = usize::try_from(entity_index) else {
            return -1;
        };
        let target_m = [
            f64::from(target.x),
            f64::from(target.y),
            f64::from(target.z),
        ];
        stepper
            .move_to(index, target_m)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// The Classic object click (ADR-0020, ADR-0022): queues `Interact` of
    /// the leader with entity `entity_index` (`Attack` when the core's
    /// affordances make attacking its default action), replacing the
    /// leader's queue. Picking the entity under the cursor is the scene's
    /// job; the core validates.
    /// Returns the command's id, or -1 for an unknown index or no leader.
    #[func]
    fn interact(&mut self, entity_index: i64) -> i64 {
        let (Some(stepper), Ok(index)) = (self.stepper.as_mut(), usize::try_from(entity_index))
        else {
            return -1;
        };
        stepper
            .interact(index)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// A modern contextual interact key: `Interact` of the leader with the
    /// nearest available affordance. Returns the command's id, or -1.
    #[func]
    fn interact_nearest(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .and_then(|s| s.interact_nearest().ok())
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules `Interact` of the leader with entity `entity_index` at core
    /// tick `tick` (`append`: queue behind; verification scripts, same
    /// meaning as `cotoroid-cli module run --interact TICK:#INDEX`).
    /// Returns the command's id, or -1.
    #[func]
    fn schedule_interact(&mut self, tick: i64, entity_index: i64, append: bool) -> i64 {
        let (Some(stepper), Ok(tick), Ok(index)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(entity_index),
        ) else {
            return -1;
        };
        stepper
            .schedule_interact(tick, index, append)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules `Attack` of the leader on entity `entity_index` at core
    /// tick `tick` (`append`: queue behind; verification scripts, same
    /// meaning as `cotoroid-cli module run --attack TICK:#0:#INDEX`).
    /// Returns the command's id, or -1.
    #[func]
    fn schedule_attack(&mut self, tick: i64, entity_index: i64, append: bool) -> i64 {
        let (Some(stepper), Ok(tick), Ok(index)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(entity_index),
        ) else {
            return -1;
        };
        stepper
            .schedule_attack(tick, index, append)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Whether entity `entity_index` is an available entry of the leader's
    /// affordance set (the hover highlight is drawn only then).
    #[func]
    fn is_affordance(&self, entity_index: i64) -> bool {
        let Some(stepper) = self.stepper.as_ref() else {
            return false;
        };
        let Ok(i) = usize::try_from(entity_index) else {
            return false;
        };
        if stepper.entity_is_staged(i) {
            return false;
        }
        let Some(id) = stepper.entity_id(i) else {
            return false;
        };
        stepper.with_display_affordances(|list| crate::input::hover_highlight(list, id))
    }

    /// Whether the leader has a clear line of sight to entity `entity_index`,
    /// as the core's affordances report it (`Affordance::line_of_sight`, eye to
    /// eye, ADR-0024). True when the world has no walkmesh to test against, and
    /// false for an entity that is not in the affordance list or has no leader.
    /// The frontend uses it to pick only enemies that can be seen (auto-next
    /// and the next-target key); it never works sight out itself.
    #[func]
    fn in_line_of_sight(&self, entity_index: i64) -> bool {
        let Some(stepper) = self.stepper.as_ref() else {
            return false;
        };
        let Ok(i) = usize::try_from(entity_index) else {
            return false;
        };
        let Some(id) = stepper.entity_id(i) else {
            return false;
        };
        stepper.with_display_affordances(|list| {
            list.iter()
                .find(|a| a.target == id)
                .is_some_and(|a| a.line_of_sight.unwrap_or(true))
        })
    }

    /// The indices of the available entries of the leader's affordance set,
    /// nearest first (the core's canonical order).
    #[func]
    fn affordance_indices(&self) -> PackedInt32Array {
        let Some(stepper) = self.stepper.as_ref() else {
            return PackedInt32Array::new();
        };
        // Shown, not acted on (the transition panel near a door that leads away).
        stepper.with_display_affordances(|list| {
            list.iter()
                .filter(|a| a.unavailable.is_none())
                .filter_map(|a| stepper.index_of(a.target))
                .filter_map(|i| i32::try_from(i).ok())
                .collect()
        })
    }

    /// Queues a `Steer` for entity `entity_index` along the ground direction
    /// `dir` (Godot `x`, `z`; any length) with `gait` ("stop", "walk" or
    /// "run"). Returns the command's id, or -1 (and queues nothing) for an
    /// unknown entity or gait or a zero or non-finite direction. The core
    /// decides whether the steer is legal.
    #[func]
    fn steer_dir(&mut self, entity_index: i64, dir: Vector2, gait: GString) -> i64 {
        let Some(heading) = heading_from_frontend_dir([f64::from(dir.x), f64::from(dir.y)]) else {
            return -1;
        };
        self.steer_with(entity_index, heading, &gait.to_string())
    }

    /// Queues a `Steer` for entity `entity_index` along the core facing
    /// `facing` (0..65535, 65536 per turn) with `gait` (see `steer_dir`).
    /// Returns the command's id, or -1.
    #[func]
    fn steer_facing(&mut self, entity_index: i64, facing: i64, gait: GString) -> i64 {
        let Ok(facing) = u16::try_from(facing) else {
            return -1;
        };
        self.steer_with(entity_index, Facing(facing), &gait.to_string())
    }

    /// Schedules a `Steer` of entity `entity_index` along the core facing
    /// `facing` with `gait` at core tick `tick` (verification scripts; same
    /// meaning as `cotoroid-cli module run --steer TICK:FACING:GAIT`).
    /// Returns the command's id, or -1.
    #[func]
    fn schedule_steer_facing(
        &mut self,
        tick: i64,
        entity_index: i64,
        facing: i64,
        gait: GString,
    ) -> i64 {
        let (Some(stepper), Ok(tick), Ok(index), Ok(facing), Some(gait)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(entity_index),
            u16::try_from(facing),
            gait_from_name(&gait.to_string()),
        ) else {
            return -1;
        };
        stepper
            .schedule_steer(tick, index, Facing(facing), gait)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// The latest command result as one line (`#12 accepted`, `#13
    /// rejected: input_locked:no_clicks`); empty before the first.
    #[func]
    fn last_result(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(Stepper::last_result)
            .map_or_else(GString::new, |(id, _, outcome)| {
                GString::from(outcome_text(id, &outcome).as_str())
            })
    }

    /// The control state as one line: the leader and each active lock with
    /// the command classes it blocks, for example `leader 0:0  locks:
    /// no_clicks[movement,interaction]`.
    #[func]
    fn control_text(&self) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(control_text(s.control()).as_str())
        })
    }

    /// The gait of entity `i` while the core moves it ("walk", "run"), else
    /// empty.
    #[func]
    fn entity_gait(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_view(i)?.gait)
            .map_or_else(GString::new, |g| GString::from(gait_name(g)))
    }

    /// Writes the recorded command log (every command handed to the core,
    /// per tick) to `path` as JSON. Returns `false` (see the Godot error
    /// log) on failure. Nothing is written unless this is called.
    #[func]
    fn write_command_log(&self, path: GString) -> bool {
        let Some(stepper) = self.stepper.as_ref() else {
            return false;
        };
        match stepper.write_command_log(Path::new(&path.to_string())) {
            Ok(()) => true,
            Err(e) => {
                godot_error!("CotoroidWorld: cannot write the command log: {e}");
                false
            }
        }
    }

    /// Reports a key press or release to the Classic keyboard adapter by key
    /// name (`OS.get_keycode_string(event.keycode)`, for example "W").
    /// Returns whether the key is bound. The bindings and the gait mapping
    /// are in Rust (`input.rs`); the script only reports key state.
    #[func]
    fn input_key(&mut self, key_name: GString, pressed: bool) -> bool {
        self.classic.key_event(&key_name.to_string(), pressed)
    }

    /// Reports a press or release of the movement action named `action_name` (the
    /// frontend key map's name: `move_forward`, `walk`, ...). Returns
    /// whether it is one. The key map in GDScript owns the keys; the adapter holds
    /// which actions are down.
    #[func]
    fn input_action(&mut self, action_name: GString, pressed: bool) -> bool {
        self.classic.action_event(&action_name.to_string(), pressed)
    }

    /// Releases every key of the Classic adapter (focus lost).
    #[func]
    fn input_release_all(&mut self) {
        self.classic.release_all();
    }

    /// `1` while the camera-rotate-left key is held (the orbit yaw
    /// increases), `-1` while rotate-right is held, else `0`.
    #[func]
    fn input_camera_yaw_sign(&self) -> i64 {
        i64::from(self.classic.camera_yaw_sign())
    }

    /// Turns the held Classic keys and the camera's yaw (radians about Godot
    /// +Y) into a `Steer` for the player, and queues it only if the heading
    /// (to 1/1024 turn) or the gait changed since the last one. Returns the
    /// queued command's id, or -1 when nothing was sent.
    #[func]
    fn input_poll(&mut self, camera_yaw: f64) -> i64 {
        let Some(stepper) = self.stepper.as_mut() else {
            return -1;
        };
        // The held keys steer the party leader (ADR-0027): the player until a
        // switch, then whoever the core says leads. The core validates.
        let Some(index) = stepper.leader_index().or_else(|| stepper.player_index()) else {
            return -1;
        };
        // While the clock is held the core refuses a Steer, so nothing is sent
        // (and nothing counted as sent) until it runs again.
        let held = stepper.clock_is_held();
        let Some(request) = self
            .classic
            .poll_unless_held(camera_yaw, stepper.control(), held)
        else {
            return -1;
        };
        stepper
            .steer(index, request.heading, request.gait)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules a move of entity `entity_index` to core millimetres
    /// `(x, y, z)` at core tick `tick` (verification scripts; same meaning as
    /// `cotoroid-cli module run --move TICK:x,y,z`).
    #[func]
    fn schedule_move_mm(&mut self, tick: i64, entity_index: i64, x: i64, y: i64, z: i64) -> bool {
        let (Some(stepper), Ok(tick), Ok(index)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(entity_index),
        ) else {
            return false;
        };
        stepper
            .schedule_move(tick, index, Position::new(x, y, z))
            .is_ok()
    }

    /// True while a conversation that takes over the play context is in
    /// progress (the control view says `Conversation`, or the snapshot holds
    /// a non-bark dialogue). A bark is not active in this sense.
    #[func]
    fn dialogue_active(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::dialogue_active)
    }

    /// The kind of the conversation in the snapshot (`cinematic`,
    /// `computer`, `bark`); empty without one.
    #[func]
    fn dialogue_kind(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(Stepper::dialogue)
            .map_or_else(GString::new, |d| GString::from(dialogue_kind_name(d.kind)))
    }

    /// The `ComputerType` of the conversation in progress (a row of
    /// `comptypes.2da`: 0 standard, 1 Rakata); -1 without a conversation.
    /// Presentation only.
    #[func]
    fn dialogue_computer_type(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(|s| s.world.dialogue_computer_type())
            .map_or(-1, i64::from)
    }

    /// The current node number (`DialogueNodeId`, what `--reply
    /// TICK:NODE:IDX` names); -1 without a conversation.
    #[func]
    fn dialogue_node(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(Stepper::dialogue)
            .map_or(-1, |d| saturating_i64(d.node.0))
    }

    /// True when the entry's line has ended (and the conversation is not
    /// paused): a `select_reply` is accepted.
    #[func]
    fn dialogue_awaiting_reply(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::dialogue_awaiting_reply)
    }

    /// True when `skip_node` would be accepted (the core's own flag).
    #[func]
    fn dialogue_skippable(&self) -> bool {
        self.stepper
            .as_ref()
            .and_then(Stepper::dialogue)
            .is_some_and(|d| d.skippable)
    }

    /// Entity index (as `entity_tag`, `entity_yaw`, ...) of the current
    /// speaker; -1 when there is none or it is not a module entity.
    #[func]
    fn dialogue_speaker_index(&self) -> i64 {
        let Some(stepper) = self.stepper.as_ref() else {
            return -1;
        };
        let Some(speaker) = stepper.dialogue().and_then(|d| d.speaker) else {
            return -1;
        };
        (0..stepper.entity_count())
            .find(|&i| stepper.entity_id(i) == Some(speaker))
            .map_or(-1, |i| saturating_i64(i as u64))
    }

    /// The current entry's text, resolved by the core from the profile's
    /// talk table; empty when the core has no text for it (the panel then
    /// shows no line). A named talk-table reference without text is a
    /// content gap and is logged. Only the first page of a line with `##`
    /// page breaks (`stepper::subtitle_first_page`).
    #[func]
    fn dialogue_entry_text(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        let Some(view) = stepper.dialogue() else {
            return GString::new();
        };
        let resolved = stepper.dialogue_text().and_then(|t| t.entry);
        if let Some(warning) = missing_line_warning(resolved.as_deref(), view.text.strref) {
            godot_warn!("CotoroidWorld: node {}: {warning}", view.node.0);
        }
        GString::from(subtitle_first_page(&spoken_line(resolved)).as_str())
    }

    /// The pages of the current line after its first, `##` breaks kept
    /// (`stepper::subtitle_rest`): what a line without text that follows it
    /// shows while its voice plays on. Empty without a line or a break.
    #[func]
    fn dialogue_entry_rest(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        GString::from(
            subtitle_rest(&spoken_line(stepper.dialogue_text().and_then(|t| t.entry))).as_str(),
        )
    }

    /// The page of `text` to show `elapsed_ms` into `total_ms` (the voice
    /// playing, say): each page holds the screen for a share by its length
    /// (`stepper::subtitle_page`); the whole line when it has no `##` breaks.
    #[func]
    fn subtitle_page_at(&self, text: GString, elapsed_ms: i64, total_ms: i64) -> GString {
        let elapsed = u64::try_from(elapsed_ms).unwrap_or(0);
        let total = u64::try_from(total_ms).unwrap_or(0);
        GString::from(subtitle_page(&text.to_string(), elapsed, total).as_str())
    }

    /// The display name of the current speaker (`GetName`: the player's
    /// chosen name, a creature's first and last name); empty for a speaker
    /// without a name (a placeable, a terminal) or without a speaker. Never
    /// the tag.
    #[func]
    fn dialogue_speaker_name(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        stepper
            .dialogue()
            .and_then(|d| d.speaker)
            .and_then(|id| stepper.character_sheet(id))
            .and_then(|s| s.name)
            .map_or_else(GString::new, |n| GString::from(n.as_str()))
    }

    /// Number of replies offered for the current entry.
    #[func]
    fn dialogue_reply_count(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(Stepper::dialogue)
            .map_or(0, |d| saturating_i64(d.replies.len() as u64))
    }

    /// Offered reply `i` (0-based) was taken before and nothing is left to
    /// take further down its branch (ADR-0046). False for an index out of range.
    #[func]
    fn dialogue_reply_exhausted(&self, i: i64) -> bool {
        let (Some(stepper), Some(i)) = (self.stepper.as_ref(), Self::index(i)) else {
            return false;
        };
        stepper
            .dialogue()
            .and_then(|d| d.replies.get(i))
            .is_some_and(|r| r.exhausted)
    }

    /// Text of offered reply `i` (0-based): resolved text, a placeholder
    /// (`[strref N]`, `[no text]`), or `[Continue]` for an empty reply.
    /// Empty for an index out of range.
    #[func]
    fn dialogue_reply_text(&self, i: i64) -> GString {
        let (Some(stepper), Some(i)) = (self.stepper.as_ref(), Self::index(i)) else {
            return GString::new();
        };
        let Some(reply) = stepper.dialogue().and_then(|d| d.replies.get(i)) else {
            return GString::new();
        };
        if reply.text.is_empty() {
            return GString::from(CONTINUE_REPLY);
        }
        let resolved = stepper
            .dialogue_text()
            .and_then(|t| t.replies.into_iter().nth(i).flatten());
        GString::from(reply_display_text(resolved, reply.text.strref).as_str())
    }

    /// The skill a computer-style conversation asks for (`computer` or
    /// `repair`), for the header of the terminal screen; empty without a
    /// conversation. See [`terminal_skill_of`].
    #[func]
    fn dialogue_terminal_skill(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        let Some(dialogue) = stepper.dialogue() else {
            return GString::new();
        };
        let owner_kind = match dialogue.owner {
            cotoroid_protocol::ScriptObject::Entity(id) => {
                stepper.index_of(id).and_then(|i| stepper.entity_kind(i))
            }
            _ => None,
        };
        GString::from(terminal_skill_of(owner_kind))
    }

    /// Queues a `SelectReply` by the leader for the current node with the
    /// 0-based offered-reply index `reply`. Returns the command's id, or -1
    /// (and queues nothing) without a conversation, a leader or a valid
    /// index. The core validates it (phase, node, index) and answers with a
    /// command result.
    #[func]
    fn select_reply(&mut self, reply: i64) -> i64 {
        let (Some(stepper), Ok(reply)) = (self.stepper.as_mut(), u32::try_from(reply)) else {
            return -1;
        };
        stepper
            .select_reply(reply)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// The host option "allow skipping every cutscene" (ADR-0018 amendment 5):
    /// when on, `skip_node` is accepted for a conversation the content did not
    /// mark skippable. Off by default; the frontend sets it from its settings
    /// file and it is applied again to every world a load installs.
    #[func]
    fn set_skip_every_cutscene(&mut self, on: bool) {
        self.skip_policy = if on {
            cotoroid_core::SkipPolicy::All
        } else {
            cotoroid_core::SkipPolicy::Content
        };
        self.apply_skip_policy();
    }

    /// The host option "stand in for the minigames" (ADR-0041): when on, a
    /// minigame module (the swoop race, the turret game) is ended at once
    /// with a win through the content's own scripts, as the game has no
    /// minigames yet. Off, a minigame module is entered and stays. Set from
    /// the frontend's settings; applied again to every world a load installs.
    #[func]
    fn set_minigame_stand_in(&mut self, on: bool) {
        self.minigame_stand_in = crate::stepper::minigame_mode_for(on);
        self.apply_minigame_stand_in();
    }

    /// Whether the host option "stand in for the minigames" is on.
    #[func]
    fn minigame_stand_in(&self) -> bool {
        self.minigame_stand_in == cotoroid_core::minigame::MinigameStandIn::Win
    }

    /// Whether the host option "allow skipping every cutscene" is on.
    #[func]
    fn skip_every_cutscene(&self) -> bool {
        self.skip_policy == cotoroid_core::SkipPolicy::All
    }

    /// True when a `skip_node` would be accepted now: a line is being spoken,
    /// the conversation is not paused, and the content marks it skippable or
    /// the host option allows every one. Only a conversation that takes over
    /// the play context counts (a bark is not skipped).
    #[func]
    fn dialogue_can_skip(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::dialogue_can_skip)
    }

    /// Queues a `SkipNode` by the leader for the current node. Returns the
    /// command's id, or -1 without a conversation.
    #[func]
    fn skip_node(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .and_then(|s| s.skip_node().ok())
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Queues an `AbortConversation` by the leader. Returns the command's id,
    /// or -1 without a conversation.
    #[func]
    fn abort_conversation(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .and_then(|s| s.abort_conversation().ok())
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Schedules a `SelectReply` of the leader for node number `node` with
    /// offered-reply index `reply` at core tick `tick` (verification
    /// scripts; same meaning as `cotoroid-cli module run --reply
    /// TICK:NODE:IDX`). Ids continue after the moves and steers scheduled
    /// before it. Returns the command's id, or -1.
    #[func]
    fn schedule_reply(&mut self, tick: i64, node: i64, reply: i64) -> i64 {
        let (Some(stepper), Ok(tick), Ok(node), Ok(reply)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            u64::try_from(node),
            u32::try_from(reply),
        ) else {
            return -1;
        };
        stepper
            .schedule_reply(tick, node, reply)
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// True while content owns the camera (a conversation's camera
    /// directives are in force): the frontend yields its own camera input.
    #[func]
    fn camera_is_content(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.control().camera == CameraOwner::Content)
    }

    /// True while the world input context is suspended (the core's play
    /// context is a conversation): no steering, no clicks.
    #[func]
    fn input_suspended(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| world_input_suspended(s.control()))
    }

    /// Number of entity indices (the module's entity descriptors; destroyed
    /// entities keep theirs, see `entity_alive`).
    #[func]
    fn entity_count(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.entity_count() as u64))
    }

    /// Entity position in Godot metres, interpolated between the last two
    /// snapshots for the current render time. `Vector3.ZERO` for unknown
    /// entities.
    #[func]
    fn interpolated_position(&self, entity_index: i64) -> Vector3 {
        let alpha = self.alpha();
        Self::index(entity_index)
            .and_then(|i| self.stepper.as_ref()?.interpolated_position_m(i, alpha))
            .map_or(Vector3::ZERO, to_vector3)
    }

    /// Entity position in core millimetres from the latest snapshot, as
    /// `Vector3i`-like integers packed in a `PackedInt64Array` `[x, y, z]`.
    #[func]
    fn position_mm(&self, entity_index: i64) -> PackedInt64Array {
        let mut out = PackedInt64Array::new();
        if let Some(e) =
            Self::index(entity_index).and_then(|i| self.stepper.as_ref()?.entity_view(i))
        {
            out.push(e.position.x_mm);
            out.push(e.position.y_mm);
            out.push(e.position.z_mm);
        }
        out
    }

    /// The core tick of the latest snapshot.
    #[func]
    fn tick(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.tick().0))
    }

    /// Determinism hash (lowercase hex SHA-256) over every event since tick 0
    /// and the latest snapshot; identical to `cotoroid-cli simulate` (or
    /// `module run`) for the same seed, script and tick count. Empty unless
    /// `scripted` or `record` is true.
    #[func]
    fn determinism_hash(&self) -> GString {
        match self.stepper.as_ref().map(Stepper::determinism_hash) {
            Some(Ok(Some(hash))) => GString::from(hash.as_str()),
            Some(Err(err)) => {
                godot_error!("CotoroidWorld: hashing failed: {err}");
                GString::new()
            }
            _ => GString::new(),
        }
    }

    /// Counter of the latest animation cue of entity `i` (0 when no script
    /// has started an animation on it). A new value means: play it now.
    #[func]
    fn entity_animation_serial(&self, i: i64) -> i64 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.animation_cue(i))
            .map_or(0, |c| saturating_i64(c.serial))
    }

    /// Animation name of the latest cue of entity `i` (empty if none).
    #[func]
    fn entity_animation_name(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.animation_cue(i))
            .map_or_else(GString::new, |c| GString::from(c.animation.as_str()))
    }

    /// Whether the latest cue of entity `i` loops.
    #[func]
    fn entity_animation_looping(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.animation_cue(i))
            .is_some_and(|c| c.looping)
    }

    /// Playback speed of the latest cue of entity `i` (1.0 is normal).
    #[func]
    fn entity_animation_speed(&self, i: i64) -> f32 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.animation_cue(i))
            .map_or(1.0, |c| (f64::from(c.speed_milli) / 1000.0) as f32)
    }

    /// How many core ticks the latest cue of entity `i` plays; -1 until the
    /// next animation.
    #[func]
    fn entity_animation_ticks(&self, i: i64) -> i64 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.animation_cue(i))
            .map_or(-1, |c| c.ticks.map_or(-1, saturating_i64))
    }

    fn animation_state(&self, i: i64) -> Option<EntityAnimationState> {
        let idx = Self::index(i)?;
        let stepper = self.stepper.as_ref()?;
        let alpha = self.alpha();
        stepper.entity_animation_state_at(idx, alpha)
    }

    /// Candidate animation clip names for entity `i` in preference order.
    #[func]
    fn entity_anim_candidates(&self, i: i64) -> PackedStringArray {
        let mut arr = PackedStringArray::new();
        if let Some(state) = self.animation_state(i) {
            for c in state.body_candidates {
                arr.push(&GString::from(c.as_str()));
            }
        }
        arr
    }

    /// Candidate animation clip names for entity `i`'s head in preference order.
    #[func]
    fn entity_head_anim_candidates(&self, i: i64) -> PackedStringArray {
        let mut arr = PackedStringArray::new();
        if let Some(state) = self.animation_state(i) {
            for c in state.head_candidates {
                arr.push(&GString::from(c.as_str()));
            }
        }
        arr
    }

    /// While a cue plays on entity `i`: the body candidates of its resting
    /// state, for a model with none of the cue's clips. Empty at rest.
    #[func]
    fn entity_rest_anim_candidates(&self, i: i64) -> PackedStringArray {
        let mut arr = PackedStringArray::new();
        if let Some(state) = self.animation_state(i) {
            for c in state.rest_body_candidates {
                arr.push(&GString::from(c.as_str()));
            }
        }
        arr
    }

    /// The head candidates of that resting state. Empty at rest.
    #[func]
    fn entity_rest_head_anim_candidates(&self, i: i64) -> PackedStringArray {
        let mut arr = PackedStringArray::new();
        if let Some(state) = self.animation_state(i) {
            for c in state.rest_head_candidates {
                arr.push(&GString::from(c.as_str()));
            }
        }
        arr
    }

    /// Entity `i`'s whole animation state in one call:
    /// `[serial, looping, speed, elapsed, held, locomotion, phase_offset, clips_key]`
    /// (`EntityAnimationState::frame_numbers`); empty for an unknown index. The
    /// candidate lists are fetched with the calls below only when `clips_key` changed.
    #[func]
    fn entity_anim_frame(&self, i: i64) -> PackedFloat64Array {
        self.animation_state(i)
            .map_or_else(PackedFloat64Array::new, |s| {
                PackedFloat64Array::from(&s.frame_numbers()[..])
            })
    }

    /// Whether the presentation animation for entity `i` loops.
    #[func]
    fn entity_anim_looping(&self, i: i64) -> bool {
        self.animation_state(i).is_some_and(|s| s.looping)
    }

    /// Playback speed multiplier for entity `i`'s animation.
    #[func]
    fn entity_anim_speed(&self, i: i64) -> f32 {
        self.animation_state(i).map_or(1.0, |s| s.speed)
    }

    /// Serial of the active transition cue on entity `i` (0 when in resting state).
    #[func]
    fn entity_anim_serial(&self, i: i64) -> i64 {
        self.animation_state(i)
            .map_or(0, |s| saturating_i64(s.serial))
    }

    /// Authoritative playback elapsed seconds for entity `i`'s active animation cue.
    #[func]
    fn entity_anim_elapsed(&self, i: i64) -> f32 {
        self.animation_state(i).map_or(0.0, |s| s.elapsed_seconds)
    }

    /// Whether entity `i`'s animation playback clock is held (frozen).
    #[func]
    fn entity_anim_is_held(&self, i: i64) -> bool {
        self.animation_state(i).is_some_and(|s| s.is_held)
    }

    /// Whether entity `i`'s body clip is a walk or run loop (it plays at the
    /// stride rate of `entity_anim_speed`, and a walk/run switch carries the
    /// phase across).
    #[func]
    fn entity_anim_locomotion(&self, i: i64) -> bool {
        self.animation_state(i).is_some_and(|s| s.locomotion)
    }

    /// Where in its loop entity `i`'s resting clip starts, as a fraction of
    /// the clip's length in `[0, 1)`; 0 for everything but a creature's
    /// resting loop.
    #[func]
    fn entity_anim_phase_offset(&self, i: i64) -> f32 {
        self.animation_state(i).map_or(0.0, |s| s.phase_offset)
    }

    /// Whether the held weapons of entity `i` are hidden: it takes part in the
    /// conversation in progress and the conversation's file sets its held-item
    /// option (`UnequipItems`).
    #[func]
    fn entity_weapons_hidden(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_weapons_hidden(i)))
            .unwrap_or(false)
    }

    /// Whether the held items are hidden while a body plays `clip`
    /// (`animations.2da` `hideequippeditems`, ADR-0033 amendment 5).
    #[func]
    fn clip_hides_held_items(&self, clip: GString) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.clip_hides_held_items(&clip.to_string()))
    }

    /// (ADR-0031) Equipped right-hand weapon model resref for entity `i`, if any.
    #[func]
    pub fn entity_right_weapon_model(&self, i: i64) -> GString {
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_right_weapon_model(Self::index(i)?))
            .map(GString::from)
            .unwrap_or_default()
    }

    /// (ADR-0031) Equipped left-hand weapon model resref for entity `i`, if any.
    #[func]
    pub fn entity_left_weapon_model(&self, i: i64) -> GString {
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_left_weapon_model(Self::index(i)?))
            .map(GString::from)
            .unwrap_or_default()
    }

    /// (ADR-0031) Combat animation wield code (0..=9) for entity `i`.
    #[func]
    pub fn entity_combat_wield(&self, i: i64) -> i64 {
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_view(Self::index(i)?))
            .map(|v| i64::from(v.combat_wield))
            .unwrap_or(0)
    }

    /// Whether door or placeable `i` is open in the latest snapshot (false for
    /// a closed one, other kinds and a destroyed entity). The camera collision
    /// lets the orbit camera through an open door.
    #[func]
    pub fn entity_open(&self, i: i64) -> bool {
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_open(Self::index(i)?))
            .unwrap_or(false)
    }

    /// (v15, ADR-0033) Whether entity `i` is currently staged in an animated conversation.
    #[func]
    pub fn entity_is_staged(&self, i: i64) -> bool {
        let Ok(index) = usize::try_from(i) else {
            return false;
        };
        self.stepper
            .as_ref()
            .is_some_and(|s| s.entity_is_staged(index))
    }

    /// (v15, ADR-0033) Staged clip name for entity `i`, if any.
    #[func]
    pub fn entity_staged_clip(&self, i: i64) -> GString {
        let Ok(index) = usize::try_from(i) else {
            return GString::new();
        };
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_staged_view(index))
            .and_then(|v| v.clip.as_ref())
            .map_or_else(GString::new, |c| GString::from(c.as_str()))
    }

    /// (v15, ADR-0033) Staged playback elapsed seconds for entity `i`.
    #[func]
    pub fn entity_staged_elapsed_seconds(&self, i: i64) -> f32 {
        let Ok(index) = usize::try_from(i) else {
            return 0.0;
        };
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_staged_view(index))
            .map_or(0.0, |v| {
                v.elapsed_playback_ticks as f32 / cotoroid_core::world::TICK_RATE_HZ as f32
            })
    }

    /// (v15, ADR-0033) Whether entity `i`'s active staged clip loops.
    #[func]
    pub fn entity_staged_looping(&self, i: i64) -> bool {
        let Ok(index) = usize::try_from(i) else {
            return false;
        };
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_staged_view(index))
            .is_some_and(|v| v.looping)
    }

    /// (v15, ADR-0033) Stunt model resref bound to entity `i`.
    #[func]
    pub fn entity_staged_stunt_model(&self, i: i64) -> GString {
        let Ok(index) = usize::try_from(i) else {
            return GString::new();
        };
        self.stepper
            .as_ref()
            .and_then(|s| s.entity_staged_view(index))
            .map_or_else(GString::new, |v| GString::from(v.stunt_model.as_str()))
    }

    /// (v15, ADR-0033) Absolute path of the converted stunt variant GLB of `(body, stunt_source)`
    /// (empty when the cache does not hold it and it cannot be converted).
    ///
    /// A variant the cache lacks (a cache built with `assets build --all`,
    /// or a module never built with `--module`) is converted on first use
    /// into the cache (ADR-0033 amendment 1), once per pair and session: a
    /// failure is remembered and not retried.
    #[func]
    pub fn stunt_model_path(&mut self, body: GString, stunt: GString) -> GString {
        let body = body.to_string().to_ascii_lowercase();
        let stunt = stunt.to_string().to_ascii_lowercase();
        let key = format!("stunt:{body}:{stunt}");
        if let Some(path) = self.models.get(&key) {
            return if path.is_file() {
                GString::from(path.to_string_lossy().as_ref())
            } else {
                GString::new()
            };
        }
        // `per_pair`: whether the outcome is worth a line of its own. A cache that
        // takes no conversions (built by another converter version) is reported
        // once, not for every pair: a console line costs about a millisecond.
        let (converted, per_pair) = match (self.audio_resources.as_ref(), self.cache_dir.as_ref()) {
            (Some(resources), Some(dir)) if !body.is_empty() && !stunt.is_empty() => {
                stunt_prefetch_api::with_stunt_variants(dir, |opened, fresh| match opened {
                    Ok(Some(variants)) => (
                        variants
                            .path(&resources.manager, &body, &stunt)
                            .unwrap_or_else(|e| {
                                godot_warn!("CotoroidWorld: stunt variant {body} + {stunt}: {e}");
                                None
                            }),
                        true,
                    ),
                    Ok(None) => {
                        if fresh {
                            godot_print!(
                                "CotoroidWorld: the asset cache takes no stunt variant \
                                 conversions (no stamp, or another converter version): no \
                                 stunt variants until it is rebuilt"
                            );
                        }
                        (None, false)
                    }
                    Err(e) => {
                        if fresh {
                            godot_warn!("CotoroidWorld: stunt variants: {e}");
                        }
                        (None, false)
                    }
                })
            }
            _ => (None, true),
        };
        match &converted {
            Some(_) => {
                godot_print!("CotoroidWorld: stunt variant {body} + {stunt} converted on first use")
            }
            None if per_pair => godot_print!("CotoroidWorld: no stunt variant {body} + {stunt}"),
            None => {}
        }
        // Remembered either way (an empty path for none), so a missing
        // variant is not converted again every frame.
        let path = converted.unwrap_or_default();
        let out = if path.is_file() {
            GString::from(path.to_string_lossy().as_ref())
        } else {
            GString::new()
        };
        self.models.insert(key, path);
        out
    }
}

fn saturating_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// The head model resref of descriptor `i`, if the core gave it one.
impl CotoroidWorld {
    /// The head model of entity `i`: its descriptor's, else the one its body
    /// needs in other armour ([`crate::dark_looks::DarkLooks::linked_head`]).
    fn head_model(&self, i: i64) -> Option<&str> {
        descriptor_head(self.descriptor(i)).or_else(|| {
            let row = self.stepper.as_ref()?.sheet_appearance(Self::index(i)?)?;
            self.audio_resources.as_ref()?.dark_looks().linked_head(row)
        })
    }
}

fn descriptor_head(descriptor: Option<&EntityDescriptor>) -> Option<&str> {
    descriptor?.head.as_deref()
}

#[cfg(test)]
mod tests {
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    use super::*;

    #[test]
    fn the_head_is_the_descriptors_head() {
        let manager = synthetic::manager().unwrap();
        let loaded = load_module(&manager, SYNTHETIC_MODULE, 1).unwrap();
        let mut view = loaded.world.module_view().unwrap().clone();
        let creature = view
            .entities
            .iter()
            .position(|e| e.kind == EntityKind::Creature)
            .unwrap();
        // The synthetic creature has a full model: no head.
        assert_eq!(descriptor_head(view.entities.get(creature)), None);
        view.entities[creature].head = Some("syn_head".into());
        assert_eq!(
            descriptor_head(view.entities.get(creature)),
            Some("syn_head")
        );
        // No descriptor (out of range, or no module) has no head.
        assert_eq!(descriptor_head(view.entities.get(999)), None);
        assert_eq!(descriptor_head(None), None);
    }
}
