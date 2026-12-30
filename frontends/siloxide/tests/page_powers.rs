// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the powers: what is left of the Force, why a power cannot be used, the ways to attack and the skills, and
//! that what is meant for someone waits until one has said for whom.

use cotoroid_formats::gff::Value;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{AttackMode, EntityKind};
use cotoroid_siloxide::menu::aim;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::hud::commands::Use;
use cotoroid_siloxide::ui::hud::fight::Fight;
use cotoroid_siloxide::ui::{Shown, shown};
use siloxide::app::MouseMode;
use siloxide::input::{PadAxis, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::common;
use crate::interact_common;
use crate::use_common;

type Checked = Result<(), BoxError>;

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

fn armed(robot: &mut Robot) -> Option<Use> {
    let fight = robot.tree().resource::<Fight>()?;
    fight.armed.as_ref().map(|armed| armed.what)
}

/// Someone who knows a power against enemies, and one for which a lightsaber is needed.
fn page() -> Result<(common::Content, Robot, i32), BoxError> {
    let mut module = use_common::module();
    let mut spells = TwoDa::parse(&use_common::spells_2da())?;
    spells.columns.push("requireitemmask".to_owned());
    for row in &mut spells.rows {
        row.cells.push(None);
    }
    let mut toss = spells.rows[use_common::ZAP as usize].cells.clone();
    let columns = spells.columns.len();
    toss[0] = Some("Toss".to_owned());
    toss[columns - 1] = Some("64".to_owned());
    let toss_row = i32::try_from(spells.rows.len())?;
    spells.push_row(toss);
    module.file("spells.2da", spells.to_binary()?);
    let mut content = common::Content::furnished(module.files(), Some("beta:2"), &[])?;
    content.powers = vec![use_common::ZAP.to_string(), toss_row.to_string()];
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    // There are no pictures for the icons.
    content.allowed.push("icon");
    let mut robot = content.robot()?;
    let stepper = &mut play(&mut robot)?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    // Flurry.
    stepper.world.grant_test_feats(leader, &[11]);
    robot.wait(0.3)?;
    robot.press("KeyK")?.expect("#abilities")?;
    Ok((content, robot, toss_row))
}

#[test]
fn the_page_tells_of_the_force_and_why_a_power_cannot_be_used() -> Checked {
    let (_content, mut robot, _) = page()?;
    robot
        .expect("Force 40 / 40")?
        .expect("Needs a lightsaber")?
        .expect("Flurry (rank 1)")?
        .expect("Computer Use")?;
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join("powers.png");
        robot.wait(0.1)?.save_picture(file)?;
    }
    Ok(())
}

#[test]
fn a_power_against_enemies_waits_for_its_target() -> Checked {
    let (_content, mut robot, _) = page()?;
    robot.click("Zap")?.expect_gone("#abilities")?.wait(0.2)?;
    assert_eq!(shown(robot.tree()), Shown::World);
    assert_eq!(armed(&mut robot), Some(Use::Power(use_common::ZAP)));
    robot.expect("Click a target for Zap")?;
    Ok(())
}

#[test]
fn ways_to_attack_and_skills_wait_for_their_target_too() -> Checked {
    let (_content, mut robot, _) = page()?;
    robot
        .click("Flurry (rank 1)")?
        .expect_gone("#abilities")?
        .wait(0.2)?;
    assert_eq!(armed(&mut robot), Some(Use::Mode(AttackMode::Flurry)));
    robot
        .press("Escape")?
        .press("KeyK")?
        .click("Computer Use")?
        .wait(0.2)?;
    assert_eq!(armed(&mut robot), Some(Use::Skill(0)));
    Ok(())
}

/// A locked door beside the player and nobody else near, and Computer Use waiting for what it is meant for.
fn before_a_door() -> Result<(common::Content, Robot, usize), BoxError> {
    let mut module = use_common::module();
    use_common::locked_door(&mut module);
    module.set("syn_d.utd", "OpenLockDC", Value::Byte(1));
    interact_common::move_object(&mut module, "Creature List", 0, 11.0, 5.0);
    interact_common::move_object(&mut module, "Door List", 0, 2.5, 1.0);
    interact_common::move_object(&mut module, "Placeable List", 0, 9.0, 1.0);
    let mut content = common::Content::furnished(module.files(), Some("beta:2"), &[])?;
    content.allowed.push("icon");
    let mut robot = content.robot()?;
    robot.patience = std::time::Duration::from_secs(20);
    let stepper = &play(&mut robot)?.stepper;
    let is_door = |index: &usize| stepper.entity_kind(*index) == Some(EntityKind::Door);
    let door = (0..stepper.entity_count()).find(is_door);
    let door = door.ok_or("no door")?;
    robot
        .press("KeyK")?
        .click("Computer Use")?
        .expect_gone("#abilities")?;
    Ok((content, robot, door))
}

#[test]
fn a_skill_is_used_with_the_keyboard_on_what_one_looks_at() -> Checked {
    let (_content, mut robot, door) = before_a_door()?;
    aim::allow(robot.tree(), true);
    robot.wait_until("the mouse looks", |robot| {
        robot.game().window().mouse_mode() == MouseMode::Captured
    })?;
    robot
        .hold(Key::KeyE, true)?
        .wait_until("it is in the middle", |robot| {
            aim::target(robot.tree()) == Some(door)
        })?;
    robot.hold(Key::KeyE, false)?.wait(0.1)?;
    assert_eq!(armed(&mut robot), Some(Use::Skill(0)));
    robot.press("Enter")?.wait(0.2)?;
    assert_eq!(armed(&mut robot), None);
    Ok(())
}

#[test]
fn a_skill_is_used_with_the_gamepad_on_what_one_stands_before() -> Checked {
    let (_content, mut robot, door) = before_a_door()?;
    let pad = PadId(0);
    let name = "a gamepad".to_owned();
    robot.game().event(InputEvent::PadConnected { pad, name });
    let tilt = |value| InputEvent::PadAxis {
        pad,
        axis: PadAxis::RightX,
        value,
    };
    robot.game().event(tilt(1.0));
    robot.wait_until("it is in the middle", |robot| {
        aim::target(robot.tree()) == Some(door)
    })?;
    robot.game().event(tilt(0.0));
    robot.wait(0.1)?;
    assert_eq!(armed(&mut robot), Some(Use::Skill(0)));
    let button = PadButton::West;
    for pressed in [true, false] {
        robot.game().event(InputEvent::PadButton {
            pad,
            button,
            pressed,
        });
        robot.frame()?.frame()?;
    }
    robot.wait(0.2)?;
    assert_eq!(armed(&mut robot), None);
    Ok(())
}
