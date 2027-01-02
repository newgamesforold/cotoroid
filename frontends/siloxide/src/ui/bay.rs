// SPDX-License-Identifier: GPL-3.0-or-later
//! Where things are on a page: the circles of section 4 in `specs/ui-design-language.md`, and the panels that follow them.
//!
//! Two circles cut the dark bay in the middle of a page out of the lit display. Each has its middle beyond the middle of the
//! window, as seen from the edge that it draws. Every panel beside the bay follows the same circle further out.

use std::rc::Rc;

use siloxide::canvas::{Outline, Turn};
use siloxide::prelude::*;
use siloxide::ui::{Control, Layout, Widget};

use super::kit::u;
use super::theme::{BROAD, HEIGHT, WIDTH};

/// How far the middles of the circles are beyond the middle of a window of 16:9. This and the radii are shares of the height.
const BEYOND: f32 = 0.49;
/// How much further they are for what a window is less wide than that, and for one that has little room for its letters. The bay is
/// narrower then, and the panels keep their width.
const NARROW: f32 = 0.3;
const TIGHT: f32 = 0.06;
/// Where the middle of the bay is when it has moved out of the way of a list, from the left of the page.
const AWAY: [f32; 2] = [0.335, 0.235];
/// How much further beyond the middle the circles are then: the bay is slimmer, so that both of its bars are still seen.
const SLIM: f32 = 0.07;
const MOST_BEYOND: f32 = 0.62;
/// Below this height in units there is little room: at a large size of the interface, or in a small window.
const LEAST: f32 = 44.0;
/// The curved bars along the bay.
pub const RAIL: f32 = 0.81;
/// The edge of the dark bay.
pub const EDGE: f32 = 0.8256;
/// The panels beside it.
pub const PANELS: f32 = 0.87;
/// The panels in the corners during a fight.
pub const CORNERS: f32 = 0.92;
/// The panels beside a bay that has moved out of the way of a list.
pub const CLOSE: f32 = 0.843;

/// Between two panels of a group.
pub const GAP: f32 = 0.6;
/// How much wider than high a page is at most. A screen of 21:9 is filled from edge to edge.
const WIDEST: f32 = 2.4;
/// The shape of the window, and what of it belongs to a page: no more than [`WIDEST`], in the middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub window: Vec2,
    pub left: f32,
    pub right: f32,
    /// How far the middles of the circles are beyond the middle, if not as far as on a page.
    bent: Option<f32>,
}

impl Frame {
    #[must_use]
    pub fn of(window: Vec2) -> Self {
        let width = window.x.min(window.y * WIDEST);
        let left = (window.x - width) / 2.0;
        Self {
            window,
            left,
            right: left + width,
            bent: None,
        }
    }

    /// The same with the middles of the circles somewhere else.
    #[must_use]
    pub fn with_beyond(self, beyond: f32) -> Self {
        Self {
            bent: Some(beyond),
            ..self
        }
    }

    /// Whether the letters are so large, compared to the window, that a page has to show less at a time.
    #[must_use]
    pub fn is_tight(&self) -> bool {
        self.window.y < u(LEAST)
    }

    /// From the edges of the page to its panels.
    #[must_use]
    pub fn margin(&self) -> f32 {
        u(if self.is_tight() { 1.0 } else { 1.7 })
    }

    /// Whether the page is narrower than 16:9, or the letters are large, so that the bay has little width.
    #[must_use]
    pub fn is_narrow(&self) -> bool {
        self.is_tight() || (self.right - self.left) / self.height() < 1.7
    }

    /// How far the middles of the circles are beyond the middle of the window, as a share of its height.
    #[must_use]
    pub fn beyond(&self) -> f32 {
        if let Some(bent) = self.bent {
            return bent;
        }
        let missing = (WIDTH / HEIGHT - (self.right - self.left) / self.height()).max(0.0);
        let tight = if self.is_tight() { TIGHT } else { 0.0 };
        (BEYOND + NARROW * missing + tight).min(MOST_BEYOND)
    }

    /// How far the bay moves out of the way of a list, as a share of the height. If there is little room, none of it is left.
    #[must_use]
    pub fn aside(&self) -> f32 {
        let half = (self.right - self.left) / self.height() / 2.0;
        if self.is_tight() {
            return self.gone();
        }
        let is_narrow = half < 0.85;
        AWAY[usize::from(is_narrow)] - half
    }

    /// How far it moves for a page that needs all of the room, so that none of it is left.
    #[must_use]
    pub fn gone(&self) -> f32 {
        -(self.window.x / self.height() / 2.0 + PANELS - self.beyond())
    }

    /// The same with the circles as they are while the bay is moved by a share of the height.
    #[must_use]
    pub fn moved(self, shift: f32) -> Self {
        if self.is_tight() || shift == 0.0 {
            return self;
        }
        let share = (shift / self.aside()).clamp(0.0, 1.0);
        self.with_beyond((self.beyond() + SLIM * share).min(MOST_BEYOND))
    }

    /// How wide the crescents beside the bay are in the middle, as a share of the height, while it is moved by another one. They fill
    /// the gap to the panels, which are closer to a bay that has moved aside. Wider ones would be seen through the panels.
    #[must_use]
    pub fn crescent(&self, shift: f32) -> f32 {
        let share = if self.is_tight() {
            0.0
        } else {
            (shift / self.aside()).clamp(0.0, 1.0)
        };
        PANELS + (CLOSE - PANELS) * share - EDGE
    }

    #[must_use]
    pub fn height(&self) -> f32 {
        self.window.y
    }

    #[must_use]
    pub fn middle(&self) -> Vec2 {
        self.window / 2.0
    }

    /// Where the panels of a page begin and end, under the strip at the top and over the one at the foot.
    #[must_use]
    pub fn top(&self) -> f32 {
        u(if self.is_tight() { 4.3 } else { 5.6 })
    }

    #[must_use]
    pub fn foot(&self) -> f32 {
        self.window.y - u(if self.is_tight() { 3.9 } else { 4.9 })
    }

    /// A share of the height between those two, cut into parts with gaps between them. Returns where the part begins and ends.
    #[must_use]
    pub fn part(&self, shares: &[f32], at: usize) -> [f32; 2] {
        let gap = u(GAP);
        let room = self.foot() - self.top() - gap * shares.len().saturating_sub(1) as f32;
        let all: f32 = shares.iter().sum();
        let before: f32 = shares[..at].iter().sum();
        let start = self.top() + room * before / all + gap * at as f32;
        [start, start + room * shares[at] / all]
    }

    /// Where a circle of the left side is at a height, with the bay moved by a share of the window's height.
    #[must_use]
    pub fn left_at(&self, radius: f32, shift: f32, y: f32) -> f32 {
        let high = self.height();
        let up = y - self.middle().y;
        let across = ((radius * high).powi(2) - up * up).max(0.0).sqrt();
        self.middle().x + (self.beyond() + shift) * high - across
    }

    /// The same on the right.
    #[must_use]
    pub fn right_at(&self, radius: f32, shift: f32, y: f32) -> f32 {
        let high = self.height();
        let up = y - self.middle().y;
        let across = ((radius * high).powi(2) - up * up).max(0.0).sqrt();
        self.middle().x + (shift - self.beyond()) * high + across
    }
}

/// Which edge of the bay a panel follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The panel is on the left of the bay, and its right side is curved.
    Left,
    Right,
}

type Range = Rc<dyn Fn(&Frame) -> Rect>;

/// A place on a page, for any size of the window, and the shape of what is there.
#[derive(Clone)]
pub struct Spot {
    side: Option<Side>,
    /// It is between the circles instead, and both of its sides are curved.
    is_within: bool,
    radius: f32,
    /// Whether the bay has moved aside.
    is_aside: bool,
    /// How far its curved side is from the circle, away from the middle, or into it for one between the circles.
    off: f32,
    /// Where the circles are, if not where a page has them.
    beyond: Option<f32>,
    /// Which corners are those of the whole group: top left, top right, bottom right, bottom left.
    broad: [bool; 4],
    range: Range,
}

impl std::fmt::Debug for Spot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spot")
            .field("side", &self.side)
            .field("radius", &self.radius)
            .finish_non_exhaustive()
    }
}

/// The least and the greatest of a circle's places between two heights.
fn ends(at: impl Fn(f32) -> f32, middle: f32, [top, bottom]: [f32; 2]) -> [f32; 2] {
    let nearest = middle.clamp(top, bottom);
    let places = [at(top), at(bottom), at(nearest)];
    let least = places.into_iter().fold(f32::INFINITY, f32::min);
    let most = places.into_iter().fold(f32::NEG_INFINITY, f32::max);
    [least, most]
}

impl Spot {
    /// Beside the bay. `range` says where it is from top to bottom, and its outer side. The other one follows the circle.
    pub fn beside(side: Side, range: impl Fn(&Frame) -> Rect + 'static) -> Self {
        Self {
            side: Some(side),
            is_within: false,
            radius: PANELS,
            is_aside: false,
            off: 0.0,
            beyond: None,
            broad: [false; 4],
            range: Rc::new(range),
        }
    }

    /// A box.
    pub fn straight(range: impl Fn(&Frame) -> Rect + 'static) -> Self {
        Self {
            side: None,
            ..Self::beside(Side::Left, range)
        }
    }

    /// Between the circles. `range` says where it is from top to bottom.
    pub fn within(range: impl Fn(&Frame) -> Rect + 'static) -> Self {
        Self {
            side: None,
            is_within: true,
            ..Self::beside(Side::Left, range)
        }
    }

    /// Keep this far away from the circle.
    #[must_use]
    pub fn off(self, off: f32) -> Self {
        Self { off, ..self }
    }

    /// Follow circles whose middles are somewhere else than those of a page, as a share of the height of the window.
    #[must_use]
    pub fn beyond(self, beyond: f32) -> Self {
        Self {
            beyond: Some(beyond),
            ..self
        }
    }

    fn frame(&self, window: Vec2) -> Frame {
        let frame = Frame::of(window);
        match self.beyond {
            Some(beyond) => frame.with_beyond(beyond),
            None if self.is_aside => frame.moved(frame.aside()),
            None => frame,
        }
    }

    /// Where the curve of its right side is at a height, if that is curved, and then the one of its left side.
    fn curves(&self, frame: &Frame) -> [Option<impl Fn(f32) -> f32 + use<>>; 2] {
        let (frame, radius, shift) = (*frame, self.radius, self.shift(frame));
        let side = self.curved(&frame);
        let off = if self.is_within { self.off } else { -self.off };
        let has = |own| self.is_within || side == Some(own);
        let at = move |is_left: bool| {
            move |y| {
                if is_left {
                    frame.left_at(radius, shift, y) + off
                } else {
                    frame.right_at(radius, shift, y) - off
                }
            }
        };
        [
            has(Side::Left).then(|| at(true)),
            has(Side::Right).then(|| at(false)),
        ]
    }

    /// Follow another of the circles.
    #[must_use]
    pub fn radius(self, radius: f32) -> Self {
        Self { radius, ..self }
    }

    /// Follow the bay where it is when it has moved out of the way. If none of it is left there, the side is straight.
    #[must_use]
    pub fn aside(self) -> Self {
        Self {
            is_aside: true,
            ..self
        }
    }

    /// How far the bay that it follows has moved.
    fn shift(&self, frame: &Frame) -> f32 {
        if self.is_aside { frame.aside() } else { 0.0 }
    }

    /// The side on which it follows the bay.
    fn curved(&self, frame: &Frame) -> Option<Side> {
        self.side.filter(|_| !(self.is_aside && frame.is_tight()))
    }

    /// Which corners are those of the whole group, and so rounder: top left, top right, bottom right and bottom left.
    #[must_use]
    pub fn broad(self, broad: [bool; 4]) -> Self {
        Self { broad, ..self }
    }

    /// The box around it.
    #[must_use]
    pub fn place(&self, window: Vec2) -> Rect {
        let frame = self.frame(window);
        let mut place = (self.range)(&frame);
        let range = [place.min.y, place.max.y];
        let middle = frame.middle().y;
        let [on_left, on_right] = self.curves(&frame);
        let on_left = on_left.map(|at| ends(at, middle, range));
        let on_right = on_right.map(|at| ends(at, middle, range));
        if self.is_within {
            place.min.x = on_left.map_or(place.min.x, |[least, _]| least);
            place.max.x = on_right.map_or(place.max.x, |[_, most]| most);
        } else if let Some([_, most]) = on_left {
            place.max.x = most;
        } else if let Some([least, _]) = on_right {
            place.min.x = least;
        } else if self.side == Some(Side::Right) {
            place.min.x = place.min.x.max(frame.left + frame.margin());
        }
        place
    }

    /// How much of that box is outside the shape, on the left and on the right.
    #[must_use]
    pub fn lost(&self, window: Vec2) -> [f32; 2] {
        let frame = self.frame(window);
        let place = (self.range)(&frame);
        let range = [place.min.y, place.max.y];
        let middle = frame.middle().y;
        let [on_left, on_right] = self.curves(&frame);
        let lost = |[least, most]: [f32; 2]| most - least;
        let on_left = on_left.map_or(0.0, |at| lost(ends(at, middle, range)));
        let on_right = on_right.map_or(0.0, |at| lost(ends(at, middle, range)));
        if self.is_within {
            [on_left, on_right]
        } else {
            [on_right, on_left]
        }
    }

    /// The shape of a widget that is there, for [`Element::shape`]. The side follows the circle wherever the widget is.
    pub fn outline(&self) -> impl Fn(Rect, Vec2) -> Outline + 'static {
        let spot = self.clone();
        move |place, window| {
            let frame = spot.frame(window);
            let Rect { min, max } = place;
            let round = |at: usize| {
                let broad = BROAD.min(place.size().min_element() / 2.0);
                if spot.broad[at] { broad } else { 0.0 }
            };
            let circle = spot.radius * frame.height();
            let [on_left, on_right] = spot.curves(&frame);
            // The circle that is on the left of what is within, and on the right of what is beside it.
            let (first, second, turn) = if spot.is_within {
                (on_left, on_right, Turn::Clockwise)
            } else {
                (on_right, on_left, Turn::Counterclockwise)
            };
            let left = |y| first.as_ref().map_or(min.x, |at| at(y));
            let right = |y| second.as_ref().map_or(max.x, |at| at(y));
            let top = f32::midpoint(left(min.y), right(min.y));
            let shape = Outline::new(Vec2::new(top, min.y))
                .corner(Vec2::new(right(min.y), min.y), round(1));
            let foot = Vec2::new(right(max.y), max.y);
            let shape = if second.is_some() {
                shape.arc_to(foot, circle, turn)
            } else {
                shape.corner(foot, round(2))
            };
            let shape = shape.corner(Vec2::new(left(max.y), max.y), round(3));
            let head = Vec2::new(left(min.y), min.y);
            if first.is_some() {
                shape.arc_to(head, circle, turn)
            } else {
                shape.corner(head, round(0))
            }
        }
    }

    /// Give a widget this shape.
    #[must_use]
    pub fn shape<W: Widget>(&self, element: Element<W>) -> Element<W> {
        element.shape(self.outline())
    }

    /// Something to put into a widget with this shape, so that all of it is inside. `pad` is from every side.
    pub fn inside(&self, pad: f32, content: impl Into<Child>) -> Element<Inside> {
        Element::new(Inside {
            spot: self.clone(),
            pad: Sides::all(pad),
        })
        .expand()
        .child(content)
    }

    /// A panel of this shape with something in it.
    pub fn panel(&self, style: &str, pad: f32, content: impl Into<Child>) -> Element<Panel> {
        let inside = self.inside(pad, content);
        self.shape(panel().style(style)).child(inside)
    }
}

/// Keeps what is in it within a [`Spot`].
#[derive(Debug)]
pub struct Inside {
    spot: Spot,
    pad: Sides<f32>,
}

impl Inside {
    fn margin(&self, window: Vec2, axis: Axis) -> [f32; 2] {
        let [left, right] = self.spot.lost(window);
        match axis {
            Axis::X => [self.pad.left + left, self.pad.right + right],
            Axis::Y => [self.pad.top, self.pad.bottom],
        }
    }
}

impl Widget for Inside {
    const KIND: &'static str = "Inside";
    const STYLE: &'static str = "EveryInside";
    const CONTAINER: bool = true;

    fn setup(control: &mut Control) {
        control.mouse = MouseFilter::Pass;
    }

    fn min_size(&self, layout: &mut Layout<'_>, axis: Axis) -> f32 {
        let margin = self.margin(layout.window(), axis);
        layout.largest(axis) + margin[0] + margin[1]
    }

    fn arrange(&self, layout: &mut Layout<'_>, axis: Axis) {
        let [start, end] = self.margin(layout.window(), axis);
        let room = layout.size()[axis as usize] - start - end;
        for child in layout.children().iter() {
            layout.fit(*child, axis, start, room.max(0.0));
        }
    }
}

/// Covers the window, and puts each of its children at a [`Spot`].
#[derive(Debug, Default)]
pub struct Around {
    spots: Vec<Spot>,
}

/// A page laid out around the bay. See [`Element::put`].
#[must_use]
pub fn around() -> Element<Around> {
    Element::new(Around::default())
}

/// Putting things on a page.
pub trait Put: Sized {
    /// Put something at a spot.
    #[must_use]
    fn put(self, spot: &Spot, child: impl Into<Child>) -> Self;
}

impl Put for Element<Around> {
    fn put(self, spot: &Spot, child: impl Into<Child>) -> Self {
        let spot = spot.clone();
        self.with(|around| around.spots.push(spot)).child(child)
    }
}

impl Widget for Around {
    const KIND: &'static str = "Around";
    const STYLE: &'static str = "EveryAround";
    const CONTAINER: bool = true;

    fn setup(control: &mut Control) {
        control.mouse = MouseFilter::Ignore;
    }

    fn arrange(&self, layout: &mut Layout<'_>, axis: Axis) {
        let window = layout.size();
        // While the widths are given out, the height is only known from the window.
        let window = Vec2::new(window.x, layout.window().y);
        for (child, spot) in layout.children().iter().zip(&self.spots) {
            let place = spot.place(window);
            let at = axis as usize;
            layout.set(*child, axis, place.min[at], place.size()[at].max(0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Vec2 = Vec2::new(WIDTH, HEIGHT);

    #[test]
    fn a_page_is_no_wider_than_its_shape() {
        let most = WIDEST * HEIGHT;
        let wide = Frame::of(Vec2::new(most + 200.0, HEIGHT));
        assert!((wide.right - wide.left - most).abs() < 0.01);
        assert!((wide.left - 100.0).abs() < 0.01);
        // A screen of 21:9 is filled.
        let usual = Frame::of(Vec2::new(HEIGHT * 2560.0 / 1080.0, HEIGHT));
        assert_eq!(usual.left, 0.0);
        assert_eq!(Frame::of(WINDOW).left, 0.0);
    }

    #[test]
    fn both_sides_mirror_each_other() {
        let frame = Frame::of(WINDOW);
        for y in [0.0, 200.0, 405.0, 810.0] {
            let sum = frame.left_at(PANELS, 0.0, y) + frame.right_at(PANELS, 0.0, y);
            assert!((sum - WIDTH).abs() < 0.01);
        }
        // The bay is widest in the middle.
        assert!(frame.left_at(EDGE, 0.0, 405.0) < frame.left_at(EDGE, 0.0, 100.0));
    }

    #[test]
    fn panels_keep_their_width_where_there_is_less_room() {
        let wide = Frame::of(WINDOW);
        let square = Frame::of(Vec2::new(1080.0, HEIGHT));
        let large = Frame::of(WINDOW / 1.5);
        let room = |frame: &Frame| frame.left_at(PANELS, 0.0, frame.middle().y) - frame.margin();
        assert!(
            room(&square) > 0.75 * room(&wide),
            "{} {}",
            room(&square),
            room(&wide)
        );
        assert!(
            room(&large) > 0.75 * room(&wide),
            "{} {}",
            room(&large),
            room(&wide)
        );
        // Somebody can still stand in the bay.
        for frame in [square, large] {
            let y = frame.middle().y;
            let bay = frame.right_at(EDGE, 0.0, y) - frame.left_at(EDGE, 0.0, y);
            assert!(bay > 0.4 * frame.height(), "{bay} of {}", frame.height());
        }
    }

    #[test]
    fn a_list_gets_the_whole_page_where_there_is_little_room() {
        let window = WINDOW / 1.5;
        let frame = Frame::of(window);
        assert!(frame.right_at(EDGE, frame.aside(), frame.middle().y) <= 0.0);
        let spot = Spot::beside(Side::Right, |frame| Rect {
            min: Vec2::new(0.0, 100.0),
            max: Vec2::new(frame.right - frame.margin(), 200.0),
        });
        let spot = spot.aside();
        assert_eq!(spot.place(window).min.x, frame.margin());
        assert_eq!(spot.lost(window), [0.0; 2]);
        assert!(spot.place(WINDOW).min.x > 400.0);
    }

    #[test]
    fn the_crescents_end_where_the_panels_begin() {
        let frame = Frame::of(WINDOW);
        assert!((frame.crescent(0.0) - (PANELS - EDGE)).abs() < 1e-5);
        assert!((frame.crescent(frame.aside()) - (CLOSE - EDGE)).abs() < 1e-5);
    }

    #[test]
    fn a_bay_that_moved_aside_is_whole() {
        // 16:9, and a wide one, in which the page is in the middle.
        for window in [WINDOW, Vec2::new(HEIGHT * 21.0 / 9.0, HEIGHT)] {
            let frame = Frame::of(window);
            let moved = frame.moved(frame.aside());
            let left = moved.left_at(RAIL, frame.aside(), frame.middle().y);
            assert!(left > frame.left + u(1.0), "{left}");
        }
        let frame = Frame::of(WINDOW);
        let gone = frame.moved(frame.gone());
        assert!(gone.right_at(PANELS, frame.gone(), frame.middle().y) <= 0.0);
    }

    #[test]
    fn a_panel_ends_where_the_circle_is() {
        let frame = Frame::of(WINDOW);
        let spot = Spot::beside(Side::Left, |frame| Rect {
            min: Vec2::new(20.0, 100.0),
            max: Vec2::new(0.0, frame.middle().y),
        });
        let place = spot.place(WINDOW);
        assert_eq!(place.max.x, frame.left_at(PANELS, 0.0, 100.0));
        let [none, lost] = spot.lost(WINDOW);
        assert_eq!(none, 0.0);
        let inner = frame.left_at(PANELS, 0.0, frame.middle().y);
        assert!((place.max.x - lost - inner).abs() < 0.01);
        let shape = spot.outline()(place, WINDOW);
        assert!(shape.contains(Vec2::new(place.max.x - 2.0, 101.0)));
        assert!(!shape.contains(Vec2::new(place.max.x - 2.0, frame.middle().y - 1.0)));
    }

    #[test]
    fn what_is_between_the_circles_follows_both() {
        let range = |frame: &Frame| Rect {
            min: Vec2::new(0.0, frame.height() - 100.0),
            max: Vec2::new(0.0, frame.height() - 20.0),
        };
        let spot = Spot::within(range).radius(CORNERS).off(6.0);
        let (place, frame) = (spot.place(WINDOW), Frame::of(WINDOW));
        assert_eq!(place.min.x, frame.left_at(CORNERS, 0.0, 710.0) + 6.0);
        assert!((place.min.x + place.max.x - WIDTH).abs() < 0.01);
        let [left, right] = spot.lost(WINDOW);
        assert!(left > 10.0 && (left - right).abs() < 0.01);
        let shape = spot.outline()(place, WINDOW);
        assert!(shape.contains(Vec2::new(place.min.x + 2.0, 711.0)));
        assert!(!shape.contains(Vec2::new(place.min.x + 2.0, 789.0)));
        // Moved circles leave more or less room.
        let spot = spot.beyond(0.5);
        assert!(spot.place(WINDOW).size().x < place.size().x);
    }

    #[test]
    fn parts_fill_the_page_from_top_to_foot() {
        let frame = Frame::of(WINDOW);
        let shares = [1.0, 2.0, 1.0];
        assert_eq!(frame.part(&shares, 0)[0], frame.top());
        assert!((frame.part(&shares, 2)[1] - frame.foot()).abs() < 0.01);
        assert!((frame.part(&shares, 1)[0] - frame.part(&shares, 0)[1] - u(GAP)).abs() < 0.01);
    }
}
