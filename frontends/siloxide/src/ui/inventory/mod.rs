// SPDX-License-Identifier: GPL-3.0-or-later
//! What the party has (`inventory_panel.gd`): what someone wears around their figure, and behind it the pack, with what
//! each thing does beside what is worn now. The core owns the things; the page only asks it to move them.

mod card;
mod gear;
mod list;

use cotoroid_core::items::slots;
use cotoroid_protocol::{CommandId, CommandOutcome, EntityId, ItemId, ItemView};
use siloxide::prelude::*;

use super::backdrop::{self, Bay};
use super::bay::{self, Around, Frame, Put, Spot, around};
use super::figure::{Trial, figure, look_of};
use super::goods::{Class, Good, Sieve, Tab, destination, emptied, grouped, refusal};
use super::item_tip::figures;
use super::{Page, Shown, complain, hud, kit, member, page, praise, shown, wares};
use crate::menu::pad::uses_pad;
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
    /// The damage of a weapon or the defence of armour, and what a critical hit of a weapon needs and does.
    pub worth: String,
    pub critical: String,
}

/// What a weapon or armour does for someone in a slot, for the columns of the list.
pub(crate) fn weigh(play: &Play, member: EntityId, thing: &mut Thing, slot: u8) {
    let Some(own) = figures(play, Some(member), thing, slot) else {
        return;
    };
    let card = &own.card;
    if card.dice.is_some() {
        let (least, most) = own
            .total
            .as_ref()
            .map_or_else(|| own.damage(), |total| total.damage);
        thing.worth = format!("{least}–{most}");
        thing.good.worth = Some((least + most) * 5);
        let from = card.crit_from.unwrap_or(20);
        let from = if from < 20 {
            format!("{from}–20")
        } else {
            "20".to_owned()
        };
        thing.critical = format!("{from} ×{}", card.crit_multiplier.unwrap_or(2));
    } else if card.base_defence.is_some() {
        thing.worth = own.defence().to_string();
        thing.good.worth = Some(own.defence() * 10);
    }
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
            worth: None,
            gain: None,
        },
        worth: String::new(),
        critical: String::new(),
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
    /// The pack was just opened, and the selected row gets the focus as soon as it is there.
    wants_focus: bool,
    sieve: Sieve,
    selected: Option<ItemId>,
    /// The slot that was chosen for the thing among those where it may go.
    chosen: Option<u8>,
    asked: Option<Asked>,
    /// What all of the following was made for.
    made_for: Option<(u64, u64, EntityId, bool)>,
    member: Option<EntityId>,
    is_leader: bool,
    pack: Vec<Thing>,
    /// What came last.
    newest: Vec<ItemId>,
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
        let weighed = |item: &ItemView, slot: Option<u8>| {
            let mut thing = thing(play, item);
            let usual = match thing.good.class() {
                Class::Weapon => Some(slots::RIGHT_WEAPON),
                Class::Armour => Some(slots::BODY),
                _ => None,
            };
            if let Some(slot) = usual.map(|usual| slot.unwrap_or(usual)) {
                weigh(play, member, &mut thing, slot);
            }
            thing
        };
        let worn = stepper.equipment(member);
        self.worn = worn
            .iter()
            .map(|worn| (worn.slot, weighed(&worn.item, Some(worn.slot))))
            .collect();
        let pack = stepper.party_pack();
        self.pack = pack.iter().map(|(_, item)| weighed(item, None)).collect();
        for place in 0..self.pack.len() {
            let slot = match self.pack[place].good.class() {
                Class::Weapon => slots::RIGHT_WEAPON,
                _ => slots::BODY,
            };
            // Whoever wears no armour has a defence of 0 by it. Without a weapon there is nothing to compare with.
            let nothing = (slot == slots::BODY).then_some(0);
            let now = self.worn_in(slot).map_or(nothing, |thing| thing.good.worth);
            let good = &mut self.pack[place].good;
            good.gain = good.worth.zip(now).map(|(own, now)| own - now);
        }
        let mut last: Vec<_> = self.pack.iter().map(|thing| &thing.good).collect();
        last.sort_by_key(|good| std::cmp::Reverse(good.arrived));
        // Among a few things one sees that anyway.
        let is_long = last.len() > 6;
        self.newest = last.iter().take(3).map(|good| good.id).collect();
        if !is_long {
            self.newest.clear();
        }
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

    /// Where the selected thing is in the list.
    fn row(&self) -> Option<usize> {
        let id = self.selected?;
        let is_it = |(place, _): &(usize, bool)| self.pack[*place].good.id == id;
        self.listed.iter().position(is_it)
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
    // Whoever clicks goes on with the mouse, and what is worn stays selected.
    let is_clicked = !uses_pad(tree) && !tree.is_focus_shown();
    let row = tree.with_resource::<Shelf, _>(|shelf, tree| {
        let before = (shelf.is_pack, shelf.sieve.clone());
        by(shelf);
        shelf.wants_focus |= shelf.is_pack && !before.0 && !is_clicked;
        if let Some(play) = tree.resource::<Play>() {
            shelf.read(play, member);
            shelf.sift(play);
        }
        // What is selected stays in sight when the list becomes another one.
        (before != (shelf.is_pack, shelf.sieve.clone()))
            .then(|| shelf.row())
            .flatten()
    });
    if let Some(row) = row.flatten() {
        list::show(tree, row);
    }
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
    tree.insert_resource(Shelf::default());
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
        shelf.sieve.turn_to(Tab::All);
        return;
    }
    shelf.sieve.turn_to(Tab::of(slot));
    shelf.sieve.slot = Some(slot);
    shelf.sieve.words.clear();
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
/// What is worn in the slot that one looks for something for.
fn worn_there(tree: &Tree) -> Option<ItemId> {
    let is_open = shown(tree) == Shown::Page(Page::Inventory);
    let shelf = tree
        .resource::<Shelf>()
        .filter(|shelf| is_open && shelf.is_pack)?;
    shelf.worn_in(shelf.sieve.slot?).map(|thing| thing.good.id)
}

/// Whether [`clear_slot`] would do anything.
pub fn can_clear_slot(tree: &Tree) -> bool {
    worn_there(tree).is_some()
}

/// Take off what is worn in the slot that one looks for something for (a button of the gamepad).
pub fn clear_slot(tree: &mut Tree) {
    if let Some(worn) = worn_there(tree) {
        change(tree, |shelf| shelf.selected = Some(worn));
        take_off(tree);
    }
}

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
    let behind = backdrop::with_bay(|tree| {
        let aside = Frame::of(tree.ui_size()).aside();
        let shift = if is_pack(tree) { aside } else { 0.0 };
        let vitals = tree.resource::<Play>().zip(member(tree));
        let vitals = vitals.and_then(|(play, member)| play.stepper.character_sheet(member));
        let share = |now, most| (most > 0).then(|| kit::share(now, most));
        Bay {
            shift,
            vitality: vitals
                .as_ref()
                .and_then(|sheet| share(sheet.hit_points, sheet.max_hit_points)),
            force: vitals.and_then(|sheet| share(sheet.force_points, sheet.max_force_points)),
        }
    });
    let body = around().put(&whole(), figure_of()).put(
        &whole(),
        follow(
            |tree| (is_pack(tree), Frame::of(tree.ui_size()).is_tight()),
            |tree, (is_pack, _)| {
                if *is_pack {
                    Child::from(pack(tree))
                } else {
                    gear::gear().into()
                }
            },
        ),
    );
    let beside = row()
        .gap(kit::u(1.2))
        .expand_x()
        .child(spacer())
        .child(credits())
        .child(super::close_button());
    page::page("Inventory", beside, behind, body).name("inventory")
}

fn whole() -> Spot {
    Spot::straight(|frame| Rect {
        min: Vec2::ZERO,
        max: frame.window,
    })
}

/// How much money the party has.
pub fn credits() -> Element<Follow> {
    follow(
        |tree| {
            let credits = tree.resource::<Play>();
            let credits = credits.map_or(0, |play| play.stepper.credits());
            (credits, Frame::of(tree.ui_size()).is_tight())
        },
        |_, (credits, is_tight)| {
            let words = if *is_tight { "cr" } else { "credits" };
            row()
                .gap(kit::u(0.5))
                .align_y(Align::Center)
                .child(label(&grouped(*credits)).style("Name").name("credits"))
                .child(label(words).style("Faint").align_y(Align::Center))
        },
    )
}

pub(super) fn is_pack(tree: &Tree) -> bool {
    tree.resource::<Shelf>().is_some_and(|shelf| shelf.is_pack)
}

/// Let the list of the pack take the focus: what is selected in it, or else its first line. Returns whether there is one.
pub fn to_list(tree: &mut Tree) -> bool {
    let shelf = tree.resource_mut::<Shelf>();
    let Some(shelf) = shelf.filter(|shelf| shelf.is_pack && !shelf.listed.is_empty()) else {
        return false;
    };
    shelf.wants_focus = true;
    true
}

/// The list and what is chosen in it, beside the bay that has moved out of their way. Where there is little room, the list gets
/// all of the height, and the card stands beside it.
fn pack(tree: &mut Tree) -> Element<Around> {
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    let [head, rows, foot] = wares::beside_the_bay(is_tight);
    let card = card::card(is_tight);
    around()
        .put(&head, head.panel("Sheet", kit::u(0.7), list::head(tree)))
        .put(&rows, rows.panel("Sheet", kit::u(0.5), list::rows()))
        .put(&foot, foot.panel("Sheet", kit::u(0.7), card).name("card"))
}

/// Whoever it is about, with the thing that is looked at on them. They move with the bay.
fn figure_of() -> Element<Around> {
    let spot = {
        Spot::straight(move |frame| {
            let middle = frame.middle();
            Rect {
                min: Vec2::new(
                    frame.left_at(bay::EDGE, 0.0, middle.y) + kit::u(1.0),
                    frame.top() + kit::u(3.0),
                ),
                max: Vec2::new(
                    frame.right_at(bay::EDGE, 0.0, middle.y) - kit::u(1.0),
                    frame.foot() + kit::u(0.6),
                ),
            }
        })
    };
    let who = figure(|tree| {
        let play = tree.resource::<Play>()?;
        let trial = tree.resource::<Shelf>().and_then(Shelf::trial);
        look_of(play, member(tree)?, trial)
    });
    around().put(&spot, who.name("figure")).behavior(Follows {
        now: 0.0,
        window: Vec2::ZERO,
    })
}

/// Keeps the figure in the middle of the bay while that moves.
#[derive(Debug)]
struct Follows {
    now: f32,
    window: Vec2,
}

impl Behavior for Follows {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let aside = Frame::of(tree.ui_size()).aside();
        let wanted = if is_pack(tree) { aside } else { 0.0 };
        let is_there = self.now == wanted && self.window == tree.ui_size();
        self.window = tree.ui_size();
        if is_there {
            return;
        }
        // As fast as the bay: at first much, and less and less.
        let left = (self.now - wanted).abs() / aside.abs();
        let time = 1.0 - left.cbrt() + delta / backdrop::SLIDE;
        let share = if super::moves_less(tree) {
            1.0
        } else {
            backdrop::ease(time)
        };
        let from = aside - wanted;
        self.now = if share >= 0.999 {
            wanted
        } else {
            wanted + from * (1.0 - share)
        };
        let by = self.now * tree.ui_size().y;
        tree.shift(node, Vec2::new(by, 0.0), Color::WHITE);
    }
}
