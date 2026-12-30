// SPDX-License-Identifier: GPL-3.0-or-later
//! What a room has beyond its surfaces: reflections of itself, and the haze of the smoke in it.

use crate::common;
use crate::look_support::{add_node, add_picture, edit, emitter, show_all};
use cotoroid_siloxide::area::tiers::{Level, Tiers};
use serde_json::json;
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::{Fog3d, Probe3d};

type Checked = Result<(), BoxError>;

fn only(robot: &mut Robot, level: Level) -> Checked {
    robot.tree().insert_resource(Tiers {
        level,
        ..Tiers::default()
    });
    robot.wait(0.1)?;
    Ok(())
}

#[test]
fn rooms_are_reflected_if_the_player_wants_much() -> Checked {
    let content = common::Content::hall()?;
    let mut robot = content.robot()?;
    let probes = |robot: &mut Robot| robot.tree().iter::<Probe3d>().count();
    only(&mut robot, Level::Fast)?;
    assert_eq!(probes(&mut robot), 0);
    show_all(&mut robot);
    robot.wait(0.1)?;
    assert_eq!(probes(&mut robot), 3, "one for each room");
    let tree = robot.tree();
    for (node, Probe3d(probe)) in tree.iter::<Probe3d>() {
        let parent = tree.parent(node).ok_or("it is nowhere")?;
        assert!(tree.name(node) == "reflections", "{}", tree.name(parent));
        assert!(probe.box_projection);
    }
    only(&mut robot, Level::Fast)?;
    assert_eq!(probes(&mut robot), 0, "they are gone again");
    Ok(())
}

/// The reflections are for what shines. Nobody's skin and clothes do, nor do walls.
#[test]
fn reflections_do_not_shine_on_what_is_dull() -> Checked {
    let content = common::Content::hall()?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.5)?;
    let with = robot.picture()?;
    let tree = robot.tree();
    let probes: Vec<NodeId> = tree.iter::<Probe3d>().map(|(node, _)| node).collect();
    assert!(!probes.is_empty());
    for node in probes {
        if let Some(Probe3d(probe)) = tree.get_mut(node) {
            probe.visible = false;
        }
    }
    robot.frame()?;
    let without = robot.picture()?;
    // Someone who breathes moves a little from one frame to the next, so this is about all pixels, and not about each.
    let places = (0..with.height).flat_map(|y| (0..with.width).map(move |x| (x, y)));
    let off = places.map(|(x, y)| {
        let (a, b) = (with.pixel(x, y), without.pixel(x, y));
        (0..3).map(|i| f64::from(a[i].abs_diff(b[i]))).sum::<f64>()
    });
    let off = off.sum::<f64>() / f64::from(with.width * with.height);
    assert!(off < 0.1, "{off}");
    Ok(())
}

/// The first room with a vent whose smoke fills it, and a pipe with a little steam.
fn smoky() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    add_picture(&content, "puff", 32, |x, y| {
        let away = (x as f32 - 15.5).hypot(y as f32 - 15.5) / 16.0;
        [255, 255, 255, ((1.0 - away).clamp(0.0, 1.0) * 255.0) as u8]
    })?;
    edit(&content, "syn_r0", |document| {
        let smoke = json!({
            "update": "fountain", "render": "normal", "blend": "normal",
            "texture_uri": "../textures/puff.dds", "x_grid": 1, "y_grid": 1,
            "depth_texture": null, "flags": 0,
        });
        for (name, place, size, life) in [
            ("smoke", [2.0, 0.2, 0.0], 3.0, 6.0),
            ("pipe", [4.0, 1.0, 0.0], 0.3, 1.0),
        ] {
            let numbers = json!({
                "birthrate": [4.0], "lifeexp": [life], "velocity": [0.8], "spread": [0.5],
                "sizestart": [size], "sizemid": [size], "sizeend": [size],
                "alphastart": [0.4], "alphamid": [0.4], "alphaend": [0.0],
                "colorstart": [0.6, 0.6, 0.6], "colormid": [0.6, 0.6, 0.6], "colorend": [0.6, 0.6, 0.6],
            });
            add_node(document, emitter(name, place, smoke.clone(), numbers));
        }
    })?;
    Ok(content)
}

fn has_fog(robot: &mut Robot) -> bool {
    let mut screens = robot.tree().iter::<Screen3d>();
    screens.any(|(_, screen)| screen.environment.volumetric_fog.is_some())
}

#[test]
fn smoke_that_fills_a_room_is_a_haze_in_it() -> Checked {
    let content = smoky()?;
    let mut robot = content.robot()?;
    only(&mut robot, Level::Fast)?;
    assert!(!has_fog(&mut robot), "it costs too much");
    show_all(&mut robot);
    robot.wait(0.2)?;
    let tree = robot.tree();
    let around: Vec<&str> = tree
        .iter::<Fog3d>()
        .filter_map(|(node, _)| Some(tree.name(tree.parent(node)?)))
        .collect();
    assert_eq!(around, ["smoke"]);
    assert!(has_fog(&mut robot));
    if let Some(file) = std::env::var_os("COTOROID_PICTURE") {
        robot.wait(4.0)?;
        robot.save_picture(file)?;
    }
    Ok(())
}

#[test]
fn without_smoke_there_is_no_fog_to_work_out() -> Checked {
    let content = common::Content::hall()?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.2)?;
    assert!(!has_fog(&mut robot));
    Ok(())
}
