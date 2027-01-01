// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the parts of the interface over the world are: the party at the bottom left, what is at hand at the bottom right, the plan
//! and the actions between them. All of them follow the circles of section 4 in `specs/ui-design-language.md`.

use siloxide::canvas::Sides;
use siloxide::prelude::*;

use super::bar::SLOTS;
use crate::ui::bay::{CORNERS, Frame, Side, Spot};
use crate::ui::kit::u;

/// Between two panels.
const GAP: f32 = 0.6;
/// The most that a slot, and the part of the party that is one person, are wide.
const SLOT: f32 = 3.07;
const MEMBER: f32 = 7.4;
const CAPSULE: f32 = 4.5;
/// How many people there are at most, and for how many kinds of things there is room.
const PEOPLE: usize = 3;
const KINDS: usize = 4;

/// How large the parts are in a window. The letters keep their size, so that everything else gives way where there is little room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub window: Vec2,
    /// Whether there is so little that only what matters most is shown.
    pub is_tight: bool,
    /// From the edge of the page to the panels.
    pub margin: f32,
    /// Between the edge of a panel and what is in it.
    pub pad: f32,
    /// Where the panels begin and end.
    pub top: f32,
    pub foot: f32,
    /// Where the actions begin, below the plan.
    pub actions: f32,
    pub slot: Vec2,
    pub between: f32,
    /// How wide the part of one person is.
    pub member: f32,
    pub capsule: f32,
}

impl Room {
    #[must_use]
    pub fn of(window: Vec2) -> Self {
        let frame = Frame::of(window);
        let (wide, high) = (frame.right - frame.left, frame.height());
        let is_tight = frame.is_tight();
        let is_narrow = wide < u(80.0);
        let between = u(if is_narrow { 0.24 } else { 0.38 });
        let slot = (wide * 0.42 / SLOTS as f32 - between).clamp(u(1.8), u(SLOT));
        let slot = Vec2::new(slot, slot * 1.34);
        let (margin, pad) = if is_narrow { (0.6, 0.6) } else { (1.1, 0.75) };
        let foot = high - u(margin);
        let actions = foot - slot.y - u(1.0);
        let top = actions - u(GAP * 0.8) - u(if is_tight { 3.4 } else { 4.1 });
        let mut room = Self {
            window,
            is_tight: is_tight || is_narrow,
            margin: frame.left + u(margin),
            pad: u(pad),
            top,
            foot,
            actions,
            slot,
            between,
            member: 0.0,
            capsule: 0.0,
        };
        let frame = frame.with_beyond(room.beyond());
        let inner = frame.left_at(CORNERS, 0.0, top) - room.margin - 2.0 * room.pad;
        room.capsule = (inner / KINDS as f32 - between).min(u(CAPSULE));
        room
    }

    /// The same for a party of so many. A smaller one has more room for each.
    #[must_use]
    pub fn of_party(self, count: usize) -> Self {
        let member = self.inner() / count.clamp(1, PEOPLE) as f32;
        Self {
            member: member.min(u(MEMBER)),
            ..self
        }
    }

    /// How far the middles of the circles are beyond that of the window, so that all actions have their room between them.
    fn beyond(&self) -> f32 {
        let high = self.window.y;
        // The panel is narrowest at its foot, but the slots end over that.
        let up = self.foot - u(0.5) - high / 2.0;
        let reach = ((CORNERS * high).powi(2) - up * up).max(0.0).sqrt();
        let count = SLOTS as f32;
        let need = (self.slot.x * count + self.between * (count - 1.0)) / 2.0;
        ((reach - need - u(GAP + 0.4)) / high).max(0.2)
    }

    /// The panel of so many people.
    #[must_use]
    pub fn party(self, count: usize) -> Spot {
        let free = self.inner() - count as f32 * self.member;
        spot(Spot::beside(Side::Left, move |_| Rect {
            min: Vec2::new(self.margin, self.top),
            max: Vec2::new(0.0, self.foot),
        }))
        .off(free)
        .broad([true, false, false, true])
    }

    /// Over the panel of the party.
    #[must_use]
    pub fn over_party(self) -> Spot {
        Spot::straight(move |_| Rect {
            min: Vec2::new(self.margin + self.pad, self.top - u(3.9)),
            max: Vec2::new(
                self.margin + self.pad + self.member * PEOPLE as f32,
                self.top - u(0.4),
            ),
        })
    }

    /// The panel of so many kinds of things.
    #[must_use]
    pub fn things(self, count: usize) -> Spot {
        let wide = count as f32 * (self.capsule + self.between) - self.between;
        let right = self.window.x - self.margin;
        spot(Spot::beside(Side::Right, move |_| Rect {
            min: Vec2::new(0.0, self.top),
            max: Vec2::new(right, self.foot),
        }))
        .off((self.inner() - wide).max(0.0))
        .broad([false, true, true, false])
    }

    /// How much room there is in a panel in a corner at its narrowest place.
    #[must_use]
    pub fn inner(&self) -> f32 {
        let frame = Frame::of(self.window).with_beyond(self.beyond());
        frame.left_at(CORNERS, 0.0, self.top) - self.margin - 2.0 * self.pad
    }

    #[must_use]
    pub fn plan(self) -> Spot {
        let foot = self.actions - u(GAP * 0.8);
        self.between_them(self.top, foot)
    }

    #[must_use]
    pub fn actions(self) -> Spot {
        self.between_them(self.actions, self.foot)
    }

    fn between_them(self, top: f32, foot: f32) -> Spot {
        spot(Spot::within(move |_| Rect {
            min: Vec2::new(0.0, top),
            max: Vec2::new(0.0, foot),
        }))
        .off(u(GAP))
    }

    /// How wide the panel about the target is, at the top in the middle.
    #[must_use]
    pub fn target(&self) -> f32 {
        let frame = Frame::of(self.window);
        ((frame.right - frame.left) * 0.325).clamp(u(23.0), u(31.2))
    }
}

/// Follows the circles where they are over the world.
fn spot(spot: Spot) -> Spot {
    spot.radius(CORNERS)
        .beyond(|frame| Room::of(frame.window).beyond())
}

/// Something with this much room on its left and right.
pub fn beside(pad: f32, content: impl Into<Child>) -> Element<Margin> {
    margin(0.0)
        .with(|margin| margin.0 = Sides::symmetric(pad, 0.0))
        .mouse(MouseFilter::Ignore)
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{HEIGHT, WIDTH};

    /// The usual window, a square one, a very wide one, and the first two with large letters.
    const WINDOWS: [Vec2; 5] = [
        Vec2::new(WIDTH, HEIGHT),
        Vec2::new(HEIGHT * 4.0 / 3.0, HEIGHT),
        Vec2::new(HEIGHT * 21.0 / 9.0, HEIGHT),
        Vec2::new(WIDTH / 1.5, HEIGHT / 1.5),
        Vec2::new(HEIGHT * 4.0 / 4.5, HEIGHT / 1.5),
    ];

    #[test]
    fn everybody_and_everything_has_room_in_every_window() {
        for window in WINDOWS {
            let room = Room::of(window).of_party(PEOPLE);
            assert!(room.member > u(2.5), "{window}: {}", room.member);
            assert!(room.capsule > u(1.7), "{window}: {}", room.capsule);
            let slots = room.slot.x * SLOTS as f32 + room.between * (SLOTS - 1) as f32;
            let place = room.actions().place(window);
            let [left, right] = room.actions().lost(window);
            assert!(place.size().x - left - right > slots - 1.0, "{window}");
        }
    }

    #[test]
    fn the_panels_do_not_meet() {
        for window in WINDOWS {
            let room = Room::of(window).of_party(PEOPLE);
            let (party, things) = (room.party(PEOPLE), room.things(KINDS));
            for middle in [room.plan(), room.actions()] {
                let shape = middle.outline()(middle.place(window), window);
                for side in [&party, &things] {
                    let other = side.outline()(side.place(window), window);
                    let points = other.points(1.0);
                    assert!(!points.iter().any(|point| shape.contains(*point)));
                }
            }
            assert!(party.place(window).min.x >= 0.0);
            assert!(things.place(window).max.x <= window.x);
        }
    }

    #[test]
    fn a_smaller_party_has_a_smaller_panel() {
        let wide = |count| {
            let room = Room::of(WINDOWS[0]).of_party(count);
            room.party(count).place(WINDOWS[0]).size().x
        };
        assert!(wide(3) > wide(2) && wide(2) > wide(1));
    }
}
