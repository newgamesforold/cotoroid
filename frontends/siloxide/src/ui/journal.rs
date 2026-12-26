// SPDX-License-Identifier: GPL-3.0-or-later
//! The journal, and the log of everything that happened.

use siloxide::prelude::*;

use super::{close_button, section_title, workspace};
use crate::play::Play;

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

pub fn screen() -> Element<Panel> {
    let content = follow(
        |tree| tree.resource::<Play>().map(quests).unwrap_or_default(),
        |_, quests| {
            if quests.is_empty() {
                return Child::from(label("Nothing is written here yet.").style("Faint"));
            }
            let mut list = column().gap(4.0).expand_x();
            for (is_done, title) in [(false, "Current"), (true, "Completed")] {
                let mut some = quests
                    .iter()
                    .filter(|quest| quest.is_done == is_done)
                    .peekable();
                if some.peek().is_none() {
                    continue;
                }
                list = list.child(section_title(title));
                list = list.children(some.map(|quest| {
                    let text = label(&quest.text).wrap(Wrap::WordSmart).expand_x();
                    section(&quest.name, margin(8.0).child(text))
                        .name(&quest.tag)
                        .folded(is_done)
                }));
            }
            scroll_down().expand().child(list).into()
        },
    );
    workspace(
        "Journal",
        row().child(spacer()).child(close_button()),
        content.expand(),
    )
    .name("journal")
}

pub fn log() -> Element<Panel> {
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
                .expand()
                .child(column().gap(2.0).expand_x().children(lines))
        },
    );
    workspace(
        "Messages",
        row().child(spacer()).child(close_button()),
        content.expand(),
    )
    .name("log")
}
