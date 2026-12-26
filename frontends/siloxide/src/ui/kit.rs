// SPDX-License-Identifier: GPL-3.0-or-later
//! Small things of which the screens are made: bars, caps for keys, chips and tiles. The sizes are those of `ui_kit.gd`
//! and `ui_tile.gd`.

use siloxide::canvas::{FontId, TextLayout, TextStyle};
use siloxide::prelude::*;
use siloxide::ui::Metric;

use super::icons;
use super::theme::{self, CYAN, DEEP, DIM, GOLD, HOVER, LINE, SIZE, STEEL, TEXT, draw_box};

/// So many heights of the ordinary letters.
#[must_use]
pub fn u(units: f32) -> f32 {
    units * SIZE
}

/// The letters of a style of labels.
#[must_use]
pub fn letters(painter: &Painter<'_>, style: &str) -> TextStyle {
    let style = painter.named_style("Label", Some(style));
    let mut letters = style.text_style(Piece::Text, State::Normal);
    letters.glyph_spacing = style.metric(Metric::GlyphGap, 0.0);
    letters
}

/// Text in one line, laid out to see how wide it is.
pub fn lay(painter: &mut Painter<'_>, text: &str, style: TextStyle) -> TextLayout {
    painter.fonts.layout(
        &[siloxide::canvas::Span::new(text, style)],
        &Default::default(),
    )
}

/// As much of a text as fits in this width, with "…" for the rest.
#[must_use]
pub fn fit(painter: &mut Painter<'_>, text: &str, style: TextStyle, width: f32) -> String {
    if lay(painter, text, style).size().x <= width {
        return text.to_owned();
    }
    let mut kept = text.to_owned();
    while kept.pop().is_some() {
        let shorter = format!("{}…", kept.trim_end());
        if lay(painter, &shorter, style).size().x <= width {
            return shorter;
        }
    }
    String::new()
}

/// Text in one line within a box, cut where it does not fit.
pub fn write(painter: &mut Painter<'_>, room: Rect, text: &str, style: TextStyle, align: Align) {
    let text = fit(painter, text, style, room.size().x);
    painter.text_in(room, &text, style, align);
}

/// The cap of a key, with its top left at `at`.
pub fn key_cap(painter: &mut Painter<'_>, at: Vec2, key: &str) {
    if key.is_empty() {
        return;
    }
    let style = letters(painter, "HudKey");
    let width = lay(painter, key, style).size().x;
    let size = Vec2::new((width + SIZE * 0.4).max(SIZE * 0.95), SIZE * 0.95);
    let room = Rect {
        min: at,
        max: at + size,
    };
    painter.canvas.fill_rect(room, Color::rgba(5, 10, 19, 217));
    painter.canvas.stroke_rect(room, 1.0, STEEL.with_alpha(180));
    painter.text_in(room, key, style, Align::Center);
}

/// A thin bar for how much is left of something.
#[must_use]
pub fn meter(share: f32, color: Color, height: f32) -> Element<Plain> {
    let share = share.clamp(0.0, 1.0);
    plain()
        .min_height(height)
        .expand_x()
        .untouchable()
        .draw(move |_, _, painter| {
            let room = painter.rect();
            painter.canvas.fill_rect(room, Color::rgba(0, 0, 0, 179));
            let mut full = room;
            full.max.x = room.min.x + room.size().x * share;
            if share > 0.0 {
                painter.canvas.fill_rect(full, color);
            }
        })
}

/// Words in another colour. A tint would only take away from the colour they have.
pub trait Ink {
    #[must_use]
    fn ink(self, color: Color) -> Self;
}

impl Ink for Element<Label> {
    fn ink(self, color: Color) -> Self {
        self.look(Style::default().text(color))
    }
}

/// A large number with what it is below.
#[must_use]
pub fn stat(value: &str, name: &str, color: Color) -> Element<Column> {
    column()
        .expand_x()
        .child(label(value).style("Name").ink(color))
        .child(label(name).uppercase().style("Caption"))
}

/// How much one has of what one can have.
#[must_use]
pub fn share(now: i32, most: i32) -> f32 {
    if most > 0 {
        (now as f32 / most as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A framed line of text over the world.
#[must_use]
pub fn chip(text: &str, style: &str) -> Element<Panel> {
    panel()
        .style("Chip")
        .untouchable()
        .child(label(text).style(style))
}

/// Something that can be put on, used or chosen, drawn as a tile.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tile {
    /// What it is called for those who cannot see it.
    pub name: String,
    pub icon: Option<String>,
    /// Small letters at the top.
    pub caption: String,
    /// The number in the corner, or nothing.
    pub badge: String,
    pub is_on: bool,
    /// What is chosen elsewhere can go here.
    pub is_lit: bool,
    pub is_disabled: bool,
    /// The outline of a kind of thing, shown while there is none.
    pub glyph: Option<&'static str>,
}

/// Which font big letters have. The theme has it with the style of names.
fn big(painter: &Painter<'_>) -> FontId {
    letters(painter, "Name").font
}

impl Tile {
    #[must_use]
    pub fn element(&self, tree: &Tree, side: f32) -> Element<ButtonBox> {
        let tile = self.clone();
        let picture = icons::icon(tree, tile.icon.as_deref(), side * 0.68);
        let has_picture = picture.is_some();
        let initial = tile.name.chars().next().filter(|_| tile.glyph.is_none());
        let content = center().min_size(side, side).untouchable();
        let content = match picture {
            Some(picture) => content.child(picture),
            None => content,
        };
        button_box(content)
            .style("Bare")
            .name(&tile.name)
            .label(&tile.name)
            .disabled(tile.is_disabled)
            .draw(move |_, _, painter| {
                let is_hot = (painter.is_hovered() || painter.is_focused()) && !tile.is_disabled;
                let room = painter.rect();
                let (fill, line) = match (tile.is_on, is_hot) {
                    (true, _) => (theme::CHOSEN, GOLD),
                    (false, true) => (HOVER, CYAN),
                    (false, false) if tile.is_lit => (DEEP, GOLD),
                    (false, false) => (DEEP, LINE),
                };
                draw_box(painter.canvas, room, SIZE * 0.53, fill, line);
                if tile.is_lit && !tile.is_on {
                    corner_ticks(painter.canvas, room);
                }
                if !has_picture {
                    let color = if tile.is_on { GOLD } else { STEEL };
                    if let Some(glyph) = tile.glyph {
                        let side = room.size().min_element() * 0.6;
                        let place = Rect::from_center(room.center(), Vec2::splat(side));
                        super::glyphs::draw(painter.canvas, glyph, place, color);
                    } else if let Some(initial) = initial {
                        let mut style = letters(painter, "Name");
                        style.font = big(painter);
                        style.size = room.size().y * 0.4;
                        style.color = if tile.is_on { GOLD } else { CYAN };
                        painter.text_in(room, &initial.to_string(), style, Align::Center);
                    }
                }
                if !tile.caption.is_empty() {
                    let mut style = letters(painter, "Caption");
                    style.color = STEEL.with_alpha(if is_hot { 242 } else { 140 });
                    let line = Rect {
                        min: room.min + Vec2::new(SIZE * 0.47, SIZE * 0.1),
                        max: Vec2::new(room.max.x - SIZE * 0.2, room.min.y + SIZE),
                    };
                    write(
                        painter,
                        line,
                        &tile.caption.to_uppercase(),
                        style,
                        Align::Start,
                    );
                }
                if !tile.badge.is_empty() {
                    badge(painter, room, &tile.badge);
                }
                if tile.is_disabled {
                    painter.canvas.fill_rect(room, Color::rgba(5, 10, 19, 148));
                }
            })
    }
}

/// What is in a hand: its number, its picture and its name beside each other.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WideTile {
    /// The large number.
    pub number: String,
    pub caption: String,
    /// Nothing for an empty place.
    pub name: Option<String>,
    pub below: String,
    pub icon: Option<String>,
    /// The outline that is shown while there is no picture.
    pub glyph: &'static str,
}

impl WideTile {
    #[must_use]
    pub fn element(&self, tree: &Tree, height: f32) -> Element<ButtonBox> {
        let tile = self.clone();
        let pad = u(0.53);
        let head = height * 0.78;
        let side = height - pad * 2.0 - u(0.4);
        let at = Vec2::new(pad + head + u(0.8), pad + u(0.4));
        let picture = icons::icon(tree, tile.icon.as_deref(), side * 0.84);
        let has_picture = picture.is_some();
        let mut content = plain().min_height(height).untouchable();
        if let Some(picture) = picture {
            let corner = at + Vec2::splat(side * 0.08);
            content = content.child(picture.at(corner.x, corner.y, side * 0.84, side * 0.84));
        }
        button_box(content)
            .style("Bare")
            .name(&tile.caption)
            .label(&format!(
                "{}: {}",
                tile.caption,
                tile.name.as_deref().unwrap_or("Empty")
            ))
            .min_height(height)
            .expand_x()
            .draw(move |_, _, painter| {
                let is_hot = painter.is_hovered() || painter.is_focused();
                let room = painter.rect();
                let (fill, line) = if is_hot { (HOVER, CYAN) } else { (DEEP, LINE) };
                draw_box(painter.canvas, room, u(0.53), fill, line);
                let top = room.min.y + pad + u(0.53);
                if tile.number.is_empty() {
                    let y = top + (room.max.y - pad - top) * 0.55;
                    let x = room.min.x + pad;
                    painter.canvas.line(
                        Vec2::new(x + head * 0.25, y),
                        Vec2::new(x + head * 0.75, y),
                        2.0,
                        STEEL.with_alpha(77),
                    );
                } else {
                    let place = Rect {
                        min: Vec2::new(room.min.x + pad, top),
                        max: Vec2::new(room.min.x + pad + head, room.max.y - pad),
                    };
                    let mut style = letters(painter, "Name");
                    style.size = place.size().y * 0.6;
                    // As large as it can be, so that a long number is not cut.
                    let wide = lay(painter, &tile.number, style).size().x;
                    style.size *= (place.size().x / wide.max(1.0)).min(1.0);
                    painter.text_in(place, &tile.number, style, Align::Center);
                }
                let x = room.min.x + pad + head + u(0.27);
                painter.canvas.line(
                    Vec2::new(x, top),
                    Vec2::new(x, room.max.y - pad),
                    1.0,
                    LINE.with_alpha(153),
                );
                if !has_picture {
                    let min = room.min + at + Vec2::splat(side * 0.16);
                    let place = Rect {
                        min,
                        max: min + Vec2::splat(side * 0.68),
                    };
                    let faint = if tile.name.is_some() { 230 } else { 115 };
                    super::glyphs::draw(painter.canvas, tile.glyph, place, STEEL.with_alpha(faint));
                }
                let left = room.min.x + at.x + side + u(0.67);
                let line = |middle: f32| Rect {
                    min: Vec2::new(left, middle - u(0.7)),
                    max: Vec2::new(room.max.x - u(0.67), middle + u(0.7)),
                };
                let mut style = letters(painter, "Caption");
                style.color = STEEL.with_alpha(if is_hot { 255 } else { 179 });
                write(
                    painter,
                    line(room.min.y + u(1.1)),
                    &tile.caption.to_uppercase(),
                    style,
                    Align::Start,
                );
                let mut style = letters(painter, "Strong");
                let middle = room.min.y + height * 0.56 - u(0.35);
                if tile.name.is_none() {
                    style.color = DIM.with_alpha(179);
                }
                let name = tile.name.as_deref().unwrap_or("Empty");
                write(painter, line(middle), name, style, Align::Start);
                let mut style = letters(painter, "Faint");
                style.color = DIM.with_alpha(242);
                write(
                    painter,
                    line(middle + u(1.25)),
                    &tile.below,
                    style,
                    Align::Start,
                );
            })
    }
}

/// Marks at two corners of a place that something can go to.
fn corner_ticks(canvas: &mut Canvas, room: Rect) {
    let (long, off) = (SIZE * 0.47, SIZE * 0.4);
    let top = Vec2::new(room.max.x - 1.0, room.min.y + off);
    canvas.line(top, top + Vec2::Y * long, 2.0, GOLD);
    let bottom = Vec2::new(room.min.x + off, room.max.y - 1.0);
    canvas.line(bottom, bottom + Vec2::X * long, 2.0, GOLD);
}

/// A number in the bottom right corner of a tile.
pub fn badge(painter: &mut Painter<'_>, room: Rect, text: &str) {
    let mut style = letters(painter, "HudKey");
    style.size = SIZE * 0.75;
    style.color = GOLD;
    let width = lay(painter, text, style).size().x + SIZE * 0.4;
    let size = Vec2::new(width, SIZE * 1.05);
    let max = room.max - Vec2::new(SIZE * 0.27, SIZE * 0.2);
    let place = Rect {
        min: max - size,
        max,
    };
    painter.canvas.fill_rect(place, DEEP);
    painter.canvas.stroke_rect(place, 1.0, GOLD);
    painter.text_in(place, text, style, Align::Center);
}

/// How many there are and how often each can still be used, for [`Tile::badge`].
#[must_use]
pub fn badge_text(count: u32, charges: i32) -> String {
    let count = (count > 1).then(|| format!("x{count}"));
    let charges = (charges > 0).then(|| format!("{charges} ch"));
    let parts: Vec<_> = [count, charges].into_iter().flatten().collect();
    parts.join(" ")
}

/// A line of a list: a picture, a name and something small at the right.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub name: String,
    pub icon: Option<String>,
    pub side: String,
    pub is_on: bool,
    pub is_disabled: bool,
}

impl Line {
    #[must_use]
    pub fn element(&self, tree: &Tree, height: f32) -> Element<ButtonBox> {
        let line = self.clone();
        let side = height - SIZE * 0.53;
        let picture = icons::icon(tree, line.icon.as_deref(), side);
        let has_picture = picture.is_some();
        let picture: Child = match picture {
            Some(picture) => picture.into(),
            None => plain().min_size(side, side).untouchable().into(),
        };
        let words = row()
            .gap(SIZE * 0.67)
            .child(picture)
            .child(
                label(&line.name)
                    .style(if line.is_on { "GoldStrong" } else { "Strong" })
                    .ellipsis()
                    .expand_x()
                    .align_y(Align::Center),
            )
            .child(label(&line.side).style("Faint").align_y(Align::Center));
        let words = margin(SIZE * 0.27).untouchable().child(words);
        button_box(words)
            .style("Bare")
            .name(&line.name)
            .label(&line.name)
            .disabled(line.is_disabled)
            .min_height(height)
            .draw(move |_, _, painter| {
                let is_hot = painter.is_hovered() || painter.is_focused();
                let room = painter.rect();
                let fill = match (line.is_on, is_hot) {
                    (true, _) => theme::CHOSEN,
                    (false, true) => HOVER,
                    _ => DEEP.with_alpha(140),
                };
                painter.canvas.fill_rect(room, fill);
                if line.is_on || is_hot {
                    let mut edge = room;
                    edge.max.x = room.min.x + 3.0;
                    let color = if line.is_on { GOLD } else { CYAN };
                    painter.canvas.fill_rect(edge, color);
                }
                if !has_picture {
                    let min = room.min + Vec2::splat(SIZE * 0.27);
                    let place = Rect {
                        min,
                        max: min + Vec2::splat(side),
                    };
                    painter.canvas.fill_rect(place, theme::REST);
                    painter.canvas.stroke_rect(place, 1.0, LINE.with_alpha(204));
                    if let Some(initial) = line.name.chars().next() {
                        let mut style = letters(painter, "Name");
                        style.size = side * 0.5;
                        style.color = if line.is_on { GOLD } else { CYAN };
                        painter.text_in(place, &initial.to_string(), style, Align::Center);
                    }
                }
            })
    }
}

/// The colour of words that matter less, or not.
#[must_use]
pub fn text_color(matters: bool) -> Color {
    if matters { TEXT } else { DIM }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_badge_says_how_many_and_how_often() {
        assert_eq!(badge_text(1, 0), "");
        assert_eq!(badge_text(3, 0), "x3");
        assert_eq!(badge_text(1, 5), "5 ch");
        assert_eq!(badge_text(2, 5), "x2 5 ch");
    }
}
