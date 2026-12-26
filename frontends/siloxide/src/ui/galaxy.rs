// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the ship flies next: the core opens this, and says which planets there are.

use cotoroid_frontend::stepper::planet_display_name;
use siloxide::prelude::*;

use super::{ask, section_title, with_play, workspace};
use crate::play::Play;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Planet {
    row: i32,
    name: String,
    about: String,
    is_here: bool,
    can: bool,
}

fn planets(tree: &Tree) -> Vec<Planet> {
    let view = tree
        .resource::<Play>()
        .and_then(|play| play.stepper.galaxy_map_view());
    let Some(view) = view else {
        return Vec::new();
    };
    let known = view.planets.iter().filter(|planet| planet.available);
    let known = known.map(|planet| Planet {
        row: planet.planet.row,
        name: planet_display_name(planet),
        about: planet.description.clone().unwrap_or_default(),
        is_here: planet.planet.row == view.here,
        can: planet.selectable && planet.planet.row != view.here,
    });
    known.collect()
}

pub fn screen() -> Element<Panel> {
    let stay = button("Stay here")
        .style("Choice")
        .on_press(|tree, _| cancel(tree));
    let content = follow(planets, |_, planets| {
        let cards: Vec<_> = planets.iter().map(card).collect();
        column()
            .gap(12.0)
            .expand()
            .child(section_title("Where to?"))
            .child(
                scroll_down()
                    .expand()
                    .child(column().gap(8.0).expand_x().children(cards)),
            )
    });
    let head = row().expand_x().child(spacer()).child(stay);
    workspace("Galaxy map", head, content.expand()).name("galaxy map")
}

fn card(planet: &Planet) -> Element<ButtonBox> {
    let mut head = row()
        .gap(12.0)
        .child(label(&planet.name).style("Name").expand_x());
    if planet.is_here {
        head = head.child(label("You are here").style("Gold"));
    } else if !planet.can {
        head = head.child(label("Out of reach").style("Faint"));
    }
    let mut words = column().gap(4.0).expand_x().child(head);
    if !planet.about.is_empty() {
        words = words.child(label(&planet.about).wrap(Wrap::WordSmart).expand_x());
    }
    let row = planet.row;
    button_box(words)
        .style("Choice")
        .name(&planet.name)
        .label(&planet.name)
        .expand_x()
        .disabled(!planet.can)
        .on_press(move |tree, _| {
            let id = with_play(tree, |play| Some(play.stepper.choose_planet(row)));
            ask(tree, id, |stepper, id| {
                stepper.galaxy_map_outcome(id).sentence()
            });
        })
}

pub fn cancel(tree: &mut Tree) {
    with_play(tree, |play| _ = play.stepper.cancel_galaxy_map());
}
