// SPDX-License-Identifier: GPL-3.0-or-later
//! The damage that floats up over someone who was hit, and words such as "Resisted".

use glam::Vec4;
use siloxide::asset::Transform;
use siloxide::canvas::{FontId, TextStyle};
use siloxide::prelude::*;
use siloxide::world::Text3d;

use super::palette::shown;
use super::scene::{Scene, put};

/// The letters for it. A resource of the tree.
#[derive(Debug, Clone, Copy)]
pub struct Letters(pub FontId);

/// Whether the damage is shown at all. A resource of the tree; without it, it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShowNumbers(pub bool);

const LIFE: f32 = 1.0;
const RISE: f32 = 0.9;
/// Nearer to the camera than this, in metres, the letters grow no more.
const NEAR: f32 = 8.0;
/// So long after another number a new one is put above it, in ticks.
const APART: f64 = 18.0;

/// What kind of text it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Damage(Option<Vec3>),
    Critical,
    Miss,
    /// Words that stay for so many seconds.
    Words(f32),
}

impl Kind {
    /// The size of its letters.
    fn size(self) -> f32 {
        match self {
            Self::Damage(_) => 48.0,
            Self::Critical => 72.0,
            Self::Miss | Self::Words(_) => 40.0,
        }
    }

    fn color(self) -> Vec4 {
        match self {
            Self::Damage(None) => Vec4::ONE,
            Self::Damage(Some(tint)) => tint.lerp(Vec3::ONE, 0.05).extend(1.0),
            Self::Critical => shown(1.0, 0.72, 0.15).extend(1.0),
            Self::Miss | Self::Words(_) => shown(0.75, 0.82, 0.95).extend(0.9),
        }
    }

    fn seconds(self) -> f32 {
        match self {
            Self::Critical => LIFE * 1.3,
            Self::Words(seconds) => seconds,
            _ => LIFE,
        }
    }
}

/// How far a number has risen, how large and how strong it is, for the share of its life that is over.
#[must_use]
pub fn motion(kind: Kind, gone: f32) -> (f32, f32, f32) {
    let rise = if matches!(kind, Kind::Words(_)) {
        RISE * 0.4
    } else {
        RISE
    };
    let pop = if kind == Kind::Critical { 1.5 } else { 1.25 };
    let size = pop + (1.0 - pop) * (gone / 0.12).min(1.0);
    let alpha = 1.0 - ((gone - 0.6) / 0.4).clamp(0.0, 1.0);
    (rise * (1.0 - (1.0 - gone).powi(2)), size, alpha)
}

/// The numbers over each person that are still low: who, and since when.
#[derive(Debug, Default)]
pub struct Numbers {
    low: Vec<(usize, f64)>,
}

impl Numbers {
    pub fn forget(&mut self) {
        self.low.clear();
    }

    pub fn show(&mut self, scene: &mut Scene<'_>, index: usize, text: &str, kind: Kind) {
        let Some(Letters(font)) = scene.tree.resource::<Letters>().copied() else {
            return;
        };
        self.low.retain(|(_, since)| scene.now - since < APART);
        let stack = self.low.iter().filter(|(who, _)| *who == index).count();
        self.low.push((index, scene.now));
        let up = scene.heights(index).1 + 0.25 + 0.3 * stack as f32;
        let aside = scene.dice.between(-0.15, 0.15);
        let start = scene.feet(index) + Vec3::new(aside, up, 0.0);
        let style = TextStyle::new(font, kind.size(), Color::WHITE)
            .with_outline(5.0, Color::rgba(0, 0, 0, 230));
        let shown = Text3d {
            pixel_size: 0.0075,
            on_top: true,
            fog: false,
            priority: 10,
            tint: kind.color(),
            ..Text3d::new(text, style)
        };
        let place = Transform::at(start);
        let node = scene.tree.spawn_3d(scene.root, "number", place);
        scene.tree.insert(node, shown);
        scene.drive(node, move |scene, age| {
            let gone = age / kind.seconds();
            let (rise, size, alpha) = motion(kind, gone);
            let at = start + Vec3::Y * rise;
            let near = (scene.eye.distance(at) / NEAR).min(1.0);
            let place = Transform {
                scale: Vec3::splat(size * near),
                ..Transform::at(at)
            };
            put(scene.tree, node, place);
            let mut tint = kind.color();
            tint.w *= alpha;
            if let Some(text) = scene.tree.get_mut::<Text3d>(node) {
                text.tint = tint;
            }
            gone < 1.0
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_pops_rises_and_fades() {
        assert_eq!(motion(Kind::Critical, 0.0), (0.0, 1.5, 1.0));
        let (rise, size, alpha) = motion(Kind::Damage(None), 0.5);
        assert!(rise > 0.6 && size == 1.0 && alpha == 1.0);
        let (rise, _, alpha) = motion(Kind::Words(5.0), 1.0);
        assert!((rise - 0.36).abs() < 1e-5 && alpha < 1e-5);
    }
}
