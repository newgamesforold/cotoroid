// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenes that were staged by an author: people who play a clip of a model that was made for the scene (ADR-0033), as
//! `_update_staged_animation` in `frontends/godot/scripts/module.gd` has them.
//!
//! Such a clip places its actor in the area by itself. It goes on a layer over what the area lets the body do, so that
//! this is back at once when the scene is over. Hands that meet in the scene are brought together also on bodies of
//! another size than the one it was made for (`stunt_reach.gd`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_assets::convert::StuntVariants;
use cotoroid_frontend::stunt_pairs::world_stunt_pairs;
use cotoroid_protocol::{EntityId, StagedActorView};
use serde_json::Value;
use siloxide::asset::{
    Clip, Job, Loader, LoopMode, Model, Moment, Reach, Skeleton, StandIn, Transform,
};
use siloxide::prelude::*;
use siloxide::world::Rig;

use crate::area::cast::{Cast, Part};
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
        let mut model = Model::open(path)
            .inspect_err(|error| log::warn!("could not read {}: {error}", path.display()))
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

/// How much hands meet that are so far apart in the scene.
fn meeting(distance: f32) -> f32 {
    ((PART - distance) / (PART - MEET)).clamp(0.0, 1.0)
}

/// Someone who plays the part of the body that the scene was made for. No hand goes anywhere until it meets another.
fn stand_in(made_for: &Arc<Skeleton>) -> StandIn {
    let hands = ARMS.map(|(hand, [upper, lower])| {
        let mut reach = Reach::new(upper, lower, hand);
        reach.seconds = REACH;
        reach.farthest = FARTHEST;
        reach.weight = 0.0;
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

/// All that a scene needs.
#[derive(Default)]
pub struct Scenes {
    loader: Option<Loader>,
    /// The part of an asset cache that has a clip of each scene for each body, once it is open, and which cache that is.
    /// It stays from one module to the next, because its list can be long.
    variants: Option<(PathBuf, Option<StuntVariants>)>,
    /// The file for each body and scene.
    files: BTreeMap<(String, String), Option<PathBuf>>,
    scripts: BTreeMap<PathBuf, Reading>,
    actors: BTreeMap<EntityId, Actor>,
}

impl std::fmt::Debug for Scenes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenes")
            .field("actors", &self.actors)
            .finish_non_exhaustive()
    }
}

/// The file with the clips of a scene for a body or a head. The first time it can take a moment to convert it.
fn file(
    variants: &mut Option<(PathBuf, Option<StuntVariants>)>,
    play: &Play,
    body: &str,
    scene: &str,
) -> Option<PathBuf> {
    if let Some(path) = play.models.get(&format!("stunt:{body}:{scene}")) {
        return path.is_file().then(|| path.clone());
    }
    if variants
        .as_ref()
        .is_some_and(|(dir, _)| *dir != play.cache_dir)
    {
        *variants = None;
    }
    let (_, variants) = variants.get_or_insert_with(|| {
        let opened = StuntVariants::open(&play.cache_dir)
            .inspect_err(|error| log::warn!("the clips of scenes: {error}"));
        (play.cache_dir.clone(), opened.ok().flatten())
    });
    variants
        .as_mut()?
        .path(&play.audio.manager, body, scene)
        .inspect_err(|error| log::warn!("the clips of {scene} for {body}: {error}"))
        .ok()
        .flatten()
}

impl Scenes {
    /// A module begins: make everything ready that its scenes may need.
    pub fn begin(&mut self, tree: &mut Tree, play: &Play) {
        self.actors.clear();
        self.files.clear();
        self.scripts.clear();
        tree.insert_resource(OnStage::default());
        for pair in world_stunt_pairs(&play.stepper.world) {
            let Some((body, scene)) = pair.split_once('|') else {
                continue;
            };
            _ = self.script(play, body, scene);
            _ = self.original(play, scene);
        }
    }

    /// The clips of a scene for a body, or nothing as long as they are being read.
    fn script(&mut self, play: &Play, body: &str, scene: &str) -> Option<Arc<Script>> {
        let pair = (body.to_ascii_lowercase(), scene.to_ascii_lowercase());
        let path = self
            .files
            .entry(pair)
            .or_insert_with_key(|(body, scene)| file(&mut self.variants, play, body, scene))
            .clone()?;
        self.read(path)
    }

    /// The model that a scene was made for.
    fn original(&mut self, play: &Play, scene: &str) -> Option<Arc<Script>> {
        let path = play.models.get(&scene.to_ascii_lowercase())?.clone();
        self.read(path)
    }

    fn read(&mut self, path: PathBuf) -> Option<Arc<Script>> {
        let loader = self.loader.get_or_insert_default();
        let reading = self.scripts.entry(path).or_insert_with_key(|path| {
            let path = path.clone();
            Reading::Now(loader.spawn(0, move |_| Script::read(&path)))
        });
        if let Reading::Now(job) = reading {
            let result = job.poll()?;
            let script = result
                .inspect_err(|error| log::warn!("the clips of a scene: {error}"))
                .ok()
                .flatten();
            *reading = Reading::Done(script.map(Arc::new));
        }
        match reading {
            Reading::Done(script) => script.clone(),
            Reading::Now(_) => None,
        }
    }

    pub fn update(&mut self, tree: &mut Tree, play: &Play) {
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
        self.actors.retain(|_, actor| {
            let stays = on_stage.contains(&actor.index);
            if !stays {
                leave(tree, actor);
            }
            stays
        });
        self.join_hands(tree);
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
        actor.nodes = nodes;
        if is_new && let Some(spatial) = tree.get_mut::<Spatial>(member.holder) {
            // From the next frame on, the area does this.
            spatial.local = Transform::IDENTITY;
        }
        Some(())
    }

    /// Bring the hands together that are together in the scene.
    fn join_hands(&self, tree: &mut Tree) {
        let bodies = self.actors.iter().filter_map(|(who, actor)| {
            let node = actor.nodes[1]?;
            let stand_in = tree.get::<Rig>(node)?.stand_in.as_ref()?;
            // All of these are counted from the origin of the area.
            let hands = ARMS.map(|(hand, _)| Some(stand_in.goal(hand)?.translation));
            Some((*who, node, hands))
        });
        let bodies: Vec<_> = bodies.collect();
        for (who, node, hands) in &bodies {
            let others = bodies.iter().filter(|(other, ..)| other != who);
            let others: Vec<Vec3> = others.flat_map(|own| own.2).flatten().collect();
            let stand_in = tree.get_mut::<Rig>(*node);
            let Some(stand_in) = stand_in.and_then(|rig| rig.stand_in.as_mut()) else {
                continue;
            };
            for (reach, hand) in stand_in.hands.iter_mut().zip(hands) {
                let weights = hand.iter().flat_map(|hand| {
                    let distances = others.iter().map(|other| other.distance(*hand));
                    distances.map(meeting)
                });
                reach.weight = weights.fold(0.0, f32::max);
            }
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
    if player.clip(name).is_none() {
        player.insert(Arc::new(Clip {
            name: name.to_owned(),
            ..Clip::clone(clip)
        }));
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

    #[test]
    fn hands_meet_when_they_are_close_and_part_softly() {
        assert_eq!([0.0, MEET, PART, 1.0].map(meeting), [1.0, 1.0, 0.0, 0.0]);
        assert!((meeting((MEET + PART) / 2.0) - 0.5).abs() < 1e-5);
    }
}
