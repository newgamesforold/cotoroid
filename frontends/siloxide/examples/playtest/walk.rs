// SPDX-License-Identifier: GPL-3.0-or-later
//! Walking far: along the way that the core plans, through doors, and around whoever stands there.

use cotoroid_core::Path;
use cotoroid_protocol::{Affordance, EntityId, EntityKind, Position};
use cotoroid_siloxide::play::{Play, from_core};
use cotoroid_siloxide::ui::Shown;
use cotoroid_siloxide::ui::hud::menu;
use siloxide::prelude::*;

use crate::player::{NotRun, Player, Result};
use crate::steps::there;

/// Whether something else has begun that the bot should know of before the hand goes on.
fn interruption(player: &mut Player) -> Result<impl FnMut(&mut Player) -> Result<bool> + use<>> {
    fn state(player: &mut Player) -> Result<(u64, bool, Option<EntityId>)> {
        let stepper = &player.play()?.stepper;
        let leader = stepper.leader_index();
        let fights = leader.is_some_and(|own| stepper.entity_in_combat(own));
        Ok((stepper.module_serial(), fights, stepper.leader_id()))
    }
    let before = state(player)?;
    Ok(move |player: &mut Player| {
        let now = state(player)?;
        let begins = now.1 && !before.1;
        Ok(is_held_up(player) || now.0 != before.0 || now.2 != before.2 || begins)
    })
}

/// Walk to a place around everything that is in the way. Returns whether the player is there, and not stopped by something.
pub fn go(
    player: &mut Player,
    to: Position,
    mut is_near: impl FnMut(&mut Player) -> Result<bool>,
) -> Result<bool> {
    let mut stops = interruption(player)?;
    let mut problem = None;
    let mut ends = |player: &mut Player| {
        let is_so = stops(player).and_then(|stops| Ok((stops, stops || is_near(player)?)));
        is_so.unwrap_or_else(|why| {
            problem = Some(why);
            (true, true)
        })
    };
    let mut why = "nobody gets there on foot".into();
    let mut result = None;
    // Whoever gets stuck opens the door that is in the way, or steps aside and looks for the way again.
    'tries: for aside in 0..5 {
        let play = player.play()?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        let from = play.stepper.entity_view(leader).ok_or("nobody leads")?;
        let path = play.stepper.world.plan_path(from.position, to);
        let path = path.ok_or("there is no floor")?;
        let path =
            path.map_err(|why| NotRun::because(format!("there is no way on foot: {why:?}")))?;
        let mut corners = corners(&path);
        if is_shut(play, from.position, &corners, 3.0) {
            return Err(NotRun::because(SHUT));
        }
        let end = corners.len().saturating_sub(1);
        for corner in &mut corners[..end] {
            *corner = clear_of_edges(play, *corner);
        }
        for corner in corners {
            let place = from_core(corner);
            match player.go_to(place, |player| ends(player).1) {
                Ok(true) => {
                    result = Some(!ends(player).0);
                    break 'tries;
                }
                Ok(false) => {}
                Err(error) => {
                    let stands = player.stands()?;
                    let far = stands.distance(place);
                    let near = nearest(player)?;
                    why = format!("{error}: {far:.1} m are left, at {stands:.1}, by {near}").into();
                    if ends(player).0 {
                        result = Some(false);
                        break 'tries;
                    }
                    if !open_door(player)? {
                        player.step_aside(aside % 2 == 0)?;
                    }
                    continue 'tries;
                }
            }
        }
        result = Some(true);
        break;
    }
    if let Some(why) = problem {
        return Err(why);
    }
    result.ok_or(why)
}

/// The way turns right at the edge of the floor, where whoever steers by hand gets caught at a door frame. This is a step away from it, in
/// millimetres.
const CLEAR: i64 = 600;

fn clear_of_edges(play: &Play, corner: Position) -> Position {
    let own = [corner.x_mm, corner.y_mm, corner.z_mm].map(|part| part as i32);
    let floor = play.stepper.world.walkmesh();
    // In a narrow door there is no such place, but one that is less far away.
    let clear = [CLEAR, CLEAR / 2]
        .into_iter()
        .find_map(|far| floor?.clear_of_walls(own, far));
    let [x_mm, y_mm, z_mm] = clear.unwrap_or(own).map(i64::from);
    Position { x_mm, y_mm, z_mm }
}

/// The places in a row at which a way turns, and its end.
pub fn corners(path: &Path) -> Vec<Position> {
    let corners = path.corners.iter().map(|corner| {
        let [x_mm, y_mm, z_mm] = corner.map(i64::from);
        Position { x_mm, y_mm, z_mm }
    });
    corners.collect()
}

const SHUT: &str = "a door is in the way that does not open";

/// Whether a way that the core planned leads through a locked door. One that is so near to the end, in metres, does not count.
pub fn is_shut(play: &Play, from: Position, corners: &[Position], but: f32) -> bool {
    let list = there(play);
    let locked = list.iter().filter(|one| {
        let does_not_open = one.locked == Some(true) || one.action.is_none();
        one.kind == EntityKind::Door && one.open == Some(false) && does_not_open
    });
    let places = locked.filter_map(|one| {
        let index = play.stepper.index_of(one.target)?;
        Some(play.position(index))
    });
    let to = from_core(corners.last().copied().unwrap_or(from));
    let places: Vec<Vec3> = places.filter(|place| place.distance(to) >= but).collect();
    let mut start = from;
    corners.iter().any(|end| {
        let (a, b) = (from_core(start), from_core(*end));
        let is_near = places.iter().any(|place| {
            let share = (*place - a).dot(b - a) / (b - a).length_squared().max(0.001);
            place.distance(a.lerp(b, share.clamp(0.0, 1.0))) < 2.5
        });
        // Past a door at the side one still sees where one goes.
        // At the height of the chest, as the floor is in the way too.
        let raised = |place: Position| Position {
            z_mm: place.z_mm + 1200,
            ..place
        };
        let blocked = play
            .stepper
            .world
            .segment_blocked(raised(start), raised(*end));
        let is_so = is_near && blocked == Some(true);
        start = *end;
        is_so
    })
}

/// What is nearest to the leader, without its name.
fn nearest(player: &mut Player) -> Result<String> {
    let list = there(player.play()?);
    let near = list.iter().min_by_key(|one| one.distance_mm);
    Ok(near.map_or("nothing".to_owned(), |one| {
        let far = one.distance_mm as f32 / 1000.0;
        let (index, kind, open) = (one.target.index, one.kind, one.open);
        format!("{kind:?} {index} ({far:.1} m, open {open:?})")
    }))
}

/// Open the closed door before which the leader stands. Returns whether there was one, and fails if it stays closed.
pub fn open_door(player: &mut Player) -> Result<bool> {
    let list = there(player.play()?);
    let is_closed = |one: &&Affordance| {
        one.kind == EntityKind::Door && one.distance_mm < 4000 && one.open == Some(false)
    };
    let closed = list.iter().filter(is_closed);
    let Some(door) = closed.min_by_key(|one| one.distance_mm) else {
        return Ok(false);
    };
    if door.locked == Some(true) || door.action.is_none() {
        return Err(NotRun::because(SHUT));
    }
    let id = door.target;
    let index = player.play()?.stepper.index_of(id).ok_or("it is gone")?;
    player.point_at(index)?;
    player.click()?;
    if has_menu(player)? {
        player.choose("Try to open")?;
    }
    let mut passed = 0.0;
    while passed < 5.0 {
        let list = there(player.play()?);
        let own = list.iter().find(|one| one.target == id);
        if is_held_up(player) || own.is_none_or(|one| one.open == Some(true)) {
            // It needs a moment to be out of the way.
            player.robot.pass(0.5)?;
            return Ok(true);
        }
        player.robot.pass(0.2)?;
        passed += 0.2;
    }
    Err("the door in the way was clicked and stays closed".into())
}

/// Whether a menu over the world is open now, or in a moment.
pub fn has_menu(player: &mut Player) -> Result<bool> {
    player.robot.wait(0.1)?;
    Ok(menu::is_open(player.robot.tree()))
}

/// Whether something is shown over the world, or a message waits for an answer.
pub fn is_held_up(player: &mut Player) -> bool {
    player.shown() != Shown::World || player.robot.tree().is_modal()
}
