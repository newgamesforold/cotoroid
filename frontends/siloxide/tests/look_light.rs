// SPDX-License-Identifier: GPL-3.0-or-later
//! The light on those who are in a room.

mod common;
mod look_support;

use std::sync::Arc;

use cotoroid_siloxide::area::orbit::ROOM;
use look_support::{add_node, cast, edit, show_all};
use serde_json::json;
use siloxide::asset::{MeshData, RayMesh, Transform};
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::{LightOffset3d, Rig, Solid3d};

type Checked = Result<(), BoxError>;

/// Which way the light of the shadows goes, and how dark they are.
fn shadow(robot: &mut Robot) -> Result<(Vec3, f32), BoxError> {
    let stage = cast(robot).stage;
    let tree = robot.tree();
    let shadow = tree.find(stage, "shadow").ok_or("there is no shadow")?;
    let light = tree.get::<Light3d>(shadow).ok_or("it is no light")?;
    let own = light.0.shadow.ok_or("it throws none")?;
    let way = tree.global_transform(shadow).transform_vector3(Vec3::NEG_Z);
    Ok((way, own.baked_share))
}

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
            lamp["extras"]["kotor"]["light"]["ambient_only"] = json!(0);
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
    let (way, darkness) = shadow(&mut robot)?;
    let least = 60.0_f32.to_radians().sin();
    assert!(-way.y > least - 1e-3, "among lamps it is short: {way}");
    assert!((darkness - 0.6).abs() < 1e-3, "{darkness}");
    Ok(())
}

#[test]
fn a_shadow_falls_from_the_sun_but_not_under_a_roof() -> Checked {
    let content = common::Content::hall()?;
    edit(&content, "syn_r0", |document| {
        let nodes = document["nodes"].as_array().expect("it has nodes");
        let lamp = nodes.iter().find(|node| node["name"] == "lamp");
        let mut sun = lamp.expect("it has a lamp").clone();
        sun["name"] = json!("sun");
        sun["translation"] = json!([-300.0, 300.0, 0.0]);
        let light = &mut sun["extras"]["kotor"]["light"];
        light["radius"] = json!(5000.0);
        light["shadow"] = json!(1);
        light["affect_dynamic"] = json!(1);
        light["ambient_only"] = json!(0);
        add_node(document, sun);
    })?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.5)?;
    let (way, darkness) = shadow(&mut robot)?;
    let sunny = Vec3::new(1.0, -1.0, 0.0).normalize();
    assert!(
        way.distance(sunny) < 0.05,
        "it falls away from the sun: {way}"
    );
    assert!((darkness - 0.8).abs() < 1e-3, "{darkness}");

    let stage = cast(&mut robot).stage;
    let tree = robot.tree();
    let roof = tree.spawn_3d(stage, "roof", Transform::at(Vec3::Y * 6.0));
    let mesh = Arc::new(MeshData::cuboid(Vec3::new(200.0, 0.2, 200.0)));
    let solid = Solid3d {
        mesh: Arc::new(RayMesh::new(mesh)),
        mask: ROOM,
    };
    tree.insert(roof, solid);
    robot.wait(0.1)?;
    let (next, _) = shadow(&mut robot)?;
    assert!(next.angle_between(way) < 0.2, "it does not jump: {next}");
    robot.wait(6.0)?;
    let (way, darkness) = shadow(&mut robot)?;
    assert!(-way.y > 0.99, "nothing else throws a shadow: {way}");
    assert!((darkness - 0.6).abs() < 0.01, "{darkness}");
    Ok(())
}

#[test]
fn a_lamp_of_a_thing_does_not_shine_from_inside_of_someone() -> Checked {
    let content = common::Content::hall()?;
    // What someone wears or stands at can have a lamp where their chest is, which would make them white.
    edit(&content, "syn_mc", |document| {
        let lamp = json!({ "color": [0.1, 0.3, 1.0], "radius": 1.5, "multiplier": 1.0 });
        let node = json!({
            "name": "screen", "translation": [0.1, 1.2, 0.0],
            "extras": { "kotor": { "type": "light", "light": lamp } },
        });
        add_node(document, node);
    })?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let members = cast(&mut robot).members;
    let tree = robot.tree();
    let mut found = 0;
    for member in members {
        let lamp = member
            .body
            .as_ref()
            .and_then(|body| body.bone(tree, "screen"));
        let Some(lamp) = lamp else { continue };
        assert!(tree.get::<Light3d>(lamp).is_some(), "it does not shine");
        let offset = tree
            .get::<LightOffset3d>(lamp)
            .map_or(Vec3::ZERO, |own| own.0);
        let from = tree.global_transform(lamp).transform_point3(offset);
        let feet = Vec3::from(tree.global_transform(member.holder).translation);
        let away = Vec2::new(from.x - feet.x, from.z - feet.z).length();
        assert!((away - 0.6).abs() < 0.01, "it shines from {away} m away");
        assert!((from.y - feet.y - 1.2).abs() < 0.01, "it keeps its height");
        found += 1;
    }
    assert!(found > 0, "nobody has the lamp");
    Ok(())
}
