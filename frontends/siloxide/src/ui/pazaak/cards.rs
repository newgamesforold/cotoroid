// SPDX-License-Identifier: GPL-3.0-or-later
//! The cards of pazaak, drawn without any picture (`pazaak_cards.gd` and the parts of `pazaak_panel.gd` that draw).

use cotoroid_frontend::stepper::{card_text, table_card_text};
use cotoroid_protocol::{PazaakCard, PazaakCardKind, PazaakTableCard};
use siloxide::prelude::*;

use super::{CLOSE_AT, TARGET};
use crate::ui::kit::{letters, u};
use crate::ui::theme::{COLORS, box_style, draw_box};

/// How much higher than wide a card is.
pub const ASPECT: f32 = 1.39;
/// How far a card rises below the mouse.
const LIFT: f32 = 0.3;
const FACE: Color = Color::rgba(9, 18, 31, 247);
const PLATE: Color = Color::rgba(5, 11, 20, 242);

/// How a card looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One of the main deck.
    Main,
    Plus,
    Minus,
    Flip,
    /// Plus or minus, and more besides.
    Either,
    Special,
    Back,
}

/// The colours of the left and the right half, the rim and the letters.
type Colors = [Color; 4];

impl Kind {
    #[must_use]
    pub fn of(card: PazaakCard) -> Self {
        match card.kind {
            PazaakCardKind::Plus => Self::Plus,
            PazaakCardKind::Minus => Self::Minus,
            PazaakCardKind::Flip => Self::Flip,
            PazaakCardKind::Tiebreaker | PazaakCardKind::Variable => Self::Either,
            _ => Self::Special,
        }
    }

    /// One that lies on the table.
    #[must_use]
    pub fn on_table(card: &PazaakTableCard) -> Self {
        match card.from_hand {
            None => Self::Main,
            Some(_) if card.value < 0 => Self::Minus,
            Some(_) => Self::Plus,
        }
    }

    fn colors(self) -> Colors {
        let darker = |color: Color, by: f32| color.mix(Color::BLACK, by);
        match self {
            Self::Plus => [
                COLORS.force,
                COLORS.force,
                darker(COLORS.force, 0.35),
                COLORS.force.mix(COLORS.text, 0.45),
            ],
            Self::Minus => [
                COLORS.worse,
                COLORS.worse,
                darker(COLORS.worse, 0.3),
                COLORS.worse.mix(COLORS.text, 0.4),
            ],
            Self::Flip => [
                COLORS.force,
                COLORS.worse,
                darker(COLORS.worse, 0.4),
                COLORS.text,
            ],
            Self::Either => [
                COLORS.force,
                COLORS.worse,
                darker(COLORS.highlight, 0.2),
                COLORS.text,
            ],
            Self::Special => [
                COLORS.highlight,
                COLORS.highlight,
                darker(COLORS.highlight, 0.35),
                COLORS.highlight.mix(COLORS.text, 0.45),
            ],
            Self::Back => [COLORS.line, COLORS.line, COLORS.line, COLORS.text],
            Self::Main => {
                let quiet = COLORS.label.with_alpha(128);
                [quiet, quiet, quiet, COLORS.text]
            }
        }
    }
}

/// `+/-3` as ±3, with a real minus and without the star that only the log needs.
#[must_use]
pub fn sign_text(text: &str) -> String {
    text.replace('*', "")
        .replace("+/-", "\u{b1}")
        .replace('-', "\u{2212}")
}

/// A card as it lies there.
#[derive(Debug, Clone)]
pub struct Face {
    pub kind: Kind,
    pub text: String,
    /// It has no number in its corner.
    pub is_small: bool,
    pub is_faint: bool,
    /// It was drawn just now.
    pub is_new: bool,
}

impl Face {
    #[must_use]
    pub fn of(card: PazaakCard) -> Self {
        Self {
            kind: Kind::of(card),
            text: sign_text(&card_text(card)),
            is_small: false,
            is_faint: false,
            is_new: false,
        }
    }

    #[must_use]
    pub fn on_table(card: &PazaakTableCard) -> Self {
        Self {
            kind: Kind::on_table(card),
            text: sign_text(&table_card_text(card)),
            is_small: false,
            is_faint: false,
            is_new: false,
        }
    }

    #[must_use]
    pub fn back() -> Self {
        Self {
            kind: Kind::Back,
            text: String::new(),
            is_small: true,
            is_faint: false,
            is_new: false,
        }
    }

    #[must_use]
    pub fn small(mut self) -> Self {
        self.is_small = true;
        self
    }

    /// The card to look at. `width` in units.
    #[must_use]
    pub fn show(self, width: f32) -> Element<Plain> {
        let text = self.text.clone();
        plain()
            .min_size(u(width), u(width * ASPECT))
            .align_x(Align::Center)
            .align_y(Align::Center)
            .untouchable()
            .name(&format!("[{text}]"))
            .draw(move |_, _, painter| {
                let room = painter.rect();
                if self.is_new {
                    glow(painter, room, COLORS.label.with_alpha(140));
                }
                paint(painter, room, &self);
            })
    }

    /// The card to choose or to play.
    #[must_use]
    pub fn button(self, width: f32) -> Element<ButtonBox> {
        let size = Vec2::new(u(width), u(width * ASPECT + LIFT));
        let text = self.text.clone();
        button_box(plain().min_size(size.x, size.y).untouchable())
            .style("Bare")
            .name(&text)
            .label(&text)
            .align_y(Align::Start)
            .draw(move |tree, node, painter| {
                let is_hot =
                    !painter.is_disabled() && (painter.is_hovered() || painter.is_focused());
                let is_chosen = tree.get::<ButtonBox>(node).is_some_and(|button| button.on);
                let mut room = painter.rect();
                if is_hot {
                    room.max.y -= u(LIFT);
                } else {
                    room.min.y += u(LIFT);
                }
                if is_chosen {
                    glow(painter, room, COLORS.highlight);
                } else if is_hot {
                    glow(painter, room, COLORS.label);
                }
                let mut face = self.clone();
                face.is_faint |= painter.is_disabled() && !is_chosen;
                paint(painter, room, &face);
                if is_chosen {
                    tick(painter, room);
                }
            })
    }
}

/// How large the cut corners of a card are.
fn cut(room: Rect) -> f32 {
    (room.size().x * 0.13).min(u(0.55))
}

fn glow(painter: &mut Painter<'_>, room: Rect, color: Color) {
    for (by, share) in [(3.0, 0.18), (1.5, 0.4), (0.5, 1.0)] {
        let around = Rect {
            min: room.min - Vec2::splat(by),
            max: room.max + Vec2::splat(by),
        };
        let color = color.with_alpha((f32::from(color.a) * share) as u8);
        draw_box(painter.canvas, around, cut(room) + by, color, color);
    }
}

fn tick(painter: &mut Painter<'_>, room: Rect) {
    let side = u(0.85);
    let min = Vec2::new(room.max.x - side + u(0.15), room.min.y - u(0.15));
    painter.canvas.fill_rect(
        Rect {
            min,
            max: min + Vec2::splat(side),
        },
        COLORS.highlight,
    );
    let points =
        [(0.2, 0.52), (0.42, 0.74), (0.8, 0.28)].map(|(x, y)| min + Vec2::new(x, y) * side);
    painter.canvas.polyline(&points, 1.8, COLORS.cell);
}

fn paint(painter: &mut Painter<'_>, room: Rect, face: &Face) {
    let share = if face.is_faint { 0.3 } else { 1.0 };
    let faded = |color: Color, by: f32| color.with_alpha((f32::from(color.a) * by * share) as u8);
    let [left, right, rim, ink] = face.kind.colors();
    draw_box(
        painter.canvas,
        room,
        cut(room),
        faded(FACE, 1.0),
        faded(rim, 1.0),
    );
    if face.kind == Kind::Back {
        pattern(painter, room, &faded);
        return;
    }
    let middle = Vec2::new(room.center().x, room.min.y + room.size().y * 0.52);
    for step in 0..4u8 {
        let radius = room.size().x * (0.46 - 0.09 * f32::from(step));
        let color = faded(left.mix(right, 0.5).with_alpha(9), 1.0);
        painter.canvas.fill_circle(middle, radius, color);
    }
    // The band along the top, a half of it for each side.
    let quiet = if face.kind == Kind::Main { 0.55 } else { 1.0 };
    let high = u(0.3).max(3.0);
    let (start, end) = (room.min + 1.0, room.max.x - 1.0);
    let cut = cut(room);
    let band = [
        Vec2::new(start.x + cut, start.y),
        Vec2::new(middle.x, start.y),
        Vec2::new(middle.x, start.y + high),
        Vec2::new(start.x + (cut - high).max(0.0), start.y + high),
    ];
    painter.canvas.fill_polygon(&band, faded(left, quiet));
    let half = Rect {
        min: Vec2::new(middle.x, start.y),
        max: Vec2::new(end, start.y + high),
    };
    painter.canvas.fill_rect(half, faded(right, quiet));
    plate(painter, room, middle, face, &faded);
    if !face.is_small {
        let mut style = letters(painter, "Strong");
        (style.size, style.color) = (u(0.62), faded(ink, 0.8));
        let corner = Rect {
            min: Vec2::new(room.min.x + u(0.35), room.min.y + high + u(0.2)),
            max: Vec2::new(room.max.x, room.min.y + high + u(1.1)),
        };
        painter.text_in(corner, &face.text, style, Align::Start);
    }
}

/// The plate with the number, each half of its rim in the colour of its side.
fn plate(
    painter: &mut Painter<'_>,
    room: Rect,
    middle: Vec2,
    face: &Face,
    faded: &impl Fn(Color, f32) -> Color,
) {
    let [left, right, _, ink] = face.kind.colors();
    let half = Vec2::new(room.size().x * 0.4, room.size().y * 0.15);
    let tip = half.x * 0.3;
    let at = |x: f32, y: f32| middle + Vec2::new(x, y);
    let side = |to: f32| {
        [
            at(0.0, -half.y),
            at(to * (half.x - tip), -half.y),
            at(to * half.x, 0.0),
            at(to * (half.x - tip), half.y),
            at(0.0, half.y),
        ]
    };
    let mut around = side(-1.0).to_vec();
    around.extend(side(1.0).into_iter().rev().skip(1).take(3));
    painter.canvas.fill_polygon(&around, faded(PLATE, 1.0));
    for (points, color) in [(side(-1.0), left), (side(1.0), right)] {
        painter.canvas.polyline(&points, 4.0, faded(color, 0.18));
        painter.canvas.polyline(&points, 1.3, faded(color, 1.0));
    }
    let mut style = letters(painter, "Strong");
    (style.size, style.color) = (half.y * 2.0 * 0.78, faded(ink, 1.0));
    let wide = (half.x - tip * 1.1) * 2.0;
    let own = crate::ui::kit::lay(painter, &face.text, style).size().x;
    if own > wide {
        style.size *= wide / own;
    }
    let line = Rect::from_center(middle, Vec2::new(half.x * 2.0, half.y * 2.0));
    painter.text_in(line, &face.text, style, Align::Center);
}

/// The back of a card.
fn pattern(painter: &mut Painter<'_>, room: Rect, faded: &impl Fn(Color, f32) -> Color) {
    let inset = u(0.3);
    let inner = Rect {
        min: room.min + Vec2::splat(inset),
        max: room.max - Vec2::splat(inset),
    };
    let step = u(0.32).max(4.0);
    let size = inner.size();
    let color = faded(COLORS.line, 0.28);
    let mut far = step;
    while far < size.x + size.y {
        // Both ends of a line that comes down from the right, and of its mirror image.
        let from = Vec2::new((far - size.y).max(0.0), far.min(size.y));
        let to = Vec2::new(far.min(size.x), (far - size.x).max(0.0));
        painter
            .canvas
            .line(inner.min + from, inner.min + to, 1.0, color);
        let turned = |at: Vec2| inner.min + Vec2::new(at.x, size.y - at.y);
        painter.canvas.line(turned(from), turned(to), 1.0, color);
        far += step;
    }
    painter.canvas.styled_box(
        inner,
        &box_style(
            cut(room) * 0.7,
            faded(COLORS.line, 0.0),
            faded(COLORS.line, 0.75),
        ),
    );
    let diamond = |side: f32| {
        let at = room.center();
        [
            at - Vec2::new(0.0, side),
            at + Vec2::new(side, 0.0),
            at + Vec2::new(0.0, side),
            at - Vec2::new(side, 0.0),
        ]
    };
    let side = room.size().x * 0.22;
    painter
        .canvas
        .fill_polygon(&diamond(side), faded(COLORS.cell, 0.95));
    painter
        .canvas
        .stroke_polygon(&diamond(side), 1.4, faded(COLORS.label, 0.6));
    painter
        .canvas
        .fill_polygon(&diamond(side * 0.42), faded(COLORS.line, 1.0));
}

/// A place where a card may come to lie.
#[must_use]
pub fn place(width: f32) -> Element<Plain> {
    plain()
        .min_size(u(width), u(width * ASPECT))
        .untouchable()
        .draw(|_, _, painter| {
            let room = painter.rect();
            let cut = cut(room);
            let (min, max) = (room.min + 1.0, room.max - 1.0);
            let fill = COLORS.cell.with_alpha(115);
            draw_box(painter.canvas, room, cut, fill, fill);
            let around = [
                Vec2::new(min.x + cut, min.y),
                Vec2::new(max.x, min.y),
                Vec2::new(max.x, max.y - cut),
                Vec2::new(max.x - cut, max.y),
                Vec2::new(min.x, max.y),
                Vec2::new(min.x, min.y + cut),
                Vec2::new(min.x + cut, min.y),
            ];
            let color = COLORS.line.with_alpha(115);
            painter
                .canvas
                .dashed_polyline(&around, 1.0, u(0.25), u(0.25), color);
        })
}

/// The main deck: three backs, one behind the other.
#[must_use]
pub fn deck(width: f32) -> Element<Plain> {
    plain()
        .min_size(u(width + 0.4), u(width * ASPECT + 0.4))
        .untouchable()
        .draw(|_, _, painter| {
            let whole = painter.rect();
            let off = u(0.2);
            for back in [2.0_f32, 1.0, 0.0] {
                let min = whole.min + Vec2::splat(off * back);
                let room = Rect {
                    min,
                    max: min + whole.size() - Vec2::splat(off * 2.0),
                };
                paint(painter, room, &Face::back());
            }
        })
}

/// The sets that someone has won of those they need.
#[must_use]
pub fn wins(won: u8, needed: u8) -> Element<Plain> {
    plain()
        .min_size(u(3.0), u(1.0))
        .align_y(Align::Center)
        .untouchable()
        .name(&format!("{won} of {needed} sets"))
        .draw(move |_, _, painter| {
            let side = u(0.36);
            let middle = painter.size().y * 0.5;
            for place in 0..needed {
                let x = side + 2.0 + f32::from(place) * (side * 2.0 + u(0.15));
                let points = [(0.0, -side), (side, 0.0), (0.0, side), (-side, 0.0)]
                    .map(|(across, down)| Vec2::new(x + across, middle + down));
                if place < won {
                    painter.canvas.fill_polygon(&points, COLORS.highlight);
                    painter
                        .canvas
                        .stroke_polygon(&points, 4.0, COLORS.highlight.with_alpha(77));
                } else {
                    painter.canvas.stroke_polygon(&points, 1.3, COLORS.line);
                }
            }
        })
}

/// A lamp that is on while it is someone's turn.
#[must_use]
pub fn lamp(is_on: bool) -> Element<Plain> {
    plain()
        .min_size(u(1.0), u(1.0))
        .align_y(Align::Center)
        .untouchable()
        .draw(move |_, _, painter| {
            let at = painter.size() * 0.5;
            if is_on {
                painter
                    .canvas
                    .fill_circle(at, u(0.5), COLORS.label.with_alpha(46));
                painter.canvas.fill_circle(at, u(0.3), COLORS.label);
            } else {
                painter.canvas.stroke_circle(at, u(0.3), 1.0, COLORS.line);
            }
        })
}

/// What a total means, in a colour and a word.
fn meaning(total: i32) -> (Color, &'static str) {
    if total > TARGET {
        (COLORS.worse, "Over 20")
    } else if total == TARGET {
        (COLORS.better, "Twenty")
    } else if total >= CLOSE_AT {
        (COLORS.worse, "Close to 20")
    } else {
        (COLORS.text, "")
    }
}

/// The total of a side, and how far it is from the most that counts.
#[must_use]
pub fn gauge(total: i32) -> Element<Plain> {
    plain()
        .min_size(u(7.0), u(9.0))
        .expand_x()
        .align_y(Align::Center)
        .untouchable()
        .name(&format!("total {total}"))
        .draw(move |_, _, painter| {
            let size = painter.size();
            let (color, word) = meaning(total);
            let line = |top: f32, high: f32| Rect::new(0.0, top, size.x, high);
            let mut style = letters(painter, "Heading");
            (style.size, style.color) = (u(4.2), color);
            let top = size.y * 0.5 - u(4.5);
            painter.text_in(line(top, u(4.8)), &total.to_string(), style, Align::Center);
            let mut small = letters(painter, "Name");
            (small.size, small.color) = (u(1.0), COLORS.label);
            let top = top + u(4.8);
            painter.text_in(line(top, u(1.3)), "of 20", small, Align::Center);
            let wide = (size.x * 0.8).min(u(16.0));
            let bar = Rect::new((size.x - wide) / 2.0, top + u(1.8), wide, u(0.4).max(3.0));
            painter.canvas.fill_rect(bar, COLORS.line.with_alpha(77));
            let mut full = bar;
            full.max.x = bar.min.x + wide * (total as f32 / TARGET as f32).clamp(0.0, 1.0);
            painter.canvas.fill_rect(full, color);
            let mark = bar.min.x + wide * CLOSE_AT as f32 / TARGET as f32;
            painter.canvas.line(
                Vec2::new(mark, bar.min.y - u(0.2)),
                Vec2::new(mark, bar.max.y + u(0.2)),
                1.0,
                COLORS.worse,
            );
            if !word.is_empty() {
                let mut style = letters(painter, "Caption");
                style.color = color;
                let room = line(bar.max.y + u(0.4), u(1.0));
                painter.text_in(room, word, style, Align::Center);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_show_real_signs() {
        assert_eq!(sign_text("+/-3"), "\u{b1}3");
        assert_eq!(sign_text("-4*"), "\u{2212}4");
        assert_eq!(sign_text("+1T*"), "+1T");
    }

    #[test]
    fn a_total_says_how_near_it_is() {
        assert_eq!(meaning(17).1, "");
        assert_eq!(meaning(18).1, "Close to 20");
        assert_eq!(meaning(20).1, "Twenty");
        assert_eq!(meaning(21).1, "Over 20");
    }
}
