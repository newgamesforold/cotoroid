// SPDX-License-Identifier: GPL-3.0-or-later
//! What the leader does with the things in the pack and with a skill, without an enemy: laying a mine and sneaking.

use crate::common;
use crate::interact_common::move_object;
use crate::items_common;
use crate::scripts_common::NSS;
use crate::use_common;
use cotoroid_core::ItemProp;
use cotoroid_core::items::slots;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_protocol::ItemId;
use cotoroid_siloxide::play::Play;
use siloxide::input::{PadAxis, PadId};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// The processor draws, so the picture is large only where a page has to fit.
const SMALL: Vec2 = Vec2::new(480.0, 270.0);
const LARGE: Vec2 = Vec2::new(1280.0, 720.0);
const PAD: PadId = PadId(0);
/// The rows of the skills that the module's tables have here.
const STEALTH: i32 = 2;
const DEMOLITIONS: i32 = 3;
const KIT: i32 = 58;
/// The property that says which trap a kit is, and the one that casts something.
const TRAP: i32 = 46;

/// Skills that everyone can learn, in the game's order as far as it is needed here.
fn skills() -> Result<Vec<u8>, BoxError> {
    let columns = [
        "label",
        "untrained",
        "keyability",
        "armorcheckpenalty",
        "allclassescanuse",
        "droidcanuse",
        "npccanuse",
    ];
    let rows = ["Computer", "Security", "Stealth", "Demolitions"]
        .map(|name| [name, "0", "DEX", "0", "1", "1", "1"]);
    let rows: Vec<&[&str]> = rows.iter().map(|row| &row[..]).collect();
    Ok(cotoroid_rules::testing::table(&columns, &rows).to_binary()?)
}

/// One kind of mine, which nobody who is trained fails to lay.
fn traps() -> Result<Vec<u8>, BoxError> {
    let columns = ["label", "setdc", "detectdcmod", "disarmdcmod"];
    Ok(cotoroid_rules::testing::table(&columns, &[&["Mine", "5", "5", "5"]]).to_binary()?)
}

/// The hall, where the only other one is far away, and a leader who knows how to lay mines and to sneak.
fn alone(size: Vec2) -> Result<(common::Content, Robot), BoxError> {
    let mut module = use_common::module();
    move_object(&mut module, "Creature List", 0, 40.0, 40.0);
    // The game's own rows, which the interface asks for by their numbers.
    let script = String::from_utf8(NSS.to_vec())?
        .replace("int SKILL_STEALTH = 4;", "int SKILL_STEALTH = 2;")
        .replace("int SKILL_REPAIR = 2;", "int SKILL_REPAIR = 4;");
    module.file("nwscript.nss", script.into_bytes());
    module.file("skills.2da", skills()?);
    module.file("traps.2da", traps()?);
    let mut bases = items_common::baseitems_table();
    let mut unit = vec![None; bases.column_count()];
    unit[0] = Some("stealth_unit".to_owned());
    unit[1] = Some("0x400".to_owned());
    bases.push_row(unit);
    module.file("baseitems.2da", bases.to_binary()?);
    let mut content = common::Content::furnished(module.files(), Some("beta:2"), &[])?;
    content.skills = vec![format!("{STEALTH}:4"), format!("{DEMOLITIONS}:20")];
    content.size = size;
    let mut robot = content.robot()?;
    robot.game().delta = 0.05;
    Ok((content, robot))
}

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    let play = robot.tree().resource_mut::<Play>();
    play.ok_or_else(|| "there is no game".into())
}

/// Give the leader something that the module has no file for.
fn give(
    robot: &mut Robot,
    base_item: i32,
    props: Vec<ItemProp>,
    worn: Option<u8>,
) -> Result<ItemId, BoxError> {
    let play = play(robot)?;
    let owner = play.stepper.leader_id().ok_or("nobody leads")?;
    let item = Item {
        template: None,
        tag: "SYN_THING".into(),
        base_item,
        stack_size: if worn.is_some() { 1 } else { 2 },
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: props.len() as u32,
        props,
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: worn.map_or(ItemLocation::Inventory(owner), |slot| {
            ItemLocation::Equipped { owner, slot }
        }),
    };
    let item = play.stepper.world.add_item(item);
    Ok(item.ok_or("the leader does not hold it")?)
}

fn give_mines(robot: &mut Robot) -> Checked {
    let is_a_trap = ItemProp {
        name: TRAP,
        subtype: 0,
        ..Default::default()
    };
    give(robot, KIT, vec![is_a_trap], None)?;
    Ok(())
}

fn count_of_mines(robot: &mut Robot) -> u32 {
    play(robot).map_or(0, |play| {
        play.stepper.mines().iter().map(|mine| mine.count).sum()
    })
}

/// One of the two is on the floor now, as a trap of the party.
fn is_laid(robot: &mut Robot) -> Checked {
    robot.wait_until("the mine is on the floor", |robot| {
        let traps = play(robot).map(|play| play.stepper.detected_traps());
        traps.is_ok_and(|traps| traps.iter().any(|trap| trap.laid))
    })?;
    assert_eq!(count_of_mines(robot), 1);
    Ok(())
}

fn axis(robot: &mut Robot, axis: PadAxis, value: f32) -> Checked {
    robot.game().event(InputEvent::PadAxis {
        pad: PAD,
        axis,
        value,
    });
    robot.wait(0.2)?;
    Ok(())
}

fn connect(robot: &mut Robot) {
    let name = "a gamepad".to_owned();
    robot
        .game()
        .event(InputEvent::PadConnected { pad: PAD, name });
}

#[test]
fn a_mine_is_laid_from_the_bar() -> Checked {
    let (_content, mut robot) = alone(SMALL)?;
    give_mines(&mut robot)?;
    assert_eq!(count_of_mines(&mut robot), 2);
    // The bar is there while the weapons are drawn.
    robot.press("KeyX")?.expect("Edit the action bar")?;
    robot.click("Mine")?;
    is_laid(&mut robot)
}

#[test]
fn a_mine_is_laid_from_the_inventory() -> Checked {
    let (_content, mut robot) = alone(LARGE)?;
    give_mines(&mut robot)?;
    robot.press("KeyI")?.expect("#inventory")?;
    robot
        .click("#to the pack")?
        .click("#pack > SYN_THING")?
        .click("Lay it here")?;
    // The page makes way, so that one sees it.
    robot.expect_gone("#inventory")?;
    is_laid(&mut robot)
}

#[test]
fn a_gamepad_reaches_stealth_on_the_wheel_of_powers() -> Checked {
    let (_content, mut robot) = alone(SMALL)?;
    connect(&mut robot);
    // Whoever has nothing for it gets no wheel.
    axis(&mut robot, PadAxis::LeftTrigger, 1.0)?;
    axis(&mut robot, PadAxis::RightY, -1.0)?;
    assert!(!robot.sees("#powers"));
    axis(&mut robot, PadAxis::RightY, 0.0)?;
    axis(&mut robot, PadAxis::LeftTrigger, 0.0)?;

    let unit = items_common::baseitems_table().row_count() as i32;
    give(&mut robot, unit, Vec::new(), Some(slots::BELT))?;
    robot.wait(0.2)?;
    let sneaks = |robot: &mut Robot| {
        let stealth = play(robot)
            .ok()
            .and_then(|play| play.stepper.leader_stealth());
        stealth.is_some_and(|(is_on, ..)| is_on)
    };
    for (name, is_on) in [("Stealth", true), ("Leave stealth", false)] {
        axis(&mut robot, PadAxis::LeftTrigger, 1.0)?;
        // Once it is open it hears where the stick is on the way.
        axis(&mut robot, PadAxis::RightY, -0.8)?;
        axis(&mut robot, PadAxis::RightY, -1.0)?;
        robot.expect("#powers")?.expect(name)?;
        axis(&mut robot, PadAxis::LeftTrigger, 0.0)?;
        axis(&mut robot, PadAxis::RightY, 0.0)?;
        robot.wait_until(name, |robot| sneaks(robot) == is_on)?;
    }
    Ok(())
}
