// SPDX-License-Identifier: GPL-3.0-or-later
//! What the buttons do in the world.

use siloxide::input::{Modifiers, PadButton};
use siloxide::prelude::*;

use super::bindings::{self, Bindings};
use super::{Pad, Side, hub, press as press_action, press_with};
use crate::keys;
use crate::menu::aim;
use crate::play::Play;
use crate::ui::hud::{self, commands::Use, fight};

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
pub fn text_of(action: &str, bindings: &Bindings) -> &'static str {
    match action {
        "quick_shield" => "RT+Right",
        // It is on the wheel.
        "toggle_stealth" => "LT",
        _ => bindings
            .button(action)
            .and_then(bindings::label)
            .unwrap_or_default(),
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

/// Whether a button stands for a slot of the bar just now, as a trigger is held.
pub fn is_chord(tree: &Tree, button: PadButton) -> bool {
    let pad = tree.resource::<Pad>();
    FACE.contains(&button) && pad.is_some_and(|pad| pad.chord.is_some())
}

pub fn press(tree: &mut Tree, button: PadButton) {
    let Some(pad) = tree.resource::<Pad>() else {
        return;
    };
    let (chord, [left, right]) = (pad.chord, pad.triggers);
    let action = pad.bindings.action(button);
    let face = FACE.iter().position(|one| *one == button);
    if let Some((face, side)) = face.zip(chord) {
        press_slot(tree, side, face);
        return;
    }
    let armed = armed(tree);
    let by = match button {
        PadButton::LeftShoulder => Some(-1),
        PadButton::RightShoulder => Some(1),
        _ => None,
    };
    match (button, armed, by) {
        (PadButton::DpadRight, ..) if right => press_action(tree, "quick_shield"),
        (PadButton::DpadUp, ..) if left && has_forms(tree) => press_action(tree, "open_forms"),
        (PadButton::Start, ..) => hub::open(tree),
        // The lower button confirms what is aimed, whatever else it does.
        (PadButton::South, Some(_), _) => aim::act(tree, Modifiers::default()),
        // With something aimed the shoulder buttons choose whom it is for.
        (_, Some(Use::Give(_)), Some(by)) => step_member(tree, by),
        (_, Some(Use::Throw(..)), Some(by)) => fight::step_target(tree, by),
        _ => match action {
            Some(action) => press_action(tree, action),
            None => match button {
                PadButton::South => aim::act(tree, Modifiers::default()),
                PadButton::East => press_action(tree, "clear_last_order"),
                PadButton::RightStick => {
                    if let Some(pad) = tree.resource_mut::<Pad>() {
                        pad.goes_behind = true;
                    }
                }
                _ => {}
            },
        },
    }
}

/// What waits for the player to show on whom.
fn armed(tree: &Tree) -> Option<Use> {
    let fight = tree.resource::<fight::Fight>()?;
    fight.armed.as_ref().map(|armed| armed.what)
}

/// Give what is aimed to the next of the party after the leader, or to the one before.
fn step_member(tree: &mut Tree, by: isize) {
    let Some(fight) = tree.resource::<fight::Fight>() else {
        return;
    };
    let rows = &fight.rows;
    let leader = rows.iter().position(|row| row.leader).unwrap_or_default() as isize;
    let count = rows.len() as isize;
    let next = (1..count)
        .map(|step| &rows[(leader + by * step).rem_euclid(count) as usize])
        .find(|row| row.alive)
        .and_then(|row| row.entity);
    match next {
        Some(next) => _ = fight::give(tree, next),
        None => {
            if let Some(fight) = tree.resource_mut::<fight::Fight>() {
                fight.say("No one else to give it to", true);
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
        let usual = Bindings::default();
        assert!(
            bindings::REBINDABLE
                .iter()
                .all(|(action, _)| !text_of(action, &usual).is_empty())
        );
        assert_eq!(text_of("open_bar_picker", &usual), "");
    }
}
