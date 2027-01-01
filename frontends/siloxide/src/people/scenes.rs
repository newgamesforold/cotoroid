// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes that were staged by an author: people who play a clip of a model that was made for the scene (ADR-0033), as
//! `_update_staged_animation` in `frontends/godot/scripts/module.gd` has them.
//!
//! Such a clip places its actor in the area by itself. It goes on a layer over what the area lets the body do, so that
//! this is back at once when the scene is over. Hands that meet in the scene are brought together also on bodies of
//! another size than the one it was made for (`stunt_reach.gd`).

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cotoroid_assets::convert::StuntVariants;
use cotoroid_frontend::game_files::stunt_file;
use cotoroid_frontend::stunt_pairs::world_stunt_pairs;
use cotoroid_protocol::{EntityId, StagedActorView};
use cotoroid_resources::ResourceManager;
use serde_json::Value;
use siloxide::asset::{
    Clip, GltfError, Job, JobError, Loader, LoopMode, Meeting, Moment, Reach, Skeleton, StandIn,
    Track, TrackValues, Transform,
};
use siloxide::prelude::*;
use siloxide::world::{Meeting3d, Rig};

use crate::area::View;
use crate::area::cast::{Cast, Part};
use crate::files;
use crate::play::Play;

/// The layer that the clips of scenes are on. Lips go above it.
const LAYER: &str = "scene";
const TICKS: f32 = 60.0;
/// How far a clip may be from the core's clock before it is put right, in seconds.
const DRIFT: f32 = 0.034;
const DEFAULT_BLEND: f32 = 0.15;
const MAX_BLEND: f32 = 2.0;

/// Hands that are this close to each other in the scene meet, and those further apart than that have nothing to do with each other, in
/// metres. In between they do so in part.
const MEET: f32 = 0.10;
const PART: f32 = 0.13;
/// A hand is led no further than this from where its own clip has it.
const FARTHEST: f32 = 0.20;
/// How long a hand takes to where it should be, in seconds.
const REACH: f32 = 0.1;
/// The hand that meets another, and the bones that bring it there.
const ARMS: [(&str, [&str; 2]); 2] = [
    ("rhand", ["rbicep_g", "rforearm_g"]),
    ("lhand", ["lbicep_g", "lforearm_g"]),
];

/// A resource of the tree: who is placed by the clip of a scene now, by their index in the stepper. Such a clip counts from
/// the origin of the area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnStage(pub BTreeSet<usize>);

/// The clips of a file, and the body that it has.
#[derive(Debug)]
struct Script {
    skeleton: Arc<Skeleton>,
    clips: Vec<Arc<Clip>>,
}

impl Script {
    fn read(path: &Path) -> Option<Self> {
        let mut model = files::model(path)
            .inspect_err(|error| match error {
                // A head that the scene does not move has no clips of its own.
                GltfError::Read { error, .. } if error.kind() == ErrorKind::NotFound => {}
                _ => log::warn!("could not read {}: {error}", path.display()),
            })
            .ok()?;
        for clip in &mut model.clips {
            let moments = moments(clip);
            Arc::make_mut(clip).moments = moments;
        }
        Some(Self {
            skeleton: Arc::new(Skeleton::new(&model)),
            clips: model.clips,
        })
    }

    fn clip(&self, name: &str) -> Option<&Arc<Clip>> {
        let mut clips = self.clips.iter();
        clips.find(|clip| clip.name.eq_ignore_ascii_case(name))
    }
}

/// What the converter notes about a clip.
fn note(clip: &Clip, name: &str) -> Option<Value> {
    let notes: Value = serde_json::from_str(clip.extras.as_deref()?).ok()?;
    notes.get("kotor")?.get(name).cloned()
}

fn moments(clip: &Clip) -> Vec<Moment> {
    let events: Option<Vec<(f32, String)>> =
        note(clip, "events").and_then(|events| serde_json::from_value(events).ok());
    let events = events.unwrap_or_default().into_iter();
    events.map(|(time, name)| Moment::new(time, name)).collect()
}

fn blend_into(clip: &Clip) -> f32 {
    let seconds = note(clip, "transition").and_then(|seconds| seconds.as_f64());
    seconds.map_or(DEFAULT_BLEND, |seconds| {
        (seconds as f32).clamp(0.0, MAX_BLEND)
    })
}

enum Reading {
    Now(Job<Option<Script>>),
    Done(Option<Arc<Script>>),
}

impl Reading {
    /// What was read. `None` as long as it is being read.
    fn poll(&mut self) -> Option<&Option<Arc<Script>>> {
        if let Self::Now(job) = self {
            let script = job.poll()?;
            self.settle(Some(script));
        }
        match self {
            Self::Done(script) => Some(script),
            Self::Now(_) => None,
        }
    }

    /// Wait until it has been read.
    fn wait(&mut self) {
        if let Self::Now(job) = std::mem::replace(self, Self::Done(None)) {
            self.settle(job.wait());
        }
    }

    fn settle(&mut self, read: Option<Result<Option<Script>, JobError>>) {
        let script = read.and_then(|read| {
            read.inspect_err(|error| log::warn!("the clips of a scene: {error}"))
                .ok()
                .flatten()
        });
        *self = Self::Done(script.map(Arc::new));
    }
}

/// Someone who plays the part of the body that the scene was made for.
fn stand_in(made_for: &Arc<Skeleton>) -> StandIn {
    let hands = ARMS.map(|(hand, [upper, lower])| {
        let mut reach = Reach::new(upper, lower, hand);
        reach.seconds = REACH;
        reach.farthest = FARTHEST;
        reach
    });
    StandIn::new(Arc::clone(made_for), hands)
}

/// Someone who plays the clip of a scene.
#[derive(Debug)]
struct Actor {
    index: usize,
    /// What was put on them: the head and the body.
    nodes: [Option<NodeId>; 2],
    clip: String,
    /// The body that the scene was made for, once it is known.
    made_for: Option<Arc<Skeleton>>,
}

/// The part of an asset cache that has a clip of each scene for each body, once it is open, and which cache that is.
/// It stays from one module to the next, because its list can be long. One thread at a time adds to it.
type Variants = Arc<Mutex<Option<(PathBuf, Option<StuntVariants>)>>>;

/// Which clips are wanted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Wanted {
    /// Those of a scene for a body or a head.
    For { body: String, scene: String },
    /// Those of the model that a scene was made for.
    Original(String),
}

/// All that a scene needs.
#[derive(Default)]
pub struct Scenes {
    loader: Option<Loader>,
    variants: Variants,
    /// What is not read yet is waited for.
    waits: bool,
    /// The content of the present module, for the threads that convert clips.
    content: Option<Arc<ResourceManager>>,
    scripts: BTreeMap<Wanted, Reading>,
    actors: BTreeMap<EntityId, Actor>,
}

impl std::fmt::Debug for Scenes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenes")
            .field("actors", &self.actors)
            .finish_non_exhaustive()
    }
}

/// The file with the clips of a scene for a body or a head, which the asset cache did not have when the module was read. To convert
/// it takes a while, so this belongs on a thread of its own.
fn convert(
    variants: &Variants,
    content: &ResourceManager,
    cache: &Path,
    body: &str,
    scene: &str,
) -> Option<PathBuf> {
    let mut variants = variants.lock().unwrap_or_else(PoisonError::into_inner);
    if variants.as_ref().is_some_and(|(dir, _)| dir != cache) {
        *variants = None;
    }
    let (_, variants) = variants.get_or_insert_with(|| {
        let opened = StuntVariants::open(cache)
            .inspect_err(|error| log::warn!("the clips of scenes: {error}"));
        (cache.to_owned(), opened.ok().flatten())
    });
    variants
        .as_mut()?
        .path(content, body, scene)
        .inspect_err(|error| log::warn!("the clips of {scene} for {body}: {error}"))
        .ok()
        .flatten()
}

impl Scenes {
    /// A module begins: make everything ready that its scenes may need.
    pub fn begin(&mut self, tree: &mut Tree, play: &Play) {
        self.actors.clear();
        self.scripts.clear();
        self.content = None;
        tree.insert_resource(OnStage::default());
        for pair in world_stunt_pairs(&play.stepper.world) {
            let Some((body, scene)) = pair.split_once('|') else {
                continue;
            };
            _ = self.script(play, body, scene);
            _ = self.original(play, scene);
        }
    }

    /// How many clips are still being read or converted.
    pub fn waiting(&mut self) -> usize {
        let all = self.scripts.values_mut();
        all.filter_map(|reading| reading.poll().is_none().then_some(()))
            .count()
    }

    /// The clips of a scene for a body, or nothing as long as they are being read.
    fn script(&mut self, play: &Play, body: &str, scene: &str) -> Option<Arc<Script>> {
        let (body, scene) = (body.to_ascii_lowercase(), scene.to_ascii_lowercase());
        self.read(play, Wanted::For { body, scene })
    }

    /// The model that a scene was made for.
    fn original(&mut self, play: &Play, scene: &str) -> Option<Arc<Script>> {
        self.read(play, Wanted::Original(scene.to_ascii_lowercase()))
    }

    fn read(&mut self, play: &Play, wanted: Wanted) -> Option<Arc<Script>> {
        if !self.scripts.contains_key(&wanted) {
            let reading = self.begin_to_read(play, &wanted);
            self.scripts.insert(wanted.clone(), reading);
        }
        if self.waits
            && let Some(reading @ Reading::Now(_)) = self.scripts.get_mut(&wanted)
        {
            reading.wait();
        }
        self.scripts.get_mut(&wanted)?.poll()?.clone()
    }

    fn begin_to_read(&mut self, play: &Play, wanted: &Wanted) -> Reading {
        let known = match wanted {
            Wanted::For { body, scene } => stunt_file(&play.cache_dir, body, scene)
                .or_else(|| play.models.get(&format!("stunt:{body}:{scene}")).cloned()),
            Wanted::Original(scene) => play.models.get(scene).cloned(),
        };
        let loader = self.loader.get_or_insert_default();
        match (known, wanted) {
            // It need not be a file: the game's own files may stand for it.
            (Some(path), _) => Reading::Now(loader.spawn(1, move |_| Script::read(&path))),
            (None, Wanted::For { body, scene }) => {
                let content = self
                    .content
                    .get_or_insert_with(|| Arc::new(play.audio.manager.share_layers()));
                let (content, variants) = (Arc::clone(content), Arc::clone(&self.variants));
                let cache = play.cache_dir.clone();
                let (body, scene) = (body.clone(), scene.clone());
                Reading::Now(loader.spawn(0, move |_| {
                    let path = convert(&variants, &content, &cache, &body, &scene)?;
                    Script::read(&path)
                }))
            }
            _ => Reading::Done(None),
        }
    }

    pub fn update(&mut self, tree: &mut Tree, node: NodeId, play: &Play) {
        // Nearly everything was read with the module. The rest, such as for someone who came later, is waited for, or they
        // would stand about somewhere else when the scene begins. While a module is read, the loading screen waits.
        self.waits = tree.resource::<View>().is_some_and(|view| view.ready);
        let stepper = &play.stepper;
        let staged = (0..stepper.entity_count()).filter_map(|index| {
            let view = stepper.entity_staged_view(index)?;
            Some((index, view.clone()))
        });
        let staged: Vec<(usize, StagedActorView)> = staged.collect();
        let mut on_stage = BTreeSet::new();
        for (index, view) in &staged {
            if self.act(tree, play, *index, view).is_some() {
                on_stage.insert(*index);
            }
        }
        self.actors.retain(|id, actor| {
            let stays = on_stage.contains(&actor.index);
            // Whoever has been taken away leaves a body that fades where the scene had it, so its clip stays.
            if !stays && stepper.entity_alive(actor.index) {
                leave(tree, actor);
                // The area has left them at the origin for the clip of this frame, which they turn out not to have.
                if stepper.entity_is_staged(actor.index) {
                    put_back(tree, play, *id, actor.index);
                }
            }
            stays
        });
        self.join_hands(tree, node);
        if tree.resource::<OnStage>().map(|own| &own.0) != Some(&on_stage) {
            tree.insert_resource(OnStage(on_stage));
        }
    }

    /// Let someone do what the scene says. `None` if there is no clip for them, or not yet: they do then what they do otherwise.
    fn act(
        &mut self,
        tree: &mut Tree,
        play: &Play,
        index: usize,
        view: &StagedActorView,
    ) -> Option<()> {
        let clip = view.clip.as_deref().filter(|clip| !clip.is_empty())?;
        let member = tree.resource::<Cast>()?.find(view.entity)?.clone();
        let body = member.body?;
        let described = play.stepper.entity_descriptor(index);
        // Made for the body that is shown, which can be that of an armour.
        let shown = play
            .stepper
            .entity_body_model(index)
            .filter(|name| play.models.contains_key(&name.to_ascii_lowercase()))
            .or_else(|| described?.model.clone())?;
        let scene = &view.stunt_model;
        let script = self.script(play, &shown, scene)?;
        let own = Arc::clone(script.clip(clip)?);
        let head = described.and_then(|entity| entity.head.clone());
        let head_clip = head
            .and_then(|name| self.script(play, &name, scene))
            .and_then(|script| script.clip(clip).cloned());
        let name = format!("{scene}/{}/{clip}", shown.to_ascii_lowercase());

        let is_new = !self.actors.contains_key(&view.entity);
        let original = self.original(play, scene);
        let actor = self.actors.entry(view.entity).or_insert(Actor {
            index,
            nodes: [None, None],
            clip: String::new(),
            made_for: None,
        });
        let is_other = actor.clip != name || actor.nodes[1] != Some(body.node);
        // The model that the scene was made for can come later than the clip.
        if (is_other || actor.made_for.is_none())
            && let Some(rig) = tree.get_mut::<Rig>(body.node)
        {
            let there = original.and_then(|own| Some((own.clip(clip)?.clone(), own)));
            let made_for = there.as_ref().map(|(_, own)| Arc::clone(&own.skeleton));
            let is_same = made_for.as_ref().zip(actor.made_for.as_ref());
            if !is_same.is_some_and(|(new, old)| Arc::ptr_eq(new, old)) {
                rig.stand_in = made_for.as_ref().map(stand_in);
            }
            if let (Some((clip, _)), Some(stand_in)) = (there, &mut rig.stand_in) {
                stand_in.replace(&name, clip);
            }
            actor.made_for = made_for;
        }
        actor.clip.clone_from(&name);
        let head = member.head.zip(head_clip);
        let nodes = [head.as_ref().map(|(part, _)| part.node), Some(body.node)];
        for (part, clip) in head.into_iter().chain([(body, own)]) {
            let is_first = !actor.nodes.contains(&Some(part.node));
            drive(tree, &part, &name, &clip, view, is_first);
        }
        // A head that the scene had until now, and has no clip for any more, goes back to what it does otherwise.
        for node in actor.nodes.iter().flatten() {
            if !nodes.contains(&Some(*node))
                && let Some(rig) = tree.get_mut::<Rig>(*node)
            {
                rig.player.remove_layer(LAYER);
            }
        }
        actor.nodes = nodes;
        if is_new && let Some(spatial) = tree.get_mut::<Spatial>(member.holder) {
            // From the next frame on, the area does this.
            spatial.local = Transform::IDENTITY;
        }
        Some(())
    }

    /// Bring the hands together that are together in the scene. Until then each arm does what the clip says.
    fn join_hands(&self, tree: &mut Tree, node: NodeId) {
        let bodies = self.actors.values().filter_map(|actor| {
            let body = actor.nodes[1]?;
            // Without the body that the scene was made for, nobody knows where the hands should be.
            tree.get::<Rig>(body)?.stand_in.is_some().then_some(body)
        });
        let partners: Vec<NodeId> = bodies.collect();
        if let Some(own) = tree.get_mut::<Meeting3d>(node) {
            own.partners = partners;
        } else if !partners.is_empty() {
            let mut meeting = Meeting::default();
            meeting.only_to_meet = true;
            meeting.near = MEET;
            meeting.far = PART;
            meeting.seconds = REACH;
            tree.insert(node, Meeting3d { partners, meeting });
        }
    }
}

fn elapsed(view: &StagedActorView) -> f32 {
    view.elapsed_playback_ticks as f32 / TICKS
}

/// The time in a clip after some seconds.
fn at(elapsed: f32, length: f32, repeats: bool) -> f32 {
    if repeats && length > 0.0 {
        elapsed.rem_euclid(length)
    } else {
        elapsed.min(length)
    }
}

/// A clip under another name, in which every bone that it leaves alone keeps the place, turn and size that it has at a time of the
/// clip before it. Some clips of the games name nobody's place, because nobody moves: they would be at the origin of the area.
fn going_on(clip: &Clip, name: &str, before: Option<(&Clip, f32)>) -> Clip {
    let mut clip = Clip {
        name: name.to_owned(),
        ..clip.clone()
    };
    let Some((before, time)) = before else {
        return clip;
    };
    let mut kept = Vec::new();
    for track in &before.tracks {
        let is_driven = clip.tracks.iter().any(|own| {
            own.target == track.target
                && std::mem::discriminant(&own.values) == std::mem::discriminant(&track.values)
        });
        if is_driven {
            continue;
        }
        let mut now = Transform::IDENTITY;
        track.apply(time, None, &mut now);
        let values = match &track.values {
            TrackValues::Translation(_) => TrackValues::Translation(vec![now.translation]),
            TrackValues::Rotation(_) => TrackValues::Rotation(vec![now.rotation]),
            TrackValues::Scale(_) => TrackValues::Scale(vec![now.scale]),
            TrackValues::Property(..) | TrackValues::Share(..) => continue,
        };
        kept.push(Track {
            target: track.target.clone(),
            times: vec![0.0],
            values,
            step: false,
        });
    }
    clip.tracks.extend(kept);
    clip
}

/// Bring a head or a body to where the scene is.
fn drive(
    tree: &mut Tree,
    part: &Part,
    name: &str,
    clip: &Arc<Clip>,
    view: &StagedActorView,
    is_first: bool,
) {
    let Some(rig) = tree.get_mut::<Rig>(part.node) else {
        return;
    };
    let player = &mut rig.player;
    let is_on = player.layers().any(|layer| layer == LAYER);
    let now = is_on.then(|| player.layer(LAYER)).and_then(|layer| {
        let time = layer.position();
        Some((layer.current()?.name.clone(), time))
    });
    if now.as_ref().is_none_or(|(now, _)| now != name) {
        let before = now.and_then(|(now, time)| Some((Arc::clone(player.clip(&now)?), time)));
        let before = before.as_ref().map(|(clip, time)| (&**clip, *time));
        player.insert(Arc::new(going_on(clip, name, before)));
    }
    let mode = if view.looping {
        LoopMode::Loop
    } else {
        LoopMode::Once
    };
    // It is there now.
    _ = player.set_looping(name, mode);
    if !player.layers().any(|layer| layer == LAYER) {
        // Whatever is above it is made again after it.
        player.remove_layer(super::lips::LAYER);
        player.layer(LAYER).set_release(None);
    }
    let mut layer = player.layer(LAYER);
    // The body below may go faster or slower meanwhile.
    layer.set_own_clock(true);
    let elapsed = elapsed(view);
    let time = at(elapsed, clip.duration, view.looping);
    let is_other = layer.current().is_none_or(|current| current.name != name);
    if is_other {
        // From one clip to the next it goes over, but a scene begins and ends with a cut.
        let how = siloxide::asset::Play {
            fade: if is_first { 0.0 } else { blend_into(clip) },
            ..Default::default()
        };
        _ = layer.play_with(name, how);
    }
    let off = (layer.position() - time).abs();
    let off = if view.looping {
        off.min((clip.duration - off).abs())
    } else {
        off
    };
    let is_over = !view.looping && elapsed >= clip.duration;
    if is_other || is_over || view.paused || off > DRIFT {
        layer.seek(time);
    }
    if is_over || view.paused {
        layer.pause();
    } else {
        layer.resume();
    }
}

/// Put someone where the core has them.
fn put_back(tree: &mut Tree, play: &Play, id: EntityId, index: usize) {
    let Some(holder) = tree
        .resource::<Cast>()
        .and_then(|cast| cast.find(id))
        .map(|member| member.holder)
    else {
        return;
    };
    let yaw = play.stepper.interpolated_yaw(index, 1.0).unwrap_or(0.0) as f32;
    if let Some(spatial) = tree.get_mut::<Spatial>(holder) {
        spatial.local = Transform {
            translation: play.position(index),
            rotation: Quat::from_rotation_y(yaw),
            ..Transform::IDENTITY
        };
    }
}

/// The scene is over for someone. What they do otherwise is back at once.
fn leave(tree: &mut Tree, actor: &Actor) {
    for node in actor.nodes.iter().flatten() {
        if let Some(rig) = tree.get_mut::<Rig>(*node) {
            rig.player.remove_layer(LAYER);
            rig.stand_in = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(target: &str, times: &[f32], values: TrackValues) -> Track {
        Track {
            target: target.to_owned(),
            times: times.to_vec(),
            values,
            step: false,
        }
    }

    fn clip(name: &str, tracks: Vec<Track>) -> Clip {
        Clip {
            name: name.to_owned(),
            duration: 2.0,
            tracks,
            ..Clip::default()
        }
    }

    #[test]
    fn what_a_clip_leaves_alone_stays_where_the_clip_before_had_it() {
        let walk = TrackValues::Translation(vec![Vec3::ZERO, Vec3::X * 4.0]);
        let nod = TrackValues::Rotation(vec![Quat::from_rotation_x(0.3)]);
        let before = clip(
            "one",
            vec![track("root", &[0.0, 2.0], walk), track("neck", &[0.0], nod)],
        );
        let other = TrackValues::Rotation(vec![Quat::IDENTITY]);
        let next = clip("two", vec![track("neck", &[0.0], other.clone())]);

        let held = going_on(&next, "scene/two", Some((&before, 1.0)));
        assert_eq!(held.name, "scene/two");
        assert_eq!(held.tracks.len(), 2);
        assert_eq!(held.tracks[0].values, other, "the clip's own comes first");
        let place = TrackValues::Translation(vec![Vec3::X * 2.0]);
        assert_eq!(held.tracks[1], track("root", &[0.0], place));
        assert_eq!(going_on(&next, "two", None), next);
    }
}
