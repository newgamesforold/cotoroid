// SPDX-License-Identifier: GPL-3.0-or-later
//! Feet on the ground, bodies that fall, and droids that roll. The clips say when a foot lands, and tables of the game what that sounds
//! like for this body on this ground. The rules are those of `frontends/godot/scripts/footsteps.gd`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use cotoroid_frontend::footsteps::{FootstepSounds, Footsteps};
use siloxide::audio::{Spatial, Variations, Voice, linear_to_db};
use siloxide::prelude::*;
use siloxide::world::AnimationMoment;

use super::desk::{Desk, Kind, Way};
use crate::area::cast::Cast;
use crate::play::Play;

const FOOT: &str = "snd_footstep";
const BODY: &str = "snd_hitground";
/// The nearest that a step has its own volume, and the farthest that it is heard, in metres.
const NEAR: f32 = 2.0;
const FAR: f32 = 18.0;
/// How far above the ground the sound is.
const HEIGHT: f32 = 0.1;
const PITCH_SPREAD: f32 = 0.04;
/// The quietest that a step is.
const QUIETEST: f32 = 0.85;
/// How much deeper than a step a body sounds.
const FALL_PITCH: f32 = -0.33;
/// How fast something has to go to be heard rolling, in metres a second, and how long it is still heard afterwards.
const ROLLING_SPEED: f32 = 0.3;
const ROLLING_ON: f32 = 0.25;

/// What the clips have told since the last frame.
type Told = Rc<RefCell<Vec<(NodeId, bool)>>>;

/// Someone who walks.
#[derive(Debug, Default)]
struct Walker {
    /// The body that is listened to.
    body: Option<NodeId>,
    /// The ground that they were on last, which counts while they are in the air.
    ground: Option<u32>,
    /// What each ground sounds like under them, by their looks, which can change, and the ground.
    steps: BTreeMap<(i32, u32), Variations>,
    rolling: Option<Rolling>,
    was_at: Option<Vec3>,
}

#[derive(Debug)]
struct Rolling {
    voice: Voice,
    still_for: f32,
}

#[derive(Debug, Default)]
pub struct Steps {
    tables: Option<Footsteps>,
    walkers: BTreeMap<usize, Walker>,
    told: Told,
    /// How many steps were heard, for tests.
    pub heard: usize,
}

impl Steps {
    /// Begin with another module.
    pub fn begin(&mut self, play: &Play) {
        self.end();
        self.tables = Some(Footsteps::from_manager(&play.audio.manager));
    }

    pub fn end(&mut self) {
        for walker in std::mem::take(&mut self.walkers).into_values() {
            if let Some(rolling) = walker.rolling {
                rolling.voice.stop();
            }
        }
        self.told.borrow_mut().clear();
    }

    pub fn update(&mut self, tree: &mut Tree, desk: &mut Desk, play: &mut Play, delta: f32) {
        let Some(cast) = tree.resource::<Cast>() else {
            return;
        };
        let ear = tree.global_transform(cast.camera).translation;
        let bodies: Vec<Option<NodeId>> = cast
            .members
            .iter()
            .map(|member| Some(member.body.as_ref()?.node))
            .collect();
        let has_tables = self
            .tables
            .as_ref()
            .is_some_and(|tables| !tables.is_empty());
        for (index, body) in bodies.iter().enumerate() {
            let Some(body) = body.filter(|_| has_tables) else {
                continue;
            };
            let walker = self.walkers.entry(index).or_default();
            if walker.body != Some(body) {
                walker.body = Some(body);
                listen(tree, body, &self.told);
            }
        }
        for (body, falls) in self.told.take() {
            let index = bodies.iter().position(|own| *own == Some(body));
            if let Some(index) = index {
                self.land(desk, play, index, ear.into(), falls);
            }
        }
        if has_tables {
            for index in 0..bodies.len() {
                self.roll(desk, play, index, ear.into(), delta);
            }
        }
    }

    /// A foot or a whole body has come down.
    fn land(&mut self, desk: &mut Desk, play: &mut Play, index: usize, ear: Vec3, falls: bool) {
        let stepper = &play.stepper;
        // Someone on a stage plays clips for another place than where they stand.
        if !stepper.entity_alive(index) || stepper.entity_is_staged(index) {
            return;
        }
        let (Some(tables), Some(walker)) = (&self.tables, self.walkers.get_mut(&index)) else {
            return;
        };
        if let Some(ground) = stepper.footstep_surface(index) {
            walker.ground = Some(ground);
        }
        let Some(ground) = walker.ground else { return };
        let place = play.position(index) + Vec3::Y * HEIGHT;
        if place.distance(ear) > FAR {
            return;
        }
        let looks = stepper.footstep_appearance(index).unwrap_or(-1);
        let steps = walker.steps.entry((looks, ground)).or_insert_with(|| {
            let sounds = tables.resolve(looks, ground);
            variations(desk, play, index as u64, &sounds)
        });
        steps.options.spatial = Some(Spatial {
            position: place,
            unit_size: NEAR,
            max_distance: FAR,
            ..Spatial::default()
        });
        let Some((sound, mut options)) = steps.pick() else {
            return;
        };
        if falls {
            options.pitch = (options.pitch + FALL_PITCH).max(0.1);
            options.volume = 1.0;
        }
        desk.play_sound(&sound, options);
        self.heard += 1;
    }

    /// Droids without legs are heard as long as they move.
    fn roll(&mut self, desk: &mut Desk, play: &mut Play, index: usize, ear: Vec3, delta: f32) {
        let Some(walker) = self.walkers.get_mut(&index) else {
            return;
        };
        let place = play.position(index);
        let before = walker.was_at.replace(place);
        if play.stepper.clock_is_held() || delta <= 0.0 {
            return;
        }
        let speed = before.map_or(0.0, |before| {
            let way = place - before;
            Vec2::new(way.x, way.z).length() / delta
        });
        let is_there = play.stepper.entity_alive(index) && !play.stepper.entity_is_staged(index);
        let is_near = place.distance(ear) <= FAR;
        if let Some(rolling) = &mut walker.rolling {
            rolling.voice.set_position(place + Vec3::Y * HEIGHT);
            rolling.still_for = if speed > ROLLING_SPEED {
                0.0
            } else {
                rolling.still_for + delta
            };
            if !is_there || !is_near || rolling.still_for > ROLLING_ON {
                rolling.voice.stop();
                walker.rolling = None;
            }
        } else if is_there && is_near && speed > ROLLING_SPEED {
            let Some(tables) = &self.tables else { return };
            let looks = play.stepper.footstep_appearance(index).unwrap_or(-1);
            let sounds = tables.resolve(looks, 0);
            let Some(name) = sounds.rolling else { return };
            let way = Way {
                pitch: 1.0 + sounds.pitch_offset as f32,
                ..Way::at(place + Vec3::Y * HEIGHT, NEAR, FAR).repeating()
            };
            let voice = desk.play(play, Kind::Effects, &name, way);
            walker.rolling = voice.map(|voice| Rolling {
                voice,
                still_for: 0.0,
            });
        }
    }
}

fn listen(tree: &mut Tree, body: NodeId, told: &Told) {
    let told = Rc::clone(told);
    tree.on(body, move |_, body, moment: &AnimationMoment| {
        for (name, falls) in [(FOOT, false), (BODY, true)] {
            if moment.name.eq_ignore_ascii_case(name) {
                told.borrow_mut().push((body, falls));
            }
        }
    });
}

/// The sounds of someone's steps on one ground, of which another one comes each time.
fn variations(desk: &mut Desk, play: &mut Play, seed: u64, sounds: &FootstepSounds) -> Variations {
    let files: Vec<Sound> = sounds
        .sounds
        .iter()
        .filter_map(|name| desk.file(play, name))
        .collect();
    let mut steps = Variations::new(seed, files);
    steps.pitch = 1.0 - PITCH_SPREAD..=1.0 + PITCH_SPREAD;
    steps.volume_db = linear_to_db(QUIETEST)..=0.0;
    steps.options = PlayOptions {
        bus: Some(desk.bus(Kind::Effects).clone()),
        pitch: (1.0 + sounds.pitch_offset as f32).max(0.1),
        ..PlayOptions::default()
    };
    steps
}
