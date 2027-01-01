// SPDX-License-Identifier: GPL-3.0-or-later

//! What every Cotoroid frontend shares, with no engine in it (ADR-0070).
//!
//! * [`stepper`] is the fixed-step driver: an accumulator, snapshot
//!   interpolation, command batching and coordinate conversion.
//! * [`input`] turns held keys or a stick plus the camera yaw into `Steer`
//!   requests, and has the binding table and the gait mapping.
//! * [`session`], [`session_save`] and [`setup_ctl`] open modules, saves and the
//!   game's files.
//! * The rest prepares what a frontend shows and plays: cameras, sounds, effects,
//!   films, character creation, maps.
//!
//! `cotoroid-godot` and `frontends/siloxide` draw what this crate reports. Nothing here
//! decides an outcome: that is the core's work.

pub mod area_map;
pub mod audio_runtime;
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
pub mod game_files;
pub mod growth;
pub mod head_track;
pub mod held_item_clips;
pub mod input;
pub mod issue_report;
pub mod item_effects;
pub mod item_text;
pub mod join_on_drop;
pub mod kept_loader;
pub mod lighting;
pub mod lip_style;
pub mod load_progress;
pub mod menu;
pub mod mods_ctl;
pub mod movie_player;
pub mod object_sounds;
pub mod play_clock;
pub mod presentation;
pub mod room_reverb;
pub mod room_vis;
pub mod session;
pub mod session_save;
pub mod setup_ctl;
pub mod speech;
pub mod stepper;
pub mod stunt_pairs;
pub mod voice_sets;
