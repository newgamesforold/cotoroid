// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing with a gamepad: its events come in as those of a real one do.

use crate::common::Content;
use crate::common::Loads;
use crate::common::install::Install;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{self, Page, Shown};
use siloxide::app::MouseMode;
use siloxide::input::{PadAxis, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

const PAD: PadId = PadId(0);

fn event(robot: &mut Robot, event: InputEvent) -> Checked {
    robot.game().event(event);
    robot.frame()?.frame()?;
    Ok(())
}

fn button(robot: &mut Robot, button: PadButton, pressed: bool) -> Checked {
    event(
        robot,
        InputEvent::PadButton {
            pad: PAD,
            button,
            pressed,
        },
    )
}

fn tap(robot: &mut Robot, which: PadButton) -> Checked {
    button(robot, which, true)?;
    button(robot, which, false)?;
    // What is pressed for it arrives a frame later.
    robot.wait(0.1)?;
    Ok(())
}

fn axis(robot: &mut Robot, axis: PadAxis, value: f32) -> Checked {
    event(
        robot,
        InputEvent::PadAxis {
            pad: PAD,
            axis,
            value,
        },
    )
}

fn connect(robot: &mut Robot) -> Checked {
    let name = "a gamepad".to_owned();
    event(robot, InputEvent::PadConnected { pad: PAD, name })
}

fn place(robot: &mut Robot) -> Result<Vec3, BoxError> {
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    Ok(play.position(play.focus().ok_or("nobody leads")?))
}

/// Where the camera looks, level with the ground.
fn sight(robot: &mut Robot) -> Result<Vec3, BoxError> {
    let view = robot.tree().resource::<View>().ok_or("no area")?;
    let way = view.camera.transform.transform_vector3(Vec3::NEG_Z);
    Ok(Vec3::new(way.x, 0.0, way.z).normalize())
}

fn picture(robot: &mut Robot, name: &str) -> Checked {
    let Ok(folder) = std::env::var("COTOROID_PICTURES") else {
        return Ok(());
    };
    let file = std::path::Path::new(&folder).join(name);
    robot.wait(0.5)?.save_picture(file)?;
    Ok(())
}

/// Someone who has begun a game with the gamepad.
fn robot(install: &Install) -> Result<Robot, BoxError> {
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    connect(&mut robot)?;
    tap(&mut robot, PadButton::South)?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    })?;
    robot.wait(0.5)?;
    Ok(robot)
}

#[test]
fn the_sticks_move_the_leader_and_the_camera() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install)?;
    let (from, ahead) = (place(&mut robot)?, sight(&mut robot)?);
    axis(&mut robot, PadAxis::LeftY, -1.0)?;
    robot.wait(0.7)?;
    axis(&mut robot, PadAxis::LeftY, 0.0)?;
    let ran = place(&mut robot)? - from;
    assert!(ran.dot(ahead) > 0.5, "{ran} is not along {ahead}");
    robot.wait(0.5)?;
    let still = place(&mut robot)?;
    robot.wait(0.5)?;
    assert!(place(&mut robot)?.distance(still) < 0.05, "it goes on");
    // To the right, which turns what is ahead clockwise as seen from above.
    axis(&mut robot, PadAxis::RightX, 1.0)?;
    robot.wait(0.5)?;
    axis(&mut robot, PadAxis::RightX, 0.0)?;
    let turned = ahead.cross(sight(&mut robot)?).y;
    assert!(turned < -0.05, "{turned}");
    Ok(())
}

#[test]
fn the_mouse_turns_the_camera_while_it_is_not_shown() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot_with(Options {
        mouse_look: None,
        ..install.options()
    })?;
    robot.click("New Game")?;
    let mode = |robot: &mut Robot| robot.game().window().mouse_mode();
    robot.wait_for_load("the game", |robot| mode(robot) == MouseMode::Captured)?;
    robot.hover_at(Vec2::new(500.0, 300.0))?.wait(0.6)?;
    let ahead = sight(&mut robot)?;
    picture(&mut robot, "aim.png")?;
    robot.hover_at(Vec2::new(600.0, 300.0))?.wait(0.2)?;
    let turned = ahead.cross(sight(&mut robot)?).y;
    assert!(turned.abs() > 0.1, "{turned}");
    // The pointer comes back when it is asked for, for a screen, and with the other way to play.
    robot.press("CapsLock")?.wait(0.1)?;
    assert_eq!(mode(&mut robot), MouseMode::Free);
    robot.press("CapsLock")?.wait(0.1)?;
    assert_eq!(mode(&mut robot), MouseMode::Captured);
    robot.press("Escape")?.expect("Paused")?.wait(0.1)?;
    assert_eq!(mode(&mut robot), MouseMode::Free);
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(mode(&mut robot), MouseMode::Captured);
    robot.press("F11")?.expect("Cursor controls")?;
    assert_eq!(mode(&mut robot), MouseMode::Free);
    Ok(())
}

#[test]
fn start_opens_the_pages_and_the_shoulders_turn_them() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install)?;
    let shows = |robot: &mut Robot, page| {
        let shown = ui::shown(robot.tree());
        assert_eq!(shown, Shown::Page(page));
    };
    tap(&mut robot, PadButton::Start)?;
    shows(&mut robot, Page::Inventory);
    picture(&mut robot, "pad_hub.png")?;
    tap(&mut robot, PadButton::RightShoulder)?;
    shows(&mut robot, Page::Character);
    // The strip says where one is, and which buttons turn the pages.
    robot.expect("#tab Character")?.expect("#top strip > LB")?;
    tap(&mut robot, PadButton::LeftShoulder)?;
    tap(&mut robot, PadButton::LeftShoulder)?;
    shows(&mut robot, Page::Settings);
    tap(&mut robot, PadButton::Start)?;
    assert_eq!(ui::shown(robot.tree()), Shown::World);
    // It comes back where it was left, and the right button closes it.
    tap(&mut robot, PadButton::Start)?;
    shows(&mut robot, Page::Settings);
    tap(&mut robot, PadButton::East)?;
    robot.expect("Paused")?;
    tap(&mut robot, PadButton::East)?;
    assert_eq!(ui::shown(robot.tree()), Shown::World);
    // Here it does not open the menu: it takes back an order.
    tap(&mut robot, PadButton::East)?;
    assert_eq!(ui::shown(robot.tree()), Shown::World);
    // The game is held with the button on the other side.
    tap(&mut robot, PadButton::Back)?;
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    assert!(play.stepper.tactical_pause());
    Ok(())
}

#[test]
fn a_page_begins_with_something_marked_for_the_gamepad() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = robot(&install)?;
    tap(&mut robot, PadButton::Start)?;
    for _ in 0..3 {
        robot.wait(0.2)?;
        let page = ui::shown(robot.tree());
        assert!(robot.tree().focused().is_some(), "nothing on {page:?}");
        tap(&mut robot, PadButton::RightShoulder)?;
    }
    // Not in the world, where the same button acts, and not for the mouse.
    tap(&mut robot, PadButton::Start)?;
    robot.wait(0.2)?;
    assert!(robot.tree().focused().is_none());
    robot.press("KeyC")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Character));
    assert!(robot.tree().focused().is_none());
    Ok(())
}

#[test]
fn the_title_is_left_and_entered_with_buttons() -> Checked {
    let install = Install::new()?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    connect(&mut robot)?;
    robot
        .click("Settings")?
        .expect("#section graphics")?
        .wait(0.3)?;
    robot.tree().release_focus();
    // An arrow finds something to begin with, and what has the focus is pressed.
    tap(&mut robot, PadButton::DpadDown)?;
    assert!(robot.tree().focused().is_some());
    tap(&mut robot, PadButton::East)?;
    robot.expect("New Game")?;
    Ok(())
}
