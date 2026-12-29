// SPDX-License-Identifier: GPL-3.0-or-later
//! Times how long one module takes to load: with its models and textures from the asset cache, or converted in memory from the
//! game's own files. `tooling/direct-load-bench.py` runs it for several modules and graphics cards and compares them.
//!
//! ```sh
//! cargo run --release --example direct_load -- --config lab/paths.toml --profile k1-patched --module danm13 \
//!     --how direct --card radeon --shaders lab/runs/radeon.bin --out lab/runs/a.json
//! ```
//!
//! Everything else is the game as it is: the same threads read, the same code prepares what they read, and the same frames
//! bring it to the graphics card. What is converted in memory is a file of the cache all the same, a `.glb` or a `.dds`, that is
//! then read again. A program that goes without these would save that.
//!
//! Not in the times: choosing what encodes textures, which a program would do once and remember, and shaders, if `--shaders`
//! names a file that an earlier run has filled. The result comes from the game's content, so it has to be outside the repository.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use clap::{Parser, ValueEnum};
use cotoroid_assets::bc::BlockEncoder;
use cotoroid_assets::bc_gpu::select_encoder;
use cotoroid_assets::direct::{DirectConverter, KeptTextures, Origin};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::files::{self, Files};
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
/// So many of the slowest are named.
const NAMED: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum How {
    /// Read the files of the asset cache.
    Cache,
    /// Convert everything from the game's files.
    Direct,
    /// The same, but take textures that were encoded before from the folder `--kept`.
    Kept,
}

/// Time how long a module takes to load.
#[derive(Debug, Parser)]
struct Arguments {
    #[command(flatten)]
    game: Options,
    #[arg(long, value_enum)]
    how: How,
    /// A part of the name of the graphics card.
    #[arg(long)]
    card: Option<String>,
    /// The JSON file for the result.
    #[arg(long)]
    out: PathBuf,
    /// Keep prepared shaders in this file.
    #[arg(long)]
    shaders: Option<PathBuf>,
    /// The folder of textures by their content, which is only read.
    #[arg(long, required_if_eq("how", "kept"))]
    kept: Option<PathBuf>,
    /// Encode on the processor, whatever is quicker.
    #[arg(long)]
    cpu_encoder: bool,
    /// Compare what was converted with the files of the cache afterwards.
    #[arg(long)]
    check: bool,
    /// Keep a picture of the area.
    #[arg(long)]
    shot: Option<PathBuf>,
}

/// How one file came about.
#[derive(Debug, Clone)]
struct Made {
    way: &'static str,
    seconds: f64,
    bytes: Arc<Vec<u8>>,
}

type Slot = Arc<OnceLock<Result<Made, String>>>;

/// The files that were asked for. Each is made once, however many ask: whoever comes second waits.
#[derive(Debug)]
struct Kitchen {
    /// `None` reads the cache, and only counts.
    converter: Option<DirectConverter>,
    /// The name of the model that each file of the cache has.
    models: BTreeMap<PathBuf, String>,
    made: Mutex<BTreeMap<PathBuf, Slot>>,
    /// How often something was read, how many bytes that were, and how long it took on all threads together.
    reads: Mutex<(usize, usize, f64)>,
}

/// The resource behind the name of a file of the cache, in which `%xx` stands for unusual letters.
fn resref(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let mut name = Vec::new();
    let mut rest = stem.as_bytes();
    while let Some((first, others)) = rest.split_first() {
        let code = others
            .get(..2)
            .and_then(|code| std::str::from_utf8(code).ok());
        let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        match code.filter(|_| *first == b'%') {
            Some(letter) => {
                name.push(letter);
                rest = &others[2..];
            }
            None => {
                // One alone is before a name that Windows keeps for a device.
                name.extend((*first != b'%').then_some(*first));
                rest = others;
            }
        }
    }
    String::from_utf8(name).ok()
}

impl Kitchen {
    fn make(&self, converter: &DirectConverter, path: &Path) -> Result<Made, String> {
        let begin = Instant::now();
        let made = |way, bytes| Made {
            way,
            seconds: begin.elapsed().as_secs_f64(),
            bytes: Arc::new(bytes),
        };
        let is_in = |folder: &str| path.parent().is_some_and(|parent| parent.ends_with(folder));
        if is_in("textures") {
            let name = resref(path).ok_or("it has no name")?;
            let texture = converter
                .texture(&name)
                .map_err(|error| error.to_string())?;
            let texture = texture.ok_or("the game has no such texture")?;
            let way = match texture.origin {
                Origin::Copied => "texture, copied",
                Origin::Encoded => "texture, encoded",
                Origin::Kept => "texture, kept",
            };
            return Ok(made(way, texture.dds));
        }
        if let Some(name) = self.models.get(path).filter(|_| is_in("models")) {
            let model = converter.model(name).map_err(|error| error.to_string())?;
            return Ok(made("model", model.ok_or("the game has no such model")?));
        }
        // Clips of scenes. The result says how many there were: with any, the comparison is not whole.
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        Ok(made("from the cache after all", bytes))
    }

    fn get(&self, path: &Path) -> io::Result<Vec<u8>> {
        let Some(converter) = &self.converter else {
            return std::fs::read(path);
        };
        let slot = Arc::clone(lock(&self.made).entry(path.to_owned()).or_default());
        let made = slot.get_or_init(|| self.make(converter, path));
        match made {
            Ok(made) => Ok(made.bytes.to_vec()),
            Err(error) => Err(io::Error::other(error.clone())),
        }
    }

    fn report(&self) -> Value {
        let (reads, bytes, seconds) = *lock(&self.reads);
        let mut ways: BTreeMap<&str, (usize, usize, f64)> = BTreeMap::new();
        let mut slowest = Vec::new();
        let mut failed = Vec::new();
        for (path, slot) in lock(&self.made).iter() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match slot.get() {
                Some(Ok(made)) => {
                    let way = ways.entry(made.way).or_default();
                    way.0 += 1;
                    way.1 += made.bytes.len();
                    way.2 += made.seconds;
                    slowest.push((made.seconds, name.into_owned(), made.way));
                }
                Some(Err(error)) => failed.push(format!("{name}: {error}")),
                None => {}
            }
        }
        slowest.sort_by(|a, b| b.0.total_cmp(&a.0));
        slowest.truncate(NAMED);
        let ways: BTreeMap<_, _> = ways
            .into_iter()
            .map(|(way, (files, bytes, seconds))| {
                (
                    way,
                    json!({ "files": files, "bytes": bytes, "thread_s": seconds }),
                )
            })
            .collect();
        json!({
            "reads": reads,
            "read_bytes": bytes,
            "read_thread_s": seconds,
            "ways": ways,
            "slowest": slowest,
            "failed": failed,
        })
    }

    /// Whether what was made is what the cache has.
    fn check(&self) -> Value {
        let mut same: BTreeMap<&str, usize> = BTreeMap::new();
        let mut other: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (path, slot) in lock(&self.made).iter() {
            let Some(Ok(made)) = slot.get() else { continue };
            if std::fs::read(path).is_ok_and(|bytes| bytes == *made.bytes) {
                *same.entry(made.way).or_default() += 1;
            } else {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                other.entry(made.way).or_default().push(name.into_owned());
            }
        }
        json!({ "same": same, "other": other })
    }
}

/// What the program hands to the frontend, which wants to own it.
#[derive(Debug)]
struct Served(Arc<Kitchen>);

impl Files for Served {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let begin = Instant::now();
        let bytes = self.0.get(path);
        let mut reads = lock(&self.0.reads);
        reads.0 += 1;
        reads.1 += bytes.as_ref().map_or(0, Vec::len);
        reads.2 += begin.elapsed().as_secs_f64();
        bytes
    }
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn main() -> Result<(), BoxError> {
    let arguments = Arguments::parse();
    let ear = LogEar::new();
    let mut report = json!({
        "module": arguments.game.first_module(),
        "profile": arguments.game.profile,
        "how": format!("{:?}", arguments.how).to_lowercase(),
    });
    let result = measure(&arguments, &mut report);
    let mut logged: BTreeMap<String, usize> = BTreeMap::new();
    for line in ear.take() {
        *logged.entry(line.to_string()).or_default() += 1;
    }
    report["logged"] = json!(logged);
    report["error"] = json!(result.as_ref().err().map(ToString::to_string));
    std::fs::write(&arguments.out, serde_json::to_vec_pretty(&report)?)?;
    result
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

    let converter = if arguments.how == How::Cache {
        None
    } else {
        let encoder = if arguments.cpu_encoder {
            report["encoder"] = json!("BC7 on the CPU, as asked for");
            BlockEncoder::default()
        } else {
            let chosen = select_encoder();
            report["encoder"] = json!(chosen.report);
            chosen.encoder
        };
        let kept = match &arguments.kept {
            Some(root) if arguments.how == How::Kept => {
                let stamp = std::fs::read(play.cache_dir.join("stamp.json"))?;
                let stamp: Value = serde_json::from_slice(&stamp)?;
                let quality = stamp["texture_quality"].as_str();
                Some(KeptTextures {
                    root: root.clone(),
                    quality: quality.ok_or("the cache has no quality")?.to_owned(),
                })
            }
            _ => None,
        };
        // The game's own is in use, and threads need one that they can share.
        let resources = arguments.game.open()?.audio.manager;
        Some(DirectConverter::new(resources, encoder, kept))
    };
    let models = play.models.iter();
    let kitchen = Arc::new(Kitchen {
        converter,
        models: models
            .map(|(name, path)| (path.components().collect(), name.clone()))
            .collect(),
        made: Mutex::default(),
        reads: Mutex::default(),
    });
    files::replace(Box::new(Served(Arc::clone(&kitchen))));

    let clock = Instant::now();
    let (audio, sound) = Audio::offline(RATE);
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
    report["files"] = kitchen.report();
    report["card"] = json!(robot.game().gpu().adapter().name);
    if arguments.check {
        report["check"] = kitchen.check();
    }
    if let Some(shot) = &arguments.shot {
        robot.save_picture(shot)?;
    }
    Ok(())
}
