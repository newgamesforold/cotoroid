// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing with a gamepad: the rules of `gamepad.gd`, `pad_input.gd` and `pad_hub.gd`.
//!
//! In the world this takes every button before the interface does. A button does what a key does, by pressing that key, so
//! it follows when the player gives something another key. The sticks are held here for the area to ask for. Over the world
//! the interface moves the focus by itself, and only what it leaves over comes here.

pub mod bindings;
mod hub;
pub mod page;
mod wheel;
mod world;

use std::time::Duration;

use siloxide::input::{Binding, Key, PadAxis, PadButton, PadId, Trigger};
use siloxide::prelude::*;
use siloxide::ui::Control;

use super::{aim, title};
use crate::play::Play;
use crate::story::skip::takes_escape;
use crate::ui::hud::{self, fight};
use crate::ui::{Page, Shown, inventory, pazaak, shown, store};

/// How far a stick has to be pushed before it counts.
const DEAD: f32 = 0.25;
/// And until someone goes that way.
const PUSH: f32 = 0.35;
/// Pushed less than this, the leader walks.
const WALK_BELOW: f32 = 0.7;
/// The right stick as far as it goes, in pixels of the mouse in a second.
pub const LOOK: f32 = 700.0;
/// A trigger is held from the first on, and let go of below the second.
const TRIGGERS: [f32; 2] = [0.5, 0.3];
/// Longer than this, a button is held and not tapped: the left stick, and down on the cross.
const STICK_HELD: Duration = Duration::from_millis(250);
const DOWN_HELD: Duration = Duration::from_millis(400);
/// How often it is seen to that something has the focus where one chooses with the gamepad.
const LOOKS: f32 = 0.1;

/// What a stick does in place of keys, in the order in which [`Pad::held`] has it.
const MOVES: [&str; 5] = [
    "move_forward",
    "move_back",
    "strafe_left",
    "strafe_right",
    "walk",
];

/// What the gamepad does just now. A resource of the tree.
#[derive(Debug, Default)]
pub struct Pad {
    held: [bool; 5],
    goes_behind: bool,
    /// The left and the right trigger.
    triggers: [bool; 2],
    /// Which of them was pulled last, while it is held.
    chord: Option<Side>,
    walks: bool,
    wheel: Option<wheel::Open>,
    /// Which power of a line is cast, by character and line.
    tiers: std::collections::BTreeMap<(String, i32), i32>,
    hub: hub::Hub,
    /// Which button does what, where the player has chosen.
    pub bindings: bindings::Bindings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The powers.
    Left,
    /// The weapons.
    Right,
}

/// Whether a stick holds this movement.
pub fn holds(tree: &Tree, action: &str) -> bool {
    let pad = tree.resource::<Pad>();
    let place = MOVES.iter().position(|name| *name == action);
    pad.zip(place).is_some_and(|(pad, place)| pad.held[place])
}

/// Whether the camera is to go behind the leader since this was asked last.
pub fn take_goes_behind(tree: &mut Tree) -> bool {
    let pad = tree.resource_mut::<Pad>();
    pad.is_some_and(|pad| std::mem::take(&mut pad.goes_behind))
}

/// Listen to gamepads for as long as the program runs.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    tree.insert_resource(Pad {
        bindings: bindings::load(tree),
        ..Pad::default()
    });
    tree.insert_resource(page::Rebinding::default());
    let node = tree.spawn(parent, "gamepad");
    tree.attach(node, Listener::default());
}

/// Who has the gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    World,
    Talk,
    /// Nobody: something is only being read.
    Nobody,
    /// A screen of the interface.
    Screen,
}

fn owner(tree: &Tree) -> Owner {
    if tree.is_modal() || hud::menu::is_open(tree) {
        return Owner::Screen;
    }
    if tree.resource::<Play>().is_none() {
        return Owner::Screen;
    }
    match shown(tree) {
        Shown::World => Owner::World,
        Shown::Talk => Owner::Talk,
        Shown::Loading => Owner::Nobody,
        _ => Owner::Screen,
    }
}

/// Press the key of an action and let it go again.
fn press(tree: &mut Tree, action: &str) {
    press_with(tree, action, false);
}

/// The same with Shift, which puts what is done into the queue.
fn press_with(tree: &mut Tree, action: &str, shift: bool) {
    hold(tree, action, true, shift);
    hold(tree, action, false, false);
}

fn hold(tree: &mut Tree, action: &str, is_down: bool, shift: bool) {
    let Some(input) = tree.resource_mut::<Input>() else {
        return;
    };
    let bindings = input.actions.bindings(action).iter();
    let found = bindings.copied().find_map(
        |Binding {
             trigger, modifiers, ..
         }| match trigger {
            Trigger::Key(key) | Trigger::Letter(key) => Some((key, modifiers)),
            _ => None,
        },
    );
    let Some((key, mut modifiers)) = found else {
        return;
    };
    modifiers.shift |= shift;
    input.send(InputEvent::Key {
        key,
        logical: Some(key),
        text: String::new(),
        pressed: is_down,
        repeat: false,
        modifiers: if is_down {
            modifiers
        } else {
            Default::default()
        },
    });
}

/// Press a key that is no action's.
fn press_key(tree: &mut Tree, key: Key) {
    if let Some(input) = tree.resource_mut::<Input>() {
        for pressed in [true, false] {
            input.send(InputEvent::Key {
                key,
                logical: Some(key),
                text: String::new(),
                pressed,
                repeat: false,
                modifiers: Default::default(),
            });
        }
    }
}

/// The first gamepad's sticks, left and right.
fn sticks(tree: &Tree) -> [Vec2; 2] {
    let Some(input) = tree.resource::<Input>() else {
        return [Vec2::ZERO; 2];
    };
    let Some((pad, _)) = input.pads().next() else {
        return [Vec2::ZERO; 2];
    };
    let stick = |pad: PadId, x, y| Vec2::new(input.pad_axis(pad, x), input.pad_axis(pad, y));
    [
        stick(pad, PadAxis::LeftX, PadAxis::LeftY),
        stick(pad, PadAxis::RightX, PadAxis::RightY),
    ]
}

/// Which movements a stick stands for: forward, back, left, right, and whether that is to be at a walk.
fn moves(stick: Vec2, walks: bool) -> [bool; 5] {
    let far = stick.length();
    if far < DEAD {
        return [false; 5];
    }
    let push = ((far - DEAD) / (1.0 - DEAD)).min(1.0);
    [
        stick.y < -PUSH,
        stick.y > PUSH,
        stick.x < -PUSH,
        stick.x > PUSH,
        walks || push < WALK_BELOW,
    ]
}

/// A button that does something else when it is held.
#[derive(Debug, Default, Clone, Copy)]
struct Held {
    /// For how long, while it is down.
    since: Option<Duration>,
    /// It has done what holding does.
    is_done: bool,
}

impl Held {
    fn begin(&mut self) {
        *self = Self {
            since: Some(Duration::ZERO),
            is_done: false,
        };
    }

    /// Whether it has just been held for so long.
    fn goes_on(&mut self, delta: f32, long: Duration) -> bool {
        let Some(since) = &mut self.since else {
            return false;
        };
        *since += Duration::from_secs_f32(delta);
        let is_now = !self.is_done && *since >= long;
        self.is_done |= is_now;
        is_now
    }

    /// Let go: whether it was held, or nothing if it was not down.
    fn end(&mut self) -> Option<bool> {
        self.since.take().map(|_| self.is_done)
    }
}

#[derive(Debug, Default)]
struct Listener {
    owner: Option<Owner>,
    stick: Held,
    down: Held,
    /// The button on which the last order is taken back, while it is down.
    takes_back: Option<PadButton>,
    /// The button other than the left stick that shows the hit-chance reasons while it is down.
    shows_terms: Option<PadButton>,
    /// Since it was last seen to that something has the focus.
    looked: f32,
    /// What was on the screen then.
    shown: Option<Shown>,
}

impl Behavior for Listener {
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        // A button that is awaited for an action is for nothing else.
        if page::catch(tree, event) {
            return true;
        }
        let owner = owner(tree);
        match event {
            InputEvent::PadAxis {
                axis: axis @ (PadAxis::LeftTrigger | PadAxis::RightTrigger),
                value,
                ..
            } => {
                let side = if *axis == PadAxis::LeftTrigger {
                    Side::Left
                } else {
                    Side::Right
                };
                pull(tree, side, *value, owner);
                false
            }
            InputEvent::PadButton {
                button, pressed, ..
            } if owner == Owner::World => {
                if *pressed {
                    self.press_in_world(tree, *button);
                } else {
                    self.let_go(tree, *button);
                }
                true
            }
            InputEvent::PadButton {
                button,
                pressed: true,
                ..
            } if !tree.is_modal() => hub::press(tree, *button),
            // The interface is not to follow a stick that moves someone.
            InputEvent::PadAxis { .. } => owner == Owner::World,
            _ => false,
        }
    }

    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        // On a page that was opened nothing has the focus, and the arrow keys would not find anything.
        if let InputEvent::Key {
            key: Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight,
            pressed: true,
            ..
        } = event
        {
            let is_page = tree.resource::<Play>().is_some()
                && !tree.is_modal()
                && owner(tree) == Owner::Screen
                && shown(tree) != Shown::Minigame;
            return is_page && focus_first(tree);
        }
        let button = match event {
            InputEvent::PadButton {
                button,
                pressed: true,
                ..
            } => *button,
            _ => return false,
        };
        match owner(tree) {
            Owner::World | Owner::Nobody => return false,
            Owner::Talk => match button {
                PadButton::South => press(tree, "dialogue_continue"),
                // It goes back, and never opens the pause menu.
                PadButton::East if !takes_escape(tree) => {}
                PadButton::East | PadButton::Start => press(tree, "skip_cutscene"),
                _ => return look_for_focus(tree, button),
            },
            // In a race the right button is too near to those that one needs.
            Owner::Screen if shown(tree) == Shown::Minigame => match button {
                PadButton::Start => press_key(tree, Key::Escape),
                _ => return false,
            },
            Owner::Screen => match button {
                PadButton::East => press_key(tree, Key::Escape),
                PadButton::West if lists_saves(tree) => press_key(tree, Key::F2),
                PadButton::North if lists_saves(tree) => press_key(tree, Key::Delete),
                PadButton::West if inventory::can_clear_slot(tree) => inventory::clear_slot(tree),
                PadButton::West if shown(tree) == Shown::Store => store::other_list(tree),
                PadButton::West if shown(tree) == Shown::Pazaak => pazaak::other_sign(tree),
                PadButton::North if shown(tree) == Shown::Page(Page::Character) => {
                    press(tree, "next_party_member");
                }
                PadButton::West if shown(tree) == Shown::Container => press(tree, "loot_take_all"),
                PadButton::North if shown(tree) == Shown::Page(Page::Inventory) => {
                    press(tree, "inventory_prev_member");
                }
                _ => return look_for_focus(tree, button),
            },
        }
        true
    }

    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        let owner = owner(tree);
        if self.owner != Some(owner) {
            self.enter(tree, owner);
        }
        hub::update(tree);
        self.looked += delta;
        // What is opened is built in the next frame, and until then the page before it is still there.
        let now = Some(shown(tree));
        if self.shown != now {
            (self.shown, self.looked) = (now, 0.0);
        }
        if self.looked >= LOOKS {
            self.looked = 0.0;
            mark_first(tree, owner);
        }
        let is_world = owner == Owner::World;
        let moves_on = is_world && tree.resource::<Play>().is_some_and(Play::takes_world_input);
        let [left, right] = sticks(tree);
        let is_pulled = tree.resource::<Pad>().is_some_and(|pad| pad.triggers[0]);
        // The camera stays where it is while the stick could open the wheel.
        let could_choose = is_world && is_pulled && wheel::has_choices(tree);
        if let Some(pad) = tree.resource_mut::<Pad>() {
            pad.held = if moves_on {
                moves(left, pad.walks)
            } else {
                [false; 5]
            };
        }
        if moves_on && !could_choose && right.length() > DEAD {
            // Fine near the middle and quick at the edge.
            let pixels = right * right.length() * LOOK * delta;
            aim::push(tree, pixels, "controls.stick_sensitivity");
        }
        if could_choose && right.length() > wheel::PUSH {
            wheel::open(tree);
        }
        if is_world {
            let holds_terms = bound(tree, PadButton::LeftStick) == Some("show_hit_terms");
            if self.stick.goes_on(delta, STICK_HELD) && holds_terms {
                hold(tree, "show_hit_terms", true, false);
            }
            if self.down.goes_on(delta, DOWN_HELD) {
                press(tree, "clear_all_orders");
            }
        }
    }
}

impl Listener {
    fn press_in_world(&mut self, tree: &mut Tree, button: PadButton) {
        let action = bound(tree, button);
        // What is aimed is put down first.
        if button == PadButton::East && !world::is_chord(tree, button) && fight::disarm(tree) {
            return;
        }
        match action {
            Some("clear_last_order") if !world::is_chord(tree, button) => {
                self.takes_back = Some(button);
                self.down.begin();
            }
            Some("show_hit_terms") | None if button == PadButton::LeftStick => self.stick.begin(),
            Some("show_hit_terms") if !world::is_chord(tree, button) => {
                self.shows_terms = Some(button);
                hold(tree, "show_hit_terms", true, false);
            }
            _ => world::press(tree, button),
        }
    }

    fn let_go(&mut self, tree: &mut Tree, button: PadButton) {
        if self.takes_back == Some(button) {
            self.takes_back = None;
            if self.down.end() == Some(false) {
                press(tree, "clear_last_order");
            }
        }
        if self.shows_terms == Some(button) {
            self.shows_terms = None;
            hold(tree, "show_hit_terms", false, false);
        }
        if button == PadButton::LeftStick {
            match self.stick.end() {
                Some(true) if bound(tree, button) == Some("show_hit_terms") => {
                    hold(tree, "show_hit_terms", false, false);
                }
                Some(_) => {
                    if let Some(pad) = tree.resource_mut::<Pad>() {
                        pad.walks = !pad.walks;
                    }
                }
                None => {}
            }
        }
    }

    /// Someone else has the gamepad now.
    fn enter(&mut self, tree: &mut Tree, owner: Owner) {
        self.owner = Some(owner);
        if owner == Owner::World {
            // The lower button would press whatever has the focus still.
            if uses_pad(tree) {
                tree.release_focus();
            }
            return;
        }
        let held = self.stick.end() == Some(true);
        if held || self.shows_terms.take().is_some() {
            hold(tree, "show_hit_terms", false, false);
        }
        (self.down, self.takes_back) = (Held::default(), None);
    }
}

/// The action that the player has put on a button.
fn bound(tree: &Tree, button: PadButton) -> Option<&'static str> {
    tree.resource::<Pad>()?.bindings.action(button)
}

/// Whether a list of saves is open, at the title or in a game, and no name is being written, where the same keys mean
/// something else.
fn lists_saves(tree: &Tree) -> bool {
    let is_open = title::page(tree) == Some(title::Page::Load)
        || matches!(shown(tree), Shown::Page(Page::Load | Page::Save));
    let focused = tree.focused();
    is_open && focused.is_none_or(|node| tree.get::<LineEdit>(node).is_none())
}

/// Whether the pages are gone through with the shoulder buttons now.
pub fn goes_through_pages(tree: &Tree) -> bool {
    hub::is_open(tree)
}

/// Whether a gamepad was used last.
#[must_use]
pub fn uses_pad(tree: &Tree) -> bool {
    tree.resource::<Input>()
        .is_some_and(|input| input.last_used().is_pad())
}

/// How the button for something that is done in the world is written, if the gamepad was used last. Empty if it has none.
#[must_use]
pub fn button_text(tree: &Tree, action: &str) -> Option<String> {
    let pad = tree.resource::<Pad>().filter(|_| uses_pad(tree))?;
    Some(world::text_of(action, &pad.bindings).to_owned())
}

/// The same for each slot of the action bar.
#[must_use]
pub fn slot_texts(tree: &Tree) -> Option<Vec<String>> {
    uses_pad(tree).then(|| world::slot_texts(&hud::powers_on_bar(tree)))
}

/// A trigger has moved.
fn pull(tree: &mut Tree, side: Side, value: f32, owner: Owner) {
    let Some(pad) = tree.resource_mut::<Pad>() else {
        return;
    };
    let place = usize::from(side == Side::Right);
    let was = pad.triggers[place];
    let is = if was {
        value >= TRIGGERS[1]
    } else {
        value > TRIGGERS[0]
    };
    if is == was {
        return;
    }
    pad.triggers[place] = is;
    pad.chord = match pad.triggers {
        _ if is => Some(side),
        [true, _] => Some(Side::Left),
        [_, true] => Some(Side::Right),
        _ => None,
    };
    if side == Side::Left && !is {
        wheel::let_go(tree);
    }
    if is && owner == Owner::Screen && shown(tree) == Shown::Page(Page::Inventory) {
        let next = ["inventory_prev_tab", "inventory_next_tab"];
        press(tree, next[place]);
    }
}

/// Whoever uses a gamepad sees at once what the lower button would press, on a page and among the answers.
fn mark_first(tree: &mut Tree, owner: Owner) {
    if !uses_pad(tree) || tree.is_modal() || hud::menu::is_open(tree) {
        return;
    }
    let within = match (owner, shown(tree)) {
        (Owner::Talk, _) => {
            let play = tree.resource::<Play>();
            if play.is_some_and(|play| play.stepper.dialogue_awaiting_reply()) {
                "talk"
            } else {
                // The lower button goes on, and does not press an answer that was given.
                tree.release_focus();
                return;
            }
        }
        // A title and the making of a character see to it themselves, and nothing is chosen in a race.
        (Owner::Screen, Shown::Loading | Shown::Minigame) => return,
        (Owner::Screen, _) => "interface",
        _ => return,
    };
    if tree.focused().is_some() {
        return;
    }
    let first = tree
        .find_anywhere(tree.root(), within)
        .and_then(|within| first_in(tree, within))
        // What a page shows can come a moment after its frame, and the button that closes it is not what one came for.
        .filter(|first| !is_in_strip(tree, *first));
    if let Some(first) = first {
        tree.grab_focus(first);
    }
}

/// Whether something is in the strip at the top of a page.
fn is_in_strip(tree: &Tree, node: NodeId) -> bool {
    let mut above = std::iter::successors(Some(node), |node| tree.parent(*node));
    above.any(|node| tree.name(node) == "top strip")
}

/// A page that was opened has no focus until an arrow is pressed, if the gamepad was not used last.
fn look_for_focus(tree: &mut Tree, button: PadButton) -> bool {
    let is_arrow = matches!(
        button,
        PadButton::DpadUp | PadButton::DpadDown | PadButton::DpadLeft | PadButton::DpadRight
    );
    is_arrow && focus_first(tree)
}

/// Give the first widget the focus, if none has it.
fn focus_first(tree: &mut Tree) -> bool {
    if tree.focused().is_some() {
        return false;
    }
    if shown(tree) == Shown::Page(Page::Inventory) && inventory::to_list(tree) {
        return true;
    }
    let root = tree.root();
    let within = ["interface", "title"];
    let within = within
        .iter()
        .find_map(|name| tree.find_anywhere(root, name));
    let first = within.and_then(|within| first_in(tree, within));
    if let Some(first) = first {
        tree.grab_focus(first);
    }
    first.is_some()
}

/// The first that can have the focus and is not for writing, in the last part that has one: that is the part on top.
fn first_in(tree: &Tree, within: NodeId) -> Option<NodeId> {
    let parts = tree.children(within).to_vec();
    parts
        .into_iter()
        .rev()
        .find_map(|part| first_of(tree, part))
}

fn first_of(tree: &Tree, node: NodeId) -> Option<NodeId> {
    if !tree.is_shown(node) {
        return None;
    }
    let takes = tree
        .get::<Control>(node)
        .is_some_and(|control| control.focus == FocusMode::All && !control.disabled)
        && tree.get::<LineEdit>(node).is_none();
    if takes {
        return Some(node);
    }
    let parts = tree.children(node).to_vec();
    parts.into_iter().find_map(|part| first_of(tree, part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_stands_for_keys() {
        assert_eq!(moves(Vec2::new(0.2, 0.1), true), [false; 5]);
        let ahead = [true, false, false, false, false];
        assert_eq!(moves(Vec2::new(0.1, -1.0), false), ahead);
        // Not far, or after a click on the stick, at a walk.
        let walking = [true, false, false, false, true];
        assert_eq!(moves(Vec2::new(0.0, -0.5), false), walking);
        assert_eq!(moves(Vec2::new(0.0, -1.0), true), walking);
        let aslant = [false, true, false, true, false];
        assert_eq!(moves(Vec2::new(0.7, 0.7), false), aslant);
    }

    #[test]
    fn a_tap_is_not_held() {
        let mut button = Held::default();
        assert_eq!(button.end(), None);
        button.begin();
        assert!(!button.goes_on(0.2, STICK_HELD));
        assert_eq!(button.end(), Some(false));
        button.begin();
        assert!(button.goes_on(0.3, STICK_HELD));
        assert!(!button.goes_on(0.3, STICK_HELD), "it does so once");
        assert_eq!(button.end(), Some(true));
    }
}
