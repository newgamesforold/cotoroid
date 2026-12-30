// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be said on the command line. The names are those of the Godot frontend.

use std::path::{Path, PathBuf};

use clap::Parser;
use cotoroid_core::PlayerSpec;
use cotoroid_frontend::game_files::use_live_assets;
use cotoroid_frontend::menu::new_game_module;
use cotoroid_frontend::session::{
    self, ModuleSession, SessionError, player_spec_from_options, with_force_and_skills,
};

/// Cotoroid on the Siloxide engine.
#[derive(Debug, Clone, Default, Parser)]
#[command(name = "cotoroid", version)]
pub struct Options {
    /// Which game's profile to play, such as `k1-vanilla`. Without one, it is that of the configuration file.
    #[arg(long, default_value = "")]
    pub profile: String,
    /// The module to enter at once, without the title.
    #[arg(long, default_value = "")]
    pub module: String,
    /// Play a module from a folder of loose files instead of an installed game.
    #[arg(long, requires = "cache")]
    pub content: Option<PathBuf>,
    /// The folder with the converted models of `--content`.
    #[arg(long)]
    pub cache: Option<PathBuf>,
    /// Read the converted models and textures of an asset cache, as the Godot frontend does, instead of the game's own files.
    #[arg(long, hide = true)]
    pub asset_cache: bool,
    /// The save to go on with at once, without the title, as the page for loading names it.
    #[arg(long)]
    pub load: Option<String>,
    /// The configuration file, if it is not where it is usually found.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Keep the folders of the program under this one, in place of those of the user.
    #[arg(long)]
    pub setup_root: Option<PathBuf>,
    /// Begin with the setup, also if there is a game already.
    #[arg(long)]
    pub first_run: bool,
    /// Take the community patch as the archive that it is downloaded as, not as its installer.
    #[arg(long)]
    pub patch_archives: bool,
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// Have chance offer the same names and faces each time when a character is made.
    #[arg(long)]
    pub creation_seed: Option<u64>,
    /// Draw one picture into this PNG file, without a window, and end.
    #[arg(long)]
    pub picture: Option<PathBuf>,
    /// How long the game runs before that picture, in seconds.
    #[arg(long, default_value_t = 2.0)]
    pub after: f32,
    /// Whether the game saves by itself, whatever the settings say.
    #[arg(long)]
    pub autosave: Option<bool>,
    /// Measure how long frames take in the window, write that into this JSON file, and end (`bench.rs`).
    #[arg(long, conflicts_with = "picture")]
    pub bench_out: Option<PathBuf>,
    /// How large the measured window is, such as `1280x720`. Without it, the game covers the screen.
    #[arg(long, value_parser = crate::bench::size, requires = "bench_out")]
    pub bench_size: Option<[u32; 2]>,
    /// The graphics preset to measure, such as `High`. It stays in the settings afterwards.
    #[arg(long, requires = "bench_out")]
    pub bench_preset: Option<String>,
    /// Leave these out of the picture, to see what each costs.
    #[arg(long, value_delimiter = ',', value_parser = crate::bench::PARTS, requires = "bench_out")]
    pub bench_without: Vec<String>,
    /// How many seconds the area is shown before the measurement.
    #[arg(long, default_value_t = 4.0)]
    pub bench_warm: f32,
    /// How many seconds are measured.
    #[arg(long, default_value_t = 6.0)]
    pub bench_span: f32,
    /// How many seconds the area may take to load before there is no measurement.
    #[arg(long, default_value_t = 90.0)]
    pub bench_load_timeout: f32,
    /// List classes that a character does not have yet at a new level too, which nobody knows the original to do.
    #[arg(long)]
    pub level_up_new_classes: bool,
    /// Whether the mouse may turn the camera without a button, if the settings want it to.
    #[arg(long, hide = true)]
    pub mouse_look: Option<bool>,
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

    /// Where models and textures come from, which has to be known before a profile is opened.
    pub fn choose_files(&self) {
        use_live_assets(!self.asset_cache);
    }

    /// Whether the program goes to a game at once.
    #[must_use]
    pub fn begins_at_once(&self) -> bool {
        !self.module.is_empty() || self.content.is_some() || self.load.is_some()
    }

    /// The module to begin in: the one asked for, or else the one in which the game begins.
    #[must_use]
    pub fn first_module(&self) -> String {
        if !self.module.is_empty() {
            return self.module.clone();
        }
        let config = session::resolve_config(self.config.as_deref(), Path::new("."), &self.profile);
        new_game_module(config.ok().as_ref())
    }

    /// Read a module. This is slow, so it belongs on a thread of its own.
    pub fn open(&self) -> Result<ModuleSession, SessionError> {
        self.open_with(&self.player()?)
    }

    /// The same with another character.
    pub fn open_with(&self, player: &PlayerSpec) -> Result<ModuleSession, SessionError> {
        self.choose_files();
        let module = &self.first_module();
        match (&self.content, &self.cache) {
            (Some(content), Some(cache)) => {
                session::open_dir_module(content, cache, module, self.seed, player)
            }
            _ => session::open_profile_module(
                self.config.as_deref(),
                Path::new("."),
                &self.profile,
                module,
                self.seed,
                player,
                &[],
            ),
        }
    }
}
