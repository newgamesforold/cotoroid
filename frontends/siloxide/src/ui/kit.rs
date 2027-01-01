// SPDX-License-Identifier: GPL-3.0-or-later
//! Small things of which the screens are made (section 7 of `specs/ui-design-language.md`): bars, caps for keys, tiles, rows and
//! faces. A screen draws none of these itself.

use std::rc::Rc;

use siloxide::canvas::{BoxStyle, Corners, TextLayout, TextStyle};
use siloxide::prelude::*;
use siloxide::ui::Metric;

use super::icons;
use super::theme::{self, COLORS, SIZE, draw_box};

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

/// The cap of a key, with its top left at `at`. Returns how wide it is.
pub fn key_cap(painter: &mut Painter<'_>, at: Vec2, key: &str) -> f32 {
    if key.is_empty() {
        return 0.0;
    }
    let style = letters(painter, "Mark");
    let size = cap_size(painter, key);
    let room = Rect {
        min: at,
        max: at + size,
    };
    draw_box(painter.canvas, room, theme::ROUND, COLORS.key, COLORS.line);
    painter.text_in(room, key, style, Align::Center);
    size.x
}

/// How large the cap of a key is.
pub fn cap_size(painter: &mut Painter<'_>, key: &str) -> Vec2 {
    let style = letters(painter, "Mark");
    let width = lay(painter, key, style).size().x;
    Vec2::new((width + SIZE * 0.6).max(SIZE * 1.3), SIZE * 1.3)
}

/// A key and what it does.
#[must_use]
pub fn key_hint(key: &str, what: &str) -> Element<Row> {
    row()
        .gap(u(0.5))
        .untouchable()
        .child(cap(key))
        .child(label(what).style("Faint").align_y(Align::Center))
}

/// A key or a button by itself.
#[must_use]
pub fn cap(key: &str) -> Element<Panel> {
    panel()
        .style("KeyCap")
        .min_width(u(1.45))
        .align_y(Align::Center)
        .untouchable()
        .child(label(key).style("Mark").text_align(Align::Center))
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
            painter.canvas.fill_rect(room, COLORS.track);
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
        .child(label(name).style("Caption"))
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

impl Tile {
    #[must_use]
    pub fn element(&self, tree: &Tree, side: f32) -> Element<ButtonBox> {
        let tile = self.clone();
        let picture = icons::icon(tree, tile.icon.as_deref(), side * 0.76);
        let has_picture = picture.is_some();
        let initial = tile.name.chars().next().filter(|_| tile.glyph.is_none());
        let mut content = center().min_size(side, side).untouchable();
        if let Some(picture) = picture {
            let faint = Color::WHITE.with_alpha(if tile.is_disabled { 110 } else { 255 });
            content = content.child(picture.tint(faint));
        }
        let looks = Looks {
            // Where something can go is a choice that one has, and is drawn as one.
            is_on: tile.is_on,
            is_disabled: tile.is_disabled,
        };
        button_box(content)
            .style("Bare")
            .name(&tile.name)
            .label(&tile.name)
            .disabled(tile.is_disabled)
            .draw(move |_, _, painter| {
                let room = painter.rect();
                looks.draw(painter, room);
                if tile.is_lit && !tile.is_on {
                    ring(painter.canvas, room, theme::THIN * 1.5, COLORS.highlight);
                }
                let color = match (tile.is_disabled, tile.is_on) {
                    (true, _) => COLORS.dimmed(),
                    (false, true) => COLORS.highlight,
                    (false, false) => COLORS.label,
                };
                if !has_picture {
                    if let Some(glyph) = tile.glyph {
                        let side = room.size().min_element() * 0.6;
                        let place = Rect::from_center(room.center(), Vec2::splat(side));
                        super::glyphs::draw(painter.canvas, glyph, place, color);
                    } else if let Some(initial) = initial {
                        let mut style = letters(painter, "Name");
                        style.size = room.size().y * 0.4;
                        style.color = color;
                        painter.text_in(room, &initial.to_string(), style, Align::Center);
                    }
                }
                if !tile.caption.is_empty() {
                    let style = letters(painter, "Caption");
                    let line = Rect {
                        min: room.min + Vec2::new(SIZE * 0.4, SIZE * 0.1),
                        max: Vec2::new(room.max.x - SIZE * 0.2, room.min.y + SIZE * 1.3),
                    };
                    write(painter, line, &tile.caption, style, Align::Start);
                }
                if !tile.badge.is_empty() {
                    badge(painter, room, &tile.badge);
                }
                Looks::focus(painter, room);
            })
    }
}

/// A number in the bottom right corner of a tile.
pub fn badge(painter: &mut Painter<'_>, room: Rect, text: &str) {
    let mut style = letters(painter, "Mark");
    let width = lay(painter, text, style).size().x + SIZE * 0.5;
    let size = Vec2::new(width, SIZE * 1.15);
    let max = room.max - Vec2::splat(SIZE * 0.15);
    let place = Rect {
        min: max - size,
        max,
    };
    style.color = COLORS.text;
    draw_box(painter.canvas, place, theme::ROUND, COLORS.key, COLORS.line);
    painter.text_in(place, text, style, Align::Center);
}

/// The order of something, on a small disc.
pub fn number(painter: &mut Painter<'_>, at: Vec2, text: &str, is_on: bool) {
    let radius = SIZE * 0.6;
    let (fill, ink) = if is_on {
        (COLORS.highlight, COLORS.on_highlight)
    } else {
        (COLORS.key, COLORS.text)
    };
    painter.canvas.fill_circle(at, radius, fill);
    let line = if is_on { COLORS.key } else { COLORS.line };
    painter.canvas.stroke_circle(at, radius, theme::THIN, line);
    let mut style = letters(painter, "Mark");
    style.color = ink;
    let room = Rect::from_center(at, Vec2::splat(radius * 2.0));
    painter.text_in(room, text, style, Align::Center);
}

/// How something that can be pressed looks, for what draws itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Looks {
    pub is_on: bool,
    pub is_disabled: bool,
}

impl Looks {
    /// Draw the box of a control in the state that it has.
    pub fn draw(self, painter: &mut Painter<'_>, room: Rect) {
        let is_hot = painter.is_hovered() && !self.is_disabled;
        let fill = match (self.is_on, is_hot) {
            (true, _) => COLORS.chosen,
            (false, true) => COLORS.over,
            (false, false) => COLORS.cell,
        };
        draw_box(painter.canvas, room, theme::ROUND, fill, Color::TRANSPARENT);
        if self.is_on {
            ring(painter.canvas, room, theme::THIN * 1.5, COLORS.highlight);
        } else {
            ring(painter.canvas, room, theme::THIN, COLORS.line);
        }
    }

    /// Draw the thick outline of what has the focus, over everything else.
    pub fn focus(painter: &mut Painter<'_>, room: Rect) {
        if painter.is_focused() {
            ring(painter.canvas, room, theme::THICK, COLORS.highlight);
        }
    }
}

/// An outline of a box.
pub fn ring(canvas: &mut Canvas, room: Rect, thick: f32, color: Color) {
    let mut style = BoxStyle::new(Color::TRANSPARENT).with_border(thick, color);
    style.radius = Corners::all(theme::ROUND);
    canvas.styled_box(room, &style);
}

/// How far up and down the two curves round a face go, in radians.
const CURVE: f32 = 0.873;

/// The two curves round a circle: vitality on the left and Force on the right, both from the bottom up.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Curves {
    pub vitality: f32,
    /// Nothing for those who have none.
    pub force: Option<f32>,
}

impl Curves {
    pub fn draw(&self, canvas: &mut Canvas, center: Vec2, radius: f32, thick: f32, track: Color) {
        use std::f32::consts::PI;
        let low = PI - CURVE;
        let end = low + 2.0 * CURVE * self.vitality.clamp(0.0, 1.0);
        canvas.arc(center, radius, low, PI + CURVE, thick, track);
        if self.vitality > 0.0 {
            canvas.arc(center, radius, low, end, thick, COLORS.vitality);
        }
        if let Some(force) = self.force {
            let end = CURVE - 2.0 * CURVE * force.clamp(0.0, 1.0);
            canvas.arc(center, radius, -CURVE, CURVE, thick, track);
            if force > 0.0 {
                canvas.arc(center, radius, end, CURVE, thick, COLORS.force);
            }
        }
    }
}

/// How much is left of a creature, as a shallow arch that is high in the middle. `room` is as wide as the arch, and its top is that
/// of the arch.
pub fn arch(canvas: &mut Canvas, room: Rect, share: f32, thick: f32, track: Color) {
    let (wide, rise) = (room.size().x, room.size().y);
    let half = wide / 2.0;
    let radius = (half * half + rise * rise) / (2.0 * rise.max(0.1));
    let center = Vec2::new(room.center().x, room.min.y + radius);
    let reach = (half / radius).clamp(-1.0, 1.0).asin();
    let up = -std::f32::consts::FRAC_PI_2;
    canvas.arc(center, radius, up - reach, up + reach, thick, track);
    if share > 0.0 {
        let end = up - reach + 2.0 * reach * share.clamp(0.0, 1.0);
        canvas.arc(center, radius, up - reach, end, thick, COLORS.vitality);
    }
}

/// Someone's face in a circle, with the curves of their vitality and Force round it. `face` is the name of a picture.
#[must_use]
pub fn face(
    tree: &Tree,
    name: &str,
    face: Option<&str>,
    side: f32,
    curves: Option<Curves>,
    is_on: bool,
) -> Element<Plain> {
    // With curves the face leaves them their room.
    let radius = side * if curves.is_some() { 0.34 } else { 0.46 };
    let own = icons::known(tree, face);
    let has_face = own.is_some();
    let initial: String = name.chars().take(1).collect();
    let mut all = plain()
        .min_size(side, side)
        .untouchable()
        .draw(move |_, _, painter| {
            let center = painter.rect().center();
            painter.canvas.fill_circle(center, radius, COLORS.bay[0]);
            if !has_face {
                let mut style = letters(painter, "Name");
                style.size = radius;
                let room = Rect::from_center(center, Vec2::splat(radius * 2.0));
                painter.text_in(room, &initial, style, Align::Center);
            }
            let (color, thick) = if is_on {
                (COLORS.highlight, theme::THICK * 1.2)
            } else {
                (COLORS.line, theme::THIN)
            };
            // Behind the picture, of which nothing is hidden by it.
            let around = radius + thick * 0.5;
            painter.canvas.stroke_circle(center, around, thick, color);
            if let Some(curves) = curves {
                let track = COLORS.track_hud;
                curves.draw(painter.canvas, center, side * 0.45, side * 0.062, track);
            }
        });
    if let Some(own) = own {
        let corner = side / 2.0 - radius;
        all = all.child(
            named_picture(&own, radius * 2.0, radius * 2.0)
                .round()
                .aim(0.0, -0.5)
                .untouchable()
                .at(corner, corner, radius * 2.0, radius * 2.0),
        );
    }
    all
}

/// How many there are and how often each can still be used, for [`Tile::badge`].
#[must_use]
pub fn badge_text(count: u32, charges: i32) -> String {
    let count = (count > 1).then(|| format!("x{count}"));
    let charges = (charges > 0).then(|| format!("{charges} ch"));
    let parts: Vec<_> = [count, charges].into_iter().flatten().collect();
    parts.join(" ")
}

/// A row of a list: a picture, a name with something small under it, and something small at the right.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub name: String,
    pub icon: Option<String>,
    /// What kind of thing it is.
    pub below: String,
    pub side: String,
    pub is_on: bool,
    pub is_disabled: bool,
}

impl Line {
    #[must_use]
    pub fn element(&self, tree: &Tree, height: f32) -> Element<ButtonBox> {
        let side = height - SIZE * 0.4;
        // Without a picture its place stays empty, so that the names are below each other.
        let picture: Child = match icons::icon(tree, self.icon.as_deref(), side) {
            Some(picture) => picture.into(),
            None => plain().min_size(side, side).untouchable().into(),
        };
        let mut words = column().expand_x().align_y(Align::Center).child(
            label(&self.name)
                .style(if self.is_on { "GoldStrong" } else { "Strong" })
                .ellipsis(),
        );
        if !self.below.is_empty() {
            words = words.child(label(&self.below).style("Faint").ellipsis());
        }
        let content = row()
            .gap(SIZE * 0.7)
            .child(picture)
            .child(words)
            .child(label(&self.side).style("Faint").align_y(Align::Center));
        let faint = Color::WHITE.with_alpha(if self.is_disabled { 150 } else { 255 });
        let mut pad = margin(SIZE * 0.2).untouchable();
        pad = pad.with(|margin| margin.0.right = SIZE * 0.8);
        row_box(pad.child(content).tint(faint), self.is_on, self.is_disabled)
            .name(&self.name)
            .label(&self.name)
            .min_height(height)
    }
}

/// A row of a list with anything in it. It looks chosen if it is.
#[must_use]
pub fn row_box(content: impl Into<Child>, is_on: bool, is_disabled: bool) -> Element<ButtonBox> {
    button_box(content)
        .style("Bare")
        .disabled(is_disabled)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let fill = match (is_on, painter.is_hovered() && !is_disabled) {
                (true, _) => COLORS.chosen,
                (false, true) => COLORS.over,
                (false, false) => COLORS.cell,
            };
            draw_box(painter.canvas, room, theme::ROUND, fill, Color::TRANSPARENT);
            if is_on {
                ring(painter.canvas, room, theme::THIN * 1.5, COLORS.highlight);
            }
            Looks::focus(painter, room);
        })
}

/// Keep the least size of a widget what `wanted` says, also when the window or the size of the interface changes while it
/// is shown.
#[must_use]
pub fn fitted<W: siloxide::ui::Widget>(
    element: Element<W>,
    wanted: impl Fn(&Tree) -> Vec2 + 'static,
) -> Element<W> {
    let wanted = Rc::new(wanted);
    let first = Rc::clone(&wanted);
    element
        // From the first picture on: what is made again while it is shown would be too small for a frame.
        .then(move |tree, node| set_least_size(tree, node, first(tree)))
        .behavior(Fitted(wanted))
}

/// To change a control costs a new layout, even if it is as it was.
fn set_least_size(tree: &mut Tree, node: NodeId, wanted: Vec2) {
    let has = tree
        .get::<siloxide::ui::Control>(node)
        .map(|control| control.min_size);
    if has != Some(wanted)
        && let Some(control) = tree.control(node)
    {
        control.min_size = wanted;
    }
}

struct Fitted(Rc<dyn Fn(&Tree) -> Vec2>);

impl std::fmt::Debug for Fitted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fitted")
    }
}

impl Behavior for Fitted {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let wanted = (self.0)(tree);
        set_least_size(tree, node, wanted);
    }
}

/// The colour of words that matter less, or not.
#[must_use]
pub fn text_color(matters: bool) -> Color {
    if matters { COLORS.text } else { COLORS.text_2 }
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
