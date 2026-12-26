// SPDX-License-Identifier: GPL-3.0-or-later
//! The area that the party is in, in 3D.
//!
//! [`Area`] moves the [`Play`] on once a frame and shows where that left everyone. What it finds out for the screens above
//! it, such as what the mouse points at, is in the resource [`View`].

pub mod actors;
pub mod cast;
pub mod clips;
pub mod light;
pub mod materials;
pub mod models;
pub mod orbit;
pub mod shot;

use std::collections::BTreeMap;

use cotoroid_frontend::input::click_command;
use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CameraOwner, EntityId, EntityKind};
use siloxide::asset::{LoopMode, Transform};
use siloxide::input::MouseButton;
use siloxide::prelude::*;
use siloxide::render::{Camera, Projection};
use siloxide::world::{Director3d, Framing, Pick, Rig, Shot};

use crate::keys;
use crate::menu::{aim, pad};
use crate::play::{Play, from_core};
use crate::settings;
use actors::{Actor, Scene, add_walls, set_layers};
use cast::{Cast, Member, Part, Place};
use light::{BAKED, Lamps};
use models::{AreaModel, Asked, Models};
use orbit::{DOOR, Orbit, ROOM, SWINGING, TARGET_HEIGHT};

/// The angle of view while the player has the camera.
const FOV: f32 = 60.0;
const NEAR: f32 = 0.1;
/// The skies of some areas are this far away.
const FAR: f32 = 6000.0;
/// How fast the keys turn the camera, in radians a second.
const KEY_TURN: f32 = 1.8;
/// How far the camera turns for each pixel of the mouse.
const MOUSE_TURN: f32 = 0.01;
/// How far beside something small one may click, in pixels.
const PICK_ROOM: f32 = 6.0;
/// If the leader ends a conversation this near to where it began, the camera goes back to where it was.
const STAYED: f32 = 1.0;

/// What the area shows, for everything that is drawn over it.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Everything has been loaded, and the game goes on.
    pub ready: bool,
    /// How many models are still being read.
    pub waiting: usize,
    /// Where the picture is taken from.
    pub camera: Camera,
    /// What the mouse is on, of what one can do something with.
    pub hovered: Option<EntityId>,
    /// Whom the player chose to act on.
    pub selected: Option<EntityId>,
    /// There are bars above and below the picture.
    pub letterbox: bool,
}

/// A room, once its model is there.
#[derive(Debug)]
struct Room {
    name: String,
    place: Vec3,
    model: Option<Part>,
    is_asked: bool,
}

/// The name of the node with the picture of the world.
pub const SCREEN: &str = "world picture";

/// The behaviour that shows an area.
#[derive(Debug)]
pub struct Area {
    models: Models,
    /// Everything that belongs to the present module.
    stage: NodeId,
    /// The rooms, whose time stands still while the game does.
    hall: NodeId,
    camera: NodeId,
    screen: NodeId,
    rooms: Vec<Room>,
    /// The loop that a script started in each room.
    room_loops: BTreeMap<String, i32>,
    actors: Vec<Actor>,
    lamps: Lamps,
    orbit: Orbit,
    director: shot::Director,
    /// Where the camera and the leader were when the content took the camera.
    before_shot: Option<(Orbit, Vec3)>,
    /// How often a script has turned the camera.
    facing_serial: u32,
    /// Which game this is, and which of its modules.
    module_serial: Option<(u64, u64)>,
    is_ready: bool,
}

/// Add the area of the game that is being played under `parent`. Needs the resource [`Play`].
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<NodeId, BoxError> {
    let play = tree.resource::<Play>().ok_or("there is no game to show")?;
    let models = Models::new(play.models.clone())?;
    let node = tree.spawn_3d(parent, "area", Transform::default());
    let stage = tree.spawn_3d(node, "stage", Transform::default());
    let hall = tree.spawn_3d(stage, "rooms", Transform::default());
    let camera = tree.spawn_3d(node, "camera", Transform::default());
    tree.insert(camera, Camera3d(player_camera()));
    tree.insert(
        camera,
        Director3d::new(Framing::looking_at(Vec3::Z, Vec3::ZERO)),
    );
    tree.insert_resource(light::limits());
    light::add_fill(tree, node);
    let screen = tree.spawn(node, SCREEN);
    let mut shown = Screen3d::new(camera);
    shown.quality = settings::graphics::quality(tree);
    shown.hears = true;
    tree.insert(screen, shown);
    tree.insert_resource(View::default());
    let area = Area {
        models,
        stage,
        hall,
        camera,
        screen,
        rooms: Vec::new(),
        room_loops: BTreeMap::new(),
        actors: Vec::new(),
        lamps: Lamps::default(),
        orbit: Orbit::default(),
        director: shot::Director::default(),
        before_shot: None,
        facing_serial: 0,
        module_serial: None,
        is_ready: false,
    };
    tree.attach(node, area);
    Ok(node)
}

fn player_camera() -> Camera {
    let projection = Projection::Perspective {
        fov_y: FOV.to_radians(),
    };
    Camera {
        projection,
        near: NEAR,
        far: FAR,
        ..Camera::default()
    }
}

impl Behavior for Area {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        tree.with_resource::<Play, _>(|play, tree| self.show(tree, play, delta));
    }

    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        if !self.is_ready {
            return false;
        }
        match event {
            InputEvent::MouseButton {
                button: MouseButton::Left,
                pressed: true,
                position,
                ..
            } => {
                let position = *position;
                tree.with_resource::<Play, _>(|play, tree| self.click(tree, play, position));
                true
            }
            InputEvent::MouseMotion { delta, .. } => {
                let turns = tree
                    .resource::<Input>()
                    .is_some_and(|input| input.button_down(MouseButton::Right));
                if turns {
                    self.orbit.turn(settings::turn(tree, *delta * MOUSE_TURN));
                }
                turns
            }
            InputEvent::Wheel { delta, .. } => {
                self.orbit.zoom(-delta.y);
                true
            }
            _ => false,
        }
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        tree.remove_resource::<View>();
        tree.remove_resource::<Cast>();
    }
}

impl Area {
    fn show(&mut self, tree: &mut Tree, play: &mut Play, delta: f32) {
        self.models.begin_frame(self.is_ready);
        if self.is_ready {
            self.steer(tree, play, delta);
            play.advance(f64::from(delta));
        }
        let serial = (play.game, play.stepper.module_serial());
        if self.module_serial != Some(serial) {
            // A game starts its own sounds.
            if self
                .module_serial
                .is_some_and(|(game, _)| game == play.game)
            {
                play.enter_module();
            }
            self.module_serial = Some(serial);
            self.enter(tree, play);
        }
        // While something is loading, no time goes by.
        let delta = if self.is_ready { delta } else { 0.0 };
        self.show_rooms(tree, play);
        self.show_actors(tree, play, delta);
        self.tell_cast(tree, play);
        self.move_camera(tree, play);
        let standing: Vec<Vec3> = (0..self.actors.len())
            .filter(|index| {
                let kind = play.stepper.entity_kind(*index);
                matches!(kind, Some(EntityKind::Creature | EntityKind::Player))
                    && play.stepper.entity_alive(*index)
                    && !play.stepper.entity_hidden(*index)
            })
            .map(|index| play.position(index))
            .collect();
        self.lamps.update(tree, &standing, delta);
        if !self.is_ready {
            self.finish_loading(tree);
        }
        self.tell(tree, play);
    }

    /// Begin with another module.
    fn enter(&mut self, tree: &mut Tree, play: &Play) {
        for node in tree.children(self.stage).to_vec() {
            tree.free(node);
        }
        self.hall = tree.spawn_3d(self.stage, "rooms", Transform::default());
        self.rooms.clear();
        self.room_loops.clear();
        self.actors.clear();
        self.lamps = Lamps::default();
        self.director.leave_area();
        self.before_shot = None;
        self.is_ready = false;
        self.models.forget_unused();
        let Some(module) = play.module() else { return };
        self.rooms.extend(module.rooms.iter().map(|room| Room {
            name: room.model.clone(),
            place: from_core(room.position),
            model: None,
            is_asked: false,
        }));
        if let Some(screen) = tree.get_mut::<Screen3d>(self.screen) {
            screen.environment = light::environment(&module.lighting);
        }
        if let Err(error) = light::set_sun(tree, &module.lighting) {
            log::error!("could not set the light of the area: {error}");
        }
        self.orbit.set_style(module.lighting.camera_style.as_ref());
        self.facing_serial = play.stepper.snapshot().presentation.camera.facing_serial;
        self.go_behind(play);
    }

    fn go_behind(&mut self, play: &Play) {
        let facing = play
            .focus()
            .and_then(|index| play.stepper.interpolated_yaw(index, 1.0));
        self.orbit.go_behind(facing.unwrap_or(0.0) as f32);
    }

    fn show_rooms(&mut self, tree: &mut Tree, play: &Play) {
        for room in &mut self.rooms {
            if room.is_asked {
                continue;
            }
            let model = match self.models.ask(tree, &room.name) {
                Asked::Wait => continue,
                Asked::Never => {
                    room.is_asked = true;
                    continue;
                }
                Asked::Here(model) => model,
            };
            room.is_asked = true;
            let node = tree.spawn_model(self.hall, &model.model, Transform::at(room.place));
            set_layers(tree, node, BAKED);
            self.lamps.add(tree, node, &model);
            add_walls(tree, node, &model, ROOM);
            start_loops(tree, node, &model);
            room.model = Some(Part { node, model });
        }
        let held = play.stepper.clock_is_held();
        tree.set_node_speed(self.hall, if held { 0.0 } else { 1.0 });
        for wanted in &play.stepper.snapshot().presentation.room_animations {
            if self.room_loops.get(&wanted.room) == Some(&wanted.animation) {
                continue;
            }
            let mut rooms = self
                .rooms
                .iter()
                .filter(|room| room.name.eq_ignore_ascii_case(&wanted.room));
            let Some(node) = rooms.find_map(|room| Some(room.model.as_ref()?.node)) else {
                continue;
            };
            self.room_loops
                .insert(wanted.room.clone(), wanted.animation);
            start_script_loop(tree, node, wanted.animation);
        }
    }

    fn show_actors(&mut self, tree: &mut Tree, play: &Play, delta: f32) {
        while self.actors.len() < play.stepper.entity_count() {
            let index = self.actors.len();
            let kind = play
                .stepper
                .entity_kind(index)
                .unwrap_or(EntityKind::Waypoint);
            self.actors.push(Actor::new(tree, self.stage, index, kind));
        }
        let mut scene = Scene {
            play,
            models: &mut self.models,
            lamps: &mut self.lamps,
            delta,
        };
        for (index, actor) in self.actors.iter_mut().enumerate() {
            actor.update(tree, &mut scene, index);
        }
    }

    fn move_camera(&mut self, tree: &mut Tree, play: &Play) {
        let now = tree
            .get::<Camera3d>(self.camera)
            .map_or_else(player_camera, |camera| camera.0);
        let now = Camera {
            transform: tree.global_transform(self.camera),
            ..now
        };
        let leader = play.focus().map(|index| play.position(index));
        let mut director = std::mem::take(&mut self.director);
        let directed = director.camera(tree, self, play, now);
        self.director = director;
        let was_shot = self.before_shot.is_some();
        let (shot, near) = if let Some(camera) = directed {
            if self.before_shot.is_none() {
                self.before_shot = Some((self.orbit, leader.unwrap_or(Vec3::ZERO)));
            }
            let (_, rotation, place) = camera.transform.to_scale_rotation_translation();
            let fov_y = match camera.projection {
                Projection::Perspective { fov_y } => Some(fov_y),
                Projection::Orthographic { .. } => None,
            };
            let framing = Framing {
                place,
                rotation,
                fov_y,
            };
            (Shot::Still(framing), camera.near)
        } else {
            if let Some((orbit, stood)) = self.before_shot.take() {
                if leader.is_some_and(|leader| leader.distance(stood) <= STAYED) {
                    self.orbit = orbit;
                } else {
                    self.go_behind(play);
                }
            }
            let told = play.stepper.snapshot().presentation.camera;
            if told.facing_serial != self.facing_serial {
                self.facing_serial = told.facing_serial;
                if let Some(facing) = told.facing {
                    self.orbit.yaw = cotoroid_frontend::stepper::facing_to_yaw(facing) as f32;
                }
            }
            let target = leader.unwrap_or(Vec3::ZERO) + Vec3::Y * TARGET_HEIGHT;
            let target = target + aim::shoulder(tree, self.camera, target, self.orbit.yaw);
            (Shot::Orbit(self.orbit.shot(target, FOV.to_radians())), NEAR)
        };
        let is_cut = was_shot != self.before_shot.is_some();
        if let Some(Camera3d(camera)) = tree.get_mut(self.camera) {
            camera.near = near;
        }
        if let Some(director) = tree.get_mut::<Director3d>(self.camera) {
            if is_cut {
                director.cut(shot);
            } else {
                *director.shot() = shot;
            }
        }
    }

    /// Hand the keys that are held to the core.
    fn steer(&mut self, tree: &mut Tree, play: &mut Play, delta: f32) {
        let takes_input = play.takes_world_input();
        let Some(input) = tree.resource_mut::<Input>() else {
            return;
        };
        let set = if play.stepper.dialogue().is_some() {
            keys::TALK
        } else {
            keys::WORLD
        };
        if !input.actions.uses_set(set) || input.actions.uses_set("") {
            input.actions.use_sets(&[set]);
        }
        let held = keys::MOVES.map(|name| (name, input.actions.down(name)));
        for (name, is_down) in held {
            let is_down = is_down || pad::holds(tree, name);
            play.controller.action_event(name, is_down);
        }
        let highest = if aim::is_soft(tree) {
            aim::HIGHEST
        } else {
            // Back from where only the middle of the picture may look.
            orbit::HIGHEST.max(self.orbit.pitch - delta)
        };
        self.orbit.turn_below(aim::take_turn(tree), highest);
        if pad::take_goes_behind(tree) {
            self.go_behind(play);
        }
        let Some(input) = tree.resource::<Input>() else {
            return;
        };
        if takes_input && input.actions.pressed("next_party_member") {
            // It is refused when there is nobody else, and then nothing should happen.
            _ = play.stepper.cycle_leader();
        }
        if takes_input && input.actions.pressed("tactical_pause") {
            let paused = play.stepper.tactical_pause();
            play.stepper.set_tactical_pause(!paused);
        }
        if play.stepper.control().camera != CameraOwner::Content {
            self.orbit.yaw += f32::from(play.controller.camera_yaw_sign()) * KEY_TURN * delta;
        }
        let held = play.stepper.clock_is_held();
        let control = play.stepper.control().clone();
        let steer = play
            .controller
            .poll_unless_held(f64::from(self.orbit.yaw), &control, held);
        if let (Some(steer), Some(leader)) = (steer, play.stepper.leader_index()) {
            _ = play.stepper.steer(leader, steer.heading, steer.gait);
        }
    }

    fn click(&mut self, tree: &mut Tree, play: &mut Play, position: Vec2) {
        if !play.takes_world_input() {
            return;
        }
        let found = self.at(tree, &play.stepper, position);
        if let Some(view) = tree.resource_mut::<View>() {
            view.selected = found;
        }
        let Some(target) = found else { return };
        let control = play.stepper.control();
        let command = play
            .stepper
            .with_affordances(|list| click_command(control, list, target));
        if let Some(command) = command {
            play.stepper.queue(command);
        }
    }

    /// What one can do something with at a pixel of the window.
    fn at(&self, tree: &Tree, stepper: &Stepper, position: Vec2) -> Option<EntityId> {
        let camera = tree.get::<Camera3d>(self.camera)?.0;
        let camera = Camera {
            transform: tree.global_transform(self.camera),
            ..camera
        };
        let size = tree.resource::<Window>()?.size();
        let mut pick = Pick::at(&camera, position, size, PICK_ROOM);
        // What is behind a wall cannot be meant. A door may be, though the ray ends at it.
        if let Some(met) = tree.cast_ray(self.stage, &pick.ray, pick.max_distance, ROOM) {
            pick.max_distance = met.hit.distance;
        }
        let shut = tree.cast_ray(self.stage, &pick.ray, pick.max_distance, DOOR | SWINGING);
        let shut = shut.map_or(f32::INFINITY, |met| met.hit.distance);
        let followers = |id: EntityId| stepper.control().party.contains(&id);
        let mut best = None;
        for found in tree.pick_models(self.stage, &pick) {
            let Some(index) = self.owner(tree, found.node) else {
                continue;
            };
            let is_door = stepper.entity_kind(index) == Some(EntityKind::Door);
            if !is_pickable(stepper, index) || (found.distance > shut && !is_door) {
                continue;
            }
            let Some(id) = stepper.entity_id(index) else {
                continue;
            };
            // Those who follow the leader stand in the way more often than they are meant.
            if !followers(id) {
                return Some(id);
            }
            best = best.or(Some(id));
        }
        best
    }

    /// Whose model a node is, or belongs to.
    fn owner(&self, tree: &Tree, node: NodeId) -> Option<usize> {
        let above = tree
            .ancestors(node)
            .take_while(|above| *above != self.stage)
            .last()?;
        self.actors.iter().position(|actor| actor.holder == above)
    }

    /// The body of whoever a node belongs to, if that is someone who can be in the way of a look.
    fn someone_with(&self, tree: &Tree, node: NodeId, stepper: &Stepper) -> Option<NodeId> {
        let index = self.owner(tree, node)?;
        let is_someone = matches!(
            stepper.entity_kind(index),
            Some(EntityKind::Creature | EntityKind::Player)
        );
        (is_someone && stepper.entity_alive(index))
            .then(|| self.actors[index].body)
            .flatten()
    }

    /// Wait until everything that is seen at first is on the GPU.
    fn finish_loading(&mut self, tree: &mut Tree) {
        let waits = self.models.waiting() > 0
            || self.rooms.iter().any(|room| !room.is_asked)
            || self.actors.iter().any(|actor| actor.waits);
        if waits {
            return;
        }
        match tree.prepare_screen(self.screen) {
            Ok(0) => self.is_ready = true,
            Ok(_) => {}
            Err(error) => {
                log::error!("could not prepare the picture: {error}");
                self.is_ready = true;
            }
        }
    }

    fn tell_cast(&self, tree: &mut Tree, play: &Play) {
        let members = self.actors.iter().enumerate();
        let cast = Cast {
            stage: self.stage,
            camera: self.camera,
            screen: self.screen,
            serial: self.module_serial,
            members: members
                .map(|(index, actor)| Member {
                    id: play.stepper.entity_id(index),
                    ..actor.member()
                })
                .collect(),
            rooms: self
                .rooms
                .iter()
                .map(|room| Place {
                    name: room.name.clone(),
                    at: room.place,
                    model: room.model.clone(),
                })
                .collect(),
        };
        tree.insert_resource(cast);
    }

    fn tell(&self, tree: &mut Tree, play: &Play) {
        let stepper = &play.stepper;
        let pointer = tree.resource::<Input>().and_then(Input::pointer);
        let hovered = pointer.filter(|_| self.is_ready && play.takes_world_input());
        let hovered = if aim::is_soft(tree) {
            aim::target(tree).and_then(|index| stepper.entity_id(index))
        } else {
            hovered.and_then(|at| self.at(tree, stepper, at))
        };
        let camera = tree
            .get::<Camera3d>(self.camera)
            .map_or_else(player_camera, |camera| camera.0);
        let camera = Camera {
            transform: tree.global_transform(self.camera),
            ..camera
        };
        let Some(view) = tree.resource_mut::<View>() else {
            return;
        };
        view.ready = self.is_ready;
        view.waiting = self.models.waiting();
        view.camera = camera;
        view.hovered = hovered;
        view.selected = view.selected.filter(|id| {
            stepper
                .index_of(*id)
                .is_some_and(|index| stepper.entity_alive(index))
        });
        view.letterbox = shot::is_letterboxed(stepper);
    }
}

fn is_pickable(stepper: &Stepper, index: usize) -> bool {
    let kind = stepper.entity_kind(index);
    let is_used_up = || {
        let is_done = stepper.entity_open(index) == Some(true)
            || stepper.entity_view(index).is_some_and(|view| view.dead);
        is_done
            && stepper.entity_id(index).is_none_or(|id| {
                stepper.with_display_affordances(|list| list.iter().all(|entry| entry.target != id))
            })
    };
    matches!(
        kind,
        Some(EntityKind::Creature | EntityKind::Door | EntityKind::Placeable)
    ) && stepper.entity_alive(index)
        && !stepper.entity_is_staged(index)
        && !is_used_up()
}

/// Play all loops that a room has, side by side.
pub fn start_loops(tree: &mut Tree, node: NodeId, model: &AreaModel) {
    let clips = &model.model.model.clips;
    let is_loop = |name: &str| name.to_ascii_lowercase().starts_with("animloop");
    let mut loops: Vec<&str> = clips
        .iter()
        .map(|clip| clip.name.as_str())
        .filter(|name| is_loop(name))
        .collect();
    loops.sort_unstable();
    let Some(rig) = tree.get_mut::<Rig>(node) else {
        return;
    };
    let at_once = siloxide::asset::Play {
        fade: 0.0,
        ..Default::default()
    };
    for name in loops {
        // The names come from the model itself.
        _ = rig.player.set_looping(name, LoopMode::Loop);
        _ = rig.player.layer(name).play_with(name, at_once);
    }
}

/// Play the loop that a script asked a room for.
fn start_script_loop(tree: &mut Tree, node: NodeId, number: i32) {
    let Some(rig) = tree.get_mut::<Rig>(node) else {
        return;
    };
    let wanted = format!("scriptloop{number:02}");
    let name = rig.player.known().map(|(clip, _)| clip.name.clone());
    let Some(name) = name
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(&wanted))
    else {
        log::warn!("a room has no clip {wanted}");
        return;
    };
    _ = rig.player.set_looping(&name, LoopMode::Loop);
    let at_once = siloxide::asset::Play {
        fade: 0.0,
        ..Default::default()
    };
    _ = rig.player.layer("script").play_with(&name, at_once);
}
