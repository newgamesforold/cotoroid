// SPDX-License-Identifier: GPL-3.0-or-later
//! How the interface looks: the colours, letters and boxes with cut corners of `specs/ui-design-language.md`.
//! No picture of the game is used for it; everything is drawn.

use siloxide::canvas::{BoxStyle, Canvas, Corners, FontId, Fonts, Rect, Sides};
use siloxide::prelude::*;
use siloxide::ui::{Cue, Metric, Piece, State, Style, StyleBox};

use crate::sound::interface;

mod standard;

pub const PANEL: Color = Color::rgba(8, 17, 28, 219);
pub const DEEP: Color = Color::rgba(5, 10, 19, 235);
pub const LINE: Color = Color::rgb(51, 107, 148);
pub const CYAN: Color = Color::rgb(102, 219, 255);
pub const STEEL: Color = Color::rgb(128, 163, 194);
pub const GOLD: Color = Color::rgb(255, 204, 92);
pub const TEXT: Color = Color::rgb(224, 240, 255);
pub const DIM: Color = Color::rgb(128, 156, 184);
pub const GOOD: Color = Color::rgb(128, 255, 179);
pub const WARN: Color = Color::rgb(255, 184, 77);
pub const ERROR: Color = Color::rgb(255, 122, 107);
pub const HP: Color = Color::rgb(115, 230, 140);
pub const FP: Color = Color::rgb(102, 179, 255);
pub const CHOSEN: Color = Color::rgba(51, 38, 10, 235);
pub const HOVER: Color = Color::rgba(15, 36, 56, 242);
pub const REST: Color = Color::rgba(10, 23, 38, 230);
const PRIMARY: Color = Color::rgba(20, 69, 97, 240);

/// The size of ordinary letters, in units of the interface.
pub const SIZE: f32 = 15.0;
/// How high the window is, in units of the interface, whatever its size in pixels.
pub const HEIGHT: f32 = 54.0 * SIZE;

/// How wide a window of the usual shape is.
pub const WIDTH: f32 = HEIGHT * 16.0 / 9.0;

/// A colour between two others. The first alone at 0.
#[must_use]
pub fn between(from: Color, to: Color, share: f32) -> Color {
    let part = |from: u8, to: u8| {
        let (from, to) = (f32::from(from), f32::from(to));
        (from + (to - from) * share.clamp(0.0, 1.0)).round() as u8
    };
    Color::rgba(
        part(from.r, to.r),
        part(from.g, to.g),
        part(from.b, to.b),
        part(from.a, to.a),
    )
}

/// A box of which the top left and the bottom right corners are cut off.
#[must_use]
pub fn box_style(by: f32, fill: Color, line: Color) -> BoxStyle {
    let mut style = BoxStyle::new(fill).with_cut(by);
    style.radius = Corners {
        top_left: by,
        bottom_right: by,
        ..Corners::all(0.0)
    };
    if line.a > 0 {
        style = style.with_border(1.0, line);
    }
    style
}

/// Draw a box with cut corners.
pub fn draw_box(canvas: &mut Canvas, rect: Rect, by: f32, fill: Color, line: Color) {
    canvas.styled_box(rect, &box_style(by, fill, line));
}

fn boxed(fill: Color, line: Color, by: f32, margin: Sides<f32>) -> StyleBox {
    StyleBox::flat(box_style(by, fill, line), margin)
}

/// The looks of a large frame with another colour inside.
#[must_use]
pub fn frame(fill: Color) -> Style {
    Style::default().body(State::Normal, boxed(fill, LINE, 13.0, Sides::all(16.0)))
}

fn bar(color: Color) -> Style {
    let zero = Sides::all(0.0);
    Style::of("Progress")
        .with_box(
            Piece::Track,
            State::Normal,
            boxed(DEEP, Color::TRANSPARENT, 0.0, zero),
        )
        .with_box(
            Piece::Fill,
            State::Normal,
            boxed(color, Color::TRANSPARENT, 0.0, zero),
        )
}

/// The theme, and the fonts for it.
pub fn theme(fonts: &mut Fonts) -> Result<Theme, BoxError> {
    let mut add = |bytes: &[u8]| -> Result<FontId, BoxError> { Ok(fonts.add(bytes.to_vec())?) };
    let font = add(include_bytes!("../../../godot/fonts/Saira.ttf"))?;
    let italic = add(include_bytes!("../../../godot/fonts/SairaItalic.ttf"))?;
    let mono = add(include_bytes!("../../../godot/fonts/JetBrainsMono.ttf"))?;
    let (medium, bold) = (
        fonts.with_weight(font, 600.0),
        fonts.with_weight(font, 700.0),
    );

    let none = Color::TRANSPARENT;
    let mut theme = Theme::plain(fonts, font, SIZE);
    let base = std::mem::take(theme.base_mut());
    *theme.base_mut() = base.text(TEXT).bold_font(bold).italic_font(italic).color(
        Piece::Text,
        State::Disabled,
        DIM.with_alpha(150),
    );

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

    let pad = Sides::symmetric(14.0, 6.0);
    let button = Style::of("Button")
        .font(medium)
        .text(TEXT)
        .color(Piece::Text, State::Hover, Color::WHITE)
        .color(Piece::Text, State::Pressed, GOLD)
        .color(Piece::Text, State::Disabled, DIM.with_alpha(150))
        .body(State::Normal, boxed(REST, LINE, 7.0, pad))
        .body(State::Hover, boxed(HOVER, CYAN, 7.0, pad))
        .body(State::Pressed, boxed(CHOSEN, GOLD, 7.0, pad))
        .body(State::HoverPressed, boxed(CHOSEN, GOLD, 7.0, pad))
        .body(
            State::Disabled,
            boxed(REST.with_alpha(120), LINE.with_alpha(90), 7.0, pad),
        )
        .body(State::Focus, boxed(none, CYAN, 7.0, pad));
    theme.set("Choice", button.clone());
    theme.set(
        "Primary",
        Style::of("Choice")
            .body(State::Normal, boxed(PRIMARY, CYAN, 7.0, pad))
            .body(State::Hover, boxed(PRIMARY.shaded(1.4), CYAN, 7.0, pad)),
    );
    // An entry of a list: a line of its own is only drawn once it matters. It cannot have the name of a container, since
    // that would look the same.
    let slim = Sides::symmetric(10.0, 4.0);
    theme.set(
        "Line",
        Style::of("Choice")
            .font(font)
            .body(State::Normal, boxed(REST.with_alpha(110), none, 5.0, slim))
            .body(State::Hover, boxed(HOVER, LINE, 5.0, slim))
            .body(State::Pressed, boxed(CHOSEN, GOLD, 5.0, slim))
            .body(State::HoverPressed, boxed(CHOSEN, GOLD, 5.0, slim))
            .body(State::Disabled, boxed(REST.with_alpha(60), none, 5.0, slim))
            .body(State::Focus, boxed(none, CYAN, 5.0, slim)),
    );
    // Until everything uses the new name.
    theme.set("Row", Style::of("Entry"));
    // What draws itself and only wants the sounds and the keys of a button.
    let nothing = || boxed(none, none, 0.0, Sides::all(0.0));
    let bare = [
        State::Normal,
        State::Hover,
        State::Pressed,
        State::HoverPressed,
        State::Disabled,
        State::Focus,
    ];
    let bare = bare.into_iter().fold(Style::of("Choice"), |style, state| {
        style.body(state, nothing())
    });
    theme.set("Bare", bare);
    let tight = Sides::all(3.0);
    theme.set(
        "Slot",
        Style::of("Choice")
            .size(SIZE * 0.8)
            .body(State::Normal, boxed(REST, LINE, 5.0, tight))
            .body(State::Hover, boxed(HOVER, CYAN, 5.0, tight))
            .body(State::Pressed, boxed(CHOSEN, GOLD, 5.0, tight))
            .body(
                State::Disabled,
                boxed(REST.with_alpha(110), LINE.with_alpha(70), 5.0, tight),
            ),
    );

    // What opens over the world and the pages.
    let entry = Sides::symmetric(10.0, 5.0);
    let menu = theme
        .get("Menu")
        .cloned()
        .unwrap_or_default()
        .body(
            State::Normal,
            boxed(PANEL.with_alpha(250), LINE, 9.0, Sides::all(6.0)),
        )
        .with_box(Piece::Row, State::Normal, StyleBox::empty(entry))
        .with_box(Piece::Row, State::Hover, boxed(HOVER, CYAN, 4.0, entry))
        .color(Piece::Title, State::Normal, GOLD);
    theme.set("Menu", menu);
    let field = Sides::symmetric(10.0, 6.0);
    let edit = theme
        .get("LineEdit")
        .cloned()
        .unwrap_or_default()
        .body(State::Normal, boxed(DEEP, LINE, 5.0, field))
        .body(State::Hover, boxed(DEEP, CYAN, 5.0, field))
        .body(State::Focus, boxed(none, CYAN, 5.0, field));
    theme.set("LineEdit", edit);

    // What draws itself.
    let mut bare = Style::of("Button").font(medium).text(TEXT);
    for state in [
        State::Normal,
        State::Hover,
        State::Pressed,
        State::HoverPressed,
        State::Disabled,
        State::Focus,
    ] {
        bare = bare.body(state, StyleBox::empty(Sides::all(0.0)));
    }
    theme.set("Bare", bare);
    let small = Sides::symmetric(SIZE * 0.45, SIZE * 0.2);
    theme.set(
        "SmallButton",
        Style::of("Choice")
            .size((SIZE * 0.8).round())
            .body(State::Normal, boxed(REST, LINE, 5.0, small))
            .body(State::Hover, boxed(HOVER, CYAN, 5.0, small))
            .body(State::Pressed, boxed(CHOSEN, GOLD, 5.0, small)),
    );

    let framed = |fill, line, margin| {
        Style::of("Panel").body(State::Normal, boxed(fill, line, 13.0, Sides::all(margin)))
    };
    theme.set("Frame", framed(PANEL, LINE, 16.0));
    theme.set("Table2", framed(DEEP, LINE, 14.0));
    theme.set("TableOn", framed(DEEP, CYAN, 14.0));
    theme.set("SkyFrame", framed(none, LINE, 16.0));
    theme.set("Card", framed(DEEP, LINE.with_alpha(120), 12.0));
    theme.set("Badge", framed(DEEP, LINE, 2.0));
    theme.set(
        "Entry",
        framed(REST.with_alpha(110), Color::TRANSPARENT, 4.0),
    );
    theme.set("Chosen", framed(CHOSEN, GOLD, 4.0));
    // What is suggested, or chosen, among cards.
    theme.set("ChosenCard", framed(DEEP, GOLD, 12.0));
    theme.set("Well", framed(DEEP, LINE, 5.0));
    theme.set("Small", framed(PANEL, LINE.with_alpha(150), 8.0));
    // A line of text over the world, a box that a slot opens, and what is told about something the mouse rests on.
    let padded = |cut: f32, pad: f32, fill, line| {
        let pad = Sides::all(pad * SIZE);
        Style::of("Panel").body(State::Normal, boxed(fill, line, cut * SIZE, pad))
    };
    theme.set("Chip", padded(0.45, 0.5, DEEP, LINE));
    theme.set("Hud", padded(0.45, 0.6, DEEP, LINE));
    theme.set("Fold", padded(0.45, 0.25, DEEP, LINE));
    theme.set("Tip", padded(0.5, 0.8, PANEL.with_alpha(247), CYAN));
    theme.set("Tooltip", padded(0.5, 0.8, PANEL.with_alpha(247), CYAN));
    theme.set("Alarm", framed(DEEP, ERROR, 24.0));
    theme.set("Terminal", framed(DEEP, LINE, 21.0));

    let words =
        |size: f32, color: Color| Style::of("Label").size((SIZE * size).round()).text(color);
    theme.set(
        "Heading",
        words(1.9, TEXT).font(medium).metric(Metric::GlyphGap, 3.0),
    );
    theme.set("Name", words(1.4, GOLD).font(bold));
    theme.set("Value", words(1.8, TEXT).font(bold));
    theme.set(
        "Section",
        words(0.87, CYAN).font(medium).metric(Metric::GlyphGap, 1.5),
    );
    theme.set("Faint", words(0.85, DIM));
    theme.set("GoldStrong", words(1.0, GOLD).font(bold));
    theme.set("HudReason", words(0.75, TEXT).font(medium));
    theme.set("Strong", words(1.0, TEXT).font(medium));
    // Over the world: who is in the party, and what the leader does.
    theme.set("HudName", words(0.95, TEXT).font(medium));
    theme.set("HudNumber", words(0.8, HP).font(medium));
    theme.set("HudSmall", words(0.75, DIM).font(medium));
    theme.set("HudTiny", words(0.7, CYAN).font(medium));
    theme.set("HudCaption", words(0.58, TEXT).font(medium));
    theme.set("HudKey", words(0.6, TEXT).font(bold));
    theme.set("HudOdds", words(0.9, CYAN).font(medium));
    theme.set("TipTitle", words(0.95, GOLD).font(bold));
    theme.set(
        "TipKind",
        words(0.7, CYAN).font(medium).metric(Metric::GlyphGap, 1.0),
    );
    theme.set("TipText", words(0.95, Color::rgb(200, 216, 232)));
    theme.set("TipNote", words(0.95, WARN));
    theme.set(
        "Caption",
        words(0.7, STEEL).font(medium).metric(Metric::GlyphGap, 1.0),
    );
    theme.set("Spoken", words(1.05, TEXT).font(italic));
    theme.set("Good", words(1.0, GOOD));
    theme.set("Warning", words(1.0, WARN));
    theme.set("Error", words(1.0, ERROR));
    theme.set("Gold", words(1.0, GOLD));
    theme.set("SmallError", words(0.85, ERROR));
    theme.set("SmallGold", words(0.85, GOLD));
    theme.set("SettingHelp", words(0.85, DIM));
    theme.set("SettingWarning", words(0.85, WARN));
    theme.set(
        "TitleLogo",
        words(2.6, CYAN).font(bold).metric(Metric::GlyphGap, 4.0),
    );
    // The boxes and colours are those of the game whose title it is.
    theme.set(
        "TitleItem",
        Style::of("Button")
            .font(bold)
            .size((SIZE * 1.4).round())
            .metric(Metric::GlyphGap, 1.5),
    );
    theme.set("Mono", words(1.0, CYAN).font(mono));
    theme.set("HealthBar", bar(HP));
    theme.set("ForceBar", bar(FP));
    theme.set("LoadBar", bar(CYAN));
    standard::dress(&mut theme);
    Ok(theme)
}
