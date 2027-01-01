// SPDX-License-Identifier: GPL-3.0-or-later
//! The converted models of the asset cache, read on other threads when something needs them.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cotoroid_assets::dds::{Dds, level_dims};
use serde::{Deserialize, Deserializer};
use siloxide::asset::{
    FlatOrder, ImageData, ImageSource, Job, Loader, Model, ModelMaterial, Primitive, Transform,
};
use siloxide::prelude::*;
use siloxide::render::RenderError;
use siloxide::world::{
    Asked as Brought, LightMap3d, LoadedModel, ModelError, ModelFile, Models as Store,
    PartMaterial, SharedMaterial, SharedPicture, Walls3d,
};

use super::dangly::{self, Loose};
use super::materials::{self, Extra, is_glow, is_light_mapped, notes};
use super::orbit::GLOW;
use super::relief;
use super::ripples::{self, Field};
use super::room_light::readable;
use super::sprites::{self, Effects, Sprites};
use super::surfaces::{self, Around, Kind, Own, Seen};
use super::tracks::{Changed, Parts, Rest};
use crate::files;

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

/// Two flat meshes of a model that are no further apart than this are in one plane, in metres, such as a rug that a room has at just
/// the height of its floor. Nothing says which of them is seen, so they would flicker. The later one in the file belongs on top.
const FLAT: f32 = 0.0005;

/// A model that is ready to be shown, with what is known about it.
#[derive(Debug)]
pub struct AreaModel {
    /// The converted file.
    pub file: PathBuf,
    pub model: Arc<LoadedModel>,
    notes: Arc<Notes>,
    /// What its emitters show.
    pub effects: Effects,
}

impl Deref for AreaModel {
    type Target = Notes;

    fn deref(&self) -> &Notes {
        &self.notes
    }
}

/// What is worked out about a model beside what the engine brings to the GPU. The engine keeps it with the model.
#[derive(Debug)]
pub struct Notes {
    /// How long it takes to blend into each clip, in seconds.
    transitions: BTreeMap<String, f32>,
    /// The nodes with a lamp.
    pub lamps: Vec<(String, Lamp)>,
    /// Whether it has surfaces with a light map.
    pub light_mapped: bool,
    /// The baked light on its solid meshes, by the place of the node and that of the part in the node's mesh.
    light_on: BTreeMap<(usize, usize), LightMap3d>,
    /// The pictures of its solid surfaces, by their places among its textures: what another set of clothes replaces.
    pub cloth: Vec<usize>,
    /// The one of them that most of its meshes show, such as the face of a head.
    pub main_picture: Option<usize>,
    /// Its emitters, until they are on the GPU. Their pictures need not stay any longer.
    emitters: Mutex<sprites::Read>,
    /// How each of its meshes glows and moves its picture, by the place of its node.
    pub own: BTreeMap<usize, Own>,
    /// How each of its loose meshes swings, by the place of its node.
    swings: BTreeMap<usize, Loose>,
    /// The places of its materials that a shot ripples.
    fields: BTreeSet<usize>,
    /// When what `default` does to its lamps, surfaces and emitters goes on beside another clip.
    pub rest: Rest,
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
    /// model, or a body that has become one: a head, a shadow and whatever else it had on it come before its parts then.
    pub fn parts<'a>(&'a self, tree: &Tree, node: NodeId) -> Vec<(NodeId, usize, &'a Primitive)> {
        let model = &self.model.model;
        let nodes = model.nodes.iter().enumerate();
        let meshes = nodes.filter_map(|(index, own)| Some((index, own.mesh?)));
        let parts = meshes.flat_map(|(index, mesh)| {
            let ids = self.model.meshes[mesh].iter().map(|(id, _)| *id);
            let own = model.meshes[mesh].primitives.iter();
            ids.zip(own).map(move |(id, part)| (index, id, part))
        });
        // The engine puts them below the model in this order.
        let mut there = tree.children(node);
        let mut found = Vec::new();
        for (index, id, part) in parts {
            let is_it = |child: &NodeId| {
                let mesh = tree.get::<Mesh3d>(*child);
                mesh.is_some_and(|mesh| mesh.instance.mesh == id)
            };
            if let Some(place) = there.iter().position(is_it) {
                found.push((there[place], index, part));
                there = &there[place + 1..];
            }
        }
        found
    }

    /// Put a copy into the scene.
    pub fn spawn(&self, tree: &mut Tree, parent: NodeId, place: Transform) -> NodeId {
        let node = tree.spawn_model(parent, &self.model, place);
        self.dress(tree, node);
        node
    }

    /// Tell a copy that has just been put into the scene how its meshes glow, swing and move their pictures.
    pub fn dress(&self, tree: &mut Tree, node: NodeId) {
        self.tell_looks(tree, node);
        if self.swings.is_empty() && self.fields.is_empty() {
            return;
        }
        for (part, index, primitive) in self.parts(tree, node) {
            if primitive
                .material
                .is_some_and(|one| self.fields.contains(&one))
            {
                let points = primitive
                    .mesh
                    .positions
                    .iter()
                    .map(|point| Vec3::from(*point));
                if let Some(around) = siloxide::asset::Aabb::around(points) {
                    tree.insert(part, Field(around));
                }
            }
            if let Some(swing) = self.swings.get(&index) {
                dangly::hang(tree, part, swing);
            }
        }
    }

    /// Tell a copy only how its meshes glow and move their pictures, such as someone in a view of their own, where nothing swings.
    pub fn tell_looks(&self, tree: &mut Tree, node: NodeId) {
        if self.own.is_empty() {
            return;
        }
        for (part, index, _) in self.parts(tree, node) {
            let own = self.own.get(&index);
            if let (Some(own), Some(mesh)) = (own, tree.get_mut::<Mesh3d>(part)) {
                mesh.set_value("illum", own.illum);
                mesh.set_value("scroll", own.scroll);
                if own.is_unseen {
                    // A clip that keys its alpha shows it, and the engine puts this back afterwards.
                    mesh.instance.transparency = 1.0;
                }
            }
        }
    }

    /// Let rays that share a bit with `mask` meet the solid meshes of a copy that is in the scene, and tell them the light that is
    /// baked on these.
    pub fn stand(&self, tree: &mut Tree, node: NodeId, mask: u32) {
        let own = tree.get::<Walls3d>(node).map_or(0, |walls| walls.mask);
        if own == mask {
            return;
        }
        tree.insert(node, Walls3d { mask });
        if self.light_on.is_empty() {
            return;
        }
        let mut before = None;
        let mut number = 0;
        for (part, index, _) in self.parts(tree, node) {
            number = if before == Some(index) { number + 1 } else { 0 };
            before = Some(index);
            if let Some(light) = self.light_on.get(&(index, number)) {
                tree.insert(part, light.clone());
            }
        }
    }

    /// The length of one of its clips in seconds.
    #[must_use]
    pub fn length(&self, clip: &str) -> Option<f32> {
        self.model.player.clip(clip).map(|clip| clip.duration)
    }
}

/// Read a model and work out everything that does not need the GPU.
fn prepare(path: &Path) -> Result<ModelFile, ModelError> {
    let mut model = files::model(path)?;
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
        let bytes = files::read(&folder.join(name))?;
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
    let mut light_on = BTreeMap::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let parts = node.mesh.map(|mesh| &model.meshes[mesh].primitives);
        for (number, part) in parts.into_iter().flatten().enumerate() {
            let light = part
                .material
                .filter(|material| !model.materials.get(*material).is_some_and(is_glow))
                .and_then(|material| light_maps_of.get(material)?.as_ref());
            let light = light.and_then(|(name, on_first)| {
                Some(LightMap3d {
                    on_first: *on_first,
                    ..lights.get(name)?.clone()?
                })
            });
            if let Some(light) = light {
                light_on.insert((index, number), light);
            }
        }
    }
    let fogged = notes::<ModelNotes>(model.extras.as_deref()).fogged;
    let file = file
        .with_walls(|part| {
            if part.material().is_some_and(is_glow) {
                GLOW
            } else {
                !GLOW
            }
        })
        .prepare_walls()
        .raise_flat(FLAT, FlatOrder::LaterOnTop);
    let fields = extras.iter().enumerate();
    let fields = fields.filter(|(_, extra)| ripples::is_field(&extra.features));
    let fields = fields.map(|(place, _)| place).collect();
    let file = dressed(file, extras, fogged.unwrap_or(true));
    let notes = Notes {
        transitions: changed.transitions,
        lamps,
        light_mapped,
        light_on,
        cloth,
        main_picture,
        emitters: Mutex::new(emitters),
        rest,
        own,
        swings,
        fields,
    };
    // Those who have the model keep its notes with it.
    Ok(file.with_data(Arc::new(notes)))
}

/// Give a model our materials. Each is made once for all meshes that have it.
fn dressed(file: ModelFile, extras: Vec<Extra>, fogged: bool) -> ModelFile {
    let made = vec![None; extras.len()];
    let made: Mutex<Vec<Option<SharedMaterial>>> = Mutex::new(made);
    file.with_materials(move |tree, part, textures| {
        let place = part.primitive().material;
        let own = place.and_then(|place| Some((place, part.material()?, extras.get(place)?)));
        let Some((place, material, extra)) = own else {
            return Ok(PartMaterial::Usual);
        };
        let mut made = lock(&made);
        let known = match &made[place] {
            Some(known) => known.clone(),
            None => materials::make(tree, material, textures, extra, fogged)?,
        };
        made[place] = Some(known.clone());
        Ok(known.into())
    })
}

/// What a thread that has died left behind is as good as before.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the surfaces of a model are made of, with the pictures that only they need.
fn extras(model: &Model, changed: &Changed, folder: &Path) -> Vec<Extra> {
    let look = |material: &ModelMaterial| {
        let texture = material.base_color_texture?.texture;
        let ImageSource::File(name) = &model.textures.get(texture)?.source else {
            return None;
        };
        let bytes = files::read(&folder.join(name)).ok()?;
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
            let bytes = files::read(&folder.join(&relief.file)).ok()?;
            let dds = Dds::read(&bytes).ok()?;
            let pixels = dds.decode_rgba8(0, 0)?;
            relief::from_heights([dds.width, dds.height], &pixels, relief.scale).ok()
        });
        if features.kind == Kind::Water {
            _ = materials::waves();
        }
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
    let read = files::read(path).map_err(|error| error.to_string());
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

/// The engine's store of models, which is the same for all of our own.
fn store(tree: &mut Tree) -> Option<&mut Store> {
    if tree.resource::<Store>().is_none() {
        tree.insert_resource(Store::new(|name| prepare(Path::new(name))));
    }
    tree.resource_mut::<Store>()
}

enum State {
    /// With the name that the engine knows it by, which is its file.
    Loading(String),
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
                Some(path) => State::Loading(path.to_string_lossy().into_owned()),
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
        if let State::Loading(file) = state {
            if self.time.is_zero() {
                return Asked::Wait;
            }
            let time = self.time;
            let asked = store(tree).map(|store| {
                store.time = time;
                let asked = store.ask(file);
                if !matches!(asked, Brought::Wait) {
                    // From here on it is ours to keep.
                    store.forget(file);
                }
                asked
            });
            let begin = Instant::now();
            let sprites = &mut self.sprites;
            *state = match asked {
                Some(Brought::Wait) => return Asked::Wait,
                Some(Brought::Here(model)) => match complete(tree, sprites, model) {
                    Ok(mut model) => {
                        model.file = PathBuf::from(&*file);
                        State::Ready(Arc::new(model))
                    }
                    Err(error) => {
                        log::warn!("could not load the model {name}: {error}");
                        State::Missing
                    }
                },
                // The engine has said why.
                Some(Brought::Never(_)) | None => State::Missing,
            };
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

    /// Let go of the models that nothing shows any more, and of all pictures: those who wear one keep it. Those that are still being
    /// read are for whoever asked, who is gone with their area. If nobody asked again, the next one would wait for them for ever.
    pub fn forget_unused(&mut self, tree: &mut Tree) {
        self.pictures.clear();
        let is_used = |state: &State| match state {
            State::Ready(model) => {
                Arc::strong_count(model) > 1 || Arc::strong_count(&model.model) > 1
            }
            State::Loading(_) => false,
            State::Missing => true,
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

/// Make what the emitters of a model need that the engine has brought.
fn complete(
    tree: &mut Tree,
    sprites: &mut Sprites,
    model: Arc<LoadedModel>,
) -> Result<AreaModel, BoxError> {
    let notes = model.data::<Arc<Notes>>();
    let notes = Arc::clone(notes.ok_or("nothing is known about it")?);
    let emitters = std::mem::take(&mut *lock(&notes.emitters));
    Ok(AreaModel {
        file: PathBuf::new(),
        notes,
        effects: sprites.upload(tree, emitters)?,
        model,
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
