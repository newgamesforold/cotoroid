// SPDX-License-Identifier: GPL-3.0-or-later
//! Saves that the game makes by itself, and the pictures that saves carry.

use crate::common::Content;
use crate::common::Loads;
use crate::common::install::Install;
use cotoroid_protocol::{CoreEvent, Tick};
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::saving;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// The content asks for something in this frame.
#[derive(Debug)]
struct Asks(Option<CoreEvent>);

impl Behavior for Asks {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        if let Some(play) = tree.resource_mut::<Play>() {
            play.events.extend(self.0.take());
        }
        tree.free_later(node);
    }
}

fn ask(robot: &mut Robot, event: CoreEvent) -> Checked {
    let tree = robot.tree();
    let area = tree.find_anywhere(tree.root(), "area");
    let node = tree.spawn(area.ok_or("no area")?, "content");
    tree.attach(node, Asks(Some(event)));
    Ok(())
}

fn robot(install: &Install, autosave: bool) -> Result<Robot, BoxError> {
    let mut robot = install.robot_with(Options {
        autosave: Some(autosave),
        ..install.options()
    })?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    })?;
    Ok(robot)
}

fn names(robot: &mut Robot) -> Result<Vec<String>, BoxError> {
    let mut names: Vec<String> = saving::list(robot.tree())?
        .into_iter()
        .map(|save| save.name)
        .collect();
    names.sort();
    Ok(names)
}

#[test]
fn the_game_saves_by_itself_into_three_files() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install, true)?;
    assert!(names(&mut robot)?.is_empty(), "nothing has asked for one");
    for time in 1..=4_u32 {
        ask(&mut robot, CoreEvent::AutoSaveRequested { tick: Tick(1) })?;
        // One page over the world, and nothing is saved.
        robot.press("Escape")?.expect("Paused")?.wait(0.5)?;
        assert_eq!(names(&mut robot)?.len() as u32, (time - 1).min(3));
        robot.press("Escape")?.expect("Autosaved")?;
        let expected: Vec<_> = (1..=time.min(3))
            .map(|slot| format!("autosave {slot}"))
            .collect();
        // What was said last time may still be there.
        robot.wait_until("the save", |robot| {
            names(robot).is_ok_and(|names| names == expected)
        })?;
        robot.wait(1.0)?;
    }
    // It has a picture of the world.
    let first = saving::list(robot.tree())?.into_iter().next();
    let file = first.ok_or("no save")?.file;
    let picture = saving::picture(robot.tree(), &file).ok_or("no picture")?;
    let picture = siloxide::app::read_png(&picture)?;
    assert!(picture.width <= 320 && picture.height <= 180);
    assert!(
        picture.width == 320 || picture.height == 180,
        "{}",
        picture.width
    );
    let first = picture.pixel(0, 0);
    let is_plain = picture
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| *pixel == first);
    assert!(!is_plain, "there is something to see");
    Ok(())
}

#[test]
fn a_game_that_should_not_save_by_itself_does_not() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install, false)?;
    ask(&mut robot, CoreEvent::AutoSaveRequested { tick: Tick(1) })?;
    robot.wait(1.0)?;
    assert!(names(&mut robot)?.is_empty());
    Ok(())
}
