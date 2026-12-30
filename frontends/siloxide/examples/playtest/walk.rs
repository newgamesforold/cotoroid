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

/// Walk to a place around everything that is in the way, and up to a locked door before it if that is wanted. Returns whether the player is
/// there, and not stopped by something.
pub fn go(
    player: &mut Player,
    to: Position,
    to_door: bool,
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
        // Whoever wants to get to the door itself may.
        if let Some((at, door)) = shut(play, from.position, &corners, 1.0) {
            if to_door {
                // Whoever wants to be behind it walks up to it.
                for corner in corners {
                    let is_there = |player: &mut Player| {
                        let near = player.stands().is_ok_and(|own| own.distance(at) < 3.0);
                        near || ends(player).1
                    };
                    if player.go_to(from_core(corner), is_there).unwrap_or(true) {
                        break;
                    }
                }
                player.robot.pass(0.5)?;
            }
            return Err(NotRun::because(format!("{SHUT}: {door}")));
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
                    if !open_door(player, place)? {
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

/// Go to the side of the way to a place, further each time, and a little back. The way that the core plans here knows the walls and not
/// what stands on the floor, such as a speeder in which the leader is caught.
pub fn go_around(player: &mut Player, to: Position, round: usize) -> Result {
    let stands = player.stands()?;
    let play = player.play()?;
    let leader = play.stepper.leader_index().ok_or("nobody leads")?;
    let from = play.stepper.entity_view(leader).ok_or("nobody leads")?;
    let world = &play.stepper.world;
    let path = world
        .plan_path(from.position, to)
        .and_then(|path| path.ok());
    let path = path.ok_or("there is no way on foot")?;
    let next = corners(&path).into_iter().map(from_core);
    let ahead = next.map(|corner| corner - stands);
    let ahead = ahead.map(|way| Vec3::new(way.x, 0.0, way.z));
    let ahead = ahead.into_iter().find(|way| way.length() > 1.0);
    let ahead = ahead.map_or(Vec3::NEG_Z, Vec3::normalize);
    let right = Vec3::new(-ahead.z, 0.0, ahead.x);
    let sides = [4.0, -4.0, 6.0, -6.0, 9.0, -9.0].map(|far| stands + right * far - ahead * 2.0);
    // Where there is floor, and no wall between.
    let is_free = |place: &Vec3| {
        let way = world.plan_path(from.position, to_core(*place));
        let far = place.distance(stands) * 1200.0;
        matches!(way, Some(Ok(path)) if path.length_mm as f32 <= far)
    };
    let sides: Vec<_> = sides.into_iter().filter(is_free).collect();
    let Some(side) = sides.get(round % sides.len().max(1)) else {
        return player.step_aside(round % 2 == 0);
    };
    // Something may be in the way there too. Then the next one is tried from wherever that is.
    _ = player.go_to(*side, |_| false);
    Ok(())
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

/// The locked door through which a way leads that the core planned. One that is so near to the end, in metres, does not count.
pub fn shut(play: &Play, from: Position, corners: &[Position], but: f32) -> Option<(Vec3, String)> {
    let list = there(play);
    let locked = list.iter().filter(|one| {
        let does_not_open = one.locked == Some(true) || one.action.is_none();
        one.kind == EntityKind::Door && one.open == Some(false) && does_not_open
    });
    let places = locked.filter_map(|one| {
        let index = play.stepper.index_of(one.target)?;
        let text = format!(
            "{} (locked {:?}, {:?})",
            one.target.index, one.locked, one.action
        );
        Some((play.position(index), text))
    });
    let to = from_core(corners.last().copied().unwrap_or(from));
    let places: Vec<_> = places
        .filter(|(place, _)| place.distance(to) >= but)
        .collect();
    // At the height of the chest, as the floor is in the way too.
    let at = |start: Position, end: Position, share: f32| {
        let part = |a: i64, b: i64| a + ((b - a) as f32 * share) as i64;
        Position {
            x_mm: part(start.x_mm, end.x_mm),
            y_mm: part(start.y_mm, end.y_mm),
            z_mm: part(start.z_mm, end.z_mm) + 1200,
        }
    };
    let mut start = from;
    corners.iter().find_map(|end| {
        let (a, b) = (from_core(start), from_core(*end));
        let far = (b - a).length().max(0.001);
        let own = places.iter().find(|(place, _)| {
            let share = (*place - a).dot(b - a) / (far * far);
            if place.distance(a.lerp(b, share.clamp(0.0, 1.0))) >= 2.5 {
                return false;
            }
            // Only right at the door. Whoever stands beside one and goes away from it is free to, whatever comes later on the way.
            let [before, after] = [-2.0, 2.0].map(|by| (share + by / far).clamp(0.0, 1.0));
            let world = &play.stepper.world;
            let (before, after) = (at(start, *end, before), at(start, *end, after));
            world.segment_blocked(before, after) == Some(true)
        });
        start = *end;
        own.cloned()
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

/// Open the closed door before which the leader stands on the way to a place. Returns whether there was one, and fails if it stays closed.
pub fn open_door(player: &mut Player, place: Vec3) -> Result<bool> {
    let stands = player.stands()?;
    let play = player.play()?;
    let list = there(play);
    let is_closed = |one: &&Affordance| {
        one.kind == EntityKind::Door && one.distance_mm < 4000 && one.open == Some(false)
    };
    // One at the side is not what stops the player.
    let is_ahead = |one: &&Affordance| {
        let index = play.stepper.index_of(one.target);
        let to = index.map_or(Vec3::ZERO, |index| play.position(index) - stands);
        let level = |way: Vec3| Vec3::new(way.x, 0.0, way.z).normalize_or_zero();
        level(to).dot(level(place - stands)) > 0.5
    };
    let closed = list.iter().filter(is_closed).filter(is_ahead);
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

/// The same place for the core, which counts in millimetres and has its height last.
fn to_core(place: Vec3) -> Position {
    let [x_mm, y_mm, z_mm] = [place.x, -place.z, place.y].map(|part| (part * 1000.0) as i64);
    Position { x_mm, y_mm, z_mm }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_to_the_core_and_back() {
        let place = Vec3::new(1.5, 2.25, -3.0);
        assert_eq!(from_core(to_core(place)), place);
    }
}
