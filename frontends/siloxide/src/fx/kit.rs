// SPDX-License-Identifier: GPL-3.0-or-later
//! What effects are drawn with: a few shapes and shaders that all of them share.

use std::cell::RefCell;
use std::collections::BTreeMap;

use glam::Vec4;
use siloxide::asset::{MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{
    Instance, Material, MaterialId, MeshId, PackedMesh, ShadowCasting, SurfaceShader,
};

use crate::area::tiers::Level;

/// A shape that is made once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Shape {
    /// An upright square, a metre wide and high.
    Square,
    /// A square on the floor.
    Floor,
    /// A ball, a metre across.
    Ball,
    /// A thin ring on the floor with a radius of one metre.
    Hoop,
    /// An open tube, a metre high, with a radius of one metre.
    Tube,
}

impl Shape {
    fn mesh(self) -> MeshData {
        match self {
            Self::Square => MeshData::quad(Vec2::ONE),
            Self::Floor => MeshData::plane(Vec2::ONE, 1, 1),
            Self::Ball => MeshData::sphere(0.5, 1.0, 24, 24),
            Self::Hoop => MeshData::torus(0.988, 1.012, 40, 6),
            Self::Tube => tube(40),
        }
    }
}

/// The side of a cylinder without its ends. V goes from the top down.
fn tube(sides: u32) -> MeshData {
    let mut mesh = MeshData::default();
    for side in 0..=sides {
        let share = side as f32 / sides as f32;
        let (sin, cos) = (share * std::f32::consts::TAU).sin_cos();
        for (height, v) in [(0.5, 0.0), (-0.5, 1.0)] {
            mesh.positions.push([sin, height, cos]);
            mesh.normals.push([sin, 0.0, cos]);
            mesh.uvs.push([share, v]);
        }
        if side < sides {
            let first = side * 2;
            mesh.indices
                .extend([0, 1, 2, 2, 1, 3].map(|corner| first + corner));
        }
    }
    mesh
}

/// A way to paint a shape. What the numbers of [`Values`] mean to it is said in its shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Paint {
    Bolt,
    BoltGlow,
    Star,
    Spark,
    /// Smoke and dust.
    Puff,
    /// Smoke that shines.
    Glow,
    /// Specks of light.
    Mote,
    Ring,
    RingFacing,
    DustRing,
    /// Beams and lightning. It needs a colour of its own: see [`Kit::colored`].
    Arc,
    /// The same, but dark.
    Ink,
    /// The streak of a blade.
    Swing,
    /// Bends what is behind it.
    Bend,
    /// Splinters.
    Chip,
    /// Fire and smoke that one can look into.
    Fire,
    Plasma,
    /// Dust that is thrown up from the floor.
    Dust,
    Glare,
    /// Rings that run over the floor.
    Pulse,
    Orb,
    Ice,
    Puddle,
    /// What runs from one person to another.
    Jet,
    Frost,
    Pulses,
    Rings,
    Haze,
    /// A glow round a whole body.
    Shell,
    /// Driven air, on a tube.
    Wall,
}

const COMMON: &str = include_str!("shaders/common.wgsl");

impl Paint {
    const ALL: [Self; 30] = [
        Self::Bolt,
        Self::BoltGlow,
        Self::Star,
        Self::Spark,
        Self::Puff,
        Self::Glow,
        Self::Mote,
        Self::Ring,
        Self::RingFacing,
        Self::DustRing,
        Self::Arc,
        Self::Ink,
        Self::Swing,
        Self::Bend,
        Self::Chip,
        Self::Fire,
        Self::Plasma,
        Self::Dust,
        Self::Glare,
        Self::Pulse,
        Self::Orb,
        Self::Ice,
        Self::Puddle,
        Self::Jet,
        Self::Frost,
        Self::Pulses,
        Self::Rings,
        Self::Haze,
        Self::Shell,
        Self::Wall,
    ];

    /// Whether it goes through depth in steps, of which there can be fewer.
    fn has_steps(self) -> bool {
        matches!(self, Self::Fire | Self::Plasma | Self::Dust)
    }

    fn shader(self) -> (&'static str, &'static str, &'static [&'static str]) {
        const BOLT: &str = include_str!("shaders/bolt.wgsl");
        const BEAM: &str = include_str!("shaders/beam.wgsl");
        const CLOUD: &str = include_str!("shaders/cloud.wgsl");
        const ORB: &str = include_str!("shaders/orb.wgsl");
        const PUFF: &str = include_str!("shaders/puff.wgsl");
        const RING: &str = include_str!("shaders/ring.wgsl");
        match self {
            Self::Bolt => ("bolt.wgsl", BOLT, &[]),
            Self::BoltGlow => ("bolt.wgsl", BOLT, &["GLOW"]),
            Self::Star => ("star.wgsl", include_str!("shaders/star.wgsl"), &[]),
            Self::Spark => ("spark.wgsl", include_str!("shaders/spark.wgsl"), &[]),
            Self::Puff => ("puff.wgsl", PUFF, &[]),
            Self::Glow => ("puff.wgsl", PUFF, &["ADD"]),
            Self::Mote => ("puff.wgsl", PUFF, &["ADD", "MOTE"]),
            Self::Ring => ("ring.wgsl", RING, &["ADD"]),
            Self::RingFacing => ("ring.wgsl", RING, &["ADD", "FACING"]),
            Self::DustRing => ("ring.wgsl", RING, &[]),
            Self::Arc => ("arc.wgsl", include_str!("shaders/arc.wgsl"), &[]),
            Self::Ink => ("arc.wgsl", include_str!("shaders/arc.wgsl"), &["DARK"]),
            Self::Swing => ("swing.wgsl", include_str!("shaders/swing.wgsl"), &[]),
            Self::Bend => ("bend.wgsl", include_str!("shaders/bend.wgsl"), &[]),
            Self::Fire => ("cloud.wgsl", CLOUD, &[]),
            Self::Plasma => ("cloud.wgsl", CLOUD, &["PLASMA"]),
            Self::Dust => ("cloud.wgsl", CLOUD, &["DUST"]),
            Self::Glare => ("glare.wgsl", include_str!("shaders/glare.wgsl"), &[]),
            Self::Pulse => ("pulse.wgsl", include_str!("shaders/pulse.wgsl"), &[]),
            Self::Orb => ("orb.wgsl", ORB, &[]),
            Self::Ice => ("orb.wgsl", ORB, &["ICE"]),
            Self::Puddle => ("puddle.wgsl", include_str!("shaders/puddle.wgsl"), &[]),
            Self::Jet => ("beam.wgsl", BEAM, &["FLAME"]),
            Self::Frost => ("beam.wgsl", BEAM, &["COLD"]),
            Self::Pulses => ("beam.wgsl", BEAM, &["ION"]),
            Self::Rings => ("beam.wgsl", BEAM, &["STUN"]),
            Self::Haze => ("beam.wgsl", BEAM, &[]),
            Self::Shell => ("class.wgsl", include_str!("shaders/class.wgsl"), &[]),
            Self::Wall => ("wall.wgsl", include_str!("shaders/wall.wgsl"), &[]),
            Self::Chip => ("chip.wgsl", include_str!("shaders/chip.wgsl"), &[]),
        }
    }
}

/// The numbers that one thing brings to its shader.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values {
    pub color: Vec4,
    pub other: Vec4,
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
}

impl Default for Values {
    fn default() -> Self {
        Self::new(Vec3::ONE, [0.0; 4])
    }
}

impl Values {
    #[must_use]
    pub fn new(color: Vec3, a: [f32; 4]) -> Self {
        Self {
            color: color.extend(1.0),
            other: Vec4::ONE,
            a,
            b: [0.0; 4],
            c: [0.0; 4],
        }
    }

    /// Give a mesh in the tree these numbers.
    pub fn put(&self, tree: &mut Tree, node: NodeId) {
        let Some(mesh) = tree.get_mut::<Mesh3d>(node) else {
            return;
        };
        for (name, value) in [
            ("fx_color", self.color),
            ("fx_other", self.other),
            ("fx_a", Vec4::from(self.a)),
            ("fx_b", Vec4::from(self.b)),
            ("fx_c", Vec4::from(self.c)),
        ] {
            mesh.set_value(name, value);
        }
    }
}

/// Makes each shape and material when it is first needed, or [all of them](Kit::prepare) before.
#[derive(Debug, Default)]
pub struct Kit {
    /// How much the player wants to see. Without any, the game's own models take the place of what is here.
    pub level: Level,
    /// All materials are there.
    is_prepared: bool,
    shapes: BTreeMap<Shape, MeshId>,
    /// Those that go through depth are there twice, the second time with fewer steps.
    paints: BTreeMap<(Paint, bool), MaterialId>,
    /// Materials with a colour of their own, by that and their other numbers in thousandths.
    colored: BTreeMap<(Paint, [i32; 8]), MaterialId>,
    /// What went wrong was told already.
    has_failed: bool,
}

impl Kit {
    /// Make every material now, so that a loading screen can wait until the graphics card has their shaders. Otherwise the first
    /// shot or explosion would hold up the game.
    pub fn prepare(&mut self, tree: &mut Tree) {
        if std::mem::replace(&mut self.is_prepared, true) {
            return;
        }
        for paint in Paint::ALL {
            let made = self.paint(tree, paint);
            self.checked(made);
        }
        for paint in [Paint::Arc, Paint::Ink, Paint::Swing] {
            // The shader is the same for every colour.
            self.colored(tree, paint, Vec4::ONE, Vec4::ONE);
        }
    }

    /// How many of something that flies about are shown.
    #[must_use]
    pub fn share(&self, count: u32) -> u32 {
        match self.level {
            Level::Off | Level::Low => 0,
            Level::Fast => count.div_ceil(2),
            Level::Full | Level::Ultra => count,
        }
    }

    /// A shape in a paint. `None` if the player wants less than that, or if the graphics card is gone, which is told once.
    pub fn instance(&mut self, tree: &mut Tree, shape: Shape, paint: Paint) -> Option<Instance> {
        if paint == Paint::Bend && self.level < Level::Full {
            return None;
        }
        let made = self.shape(tree, shape);
        let mesh = self.checked(made)?;
        let made = self.paint(tree, paint);
        let material = self.checked(made)?;
        let mut instance = Instance::new(mesh, material);
        instance.shadow = ShadowCasting::Off;
        Some(instance)
    }

    pub fn checked<T>(&mut self, result: Result<T, BoxError>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if !self.has_failed {
                    log::error!("an effect cannot be shown: {error}");
                }
                self.has_failed = true;
                None
            }
        }
    }

    fn shape(&mut self, tree: &mut Tree, shape: Shape) -> Result<MeshId, BoxError> {
        if let Some(mesh) = self.shapes.get(&shape) {
            return Ok(*mesh);
        }
        let mesh = tree
            .renderer()?
            .create_mesh(PackedMesh::new(&shape.mesh())?)?;
        self.shapes.insert(shape, mesh);
        Ok(mesh)
    }

    pub fn paint(&mut self, tree: &mut Tree, paint: Paint) -> Result<MaterialId, BoxError> {
        let is_cheap = paint.has_steps() && self.level < Level::Full;
        if let Some(material) = self.paints.get(&(paint, is_cheap)) {
            return Ok(*material);
        }
        let (name, source, defines) = paint.shader();
        let mut defines = defines.to_vec();
        if is_cheap {
            defines.push("CHEAP");
        }
        let material = Material::new(&shader(name, source, &defines)?);
        let material = tree.renderer()?.create_material(material);
        self.paints.insert((paint, is_cheap), material);
        Ok(material)
    }

    /// A material for what cannot bring numbers of its own, such as a trail or a beam: it has the parameters `color` and
    /// `white`. The same numbers always give the same one.
    pub fn colored(
        &mut self,
        tree: &mut Tree,
        paint: Paint,
        color: Vec4,
        white: Vec4,
    ) -> Option<MaterialId> {
        let made = self.make_colored(tree, paint, color, white);
        self.checked(made)
    }

    fn make_colored(
        &mut self,
        tree: &mut Tree,
        paint: Paint,
        color: Vec4,
        white: Vec4,
    ) -> Result<MaterialId, BoxError> {
        let numbers = [color, white].map(|four| (four * 1000.0).round().as_ivec4().to_array());
        let numbers = numbers.concat().try_into().unwrap_or_default();
        if let Some(material) = self.colored.get(&(paint, numbers)) {
            return Ok(*material);
        }
        let (name, source, defines) = paint.shader();
        let material = Material::new(&shader(name, source, defines)?)
            .with("color", color)?
            .with("white", white)?;
        let material = tree.renderer()?.create_material(material);
        self.colored.insert((paint, numbers), material);
        Ok(material)
    }
}

thread_local! {
    /// The engine compiles each shader that is made anew, also from the same text, so each is only made once.
    static SHADERS: RefCell<BTreeMap<String, SurfaceShader>> = RefCell::default();
}

/// A shader of the effects.
pub fn shader(name: &str, source: &str, defines: &[&str]) -> Result<SurfaceShader, BoxError> {
    let key = format!("{name} {}", defines.join(" "));
    if let Some(known) = SHADERS.with_borrow(|shaders| shaders.get(&key).cloned()) {
        return Ok(known);
    }
    let made = SurfaceShader::with_options(
        name,
        source,
        &[("common".to_owned(), COMMON.to_owned())],
        defines,
    )?;
    SHADERS.with_borrow_mut(|shaders| shaders.insert(key, made.clone()));
    Ok(made)
}

/// A place with a size.
#[must_use]
pub fn sized(at: Vec3, size: f32) -> Transform {
    Transform {
        scale: Vec3::splat(size),
        ..Transform::at(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_as_much_as_the_player_wants() {
        let share = |level| {
            Kit {
                level,
                ..Kit::default()
            }
            .share(15)
        };
        assert_eq!(share(Level::Low), 0);
        assert_eq!(share(Level::Fast), 8);
        assert_eq!(share(Level::Full), 15);
    }
    /// What cannot be made is left out while the game goes on, so nobody would hear of a mistake in a shader.
    #[test]
    fn every_shader_can_be_made() -> Result<(), BoxError> {
        siloxide::testing::Robot::new(crate::config(), |tree, _| {
            for level in [Level::Fast, Level::Full] {
                let mut kit = Kit {
                    level,
                    ..Kit::default()
                };
                for paint in Paint::ALL {
                    kit.paint(tree, paint)
                        .map_err(|error| format!("{paint:?}: {error}"))?;
                }
            }
            // Those that other files of the effects make for themselves.
            for (name, source) in [
                ("blade.wgsl", include_str!("shaders/blade.wgsl")),
                ("body.wgsl", include_str!("shaders/body.wgsl")),
                ("hex.wgsl", include_str!("shaders/hex.wgsl")),
            ] {
                shader(name, source, &[])?;
            }
            Ok(())
        })?;
        Ok(())
    }
}
