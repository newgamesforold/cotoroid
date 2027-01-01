// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays an installed game without a window as someone at the keyboard would, one feature at a time.
//!
//! ```sh
//! cargo run --example scenes -- --config lab/paths.toml --profile k1-patched --scene begin --out lab/runs/begin
//! ```
//!
//! `begin` goes from the title through the making of a character into the first area, `pages` opens each page there is,
//! `fight` looks for enemies and attacks them, `minigame` plays one, `save` saves and loads with the keys, and `travel`
//! goes through the areas of `--through` in one run of the program. Each writes `<scene>-<module>.json` and pictures
//! into the folder, which has to be outside the repository.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::{Parser, ValueEnum};
use cotoroid_protocol::CameraOwner;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::Program;
use cotoroid_siloxide::menu::title::Title;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::story::film;
use cotoroid_siloxide::ui::{Shown, shown};
use cotoroid_siloxide::{config, launch, menu, saving};
use serde_json::{Value, json};
use siloxide::app::LogEar;
use siloxide::prelude::*;
use siloxide::testing::Robot;

const RATE: u32 = 48_000;
/// Nothing takes longer than this to load, in seconds on the clock.
const PATIENCE: Duration = Duration::from_secs(60);
/// A menu does what it is asked within this.
const SOON: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Scene {
    Begin,
    Pages,
    Fight,
    Minigame,
    Save,
    Travel,
}

#[derive(Debug, Parser)]
struct Arguments {
    #[command(flatten)]
    game: Options,
    #[arg(long, value_enum)]
    scene: Scene,
    /// The folder for the report, outside the repository.
    #[arg(long)]
    out: PathBuf,
    /// How long a fight or a minigame lasts, in seconds.
    #[arg(long, default_value_t = 40.0)]
    seconds: f32,
    /// The areas to travel through.
    #[arg(long, value_delimiter = ',')]
    through: Vec<String>,
    /// Keep prepared shaders in this file.
    #[arg(long)]
    shaders: Option<PathBuf>,
}

/// Someone who plays, and what they found.
struct Player {
    robot: Robot,
    out: PathBuf,
    name: String,
    pictures: usize,
    report: BTreeMap<String, Value>,
}

fn main() -> Result<(), BoxError> {
    let arguments = Arguments::parse();
    std::fs::create_dir_all(&arguments.out)?;
    let kind = format!("{:?}", arguments.scene).to_lowercase();
    let name = match arguments.game.module.as_str() {
        "" => kind,
        module => format!("{kind}-{module}"),
    };
    let ear = LogEar::new();
    let mut player = Player {
        robot: robot(&arguments)?,
        out: arguments.out.clone(),
        name,
        pictures: 0,
        report: BTreeMap::new(),
    };
    let result = match arguments.scene {
        Scene::Begin => player.begin(),
        Scene::Pages => player.pages(),
        Scene::Fight => player.fight(arguments.seconds),
        Scene::Minigame => player.minigame(arguments.seconds),
        Scene::Save => player.save(),
        Scene::Travel => player.travel(&arguments.through),
    };
    if result.is_err() {
        // What was there when it went wrong.
        player.look("wrong")?;
    }
    let mut logged: BTreeMap<String, usize> = BTreeMap::new();
    for line in ear.take() {
        *logged.entry(line.to_string()).or_default() += 1;
    }
    player.note("logged", json!(logged));
    let error = result.as_ref().err().map(ToString::to_string);
    player.note("error", json!(error));
    let failure = player.robot.tree().resource::<Play>();
    let failure = failure.and_then(|play| play.failure.clone());
    player.note("failure", json!(failure));
    let file = player.out.join(format!("{}.json", player.name));
    std::fs::write(file, serde_json::to_vec_pretty(&player.report)?)?;
    result
}

fn robot(arguments: &Arguments) -> Result<Robot, BoxError> {
    let config = Config {
        pipeline_cache: arguments.shaders.clone(),
        ..config()
    };
    let options = Options {
        // Nothing of the player's own is read or written.
        setup_root: Some(arguments.out.join("setup")),
        mouse_look: Some(false),
        ..arguments.game.clone()
    };
    let (audio, sound) = Audio::offline(RATE);
    // As players hear it.
    audio.set_limiter(Some(siloxide::audio::HardLimiterSettings::default()));
    let game = Headless::new(config, |context| {
        Game::new(context, audio, |tree, fonts| launch(tree, fonts, options))
    })?;
    let mut robot = Robot::with_sound(game, sound)?;
    robot.patience = SOON;
    Ok(robot)
}

impl Player {
    fn note(&mut self, name: &str, value: Value) {
        self.report.insert(name.to_owned(), value);
    }

    fn look(&mut self, what: &str) -> Result<(), BoxError> {
        let file = format!("{}-{:02}-{what}.png", self.name, self.pictures);
        self.robot.save_picture(self.out.join(file))?;
        self.pictures += 1;
        Ok(())
    }

    fn play(&mut self) -> Result<&mut Play, BoxError> {
        let play = self.robot.tree().resource_mut::<Play>();
        play.ok_or_else(|| "there is no game".into())
    }

    /// Wait for the area.
    fn arrive(&mut self) -> Result<(), BoxError> {
        self.robot.patience = PATIENCE;
        self.robot.wait_until("the area", |robot| {
            let tree = robot.tree();
            tree.resource::<View>().is_some_and(|view| view.ready)
                && !menu::loading::is_covering(tree)
        })?;
        self.robot.patience = SOON;
        Ok(())
    }

    /// Get past films, scenes, conversations and lessons, until the player has control. How long that took comes back.
    fn take_control(&mut self) -> Result<f32, BoxError> {
        let (mut passed, mut free) = (0.0, 0.0);
        while passed < 600.0 {
            let is_film = film::is_showing(self.robot.tree());
            let now = shown(self.robot.tree());
            let play = self.play()?;
            if let Some(failure) = &play.failure {
                return Err(failure.clone().into());
            }
            let is_free = play.stepper.control().camera == CameraOwner::Player;
            let asks = play.stepper.dialogue_awaiting_reply();
            if is_film || self.robot.sees("#message") {
                self.robot.press("Escape")?;
            } else if now == Shown::Talk {
                // An answer given at once is not taken.
                self.robot.wait(0.5)?;
                // Space would stop the clock if the talk ended just now.
                self.robot.press(if asks { "Digit1" } else { "Enter" })?;
            }
            // Between a film and the scene after it, nobody has the camera for a moment.
            if now == Shown::World && is_free && !is_film {
                free += 0.25;
                if free > 1.0 {
                    return Ok(passed);
                }
            } else {
                free = 0.0;
            }
            self.robot.pass(0.25)?;
            passed += 0.25;
        }
        Err("the player never got control".into())
    }

    /// From the title into the game.
    fn begin(&mut self) -> Result<(), BoxError> {
        // Films come first.
        let mut films = 0;
        self.robot.wait(0.5)?;
        while film::is_showing(self.robot.tree()) && films < 10 {
            self.look("film")?;
            self.robot.press("Escape")?.wait(0.5)?;
            films += 1;
        }
        self.note("films", json!(films));
        self.robot.wait_until("the menu", |robot| {
            let title = robot.tree().resource::<Title>();
            title.is_some_and(Title::can_be_used)
        })?;
        self.look("title")?;
        self.robot
            .click("New Game")?
            .expect("Customise")?
            .wait(1.5)?;
        self.look("classes")?;
        self.robot.press("Right")?.wait(1.0)?;
        self.look("other class")?;
        self.robot.click("Customise")?.wait(1.0)?;
        for page in [
            "Appearance",
            "Abilities",
            "Skills",
            "Feats",
            "Name",
            "Summary",
        ] {
            self.robot.click(&format!("#section {page}"))?.wait(1.0)?;
            self.look(&page.to_lowercase())?;
        }
        self.robot.click("#section Name")?;
        self.robot
            .fill("First name", "Ann")?
            .fill("Last name", "Vale")?
            .click("Play as Ann Vale")?;
        let clock = Instant::now();
        self.arrive()?;
        self.note("load_seconds", json!(clock.elapsed().as_secs_f32()));
        self.look("arrived")?;
        let passed = self.take_control()?;
        self.note("until_control", json!(passed));
        self.look("control")?;
        let play = self.play()?;
        let player = play.stepper.player_id().ok_or("nobody plays")?;
        let name = play.stepper.character_sheet(player);
        let name = name.and_then(|sheet| sheet.name);
        self.note("name", json!(name));
        self.walk()
    }

    /// The clock stops by itself when enemies come into sight.
    fn go_on(&mut self) -> Result<(), BoxError> {
        if self.robot.sees("Paused  (Space)") {
            let pauses = self.report.get("pauses").and_then(Value::as_u64);
            self.note("pauses", json!(pauses.unwrap_or(0) + 1));
            self.robot.press("Space")?;
        }
        Ok(())
    }

    /// Walk with the keys.
    fn walk(&mut self) -> Result<(), BoxError> {
        self.go_on()?;
        let from = self.place()?;
        let before = self.play()?.stepper.tick().0;
        self.robot.hold(Key::KeyW, true)?.wait(1.5)?;
        self.robot.hold(Key::KeyW, false)?.wait(0.5)?;
        let mut far = from.distance(self.place()?);
        if far < 1.0 {
            // There was a wall.
            self.robot.hold(Key::KeyS, true)?.wait(1.5)?;
            self.robot.hold(Key::KeyS, false)?.wait(0.5)?;
            far = far.max(from.distance(self.place()?));
        }
        self.note("walked_metres", json!(far));
        self.look("walked")?;
        if far < 1.0 {
            let play = self.play()?;
            let stepper = &play.stepper;
            let control = format!("{:?}", stepper.control());
            let ticks = stepper.tick().0 - before;
            let (is_held, takes_input) = (stepper.clock_is_held(), play.takes_world_input());
            let state = json!({
                "control": control, "ticks": ticks, "clock_is_held": is_held, "takes_input": takes_input
            });
            self.note("control", state);
            return Err("the keys move nobody".into());
        }
        Ok(())
    }

    fn place(&mut self) -> Result<Vec3, BoxError> {
        let play = self.play()?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        Ok(play.position(leader))
    }

    /// Every page with a key of its own, and those of the pause menu.
    fn pages(&mut self) -> Result<(), BoxError> {
        self.arrive()?;
        self.take_control()?;
        self.look("world")?;
        for (key, page) in [
            ("KeyI", "inventory"),
            ("KeyC", "character"),
            ("KeyJ", "journal"),
            ("KeyK", "abilities"),
            ("KeyL", "log"),
            ("KeyM", "map"),
            ("KeyP", "party"),
            ("KeyU", "forms"),
            ("KeyY", "bar"),
        ] {
            self.robot.press(key)?.wait(1.0)?;
            let now = shown(self.robot.tree());
            self.note(page, json!(format!("{now:?}")));
            if matches!(now, Shown::Page(_)) {
                self.look(page)?;
                self.robot.press("Escape")?.wait(0.5)?;
            }
            if shown(self.robot.tree()) != Shown::World {
                return Err(format!("{page} does not close").into());
            }
        }
        self.robot.press("Escape")?.expect("Paused")?.wait(0.5)?;
        self.look("pause")?;
        self.robot.click("Settings")?.wait(1.0)?;
        self.look("settings")?;
        self.robot.press("Escape")?.wait(0.5)?;
        Ok(())
    }

    /// Attack whoever is an enemy, the nearest first.
    fn fight(&mut self, seconds: f32) -> Result<(), BoxError> {
        self.arrive()?;
        self.take_control()?;
        let (mut passed, mut fought, mut orders) = (0.0, 0.0, 0);
        let mut fallen = 0;
        let mut before = usize::MAX;
        while passed < seconds {
            if shown(self.robot.tree()) == Shown::Talk {
                self.take_control()?;
            }
            self.go_on()?;
            let play = self.play()?;
            if play.stepper.player_dead() {
                self.note("dead_after", json!(passed));
                self.robot.wait(1.0)?;
                self.look("over")?;
                break;
            }
            let mut enemies: Vec<_> = play
                .stepper
                .affordances()
                .into_iter()
                .filter(|one| one.hostile == Some(true))
                .collect();
            enemies.sort_by_key(|one| one.distance_mm);
            if enemies.len() < before && before != usize::MAX {
                fallen += before - enemies.len();
            }
            before = enemies.len();
            let leader = play.stepper.leader_index().ok_or("nobody leads")?;
            let is_fighting = play
                .stepper
                .entity_view(leader)
                .is_some_and(|view| view.in_combat);
            if passed == 0.0 {
                let first: Vec<_> = enemies
                    .iter()
                    .take(5)
                    .map(|one| json!([one.distance_mm, format!("{:?}", one.unavailable)]))
                    .collect();
                self.note("enemies", json!(enemies.len()));
                self.note("nearest", json!(first));
            }
            let play = self.play()?;
            let Some(nearest) = enemies.first() else {
                self.robot.pass(0.5)?;
                passed += 0.5;
                continue;
            };
            if !is_fighting || passed % 5.0 == 0.0 {
                let index = play.stepper.index_of(nearest.target).ok_or("it is gone")?;
                let sent = play.stepper.interact(index);
                sent.map_err(|error| format!("{error:?}"))?;
                orders += 1;
            }
            if is_fighting {
                if fought == 0.0 || (fought % 6.0) == 0.0 {
                    self.look("fight")?;
                }
                fought += 0.5;
            }
            self.robot.pass(0.5)?;
            passed += 0.5;
        }
        self.note("orders", json!(orders));
        self.note("fought_seconds", json!(fought));
        self.note("fallen", json!(fallen));
        self.look("after")?;
        if fought == 0.0 {
            return Err("there was no fight".into());
        }
        Ok(())
    }

    /// Steer to both sides, shift or shoot, and see that something comes of it.
    fn minigame(&mut self, seconds: f32) -> Result<(), BoxError> {
        self.arrive()?;
        let mut waited = 0.0;
        while self.play()?.stepper.minigame_view().is_none() {
            if waited > 120.0 {
                return Err("no minigame begins".into());
            }
            self.robot.press("Escape")?.pass(0.5)?;
            waited += 0.5;
        }
        self.look("start")?;
        let (mut passed, mut turn) = (0.0, 0);
        let (mut fastest, mut most_bullets, mut offsets) = (0, 0, Vec::new());
        let mut last = Value::Null;
        while passed < seconds {
            let key = if turn % 2 == 0 { Key::KeyA } else { Key::KeyD };
            turn += 1;
            self.robot.hold(key, true)?;
            for _ in 0..4 {
                self.robot.hold(Key::Space, true)?.pass(0.15)?;
                self.robot.hold(Key::Space, false)?.pass(0.1)?;
            }
            self.robot.hold(key, false)?;
            passed += 1.0;
            let Some(view) = self.play()?.stepper.minigame_view().cloned() else {
                break;
            };
            fastest = fastest.max(view.craft.speed_milli);
            most_bullets = most_bullets.max(view.bullets.len());
            offsets.push(view.craft.offset_micro[0]);
            last = json!({
                "kind": format!("{:?}", view.kind),
                "raises": view.craft.raises,
                "hit_points": view.craft.hit_points,
                "followers": view.followers.len(),
                "gone": view.gone.len(),
            });
            if turn % 5 == 0 {
                self.look("play")?;
            }
        }
        self.note("seconds", json!(passed));
        self.note("fastest", json!(fastest));
        self.note("most_bullets", json!(most_bullets));
        let reach = offsets.iter().max().zip(offsets.iter().min());
        self.note("steered", json!(reach.map(|(most, least)| most - least)));
        self.note("last", last);
        self.robot.wait(2.0)?;
        self.look("end")?;
        Ok(())
    }

    /// Save with the key, go elsewhere, and load with the key: everything is as it was.
    fn save(&mut self) -> Result<(), BoxError> {
        self.arrive()?;
        self.take_control()?;
        self.robot.wait(0.5)?;
        let from = self.place()?;
        self.look("before")?;
        self.robot.press("F5")?.wait(2.0)?;
        let saves = saving::list(self.robot.tree())?.len();
        self.note("saves", json!(saves));
        if saves == 0 {
            return Err("there is no save".into());
        }
        self.walk()?;
        self.robot.press("F9")?.wait(0.5)?;
        self.arrive()?;
        self.robot.wait(1.0)?;
        let off = from.distance(self.place()?);
        self.note("off_by_metres", json!(off));
        self.look("loaded")?;
        if off > 0.5 {
            return Err(format!("the leader is {off} m from where the save was made").into());
        }
        // The same through the menus.
        self.robot
            .press("Escape")?
            .expect("Paused")?
            .click("Load")?;
        self.robot.wait(1.0)?;
        self.look("load page")?;
        Ok(())
    }

    /// One area after the other, and how much memory that takes.
    fn travel(&mut self, through: &[String]) -> Result<(), BoxError> {
        self.arrive()?;
        let mut stops = Vec::new();
        for module in through {
            let clock = Instant::now();
            let program = self.robot.tree().resource_mut::<Program>();
            program
                .ok_or("there is no program")?
                .options
                .module
                .clone_from(module);
            menu::new_game(self.robot.tree(), None);
            self.robot.wait(0.5)?;
            self.arrive()?;
            let seconds = clock.elapsed().as_secs_f32();
            self.robot.wait(2.0)?;
            stops.push(json!({ "module": module, "seconds": seconds, "memory_mb": memory() }));
        }
        self.note("stops", json!(stops));
        self.look("last")?;
        Ok(())
    }
}

/// What the system has given this program, in megabytes, as the task list of Windows says it.
fn memory() -> Option<u64> {
    let own = format!("PID eq {}", std::process::id());
    let mut list = std::process::Command::new("tasklist");
    let said = list
        .args(["/fi", &own, "/fo", "csv", "/nh"])
        .output()
        .ok()?;
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let size: String = said
        .rsplit("\",\"")
        .next()?
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    Some(size.parse::<u64>().ok()? / 1024)
}
