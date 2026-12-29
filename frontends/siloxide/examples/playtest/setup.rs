// SPDX-License-Identifier: GPL-3.0-or-later
//! How the leader gets to where a step begins. This is the only place that touches the game itself: it begins an area,
//! puts the leader somewhere in it, and gives them things. After that a step has only the mouse, the keys and the gamepad.

use cotoroid_protocol::{EntityId, EntityKind, Position};
use cotoroid_siloxide::menu::{self, Program};
use cotoroid_siloxide::play::Play;

use crate::plan;
use crate::player::{NotRun, Player, Result};

/// How many ways around a thing are tried.
const WAYS: u32 = 16;

/// A place to stand, and how far one walks to it from where the leader is.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    pub at: Position,
    pub far_mm: u64,
}

pub fn ground(one: Position, other: Position) -> f64 {
    let (x, y) = (one.x_mm - other.x_mm, one.y_mm - other.y_mm);
    ((x * x + y * y) as f64).sqrt()
}

/// Places that one can walk to, so many metres from another, the best first.
pub fn around(play: &Play, middle: Position, metres: &[f64]) -> Vec<Spot> {
    let stepper = &play.stepper;
    let from = stepper
        .leader_index()
        .and_then(|leader| stepper.entity_view(leader));
    let Some(from) = from.map(|view| view.position) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for far in metres {
        for way in 0..WAYS {
            let turn = f64::from(way) * std::f64::consts::TAU / f64::from(WAYS);
            let wanted = Position {
                x_mm: middle.x_mm + (turn.cos() * far * 1000.0) as i64,
                y_mm: middle.y_mm + (turn.sin() * far * 1000.0) as i64,
                z_mm: middle.z_mm,
            };
            let Some(Ok(path)) = stepper.world.plan_path(from, wanted) else {
                continue;
            };
            let Some([x, y, z]) = path.corners.last().map(|end| end.map(i64::from)) else {
                continue;
            };
            let at = Position {
                x_mm: x,
                y_mm: y,
                z_mm: z,
            };
            // On another floor, or only near what was wanted.
            if ground(at, wanted) < 100.0 && (z - middle.z_mm).abs() < 1500 {
                let far_mm = path.length_mm;
                found.push(Spot { at, far_mm });
            }
        }
    }
    // Where the camera has room behind the leader, who looks at the middle, before where it is pressed to a wall.
    found.sort_by_key(|spot| (!has_room(play, middle, spot.at), spot.far_mm));
    found
}

/// Whether one could walk straight back from the middle for as far as the camera stands behind the leader, with no other
/// door near.
fn has_room(play: &Play, middle: Position, at: Position) -> bool {
    const BEHIND: f64 = 3.5;
    let far = ground(at, middle).max(1.0);
    let back = |own: i64, middle: i64| own + ((own - middle) as f64 / far * BEHIND * 1000.0) as i64;
    let behind = Position {
        x_mm: back(at.x_mm, middle.x_mm),
        y_mm: back(at.y_mm, middle.y_mm),
        z_mm: at.z_mm,
    };
    // The way may lead through a door, and the camera would then be behind it.
    let stepper = &play.stepper;
    let is_by_a_door = (0..stepper.entity_count())
        .filter(|index| stepper.entity_kind(*index) == Some(EntityKind::Door))
        .filter_map(|index| stepper.entity_view(index))
        .any(|door| ground(door.position, middle) > 100.0 && ground(door.position, at) < 5000.0);
    if is_by_a_door {
        return false;
    }
    let path = stepper.world.plan_path(at, behind);
    path.is_some_and(|path| path.is_ok_and(|path| (path.length_mm as f64) < BEHIND * 1050.0))
}

/// Places near a thing from which it can be used.
pub fn spots(play: &Play, index: usize) -> Vec<Spot> {
    let view = play.stepper.entity_view(index);
    view.map_or_else(Vec::new, |view| {
        around(play, view.position, &[2.2, 3.0, 4.0])
    })
}

/// The mines of the area that nobody has touched, found or not.
pub fn mines(play: &Play) -> Vec<EntityId> {
    let stepper = &play.stepper;
    let all = (0..stepper.entity_count()).filter_map(|index| stepper.entity_id(index));
    all.filter(|id| {
        let is_floor = stepper.index_of(*id).is_some_and(|index| {
            !matches!(
                stepper.entity_kind(index),
                Some(EntityKind::Door | EntityKind::Placeable)
            )
        });
        let info = stepper.world.trap_info(*id);
        is_floor && info.is_some_and(|info| info.armed && !info.laid && info.disarmable)
    })
    .collect()
}

/// How far an area reaches from its middle, in the direction of a place.
pub fn reach_mm(area: &[Position], middle: Position, towards: Position) -> i64 {
    let at = |one: Position| {
        let (x, y) = (one.x_mm - middle.x_mm, one.y_mm - middle.y_mm);
        (x as f64, y as f64)
    };
    let cross = |one: (f64, f64), other: (f64, f64)| one.0 * other.1 - one.1 * other.0;
    let far = ground(middle, towards).max(1.0);
    let way = at(towards);
    let way = (way.0 / far, way.1 / far);
    let next = area.iter().cycle().skip(1);
    let reaches = area.iter().zip(next).filter_map(|(from, to)| {
        let (from, to) = (at(*from), at(*to));
        let side = (to.0 - from.0, to.1 - from.1);
        let turn = cross(way, side);
        let (reach, along) = (cross(from, side) / turn, cross(from, way) / turn);
        (turn.abs() > 1e-6 && reach >= 0.0 && (0.0..=1.0).contains(&along)).then_some(reach)
    });
    reaches.fold(0.0, f64::max) as i64
}

/// Begin an area anew, and wait until the player has control in it.
pub fn enter(player: &mut Player, module: &str) -> Result {
    let is_there = player.robot.tree().resource::<Play>().is_some();
    if player.has_begun {
        let program = player.robot.tree().resource_mut::<Program>();
        let program = program.ok_or("there is no program")?;
        module.clone_into(&mut program.options.module);
        plan::abilities(&player.step).clone_into(&mut program.options.pc_abilities);
        menu::new_game(player.robot.tree(), None);
        player.robot.wait(0.5)?;
    } else if is_there {
        return Err("the program began with another area".into());
    }
    player.has_begun = true;
    player.arrive()?;
    player.tell("the area is there");
    player.take_control()?;
    player.tell("the player has control");
    Ok(())
}

/// Put the leader somewhere, without walking there.
pub fn stand(player: &mut Player, at: Position) -> Result {
    for _ in 0..4 {
        let play = player.play_mut()?;
        let leader = play.stepper.leader_id().ok_or("nobody leads")?;
        if !play.stepper.world.test_set_position(leader, at) {
            return Err("the leader cannot be put anywhere".into());
        }
        player.tell("the leader was put somewhere");
        // The camera follows, and whatever begins there begins.
        player.robot.pass(1.0)?;
        player.take_control()?;
        // A scene that began there may have led the leader away.
        let play = player.play()?;
        let own = play.stepper.leader_index();
        let own = own.and_then(|own| play.stepper.entity_view(own));
        if own.is_some_and(|own| ground(own.position, at) < 500.0) {
            return Ok(());
        }
    }
    Err(NotRun::because("the leader is led away from there"))
}

/// Put the leader where a thing can be seen and used.
pub fn stand_before(player: &mut Player, id: EntityId, metres: &[f64]) -> Result {
    let play = player.play()?;
    let index = play.stepper.index_of(id).ok_or("it is gone")?;
    let place = play.stepper.entity_view(index).ok_or("it is gone")?;
    let spots = around(play, place.position, metres);
    for spot in spots.iter().take(12) {
        stand(player, spot.at)?;
        let list = player.play()?.stepper.affordances();
        let own = list.iter().find(|one| one.target == id);
        if own.is_some_and(|own| own.action.is_some() && own.line_of_sight != Some(false)) {
            return Ok(());
        }
    }
    Err(NotRun::because(format!(
        "nobody can stand before it: {} places were tried",
        spots.len().min(12)
    )))
}

/// Put something into the leader's pack.
pub fn give(player: &mut Player, template: &str, count: i32) -> Result {
    let play = player.play_mut()?;
    let leader = play.stepper.leader_id().ok_or("nobody leads")?;
    let given = play.stepper.world.create_item_on(template, leader, count);
    given.map_err(|why| NotRun::because(format!("there is no {template} to give: {why:?}")))?;
    player.robot.pass(0.2)?;
    Ok(())
}
