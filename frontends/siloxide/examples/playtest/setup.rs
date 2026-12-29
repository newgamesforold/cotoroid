// SPDX-License-Identifier: GPL-3.0-or-later
//! How the leader gets to where a step begins. This is the only place that touches the game itself: it begins an area,
//! puts the leader somewhere in it, and gives them things. After that a step has only the mouse, the keys and the gamepad.

use cotoroid_protocol::{EntityId, EntityKind, ItemId, Position};
use cotoroid_siloxide::menu::{self, Program};
use cotoroid_siloxide::play::Play;
use siloxide::prelude::BoxError;

use crate::plan;
use crate::player::{NotRun, Player, Result};
use crate::session;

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

/// Begin an area anew, and wait until the player has control in it.
pub fn enter(player: &mut Player, module: &str) -> Result {
    if player.session.is_some() && player.has_begun {
        return session::travel(player, module);
    }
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

/// The story takes the party to another area of the same game.
pub fn move_on(player: &mut Player, module: &str) -> Result {
    if player.session.is_some() {
        return session::travel(player, module);
    }
    leave(player, module)?;
    player.robot.wait(0.3)?;
    player.arrive()?;
    player.take_control()?;
    player.tell(&format!("the party is in {module}"));
    Ok(())
}

/// The story takes the party to another area of the same game. It is not there yet when this is done.
pub fn leave(player: &mut Player, module: &str) -> Result {
    let play = player.play_mut()?;
    play.stepper.world.force_transition(module, "");
    let is_there = |play: &Play| {
        play.module()
            .is_some_and(|own| own.module.eq_ignore_ascii_case(module))
    };
    for _ in 0..200 {
        if is_there(player.play()?) {
            break;
        }
        player.robot.pass(0.05)?;
    }
    if !is_there(player.play()?) {
        return Err(format!("the party does not get to {module}").into());
    }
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
        // Whoever is with them comes along.
        let members = play.stepper.party_members().into_iter();
        let others: Vec<_> = members
            .filter_map(|one| play.stepper.entity_id(one.index?))
            .filter(|id| *id != leader)
            .collect();
        if !others.is_empty() {
            let spots = around(play, at, &[1.5, 1.0]);
            for (other, spot) in others.into_iter().zip(spots) {
                play.stepper.world.test_set_position(other, spot.at);
            }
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
pub fn give(player: &mut Player, template: &str, count: i32) -> Result<ItemId> {
    let play = player.play_mut()?;
    let leader = play.stepper.leader_id().ok_or("nobody leads")?;
    let given = play.stepper.world.create_item_on(template, leader, count);
    let given =
        given.map_err(|why| NotRun::because(format!("there is no {template} to give: {why:?}")))?;
    player.robot.pass(0.2)?;
    Ok(given)
}

/// Leave the leader so little health.
pub fn hurt(player: &mut Player, health: i32) -> Result {
    let play = player.play_mut()?;
    let leader = play.stepper.leader_id().ok_or("nobody leads")?;
    play.stepper.world.set_test_hit_points(leader, health);
    player.robot.pass(0.2)?;
    Ok(())
}

/// Whoever is in the party and has less than so much health gets it, to last through a fight.
pub fn toughen(player: &mut Player, health: i32) -> Result {
    let play = player.play_mut()?;
    let rows = play.stepper.combat_status().into_iter();
    let members: Vec<_> = rows
        .filter(|row| row.hp < health)
        .filter_map(|row| Some((play.stepper.entity_id(row.entity?)?, health.max(row.max_hp))))
        .collect();
    for (id, health) in members {
        play.stepper.world.test_set_max_hit_points(id, health);
        play.stepper.world.set_test_hit_points(id, health);
    }
    player.robot.pass(0.2)?;
    Ok(())
}

/// Give the leader experience.
pub fn experience(player: &mut Player, amount: i32) -> Result {
    let play = player.play_mut()?;
    let leader = play.stepper.leader_id().ok_or("nobody leads")?;
    let tick = play.stepper.tick().0 + 1;
    play.stepper.world.force_experience(tick, leader, amount);
    player.robot.pass(0.3)?;
    Ok(())
}

pub fn credits(player: &mut Player, amount: u32) -> Result {
    let play = player.play_mut()?;
    let tick = play.stepper.tick().0 + 1;
    play.stepper.world.force_credits(tick, amount);
    player.robot.pass(0.3)?;
    Ok(())
}

/// These people could come along: their place in the party, and their template.
pub fn available(player: &mut Player, friends: &[(i32, &str)]) -> Result {
    let world = &mut player.play_mut()?.stepper.world;
    for (npc, template) in friends {
        world.party_add_available(*npc, Some((*template).to_owned()), None);
        world.party_set_selectable(*npc, true);
    }
    player.robot.pass(0.2)?;
    Ok(())
}

/// One of them cannot come along for now.
pub fn away(player: &mut Player, npc: i32) -> Result {
    let world = &mut player.play_mut()?.stepper.world;
    world.party_set_selectable(npc, false);
    player.robot.pass(0.2)?;
    Ok(())
}

/// These people are in the party. Where the area does not know them, the people nearest to the leader take their places. The interface
/// knows them from the next area on.
pub fn join(player: &mut Player, friends: &[(i32, &str)]) -> Result {
    let count = player.play()?.stepper.party_members().len();
    // In a later game there are people already, and the story has its own say in who they are.
    if count > friends.len() || player.later.is_some() && count > 1 {
        return Ok(());
    }
    available(player, friends)?;
    let is_later = player.later.is_some();
    let play = player.play()?;
    let leader = play.stepper.leader_index().ok_or("nobody leads")?;
    let view = play.stepper.entity_view(leader).ok_or("nobody leads")?;
    let (from, facing) = (view.position, view.facing);
    let spots = around(play, from, &[1.5]);
    let mut others = play.stepper.affordances();
    others.retain(|one| one.kind == EntityKind::Creature && one.hostile != Some(true));
    others.sort_by_key(|one| one.distance_mm);
    let mut others = others.into_iter().map(|one| one.target);
    let world = &mut player.play_mut()?.stepper.world;
    for ((npc, template), spot) in friends.iter().zip(spots) {
        let made = world.create_object(EntityKind::Creature, template, spot.at, facing, None);
        let own = made.ok().or_else(|| others.next());
        let own = own.ok_or_else(|| NotRun::because(format!("nobody is there for {template}")))?;
        let joined = world.party_add_member(*npc, own);
        joined.map_err(|why| -> BoxError {
            let why = format!("{template} does not join: {why:?}");
            if is_later {
                NotRun::because(why)
            } else {
                why.into()
            }
        })?;
    }
    player.robot.pass(0.5)?;
    Ok(())
}

/// Run a script of the area that opens or allows something.
pub fn script(player: &mut Player, name: &str) -> Result {
    let play = player.play_mut()?;
    let tick = play.stepper.tick().0 + 1;
    let leader = play.stepper.leader_index();
    if !play.stepper.force_script(tick, name, leader) {
        return Err(NotRun::because(format!("the area has no script {name}")));
    }
    player.robot.pass(0.3)?;
    Ok(())
}

/// Show the page with the parts of the swoop bike, as a script does.
pub fn bike(player: &mut Player) -> Result {
    let play = player.play_mut()?;
    if !play.stepper.world.test_show_swoop_screen() {
        return Err(NotRun::because("the game has no such page"));
    }
    Ok(())
}

/// Begin an area without waiting for control, which a race never gives.
pub fn begin(player: &mut Player, module: &str) -> Result {
    if player.session.is_some() {
        leave(player, module)?;
        player.robot.wait(0.3)?;
    } else if player.has_begun {
        let program = player.robot.tree().resource_mut::<Program>();
        let program = program.ok_or("there is no program")?;
        module.clone_into(&mut program.options.module);
        menu::new_game(player.robot.tree(), None);
        player.robot.wait(0.5)?;
    }
    player.has_begun = true;
    player.arrive()
}
