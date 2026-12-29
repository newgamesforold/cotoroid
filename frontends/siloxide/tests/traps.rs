// SPDX-License-Identifier: GPL-3.0-or-later
//! The mines that the party finds, played by a robot in the module of the core's own tests.

use crate::common;
use cotoroid_core::synthetic::WALL_MATERIAL;
use cotoroid_formats::gff::Value;
use cotoroid_frontend::stepper::TrapMarker;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::aim;
use cotoroid_siloxide::play::{Play, metres};
use cotoroid_siloxide::traps::Named;
use siloxide::input::MouseButton;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// The hall, where one walks into a mine that is easy to find.
fn mined() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    content.run_scripts()?;
    content.change("syn_t.utt", |trigger| {
        for (field, value) in [
            ("TrapFlag", 1),
            ("TrapType", 0),
            ("TrapDetectable", 1),
            ("TrapDetectDC", 0),
            ("TrapDisarmable", 1),
            ("TrapOneShot", 1),
        ] {
            trigger.push(field, Value::Byte(value));
        }
    })?;
    // Where the player sees it at once.
    content.change("syn_area.git", |area| {
        let triggers = area
            .fields
            .iter_mut()
            .find(|field| field.label == "TriggerList");
        let Some(Value::List(triggers)) = triggers.map(|field| &mut field.value) else {
            return;
        };
        for field in triggers.iter_mut().flat_map(|trigger| &mut trigger.fields) {
            match field.label.as_str() {
                "XPosition" => field.value = Value::Float(1.2),
                "YPosition" => field.value = Value::Float(1.5),
                _ => {}
            }
        }
    })?;
    Ok(content)
}

fn trap(robot: &mut Robot) -> Option<TrapMarker> {
    let play = robot.tree().resource::<Play>()?;
    play.stepper.detected_traps().first().cloned()
}

fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.05)?.save_picture(file)?;
    }
    Ok(())
}

#[test]
fn a_mine_that_was_found_glows_on_the_floor_and_tells_its_name() -> Checked {
    let content = mined()?;
    let mut robot = content.robot()?;
    robot.wait_until("the mine", |robot| trap(robot).is_some())?;
    robot.wait(0.1)?;
    assert!(robot.sees("found a mine."), "one is told");
    let trap = trap(&mut robot).ok_or("no mine")?;
    let camera = |robot: &mut Robot| robot.tree().resource::<View>().map(|view| view.camera);
    let camera = camera(&mut robot).ok_or("no view")?;
    let at = camera.project(metres(trap.center), content.size);
    let at = at.ok_or("the mine is behind the camera")?;
    let red = |robot: &mut Robot| -> Result<u8, BoxError> {
        let picture = robot.picture()?;
        let scale = picture.width as f32 / content.size.x;
        Ok(picture.pixel((at.x * scale) as u32, (at.y * scale) as u32)[0])
    };
    let marks = |robot: &mut Robot| {
        let tree = robot.tree();
        tree.find_anywhere(tree.root(), "trap")
            .filter(|mark| tree.visible(*mark))
    };
    assert!(marks(&mut robot).is_some());
    look(&mut robot, "trap_low")?;
    let mut seen = Vec::new();
    // Half a beat, wherever it is now.
    for _ in 0..8 {
        robot.wait(0.1)?;
        seen.push(red(&mut robot)?);
    }
    look(&mut robot, "trap_high")?;
    let (least, most) = (seen.iter().min(), seen.iter().max());
    assert!(
        least
            .zip(most)
            .is_some_and(|(least, most)| *most > least + 10),
        "{seen:?}"
    );

    // The mouse on it.
    let tree = robot.tree();
    assert!(tree.resource::<Named>().is_none());
    robot.hover_at(at)?.wait(0.1)?;
    let named = robot.tree().resource::<Named>().cloned();
    assert_eq!(named.map(|named| named.trap), Some(trap.entity));
    look(&mut robot, "trap_named")?;
    robot.click_at(MouseButton::Left, at)?.expect("Disarm")?;
    // Escape leaves only the menu.
    robot.press("Escape")?.expect_gone("Disarm")?.wait(0.1)?;
    assert!(!robot.sees("#pause"));

    // Below a page there is none.
    robot.press("Escape")?.wait(0.1)?;
    assert!(marks(&mut robot).is_none());
    assert!(robot.tree().resource::<Named>().is_none());
    Ok(())
}

#[test]
fn a_mine_can_be_disarmed_while_the_mouse_looks() -> Checked {
    disarm_with_mouse_look(&mined()?)?;
    Ok(())
}

#[test]
fn a_box_beside_a_mine_does_not_take_the_click() -> Checked {
    let content = mined()?;
    content.change("syn_area.git", |area| {
        let boxes = area
            .fields
            .iter_mut()
            .find(|field| field.label == "Placeable List");
        let Some(Value::List(boxes)) = boxes.map(|field| &mut field.value) else {
            return;
        };
        for field in boxes.iter_mut().flat_map(|one| &mut one.fields) {
            match field.label.as_str() {
                "X" => field.value = Value::Float(3.0),
                "Y" => field.value = Value::Float(3.0),
                _ => {}
            }
        }
    })?;
    // Something that one can click.
    content.change("syn_p.utp", |chest| {
        for (name, value) in [("Useable", 1), ("HasInventory", 1)] {
            chest.fields.retain(|field| field.label != name);
            chest.push(name, Value::Byte(value));
        }
    })?;
    disarm_with_mouse_look(&content)?;
    Ok(())
}

/// The walkmesh of a room has faces that nobody sees, such as above the slanting foot of a wall. The camera may be above them.
#[test]
fn what_nobody_sees_does_not_hide_the_floor() -> Checked {
    let content = mined()?;
    content.change_floor("syn_r0.wok", |floor| {
        let first = floor.vertices.len() as u32;
        let corners = [[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0]];
        // Above the leader, who still sees the mine.
        floor.vertices.extend(corners.map(|[x, y]| [x, y, 1.9]));
        for [one, other] in [[1, 2], [2, 3]] {
            floor.push_face([first, first + one, first + other], WALL_MATERIAL);
        }
    })?;
    let mut robot = disarm_with_mouse_look(&content)?;
    let view = robot.tree().resource::<View>().ok_or("no view")?;
    let eye = view.camera.transform.translation;
    assert!(eye.y > 2.0, "the camera is at {eye}");
    Ok(())
}

/// Look at the mine, click, and be offered to disarm it.
fn disarm_with_mouse_look(content: &common::Content) -> Result<Robot, BoxError> {
    let mut robot = content.robot()?;
    robot.wait_until("the mine", |robot| trap(robot).is_some())?;
    let center = metres(trap(&mut robot).ok_or("no mine")?.center);
    aim::allow(robot.tree(), true);
    // The mouse goes wherever the mine is, until that is the middle.
    let middle = content.size / 2.0;
    robot.wait_until("one looks at the mine", |robot| {
        let tree = robot.tree();
        let camera = tree.resource::<View>().map(|view| view.camera);
        let at = camera.and_then(|camera| camera.project(center, content.size));
        let off = at.map_or(Vec2::X * 100.0, |at| at - middle);
        aim::push(tree, off * 0.3, "controls.mouse_sensitivity");
        off.length() < 3.0 && aim::is_soft(tree)
    })?;
    // Its name is there as it is below the pointer.
    robot.wait(0.1)?;
    let named = robot.tree().resource::<Named>().is_some();
    let kind = aim::target(robot.tree()).map(|index| {
        let play = robot.tree().resource::<Play>();
        play.and_then(|play| play.stepper.entity_kind(index))
    });
    assert!(named, "it has no name, and the middle is on {kind:?}");
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    robot.expect("Disarm")?;
    look(&mut robot, "trap_menu")?;
    Ok(robot)
}
