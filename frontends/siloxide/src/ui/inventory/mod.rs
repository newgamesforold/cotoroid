// SPDX-License-Identifier: GPL-3.0-or-later
//! What the party has (`inventory_panel.gd`): what someone wears around their figure, and behind it the pack, with what
//! each thing does beside what is worn now. The core owns the things; the page only asks it to move them.

mod card;
mod gear;
mod list;

use cotoroid_core::items::slots;
use cotoroid_protocol::{CommandId, CommandOutcome, EntityId, ItemId, ItemView};
use siloxide::prelude::*;

use super::figure::{Trial, framed, look_of};
use super::goods::{Good, Sieve, Tab, destination, emptied, grouped, refusal};
use super::{complain, hud, kit, member, praise, workspace};
use crate::play::Play;

/// What can be worn, in the order of the page.
pub const WORN: [(u8, &str); 9] = [
    (slots::HEAD, "Head"),
    (slots::IMPLANT, "Implant"),
    (slots::BODY, "Body"),
    (slots::HANDS, "Hands"),
    (slots::LEFT_ARM, "Left arm"),
    (slots::RIGHT_ARM, "Right arm"),
    (slots::BELT, "Belt"),
    (slots::RIGHT_WEAPON, "Right hand"),
    (slots::LEFT_WEAPON, "Left hand"),
];

/// What a slot is called.
#[must_use]
pub fn slot_title(slot: u8) -> &'static str {
    match slot {
        slots::RIGHT_WEAPON_2 => "Right hand (set 2)",
        slots::LEFT_WEAPON_2 => "Left hand (set 2)",
        _ => WORN
            .iter()
            .find(|worn| worn.0 == slot)
            .map_or("Slot", |worn| worn.1),
    }
}

/// A thing as the pages show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thing {
    pub good: Good,
    pub icon: Option<String>,
    pub about: String,
    pub base: i32,
    pub takes_both_hands: bool,
}

/// What a thing is called.
#[must_use]
pub fn name_of(item: &ItemView) -> String {
    let name = item.text.name.clone().filter(|name| !name.is_empty());
    let tag = || (!item.tag.is_empty()).then(|| item.tag.clone());
    name.or_else(tag)
        .unwrap_or_else(|| format!("base {}", item.base_item))
}

#[must_use]
pub fn thing(play: &Play, item: &ItemView) -> Thing {
    let stepper = &play.stepper;
    Thing {
        good: Good {
            id: item.item,
            name: name_of(item),
            slots: item.equip_slots,
            // A mine is laid from the same place.
            is_usable: item.usable || stepper.is_mine(item.item),
            is_plot: stepper.is_plot(item.item),
            is_upgrade: stepper.is_upgrade(item.item),
            count: item.stack,
            charges: stepper.item_charges(item.item),
            arrived: stepper.arrived(item.item),
        },
        icon: stepper.item_icon_resref(item.item),
        about: tidy(item.text.description.as_deref().unwrap_or_default()),
        base: item.base_item,
        takes_both_hands: stepper.uses_both_hands(item.item),
    }
}

/// A description without returns, and without more than one empty line in a row.
fn tidy(text: &str) -> String {
    let mut text = text.trim().replace('\r', "");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text
}

/// What the page asked of the core, until it is done.
#[derive(Debug, Clone)]
struct Asked {
    id: CommandId,
    member: EntityId,
    item: ItemId,
    name: String,
    /// What goes back into the pack for it.
    returned: Vec<(ItemId, String)>,
    /// The slot it goes to, and what was worn there. `None` if it is taken off.
    goes_to: Option<(u8, Option<ItemId>)>,
}

/// What the page shows and what was chosen on it. A resource of the tree.
#[derive(Debug, Default)]
pub struct Shelf {
    /// The pack, not what is worn.
    is_pack: bool,
    sieve: Sieve,
    selected: Option<ItemId>,
    /// The slot that was chosen for the thing among those where it may go.
    chosen: Option<u8>,
    is_compact: bool,
    asked: Option<Asked>,
    /// What all of the following was made for.
    made_for: Option<(u64, u64, EntityId, bool)>,
    member: Option<EntityId>,
    is_leader: bool,
    pack: Vec<Thing>,
    worn: Vec<(u8, Thing)>,
    /// What is listed: a thing of the pack by its place there, and whether it can be worn where one wants it.
    listed: Vec<(usize, bool)>,
    /// Where the selected thing can go, and which of these it will.
    legal: Vec<u8>,
    goes_to: Option<u8>,
    /// The slot whose thing it is compared with, although it may not be worn yet.
    compared: Option<u8>,
}

impl Shelf {
    fn in_pack(&self, id: ItemId) -> Option<&Thing> {
        self.pack.iter().find(|thing| thing.good.id == id)
    }

    fn worn_as(&self, id: ItemId) -> Option<(u8, &Thing)> {
        let mut worn = self.worn.iter();
        let found = worn.find(|(_, thing)| thing.good.id == id);
        found.map(|(slot, thing)| (*slot, thing))
    }

    fn worn_in(&self, slot: u8) -> Option<&Thing> {
        let mut worn = self.worn.iter();
        worn.find(|(own, _)| *own == slot).map(|(_, thing)| thing)
    }

    /// Read again what the party has if the core moved something.
    fn read(&mut self, play: &Play, member: EntityId) {
        let stepper = &play.stepper;
        let is_leader = stepper.leader_id() == Some(member);
        let made_for = Some((play.game, stepper.item_serial(), member, is_leader));
        if self.made_for == made_for {
            return;
        }
        self.made_for = made_for;
        (self.member, self.is_leader) = (Some(member), is_leader);
        let pack = stepper.party_pack();
        self.pack = pack.iter().map(|(_, item)| thing(play, item)).collect();
        let worn = stepper.equipment(member);
        self.worn = worn
            .iter()
            .map(|worn| (worn.slot, thing(play, &worn.item)))
            .collect();
        // What is gone is no longer chosen. Nothing else is chosen in its place.
        self.selected = self
            .selected
            .filter(|id| self.in_pack(*id).is_some() || self.worn_as(*id).is_some());
        self.sift(play);
    }

    /// Work out what is listed and where the selected thing goes, after anything was chosen.
    fn sift(&mut self, play: &Play) {
        let goods: Vec<Good> = self.pack.iter().map(|thing| thing.good.clone()).collect();
        let kept = self.sieve.sift(&goods);
        let place = |good: &Good| goods.iter().position(|one| one.id == good.id);
        let mut listed: Vec<(usize, bool)> = kept
            .iter()
            .filter_map(place)
            .map(|place| (place, true))
            .collect();
        if let (Some(slot), Some(member)) = (self.sieve.slot, self.member) {
            for (place, can_wear) in &mut listed {
                let legal = legal(play, member, goods[*place].id);
                let is_hand = Tab::of(slot) == Tab::Weapons;
                *can_wear = legal.contains(&slot) || is_hand && !legal.is_empty();
            }
            // What can be worn comes first.
            listed.sort_by_key(|(_, can_wear)| !can_wear);
        }
        self.listed = listed;
        if self.is_pack && self.selected.is_none() {
            let first = self.listed.first();
            self.selected = first.map(|(place, _)| self.pack[*place].good.id);
        }
        (self.legal, self.goes_to, self.compared) = (Vec::new(), None, None);
        let (Some(id), Some(member)) = (self.selected, self.member) else {
            return;
        };
        if self.in_pack(id).is_none() {
            return;
        }
        self.legal = legal(play, member, id);
        self.goes_to = destination(&self.legal, self.sieve.slot, self.chosen);
        let fitting = play.stepper.item_options(member, id);
        let fitting = fitting.map(|options| options.equipment).unwrap_or_default();
        let fitting: Vec<u8> = fitting.iter().map(|slot| slot.slot).collect();
        self.compared = self
            .goes_to
            .or_else(|| destination(&fitting, self.sieve.slot, self.chosen));
    }

    /// What the selected thing would look like on whoever it is for.
    fn trial(&self) -> Option<Trial> {
        let thing = self.in_pack(self.selected.filter(|_| self.is_pack)?)?;
        Some(Trial {
            item: thing.good.id,
            slot: self.goes_to.or(self.compared)?,
            takes_both_hands: thing.takes_both_hands,
        })
    }
}

/// The slots where `member` may wear something.
fn legal(play: &Play, member: EntityId, item: ItemId) -> Vec<u8> {
    let options = play.stepper.item_options(member, item);
    let slots = options.map(|options| options.equipment).unwrap_or_default();
    let legal = slots.iter().filter(|slot| slot.legal);
    legal.map(|slot| slot.slot).collect()
}

/// Change what is chosen on the page.
fn change(tree: &mut Tree, by: impl FnOnce(&mut Shelf)) {
    let Some(member) = member(tree) else { return };
    tree.with_resource::<Shelf, _>(|shelf, tree| {
        by(shelf);
        if let Some(play) = tree.resource::<Play>() {
            shelf.read(play, member);
            shelf.sift(play);
        }
    });
}

/// Keep up with the core while the page is open.
pub fn update(tree: &mut Tree) {
    let Some(member) = member(tree) else { return };
    let told = tree.with_resource::<Shelf, _>(|shelf, tree| {
        let play = tree.resource::<Play>()?;
        shelf.read(play, member);
        let asked = shelf.asked.clone()?;
        let told = told(shelf, play, &asked)?;
        shelf.asked = None;
        Some(told)
    });
    match told.flatten() {
        Some(Ok(text)) => praise(tree, text),
        Some(Err(text)) => complain(tree, text),
        None => {}
    }
}

/// What became of what was asked of the core. `None` while that is not known.
fn told(shelf: &Shelf, play: &Play, asked: &Asked) -> Option<Result<String, String>> {
    if let Some((_, CommandOutcome::Rejected(_))) = play.stepper.result(asked.id) {
        let reason = play.stepper.command_reject_reason(asked.id);
        return Some(Err(refusal(&reason).to_owned()));
    }
    if shelf.member != Some(asked.member) {
        return None;
    }
    let is_worn = shelf.worn_as(asked.item).is_some();
    let Some((slot, before)) = asked.goes_to else {
        // It may have joined others of its kind in the pack, and is not told apart from them any more.
        let text = format!("{} is back in the pack.", asked.name);
        return (!is_worn).then_some(Ok(text));
    };
    // One out of several of a kind is another thing once it is worn.
    let is_one_of_them = shelf
        .worn_in(slot)
        .is_some_and(|thing| Some(thing.good.id) != before && thing.good.name == asked.name);
    if !is_worn && !is_one_of_them {
        return None;
    }
    let back = asked.returned.iter();
    let back = back.filter(|(id, _)| shelf.worn_as(*id).is_none());
    let back: Vec<&str> = back.map(|(_, name)| name.as_str()).collect();
    Some(Ok(if back.is_empty() {
        format!("Equipped {}.", asked.name)
    } else {
        format!(
            "Equipped {}. Back in the pack: {}.",
            asked.name,
            back.join(", ")
        )
    }))
}

/// The page is opened: what is worn comes first.
pub fn begin(tree: &mut Tree) {
    let old = tree.resource::<Shelf>();
    let shelf = Shelf {
        is_compact: old.is_some_and(|shelf| shelf.is_compact),
        ..Shelf::default()
    };
    tree.insert_resource(shelf);
    update(tree);
}

/// What the keys of the page do. Returns whether Escape led back to what is worn, so that the page stays open.
pub fn back(tree: &mut Tree) -> bool {
    let is_pack = tree.resource::<Shelf>().is_some_and(|shelf| shelf.is_pack);
    if is_pack {
        change(tree, |shelf| {
            shelf.is_pack = false;
            shelf.sieve.slot = None;
        });
    }
    is_pack
}

/// Look at the next part of the pack, or the one before.
pub fn step_tab(tree: &mut Tree, by: isize) {
    change(tree, |shelf| {
        if shelf.is_pack {
            shelf.sieve.turn_to(shelf.sieve.tab.step(by));
        }
    });
}

/// Look for something for a slot. What is worn there is selected.
fn look_for(shelf: &mut Shelf, slot: u8) {
    let is_same = shelf.is_pack && shelf.sieve.slot == Some(slot);
    shelf.chosen = None;
    if is_same {
        shelf.sieve.slot = None;
        shelf.sieve.tab = Tab::All;
        return;
    }
    shelf.sieve = Sieve {
        tab: Tab::of(slot),
        slot: Some(slot),
        words: String::new(),
        ..shelf.sieve.clone()
    };
    let worn = shelf.worn_in(slot).map(|thing| thing.good.id);
    shelf.selected = worn.or(shelf.selected);
    shelf.is_pack = true;
}

/// Put on what is selected. A list that was opened for one slot has done its work then.
fn wear(tree: &mut Tree) {
    change(tree, |_| {});
    let asked = tree.with_resource::<Shelf, _>(|shelf, tree| {
        let play = tree.resource_mut::<Play>()?;
        let (member, slot) = (shelf.member?, shelf.goes_to?);
        let thing = shelf.in_pack(shelf.selected?)?.clone();
        let returned = emptied(slot, thing.takes_both_hands);
        let returned = returned.iter().filter_map(|slot| shelf.worn_in(*slot));
        let returned = returned.map(|thing| (thing.good.id, thing.good.name.clone()));
        let returned = returned.collect();
        let before = shelf.worn_in(slot).map(|thing| thing.good.id);
        let id = play.stepper.equip_for(member, thing.good.id, slot);
        shelf.asked = Some(Asked {
            id,
            member,
            item: thing.good.id,
            name: thing.good.name,
            returned,
            goes_to: Some((slot, before)),
        });
        Some(shelf.sieve.slot.is_some())
    });
    if asked.flatten() == Some(true) {
        back(tree);
    }
}

/// Take off what is selected.
fn take_off(tree: &mut Tree) {
    tree.with_resource::<Shelf, _>(|shelf, tree| {
        let play = tree.resource_mut::<Play>()?;
        let member = shelf.member?;
        let (_, thing) = shelf.worn_as(shelf.selected?)?;
        let (item, name) = (thing.good.id, thing.good.name.clone());
        let id = play.stepper.unequip_for(member, item);
        shelf.asked = Some(Asked {
            id,
            member,
            item,
            name,
            returned: Vec::new(),
            goes_to: None,
        });
        Some(())
    });
}

/// Use something. The page closes, so that the world goes on and one can aim.
fn use_up(tree: &mut Tree, item: ItemId) {
    let shelf = tree.resource::<Shelf>();
    if !shelf.is_some_and(|shelf| shelf.is_leader) {
        complain(tree, "Only the controlled character uses items.");
        return;
    }
    let found = shelf.and_then(|shelf| shelf.in_pack(item));
    let name = found.map(|thing| thing.good.name.clone());
    super::open(tree, None);
    hud::fight::use_item(tree, item, &name.unwrap_or_default());
}

/// The page with what the party has.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    if tree.resource::<Shelf>().is_none() {
        begin(tree);
    }
    let credits = follow(
        |tree| {
            tree.resource::<Play>()
                .map_or(0, |play| play.stepper.credits())
        },
        |_, credits| {
            row()
                .gap(kit::u(0.5))
                .child(
                    label("Credits")
                        .uppercase()
                        .style("Subheading")
                        .align_y(Align::Center),
                )
                .child(label(&grouped(*credits)).style("Name").name("credits"))
        },
    );
    let beside = row()
        .gap(12.0)
        .expand_x()
        .child(super::members())
        .child(spacer())
        .child(credits)
        .child(super::close_button());
    let side =
        |in_gear: fn(&mut Tree) -> Child, in_pack: fn(&mut Tree) -> Child, shares: [f32; 2]| {
            follow(is_pack, move |tree, is_pack| {
                if *is_pack {
                    in_pack(tree)
                } else {
                    in_gear(tree)
                }
            })
            .expand()
            // The pack needs more room than what is worn.
            .behavior(Share(shares))
        };
    let content = row()
        .gap(kit::u(0.8))
        .expand()
        .child(side(gear::left, list::pack, [1.0, 1.55]).min_size(kit::u(16.7), 0.0))
        .child(middle())
        .child(side(gear::right, card::card, [1.0, 1.15]).min_size(kit::u(16.7), 0.0));
    workspace("Inventory", beside, content).name("inventory")
}

pub(super) fn is_pack(tree: &Tree) -> bool {
    tree.resource::<Shelf>().is_some_and(|shelf| shelf.is_pack)
}

/// Gives a part of the page another share of its width when the pack is looked at.
#[derive(Debug)]
struct Share([f32; 2]);

impl Behavior for Share {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let share = self.0[usize::from(is_pack(tree))];
        let is_same = tree
            .get::<Control>(node)
            .is_some_and(|control| control.stretch == share);
        if !is_same && let Some(control) = tree.control(node) {
            control.stretch = share;
        }
    }
}

/// Whoever it is about, with the thing that is looked at on them.
fn middle() -> Element<Plain> {
    let words = follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let member = member(tree)?;
            let level = play
                .stepper
                .character_sheet(member)
                .map(|sheet| sheet.level);
            Some((hud::name_of(play, member), level))
        },
        |_, who| {
            let (name, level) = who.clone().unwrap_or_default();
            let level = level.map(|level| format!("Level {level}"));
            column()
                .gap(kit::u(0.2))
                .child(
                    label(&name)
                        .uppercase()
                        .style("Heading")
                        .align_x(Align::Center),
                )
                .child(
                    label(&level.unwrap_or_default())
                        .uppercase()
                        .style("Subheading")
                        .align_x(Align::Center),
                )
        },
    );
    let who = framed(kit::u(5.2), |tree| {
        let play = tree.resource::<Play>()?;
        let trial = tree.resource::<Shelf>().and_then(Shelf::trial);
        look_of(play, member(tree)?, trial)
    });
    who.expand()
        .min_size(kit::u(14.7), 0.0)
        .behavior(Share([1.5, 1.0]))
        .child(words.place(Place::Top, kit::u(0.9)).untouchable())
}
