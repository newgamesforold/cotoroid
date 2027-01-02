// SPDX-License-Identifier: GPL-3.0-or-later
//! The light on those who are in a room.

use crate::common;
use std::sync::Arc;

use crate::look_support::{add_node, cast, edit, mesh, show_all};
use cotoroid_siloxide::area::light::{BAKED, FLOOR, SHADE, SUNLIT};
use cotoroid_siloxide::area::orbit::ROOM;
use cotoroid_siloxide::area::tiers::Tiers;
use serde_json::json;
use siloxide::asset::{MeshData, RayMesh, Transform};
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::{LightOffset3d, Rig, SoftShadow3d, Solid3d};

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

/// The hall with its first room without a light map, and a sun of the sky in it or not.
fn open_ground(has_sun: bool) -> Result<Robot, BoxError> {
    let content = common::Content::hall()?;
    edit(&content, "syn_r0", |document| {
        let materials = document["materials"].as_array_mut().expect("it has some");
        for material in materials {
            let own = material.as_object_mut().expect("it is an object");
            own.remove("occlusionTexture");
        }
        if !has_sun {
            return;
        }
        let nodes = document["nodes"].as_array().expect("it has nodes");
        let lamp = nodes.iter().find(|node| node["name"] == "lamp");
        let mut sun = lamp.expect("it has a lamp").clone();
        sun["name"] = json!("sun");
        sun["translation"] = json!([-300.0, 300.0, 0.0]);
        let light = &mut sun["extras"]["kotor"]["light"];
        light["radius"] = json!(5000.0);
        light["shadow"] = json!(1);
        light["dynamic_type"] = json!(1);
        light["ambient_only"] = json!(0);
        add_node(document, sun);
    })?;
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    Ok(robot)
}

/// The floor of the first room, and the sheet on it if there is one.
fn floor(robot: &mut Robot) -> Result<(NodeId, Option<NodeId>), BoxError> {
    let room = cast(robot).rooms[0].model.clone();
    let floor = mesh(robot, &room.ok_or("there is no room")?, "floor");
    Ok((floor, robot.tree().find(floor, "shade")))
}

#[test]
fn sunlit_ground_is_reached_by_lamps_and_darkened_by_a_shadow() -> Checked {
    let mut robot = open_ground(true)?;
    let (floor, sheet) = floor(&mut robot)?;
    let sheet = sheet.ok_or("nothing lies on it")?;
    let tree = robot.tree();
    let layers = tree.get::<Mesh3d>(floor).ok_or("no mesh")?.instance.layers;
    assert_eq!(layers, BAKED | SUNLIT, "lamps of near things and the patch");
    // Without the better shadows there is nothing to draw.
    assert!(!tree.visible(sheet));
    // The hall has no picture for the grass that comes with all this.
    robot.stop_keeping_quiet();
    show_all(&mut robot);
    robot.wait(0.1)?;
    let stage = cast(&mut robot).stage;
    let tree = robot.tree();
    assert!(tree.visible(sheet));
    let own = tree.get::<Mesh3d>(sheet).ok_or("no mesh")?.instance.layers;
    assert_eq!(own, SHADE);
    let shadow = tree.find(stage, "shadow").ok_or("there is no shadow")?;
    let Light3d(light) = tree.get(shadow).ok_or("it is no light")?;
    assert_ne!(light.layers & SHADE, 0, "the shadow does not reach it");
    assert_eq!(light.layers & layers, 0, "it would light the ground itself");
    Ok(())
}

#[test]
fn a_floor_without_a_light_map_or_a_sun_takes_the_patch() -> Checked {
    let mut robot = open_ground(false)?;
    robot.stop_keeping_quiet();
    show_all(&mut robot);
    robot.wait(0.1)?;
    let (floor, sheet) = floor(&mut robot)?;
    assert!(sheet.is_none());
    let tree = robot.tree();
    let layers = tree.get::<Mesh3d>(floor).ok_or("no mesh")?.instance.layers;
    assert_ne!(layers & FLOOR, 0);
    let patches: Vec<u32> = tree
        .iter::<SoftShadow3d>()
        .filter_map(|(node, _)| tree.get::<Decal3d>(node))
        .map(|decal| decal.0.layers)
        .collect();
    assert!(!patches.is_empty());
    assert!(patches.iter().all(|patch| patch & layers != 0));
    Ok(())
}

#[test]
fn the_brightness_in_the_settings_bends_the_world_evenly() -> Checked {
    let content = common::Content::hall()?;
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    // Nobody moves while the game is paused.
    robot.press("Space")?.wait(0.5)?;
    let size = {
        let picture = robot.picture()?;
        [picture.width, picture.height].map(|side| side as usize)
    };
    let mut picture = |brightness: f32| -> Result<Vec<u8>, BoxError> {
        robot.tree().insert_resource(Tiers {
            brightness,
            ..Tiers::default()
        });
        robot.wait(0.3)?;
        Ok(robot.picture()?.rgba)
    };
    let (usual, bright, again) = (picture(57.0)?, picture(80.0)?, picture(57.0)?);
    let power = (2.0 - 0.8 * 1.77) / (2.0 - 0.57 * 1.77);
    let bent = |value: u8, by: f32| {
        let value = (f32::from(value) + by).clamp(0.0, 255.0) / 255.0;
        value.powf(power) * 255.0
    };
    let fits = |(usual, bright): &(&u8, &u8)| {
        let bright = f32::from(**bright);
        bright >= bent(**usual, -1.0) - 1.0 && bright <= bent(**usual, 1.0) + 1.0
    };
    // The middle, where nothing of the interface is.
    let [width, height] = size;
    let middle = (height * 2 / 5..height * 3 / 5)
        .flat_map(|y| (width * 2 / 5..width * 3 / 5).map(move |x| (y * width + x) * 4));
    let pairs = middle.flat_map(|at| usual[at..at + 3].iter().zip(&bright[at..at + 3]));
    let pairs: Vec<(&u8, &u8)> = pairs.collect();
    let good = pairs.iter().filter(|pair| fits(pair)).count();
    assert!(good * 100 > pairs.len() * 99, "{good} of {}", pairs.len());
    let changed = usual
        .iter()
        .zip(&again)
        .filter(|(a, b)| a.abs_diff(**b) > 2);
    assert!(changed.count() * 50 < usual.len(), "it comes back");
    Ok(())
}
