// SPDX-License-Identifier: GPL-3.0-or-later
//! How the engine's own widgets look, such as the switches of the settings, dialogs and notices, so that they belong
//! to the rest.

use siloxide::canvas::Sides;
use siloxide::prelude::*;
use siloxide::ui::{Metric, Piece, State, Style, StyleBox};

use super::{CHOSEN, CYAN, DEEP, DIM, GOLD, HOVER, LINE, PANEL, PRIMARY, REST, STEEL, TEXT, boxed};

/// Change styles that the theme has already, and keep what is not named here.
pub fn dress(theme: &mut Theme) {
    let none = Color::TRANSPARENT;
    let zero = Sides::all(0.0);
    let mut change = |name: &str, by: &dyn Fn(Style) -> Style| {
        let style = theme.style_mut(name);
        *style = by(std::mem::take(style));
    };
    let faint = DIM.with_alpha(150);
    let pad = Sides::symmetric(12.0, 5.0);
    let button = |style: Style, fill: Color, over: Color, line: Color| {
        style
            .text(TEXT)
            .color(Piece::Text, State::Hover, Color::WHITE)
            .color(Piece::Text, State::Pressed, GOLD)
            .color(Piece::Text, State::Disabled, faint)
            .body(State::Normal, boxed(fill, line, 6.0, pad))
            .body(State::Hover, boxed(over, CYAN, 6.0, pad))
            .body(State::Pressed, boxed(CHOSEN, GOLD, 6.0, pad))
            .body(State::HoverPressed, boxed(CHOSEN, GOLD, 6.0, pad))
            .body(
                State::Disabled,
                boxed(REST.with_alpha(120), LINE.with_alpha(90), 6.0, pad),
            )
            .body(State::Focus, boxed(none, CYAN, 6.0, pad))
    };
    change("Button", &|style| button(style, REST, HOVER, LINE));
    change("Accent", &|style| {
        button(style, PRIMARY, PRIMARY.shaded(1.4), CYAN)
    });

    let dark = boxed(DEEP, LINE, 3.0, zero);
    let lit = boxed(PRIMARY, CYAN, 3.0, zero);
    let dull = boxed(REST.with_alpha(120), LINE.with_alpha(90), 3.0, zero);
    for name in ["CheckBox", "Radio", "Switch"] {
        change(name, &|style| {
            let loose = StyleBox::empty(Sides::symmetric(2.0, 3.0));
            let states = [
                State::Normal,
                State::Hover,
                State::Pressed,
                State::HoverPressed,
                State::Disabled,
            ];
            let style = states
                .into_iter()
                .fold(style, |style, state| style.body(state, loose.clone()));
            style
                .with_box(Piece::Mark, State::Normal, dark.clone())
                .with_box(Piece::Mark, State::Hover, boxed(HOVER, CYAN, 3.0, zero))
                .with_box(Piece::MarkOn, State::Normal, lit.clone())
                .with_box(Piece::MarkOn, State::Hover, lit.clone())
                .color(Piece::MarkOn, State::Normal, CYAN)
        });
    }
    let knob = |color| boxed(color, none, 0.0, zero);
    change("Switch", &|style| {
        style
            .with_box(Piece::Track, State::Normal, dark.clone())
            .with_box(Piece::Track, State::Hover, boxed(HOVER, CYAN, 3.0, zero))
            .with_box(Piece::Track, State::Disabled, dull.clone())
            .with_box(Piece::Fill, State::Normal, lit.clone())
            .with_box(Piece::Fill, State::Hover, lit.clone())
            .with_box(Piece::Fill, State::Disabled, dull.clone())
            .with_box(Piece::Grabber, State::Normal, knob(STEEL))
            .with_box(Piece::Grabber, State::Hover, knob(TEXT))
            .with_box(Piece::Grabber, State::Pressed, knob(CYAN))
            .with_box(Piece::Grabber, State::Disabled, knob(faint))
    });
    change("Slider", &|style| {
        style
            .with_box(Piece::Track, State::Normal, dark.clone())
            .with_box(Piece::Fill, State::Normal, lit.clone())
            .with_box(Piece::Fill, State::Disabled, dull.clone())
            .with_box(Piece::Grabber, State::Normal, knob(STEEL))
            .with_box(Piece::Grabber, State::Hover, knob(TEXT))
            .with_box(Piece::Grabber, State::Pressed, knob(CYAN))
            .with_box(Piece::Grabber, State::Disabled, knob(faint))
            .with_box(Piece::Grabber, State::Focus, boxed(none, CYAN, 0.0, zero))
    });

    let field = Sides::symmetric(9.0, 5.0);
    for name in ["LineEdit", "SpinBox"] {
        change(name, &|style| {
            style
                .body(State::Normal, boxed(DEEP, LINE, 4.0, field))
                .body(State::Hover, boxed(DEEP, STEEL, 4.0, field))
                .body(State::Focus, boxed(none, CYAN, 4.0, zero))
        });
    }
    let opaque = PANEL.with_alpha(250);
    change("Dialog", &|style| {
        style.body(State::Normal, boxed(opaque, CYAN, 13.0, Sides::all(20.0)))
    });
    change("Notice", &|style| {
        style.body(
            State::Normal,
            boxed(PANEL, LINE, 6.0, Sides::symmetric(14.0, 7.0)),
        )
    });
    let row = Sides::symmetric(9.0, 4.0);
    change("Menu", &|style| {
        style
            .body(State::Normal, boxed(opaque, LINE, 7.0, Sides::all(5.0)))
            .with_box(Piece::Row, State::Hover, boxed(HOVER, CYAN, 4.0, row))
            .with_box(Piece::Mark, State::Normal, dark.clone())
            .with_box(Piece::MarkOn, State::Normal, lit.clone())
            .color(Piece::MarkOn, State::Normal, CYAN)
    });
    change("Separator", &|style| {
        style.with_box(Piece::Separator, State::Normal, knob(LINE.with_alpha(120)))
    });
    // The bars of what can be scrolled.
    let base = theme.base_mut();
    *base = std::mem::take(base)
        .color(Piece::Hint, State::Normal, DIM)
        .color(Piece::Selection, State::Normal, CYAN.with_alpha(80))
        .color(Piece::Caret, State::Normal, CYAN)
        .with_box(Piece::Track, State::Normal, knob(DEEP))
        .with_box(Piece::Grabber, State::Normal, knob(LINE))
        .with_box(Piece::Grabber, State::Hover, knob(STEEL))
        .with_box(Piece::Grabber, State::Pressed, knob(CYAN))
        .metric(Metric::Bar, 7.0);
}
