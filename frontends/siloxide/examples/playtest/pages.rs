// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages and what one does with them: things and levels, shops and the workbench, the party, mines and stealth, the map of the galaxy,
//! Pazaak, races and turrets. What sets a step up is in `setup.rs`; from there on everything is clicked and pressed.

use std::collections::BTreeSet;

use cotoroid_core::items::slots;
use cotoroid_frontend::stepper::TrapAction;
use cotoroid_protocol::{
    CoreEvent, DefaultAction, EntityId, EntityKind, GalaxyMapView, ItemId, MinigameKind,
    PartyStance, PazaakStage, PlanetView,
};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::minigame;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::hud::bar::Deed;
use cotoroid_siloxide::ui::hud::fight::Fight;
use cotoroid_siloxide::ui::inventory::name_of;
use cotoroid_siloxide::ui::{Page, Shown};
use siloxide::input::{PadAxis, PadButton};
use siloxide::prelude::*;

use crate::plan::{self, Places, Plan};
use crate::player::{NotRun, Player, Result, Style};
use crate::setup;
use crate::steps::{self, NEAR, count_of, orders, stand_before_one, there};

/// The steps by name, in the order in which they are played.
pub const STEPS: [&str; 15] = [
    "items", "level", "shop", "bench", "crew", "leader", "orders", "lay", "recover", "stealth",
    "galaxy", "pazaak", "race", "turret", "swoop",
];

pub fn run(player: &mut Player, plan: &Plan, places: &Places, step: &str) -> Result {
    match step {
        "items" => items(player, places),
        "level" => level(player, places),
        "shop" => shop(player, places),
        "bench" => bench(player, places),
        "crew" => crew(player, places),
        "leader" => leader(player, places),
        "orders" => companions_orders(player, places),
        "lay" => lay(player, places),
        "recover" => recover(player, plan),
        "stealth" => stealth(player, places),
        "galaxy" => galaxy(player, places),
        "pazaak" => pazaak(player, places),
        "race" => race(player, places),
        "turret" => turret(player, places),
        "swoop" => swoop(player, places),
        _ => Err(format!("there is no step {step}").into()),
    }
}

/// The area in which a step begins.
pub fn area(plan: &Plan, places: &Places, step: &str) -> &'static str {
    match step {
        "recover" => plan.mine,
        "shop" => places.shop.0,
        "stealth" | "items" => places.market,
        "bench" => places.smith,
        "galaxy" if places.planets.0.is_empty() => places.map.0,
        "galaxy" => places.planets.0,
        "swoop" => places.ship,
        "pazaak" => places.pazaak.0,
        "orders" | "leader" | "crew" => places.camp,
        "race" => places.race,
        "turret" => places.turret,
        _ => places.quiet,
    }
}

/// What a thing of the pack is called on the pages.
fn called(play: &Play, item: ItemId) -> Result<String> {
    let pack = play.stepper.party_pack();
    let own = pack.iter().find(|(_, one)| one.item == item);
    let own = own.ok_or("what was given is not in the pack")?;
    Ok(name_of(&own.1))
}

/// What the leader wears.
fn worn(play: &Play) -> Vec<(u8, String)> {
    let leader = play.stepper.leader_id();
    let worn = leader.map(|leader| play.stepper.equipment(leader));
    let worn = worn.unwrap_or_default().into_iter();
    worn.map(|one| (one.slot, name_of(&one.item))).collect()
}

fn leaders_health(player: &mut Player) -> Result<(i32, i32)> {
    let rows = player.play()?.stepper.combat_status();
    let leader = rows.iter().find(|row| row.leader);
    let leader = leader.ok_or("nobody leads")?;
    Ok((leader.hp, leader.max_hp))
}

/// a. A weapon is taken into the hand and put back, and a medpac is used.
fn items(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.market)?;
    let weapon = setup::give(player, places.weapon, 1)?;
    let medpac = setup::give(player, plan::MEDPAC, 2)?;
    // More than fits on the page at once.
    for thing in plan::MORE {
        setup::give(player, thing, 1)?;
    }
    setup::hurt(player, 5)?;
    let (weapon_name, medpac_name) = {
        let play = player.play()?;
        (called(play, weapon)?, called(play, medpac)?)
    };
    let before = worn(player.play()?);

    player.open(Page::Inventory)?;
    player.whole("worn")?;
    player.press("#to the pack")?;
    player.whole("pack")?;
    player.press_line("#pack", &weapon_name)?;
    player.press("#Equip")?;
    player.until("the weapon is in the hand", 5.0, |player| {
        let worn = worn(player.play()?);
        Ok(worn.contains(&(slots::RIGHT_WEAPON, weapon_name.clone())))
    })?;
    player.robot.expect("Equipped")?;
    player.look("equipped")?;
    player.back()?;
    player.press("#Right hand")?;
    player.press("#Unequip")?;
    player.until("the weapon is in the pack again", 5.0, |player| {
        let worn = worn(player.play()?);
        Ok(worn.iter().all(|one| one.0 != slots::RIGHT_WEAPON))
    })?;
    player.robot.expect("is back in the pack")?;
    let after = worn(player.play()?);
    let others = |all: &[(u8, String)]| {
        let others = all.iter().filter(|one| one.0 != slots::RIGHT_WEAPON);
        others.cloned().collect::<Vec<_>>()
    };
    if others(&after) != others(&before) {
        return Err("something else was taken off too".into());
    }

    // The page closes, and the medpac works in the world.
    let (hurt, most) = leaders_health(player)?;
    // There may be more than one heap of them.
    let count = |player: &mut Player| -> Result<u32> {
        let pack = player.play()?.stepper.party_pack().into_iter();
        let own = pack.filter(|(_, one)| name_of(one) == medpac_name);
        Ok(own.map(|(_, one)| one.stack).sum())
    };
    let had = count(player)?;
    // The list for a slot has no kinds to choose from. This leads to the whole pack.
    player.press("#slot")?;
    player.press("#All")?;
    player.press_line("#pack", &medpac_name)?;
    player.press("Use")?;
    player.until("the page has closed", 3.0, |player| {
        Ok(player.shown() == Shown::World)
    })?;
    player.until("the medpac healed", 15.0, |player| {
        Ok(leaders_health(player)?.0 > hurt)
    })?;
    if count(player)? + 1 != had {
        return Err("the medpac was used and is still there".into());
    }
    let (now, _) = leaders_health(player)?;
    player.note = format!("health {hurt} -> {now} of {most}");
    player.look("healed")?;
    Ok(())
}

fn persuasion(player: &mut Player) -> Result<i32> {
    let stepper = &player.play()?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let sheet = stepper.character_sheet(leader).ok_or("no sheet")?;
    let own = sheet.skills.iter().find(|one| one.skill.row == 4);
    Ok(own.ok_or("no such skill")?.ranks)
}

/// Open the page with what is in the pack. It may show what is worn at first.
pub fn open_pack(player: &mut Player) -> Result {
    player.open(Page::Inventory)?;
    if player.robot.sees("#to the pack") {
        player.press("#to the pack")?;
    }
    Ok(())
}

/// Put something of the pack on the leader, or into a hand.
pub fn wear(player: &mut Player, item: ItemId, slot: u8) -> Result {
    let name = called(player.play()?, item)?;
    open_pack(player)?;
    player.press_line("#pack", &name)?;
    if player.robot.sees("cannot wear this") {
        player.close()?;
        return Err(NotRun::because(format!("{name} cannot be worn")));
    }
    player.press("#Equip")?;
    player.until("it is worn", 5.0, |player| {
        Ok(worn(player.play()?).contains(&(slot, name.clone())))
    })?;
    player.close()
}

/// Use something of the pack for the leader.
pub fn use_up(player: &mut Player, item: ItemId) -> Result {
    let name = called(player.play()?, item)?;
    let had = count_of(player.play()?, item);
    open_pack(player)?;
    player.press_line("#pack", &name)?;
    player.press("Use")?;
    player.until("it is used", 15.0, |player| {
        Ok(count_of(player.play()?, item) < had)
    })
}

/// Take a level that is waiting, all of it as is recommended.
pub fn take_level(player: &mut Player) -> Result {
    let level = |player: &mut Player| -> Result<u32> {
        let stepper = &player.play()?.stepper;
        let leader = stepper.leader_id().ok_or("nobody leads")?;
        Ok(stepper.character_sheet(leader).ok_or("no sheet")?.level)
    };
    let before = level(player)?;
    player.open(Page::Character)?;
    player.press("#Level up")?;
    player.robot.expect("#level up")?.wait(0.3)?;
    for _ in 0..9 {
        if !player.robot.sees("Next") {
            break;
        }
        player.press("Next")?;
        player.robot.wait(0.3)?;
    }
    player.press("Auto-fill the rest")?;
    player.until("the level was taken", 5.0, |player| {
        Ok(level(player)? == before + 1)
    })?;
    player.close()
}

/// a. A level is gone through page by page, and taken.
fn level(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.quiet)?;
    let sheet = |player: &mut Player| -> Result<u32> {
        let stepper = &player.play()?.stepper;
        let leader = stepper.leader_id().ok_or("nobody leads")?;
        Ok(stepper.character_sheet(leader).ok_or("no sheet")?.level)
    };
    let before = sheet(player)?;
    // So much is between a level and the next one.
    setup::experience(player, i32::try_from(before)? * 1000)?;
    player.open(Page::Character)?;
    player.whole("sheet")?;
    player.press("#Level up")?;
    player.robot.expect("#level up")?.wait(0.3)?;
    let mut pages = 1;
    let mut raised = None;
    loop {
        player.whole(&format!("page-{pages}"))?;
        // One point is given away by hand. The rest is filled up at the end.
        if raised.is_none() && player.robot.sees("Reset skills") {
            let had = persuasion(player)?;
            player.press("#Persuade more")?;
            raised = Some(had);
        }
        if !player.robot.sees("Next") {
            break;
        }
        player.press("Next")?;
        player.robot.wait(0.3)?;
        pages += 1;
        if pages > 9 {
            return Err("the pages have no end".into());
        }
    }
    player.robot.expect("Confirm")?;
    player.press("Auto-fill the rest")?;
    player.until("the level was taken", 5.0, |player| {
        Ok(sheet(player)? == before + 1)
    })?;
    // Someone may have waited with more than one level. Then the page goes on with the next.
    if player.later.is_some() && player.robot.sees("#level up") {
        player.press("Cancel")?;
    }
    player.robot.expect("#character")?;
    if let Some(had) = raised {
        let now = persuasion(player)?;
        if now <= had {
            return Err(format!("the skill that was raised has {now} ranks and had {had}").into());
        }
    } else {
        return Err("no page with skills was shown".into());
    }
    player.look("taken")?;
    player.close()?;
    player.note = format!("{pages} pages");
    Ok(())
}

/// a. Something is bought and sold again. The credits on the page are those of the core.
fn shop(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.shop.0)?;
    setup::credits(player, 20_000)?;
    setup::script(player, places.shop.1)?;
    player.until("the shop is shown", 5.0, |player| {
        Ok(player.shown() == Shown::Store)
    })?;
    player.robot.expect("#store")?.wait(0.3)?;
    player.whole("shop")?;
    let credits = |player: &mut Player| -> Result<u32> { Ok(player.play()?.stepper.credits()) };
    let shows = |player: &mut Player, credits: u32| {
        let text = cotoroid_siloxide::ui::goods::grouped(credits);
        player.says("#credits", &text)
    };
    let before = credits(player)?;
    if !shows(player, before)? {
        return Err(format!("the page does not show the {before} credits").into());
    }
    let first = player.first_in("#For sale")?;
    // The same thing can be there more than once.
    player.press(&format!("#For sale > #{first}[1]"))?;
    let things = |player: &mut Player| -> Result<u32> {
        let pack = player.play()?.stepper.party_pack();
        Ok(pack.iter().map(|(_, item)| item.stack).sum())
    };
    let had = things(player)?;
    player.press("Buy")?;
    player.until("something was bought", 5.0, |player| {
        Ok(things(player)? == had + 1 && credits(player)? < before)
    })?;
    player.robot.wait(0.3)?;
    let after = credits(player)?;
    if !shows(player, after)? {
        return Err(format!("the page does not show that {after} credits are left").into());
    }
    player.whole("bought")?;
    player.press("#show Your pack")?;
    player.press_line("#Your pack", &first)?;
    player.press("Sell")?;
    player.until("it was sold again", 5.0, |player| {
        Ok(things(player)? == had && credits(player)? >= after)
    })?;
    player.look("sold")?;
    player.close()?;
    player.note = format!("{before} -> {after} -> {}", credits(player)?);
    Ok(())
}

/// Point at a thing with this tag, click it, and get through what it says until something is shown.
fn use_thing(player: &mut Player, tag: &str, answer: usize, wanted: Shown) -> Result {
    let play = player.play()?;
    let all: Vec<EntityId> = there(play)
        .into_iter()
        .filter(|one| one.kind == EntityKind::Placeable && one.action.is_some())
        .map(|one| one.target)
        .filter(|id| {
            let index = play.stepper.index_of(*id);
            let entity = index.and_then(|index| play.stepper.entity_descriptor(index));
            let own = entity.and_then(|entity| entity.tag.as_deref());
            own.is_some_and(|own| own.eq_ignore_ascii_case(tag))
        })
        .collect();
    let index = stand_before_one(player, &format!("things called {tag}"), &all, &NEAR)?;
    player.point_at(index)?;
    player.look("aimed")?;
    player.click()?;
    let what = format!("{tag} shows {wanted:?}");
    let mut answered = 0;
    player.until(&what, 30.0, |player| {
        let now = player.shown();
        if now == Shown::Talk && player.play()?.stepper.dialogue_awaiting_reply() && answered < 6 {
            player.robot.wait(1.0)?;
            player.look("asks")?;
            player.press(&format!("#reply {answer}"))?;
            answered += 1;
        }
        Ok(now == wanted)
    })
}

/// b. A part goes into a weapon at the workbench, and out again.
fn bench(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.smith)?;
    let given = setup::give(player, places.host, 1)?;
    let view = player.play()?.stepper.upgrade_item_view(given);
    let slots = view.map(|view| view.slots).unwrap_or_default();
    // A lightsaber always has its colour.
    if slots
        .iter()
        .any(|slot| slot.installed.is_some() && slot.kind.is_upgrade())
    {
        return Err("a weapon without parts was given, and has the parts of another now".into());
    }
    setup::give(player, places.part, 1)?;
    let name = called(player.play()?, given)?;
    if places.smith != places.ship {
        setup::move_on(player, places.ship)?;
    }
    let pack = player.play()?.stepper.party_pack();
    if !pack.iter().any(|(_, one)| name_of(one) == name) {
        return Err("the weapon was left behind".into());
    }
    use_thing(player, places.bench, places.answer, Shown::Workbench)?;
    player.robot.expect("#workbench")?.wait(0.5)?;
    player.whole("bench")?;
    // The places with a part in them, counted from 1, in all things of the pack: there can be several that are called the same, and one
    // out of a stack becomes a thing of its own.
    let filled = |player: &mut Player| -> Result<Vec<usize>> {
        let stepper = &player.play()?.stepper;
        let mut all = Vec::new();
        for (_, one) in stepper.party_pack() {
            let view = stepper.upgrade_item_view(one.item);
            let slots = view.map(|view| view.slots).unwrap_or_default();
            for slot in slots.iter().filter(|slot| slot.installed.is_some()) {
                let place = usize::from(slot.slot) + 1;
                all.extend(std::iter::repeat_n(place, one.stack.max(1) as usize));
            }
        }
        all.sort_unstable();
        Ok(all)
    };
    let before = filled(player)?;
    // In a later game, others have weapons with places too, and theirs come first.
    if player.later.is_some() || !player.robot.sees("Install") {
        // The pack comes after what everyone wears.
        let has = |player: &mut Player, count: usize| {
            player.robot.sees(&format!("#workbench > #{name}[{count}]"))
        };
        let last = (1..99).take_while(|count| has(player, *count)).last();
        let last = last.ok_or("the weapon is not on the page")?;
        player.press(&format!("#workbench > #{name}[{last}]"))?;
        player.robot.wait(0.3)?;
        player.look("weapon")?;
    }
    player.press("Install")?;
    player.until("the part is in the weapon", 5.0, |player| {
        Ok(filled(player)?.len() > before.len())
    })?;
    let count = filled(player)?.len() - before.len();
    if count > 1 {
        player.look("many")?;
        return Err(format!("one part is in {count} weapons now").into());
    }
    player.robot.wait(0.3)?;
    player.whole("installed")?;
    let now = filled(player)?;
    let count = |all: &[usize], place: usize| all.iter().filter(|own| **own == place).count();
    let more = |place: &&usize| count(&now, **place) > count(&before, **place);
    let place = now.iter().find(more);
    let place = place.ok_or("a part is somewhere else now")?;
    player.press(&format!("#Slot {place}"))?;
    player.robot.wait(0.3)?;
    player.press("Remove")?;
    player.until("the part is out again", 5.0, |player| {
        Ok(filled(player)? == before)
    })?;
    player.close()?;
    Ok(())
}

/// b. On the way off the ship one chooses who comes along.
fn crew(player: &mut Player, places: &Places) -> Result {
    let (area, script) = places.crew;
    setup::enter(player, places.camp)?;
    // Only some areas can make someone who was never there. In the others they have to be with the leader already.
    if area == places.camp {
        setup::available(player, places.friends)?;
        setup::away(player, places.friends[0].0)?;
    } else {
        setup::join(player, places.friends)?;
        setup::move_on(player, area)?;
    }
    setup::script(player, script)?;
    player.until("one is asked who comes along", 15.0, |player| {
        Ok(player.shown() == Shown::PartySelection)
    })?;
    player.robot.expect("#party selection")?.wait(0.5)?;
    player.whole("choice")?;
    let view = player.play()?.stepper.party_screen_view();
    let view = view.ok_or("there is nothing to choose")?;
    let count = |player: &mut Player, count: usize| {
        let words = format!("#count > {count} / {}", view.max_picks);
        let bare = format!("{count} / {}", view.max_picks);
        player.robot.sees(&words) || player.robot.sees(&bare)
    };
    let names: Vec<String> = places
        .friends
        .iter()
        .map(|(npc, _)| {
            let name = player
                .play()
                .ok()
                .and_then(|play| play.stepper.companion_first_name(*npc));
            name.unwrap_or_else(|| format!("Companion {}", npc + 1))
        })
        .collect();
    let is_chosen = |npc: i32| {
        let mut chosen = view.slots.iter().filter(|slot| slot.chosen);
        chosen.any(|slot| slot.npc == npc)
    };
    let mut choice: Vec<bool> = places
        .friends
        .iter()
        .map(|(npc, _)| is_chosen(*npc))
        .collect();
    let mut chosen = view.slots.iter().filter(|slot| slot.chosen).count();
    // Each press chooses someone, or takes them back. In the end it is one more or one less than at first.
    let is_forced = |npc: i32| {
        let mut forced = view.slots.iter().filter(|slot| slot.forced);
        forced.any(|slot| slot.npc == npc)
    };
    let free: Vec<usize> = (0..places.friends.len())
        .filter(|at| !is_forced(places.friends[*at].0))
        .collect();
    let (Some(first), Some(last)) = (free.first(), free.last()) else {
        return Err(NotRun::because("the story lets nobody be chosen there"));
    };
    for at in [*first, *last, *first] {
        player.press(&format!("#companions > #{}", names[at]))?;
        player.robot.wait(0.2)?;
        choice[at] = !choice[at];
        chosen = if choice[at] { chosen + 1 } else { chosen - 1 };
        if !count(player, chosen) {
            player.look("count")?;
            return Err(format!("{chosen} should be counted as chosen").into());
        }
    }
    player.look("chosen")?;
    player.press("Confirm")?;
    player.until("the choice was taken", 10.0, |player| {
        Ok(player.shown() != Shown::PartySelection)
    })?;
    let joined = player.until("they are in the party", 60.0, |player| {
        let play = player.robot.tree().resource::<Play>();
        Ok(play.is_some_and(|play| play.stepper.party_members().len() == chosen + 1))
    });
    if joined.is_err() {
        let world = &player.play()?.stepper.world;
        let known = |(_, name): &(i32, &str)| world.has_spawn_kit(name);
        let known: Vec<_> = places.friends.iter().map(known).collect();
        let stats = format!("{:?}", player.play()?.stepper.world.party().stats());
        player.tell(&format!("known: {known:?}, {stats}"));
    }
    joined?;
    player.arrive()?;
    player.look("away")?;
    Ok(())
}

/// b. Someone else leads, by key or button, and by a click on their picture. The way they fight is chosen on the page of the party.
fn leader(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.camp)?;
    setup::join(player, places.friends)?;
    setup::move_on(player, places.quiet)?;
    let now = |player: &mut Player| -> Result<usize> {
        let leader = player.play()?.stepper.leader_index();
        leader.ok_or_else(|| "nobody leads".into())
    };
    let first = now(player)?;
    player.look("three")?;
    let mut seen = vec![first];
    let others = player.play()?.stepper.party_members().len() - 1;
    for _ in 0..others.min(2) {
        if player.style == Style::Gamepad {
            player.tap(PadButton::North)?;
        } else {
            player.key("next_party_member")?;
        }
        let was = *seen.last().ok_or("nobody")?;
        player.until("someone else leads", 5.0, |player| Ok(now(player)? != was))?;
        seen.push(now(player)?);
        player.robot.wait(0.5)?;
        // The camera and the hands go with them.
        let from = player.stands()?;
        if player.walk()? < 1.0 {
            return Err(format!("whoever leads now does not walk from {from}").into());
        }
        player.look("leads")?;
    }
    if seen.iter().collect::<BTreeSet<_>>().len() != seen.len() {
        return Err("not everybody had a turn to lead".into());
    }
    if player.style == Style::Cursor {
        let play = player.play()?;
        let rows = play.stepper.combat_status();
        let own = rows.iter().find(|row| row.entity == Some(first));
        let name = own.map(|row| row.name.trim().to_owned());
        let name = name.ok_or("no picture")?;
        let name = if name.is_empty() { "Unnamed" } else { &name };
        player.robot.click(&format!("#{name}"))?;
        player.until("a click on the picture makes them lead", 5.0, |player| {
            Ok(now(player)? == first)
        })?;
    }

    player.open(Page::Party)?;
    player.whole("party")?;
    if !player.press_below("#party", Some("Aggressive"))? {
        return Err("there is no way to choose how someone fights".into());
    }
    player.until("someone fights in another way", 5.0, |player| {
        let stepper = &player.play()?.stepper;
        let all = stepper.party_members().into_iter();
        let mut ids = all.filter_map(|one| stepper.entity_id(one.index?));
        Ok(ids.any(|id| stepper.party_stance(id) == PartyStance::Aggressive))
    })?;
    // The figures of the party come a little later.
    player.robot.wait(2.0)?;
    player.look("stance")?;
    player.close()
}

/// b. A companion who leads is told to attack, keeps the order when another leads again, and has it taken back.
fn companions_orders(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.camp)?;
    setup::join(player, places.friends)?;
    setup::move_on(player, places.fight)?;
    setup::toughen(player, 100)?;
    let play = player.play()?;
    let enemies: Vec<_> = there(play)
        .into_iter()
        .filter(|one| one.hostile == Some(true) && one.action == Some(DefaultAction::Attack))
        .map(|one| one.target)
        .collect();
    let enemy = stand_before_one(player, "enemies", &enemies, &[8.0, 6.0, 10.0])?;
    let first = player.play()?.stepper.leader_index();
    // While the clock stands, orders only wait.
    if !player.play()?.stepper.tactical_pause() {
        player.pause_clock()?;
    }
    player.next_leader()?;
    let second = player.play()?.stepper.leader_index();
    if first == second {
        return Err("nobody else leads while the clock stands".into());
    }
    let enemy = player.point_at_enemy(enemy, &enemies)?;
    player.click()?;
    if player.style == Style::MouseLook {
        // While one plans, a click only chooses the enemy, for what the bar is asked for next.
        let chosen = player.robot.tree().resource::<View>();
        let chosen = chosen.and_then(|view| view.selected);
        if chosen.is_none() || chosen != player.play()?.stepper.entity_id(enemy) {
            return Err("a click while planning does not choose the enemy".into());
        }
        let slots = player.robot.tree().resource::<Fight>();
        let place = slots.and_then(|fight| {
            let mut slots = fight.slots.iter();
            slots.position(|slot| slot.is_usable && slot.deed == Some(Deed::Attack))
        });
        let place = place.ok_or("the attack is not on the bar")?;
        player.key(&format!("action_bar_{}", place + 1))?;
    }
    player.robot.wait(0.3)?;
    let of = |player: &mut Player, who: Option<usize>| -> Result<bool> {
        let rows = player.play()?.stepper.combat_status();
        let row = rows.into_iter().find(|row| row.entity == who);
        // An attack that waits for something else to end is one too.
        let all = row.map(|row| {
            let now = row.current.into_iter().chain(row.resumes);
            now.chain(row.orders)
        });
        Ok(all.is_some_and(|mut all| {
            all.any(|one| one.kind == "attack" && one.target == Some(enemy))
        }))
    };
    if !of(player, second)? {
        player.look("no-order")?;
        return Err("the companion was told to attack and has no such order".into());
    }
    player.look("ordered")?;
    for _ in 0..3 {
        if player.play()?.stepper.leader_index() == first {
            break;
        }
        player.next_leader()?;
    }
    if player.play()?.stepper.leader_index() != first {
        return Err("the first one does not get to lead again".into());
    }
    if !of(player, second)? {
        return Err("the order is gone since another leads".into());
    }
    if of(player, first)? && !orders(player.play()?).is_empty() {
        return Err("the order went to the one who leads now".into());
    }
    player.look("kept")?;
    let health = |player: &mut Player| -> Result<i32> {
        let bars = player.play()?.stepper.hp_bars();
        let bar = bars.iter().find(|bar| bar.index == enemy);
        Ok(bar.map_or(0, |bar| bar.hp))
    };
    let had = health(player)?;
    // In a later game there are more of them, and all have shields.
    let long = if player.later.is_some() { 200.0 } else { 40.0 };
    // Whoever has just joined a later game may never hit. That they strike is enough there.
    let own = second.and_then(|index| player.play().ok()?.stepper.entity_id(index));
    let whom = player.play()?.stepper.entity_id(enemy);
    let can_miss = player.later.is_some();
    player.play_mut()?.heard = Some(Vec::new());
    let result = player.until("the enemy was hurt or is dead", long, |player| {
        let heard = player.play()?.heard.iter().flatten();
        let mut blows = heard.filter_map(|event| match event {
            CoreEvent::AttackResolved {
                attacker, target, ..
            } => Some((Some(*attacker), Some(*target))),
            _ => None,
        });
        let struck = can_miss && blows.any(|blow| blow == (own, whom));
        Ok(struck || health(player)? < had)
    });
    player.play_mut()?.heard = None;
    result?;
    player.look("hurt")?;
    Ok(())
}

/// c. A mine in the pack can be laid.
fn lay(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.quiet)?;
    let mine = setup::give(player, places.trap, 1)?;
    let name = called(player.play()?, mine)?;
    let had = steps::count_of(player.play()?, mine);
    player.open(Page::Inventory)?;
    player.press("#to the pack")?;
    player.press_line("#pack", &name)?;
    player.whole("card")?;
    player.press("Lay it here")?;
    player.until("the page makes way for it", 3.0, |player| {
        Ok(player.shown() == Shown::World)
    })?;
    player.until("the mine lies on the floor", 20.0, |player| {
        let play = player.play()?;
        let lies = play.stepper.detected_traps().iter().any(|trap| trap.laid);
        Ok(lies && steps::count_of(play, mine) < had)
    })?;
    player.look("laid")?;
    Ok(())
}

/// c. A mine of the area is found and taken into the pack.
fn recover(player: &mut Player, plan: &Plan) -> Result {
    steps::mine(player, plan, TrapAction::Recover)
}

/// Stealth comes last on the wheel, after each line of powers.
fn stealth_by_wheel(player: &mut Player) -> Result {
    let stepper = &player.play()?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let powers = stepper.powers(leader);
    let powers = powers.iter().filter(|power| !power.conversation);
    let lines: BTreeSet<_> = powers.map(|power| power.line).collect();
    player.push(PadAxis::LeftTrigger, 1.0)?;
    // The first is above the middle, and the others follow to the right.
    let angle = -std::f32::consts::TAU / (lines.len() + 1) as f32;
    // It opens when the stick is pushed, and only hears what comes after that.
    for far in [0.8, 1.0] {
        player.push(PadAxis::RightX, angle.sin() * far)?;
        player.push(PadAxis::RightY, -angle.cos() * far)?;
        player.robot.expect("#powers")?;
    }
    player.robot.wait(0.2)?;
    player.look("wheel")?;
    player.push(PadAxis::LeftTrigger, 0.0)?;
    player.push(PadAxis::RightX, 0.0)?;
    player.push(PadAxis::RightY, 0.0)
}

/// c. A stealth field generator is put on, and the leader goes into stealth and out of it.
fn stealth(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.market)?;
    let belt = setup::give(player, places.belt, 1)?;
    let name = called(player.play()?, belt)?;
    player.open(Page::Inventory)?;
    player.press("#Belt")?;
    player.press_line("#pack", &name)?;
    player.press("#Equip")?;
    player.until("the belt is worn", 5.0, |player| {
        Ok(worn(player.play()?).contains(&(slots::BELT, name.clone())))
    })?;
    player.close()?;
    let is_hidden = |player: &mut Player| -> Result<bool> {
        let stepper = &player.play()?.stepper;
        let leader = stepper.leader_id().ok_or("nobody leads")?;
        Ok(stepper.world.is_stealthed(leader))
    };
    match player.style {
        Style::Gamepad => stealth_by_wheel(player)?,
        Style::Cursor => player.press("Stealth")?,
        Style::MouseLook => player.key("toggle_stealth")?,
    }
    player.until("the leader is in stealth", 10.0, is_hidden)?;
    player.robot.pass(1.0)?;
    player.look("hidden")?;
    if player.walk()? < 0.5 {
        return Err("whoever is in stealth does not walk".into());
    }
    if !is_hidden(player)? {
        return Err("stealth ends by walking".into());
    }
    if player.style == Style::Gamepad {
        stealth_by_wheel(player)?;
    } else {
        player.key("toggle_stealth")?;
    }
    player.until("the leader is seen again", 10.0, |player| {
        Ok(!is_hidden(player)?)
    })?;
    player.look("seen")?;
    Ok(())
}

/// Whether this is the first planet one could travel to. The page proposes it.
fn first_offered(view: &GalaxyMapView, planet: &PlanetView) -> bool {
    let mut all = view.planets.iter();
    let first = all.find(|one| one.available && one.selectable && one.planet.row != view.here);
    first.is_some_and(|first| first.planet.row == planet.planet.row)
}

/// d. The map of the galaxy opens on the ship. Another planet is chosen, if the story offers one.
fn galaxy(player: &mut Player, places: &Places) -> Result {
    let (area, script) = places.planets;
    let (ship, map) = places.map;
    setup::enter(player, area)?;
    setup::script(player, script)?;
    if map.is_empty() {
        // The script is the one that the ship's computer runs. It asks the story whether one may travel.
        let is_shown = player.until("the map is shown", 10.0, |player| {
            Ok(player.shown() == Shown::GalaxyMap)
        });
        if is_shown.is_err() {
            return Err(NotRun::because(
                "the story does not open the map this early",
            ));
        }
    } else {
        setup::move_on(player, ship)?;
        use_thing(player, map, 1, Shown::GalaxyMap)?;
    }
    player.robot.expect("#galaxy map")?.wait(1.0)?;
    player.whole("map")?;
    let view = player.play()?.stepper.galaxy_map_view();
    let view = view.ok_or("the map is shown and the core has none")?;
    let other = view.planets.iter().find(|one| {
        // A second press on the one that is chosen would travel at once.
        let is_other = ![view.here, view.selected].contains(&one.planet.row);
        one.available && one.selectable && is_other && !first_offered(&view, one)
    });
    let Some(other) = other else {
        player.press("Cancel")?;
        player.until("the map has closed", 5.0, |player| {
            Ok(player.shown() == Shown::World)
        })?;
        return Err(NotRun::because(
            "the map opens and closes, but the story offers no other planet yet",
        ));
    };
    let (row, name) = (
        other.planet.row,
        cotoroid_frontend::stepper::planet_display_name(other),
    );
    player.press(&format!("#{name}"))?;
    player.robot.wait(0.5)?;
    if !player.says("#destination", &name)? {
        return Err(format!("{name} was chosen, and the page names another planet").into());
    }
    player.look("chosen")?;
    player.press("#travel")?;
    player.until("the map has closed", 5.0, |player| {
        Ok(player.shown() != Shown::GalaxyMap)
    })?;
    let selected = player.play()?.stepper.world.galaxy().selected();
    if selected != row {
        return Err(format!("planet {row} was chosen, and the core has {selected}").into());
    }
    player.look("away")?;
    Ok(())
}

/// d. A match of Pazaak is played to its end, or given up after some sets.
fn pazaak(player: &mut Player, places: &Places) -> Result {
    setup::enter(player, places.pazaak.0)?;
    setup::credits(player, 1000)?;
    let has_cards = setup::give(player, plan::CARD, 12).is_ok();
    setup::script(player, places.pazaak.1)?;
    player.until("the table is shown", 10.0, |player| {
        Ok(player.shown() == Shown::Pazaak)
    })?;
    player.robot.expect("#pazaak")?.wait(0.5)?;
    player.whole("stake")?;
    let before = player.play()?.stepper.credits();
    let most = player.play()?.stepper.pazaak_view();
    let stake = if most.is_some_and(|view| view.max_bet > 1) {
        player.press("#stake more")?;
        2
    } else {
        0
    };
    player.press("Start")?;
    player.until("the match begins", 5.0, |player| {
        let view = player.play()?.stepper.pazaak_view();
        Ok(view.is_some_and(|view| view.stage != PazaakStage::Wager))
    })?;
    player.robot.wait(0.3)?;
    player.whole("table")?;
    let has = player.play()?.stepper.pazaak_view();
    let has = has.map_or(0, |view| view.wager);
    if has != stake {
        return Err(format!("{stake} were staked, and the core has {has}").into());
    }
    let (mut turns, mut waited, mut has_played) = (0, 0.0, false);
    while player.shown() == Shown::Pazaak && turns < 60 {
        let view = player.play()?.stepper.pazaak_view();
        let Some(view) = view else { break };
        if !(view.can_end_turn || view.can_stand) {
            // The other one thinks about it.
            player.robot.wait(0.2)?;
            waited += 0.2;
            if waited > 60.0 {
                return Err("the other one does not play".into());
            }
            continue;
        }
        // The first side card that is let go of by one click.
        if view.can_play_card && !has_played && view.player.total < 14 {
            let place = view.hand.iter().position(|one| !one.used);
            if let Some(place) = place {
                let left = view.hand.iter().filter(|one| !one.used).count();
                player.press_below(&format!("#card {place}"), None)?;
                player.until("the card is on the table", 3.0, |player| {
                    let view = player.play()?.stepper.pazaak_view();
                    let now =
                        view.map_or(0, |view| view.hand.iter().filter(|one| !one.used).count());
                    Ok(now < left)
                })?;
                player.look("card")?;
                has_played = true;
                continue;
            }
        }
        let deed = if view.player.total >= 17 {
            "Stand"
        } else {
            "End turn"
        };
        player.press(deed)?;
        player.robot.wait(0.3)?;
        turns += 1;
    }
    if player.shown() == Shown::Pazaak {
        player.look("long")?;
        return Err("the match has no end after 60 turns".into());
    }
    let end = player.play()?.stepper.pazaak_last_end();
    let end = end.ok_or("the match is over and has no end")?;
    let words = match format!("{:?}", end.end).as_str() {
        "Won" => "You won the match.",
        _ => "You lost the match.",
    };
    let after = player.play()?.stepper.credits();
    let by = i64::from(after) - i64::from(before);
    let is_right = match format!("{:?}", end.end).as_str() {
        "Won" => by == i64::from(stake),
        _ => by == -i64::from(stake),
    };
    // Someone may have something to say about it first.
    player.take_leave()?;
    player.robot.expect(words)?;
    player.look("end")?;
    if !is_right {
        return Err(format!(
            "the match ended {:?}, and the credits changed by {by}",
            end.end
        )
        .into());
    }
    if has_cards && !has_played {
        return Err("no card was played from the hand".into());
    }
    player.note = format!("{:?} after {turns} turns", end.end);
    Ok(())
}

/// Wait until a race or a turret game has begun and shows itself.
fn begin_game(player: &mut Player, module: &str, kind: MinigameKind) -> Result {
    setup::begin(player, module)?;
    let mut waited = 0.0;
    loop {
        if let Some(view) = player.play()?.stepper.minigame_view() {
            if view.kind != kind {
                return Err(format!("{:?} begins there", view.kind).into());
            }
            if !minigame::is_loading(player.robot.tree()) {
                break;
            }
        }
        if waited > 120.0 {
            return Err(NotRun::because("no such game begins there"));
        }
        if player.shown() == Shown::Talk {
            player.key("dialogue_continue")?;
        } else if player.robot.sees("#message") || player.is_film() {
            player.robot.press("Escape")?;
        }
        player.robot.pass(0.25)?;
        waited += 0.25;
    }
    player.take_up()?;
    player.robot.pass(0.5)?;
    player.look("start")?;
    Ok(())
}

/// d. A race: gears go up by hand, and the bike goes to both sides.
fn race(player: &mut Player, places: &Places) -> Result {
    begin_game(player, places.race, MinigameKind::Race)?;
    let (mut most, mut least, mut raises, mut fastest) = (0_i64, 0_i64, 0, 0);
    let (mut passed, mut round) = (0.0, 0);
    while passed < 150.0 {
        let Some(view) = player.play()?.stepper.minigame_view().cloned() else {
            break;
        };
        // The game says how to steer, and waits until that was read.
        if player.robot.sees("#message") {
            player.press("Continue")?;
            continue;
        }
        let side = view.craft.offset_micro[0];
        (most, least) = (most.max(side), least.min(side));
        raises = raises.max(view.craft.raises);
        fastest = fastest.max(view.craft.speed_milli);
        let right = round % 2 == 0;
        player.steer(Some(right))?;
        for _ in 0..2 {
            player.fire(true)?;
            player.robot.pass(0.1)?;
            player.fire(false)?;
            player.robot.pass(0.3)?;
        }
        passed += 0.8;
        round += 1;
        if round == 12 {
            player.look("race")?;
        }
    }
    player.steer(None)?;
    if raises == 0 {
        return Err("the bike was never put into another gear".into());
    }
    if most == 0 || least == 0 {
        return Err(format!("the bike went from {least} to {most} only").into());
    }
    if player.play()?.stepper.minigame_view().is_some() {
        return Err(format!("the race has no end after {passed:.0} s").into());
    }
    player.note = format!(
        "{raises} times faster, up to {} m/s, over after {passed:.0} s",
        fastest / 1000
    );
    player.robot.wait(1.0)?;
    player.look("end")?;
    Ok(())
}

/// d. The guns of a turret go where one aims, and fire.
fn turret(player: &mut Player, places: &Places) -> Result {
    begin_game(player, places.turret, MinigameKind::Turret)?;
    let aim = |player: &mut Player| -> Result<[i64; 3]> {
        let view = player.play()?.stepper.minigame_view();
        Ok(view.ok_or("the game is over already")?.craft.offset_micro)
    };
    let before = aim(player)?;
    if player.style == Style::Gamepad {
        for (axis, value) in [(PadAxis::RightX, 0.8), (PadAxis::LeftX, 0.8)] {
            player.push(axis, value)?;
            player.robot.pass(0.5)?;
            player.push(axis, 0.0)?;
        }
    } else {
        player.move_by(Vec2::new(120.0, 40.0))?;
    }
    player.robot.pass(0.2)?;
    let after = aim(player)?;
    if before == after {
        return Err("the guns do not follow the hand".into());
    }
    let mut most = 0;
    for round in 0..24 {
        player.fire(true)?;
        player.robot.pass(0.15)?;
        let view = player.play()?.stepper.minigame_view();
        most = most.max(view.map_or(0, |view| view.bullets.len()));
        player.fire(false)?;
        player.robot.pass(0.1)?;
        if round == 6 {
            player.look("fire")?;
        }
    }
    if most == 0 {
        return Err("the guns do not fire".into());
    }
    player.note = format!("up to {most} shots in the air");
    Ok(())
}

/// d. KotOR II: the page with the parts of the swoop bike opens and closes. The game has no other part than those it comes with.
fn swoop(player: &mut Player, places: &Places) -> Result {
    if !places.has_bike {
        return Err(NotRun::because("the game has no such page"));
    }
    setup::enter(player, places.ship)?;
    setup::bike(player)?;
    player.until("the page is shown", 5.0, |player| {
        Ok(player.shown() == Shown::Swoop)
    })?;
    player.robot.expect("#swoop upgrades")?.wait(0.3)?;
    player.whole("parts")?;
    player.press("Close")?;
    player.until("the page has closed", 5.0, |player| {
        Ok(player.shown() == Shown::World)
    })?;
    player.look("closed")?;
    Ok(())
}
