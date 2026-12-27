// SPDX-License-Identifier: GPL-3.0-or-later
//! Which rooms are drawn, and who is drawn with them.

mod common;
mod look_support;

use cotoroid_siloxide::play::Play;
use look_support::{add_file, add_node, cast, edit};
use serde_json::json;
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
