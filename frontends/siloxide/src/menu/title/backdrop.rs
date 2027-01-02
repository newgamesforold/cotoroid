// SPDX-License-Identifier: GPL-3.0-or-later
//! The world behind the menu: the scene that the game has for it. Nothing happens in it but what loops. The numbers are
//! those of `frontends/godot/scripts/title_backdrop.gd`.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::PathBuf;

use cotoroid_frontend::session_save::read_title_sith_lord;
use cotoroid_protocol::AreaLightingView;
use glam::EulerRot;
use siloxide::asset::{LoopMode, Transform};
use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;
use siloxide::render::{
    Camera, Environment, Fog, FogKind, Glow, GlowBlend, Light, Projection, Shadow,
};
use siloxide::world::{Rig, Screen3d, SharedMaterial};

use super::{Page, Title, smoke};
use crate::area::actors::{bone, set_layers};
use crate::area::light::{self, ACTORS, Lamps};
use crate::area::materials::{is_glow, is_light_mapped};
use crate::area::models::{AreaModel, Asked, Models};
use crate::area::tiers::Tiers;
use crate::{saving, settings};

/// How long it takes to come once it is there, in seconds.
const COME: f32 = 0.6;
/// Where the camera of a menu scene is, and its angle of view, in degrees.
const HOOK: &str = "camerahook";
const HOOK_FOV: f32 = 24.0;
/// The angle of view for a scene without that place, and how far beside the middle the scene is then.
const FOV: f32 = 40.0;
const BESIDE: f32 = 0.2;
/// How far the camera drifts, in degrees and in metres.
const DRIFT: [f32; 2] = [0.6, 0.03];

/// What the camera looks at.
#[derive(Debug)]
enum Sight {
    Nothing,
    /// From a place in the scene, the way the scene looks.
    Hook(Vec3),
    /// The middle of the scene, from so far away.
    Around(Vec3, f32),
}

#[derive(Debug)]
enum State {
    /// It has not been decided yet.
    New,
    /// The scene of this name is still on its way.
    Placing(&'static str),
    There,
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
    /// The materials of the scene that have highlights.
    shiny: Vec<SharedMaterial>,
    /// What the player wants to see, as far as it has been put into effect.
    tiers: Tiers,
    state: State,
    sight: Sight,
    clock: f32,
}

/// How much of it can be seen, for what is drawn over it. A resource of the tree.
#[derive(Debug, Default)]
struct Curtain {
    shader: Option<CanvasShader>,
    seen: f32,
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
    // The brightness in the settings is for the areas.
    shown.world_gamma = false;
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
    let tiers = Tiers::read(tree);
    set_tiers(tree, &tiers);
    let backdrop = Backdrop {
        world,
        camera,
        screen,
        stage,
        models: None,
        lamps: Lamps::default(),
        shiny: Vec::new(),
        tiers,
        state: State::New,
        sight: Sight::Nothing,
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

/// Tell the lamps and the shader of surfaces what the player wants to see. Nothing else does before the first area is there, also
/// not for the characters that are made here, and the last area has left its own light behind.
fn set_tiers(tree: &mut Tree, tiers: &Tiers) {
    tree.insert_resource(tiers.lamps());
    if let Err(error) = light::set_surfaces(tree, &AreaLightingView::default(), tiers, false) {
        log::error!("could not set the light behind the menu: {error}");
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
        let params = [[size.x, size.y, curtain.seen, 0.0]];
        let material = CanvasMaterial::new(shader).with_params(&params);
        painter.canvas.set_material(Some(&material));
        painter.canvas.fill_rect(everything, Color::WHITE);
        painter.canvas.set_material(None);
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
        let tiers = Tiers::read(tree);
        if tiers != self.tiers {
            self.tiers = tiers;
            set_tiers(tree, &tiers);
            if let Some(screen) = tree.get_mut::<Screen3d>(self.screen) {
                screen.environment = scene_environment(&tiers);
            }
        }
        tree.set_visible(self.world, !is_covered);
        if is_covered {
            return;
        }
        self.go_on(tree);
        self.lamps.update(tree, &[], delta);
        self.move_camera(tree);
        let is_there = matches!(self.state, State::There) && !matches!(self.sight, Sight::Nothing);
        if let Some(title) = tree.resource_mut::<Title>() {
            title.has_world = is_there;
        }
        if let Some(curtain) = tree.resource_mut::<Curtain>() {
            let by = delta.min(0.05) / COME;
            // It comes by itself and goes with the title.
            curtain.seen = if is_there {
                (curtain.seen + by).min(seen)
            } else {
                0.0
            };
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
            State::New => self.show_scene(tree),
            State::Placing(scene) => self.place(tree, scene),
            State::There => {}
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
        if let Some(screen) = tree.get_mut::<Screen3d>(self.screen) {
            screen.environment = scene_environment(&self.tiers);
        }
        // They light what moves. The light of the rest is in its light maps.
        let lamps = [
            ([1.0, 0.93, 0.82], 1.4, [-38.0, -32.0], true),
            ([0.45, 0.7, 1.0], 1.8, [-18.0, 158.0], false),
        ];
        for (color, energy, [down, around], has_shadow) in lamps {
            let color = light::linear(Vec3::from(color));
            let beam = Light {
                layers: ACTORS,
                shadow: has_shadow.then(Shadow::default),
                ..Light::directional(Vec3::NEG_Z, color, energy)
            };
            let node = tree.spawn_3d(self.stage, "light", light::turned(down, around));
            tree.insert(node, Light3d(beam));
        }
        self.state = State::Placing(scene);
    }

    /// Put the scene there once it has come.
    fn place(&mut self, tree: &mut Tree, scene: &'static str) {
        let Some(models) = &mut self.models else {
            return;
        };
        models.begin_frame(true);
        match models.ask(tree, scene) {
            Asked::Wait => self.state = State::Placing(scene),
            Asked::Never => log::warn!("{scene} is missing behind the menu"),
            Asked::Here(model) => self.put(tree, &model),
        }
    }

    fn put(&mut self, tree: &mut Tree, model: &AreaModel) {
        let node = model.spawn(tree, self.stage, Transform::default());
        set_layers(tree, node, model, false);
        self.shiny = shine(tree, node, model);
        self.lamps.add(tree, node, model);
        smoke::light_up(tree, node, model);
        if let Err(error) = smoke::add_motes(tree, self.stage) {
            log::warn!("nothing falls through the smoke behind the menu: {error}");
        }
        play_longest(tree, node);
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

/// Give the surfaces of a scene highlights. Those of an area have none, because its lamps make none, but the two lights here do:
/// they lift the dark wall a little and draw the edges of whoever stands in front of it.
fn shine(tree: &mut Tree, node: NodeId, model: &AreaModel) -> Vec<SharedMaterial> {
    let materials = &model.model.model.materials;
    let mut made: BTreeMap<usize, SharedMaterial> = BTreeMap::new();
    for (part, _, primitive) in model.parts(tree, node) {
        let place = primitive.material;
        let Some((place, own)) = place.and_then(|place| Some((place, materials.get(place)?)))
        else {
            continue;
        };
        if is_glow(own) || is_light_mapped(own) {
            continue;
        }
        let new = match made.entry(place) {
            Entry::Occupied(known) => known.get().id(),
            Entry::Vacant(free) => match shiny(tree, part) {
                Ok(new) => free.insert(new).id(),
                Err(error) => {
                    log::warn!("{} has no highlights behind the menu: {error}", own.name);
                    continue;
                }
            },
        };
        if let Some(mesh) = tree.get_mut::<Mesh3d>(part) {
            mesh.instance.material = new;
        }
    }
    made.into_values().collect()
}

/// The material of a mesh, with highlights.
fn shiny(tree: &mut Tree, part: NodeId) -> Result<SharedMaterial, BoxError> {
    let mesh = tree.get::<Mesh3d>(part).ok_or("it is not a mesh")?;
    let id = mesh.instance.material;
    let material = tree.renderer()?.material(id);
    let mut new = material.ok_or("its material is gone")?.clone();
    new.state.specular = true;
    Ok(tree.share_material(new)?)
}

/// Black behind everything, hardly any light around, and a little fog.
fn scene_environment(tiers: &Tiers) -> Environment {
    let area = light::environment(&AreaLightingView::default(), Vec3::ZERO, tiers);
    Environment {
        background: Vec3::ZERO,
        ambient: light::linear(Vec3::new(0.32, 0.42, 0.62)) * 0.12,
        fog: Some(Fog::new(
            light::linear(Vec3::new(0.02, 0.03, 0.06)),
            FogKind::Exponential { density: 0.004 },
        )),
        // The curve and the colours are those of an area, and there is no glow where an area has none.
        glow: area.glow.is_some().then(|| Glow {
            intensity: 0.8,
            bloom: 0.06,
            threshold: 0.9,
            blend: GlowBlend::Screen,
            ..Glow::default()
        }),
        ..area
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
