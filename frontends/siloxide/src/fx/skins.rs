// SPDX-License-Identifier: GPL-3.0-or-later
//! What is laid over a whole body for a while: the hold of the Force, a shield, or a condition.

use glam::Vec4;
use siloxide::prelude::*;
use siloxide::render::{Material, MaterialId, Value};
use siloxide::world::{LookId, Rig};

use super::kit::{Kit, shader};
use super::palette::{DARK_INK, FORCE_CORE, FORCE_RIM, Side};
use super::scene::{Scene, smooth};

/// No more than so many at once. What comes too late is not shown.
const MOST: usize = 48;
/// How long it takes to hide below something that covers the whole body, in seconds.
const HIDES: f32 = 0.15;

/// The part of the body that it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zone {
    #[default]
    Whole,
    Head,
    HeadAndShoulders,
    HeadAndChest,
    Neck,
    Chest,
    ChestAndBelow,
    Legs,
}

impl Zone {
    /// From where to where above the feet it goes, and how soft its ends are, for someone who is `height` tall and has the
    /// neck's joint at `head`.
    #[must_use]
    pub fn band(self, height: f32, head: f32) -> [f32; 3] {
        let s = height / 1.8;
        let chest = head - 0.25 * height;
        let (low, high) = (-1000.0, 1000.0);
        match self {
            Self::Whole => [low, high, 0.15 * s],
            Self::Head => [head - 0.13 * s, high, 0.16 * s],
            Self::HeadAndShoulders => [head - 0.42 * s, high, 0.22 * s],
            Self::HeadAndChest => [chest - 0.25 * s, high, 0.25 * s],
            Self::Neck => [head - 0.09 * s, head + 0.05 * s, 0.06 * s],
            Self::Chest => [chest - 0.16 * s, chest + 0.16 * s, 0.12 * s],
            Self::ChestAndBelow => [low, chest + 0.2 * s, 0.3 * s],
            Self::Legs => [low, height * 0.5, 0.2 * s],
        }
    }
}

/// See `body.wgsl` for what they look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Motif {
    #[default]
    None,
    Veins,
    Facets,
    Rings,
    Waves,
    Band,
    Static,
    Streaks,
}

/// How something on a body looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skin {
    pub tint: Vec3,
    pub high: Vec3,
    /// Of the very edge, and how far it turns to that.
    pub edge: Vec4,
    pub heart: Vec4,
    /// Of the glints, and how many there are.
    pub accent: Vec4,
    pub ink: Vec4,
    /// Whether the ink runs in threads, as in veins, and not in blots.
    pub threads: bool,
    pub stands_off: f32,
    pub rim: f32,
    pub sharp: f32,
    pub fill: f32,
    /// How bright it is, how much that swells, and how often in a second.
    pub level: f32,
    pub breath: f32,
    pub beats: f32,
    pub torn: f32,
    pub flow: f32,
    pub motif: Motif,
    pub strength: f32,
    pub creep: f32,
    pub jumps: f32,
    pub cells: f32,
    pub zone: Zone,
    /// It comes and goes from the feet up, not from the head down.
    pub rises: bool,
    /// It covers everything, so that others are not seen below it.
    pub covers: bool,
}

/// The hold of the Force.
impl Default for Skin {
    fn default() -> Self {
        Self {
            tint: FORCE_CORE,
            high: FORCE_CORE,
            edge: FORCE_RIM.extend(0.8),
            heart: Vec4::ZERO,
            accent: FORCE_RIM.extend(0.6),
            ink: DARK_INK.extend(0.0),
            threads: false,
            stands_off: 0.015,
            rim: 1.0,
            sharp: 2.2,
            fill: 0.0,
            level: 1.0,
            breath: 0.0,
            beats: 0.0,
            torn: 0.8,
            flow: 0.2,
            motif: Motif::None,
            strength: 0.0,
            creep: 0.0,
            jumps: 8.0,
            cells: 7.0,
            zone: Zone::Whole,
            rises: true,
            covers: false,
        }
    }
}

impl Skin {
    /// The hold of the Force with what the side adds to it.
    #[must_use]
    pub fn of(side: Side) -> Self {
        Self {
            accent: side.accent().extend(0.6),
            ink: DARK_INK.extend(if side == Side::Dark { 0.35 } else { 0.0 }),
            ..Self::default()
        }
    }
}

/// One that someone wears. It is never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkinId(u64);

#[derive(Debug)]
struct Worn {
    id: SkinId,
    index: usize,
    skin: Skin,
    material: MaterialId,
    /// The body that it is on, and its name there.
    on: Option<(NodeId, LookId)>,
    age: f32,
    /// How much is there, and how that changes in a second.
    there: f32,
    speed: f32,
    seconds: Option<f32>,
    leaves: f32,
    flare: f32,
    seen: f32,
}

/// Everything that anyone wears.
#[derive(Debug, Default)]
pub struct Skins {
    /// Never drawn, so that a loading screen can get its shader ready.
    sample: Option<MaterialId>,
    worn: Vec<Worn>,
    last: u64,
}

impl Skins {
    /// Get the shader ready before it is needed.
    pub fn prepare(&mut self, tree: &mut Tree, kit: &mut Kit) {
        if self.sample.is_none() {
            self.sample = kit.checked(material(tree));
        }
    }

    /// The bodies are gone already.
    pub fn forget(&mut self, tree: &mut Tree) {
        for worn in self.worn.drain(..) {
            if let Ok(renderer) = tree.renderer() {
                renderer.remove_material(worn.material);
            }
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.worn.len()
    }

    pub fn wears(&self, id: SkinId) -> bool {
        self.worn.iter().any(|worn| worn.id == id)
    }
}

impl Scene<'_> {
    /// Lay something over someone. It takes `comes` seconds to come, stays for `seconds` or until it is taken off, and takes
    /// `leaves` seconds to go.
    pub fn wear(
        &mut self,
        index: usize,
        skin: Skin,
        [comes, leaves]: [f32; 2],
        seconds: Option<f32>,
    ) -> Option<SkinId> {
        if self.skins.worn.len() >= MOST {
            return None;
        }
        let made = material(self.tree);
        let material = self.kit.checked(made)?;
        self.skins.last += 1;
        let id = SkinId(self.skins.last);
        self.skins.worn.push(Worn {
            id,
            index,
            skin,
            material,
            on: None,
            age: 0.0,
            there: 0.0,
            speed: 1.0 / comes.max(0.01),
            seconds,
            leaves,
            flare: 0.0,
            seen: 1.0,
        });
        Some(id)
    }

    /// Let it go over so many seconds.
    pub fn take_off(&mut self, id: SkinId, seconds: f32) {
        if let Some(worn) = self.worn(id) {
            worn.speed = -1.0 / seconds.max(0.01);
        }
    }

    /// Let it light up for a moment.
    pub fn flare(&mut self, id: SkinId) {
        if let Some(worn) = self.worn(id) {
            worn.flare = 1.0;
        }
    }

    pub fn change_skin(&mut self, id: SkinId, change: impl FnOnce(&mut Skin)) {
        if let Some(worn) = self.worn(id) {
            change(&mut worn.skin);
        }
    }

    fn worn(&mut self, id: SkinId) -> Option<&mut Worn> {
        self.skins.worn.iter_mut().find(|worn| worn.id == id)
    }

    /// Where someone's head meets the neck, above the feet, and how tall the whole is.
    pub fn stature(&mut self, index: usize) -> (f32, f32) {
        let height = self.height(index);
        let feet = self.feet(index).y;
        let head = self.hook(index, &["headhook"]);
        // One who lies on the ground does not have the head at the feet's height for this.
        let head = head.map_or(height * 0.85, |head| {
            (head.y - feet).clamp(height * 0.5, height)
        });
        (height, head)
    }

    /// Whether something covers someone whole.
    #[must_use]
    pub fn is_covered(&self, index: usize) -> bool {
        self.skins
            .worn
            .iter()
            .any(|worn| worn.index == index && worn.skin.covers && worn.speed > 0.0)
    }

    pub fn move_skins(&mut self) {
        let mut all = std::mem::take(&mut self.skins.worn);
        let covered: Vec<usize> = all
            .iter()
            .filter(|worn| worn.skin.covers && worn.speed > 0.0)
            .map(|worn| worn.index)
            .collect();
        let seconds = self.seconds;
        all.retain_mut(|worn| {
            worn.age += seconds;
            if worn.seconds.is_some_and(|seconds| worn.age >= seconds) && worn.speed > 0.0 {
                worn.speed = -1.0 / worn.leaves.max(0.01);
            }
            worn.there = (worn.there + worn.speed * seconds).clamp(0.0, 1.0);
            worn.flare = (worn.flare - seconds * 3.0).max(0.0);
            let is_hidden = !worn.skin.covers && covered.contains(&worn.index);
            let goal = if is_hidden { 0.0 } else { 1.0 };
            let step = seconds / HIDES;
            worn.seen += (goal - worn.seen).clamp(-step, step);
            let is_over = worn.there <= 0.0 && worn.speed < 0.0;
            self.follow(worn, is_over);
            if is_over && let Ok(renderer) = self.tree.renderer() {
                renderer.remove_material(worn.material);
            }
            !is_over
        });
        self.skins.worn = all;
    }

    /// Keep it on the body that someone has now, and tell its shader how things are.
    fn follow(&mut self, worn: &mut Worn, is_over: bool) {
        let body = self
            .member(worn.index)
            .and_then(|member| Some(member.body.as_ref()?.node))
            .filter(|_| !is_over);
        if worn.on.map(|(node, _)| node) != body {
            if let Some((node, look)) = worn.on.take()
                && let Some(rig) = self.tree.get_mut::<Rig>(node)
            {
                rig.looks.end(look, 0.0);
            }
            if let Some(node) = body
                && let Some(rig) = self.tree.get_mut::<Rig>(node)
            {
                worn.on = Some((node, rig.looks.add(worn.material, 0.0)));
            }
        }
        if worn.on.is_none() {
            return;
        }
        let (height, head) = self.stature(worn.index);
        let feet = self.feet(worn.index).y;
        let numbers = numbers(worn, [feet, height, head]);
        let Ok(renderer) = self.tree.renderer() else {
            return;
        };
        let Some(material) = renderer.material_mut(worn.material) else {
            return;
        };
        for (name, value) in numbers {
            // All of them are in the shader.
            _ = material.set(name, Value::from(value));
        }
    }
}

/// The parameters of `body.wgsl`.
fn numbers(worn: &Worn, [feet, height, head]: [f32; 3]) -> [(&'static str, Vec4); 13] {
    let skin = &worn.skin;
    let four = Vec4::new;
    let beat = (worn.age * skin.beats * std::f32::consts::TAU).sin();
    let level = skin.level * (1.0 + skin.breath * beat) * worn.seen;
    let level = level + (0.7 - level).max(0.3) * worn.flare * worn.seen;
    let [low, high, soft] = skin.zone.band(height, head);
    // The band sits at the chest. Ink in threads runs from a little higher down.
    let from = match skin.motif {
        Motif::Band => head - 0.25 * height,
        _ if skin.zone == Zone::ChestAndBelow => head - 0.25 * height,
        _ => 1000.0,
    };
    let band = 0.1 - 0.05 * worn.flare;
    [
        ("tint", skin.tint.extend(1.0)),
        ("high", skin.high.extend(1.0)),
        ("edge", skin.edge),
        ("heart", skin.heart),
        ("accent", skin.accent),
        ("ink", skin.ink * four(1.0, 1.0, 1.0, worn.seen)),
        (
            "form",
            four(skin.stands_off, skin.rim, skin.sharp, skin.fill),
        ),
        ("level", four(level, skin.torn, skin.flow, skin.strength)),
        (
            "motif",
            four(skin.motif as u8 as f32, skin.creep, skin.jumps, skin.cells),
        ),
        (
            "belt",
            four(band, 0.5, 3.0, f32::from(u8::from(skin.threads))),
        ),
        ("mask", four(low, high, soft, from)),
        (
            "body",
            four(
                feet,
                height,
                smooth(0.0, 1.0, worn.there),
                f32::from(u8::from(skin.rises)),
            ),
        ),
        ("clock", four(worn.age, worn.flare, 0.0, 0.0)),
    ]
}

fn material(tree: &mut Tree) -> Result<MaterialId, BoxError> {
    let shader = shader("body.wgsl", include_str!("shaders/body.wgsl"), &[])?;
    Ok(tree.renderer()?.create_material(Material::new(&shader)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_of_the_body_is_where_it_should_be() {
        let band = |zone: Zone| zone.band(1.8, 1.55);
        let [low, _, _] = band(Zone::Head);
        assert!(low > 1.3 && low < 1.55);
        let [low, high, _] = band(Zone::Chest);
        assert!(low > 0.8 && high < 1.4);
        assert_eq!(band(Zone::Legs)[1], 0.9);
        // It grows with the body.
        assert_eq!(Zone::Legs.band(3.6, 3.1)[1], 1.8);
    }
}
