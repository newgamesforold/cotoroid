// SPDX-License-Identifier: GPL-3.0-or-later
//
// The static camera's pose below is ported from reone
// (`src/libs/game/object/camera/static.cpp`, `StaticCamera::loadTransformFromGIT`):
//
//   Copyright (c) 2020-2023 The reone project contributors
//
//   This program is free software: you can redistribute it and/or modify
//   it under the terms of the GNU General Public License as published by
//   the Free Software Foundation, either version 3 of the License, or
//   (at your option) any later version.
//
// See `docs/THIRD_PARTY.md` for the pinned commit. The dynamic conversation
// camera (speaker and listener shots) is not ported: it follows what was
// observed in the original game and lives in `crate::dialog_camera`.

//! Engine-free placement of content cameras (ADR-0029 amendment 1,
//! `specs/presentation.md` section 8).
//!
//! While the core says content owns the camera (`CameraOwner::Content`), the
//! frontend places its camera from the `DialogueCamera` directive of the
//! current entry. The core never moves a camera; this module is the
//! presentation side of that split, in the frontend's coordinates (metres,
//! Y up, see the table in [`crate::stepper`]). Everything here is a pure
//! function of the directive and the content's static cameras, and none of
//! it touches an outcome.
//!
//! # What a directive means
//!
//! The effective angle is the node's `CameraAngle`, or for an authored 0 the
//! angle the core's shot cycle gave it (`CameraShot::cycled_angle`).
//!
//! | effective angle | shot |
//! |---|---|
//! | animated (a camera model and an animation id) | the camera model's clip |
//! | 6 | the area's static camera named by `CameraID` |
//! | 5 | the camera holds its pose |
//! | 1, 2, 3 | a speaker shot ([`crate::dialog_camera`]) |
//! | any other | the "unhandled" dynamic shot ([`crate::dialog_camera`]) |
//!
//! A shot that lacks what it needs (no static camera with that id) is framed
//! as dynamic angle 2; so is an animated shot whose model or clip is not in
//! the cache (decided by the scene).

// Frontend code: a camera pose is a presentation float (ADR-0006 limits the
// transcendental ban to simulation code; `clippy.toml` names frontends as
// allowed to opt out).
#![allow(clippy::disallowed_methods)]

use cotoroid_protocol::{CameraShot, StaticCameraView};

/// A point or direction in frontend space (metres, Y up).
pub type V3 = [f64; 3];

/// `CameraAngle`: a static camera of the area.
pub const ANGLE_PLACEABLE_CAMERA: u32 = 6;

/// The vertical field of view of dynamic dialogue shots, degrees
/// (the area's camera style is not read).
pub const DIALOG_FOV_DEG: f64 = 55.0;
/// The vertical field of view of a camera animation that sets none (reone
/// `kDefaultAnimCamFOV`).
pub const ANIMATED_FOV_DEG: f64 = 55.0;

/// A camera placement in frontend space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Where the camera is.
    pub eye: V3,
    /// What it looks at.
    pub target: V3,
    /// Its up direction.
    pub up: V3,
    /// Its vertical field of view, degrees.
    pub fov_deg: f64,
}

/// What a `DialogueCamera` directive asks the frontend to show.
#[derive(Debug, Clone, PartialEq)]
pub enum ContentShot {
    /// An area static camera.
    Static(StaticCameraView),
    /// A clip of the camera model; the model's `camerahook` is the camera.
    Animated {
        /// The camera model (lowercase resref).
        model: String,
        /// The clip's name (`cut%03dw`).
        clip: String,
        /// The entry's field of view, degrees, if it sets one.
        fov_deg: Option<f64>,
    },
    /// A shot around the two participants, by its effective angle (5 holds
    /// the camera; see [`crate::dialog_camera`]).
    Speakers(u32),
}

#[cfg(test)]
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The name of the camera model's clip for a `CameraAnimation` id: `cut`, the
/// number `id - 1200 + 1` in three digits, `w` (reone and KotOR.js). `None`
/// below 1200 and from 1400 on, which number the actors' clips.
#[must_use]
pub fn camera_clip_name(animation: u16) -> Option<String> {
    let number = animation.checked_sub(1200).filter(|n| *n < 200)?;
    Some(format!("cut{:03}w", u32::from(number) + 1))
}

/// What the directive asks for, from the shot and the area's static cameras.
/// The effective angle is `cycled_angle` when the core gave one (an authored
/// angle 0), else `angle`.
#[must_use]
pub fn resolve_shot(shot: &CameraShot, cameras: &[StaticCameraView]) -> ContentShot {
    if let (Some(model), Some(animation)) = (&shot.model, shot.animation)
        && animation >= 1000
    {
        // An id that names no clip of the model, with no clip to go on with
        // (the core gives that clip's id), leaves the model at rest: an empty
        // clip.
        return ContentShot::Animated {
            model: model.clone(),
            clip: camera_clip_name(animation).unwrap_or_default(),
            fov_deg: shot.field_of_view_millideg.map(|f| f64::from(f) / 1000.0),
        };
    }
    if shot.angle == ANGLE_PLACEABLE_CAMERA {
        return match shot
            .camera_id
            .and_then(|id| cameras.iter().find(|c| c.camera_id == id))
        {
            Some(camera) => ContentShot::Static(*camera),
            None => ContentShot::Speakers(2),
        };
    }
    ContentShot::Speakers(shot.cycled_angle.unwrap_or(shot.angle))
}

/// A rotation matrix (rows) from a quaternion given as `(w, x, y, z)`,
/// normalised; the identity for a zero or non-finite one.
fn quaternion_matrix(q: [f64; 4]) -> [[f64; 3]; 3] {
    let n = q.iter().map(|c| c * c).sum::<f64>().sqrt();
    let [w, x, y, z] = if n.is_finite() && n > 1e-9 {
        q.map(|c| c / n)
    } else {
        [1.0, 0.0, 0.0, 0.0]
    };
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

fn mat_vec(m: [[f64; 3]; 3], v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

/// Core axes (X, Y east/north, Z up) to frontend axes `(x, z, -y)`.
fn core_to_frontend(v: V3) -> V3 {
    [v[0], v[2], -v[1]]
}

/// The placement of an area's static camera (reone `StaticCamera`): the eye
/// is the position raised by `Height`; the orientation is the stored
/// quaternion (file order `w, x, y, z`) turned by `Pitch` degrees about its
/// own X axis; the camera looks down its local -Z with +Y up (the OpenGL
/// convention), so a `Pitch` of 90 looks level, and the identity quaternion
/// looks north (core +Y). The stored numbers are fixed point
/// ([`StaticCameraView`]).
#[must_use]
pub fn static_pose(camera: &StaticCameraView) -> Pose {
    let q = camera.orientation_micro.map(|c| f64::from(c) / 1_000_000.0);
    let base = quaternion_matrix(q);
    let pitch = (f64::from(camera.pitch_millideg) / 1000.0).to_radians();
    let (s, c) = pitch.sin_cos();
    let rx = [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]];
    // base * rx
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| base[i][k] * rx[k][j]).sum();
        }
    }
    let forward = mat_vec(r, [0.0, 0.0, -1.0]);
    let up = mat_vec(r, [0.0, 1.0, 0.0]);
    let metres = |mm: i64| mm as f64 / 1000.0;
    let eye_core = [
        metres(camera.position.x_mm),
        metres(camera.position.y_mm),
        metres(camera.position.z_mm) + f64::from(camera.height_mm) / 1000.0,
    ];
    let eye = core_to_frontend(eye_core);
    let forward = core_to_frontend(forward);
    let fov = f64::from(camera.field_of_view_millideg) / 1000.0;
    Pose {
        eye,
        target: add(eye, forward),
        up: core_to_frontend(up),
        fov_deg: if fov > 0.0 { fov } else { DIALOG_FOV_DEG },
    }
}

/// Whether the dialogue panel has anything to show.
///
/// `entry` is the text the core resolved for the entry, `None` when it has
/// none (the node names no text, or the talk table has no text under that
/// number: a line of growls whose voice alone plays). `reply_has_ref` says
/// whether the core's view names a text for each offered reply, and
/// `resolved_replies` what the core resolved for them; a named reply without
/// one still counts, since the player may have to pick it. A text that is
/// empty or only white space is no text. A conversation whose entry and
/// replies all have none shows no panel: a frame with only a name in it says
/// nothing (the opening's silent camera shots, the wordless lines).
#[must_use]
pub fn panel_wanted(
    entry: Option<&str>,
    reply_has_ref: &[bool],
    resolved_replies: Option<&[Option<String>]>,
) -> bool {
    let has_words = |t: &str| !t.trim().is_empty();
    entry.is_some_and(has_words)
        || reply_has_ref.iter().enumerate().any(|(i, has_ref)| {
            resolved_replies
                .and_then(|r| r.get(i))
                .and_then(|t| t.as_deref())
                .map_or(*has_ref, has_words)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{EntityId, Position};

    #[test]
    fn the_panel_is_shown_only_for_a_node_with_text() {
        // A text that resolves to nothing (the opening's silent shots): no
        // panel, and an empty reply adds none.
        assert!(!panel_wanted(Some(""), &[false], None));
        assert!(!panel_wanted(Some("  \n"), &[false], Some(&[None])));
        // No text at all, or one the table has no words for.
        assert!(!panel_wanted(None, &[], None));
        assert!(!panel_wanted(None, &[false], None));
        // A resolved entry.
        assert!(panel_wanted(Some("hello"), &[false], None));
        // A silent entry with a worded reply.
        let replies = [Some("Who are you?".to_owned())];
        assert!(panel_wanted(None, &[true], Some(&replies)));
        // ... one whose reply resolves to nothing, and one the table lacks.
        let empty = [Some(String::new())];
        assert!(!panel_wanted(None, &[true], Some(&empty)));
        assert!(panel_wanted(None, &[true], Some(&[None])));
    }

    fn close(a: V3, b: V3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
    }

    fn view(q: [i32; 4], pitch_millideg: i32) -> StaticCameraView {
        StaticCameraView {
            entity: EntityId::new(1, 0),
            camera_id: 7,
            position: Position::new(1000, 2000, 500),
            height_mm: 1500,
            pitch_millideg,
            field_of_view_millideg: 50_000,
            orientation_micro: q,
        }
    }

    fn shot(angle: u32) -> CameraShot {
        CameraShot {
            angle,
            camera_id: None,
            static_camera: None,
            animation: None,
            model: None,
            field_of_view_millideg: None,
            video_effect: None,
            camera_height_offset_mm: None,
            target_height_offset_mm: None,
            cycled_angle: None,
            old_hit_check: false,
            speaker_pullback_mm: None,
            listener_pullback_mm: None,
            reply_wait: false,
        }
    }

    #[test]
    fn clip_names_follow_reone() {
        assert_eq!(camera_clip_name(1200).as_deref(), Some("cut001w"));
        assert_eq!(camera_clip_name(1209).as_deref(), Some("cut010w"));
        assert_eq!(camera_clip_name(1199), None);
        assert_eq!(camera_clip_name(1399).as_deref(), Some("cut200w"));
        assert_eq!(camera_clip_name(1400), None);
    }

    #[test]
    fn a_directive_resolves_to_the_shot_it_names() {
        let cam = view([1_000_000, 0, 0, 0], 90_000);
        // Animated: needs a model and an animation id.
        let mut s = shot(4);
        s.model = Some("cam".into());
        s.animation = Some(1209);
        s.field_of_view_millideg = Some(34_500);
        assert_eq!(
            resolve_shot(&s, &[cam]),
            ContentShot::Animated {
                model: "cam".into(),
                clip: "cut010w".into(),
                fov_deg: Some(34.5)
            }
        );
        // An id that names no clip shows the model at rest.
        s.animation = Some(1000);
        assert!(matches!(
            resolve_shot(&s, &[cam]),
            ContentShot::Animated { clip, .. } if clip.is_empty()
        ));
        // Without the model, angle 4 is the unhandled dynamic shot.
        s.model = None;
        assert_eq!(resolve_shot(&s, &[cam]), ContentShot::Speakers(4));
        // Static: angle 6 and a camera with that id.
        let mut p = shot(6);
        p.camera_id = Some(7);
        assert_eq!(resolve_shot(&p, &[cam]), ContentShot::Static(cam));
        // No camera with that id: framed as angle 2.
        p.camera_id = Some(8);
        assert_eq!(resolve_shot(&p, &[cam]), ContentShot::Speakers(2));
        // Other angles are speaker shots even with a camera id.
        let mut o = shot(1);
        o.camera_id = Some(7);
        assert_eq!(resolve_shot(&o, &[cam]), ContentShot::Speakers(1));
        // An authored 0 takes the angle the core's cycle gave it.
        let mut z = shot(0);
        assert_eq!(resolve_shot(&z, &[cam]), ContentShot::Speakers(0));
        z.cycled_angle = Some(3);
        assert_eq!(resolve_shot(&z, &[cam]), ContentShot::Speakers(3));
        // A non-zero authored angle keeps its value.
        let mut five = shot(5);
        five.cycled_angle = None;
        assert_eq!(resolve_shot(&five, &[cam]), ContentShot::Speakers(5));
    }

    #[test]
    fn the_identity_static_camera_looks_north_at_pitch_90() {
        // Frontend: north (core +Y) is -Z.
        let pose = static_pose(&view([1_000_000, 0, 0, 0], 90_000));
        assert!(close(pose.eye, [1.0, 0.5 + 1.5, -2.0]));
        let forward = sub(pose.target, pose.eye);
        assert!(close(forward, [0.0, 0.0, -1.0]), "{forward:?}");
        assert!(close(pose.up, [0.0, 1.0, 0.0]), "{:?}", pose.up);
        assert!((pose.fov_deg - 50.0).abs() < 1e-12);
    }

    #[test]
    fn pitch_tilts_the_view_and_yaw_turns_it() {
        // Pitch 0 looks straight down.
        let down = static_pose(&view([1_000_000, 0, 0, 0], 0));
        assert!(close(sub(down.target, down.eye), [0.0, -1.0, 0.0]));
        // Pitch 180 looks straight up.
        let up = static_pose(&view([1_000_000, 0, 0, 0], 180_000));
        let f = sub(up.target, up.eye);
        assert!(f[1] > 0.999_999, "{f:?}");
        // A quarter turn about core Z (w = z = sqrt(1/2)) turns north to
        // west (core -X, frontend -X).
        let h = 707_106;
        let turned = static_pose(&view([h, 0, 0, h], 90_000));
        let f = sub(turned.target, turned.eye);
        assert!(
            f[0] < -0.999 && f[1].abs() < 1e-3 && f[2].abs() < 1e-3,
            "{f:?}"
        );
    }

    #[test]
    fn a_camera_without_a_field_of_view_uses_the_dialogue_default() {
        let mut v = view([1_000_000, 0, 0, 0], 90_000);
        v.field_of_view_millideg = 0;
        assert!((static_pose(&v).fov_deg - DIALOG_FOV_DEG).abs() < 1e-12);
    }

    #[test]
    fn a_degenerate_orientation_reads_as_the_identity() {
        let a = static_pose(&view([0, 0, 0, 0], 90_000));
        let b = static_pose(&view([1_000_000, 0, 0, 0], 90_000));
        assert_eq!(a, b);
    }
}
