// SPDX-License-Identifier: GPL-3.0-or-later
//! What an area has for each step, without showing it. It is how the areas in `plan.rs` were chosen.

use cotoroid_frontend::stepper::TrapAction;
use cotoroid_protocol::{CoreEvent, DefaultAction, EntityId, EntityKind, ObjectAction};
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, PlayConfig};
use siloxide::prelude::*;

use crate::plan::Places;
use crate::setup;

/// Print what there is in some areas, one line for each step.
pub fn survey(options: &Options, modules: &[String]) -> Result<(), BoxError> {
    for module in modules {
        let options = Options {
            module: module.clone(),
            ..options.clone()
        };
        match one(&options) {
            Ok(lines) => println!("{module}\n{lines}"),
            Err(error) => println!("{module}\n  cannot be read: {error}"),
        }
    }
    Ok(())
}

/// Print which of the things and people of the steps with pages each area can make. It knows only those that its own scripts name.
pub fn supplies(
    options: &Options,
    modules: &[String],
    things: &[&str],
    places: &Places,
) -> Result<(), BoxError> {
    for module in modules {
        let options = Options {
            module: module.clone(),
            ..options.clone()
        };
        match made(&options, things, places) {
            Ok(line) => println!("{module}  {line}"),
            Err(error) => println!("{module}  cannot be read: {error}"),
        }
    }
    Ok(())
}

fn made(options: &Options, things: &[&str], places: &Places) -> Result<String, BoxError> {
    let mut play = begin(options)?;
    let leader = play.stepper.leader_index().ok_or("nobody leads")?;
    let view = play.stepper.entity_view(leader).ok_or("nobody leads")?;
    let (leader, position, facing) = (view.id, view.position, view.facing);
    let world = &mut play.stepper.world;
    let mut names: Vec<&str> = Vec::new();
    for name in things.iter().copied() {
        if world.create_item_on(name, leader, 1).is_ok() {
            names.push(name);
        }
    }
    for (_, name) in places.friends {
        let made = world.create_object(EntityKind::Creature, name, position, facing, None);
        if made.is_ok() {
            names.push(name);
        }
    }
    for (_, name) in places.friends {
        if world.has_spawn_kit(name) {
            names.push("(can be spawned)");
        }
    }
    let shops = world.store_entities().len();
    let tick = play.stepper.tick().0 + 1;
    for name in things.iter().copied() {
        if play.stepper.force_script(tick, name, None) {
            names.push(name);
        }
    }
    Ok(format!("{shops} shops, {}", names.join(" ")))
}

fn begin(options: &Options) -> Result<Play, BoxError> {
    let config = PlayConfig {
        seed: options.seed,
        tick_limit: None,
        hold_clock: true,
        record: false,
    };
    let mut play = Play::new(options.open()?, config);
    play.stepper.set_movie_hold(false);
    for _ in 0..20 {
        play.advance(0.05);
    }
    Ok(play)
}

fn one(options: &Options) -> Result<String, BoxError> {
    let mut play = begin(options)?;
    let stepper = &play.stepper;
    let mut lines = vec![format!(
        "  begins with {:?}, talk {}",
        stepper.control().camera,
        stepper.dialogue_active()
    )];
    let mut all = stepper.affordances();
    all.sort_by_key(|one| one.distance_mm);
    let mut add = |what: &str, found: Vec<String>| {
        let few: Vec<_> = found.iter().take(6).cloned().collect();
        lines.push(format!("  {what} {}: {}", found.len(), few.join(" | ")));
    };
    let tag = |id| {
        let index = stepper.index_of(id);
        let entity = index.and_then(|index| stepper.entity_descriptor(index));
        entity
            .and_then(|entity| entity.tag.clone())
            .unwrap_or_default()
    };
    let far = |one: &cotoroid_protocol::Affordance| {
        let index = stepper.index_of(one.target);
        let spot = index.and_then(|index| setup::spots(&play, index).into_iter().next());
        let spot = spot.map_or("no way".to_owned(), |spot| {
            format!("{} m", spot.far_mm / 1000)
        });
        format!("{} {spot}", tag(one.target))
    };
    let locked = all.iter().filter(|one| !one.extra.is_empty());
    add(
        "locked",
        locked
            .map(|one| {
                let ways: Vec<_> = one
                    .extra
                    .iter()
                    .filter(|way| !matches!(way.action, ObjectAction::AttachMine { .. }))
                    .map(|way| format!("{:?}:{:?}", way.action, way.unavailable))
                    .collect();
                format!("{:?} {} {}", one.kind, far(one), ways.join(","))
            })
            .collect(),
    );
    let boxes = all
        .iter()
        .filter(|one| one.action == Some(DefaultAction::OpenContainer) && one.locked != Some(true));
    add(
        "boxes",
        boxes
            .map(|one| (one, stepper.inventory(one.target).len()))
            .filter(|(_, count)| *count > 0)
            .map(|(one, count)| format!("{} with {count}", far(one)))
            .collect(),
    );
    let people = all
        .iter()
        .filter(|one| one.kind == EntityKind::Creature && one.action == Some(DefaultAction::Talk));
    let people: Vec<_> = people.map(|one| (one.target, far(one))).collect();
    let enemies = all.iter().filter(|one| one.hostile == Some(true));
    add("enemies", enemies.map(far).collect());
    let mines: Vec<_> = setup::mines(&play)
        .into_iter()
        .map(|id| (id, tag(id)))
        .collect();
    let asking: Vec<_> = people
        .into_iter()
        .take(8)
        .map(|(who, line)| format!("{line}, {}", asks(&mut play, who)))
        .collect();
    lines.push(format!("  people: {}", asking.join(" | ")));
    let disarmed: Vec<_> = mines
        .iter()
        .map(|(mine, tag)| format!("{tag}, {}", disarms(&mut play, *mine)))
        .collect();
    lines.push(format!("  mines {}: {}", mines.len(), disarmed.join(" | ")));
    Ok(lines.join("\n"))
}

/// What becomes of a mine that the leader disarms.
fn disarms(play: &mut Play, mine: EntityId) -> String {
    let middle = play.stepper.world.trap_center(mine);
    let spots = middle.map_or_else(Vec::new, |middle| setup::around(play, middle, &[5.0, 4.0]));
    let (Some(middle), Some(spot), Some(leader)) =
        (middle, spots.first(), play.stepper.leader_id())
    else {
        return "out of reach".to_owned();
    };
    let area = play.stepper.world.trap_area(mine);
    let wide = area.iter().map(|corner| setup::ground(*corner, middle));
    let wide = wide.fold(0.0, f64::max) / 1000.0;
    play.stepper.world.test_set_position(leader, spot.at);
    let mut is_sent = false;
    for _ in 0..400 {
        play.advance(0.05);
        if !is_sent && play.stepper.world.trap_seen(mine) {
            let command = TrapAction::Disarm.command(leader, mine);
            play.stepper.queue(command);
            is_sent = true;
        }
        let victim = play.events.iter().find_map(|event| match event {
            CoreEvent::TrapTriggered { trap, victim, .. } if *trap == mine => Some(*victim),
            _ => None,
        });
        if let Some(victim) = victim {
            let who = match victim {
                Some(who) if who == leader => "under the leader",
                Some(who) if play.stepper.world.control().in_party(who) => "under a companion",
                Some(_) => "under someone else",
                None => "by itself",
            };
            let when = if is_sent { "after" } else { "before" };
            return format!("{wide:.1} m wide, went off {who} {when} the order");
        }
        if play
            .stepper
            .world
            .trap_info(mine)
            .is_none_or(|info| !info.armed)
        {
            return format!("{wide:.1} m wide, disarmed");
        }
    }
    let world = &play.stepper.world;
    let state = if world.is_dead(leader) {
        ", the leader is dead"
    } else if world.in_combat(leader) {
        ", the leader is in a fight"
    } else if play.stepper.dialogue_active() {
        ", the leader is in a conversation"
    } else {
        ""
    };
    format!("{wide:.1} m wide, found: {is_sent}, still there{state}")
}

/// Whether someone who is spoken to asks something.
fn asks(play: &mut Play, who: EntityId) -> String {
    let index = play.stepper.index_of(who);
    let spot = index.and_then(|index| setup::spots(play, index).into_iter().next());
    let (Some(index), Some(spot), Some(leader)) = (index, spot, play.stepper.leader_id()) else {
        return "out of reach".to_owned();
    };
    play.stepper.world.test_set_position(leader, spot.at);
    play.advance(0.1);
    if let Err(why) = play.stepper.interact(index) {
        return why.to_string();
    }
    let mut lines = 0;
    let mut said = "says nothing".to_owned();
    for _ in 0..400 {
        play.advance(0.05);
        if play.stepper.dialogue_awaiting_reply() {
            let count = play.stepper.dialogue().map_or(0, |talk| talk.replies.len());
            said = format!("asks with {count} answers after {lines} lines");
            break;
        }
        if play.stepper.dialogue_can_skip() && play.stepper.skip_node().is_ok() {
            lines += 1;
        }
    }
    _ = play.stepper.abort_conversation();
    for _ in 0..20 {
        play.advance(0.05);
    }
    said
}
