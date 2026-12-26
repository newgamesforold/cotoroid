// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of the swoop bike, in KotOR II: an engine, an accelerator and a frame.

use cotoroid_protocol::{SwoopPartView, SwoopUpgradeScreenView};
use siloxide::prelude::*;

use super::store::sentence;
use super::{ask, section_title, with_play, workspace};
use crate::play::Play;

/// The core counts them like this.
const SLOTS: [&str; 3] = ["Engine", "Accelerator", "Frame"];

pub fn screen() -> Element<Panel> {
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
    workspace("Swoop upgrades", head, content.expand()).name("swoop upgrades")
}

pub fn close(tree: &mut Tree) {
    with_play(tree, |play| {
        _ = play.stepper.close_swoop_upgrade_screen();
    });
}

fn parts(view: &SwoopUpgradeScreenView, name: &str, slot: i32) -> Element<Column> {
    let equipped = view.slots.iter().find(|one| one.slot == slot);
    let equipped = equipped.map(|one| one.equipped);
    // The first part is the one that every swoop comes with. It fits everywhere.
    let fits = |part: &&SwoopPartView| part.row == 0 || part.group == slot;
    let rows = view
        .parts
        .iter()
        .filter(fits)
        .map(|part| part_of(part, slot, equipped == Some(part.row)));
    let rows = column().gap(3.0).expand_x().children(rows);
    column()
        .gap(6.0)
        .name(name)
        .expand()
        .child(section_title(name))
        .child(scroll_down().expand().child(rows))
}

fn part_of(part: &SwoopPartView, slot: i32, is_on: bool) -> Element<ButtonBox> {
    let name = if part.name.is_empty() {
        format!("Part {}", part.row)
    } else {
        part.name.clone()
    };
    let has = is_on || part.held;
    let state = if is_on {
        "Fitted".to_owned()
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
    if !part.description.is_empty() {
        let about = label(&part.description).style("Faint");
        words = words.child(about.wrap(Wrap::WordSmart).expand_x());
    }
    let row = part.row;
    button_box(words)
        .style("Row")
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
                match stepper.swoop_message().rsplit_once(':') {
                    Some((_, why)) => sentence(why.trim()),
                    None => String::new(),
                }
            });
        })
}
