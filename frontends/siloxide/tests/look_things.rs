// SPDX-License-Identifier: GPL-3.0-or-later
//! What marks the thing under the mouse, bodies that go, and what hangs loose.

use crate::common;
use crate::look_support::{add_file, cast, edit, mesh, show_all};
use cotoroid_formats::gff::Value;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::area::leaving::Leaving;
use cotoroid_siloxide::area::models::{Asked, Models};
use serde_json::json;
use siloxide::asset::{MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::PackedMesh;
use siloxide::testing::Robot;
use siloxide::world::{Outline3d, Rig, Swing3d};

type Checked = Result<(), BoxError>;

/// What scripts can call. Without it nobody can do anything with anything.
const NSS: &[u8] =
    include_bytes!("../../../crates/cotoroid-core/tests/fixtures/synthetic_world.nss");

fn content() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    add_file(&content, "nwscript.nss", NSS)?;
    content.change("syn_p.utp", |chest| {
        for name in ["Useable", "HasInventory"] {
            chest.fields.retain(|field| field.label != name);
            chest.push(name, Value::Byte(1));
        }
    })?;
    Ok(content)
}

/// The hall without its lamps: their warm light is golden too, and people move in it.
fn without_lamps() -> Result<common::Content, BoxError> {
    let content = content()?;
    for room in ["syn_r0", "syn_r1", "syn_r2"] {
        edit(&content, room, |document| {
            let nodes = document["nodes"].as_array_mut().expect("it has nodes");
            let lamp = nodes.iter_mut().find(|node| node["name"] == "lamp");
            lamp.expect("it has a lamp")["extras"] = json!({});
        })?;
    }
    Ok(content)
}

/// Point at the box in the hall.
fn point(robot: &mut Robot) -> Result<NodeId, BoxError> {
    let thing = cast(robot)
        .members
        .into_iter()
        .filter_map(|member| member.body)
        .find(|body| {
            body.model
                .model
                .model
                .nodes
                .iter()
                .any(|node| node.name == "syn_mp")
        })
        .ok_or("there is no box")?;
    let place = robot.tree().global_transform(thing.node);
    let at = place.transform_point3(Vec3::Y * 0.35);
    let size = Vec2::new(480.0, 270.0);
    let tree = robot.tree();
    let camera = tree.iter::<Camera3d>().next().ok_or("there is no camera")?;
    let (node, mut camera) = (camera.0, camera.1.0);
    camera.transform = tree.global_transform(node);
    let pixel = camera.project(at, size).ok_or("it is not ahead")?;
    robot.hover_at(pixel)?;
    Ok(thing.node)
}

fn golden(robot: &mut Robot) -> Result<usize, BoxError> {
    let picture = robot.picture()?;
    let all = (0..picture.height).flat_map(|y| (0..picture.width).map(move |x| (x, y)));
    // The line is thin, and smooth edges mix it with what is behind it.
    let is_golden =
        |[r, g, b, _]: [u8; 4]| r > 150 && g > 110 && u32::from(b) * 5 < u32::from(g) * 3;
    Ok(all
        .filter(|(x, y)| is_golden(picture.pixel(*x, *y)))
        .count())
}

#[test]
fn what_is_under_the_mouse_gets_a_golden_line() -> Checked {
    let content = without_lamps()?;
    let mut robot = content.robot()?;
    robot.wait(0.2)?;
    let before = golden(&mut robot)?;
    let thing = point(&mut robot)?;
    robot.wait(0.2)?;
    let after = golden(&mut robot)?;
    if let Ok(path) = std::env::var("COTOROID_PICTURE") {
        robot.save_picture(path)?;
    }
    assert!(after > before + 60, "{before} {after}");
    assert!(robot.tree().get::<Outline3d>(thing).is_some());
    robot.hover_at(Vec2::new(5.0, 260.0))?;
    robot.wait(0.2)?;
    assert_eq!(golden(&mut robot)?, before);
    assert!(robot.tree().get::<Outline3d>(thing).is_none());
    Ok(())
}

#[test]
fn what_has_nothing_to_see_gets_a_ring() -> Checked {
    let content = without_lamps()?;
    edit(&content, "syn_mp", |document| {
        for node in document["nodes"].as_array_mut().expect("it has nodes") {
            node.as_object_mut().expect("it is one").remove("mesh");
        }
    })?;
    let mut robot = content.robot()?;
    robot.wait(0.2)?;
    let before = golden(&mut robot)?;
    let thing = point(&mut robot)?;
    robot.wait(0.2)?;
    let after = golden(&mut robot)?;
    let hovered = robot
        .tree()
        .resource::<View>()
        .and_then(|view| view.hovered);
    assert!(hovered.is_some());
    assert!(after > before + 60, "{before} {after}");
    assert!(robot.tree().get::<Outline3d>(thing).is_none());
    robot.hover_at(Vec2::new(5.0, 260.0))?.wait(0.2)?;
    assert_eq!(golden(&mut robot)?, before);
    Ok(())
}

#[test]
fn who_is_gone_breaks_up_and_then_there_is_nothing_left() -> Checked {
    let content = content()?;
    let mut robot = content.robot()?;
    let body = cast(&mut robot).members[0].body.clone();
    let body = body.ok_or("the player has no body")?.node;
    let tree = robot.tree();
    let above = tree.parent(body).ok_or("it is nowhere")?;
    let left = tree.spawn_3d(above, "left", Transform::default());
    tree.reparent(body, left);
    let mut leaving = Leaving::default();
    leaving.add(left, 0.5);
    let mut goes = |robot: &mut Robot, seconds: f32| {
        leaving.update(robot.tree(), true, seconds);
        robot.tree().contains(left)
    };
    assert!(goes(&mut robot, 0.4), "it still lies there");
    assert!(goes(&mut robot, 0.2), "it begins to go");
    robot.wait(0.5)?;
    let gone = (robot.tree().get::<Rig>(body)).map_or(0.0, |rig| rig.whole.dissolved());
    assert!(gone > 0.1 && gone < 1.0, "{gone}");
    assert!(goes(&mut robot, 1.0));
    assert!(!goes(&mut robot, 0.6), "nothing is left");
    Ok(())
}

/// The hall with a wall that hangs loose.
fn with_loose_wall() -> Result<common::Content, BoxError> {
    let content = content()?;
    edit(&content, "syn_r0", |document| {
        let nodes = document["nodes"].as_array_mut().expect("it has nodes");
        let wall = nodes.iter_mut().find(|node| node["name"] == "far wall");
        let wall = wall.expect("there is a wall");
        wall["extras"]["kotor"]["mesh"]["dangly"] = json!({
            "displacement": 0.1, "tightness": 1.0, "period": 1.0, "weight_attribute": "TEXCOORD_2",
        });
        // The numbers of its points: it has none of its own, so it takes those for its light map.
        let mesh = wall["mesh"].as_u64().expect("it has a mesh") as usize;
        let own = &mut document["meshes"][mesh]["primitives"][0]["attributes"];
        own["TEXCOORD_2"] = own["TEXCOORD_1"].clone();
    })?;
    Ok(content)
}

#[test]
fn what_hangs_loose_swings() -> Checked {
    let content = with_loose_wall()?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.2)?;
    let room = cast(&mut robot).rooms[0].model.clone().ok_or("no room")?;
    let wall = mesh(&mut robot, &room, "far wall");
    let swing = robot.tree().get::<Swing3d>(wall);
    assert!(swing.is_some_and(|own| own.swing.loose.limit > 0.0));
    Ok(())
}

#[test]
fn what_swings_flutters_until_it_hangs_still() -> Checked {
    let content = with_loose_wall()?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.2)?;
    let room = cast(&mut robot).rooms[0].model.clone().ok_or("no room")?;
    let wall = mesh(&mut robot, &room, "far wall");
    let flutters = |robot: &mut Robot| {
        let mesh = robot.tree().get::<Mesh3d>(wall);
        match mesh.and_then(|mesh| mesh.value("flutter")) {
            Some(siloxide::render::Value::Vec2(own)) => own.x,
            _ => 0.0,
        }
    };
    assert_eq!(flutters(&mut robot), 0.0);
    let start = robot.tree().global_transform(wall);
    let mut most: f32 = 0.0;
    for step in 0..60 {
        let mut place = start;
        place.translation.x += (step as f32 * 0.1).sin() * 0.3;
        robot.tree().set_global_transform(wall, place);
        robot.frame()?;
        most = most.max(flutters(&mut robot));
    }
    assert!(most > 0.001, "{most}");
    robot.wait(8.0)?;
    assert_eq!(flutters(&mut robot), 0.0, "it has come to rest");
    Ok(())
}

/// Someone who changes clothes has their head and their shadow on them already, which are no parts of the new body.
#[test]
fn what_someone_wears_does_not_swing_in_place_of_their_new_body() -> Checked {
    let content = with_loose_wall()?;
    let mut robot = content.robot()?;
    let asked = robot
        .tree()
        .with_resource::<Models, _>(|models, tree| models.ask(tree, "syn_r0"));
    let Some(Asked::Here(model)) = asked else {
        return Err("the room is not there".into());
    };
    let tree = robot.tree();
    let body = model.spawn(tree, tree.root(), Transform::default());
    let parts = model.parts(tree, body);
    let (first, ..) = *parts.first().ok_or("it has no parts")?;
    let other = tree.get::<Mesh3d>(first).ok_or("it has no mesh")?;
    let mut other = other.clone();
    // Another mesh than those of the body.
    let mesh = PackedMesh::new(&MeshData::cuboid(Vec3::splat(0.2)))?;
    other.instance.mesh = tree.renderer()?.create_mesh(mesh)?;
    let hat = tree.spawn_3d(body, "hat", Transform::default());
    tree.insert(hat, other);
    tree.change_model(body, &model.model);
    model.dress(tree, body);
    robot.frame()?;
    let tree = robot.tree();
    let swings = tree.iter::<Swing3d>().map(|(node, _)| node);
    let swings: Vec<_> = swings
        .filter(|node| tree.parent(*node) == Some(body))
        .map(|node| tree.name(node))
        .collect();
    assert_eq!(swings, ["far wall"]);
    Ok(())
}
