// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be said on the command line. The names are those of the Godot frontend.

use std::path::{Path, PathBuf};

use clap::Parser;
use cotoroid_core::PlayerSpec;
use cotoroid_frontend::session::{
    self, ModuleSession, SessionError, player_spec_from_options, with_force_and_skills,
};

/// The module that a new game begins in.
pub const FIRST_MODULE: &str = "end_m01aa";

/// Cotoroid on the Siloxide engine.
#[derive(Debug, Clone, Default, Parser)]
#[command(name = "cotoroid", version)]
pub struct Options {
    /// Which game's profile to play, as the configuration file names it.
    #[arg(long, default_value = "k1-vanilla")]
    pub profile: String,
    /// The module to enter. Without one, a new game begins.
    #[arg(long, default_value = "")]
    pub module: String,
    /// Play a module from a folder of loose files instead of an installed game.
    #[arg(long, requires = "cache")]
    pub content: Option<PathBuf>,
    /// The folder with the converted models of `--content`.
    #[arg(long)]
    pub cache: Option<PathBuf>,
    /// The configuration file, if it is not where it is usually found.
    #[arg(long)]
    pub config: Option<PathBuf>,
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// Draw one picture into this PNG file, without a window, and end.
    #[arg(long)]
    pub picture: Option<PathBuf>,
    /// How long the game runs before that picture, in seconds.
    #[arg(long, default_value_t = 2.0)]
    pub after: f32,
    /// Be silent.
    #[arg(long)]
    pub mute: bool,
    /// Stop the world at this tick.
    #[arg(long)]
    pub ticks: Option<u64>,
    /// Let the world go on while a screen is open.
    #[arg(long)]
    pub no_hold_clock: bool,
    /// One of up to three, as `class` or `class:levels`.
    #[arg(long = "pc-class")]
    pub pc_class: Vec<String>,
    #[arg(long, default_value = "")]
    pub pc_gender: String,
    #[arg(long, default_value = "")]
    pub pc_appearance: String,
    #[arg(long, default_value = "")]
    pub pc_abilities: String,
    #[arg(long = "pc-power")]
    pub pc_power: Vec<String>,
    #[arg(long, default_value = "")]
    pub pc_force_points: String,
    #[arg(long = "pc-skill")]
    pub pc_skill: Vec<String>,
}

impl Options {
    /// The character that the options describe.
    pub fn player(&self) -> Result<PlayerSpec, SessionError> {
        let spec = player_spec_from_options(
            &self.pc_class,
            &self.pc_gender,
            &self.pc_appearance,
            &self.pc_abilities,
        )?;
        with_force_and_skills(spec, &self.pc_power, &self.pc_force_points, &self.pc_skill)
    }

    /// The module to begin in.
    #[must_use]
    pub fn first_module(&self) -> &str {
        if self.module.is_empty() {
            FIRST_MODULE
        } else {
            &self.module
        }
    }

    /// Read a module. This is slow, so it belongs on a thread of its own.
    pub fn open(&self) -> Result<ModuleSession, SessionError> {
        let player = self.player()?;
        let module = self.first_module();
        match (&self.content, &self.cache) {
            (Some(content), Some(cache)) => {
                session::open_dir_module(content, cache, module, self.seed, &player)
            }
            _ => session::open_profile_module(
                self.config.as_deref(),
                Path::new("."),
                &self.profile,
                module,
                self.seed,
                &player,
                &[],
            ),
        }
    }
}
