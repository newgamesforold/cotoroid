// SPDX-License-Identifier: GPL-3.0-or-later
//! The models of a race or a turret game: the craft with its guns and its instruments, the others, what lies in the way, and what is
//! shot. The rules are those of `frontends/godot/scripts/minigame_view.gd`.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use cotoroid_protocol::{BulletView, GunBankSceneView, MinigameSceneView, MinigameView};
use glam::{Affine3A, Quat, Vec4};
use siloxide::asset::{Aabb, MeshData, Model, Pose, Transform};
use siloxide::prelude::*;
use siloxide::render::{DrawState, Instance, PackedMesh, StandardMaterial};
use siloxide::world::Rig;

use super::clips::{Clips, make_ready};
use super::course::{self, Eye, Mover, Ways};
use crate::area::cast::{Cast, Part};
use crate::area::models::{Asked, Models};
use crate::area::props::{How, Put, put};
use crate::play::from_core;

/// The craft of the player among the followers of a scene.
pub const CRAFT: u16 = 0;
/// How long something that was destroyed is still seen, in seconds.
const DEATH: f32 = 1.6;
/// What stands for a craft, and for a bullet, without a model: balls of these radii.
const BALL: f32 = 0.4;
const BULLET: f32 = 0.12;
const BULLET_COLOR: Vec4 = Vec4::new(1.0, 0.5, 0.25, 1.0);

/// A model with the clips that the content plays on it.
#[derive(Debug)]
struct Thing {
    node: NodeId,
    clips: Clips,
}

/// Someone on a track.
#[derive(Debug)]
struct Follower {
    node: NodeId,
    models: Vec<Thing>,
    /// The models that turn with the guns.
    mount: Vec<NodeId>,
    /// How long it is still seen after its end, in seconds.
    dying: Option<f32>,
}

#[derive(Debug)]
struct Bullet {
    node: NodeId,
    shooter: u16,
    bank: u8,
    /// Which way it flies.
    way: Vec3,
}

/// How the clips of the craft's camera model have moved the camera: they shake it, and pull it back.
pub type Moved = Rc<Cell<Affine3A>>;

/// Everything that is there only while a session goes on.
#[derive(Debug)]
pub struct Stage {
    node: NodeId,
    /// The instruments that are in front of the camera wherever it goes.
    rides: NodeId,
    camera: NodeId,
    followers: BTreeMap<u16, Follower>,
    guns: BTreeMap<(u16, u8), Thing>,
    bullets: BTreeMap<u32, Bullet>,
    banks: BTreeMap<u16, Vec<GunBankSceneView>>,
    pub ways: Ways,
    pub eye: Eye,
    pub moved: Moved,
    batch: u64,
}

/// Every model that a scene names.
fn names(scene: &MinigameSceneView) -> BTreeSet<&str> {
    let of_followers = scene.followers.iter().flat_map(|follower| {
        let banks = follower
            .banks
            .iter()
            .flat_map(|bank| [&bank.gun_model, &bank.bullet_model]);
        follower.models.iter().chain(banks)
    });
    let others = scene.obstacles.iter().map(|obstacle| &obstacle.model);
    let all = of_followers.chain(others).chain([&scene.camera]);
    all.map(String::as_str)
        .filter(|name| !name.is_empty())
        .collect()
}

/// Whether all models of a scene have been read, or cannot be. Otherwise they are being read now.
pub fn is_read(tree: &mut Tree, scene: &MinigameSceneView) -> bool {
    let read = tree.with_resource(|models: &mut Models, tree| {
        let waiting = names(scene)
            .into_iter()
            .filter(|name| matches!(models.ask(tree, name), Asked::Wait));
        waiting.count() == 0
    });
    read.unwrap_or(true)
}

fn is_camera(name: &str) -> bool {
    name.eq_ignore_ascii_case("camera")
}

/// Whether the content made a model to be in front of the camera.
fn is_instrument(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("hud") || name.contains("camera")
}

fn has_guns(model: &Model) -> bool {
    let mut names = model
        .nodes
        .iter()
        .map(|node| node.name.to_ascii_lowercase());
    names.any(|name| name.starts_with("gunbank"))
}

/// Where a node of a model is at rest, relative to the model.
fn at_rest(model: &Model, node: usize) -> Affine3A {
    let mut place = model.nodes[node].transform.to_affine();
    let mut above = model.nodes[node].parent;
    while let Some(parent) = above {
        place = model.nodes[parent].transform.to_affine() * place;
        above = model.nodes[parent].parent;
    }
    place
}

/// How deep a node is below the roots.
fn depth(model: &Model, node: usize) -> usize {
    std::iter::successors(model.nodes[node].parent, |above| model.nodes[*above].parent).count()
}

/// Where one looks out of the turret of a scene, as its camera model says.
fn eye(tree: &mut Tree, name: &str) -> Eye {
    if name.is_empty() {
        return Eye::Above;
    }
    let asked = tree.with_resource(|models: &mut Models, tree| models.ask(tree, name));
    let Some(Asked::Here(model)) = asked else {
        return Eye::Above;
    };
    let model = &model.model.model;
    let is_part = |node: &usize| {
        let name = model.nodes[*node].name.to_ascii_lowercase();
        // The model itself can be called that as well.
        model.nodes[*node].parent.is_some() && name.starts_with("camera")
    };
    // Of several at the same depth it is the first.
    let deepest = (0..model.nodes.len())
        .rev()
        .filter(is_part)
        .max_by_key(|node| depth(model, *node));
    deepest.map_or(Eye::Above, |node| {
        Eye::InMount(course::of_node(at_rest(model, node)))
    })
}

fn thing(tree: &mut Tree, node: NodeId) -> Thing {
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        make_ready(&mut rig.player);
    }
    Thing {
        node,
        clips: Clips::default(),
    }
}

/// Put a ball where a model should be.
fn ball(tree: &mut Tree, parent: NodeId, radius: f32, color: Option<Vec4>) {
    let mut make = || -> Result<Instance, BoxError> {
        let renderer = tree.renderer()?;
        let mesh = MeshData::sphere(radius, radius * 2.0, 16, 8);
        let mesh = renderer.create_mesh(PackedMesh::new(&mesh)?)?;
        let material = match color {
            Some(color) => StandardMaterial {
                state: DrawState {
                    unshaded: true,
                    ..DrawState::default()
                },
                ..StandardMaterial::colored(color)
            },
            None => StandardMaterial::default(),
        };
        Ok(Instance::new(mesh, renderer.create_material(material)))
    };
    match make() {
        Ok(instance) => {
            let node = tree.spawn_3d(parent, "ball", Transform::default());
            tree.insert(node, Mesh3d::new(instance.mesh, instance.material));
        }
        Err(error) => log::warn!("could not make a ball: {error}"),
    }
}

/// The middle of each mesh that a model has, with its node.
fn middles(model: &Model) -> Vec<(usize, Vec3)> {
    let nodes = model.nodes.iter().enumerate();
    let middle = |mesh: usize| {
        let parts = model.meshes[mesh].primitives.iter();
        let boxes = parts.filter_map(|part| part.mesh.bounds());
        let whole = boxes.reduce(|a, b| Aabb::new(a.min.min(b.min), a.max.max(b.max)))?;
        Some((whole.min + whole.max) / 2.0)
    };
    nodes
        .filter_map(|(index, node)| Some((index, middle(node.mesh?)?)))
        .collect()
}

/// Keep the camera's node of an instrument on the real camera, wherever its clips move it.
///
/// They move that node together with the instruments. In the original, the view is that node: so the instruments hold still on
/// the screen and the world shakes. How far the node is from its rest goes to `moved`.
fn pin(tree: &mut Tree, part: &Part, camera: usize, fov_y: f32, moved: &Moved) {
    let model = &part.model.model.model;
    let rest = course::of_node(at_rest(model, camera));
    let roots = model.roots.clone();
    let middles = middles(model);
    let names: Vec<String> = middles
        .iter()
        .map(|(node, _)| model.nodes[*node].name.clone())
        .collect();
    let moved = Rc::clone(moved);
    let adjust = move |_: &Tree, _: NodeId, pose: &mut Pose, _: f32| {
        let now = course::of_node(pose.global(camera));
        moved.set(rest.inverse() * now);
        let to_camera = now.inverse();
        for root in &roots {
            pose.set_global(*root, to_camera * pose.global(*root));
        }
        for ((node, middle), name) in middles.iter().zip(&names) {
            let place = pose.global(*node).transform_point3(*middle);
            if !course::is_in_old_picture(place, fov_y) {
                pose.set_value(name, "visible", 0.0);
            }
        }
    };
    if let Some(rig) = tree.get_mut::<Rig>(part.node) {
        rig.adjust.push(Box::new(adjust));
    }
}

impl Stage {
    /// Put everything that a scene has into the area. All its models have to be [read](is_read).
    pub fn new(tree: &mut Tree, scene: &MinigameSceneView) -> Option<Self> {
        let cast = tree.resource::<Cast>()?;
        let (area, camera) = (cast.stage, cast.camera);
        let node = tree.spawn_3d(area, "minigame", Transform::default());
        let rides = tree.spawn_3d(camera, "instruments", Transform::default());
        let mut stage = Self {
            node,
            rides,
            camera,
            followers: BTreeMap::new(),
            guns: BTreeMap::new(),
            bullets: BTreeMap::new(),
            banks: BTreeMap::new(),
            ways: Ways::default(),
            eye: eye(tree, &scene.camera),
            moved: Moved::new(Cell::new(Affine3A::IDENTITY)),
            batch: 0,
        };
        let fov_y = course::fov(scene.camera_view_angle_milli, 0.0);
        for follower in &scene.followers {
            let is_craft = follower.role == 0;
            let index = if is_craft { CRAFT } else { follower.index };
            let own = stage.follower(tree, &follower.models, is_craft, fov_y);
            for (bank, guns) in (0_u8..).zip(&follower.banks) {
                if let Some(gun) = mount(tree, &own, bank, &guns.gun_model) {
                    stage.guns.insert((follower.index, bank), gun);
                }
            }
            stage.banks.insert(follower.index, follower.banks.clone());
            stage.followers.insert(index, own);
        }
        for obstacle in &scene.obstacles {
            let models = std::slice::from_ref(&obstacle.model);
            let own = stage.follower(tree, models, false, fov_y);
            place(tree, own.node, from_core(obstacle.position), Quat::IDENTITY);
        }
        Some(stage)
    }

    /// Take everything away again.
    pub fn remove(self, tree: &mut Tree) {
        for node in [self.node, self.rides] {
            // Another module has already taken what was in the area.
            if tree.contains(node) {
                tree.free(node);
            }
        }
    }

    /// A craft shows all of its models, everyone else the first that there is.
    fn follower(
        &mut self,
        tree: &mut Tree,
        models: &[String],
        is_craft: bool,
        fov_y: f32,
    ) -> Follower {
        let node = tree.spawn_3d(self.node, "follower", Transform::default());
        let mut own = Follower {
            node,
            models: Vec::new(),
            mount: Vec::new(),
            dying: None,
        };
        let mut has_body = false;
        for name in models.iter().filter(|name| !name.is_empty()) {
            let Put::Here(part) = put(tree, node, name, Transform::default(), &How::default())
            else {
                continue;
            };
            let model = Arc::clone(&part.model.model);
            let model = &model.model;
            if is_craft && is_instrument(name) {
                let camera = model.nodes.iter().position(|node| is_camera(&node.name));
                if let Some(camera) = camera {
                    // It is not part of the craft at all. Only now is it known, so it moves.
                    tree.free(part.node);
                    let ride = put(
                        tree,
                        self.rides,
                        name,
                        Transform::default(),
                        &How::default(),
                    );
                    if let Put::Here(part) = ride {
                        pin(tree, &part, camera, fov_y, &self.moved);
                        own.models.push(thing(tree, part.node));
                    }
                    continue;
                }
                own.mount.push(part.node);
            } else if is_craft && has_guns(model) {
                own.mount.push(part.node);
            }
            own.models.push(thing(tree, part.node));
            has_body = true;
            if !is_craft {
                break;
            }
        }
        if !has_body {
            ball(tree, node, BALL, None);
        }
        own
    }

    pub fn has_guns(&self, follower: u16) -> bool {
        self.banks
            .get(&follower)
            .is_some_and(|banks| !banks.is_empty())
    }

    pub fn bank(&self, follower: u16, bank: u8) -> Option<&GunBankSceneView> {
        self.banks.get(&follower)?.get(usize::from(bank))
    }

    /// Where a follower is drawn.
    pub fn place_of(&self, tree: &Tree, follower: u16) -> Option<Vec3> {
        let node = self.followers.get(&follower)?.node;
        Some(tree.global_transform(node).translation.into())
    }

    /// Events of the core come now, and ask for clips.
    pub fn begin_batch(&mut self) {
        self.batch += 1;
    }

    /// All of them were seen to.
    pub fn end_batch(&mut self, tree: &mut Tree) {
        let batch = self.batch;
        for thing in self.things() {
            if let Some(rig) = tree.get_mut::<Rig>(thing.node) {
                thing.clips.sweep(&mut rig.player, batch);
            }
        }
    }

    fn things(&mut self) -> impl Iterator<Item = &mut Thing> {
        let models = self.followers.values_mut();
        models
            .flat_map(|follower| &mut follower.models)
            .chain(self.guns.values_mut())
    }

    /// Play a clip on every model of a follower that has it.
    pub fn play(&mut self, tree: &mut Tree, follower: u16, clip: &str, repeats: bool) {
        let batch = self.batch;
        let Some(follower) = self.followers.get_mut(&follower) else {
            return;
        };
        for thing in &mut follower.models {
            if let Some(rig) = tree.get_mut::<Rig>(thing.node) {
                thing.clips.play(&mut rig.player, clip, repeats, batch);
            }
        }
    }

    pub fn stop(&mut self, tree: &mut Tree, follower: u16, clip: &str) {
        let Some(follower) = self.followers.get_mut(&follower) else {
            return;
        };
        for thing in &mut follower.models {
            if let Some(rig) = tree.get_mut::<Rig>(thing.node) {
                thing.clips.stop(&mut rig.player, clip);
            }
        }
    }

    /// The guns of a bank recoil.
    pub fn fire(&mut self, tree: &mut Tree, shooter: u16, bank: u8) {
        let batch = self.batch;
        if let Some(gun) = self.guns.get_mut(&(shooter, bank))
            && let Some(rig) = tree.get_mut::<Rig>(gun.node)
        {
            gun.clips.play(&mut rig.player, "fire", false, batch);
        }
    }

    /// A follower is destroyed. It is seen for a moment longer.
    pub fn die(&mut self, tree: &mut Tree, follower: u16) {
        self.play(tree, follower, "die", false);
        if let Some(follower) = self.followers.get_mut(&follower) {
            follower.dying = Some(DEATH);
        }
    }

    /// Take a bullet away. Returns where it was, who shot it, and with which bank.
    pub fn end_bullet(&mut self, tree: &mut Tree, id: u32) -> Option<(Vec3, u16, u8)> {
        let bullet = self.bullets.remove(&id)?;
        self.ways.forget(Mover::Bullet(id));
        let place = tree.global_transform(bullet.node).translation.into();
        tree.free(bullet.node);
        Some((place, bullet.shooter, bullet.bank))
    }

    /// Everything here stands still while the world does.
    pub fn hold(&self, tree: &mut Tree, held: bool) {
        for node in [self.node, self.rides] {
            tree.set_node_speed(node, if held { 0.0 } else { 1.0 });
        }
    }

    /// Bring everyone to where the core has them, a `share` of the way to the present tick. `lean` is that of a racer, and `aim` that
    /// of the guns of a turret.
    pub fn place(
        &mut self,
        tree: &mut Tree,
        view: &MinigameView,
        share: f32,
        (lean, aim): (f32, Quat),
        seconds: f32,
    ) {
        self.ways.at_tick(view.clock_ticks);
        let craft = Mover::Follower(CRAFT);
        self.ways.note(craft, from_core(view.craft.position));
        for (index, follower) in &mut self.followers {
            if let Some(left) = &mut follower.dying {
                *left -= seconds;
            }
            follower.dying.take_if(|left| *left <= 0.0);
            // What was destroyed is not among those that move any more.
            let is_seen = !view.gone.contains(index) || follower.dying.is_some();
            tree.set_visible(follower.node, is_seen);
        }
        if let Some(own) = self.followers.get(&CRAFT) {
            // To the right about the way ahead, so the right side goes down.
            let turn = course::turn(view.craft.rotation_q30) * Quat::from_rotation_z(-lean);
            let at = self.ways.place(craft, share).unwrap_or_default();
            place(tree, own.node, at, turn);
            for part in &own.mount {
                place(tree, *part, Vec3::ZERO, aim);
            }
        }
        for follower in &view.followers {
            let who = Mover::Follower(follower.index);
            if follower.index == CRAFT {
                continue;
            }
            self.ways.note(who, from_core(follower.position));
            let Some(own) = self.followers.get(&follower.index) else {
                continue;
            };
            let at = self.ways.place(who, share).unwrap_or_default();
            place(tree, own.node, at, course::turn(follower.rotation_q30));
        }
        self.place_bullets(tree, view, share);
    }

    fn place_bullets(&mut self, tree: &mut Tree, view: &MinigameView, share: f32) {
        let there: BTreeSet<u32> = view.bullets.iter().map(|bullet| bullet.id).collect();
        let over: Vec<u32> = self
            .bullets
            .keys()
            .copied()
            .filter(|id| !there.contains(id))
            .collect();
        for id in over {
            self.end_bullet(tree, id);
        }
        let camera: Vec3 = tree.global_transform(self.camera).translation.into();
        for bullet in &view.bullets {
            let who = Mover::Bullet(bullet.id);
            self.ways.note(who, from_core(bullet.position));
            if !self.bullets.contains_key(&bullet.id) {
                let own = self.bullet(tree, view, bullet);
                self.bullets.insert(bullet.id, own);
            }
            let at = self.ways.place(who, share).unwrap_or_default();
            let Some(own) = self.bullets.get_mut(&bullet.id) else {
                continue;
            };
            own.way = self.ways.way(who).unwrap_or(own.way);
            place(tree, own.node, at, course::bolt(own.way, camera - at));
        }
    }

    fn bullet(&self, tree: &mut Tree, view: &MinigameView, bullet: &BulletView) -> Bullet {
        let node = tree.spawn_3d(self.node, "bullet", Transform::default());
        let model = self
            .bank(bullet.shooter, bullet.bank)
            .map_or("", |bank| &bank.bullet_model);
        // Its emitters are made for something as large as a creature.
        let bare = How {
            emitters: false,
            ..How::default()
        };
        match put(tree, node, model, Transform::default(), &bare) {
            Put::Here(part) => _ = thing(tree, part.node),
            Put::Wait | Put::Never => ball(tree, node, BULLET, Some(BULLET_COLOR)),
        }
        // It has not flown yet, but goes where its shooter aims.
        let shooter = if bullet.shooter == CRAFT {
            course::turn(view.craft.rotation_q30) * course::aim(&view.craft)
        } else {
            let mut others = view.followers.iter();
            let own = others.find(|follower| follower.index == bullet.shooter);
            own.map_or(Quat::IDENTITY, |own| course::turn(own.rotation_q30))
        };
        Bullet {
            node,
            shooter: bullet.shooter,
            bank: bullet.bank,
            way: shooter * Vec3::NEG_Z,
        }
    }

    pub fn node(&self) -> NodeId {
        self.node
    }
}

/// Put the guns of a bank on their hook in the models of a follower, if there is one.
fn mount(tree: &mut Tree, follower: &Follower, bank: u8, model: &str) -> Option<Thing> {
    if model.is_empty() {
        return None;
    }
    let hook = format!("gunbank{bank}");
    let mut models = follower.models.iter();
    let hook = models.find_map(|thing| tree.bone_node(thing.node, &hook))?;
    match put(tree, hook, model, Transform::default(), &How::default()) {
        Put::Here(part) => Some(thing(tree, part.node)),
        Put::Wait | Put::Never => None,
    }
}

fn place(tree: &mut Tree, node: NodeId, translation: Vec3, rotation: Quat) {
    if let Some(spatial) = tree.get_mut::<Spatial>(node) {
        (spatial.local.translation, spatial.local.rotation) = (translation, rotation);
    }
}
