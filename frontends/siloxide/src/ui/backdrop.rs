// SPDX-License-Identifier: GPL-3.0-or-later
//! What is behind a page that covers the world: the lit display, and the dark bay in it for whoever or whatever the page is
//! about. Everything on it is round the same middle.

use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;
use siloxide::ui::Painter;

use super::bay::{Frame, RAIL};
use super::kit::u;
use super::theme::COLORS;

/// How long the bay takes to move to another place, in seconds.
pub const SLIDE: f32 = 0.3;

/// Its shader. A resource of the tree, or absent if there is none.
#[derive(Debug)]
struct Display(CanvasShader);

/// Make the shader, so that it is there when the first page opens.
pub fn install(tree: &mut Tree) {
    let shader = tree.resource::<Gpu>().and_then(|gpu| {
        CanvasShader::new(gpu, "backdrop", include_str!("backdrop.wgsl"))
            .inspect_err(|error| log::warn!("there is no display behind the pages: {error}"))
            .ok()
    });
    if let Some(shader) = shader {
        tree.insert_resource(Display(shader));
    }
}

/// The dark bay of a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bay {
    /// How far it is moved to the side, as a share of the height of the window.
    pub shift: f32,
    /// How much vitality and Force there is, from 0 to 1, for the bars along its sides.
    pub vitality: Option<f32>,
    pub force: Option<f32>,
}

impl Bay {
    /// In the middle, without bars.
    pub const EMPTY: Self = Self {
        shift: 0.0,
        vitality: None,
        force: None,
    };
}

fn part(color: Color) -> [f32; 4] {
    [color.r, color.g, color.b, color.a].map(|part| f32::from(part) / 255.0)
}

/// Draw the display over all of a widget that covers the window, and the bay in it if there is one.
pub fn paint(tree: &Tree, painter: &mut Painter<'_>, bay: Option<Bay>) {
    let everything = painter.rect();
    let colors = &*COLORS;
    let Some(Display(shader)) = tree.resource::<Display>() else {
        painter.canvas.fill_rect(everything, colors.lit[1]);
        return;
    };
    let size = everything.size();
    let shift = bay.map_or(0.0, |bay| bay.shift);
    let frame = Frame::of(size);
    let has_force = bay.is_none_or(|bay| bay.force.is_some() || bay.vitality.is_none());
    let about = [size.x, size.y, shift, if bay.is_some() { 1.0 } else { 0.0 }];
    let [lit, bay_colors] = [colors.lit, colors.bay].map(|own| own.map(part));
    let params = [
        about,
        [
            f32::from(u8::from(has_force)),
            frame.moved(shift).beyond(),
            frame.crescent(shift),
            0.0,
        ],
        lit[0],
        lit[1],
        lit[2],
        bay_colors[0],
        bay_colors[1],
        bay_colors[2],
        part(colors.crescent),
        part(colors.line),
    ];
    let material = CanvasMaterial::new(shader).with_params(&params);
    painter.canvas.set_material(Some(&material));
    painter.canvas.fill_rect(everything, Color::WHITE);
    painter.canvas.set_material(None);
    if let Some(bay) = bay {
        rails(painter, &bay);
    }
}

/// Draw the display closing in from above and below, `share` of the way. The world is seen between two arcs, which are at `edges`.
pub fn close_in(tree: &Tree, painter: &mut Painter<'_>, edges: [[f32; 2]; 2], share: f32) {
    let Some(Display(shader)) = tree.resource::<Display>() else {
        return;
    };
    let everything = painter.rect();
    let size = everything.size();
    let colors = &*COLORS;
    let away = (1.0 - ease(share)) * lens::AWAY;
    let [above, below] = edges.map(|edge| {
        let [middle, radius] = lens::circle(edge, size);
        [middle, radius]
    });
    let mut params = [[0.0; 4]; 10];
    params[0] = [size.x, size.y, 0.0, 2.0];
    params[1] = [1.0, 0.0, 0.0, 0.0];
    for (place, color) in colors.lit.into_iter().enumerate() {
        params[2 + place] = part(color);
    }
    params[5] = [above[0] - away, above[1], below[0] + away, below[1]];
    params[8] = part(colors.crescent);
    params[9] = part(colors.line);
    let material = CanvasMaterial::new(shader).with_params(&params);
    painter.canvas.set_material(Some(&material));
    painter.canvas.fill_rect(everything, Color::WHITE);
    painter.canvas.set_material(None);
}

/// Draw a box of the display, with round corners: what the panels of a dialog lie on.
pub fn paint_box(tree: &Tree, painter: &mut Painter<'_>, round: f32) {
    let place = painter.rect();
    let colors = &*COLORS;
    let Some(Display(shader)) = tree.resource::<Display>() else {
        super::theme::draw_box(painter.canvas, place, round, colors.lit[1], colors.line);
        return;
    };
    let size = place.size();
    let mut params = [[0.0; 4]; 10];
    params[0] = [size.x, size.y, round, 3.0];
    for (place, color) in colors.lit.into_iter().enumerate() {
        params[2 + place] = part(color);
    }
    params[9] = part(colors.line);
    let material = CanvasMaterial::new(shader).with_params(&params);
    painter.canvas.set_material(Some(&material));
    painter.canvas.fill_rect(place, Color::WHITE);
    painter.canvas.set_material(None);
}

/// The two arcs between which the world is seen while the display has closed in. Each is given by where it is at the sides of the
/// window and in its middle, from the top in shares of its height.
pub mod lens {
    use siloxide::prelude::Vec2;

    /// How far each goes until none of it is left.
    pub const AWAY: f32 = 0.42;

    /// The middle and the radius of the circle of an edge, as shares of the height from the middle of the window.
    #[must_use]
    pub fn circle([side, middle]: [f32; 2], window: Vec2) -> [f32; 2] {
        let half = window.x / window.y / 2.0;
        let rise = (side - middle).abs();
        let radius = (half * half + rise * rise) / (2.0 * rise);
        let toward = if side > middle { 1.0 } else { -1.0 };
        [middle - 0.5 + toward * radius, radius]
    }

    /// Where an edge is at a place from the left, from the top of the window.
    #[must_use]
    pub fn at(edge: [f32; 2], window: Vec2, x: f32) -> f32 {
        let [middle, radius] = circle(edge, window);
        let across = (x - window.x / 2.0) / window.y;
        let up = (radius * radius - across * across).max(0.0).sqrt();
        let toward = if edge[0] > edge[1] { -1.0 } else { 1.0 };
        (middle + toward * up + 0.5) * window.y
    }
}

/// The bars along both sides of the bay.
fn rails(painter: &mut Painter<'_>, bay: &Bay) {
    let frame = Frame::of(painter.size()).moved(bay.shift);
    let high = frame.height();
    let middle = frame.middle();
    // As far up and down as the panels beside it go.
    let reach = (0.356 / RAIL).asin();
    let half = std::f32::consts::PI;
    let sides = [
        (bay.vitality, COLORS.vitality, 1.0, half),
        (bay.force, COLORS.force, -1.0, 0.0),
    ];
    for (share, color, way, toward) in sides {
        let Some(share) = share else { continue };
        let center = Vec2::new(
            middle.x + (frame.beyond() * way + bay.shift) * high,
            middle.y,
        );
        // From the bottom up, on both sides.
        let low = toward - way * reach;
        let end = low + way * 2.0 * reach * share.clamp(0.0, 1.0);
        let top = toward + way * reach;
        let mut arc = |to: f32, width: f32, color: Color| {
            let (from, to) = (low.min(to), low.max(to));
            painter
                .canvas
                .arc(center, RAIL * high, from, to, u(width), color);
        };
        arc(top, 1.15, COLORS.track);
        if share > 0.0 {
            arc(end, 0.67, color);
        }
    }
}

/// The display behind a page without a bay.
#[must_use]
pub fn plainly() -> Element<Plain> {
    plain()
        .fill()
        .mouse(MouseFilter::Ignore)
        .draw(|tree, _, painter| paint(tree, painter, None))
}

/// The display behind a page, with a bay that follows what `watch` says and moves there.
pub fn with_bay(watch: impl Fn(&Tree) -> Bay + Clone + 'static) -> Element<Plain> {
    plain()
        .fill()
        .mouse(MouseFilter::Ignore)
        .behavior(Moving {
            watch,
            shown: None,
            from: 0.0,
            time: SLIDE,
        })
        .draw(|tree, node, painter| {
            let bay = tree.get::<Bay>(node).copied().unwrap_or(Bay::EMPTY);
            paint(tree, painter, Some(bay));
        })
}

/// Fast at first, and slow at the end.
#[must_use]
pub fn ease(share: f32) -> f32 {
    1.0 - (1.0 - share.clamp(0.0, 1.0)).powi(3)
}

struct Moving<W> {
    watch: W,
    shown: Option<Bay>,
    /// Where it was before it moved, and since when.
    from: f32,
    time: f32,
}

impl<W> std::fmt::Debug for Moving<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Moving")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl<W: Fn(&Tree) -> Bay + 'static> Behavior for Moving<W> {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let wanted = (self.watch)(tree);
        let was = self.shown.unwrap_or(wanted);
        if was.shift != wanted.shift {
            let now = tree.get::<Bay>(node).map_or(was.shift, |bay| bay.shift);
            (self.from, self.time) = (now, 0.0);
        }
        self.shown = Some(wanted);
        self.time = if super::moves_less(tree) {
            SLIDE
        } else {
            (self.time + delta).min(SLIDE)
        };
        let share = ease(self.time / SLIDE);
        let bay = Bay {
            shift: self.from + (wanted.shift - self.from) * share,
            ..wanted
        };
        let bay = if self.time >= SLIDE { wanted } else { bay };
        if tree.get::<Bay>(node) != Some(&bay) {
            tree.insert(node, bay);
            tree.redraw(node);
        }
    }
}
