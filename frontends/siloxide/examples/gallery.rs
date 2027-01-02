// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes pictures of the interface with an installed game behind it, as a script says, without a window.
//!
//! ```sh
//! cargo run --example gallery -- --config config/local.paths.toml --profile k1-patched --save late.cotsav \
//!     --out lab/runs/gallery --do "open inventory; save bag.png; size 2560 1080; save wide.png"
//! ```
//!
//! The steps are those of the engine's own scripts (`Robot::run_script`), in lines of a file or with semicolons between them. These
//! are added:
//!
//! ```text
//! open inventory     a page of the party, such as character, journal, map or settings; world closes it
//! point #name        rest the mouse on something
//! scale 150          the size of the interface in the settings
//! set name value     any other setting, such as: set comfort.less_motion true
//! control            get past films, scenes and conversations until the player has control
//! talk               speak with whoever stands nearest and has something to say, or with the one that has this tag
//! answers            let them speak until there is something to choose from
//! fight              go for the nearest enemy, until there is a fight
//! go module          the story takes the party to another area
//! experience 9000    the player's character gets this much, for a level that waits
//! available 0 p_name someone of this template can come along, in this place of the party
//! away 0             this one of the party cannot come along for now
//! script name        run a script of the area, such as the one that opens a store, a match or the galaxy map
//! give template n    give the leader things, and credits n the party money
//! bench              open the workbench; lab opens the lab station of KotOR II; swoop the parts of the swoop bike
//! loot               open the nearest box of the area that holds something
//! use tag            walk to the thing with this tag and use it, getting past what it says
//! pad Start          press a button of a gamepad: A, B, X, Y, LB, RB, LT, RT, Up, Down, Left, Right, View, L3 or Start; or hold LT
//! shown              print what is on the screen
//! patches            the page about the community patches, at the title
//! over               the page for when a game is over
//! ```
//!
//! `support/staging.rs` has more, to bring a scene of the story about and to film it.
//!
//! Without a save it begins a new game in `--module`, or shows the title if there is none. The folder has to be outside the
//! repository: the pictures show the game. A save is only read; what the program writes itself goes into the folder.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Parser;
use cotoroid_core::items::upgrades::ScreenMode;
use cotoroid_protocol::{CameraOwner, CraftStation, EntityKind};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::{self, title};
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::story::film;
use cotoroid_siloxide::ui::{Page, Shown, open, shown};
use cotoroid_siloxide::{config, launch};
use serde_json::json;
use siloxide::app::{Folders, LogEar};
use siloxide::input::{PadAxis, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::{Robot, RobotError};

#[path = "support/staging.rs"]
mod staging;

/// Reading a save, and bringing it forward to other content, takes no longer than this.
const PATIENCE: Duration = Duration::from_secs(900);

#[derive(Debug, Parser)]
struct Arguments {
    #[command(flatten)]
    game: Options,
    /// A save of Cotoroid's own to begin with.
    #[arg(long)]
    save: Option<PathBuf>,
    /// The folder for the pictures, outside the repository.
    #[arg(long)]
    out: PathBuf,
    /// The steps, with semicolons between them.
    #[arg(long = "do", default_value = "")]
    steps: String,
    /// A file with the steps, one in each line.
    #[arg(long)]
    script: Option<PathBuf>,
    /// How large the window is at first.
    #[arg(long, value_parser = cotoroid_siloxide::bench::size, default_value = "1920x1080")]
    size: [u32; 2],
}

const PAGES: [(&str, Page); 15] = [
    ("pause", Page::Pause),
    ("save", Page::Save),
    ("load", Page::Load),
    ("inventory", Page::Inventory),
    ("character", Page::Character),
    ("levelup", Page::LevelUp),
    ("abilities", Page::Abilities),
    ("journal", Page::Journal),
    ("log", Page::Log),
    ("map", Page::Map),
    ("settings", Page::Settings),
    ("report", Page::Report),
    ("party", Page::Party),
    ("bar", Page::Bar),
    ("forms", Page::Forms),
];

fn main() -> Result<(), BoxError> {
    let arguments = Arguments::parse();
    let out = std::path::absolute(&arguments.out)?;
    std::fs::create_dir_all(&out)?;
    let script = match &arguments.script {
        Some(file) => std::fs::read_to_string(file)?,
        None => arguments.steps.replace(';', "\n"),
    };
    let ear = LogEar::new();
    let mut robot = begin(&arguments, &out)?;
    commands(&mut robot);
    staging::commands(&mut robot, out.clone());
    staging::film_commands(&mut robot, out.clone());
    staging::check_commands(&mut robot);
    staging::party_commands(&mut robot);
    let result = play(&mut robot, &arguments, &out, &script);
    if result.is_err() {
        robot.save_picture(out.join("wrong.png"))?;
    }
    for line in ear.take() {
        eprintln!("{line}");
    }
    result
}

fn play(
    robot: &mut Robot,
    arguments: &Arguments,
    out: &Path,
    script: &str,
) -> Result<(), BoxError> {
    if let Some(save) = &arguments.save {
        load(robot, save, out)?;
    } else if arguments.game.module.is_empty() {
        robot.wait(1.0)?;
        while film::is_showing(robot.tree()) {
            robot.press("Escape")?.wait(0.5)?;
        }
    } else {
        arrive(robot)?;
    }
    // Whatever was chosen the last time.
    robot
        .tree()
        .defer(|tree| tree.set_setting("graphics.ui_scale", "100"));
    // Pictures go into the folder.
    let file = out.join("steps.txt");
    std::fs::write(&file, script)?;
    robot.run_script_file(&file)?;
    Ok(())
}

/// The program with a folder of its own, where it finds the save.
fn begin(arguments: &Arguments, out: &Path) -> Result<Robot, BoxError> {
    let own = out.join("own");
    let saves = own.join("saves");
    std::fs::create_dir_all(saves.join("Late"))?;
    let mut options = arguments.game.clone();
    if let Some(save) = &arguments.save {
        let name = save.file_name().ok_or("the save has no name")?;
        let kept = own.join("forward").join(name);
        let from = if kept.exists() { &kept } else { save };
        std::fs::copy(from, saves.join("Late").join(name))?;
        let text = std::fs::read_to_string(options.config.as_ref().ok_or("there is no --config")?)?;
        let mut made = format!("cotoroid_saves = {}\n", json!(saves));
        for line in text.lines() {
            if !line.trim_start().starts_with("cotoroid_saves") {
                made += line;
                made.push('\n');
            }
            if line.trim_start().starts_with("[k2]") {
                made += &format!("cotoroid_saves = {}\n", json!(saves));
            }
        }
        let paths = own.join("paths.toml");
        std::fs::write(&paths, made)?;
        options.config = Some(paths);
        let stem = save.file_stem().unwrap_or_default().to_string_lossy();
        options.load = Some(format!("Late/{stem}"));
    }
    options.setup_root = Some(own.join("setup"));
    options.mouse_look = Some(false);
    options.autosave = Some(false);
    let [width, height] = arguments.size;
    let config = Config {
        size: Vec2::new(width as f32, height as f32),
        min_size: None,
        pipeline_cache: Some(own.join("shaders.bin")),
        folders: Some(Folders::inside(own.join("own"))),
        ..config()
    };
    let (audio, sound) = Audio::offline(48_000);
    // As players hear it.
    audio.set_limiter(Some(siloxide::audio::HardLimiterSettings::default()));
    let game = Headless::new(config, |context| {
        Game::new(context, audio, |tree, fonts| launch(tree, fonts, options))
    })?;
    Ok(Robot::with_sound(game, sound)?)
}

/// Wait for the save, and say yes if it has to be brought forward. What comes of that is kept for the next time.
fn load(robot: &mut Robot, save: &Path, out: &Path) -> Result<(), BoxError> {
    let clock = Instant::now();
    let mut is_asked = false;
    while robot.tree().resource::<Play>().is_none() {
        if film::is_showing(robot.tree()) {
            robot.press("Escape")?;
        } else if robot.sees("Bring forward") {
            robot.click("Bring forward")?;
            is_asked = true;
        } else if robot.sees("Other content") {
            return Err("the save does not fit this content".into());
        }
        if clock.elapsed() > PATIENCE {
            robot.save_picture(out.join("not-loaded.png"))?;
            return Err("the save is not loaded".into());
        }
        robot.wait(0.1)?;
    }
    arrive(robot)?;
    if is_asked {
        let stem = save.file_stem().unwrap_or_default().to_string_lossy();
        let kept = out.join("own/forward");
        std::fs::create_dir_all(&kept)?;
        for entry in std::fs::read_dir(out.join("own/saves/Late"))? {
            let file = entry?.path();
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            if name != stem && name.starts_with(&*stem) {
                std::fs::copy(&file, kept.join(save.file_name().unwrap_or_default()))?;
            }
        }
    }
    Ok(())
}

fn arrive(robot: &mut Robot) -> Result<(), BoxError> {
    let patience = std::mem::replace(&mut robot.patience, PATIENCE);
    robot.wait_until("the area", |robot| {
        if film::is_showing(robot.tree()) {
            _ = robot.press("Escape");
        }
        let tree = robot.tree();
        tree.resource::<View>().is_some_and(|view| view.ready) && !menu::loading::is_covering(tree)
    })?;
    robot.patience = patience;
    Ok(())
}

fn wrong(error: impl std::fmt::Display) -> RobotError {
    RobotError::Command(error.to_string())
}

fn with_game<R>(
    robot: &mut Robot,
    act: impl FnOnce(&mut Play) -> Option<R>,
) -> Result<R, RobotError> {
    let play = robot.tree().resource_mut::<Play>();
    play.and_then(act)
        .ok_or_else(|| wrong("nothing to do that with"))
}

fn commands(robot: &mut Robot) {
    robot.command("open", |robot, name| {
        let page = PAGES.iter().find(|(own, _)| *own == name);
        if page.is_none() && name != "world" {
            return Err(wrong(format!("there is no page {name}")));
        }
        open(robot.tree(), page.map(|(_, page)| *page));
        robot.wait(0.8)?;
        Ok(())
    });
    robot.command("scale", |robot, percent| {
        let percent = percent.to_owned();
        robot
            .tree()
            .defer(move |tree| tree.set_setting("graphics.ui_scale", percent.as_str()));
        robot.wait(0.3)?;
        Ok(())
    });
    robot.command("set", |robot, rest| {
        let (name, value) = rest
            .split_once(' ')
            .ok_or_else(|| wrong("set name value"))?;
        let (name, value) = (name.to_owned(), value.to_owned());
        robot.tree().defer(move |tree| match value.as_str() {
            "true" => tree.set_setting(&name, true),
            "false" => tree.set_setting(&name, false),
            other => match other.parse::<f32>() {
                // Some numbers are names of a choice, such as the size of the interface.
                Ok(number) if tree.setting(&name).choice().is_empty() => {
                    tree.set_setting(&name, number);
                }
                _ => tree.set_setting(&name, other),
            },
        });
        robot.wait(0.3)?;
        Ok(())
    });
    robot.command("shown", |robot, _| {
        println!("{:?}", shown(robot.tree()));
        Ok(())
    });
    robot.command("point", |robot, name| {
        let node = robot.node(name)?;
        let place = robot
            .tree()
            .rect(node)
            .ok_or_else(|| wrong("it is nowhere"))?;
        let scale = robot.tree().ui_scale();
        robot.hover_at(place.center() * scale).map(|_| ())
    });
    robot.command("patches", |robot, _| {
        title::open(robot.tree(), title::Page::Patches);
        robot.wait(0.8)?;
        Ok(())
    });
    robot.command("over", |robot, _| {
        let over = cotoroid_siloxide::ui::saves::over(robot.tree());
        let root = robot.tree().root();
        robot.tree().add(root, over);
        robot.wait(0.8)?;
        Ok(())
    });
    robot.command("control", |robot, _| control(robot));
    robot.command("talk", |robot, tag| {
        let tag = tag.to_owned();
        for turn in 0..40 {
            if shown(robot.tree()) == Shown::Talk {
                return Ok(());
            }
            if turn % 10 == 0 {
                with_game(robot, |play| {
                    let stepper = &mut play.stepper;
                    let mut near: Vec<_> = stepper
                        .affordances()
                        .into_iter()
                        .filter(|one| one.hostile != Some(true) && one.unavailable.is_none())
                        .filter_map(|one| Some((one.distance_mm, stepper.index_of(one.target)?)))
                        .filter(|(_, index)| {
                            let own = stepper.entity_descriptor(*index);
                            let own = own.and_then(|own| own.tag.as_deref());
                            if tag.is_empty() {
                                stepper.entity_kind(*index) == Some(EntityKind::Creature)
                            } else {
                                own.is_some_and(|own| own.eq_ignore_ascii_case(&tag))
                            }
                        })
                        .collect();
                    near.sort_unstable();
                    let at = near.get((turn / 10).min(near.len().checked_sub(1)?))?.1;
                    stepper.interact(at).ok()
                })?;
            }
            robot.pass(0.5)?;
        }
        Err(wrong("nobody talks"))
    });
    robot.command("answers", |robot, _| {
        for _ in 0..400 {
            let count = with_game(robot, |play| {
                let awaits = play.stepper.dialogue_awaiting_reply();
                let replies = play.stepper.dialogue()?.replies.len();
                Some(if awaits { replies } else { 0 })
            })?;
            match count {
                0 => robot.press("Space")?.pass(0.25)?,
                1 => robot.wait(0.5)?.press("Digit1")?.pass(0.25)?,
                _ => return robot.wait(0.6).map(|_| ()),
            };
        }
        Err(wrong("there is nothing to choose from"))
    });
    robot.command("fight", |robot, _| {
        for turn in 0..60 {
            let is_fighting = with_game(robot, |play| {
                let leader = play.stepper.leader_index()?;
                Some(play.stepper.entity_view(leader)?.in_combat)
            })?;
            if is_fighting {
                return Ok(());
            }
            if turn % 6 == 0 {
                with_game(robot, |play| {
                    let mut enemies = play.stepper.affordances();
                    enemies.retain(|one| one.hostile == Some(true));
                    enemies.sort_by_key(|one| one.distance_mm);
                    let at = play.stepper.index_of(enemies.first()?.target)?;
                    play.stepper.interact(at).ok()
                })?;
            }
            robot.pass(0.5)?;
        }
        Err(wrong("there is no fight"))
    });
    robot.command("experience", |robot, amount| {
        let amount: i32 = amount.parse().map_err(wrong)?;
        with_game(robot, |play| {
            let tick = play.stepper.tick().0 + 1;
            let rows = play.stepper.combat_status();
            let player = rows.into_iter().find(|row| row.player)?.entity?;
            let player = play.stepper.entity_id(player)?;
            let leader = play.stepper.leader_id()?;
            for one in [player, leader] {
                play.stepper.world.force_experience(tick, one, amount);
            }
            Some(())
        })?;
        robot.pass(0.3)?;
        Ok(())
    });
    robot.command("available", |robot, rest| {
        let (npc, template) = rest
            .split_once(' ')
            .ok_or_else(|| wrong("available npc template"))?;
        let npc: i32 = npc.parse().map_err(wrong)?;
        let template = template.to_owned();
        with_game(robot, |play| {
            let world = &mut play.stepper.world;
            world.party_add_available(npc, Some(template), None);
            world.party_set_selectable(npc, true);
            Some(())
        })?;
        robot.pass(0.2)?;
        Ok(())
    });
    robot.command("away", |robot, npc| {
        let npc: i32 = npc.parse().map_err(wrong)?;
        with_game(robot, |play| {
            play.stepper.world.party_set_selectable(npc, false);
            Some(())
        })?;
        robot.pass(0.2)?;
        Ok(())
    });
    trade_commands(robot);
    robot.command("pad", |robot, rest| {
        let (name, is_held) = rest
            .strip_prefix("hold ")
            .map_or((rest, false), |own| (own, true));
        let pad = PadId(0);
        robot.game().event(InputEvent::PadConnected {
            pad,
            name: "Pad".to_owned(),
        });
        let trigger = match name {
            "LT" => Some(PadAxis::LeftTrigger),
            "RT" => Some(PadAxis::RightTrigger),
            _ => None,
        };
        let button = match name {
            "A" => PadButton::South,
            "B" => PadButton::East,
            "X" => PadButton::West,
            "Y" => PadButton::North,
            "LB" => PadButton::LeftShoulder,
            "RB" => PadButton::RightShoulder,
            "Up" => PadButton::DpadUp,
            "Down" => PadButton::DpadDown,
            "Left" => PadButton::DpadLeft,
            "Right" => PadButton::DpadRight,
            "View" => PadButton::Back,
            "L3" => PadButton::LeftStick,
            "Start" => PadButton::Start,
            _ if trigger.is_some() => PadButton::South,
            _ => return Err(wrong("there is no such button")),
        };
        for pressed in [true, false] {
            if is_held && !pressed {
                break;
            }
            let value = f32::from(u8::from(pressed));
            robot.game().event(match trigger {
                Some(axis) => InputEvent::PadAxis { pad, axis, value },
                None => InputEvent::PadButton {
                    pad,
                    button,
                    pressed,
                },
            });
            robot.wait(0.1)?;
        }
        Ok(())
    });
    robot.command("go", |robot, module| {
        with_game(robot, |play| {
            play.stepper.world.force_transition(module, "");
            Some(())
        })?;
        robot.pass(1.0)?;
        arrive(robot).map_err(wrong)
    });
}

/// The places where one deals with things.
fn trade_commands(robot: &mut Robot) {
    robot.command("script", |robot, name| {
        with_game(robot, |play| {
            let tick = play.stepper.tick().0 + 1;
            let leader = play.stepper.leader_index();
            play.stepper.force_script(tick, name, leader).then_some(())
        })?;
        robot.pass(1.0)?;
        Ok(())
    });
    robot.command("give", |robot, rest| {
        let (template, count) = rest.split_once(' ').unwrap_or((rest, "1"));
        let count = count.parse().map_err(wrong)?;
        with_game(robot, |play| {
            let leader = play.stepper.leader_id()?;
            play.stepper
                .world
                .create_item_on(template, leader, count)
                .ok()
        })?;
        robot.pass(0.2)?;
        Ok(())
    });
    robot.command("credits", |robot, amount| {
        let amount = amount.parse().map_err(wrong)?;
        with_game(robot, |play| {
            let tick = play.stepper.tick().0 + 1;
            play.stepper.world.force_credits(tick, amount);
            Some(())
        })?;
        robot.pass(0.3)?;
        Ok(())
    });
    robot.command("bench", |robot, _| {
        with_game(robot, |play| {
            let world = &mut play.stepper.world;
            world.test_show_upgrade_screen(None).then_some(())
        })?;
        robot.pass(1.0)?;
        Ok(())
    });
    robot.command("lab", |robot, _| {
        with_game(robot, |play| {
            let mode = ScreenMode {
                station: CraftStation::LabStation,
                ..ScreenMode::default()
            };
            let world = &mut play.stepper.world;
            world.test_show_screen_mode(None, mode).then_some(())
        })?;
        robot.pass(1.0)?;
        Ok(())
    });
    robot.command("swoop", |robot, _| {
        with_game(robot, |play| {
            play.stepper.world.test_show_swoop_screen().then_some(())
        })?;
        robot.pass(1.0)?;
        Ok(())
    });
    robot.command("use", |robot, tag| {
        let tag = tag.to_owned();
        let at = with_game(robot, |play| {
            let stepper = &play.stepper;
            stepper.affordances().into_iter().find_map(|one| {
                let index = stepper.index_of(one.target)?;
                let own = stepper.entity_descriptor(index)?.tag.as_deref()?;
                own.eq_ignore_ascii_case(&tag).then_some(index)
            })
        })?;
        with_game(robot, |play| play.stepper.interact(at).ok())?;
        for _ in 0..120 {
            let is_film = film::is_showing(robot.tree());
            let now = shown(robot.tree());
            if now == Shown::Talk {
                robot.wait(0.5)?;
                robot.press("Digit1")?;
            } else if is_film {
                robot.press("Escape")?;
            } else if now != Shown::World {
                robot.wait(0.5)?;
                return Ok(());
            }
            robot.pass(0.5)?;
        }
        Err(wrong("it shows nothing"))
    });
    robot.command("loot", |robot, _| {
        let at = with_game(robot, |play| {
            let stepper = &play.stepper;
            let mut near: Vec<_> = stepper
                .affordances()
                .into_iter()
                .filter(|one| !stepper.inventory(one.target).is_empty())
                .filter_map(|one| Some((one.distance_mm, stepper.index_of(one.target)?)))
                .filter(|(_, index)| stepper.entity_kind(*index) == Some(EntityKind::Placeable))
                .collect();
            near.sort_unstable();
            Some(near.first()?.1)
        })?;
        with_game(robot, |play| play.stepper.interact(at).ok())?;
        for _ in 0..120 {
            if shown(robot.tree()) == Shown::Container {
                robot.wait(0.5)?;
                return Ok(());
            }
            robot.pass(0.5)?;
        }
        Err(wrong("the box does not open"))
    });
}

/// Get past films, scenes and conversations until the player has control.
fn control(robot: &mut Robot) -> Result<(), RobotError> {
    let mut free = 0.0;
    for _ in 0..2400 {
        let is_film = film::is_showing(robot.tree());
        let now = shown(robot.tree());
        let (is_free, asks) = with_game(robot, |play| {
            Some((
                play.stepper.control().camera == CameraOwner::Player,
                play.stepper.dialogue_awaiting_reply(),
            ))
        })?;
        if is_film || robot.sees("#message") {
            robot.press("Escape")?;
        } else if now == Shown::Talk {
            robot.wait(0.5)?;
            robot.press(if asks { "Digit1" } else { "Enter" })?;
        }
        if now == Shown::World && is_free && !is_film {
            free += 0.25;
            if free > 1.0 {
                return Ok(());
            }
        } else {
            free = 0.0;
        }
        robot.pass(0.25)?;
    }
    Err(wrong("the player never got control"))
}
