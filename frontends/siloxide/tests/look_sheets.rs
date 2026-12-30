// SPDX-License-Identifier: GPL-3.0-or-later
//! Flat sheets that add light, such as mist or a shaft of light: they fade where they meet something solid.

use crate::common;
use crate::look_support::{add_panel, add_picture, add_texture, cast, edit, mesh, show_all};
use serde_json::json;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// The hall with a sheet of mist that stands in its floor, from 30 cm below to 90 cm above.
fn content() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    add_picture(&content, "mist", 16, |_, _| [90, 90, 90, 255])?;
    edit(&content, "syn_r0", |document| {
        let mist = add_texture(document, "../textures/mist.dds");
        let material = json!({
            "alphaMode": "BLEND",
            "pbrMetallicRoughness": { "baseColorTexture": { "index": mist } },
            "extras": { "kotor": { "blending": "additive" } },
        });
        let sheet = ("sheet", [0.3, -0.3, -0.2], 0.4);
        add_panel(document, "far wall", sheet, material, &json!({}));
    })?;
    Ok(content)
}

/// How bright it is around a place in the world.
fn light(robot: &mut Robot, place: Vec3) -> Result<f32, BoxError> {
    let picture = robot.picture()?;
    let size = Vec2::new(picture.width as f32, picture.height as f32);
    let tree = robot.tree();
    let camera = tree.iter::<Camera3d>().next().ok_or("there is no camera")?;
    let (node, mut camera) = (camera.0, camera.1.0);
    camera.transform = tree.global_transform(node);
    let at = camera.project(place, size).ok_or("it is not ahead")?;
    let [r, g, b, _] = picture.pixel(at.x as u32, at.y as u32);
    Ok((u32::from(r) + u32::from(g) + u32::from(b)) as f32)
}

#[test]
fn a_sheet_of_mist_fades_where_it_meets_the_floor() -> Checked {
    let content = content()?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.3)?;
    let room = cast(&mut robot).rooms[0].model.clone().ok_or("no room")?;
    let sheet = mesh(&mut robot, &room, "sheet");
    let place = robot.tree().global_transform(sheet);
    let middle = place.transform_point3(Vec3::new(3.0, 1.5, -2.0));
    // Well to the side of those who stand before it.
    let [low, high] = [0.04, 0.8].map(|up| Vec3::new(middle.x + 0.9, up, middle.z));
    let with = [light(&mut robot, low)?, light(&mut robot, high)?];
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        robot.save_picture(std::path::Path::new(&folder).join("sheet.png"))?;
    }
    robot.tree().set_visible(sheet, false);
    robot.wait(0.1)?;
    let without = [light(&mut robot, low)?, light(&mut robot, high)?];
    let [low, high] = [with[0] - without[0], with[1] - without[1]];
    assert!(high > 40.0, "the sheet is not seen: {high}");
    assert!(low < high * 0.35, "it ends in a hard line: {low} of {high}");
    Ok(())
}
