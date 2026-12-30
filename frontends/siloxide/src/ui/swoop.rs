// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of the swoop bike, in KotOR II: an engine, an accelerator and a frame.

use cotoroid_protocol::{SwoopPartView, SwoopUpgradeScreenView};
use siloxide::prelude::*;

use super::{ask, section_title, with_play, workspace};
use crate::play::Play;

/// The core counts them like this.
const SLOTS: [&str; 3] = ["Engine", "Accelerator", "Frame"];

pub fn screen() -> Element<Plain> {
    let watch = |tree: &Tree| {
        tree.resource::<Play>()
            .and_then(|play| play.stepper.swoop_screen_view())
    };
    let content = follow(watch, |_, view| {
        let slots = view.iter().flat_map(|view| {
            let slots = SLOTS.iter().zip(0..);
            slots.map(move |(name, slot)| parts(view, name, slot))
        });
        row().gap(16.0).expand().children(slots)
    });
    let close = button("Close")
        .style("Choice")
        .on_press(|tree, _| close(tree));
    let head = row().expand_x().child(spacer()).child(close);
    workspace("Upgrade swoop", head, content.expand()).name("swoop upgrades")
}

pub fn close(tree: &mut Tree) {
    with_play(tree, |play| {
        _ = play.stepper.close_swoop_upgrade_screen();
    });
}

fn parts(view: &SwoopUpgradeScreenView, name: &str, slot: i32) -> Element<Column> {
    let equipped = view.slots.iter().find(|one| one.slot == slot);
    let has = equipped.map(|one| {
        let part = view.parts.iter().find(|part| part.row == one.equipped);
        let name = part.map(|part| part.name.as_str());
        let name = name.filter(|name| is_text(name)).unwrap_or("Stock part");
        format!("{name} (level {})", one.level)
    });
    let equipped = equipped.map(|one| one.equipped);
    // The first part is the one that every swoop comes with. It fits everywhere.
    let fits = |part: &&SwoopPartView| part.row == 0 || part.group == slot;
    let rows = view
        .parts
        .iter()
        .filter(fits)
        .map(|part| part_of(part, slot, equipped == Some(part.row)));
    let rows: Vec<_> = rows.collect();
    let is_empty = rows.is_empty();
    let mut rows = column().gap(3.0).expand_x().children(rows);
    if is_empty {
        rows = rows.child(label("No parts fit this slot").style("Faint"));
    }
    column()
        .gap(6.0)
        .name(name)
        .expand()
        .child(section_title(name))
        .children(has.map(|has| label(&has).style("Name").wrap(Wrap::WordSmart).expand_x()))
        .child(
            panel()
                .style("Card")
                .expand()
                .child(scroll_down().expand().child(rows)),
        )
}

fn part_of(part: &SwoopPartView, slot: i32, is_on: bool) -> Element<ButtonBox> {
    let name = if is_text(&part.name) {
        part.name.clone()
    } else if part.row == 0 {
        "Stock part".to_owned()
    } else {
        format!("Part {}", part.row)
    };
    let has = is_on || part.held;
    let state = if is_on {
        "Equipped".to_owned()
    } else if has {
        format!("Level {}", part.level)
    } else {
        format!("Level {}, not owned", part.level)
    };
    let head = row()
        .gap(10.0)
        .child(label(&name).ellipsis().expand_x())
        .child(label(&state).style(if is_on { "Gold" } else { "Faint" }));
    let mut words = column().gap(2.0).expand_x().child(head);
    if is_text(&part.description) {
        let about = label(&part.description).style("Faint");
        words = words.child(about.wrap(Wrap::WordSmart).expand_x());
    }
    let row = part.row;
    button_box(words)
        .style("Line")
        .name(&name)
        .label(&name)
        .expand_x()
        .toggle()
        .on_if(is_on)
        .disabled(!has)
        .on_press(move |tree, _| {
            let id = with_play(tree, |play| Some(play.stepper.equip_swoop_part(slot, row)));
            // The stepper has read the answer before anyone asks here.
            ask(tree, id, |stepper, _| {
                refusal(stepper.swoop_message()).to_owned()
            });
        })
}

/// Whether the table has words for players here. Where it has none, there is nothing, a number that no text belongs to, or the
/// name that a row has for whoever made the table.
fn is_text(words: &str) -> bool {
    let words = words.trim();
    !words.is_empty() && !words.starts_with("Bad StrRef") && !words.contains('_')
}

/// Why a part was not fitted. Nothing if it was.
fn refusal(message: &str) -> &'static str {
    let reasons = [
        ("wrong_slot", "That part does not fit this slot."),
        ("not_held", "You do not have that part."),
        ("not_listed", "That part is not available."),
        ("no_swoop_upgrade_screen", "The upgrade screen is not open."),
    ];
    if message.is_empty() {
        return "";
    }
    let known = reasons.iter().find(|(name, _)| message.contains(name));
    known.map_or("That part could not be fitted.", |(_, words)| words)
}

#[cfg(test)]
mod tests {
    use super::refusal;

    #[test]
    fn a_part_that_does_not_fit_says_so() {
        assert_eq!(refusal(""), "");
        assert_eq!(refusal("rejected: not_held"), "You do not have that part.");
        assert_eq!(refusal("rejected: other"), "That part could not be fitted.");
    }
}
