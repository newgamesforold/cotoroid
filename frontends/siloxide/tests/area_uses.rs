// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mouse means in an area: only what offers something, and what a thing borrows that has nothing to see.

use crate::common;
use crate::look_support::{add_file, add_panel, cast, edit, mesh, show_all};
use crate::scripts_common::{E, call, compile, d};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_protocol::{CameraOwner, EntityId, EntityKind};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::play::Play;
use serde_json::json;
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::Outline3d;

type Checked = Result<(), BoxError>;

/// What scripts can call. Without it nobody can do anything with anything.
const NSS: &[u8] =
    include_bytes!("../../../crates/cotoroid-core/tests/fixtures/synthetic_world.nss");

fn content() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    add_file(&content, "nwscript.nss", NSS)?;
    Ok(content)
}

fn useable(content: &common::Content, template: &str) -> Checked {
    content.change(template, |thing| {
        for name in ["Useable", "HasInventory"] {
            thing.fields.retain(|field| field.label != name);
            thing.push(name, Value::Byte(1));
        }
    })
}

/// Put what is placed with this template somewhere else, in metres of the core.
fn move_thing(content: &common::Content, template: &str, [x, y]: [f32; 2]) -> Checked {
    content.change("syn_area.git", |area| {
        let mut lists = area.fields.iter_mut();
        let list = lists.find(|field| field.label == "Placeable List");
        let Some(Value::List(things)) = list.map(|field| &mut field.value) else {
            return;
        };
        for thing in things {
            let is_it = thing.fields.iter().any(|field| {
                field.label == "TemplateResRef"
                    && matches!(&field.value, Value::ResRef(name) if *name == ResRef::new(template))
            });
            if !is_it {
                continue;
            }
            for field in &mut thing.fields {
                match field.label.as_str() {
                    "X" => field.value = Value::Float(x),
                    "Y" => field.value = Value::Float(y),
                    _ => {}
                }
            }
        }
    })
}

/// The box of the hall, which is the first thing placed, and the use point, which has no model.
fn things(robot: &mut Robot) -> Result<[EntityId; 2], BoxError> {
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    let stepper = &play.stepper;
    let placed = (0..stepper.entity_count())
        .filter(|index| stepper.entity_kind(*index) == Some(EntityKind::Placeable));
    let ids: Vec<EntityId> = placed
        .filter_map(|index| stepper.entity_id(index))
        .collect();
    Ok([ids[0], ids[1]])
}

/// The body of the box of the hall.
fn boxed(robot: &mut Robot) -> Result<NodeId, BoxError> {
    let mut bodies = cast(robot).members.into_iter().filter_map(|one| one.body);
    let found = bodies.find(|body| {
        let nodes = &body.model.model.model.nodes;
        nodes.iter().any(|node| node.name == "syn_mp")
    });
    Ok(found.ok_or("there is no box")?.node)
}

fn point_at(robot: &mut Robot, place: Vec3) -> Checked {
    let size = Vec2::new(480.0, 270.0);
    let tree = robot.tree();
    let camera = tree.iter::<Camera3d>().next().ok_or("there is no camera")?;
    let (node, mut camera) = (camera.0, camera.1.0);
    camera.transform = tree.global_transform(node);
    let pixel = camera.project(place, size).ok_or("it is not ahead")?;
    robot.hover_at(pixel)?.wait(0.2)?;
    Ok(())
}

fn hovered(robot: &mut Robot) -> Option<EntityId> {
    let view = robot.tree().resource::<View>();
    view.and_then(|view| view.hovered)
}

#[test]
fn what_offers_nothing_takes_no_click() -> Checked {
    // The box of the hall cannot be used.
    let content = content()?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let body = boxed(&mut robot)?;
    let middle = robot
        .tree()
        .global_transform(body)
        .transform_point3(Vec3::Y * 0.35);
    point_at(&mut robot, middle)?;
    assert_eq!(hovered(&mut robot), None);
    Ok(())
}

#[test]
fn a_use_point_borrows_the_body_beside_it() -> Checked {
    let content = content()?;
    useable(&content, "syn_p2.utp")?;
    move_thing(&content, "syn_p2", [1.9, 3.5])?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let [_, point] = things(&mut robot)?;
    let body = boxed(&mut robot)?;
    let middle = robot
        .tree()
        .global_transform(body)
        .transform_point3(Vec3::Y * 0.35);
    point_at(&mut robot, middle)?;
    assert_eq!(hovered(&mut robot), Some(point));
    assert!(robot.tree().get::<Outline3d>(body).is_some(), "no line");
    robot.hover_at(Vec2::new(5.0, 260.0))?.wait(0.2)?;
    assert!(robot.tree().get::<Outline3d>(body).is_none());
    Ok(())
}

#[test]
fn a_use_point_borrows_what_the_room_has_at_its_place() -> Checked {
    let content = content()?;
    useable(&content, "syn_p2.utp")?;
    // A small thing of the room, 1 m along it and 3 m in.
    edit(&content, "syn_r0", |document| {
        add_panel(
            document,
            "far wall",
            ("ladder", [0.58, 0.29, -0.72], 0.14),
            json!({}),
            &json!({}),
        );
    })?;
    move_thing(&content, "syn_p2", [1.0, 3.2])?;
    move_thing(&content, "syn_p", [3.5, 0.7])?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.3)?;
    let [_, point] = things(&mut robot)?;
    let room = cast(&mut robot).rooms[0].model.clone().ok_or("no room")?;
    let ladder = mesh(&mut robot, &room, "ladder");
    let place = robot.tree().global_transform(ladder);
    point_at(
        &mut robot,
        place.transform_point3(Vec3::new(3.0, 1.5, -2.0)),
    )?;
    assert_eq!(hovered(&mut robot), Some(point));
    assert!(robot.tree().get::<Outline3d>(ladder).is_some(), "no line");
    Ok(())
}

#[test]
fn the_camera_follows_the_leader_who_turns_after_a_scene() -> Checked {
    let content = common::Content::talk()?;
    let place = call("Location", vec![E::V(2.5, 3.0, 0.0), E::F(0.0)]);
    add_file(
        &content,
        "syn_away.ncs",
        &compile(&[d("JumpToLocation", vec![place])]),
    )?;
    add_file(
        &content,
        "syn_turn.ncs",
        &compile(&[d("SetFacing", vec![E::F(200.0)])]),
    )?;
    // Only what a hook names is loaded. These never run by themselves.
    content.change("syn_c.utc", |person| {
        for (hook, script) in [
            ("ScriptUserDefine", "syn_away"),
            ("ScriptRested", "syn_turn"),
        ] {
            person.push(hook, Value::ResRef(ResRef::new(script)));
        }
    })?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let owner = |robot: &mut Robot| {
        let play = robot.tree().resource::<Play>().expect("a game");
        play.stepper.control().camera
    };
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let creature = (0..play.stepper.entity_count())
        .find(|index| play.stepper.entity_kind(*index) == Some(EntityKind::Creature))
        .ok_or("nobody is there")?;
    play.stepper.interact(creature)?;
    robot.wait_until("the scene", |robot| owner(robot) == CameraOwner::Content)?;
    // The scene takes the leader far from where the camera left them.
    let force = |robot: &mut Robot, script: &str| {
        let play = robot.tree().resource_mut::<Play>().expect("a game");
        let tick = play.stepper.tick().0 + 1;
        assert!(play.stepper.force_script(tick, script, None), "{script}");
    };
    force(&mut robot, "syn_away");
    robot.wait(0.2)?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper.abort_conversation()?;
    robot.wait_until("the end", |robot| owner(robot) != CameraOwner::Content)?;
    robot.wait(0.1)?;
    force(&mut robot, "syn_turn");
    robot.wait(0.3)?;

    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    let player = play.stepper.player_index().ok_or("no player")?;
    let facing = play
        .stepper
        .interpolated_yaw(player, 1.0)
        .ok_or("no facing")? as f32;
    let leader = play.position(player);
    let view = robot.tree().resource::<View>().ok_or("no view")?;
    let back = view.camera.transform.translation;
    let back = Vec2::new(back.x - leader.x, back.z - leader.z).normalize();
    let behind = Vec2::new(facing.sin(), facing.cos());
    assert!(back.dot(behind) > 0.99, "{back} is not behind {behind}");
    Ok(())
}
