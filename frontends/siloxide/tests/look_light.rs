// SPDX-License-Identifier: GPL-3.0-or-later
//! The light on those who are in a room.

mod common;
mod look_support;

use look_support::{cast, edit, show_all};
use serde_json::json;
use siloxide::prelude::*;
use siloxide::world::Rig;

type Checked = Result<(), BoxError>;

#[test]
fn whoever_is_in_a_room_has_its_light_and_a_shadow_from_its_lamp() -> Checked {
    let content = common::Content::hall()?;
    for room in ["syn_r0", "syn_r1", "syn_r2"] {
        edit(&content, room, |document| {
            let nodes = document["nodes"].as_array_mut().expect("it has nodes");
            let lamp = nodes.iter_mut().find(|node| node["name"] == "lamp");
            let lamp = lamp.expect("it has a lamp");
            lamp["extras"]["kotor"]["light"]["shadow"] = json!(1);
            lamp["extras"]["kotor"]["light"]["affect_dynamic"] = json!(1);
        })?;
    }
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    let members = cast(&mut robot).members;
    let tree = robot.tree();
    let bodies = members
        .iter()
        .filter_map(|member| Some(member.body.as_ref()?.node));
    let lit = bodies.filter_map(|body| tree.get::<Rig>(body)?.surroundings.light);
    let lit: Vec<Vec3> = lit
        .map(|light| light.sides.iter().sum::<Vec3>() / 6.0)
        .collect();
    assert!(!lit.is_empty());
    // The light map has light and dark squares, and no colour.
    for light in lit {
        assert!(light.min_element() > 0.0, "{light}");
    }
    // Shadows are only there for those whose computer draws them quickly enough.
    let stage = cast(&mut robot).stage;
    assert!(robot.tree().find(stage, "shadow").is_none());
    show_all(&mut robot);
    robot.wait(0.1)?;
    let tree = robot.tree();
    let shadow = tree.find(stage, "shadow").ok_or("there is no shadow")?;
    let light = tree.get::<Light3d>(shadow).ok_or("it is no light")?;
    assert!(light.0.shadow.is_some() && light.0.energy > 0.0);
    let way = tree.global_transform(shadow).transform_vector3(Vec3::NEG_Z);
    assert!(way.y < -0.3, "it falls on the floor: {way}");
    Ok(())
}
