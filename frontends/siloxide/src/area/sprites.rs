// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts what [`emitters`](super::emitters) worked out into the scene: particles, single pictures, bands, bolts and pieces.
//!
//! What a clip changes about an emitter reaches it by itself, because it is on the node of the emitter's bone: see
//! [`tracks`](super::tracks).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use glam::{Affine3A, Vec4};
use serde::Deserialize;
use siloxide::asset::{
    Aabb, Emitter, ImageData, LoopMode, MeshData, Model, Particles, Pose, Skeleton, TrackValues,
};
use siloxide::prelude::*;
use siloxide::render::{
    AlphaMode, BlendMode, CopiesId, Copy, DepthWrite, Instance, Light, LightKind, Material,
    MaterialId, MeshId, PackedMesh, RenderError, Renderer, ShadowCasting, SurfaceShader,
};
use siloxide::world::{
    AnimationMoment, Band3d, Beam3d, BeamShape, Flicker3d, Fog3d, LampKind, LampWeight, Rig,
    SharedPicture, ribbon_material,
};

use super::emitters::{
    Blend, Bolt, Controllers, EmitterNotes, Facing, Fire, Kind, Look, Source, Traits,
};
use super::haze::{self, Haze};
use super::light::linear;
use super::materials::notes;
use super::models::{AreaModel, small};
use super::tiers::Tiers;
use super::tracks::{BURST, Changed, REST};
use crate::files;

/// How bright the light of a fire is, and how much of it goes and comes again how often in a second.
const FIRE_ENERGY: f32 = 0.9;
const FLICKER: (f32, f32) = (0.3, 6.0);
/// So many fires of one model shine.
const MOST_FIRES: usize = 3;

const SPRITE: &str = include_str!("sprite.wgsl");

/// Particles fade this near to something solid, in metres.
const SOFT: f32 = 0.6;
/// The same for a single picture.
const SOFT_STILL: f32 = 0.4;
/// What lies on a floor is drawn this much nearer, in metres.
const LIFT: f32 = 0.04;
/// How far a bolt strays, as shares of its length.
const STRAY: std::ops::RangeInclusive<f32> = 0.05..=0.15;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct NodeNotes {
    emitter: Option<EmitterNotes>,
    static_controllers: Controllers,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ReferenceNotes {
    reference: Option<serde_json::Value>,
}

/// The emitters of a model, before they go to the GPU.
#[derive(Debug, Default)]
pub struct Read {
    /// The name of each one's node, its controllers and what it shows.
    pub emitters: Vec<(String, Controllers, Kind)>,
    /// Where the picture of each one is, if it has one.
    pictures: Vec<Option<PathBuf>>,
    /// The node that a bolt goes to.
    ends: Vec<Option<String>>,
    /// Where each one is as long as no clip moves it, for those that none ever does.
    places: Vec<Option<Affine3A>>,
    images: BTreeMap<PathBuf, ImageData>,
}

impl Read {
    /// Find the emitters of a model that lies in `folder`, and read their pictures.
    #[must_use]
    pub fn new(model: &Model, changed: &Changed, folder: &Path) -> Self {
        let mut read = Self::default();
        let mut traits: BTreeMap<PathBuf, Traits> = BTreeMap::new();
        let moving = moving(model);
        let mut rest: Option<Pose> = None;
        for (index, node) in model.nodes.iter().enumerate() {
            let own: NodeNotes = notes(node.extras.as_deref());
            let Some(emitter) = own.emitter else { continue };
            let picture = emitter.texture_uri.as_ref().map(|uri| folder.join(uri));
            if let Some(path) = &picture
                && !traits.contains_key(path)
            {
                let (image, own) = read_picture(path);
                read.images.extend(image.map(|image| (path.clone(), image)));
                traits.insert(path.clone(), own);
            }
            let is_here = picture
                .as_ref()
                .is_some_and(|path| read.images.contains_key(path));
            let peaks = changed.peaks(&node.name);
            let kind = Source {
                name: &node.name,
                notes: &emitter,
                controllers: &own.static_controllers,
                peaks: &peaks,
                traits: picture
                    .as_ref()
                    .and_then(|path| traits.get(path).copied())
                    .unwrap_or_default(),
            }
            .kind();
            let Some(kind) =
                kind.filter(|kind| is_here || matches!(kind, Kind::Bolt(_) | Kind::Chunks { .. }))
            else {
                continue;
            };
            let is_fixed =
                peaks.is_empty() && matches!(kind, Kind::Still(_)) && !moving.contains(&index);
            let place = is_fixed.then(|| {
                let pose = rest.get_or_insert_with(|| Pose::new(Arc::new(Skeleton::new(model))));
                let bone = pose.skeleton().bone(&node.name);
                bone.map(|bone| pose.global(bone))
            });
            let end = node.children.iter().find(|child| {
                let own: ReferenceNotes = notes(model.nodes[**child].extras.as_deref());
                own.reference.is_some()
            });
            read.places.push(place.flatten());
            read.ends
                .push(end.map(|child| model.nodes[*child].name.clone()));
            read.pictures.push(picture.filter(|_| is_here));
            read.emitters
                .push((node.name.clone(), own.static_controllers, kind));
        }
        read
    }
}

/// The nodes that some clip moves, or something above them.
fn moving(model: &Model) -> BTreeSet<usize> {
    let tracks = model.clips.iter().flat_map(|clip| &clip.tracks);
    let moved: BTreeSet<&str> = tracks
        .filter(|track| !matches!(track.values, TrackValues::Property(..)))
        .map(|track| track.target.as_str())
        .collect();
    let moves = |mut index: usize| loop {
        if moved.contains(model.nodes[index].name.as_str()) {
            return true;
        }
        match model.nodes[index].parent {
            Some(parent) => index = parent,
            None => return false,
        }
    };
    (0..model.nodes.len())
        .filter(|index| moves(*index))
        .collect()
}

fn read_picture(path: &Path) -> (Option<ImageData>, Traits) {
    let read = files::read(path).map_err(|error| error.to_string());
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("could not read {}: {error}", path.display());
            return (None, Traits::default());
        }
    };
    let image = ImageData::decode(&bytes)
        .inspect_err(|error| log::warn!("could not read {}: {error}", path.display()))
        .ok()
        .map(|image| image.with_srgb(true));
    let traits = small(&bytes)
        .map(|(width, height, pixels)| Traits::of(width as usize, height as usize, &pixels));
    (image, traits.unwrap_or_default())
}

/// A material of an emitter, with the picture that it shows.
#[derive(Debug)]
pub struct Sprite {
    pub id: MaterialId,
    /// It has to be there as long as the material.
    _picture: Option<SharedPicture>,
}

/// Who draws with a material.
#[derive(Debug, Clone, std::marker::Copy, PartialEq, Eq)]
enum Use {
    Particles,
    Copies,
    One,
    Band,
}

/// Makes the materials of emitters. Those that look the same share one.
#[derive(Debug)]
pub struct Sprites {
    /// For each [`Use`], blended, cut out and bending what is behind.
    shaders: [[SurfaceShader; 3]; 4],
    known: BTreeMap<String, Arc<Sprite>>,
    quad: Option<MeshId>,
}

impl Sprites {
    pub fn new() -> Result<Self, RenderError> {
        let shader = |own: Option<&str>, cut: Option<&str>| {
            let defines: Vec<&str> = own.into_iter().chain(cut).collect();
            SurfaceShader::with_options("sprite.wgsl", SPRITE, &[], &defines)
        };
        let all = |own| {
            Ok::<_, RenderError>([
                shader(own, None)?,
                shader(own, Some("CUT"))?,
                shader(own, Some("BEND"))?,
            ])
        };
        Ok(Self {
            shaders: [
                all(Some("PARTICLES"))?,
                all(Some("COPIES"))?,
                all(None)?,
                all(Some("BAND"))?,
            ],
            known: BTreeMap::new(),
            quad: None,
        })
    }

    fn quad(&mut self, renderer: &mut Renderer) -> Result<MeshId, BoxError> {
        if let Some(quad) = self.quad {
            return Ok(quad);
        }
        let quad = renderer.create_mesh(PackedMesh::new(&MeshData::quad(Vec2::ONE))?)?;
        self.quad = Some(quad);
        Ok(quad)
    }

    fn sprite(
        &mut self,
        renderer: &mut Renderer,
        (path, picture): (&Path, &SharedPicture),
        look: &Look,
        how: Use,
        frame: u32,
    ) -> Result<Arc<Sprite>, RenderError> {
        let key = format!("{}|{how:?}|{look:?}|{frame}", path.display());
        if let Some(known) = self.known.get(&key) {
            return Ok(Arc::clone(known));
        }
        let is_flat = matches!(look.facing, Facing::Emitter | Facing::Ground);
        let is_cut = look.blend == Blend::Cut;
        let kind = match look.blend {
            Blend::Mix | Blend::Add => 0,
            Blend::Cut => 1,
            Blend::Bend => 2,
        };
        let shader = &self.shaders[how as usize][kind];
        let is_particle = matches!(how, Use::Particles);
        let mut material = Material::new(shader)
            .with("picture", picture.id())?
            .with("facing", look.facing as i32)?
            .with("grid", Vec2::new(look.grid[0] as f32, look.grid[1] as f32))?
            .with("repeats", f32::from(u8::from(look.repeats)))?
            .with("flip", Vec2::from(look.flip))?
            .with("frame", frame as f32)?
            // What a single picture adds is as bright as the picture, wherever that is see-through.
            .with(
                "own_alpha",
                if look.blend == Blend::Add && !is_particle && how != Use::Band {
                    0.0
                } else {
                    1.0
                },
            )?;
        if !is_flat && !is_cut && how != Use::Band {
            material.set("soft", if is_particle { SOFT } else { SOFT_STILL })?;
        }
        if is_flat && is_particle {
            material.set("lift", LIFT)?;
        }
        if look.blend == Blend::Add {
            material.state.blend = BlendMode::Add;
            // Fog would be added over its dark parts too.
            material.state.fog = false;
        }
        if look.blend == Blend::Bend {
            // The picture behind has its fog already, and a lightsaber in it is bent as well.
            material.state.fog = false;
            material.state.sees_transparent = true;
        }
        if is_cut && !is_particle {
            material.state.alpha = AlphaMode::Coverage;
        }
        if !is_cut {
            material.state.depth_write = DepthWrite::Never;
        }
        material.priority = look.priority;
        let sprite = Arc::new(Sprite {
            id: renderer.create_material(material),
            _picture: Some(picture.clone()),
        });
        self.known.insert(key, Arc::clone(&sprite));
        Ok(sprite)
    }

    /// What all lightning is made of. Each bolt has its own colour.
    fn bolt(&mut self, renderer: &mut Renderer) -> Arc<Sprite> {
        let known = self.known.entry("bolt".to_owned());
        let made = known.or_insert_with(|| {
            let mut material = ribbon_material(Vec4::ONE);
            material.priority = 2;
            Arc::new(Sprite {
                id: renderer.create_material(material),
                _picture: None,
            })
        });
        Arc::clone(made)
    }

    /// Let go of the materials that no model needs any more.
    pub fn forget_unused(&mut self, renderer: &mut Renderer) {
        self.known.retain(|_, sprite| {
            let is_used = Arc::strong_count(sprite) > 1;
            if !is_used {
                renderer.remove_material(sprite.id);
            }
            is_used
        });
    }

    /// Bring the emitters of a model to the GPU.
    pub fn upload(&mut self, tree: &mut Tree, read: Read) -> Result<Effects, BoxError> {
        if read.emitters.is_empty() {
            return Ok(Effects::default());
        }
        let pictures: BTreeMap<&PathBuf, SharedPicture> = read
            .images
            .iter()
            .map(|(path, image)| Ok((path, tree.share_picture(image)?)))
            .collect::<Result<_, BoxError>>()?;
        let renderer = tree.renderer()?;
        let quad = self.quad(renderer)?;
        let mut shown = Vec::new();
        // Pictures that never change and look the same are drawn in one go: some rooms have a thousand of them.
        let mut fixed: BTreeMap<MaterialId, Fixed> = BTreeMap::new();
        let rest = read.pictures.iter().zip(&read.ends).zip(&read.places);
        for ((bone, _, kind), ((path, end), place)) in read.emitters.into_iter().zip(rest) {
            let picture = path
                .as_ref()
                .and_then(|path| Some((path.as_path(), pictures.get(path)?)));
            let what = match (kind, picture) {
                (
                    Kind::Particles {
                        look,
                        emitter,
                        is_on,
                        fire,
                        haze,
                    },
                    Some(picture),
                ) => What::Particles {
                    fire,
                    haze,
                    sprite: self.sprite(renderer, picture, &look, Use::Particles, 0)?,
                    emitter: *emitter,
                    is_on,
                    bursts: false,
                },
                (Kind::Burst { look, emitter }, Some(picture)) => What::Particles {
                    fire: None,
                    haze: None,
                    sprite: self.sprite(renderer, picture, &look, Use::Particles, 0)?,
                    emitter: *emitter,
                    is_on: false,
                    bursts: true,
                },
                (
                    Kind::Ribbon {
                        look,
                        emitter,
                        frame,
                    },
                    Some(picture),
                ) => What::Band {
                    sprite: self.sprite(renderer, picture, &look, Use::Band, frame)?,
                    emitter: *emitter,
                },
                (
                    Kind::Chunks {
                        model,
                        emitter,
                        is_on,
                        bursts,
                    },
                    _,
                ) => What::Chunks {
                    model,
                    emitter: *emitter,
                    is_on,
                    bursts,
                },
                (Kind::Bolt(bolt), _) => What::Bolt {
                    sprite: self.bolt(renderer),
                    bolt,
                    end: end.clone(),
                },
                (Kind::Still(still), Some(picture)) => match place {
                    Some(place) => {
                        let sprite = self.sprite(renderer, picture, &still.look, Use::Copies, 0)?;
                        let fixed = fixed.entry(sprite.id).or_insert_with(|| Fixed {
                            sprite,
                            copies: Vec::new(),
                            reach: 0.0,
                        });
                        fixed.reach = fixed.reach.max(still.size.max_element());
                        fixed.copies.push(Copy {
                            transform: *place,
                            color: still.tint,
                            custom: Vec4::new(still.size.x, still.size.y, still.frame as f32, 0.0),
                        });
                        continue;
                    }
                    None => What::Still {
                        sprite: self.sprite(
                            renderer,
                            picture,
                            &still.look,
                            Use::One,
                            still.frame,
                        )?,
                        tint: still.tint,
                        size: still.size,
                        is_on: still.is_on,
                    },
                },
                (_, None) => continue,
            };
            shown.push(Shown { bone, what });
        }
        let batches = fixed.into_values().map(|fixed| {
            Ok(Batch {
                sprite: fixed.sprite,
                copies: renderer.create_copies(&fixed.copies)?,
                reach: fixed.reach,
            })
        });
        let batches = batches.collect::<Result<_, RenderError>>()?;
        Ok(Effects {
            quad: Some(quad),
            batches,
            shown,
            pieces: OnceLock::new(),
        })
    }
}

/// Pictures that are drawn in one go, while they are collected.
struct Fixed {
    sprite: Arc<Sprite>,
    copies: Vec<Copy>,
    reach: f32,
}

#[derive(Debug)]
struct Batch {
    sprite: Arc<Sprite>,
    copies: CopiesId,
    /// The size of the largest.
    reach: f32,
}

#[derive(Debug)]
enum What {
    Particles {
        sprite: Arc<Sprite>,
        emitter: Emitter,
        is_on: bool,
        bursts: bool,
        fire: Option<Fire>,
        haze: Option<Haze>,
    },
    Band {
        sprite: Arc<Sprite>,
        emitter: Emitter,
    },
    Still {
        sprite: Arc<Sprite>,
        tint: Vec4,
        size: Vec2,
        is_on: bool,
    },
    Bolt {
        sprite: Arc<Sprite>,
        bolt: Bolt,
        end: Option<String>,
    },
    Chunks {
        model: String,
        emitter: Emitter,
        is_on: bool,
        bursts: bool,
    },
}

#[derive(Debug)]
struct Shown {
    bone: String,
    what: What,
}

/// The emitters of a model on the GPU, for any number of nodes.
#[derive(Debug, Default)]
pub struct Effects {
    quad: Option<MeshId>,
    batches: Vec<Batch>,
    shown: Vec<Shown>,
    /// The models whose pieces fly about, once they are there.
    pieces: OnceLock<BTreeMap<String, Arc<AreaModel>>>,
}

/// What of a model's node belongs to its emitters.
#[derive(Debug, Default)]
struct Attached {
    /// Which views see it, when the player wants to see any of it.
    layers: u32,
    /// The bones with something on them.
    bones: Vec<NodeId>,
    /// Nodes of their own.
    nodes: Vec<NodeId>,
    /// What goes off when a clip or an effect says so, in the order of the model's nodes.
    bursts: Vec<NodeId>,
}

impl Effects {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.batches.is_empty() && self.shown.is_empty()
    }

    /// The models that it needs for their pieces.
    pub fn wanted(&self) -> impl Iterator<Item = &str> {
        let wanted = self.shown.iter().filter_map(|shown| match &shown.what {
            What::Chunks { model, .. } => Some(model.as_str()),
            _ => None,
        });
        wanted.filter(|_| self.pieces.get().is_none())
    }

    pub(super) fn set_pieces(&self, pieces: BTreeMap<String, Arc<AreaModel>>) {
        // They are the same every time.
        _ = self.pieces.set(pieces);
    }

    /// Take from the GPU what only this has.
    pub(super) fn free(&self, renderer: &mut Renderer) {
        for batch in &self.batches {
            renderer.remove_copies(batch.copies);
        }
    }
}

impl Attached {
    fn show(&self, tree: &mut Tree, is_shown: bool) {
        let layers = if is_shown { self.layers } else { 0 };
        for node in self.nodes.iter().chain(&self.bones) {
            if let Some(mesh) = tree.get_mut::<Mesh3d>(*node) {
                mesh.instance.layers = layers;
            }
            if let Some(particles) = tree.get_mut::<Particles3d>(*node) {
                particles.instance.layers = layers;
            }
            if let Some(Fog3d(haze)) = tree.get_mut(*node) {
                haze.visible = is_shown;
            }
            if let Some(band) = tree.get_mut::<Band3d>(*node) {
                band.layers = layers;
            }
            if let Some(beam) = tree.get_mut::<Beam3d>(*node) {
                beam.layers = layers;
            }
        }
    }
}

/// Show what all emitters make, or none of it.
pub fn show_all(tree: &mut Tree, is_shown: bool) {
    let all: Vec<NodeId> = tree.iter::<Attached>().map(|(node, _)| node).collect();
    for node in all {
        if let Some(attached) = tree.remove::<Attached>(node) {
            attached.show(tree, is_shown);
            tree.insert(node, attached);
        }
    }
}

/// Light the emitters of a model that is in the scene, on some layers. If it had others before, because it changed its clothes,
/// those are put out.
pub fn attach(tree: &mut Tree, node: NodeId, model: &AreaModel, layers: u32) {
    let is_new = tree.get::<Attached>(node).is_none();
    detach(tree, node);
    let effects = &model.effects;
    let Some(quad) = effects.quad else { return };
    let mut attached = Attached {
        layers,
        ..Attached::default()
    };
    let plain = |mesh: MeshId, material: MaterialId, reach: f32| Instance {
        layers,
        shadow: ShadowCasting::Off,
        margin: reach,
        // Emitters are put in order by where they stand. The middle of their puffs moves as these are born and die, and two
        // sheets of smoke would keep changing places.
        sort_by_origin: true,
        ..Instance::new(mesh, material)
    };
    for batch in &effects.batches {
        let own = tree.spawn_3d(node, "sprites", siloxide::asset::Transform::default());
        let mut mesh = Mesh3d::new(quad, batch.sprite.id);
        mesh.instance = Instance {
            copies: Some(batch.copies),
            ..plain(quad, batch.sprite.id, batch.reach)
        };
        tree.insert(own, mesh);
        attached.nodes.push(own);
    }
    let mut fires = 0;
    let mut hazes = 0;
    for (place, shown) in effects.shown.iter().enumerate() {
        let Some(bone) = tree.bone_node(node, &shown.bone) else {
            continue;
        };
        match &shown.what {
            What::Particles {
                sprite,
                emitter,
                is_on,
                bursts,
                fire,
                haze,
            } => {
                let mut particles = Particles::new(emitter.clone());
                particles.set_emitting(*is_on);
                if let Some(fire) = fire.filter(|_| fires < MOST_FIRES) {
                    fires += 1;
                    attached.nodes.push(light_fire(tree, bone, &fire));
                }
                if let Some(haze) = haze.filter(|_| *is_on && hazes < haze::MOST_OF_MODEL) {
                    hazes += 1;
                    let made = haze::put_up(tree, bone, &haze);
                    attached.nodes.extend(made);
                }
                let instance = plain(quad, sprite.id, largest(emitter));
                tree.insert(bone, Particles3d::new(particles, instance));
                attached.bursts.extend(bursts.then_some(bone));
            }
            What::Band { sprite, emitter } => {
                let particles = Particles::new(emitter.clone());
                let instance = plain(quad, sprite.id, 0.0);
                tree.insert(bone, Particles3d::new(particles, instance));
                tree.insert(
                    bone,
                    Band3d {
                        layers,
                        ..Band3d::new(sprite.id, 1.0)
                    },
                );
            }
            What::Still {
                sprite,
                tint,
                size,
                is_on,
            } => {
                let reach = size.max_element().max(1.0);
                let mut mesh = Mesh3d::new(quad, sprite.id);
                mesh.instance = Instance {
                    bounds: Some(Aabb::new(Vec3::splat(-reach), Vec3::splat(reach))),
                    ..plain(quad, sprite.id, 0.0)
                };
                mesh.set_value("tint", *tint);
                mesh.set_value("sprite_size", *size);
                // Two of the same kind should not play in step.
                mesh.set_value("phase", (place as f32 * 0.618).fract());
                tree.insert(bone, mesh);
                tree.set_visible(bone, *is_on);
            }
            What::Bolt { sprite, bolt, end } => {
                let end = end.as_ref().and_then(|end| tree.bone_node(node, end));
                let from = siloxide::world::Target::from(bone);
                let to = end.map_or(
                    siloxide::world::Target::Node(bone, Vec3::Y * bolt.length),
                    Into::into,
                );
                let length = match (from.place(tree), to.place(tree)) {
                    (Some(from), Some(to)) => from.distance(to).max(0.01),
                    _ => bolt.length,
                };
                let shape = BeamShape::Lightning {
                    spread: (bolt.radius / length).clamp(*STRAY.start(), *STRAY.end()),
                    changes: bolt.changes,
                };
                let mut beam = Beam3d::new(sprite.id, from, to, bolt.width).with_shape(shape);
                beam.layers = layers;
                let color = super::light::linear(bolt.color.truncate()).extend(bolt.color.w);
                beam.set_value("tint", color);
                tree.insert(bone, beam);
            }
            What::Chunks {
                model,
                emitter,
                is_on,
                bursts,
            } => {
                let pieces = effects.pieces.get().and_then(|pieces| pieces.get(model));
                let parts = pieces
                    .and_then(|piece| piece.model.meshes.iter().find_map(|parts| parts.first()));
                let Some((mesh, material)) = parts else {
                    continue;
                };
                let mut particles = Particles::new(emitter.clone());
                particles.set_emitting(*is_on && !bursts);
                let instance = plain(*mesh, *material, 1.0);
                tree.insert(bone, Particles3d::new(particles, instance));
                attached.bursts.extend(bursts.then_some(bone));
            }
        }
        attached.bones.push(bone);
    }
    if !Tiers::read(tree).has_sprites {
        attached.show(tree, false);
    }
    tree.insert(node, attached);
    if is_new {
        tree.on(node, |tree, node, moment: &AnimationMoment| {
            let which = moment
                .name
                .strip_prefix(BURST)
                .and_then(|number| number.parse().ok());
            if let Some(which) = which {
                burst(tree, node, Some(which));
            }
        });
    }
}

/// Let a fire shine on what is around it.
fn light_fire(tree: &mut Tree, bone: NodeId, fire: &Fire) -> NodeId {
    let place = siloxide::asset::Transform::at(Vec3::Y * fire.up);
    let node = tree.spawn_3d(bone, "fire light", place);
    let shape = LightKind::Omni {
        position: Vec3::ZERO,
        range: fire.range,
        decay: 1.6,
        size: 0.0,
    };
    let light = Light {
        kind: shape,
        specular: 0.0,
        ..Light::omni(Vec3::ZERO, fire.range, linear(fire.color), FIRE_ENERGY)
    };
    tree.insert(node, Light3d(light));
    tree.insert(
        node,
        LampWeight {
            kind: LampKind::Effect,
            ..LampWeight::default()
        },
    );
    tree.insert(node, Flicker3d::new(FLICKER.0, FLICKER.1));
    node
}

fn detach(tree: &mut Tree, node: NodeId) {
    let Some(Attached { bones, nodes, .. }) = tree.get_mut::<Attached>(node).map(std::mem::take)
    else {
        return;
    };
    for bone in bones {
        tree.remove::<Particles3d>(bone);
        tree.remove::<Band3d>(bone);
        tree.remove::<Mesh3d>(bone);
        tree.remove::<Beam3d>(bone);
    }
    for own in nodes {
        tree.free(own);
    }
}

fn largest(emitter: &Emitter) -> f32 {
    let axes = emitter.scale_axes.iter().flatten();
    let points = axes.flat_map(|curve| curve.points().iter().map(|point| point.value));
    points.fold(0.0, f32::max)
}

/// Let the bursts of a model go off: one of them, counted from 0 and round again, or all. Returns how many did.
pub fn burst(tree: &mut Tree, node: NodeId, which: Option<usize>) -> usize {
    let Some(attached) = tree.get::<Attached>(node) else {
        return 0;
    };
    let all = &attached.bursts;
    let bursts: Vec<NodeId> = match which {
        Some(_) if all.is_empty() => Vec::new(),
        Some(which) => vec![all[which % all.len()]],
        None => all.clone(),
    };
    for bone in &bursts {
        if let Some(Particles3d { particles, .. }) = tree.get_mut(*bone) {
            particles.restart();
            particles.set_emitting(true);
        }
    }
    bursts.len()
}

/// Let what `default` does to lamps, surfaces and emitters go on beside a clip that says nothing about them.
pub fn play_rest(rig: &mut Rig, model: &AreaModel) {
    let wanted = model
        .rest
        .goes_with(rig.player.current().map(|clip| clip.name.as_str()));
    let is_there = rig.player.layers().any(|layer| layer == REST);
    if wanted && !is_there {
        // The clip was put into the model beside the others.
        _ = rig.player.set_looping(REST, LoopMode::Loop);
        let at_once = siloxide::asset::Play {
            fade: 0.0,
            ..Default::default()
        };
        _ = rig.player.layer(REST).play_with(REST, at_once);
    } else if !wanted && is_there {
        rig.player.remove_layer(REST);
    }
}
