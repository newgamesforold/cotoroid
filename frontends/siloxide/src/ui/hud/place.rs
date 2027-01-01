// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the parts of the interface over the world are: the party at the bottom left, what is at hand at the bottom right, the plan
//! and the actions between them. All of them follow the circles of section 4 in `specs/ui-design-language.md`.

use siloxide::canvas::Sides;
use siloxide::prelude::*;

use super::bar::SLOTS;
use super::fight::Fight;
use crate::ui::bay::{CORNERS, Frame, Side, Spot};
use crate::ui::kit::u;

/// Between two panels.
const GAP: f32 = 0.6;
/// The most that a slot is wide, and that is between two of them in a window that is wide enough.
const SLOT: f32 = 3.07;
const APART: f32 = 1.5;
/// How much of the page the part of one person takes, and the most that it is wide.
const MEMBER: f32 = 0.077;
const MOST_MEMBER: f32 = 9.0;
/// How many people there are at most, and how many kinds of things there usually are.
const PEOPLE: usize = 3;
const KINDS: usize = 4;
/// Where the edges of the picture are while the display has closed in, at the sides of the window and in its middle, from the top in
/// shares of its height.
const ABOVE: [f32; 2] = [0.333, 0.1956];
const BELOW: [f32; 2] = [0.6844, 0.7911];
/// How far down the panel about the target goes where its figures take two lines.
const TALL_TARGET: f32 = 9.8;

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
    /// How far the middles of the circles are beyond that of the window.
    beyond: f32,
}

impl Room {
    /// For a full party with the usual things at hand.
    #[must_use]
    pub fn of(window: Vec2) -> Self {
        Self::holding(window, PEOPLE, KINDS)
    }

    /// For the party and the things that there are now.
    #[must_use]
    pub fn now(tree: &Tree) -> Self {
        let [people, kinds] = tree
            .resource::<Fight>()
            .map_or([PEOPLE, KINDS], |fight| [fight.rows.len(), fight.at_hand()]);
        Self::holding(tree.ui_size(), people, kinds)
    }

    /// For so many people and so many kinds of things. The two panels in the corners are as wide as each other, and no wider than
    /// what is in them needs. The plan and the actions have what is between them, with the same gap on both sides.
    #[must_use]
    pub fn holding(window: Vec2, people: usize, kinds: usize) -> Self {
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
            beyond: 0.0,
        };
        let people = people.clamp(1, PEOPLE) as f32;
        let most = (wide * MEMBER).min(u(MOST_MEMBER));
        let kinds = kinds.max(1) as f32;
        let things = kinds * (slot.x + u(APART)) - u(APART);
        room.beyond = room.bent((people * most).max(things));
        room.member = (room.inner() / people).min(most);
        room
    }

    /// Where the circles have to be for so much room in the panels in the corners. All the actions have their room between them
    /// first.
    fn bent(&self, inner: f32) -> f32 {
        let high = self.window.y;
        let reach = |y: f32| {
            let up = y - high / 2.0;
            ((CORNERS * high).powi(2) - up * up).max(0.0).sqrt()
        };
        let count = SLOTS as f32;
        let need = (self.slot.x * count + self.between * (count - 1.0)) / 2.0;
        // The panel is narrowest at its foot, but the slots end over that.
        let most = reach(self.foot - u(0.5)) - need - u(GAP + 0.4);
        let wanted = self.margin + 2.0 * self.pad + inner - self.window.x / 2.0 + reach(self.top);
        wanted.min(most.max(0.2 * high)) / high
    }

    /// The panel of the party.
    #[must_use]
    pub fn party(self) -> Spot {
        self.spot(Spot::beside(Side::Left, move |_| Rect {
            min: Vec2::new(self.margin, self.top),
            max: Vec2::new(0.0, self.foot),
        }))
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

    /// The panel of what is at hand.
    #[must_use]
    pub fn things(self) -> Spot {
        let right = self.window.x - self.margin;
        self.spot(Spot::beside(Side::Right, move |_| Rect {
            min: Vec2::new(0.0, self.top),
            max: Vec2::new(right, self.foot),
        }))
        .broad([false, true, true, false])
    }

    /// How much room there is in a panel in a corner at its narrowest place.
    #[must_use]
    pub fn inner(&self) -> f32 {
        let frame = Frame::of(self.window).with_beyond(self.beyond);
        frame.left_at(CORNERS, 0.0, self.top) - self.margin - 2.0 * self.pad
    }

    /// How much is between two of so many things of this width, if they are spread over so much room.
    #[must_use]
    pub fn spread(&self, room: f32, count: usize, wide: f32) -> f32 {
        let gaps = count.saturating_sub(1).max(1) as f32;
        ((room - wide * count as f32) / gaps).clamp(self.between, u(APART))
    }

    /// The same between two actions.
    #[must_use]
    pub fn between_actions(&self) -> f32 {
        let spot = self.actions();
        let [left, right] = spot.lost(self.window);
        let wide = spot.place(self.window).size().x - left - right - 2.0 * self.pad;
        self.spread(wide * 0.9, SLOTS, self.slot.x)
    }

    /// The upper and the lower edge of the picture while the display has closed in, as [`lens`](crate::ui::backdrop::lens) has them.
    /// With large letters the panels take more of the height, and the display goes as far as they do.
    #[must_use]
    pub fn view(&self) -> [[f32; 2]; 2] {
        let high = self.window.y;
        let over = if self.is_tight {
            (u(TALL_TARGET) / high - ABOVE[1]).max(0.0)
        } else {
            0.0
        };
        let under = (BELOW[1] - (self.top - u(0.4)) / high).max(0.0);
        // The edges get flatter, so that enough is left at the sides.
        let above = [ABOVE[0] + over * 0.5, ABOVE[1] + over];
        [above, [BELOW[0] - under * 0.5, BELOW[1] - under]]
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
        self.spot(Spot::within(move |_| Rect {
            min: Vec2::new(0.0, top),
            max: Vec2::new(0.0, foot),
        }))
        .off(u(GAP))
    }

    /// Have something follow the circles.
    fn spot(self, spot: Spot) -> Spot {
        spot.radius(CORNERS).beyond(self.beyond)
    }

    /// How wide the panel about the target is, at the top in the middle.
    #[must_use]
    pub fn target(&self) -> f32 {
        let frame = Frame::of(self.window);
        ((frame.right - frame.left) * 0.325).clamp(u(23.0), u(31.2))
    }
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
            let room = Room::of(window);
            assert!(room.member > u(2.5), "{window}: {}", room.member);
            let each = room.inner() / KINDS as f32 - room.between;
            assert!(each > u(1.7), "{window}: {each}");
            let slots = room.slot.x * SLOTS as f32 + room.between_actions() * (SLOTS - 1) as f32;
            let place = room.actions().place(window);
            let [left, right] = room.actions().lost(window);
            assert!(place.size().x - left - right > slots - 1.0, "{window}");
        }
    }

    #[test]
    fn the_gaps_beside_the_actions_are_the_same_for_every_party() {
        for window in WINDOWS {
            for (people, kinds) in [(3, 4), (1, 1), (2, 5), (3, 0)] {
                let room = Room::holding(window, people, kinds);
                let (party, things) = (room.party().place(window), room.things().place(window));
                for middle in [room.plan(), room.actions()] {
                    let shape = middle.outline()(middle.place(window), window);
                    for side in [room.party(), room.things()] {
                        let other = side.outline()(side.place(window), window);
                        let points = other.points(1.0);
                        assert!(!points.iter().any(|point| shape.contains(*point)));
                    }
                }
                let left = party.min.x - Frame::of(window).left;
                let right = Frame::of(window).right - things.max.x;
                assert!((left - right).abs() < 0.1 && left >= 0.0);
                assert!((party.size().x - things.size().x).abs() < 0.1);
                assert!(party.max.x < things.min.x);
            }
        }
    }

    #[test]
    fn a_smaller_party_has_a_smaller_panel() {
        let wide = |count| {
            let room = Room::holding(WINDOWS[0], count, 1);
            room.party().place(WINDOWS[0]).size().x
        };
        assert!(wide(3) > wide(2) && wide(2) > wide(1));
    }

    #[test]
    fn the_display_goes_as_far_as_the_panels() {
        for window in WINDOWS {
            let room = Room::of(window);
            let [above, below] = room.view();
            assert!(below[1] * window.y < room.top, "{window}");
            assert!(above[0] < below[0] - 0.2, "{window}");
        }
    }
}
