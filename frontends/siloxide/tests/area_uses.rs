// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mouse means in an area: only what offers something, and what a thing borrows that has nothing to see.

use crate::common;
use crate::look_support::{add_file, add_panel, cast, edit, mesh, show_all};
use crate::scripts_common::{E, call, compile, d};
use cotoroid_formats::gff::{LocString, LocSubstring, ResRef, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CameraOwner, EntityId, EntityKind};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::hud::floating_name;
use serde_json::json;
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::{Director3d, Outline3d};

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
fn move_thing(content: &common::Content, template: &str, to: [f32; 2]) -> Checked {
    move_in(content, "Placeable List", template, to)
}

fn move_in(content: &common::Content, kind: &str, template: &str, [x, y]: [f32; 2]) -> Checked {
    content.change("syn_area.git", |area| {
        let mut lists = area.fields.iter_mut();
        let list = lists.find(|field| field.label == kind);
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
fn a_creature_that_is_not_drawn_takes_no_click() -> Checked {
    for is_drawn in [true, false] {
        let content = content()?;
        if !is_drawn {
            content.change("syn_c.utc", |one| one.push("WillNotRender", Value::Byte(1)))?;
        }
        let mut robot = content.robot()?;
        robot.wait(0.3)?;
        let play = robot.tree().resource::<Play>().ok_or("no game")?;
        let mut all = 0..play.stepper.entity_count();
        let who = all.find(|one| play.stepper.entity_kind(*one) == Some(EntityKind::Creature));
        let who = who.ok_or("there is no creature")?;
        assert_eq!(play.stepper.entity_hidden(who), !is_drawn);
        let (id, chest) = (
            play.stepper.entity_id(who),
            play.position(who) + Vec3::Y * 1.0,
        );
        point_at(&mut robot, chest)?;
        assert_eq!(hovered(&mut robot), id.filter(|_| is_drawn));
    }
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
fn a_door_that_borrows_a_shape_glows_as_doors_do() -> Checked {
    let content = content()?;
    edit(&content, "syn_r0", |document| {
        add_panel(
            document,
            "far wall",
            ("ladder", [0.58, 0.29, -0.72], 0.14),
            json!({}),
            &json!({}),
        );
    })?;
    // A door without a model of its own.
    let mut doors = TwoDa::new(vec!["label".to_owned(), "modelname".to_owned()]);
    doors.push_row(vec![Some("syn".to_owned()), Some("syn_nomodel".to_owned())]);
    add_file(&content, "genericdoors.2da", &doors.to_binary()?)?;
    move_in(&content, "Door List", "syn_d", [1.0, 3.2])?;
    move_thing(&content, "syn_p", [3.5, 0.7])?;
    move_thing(&content, "syn_p2", [3.5, 3.5])?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.3)?;
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    let stepper = &play.stepper;
    let door = (0..stepper.entity_count())
        .find(|index| stepper.entity_kind(*index) == Some(EntityKind::Door))
        .and_then(|index| stepper.entity_id(index))
        .ok_or("no door")?;
    let room = cast(&mut robot).rooms[0].model.clone().ok_or("no room")?;
    let ladder = mesh(&mut robot, &room, "ladder");
    let glows = |robot: &mut Robot| {
        let shown = robot.tree().get::<Mesh3d>(ladder);
        shown.map_or(0, |own| own.instance.overlays.len())
    };
    let place = robot.tree().global_transform(ladder);
    point_at(
        &mut robot,
        place.transform_point3(Vec3::new(3.0, 1.5, -2.0)),
    )?;
    assert_eq!(hovered(&mut robot), Some(door));
    assert_eq!(glows(&mut robot), 1, "no glow");
    assert!(robot.tree().get::<Outline3d>(ladder).is_none(), "a line");
    robot.hover_at(Vec2::new(5.0, 260.0))?.wait(0.2)?;
    assert_eq!(glows(&mut robot), 0, "it stays");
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

#[test]
fn a_shake_in_a_conversation_moves_the_walls_as_far_as_the_faces() -> Checked {
    let content = common::Content::talk()?;
    // One pattern that is as strong as can be, until it is stopped.
    let columns = [
        "looping",
        "lsamples",
        "lmagnitude1",
        "ltime1",
        "lmagnitude2",
        "ltime2",
    ];
    let mut patterns = TwoDa::new(columns.map(str::to_owned).to_vec());
    let row = ["1", "2", "1.0", "0.0", "1.0", "1.0"];
    patterns.push_row(row.map(|cell| Some(cell.to_owned())).to_vec());
    add_file(&content, "rumble.2da", &patterns.to_binary()?)?;
    add_file(
        &content,
        "syn_shake.ncs",
        &compile(&[d("PlayRumblePattern", vec![E::I(0)])]),
    )?;
    // Only what a hook names is loaded. This never runs by itself.
    content.change("syn_c.utc", |person| {
        person.push("ScriptUserDefine", Value::ResRef(ResRef::new("syn_shake")));
    })?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let creature = (0..play.stepper.entity_count())
        .find(|index| play.stepper.entity_kind(*index) == Some(EntityKind::Creature))
        .ok_or("nobody is there")?;
    play.stepper.interact(creature)?;
    robot.wait_until("the scene", |robot| {
        let play = robot.tree().resource::<Play>().expect("a game");
        play.stepper.control().camera == CameraOwner::Content
    })?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let tick = play.stepper.tick().0 + 1;
    assert!(play.stepper.force_script(tick, "syn_shake", None));

    // How far a face and a wall go in the picture, at most, in parts of its height.
    let size = Vec2::new(480.0, 270.0);
    let (mut face, mut wall) = (0.0_f32, 0.0_f32);
    for _ in 0..20 {
        robot.wait(0.05)?;
        let tree = robot.tree();
        let (node, camera) = tree.iter::<Camera3d>().next().ok_or("no camera")?;
        let mut camera = camera.0;
        camera.transform = tree.global_transform(node);
        let director = tree.get::<Director3d>(node).ok_or("no director")?;
        let still = director.framing().ok_or("no picture")?;
        let moved = |away: f32| {
            let place = still.place + still.rotation * Vec3::NEG_Z * away;
            let pixel = camera.project(place, size).expect("it is ahead");
            pixel.distance(size / 2.0) / size.y
        };
        face = face.max(moved(1.5));
        wall = wall.max(moved(20.0));
    }
    assert!(wall > 0.002, "the walls move by {wall} only");
    assert!(face < 0.03, "the faces move by {face}");
    assert!((face - wall).abs() < wall * 0.05, "{face} and {wall}");
    Ok(())
}

/// A thing that can be used and has a name.
fn named(content: &common::Content, template: &str) -> Checked {
    useable(content, template)?;
    content.change(template, |thing| {
        thing.fields.retain(|field| field.label != "LocName");
        let name = LocSubstring {
            id: 0,
            text: "A thing".to_owned(),
        };
        let name = LocString {
            strref: None,
            substrings: vec![name],
        };
        thing.push("LocName", Value::LocString(name));
    })
}

/// Point at where the box of the hall is, and say where the name floats then.
fn name_over_the_box(robot: &mut Robot) -> Result<(Vec3, Vec3), BoxError> {
    let body = boxed(robot)?;
    let place = robot.tree().global_transform(body);
    point_at(robot, place.transform_point3(Vec3::Y * 0.35))?;
    let (name, _) = floating_name(robot.tree()).ok_or("no name")?;
    let around = robot.tree().model_bounds(body).ok_or("no box")?;
    Ok((
        name,
        Vec3::new(around.center().x, around.max.y, around.center().z),
    ))
}

#[test]
fn the_name_floats_over_what_is_borrowed() -> Checked {
    let content = content()?;
    named(&content, "syn_p2.utp")?;
    move_thing(&content, "syn_p2", [1.9, 3.5])?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let (name, top) = name_over_the_box(&mut robot)?;
    assert!(name.distance(top) < 0.01, "{name} is not at {top}");
    Ok(())
}

#[test]
fn the_name_floats_a_little_over_the_mark_of_what_has_nothing() -> Checked {
    let content = content()?;
    named(&content, "syn_p2.utp")?;
    // Far from the box of the hall.
    move_thing(&content, "syn_p2", [3.0, 2.0])?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let [_, point] = things(&mut robot)?;
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    let at = play.position(play.stepper.index_of(point).ok_or("no point")?);
    point_at(&mut robot, at + Vec3::Y * 0.5)?;
    assert_eq!(hovered(&mut robot), Some(point));
    let (name, _) = floating_name(robot.tree()).ok_or("no name")?;
    let over = at + Vec3::Y * 0.95;
    assert!(name.distance(over) < 0.01, "{name} is not at {over}");
    Ok(())
}
