// SPDX-License-Identifier: GPL-3.0-or-later
//! The chart of the galaxy: the planets as turning globes, where the party is, and the course to the chosen one.

use std::f32::consts::TAU;

use siloxide::canvas::{CanvasMaterial, CanvasShader, TextureId};
use siloxide::gpu::Gpu;
use siloxide::prelude::*;

use super::globe::{SHARE, globe};
use super::plan::{Course, FLAT, TILT, fitted, places, shifts};
use super::{Galaxy, Jump, Planet, choose, travel};
use crate::ui::kit::{lay, letters, u};
use crate::ui::theme::COLORS;

/// How large a planet is, and how much larger the chosen one.
const SIZE: f32 = 2.6;
const CHOSEN: f32 = 1.3;
/// Below this height, in units, a chart has little room for names.
const LITTLE: f32 = 18.0;

/// What moves on the chart. On its node.
#[derive(Debug, Default)]
struct Moving {
    fit: Rect,
    /// Where each planet is, and how large.
    at: Vec<Vec2>,
    sizes: Vec<f32>,
    /// The one below the mouse.
    hot: Option<usize>,
    clock: f32,
}

/// All planets that are listed. It is made anew when others are.
#[must_use]
pub fn chart(planets: &[Planet]) -> Element<Plain> {
    let count = planets.len();
    let globes = planets.iter().map(|planet| {
        let faint = if planet.is_locked { 140 } else { 255 };
        globe(planet.body.clone(), 0.25).tint(Color::WHITE.with_alpha(faint))
    });
    let places = planets.iter().enumerate().map(|(place, planet)| {
        let row = planet.body.row;
        button_box(plain().untouchable())
            .style("Bare")
            .name(&format!("{} on the chart", planet.name))
            .label(&planet.name)
            .tooltip(&planet.name)
            .focus(FocusMode::None)
            .cursor(Cursor::Pointer)
            .disabled(planet.is_locked)
            .on_press(move |tree, _| {
                let is_chosen = tree
                    .resource::<Galaxy>()
                    .is_some_and(|galaxy| galaxy.chosen == Some(row));
                if is_chosen {
                    travel(tree);
                } else {
                    choose(tree, row);
                }
            })
            .hot(place)
    });
    plain()
        .expand()
        .name("chart")
        .draw(below)
        .children(globes)
        .child(plain().fill().untouchable().draw(above))
        .children(places)
        .then(|tree, node| _ = tree.insert(node, Moving::default()))
        .behavior(Mover { count })
}

/// Tell the chart which planet the mouse is on.
trait Hot {
    fn hot(self, place: usize) -> Self;
}

impl Hot for Element<ButtonBox> {
    fn hot(self, place: usize) -> Self {
        self.then(move |tree, node| _ = tree.insert(node, Place(place)))
            .on(|tree, node, _: &MouseEntered| set_hot(tree, node, true))
            .on(|tree, node, _: &MouseExited| set_hot(tree, node, false))
    }
}

#[derive(Debug, Clone, Copy)]
struct Place(usize);

fn set_hot(tree: &mut Tree, node: NodeId, is_in: bool) {
    let place = tree.get::<Place>(node).map(|place| place.0);
    let Some(chart) = tree.parent(node) else {
        return;
    };
    if let Some(moving) = tree.get_mut::<Moving>(chart)
        && (is_in || moving.hot == place)
    {
        moving.hot = place.filter(|_| is_in);
    }
}

/// Puts the globes and their buttons where they belong, each frame.
#[derive(Debug)]
struct Mover {
    count: usize,
}

impl Behavior for Mover {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let size = tree.rect(node).map_or(Vec2::ZERO, |rect| rect.size());
        let Some(galaxy) = tree.resource::<Galaxy>() else {
            return;
        };
        if size.min_element() < 2.0 {
            return;
        }
        let room = Rect {
            min: Vec2::new(u(2.5), u(3.0)),
            max: size - Vec2::new(u(2.5), u(4.0)),
        };
        let fit = fitted(room, galaxy.aspect);
        let on_map: Vec<_> = galaxy.planets.iter().map(|planet| planet.at).collect();
        let at = places(fit, &on_map);
        let wanted: Vec<f32> = galaxy
            .planets
            .iter()
            .map(|planet| {
                let is_chosen = galaxy.chosen == Some(planet.body.row);
                u(SIZE) * if is_chosen { CHOSEN } else { 1.0 }
            })
            .collect();
        let Some(moving) = tree.get_mut::<Moving>(node) else {
            return;
        };
        moving.clock += delta;
        if moving.sizes.len() != wanted.len() {
            moving.sizes.clone_from(&wanted);
        }
        let part = 1.0 - (-delta * 10.0).exp();
        for (size, wanted) in moving.sizes.iter_mut().zip(&wanted) {
            *size += (wanted - *size) * part;
        }
        (moving.fit, moving.at) = (fit, at);
        let (at, sizes) = (moving.at.clone(), moving.sizes.clone());
        let children = tree.children(node).to_vec();
        // The globes come first, then what is drawn over them, and the buttons at last.
        let globes = children.iter().take(self.count);
        let buttons = children.iter().skip(self.count + 1);
        let place = |size: f32, at: Vec2| Rect::from_center(at, Vec2::splat(size));
        for ((child, at), size) in globes.zip(&at).zip(&sizes) {
            put(tree, *child, place(size / SHARE, *at));
        }
        for ((child, at), size) in buttons.zip(&at).zip(&sizes) {
            put(tree, *child, place(size + u(1.2), *at));
        }
        tree.redraw(node);
        if let Some(over) = children.get(self.count) {
            tree.redraw(*over);
        }
    }
}

/// Give a child without a layout of its own this place in its parent.
fn put(tree: &mut Tree, child: NodeId, place: Rect) {
    let is_there = |control: &Control| {
        let moved =
            (control.offsets.min - place.min).abs() + (control.offsets.max - place.max).abs();
        moved.max_element() < 0.05
    };
    if tree.control(child).is_none_or(|control| is_there(control)) {
        return;
    }
    if let Some(control) = tree.control(child) {
        control.anchors = Rect::default();
        control.offsets = place;
    }
}

/// The rings of the galaxy, and a glow around each planet.
fn below(tree: &Tree, node: NodeId, painter: &mut Painter<'_>) {
    let (Some(moving), Some(galaxy)) = (tree.get::<Moving>(node), tree.resource::<Galaxy>()) else {
        return;
    };
    let wide = reach(moving.fit);
    let color = COLORS.line.with_alpha(71);
    for part in [0.25, 0.5, 0.75, 1.0] {
        let ring: Vec<Vec2> = (0..=96u8)
            .map(|step| {
                let turn = Vec2::from_angle(TAU * f32::from(step) / 96.0);
                let flat = turn * Vec2::new(1.0, FLAT) * wide * part;
                moving.fit.center() + Vec2::from_angle(TILT).rotate(flat)
            })
            .collect();
        if part < 1.0 {
            painter.canvas.polyline(&ring, 1.0, color);
        } else {
            for pair in ring.windows(2).step_by(2) {
                painter.canvas.line(pair[0], pair[1], 1.0, color);
            }
        }
    }
    let globes = moving.at.iter().zip(&moving.sizes);
    for ((at, size), planet) in globes.zip(&galaxy.planets) {
        let glow = if planet.is_locked {
            COLORS.line.with_alpha(10)
        } else {
            COLORS.label.with_alpha(13)
        };
        for step in 0..4u8 {
            let radius = size * (0.55 + 0.12 * f32::from(step));
            painter.canvas.fill_circle(*at, radius, glow);
        }
    }
}

/// How far the disc of the galaxy goes to the side.
fn reach(fit: Rect) -> f32 {
    fit.size().x.max(fit.size().y * 2.0) * 0.62
}

/// The course, the rings around planets and their names.
fn above(tree: &Tree, node: NodeId, painter: &mut Painter<'_>) {
    let moving = tree
        .parent(node)
        .and_then(|chart| tree.get::<Moving>(chart));
    let (Some(moving), Some(galaxy)) = (moving, tree.resource::<Galaxy>()) else {
        return;
    };
    let place = |row: Option<i32>| {
        let mut planets = galaxy.planets.iter();
        let place = planets.position(|planet| Some(planet.body.row) == row)?;
        Some((*moving.at.get(place)?, *moving.sizes.get(place)?))
    };
    let (here, there) = (place(galaxy.here), place(galaxy.chosen));
    if let (Some(from), Some(to)) = (here, there)
        && galaxy.here != galaxy.chosen
    {
        course(painter, moving, from, to);
    }
    let globes = moving.at.iter().zip(&moving.sizes).enumerate();
    for ((place, (at, size)), planet) in globes.zip(&galaxy.planets) {
        let radius = size * 0.5 + u(0.4);
        let row = Some(planet.body.row);
        if row == galaxy.here {
            you_are_here(painter, *at, radius, moving.clock);
        }
        let mut ring = |color: Color| {
            painter.canvas.stroke_circle(*at, radius, 1.5, color);
        };
        if row == galaxy.chosen {
            ring(COLORS.highlight);
            for step in 0..24u8 {
                let from = moving.clock * 0.25 + TAU * f32::from(step) / 24.0;
                let color = COLORS.highlight.with_alpha(153);
                painter
                    .canvas
                    .arc(*at, radius + u(0.7), from, from + TAU / 48.0, 1.0, color);
            }
        } else if moving.hot == Some(place) && !planet.is_locked {
            ring(COLORS.label);
        }
    }
    names(painter, moving, galaxy);
}

/// A ring that spreads, and an arrow from above.
fn you_are_here(painter: &mut Painter<'_>, at: Vec2, radius: f32, clock: f32) {
    let share = (clock / 2.6).fract();
    let color = COLORS.text.with_alpha((204.0 * (1.0 - share)) as u8);
    painter
        .canvas
        .stroke_circle(at, radius * (1.0 + 0.8 * share), 1.0, color);
    let tip = at - Vec2::new(0.0, radius + u(0.5));
    let side = u(0.45);
    let arrow = [
        tip + Vec2::new(-side, -side),
        tip,
        tip + Vec2::new(side, -side),
    ];
    painter.canvas.polyline(&arrow, 2.0, COLORS.text);
}

fn names(painter: &mut Painter<'_>, moving: &Moving, galaxy: &Galaxy) {
    let style = letters(painter, "Caption");
    let mut lines = Vec::new();
    for ((at, size), planet) in moving.at.iter().zip(&moving.sizes).zip(&galaxy.planets) {
        let row = Some(planet.body.row);
        // On a small chart only what matters is named: the planets below have all the names.
        let is_small = moving.fit.size().y < u(LITTLE);
        if is_small && row != galaxy.chosen && row != galaxy.here {
            continue;
        }
        let mut name = style;
        name.color = if planet.is_locked {
            COLORS.text_2
        } else if row == galaxy.chosen {
            COLORS.highlight
        } else {
            COLORS.text
        };
        let mut words = vec![(planet.name.clone(), name)];
        let mut state = style;
        if row == galaxy.here {
            state.color = COLORS.label;
            words.push(("Current".to_owned(), state));
        } else if planet.is_locked {
            state.color = COLORS.text_2;
            words.push(("Locked".to_owned(), state));
        }
        let mut top = *at + Vec2::new(0.0, size * 0.5 + u(0.5));
        let mut placed = Vec::new();
        let mut around: Option<Rect> = None;
        for (text, style) in words {
            let size = lay(painter, &text, style).size();
            let line = Rect {
                min: top - Vec2::new(size.x / 2.0, 0.0),
                max: top + Vec2::new(size.x / 2.0, size.y),
            };
            top.y = line.max.y;
            around = Some(around.map_or(line, |around| Rect {
                min: around.min.min(line.min),
                max: around.max.max(line.max),
            }));
            placed.push((line, text, style));
        }
        lines.push((around.unwrap_or_default(), placed));
    }
    let rooms: Vec<Rect> = lines.iter().map(|(around, _)| *around).collect();
    for ((_, words), shift) in lines.into_iter().zip(shifts(&rooms, u(0.5))) {
        for (line, text, style) in words {
            let line = Rect {
                min: line.min + Vec2::new(shift, 0.0),
                // A little more, so that nothing is cut off.
                max: line.max + Vec2::new(shift + 1.0, 0.0),
            };
            painter.text_in(line, &text, style, Align::Center);
        }
    }
}

fn course(painter: &mut Painter<'_>, moving: &Moving, from: (Vec2, f32), to: (Vec2, f32)) {
    let Some(course) = Course::new(from.0, to.0, moving.fit.center()) else {
        return;
    };
    let start = from.1 * 0.5 + u(0.7);
    let end = course.length() - to.1 * 0.5 - u(1.2);
    if end - start < u(1.0) {
        return;
    }
    let whole = course.part(start, end);
    let canvas = &mut *painter.canvas;
    canvas.polyline(&whole, u(0.5), COLORS.label.with_alpha(26));
    canvas.polyline(&whole, u(0.2), COLORS.label.with_alpha(46));
    let width = u(0.08).max(1.5);
    let (dash, period) = (u(0.55), u(0.9));
    let gone = moving.clock * u(1.6);
    let mut at = start + gone % period - period;
    while at < end {
        let (from, to) = (at.max(start), (at + dash).min(end));
        if to > from {
            canvas.polyline(&course.part(from, to), width, COLORS.label);
        }
        at += period;
    }
    // Arrows that fly along with it.
    let step = u(3.0);
    let arm = u(0.32);
    let heading = |far: f32| (course.at(far + 1.0) - course.at(far)).normalize_or_zero();
    let mut at = start + gone % step + 0.5 * step;
    while at < end - u(0.5) {
        let ahead = heading(at);
        let tip = course.at(at) + ahead * arm * 0.5;
        let fade = ((at - start).min(end - at) / u(1.5)).clamp(0.0, 1.0);
        let color = COLORS.label.with_alpha((fade * 255.0) as u8);
        let arrow = [
            tip - ahead * arm + ahead.perp() * arm,
            tip,
            tip - ahead * arm - ahead.perp() * arm,
        ];
        canvas.polyline(&arrow, width + 0.5, color);
        at += step;
    }
    let ahead = heading(end - 1.0);
    let (tip, head) = (course.at(end), u(0.45));
    let foot = tip - ahead * head;
    let side = ahead.perp() * head * 0.6;
    canvas.fill_polygon(&[tip, foot + side, foot - side], COLORS.label);
}

/// What draws the galaxy. A resource of the tree, `None` in it if the GPU cannot.
#[derive(Debug)]
struct Stars(Option<CanvasShader>);

/// Make what the sky needs.
pub fn prepare(tree: &mut Tree) {
    if tree.resource::<Stars>().is_some() {
        return;
    }
    let Some(gpu) = tree.resource::<Gpu>().cloned() else {
        return;
    };
    let made = CanvasShader::new(&gpu, "galaxy", include_str!("stars.wgsl"));
    let made = made.inspect_err(|error| log::warn!("the galaxy cannot be drawn: {error}"));
    tree.insert_resource(Stars(made.ok()));
}

/// The galaxy behind everything, with its middle where the chart has it.
pub fn sky(tree: &Tree, node: NodeId, painter: &mut Painter<'_>) {
    let room = painter.rect();
    let shader = tree.resource::<Stars>().and_then(|stars| stars.0.as_ref());
    let Some(shader) = shader else {
        painter
            .canvas
            .fill_rect(room, crate::ui::theme::COLORS.cell);
        return;
    };
    let mut middle = room.center();
    let mut wide = room.size().x * 0.4;
    let chart = tree.iter::<Moving>().next();
    if let Some((chart, moving)) = chart
        && let (Some(own), Some(chart)) = (tree.rect(node), tree.rect(chart))
        && moving.fit.size().x > 1.0
    {
        middle = chart.min - own.min + moving.fit.center();
        wide = reach(moving.fit);
    }
    let mut material = CanvasMaterial::new(shader);
    // The clock starts again after an hour, before its steps are too large.
    let time = (painter.time() % 3600.0) as f32;
    // The page is what jumps.
    let jump = if tree.iter::<Jump>().next().is_some() {
        1.0
    } else {
        0.0
    };
    // The streaks fly out from the middle of the page to its corners.
    let (page, corner) = (room.center(), room.size().length() / 2.0);
    let numbers = [middle.x, middle.y, wide, time, page.x, page.y, corner, jump];
    material.params = numbers.into_iter().flat_map(f32::to_le_bytes).collect();
    painter.canvas.set_material(Some(&material));
    painter
        .canvas
        .image_region(TextureId::WHITE, room, room, Color::WHITE);
    painter.canvas.set_material(None);
}
