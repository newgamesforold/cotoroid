// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the mods and the page about the installed game, with a mod and a game that these tests write.

use std::fs;

use crate::common::install::Install;
use cotoroid_siloxide::menu::title::{self, Page, Title};
use cotoroid_siloxide::settings;
use siloxide::app::Request;
use siloxide::input::{PadButton, PadId};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// The switch that has the applied mods used.
const USE: &str = "content.use_mods";

fn picture(robot: &mut Robot, name: &str) -> Checked {
    let Ok(folder) = std::env::var("COTOROID_PICTURES") else {
        return Ok(());
    };
    let file = std::path::Path::new(&folder).join(name);
    robot.wait(0.5)?.save_picture(file)?;
    Ok(())
}

/// The place of a word in the window, from the top.
fn height_of(robot: &mut Robot, name: &str) -> Result<f32, BoxError> {
    let node = robot.node(name)?;
    let rect = robot.tree().rect(node).ok_or("it is not shown")?;
    Ok(rect.min.y)
}

fn at_menu(robot: &mut Robot) -> bool {
    let tree = robot.tree();
    title::page(tree) == Some(Page::Menu) && title::is_armed(tree)
}

#[test]
fn a_gamepad_chooses_the_folder_of_the_mods_in_a_window_of_the_game() -> Checked {
    let install = Install::new()?;
    let mut robot = install.robot()?;
    robot.click("Mods")?.expect("CHOOSE YOUR MODS FOLDER")?;
    robot.wait(0.3)?;
    let choose = robot.node("Choose another folder...")?;
    robot.tree().grab_focus(choose);
    for pressed in [true, false] {
        robot.game().event(InputEvent::PadButton {
            pad: PadId(0),
            button: PadButton::South,
            pressed,
        });
        robot.frame()?.frame()?;
    }
    robot.expect("Choose the mods folder")?;
    let system = robot.game().system();
    let is_window = |request: &Request| matches!(request, Request::PickFolder(_));
    assert!(!system.requests().iter().any(is_window));
    Ok(())
}

#[test]
fn mods_are_ordered_and_applied() -> Checked {
    let install = Install::new()?;
    let mods = install.folder().join("mods");
    for (name, file) in [("001 First", "one.2da"), ("002 Second", "two.2da")] {
        let files = mods.join(name).join("Override");
        fs::create_dir_all(&files)?;
        fs::write(files.join(file), "2DA V2.0\n\n    label\n0   made\n")?;
        fs::write(mods.join(name).join("readme.txt"), "What it does.")?;
    }
    let mut robot = install.robot()?;
    robot.click("Mods")?.expect("CHOOSE YOUR MODS FOLDER")?;
    picture(&mut robot, "mods_folder.png")?;
    let system = robot.game().system();
    system.answer_path(&mods);
    robot.click("Choose another folder...")?;
    // The rows by their names, because the line about the progress names the mods too.
    robot.expect("#mod 001 First")?.expect("#mod 002 Second")?;
    robot.wait(1.5)?;
    picture(&mut robot, "mods_list.png")?;
    // The other way round.
    let before =
        height_of(&mut robot, "#mod 001 First")? < height_of(&mut robot, "#mod 002 Second")?;
    assert!(before);
    robot.click("Down: 001 First")?.wait(0.5)?;
    let after =
        height_of(&mut robot, "#mod 001 First")? > height_of(&mut robot, "#mod 002 Second")?;
    assert!(after, "it did not move");
    robot.click("#apply")?;
    // The page stays as long as the mods would not be played with.
    robot.wait_until("everything is applied", |robot| {
        robot.sees("Turn on Play with mods")
    })?;
    assert_eq!(title::page(robot.tree()), Some(Page::Mods));
    robot.click("Play with mods")?;
    assert!(settings::is_on(robot.tree(), USE));
    picture(&mut robot, "mods_applied.png")?;
    // Now applying them leads back to the menu.
    robot.click("#apply")?;
    robot.wait_until("the menu is back", at_menu)?;
    picture(&mut robot, "mods_back_at_menu.png")?;
    let title = robot.tree().resource::<Title>().ok_or("no title")?;
    assert_eq!(title.problem(), "");
    assert_eq!(title.notice(), "Mods applied.");
    // So do the button and the key.
    robot.click("Mods")?.wait(0.5)?.click("Back")?;
    robot.wait_until("the menu is back", at_menu)?;
    robot.click("Mods")?.wait(0.5)?.press("Escape")?;
    robot.wait_until("the menu is back", at_menu)?;
    Ok(())
}
