// SPDX-License-Identifier: GPL-3.0-or-later
//! The visual effects that scripts ask for by number: on someone, at a place, and between two people.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_frontend::combat_fx::{ProgKind, VisualAt, VisualModel};
use cotoroid_protocol::{CoreEvent, EntityId, PresentationChange};
use siloxide::prelude::*;

use super::beams::{Style, beside};
use super::content::{self, Class};
use super::explosions::{Blast, Family, smoke_of};
use super::marks::Mark;
use super::models::Shown;
use super::palette::shown;
use super::powers::Powers;
use super::scene::{Ends, Scene, TICKS};
use super::shields::Shields;

/// How many may be shown at once, and how many beams.
const MOST: usize = 48;
const MOST_BEAMS: usize = 16;
/// Kept beams, such as those of a machine, do not take the place of others.
const MOST_KEPT_BEAMS: usize = 20;
/// Something that is there for good, without anything that could end it, in seconds.
const FOR_GOOD: f32 = 600.0;
/// How long a shell is seen that is only shown once, in seconds.
const SHELL_ONCE: f32 = 1.5;

/// How long something is there.
#[derive(Debug, Clone, Default)]
pub struct Life {
    pub seconds: Option<f32>,
    /// Somebody else says when it is over.
    pub ends: Option<Ends>,
}

impl Life {
    #[must_use]
    pub fn seconds(seconds: f32) -> Self {
        Self {
            seconds: Some(seconds),
            ends: None,
        }
    }

    #[must_use]
    pub fn until(ends: &Ends) -> Self {
        Self {
            seconds: None,
            ends: Some(ends.clone()),
        }
    }

    #[must_use]
    pub fn is_over(&self, age: f32) -> bool {
        self.seconds.is_some_and(|seconds| age >= seconds)
            || self.ends.as_ref().is_some_and(Ends::is_over)
    }
}

/// What the core says about how long an effect is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lasting {
    pub permanent: bool,
    pub ticks: u64,
    /// The effect of the core that it belongs to, and ends with.
    pub kept: Option<u64>,
}

impl Lasting {
    /// It is shown once.
    #[must_use]
    pub fn is_once(self) -> bool {
        !self.permanent && self.ticks == 0 && self.kept.is_none()
    }

    fn seconds(self, once: f32) -> Option<f32> {
        if self.kept.is_some() {
            None
        } else if self.permanent {
            Some(FOR_GOOD)
        } else if self.ticks > 0 {
            Some((self.ticks as f32 / TICKS as f32).clamp(0.1, 30.0))
        } else {
            Some(once)
        }
    }
}

/// The visual effects that are shown.
#[derive(Default)]
pub struct Visuals {
    kept: BTreeMap<u64, Ends>,
    /// The effects that ask for the same look on the same one. The first is the one that is drawn.
    copies: BTreeMap<(EntityId, i32), Vec<u64>>,
    /// Whether what was there already, as after loading, has been shown.
    has_begun: bool,
    /// How many of each are on their way.
    live: std::rc::Rc<std::cell::Cell<[usize; 3]>>,
    classes: BTreeMap<(String, bool), Option<Class>>,
}

impl std::fmt::Debug for Visuals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Visuals")
            .field("live", &self.live.get())
            .finish_non_exhaustive()
    }
}

impl Visuals {
    pub fn forget(&mut self) {
        let classes = std::mem::take(&mut self.classes);
        *self = Self {
            classes,
            ..Self::default()
        };
    }

    /// How many effects, passing beams and kept beams there are.
    #[must_use]
    pub fn count(&self) -> [usize; 3] {
        self.live.get()
    }

    /// Take in what happened. Something else is shown for the events with the numbers in `taken`.
    pub fn see(
        &mut self,
        scene: &mut Scene<'_>,
        shields: &mut Shields,
        powers: &Powers,
        (events, taken): (&[CoreEvent], &BTreeSet<usize>),
    ) {
        for (place, event) in events.iter().enumerate() {
            match event {
                CoreEvent::EffectRemoved { effect, .. } => {
                    if !self.hand_over(*effect)
                        && let Some(ends) = self.kept.remove(effect)
                    {
                        ends.end();
                    }
                }
                CoreEvent::Presentation { change, .. } if !taken.contains(&place) => {
                    self.show(scene, shields, change)
                }
                _ => {}
            }
        }
        if !self.has_begun {
            self.has_begun = true;
            self.resume(scene, shields, powers);
        }
    }

    /// Whether someone shows this look already, as when a script puts it on again and again.
    fn is_copy(&mut self, on: EntityId, effect: i32, kept: u64) -> bool {
        let copies = self.copies.entry((on, effect)).or_default();
        if !copies.contains(&kept) {
            copies.push(kept);
        }
        copies.first() != Some(&kept)
    }

    /// An effect ends. Returns whether another one takes over what was drawn for it.
    fn hand_over(&mut self, effect: u64) -> bool {
        let mut all = self.copies.iter_mut();
        let found = all.find_map(|(key, copies)| {
            let place = copies.iter().position(|kept| *kept == effect)?;
            copies.remove(place);
            Some((*key, place, copies.first().copied()))
        });
        let Some((key, place, next)) = found else {
            return false;
        };
        let Some(next) = next else {
            self.copies.remove(&key);
            return false;
        };
        if place == 0
            && let Some(ends) = self.kept.remove(&effect)
        {
            self.kept.insert(next, ends);
        }
        true
    }

    /// Show what was there already when the area was entered.
    fn resume(&mut self, scene: &mut Scene<'_>, shields: &mut Shields, powers: &Powers) {
        let views = scene
            .play
            .stepper
            .snapshot()
            .presentation
            .kept_visuals
            .clone();
        for view in views {
            if self.kept.contains_key(&view.kept) || powers.shows(view.kept, view.beam.is_some()) {
                continue;
            }
            let lasting = Lasting {
                permanent: view.permanent,
                ticks: 0,
                kept: Some(view.kept),
            };
            if let Some(beam) = view.beam {
                let ends = (beam.source, view.entity, beam.body_part, beam.miss);
                self.beam(scene, view.effect, ends, lasting);
            } else if let Some(index) = scene.index(view.entity) {
                self.on_someone(scene, shields, view.effect, index, lasting);
            }
        }
    }

    fn show(&mut self, scene: &mut Scene<'_>, shields: &mut Shields, change: &PresentationChange) {
        match change {
            PresentationChange::VisualEffectAtLocation {
                effect,
                position,
                permanent,
                ticks,
                ..
            } => {
                let lasting = Lasting {
                    permanent: *permanent,
                    ticks: *ticks,
                    kept: None,
                };
                let at = crate::play::from_core(*position);
                self.at_place(scene, *effect, at, lasting);
            }
            PresentationChange::VisualEffectOnObject {
                effect,
                entity,
                permanent,
                ticks,
                kept,
                ..
            } => {
                let lasting = Lasting {
                    permanent: *permanent,
                    ticks: *ticks,
                    kept: *kept,
                };
                if let Some(index) = scene.index(*entity)
                    && kept.is_none_or(|kept| !self.kept.contains_key(&kept))
                {
                    self.on_someone(scene, shields, *effect, index, lasting);
                }
            }
            PresentationChange::Beam {
                effect,
                source,
                target,
                body_part,
                miss,
                permanent,
                ticks,
                kept,
                ..
            } => {
                let lasting = Lasting {
                    permanent: *permanent,
                    ticks: *ticks,
                    kept: *kept,
                };
                if kept.is_none_or(|kept| !self.kept.contains_key(&kept)) {
                    self.beam(
                        scene,
                        *effect,
                        (*source, *target, *body_part, *miss),
                        lasting,
                    );
                }
            }
            _ => {}
        }
    }

    fn life(&mut self, lasting: Lasting, once: f32) -> Life {
        let ends = lasting
            .kept
            .map(|kept| self.kept.entry(kept).or_default().clone());
        Life {
            seconds: lasting.seconds(once),
            ends,
        }
    }

    /// Count something that is shown until its life is over.
    fn count_in(&self, scene: &mut Scene<'_>, which: usize, life: &Life) {
        let live = std::rc::Rc::clone(&self.live);
        let change = move |live: &std::cell::Cell<[usize; 3]>, by: isize| {
            let mut counts = live.get();
            counts[which] = counts[which].saturating_add_signed(by);
            live.set(counts);
        };
        change(&live, 1);
        let life = life.clone();
        scene.drive(None, move |_, age| {
            let is_over = life.is_over(age);
            if is_over {
                change(&live, -1);
            }
            !is_over
        });
    }

    fn at_place(&mut self, scene: &mut Scene<'_>, effect: i32, at: Vec3, lasting: Lasting) {
        let phases = scene
            .play
            .stepper
            .visual_effect_phases(i64::from(effect), -1);
        let models = phases.impact.iter().chain(&phases.duration);
        let mut is_named = false;
        for model in models {
            is_named = true;
            self.spawn(scene, effect, model, None, at, lasting);
        }
        // The table of an install can name a grenade and have no model for it.
        if !is_named && let Some(family) = family(scene, effect) {
            scene.explode(
                Blast {
                    family,
                    ..Blast::default()
                },
                at,
            );
        }
    }

    fn on_someone(
        &mut self,
        scene: &mut Scene<'_>,
        shields: &mut Shields,
        effect: i32,
        index: usize,
        lasting: Lasting,
    ) {
        if let Some(kept) = lasting.kept {
            if let Some(soaks) = shields.known(scene, index, kept, lasting.permanent)
                && shields.raise(scene, index, kept, soaks)
            {
                return;
            }
            let on = scene.member(index).and_then(|member| member.id);
            if on.is_some_and(|on| self.is_copy(on, effect, kept)) {
                return;
            }
        }
        let stepper = &scene.play.stepper;
        let size = stepper.entity_size_category(index);
        let phases = stepper.visual_effect_phases(i64::from(effect), size);
        let at = scene.feet(index);
        for model in phases.impact.iter().chain(&phases.duration) {
            self.spawn(scene, effect, model, Some(index), at, lasting);
        }
        for prog in &phases.prog {
            let ProgKind::Shell { texture } = &prog.kind else {
                continue;
            };
            let life = match prog.phase {
                "impact" => Life::seconds(SHELL_ONCE),
                "duration" => self.life(lasting, SHELL_ONCE),
                // A shell ends with the effect.
                _ => continue,
            };
            scene.wear_shell(index, texture, life);
        }
    }

    fn spawn(
        &mut self,
        scene: &mut Scene<'_>,
        effect: i32,
        model: &VisualModel,
        index: Option<usize>,
        at: Vec3,
        lasting: Lasting,
    ) {
        if self.live.get()[0] >= MOST {
            return;
        }
        // Without modern effects, the content's own model is shown for everything.
        let (class, family) = if scene.is_on() {
            let class = self.class(scene, &model.resref, lasting.is_once());
            (class, family(scene, effect))
        } else {
            (None, None)
        };
        // Someone is hit in the middle, and not at the feet.
        let place = |scene: &mut Scene<'_>| match index {
            None => at,
            Some(index) => match model.at {
                VisualAt::Root => scene.feet(index) + Vec3::Y,
                VisualAt::Impact => scene.chest(index),
                VisualAt::Head => scene.part(index, 2),
            },
        };
        match (family, class) {
            (Some(_), _) | (None, Some(Class::Explosion { .. })) => {
                let mut blast = Blast {
                    family: family.unwrap_or_default(),
                    ..Blast::default()
                };
                if let Some(Class::Explosion {
                    radius,
                    life,
                    smoke,
                    has_light,
                }) = class
                {
                    (blast.radius, blast.life) = (radius, life);
                    blast.energy = if has_light { 6.0 } else { 4.0 };
                    if let Some(smoke) = smoke {
                        blast.smoke = smoke_of(shown(smoke.x, smoke.y, smoke.z));
                    }
                }
                self.count_in(scene, 0, &Life::seconds(blast.life));
                scene.explode(blast, at);
            }
            (None, Some(Class::Scorch { radius })) => {
                let mark = Mark {
                    seconds: 8.0,
                    ..Mark::scorch(radius * 2.0, 0.3)
                };
                scene.mark(mark, at, Vec3::Y);
            }
            (None, Some(Class::Small(small))) => {
                let life = self.life(lasting, small.life);
                self.count_in(scene, 0, &life);
                let first = place(scene);
                let is_flash = small.kind == content::SmallKind::Burst;
                scene.small(
                    small,
                    Box::new(move |scene| match index {
                        Some(index) if !scene.is_there(index) => None,
                        _ if is_flash => Some(first),
                        Some(index) => Some(scene.feet(index)),
                        None => Some(at),
                    }),
                    life,
                );
            }
            (None, None) => {
                let life = if lasting.is_once() {
                    Life::default()
                } else {
                    self.life(lasting, 0.0)
                };
                let shown = Shown {
                    name: model.resref.clone(),
                    on: index.map(|index| (index, model.at)),
                    at,
                    lasts: !lasting.is_once(),
                };
                let gone = scene.content_model(shown, life);
                self.count_in(scene, 0, &Life::until(&gone));
            }
        }
    }

    fn class(&mut self, scene: &Scene<'_>, model: &str, once: bool) -> Option<Class> {
        let key = (model.to_lowercase(), once);
        let classes = &mut self.classes;
        *classes
            .entry(key)
            .or_insert_with_key(|(name, once)| content::class(scene.play.models.get(name)?, *once))
    }

    fn beam(
        &mut self,
        scene: &mut Scene<'_>,
        effect: i32,
        (source, target, part, misses): (EntityId, EntityId, i32, bool),
        lasting: Lasting,
    ) {
        let (which, most) = if lasting.kept.is_some() {
            (2, MOST_KEPT_BEAMS)
        } else {
            (1, MOST_BEAMS)
        };
        let ends = (scene.index(source), scene.index(target));
        let (Some(source), Some(target)) = ends else {
            return;
        };
        if self.live.get()[which] >= most {
            return;
        }
        let name = scene.play.stepper.visual_effect_name(i64::from(effect));
        let life = self.life(lasting, 1.0);
        self.count_in(scene, which, &life);
        let flips = effect % 2 == 1;
        scene.beam(
            Style::named(&name),
            Box::new(move |scene| {
                // One without a model, or whose model is still being read, has its place all the same.
                if !(scene.is_there(source) && scene.is_there(target)) {
                    return None;
                }
                let from = scene.part(source, part);
                let to = scene.part(target, 1);
                Some([from, if misses { beside(from, to, flips) } else { to }])
            }),
            life,
        );
    }
}

fn family(scene: &Scene<'_>, effect: i32) -> Option<Family> {
    Family::named(&scene.play.stepper.visual_effect_name(i64::from(effect)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_lasts_as_long_as_the_core_says() {
        let lasting = |permanent, ticks, kept| Lasting {
            permanent,
            ticks,
            kept,
        };
        assert_eq!(lasting(false, 0, None).seconds(1.5), Some(1.5));
        assert_eq!(lasting(false, 120, None).seconds(1.5), Some(2.0));
        assert_eq!(lasting(true, 0, None).seconds(1.5), Some(600.0));
        assert_eq!(lasting(true, 0, Some(3)).seconds(1.5), None);
        assert!(lasting(false, 0, None).is_once() && !lasting(false, 0, Some(3)).is_once());
        let ends = Ends::default();
        let life = Life::until(&ends);
        assert!(!life.is_over(1e6));
        ends.end();
        assert!(life.is_over(0.0));
    }
}
