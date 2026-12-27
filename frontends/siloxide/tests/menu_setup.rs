// SPDX-License-Identifier: GPL-3.0-or-later
//! The first setup, on a computer that the program was just put on: the game is found, its files are converted, and it
//! can be played. The game is one that these tests write.

mod common;

use common::install::Install;
use cotoroid_siloxide::menu::setup;
use cotoroid_siloxide::menu::title::Title;
use cotoroid_siloxide::options::Options;
use siloxide::app::Request;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// Someone who starts the program for the first time.
fn robot(install: &Install) -> Result<Robot, BoxError> {
    install.robot_with(Options {
        config: None,
        first_run: true,
        ..install.options()
    })
}

fn picture(robot: &mut Robot, name: &str) -> Checked {
    let Ok(folder) = std::env::var("COTOROID_PICTURES") else {
        return Ok(());
    };
    let file = std::path::Path::new(&folder).join(name);
    robot.wait(0.5)?.save_picture(file)?;
    Ok(())
}

#[test]
fn a_new_player_is_led_to_the_title() -> Checked {
    let install = Install::new()?;
    let mut robot = robot(&install)?;
    robot.expect("Welcome")?;
    picture(&mut robot, "setup_welcome.png")?;
    robot.click("Find my game")?;
    robot.expect("Choose folder...")?;
    let system = robot.game().system();
    system.answer_path(install.folder().join("nothing here"));
    system.answer_path(install.folder().join("game"));
    robot.click("Choose folder...")?.expect("#note")?;
    robot.click("Choose folder...")?.expect("Suggested")?;
    picture(&mut robot, "setup_find.png")?;
    // The setup also lists the games that are really on this computer.
    let game = install.folder().join("game");
    robot.click(&format!("Use {}", game.display()))?;
    robot.expect("KotOR II (experimental)")?;
    picture(&mut robot, "setup_second.png")?;
    robot.click("Continue")?.expect("Community patches")?;
    picture(&mut robot, "setup_patches.png")?;
    robot.click("Get K1CP")?;
    let system = robot.game().system();
    let is_page = |request: &Request| matches!(request, Request::OpenAddress(_));
    assert!(system.requests().iter().any(is_page));
    robot.click("Continue without it")?.expect("Build now")?;
    picture(&mut robot, "setup_space.png")?;
    robot.click("Build now")?.expect("Graphics card")?;
    picture(&mut robot, "setup_graphics.png")?;
    robot
        .click("Medium")?
        .click("Use Medium")?
        .expect("Ready")?;
    picture(&mut robot, "setup_ready.png")?;
    robot.click("Go to the main menu")?.expect("New Game")?;
    let title = robot.tree().resource::<Title>().ok_or("no title")?;
    assert_eq!(title.problem(), "");
    assert!(title.profile.is_some());
    assert!(install.folder().join("setup").is_dir());
    picture(&mut robot, "setup_title.png")?;
    describes_the_game(&mut robot)
}

/// The page in the settings about the game that was just set up.
fn describes_the_game(robot: &mut Robot) -> Checked {
    robot.click("Settings")?.click("Game files")?;
    robot.expect("THIS GAME")?.expect("Folder")?;
    picture(robot, "game_files.png")?;
    robot.click("Search again")?.expect("Searched again.")?;
    robot.click("Copy report")?.expect("Report copied.")?;
    let report = robot.game().system().clipboard().text();
    assert!(report.is_some_and(|text| !text.is_empty()));
    Ok(())
}

/// Tests run in the folder of this frontend, from which no file with the known versions of the games is found.
#[test]
fn versions_of_the_game_are_known_wherever_the_program_is_started() -> Checked {
    let install = Install::new()?;
    let mut robot = robot(&install)?;
    let known = setup::with(robot.tree(), |setup| setup.requirements());
    assert_eq!(known["identities_loaded"], true, "{known}");
    assert_eq!(known["identities_note"], "", "{known}");
    Ok(())
}

#[test]
fn leaving_the_setup_is_asked_about() -> Checked {
    let install = Install::new()?;
    let mut robot = robot(&install)?;
    robot.expect("Welcome")?.wait(0.5)?.press("Escape")?;
    robot.expect("Quit Cotoroid?")?.click("Continue setup")?;
    robot.expect_gone("Quit Cotoroid?")?.expect("Welcome")?;
    Ok(())
}
