// SPDX-License-Identifier: GPL-3.0-or-later
//! The journal, and the log of everything that happened.

use siloxide::input::{Key, PadAxis, PadButton};
use siloxide::prelude::*;
use siloxide::ui::Scroll;

use super::kit::u;
use super::theme::COLORS;
use super::{close_button, section_title, workspace};
use crate::play::Play;
use crate::ui::kit::Ink;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Quest {
    tag: String,
    name: String,
    text: String,
    is_done: bool,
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
        is_done: entry.ends_quest,
    });
    quests.collect()
}

/// The quest that is read. A resource of the tree once one was chosen.
#[derive(Debug, Default)]
struct Chosen(String);

fn shown(tree: &Tree) -> (Vec<Quest>, usize) {
    let quests = tree.resource::<Play>().map(quests).unwrap_or_default();
    let chosen = tree.resource::<Chosen>();
    let place = quests
        .iter()
        .position(|quest| chosen.is_some_and(|chosen| chosen.0 == quest.tag));
    (quests, place.unwrap_or(0))
}

/// The quests at the left, and what is written about the chosen one (`journal_panel.gd`).
pub fn screen() -> Element<Plain> {
    let content = follow(shown, |_, (quests, place)| {
        let Some(chosen) = quests.get(*place) else {
            return Child::from(label("No quests yet").style("Faint"));
        };
        let mut list = column().gap(u(0.25)).expand_x();
        for (is_done, title) in [(false, "Active"), (true, "Finished")] {
            let some = quests.iter().filter(|quest| quest.is_done == is_done);
            let some: Vec<_> = some
                .map(|quest| {
                    let tag = quest.tag.clone();
                    button(&quest.name)
                        .style("Line")
                        .text_align(Align::Start)
                        .ellipsis()
                        .toggle()
                        .on_if(quest.tag == chosen.tag)
                        .name(&quest.tag)
                        .expand_x()
                        .on_press(move |tree, _| _ = tree.insert_resource(Chosen(tag.clone())))
                })
                .collect();
            if !some.is_empty() {
                list = list.child(section_title(title)).children(some);
            }
        }
        let (state, color) = if chosen.is_done {
            ("Finished", COLORS.better)
        } else {
            ("Active", COLORS.label)
        };
        let text = match chosen.text.as_str() {
            "" => "(no text for this entry)",
            text => text,
        };
        let text = label(text).wrap(Wrap::WordSmart).expand_x();
        let name = label(&chosen.name).wrap(Wrap::WordSmart);
        let card = column()
            .gap(u(0.5))
            .expand()
            .child(name.style("Name").expand_x())
            .child(section_title(state).ink(color))
            .child(scroll_down().expand().child(text));
        row()
            .gap(u(1.0))
            .expand()
            .child(scroll_down().expand().stretch(0.8).child(list))
            .child(panel().style("Card").name("quest").expand().child(card))
            .into()
    });
    workspace(
        "Journal",
        row().expand_x().child(spacer()).child(close_button()),
        content.expand(),
    )
    .name("journal")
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

pub fn log() -> Element<Plain> {
    let content = follow(
        |tree| {
            tree.resource::<Play>()
                .map(|play| play.stepper.message_log())
                .unwrap_or_default()
        },
        |_, lines| {
            // The newest is what one looks for.
            let lines = lines
                .iter()
                .rev()
                .map(|line| label(line).wrap(Wrap::WordSmart).expand_x());
            scroll_down()
                .name("messages")
                .behavior(Scrolls)
                .expand()
                .child(column().gap(2.0).expand_x().children(lines))
        },
    );
    workspace(
        "Messages",
        row().expand_x().child(spacer()).child(close_button()),
        content.expand(),
    )
    .name("log")
}
