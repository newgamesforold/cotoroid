// SPDX-License-Identifier: GPL-3.0-or-later
//! The films that the title has: those before it, and a page with those that were seen, to see them again. The rules are
//! those of `frontends/godot/scripts/title.gd`.

use siloxide::prelude::*;

use super::film;
use super::seen::{self, Seen, Startup};
use crate::menu::{self, title::Title};
use crate::settings;
use crate::ui::modal;
use crate::ui::saves::{choice, heading};
use crate::ui::theme::SIZE;

const WIDTH: f32 = 34.0 * SIZE;
const LIST_HEIGHT: f32 = 20.0 * SIZE;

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

/// The page with the films that were seen.
pub fn screen(tree: &mut Tree) -> Element<Center> {
    let game = film::game(tree);
    let names = tree
        .resource::<Seen>()
        .map(|seen| seen.list(&game).to_vec())
        .unwrap_or_default();
    let is_empty = names.is_empty();
    let entries = names.into_iter().enumerate().map(|(place, name)| {
        button(&name)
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
    let mut list = column().gap(4.0).expand_x().children(entries);
    if is_empty {
        list = list.child(label("No movies seen yet.").style("Faint"));
    }
    let back = choice("Back", menu::back).then(move |tree, node| {
        if is_empty {
            tree.defer(move |tree| tree.grab_focus(node));
        }
    });
    let content = column()
        .gap(8.0)
        .child(heading("Movies"))
        .child(
            label("The movies you have seen. Choose one to play it; a key or a click skips it.")
                .wrap(Wrap::WordSmart)
                .style("Faint")
                .expand_x(),
        )
        .child(scroll_down().min_height(LIST_HEIGHT).child(list))
        .child(back);
    modal("Frame", WIDTH, content).name("films page")
}
