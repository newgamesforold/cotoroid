// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps. Each looks at what the player sees and at what became of it in the core.

use std::collections::BTreeMap;

use cotoroid_frontend::stepper::{ActionRow, TrapAction};
use cotoroid_protocol::{
    Affordance, CoreCommand, CoreEvent, DefaultAction, DialogueEndReason, EntityId, EntityKind,
    ItemId, ObjectAction,
};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::play::{Play, metres};
use cotoroid_siloxide::traps::Named;
use cotoroid_siloxide::ui::hud::bar::{Deed, Slot};
use cotoroid_siloxide::ui::hud::fight::Fight;
use cotoroid_siloxide::ui::{Page, Shown};
use cotoroid_siloxide::{menu::aim, saving};
use siloxide::input::{PadAxis, PadButton};
use siloxide::prelude::*;

use crate::hands::Change;
use crate::plan::Plan;
use crate::player::{NotRun, Player, Result, Style};
use crate::setup;

/// The steps by name, in the order in which they are played.
pub const STEPS: [&str; 6] = ["door", "container", "talk", "fight", "mine", "save"];

/// How far from someone a talk or a use begins, in metres.
pub const NEAR: [f64; 3] = [2.2, 3.0, 4.0];

pub fn run(player: &mut Player, plan: &Plan, step: &str) -> Result {
    match step {
        "door" => door(player, plan),
        "container" => container(player, plan),
        "talk" => talk(player, plan),
        "fight" => fight(player, plan),
        "mine" => mine(player, plan, TrapAction::Disarm),
        "save" => save(player, plan),
        _ => Err(format!("there is no step {step}").into()),
    }
}

/// Everything that can be used, the nearest first.
pub fn there(play: &Play) -> Vec<Affordance> {
    let mut all = play.stepper.affordances();
    all.sort_by_key(|one| one.distance_mm);
    all
}

/// Whether something has this tag.
fn is_called(play: &Play, id: EntityId, tag: &str) -> bool {
    let index = play.stepper.index_of(id);
    let entity = index.and_then(|index| play.stepper.entity_descriptor(index));
    let own = entity.and_then(|entity| entity.tag.as_deref());
    own.is_some_and(|own| own.eq_ignore_ascii_case(tag))
}

/// The enemies there with whom one can have a fight.
pub fn enemies(play: &Play, plan: &Plan) -> Vec<EntityId> {
    there(play)
        .into_iter()
        .filter(|one| one.hostile == Some(true) && one.action == Some(DefaultAction::Attack))
        .map(|one| one.target)
        .filter(|id| plan.enemy.is_empty() || is_called(play, *id, plan.enemy))
        .collect()
}

/// Stand before the first of these at which one can stand.
pub fn stand_before_one(
    player: &mut Player,
    what: &str,
    all: &[EntityId],
    metres: &[f64],
) -> Result<usize> {
    let mut why = String::new();
    for id in all.iter().take(8) {
        match setup::stand_before(player, *id, metres) {
            Ok(()) => {
                let index = player.play()?.stepper.index_of(*id);
                return index.ok_or_else(|| "it is gone".into());
            }
            Err(error) if error.is::<NotRun>() => why = error.to_string(),
            Err(error) => return Err(error),
        }
    }
    Err(NotRun::because(format!(
        "{} {what} in the area. {why}",
        all.len()
    )))
}

/// 1. A click on a locked door offers the ways to open it, and one of them does.
fn door(player: &mut Player, plan: &Plan) -> Result {
    setup::enter(player, plan.door)?;
    // Whoever comes from a later game need not know how to pick a lock.
    let needs_skill = player.later.is_none();
    let has = |one: &Affordance, wanted| {
        let mut ways = one.extra.iter();
        ways.any(|way| way.action == wanted && way.unavailable.is_none())
    };
    let doors: Vec<_> = there(player.play()?)
        .into_iter()
        .filter(|one| {
            one.kind == EntityKind::Door
                && (has(one, ObjectAction::Security) || !needs_skill)
                && has(one, ObjectAction::Bash)
        })
        .map(|one| one.target)
        .collect();
    let door = stand_before_one(player, "locked doors to open", &doors, &NEAR)?;

    player.point_at(door)?;
    player.look("aimed")?;
    player.click()?;
    let entries = player
        .menu()
        .map_err(|why| format!("a click on a locked door offers no way to open it: {why}"))?;
    player.look("menu")?;
    let title = entries.first().map(|one| one.text.as_str());
    if !title.is_some_and(|title| title.ends_with("is locked")) {
        return Err("the menu does not say that the door is locked".into());
    }
    for way in ["Try to open", "Security", "Bash", "Cancel"] {
        match entries.iter().find(|one| one.text == way) {
            None => return Err(format!("the menu has no {way}").into()),
            Some(entry) if entry.is_disabled && (needs_skill || way != "Security") => {
                return Err(format!("{way} is greyed out, though the core would do it").into());
            }
            Some(_) => {}
        }
    }
    player.swap()?;
    // With the cursor the other way is tried.
    let way = if player.style == Style::Cursor || !needs_skill {
        "Bash"
    } else {
        "Security"
    };
    player.choose(way)?;
    let what = format!("{way} opened the lock");
    // Whoever leads in a later game may miss more often.
    let long = if needs_skill { 40.0 } else { 150.0 };
    player.until(&what, long, |player| {
        Ok(player.play()?.stepper.object_actions(door).is_empty())
    })?;
    // Some doors open with their lock, and the others with another click.
    player.robot.pass(1.0)?;
    let is_open = |player: &mut Player| {
        let stepper = &player.play()?.stepper;
        Ok(stepper.entity_open(door) == Some(true) || !stepper.entity_alive(door))
    };
    if !is_open(player)? {
        player.point_at(door)?;
        player.click()?;
        player.until("the door is open", 15.0, is_open)?;
    }
    player.look("open")?;
    Ok(())
}

/// How many things and credits the party has.
fn riches(play: &Play) -> u64 {
    let pack = play.stepper.party_pack();
    let things: u64 = pack.iter().map(|(_, item)| u64::from(item.stack)).sum();
    things + u64::from(play.stepper.credits())
}

/// 2. A click on a box shows what is in it, and all of it can be taken.
fn container(player: &mut Player, plan: &Plan) -> Result {
    setup::enter(player, plan.container)?;
    let play = player.play()?;
    let full = |one: &Affordance| !play.stepper.inventory(one.target).is_empty();
    let boxes: Vec<_> = there(play)
        .into_iter()
        .filter(|one| {
            one.kind == EntityKind::Placeable
                && one.action == Some(DefaultAction::OpenContainer)
                && one.locked != Some(true)
                && full(one)
        })
        .map(|one| one.target)
        .collect();
    let index = stand_before_one(player, "boxes with something in them", &boxes, &NEAR)?;
    let id = player
        .play()?
        .stepper
        .entity_id(index)
        .ok_or("it is gone")?;
    let before = riches(player.play()?);

    player.point_at(index)?;
    player.click()?;
    player.until("the box is shown", 15.0, |player| {
        Ok(player.shown() == Shown::Container)
    })?;
    player.robot.expect("#container")?.wait(0.3)?;
    let count = player.play()?.stepper.inventory(id).len();
    player.look("box")?;
    if player.robot.sees("(empty)") {
        return Err(format!("it is shown as empty and holds {count}").into());
    }
    player.robot.expect("Take all")?;
    player.swap()?;
    match player.style {
        // Both of these also close it.
        Style::MouseLook => player.key("loot_take_all")?,
        Style::Gamepad => player.tap(PadButton::West)?,
        Style::Cursor => player.press("Take all")?,
    }
    player.until("everything was taken", 5.0, |player| {
        Ok(player.play()?.stepper.inventory(id).is_empty())
    })?;
    if player.style == Style::Cursor {
        player.press("Close")?;
    }
    player.until("the box is closed", 5.0, |player| {
        Ok(player.shown() == Shown::World)
    })?;
    player.robot.expect_gone("#container")?;
    player.look("taken")?;
    let after = riches(player.play()?);
    if after <= before {
        return Err(format!("the party has {after} things and credits, and had {before}").into());
    }
    Ok(())
}

/// 3. A click on someone begins a conversation, and an answer that was chosen is given.
fn talk(player: &mut Player, plan: &Plan) -> Result {
    setup::enter(player, plan.talk)?;
    let play = player.play()?;
    let is_talker = |one: &Affordance| {
        one.action == Some(DefaultAction::Talk) && is_called(play, one.target, plan.talker)
    };
    let people: Vec<_> = there(play)
        .iter()
        .filter(|one| is_talker(one))
        .map(|one| one.target)
        .collect();
    let who = stand_before_one(player, "of the one to talk to", &people, &NEAR)?;

    player.point_at(who)?;
    player.play_mut()?.heard = Some(Vec::new());
    player.click()?;
    let talks = player.until("someone talks", 15.0, |player| {
        Ok(player.shown() == Shown::Talk)
    });
    let heard = player.play_mut()?.heard.take().unwrap_or_default();
    if let Err(why) = talks {
        let ends = |wanted| {
            let is_it = move |event: &CoreEvent| matches!(event, CoreEvent::DialogueEnded { reason, .. } if *reason == wanted);
            heard.iter().any(is_it)
        };
        let is_line = |event: &&CoreEvent| matches!(event, CoreEvent::DialogueNodeEntered { .. });
        let lines = heard.iter().filter(is_line).count();
        if player.later.is_some() {
            if ends(DialogueEndReason::NoStartingEntry) {
                return Err(NotRun::because("they have nothing to say any more"));
            }
            if ends(DialogueEndReason::Finished) && lines == 1 {
                return Err(NotRun::because(
                    "they say one line, and it cannot be answered",
                ));
            }
        }
        let far = player.stands()?.distance(player.play()?.position(who));
        return Err(format!("{why}; {far:.1} m away, and {lines} lines were said").into());
    }
    let mut lines = 0;
    while !player.play()?.stepper.dialogue_awaiting_reply() {
        if lines > 20 || player.shown() != Shown::Talk {
            return Err(format!("nothing can be answered after {lines} lines").into());
        }
        // The next line, or all of this one.
        if player.style == Style::Gamepad {
            player.tap(PadButton::South)?;
        } else {
            player.key("dialogue_continue")?;
        }
        player.robot.pass(0.5)?;
        lines += 1;
    }
    // An answer given at once is not taken.
    player.robot.wait(1.0)?;
    let text = player
        .play()?
        .stepper
        .dialogue_text()
        .ok_or("nothing is said")?;
    let count = text.replies.len();
    player.look("asked")?;
    for place in 1..=count.min(9) {
        if !player.robot.sees(&format!("#reply {place}")) {
            return Err(format!("answer {place} of {count} is not shown").into());
        }
    }
    // The last, so that a key that means the first is noticed.
    let chosen = count.min(9);
    let node = player.play()?.stepper.dialogue().map(|talk| talk.node);
    let wanted = u32::try_from(chosen - 1)?;
    player.swap()?;
    if player.change == Change::Keys {
        player.key(&format!("dialogue_reply_{chosen}"))?;
    } else {
        player.press(&format!("#reply {chosen}"))?;
    }
    player.until("the talk goes on after the answer", 5.0, |player| {
        let talk = player.play()?.stepper.dialogue();
        Ok(talk.map(|talk| talk.node) != node)
    })?;
    // What the core was told is in the list of commands.
    let log = player.play()?.stepper.command_log().iter().rev();
    let told = log
        .flat_map(|(_, commands)| commands)
        .find_map(|command| match &command.body {
            CoreCommand::SelectReply { reply, .. } => Some(*reply),
            _ => None,
        });
    if told != Some(wanted) {
        return Err(format!("answer {wanted} was chosen and {told:?} was given, from 0").into());
    }
    player.look("answered")?;
    Ok(())
}

/// How much of this there is in the pack.
pub fn count_of(play: &Play, item: ItemId) -> u32 {
    let pack = play.stepper.party_pack();
    let own = pack.iter().find(|(_, one)| one.item == item);
    own.map_or(0, |(_, one)| one.stack)
}

/// What the leader does now and will do.
pub fn orders(play: &Play) -> Vec<ActionRow> {
    let rows = play.stepper.combat_status();
    let leader = rows.into_iter().find(|row| row.leader);
    leader.map_or_else(Vec::new, |row| {
        row.current.into_iter().chain(row.orders).collect()
    })
}

fn force(player: &mut Player) -> Result<i32> {
    let points = player.play()?.stepper.leader_force_points();
    Ok(points.map_or(0, |points| points.0))
}

fn is_power(slot: &Slot) -> bool {
    matches!(slot.deed, Some(Deed::Power(_)))
}

/// Use the power in this place of the bar.
fn use_power(player: &mut Player, slots: &[Slot], place: usize, points: i32) -> Result {
    if player.style == Style::Gamepad {
        let before = slots[..place].iter().filter(|slot| is_power(slot)).count();
        let face = [
            PadButton::South,
            PadButton::East,
            PadButton::West,
            PadButton::North,
        ];
        let button = *face.get(before).ok_or("the power has no button")?;
        player.push(PadAxis::LeftTrigger, 1.0)?;
        player.tap(button)?;
        player.push(PadAxis::LeftTrigger, 0.0)?;
    } else {
        player.key(&format!("action_bar_{}", place + 1))?;
    }
    player.until("the power is ordered", 3.0, |player| {
        let has = orders(player.play()?).iter().any(|one| one.power.is_some());
        Ok(has || force(player)? < points)
    })?;
    player.look("power")?;
    Ok(())
}

/// 4. An enemy is chosen, attacked, hit with a power, and has a grenade thrown at them.
fn fight(player: &mut Player, plan: &Plan) -> Result {
    setup::enter(player, plan.fight)?;
    setup::give(player, plan.grenade, 5)?;
    let enemies = enemies(player.play()?, plan);
    let mut enemy = stand_before_one(player, "enemies", &enemies, &[8.0, 6.0, 10.0])?;
    player.go_on()?;
    let mut target = None;
    for _ in 0..5 {
        enemy = player.point_at_enemy(enemy, &enemies)?;
        player.robot.frame()?.frame()?;
        let fight = player.robot.tree().resource::<Fight>();
        target = fight.and_then(|fight| fight.target.clone());
        if target.as_ref().is_some_and(|target| target.index == enemy) {
            break;
        }
    }
    let target = target.ok_or("an enemy is pointed at, and nothing tells who it is")?;
    if target.index != enemy || !target.is_enemy {
        return Err("another than the enemy that is pointed at is told about".into());
    }
    // The panel about them comes with the fight. Before that, the name is only written over them.
    let fight = player.robot.tree().resource::<Fight>();
    if fight.is_some_and(|fight| fight.presence > 0.0) {
        player.until("the name of the enemy is shown", 0.5, |player| {
            Ok(player.robot.sees(&target.name))
        })?;
    }
    player.look("target")?;
    player.swap()?;
    let enemy = player.point_at_enemy(enemy, &enemies)?;
    let health = |player: &mut Player| -> Result<i32> {
        let bars = player.play()?.stepper.hp_bars();
        Ok(bars
            .iter()
            .find(|bar| bar.index == enemy)
            .map_or(0, |bar| bar.hp))
    };
    let had = health(player)?;
    player.click()?;
    player.until("the attack is ordered", 3.0, |player| {
        let orders = orders(player.play()?);
        let is_it = |one: &ActionRow| one.kind == "attack" && one.target == Some(enemy);
        Ok(orders.iter().any(is_it) || health(player)? < had)
    })?;
    player.look("attack")?;

    // A power from the bar, at the same one.
    let points = force(player)?;
    let slots = player
        .robot
        .tree()
        .resource::<Fight>()
        .map(|fight| fight.slots.clone());
    let slots = slots.unwrap_or_default();
    let is_it = |slot: &Slot| is_power(slot) && slot.is_hostile && slot.is_usable;
    let mut place = slots.iter().position(is_it);
    while let Some(now) = place {
        match use_power(player, &slots, now, points) {
            // Whoever comes from a later game may know one for droids first, and one for everybody after it.
            Err(why)
                if player.later.is_some() && why.to_string().contains("CannotCast(DroidsOnly)") =>
            {
                let next = slots.iter().skip(now + 1).position(is_it);
                place = next.map(|next| now + 1 + next);
            }
            result => {
                result?;
                break;
            }
        }
    }
    if place.is_none() {
        let why = "the bar has no power to use on an enemy";
        if player.later.is_none() {
            return Err(why.into());
        }
        player.note = why.into();
    }
    player.until("the enemy was hurt or is dead", 30.0, |player| {
        Ok(health(player)? < had)
    })?;
    if place.is_some() {
        player.until("the power was used", 30.0, |player| {
            Ok(force(player)? < points)
        })?;
    }

    // A grenade: it is aimed first.
    let play = player.play()?;
    let alive = play.stepper.entity_alive(enemy) && play.stepper.is_attackable(enemy);
    let next = there(play).into_iter().find(|one| {
        one.hostile == Some(true)
            && one.action == Some(DefaultAction::Attack)
            && one.line_of_sight == Some(true)
    });
    let next = if alive {
        Some(enemy)
    } else {
        next.and_then(|one| play.stepper.index_of(one.target))
    };
    let kinds = player
        .robot
        .tree()
        .resource::<Fight>()
        .map(|fight| fight.kinds.clone());
    let kind = kinds
        .unwrap_or_default()
        .into_iter()
        .find(|kind| kind.thing.is_hostile);
    let kind = kind.ok_or("there is no grenade at hand, though the pack has some")?;
    let item = kind.thing.item;
    let grenades = count_of(player.play()?, item);
    if player.style == Style::Gamepad {
        player.tap(PadButton::DpadLeft)?;
    } else {
        player.key("quick_throw")?;
    }
    player.robot.expect("Click the floor")?;
    player.look("grenade")?;
    // What is aimed stays so with something else in the hand.
    player.swap()?;
    player.robot.expect("Click the floor")?;
    let is_aimed = match next.map(|next| player.point_at(next)) {
        // A strong party may have ended it meanwhile.
        Some(Err(why)) if why.is::<NotRun>() => false,
        Some(result) => {
            result?;
            true
        }
        None => false,
    };
    if !is_aimed {
        // Nobody is left. The floor will do.
        let ahead = player.stands()?;
        let view = player.robot.tree().resource::<View>().ok_or("no area")?;
        let way = view.camera.transform.transform_vector3(Vec3::NEG_Z);
        let way = Vec3::new(way.x, 0.0, way.z).normalize_or_zero();
        player.look_at(ahead + way * 6.0)?;
    }
    if let Some(next) = next.filter(|_| is_aimed) {
        // It goes to the floor, so it has to be the floor they stand on. Whoever would be hit there is marked.
        let feet = player.play()?.position(next);
        player.point_at_floor(feet)?;
        player.until("somebody would be hit", 5.0, |player| {
            let tree = &*player.robot.tree();
            Ok(tree.find_anywhere(tree.root(), "struck").is_some())
        })?;
    }
    player.look("grenade aimed")?;
    player.click()?;
    player.robot.expect_gone("Click the floor")?;
    player.until("the grenade was thrown", 30.0, |player| {
        Ok(count_of(player.play()?, item) < grenades)
    })?;
    player.look("thrown")?;
    Ok(())
}

/// 5. A mine is found, shows itself, and can be disarmed.
pub fn mine(player: &mut Player, plan: &Plan, deed: TrapAction) -> Result {
    setup::enter(player, plan.mine)?;
    let mines = setup::mines(player.play()?);
    let mut spots: Vec<(EntityId, setup::Spot)> = Vec::new();
    for id in &mines {
        let play = player.play()?;
        if let Some(middle) = play.stepper.world.trap_center(*id) {
            let first = setup::around(play, middle, &[5.0, 4.0]);
            spots.extend(first.into_iter().next().map(|spot| (*id, spot)));
        }
    }
    // Away from the enemies, who are meant before a mine.
    let play = player.play()?;
    let is_enemy = |one: &Affordance| one.hostile == Some(true);
    let enemies: Vec<_> = there(play)
        .into_iter()
        .filter(is_enemy)
        .filter_map(|one| play.stepper.entity_view(play.stepper.index_of(one.target)?))
        .map(|view| view.position)
        .collect();
    let is_quiet = |at| enemies.iter().all(|one| setup::ground(*one, at) > 35_000.0);
    spots.sort_by_key(|(_, spot)| !is_quiet(spot.at));
    for (id, spot) in spots.iter().take(10) {
        setup::stand(player, spot.at)?;
        // Whoever stands still searches.
        let is_found = player.until("the mine is found", 5.0, |player| {
            let seen = player.play()?.stepper.detected_traps();
            Ok(seen.iter().any(|one| one.entity == *id && one.disarmable))
        });
        if is_found.is_ok() {
            return work_on(player, *id, deed);
        }
    }
    let tried = spots.len().min(10);
    Err(NotRun::because(format!(
        "none of {} mines was found from {tried} places",
        mines.len()
    )))
}

/// Disarm a mine that was found, or take it up.
fn work_on(player: &mut Player, id: EntityId, deed: TrapAction) -> Result {
    let deed = match deed {
        TrapAction::Disarm => "Disarm",
        TrapAction::Recover => "Recover",
    };
    let hurt = |player: &mut Player| -> Result<i32> {
        let rows = player.play()?.stepper.combat_status();
        let leader = rows.iter().find(|row| row.leader);
        Ok(leader.map_or(0, |row| row.max_hp - row.hp))
    };
    let before = hurt(player)?;
    let seen = player.play()?.stepper.detected_traps();
    let own = seen.into_iter().find(|one| one.entity == id);
    let own = own.ok_or("the mine is gone")?;
    let middle = metres(own.center);
    player.look_at(middle)?;
    if player.style == Style::Cursor {
        let at = player.off(middle)? + player.window() / 2.0;
        player.robot.hover_at(at)?.wait(0.2)?;
    }
    player.look("found")?;
    let named = player.robot.tree().resource::<Named>();
    if named.map(|named| named.trap) != Some(id) {
        let other = aim::target(player.robot.tree());
        let play = player.play()?;
        let other = other.and_then(|other| play.stepper.entity_kind(other));
        return Err(format!("the mine is pointed at and has no name; aimed at: {other:?}").into());
    }
    player.click()?;
    let entries = player
        .menu()
        .map_err(|why| format!("a click on a mine offers nothing: {why}"))?;
    player.look("menu")?;
    if !own.name.is_empty() && entries.first().is_none_or(|one| one.text != own.name) {
        return Err("the menu does not name the mine".into());
    }
    if !entries
        .iter()
        .any(|one| one.text == deed && !one.is_disabled)
    {
        return Err(format!("the menu does not offer {deed}").into());
    }
    player.swap()?;
    let things = |player: &mut Player| -> Result<u32> {
        let pack = player.play()?.stepper.party_pack();
        Ok(pack.iter().map(|(_, item)| item.stack).sum())
    };
    let had = things(player)?;
    player.choose(deed)?;
    let mut has_failed = false;
    let is_later = player.later.is_some();
    player.until("the mine is no longer armed", 30.0, |player| {
        has_failed |= player.robot.sees("Could not disarm the")
            || player.robot.sees("You are not trained for that");
        let info = player.play()?.stepper.world.trap_info(id);
        Ok(has_failed && is_later || info.is_none_or(|info| !info.armed))
    })?;
    if has_failed && is_later {
        // Only whoever begins a new game is sure to have the skill.
        return Err(NotRun::because(
            "the leader tried it, and has not the skill",
        ));
    }
    player.robot.pass(0.5)?;
    player.look("after")?;
    // What is told says whether it was this one. On the way to it the leader may walk over another.
    let went_well = player.robot.sees("The mine is disarmed");
    if hurt(player)? > before && went_well {
        player.note = "on the way the leader walked over another mine that was found".into();
    } else if hurt(player)? > before {
        let far = middle.distance(player.stands()?);
        return Err(format!("the mine went off {far:.1} m from the leader").into());
    }
    let seen = player.play()?.stepper.detected_traps();
    if seen.iter().any(|one| one.entity == id) {
        return Err("the mine is still shown".into());
    }
    if deed == "Recover" && things(player)? != had + 1 {
        return Err("the mine was taken up and is not in the pack".into());
    }
    Ok(())
}

/// What a save has to bring back. The points for the Force come back by themselves all the time, so they are left out.
#[derive(Debug, Clone, PartialEq)]
struct Kept {
    module: String,
    things: BTreeMap<String, u32>,
    credits: u32,
    health: Vec<(String, i32)>,
    opened: usize,
    /// How much lies in the boxes of the area.
    boxed: usize,
}

fn kept(player: &mut Player) -> Result<(Kept, Vec3)> {
    let at = player.stands()?;
    let play = player.play()?;
    let stepper = &play.stepper;
    let mut things = BTreeMap::new();
    for (_, item) in stepper.party_pack() {
        *things.entry(item.tag).or_default() += item.stack;
    }
    let all = 0..stepper.entity_count();
    let boxes = all.clone().filter_map(|index| {
        let is_box = stepper.entity_kind(index) == Some(EntityKind::Placeable);
        stepper.entity_id(index).filter(|_| is_box)
    });
    let rows = stepper.combat_status().into_iter();
    let kept = Kept {
        module: play
            .module()
            .map(|module| module.module.clone())
            .unwrap_or_default(),
        things,
        credits: stepper.credits(),
        health: rows.map(|row| (row.tag, row.hp)).collect(),
        opened: all
            .filter(|index| stepper.entity_open(*index) == Some(true))
            .count(),
        boxed: boxes.map(|id| stepper.inventory(id).len()).sum(),
    };
    Ok((kept, at))
}

/// 6. The game is saved, goes on, and is loaded: everything is as it was. Two keys do it with mouse look, else the menus.
fn save(player: &mut Player, plan: &Plan) -> Result {
    setup::enter(player, plan.container)?;
    setup::give(player, plan.grenade, 3)?;
    // Not where one begins, which a new game would bring back too.
    let beginning = player.stands()?;
    if player.walk()? < 1.0 {
        return Err("the leader does not walk".into());
    }
    player.robot.pass(1.0)?;
    let count = saving::list(player.robot.tree())?.len();
    let (before, from) = kept(player)?;
    if from.distance(beginning) < 0.8 {
        return Err("the leader went back by themself".into());
    }
    player.look("before")?;
    let has_keys = player.style == Style::MouseLook && player.change != Change::Switching;
    if has_keys {
        player.key("quick_save")?;
    } else {
        pause(player)?;
        player.press("Save")?;
        player.robot.expect("#save page")?.wait(0.3)?;
        player.look("save-page")?;
        player.swap()?;
        player.press("#save")?;
    }
    player.robot.expect("Game saved")?;
    let saves = saving::list(player.robot.tree())?;
    if saves.len() != count + 1 {
        return Err(format!("there are {} saves, and there were {count}", saves.len()).into());
    }
    let (again, _) = kept(player)?;
    if again != before {
        return Err("the game went on while it was saved, so nothing can be compared".into());
    }
    // Poison takes health, and time gives it back. So what is loaded is compared with how it went on here, tick by tick.
    let mut health = BTreeMap::new();
    for _ in 0..300 {
        let now = player.play()?.stepper.tick().0;
        health.insert(now, kept(player)?.0.health);
        player.robot.game().step_undrawn()?;
    }

    if player.walk()? < 1.0 {
        return Err("the leader does not walk after saving".into());
    }
    let away = from.distance(player.stands()?);
    let game = player.play()?.game;
    if has_keys {
        player.key("quick_load")?;
    } else {
        pause(player)?;
        player.press("Load")?;
        player.robot.expect("#load page")?.wait(0.3)?;
        player.look("load-page")?;
        player.swap()?;
        let newest = saves
            .iter()
            .max_by_key(|save| save.modified)
            .ok_or("no save")?;
        let line = format!("#load page > {}", newest.name);
        if !player.robot.sees(&line) {
            return Err("the save is not in the list".into());
        }
        player.press(&line)?;
        player.robot.wait(0.3)?;
        if player.robot.sees("#load page") {
            player.press("#load")?;
        }
    }
    player.robot.wait(0.3)?;
    player.arrive()?;
    player.robot.pass(0.5)?;
    if player.play()?.game == game {
        return Err("no other game was loaded".into());
    }
    let (after, at) = kept(player)?;
    let now = player.play()?.stepper.tick().0;
    let health = health.remove(&now).ok_or_else(|| {
        format!("the save goes on at tick {now}, which is not soon after it was made")
    })?;
    let before = Kept { health, ..before };
    player.look("loaded")?;
    if after != before {
        let list = [
            ("the area", after.module != before.module),
            ("the pack", after.things != before.things),
            ("the credits", after.credits != before.credits),
            ("the health", after.health != before.health),
            ("the doors", after.opened != before.opened),
            ("the boxes", after.boxed != before.boxed),
        ];
        let list: Vec<_> = list.iter().filter(|one| one.1).map(|one| one.0).collect();
        let health = if after.health == before.health {
            String::new()
        } else {
            format!(", {:?} instead of {:?}", after.health, before.health)
        };
        return Err(format!("not as it was: {}{health}", list.join(", ")).into());
    }
    let off = from.distance(at);
    if off > 0.5 || off >= away {
        return Err(format!("the leader is {off:.1} m from where the save was made").into());
    }
    // One can go on from there.
    player.take_control()?;
    if player.walk()? < 1.0 {
        return Err("the leader does not walk after loading".into());
    }
    Ok(())
}

/// Open the menu that saves and loads. With a gamepad it is behind the last of the pages.
fn pause(player: &mut Player) -> Result {
    if player.style == Style::Gamepad {
        player.tap(PadButton::Start)?;
        for _ in 0..8 {
            if player.shown() == Shown::Page(Page::Settings) {
                break;
            }
            player.tap(PadButton::LeftShoulder)?;
        }
        player.tap(PadButton::East)?;
    } else {
        player.robot.press("Escape")?;
    }
    player.robot.expect("#pause")?.wait(0.3)?;
    if player.shown() != Shown::Page(Page::Pause) {
        return Err("the menu with the saves does not open".into());
    }
    player.look("pause")?;
    Ok(())
}
