// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera of conversations and cutscenes, which the content directs.

use std::collections::BTreeSet;

use cotoroid_frontend::camera::{ANIMATED_FOV_DEG, ContentShot, Pose, resolve_shot, static_pose};
use cotoroid_frontend::dialog_camera::{
    Anchor, DialogCamera, G, frontend_to_game, game_to_frontend,
};
use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CameraOwner, ConversationId, DialogueKind, EntityId, Position};
use glam::{Affine3A, Quat};
use siloxide::asset::{ModelNode, Ray, Transform};
use siloxide::prelude::*;
use siloxide::render::{Camera, Projection};
use siloxide::world::{Pick, Rig};

use super::Area;
use super::models::{Asked, Models};
use crate::play::{Play, metres};

/// How near the camera shows things while the content has it. A camera that was placed in an area can stand inside a
/// console or a wall, and nearer than this the rim of that would hide the face it looks at.
const NEAR: f32 = 0.25;
/// From the axes of a camera's hook, as the converter leaves them, to those of a camera that looks along -Z.
const HOOK_TURN: f32 = -std::f32::consts::FRAC_PI_2;

/// What the camera of conversations remembers.
#[derive(Debug, Default)]
pub struct Director {
    dialog: DialogCamera,
    /// The model whose clips move the camera, by its name.
    rail: Option<(String, NodeId)>,
    /// The shot that has been held back for a frame.
    waited: Option<u64>,
}

/// What the content wants to be shown, while it has the camera.
fn wanted(stepper: &Stepper) -> Option<ContentShot> {
    if stepper.control().camera != CameraOwner::Content {
        return None;
    }
    let cameras = stepper
        .module_view()
        .map_or(&[][..], |module| &module.cameras[..]);
    Some(resolve_shot(&stepper.camera_shot()?.shot, cameras))
}

/// Whether the camera follows a clip, which shows people the way its author wants.
#[must_use]
pub fn is_animated(stepper: &Stepper) -> bool {
    matches!(wanted(stepper), Some(ContentShot::Animated { .. }))
}

/// Whether the picture has the bars of a cutscene.
#[must_use]
pub fn is_letterboxed(stepper: &Stepper) -> bool {
    stepper.control().camera == CameraOwner::Content
        && stepper
            .dialogue()
            .is_some_and(|dialogue| dialogue.kind == DialogueKind::Cinematic)
}

fn to_core(place: G) -> Position {
    let millimetres = |value: f64| (value * 1000.0).round().clamp(-1.0e9, 1.0e9) as i64;
    Position::new(
        millimetres(place[0]),
        millimetres(place[1]),
        millimetres(place[2]),
    )
}

impl Director {
    /// Let go of what belonged to the last area.
    pub fn leave_area(&mut self) {
        *self = Self::default();
    }

    /// Where the camera is now, if the content has it. `None` if the player has it.
    pub fn camera(
        &mut self,
        tree: &mut Tree,
        (area, models): (&Area, &mut Models),
        play: &Play,
        now: Camera,
    ) -> Option<Camera> {
        let stepper = &play.stepper;
        let shot = wanted(stepper)?;
        let active = stepper.camera_shot()?;
        let dialogue = stepper.dialogue();
        self.dialog
            .set_ray_from_speaker(stepper.world.game().traits().camera_ray_from_speaker);
        let (speaker, listener) = self.dialog.begin(
            dialogue.map_or(ConversationId(0), |dialogue| dialogue.conversation),
            stepper.camera_shot_serial(),
            &shot,
            &active.shot,
            dialogue.and_then(|dialogue| dialogue.speaker),
            dialogue.and_then(|dialogue| dialogue.listener),
        );
        let framed = match &shot {
            ContentShot::Static(camera) => Some(static_pose(camera)),
            ContentShot::Animated {
                model,
                clip,
                fov_deg,
            } => {
                let seconds = (active.elapsed_playback_ticks as f64 + stepper.alpha()) / 60.0;
                match self.on_rail(tree, (area, models), (model, clip), seconds as f32) {
                    Rail::Wait => return Some(now),
                    Rail::Here(transform) => {
                        let fov = fov_deg.unwrap_or(ANIMATED_FOV_DEG) as f32;
                        return Some(with(now, transform, fov));
                    }
                    Rail::Missing => {
                        self.dialog.adopt_fallback();
                        self.speakers(tree, area, stepper, now, (speaker, listener))
                    }
                }
            }
            ContentShot::Speakers(_) => {
                self.speakers(tree, area, stepper, now, (speaker, listener))
            }
        };
        Some(
            framed
                .and_then(|pose| place(now, &pose))
                .unwrap_or(Camera { near: NEAR, ..now }),
        )
    }

    /// A shot around those who talk.
    fn speakers(
        &mut self,
        tree: &mut Tree,
        area: &Area,
        stepper: &Stepper,
        now: Camera,
        (speaker, listener): (Option<EntityId>, Option<EntityId>),
    ) -> Option<Pose> {
        // The clips of a scene place its actors after the camera has been placed, so that in the first frame of a shot
        // they are still where the shot before had them. The side it is taken from is chosen once, and not from there.
        let mut ids = [speaker, listener].into_iter().flatten();
        let is_staged = ids.any(|id| {
            stepper
                .index_of(id)
                .is_some_and(|index| stepper.entity_is_staged(index))
        });
        if is_staged && self.waited != Some(stepper.camera_shot_serial()) {
            self.waited = Some(stepper.camera_shot_serial());
            return None;
        }
        let mut anchor = |id: Option<EntityId>| {
            // Whom the story has taken away is nowhere.
            let index = stepper
                .index_of(id?)
                .filter(|index| stepper.entity_alive(*index))?;
            let actor = area.actors.get(index)?;
            let game = |place: Vec3| frontend_to_game(place.to_array().map(f64::from));
            // Whoever has no model, such as a trigger that speaks, is framed where it stands. A body that is still
            // being read is waited for.
            if actor.body.is_none() && actor.waits {
                return None;
            }
            let root = game(tree.global_transform(actor.holder).translation.into());
            Some(Anchor {
                root,
                hook: actor.hook(tree, "camerahook").map(game),
            })
        };
        let (speaker_at, listener_at) = (anchor(speaker)?, anchor(listener)?);
        // Whoever stands around can be in the way as well as walls can.
        let talking: BTreeSet<usize> = [speaker, listener]
            .into_iter()
            .flatten()
            .filter_map(|id| stepper.index_of(id))
            .collect();
        let own: Vec<NodeId> = talking
            .iter()
            .filter_map(|index| area.actors.get(*index)?.body)
            .collect();
        let root = tree.root();
        let tree = &*tree;
        let mut blocked = |from: G, to: G| {
            if stepper
                .world
                .segment_blocked(to_core(from), to_core(to))
                .unwrap_or(false)
            {
                return true;
            }
            let (ray, length) =
                Ray::between(metres(game_to_frontend(from)), metres(game_to_frontend(to)));
            let pick = Pick {
                ray,
                max_distance: length,
                room: 0.0,
            };
            tree.pick_models(root, &pick).iter().any(|found| {
                area.someone_with(tree, found.node, stepper)
                    .is_some_and(|body| !own.contains(&body))
            })
        };
        let eye = Vec3::from(now.transform.translation)
            .to_array()
            .map(f64::from);
        self.dialog
            .pose(speaker_at, listener_at, frontend_to_game(eye), &mut blocked)
    }

    /// Where a camera model has the camera at a time of a clip.
    fn on_rail(
        &mut self,
        tree: &mut Tree,
        (area, models): (&Area, &mut Models),
        (name, clip): (&str, &str),
        time: f32,
    ) -> Rail {
        let model = match models.ask(tree, name) {
            Asked::Wait => return Rail::Wait,
            Asked::Never => return Rail::Missing,
            Asked::Here(model) => model,
        };
        if self
            .rail
            .as_ref()
            .is_none_or(|(own, node)| own != name || !tree.contains(*node))
        {
            if let Some((_, old)) = self.rail.take() {
                tree.free(old);
            }
            let node = model.spawn(tree, area.stage, Transform::default());
            if let Some(rig) = tree.get_mut::<Rig>(node) {
                rig.manual = true;
            }
            self.rail = Some((name.to_owned(), node));
        }
        let Some((_, node)) = self.rail else {
            return Rail::Missing;
        };
        let Some(rig) = tree.get_mut::<Rig>(node) else {
            return Rail::Missing;
        };
        let Some(bone) = model.model.model.nodes.iter().position(is_hook) else {
            return Rail::Missing;
        };
        if !clip.is_empty() {
            let Some(length) = rig.player.clip(clip).map(|clip| clip.duration) else {
                return Rail::Missing;
            };
            // The clip is known, or it would have no length.
            _ = rig.player.play_with(
                clip,
                siloxide::asset::Play {
                    fade: 0.0,
                    ..Default::default()
                },
            );
            rig.player.seek(time.min(length));
            rig.player.apply(&mut rig.pose);
        }
        let place = rig.pose.global(bone);
        let turn = Quat::from_mat3a(&place.matrix3).normalize() * Quat::from_rotation_x(HOOK_TURN);
        Rail::Here(Affine3A::from_rotation_translation(
            turn,
            place.translation.into(),
        ))
    }
}

fn is_hook(node: &ModelNode) -> bool {
    node.name.eq_ignore_ascii_case("camerahook")
}

enum Rail {
    /// Its model is still being read.
    Wait,
    Here(Affine3A),
    Missing,
}

/// The camera moved to a place, with an angle of view in degrees.
fn with(now: Camera, transform: Affine3A, fov: f32) -> Camera {
    let projection = Projection::Perspective {
        fov_y: fov.to_radians(),
    };
    Camera {
        transform,
        projection,
        near: NEAR,
        ..now
    }
}

fn place(now: Camera, pose: &Pose) -> Option<Camera> {
    let (eye, target, up) = (metres(pose.eye), metres(pose.target), metres(pose.up));
    let forward = (target - eye).try_normalize()?;
    let level = [up.normalize_or(Vec3::Y), Vec3::Y, Vec3::X];
    let up = level
        .into_iter()
        .find(|up| forward.dot(*up).abs() < 0.9999)?;
    Some(with(
        now,
        Affine3A::look_to_rh(eye, forward, up).inverse(),
        pose.fov_deg as f32,
    ))
}
