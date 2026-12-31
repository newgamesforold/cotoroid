// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the ship flies next (`galaxy_map_panel.gd`): the core opens this, and says which planets there are.

use cotoroid_formats::gff::Gff;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_frontend::galaxy_layout::{GalaxyLayout, galaxy_layout};
use cotoroid_frontend::stepper::planet_display_name;
use cotoroid_resources::ResourceType;
use siloxide::prelude::*;

use crate::ui::kit::Ink;

mod chart;
mod globe;
mod jump;
mod plan;
pub mod star_forge;

pub use jump::{Jump, watch};

use super::kit::u;
use super::theme::COLORS;
use super::{ask, icons, section_title, sheet, with_play};
use crate::play::Play;
use globe::{Body, globe};

#[derive(Debug, Clone, PartialEq)]
struct Planet {
    body: Body,
    name: String,
    about: String,
    is_locked: bool,
    /// Its place on the game's own map, in parts of it.
    at: Option<[f32; 2]>,
}

/// What the map shows. A resource of the tree from the first time it is open.
#[derive(Debug, Default)]
struct Galaxy {
    planets: Vec<Planet>,
    aspect: f32,
    here: Option<i32>,
    chosen: Option<i32>,
}

/// Where the game's own map has the planets, and what they look like.
fn layout(play: &Play) -> Option<GalaxyLayout> {
    let read = |name: &str, kind| play.audio.read(name, kind).ok().flatten();
    let table = TwoDa::parse(&read("planetary", ResourceType::TwoDa)?).ok()?;
    let gui = read("galaxymap", ResourceType::Gui).and_then(|bytes| Gff::parse(&bytes).ok());
    Some(galaxy_layout(&table, gui.as_ref()))
}

fn galaxy(play: &Play) -> Galaxy {
    let Some(view) = play.stepper.galaxy_map_view() else {
        return Galaxy::default();
    };
    let layout = layout(play);
    let look = |row: i32| {
        let all = layout.as_ref().map(|layout| &layout.planets)?;
        usize::try_from(row).ok().and_then(|row| all.get(row))
    };
    // Every course begins where the party is, so that planet is always there.
    let shown = view.planets.iter();
    let shown = shown.filter(|planet| planet.available || planet.planet.row == view.here);
    let planets: Vec<Planet> = shown
        .map(|planet| {
            let row = planet.planet.row;
            let look = look(row);
            Planet {
                body: Body {
                    row,
                    model: look.map(|look| look.model.clone()).unwrap_or_default(),
                    icon: look.map(|look| look.icon.clone()).unwrap_or_default(),
                },
                name: planet_display_name(planet),
                about: planet.description.clone().unwrap_or_default(),
                is_locked: !planet.selectable && row != view.here,
                at: look.and_then(|look| look.at),
            }
        })
        .collect();
    let can = |planet: &&Planet| !planet.is_locked && planet.body.row != view.here;
    let mut open = planets.iter().filter(can);
    let proposed = open.clone().find(|planet| planet.body.row == view.selected);
    let chosen = proposed.or_else(|| open.next());
    let here = planets.iter().find(|planet| planet.body.row == view.here);
    Galaxy {
        aspect: layout
            .as_ref()
            .map_or(1.0, |one| one.aspect.clamp(0.25, 4.0)),
        here: here.map(|planet| planet.body.row),
        chosen: chosen.map(|planet| planet.body.row),
        planets,
    }
}

fn choose(tree: &mut Tree, row: i32) {
    if let Some(galaxy) = tree.resource_mut::<Galaxy>() {
        galaxy.chosen = Some(row);
    }
}

/// Fly to the chosen planet.
fn travel(tree: &mut Tree) {
    let galaxy = tree.resource::<Galaxy>();
    let Some(row) =
        galaxy.and_then(|galaxy| galaxy.chosen.filter(|_| galaxy.chosen != galaxy.here))
    else {
        return;
    };
    let id = with_play(tree, |play| Some(play.stepper.choose_planet(row)));
    // The page waits for the answer, to jump if it is yes.
    let page = tree.find_anywhere(tree.root(), "galaxy map");
    if let Some((page, id)) = page.zip(id) {
        tree.insert(page, jump::Pick(id));
    }
    ask(tree, id, |stepper, id| {
        stepper.galaxy_map_outcome(id).sentence()
    });
}

pub fn cancel(tree: &mut Tree) {
    with_play(tree, |play| _ = play.stepper.cancel_galaxy_map());
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let found = tree.resource::<Play>().map(galaxy).unwrap_or_default();
    chart::prepare(tree);
    let here = found
        .planets
        .iter()
        .find(|planet| Some(planet.body.row) == found.here)
        .map(|planet| format!("Current location: {}", planet.name));
    let map = chart::chart(&found.planets);
    let strip = strip(tree, &found.planets);
    tree.insert_resource(found);
    let beside = row()
        .gap(u(1.0))
        .expand_x()
        .child(spacer())
        .child(
            label(&here.unwrap_or_default())
                .style("Faint")
                .align_y(Align::Center),
        )
        .child(
            button("Cancel")
                .style("Choice")
                .on_press(|tree, _| cancel(tree)),
        );
    let card = panel()
        .style("Card")
        .min_size(u(19.0), 0.0)
        .expand_y()
        .name("destination")
        .child(follow(shown, card).expand());
    let content = column()
        .gap(u(0.5))
        .expand()
        .child(row().gap(u(1.0)).expand().child(map).child(card))
        .child(strip);
    let page = sheet("Galaxy map", beside, content).style("SkyFrame");
    plain()
        .fill()
        .mouse(MouseFilter::Stop)
        .name("galaxy map")
        .draw(chart::sky)
        .behavior(Redraw)
        .child(page)
}

/// The stars move.
#[derive(Debug)]
struct Redraw;

impl Behavior for Redraw {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        tree.redraw(node);
    }
}

/// The planets in a row along the bottom, for the keyboard and a gamepad.
fn strip(tree: &Tree, planets: &[Planet]) -> Child {
    if planets.is_empty() {
        return label("No planet is available").style("Faint").into();
    }
    let tiles = planets.iter().map(|planet| {
        let own = planet.clone();
        let row = planet.body.row;
        let icon = icons::known(tree, Some(&planet.body.icon));
        follow(
            move |tree| {
                let galaxy = tree.resource::<Galaxy>()?;
                Some((galaxy.chosen == Some(row), galaxy.here == Some(row)))
            },
            move |tree, state| {
                let (is_chosen, is_here) = state.unwrap_or_default();
                tile(tree, &own, icon.as_deref(), is_chosen, is_here)
            },
        )
        .expand_x()
    });
    row().gap(u(0.4)).expand_x().children(tiles).into()
}

fn tile(
    tree: &Tree,
    planet: &Planet,
    icon: Option<&str>,
    is_chosen: bool,
    is_here: bool,
) -> Element<ButtonBox> {
    let color = if planet.is_locked {
        COLORS.text_2
    } else if is_chosen {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let mut words = column()
        .expand_x()
        .align_y(Align::Center)
        .child(label(&planet.name).ellipsis().ink(color).expand_x());
    let state = match (is_here, planet.is_locked) {
        (true, _) => Some(("Current", COLORS.highlight)),
        (_, true) => Some(("Locked", COLORS.text_2)),
        _ => None,
    };
    if let Some((state, color)) = state {
        words = words.child(label(state).style("Caption").ink(color));
    }
    let mut line = row().gap(u(0.5)).expand_x();
    if let Some(icon) = icons::icon(tree, icon, u(1.5)) {
        let faint = if planet.is_locked { 115 } else { 255 };
        line = line.child(icon.tint(Color::WHITE.with_alpha(faint)));
    }
    let row = planet.body.row;
    button_box(line.child(words))
        .style("Line")
        .toggle()
        .on_if(is_chosen)
        .name(&planet.name)
        .label(&planet.name)
        .tooltip(&planet.name)
        .min_size(0.0, u(2.6))
        .expand_x()
        .disabled(planet.is_locked)
        .on_press(move |tree, _| {
            if is_chosen {
                travel(tree);
            } else {
                choose(tree, row);
            }
        })
}

/// The chosen planet, and where the party is.
fn shown(tree: &Tree) -> Option<(Option<Planet>, String, bool)> {
    let galaxy = tree.resource::<Galaxy>()?;
    let find = |row: Option<i32>| {
        let mut planets = galaxy.planets.iter();
        planets.find(|planet| Some(planet.body.row) == row).cloned()
    };
    let from = find(galaxy.here).map(|planet| planet.name);
    let is_here = galaxy.chosen == galaxy.here;
    Some((find(galaxy.chosen), from.unwrap_or_default(), is_here))
}

fn card(_: &mut Tree, state: &Option<(Option<Planet>, String, bool)>) -> Element<Column> {
    let (planet, from, is_here) = state.clone().unwrap_or_default();
    let mut all = column()
        .gap(u(0.5))
        .expand()
        .child(section_title("Destination"));
    let (about, to, order) = match &planet {
        None => (
            "There is no planet to travel to.",
            "\u{2014}",
            "Travel".to_owned(),
        ),
        Some(planet) => {
            let about = match planet.about.as_str() {
                "" => "No description.",
                about => about,
            };
            let (to, order) = if is_here {
                ("\u{2014}", "You are here".to_owned())
            } else {
                (planet.name.as_str(), format!("Travel to {}", planet.name))
            };
            (about, to, order)
        }
    };
    if let Some(planet) = &planet {
        let (state, color) = if is_here {
            ("Current location", COLORS.highlight)
        } else {
            ("Available", COLORS.label)
        };
        all = all
            .child(
                globe(planet.body.clone(), 0.2)
                    .expand()
                    .stretch(1.4)
                    .min_size(0.0, u(3.0)),
            )
            .child(
                label(&planet.name)
                    .style("Name")
                    .wrap(Wrap::WordSmart)
                    .expand_x(),
            )
            .child(section_title(state).ink(color));
    }
    let about = label(about).wrap(Wrap::WordSmart).expand_x();
    let course = row()
        .gap(u(0.5))
        .expand_x()
        .child(label(&from).ink(COLORS.highlight))
        .child(label("\u{2192}").ink(COLORS.label))
        .child(label(to).ellipsis().expand_x());
    all.child(scroll_down().expand().min_size(0.0, u(2.0)).child(about))
        .child(separator(Axis::X))
        .child(label("Course").style("Caption"))
        .child(course)
        .child(
            button(&order)
                .style("Primary")
                .name("travel")
                .ellipsis()
                .expand_x()
                .disabled(planet.is_none() || is_here)
                .on_press(|tree, _| travel(tree)),
        )
}
