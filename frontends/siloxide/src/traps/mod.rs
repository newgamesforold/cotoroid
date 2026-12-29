// SPDX-License-Identifier: GPL-3.0-or-later
//! The mines and traps that the party can see, on the floor: red for those of the area, blue-green for those it laid itself.
//! They glow in a slow beat, and the one that the mouse is on is brighter and tells its name. The core searches for traps and
//! says which are found; the numbers are those of `frontends/godot/scripts/trap_markers.gd`.

pub mod shape;
mod words;

use std::f32::consts::TAU;

use cotoroid_frontend::stepper::TrapMarker;
use cotoroid_protocol::EntityId;
use glam::Vec4;
use siloxide::asset::Transform;
use siloxide::gpu::Cull;
use siloxide::prelude::*;
use siloxide::render::{
    AlphaMode, DepthWrite, DrawState, MaterialId, MeshId, PackedMesh, ShadowCasting,
    StandardMaterial,
};

use crate::area::View;
use crate::area::cast::Cast;
use crate::menu::aim;
use crate::play::{Play, metres};
use crate::story;
use crate::ui::theme::{ERROR, SIZE};
use crate::ui::{Shown, hud, shown};

/// A mine that the party laid.
const OWN: Color = Color::rgb(77, 217, 199);
/// The ray for the floor starts so far above the height of the trap.
const ABOVE: f64 = 1.5;
/// How strong the fill and the outline are at the low and at the high of the beat, and while the mouse is on them.
const FILL: [f32; 2] = [0.1, 0.35];
const LINE: [f32; 2] = [0.4, 1.0];
const FILL_HOVERED: [f32; 2] = [0.4, 0.55];
const LINE_HOVERED: [f32; 2] = [1.0, 1.0];
/// How long a beat is, in seconds, and how much lighter the colour is at its high and under the mouse.
const BEAT: f32 = 1.5;
const GLOW: f32 = 0.35;
const GLOW_HOVERED: f32 = 0.25;
/// Drawn after other things on the floor.
const PRIORITY: i8 = 2;
/// The name is this far above the middle.
const NAME_LIFT: f32 = 0.4;

/// One thing that lies on the floor.
#[derive(Debug)]
struct Flat {
    mesh: MeshId,
    material: MaterialId,
}

#[derive(Debug)]
struct Mark {
    trap: TrapMarker,
    corners: Vec<Vec3>,
    /// The fill and the outline.
    parts: [Flat; 2],
    node: NodeId,
}

impl Mark {
    fn color(&self) -> Color {
        if self.trap.laid { OWN } else { ERROR }
    }

    fn middle(&self) -> Vec3 {
        metres(self.trap.center)
    }
}

#[derive(Debug, Default)]
struct Traps {
    /// Which game and module the marks are in.
    serial: Option<(u64, u64)>,
    marks: Vec<Mark>,
    /// The traps that there were when the marks were made, to tell whether others are there now.
    made_for: Vec<TrapMarker>,
    time: f32,
}

/// The name of the trap that the mouse is on, where it is, and its colour. A resource of the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub name: String,
    pub trap: EntityId,
    place: Vec3,
    color: Color,
}

/// Show the traps of the game that is being played.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    tree.remove_resource::<Named>();
    let node = tree.add(
        parent,
        plain()
            .name("traps")
            .fill()
            .untouchable()
            .draw(|tree, _, painter| {
                painter.redraw_in(0.0);
                draw_name(tree, painter);
            }),
    );
    tree.attach(node, Traps::default());
}

impl Behavior for Traps {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        let Some((serial, stage)) = tree
            .resource::<Cast>()
            .map(|cast| (cast.serial, cast.stage))
        else {
            return;
        };
        if serial != self.serial {
            self.clear(tree);
            self.serial = serial;
        }
        let Some((traps, lines)) = tree
            .resource::<Play>()
            .map(|play| (play.stepper.detected_traps(), self.lines(play)))
        else {
            return;
        };
        for line in lines {
            hud::tell(tree, &line);
        }
        if traps != self.made_for {
            self.clear(tree);
            for trap in &traps {
                match mark(tree, stage, trap) {
                    Ok(mark) => self.marks.extend(mark),
                    Err(error) => log::warn!("a trap cannot be shown: {error}"),
                }
            }
            self.made_for = traps;
        }
        self.time = (self.time + delta) % BEAT;
        let is_shown = is_shown(tree);
        for mark in &self.marks {
            tree.set_visible(mark.node, is_shown);
        }
        let hovered = self.hovered(tree).filter(|_| is_shown);
        match hovered {
            Some(mark) => _ = tree.insert_resource(named(mark)),
            None => _ = tree.remove_resource::<Named>(),
        }
        let hovered = hovered.map(|mark| mark.trap.entity);
        if is_shown {
            self.glow(tree, hovered);
        }
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        self.clear(tree);
        tree.remove_resource::<Named>();
    }
}

fn named(mark: &Mark) -> Named {
    Named {
        name: mark.trap.name.clone(),
        trap: mark.trap.entity,
        place: mark.middle() + Vec3::Y * NAME_LIFT,
        color: lighter(mark.color(), 0.3),
    }
}

/// Not while someone talks, in a scene of the content, or below a page.
fn is_shown(tree: &Tree) -> bool {
    let is_scene = tree.resource::<View>().is_none_or(|view| view.letterbox);
    shown(tree) == Shown::World
        && !is_scene
        && !story::holds_keys(tree)
        && tree.resource::<Play>().is_some_and(Play::takes_world_input)
}

impl Traps {
    fn clear(&mut self, tree: &mut Tree) {
        self.made_for.clear();
        for mark in self.marks.drain(..) {
            tree.free(mark.node);
            if let Ok(renderer) = tree.renderer() {
                for part in mark.parts {
                    renderer.remove_mesh(part.mesh);
                    renderer.remove_material(part.material);
                }
            }
        }
    }

    /// What there is to be said about this frame.
    fn lines(&self, play: &Play) -> Vec<String> {
        let name = |trap: &TrapMarker| (trap.entity, trap.name.clone());
        let now = play.stepper.detected_traps();
        // One that was disarmed is no longer among those that are there now.
        let names: Vec<_> = self.made_for.iter().chain(&now).map(name).collect();
        let events = play.events.iter();
        events
            .filter_map(|event| words::line(event, &play.stepper, &names))
            .collect()
    }

    /// The trap that the mouse is on, if it is on nothing else.
    fn hovered(&self, tree: &Tree) -> Option<&Mark> {
        let view = tree.resource::<View>()?;
        // A mouse that cannot be seen is on no part of the interface.
        let is_covered = !aim::is_soft(tree) && tree.hovered().is_some();
        if view.hovered.is_some() || self.marks.is_empty() || is_covered {
            return None;
        }
        let mouse = aim::pointer(tree)?;
        let size = tree.resource::<Window>()?.size();
        let (from, way) = view.camera.ray(mouse, size);
        let numbers = |place: Vec3| place.to_array().map(f64::from);
        let play = tree.resource::<Play>()?;
        let floor = metres(play.stepper.pick(numbers(from), numbers(way))?);
        let meant = |mark: &Mark| shape::is_meant(floor, mark.middle(), &mark.corners);
        let all = self.marks.iter();
        all.filter_map(|mark| Some((meant(mark)?, mark)))
            .min_by(|(one, _), (other, _)| one.total_cmp(other))
            .map(|(_, mark)| mark)
    }

    fn glow(&self, tree: &mut Tree, hovered: Option<EntityId>) {
        let beat = beat(self.time);
        let Ok(renderer) = tree.renderer() else {
            return;
        };
        for mark in &self.marks {
            let is_hovered = hovered == Some(mark.trap.entity);
            let of_parts = if is_hovered {
                [FILL_HOVERED, LINE_HOVERED]
            } else {
                [FILL, LINE]
            };
            let glow = GLOW * beat + if is_hovered { GLOW_HOVERED } else { 0.0 };
            let color = lighter(mark.color(), glow);
            for (part, [low, high]) in mark.parts.iter().zip(of_parts) {
                let color = seen_as(color, low + (high - low) * beat);
                if let Some(material) = renderer.material_mut(part.material) {
                    *material = paint(color).into();
                }
            }
        }
    }
}

/// Where the beat is: 0 at its low, 1 at its high.
fn beat(time: f32) -> f32 {
    0.5 * (1.0 - (time * TAU / BEAT).cos())
}

fn lighter(color: Color, share: f32) -> Color {
    let part = |part: u8| (f32::from(part) + (255.0 - f32::from(part)) * share).min(255.0) as u8;
    Color::rgb(part(color.r), part(color.g), part(color.b))
}

/// A colour of the interface as the world counts light.
fn seen_as(color: Color, alpha: f32) -> Vec4 {
    let linear = |part: u8| (f32::from(part) / 255.0).powf(2.2);
    Vec4::new(linear(color.r), linear(color.g), linear(color.b), alpha)
}

fn paint(color: Vec4) -> StandardMaterial {
    StandardMaterial {
        albedo: color,
        priority: PRIORITY,
        state: DrawState {
            alpha: AlphaMode::Blend,
            depth_write: DepthWrite::Never,
            cull: Cull::None,
            unshaded: true,
            ..DrawState::default()
        },
        ..StandardMaterial::default()
    }
}

/// Lay a trap on the floor.
fn mark(tree: &mut Tree, stage: NodeId, trap: &TrapMarker) -> Result<Option<Mark>, BoxError> {
    let corners: Vec<Vec3> = trap.polygon.iter().copied().map(metres).collect();
    let meshes = tree.resource::<Play>().and_then(|play| {
        let height = trap.center[1];
        shape::meshes(&corners, metres(trap.center), |place| {
            let from = [f64::from(place.x), height + ABOVE, f64::from(place.z)];
            let floor = play.stepper.pick(from, [0.0, -1.0, 0.0]);
            floor.map_or(height, |floor| floor[1]) as f32
        })
    });
    let Some(meshes) = meshes else {
        return Ok(None);
    };
    let node = tree.spawn_3d(stage, "trap", Transform::IDENTITY);
    let renderer = tree.renderer()?;
    let mut parts = Vec::new();
    for mesh in &meshes {
        parts.push(Flat {
            mesh: renderer.create_mesh(PackedMesh::new(mesh)?)?,
            material: renderer.create_material(paint(Vec4::ZERO)),
        });
    }
    for part in &parts {
        let mut shown = Mesh3d::new(part.mesh, part.material);
        shown.instance.shadow = ShadowCasting::Off;
        let own = tree.spawn_3d(node, "part", Transform::IDENTITY);
        tree.insert(own, shown);
    }
    let parts = parts.try_into().map_err(|_| "a trap has two parts")?;
    Ok(Some(Mark {
        trap: trap.clone(),
        corners,
        parts,
        node,
    }))
}

/// The name of the trap under the mouse, above it and within the window.
fn draw_name(tree: &Tree, painter: &mut Painter<'_>) {
    let (Some(named), Some(view)) = (tree.resource::<Named>(), tree.resource::<View>()) else {
        return;
    };
    let window = painter.rect();
    let Some(at) = view.camera.project(named.place, painter.size()) else {
        return;
    };
    let mut style = painter
        .named_style("Label", None)
        .text_style(Piece::Text, State::Normal);
    style.color = named.color;
    let size = Vec2::new(12.0 * SIZE, 1.4 * SIZE);
    let mut line = Rect::from_center(at - Vec2::Y * size.y * 0.5, size);
    let (least, most) = (window.min.y + 0.2 * SIZE, window.max.y - 0.2 * SIZE);
    let push = Vec2::new(
        0.0,
        (least - line.min.y).max(0.0) - (line.max.y - most).max(0.0),
    );
    line.min += push;
    line.max += push;
    painter.text_in(line, &named.name, style, Align::Center);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_glows_once_in_a_beat() {
        assert_eq!(beat(0.0), 0.0);
        assert!((beat(BEAT / 2.0) - 1.0).abs() < 1e-6);
        assert!(beat(BEAT) < 1e-6);
        assert_eq!(
            lighter(Color::rgb(0, 255, 100), 0.5),
            Color::rgb(127, 255, 177)
        );
    }
}
