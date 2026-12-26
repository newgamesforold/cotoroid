// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages with something on them: things, a store, a level, a party and a map. The modules are those of the core's own
//! tests.

mod common;
#[path = "../../../crates/cotoroid-core/tests/dialogue_common/mod.rs"]
mod dialogue_common;
#[path = "../../../crates/cotoroid-core/tests/interact_common/mod.rs"]
mod interact_common;
#[path = "../../../crates/cotoroid-core/tests/items_common/mod.rs"]
mod items_common;
#[path = "../../../crates/cotoroid-godot/tests/screens_fixture/mod.rs"]
mod screens_fixture;
#[path = "../../../crates/cotoroid-core/tests/scripts_common/mod.rs"]
mod scripts_common;

use cotoroid_core::items::slots;
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::EntityKind;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Shown, shown};
use scripts_common::{E, St, TestModule, call, d, s, tag};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn player() -> E {
    call("GetFirstPC", vec![])
}

fn at_load(module: &mut TestModule, body: Vec<St>) {
    module.script("syn_begin", body);
    module.on_module_load("syn_begin");
}

fn robot(module: &TestModule, class: Option<&str>) -> Result<(common::Content, Robot), BoxError> {
    let mut content = common::Content::of(module.files(), class)?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let robot = content.robot()?;
    Ok((content, robot))
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test pages`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.1)?.save_picture(file)?;
    }
    Ok(())
}

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// The names of what someone wears, and where.
fn worn(robot: &mut Robot) -> Result<Vec<(u8, String)>, BoxError> {
    let stepper = &play(robot)?.stepper;
    let leader = stepper
        .leader_id()
        .or_else(|| stepper.player_id())
        .ok_or("nobody leads")?;
    let worn = stepper.equipment(leader);
    Ok(worn
        .iter()
        .map(|worn| (worn.slot, worn.item.tag.clone()))
        .collect())
}

#[test]
fn things_are_taken_out_of_a_box_and_worn() -> Checked {
    let (_content, mut robot) = robot(&items_common::items_module(), None)?;
    let stepper = &mut play(&mut robot)?.stepper;
    let things = stepper.module_view().ok_or("no module")?.entities.iter();
    let first = things
        .filter(|one| one.kind == EntityKind::Placeable)
        .map(|one| one.id)
        .next();
    let first = first
        .and_then(|one| stepper.index_of(one))
        .ok_or("no box")?;
    stepper
        .interact(first)
        .map_err(|error| format!("{error:?}"))?;
    robot.expect("#container")?.expect("SYN_BLASTER")?;
    look(&mut robot, "container")?;
    robot.click("SYN_BLASTER")?.expect_gone("SYN_BLASTER")?;
    robot
        .click("Take all")?
        .click("Close")?
        .expect_gone("#container")?;

    robot.press("KeyI")?.expect("#pack > SYN_BLASTER")?;
    look(&mut robot, "inventory")?;
    robot
        .click("#pack > SYN_BLASTER > Right hand")?
        .expect("Take off")?;
    assert_eq!(
        worn(&mut robot)?,
        [(slots::RIGHT_WEAPON, "SYN_BLASTER".to_owned())]
    );
    robot
        .click("#inventory > SYN_BLASTER")?
        .expect_gone("Take off")?;
    assert_eq!(worn(&mut robot)?, []);
    Ok(())
}

#[test]
fn a_store_sells_and_buys() -> Checked {
    let mut module = items_common::items_module();
    for (file, cost) in [
        ("syn_blaster.uti", 120),
        ("syn_medpac.uti", 10),
        ("syn_great.uti", 400),
    ] {
        module.set(file, "Cost", Value::Dword(cost));
    }
    let stock = |name: &str| {
        let mut entry = items_common::inventory_entry(name);
        entry.push("Infinite", Value::Byte(0));
        entry
    };
    module.set("syn_m.utm", "MarkUp", Value::Int(100));
    module.set("syn_m.utm", "MarkDown", Value::Int(50));
    module.set("syn_m.utm", "BuySellFlag", Value::Byte(3));
    module.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![stock("syn_blaster"), stock("syn_great")]),
    );
    at_load(
        &mut module,
        vec![
            d("GiveGoldToCreature", vec![player(), E::I(200)]),
            d(
                "OpenStore",
                vec![tag("SYN_STORE"), player(), E::I(0), E::I(0)],
            ),
        ],
    );
    let (_content, mut robot) = robot(&module, None)?;
    robot
        .expect("#store")?
        .expect("200 credits")?
        .expect("SYN_GREAT")?;
    look(&mut robot, "store")?;
    robot
        .click("SYN_BLASTER > Buy")?
        .expect("80 credits")?
        .expect("#Your pack > SYN_BLASTER")?;
    robot.click("SYN_GREAT > Buy")?.expect("#store")?;
    assert_eq!(
        play(&mut robot)?.stepper.credits(),
        80,
        "it was bought without the credits for it"
    );
    robot.click("SYN_BLASTER > Sell")?.expect("140 credits")?;
    robot.click("Close")?.expect_gone("#store")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}

#[test]
fn a_level_is_chosen_and_taken() -> Checked {
    let (_content, mut robot) = robot(&screens_fixture::module(1000), Some("beta:1"))?;
    robot.press("KeyC")?.expect("#character")?;
    look(&mut robot, "character")?;
    robot.click("Level up")?.expect("#level up")?;
    look(&mut robot, "level up")?;
    let level = |robot: &mut Robot| -> Result<u32, BoxError> {
        let stepper = &play(robot)?.stepper;
        let leader = stepper.leader_id().ok_or("nobody leads")?;
        Ok(stepper.character_sheet(leader).ok_or("no sheet")?.level)
    };
    assert_eq!(level(&mut robot)?, 1);
    robot
        .click("Choose the rest for me")?
        .expect("#character")?;
    assert_eq!(level(&mut robot)?, 2);
    robot
        .press("KeyC")?
        .expect_gone("#character")?
        .press("KeyJ")?
        .expect("Quest A")?
        .expect("Completed")?;
    look(&mut robot, "journal")?;
    Ok(())
}

#[test]
fn a_party_is_chosen() -> Checked {
    let mut module = TestModule::new();
    at_load(
        &mut module,
        vec![
            d("AddAvailableNPCByTemplate", vec![E::I(0), s("syn_c")]),
            d("AddAvailableNPCByTemplate", vec![E::I(3), s("syn_c")]),
            d("ShowPartySelectionGUI", vec![s(""), E::I(-1), E::I(-1)]),
        ],
    );
    let (_content, mut robot) = robot(&module, None)?;
    robot.expect("#party selection")?.expect("0 of 2 chosen")?;
    look(&mut robot, "party")?;
    robot.click("Companion 4")?.expect("1 of 2 chosen")?;
    robot.click("Confirm")?.expect_gone("#party selection")?;
    robot.wait_until("someone came along", |robot| {
        play(robot).is_ok_and(|play| play.stepper.party_members().len() == 2)
    })?;
    Ok(())
}

#[test]
fn the_map_shows_the_notes_of_places_that_were_seen() -> Checked {
    let mut module = TestModule::new();
    let mut map = Struct::new(0);
    for (name, value) in [
        ("MapPt1X", 0.1),
        ("MapPt1Y", 0.1),
        ("MapPt2X", 0.9),
        ("MapPt2Y", 0.9),
        ("WorldPt1X", 0.0),
        ("WorldPt1Y", 4.0),
        ("WorldPt2X", 12.0),
        ("WorldPt2Y", 0.0),
    ] {
        map.push(name, Value::Float(value));
    }
    map.push("NorthAxis", Value::Int(0));
    map.push("MapZoom", Value::Int(1));
    map.push("MapResX", Value::Int(18));
    module.set("syn_area.are", "Map", Value::Struct(Box::new(map)));
    let (_content, mut robot) = robot(&module, None)?;
    robot.wait(0.3)?.press("KeyM")?.expect("#map > Notes")?;
    look(&mut robot, "map")?;
    Ok(())
}
