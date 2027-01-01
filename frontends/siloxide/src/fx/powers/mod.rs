// SPDX-License-Identifier: GPL-3.0-or-later
//! The powers of the Force: how they gather, how they are let go, what they do to those they reach, and what lasts.
//!
//! [`Powers`] follows every cast from its beginning. The core says when it takes effect, whom it reaches and who withstands it.
//! Scripts also show the visual effects of these powers without anyone who casts one; those get the same looks, on their
//! target only.

pub mod blessings;
pub mod dark;
pub mod designs;
pub mod droids;
pub mod holds;
pub mod light;
pub mod mind;
pub mod parts;
pub mod pushes;
pub mod storms;
pub mod throws;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use cotoroid_frontend::stepper::status_looks::StatusLook;
use cotoroid_protocol::{
    ActionId, CoreEvent, EffectDuration, EffectKind, EntityId, PresentationChange, SaveResult,
};
use siloxide::prelude::*;

use super::palette::Side;
use super::scene::{Ends, Scene, TICKS};
use super::skins::SkinId;
use designs::{Family, Look};

/// More are not followed at once. The oldest goes for a new one.
const MOST: usize = 32;
/// How long after its end something can still belong to a cast, in seconds.
const GRACE: f64 = 1.0;
/// How long after it was let go someone can still withstand it.
const CLAIMS: f64 = 4.0;
/// A visual effect without a cast has this long to gather.
const SOON: f32 = 0.05;

/// A power that someone uses.
#[derive(Debug, Clone)]
pub struct Power {
    pub look: Look,
    pub side: Side,
    pub caster: Option<usize>,
    pub target: Option<usize>,
    pub place: Option<Vec3>,
    /// How long it gathers, and how long the arm stays out after that, in seconds.
    pub gather: f32,
    pub arm: f32,
    /// How far it reaches by the tables, and whether the caster is the middle of that.
    pub area: Option<(f32, bool)>,
    /// Nobody casts it: only what is seen on the target is shown.
    pub is_alone: bool,
    pub released: Ends,
    /// It is over, or it was broken off.
    pub over: Ends,
    /// Whom a thrown blade still has to reach.
    pub queue: Rc<RefCell<VecDeque<usize>>>,
}

impl Power {
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.side == Side::Dark
    }

    #[must_use]
    pub fn is_light(&self) -> bool {
        self.side == Side::Light
    }

    /// It is only the beam of a script between two people.
    #[must_use]
    pub fn is_beam(&self) -> bool {
        !self.is_alone && self.gather <= SOON && self.area.is_none()
    }

    /// Where it is aimed at: the chest of the target, a place on the floor, or ahead.
    pub fn goal(&self, scene: &mut Scene<'_>) -> Vec3 {
        if let Some(target) = self.target {
            return scene.chest(target);
        }
        if let Some(place) = self.place {
            return place + Vec3::Y;
        }
        let Some(caster) = self.caster else {
            return Vec3::ZERO;
        };
        scene.chest(caster) + scene.ahead(caster) * 5.0
    }

    /// The middle of its area, on the floor.
    #[must_use]
    pub fn middle(&self, scene: &Scene<'_>, own_first: bool) -> Vec3 {
        let on_caster = self.area.map_or(own_first, |area| area.1);
        let someone = if on_caster {
            self.caster.or(self.target)
        } else {
            self.target
        };
        match (someone, self.place) {
            (Some(index), _) => scene.feet(index),
            (None, Some(place)) => place,
            (None, None) => self.caster.map_or(Vec3::ZERO, |index| scene.feet(index)),
        }
    }

    #[must_use]
    pub fn radius(&self) -> f32 {
        let own = self.area.map(|area| area.0).filter(|radius| *radius > 0.0);
        own.or(self.look.radius()).unwrap_or(0.0)
    }
}

/// Something that lasts on someone.
#[derive(Debug, Clone, Default)]
pub struct Lasts {
    pub ends: Ends,
    /// It lights up when the power does something again.
    pub skins: Vec<SkinId>,
}

#[derive(Debug)]
struct Held {
    lasts: Lasts,
    effects: BTreeSet<u64>,
    /// In ticks.
    until: Option<f64>,
}

#[derive(Debug)]
struct Cast {
    power: Power,
    action: Option<ActionId>,
    spell: i32,
    /// When it is let go even if nobody says so, in ticks.
    latest: f64,
    /// When it was let go.
    since: Option<f64>,
    broken: bool,
    reached: BTreeSet<usize>,
    waiting: Vec<usize>,
    /// Who withstood it.
    weaker: BTreeSet<usize>,
    held: BTreeMap<usize, Held>,
}

/// The powers that are shown.
#[derive(Debug, Default)]
pub struct Powers {
    casts: Vec<Cast>,
    has_begun: bool,
}

impl Powers {
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// How many casts are followed, and how many people have something of one on them.
    #[must_use]
    pub fn count(&self) -> [usize; 2] {
        let held = self.casts.iter().map(|cast| cast.held.len()).sum();
        [self.casts.len(), held]
    }

    /// Whether a condition is not to be shown, because the power that causes it has a look of its own.
    #[must_use]
    pub fn replaces(&self, index: usize, condition: StatusLook) -> bool {
        self.casts
            .iter()
            .any(|cast| cast.held.contains_key(&index) && cast.power.look.replaces(condition))
    }

    /// Take in what happened. Returns the places of the events that something here is shown for.
    pub fn see(&mut self, scene: &mut Scene<'_>, events: &[CoreEvent]) -> BTreeSet<usize> {
        let now = scene.now;
        if !self.has_begun {
            self.has_begun = true;
            // Without modern effects, the models of the content show what lasts.
            if scene.is_on() {
                self.resume(scene);
            }
        }
        let mut taken = BTreeSet::new();
        for (place, event) in events.iter().enumerate() {
            if self.take(scene, event, now) {
                taken.insert(place);
            }
        }
        for cast in &mut self.casts {
            if cast.since.is_none() && !cast.broken && now >= cast.latest {
                release(scene, cast, now);
            }
            reach(scene, cast);
            let over = |held: &Held| held.until.is_some_and(|until| now >= until);
            cast.held.retain(|index, held| {
                let stays = !over(held) && scene.is_here(*index);
                if !stays {
                    held.lasts.ends.end();
                }
                stays
            });
        }
        self.casts.retain(|cast| {
            let long = |since: f64| (now - since) / TICKS;
            let is_over = cast.broken
                || cast.held.is_empty()
                    && cast.since.is_some_and(|since| {
                        long(since) > f64::from(cast.power.arm) + GRACE + CLAIMS
                    });
            if is_over {
                cast.power.over.end();
            }
            !is_over
        });
        taken
    }

    fn take(&mut self, scene: &mut Scene<'_>, event: &CoreEvent, now: f64) -> bool {
        match event {
            CoreEvent::CastStarted { fake: false, .. } => self.begin(scene, event),
            CoreEvent::CastCompleted { action, target, .. } => {
                let target = target.and_then(|target| scene.index(target));
                if let Some(cast) = self.by_action(*action) {
                    cast.power.target = cast.power.target.or(target);
                    release(scene, cast, now);
                    if let Some(target) = target {
                        cast.meet(target);
                    }
                }
            }
            CoreEvent::CastFailed { action, .. } => {
                if let Some(cast) = self.by_action(*action)
                    && cast.since.is_none()
                {
                    cast.broken = true;
                    cast.power.over.end();
                }
            }
            CoreEvent::EffectApplied {
                target,
                effect,
                kind,
                values,
                creator,
                spell,
                duration,
                expires,
                ..
            } => {
                let creator = creator.and_then(|creator| scene.index(creator));
                let Some(index) = scene.index(*target) else {
                    return false;
                };
                let Some(cast) = self.belongs(*spell, creator, now) else {
                    return false;
                };
                if *kind == EffectKind::LightsaberThrow {
                    let more = values.iter().take(3).filter_map(|slot| {
                        let slot = u32::try_from(*slot).ok()?;
                        scene.play.stepper.index_of_slot(slot)
                    });
                    let more: Vec<usize> = more.collect();
                    throws::chain(&cast.power, &more);
                    return false;
                }
                cast.meet(index);
                if *duration != EffectDuration::Instant {
                    let until = expires.map(|tick| tick.0 as f64);
                    if cast.since.is_none() {
                        release(scene, cast, now);
                    }
                    reach(scene, cast);
                    hold(scene, cast, index, Some(*effect), until);
                }
            }
            CoreEvent::EffectRemoved { effect, .. } => {
                for cast in &mut self.casts {
                    cast.held.retain(|_, held| {
                        let was = held.effects.remove(effect);
                        let stays = !(was && held.effects.is_empty());
                        if !stays {
                            held.lasts.ends.end();
                        }
                        stays
                    });
                }
            }
            CoreEvent::Damaged { target, source, .. } => {
                let index = scene.index(*target);
                let source = source.and_then(|source| scene.index(source));
                let Some(index) = index else { return false };
                let mut is_held = false;
                for cast in &self.casts {
                    if let Some(held) = cast.held.get(&index) {
                        is_held = true;
                        for skin in &held.lasts.skins {
                            scene.flare(*skin);
                        }
                        pulse(scene, &cast.power, index);
                    }
                }
                if !is_held && source.is_some() && source != Some(index) {
                    let own =
                        |cast: &&mut Cast| cast.power.caster == source && !cast.power.is_alone;
                    if let Some(cast) = self.casts.iter_mut().filter(own).rfind(|cast| {
                        cast.since.is_some_and(|since| {
                            (now - since) / TICKS < f64::from(cast.power.arm) + GRACE
                        })
                    }) {
                        cast.meet(index);
                    }
                }
            }
            CoreEvent::SavingThrowRolled {
                creature, result, ..
            } => {
                if let Some(index) = scene.index(*creature) {
                    self.withstand(scene, index, *result, now);
                }
            }
            CoreEvent::AttackResolved {
                target, hit: false, ..
            } => {
                if let Some(index) = scene.index(*target) {
                    self.shrug(scene, index);
                }
            }
            CoreEvent::Presentation { change, .. } => return self.visual(scene, change, now),
            _ => {}
        }
        false
    }

    fn by_action(&mut self, action: ActionId) -> Option<&mut Cast> {
        self.casts
            .iter_mut()
            .find(|cast| cast.action == Some(action))
    }

    /// The cast that something with this power comes from.
    fn belongs(&mut self, spell: i32, creator: Option<usize>, now: f64) -> Option<&mut Cast> {
        if spell < 0 {
            return None;
        }
        self.casts.iter_mut().rfind(|cast| {
            let long = |since: f64| (now - since) / TICKS;
            cast.spell == spell
                && !cast.broken
                && (creator.is_none() || creator == cast.power.caster)
                && cast
                    .since
                    .is_none_or(|since| long(since) < f64::from(cast.power.arm) + GRACE)
        })
    }

    fn begin(&mut self, scene: &mut Scene<'_>, event: &CoreEvent) {
        let CoreEvent::CastStarted {
            tick,
            action,
            caster,
            spell,
            target,
            location,
            impact_tick,
            end_tick,
            ..
        } = event
        else {
            return;
        };
        let stepper = &scene.play.stepper;
        let number = i64::from(*spell);
        let Some(look) = Look::of_power(&stepper.spell_constant_name(number)) else {
            return;
        };
        let Some(caster) = scene.index(*caster) else {
            return;
        };
        let seconds = |ticks: u64| ticks as f32 / TICKS as f32;
        let arm = stepper.power_phase_ticks(number).map(|(conjure, cast, _)| {
            let down = (tick.0 + conjure + cast).min(end_tick.0);
            seconds(down.saturating_sub(impact_tick.0)).clamp(0.0, 4.0)
        });
        let power = Power {
            look,
            side: Side::named(stepper.spell_side(number)),
            caster: Some(caster),
            target: target.and_then(|target| scene.index(target)),
            place: location.map(crate::play::from_core),
            gather: seconds(impact_tick.0.saturating_sub(tick.0)).clamp(SOON, 1.5),
            arm: arm.unwrap_or(0.8).max(0.25),
            area: stepper
                .power_area(*spell)
                .map(|(radius, own)| (radius as f32, own)),
            is_alone: false,
            released: Ends::default(),
            over: Ends::default(),
            queue: Rc::default(),
        };
        let latest = impact_tick.0 as f64 + 0.25 * TICKS;
        self.follow(scene, power, (Some(*action), *spell, latest));
    }

    fn follow(
        &mut self,
        scene: &mut Scene<'_>,
        power: Power,
        (action, spell, latest): (Option<ActionId>, i32, f64),
    ) {
        if self.casts.len() >= MOST {
            for held in self.casts.remove(0).held.values() {
                held.lasts.ends.end();
            }
        }
        if !power.is_alone {
            scene.gather(&power);
            prepare(scene, &power);
        }
        self.casts.push(Cast {
            power,
            action,
            spell,
            latest,
            since: None,
            broken: false,
            reached: BTreeSet::new(),
            waiting: Vec::new(),
            weaker: BTreeSet::new(),
            held: BTreeMap::new(),
        });
    }

    fn withstand(&mut self, scene: &mut Scene<'_>, index: usize, result: SaveResult, now: f64) {
        let is_held = self.casts.iter().any(|cast| cast.held.contains_key(&index));
        if is_held && result == SaveResult::Succeeded {
            self.shrug(scene, index);
        }
        if result == SaveResult::Failed {
            return;
        }
        let can = |cast: &Cast| {
            !cast.broken
                && !cast.power.is_alone
                && cast.power.caster != Some(index)
                && !cast.held.contains_key(&index)
                && cast
                    .since
                    .is_some_and(|since| (now - since) / TICKS < CLAIMS)
        };
        let aimed = |cast: &Cast| cast.power.target == Some(index);
        let place = self
            .casts
            .iter()
            .rposition(|cast| can(cast) && aimed(cast))
            .or_else(|| {
                let wide = |cast: &Cast| can(cast) && cast.power.look.radius().is_some();
                self.casts.iter().rposition(wide)
            });
        if let Some(cast) = place.and_then(|place| self.casts.get_mut(place)) {
            cast.weaker.insert(index);
            cast.meet(index);
        }
    }

    /// A blow or a power that did not get through to someone who is protected.
    fn shrug(&mut self, scene: &mut Scene<'_>, index: usize) {
        for cast in &self.casts {
            if let Some(held) = cast.held.get(&index)
                && matches!(cast.power.look, Look::Aura | Look::Shield | Look::Armour)
            {
                for skin in &held.lasts.skins {
                    scene.flare(*skin);
                }
                blessings::ripple(scene, index);
            }
        }
    }

    /// A visual effect of a script. Returns whether it is shown here.
    fn visual(&mut self, scene: &mut Scene<'_>, change: &PresentationChange, now: f64) -> bool {
        let (effect, spell, creator) = match change {
            PresentationChange::VisualEffectAtLocation {
                effect,
                spell,
                creator,
                ..
            }
            | PresentationChange::VisualEffectOnObject {
                effect,
                spell,
                creator,
                ..
            }
            | PresentationChange::Beam {
                effect,
                spell,
                creator,
                ..
            } => (*effect, *spell, *creator),
            _ => return false,
        };
        let creator = creator.and_then(|creator| scene.index(creator));
        if let Some(cast) = spell.and_then(|spell| self.belongs(spell, creator, now)) {
            match change {
                PresentationChange::Beam { target, .. } if cast.power.look.has_beams() => {
                    if let Some(index) = scene.index(*target) {
                        cast.meet(index);
                    }
                    return true;
                }
                PresentationChange::Beam { .. } => return false,
                PresentationChange::VisualEffectOnObject { entity, .. } => {
                    let index = scene.index(*entity);
                    if let Some(index) = index.filter(|index| Some(*index) != cast.power.caster) {
                        cast.meet(index);
                    }
                    return true;
                }
                _ => return true,
            }
        }
        let name = scene.play.stepper.visual_effect_name(i64::from(effect));
        if name.to_uppercase().contains("_JUMP") {
            let at = match change {
                PresentationChange::VisualEffectAtLocation { position, .. } => {
                    Some(crate::play::from_core(*position))
                }
                PresentationChange::VisualEffectOnObject { entity, .. } => {
                    scene.index(*entity).map(|index| scene.feet(index))
                }
                _ => None,
            };
            if let Some(at) = at {
                pushes::jump(scene, at);
            }
            return at.is_some();
        }
        let Some(look) = look_of(scene, effect) else {
            return false;
        };
        if look.needs_its_power() {
            let stepper = &scene.play.stepper;
            let cause = spell.map(|spell| stepper.spell_constant_name(i64::from(spell)));
            if cause.and_then(|cause| Look::of_power(&cause)) != Some(look) {
                return false;
            }
        }
        // What lasts without a cast is drawn here only if the look has something that stays.
        let is_kept = match change {
            PresentationChange::VisualEffectOnObject { kept, .. } => {
                kept.is_some() && !look.stays()
            }
            PresentationChange::Beam { kept, .. } => kept.is_some(),
            _ => false,
        };
        if is_kept {
            return false;
        }
        self.alone(scene, look, change, now);
        true
    }

    /// Whether the look of a power stands for this lasting effect, so that nothing else has to show it.
    #[must_use]
    pub fn shows(&self, effect: u64, is_beam: bool) -> bool {
        self.casts.iter().any(|cast| {
            (!is_beam || cast.power.look.has_beams())
                && cast
                    .held
                    .values()
                    .any(|held| held.effects.contains(&effect))
        })
    }

    /// The same look that a script asked for is on someone already: it is one more reason for it to stay.
    fn joins(&mut self, look: Look, index: usize, effect: u64) -> bool {
        let same = |cast: &&mut Cast| cast.spell < 0 && cast.power.look == look;
        let held = self.casts.iter_mut().filter(same);
        let mut held = held.filter_map(|cast| cast.held.get_mut(&index));
        let Some(held) = held.next() else {
            return false;
        };
        held.effects.insert(effect);
        held.until = None;
        true
    }

    /// Show the look of a power that nobody casts.
    fn alone(&mut self, scene: &mut Scene<'_>, look: Look, change: &PresentationChange, now: f64) {
        let (caster, target, place, permanent, ticks, kept) = match change {
            PresentationChange::VisualEffectAtLocation {
                position,
                permanent,
                ticks,
                ..
            } => (None, None, Some(*position), *permanent, *ticks, None),
            PresentationChange::VisualEffectOnObject {
                entity,
                permanent,
                ticks,
                kept,
                ..
            } => (None, Some(*entity), None, *permanent, *ticks, *kept),
            PresentationChange::Beam {
                source,
                target,
                permanent,
                ticks,
                kept,
                ..
            } => (
                Some(*source),
                Some(*target),
                None,
                *permanent,
                *ticks,
                *kept,
            ),
            _ => return,
        };
        let lasts = if permanent {
            None
        } else {
            Some(ticks as f32 / TICKS as f32).filter(|seconds| *seconds > 0.0)
        };
        let find = |id: Option<EntityId>| id.and_then(|id| scene.index(id));
        if let (Some(kept), Some(index)) = (kept, find(target))
            && self.joins(look, index, kept)
        {
            return;
        }
        let power = Power {
            look,
            side: scene.side_of(look),
            caster: find(caster),
            target: find(target),
            place: place.map(crate::play::from_core),
            gather: SOON,
            arm: lasts.unwrap_or(0.8).clamp(0.25, 30.0),
            area: None,
            is_alone: caster.is_none(),
            released: Ends::default(),
            over: Ends::default(),
            queue: Rc::default(),
        };
        let target = power.target;
        self.follow(scene, power, (None, -1, now));
        let Some(cast) = self.casts.last_mut() else {
            return;
        };
        release(scene, cast, now);
        if let Some(target) = target {
            cast.meet(target);
            reach(scene, cast);
            if kept.is_some() || permanent || ticks > 0 {
                let until = lasts.map(|seconds| now + f64::from(seconds) * TICKS);
                hold(scene, cast, target, kept, until.filter(|_| kept.is_none()));
            }
        }
    }

    /// Show what lasts already when an area is entered.
    fn resume(&mut self, scene: &mut Scene<'_>) {
        let now = scene.now;
        for own in scene.play.stepper.power_holds() {
            let number = i64::from(own.spell);
            let stepper = &scene.play.stepper;
            let Some(look) = Look::of_power(&stepper.spell_constant_name(number)) else {
                continue;
            };
            let side = Side::named(stepper.spell_side(number));
            let is_same = |cast: &Cast| cast.spell == own.spell && cast.power.caster == own.creator;
            let place = self.casts.iter().position(is_same).unwrap_or_else(|| {
                let power = Power {
                    look,
                    side,
                    caster: own.creator,
                    target: None,
                    place: None,
                    gather: SOON,
                    arm: 0.25,
                    area: None,
                    // Nothing of the cast itself is shown again.
                    is_alone: true,
                    released: Ends::default(),
                    over: Ends::default(),
                    queue: Rc::default(),
                };
                power.released.end();
                self.follow(scene, power, (None, own.spell, now));
                self.casts.len() - 1
            });
            if let Some(cast) = self.casts.get_mut(place) {
                cast.since = Some(now);
                cast.reached.insert(own.index);
                let until = (!own.permanent).then_some(now + own.ticks_left as f64);
                hold(scene, cast, own.index, Some(own.effect), until);
            }
        }
        self.resume_alone(scene, now);
    }

    /// Show again what stays of the looks that scripts asked for.
    fn resume_alone(&mut self, scene: &mut Scene<'_>, now: f64) {
        let snapshot = scene.play.stepper.snapshot();
        for view in snapshot.presentation.kept_visuals.clone() {
            if view.beam.is_some() || self.shows(view.kept, false) {
                continue;
            }
            let look = look_of(scene, view.effect).filter(|look| look.stays());
            let (Some(look), Some(index)) = (look, scene.index(view.entity)) else {
                continue;
            };
            if look.needs_its_power() || self.joins(look, index, view.kept) {
                continue;
            }
            let power = Power {
                look,
                side: scene.side_of(look),
                caster: None,
                target: Some(index),
                place: None,
                gather: SOON,
                arm: 0.25,
                area: None,
                is_alone: true,
                released: Ends::default(),
                over: Ends::default(),
                queue: Rc::default(),
            };
            power.released.end();
            self.follow(scene, power, (None, -1, now));
            if let Some(cast) = self.casts.last_mut() {
                cast.since = Some(now);
                cast.reached.insert(index);
                hold(scene, cast, index, Some(view.kept), None);
            }
        }
    }
}

/// The look that a visual effect of the tables has, by the name of its constant or of its row.
fn look_of(scene: &Scene<'_>, effect: i32) -> Option<Look> {
    let stepper = &scene.play.stepper;
    let effect = i64::from(effect);
    Look::of_effect(&stepper.visual_effect_name(effect))
        .or_else(|| Look::of_effect(&stepper.visual_effect_label(effect)))
}

impl Cast {
    /// Someone is reached. It is shown once all that happened at the same time is known.
    fn meet(&mut self, index: usize) {
        let is_own = self.power.caster == Some(index) && self.power.target != Some(index);
        let hits_own = matches!(
            self.power.look.family(),
            Family::Heal | Family::Blessing | Family::Mind
        );
        if (!is_own || hits_own) && self.reached.insert(index) {
            self.waiting.push(index);
        }
    }
}

fn release(scene: &mut Scene<'_>, cast: &mut Cast, now: f64) {
    if cast.since.is_some() {
        return;
    }
    cast.since = Some(now);
    let power = &cast.power;
    power.released.end();
    if let Some(caster) = power.caster {
        // It leaves the hand with a flash.
        let at = scene.spot(caster, parts::Spot::Chest);
        scene.flash_light(at, super::palette::FORCE_RIM, 1.0, 3.5, 0.2);
    }
    match power.look.family() {
        Family::Push => pushes::release(scene, power),
        Family::Hold => holds::release(scene, power),
        Family::Droid => droids::release(scene, power),
        Family::Mind => mind::release(scene, power),
        Family::Drain => dark::field(scene, power),
        Family::Sickness | Family::Choke => {}
        Family::Heal => light::release(scene, power),
        Family::Blessing => blessings::release(scene, power),
        Family::Strip => light::strip(scene, power),
        Family::Lightning => storms::release(scene, power),
        Family::Throw => {}
    }
}

/// Show whom it has reached.
fn reach(scene: &mut Scene<'_>, cast: &mut Cast) {
    if cast.since.is_none() {
        return;
    }
    let is_first = cast.reached.len() == cast.waiting.len();
    let power = &cast.power;
    for (n, index) in std::mem::take(&mut cast.waiting).into_iter().enumerate() {
        if !scene.is_here(index) {
            continue;
        }
        let weaker = cast.weaker.contains(&index);
        match power.look.family() {
            Family::Push => pushes::reach(scene, power, index, weaker),
            Family::Hold => holds::reach(scene, power, index, weaker),
            Family::Droid => droids::reach(scene, power, index, weaker),
            Family::Mind => mind::reach(scene, power, index, weaker),
            Family::Drain => dark::drain(scene, power, index, weaker),
            Family::Sickness => dark::sicken(scene, power, index, weaker),
            Family::Choke => dark::grip(scene, power, index, weaker),
            Family::Heal => light::bless(scene, power, index),
            Family::Lightning => storms::strike(scene, power, index, (weaker, is_first && n == 0)),
            Family::Throw => {
                if power.target != Some(index) {
                    throws::queue(power, index);
                }
            }
            Family::Blessing | Family::Strip => {}
        }
    }
}

/// Let something of it last on someone.
fn hold(
    scene: &mut Scene<'_>,
    cast: &mut Cast,
    index: usize,
    effect: Option<u64>,
    until: Option<f64>,
) {
    if let Some(held) = cast.held.get_mut(&index) {
        held.effects.extend(effect);
        // Forever beats any time.
        held.until = held.until.zip(until).map(|(a, b)| a.max(b));
        return;
    }
    if cast.weaker.contains(&index) || !scene.is_here(index) {
        return;
    }
    let power = &cast.power;
    let ends = Ends::default();
    let seconds = until.map(|until| ((until - scene.now) / TICKS) as f32);
    let skins = match power.look.family() {
        Family::Push => pushes::hold(scene, power, index, &ends),
        Family::Choke => dark::choke(scene, power, index, &ends),
        Family::Sickness => dark::linger(scene, power, index, (&ends, seconds)),
        Family::Blessing => blessings::hold(scene, power, index, &ends),
        Family::Lightning => {
            if power.is_alone {
                storms::cling(scene, index, &ends);
            }
            Vec::new()
        }
        _ => Vec::new(),
    };
    for skin in &skins {
        let (skin, ends) = (*skin, ends.clone());
        scene.drive(None, move |scene, _| {
            if ends.is_over() {
                scene.take_off(skin, 0.4);
            }
            !ends.is_over()
        });
    }
    cast.held.insert(
        index,
        Held {
            lasts: Lasts { ends, skins },
            effects: effect.into_iter().collect(),
            until,
        },
    );
}

/// What is seen shortly before it is let go.
fn prepare(scene: &mut Scene<'_>, power: &Power) {
    match power.look.family() {
        Family::Push => pushes::prepare(scene, power),
        Family::Hold | Family::Droid => holds::prepare(scene, power),
        Family::Mind => mind::prepare(scene, power),
        Family::Lightning => storms::prepare(scene, power),
        Family::Throw => throws::throw(scene, power),
        _ => {}
    }
}

/// It does something to someone again.
fn pulse(scene: &mut Scene<'_>, power: &Power, index: usize) {
    match power.look.family() {
        Family::Choke => dark::squeeze(scene, power, index),
        Family::Sickness => dark::hurt(scene, power, index),
        _ => {}
    }
}

impl Scene<'_> {
    /// The side of the power that has this look.
    fn side_of(&self, look: Look) -> Side {
        match look.family() {
            Family::Choke | Family::Sickness | Family::Drain | Family::Lightning => Side::Dark,
            Family::Heal => Side::Light,
            Family::Mind if matches!(look, Look::Fear | Look::Horror | Look::Insanity) => {
                Side::Dark
            }
            Family::Mind => Side::Light,
            Family::Blessing
                if matches!(look, Look::Valor | Look::KnightMind | Look::MindMastery) =>
            {
                Side::Light
            }
            _ => Side::Universal,
        }
    }
}
