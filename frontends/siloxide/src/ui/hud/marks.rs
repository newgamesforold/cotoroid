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
use siloxide::canvas::{BoxStyle, Outline};
use siloxide::gpu::Cull;
use siloxide::pictures::NamedPicture;
use siloxide::prelude::*;
use siloxide::render::{
    AlphaMode, DepthWrite, DrawState, MaterialId, MeshId, PackedMesh, ShadowCasting,
    StandardMaterial,
};

use super::commands::Use;
use super::fight::{Fight, throw_place};
use super::place::Room;
use super::plan::Ring;
use super::{draw_hands, icon_by, icon_of, is_bare, name_at, portrait};
use crate::area::View;
use crate::area::cast::Cast;
use crate::area::orbit::{DOOR, ROOM, SWINGING};
use crate::menu::aim;
use crate::play::{Play, metres};
use crate::ui::backdrop::lens;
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
const DISC: f32 = 2.3 * SIZE;
/// How wide the bar over an enemy is in the world, in metres, and the narrowest and the widest it gets on the screen.
const BAR: f32 = 0.7;
const BARS: [f32; 2] = [1.8 * SIZE, 5.0 * SIZE];
/// How far apart the dots of a line are.
const DOTS: f32 = 0.55 * SIZE;
/// The name of what the mouse is on keeps this far from the edges.
const EDGE: f32 = 4.0;

/// What is over someone's head, or a place on the floor: the numbers, the names of the icons, and whose face is on them.
type Wanted = (
    Option<usize>,
    Vec3,
    Vec<(Option<usize>, Option<String>, Option<String>, bool)>,
);

/// How high over someone's feet a line from them begins, in metres.
const CHEST: f32 = 1.2;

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

/// An action over someone's head.
#[derive(Debug, Clone)]
struct Badge {
    /// Its place in the plan, or nothing for that of a companion.
    number: Option<usize>,
    icon: Option<NamedPicture>,
    /// It is an attack with bare hands.
    is_bare: bool,
    /// The companion who does it, if they are not to be seen.
    face: Option<NamedPicture>,
}

/// The pictures of what is done to someone, over their head.
#[derive(Debug, Clone)]
struct Badges {
    /// Whom it is about, if not a place on the floor.
    index: Option<usize>,
    top: Vec3,
    discs: Vec<Badge>,
}

/// How an enemy fares.
#[derive(Debug, Clone, Copy)]
struct Health {
    index: usize,
    top: Vec3,
    share: f32,
    is_target: bool,
    /// Something in the plan is aimed at them, and the mouse is on that.
    is_lit: bool,
}

/// From a companion to whom they do something, while the game stands still.
#[derive(Debug, Clone)]
struct Aim {
    from: Vec3,
    to: Vec3,
    badge: Badge,
}

/// What is drawn over the world this frame, on the node of [`marks`].
#[derive(Debug, Default)]
struct Drawn {
    badges: Vec<Badges>,
    bars: Vec<Health>,
    aims: Vec<Aim>,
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
        let mut wanted: Vec<Wanted> = Vec::new();
        let mut aims = Vec::new();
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
                let discs = discs.map(|step| {
                    let icon = icon_of(&play.stepper, &step.action);
                    let bare = is_bare(&step.action, icon.as_deref());
                    (Some(step.number), icon, None, bare)
                });
                wanted.push((Some(target.index), top, discs.collect()));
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
                wanted.push((None, top, vec![(Some(step.number), icon, None, false)]));
            }
            flats.extend(self.aimed(tree, cast, play, fight, view));

            let mut drawn = Drawn::default();
            let target = fight.target.as_ref().filter(|target| target.is_enemy);
            let target = target.map(|target| target.index);
            // Whoever is with the leader, and what they do to whom.
            for row in fight.rows.iter().filter(|row| !row.leader && row.alive) {
                let (Some(index), Some(now)) = (row.entity, row.current.as_ref()) else {
                    continue;
                };
                let Some(on) = now.target.filter(|on| *on != index && is_there(*on)) else {
                    continue;
                };
                if fight.closed <= 0.0 && !play.stepper.is_attackable(on) {
                    continue;
                }
                let icon = icon_by(&play.stepper, play.stepper.entity_id(index), now);
                let bare = is_bare(now, icon.as_deref());
                let (top, _) = body_of(tree, cast, play, on);
                let from = play.position(index) + Vec3::Y * CHEST;
                let to = (play.position(on) + top) / 2.0;
                let are_seen = [from, to]
                    .iter()
                    .all(|end| on_screen(view, *end, tree.ui_size(), fight.closed));
                if are_seen && fight.closed > 0.0 {
                    aims.push((from, to, icon, bare));
                } else {
                    let badge = (None, icon, portrait(play, index), bare);
                    match wanted.iter_mut().find(|one| one.0 == Some(on)) {
                        Some((.., discs)) => discs.push(badge),
                        None => wanted.push((Some(on), top, vec![badge])),
                    }
                }
            }
            for (index, share) in &fight.bars {
                if !is_there(*index) {
                    continue;
                }
                let (top, _) = body_of(tree, cast, play, *index);
                let middle = (top + play.position(*index)) / 2.0;
                if is_seen(tree, cast.camera, top) || is_seen(tree, cast.camera, middle) {
                    drawn.bars.push(Health {
                        index: *index,
                        top,
                        share: *share,
                        is_target: target == Some(*index),
                        is_lit: fight.lit == Some(*index),
                    });
                }
            }
            let hovered = view.hovered.and_then(|id| play.stepper.index_of(id));
            // What shows nothing of its own says where its name belongs.
            // The panel at the top names the target of a fight.
            let is_named = |index: &usize| fight.presence > 0.0 && target == Some(*index);
            let hovered = hovered.filter(|index| !is_named(index));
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
        let mut picture = |name: Option<String>| name.and_then(|name| icons::texture(tree, &name));
        drawn.aims = aims
            .into_iter()
            .map(|(from, to, icon, is_bare)| Aim {
                from,
                to,
                badge: Badge {
                    number: None,
                    icon: picture(icon),
                    is_bare,
                    face: None,
                },
            })
            .collect();
        drawn.badges = wanted
            .into_iter()
            .filter(|(.., discs)| !discs.is_empty())
            .map(|(index, top, discs)| Badges {
                index,
                top,
                discs: discs
                    .into_iter()
                    .map(|(number, icon, face, is_bare)| Badge {
                        number,
                        is_bare,
                        icon: picture(icon),
                        face: picture(face),
                    })
                    .collect(),
            })
            .collect();
        // The target is drawn over the others.
        drawn.bars.sort_by_key(|bar| bar.is_target);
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
    let closed = tree.resource::<Fight>().map_or(0.0, |fight| fight.closed);
    for aim in &drawn.aims {
        let ends = [aim.from, aim.to].map(|end| view.camera.project(end, size));
        if let [Some(from), Some(to)] = ends {
            let is_open = |at| is_open(at, size, closed);
            draw_aim(painter, [from, to], &aim.badge, is_open);
        }
    }
    let mut taken: Vec<Rect> = Vec::new();
    // What is over the bar of someone has to leave it its room.
    let mut heads: BTreeMap<usize, f32> = BTreeMap::new();
    for bar in &drawn.bars {
        let Some(at) = view.camera.project(bar.top, size) else {
            continue;
        };
        // Someone behind the display is not to be seen, but the target is still told apart.
        if !bar.is_target && !on_screen(view, bar.top, size, closed) {
            continue;
        }
        // As far from the camera as they are, and a metre to the side.
        let side = view.camera.placed().transform_vector3(Vec3::X);
        let beside = view.camera.project(bar.top + side, size);
        let metre = beside.map_or(0.0, |beside| beside.distance(at));
        heads.insert(bar.index, draw_health(painter, at, metre, bar));
    }
    for badges in &drawn.badges {
        let Some(at) = view.camera.project(badges.top, size) else {
            continue;
        };
        let target = tree
            .resource::<Fight>()
            .and_then(|fight| fight.target.as_ref());
        let is_target = badges.index.is_some() && badges.index == target.map(|target| target.index);
        if !is_target && !is_open(at, size, closed) {
            continue;
        }
        let head = badges.index.and_then(|index| heads.get(&index));
        let foot = head.copied().unwrap_or(at.y - SIZE * 0.4);
        let gap = SIZE * 0.45;
        let count = badges.discs.len() as f32;
        let room = Vec2::new(DISC * count + gap * (count - 1.0), DISC);
        let min = Vec2::new(at.x - room.x / 2.0, foot - room.y);
        let place = apart(
            Rect {
                min,
                max: min + room,
            },
            &taken,
        );
        taken.push(place);
        for (i, badge) in badges.discs.iter().enumerate() {
            let left = place.min + Vec2::new((DISC + gap) * i as f32, 0.0);
            draw_badge(painter, left + DISC / 2.0, badge);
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

/// How wide and how high the bar over an enemy is, where a metre has `metre` pixels. It gets smaller with the distance as they do,
/// but only as far as it can still be read, and close by it does not cover them.
fn bar_size(metre: f32, is_target: bool) -> Vec2 {
    let larger = if is_target { 1.25 } else { 1.0 };
    let wide = (metre * BAR).clamp(BARS[0], BARS[1]) * larger;
    Vec2::new(wide, (wide * 0.1).max(SIZE * 0.26))
}

/// The bar over an enemy, with its lower edge at `at`. The one of the target is larger, with a pointer. Returns where it ends
/// above.
fn draw_health(painter: &mut Painter<'_>, at: Vec2, metre: f32, bar: &Health) -> f32 {
    let size = bar_size(metre, bar.is_target);
    let min = at - Vec2::new(size.x / 2.0, size.y);
    let place = Rect {
        min,
        max: min + size,
    };
    // Something dark behind it, so that it can be seen before any picture.
    let behind = SIZE * if bar.is_lit { 0.2 } else { 0.1 };
    let color = if bar.is_lit {
        COLORS.highlight
    } else {
        Color::rgba(0, 0, 0, 204)
    };
    let edge = BoxStyle::new(color);
    painter.canvas.styled_box(place.inset(-behind), &edge);
    kit::health(painter.canvas, place, bar.share, COLORS.track_hud);
    let mut top = min.y - behind;
    if bar.is_target {
        let (half, high) = (SIZE * 0.62, SIZE * 0.72);
        let tip = Vec2::new(at.x, top - 1.0);
        let corners = [
            tip,
            tip - Vec2::new(half, high),
            tip + Vec2::new(half, -high),
        ];
        painter.canvas.fill_polygon(&corners, COLORS.highlight);
        let dark = Color::rgba(0, 0, 0, 190);
        painter.canvas.stroke_polygon(&corners, 1.0, dark);
        top = tip.y - high;
    }
    top - SIZE * 0.2
}

/// A dotted line over the heads from someone to whom they do something, with what they do in its middle.
fn draw_aim(
    painter: &mut Painter<'_>,
    [from, to]: [Vec2; 2],
    badge: &Badge,
    is_open: impl Fn(Vec2) -> bool,
) {
    let bend = Vec2::new((from.x + to.x) / 2.0, from.y.min(to.y) - SIZE * 2.8);
    let at = |share: f32| {
        let (one, other) = (from.lerp(bend, share), bend.lerp(to, share));
        one.lerp(other, share)
    };
    let long = from.distance(bend) + bend.distance(to);
    let count = (long / DOTS).ceil().max(2.0);
    // The last ones make room for the tip.
    let dots = (0..count as usize).map(|place| at(place as f32 / count));
    let dots: Vec<_> = dots
        .filter(|dot| dot.distance(to) > SIZE * 0.5 && is_open(*dot))
        .collect();
    for (radius, color) in [(0.2, Color::rgba(0, 0, 0, 150)), (0.12, COLORS.text)] {
        for dot in &dots {
            painter.canvas.fill_circle(*dot, SIZE * radius, color);
        }
    }
    let along = (to - bend).normalize_or(Vec2::Y);
    let across = along.perp() * SIZE * 0.36;
    let back = to - along * SIZE * 0.75;
    let tip = [to, back + across, back - across];
    painter.canvas.fill_polygon(&tip, COLORS.text);
    draw_badge(painter, at(0.5), badge);
}

fn draw_badge(painter: &mut Painter<'_>, middle: Vec2, badge: &Badge) {
    let is_now = badge.number == Some(1);
    let far = DISC / 2.0 - 1.0;
    let (color, thick) = if is_now {
        (COLORS.highlight, theme::THICK)
    } else {
        (COLORS.line, theme::THIN)
    };
    painter.canvas.fill_circle(middle, far, COLORS.hud);
    if let Some(icon) = &badge.icon {
        let room = Rect::from_center(middle, Vec2::splat(DISC * 0.72));
        painter.canvas.image(icon.id(), room);
    } else if badge.is_bare {
        draw_hands(painter.canvas, middle, DISC * 0.6, COLORS.text);
    }
    painter.canvas.stroke_circle(middle, far, thick, color);
    let corner = middle + Vec2::splat(far * 0.74);
    if let Some(number) = badge.number {
        kit::number(painter, corner, &number.to_string(), is_now);
    } else if let Some(face) = &badge.face {
        let radius = SIZE * 0.72;
        let place = Rect::from_center(corner, Vec2::splat(radius * 2.0));
        painter.canvas.fill_circle(corner, radius, COLORS.key);
        let whole = Rect {
            min: Vec2::ZERO,
            max: Vec2::ONE,
        };
        let circle = Outline::circle(corner, radius);
        let (id, white) = (face.id(), Color::WHITE);
        painter
            .canvas
            .image_in_outline(&circle, id, place, whole, white);
        painter
            .canvas
            .stroke_circle(corner, radius, theme::THIN, COLORS.line);
    }
}

/// Whether a place in the world is in the picture, and not behind the display that has closed in.
fn on_screen(view: &View, at: Vec3, size: Vec2, closed: f32) -> bool {
    let at = view.camera.project(at, size);
    at.is_some_and(|at| is_open(at, size, closed))
}

/// Whether the world is to be seen at a place in the window.
fn is_open(at: Vec2, size: Vec2, closed: f32) -> bool {
    let [above, below] = if closed > 0.0 {
        Room::of(size).view().map(|edge| lens::at(edge, size, at.x))
    } else {
        [0.0, size.y]
    };
    at.x >= 0.0 && at.x <= size.x && at.y >= above && at.y <= below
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

    #[test]
    fn bars_get_smaller_with_the_distance_within_bounds() {
        let wide = |metre| bar_size(metre, false).x;
        // Twice as far away is half as wide.
        let far = BARS[0] * 1.1 / BAR;
        assert!((wide(far * 2.0) - 2.0 * wide(far)).abs() < 0.01);
        assert_eq!((wide(1.0), wide(5000.0)), (BARS[0], BARS[1]));
        assert!(bar_size(far, true).x > wide(far));
    }
}
