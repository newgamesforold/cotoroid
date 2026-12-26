// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the planets are on the galaxy map, and the course between two of them (the rules of `galaxy_map_panel.gd`).

use std::f32::consts::TAU;

use siloxide::prelude::*;

/// How much the disc of the galaxy leans, and how flat it looks.
pub const TILT: f32 = -0.21;
pub const FLAT: f32 = 0.42;

/// The largest room of this shape in the middle of another.
#[must_use]
pub fn fitted(room: Rect, aspect: f32) -> Rect {
    let size = room.size().max(Vec2::ONE);
    let own = if size.x / size.y > aspect {
        Vec2::new(size.y * aspect, size.y)
    } else {
        Vec2::new(size.x, size.x / aspect)
    };
    Rect::from_center(room.center(), own)
}

/// Where each planet is drawn. Those that the game's own map does not place take the free places on a ring around it.
#[must_use]
pub fn places(fit: Rect, planets: &[Option<[f32; 2]>]) -> Vec<Vec2> {
    let on_map = |at: [f32; 2]| fit.min + Vec2::from(at) * fit.size();
    let mut taken: Vec<Vec2> = planets.iter().flatten().map(|at| on_map(*at)).collect();
    let free = |taken: &[Vec2]| {
        let spots = (0..24u8).map(|step| {
            let turn = TAU * f32::from(step) / 24.0;
            fit.center() + Vec2::from_angle(turn) * fit.size() * 0.45
        });
        let room = |spot: Vec2| {
            let far = taken.iter().map(|other| spot.distance(*other));
            far.fold(f32::INFINITY, f32::min)
        };
        let mut best = (fit.center(), -1.0);
        for spot in spots {
            let room = room(spot);
            if room > best.1 {
                best = (spot, room);
            }
        }
        best.0
    };
    let place = |at: &Option<[f32; 2]>| {
        at.map(on_map).unwrap_or_else(|| {
            let spot = free(&taken);
            taken.push(spot);
            spot
        })
    };
    planets.iter().map(place).collect()
}

/// How far to push each name to the side so that no two lie over each other, with `gap` between them.
#[must_use]
pub fn shifts(names: &[Rect], gap: f32) -> Vec<f32> {
    let mut shifts = vec![0.0; names.len()];
    for _ in 0..8 {
        let mut has_moved = false;
        for (i, a) in names.iter().enumerate() {
            for (j, b) in names.iter().enumerate().skip(i + 1) {
                if a.max.y <= b.min.y || b.max.y <= a.min.y {
                    continue;
                }
                let apart = (b.center().x + shifts[j]) - (a.center().x + shifts[i]);
                let missing = (a.size().x + b.size().x) * 0.5 + gap - apart.abs();
                if missing <= 0.01 {
                    continue;
                }
                let side = if apart >= 0.0 { 1.0 } else { -1.0 };
                shifts[i] -= side * missing * 0.5;
                shifts[j] += side * missing * 0.5;
                has_moved = true;
            }
        }
        if !has_moved {
            break;
        }
    }
    shifts
}

/// The line that the ship flies: bowed away from the middle of the galaxy.
#[derive(Debug, Clone)]
pub struct Course {
    points: Vec<Vec2>,
    /// How far along the line each point is.
    along: Vec<f32>,
}

impl Course {
    #[must_use]
    pub fn new(from: Vec2, to: Vec2, core: Vec2) -> Option<Self> {
        let along = to - from;
        if along.length() < 1.0 {
            return None;
        }
        let middle = (from + to) * 0.5;
        let mut side = Vec2::new(along.y, -along.x).normalize();
        if (middle - core).dot(side) < 0.0 {
            side = -side;
        }
        let bow = middle + side * along.length() * 0.2;
        let points: Vec<Vec2> = (0..=128u8)
            .map(|step| {
                let t = f32::from(step) / 128.0;
                from.lerp(bow, t).lerp(bow.lerp(to, t), t)
            })
            .collect();
        let mut along = vec![0.0];
        let mut far = 0.0;
        for pair in points.windows(2) {
            far += pair[0].distance(pair[1]);
            along.push(far);
        }
        Some(Self { points, along })
    }

    #[must_use]
    pub fn length(&self) -> f32 {
        self.along.last().copied().unwrap_or_default()
    }

    /// The point this far along the line.
    #[must_use]
    pub fn at(&self, far: f32) -> Vec2 {
        let next = self.along.iter().position(|along| *along >= far);
        match next {
            Some(0) => self.points[0],
            Some(next) => {
                let (before, after) = (self.along[next - 1], self.along[next]);
                let span = after - before;
                let share = if span > 0.0 {
                    (far - before) / span
                } else {
                    0.0
                };
                self.points[next - 1].lerp(self.points[next], share)
            }
            None => self.points.last().copied().unwrap_or_default(),
        }
    }

    /// The part of the line between two places on it.
    #[must_use]
    pub fn part(&self, from: f32, to: f32) -> Vec<Vec2> {
        let within = self.points.iter().zip(&self.along);
        let within = within.filter(|(_, along)| **along > from && **along < to);
        let mut part = vec![self.at(from)];
        part.extend(within.map(|(point, _)| *point));
        part.push(self.at(to));
        part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::new(x, y, width, height)
    }

    #[test]
    fn the_map_keeps_its_shape() {
        let wide = fitted(room(0.0, 0.0, 400.0, 100.0), 2.0);
        assert_eq!(
            (wide.min, wide.size()),
            (Vec2::new(100.0, 0.0), Vec2::new(200.0, 100.0))
        );
        let tall = fitted(room(0.0, 0.0, 100.0, 400.0), 0.5);
        assert_eq!(tall.size(), Vec2::new(100.0, 200.0));
    }

    #[test]
    fn a_planet_without_a_place_goes_where_there_is_room() {
        let fit = room(0.0, 0.0, 100.0, 100.0);
        let places = places(fit, &[Some([1.0, 0.5]), None, None]);
        assert_eq!(places[0], Vec2::new(100.0, 50.0));
        // Straight across from the first.
        assert!(places[1].distance(Vec2::new(5.0, 50.0)) < 0.01);
        assert!(places[2].distance(places[1]) > 40.0 && places[2].distance(places[0]) > 40.0);
    }

    #[test]
    fn names_make_room_for_each_other() {
        let names = [
            room(0.0, 0.0, 40.0, 10.0),
            room(20.0, 5.0, 40.0, 10.0),
            room(0.0, 50.0, 40.0, 10.0),
        ];
        let shifts = shifts(&names, 5.0);
        assert!((shifts[1] - shifts[0] - 25.0).abs() < 0.1);
        assert_eq!(shifts[2], 0.0);
    }

    #[test]
    fn the_course_bows_away_from_the_middle() {
        let (from, to) = (Vec2::ZERO, Vec2::new(100.0, 0.0));
        let course = Course::new(from, to, Vec2::new(50.0, 40.0)).expect("a course");
        assert!(course.length() > 100.0);
        assert!(course.at(course.length() * 0.5).y < -5.0);
        assert_eq!((course.at(0.0), course.at(1000.0)), (from, to));
        let part = course.part(10.0, 20.0);
        assert!(part.windows(2).all(|pair| pair[0].x < pair[1].x));
        assert!(Course::new(from, from, to).is_none());
    }
}
