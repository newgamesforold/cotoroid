// SPDX-License-Identifier: GPL-3.0-or-later
//! What the editor of characters is made of: the entries of its list, the portraits and the rows of the feats, and how the
//! texts of the game are fitted into them.

use siloxide::canvas::TextureId;
use siloxide::prelude::*;
use siloxide::ui::{Painter, Style};

use super::build::Section;
use crate::ui::kit::{Looks, row_box, u};
use crate::ui::theme::{COLORS, SIZE};

pub const PERMANENT: &str = "Cannot be changed later";

#[must_use]
pub fn signed(number: i32) -> String {
    format!("{number:+}")
}

/// A text of the game without spaces at the ends and without empty lines.
#[must_use]
pub fn tidy(text: &str) -> String {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// The name of a feat for a list. "Weapon Proficiency: Blasters" is only "Blasters" there, and "Armor Proficiency: Heavy"
/// is "Heavy Armor".
#[must_use]
pub fn list_name(name: &str) -> String {
    let parts = name.split_once(" Proficiency:");
    match parts.map(|(kind, what)| (kind.trim(), what.trim())) {
        Some((kind, what)) if !kind.is_empty() && !what.is_empty() => {
            if kind.eq_ignore_ascii_case("weapon") {
                what.to_owned()
            } else {
                format!("{what} {kind}")
            }
        }
        _ => name.to_owned(),
    }
}

/// How far something is, for its entry in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Marks {
    pub is_open: bool,
    pub is_custom: bool,
    pub is_incomplete: bool,
    pub is_locked: bool,
}

impl Marks {
    /// The marks in words.
    fn words(self) -> String {
        let marks = [
            (self.is_custom, "custom"),
            (self.is_incomplete, "not all spent"),
            (self.is_locked, "locked"),
        ];
        let marks = marks.iter().filter(|mark| mark.0).map(|mark| mark.1);
        marks.collect::<Vec<_>>().join(", ")
    }
}

/// An entry of the list of sections. A pencil says that the player has changed it, a dot that something is left to spend,
/// and a padlock that chance leaves it alone.
pub fn entry(section: Section, marks: Marks) -> Element<ButtonBox> {
    let words = marks.words();
    let color = if marks.is_open {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let name = label(section.title())
        .style("Strong")
        .look(Style::new().text(color))
        .align_y(Align::Center);
    // They are at the other end of the line.
    let signs = plain()
        .expand()
        .mouse(MouseFilter::Ignore)
        .draw(move |_, _, painter| draw_marks(painter, marks));
    let gap = plain().min_size(u(0.7), 0.0);
    let content = row().child(gap).child(name).child(signs);
    let own = row_box(content, marks.is_open, false);
    // The marks are small, so there are words for them too.
    let own = if words.is_empty() {
        own
    } else {
        own.tooltip(&format!("{} ({words})", section.title()))
    };
    own.name(&format!("section {}", section.title()))
        .label(section.title())
}

fn draw_marks(painter: &mut Painter<'_>, marks: Marks) {
    let size = painter.size();
    let mut at = Vec2::new(size.x - 1.1 * SIZE, size.y * 0.5);
    let canvas = &mut *painter.canvas;
    if marks.is_locked {
        let side = 0.36 * SIZE;
        let body = Rect {
            min: at + Vec2::new(-side, -side * 0.1),
            max: at + Vec2::new(side, side * 1.2),
        };
        canvas.fill_rect(body, COLORS.text_2);
        let (from, to) = (std::f32::consts::PI, std::f32::consts::TAU);
        let bow = at - Vec2::new(0.0, side * 0.15);
        canvas.arc(bow, side * 0.62, from, to, 1.6, COLORS.text_2);
        at.x -= 1.3 * SIZE;
    }
    if marks.is_custom {
        let side = 0.42 * SIZE;
        let (foot, neck) = (
            at + Vec2::new(-side, side),
            at + Vec2::new(side, -side) * 0.7,
        );
        canvas.line(foot, neck, 2.2, COLORS.label);
        canvas.line(neck, neck + Vec2::new(side, -side) * 0.3, 3.4, COLORS.label);
        canvas.line(
            foot,
            foot + Vec2::new(-side, side) * 0.15,
            1.4,
            COLORS.label,
        );
        at.x -= 1.3 * SIZE;
    }
    if marks.is_incomplete {
        canvas.fill_circle(at, 0.24 * SIZE, COLORS.worse);
    }
}

/// A face in a tile.
pub fn portrait(face: Option<TextureId>, is_chosen: bool, side: f32) -> Element<ButtonBox> {
    button_box(plain())
        .style("Bare")
        .min_size(side, side)
        .draw(move |_, _, painter| {
            let rect = painter.rect().inset(1.0);
            let looks = Looks {
                is_on: is_chosen,
                is_disabled: false,
            };
            looks.draw(painter, rect);
            let inner = rect.inset(side * 0.05);
            if let Some(face) = face {
                let whole = Rect {
                    min: Vec2::ZERO,
                    max: Vec2::ONE,
                };
                painter
                    .canvas
                    .image_region(face, inner, whole, Color::WHITE);
            } else {
                head(painter, rect.center(), side * 0.3);
            }
            Looks::focus(painter, rect);
        })
}

/// The outline of a head, where there is no picture.
fn head(painter: &mut Painter<'_>, middle: Vec2, size: f32) {
    let color = COLORS.label.with_alpha(128);
    let canvas = &mut *painter.canvas;
    canvas.stroke_circle(middle - Vec2::new(0.0, size * 0.3), size * 0.5, 1.6, color);
    let (from, to) = (std::f32::consts::PI, std::f32::consts::TAU);
    canvas.arc(
        middle + Vec2::new(0.0, size),
        size * 0.8,
        from,
        to,
        1.6,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_shows_the_short_name_of_a_proficiency() {
        assert_eq!(list_name("Weapon Proficiency: Blaster"), "Blaster");
        assert_eq!(list_name("Armor Proficiency: Heavy"), "Heavy Armor");
        assert_eq!(list_name("Toughness"), "Toughness");
        assert_eq!(list_name("Armor Proficiency:"), "Armor Proficiency:");
    }

    #[test]
    fn a_text_has_no_empty_lines() {
        assert_eq!(tidy("  one \r\n\r\n two\n\n"), "one\ntwo");
    }
}
