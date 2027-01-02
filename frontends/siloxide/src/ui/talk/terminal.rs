// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen of a computer, which is talked to in the same way (`terminal_panel.gd`).

use siloxide::prelude::*;

use super::console;
use super::line::{Line, pieces};
use super::spoken::around;
use super::{Talk, hint};
use crate::ui::choices::Choices;
use crate::ui::kit::u;
use crate::ui::theme::{COLORS, HEIGHT, WIDTH};

pub const PHOSPHOR: Color = Color::rgb(124, 255, 196);
const DIM: Color = Color::rgba(124, 204, 168, 199);

/// Letters in a second, and how long a text takes at most: less if it is answered at once.
const SPEED: f32 = 90.0;
const LONGEST: f32 = 1.0;
const LONGEST_ANSWERED: f32 = 0.33;
/// The height of the screen while a camera of the area is looked through.
const FEED: f32 = 0.36;
/// How far it is from the foot of the window then.
const FOOT: f32 = 1.2;
/// How often the mark at the end goes on and off.
const BLINK: f32 = 0.5;

/// How many letters appear in a second.
pub fn speed(letters: usize, is_answered: bool) -> f32 {
    let longest = if is_answered {
        LONGEST_ANSWERED
    } else {
        LONGEST
    };
    letters as f32 / (letters as f32 / SPEED).min(longest).max(0.001)
}

pub fn terminal(
    talk: NodeId,
    line: &Line,
    window: Vec2,
    (is_typing, is_pad): (bool, bool),
    tree: &Tree,
) -> Element<Plain> {
    let scale = tree
        .resource::<Choices>()
        .map_or(1.0, |choices| choices.text_scale);
    let size = (u(1.0).max(13.0) * scale).round();
    let small = (size * 0.78).round();
    let mono = move |text: &str, size: f32, color: Color| {
        label(text)
            .style("Mono")
            .look(Style::default().size(size).text(color))
    };
    let mut title = if line.speaker.is_empty() {
        "Terminal".to_owned()
    } else {
        line.speaker.clone()
    };
    if line.is_feed {
        title += " \u{b7} camera feed";
    }
    let head = row()
        .expand_x()
        .child(mono(&title, size, PHOSPHOR).name("title").expand_x())
        .child(mono(&line.means, small, DIM).name("means"));
    let mut content = column().gap(u(0.7)).expand_x();
    if !line.text.is_empty() {
        let text = rich_text("")
            .runs(pieces(&line.text, None))
            .style("Mono")
            .look(Style::default().size(size).text(PHOSPHOR))
            .with(|text| text.visible = is_typing.then_some(0))
            .untouchable()
            .name("line")
            .expand_x();
        content = content.child(text.then(move |tree, node| {
            if let Some(talk) = tree.behavior_mut::<Talk>(talk) {
                talk.typed_on = Some(node);
            }
        }));
    }
    let is_ready = line.awaits_reply && !is_typing;
    if is_ready {
        let rows = line.replies.iter().enumerate().map(|(place, reply)| {
            let mark = if reply.is_spent { '\u{b7}' } else { '>' };
            let color = if reply.is_spent {
                DIM.with_alpha(109)
            } else {
                DIM
            };
            let mut runs = vec![Run::new(&format!("{mark} {}  ", place + 1))];
            runs.extend(pieces(&reply.text, Some(place)));
            let text = rich_text("")
                .runs(runs)
                .style("Mono")
                .look(Style::default().size(size).text(color))
                .untouchable()
                .expand_x();
            let inner = around([size * 0.75, size * 0.3, size * 0.6, size * 0.3])
                .expand_x()
                .untouchable()
                .child(text);
            button_box(inner)
                .style("Bare")
                .name(&format!("reply {}", place + 1))
                .label(&reply.text)
                .expand_x()
                .focus(FocusMode::All)
                .draw(|_, _, painter| {
                    let color = if painter.is_held() {
                        COLORS.highlight
                    } else if painter.is_hovered() || painter.is_focused() {
                        PHOSPHOR
                    } else {
                        return;
                    };
                    let room = painter.rect();
                    painter.canvas.fill_rect(room, color.with_alpha(26));
                    painter.canvas.stroke_rect(room, 1.0, color);
                })
                .press_tells(talk, move |talk: &mut Talk, tree| talk.answer(tree, place))
        });
        content = content.child(column().gap(u(0.2)).expand_x().children(rows));
    }
    if line.awaits_reply || is_typing {
        content = content.child(
            mono("\u{2588}", size, PHOSPHOR)
                .untouchable()
                .behavior(Blink(0.0)),
        );
    }
    let hint = if is_typing {
        let all = if is_pad {
            "A: show all"
        } else {
            "any key or click: show all"
        };
        all.to_owned()
    } else {
        let hint = hint(line, is_pad);
        hint.map_or_else(String::new, |(key, what)| {
            format!("{key}: {}", what.to_lowercase())
        })
    };
    let words = column()
        .gap(u(0.5))
        .expand()
        .child(head)
        .child(separator(Axis::X))
        .child(scroll_down().expand().child(content))
        .child(mono(&hint, small, DIM).name("hint"));
    let (wide, high) = (
        (WIDTH * 0.6).clamp(u(36.0), u(64.0)),
        if line.is_feed {
            (HEIGHT * FEED).max(u(10.0))
        } else {
            (HEIGHT * 0.7).max(u(21.0))
        },
    );
    // With large letters in a small window, there is still room for what is round it.
    let (wide, high) = (wide.min(window.x - u(8.0)), high.min(window.y - u(6.0)));
    let screen = siloxide::ui::panel()
        .style("Terminal")
        .name("terminal")
        .mouse(MouseFilter::Pass)
        .min_size(wide, high)
        .max_size(wide, high)
        .draw(|_, _, painter| {
            // Every third row of dots stays clear.
            let size = painter.size();
            let mut top = 4.0;
            while top < size.y - 4.0 {
                let line = Rect::new(4.0, top, size.x - 8.0, 1.0);
                painter
                    .canvas
                    .fill_rect(line, Color::rgba(124, 255, 196, 5));
                top += 3.0;
            }
        })
        .child(words);
    let (is_feed, make) = (line.is_feed, line.make);
    plain()
        .draw(move |tree, _, painter| {
            let window = painter.size();
            let left = (window.x - wide) / 2.0;
            let top = if is_feed {
                window.y - u(FOOT) - high
            } else {
                (window.y - high) / 2.0
            };
            let screen = Rect::new(left, top, wide, high);
            let view = is_feed.then(|| console::opening(window, top));
            let lit = tree.behavior::<Talk>(talk).map_or(0.0, |talk| talk.lit);
            console::paint(tree, painter, (make, lit), screen, view);
        })
        .then(move |tree, node| super::spoken::click_goes_on(tree, node, talk))
        .child(if is_feed {
            screen.place(Place::Bottom, u(FOOT))
        } else {
            screen.place(Place::Center, 0.0)
        })
}

/// Goes on and off.
#[derive(Debug)]
struct Blink(f32);

impl Behavior for Blink {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        self.0 = (self.0 + delta) % (BLINK * 2.0);
        let alpha = if self.0 < BLINK { 255 } else { 38 };
        if let Some(control) = tree.control(node)
            && control.tint.a != alpha
        {
            control.tint = Color::WHITE.with_alpha(alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::speed;

    #[test]
    fn long_texts_do_not_take_longer_than_a_second() {
        assert_eq!(speed(45, false), 90.0);
        assert_eq!(speed(900, false), 900.0);
        assert!(speed(900, true) > 2700.0);
    }
}
