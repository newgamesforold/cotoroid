// SPDX-License-Identifier: GPL-3.0-or-later
//! A number between two arrows, one that takes from it and one that adds to it, as the original has them.

use siloxide::canvas::Outline;
use siloxide::prelude::*;

use super::kit::{Ink, u};
use super::theme::COLORS;

/// How large an arrow is, and how much of it is its point.
const ARROW: Vec2 = Vec2::new(2.9, 2.1);
const POINT: f32 = 0.85;

/// The shape of an arrow that points to the right, or to the left.
fn shape(is_right: bool) -> impl Fn(Rect, Vec2) -> Outline + 'static {
    move |place, _| {
        let Rect { min, max } = place;
        let middle = place.center().y;
        let (back, neck, point) = if is_right {
            (min.x, max.x - u(POINT), max.x)
        } else {
            (max.x, min.x + u(POINT), min.x)
        };
        Outline::new(Vec2::new(back, min.y))
            .line_to(Vec2::new(neck, min.y))
            .line_to(Vec2::new(point, middle))
            .line_to(Vec2::new(neck, max.y))
            .line_to(Vec2::new(back, max.y))
    }
}

/// An arrow with a "−" or a "+" in it.
#[must_use]
pub fn arrow(is_more: bool) -> Element<Button> {
    button(if is_more { "+" } else { "\u{2212}" })
        .style("Arrow")
        .min_size(u(ARROW.x), u(ARROW.y))
        .align_y(Align::Center)
        .shape(shape(is_more))
}

/// A number between its two arrows. It is in the colour of what is chosen while the player has added to it.
#[must_use]
pub fn between(
    less: Element<Button>,
    number: &str,
    is_changed: bool,
    more: Element<Button>,
) -> Element<Row> {
    let color = if is_changed {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let number = label(number)
        .style("Figure")
        .ink(color)
        .text_align(Align::Center)
        .name("figure");
    let field = panel()
        .style("Field")
        .min_size(u(3.4), u(ARROW.y))
        .align_y(Align::Center)
        .untouchable()
        .child(number);
    row()
        .gap(u(0.25))
        .align_y(Align::Center)
        .child(less)
        .child(field)
        .child(more)
}
