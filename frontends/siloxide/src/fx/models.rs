// SPDX-License-Identifier: GPL-3.0-or-later
//! The effect models of the content that nothing here has a look of its own for: they are shown as they are, with their clips.

use cotoroid_frontend::combat_fx::VisualAt;
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::world::Rig;

use super::scene::{Ends, Scene, put};
use super::visuals::Life;
use crate::area::props::{self, How, Put};

/// How long a model without clips is seen, if it is shown once.
const DEFAULT: f32 = 2.0;
/// Its particles may live on for so long after its clip.
const TAIL: f32 = 1.0;
const LONGEST: f32 = 30.0;
/// Something that stays is not drawn any more from so far away, in metres.
const FAR: f32 = 252.0;

/// What is shown, and where.
#[derive(Debug, Clone)]
pub struct Shown {
    pub name: String,
    /// Someone it goes with, and the place on them.
    pub on: Option<(usize, VisualAt)>,
    /// Where it is without anyone.
    pub at: Vec3,
    /// It is shown until its life is over, and not only once.
    pub lasts: bool,
}

impl Scene<'_> {
    /// Show a model of the content. Returns what ends once it is gone.
    pub fn content_model(&mut self, shown: Shown, life: Life) -> Ends {
        let gone = Ends::default();
        let ends = gone.clone();
        let mut model = Model {
            shown,
            life,
            state: State::Waits,
        };
        self.drive(None, move |scene, age| {
            let goes_on = model.advance(scene, age);
            if !goes_on {
                if let Some(node) = model.node() {
                    scene.tree.free(node);
                }
                ends.end();
            }
            goes_on
        });
        gone
    }
}

enum State {
    /// Its file is being read.
    Waits,
    Here {
        node: NodeId,
        /// The clips that are still to come. The last one begins again while it lasts.
        clips: Vec<(&'static str, f32)>,
        next: f32,
        ends: Option<f32>,
        is_ending: bool,
    },
}

struct Model {
    shown: Shown,
    life: Life,
    state: State,
}

impl Model {
    fn node(&self) -> Option<NodeId> {
        match self.state {
            State::Waits => None,
            State::Here { node, .. } => Some(node),
        }
    }

    /// Returns whether it goes on.
    fn advance(&mut self, scene: &mut Scene<'_>, age: f32) -> bool {
        let Some(place) = place(scene, &self.shown) else {
            return false;
        };
        let is_over = self.life.is_over(age);
        if matches!(self.state, State::Waits) {
            // It is of no use any more if its file comes too late.
            if is_over {
                return false;
            }
            let root = scene.root;
            match props::put(scene.tree, root, &self.shown.name, place, &How::default()) {
                Put::Wait => return true,
                Put::Never => return false,
                Put::Here(part) => self.begin(scene, part.node, age),
            }
        }
        let State::Here {
            node,
            clips,
            next,
            ends,
            is_ending,
        } = &mut self.state
        else {
            return true;
        };
        put(scene.tree, *node, place);
        if self.shown.lasts {
            let is_near = scene.eye.distance(place.translation) < FAR;
            scene.tree.set_visible(*node, is_near);
        }
        if is_over && self.shown.lasts && !*is_ending {
            *is_ending = true;
            let Some(length) = play(scene, *node, "cessation") else {
                return false;
            };
            clips.clear();
            *ends = Some(age + length + TAIL);
        }
        if age >= *next && !clips.is_empty() {
            let is_last = clips.len() == 1;
            let (name, length) = clips[0];
            if is_last && !self.shown.lasts && *next > 0.0 {
                clips.clear();
            } else {
                play(scene, *node, name);
                *next = age + length.max(0.05);
                if !is_last {
                    clips.remove(0);
                }
            }
        }
        ends.is_none_or(|ends| age < ends)
    }

    fn begin(&mut self, scene: &mut Scene<'_>, node: NodeId, age: f32) {
        let wanted: &[&'static str] = if self.shown.lasts {
            &["impact", "duration"]
        } else {
            &["impact"]
        };
        let clips: Vec<_> = wanted
            .iter()
            .filter_map(|name| Some((*name, length(scene, node, name)?)))
            .collect();
        let whole: f32 = clips.iter().map(|clip| clip.1).sum();
        let once = if clips.is_empty() {
            DEFAULT
        } else {
            (whole + TAIL).min(LONGEST)
        };
        self.state = State::Here {
            node,
            clips,
            next: 0.0,
            ends: (!self.shown.lasts).then_some(age + once),
            is_ending: false,
        };
    }
}

fn length(scene: &Scene<'_>, node: NodeId, clip: &str) -> Option<f32> {
    let rig = scene.tree.get::<Rig>(node)?;
    Some(rig.player.clip(clip)?.duration)
}

/// Begin a clip, and say how long it is.
fn play(scene: &mut Scene<'_>, node: NodeId, clip: &str) -> Option<f32> {
    let length = length(scene, node, clip)?;
    let rig = scene.tree.get_mut::<Rig>(node)?;
    rig.player.play(clip).ok()?;
    rig.player.seek(0.0);
    Some(length)
}

/// Where it is now. `None` once the one it goes with is not there any more.
fn place(scene: &mut Scene<'_>, shown: &Shown) -> Option<Transform> {
    let Some((index, spot)) = shown.on else {
        return Some(Transform::at(shown.at));
    };
    if !scene.is_there(index) {
        return None;
    }
    let hooks: &[&str] = match spot {
        VisualAt::Root => return Some(Transform::at(scene.feet(index))),
        VisualAt::Impact => &["impact"],
        VisualAt::Head => &["headconjure", "headhook"],
    };
    let body = scene.member(index)?.body.clone();
    let hook = body.and_then(|body| hooks.iter().find_map(|name| body.bone(scene.tree, name)));
    let at = match hook {
        Some(hook) => scene.tree.global_transform(hook).translation.into(),
        // The middle of one without such a place, or without a model.
        None => scene.feet(index) + Vec3::Y,
    };
    Some(Transform::at(at))
}
