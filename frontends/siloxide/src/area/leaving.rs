// SPDX-License-Identifier: GPL-3.0-or-later
//! Who dies and is taken away by the core breaks up where they lay, and does not just vanish. So does whoever a script fades out.

use std::collections::BTreeMap;

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CoreEvent, PresentationChange};
use siloxide::prelude::*;
use siloxide::render::Dissolve;
use siloxide::world::Rig;

use super::light::linear;

/// How long it takes, in seconds.
const SECONDS: f32 = 1.5;
const TICKS_IN_A_SECOND: f32 = 60.0;
/// The light at the edge of what is left.
const EDGE: Vec3 = Vec3::new(1.0, 0.55, 0.25);
const EDGE_LIGHT: f32 = 0.8;
const EDGE_WIDTH: f32 = 0.07;
const PIECES: f32 = 0.11;

#[derive(Debug)]
struct Body {
    node: NodeId,
    /// How long nothing happens yet.
    hold: f32,
    left: f32,
    is_going: bool,
}

/// The bodies of those who are not there any more.
#[derive(Debug, Default)]
pub struct Leaving {
    /// Who a script wants to fade out once the core has taken them away, and how long that still waits then.
    asked: BTreeMap<usize, f32>,
    dead: Vec<bool>,
    bodies: Vec<Body>,
}

impl Leaving {
    /// Hear what happened in this frame.
    pub fn listen(&mut self, stepper: &Stepper, events: &[CoreEvent]) {
        for event in events {
            let CoreEvent::Presentation {
                change: PresentationChange::FadeOut { entity, hold_ticks },
                ..
            } = event
            else {
                continue;
            };
            if let Some(index) = stepper.index_of(*entity) {
                self.asked
                    .insert(index, *hold_ticks as f32 / TICKS_IN_A_SECOND);
            }
        }
    }

    /// How long the body of someone still lies there before it goes, if they have just gone and leave a body behind.
    pub fn leaves(&mut self, stepper: &Stepper, index: usize) -> Option<f32> {
        if self.dead.len() <= index {
            self.dead.resize(index + 1, false);
        }
        if stepper.entity_alive(index) {
            self.dead[index] = stepper.entity_view(index).is_some_and(|view| view.dead);
            return None;
        }
        let was_dead = std::mem::take(&mut self.dead[index]);
        let asked = self.asked.remove(&index);
        asked.or_else(|| was_dead.then_some(0.0))
    }

    /// Let a body go that belongs to nobody any more.
    pub fn add(&mut self, node: NodeId, hold: f32) {
        self.bodies.push(Body {
            node,
            hold: hold.max(0.0),
            left: SECONDS,
            is_going: false,
        });
    }

    /// `breaks_up` if bodies go in pieces, and do not only fade.
    pub fn update(&mut self, tree: &mut Tree, breaks_up: bool, delta: f32) {
        self.bodies.retain_mut(|body| {
            body.hold -= delta;
            if body.hold > 0.0 {
                return true;
            }
            if !body.is_going {
                body.is_going = true;
                for node in tree.descendants(body.node) {
                    if let Some(rig) = tree.get_mut::<Rig>(node) {
                        go(rig, breaks_up);
                    }
                }
                return true;
            }
            body.left -= delta;
            if body.left <= 0.0 {
                tree.free(body.node);
            }
            body.left > 0.0
        });
    }
}

fn go(rig: &mut Rig, breaks_up: bool) {
    if breaks_up {
        let gone = Dissolve {
            edge: EDGE_WIDTH,
            size: PIECES,
            ..Dissolve::new(1.0, linear(EDGE) * EDGE_LIGHT)
        };
        rig.whole.dissolve(gone, SECONDS);
    } else {
        rig.whole.fade(0.0, SECONDS);
    }
}
