// SPDX-License-Identifier: GPL-3.0-or-later
//! Everyone and everything that is in an area, as the core says.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_frontend::session::texture_file;
use cotoroid_frontend::stepper::Stepper;
use cotoroid_frontend::stepper::turning::{
    TELEPORT_SNAP_M, TURN_ENTRY_RAD, tilt_blend, tilt_target, turn_remaining, turn_step,
};
use cotoroid_protocol::EntityKind;
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::render::ShadowCasting;
use siloxide::world::{PickArea3d, Rig, SharedPicture, Walls3d};

use super::cast::{Member, Part};
use super::clips::{self, Choice, Driver, Wanted};
use super::halo::Kind;
use super::light::{ACTORS, BAKED, Lamps, PEOPLE, SHADED, THINGS};
use super::materials::{is_light_mapped, notes};
use super::models::{AreaModel, Asked, AskedPicture, Models, is_set};
use super::orbit::{DOOR, SWINGING};
use super::shadows::lay_patch;
use super::sprites;
use super::tiers::Tiers;
use crate::fx::Effects;
use crate::people::{Covering, OnStage, body_aim};
use crate::play::Play;

/// How fast someone may run between two frames without being taken for someone who was put elsewhere.
const FASTEST_RUN: f32 = 12.0;
/// How long a door swings open before one can see through it, in seconds.
const DOOR_SWING: f32 = 1.0;

/// How much one sees of someone whom the leader goes through, and how long it takes until then, in seconds.
const PASSED: (f32, f32) = (0.38, 0.2);
/// And afterwards.
const WHOLE: (f32, f32) = (1.0, 0.3);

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
    /// What the head wears.
    gear: Option<Worn>,
    /// The face of someone on the dark side, and the head that shows it.
    face: Option<(NodeId, PathBuf)>,
    body_picture: Sought,
    face_picture: Sought,
    hands: [Option<Worn>; 2],
    body_clips: Driver,
    head_clips: Driver,
    /// The facing that is drawn. It turns after the core's.
    yaw: Option<f32>,
    /// Where the core had it in the last frame.
    was_at: Vec3,
    turning: Option<&'static str>,
    tilt: Option<[f32; 4]>,
    open_for: f32,
    /// The leader is going through whoever this is, who can be seen through as long.
    is_passed: bool,
    /// Its model is not there yet.
    pub waits: bool,
}

/// What actors need to know about their surroundings.
pub struct Scene<'a> {
    pub play: &'a Play,
    pub models: &'a mut Models,
    pub lamps: &'a mut Lamps,
    pub tiers: Tiers,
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

/// Whether the clip of a scene places someone. The core knows first when the scene is over.
fn is_on_stage(tree: &Tree, stepper: &Stepper, index: usize) -> bool {
    stepper.entity_is_staged(index)
        && tree
            .resource::<OnStage>()
            .is_some_and(|stage| stage.0.contains(&index))
}

/// Say what lights each mesh of a model that has just been put into the scene: the lamps, or its light map alone. What is put on it
/// later says so itself.
pub fn set_layers(tree: &mut Tree, node: NodeId, model: &AreaModel, is_room: bool) {
    for (part, bone, mesh) in model.parts(tree, node) {
        let parts = &model.model.model;
        let material = mesh.material.and_then(|index| parts.materials.get(index));
        let has_light = material.is_some_and(is_light_mapped);
        let shown: MeshNotes = notes(parts.nodes[bone].extras.as_deref());
        let Some(own) = tree.get_mut::<Mesh3d>(part) else {
            continue;
        };
        own.instance.layers = match (has_light, is_room) {
            (true, true) => BAKED | SHADED,
            (true, false) => BAKED,
            (false, _) => THINGS,
        };
        // Signs, grates and the like of a room only throw a shadow if the original lets them.
        if is_room && !has_light && !shown.mesh.is_some_and(|mesh| is_set(&mesh.shadow)) {
            own.instance.shadow = ShadowCasting::Off;
        }
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
struct MeshNotes {
    mesh: Option<MeshShadow>,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
struct MeshShadow {
    shadow: serde_json::Value,
}

impl Actor {
    pub fn new(tree: &mut Tree, parent: NodeId, index: usize, kind: EntityKind) -> Self {
        let holder = tree.spawn_3d(parent, &format!("entity {index}"), Transform::default());
        let actor = Self {
            holder,
            kind,
            wears: (String::new(), None),
            body: None,
            model: None,
            head: None,
            gear: None,
            face: None,
            body_picture: Sought::default(),
            face_picture: Sought::default(),
            hands: [None, None],
            body_clips: Driver::default(),
            head_clips: Driver::default(),
            yaw: None,
            was_at: Vec3::ZERO,
            turning: None,
            tilt: None,
            open_for: 0.0,
            is_passed: false,
            waits: false,
        };
        actor.set_area(tree);
        actor
    }

    /// What others may know of it.
    pub fn member(&self) -> Member {
        let part = |worn: &Option<Worn>| {
            let worn = worn.as_ref()?;
            Some(Part {
                node: worn.node?,
                model: worn.model.clone()?,
            })
        };
        Member {
            id: None,
            holder: self.holder,
            body: self
                .body
                .zip(self.model.clone())
                .map(|(node, model)| Part { node, model }),
            head: part(&self.head),
            hands: [part(&self.hands[0]), part(&self.hands[1])],
            clip: self.body_clips.clip().map(str::to_owned),
        }
    }

    /// Whether there is anything to see of it. Some things of the game are only there to be used.
    pub fn can_be_seen(&self, tree: &Tree) -> bool {
        self.body
            .is_some_and(|body| tree.model_bounds(body).is_some())
    }

    /// Let the mouse find it where it stands, as long as there is nothing to see of it.
    fn set_area(&self, tree: &mut Tree) {
        if self.can_be_seen(tree) {
            tree.remove::<PickArea3d>(self.holder);
        } else {
            tree.insert(self.holder, self.halo_kind().area());
        }
    }

    pub fn halo_kind(&self) -> Kind {
        match self.kind {
            EntityKind::Door => Kind::Door,
            _ if self.is_someone() => Kind::Creature,
            _ => Kind::Thing,
        }
    }

    pub fn is_someone(&self) -> bool {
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
            if let (Some(body), Some(model)) = (self.body, &self.model) {
                model.stand(tree, body, 0);
            }
            self.waits = false;
            return;
        }
        self.dress(tree, scene, index);
        self.place(tree, scene, index);
        self.animate(tree, stepper, index);
        self.set_walls(tree, scene, index);
        self.let_pass(tree, stepper.entity_passed_through(index));
    }

    /// Nobody stands in the leader's way: whoever would is gone through, and can be seen through meanwhile.
    fn let_pass(&mut self, tree: &mut Tree, is_passed: bool) {
        let rig = self.body.and_then(|body| tree.get_mut::<Rig>(body));
        if let Some(rig) = rig.filter(|_| is_passed != self.is_passed) {
            let (opacity, seconds) = if is_passed { PASSED } else { WHOLE };
            rig.whole.fade(opacity, seconds);
            self.is_passed = is_passed;
        }
    }

    /// Leave the body, with all that is on it, to whoever asks for it. It stays where it is in the scene, on a node of its own.
    pub fn leave_body(&mut self, tree: &mut Tree) -> Option<NodeId> {
        let body = self.body.take()?;
        let above = tree.parent(self.holder)?;
        let place = tree.get::<Spatial>(self.holder)?.local;
        let left = tree.spawn_3d(above, "what is left", place);
        tree.reparent(body, left);
        self.wears = (String::new(), None);
        self.model = None;
        self.head = None;
        self.gear = None;
        self.face = None;
        self.hands = [None, None];
        self.body_clips = Driver::default();
        self.head_clips = Driver::default();
        self.is_passed = false;
        self.set_area(tree);
        Some(left)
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
        let file = picture
            .as_ref()
            .and_then(|name| self.body_picture.file(&scene.play.cache_dir, name));
        let shown = self.wears.1.as_ref().filter(|_| self.wears.0 == name);
        let file = or_shown(picture.is_some(), file, shown);
        let wears = (name, file);
        if self.model.is_none() || wears != self.wears {
            // What it wore before is shown until the new clothes are there.
            let model = match scene.models.ask(tree, &wears.0) {
                Asked::Wait => {
                    self.waits = true;
                    return;
                }
                Asked::Never => {
                    self.waits = false;
                    return;
                }
                Asked::Here(model) => model,
            };
            let picture = match &wears.1 {
                None => None,
                Some(path) => match scene.models.ask_picture(tree, path) {
                    AskedPicture::Wait => {
                        self.waits = true;
                        return;
                    }
                    AskedPicture::Here(picture) => Some(picture),
                    AskedPicture::Never => None,
                },
            };
            self.put_on(
                tree,
                (&mut *scene.lamps, &scene.tiers),
                model,
                wears,
                picture.as_ref(),
            );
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
                // What it wore went with it.
                self.gear = None;
            }
            self.dress_head(tree, scene, index);
        }
        let clip = if is_on_stage(tree, stepper, index) {
            let staged = stepper.entity_staged_view(index);
            staged.and_then(|view| view.clip.as_deref())
        } else {
            self.body_clips.clip()
        };
        let shows = !stepper.entity_weapons_hidden(index)
            && !clip.is_some_and(|clip| stepper.clip_hides_held_items(clip));
        let held = [
            stepper.entity_right_weapon_model(index),
            stepper.entity_left_weapon_model(index),
        ];
        let effects = tree.resource::<Effects>();
        let is_thrown = effects.is_some_and(|effects| effects.is_thrown(index));
        for ((slot, name), hook) in self.hands.iter_mut().zip(held).zip(["rhand", "lhand"]) {
            self.waits |= hang(tree, scene.models, slot, (body, &model, hook), name);
            if let Some(node) = slot.as_ref().and_then(|weapon| weapon.node) {
                tree.set_visible(node, shows && !(is_thrown && hook == "rhand"));
            }
        }
    }

    /// Give the head the mask that it wears, and the face that goes with what its owner did.
    fn dress_head(&mut self, tree: &mut Tree, scene: &mut Scene<'_>, index: usize) {
        let stepper = &scene.play.stepper;
        let head = self.head.as_ref();
        let Some((name, node, model)) =
            head.and_then(|head| Some((head.name.as_str(), head.node?, head.model.clone()?)))
        else {
            self.gear = None;
            return;
        };
        let wears = stepper.entity_head_gear_model(index);
        let hook = (node, &*model, "gogglehook");
        self.waits |= hang(tree, scene.models, &mut self.gear, hook, wears.as_deref());
        if let Some(gear) = self.gear.as_ref().and_then(|gear| gear.node) {
            tree.set_visible(gear, !stepper.entity_head_gear_hidden(index));
        }
        let stage = stepper.dark_stage(index);
        let wanted = (stage > 0)
            .then(|| {
                let looks = scene.play.audio.dark_looks();
                looks.head_texture(stepper.sheet_appearance(index)?, name, stage)
            })
            .flatten();
        let face = wanted.and_then(|face| self.face_picture.file(&scene.play.cache_dir, face));
        let shown = self.face.as_ref().filter(|(head, _)| *head == node);
        let shown = shown.map(|(_, file)| file);
        let face = or_shown(wanted.is_some(), face, shown);
        if shown == face.as_ref() {
            return;
        }
        let picture = match &face {
            None => None,
            Some(file) => match scene.models.ask_picture(tree, file) {
                AskedPicture::Wait => {
                    self.waits = true;
                    return;
                }
                AskedPicture::Here(picture) => Some(picture),
                AskedPicture::Never => None,
            },
        };
        if let Some(own) = model.main_picture {
            tree.change_picture(node, own, picture.as_ref());
        }
        self.face = face.map(|file| (node, file));
    }

    fn put_on(
        &mut self,
        tree: &mut Tree,
        (lamps, tiers): (&mut Lamps, &Tiers),
        model: Arc<AreaModel>,
        wears: (String, Option<PathBuf>),
        picture: Option<&SharedPicture>,
    ) {
        let body = match self.body {
            Some(body) => {
                if self
                    .model
                    .as_ref()
                    .is_none_or(|worn| !Arc::ptr_eq(worn, &model))
                {
                    tree.change_model(body, &model.model);
                    tree.remove::<Walls3d>(body);
                    model.dress(tree, body);
                    self.let_go_without_a_hook(tree, &model);
                }
                body
            }
            None => model.spawn(tree, self.holder, Transform::default()),
        };
        let whole = match (self.is_someone(), model.light_mapped) {
            (true, _) => Some(PEOPLE),
            (false, true) => None,
            (false, false) => Some(THINGS),
        };
        if let Some(rig) = tree.get_mut::<Rig>(body)
            && rig.whole.layers.is_none()
        {
            rig.whole.layers = whole;
        }
        if whole.is_none() {
            set_layers(tree, body, &model, false);
        }
        if self.is_someone() {
            lay_patch(tree, body, tiers);
        }
        for own in &model.cloth {
            tree.change_picture(body, *own, picture);
        }
        if self.body.is_none() {
            lamps.add(tree, body, &model);
        }
        if self
            .model
            .as_ref()
            .is_none_or(|worn| !Arc::ptr_eq(worn, &model))
        {
            let layers = if model.light_mapped { BAKED } else { ACTORS };
            sprites::attach(tree, body, &model, layers);
        }
        self.body = Some(body);
        self.model = Some(model);
        self.wears = wears;
        self.set_area(tree);
    }

    /// Free what hangs where another body has no place for it: the engine has moved it to some other bone.
    fn let_go_without_a_hook(&mut self, tree: &mut Tree, model: &AreaModel) {
        let has = |hook: &str| {
            let mut bones = model.model.model.nodes.iter();
            bones.any(|bone| bone.name.eq_ignore_ascii_case(hook))
        };
        let [right, left] = &mut self.hands;
        for (slot, hook) in [
            (&mut self.head, "headhook"),
            (right, "rhand"),
            (left, "lhand"),
        ] {
            if !has(hook)
                && let Some(node) = slot.take().and_then(|worn| worn.node)
            {
                tree.free(node);
            }
        }
        if self.head.is_none() {
            // What it wore went with it.
            self.gear = None;
        }
    }

    fn place(&mut self, tree: &mut Tree, scene: &Scene<'_>, index: usize) {
        let stepper = &scene.play.stepper;
        let Some(view) = stepper.entity_view(index) else {
            return;
        };
        if is_on_stage(tree, stepper, index) {
            // The clip of the scene says where they are. Afterwards they are at once where the core has them.
            if let Some(spatial) = tree.get_mut::<Spatial>(self.holder) {
                spatial.local = Transform::IDENTITY;
            }
            (self.yaw, self.turning, self.tilt) = (None, None, None);
            return;
        }
        let place = scene.play.position(index);
        let now = crate::play::from_core(view.position);
        let facing = stepper.interpolated_yaw(index, 1.0).unwrap_or(0.0) as f32;
        // Where the head follows someone, the body need not.
        let covers = tree
            .resource::<Covering>()
            .is_some_and(|covering| covering.0.contains(&index));
        let facing = match self.yaw {
            Some(yaw) if covers => body_aim(yaw, facing),
            _ => facing,
        };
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
            sprites::play_rest(rig, model);
        }
        if let Some((node, model)) = head
            && let Some(rig) = tree.get_mut::<Rig>(node)
        {
            let wanted = Wanted {
                clip: head_clip.as_deref(),
                ..wanted(head_clip.as_deref(), &model)
            };
            self.head_clips.drive(&mut rig.player, &wanted);
            sprites::play_rest(rig, &model);
        }
    }

    /// A door is a wall while it is closed.
    fn set_walls(&mut self, tree: &mut Tree, scene: &Scene<'_>, index: usize) {
        if self.kind != EntityKind::Door {
            return;
        }
        let (Some(body), Some(model)) = (self.body, &self.model) else {
            return;
        };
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
        model.stand(tree, body, mask);
    }

    /// A place on the body, such as `camerahook`.
    pub fn hook(&self, tree: &mut Tree, name: &str) -> Option<Vec3> {
        let node = bone(tree, self.body?, self.model.as_ref()?, name)?;
        Some(tree.global_transform(node).translation.into())
    }
}

/// The picture of clothes or of a face that was looked for last. Looking for it asks the disk, and that is too slow to do for everyone
/// in every frame.
#[derive(Debug, Default)]
struct Sought {
    name: String,
    file: Option<PathBuf>,
}

impl Sought {
    fn file(&mut self, cache: &Path, name: &str) -> Option<PathBuf> {
        if self.name != name {
            self.file = cloth_file(cache, name);
            name.clone_into(&mut self.name);
        }
        self.file.clone()
    }
}

/// The file of the picture to wear. Where a picture is wanted but there is no file for it, such as a dark one that
/// nobody made, the one that is shown stays.
fn or_shown(is_wanted: bool, file: Option<PathBuf>, shown: Option<&PathBuf>) -> Option<PathBuf> {
    file.or_else(|| shown.filter(|_| is_wanted).cloned())
}

/// The picture of clothes or of a face. Where a variation is missing, the first one takes its place.
pub(crate) fn cloth_file(cache: &Path, name: &str) -> Option<PathBuf> {
    texture_file(cache, name).or_else(|| {
        let (own, variation) = name.split_at_checked(name.len().checked_sub(2)?)?;
        let is_number = variation.bytes().all(|byte| byte.is_ascii_digit());
        texture_file(cache, &format!("{own}01")).filter(|_| is_number)
    })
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
                let node = own.spawn(tree, bone, Transform::default());
                sprites::attach(tree, node, &own, ACTORS);
                if let Some(rig) = tree.get_mut::<Rig>(node) {
                    sprites::play_rest(rig, &own);
                }
                worn.node = Some(node);
                worn.model = Some(own);
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_without_a_file_keeps_the_one_that_is_shown() {
        let (old, new) = (PathBuf::from("old"), PathBuf::from("new"));
        assert_eq!(or_shown(true, None, Some(&old)), Some(old.clone()));
        assert_eq!(or_shown(true, Some(new.clone()), Some(&old)), Some(new));
        // None is wanted: back to the model's own.
        assert_eq!(or_shown(false, None, Some(&old)), None);
    }

    #[test]
    fn a_missing_variation_of_clothes_is_the_first_one() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let index = serde_json::json!({
            "format": "cotoroid-asset-cache-index/1",
            "models": {},
            "textures": {
                "syn_a01": { "files": ["one.dds"] },
                "syn_a02": { "files": ["two.dds"] },
            },
        });
        std::fs::write(folder.path().join("index.json"), index.to_string())?;
        for file in ["one.dds", "two.dds"] {
            std::fs::write(folder.path().join(file), "")?;
        }
        let file = |name: &str| cloth_file(folder.path(), name);
        assert_eq!(file("syn_a02"), Some(folder.path().join("two.dds")));
        assert_eq!(file("syn_a07"), Some(folder.path().join("one.dds")));
        assert_eq!(file("syn_bxx"), None);

        // It is only looked for again under another name.
        let mut sought = Sought::default();
        let one = sought.file(folder.path(), "syn_a01");
        assert_eq!(one, Some(folder.path().join("one.dds")));
        std::fs::remove_file(folder.path().join("one.dds"))?;
        assert_eq!(sought.file(folder.path(), "syn_a01"), one);
        assert_eq!(sought.file(folder.path(), "syn_a02"), file("syn_a02"));
        assert_eq!(sought.file(folder.path(), "syn_a01"), None);
        Ok(())
    }
}
