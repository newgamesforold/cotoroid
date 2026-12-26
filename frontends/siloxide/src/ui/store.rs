// SPDX-License-Identifier: GPL-3.0-or-later
//! A store: what it sells, what it pays, and the credits. All prices and refusals are the core's.

use cotoroid_core::stores::commands::trade_refusal_name;
use cotoroid_protocol::ItemId;
use siloxide::prelude::*;

use super::inventory::{Thing, line_of, thing};
use super::{complain, section_title, with_play, workspace};
use crate::play::Play;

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
    credits: u32,
    stock: Vec<Offer>,
    pack: Vec<Offer>,
}

fn counter(play: &Play) -> Option<Counter> {
    let view = &play.stepper.store_shown()?.view;
    let pack = play.stepper.party_pack();
    let offers = view.pack.iter().filter_map(|offer| {
        let (_, item) = pack.iter().find(|(_, item)| item.item == offer.item)?;
        Some(Offer {
            thing: thing(play, item),
            price: offer.price,
            is_endless: false,
            refusal: offer.refusal.map(trade_refusal_name),
        })
    });
    Some(Counter {
        sells: view.sells,
        buys: view.buys,
        credits: view.credits,
        stock: view
            .stock
            .iter()
            .map(|row| Offer {
                thing: thing(play, &row.item),
                price: row.price,
                is_endless: row.infinite,
                refusal: None,
            })
            .collect(),
        pack: offers.collect(),
    })
}

pub fn screen() -> Element<Panel> {
    let credits = follow(
        |tree| {
            tree.resource::<Play>()
                .and_then(counter)
                .map_or(0, |counter| counter.credits)
        },
        |_, credits| {
            label(&format!("{credits} credits"))
                .style("Gold")
                .name("credits")
        },
    );
    let close = button("Close")
        .style("Choice")
        .on_press(|tree, _| with_play(tree, |play| _ = play.stepper.close_store()));
    let content = follow(
        |tree| tree.resource::<Play>().and_then(counter),
        |tree, counter| {
            let Some(counter) = counter else {
                return Child::from(plain());
            };
            let stock = list(tree, "For sale", &counter.stock, "Buy", counter.sells, buy);
            let pack = list(tree, "Your pack", &counter.pack, "Sell", counter.buys, sell);
            row().gap(16.0).expand().child(stock).child(pack).into()
        },
    );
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

fn list(
    tree: &Tree,
    title: &str,
    offers: &[Offer],
    deed: &str,
    is_open: bool,
    act: fn(&mut Tree, ItemId),
) -> Element<Column> {
    let rows: Vec<_> = offers
        .iter()
        .map(|offer| {
            let item = offer.thing.id;
            let price = if offer.is_endless {
                format!("{}  ∞", offer.price)
            } else {
                offer.price.to_string()
            };
            let can = is_open && offer.refusal.is_none();
            let mut deed = button(deed)
                .style("Slot")
                .disabled(!can)
                .on_press(move |tree, _| act(tree, item));
            if let Some(refusal) = offer.refusal {
                deed = deed.tooltip(&sentence(refusal));
            }
            let beside = row()
                .gap(10.0)
                .child(label(&price).style("Gold").align_y(Align::Center))
                .child(deed);
            line_of(tree, &offer.thing, beside)
        })
        .collect();
    let rows = if rows.is_empty() {
        column().child(label("Nothing").style("Faint"))
    } else {
        column().gap(3.0).expand_x().children(rows)
    };
    column()
        .gap(6.0)
        .expand()
        .child(section_title(title))
        .child(scroll_down().name(title).expand().child(rows))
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

fn buy(tree: &mut Tree, item: ItemId) {
    let result = with_play(tree, |play| Some(play.stepper.buy(item, 1).map(|_| ())));
    after(tree, result);
}

fn sell(tree: &mut Tree, item: ItemId) {
    let result = with_play(tree, |play| Some(play.stepper.sell(item, 1).map(|_| ())));
    after(tree, result);
}

fn after<E: std::fmt::Debug>(tree: &mut Tree, result: Option<Result<(), E>>) {
    if let Some(Err(error)) = result {
        complain(tree, format!("{error:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_reads_as_a_sentence() {
        assert_eq!(sentence("not_enough_credits"), "Not enough credits.");
        assert_eq!(sentence(""), ".");
    }
}
