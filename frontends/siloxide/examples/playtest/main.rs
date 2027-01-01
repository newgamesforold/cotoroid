// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays the installed games through the interface, as a player does, and fails when a click, a menu or a button is missing.
//!
//! ```sh
//! cargo run --example playtest -- --profile k1-patched
//! cargo run --example playtest -- --profile k2-patched
//! ```
//!
//! Each step of `steps.rs` is played with mouse look, which the game begins with, with a gamepad and with the cursor, each
//! in a process of its own and all at the same time. After a step was set up (`setup.rs`), everything goes in as events of
//! the window. `report.json` and the pictures go to the folder with the logs, which has to be outside the repository.
//!
//! It ends with 0 if every step passed, or if there is no installed game; with 1 if one failed; and with 2 if none failed
//! but one could not be tried.

mod hands;
mod later;
mod opening;
mod pages;
mod plan;
mod player;
mod session;
mod setup;
mod steps;
mod survey;
mod sweep;
mod walk;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use clap::{Parser, ValueEnum};
use cotoroid_frontend::session::resolve_config;
use cotoroid_resources::{ResolvedConfig, find_config_file, installed_config_file, process_env};
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::{config, launch};
use serde_json::{Value, json};
use siloxide::app::{Folders, LogEar};
use siloxide::prelude::*;
use siloxide::testing::Robot;

use hands::Change;
use player::{NotRun, Player, Style};
use steps::STEPS;

const RATE: u32 = 48_000;
/// What a child says to its parent begins so.
const MARK: &str = "@playtest ";
/// Starting the program takes no longer than this, beside its first step.
const START: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Parser)]
struct Arguments {
    /// The game: `k1-patched`, `k2-patched`, or another of their profiles.
    #[arg(long, default_value = "k1-patched")]
    profile: String,
    /// The configuration file, if it is not where it is usually found.
    #[arg(long)]
    config: Option<PathBuf>,
    /// The folder for the report and the pictures, outside the repository. Without it, it is `siloxide-ui` in the folder with
    /// the logs of playtests.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Only these ways to play.
    #[arg(long, value_enum, value_delimiter = ',')]
    style: Vec<Style>,
    /// Only these steps.
    #[arg(long, value_delimiter = ',')]
    step: Vec<String>,
    /// What to play.
    #[arg(long, value_enum, default_value_t = Part::Steps)]
    part: Part,
    /// Settings: only these changes.
    #[arg(long, value_enum, value_delimiter = ',')]
    change: Vec<Change>,
    /// Sweep: only these areas.
    #[arg(long, value_delimiter = ',')]
    module: Vec<String>,
    /// Settings and sweep: so many ways to play, or areas, at once.
    #[arg(long, default_value_t = 4)]
    jobs: usize,
    /// Sweep: forget what an earlier run found, instead of going on with it.
    #[arg(long)]
    fresh: bool,
    /// How long a step may take, in seconds on the clock.
    #[arg(long, default_value_t = 150)]
    limit: u64,
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Say what these areas have for the steps, and play nothing.
    #[arg(long, value_delimiter = ',')]
    survey: Vec<String>,
    /// Say which things of the steps with pages these areas can give, and play nothing.
    #[arg(long, value_delimiter = ',')]
    supplies: Vec<String>,
    /// Supplies: ask for these templates instead.
    #[arg(long, value_delimiter = ',')]
    thing: Vec<String>,
    /// Session: begin with these saves in place of a new game, each in a process of its own. A folder stands for all saves in it. They are
    /// copied, and the files themselves are only read.
    #[arg(long, value_delimiter = ',')]
    save: Vec<PathBuf>,
    /// Play here, for another process of this program.
    #[arg(long, hide = true)]
    child: bool,
    /// Begin with this thing of the area.
    #[arg(long, hide = true, default_value_t = 0)]
    from: usize,
    /// Which of those at once this is.
    #[arg(long, hide = true, default_value_t = 0)]
    job: usize,
}

/// What is played. Each is a run of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Part {
    /// Six things that one does all the time.
    Steps,
    /// The same with other settings: other keys, another way to look, the smallest and the largest interface, and a player who goes
    /// from the mouse to the gamepad and back in the middle of each step.
    Settings,
    /// The pages and what one does with them: things, levels, shops, the workbench, the party, mines, stealth, the map of the
    /// galaxy, Pazaak, races and turrets.
    Pages,
    /// One long game: several areas, fights, conversations, pages, leaders, saves and loads, one after the other in the same game. After
    /// each change of the area and each load nothing may be left over from before.
    Session,
    /// A new game from the title until the party leaves the first area. The project's playtest bot decides what to do.
    Opening,
    /// Everything in every area is pointed at, and nothing is clicked.
    Sweep,
}

impl Arguments {
    fn steps(&self) -> Vec<&'static str> {
        let all: &[&str] = match self.part {
            Part::Pages => &pages::STEPS,
            Part::Opening => &opening::STEPS,
            Part::Session => return session::steps(&self.step, !self.save.is_empty()),
            _ => &STEPS,
        };
        let is_wanted =
            |step: &&&str| self.step.is_empty() || self.step.iter().any(|own| own == **step);
        all.iter().filter(is_wanted).copied().collect()
    }

    /// The ways to play, each with what the player has changed for it.
    fn hands(&self) -> Result<Vec<Hand>, BoxError> {
        if !self.save.is_empty() {
            let saves = later::saves(&self.save)?.into_iter();
            // What is in the hand changes on the way here too.
            return Ok(saves
                .map(|save| Hand {
                    change: Change::Nothing,
                    style: Style::MouseLook,
                    save: Some(save),
                })
                .collect());
        }
        let all: Vec<_> = match self.part {
            Part::Settings => hands::RUNS.to_vec(),
            Part::Opening if self.style.is_empty() => {
                vec![(Change::Nothing, Style::MouseLook)]
            }
            // What is in the hand changes on the way.
            Part::Session => vec![(Change::Nothing, Style::MouseLook)],
            _ => Style::ALL.map(|style| (Change::Nothing, style)).to_vec(),
        };
        let is_wanted = |(change, style): &(Change, Style)| {
            (self.change.is_empty() || self.change.contains(change))
                && (self.style.is_empty() || self.style.contains(style))
        };
        let all = all.into_iter().filter(is_wanted);
        Ok(all
            .map(|(change, style)| Hand {
                change,
                style,
                save: None,
            })
            .collect())
    }
}

/// How a process plays, and what it begins with.
#[derive(Debug, Clone)]
struct Hand {
    change: Change,
    style: Style,
    /// In place of a new game.
    save: Option<PathBuf>,
}

impl Hand {
    fn name(&self) -> String {
        match &self.save {
            Some(save) => later::name(save),
            None => self.change.of(self.style),
        }
    }
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let result = if arguments.child {
        play(&arguments).map(|()| ExitCode::SUCCESS)
    } else {
        lead(&arguments)
    };
    result.unwrap_or_else(|error| {
        eprintln!("playtest: {error}");
        ExitCode::FAILURE
    })
}

/// How a step went.
#[derive(Debug, Clone)]
struct Outcome {
    /// `passed`, `failed` or `not run`.
    result: String,
    /// Why it did not pass, or what else is to be known.
    why: String,
    picture: String,
    seconds: f64,
}

impl Outcome {
    fn new(result: &str, why: impl Into<String>, seconds: f64) -> Self {
        Self {
            result: result.to_owned(),
            why: why.into(),
            picture: String::new(),
            seconds,
        }
    }

    fn read(said: &Value) -> Self {
        let text = |name: &str| said[name].as_str().unwrap_or_default().to_owned();
        Self {
            result: text("result"),
            why: text("why"),
            picture: text("picture"),
            seconds: said["seconds"].as_f64().unwrap_or_default(),
        }
    }

    fn json(&self) -> Value {
        json!({
            "result": self.result, "why": self.why, "picture": self.picture, "seconds": self.seconds
        })
    }
}

/// A way to play: its place in the list, its name, and how its steps went.
type Played = (usize, String, Vec<(&'static str, Outcome)>);

/// Start one process for each way to play, and gather what they say.
fn lead(arguments: &Arguments) -> Result<ExitCode, BoxError> {
    if plan::of(&arguments.profile).is_none() {
        return Err(format!("there is no plan for {}", arguments.profile).into());
    }
    let (file, config) = match installed(arguments) {
        Ok(found) => found,
        Err(why) => {
            println!("NOT RUN: {why}");
            return Ok(ExitCode::SUCCESS);
        }
    };
    if !arguments.survey.is_empty() {
        let options = options(arguments, file);
        survey::survey(&options, &arguments.survey)?;
        return Ok(ExitCode::SUCCESS);
    }
    if !arguments.supplies.is_empty() {
        let places = plan::places(&arguments.profile).ok_or("there is no plan")?;
        let things: Vec<&str> = if arguments.thing.is_empty() {
            places.things().to_vec()
        } else {
            arguments.thing.iter().map(String::as_str).collect()
        };
        let options = options(arguments, file);
        survey::supplies(&options, &arguments.supplies, &things, &places)?;
        return Ok(ExitCode::SUCCESS);
    }
    let logs = || config.playtest_logs.join("siloxide-ui");
    let out = arguments.out.clone().unwrap_or_else(logs);
    let out = std::path::absolute(out)?.join(&arguments.profile);
    if out.ancestors().any(|folder| folder.join(".git").exists()) {
        return Err(format!(
            "{} is in a repository, and pictures of the games must not be",
            out.display()
        )
        .into());
    }
    std::fs::create_dir_all(&out)?;
    if arguments.part == Part::Sweep {
        return sweep::lead(arguments, &file, &config, &out);
    }
    if !arguments.save.is_empty() && arguments.part != Part::Session {
        return Err("only the long game begins with a save (--part session)".into());
    }
    if arguments.steps().is_empty() {
        return Err("there is no such step in this part".into());
    }
    let clock = Instant::now();
    let hands = arguments.hands()?;
    let next = AtomicUsize::new(0);
    let mut all: Vec<Played> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..arguments.jobs.clamp(1, hands.len().max(1)))
            .map(|_| {
                scope.spawn(|| {
                    let mut own = Vec::new();
                    loop {
                        let number = next.fetch_add(1, Ordering::Relaxed);
                        let Some(hand) = hands.get(number) else {
                            return Ok(own);
                        };
                        let outcomes = watch(arguments, hand, &file, &out)
                            .map_err(|error| error.to_string())?;
                        own.push((number, hand.name(), outcomes));
                    }
                })
            })
            .collect();
        let ended = running.into_iter().map(|thread| {
            let ended: Result<Vec<_>, String> =
                thread.join().map_err(|_| "a thread of the run ended")?;
            Ok::<_, BoxError>(ended?)
        });
        let ended: Vec<Vec<_>> = ended.collect::<Result<_, _>>()?;
        Ok::<_, BoxError>(ended.into_iter().flatten().collect())
    })?;
    all.sort_by_key(|one| one.0);

    let mut report = BTreeMap::new();
    let mut counts = [0; 3];
    println!("{}, seed {}:", arguments.profile, arguments.seed);
    for (_, name, outcomes) in &all {
        let mut own = BTreeMap::new();
        for (step, outcome) in outcomes {
            let place = ["passed", "failed", "not run"]
                .iter()
                .position(|one| *one == outcome.result);
            counts[place.unwrap_or(1)] += 1;
            let Outcome {
                result,
                why,
                picture,
                seconds,
            } = outcome;
            // What the robot saw instead can be long, and is the game's own words. The report has it.
            let why = why.split(". There is: ").next().unwrap_or_default();
            println!(
                "  {name:<20} {step:<10} {:<8} {seconds:>5.1} s  {why}",
                result.to_uppercase()
            );
            if result != "passed" && !picture.is_empty() {
                println!("  {:<20} {:<10} see {picture}", "", "");
            }
            own.insert((*step).to_owned(), outcome.json());
        }
        report.insert(name.clone(), json!(own));
    }
    let [passed, failed, not_run] = counts;
    let report = json!({
        "profile": arguments.profile, "seed": arguments.seed, "passed": passed, "failed": failed,
        "not_run": not_run, "seconds": clock.elapsed().as_secs_f64(), "styles": report,
    });
    let file = out.join(match arguments.part {
        Part::Settings => "settings.json",
        Part::Pages => "pages.json",
        Part::Session if !arguments.save.is_empty() => "later.json",
        Part::Session => "session.json",
        Part::Opening => "opening.json",
        _ => "report.json",
    });
    std::fs::write(&file, serde_json::to_vec_pretty(&report)?)?;
    println!(
        "{passed} passed, {failed} failed, {not_run} not run, in {:.0} s: {}",
        clock.elapsed().as_secs_f64(),
        file.display()
    );
    Ok(match (failed, not_run) {
        (0, 0) => ExitCode::SUCCESS,
        (0, _) => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    })
}

/// The configuration that names the installed game, or why there is none to play.
fn installed(arguments: &Arguments) -> Result<(PathBuf, ResolvedConfig), String> {
    let here = Path::new(".")
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let file = arguments
        .config
        .clone()
        .or_else(|| find_config_file(&here))
        .or_else(|| installed_config_file(&process_env()));
    let file = file.ok_or("no configuration names an installed game")?;
    let config = resolve_config(Some(&file), &here, &arguments.profile);
    let config = config.map_err(|error| error.to_string())?;
    let profile = config.active_profile().id;
    let game = config.install_root(profile);
    if !game.is_dir() {
        return Err(format!(
            "{} is not installed at {}",
            arguments.profile,
            game.display()
        ));
    }
    if !cotoroid_frontend::session::has_base_cache(&config.cache_root, profile) {
        return Err(format!(
            "the assets of {} have not been converted",
            arguments.profile
        ));
    }
    Ok((file, config))
}

/// Play all steps in one way, in a process that is ended when a step takes too long. Then the next one goes on with the rest.
fn watch(
    arguments: &Arguments,
    hand: &Hand,
    file: &Path,
    out: &Path,
) -> Result<Vec<(&'static str, Outcome)>, BoxError> {
    let steps = arguments.steps();
    let name = hand.name();
    let part = arguments.part.to_possible_value();
    let part = part.ok_or("the part has no name")?;
    let part = part.get_name();
    let mut outcomes: Vec<(&'static str, Outcome)> = Vec::new();
    // The way is long, whatever the limit for a step is.
    let limit = match arguments.part {
        Part::Opening => arguments.limit * 24,
        // There is more to look through, and a fight may take minutes to end before anything can be saved.
        Part::Session if hand.save.is_some() => arguments.limit * 4,
        _ => arguments.limit,
    };
    let limit = Duration::from_secs(limit);
    while outcomes.len() < steps.len() {
        let left = &steps[outcomes.len()..];
        let log = std::fs::File::create(out.join(format!("{name}-{}.log", left[0])))?;
        let mut child = Command::new(std::env::current_exe()?)
            .args(["--child", "--profile", &arguments.profile])
            .args(["--style", hand.style.name(), "--step", &left.join(",")])
            .args(["--change", hand.change.name(), "--part", part])
            .args(["--seed", &arguments.seed.to_string()])
            .arg("--config")
            .arg(file)
            .arg("--out")
            .arg(out)
            .args(
                hand.save
                    .iter()
                    .flat_map(|save| ["--save".as_ref(), save.as_os_str()]),
            )
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()?;
        let pipe = child.stdout.take().ok_or("the process says nothing")?;
        let (send, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(line) = line.strip_prefix(MARK) {
                    _ = send.send(line.to_owned());
                }
            }
        });
        let clock = Instant::now();
        let loads = hand
            .save
            .as_ref()
            .map_or(Duration::ZERO, |_| later::PATIENCE);
        let mut end = clock + START + loads + limit;
        let mut began = clock;
        let why = loop {
            match said.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(line) => {
                    let (step, outcome) = (
                        steps[outcomes.len()],
                        Outcome::read(&serde_json::from_str(&line)?),
                    );
                    eprintln!("{name} {step}: {}", outcome.result);
                    outcomes.push((step, outcome));
                    began = Instant::now();
                    end = began + limit;
                    if outcomes.len() == steps.len() {
                        break String::new();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    break format!("it took longer than {} s", limit.as_secs());
                }
                Err(RecvTimeoutError::Disconnected) => {
                    break "the program ended".to_owned();
                }
            }
        };
        if !why.is_empty() {
            child.kill()?;
            let seconds = began.elapsed().as_secs_f64();
            let log = format!("{why}, see {name}-{}.log", left[0]);
            outcomes.push((steps[outcomes.len()], Outcome::new("failed", log, seconds)));
        }
        child.wait()?;
    }
    Ok(outcomes)
}

fn options(arguments: &Arguments, file: PathBuf) -> Options {
    let plan = plan::of(&arguments.profile);
    let powers = plan.map_or(&[][..], |plan| plan.powers);
    let words = |list: &[&str]| list.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
    Options {
        profile: arguments.profile.clone(),
        config: Some(file),
        seed: arguments.seed,
        // Someone who lives long, and opens, finds and disarms everything.
        pc_class: words(&["jediconsular:8"]),
        pc_power: words(powers),
        pc_force_points: "200".to_owned(),
        // Demolitions, stealth, awareness and security.
        pc_skill: words(&["1:40", "2:10", "3:40", "6:40"]),
        ..Options::default()
    }
}

/// The configuration with the saves in another folder, so that those of the player are neither seen nor changed.
fn with_saves(text: &str, saves: &Path) -> String {
    let own = format!("cotoroid_saves = {}\n", json!(saves));
    let mut made = own.clone();
    for line in text.lines() {
        if line.trim_start().starts_with("cotoroid_saves") {
            continue;
        }
        made += line;
        made.push('\n');
        if line
            .split('#')
            .next()
            .is_some_and(|line| line.trim() == "[k2]")
        {
            made += &own;
        }
    }
    made
}

/// Play the steps here, and say how each went.
fn play(arguments: &Arguments) -> Result<(), BoxError> {
    let style = *arguments.style.first().ok_or("there is no way to play")?;
    let change = arguments.change.first().copied().unwrap_or_default();
    let plan = plan::of(&arguments.profile).ok_or("there is no plan")?;
    let out = arguments.out.clone().ok_or("there is no folder")?;
    let file = arguments
        .config
        .as_ref()
        .ok_or("there is no configuration")?;
    // Nothing of the player's own is read or written.
    let own = tempfile::tempdir()?;
    let paths = own.path().join("paths.toml");
    let save = arguments.save.first();
    if let Some(save) = save {
        later::put(save, &own.path().join("saves"), &out)?;
    }
    std::fs::write(
        &paths,
        with_saves(&std::fs::read_to_string(file)?, &own.path().join("saves")),
    )?;
    let first = *arguments.steps().first().ok_or("there is no such step")?;
    let places = plan::places(&arguments.profile).ok_or("there is no plan")?;
    let begins = match arguments.part {
        Part::Pages => pages::area(&plan, &places, first),
        Part::Session => session::area(&plan, &places, first),
        _ => plan.area(first),
    };
    let is_sweep = arguments.part == Part::Sweep;
    let module = arguments.module.first().filter(|_| is_sweep);
    let options = if arguments.part == Part::Opening || save.is_some() {
        // It begins with the title, and whoever plays makes a character or loads the save.
        Options {
            profile: arguments.profile.clone(),
            config: Some(paths),
            seed: arguments.seed,
            creation_seed: Some(arguments.seed),
            setup_root: Some(own.path().join("setup")),
            ..Options::default()
        }
    } else {
        Options {
            module: module.map_or_else(|| begins.to_owned(), Clone::clone),
            pc_abilities: plan::abilities(first).to_owned(),
            setup_root: Some(own.path().join("setup")),
            ..options(arguments, paths)
        }
    };
    let start = options.clone();
    // Shaders that were made ready once. Without them each start takes a minute longer.
    let shaders = match module {
        Some(_) => format!("shaders-{}.bin", arguments.job),
        None => format!(
            "shaders-{}.bin",
            save.map_or_else(|| change.of(style), |save| later::name(save))
        ),
    };
    let shaders = out.join(shaders);
    let usual = out.join(format!("shaders-{}.bin", change.of(style)));
    if save.is_some() && !shaders.exists() && usual.exists() {
        std::fs::copy(usual, &shaders)?;
    }
    let folders = Folders::inside(own.path().join("own"));
    hands::write(change, &folders)?;
    let config = Config {
        size: module.map_or(style.size(), |module| sweep::size(module)),
        pipeline_cache: Some(shaders),
        folders: Some(folders),
        ..config()
    };
    let ear = LogEar::new();
    let (audio, sound) = Audio::offline(RATE);
    // As players hear it.
    audio.set_limiter(Some(siloxide::audio::HardLimiterSettings::default()));
    let game = Headless::new(config, |context| {
        Game::new(context, audio, |tree, fonts| launch(tree, fonts, options))
    })?;
    let mut opening = opening::Opening::default();
    let mut player = Player::new(Robot::with_sound(game, sound)?, style, change, out);
    if let Some(save) = save {
        player.name = later::name(save);
        player.later = Some(later::Later::new(
            own.path().join("saves"),
            &arguments.profile,
        ));
    }
    if let Some(module) = module {
        let result = sweep::visit(&mut player, module, arguments.from);
        for line in ear.take() {
            eprintln!("{line}");
        }
        // An area that cannot be tried has been dealt with.
        return result.or_else(|why| {
            println!(
                "{MARK}{}",
                json!({ "not_run": why.to_string(), "done": true })
            );
            Ok(())
        });
    }
    for step in arguments.steps() {
        let clock = Instant::now();
        player.begin(step);
        let result = match arguments.part {
            Part::Pages => pages::run(&mut player, &plan, &places, step),
            Part::Session => session::run(&mut player, &plan, &places, step),
            Part::Opening => opening::config(file, &arguments.profile)
                .and_then(|own| opening::run(&mut player, &mut opening, &start, &own, step)),
            _ => steps::run(&mut player, &plan, step),
        };
        let seconds = clock.elapsed().as_secs_f64();
        let mut outcome = match &result {
            Ok(()) => Outcome::new("passed", player.note.clone(), seconds),
            Err(why) if why.is::<NotRun>() => Outcome::new("not run", why.to_string(), seconds),
            Err(why) => Outcome::new("failed", why.to_string(), seconds),
        };
        if result.is_err() {
            player.let_go()?;
            outcome.picture = player.look("wrong")?;
            player.tell(&outcome.why);
        }
        println!("{MARK}{}", outcome.json());
        for line in ear.take() {
            eprintln!("[{step}] {line}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saves_of_both_games_go_elsewhere() {
        let text = "lab_root = \"~/lab\"\ncotoroid_saves = \"mine\"\n[k2] # the other\nenabled = true\ncotoroid_saves = \"too\"\n";
        let made = with_saves(text, Path::new("away"));
        assert!(!made.contains("mine") && !made.contains("too"), "{made}");
        let second = made.split_once("[k2]").map(|(first, second)| {
            (
                first.matches("away").count(),
                second.matches("away").count(),
            )
        });
        assert_eq!(second, Some((1, 1)), "{made}");
    }
}
