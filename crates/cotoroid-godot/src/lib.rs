// SPDX-License-Identifier: GPL-3.0-or-later

//! Thin Godot 4 adapter for the authoritative Cotoroid core (ADR-0001).
//!
//! * The engine-free part, [`stepper`] and [`input`] among it, is
//!   `cotoroid-frontend`, which other frontends share (ADR-0070). It is the part
//!   worth testing, and it is tested without Godot.
//! * `CotoroidWorld` (in `world.rs`) is a `Node` that forwards Godot calls to a
//!   [`stepper::Stepper`]. It decides nothing about outcomes.
//!
//! Godot loads this crate as a cdylib through
//! `frontends/godot/cotoroid.gdextension`. The `rlib` target exists so tests
//! can link it.

mod mods_api;
mod movie_player_api;
mod setup_api;
pub mod sight_bodies;
mod update_api;
mod world;

// The engine-free half lives in a crate of its own, which every frontend shares.
pub use cotoroid_frontend::{
    area_map, audio_runtime, audio_schedule, camera, combat_fx, creation, credits, cues,
    dark_looks, dialog_camera, dialogue_music, footsteps, gait_speeds, galaxy_layout, head_track,
    held_item_clips, input, issue_report, item_text, join_on_drop, kept_loader, lighting,
    load_progress, menu, mods_ctl, movie_player, object_sounds, play_clock, presentation,
    room_reverb, room_vis, session, session_save, setup_ctl, stepper, voice_sets,
};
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
