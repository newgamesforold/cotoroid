// SPDX-License-Identifier: GPL-3.0-or-later
//! The jump between the stars after a pick (`galaxy_map_panel.gd`): the stars streak while the page fades away over what
//! the game shows by then. The core has decided before it begins.

use cotoroid_protocol::{CommandId, CommandOutcome};
use siloxide::prelude::*;

use crate::play::Play;
use crate::ui::{Shown, shown};

/// How long it takes, in seconds.
const SECONDS: f32 = 0.6;

/// A pick that the core has not answered yet. On the page.
#[derive(Debug, Clone, Copy)]
pub struct Pick(pub CommandId);

/// The page jumps away. How much of it is left, from 1 to 0. On the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jump(pub f32);

/// Each frame: go on with a jump, and begin one when the core has accepted a pick. The page is moved under `interface`,
/// so that it stays while the game goes on to something else.
pub fn watch(tree: &mut Tree, interface: NodeId, delta: f32) {
    fade(tree, delta);
    start(tree, interface);
}

fn start(tree: &mut Tree, interface: NodeId) {
    let Some((page, Pick(id))) = tree.iter::<Pick>().map(|(node, pick)| (node, *pick)).next()
    else {
        return;
    };
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let Some((_, outcome)) = play.stepper.result(id) else {
        return;
    };
    let is_gone = !play.stepper.galaxy_map_open();
    tree.remove::<Pick>(page);
    // An area that is being read covers everything. Nothing of the map may be left behind it.
    if !matches!(outcome, CommandOutcome::Accepted { .. })
        || !is_gone
        || shown(tree) == Shown::Loading
    {
        return;
    }
    let is_on_page = |focus: NodeId| tree.ancestors(focus).any(|above| above == page);
    if tree.focused().is_some_and(is_on_page) {
        tree.release_focus();
    }
    // The page itself still stops the mouse, so that a click does not go through to the world. Nothing on it answers.
    for child in tree.children(page).to_vec() {
        if let Some(control) = tree.control(child) {
            control.untouchable = true;
        }
    }
    tree.reparent(page, interface);
    // A map that opens anew makes a page of its own with the old name.
    tree.set_name(page, "galaxy jump");
    tree.insert(page, Jump(1.0));
}

fn fade(tree: &mut Tree, delta: f32) {
    let Some((page, Jump(left))) = tree.iter::<Jump>().map(|(node, jump)| (node, *jump)).next()
    else {
        return;
    };
    let left = left - delta / SECONDS;
    let is_open = (tree.resource::<Play>()).is_some_and(|play| play.stepper.galaxy_map_open());
    if left <= 0.0 || is_open || shown(tree) == Shown::Loading {
        tree.free(page);
        return;
    }
    tree.insert(page, Jump(left));
    if let Some(control) = tree.control(page) {
        control.tint = Color::WHITE.with_alpha((left * 255.0).round() as u8);
    }
}
