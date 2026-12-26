// SPDX-License-Identifier: GPL-3.0-or-later

//! The dynamic conversation camera (ADR-0029
//! amendment 11, `specs/presentation.md` section 8): where the camera stands
//! for a speaker or listener shot, which side of the pair it takes, when a
//! shot is held, and what an obstruction does.
//!
//! Everything here is engine-free presentation: a pure function of the
//! directive, the participants' anchors and a sight test. Nothing feeds back
//! into the core. The research is in game space (X, Y ground, +Z up, rotation
//! counter-clockwise about +Z), so the formulas below work on game axes
//! literally and only convert at the edges. A game point `(x, y, z)` is the
//! frontend point `(x, z, -y)` and a frontend point `(X, Y, Z)` is the game
//! point `(X, -Z, Y)`; a rotation about game +Z by `θ` is the right-handed
//! rotation about frontend +Y by `θ` ([`game_to_frontend`]).

// Frontend code: camera poses are presentation floats (ADR-0006 limits the
// transcendental ban to simulation code; `clippy.toml` names frontends as
// allowed to opt out).
#![allow(clippy::disallowed_methods)]
#![allow(clippy::float_cmp)]

use cotoroid_protocol::{CameraShot, ConversationId, EntityId};

use crate::camera::{ContentShot, DIALOG_FOV_DEG, Pose, V3};

/// A point or direction in game axes (metres, +Z up).
pub type G = [f64; 3];

/// `CameraAngle`: hold the current pose.
pub const ANGLE_HOLD: u32 = 5;
/// How far the listener moves when speaker and listener coincide, game axes.
pub const COINCIDENT_SHIFT: G = [1.5, 1.5, 0.1];
/// The distance a legacy pulled-in eye keeps from the thing it hit, metres.
pub const PULL_IN_MARGIN_M: f64 = 0.1;

// ---- axes ----

/// A frontend point (metres, Y up) in game axes.
#[must_use]
pub fn frontend_to_game(v: V3) -> G {
    [v[0], -v[2], v[1]]
}

/// A game point in frontend axes.
#[must_use]
pub fn game_to_frontend(g: G) -> V3 {
    [g[0], g[2], -g[1]]
}

fn sub(a: G, b: G) -> G {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: G, b: G) -> G {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: G, s: f64) -> G {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn length(a: G) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn up(z: f64) -> G {
    [0.0, 0.0, z]
}

/// `normalize`: `(1, 0, 0)` when the length is under
/// `1e-6`.
#[must_use]
pub fn normalize(v: G) -> G {
    let l = length(v);
    if l < 1e-6 {
        [1.0, 0.0, 0.0]
    } else {
        scale(v, 1.0 / l)
    }
}

/// `rotZ`: counter-clockwise about +Z.
#[must_use]
pub fn rot_z(v: G, deg: f64) -> G {
    let (s, c) = deg.to_radians().sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]]
}

// ---- anchors and framing ----

/// What the shot reads from the directive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// `CU_PB_Range` of the speaker's animation, metres.
    pub s_pb: f64,
    /// `CU_PB_Range` of the listener's animation, metres.
    pub l_pb: f64,
    /// `CamHeightOffset`, metres.
    pub cam_h: f64,
    /// `TarHeightOffset`, metres.
    pub tar_h: f64,
    /// `OldHitCheck`.
    pub legacy: bool,
    /// Whether the collision ray of the angles other than 3 starts at the
    /// speaker's anchor (`GameTraits::camera_ray_from_speaker`).
    pub ray_from_speaker: bool,
}

impl Params {
    /// The parameters of a directive.
    #[must_use]
    pub fn from_shot(shot: &CameraShot) -> Self {
        let metres = |mm: Option<i32>| mm.map_or(0.0, |v| f64::from(v) / 1000.0);
        // An entry with no `Animation` is `Talk_Normal`, whose `CU_PB_Range` is
        // 0 (an absent value reads 0 here); a range of 0.001 m or less in size is exactly 0.
        let pullback = |mm: Option<i32>| {
            let m = metres(mm);
            if m.abs() <= 0.001 { 0.0 } else { m }
        };
        Self {
            s_pb: pullback(shot.speaker_pullback_mm),
            l_pb: pullback(shot.listener_pullback_mm),
            cam_h: metres(shot.camera_height_offset_mm),
            tar_h: metres(shot.target_height_offset_mm),
            legacy: shot.old_hit_check,
            ray_from_speaker: false,
        }
    }
}

/// A participant's model: its root and its `camerahook` node, if it has one
/// (game axes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    /// The model root.
    pub root: G,
    /// The `camerahook` node's world position.
    pub hook: Option<G>,
}

/// The point a participant is framed at. Default mode:
/// the hook, else the root raised `0.1 +` the pullback. Legacy mode: the
/// stored model origin as it is, with no hook and no lift;
/// the head height enters through the framing height
/// of [`framing_params`] instead.
#[must_use]
pub fn anchor_point(a: Anchor, pullback_m: f64, legacy: bool) -> G {
    if legacy {
        return a.root;
    }
    a.hook.unwrap_or_else(|| add(a.root, up(0.1 + pullback_m)))
}

/// The parameters a shot is framed with. In legacy mode the height term of
/// each participant inside the formulas is its framing height: how far its
/// `camerahook` stands above its model origin,
/// which replaces the animation's pullback (`CU_PB_Range` is a separate
/// parameter). A participant without a hook keeps its pullback there: the
/// research's `HEAD_G` and fallback heights are not known to the frontend
/// (provisional). Default mode is unchanged.
#[must_use]
pub fn framing_params(speaker: Anchor, listener: Anchor, p: &Params) -> Params {
    if !p.legacy {
        return *p;
    }
    Params {
        s_pb: speaker.hook.map_or(p.s_pb, |h| h[2] - speaker.root[2]),
        l_pb: listener.hook.map_or(p.l_pb, |h| h[2] - listener.root[2]),
        ..*p
    }
}

/// The two anchor points of a shot; speaker and listener on one spot (exact
/// equality) move the listener by [`COINCIDENT_SHIFT`] and say so.
#[must_use]
pub fn anchors_of(speaker: Anchor, listener: Anchor, p: &Params) -> (G, G, bool) {
    let s = anchor_point(speaker, p.s_pb, p.legacy);
    let l = anchor_point(listener, p.l_pb, p.legacy);
    if s == l {
        (s, add(l, COINCIDENT_SHIFT), true)
    } else {
        (s, l, false)
    }
}

/// Everything the framing formulas read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setup {
    /// Speaker anchor.
    pub s: G,
    /// Listener anchor.
    pub l: G,
    /// The directive's parameters.
    pub params: Params,
    /// 1 or 2; 2 negates the rotation angles.
    pub side: u8,
}

/// A shot's eye (absent for the unhandled angle, whose eye stays where it
/// was), target and the `w` vector that orients it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    /// The eye, game axes.
    pub eye: Option<G>,
    /// The point looked at.
    pub target: G,
    /// The orientation vector of the framing (may be unnormalised).
    pub w: G,
}

/// The framing for an effective `angle`.
/// `obstructed` switches the default mode to the close-up and is ignored in
/// legacy mode, which pulls the eye in instead.
#[must_use]
pub fn frame(angle: u32, obstructed: bool, setup: &Setup) -> Framing {
    let Setup { s, l, params, side } = *setup;
    let sign = if side == 2 { -1.0 } else { 1.0 };
    let p = params;
    if !p.legacy && (angle == 1 || obstructed) {
        let horiz = normalize([s[0] - l[0], s[1] - l[1], 0.0]);
        let base = sub(s, scale(horiz, 0.2));
        let d_cu = if angle == 1 && !obstructed {
            p.s_pb
        } else {
            0.0
        };
        let target = [base[0], base[1], base[2] - 0.04 + p.tar_h - 0.2 * d_cu];
        let w = normalize(rot_z(sub(s, l), 30.0 * sign));
        let eye = add(sub(target, scale(w, d_cu + 0.5)), up(p.cam_h + 0.2 * d_cu));
        return Framing {
            eye: Some(eye),
            target,
            w,
        };
    }
    // Legacy pullbacks enter the formulas; the default mode folded them into
    // the anchors.
    let (zs, zl) = if p.legacy {
        (p.s_pb, p.l_pb)
    } else {
        (0.0, 0.0)
    };
    match angle {
        1 => {
            // Legacy close-up: a full 3D step back.
            let s2 = add(s, up(p.s_pb));
            let l2 = add(l, up(p.s_pb));
            let diff = sub(s2, l2);
            let base = sub(s2, scale(normalize(diff), 0.2));
            let target = [base[0], base[1], base[2] - 0.04 + p.tar_h];
            let w = normalize(rot_z(diff, 30.0 * sign));
            let eye = add(sub(target, scale(w, 0.5)), up(p.cam_h));
            Framing {
                eye: Some(eye),
                target,
                w,
            }
        }
        2 => {
            let d = length(sub(l, s));
            let s2 = [s[0], s[1], s[2] + zs - 0.1 * d];
            let l2 = [l[0], l[1], l[2] + zl - 0.05 * d];
            let diff = sub(s2, l2);
            let target = add(add(l2, scale(diff, 0.3)), up(p.tar_h));
            let w = rot_z(diff, 30.0 * sign);
            let back = add(scale(w, 0.8), scale(normalize(w), 0.15));
            Framing {
                eye: Some(add(sub(target, back), up(p.cam_h))),
                target,
                w,
            }
        }
        3 => {
            let d = length(sub(l, s));
            let s2 = add(s, up(zs));
            let l2 = add(l, up(zl));
            let diff = sub(s2, l2);
            let target = add(add(l2, scale(diff, 0.5)), up(-0.2 * d + p.tar_h));
            let w = rot_z(diff, 90.0 * sign);
            Framing {
                eye: Some(add(sub(target, scale(w, 1.5)), up(0.3 * d + p.cam_h))),
                target,
                w,
            }
        }
        _ => Framing {
            eye: None,
            target: add(s, up(p.tar_h)),
            w: rot_z(sub(s, l), 30.0 * sign),
        },
    }
}

/// The camera placement for a framing and its eye: the
/// view looks along the horizontal heading of `w` at the elevation of
/// `target - eye`. The target returned is on that line at the distance of the
/// framing's own target, so it is the framing's target whenever `target - eye`
/// is aligned with `w` (angles 1 to 3 without height offsets).
#[must_use]
pub fn pose_of(f: &Framing, eye: G) -> Pose {
    let to_target = sub(f.target, eye);
    let reach = length(to_target);
    let view = normalize(to_target);
    let elevation = view[2].atan2(view[0].hypot(view[1]));
    let w = normalize(f.w);
    let yaw = if w[0] == 0.0 && w[1] == 0.0 {
        0.0
    } else {
        (-w[0]).atan2(w[1])
    };
    let dir = [
        -yaw.sin() * elevation.cos(),
        yaw.cos() * elevation.cos(),
        elevation.sin(),
    ];
    let reach = if reach < 1e-6 { 1.0 } else { reach };
    Pose {
        eye: game_to_frontend(eye),
        target: game_to_frontend(add(eye, scale(dir, reach))),
        up: [0.0, 1.0, 0.0],
        fov_deg: DIALOG_FOV_DEG,
    }
}

// ---- sight ----

/// The origin of a legacy shot's cut-time collision ray: the midpoint of the two stored model origins, each lifted
/// 0.1 m, raised by `0.5 (h1 - h2) + h1` for the speaker's and listener's
/// framing heights (`setup.params` holds them in legacy mode).
#[must_use]
pub fn legacy_ray_origin(setup: &Setup) -> G {
    let (h1, h2) = (setup.params.s_pb, setup.params.l_pb);
    [
        0.5 * (setup.s[0] + setup.l[0]),
        0.5 * (setup.s[1] + setup.l[1]),
        0.5 * (setup.s[2] + setup.l[2]) + 0.1 + 0.5 * (h1 - h2) + h1,
    ]
}

/// The rays a shot's obstruction test casts: target to
/// eye, and for angle 3 in default mode also speaker and listener to eye. A
/// legacy shot casts one ray, from [`legacy_ray_origin`]. With
/// `ray_from_speaker` the other angles cast one ray in either mode, from the
/// speaker's anchor (KotOR II).
#[must_use]
pub fn sight_rays(angle: u32, setup: &Setup, f: &Framing) -> Vec<(G, G)> {
    let Some(eye) = f.eye else {
        return Vec::new();
    };
    if setup.params.ray_from_speaker && angle != 3 {
        return vec![(setup.s, eye)];
    }
    if setup.params.legacy {
        return vec![(legacy_ray_origin(setup), eye)];
    }
    let mut rays = vec![(f.target, eye)];
    if angle == 3 {
        rays.push((setup.s, eye));
        rays.push((setup.l, eye));
    }
    rays
}

fn blocked_rays(rays: &[(G, G)], blocked: &mut dyn FnMut(G, G) -> bool) -> u32 {
    rays.iter().map(|&(a, b)| u32::from(blocked(a, b))).sum()
}

/// The side with fewer blocked rays over angles 3, 2 and 1; ties, including
/// none blocked, give side 2.
#[must_use]
pub fn probe_side(setup: &Setup, blocked: &mut dyn FnMut(G, G) -> bool) -> u8 {
    let mut hits = [0_u32; 2];
    for (i, side) in [1_u8, 2].into_iter().enumerate() {
        let setup = Setup { side, ..*setup };
        for angle in [3, 2, 1] {
            let f = frame(angle, false, &setup);
            hits[i] += blocked_rays(&sight_rays(angle, &setup, &f), blocked);
        }
    }
    if hits[0] < hits[1] { 1 } else { 2 }
}

/// Whether the chosen shot's cut-time rays hit anything.
/// Only the angles 1 to 3 have an eye to test.
#[must_use]
pub fn obstructed_at_cut(angle: u32, setup: &Setup, blocked: &mut dyn FnMut(G, G) -> bool) -> bool {
    if !(1..=3).contains(&angle) {
        return false;
    }
    let f = frame(angle, false, setup);
    blocked_rays(&sight_rays(angle, setup, &f), blocked) > 0
}

/// The first point of the segment `a` to `b` that is blocked, found by
/// bisection on the sight test (a segment is blocked from the first hit on),
/// to within a micrometre. `None` for a clear segment.
#[must_use]
pub fn first_hit(a: G, b: G, blocked: &mut dyn FnMut(G, G) -> bool) -> Option<G> {
    if !blocked(a, b) {
        return None;
    }
    let at = |t: f64| add(a, scale(sub(b, a), t));
    let (mut clear, mut hit) = (0.0_f64, 1.0_f64);
    for _ in 0..40 {
        let mid = 0.5 * (clear + hit);
        if blocked(a, at(mid)) {
            hit = mid;
        } else {
            clear = mid;
        }
    }
    Some(at(hit))
}

/// The legacy per-frame pull-in: the eye moves to the
/// first hit along target to eye, less [`PULL_IN_MARGIN_M`] towards the target.
#[must_use]
pub fn pull_in(target: G, eye: G, blocked: &mut dyn FnMut(G, G) -> bool) -> G {
    match first_hit(target, eye, blocked) {
        Some(hit) => sub(hit, scale(normalize(sub(hit, target)), PULL_IN_MARGIN_M)),
        None => eye,
    }
}

// ---- the 180-degree side cache ----

/// The conversation's four-slot `(speaker, listener, side)` cache.
#[derive(Debug, Clone, PartialEq)]
pub struct SideCache<K> {
    slots: [Option<(K, K, u8)>; 4],
    next: usize,
}

impl<K> Default for SideCache<K> {
    fn default() -> Self {
        Self {
            slots: [None, None, None, None],
            next: 0,
        }
    }
}

impl<K: Copy + PartialEq> SideCache<K> {
    /// The side for a pair: a cached one (inverted for the swapped pair in
    /// default mode), else `probe()`'s, stored in the next slot (wrapping to
    /// slot 0).
    pub fn side(
        &mut self,
        speaker: K,
        listener: K,
        legacy: bool,
        probe: impl FnOnce() -> u8,
    ) -> u8 {
        for (a, b, side) in self.slots.iter().flatten() {
            if *a == speaker && *b == listener {
                return *side;
            }
            if *a == listener && *b == speaker {
                return if legacy { *side } else { 3 - *side };
            }
        }
        let side = probe();
        self.slots[self.next] = Some((speaker, listener, side));
        self.next = (self.next + 1) % self.slots.len();
        side
    }
}

// ---- the per-conversation state ----

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// An animated or placed shot, or none yet: the camera is not ours.
    Open,
    /// A shot framed from the participants, by its effective angle.
    Dynamic(u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Decision {
    side: u8,
    obstructed: bool,
    /// The unhandled angle's eye (the camera's eye at the cut, raised by
    /// `CamHeightOffset` once).
    fixed_eye: Option<G>,
}

#[derive(Debug, Clone, PartialEq)]
struct Cut {
    kind: Kind,
    participants: (Option<EntityId>, Option<EntityId>),
    params: Params,
    decision: Option<Decision>,
}

/// What the dialogue camera remembers across a conversation's shots: the side
/// cache, the previous dynamic angle and the shot in force. Presentation
/// only; never hashed and never saved.
#[derive(Debug, Clone, Default)]
pub struct DialogCamera {
    conversation: Option<ConversationId>,
    cache: SideCache<EntityId>,
    previous_dynamic: Option<u32>,
    seen_serial: u64,
    /// The latest directive kept the running angle-3 shot.
    held: bool,
    /// The latest directive is angle 5: the camera holds.
    hold5: bool,
    cut: Option<Cut>,
    /// See [`Params::ray_from_speaker`]: the game's, kept across conversations.
    ray_from_speaker: bool,
}

/// The dynamic camera's state for the HUD and the look runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readout {
    /// The effective angle (0 when the shot is not a speaker shot).
    pub angle: u32,
    /// The side, 0 before it is decided.
    pub side: u8,
    /// Whether the cut found the shot obstructed.
    pub obstructed: bool,
    /// Whether the camera holds (angle 5, or a repeated angle 3).
    pub hold: bool,
}

impl DialogCamera {
    /// A new cut, or the same shot again: follows `serial` and returns the
    /// participants (speaker, listener) the shot is framed on, the player and
    /// the previous speaker swapped for the reply-wait cut. A repeated
    /// angle 3 keeps the running shot and its participants.
    /// `conversation` changing clears the state.
    pub fn begin(
        &mut self,
        conversation: ConversationId,
        serial: u64,
        content: &ContentShot,
        shot: &CameraShot,
        speaker: Option<EntityId>,
        listener: Option<EntityId>,
    ) -> (Option<EntityId>, Option<EntityId>) {
        if self.conversation != Some(conversation) {
            *self = Self {
                conversation: Some(conversation),
                ray_from_speaker: self.ray_from_speaker,
                ..Self::default()
            };
        }
        if serial != self.seen_serial || self.cut.is_none() {
            self.seen_serial = serial;
            self.held = false;
            self.hold5 = false;
            let participants = if shot.reply_wait {
                (listener, speaker)
            } else {
                (speaker, listener)
            };
            let new_cut = |kind| Cut {
                kind,
                participants,
                params: Params::from_shot(shot),
                decision: None,
            };
            match content {
                ContentShot::Static(_) | ContentShot::Animated { .. } => {
                    self.previous_dynamic = None;
                    self.cut = Some(new_cut(Kind::Open));
                }
                ContentShot::Speakers(ANGLE_HOLD) => {
                    // The camera keeps its pose; the running shot and the
                    // previous dynamic angle stay as they were.
                    self.hold5 = true;
                    if self.cut.is_none() {
                        self.cut = Some(new_cut(Kind::Open));
                    }
                }
                ContentShot::Speakers(3)
                    if self.previous_dynamic == Some(3)
                        && self
                            .cut
                            .as_ref()
                            .is_some_and(|c| c.kind == Kind::Dynamic(3)) =>
                {
                    self.held = true;
                }
                ContentShot::Speakers(angle) => {
                    self.previous_dynamic = Some(*angle);
                    self.cut = Some(new_cut(Kind::Dynamic(*angle)));
                }
            }
        }
        // The snapshot may not name the speaker yet when the directive arrives (the
        // conversation is still starting): until the cut is decided, follow it.
        if let Some(cut) = self.cut.as_mut()
            && cut.decision.is_none()
            && cut.participants.0.is_none()
        {
            cut.participants = if shot.reply_wait {
                (listener, speaker)
            } else {
                (speaker, listener)
            };
        }
        self.cut.as_ref().map_or((None, None), |c| c.participants)
    }

    /// Where the collision ray starts, by the game played.
    pub fn set_ray_from_speaker(&mut self, on: bool) {
        self.ray_from_speaker = on;
    }

    /// An animated shot whose camera model or clip is missing is framed as
    /// dynamic angle 2 (the dialogue camera takes over).
    pub fn adopt_fallback(&mut self) {
        if let Some(cut) = self.cut.as_mut()
            && cut.kind == Kind::Open
        {
            cut.kind = Kind::Dynamic(2);
            self.previous_dynamic = Some(2);
        }
    }

    /// The participants of the shot in force.
    #[must_use]
    pub fn participants(&self) -> (Option<EntityId>, Option<EntityId>) {
        self.cut.as_ref().map_or((None, None), |c| c.participants)
    }

    /// The shot's effective angle, side, obstruction and hold, for the HUD.
    #[must_use]
    pub fn readout(&self) -> Readout {
        let Some(cut) = self.cut.as_ref() else {
            return Readout {
                angle: 0,
                side: 0,
                obstructed: false,
                hold: false,
            };
        };
        let angle = if self.hold5 {
            ANGLE_HOLD
        } else {
            match cut.kind {
                Kind::Open => 0,
                Kind::Dynamic(a) => a,
            }
        };
        Readout {
            angle,
            side: cut.decision.map_or(0, |d| d.side),
            obstructed: cut.decision.is_some_and(|d| d.obstructed),
            hold: self.hold5 || self.held,
        }
    }

    /// The camera for this frame, or `None` when the shot leaves the camera
    /// alone (a hold, or no speaker shot). The first call of a cut decides
    /// the side and the obstruction; later calls only re-frame from the live
    /// anchors. `camera_eye` is where the camera is now
    /// (the unhandled angle keeps it); `blocked(a, b)` is the sight test.
    pub fn pose(
        &mut self,
        speaker: Anchor,
        listener: Anchor,
        camera_eye: G,
        blocked: &mut dyn FnMut(G, G) -> bool,
    ) -> Option<Pose> {
        let Self {
            cache,
            cut,
            hold5,
            ray_from_speaker,
            ..
        } = self;
        if *hold5 {
            return None;
        }
        let cut = cut.as_mut()?;
        let Kind::Dynamic(angle) = cut.kind else {
            return None;
        };
        let p = Params {
            ray_from_speaker: *ray_from_speaker,
            ..framing_params(speaker, listener, &cut.params)
        };
        let (s, l, coincident) = anchors_of(speaker, listener, &p);
        let setup = Setup {
            s,
            l,
            params: p,
            side: 1,
        };
        // Nothing is decided while the speaker is unknown: the camera stays.
        if cut.decision.is_none() && cut.participants.0.is_none() {
            return None;
        }
        let participants = cut.participants;
        let decision = *cut.decision.get_or_insert_with(|| {
            let side = match participants {
                (Some(a), Some(b)) => cache.side(a, b, p.legacy, || probe_side(&setup, blocked)),
                _ => probe_side(&setup, blocked),
            };
            let setup = Setup { side, ..setup };
            Decision {
                side,
                obstructed: coincident || obstructed_at_cut(angle, &setup, blocked),
                fixed_eye: (!(1..=3).contains(&angle)).then(|| add(camera_eye, up(p.cam_h))),
            }
        });
        let setup = Setup {
            side: decision.side,
            ..setup
        };
        let f = frame(angle, decision.obstructed, &setup);
        let mut eye = f.eye.or(decision.fixed_eye)?;
        if p.legacy && decision.obstructed && f.eye.is_some() {
            eye = pull_in(f.target, eye, blocked);
        }
        Some(pose_of(&f, eye))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::resolve_shot;

    fn close(a: G, b: G) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
    }

    fn params() -> Params {
        Params {
            s_pb: 0.0,
            l_pb: 0.0,
            cam_h: 0.0,
            tar_h: 0.0,
            legacy: false,
            ray_from_speaker: false,
        }
    }

    /// Speaker 2 m east of the listener, both 1.5 m up.
    fn setup(params: Params, side: u8) -> Setup {
        Setup {
            s: [2.0, 0.0, 1.5],
            l: [0.0, 0.0, 1.5],
            params,
            side,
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

    fn id(n: u32) -> EntityId {
        EntityId::new(n, 0)
    }

    #[test]
    fn game_and_frontend_axes_map_as_documented() {
        assert_eq!(frontend_to_game([1.0, 2.0, 3.0]), [1.0, -3.0, 2.0]);
        assert_eq!(game_to_frontend([1.0, -3.0, 2.0]), [1.0, 2.0, 3.0]);
        // Game +90 degrees about +Z turns east (1, 0, 0) to north (0, 1, 0),
        // which is frontend -Z.
        let turned = rot_z([1.0, 0.0, 0.0], 90.0);
        assert!(close(turned, [0.0, 1.0, 0.0]));
        assert!(close(game_to_frontend(turned), [0.0, 0.0, -1.0]));
        // And it is the right-handed rotation about frontend +Y by the same
        // angle, for any vector.
        let rot_y = |v: V3, deg: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
        };
        for v in [[1.0, 0.5, -2.0], [-3.0, 2.0, 0.25], [0.0, 1.0, 1.0]] {
            for deg in [30.0, 90.0, -45.0, 180.0] {
                let via_game = game_to_frontend(rot_z(frontend_to_game(v), deg));
                let direct = rot_y(v, deg);
                assert!(
                    (0..3).all(|i| (via_game[i] - direct[i]).abs() < 1e-9),
                    "{v:?} {deg}: {via_game:?} {direct:?}"
                );
            }
        }
    }

    #[test]
    fn normalize_gives_east_for_a_tiny_vector() {
        assert_eq!(normalize([0.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
        assert_eq!(normalize([1e-7, 0.0, 0.0]), [1.0, 0.0, 0.0]);
        assert!(close(normalize([0.0, 3.0, 4.0]), [0.0, 0.6, 0.8]));
    }

    #[test]
    fn default_wide_shot_stands_side_on_and_side_2_mirrors_it() {
        // d = 2, diff = (2,0,0), T = L + 0.5 diff + (0,0,-0.4) = (1,0,1.1),
        // w = rotZ(diff, 90) = (0,2,0), E = T - 1.5 w + (0,0,0.6).
        let f = frame(3, false, &setup(params(), 1));
        assert!(close(f.target, [1.0, 0.0, 1.1]));
        assert!(close(f.eye.unwrap(), [1.0, -3.0, 1.7]));
        let f = frame(3, false, &setup(params(), 2));
        assert!(close(f.eye.unwrap(), [1.0, 3.0, 1.7]));
        assert!(close(f.target, [1.0, 0.0, 1.1]));
    }

    #[test]
    fn default_speaker_far_shot() {
        // d = 2: S' = (2,0,1.3), L' = (0,0,1.4), diff = (2,0,-0.1),
        // T = L' + 0.3 diff = (0.6,0,1.37), w = rotZ(diff, 30),
        // E = T - (0.8 w + 0.15 normalize(w)).
        let f = frame(2, false, &setup(params(), 1));
        assert!(close(f.target, [0.6, 0.0, 1.37]));
        assert!(close(f.eye.unwrap(), [-0.915_386, -0.874_906, 1.457_491]));
        let f = frame(2, false, &setup(params(), 2));
        assert!(close(f.eye.unwrap(), [-0.915_386, 0.874_906, 1.457_491]));
    }

    #[test]
    fn default_close_up_with_and_without_an_obstruction() {
        let p = Params {
            s_pb: 0.2,
            ..params()
        };
        // horiz = (1,0,0), base = (1.8,0,1.5), d_cu = 0.2,
        // T = (1.8, 0, 1.5 - 0.04 - 0.04), w = rotZ((2,0,0),30)/2,
        // E = T - 0.7 w + (0,0,0.04).
        let f = frame(1, false, &setup(p, 1));
        assert!(close(f.target, [1.8, 0.0, 1.42]));
        assert!(close(f.eye.unwrap(), [1.193_782, -0.35, 1.46]));
        // Obstructed: no pullback, the eye 0.5 m from T.
        let f = frame(1, true, &setup(p, 1));
        assert!(close(f.target, [1.8, 0.0, 1.46]));
        assert!(close(f.eye.unwrap(), [1.366_987, -0.25, 1.46]));
        // An obstructed wide shot becomes the same close-up.
        let g = frame(3, true, &setup(p, 1));
        assert_eq!(f, g);
        // Side 2 mirrors it.
        let f = frame(1, true, &setup(p, 2));
        assert!(close(f.eye.unwrap(), [1.366_987, 0.25, 1.46]));
        let eye = f.eye.unwrap();
        assert!((length(sub(eye, f.target)) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn height_offsets_move_the_eye_and_the_target_in_game_z() {
        let p = Params {
            cam_h: 0.5,
            tar_h: 0.25,
            ..params()
        };
        let f = frame(3, false, &setup(p, 1));
        assert!(close(f.target, [1.0, 0.0, 1.35]));
        assert!(close(f.eye.unwrap(), [1.0, -3.0, 2.45]));
        let f = frame(2, false, &setup(p, 1));
        assert!((f.target[2] - 1.62).abs() < 1e-9);
        let base = frame(2, false, &setup(params(), 1));
        assert!((f.eye.unwrap()[2] - base.eye.unwrap()[2] - 0.75).abs() < 1e-9);
    }

    #[test]
    fn legacy_framing_applies_the_pullbacks_inside_the_formulas() {
        let legacy = Params {
            s_pb: 0.2,
            l_pb: 0.1,
            legacy: true,
            ..params()
        };
        let at = |side| Setup {
            s: [2.0, 0.0, 1.0],
            l: [0.0, 0.0, 1.0],
            params: legacy,
            side,
        };
        // Angle 3: S' = (2,0,1.2), L' = (0,0,1.1), diff = (2,0,0.1),
        // T = (1,0,0.75), w = (0,2,0.1), E = T - 1.5 w + (0,0,0.6).
        let f = frame(3, false, &at(1));
        assert!(close(f.target, [1.0, 0.0, 0.75]));
        assert!(close(f.eye.unwrap(), [1.0, -3.0, 1.2]));
        // Angle 1: both raised by the speaker's pullback, a 3D step back,
        // E = T - 0.5 normalize(rotZ(diff, 30)).
        let f = frame(1, false, &at(1));
        assert!(close(f.target, [1.8, 0.0, 1.16]));
        assert!(close(f.eye.unwrap(), [1.366_987, -0.25, 1.16]));
        // Angle 2: d from the unraised points.
        let f = frame(2, false, &at(1));
        assert!(close(f.target, [0.6, 0.0, 1.0]));
        assert!(close(f.eye.unwrap(), [-0.915_545, -0.875, 1.0]));
        // An obstruction does not turn it into a close-up.
        assert_eq!(frame(3, true, &at(1)), frame(3, false, &at(1)));
    }

    #[test]
    fn the_unhandled_angle_has_a_target_and_no_eye() {
        let p = Params {
            tar_h: 0.3,
            ..params()
        };
        let f = frame(4, false, &setup(p, 1));
        assert_eq!(f.eye, None);
        assert!(close(f.target, [2.0, 0.0, 1.8]));
        assert!(close(f.w, rot_z([2.0, 0.0, 0.0], 30.0)));
        assert_eq!(frame(9, false, &setup(p, 1)).eye, None);
    }

    #[test]
    fn the_pose_looks_at_the_target_along_the_heading_of_w() {
        let f = frame(3, false, &setup(params(), 1));
        let eye = f.eye.unwrap();
        let pose = pose_of(&f, eye);
        assert!(close(frontend_to_game(pose.target), [1.0, 0.0, 1.1]));
        assert!(close(frontend_to_game(pose.eye), eye));
        assert_eq!(pose.up, [0.0, 1.0, 0.0]);
        assert!((pose.fov_deg - 55.0).abs() < 1e-12);
        // A height offset tilts the view but keeps the heading of w: the
        // target is then on the heading, not at T.
        let p = Params {
            cam_h: 1.0,
            ..params()
        };
        let f = frame(3, false, &setup(p, 1));
        let pose = pose_of(&f, f.eye.unwrap());
        let look = sub(frontend_to_game(pose.target), frontend_to_game(pose.eye));
        assert!(look[0].abs() < 1e-9 && look[1] > 0.0 && look[2] < 0.0);
    }

    #[test]
    fn default_anchors_are_the_hook_else_the_raised_root_legacy_ones_the_origin() {
        let a = Anchor {
            root: [1.0, 2.0, 0.0],
            hook: Some([1.0, 2.0, 1.7]),
        };
        let b = Anchor {
            root: [1.0, 2.0, 0.0],
            hook: None,
        };
        assert_eq!(anchor_point(a, 0.3, false), [1.0, 2.0, 1.7]);
        assert!(close(anchor_point(b, 0.3, false), [1.0, 2.0, 0.4]));
        // Legacy: the stored origin, hook or none, no 0.1.
        assert_eq!(anchor_point(a, 0.3, true), [1.0, 2.0, 0.0]);
        assert_eq!(anchor_point(b, 0.3, true), [1.0, 2.0, 0.0]);
    }

    /// Observed in play (Ebon Hawk, a legacy conversation, no pullback on
    /// its lines): every shot looked at the feet. A legacy pair with hooks is
    /// framed at their heads: the origin plus the hook's height, and a hooked
    /// participant's pullback is not added on top.
    #[test]
    fn a_legacy_pair_with_hooks_is_framed_at_head_height() {
        let floor = 1.8;
        let head = floor + 1.65;
        let speaker = Anchor {
            root: [0.0, -1.5, floor],
            hook: Some([0.0, -1.5, head]),
        };
        let listener = Anchor {
            root: [0.0, 0.0, floor],
            hook: Some([0.0, 0.0, head]),
        };
        let raw = Params {
            s_pb: 1.5,
            l_pb: 0.8,
            legacy: true,
            ..params()
        };
        let p = framing_params(speaker, listener, &raw);
        // The framing height is the hook's height above the origin.
        assert!(close([p.s_pb, p.l_pb, 0.0], [1.65, 1.65, 0.0]));
        assert!(p.legacy);
        let (s, l, _) = anchors_of(speaker, listener, &p);
        assert_eq!((s, l), (speaker.root, listener.root));
        for angle in [1, 2, 3] {
            let f = frame(
                angle,
                false,
                &Setup {
                    s,
                    l,
                    params: p,
                    side: 1,
                },
            );
            let eye = f.eye.unwrap();
            // Eye and target within 0.5 m of head height, nowhere near the floor.
            assert!(
                (f.target[2] - head).abs() < 0.5,
                "{angle}: target {:?}",
                f.target
            );
            assert!((eye[2] - head).abs() < 0.6, "{angle}: eye {eye:?}");
        }
        // A participant without a hook keeps its pullback as the height (provisional).
        let bare = Anchor {
            hook: None,
            ..speaker
        };
        let p = framing_params(bare, listener, &raw);
        assert!(close([p.s_pb, p.l_pb, 0.0], [1.5, 1.65, 0.0]));
        assert_eq!(anchor_point(bare, p.s_pb, true), bare.root);
        // Default mode is untouched.
        let default = Params {
            legacy: false,
            ..raw
        };
        assert_eq!(framing_params(speaker, listener, &default), default);
    }

    #[test]
    fn a_legacy_cut_with_hooks_aims_at_the_heads() {
        let mut cam = DialogCamera::default();
        let mut s = shot(2);
        s.old_hit_check = true;
        begin(&mut cam, 1, &s, 1, 2);
        let speaker = Anchor {
            root: [0.0, -1.5, 0.0],
            hook: Some([0.0, -1.5, 1.65]),
        };
        let listener = Anchor {
            root: [0.0, 0.0, 0.0],
            hook: Some([0.0, 0.0, 1.65]),
        };
        let pose = cam
            .pose(speaker, listener, [5.0, 5.0, 5.0], &mut |_, _| false)
            .unwrap();
        // Frontend Y is height.
        assert!(pose.eye[1] > 1.2 && pose.target[1] > 1.2, "{pose:?}");
    }

    #[test]
    fn coincident_participants_move_the_listener_and_obstruct() {
        let a = Anchor {
            root: [4.0, 4.0, 0.0],
            hook: None,
        };
        let (s, l, coincident) = anchors_of(a, a, &params());
        assert!(coincident);
        assert!(close(l, add(s, COINCIDENT_SHIFT)));
        let b = Anchor {
            root: [4.0, 4.0, 0.001],
            hook: None,
        };
        assert!(!anchors_of(a, b, &params()).2);
    }

    /// A wall: anything reaching `y > 2` (or `y < -2`) is blocked.
    fn wall_north(a: G, b: G) -> bool {
        a[1].max(b[1]) > 2.0
    }

    fn wall_south(a: G, b: G) -> bool {
        a[1].min(b[1]) < -2.0
    }

    #[test]
    fn the_side_with_fewer_blocked_rays_wins_and_ties_give_side_2() {
        let s = setup(params(), 1);
        // Side 2 stands north: a wall there blocks its angle-3 rays (3 of
        // them), side 1 stays clear.
        assert_eq!(probe_side(&s, &mut wall_north), 1);
        // The wall south blocks side 1.
        assert_eq!(probe_side(&s, &mut wall_south), 2);
        // Nothing blocked: 0 = 0 gives side 2.
        assert_eq!(probe_side(&s, &mut |_, _| false), 2);
        // Everything blocked: equal again.
        assert_eq!(probe_side(&s, &mut |_, _| true), 2);
    }

    #[test]
    fn an_entry_without_animation_has_no_pullback() {
        // No `Animation`: no range read, so Talk_Normal's 0.
        let p = Params::from_shot(&shot(3));
        assert_eq!((p.s_pb, p.l_pb), (0.0, 0.0));
        // A range of 0.001 m or less, either sign, is exactly 0; more is kept.
        for mm in [1, -1, 0] {
            let mut s = shot(3);
            s.speaker_pullback_mm = Some(mm);
            s.listener_pullback_mm = Some(mm);
            let p = Params::from_shot(&s);
            assert_eq!((p.s_pb, p.l_pb), (0.0, 0.0), "{mm} mm");
        }
        let mut s = shot(3);
        s.speaker_pullback_mm = Some(2);
        s.listener_pullback_mm = Some(-500);
        let p = Params::from_shot(&s);
        assert_eq!((p.s_pb, p.l_pb), (0.002, -0.5));
    }

    #[test]
    fn a_default_wide_cut_casts_three_rays_a_legacy_one() {
        // Camera mode 3: centre plus the two offset rays, all to the candidate eye. The legacy
        // pair keeps the centre ray alone, in every angle.
        for legacy in [false, true] {
            let s = setup(Params { legacy, ..params() }, 1);
            let f = frame(3, false, &s);
            let rays = sight_rays(3, &s, &f);
            assert_eq!(rays.len(), if legacy { 1 } else { 3 });
            let eye = f.eye.expect("an eye");
            assert!(rays.iter().all(|r| r.1 == eye));
            if legacy {
                assert_eq!(rays[0].0, legacy_ray_origin(&s));
            } else {
                assert_eq!(rays[0].0, f.target);
                assert_eq!((rays[1].0, rays[2].0), (s.s, s.l));
            }
            let mut calls = 0;
            let _ = obstructed_at_cut(3, &s, &mut |_, _| {
                calls += 1;
                false
            });
            assert_eq!(calls, rays.len());
        }
    }

    /// Neutral example: roots at Z = 0, framing heights 1.6 and 1.4:
    /// the collision ray starts at Z = 1.8, midway between the roots in the plane.
    #[test]
    fn the_legacy_ray_starts_at_the_lifted_midpoint_plus_the_heights() {
        let p = Params {
            s_pb: 1.6,
            l_pb: 1.4,
            legacy: true,
            ..params()
        };
        let s = Setup {
            s: [2.0, 0.0, 0.0],
            l: [0.0, 4.0, 0.0],
            params: p,
            side: 1,
        };
        assert!(close(legacy_ray_origin(&s), [1.0, 2.0, 1.8]));
        // Equal heights reduce it to the lifted midpoint plus h1.
        let q = Params { l_pb: 1.6, ..p };
        let s = Setup { params: q, ..s };
        assert!(close(legacy_ray_origin(&s), [1.0, 2.0, 1.7]));
    }

    #[test]
    fn legacy_probing_casts_only_the_target_to_eye_ray() {
        let legacy = Params {
            legacy: true,
            ..params()
        };
        let s = setup(legacy, 1);
        let f = frame(3, false, &s);
        assert_eq!(sight_rays(3, &s, &f).len(), 1);
        let d = setup(params(), 1);
        let f = frame(3, false, &d);
        assert_eq!(sight_rays(3, &d, &f).len(), 3);
        let f = frame(2, false, &d);
        assert_eq!(sight_rays(2, &d, &f).len(), 1);
    }

    /// KotOR II: the ray starts at the speaker, so a wall right round the speaker
    /// blocks the shot even where target and eye both lie in the open (a call
    /// with someone far outside the rooms).
    #[test]
    fn a_ray_from_the_speaker_sees_the_wall_between_speaker_and_eye() {
        for legacy in [false, true] {
            let p = Params {
                legacy,
                ray_from_speaker: true,
                ..params()
            };
            let far = Setup {
                l: [90.0, 0.0, 0.0],
                ..setup(p, 1)
            };
            // The room of the speaker ends 5 m from it.
            let mut wall =
                |a: G, b: G| (length(sub(a, far.s)) < 5.0) != (length(sub(b, far.s)) < 5.0);
            assert!(obstructed_at_cut(2, &far, &mut wall));
            let aim = Setup {
                params: Params {
                    ray_from_speaker: false,
                    ..p
                },
                ..far
            };
            assert!(!obstructed_at_cut(2, &aim, &mut wall), "legacy {legacy}");
            let f = frame(3, false, &far);
            assert_eq!(sight_rays(3, &far, &f).len(), if legacy { 1 } else { 3 });
        }
    }

    #[test]
    fn a_blocked_cut_is_obstructed() {
        let s = setup(params(), 1);
        assert!(obstructed_at_cut(3, &s, &mut wall_south));
        assert!(!obstructed_at_cut(3, &s, &mut wall_north));
        // The close-up's eye is only 0.35 m south: clear of that wall.
        assert!(!obstructed_at_cut(1, &s, &mut wall_south));
        assert!(!obstructed_at_cut(4, &s, &mut |_, _| true));
    }

    #[test]
    fn the_legacy_eye_stops_0_1_m_short_of_the_first_hit() {
        // Target (1,0,1.1) to eye (1,-3,1.7); the wall at y = -2 is hit at
        // t = 2/3, (1,-2,1.5).
        let target = [1.0, 0.0, 1.1];
        let eye = [1.0, -3.0, 1.7];
        let hit = first_hit(target, eye, &mut wall_south).unwrap();
        assert!(close(hit, [1.0, -2.0, 1.5]));
        let pulled = pull_in(target, eye, &mut wall_south);
        let d = length(sub(hit, pulled));
        assert!((d - 0.1).abs() < 1e-4, "{d}");
        assert!(close(pulled, [1.0, -1.901_942, 1.480_388]));
        // A clear segment is left alone.
        assert_eq!(pull_in(target, eye, &mut |_, _| false), eye);
    }

    #[test]
    fn the_cache_keeps_four_pairs_and_wraps_round_robin() {
        let mut cache = SideCache::<u32>::default();
        let probes = std::cell::Cell::new(0);
        let ask = |cache: &mut SideCache<u32>, a, b| {
            cache.side(a, b, false, || {
                probes.set(probes.get() + 1);
                1
            })
        };
        for pair in 0..4 {
            assert_eq!(ask(&mut cache, pair, 100), 1);
        }
        assert_eq!(probes.get(), 4);
        // All four hit.
        for pair in 0..4 {
            assert_eq!(ask(&mut cache, pair, 100), 1);
        }
        assert_eq!(probes.get(), 4);
        // A fifth evicts slot 0, the first pair.
        assert_eq!(ask(&mut cache, 4, 100), 1);
        assert_eq!(probes.get(), 5);
        assert_eq!(ask(&mut cache, 1, 100), 1);
        assert_eq!(probes.get(), 5);
        assert_eq!(ask(&mut cache, 0, 100), 1);
        assert_eq!(probes.get(), 6);
    }

    #[test]
    fn a_swapped_pair_inverts_the_side_in_default_mode_only() {
        let mut cache = SideCache::<u32>::default();
        assert_eq!(cache.side(1, 2, false, || 1), 1);
        assert_eq!(cache.side(2, 1, false, || unreachable!()), 2);
        assert_eq!(cache.side(1, 2, false, || unreachable!()), 1);
        let mut legacy = SideCache::<u32>::default();
        assert_eq!(legacy.side(1, 2, true, || 2), 2);
        assert_eq!(legacy.side(2, 1, true, || unreachable!()), 2);
    }

    // ---- the state machine ----

    fn anchor(x: f64, y: f64) -> Anchor {
        Anchor {
            root: [x, y, 0.0],
            hook: Some([x, y, 1.5]),
        }
    }

    fn begin(
        cam: &mut DialogCamera,
        serial: u64,
        shot: &CameraShot,
        s: u32,
        l: u32,
    ) -> (Option<EntityId>, Option<EntityId>) {
        let content = resolve_shot(shot, &[]);
        cam.begin(
            ConversationId(1),
            serial,
            &content,
            shot,
            Some(id(s)),
            Some(id(l)),
        )
    }

    fn pose_of_cam(cam: &mut DialogCamera) -> Option<Pose> {
        cam.pose(
            anchor(2.0, 0.0),
            anchor(0.0, 0.0),
            [9.0, 9.0, 9.0],
            &mut |_, _| false,
        )
    }

    #[test]
    fn a_dynamic_cut_decides_once_and_tracks_every_frame() {
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &shot(3), 1, 2);
        let first = pose_of_cam(&mut cam).expect("a pose");
        assert_eq!(cam.readout().angle, 3);
        // No sight problem, so side 2 (a tie); the eye stands north.
        assert_eq!(cam.readout().side, 2);
        assert!(!cam.readout().obstructed);
        assert!(frontend_to_game(first.eye)[1] > 2.0);
        // The speaker walks: the eye follows, the side stays.
        let moved = cam
            .pose(anchor(2.0, 1.0), anchor(0.0, 0.0), [0.0; 3], &mut |a, b| {
                wall_north(a, b)
            })
            .expect("a pose");
        assert_eq!(cam.readout().side, 2);
        assert!((frontend_to_game(moved.eye)[1] - frontend_to_game(first.eye)[1]).abs() > 0.1);
    }

    #[test]
    fn angle_5_holds_and_with_no_pose_leaves_the_camera() {
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &shot(5), 1, 2);
        assert!(pose_of_cam(&mut cam).is_none());
        assert_eq!(cam.readout().angle, 5);
        assert!(cam.readout().hold);
        // A hold does not break the running angle 3 below.
        begin(&mut cam, 2, &shot(3), 1, 2);
        assert!(pose_of_cam(&mut cam).is_some());
        begin(&mut cam, 3, &shot(5), 1, 2);
        assert!(pose_of_cam(&mut cam).is_none());
        // ... and the 3 after the hold is still a repeat of the running 3.
        let kept = begin(&mut cam, 4, &shot(3), 2, 1);
        assert_eq!(kept, (Some(id(1)), Some(id(2))));
        assert!(cam.readout().hold);
    }

    #[test]
    fn a_second_angle_3_in_a_row_keeps_the_running_shot() {
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &shot(3), 1, 2);
        let a = pose_of_cam(&mut cam).unwrap();
        let before = cam.readout();
        // The next node is a 3 too, from the other side of the pair: the
        // running shot (its participants, side and obstruction) stays.
        let swapped = begin(&mut cam, 2, &shot(3), 2, 1);
        assert_eq!(swapped, (Some(id(1)), Some(id(2))));
        let now = cam.readout();
        assert!(now.hold && !before.hold);
        assert_eq!(
            (now.angle, now.side, now.obstructed),
            (before.angle, before.side, before.obstructed)
        );
        let b = pose_of_cam(&mut cam).unwrap();
        assert_eq!(a, b);
        // Another angle breaks the run; then a 3 is a new shot.
        begin(&mut cam, 3, &shot(2), 2, 1);
        assert_eq!(cam.readout().angle, 2);
        let fresh = begin(&mut cam, 4, &shot(3), 2, 1);
        assert_eq!(fresh, (Some(id(2)), Some(id(1))));
        // A placed or animated shot between breaks it too.
        begin(&mut cam, 5, &shot(3), 2, 1);
        let mut animated = shot(4);
        animated.model = Some("cam".into());
        animated.animation = Some(1200);
        begin(&mut cam, 6, &animated, 2, 1);
        assert_eq!(cam.readout().angle, 0);
        let again = begin(&mut cam, 7, &shot(3), 1, 2);
        assert_eq!(again, (Some(id(1)), Some(id(2))));
    }

    #[test]
    fn the_cycled_angle_replaces_an_authored_zero() {
        let mut s = shot(0);
        s.cycled_angle = Some(1);
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &s, 1, 2);
        assert_eq!(cam.readout().angle, 1);
    }

    #[test]
    fn the_unhandled_angle_keeps_the_eye_it_found_and_raises_it_once() {
        let mut s = shot(4);
        s.camera_height_offset_mm = Some(500);
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &s, 1, 2);
        let first = cam
            .pose(
                anchor(2.0, 0.0),
                anchor(0.0, 0.0),
                [5.0, 6.0, 1.0],
                &mut |_, _| false,
            )
            .unwrap();
        assert!(close(frontend_to_game(first.eye), [5.0, 6.0, 1.5]));
        // Later frames keep that eye whatever the camera does.
        let later = cam
            .pose(
                anchor(2.0, 1.0),
                anchor(0.0, 0.0),
                [8.0, 8.0, 8.0],
                &mut |_, _| false,
            )
            .unwrap();
        assert!(close(frontend_to_game(later.eye), [5.0, 6.0, 1.5]));
    }

    #[test]
    fn a_swapped_pair_in_a_later_shot_takes_the_other_world_side() {
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &shot(2), 1, 2);
        let a = pose_of_cam(&mut cam).unwrap();
        assert_eq!(cam.readout().side, 2);
        // The same pair the other way round (the reply-wait cut): side 1.
        let mut reply = shot(2);
        reply.reply_wait = true;
        let (s, l) = begin(&mut cam, 2, &reply, 1, 2);
        assert_eq!((s, l), (Some(id(2)), Some(id(1))));
        let b = cam
            .pose(anchor(0.0, 0.0), anchor(2.0, 0.0), [0.0; 3], &mut |_, _| {
                false
            })
            .unwrap();
        assert_eq!(cam.readout().side, 1);
        // Same side of the line of action: both eyes are north of it... the
        // swap flips w, the inversion flips it back.
        let (ea, eb) = (frontend_to_game(a.eye), frontend_to_game(b.eye));
        assert!(ea[1] * eb[1] > 0.0, "{ea:?} {eb:?}");
    }

    #[test]
    fn a_legacy_conversation_keeps_the_side_on_a_swapped_pair() {
        let mut cam = DialogCamera::default();
        let mut s = shot(2);
        s.old_hit_check = true;
        begin(&mut cam, 1, &s, 1, 2);
        // The north is walled: side 1 (south) wins.
        let mut wall = wall_north;
        cam.pose(anchor(2.0, 0.0), anchor(0.0, 0.0), [0.0; 3], &mut wall)
            .unwrap();
        assert_eq!(cam.readout().side, 1);
        // The reply-wait cut swaps the pair: legacy mode does not invert.
        let mut reply = shot(2);
        reply.old_hit_check = true;
        reply.reply_wait = true;
        begin(&mut cam, 2, &reply, 1, 2);
        cam.pose(anchor(0.0, 0.0), anchor(2.0, 0.0), [0.0; 3], &mut wall)
            .unwrap();
        assert_eq!(cam.readout().side, 1);
    }

    #[test]
    fn a_legacy_obstructed_cut_pulls_the_eye_in_every_frame() {
        let mut cam = DialogCamera::default();
        let mut s = shot(3);
        s.old_hit_check = true;
        begin(&mut cam, 1, &s, 1, 2);
        // Both sides blocked by a wall that crosses everything: equal hits
        // give side 2; the cut is obstructed, the angle stays 3.
        let mut wall = |a: G, b: G| a[1].abs().max(b[1].abs()) > 2.0;
        let pose = cam
            .pose(anchor(2.0, 0.0), anchor(0.0, 0.0), [0.0; 3], &mut wall)
            .unwrap();
        assert!(cam.readout().obstructed);
        assert_eq!(cam.readout().angle, 3);
        let eye = frontend_to_game(pose.eye);
        assert!(eye[1].abs() < 2.0, "{eye:?}");
        // The next frame pulls in again from the live anchors.
        let again = cam
            .pose(anchor(2.0, 0.0), anchor(0.0, 0.0), [0.0; 3], &mut wall)
            .unwrap();
        assert_eq!(pose, again);
    }

    #[test]
    fn a_default_obstructed_cut_becomes_the_close_up_and_stays_one() {
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &shot(3), 1, 2);
        // The south wall blocks side 1, so side 2 is chosen and is clear;
        // block both to obstruct.
        let mut wall = |a: G, b: G| a[1].abs().max(b[1].abs()) > 2.0;
        let pose = cam
            .pose(anchor(2.0, 0.0), anchor(0.0, 0.0), [0.0; 3], &mut wall)
            .unwrap();
        assert!(cam.readout().obstructed);
        let eye = frontend_to_game(pose.eye);
        // The close-up: the eye 0.5 m from T, no pull-in later.
        assert!((eye[1].abs() - 0.25).abs() < 1e-6, "{eye:?}");
        let later = cam
            .pose(anchor(2.0, 0.0), anchor(0.0, 0.0), [0.0; 3], &mut |_, _| {
                false
            })
            .unwrap();
        assert_eq!(pose, later);
    }

    #[test]
    fn nothing_is_decided_until_the_snapshot_names_the_speaker() {
        let mut cam = DialogCamera::default();
        let s = shot(3);
        let content = resolve_shot(&s, &[]);
        let named = |cam: &mut DialogCamera, speaker, listener| {
            cam.begin(ConversationId(1), 1, &content, &s, speaker, listener)
        };
        assert_eq!(named(&mut cam, None, None), (None, None));
        assert!(pose_of_cam(&mut cam).is_none());
        assert_eq!(cam.readout().side, 0);
        // The same directive again, now with its speaker: the cut is made.
        let got = named(&mut cam, Some(id(1)), Some(id(2)));
        assert_eq!(got, (Some(id(1)), Some(id(2))));
        assert!(pose_of_cam(&mut cam).is_some());
        assert_eq!(cam.readout().side, 2);
        // Once decided, a later snapshot does not move the participants.
        let again = named(&mut cam, Some(id(7)), Some(id(8)));
        assert_eq!(again, (Some(id(1)), Some(id(2))));
    }

    #[test]
    fn a_new_conversation_clears_the_cache_and_the_run() {
        let mut cam = DialogCamera::default();
        begin(&mut cam, 1, &shot(3), 1, 2);
        pose_of_cam(&mut cam);
        let content = resolve_shot(&shot(3), &[]);
        let s = shot(3);
        let (a, _) = cam.begin(ConversationId(2), 2, &content, &s, Some(id(5)), Some(id(6)));
        // Not a repeated 3: the conversation changed.
        assert_eq!(a, Some(id(5)));
        assert!(cam.readout().side == 0);
    }
}
