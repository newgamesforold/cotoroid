// SPDX-License-Identifier: GPL-3.0-or-later
//! Making things and taking them apart, in KotOR II: the list at the right, and what is looked at in the bay.

use cotoroid_protocol::{CraftRecipeView, CraftScreenView};
use siloxide::prelude::*;

use super::{Deed, Shop, Tab, bench, name_of, parts, pieces, shop, wish};
use crate::play::Play;
use crate::ui::bay::{self, Around, Put, Side, Spot, around};
use crate::ui::figures::Figures;
use crate::ui::inventory::{Thing, thing};
use crate::ui::item_tip::About;
use crate::ui::kit::{Ink, u};
use crate::ui::theme::COLORS;
use crate::ui::{container, icons, wares};

/// What is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Recipe(u16),
    Item(cotoroid_protocol::ItemId),
}

pub(super) fn panes(tab: Tab, is_tight: bool) -> Element<Around> {
    let list_spot = Spot::beside(Side::Right, |frame| Rect {
        min: Vec2::new(0.0, frame.top()),
        max: Vec2::new(frame.right - frame.margin(), frame.foot()),
    })
    .radius(bay::CLOSE)
    .aside()
    .broad([is_tight, true, true, is_tight]);
    // What is looked at is not part of the list, which keeps its place while one looks.
    let list = follow(
        |tree| {
            let mut shop = shop(tree)?;
            shop.bench.look = None;
            Some(shop)
        },
        move |tree, shop| list(tree, tab, shop.as_ref()),
    );
    let mut all = around();
    if !is_tight {
        all = all.put(&shown_in_the_bay(), looked(tab));
    }
    all.put(&list_spot, list_spot.panel("Sheet", u(0.9), list.expand()))
}

/// Where what is looked at stands: in the middle of the bay that has moved aside, and no further out than the page goes.
fn shown_in_the_bay() -> Spot {
    Spot::straight(|frame| {
        let middle = frame.middle();
        let moved = frame.aside() * frame.height();
        let centre = middle.x + moved;
        let frame = frame.moved(frame.aside());
        let half = frame.right_at(bay::EDGE, 0.0, middle.y) - middle.x - u(3.0);
        let half = half.min(centre - frame.left - frame.margin());
        Rect {
            min: Vec2::new(centre - half, frame.top() + u(1.0)),
            max: Vec2::new(centre + half, frame.foot() - u(1.0)),
        }
    })
}

/// The thing that would be made or taken apart, with what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Looked {
    name: String,
    text: String,
    thing: Option<Thing>,
}

fn looked_at(tree: &Tree, tab: Tab) -> Option<Looked> {
    let shop = shop(tree)?;
    let craft = shop.craft.as_ref()?;
    let play = tree.resource::<Play>()?;
    if tab == Tab::Create {
        let mut known = craft.recipes.iter().filter(|recipe| recipe.template_known);
        let wanted =
            |recipe: &&CraftRecipeView| shop.bench.look == Some(Look::Recipe(recipe.recipe));
        let recipe = known.clone().find(wanted).or_else(|| known.next())?;
        return Some(Looked {
            name: name_of(recipe),
            text: recipe.text.description.clone().unwrap_or_default(),
            thing: None,
        });
    }
    let mut all = craft.breakdown.iter();
    let wanted = all
        .clone()
        .find(|one| shop.bench.look == Some(Look::Item(one.item.item)));
    let one = wanted.or_else(|| all.next())?;
    let thing = thing(play, &one.item);
    Some(Looked {
        name: thing.good.text(),
        text: thing.about.clone(),
        thing: Some(thing),
    })
}

fn looked(tab: Tab) -> Element<Follow> {
    follow(
        move |tree| looked_at(tree, tab),
        |tree, looked| {
            let Some(looked) = looked else {
                return Child::from(plain().untouchable());
            };
            let centred = |words: &str, style: &str| {
                label(words)
                    .style(style)
                    .wrap(Wrap::WordSmart)
                    .text_align(Align::Center)
                    .expand_x()
            };
            let mut all = column()
                .gap(u(0.8))
                .align_y(Align::Center)
                .child(centred(&looked.name, "Heading").name("looked at"));
            let Some(thing) = &looked.thing else {
                // What could be made is only words.
                return all.child(centred(&looked.text, "Second")).into();
            };
            all = all.child(parts::model(tree, thing).min_size(0.0, u(10.0)));
            let card = tree
                .resource::<Play>()
                .and_then(|play| play.stepper.item_card(thing.good.id));
            if let Some(card) = card {
                let mut about = About::default();
                about.compare(&Figures { card, total: None }, None, None);
                about.facts.iter_mut().for_each(|fact| fact.change.clear());
                all = all.child(about.numbers_in_a_panel());
            }
            let text = scroll_down()
                .expand()
                .child(centred(&looked.text, "Second"));
            all.child(text).into()
        },
    )
}

fn list(tree: &Tree, tab: Tab, shop: Option<&Shop>) -> Child {
    let craft = shop.and_then(|shop| shop.craft.as_ref());
    let (Some(craft), Some(play)) = (craft, tree.resource::<Play>()) else {
        return plain().into();
    };
    if tab == Tab::Create {
        recipes(tree, play, craft).into()
    } else {
        breakdown(tree, play, craft).into()
    }
}

/// Look at something when the mouse or the focus comes to its row.
fn looking(line: Element<ButtonBox>, look: Look) -> Element<ButtonBox> {
    let set = move |tree: &mut Tree| {
        if let Some(bench) = bench(tree) {
            bench.look = Some(look);
        }
    };
    line.on::<FocusEntered>(move |tree, _, _| set(tree))
        .on::<MouseEntered>(move |tree, _, _| set(tree))
        .on_press(move |tree, _| set(tree))
}

fn recipes(tree: &Tree, play: &Play, craft: &CraftScreenView) -> Element<Column> {
    let kind = pieces(craft);
    let rows = craft.recipes.iter().filter(|recipe| recipe.template_known);
    let rows: Vec<_> = rows
        .map(|recipe| {
            let name = name_of(recipe);
            let skill = play.stepper.skill_name(recipe.skill).unwrap_or_default();
            let needs = |is_met: bool, words: String| {
                let color = if is_met { COLORS.text_2 } else { COLORS.worse };
                label(&words)
                    .style("Second")
                    .ink(color)
                    .align_y(Align::Center)
            };
            let deed = Deed::Create(recipe.recipe);
            let doubt = recipe
                .needs_confirm
                .then(|| format!("This costs {} {kind}. Make it?", recipe.cost));
            let why = match (recipe.skill_met, recipe.affordable) {
                (false, _) => format!("Needs {skill} {}.", recipe.rank),
                (true, false) => format!("Not enough {kind}."),
                _ => String::new(),
            };
            let create = button("Create")
                .style("SmallButton")
                .disabled(!why.is_empty())
                .tooltip(&why)
                .align_y(Align::Center)
                .on_press(move |tree, _| wish(tree, deed, doubt.clone()));
            let icon = play.stepper.template_icon_resref(&recipe.template);
            let mut words = row().gap(u(0.9)).expand_x();
            if let Some(icon) = icons::icon(tree, icon.as_deref(), u(2.0)) {
                words = words.child(icon);
            }
            let line = margin(u(0.4)).expand_x().child(
                words
                    .child(
                        label(&name)
                            .style("Strong")
                            .ellipsis()
                            .expand_x()
                            .align_y(Align::Center),
                    )
                    .child(needs(recipe.skill_met, format!("{skill} {}", recipe.rank)))
                    .child(needs(recipe.affordable, format!("{} {kind}", recipe.cost)))
                    .child(create),
            );
            let row = crate::ui::kit::row_box(line, false, false)
                .name(&name)
                .label(&name)
                .min_height(u(wares::HIGH))
                .expand_x()
                .tooltip(recipe.text.description.as_deref().unwrap_or_default());
            looking(row, Look::Recipe(recipe.recipe))
        })
        .collect();
    let title = format!("You have {} {kind}", craft.pieces);
    listed(&title, "There is nothing to make here.", rows)
}

fn breakdown(tree: &Tree, play: &Play, craft: &CraftScreenView) -> Element<Column> {
    let kind = pieces(craft);
    let rows = craft.breakdown.iter().map(|one| {
        let deed = Deed::BreakDown(one.item.item);
        let doubt = one.needs_confirm.then(|| {
            format!(
                "This destroys the item and gives {} {kind}. Break it down?",
                one.gives
            )
        });
        let beside = row()
            .gap(u(0.9))
            .child(
                label(&format!("+{} {kind}", one.gives))
                    .style("Second")
                    .align_y(Align::Center),
            )
            .child(
                button("Break down")
                    .style("SmallButton")
                    .align_y(Align::Center)
                    .on_press(move |tree, _| wish(tree, deed, doubt.clone())),
            );
        let row = container::line_with(tree, &thing(play, &one.item), beside);
        looking(row, Look::Item(one.item.item))
    });
    let title = format!("You have {} {kind}", craft.pieces);
    listed(
        &title,
        "Nothing in the pack can be taken apart.",
        rows.collect(),
    )
}

fn listed(title: &str, none: &str, rows: Vec<Element<ButtonBox>>) -> Element<Column> {
    let rows = if rows.is_empty() {
        column().child(label(none).style("Second"))
    } else {
        column().gap(u(0.25)).expand_x().children(rows)
    };
    column()
        .gap(u(0.6))
        .expand()
        .child(label(title).style("Heading"))
        .child(scroll_down().name(title).expand().child(rows))
}
