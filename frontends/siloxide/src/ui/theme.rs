// SPDX-License-Identifier: GPL-3.0-or-later
//! How the interface looks: the colours, letters and boxes of `specs/ui-design-language.md`. Both games have the same shapes in
//! different light. No picture of the game is used for it; everything is drawn.

use std::cell::Cell;
use std::ops::Deref;

use cotoroid_resources::GameId;
use siloxide::canvas::{BoxStyle, Canvas, Corners, FontId, Fonts, Rect, Sides};
use siloxide::prelude::*;
use siloxide::ui::{Cue, Piece, State, Style, StyleBox};

use crate::sound::interface;

mod palette;
mod standard;

pub use palette::Palette;

/// Which game's light the interface has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Light {
    #[default]
    First,
    Second,
}

impl From<GameId> for Light {
    fn from(game: GameId) -> Self {
        match game {
            GameId::K1 => Self::First,
            GameId::K2 => Self::Second,
        }
    }
}

impl Light {
    #[must_use]
    pub fn palette(self) -> &'static Palette {
        match self {
            Self::First => &palette::FIRST,
            Self::Second => &palette::SECOND,
        }
    }
}

thread_local! {
    /// The interface belongs to one thread, and has one light at a time.
    static WORN: Cell<Light> = const { Cell::new(Light::First) };
}

/// The colours of the game that is shown, such as `COLORS.highlight`. What draws reads them each time it does.
#[derive(Debug)]
pub struct Colors;

pub static COLORS: Colors = Colors;

impl Deref for Colors {
    type Target = Palette;

    fn deref(&self) -> &Palette {
        WORN.get().palette()
    }
}

/// The looks of both games. A resource of the tree.
struct Wardrobe([Theme; 2]);

/// Make the looks of both games, and wear those of the first.
pub fn install(tree: &mut Tree, fonts: &mut Fonts) -> Result<(), BoxError> {
    let own = Letters::read(fonts)?;
    let looks = [Light::First, Light::Second].map(|light| theme(fonts, &own, light.palette()));
    WORN.set(Light::First);
    tree.set_theme(looks[0].clone());
    tree.insert_resource(Wardrobe(looks));
    Ok(())
}

/// Have the whole interface look like that of one of the games.
pub fn wear(tree: &mut Tree, light: Light) {
    if WORN.replace(light) == light {
        return;
    }
    let looks = tree.resource::<Wardrobe>();
    if let Some(look) = looks.map(|looks| looks.0[light as usize].clone()) {
        tree.set_theme(look);
    }
}

/// The unit of all sizes, in units of the interface: `u` in the design language.
pub const SIZE: f32 = 15.0;
/// How high the window is, in units of the interface, whatever its size in pixels.
pub const HEIGHT: f32 = 54.0 * SIZE;

/// How wide a window of the usual shape is.
pub const WIDTH: f32 = HEIGHT * 16.0 / 9.0;

/// How thick the outline of anything is, and that of what is chosen or has the focus.
pub const THIN: f32 = 0.1 * SIZE;
pub const THICK: f32 = 0.2 * SIZE;
/// How round the corners of a single control are, and those of a whole group.
pub const ROUND: f32 = 0.27 * SIZE;
pub const BROAD: f32 = 1.5 * SIZE;

/// A box with its corners a little round.
#[must_use]
pub fn box_style(radius: f32, fill: Color, line: Color) -> BoxStyle {
    let mut style = BoxStyle::new(fill);
    style.radius = Corners::all(radius);
    if line.a > 0 {
        style = style.with_border(THIN, line);
    }
    style
}

/// Draw such a box.
pub fn draw_box(canvas: &mut Canvas, rect: Rect, radius: f32, fill: Color, line: Color) {
    canvas.styled_box(rect, &box_style(radius, fill, line));
}

fn boxed(fill: Color, line: Color, radius: f32, margin: Sides<f32>) -> StyleBox {
    StyleBox::flat(box_style(radius, fill, line), margin)
}

/// Nothing but a thick line around it, for what has the focus or is chosen.
fn ring(line: Color, thick: f32, radius: f32, margin: Sides<f32>) -> StyleBox {
    let mut style = BoxStyle::new(Color::TRANSPARENT).with_border(thick, line);
    style.radius = Corners::all(radius);
    StyleBox::flat(style, margin)
}

/// The looks of a large frame with another colour inside.
#[must_use]
pub fn frame(fill: Color) -> Style {
    let margin = Sides::all(SIZE);
    Style::default().body(State::Normal, boxed(fill, COLORS.line, SIZE, margin))
}

fn bar(track: Color, color: Color) -> Style {
    let part = |color| boxed(color, Color::TRANSPARENT, 0.0, Sides::all(0.0));
    Style::of("Progress")
        .with_box(Piece::Track, State::Normal, part(track))
        .with_box(Piece::Fill, State::Normal, part(color))
}

/// The fonts, at the weights that the design language has.
#[derive(Debug, Clone, Copy)]
struct Letters {
    ordinary: FontId,
    medium: FontId,
    strong: FontId,
    bold: FontId,
    italic: FontId,
    mono: FontId,
}

impl Letters {
    fn read(fonts: &mut Fonts) -> Result<Self, BoxError> {
        let mut add = |bytes: &[u8]| -> Result<FontId, BoxError> {
            let font = fonts.add(bytes.to_vec())?;
            // Numbers that stand below each other line up.
            let font = fonts.with_features(font, &[("tnum", 1)]);
            Ok(fonts.with_line_height(font, LINE))
        };
        let upright = add(include_bytes!("../../../godot/fonts/Saira.ttf"))?;
        let italic = add(include_bytes!("../../../godot/fonts/SairaItalic.ttf"))?;
        let mono = add(include_bytes!("../../../godot/fonts/JetBrainsMono.ttf"))?;
        Ok(Self {
            ordinary: fonts.with_weight(upright, 500.0),
            medium: fonts.with_weight(upright, 600.0),
            strong: fonts.with_weight(upright, 650.0),
            bold: fonts.with_weight(upright, 700.0),
            italic: fonts.with_weight(italic, 500.0),
            mono,
        })
    }
}

/// How far the lines of a text are apart, as a share of the size of its letters.
pub const LINE: f32 = 1.3;

const STATES: [State; 6] = [
    State::Normal,
    State::Hover,
    State::Pressed,
    State::HoverPressed,
    State::Disabled,
    State::Focus,
];

/// What draws itself and only wants the sounds and the keys of a button.
fn bare(style: Style) -> Style {
    STATES.into_iter().fold(style, |style, state| {
        style.body(state, StyleBox::empty(Sides::all(0.0)))
    })
}

/// How a button looks: at rest, under the mouse, on, and with the focus.
fn pressable(
    style: Style,
    palette: &Palette,
    [fill, line]: [Color; 2],
    radius: f32,
    pad: Sides<f32>,
) -> Style {
    let mut on = box_style(radius, palette.chosen, Color::TRANSPARENT);
    on = on.with_border(THIN * 1.5, palette.highlight);
    let on = StyleBox::flat(on, pad);
    let faint = |color: Color| color.with_alpha((f32::from(color.a) * 0.5) as u8);
    style
        .text(palette.text)
        .color(Piece::Text, State::Hover, palette.text)
        .color(Piece::Text, State::Pressed, palette.highlight)
        .color(Piece::Text, State::HoverPressed, palette.highlight)
        .color(Piece::Text, State::Disabled, palette.dimmed())
        .color(Piece::Icon, State::Disabled, Color::WHITE.with_alpha(130))
        .body(State::Normal, boxed(fill, line, radius, pad))
        .body(State::Hover, boxed(palette.over, line, radius, pad))
        .body(State::Pressed, on.clone())
        .body(State::HoverPressed, on)
        .body(
            State::Disabled,
            boxed(faint(fill), faint(line), radius, pad),
        )
        .body(State::Focus, ring(palette.highlight, THICK, radius, pad))
}

/// The one button of a view that does what one came for.
fn primary(style: Style, palette: &Palette, radius: f32, pad: Sides<f32>) -> Style {
    let none = Color::TRANSPARENT;
    let on = palette.on_highlight;
    let full = |color| boxed(color, none, radius, pad);
    style
        .text(on)
        .color(Piece::Text, State::Hover, on)
        .color(Piece::Text, State::Pressed, on)
        .color(Piece::Text, State::HoverPressed, on)
        .color(Piece::Text, State::Disabled, palette.dimmed())
        // The key beside the words, which its usual colour would lose on the highlight.
        .color(Piece::Hint, State::Normal, on)
        .color(Piece::Hint, State::Disabled, palette.dimmed())
        .body(State::Normal, full(palette.highlight))
        .body(State::Hover, full(palette.highlight.shaded(1.12)))
        .body(State::Pressed, full(palette.highlight.shaded(0.85)))
        .body(State::HoverPressed, full(palette.highlight.shaded(0.85)))
        .body(
            State::Disabled,
            boxed(palette.cell, palette.line.with_alpha(110), radius, pad),
        )
        .body(State::Focus, ring(palette.text, THICK, radius, pad))
}

/// The theme of one of the games.
fn theme(fonts: &mut Fonts, own: &Letters, palette: &Palette) -> Theme {
    let none = Color::TRANSPARENT;
    let mut theme = Theme::plain(fonts, own.ordinary, SIZE * 1.1);
    let base = std::mem::take(theme.base_mut());
    *theme.base_mut() = base
        .text(palette.text)
        .bold_font(own.bold)
        .italic_font(own.italic)
        .metric(Metric::BarGap, SIZE * 0.6)
        .color(Piece::Text, State::Disabled, palette.dimmed());

    // The game's own sounds, under the names that `sound::interface` gives them.
    for (style, press) in [
        ("Button", interface::CLICK),
        ("CheckBox", interface::CHECK),
        ("Switch", interface::CHECK),
    ] {
        let style = theme.style_mut(style);
        *style = std::mem::take(style)
            .sound(Cue::Hover, interface::HOVER)
            .sound(Cue::Press, press);
    }

    let pad = Sides::symmetric(SIZE, SIZE * 0.45);
    let normal = [palette.cell, palette.line];
    let button = Style::of("Button").font(own.medium);
    theme.set("Choice", pressable(button, palette, normal, ROUND, pad));
    theme.set("Primary", primary(Style::of("Choice"), palette, ROUND, pad));
    // An entry of a list, and one of several to choose from.
    let slim = Sides::symmetric(SIZE * 0.7, SIZE * 0.3);
    theme.set(
        "Line",
        pressable(
            Style::of("Choice").font(own.ordinary),
            palette,
            [palette.cell, none],
            ROUND * 0.7,
            slim,
        ),
    );
    // The pages in the strip at the top.
    let tab = Sides::symmetric(SIZE * 0.95, SIZE * 0.2);
    theme.set(
        "Tab",
        pressable(
            Style::of("Choice").size(SIZE * 1.2).text(palette.label),
            palette,
            [none, none],
            ROUND,
            tab,
        ),
    );
    let narrow = Sides::symmetric(SIZE * 0.4, SIZE * 0.15);
    let title = Style::of("Choice").size(SIZE).text(palette.label);
    theme.set(
        "ColumnTitle",
        bare(title)
            .body(State::Normal, StyleBox::empty(narrow))
            .color(Piece::Text, State::Normal, palette.label)
            .color(Piece::Text, State::Hover, palette.text)
            .body(State::Focus, ring(palette.highlight, THICK, ROUND, narrow)),
    );
    theme.set("Bare", bare(Style::of("Choice")));
    let tight = Sides::all(SIZE * 0.2);
    let slot = Style::of("Choice").size(SIZE);
    theme.set("Slot", pressable(slot, palette, normal, ROUND, tight));
    let small = Sides::symmetric(SIZE * 0.5, SIZE * 0.2);
    let small_button = Style::of("Choice").size(SIZE);
    theme.set(
        "SmallButton",
        pressable(small_button, palette, normal, ROUND, small),
    );

    // A "−" or a "+" in the shape of an arrow.
    let sign = Style::of("Choice").font(own.bold).size(SIZE * 1.3);
    theme.set("Arrow", pressable(sign, palette, normal, 0.0, tight));

    let framed = |fill, line, margin: f32| {
        let margin = Sides::all(margin * SIZE);
        Style::of("Panel").body(State::Normal, boxed(fill, line, ROUND, margin))
    };
    let broad = |fill, margin: f32| {
        let margin = Sides::all(margin * SIZE);
        Style::of("Panel").body(State::Normal, boxed(fill, palette.line, SIZE, margin))
    };
    theme.set("Frame", broad(palette.hud, 1.3));
    // These have the shape of a place on the page, and their content keeps its own distance.
    theme.set("Strip", framed(palette.panel, palette.line, 0.0));
    theme.set("Sheet", framed(palette.panel, palette.line, 0.0));
    let cell = pressable(
        Style::of("Choice"),
        palette,
        [palette.cell, palette.line],
        0.0,
        Sides::all(0.0),
    );
    theme.set("Cell", cell);
    theme.set(
        "MainCell",
        primary(Style::of("Choice"), palette, 0.0, Sides::all(0.0)),
    );
    // A bay that is no part of the page's circle.
    let dark = palette.bay[1];
    theme.set("Bay", framed(dark, palette.line, 0.3));
    theme.set("Pane", framed(palette.panel, palette.line, 1.0));
    theme.set("Card", framed(palette.panel, palette.line, 1.0));
    theme.set("Table2", framed(palette.cell, palette.line, 1.0));
    theme.set("TableOn", framed(palette.cell, palette.highlight, 1.0));
    theme.set("SkyFrame", framed(none, palette.line, 1.0));
    theme.set("Badge", framed(palette.key, palette.line, 0.15));
    theme.set(
        "Field",
        framed(palette.key, palette.line.with_alpha(120), 0.1),
    );
    // One of the places in the party.
    theme.set(
        "Place",
        framed(
            palette.cell.with_alpha(120),
            palette.line.with_alpha(90),
            0.7,
        ),
    );
    theme.set("Entry", framed(palette.cell, none, 0.3));
    theme.set("Chosen", framed(palette.chosen, palette.highlight, 0.3));
    theme.set("ChosenCard", framed(palette.cell, palette.highlight, 0.9));
    theme.set("Well", framed(palette.cell, palette.line, 0.35));
    theme.set("Small", framed(palette.panel, palette.line, 0.55));
    let cap = Sides::symmetric(SIZE * 0.3, SIZE * 0.05);
    theme.set(
        "KeyCap",
        Style::of("Panel").body(State::Normal, boxed(palette.key, palette.line, ROUND, cap)),
    );
    // Over the world.
    theme.set("Chip", framed(palette.hud, palette.line, 0.5));
    theme.set("Hud", framed(palette.hud, palette.line, 0.6));
    theme.set("HudSheet", framed(palette.hud, palette.line, 0.0));
    theme.set("Fold", framed(palette.hud, palette.line, 0.25));
    theme.set(
        "Tip",
        framed(palette.hud.with_alpha(250), palette.line, 0.9),
    );
    theme.set(
        "Tooltip",
        framed(palette.hud.with_alpha(250), palette.line, 0.9),
    );
    theme.set("Alarm", framed(palette.hud, palette.worse, 1.6));
    theme.set("Terminal", framed(palette.hud, palette.line, 1.4));
    let plate = Sides::symmetric(SIZE * 0.7, SIZE * 0.2);
    theme.set(
        "Plate",
        Style::of("Panel").body(State::Normal, boxed(palette.plate, none, ROUND, plate)),
    );

    write(&mut theme, own, palette);
    theme.set("HealthBar", bar(palette.track, palette.vitality));
    theme.set("ForceBar", bar(palette.track, palette.force));
    // The powers round the stick: panels, with the one it points at as every other choice.
    let field = |fill, line| boxed(fill, line, 0.0, Sides::all(0.0));
    let chosen = palette.hud.mix(palette.highlight, 0.3);
    theme.set(
        "Wheel",
        Style::new()
            .size(SIZE)
            .text(palette.text)
            .font(own.medium)
            .metric(Metric::Gap, SIZE * 0.3)
            .color(Piece::Text, State::Hover, palette.text)
            .color(Piece::Hint, State::Normal, palette.text_2)
            .with_box(Piece::Row, State::Normal, field(palette.hud, palette.line))
            .with_box(Piece::Row, State::Pressed, field(chosen, palette.highlight))
            .with_box(
                Piece::Row,
                State::Disabled,
                field(palette.hud, palette.line),
            )
            .with_box(
                Piece::Body,
                State::Normal,
                field(palette.cell, palette.line),
            ),
    );
    theme.set("LoadBar", bar(palette.track, palette.highlight));
    // On the black of the loading screen, in the colour of the display behind the pages.
    theme.set("CoverBar", bar(palette.track_hud, palette.lit[0]));
    standard::dress(&mut theme, palette);
    theme
}

/// The styles of labels.
fn write(theme: &mut Theme, own: &Letters, palette: &Palette) {
    let words = |size: f32, color: Color| Style::of("Label").size(SIZE * size).text(color);
    let (text, second, label) = (palette.text, palette.text_2, palette.label);
    let [person, title, value, line, item, heading, body, small, mark] =
        [3.0, 2.0, 2.0, 1.5, 1.25, 1.2, 1.1, 1.0, 0.9];

    // The roles of the design language.
    theme.set("Person", words(person, text).font(own.strong));
    theme.set("Heading", words(title, text).font(own.strong));
    theme.set("Value", words(value, text).font(own.bold));
    theme.set("Spoken", words(line, text).font(own.ordinary));
    theme.set("Figure", words(1.35, text).font(own.bold));
    theme.set("Row", words(1.35, text).font(own.medium));
    theme.set("Node", words(1.0, text).font(own.medium));
    theme.set("SmallNode", words(0.84, text).font(own.medium));
    theme.set("Item", words(item, text).font(own.medium));
    theme.set("Subheading", words(heading, label).font(own.medium));
    theme.set("Ordinary", words(body, text));
    theme.set("Strong", words(body, text).font(own.medium));
    theme.set("Second", words(body, second));
    theme.set("Faint", words(small, second));
    theme.set("Caption", words(small, label));
    theme.set("Mark", words(mark, text).font(own.medium));

    // The same for particular places.
    theme.set("Name", words(item, text).font(own.medium));
    theme.set(
        "GoldStrong",
        words(body, palette.highlight).font(own.medium),
    );
    theme.set("Gold", words(body, palette.highlight));
    theme.set("SmallGold", words(small, palette.highlight));
    theme.set("Said", words(body, second).font(own.italic));
    theme.set("HudReason", words(small, palette.worse).font(own.medium));
    theme.set("HudName", words(body, text).font(own.medium));
    theme.set("HudNumber", words(small, text).font(own.medium));
    theme.set("HudSmall", words(small, second));
    theme.set("HudTiny", words(mark, label).font(own.medium));
    theme.set("HudCaption", words(mark, text).font(own.medium));
    theme.set("HudKey", words(mark, text).font(own.medium));
    theme.set("HudOdds", words(body, text).font(own.medium));
    theme.set("TipTitle", words(item, text).font(own.medium));
    theme.set("TipKind", words(small, label));
    theme.set("TipText", words(body, second));
    theme.set("TipNote", words(body, palette.worse));
    theme.set("Good", words(body, palette.better));
    theme.set("Warning", words(body, palette.worse));
    theme.set("Error", words(body, palette.worse));
    theme.set("SmallError", words(small, palette.worse));
    theme.set("SmallGood", words(small, palette.better));
    theme.set("SettingHelp", words(small, second));
    theme.set("SettingHeading", words(heading, label).font(own.medium));
    theme.set("SettingSection", words(heading, label).font(own.medium));
    theme.set("SettingWarning", words(small, palette.worse));
    theme.set("TitleLogo", words(2.6, text).font(own.bold));
    theme.set("Mono", words(body, second).font(own.mono));
    // The boxes and colours are those of the game whose title it is.
    theme.set(
        "TitleItem",
        Style::of("Button").font(own.strong).size(SIZE * 1.4),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_are_those_of_the_game_that_is_shown() {
        assert_eq!(COLORS.highlight, Color::rgb(255, 164, 0));
        WORN.set(Light::Second);
        assert_eq!(COLORS.highlight, Color::rgb(255, 224, 92));
        WORN.set(Light::First);
    }
}
