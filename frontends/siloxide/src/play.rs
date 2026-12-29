// SPDX-License-Identifier: GPL-3.0-or-later
//! The game that is being played: the simulation core and what goes with it.
//!
//! [`Play`] is a resource of the tree. The area scene moves it on once a frame; screens read it and hand it the
//! player's commands. Nothing here decides what happens in the game: that is the core's.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use cotoroid_assets::audio::AudioCache;
use cotoroid_core::DeferredContent;
use cotoroid_core::world_save::SaveInfo;
use cotoroid_frontend::audio_runtime::{AudioRuntime, ScheduledAudio};
use cotoroid_frontend::input::ClassicController;
use cotoroid_frontend::kept_loader::{KeptJob, KeptLoader};
use cotoroid_frontend::play_clock::PlayClock;
use cotoroid_frontend::session::{AudioResources, ModuleSession};
use cotoroid_frontend::session_save::SaveOrigin;
use cotoroid_frontend::stepper::{StepBatch, Stepper, StepperConfig};
use cotoroid_protocol::{CoreEvent, EntityId, ModuleView};
use glam::Vec3;

/// What decides whose portrait someone has: their template, their looks, and whether they are the player.
type Face = (Option<String>, i32, bool);

/// A game in progress.
pub struct Play {
    pub stepper: Stepper,
    /// Counts the games that were begun or loaded since the program started, so that one can tell them apart.
    pub game: u64,
    pub config: PlayConfig,
    /// The configuration file, if it is not where it is usually found.
    pub config_file: Option<PathBuf>,
    /// What a save says about the content, and which saves this game goes on from.
    pub save_info: SaveInfo,
    pub save_origin: SaveOrigin,
    /// The keys that steer, and what was last sent for them.
    pub controller: ClassicController,
    pub play_clock: PlayClock,
    /// Where the asset cache is, and its models by name.
    pub cache_dir: PathBuf,
    pub models: BTreeMap<String, PathBuf>,
    pub audio: AudioResources,
    pub audio_cache: AudioCache,
    /// Something the player should be told about the installed content, or nothing.
    pub content_note: String,
    /// What went wrong while the game went on, if anything did.
    pub failure: Option<String>,
    /// What happened in the last frame.
    pub events: Vec<CoreEvent>,
    /// The sounds of placed sound objects that began in the last frame.
    pub sounds: Vec<ScheduledAudio>,
    audio_runtime: AudioRuntime,
    /// The portraits that were looked up, because that takes reading a file.
    portraits: RefCell<BTreeMap<Face, Option<String>>>,
    /// The modules visited earlier, which are still being read in.
    kept: Option<KeptJob>,
    /// Everything that has happened, for a tool that plays the game and takes it away again. Usually nothing is kept.
    pub heard: Option<Vec<CoreEvent>>,
    /// Why they could not be read. Nothing can be saved then.
    kept_failure: Option<String>,
    /// The save that they are from.
    kept_file: String,
}

impl std::fmt::Debug for Play {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Play")
            .field("tick", &self.stepper.tick())
            .finish_non_exhaustive()
    }
}

/// How a session is played.
#[derive(Debug, Clone, Copy)]
pub struct PlayConfig {
    pub seed: u64,
    pub tick_limit: Option<u64>,
    /// Whether the world stands still while a screen is open.
    pub hold_clock: bool,
    /// Keep every event, so that [`Stepper::determinism_hash`] can be asked for.
    pub record: bool,
}

impl Play {
    /// Begin to play what was loaded.
    #[must_use]
    pub fn new(session: ModuleSession, config: PlayConfig) -> Self {
        let mut stepper = Stepper::with_world(
            session.world,
            StepperConfig {
                tick_limit: config.tick_limit,
                record: config.record,
                ..StepperConfig::new(config.seed)
            },
        );
        let kept_file = session
            .kept
            .as_ref()
            .map(|kept| kept.file.clone())
            .unwrap_or_default();
        let kept = session.kept.map(|kept| {
            let job = KeptLoader::start(kept.deferred, kept.manager, kept.profile, kept.talk);
            let content = Arc::clone(job.loader()) as Arc<dyn DeferredContent>;
            stepper.world.set_deferred_content(Some(content));
            job
        });
        stepper.set_gait_speeds(session.gait_speeds);
        stepper.set_held_item_clips(session.held_item_clips);
        stepper.set_combat_fx(session.combat_fx);
        stepper.set_credits(session.credits);
        stepper.set_hold_clock_for_screens(config.hold_clock);
        // The world waits while a film is shown (`story::film`).
        stepper.set_movie_hold(true);
        let play_clock = PlayClock::starting_now(session.origin.play_seconds);
        let mut play = Self {
            game: 0,
            config,
            config_file: None,
            save_info: session.save_info,
            save_origin: session.origin,
            controller: ClassicController::new(),
            play_clock,
            cache_dir: session.cache_dir,
            models: session.models,
            audio: session.audio,
            audio_cache: session.audio_cache,
            content_note: session.content_note,
            failure: None,
            events: Vec::new(),
            sounds: Vec::new(),
            audio_runtime: AudioRuntime::default(),
            portraits: RefCell::default(),
            kept,
            heard: None,
            kept_failure: None,
            kept_file,
            stepper,
        };
        play.enter_module();
        play
    }

    /// Go on with another game, such as one that was saved.
    pub fn replace(&mut self, session: ModuleSession) {
        let mut next = Self::new(session, self.config);
        next.game = self.game + 1;
        next.config_file = self.config_file.take();
        next.heard = self.heard.take();
        next.stepper
            .continue_item_serial(self.stepper.item_serial());
        *self = next;
    }

    /// A save needs what is still being read of the modules visited earlier.
    pub fn wait_for_kept(&mut self) -> Result<(), String> {
        if let Some(job) = &self.kept {
            // What went wrong is kept by `finish_kept`.
            _ = job.loader().wait();
        }
        self.finish_kept();
        self.kept_failure.clone().map_or(Ok(()), Err)
    }

    /// The save whose earlier modules could not be read, and why. This game cannot go on for long.
    #[must_use]
    pub fn kept_failure(&self) -> Option<(&str, &str)> {
        Some((&self.kept_file, self.kept_failure.as_deref()?))
    }

    /// Start the sound objects of the module that the world is in now.
    pub fn enter_module(&mut self) {
        let Some(module) = self.stepper.module_view() else {
            return;
        };
        let (tick, live) = (self.stepper.tick().0, live(&self.stepper));
        self.audio_runtime
            .reset_with_live_entities(module, tick, Some(&live));
        for sound in &self.stepper.snapshot().presentation.sounds {
            self.audio_runtime.set_active(sound.entity, sound.playing);
        }
    }

    /// Move the world on by some seconds of real time.
    pub fn advance(&mut self, seconds: f64) -> StepBatch {
        self.finish_kept();
        let mut batch = self.stepper.advance(seconds);
        if batch.dropped_ticks > 0 {
            log::warn!(
                "the frame took too long: {} ticks were dropped",
                batch.dropped_ticks
            );
        }
        self.events = std::mem::take(&mut batch.events);
        if let Some(heard) = &mut self.heard {
            heard.extend_from_slice(&self.events);
        }
        self.sounds.clear();
        if batch.ticks > 0
            && let Some(module) = self.stepper.module_view()
        {
            for sound in &self.stepper.snapshot().presentation.sounds {
                self.audio_runtime.set_active(sound.entity, sound.playing);
            }
            let (tick, live) = (self.stepper.tick().0, live(&self.stepper));
            self.sounds = self
                .audio_runtime
                .advance_with_live_entities(module, tick, Some(&live));
        }
        batch
    }

    /// What a sound object plays first when it begins.
    pub fn start_sound(&mut self, entity: EntityId) -> Option<ScheduledAudio> {
        self.audio_runtime.start(entity, self.stepper.tick().0)
    }

    /// Whether a sound object goes on playing.
    pub fn set_sound_active(&mut self, entity: EntityId, active: bool) {
        self.audio_runtime.set_active(entity, active);
    }

    /// A sound object plays something that lasts some ticks. When the next one is due depends on that.
    pub fn sound_started(&mut self, entity: EntityId, ticks: u64, resource: usize) {
        self.audio_runtime
            .playback_started(entity, self.stepper.tick().0, ticks, resource);
    }

    /// What a sound object was to play at a tick cannot be played.
    pub fn sound_failed(&mut self, entity: EntityId, tick: u64, resource: usize) {
        self.audio_runtime.playback_failed(entity, tick, resource);
    }

    fn finish_kept(&mut self) {
        let Some(loader) = self.kept.as_ref().map(|job| Arc::clone(job.loader())) else {
            return;
        };
        let Some(result) = loader.try_result() else {
            return;
        };
        self.kept = None;
        match result {
            Ok(built) => {
                self.stepper
                    .world
                    .install_deferred_kept(loader.originals(), built);
                self.stepper.world.set_deferred_content(None);
            }
            Err(error) => {
                let text = format!("the modules visited earlier could not be read: {error}");
                log::error!("{text}");
                self.kept_failure = Some(text.clone());
                self.failure = Some(text);
            }
        }
    }

    /// The name of the picture of a face, as `Stepper::portrait_source` describes it.
    #[must_use]
    pub fn portrait(
        &self,
        template: Option<String>,
        looks: i32,
        is_player: bool,
    ) -> Option<String> {
        let face = (template, looks, is_player);
        if let Some(known) = self.portraits.borrow().get(&face) {
            return known.clone();
        }
        let template = face.0.as_deref();
        let own = template.and_then(|template| self.audio.template_face(template)?.portrait);
        let name = own.or_else(|| self.audio.portrait_of_appearance(looks, is_player));
        self.portraits.borrow_mut().insert(face, name.clone());
        name
    }

    #[must_use]
    pub fn module(&self) -> Option<&ModuleView> {
        self.stepper.module_view()
    }

    /// Who the camera and the keys follow: the party's leader, or the player while the leader is not in the scene.
    #[must_use]
    pub fn focus(&self) -> Option<usize> {
        self.stepper
            .leader_index()
            .or_else(|| self.stepper.player_index())
    }

    /// Where an entity is drawn now.
    #[must_use]
    pub fn position(&self, entity: usize) -> Vec3 {
        let place = self
            .stepper
            .interpolated_position_m(entity, self.stepper.alpha());
        place.map_or(Vec3::ZERO, metres)
    }

    /// Whether the player's keys and clicks go to the world, rather than to a conversation or a screen.
    #[must_use]
    pub fn takes_world_input(&self) -> bool {
        !cotoroid_frontend::input::world_input_suspended(self.stepper.control())
    }
}

/// Coordinates of the shared frontend code as a vector. Both have metres, +Y up and -Z ahead.
#[must_use]
pub fn metres(place: [f64; 3]) -> Vec3 {
    Vec3::from(place.map(|value| value as f32))
}

/// A place in core coordinates, millimetres with +Z up, as metres with +Y up.
#[must_use]
pub fn from_core(place: cotoroid_protocol::Position) -> Vec3 {
    let metres = |value: i64| value as f32 / 1000.0;
    Vec3::new(metres(place.x_mm), metres(place.z_mm), -metres(place.y_mm))
}

fn live(stepper: &Stepper) -> BTreeSet<EntityId> {
    stepper
        .snapshot()
        .entities
        .iter()
        .map(|entity| entity.id)
        .collect()
}
