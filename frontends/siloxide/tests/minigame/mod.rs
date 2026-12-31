// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays a race and a turret game, which are made by [`made`].

mod made;

use crate::common;
use cotoroid_protocol::MinigameView;
use cotoroid_siloxide::area::cast::Cast;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Page, Shown, shown};
use siloxide::input::{PadAxis, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    let play = robot.tree().resource_mut::<Play>();
    play.ok_or_else(|| "there is no game".into())
}

fn view(robot: &mut Robot) -> Result<MinigameView, BoxError> {
    let view = play(robot)?.stepper.minigame_view().cloned();
    view.ok_or_else(|| "no minigame is played".into())
}

/// Keep a picture, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration minigame::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        robot.save_picture(std::path::Path::new(&folder).join(format!("{name}.png")))?;
    }
    Ok(())
}

/// Larger, if someone wants to look.
fn sized(mut content: common::Content) -> common::Content {
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(960.0, 540.0);
    }
    content
}

/// Where the plate with the hull lies, in pixels of the picture. Its bar is coloured, and is no part of the game's picture.
fn plate(robot: &mut Robot) -> Option<Rect> {
    let tree = robot.tree();
    let rect = tree.rect(tree.find_anywhere(tree.root(), "hull")?)?;
    let scale = tree.ui_scale();
    Some(Rect {
        min: rect.min * scale,
        max: rect.max * scale,
    })
}

/// The middle of all that has one colour clearly more than the others, in shares of the picture.
fn find(
    robot: &mut Robot,
    channel: usize,
    from: [f32; 2],
    to: [f32; 2],
) -> Result<Option<Vec2>, BoxError> {
    let plate = plate(robot);
    let picture = robot.picture()?;
    let size = Vec2::new(picture.width as f32, picture.height as f32);
    let (mut sum, mut count) = (Vec2::ZERO, 0);
    for y in (from[1] * size.y) as u32..(to[1] * size.y) as u32 {
        for x in (from[0] * size.x) as u32..(to[0] * size.x) as u32 {
            let at = Vec2::new(x as f32, y as f32);
            if plate.is_some_and(|plate| at.cmpge(plate.min).all() && at.cmple(plate.max).all()) {
                continue;
            }
            let color = picture.pixel(x, y);
            let own = i32::from(color[channel]);
            let mut others = (0..3).filter(|other| *other != channel);
            if own > 60 && others.all(|other| own > 2 * i32::from(color[other])) {
                sum += Vec2::new(x as f32, y as f32);
                count += 1;
            }
        }
    }
    Ok((count > 4).then(|| sum / count as f32 / size))
}

const RED: usize = 0;
const GREEN: usize = 1;
const BLUE: usize = 2;
const ALL: ([f32; 2], [f32; 2]) = ([0.0, 0.0], [1.0, 1.0]);

#[test]
fn a_race_is_steered_and_its_instruments_are_in_front_of_the_camera() -> Checked {
    let content = sized(made::race()?);
    let mut robot = content.robot()?;
    robot
        .expect("#hull > Hull  100 / 100")?
        .expect("Speed-ups  1")?
        .wait(1.0)?;
    look(&mut robot, "race")?;
    let dial = find(&mut robot, RED, ALL.0, ALL.1)?.ok_or("there is no dial")?;
    // It is where the camera of the instruments has it: 1.5 to the left and 1.2 up, 3 ahead.
    let half = (65.0_f32 / 2.0).to_radians().tan() * 3.0;
    let place = Vec2::new(0.5 - 1.5 / half / 2.0 * 9.0 / 16.0, 0.5 - 1.2 / half / 2.0);
    assert!(dial.distance(place) < 0.03, "{dial} instead of {place}");
    // The clip of a digit has brought it, and the spare part beside the old picture is not seen.
    let digit = find(&mut robot, BLUE, [0.6, 0.0], [1.0, 0.3])?;
    assert!(digit.is_some());
    assert_eq!(find(&mut robot, GREEN, ALL.0, ALL.1)?, None);

    // The craft moves to the side at which one steers, and leans.
    let before = view(&mut robot)?.craft;
    robot.hold(Key::KeyD, true)?.wait(0.6)?;
    look(&mut robot, "race_right")?;
    robot.hold(Key::KeyD, false)?.wait(0.1)?;
    let after = view(&mut robot)?.craft;
    assert!(after.offset_micro[0] > before.offset_micro[0]);
    assert!(after.position.y_mm > before.position.y_mm);

    // The gamepad steers as well, back to the other side, and shifts the gear.
    let pad = PadId(0);
    let event = |robot: &mut Robot, event: InputEvent| -> Checked {
        robot.game().event(event);
        robot.wait(0.3)?;
        Ok(())
    };
    let name = "Pad".to_owned();
    event(&mut robot, InputEvent::PadConnected { pad, name })?;
    let axis = PadAxis::LeftX;
    let tilt = |value: f32| InputEvent::PadAxis { pad, axis, value };
    event(&mut robot, tilt(-0.8))?;
    // It still slides to the side for a while.
    robot.wait_until("the way back", |robot| {
        view(robot).is_ok_and(|view| view.craft.offset_micro[0] < after.offset_micro[0])
    })?;
    event(&mut robot, tilt(0.0))?;

    // The next gear.
    let button = PadButton::South;
    for pressed in [true, false] {
        event(
            &mut robot,
            InputEvent::PadButton {
                pad,
                button,
                pressed,
            },
        )?;
    }
    robot.expect("Speed-ups  2")?;
    // What moves the camera leaves the instruments where they are.
    robot.press("KeyW")?.wait(0.5)?;
    look(&mut robot, "race_shake")?;
    let shaken = find(&mut robot, RED, ALL.0, ALL.1)?.ok_or("there is no dial")?;
    assert!(shaken.distance(place) < 0.03, "{shaken} instead of {place}");

    // A race can be paused.
    robot.press("Escape")?.expect("Paused")?;
    let tick = view(&mut robot)?.clock_ticks;
    robot.wait(0.3)?;
    assert_eq!(view(&mut robot)?.clock_ticks, tick);
    robot.press("Escape")?.expect_gone("Paused")?.wait(0.3)?;
    assert!(view(&mut robot)?.clock_ticks > tick);
    Ok(())
}

#[test]
fn a_turret_is_aimed_and_fired_until_the_target_is_gone() -> Checked {
    let content = sized(made::turret()?);
    let mut robot = content.robot()?;
    robot.expect("#hull > Hull  100 / 100")?.wait(0.5)?;
    look(&mut robot, "turret")?;
    let target = find(&mut robot, RED, ALL.0, ALL.1)?.ok_or("there is no target")?;
    assert!((target.x - 0.5).abs() < 0.03, "{target}");
    let gun = find(&mut robot, BLUE, [0.0, 0.5], [1.0, 1.0])?.ok_or("there is no gun")?;

    robot.hover_at(Vec2::new(200.0, 100.0))?.wait(0.1)?;
    let before = view(&mut robot)?.craft.offset_micro[2];
    // The mouse turns the guns and the picture with them.
    robot.hover_at(Vec2::new(300.0, 100.0))?.wait(0.2)?;
    look(&mut robot, "turret_right")?;
    let turned = view(&mut robot)?.craft.offset_micro[2] - before;
    // A tenth of a degree for each unit, and there are more of those than pixels.
    let units = 100.0 / robot.tree().ui_scale();
    assert_eq!(turned, -(units * 100_000.0) as i64);
    let aside = find(&mut robot, RED, ALL.0, ALL.1)?.ok_or("there is no target")?;
    assert!(aside.x < target.x - 0.05, "{aside}");
    let turned = find(&mut robot, BLUE, [0.0, 0.5], [1.0, 1.0])?.ok_or("there is no gun")?;
    assert!(turned.distance(gun) < 0.02);
    robot.hover_at(Vec2::new(200.0, 100.0))?;
    let corner = |robot: &mut Robot| -> Result<u8, BoxError> {
        let picture = robot.picture()?;
        Ok(picture.pixel(picture.width - 5, 5)[RED])
    };
    // The first shot of the enemy may have hit by now. The next one takes its time.
    robot.expect("Hit  -10")?.expect_gone("Hit  -10")?;
    let dark = corner(&mut robot)?;
    let hull = view(&mut robot)?.craft.hit_points;
    while view(&mut robot)?.craft.hit_points == hull {
        robot.frame()?;
    }
    // Everything is red for a moment.
    let red = corner(&mut robot)?;
    assert!(red > dark + 40, "{red} after {dark}");
    look(&mut robot, "turret_hit")?;
    robot.wait(0.3)?;
    assert_eq!(corner(&mut robot)?, dark);

    robot.record_sound().hold(Key::Space, true)?.wait(0.4)?;
    let mut heard = robot.recorded_sound().into_iter().flatten();
    assert!(heard.any(|sample| sample.abs() > 0.05), "a shot is heard");
    look(&mut robot, "turret_fire")?;
    assert!(!view(&mut robot)?.bullets.is_empty());
    robot.wait_until("the end of the target", |robot| robot.sees("Fighter down"))?;
    robot.hold(Key::Space, false)?;
    robot.wait(0.15)?;
    look(&mut robot, "turret_explosion")?;
    robot.wait(1.8)?;
    look(&mut robot, "turret_after")?;
    assert_eq!(find(&mut robot, RED, [0.3, 0.2], [0.7, 0.8])?, None);

    // With the game that it belongs to, everything goes, and the people are back.
    let other = common::Content::new()?;
    let session = other.options().open()?;
    play(&mut robot)?.replace(session);
    // The cover over the loading is blue too, and how long it stays depends on the computer.
    robot
        .wait(0.5)?
        .wait_until("the end of the loading", |robot| {
            !cotoroid_siloxide::menu::loading::is_covering(robot.tree())
        })?
        .expect_gone("#hull")?;
    assert!(!play(&mut robot)?.stepper.minigame_open());
    // Below that are the panels of the main screen, which are blue.
    assert_eq!(find(&mut robot, BLUE, [0.0, 0.5], [1.0, 0.7])?, None);
    let tree = robot.tree();
    let cast = tree.resource::<Cast>().ok_or("nobody is there")?;
    let camera = tree
        .get::<Camera3d>(cast.camera)
        .ok_or("there is no camera")?;
    assert!(camera.0.far != 500.0);
    let player = cast.members.first().ok_or("there is no player")?.holder;
    assert!(tree.visible(player));
    Ok(())
}

#[test]
fn a_stick_turns_the_guns_of_a_turret() -> Checked {
    let content = sized(made::turret()?);
    let mut robot = content.robot()?;
    robot.expect("#hull > Hull  100 / 100")?.wait(0.5)?;
    let pad = PadId(0);
    let name = "Pad".to_owned();
    robot.game().event(InputEvent::PadConnected { pad, name });
    for (axis, place) in [(PadAxis::RightX, 2), (PadAxis::LeftY, 0)] {
        let before = view(&mut robot)?.craft.offset_micro;
        robot.game().event(InputEvent::PadAxis {
            pad,
            axis,
            value: 0.8,
        });
        robot.wait(0.3)?;
        robot.game().event(InputEvent::PadAxis {
            pad,
            axis,
            value: 0.0,
        });
        robot.wait(0.1)?;
        let after = view(&mut robot)?.craft.offset_micro;
        // To the right and down, as with the mouse.
        assert!(
            after[place] < before[place],
            "{axis:?}: {before:?} -> {after:?}"
        );
        robot.wait(0.2)?;
        assert_eq!(view(&mut robot)?.craft.offset_micro, after, "{axis:?}");
    }
    Ok(())
}

#[test]
fn a_gamepad_pauses_a_race_with_start_and_not_with_the_button_beside_the_gears() -> Checked {
    let content = made::race()?;
    let mut robot = content.robot()?;
    robot.expect("#hull > Hull  100 / 100")?.wait(0.5)?;
    let pad = PadId(0);
    let name = "Pad".to_owned();
    robot.game().event(InputEvent::PadConnected { pad, name });
    let tap = |robot: &mut Robot, button: PadButton| -> Checked {
        for pressed in [true, false] {
            robot.game().event(InputEvent::PadButton {
                pad,
                button,
                pressed,
            });
            robot.wait(0.1)?;
        }
        Ok(())
    };
    let tick = view(&mut robot)?.clock_ticks;
    tap(&mut robot, PadButton::East)?;
    assert!(!robot.sees("Paused"));
    assert!(view(&mut robot)?.clock_ticks > tick);
    tap(&mut robot, PadButton::Start)?;
    robot.expect("Paused")?;
    let tick = view(&mut robot)?.clock_ticks;
    robot.wait(0.3)?;
    assert_eq!(view(&mut robot)?.clock_ticks, tick);
    // In the menu it goes back, as everywhere.
    tap(&mut robot, PadButton::East)?;
    robot.expect_gone("Paused")?.wait(0.3)?;
    assert!(view(&mut robot)?.clock_ticks > tick);
    Ok(())
}

#[test]
fn whoever_does_not_want_to_play_is_not_made_to() -> Checked {
    let content = made::race()?;
    let mut robot = content.robot_after(|tree| {
        tree.set_setting("minigames.stand_in", true);
    })?;
    robot.wait(0.5)?;
    assert!(!play(&mut robot)?.stepper.minigame_open());
    Ok(())
}

#[test]
fn a_race_cannot_be_saved_from_the_pause_menu() -> Checked {
    let content = made::race()?;
    let mut robot = content.robot()?;
    robot.expect("#hull")?.press("Escape")?.expect("#pause")?;
    // The entry takes no click: whatever the robot says about that, the page stays.
    _ = robot.click("Save");
    robot.wait(0.3)?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Pause));
    Ok(())
}
