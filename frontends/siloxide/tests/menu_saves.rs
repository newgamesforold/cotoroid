// SPDX-License-Identifier: GPL-3.0-or-later
//! Saves that the game makes by itself, and the pictures that saves carry.

use crate::common::Content;
use crate::common::Loads;
use crate::common::install::Install;
use cotoroid_protocol::{CoreEvent, Tick};
use cotoroid_save::native::{NativeHeader, NativeSave};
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

#[test]
fn a_lost_game_goes_back_to_the_save_that_was_loaded_though_there_is_a_newer_one() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install, false)?;
    saving::save(robot.tree(), "older")?;
    // Time passes, so that the two are not the same world.
    robot.wait(1.5)?;
    saving::save(robot.tree(), "newer")?;
    let current = |robot: &mut Robot| -> Result<Vec<String>, BoxError> {
        let saves = saving::list(robot.tree())?.into_iter();
        Ok(saves
            .filter(|save| save.is_current)
            .map(|save| save.name)
            .collect())
    };
    assert_eq!(current(&mut robot)?, ["newer"]);
    let older = saving::list(robot.tree())?
        .into_iter()
        .find(|save| save.name == "older")
        .ok_or("no save")?;
    loading::load(robot.tree(), &older.file);
    robot.wait_for_load("the older save", |robot| {
        !loading::is_covering(robot.tree()) && current(robot).is_ok_and(|names| names == ["older"])
    })?;
    let over = cotoroid_siloxide::ui::saves::over(robot.tree());
    let root = robot.tree().root();
    robot.tree().add(root, over);
    robot.expect("Load last save")?.expect("older")?;
    Ok(())
}

/// Change what the header of every save says.
fn change_headers(install: &Install, change: impl Fn(&mut NativeHeader)) -> Checked {
    let mut folders = vec![install.saves()];
    let mut found = false;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ending| ending == "cotsav") {
                let mut save = NativeSave::read(&path)?;
                change(&mut save.header);
                save.write(&path)?;
                found = true;
            }
        }
    }
    assert!(found, "no save");
    Ok(())
}

/// The save that a tool or another installation made: its header names other content than what is played.
fn save_of_other_content(install: &Install, robot: &mut Robot) -> Result<String, BoxError> {
    robot.press("F5")?;
    robot.wait_until("the save", |robot| {
        names(robot).is_ok_and(|names| !names.is_empty())
    })?;
    let save = saving::list(robot.tree())?
        .into_iter()
        .next()
        .ok_or("no save")?;
    change_headers(install, |header| header.profile = "k1-patched".to_owned())?;
    Ok(save.file)
}

#[test]
fn the_world_waits_while_a_save_of_other_content_is_checked() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install, false)?;
    let file = save_of_other_content(&install, &mut robot)?;
    robot.wait(0.5)?;
    let held = |robot: &mut Robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.clock_is_held())
    };
    assert!(!held(&mut robot));
    loading::load(robot.tree(), &file);
    assert!(
        robot.tree().resource::<saving::Checking>().is_some(),
        "not checked"
    );
    assert!(held(&mut robot), "the world goes on behind the cover");
    // Given up, and the game goes on.
    robot.press("Escape")?;
    assert!(robot.tree().resource::<saving::Checking>().is_none());
    assert!(!held(&mut robot), "the world is left held");
    Ok(())
}

#[test]
fn a_save_in_an_area_that_the_content_lacks_asks_what_to_do() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install, false)?;
    let file = save_of_other_content(&install, &mut robot)?;
    change_headers(&install, |header| header.module = "gone".to_owned())?;
    loading::load(robot.tree(), &file);
    robot.wait_until("the question", |robot| robot.tree().is_modal())?;
    robot.expect("Other content")?;
    robot.press("Escape")?;
    Ok(())
}

/// Where the parts of the page for loading are that do not depend on which save is pointed at.
fn layout(tree: &Tree) -> Result<Vec<Rect>, BoxError> {
    let page = tree
        .find_anywhere(tree.root(), "load page")
        .ok_or("no page")?;
    let button = tree.find_anywhere(page, "load").ok_or("no button")?;
    let search = tree.find_anywhere(page, "search").ok_or("no search")?;
    let mut nodes = vec![button, search];
    let below = tree.descendants(page).into_iter();
    nodes.extend(below.filter(|node| tree.name(*node).ends_with(".cotsav")));
    let rects = nodes.into_iter().map(|node| tree.rect(node));
    rects
        .map(|rect| rect.ok_or_else(|| "it has no place".into()))
        .collect()
}

#[test]
fn pointing_at_another_save_moves_nothing_on_the_page() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install, false)?;
    for name in ["one", "two"] {
        saving::save(robot.tree(), name)?;
    }
    drop(robot);
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    robot.click("Load")?.wait(0.5)?;
    let before = layout(robot.tree())?;
    assert_eq!(before.len(), 4, "two saves");
    let tree = robot.tree();
    let below = tree.descendants(tree.root()).into_iter();
    let rows: Vec<_> = below
        .filter(|node| tree.name(*node).ends_with(".cotsav"))
        .collect();
    // The interface is laid out larger than the window of these tests.
    let scale = robot.picture()?.width as f32 / robot.tree().ui_size().x;
    for row in [3, 2, 3] {
        robot.hover_at(before[row].center() * scale)?;
        for frame in 0..5 {
            assert_eq!(layout(robot.tree())?, before, "row {row}, frame {frame}");
            robot.frame()?;
        }
        let tree = robot.tree();
        let name = tree.name(rows[row - 2]).to_owned();
        let name = name
            .trim_start_matches("Unnamed/")
            .trim_end_matches(".cotsav");
        let about = tree
            .find_anywhere(tree.root(), "about")
            .ok_or("no details")?;
        let shown = tree.get::<Label>(about).map(|label| label.text.clone());
        assert_eq!(
            shown.as_deref(),
            Some(name),
            "the mouse did not reach the row"
        );
    }
    Ok(())
}
