// SPDX-License-Identifier: GPL-3.0-or-later
//! A store (`store_panel.gd`): what it sells and what it pays for the pack, one side at a time as a list like that of the
//! pack, and the chosen thing on whoever leads. All prices and refusals are the core's.

use cotoroid_core::items::slots;
use cotoroid_core::stores::commands::trade_refusal_name;
use cotoroid_protocol::{EntityId, ItemId};
use siloxide::prelude::*;

use super::backdrop::{self, Bay};
use super::bay::{self, Around, Frame, Put, Spot, around};
use super::figure::{Trial, figure, look_of};
use super::goods::{Class, Good, Order, Sieve, TABS, destination, grouped};
use super::inventory::{Thing, credits, thing, weigh};
use super::item_tip::About;
use super::kit::{Ink, u};
use super::theme::COLORS;
use super::wares::{self, Fit, Told, cell, comparison, main_button, told as told_words};
use super::{complain, icons, page, with_play};
use crate::play::Play;

/// How wide the column of the price is.
const PRICE: f32 = 5.6;

/// Which of the two lists something is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Buy,
    Sell,
}

impl Side {
    /// What its list is called.
    const fn title(self) -> &'static str {
        match self {
            Self::Buy => "For sale",
            Self::Sell => "Your pack",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Offer {
    thing: Thing,
    price: u32,
    /// The store has as many as one wants.
    is_endless: bool,
    refusal: Option<&'static str>,
}

/// What the page shows and what was chosen on it. A resource of the tree while the store is open.
#[derive(Debug, Default)]
struct Stall {
    /// What all that was read was read for.
    made_for: Option<[u64; 5]>,
    member: Option<EntityId>,
    sells: bool,
    buys: bool,
    credits: u32,
    stock: Vec<Offer>,
    pack: Vec<Offer>,
    side: Side,
    sieve: Sieve,
    selected: Option<ItemId>,
    /// The offers of the side that are listed, by their place in it.
    listed: Vec<usize>,
    /// What the core said last, so that it is told once.
    heard: u64,
    /// The first row is to take the focus, and how often that was asked.
    wants_focus: bool,
    turned: u32,
}

impl Stall {
    fn offers(&self, side: Side) -> &[Offer] {
        match side {
            Side::Buy => &self.stock,
            Side::Sell => &self.pack,
        }
    }

    fn chosen(&self) -> Option<&Offer> {
        let id = self.selected?;
        let mut offers = self.offers(self.side).iter();
        offers.find(|offer| offer.thing.good.id == id)
    }

    /// Read again what there is, if the core changed something.
    fn read(&mut self, play: &Play) {
        let stepper = &play.stepper;
        let Some(view) = stepper.store_shown().map(|store| &store.view) else {
            return;
        };
        let made_for = Some([
            play.game,
            stepper.item_serial(),
            stepper.store_message_serial(),
            u64::from(view.credits),
            (view.stock.len() as u64) << 32 | view.pack.len() as u64,
        ]);
        if self.made_for == made_for {
            return;
        }
        self.made_for = made_for;
        (self.sells, self.buys, self.credits) = (view.sells, view.buys, view.credits);
        self.member = stepper.leader_id();
        let worn = self.member.map(|member| stepper.equipment(member));
        let worn = worn.unwrap_or_default();
        let weighed = |mut thing: Thing| {
            let slot = match thing.good.class() {
                Class::Weapon => slots::RIGHT_WEAPON,
                Class::Armour => slots::BODY,
                _ => return thing,
            };
            let Some(member) = self.member else {
                return thing;
            };
            weigh(play, member, &mut thing, slot);
            let now = worn.iter().find(|one| one.slot == slot).map(|one| {
                let mut now = self::thing(play, &one.item);
                weigh(play, member, &mut now, slot);
                now.good.worth
            });
            // Whoever wears no armour has a defence of 0 by it. Without a weapon there is nothing to compare with.
            let now = now.unwrap_or((slot == slots::BODY).then_some(0));
            thing.good.gain = thing.good.worth.zip(now).map(|(own, now)| own - now);
            thing
        };
        let stock = view.stock.iter().map(|row| Offer {
            thing: weighed(thing(play, &row.item)),
            price: row.price,
            is_endless: row.infinite,
            refusal: None,
        });
        self.stock = stock.collect();
        let pack = stepper.party_pack();
        let pack = view.pack.iter().filter_map(|offer| {
            let (_, item) = pack.iter().find(|(_, item)| item.item == offer.item)?;
            Some(Offer {
                thing: weighed(thing(play, item)),
                price: offer.price,
                is_endless: false,
                refusal: offer.refusal.map(trade_refusal_name),
            })
        });
        self.pack = pack.collect();
        self.sift();
    }

    /// Work out what is listed and what is chosen.
    fn sift(&mut self) {
        let offers = self.offers(self.side);
        let goods: Vec<Good> = offers
            .iter()
            .map(|offer| offer.thing.good.clone())
            .collect();
        let kept = self.sieve.sift(&goods);
        let place = |good: &Good| goods.iter().position(|one| one.id == good.id);
        let mut listed: Vec<usize> = kept.iter().filter_map(place).collect();
        if self.sieve.order == Order::Price {
            listed.sort_by_key(|place| std::cmp::Reverse(offers[*place].price));
            if self.sieve.is_reversed {
                listed.reverse();
            }
        }
        // What is chosen stays as long as it is there, then the first is chosen.
        let is_there = |id: ItemId| listed.iter().any(|place| goods[*place].id == id);
        let first = listed.first().map(|place| goods[*place].id);
        self.selected = self.selected.filter(|id| is_there(*id)).or(first);
        self.listed = listed;
    }

    /// Look at the other list.
    fn turn_to(&mut self, side: Side) {
        if self.side != side {
            self.side = side;
            self.selected = None;
            self.sieve.words.clear();
            self.sieve.turn_to(Default::default());
        }
        self.sift();
    }

    /// What the chosen thing would look like on whoever leads.
    fn trial(&self, play: &Play) -> Option<Trial> {
        let thing = &self.chosen()?.thing;
        let options = play.stepper.item_options(self.member?, thing.good.id)?;
        let legal: Vec<u8> = options
            .equipment
            .iter()
            .filter(|fit| fit.legal)
            .map(|fit| fit.slot)
            .collect();
        Some(Trial {
            item: thing.good.id,
            slot: destination(&legal, None, None)?,
            takes_both_hands: thing.takes_both_hands,
        })
    }
}

fn change(tree: &mut Tree, by: impl FnOnce(&mut Stall)) {
    if let Some(stall) = tree.resource_mut::<Stall>() {
        by(stall);
        stall.sift();
    }
}

/// Keep up with the core, and say what it has refused.
pub fn finish(tree: &mut Tree) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    if play.stepper.store_shown().is_none() {
        return;
    }
    let (serial, message) = (
        play.stepper.store_message_serial(),
        play.stepper.store_message().to_owned(),
    );
    let said = tree.with_resource::<Stall, _>(|stall, tree| {
        let play = tree.resource::<Play>()?;
        stall.read(play);
        (std::mem::replace(&mut stall.heard, serial) != serial).then_some(())
    });
    if said.flatten().is_some() {
        complain(tree, told(&message));
    }
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let mut stall = Stall::default();
    if let Some(play) = tree.resource::<Play>() {
        stall.heard = play.stepper.store_message_serial();
        stall.read(play);
    }
    // Where there is nothing to buy, one has come to sell.
    if (stall.stock.is_empty() || !stall.sells) && stall.buys && !stall.pack.is_empty() {
        stall.turn_to(Side::Sell);
    }
    tree.insert_resource(stall);
    let behind = backdrop::with_bay(|tree| Bay {
        shift: Frame::of(tree.ui_size()).aside(),
        vitality: None,
        force: None,
    });
    let body = around().put(
        &whole(),
        follow(
            |tree| Frame::of(tree.ui_size()).is_tight(),
            |_, is_tight| body(*is_tight),
        ),
    );
    let close = button("Close")
        .style("Choice")
        .on_press(|tree, _| with_play(tree, |play| _ = play.stepper.close_store()));
    let beside = row()
        .gap(u(1.2))
        .expand_x()
        .child(spacer())
        .child(credits())
        .child(close);
    page::page("Store", beside, behind, body).name("store")
}

fn whole() -> Spot {
    Spot::straight(|frame| Rect {
        min: Vec2::ZERO,
        max: frame.window,
    })
}

/// Whoever leads in the bay, with the chosen thing on them, and beside them the list and the card.
fn body(is_tight: bool) -> Element<Around> {
    let [head_spot, rows_spot, foot_spot] = wares::beside_the_bay(is_tight, wares::HEAD);
    let mut all = around();
    if !is_tight {
        all = all.put(&dressed(), who());
    }
    all.put(&head_spot, head_spot.panel("Sheet", u(0.7), head()))
        .put(&rows_spot, rows_spot.panel("Sheet", u(0.5), rows()))
        .put(
            &foot_spot,
            foot_spot
                .panel("Sheet", u(0.7), card(is_tight))
                .name("card"),
        )
}

/// Where the figure stands: in the middle of the bay that has moved aside.
fn dressed() -> Spot {
    Spot::straight(|frame| {
        let (middle, moved) = (frame.middle(), frame.aside() * frame.height());
        let frame = frame.moved(frame.aside());
        Rect {
            min: Vec2::new(
                frame.left_at(bay::EDGE, 0.0, middle.y) + moved + u(1.0),
                frame.top() + u(1.0),
            ),
            max: Vec2::new(
                frame.right_at(bay::EDGE, 0.0, middle.y) + moved - u(1.0),
                frame.foot() + u(0.6),
            ),
        }
    })
}

fn who() -> Element<Column> {
    let name = follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let member = tree.resource::<Stall>()?.member?;
            Some(super::hud::name_of(play, member))
        },
        |_, name| {
            label(name.as_deref().unwrap_or_default())
                .style("Subheading")
                .text_align(Align::Center)
        },
    );
    let looked = figure(|tree| {
        let play = tree.resource::<Play>()?;
        let stall = tree.resource::<Stall>()?;
        look_of(play, stall.member?, stall.trial(play))
    });
    column()
        .gap(u(0.3))
        .child(name)
        .child(looked.name("figure").expand())
}

/// The two sides, the search and the kinds of things.
fn head() -> Element<Column> {
    let sides = follow(
        |tree| {
            let stall = tree.resource::<Stall>()?;
            Some((stall.side, stall.stock.len(), stall.pack.len()))
        },
        |_, shown| {
            let (side, stock, pack) = shown.unwrap_or_default();
            let sides = [(Side::Buy, stock), (Side::Sell, pack)];
            row().gap(u(0.4)).children(sides.map(|(own, count)| {
                button(&format!("{}  {count}", own.title()))
                    .style("Choice")
                    .toggle()
                    .on_if(own == side)
                    .name(&format!("show {}", own.title()))
                    .on_press(move |tree, _| change(tree, |stall| stall.turn_to(own)))
            }))
        },
    );
    let search = line_edit()
        .placeholder("Search by name")
        .clear_button()
        .name("search")
        .min_width(u(14.0))
        .align_y(Align::Center)
        .on_change(|tree, _, words| {
            let words = words.to_owned();
            change(tree, |stall| stall.sieve.words = words);
        });
    let first = row().gap(u(0.9)).child(sides).child(spacer()).child(search);
    column()
        .align_y(Align::Center)
        .gap(u(0.6))
        .child(first)
        .child(kinds().expand_x())
}

fn kinds() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let stall = tree.resource::<Stall>()?;
        let offers = stall.offers(stall.side);
        let counts = TABS.map(|(tab, _)| {
            let sieve = Sieve {
                tab,
                ..Sieve::default()
            };
            let goods = offers.iter().map(|offer| &offer.thing.good);
            goods.filter(|good| sieve.keeps(good)).count()
        });
        let goods = offers.iter().map(|offer| &offer.thing.good);
        let families = wares::families_of(&stall.sieve, goods);
        Some((stall.sieve.tab, counts, families))
    };
    follow(watch, |_, shown| {
        let (chosen, counts, families) = shown.clone().unwrap_or_default();
        let pick = |tree: &mut Tree, tab| change(tree, |stall| stall.sieve.turn_to(tab));
        if families.0.is_empty() {
            return Child::from(wares::kinds(counts, chosen, pick));
        }
        // There is one line for it. The families take the place of the other kinds, to which All leads back.
        let back = move |tree: &mut Tree| pick(tree, super::goods::Tab::All);
        let pick = |tree: &mut Tree, family| change(tree, |stall| stall.sieve.family = family);
        wares::families_in_kinds(counts[0], &families, back, pick).into()
    })
}

/// Which columns there are for a kind of things, before that of the price. Where there is little room, the card alone compares.
fn columns(tab: super::goods::Tab, fit: Fit) -> Vec<Told> {
    let mut all = wares::columns(tab, fit);
    all.retain(|column| match column {
        // The price has their room.
        Told::Critical | Told::Hands => false,
        Told::Gain => fit != Fit::Tight,
        _ => true,
    });
    if all.contains(&Told::Kind) && all.contains(&Told::Does) {
        all.retain(|column| *column != Told::Kind);
    }
    all
}

/// The names of the columns, and the rows under them.
fn rows() -> Element<Column> {
    let titles = follow(
        |tree| {
            let stall = tree.resource::<Stall>()?;
            let sieve = &stall.sieve;
            let shown = (stall.side, sieve.tab, sieve.order, sieve.is_reversed);
            let has_bar = wares::has_bar(tree, stall.side.title());
            Some((shown, Fit::of(&Frame::of(tree.ui_size())), has_bar))
        },
        |_, shown| {
            let ((side, tab, order, is_reversed), fit, has_bar) = shown.unwrap_or_default();
            let title = move |own: Order, name: &str| {
                wares::column_title(name, own == order, is_reversed, move |tree| {
                    change(tree, |stall| {
                        let sieve = &mut stall.sieve;
                        sieve.is_reversed = sieve.order == own && !sieve.is_reversed;
                        sieve.order = own;
                    });
                })
            };
            let price = match side {
                Side::Buy => "Price",
                Side::Sell => "Pays",
            };
            let mut titles = wares::column_titles(&columns(tab, fit), title);
            titles.push((title(Order::Price, price).into(), PRICE));
            wares::titles(fit, has_bar, title(Order::Name, "Item"), titles)
        },
    );
    // A list of its own for each side, which begins at its top and has its name.
    let list = follow(
        |tree| {
            let stall = tree.resource::<Stall>()?;
            let fit = Fit::of(&Frame::of(tree.ui_size()));
            Some((stall.side, stall.turned, fit))
        },
        |_, shown| {
            let (side, _, fit) = shown.unwrap_or_default();
            scroll_down().name(side.title()).expand().child(lines(fit))
        },
    );
    column()
        .gap(u(0.3))
        .child(titles)
        .child(nothing())
        .child(list.expand())
}

/// Why the list is empty.
fn nothing() -> Element<Follow> {
    let watch = |tree: &Tree| {
        let stall = tree.resource::<Stall>()?;
        let is_open = match stall.side {
            Side::Buy => stall.sells,
            Side::Sell => stall.buys,
        };
        let has_none = stall.offers(stall.side).is_empty();
        Some(match (stall.side, is_open) {
            (Side::Buy, false) => "This store sells nothing.",
            (Side::Sell, false) => "This store buys nothing.",
            (Side::Buy, _) if has_none => "Nothing for sale.",
            (Side::Sell, _) if has_none => "Your pack is empty.",
            _ if stall.listed.is_empty() => "Nothing matches. Clear the search or choose All.",
            _ => "",
        })
    };
    follow(watch, |_, shown| match shown {
        Some(words) if !words.is_empty() => Child::from(
            label(words)
                .style("Second")
                .wrap(Wrap::WordSmart)
                .expand_x(),
        ),
        _ => plain().untouchable().into(),
    })
}

/// A line as it is shown.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    offer: Offer,
    side: Side,
    tab: super::goods::Tab,
    is_selected: bool,
    is_first: bool,
    fit: Fit,
}

fn lines(fit: Fit) -> Element<LongList> {
    let count = |tree: &Tree| {
        tree.resource::<Stall>()
            .map_or(0, |stall| stall.listed.len())
    };
    let watch = |tree: &Tree, at: usize| {
        let stall = tree.resource::<Stall>()?;
        let place = *stall.listed.get(at)?;
        let offer = stall.offers(stall.side).get(place)?.clone();
        Some(Shown {
            is_selected: stall.selected == Some(offer.thing.good.id),
            is_first: at == 0 && stall.wants_focus,
            fit: Fit::of(&Frame::of(tree.ui_size())),
            side: stall.side,
            tab: stall.sieve.tab,
            offer,
        })
    };
    long_list(u(fit.high()), count, watch, |tree, _, shown| match shown {
        Some(shown) => Child::from(line(tree, shown)),
        None => plain().into(),
    })
    .gap(0.0, u(wares::BETWEEN))
    .expand_x()
}

fn line(tree: &Tree, shown: &Shown) -> Element<ButtonBox> {
    let offer = &shown.offer;
    let good = &offer.thing.good;
    let chosen = good.id;
    let columns = columns(shown.tab, shown.fit);
    let mut cells: Vec<_> = columns.iter().map(|one| one.cell(&offer.thing)).collect();
    cells.push(cell(&grouped(offer.price), "Strong", PRICE));
    let told = offer.thing.clone();
    let faint = Color::WHITE.with_alpha(if offer.refusal.is_some() { 140 } else { 255 });
    let icon = offer.thing.icon.as_deref();
    let is_first = shown.is_first;
    let below = wares::below_name(&offer.thing, shown.tab, shown.fit);
    wares::row_of(
        tree,
        shown.fit,
        icon,
        &good.text(),
        &below,
        cells,
        shown.is_selected,
    )
    .name(&good.name)
    .tint(faint)
    .on::<FocusEntered>(move |tree, _, _| choose(tree, chosen))
    .on_press(move |tree, _| {
        choose(tree, chosen);
        wares::to_deeds(tree);
    })
    .tooltip_with(move |tree, tip| {
        if let Some(play) = tree.resource::<Play>() {
            let about = About::beside_worn(play, play.stepper.leader_id(), &told);
            about.element().add(tree, tip);
        }
    })
    .then(move |tree, node| {
        if is_first {
            tree.defer(move |tree| {
                tree.grab_focus(node);
                if let Some(stall) = tree.resource_mut::<Stall>() {
                    stall.wants_focus = false;
                }
            });
        }
    })
}

fn choose(tree: &mut Tree, id: ItemId) {
    let stall = tree.resource::<Stall>();
    if stall.is_some_and(|stall| stall.selected != Some(id)) {
        change(tree, |stall| stall.selected = Some(id));
    }
}

/// Go to the list of what the store sells, or to that of the pack, whichever one is not in (`swap_list`).
pub fn other_list(tree: &mut Tree) {
    let root = tree.root();
    let Some(store) = tree.find_anywhere(root, "store") else {
        return;
    };
    let stock = tree.find_anywhere(store, Side::Buy.title());
    let is_in_stock = tree
        .focused()
        .is_some_and(|node| tree.ancestors(node).any(|one| Some(one) == stock));
    let other = if is_in_stock { Side::Sell } else { Side::Buy };
    change(tree, |stall| {
        stall.turn_to(other);
        stall.wants_focus = true;
        stall.turned += 1;
    });
}

/// All that the card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Picked {
    side: Side,
    offer: Offer,
    about: About,
    credits: u32,
    /// Why it cannot be done.
    note: String,
}

fn picked(tree: &Tree) -> Option<Picked> {
    let (stall, play) = (tree.resource::<Stall>()?, tree.resource::<Play>()?);
    let offer = stall.chosen()?.clone();
    let note = match (stall.side, offer.refusal) {
        (Side::Buy, _) if !stall.sells => "This store sells nothing.".to_owned(),
        (Side::Sell, _) if !stall.buys => "This store buys nothing.".to_owned(),
        (Side::Sell, Some(why)) => format!(
            "The store will not buy this: {}.",
            why.replace('_', " ").replace(':', ", ")
        ),
        _ => String::new(),
    };
    Some(Picked {
        side: stall.side,
        about: About::beside_worn(play, stall.member, &offer.thing),
        credits: stall.credits,
        offer,
        note,
    })
}

/// The card, with everything side by side, or below each other if it is `narrow`.
fn card(narrow: bool) -> Element<Follow> {
    follow(picked, move |tree, picked| {
        let Some(picked) = picked else {
            return Child::from(
                label("Choose something in the list to see it here.")
                    .style("Second")
                    .align_y(Align::Center)
                    .text_align(Align::Center),
            );
        };
        let words = scroll_down().expand().child(words(picked));
        if narrow {
            let mut all = column().gap(u(0.6)).child(words);
            if !picked.about.facts.is_empty() {
                all = all.child(comparison(&picked.about));
            }
            return all
                .child(wares::deeds_of(deeds(picked)).align_y(Align::End))
                .into();
        }
        let mut all = row().gap(u(1.0));
        // A narrow window has no room for the picture, which the list and the figure show already.
        let frame = Frame::of(tree.ui_size());
        let is_narrow = frame.right - frame.left < u(100.0);
        let icon = picked.offer.thing.icon.as_deref().filter(|_| !is_narrow);
        if let Some(icon) = icons::icon(tree, icon, u(4.6)) {
            all = all.child(icon.align_y(Align::Center));
        }
        all = all.child(words);
        if !picked.about.facts.is_empty() {
            all = all.child(comparison(&picked.about).align_y(Align::Center));
        }
        all.child(wares::deeds_of(deeds(picked))).into()
    })
}

/// What it is, what it costs and what is left after.
fn words(picked: &Picked) -> Element<Column> {
    let offer = &picked.offer;
    let good = &offer.thing.good;
    let price = grouped(offer.price);
    let (cost, has) = match picked.side {
        Side::Buy => {
            let stock = if offer.is_endless {
                ", as many as you want".to_owned()
            } else {
                format!(", {} in stock", good.count)
            };
            let cost = format!("{}: {price} credits{stock}.", good.kind());
            let has = match picked.credits.checked_sub(offer.price) {
                Some(left) => format!("You would have {} credits left.", grouped(left)),
                None => format!("You have {} credits: not enough.", grouped(picked.credits)),
            };
            (cost, has)
        }
        Side::Sell => {
            let cost = format!("{}: the store pays {price} credits.", good.kind());
            (cost, format!("{} in your pack.", good.count))
        }
    };
    let can_pay = picked.side == Side::Sell || picked.credits >= offer.price;
    let mut words = told_words(&picked.about, &cost);
    words = words.child(wares::text(&has).style("Faint").ink(if can_pay {
        COLORS.text_2
    } else {
        COLORS.worse
    }));
    if !picked.note.is_empty() {
        words = words.child(wares::text(&picked.note).ink(COLORS.worse));
    }
    words
}

fn deeds(picked: &Picked) -> Element<Column> {
    let (side, id, count) = (
        picked.side,
        picked.offer.thing.good.id,
        picked.offer.thing.good.count,
    );
    let (name, below) = match side {
        Side::Buy => (
            "Buy",
            format!("for {} credits", grouped(picked.offer.price)),
        ),
        Side::Sell => ("Sell", format!("one for {}", grouped(picked.offer.price))),
    };
    let can = picked.note.is_empty();
    let deed = main_button(name, &below)
        .disabled(!can)
        .tooltip(&picked.note)
        .on_press(move |tree, _| trade(tree, side, id, 1));
    let mut all = column()
        .gap(u(0.4))
        .min_width(u(11.5))
        .align_y(Align::Center)
        .child(deed);
    if side == Side::Sell && count > 1 {
        all = all.child(
            button("Sell all")
                .style("Choice")
                .disabled(!can)
                .tooltip(&picked.note)
                .on_press(move |tree, _| trade(tree, side, id, count)),
        );
    }
    all
}
/// `not_enough_credits` as "Not enough credits."
#[must_use]
pub fn sentence(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    let first = letters
        .next()
        .map(|letter| letter.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

/// The core says no, or does it. What it says is told by [`finish`].
fn trade(tree: &mut Tree, side: Side, item: ItemId, count: u32) {
    let result = with_play(tree, |play| {
        Some(match side {
            Side::Buy => play.stepper.buy(item, count),
            Side::Sell => play.stepper.sell(item, count),
        })
    });
    if let Some(Err(error)) = result {
        complain(tree, format!("{error:?}"));
    }
}

/// The words for what the core said about a trade: nothing if it went through.
fn told(message: &str) -> String {
    let Some((_, reason)) = message.split_once("refused: ") else {
        return String::new();
    };
    let reason = reason.strip_prefix("cannot_trade:").unwrap_or(reason);
    match reason {
        "not_enough_credits" => "Not enough credits.",
        "not_enough_stock" => "The store has no more of that.",
        "store_does_not_sell" => "This store sells nothing.",
        "store_does_not_buy" => "This store buys nothing.",
        "plot_item" => "The store will not buy that.",
        "not_possessed" | "not_in_pack" | "no_such_item" => "That item is no longer in the pack.",
        _ => {
            let reason = reason.replace('_', " ").replace(':', ", ");
            return format!("The store refused ({reason}).");
        }
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::{sentence, told};

    #[test]
    fn a_refusal_reads_as_a_sentence() {
        assert_eq!(sentence("not_enough_credits"), "Not enough credits.");
        assert_eq!(sentence(""), ".");
    }

    #[test]
    fn only_a_refusal_is_told() {
        assert_eq!(told("bought SYN_BLASTER"), "");
        assert_eq!(
            told("buy refused: cannot_trade:not_enough_credits"),
            "Not enough credits."
        );
        assert_eq!(
            told("sell refused: too_far:3"),
            "The store refused (too far, 3)."
        );
    }
}
