// SPDX-License-Identifier: GPL-3.0-or-later
//! What makes people of the bodies in the scene: lips that move, heads that turn, and hands that meet.

mod heads;
pub mod lips;
mod scenes;

use siloxide::prelude::*;

use crate::area::View;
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

/// A resource of the tree: how far the clips are that the scenes of a module need. The area waits for them, so that no scene begins
/// without its actors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rehearsal {
    /// Which game and which of its modules it is for.
    serial: Option<(u64, u64)>,
    left: usize,
}

/// How many clips a module still waits for. While nobody has looked what it needs, that is one.
#[must_use]
pub fn rehearses(tree: &Tree, serial: Option<(u64, u64)>) -> usize {
    match tree.resource::<Rehearsal>() {
        Some(own) if own.serial != serial => 1,
        Some(own) => own.left,
        None => 0,
    }
}

/// Bring the people of the game that is being played to life.
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<(), BoxError> {
    tree.insert_resource(Rehearsal::default());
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
            let rehearsal = Rehearsal {
                serial,
                left: self.scenes.waiting(),
            };
            if tree.resource::<Rehearsal>() != Some(&rehearsal) {
                tree.insert_resource(rehearsal);
            }
            // The clips of scenes are below those of lips.
            // While the last picture of a scene stands, everyone stays as it had them.
            let lingers = tree.resource::<View>().is_some_and(|view| view.lingers);
            if !lingers {
                self.scenes.update(tree, node, play);
            }
            if is_new {
                self.lips.begin(tree, play);
            } else {
                self.lips.update(tree, play, delta);
            }
            if !lingers {
                self.heads.update(tree, play);
            }
        });
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        tree.remove_resource::<Rehearsal>();
    }
}
