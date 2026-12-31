// SPDX-License-Identifier: GPL-3.0-or-later
//! Points at everything in every area, with each way of playing, from several places, and looks whether the frontend selects it.
//!
//! Nothing is clicked. Each try begins with the same copy of the world, in which only the leader stands somewhere else, so that
//! no try changes what the next one finds. Whether a thing can be seen at a point of the picture is asked of the engine here,
//! without the rules of the frontend, and so a thing that is hidden is told from one that is not selected though it is seen.
//!
//! Each area is a process of its own. What it finds is written down thing by thing: a run that was stopped goes on after the
//! last one, and so does an area whose process ended, without the thing at which that happened.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use cotoroid_core::World;
use cotoroid_protocol::{Affordance, EntityId, EntityKind, Position};
use cotoroid_resources::{ResolvedConfig, ResourceManager, StackOptions};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::area::cast::Cast;
use cotoroid_siloxide::area::orbit::{DOOR, ROOM, SWINGING};
use cotoroid_siloxide::play::{Play, from_core};
use cotoroid_siloxide::traps::Named;
use cotoroid_siloxide::ui::hud::fight::Fight;
use cotoroid_siloxide::ui::{Shown, hud};
use serde_json::{Value, json};
use siloxide::asset::Ray;
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::world::Pick;

use crate::player::{NotRun, Player, Result, Style};
use crate::{Arguments, MARK, START, setup};

/// How much time a frame takes, in seconds. At this rate the work is half of what it is at 60 frames a second, and some play so.
const FRAME: f32 = 1.0 / 30.0;
/// A process says nothing for no longer than this, in seconds on the clock, or it is ended.
const SILENCE: Duration = Duration::from_secs(120);
/// So many places are tried for each thing.
const PLACES: usize = 4;
/// So many pictures of each thing that is wrong are kept for an area, and one of what is hidden.
const PICTURES: usize = 3;
/// A window for each area in turn. The interface is made for a height of 810.
const SIZES: [Vec2; 4] = [
    Vec2::new(1280.0, 720.0),
    Vec2::new(1920.0, 1080.0),
    Vec2::new(1600.0, 1000.0),
    Vec2::new(2560.0, 1080.0),
];

/// The window that an area is shown in.
pub fn size(module: &str) -> Vec2 {
    let sum: usize = module.bytes().map(usize::from).sum();
    SIZES[sum % SIZES.len()]
}

/// Something that can be pointed at.
#[derive(Debug, Clone, Copy)]
struct Thing {
    id: EntityId,
    kind: EntityKind,
    is_enemy: bool,
    is_mine: bool,
}

impl Thing {
    fn what(self) -> &'static str {
        match self.kind {
            _ if self.is_mine => "mine",
            EntityKind::Door => "door",
            EntityKind::Creature if self.is_enemy => "enemy",
            EntityKind::Creature => "person",
            _ => "object",
        }
    }

    /// From how far away it is tried, in metres.
    fn distances(self) -> &'static [f64] {
        match self.what() {
            "enemy" => &[3.0, 7.0, 13.0],
            "mine" => &[3.5, 5.0],
            _ => &[1.5, 2.5, 4.0],
        }
    }
}

/// How one try went: `passed`, `failed`, `hidden` when a player could not see the thing there, or `not run`.
#[derive(Debug)]
struct Try {
    result: &'static str,
    cause: String,
}

impl Try {
    fn new(result: &'static str, cause: impl Into<String>) -> Self {
        let cause = cause.into();
        Self { result, cause }
    }
}

/// What is there at a point of the picture.
#[derive(Debug, Clone, PartialEq)]
enum Front {
    Wanted,
    Other(EntityId),
    /// A force field through which the camera looks and the leader does not, because it is behind them or beside them. A click goes
    /// through it too: that is a rule of the frontend, and nothing that is wrong.
    Passed,
    /// A force field is between the leader and the thing.
    Field,
    /// A wall, or nothing at all.
    Wall,
}

/// Something that a line of sight goes through.
#[derive(Debug, Clone, Copy)]
struct Met {
    id: EntityId,
    far: f32,
    /// Where one looks at it.
    at: Vec3,
    /// A force field, which one can see through.
    is_field: bool,
}

/// The area as it is drawn, asked of the engine and not of the frontend.
struct Eye<'a> {
    tree: &'a Tree,
    play: &'a Play,
    cast: &'a Cast,
    camera: siloxide::render::Camera,
    size: Vec2,
}

impl<'a> Eye<'a> {
    /// The window is only in the tree while a frame runs.
    fn open(player: &'a mut Player) -> Result<Self> {
        let size = player.window();
        let tree: &Tree = player.robot.tree();
        Ok(Self {
            tree,
            play: tree.resource::<Play>().ok_or("no game")?,
            cast: tree.resource::<Cast>().ok_or("no area")?,
            camera: tree.resource::<View>().ok_or("no area")?.camera,
            size,
        })
    }

    fn owner(&self, node: NodeId) -> Option<EntityId> {
        let above: Vec<_> = std::iter::once(node)
            .chain(self.tree.ancestors(node))
            .collect();
        let mut members = self.cast.members.iter();
        members.find(|one| above.contains(&one.holder))?.id
    }

    /// Everything at a pixel that belongs to someone, the nearest first. The party is left out: those who stand in the way are not
    /// meant.
    fn along(&self, pixel: Vec2) -> Vec<Met> {
        let pick = Pick::at(&self.camera, pixel, self.size, 0.0);
        let far = pick.max_distance;
        let stage = self.cast.stage;
        let met = |mask| self.tree.cast_ray(stage, &pick.ray, far, mask);
        let wall = met(ROOM).map_or(f32::INFINITY, |met| met.hit.distance);
        let shut = met(DOOR | SWINGING).map_or(f32::INFINITY, |met| met.hit.distance);
        let stepper = &self.play.stepper;
        let party = &stepper.control().party;
        let mut all = Vec::new();
        for one in self.tree.pick_models(stage, &pick) {
            let Some(id) = self.owner(one.node) else {
                continue;
            };
            // Sounds and waypoints have a place, and nothing to be seen.
            let kind = self.kind(id);
            let is_seen = matches!(
                kind,
                Some(EntityKind::Door | EntityKind::Creature | EntityKind::Placeable)
            );
            if !is_seen || party.contains(&id) || one.distance >= wall {
                continue;
            }
            let is_field = kind == Some(EntityKind::Door) && one.distance < shut - 0.05;
            all.push(Met {
                id,
                far: one.distance,
                at: one.point,
                is_field,
            });
        }
        all
    }

    /// Whether a field is between the leader's head and a place.
    fn is_between(&self, field: EntityId, place: Vec3) -> bool {
        let leader = self.play.stepper.leader_index();
        let Some(leader) = leader.map(|index| self.play.position(index)) else {
            return false;
        };
        let (ray, max_distance) = Ray::between(leader + Vec3::Y * 1.2, place);
        let look = Pick {
            ray,
            max_distance,
            room: 0.0,
        };
        let there = self.tree.pick_models(self.cast.stage, &look);
        there.iter().any(|one| self.owner(one.node) == Some(field))
    }

    fn front(&self, pixel: Vec2, wanted: EntityId) -> Front {
        let mut fields = Vec::new();
        for one in self.along(pixel) {
            if one.is_field {
                fields.push(one.id);
                continue;
            }
            let field = fields.iter().find(|id| self.is_between(**id, one.at));
            return match field {
                Some(field) if *field == wanted => Front::Wanted,
                Some(_) if one.id == wanted => Front::Field,
                _ if one.id == wanted => Front::Wanted,
                _ if fields.contains(&wanted) => Front::Passed,
                _ => Front::Other(one.id),
            };
        }
        // Nothing but the wall behind them.
        let pick = Pick::at(&self.camera, pixel, self.size, 0.0);
        let stage = self.cast.stage;
        let wall = self
            .tree
            .cast_ray(stage, &pick.ray, pick.max_distance, ROOM);
        let end = pick
            .ray
            .at(wall.map_or(pick.max_distance, |met| met.hit.distance));
        match fields.iter().find(|id| self.is_between(**id, end)) {
            Some(field) if *field == wanted => Front::Wanted,
            _ if fields.contains(&wanted) => Front::Passed,
            _ => Front::Wall,
        }
    }

    fn kind(&self, id: EntityId) -> Option<EntityKind> {
        let index = self.play.stepper.index_of(id)?;
        self.play.stepper.entity_kind(index)
    }

    fn is_enemy(&self, id: EntityId) -> bool {
        let stepper = &self.play.stepper;
        let index = stepper.index_of(id);
        index.is_some_and(|index| stepper.is_attackable(index))
    }

    fn kind_name(&self, id: EntityId) -> &'static str {
        match self.kind(id) {
            Some(EntityKind::Door) => "door",
            Some(EntityKind::Creature | EntityKind::Player) => "creature",
            Some(EntityKind::Placeable) => "object",
            _ => "thing",
        }
    }

    /// The points of a thing: its middle, and then others from the middle outwards.
    fn points(&self, id: EntityId) -> Option<Vec<Vec3>> {
        let member = self.cast.find(id)?;
        let body = member.body.as_ref();
        let bounds = body.and_then(|body| self.tree.model_bounds(body.node));
        let Some(bounds) = bounds else {
            let feet = Vec3::from(self.tree.global_transform(member.holder).translation);
            return Some([0.5, 1.0, 0.2].map(|high| feet + Vec3::Y * high).into());
        };
        let (middle, half) = (bounds.center(), bounds.extents());
        let right = Vec3::from(self.camera.transform.matrix3.x_axis);
        // How far it goes to the side as the camera sees it.
        let wide = (half.x * right.x.abs() + half.z * right.z.abs()).max(0.05);
        let mut shares = Vec::new();
        for up in [0.0, 0.3, -0.3, 0.6, -0.6, 0.85, -0.85] {
            for side in [0.0, 0.3, -0.3, 0.6, -0.6, 0.85, -0.85] {
                shares.push(Vec2::new(side, up));
            }
        }
        shares.sort_by(|one, other| one.length().total_cmp(&other.length()));
        let at = |share: Vec2| middle + right * wide * share.x + Vec3::Y * half.y * share.y;
        Some(shares.into_iter().map(at).collect())
    }

    /// The pixels at which a thing is seen and nothing before it, the nearest to its middle first.
    fn seen_at(&self, id: EntityId) -> Vec<Vec2> {
        let points = self.points(id).unwrap_or_default().into_iter();
        let pixels = points.filter_map(|point| self.camera.project(point, self.size));
        let is_in = |at: &Vec2| {
            at.cmpgt(Vec2::splat(2.0)).all() && at.cmplt(self.size - Vec2::splat(2.0)).all()
        };
        pixels
            .filter(is_in)
            .filter(|at| self.front(*at, id) == Front::Wanted)
            .collect()
    }

    /// What hides a thing, in words.
    fn hidden_by(&self, id: EntityId) -> String {
        let Some(member) = self.cast.find(id) else {
            return "it is not in the scene".to_owned();
        };
        if !self.tree.is_shown(member.holder) {
            return "it is in a room that is not drawn".to_owned();
        }
        let points = self.points(id).unwrap_or_default();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for point in points {
            let at = self.camera.project(point, self.size);
            let is_in = |at: &Vec2| at.cmpgt(Vec2::ZERO).all() && at.cmplt(self.size).all();
            let what = match at.filter(is_in).map(|at| self.front(at, id)) {
                None => "the edge of the picture",
                Some(Front::Other(other)) => self.kind_name(other),
                Some(Front::Passed) => {
                    "a rule: a click goes through a field that is not before the leader"
                }
                Some(Front::Field) => "a force field before the leader",
                Some(_) => "a wall",
            };
            *counts.entry(what).or_default() += 1;
        }
        let most = counts.into_iter().max_by_key(|(_, count)| *count);
        most.map_or_else(
            || "nothing is to be seen of it".to_owned(),
            |(what, _)| format!("hidden by {what}"),
        )
    }

    /// What was selected in place of a thing that is seen at a pixel.
    fn instead(&self, pixel: Vec2, wanted: EntityId, chosen: Option<EntityId>) -> String {
        let Some(chosen) = chosen else {
            return "it is seen there and nothing is selected".to_owned();
        };
        let along = self.along(pixel);
        let far = |id| {
            along
                .iter()
                .find(|one| one.id == id)
                .map(|one| (one.far, one.is_field))
        };
        let place = match (far(chosen), far(wanted)) {
            (Some((_, true)), _) => "that is a force field",
            (Some((own, _)), Some((other, _))) if own < other => "before it",
            (Some(_), _) => "behind it",
            (None, _) => "beside it",
        };
        let name = self.kind_name(chosen);
        format!("it is seen there and a {name} {place} is selected")
    }
}

/// Move the game on by some frames without drawing them.
fn run(player: &mut Player, frames: u32) -> Result {
    for _ in 0..frames {
        player.robot.game().step_undrawn()?;
    }
    Ok(())
}

/// How far a place is from where the camera looks, in radians to the right and up, and how far the camera is behind the leader
/// compared to it.
fn astray(player: &mut Player, place: Vec3) -> Result<(Vec2, f32)> {
    let head = player.stands()? + Vec3::Y * 1.2;
    let view = player.robot.tree().resource::<View>().ok_or("no area")?;
    let camera = view.camera.transform;
    let own = camera.inverse().transform_point3(place);
    let angles = Vec2::new(own.x.atan2(-own.z), own.y.atan2(own.x.hypot(own.z)));
    let eye = Vec3::from(camera.translation);
    let gain = eye.distance(place) / head.distance(place).max(0.5);
    Ok((angles, gain.clamp(1.0, 4.0)))
}

/// Turn the camera until a place is in the middle, or as near to it as the camera goes. Returns how far it still is, in pixels.
fn face(player: &mut Player, mut place: impl FnMut(&mut Player) -> Result<Vec3>) -> Result<f32> {
    let mut before = Vec2::INFINITY;
    for round in 0..40 {
        let at = place(player)?;
        let (off, gain) = astray(player, at)?;
        // Someone may never stand still, and the camera does not go up and down for ever.
        if off.length() < 0.006 || (round > 2 && (off - before).length() < 0.002) {
            break;
        }
        before = off;
        player.turn_by(off * gain * Vec2::new(0.95, -0.95))?;
        // It takes so long until the picture shows it.
        run(player, 3)?;
    }
    // Near a wall the camera goes out again slowly.
    run(player, 4)?;
    let at = place(player)?;
    Ok(player.off(at)?.length())
}

/// Turn the camera with the right button of the mouse, until a place is well within the picture.
fn show(player: &mut Player, id: EntityId) -> Result {
    let size = player.window();
    for _ in 0..12 {
        let at = middle(player, id)?;
        let (off, gain) = astray(player, at)?;
        let seen = player.off(at)?.abs();
        if off.x.abs() < 1.2 && seen.x < size.x * 0.25 && seen.y < size.y * 0.25 {
            break;
        }
        // The area turns by 0.01 for each unit of the interface.
        player.drag_view(off * gain * Vec2::new(100.0, -100.0))?;
        run(player, 4)?;
    }
    run(player, 10)
}

/// The middle of what is seen of a thing.
fn middle(player: &mut Player, id: EntityId) -> Result<Vec3> {
    let points = Eye::open(player)?.points(id);
    let first = points.and_then(|points| points.first().copied());
    first.ok_or_else(|| "it is not in the scene".into())
}

/// What the frontend says is pointed at.
fn chosen(player: &mut Player) -> Option<EntityId> {
    player.robot.tree().resource::<View>()?.hovered
}

/// Why nobody could point at anything now, if so.
fn interrupted(player: &mut Player) -> Result<Option<Try>> {
    if player.play()?.stepper.tactical_pause() {
        return Ok(Some(Try::new("not run", "the game stopped by itself")));
    }
    let shown = player.shown();
    if shown != Shown::World {
        return Ok(Some(Try::new("not run", format!("{shown:?} begins there"))));
    }
    if player.robot.tree().is_modal() {
        return Ok(Some(Try::new("not run", "a message is shown there")));
    }
    let is_free = player.play()?.takes_world_input();
    Ok((!is_free).then(|| Try::new("not run", "a scene begins there")))
}

/// Point at a thing from where the leader stands.
fn aim(player: &mut Player, thing: Thing) -> Result<Try> {
    run(player, 2)?;
    if thing.is_mine {
        return aim_at_mine(player, thing.id);
    }
    if player.style == Style::Cursor {
        return hover(player, thing);
    }
    let id = thing.id;
    let mut last = None;
    // First its middle, and then a part of it that can be seen.
    let mut share: Option<Vec3> = None;
    for _ in 0..4 {
        face(player, |player| {
            let own = middle(player, id)?;
            Ok(own + share.unwrap_or_default())
        })?;
        if let Some(why) = interrupted(player)? {
            return Ok(why);
        }
        let found = chosen(player);
        if found == Some(id) {
            return named(player, thing);
        }
        let eye = Eye::open(player)?;
        let pixel = eye.size / 2.0;
        if eye.front(pixel, id) == Front::Wanted {
            if let Some(own) = stays_wrong(player, pixel, thing)? {
                return Ok(own);
            }
            last = Some("nobody can point at someone so quick".to_owned());
            continue;
        }
        last = Some(eye.hidden_by(id));
        // Another part of it, which is seen from here.
        let seen = eye.seen_at(id).into_iter().next();
        let Some(seen) = seen else { break };
        let far = eye.along(seen).into_iter().find(|one| one.id == id);
        let ray = Pick::at(&eye.camera, seen, eye.size, 0.0).ray;
        let at = far.map(|one| ray.at(one.far));
        let own = middle(player, id)?;
        share = at.map(|at| at - own);
    }
    Ok(Try::new("hidden", last.unwrap_or_default()))
}

/// Look for a moment longer where a thing is seen and is not selected: whoever moves may only have been there for a frame. Nothing
/// comes back if they are gone from there.
fn stays_wrong(player: &mut Player, pixel: Vec2, thing: Thing) -> Result<Option<Try>> {
    let mut why = String::new();
    for _ in 0..6 {
        run(player, 1)?;
        let found = chosen(player);
        if found == Some(thing.id) {
            return named(player, thing).map(Some);
        }
        let eye = Eye::open(player)?;
        if eye.front(pixel, thing.id) != Front::Wanted {
            return Ok(None);
        }
        why = eye.instead(pixel, thing.id, found);
    }
    // It may have changed since the place was found to be one from which it can be used.
    if !is_usable(player, thing)? {
        let why = "just then nothing can be done with it";
        return Ok(Some(Try::new("not run", why)));
    }
    let stepper = &player.play()?.stepper;
    let index = stepper.index_of(thing.id);
    if index.is_some_and(|index| stepper.entity_is_staged(index)) {
        let why = "it is a figure of a scene that goes on";
        return Ok(Some(Try::new("not run", why)));
    }
    Ok(Some(Try::new("failed", why)))
}

/// The panel has to say the same as what glows.
fn named(player: &mut Player, thing: Thing) -> Result<Try> {
    for _ in 0..4 {
        run(player, 1)?;
        let index = player.play()?.stepper.index_of(thing.id);
        let play = player.play()?;
        let name = index.and_then(|index| hud::name_at(&play.stepper, index));
        let fight = player.robot.tree().resource::<Fight>();
        let target = fight.and_then(|fight| fight.target.as_ref());
        let is_told = target.map(|target| target.index) == index;
        // What has no name is not told of, unless it is an enemy. Whoever walks may be there no longer.
        let should_be = name.is_some() || thing.is_enemy;
        if is_told || !should_be || chosen(player) != Some(thing.id) {
            return Ok(Try::new("passed", ""));
        }
    }
    // Nothing is told any more once the player has fallen.
    if let Some(why) = interrupted(player)? {
        return Ok(why);
    }
    let why = "it glows, and the panel does not name it";
    Ok(Try::new("failed", why))
}

fn hover(player: &mut Player, thing: Thing) -> Result<Try> {
    let id = thing.id;
    show(player, id)?;
    if let Some(why) = interrupted(player)? {
        return Ok(why);
    }
    let mut is_covered = false;
    for _ in 0..4 {
        let eye = Eye::open(player)?;
        // Where it is seen and the interface is not before it.
        let is_free = |at: &Vec2| eye.tree.widget_at(*at).is_none();
        let seen = eye.seen_at(id);
        let free = seen.iter().copied().find(is_free);
        let Some(at) = free else {
            is_covered |= !seen.is_empty();
            break;
        };
        // Pointers move in the units of the window, which are its pixels here.
        player.robot.game().move_mouse(at);
        run(player, 2)?;
        let found = chosen(player);
        if found == Some(id) {
            run(player, 1)?;
            return named(player, thing);
        }
        if let Some(why) = interrupted(player)? {
            return Ok(why);
        }
        // Whoever walks is there no longer.
        let eye = Eye::open(player)?;
        if eye.front(at, id) == Front::Wanted
            && let Some(own) = stays_wrong(player, at, thing)?
        {
            return Ok(own);
        }
    }
    let why = if is_covered {
        "hidden by the interface".to_owned()
    } else {
        Eye::open(player)?.hidden_by(id)
    };
    Ok(Try::new("hidden", why))
}

fn aim_at_mine(player: &mut Player, id: EntityId) -> Result<Try> {
    let center = player.play()?.stepper.world.trap_center(id);
    let middle = from_core(center.ok_or("the mine is gone")?);
    if player.style == Style::Cursor {
        for _ in 0..12 {
            let (off, gain) = astray(player, middle)?;
            let (seen, size) = (player.off(middle)?.abs(), player.window());
            if off.x.abs() < 1.2 && seen.x < size.x * 0.25 && seen.y < size.y * 0.25 {
                break;
            }
            player.drag_view(off * gain * Vec2::new(100.0, -100.0))?;
            run(player, 4)?;
        }
        run(player, 10)?;
        let at = player.off(middle)? + player.window() / 2.0;
        player.robot.game().move_mouse(at);
        run(player, 3)?;
    } else {
        face(player, |_| Ok(middle))?;
    }
    if let Some(why) = interrupted(player)? {
        return Ok(why);
    }
    let named = player.robot.tree().resource::<Named>();
    let named = named.map(|named| named.trap);
    if named == Some(id) {
        return Ok(Try::new("passed", ""));
    }
    let found = chosen(player);
    let is_cursor = player.style == Style::Cursor;
    let eye = Eye::open(player)?;
    let pixel = eye.camera.project(middle, eye.size);
    let is_in = |at: &Vec2| at.cmpgt(Vec2::ZERO).all() && at.cmplt(eye.size).all();
    let Some(pixel) = pixel.filter(is_in) else {
        return Ok(Try::new("hidden", "hidden by the edge of the picture"));
    };
    // The floor there has to be what the camera sees first.
    let (ray, far) = Ray::between(Vec3::from(eye.camera.transform.translation), middle);
    let wall = eye
        .tree
        .cast_ray(eye.cast.stage, &ray, far - 0.4, ROOM | DOOR);
    if wall.is_some() {
        return Ok(Try::new("hidden", "hidden by a wall"));
    }
    let before = eye
        .along(pixel)
        .into_iter()
        .find(|one| !one.is_field && one.far < far);
    if let Some(other) = before {
        let why = format!("hidden by {}", eye.kind_name(other.id));
        return Ok(Try::new("hidden", why));
    }
    if is_cursor && eye.tree.widget_at(pixel).is_some() {
        return Ok(Try::new("hidden", "hidden by the interface"));
    }
    let why = match (named, found) {
        (Some(_), _) => "it is seen there and another mine is named".to_owned(),
        // An enemy that is near is meant before a mine: a rule too.
        (None, Some(other)) if eye.is_enemy(other) && !is_cursor => {
            let why = "a rule: an enemy near the middle is meant before a mine";
            return Ok(Try::new("hidden", why));
        }
        (None, Some(other)) => format!(
            "it is seen there and a {} is selected",
            eye.kind_name(other)
        ),
        (None, None) => "it is seen there and has no name".to_owned(),
    };
    Ok(Try::new("failed", why))
}

/// A place to stand, and what is special about it.
#[derive(Debug, Clone)]
struct Stand {
    at: Position,
    what: &'static str,
}

/// Places around a thing on the same floor: first one with room all around, then such as are near walls, doors and other things.
fn stands(player: &mut Player, thing: Thing) -> Result<Vec<Stand>> {
    let eye = Eye::open(player)?;
    let stepper = &eye.play.stepper;
    let world = &stepper.world;
    let middle = if thing.is_mine {
        world.trap_center(thing.id)
    } else {
        let index = stepper.index_of(thing.id);
        let view = index.and_then(|index| stepper.entity_view(index));
        view.map(|view| view.position)
    };
    let Some(middle) = middle else {
        return Ok(Vec::new());
    };
    let others: Vec<(Position, EntityKind)> = (0..stepper.entity_count())
        .filter(|index| stepper.entity_id(*index) != Some(thing.id) && stepper.entity_alive(*index))
        .filter(|index| Some(*index) != stepper.leader_index())
        .filter_map(|index| {
            let kind = stepper.entity_kind(index)?;
            let is_there = matches!(
                kind,
                EntityKind::Door | EntityKind::Placeable | EntityKind::Creature
            );
            let view = stepper.entity_view(index).filter(|_| is_there)?;
            Some((view.position, kind))
        })
        .collect();
    let mut found: Vec<Stand> = Vec::new();
    for far in thing.distances() {
        for way in 0..12 {
            let turn = f64::from(way) * std::f64::consts::TAU / 12.0;
            let Some(at) = floor(world, middle, turn, far * 1000.0) else {
                continue;
            };
            let near = |kind: Option<EntityKind>, metres: f64| {
                let mut near = others.iter().filter(|(place, own)| {
                    let is_kind = kind.map_or(*own != EntityKind::Door, |kind| kind == *own);
                    is_kind && setup::ground(*place, at) < metres * 1000.0
                });
                near.next().is_some()
            };
            // Nobody stands in something else.
            if near(None, 0.7) || near(Some(EntityKind::Door), 0.6) {
                continue;
            }
            let head = from_core(at) + Vec3::Y * 1.2;
            let back = (from_core(at) - from_core(middle))
                .with_y(0.0)
                .normalize_or_zero();
            let ray = Ray::new(head, back);
            let wall = eye.tree.cast_ray(eye.cast.stage, &ray, 2.0, ROOM);
            let what = if near(Some(EntityKind::Door), 2.5) {
                "beside a door"
            } else if near(None, 1.6) {
                "beside something"
            } else if wall.is_some() {
                "back to a wall"
            } else {
                "with room"
            };
            found.push(Stand { at, what });
        }
    }
    // One of each kind, then more, never two at the same place.
    let mut chosen: Vec<Stand> = Vec::new();
    for round in 0..PLACES {
        for what in [
            "with room",
            "beside a door",
            "back to a wall",
            "beside something",
        ] {
            let count = chosen.iter().filter(|one| one.what == what).count();
            if count > round || chosen.len() >= PLACES {
                continue;
            }
            let is_new = |one: &&Stand| {
                let mut near = chosen.iter();
                near.all(|other| setup::ground(one.at, other.at) > 1200.0)
            };
            let next = found.iter().filter(|one| one.what == what).find(is_new);
            chosen.extend(next.cloned());
        }
    }
    Ok(chosen)
}

/// The floor so many millimetres from a place, if one can stand there and it is no other storey.
fn floor(world: &World, middle: Position, turn: f64, far: f64) -> Option<Position> {
    let mesh = world.walkmesh()?;
    let whole = |value: i64| i32::try_from(value).ok();
    let x = middle.x_mm + (turn.cos() * far) as i64;
    let y = middle.y_mm + (turn.sin() * far) as i64;
    let place = [whole(x)?, whole(y)?, whole(middle.z_mm)?];
    mesh.locate_walkable(place)?;
    let own = Position::new(x, y, middle.z_mm);
    // A path that ends where it begins says how high the floor is there.
    let path = world.plan_path(own, own)?.ok()?;
    let [_, _, z] = path.corners.last().map(|end| end.map(i64::from))?;
    ((z - middle.z_mm).abs() < 1200).then(|| Position::new(x, y, z))
}

/// The world to which every try goes back.
struct Start {
    module: String,
    world: World,
}

impl Start {
    /// Begin the area, or begin it again. The same seed makes the same world.
    fn enter(player: &mut Player, module: &str) -> Result<Self> {
        setup::enter(player, module)?;
        let mut world = None;
        for _ in 0..4 {
            // A scene may have led elsewhere.
            let here = player.play()?.module().map(|own| own.module.clone());
            let is_here = |here: &str| here.eq_ignore_ascii_case(module);
            if !here.as_deref().is_some_and(is_here) {
                return Err(NotRun::because(format!("it leads to {here:?} at once")));
            }
            run(player, 30)?;
            let own = player.play()?.stepper.bench_mark();
            // Someone may be about to speak, and would do so again in every try. Then that comes first.
            run(player, 90)?;
            if interrupted(player)?.is_none() {
                world = Some(own);
                break;
            }
            player.take_control()?;
        }
        let world = world.ok_or_else(|| NotRun::because("one scene follows another"))?;
        player.play_mut()?.stepper.bench_restore(world.clone());
        run(player, 2)?;
        Ok(Self {
            module: module.to_owned(),
            world,
        })
    }

    /// Put the world back as it was, or as `other` has it, with the leader somewhere else in it. The first frame shows it.
    fn put(&self, player: &mut Player, other: Option<&World>, at: Position) -> Result {
        for is_again in [false, true] {
            let mut world = other.unwrap_or(&self.world).clone();
            let leader = player.play()?.stepper.leader_id();
            let leader = leader.or(world.control().leader()).ok_or("nobody leads")?;
            if !world.test_set_position(leader, at) {
                return Err("the leader cannot be put anywhere".into());
            }
            player.play_mut()?.stepper.bench_restore(world);
            run(player, 2)?;
            if interrupted(player)?.is_none() || is_again {
                break;
            }
            // Whoever died or opened something stays so for the frontend, and only another game ends that.
            Self::enter(player, &self.module)?;
        }
        Ok(())
    }
}

/// Whether there is anything to do with it now. What offers nothing takes no click, such as a doorway that stands open.
fn is_offered(one: &Affordance) -> bool {
    one.action.is_some() || one.extra.iter().any(|way| way.unavailable.is_none())
}

/// Whether the core would let the leader use a thing from here.
fn is_usable(player: &mut Player, thing: Thing) -> Result<bool> {
    let stepper = &player.play()?.stepper;
    if thing.is_mine {
        let seen = stepper.detected_traps();
        return Ok(seen.iter().any(|one| one.entity == thing.id));
    }
    Ok(stepper.with_affordances(|list| {
        let own = list.iter().find(|one| one.target == thing.id);
        own.is_some_and(|own| is_offered(own) && own.line_of_sight != Some(false))
    }))
}

/// Everything in the area that one can do something with, in the order of the core.
fn things(play: &Play) -> Vec<Thing> {
    let all = play.stepper.affordances().into_iter();
    let usable = all.filter(is_offered);
    let mut things: Vec<Thing> = usable
        .map(|one| Thing {
            id: one.target,
            kind: one.kind,
            is_enemy: one.hostile == Some(true),
            is_mine: false,
        })
        .collect();
    things.extend(setup::mines(play).into_iter().map(|id| Thing {
        id,
        kind: EntityKind::Trigger,
        is_enemy: false,
        is_mine: true,
    }));
    things.sort_by_key(|one| (one.is_mine, one.id));
    things
}

/// The world in which a mine has been found by whoever stands near it.
fn with_found_mine(player: &mut Player, start: &Start, thing: Thing) -> Result<Option<World>> {
    for stand in stands(player, thing)? {
        start.put(player, None, stand.at)?;
        for _ in 0..24 {
            run(player, 15)?;
            if is_usable(player, thing)? {
                return Ok(Some(player.play()?.stepper.bench_mark()));
            }
            if interrupted(player)?.is_some() {
                break;
            }
        }
    }
    Ok(None)
}

/// Try all things of an area. Each is told to the parent as soon as it is done.
pub fn visit(player: &mut Player, module: &str, from: usize) -> Result {
    let say = |value: Value| println!("{MARK}{value}");
    // A fight that begins would stop the game, and with it the looking around.
    let tree = player.robot.tree();
    tree.set_setting("combat.pause_sighted", false);
    player.begin(module);
    player.robot.game().delta = FRAME;
    let start = Start::enter(player, module)?;
    let things = things(player.play()?);
    say(json!({ "count": things.len() }));
    let mut pictures = BTreeMap::new();
    for (number, thing) in things.iter().enumerate().skip(from) {
        let index = player.play()?.stepper.index_of(thing.id);
        let tag = index.and_then(|index| {
            let stepper = &player.play().ok()?.stepper;
            stepper.entity_descriptor(index)?.tag.clone()
        });
        let tag = tag.unwrap_or_default();
        say(json!({ "begin": number, "what": thing.what(), "tag": tag }));
        let tries = one(player, &start, *thing, number, &mut pictures)?;
        say(json!({ "thing": number, "what": thing.what(), "tag": tag, "tries": tries }));
    }
    say(json!({ "done": true }));
    Ok(())
}

fn one(
    player: &mut Player,
    start: &Start,
    thing: Thing,
    number: usize,
    pictures: &mut BTreeMap<String, usize>,
) -> Result<Vec<Value>> {
    let nothing = |why: &str| Ok(vec![json!({ "result": "not run", "cause": why })]);
    let mut other = None;
    if thing.is_mine {
        other = with_found_mine(player, start, thing)?;
        if other.is_none() {
            return nothing("nobody finds the mine");
        }
    }
    let other = other.as_ref();
    // The places are chosen in the world as it was.
    start.put(player, other, leader_at(other.unwrap_or(&start.world))?)?;
    let mut places = Vec::new();
    for stand in stands(player, thing)? {
        start.put(player, other, stand.at)?;
        if is_usable(player, thing)? {
            places.push(stand);
        }
    }
    if places.is_empty() {
        return nothing("there is no place to use it from");
    }
    let mut tries = Vec::new();
    for stand in &places {
        // The camera stays where it is from one to the next, which saves most of the turning.
        for style in Style::ALL {
            start.put(player, other, stand.at)?;
            // Where someone begins to speak each time, the area is loaded for each try, and that takes minutes.
            println!("{MARK}{}", json!({ "goes_on": number }));
            let mut own = interrupted(player)?;
            if own.is_none() {
                let taken = player.use_style(style);
                own = interrupted(player)?;
                if let (None, Err(why)) = (&own, taken) {
                    own = Some(Try::new("failed", why.to_string()));
                }
            }
            let own = match own {
                Some(own) => own,
                None => {
                    aim(player, thing).unwrap_or_else(|why| Try::new("not run", why.to_string()))
                }
            };
            let mut picture = String::new();
            let most = match own.result {
                "failed" => PICTURES,
                "hidden" => 1,
                _ => 0,
            };
            let kept = pictures.entry(own.cause.clone()).or_default();
            if *kept < most {
                *kept += 1;
                // Those that were not drawn are missing in the picture.
                player.robot.frame()?.frame()?;
                picture = player.look(&format!("{number}-{}-{}", thing.what(), own.result))?;
            }
            let at = stand.at;
            tries.push(json!({
                "style": style.name(), "place": stand.what, "at": [at.x_mm, at.y_mm, at.z_mm],
                "result": own.result, "cause": own.cause, "picture": picture,
            }));
        }
    }
    Ok(tries)
}

fn leader_at(world: &World) -> Result<Position> {
    let leader = world.control().leader().ok_or("nobody leads")?;
    let snapshot = world.snapshot();
    let own = snapshot.entities.iter().find(|one| one.id == leader);
    Ok(own.ok_or("nobody leads")?.position)
}

/// All areas of a game, each in a process of its own.
pub fn lead(
    arguments: &Arguments,
    file: &Path,
    config: &ResolvedConfig,
    out: &Path,
) -> Result<ExitCode> {
    let modules = if arguments.module.is_empty() {
        let profile = config.active_profile();
        let (manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())?;
        let names = manager.module_names()?.into_iter();
        names.map(|name| name.to_string().to_lowercase()).collect()
    } else {
        arguments.module.clone()
    };
    let out = out.join("sweep");
    std::fs::create_dir_all(&out)?;
    if arguments.fresh {
        // All at once, so that nothing old is taken for new if this run is ended.
        for module in &modules {
            _ = std::fs::remove_file(lines_of(&out, module));
        }
    }
    let (clock, next) = (Instant::now(), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for job in 0..arguments.jobs.max(1) {
            let (modules, next, out) = (&modules, &next, &out);
            scope.spawn(move || {
                while let Some(module) = modules.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = area(arguments, module, file, out, job);
                    match result.and_then(|()| Area::read(out, module)) {
                        Ok(area) => println!("{}", area.line()),
                        Err(error) => println!("  {module:<12} cannot be run: {error}"),
                    }
                }
            });
        }
    });
    sum_up(arguments, &modules, &out, clock.elapsed())
}

fn lines_of(out: &Path, module: &str) -> PathBuf {
    out.join(format!("{module}.jsonl"))
}

/// Run one area to its end, with a new process where one ended before it.
fn area(arguments: &Arguments, module: &str, file: &Path, out: &Path, job: usize) -> Result {
    let own = lines_of(out, module);
    let mut ended = 0;
    loop {
        let area = Area::read(out, module).unwrap_or_default();
        if area.is_done {
            return Ok(());
        }
        // The thing at which it ended is not tried again, and a second end at the start is the last.
        let from = area.next();
        if ended > 0 && area.count.is_none() || ended > 20 {
            return Ok(());
        }
        let mut lines = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&own)?;
        let log = out.join(format!("{module}.log"));
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)?;
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "--child",
                "--part",
                "sweep",
                "--profile",
                &arguments.profile,
            ])
            .args(["--module", module, "--from", &from.to_string()])
            .args(["--seed", &arguments.seed.to_string()])
            .args(["--job", &job.to_string(), "--style", "mouse-look"])
            .arg("--config")
            .arg(file)
            .arg("--out")
            .arg(out)
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()?;
        let pipe = child.stdout.take().ok_or("the process says nothing")?;
        let (send, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Some(line) = line.strip_prefix(MARK) {
                    _ = send.send(line.to_owned());
                }
            }
        });
        let mut wait = START + SILENCE;
        let why = loop {
            match said.recv_timeout(wait) {
                Ok(line) => writeln!(lines, "{line}")?,
                Err(RecvTimeoutError::Timeout) => {
                    child.kill()?;
                    break "nothing happened for too long";
                }
                Err(RecvTimeoutError::Disconnected) => break "the program ended",
            }
            wait = SILENCE;
        };
        child.wait()?;
        if !Area::read(out, module)?.is_done {
            writeln!(lines, "{}", json!({ "ended": why }))?;
        }
        ended += 1;
    }
}

/// What was written down about an area.
#[derive(Debug, Default)]
struct Area {
    module: String,
    count: Option<usize>,
    is_done: bool,
    /// Why there is nothing about it.
    why: String,
    tries: Vec<Value>,
    /// The thing that was begun last, and all at which the program ended.
    begun: Option<usize>,
    is_open: bool,
    crashes: Vec<String>,
}

impl Area {
    fn read(out: &Path, module: &str) -> Result<Self> {
        let mut area = Self {
            module: module.to_owned(),
            ..Self::default()
        };
        let mut open = Value::Null;
        for line in std::fs::read_to_string(lines_of(out, module))?.lines() {
            // The last line may have been cut off.
            let Ok(line) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if let Some(count) = line["count"].as_u64() {
                area.count = Some(usize::try_from(count)?);
            }
            if let Some(number) = line["begin"].as_u64() {
                area.begun = Some(usize::try_from(number)?);
                open = line.clone();
            }
            if line["thing"].is_u64() {
                open = Value::Null;
                for one in line["tries"].as_array().into_iter().flatten() {
                    let mut one = one.clone();
                    for name in ["what", "tag", "thing"] {
                        one[name] = line[name].clone();
                    }
                    area.tries.push(one);
                }
            }
            if let Some(why) = line["ended"].as_str() {
                let place = if open.is_null() {
                    "outside of a try".to_owned()
                } else {
                    let text = |name: &str| open[name].as_str().unwrap_or_default();
                    let (what, tag) = (text("what"), text("tag"));
                    format!("at thing {} ({what} {tag})", open["begin"])
                };
                area.crashes.push(format!("{why} {place}"));
            }
            if let Some(why) = line["not_run"].as_str() {
                why.clone_into(&mut area.why);
            }
            if line["ended"].is_string() {
                open = Value::Null;
            }
            area.is_done |= line["done"] == true;
        }
        area.is_open = !open.is_null();
        Ok(area)
    }

    fn next(&self) -> usize {
        // One that was begun and neither done nor blamed for an end was only stopped from outside.
        self.begun
            .map_or(0, |begun| begun + usize::from(!self.is_open))
    }

    fn with(&self, result: &str) -> usize {
        self.tries
            .iter()
            .filter(|one| one["result"] == result)
            .count()
    }

    fn line(&self) -> String {
        let counts = ["passed", "failed", "hidden", "not run"].map(|result| self.with(result));
        let [passed, failed, hidden, not_run] = counts;
        let why = if self.why.is_empty() {
            self.crashes.join("; ")
        } else {
            format!("NOT RUN: {}", self.why)
        };
        format!(
            "  {:<12} {:>4} things {passed:>5} passed {failed:>4} failed {hidden:>4} hidden {not_run:>4} not run  {why}",
            self.module,
            self.count.unwrap_or_default()
        )
    }
}

/// Group what went wrong by its cause, over all areas.
fn sum_up(
    arguments: &Arguments,
    modules: &[String],
    out: &Path,
    took: Duration,
) -> Result<ExitCode> {
    let mut groups: BTreeMap<(String, String, String), Vec<String>> = BTreeMap::new();
    let mut styles: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut areas = BTreeMap::new();
    let (mut crashes, mut not_run) = (Vec::new(), Vec::new());
    for module in modules {
        let area = Area::read(out, module).unwrap_or_default();
        let text = |one: &Value, name: &str| one[name].as_str().unwrap_or_default().to_owned();
        for one in &area.tries {
            let (result, style) = (text(one, "result"), text(one, "style"));
            *styles
                .entry(style.clone())
                .or_default()
                .entry(result.clone())
                .or_default() += 1;
            if result != "passed" {
                let key = (result, text(one, "what"), text(one, "cause"));
                let line = format!(
                    "{module} {} {} {style} {} at {} {}",
                    one["thing"],
                    text(one, "tag"),
                    text(one, "place"),
                    one["at"],
                    text(one, "picture")
                );
                groups.entry(key).or_default().push(line);
            }
        }
        crashes.extend(area.crashes.iter().map(|one| format!("{module}: {one}")));
        if !area.is_done || !area.why.is_empty() {
            not_run.push(format!("{module}: {}", area.why));
        }
        let counts = ["passed", "failed", "hidden", "not run"].map(|one| (one, area.with(one)));
        areas.insert(
            module.clone(),
            json!({
                "things": area.count, "results": BTreeMap::from(counts), "why": area.why,
            }),
        );
    }
    let failed: usize = styles.values().filter_map(|one| one.get("failed")).sum();
    println!(
        "\n{}, seed {}: {} areas",
        arguments.profile,
        arguments.seed,
        modules.len()
    );
    for (style, counts) in &styles {
        let style = if style.is_empty() { "nobody" } else { style };
        println!("  {style:<11} {counts:?}");
    }
    let mut listed: Vec<_> = groups.iter().collect();
    listed.sort_by_key(|(key, lines)| (key.0.clone(), std::cmp::Reverse(lines.len())));
    for ((result, what, cause), lines) in &listed {
        let places: BTreeSet<_> = lines
            .iter()
            .filter_map(|line| line.split(' ').next())
            .collect();
        println!(
            "  {result:<8} {:>5}  {what:<7} {cause} ({} areas)",
            lines.len(),
            places.len()
        );
        if result == "failed" {
            for line in lines.iter().take(3) {
                println!("               {line}");
            }
        }
    }
    println!("  {} areas not run: {}", not_run.len(), not_run.join("; "));
    println!(
        "  {} ends of the program: {}",
        crashes.len(),
        crashes.join("; ")
    );
    let listed: Vec<Value> = listed
        .into_iter()
        .map(|((result, what, cause), lines)| {
            json!({ "result": result, "what": what, "cause": cause, "count": lines.len(), "where": lines })
        })
        .collect();
    let report = json!({
        "profile": arguments.profile, "seed": arguments.seed, "styles": styles, "areas": areas,
        "groups": listed, "not_run": not_run, "crashes": crashes, "seconds": took.as_secs(),
    });
    let file = out.join("report.json");
    std::fs::write(&file, serde_json::to_vec_pretty(&report)?)?;
    println!("in {} s: {}", took.as_secs(), file.display());
    Ok(match (failed + crashes.len(), not_run.len()) {
        (0, 0) => ExitCode::SUCCESS,
        (0, _) => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_goes_on_after_the_thing_at_which_it_ended() -> Result {
        let folder = tempfile::tempdir()?;
        let lines = [
            r#"{"count":3}"#,
            r#"{"begin":0,"what":"door","tag":"a"}"#,
            r#"{"thing":0,"what":"door","tag":"a","tries":[{"result":"passed"},{"result":"failed","cause":"x"}]}"#,
            r#"{"begin":1,"what":"mine","tag":"b"}"#,
            r#"{"ended":"the program ended"}"#,
            r#"{"thing":2,"tri"#,
        ];
        std::fs::write(lines_of(folder.path(), "hall"), lines.join("\n"))?;
        let area = Area::read(folder.path(), "hall")?;
        assert_eq!((area.next(), area.is_done, area.count), (2, false, Some(3)));
        assert_eq!((area.with("passed"), area.with("failed")), (1, 1));
        assert_eq!(area.crashes, ["the program ended at thing 1 (mine b)"]);
        Ok(())
    }

    #[test]
    fn every_window_scales_the_interface() {
        assert!(SIZES.iter().all(|size| size.y != 810.0));
        assert_eq!(size("danm13"), size("danm13"));
    }
}
