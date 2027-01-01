// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows one module of an installed game without a window, and writes down what was wrong with it.
//!
//! ```sh
//! cargo run --example tour -- --config lab/paths.toml --profile k1-patched --module danm13 --ticks 600 --out lab/runs/a
//! ```
//!
//! It writes `<module>.json` into the folder, and pictures to all four sides if `--pictures` is given. Both come from the
//! game's content, so the folder has to be outside the repository. Another world without a frontend is given the same
//! commands, and has to come to the same hash.
//!
//! `--replay <folder>` plays a run of the playtest bot instead (`cotoroid-cli playtest run`), as the scene
//! `smoke/run_replay.tscn` of the Godot frontend does. Each shot of a conversation is looked at once, and the world every
//! `--every` seconds, so that a whole stretch of the story is seen: `<name>-<number>.png` and `<name>.tsv`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use clap::Parser;
use cotoroid_core::minigame::MinigameStandIn;
use cotoroid_frontend::session::ModuleSession;
use cotoroid_frontend::stepper::replay_command_log;
use cotoroid_protocol::{Command, CommandId, EntityKind};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::area::cast::Cast;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, PlayConfig};
use cotoroid_siloxide::story::film;
use cotoroid_siloxide::ui::chart::Chart;
use cotoroid_siloxide::ui::icons;
use cotoroid_siloxide::{config, start};
use serde_json::{Value, json};
use siloxide::app::LogEar;
use siloxide::canvas::TextureId;
use siloxide::input::MouseButton;
use siloxide::pictures::Pictures;
use siloxide::prelude::*;
use siloxide::testing::Robot;

const RATE: u32 = 48_000;
/// Nothing takes longer than this to load, in seconds on the clock.
const LONGEST_LOAD: u64 = 120;
/// So long may the world take for its ticks, in seconds of the program: films stop it.
const LONGEST_RUN: f32 = 400.0;
/// A quarter turn of the camera, in pixels of the mouse.
const QUARTER: f32 = 157.0;
/// So often is a replay looked at, in seconds of the program.
const STEP: f32 = 0.25;

/// Look at one module, and say what is wrong.
#[derive(Debug, Parser)]
struct Arguments {
    #[command(flatten)]
    game: Options,
    /// The folder for the report, outside the repository.
    #[arg(long)]
    out: PathBuf,
    /// Keep a picture to each side.
    #[arg(long)]
    pictures: bool,
    /// Measure how long frames take, for so many seconds.
    #[arg(long, default_value_t = 0.0)]
    measure: f32,
    /// Leave out a model of the first room, to see that this is noticed.
    #[arg(long)]
    break_a_room: bool,
    /// Play this recorded run of the playtest bot.
    #[arg(long)]
    replay: Option<PathBuf>,
    /// Only write down what happens in the recorded run, without showing it: `<name>.events.txt`.
    #[arg(long, requires = "replay")]
    events: bool,
    /// So many seconds of the game lie between two pictures of a replay, apart from those of conversations.
    #[arg(long, default_value_t = 30.0)]
    every: f32,
    /// Keep prepared shaders in this file.
    #[arg(long)]
    shaders: Option<PathBuf>,
}

fn main() -> Result<(), BoxError> {
    let arguments = Arguments::parse();
    std::fs::create_dir_all(&arguments.out)?;
    let module = match &arguments.replay {
        Some(run) => run
            .file_name()
            .ok_or("the run has no name")?
            .to_string_lossy()
            .into_owned(),
        None => arguments.game.first_module(),
    };
    let mut report = BTreeMap::new();
    report.insert("module", json!(module));
    report.insert("profile", json!(arguments.game.profile));
    // It hears what goes wrong from here on, on all threads.
    let ear = LogEar::new();
    let result = match &arguments.replay {
        Some(run) => replay(&arguments, run, &module, &mut report),
        None => visit(&arguments, &module, &mut report),
    };
    let mut logged: BTreeMap<String, usize> = BTreeMap::new();
    for line in ear.take() {
        *logged.entry(line.to_string()).or_default() += 1;
    }
    report.insert("hears", json!(ear.can_hear()));
    report.insert("logged", json!(logged));
    report.insert(
        "error",
        json!(result.as_ref().err().map(ToString::to_string)),
    );
    let file = arguments.out.join(format!("{module}.json"));
    std::fs::write(file, serde_json::to_vec_pretty(&report)?)?;
    result
}

fn visit(
    arguments: &Arguments,
    module: &str,
    report: &mut BTreeMap<&'static str, Value>,
) -> Result<(), BoxError> {
    let clock = Instant::now();
    let session = arguments.game.open()?;
    report.insert("read_seconds", json!(clock.elapsed().as_secs_f32()));
    let game = arguments.game.clone();
    let twin = std::thread::spawn(move || game.open().map(|session| session.world));
    let ticks = arguments.game.ticks.unwrap_or(600);
    // As without a frontend: nothing stops the clock, and all events count.
    let mut play = Play::new(
        session,
        PlayConfig {
            seed: arguments.game.seed,
            tick_limit: Some(ticks),
            hold_clock: false,
            record: true,
        },
    );
    play.config_file.clone_from(&arguments.game.config);
    if arguments.break_a_room {
        let room = play.module().and_then(|module| module.rooms.first());
        let room = room.ok_or("there is no room to break")?.model.clone();
        play.models.remove(&room.to_ascii_lowercase());
    }

    let mut robot = begin(arguments, play, report)?;

    let mut passed = 0.0;
    while tick(&mut robot) < ticks && passed < LONGEST_RUN {
        robot.pass(0.5)?;
        passed += 0.5;
    }
    report.insert("ticks", json!(tick(&mut robot)));
    let play = robot.tree().resource::<Play>().ok_or("the game is over")?;
    report.insert("hash", json!(play.stepper.determinism_hash()?));
    let log = play.stepper.command_log().to_vec();
    let sent: usize = log.iter().map(|(_, commands)| commands.len()).sum();
    report.insert("sent", json!(sent));
    report.insert(
        "sent_at",
        json!(
            log.iter()
                .map(|(tick, _)| tick.0)
                .take(50)
                .collect::<Vec<_>>()
        ),
    );
    let mut twin = twin
        .join()
        .map_err(|_| "the world without a frontend could not be read")??;
    // No command says this: the frontend plays minigames, and otherwise they are left out.
    twin.set_minigame_stand_in(MinigameStandIn::Play);
    let ticks = play.stepper.tick().0;
    report.insert("twin_hash", json!(replay_command_log(twin, &log, ticks)?));
    report.insert("failure", json!(play.failure));
    let now = play.module().map(|module| module.module.clone());
    report.insert("module_at_end", json!(now));
    report.insert(
        "control",
        json!(format!("{:?}", play.stepper.control().camera)),
    );
    report.insert("missing", missing(robot.tree())?);
    report.insert("map", map(robot.tree()));

    let mut pictures = Vec::new();
    let sides = if arguments.pictures { 4 } else { 1 };
    for side in 0..sides {
        // The camera needs a moment if there was a wall.
        robot.wait(0.5)?;
        let picture = robot.picture()?;
        pictures.push(look(&picture.rgba));
        if arguments.pictures {
            robot.save_picture(arguments.out.join(format!("{module}-{side}.png")))?;
            let from = Vec2::new(500.0, 360.0);
            robot.drag_at(MouseButton::Right, from, from + Vec2::new(QUARTER, 0.0))?;
        }
    }
    report.insert("pictures", json!(pictures));
    if arguments.measure > 0.0 {
        let measured = robot.measure(arguments.measure)?;
        report.insert(
            "frame_ms",
            json!({
                "average": measured.average,
                "slow": measured.slow,
                "slowest": measured.slowest,
                "gpu": measured.gpu,
            }),
        );
        // Where that time went: the passes on the graphics card, and the work of the processor, of which one part can hold others.
        let parts = |all: &[(String, f64)]| all.iter().cloned().collect::<BTreeMap<_, _>>();
        report.insert("gpu_parts_ms", json!(parts(&measured.gpu_parts)));
        report.insert("work_ms", json!(parts(&measured.work)));
        report.insert("counts", json!(parts(&measured.counts)));
    }
    Ok(())
}

/// Show a game, and wait until its area is there.
fn begin(
    arguments: &Arguments,
    play: Play,
    report: &mut BTreeMap<&'static str, Value>,
) -> Result<Robot, BoxError> {
    let clock = Instant::now();
    let (audio, sound) = Audio::offline(RATE);
    // As players hear it.
    audio.set_limiter(Some(siloxide::audio::HardLimiterSettings::default()));
    let config = Config {
        pipeline_cache: arguments.shaders.clone(),
        ..config()
    };
    let game = Headless::new(config, |context| {
        Game::new(context, audio, |tree, fonts| start(tree, fonts, play))
    })?;
    report.insert("start_seconds", json!(clock.elapsed().as_secs_f32()));
    let mut robot = Robot::with_sound(game, sound)?;
    robot.patience = std::time::Duration::from_secs(LONGEST_LOAD);
    robot.wait_until("the models", |robot| {
        let view = robot.tree().resource::<View>();
        view.is_some_and(|view| view.ready || view.waiting == 0)
    })?;
    // What is left are shaders.
    report.insert("models_seconds", json!(clock.elapsed().as_secs_f32()));
    robot.wait_until("the area", is_ready)?;
    report.insert("show_seconds", json!(clock.elapsed().as_secs_f32()));
    let adapter = robot.game().gpu().adapter().name.clone();
    report.insert("graphics", json!(adapter));
    Ok(robot)
}

fn is_ready(robot: &mut Robot) -> bool {
    let view = robot.tree().resource::<View>();
    view.is_some_and(|view| view.ready)
}

/// Play what the bot did, and look at it.
fn replay(
    arguments: &Arguments,
    run: &Path,
    name: &str,
    report: &mut BTreeMap<&'static str, Value>,
) -> Result<(), BoxError> {
    let header: Value = serde_json::from_slice(&std::fs::read(run.join("header.json"))?)?;
    let commands = std::fs::read_to_string(run.join("commands.jsonl"))?;
    let mut game = arguments.game.clone();
    let scenario = &header["scenario"];
    game.module = scenario["start_module"]
        .as_str()
        .ok_or("the run begins nowhere")?
        .to_owned();
    game.seed = header["seed"].as_u64().ok_or("the run has no seed")?;
    let player = serde_json::from_value(header["player_spec"].clone())?;
    let session = game.open_with(&player)?;
    if arguments.events {
        return write_events(arguments, session, &commands, name);
    }
    let mut play = Play::new(
        session,
        PlayConfig {
            seed: game.seed,
            tick_limit: game.ticks,
            hold_clock: false,
            record: false,
        },
    );
    play.config_file.clone_from(&game.config);
    let count = play
        .stepper
        .play_recorded_run(&commands, scenario["reseed"].as_u64())?;
    report.insert("commands", json!(count));

    let clock = Instant::now();
    let mut robot = begin(arguments, play, report)?;
    let (mut number, mut list) = (0, String::new());
    let (mut seen, mut modules) = (BTreeSet::new(), Vec::new());
    let (mut since, mut stuck, mut last_tick) = (f32::INFINITY, 0.0, 0);
    let (mut lacking, mut black) = (BTreeSet::new(), Vec::new());
    let (mut rejected, mut films, mut messages) = (0, 0, 0);
    loop {
        let play = robot.tree().resource::<Play>().ok_or("the game is over")?;
        rejected = rejected.max(play.stepper.recorded_run_rejected());
        let now = play.stepper.tick().0;
        let is_at_limit = game.ticks.is_some_and(|limit| now >= limit);
        if let Some(failure) = &play.failure {
            report.insert("failure", json!(failure));
            break;
        }
        if play.stepper.recorded_run_over() || is_at_limit {
            break;
        }
        // Films and loading take their time, but not this long.
        stuck = if now == last_tick { stuck + STEP } else { 0.0 };
        if stuck > LONGEST_RUN {
            return Err(format!("the world stands still at tick {now}").into());
        }
        last_tick = now;
        let place = play
            .module()
            .map(|module| module.module.clone())
            .unwrap_or_default();
        let shot = play.stepper.conversation_shot_name();
        if modules.last().is_none_or(|(_, last)| *last != place) {
            modules.push((now, place.clone()));
            // As it is when one arrives.
            since = f32::INFINITY;
        }
        if film::is_showing(robot.tree()) {
            // One look at each is enough.
            if since > 0.0 && films < number + 1 {
                robot.wait(1.0)?;
                robot.save_picture(arguments.out.join(format!("{name}-film-{now}.png")))?;
                films = number + 1;
            }
            robot.press("Escape")?;
        } else if is_ready(&mut robot) {
            let is_new = !shot.is_empty() && seen.insert(format!("{place} {shot}"));
            if is_new || since >= arguments.every {
                since = 0.0;
                // The camera and the clips of a shot have to be in place.
                robot.wait(0.1)?;
                let looks = look(&robot.picture()?.rgba);
                robot.save_picture(arguments.out.join(format!("{name}-{number:04}.png")))?;
                writeln!(list, "{number:04}\t{now}\t{place}\t{shot}\t{looks}")?;
                if looks["deviation"].as_f64().is_some_and(|all| all < 2.0) {
                    black.push(number);
                }
                number += 1;
                let found = missing(robot.tree())?;
                for kind in ["rooms", "bodies"] {
                    for one in found[kind].as_array().into_iter().flatten() {
                        lacking.insert(format!("{place} {kind} {one}"));
                    }
                }
            }
        }
        // The bot had no screen, so nothing in the recording closes a lesson or a message.
        if robot.sees("#message") {
            messages += 1;
            robot.press("Escape")?;
        }
        if let Err(error) = robot.pass(STEP) {
            // What was seen until then says where to look.
            std::fs::write(arguments.out.join(format!("{name}.tsv")), list)?;
            report.insert("modules", json!(modules));
            return Err(format!("{error}, after tick {now}, in {place}").into());
        }
        since += STEP;
    }
    std::fs::write(arguments.out.join(format!("{name}.tsv")), list)?;
    report.insert("messages", json!(messages));
    let play = robot.tree().resource::<Play>().ok_or("the game is over")?;
    report.insert("ticks", json!(play.stepper.tick().0));
    report.insert(
        "module_at_end",
        json!(play.module().map(|module| module.module.clone())),
    );
    report.insert("modules", json!(modules));
    report.insert("rejected", json!(rejected));
    report.insert("lacking", json!(lacking));
    report.insert("plain_pictures", json!(black));
    report.insert("pictures_taken", json!(number));
    report.insert("replay_seconds", json!(clock.elapsed().as_secs_f32()));
    Ok(())
}

/// What happens in a world that is set up as this program does it and gets the recorded commands, without a frontend. It is to be
/// compared with what `cotoroid-cli playtest replay --events` prints.
fn write_events(
    arguments: &Arguments,
    session: ModuleSession,
    commands: &str,
    name: &str,
) -> Result<(), BoxError> {
    use std::io::Write as _;
    let mut by_tick: BTreeMap<u64, Vec<Command>> = BTreeMap::new();
    for line in commands.lines() {
        let line: Value = serde_json::from_str(line)?;
        let id = CommandId(
            line["command_id"]
                .as_u64()
                .ok_or("a command has no number")?,
        );
        let command = Command::new(id, serde_json::from_value(line["command"].clone())?);
        let tick = line["tick"].as_u64().ok_or("a command has no tick")?;
        by_tick.entry(tick).or_default().push(command);
    }
    let file = std::fs::File::create(arguments.out.join(format!("{name}.events.txt")))?;
    let mut file = std::io::BufWriter::new(file);
    let mut world = session.world;
    let last = arguments.game.ticks.unwrap_or(u64::MAX);
    let last = last.min(by_tick.keys().next_back().copied().unwrap_or(0));
    while world.tick().0 < last {
        let now = by_tick.remove(&world.tick().0).unwrap_or_default();
        let (events, _) = world.step(&now);
        for event in events {
            writeln!(
                file,
                "t={} {}",
                world.tick().0,
                serde_json::to_string(&event)?
            )?;
        }
    }
    Ok(())
}

fn tick(robot: &mut Robot) -> u64 {
    let play = robot.tree().resource::<Play>();
    play.map_or(u64::MAX, |play| play.stepper.tick().0)
}

/// What the game has, but the picture does not. The program itself says nothing of a model that the cache lacks.
fn missing(tree: &Tree) -> Result<Value, BoxError> {
    let cast = tree.resource::<Cast>().ok_or("nobody is there")?;
    let play = tree.resource::<Play>().ok_or("the game is over")?;
    let is_known = |name: &str| play.models.contains_key(&name.to_ascii_lowercase());
    let rooms: Vec<Value> = cast
        .rooms
        .iter()
        .filter(|room| room.model.is_none() && room.name != "****")
        .map(|room| json!({ "room": room.name, "in_cache": is_known(&room.name) }))
        .collect();
    let (mut bodies, mut shown) = (Vec::new(), 0);
    for (index, member) in cast.members.iter().enumerate() {
        let kind = play.stepper.entity_kind(index);
        let has_body = matches!(
            kind,
            Some(
                EntityKind::Player
                    | EntityKind::Creature
                    | EntityKind::Door
                    | EntityKind::Placeable
            )
        );
        if member.id.is_none() || !has_body || !play.stepper.entity_alive(index) {
            continue;
        }
        if member.body.is_some() {
            shown += 1;
            continue;
        }
        let entity = play.stepper.entity_descriptor(index);
        let model = entity.and_then(|entity| entity.model.clone());
        bodies.push(json!({
            "index": index,
            "kind": format!("{kind:?}"),
            "in_cache": model.as_deref().map(is_known),
            "model": model,
        }));
    }
    Ok(
        json!({ "rooms": rooms, "rooms_all": cast.rooms.len(), "bodies": bodies, "bodies_shown": shown }),
    )
}

/// Whether the map of the area has its picture, if the game has one for it.
fn map(tree: &Tree) -> Value {
    let area = tree
        .resource::<Play>()
        .and_then(Play::module)
        .map(|module| module.area.clone());
    let name = area.and_then(|area| icons::known(tree, Some(&format!("lbl_map{area}"))));
    let shown = tree.resource::<Chart>().and_then(Chart::state);
    let failed = name
        .as_deref()
        .and_then(|name| tree.resource::<Pictures>()?.failed(name));
    json!({
        "name": name,
        "has_map": shown.is_some(),
        "is_shown": shown.is_some_and(|(picture, _)| picture != TextureId::WHITE),
        "failed": failed.map(ToString::to_string),
    })
}

/// How bright a picture is on average and how much that differs, from 0 to 255, and which share of it is black.
fn look(rgba: &[u8]) -> Value {
    let bright = |pixel: &[u8; 4]| {
        0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2])
    };
    let all: Vec<f64> = rgba.as_chunks::<4>().0.iter().map(bright).collect();
    let count = all.len().max(1) as f64;
    let average = all.iter().sum::<f64>() / count;
    let differs = all.iter().map(|one| (one - average).powi(2)).sum::<f64>() / count;
    let black = all.iter().filter(|one| **one < 2.0).count() as f64 / count;
    json!({ "average": average, "deviation": differs.sqrt(), "black": black })
}
