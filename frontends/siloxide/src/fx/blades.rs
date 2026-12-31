// SPDX-License-Identifier: GPL-3.0-or-later
//! The blades of lightsabers: they come out and go in, shine on what is near, and leave a streak when they are swung.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_protocol::{CoreEvent, PresentationChange};
use glam::Vec4;
use serde::Deserialize;
use siloxide::asset::{ImageData, ImageSource, MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{Light, Material, MaterialId, SurfaceShader};
use siloxide::world::{LoadedModel, Rig, Trail3d};

use super::content::pixels;
use super::kit::{Kit, Paint, line_values, shader};
use super::palette::shown;
use super::scene::Scene;
use crate::area::cast::Part;
use crate::area::materials::{is_glow, notes};
use crate::area::models::AreaModel;
use crate::area::tiers::Level;
use crate::files;

const COMES: &str = "powerup";
const GOES: &str = "powerdown";
/// No more blades than this light up what is near.
const LAMPS: usize = 4;
const LAMP: f32 = 0.9;
const LAMP_REACH: f32 = 2.6;
/// How long the streak is there, in seconds.
const STREAK: f32 = 0.1;
/// A blade that moves further than this in a frame was put there, in metres.
const JUMP: f32 = 3.0;
/// From how much of its length on a blade leaves a streak.
const LONG_ENOUGH: f32 = 0.6;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct NodeNotes {
    #[serde(rename = "type")]
    kind: String,
}

/// The blade of a weapon that someone holds.
#[derive(Debug)]
struct Blade {
    weapon: NodeId,
    color: Vec3,
    /// The bone of the blade, which grows with it.
    bone: NodeId,
    streak: NodeId,
    lamp: Option<NodeId>,
    materials: Vec<MaterialId>,
    is_lit: Option<bool>,
    is_held: bool,
}

/// The blades that are held, by who holds them and whether in the left hand.
#[derive(Debug, Default)]
pub struct Blades {
    /// Never drawn, so that a loading screen can get its shader ready.
    sample: Option<MaterialId>,
    held: BTreeMap<(usize, usize), Option<Blade>>,
    /// The weapon of each that has been looked at.
    weapons: BTreeMap<(usize, usize), NodeId>,
    /// The blades of those who are gone. Their bodies are still seen for a while, with the weapons in their hands.
    left: Vec<Blade>,
    /// Whose blade a script switched without showing how it goes on or off.
    at_once: Vec<usize>,
}

impl Blades {
    /// Get the shader ready before it is needed.
    pub fn prepare(&mut self, tree: &mut Tree, kit: &mut Kit) {
        if self.sample.is_none() {
            let made = blade_shader()
                .and_then(|shader| Ok(tree.renderer()?.create_material(Material::new(&shader))));
            self.sample = kit.checked(made);
        }
    }

    /// The weapons are gone already.
    pub fn forget(&mut self, tree: &mut Tree) {
        let held = std::mem::take(&mut self.held).into_values().flatten();
        for blade in held.chain(std::mem::take(&mut self.left)) {
            drop_materials(tree, &blade.materials);
        }
        self.weapons.clear();
        self.at_once.clear();
    }

    /// How many blades are lit.
    #[must_use]
    pub fn lit(&self) -> usize {
        let blades = self.held.values().flatten();
        blades.filter(|blade| blade.is_lit == Some(true)).count()
    }

    /// The colour of the blade that someone holds.
    #[must_use]
    pub fn color(&self, index: usize, side: usize) -> Option<Vec3> {
        Some(self.held.get(&(index, side))?.as_ref()?.color)
    }

    /// The colours of all the blades in right hands.
    #[must_use]
    pub fn colors(&self) -> BTreeMap<usize, Vec3> {
        let right = self.held.iter().filter(|((_, side), _)| *side == 0);
        right
            .filter_map(|((index, _), blade)| Some((*index, blade.as_ref()?.color)))
            .collect()
    }

    pub fn see(&mut self, scene: &Scene<'_>, events: &[CoreEvent]) {
        for event in events {
            if let CoreEvent::Presentation { change, .. } = event
                && let PresentationChange::Lightsaber {
                    entity, transition, ..
                } = change
                && let Some(index) = scene.index(*entity)
            {
                self.at_once.retain(|own| *own != index);
                if !transition {
                    self.at_once.push(index);
                }
            }
        }
    }

    pub fn advance(&mut self, scene: &mut Scene<'_>) {
        let hands = scene.cast.members.iter().enumerate();
        let hands = hands.flat_map(|(index, member)| {
            let sides = member.hands.iter().enumerate();
            sides.filter_map(move |(side, part)| Some(((index, side), part.clone()?)))
        });
        let hands: BTreeMap<(usize, usize), Part> = hands.collect();
        let tree = &mut *scene.tree;
        self.held.retain(|key, blade| {
            let stays = hands.get(key).map(|part| part.node) == self.weapons.get(key).copied();
            if !stays {
                self.left.extend(blade.take());
            }
            stays
        });
        // What is drawn needs its materials for as long as it is there.
        self.left.retain(|blade| {
            let is_there = tree.contains(blade.weapon);
            if !is_there {
                drop_materials(tree, &blade.materials);
            }
            is_there
        });
        for (key, part) in hands {
            if !self.held.contains_key(&key) {
                let lamps = self.held.values().flatten();
                let lamps = lamps.filter(|blade| blade.lamp.is_some()).count();
                let stepper = &scene.play.stepper;
                let name = match key.1 {
                    0 => stepper.entity_right_weapon_model(key.0),
                    _ => stepper.entity_left_weapon_model(key.0),
                };
                let file = name.and_then(|name| scene.play.models.get(name));
                let blade = dress(scene, &part, file.map(PathBuf::as_path), lamps < LAMPS);
                self.held.insert(key, blade);
                self.weapons.insert(key, part.node);
            }
            let Some(Some(blade)) = self.held.get_mut(&key) else {
                continue;
            };
            let stepper = &scene.play.stepper;
            let is_lit = match stepper.entity_saber_override(key.0) {
                0 => false,
                1 => true,
                _ => stepper.entity_weapon_ready(key.0),
            };
            let is_held = stepper.clock_is_held();
            let at_once = self.at_once.contains(&key.0);
            switch(scene.tree, blade, is_lit, is_held, at_once);
            shine(scene.tree, blade);
        }
        self.at_once.clear();
    }
}

/// Remove what a blade was drawn with.
pub(crate) fn drop_materials(tree: &mut Tree, materials: &[MaterialId]) {
    if let Ok(renderer) = tree.renderer() {
        for material in materials {
            renderer.remove_material(*material);
        }
    }
}

/// Where in the clip for the other way a blade begins that turns back: with the same length that it has now.
fn turned(position: f32, length: f32, other: f32) -> f32 {
    if length <= 0.0 {
        return 0.0;
    }
    (1.0 - (position / length).clamp(0.0, 1.0)) * other
}

/// Let the blade come out or go in.
fn switch(tree: &mut Tree, blade: &mut Blade, is_lit: bool, is_held: bool, at_once: bool) {
    let Some(rig) = tree.get_mut::<Rig>(blade.weapon) else {
        return;
    };
    let player = &mut rig.player;
    let clip = if is_lit { COMES } else { GOES };
    let length = player.clip(clip).map_or(0.0, |clip| clip.duration);
    if blade.is_lit != Some(is_lit) {
        let start = match player.current() {
            // A weapon that was not there before is as it should be from the start.
            _ if blade.is_lit.is_none() || at_once => length,
            Some(now) if player.position() < now.duration => {
                turned(player.position(), now.duration, length)
            }
            _ => 0.0,
        };
        // It has both clips, or it would not be a blade.
        _ = player.play(clip);
        player.seek(start);
        blade.is_lit = Some(is_lit);
        blade.is_held = false;
    }
    if is_held != blade.is_held {
        if is_held {
            player.pause();
        } else {
            player.resume();
        }
        blade.is_held = is_held;
    }
}

fn shine(tree: &mut Tree, blade: &Blade) {
    let scale = |node| {
        let (scale, _, _) = tree.global_transform(node).to_scale_rotation_translation();
        scale.abs().max_element()
    };
    let out = (scale(blade.bone) / scale(blade.weapon).max(1e-3)).clamp(0.0, 1.0);
    let is_on = blade.is_lit == Some(true) && out > 0.05 && tree.is_shown(blade.weapon);
    if let Some(streak) = tree.get_mut::<Trail3d>(blade.streak) {
        streak.emitting = is_on && out >= LONG_ENOUGH;
    }
    if let Some(lamp) = blade.lamp {
        tree.set_visible(lamp, is_on);
        if let Some(light) = tree.get_mut::<siloxide::world::Light3d>(lamp) {
            light.0.energy = LAMP * out;
        }
    }
}

/// What the looks of a lightsaber are made from.
struct Saber {
    /// The node of its blade, the shape of that and its material.
    blade: usize,
    mesh: usize,
    material: Option<usize>,
    color: Vec3,
}

fn is_blade(model: &LoadedModel, node: usize) -> bool {
    let node = &model.model.nodes[node];
    let own: NodeNotes = notes(node.extras.as_deref());
    own.kind == "saber" && node.mesh.is_some()
}

/// `None` if the weapon is no lightsaber.
fn saber(model: &LoadedModel, file: Option<&Path>) -> Option<Saber> {
    model.player.clip(COMES)?;
    model.player.clip(GOES)?;
    let nodes = &model.model.nodes;
    let blade = (0..nodes.len()).find(|node| is_blade(model, *node))?;
    let mesh = nodes[blade].mesh?;
    let material = model.model.meshes[mesh].primitives.first()?.material;
    Some(Saber {
        blade,
        mesh,
        material,
        color: color(model, material, file),
    })
}

/// Put the materials of a blade and its glow on the weapon at `node`. Returns what was made; `keep` says what of it can
/// be used.
fn paint(
    tree: &mut Tree,
    node: NodeId,
    model: &LoadedModel,
    saber: &Saber,
    mut keep: impl FnMut(Result<MaterialId, BoxError>) -> Option<MaterialId>,
) -> Vec<MaterialId> {
    let mut materials = Vec::new();
    // The weapon's meshes are below it, in the order of its nodes.
    let below: Vec<NodeId> = tree.children(node).to_vec();
    let mut below = below
        .into_iter()
        .filter(|node| tree.get::<Mesh3d>(*node).is_some())
        .collect::<Vec<_>>()
        .into_iter();
    for (place, own) in model.model.nodes.iter().enumerate() {
        let Some(mesh) = own.mesh else { continue };
        for piece in &model.model.meshes[mesh].primitives {
            let Some(child) = below.next() else { break };
            let material = piece
                .material
                .and_then(|own| model.model.materials.get(own));
            if !is_blade(model, place) && !material.is_some_and(is_glow) {
                continue;
            }
            let texture = piece.material.or(saber.material);
            let made = blade_material(tree, model, &piece.mesh, texture, saber.color);
            if let Some(id) = keep(made) {
                materials.push(id);
                if let Some(mesh) = tree.get_mut::<Mesh3d>(child) {
                    mesh.instance.material_override = Some(id);
                }
            }
        }
    }
    materials
}

/// The light of a blade makes no highlights: it is long, and the light is one point.
fn no_glint(tree: &mut Tree, lamp: NodeId) {
    if let Some(light) = tree.get_mut::<siloxide::world::Light3d>(lamp) {
        light.0.specular = 0.0;
    }
}

/// Give a lightsaber that is only shown, such as on a page, the looks that it has in an area, lit from the start. Returns
/// the materials that were made, which are to be removed once the weapon is gone. Nothing for other weapons.
pub(crate) fn show_lit(tree: &mut Tree, node: NodeId, model: &AreaModel) -> Vec<MaterialId> {
    let own = &model.model;
    let Some(saber) = saber(own, Some(&model.file)) else {
        return Vec::new();
    };
    let materials = paint(tree, node, own, &saber, |made| {
        made.inspect_err(|error| log::warn!("a blade keeps its own looks: {error}"))
            .ok()
    });
    let shape = own.model.meshes[saber.mesh].primitives.first();
    let bone = tree.bone_node(node, &own.model.nodes[saber.blade].name);
    if let (Some(bone), Some(ends)) = (bone, shape.and_then(|shape| ends(&shape.mesh))) {
        let place = Transform::at((ends[0] + ends[1]) / 2.0);
        let lamp = tree.spawn_3d(bone, "light", place);
        let color = super::scene::lighter(saber.color, 0.1);
        let light = Light::omni(Vec3::ZERO, LAMP_REACH, color, LAMP);
        tree.insert(lamp, siloxide::world::Light3d(light));
        no_glint(tree, lamp);
    }
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        let length = rig.player.clip(COMES).map_or(0.0, |clip| clip.duration);
        // It has the clip, or it would not be a blade.
        _ = rig.player.play(COMES);
        rig.player.seek(length);
    }
    materials
}

/// Give a lightsaber its looks. `None` if the weapon is none.
fn dress(scene: &mut Scene<'_>, part: &Part, file: Option<&Path>, has_lamp: bool) -> Option<Blade> {
    let model = &part.model.model;
    let saber = saber(model, file)?;
    let shape = model.model.meshes[saber.mesh].primitives.first()?;
    let color = saber.color;
    let kit = &mut *scene.kit;
    let materials = paint(scene.tree, part.node, model, &saber, |made| {
        kit.checked(made)
    });
    let ends = ends(&shape.mesh)?;
    let bone = scene
        .tree
        .bone_node(part.node, &model.model.nodes[saber.blade].name)?;
    let edge = core(&shape.mesh, ends);
    let streak = streak(scene.tree, scene.kit, bone, edge, color)?;
    let lamp = has_lamp.then(|| {
        let middle = (ends[0] + ends[1]) / 2.0;
        let color = super::scene::lighter(color, 0.1);
        let lamp = scene.lamp(bone, middle, color, LAMP, LAMP_REACH);
        no_glint(scene.tree, lamp);
        lamp
    });
    Some(Blade {
        weapon: part.node,
        color,
        bone,
        streak,
        lamp,
        materials,
        is_lit: None,
        is_held: false,
    })
}

fn streak(
    tree: &mut Tree,
    kit: &mut Kit,
    bone: NodeId,
    edge: [Vec3; 2],
    color: Vec3,
) -> Option<NodeId> {
    if kit.level < Level::Fast {
        return None;
    }
    let bright = Vec4::new(1.4 * 0.85, 0.0, 0.0, 0.0);
    let material = kit.line(tree, Paint::Swing)?;
    let node = tree.spawn_3d(bone, "streak", Transform::IDENTITY);
    let mut trail = Trail3d::new(material, edge, STREAK);
    trail.values = line_values(color.extend(1.0), bright);
    trail.jump = JUMP;
    trail.emitting = false;
    tree.insert(node, trail);
    Some(node)
}

fn bounds(mesh: &MeshData) -> Option<[Vec3; 2]> {
    let mut points = mesh.positions.iter().map(|point| Vec3::from(*point));
    let first = points.next()?;
    Some(points.fold([first; 2], |[low, high], point| {
        [low.min(point), high.max(point)]
    }))
}

/// The hilt's end of a blade and its tip, in the space of its node.
fn ends(mesh: &MeshData) -> Option<[Vec3; 2]> {
    let [low, high] = bounds(mesh)?;
    let axis = (high - low).max_position();
    let middle = (low + high) / 2.0;
    let (mut a, mut b) = (middle, middle);
    (a[axis], b[axis]) = (low[axis], high[axis]);
    Some(if a.length() <= b.length() {
        [a, b]
    } else {
        [b, a]
    })
}

/// The ends of what shines brightly in a blade. A flat piece is drawn as a rod with round ends, and beyond the rod's middle line
/// there is only its glow. A streak as long as the whole piece would stick out of the tip.
fn core(mesh: &MeshData, [hilt, tip]: [Vec3; 2]) -> [Vec3; 2] {
    let Some(strip) = Strip::of(mesh) else {
        return [hilt, tip];
    };
    let glow = (tip - hilt).normalize_or_zero() * strip.side.w.min(strip.way.w);
    [hilt + glow, tip - glow]
}

/// A flat piece of a blade: its middle, its long and its short axis with half its size along them, and where in its picture the
/// middle of the blade and its edge are.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Strip {
    middle: Vec3,
    way: Vec4,
    side: Vec4,
    across: Vec4,
}

impl Strip {
    fn of(mesh: &MeshData) -> Option<Self> {
        let [low, high] = bounds(mesh)?;
        let size = high - low;
        let mut order = [0, 1, 2];
        order.sort_by(|a, b| size[*b].total_cmp(&size[*a]));
        let [long, wide, thin] = order;
        if size[wide] <= 0.0 || size[thin] > size[wide] * 0.05 {
            return None;
        }
        let middle = (low + high) / 2.0;
        let axis = |axis: usize| Vec3::AXES[axis].extend(size[axis] / 2.0);
        let across = across(mesh, middle, [long, wide], size / 2.0)?;
        Some(Self {
            middle,
            way: axis(long),
            side: axis(wide),
            across,
        })
    }
}

fn across(mesh: &MeshData, middle: Vec3, [long, wide]: [usize; 2], half: Vec3) -> Option<Vec4> {
    if mesh.uvs.len() != mesh.positions.len() {
        return None;
    }
    let points = || {
        let places = mesh
            .positions
            .iter()
            .map(|point| Vec3::from(*point) - middle);
        places.zip(mesh.uvs.iter().map(|uv| Vec2::from(*uv)))
    };
    // Its ends are often rounded in the picture, so only what lies between them counts.
    let mean = |takes: &dyn Fn(f32) -> bool| {
        let own = points().filter(|(point, _)| point[long].abs() <= half[long] * 0.5);
        let own = own.filter(|(point, _)| takes(point[wide] / half[wide]));
        let (sum, count) = own.fold((Vec2::ZERO, 0.0), |(sum, n), (_, uv)| (sum + uv, n + 1.0));
        (count > 0.0).then(|| sum / count)
    };
    if let (Some(inner), Some(edge)) = (mean(&|w| w.abs() < 0.1), mean(&|w| w > 0.9)) {
        return Some(Vec4::from((inner, edge - inner)));
    }
    // Without points in the middle: the coordinate that goes with the width.
    let count = mesh.positions.len() as f32;
    let (sum_at, sum_uv) = points().fold((0.0, Vec2::ZERO), |(at, all), (point, uv)| {
        (at + point[wide], all + uv)
    });
    let (mean_at, mean_uv) = (sum_at / count, sum_uv / count);
    let mut both = Vec2::ZERO;
    let mut squares = Vec2::ZERO;
    let mut widths = 0.0;
    let (mut low, mut high) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for (point, uv) in points() {
        let (d, w) = (uv - mean_uv, point[wide] - mean_at);
        both += d * w;
        squares += d * d;
        widths += w * w;
        (low, high) = (low.min(uv), high.max(uv));
    }
    let match_of = |axis: usize| both[axis].abs() / (squares[axis] * widths).max(1e-12).sqrt();
    let axis = if match_of(1) > match_of(0) { 1 } else { 0 };
    if match_of(axis) <= 0.5 {
        return None;
    }
    let mut edge = Vec2::ZERO;
    edge[axis] = (high[axis] - low[axis]) / 2.0;
    Some(Vec4::from(((low + high) / 2.0, edge)))
}

fn blade_shader() -> Result<SurfaceShader, BoxError> {
    shader("blade.wgsl", include_str!("shaders/blade.wgsl"), &[])
}

fn blade_material(
    tree: &mut Tree,
    model: &LoadedModel,
    mesh: &MeshData,
    material: Option<usize>,
    color: Vec3,
) -> Result<MaterialId, BoxError> {
    let picture = material
        .and_then(|own| model.model.materials.get(own)?.base_color_texture)
        .and_then(|usage| model.textures.get(usage.texture));
    let shader = blade_shader()?;
    let mut made = Material::new(&shader).with("color", color.extend(1.0))?;
    if let Some((picture, _)) = picture {
        made.set("picture", picture)?;
        made.set("has_picture", 1.0)?;
    }
    if let Some(strip) = Strip::of(mesh) {
        made.set("middle", strip.middle.extend(1.0))?;
        made.set("way", strip.way)?;
        made.set("side", strip.side)?;
        made.set("across", strip.across)?;
    }
    Ok(tree.renderer()?.create_material(made))
}

/// The colour of a blade: that of its picture, else of its material, else blue.
fn color(model: &LoadedModel, material: Option<usize>, file: Option<&Path>) -> Vec3 {
    let material = material.and_then(|own| model.model.materials.get(own));
    let picture = material
        .and_then(|material| material.base_color_texture)
        .and_then(|usage| model.model.textures.get(usage.texture))
        .and_then(|texture| match &texture.source {
            ImageSource::File(name) => files::read(&file?.parent()?.join(name)).ok(),
            ImageSource::Embedded(bytes) => Some(bytes.to_vec()),
        });
    picture
        .and_then(|bytes| brightest(ImageData::decode(&bytes).ok()?))
        .or_else(|| {
            let [r, g, b, _] = material?.base_color;
            let most = r.max(g).max(b);
            (most > 0.1 && r.min(g).min(b) < 0.9).then(|| Vec3::new(r, g, b) / most)
        })
        .unwrap_or(shown(0.3, 0.55, 1.0))
}

/// The strongest colour among the bright pixels of a picture, as bright as it can be.
fn brightest(picture: ImageData) -> Option<Vec3> {
    let (width, height, pixels) = pixels(picture)?;
    let step = |size: usize| (size / 8).max(1);
    let rows = (0..height).step_by(step(height));
    let places = rows.flat_map(|y| (0..width).step_by(step(width)).map(move |x| y * width + x));
    let most = |[r, g, b]: [f32; 3]| r.max(g).max(b);
    let score =
        |[r, g, b]: [f32; 3]| (most([r, g, b]) - r.min(g).min(b)) * 0.7 + most([r, g, b]) * 0.3;
    let best = places
        .map(|place| pixels[place])
        .filter(|pixel| most(*pixel) > 0.1)
        .max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    let [r, g, b] = best.map(|part| part / most(best));
    Some(shown(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blade_that_turns_back_goes_on_from_its_length() {
        assert_eq!(turned(0.0, 0.5, 1.0), 1.0);
        assert_eq!(turned(0.25, 0.5, 1.0), 0.5);
        assert_eq!(turned(0.5, 0.5, 1.0), 0.0);
        assert_eq!(turned(0.0, 0.0, 1.0), 0.0);
    }

    #[test]
    fn a_flat_piece_knows_its_middle_and_its_edge() {
        let mut mesh = MeshData::default();
        for y in [0.1, 1.1] {
            for (x, u) in [(-0.05, 0.0), (0.05, 1.0)] {
                mesh.positions.push([x, y, 0.0]);
                mesh.uvs.push([u, y]);
            }
        }
        let strip = Strip::of(&mesh).unwrap();
        assert!(strip.middle.distance(Vec3::Y * 0.6) < 1e-5);
        assert!(strip.way.distance(Vec4::new(0.0, 1.0, 0.0, 0.5)) < 1e-5);
        assert!(strip.side.distance(Vec4::new(1.0, 0.0, 0.0, 0.05)) < 1e-5);
        assert!(strip.across.distance(Vec4::new(0.5, 0.6, 0.5, 0.0)) < 1e-5);
        assert_eq!(ends(&mesh), Some([Vec3::Y * 0.1, Vec3::Y * 1.1]));
        // A round one stays as it is.
        mesh.positions.push([0.0, 0.5, 0.05]);
        mesh.uvs.push([0.5, 0.5]);
        assert_eq!(Strip::of(&mesh), None);
        let whole = [Vec3::Y * 0.1, Vec3::Y * 1.1];
        assert_eq!(core(&mesh, whole), whole);
    }

    #[test]
    fn a_streak_does_not_stick_out_of_the_tip() {
        let mut mesh = MeshData::default();
        for y in [0.1, 1.1] {
            for (x, u) in [(-0.05, 0.0), (0.05, 1.0)] {
                mesh.positions.push([x, y, 0.0]);
                mesh.uvs.push([u, y]);
            }
        }
        // The round ends of the glow are as long as it is wide to each side.
        let [hilt, tip] = core(&mesh, ends(&mesh).unwrap());
        assert!(hilt.distance(Vec3::Y * 0.15) < 1e-5);
        assert!(tip.distance(Vec3::Y * 1.05) < 1e-5);
    }
}
