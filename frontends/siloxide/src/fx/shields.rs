// SPDX-License-Identifier: GPL-3.0-or-later
//! Energy shields: a net of cells close round the body, which lights up where something is soaked.

use std::collections::BTreeMap;

use cotoroid_protocol::CoreEvent;
use glam::Vec4;
use siloxide::prelude::*;
use siloxide::render::{Material, MaterialId, Value};
use siloxide::world::{LookId, Rig};

use super::bursts::Spray;
use super::kit::{Kit, Paint, shader};
use super::palette::{TECH_SHIELD, hex};
use super::scene::Scene;

/// More are not shown at once.
const MOST: usize = 12;
/// The damage of blows. A shield that soaks it soaks everything.
const BLOWS: i32 = 7;
const RISES: f32 = 0.3;
const FALLS: f32 = 0.4;
/// How long a hit is seen.
const HIT: f32 = 0.8;
const ALL_DAMAGE: Vec3 = hex(0x8F_EC_FF);

/// What the core says of one that someone has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Soaks {
    /// The kinds of damage, by the bits of the scripts. 0 for all.
    pub mask: i32,
    pub permanent: bool,
}

impl Soaks {
    #[must_use]
    pub fn takes(self, damage: i32) -> bool {
        self.mask == 0 || self.mask & damage != 0 || damage == 0
    }

    fn is_dense(self) -> bool {
        self.mask & BLOWS != 0 || self.permanent
    }
}

struct Shield {
    index: usize,
    effect: u64,
    soaks: Soaks,
    material: siloxide::render::MaterialId,
    on: Option<(NodeId, LookId)>,
    age: f32,
    /// How long it has been going.
    going: Option<f32>,
    /// Where it was hit, from the middle of the body, and how long ago.
    hits: Vec<(Vec3, f32)>,
}

/// Every shield that is up.
#[derive(Default)]
pub struct Shields {
    /// Never drawn, so that a loading screen can get its shader ready.
    sample: Option<MaterialId>,
    known: BTreeMap<u64, Soaks>,
    up: Vec<Shield>,
}

impl std::fmt::Debug for Shields {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shields")
            .field("up", &self.up.len())
            .finish_non_exhaustive()
    }
}

impl Shields {
    /// Get the shader ready before it is needed.
    pub fn prepare(&mut self, tree: &mut Tree, kit: &mut Kit) {
        if self.sample.is_none() {
            self.sample = kit.checked(material(tree));
        }
    }

    pub fn forget(&mut self, tree: &mut Tree) {
        self.known.clear();
        for shield in self.up.drain(..) {
            if let Ok(renderer) = tree.renderer() {
                renderer.remove_material(shield.material);
            }
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.up.len()
    }

    /// Whether someone is behind one.
    #[must_use]
    pub fn covers(&self, index: usize) -> bool {
        let mut own = self.up.iter().filter(|shield| shield.index == index);
        own.any(|shield| shield.going.is_none())
    }

    /// What a kept effect soaks, if it is a shield.
    #[must_use]
    pub fn known(&self, scene: &Scene<'_>, index: usize, effect: u64) -> Option<Soaks> {
        let known = self.known.get(&effect).copied();
        known.or_else(|| {
            let stepper = &scene.play.stepper;
            let mask = stepper.force_shield_mask(stepper.entity_id(index)?, effect)?;
            let permanent = false;
            Some(Soaks { mask, permanent })
        })
    }

    pub fn see(&mut self, scene: &mut Scene<'_>, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::EffectApplied {
                    effect,
                    kind: cotoroid_protocol::EffectKind::ForceShield,
                    values,
                    duration,
                    ..
                } => {
                    let mask = values.get(1).copied().unwrap_or(0);
                    let permanent = *duration == cotoroid_protocol::EffectDuration::Permanent;
                    self.known.insert(*effect, Soaks { mask, permanent });
                }
                CoreEvent::EffectRemoved { effect, .. } => {
                    self.known.remove(effect);
                    for shield in self.up.iter_mut().filter(|own| own.effect == *effect) {
                        if shield.going.is_none() {
                            shield.going = Some(0.0);
                            pop(scene, shield.index);
                        }
                    }
                }
                CoreEvent::Damaged {
                    source,
                    target,
                    damage_type,
                    ..
                } => {
                    let Some(index) = scene.index(*target) else {
                        continue;
                    };
                    let from = source.and_then(|source| scene.index(source));
                    self.hit(scene, index, from, *damage_type);
                }
                _ => {}
            }
        }
    }

    fn hit(&mut self, scene: &mut Scene<'_>, index: usize, from: Option<usize>, damage: i32) {
        let own = self.up.iter_mut();
        let mut own = own.filter(|own| own.index == index && own.going.is_none());
        let Some(shield) = own.find(|own| own.soaks.takes(damage)) else {
            return;
        };
        let way = match from {
            Some(from) if from != index => {
                let way = scene.feet(from) - scene.feet(index);
                way.with_y(0.2 * way.length().max(0.5))
            }
            _ => super::bursts::any_way(scene, [0.0, 0.3]),
        };
        let way = way.normalize_or(Vec3::Z);
        if shield.hits.len() >= 4 {
            shield.hits.remove(0);
        }
        shield.hits.push((way * 0.25, 0.0));
        let at = scene.chest(index) + way * 0.3;
        sparks(scene, at, 9, 1.6, 0.03);
    }

    /// Raise one. Returns whether it is shown.
    pub fn raise(
        &mut self,
        scene: &mut Scene<'_>,
        index: usize,
        effect: u64,
        soaks: Soaks,
    ) -> bool {
        let is_up = |own: &&Shield| own.index == index && own.effect == effect;
        if self.up.iter().any(|own| is_up(&own) && own.going.is_none()) {
            return true;
        }
        if self.up.len() >= MOST || !scene.is_here(index) || !scene.is_on() {
            return false;
        }
        let made = material(scene.tree);
        let Some(material) = scene.kit.checked(made) else {
            return false;
        };
        self.up.push(Shield {
            index,
            effect,
            soaks,
            material,
            on: None,
            age: 0.0,
            going: None,
            hits: Vec::new(),
        });
        true
    }

    pub fn advance(&mut self, scene: &mut Scene<'_>) {
        let seconds = scene.seconds;
        self.up.retain_mut(|shield| {
            shield.age += seconds;
            shield.going = shield.going.map(|going| going + seconds);
            shield.hits.retain_mut(|(_, age)| {
                *age += seconds;
                *age < HIT
            });
            let is_over = shield.going.is_some_and(|going| going >= FALLS);
            follow(scene, shield, is_over);
            if is_over && let Ok(renderer) = scene.tree.renderer() {
                renderer.remove_material(shield.material);
            }
            !is_over
        });
    }
}

/// Keep it on the body that someone has now.
fn follow(scene: &mut Scene<'_>, shield: &mut Shield, is_over: bool) {
    let member = scene.member(shield.index);
    let body = member.and_then(|member| Some(member.body.as_ref()?.node));
    let body = body.filter(|_| !is_over);
    if shield.on.map(|(node, _)| node) != body {
        if let Some((node, look)) = shield.on.take()
            && let Some(rig) = scene.tree.get_mut::<Rig>(node)
        {
            rig.looks.end(look, 0.0);
        }
        if let Some(node) = body
            && let Some(rig) = scene.tree.get_mut::<Rig>(node)
        {
            shield.on = Some((node, rig.looks.add(shield.material, 0.0)));
        }
    }
    if shield.on.is_none() {
        return;
    }
    let height = scene.height(shield.index);
    let middle = scene.feet(shield.index) + Vec3::Y * height * 0.55;
    let ahead = scene.ahead(shield.index);
    let is_dense = shield.soaks.is_dense();
    let (color, line, cell) = if is_dense {
        (ALL_DAMAGE, 0.16, 0.045)
    } else {
        (TECH_SHIELD, 0.12, 0.06)
    };
    let size = height / 1.8;
    let turned = |way: Vec3| {
        let across = way.x * ahead.z - way.z * ahead.x;
        Vec3::new(across, way.y, way.x * ahead.x + way.z * ahead.z)
    };
    let mut numbers = vec![
        ("tint", color.extend(line)),
        ("place", middle.extend(height * 0.5)),
        (
            "turn",
            Vec4::new(ahead.x, ahead.z, 0.035 * size, 1.0 / (cell * size)),
        ),
        (
            "times",
            Vec4::new(
                shield.age,
                (shield.age / RISES).min(1.0),
                shield.going.map_or(0.0, |going| (going / FALLS).min(1.0)),
                0.0,
            ),
        ),
    ];
    for (n, name) in ["hit0", "hit1", "hit2", "hit3"].into_iter().enumerate() {
        let hit = shield.hits.get(n);
        let hit = hit.map_or(Vec4::NEG_W, |(way, age)| turned(*way).extend(*age));
        numbers.push((name, hit));
    }
    let Ok(renderer) = scene.tree.renderer() else {
        return;
    };
    let Some(material) = renderer.material_mut(shield.material) else {
        return;
    };
    for (name, value) in numbers {
        // All of them are in the shader.
        _ = material.set(name, Value::from(value));
    }
}

fn sparks(scene: &mut Scene<'_>, at: Vec3, count: u32, speed: f32, radius: f32) {
    let spray = Spray {
        count,
        speed: [speed * 0.5, speed],
        lift: -2.0,
        seconds: 0.5,
        size: [0.02, 0.05],
        color: TECH_SHIELD * 1.6,
        paint: Paint::Mote,
        shape: siloxide::asset::EmitterShape::Sphere { radius },
        damping: 2.0,
        ..Spray::default()
    };
    scene.throw(&spray, at);
}

fn pop(scene: &mut Scene<'_>, index: usize) {
    let at = scene.chest(index);
    sparks(scene, at, 14, 2.4, 0.25);
    scene.flash_light(at, TECH_SHIELD, 1.5, 3.0, 0.15);
}

fn material(tree: &mut Tree) -> Result<MaterialId, BoxError> {
    let shader = shader("hex.wgsl", include_str!("shaders/hex.wgsl"), &[])?;
    Ok(tree.renderer()?.create_material(Material::new(&shader)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shield_takes_what_it_is_made_for() {
        let soaks = |mask| Soaks {
            mask,
            permanent: false,
        };
        assert!(soaks(0).takes(8) && soaks(24).takes(8) && !soaks(16).takes(8));
        assert!(soaks(1).is_dense() && !soaks(24).is_dense());
    }
}
