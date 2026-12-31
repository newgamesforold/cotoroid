// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of the swoop bike, in KotOR II: an engine, an accelerator and a frame.

use cotoroid_protocol::{SwoopPartView, SwoopUpgradeScreenView};
use siloxide::prelude::*;

use super::backdrop;
use super::bay::{self, Put, Spot, around};
use super::kit::u;
use super::{ask, page, with_play};
use crate::play::Play;

/// The core counts them like this.
const SLOTS: [&str; 3] = ["Engine", "Accelerator", "Frame"];

pub fn screen() -> Element<Plain> {
    let watch = |tree: &Tree| {
        tree.resource::<Play>()
            .and_then(|play| play.stepper.swoop_screen_view())
    };
    let mut body = around();
    for (name, slot) in SLOTS.iter().zip(0..) {
        let spot = third(slot);
        let content = follow(watch, move |_, view| match view {
            Some(view) => parts(view, name, slot),
            None => column().name(name),
        });
        body = body.put(&spot, spot.panel("Sheet", u(1.0), content.expand()));
    }
    let close = button("Close")
        .style("Choice")
        .on_press(|tree, _| close(tree));
    let head = row().expand_x().child(spacer()).child(close);
    page::page("Upgrade swoop", head, backdrop::plainly(), body).name("swoop upgrades")
}

/// One of three panels side by side.
fn third(at: i32) -> Spot {
    Spot::straight(move |frame| {
        let left = frame.left + frame.margin();
        let wide = (frame.right - frame.margin() - left - 2.0 * u(bay::GAP)) / 3.0;
        let start = left + (wide + u(bay::GAP)) * at as f32;
        Rect {
            min: Vec2::new(start, frame.top()),
            max: Vec2::new(start + wide, frame.foot()),
        }
    })
    .broad([at == 0, at == 2, at == 2, at == 0])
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
    let mut rows = column().gap(u(0.25)).expand_x().children(rows);
    if is_empty {
        rows = rows.child(label("No parts fit this slot").style("Second"));
    }
    column()
        .gap(u(0.6))
        .name(name)
        .expand()
        .child(label(name).style("Caption"))
        .children(has.map(|has| label(&has).style("Item").wrap(Wrap::WordSmart).expand_x()))
        .child(scroll_down().expand().child(rows))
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
        .gap(u(0.6))
        .child(label(&name).style("Strong").ellipsis().expand_x())
        .child(label(&state).style(if is_on { "Gold" } else { "Faint" }));
    let mut words = column().gap(u(0.2)).expand_x().child(head);
    if is_text(&part.description) {
        let about = label(&part.description).style("Faint");
        words = words.child(about.wrap(Wrap::WordSmart).expand_x());
    }
    let row = part.row;
    let why = if has {
        ""
    } else {
        "You do not have this part."
    };
    crate::ui::kit::row_box(margin(u(0.4)).expand_x().child(words), is_on, !has)
        .tooltip(why)
        .name(&name)
        .label(&name)
        .expand_x()
        .toggle()
        .on_if(is_on)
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
