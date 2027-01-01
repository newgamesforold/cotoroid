// SPDX-License-Identifier: GPL-3.0-or-later
//! The films that the title has: those before it, and a page with those that were seen, to see them again. The rules are
//! those of `frontends/godot/scripts/title.gd`.

use siloxide::prelude::*;

use super::film;
use super::seen::{self, Seen, Startup};
use super::titles;
use crate::menu::{self, title::Title};
use crate::settings;
use crate::ui::backdrop;
use crate::ui::bay::{Put, Spot, around};
use crate::ui::kit::{key_hint, u};
use crate::ui::page::between_strips;

/// Show the films that come before the title, if it is time for them. The title waits behind them.
pub fn before_title(tree: &mut Tree) {
    seen::open(tree);
    // Whoever wants a picture of the title does not want one of a film.
    if menu::options(tree).picture.is_some() {
        return;
    }
    let Some(names) = tree
        .resource::<Title>()
        .filter(|title| title.profile.is_some())
        .map(|title| title.game.films)
    else {
        return;
    };
    let when = Startup::from_setting(&settings::choice(tree, "display.startup_movies"));
    let game = film::game(tree);
    let Some(seen) = tree.resource_mut::<Seen>() else {
        return;
    };
    let is_time = seen.wants_startup(&game, when);
    seen.startup_ran = true;
    if is_time {
        film::show_before_title(tree, names);
    }
}

/// The panel of the page, in the middle between the strips.
fn middle() -> Spot {
    Spot::straight(|frame| {
        let room = frame.right - frame.left - 2.0 * frame.margin();
        let half = room.min(u(48.0)) / 2.0;
        let center = (frame.left + frame.right) / 2.0;
        Rect {
            min: Vec2::new(center - half, frame.top()),
            max: Vec2::new(center + half, frame.foot()),
        }
    })
    .broad([true; 4])
}

/// The page with the films that were seen.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let game = film::game(tree);
    let names = tree
        .resource::<Seen>()
        .map(|seen| seen.list(&game).to_vec())
        .unwrap_or_default();
    let is_empty = names.is_empty();
    let titles = titles::read(tree);
    let entries = names.into_iter().enumerate().map(|(place, name)| {
        button(titles.get(&name).unwrap_or(&name))
            .style("Entry")
            .name(&format!("film {name}"))
            .text_align(Align::Start)
            .expand_x()
            .on_press(move |tree, _| film::show(tree, &[&name], true))
            .then(move |tree, node| {
                if place == 0 {
                    tree.defer(move |tree| tree.grab_focus(node));
                }
            })
    });
    let mut list = column().gap(u(0.3)).expand_x().children(entries);
    if is_empty {
        list = list.child(label("No movies seen yet.").style("Second"));
    }
    let back = button("Back")
        .style("Choice")
        .min_width(u(12.0))
        .on_press(|tree, _| menu::back(tree))
        .then(move |tree, node| {
            if is_empty {
                tree.defer(move |tree| tree.grab_focus(node));
            }
        });
    let help = "The movies you have seen. Choose one to play it; a key or a click skips it.";
    let content = column()
        .gap(u(0.8))
        .child(label(help).wrap(Wrap::WordSmart).style("Second").expand_x())
        .child(separator(Axis::X))
        // Room beside the rows for the scrollbar.
        .child(scroll_down().expand_y().child(margin_right(list)));
    let spot = middle();
    let body = around().put(&spot, spot.panel("Sheet", u(0.7), content));
    let head = row()
        .gap(u(1.0))
        .align_y(Align::Center)
        .child(label("Movies").style("Heading").name("title"))
        .child(plain().untouchable().expand_x());
    let below = row()
        .gap(u(2.0))
        .align_y(Align::Center)
        .child(key_hint("Esc", "Back"))
        .child(plain().untouchable().expand_x())
        .child(back);
    between_strips(head, below, backdrop::plainly(), body).name("films page")
}

fn margin_right(list: Element<Column>) -> Element<Margin> {
    let mut sides = margin(0.0);
    sides = sides.with(|margin| margin.0.right = u(0.8));
    sides.expand_x().child(list)
}
