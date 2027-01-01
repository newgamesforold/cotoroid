// SPDX-License-Identifier: GPL-3.0-or-later
//! Escape, and the right button of a gamepad, close only what lies over a page; and the rows of the page for saving.

use crate::common::install::Install;
use crate::common::{Content, Loads};
use crate::common::{connect, tap};
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::saving;
use cotoroid_siloxide::ui::{self, Page, Shown};
use siloxide::input::{Key, PadButton};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn start(robot: &mut Robot) -> Checked {
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !cotoroid_siloxide::menu::loading::is_covering(tree)
    })?;
    robot.wait(0.5)?;
    Ok(())
}

/// The row of a save on the page with this name.
fn find_save(tree: &Tree, node: NodeId) -> Option<NodeId> {
    if tree.name(node).ends_with(".cotsav") {
        return Some(node);
    }
    let mut below = tree.children(node).iter();
    below.find_map(|child| find_save(tree, *child))
}

fn focus_save(robot: &mut Robot, page: &'static str) -> Checked {
    robot.tree().defer(move |tree| {
        let page = tree.find_anywhere(tree.root(), page).expect("the page");
        let row = find_save(tree, page).expect("the save");
        tree.grab_focus(row);
    });
    robot.wait(0.2)?;
    Ok(())
}

/// Close what is asked with Escape and with the gamepad, each time it is asked again. The page below stays.
fn closes_only_itself(
    robot: &mut Robot,
    page: &str,
    ask: impl Fn(&mut Robot) -> Checked,
) -> Checked {
    for by_pad in [false, true] {
        ask(robot)?;
        robot.wait(0.3)?;
        assert!(robot.tree().is_modal(), "nothing is asked on {page}");
        if by_pad {
            tap(robot, PadButton::East)?;
        } else {
            robot.press("Escape")?;
        }
        robot.wait(0.3)?;
        assert!(!robot.tree().is_modal(), "the question stays on {page}");
        let tree = robot.tree();
        let still = tree.find_anywhere(tree.root(), page);
        assert!(still.is_some(), "{page} is left (gamepad: {by_pad})");
    }
    Ok(())
}

fn key_on_the_row(robot: &mut Robot, page: &'static str, key: &str) -> Checked {
    focus_save(robot, page)?;
    robot.press(key)?;
    Ok(())
}

#[test]
fn escape_closes_only_a_question_about_a_save() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    start(&mut robot)?;
    connect(&mut robot)?;
    robot.press("F5")?.wait(0.5)?;
    robot.press("Escape")?.wait(0.3)?;
    robot.click("Save")?.wait(0.5)?;
    for key in ["F2", "Delete"] {
        closes_only_itself(&mut robot, "save page", |robot| {
            key_on_the_row(robot, "save page", key)
        })?;
    }
    closes_only_itself(&mut robot, "save page", |robot| {
        // The row gives its name to the field, where Enter saves.
        key_on_the_row(robot, "save page", "Enter")?;
        robot.tree().defer(|tree| {
            let field = tree.find_anywhere(tree.root(), "name").expect("the field");
            tree.grab_focus(field);
        });
        robot.wait(0.2)?.press("Enter")?;
        Ok(())
    })?;
    // With nothing asked it leaves the page, as always.
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Pause));

    robot.click("Load")?.wait(0.5)?;
    for key in ["F2", "Delete"] {
        closes_only_itself(&mut robot, "load page", |robot| {
            key_on_the_row(robot, "load page", key)
        })?;
    }
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Pause));
    Ok(())
}

#[test]
fn escape_closes_only_a_question_about_a_save_at_the_title() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    start(&mut robot)?;
    robot.press("F5")?.wait(0.5)?;
    drop(robot);
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    connect(&mut robot)?;
    robot.click("Load")?.wait(0.5)?;
    for key in ["F2", "Delete"] {
        closes_only_itself(&mut robot, "load page", |robot| {
            key_on_the_row(robot, "load page", key)
        })?;
    }
    // A short tap is down and up again within one frame.
    key_on_the_row(&mut robot, "load page", "F2")?;
    robot.wait(0.3)?;
    let escape = |pressed| InputEvent::Key {
        key: Key::Escape,
        logical: Some(Key::Escape),
        text: String::new(),
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    robot.game().event(escape(true));
    robot.game().event(escape(false));
    robot.wait(0.3)?;
    assert!(!robot.tree().is_modal());
    robot.expect("#load page")?;
    // With nothing asked it goes back to the menu.
    robot.press("Escape")?.wait(0.5)?;
    robot.expect_gone("#load page")?;
    Ok(())
}

#[test]
fn escape_only_stops_the_waiting_for_a_key_in_a_game() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    start(&mut robot)?;
    connect(&mut robot)?;
    robot.press("Escape")?.wait(0.3)?;
    robot.click("Settings")?.wait(0.3)?;
    robot.click("#section keys")?.wait(0.3)?;
    let wait_for_a_key = |robot: &mut Robot| -> Checked {
        robot.tree().defer(|tree| {
            let line = tree.find_anywhere(tree.root(), "keys_screens.open_journal");
            let line = line.expect("the line");
            let slot = tree.find_anywhere(line, "keyboard").expect("the slot");
            tree.grab_focus(slot);
        });
        robot.wait(0.2)?.press("Enter")?.wait(0.3)?;
        Ok(())
    };
    let settings = Shown::Page(Page::Settings);
    wait_for_a_key(&mut robot)?;
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), settings);
    // A key is awaited, so the gamepad does nothing, and the page stays.
    wait_for_a_key(&mut robot)?;
    tap(&mut robot, PadButton::East)?;
    robot.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), settings);
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), settings);
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Pause));
    Ok(())
}

#[test]
fn the_rows_of_the_page_for_saving_have_buttons_for_the_mouse() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    start(&mut robot)?;
    robot.press("F5")?.wait(0.5)?;
    robot.press("Escape")?.wait(0.3)?;
    robot.click("Save")?.wait(0.5)?;
    robot.click("#save page > Rename")?.wait(0.3)?;
    assert!(robot.tree().is_modal(), "no other name is asked for");
    robot.click("#dialog > Cancel")?.wait(0.3)?;
    robot.click("#save page > Delete")?.wait(0.3)?;
    robot.click("#dialog > Delete")?.wait(0.3)?;
    let tree = robot.tree();
    let page = tree.find_anywhere(tree.root(), "save page");
    let page = page.ok_or("the page is left")?;
    assert!(find_save(tree, page).is_none(), "the row is still there");
    Ok(())
}

#[test]
fn a_run_that_is_deleted_or_renamed_changes_in_the_list_at_once() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    start(&mut robot)?;
    robot.press("F5")?.wait(0.5)?;
    let save = saving::list(robot.tree())?.pop().ok_or("no save")?;
    drop(robot);
    // Three more runs, so that the list of runs stays when one of them is gone.
    let mut folders = vec![install.saves()];
    let mut own = None;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() && path.ends_with(&save.run) {
                own = Some(path);
            } else if path.is_dir() {
                folders.push(path);
            }
        }
    }
    let own = own.ok_or("no folder of the run")?;
    for name in ["Ana", "Bo", "Cy"] {
        let copy = own.with_file_name(name);
        std::fs::create_dir(&copy)?;
        for entry in std::fs::read_dir(&own)? {
            let entry = entry?;
            std::fs::copy(entry.path(), copy.join(entry.file_name()))?;
        }
    }

    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    robot.click("Load")?.wait(0.5)?;
    let focus = |robot: &mut Robot, name: &str| -> Checked {
        let tree = robot.tree();
        let row = tree.find_anywhere(tree.root(), name).ok_or("no row")?;
        tree.grab_focus(row);
        Ok(())
    };
    focus(&mut robot, "run Bo")?;
    robot.press("Delete")?.wait(0.3)?;
    robot.click("#dialog > Delete")?.wait(0.3)?;
    robot.expect_gone("#run Bo")?;
    robot.expect("#run Ana")?.expect("#run Cy")?;
    let tree = robot.tree();
    let focused = tree.focused().map(|node| tree.name(node).to_owned());
    let is_run = focused.is_some_and(|name| name.starts_with("run "));
    assert!(is_run, "the keys and the gamepad have lost their place");

    focus(&mut robot, "run Cy")?;
    robot.press("F2")?.wait(0.3)?;
    robot.type_text("Dee")?.press("Enter")?.wait(0.3)?;
    robot.expect_gone("#run Cy")?.expect("#run Dee")?;
    Ok(())
}
