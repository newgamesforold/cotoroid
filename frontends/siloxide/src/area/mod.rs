// SPDX-License-Identifier: GPL-3.0-or-later
//! The area that the party is in, in 3D.
//!
//! [`Area`] moves the [`Play`] on once a frame and shows where that left everyone. What it finds out for the screens above
//! it, such as what the mouse points at, is in the resource [`View`].

pub mod actors;
pub mod borrow;
pub mod cast;
pub mod clips;
pub mod dangly;
pub mod emitters;
pub mod flares;
pub mod follow;
pub mod grass;
pub mod halo;
pub mod haze;
pub mod leaving;
pub mod light;
pub mod materials;
pub mod models;
pub mod orbit;
pub mod props;
pub mod reflections;
pub mod relief;
pub mod ripples;
pub mod room_light;
pub mod rooms;
pub mod shadows;
pub mod shake;
pub mod shot;
mod signals;
pub mod sky;
pub mod sprites;
pub mod suns;
pub mod surfaces;
pub mod tiers;
pub mod tracks;

use std::collections::BTreeMap;

use crate::shaders::Compiling;
use cotoroid_frontend::input::{click_command, hover_highlight};
use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CameraOwner, EntityId, EntityKind};
use siloxide::asset::{LoopMode, Ray, Transform};
use siloxide::input::MouseButton;
use siloxide::prelude::*;
use siloxide::profile::span;
use siloxide::render::{Camera, Projection};
use siloxide::world::{Director3d, Framing, Pick, Rig, SharedPicture, Shot};

use crate::keys;
use crate::menu::{aim, pad};
use crate::people;
use crate::play::{Play, from_core};
use crate::settings;
use crate::story;
use crate::ui::hud::commands::Use;
use crate::ui::hud::fight::Fight;
use crate::ui::{self, Shown, hud};
use actors::{Actor, Scene, set_layers};
use borrow::Borrowing;
use cast::{Cast, Member, Part, Place};
use flares::Flares;
use follow::Follow;
use grass::Grass;
use halo::Halo;
use leaving::Leaving;
use light::{BAKED, Fill, Lamps};
use models::{AreaModel, Asked, Models};
use orbit::{DOOR, GLOW, Orbit, ROOM, SWINGING, TARGET_HEIGHT};
use reflections::Reflections;
use room_light::{Around, Person, RoomLight};
use rooms::Sights;
use shadows::{Seen, Shadows};
use shake::Shakes;
use sky::Surroundings;
use suns::Suns;
use tiers::{Level, Tiers};

const NEAR: f32 = 0.1;
/// The skies of some areas are this far away.
const FAR: f32 = 6000.0;
/// How fast the keys turn the camera, in radians a second.
const KEY_TURN: f32 = 1.8;
/// How far the camera turns for each pixel of the mouse.
const MOUSE_TURN: f32 = 0.01;
/// How far beside something small one may click, in pixels.
const PICK_ROOM: f32 = 6.0;
/// How long the last picture of a cutscene stays, in seconds. A script often begins the next scene a tenth of a second after
/// the last one, and the game as it is played is not to flash up between the two.
const LINGER: f32 = 0.2;
/// If the leader ends a conversation this near to where it began, the camera goes back to where it was.
const STAYED: f32 = 1.0;

/// What the area shows, for everything that is drawn over it.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Everything has been loaded, and the game goes on.
    pub ready: bool,
    /// How many models are still being read.
    pub waiting: usize,
    /// How many shaders are still being prepared, which begins when all models are there.
    pub compiling: usize,
    /// Where the picture is taken from.
    pub camera: Camera,
    /// What the mouse is on, of what one can do something with.
    pub hovered: Option<EntityId>,
    /// Where the name of what is hovered floats, if that shows nothing of its own.
    pub anchor: Option<Vec3>,
    /// What the exact middle of the picture is on, while that points.
    pub middle: Option<EntityId>,
    /// Whom the player chose to act on.
    pub selected: Option<EntityId>,
    /// There are bars above and below the picture.
    pub letterbox: bool,
    /// The last picture of a cutscene still stands, as another may follow at once.
    pub lingers: bool,
    /// The keys and buttons of the world are not for it now: something lies over it, or has until this frame, so that the key
    /// that closed it does nothing else.
    pub keys_held: bool,
}

/// A room, once its model is there.
#[derive(Debug)]
struct Room {
    name: String,
    place: Vec3,
    model: Option<Part>,
    is_asked: bool,
}

/// What a layout calls a room that is not to be seen.
pub(crate) const NO_ROOM: &str = "****";

/// The name of the node with the picture of the world.
pub const SCREEN: &str = "world picture";

/// The behaviour that shows an area.
#[derive(Debug)]
pub struct Area {
    /// Everything that belongs to the present module.
    stage: NodeId,
    /// The rooms.
    hall: NodeId,
    camera: NodeId,
    screen: NodeId,
    rooms: Vec<Room>,
    /// Which of them are drawn.
    sights: Sights,
    /// The loop that a script started in each room.
    room_loops: BTreeMap<String, i32>,
    actors: Vec<Actor>,
    lamps: Lamps,
    fill: Fill,
    surroundings: Surroundings,
    /// `None` until all rooms are there.
    suns: Option<Suns>,
    reflections: Reflections,
    /// Whether smoke fills some of it.
    is_hazy: bool,
    room_light: RoomLight,
    shadows: Shadows,
    flares: Flares,
    grass: Grass,
    halo: Halo,
    borrowing: Borrowing,
    /// The camera stays behind the leader for a moment after a scene.
    follow: Option<Follow>,
    leaving: Leaving,
    shakes: Shakes,
    /// What the player wants to see of all that, as it was put into effect.
    tiers: Tiers,
    /// Makes the whole picture brighter or darker.
    curve: Option<SharedPicture>,
    orbit: Orbit,
    director: shot::Director,
    /// Where the camera was when the content took it, who led then, and where.
    before_shot: Option<(Orbit, Option<usize>, Vec3)>,
    /// How long the last picture of a cutscene may still stand, in seconds.
    linger: f32,
    /// A minigame has the camera.
    is_away: bool,
    /// How often a script has turned the camera.
    facing_serial: u32,
    /// Which game this is, and which of its modules.
    module_serial: Option<(u64, u64)>,
    is_ready: bool,
    /// Nothing lay over the world when the frame before ended.
    was_clear: bool,
    compiling: Compiling,
    /// What the shaders' time stays at while the game's clock stands.
    held_at: Option<f64>,
}

/// Add the area of the game that is being played under `parent`. Needs the resource [`Play`].
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<NodeId, BoxError> {
    let play = tree.resource::<Play>().ok_or("there is no game to show")?;
    let models = Models::new(play.models.clone())?;
    tree.insert_resource(models);
    let node = tree.spawn_3d(parent, "area", Transform::default());
    let stage = tree.spawn_3d(node, "stage", Transform::default());
    let hall = tree.spawn_3d(stage, "rooms", Transform::default());
    let camera = tree.spawn_3d(node, "camera", Transform::default());
    tree.insert(camera, Camera3d(player_camera()));
    tree.insert(
        camera,
        Director3d::new(Framing::looking_at(Vec3::Z, Vec3::ZERO)),
    );
    let tiers = Tiers::read(tree);
    tree.insert_resource(tiers.lamps());
    let fill = Fill::add(tree, node);
    let screen = tree.spawn(node, SCREEN);
    let mut shown = Screen3d::new(camera);
    shown.quality = settings::graphics::quality(tree);
    shown.hears = true;
    tree.insert(screen, shown);
    tree.insert_resource(View::default());
    let area = Area {
        stage,
        hall,
        camera,
        screen,
        rooms: Vec::new(),
        sights: Sights::default(),
        room_loops: BTreeMap::new(),
        actors: Vec::new(),
        lamps: Lamps::default(),
        fill,
        surroundings: Surroundings::default(),
        suns: None,
        reflections: Reflections::default(),
        is_hazy: false,
        room_light: RoomLight::default(),
        shadows: Shadows::default(),
        flares: Flares::default(),
        grass: Grass::default(),
        halo: Halo::default(),
        borrowing: Borrowing::default(),
        follow: None,
        leaving: Leaving::default(),
        shakes: Shakes::default(),
        tiers,
        curve: None,
        orbit: Orbit::default(),
        director: shot::Director::default(),
        before_shot: None,
        linger: 0.0,
        is_away: false,
        facing_serial: 0,
        module_serial: None,
        is_ready: false,
        was_clear: false,
        compiling: Compiling::default(),
        held_at: None,
    };
    tree.attach(node, area);
    Ok(node)
}

fn player_camera() -> Camera {
    let projection = Projection::Perspective {
        fov_y: orbit::DEFAULT_FOV.to_radians(),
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
        // Both have to be asked for while the game is where everyone finds it.
        let keys_held = !(self.was_clear && is_clear(tree));
        if let Some(view) = tree.resource_mut::<View>() {
            view.keys_held = keys_held;
        }
        tree.with_resource::<Play, _>(|play, tree| {
            tree.with_resource::<Models, _>(|models, tree| self.show(tree, play, models, delta));
        });
        self.was_clear = is_clear(tree);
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
                let position = hud::in_pixels(tree, *position);
                tree.with_resource::<Play, _>(|play, tree| self.click(tree, play, position));
                true
            }
            InputEvent::MouseMotion { delta, .. } => {
                let turns = tree
                    .resource::<Input>()
                    .is_some_and(|input| input.button_down(MouseButton::Right));
                if turns {
                    self.orbit.turn(*delta * MOUSE_TURN);
                }
                turns
            }
            // While a page, a menu or a window is up, what it does not scroll is for nobody.
            InputEvent::Wheel { delta, .. } if is_clear(tree) => {
                self.orbit.zoom(-delta.y);
                true
            }
            _ => false,
        }
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        self.halo.drop_all(tree);
        self.grass.clear(tree);
        self.flares.clear(tree);
        tree.remove_resource::<View>();
        tree.remove_resource::<Cast>();
        tree.remove_resource::<Models>();
    }
}

/// A companion this much nearer the camera than the leader, along its view, takes no click and no hover, in metres: they
/// walk between the two and would take what is meant for what lies past them.
const NEAR_FOLLOWER: f32 = 0.5;
/// A body of the party hides a point if it is this far before it, in metres.
const COVERS: f32 = 0.3;

/// Those of the party whom the mouse and the aim look through: the companions who walk before the leader, and in a fight
/// everyone of the party who cannot be attacked, unless something is about to be given to one of them.
#[must_use]
pub fn looked_through(tree: &Tree, stepper: &Stepper) -> Vec<EntityId> {
    let (Some(cast), Some(leader)) = (tree.resource::<Cast>(), stepper.leader_id()) else {
        return Vec::new();
    };
    let camera = tree.global_transform(cast.camera);
    let (_, turn, eye) = camera.to_scale_rotation_translation();
    let ahead = turn * Vec3::NEG_Z;
    let depth = |id: EntityId| {
        let holder = cast.members.get(stepper.index_of(id)?)?.holder;
        let feet = Vec3::from(tree.global_transform(holder).translation);
        Some((feet + Vec3::Y * TARGET_HEIGHT - eye).dot(ahead))
    };
    // A camera of the content may look from anywhere.
    let nearest = depth(leader)
        .filter(|_| stepper.control().camera != CameraOwner::Content)
        .map(|depth| depth - NEAR_FOLLOWER);
    let fights = tree.resource::<Fight>().is_some_and(|fight| {
        let armed = fight.armed.as_ref().map(|armed| armed.what);
        !matches!(armed, Some(Use::Give(_))) && fight.rows.iter().any(|row| row.in_combat)
    });
    let attacks = |id| {
        let index = stepper.index_of(id);
        index.is_some_and(|index| stepper.is_attackable(index))
    };
    let party = stepper.control().party.iter().copied();
    party
        .filter(|id| {
            let in_the_way = nearest
                .zip(depth(*id))
                .is_some_and(|(nearest, own)| *id != leader && own < nearest);
            in_the_way || (fights && !attacks(*id))
        })
        .collect()
}

/// Whether the body of someone of the party stands between the camera and a point. `except` is the one whose point it is.
#[must_use]
pub fn party_covers(
    tree: &Tree,
    stepper: &Stepper,
    through: &[EntityId],
    except: usize,
    point: Vec3,
) -> bool {
    let Some(cast) = tree.resource::<Cast>() else {
        return false;
    };
    let eye = Vec3::from(tree.global_transform(cast.camera).translation);
    let (ray, distance) = Ray::between(eye, point);
    if distance <= COVERS {
        return false;
    }
    let bodies: Vec<NodeId> = stepper
        .control()
        .party
        .iter()
        .filter(|id| !through.contains(id))
        .filter_map(|id| stepper.index_of(*id))
        .filter(|index| *index != except && stepper.entity_alive(*index))
        .filter_map(|index| Some(cast.members.get(index)?.body.as_ref()?.node))
        .collect();
    let look = Pick {
        ray,
        max_distance: distance - COVERS,
        room: 0.0,
    };
    let met = tree.pick_models(cast.stage, &look);
    met.iter().any(|one| {
        let mut above = std::iter::once(one.node).chain(tree.ancestors(one.node));
        above.any(|node| bodies.contains(&node))
    })
}

/// Keep the time that shaders see where it was when the hold began. The camera is in the same world and goes on, so the world
/// as a whole cannot be held. The engine still adds this frame to the time before it draws, which is taken off here.
fn hold_time(tree: &mut Tree, world: NodeId, since: &mut Option<f64>, held: bool, delta: f32) {
    if held {
        let at = *since.get_or_insert_with(|| tree.world_time(world));
        tree.set_world_time(world, at - f64::from(delta));
    } else {
        *since = None;
    }
}

/// Whether nothing lies over the world: no page, conversation, film, message, question or menu.
fn is_clear(tree: &Tree) -> bool {
    ui::shown(tree) == Shown::World
        && !story::holds_keys(tree)
        && !tree.is_modal()
        && !hud::menu::is_open(tree)
}

/// Have the keys do what they do in the world, in a conversation or in a race.
fn choose_keys(tree: &mut Tree, play: &Play) {
    let Some(input) = tree.resource_mut::<Input>() else {
        return;
    };
    let set = if play.stepper.minigame_open() {
        keys::MINIGAME
    } else if play.stepper.dialogue_active() {
        keys::TALK
    } else {
        keys::WORLD
    };
    if !input.actions.uses_set(set) || input.actions.uses_set("") {
        input.actions.use_sets(&[set]);
    }
}

impl Area {
    fn show(&mut self, tree: &mut Tree, play: &mut Play, models: &mut Models, delta: f32) {
        models.begin_frame(self.is_ready);
        if self.is_ready {
            self.steer(tree, play, delta);
            {
                let _span = span("area: rules");
                play.advance(f64::from(delta));
            }
            // A conversation may just have ended. What is pressed until the next frame already means the world.
            choose_keys(tree, play);
            self.leaving.listen(&play.stepper, &play.events);
            self.shakes.listen(tree, self.camera, play, delta);
        } else {
            // What happened before has been told.
            play.events.clear();
            play.sounds.clear();
        }
        let serial = (play.game, play.stepper.module_serial());
        if self.module_serial != Some(serial) {
            let is_same_game = self
                .module_serial
                .is_some_and(|(game, _)| game == play.game);
            // A game starts its own sounds.
            if is_same_game {
                play.enter_module();
            }
            self.module_serial = Some(serial);
            self.enter(tree, play, models);
            // A new module counts the camera orders of its scripts from nothing, so one that was given on the way in is yet
            // to be obeyed. Those that a save remembers have been.
            self.facing_serial = match is_same_game {
                true => 0,
                false => play.stepper.snapshot().presentation.camera.facing_serial,
            };
        }
        let lingers = self.lingers(play, delta);
        if let Some(view) = tree.resource_mut::<View>() {
            view.lingers = lingers;
        }
        self.hold_world(tree, play, lingers, delta);
        if lingers {
            // Everyone may already be where they are after the scene, and the camera behind the leader.
            return;
        }
        // While something is loading, no time goes by.
        let delta = if self.is_ready { delta } else { 0.0 };
        {
            let _span = span("area: rooms");
            self.show_rooms(tree, play, models);
        }
        let is_scene =
            play.stepper.minigame_open() || play.stepper.control().camera == CameraOwner::Content;
        let camera = tree.global_transform(self.camera).translation.into();
        {
            let _span = span("area: sights");
            self.sights.update(tree, self.stage, play, camera, is_scene);
        }
        {
            let _span = span("area: actors");
            self.show_actors(tree, play, models, delta);
            if self.tiers.swings {
                dangly::flutter(tree, delta);
            }
            self.tell_cast(tree, play);
        }
        if self.is_ready {
            let rooms: Vec<Option<&Part>> =
                self.rooms.iter().map(|room| room.model.as_ref()).collect();
            self.borrowing.update(tree, play, &self.actors, &rooms);
        }
        {
            let _span = span("area: camera");
            self.move_camera(tree, play, models, delta);
        }
        {
            let _span = span("area: light");
            self.light(tree, play, delta);
        }
        {
            let _span = span("area: grass");
            self.show_grass(tree, play, models);
        }
        if self.is_ready {
            self.flares.update(tree, models, &play.cache_dir, camera);
        }
        if !self.is_ready {
            self.finish_loading(tree, models);
        }
        let _span = span("area: what is meant");
        self.tell(tree, play, models);
    }

    fn show_grass(&mut self, tree: &mut Tree, play: &Play, models: &mut Models) {
        let Some(module) = play.module() else { return };
        let place = (self.stage, module, play.cache_dir.as_path());
        let waits = self.grass.grow(tree, models, place, &self.tiers);
        // The rooms are there before there is any light on their floors.
        if waits || self.rooms.iter().any(|room| !room.is_asked) {
            return;
        }
        let camera = Vec3::from(tree.global_transform(self.camera).translation);
        let walks = |index: usize| {
            let is_there = self.actors[index].is_someone() && play.stepper.entity_alive(index);
            is_there.then(|| play.position(index))
        };
        let mut walkers: Vec<Vec3> = (0..self.actors.len()).filter_map(walks).collect();
        let away = |at: &Vec3| at.distance_squared(camera);
        walkers.sort_by(|a, b| away(a).total_cmp(&away(b)));
        if !self.tiers.at_least(Level::Fast) {
            walkers.clear();
        }
        self.grass.update(tree, self.stage, ROOM, &walkers);
    }

    /// Begin with another module.
    fn enter(&mut self, tree: &mut Tree, play: &Play, models: &mut Models) {
        for node in tree.children(self.stage).to_vec() {
            tree.free(node);
        }
        self.hall = tree.spawn_3d(self.stage, "rooms", Transform::default());
        self.rooms.clear();
        self.held_at = None;
        self.room_loops.clear();
        self.actors.clear();
        self.borrowing.forget();
        self.follow = None;
        self.lamps = Lamps::default();
        self.suns = None;
        self.reflections = Reflections::default();
        self.is_hazy = false;
        self.room_light = RoomLight::default();
        self.shadows = Shadows::default();
        self.leaving = Leaving::default();
        self.grass.clear(tree);
        self.flares.clear(tree);
        self.director.leave_area();
        self.before_shot = None;
        self.is_ready = false;
        models.forget_unused(tree);
        // In another area or game the same number is someone else.
        if let Some(view) = tree.resource_mut::<View>() {
            (view.hovered, view.middle, view.selected) = (None, None, None);
        }
        aim::lock(tree, None);
        self.sights = Sights::enter(tree, self.stage, play);
        let Some(module) = play.module() else { return };
        let name = module.lighting.default_envmap.as_deref();
        self.surroundings = Surroundings::read(models, &play.cache_dir, name);
        self.rooms.extend(module.rooms.iter().map(|room| Room {
            name: room.model.clone(),
            place: from_core(room.position),
            model: None,
            is_asked: false,
        }));
        self.apply_tiers(tree, play);
        self.orbit.set_style(module.lighting.camera_style.as_ref());
        self.go_behind(play);
    }

    /// Put into effect what the player wants to see.
    fn apply_tiers(&mut self, tree: &mut Tree, play: &Play) {
        let Some(module) = play.module() else { return };
        tree.insert_resource(self.tiers.lamps());
        let curve = self.tiers.curve();
        let curve = curve.and_then(|power| {
            let made = light::curve(tree, power);
            made.inspect_err(|error| log::error!("could not set the brightness: {error}"))
                .ok()
        });
        if let Some(screen) = tree.get_mut::<Screen3d>(self.screen) {
            let suns = self.suns.as_ref().map_or(Vec3::ZERO, |suns| suns.ambient);
            let mut environment = light::environment(&module.lighting, suns, &self.tiers);
            if self.tiers.surfaces() >= 2 {
                environment.sky = self.surroundings.sky().cloned();
            }
            if self.is_hazy && haze::is_wanted(&self.tiers) {
                environment.volumetric_fog = Some(haze::fog());
            }
            if let Some(curve) = &curve {
                let own = environment.adjustments.get_or_insert_default();
                own.correction = Some(curve.id());
            }
            screen.environment = environment;
        }
        let has_sky = self.surroundings.sky().is_some();
        // The screen no longer shows the one before.
        self.curve = curve;
        if let Err(error) = light::set_surfaces(tree, &module.lighting, &self.tiers, has_sky) {
            log::error!("could not set the light of the area: {error}");
        }
        dangly::set_all(tree, self.tiers.swings);
        sprites::show_all(tree, self.tiers.has_sprites);
        for actor in self.actors.iter().filter(|actor| actor.is_someone()) {
            if let Some(body) = actor.body {
                shadows::lay_patch(tree, body, &self.tiers);
            }
        }
    }

    /// Light everyone by where they are.
    fn light(&mut self, tree: &mut Tree, play: &Play, delta: f32) {
        if self.suns.is_none() && self.rooms.iter().all(|room| room.is_asked) {
            let rooms: Vec<&Part> = self
                .rooms
                .iter()
                .filter_map(|room| room.model.as_ref())
                .collect();
            self.suns = Some(Suns::settle(tree, &rooms));
            self.apply_tiers(tree, play);
        }
        let tiers = Tiers::read(tree);
        let is_hazy = haze::is_there(tree);
        if tiers != self.tiers || self.surroundings.poll(tree) || is_hazy != self.is_hazy {
            self.tiers = tiers;
            self.is_hazy = is_hazy;
            self.apply_tiers(tree, play);
        }
        let Some(module) = play.module() else { return };
        let share = self
            .suns
            .as_mut()
            .map_or(1.0, |suns| suns.fill(tree, delta));
        self.fill.set(tree, share, &tiers);
        let people = self.actors.iter().enumerate().filter_map(|(index, actor)| {
            let is_there = actor.is_someone()
                && play.stepper.entity_alive(index)
                && tree.is_shown(actor.holder);
            let at = play.position(index);
            Some(Person {
                body: actor.body.filter(|_| is_there)?,
                at,
            })
        });
        let people: Vec<Person> = people.collect();
        let standing: Vec<Vec3> = people.iter().map(|person| person.at).collect();
        self.lamps.update(tree, &standing, delta);
        let camera = Vec3::from(tree.global_transform(self.camera).translation);
        if self.suns.is_some() {
            let rooms = self.rooms.iter().filter_map(|room| room.model.as_ref());
            let rooms: Vec<&Part> = rooms.collect();
            let is_wanted = tiers.at_least(Level::Full);
            self.reflections.set(tree, &rooms, camera, is_wanted);
        }
        let (fill, fill_from) = Fill::whole(share);
        let casters = self.lamps.casters(tree);
        let leader = play.focus().and_then(|index| self.actors.get(index)?.body);
        let seen = Seen {
            lamps: casters.as_deref(),
            people: &people,
            eye: camera,
            is_scene: self.before_shot.is_some(),
            leader,
            usual: -fill_from,
        };
        {
            let _span = span("area: shadows");
            self.shadows.update(tree, self.stage, &seen, &tiers, delta);
        }
        if !tiers.lights_people() {
            self.room_light.put_out(tree);
            return;
        }
        let suns = self.suns.as_ref().map_or(Vec3::ZERO, |suns| suns.ambient);
        let area = light::ambient(&module.lighting, suns);
        let lamps = &self.lamps;
        let around = |tree: &Tree, at: Vec3| Around {
            area,
            lamps: lamps.ambient_at(tree, at),
            fill,
            fill_from,
            gain: light::GAIN,
        };
        let _span = span("area: room light");
        self.room_light.update(tree, ROOM, camera, people, around);
    }

    fn go_behind(&mut self, play: &Play) {
        let facing = play
            .focus()
            .and_then(|index| play.stepper.interpolated_yaw(index, 1.0));
        self.orbit.go_behind(facing.unwrap_or(0.0) as f32);
    }

    /// Whether the last picture of a cutscene stays for this frame. Only one whose camera followed a clip does: after any other
    /// conversation the player goes on at once.
    fn lingers(&mut self, play: &Play, delta: f32) -> bool {
        let stepper = &play.stepper;
        if self.is_ready && shot::is_animated(stepper) {
            self.linger = LINGER;
            return false;
        }
        let is_between = self.is_ready
            && !stepper.dialogue_active()
            && !stepper.minigame_open()
            && !stepper.clock_is_held();
        self.linger = if is_between { self.linger - delta } else { 0.0 };
        self.linger > 0.0
    }

    /// Keep everything of the world still while the game's clock stands, or the last picture of a scene: models, particles and
    /// what shaders move. While the clock stands, the camera and the interface go on. People do not freeze for the moment that a
    /// line waits for its voice.
    fn hold_world(&mut self, tree: &mut Tree, play: &Play, lingers: bool, delta: f32) {
        let held = lingers || play.stepper.clock_is_held() && !play.stepper.awaits_voice();
        tree.set_node_speed(self.stage, if held { 0.0 } else { 1.0 });
        hold_time(tree, self.stage, &mut self.held_at, held, delta);
    }

    fn show_rooms(&mut self, tree: &mut Tree, play: &Play, models: &mut Models) {
        for (index, room) in self.rooms.iter_mut().enumerate() {
            if room.is_asked {
                continue;
            }
            let model = match models.ask(tree, &room.name) {
                Asked::Wait => continue,
                Asked::Never => {
                    // A hole in the area. Whoever reports it should find this in the log.
                    if room.name != NO_ROOM {
                        log::warn!("the room {} has no model", room.name);
                    }
                    room.is_asked = true;
                    continue;
                }
                Asked::Here(model) => model,
            };
            room.is_asked = true;
            let node = model.spawn(tree, self.hall, Transform::at(room.place));
            set_layers(tree, node, &model, true);
            self.lamps.add(tree, node, &model);
            self.flares.add(tree, node, &model);
            sprites::attach(tree, node, &model, BAKED);
            model.stand(tree, node, ROOM | GLOW);
            let loops = start_loops(tree, node, &model);
            self.sights.add(tree, self.stage, index, node, loops);
            room.model = Some(Part { node, model });
        }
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

    fn show_actors(&mut self, tree: &mut Tree, play: &Play, models: &mut Models, delta: f32) {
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
            models,
            lamps: &mut self.lamps,
            tiers: self.tiers,
            delta,
        };
        for (index, actor) in self.actors.iter_mut().enumerate() {
            if let Some(hold) = self.leaving.leaves(&play.stepper, index)
                && let Some(body) = actor.leave_body(tree)
            {
                self.leaving.add(body, hold);
            }
            actor.update(tree, &mut scene, index);
            self.sights.place(tree, play, index, actor.holder, delta);
        }
        let time = if play.stepper.clock_is_held() {
            0.0
        } else {
            delta
        };
        self.leaving
            .update(tree, self.tiers.at_least(Level::Low), time);
    }

    fn move_camera(&mut self, tree: &mut Tree, play: &Play, models: &mut Models, delta: f32) {
        if play.stepper.minigame_open() {
            self.is_away = true;
            return;
        }
        let now = tree
            .get::<Camera3d>(self.camera)
            .map_or_else(player_camera, |camera| camera.0);
        let now = Camera {
            transform: tree.global_transform(self.camera),
            ..now
        };
        let leader = play.focus().map(|index| play.position(index));
        let mut director = std::mem::take(&mut self.director);
        let directed = director.camera(tree, (self, models), play, now);
        self.director = director;
        let was_shot = self.before_shot.is_some();
        let (shot, near) = if let Some(camera) = directed {
            if self.before_shot.is_none() {
                self.before_shot = Some((self.orbit, play.focus(), leader.unwrap_or(Vec3::ZERO)));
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
            self.follow = None;
            (Shot::Still(framing), camera.near)
        } else {
            if let Some((orbit, who, stood)) = self.before_shot.take() {
                let stayed = leader.is_some_and(|leader| leader.distance(stood) <= STAYED);
                if stayed && play.focus() == who {
                    self.orbit = orbit;
                } else {
                    self.go_behind(play);
                    let at = leader.unwrap_or(Vec3::ZERO);
                    self.follow = Some(Follow::behind(self.orbit.yaw, at));
                }
            } else if let Some(mut follow) = self.follow.take() {
                let facing = play
                    .focus()
                    .and_then(|index| play.stepper.interpolated_yaw(index, 1.0));
                let at = leader.zip(facing);
                if let Some(yaw) = at
                    .and_then(|(at, facing)| follow.step(delta, self.orbit.yaw, at, facing as f32))
                {
                    self.orbit.yaw = yaw;
                    self.follow = Some(follow);
                }
            }
            let told = play.stepper.snapshot().presentation.camera;
            if told.facing_serial != self.facing_serial {
                self.facing_serial = told.facing_serial;
                if let Some(facing) = told.facing {
                    self.orbit.yaw = cotoroid_frontend::stepper::facing_to_yaw(facing) as f32;
                }
            }
            let head = leader.unwrap_or(Vec3::ZERO) + Vec3::Y * TARGET_HEIGHT;
            let stepper = &play.stepper;
            let target = head + aim::shoulder(tree, self.camera, stepper, head, self.orbit.yaw);
            let wanted = target + self.orbit.direction() * self.orbit.reach();
            let stops = orbit::stops(tree, self.camera, stepper, head, [target, wanted]);
            let shot = self.orbit.shot(target, stops);
            (Shot::Orbit(shot), NEAR)
        };
        let is_cut = was_shot != self.before_shot.is_some() || std::mem::take(&mut self.is_away);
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
        let keys_held = tree.resource::<View>().is_some_and(|view| view.keys_held);
        let takes_input = !keys_held && play.takes_world_input();
        choose_keys(tree, play);
        let Some(input) = tree.resource_mut::<Input>() else {
            return;
        };
        let held = keys::MOVES.map(|name| (name, input.actions.down(name)));
        for (name, is_down) in held {
            let is_down = is_down || pad::holds(tree, name);
            play.controller.action_event(name, is_down);
        }
        let aims = aim::is_soft(tree);
        let highest = if aims {
            aim::HIGHEST
        } else {
            // Back from where only the middle of the picture may look.
            orbit::HIGHEST.max(self.orbit.pitch - delta)
        };
        self.orbit.turn_below(aim::take_turn(tree), highest, aims);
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
        if !keys_held && play.stepper.control().camera != CameraOwner::Content {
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
        // A shut door may have lamps or a pane before what is solid of it. That does not make a field of it.
        let solid = shut.as_ref().and_then(|met| self.owner(tree, met.node));
        let shut = shut.map_or(f32::INFINITY, |met| met.hit.distance);
        let followers = |id: EntityId| stepper.control().party.contains(&id);
        let through = looked_through(tree, stepper);
        // A force field lets the camera through. So it is meant only if the leader looks through it too, at what is behind it.
        let leader = stepper
            .leader_index()
            .and_then(|index| self.actors.get(index));
        let eyes = leader.map(|leader| {
            let feet = Vec3::from(tree.global_transform(leader.holder).translation);
            feet + Vec3::Y * TARGET_HEIGHT
        });
        let is_between = |field: usize, end: Vec3| {
            let Some(eyes) = eyes else { return true };
            let (ray, max_distance) = Ray::between(eyes, end);
            let look = Pick {
                ray,
                max_distance,
                room: 0.0,
            };
            let mut there = tree.pick_models(self.stage, &look).into_iter();
            there.any(|one| self.owner(tree, one.node) == Some(field))
        };
        let mut fields = Vec::new();
        let field_before = |fields: &[usize], end| {
            let mut fields = fields.iter().copied();
            let field = fields.find(|field| is_between(*field, end))?;
            stepper.entity_id(field)
        };
        let mut best = None;
        for found in tree.pick_models(self.stage, &pick) {
            let Some(index) = self.owner(tree, found.node) else {
                continue;
            };
            let is_door = stepper.entity_kind(index) == Some(EntityKind::Door);
            if !is_pickable(stepper, index) || (found.distance > shut && !is_door) {
                continue;
            }
            if is_door && solid != Some(index) && found.distance < shut - 0.05 {
                fields.push(index);
                continue;
            }
            let Some(id) = stepper.entity_id(index) else {
                continue;
            };
            if through.contains(&id) {
                continue;
            }
            // Those who follow the leader stand in the way more often than they are meant.
            if !followers(id) {
                return field_before(&fields, found.point).or(Some(id));
            }
            best = best.or(Some(id));
        }
        let end = pick.ray.at(pick.max_distance.min(shut));
        field_before(&fields, end).or(best)
    }

    /// What to mark for someone or something under the mouse, if the leader can do anything with it.
    fn target(&self, tree: &mut Tree, stepper: &Stepper, id: EntityId) -> Option<halo::Target> {
        let index = stepper.index_of(id).filter(|_| offers(stepper, id))?;
        let actor = self.actors.get(index)?;
        let body = actor.body.filter(|_| actor.can_be_seen(tree));
        let borrowed = match body {
            Some(_) => Vec::new(),
            None => self.borrowing.parts(index).to_vec(),
        };
        let is_bare = body.is_none() && borrowed.is_empty();
        let mut hooks = halo::RING_BONES.iter().filter(|_| is_bare);
        let ring = hooks.find_map(|name| actor.hook(tree, name));
        let holder = tree.global_transform(actor.holder);
        Some(halo::Target {
            holder: actor.holder,
            body,
            borrowed,
            ring: ring.map(|at| holder.inverse().transform_point3(at)),
            kind: actor.halo_kind(),
        })
    }

    fn anchor(&self, tree: &mut Tree, stepper: &Stepper, id: EntityId) -> Option<Vec3> {
        let index = stepper.index_of(id)?;
        let kind = stepper.entity_kind(index)?;
        let actor = self.actors.get(index)?;
        let is_bare =
            matches!(kind, EntityKind::Door | EntityKind::Placeable) && !actor.can_be_seen(tree);
        is_bare.then(|| self.borrowing.name_place(tree, actor, index))
    }

    /// Whose place or model a node is, or belongs to.
    fn owner(&self, tree: &Tree, node: NodeId) -> Option<usize> {
        let above = std::iter::once(node)
            .chain(tree.ancestors(node))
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
    fn finish_loading(&mut self, tree: &mut Tree, models: &Models) {
        let waits = models.waiting() > 0
            || self.rooms.iter().any(|room| !room.is_asked)
            || self.actors.iter().any(|actor| actor.waits)
            || people::rehearses(tree, self.module_serial) > 0;
        if waits {
            return;
        }
        match tree.prepare_screen(self.screen) {
            Ok(0) => {
                self.is_ready = true;
                self.compiling.finish(tree);
            }
            Ok(left) => self.compiling.go_on(left),
            Err(error) => {
                log::error!("could not prepare the picture: {error}");
                self.is_ready = true;
                self.compiling = Compiling::default();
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

    fn tell(&mut self, tree: &mut Tree, play: &Play, models: &Models) {
        let stepper = &play.stepper;
        let pointer = aim::pointer(tree);
        let hovered = pointer.filter(|_| self.is_ready && play.takes_world_input());
        let is_soft = aim::is_soft(tree);
        let middle = tree.resource::<Window>().map(|window| window.size() / 2.0);
        let middle = middle.filter(|_| is_soft && self.is_ready);
        let middle = middle.and_then(|at| self.at(tree, stepper, at));
        let hovered = if is_soft {
            aim::target(tree).and_then(|index| stepper.entity_id(index))
        } else {
            hovered.and_then(|at| self.at(tree, stepper, at))
        };
        let target = hovered.and_then(|id| self.target(tree, stepper, id));
        if let Err(error) = self.halo.set(tree, target.as_ref()) {
            log::error!("could not mark what is under the mouse: {error}");
        }
        let anchor = hovered.and_then(|id| self.anchor(tree, stepper, id));
        let camera = tree
            .get::<Camera3d>(self.camera)
            .map_or_else(player_camera, |camera| camera.0);
        let camera = Camera {
            transform: tree.global_transform(self.camera),
            ..camera
        };
        let clips = if self.is_ready {
            0
        } else {
            people::rehearses(tree, self.module_serial)
        };
        let Some(view) = tree.resource_mut::<View>() else {
            return;
        };
        view.ready = self.is_ready;
        view.waiting = models.waiting() + clips;
        view.compiling = self.compiling.left;
        view.camera = camera;
        view.hovered = hovered;
        view.anchor = anchor;
        view.middle = middle;
        view.selected = view.selected.filter(|id| {
            stepper
                .index_of(*id)
                .is_some_and(|index| stepper.entity_alive(index))
        });
        view.letterbox = shot::is_letterboxed(stepper);
    }
}

/// Whether something can be done with it now: what a click does, or one of the other ways, such as forcing a box that has no
/// use of its own.
fn offers(stepper: &Stepper, id: EntityId) -> bool {
    stepper.with_display_affordances(|list| {
        hover_highlight(list, id)
            || list.iter().any(|one| {
                one.target == id && one.extra.iter().any(|way| way.unavailable.is_none())
            })
    })
}

/// Whether a click or an aim can mean this at all, as `pickable` of `module.gd` has it. What offers nothing now would only take
/// what is meant for someone behind it: a cage, scenery, a body without anything on it, or a doorway that stands open.
fn is_pickable(stepper: &Stepper, index: usize) -> bool {
    let is_offered = || {
        stepper
            .entity_id(index)
            .is_some_and(|id| offers(stepper, id))
    };
    let is_there = stepper.entity_alive(index) && !stepper.entity_is_staged(index);
    is_there
        && match stepper.entity_kind(index) {
            Some(EntityKind::Creature) => {
                !stepper.entity_view(index).is_some_and(|view| view.dead) || is_offered()
            }
            Some(EntityKind::Door) => stepper.entity_open(index) != Some(true) || is_offered(),
            Some(EntityKind::Placeable) => is_offered(),
            _ => false,
        }
}

/// Play all loops that a room has, side by side. Returns their layers.
pub fn start_loops(tree: &mut Tree, node: NodeId, model: &AreaModel) -> Vec<String> {
    let clips = &model.model.model.clips;
    let mut loops: Vec<&str> = clips
        .iter()
        .map(|clip| clip.name.as_str())
        .filter(|name| tracks::is_loop(name))
        .collect();
    loops.sort_unstable();
    let Some(rig) = tree.get_mut::<Rig>(node) else {
        return Vec::new();
    };
    let at_once = siloxide::asset::Play {
        fade: 0.0,
        ..Default::default()
    };
    let flocks = rooms::flock_speeds(&model.model.model);
    for name in &loops {
        let how = siloxide::asset::Play {
            speed: flocks.get(*name).copied().unwrap_or(1.0),
            ..at_once
        };
        // The names come from the model itself.
        _ = rig.player.set_looping(name, LoopMode::Loop);
        _ = rig.player.layer(name).play_with(name, how);
    }
    sprites::play_rest(rig, model);
    loops.into_iter().map(str::to_owned).collect()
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

#[cfg(test)]
mod hold_tests {
    use super::*;

    struct Holder {
        since: Option<f64>,
        held: bool,
    }

    impl Behavior for Holder {
        fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
            hold_time(tree, node, &mut self.since, self.held, delta);
        }
    }

    #[test]
    fn shaders_see_the_same_time_in_every_frame_of_a_pause() -> Result<(), BoxError> {
        let mut robot = siloxide::testing::Robot::new(crate::config(), |tree, _| {
            let root = tree.root();
            let node = tree.spawn_3d(root, "holder", Transform::default());
            tree.insert(node, Camera3d(player_camera()));
            let screen = tree.spawn(node, "screen");
            tree.insert(screen, Screen3d::new(node));
            let (since, held) = (None, false);
            tree.attach(node, Holder { since, held });
            Ok(())
        })?;
        let mut shown = |held: bool, step: f32| -> Result<f64, BoxError> {
            let tree = robot.tree();
            let node = tree.find(tree.root(), "holder").ok_or("no holder")?;
            tree.behavior_mut::<Holder>(node).ok_or("no holder")?.held = held;
            robot.game().delta = step;
            robot.frame()?;
            Ok(robot.tree().world_time(node))
        };
        shown(false, 0.02)?;
        let before = shown(false, 0.02)?;
        assert!(before > 0.0);
        for step in [0.02, 0.1, 0.005] {
            let now = shown(true, step)?;
            assert!((now - before).abs() < 1e-6, "{before} became {now}");
        }
        let after = shown(false, 0.02)?;
        assert!(
            (after - before - 0.02).abs() < 1e-6,
            "{before} went on to {after}"
        );
        Ok(())
    }
}
