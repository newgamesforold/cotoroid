// SPDX-License-Identifier: GPL-3.0-or-later
//! The haze of smoke that fills a room or a corridor (`_make_haze` in `fx_particles.gd`): a body of fog around the emitter, in which
//! its puffs are the billows. [`emitters`](super::emitters) says which smoke has one.

use siloxide::asset::{ImageData, ImageError, ImageFormat, ImageShape, Transform};
use siloxide::prelude::*;
use siloxide::render::{FogBody, FogMaterial, FogShader, FogShape, VolumetricFog};
use siloxide::world::{Fog3d, SharedPicture};

use super::light::linear;
use super::tiers::{Level, Tiers};

const SHADER: &str = include_str!("haze.wgsl");
/// How many there are at once, and of one model.
const MOST: usize = 24;
pub const MOST_OF_MODEL: usize = 6;
/// How far from the camera it is worked out, in metres.
const REACH: f32 = 40.0;
/// The middle of the box is so much of its height above the emitter, so that it is thick at the floor.
const LIFT: f32 = 0.35;
/// How many pixels the noise has to each side.
const NOISE: usize = 32;

/// How the haze of an emitter looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Haze {
    /// Of its box, in metres.
    pub size: Vec3,
    /// How much light is lost per metre where it is thickest.
    pub density: f32,
    /// As it is stored.
    pub color: Vec3,
    /// How fast the smoke rises, in metres a second.
    pub rise: f32,
}

/// What all haze shares. A resource of the tree.
#[derive(Debug)]
struct Kit {
    shader: FogShader,
    noise: SharedPicture,
}

/// A node with haze.
#[derive(Debug)]
struct Hazy;

/// Whether the player wants to see haze.
#[must_use]
pub fn is_wanted(tiers: &Tiers) -> bool {
    tiers.at_least(Level::Full)
}

/// Whether there is any.
#[must_use]
pub fn is_there(tree: &Tree) -> bool {
    tree.iter::<Hazy>().next().is_some()
}

/// The fog of an area with haze. There is none but that around the emitters.
#[must_use]
pub fn fog() -> VolumetricFog {
    VolumetricFog {
        density: 0.0,
        length: REACH,
        ambient: 0.0,
        ..VolumetricFog::default()
    }
}

/// Put haze around an emitter. `None` if there is enough already.
pub fn put_up(tree: &mut Tree, emitter: NodeId, haze: &Haze) -> Option<NodeId> {
    if tree.iter::<Hazy>().count() >= MOST {
        return None;
    }
    let body = body(tree, haze)
        .inspect_err(|error| log::warn!("smoke is shown without its haze: {error}"))
        .ok()?;
    let place = Transform::at(Vec3::Y * haze.size.y * LIFT);
    let node = tree.spawn_3d(emitter, "haze", place);
    tree.insert(node, Fog3d(body));
    tree.insert(node, Hazy);
    Some(node)
}

fn body(tree: &mut Tree, haze: &Haze) -> Result<FogBody, BoxError> {
    if tree.resource::<Kit>().is_none() {
        let kit = Kit {
            shader: FogShader::new("haze.wgsl", SHADER)?,
            noise: tree.share_picture(&noise()?)?,
        };
        tree.insert_resource(kit);
    }
    let kit = tree.resource::<Kit>().ok_or("it was just made")?;
    let material = FogMaterial::new(&kit.shader)
        .with("noise", kit.noise.id())?
        .with("density", haze.density)?
        .with("color", linear(haze.color))?
        .with("rise", haze.rise)?;
    Ok(FogBody::new(FogShape::Box, Vec3::ZERO, haze.size, material))
}

/// Soft lumps that go on at the other side of the box.
fn noise() -> Result<ImageData, ImageError> {
    let chance = |place: [usize; 3], cells: usize| {
        let [x, y, z] = place.map(|at| (at % cells) as u32);
        let mut value = x.wrapping_mul(374_761_393)
            ^ y.wrapping_mul(668_265_263)
            ^ z.wrapping_mul(2_147_483_647)
            ^ (cells as u32).wrapping_mul(1_103_515_245);
        value = (value ^ (value >> 13)).wrapping_mul(1_274_126_177);
        (value ^ (value >> 16)) as f32 / u32::MAX as f32
    };
    let smooth = |place: [usize; 3], cells: usize| {
        let at = place.map(|at| at as f32 * cells as f32 / NOISE as f32);
        let whole = at.map(|at| at as usize);
        let part = [0, 1, 2].map(|i| {
            let part = at[i] - whole[i] as f32;
            part * part * (3.0 - 2.0 * part)
        });
        let corners = (0..8_usize).map(|corner| {
            let step = [corner & 1, corner >> 1 & 1, corner >> 2];
            let weight = |i: usize| {
                if step[i] == 1 { part[i] } else { 1.0 - part[i] }
            };
            let there = [0, 1, 2].map(|i| whole[i] + step[i]);
            chance(there, cells) * weight(0) * weight(1) * weight(2)
        });
        corners.sum::<f32>()
    };
    let places = (0..NOISE.pow(3)).map(|i| [i % NOISE, i / NOISE % NOISE, i / NOISE / NOISE]);
    let values = places.map(|place| smooth(place, 3) * 0.67 + smooth(place, 6) * 0.33);
    let values: Vec<f32> = values.collect();
    // All of what a byte can say.
    let least = values.iter().copied().fold(f32::MAX, f32::min);
    let most = values.iter().copied().fold(f32::MIN, f32::max);
    let share = |value: f32| ((value - least) / (most - least).max(1e-6) * 255.0) as u8;
    let side = NOISE as u32;
    let shape = ImageShape::Volume { depth: side };
    let bytes = values.into_iter().map(share).collect();
    ImageData::new(side, side, shape, ImageFormat::R8, 1, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_has_lumps_and_gaps() {
        let noise = noise().expect("it is a picture");
        let bytes = noise.bytes();
        assert_eq!(bytes.len(), NOISE.pow(3));
        assert!(bytes.contains(&0) && bytes.contains(&255));
        let next = bytes.windows(2).enumerate();
        // From one end of a row to the beginning of the next is another place.
        let next = next.filter(|(at, _)| at % NOISE != NOISE - 1);
        let steepest = next.map(|(_, pair)| pair[0].abs_diff(pair[1])).max();
        assert!(steepest.is_some_and(|step| step < 90), "{steepest:?}");
    }
}
