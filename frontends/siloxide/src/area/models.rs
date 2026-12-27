// SPDX-License-Identifier: GPL-3.0-or-later
//! The converted models of the asset cache, read on other threads when something needs them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cotoroid_assets::dds::{Dds, level_dims};
use serde::{Deserialize, Deserializer};
use siloxide::asset::{
    ImageData, ImageSource, Job, Loader, Model, ModelMaterial, Primitive, RayMesh, Swing, Transform,
};
use siloxide::prelude::*;
use siloxide::render::RenderError;
use siloxide::world::{LightMap3d, LoadedModel, ModelError, ModelFile, SharedPicture};

use super::dangly;
use super::materials::{Extra, Materials, Ready, is_glow, is_light_mapped, notes};
use super::relief;
use super::room_light::{BakedLight, readable};
use super::sprites::{self, Effects, Sprites};
use super::surfaces::{self, Around, Own, Seen};
use super::tracks::{Changed, Parts, Rest};

/// A lamp of a model, as its author set it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Lamp {
    pub color: [f32; 3],
    pub radius: f32,
    pub multiplier: f32,
    pub priority: i32,
    #[serde(deserialize_with = "switch")]
    pub ambient_only: bool,
    pub dynamic_type: i32,
    pub affect_dynamic: serde_json::Value,
    pub shadow: serde_json::Value,
    /// From how far one sees its flare, and with which pictures.
    pub flare_radius: f32,
    pub flare_textures: Vec<String>,
    pub flare_sizes: Option<Vec<f32>>,
    pub flare_positions: Option<Vec<f32>>,
}

impl Default for Lamp {
    fn default() -> Self {
        Self {
            color: [0.0; 3],
            radius: 0.0,
            multiplier: 1.0,
            priority: 5,
            ambient_only: false,
            dynamic_type: 0,
            affect_dynamic: serde_json::Value::Null,
            shadow: serde_json::Value::Null,
            flare_radius: 0.0,
            flare_textures: Vec::new(),
            flare_sizes: None,
            flare_positions: None,
        }
    }
}

impl Lamp {
    /// Whether the original lets it throw shadows.
    #[must_use]
    pub fn has_shadow(&self) -> bool {
        is_set(&self.shadow)
    }

    /// Whether it lights what moves, and not only the rooms.
    #[must_use]
    pub fn lights_actors(&self) -> bool {
        self.dynamic_type != 0 || is_set(&self.affect_dynamic)
    }
}

/// The converter writes some switches as numbers and some as true and false.
pub fn is_set(value: &serde_json::Value) -> bool {
    value
        .as_bool()
        .unwrap_or_else(|| value.as_f64().is_some_and(|number| number != 0.0))
}

fn switch<'a, D: Deserializer<'a>>(from: D) -> Result<bool, D::Error> {
    serde_json::Value::deserialize(from).map(|value| is_set(&value))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct NodeNotes {
    light: Option<Lamp>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ModelNotes {
    fogged: Option<bool>,
}

/// A model that is ready to be shown, with what the engine does not keep track of.
#[derive(Debug)]
pub struct AreaModel {
    pub model: Arc<LoadedModel>,
    /// How long it takes to blend into each clip, in seconds.
    transitions: BTreeMap<String, f32>,
    /// The nodes with a lamp.
    pub lamps: Vec<(String, Lamp)>,
    /// Whether it has surfaces with a light map.
    pub light_mapped: bool,
    /// Its solid meshes: what the camera must stay out of.
    pub walls: Vec<Wall>,
    /// The pictures of its solid surfaces, by their places among its textures: what another set of clothes replaces.
    pub cloth: Vec<usize>,
    /// The one of them that most of its meshes show, such as the face of a head.
    pub main_picture: Option<usize>,
    /// What its emitters show.
    pub effects: Effects,
    /// The pictures of its surfaces that are not among its textures.
    _ready: Vec<Ready>,
    /// How each of its meshes glows and moves its picture, by the place of its node.
    pub own: BTreeMap<usize, Own>,
    /// How each of its loose meshes swings, by the place of its node.
    swings: BTreeMap<usize, Swing>,
    /// When what `default` does to its lamps, surfaces and emitters goes on beside another clip.
    pub rest: Rest,
}

/// A solid mesh of a model.
#[derive(Debug, Clone)]
pub struct Wall {
    /// The place of its node.
    pub node: usize,
    pub mesh: Arc<RayMesh>,
    /// The light that was worked out for it.
    pub light: Option<BakedLight>,
}

/// How long to blend into a clip that does not say.
const DEFAULT_BLEND: f32 = 0.15;
const MAX_BLEND: f32 = 2.0;

impl AreaModel {
    /// How long to blend into a clip, in seconds.
    #[must_use]
    pub fn blend_into(&self, clip: &str) -> f32 {
        self.transitions
            .get(clip)
            .map_or(DEFAULT_BLEND, |seconds| seconds.clamp(0.0, MAX_BLEND))
    }

    /// The nodes of its meshes in the scene, each with the place of its node in the model, and the mesh. `node` is a copy of this
    /// model that has just been put there.
    pub fn parts<'a>(&'a self, tree: &Tree, node: NodeId) -> Vec<(NodeId, usize, &'a Primitive)> {
        let model = &self.model.model;
        let nodes = model.nodes.iter().enumerate();
        let meshes = nodes.filter_map(|(index, own)| Some((index, &model.meshes[own.mesh?])));
        let parts =
            meshes.flat_map(|(index, mesh)| mesh.primitives.iter().map(move |part| (index, part)));
        // The engine puts them below the model in this order, before anything else can be there.
        let there = tree.children(node).iter().zip(parts);
        there
            .map(|(node, (index, part))| (*node, index, part))
            .collect()
    }

    /// Put a copy into the scene.
    pub fn spawn(&self, tree: &mut Tree, parent: NodeId, place: Transform) -> NodeId {
        let node = tree.spawn_model(parent, &self.model, place);
        self.dress(tree, node);
        node
    }

    /// Tell a copy that has just been put into the scene how its meshes glow, swing and move their pictures.
    pub fn dress(&self, tree: &mut Tree, node: NodeId) {
        if self.own.is_empty() && self.swings.is_empty() {
            return;
        }
        for (part, index, _) in self.parts(tree, node) {
            let own = self.own.get(&index);
            if let (Some(own), Some(mesh)) = (own, tree.get_mut::<Mesh3d>(part)) {
                mesh.set_value("illum", own.illum);
                mesh.set_value("scroll", own.scroll);
            }
            if let Some(swing) = self.swings.get(&index) {
                dangly::hang(tree, part, swing);
            }
        }
    }

    /// The length of one of its clips in seconds.
    #[must_use]
    pub fn length(&self, clip: &str) -> Option<f32> {
        self.model.player.clip(clip).map(|clip| clip.duration)
    }
}

/// What is worked out about a model before it goes to the GPU.
struct Prepared {
    file: ModelFile,
    fogged: bool,
    transitions: BTreeMap<String, f32>,
    lamps: Vec<(String, Lamp)>,
    light_mapped: bool,
    walls: Vec<Wall>,
    cloth: Vec<usize>,
    main_picture: Option<usize>,
    emitters: sprites::Read,
    rest: Rest,
    extras: Vec<Extra>,
    own: BTreeMap<usize, Own>,
    swings: BTreeMap<usize, Swing>,
}

/// Read a model and work out everything that does not need the GPU.
fn prepare(path: &Path) -> Result<Prepared, ModelError> {
    let mut model = Model::open(path)?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let changed = Changed::read(&model.clips);
    let emitters = sprites::Read::new(&model, &changed, folder);
    let lamps = model.nodes.iter().filter_map(|node| {
        let lamp = notes::<NodeNotes>(node.extras.as_deref()).light?;
        let shines = lamp.radius > 0.0 || lamp.flare_radius > 0.0;
        shines.then(|| (node.name.clone(), lamp))
    });
    let lamps: Vec<(String, Lamp)> = lamps.collect();
    let light_mapped = model.materials.iter().any(is_light_mapped);
    let meshes = model.nodes.iter().filter(|node| node.mesh.is_some());
    let meshes: Vec<String> = meshes.map(|node| node.name.clone()).collect();
    let parts = Parts {
        emitters: &emitters.emitters,
        lamps: &lamps,
        meshes: &meshes,
        light_mapped,
    };
    let rest = changed.write(&mut model.clips, parts);
    let extras = extras(&model, &changed, folder);
    let swings = dangly::loosen(&mut model);
    let own = model.nodes.iter().enumerate();
    let own = own.filter(|(_, node)| node.mesh.is_some());
    let own = own.map(|(index, node)| (index, Own::of(node.extras.as_deref())));
    let own = own.filter(|(_, own)| *own != Own::default()).collect();
    // Light maps are read twice: for the picture, and to know how bright it is where someone stands.
    let light_map = |material: &ModelMaterial| -> Option<(String, bool)> {
        let usage = material
            .occlusion_texture
            .filter(|_| is_light_mapped(material))?;
        match &model.textures.get(usage.texture)?.source {
            ImageSource::File(name) => Some((name.clone(), usage.uv == 0)),
            ImageSource::Embedded(_) => None,
        }
    };
    let light_maps_of: Vec<Option<(String, bool)>> =
        model.materials.iter().map(light_map).collect();
    let mut lights: BTreeMap<String, Option<LightMap3d>> = light_maps_of
        .iter()
        .flatten()
        .map(|(name, _)| (name.clone(), None))
        .collect();
    let mut file = ModelFile::new(model, |name| {
        let bytes = std::fs::read(folder.join(name))?;
        if let Some(light) = lights.get_mut(name) {
            *light = readable(&bytes);
        }
        Ok(bytes)
    })?;
    let solid = file
        .model
        .materials
        .iter()
        .filter(|material| !is_glow(material));
    let mut cloth: Vec<usize> = solid
        .filter_map(|material| Some(material.base_color_texture?.texture))
        .collect();
    cloth.sort_unstable();
    cloth.dedup();
    let main_picture = main_picture(&file.model, &cloth);
    // Light maps are pictures of light, stored as pictures are.
    let light_maps = file
        .model
        .materials
        .iter()
        .filter(|material| is_light_mapped(material));
    let light_maps: Vec<usize> = light_maps
        .filter_map(|material| Some(material.occlusion_texture?.texture))
        .collect();
    for index in light_maps {
        if let Some(slot) = file.images.get_mut(index) {
            *slot = slot.take().map(|image| image.with_srgb(true));
        }
    }
    let model = &file.model;
    let solid = |material: Option<usize>| {
        !material
            .and_then(|index| model.materials.get(index))
            .is_some_and(is_glow)
    };
    let mut walls = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let parts = node.mesh.map(|mesh| &model.meshes[mesh].primitives);
        for part in parts.into_iter().flatten() {
            if !solid(part.material) {
                continue;
            }
            let light = part
                .material
                .and_then(|material| light_maps_of.get(material)?.as_ref());
            let light = light.and_then(|(name, on_first)| {
                let map = lights.get(name)?.clone()?;
                Some(BakedLight {
                    map,
                    on_first: *on_first,
                })
            });
            walls.push(Wall {
                node: index,
                mesh: Arc::new(RayMesh::new(Arc::clone(&part.mesh))),
                light,
            });
        }
    }
    let fogged = notes::<ModelNotes>(model.extras.as_deref()).fogged;
    Ok(Prepared {
        fogged: fogged.unwrap_or(true),
        file,
        transitions: changed.transitions,
        lamps,
        light_mapped,
        walls,
        cloth,
        main_picture,
        emitters,
        rest,
        extras,
        own,
        swings,
    })
}

/// What the surfaces of a model are made of, with the pictures that only they need.
fn extras(model: &Model, changed: &Changed, folder: &Path) -> Vec<Extra> {
    let look = |material: &ModelMaterial| {
        let texture = material.base_color_texture?.texture;
        let ImageSource::File(name) = &model.textures.get(texture)?.source else {
            return None;
        };
        let bytes = std::fs::read(folder.join(name)).ok()?;
        let (width, height, pixels) = small(&bytes)?;
        Some(Seen::of(width as usize, height as usize, &pixels))
    };
    let mut pictures: BTreeMap<PathBuf, Option<ImageData>> = BTreeMap::new();
    let mut picture = |name: &str| {
        let path = folder.join(name);
        let own = pictures.entry(path);
        own.or_insert_with_key(|path| read_picture(path)).clone()
    };
    let features = surfaces::of_model(model, changed, look);
    let extras = features.into_iter().map(|features| {
        let around = match &features.around {
            Some(Around::Cube(name) | Around::Ball(name)) => picture(name),
            Some(Around::Sky) | None => None,
        };
        let relief = features.relief.as_ref().and_then(|relief| {
            if !relief.is_height {
                return Some(picture(&relief.file)?.with_srgb(false));
            }
            let bytes = std::fs::read(folder.join(&relief.file)).ok()?;
            let dds = Dds::read(&bytes).ok()?;
            let pixels = dds.decode_rgba8(0, 0)?;
            relief::from_heights([dds.width, dds.height], &pixels, relief.scale).ok()
        });
        Extra {
            features,
            around,
            relief,
        }
    });
    extras.collect()
}

/// A picture of a cache file made small, as red, green, blue and alpha.
pub fn small(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let dds = Dds::read(bytes).ok()?;
    let size = |level| level_dims(dds.width, dds.height, level);
    // A small one tells as much as the largest.
    let levels = (0..dds.mips()).take_while(|level| {
        let (width, height) = size(*level);
        *level == 0 || width.min(height) >= 64
    });
    let level = levels.last()?;
    let (width, height) = size(level);
    Some((width, height, dds.decode_rgba8(0, level)?))
}

fn read_picture(path: &Path) -> Option<ImageData> {
    let read = std::fs::read(path).map_err(|error| error.to_string());
    let picture =
        read.and_then(|bytes| ImageData::decode(&bytes).map_err(|error| error.to_string()));
    picture
        .inspect_err(|error| log::warn!("could not read {}: {error}", path.display()))
        .ok()
        .map(|picture| picture.with_srgb(true))
}

enum PictureState {
    Loading(Job<Option<ImageData>>),
    Ready(SharedPicture),
    Missing,
}

/// The one of some pictures that most meshes of a model show.
fn main_picture(model: &Model, among: &[usize]) -> Option<usize> {
    let meshes = model.nodes.iter().filter_map(|node| node.mesh);
    let parts = meshes.flat_map(|mesh| &model.meshes[mesh].primitives);
    let shown: Vec<usize> = parts
        .filter_map(|part| {
            let material = model.materials.get(part.material?)?;
            Some(material.base_color_texture?.texture)
        })
        .collect();
    let often = |picture: usize| shown.iter().filter(|own| **own == picture).count();
    // The first of those that are shown as often.
    let all = among.iter().rev().copied();
    all.max_by_key(|picture| often(*picture))
}

/// What asking for a picture gives.
#[derive(Debug, Clone)]
pub enum AskedPicture {
    Wait,
    Here(SharedPicture),
    Never,
}

/// How much of a frame may go into bringing models to the GPU while the game goes on.
const UPLOAD_TIME: Duration = Duration::from_millis(3);

enum State {
    Loading(Job<Result<Prepared, ModelError>>),
    Ready(Arc<AreaModel>),
    /// The cache has no such model, or it cannot be read.
    Missing,
}

/// What asking for a model gives.
#[derive(Debug, Clone)]
pub enum Asked {
    /// It is still being read. Ask again in the next frame.
    Wait,
    Here(Arc<AreaModel>),
    /// There is none.
    Never,
}

/// All models that something has asked for.
pub struct Models {
    paths: BTreeMap<String, PathBuf>,
    states: BTreeMap<String, State>,
    pictures: BTreeMap<PathBuf, PictureState>,
    materials: Materials,
    sprites: Sprites,
    loader: Loader,
    /// What is left of this frame for the GPU. Nothing is shown while an area loads, so it may take as long as it does then.
    time: Duration,
}

impl std::fmt::Debug for Models {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Models")
            .field("asked", &self.states.len())
            .finish_non_exhaustive()
    }
}

impl Models {
    /// `paths` has the file of each model of the asset cache.
    pub fn new(paths: BTreeMap<String, PathBuf>) -> Result<Self, RenderError> {
        Ok(Self {
            paths,
            states: BTreeMap::new(),
            pictures: BTreeMap::new(),
            materials: Materials::new()?,
            sprites: Sprites::new()?,
            loader: Loader::new(),
            time: Duration::MAX,
        })
    }

    /// Whether the asset cache has a model.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.paths.contains_key(&name.to_ascii_lowercase())
    }

    /// A frame begins. While the game goes on, models that have been read come one by one, so that no frame is long.
    pub fn begin_frame(&mut self, is_playing: bool) {
        self.time = if is_playing {
            UPLOAD_TIME
        } else {
            Duration::MAX
        };
    }

    /// Read a picture on another thread.
    pub fn read(&self, path: &Path) -> Job<Option<ImageData>> {
        let own = path.to_owned();
        self.loader.spawn(0, move |_| read_picture(&own))
    }

    /// Get a picture for [`World3dTree::change_picture`], or begin to read it.
    pub fn ask_picture(&mut self, tree: &mut Tree, path: &Path) -> AskedPicture {
        if !self.pictures.contains_key(path) {
            let job = self.read(path);
            self.pictures
                .insert(path.to_owned(), PictureState::Loading(job));
        }
        let Some(state) = self.pictures.get_mut(path) else {
            return AskedPicture::Never;
        };
        if let PictureState::Loading(job) = state {
            if self.time.is_zero() {
                return AskedPicture::Wait;
            }
            let Some(result) = job.poll() else {
                return AskedPicture::Wait;
            };
            let shown = result
                .ok()
                .flatten()
                .and_then(|image| tree.share_picture(&image).ok());
            *state = shown.map_or(PictureState::Missing, PictureState::Ready);
        }
        match state {
            PictureState::Ready(picture) => AskedPicture::Here(picture.clone()),
            PictureState::Missing | PictureState::Loading(_) => AskedPicture::Never,
        }
    }

    /// Get a model, or begin to read it.
    pub fn ask(&mut self, tree: &mut Tree, name: &str) -> Asked {
        let asked = self.ask_alone(tree, name);
        let Asked::Here(model) = &asked else {
            return asked;
        };
        // Its emitters may throw pieces of other models. Those have to be there first.
        let wanted: Vec<String> = model.effects.wanted().map(str::to_owned).collect();
        if wanted.is_empty() {
            return asked;
        }
        let mut pieces = BTreeMap::new();
        for piece in wanted {
            match self.ask_alone(tree, &piece) {
                Asked::Wait => return Asked::Wait,
                Asked::Here(own) => _ = pieces.insert(piece, own),
                Asked::Never => {}
            }
        }
        model.effects.set_pieces(pieces);
        asked
    }

    fn ask_alone(&mut self, tree: &mut Tree, name: &str) -> Asked {
        let name = name.to_ascii_lowercase();
        if !self.states.contains_key(&name) {
            let state = match self.paths.get(&name).cloned() {
                Some(path) => State::Loading(self.loader.spawn(0, move |_| prepare(&path))),
                None => {
                    log::debug!("the asset cache has no model {name}");
                    State::Missing
                }
            };
            self.states.insert(name.clone(), state);
        }
        let Some(state) = self.states.get_mut(&name) else {
            return Asked::Never;
        };
        if let State::Loading(job) = state {
            if self.time.is_zero() {
                return Asked::Wait;
            }
            let Some(result) = job.poll() else {
                return Asked::Wait;
            };
            let begin = Instant::now();
            let result = result.map_err(|error| error.to_string());
            let result = result.and_then(|read| read.map_err(|error| error.to_string()));
            let shown = result.and_then(|read| {
                upload(tree, &mut self.materials, &mut self.sprites, read)
                    .map_err(|error| error.to_string())
            });
            *state = shown.map_or_else(
                |error| {
                    log::warn!("could not load the model {name}: {error}");
                    State::Missing
                },
                |model| State::Ready(Arc::new(model)),
            );
            self.time = self.time.saturating_sub(begin.elapsed());
        }
        match state {
            State::Ready(model) => Asked::Here(Arc::clone(model)),
            State::Missing | State::Loading(_) => Asked::Never,
        }
    }

    /// How many models are still being read.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.states
            .values()
            .filter(|state| matches!(state, State::Loading(_)))
            .count()
    }

    /// Let go of the models that nothing shows any more, and of all pictures: those who wear one keep it.
    pub fn forget_unused(&mut self, tree: &mut Tree) {
        self.pictures.clear();
        let is_used = |state: &State| match state {
            State::Ready(model) => {
                Arc::strong_count(model) > 1 || Arc::strong_count(&model.model) > 1
            }
            State::Loading(_) | State::Missing => true,
        };
        let unused = self.states.extract_if(.., |_, state| !is_used(state));
        let unused: Vec<State> = unused.map(|(_, state)| state).collect();
        let renderer = match tree.renderer() {
            Ok(renderer) => renderer,
            Err(error) => {
                log::warn!("could not clean up after an area: {error}");
                return;
            }
        };
        for state in &unused {
            if let State::Ready(model) = state {
                model.effects.free(renderer);
            }
        }
        drop(unused);
        self.sprites.forget_unused(renderer);
    }
}

fn upload(
    tree: &mut Tree,
    materials: &mut Materials,
    sprites: &mut Sprites,
    read: Prepared,
) -> Result<AreaModel, BoxError> {
    let ready = read
        .extras
        .into_iter()
        .map(|extra| materials.bring(tree, extra));
    let ready: Vec<Ready> = ready.collect::<Result<_, _>>()?;
    // The engine asks for the materials in the model's order.
    let (mut next, none) = (ready.iter(), Ready::default());
    let model = read.file.upload(tree, |material, textures| {
        materials.make(
            material,
            textures,
            next.next().unwrap_or(&none),
            read.fogged,
        )
    })?;
    Ok(AreaModel {
        model,
        transitions: read.transitions,
        lamps: read.lamps,
        light_mapped: read.light_mapped,
        walls: read.walls,
        cloth: read.cloth,
        main_picture: read.main_picture,
        effects: sprites.upload(tree, read.emitters)?,
        rest: read.rest,
        _ready: ready,
        own: read.own,
        swings: read.swings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lamp_is_read_as_the_converter_writes_it() {
        let read = |ambient_only: &str| {
            let text = format!(
                r#"{{"kotor":{{"light":{{"radius":7.0,"ambient_only":{ambient_only},"shadow":1}}}}}}"#
            );
            notes::<NodeNotes>(Some(&text)).light.expect("it is there")
        };
        for (written, ambient_only) in [("0", false), ("1", true), ("true", true)] {
            let lamp = read(written);
            assert_eq!(lamp.ambient_only, ambient_only, "{written}");
            assert!(lamp.has_shadow() && lamp.radius == 7.0);
        }
    }
}
