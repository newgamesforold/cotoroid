// SPDX-License-Identifier: GPL-3.0-or-later

//! Thin Godot 4 adapter for the authoritative Cotoroid core (ADR-0001).
//!
//! * [`stepper`] is engine-free: a fixed-step accumulator, snapshot
//!   interpolation, command batching and coordinate conversion. It is the
//!   part worth testing, and it is tested without Godot.
//! * [`input`] is engine-free too: the input adapters (held keys or a stick plus
//!   the camera yaw become `Steer` requests), their binding table and the
//!   gait mapping.
//! * `CotoroidWorld` (in `world.rs`) is a `Node` that forwards Godot calls to a
//!   [`stepper::Stepper`]. It decides nothing about outcomes.
//!
//! Godot loads this crate as a cdylib through
//! `frontends/godot/cotoroid.gdextension`. The `rlib` target exists so tests
//! can link the stepper.

pub mod area_map;
mod audio_runtime;
pub mod audio_schedule;
pub mod camera;
pub mod combat_fx;
pub mod creation;
pub mod credits;
pub mod cues;
pub mod dark_looks;
pub mod dialog_camera;
pub mod dialogue_music;
pub mod footsteps;
pub mod gait_speeds;
pub mod galaxy_layout;
pub mod head_track;
pub mod held_item_clips;
pub mod input;
pub mod issue_report;
mod join_on_drop;
pub mod kept_loader;
pub mod lighting;
pub mod load_progress;
pub mod menu;
mod mods_api;
pub mod mods_ctl;
pub mod movie_player;
mod movie_player_api;
pub mod object_sounds;
pub mod play_clock;
pub mod presentation;
pub mod room_reverb;
pub mod room_vis;
pub mod session;
pub mod session_save;
mod setup_api;
pub mod setup_ctl;
pub mod sight_bodies;
pub mod stepper;
mod update_api;
pub mod voice_sets;
mod world;

pub use mods_api::CotoroidMods;
pub use movie_player_api::CotoroidMovie;
pub use setup_api::CotoroidSetup;
pub use update_api::CotoroidUpdate;
pub use world::CotoroidWorld;

// gdext requires `unsafe impl ExtensionLibrary`. The crate-level lint is `deny`
// (not `forbid`) so that this single, macro-mandated site can opt out; the
// allow lives on the module because `#[gdextension]` drops attributes placed
// on the impl itself.
#[allow(unsafe_code)]
mod extension_entry {
    use godot::prelude::*;

    struct CotoroidExtension;

    #[gdextension]
    unsafe impl ExtensionLibrary for CotoroidExtension {
        /// Before the library unloads, no thread of ours may still run: the
        /// objects that start threads join them when freed, and what lives
        /// in statics is let go of here (see `join_on_drop`).
        fn on_stage_deinit(stage: InitStage) {
            if stage == InitStage::Scene {
                crate::world::release_on_unload();
            }
        }
    }
}
