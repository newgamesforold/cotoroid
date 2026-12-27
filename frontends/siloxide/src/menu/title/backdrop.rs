// SPDX-License-Identifier: GPL-3.0-or-later
//! The world behind the menu: a view of the place that the last save is from, or else the scene that the game has for its
//! menu. Nothing happens in it but what loops. The rules and the numbers are those of
//! `frontends/godot/scripts/title_backdrop.gd`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use cotoroid_frontend::session::SessionError;
use cotoroid_frontend::session_save::read_title_sith_lord;
use cotoroid_protocol::AreaLightingView;
use glam::EulerRot;
use siloxide::asset::{Aabb, LoopMode, Transform};
use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;
use siloxide::render::{
    Camera, Environment, Fog, FogKind, Glow, GlowBlend, Light, Projection, Shadow, Tonemap,
};
use siloxide::world::{Mesh3d, Rig, Screen3d};

use super::shots::{self, TitleShot};
use super::{Page, Title, look};
use crate::area::actors::{bone, set_layers};
use crate::area::light::{self, ACTORS, Lamps};
use crate::area::models::{AreaModel, Asked, Models};
use crate::area::tiers::Tiers;
use crate::area::{NO_ROOM, start_loops};
use crate::menu::job::Job;
use crate::play::from_core;
use crate::{saved, saving, settings};

/// Whether the place of the last save is behind the menu.
const EVOLVES: &str = "display.evolving_menu";
/// How long it takes to come once it is there, in seconds.
const COME: f32 = 0.6;
/// Where the camera of a menu scene is, and its angle of view, in degrees.
const HOOK: &str = "camerahook";
const HOOK_FOV: f32 = 24.0;
/// The angle of view for a scene without that place, and how far beside the middle the scene is then.
const FOV: f32 = 40.0;
const BESIDE: f32 = 0.2;
/// How far the camera drifts in a menu scene and at a place, in degrees and in metres.
const DRIFT: [f32; 2] = [0.6, 0.03];
const PLACE_DRIFT: [f32; 2] = [0.8, 0.15];
/// Of a view of the sky, what is this large is seen, and what is this far away, in metres.
const SKY_SIZE: f32 = 300.0;
const SKY_FAR: f32 = 200.0;

/// A place, as far as it is seen here.
#[derive(Debug)]
struct Place {
    rooms: Vec<(String, Vec3)>,
    lighting: AreaLightingView,
    models: BTreeMap<String, PathBuf>,
}

/// What the camera looks at.
#[derive(Debug)]
enum Sight {
    Nothing,
    /// From a place in the scene, the way the scene looks.
    Hook(Vec3),
    /// The middle of the scene, from so far away.
    Around(Vec3, f32),
    Shot(TitleShot),
}

#[derive(Debug)]
enum State {
    /// It has not been decided yet.
    New,
    /// The place is being read. It is not worth waiting for when the title goes.
    Reading(TitleShot, Job<Place>),
    /// These models are still on their way.
    Placing {
        waiting: Vec<(String, Spot)>,
        shot: Option<TitleShot>,
    },
    There,
}

/// Where a model goes.
#[derive(Debug, Clone)]
enum Spot {
    Scene,
    Room(Vec3),
    Added(Transform),
}

/// The world behind the menu, while it can be seen.
#[derive(Debug)]
struct Backdrop {
    world: NodeId,
    camera: NodeId,
    screen: NodeId,
    /// Everything that was put there.
    stage: NodeId,
    models: Option<Models>,
    lamps: Lamps,
    state: State,
    sight: Sight,
    /// The module of the last save, if its place is to be seen.
    of: Option<String>,
    clock: f32,
}

/// How much of it can be seen, for what is drawn over it. A resource of the tree.
#[derive(Debug, Default)]
struct Curtain {
    shader: Option<CanvasShader>,
    seen: f32,
    is_place: bool,
}

/// Put it under a title that is about to be added to the same parent.
pub fn spawn(tree: &mut Tree, parent: NodeId) -> NodeId {
    let node = tree.spawn(parent, "backdrop");
    let world = tree.spawn_3d(node, "world", Transform::default());
    let camera = tree.spawn_3d(world, "camera", Transform::default());
    tree.insert(camera, Camera3d(camera_of(FOV.to_radians())));
    let stage = tree.spawn_3d(world, "stage", Transform::default());
    let screen = tree.spawn(world, "picture");
    let mut shown = Screen3d::new(camera);
    shown.quality = settings::graphics::quality(tree);
    tree.insert(screen, shown);
    let shader = tree.resource::<Gpu>().and_then(|gpu| {
        CanvasShader::new(gpu, "edge", include_str!("edge.wgsl"))
            .inspect_err(|error| log::warn!("there is nothing behind the menu: {error}"))
            .ok()
    });
    tree.insert_resource(Curtain {
        shader,
        ..Curtain::default()
    });
    tree.add(node, curtain());
    let lamps = Tiers::read(tree).lamps();
    tree.insert_resource(lamps);
    let backdrop = Backdrop {
        world,
        camera,
        screen,
        stage,
        models: None,
        lamps: Lamps::default(),
        state: State::New,
        sight: Sight::Nothing,
        of: None,
        clock: 0.0,
    };
    tree.attach(node, backdrop);
    node
}

fn camera_of(fov_y: f32) -> Camera {
    Camera {
        projection: Projection::Perspective { fov_y },
        near: 0.1,
        far: 6000.0,
        ..Camera::default()
    }
}

/// The dark between the world and the menu, which is all there is without a world.
fn curtain() -> Element<Plain> {
    plain().fill().untouchable().draw(|tree, _, painter| {
        let everything = painter.rect();
        let curtain = tree
            .resource::<Curtain>()
            .and_then(|curtain| Some((curtain, curtain.shader.as_ref()?)))
            .filter(|(curtain, _)| curtain.seen > 0.0);
        let Some((curtain, shader)) = curtain else {
            painter.canvas.fill_rect(everything, Color::BLACK);
            return;
        };
        let size = everything.size();
        let [left, width] = look::column(size);
        let is_place = if curtain.is_place { 1.0 } else { 0.0 };
        let params = [
            [size.x, size.y, curtain.seen, is_place],
            [left - width * 0.35, 0.0, width * 1.7, size.y],
        ];
        let material = CanvasMaterial::new(shader).with_params(&params);
        painter.canvas.set_material(Some(&material));
        painter.canvas.fill_rect(everything, Color::WHITE);
        painter.canvas.set_material(None);
    })
}

/// Read a module only to look at it.
fn read(tree: &Tree, module: &str) -> Result<Job<Place>, SessionError> {
    let mut options = crate::menu::options(tree);
    module.clone_into(&mut options.module);
    Job::start("read a place", move |_| {
        let session = options.open_with(&options.player()?)?;
        let module = (session.world.module_view())
            .ok_or_else(|| SessionError("there is no such place".to_owned()))?;
        let rooms = module.rooms.iter();
        Ok(Place {
            rooms: rooms
                .map(|room| (room.model.clone(), from_core(room.position)))
                .collect(),
            lighting: module.lighting.clone(),
            models: session.models,
        })
    })
}

impl Behavior for Backdrop {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        self.clock += delta;
        let Some(title) = tree.resource::<Title>() else {
            return;
        };
        // These have a room of their own.
        let is_covered = matches!(title.page, Page::Creation | Page::FirstRun);
        let seen = title.seen;
        let newest = saved::newest(&title.saves, None);
        let of = newest
            .filter(|_| settings::is_on(tree, EVOLVES))
            .map(|save| save.module.clone());
        tree.set_visible(self.world, !is_covered);
        if is_covered {
            return;
        }
        if self.of != of {
            self.of = of;
            self.state = State::New;
        }
        self.go_on(tree);
        self.lamps.update(tree, &[], delta);
        self.move_camera(tree);
        let is_there = matches!(self.state, State::There) && !matches!(self.sight, Sight::Nothing);
        if let Some(title) = tree.resource_mut::<Title>() {
            title.has_world = is_there;
        }
        let is_place = matches!(self.sight, Sight::Shot(_));
        if let Some(curtain) = tree.resource_mut::<Curtain>() {
            let by = delta.min(0.05) / COME;
            // It comes by itself and goes with the title.
            curtain.seen = if is_there {
                (curtain.seen + by).min(seen)
            } else {
                0.0
            };
            curtain.is_place = is_place;
        }
        for child in tree.children(node).to_vec() {
            tree.redraw(child);
        }
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        tree.remove_resource::<Curtain>();
    }
}

impl Backdrop {
    fn go_on(&mut self, tree: &mut Tree) {
        match std::mem::replace(&mut self.state, State::There) {
            State::New => self.begin(tree),
            State::Reading(shot, job) if !job.is_done() => self.state = State::Reading(shot, job),
            State::Reading(shot, job) => match job.finish() {
                Ok(place) => self.show_place(tree, shot, place),
                Err(error) => {
                    log::warn!("the menu is not in front of {}: {error}", shot.module);
                    self.show_scene(tree);
                }
            },
            State::Placing { waiting, shot } => self.place(tree, waiting, shot),
            State::There => {}
        }
    }

    fn begin(&mut self, tree: &mut Tree) {
        self.clear(tree);
        let shot = self.of.as_ref().and_then(|module| {
            let table = shots::read(crate::menu::options(tree).title_shots.as_deref());
            shots::find(&table, module).cloned()
        });
        let is_first = tree
            .resource::<Title>()
            .is_some_and(|title| title.game.has_places);
        match shot.filter(|_| is_first) {
            Some(shot) => match read(tree, &shot.module) {
                Ok(job) => self.state = State::Reading(shot, job),
                Err(error) => {
                    log::warn!("{error}");
                    self.show_scene(tree);
                }
            },
            None => self.show_scene(tree),
        }
    }

    fn clear(&mut self, tree: &mut Tree) {
        tree.free(self.stage);
        self.stage = tree.spawn_3d(self.world, "stage", Transform::default());
        self.lamps = Lamps::default();
        self.sight = Sight::Nothing;
        if let Some(curtain) = tree.resource_mut::<Curtain>() {
            curtain.seen = 0.0;
        }
    }

    /// Show the scene that the game has for its menu, if it has been converted.
    fn show_scene(&mut self, tree: &mut Tree) {
        let Some(title) = tree.resource::<Title>() else {
            return;
        };
        let story = saving::place(tree)
            .ok()
            .and_then(|place| read_title_sith_lord(&place.cotoroid_saves));
        let scene = title.game.scene(story);
        let Some(profile) = &title.profile else {
            return;
        };
        self.models = models(profile.models.clone());
        if !self.models.as_ref().is_some_and(|models| models.has(scene)) {
            log::info!("there is nothing behind the menu: {scene} is not in the asset cache");
            return;
        }
        let tiers = Tiers::read(tree);
        if let Some(screen) = tree.get_mut::<Screen3d>(self.screen) {
            screen.environment = scene_environment(&tiers);
        }
        // They light what moves. The light of the rest is in its light maps.
        let lamps = [
            ([1.0, 0.93, 0.82], 1.4, [-38.0, -32.0], true),
            ([0.45, 0.7, 1.0], 1.8, [-18.0, 158.0], false),
        ];
        for (color, energy, [down, around], has_shadow) in lamps {
            let turn = Quat::from_rotation_y(f32::to_radians(around))
                * Quat::from_rotation_x(f32::to_radians(down));
            let color = light::linear(Vec3::from(color));
            let beam = Light {
                layers: ACTORS,
                shadow: has_shadow.then(Shadow::default),
                ..Light::directional(turn * Vec3::NEG_Z, color, energy)
            };
            let node = tree.spawn_3d(self.stage, "light", Transform::default());
            tree.insert(node, Light3d(beam));
        }
        self.state = State::Placing {
            waiting: vec![(scene.to_owned(), Spot::Scene)],
            shot: None,
        };
    }

    fn show_place(&mut self, tree: &mut Tree, shot: TitleShot, place: Place) {
        self.models = models(place.models);
        let tiers = Tiers::read(tree);
        if let Some(screen) = tree.get_mut::<Screen3d>(self.screen) {
            screen.environment = light::environment(&place.lighting, Vec3::ZERO, &tiers);
        }
        if let Err(error) = light::set_surfaces(tree, &place.lighting, &tiers, false) {
            log::error!("could not set the light of the area: {error}");
        }
        let rooms = place.rooms.into_iter();
        let mut waiting: Vec<_> = rooms.map(|(name, at)| (name, Spot::Room(at))).collect();
        if !shot.add.is_empty() {
            let turn = Quat::from_euler(
                EulerRot::YXZ,
                60_f32.to_radians(),
                -25_f32.to_radians(),
                0.0,
            );
            let beam = Light {
                layers: ACTORS,
                ..Light::directional(turn * Vec3::NEG_Z, Vec3::ONE, 1.4)
            };
            let node = tree.spawn_3d(self.stage, "light", Transform::default());
            tree.insert(node, Light3d(beam));
        }
        waiting.extend(shot.add.iter().map(|added| {
            let [x, y, z] = added.rot.map(f32::to_radians);
            let place = Transform {
                translation: added.at.into(),
                rotation: Quat::from_euler(EulerRot::YXZ, y, x, z),
                scale: Vec3::splat(added.scale),
            };
            (added.model.to_lowercase(), Spot::Added(place))
        }));
        self.state = State::Placing {
            waiting,
            shot: Some(shot),
        };
    }

    /// Put the models there that have come.
    fn place(&mut self, tree: &mut Tree, waiting: Vec<(String, Spot)>, shot: Option<TitleShot>) {
        let Some(mut models) = self.models.take() else {
            return;
        };
        models.begin_frame(true);
        let mut rest = Vec::new();
        for (name, spot) in waiting {
            match models.ask(tree, &name) {
                Asked::Wait => rest.push((name, spot)),
                Asked::Never if name == NO_ROOM => {}
                Asked::Never => log::warn!("{name} is missing behind the menu"),
                Asked::Here(model) => self.put(tree, &model, &spot, shot.as_ref()),
            }
        }
        self.models = Some(models);
        if !rest.is_empty() {
            self.state = State::Placing {
                waiting: rest,
                shot,
            };
            return;
        }
        let Some(shot) = shot else { return };
        if tree.children(self.stage).is_empty() {
            log::warn!("nothing of {} is in the asset cache", shot.module);
            self.show_scene(tree);
        } else {
            self.sight = Sight::Shot(shot);
        }
    }

    fn put(&mut self, tree: &mut Tree, model: &AreaModel, spot: &Spot, shot: Option<&TitleShot>) {
        let at = match spot {
            Spot::Scene => Transform::default(),
            Spot::Room(at) => Transform::at(*at),
            Spot::Added(at) => *at,
        };
        let node = tree.spawn_model(self.stage, &model.model, at);
        if let Spot::Room(_) = spot {
            set_layers(tree, node, model, true);
            start_loops(tree, node, model);
            if let Some(shot) = shot.filter(|shot| shot.is_sky()) {
                only_sky(tree, node, model, Vec3::from(shot.eye));
                return;
            }
            self.lamps.add(tree, node, model);
            return;
        }
        set_layers(tree, node, model, false);
        self.lamps.add(tree, node, model);
        play_longest(tree, node);
        if let Spot::Scene = spot {
            let title = tree.resource::<Title>();
            for hidden in title.map_or(&[][..], |title| title.game.hidden) {
                for part in tree.children(node).to_vec() {
                    if tree.name(part).eq_ignore_ascii_case(hidden) {
                        tree.set_visible(part, false);
                    }
                }
            }
            self.sight = sight_of(tree, node, model);
        }
    }

    fn move_camera(&self, tree: &mut Tree) {
        let size = tree.ui_size();
        let aspect = size.x / size.y.max(1.0);
        let wave = |speed: f32| (self.clock * speed).sin();
        let (place, turn, fov) = match &self.sight {
            Sight::Nothing => return,
            Sight::Hook(at) => {
                let [angle, way] = DRIFT;
                let turn = Quat::from_rotation_y(angle.to_radians() * wave(0.07))
                    * Quat::from_rotation_x(angle.to_radians() * 0.5 * wave(0.05));
                let sway = Vec3::new(wave(0.09), 0.5 * wave(0.06), wave(0.045)) * way;
                (*at + sway, turn, HOOK_FOV.to_radians())
            }
            Sight::Around(middle, far) => {
                let (around, up) = (wave(0.07) * 0.1, 0.12 + wave(0.05) * 0.03);
                let far = far * (1.0 + 0.03 * wave(0.04));
                let turn = Quat::from_euler(EulerRot::YXZ, around, -up, 0.0);
                let width = 2.0 * far * (FOV.to_radians() * 0.5).tan() * aspect;
                let place = *middle + turn * Vec3::new(-width * BESIDE, 0.0, far);
                (place, turn, FOV.to_radians())
            }
            Sight::Shot(shot) => {
                let [left, _] = look::column(size);
                let frame = shot.frame(aspect, (left / size.x.max(1.0)).clamp(0.1, 1.0));
                let [angle, way] = PLACE_DRIFT.map(|value| value);
                let yaw = frame.yaw + angle.to_radians() * wave(0.05);
                let pitch = frame.pitch + angle.to_radians() * 0.4 * wave(0.037);
                let sway = Vec3::new(wave(0.043), 0.4 * wave(0.031), wave(0.029)) * way;
                let turn = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
                (Vec3::from(shot.eye) + sway, turn, frame.fov)
            }
        };
        if let Some(Camera3d(camera)) = tree.get_mut(self.camera) {
            *camera = camera_of(fov);
        }
        if let Some(spatial) = tree.get_mut::<Spatial>(self.camera) {
            *spatial = Transform {
                translation: place,
                rotation: turn,
                ..Transform::default()
            }
            .into();
        }
    }
}

fn models(paths: BTreeMap<String, PathBuf>) -> Option<Models> {
    Models::new(paths)
        .inspect_err(|error| log::warn!("there is nothing behind the menu: {error}"))
        .ok()
}

/// Black behind everything, hardly any light around, and a little fog.
fn scene_environment(tiers: &Tiers) -> Environment {
    Environment {
        ambient: light::linear(Vec3::new(0.32, 0.42, 0.62)) * 0.12,
        fog: Some(Fog::new(
            light::linear(Vec3::new(0.02, 0.03, 0.06)),
            FogKind::Exponential { density: 0.004 },
        )),
        glow: Some(Glow {
            intensity: 0.8,
            bloom: 0.06,
            threshold: 0.9,
            blend: GlowBlend::Screen,
            ..Glow::default()
        }),
        tonemap: Tonemap::Agx {
            white: 16.29,
            contrast: 1.1,
        },
        ..light::environment(&AreaLightingView::default(), Vec3::ZERO, tiers)
    }
}

/// Where a scene is to be seen from.
fn sight_of(tree: &mut Tree, node: NodeId, model: &AreaModel) -> Sight {
    if let Some(hook) = bone(tree, node, model, HOOK) {
        return Sight::Hook(tree.global_transform(hook).translation.into());
    }
    let bounds = tree
        .get::<Rig>(node)
        .and_then(|rig| rig.model().shape.bounds(&mut rig.pose.clone()));
    bounds.map_or(Sight::Nothing, |bounds| {
        let radius = bounds.extents().length().max(0.1);
        let far = radius / (FOV.to_radians() * 0.5).sin() * 0.85;
        Sight::Around(bounds.center(), far)
    })
}

/// A scene has one clip, or else the longest is the one.
fn play_longest(tree: &mut Tree, node: NodeId) {
    let Some(rig) = tree.get_mut::<Rig>(node) else {
        return;
    };
    let longest = (rig.player.known())
        .max_by(|(one, _), (other, _)| one.duration.total_cmp(&other.duration))
        .map(|(clip, _)| clip.name.clone());
    if let Some(clip) = longest {
        // It is there, so this cannot fail.
        _ = rig.player.set_looping(&clip, LoopMode::Loop);
        _ = rig.player.play(&clip);
    }
}

/// Hide everything of a room but the sky, what belongs to it, and what is far away.
fn only_sky(tree: &mut Tree, node: NodeId, model: &AreaModel, eye: Vec3) {
    let source = &model.model.model;
    let mut seen = Vec::new();
    let mut parts = tree.children(node).to_vec().into_iter();
    // The parts of a model are its first children, in the order of its nodes.
    for (place, own) in source.nodes.iter().enumerate() {
        let Some(mesh) = own.mesh.map(|mesh| &source.meshes[mesh]) else {
            continue;
        };
        for primitive in &mesh.primitives {
            let Some(part) = parts.find(|part| tree.get::<Mesh3d>(*part).is_some()) else {
                return;
            };
            let place_in_world = tree.global_transform(part);
            let bounds = primitive.mesh.bounds();
            let bounds: Option<Aabb> = bounds.map(|bounds| bounds.transformed(&place_in_world));
            let is_huge = bounds.is_some_and(|bounds| bounds.extents().length() * 2.0 > SKY_SIZE);
            let is_far = bounds.is_some_and(|bounds| bounds.center().distance(eye) > SKY_FAR);
            seen.push((place, part, is_huge, is_far));
        }
    }
    let huge: Vec<usize> = (seen.iter())
        .filter_map(|(place, _, is_huge, _)| is_huge.then_some(*place))
        .collect();
    let belongs = |place: usize| {
        let mut above = Some(place);
        while let Some(place) = above {
            if huge.contains(&place) {
                return true;
            }
            above = source.nodes[place].parent;
        }
        false
    };
    for (place, part, _, is_far) in seen {
        if !is_far && !belongs(place) {
            tree.set_visible(part, false);
        }
    }
}
