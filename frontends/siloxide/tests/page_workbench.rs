// SPDX-License-Identifier: GPL-3.0-or-later
//! The workbench and the lab station: what they are called, and what is said when something was made or taken apart.

use cotoroid_core::items::upgrades::ScreenMode;
use cotoroid_formats::gff::Value;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::CraftStation;
use cotoroid_resources::GameId;
use cotoroid_siloxide::play::Play;
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::common;
use crate::items_common;
use crate::scripts_common::{E, call, d, s};

type Checked = Result<(), BoxError>;

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// A blaster in the pack, and a recipe for a medpac. The bench is open, of the game and at the station that are asked for.
fn bench(game: GameId, station: CraftStation) -> Result<(common::Content, Robot), BoxError> {
    let mut module = items_common::items_module();
    let columns = ["label", "skill", "group", "level", "base_skill"].map(String::from);
    for table in ["itemcreate", "chemicalcreate"] {
        let mut recipes = TwoDa::new(columns.to_vec());
        recipes.push_row(
            ["syn_medpac", "0", "1", "0", "0"]
                .map(|cell| Some(cell.to_owned()))
                .to_vec(),
        );
        module.file(&format!("{table}.2da"), recipes.to_binary()?);
    }
    module.set("syn_blaster.uti", "Cost", Value::Dword(1000));
    let give = d(
        "CreateItemOnObject",
        vec![s("syn_blaster"), call("GetFirstPC", vec![]), E::I(1)],
    );
    module.script("syn_begin", vec![give]);
    module.on_module_load("syn_begin");
    let mut content = common::Content::of(module.files(), None)?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    let world = &mut play(&mut robot)?.stepper.world;
    world.set_game_for_test(game);
    let mode = ScreenMode {
        station,
        upgrade_disabled: station == CraftStation::LabStation,
        ..ScreenMode::default()
    };
    assert!(world.test_show_screen_mode(None, mode));
    robot.expect("#workbench")?;
    Ok((content, robot))
}

#[test]
fn the_page_is_called_after_what_it_is() -> Checked {
    for (game, station, title) in [
        (GameId::K1, CraftStation::Workbench, "Upgrade items"),
        (GameId::K2, CraftStation::Workbench, "Workbench"),
        (GameId::K2, CraftStation::LabStation, "Lab station"),
    ] {
        let (_content, mut robot) = bench(game, station)?;
        robot.expect(title)?;
    }
    Ok(())
}

#[test]
fn what_was_taken_apart_or_made_is_told() -> Checked {
    let (_content, mut robot) = bench(GameId::K2, CraftStation::Workbench)?;
    robot
        .click("Break down")?
        .click("SYN_BLASTER > Break down")?;
    let stepper = &play(&mut robot)?.stepper;
    let craft = stepper.craft_screen_view().ok_or("nothing is made here")?;
    let gives = craft
        .breakdown
        .first()
        .map(|one| (one.gives, one.needs_confirm));
    let (gives, needs_confirm) = gives.ok_or("nothing to break down")?;
    if needs_confirm {
        robot.click("Go ahead")?;
    }
    robot.expect(&format!("Broken down into {gives} components."))?;
    robot.click("Create")?.click("syn_medpac > Create")?;
    // It costs much of what there is, so it is asked first.
    robot.click("Go ahead")?;
    robot.expect("Made syn_medpac.")?;
    Ok(())
}
