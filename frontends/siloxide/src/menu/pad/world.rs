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

/// How [`FACE`] is written.
const FACE_TEXTS: [&str; 4] = ["A", "B", "X", "Y"];

/// How the button for an action is written. Empty for what has none.
pub fn text_of(action: &str) -> &'static str {
    match action {
        "quick_shield" => return "RT+Right",
        // It is on the wheel.
        "toggle_stealth" => return "LT",
        _ => {}
    }
    let own = ACTIONS.iter().find(|(_, own)| *own == action);
    match own.map(|(button, _)| button) {
        Some(PadButton::East) => "B",
        Some(PadButton::West) => "X",
        Some(PadButton::North) => "Y",
        Some(PadButton::LeftShoulder) => "LB",
        Some(PadButton::RightShoulder) => "RB",
        Some(PadButton::DpadUp) => "Up",
        Some(PadButton::DpadRight) => "Right",
        Some(PadButton::DpadLeft) => "Left",
        Some(PadButton::Back) => "View",
        _ => "",
    }
}

/// How the slots of the bar are reached, by whether a power is in each: the first four of both sorts, as in [`press_slot`].
pub fn slot_texts(powers: &[bool]) -> Vec<String> {
    let mut counts = [0, 0];
    let text = |is_power: &bool| {
        let count = &mut counts[usize::from(*is_power)];
        let face = FACE_TEXTS.get(*count);
        *count += 1;
        let trigger = if *is_power { "LT" } else { "RT" };
        face.map_or_else(String::new, |face| format!("{trigger}+{face}"))
    };
    powers.iter().map(text).collect()
}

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

fn has_forms(tree: &Tree) -> bool {
    let play = tree.resource::<Play>();
    play.is_some_and(|play| {
        let leader = play.stepper.leader_id();
        leader.is_some_and(|leader| play.stepper.forms_of(leader).is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_four_attacks_and_powers_have_buttons() {
        let powers = [false, true, false, false, true, false, false];
        let texts = ["RT+A", "LT+A", "RT+B", "RT+X", "LT+B", "RT+Y", ""];
        assert_eq!(slot_texts(&powers), texts);
        assert!(
            ACTIONS
                .iter()
                .all(|(_, action)| !text_of(action).is_empty())
        );
        assert_eq!(text_of("open_bar_picker"), "");
    }
}
