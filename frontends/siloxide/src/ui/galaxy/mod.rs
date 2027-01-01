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

use super::backdrop;
use super::bay::{self, Around, Frame, Put, Spot, around};
use super::kit::u;
use super::theme::COLORS;
use super::{ask, icons, page, with_play};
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
    let planets = found.planets.clone();
    tree.insert_resource(found);
    let beside = row()
        .gap(u(1.0))
        .expand_x()
        .child(spacer())
        .child(
            label(&here.unwrap_or_default())
                .style("Second")
                .align_y(Align::Center),
        )
        .child(
            button("Cancel")
                .style("Choice")
                .on_press(|tree, _| cancel(tree)),
        );
    // It is laid out anew where there is little room, or much.
    let whole = Spot::straight(|frame| Rect {
        min: Vec2::ZERO,
        max: frame.window,
    });
    let laid = follow(
        |tree| {
            let size = tree.ui_size();
            (Frame::of(size).is_tight(), size.x, size.y)
        },
        move |tree, (is_tight, ..)| body(tree, &planets, *is_tight),
    );
    plain()
        .fill()
        .mouse(MouseFilter::Stop)
        .name("galaxy map")
        .child(page::page(
            "Galaxy map",
            beside,
            backdrop::plainly(),
            around().put(&whole, laid),
        ))
}

/// The chart, the planets in a row under it, and at the right the one that is chosen.
fn body(tree: &mut Tree, planets: &[Planet], is_tight: bool) -> Element<Around> {
    // Many planets, or little room, and they stand in two rows.
    let is_narrow = Frame::of(tree.ui_size()).right - Frame::of(tree.ui_size()).left < u(80.0);
    let is_two = is_tight || is_narrow || planets.len() > 6;
    let wide = if is_tight { 19.0 } else { 25.0 };
    let under = if is_two { 8.6 } else { 4.8 };
    let right = move |frame: &Frame| frame.right - frame.margin() - u(wide);
    let chart_spot = Spot::straight(move |frame| Rect {
        min: Vec2::new(frame.left + frame.margin(), frame.top()),
        max: Vec2::new(
            right(frame) - u(bay::GAP),
            frame.foot() - u(under + bay::GAP),
        ),
    })
    .broad([true, false, false, false]);
    let strip_spot = Spot::straight(move |frame| Rect {
        min: Vec2::new(frame.left + frame.margin(), frame.foot() - u(under)),
        max: Vec2::new(right(frame) - u(bay::GAP), frame.foot()),
    })
    .broad([false, false, false, true]);
    let card_spot = Spot::straight(move |frame| Rect {
        min: Vec2::new(right(frame), frame.top()),
        max: Vec2::new(frame.right - frame.margin(), frame.foot()),
    })
    .broad([false, true, true, false]);
    let sky = plain()
        .expand()
        .clip()
        .draw(chart::sky)
        .behavior(Redraw)
        .child(chart::chart(planets).fill());
    let card = follow(shown, card).expand();
    around()
        .put(&chart_spot, chart_spot.panel("Sheet", u(0.5), sky))
        .put(
            &strip_spot,
            strip_spot.panel("Sheet", u(0.5), strip(tree, planets, is_two)),
        )
        .put(
            &card_spot,
            card_spot
                .panel("Sheet", u(if is_tight { 0.7 } else { 1.0 }), card)
                .name("destination"),
        )
}

/// The stars move.
#[derive(Debug)]
struct Redraw;

impl Behavior for Redraw {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        tree.redraw(node);
    }
}

/// The planets in a row under the chart, for the keyboard and a gamepad, or in two.
fn strip(tree: &Tree, planets: &[Planet], is_two: bool) -> Child {
    if planets.is_empty() {
        return label("No planet is available").style("Second").into();
    }
    let tiles: Vec<_> = planets
        .iter()
        .map(|planet| {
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
        })
        .collect();
    let columns = if is_two {
        tiles.len().div_ceil(2)
    } else {
        tiles.len()
    };
    grid(columns.max(1))
        .gap(u(0.3), u(0.3))
        .expand()
        .children(tiles)
        .into()
}

fn tile(
    tree: &Tree,
    planet: &Planet,
    icon: Option<&str>,
    is_chosen: bool,
    is_here: bool,
) -> Element<ButtonBox> {
    let color = if planet.is_locked {
        COLORS.dimmed()
    } else if is_chosen {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let state = match (is_here, planet.is_locked) {
        (true, _) => Some(("Current", COLORS.label)),
        (_, true) => Some(("Locked", COLORS.text_2)),
        _ => None,
    };
    let name = label(&planet.name).ink(color).expand_x();
    // A long name has the second line if nothing else is there.
    let name = if state.is_some() {
        name.ellipsis()
    } else {
        name.wrap(Wrap::WordSmart).max_lines(2)
    };
    let mut words = column().expand_x().align_y(Align::Center).child(name);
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
        .style("SmallButton")
        .toggle()
        .on_if(is_chosen)
        .name(&planet.name)
        .label(&planet.name)
        .tooltip(&planet.name)
        .min_size(0.0, u(2.2))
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

fn card(tree: &mut Tree, state: &Option<(Option<Planet>, String, bool)>) -> Element<Column> {
    let (planet, from, is_here) = state.clone().unwrap_or_default();
    // Little room takes smaller letters, so that the words about the planet have some left.
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    let named = if is_tight { "Heading" } else { "Person" };
    let mut all = column()
        .gap(u(0.5))
        .expand()
        .child(label("Destination").style("Caption"));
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
        let state = if is_here {
            "Current location"
        } else {
            "Available"
        };
        all = all
            .child(label(&planet.name).style(named).ellipsis().expand_x())
            .child(label(state).style("Second"))
            .child(
                globe(planet.body.clone(), 0.2)
                    .expand()
                    .stretch(1.6)
                    .min_size(0.0, u(3.0)),
            );
    }
    let about = label(about).wrap(Wrap::WordSmart).expand_x();
    let course = row()
        .gap(u(0.5))
        .expand_x()
        .child(label(&from).style("Second"))
        .child(label("\u{2192}").style("Second"))
        .child(label(to).style("Strong").ellipsis().expand_x());
    all.child(scroll_down().expand().min_size(0.0, u(2.0)).child(about))
        .child(separator(Axis::X))
        .child(label("Course").style("Caption"))
        .child(course)
        .child(
            button(&order)
                .style("Primary")
                .name("travel")
                .ellipsis()
                .min_size(0.0, u(3.2))
                .expand_x()
                .disabled(planet.is_none() || is_here)
                .tooltip(if is_here {
                    "Choose another planet to travel to."
                } else {
                    ""
                })
                .on_press(|tree, _| travel(tree)),
        )
}
