// SPDX-License-Identifier: GPL-3.0-or-later
//! The light of a room on whoever stands in it. All of it is in the room's light maps, which shine on nobody, so it is read from
//! them: rays go out from someone's chest, and what the light maps say where they end shines back.
//!
//! [`mix`] is the rule and knows nothing of the engine, which sends out the rays for those whom [`RoomLight`] chooses: see
//! [`LitByRoom3d`].

use std::cell::Cell;
use std::rc::Rc;

use cotoroid_assets::dds::{Dds, level_dims};
use glam::Vec4;
use siloxide::asset::{ImageData, ImageFormat, ImageShape};
use siloxide::prelude::*;
use siloxide::render::Ambient;
use siloxide::world::{LightMap3d, LitByRoom3d, Rig, RoomLightLimits, RoomRay};

use super::light::{PEOPLE, PEOPLE_IN_ROOMS, linear, luminance};

/// How much of the light a usual wall gives back.
const WALL_COLOR: f32 = 0.75;
/// The share of the area's own ambient colour.
const AREA_SHARE: f32 = 0.25;
/// Nobody is ever in darker light than this.
const DARKEST: f32 = 0.16;
/// How high the chest of someone is above their feet.
pub const CHEST: f32 = 1.0;
/// How far to look for the floor, the ceiling and the walls, and how much each of them counts.
const FLOOR: (f32, f32) = (3.3, 0.2);
pub const CEILING: (f32, f32) = (25.0, 0.2);
const WALLS: (f32, f32) = (45.0, 0.6);
const WALL_RAYS: u32 = 8;
/// How much brighter or darker one side can be than the mean.
const RATIO: std::ops::RangeInclusive<f32> = 0.45..=2.0;
/// Somewhere darker than this share of the usual, the light that keeps people from looking flat gets weaker, but never by more
/// than to the second number. What is usual shows after a few times.
const DIM_BELOW: f32 = 0.6;
const DIMMEST: f32 = 0.35;
const TIMES: u32 = 8;
/// How much of that light still comes from its own direction. The rest comes from where the room is bright.
pub const KEPT: f32 = 0.5;
/// The least share of it that a dark side gets.
const DARK_SIDE: f32 = 0.25;

/// How many people take the light of the room.
const MOST: usize = 12;
/// How many rays go out in a frame, which is enough for two of them.
const RAYS: usize = 2 * RAYS_EACH;
const RAYS_EACH: usize = WALL_RAYS as usize + 2;
/// How long most of a change takes, in seconds.
const SOFT: f32 = 0.6;
/// The smallest side of the picture that a light map is read from. More would only take memory.
const SIDE: u32 = 64;

const SIDES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

/// A light map in a form that can be read here, made small.
#[must_use]
pub fn readable(bytes: &[u8]) -> Option<LightMap3d> {
    let dds = Dds::read(bytes).ok()?;
    let size = |level| level_dims(dds.width, dds.height, level);
    let small = (0..dds.mips()).take_while(|level| {
        let (width, height) = size(*level);
        *level == 0 || width.min(height) >= SIDE
    });
    let small = small.last()?;
    let (width, height) = size(small);
    let pixels = dds.decode_rgba8(0, small)?;
    let image = ImageData::new(
        width,
        height,
        ImageShape::Flat,
        ImageFormat::Rgba8,
        1,
        pixels,
    );
    let image = image.ok()?;
    Some(LightMap3d {
        image: image.into(),
        energy: 1.0,
        numbers: true,
        on_first: false,
    })
}

/// What a ray says about the light: its direction, how much it counts, and the light where it ended, if there is any.
type Seen = (Vec3, f32, Option<Vec3>);

/// How much a ray counts that went some way.
fn share(way: Vec3) -> f32 {
    match way.y {
        up if up > 0.5 => CEILING.1,
        up if up < -0.5 => FLOOR.1,
        _ => WALLS.1 / WALL_RAYS as f32,
    }
}

/// What the engine's rays found.
fn seen(rays: &[RoomRay]) -> Vec<Seen> {
    let seen = rays.iter().map(|ray| {
        // It goes as far down as up, but a floor far below is not where one stands.
        let is_near = ray.way.y > -0.5 || ray.distance.is_some_and(|far| far <= FLOOR.0);
        (ray.way, share(ray.way), ray.light.filter(|_| is_near))
    });
    seen.collect()
}

/// From amounts of light to the numbers of a picture, which go on beyond 1.
#[must_use]
pub fn stored(light: Vec3) -> Vec3 {
    let curve = |value: f32| {
        if value <= 0.003_130_8 {
            value * 12.92
        } else {
            value.powf(1.0 / 2.4) * 1.055 - 0.055
        }
    };
    Vec3::new(curve(light.x), curve(light.y), curve(light.z))
}

/// What is around someone, beside the room itself. Colours are as they are stored, but for `fill`, which is linear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Around {
    /// The area's ambient light.
    pub area: Vec3,
    /// What lamps add that only lift the ambient light.
    pub lamps: Vec3,
    /// The light that keeps people from looking flat, and where it comes from.
    pub fill: Vec3,
    pub fill_from: Vec3,
    /// How bright the light maps are shown.
    pub gain: f32,
}

/// The light that is usual in an area.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usual {
    sum: f32,
    times: u32,
}

/// The light on someone.
#[must_use]
pub fn mix(seen: &[Seen], around: &Around, usual: &mut Usual) -> Ambient {
    let area = linear(around.area);
    if seen.iter().all(|(_, _, light)| light.is_none()) {
        return Ambient::even(linear(around.area + around.lamps));
    }
    let gain = around.gain * WALL_COLOR;
    let mean = |count: &dyn Fn(Vec3) -> f32| {
        let mut sum = Vec4::ZERO;
        for (way, share, light) in seen {
            let light = light.map_or(area, |light| light * gain);
            sum += light.extend(1.0) * *share * count(*way);
        }
        if sum.w > 0.0 {
            sum.truncate() / sum.w
        } else {
            area
        }
    };
    let whole = mean(&|_| 1.0);
    let mixed = whole.lerp(area, AREA_SHARE);
    let floor = around.area.max(Vec3::splat(DARKEST));
    let base = stored(mixed).max(floor) + around.lamps;
    let base = linear(base);
    let sides = SIDES.map(|side| mean(&|way| way.dot(side).max(0.0)).lerp(area, AREA_SHARE));

    let bright = luminance(whole + around.lamps);
    usual.sum += bright;
    usual.times += 1;
    let usual_light = usual.sum / usual.times as f32;
    let share = if usual.times < TIMES || usual_light <= 0.0 {
        1.0
    } else {
        (bright / (DIM_BELOW * usual_light)).clamp(DIMMEST, 1.0)
    };
    let brightest = sides
        .iter()
        .map(|side| luminance(*side))
        .fold(0.0, f32::max);
    let mut out = [Vec3::ZERO; 6];
    for ((out, light), side) in out.iter_mut().zip(sides).zip(SIDES) {
        let ratio = light / mixed.max(Vec3::splat(1e-3));
        *out = base * ratio.clamp(Vec3::splat(*RATIO.start()), Vec3::splat(*RATIO.end()));
        let own = if brightest > 0.0 {
            luminance(light) / brightest
        } else {
            1.0
        };
        *out += around.fill * (1.0 - KEPT) * share * (DARK_SIDE + (1.0 - DARK_SIDE) * own);
        // The light with the direction is the same for all. What someone in the dark should not have of it is taken here.
        let too_much = around.fill * KEPT * (1.0 - share) * side.dot(around.fill_from).max(0.0);
        *out = (*out - too_much).max(Vec3::ZERO);
    }
    Ambient { sides: out }
}

/// Someone who takes the light of the room.
#[derive(Debug, Clone, Copy)]
pub struct Person {
    /// The node with the [`Rig`].
    pub body: NodeId,
    pub at: Vec3,
}

/// Who has the light of the room.
#[derive(Debug, Default)]
pub struct RoomLight {
    lit: Vec<NodeId>,
    usual: Rc<Cell<Usual>>,
}

impl RoomLight {
    /// Give those nearest to the camera the light where they are, from the walls that share a bit with `mask`. `around` says what
    /// else there is at a place.
    pub fn update(
        &mut self,
        tree: &mut Tree,
        mask: u32,
        camera: Vec3,
        mut people: Vec<Person>,
        around: impl Fn(&Tree, Vec3) -> Around,
    ) {
        let away = |person: &Person| person.at.distance_squared(camera);
        people.sort_by(|a, b| away(a).total_cmp(&away(b)));
        people.truncate(MOST);
        self.lit.retain(|body| {
            let stays = people.iter().any(|person| person.body == *body);
            if !stays {
                put_out(tree, *body);
            }
            stays
        });
        let mut new = 0;
        for person in people {
            let around = around(tree, person.at + Vec3::Y * CHEST);
            tree.insert(person.body, around);
            if self.lit.contains(&person.body) {
                continue;
            }
            let Some(rig) = tree.get_mut::<Rig>(person.body) else {
                continue;
            };
            rig.surroundings.seconds = SOFT;
            rig.whole.layers = Some(PEOPLE_IN_ROOMS);
            tree.insert(person.body, self.rays(mask));
            self.lit.push(person.body);
            new += 1;
        }
        // Someone new must not stand in the wrong light even once.
        let rays = RAYS + new * RAYS_EACH;
        tree.insert_resource(RoomLightLimits { rays });
    }

    /// Where the rays of someone go, and what becomes of what they find.
    fn rays(&self, mask: u32) -> LitByRoom3d {
        let usual = Rc::clone(&self.usual);
        let rays = LitByRoom3d {
            distance: WALLS.0,
            height: Some(CEILING.0),
            side_rays: WALL_RAYS,
            up_rays: 1,
            down_rays: 1,
            ..LitByRoom3d::new(mask)
        };
        rays.with_mix(move |tree, found| {
            let around = tree.get::<Around>(found.node)?;
            let mut all = usual.get();
            let light = mix(&seen(&found.rays), around, &mut all);
            usual.set(all);
            Some(light)
        })
    }

    /// Give everyone the area's one ambient light again.
    pub fn put_out(&mut self, tree: &mut Tree) {
        for body in self.lit.drain(..) {
            put_out(tree, body);
        }
    }
}

/// Give someone the area's one ambient light again.
fn put_out(tree: &mut Tree, body: NodeId) {
    tree.remove::<LitByRoom3d>(body);
    tree.remove::<Around>(body);
    if let Some(rig) = tree.get_mut::<Rig>(body) {
        rig.surroundings.light = None;
        rig.whole.layers = Some(PEOPLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AROUND: Around = Around {
        area: Vec3::splat(0.3),
        lamps: Vec3::ZERO,
        fill: Vec3::ZERO,
        fill_from: Vec3::Y,
        gain: 1.0,
    };

    /// What the rays say if the light is so in each direction, on walls that are near.
    fn seen(light: impl Fn(Vec3) -> Option<f32>) -> Vec<Seen> {
        let level = (0..WALL_RAYS).map(|index| {
            let (z, x) = (std::f32::consts::TAU * index as f32 / WALL_RAYS as f32).sin_cos();
            Vec3::new(x, 0.0, z)
        });
        let ways = level.chain([Vec3::Y, Vec3::NEG_Y]);
        let rays = ways.map(|way| ray(way, 1.0, light(way)));
        super::seen(&rays.collect::<Vec<_>>())
    }

    fn ray(way: Vec3, far: f32, light: Option<f32>) -> RoomRay {
        RoomRay {
            way,
            distance: Some(far),
            hit: None,
            light: light.map(Vec3::splat),
            node: None,
        }
    }

    #[test]
    fn a_floor_far_below_gives_no_light() {
        let light = |way, far| super::seen(&[ray(way, far, Some(1.0))])[0].2;
        assert!(light(Vec3::NEG_Y, 3.0).is_some());
        assert!(light(Vec3::NEG_Y, 4.0).is_none());
        assert!(light(Vec3::Y, 20.0).is_some());
        assert!(light(Vec3::X, 40.0).is_some());
        let whole: f32 = seen(|_| None).iter().map(|own| own.1).sum();
        assert!((whole - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_side_towards_a_bright_wall_is_brighter() {
        let seen = seen(|way| Some(if way.x > 0.5 { 1.0 } else { 0.1 }));
        let light = mix(&seen, &AROUND, &mut Usual::default());
        assert!(light.sides[0].x > light.sides[1].x * 2.0, "{light:?}");
        // The floor and the ceiling count little, and nobody is in the dark.
        assert!(light.sides.iter().all(|side| side.min_element() > 0.02));
    }

    #[test]
    fn outside_everyone_has_the_light_of_the_area() {
        let light = mix(&seen(|_| None), &AROUND, &mut Usual::default());
        assert_eq!(light, Ambient::even(linear(AROUND.area)));
    }

    #[test]
    fn whoever_is_in_a_dark_corner_loses_the_light_from_outside_the_room() {
        let around = Around {
            fill: Vec3::splat(0.5),
            ..AROUND
        };
        let mut usual = Usual::default();
        let bright = seen(|_| Some(0.8));
        let dark = seen(|_| Some(0.02));
        let lit = (0..20).map(|_| mix(&bright, &around, &mut usual)).last();
        let unlit = mix(&dark, &around, &mut usual);
        let without = mix(&dark, &AROUND, &mut Usual::default());
        // Even from above, where that light comes from, there is less of it than half.
        let lost = lit.expect("it was mixed").sides[2].x - unlit.sides[2].x;
        assert!(lost > 0.1);
        assert!(unlit.sides[2].x <= without.sides[2].x + 0.25 * 0.5);
    }
}
