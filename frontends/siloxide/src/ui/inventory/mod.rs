// SPDX-License-Identifier: GPL-3.0-or-later
//! What the party has (`inventory_panel.gd`): what someone wears around their figure, and behind it the pack, with what
//! each thing does beside what is worn now. The core owns the things; the page only asks it to move them.

mod card;
mod gear;
mod list;

use cotoroid_core::items::card::ItemCard;
use cotoroid_core::items::slots;
use cotoroid_frontend::item_effects::{effects, effects_beside_figures};
use cotoroid_protocol::{CommandId, CommandOutcome, EntityId, ItemId, ItemView};
use siloxide::prelude::*;

use super::backdrop::{self, Bay};
use super::bay::{self, Around, Frame, Put, Spot, around};
use super::figure::{Trial, figure, look_of};
use super::figures::number;
use super::goods::{Class, Good, Sieve, Tab, destination, emptied, grouped, refusal};
use super::item_tip::figures;
use super::wares::{self, Fit};
use super::{Page, Shown, complain, hud, kit, member, page, people, praise, shown};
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Thing {
    pub good: Good,
    pub icon: Option<String>,
    pub about: String,
    pub base: i32,
    pub takes_both_hands: bool,
    /// The damage of a weapon or the defence of armour, and what a critical hit of a weapon needs and does.
    pub worth: String,
    pub critical: String,
    /// What a hit does on average, and how a weapon is held.
    pub average: String,
    pub hands: &'static str,
    /// Its properties, in one line.
    pub does: String,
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
        thing.average = number(f64::from(least + most) / 2.0);
        thing.hands = if thing.takes_both_hands {
            "Both hands"
        } else if play.stepper.light_off_hand(member, thing.good.id) == Some(true) {
            "Off hand"
        } else {
            "One hand"
        };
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
    let card = stepper.item_card(item.item);
    Thing {
        average: String::new(),
        hands: "",
        does: card.map_or_else(String::new, |card| in_one_line(&card)),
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
            family: stepper.weapon_family(item.item),
        },
        worth: String::new(),
        critical: String::new(),
        icon: stepper.item_icon_resref(item.item),
        about: tidy(item.text.description.as_deref().unwrap_or_default()),
        base: item.base_item,
        takes_both_hands: stepper.uses_both_hands(item.item),
    }
}

/// What a thing does beside what the list has columns for.
fn in_one_line(card: &ItemCard) -> String {
    let has_worth = card.dice.is_some() || card.base_defence.is_some();
    let all = if has_worth {
        effects_beside_figures(card)
    } else {
        effects(card)
    };
    let all: Vec<_> = all.into_iter().map(|effect| effect.text).collect();
    all.join("; ")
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
    /// Everything that the party carries is looked at, and not only what goes into one slot.
    fn is_whole(&self) -> bool {
        self.is_pack && self.sieve.slot.is_none()
    }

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
        // What is chosen is one of those that are listed, unless it was just put on.
        let is_unlisted = self.is_whole()
            && self.row().is_none()
            && self.selected.is_some_and(|id| self.in_pack(id).is_some());
        if self.is_pack && (self.selected.is_none() || is_unlisted) {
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

/// Look at the next part of the pack, or the one before. What is listed for a slot is of one kind only.
pub fn step_tab(tree: &mut Tree, by: isize) {
    change(tree, |shelf| {
        if shelf.is_whole() {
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
        let shift = shift(tree);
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
            |tree| {
                let fit = Fit::of(&Frame::of(tree.ui_size()));
                (is_pack(tree), is_whole(tree), fit)
            },
            |tree, (is_pack, is_whole, fit)| match (is_pack, is_whole) {
                (true, true) if *fit == Fit::Wide => Child::from(whole_pack(tree)),
                (true, _) => pack(tree, *fit).into(),
                _ => gear::gear().into(),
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

/// Whether all of the pack is shown.
pub(super) fn is_whole(tree: &Tree) -> bool {
    tree.resource::<Shelf>().is_some_and(Shelf::is_whole)
}

/// How far the bay is moved: out of the way of a list for one slot, and away for all of the pack.
fn shift(tree: &Tree) -> f32 {
    let frame = Frame::of(tree.ui_size());
    if is_whole(tree) {
        frame.gone()
    } else if is_pack(tree) {
        frame.aside()
    } else {
        0.0
    }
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

/// How high the panel over the list for one slot is.
const SLIM_HEAD: f32 = 4.0;

/// The list and what is chosen in it, beside the bay that has moved out of their way. Where there is little room, the list gets
/// all of the height, and the card stands beside it.
fn pack(tree: &mut Tree, fit: Fit) -> Element<Around> {
    let frame = Frame::of(tree.ui_size());
    let is_whole = is_whole(tree);
    let is_beside = frame.is_tight() || is_whole;
    let [head, rows, foot] = if is_whole && !frame.is_tight() {
        wares::without_the_bay()
    } else {
        let high = if list::is_high(tree) {
            wares::HEAD
        } else {
            SLIM_HEAD
        };
        wares::beside_the_bay(frame.is_tight(), high)
    };
    let card = card::card(is_beside);
    around()
        .put(&head, head.panel("Sheet", kit::u(0.7), list::head(tree)))
        .put(&rows, rows.panel("Sheet", kit::u(0.5), list::rows(fit)))
        .put(&foot, foot.panel("Sheet", kit::u(0.7), card).name("card"))
}

/// All of the pack: the kinds and the party on the left, the list from top to foot, and what is chosen on the right.
fn whole_pack(tree: &mut Tree) -> Element<Around> {
    /// How wide the outer two are, and how high the party is.
    const SIDES: [f32; 2] = [15.0, 23.0];
    const PARTY: f32 = 9.6;
    let between = |left: fn(&Frame) -> f32, right: fn(&Frame) -> f32| {
        move |frame: &Frame, top: f32, foot: f32| Rect {
            min: Vec2::new(left(frame), top),
            max: Vec2::new(right(frame), foot),
        }
    };
    let gap = || kit::u(bay::GAP);
    let on_left = between(
        |frame| frame.left + frame.margin(),
        |frame| frame.left + frame.margin() + kit::u(SIDES[0]),
    );
    let kinds = Spot::straight(move |frame| {
        on_left(frame, frame.top(), frame.foot() - kit::u(PARTY) - gap())
    })
    .broad([true, false, false, false]);
    let party =
        Spot::straight(move |frame| on_left(frame, frame.foot() - kit::u(PARTY), frame.foot()))
            .broad([false, false, false, true]);
    let in_middle = between(
        |frame| frame.left + frame.margin() + kit::u(SIDES[0] + bay::GAP),
        |frame| frame.right - frame.margin() - kit::u(SIDES[1] + bay::GAP),
    );
    let rows = Spot::straight(move |frame| in_middle(frame, frame.top(), frame.foot()));
    let on_right = between(
        |frame| frame.right - frame.margin() - kit::u(SIDES[1]),
        |frame| frame.right - frame.margin(),
    );
    let card = Spot::straight(move |frame| on_right(frame, frame.top(), frame.foot()))
        .broad([false, true, true, false]);
    around()
        .put(
            &kinds,
            kinds.panel("Sheet", kit::u(1.0), list::beside(tree)),
        )
        .put(
            &rows,
            rows.panel("Sheet", kit::u(0.5), list::rows(Fit::Wide)),
        )
        .put(
            &card,
            card.panel("Sheet", kit::u(1.0), card::card(true))
                .name("card"),
        )
        .put(
            &party,
            party.panel("Sheet", kit::u(0.7), people::party_in(4.2)),
        )
}

/// Whoever it is about, with the thing that is looked at on them. They move with the bay.
fn figure_of() -> Element<Around> {
    let who = figure(|tree| {
        let play = tree.resource::<Play>()?;
        let trial = tree.resource::<Shelf>().and_then(Shelf::trial);
        look_of(play, member(tree)?, trial)
    });
    // Beside a list there is no other place that says who it is.
    let name = follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            is_pack(tree).then_some(hud::name_of(play, member(tree)?))
        },
        |_, name: &Option<String>| {
            label(name.as_deref().unwrap_or_default())
                .style("Heading")
                .name("person beside")
                .ellipsis()
                .text_align(Align::Center)
        },
    );
    around()
        .put(&people::standing(), people::closer(who).name("figure"))
        .put(&people::title(), name.untouchable())
        .behavior(Follows {
            wanted: 0.0,
            from: 0.0,
            now: 0.0,
            time: backdrop::SLIDE,
            window: Vec2::ZERO,
        })
}

/// Keeps the figure in the middle of the bay while that moves, in the same time and way.
#[derive(Debug)]
struct Follows {
    wanted: f32,
    from: f32,
    now: f32,
    time: f32,
    window: Vec2,
}

impl Behavior for Follows {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let (wanted, window) = (shift(tree), tree.ui_size());
        let is_there = self.now == wanted && self.window == window;
        self.window = window;
        if is_there {
            return;
        }
        if self.wanted != wanted {
            (self.wanted, self.from, self.time) = (wanted, self.now, 0.0);
        }
        self.time = if super::moves_less(tree) {
            backdrop::SLIDE
        } else {
            (self.time + delta).min(backdrop::SLIDE)
        };
        let share = backdrop::ease(self.time / backdrop::SLIDE);
        self.now = if self.time >= backdrop::SLIDE {
            wanted
        } else {
            self.from + (wanted - self.from) * share
        };
        tree.shift(node, Vec2::new(self.now * window.y, 0.0), Color::WHITE);
        // Nobody is drawn beside the window.
        let is_seen = self.now > Frame::of(window).gone();
        for child in tree.children(node).to_vec() {
            if tree.visible(child) != is_seen {
                tree.set_visible(child, is_seen);
            }
        }
    }
}
