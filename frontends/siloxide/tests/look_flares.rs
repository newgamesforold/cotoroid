// SPDX-License-Identifier: GPL-3.0-or-later
//! The flares of the lamps in a room.

mod common;
mod look_support;

use look_support::{add_node, add_picture, cast, edit};
use serde_json::json;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn content(place: [f32; 3]) -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    add_picture(&content, "syn_flare", 64, |x, y| {
        let (x, y) = (x as f32 / 31.5 - 1.0, y as f32 / 31.5 - 1.0);
        let light = (1.0 - x.hypot(y)).clamp(0.0, 1.0) * 255.0;
        [light as u8, light as u8, light as u8, 255]
    })?;
    edit(&content, "syn_r0", |document| {
        let lamp = json!({
            "color": [0.2, 0.4, 1.0], "radius": 0.0, "flare_radius": 12.0,
            "flare_textures": ["syn_flare", "syn_flare", "syn_flare"],
            "flare_sizes": [4.0, 2.0, 1.0], "flare_positions": [1.0, 0.5, -0.5],
        });
        let node = json!({
            "name": "shiny", "translation": place,
            "extras": { "kotor": { "type": "light", "light": lamp } },
        });
        add_node(document, node);
    })?;
    Ok(content)
}

/// How much more blue than red there is in the whole picture.
fn blue(robot: &mut Robot) -> Result<u64, BoxError> {
    let picture = robot.picture()?;
    let all = (0..picture.height).flat_map(|y| (0..picture.width).map(move |x| (x, y)));
    let own = all.map(|(x, y)| {
        let [r, _, b, _] = picture.pixel(x, y);
        u64::from(b.saturating_sub(r))
    });
    Ok(own.sum())
}

fn flares(robot: &mut Robot, stage: NodeId) -> Vec<NodeId> {
    let tree = robot.tree();
    let all = tree.descendants(stage).into_iter();
    all.filter(|node| tree.name(*node) == "flare").collect()
}

#[test]
fn a_lamp_with_a_flare_shines_into_the_camera() -> Checked {
    let content = content([4.0, 1.5, -2.0])?;
    let mut robot = content.robot()?;
    let stage = cast(&mut robot).stage;
    robot.wait_until("the flares", |robot| flares(robot, stage).len() == 3)?;
    robot.wait(0.2)?;
    if let Ok(path) = std::env::var("COTOROID_PICTURE") {
        robot.save_picture(path)?;
    }
    let mut before = blue(&mut robot)?;
    for flare in flares(&mut robot, stage) {
        robot.tree().set_visible(flare, false);
        robot.wait(0.1)?;
        let without = blue(&mut robot)?;
        assert!(before > without + 1000, "{before} {without}");
        before = without;
    }
    Ok(())
}
