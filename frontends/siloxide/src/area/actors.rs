// SPDX-License-Identifier: GPL-3.0-or-later
//! Everyone and everything that is in an area, as the core says.

use std::path::PathBuf;
use std::sync::Arc;

use cotoroid_frontend::session::texture_file;
use cotoroid_frontend::stepper::Stepper;
use cotoroid_frontend::stepper::turning::{
    TELEPORT_SNAP_M, TURN_ENTRY_RAD, tilt_blend, tilt_target, turn_remaining, turn_step,
};
use cotoroid_protocol::EntityKind;
use glam::Affine3A;
use siloxide::asset::{Pose, RayId, RayScene, Transform};
use siloxide::prelude::*;
use siloxide::world::Rig;

use super::clips::{self, Choice, Driver, Wanted};
use super::light::{ACTORS, BAKED, Lamps};
use super::models::{AreaModel, Asked, Models};
use super::orbit::{DOOR, SWINGING};
use crate::play::Play;

/// How fast someone may run between two frames without being taken for someone who was put elsewhere.
const FASTEST_RUN: f32 = 12.0;
/// How long a door swings open before one can see through it, in seconds.
const DOOR_SWING: f32 = 1.0;

/// Something that hangs on a bone of a body.
#[derive(Debug)]
struct Worn {
    name: String,
    /// `None` while its model is still being read.
    node: Option<NodeId>,
    model: Option<Arc<AreaModel>>,
}

/// One entity in the scene.
#[derive(Debug)]
pub struct Actor {
    /// Where it stands. Its body is below.
    pub holder: NodeId,
    kind: EntityKind,
    /// The model and the picture that it wears.
    wears: (String, Option<PathBuf>),
    pub body: Option<NodeId>,
    model: Option<Arc<AreaModel>>,
    head: Option<Worn>,
    hands: [Option<Worn>; 2],
    body_clips: Driver,
    head_clips: Driver,
    /// The facing that is drawn. It turns after the core's.
    yaw: Option<f32>,
    /// Where the core had it in the last frame.
    was_at: Vec3,
    turning: Option<&'static str>,
    tilt: Option<[f32; 4]>,
    walls: Vec<RayId>,
    open_for: f32,
    /// Its model is not there yet.
    pub waits: bool,
}

/// What actors need to know about their surroundings.
pub struct Scene<'a> {
    pub play: &'a Play,
    pub models: &'a mut Models,
    pub walls: &'a mut RayScene,
    pub lamps: &'a mut Lamps,
    pub delta: f32,
}

impl std::fmt::Debug for Scene<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene")
            .field("play", self.play)
            .finish_non_exhaustive()
    }
}

/// A bone by its name, whichever case it is written in.
pub fn bone(tree: &mut Tree, node: NodeId, model: &AreaModel, name: &str) -> Option<NodeId> {
    let own = model
        .model
        .model
        .nodes
        .iter()
        .find(|bone| bone.name.eq_ignore_ascii_case(name))?;
    tree.bone_node(node, &own.name)
}

/// Put a model's meshes on layers.
pub fn set_layers(tree: &mut Tree, node: NodeId, layers: u32) {
    let below: Vec<NodeId> = tree.children(node).to_vec();
    for child in below {
        if let Some(mesh) = tree.get_mut::<Mesh3d>(child) {
            mesh.instance.layers = layers;
        }
    }
}

/// Give rays the solid meshes of a model.
pub fn add_walls(
    walls: &mut RayScene,
    model: &AreaModel,
    place: Affine3A,
    mask: u32,
) -> Vec<RayId> {
    let pose = Pose::new(Arc::clone(&model.model.skeleton));
    let meshes = model.walls.iter();
    meshes
        .map(|(node, mesh)| walls.insert(Arc::clone(mesh), place * pose.global(*node), mask))
        .collect()
}

impl Actor {
    pub fn new(tree: &mut Tree, parent: NodeId, index: usize, kind: EntityKind) -> Self {
        let holder = tree.spawn_3d(parent, &format!("entity {index}"), Transform::default());
        Self {
            holder,
            kind,
            wears: (String::new(), None),
            body: None,
            model: None,
            head: None,
            hands: [None, None],
            body_clips: Driver::default(),
            head_clips: Driver::default(),
            yaw: None,
            was_at: Vec3::ZERO,
            turning: None,
            tilt: None,
            walls: Vec::new(),
            open_for: 0.0,
            waits: false,
        }
    }

    fn is_someone(&self) -> bool {
        matches!(
            self.kind,
            EntityKind::Creature | EntityKind::Player | EntityKind::Generic
        )
    }

    /// Show the entity as it is now.
    pub fn update(&mut self, tree: &mut Tree, scene: &mut Scene<'_>, index: usize) {
        let stepper = &scene.play.stepper;
        let is_there = stepper.entity_alive(index);
        tree.set_visible(self.holder, is_there && !stepper.entity_hidden(index));
        if !is_there {
            self.take_down_walls(scene.walls);
            self.waits = false;
            return;
        }
        self.dress(tree, scene, index);
        self.place(tree, scene, index);
        self.animate(tree, stepper, index);
        self.set_walls(tree, scene, index);
    }

    /// Give the entity the body, the head and the weapons that it has now.
    fn dress(&mut self, tree: &mut Tree, scene: &mut Scene<'_>, index: usize) {
        let stepper = &scene.play.stepper;
        let described = stepper.entity_descriptor(index);
        let own = described.and_then(|entity| entity.model.clone());
        let armour = stepper
            .entity_body_model(index)
            .filter(|name| scene.models.has(name));
        let Some(name) = armour.or(own) else {
            self.waits = false;
            return;
        };
        let picture = stepper.entity_body_texture(index);
        let wears = (
            name,
            picture.and_then(|name| texture_file(&scene.play.cache_dir, &name)),
        );
        if self.model.is_none() || wears != self.wears {
            match scene.models.ask_dressed(tree, &wears.0, wears.1.as_deref()) {
                // What it wore before is shown until the new one is there.
                Asked::Wait => {
                    self.waits = true;
                    return;
                }
                Asked::Never => {
                    self.waits = false;
                    return;
                }
                Asked::Here(model) => self.put_on(tree, scene.lamps, model, wears),
            }
        }
        self.waits = false;
        let (Some(body), Some(model)) = (self.body, self.model.clone()) else {
            return;
        };
        if self.is_someone() {
            let head = described.and_then(|entity| entity.head.clone());
            let head = head.filter(|_| !stepper.entity_head_hidden(index));
            let before = self.head.as_ref().and_then(|head| head.node);
            self.waits |= hang(
                tree,
                scene.models,
                &mut self.head,
                (body, &model, "headhook"),
                head.as_deref(),
            );
            if self.head.as_ref().and_then(|head| head.node) != before {
                self.head_clips = Driver::default();
            }
        }
        let shows = !stepper.entity_weapons_hidden(index)
            && !self
                .body_clips
                .clip()
                .is_some_and(|clip| stepper.clip_hides_held_items(clip));
        let held = [
            stepper.entity_right_weapon_model(index),
            stepper.entity_left_weapon_model(index),
        ];
        for ((slot, name), hook) in self.hands.iter_mut().zip(held).zip(["rhand", "lhand"]) {
            self.waits |= hang(tree, scene.models, slot, (body, &model, hook), name);
            if let Some(node) = slot.as_ref().and_then(|weapon| weapon.node) {
                tree.set_visible(node, shows);
            }
        }
    }

    fn put_on(
        &mut self,
        tree: &mut Tree,
        lamps: &mut Lamps,
        model: Arc<AreaModel>,
        wears: (String, Option<PathBuf>),
    ) {
        let body = match self.body {
            Some(body) => {
                tree.change_model(body, &model.model);
                body
            }
            None => tree.spawn_model(self.holder, &model.model, Transform::default()),
        };
        set_layers(tree, body, if model.light_mapped { BAKED } else { ACTORS });
        if self.body.is_none() {
            lamps.add(tree, body, &model);
        }
        self.body = Some(body);
        self.model = Some(model);
        self.wears = wears;
    }

    fn place(&mut self, tree: &mut Tree, scene: &Scene<'_>, index: usize) {
        let stepper = &scene.play.stepper;
        let Some(view) = stepper.entity_view(index) else {
            return;
        };
        let place = scene.play.position(index);
        let now = crate::play::from_core(view.position);
        let facing = stepper.interpolated_yaw(index, 1.0).unwrap_or(0.0) as f32;
        let moved = now.distance(self.was_at);
        let yaw = match self.yaw {
            Some(yaw) if moved <= TELEPORT_SNAP_M + FASTEST_RUN * scene.delta => {
                if stepper.clock_is_held() || !self.is_someone() {
                    yaw
                } else {
                    turn_step(
                        yaw,
                        facing,
                        scene.delta * 1000.0,
                        stepper.entity_turn_running(index),
                    )
                }
            }
            _ => facing,
        };
        let yaw = if self.is_someone() { yaw } else { facing };
        self.was_at = now;
        self.yaw = Some(yaw);
        self.turning = self.turn_clip(stepper, index, turn_remaining(yaw, facing));
        let mut rotation = Quat::from_rotation_y(yaw);
        if stepper.entity_tilts(index) {
            let target = stepper
                .entity_ground_normal_m(index)
                .map_or([0.0, 0.0, 0.0, 1.0], tilt_target);
            let shown = self
                .tilt
                .map_or(target, |before| tilt_blend(before, target));
            self.tilt = Some(target);
            rotation = Quat::from_array(shown).normalize() * rotation;
        }
        if let Some(spatial) = tree.get_mut::<Spatial>(self.holder) {
            spatial.local = Transform {
                translation: place,
                rotation,
                ..Transform::IDENTITY
            };
        }
    }

    /// Which clip the body turns on the spot with, if it does. It keeps the side until it has arrived.
    fn turn_clip(&self, stepper: &Stepper, index: usize, remaining: f32) -> Option<&'static str> {
        if !self.is_someone() || !stepper.entity_turn_clip_allowed(index) {
            return None;
        }
        match self.turning {
            Some(side) => (remaining.abs() >= 0.001).then_some(side),
            None if remaining.abs() > TURN_ENTRY_RAD => Some(if remaining > 0.0 {
                clips::TURN_LEFT
            } else {
                clips::TURN_RIGHT
            }),
            None => None,
        }
    }

    fn animate(&mut self, tree: &mut Tree, stepper: &Stepper, index: usize) {
        let (Some(body), Some(model)) = (self.body, &self.model) else {
            return;
        };
        let Some(state) = stepper.entity_animation_state(index) else {
            return;
        };
        let head = self
            .head
            .as_ref()
            .and_then(|head| Some((head.node?, head.model.clone()?)));
        let players = (
            tree.get::<Rig>(body)
                .map(|rig| &rig.player)
                .filter(|_| !model.model.model.clips.is_empty()),
            head.as_ref()
                .and_then(|(node, _)| tree.get::<Rig>(*node))
                .map(|rig| &rig.player),
        );
        let Choice {
            body: clip,
            head: head_clip,
            rests,
        } = clips::choose(players.0, players.1, &state, self.turning);
        let wanted = |clip: Option<&str>, model: &AreaModel| Wanted {
            serial: if rests { 0 } else { state.serial },
            looping: rests || state.looping,
            speed: if rests { 1.0 } else { state.speed },
            elapsed: state.elapsed_seconds,
            held: state.is_held,
            locomotion: false,
            phase: state.phase_offset,
            blend: clip.map_or(0.0, |clip| model.blend_into(clip)),
            clip: None,
        };
        if let Some(rig) = tree.get_mut::<Rig>(body) {
            let mut wanted = Wanted {
                clip: clip.as_deref(),
                ..wanted(clip.as_deref(), model)
            };
            wanted.locomotion = state.locomotion;
            if state.locomotion {
                let length = clip
                    .as_deref()
                    .and_then(|clip| model.length(clip))
                    .unwrap_or(0.0);
                wanted.speed =
                    clips::stride_rate(stepper.entity_stride_cycle(index), length, state.speed);
            }
            self.body_clips.drive(&mut rig.player, &wanted);
        }
        if let Some((node, model)) = head
            && let Some(rig) = tree.get_mut::<Rig>(node)
        {
            let wanted = Wanted {
                clip: head_clip.as_deref(),
                ..wanted(head_clip.as_deref(), &model)
            };
            self.head_clips.drive(&mut rig.player, &wanted);
        }
    }

    /// A door is a wall while it is closed.
    fn set_walls(&mut self, tree: &Tree, scene: &mut Scene<'_>, index: usize) {
        if self.kind != EntityKind::Door {
            return;
        }
        let Some(model) = &self.model else { return };
        if self.walls.is_empty() {
            let place = tree.global_transform(self.holder);
            self.walls = add_walls(scene.walls, model, place, DOOR);
        }
        let is_open = scene.play.stepper.entity_open(index).unwrap_or(false);
        self.open_for = if is_open {
            self.open_for + scene.delta
        } else {
            0.0
        };
        let mask = match is_open {
            false => DOOR,
            true if self.open_for < DOOR_SWING => SWINGING,
            true => 0,
        };
        for wall in &self.walls {
            scene.walls.set_mask(*wall, mask);
        }
    }

    fn take_down_walls(&mut self, walls: &mut RayScene) {
        for wall in self.walls.drain(..) {
            walls.remove(wall);
        }
    }

    /// A place on the body, such as `camerahook`.
    pub fn hook(&self, tree: &mut Tree, name: &str) -> Option<Vec3> {
        let node = bone(tree, self.body?, self.model.as_ref()?, name)?;
        Some(tree.global_transform(node).translation.into())
    }
}

/// Bring what hangs on a bone up to date. Returns whether it has to wait for a model.
fn hang(
    tree: &mut Tree,
    models: &mut Models,
    slot: &mut Option<Worn>,
    (body, model, hook): (NodeId, &AreaModel, &str),
    name: Option<&str>,
) -> bool {
    let name = name.filter(|name| !name.is_empty());
    if slot.as_ref().map(|worn| worn.name.as_str()) != name {
        if let Some(node) = slot.take().and_then(|worn| worn.node) {
            tree.free(node);
        }
        *slot = name.map(|name| Worn {
            name: name.to_owned(),
            node: None,
            model: None,
        });
    }
    let Some(worn) = slot.as_mut().filter(|worn| worn.node.is_none()) else {
        return false;
    };
    match models.ask(tree, &worn.name) {
        Asked::Wait => true,
        Asked::Never => false,
        Asked::Here(own) => {
            if let Some(bone) = bone(tree, body, model, hook) {
                let node = tree.spawn_model(bone, &own.model, Transform::default());
                set_layers(tree, node, ACTORS);
                worn.node = Some(node);
                worn.model = Some(own);
            }
            false
        }
    }
}
