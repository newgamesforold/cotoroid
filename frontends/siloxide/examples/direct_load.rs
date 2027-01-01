// SPDX-License-Identifier: GPL-3.0-or-later
//! Times how long one module takes to load: with its models and textures from the game's own files, as the game does it, or from
//! an asset cache (`--asset-cache`). `tooling/direct-load-bench.py` runs it for several modules and graphics cards and compares them.
//!
//! ```sh
//! cargo run --release --example direct_load -- --config lab/paths.toml --profile k1-patched --module danm13 \
//!     --card radeon --shaders lab/runs/radeon.bin --out lab/runs/a.json
//! ```
//!
//! With `--prepare`, it does instead what the setup and the page for mods do, and says how long that took.
//!
//! Not in the times: shaders, if `--shaders` names a file that an earlier run has filled. The result comes from the game's
//! content, so it has to be outside the repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Parser;
use cotoroid_assets::convert::Progress;
use cotoroid_frontend::{game_files, session};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, PlayConfig};
use cotoroid_siloxide::{config, start};
use serde_json::{Value, json};
use siloxide::app::LogEar;
use siloxide::gpu::GpuOptions;
use siloxide::prelude::*;
use siloxide::testing::Robot;

const RATE: u32 = 48_000;
/// Nothing takes longer than this to load.
const LONGEST_LOAD: Duration = Duration::from_secs(240);

/// Time how long a module takes to load.
#[derive(Debug, Parser)]
struct Arguments {
    #[command(flatten)]
    game: Options,
    /// Encode the large textures of the profile, and load nothing.
    #[arg(long)]
    prepare: bool,
    /// A part of the name of the graphics card.
    #[arg(long)]
    card: Option<String>,
    /// The JSON file for the result.
    #[arg(long)]
    out: PathBuf,
    /// Keep prepared shaders in this file.
    #[arg(long)]
    shaders: Option<PathBuf>,
    /// Keep a picture of the area.
    #[arg(long)]
    shot: Option<PathBuf>,
}

fn main() -> Result<(), BoxError> {
    let arguments = Arguments::parse();
    let ear = LogEar::new();
    let mut report = json!({
        "module": arguments.game.module,
        "profile": arguments.game.profile,
    });
    let result = if arguments.prepare {
        prepare(&arguments.game, &mut report)
    } else {
        measure(&arguments, &mut report)
    };
    let mut logged: BTreeMap<String, usize> = BTreeMap::new();
    for line in ear.take() {
        *logged.entry(line.to_string()).or_default() += 1;
    }
    report["logged"] = json!(logged);
    report["error"] = json!(result.as_ref().err().map(ToString::to_string));
    std::fs::write(&arguments.out, serde_json::to_vec_pretty(&report)?)?;
    result
}

fn prepare(options: &Options, report: &mut Value) -> Result<(), BoxError> {
    options.choose_files();
    let config = options.config.as_deref();
    let config = session::resolve_config(config, Path::new("."), &options.profile)?;
    let clock = Instant::now();
    let (note, encoder) = game_files::prepare(&config, config.content_profile, &Progress::new())?;
    report["prepare_s"] = json!(clock.elapsed().as_secs_f64());
    report["note"] = json!(note);
    report["encoder"] = json!(encoder);
    Ok(())
}

fn measure(arguments: &Arguments, report: &mut Value) -> Result<(), BoxError> {
    let clock = Instant::now();
    let session = arguments.game.open()?;
    report["session_s"] = json!(clock.elapsed().as_secs_f64());
    let play = Play::new(
        session,
        PlayConfig {
            seed: arguments.game.seed,
            tick_limit: Some(0),
            hold_clock: false,
            record: false,
        },
    );
    let clock = Instant::now();
    let (audio, sound) = Audio::offline(RATE);
    // As players hear it.
    audio.set_limiter(Some(siloxide::audio::HardLimiterSettings::default()));
    let config = Config {
        pipeline_cache: arguments.shaders.clone(),
        gpu: GpuOptions {
            adapter: arguments.card.clone(),
            ..GpuOptions::default()
        },
        ..config()
    };
    let game = Headless::new(config, |context| {
        Game::new(context, audio, |tree, fonts| start(tree, fonts, play))
    })?;
    report["start_s"] = json!(clock.elapsed().as_secs_f64());
    let mut robot = Robot::with_sound(game, sound)?;
    robot.patience = LONGEST_LOAD;
    robot.wait_until("the models", |robot| {
        let view = robot.tree().resource::<View>();
        view.is_some_and(|view| view.ready || view.waiting == 0)
    })?;
    report["models_s"] = json!(clock.elapsed().as_secs_f64());
    robot.wait_until("the area", |robot| {
        let view = robot.tree().resource::<View>();
        view.is_some_and(|view| view.ready)
    })?;
    report["area_s"] = json!(clock.elapsed().as_secs_f64());
    report["card"] = json!(robot.game().gpu().adapter().name);
    if let Some(shot) = &arguments.shot {
        robot.save_picture(shot)?;
    }
    Ok(())
}
