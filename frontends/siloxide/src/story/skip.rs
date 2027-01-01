// SPDX-License-Identifier: GPL-3.0-or-later
//! Skipping a whole scene: Escape once asks, and Escape once more passes over every line until there is something to answer.
//! The rules are those of `frontends/godot/scripts/cutscene_skip.gd`.

use siloxide::prelude::*;

use super::{Part, Telling};
use crate::menu::pad::uses_pad;
use crate::play::Play;
use crate::ui::kit::u;
use crate::ui::theme::SIZE;
use crate::ui::{Shown, shown, talk};

/// How long the question stays, in seconds.
const WAIT: f32 = 2.0;
/// So many frames without another line mean that the scene cannot be skipped further.
const STALL: u32 = 180;

/// The conversation, as far as skipping it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Scene {
    /// The line that is spoken, if someone talks.
    node: Option<u64>,
    can_skip: bool,
    awaits_reply: bool,
}

/// How far the player is with skipping.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Skip {
    #[default]
    Off,
    /// They were asked, and may still answer for so long.
    Asked(f32),
    /// Every line is passed over. This is the last one, and how many frames ago that was.
    On { node: u64, frames: u32 },
}

impl Skip {
    /// One frame. Returns whether the line that is spoken is to be passed over.
    fn step(&mut self, scene: Scene, is_pressed: bool, delta: f32) -> bool {
        let Some(node) = scene.node else {
            *self = Self::Off;
            return false;
        };
        match *self {
            Self::Off | Self::Asked(_) if !scene.can_skip || scene.awaits_reply => {
                *self = Self::Off;
                false
            }
            Self::Off => {
                if is_pressed {
                    *self = Self::Asked(WAIT);
                }
                false
            }
            Self::Asked(_) if is_pressed => {
                *self = Self::On { node, frames: 0 };
                true
            }
            Self::Asked(left) => {
                let left = left - delta;
                *self = if left > 0.0 {
                    Self::Asked(left)
                } else {
                    Self::Off
                };
                false
            }
            Self::On { .. } if scene.awaits_reply => {
                *self = Self::Off;
                false
            }
            Self::On { node: last, .. } if last != node && scene.can_skip => {
                *self = Self::On { node, frames: 0 };
                true
            }
            Self::On { node: last, frames } => {
                *self = if frames < STALL {
                    Self::On {
                        node: last,
                        frames: frames + 1,
                    }
                } else {
                    Self::Off
                };
                false
            }
        }
    }
}

#[derive(Debug, Default)]
struct Skipping {
    skip: Skip,
    /// The conversation was on the screen in the frame before. Else the key has closed what was over it.
    was_talk: bool,
}

/// Whether Escape is the conversation's now: it skips something, or puts away what has been opened.
#[must_use]
pub fn takes_escape(tree: &Tree) -> bool {
    let skips = tree.resource::<Play>().is_some_and(|play| {
        let stepper = &play.stepper;
        stepper.dialogue_can_skip() && !stepper.dialogue_awaiting_reply()
    });
    skips || talk::takes_escape(tree)
}

/// Add the question, and listen for the key.
pub fn spawn(tree: &mut Tree, root: NodeId) {
    let node = tree.add(
        root,
        plain().name("skipping").fill().mouse(MouseFilter::Ignore),
    );
    tree.attach(node, Skipping::default());
    let asks = move |tree: &Tree| {
        let skipping = tree.behavior::<Skipping>(node);
        let asks = skipping.is_some_and(|skipping| matches!(skipping.skip, Skip::Asked(_)));
        asks.then(|| {
            if uses_pad(tree) {
                return "B".to_owned();
            }
            tree.resource::<Input>()
                .map(|input| input.label("skip_cutscene"))
                .unwrap_or_default()
        })
    };
    let question = follow(asks, |_, key| match key {
        Some(key) => panel()
            .style("Chip")
            .name("skip")
            .untouchable()
            .child(padded(label(&format!("Press {key} again to skip"))))
            .into(),
        None => Child::from(plain().untouchable()),
    });
    tree.add(node, question.untouchable().place(Place::Top, 3.0 * SIZE));
}

/// The question with room round it.
fn padded(text: Element<Label>) -> Element<Margin> {
    let mut sides = margin(0.0);
    sides = sides.with(|margin| {
        (margin.0.left, margin.0.right) = (u(0.8), u(0.8));
        (margin.0.top, margin.0.bottom) = (u(0.3), u(0.3));
    });
    sides.child(text)
}

impl Behavior for Skipping {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        let is_talk = shown(tree) == Shown::Talk;
        let covered = super::tells(tree, Part::Film) || super::tells(tree, Part::Window);
        // What was said, and a text that is still being typed, have the key first.
        let is_pressed = std::mem::replace(&mut self.was_talk, is_talk)
            && !talk::takes_escape(tree)
            && tree
                .resource::<Input>()
                .is_some_and(|input| input.actions.pressed("skip_cutscene"));
        let Some(play) = tree.resource_mut::<Play>() else {
            return;
        };
        let stepper = &mut play.stepper;
        let scene = Scene {
            node: stepper
                .dialogue()
                .filter(|_| is_talk && stepper.dialogue_active())
                .map(|view| view.node.0),
            can_skip: stepper.dialogue_can_skip(),
            awaits_reply: stepper.dialogue_awaiting_reply(),
        };
        if !covered && self.skip.step(scene, is_pressed, delta) {
            // It was asked whether there is a line that can be skipped.
            _ = stepper.skip_node();
        }
        // Nobody can answer by mistake what comes up while the lines fly past.
        let is_on = matches!(self.skip, Skip::On { .. });
        Telling::set(tree, Part::Skipping, is_on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(node: u64) -> Scene {
        Scene {
            node: Some(node),
            can_skip: true,
            awaits_reply: false,
        }
    }

    #[test]
    fn a_second_press_skips_line_after_line_until_an_answer_is_wanted() {
        let mut skip = Skip::default();
        assert!(!skip.step(line(1), true, 0.1));
        assert_eq!(skip, Skip::Asked(WAIT));
        assert!(skip.step(line(1), true, 0.1), "the first line");
        assert!(!skip.step(line(1), false, 0.1), "each only once");
        assert!(skip.step(line(2), false, 0.1));
        let menu = Scene {
            awaits_reply: true,
            ..line(3)
        };
        assert!(!skip.step(menu, true, 0.1));
        assert_eq!(skip, Skip::Off);
    }

    #[test]
    fn the_question_goes_away_and_so_does_a_scene_that_stalls() {
        let mut skip = Skip::default();
        skip.step(line(1), true, 0.0);
        skip.step(line(1), false, WAIT);
        assert_eq!(skip, Skip::Off);
        skip.step(line(1), true, 0.0);
        skip.step(line(1), true, 0.0);
        let stuck = Scene {
            can_skip: false,
            ..line(2)
        };
        for _ in 0..=STALL {
            assert!(!skip.step(stuck, false, 0.0));
        }
        assert_eq!(skip, Skip::Off);
        skip = Skip::On { node: 1, frames: 0 };
        skip.step(Scene::default(), false, 0.0);
        assert_eq!(skip, Skip::Off, "the conversation is over");
    }

    #[test]
    fn a_line_that_cannot_be_skipped_asks_nothing() {
        let mut skip = Skip::default();
        let fixed = Scene {
            can_skip: false,
            ..line(1)
        };
        assert!(!skip.step(fixed, true, 0.0));
        assert_eq!(skip, Skip::Off);
    }
}
