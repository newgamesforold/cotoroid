// SPDX-License-Identifier: GPL-3.0-or-later
//! What is drawn on the world itself: rings below those whom the leader's orders are about and discs with the orders over
//! them (`combat_markers.gd`), the reach of what is being aimed and whom a throw would hit (`combat_area.gd`), the health of enemies (`hp_bars.gd`)
//! and the name of what the mouse is on (`hover_name.gd`).

use std::cell::RefCell;
use std::collections::BTreeMap;

use cotoroid_frontend::stepper::StrikeWatch;
use cotoroid_protocol::EntityKind;
use glam::Vec4;
use siloxide::asset::{MeshData, Transform};
use siloxide::gpu::Cull;
use siloxide::pictures::NamedPicture;
use siloxide::prelude::*;
use siloxide::render::{
    AlphaMode, DepthWrite, DrawState, MaterialId, MeshId, PackedMesh, ShadowCasting,
    StandardMaterial,
};

use super::commands::Use;
use super::fight::{Fight, throw_place};
use super::plan::Ring;
use super::{icon_of, name_at};
use crate::area::View;
use crate::area::cast::Cast;
use crate::area::orbit::{DOOR, ROOM, SWINGING};
use crate::menu::aim;
use crate::play::{Play, metres};
use crate::ui::theme::{self, COLORS, SIZE};
use crate::ui::{icons, kit};

/// How far above someone's head everything is, in metres.
const LIFT: f32 = 0.15;
const RING_LIFT: f32 = 0.04;
const AREA_LIFT: f32 = 0.05;
/// The smallest and the largest ring, in metres.
const RINGS: [f32; 2] = [0.45, 1.6];
/// A picture that belongs to a place on the floor is this high over it.
const FLOOR_ICON: f32 = 1.2;
const DISC: f32 = 2.4 * SIZE;
const BAR: Vec2 = Vec2::new(2.4 * SIZE, 0.3 * SIZE);
/// The name of what the mouse is on keeps this far from the edges.
const EDGE: f32 = 4.0;

/// A flat thing on the floor of the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shape {
    Ring,
    /// For the reach of something thrown.
    Thin,
    Disc,
}

/// How it is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Paint {
    Now,
    Order,
    Back,
    /// Seen through everything.
    Aim,
    AimFill,
    /// Below whom a throw would hit, seen through everything.
    Struck,
    StruckFill,
}

impl Paint {
    fn material(self) -> StandardMaterial {
        let (color, alpha) = match self {
            Self::Now => (COLORS.highlight, 1.0),
            Self::Order => (COLORS.label, 1.0),
            Self::Back => (COLORS.label, 0.5),
            Self::Aim => (COLORS.highlight, 0.95),
            Self::AimFill => (COLORS.highlight, 0.14),
            Self::Struck => (COLORS.worse, 1.0),
            Self::StruckFill => (COLORS.worse, 0.12),
        };
        let linear = |part: u8| (f32::from(part) / 255.0).powf(2.2);
        let state = DrawState {
            alpha: AlphaMode::Blend,
            depth_write: DepthWrite::Never,
            depth_test: matches!(self, Self::Now | Self::Order | Self::Back),
            cull: Cull::None,
            unshaded: true,
            fog: false,
            ..DrawState::default()
        };
        StandardMaterial {
            albedo: Vec4::new(linear(color.r), linear(color.g), linear(color.b), alpha),
            state,
            ..StandardMaterial::default()
        }
    }
}

/// A flat thing: how it looks, where it is and how large.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Flat {
    shape: Shape,
    paint: Paint,
    at: Vec3,
    radius: f32,
}

/// The pictures of someone's orders over their head.
#[derive(Debug, Clone)]
struct Badges {
    top: Vec3,
    discs: Vec<(usize, Option<NamedPicture>)>,
}

/// What is drawn over the world this frame, on the node of [`marks`].
#[derive(Debug, Default)]
struct Drawn {
    badges: Vec<Badges>,
    bars: Vec<(Vec3, f32)>,
    name: Option<(Vec3, String)>,
}

/// The name that floats in the world this frame, and where.
#[must_use]
pub fn floating_name(tree: &Tree) -> Option<(Vec3, String)> {
    tree.iter::<Drawn>()
        .find_map(|(_, drawn)| drawn.name.clone())
}

pub fn marks() -> Element<Plain> {
    plain()
        .fill()
        .untouchable()
        .name("marks")
        .draw(draw)
        .then(|tree, node| _ = tree.insert(node, Drawn::default()))
        .behavior(Marks::default())
}

/// Puts everything where it belongs, each frame.
#[derive(Debug, Default)]
struct Marks {
    /// The place below which the nodes are. They go with it.
    stage: Option<NodeId>,
    nodes: Vec<(NodeId, Shape, Paint)>,
    shapes: BTreeMap<Shape, MeshId>,
    paints: BTreeMap<Paint, MaterialId>,
    has_failed: bool,
    /// How far each power reaches, in metres, and whether around the leader. The core tries it out, which takes a while.
    reaches: RefCell<BTreeMap<i32, Option<(f32, bool)>>>,
    strikes: RefCell<StrikeWatch>,
}

/// The place over someone's head, and how much room they take on the floor.
fn body_of(tree: &Tree, cast: &Cast, play: &Play, index: usize) -> (Vec3, f32) {
    let feet = play.position(index);
    let body = cast.members.get(index).and_then(|one| one.body.as_ref());
    match body.and_then(|body| tree.model_bounds(body.node)) {
        Some(bounds) => {
            let size = bounds.max - bounds.min;
            let middle = (bounds.max + bounds.min) / 2.0;
            let top = Vec3::new(middle.x, bounds.max.y + LIFT, middle.z);
            (top, size.x.max(size.z) * 0.6)
        }
        None => (feet + Vec3::Y * (1.8 + LIFT), 0.0),
    }
}

/// Whether one can see that place from the camera.
fn is_seen(tree: &Tree, camera: NodeId, at: Vec3) -> bool {
    tree.point_seen(camera, at, 0.05, ROOM | DOOR | SWINGING) > 0.3
}

impl Behavior for Marks {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let stage = tree.resource::<Cast>().map(|cast| cast.stage);
        if stage != self.stage {
            // The old ones went with everything else.
            self.nodes.clear();
            self.reaches.borrow_mut().clear();
            self.stage = stage;
        }
        let found = self.look(tree);
        let (flats, drawn) = found.unwrap_or_default();
        self.show(tree, &flats);
        if let Some(old) = tree.get_mut::<Drawn>(node) {
            *old = drawn;
        }
        tree.redraw(node);
    }
}

impl Marks {
    fn reach(&self, play: &Play, power: i32) -> Option<(f32, bool)> {
        let mut known = self.reaches.borrow_mut();
        *known.entry(power).or_insert_with(|| {
            let (radius, on_caster) = play.stepper.power_area(power)?;
            Some((radius as f32, on_caster))
        })
    }

    /// The reach of what is being aimed or looked at on the bar: around the target, the floor below the mouse, or the
    /// leader. And whom a throw would hit there.
    fn aimed(
        &self,
        tree: &Tree,
        cast: &Cast,
        play: &Play,
        fight: &Fight,
        view: &View,
    ) -> Vec<Flat> {
        let armed = fight.armed.as_ref().map(|armed| armed.what);
        let what = armed.or(fight.looked_at);
        let is_throw = armed.is_some_and(Use::takes_floor);
        let place = || {
            let (radius, on_caster) = self.reach(play, what?.power()?)?;
            if radius <= 0.0 {
                return None;
            }
            let at = if on_caster {
                play.position(play.focus()?)
            } else {
                let hovered = view.hovered.and_then(|id| play.stepper.index_of(id));
                match hovered.filter(|_| armed.is_some()) {
                    _ if is_throw => throw_place(tree, play, fight, aim::pointer(tree))?,
                    Some(index) => play.position(index),
                    None => play.position(fight.target.as_ref()?.index),
                }
            };
            Some((at, radius))
        };
        let mut strikes = self.strikes.borrow_mut();
        let found = place();
        let power = what.and_then(Use::power).filter(|_| is_throw);
        let struck = match found.zip(power) {
            Some(((at, radius), power)) => {
                let at = at.to_array().map(f64::from);
                strikes.look(&play.stepper, power, at, f64::from(radius))
            }
            None => {
                strikes.stop();
                &[]
            }
        };
        let Some((at, radius)) = found else {
            return Vec::new();
        };
        let at = at + Vec3::Y * AREA_LIFT;
        let flat = |shape, paint| Flat {
            shape,
            paint,
            at,
            radius,
        };
        let mut flats = vec![
            flat(Shape::Disc, Paint::AimFill),
            flat(Shape::Thin, Paint::Aim),
        ];
        for index in struck {
            let (_, room) = body_of(tree, cast, play, *index);
            let below = |shape, paint| Flat {
                shape,
                paint,
                at: play.position(*index) + Vec3::Y * AREA_LIFT,
                radius: room.clamp(RINGS[0], RINGS[1]),
            };
            flats.push(below(Shape::Disc, Paint::StruckFill));
            flats.push(below(Shape::Ring, Paint::Struck));
        }
        flats
    }

    fn look(&self, tree: &mut Tree) -> Option<(Vec<Flat>, Drawn)> {
        let mut wanted = Vec::new();
        let (flats, mut drawn) = {
            let (cast, play) = (tree.resource::<Cast>()?, tree.resource::<Play>()?);
            let (fight, view) = (tree.resource::<Fight>()?, tree.resource::<View>()?);
            if !fight.is_played {
                return None;
            }
            let mut flats = Vec::new();
            let leader = fight.leader.as_ref().and_then(|row| row.entity);
            let is_there = |index: usize| !play.stepper.entity_hidden(index);
            for target in fight.sequence.targets(leader) {
                if !is_there(target.index) {
                    continue;
                }
                let (top, room) = body_of(tree, cast, play, target.index);
                flats.push(Flat {
                    shape: Shape::Ring,
                    paint: match target.ring {
                        Ring::Now => Paint::Now,
                        Ring::Order => Paint::Order,
                        Ring::Back => Paint::Back,
                    },
                    at: play.position(target.index) + Vec3::Y * RING_LIFT,
                    radius: room.clamp(RINGS[0], RINGS[1]),
                });
                let discs = target.steps.iter();
                let discs = discs.map(|step| (step.number, icon_of(&play.stepper, &step.action)));
                wanted.push((top, discs.collect::<Vec<_>>()));
            }
            for (step, place) in fight.sequence.places() {
                let power = step.action.power;
                let reach = power.and_then(|power| self.reach(play, power));
                let reach = reach.map_or(0.0, |(radius, _)| radius);
                flats.push(Flat {
                    shape: Shape::Thin,
                    paint: if step.number == 1 {
                        Paint::Now
                    } else {
                        Paint::Order
                    },
                    at: metres(place) + Vec3::Y * RING_LIFT,
                    radius: if reach > 0.0 { reach } else { RINGS[0] },
                });
                let icon = icon_of(&play.stepper, &step.action);
                let top = metres(place) + Vec3::Y * FLOOR_ICON;
                wanted.push((top, vec![(step.number, icon)]));
            }
            flats.extend(self.aimed(tree, cast, play, fight, view));

            let mut drawn = Drawn::default();
            for (index, share) in &fight.bars {
                if !is_there(*index) {
                    continue;
                }
                let (top, _) = body_of(tree, cast, play, *index);
                let middle = (top + play.position(*index)) / 2.0;
                if is_seen(tree, cast.camera, top) || is_seen(tree, cast.camera, middle) {
                    drawn.bars.push((top, *share));
                }
            }
            let hovered = view.hovered.and_then(|id| play.stepper.index_of(id));
            // What shows nothing of its own says where its name belongs.
            drawn.name = hovered.and_then(|index| {
                let height = match play.stepper.entity_kind(index)? {
                    EntityKind::Creature | EntityKind::Player => 2.2,
                    _ => 1.5,
                };
                let name = name_at(&play.stepper, index)?;
                let above = play.position(index) + Vec3::Y * height;
                Some((view.anchor.unwrap_or(above), name))
            });
            (flats, drawn)
        };
        drawn.badges = wanted
            .into_iter()
            .filter(|(_, discs)| !discs.is_empty())
            .map(|(top, discs)| Badges {
                top,
                discs: discs
                    .into_iter()
                    .map(|(number, icon)| {
                        (number, icon.and_then(|icon| icons::texture(tree, &icon)))
                    })
                    .collect(),
            })
            .collect();
        Some((flats, drawn))
    }

    fn show(&mut self, tree: &mut Tree, flats: &[Flat]) {
        let Some(stage) = self.stage else { return };
        for (place, flat) in flats.iter().enumerate() {
            let same = self.nodes.get(place).filter(|(node, shape, paint)| {
                tree.contains(*node) && (*shape, *paint) == (flat.shape, flat.paint)
            });
            let node = match same {
                Some((node, ..)) => *node,
                None => {
                    if let Some((old, ..)) = self.nodes.get(place) {
                        tree.free(*old);
                    }
                    let Some(node) = self.make(tree, stage, flat) else {
                        return;
                    };
                    let entry = (node, flat.shape, flat.paint);
                    match self.nodes.get_mut(place) {
                        Some(old) => *old = entry,
                        None => self.nodes.push(entry),
                    }
                    node
                }
            };
            let flatness = if flat.shape == Shape::Disc { 1.0 } else { 0.2 };
            let transform = Transform {
                scale: Vec3::new(flat.radius, flatness, flat.radius),
                ..Transform::at(flat.at)
            };
            if let Some(spatial) = tree.get_mut::<Spatial>(node) {
                spatial.local = transform;
            }
        }
        for (node, ..) in self.nodes.drain(flats.len().min(self.nodes.len())..) {
            tree.free(node);
        }
    }

    fn make(&mut self, tree: &mut Tree, stage: NodeId, flat: &Flat) -> Option<NodeId> {
        if self.has_failed {
            return None;
        }
        match self.instance(tree, flat) {
            Ok(mesh) => {
                let name = match flat.paint {
                    Paint::Struck => "struck",
                    _ => "mark",
                };
                let node = tree.spawn_3d(stage, name, Transform::at(flat.at));
                tree.insert(node, mesh);
                Some(node)
            }
            Err(error) => {
                log::error!("the marks of the fight cannot be shown: {error}");
                self.has_failed = true;
                None
            }
        }
    }

    fn instance(&mut self, tree: &mut Tree, flat: &Flat) -> Result<Mesh3d, BoxError> {
        let mesh = match self.shapes.get(&flat.shape) {
            Some(mesh) => *mesh,
            None => {
                let shape = match flat.shape {
                    Shape::Ring => MeshData::torus(0.86, 1.0, 48, 6),
                    Shape::Thin => MeshData::torus(0.975, 1.0, 96, 4),
                    Shape::Disc => MeshData::cylinder(1.0, 1.0, 0.002, 64, 1),
                };
                let mesh = tree.renderer()?.create_mesh(PackedMesh::new(&shape)?)?;
                *self.shapes.entry(flat.shape).or_insert(mesh)
            }
        };
        let material = match self.paints.get(&flat.paint) {
            Some(material) => *material,
            None => {
                let material = tree.renderer()?.create_material(flat.paint.material());
                *self.paints.entry(flat.paint).or_insert(material)
            }
        };
        let mut mesh = Mesh3d::new(mesh, material);
        mesh.instance.shadow = ShadowCasting::Off;
        Ok(mesh)
    }
}

fn draw(tree: &Tree, node: NodeId, painter: &mut Painter<'_>) {
    let (Some(drawn), Some(view)) = (tree.get::<Drawn>(node), tree.resource::<View>()) else {
        return;
    };
    let size = painter.size();
    for (top, share) in &drawn.bars {
        let Some(at) = view.camera.project(*top, size) else {
            continue;
        };
        let min = (at - Vec2::new(BAR.x / 2.0, BAR.y)).round();
        let back = Rect {
            min,
            max: min + BAR,
        };
        painter.canvas.fill_rect(back, COLORS.cell);
        let inner = Rect {
            min: min + 1.0,
            max: Vec2::new(min.x + 1.0 + (BAR.x - 2.0) * share, min.y + BAR.y - 1.0),
        };
        painter.canvas.fill_rect(inner, COLORS.worse);
    }
    let mut taken: Vec<Rect> = Vec::new();
    for badges in &drawn.badges {
        let Some(at) = view.camera.project(badges.top, size) else {
            continue;
        };
        let count = badges.discs.len() as f32;
        let room = Vec2::new(DISC * count + 2.0 * (count - 1.0), DISC);
        let min = at - Vec2::new(room.x / 2.0, room.y + SIZE * 0.4);
        let place = apart(
            Rect {
                min,
                max: min + room,
            },
            &taken,
        );
        taken.push(place);
        for (i, (number, icon)) in badges.discs.iter().enumerate() {
            let left = place.min + Vec2::new((DISC + 2.0) * i as f32, 0.0);
            draw_disc(painter, left, *number, icon.as_ref());
        }
    }
    if let Some((at, name)) = &drawn.name
        && let Some(at) = view.camera.project(*at, size)
    {
        let style = kit::letters(painter, "Strong")
            .with_outline((SIZE * 0.2).max(2.0), Color::rgba(0, 0, 0, 242));
        let room = kit::lay(painter, name, style).size();
        let most = (size - room - EDGE).max(Vec2::splat(EDGE));
        let min = Vec2::new(at.x - room.x / 2.0, at.y - room.y - EDGE);
        let min = min.clamp(Vec2::splat(EDGE), most);
        let place = Rect {
            min,
            max: min + room + Vec2::X,
        };
        painter.text_in(place, name, style, Align::Center);
    }
}

/// Moved up until it is over all others.
fn apart(mut room: Rect, taken: &[Rect]) -> Rect {
    let high = room.size().y;
    let mut has_moved = true;
    while has_moved {
        has_moved = false;
        for other in taken {
            let meets = room.min.x < other.max.x
                && other.min.x < room.max.x
                && room.min.y < other.max.y
                && other.min.y < room.max.y;
            if meets {
                room.min.y = other.min.y - high - 2.0;
                room.max.y = room.min.y + high;
                has_moved = true;
            }
        }
    }
    room
}

fn draw_disc(painter: &mut Painter<'_>, at: Vec2, number: usize, icon: Option<&NamedPicture>) {
    let color = if number == 1 {
        COLORS.highlight
    } else {
        COLORS.label
    };
    let (middle, far) = (at + DISC / 2.0, DISC / 2.0 - 1.0);
    painter
        .canvas
        .fill_circle(middle, far, COLORS.panel.with_alpha(255));
    if let Some(icon) = icon {
        let room = Rect::from_center(middle, Vec2::splat(DISC * 0.68));
        painter.canvas.image(icon.id(), room);
    }
    painter.canvas.stroke_circle(middle, far, 2.0, color);
    let badge = at + SIZE * 0.5;
    painter.canvas.fill_circle(badge, SIZE * 0.48, color);
    let mut style = kit::letters(painter, "HudKey");
    style.color = theme::COLORS.cell.with_alpha(255);
    let room = Rect::from_center(badge, Vec2::splat(SIZE));
    painter.text_in(room, &number.to_string(), style, Align::Center);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discs_of_two_people_do_not_hide_each_other() {
        let room = Rect::new(0.0, 100.0, 40.0, 40.0);
        let other = Rect::new(20.0, 110.0, 40.0, 40.0);
        let far = Rect::new(200.0, 100.0, 40.0, 40.0);
        let moved = apart(room, &[other, far]);
        assert_eq!((moved.min.y, moved.max.y), (68.0, 108.0));
        assert_eq!(apart(room, &[far]), room);
    }
}
