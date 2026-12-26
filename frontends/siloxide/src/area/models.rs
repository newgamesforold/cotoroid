// SPDX-License-Identifier: GPL-3.0-or-later
//! The converted models of the asset cache, read on other threads when something needs them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use siloxide::asset::{ImageData, Job, Loader, Moment, RayMesh};
use siloxide::prelude::*;
use siloxide::render::RenderError;
use siloxide::world::{LoadedModel, ModelError, ModelFile, SharedPicture};

use super::materials::{Materials, is_glow, is_light_mapped, notes};

/// A lamp of a model, as its author set it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Lamp {
    pub color: [f32; 3],
    pub radius: f32,
    pub multiplier: f32,
    pub priority: i32,
    pub ambient_only: bool,
    pub dynamic_type: i32,
    pub affect_dynamic: serde_json::Value,
    pub shadow: serde_json::Value,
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
        }
    }
}

impl Lamp {
    /// Whether it lights what moves, and not only the rooms.
    #[must_use]
    pub fn lights_actors(&self) -> bool {
        self.dynamic_type != 0 || is_set(&self.affect_dynamic)
    }
}

/// The converter writes some switches as numbers and some as true and false.
fn is_set(value: &serde_json::Value) -> bool {
    value
        .as_bool()
        .unwrap_or_else(|| value.as_f64().is_some_and(|number| number != 0.0))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ClipNotes {
    transition: Option<f32>,
    /// What happens in it, such as a foot that lands, and when.
    events: Vec<(f32, String)>,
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
    /// The node of each solid mesh, and the mesh itself: what the camera must stay out of.
    pub walls: Vec<(usize, Arc<RayMesh>)>,
    /// The pictures of its solid surfaces, by their places among its textures: what another set of clothes replaces.
    pub cloth: Vec<usize>,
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
    walls: Vec<(usize, Arc<RayMesh>)>,
    cloth: Vec<usize>,
}

/// Read a model and work out everything that does not need the GPU.
fn prepare(path: &Path) -> Result<Prepared, ModelError> {
    let mut file = ModelFile::open(path)?;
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
    for clip in &mut file.model.clips {
        let notes: ClipNotes = notes(clip.extras.as_deref());
        if !notes.events.is_empty() {
            let moments = notes.events.into_iter();
            Arc::make_mut(clip).moments = moments
                .map(|(time, name)| Moment::new(time, name))
                .collect();
        }
    }
    let model = &file.model;
    let transitions = model.clips.iter().filter_map(|clip| {
        let notes: ClipNotes = notes(clip.extras.as_deref());
        Some((
            clip.name.clone(),
            notes.transition.filter(|seconds| seconds.is_finite())?,
        ))
    });
    let lamps = model.nodes.iter().filter_map(|node| {
        let lamp = notes::<NodeNotes>(node.extras.as_deref()).light?;
        (lamp.radius > 0.0).then(|| (node.name.clone(), lamp))
    });
    let solid = |material: Option<usize>| {
        !material
            .and_then(|index| model.materials.get(index))
            .is_some_and(is_glow)
    };
    let walls = model
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| Some((index, node.mesh?)));
    let walls = walls.flat_map(|(index, mesh)| {
        let parts = model.meshes[mesh]
            .primitives
            .iter()
            .filter(|part| solid(part.material));
        parts.map(move |part| (index, Arc::new(RayMesh::new(Arc::clone(&part.mesh)))))
    });
    let prepared = (
        notes::<ModelNotes>(model.extras.as_deref())
            .fogged
            .unwrap_or(true),
        transitions.collect(),
        lamps.collect(),
        model.materials.iter().any(is_light_mapped),
        walls.collect(),
    );
    let (fogged, transitions, lamps, light_mapped, walls) = prepared;
    Ok(Prepared {
        file,
        fogged,
        transitions,
        lamps,
        light_mapped,
        walls,
        cloth,
    })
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

    /// Get a picture for [`World3dTree::change_picture`], or begin to read it.
    pub fn ask_picture(&mut self, tree: &mut Tree, path: &Path) -> AskedPicture {
        if !self.pictures.contains_key(path) {
            let own = path.to_owned();
            let job = self.loader.spawn(0, move |_| read_picture(&own));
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
                upload(tree, &self.materials, read).map_err(|error| error.to_string())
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
    pub fn forget_unused(&mut self) {
        self.pictures.clear();
        self.states.retain(|_, state| match state {
            State::Ready(model) => {
                Arc::strong_count(model) > 1 || Arc::strong_count(&model.model) > 1
            }
            State::Loading(_) | State::Missing => true,
        });
    }
}

fn upload(tree: &mut Tree, materials: &Materials, read: Prepared) -> Result<AreaModel, ModelError> {
    let model = read.file.upload(tree, |material, textures| {
        materials.make(material, textures, read.fogged)
    })?;
    Ok(AreaModel {
        model,
        transitions: read.transitions,
        lamps: read.lamps,
        light_mapped: read.light_mapped,
        walls: read.walls,
        cloth: read.cloth,
    })
}
