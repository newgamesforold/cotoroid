// SPDX-License-Identifier: GPL-3.0-or-later
//! What is behind the menu: the scene of the game, or the place of the last save.

use crate::common::Content;
use crate::common::Loads;
use crate::common::install::Install;
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::saving;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// How much of the left part of the window, where nothing of the menu is, is not black.
fn seen(robot: &mut Robot, name: &str) -> Result<f32, BoxError> {
    let picture = robot.picture()?;
    if let Ok(folder) = std::env::var("COTOROID_PICTURES") {
        robot.save_picture(std::path::Path::new(&folder).join(name))?;
    }
    let (width, height) = (picture.width * 2 / 5, picture.height * 4 / 5);
    let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let lit = places.filter(|(x, y)| {
        let pixel = picture.pixel(*x, *y);
        pixel[..3].iter().any(|part| *part > 24)
    });
    Ok(lit.count() as f32 / (width * height) as f32)
}

fn at_title(robot: &mut Robot) -> Result<&mut Robot, BoxError> {
    robot.expect("New Game")?;
    Ok(robot.wait_for_load("something behind the menu", |robot| {
        let tree = robot.tree();
        tree.resource::<cotoroid_siloxide::menu::title::Title>()
            .is_some_and(|title| title.has_world())
    })?)
}

#[test]
fn the_scene_of_the_menu_is_behind_it() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.wait(1.0)?;
    let share = seen(&mut robot, "backdrop_scene.png")?;
    assert!((0.02..0.5).contains(&share), "{share}");
    Ok(())
}

#[test]
fn the_place_of_the_last_save_is_behind_the_menu() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let table = install.folder().join("shots.json");
    let shot = serde_json::json!({
        "module": SYNTHETIC_MODULE, "covers": [], "eye": [3.0, 1.6, -0.6], "subject": [3.0, 1.0, -6.0],
    });
    std::fs::write(&table, serde_json::json!({ "shots": [shot] }).to_string())?;
    let options = || Options {
        title_shots: Some(table.clone()),
        ..install.options()
    };
    let mut robot = install.robot_with(options())?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    })?;
    saving::save(robot.tree(), "one")?;
    let mut robot = install.robot_with(options())?;
    at_title(&mut robot)?.expect("Continue")?.wait(1.0)?;
    let share = seen(&mut robot, "backdrop_place.png")?;
    assert!(share > 0.8, "{share}");
    Ok(())
}
