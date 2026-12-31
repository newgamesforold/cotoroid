// SPDX-License-Identifier: GPL-3.0-or-later
//! A store (`store_panel.gd`): what it sells, what it pays for the pack, and the chosen thing. All prices and refusals are
//! the core's.

use cotoroid_core::stores::commands::trade_refusal_name;
use cotoroid_protocol::ItemId;
use siloxide::prelude::*;

use super::goods::grouped;
use super::inventory::{Thing, thing};
use super::item_tip::About;
use super::kit::{Line, u};
use super::theme::WARN;
use super::{complain, icons, section_title, with_play, workspace};
use crate::play::Play;
use crate::ui::kit::Ink;

/// Which of the two lists something is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Offer {
    thing: Thing,
    price: u32,
    /// The store has as many as one wants.
    is_endless: bool,
    refusal: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Counter {
    sells: bool,
    buys: bool,
    stock: Vec<Offer>,
    pack: Vec<Offer>,
    chosen: Option<(Side, ItemId)>,
}

/// What was chosen. A resource of the tree while the store is open.
#[derive(Debug, Default)]
struct Chosen {
    wanted: Option<(Side, ItemId)>,
    /// What the core said last, so that it is told once.
    heard: u64,
}

impl Counter {
    fn read(tree: &Tree) -> Option<Self> {
        let play = tree.resource::<Play>()?;
        let view = &play.stepper.store_shown()?.view;
        let pack = play.stepper.party_pack();
        let pack = view.pack.iter().filter_map(|offer| {
            let (_, item) = pack.iter().find(|(_, item)| item.item == offer.item)?;
            Some(Offer {
                thing: thing(play, item),
                price: offer.price,
                is_endless: false,
                refusal: offer.refusal.map(trade_refusal_name),
            })
        });
        let stock = view.stock.iter().map(|row| Offer {
            thing: thing(play, &row.item),
            price: row.price,
            is_endless: row.infinite,
            refusal: None,
        });
        let mut counter = Self {
            sells: view.sells,
            buys: view.buys,
            stock: stock.collect(),
            pack: pack.collect(),
            chosen: None,
        };
        let wanted = tree.resource::<Chosen>().and_then(|chosen| chosen.wanted);
        counter.chosen = counter.keep(wanted);
        Some(counter)
    }

    fn list(&self, side: Side) -> &[Offer] {
        match side {
            Side::Buy => &self.stock,
            Side::Sell => &self.pack,
        }
    }

    fn find(&self, (side, id): (Side, ItemId)) -> Option<&Offer> {
        self.list(side)
            .iter()
            .find(|offer| offer.thing.good.id == id)
    }

    /// What is chosen as long as it is there, then the first of its list, then that of the other.
    fn keep(&self, wanted: Option<(Side, ItemId)>) -> Option<(Side, ItemId)> {
        if let Some(found) = wanted.filter(|wanted| self.find(*wanted).is_some()) {
            return Some(found);
        }
        let sides = match wanted {
            Some((Side::Sell, _)) => [Side::Sell, Side::Buy],
            _ => [Side::Buy, Side::Sell],
        };
        let first = |side: Side| Some((side, self.list(side).first()?.thing.good.id));
        sides.into_iter().find_map(first)
    }
}

/// Say what the core has refused.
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
    let Some(chosen) = tree.resource_mut::<Chosen>() else {
        return;
    };
    if std::mem::replace(&mut chosen.heard, serial) != serial {
        complain(tree, told(&message));
    }
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let heard = tree
        .resource::<Play>()
        .map_or(0, |play| play.stepper.store_message_serial());
    tree.insert_resource(Chosen {
        wanted: None,
        heard,
    });
    let credits = follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            Some(play.stepper.store_shown()?.view.credits)
        },
        |_, credits| {
            row()
                .gap(u(0.5))
                .child(
                    label("Credits")
                        .uppercase()
                        .style("Subheading")
                        .align_y(Align::Center),
                )
                .child(
                    label(&grouped(credits.unwrap_or_default()))
                        .style("Name")
                        .name("credits"),
                )
        },
    );
    let close = button("Close")
        .style("Choice")
        .on_press(|tree, _| with_play(tree, |play| _ = play.stepper.close_store()));
    let content = follow(Counter::read, |tree, counter| {
        let Some(counter) = counter else {
            return Child::from(plain());
        };
        row()
            .gap(u(1.0))
            .expand()
            .child(list(tree, counter, Side::Buy).stretch(0.9))
            .child(list(tree, counter, Side::Sell).stretch(0.9))
            .child(
                panel()
                    .style("Card")
                    .name("card")
                    .expand()
                    .stretch(1.1)
                    .child(card(tree, counter)),
            )
            .into()
    });
    workspace(
        "Store",
        row()
            .gap(12.0)
            .expand_x()
            .child(spacer())
            .child(credits)
            .child(close),
        content.expand(),
    )
    .name("store")
}

/// Go to the list of what the store sells, or to that of the pack, whichever one is not in (`swap_list`).
pub fn other_list(tree: &mut Tree) {
    let root = tree.root();
    let Some(store) = tree.find_anywhere(root, "store") else {
        return;
    };
    let [buys, sells] = ["For sale", "Your pack"].map(|name| tree.find_anywhere(store, name));
    let focused = tree.focused();
    let is_in_stock = focused.is_some_and(|node| tree.ancestors(node).any(|one| Some(one) == buys));
    let other = if is_in_stock { sells } else { buys };
    if let Some(first) = other.and_then(|list| first_line(tree, list)) {
        tree.grab_focus(first);
    }
}

fn first_line(tree: &Tree, node: NodeId) -> Option<NodeId> {
    if tree.get::<ButtonBox>(node).is_some() {
        return Some(node);
    }
    let mut parts = tree.children(node).iter();
    parts.find_map(|part| first_line(tree, *part))
}

fn choose(tree: &mut Tree, chosen: (Side, ItemId)) {
    if let Some(own) = tree.resource_mut::<Chosen>() {
        own.wanted = Some(chosen);
    }
}

fn list(tree: &Tree, counter: &Counter, side: Side) -> Element<Column> {
    let (title, below, empty) = match side {
        Side::Buy if counter.sells => ("For sale", "Price of one unit", "Nothing for sale"),
        Side::Buy => ("For sale", "Price of one unit", "This store sells nothing"),
        Side::Sell if counter.buys => (
            "Your pack",
            "What the store pays for one unit",
            "Your pack is empty",
        ),
        Side::Sell => (
            "Your pack",
            "What the store pays for one unit",
            "This store buys nothing",
        ),
    };
    let offers = counter.list(side);
    let is_open = match side {
        Side::Buy => counter.sells,
        Side::Sell => counter.buys,
    };
    let mut rows = column().gap(u(0.2)).expand_x();
    if offers.is_empty() || !is_open {
        rows = rows.child(label(empty).style("Faint"));
    }
    for offer in offers {
        let chosen = (side, offer.thing.good.id);
        let line = Line {
            name: offer.thing.good.text(),
            icon: offer.thing.icon.clone(),
            side: format!("{} cr", offer.price),
            is_on: counter.chosen == Some(chosen),
            is_disabled: false,
        };
        let told = offer.thing.clone();
        let faint = Color::WHITE.with_alpha(if offer.refusal.is_some() { 140 } else { 255 });
        rows = rows.child(
            line.element(tree, u(2.6))
                .name(&offer.thing.good.name)
                .tint(faint)
                .expand_x()
                .on::<FocusEntered>(move |tree, _, _| choose(tree, chosen))
                .on_press(move |tree, _| choose(tree, chosen))
                .tooltip_with(move |tree, tip| {
                    if let Some(play) = tree.resource::<Play>() {
                        let about = About::beside_worn(play, play.stepper.leader_id(), &told);
                        about.element().add(tree, tip);
                    }
                }),
        );
    }
    column()
        .gap(u(0.25))
        .expand()
        .child(section_title(title))
        .child(label(below).style("Faint"))
        .child(
            panel()
                .style("Well")
                .expand()
                .child(scroll_down().name(title).expand().child(rows)),
        )
}

/// A number with what it is below.
fn number(value: &str, name: &str, style: &str) -> Element<Column> {
    column()
        .child(label(value).style(style))
        .child(label(name).uppercase().style("Caption"))
}

fn card(tree: &Tree, counter: &Counter) -> Child {
    let found = counter.chosen.and_then(|chosen| {
        let offer = counter.find(chosen)?;
        Some((chosen.0, offer, tree.resource::<Play>()?))
    });
    let Some((side, offer, play)) = found else {
        return label("Select an item to see it here").style("Faint").into();
    };
    let good = &offer.thing.good;
    let about = About::beside_worn(play, play.stepper.leader_id(), &offer.thing);
    let wrapped = |text: &str| label(text).wrap(Wrap::WordSmart).expand_x();
    let mut head = row().gap(u(0.8));
    if let Some(icon) = icons::icon(tree, offer.thing.icon.as_deref(), u(4.5)) {
        head = head.child(icon);
    }
    let head = head.child(wrapped(&good.name).style("Name").align_y(Align::Center));
    let what = if about.text.is_empty() {
        "No description."
    } else {
        &about.text
    };
    let words = column()
        .gap(u(0.6))
        .expand_x()
        .child(about.numbers())
        .child(wrapped(what));

    let sells = side == Side::Sell;
    let price = if sells { "Store pays" } else { "Price" };
    let mut numbers = row().gap(u(2.0)).child(number(
        &format!("{} cr", grouped(offer.price)),
        price,
        "Name",
    ));
    let place = if sells { "In your pack" } else { "In stock" };
    if offer.is_endless {
        numbers = numbers.child(number("Unlimited", place, "Strong"));
    } else if good.count > 1 {
        numbers = numbers.child(number(&format!("x{}", good.count), place, "Strong"));
    }
    let note = match (side, offer.refusal) {
        (Side::Buy, _) if !counter.sells => "This store sells nothing.".to_owned(),
        (Side::Sell, _) if !counter.buys => "This store buys nothing.".to_owned(),
        (Side::Sell, Some(why)) => format!(
            "The store will not buy this: {}.",
            why.replace('_', " ").replace(':', ", ")
        ),
        _ => String::new(),
    };
    let (id, count, can) = (good.id, good.count, note.is_empty());
    let deed = button(if sells { "Sell" } else { "Buy" })
        .style("Primary")
        .name("deed")
        .min_size(u(8.0), u(2.4))
        .disabled(!can)
        .on_press(move |tree, _| trade(tree, side, id, 1));
    let mut deeds = row().gap(u(0.5)).child(deed);
    if sells && count > 1 {
        deeds = deeds.child(
            button("Sell all")
                .style("Choice")
                .min_size(u(6.0), u(2.4))
                .disabled(!can)
                .on_press(move |tree, _| trade(tree, side, id, count)),
        );
    }
    let mut all = column()
        .gap(u(0.8))
        .expand()
        .child(head)
        .child(section_title(&good.kind()))
        .child(scroll_down().expand().child(words))
        .child(numbers);
    if !note.is_empty() {
        all = all.child(wrapped(&note).style("Faint").ink(WARN));
    }
    all.child(deeds).into()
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
