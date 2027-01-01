// SPDX-License-Identifier: GPL-3.0-or-later
//! What is known of the mod that is selected: its options and its texts. And, beside that, which mods get in the way of
//! each other.

use std::collections::BTreeMap;

use siloxide::prelude::*;

use super::model::{Choice, Mod};
use super::page::small;
use super::{Check, Mods, Tab, act};
use crate::ui::theme::{COLORS, SIZE};

/// How many conflicts are listed, and how much of a text is shown.
const CONFLICTS: usize = 250;
const LETTERS: usize = 60_000;

pub fn pane(mods: &Mods) -> Element<Column> {
    let group = ButtonGroup::new();
    let conflicts = mods.plan.as_ref().map_or_else(
        || "Conflicts".to_owned(),
        |plan| format!("Conflicts ({})", plan.conflict_count),
    );
    let tab = |text: &str, name: &str, tab: Tab| {
        button(text)
            .style("Tab")
            .name(name)
            .toggle()
            .group(&group)
            .on_if(mods.tab == tab)
            .expand_x()
            .on_press(move |tree, _| {
                act(tree, |mods| {
                    mods.tab = tab;
                    mods.changes += 1;
                });
            })
    };
    let content = column().gap(0.4 * SIZE).expand_x();
    let content = match mods.tab {
        Tab::Mod => about(mods, content),
        Tab::Conflicts => conflicts_of(mods, content),
    };
    let mut beside_bar = margin(0.0).expand_x();
    beside_bar = beside_bar.with(|margin| margin.0.right = 0.6 * SIZE);
    column()
        .gap(0.6 * SIZE)
        .child(
            row()
                .gap(0.4 * SIZE)
                .child(tab("Mod", "tab mod", Tab::Mod))
                .child(tab(&conflicts, "tab conflicts", Tab::Conflicts)),
        )
        .child(separator(Axis::X))
        .child(
            scroll_down()
                .name("mod")
                .expand_y()
                .child(beside_bar.child(content)),
        )
}

fn heading(text: &str) -> Element<Label> {
    label(text).style("Subheading")
}

fn about(mods: &Mods, content: Element<Column>) -> Element<Column> {
    let model = mods.model.as_ref();
    let Some(own) = model.and_then(|model| model.find(&mods.selected)) else {
        return content.child(small(
            "Select a mod to see its options and readme.",
            COLORS.text_2,
        ));
    };
    let mut parts = vec![own.kind().to_owned()];
    let badges = own.badges.iter().map(|badge| {
        if badge.detail.is_empty() {
            badge.badge.clone()
        } else {
            format!("{}: {}", badge.badge, badge.detail)
        }
    });
    let badges = badges.collect::<Vec<_>>().join("  ");
    if !badges.is_empty() {
        parts.push(badges);
    }
    let mut content = content
        .child(label(&own.name).style("Name").wrap(Wrap::WordSmart))
        .child(small(&parts.join("  |  "), COLORS.text_2));
    if own.needs_choice {
        let text = "Choose one of the exclusive options below, then enable the mod.";
        content = content.child(small(text, COLORS.worse));
    }
    if !own.options.is_empty() {
        let mut groups = BTreeMap::new();
        let rows = own.options.iter();
        let rows = rows.map(|choice| option(own, choice, &mut groups, mods.is_locked()));
        let rows: Vec<_> = rows.collect();
        content = content.child(heading("Options")).children(rows);
    }
    if !own.readmes.is_empty() {
        let readmes = own.readmes.iter().map(|path| {
            let (name, file) = (own.name.clone(), path.clone());
            button(path)
                .style("Line")
                .text_align(Align::Start)
                .tooltip(path)
                .on_press(move |tree, _| act(tree, |mods| mods.read(&name, &file)))
        });
        content = content.child(heading("Readme")).children(readmes);
    }
    if let Some((_, text)) = mods.readme.as_ref().filter(|(name, _)| *name == own.name) {
        content = content
            .child(separator(Axis::X))
            .child(small(text, COLORS.text).name("readme"));
    }
    content
}

fn option(
    own: &Mod,
    choice: &Choice,
    groups: &mut BTreeMap<String, ButtonGroup>,
    is_locked: bool,
) -> Element<Column> {
    let (name, id) = (own.name.clone(), choice.id.clone());
    let (is_on, is_single) = (choice.chosen, choice.exclusive_group.is_some());
    let tick = if let Some(group) = &choice.exclusive_group {
        let group = groups.entry(group.clone()).or_default();
        radio(&choice.label, group)
    } else {
        check_box(&choice.label)
    };
    let tick = tick
        .on_if(is_on)
        .disabled(is_locked)
        .tooltip(&choice.label)
        .on_press(move |tree, _| {
            // One of a group is only turned off by choosing another.
            if is_on && is_single {
                return;
            }
            act(tree, |mods| {
                let own = mods.model.as_ref().and_then(|model| model.find(&name));
                if let Some(ids) = own.map(|own| own.chosen_with(&id, !is_on)) {
                    let answer = mods.manager.set_options(&name, &ids);
                    mods.edited(answer);
                }
            });
        });
    let words = (!choice.description.is_empty()).then(|| small(&choice.description, COLORS.text_2));
    column().child(tick).children(words)
}

impl Mods {
    fn read(&mut self, name: &str, file: &str) {
        let text = match self.manager.readme(name, file) {
            Err(error) => format!("The readme could not be read: {error}"),
            Ok(answer) => {
                let text = answer["text"].as_str().unwrap_or_default();
                let is_cut = answer["truncated"] == true || text.chars().count() > LETTERS;
                let mut shown: String = text.chars().take(LETTERS).collect();
                if shown.trim().is_empty() {
                    "(The readme is empty.)".clone_into(&mut shown);
                } else if is_cut {
                    shown += "\n[cut here]";
                }
                shown
            }
        };
        self.readme = Some((name.to_owned(), text));
        self.changes += 1;
    }
}

fn conflicts_of(mods: &Mods, mut content: Element<Column>) -> Element<Column> {
    if mods.model.as_ref().is_none_or(|model| model.enabled() == 0) {
        return content.child(small("No mods are enabled.", COLORS.text_2));
    }
    if mods.plan.is_none() || mods.check != Check::Done {
        let text = if mods.was_check_cancelled {
            "The check was cancelled. Change anything, or press Refresh, to check again."
        } else {
            "Checking the mods against each other..."
        };
        content = content.child(small(text, COLORS.text_2));
    }
    let Some(plan) = &mods.plan else {
        return content;
    };
    let refused = plan.mods.iter().filter(|one| one.blocks_apply);
    let summary = match plan.conflict_count {
        0 => "No conflicts.".to_owned(),
        count => format!("{count} conflicts. The later mod wins; reorder to change that."),
    };
    let shown = plan.conflicts.iter().take(CONFLICTS);
    let more = plan.conflict_count.saturating_sub(CONFLICTS);
    content
        .children(refused.map(|one| small(&one.problem(), COLORS.worse)))
        .child(label(&summary).wrap(Wrap::WordSmart))
        .children(shown.map(|conflict| small(&conflict.text, COLORS.text_2)))
        .children((more > 0).then(|| small(&format!("... and {more} more."), COLORS.text_2)))
}
