// SPDX-License-Identifier: GPL-3.0-or-later
//! What makes people of the bodies in the scene: lips that move, heads that turn, and hands that meet.

mod heads;
mod lips;
mod scenes;

use siloxide::prelude::*;

use crate::play::Play;
use heads::Heads;
use lips::Lips;
use scenes::Scenes;

pub use heads::{Covering, body_aim};
pub use scenes::OnStage;

/// The behaviour that adds to what the area has put into the scene in this frame, before the models move.
#[derive(Debug, Default)]
struct People {
    lips: Lips,
    heads: Heads,
    scenes: Scenes,
    /// Which game and which of its modules this is.
    serial: Option<(u64, u64)>,
}

/// Bring the people of the game that is being played to life.
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<(), BoxError> {
    let node = tree.spawn(parent, "people");
    tree.attach(node, People::default());
    Ok(())
}

impl Behavior for People {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        tree.with_resource::<Play, _>(|play, tree| {
            let serial = Some((play.game, play.stepper.module_serial()));
            let is_new = self.serial != serial;
            if is_new {
                self.serial = serial;
                self.scenes.begin(tree, play);
                self.heads.begin(tree);
            }
            // The clips of scenes are below those of lips.
            self.scenes.update(tree, node, play);
            if is_new {
                self.lips.begin(tree, play);
            } else {
                self.lips.update(tree, play, delta);
            }
            self.heads.update(tree, play);
        });
    }
}
