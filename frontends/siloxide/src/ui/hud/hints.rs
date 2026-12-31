// SPDX-License-Identifier: GPL-3.0-or-later
//! The line at the lower edge that says how to plan attacks and how to get the pointer (`_refresh_control_hint` of
//! `combat_hud.gd`). It is there for a while when it becomes true, and then not again until a fight has ended.

use siloxide::prelude::*;

use super::fight::Fight;
use super::place::Room;
use super::slots::key_text;
use crate::menu::aim;
use crate::play::Play;
use crate::ui::bay::{Put, Spot, around};
use crate::ui::kit::u;

/// How long it stays, in seconds, and how much of it goes in a second after that.
const SECONDS: f32 = 5.0;
const FADE: f32 = 2.0;

/// What it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    Plan,
    Look,
}

/// The line, and which of its two have been shown. A resource of the tree.
#[derive(Debug, Default)]
pub struct ControlHint {
    text: String,
    alpha: f32,
    about: Option<About>,
    age: f32,
    /// Those that were shown since the last fight ended.
    done: Vec<About>,
    was_fighting: bool,
}

impl ControlHint {
    fn is_done(&self, about: About) -> bool {
        self.done.contains(&about)
    }

    fn step(&mut self, about: Option<About>, is_fighting: bool, delta: f32) {
        if self.was_fighting && !is_fighting {
            self.done.clear();
            self.age = 0.0;
        }
        self.was_fighting = is_fighting;
        if about != self.about {
            if let Some(before) = self.about.filter(|_| self.age >= SECONDS) {
                self.done.push(before);
            }
            (self.about, self.age, self.alpha) = (about, 0.0, 0.0);
        }
        let mut is_wanted = false;
        if let Some(about) = about.filter(|about| !self.is_done(*about)) {
            self.age += delta;
            is_wanted = self.age < SECONDS;
            if !is_wanted && self.alpha <= 0.0 {
                self.done.push(about);
            }
        }
        self.alpha = if is_wanted {
            1.0
        } else {
            (self.alpha - FADE * delta).max(0.0)
        };
    }
}

/// Work out what the line says now. Nothing moves while the player does not play.
pub fn update(tree: &mut Tree, delta: f32) {
    let Some(fight) = tree.resource::<Fight>().filter(|fight| fight.is_played) else {
        return;
    };
    let is_fighting = fight.rows.iter().any(|row| row.in_combat);
    let input = tree.resource::<Input>();
    let uses_pad = input.is_some_and(|input| input.last_used().is_pad());
    let is_paused = tree
        .resource::<Play>()
        .is_some_and(|play| play.stepper.tactical_pause());
    let mut words = Vec::new();
    let mut about = None;
    if aim::looks(tree) && !uses_pad {
        if is_paused {
            about = Some(About::Plan);
            words.push("Hover for details".to_owned());
            words.push("Click an attack to queue it".to_owned());
        } else {
            let pause = key_text(tree, "tactical_pause");
            if !pause.is_empty() {
                words.push(format!("{pause}  Plan attacks"));
            }
            let cursor = key_text(tree, "free_cursor");
            if !cursor.is_empty() {
                let does = if aim::is_freed(tree) {
                    "Look around"
                } else {
                    "Show cursor"
                };
                words.push(format!("{cursor}  {does}"));
            }
            about = (!words.is_empty()).then_some(About::Look);
        }
    }
    if let Some(hint) = tree.resource_mut::<ControlHint>() {
        hint.step(about, is_fighting, delta);
        hint.text = words.join("   \u{b7}   ");
    }
}

pub fn line() -> Element<Follow> {
    follow(
        |tree| {
            let fight = tree.resource::<Fight>().filter(|fight| fight.is_played)?;
            let hint = tree.resource::<ControlHint>()?;
            let alpha = (hint.alpha * 255.0) as u8;
            let room = Room::of(tree.ui_size());
            // Over the plan, if that is there.
            let foot = if fight.presence > 0.0 {
                room.top - u(0.5)
            } else {
                room.foot
            };
            (alpha > 0).then(|| (hint.text.clone(), alpha, foot))
        },
        |_, hint| {
            let Some((text, alpha, foot)) = hint else {
                return Child::from(plain().untouchable());
            };
            let foot = *foot;
            let words = label(text).style("HudSmall").name("control hint");
            let plate = panel().style("Plate").align_x(Align::Center).child(words);
            let whole = Spot::straight(move |frame| Rect {
                min: Vec2::new(0.0, foot - u(2.0)),
                max: Vec2::new(frame.window.x, foot),
            });
            let tint = Color::WHITE.with_alpha(*alpha);
            let line = column()
                .untouchable()
                .tint(tint)
                .child(spacer())
                .child(plate);
            around().put(&whole, line).into()
        },
    )
    .untouchable()
}
