// SPDX-License-Identifier: GPL-3.0-or-later
//! What everything that is seen for a moment has to do with: the game, the people in the scene and the pieces that are on
//! their way.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use cotoroid_protocol::EntityId;
use glam::Affine3A;
use siloxide::asset::{Emitter, Flow, Transform};
use siloxide::prelude::*;
use siloxide::render::{Decal, Light};
use siloxide::world::{Decal3d, Effect, EffectPart, LampKind, LampWeight, Light3d};

use super::bursts::Spray;
use super::dice::Dice;
use super::kit::{Kit, Paint, Shape, Values};
use super::marks::{Mark, Marks};
use super::palette::STUN_WHITE;
use super::powers::parts::specks;
use super::shells::Shells;
use super::skins::Skins;
use crate::area::cast::{Cast, Member};
use crate::area::ripples::Ripples;
use crate::area::tiers::Level;
use crate::play::Play;

/// How many ticks the game has in a second.
pub const TICKS: f64 = 60.0;
/// Where a chest is, and the text above a head, over someone whose body is not known.
const CHEST: f32 = 1.0;
const TOP: f32 = 1.9;
/// What lies on the ground reaches steps that are half as high or as deep as this.
const GROUND: f32 = 1.2;

/// Moves something on. It gets its age in seconds and says whether it goes on.
pub type Drive = Box<dyn FnMut(&mut Scene<'_>, f32) -> bool>;

/// Something that is shown for a while.
struct Piece {
    /// Is freed at the end.
    node: Option<NodeId>,
    age: f32,
    drive: Drive,
}

/// Tells pieces that belong together to come to an end.
#[derive(Debug, Clone, Default)]
pub struct Ends(Rc<Cell<bool>>);

impl Ends {
    pub fn end(&self) {
        self.0.set(true);
    }

    #[must_use]
    pub fn is_over(&self) -> bool {
        self.0.get()
    }
}

/// How tall someone is, by the node of the body that was measured.
#[derive(Debug, Clone, Copy)]
struct Height {
    body: NodeId,
    bottom: f32,
    height: f32,
}

/// What stays from frame to frame.
#[derive(Default)]
pub struct Shared {
    pub kit: Kit,
    pub dice: Option<Dice>,
    pub marks: Marks,
    pub skins: Skins,
    pub shells: Shells,
    /// Who has thrown what the right hand holds.
    pub thrown: BTreeSet<usize>,
    pub ripples: Ripples,
    /// The colours of the blades that people hold in their right hands.
    blade_colors: BTreeMap<usize, Vec3>,
    pieces: Vec<Piece>,
    heights: BTreeMap<usize, Height>,
}

/// A frame of the effects.
pub struct Scene<'a> {
    pub tree: &'a mut Tree,
    pub play: &'a Play,
    pub cast: &'a Cast,
    pub kit: &'a mut Kit,
    pub dice: Dice,
    /// Everything that is shown is below this node. Its time stands still while the game's does.
    pub root: NodeId,
    pub eye: Vec3,
    /// The time in the picture, in ticks of the core.
    pub now: f64,
    /// Seconds since the last frame, of the game's time.
    pub seconds: f32,
    pub marks: &'a mut Marks,
    pub ripples: &'a mut Ripples,
    pub(super) skins: &'a mut Skins,
    pub(super) shells: &'a mut Shells,
    pub(super) thrown: &'a mut BTreeSet<usize>,
    pub(super) blade_colors: &'a mut BTreeMap<usize, Vec3>,
    begun: Vec<Piece>,
    heights: &'a mut BTreeMap<usize, Height>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("pieces", &self.pieces.len())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Scene<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene")
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

impl Shared {
    /// Let everything move on, and `act` begin new things.
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        (play, cast): (&Play, &Cast),
        root: NodeId,
        (now, seconds): (f64, f32),
        act: impl FnOnce(&mut Scene<'_>),
    ) {
        let eye = tree.global_transform(cast.camera).translation.into();
        let mut scene = Scene {
            tree,
            play,
            cast,
            kit: &mut self.kit,
            dice: self.dice.unwrap_or(Dice::new(1)),
            root,
            eye,
            now,
            seconds,
            marks: &mut self.marks,
            ripples: &mut self.ripples,
            skins: &mut self.skins,
            shells: &mut self.shells,
            thrown: &mut self.thrown,
            blade_colors: &mut self.blade_colors,
            begun: Vec::new(),
            heights: &mut self.heights,
        };
        for piece in &mut self.pieces {
            piece.age += seconds;
        }
        scene.marks.advance(scene.tree, seconds);
        scene.ripples.advance(scene.tree, seconds);
        self.pieces.retain_mut(|piece| {
            let goes_on = (piece.drive)(&mut scene, piece.age);
            if !goes_on && let Some(node) = piece.node {
                scene.tree.free(node);
            }
            goes_on
        });
        act(&mut scene);
        scene.move_skins();
        scene.move_shells();
        self.dice = Some(scene.dice);
        let begun = scene.begun;
        self.pieces.extend(begun);
    }

    /// The nodes of the pieces are gone already.
    pub fn forget(&mut self, tree: &mut Tree) {
        self.skins.forget(tree);
        self.shells.forget(tree);
        self.pieces.clear();
        self.thrown.clear();
        self.marks.forget();
        self.ripples.forget();
        self.heights.clear();
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.pieces.len()
    }
}

impl Scene<'_> {
    // ---- what is shown ----

    /// How many things began in this frame.
    #[must_use]
    pub fn begun(&self) -> usize {
        self.begun.len()
    }

    /// Let something be driven from the next frame on, and free its node when it ends.
    pub fn drive(
        &mut self,
        node: impl Into<Option<NodeId>>,
        drive: impl FnMut(&mut Scene<'_>, f32) -> bool + 'static,
    ) {
        self.begun.push(Piece {
            node: node.into(),
            age: 0.0,
            drive: Box::new(drive),
        });
    }

    /// Whether the player wants all there is.
    #[must_use]
    pub fn is_ultra(&self) -> bool {
        self.kit.level >= Level::Ultra
    }

    /// Whether the player wants fewer flashes.
    #[must_use]
    pub fn is_calm(&self) -> bool {
        self.tree.comfort().fewer_flashes
    }

    /// Do something in so many seconds.
    pub fn after(&mut self, seconds: f32, act: impl FnOnce(&mut Scene<'_>) + 'static) {
        let mut act = Some(act);
        self.drive(None, move |scene, age| {
            if age < seconds {
                return true;
            }
            if let Some(act) = act.take() {
                act(scene);
            }
            false
        });
    }

    /// Show a shape.
    pub fn mesh(
        &mut self,
        shape: Shape,
        paint: Paint,
        place: Transform,
        values: &Values,
    ) -> Option<NodeId> {
        let instance = self.kit.instance(self.tree, shape, paint)?;
        let node = self.tree.spawn_3d(self.root, "effect", place);
        let mut mesh = Mesh3d::new(instance.mesh, instance.material);
        mesh.instance = instance;
        self.tree.insert(node, mesh);
        values.put(self.tree, node);
        Some(node)
    }

    /// Show a shape until `values` says no more. It gets the age in seconds, and can change the place.
    pub fn shown(
        &mut self,
        shape: Shape,
        paint: Paint,
        place: Transform,
        mut values: impl FnMut(&mut Scene<'_>, f32, &mut Transform) -> Option<Values> + 'static,
    ) {
        let mut own = place;
        let Some(first) = values(self, 0.0, &mut own) else {
            return;
        };
        let Some(node) = self.mesh(shape, paint, own, &first) else {
            return;
        };
        self.drive(node, move |scene, age| {
            let mut own = place;
            let Some(values) = values(scene, age, &mut own) else {
                return false;
            };
            values.put(scene.tree, node);
            put(scene.tree, node, own);
            true
        });
    }

    /// Lay a paint on the ground, over steps and slopes, until `values` says no more. It gets the age in seconds.
    pub fn laid(
        &mut self,
        paint: Paint,
        at: Vec3,
        across: f32,
        mut values: impl FnMut(f32) -> Option<Values> + 'static,
    ) {
        self.laid_where(paint, across, move |_, age| Some((at, values(age)?)));
    }

    /// The same for what goes about: `place` says where it is, and with which numbers.
    pub fn laid_where(
        &mut self,
        paint: Paint,
        across: f32,
        mut place: impl FnMut(&mut Scene<'_>, f32) -> Option<(Vec3, Values)> + 'static,
    ) {
        let Some((at, first)) = place(self, 0.0) else {
            return;
        };
        let Some(material) = self.kit.line(self.tree, paint) else {
            return;
        };
        let size = Vec3::new(across, GROUND, across);
        let mut decal = Decal::with_material(material, Affine3A::IDENTITY, size);
        // Not up the walls.
        decal.normal_fade = 0.6;
        let node = self.tree.spawn_3d(self.root, "effect", Transform::at(at));
        self.tree.insert(node, Decal3d(decal));
        first.put_on_ground(self.tree, node);
        self.drive(node, move |scene, age| {
            let Some((at, values)) = place(scene, age) else {
                return false;
            };
            put(scene.tree, node, Transform::at(at));
            values.put_on_ground(scene.tree, node);
            true
        });
    }

    /// Whether the player wants to see any of this. Otherwise the game's own models are shown.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.kit.level > Level::Off
    }

    /// Particles that end by themselves. They stay where they are when the place moves on.
    pub fn spray(&mut self, emitter: Emitter, paint: Paint, at: Vec3) -> Option<NodeId> {
        let part = self.particles(emitter, paint)?;
        Some(self.effect(Effect::new([part]), Transform::at(at)))
    }

    pub fn particles(&mut self, mut emitter: Emitter, paint: Paint) -> Option<EffectPart> {
        if self.kit.share(emitter.amount) == 0 {
            return None;
        }
        emitter.amount = self.kit.share(emitter.amount);
        if let Flow::Bursts { bursts, .. } = &mut emitter.flow {
            for (_, count) in bursts {
                *count = self.kit.share(*count);
            }
        }
        emitter.seed = self.dice.seed();
        let instance = self.kit.instance(self.tree, Shape::Square, paint)?;
        Some(EffectPart::particles(emitter, instance))
    }

    pub fn effect(&mut self, effect: Effect, place: Transform) -> NodeId {
        self.tree.play_effect(self.root, &Arc::new(effect), place)
    }

    /// A light that goes out over so many seconds.
    pub fn flash_light(&mut self, at: Vec3, color: Vec3, energy: f32, range: f32, seconds: f32) {
        let light = Light::omni(Vec3::ZERO, range, color, energy);
        self.effect(
            Effect::new([EffectPart::flash(light, seconds)]),
            Transform::at(at),
        );
    }

    /// A light that whoever asked for it moves and puts out.
    pub fn lamp(
        &mut self,
        parent: NodeId,
        at: Vec3,
        color: Vec3,
        energy: f32,
        range: f32,
    ) -> NodeId {
        let node = self.tree.spawn_3d(parent, "light", Transform::at(at));
        let mut light = Light::omni(Vec3::ZERO, range, color, energy);
        light.specular = 0.1;
        self.tree.insert(node, Light3d(light));
        let kind = LampKind::Effect;
        self.tree.insert(
            node,
            LampWeight {
                importance: 1.0,
                kind,
            },
        );
        node
    }

    /// Leave a mark on a surface that faces `normal`.
    pub fn mark(&mut self, mark: Mark, at: Vec3, normal: Vec3) {
        let turn = self.dice.between(0.0, std::f32::consts::TAU);
        self.mark_turned(mark, at, normal, turn);
    }

    pub fn mark_turned(&mut self, mark: Mark, at: Vec3, normal: Vec3, turn: f32) {
        self.marks
            .leave(self.tree, self.kit, self.root, mark, (at, normal, turn));
    }

    /// Leave a mark on the floor below someone.
    pub fn floor_mark(&mut self, index: usize, mark: Mark) -> Option<NodeId> {
        let turn = self.dice.between(0.0, std::f32::consts::TAU);
        let at = self.feet(index);
        self.marks
            .leave(self.tree, self.kit, self.root, mark, (at, Vec3::Y, turn))
    }

    /// Ripple the force fields that are at a place, with a few sparks there. Returns how many meshes ripple: none for a
    /// player who wants to see nothing of this.
    pub fn strike_field(&mut self, at: Vec3) -> usize {
        if !self.is_on() {
            return 0;
        }
        let struck = self.ripples.hit(self.tree, at);
        if struck > 0 && self.kit.level >= Level::Fast {
            let sparks = Spray {
                count: 8,
                speed: [0.6, 1.6],
                lift: -2.5,
                seconds: 0.6,
                ..specks(8, STUN_WHITE)
            };
            self.throw(&sparks, at);
        }
        struck
    }

    // ---- where things are ----

    #[must_use]
    pub fn index(&self, id: EntityId) -> Option<usize> {
        self.cast
            .members
            .iter()
            .position(|member| member.id == Some(id))
    }

    /// The colour of the blade in someone's right hand.
    #[must_use]
    pub fn blade_color(&self, index: usize) -> Option<Vec3> {
        self.blade_colors.get(&index).copied()
    }

    /// Whether someone is still in the game and has a body.
    #[must_use]
    pub fn is_here(&self, index: usize) -> bool {
        self.member(index)
            .is_some_and(|member| member.id.is_some() && member.body.is_some())
    }

    /// Whether someone is still in the game, with a body or without.
    #[must_use]
    pub fn is_there(&self, index: usize) -> bool {
        self.member(index).is_some_and(|member| member.id.is_some())
    }

    #[must_use]
    pub fn member(&self, index: usize) -> Option<&Member> {
        self.cast.members.get(index)
    }

    /// The ground that someone stands on.
    #[must_use]
    pub fn feet(&self, index: usize) -> Vec3 {
        self.play.position(index)
    }

    /// How high above the ground someone's chest and the text over the head are.
    pub fn heights(&mut self, index: usize) -> (f32, f32) {
        let Some(body) = self.body_height(index) else {
            return (CHEST, TOP);
        };
        (
            (body.bottom + body.height * 0.65).clamp(0.3, 3.0),
            (body.bottom + body.height).clamp(0.6, 5.0),
        )
    }

    /// How tall someone is, in metres.
    pub fn height(&mut self, index: usize) -> f32 {
        self.body_height(index).map_or(TOP, |body| body.height)
    }

    /// Measured once for each body: someone who falls does not shrink.
    fn body_height(&mut self, index: usize) -> Option<Height> {
        let body = self.cast.members.get(index)?.body.as_ref()?.node;
        if let Some(known) = self.heights.get(&index)
            && known.body == body
        {
            return Some(*known);
        }
        let bounds = self.tree.model_bounds(body)?;
        let height = bounds.max.y - bounds.min.y;
        if height < 0.05 {
            return None;
        }
        let known = Height {
            body,
            bottom: bounds.min.y - self.feet(index).y,
            height,
        };
        self.heights.insert(index, known);
        Some(known)
    }

    pub fn chest(&mut self, index: usize) -> Vec3 {
        let up = self.heights(index).0;
        self.feet(index) + Vec3::Y * up
    }

    /// Where a hook of someone's body or head is. The first that is there counts.
    pub fn hook(&mut self, index: usize, names: &[&str]) -> Option<Vec3> {
        let node = self.hook_node(index, names)?;
        Some(self.tree.global_transform(node).translation.into())
    }

    pub fn hook_node(&mut self, index: usize, names: &[&str]) -> Option<NodeId> {
        let member = self.cast.members.get(index)?;
        names.iter().find_map(|name| {
            let parts = [member.body.as_ref(), member.head.as_ref()];
            parts
                .into_iter()
                .flatten()
                .find_map(|part| part.bone(self.tree, name))
        })
    }

    /// The hand that casts, or what stands for it.
    pub fn hand(&mut self, index: usize, names: &[&str]) -> Vec3 {
        self.hook(index, names)
            .unwrap_or_else(|| self.chest(index) + self.ahead(index) * 0.35)
    }

    /// The way someone looks.
    #[must_use]
    pub fn ahead(&self, index: usize) -> Vec3 {
        let turn = self
            .play
            .stepper
            .interpolated_yaw(index, self.play.stepper.alpha())
            .unwrap_or(0.0);
        Quat::from_rotation_y(turn as f32) * Vec3::NEG_Z
    }

    /// From a place to the camera.
    #[must_use]
    pub fn to_eye(&self, from: Vec3) -> Vec3 {
        (self.eye - from).normalize_or_zero()
    }
}

/// Move a node.
pub fn put(tree: &mut Tree, node: NodeId, place: Transform) {
    if let Some(spatial) = tree.get_mut::<Spatial>(node) {
        spatial.local = place;
    }
}

/// Turned so that its -Z side looks along `way`.
#[must_use]
pub fn along(at: Vec3, way: Vec3) -> Transform {
    let up = if way.y.abs() < 0.99 { Vec3::Y } else { Vec3::X };
    let turn = glam::Affine3A::look_to_rh(Vec3::ZERO, way.normalize_or(Vec3::NEG_Z), up).inverse();
    Transform {
        rotation: Quat::from_affine3(&turn),
        ..Transform::at(at)
    }
}

/// Fast at first and then slower, by a power.
#[must_use]
pub fn ease_out(share: f32, power: f32) -> f32 {
    1.0 - (1.0 - share.clamp(0.0, 1.0)).powf(power)
}

/// From 0 to 1 between two values, softly.
#[must_use]
pub fn smooth(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A colour with more white in it.
#[must_use]
pub fn lighter(color: Vec3, share: f32) -> Vec3 {
    color.lerp(Vec3::ONE, share)
}
