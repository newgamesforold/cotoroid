// SPDX-License-Identifier: GPL-3.0-or-later
//! What a box holds, beside the view of the world: to take it out, or to put something in.

use cotoroid_protocol::ItemId;
use siloxide::prelude::*;

use super::bay::Frame;
use super::inventory::{Thing, thing};
use super::item_tip::About;
use super::kit::{Line, u};
use super::{complain, hints, hud, icons, member, with_play};
use crate::play::Play;

/// How high a line is.
const LINE: f32 = 3.4;

/// A thing in a list, with what is told about it when the mouse rests on it.
#[must_use]
pub fn line_of(tree: &Tree, thing: &Thing, side: &str) -> Element<ButtonBox> {
    let line = Line {
        name: thing.good.text(),
        icon: thing.icon.clone(),
        below: thing.good.kind(),
        side: side.to_owned(),
        ..Line::default()
    };
    let told = thing.clone();
    line.element(tree, u(LINE))
        .name(&thing.good.name)
        .expand_x()
        .tooltip_with(move |tree, tip| tell(tree, tip, &told))
}

/// A thing in a list with buttons or other widgets at the end of its line.
#[must_use]
pub fn line_with(tree: &Tree, thing: &Thing, beside: impl Into<Child>) -> Element<ButtonBox> {
    let mut line = row().gap(u(0.67)).expand_x();
    if let Some(icon) = icons::icon(tree, thing.icon.as_deref(), u(2.0)) {
        line = line.child(icon);
    }
    let name = label(&thing.good.text())
        .ellipsis()
        .expand_x()
        .align_y(Align::Center);
    let told = thing.clone();
    button_box(line.child(name).child(beside))
        .style("Line")
        .name(&thing.good.name)
        .label(&thing.good.name)
        .expand_x()
        .tooltip_with(move |tree, tip| tell(tree, tip, &told))
}

fn tell(tree: &mut Tree, tip: NodeId, thing: &Thing) {
    if let Some(play) = tree.resource::<Play>() {
        let about = About::beside_worn(play, member(tree), thing);
        about.element().add(tree, tip);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    title: String,
    things: Vec<Thing>,
    puts: bool,
    /// The key that takes everything.
    key: String,
}

/// Whether the pack is shown, to put something into the box. A resource of the tree while a box is open.
#[derive(Debug, Default)]
struct Puts(bool);

fn watch(tree: &Tree) -> Option<Shown> {
    let play = tree.resource::<Play>()?;
    let stepper = &play.stepper;
    let shown = stepper.container_shown()?;
    let puts = tree.resource::<Puts>().is_some_and(|puts| puts.0);
    let name = stepper.placeable_name(shown.container);
    let name = name.or_else(|| hud::name_at(stepper, stepper.index_of(shown.container)?));
    let things = if puts {
        // What a story needs cannot be left anywhere.
        let pack = stepper.party_pack();
        let pack = pack.iter().map(|(_, item)| thing(play, item));
        pack.filter(|thing| !thing.good.is_plot).collect()
    } else {
        shown.items.iter().map(|item| thing(play, item)).collect()
    };
    Some(Shown {
        title: name.unwrap_or_else(|| "Container".to_owned()),
        things,
        puts,
        key: hints::take_all(tree),
    })
}

fn move_one(tree: &mut Tree, item: ItemId, puts: bool) {
    let moved = with_play(tree, |play| {
        Some(if puts {
            play.stepper.put_item(item)
        } else {
            play.stepper.take_item(item)
        })
    });
    if let Some(Err(error)) = moved {
        complain(tree, format!("{error:?}"));
    }
}

/// The box that was opened.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    tree.insert_resource(Puts::default());
    let placed = follow(
        |tree| Frame::of(tree.ui_size()).is_tight(),
        |_, is_tight| beside_the_box(*is_tight),
    );
    plain()
        .fill()
        .mouse(MouseFilter::Ignore)
        .child(placed.fill().mouse(MouseFilter::Ignore))
}

/// The panel at the right, so that the box itself can still be seen.
fn beside_the_box(is_tight: bool) -> Element<Plain> {
    let [x, y, width, height] = if is_tight {
        [0.52, 0.04, 0.45, 0.9]
    } else {
        [0.63, 0.1, 0.33, 0.7]
    };
    plain().mouse(MouseFilter::Ignore).child(
        panel()
            .style("Frame")
            .name("container")
            .control(move |control| {
                control.anchors = Rect::new(x, y, width, height);
            })
            .mouse(MouseFilter::Stop)
            .child(follow(watch, content).expand()),
    )
}

/// What is in it, or what can be put into it, and what can be done.
fn content(tree: &mut Tree, shown: &Option<Shown>) -> Child {
    let Some(shown) = shown else {
        return plain().into();
    };
    let puts = shown.puts;
    let count = match shown.things.len() {
        0 => String::new(),
        1 => "1 item".to_owned(),
        count => format!("{count} items"),
    };
    let hint = match (puts, shown.things.is_empty()) {
        (true, _) => "Choose an item of the pack to put it in.",
        (false, false) => "Choose an item to take it.",
        (false, true) => "",
    };
    let rows: Vec<_> = shown
        .things
        .iter()
        .map(|thing| {
            let item = thing.good.id;
            line_of(tree, thing, "").on_press(move |tree, _| move_one(tree, item, puts))
        })
        .collect();
    let list = if rows.is_empty() {
        let why = if puts {
            "(nothing in the pack can be put in)"
        } else {
            "(empty)"
        };
        column().child(label(why).style("Faint"))
    } else {
        column().gap(u(0.25)).expand_x().children(rows)
    };
    let head = row()
        .gap(u(0.8))
        .child(label(&shown.title).style("Heading").ellipsis().expand_x())
        .child(label(&count).style("Faint").align_y(Align::End));
    let take = button("Take all")
        .hint(&shown.key)
        .style("Primary")
        .min_size(0.0, u(2.8))
        .expand_x()
        .disabled(puts || shown.things.is_empty())
        .tooltip(if puts {
            "Choose Put something in again to see what the box holds."
        } else {
            ""
        })
        .on_press(|tree, _| with_play(tree, |play| _ = play.stepper.take_all()));
    let deeds = row()
        .gap(u(0.5))
        .child(
            button("Put in...")
                .style("Choice")
                .toggle()
                .on_if(puts)
                .on_press(move |tree, _| _ = tree.insert_resource(Puts(!puts))),
        )
        .child(spacer())
        .child(button("Close").style("Choice").on_press(|tree, _| {
            with_play(tree, |play| _ = play.stepper.close_container());
        }));
    column()
        .gap(u(0.6))
        .expand()
        .child(head)
        .child(label(hint).style("Faint"))
        .child(scroll_down().expand().child(list))
        .child(take)
        .child(deeds)
        .into()
}
