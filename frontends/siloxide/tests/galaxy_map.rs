// SPDX-License-Identifier: GPL-3.0-or-later
//! The galaxy map's jump between the stars, and the Star Forge that is built in code.

use crate::common;
use crate::galaxy_fixture;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::galaxy::{Jump, star_forge, watch};
use cotoroid_siloxide::ui::{Shown, shown};
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::Mesh3d;

type Checked = Result<(), BoxError>;

fn robot(planets: Option<Vec<u8>>) -> Result<(common::Content, Robot), BoxError> {
    let mut module = galaxy_fixture::module();
    if let Some(planets) = planets {
        module.file("planetary.2da", planets);
    }
    let mut content = common::Content::seen(module.files(), &common::hall::pictures())?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    robot.expect("#galaxy map")?;
    Ok((content, robot))
}

/// Keep a picture, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration galaxy_map::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.save_picture(file)?;
    }
    Ok(())
}

fn jump(tree: &Tree) -> Option<(NodeId, f32)> {
    tree.iter::<Jump>()
        .map(|(node, jump)| (node, jump.0))
        .next()
}

/// The last answer the core gave to any command.
fn last_answer(robot: &mut Robot) -> String {
    let play = robot.tree().resource::<Play>().expect("a game");
    format!("{:?}", play.stepper.last_result())
}

fn begin_jump(robot: &mut Robot) -> Checked {
    robot.click("#travel")?;
    robot.wait_until("the jump", |robot| jump(robot.tree()).is_some())?;
    Ok(())
}

#[test]
fn a_pick_jumps_between_the_stars_and_the_page_is_gone_after() -> Checked {
    let (_content, mut robot) = robot(None)?;
    robot.wait(0.5)?;
    begin_jump(&mut robot)?;
    // The core has decided already: the game is on, and only the picture of the page is left.
    assert_eq!(shown(robot.tree()), Shown::World);
    robot.expect_gone("#galaxy map")?;
    let (page, first) = jump(robot.tree()).ok_or("no jump")?;
    assert!(first > 0.9, "{first}");
    look(&mut robot, "jump 1")?;
    for (name, part) in [("jump 2", 0.7), ("jump 3", 0.45), ("jump 4", 0.2)] {
        robot.wait_until("further on", |robot| {
            jump(robot.tree()).is_none_or(|(_, left)| left <= part)
        })?;
        let (_, left) = jump(robot.tree()).ok_or("the jump was over too soon")?;
        let tint = robot.tree().control(page).ok_or("no page")?.tint;
        assert_eq!(tint.a, (left * 255.0).round() as u8);
        look(&mut robot, name)?;
    }
    robot.wait(0.3)?;
    assert!(jump(robot.tree()).is_none());
    assert!(!robot.tree().contains(page));
    Ok(())
}

#[test]
fn the_jump_takes_about_as_long_as_in_the_other_frontend() -> Checked {
    let (_content, mut robot) = robot(None)?;
    begin_jump(&mut robot)?;
    robot.wait(0.4)?;
    assert!(jump(robot.tree()).is_some());
    robot.wait(0.25)?;
    assert!(jump(robot.tree()).is_none());
    Ok(())
}

#[test]
fn nothing_on_the_page_answers_during_the_jump() -> Checked {
    let (_content, mut robot) = robot(None)?;
    begin_jump(&mut robot)?;
    let (page, _) = jump(robot.tree()).ok_or("no jump")?;
    let tree = robot.tree();
    let children = tree.children(page).to_vec();
    assert!(!children.is_empty());
    for child in children {
        assert!(
            tree.control(child)
                .is_some_and(|control| control.untouchable)
        );
    }
    let focus = tree.focused();
    assert!(focus.is_none_or(|focus| !tree.ancestors(focus).any(|above| above == page)));
    let before = last_answer(&mut robot);
    robot.press("Enter")?.wait(0.1)?;
    assert_eq!(last_answer(&mut robot), before);
    Ok(())
}

#[test]
fn a_map_that_is_cancelled_just_closes() -> Checked {
    let (_content, mut robot) = robot(None)?;
    robot.click("Cancel")?;
    // Every frame until it is gone, and a while after.
    for _ in 0..60 {
        robot.frame()?;
        assert!(jump(robot.tree()).is_none());
    }
    robot
        .expect_gone("#galaxy map")?
        .expect_gone("#galaxy jump")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}

#[test]
fn nothing_is_left_of_the_jump_once_an_area_is_being_read() -> Checked {
    let (_content, mut robot) = robot(None)?;
    begin_jump(&mut robot)?;
    let (page, _) = jump(robot.tree()).ok_or("no jump")?;
    let tree = robot.tree();
    tree.resource_mut::<View>().ok_or("no view")?.ready = false;
    let interface = tree.parent(page).ok_or("the page is nowhere")?;
    watch(tree, interface, 0.01);
    assert!(!tree.contains(page) && jump(tree).is_none());
    Ok(())
}

/// The fixture's planets, where the one that is proposed is the station.
fn with_the_station() -> Result<Vec<u8>, BoxError> {
    let columns = ["label", "name", "description", "icon", "model", "guitag"];
    let mut planets = TwoDa::new(columns.map(str::to_owned).to_vec());
    for (label, ..) in galaxy_fixture::ROWS {
        let icon = (label == "Alpha").then(|| star_forge::ICON.to_owned());
        planets.push_row(vec![Some(label.to_owned()), None, None, icon, None, None]);
    }
    Ok(planets.to_binary()?)
}

#[test]
fn the_star_forge_gets_its_model() -> Checked {
    let (_content, mut robot) = robot(Some(with_the_station()?))?;
    let stations = |tree: &Tree| {
        let nodes = tree.descendants(tree.root());
        nodes
            .into_iter()
            .filter(|node| tree.name(*node) == "station" && tree.get::<Mesh3d>(*node).is_some())
            .collect::<Vec<_>>()
    };
    // On the chart, and large on the card.
    robot.wait_until("the station", move |robot| {
        stations(robot.tree()).len() == 2
    })?;
    robot.wait(0.5)?;
    look(&mut robot, "star forge")?;
    robot.wait(5.0)?;
    look(&mut robot, "star forge turned")?;
    let tree = robot.tree();
    for station in stations(tree) {
        assert_eq!(
            tree.global_transform(station)
                .to_scale_rotation_translation()
                .0,
            star_forge::placed(star_forge::HEIGHT).scale
        );
    }
    Ok(())
}
