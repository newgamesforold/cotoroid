// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel of a conversation at the lower edge of the picture, and what was said before (`dialogue_panel.gd`).

use siloxide::prelude::*;

use super::line::{Line, Reply, Tag, pieces};
use super::{Said, Talk, hint};
use crate::ui::choices::Choices;
use crate::ui::hud;
use crate::ui::kit::{letters, u};
use crate::ui::theme::{COLORS, HEIGHT, WIDTH, frame};

/// The size of the text, and how many times that the panel is wide at most.
const LETTERS: f32 = 0.81;
const WIDEST: f32 = 72.0;
const WIDE: f32 = 0.72;
/// How much of the picture's height the older lines take at most.
const HISTORY: f32 = 0.45;

/// How the player wants to read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// The size of the text.
    pub size: f32,
    pub opacity: f32,
}

impl Reading {
    pub fn of(tree: &Tree) -> Self {
        let choices = tree.resource::<Choices>().cloned().unwrap_or_default();
        Self {
            size: (u(LETTERS).max(12.0) * choices.text_scale).round(),
            opacity: choices.panel_opacity,
        }
    }

    fn width(self) -> f32 {
        (self.size * WIDEST).min(WIDTH * WIDE)
    }

    /// Text of a style, but as large as wanted.
    fn words(self, text: &str, style: &str, size: f32) -> Element<Label> {
        let size = (self.size * size).round();
        label(text).style(style).look(Style::default().size(size))
    }
}

fn faint(color: Color, share: f32) -> Color {
    color.with_alpha((f32::from(color.a) * share) as u8)
}

/// How far from the lower edge of the window the panel is.
pub fn below(line: &Line, reading: Reading) -> f32 {
    let bar = if line.is_cinematic { hud::BAR } else { 0.0 };
    bar * HEIGHT + reading.size * 0.7
}

pub fn spoken(talk: NodeId, line: &Line, reading: Reading, is_pad: bool) -> Element<Panel> {
    let mut words = column().gap(u(0.4));
    if !line.speaker.is_empty() || line.tag.is_some() {
        let mut head = row().gap(u(0.5));
        if !line.speaker.is_empty() {
            let who = reading.words(&line.speaker, "Subheading", 0.85);
            head = head.child(who.name("speaker"));
        }
        head = head.children(line.tag.iter().map(|tag| badge(tag, reading, false)));
        words = words.child(head);
    }
    if !line.text.is_empty() {
        words = words.child(
            rich_text("")
                .runs(pieces(&line.text, None))
                .style("Spoken")
                .look(Style::default().size((reading.size * 1.05).round()))
                .untouchable()
                .name("line")
                .expand_x(),
        );
    }
    if !line.replies.is_empty() {
        let rows = line.replies.iter().enumerate();
        let rows = rows.map(|(place, own)| reply(talk, line, own, place, reading));
        let rows = column().gap(u(0.15)).expand_x().children(rows);
        words = words
            .child(separator(Axis::X))
            .child(scroll_down().fit().max_height(HEIGHT * 0.5).child(rows));
    }
    let hint = hint(line, is_pad);
    if !hint.is_empty() {
        words = words.child(reading.words(&hint, "Faint", 0.8).name("hint"));
    }
    let width = reading.width();
    siloxide::ui::panel()
        .style("Frame")
        .look(frame(
            COLORS.panel.with_alpha((reading.opacity * 255.0) as u8),
        ))
        .min_width(width)
        .max_width(width)
        // A click anywhere on it goes on, as the key does.
        .tell(talk, |talk: &mut Talk, tree, _: &Clicked| talk.go_on(tree))
        .child(words)
}

/// Room around something, clockwise from the left.
pub fn around([left, top, right, bottom]: [f32; 4]) -> Element<Margin> {
    margin(0.0).with(|margin| {
        margin.0 = Sides {
            left,
            top,
            right,
            bottom,
        };
    })
}

/// The name of a check in a small frame.
fn badge(tag: &Tag, reading: Reading, is_spent: bool) -> Element<Panel> {
    let color = if is_spent { COLORS.text_2 } else { tag.color };
    siloxide::ui::panel()
        .style("Bare")
        .untouchable()
        .align_y(Align::Start)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            painter.canvas.fill_rect(room, faint(color, 0.12));
            painter.canvas.stroke_rect(room, 1.0, faint(color, 0.7));
        })
        .child(
            around([4.0, 1.0, 4.0, 1.0]).child(
                label(&tag.name).style("Caption").look(
                    Style::default()
                        .size((reading.size * 0.72).round())
                        .text(color),
                ),
            ),
        )
}

/// An answer: its number, the check it is about, and its words.
fn reply(
    talk: NodeId,
    line: &Line,
    own: &Reply,
    place: usize,
    reading: Reading,
) -> Element<ButtonBox> {
    let (size, is_spent) = (reading.size, own.is_spent);
    let mut words = row()
        .gap(size * 0.5)
        .expand_x()
        .children(own.tag.iter().map(|tag| badge(tag, reading, is_spent)));
    words = words.child(
        rich_text("")
            .runs(pieces(&own.text, Some(place)))
            .look(Style::default().size(size).text(if is_spent {
                COLORS.text_2
            } else {
                COLORS.text
            }))
            .untouchable()
            .expand_x(),
    );
    let left = size * 3.2;
    let content = around([left, size * 0.45, size * 0.9, size * 0.45])
        .expand_x()
        .child(words);
    let number = (place + 1).to_string();
    let row = button_box(content.untouchable())
        .style("Bare")
        .name(&format!("reply {number}"))
        .label(&format!("{number} {}", own.text))
        .expand_x()
        .focus(FocusMode::All)
        .disabled(!line.awaits_reply)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let is_down = painter.is_held();
            let is_hot = !painter.is_disabled() && (painter.is_hovered() || painter.is_focused());
            let accent = if is_down {
                COLORS.highlight
            } else {
                COLORS.label
            };
            let fill = match (is_down, is_hot) {
                (true, _) => COLORS.chosen,
                (_, true) => faint(COLORS.cell, 0.5).mix(COLORS.over, 0.7),
                _ => faint(COLORS.cell, 0.5),
            };
            painter.canvas.fill_rect(room, fill);
            if is_hot || is_down {
                let edge = Rect::new(0.0, 0.0, 3.0, room.size().y);
                painter.canvas.fill_rect(edge, accent);
            }
            let badge = Rect::new(size * 0.9, size * 0.33, size * 1.7, size * 1.55);
            if !is_spent {
                painter.canvas.fill_rect(badge, faint(COLORS.label, 0.14));
            }
            let rim = faint(COLORS.label, if is_spent { 0.35 } else { 0.6 });
            painter.canvas.stroke_rect(badge, 1.0, rim);
            let mut style = letters(painter, "Strong");
            (style.size, style.color) = (size, if is_hot { accent } else { COLORS.label });
            painter.text_in(badge, &number, style, Align::Center);
        })
        .press_tells(talk, move |talk: &mut Talk, tree| talk.answer(tree, place));
    if line.awaits_reply {
        row
    } else {
        row.tint(Color::WHITE.with_alpha(115))
    }
}

/// What was said before, over the panel.
pub fn history(said: &[Said], reading: Reading) -> Element<Panel> {
    let lines = said.iter().map(|said| {
        let is_you = said.who.is_none();
        let mut all = column().gap(u(0.1)).expand_x();
        if let Some(who) = said.who.as_deref().filter(|who| !who.is_empty()) {
            all = all.child(reading.words(who, "Subheading", 0.87));
        }
        let text = if is_you {
            format!("YOU \u{2014} {}", said.text)
        } else {
            said.text.clone()
        };
        let mut words = rich_text("")
            .runs(pieces(&text, None))
            .style(if is_you { "Strong" } else { "Spoken" })
            .untouchable()
            .expand_x();
        words = words.look(Style::default().size(reading.size).text(if is_you {
            COLORS.highlight.mix(COLORS.text, 0.3)
        } else {
            COLORS.text
        }));
        all.child(words)
    });
    let lines = column()
        .gap(u(0.5))
        .expand_x()
        .child(reading.words("Conversation so far", "Subheading", 0.87))
        .children(lines);
    let width = reading.width();
    siloxide::ui::panel()
        .style("Card")
        .name("history")
        .min_width(width)
        .max_width(width)
        .child(
            scroll_down()
                .fit()
                .max_height(HEIGHT * HISTORY)
                .with(|scroll| scroll.offset.y = f32::MAX)
                .child(lines),
        )
}
