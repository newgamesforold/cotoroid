// SPDX-License-Identifier: GPL-3.0-or-later
//! Making a character before a game begins, and what the game makes of it.

use crate::common::{connect, tap};
use std::time::Duration;

use crate::common::Content;
use crate::common::Loads;
use crate::common::install::Install;
use cotoroid_protocol::CharacterSheetView;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use siloxide::input::PadButton;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn install() -> Result<Install, BoxError> {
    Install::of(Content::people()?)
}

/// Someone who has pressed "New Game".
fn robot(install: &Install) -> Result<Robot, BoxError> {
    let mut robot = install.robot_with(Options {
        creation_seed: Some(7),
        ..install.options()
    })?;
    // With the key, since the mouse would come to be over one of the classes.
    robot
        .expect("New Game")?
        .wait_for_title()?
        .press("Enter")?
        .expect("Customise")?
        .wait(0.5)?;
    Ok(robot)
}

/// What the game knows about the player, once it has begun.
fn sheet(robot: &mut Robot) -> Result<CharacterSheetView, BoxError> {
    robot.wait_for_load("the game", |robot| {
        robot.tree().resource::<Play>().is_some()
    })?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let player = play.stepper.player_id().ok_or("nobody plays")?;
    let sheet = play.stepper.character_sheet(player);
    Ok(sheet.ok_or("there are no numbers")?)
}

#[test]
fn a_class_can_be_played_at_once() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    // The core recommends the middle one.
    robot.expect("Start as Ranger")?;
    robot.press("Left")?.expect("Start as Guard")?;
    robot.press("Right")?.expect("Start as Ranger")?;
    robot.click("Male")?.press("Enter")?;
    let sheet = sheet(&mut robot)?;
    let class = sheet.classes.first().ok_or("no class")?;
    assert_eq!(class.class.row, 1);
    let scores = sheet.abilities.map(|ability| ability.base);
    assert_eq!(scores, [12, 16, 12, 14, 12, 10]);
    Ok(())
}

#[test]
fn what_is_chosen_in_the_editor_is_played() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    robot.click("Customise")?.expect("Recommended build")?;
    // Lowering one ability pays for another.
    robot.press("Tab")?.expect("Points left  0 of 30")?;
    robot
        .click("lower Strength")?
        .expect("Custom build")?
        .expect("#points")?;
    robot.click("raise Wisdom")?;
    robot.click("Name")?;
    robot.fill("First name", "ann")?.fill("Last name", "Vale")?;
    robot.expect("Ann Vale")?.click("Play as Ann Vale")?;
    let sheet = sheet(&mut robot)?;
    let scores = sheet.abilities.map(|ability| ability.base);
    assert_eq!(scores[0], 11);
    assert!(scores[4] > 12, "{scores:?}");
    Ok(())
}

/// The feats take the place of the character, and give it back.
#[test]
fn the_feats_are_a_board() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    robot.click("Customise")?.expect("#light")?;
    robot.click("#section Feats")?;
    robot
        .expect("Needs something first")?
        .expect_gone("#light")?;
    robot.click("#section Skills")?;
    robot.expect("#light")?.expect("Class skills")?;
    Ok(())
}

#[test]
fn a_character_without_a_name_cannot_be_played() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    robot.click("Customise")?.click("Name")?;
    robot.fill("First name", "")?.fill("Last name", "")?;
    robot.expect("(no name yet)")?;
    // It would try for as long as it is patient, and nothing is on its way that could change this.
    let patience = std::mem::replace(&mut robot.patience, Duration::from_secs(1));
    assert!(robot.click("#play").is_err());
    robot.patience = patience;
    // The recommended name comes back with a key, once no field has the keyboard.
    robot.click("Recommended")?.expect_gone("(no name yet)")?;
    Ok(())
}

#[test]
fn going_back_keeps_what_was_chosen() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    robot.click("Customise")?.click("Name")?;
    robot.fill("First name", "Ann")?.fill("Last name", "Vale")?;
    robot.press("Escape")?;
    robot.expect("Play as Ann Vale")?.press("Right")?;
    robot.expect("Start as Rogue")?.press("Escape")?;
    robot.expect("Load")?.expect("New Game")?;
    Ok(())
}

#[test]
fn a_code_brings_a_character_back() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    robot.click("Customise")?.click("Name")?;
    robot.fill("First name", "Ann")?.fill("Last name", "Vale")?;
    robot.click("#code")?.click("Copy build code")?;
    robot.expect("#note")?;
    robot.fill("First name", "Ben")?.expect("Ben Vale")?;
    // What was copied is in the field already.
    robot.click("#code")?.click("Paste build code…")?;
    robot.click("Use code")?.expect("Code applied.")?;
    robot.expect("Ann Vale")?;
    robot.click("#code")?.click("Paste build code…")?;
    robot.fill("Build code", "nonsense")?.click("Use code")?;
    robot.expect("#code problem")?.press("Escape")?;
    robot.click("#code")?.click("Save as preset")?;
    robot.fill("First name", "Ben")?.expect("Ben Vale")?;
    robot.click("#code")?.click("Load  Ann Vale")?;
    robot.expect("Ann Vale")?;
    Ok(())
}

#[test]
fn with_a_gamepad_its_buttons_are_named_and_one_of_them_customises() -> Checked {
    let install = install()?;
    let mut robot = robot(&install)?;
    for text in ["Esc", "Left / Right", "Class", "Enter", "Start as Ranger"] {
        robot.expect(&format!("#keys > {text}"))?;
    }
    connect(&mut robot)?;
    tap(&mut robot, PadButton::DpadLeft)?;
    for text in [
        "B",
        "D-pad",
        "Class",
        "Y",
        "Customise",
        "Start",
        "Start as Guard",
    ] {
        robot.expect(&format!("#keys > {text}"))?;
    }
    tap(&mut robot, PadButton::North)?;
    robot.expect("Recommended build")?;
    assert!(!robot.sees("Q / E"), "a key is named");
    // The keys are back with the next one.
    robot.press("Tab")?.expect("Q / E")?;
    Ok(())
}

/// Not a check, but a way to look at the pages: `COTOROID_PICTURES=folder cargo test --test integration menu_creation:: -- --ignored`.
#[test]
#[ignore = "it writes files for someone to look at"]
fn pictures() -> Checked {
    let folder = std::path::PathBuf::from(std::env::var("COTOROID_PICTURES")?);
    let mut content = Content::people()?;
    content.size = Vec2::new(1280.0, 720.0);
    let install = Install::of(content)?;
    let mut robot = robot(&install)?;
    robot
        .wait(0.8)?
        .save_picture(folder.join("creation_classes.png"))?;
    robot.click("Customise")?.wait(0.8)?;
    for name in [
        "Appearance",
        "Abilities",
        "Skills",
        "Feats",
        "Name",
        "Summary",
    ] {
        robot
            .click(&format!("#section {name}"))?
            .wait(0.8)?
            .save_picture(folder.join(format!("creation_{}.png", name.to_lowercase())))?;
    }
    Ok(())
}
