// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame counter in the top right corner (`settings_fps.gd`). It is over everything, the menus too, so that it can be
//! read while a setting is changed.

use siloxide::prelude::*;

use crate::settings::is_on;
use crate::ui::kit::Ink;
use crate::ui::theme::SIZE;

/// How often the figures change, in seconds.
const REFRESH: f32 = 0.25;
/// Above the pages, the pictures that cover the world, and the rest of the program.
const LAYER: i32 = 1000;

/// What the counter says. A resource of the tree.
#[derive(Debug, Clone, Default)]
struct Rate(String);

/// Counts the frames of the last moment.
#[derive(Debug, Default)]
struct Counter {
    frames: u32,
    seconds: f32,
}

impl Behavior for Counter {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        self.frames += 1;
        self.seconds += delta;
        if self.seconds >= REFRESH {
            let fps = (self.frames as f32 / self.seconds).round().max(1.0);
            tree.insert_resource(Rate(format!("{fps} FPS  {:.1} ms", 1000.0 / fps)));
            *self = Self::default();
        }
    }
}

/// Show the counter for as long as the program runs, while the settings ask for it.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    let words = follow(
        |tree| {
            let is_shown = is_on(tree, "graphics.show_fps");
            let rate = tree.resource::<Rate>().filter(|_| is_shown);
            rate.map(|rate| rate.0.clone())
        },
        |_, rate| {
            let Some(rate) = rate else {
                return Child::from(plain().untouchable());
            };
            label(rate)
                .style("HudSmall")
                .ink(Color::rgb(191, 255, 191))
                .name("fps")
                .untouchable()
                .into()
        },
    )
    .untouchable()
    .place(Place::TopRight, SIZE * 0.3);
    let all = plain().fill().untouchable().layer(LAYER).child(words);
    let node = tree.add(parent, all);
    tree.attach(node, Counter::default());
}
