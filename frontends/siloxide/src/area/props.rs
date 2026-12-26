// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts any model of the asset cache into the scene, with its lamps and emitters: for effects, and for whatever else is not an
//! entity of the core.
//!
//! ```ignore
//! match props::put(tree, cast.stage, "v_boom", Transform::at(place), &How::default()) {
//!     Put::Wait => {}        // Ask again in the next frame.
//!     Put::Never => {}       // The cache has no such model.
//!     Put::Here(part) => {}  // It is `part.node` from now on. Free that when it is over.
//! }
//! ```

use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::world::{LampKind, Rig};

use super::cast::Part;
use super::light::{self, THINGS};
use super::models::{Asked, Models};
use super::sprites;

/// How a model is put into the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct How {
    /// Which lamps and views see it: see [`BAKED`](super::light::BAKED) and [`THINGS`].
    pub layers: u32,
    pub emitters: bool,
    pub lamps: bool,
}

impl Default for How {
    fn default() -> Self {
        Self {
            layers: THINGS,
            emitters: true,
            lamps: true,
        }
    }
}

/// What putting a model into the scene gives.
#[derive(Debug, Clone)]
pub enum Put {
    /// It is still being read. Ask again in the next frame.
    Wait,
    Here(Part),
    /// There is none.
    Never,
}

/// Begin to read a model, so that it is there when it is needed.
pub fn preload(tree: &mut Tree, name: &str) {
    tree.with_resource(|models: &mut Models, tree| _ = models.ask(tree, name));
}

/// Put a model below a node. It goes with that node, or when `Part::node` is freed.
///
/// It cannot be called from what [`Area`](super::Area) itself does in a frame, but from every other behaviour.
pub fn put(tree: &mut Tree, parent: NodeId, name: &str, place: Transform, how: &How) -> Put {
    let asked = tree.with_resource(|models: &mut Models, tree| models.ask(tree, name));
    let model = match asked {
        None | Some(Asked::Never) => return Put::Never,
        Some(Asked::Wait) => return Put::Wait,
        Some(Asked::Here(model)) => model,
    };
    let node = model.spawn(tree, parent, place);
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        rig.whole.layers = Some(how.layers);
    }
    if how.lamps {
        light::put_up(tree, node, &model, LampKind::Effect);
    }
    if how.emitters {
        sprites::attach(tree, node, &model, how.layers);
    }
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        sprites::play_rest(rig, &model);
    }
    Put::Here(Part { node, model })
}
