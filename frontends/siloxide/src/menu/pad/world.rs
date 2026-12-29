// SPDX-License-Identifier: GPL-3.0-or-later
//! What the buttons do in the world.

use siloxide::input::{Modifiers, PadButton};
use siloxide::prelude::*;

use super::{Pad, Side, hub, press as press_action, press_with};
use crate::keys;
use crate::menu::aim;
use crate::play::Play;
use crate::ui::hud;

/// What a button does by itself, as the action whose key it presses.
const ACTIONS: [(PadButton, &str); 9] = [
    (PadButton::East, "clear_last_order"),
    (PadButton::West, "attack_target"),
    (PadButton::North, "next_party_member"),
    (PadButton::LeftShoulder, "previous_target"),
    (PadButton::RightShoulder, "next_target"),
    (PadButton::DpadUp, "quick_item_1"),
    (PadButton::DpadRight, "quick_item_2"),
    (PadButton::DpadLeft, "quick_throw"),
    (PadButton::Back, "tactical_pause"),
];

/// The buttons that stand for the first four slots while a trigger is held.
const FACE: [PadButton; 4] = [
    PadButton::South,
    PadButton::East,
    PadButton::West,
    PadButton::North,
];

pub fn press(tree: &mut Tree, button: PadButton) {
    let Some(pad) = tree.resource::<Pad>() else {
        return;
    };
    let (chord, [left, right]) = (pad.chord, pad.triggers);
    let face = FACE.iter().position(|one| *one == button);
    if let Some((face, side)) = face.zip(chord) {
        press_slot(tree, side, face);
        return;
    }
    match button {
        PadButton::DpadRight if right => press_action(tree, "quick_shield"),
        PadButton::DpadUp if left && has_forms(tree) => press_action(tree, "open_forms"),
        PadButton::South => aim::act(tree, Modifiers::default()),
        PadButton::Start => hub::open(tree),
        PadButton::RightStick => {
            if let Some(pad) = tree.resource_mut::<Pad>() {
                pad.goes_behind = true;
            }
        }
        _ => {
            let action = ACTIONS.iter().find(|(own, _)| *own == button);
            if let Some((_, action)) = action {
                press_action(tree, action);
            }
        }
    }
}

/// One of the first four attacks on the bar, or of its first four powers. It goes into the queue.
fn press_slot(tree: &mut Tree, side: Side, face: usize) {
    let powers = hud::powers_on_bar(tree);
    let own = powers
        .iter()
        .enumerate()
        .filter(|(_, is_power)| **is_power == (side == Side::Left));
    let place = own.map(|(place, _)| place).nth(face);
    if let Some(place) = place {
        press_with(tree, &keys::slot(place), true);
    }
}

pub fn knows_powers(tree: &Tree) -> bool {
    let play = tree.resource::<Play>();
    play.is_some_and(|play| {
        let leader = play.stepper.leader_id();
        leader.is_some_and(|leader| !play.stepper.powers(leader).is_empty())
    })
}

fn has_forms(tree: &Tree) -> bool {
    let play = tree.resource::<Play>();
    play.is_some_and(|play| {
        let leader = play.stepper.leader_id();
        leader.is_some_and(|leader| play.stepper.forms_of(leader).is_some())
    })
}
