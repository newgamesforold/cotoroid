// SPDX-License-Identifier: GPL-3.0-or-later
//! Reporting a problem from the menu of the game. Nothing leaves the computer: the browser only gets an address, which the
//! tests look at.

use crate::common::Loads;
use std::fs;
use std::path::PathBuf;

use crate::common::Content;
use crate::common::install::Install;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::play::Play;
use siloxide::app::Request;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// Someone who plays and has opened the form.
fn robot(install: &Install) -> Result<Robot, BoxError> {
    let mut robot = install.robot()?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    })?;
    robot.press("Escape")?.click("Report a problem")?;
    robot.expect("Files to attach (optional)")?;
    Ok(robot)
}

fn picture(robot: &mut Robot, name: &str) -> Checked {
    let Ok(folder) = std::env::var("COTOROID_PICTURES") else {
        return Ok(());
    };
    let file = std::path::Path::new(&folder).join(name);
    robot.wait(0.5)?.save_picture(file)?;
    Ok(())
}

fn requests(robot: &mut Robot) -> Result<Vec<Request>, BoxError> {
    let system = robot.game().system();
    Ok(system.requests().to_vec())
}

/// All files under a folder.
fn files(folder: PathBuf) -> Result<Vec<PathBuf>, BoxError> {
    let (mut found, mut folders) = (Vec::new(), vec![folder]);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

#[test]
fn a_report_leads_to_the_page_for_issues() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install)?;
    robot.fill("#title", "The door is stuck")?;
    robot.fill("#what", "It does not open")?;
    picture(&mut robot, "report_form.png")?;
    // Nothing is attached, so there is nothing to write.
    let tree = robot.tree();
    let export = tree
        .find_anywhere(tree.root(), "export")
        .ok_or("no button")?;
    assert!(tree.control(export).is_some_and(|button| button.disabled));
    robot.click("Open the issue page")?;
    robot.expect("Open the issue page again")?;
    picture(&mut robot, "report_done.png")?;
    let opened = requests(&mut robot)?;
    let [Request::OpenAddress(address)] = opened.as_slice() else {
        return Err(format!("{opened:?}").into());
    };
    assert!(
        address.contains("door") && address.contains("not"),
        "{address}"
    );
    robot.click("Copy the issue text")?;
    let system = robot.game().system();
    let text = system.clipboard().text().unwrap_or_default();
    assert!(
        text.contains("[Something is wrong] The door is stuck"),
        "{text}"
    );
    assert!(text.contains("Module: "), "{text}");
    robot.click("Done")?.expect("Resume")?;
    Ok(())
}

#[test]
fn a_marked_picture_and_a_save_are_written() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install)?;
    robot.click("Mark up screenshot")?.expect("Pen")?;
    robot.drag_by("#marking", Vec2::new(60.0, 40.0))?;
    robot
        .click("Pen")?
        .drag_by("#marking", Vec2::new(-80.0, 50.0))?;
    // A click with the pen leaves a dot.
    robot.click("#marking")?;
    picture(&mut robot, "report_marks.png")?;
    robot.click("Undo")?;
    robot.click("Done")?.expect("Mark up screenshot (2)")?;
    robot.click("Attach a save of this moment")?;
    robot.click("#export")?.expect("Copy the details")?;
    let opened = requests(&mut robot)?;
    assert!(
        matches!(opened.as_slice(), [Request::ShowFile(_)]),
        "{opened:?}"
    );
    let written = files(install.folder().join("private"))?;
    assert_eq!(written.len(), 2, "{written:?}");
    let shot = written
        .iter()
        .find(|file| file.extension().is_some_and(|kind| kind == "png"));
    let shot = siloxide::app::read_png(&fs::read(shot.ok_or("no picture")?)?)?;
    let red = shot
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| **pixel == [255, 41, 31, 255]);
    assert!(red.count() > 100, "nothing is marked");
    // The game goes on as it was.
    robot.click("Done")?.click("Resume")?;
    Ok(())
}

/// The name and the bars of the player belong to what was seen, so a report shows them too.
#[test]
fn the_picture_shows_what_the_window_did() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    })?;
    let name = robot.wait(0.5)?.node("Unnamed")?;
    let name = robot.tree().rect(name).ok_or("it has no place")?;
    let scale = robot.tree().ui_scale();
    let seen = robot.game().picture()?;
    robot.press("Escape")?.click("Report a problem")?;
    robot.click("Attach a screenshot")?.click("#export")?;
    robot.expect("Copy the details")?;
    let written = files(install.folder().join("private"))?;
    let shot = written
        .iter()
        .find(|file| file.extension().is_some_and(|kind| kind == "png"));
    let shot = siloxide::app::read_png(&fs::read(shot.ok_or("no picture")?)?)?;
    assert_eq!([shot.width, shot.height], [seen.width, seen.height]);
    let (mut same, mut all) = (0, 0);
    let pixels = seen.rgba.as_chunks::<4>().0.iter();
    for (place, pair) in pixels.zip(shot.rgba.as_chunks::<4>().0).enumerate() {
        let (x, y) = (place as u32 % seen.width, place as u32 / seen.width);
        if name.contains(Vec2::new(x as f32, y as f32) / scale) {
            let is_close = pair.0.iter().zip(pair.1).all(|(a, b)| a.abs_diff(*b) < 12);
            (same, all) = (same + usize::from(is_close), all + 1);
        }
    }
    assert!(all > 0 && same * 10 > all * 9, "{same} of {all}");
    Ok(())
}
