// SPDX-License-Identifier: GPL-3.0-or-later
//! Which rooms are drawn. The original draws only those that the area's VIS file lists for the room that the camera is in, with
//! whoever is in them. Nothing here reaches the core: it goes on everywhere.
//!
//! What decides is [`Sight`], which knows nothing of the engine. [`Sights`] tells the engine's [`Rooms3d`].

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_formats::vis::Vis;
use cotoroid_frontend::room_vis::RoomVisibility;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::ResourceType;
use siloxide::asset::{Aabb, Model, TrackValues};
use siloxide::prelude::*;
use siloxide::world::{InRoom3d, Rig, Rooms3d};

use super::emitters::{Controllers, EmitterNotes};
use super::materials::notes;
use super::tracks::is_loop;
use crate::play::Play;

/// How long a room stays after it was last seen, in seconds.
const STAYS: f32 = 0.25;
/// How often it is looked up which room someone is in, and something that stands still, in seconds.
const SOMEONE_EVERY: f32 = 0.25;
const SOMETHING_EVERY: f32 = 2.0;
/// A camera so near to a room is in it, in metres.
const MARGIN: f32 = 0.5;
/// A room lies within another when this share of it does.
const ENCLOSED: f32 = 0.99;
/// The loops of a room stand still when the camera is further away from it than this, in metres.
const LOOPS_WITHIN: f32 = 35.0;
/// A flock flies no faster than this, in metres a second. The content's own are the fastest things near the eye.
const FLOCK_SPEED: f32 = 5.0;

/// Which rooms are seen from which, by their places in the layout.
#[derive(Debug, Clone, Default)]
pub struct Sight {
    /// Empty if the area has no list of it. Then all are.
    sees: Vec<Vec<usize>>,
    bounds: Vec<Option<Aabb>>,
    /// Rooms that no list names. They are for scenes that play elsewhere.
    apart: Vec<usize>,
}

fn holds(bounds: &Aabb, place: Vec3) -> bool {
    place.cmpge(bounds.min).all() && place.cmple(bounds.max).all()
}

fn volume(bounds: &Aabb) -> f32 {
    (bounds.max - bounds.min).max(Vec3::ZERO).element_product()
}

fn common(one: &Aabb, other: &Aabb) -> f32 {
    volume(&Aabb::new(one.min.max(other.min), one.max.min(other.max)))
}

impl Sight {
    #[must_use]
    pub fn new(rooms: &[String], vis: Option<&Vis>, has_floor: &[bool]) -> Self {
        let table = vis.map(|vis| RoomVisibility::build(rooms, vis, has_floor));
        let table = table.unwrap_or_default();
        let places = |list: &[u32]| list.iter().map(|room| *room as usize).collect();
        Self {
            sees: table.sets.iter().map(|set| places(set)).collect(),
            bounds: vec![None; rooms.len()],
            apart: places(&table.apart),
        }
    }

    pub fn set_bounds(&mut self, room: usize, bounds: Option<Aabb>) {
        if let Some(own) = self.bounds.get_mut(room) {
            *own = bounds;
        }
    }

    /// The room that the camera is in: `known`, if it is in that one, or else the smallest that it is in.
    #[must_use]
    pub fn room_at(&self, camera: Vec3, known: Option<usize>) -> Option<usize> {
        let around = self.bounds.iter().enumerate().filter_map(|(room, bounds)| {
            let bounds = bounds.as_ref()?;
            holds(&bounds.grown(MARGIN), camera).then(|| (room, volume(bounds)))
        });
        let around: Vec<(usize, f32)> = around.collect();
        let is_known = around.iter().any(|(room, _)| Some(*room) == known);
        let smallest = around.iter().min_by(|a, b| a.1.total_cmp(&b.1));
        match smallest {
            Some((room, _)) if !is_known => Some(*room),
            _ => known,
        }
    }

    /// The rooms to draw while the player has the camera, or `None` for all of them.
    #[must_use]
    pub fn seen(&self, camera: Vec3, leader: Option<usize>) -> Option<BTreeSet<usize>> {
        if self.sees.is_empty() {
            return None;
        }
        // Those that the leader's room shows as well, so that the party stays there when the camera goes back through a wall.
        let from = [self.room_at(camera, leader), leader];
        let from: Vec<usize> = from.into_iter().flatten().collect();
        (!from.is_empty()).then(|| {
            let lists = from.iter().filter_map(|room| self.sees.get(*room));
            lists.flatten().copied().collect()
        })
    }

    /// The same while a scene has the camera: everything, but for what is built into the space of the set that the scene plays in.
    #[must_use]
    pub fn seen_in_scene(&self, camera: Vec3, speaker: Option<usize>) -> Option<BTreeSet<usize>> {
        let here = self.room_at(camera, speaker)?;
        let bounds = self.bounds.get(here)?.as_ref()?;
        if !holds(&bounds.grown(MARGIN), camera) {
            return None;
        }
        let all = 0..self.bounds.len();
        let cut: BTreeSet<usize> = all
            .clone()
            .filter(|other| self.clash(here, *other))
            .collect();
        (!cut.is_empty()).then(|| all.filter(|room| !cut.contains(room)).collect())
    }

    /// Whether two rooms cut into each other, one of which no list names.
    fn clash(&self, one: usize, other: usize) -> bool {
        let (apart, usual) = match (self.apart.contains(&one), self.apart.contains(&other)) {
            (true, false) => (one, other),
            (false, true) => (other, one),
            _ => return false,
        };
        let (Some(Some(apart)), Some(Some(usual))) =
            (self.bounds.get(apart), self.bounds.get(usual))
        else {
            return false;
        };
        let common = common(apart, usual);
        common > 0.0 && common < ENCLOSED * volume(apart)
    }

    /// The room of something that stands beside the floor. It may be in several, and is there as long as one of them is.
    /// A door stands at the edge of its room or a little outside, where the bounds of a room far off may be around it too.
    #[must_use]
    pub fn room_beside(&self, place: Vec3, shown: Option<&BTreeSet<usize>>) -> Option<usize> {
        let bounds = self.bounds.iter().enumerate();
        let around = bounds
            .filter(|(_, bounds)| bounds.is_some_and(|bounds| holds(&bounds.grown(MARGIN), place)));
        let mut around = around.map(|(room, _)| room).peekable();
        let first = around.peek().copied();
        around
            .find(|room| shown.is_none_or(|shown| shown.contains(room)))
            .or(first)
    }
}

/// Draw these rooms. Those that drop out stay for a moment, unless they have to go at once.
fn draw(rooms: &mut Rooms3d, seen: Vec<NodeId>, at_once: bool) {
    rooms.stays = if at_once { 0.0 } else { STAYS };
    rooms.enter(seen);
}

/// Where an entity was looked up to be.
#[derive(Debug, Default, Clone, Copy)]
struct Seat {
    /// Seconds until it is looked up again.
    wait: f32,
    /// It is beside the floor, so its room depends on which ones are drawn.
    is_beside: bool,
}

/// The rooms of the present area in the engine.
#[derive(Debug, Default)]
pub struct Sights {
    sight: Sight,
    nodes: Vec<Option<NodeId>>,
    shown: Option<BTreeSet<usize>>,
    /// A room has come that the engine was not told to show or not.
    has_new: bool,
    /// Whether those who are in a room that is not drawn are not drawn either.
    hides_people: bool,
    seats: Vec<Seat>,
    /// The loops of each room, and whether they stand still.
    loops: Vec<(Vec<String>, bool)>,
}

impl Sights {
    /// Begin with an area whose rooms are not there yet. `owner` gets the [`Rooms3d`].
    pub fn enter(tree: &mut Tree, owner: NodeId, play: &Play) -> Self {
        let Some(module) = play.module() else {
            return Self::default();
        };
        let names: Vec<String> = module.rooms.iter().map(|room| room.model.clone()).collect();
        let vis = play.audio.read(&module.area, ResourceType::Vis);
        let vis = vis.unwrap_or_else(|error| {
            log::warn!("could not read what is seen from where: {error}");
            None
        });
        let vis = vis.and_then(|bytes| match Vis::parse(&bytes) {
            Ok((vis, _)) => Some(vis),
            Err(error) => {
                log::warn!("could not read what is seen from where: {error}");
                None
            }
        });
        let floors = play.stepper.rooms_with_floor(names.len());
        let mut rooms = Rooms3d::new();
        rooms.stays = STAYS;
        tree.insert(owner, rooms);
        Self {
            sight: Sight::new(&names, vis.as_ref(), &floors),
            nodes: vec![None; names.len()],
            shown: None,
            has_new: false,
            hides_people: false,
            seats: Vec::new(),
            loops: vec![Default::default(); names.len()],
        }
    }

    /// A room is there now, with the clips that go on in it.
    pub fn add(
        &mut self,
        tree: &mut Tree,
        owner: NodeId,
        room: usize,
        node: NodeId,
        loops: Vec<String>,
    ) {
        self.sight.set_bounds(room, tree.model_bounds(node));
        if let Some(own) = self.nodes.get_mut(room) {
            *own = Some(node);
            self.has_new = true;
            self.loops[room] = (loops, false);
        }
        if let Some(rooms) = tree.get_mut::<Rooms3d>(owner) {
            rooms.add(node, []);
        }
    }

    /// Draw what can be seen from the camera. `is_scene` is whether the content has the camera.
    pub fn update(
        &mut self,
        tree: &mut Tree,
        owner: NodeId,
        play: &Play,
        camera: Vec3,
        is_scene: bool,
    ) {
        let room = |index: Option<usize>| Some(play.stepper.footstep_room(index?)? as usize);
        let shown = if is_scene {
            let speaker = play
                .stepper
                .dialogue()
                .and_then(|dialogue| dialogue.speaker);
            let speaker = speaker.and_then(|id| play.stepper.index_of(id));
            self.sight.seen_in_scene(camera, room(speaker))
        } else {
            self.sight.seen(camera, room(play.focus()))
        };
        // A scene shows everyone.
        self.hides_people = !is_scene && shown.is_some();
        if shown != self.shown || std::mem::take(&mut self.has_new) {
            let nodes = shown
                .iter()
                .flatten()
                .filter_map(|room| *self.nodes.get(*room)?);
            let nodes: Vec<NodeId> = nodes.collect();
            if let Some(rooms) = tree.get_mut::<Rooms3d>(owner) {
                // What a scene leaves out would stand before its camera.
                draw(rooms, nodes, is_scene && shown.is_some());
            }
            self.shown = shown;
            for seat in self.seats.iter_mut().filter(|seat| seat.is_beside) {
                seat.wait = 0.0;
            }
        }
        for ((node, bounds), (loops, stands)) in self
            .nodes
            .iter()
            .zip(&self.sight.bounds)
            .zip(&mut self.loops)
        {
            let (Some(node), Some(bounds)) = (node, bounds) else {
                continue;
            };
            let away = camera.distance(camera.clamp(bounds.min, bounds.max)) > LOOPS_WITHIN;
            if away == *stands || loops.is_empty() {
                continue;
            }
            *stands = away;
            let Some(rig) = tree.get_mut::<Rig>(*node) else {
                continue;
            };
            for name in loops {
                let mut layer = rig.player.layer(name);
                if away {
                    layer.pause();
                } else {
                    layer.resume();
                }
            }
        }
    }

    /// Put an entity into the room that it is in, so that it is only drawn with that.
    pub fn place(
        &mut self,
        tree: &mut Tree,
        play: &Play,
        index: usize,
        holder: NodeId,
        delta: f32,
    ) {
        if self.seats.len() <= index {
            self.seats.resize(index + 1, Seat::default());
        }
        let seat = &mut self.seats[index];
        if !self.hides_people || play.stepper.entity_is_staged(index) {
            *seat = Seat::default();
            tree.remove::<InRoom3d>(holder);
            return;
        }
        seat.wait -= delta;
        if seat.wait > 0.0 {
            return;
        }
        let kind = play.stepper.entity_kind(index);
        let is_someone = matches!(kind, Some(EntityKind::Creature | EntityKind::Player));
        let every = if is_someone {
            SOMEONE_EVERY
        } else {
            SOMETHING_EVERY
        };
        // Not all of them in the same frame.
        seat.wait = every * (1.0 + (index % 8) as f32 / 8.0);
        let known = play.stepper.footstep_room(index).map(|room| room as usize);
        seat.is_beside = known.is_none();
        let room = known.or_else(|| {
            self.sight
                .room_beside(play.position(index), self.shown.as_ref())
        });
        match room.and_then(|room| *self.nodes.get(room)?) {
            Some(node) => {
                tree.insert(holder, InRoom3d(node));
            }
            None => {
                tree.remove::<InRoom3d>(holder);
            }
        }
    }
}

/// How fast each loop of a room is played, for those that carry a flock too fast. The others go at their own speed.
#[must_use]
pub fn flock_speeds(model: &Model) -> BTreeMap<String, f32> {
    #[derive(Debug, Clone, Default, serde::Deserialize)]
    #[serde(default)]
    struct Notes {
        emitter: Option<EmitterNotes>,
        static_controllers: Controllers,
    }
    let flocks: Vec<usize> = (0..model.nodes.len())
        .filter(|index| {
            let own: Notes = notes(model.nodes[*index].extras.as_deref());
            let fps = own
                .static_controllers
                .get("fps")
                .and_then(|fps| fps.first());
            own.emitter.is_some_and(|emitter| {
                emitter.update.as_deref() == Some("single")
                    && emitter.blend.as_deref() != Some("lighten")
                    && emitter.x_grid * emitter.y_grid > 1
                    && fps.is_some_and(|fps| *fps > 0.0)
            })
        })
        .collect();
    let carriers: BTreeSet<&str> = flocks
        .into_iter()
        .flat_map(|index| {
            std::iter::successors(Some(index), |index| model.nodes[*index].parent)
                .map(|index| model.nodes[index].name.as_str())
        })
        .collect();
    let mut speeds = BTreeMap::new();
    for clip in model
        .clips
        .iter()
        .filter(|clip| is_loop(&clip.name) && clip.duration > 0.0)
    {
        let ways = clip.tracks.iter().filter_map(|track| match &track.values {
            TrackValues::Translation(places) if carriers.contains(track.target.as_str()) => Some(
                places
                    .windows(2)
                    .map(|pair| pair[0].distance(pair[1]))
                    .sum::<f32>(),
            ),
            _ => None,
        });
        let fastest = ways.fold(0.0, f32::max) / clip.duration;
        if fastest > FLOCK_SPEED {
            speeds.insert(clip.name.clone(), FLOCK_SPEED / fastest);
        }
    }
    speeds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sight(list: &str, bounds: &[[f32; 2]]) -> Sight {
        let names: Vec<String> = (0..bounds.len())
            .map(|room| format!("room{room}"))
            .collect();
        let (vis, _) = Vis::parse(list.as_bytes()).expect("it is a list");
        let mut sight = Sight::new(&names, Some(&vis), &vec![true; names.len()]);
        for (room, [from, to]) in bounds.iter().enumerate() {
            let own = Aabb::new(Vec3::new(*from, 0.0, 0.0), Vec3::new(*to, 3.0, 4.0));
            sight.set_bounds(room, Some(own));
        }
        sight
    }

    const LIST: &str = "room0 1\n  room1\nroom1 1\n  room2\nroom2 1\n  room1\n";

    #[test]
    fn only_what_the_list_names_is_drawn() {
        let sight = sight(LIST, &[[0.0, 5.0], [5.0, 10.0], [10.0, 15.0]]);
        let at = |x: f32| Vec3::new(x, 1.0, 1.0);
        assert_eq!(sight.seen(at(2.0), Some(0)), Some(BTreeSet::from([0, 1])));
        // The leader is still in the first room, so it stays.
        let seen = sight.seen(at(12.0), Some(0));
        assert_eq!(seen, Some(BTreeSet::from([0, 1, 2])));
        // From nowhere, one sees everything.
        assert_eq!(sight.seen(at(-50.0), None), None);
        assert_eq!(sight.seen_in_scene(at(2.0), None), None);
        assert_eq!(Sight::default().seen(at(2.0), Some(0)), None);
    }

    #[test]
    fn a_door_at_the_edge_of_a_room_is_drawn_with_it() {
        // The first room is somewhere else, and wide enough to be around the others.
        let sight = sight(LIST, &[[-50.0, 50.0], [5.0, 10.0], [10.5, 15.0]]);
        let door = Vec3::new(10.2, 1.0, 1.0);
        let beside = |shown: &[usize]| {
            let shown = shown.iter().copied().collect();
            sight.room_beside(door, Some(&shown))
        };
        assert_eq!(beside(&[1]), Some(1));
        assert_eq!(beside(&[2]), Some(2));
        assert_eq!(beside(&[]), Some(0));
        assert_eq!(sight.room_beside(door, None), Some(0));
        let far = Vec3::new(-80.0, 1.0, 1.0);
        assert_eq!(sight.room_beside(far, None), None);
    }

    #[test]
    fn a_scene_does_not_show_what_is_built_into_its_set() {
        // No list names the last room, and it cuts into the second.
        let sight = sight(LIST, &[[0.0, 5.0], [5.0, 10.0], [10.0, 15.0], [8.0, 12.0]]);
        let camera = Vec3::new(9.0, 1.0, 1.0);
        let seen = sight
            .seen_in_scene(camera, Some(3))
            .expect("something is left out");
        assert_eq!(seen, BTreeSet::from([0, 3]));
        let seen = sight
            .seen_in_scene(camera, Some(1))
            .expect("something is left out");
        assert_eq!(seen, BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn a_room_that_a_scene_cuts_out_goes_at_once() -> Result<(), BoxError> {
        let mut robot = siloxide::testing::Robot::new(crate::config(), |tree, _| {
            let root = tree.root();
            let owner = tree.spawn(root, "owner");
            let mut rooms = Rooms3d::new();
            rooms.stays = STAYS;
            for name in ["here", "there"] {
                let room = tree.spawn(owner, name);
                rooms.add(room, []);
            }
            tree.insert(owner, rooms);
            Ok(())
        })?;
        let tree = robot.tree();
        let owner = tree.find(tree.root(), "owner").ok_or("no owner")?;
        let [here, there] = ["here", "there"].map(|name| tree.find(owner, name));
        let (here, there) = here.zip(there).ok_or("no rooms")?;
        for (at_once, stays) in [(false, true), (true, false)] {
            let tree = robot.tree();
            let rooms = tree.get_mut::<Rooms3d>(owner).ok_or("no rooms")?;
            draw(rooms, vec![here, there], false);
            robot.frame()?;
            let tree = robot.tree();
            let rooms = tree.get_mut::<Rooms3d>(owner).ok_or("no rooms")?;
            draw(rooms, vec![here], at_once);
            robot.frame()?;
            let rooms = robot.tree().get::<Rooms3d>(owner).ok_or("no rooms")?;
            assert_eq!(rooms.is_there(there), stays, "at once: {at_once}");
        }
        Ok(())
    }
}
