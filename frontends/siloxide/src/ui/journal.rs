// SPDX-License-Identifier: GPL-3.0-or-later
//! The journal, and the log of everything that happened.
//!
//! The journal has no bay: the quests are a panel at the left, and what is written about the chosen one is at the right. A
//! quest that has changed since it was last read says "New" until the journal is closed.

use std::collections::{BTreeMap, BTreeSet};

use siloxide::input::{Key, PadAxis, PadButton};
use siloxide::prelude::*;
use siloxide::ui::Scroll;

use super::bay::{Put, Spot, around};
use super::kit::{Ink, row_box, u};
use super::page::{column_of, page};
use super::plain_words::Names;
use super::theme::COLORS;
use super::{backdrop, close_button};
use crate::play::Play;

/// How much of the room between the strips the list of quests takes.
const LIST_SHARE: f32 = 0.34;
/// Reading text is no wider than about 80 letters.
const READING: f32 = 44.0;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Quest {
    tag: String,
    name: String,
    text: String,
    state: i32,
    is_done: bool,
    is_new: bool,
}

/// The quests, those that go on first and then by their importance.
fn quests(play: &Play) -> Vec<Quest> {
    let mut entries = play.stepper.journal_text();
    entries.sort_by_key(|entry| {
        (
            entry.ends_quest,
            entry.priority.unwrap_or(u32::MAX),
            entry.tag.clone(),
        )
    });
    let quests = entries.into_iter().map(|entry| Quest {
        name: entry.name.unwrap_or_else(|| entry.tag.clone()),
        tag: entry.tag,
        text: entry.text.unwrap_or_default(),
        state: entry.state,
        is_done: entry.ends_quest,
        is_new: false,
    });
    quests.collect()
}

/// What the player has read, and what is looked at. A resource of the tree from when a game is played.
#[derive(Debug, Default)]
pub struct Read {
    /// The state of each quest when it was last read.
    seen: BTreeMap<String, i32>,
    /// Those that had changed when the journal was opened.
    new: BTreeSet<String>,
    chosen: String,
    /// The finished quests are asked for, or those that go on.
    finished: Option<bool>,
    /// The chosen row takes the focus when it is built next.
    takes_focus: bool,
}

/// Remember what the journal holds when a game begins, so that only what comes later is new.
pub fn watch(tree: &mut Tree) {
    if tree.resource::<Read>().is_some() {
        return;
    }
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let seen = quests(play)
        .into_iter()
        .map(|quest| (quest.tag, quest.state))
        .collect();
    tree.insert_resource(Read {
        seen,
        ..Read::default()
    });
}

/// Another game is played.
pub fn forget(tree: &mut Tree) {
    tree.remove_resource::<Read>();
}

/// Look at which quests are new now.
fn opened(tree: &mut Tree) {
    watch(tree);
    let quests = tree.resource::<Play>().map(quests).unwrap_or_default();
    if let Some(read) = tree.resource_mut::<Read>() {
        read.new = quests
            .iter()
            .filter(|quest| read.seen.get(&quest.tag) != Some(&quest.state))
            .map(|quest| quest.tag.clone())
            .collect();
        read.finished = None;
        read.takes_focus = true;
    }
}

/// What the page shows.
#[derive(Debug, Clone, PartialEq, Default)]
struct Shown {
    /// Those of the chosen filter.
    quests: Vec<Quest>,
    chosen: usize,
    finished: bool,
    /// How many go on, and how many are finished.
    counts: [usize; 2],
}

fn shown(tree: &Tree) -> Shown {
    let mut all = tree.resource::<Play>().map(quests).unwrap_or_default();
    let read = tree.resource::<Read>();
    for quest in &mut all {
        quest.is_new = read.is_some_and(|read| read.new.contains(&quest.tag));
    }
    let done = all.iter().filter(|quest| quest.is_done).count();
    let counts = [all.len() - done, done];
    let finished = read
        .and_then(|read| read.finished)
        .unwrap_or(counts[0] == 0 && done > 0);
    all.retain(|quest| quest.is_done == finished);
    let chosen = all
        .iter()
        .position(|quest| read.is_some_and(|read| read.chosen == quest.tag));
    Shown {
        chosen: chosen.unwrap_or(0),
        quests: all,
        finished,
        counts,
    }
}

fn change(tree: &mut Tree, act: impl FnOnce(&mut Read)) {
    if let Some(read) = tree.resource_mut::<Read>() {
        act(read);
    }
}

/// The quests at the left, and what is written about the chosen one (`journal_panel.gd`).
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    opened(tree);
    let list = column_of(
        |_, [left, right]| [left, left + (right - left) * LIST_SHARE],
        [true, false, false, true],
    );
    let reading = column_of(
        |_, [left, right]| [left + (right - left) * LIST_SHARE + u(0.6), right],
        [false, true, true, false],
    );
    let body = around()
        .put(
            &list,
            list.panel("Sheet", u(1.0), follow(shown, quest_list).expand())
                .name("quests"),
        )
        .put(
            &reading,
            reading.panel("Sheet", u(1.6), follow(shown, quest_text).expand()),
        );
    page(
        "Journal",
        row().expand_x().child(spacer()).child(close_button()),
        backdrop::plainly(),
        body,
    )
    .name("journal")
}

/// A choice of which quests are listed.
fn filter(finished: bool, name: &str, count: usize, is_on: bool) -> Element<Button> {
    button(&format!("{name}  {count}"))
        .style("Choice")
        .toggle()
        .on_if(is_on)
        .expand_x()
        .name(&format!("filter {name}"))
        .on_press(move |tree, _| change(tree, |read| read.finished = Some(finished)))
}

fn quest_row(quest: &Quest, is_on: bool, takes_focus: bool) -> Element<ButtonBox> {
    let name = label(&quest.name)
        .style(if is_on { "GoldStrong" } else { "Strong" })
        .ellipsis()
        .expand_x()
        .align_y(Align::Center);
    let mut words = row().gap(u(0.6)).child(name);
    if quest.is_new {
        let mark = panel().style("Badge").child(label("New").style("Mark"));
        words = words.child(mark.align_y(Align::Center));
    }
    let mut inset = margin(u(0.2)).untouchable();
    inset = inset.with(|margin| (margin.0.left, margin.0.right) = (u(0.8), u(0.5)));
    let tag = quest.tag.clone();
    row_box(inset.child(words), is_on, false)
        .name(&quest.tag)
        .label(&quest.name)
        .expand_x()
        .min_height(u(2.4))
        .on_press(move |tree, _| {
            change(tree, |read| {
                read.chosen.clone_from(&tag);
                read.takes_focus = true;
            });
        })
        .then(move |tree, node| {
            if is_on && takes_focus {
                tree.defer(move |tree| {
                    tree.grab_focus(node);
                    change(tree, |read| read.takes_focus = false);
                });
            }
        })
}

fn quest_list(tree: &mut Tree, shown: &Shown) -> Element<Column> {
    let takes_focus = tree.resource::<Read>().is_some_and(|read| read.takes_focus);
    let filters = row()
        .gap(u(0.4))
        .child(filter(false, "Active", shown.counts[0], !shown.finished))
        .child(filter(true, "Finished", shown.counts[1], shown.finished));
    let content = column().gap(u(0.6)).expand().child(filters);
    if shown.quests.is_empty() {
        let words = if shown.finished {
            "No finished quests yet."
        } else {
            "No active quests."
        };
        return content.child(label(words).style("Faint"));
    }
    let rows = shown
        .quests
        .iter()
        .enumerate()
        .map(|(at, quest)| quest_row(quest, at == shown.chosen, takes_focus));
    content.child(
        scroll_down()
            .expand()
            .child(column().gap(u(0.25)).expand_x().children(rows)),
    )
}

fn quest_text(tree: &mut Tree, shown: &Shown) -> Element<Column> {
    let Some(quest) = shown.quests.get(shown.chosen) else {
        let words = if shown.counts == [0, 0] {
            "No quests yet."
        } else {
            "No quest to read."
        };
        return column().child(label(words).style("Faint"));
    };
    change(tree, |read| {
        read.seen.insert(quest.tag.clone(), quest.state);
    });
    let (state, color) = if quest.is_done {
        ("✓ Finished", COLORS.better)
    } else {
        ("Active", COLORS.label)
    };
    let text = match quest.text.as_str() {
        "" => "(no text for this entry)",
        text => text,
    };
    let body = label(text)
        .style("Ordinary")
        .wrap(Wrap::WordSmart)
        .expand_x();
    let body = column().expand_x().max_width(u(READING)).child(body);
    column()
        .gap(u(0.6))
        .expand()
        .name("quest")
        .child(
            label(&quest.name)
                .style("Heading")
                .wrap(Wrap::WordSmart)
                .expand_x(),
        )
        .child(label(state).style("Subheading").ink(color))
        .child(separator(Axis::X))
        .child(scroll_down().expand().child(body))
}

/// How far a press of an arrow scrolls the messages, and how far the right stick does in a second.
const STEP: f32 = 48.0;
const PAGE: f32 = 8.0 * STEP;
const STICK: f32 = 900.0;

/// Scrolls the messages with the keys and a gamepad. The engine does it for the wheel only.
#[derive(Debug)]
struct Scrolls;

fn scroll_by(tree: &mut Tree, node: NodeId, by: f32) {
    if let Some(scroll) = tree.get_mut::<Scroll>(node) {
        scroll.offset.y = (scroll.offset.y + by).max(0.0);
    }
}

impl Behavior for Scrolls {
    fn input(&mut self, tree: &mut Tree, node: NodeId, event: &InputEvent) -> bool {
        let by = match event {
            InputEvent::Key {
                key, pressed: true, ..
            } => match key {
                Key::ArrowUp => -STEP,
                Key::ArrowDown => STEP,
                Key::PageUp => -PAGE,
                Key::PageDown => PAGE,
                _ => return false,
            },
            InputEvent::PadButton {
                button,
                pressed: true,
                ..
            } => match button {
                PadButton::DpadUp => -STEP,
                PadButton::DpadDown => STEP,
                _ => return false,
            },
            _ => return false,
        };
        if tree.is_modal() {
            return false;
        }
        scroll_by(tree, node, by);
        true
    }

    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let stick = tree.resource::<Input>().and_then(|input| {
            let (pad, _) = input.pads().next()?;
            Some(input.pad_axis(pad, PadAxis::RightY))
        });
        if let Some(push) = stick.filter(|push| push.abs() > 0.25) {
            scroll_by(tree, node, push * STICK * delta);
        }
    }
}

/// The messages in one column in the middle, the newest first.
fn messages(lines: &[String]) -> Element<Column> {
    let content = column().gap(u(0.6)).expand();
    if lines.is_empty() {
        return content.child(label("No messages yet.").style("Faint"));
    }
    // The newest is what one looks for.
    let lines = lines.iter().rev().enumerate().map(|(at, line)| {
        label(line)
            .style(if at == 0 { "Ordinary" } else { "Second" })
            .wrap(Wrap::WordSmart)
            .expand_x()
    });
    let list = scroll_down()
        .name("messages")
        .behavior(Scrolls)
        .expand()
        .child(column().gap(u(0.45)).expand_x().children(lines));
    content
        .child(label("Newest first").style("Caption"))
        .child(list)
}

/// As wide as reading text wants, in the middle of the page.
fn narrow() -> Spot {
    column_of(
        |_, [left, right]| {
            let wide = (right - left).min(u(READING + 14.0));
            let start = f32::midpoint(left, right) - wide / 2.0;
            [start, start + wide]
        },
        [true; 4],
    )
}

pub fn log() -> Element<Plain> {
    let content = follow(
        |tree| {
            let Some(play) = tree.resource::<Play>() else {
                return Vec::new();
            };
            let names = Names::of(&play.stepper);
            let log = play.stepper.message_log();
            log.iter().map(|line| names.line(line)).collect()
        },
        |_, lines| messages(lines),
    );
    let spot = narrow();
    let body = around().put(&spot, spot.panel("Sheet", u(1.6), content.expand()));
    page(
        "Messages",
        row().expand_x().child(spacer()).child(close_button()),
        backdrop::plainly(),
        body,
    )
    .name("log")
}
