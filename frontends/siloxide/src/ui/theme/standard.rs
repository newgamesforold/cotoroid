// SPDX-License-Identifier: GPL-3.0-or-later
//! How the engine's own widgets look, such as the switches of the settings, dialogs and notices, so that they belong
//! to the rest.

use siloxide::canvas::Sides;
use siloxide::prelude::*;
use siloxide::ui::{Metric, Piece, State, Style, StyleBox};

use super::{Palette, ROUND, SIZE, THICK, boxed, pressable, primary, ring};

/// Change styles that the theme has already, and keep what is not named here.
pub fn dress(theme: &mut Theme, palette: &Palette) {
    let none = Color::TRANSPARENT;
    let zero = Sides::all(0.0);
    let mut change = |name: &str, by: &dyn Fn(Style) -> Style| {
        let style = theme.style_mut(name);
        *style = by(std::mem::take(style));
    };
    let pad = Sides::symmetric(SIZE, SIZE * 0.4);
    change("Button", &|style| {
        pressable(style, palette, [palette.cell, palette.line], ROUND, pad)
    });
    change("Accent", &|style| primary(style, palette, ROUND, pad));

    let faint = palette.line.with_alpha(100);
    let dark = boxed(palette.key, palette.line, ROUND, zero);
    let over = boxed(palette.over, palette.line, ROUND, zero);
    let lit = boxed(palette.highlight, none, ROUND, zero);
    let dull = boxed(palette.key, faint, ROUND, zero);
    let focus = ring(palette.highlight, THICK, ROUND, zero);
    for name in ["CheckBox", "Radio", "Switch"] {
        change(name, &|style| {
            let loose = StyleBox::empty(Sides::symmetric(SIZE * 0.2, SIZE * 0.2));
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
                .body(State::Focus, focus.clone())
                .with_box(Piece::Mark, State::Normal, dark.clone())
                .with_box(Piece::Mark, State::Hover, over.clone())
                .with_box(Piece::Mark, State::Disabled, dull.clone())
                .with_box(Piece::MarkOn, State::Normal, lit.clone())
                .with_box(Piece::MarkOn, State::Hover, lit.clone())
                .with_box(Piece::MarkOn, State::Disabled, dull.clone())
                .color(Piece::MarkOn, State::Normal, palette.on_highlight)
        });
    }
    let knob = |color| boxed(color, none, ROUND, zero);
    change("Switch", &|style| {
        style
            .with_box(Piece::Track, State::Normal, dark.clone())
            .with_box(Piece::Track, State::Hover, over.clone())
            .with_box(Piece::Track, State::Disabled, dull.clone())
            .with_box(Piece::Fill, State::Normal, lit.clone())
            .with_box(Piece::Fill, State::Hover, lit.clone())
            .with_box(Piece::Fill, State::Disabled, dull.clone())
            .with_box(Piece::Grabber, State::Normal, knob(palette.text_2))
            .with_box(Piece::Grabber, State::Hover, knob(palette.text))
            .with_box(Piece::Grabber, State::Pressed, knob(palette.text))
            .with_box(Piece::Grabber, State::Disabled, knob(palette.dimmed()))
    });
    change("Slider", &|style| {
        style
            .with_box(Piece::Track, State::Normal, dark.clone())
            .with_box(Piece::Fill, State::Normal, knob(palette.label))
            .with_box(Piece::Fill, State::Disabled, dull.clone())
            .with_box(Piece::Grabber, State::Normal, knob(palette.text_2))
            .with_box(Piece::Grabber, State::Hover, knob(palette.text))
            .with_box(Piece::Grabber, State::Pressed, knob(palette.text))
            .with_box(Piece::Grabber, State::Disabled, knob(palette.dimmed()))
            .with_box(Piece::Grabber, State::Focus, focus.clone())
    });

    let field = Sides::symmetric(SIZE * 0.8, SIZE * 0.4);
    for name in ["LineEdit", "SpinBox", "TextEdit"] {
        change(name, &|style| {
            style
                .body(
                    State::Normal,
                    boxed(palette.key, palette.line, ROUND, field),
                )
                .body(
                    State::Hover,
                    boxed(palette.over, palette.line, ROUND, field),
                )
                .body(State::Focus, focus.clone())
                .color(Piece::Placeholder, State::Normal, palette.label)
        });
    }
    let opaque = palette.hud.with_alpha(250);
    change("Dialog", &|style| {
        let margin = Sides::all(SIZE * 1.4);
        style.body(State::Normal, boxed(opaque, palette.line, SIZE, margin))
    });
    change("Notice", &|style| {
        let margin = Sides::symmetric(SIZE, SIZE * 0.5);
        style.body(
            State::Normal,
            boxed(palette.hud, palette.line, ROUND, margin),
        )
    });
    let row = Sides::symmetric(SIZE * 0.7, SIZE * 0.35);
    change("Menu", &|style| {
        let margin = Sides::all(SIZE * 0.4);
        style
            .body(State::Normal, boxed(opaque, palette.line, ROUND, margin))
            .with_box(Piece::Row, State::Normal, StyleBox::empty(row))
            .with_box(
                Piece::Row,
                State::Hover,
                boxed(palette.chosen, palette.highlight, ROUND, row),
            )
            .with_box(Piece::Mark, State::Normal, dark.clone())
            .with_box(Piece::MarkOn, State::Normal, lit.clone())
            .color(Piece::MarkOn, State::Normal, palette.on_highlight)
            .color(Piece::Title, State::Normal, palette.label)
    });
    change("Separator", &|style| {
        style.with_box(Piece::Separator, State::Normal, knob(faint))
    });
    // The bars of what can be scrolled.
    let base = theme.base_mut();
    *base = std::mem::take(base)
        .color(Piece::Hint, State::Normal, palette.text_2)
        .color(
            Piece::Selection,
            State::Normal,
            palette.line.with_alpha(110),
        )
        .color(Piece::Caret, State::Normal, palette.highlight)
        .with_box(Piece::Track, State::Normal, knob(palette.key))
        .with_box(Piece::Grabber, State::Normal, knob(palette.line))
        .with_box(Piece::Grabber, State::Hover, knob(palette.label))
        .with_box(Piece::Grabber, State::Pressed, knob(palette.text))
        .metric(Metric::Bar, SIZE * 0.5);
}
