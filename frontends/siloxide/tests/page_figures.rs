// SPDX-License-Identifier: GPL-3.0-or-later
//! The figures of the pages have what the same person has in the area.

use std::collections::BTreeMap;

use cotoroid_core::items::slots;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_siloxide::play::Play;
use serde_json::json;
use siloxide::prelude::*;
use siloxide::render::MaterialId;
use siloxide::testing::Robot;
use siloxide::world::{Particles3d, Rig};

use crate::common::{self, hall};
use crate::fx_stage;
use crate::look_support::{add_file, add_node, add_picture, edit, emitter};

type Checked = Result<(), BoxError>;

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// All that is in the small world of the figure on a page.
fn figure(tree: &Tree) -> Vec<NodeId> {
    let is_within = |node: &NodeId| {
        let mut above = tree.ancestors(*node);
        above.any(|above| tree.name(above) == "figure")
    };
    let all = tree.descendants(tree.root()).into_iter();
    all.filter(is_within).collect()
}

/// The materials of the meshes of the figure.
fn materials(tree: &Tree) -> BTreeMap<NodeId, (MaterialId, Option<MaterialId>)> {
    let meshes = figure(tree).into_iter().filter_map(|node| {
        let mesh = tree.get::<Mesh3d>(node)?;
        let own = (mesh.instance.material, mesh.instance.material_override);
        Some((node, own))
    });
    meshes.collect()
}

fn is_lit(tree: &Tree) -> bool {
    figure(tree).into_iter().any(|node| {
        let rig = tree.get::<Rig>(node);
        let clip = rig.and_then(|rig| rig.player.current());
        let has_blade = tree.children(node).iter().any(|child| {
            let mesh = tree.get::<Mesh3d>(*child);
            mesh.is_some_and(|mesh| mesh.instance.material_override.is_some())
        });
        clip.is_some_and(|clip| clip.name == "powerup") && has_blade
    })
}

/// Someone with a face that can go dark, and a lightsaber with sparks on it in the pack.
fn content() -> Result<common::Content, BoxError> {
    let content = fx_stage::content()?;
    let mut heads = TwoDa::new(["label", "head", "headtexvvve"].map(str::to_owned).to_vec());
    let row = ["0", hall::HEAD, "syn_dark"];
    heads.push_row(row.map(|cell| Some(cell.to_owned())).to_vec());
    add_file(&content, "heads.2da", &heads.to_binary()?)?;
    add_picture(&content, "syn_dark", 32, |_, _| [90, 20, 20, 255])?;
    add_picture(&content, "puff", 32, |_, _| [255, 255, 255, 128])?;
    let look = json!({
        "update": "fountain", "render": "normal", "blend": "lighten", "texture_uri": "../textures/puff.dds",
        "x_grid": 1, "y_grid": 1, "depth_texture": null, "flags": 0,
    });
    let values = json!({ "birthrate": [20.0], "lifeexp": [1.0], "sizestart": [0.2] });
    edit(&content, "syn_saber_001", |document| {
        add_node(
            document,
            emitter("sparks", [0.0, 0.1, 0.0], look.clone(), values.clone()),
        );
    })?;
    Ok(content)
}

#[test]
fn a_figure_has_the_dark_face_the_lit_blade_and_the_emitters() -> Checked {
    let mut content = content()?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    let stepper = &mut play(&mut robot)?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let saber = stepper.world.create_item_on("syn_s1", leader, 1);
    let saber = saber.map_err(|error| format!("{error:?}"))?;
    _ = stepper.equip_for(leader, saber, slots::RIGHT_WEAPON);
    robot.wait(0.3)?;
    robot.press("KeyC")?.expect("#character")?;
    robot.wait_until("the blade of the figure is lit", |robot| {
        is_lit(robot.tree())
    })?;
    robot.wait_until("its emitters are there", |robot| {
        let tree = &*robot.tree();
        let mut nodes = figure(tree).into_iter();
        nodes.any(|node| tree.get::<Particles3d>(node).is_some())
    })?;
    robot.wait(0.5)?;
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join("figure.png");
        robot.save_picture(file)?;
    }

    let before = materials(robot.tree());
    let stepper = &mut play(&mut robot)?.stepper;
    stepper
        .world
        .test_edit_sheet(leader, |sheet| sheet.good_evil = 0);
    robot.wait_until("the face is another", |robot| {
        materials(robot.tree()) != before
    })?;
    // And back again.
    let stepper = &mut play(&mut robot)?.stepper;
    stepper
        .world
        .test_edit_sheet(leader, |sheet| sheet.good_evil = 50);
    robot.wait_until("the face is the old one", |robot| {
        materials(robot.tree()) == before
    })?;
    Ok(())
}

#[test]
fn a_figure_wears_the_first_variation_of_clothes_where_its_own_is_missing() -> Checked {
    let content = fx_stage::content()?;
    // A body that is a whole model, with clothes of a variation that the game does not have.
    let columns = [
        "label",
        "modeltype",
        "race",
        "racetex",
        "modela",
        "normalhead",
    ];
    let mut looks = TwoDa::new(columns.map(str::to_owned).to_vec());
    for row in [
        ["syn", "B", "", "", "syn_mc", "0"],
        ["person", "F", hall::BODY, "syn_skin07", "", "0"],
    ] {
        let cells = row.map(|cell| (!cell.is_empty()).then(|| cell.to_owned()));
        looks.push_row(cells.to_vec());
    }
    add_file(&content, "appearance.2da", &looks.to_binary()?)?;
    add_picture(&content, "syn_skin01", 32, |_, _| [0, 255, 0, 255])?;
    let mut robot = content.robot()?;
    robot.press("KeyC")?.expect("#character")?;
    robot.wait_until("the figure wears it", |robot| {
        let Ok(picture) = robot.picture() else {
            return false;
        };
        let places = (0..picture.height).flat_map(|y| (0..picture.width).map(move |x| (x, y)));
        let green = places.filter(|(x, y)| {
            let [red, green, blue, _] = picture.pixel(*x, *y);
            u16::from(green) > u16::from(red.max(blue)) + 30
        });
        green.count() > 1000
    })?;
    Ok(())
}
