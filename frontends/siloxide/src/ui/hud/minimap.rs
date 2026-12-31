// SPDX-License-Identifier: GPL-3.0-or-later
//! The small map in the corner (`mini_map.gd`). The leader is in its middle.

use siloxide::prelude::*;

use super::fight::Fight;
use crate::play::Play;
use crate::ui::chart::Chart;
use crate::ui::choices::Choices;
use crate::ui::theme::{COLORS, SIZE, draw_box};

const SIDE: f32 = 10.0 * SIZE;
/// How far below the top it is.
pub const DROP: f32 = 0.6 * SIZE;
/// How much of the map is seen at first, in its units.
const SEEN: f32 = 120.0;
/// And the least and the most, in parts of it.
const LIMITS: [f32; 2] = [0.12, 0.6];
const STEP: f32 = 0.85;
const RIM: f32 = SIZE * 0.2;

/// How much of the map is seen. A resource of the tree.
#[derive(Debug, Default)]
struct Zoom(Option<f32>);

fn zoomed(seen: f32, is_closer: bool) -> f32 {
    let next = if is_closer { seen * STEP } else { seen / STEP };
    next.clamp(LIMITS[0], LIMITS[1])
}

pub fn small_map() -> Element<Follow> {
    follow(
        |tree| {
            let is_wanted = tree
                .resource::<Choices>()
                .is_none_or(|choices| choices.shows_small_map);
            let is_played = tree
                .resource::<Fight>()
                .is_some_and(|fight| fight.is_played && fight.presence < 1.0);
            let play = tree.resource::<Play>()?;
            if !is_wanted || !is_played || play.stepper.map_disabled() {
                return None;
            }
            tree.resource::<Chart>()?.state()
        },
        |tree, state| {
            let view = state.and_then(|_| {
                let (chart, play) = (tree.resource::<Chart>()?, tree.resource::<Play>()?);
                chart.view(chart.marks(play, 0.6, None))
            });
            let Some(view) = view else {
                return Child::from(plain().untouchable());
            };
            margin(RIM)
                .min_size(SIDE, SIDE)
                .untouchable()
                .name("small map")
                .draw(|_, _, painter| {
                    let room = painter.rect();
                    draw_box(painter.canvas, room, SIZE, COLORS.hud, COLORS.line);
                })
                .child(view.fixed(Vec2::ZERO, 1.0).expand().behavior(Center))
                .into()
        },
    )
    .untouchable()
    .name("small map place")
}

/// Keeps the leader in the middle.
#[derive(Debug)]
struct Center;

impl Behavior for Center {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let seen = tree.resource::<Zoom>().and_then(|zoom| zoom.0);
        let found = || {
            let (chart, play) = (tree.resource::<Chart>()?, tree.resource::<Play>()?);
            let domain = chart.domain()?;
            let seen = seen.unwrap_or(SEEN / domain.x);
            Some((
                chart.leader(play)?,
                (SIDE - 2.0 * RIM) / (seen * domain.x),
                chart.marks(play, 0.6, None),
            ))
        };
        let Some((at, zoom, marks)) = found() else {
            return;
        };
        let Some(map) = tree.get::<MapView>(node) else {
            return;
        };
        if map.center == at && map.zoom == zoom && map.marks == marks {
            return;
        }
        if let Some(map) = tree.get_mut::<MapView>(node) {
            (map.center, map.zoom, map.marks) = (at, zoom, marks);
        }
        tree.redraw(node);
    }
}

/// Where it is in the window.
#[must_use]
pub fn place(room: Vec2) -> Rect {
    let min = Vec2::new(room.x - SIDE - SIZE * 0.6, DROP);
    Rect {
        min,
        max: min + Vec2::splat(SIDE),
    }
}

/// Look closer, or at more, if the mouse is on the small map.
pub fn turn_wheel(tree: &mut Tree, at: Vec2, is_closer: bool) -> bool {
    let is_there = tree
        .resource::<Fight>()
        .is_some_and(|fight| fight.is_played && fight.presence < 0.5)
        && tree
            .resource::<Choices>()
            .is_none_or(|choices| choices.shows_small_map);
    let domain = tree.resource::<Chart>().and_then(Chart::domain);
    let Some(domain) = domain.filter(|_| is_there && place(tree.ui_size()).contains(at)) else {
        return false;
    };
    let seen = tree.resource::<Zoom>().and_then(|zoom| zoom.0);
    let next = zoomed(seen.unwrap_or(SEEN / domain.x), is_closer);
    tree.insert_resource(Zoom(Some(next)));
    true
}

#[cfg(test)]
mod tests {
    use super::zoomed;

    #[test]
    fn one_can_look_closer_within_limits() {
        let first = 120.0 / 440.0;
        assert!((zoomed(first, true) - first * 0.85).abs() < 1e-6);
        assert!((zoomed(0.13, true) - 0.12).abs() < 1e-6);
        assert!((zoomed(0.55, false) - 0.6).abs() < 1e-6);
    }
}
