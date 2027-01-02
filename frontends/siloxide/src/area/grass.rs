// SPDX-License-Identifier: GPL-3.0-or-later
//! Grass on the floors that the area says it grows on. It sways in the area's wind, and leans away from whoever walks through it.

use std::collections::BTreeMap;
use std::path::Path;

use cotoroid_frontend::session::texture_file;
use cotoroid_protocol::{AreaGrassView, FaceClass, ModuleView};
use glam::{Vec3A, Vec4};
use siloxide::asset::{MeshData, Ray, Scatter, Transform, Tuft, scatter};
use siloxide::prelude::*;
use siloxide::render::{
    CopiesId, Copy, Instance, Material, MaterialId, MeshId, PackedMesh, ShadowCasting,
    SurfaceShader,
};
use siloxide::world::{LightMap3d, SharedPicture};

use super::light::{BAKED, stored};
use super::models::{AskedPicture, Models};
use super::tiers::Tiers;
use crate::play::from_core;

const SHADER: &str = include_str!("grass.wgsl");

/// The original never shows as much grass as its files ask for.
const DENSITY: f32 = 0.25;
/// None grows where the floor is steeper than this, in degrees.
const STEEPEST: f32 = 72.5;
/// The side of the squares that come and go together, in metres.
const SQUARE: f32 = 16.0;
/// How far the wind bends it: without any wind, for each step of it, and at most.
const SWAY: (f32, f32, f32) = (0.05, 0.05, 0.45);
/// How far around someone it leans away, in metres.
const WALKER: f32 = 1.1;
pub const WALKERS: usize = 4;
/// The light of the floor where a light map says nothing.
const UNKNOWN: Vec3 = Vec3::splat(0.2);
/// How far below the middle of a tuft its floor is looked for, in metres.
const DEEP: f32 = 1.5;
/// How many squares take the light of their floor in one frame.
const LIT_AT_ONCE: usize = 1;

/// How much grass there is, by the level of effects from off to ultra.
#[derive(Debug, Clone, Copy)]
struct Growth {
    /// Where it begins to get shorter, and where there is none.
    fades: (f32, f32),
    share: f32,
    most: usize,
    /// How many pictures cross in a tuft, and of how many pieces each is, so that it can bend.
    planes: usize,
    pieces: usize,
}

const GROWTH: [Growth; 5] = [
    growth((30.0, 45.0), 1.0, 60_000, (2, 1)),
    growth((26.0, 38.0), 0.5, 30_000, (2, 2)),
    growth((36.0, 54.0), 1.0, 80_000, (2, 2)),
    growth((45.0, 70.0), 1.4, 110_000, (3, 3)),
    growth((55.0, 85.0), 1.8, 150_000, (3, 3)),
];

const fn growth(
    fades: (f32, f32),
    share: f32,
    most: usize,
    (planes, pieces): (usize, usize),
) -> Growth {
    Growth {
        fades,
        share,
        most,
        planes,
        pieces,
    }
}

/// The floors that grass grows on.
fn ground(module: &ModuleView, grass: &AreaGrassView) -> MeshData {
    let mesh = &module.walkmesh;
    let mut positions = Vec::new();
    let faces = mesh.faces.iter().filter(|face| {
        grass.materials.contains(&face.material) && !matches!(face.class, FaceClass::Degenerate)
    });
    for face in faces {
        let corner = |index: u32| mesh.vertices.get(index as usize).copied().map(from_core);
        if let [Some(a), Some(b), Some(c)] = face.vertices.map(corner) {
            // Its upper side is meant, whichever way round it was made.
            let is_up = (b - a).cross(c - a).y >= 0.0;
            let corners = if is_up { [a, b, c] } else { [a, c, b] };
            positions.extend(corners.map(|corner| corner.to_array()));
        }
    }
    let indices = (0..positions.len() as u32).collect();
    MeshData {
        positions,
        indices,
        ..MeshData::default()
    }
}

fn area(ground: &MeshData) -> f32 {
    let sides = ground.triangles().map(|corners| {
        let [a, b, c] = corners.map(|corner| Vec3::from(ground.positions[corner as usize]));
        (b - a).cross(c - a).length() / 2.0
    });
    sides.sum()
}

/// The same area always has the same grass.
fn seed(name: &str) -> u32 {
    name.bytes().fold(2_166_136_261, |seed, byte| {
        (seed ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

/// Which quarter of the picture a tuft shows, for a number from 0 to 1. The area says how often it shows each.
fn quarter(often: &[i32; 4], number: f32) -> usize {
    let often = often.map(|share| share.max(0) as f32);
    let sum: f32 = often.iter().sum();
    if sum <= 0.0 {
        return ((number * 4.0) as usize).min(3);
    }
    let mut left = number * sum;
    for (index, share) in often.iter().take(3).enumerate() {
        if left < *share {
            return index;
        }
        left -= share;
    }
    3
}

/// Some number from 0 to 1 for a tuft, always the same.
fn number(tuft: &Tuft, salt: f32) -> f32 {
    (((tuft.rank * 9973.0 + salt) * 78.233).sin() * 43_758.547).rem_euclid(1.0)
}

/// Upright pictures that cross each other, one metre high and wide, with their foot at the origin.
fn tuft(planes: usize, pieces: usize) -> MeshData {
    let mut mesh = MeshData::default();
    for plane in 0..planes {
        let (z, x) = (std::f32::consts::PI * plane as f32 / planes as f32).sin_cos();
        let first = mesh.positions.len() as u32;
        for row in 0..=pieces {
            let height = row as f32 / pieces as f32;
            for side in [0.0, 1.0] {
                let across = side - 0.5;
                mesh.positions.push([x * across, height, z * across]);
                mesh.normals.push([0.0, 1.0, 0.0]);
                mesh.uvs.push([side, 1.0 - height]);
            }
        }
        for row in 0..pieces as u32 {
            let at = first + row * 2;
            mesh.indices
                .extend([at, at + 1, at + 3, at, at + 3, at + 2]);
        }
    }
    mesh
}

/// Grass that has been sown, by its squares.
type Squares = BTreeMap<[i32; 2], Vec<Copy>>;

fn sow(name: &str, grass: &AreaGrassView, ground: &MeshData, growth: &Growth) -> Squares {
    let metres = |milli: i32| milli as f32 / 1000.0;
    let wanted = metres(grass.density_milli).max(0.0) * DENSITY * growth.share;
    let how = Scatter {
        density: wanted.min(growth.most as f32 / area(ground).max(1e-3)),
        seed: seed(name),
        steepest: STEEPEST,
        lean: 0.0,
        ..Scatter::default()
    };
    let mut squares = Squares::new();
    for tuft in scatter(ground, &how, |_, _| 1.0) {
        let mut copy = Copy::new(tuft.place);
        copy.transform.matrix3 *= metres(grass.quad_size_mm);
        let shows = quarter(&grass.probability_milli, number(&tuft, 1.0));
        copy.custom = Vec4::new(shows as f32, number(&tuft, 2.0), 0.0, 0.0);
        let at = tuft.place.translation;
        let square = [at.x, at.z].map(|at| (at / SQUARE).floor() as i32);
        squares.entry(square).or_default().push(copy);
    }
    squares
}

#[derive(Debug)]
struct Field {
    node: NodeId,
    copies: Vec<CopiesId>,
    mesh: MeshId,
    material: MaterialId,
    /// Where there is no more of it, in metres from the camera.
    far: f32,
    _picture: SharedPicture,
    /// Squares that do not have the light of their floor yet. They are not seen before.
    dark: Squares,
    /// The area gives its grass a colour, so that the light of the floor does not matter.
    has_own: bool,
    /// The light of each square metre of floor, once it is known.
    floor: BTreeMap<[i32; 3], Option<Vec3>>,
}

/// The grass of the present area.
#[derive(Debug, Default)]
pub struct Grass {
    field: Option<Field>,
    /// For what it was made, or that it could not be made.
    made_for: Option<Tiers>,
}

impl Grass {
    /// Let go of all of it.
    pub fn clear(&mut self, tree: &mut Tree) {
        self.made_for = None;
        let Some(field) = self.field.take() else {
            return;
        };
        tree.free(field.node);
        if let Ok(renderer) = tree.renderer() {
            for copies in field.copies {
                renderer.remove_copies(copies);
            }
            renderer.remove_material(field.material);
            renderer.remove_mesh(field.mesh);
        }
    }

    /// Let it grow, once the picture is there. Returns whether that is still to come.
    pub fn grow(
        &mut self,
        tree: &mut Tree,
        models: &mut Models,
        (stage, module, cache): (NodeId, &ModuleView, &Path),
        tiers: &Tiers,
    ) -> bool {
        let Some(grass) = &module.lighting.grass else {
            return false;
        };
        if self.made_for == Some(*tiers) {
            return false;
        }
        let Some(file) = texture_file(cache, &grass.tex_name) else {
            log::warn!("there is no picture {} for the grass", grass.tex_name);
            self.made_for = Some(*tiers);
            return false;
        };
        let picture = match models.ask_picture(tree, &file) {
            AskedPicture::Wait => return true,
            AskedPicture::Here(picture) => Some(picture),
            AskedPicture::Never => None,
        };
        self.clear(tree);
        self.made_for = Some(*tiers);
        let Some(picture) = picture else { return false };
        let made = Field::sown(tree, stage, module, grass, picture, tiers);
        match made {
            Ok(field) => self.field = Some(field),
            Err(error) => log::error!("no grass grows: {error}"),
        }
        false
    }

    /// `walkers` are the nearest who walk about.
    pub fn update(&mut self, tree: &mut Tree, stage: NodeId, walls: u32, walkers: &[Vec3]) {
        let Some(field) = &mut self.field else { return };
        for _ in 0..LIT_AT_ONCE {
            let Some((_, copies)) = field.dark.pop_first() else {
                break;
            };
            if let Err(error) = field.show(tree, (stage, walls), copies) {
                log::error!("could not show some grass: {error}");
            }
        }
        let mut near = [Vec4::ZERO; WALKERS];
        for (own, at) in near.iter_mut().zip(walkers) {
            *own = at.extend(WALKER);
        }
        let Ok(renderer) = tree.renderer() else {
            return;
        };
        if let Some(material) = renderer.material_mut(field.material)
            && let Err(error) = material.set("walkers", near.to_vec())
        {
            log::error!("{error}");
        }
    }
}

impl Field {
    fn sown(
        tree: &mut Tree,
        stage: NodeId,
        module: &ModuleView,
        grass: &AreaGrassView,
        picture: SharedPicture,
        tiers: &Tiers,
    ) -> Result<Self, BoxError> {
        let growth = GROWTH[tiers.level as usize];
        let wind = module.lighting.wind_power.max(0) as f32;
        let sways = tiers.at_least(super::tiers::Level::Low);
        let sway = if sways {
            (SWAY.0 + SWAY.1 * wind).min(SWAY.2)
        } else {
            0.0
        };
        let own = stored(Some(grass.emissive)).unwrap_or(Vec3::ZERO);
        let dark = sow(&module.area, grass, &ground(module, grass), &growth);
        let shader = SurfaceShader::with_options("grass.wgsl", SHADER, &[], &[])?;
        let material = Material::new(&shader)
            .with("picture", picture.id())?
            .with("sway", sway)?
            .with("own", own)?
            .with("fades", Vec2::from(growth.fades))?;
        let renderer = tree.renderer()?;
        let mesh = tuft(growth.planes, growth.pieces);
        let mesh = renderer.create_mesh(PackedMesh::new(&mesh)?)?;
        let material = renderer.create_material(material);
        Ok(Self {
            node: tree.spawn_3d(stage, "grass", Transform::default()),
            copies: Vec::new(),
            mesh,
            material,
            far: growth.fades.1,
            _picture: picture,
            dark,
            has_own: own != Vec3::ZERO,
            floor: BTreeMap::new(),
        })
    }

    /// Give a square the light of the floor it stands on, and show it.
    fn show(
        &mut self,
        tree: &mut Tree,
        (stage, walls): (NodeId, u32),
        mut copies: Vec<Copy>,
    ) -> Result<(), BoxError> {
        let mut sum = Vec4::ZERO;
        for copy in copies.iter_mut().filter(|_| !self.has_own) {
            let at = Vec3::from(copy.transform.translation);
            let cell = at.to_array().map(|at| at.floor() as i32);
            let light = self
                .floor
                .entry(cell)
                .or_insert_with(|| light_below(tree, stage, walls, at + Vec3::Y * 0.5));
            copy.color = light.map_or(Vec4::ZERO, |light| light.extend(1.0));
            sum += copy.color;
        }
        let mean = if sum.w > 0.0 {
            sum / sum.w
        } else {
            UNKNOWN.extend(1.0)
        };
        for copy in copies.iter_mut().filter(|copy| copy.color.w == 0.0) {
            copy.color = mean;
        }
        // The square is measured from its own middle, as is how far away it is seen.
        let whole: Vec3 = (copies.iter())
            .map(|copy| Vec3::from(copy.transform.translation))
            .sum();
        let middle = whole / copies.len().max(1) as f32;
        for copy in &mut copies {
            copy.transform.translation -= Vec3A::from(middle);
        }
        let largest = copies
            .iter()
            .map(|copy| copy.transform.matrix3.y_axis.length())
            .fold(0.0, f32::max);
        let renderer = tree.renderer()?;
        let own = renderer.create_copies(&copies)?;
        self.copies.push(own);
        let square = tree.spawn_3d(self.node, "square", Transform::at(middle));
        let mut mesh = Mesh3d::new(self.mesh, self.material);
        mesh.instance = Instance {
            copies: Some(own),
            layers: BAKED,
            shadow: ShadowCasting::Off,
            margin: largest * 1.6,
            visible_distance: self.far + SQUARE * 1.5,
            ..Instance::new(self.mesh, self.material)
        };
        tree.insert(square, mesh);
        Ok(())
    }
}

/// The baked light of the floor below a place. Linear.
fn light_below(tree: &Tree, stage: NodeId, mask: u32, from: Vec3) -> Option<Vec3> {
    let met = tree.cast_ray(stage, &Ray::new(from, Vec3::NEG_Y), DEEP, mask)?;
    let light = tree.get::<LightMap3d>(met.node)?;
    light.on(tree.met_mesh(&met)?, &met.hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_can_be_read() -> Result<(), BoxError> {
        let shader = SurfaceShader::with_options("grass.wgsl", SHADER, &[], &[])?;
        Material::new(&shader)
            .with("sway", 0.1)?
            .with("fades", Vec2::ONE)?
            .with("walkers", vec![Vec4::ZERO; WALKERS])?;
        Ok(())
    }

    #[test]
    fn quarters_are_shown_as_often_as_the_area_says() {
        let often = [500, 250, 250, 0];
        let shown = [0.0, 0.49, 0.6, 0.8, 1.0].map(|number| quarter(&often, number));
        assert_eq!(shown, [0, 0, 1, 2, 3]);
        assert_eq!(quarter(&[0; 4], 0.6), 2);
    }

    #[test]
    fn there_is_never_more_grass_than_the_level_allows() {
        let floor = MeshData::plane(Vec2::splat(100.0), 1, 1);
        let grass = AreaGrassView {
            tex_name: "grass".into(),
            density_milli: 4000,
            quad_size_mm: 500,
            ambient: 0,
            diffuse: 0,
            emissive: 0,
            probability_milli: [250; 4],
            materials: Vec::new(),
        };
        let growth = |most| growth((1.0, 2.0), 1.0, most, (2, 1));
        let count = |most| -> usize {
            let squares = sow("syn", &grass, &floor, &growth(most));
            squares.values().map(Vec::len).sum()
        };
        assert!((9900..=10_100).contains(&count(100_000)));
        assert!((980..=1020).contains(&count(1000)));
    }
}
