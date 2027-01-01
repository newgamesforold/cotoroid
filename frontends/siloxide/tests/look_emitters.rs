// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes out of the emitters of models.

use crate::common;
use crate::look_support::{add_node, add_picture, bone, cast, edit, emitter, show_all};
use cotoroid_siloxide::area::props::{self, How, Put};
use cotoroid_siloxide::area::sprites;
use cotoroid_siloxide::play::Play;
use serde_json::json;
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::Beam3d;

type Checked = Result<(), BoxError>;

/// The hall, with smoke, a sign, two lights and a bolt in its first room, and sparks on what the player holds.
fn content() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    add_picture(&content, "puff", 32, |x, y| {
        let away = (x as f32 - 15.5).hypot(y as f32 - 15.5) / 16.0;
        let there = (1.0 - away).clamp(0.0, 1.0);
        [255, 255, 255, (there * 255.0) as u8]
    })?;
    // Four pictures on one sheet: red, green, blue and yellow.
    add_picture(&content, "sheet", 32, |x, y| match (x < 16, y < 16) {
        (true, true) => [255, 40, 40, 255],
        (false, true) => [40, 255, 40, 255],
        (true, false) => [40, 40, 255, 255],
        (false, false) => [255, 255, 40, 255],
    })?;
    let still = |frame: u32| {
        json!({
            "sizestart": [0.5], "sizestart_y": [1.0], "alphastart": [0.8], "colorstart": [1.0, 1.0, 1.0],
            "framestart": [frame], "lifeexp": [-1.0],
        })
    };
    let sheet = |render: &str, blend: &str| {
        json!({
            "update": "single", "render": render, "blend": blend, "texture_uri": "../textures/sheet.dds",
            "x_grid": 2, "y_grid": 2, "depth_texture": null, "flags": 0,
        })
    };
    let fountain = json!({
        "update": "fountain", "render": "normal", "blend": "lighten", "texture_uri": "../textures/puff.dds",
        "x_grid": 1, "y_grid": 1, "depth_texture": null, "flags": 0,
    });
    let burst = {
        let mut burst = fountain.clone();
        burst["update"] = json!("explosion");
        burst
    };
    let glow = json!({
        "birthrate": [20.0], "lifeexp": [1.0], "sizestart": [0.3], "sizemid": [0.4], "sizeend": [0.1],
        "velocity": [1.0], "randvel": [0.3], "spread": [0.5],
        "colorstart": [1.0, 0.6, 0.1], "colormid": [1.0, 0.3, 0.1], "colorend": [0.6, 0.1, 0.1],
    });
    edit(&content, "syn_r0", |document| {
        add_node(
            document,
            emitter("flame", [2.0, 0.2, -1.0], fountain.clone(), glow.clone()),
        );
        for (name, place, frame) in [("sign", 3.0, 0), ("sign2", 3.8, 1)] {
            let own = sheet("aligned_to_world_z", "normal");
            add_node(
                document,
                emitter(name, [place, 1.2, -1.2], own, still(frame)),
            );
        }
        let own = sheet("billboard_to_world_z", "normal");
        add_node(document, emitter("mark", [3.4, 0.05, 0.0], own, still(2)));
        let own = sheet("normal", "lighten");
        add_node(document, emitter("lit", [1.0, 1.6, -1.2], own, still(3)));
        add_node(
            document,
            emitter(
                "off",
                [1.0, 1.6, -1.2],
                sheet("normal", "lighten"),
                json!({
                    "sizestart": [1.0], "birthrate": [0.0],
                }),
            ),
        );
        add_node(
            document,
            emitter("boom", [1.5, 1.0, 0.0], burst.clone(), glow.clone()),
        );
        let bolt = json!({ "update": "lightning" });
        let index = add_node(
            document,
            emitter(
                "bolt",
                [0.5, 2.0, -1.5],
                bolt,
                json!({
                    "sizestart": [0.1], "lightningradius": [0.2],
                }),
            ),
        );
        let nodes = document["nodes"].as_array_mut().expect("it has nodes");
        let end = nodes.len();
        nodes.push(json!({
            "name": "bolt end", "translation": [2.0, -0.5, 0.0],
            "extras": { "kotor": { "type": "reference", "reference": { "model": "" } } },
        }));
        nodes[index]["children"] = json!([end]);
        // A clip that goes on all the time lets one light come and go, and the burst go off.
        let clips = json!([{
            "name": "animloop01", "samplers": [], "channels": [],
            "extras": { "kotor": {
                "length": 2.0, "events": [[0.5, "detonate"]],
                "emitter_tracks": [{
                    "name": "lit", "controller": "birthrate", "columns": 1,
                    "times": [0.0, 1.0, 1.01, 2.0], "values": [0.0, 0.0, 1.0, 1.0],
                }],
            }},
        }]);
        document["animations"] = clips;
    })?;
    let sparks = json!({ "birthrate": [30.0], "lifeexp": [0.5], "sizemid": [0.1], "velocity": [0.5], "spread": [3.0] });
    edit(&content, common::hall::BLADE, |document| {
        add_node(
            document,
            emitter("sparks", [0.0, 0.9, 0.0], fountain.clone(), sparks),
        );
    })?;
    Ok(content)
}

fn living(robot: &mut Robot, node: NodeId) -> usize {
    let particles = robot.tree().get::<Particles3d>(node);
    particles.map_or(0, |own| own.particles.living().count())
}

#[test]
fn rooms_show_what_their_emitters_throw() -> Checked {
    // Models are read when something needs them, so the files have to stay.
    let content = content()?;
    let mut robot = content.robot()?;
    let room = cast(&mut robot).rooms[0]
        .model
        .clone()
        .ok_or("there is no room")?;
    robot.wait(0.2)?;
    let flame = bone(&mut robot, &room, "flame");
    // It has burnt for a while when one comes in.
    assert!(
        living(&mut robot, flame) >= 15,
        "only {} particles",
        living(&mut robot, flame)
    );
    let thrown = robot.tree().get::<Particles3d>(flame);
    assert!(
        thrown.is_some_and(|thrown| thrown.instance.sort_by_origin),
        "it would change places with its neighbour as its puffs come and go"
    );
    let off = bone(&mut robot, &room, "off");
    assert!(robot.tree().get::<Mesh3d>(off).is_none(), "it is never lit");
    let bolt = bone(&mut robot, &room, "bolt");
    assert!(robot.tree().get::<Beam3d>(bolt).is_some());
    // What never changes is drawn in one go: the two signs, and the mark on the floor.
    let children = robot.tree().children(room.node).to_vec();
    let batches = children.into_iter().filter(|node| {
        let mesh = robot.tree().get::<Mesh3d>(*node);
        mesh.is_some_and(|mesh| mesh.instance.copies.is_some())
    });
    assert_eq!(batches.count(), 2);
    Ok(())
}

#[test]
fn clips_switch_emitters_and_let_bursts_go_off() -> Checked {
    // Models are read when something needs them, so the files have to stay.
    let content = content()?;
    let mut robot = content.robot()?;
    let room = cast(&mut robot).rooms[0]
        .model
        .clone()
        .ok_or("there is no room")?;
    let (lit, boom) = (
        bone(&mut robot, &room, "lit"),
        bone(&mut robot, &room, "boom"),
    );
    let (mut seen, mut most) = ([false; 2], 0);
    for _ in 0..130 {
        robot.frame()?;
        seen[usize::from(robot.tree().visible(lit))] = true;
        most = most.max(living(&mut robot, boom));
    }
    assert_eq!(
        seen,
        [true, true],
        "it is out for one half of the clip, and lit for the other"
    );
    assert_eq!(most, 20, "all at once");
    // An effect may ask for it as well.
    assert_eq!(sprites::burst(robot.tree(), room.node, None), 1);
    Ok(())
}

#[test]
fn any_model_can_be_put_into_the_scene() -> Checked {
    // Models are read when something needs them, so the files have to stay.
    let content = content()?;
    let mut robot = content.robot()?;
    let stage = cast(&mut robot).stage;
    let place = Transform::at(Vec3::new(3.0, 1.0, 0.0));
    let part = loop {
        match props::put(
            robot.tree(),
            stage,
            common::hall::BLADE,
            place,
            &How::default(),
        ) {
            Put::Here(part) => break part,
            Put::Wait => _ = robot.frame()?,
            Put::Never => return Err("the cache has it".into()),
        }
    };
    robot.wait(0.3)?;
    let sparks = bone(&mut robot, &part, "sparks");
    assert!(living(&mut robot, sparks) > 0);
    robot.tree().free(part.node);
    robot.wait(0.1)?;
    assert!(!robot.tree().contains(sparks));
    let none = props::put(robot.tree(), stage, "no such model", place, &How::default());
    assert!(matches!(none, Put::Never));
    Ok(())
}

/// Not a check, but a way to look: `COTOROID_PICTURE=file.png cargo test --test integration look_emitters::picture -- --ignored`.
#[test]
#[ignore = "it writes a file for someone to look at"]
fn picture() -> Checked {
    let path = std::env::var("COTOROID_PICTURE")?;
    let mut content = content()?;
    content.size = Vec2::new(960.0, 540.0);
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(1.5)?;
    robot.save_picture(path)?;
    Ok(())
}

#[test]
fn in_tactical_pause_everything_of_the_world_stands_still() -> Checked {
    let content = content()?;
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let stage = cast(&mut robot).stage;
    let camera = cast(&mut robot).camera;
    let room = cast(&mut robot).rooms[0].model.clone();
    let flame = bone(&mut robot, &room.ok_or("there is no room")?, "flame");
    let pause = |robot: &mut Robot, is_on: bool| {
        let play = robot.tree().resource_mut::<Play>().ok_or("nobody plays")?;
        play.stepper.set_tactical_pause(is_on);
        robot.wait(0.2).map(|_| ()).map_err(BoxError::from)
    };
    pause(&mut robot, true)?;
    let oldest = |robot: &mut Robot| {
        let particles = robot.tree().get::<Particles3d>(flame);
        let living = particles.map(|own| own.particles.living().map(|one| one.age));
        living.map_or(0.0, |ages| ages.fold(0.0, f32::max))
    };
    let then = (robot.tree().world_time(stage), oldest(&mut robot));
    robot.wait(1.0)?;
    assert_eq!((robot.tree().world_time(stage), oldest(&mut robot)), then);
    // Whoever walks in it, and what they carry, as well as the rooms.
    assert_eq!(robot.tree().speed_at(stage), 0.0);
    assert!(robot.tree().speed_at(camera) > 0.0, "the camera goes on");
    pause(&mut robot, false)?;
    assert!(robot.tree().world_time(stage) > then.0);
    Ok(())
}
