// SPDX-License-Identifier: GPL-3.0-or-later
//! Who is in the scene, and where: for everything that adds to what [`Area`](super::Area) shows, such as effects, faces and
//! the sounds of steps.

use std::sync::Arc;

use cotoroid_protocol::EntityId;
use siloxide::prelude::*;

use super::actors::bone;
use super::models::AreaModel;

/// A model in the scene.
#[derive(Debug, Clone)]
pub struct Part {
    pub node: NodeId,
    pub model: Arc<AreaModel>,
}

impl Part {
    /// One of its bones, whichever case the name is written in.
    pub fn bone(&self, tree: &mut Tree, name: &str) -> Option<NodeId> {
        bone(tree, self.node, &self.model, name)
    }

    /// How the model itself writes the name of one of its bones, if it has that one.
    #[must_use]
    pub fn bone_name(&self, name: &str) -> Option<String> {
        let mut bones = self.model.model.model.nodes.iter();
        let bone = bones.find(|bone| bone.name.eq_ignore_ascii_case(name))?;
        Some(bone.name.clone())
    }
}

/// Every mesh at and below a node, but for what is at and below the nodes that are left out.
#[must_use]
pub fn meshes(tree: &Tree, node: NodeId, left_out: &[NodeId]) -> Vec<NodeId> {
    let mut found = Vec::new();
    let mut left = vec![node];
    while let Some(node) = left.pop() {
        if left_out.contains(&node) {
            continue;
        }
        if tree.get::<Mesh3d>(node).is_some() {
            found.push(node);
        }
        left.extend_from_slice(tree.children(node));
    }
    found
}

/// An entity in the scene.
#[derive(Debug, Clone)]
pub struct Member {
    /// `None` once the core has no such entity any more.
    pub id: Option<EntityId>,
    /// Where it stands. Its body is below.
    pub holder: NodeId,
    /// `None` until its model is there.
    pub body: Option<Part>,
    pub head: Option<Part>,
    /// What it holds, the right hand first.
    pub hands: [Option<Part>; 2],
    /// The name of the clip that the body plays.
    pub clip: Option<String>,
}

/// A room of the area.
#[derive(Debug, Clone)]
pub struct Place {
    pub name: String,
    pub at: Vec3,
    /// `None` until its model is there.
    pub model: Option<Part>,
}

/// A resource of the tree with everyone who is in the scene. It is brought up to date once a frame, after the game has moved on.
#[derive(Debug, Clone)]
pub struct Cast {
    /// Everything that belongs to the present module is below this. It goes when another one is entered.
    pub stage: NodeId,
    pub camera: NodeId,
    /// The node with the [`Screen3d`].
    pub screen: NodeId,
    /// Which game and which of its modules this is. When it changes, all nodes of the last one are gone.
    pub serial: Option<(u64, u64)>,
    /// By their index in the stepper.
    pub members: Vec<Member>,
    pub rooms: Vec<Place>,
}

impl Cast {
    #[must_use]
    pub fn find(&self, id: EntityId) -> Option<&Member> {
        self.members.iter().find(|member| member.id == Some(id))
    }
}
