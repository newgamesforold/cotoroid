// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversations over the picture (section 6 of `specs/ui-design-language.md`): who speaks and what they say as a subtitle, the
//! answers in a slim panel below it, and what was said before at the left.

use siloxide::canvas::{Outline, Turn};
use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::line::{Line, Reply, Tag, explained, note, pieces};
use super::{Said, Talk, hint};
use crate::ui::bay::{Frame, Put, Side, Spot};
use crate::ui::choices::Choices;
use crate::ui::kit::{Ink, cap_size, key_cap, key_hint, ring, u};
use crate::ui::theme::{self, COLORS, box_style, draw_box};

/// The widest that the answers are, and the room beside them for what can be pressed, in heights of the letters.
const WIDE: f32 = 54.0;
const BESIDE: f32 = 10.8;
/// How wide a subtitle is at most, in heights of its own letters. That is about sixty of them.
const LINE: f32 = 31.0;
/// How far the upper edge of the answers rises in the middle.
const RISE: f32 = 0.5;
/// How much of the picture's height the answers and the subtitle take at most. What does not fit is scrolled to, so that
/// whoever speaks is never hidden.
const MOST: f32 = 0.24;
const MOST_SAID: f32 = 0.17;
/// A subtitle with more letters than this is smaller and wider, so that it has fewer lines. So is one over answers.
const LONG: usize = 130;

/// How the player wants to read, and how large the window is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// How large the text is, 1 for the usual size.
    pub scale: f32,
    pub opacity: f32,
    pub window: Vec2,
}

impl Reading {
    pub fn of(tree: &Tree) -> Self {
        let choices = tree.resource::<Choices>().cloned().unwrap_or_default();
        Self {
            scale: choices.text_scale,
            opacity: choices.panel_opacity,
            window: tree.ui_size(),
        }
    }

    /// So many heights of the ordinary letters, at the size that the player wants.
    pub fn size(self, units: f32) -> f32 {
        (u(units) * self.scale).round()
    }

    /// Text of a style, but as large as wanted.
    fn words(self, text: &str, style: &str, units: f32) -> Element<Label> {
        label(text)
            .style(style)
            .look(Style::default().size(self.size(units)))
    }

    /// How wide the answers are.
    fn width(self) -> f32 {
        let frame = Frame::of(self.window);
        let room = frame.right - frame.left - 2.0 * (frame.margin() + u(BESIDE));
        (u(WIDE) * self.scale.max(1.0)).min(room)
    }

    /// A colour that hides as much of the world as the player wants.
    fn behind(self, color: Color) -> Color {
        color.with_alpha((self.opacity * 255.0) as u8)
    }
}

/// How far from the lower edge of the window the lowest part is. A scene with bars above and below the picture has room for it in
/// the lower one, where it hides nothing.
pub fn below() -> f32 {
    u(1.1)
}

/// Let a click anywhere on something go on with the conversation, as the key does.
pub fn click_goes_on(tree: &mut Tree, node: NodeId, talk: NodeId) {
    // What only holds others lets the mouse through by itself.
    if let Some(control) = tree.control(node) {
        control.mouse = MouseFilter::Stop;
    }
    tree.on(node, move |tree, _, input: &GuiInput| {
        if input.is_click(MouseButton::Left) {
            input.accept();
            tree.tell(talk, |talk: &mut Talk, tree| talk.go_on(tree));
        }
    });
}

/// What nobody says: what someone does, or what the game explains. It has a panel of its own, so that it is not taken for speech.
fn told(talk: NodeId, text: &str, reading: Reading) -> Element<Panel> {
    let pad = Sides::symmetric(u(1.2), u(0.8));
    let look = box_style(u(0.5), reading.behind(COLORS.hud), COLORS.line);
    // As wide as its letters need, so that a few words have a small panel.
    let most = reading.width();
    let need = reading.size(1.2) * 0.48 * text.chars().count() as f32;
    let runs = pieces(text, None).into_iter();
    let words = rich_text("")
        .runs(runs.map(|run| run.align(Align::Center)))
        .style("Ordinary")
        .look(Style::default().size(reading.size(1.2)).text(COLORS.label))
        .balanced()
        .untouchable()
        .name("told")
        .min_width(need.min(most - u(2.4)));
    panel()
        .style("Frame")
        .look(Style::new().body(State::Normal, StyleBox::flat(look, pad)))
        .max_width(most)
        .align_x(Align::Center)
        .then(move |tree, node| click_goes_on(tree, node, talk))
        .child(
            scroll_down()
                .mouse(MouseFilter::Pass)
                .fit()
                .max_height(reading.window.y * MOST)
                .child(words),
        )
}

/// A check that an answer is about, with what one has for it.
fn chip(tag: &Tag, reading: Reading) -> Element<Panel> {
    let pad = Sides::symmetric(u(0.45), u(0.05));
    let look = box_style(u(0.3), COLORS.key, tag.color);
    panel()
        .look(Style::new().body(State::Normal, StyleBox::flat(look, pad)))
        .untouchable()
        .align_y(Align::Start)
        .child(reading.words(&tag.text(), "Strong", 1.0).ink(tag.color))
}

/// Who speaks, and what they say, without more behind it than the letters need.
pub fn subtitle(talk: NodeId, line: &Line, reading: Reading) -> Element<Column> {
    if let Some(text) = note(&line.text).filter(|_| line.tag.is_none()) {
        return column()
            .align_x(Align::Center)
            .child(told(talk, text, reading));
    }
    let mut all = column()
        .gap(0.0)
        .align_x(Align::Center)
        // A click on it goes on, as the key does.
        .then(move |tree, node| click_goes_on(tree, node, talk));
    if !line.speaker.is_empty() || line.tag.is_some() {
        let mut head = row().gap(u(0.6)).align_x(Align::Center);
        if !line.speaker.is_empty() {
            let who = reading.words(&line.speaker, "Subheading", 1.15);
            head = head.child(who.name("speaker"));
        }
        head = head.children(line.tag.iter().map(|tag| {
            let words = reading.words(&tag.name, "Strong", 1.05);
            words.ink(tag.color)
        }));
        let pad = Sides::symmetric(u(0.7), u(0.1));
        let look = StyleBox::flat(plate(reading), pad);
        let plate = panel()
            .style("Plate")
            .look(Style::new().body(State::Normal, look))
            .align_x(Align::Center);
        all = all.child(plate.untouchable().child(head));
    }
    let (said, help) = explained(&line.text);
    let runs = pieces(said, None);
    let runs = runs.into_iter().map(|run| run.align(Align::Center));
    // It was heard by the time that one answers, and the answers need room.
    let is_small = said.chars().count() > LONG || (line.awaits_reply && line.replies.len() > 1);
    let (size, wide) = if is_small {
        (reading.size(1.2), LINE * 1.3)
    } else {
        (reading.size(1.5), LINE)
    };
    let wide = (size * wide).min(reading.window.x - u(3.0));
    let pad = Sides::symmetric(u(0.8), u(0.15));
    let look = Style::new()
        .size(size)
        .body(State::Normal, StyleBox::flat(plate(reading), pad));
    let words = rich_text("")
        .runs(runs)
        .style("Spoken")
        .look(look)
        .balanced()
        .plates()
        .untouchable()
        .name("line")
        .min_width(wide)
        .align_x(Align::Center);
    let most = (reading.window.y * MOST_SAID).max(size * theme::LINE * 2.0 + u(0.3));
    all = all.child(
        scroll_down()
            .mouse(MouseFilter::Pass)
            .fit()
            .max_height(most)
            .align_x(Align::Center)
            .child(words),
    );
    let help = help.map(|help| {
        margin(0.0)
            .with(|margin| margin.0.top = u(0.5))
            .child(told(talk, help, reading))
    });
    all.children(help)
}

/// What is behind words over the world.
fn plate(reading: Reading) -> siloxide::canvas::BoxStyle {
    let fill = reading.behind(COLORS.plate);
    box_style(theme::ROUND, fill, Color::TRANSPARENT)
}

/// A panel whose upper edge is part of a large circle, as wide as `place`.
fn risen(place: Rect, _: Vec2) -> Outline {
    let Rect { min, max } = place;
    let rise = u(RISE);
    let half = place.size().x / 2.0;
    let radius = (half * half + rise * rise) / (2.0 * rise);
    let low = min.y + rise;
    Outline::new(Vec2::new(min.x, low))
        .arc_to(Vec2::new(max.x, low), radius, Turn::Clockwise)
        .corner(max, u(1.0))
        .corner(Vec2::new(min.x, max.y), u(1.0))
}

/// The answers, one below the other.
pub fn answers(talk: NodeId, line: &Line, reading: Reading) -> Element<Panel> {
    let rows = line.replies.iter().enumerate();
    let rows = rows.map(|(place, own)| reply(talk, line, own, place, reading));
    let rows = column().gap(u(0.12)).expand_x().children(rows);
    let pad = Sides {
        left: u(0.7),
        top: u(RISE + 0.7),
        right: u(0.7),
        bottom: u(0.7),
    };
    let look = box_style(0.0, reading.behind(COLORS.hud), COLORS.line);
    let width = reading.width();
    panel()
        .style("Frame")
        .look(Style::new().body(State::Normal, StyleBox::flat(look, pad)))
        .shape(risen)
        .min_width(width)
        .max_width(width)
        .align_x(Align::Center)
        .child(
            scroll_down()
                .fit()
                .max_height(reading.window.y * MOST)
                .child(rows),
        )
}

/// What can be pressed, on the left and on the right of the answers. While the record is shown, that is only the way back.
pub fn keys(line: &Line, is_pad: bool, is_record: bool) -> Element<Row> {
    let on = |(key, what): (String, &str), name: &str| {
        panel()
            .style("Plate")
            .untouchable()
            .name(name)
            .align_y(Align::End)
            .child(key_hint(&key, what))
    };
    let mut all = row().untouchable().align_y(Align::End);
    if !is_pad {
        let what = if is_record { "Back" } else { "What was said" };
        all = all.child(on(("H".to_owned(), what), "record hint"));
    }
    all = all.child(spacer());
    match hint(line, is_pad).filter(|_| !is_record) {
        Some(hint) => all.child(on(hint, "hint")),
        None => all,
    }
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

/// An answer: its number, its words, and at the right what is known about it.
fn reply(
    talk: NodeId,
    line: &Line,
    own: &Reply,
    place: usize,
    reading: Reading,
) -> Element<ButtonBox> {
    let (size, is_spent) = (reading.size(1.1), own.is_spent);
    // What one does and does not say has the colour of such things, and no brackets.
    let deed = note(&own.text).filter(|_| own.tag.is_none());
    let color = match (is_spent, deed) {
        (true, _) => COLORS.text_2,
        (false, Some(_)) => COLORS.label,
        (false, None) => COLORS.text,
    };
    let (said, help) = match deed {
        Some(deed) => (deed, None),
        None => explained(&own.text),
    };
    let mut answer = pieces(said, Some(place));
    if let Some(help) = help {
        let small = |run: Run| run.size(size * 0.85).color(COLORS.label);
        answer.push(Run::new("   "));
        answer.extend(pieces(help, Some(place)).into_iter().map(small));
    }
    let mut words = row()
        .gap(u(0.7))
        .expand_x()
        .children(own.tag.iter().map(|tag| chip(tag, reading)))
        .child(
            rich_text("")
                .runs(answer)
                .look(Style::default().size(size).text(color))
                .untouchable()
                .expand_x(),
        );
    if is_spent {
        let beside = reading.words("Asked before", "Caption", 1.0);
        words = words.child(beside.align_y(Align::Center));
    }
    let left = u(2.7);
    let pad = [left, u(0.22), u(0.8), u(0.22)];
    let content = around(pad).expand_x().child(words);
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
            let is_chosen = painter.is_held() || painter.is_focused();
            let is_hot = painter.is_hovered() && !painter.is_disabled();
            if is_chosen || is_hot {
                let fill = if is_chosen {
                    COLORS.chosen
                } else {
                    COLORS.over
                };
                draw_box(painter.canvas, room, theme::ROUND, fill, Color::TRANSPARENT);
            }
            if is_chosen {
                ring(painter.canvas, room, theme::THIN * 1.5, COLORS.highlight);
            }
            let cap = cap_size(painter, &number);
            let line = size * 1.3 + 2.0 * u(0.22);
            let at = Vec2::new(u(0.6), (line.min(room.size().y) - cap.y) / 2.0);
            key_cap(painter, at, &number);
        })
        .press_tells(talk, move |talk: &mut Talk, tree| talk.answer(tree, place));
    if line.awaits_reply {
        row
    } else {
        row.tint(Color::WHITE.with_alpha(140))
    }
}

/// Where the record of what was said is: at the left, from the top down to over the keys.
fn record() -> Spot {
    let foot = below() + u(2.6);
    Spot::beside(Side::Left, move |frame| Rect {
        min: Vec2::new(frame.left + frame.margin(), u(1.4)),
        max: Vec2::new(0.0, frame.height() - foot),
    })
    .broad([true, false, false, true])
}

/// What was said before.
fn history(said: &[Said], spot: &Spot, reading: Reading) -> Element<Panel> {
    let lines = said.iter().map(|said| {
        let mut all = column().gap(0.0).expand_x();
        let who = said.who.as_deref().unwrap_or("You");
        if !who.is_empty() {
            all = all.child(reading.words(who, "Caption", 1.0));
        }
        let words = rich_text("")
            .runs(pieces(&said.text, None))
            .style(if said.who.is_none() {
                "Said"
            } else {
                "Ordinary"
            })
            .look(Style::default().size(reading.size(1.1)))
            .untouchable()
            .expand_x();
        all.child(words)
    });
    let lines = column().gap(u(0.7)).expand_x().children(lines);
    let content = column()
        .gap(u(0.6))
        .child(reading.words("What was said", "Subheading", 1.2))
        .child(
            scroll_down()
                .expand()
                .with(|scroll| scroll.offset.y = f32::MAX)
                .child(lines),
        );
    let look = box_style(0.0, COLORS.hud, COLORS.line);
    spot.panel("Frame", u(1.1), content)
        .look(Style::new().body(State::Normal, StyleBox::flat(look, Sides::all(0.0))))
        .name("history")
}

/// The whole picture as a page, for the record.
pub fn beside(said: &[Said], reading: Reading) -> Element<crate::ui::bay::Around> {
    let spot = record();
    let record = history(said, &spot, reading);
    crate::ui::bay::around().put(&spot, record)
}
