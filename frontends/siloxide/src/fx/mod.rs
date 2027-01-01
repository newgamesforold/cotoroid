// SPDX-License-Identifier: GPL-3.0-or-later
//! What is seen of blows, shots, powers and what they leave on someone.
//!
//! The core says what happens and when; nothing here decides anything. [`Effects`] takes in its events and shows them.

pub mod beams;
pub mod blades;
pub mod bolts;
pub mod bursts;
pub mod classes;
pub mod conditions;
pub mod content;
pub mod detonations;
pub mod dice;
pub mod explosions;
pub mod fights;
pub mod grenades;
pub mod kit;
pub mod marks;
pub mod models;
pub mod numbers;
pub mod palette;
pub mod powers;
pub mod scene;
pub mod shells;
pub mod shields;
pub mod skins;
pub mod strands;
pub mod typed;
pub mod visuals;

use std::collections::BTreeSet;

use cotoroid_protocol::CoreEvent;
use siloxide::asset::Transform;
use siloxide::canvas::Fonts;
use siloxide::prelude::*;

use crate::area::View;
use crate::area::cast::Cast;
use crate::area::tiers::{Level, Tiers};
use crate::play::Play;
use crate::settings;
use blades::Blades;
use conditions::Conditions;
use detonations::Detonations;
use fights::Fights;
use numbers::Letters;
use powers::Powers;
use scene::Shared;
use shields::Shields;
use visuals::Visuals;

/// The letters of the numbers.
const FONT: &[u8] = include_bytes!("../../../godot/fonts/Saira.ttf");

/// Everything that is shown at the moment. A resource of the tree.
#[derive(Default)]
pub struct Effects {
    shared: Shared,
    pub blades: Blades,
    pub fights: Fights,
    pub conditions: Conditions,
    pub shields: Shields,
    pub detonations: Detonations,
    pub visuals: Visuals,
    pub powers: Powers,
    /// Events that something else than the game wants to be shown.
    extra: Vec<CoreEvent>,
    /// Places where something struck, for the force fields that are there.
    struck: Vec<Vec3>,
    root: Option<NodeId>,
    serial: Option<(u64, u64)>,
    now: f64,
}

impl std::fmt::Debug for Effects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Effects")
            .field("pieces", &self.shared.count())
            .finish_non_exhaustive()
    }
}

impl Effects {
    /// Show something as if the core had said it. It has no other consequence.
    pub fn show(&mut self, event: CoreEvent) {
        self.extra.push(event);
    }

    /// Ripple the force fields at a place, as a shot that is stopped there does.
    pub fn strike_field(&mut self, at: Vec3) {
        self.struck.push(at);
    }

    /// Whether what someone holds in the right hand is in the air.
    #[must_use]
    pub fn is_thrown(&self, index: usize) -> bool {
        self.shared.thrown.contains(&index)
    }

    /// How many coats lie over bodies, such as those of powers and conditions.
    #[must_use]
    pub fn skins(&self) -> usize {
        self.shared.skins.count()
    }

    /// How many bodies are drawn again as a shell.
    #[must_use]
    pub fn shells(&self) -> usize {
        self.shared.shells.count()
    }

    /// How many ripples are running on force fields.
    #[must_use]
    pub fn ripples(&self) -> usize {
        self.shared.ripples.count()
    }

    /// How many things are on their way, and how many marks are left.
    #[must_use]
    pub fn count(&self) -> [usize; 2] {
        [self.shared.count(), self.shared.marks.count()]
    }

    /// Make all materials while the first area loads.
    fn prepare(&mut self, tree: &mut Tree) {
        self.shared.kit.level = level(tree);
        self.shared.kit.prepare(tree);
        self.shared.skins.prepare(tree, &mut self.shared.kit);
        self.shields.prepare(tree, &mut self.shared.kit);
        self.blades.prepare(tree, &mut self.shared.kit);
    }

    fn forget(&mut self, tree: &mut Tree) {
        self.shared.forget(tree);
        self.blades.forget(tree);
        self.fights.forget();
        self.conditions.forget();
        self.shields.forget(tree);
        self.visuals.forget();
        self.powers.forget();
        self.detonations.forget();
        self.root = None;
        self.now = 0.0;
    }

    fn frame(&mut self, tree: &mut Tree, play: &Play, cast: &Cast, delta: f32) {
        if self.serial != cast.serial {
            self.forget(tree);
            self.serial = cast.serial;
        }
        let root = *self
            .root
            .get_or_insert_with(|| tree.spawn_3d(cast.stage, "effects", Transform::IDENTITY));
        self.shared.kit.level = level(tree);
        let is_held = play.stepper.clock_is_held();
        tree.set_node_speed(root, if is_held { 0.0 } else { 1.0 });
        // Never back: a frame that comes early shows the last moment again.
        let now = play.stepper.tick().0 as f64 - 1.0 + play.stepper.alpha();
        self.now = self.now.max(now);
        let seconds = if is_held { 0.0 } else { delta };
        let mut events = std::mem::take(&mut self.extra);
        events.extend(play.events.iter().cloned());
        let struck = std::mem::take(&mut self.struck);
        let (blades, fights, conditions) =
            (&mut self.blades, &mut self.fights, &mut self.conditions);
        let (shields, visuals, powers) = (&mut self.shields, &mut self.visuals, &mut self.powers);
        let detonations = &mut self.detonations;
        let shows_conditions = settings::is_on(tree, "display.status_looks");
        self.shared
            .frame(tree, (play, cast), root, (self.now, seconds), |scene| {
                for at in struck {
                    scene.strike_field(at);
                }
                blades.see(scene, &events);
                blades.advance(scene);
                fights.see(scene, &events);
                fights.advance(scene);
                shields.see(scene, &events);
                *scene.blade_colors = blades.colors();
                // Without modern effects, a power looks as its models do. What has begun may end.
                let taken = if scene.is_on() {
                    powers.see(scene, &events)
                } else {
                    powers.see(scene, &[]);
                    BTreeSet::new()
                };
                visuals.see(scene, shields, powers, (&events, &taken));
                shields.advance(scene);
                detonations.advance(scene);
                conditions.see(scene, &events);
                let is_on = scene.is_on();
                conditions.advance(scene, shows_conditions, |index, look| {
                    !is_on || powers.replaces(index, look)
                });
            });
    }
}

/// How much the player wants to see of effects.
fn level(tree: &Tree) -> Level {
    let tiers = Tiers::read(tree);
    if tiers.is_classic {
        Level::Off
    } else {
        tiers.level
    }
}

/// Lets [`Effects`] move on.
#[derive(Debug)]
struct Showing;

impl Behavior for Showing {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        tree.with_resource::<Effects, _>(|effects, tree| {
            tree.with_resource::<Play, _>(|play, tree| {
                effects.prepare(tree);
                let Some(cast) = tree.resource::<Cast>().cloned() else {
                    return;
                };
                if tree.resource::<View>().is_some_and(|view| view.ready) {
                    effects.frame(tree, play, &cast, delta);
                } else if let Some(arrived) = arrived(&play.events) {
                    // It is shown once the area is there.
                    effects.extra = arrived.to_vec();
                }
            });
        });
    }
}

/// What happened in another area after the party came there, if it did so now: a frame can take in more than one step of
/// the game.
fn arrived(events: &[CoreEvent]) -> Option<&[CoreEvent]> {
    let came = |event: &CoreEvent| matches!(event, CoreEvent::ModuleChanged { .. });
    let place = events.iter().rposition(came)?;
    events.get(place + 1..)
}

/// Prepare the letters of the numbers, once for as long as the program runs.
pub fn prepare(tree: &mut Tree, fonts: &mut Fonts) -> Result<(), BoxError> {
    let font = fonts.add(FONT.to_vec())?;
    tree.insert_resource(Letters(fonts.with_weight(font, 700.0)));
    Ok(())
}

/// Show the effects of the game that is being played.
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<(), BoxError> {
    tree.insert_resource(Effects::default());
    let node = tree.spawn(parent, "effects");
    tree.attach(node, Showing);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{
        EntityId, Facing, Position, PresentationChange, Tick, TransitionSource,
    };

    #[test]
    fn what_happens_after_the_party_arrives_is_kept_for_the_new_area() {
        let changed = CoreEvent::ModuleChanged {
            tick: Tick(1),
            source: TransitionSource::Door,
            from: "there".into(),
            module: "here".into(),
            area: "here".into(),
            reentered: false,
            waypoint: "in".into(),
            arrival: Position::new(0, 0, 0),
            facing: Facing(0),
        };
        let later = CoreEvent::Presentation {
            tick: Tick(2),
            change: PresentationChange::VisualEffectOnObject {
                effect: 1,
                entity: EntityId {
                    index: 1,
                    generation: 0,
                },
                permanent: false,
                ticks: 0,
                kept: None,
                spell: None,
                creator: None,
            },
        };
        assert_eq!(arrived(std::slice::from_ref(&later)), None);
        let events = [later.clone(), changed, later.clone()];
        assert_eq!(arrived(&events), Some(std::slice::from_ref(&later)));
    }
}
