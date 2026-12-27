// SPDX-License-Identifier: GPL-3.0-or-later
//! Marks that effects leave on walls and floors: scorches, dust, frost and ink. The pictures are made here.

use std::collections::BTreeMap;
use std::collections::VecDeque;

use glam::{Affine3A, Mat3, Vec3A};
use siloxide::asset::{ImageData, ImageFormat, ImageShape};
use siloxide::prelude::*;
use siloxide::render::Decal;
use siloxide::world::{Decal3d, SharedPicture};

use super::kit::Kit;
use super::scene::smooth;

/// No more marks than this are there at once; the oldest goes for a new one.
const MOST: usize = 20;
/// How many pixels the pictures have on a side.
const SIDE: u32 = 128;

/// What a mark looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stain {
    /// Burnt, and glowing at first.
    Scorch,
    /// Dust that was swept along local Z.
    Sweep,
    Frost,
    /// Anything round with a ragged edge.
    Blot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub stain: Stain,
    pub color: Vec3,
    pub alpha: f32,
    /// How wide, high and long its box is, in metres.
    pub size: Vec3,
    /// How long it is there and how long it takes to fade and to come, in seconds.
    pub seconds: f32,
    pub fades: f32,
    pub comes: f32,
}

impl Mark {
    /// What a shot or an explosion burns in.
    #[must_use]
    pub fn scorch(across: f32, comes: f32) -> Self {
        Self {
            stain: Stain::Scorch,
            color: Vec3::ONE,
            alpha: 1.0,
            size: Vec3::new(across, 0.6, across),
            seconds: 25.0,
            fades: 4.0,
            comes,
        }
    }

    /// How strong it is and how much it glows at an age, or `None` once it is gone.
    #[must_use]
    pub fn at(&self, age: f32) -> Option<(f32, f32)> {
        let left = self.seconds - age;
        if left <= 0.0 {
            return None;
        }
        let there = if self.comes > 0.0 {
            smooth(0.0, self.comes, age)
        } else {
            1.0
        };
        let alpha = (left / self.fades.max(1e-3)).min(1.0) * there * self.alpha;
        let glow = 3.0 * (1.0 - age).clamp(0.0, 1.0) * there;
        Some((alpha, glow))
    }
}

/// The marks that are there.
#[derive(Debug, Default)]
pub struct Marks {
    pictures: BTreeMap<(Stain, bool), SharedPicture>,
    left: VecDeque<(NodeId, Mark, f32)>,
}

impl Marks {
    /// Leave a mark on a surface that faces `normal`. It is turned by an angle.
    pub fn leave(
        &mut self,
        tree: &mut Tree,
        kit: &mut Kit,
        root: NodeId,
        mark: Mark,
        (at, normal, turn): (Vec3, Vec3, f32),
    ) -> Option<NodeId> {
        while self.left.len() >= MOST {
            if let Some((node, _, _)) = self.left.pop_front() {
                tree.free(node);
            }
        }
        let glows = mark.stain == Stain::Scorch;
        let made = self.picture(tree, mark.stain, false);
        let picture = kit.checked(made)?;
        let glow = if glows {
            let made = self.picture(tree, mark.stain, true);
            kit.checked(made)
        } else {
            None
        };
        let mut decal = Decal::new(picture.id(), Affine3A::IDENTITY, mark.size);
        decal.emission_map = glow.map(|picture| picture.id());
        (decal.upper_fade, decal.lower_fade) = (0.4, 0.4);
        decal.fade = Some((25.0, 10.0));
        let node = tree.spawn_3d(root, "mark", siloxide::asset::Transform::IDENTITY);
        tree.set_global_transform(node, lying(at, normal, turn));
        tree.insert(node, Decal3d(decal));
        show(tree, node, &mark, 0.0);
        self.left.push_back((node, mark, 0.0));
        Some(node)
    }

    /// Let a mark go that would stay for longer.
    pub fn fade(&mut self, node: NodeId) {
        for (_, mark, age) in self.left.iter_mut().filter(|(own, _, _)| *own == node) {
            mark.seconds = mark.seconds.min(*age + mark.fades);
        }
    }

    pub fn advance(&mut self, tree: &mut Tree, seconds: f32) {
        self.left.retain_mut(|(node, mark, age)| {
            *age += seconds;
            let is_there = show(tree, *node, mark, *age);
            if !is_there {
                tree.free(*node);
            }
            is_there
        });
    }

    /// The nodes are gone already.
    pub fn forget(&mut self) {
        self.left.clear();
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.left.len()
    }

    fn picture(
        &mut self,
        tree: &mut Tree,
        stain: Stain,
        glows: bool,
    ) -> Result<SharedPicture, BoxError> {
        if let Some(picture) = self.pictures.get(&(stain, glows)) {
            return Ok(picture.clone());
        }
        let mut bytes = Vec::with_capacity((SIDE * SIDE * 4) as usize);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let place = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / SIDE as f32;
                bytes.extend(pixel(stain, glows, place * 2.0 - 1.0));
            }
        }
        let format = ImageFormat::Rgba8Srgb;
        let image = ImageData::new(SIDE, SIDE, ImageShape::Flat, format, 1, bytes)?.with_mips()?;
        let picture = tree.share_picture(&image)?;
        self.pictures.insert((stain, glows), picture.clone());
        Ok(picture)
    }
}

fn show(tree: &mut Tree, node: NodeId, mark: &Mark, age: f32) -> bool {
    let Some((alpha, glow)) = mark.at(age) else {
        return false;
    };
    let Some(Decal3d(now)) = tree.get::<Decal3d>(node) else {
        return false;
    };
    let color = mark.color.extend(alpha);
    if (now.color != color || now.emission_energy != glow)
        && let Some(Decal3d(decal)) = tree.get_mut::<Decal3d>(node)
    {
        decal.color = color;
        // A mark that glows no more need not be drawn as one that does.
        decal.emission_energy = glow;
        if glow <= 0.0 {
            decal.emission_map = None;
        }
    }
    true
}

/// A mark's box on a surface: its Y axis goes out of it.
fn lying(at: Vec3, normal: Vec3, turn: f32) -> Affine3A {
    let normal = normal.normalize_or(Vec3::Y);
    let hint = if normal.y.abs() > 0.95 {
        Vec3::NEG_Z
    } else {
        Vec3::Y
    };
    let x = hint.cross(normal).normalize_or(Vec3::X);
    let turned = Mat3::from_axis_angle(normal, turn) * Mat3::from_cols(x, normal, x.cross(normal));
    Affine3A {
        matrix3: turned.into(),
        translation: Vec3A::from(at),
    }
}

/// A pixel of a picture, whose middle is 0 and whose edges are at 1.
fn pixel(stain: Stain, glows: bool, place: Vec2) -> [u8; 4] {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let r = place.length();
    let noise = noise(place * 5.0) * 0.6 + noise(place * 12.0) * 0.4;
    let rough = noise - 0.5;
    let (color, alpha) = match stain {
        Stain::Scorch if glows => {
            let heat = 1.0 - smooth(0.0, 0.5, r + rough * 0.5);
            ([heat, heat * 0.35, heat * 0.08], 1.0)
        }
        Stain::Scorch => (
            [0.02, 0.018, 0.016],
            (1.0 - smooth(0.25, 0.95, r + rough * 0.9)) * 0.92,
        ),
        Stain::Sweep => {
            let across = 1.0 - smooth(0.25, 0.9, place.x.abs());
            let along = (1.0 - smooth(0.6, 1.0, place.y)) * smooth(-1.0, -0.6, place.y);
            let streaks = self::noise(place * Vec2::new(9.0, 1.2) + 7.0);
            ([1.0; 3], across * along * (0.45 + 0.55 * streaks))
        }
        Stain::Frost => (
            [1.0; 3],
            (1.0 - smooth(0.55, 1.0, r)) * smooth(0.35, 0.7, noise),
        ),
        Stain::Blot => (
            [1.0; 3],
            (1.0 - smooth(0.35 + 0.35 * noise, 1.0, r)) * (0.5 + 0.5 * noise),
        ),
    };
    let [red, green, blue] = color.map(byte);
    // Nothing may reach the edge of the box.
    let inside = 1.0 - smooth(0.92, 1.0, place.x.abs().max(place.y.abs()));
    [red, green, blue, byte(alpha * inside)]
}

/// Soft noise from 0 to 1.
fn noise(place: Vec2) -> f32 {
    let cell = place.floor();
    let part = place - cell;
    let part = part * part * (3.0 - 2.0 * part);
    let corner = |x: f32, y: f32| {
        let value = (cell + Vec2::new(x, y)).dot(Vec2::new(127.1, 311.7)).sin() * 43758.547;
        value - value.floor()
    };
    let row = |y: f32| corner(0.0, y) + (corner(1.0, y) - corner(0.0, y)) * part.x;
    row(0.0) + (row(1.0) - row(0.0)) * part.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scorch_cools_stays_and_fades() {
        let mark = Mark::scorch(0.5, 0.0);
        assert_eq!(mark.at(0.0), Some((1.0, 3.0)));
        assert_eq!(mark.at(2.0), Some((1.0, 0.0)));
        assert_eq!(mark.at(23.0), Some((0.5, 0.0)));
        assert_eq!(mark.at(25.0), None);
        // One that an explosion burns in shows as the fire clears.
        assert_eq!(Mark::scorch(3.0, 0.5).at(0.0), Some((0.0, 0.0)));
    }

    #[test]
    fn a_mark_lies_on_its_surface() {
        for normal in [Vec3::X, Vec3::Y, Vec3::NEG_Y, Vec3::new(0.6, 0.0, 0.8)] {
            let place = lying(Vec3::ONE, normal, 0.7);
            assert!(place.transform_vector3(Vec3::Y).distance(normal) < 1e-5);
            assert!((place.matrix3.determinant() - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn a_picture_is_strongest_in_the_middle() {
        for stain in [Stain::Scorch, Stain::Blot, Stain::Sweep] {
            assert!(pixel(stain, false, Vec2::ZERO)[3] > 90, "{stain:?}");
            assert_eq!(pixel(stain, false, Vec2::new(0.99, 0.99))[3], 0);
        }
        assert_eq!(pixel(Stain::Scorch, true, Vec2::new(0.9, 0.0))[..3], [0; 3]);
    }
}
