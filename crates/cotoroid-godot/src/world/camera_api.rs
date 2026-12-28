// SPDX-License-Identifier: GPL-3.0-or-later

//! The content-camera calls of `CotoroidWorld` (protocol v11, ADR-0029
//! amendment 1): what the current `DialogueCamera` directive asks for and
//! where a speaker or static camera goes. Glue over [`crate::camera`]; the
//! scene (`scripts/content_camera.gd`) only moves its `Camera3D` and plays
//! the camera model's clip at the time returned here, which is the core's
//! tick, never Godot's playback clock.

use cotoroid_protocol::{CameraOwner, ConversationId, DialogueKind, EntityKind, Position};
use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64, to_vector3};
use crate::camera::{
    ANIMATED_FOV_DEG, ContentShot, DIALOG_FOV_DEG, Pose, panel_wanted, resolve_shot, static_pose,
};
use crate::dialog_camera::{Anchor, G, frontend_to_game, game_to_frontend};
use crate::sight_bodies::{
    COARSE_RADIUS_M, COARSE_RAISE_M, P, PosedBody, pose_body, segment_near_point,
};
use cotoroid_core::TICK_RATE_HZ;
use cotoroid_core::dialogue::{FACING_HANDOVER_TICKS, FACING_RESTORE_RADIUS_MM};

/// How many meshes' rest data the sight test keeps before it starts over.
const SIGHT_MESH_CACHE_MAX: usize = 512;

impl CotoroidWorld {
    /// The directive in force, resolved: `None` unless content owns the
    /// camera and a directive has been given.
    fn content_shot(&self) -> Option<ContentShot> {
        let stepper = self.stepper.as_ref()?;
        if stepper.control().camera != CameraOwner::Content {
            return None;
        }
        let active = stepper.camera_shot()?;
        let cameras = stepper.module_view().map_or(&[][..], |v| &v.cameras[..]);
        Some(resolve_shot(&active.shot, cameras))
    }

    /// Follows the directive into the dynamic camera's memory (a new cut
    /// decides its participants and holds; the same cut again changes
    /// nothing). `None` when content does not own the camera.
    fn sync_dialog_camera(&self) -> Option<(Option<i64>, Option<i64>)> {
        let content = self.content_shot()?;
        let stepper = self.stepper.as_ref()?;
        let active = stepper.camera_shot()?;
        let view = stepper.dialogue();
        self.dialog_camera
            .borrow_mut()
            .set_ray_from_speaker(stepper.world.game().traits().camera_ray_from_speaker);
        let (s, l) = self.dialog_camera.borrow_mut().begin(
            view.map_or(ConversationId(0), |d| d.conversation),
            stepper.camera_shot_serial(),
            &content,
            &active.shot,
            view.and_then(|d| d.speaker),
            view.and_then(|d| d.listener),
        );
        let slot = |id| Some(self.entity_slot(id));
        Some((slot(s), slot(l)))
    }

    /// The sight test of the conversation camera, in game axes: walls and
    /// closed doors by the core's sight rule (`World::segment_blocked`, the
    /// points as given), and the models of `bodies` (the scene's holders of
    /// [`Self::content_blocker_slots`]) by their triangles as they are drawn
    /// ([`crate::sight_bodies`]). Which world objects block
    /// in the original is unknown; walls, closed doors and creatures
    /// is the provisional choice. A model is posed only when a segment comes
    /// near its root, once per frame. Without a sight index only the bodies
    /// block.
    fn sight_test(&self, bodies: &VarArray) -> impl FnMut(G, G) -> bool + '_ {
        let holders: Vec<(P, Gd<Node3D>, Option<Option<PosedBody>>)> = bodies
            .iter_shared()
            .filter_map(|v| v.try_to::<Gd<Node3D>>().ok())
            .filter(|n| n.is_inside_tree())
            .map(|n| {
                let root = n.get_global_position();
                let centre = [
                    f64::from(root.x),
                    f64::from(root.y) + COARSE_RAISE_M,
                    f64::from(root.z),
                ];
                (centre, n, None)
            })
            .collect();
        let mut holders = holders;
        let world = self.stepper.as_ref().map(|s| &s.world);
        // Game metres to core millimetres (the sight index takes game axes).
        let point = |p: G| {
            let mm = |m: f64| (m * 1000.0).round().clamp(-1.0e9, 1.0e9) as i64;
            Position::new(mm(p[0]), mm(p[1]), mm(p[2]))
        };
        move |a, b| {
            if world.is_some_and(|w| w.segment_blocked(point(a), point(b)).unwrap_or(false)) {
                return true;
            }
            let (fa, fb) = (game_to_frontend(a), game_to_frontend(b));
            let mut cache = self.sight_meshes.borrow_mut();
            if cache.len() > SIGHT_MESH_CACHE_MAX {
                cache.clear();
            }
            holders.iter_mut().any(|(centre, holder, posed)| {
                segment_near_point(fa, fb, *centre, COARSE_RADIUS_M)
                    && posed
                        .get_or_insert_with(|| pose_body(holder, &mut cache))
                        .as_ref()
                        .is_some_and(|m| m.meets(fa, fb))
            })
        }
    }

    /// The dynamic shot for this frame from the participants' anchors
    /// (`[root]` or `[root, camerahook]`, Godot metres) and where the camera
    /// is now: `None` when the shot leaves the camera alone. `fallback` frames
    /// an animated shot whose model is missing as dynamic angle 2. `bodies`
    /// are the scene holders of the sight blockers ([`Self::sight_test`]).
    fn dynamic_pose(
        &self,
        speaker: &PackedVector3Array,
        listener: &PackedVector3Array,
        camera_eye: Vector3,
        bodies: &VarArray,
        fallback: bool,
    ) -> Option<Pose> {
        self.sync_dialog_camera()?;
        let (sa, la) = (anchor_of(speaker)?, anchor_of(listener)?);
        if fallback {
            self.dialog_camera.borrow_mut().adopt_fallback();
        }
        let mut blocked = self.sight_test(bodies);
        self.dialog_camera.borrow_mut().pose(
            sa,
            la,
            frontend_to_game(vec3(camera_eye)),
            &mut blocked,
        )
    }

    fn entity_slot(&self, id: Option<cotoroid_protocol::EntityId>) -> i64 {
        let (Some(stepper), Some(id)) = (self.stepper.as_ref(), id) else {
            return -1;
        };
        (0..stepper.entity_count())
            .find(|&i| stepper.entity_id(i) == Some(id))
            .map_or(-1, |i| saturating_i64(i as u64))
    }
}

/// `[eye, target, up]` of a pose as the scene takes it.
fn pose_array(pose: Pose) -> PackedVector3Array {
    let mut out = PackedVector3Array::new();
    out.push(to_vector3(pose.eye));
    out.push(to_vector3(pose.target));
    out.push(to_vector3(pose.up));
    out
}

/// A participant's anchor from the scene's `[root]` or `[root, hook]`; `None` for an empty array (the
/// entity has no placed model yet, so the shot waits).
fn anchor_of(points: &PackedVector3Array) -> Option<Anchor> {
    let at = |i: usize| points.as_slice().get(i).map(|v| frontend_to_game(vec3(*v)));
    Some(Anchor {
        root: at(0)?,
        hook: at(1),
    })
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// What the content camera shows: `static` (an area camera), `animated`
    /// (a clip of the conversation's camera model), `speakers` (a shot
    /// around the two participants, or a hold), or empty when the player's
    /// camera is in charge (no conversation, or none with a camera directive
    /// yet).
    #[func]
    fn content_shot_kind(&self) -> GString {
        GString::from(match self.content_shot() {
            None => "",
            Some(ContentShot::Static(_)) => "static",
            Some(ContentShot::Animated { .. }) => "animated",
            Some(ContentShot::Speakers(_)) => "speakers",
        })
    }

    /// Counts the camera directives the core has given; a scene places a new
    /// shot when it changes.
    #[func]
    fn content_shot_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.camera_shot_serial()))
    }

    /// The camera model of an `animated` shot (lowercase resref), else empty.
    #[func]
    fn content_shot_model(&self) -> GString {
        match self.content_shot() {
            Some(ContentShot::Animated { model, .. }) => GString::from(model.as_str()),
            _ => GString::new(),
        }
    }

    /// The clip of an `animated` shot (`cut%03dw`), else empty.
    #[func]
    fn content_shot_clip(&self) -> GString {
        match self.content_shot() {
            Some(ContentShot::Animated { clip, .. }) => GString::from(clip.as_str()),
            _ => GString::new(),
        }
    }

    /// Seconds since the current directive was given, at the render time
    /// (the core's tick plus the interpolation fraction): where an animated
    /// shot's clip is. 0 without a directive.
    #[func]
    fn content_shot_time(&self) -> f64 {
        let Some(stepper) = self.stepper.as_ref() else {
            return 0.0;
        };
        let Some(active) = stepper.camera_shot() else {
            return 0.0;
        };
        let elapsed = active.elapsed_playback_ticks as f64 + self.alpha();
        (elapsed / f64::from(TICK_RATE_HZ)).max(0.0)
    }

    /// The vertical field of view of the current shot, degrees: the static
    /// camera's, the animated shot's (the entry's, else the default), or 55
    /// for the dynamic shots. 0 without a shot.
    #[func]
    fn content_shot_fov(&self) -> f64 {
        match self.content_shot() {
            None => 0.0,
            Some(ContentShot::Static(c)) => static_pose(&c).fov_deg,
            Some(ContentShot::Animated { fov_deg, .. }) => fov_deg.unwrap_or(ANIMATED_FOV_DEG),
            Some(ContentShot::Speakers(_)) => DIALOG_FOV_DEG,
        }
    }

    /// Takes the current directive into the dynamic camera's memory and
    /// returns the entity indices `[speaker, listener]` the shot is framed on
    /// (the player and the previous speaker swapped for the reply-wait cut;
    /// the running shot's for a repeated angle 3), -1 where there is none. The
    /// scene calls it every frame and gives those entities' anchors to
    /// [`Self::content_shot_pose`].
    #[func]
    fn content_frame_begin(&self) -> PackedInt32Array {
        let (s, l) = self.sync_dialog_camera().unwrap_or((None, None));
        let slot = |i: Option<i64>| i32::try_from(i.unwrap_or(-1)).unwrap_or(-1);
        PackedInt32Array::from(&[slot(s), slot(l)][..])
    }

    /// The entity indices whose models can block the conversation camera's
    /// view this frame: the living creatures and the player other than the
    /// shot's speaker and listener (call after [`Self::content_frame_begin`]).
    /// The scene gives their holders to [`Self::content_shot_pose`]. Which
    /// objects block in the original is unknown; this is
    /// the provisional choice. Empty when content does not own the camera.
    #[func]
    fn content_blocker_slots(&self) -> PackedInt32Array {
        let Some(stepper) = self.stepper.as_ref() else {
            return PackedInt32Array::new();
        };
        if self.content_shot().is_none() {
            return PackedInt32Array::new();
        }
        let (s, l) = self.dialog_camera.borrow().participants();
        let exclude = [self.entity_slot(s), self.entity_slot(l)];
        let slots: Vec<i32> = (0..stepper.entity_count())
            .filter(|&i| !exclude.contains(&saturating_i64(i as u64)))
            .filter(|&i| {
                matches!(
                    stepper.entity_kind(i),
                    Some(EntityKind::Creature | EntityKind::Player)
                ) && stepper.entity_alive(i)
            })
            .filter_map(|i| i32::try_from(i).ok())
            .collect();
        PackedInt32Array::from(&slots[..])
    }

    /// Whether the conversation camera's sight test finds the segment `from`
    /// to `to` (Godot metres) blocked, with `bodies` as for
    /// [`Self::content_shot_pose`]: a readout for the look runs, which check
    /// that a model's own triangles block.
    #[func]
    fn content_sight_blocked(&self, from: Vector3, to: Vector3, bodies: VarArray) -> bool {
        let mut blocked = self.sight_test(&bodies);
        blocked(frontend_to_game(vec3(from)), frontend_to_game(vec3(to)))
    }

    /// Whether the orbit camera at `camera` would be behind a wall of the
    /// core for the leader, whose head is at `head` (Godot metres)
    /// ([`Stepper::camera_leaves_room`](crate::stepper::Stepper::camera_leaves_room)).
    #[func]
    fn camera_leaves_room(&self, head: Vector3, camera: Vector3) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|stepper| stepper.camera_leaves_room(vec3(head), vec3(camera)))
    }

    /// `[eye, target, up]` of a `static` or `speakers` shot (Godot metres).
    /// `speaker` and `listener` are the participants' anchors, each `[root]`
    /// or `[root, camerahook]` (a static camera ignores them); `camera_eye`
    /// is where the camera is now. `bodies` are the scene holders of
    /// [`Self::content_blocker_slots`], the models that can block the view. Empty for no shot, for a held shot (the
    /// camera stays where it is) and for `animated` shots, whose camera is a
    /// node of the camera model.
    #[func]
    fn content_shot_pose(
        &self,
        speaker: PackedVector3Array,
        listener: PackedVector3Array,
        camera_eye: Vector3,
        bodies: VarArray,
    ) -> PackedVector3Array {
        let pose = match self.content_shot() {
            Some(ContentShot::Static(c)) => Some(static_pose(&c)),
            Some(ContentShot::Speakers(_)) => {
                self.dynamic_pose(&speaker, &listener, camera_eye, &bodies, false)
            }
            _ => None,
        };
        pose.map_or_else(PackedVector3Array::new, pose_array)
    }

    /// `[eye, target, up]` of the dynamic shot an `animated` shot falls back
    /// to when its camera model is not in the cache: dynamic angle 2.
    #[func]
    fn content_fallback_pose(
        &self,
        speaker: PackedVector3Array,
        listener: PackedVector3Array,
        camera_eye: Vector3,
        bodies: VarArray,
    ) -> PackedVector3Array {
        self.dynamic_pose(&speaker, &listener, camera_eye, &bodies, true)
            .map_or_else(PackedVector3Array::new, pose_array)
    }

    /// The field of view of that fallback shot, degrees.
    #[func]
    fn content_fallback_fov(&self) -> f64 {
        DIALOG_FOV_DEG
    }

    /// `[effective angle, side, obstructed, hold]` of the dynamic shot in
    /// force (side 0 until the first frame decides it; angle 0 for a shot
    /// that is not a speaker shot), for the HUD and the look runs.
    #[func]
    fn content_dialog_readout(&self) -> PackedInt32Array {
        let r = self.dialog_camera.borrow().readout();
        PackedInt32Array::from(
            &[
                i32::try_from(r.angle).unwrap_or(i32::MAX),
                i32::from(r.side),
                i32::from(r.obstructed),
                i32::from(r.hold),
            ][..],
        )
    }

    /// Entity index of the current listener; -1 when there is none.
    #[func]
    fn dialogue_listener_index(&self) -> i64 {
        let id = self
            .stepper
            .as_ref()
            .and_then(|s| s.dialogue())
            .and_then(|d| d.listener);
        self.entity_slot(id)
    }

    /// Whether the dialogue panel has anything to show: the current entry has
    /// text, or an offered reply does (see [`crate::camera::panel_wanted`]). A
    /// node with neither (a silent camera shot, an empty reply that the core
    /// takes by itself) shows no panel.
    #[func]
    fn dialogue_panel_wanted(&self) -> bool {
        let Some(stepper) = self.stepper.as_ref() else {
            return false;
        };
        let Some(view) = stepper.dialogue() else {
            return false;
        };
        let resolved = stepper.dialogue_text();
        panel_wanted(
            resolved.as_ref().and_then(|t| t.entry.as_deref()),
            &view
                .replies
                .iter()
                .map(|r| !r.text.is_empty())
                .collect::<Vec<_>>(),
            resolved.as_ref().map(|t| &t.replies[..]),
        )
    }

    /// How far (metres, x/y) the leader may stand from where a conversation
    /// found it and still be turned back by the core: the core's constant
    /// (`FACING_RESTORE_RADIUS_MM`, ADR-0018 amendment 8), not a copy. The
    /// scene gives the camera back unchanged inside it.
    #[func]
    #[allow(clippy::cast_precision_loss)]
    fn facing_restore_radius_m(&self) -> f64 {
        FACING_RESTORE_RADIUS_MM as f64 / 1000.0
    }

    /// How long (seconds) after a conversation ends the core may still turn
    /// the leader back (`FACING_HANDOVER_TICKS`).
    #[func]
    #[allow(clippy::cast_precision_loss)]
    fn facing_handover_seconds(&self) -> f64 {
        FACING_HANDOVER_TICKS as f64 / f64::from(TICK_RATE_HZ)
    }
    /// True while a cinematic conversation is in progress and content owns
    /// the camera: the scene draws the letterbox bars (the original's
    /// conversation screen).
    #[func]
    fn content_letterbox(&self) -> bool {
        self.stepper.as_ref().is_some_and(|s| {
            s.control().camera == CameraOwner::Content
                && s.dialogue()
                    .is_some_and(|d| d.kind == DialogueKind::Cinematic)
        })
    }

    /// One HUD line about the content camera: the shot, the angle and the
    /// ids. Numbers and names only.
    #[func]
    fn content_camera_text(&self) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        let Some(active) = stepper.camera_shot() else {
            return GString::new();
        };
        let kind = self.content_shot_kind();
        let r = self.dialog_camera.borrow().readout();
        GString::from(
            format!(
                "content camera: {kind} angle {} effective {} side {} obstructed {} hold {} id {} animation {} at tick {}",
                active.shot.angle,
                r.angle,
                r.side,
                r.obstructed,
                r.hold,
                active
                    .shot
                    .camera_id
                    .map_or_else(|| "-".to_owned(), |i| i.to_string()),
                active
                    .shot
                    .animation
                    .map_or_else(|| "-".to_owned(), |a| a.to_string()),
                active.tick.0
            )
            .as_str(),
        )
    }
}

fn vec3(v: Vector3) -> [f64; 3] {
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}
