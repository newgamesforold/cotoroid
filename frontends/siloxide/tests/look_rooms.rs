// SPDX-License-Identifier: GPL-3.0-or-later
//! Which rooms are drawn, and who is drawn with them.

use crate::common;
use crate::look_support::{add_file, add_node, add_panel, cast, edit, mesh};
use cotoroid_core::synthetic::undrawn_wall;
use cotoroid_protocol::{EntityKind, Position};
use cotoroid_siloxide::area::orbit::{DOOR, GLOW, ROOM, stops};
use cotoroid_siloxide::play::Play;
use serde_json::json;
use siloxide::asset::Ray;
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::InRoom3d;

type Checked = Result<(), BoxError>;

/// Which of the rooms are there now.
fn shown(robot: &mut Robot) -> Result<Vec<bool>, BoxError> {
    let rooms = cast(robot).rooms;
    let nodes = rooms
        .iter()
        .filter_map(|room| Some(room.model.as_ref()?.node));
    let nodes: Vec<NodeId> = nodes.collect();
    Ok(nodes
        .into_iter()
        .map(|node| robot.tree().is_shown(node))
        .collect())
}

#[test]
fn rooms_that_the_area_does_not_list_are_not_drawn() -> Checked {
    let content = common::Content::hall()?;
    let list =
        "syn_r0 1\r\n  syn_r1\r\nsyn_r1 2\r\n  syn_r0\r\n  syn_r2\r\nsyn_r2 1\r\n  syn_r1\r\n";
    add_file(&content, "syn_area.vis", list.as_bytes())?;
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    let play = robot.tree().resource::<Play>().ok_or("nobody plays")?;
    let leader = play.focus().ok_or("there is no leader")?;
    let here = play
        .stepper
        .footstep_room(leader)
        .ok_or("the leader is nowhere")?;
    assert_eq!(here, 0);
    assert_eq!(shown(&mut robot)?, [true, true, false]);
    // Whoever is in a room is only drawn with it.
    let members = cast(&mut robot).members;
    let tree = robot.tree();
    let rooms = members
        .iter()
        .filter(|member| tree.get::<InRoom3d>(member.holder).is_some());
    assert!(rooms.count() > 0);
    Ok(())
}

#[test]
fn a_rug_at_the_height_of_its_floor_lies_on_it() -> Checked {
    let content = common::Content::hall()?;
    edit(&content, "syn_r0", |document| {
        let nodes = document["nodes"].as_array();
        let mut nodes = nodes.into_iter().flatten();
        let floor = nodes.find(|node| node["name"] == "floor");
        let mesh = floor.expect("it has a floor")["mesh"].clone();
        add_node(document, json!({ "name": "rug", "mesh": mesh }));
    })?;
    let mut robot = content.robot()?;
    let room = cast(&mut robot).rooms[0].model.clone().ok_or("no room")?;
    let loaded = &room.model.model;
    let raised = ["floor", "rug"].map(|name| {
        let nodes = &loaded.model.nodes;
        let node = nodes.iter().position(|node| node.name == name)?;
        Some(loaded.raised(node, 0))
    });
    assert_eq!(raised, [Some(0), Some(1)]);
    Ok(())
}

#[test]
fn without_a_list_all_rooms_are_drawn() -> Checked {
    let content = common::Content::hall()?;
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    assert_eq!(shown(&mut robot)?, [true; 3]);
    Ok(())
}

#[test]
fn the_camera_stops_at_what_glows_only_where_it_would_go_through_a_wall() -> Checked {
    let content = common::Content::hall()?;
    // From 0 to 3 m along Y of the core, it has a wall that is not drawn.
    for (name, bytes) in undrawn_wall() {
        add_file(&content, &name, &bytes)?;
    }
    let size = 0.2;
    edit(&content, "syn_r0", |document| {
        for (name, z) in [("glass", 0.5), ("glow", -1.5)] {
            let place = [3.5 - 3.0 * size, 1.2, z];
            let material = json!({ "extras": { "kotor": { "blending": "additive" } } });
            let own = json!({});
            add_panel(document, "floor", (name, place, size), material, &own);
        }
    })?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let room = cast(&mut robot).rooms[0].model.clone();
    let room = room.ok_or("there is no room")?;
    for (name, is_glass) in [("glass", true), ("glow", false)] {
        let part = mesh(&mut robot, &room, name);
        let tree = robot.tree();
        let middle = tree
            .global_transform(part)
            .transform_point3(Vec3::new(3.0, 0.0, 0.0));
        // Up through it, from this side of the wall to the other one.
        let step = Vec3::new(0.6, 0.6, 0.0);
        let (from, to) = (middle - step, middle + step);
        let play = tree.resource::<Play>().ok_or("nobody plays")?;
        let mask = stops(tree, room.node, &play.stepper, from, [from, to]);
        let expected = if is_glass {
            ROOM | DOOR | GLOW
        } else {
            ROOM | DOOR
        };
        assert_eq!(mask, expected, "{name}");
        let (ray, far) = Ray::between(from, to);
        let meets = |mask| tree.cast_ray(room.node, &ray, far, mask).is_some();
        assert_eq!(meets(mask), is_glass, "{name}");
        assert!(!meets(ROOM), "nothing else meets the {name}");
    }
    Ok(())
}

#[test]
fn what_stands_between_two_rooms_is_drawn_with_either() -> Checked {
    let content = common::Content::hall()?;
    let list = "syn_r0 0\r\nsyn_r1 0\r\nsyn_r2 0\r\n";
    add_file(&content, "syn_area.vis", list.as_bytes())?;
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    let play = robot.tree().resource_mut::<Play>();
    let stepper = &mut play.ok_or("nobody plays")?.stepper;
    let leader = stepper.leader_id().ok_or("there is no leader")?;
    let mut all = 0..stepper.entity_count();
    let thing = all.find(|index| stepper.entity_kind(*index) == Some(EntityKind::Placeable));
    let thing = thing.and_then(|index| stepper.entity_id(index));
    let thing = thing.ok_or("there is nothing")?;
    let at = |x_mm, y_mm| Position {
        x_mm,
        y_mm,
        z_mm: 0,
    };
    // Beside the floor, between the first two rooms.
    assert!(stepper.world.test_set_position(thing, at(6250, 4200)));
    for (x, rooms) in [(1000, [true, false, false]), (9500, [false, true, false])] {
        let play = robot.tree().resource_mut::<Play>();
        let world = &mut play.ok_or("nobody plays")?.stepper.world;
        assert!(world.test_set_position(leader, at(x, 2000)));
        robot.wait(0.6)?;
        assert_eq!(shown(&mut robot)?, rooms);
        let members = cast(&mut robot).members;
        let member = members.iter().find(|member| member.id == Some(thing));
        let holder = member.ok_or("it is not there")?.holder;
        assert!(robot.tree().is_shown(holder), "the leader is at {x}");
        // Long enough for it to have its room, and not to be about to look for another one.
        robot.wait(2.0)?;
    }
    Ok(())
}
