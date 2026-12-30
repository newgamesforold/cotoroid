// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the settings about the gamepad (the gamepad's part of `controls_page.gd`): which button does what, where the
//! player may choose another one, and what is fixed.

use siloxide::input::{Key, PadButton};
use siloxide::prelude::*;

use super::{Pad, bindings};
use crate::keys::ACTIONS;
use crate::ui::theme::SIZE;

/// What the buttons and chords do that stay as they are.
const FIXED: [(&str, &str); 14] = [
    ("Move", "L Stick"),
    ("Look; aim a throw", "R Stick"),
    ("Act on the soft target; confirm", "A"),
    ("Close, cancel", "B"),
    ("Recentre the camera", "R3"),
    ("Open the hub (screens)", "Start"),
    ("Switch screens, sections", "LB / RB"),
    ("Aim at a party member or an enemy", "LB / RB"),
    ("Weapon slot 1-4 (hold RT)", "RT+A B X Y"),
    ("Force slot 1-4 (hold LT)", "LT+A B X Y"),
    ("Force wheel (hold LT)", "LT+R Stick"),
    ("Shield", "RT+Right"),
    ("Force forms (KotOR II)", "LT+Up"),
    ("Walk (click)", "L3"),
];

const NOTE: &str = "Click a button, then press the new one on the gamepad (Start cancels). The chords, the wheel and the screens \
                    are fixed.";

/// The page's own state. A resource of the tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rebinding {
    /// The action whose new button is awaited.
    waits: Option<&'static str>,
    /// A button that another action has, until the player has said what to do.
    asks: Option<(&'static str, PadButton, &'static str)>,
    status: String,
    is_bad: bool,
    /// Escape was pressed to stop waiting. The key is to do nothing else.
    took_escape: bool,
}

/// Whether the Escape that is pressed now has stopped the waiting, since this was asked last.
pub fn take_escape(tree: &mut Tree) -> bool {
    let state = tree.resource_mut::<Rebinding>();
    state.is_some_and(|state| std::mem::take(&mut state.took_escape))
}

fn title(action: &str) -> &'static str {
    let own = ACTIONS.iter().find(|own| own.name == action);
    own.map_or("", |own| own.title)
}

fn state(tree: &mut Tree, change: impl FnOnce(&mut Rebinding)) {
    if let Some(state) = tree.resource_mut::<Rebinding>() {
        change(state);
    }
}

fn say(tree: &mut Tree, text: String, is_bad: bool) {
    state(tree, |state| (state.status, state.is_bad) = (text, is_bad));
}

/// Change the buttons, keep them and say what was done.
fn change(tree: &mut Tree, done: String, act: impl FnOnce(&mut bindings::Bindings)) {
    let Some(pad) = tree.resource_mut::<Pad>() else {
        return;
    };
    act(&mut pad.bindings);
    let kept = pad.bindings.clone();
    state(tree, |state| (state.waits, state.asks) = (None, None));
    match bindings::save(tree, &kept) {
        Ok(()) => say(tree, done, false),
        Err(error) => {
            let text = format!("{done} (not saved: {error}: the change holds for this run only)");
            say(tree, text, true);
        }
    }
}

fn choose(tree: &mut Tree, action: &'static str) {
    let is_again = tree
        .resource::<Rebinding>()
        .is_some_and(|state| state.waits == Some(action));
    state(tree, |state| {
        state.asks = None;
        state.waits = (!is_again).then_some(action);
    });
    let text = if is_again {
        "Cancelled.".to_owned()
    } else {
        let title = title(action);
        format!("Press the new button on the gamepad for \"{title}\" (Start cancels).")
    };
    say(tree, text, false);
}

fn cancel(tree: &mut Tree, why: &str) {
    state(tree, |state| (state.waits, state.asks) = (None, None));
    say(tree, why.to_owned(), false);
}

fn give(tree: &mut Tree, action: &'static str, button: PadButton) {
    let Some(label) = bindings::label(button) else {
        state(tree, |state| state.waits = None);
        say(tree, "That button cannot be assigned.".to_owned(), true);
        return;
    };
    let mut trial = tree
        .resource::<Pad>()
        .map(|pad| pad.bindings.clone())
        .unwrap_or_default();
    match trial.assign(action, button) {
        Ok(()) => {
            let done = format!("\"{}\" is now {label}.", title(action));
            change(tree, done, |own| *own = trial);
        }
        Err(other) => {
            state(tree, |state| {
                (state.waits, state.asks) = (None, Some((action, button, other)));
            });
            say(
                tree,
                format!("{label} is also bound to {}.", title(other)),
                true,
            );
        }
    }
}

fn settle(tree: &mut Tree, swaps: bool) {
    let Some((action, button, other)) = tree.resource::<Rebinding>().and_then(|state| state.asks)
    else {
        return;
    };
    let label = bindings::label(button).unwrap_or_default();
    let what = if swaps {
        "took its old button"
    } else {
        "was cleared"
    };
    let done = format!(
        "\"{}\" is now {label}; \"{}\" {what}.",
        title(action),
        title(other)
    );
    change(tree, done, |own| own.take(action, button, swaps));
}

/// Take what is pressed while a button is awaited. Returns whether that was so.
pub fn catch(tree: &mut Tree, event: &InputEvent) -> bool {
    let waits = tree.resource::<Rebinding>().and_then(|state| state.waits);
    let Some(action) = waits else { return false };
    // The page was left.
    if tree.find_anywhere(tree.root(), "gamepad page").is_none() {
        state(tree, |state| *state = Rebinding::default());
        return false;
    }
    match event {
        InputEvent::PadButton {
            button, pressed, ..
        } => {
            if *pressed && *button == PadButton::Start {
                cancel(tree, "Cancelled. (Start cancels a gamepad capture.)");
            } else if *pressed {
                give(tree, action, *button);
            }
            true
        }
        InputEvent::PadAxis { .. } => true,
        event if event.is_press(Key::Escape) => {
            cancel(tree, "Cancelled. (Start cancels a gamepad capture.)");
            state(tree, |state| state.took_escape = true);
            true
        }
        _ => false,
    }
}

/// The page.
pub fn page(tree: &mut Tree) -> Element<Column> {
    tree.insert_resource(Rebinding::default());
    let rows = follow(
        |tree| {
            let bindings = tree.resource::<Pad>().map(|pad| pad.bindings.clone());
            (
                bindings.unwrap_or_default(),
                tree.resource::<Rebinding>().cloned().unwrap_or_default(),
            )
        },
        |_, (bindings, state)| {
            let mut list = column().gap(4.0).expand_x();
            for (action, _) in bindings::REBINDABLE {
                list = list.child(line(bindings, state, action));
                if let Some((asking, button, other)) = state.asks
                    && asking == action
                {
                    list = list.child(question(button, other));
                }
            }
            let reset = button("Reset the gamepad buttons")
                .style("Choice")
                .name("pad_reset_all")
                .on_press(|tree, _| {
                    let done = "Gamepad buttons back to the defaults.".to_owned();
                    change(tree, done, bindings::Bindings::reset_all);
                });
            list = list
                .child(row().child(reset))
                .child(label("Fixed").style("Subheading"));
            for (what, buttons) in FIXED {
                let fixed = row()
                    .gap(12.0)
                    .child(label(what).expand_x())
                    .child(label(buttons).style("Faint"));
                list = list.child(fixed);
            }
            list
        },
    );
    let status = follow(
        |tree| {
            let state = tree.resource::<Rebinding>();
            state.map(|state| (state.status.clone(), state.is_bad))
        },
        |_, status| {
            let (status, is_bad) = status.clone().unwrap_or_default();
            label(&status)
                .name("pad status")
                .style(if is_bad { "Error" } else { "Good" })
                .wrap(Wrap::WordSmart)
                .expand_x()
        },
    );
    column()
        .name("gamepad page")
        .gap(8.0)
        .expand()
        .child(label("Gamepad").uppercase().style("Subheading"))
        .child(label(NOTE).style("Faint").wrap(Wrap::WordSmart).expand_x())
        .child(status)
        .child(separator(Axis::X))
        .child(scroll_down().expand().child(rows.expand_x()))
}

fn line(bindings: &bindings::Bindings, state: &Rebinding, action: &'static str) -> Element<Row> {
    let text = if state.waits == Some(action) {
        "press a button..."
    } else {
        let button = bindings.button(action);
        button.and_then(bindings::label).unwrap_or("(none)")
    };
    let choice = button(text)
        .style("Choice")
        .name(&format!("pad_{action}"))
        .min_width(SIZE * 10.0)
        .on_press(move |tree, _| choose(tree, action));
    let reset = button("x")
        .style("Choice")
        .name(&format!("pad_{action}_reset"))
        .label("Back to the default")
        .disabled(bindings.is_usual(action))
        .on_press(move |tree, _| {
            let done = format!("\"{}\": gamepad button back to the default.", title(action));
            change(tree, done, |own| own.reset(action));
        });
    row()
        .gap(8.0)
        .expand_x()
        .child(label(title(action)).expand_x().align_y(Align::Center))
        .child(choice)
        .child(reset)
}

fn question(taken: PadButton, other: &str) -> Element<Column> {
    let label_of = bindings::label(taken).unwrap_or_default();
    let other = title(other);
    let text =
        format!("{label_of} is also bound to \"{other}\". Swap the two, or clear \"{other}\"?");
    let answers = row()
        .gap(8.0)
        .child(
            button("Swap")
                .style("Choice")
                .name("pad_swap")
                .on_press(|tree, _| settle(tree, true)),
        )
        .child(
            button(&format!("Clear {other}"))
                .style("Choice")
                .name("pad_clear_other")
                .on_press(|tree, _| settle(tree, false)),
        )
        .child(
            button("Cancel")
                .style("Choice")
                .name("pad_cancel")
                .on_press(|tree, _| cancel(tree, "Cancelled.")),
        );
    column()
        .gap(4.0)
        .expand_x()
        .child(label(&text).style("Error").wrap(Wrap::WordSmart).expand_x())
        .child(answers)
}
