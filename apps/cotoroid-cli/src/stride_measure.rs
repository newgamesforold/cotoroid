// SPDX-License-Identifier: GPL-3.0-or-later

//! Stride measurement of creature locomotion clips (review item
//! E4): does a `walk`/`run`/`cwalk`/`crun` clip translate its root, and what
//! ground speed does the authored stride imply?
//!
//! The pose of a clip is evaluated the way the asset converter writes it
//! (`cotoroid_assets::model`): a position key is an offset from the node's
//! rest position, scaled by the child model's `animation_scale` when the clip
//! is inherited from a supermodel; an orientation key is absolute; a node
//! without a track keeps its rest pose; values are linear (orientation:
//! slerp) and hold their ends. The scale controller is ignored.
//!
//! # Method
//!
//! A foot that is planted moves backwards, relative to the model root, at the
//! creature's ground speed. So for every foot node (a bone whose name holds
//! `foot` and not `toe`):
//!
//! 1. sample its model-space position at `samples` instants over one cycle;
//! 2. project the horizontal position on the principal horizontal axis of all
//!    feet (a 2x2 principal component, no trigonometry);
//! 3. call the samples whose height is within [`STANCE_HEIGHT_FRACTION`] of the
//!    foot's height range above its lowest point the stance, and take the
//!    longest cyclic run of them;
//! 4. take the median per-sample step of the axis coordinate over that run (a
//!    robust slope: the few samples at the run's edges, where the foot is
//!    leaving or touching the ground, cannot bend it). The speed is its
//!    absolute value over the sample interval.
//!
//! The speed of the clip is the median over the feet. Two checks accompany
//! it: the slope over the longest swing run must have the opposite sign (the
//! foot comes back forward), and the spread across the feet is reported. The
//! ground distance of one cycle (`speed * clip length`) is the stride length
//! per cycle; because a foot is down only for the duty factor of the cycle,
//! this is the foot's stance excursion divided by the duty factor, not the
//! foot's total excursion.
//!
//! Root translation is measured separately: the world position of the model
//! root node and of the clip's animation-root node, and of the body (the
//! deepest common ancestor of the feet), at the start and end of the clip.
//!
//! Nothing here contains game data; the tests build their models by hand.

use cotoroid_assets::math::{Mat4, quat_slerp};
use cotoroid_formats::mdl::{Animation, CONTROLLER_ORIENTATION, CONTROLLER_POSITION, Mdl};

/// A stance sample is one whose foot height is at most this fraction of the
/// foot's height range above its lowest sample.
///
/// On the creature clips of the K1CP profile the estimate is flat for
/// fractions of 0.02 to 0.08 (the foot is planted and the ankle moves back at
/// a constant speed) and falls from 0.12 on, when the window takes in the
/// roll-off of the foot. 0.05 sits in the middle of the plateau; the
/// `--stance-fraction` flag of `stride` reruns the report with another value.
pub const STANCE_HEIGHT_FRACTION: f64 = 0.05;

/// A foot whose height range is below this (model units, metres) never
/// leaves the ground, so it has no stance to find.
pub const MIN_HEIGHT_RANGE: f64 = 0.01;

/// A foot whose horizontal travel is below this never strides.
pub const MIN_TRAVEL: f64 = 0.02;

/// Horizontal travel of a root-like node above which the clip is said to
/// translate it (metres).
pub const ROOT_MOVES_THRESHOLD: f64 = 0.05;

/// Why a clip gave no stride speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skip {
    /// The model has no foot bone.
    NoFeet,
    /// No foot travels horizontally.
    FeetStatic,
    /// No foot has a stance (it never rises, or no run of low samples).
    NoStance,
    /// The clip is empty or its length is not positive.
    NoLength,
}

impl Skip {
    /// A short label for reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::NoFeet => "no foot bone",
            Self::FeetStatic => "feet do not travel",
            Self::NoStance => "no stance found",
            Self::NoLength => "no length",
        }
    }
}

/// Root translation of a clip, horizontal distances in metres.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RootMotion {
    /// The clip has a position track on the model root or the animation root.
    pub root_position_track: bool,
    /// The largest horizontal distance start to end of the model root and the
    /// animation root.
    pub root_net: f64,
    /// The largest horizontal travel (distance from the start position) of
    /// those two nodes over the cycle.
    pub root_range: f64,
    /// The same two numbers for the body (the common ancestor of the feet);
    /// zero when there are no feet.
    pub body_net: f64,
    /// See `body_net`.
    pub body_range: f64,
}

impl RootMotion {
    /// True when the model root or the animation root travels more than
    /// [`ROOT_MOVES_THRESHOLD`] over the cycle.
    #[must_use]
    pub fn root_moves(&self) -> bool {
        self.root_range > ROOT_MOVES_THRESHOLD
    }
}

/// The stride speed of a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stride {
    /// Feet found.
    pub feet: usize,
    /// Feet that gave a speed.
    pub feet_valid: usize,
    /// Ground speed in metres per second (median over the valid feet).
    pub speed_mps: f64,
    /// `(max - min) / median` of the per-foot speeds.
    pub spread: f64,
    /// Median stance fraction of the cycle.
    pub duty: f64,
    /// Ground distance of one cycle in metres (`speed * length`).
    pub stride_m: f64,
    /// Every valid foot's swing runs the other way.
    pub consistent: bool,
}

/// One measured clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipMeasure {
    /// Clip length in seconds.
    pub length_s: f64,
    /// Root translation.
    pub root: RootMotion,
    /// The stride, or why there is none.
    pub stride: Result<Stride, Skip>,
}

/// Time-stamped keys of one node's track, if the clip has one.
type Keys<const N: usize> = Option<Vec<(f32, [f32; N])>>;

/// Per model node, the keys of one clip.
struct Tracks {
    pos: Vec<Keys<3>>,
    /// Quaternions as `[x, y, z, w]`.
    rot: Vec<Keys<4>>,
}

fn times_valid(times: &[f32]) -> bool {
    !times.is_empty()
        && times.iter().all(|t| t.is_finite() && *t >= 0.0)
        && times.windows(2).all(|w| w[1] > w[0])
}

fn build_tracks(model: &Mdl, clip: &Animation) -> Tracks {
    let n = model.nodes.len();
    let mut tracks = Tracks {
        pos: vec![None; n],
        rot: vec![None; n],
    };
    for track in &clip.nodes {
        let Some(target) = model
            .nodes
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(&track.name))
        else {
            continue;
        };
        for c in &track.controllers {
            if !times_valid(&c.times) {
                continue;
            }
            match c.type_id {
                CONTROLLER_POSITION => {
                    if let Some(keys) = c.vector_keys() {
                        tracks.pos[target] = Some(keys);
                    }
                }
                CONTROLLER_ORIENTATION => {
                    if let Some(keys) = c.orientation_keys() {
                        tracks.rot[target] = Some(
                            keys.iter()
                                .map(|k| {
                                    let [w, x, y, z] = k.quaternion;
                                    (k.time, [x, y, z, w])
                                })
                                .collect(),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    tracks
}

/// The keys around `t` (ends held) and the blend factor.
fn bracket<T>(keys: &[(f32, T)], t: f32) -> (usize, usize, f32) {
    let right = keys.iter().take_while(|(kt, _)| *kt <= t).count();
    if right == 0 {
        return (0, 0, 0.0);
    }
    if right == keys.len() {
        return (right - 1, right - 1, 0.0);
    }
    let left = right - 1;
    let span = keys[right].0 - keys[left].0;
    (left, right, (t - keys[left].0) / span)
}

fn sample_pos(keys: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    let (l, r, a) = bracket(keys, t);
    std::array::from_fn(|i| keys[l].1[i] * (1.0 - a) + keys[r].1[i] * a)
}

fn sample_rot(keys: &[(f32, [f32; 4])], t: f32) -> [f32; 4] {
    let (l, r, a) = bracket(keys, t);
    quat_slerp(keys[l].1, keys[r].1, a)
}

/// The model-space transform of every node at time `t` of the clip.
fn world_transforms(model: &Mdl, tracks: &Tracks, scale: f32, t: f32) -> Vec<Mat4> {
    let n = model.nodes.len();
    let mut local = Vec::with_capacity(n);
    for (i, node) in model.nodes.iter().enumerate() {
        let rest = node.position;
        let pos = match &tracks.pos[i] {
            Some(keys) => {
                let d = sample_pos(keys, t);
                [
                    rest[0] + d[0] * scale,
                    rest[1] + d[1] * scale,
                    rest[2] + d[2] * scale,
                ]
            }
            None => rest,
        };
        let rot = match &tracks.rot[i] {
            Some(keys) => sample_rot(keys, t),
            None => {
                let [w, x, y, z] = node.orientation;
                [x, y, z, w]
            }
        };
        local.push(Mat4::from_trs(pos, rot, [1.0; 3]));
    }
    let mut world: Vec<Option<Mat4>> = vec![None; n];
    for start in 0..n {
        world_of(start, model, &local, &mut world, 0);
    }
    world
        .into_iter()
        .map(|m| m.unwrap_or(Mat4::IDENTITY))
        .collect()
}

/// The memoised model-space transform of node `i`. A parent loop (not
/// produced by the reader) is cut at depth `n`.
fn world_of(
    i: usize,
    model: &Mdl,
    local: &[Mat4],
    world: &mut [Option<Mat4>],
    depth: usize,
) -> Mat4 {
    if let Some(m) = world[i] {
        return m;
    }
    let m = match model.nodes[i].parent {
        Some(p) if p < local.len() && depth < local.len() => {
            world_of(p, model, local, world, depth + 1).mul(&local[i])
        }
        _ => local[i],
    };
    world[i] = Some(m);
    m
}

fn translation(m: &Mat4) -> [f64; 3] {
    [m.0[12], m.0[13], m.0[14]]
}

/// True for a foot bone name: it holds `foot` and is not a toe or the tip of
/// a foot (`foott`, `foottip`). In the creature skeletons the leg bones are
/// the skinned mesh nodes themselves, so the node type is not tested.
#[must_use]
pub fn is_foot_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("foot") && !name.contains("foott") && !name.contains("toe")
}

fn is_foot(node: &cotoroid_formats::mdl::Node) -> bool {
    is_foot_name(&node.name)
}

fn ancestors(model: &Mdl, mut i: usize) -> Vec<usize> {
    let mut out = vec![i];
    while let Some(p) = model.nodes[i].parent {
        if p >= model.nodes.len() || out.len() > model.nodes.len() {
            break;
        }
        out.push(p);
        i = p;
    }
    out.reverse();
    out
}

/// The deepest node that is an ancestor of (or is) every node in `nodes`.
fn common_ancestor(model: &Mdl, nodes: &[usize]) -> Option<usize> {
    let first = ancestors(model, *nodes.first()?);
    let mut depth = first.len();
    for &n in &nodes[1..] {
        let other = ancestors(model, n);
        let common = first.iter().zip(&other).take_while(|(a, b)| a == b).count();
        depth = depth.min(common);
    }
    (depth > 0).then(|| first[depth - 1])
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// The principal horizontal axis (unit vector) of the points, or `None` for
/// fewer than two distinct points. A 2x2 symmetric eigenproblem, solved
/// without trigonometry.
fn principal_axis(points: &[[f64; 3]]) -> Option<[f64; 2]> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p[0]).sum::<f64>() / n;
    let my = points.iter().map(|p| p[1]).sum::<f64>() / n;
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    for p in points {
        let (dx, dy) = (p[0] - mx, p[1] - my);
        a += dx * dx;
        b += dx * dy;
        c += dy * dy;
    }
    let half_diff = (a - c) / 2.0;
    let lambda = f64::midpoint(a, c) + (half_diff * half_diff + b * b).sqrt();
    let (vx, vy) = if b.abs() > 1e-12 {
        (lambda - c, b)
    } else if a >= c {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let len = (vx * vx + vy * vy).sqrt();
    (len > 1e-12).then_some([vx / len, vy / len])
}

/// Longest cyclic run of `true` in `mask` as `(start, length)`; `None` when
/// there is none. A run covering the whole cycle has length `mask.len()`.
fn longest_run(mask: &[bool]) -> Option<(usize, usize)> {
    let n = mask.len();
    if n == 0 || !mask.iter().any(|&m| m) {
        return None;
    }
    if mask.iter().all(|&m| m) {
        return Some((0, n));
    }
    let mut best = (0, 0);
    let mut run_start = 0;
    let mut run_len = 0;
    for k in 0..2 * n {
        if mask[k % n] {
            if run_len == 0 {
                run_start = k;
            }
            run_len += 1;
            if run_len > best.1 && run_len < n {
                best = (run_start % n, run_len);
            }
        } else {
            run_len = 0;
        }
    }
    (best.1 > 0).then_some(best)
}

/// The median per-sample step of `y` over the cyclic run: a robust slope that
/// a few samples at the edge of the run (where the foot is leaving or
/// touching the ground) cannot bend the way a least-squares fit would.
fn run_slope(y: &[f64], start: usize, len: usize) -> Option<f64> {
    if len < 3 {
        return None;
    }
    let n = y.len();
    let steps: Vec<f64> = (0..len - 1)
        .map(|k| y[(start + k + 1) % n] - y[(start + k) % n])
        .collect();
    median(&steps)
}

/// The median of a non-empty slice (mean of the middle pair when even).
#[must_use]
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    Some(if v.len() % 2 == 1 {
        v[mid]
    } else {
        f64::midpoint(v[mid - 1], v[mid])
    })
}

/// One foot's speed and duty from its sampled trajectory.
fn foot_speed(
    traj: &[[f64; 3]],
    axis: [f64; 2],
    dt: f64,
    stance_fraction: f64,
) -> Option<(f64, f64, bool)> {
    let u: Vec<f64> = traj
        .iter()
        .map(|p| p[0] * axis[0] + p[1] * axis[1])
        .collect();
    let z: Vec<f64> = traj.iter().map(|p| p[2]).collect();
    let (u_min, u_max) = u
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    if u_max - u_min < MIN_TRAVEL {
        return None;
    }
    let (z_min, z_max) = z
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    if z_max - z_min < MIN_HEIGHT_RANGE {
        return None;
    }
    let limit = z_min + stance_fraction * (z_max - z_min);
    let stance: Vec<bool> = z.iter().map(|&h| h <= limit).collect();
    let (start, len) = longest_run(&stance)?;
    let slope = run_slope(&u, start, len)?;
    let swing: Vec<bool> = stance.iter().map(|&s| !s).collect();
    let consistent = longest_run(&swing)
        .and_then(|(s, l)| run_slope(&u, s, l))
        .is_none_or(|sw| sw * slope < 0.0);
    Some((slope.abs() / dt, len as f64 / traj.len() as f64, consistent))
}

/// Sampling parameters of [`measure_clip`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Samples per clip cycle.
    pub samples: usize,
    /// The stance height fraction (see [`STANCE_HEIGHT_FRACTION`]).
    pub stance_fraction: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            samples: 240,
            stance_fraction: STANCE_HEIGHT_FRACTION,
        }
    }
}

/// Measures one clip of `model`. `scale` is the position scale (the model's
/// `animation_scale` for an inherited clip, 1 for the model's own).
#[must_use]
pub fn measure_clip(model: &Mdl, clip: &Animation, scale: f32, params: Params) -> ClipMeasure {
    let length = f64::from(clip.length);
    let samples = params.samples.max(8);
    let feet: Vec<usize> = (0..model.nodes.len())
        .filter(|&i| is_foot(&model.nodes[i]))
        .collect();
    let mut root = RootMotion::default();
    if !(length.is_finite() && length > 0.0) {
        return ClipMeasure {
            length_s: length,
            root,
            stride: Err(Skip::NoLength),
        };
    }
    let tracks = build_tracks(model, clip);

    // Root-like nodes: the model root and the animation root.
    let mut root_nodes = vec![0_usize];
    let anim_root = clip.anim_root.trim();
    if let Some(i) = model
        .nodes
        .iter()
        .position(|n| n.name.eq_ignore_ascii_case(anim_root))
        && i != 0
        && !anim_root.is_empty()
    {
        root_nodes.push(i);
    }
    root.root_position_track = root_nodes.iter().any(|&i| tracks.pos[i].is_some());
    let body = common_ancestor(model, &feet);

    // Sample one cycle (t = 0 .. length exclusive) and the end point.
    let mut tracked: Vec<usize> = root_nodes.clone();
    tracked.extend(&feet);
    tracked.extend(body);
    let positions_at = |t: f32| -> Vec<[f64; 3]> {
        let w = world_transforms(model, &tracks, scale, t);
        tracked.iter().map(|&i| translation(&w[i])).collect()
    };
    let dt = length / samples as f64;
    let mut series: Vec<Vec<[f64; 3]>> = vec![Vec::with_capacity(samples + 1); tracked.len()];
    for k in 0..=samples {
        let t = (k as f64 * dt) as f32;
        for (s, p) in series.iter_mut().zip(positions_at(t)) {
            s.push(p);
        }
    }
    let travel = |s: &[[f64; 3]]| -> (f64, f64) {
        let net = horizontal(s[s.len() - 1], s[0]);
        let range = s.iter().map(|p| horizontal(*p, s[0])).fold(0.0, f64::max);
        (net, range)
    };
    for s in &series[..root_nodes.len()] {
        let (net, range) = travel(s);
        root.root_net = root.root_net.max(net);
        root.root_range = root.root_range.max(range);
    }
    if body.is_some() {
        let (net, range) = travel(&series[series.len() - 1]);
        root.body_net = net;
        root.body_range = range;
    }

    if feet.is_empty() {
        return ClipMeasure {
            length_s: length,
            root,
            stride: Err(Skip::NoFeet),
        };
    }
    let foot_series = &series[root_nodes.len()..root_nodes.len() + feet.len()];
    let cycle: Vec<&[[f64; 3]]> = foot_series.iter().map(|s| &s[..samples]).collect();
    let all_points: Vec<[f64; 3]> = cycle.iter().flat_map(|s| s.iter().copied()).collect();
    let Some(axis) = principal_axis(&all_points) else {
        return ClipMeasure {
            length_s: length,
            root,
            stride: Err(Skip::FeetStatic),
        };
    };
    let mut speeds = Vec::new();
    let mut duties = Vec::new();
    let mut consistent = true;
    let mut any_travel = false;
    for traj in &cycle {
        let u: Vec<f64> = traj
            .iter()
            .map(|p| p[0] * axis[0] + p[1] * axis[1])
            .collect();
        let (lo, hi) = u
            .iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        any_travel |= hi - lo >= MIN_TRAVEL;
        if let Some((v, d, ok)) = foot_speed(traj, axis, dt, params.stance_fraction) {
            speeds.push(v);
            duties.push(d);
            consistent &= ok;
        }
    }
    let stride = match (median(&speeds), median(&duties)) {
        (Some(speed), Some(duty)) => {
            let lo = speeds.iter().copied().fold(f64::MAX, f64::min);
            let hi = speeds.iter().copied().fold(f64::MIN, f64::max);
            Ok(Stride {
                feet: feet.len(),
                feet_valid: speeds.len(),
                speed_mps: speed,
                spread: if speed > 0.0 { (hi - lo) / speed } else { 0.0 },
                duty,
                stride_m: speed * length,
                consistent,
            })
        }
        _ if !any_travel => Err(Skip::FeetStatic),
        _ => Err(Skip::NoStance),
    };
    ClipMeasure {
        length_s: length,
        root,
        stride,
    }
}

/// Hand-built models shared by the tests of this module and of `stride_cmd`.
#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    pub(crate) use cotoroid_formats::mdl::synthetic::{
        SynAnimation, SynController, SynNode, SyntheticModel,
    };

    pub(crate) const T: f32 = 1.0;
    pub(crate) const HALF_STRIDE: f32 = 0.3;
    pub(crate) const LIFT: f32 = 0.12;

    /// A foot's gait cycle at phase `phase`: linear stance back along +x
    /// from +a to -a (z = 0) over `duty * T`, then a swing forward through a
    /// lifted midpoint. Returns the key times and `(x, z)` values.
    pub(crate) fn foot_keys(duty: f32, phase: f32) -> (Vec<f32>, Vec<[f32; 3]>) {
        let at = |t: f32| -> [f32; 3] {
            let p = (t / T + phase).rem_euclid(1.0);
            if p < duty {
                [HALF_STRIDE - 2.0 * HALF_STRIDE * p / duty, 0.0, 0.0]
            } else {
                let q = (p - duty) / (1.0 - duty);
                let lift = LIFT * (1.0 - (2.0 * q - 1.0).abs());
                [-HALF_STRIDE + 2.0 * HALF_STRIDE * q, 0.0, lift]
            }
        };
        let mut times = vec![0.0, T];
        for breakpoint in [0.0, duty, duty + (1.0 - duty) / 2.0] {
            let t = (breakpoint - phase).rem_euclid(1.0) * T;
            if !times.iter().any(|x| (x - t).abs() < 1e-6) {
                times.push(t);
            }
        }
        times.sort_by(f32::total_cmp);
        let values = times.iter().map(|&t| at(t)).collect();
        (times, values)
    }

    pub(crate) fn position_controller(times: Vec<f32>, values: Vec<[f32; 3]>) -> SynController {
        SynController {
            type_id: CONTROLLER_POSITION,
            column_count: 3,
            times,
            values: values.into_iter().flatten().collect(),
        }
    }

    /// root -> hip -> {lfoot, rfoot, toe}; a walk clip that moves only the
    /// feet, at known speed `2a / (duty T)`.
    pub(crate) fn walker(duty: f32, scale: f32) -> SyntheticModel {
        let mut m = SyntheticModel::new("walker");
        m.animation_scale = scale;
        let hip = m.add(SynNode::dummy("hip", Some(0)));
        m.add(SynNode::dummy("lfoot", Some(hip)));
        m.add(SynNode::dummy("rfoot", Some(hip)));
        m.add(SynNode::dummy("ltoe0", Some(hip)));
        let (lt, lv) = foot_keys(duty, 0.0);
        let (rt, rv) = foot_keys(duty, 0.5);
        m.animations.push(SynAnimation {
            name: "walk".into(),
            length: T,
            transition: 0.0,
            root: "walker".into(),
            events: vec![],
            nodes: vec![
                ("walker".into(), None, vec![]),
                ("lfoot".into(), Some(0), vec![position_controller(lt, lv)]),
                ("rfoot".into(), Some(0), vec![position_controller(rt, rv)]),
                // A toe node that swings wildly must not count as a foot.
                (
                    "ltoe0".into(),
                    Some(0),
                    vec![position_controller(
                        vec![0.0, 0.5, T],
                        vec![[5.0, 0.0, 0.0], [-5.0, 0.0, 0.5], [5.0, 0.0, 0.0]],
                    )],
                ),
            ],
        });
        m
    }

    pub(crate) fn parse(m: &SyntheticModel) -> Mdl {
        let (mdl, mdx) = m.build();
        Mdl::parse(&mdl, &mdx).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    #[test]
    fn walker_speed_is_the_stance_speed() {
        for duty in [0.6_f32, 0.4, 0.75] {
            let model = parse(&walker(duty, 1.0));
            let clip = &model.animations[0];
            let measured = measure_clip(&model, clip, 1.0, Params::default());
            let stride = measured.stride.unwrap();
            let expected = f64::from(2.0 * HALF_STRIDE / (duty * T));
            assert!(
                (stride.speed_mps - expected).abs() < 0.03 * expected,
                "duty {duty}: speed {} expected {expected}",
                stride.speed_mps
            );
            assert_eq!(stride.feet, 2, "the toe is not a foot");
            assert_eq!(stride.feet_valid, 2);
            assert!(stride.consistent);
            assert!(stride.spread < 0.05, "spread {}", stride.spread);
            // The height threshold takes in the first and last bit of each swing,
            // so the duty reads a little high.
            assert!(
                stride.duty >= f64::from(duty) - 0.02 && stride.duty < f64::from(duty) + 0.2,
                "{}",
                stride.duty
            );
            assert!((stride.stride_m - stride.speed_mps).abs() < 1e-9);
            assert!(!measured.root.root_moves());
            assert!(!measured.root.root_position_track);
        }
    }

    #[test]
    fn the_speed_is_flat_over_small_stance_fractions() {
        let model = parse(&walker(0.6, 1.0));
        let speed = |stance_fraction| {
            let params = Params {
                stance_fraction,
                ..Params::default()
            };
            measure_clip(&model, &model.animations[0], 1.0, params)
                .stride
                .unwrap()
                .speed_mps
        };
        let reference = speed(STANCE_HEIGHT_FRACTION);
        for fraction in [0.02, 0.1, 0.15] {
            assert!(
                (speed(fraction) - reference).abs() < 0.03 * reference,
                "fraction {fraction}"
            );
        }
    }

    #[test]
    fn inherited_position_keys_scale_with_the_animation_scale() {
        let m = walker(0.6, 2.0);
        let model = parse(&m);
        let clip = &model.animations[0];
        let own = measure_clip(&model, clip, 1.0, Params::default())
            .stride
            .unwrap();
        let inherited = measure_clip(&model, clip, 2.0, Params::default())
            .stride
            .unwrap();
        assert!((inherited.speed_mps / own.speed_mps - 2.0).abs() < 0.02);
    }

    #[test]
    fn a_translating_root_is_reported_and_not_mistaken_for_stride() {
        let mut m = walker(0.6, 1.0);
        // Add a root translation of 1.5 m along x over the cycle.
        m.animations[0].nodes[0].2.push(position_controller(
            vec![0.0, T],
            vec![[0.0, 0.0, 0.0], [1.5, 0.0, 0.0]],
        ));
        let model = parse(&m);
        let measured = measure_clip(&model, &model.animations[0], 1.0, Params::default());
        assert!(measured.root.root_position_track);
        assert!(measured.root.root_moves());
        assert!((measured.root.root_net - 1.5).abs() < 1e-3);
        assert!((measured.root.root_range - 1.5).abs() < 1e-3);
        // The hip is the body: it follows the root.
        assert!((measured.root.body_net - 1.5).abs() < 1e-3);
    }

    #[test]
    fn principal_axis_follows_the_dominant_direction() {
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 2.0, 0.0],
            [3.0, 3.0, 0.0],
        ];
        let a = principal_axis(&pts).unwrap();
        assert!((a[0].abs() - a[1].abs()).abs() < 1e-9);
        let pts = [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.1, -2.0, 0.0]];
        let a = principal_axis(&pts).unwrap();
        assert!(a[1].abs() > 0.99);
        assert!(principal_axis(&pts[..1]).is_none());
    }

    #[test]
    fn a_model_without_feet_has_no_stride() {
        let mut m = SyntheticModel::new("blob");
        m.add(SynNode::dummy("body", Some(0)));
        m.animations.push(SynAnimation {
            name: "walk".into(),
            length: 1.0,
            transition: 0.0,
            root: "blob".into(),
            events: vec![],
            nodes: vec![("blob".into(), None, vec![])],
        });
        let model = parse(&m);
        let measured = measure_clip(
            &model,
            &model.animations[0],
            1.0,
            Params {
                samples: 64,
                ..Params::default()
            },
        );
        assert_eq!(measured.stride, Err(Skip::NoFeet));
    }

    #[test]
    fn feet_that_never_lift_have_no_stance() {
        let mut m = SyntheticModel::new("slider");
        let hip = m.add(SynNode::dummy("hip", Some(0)));
        m.add(SynNode::dummy("lfoot", Some(hip)));
        m.animations.push(SynAnimation {
            name: "walk".into(),
            length: 1.0,
            transition: 0.0,
            root: "slider".into(),
            events: vec![],
            nodes: vec![
                ("slider".into(), None, vec![]),
                (
                    "lfoot".into(),
                    Some(0),
                    vec![position_controller(
                        vec![0.0, 0.5, 1.0],
                        vec![[0.0; 3], [0.5, 0.0, 0.0], [0.0; 3]],
                    )],
                ),
            ],
        });
        let model = parse(&m);
        let measured = measure_clip(
            &model,
            &model.animations[0],
            1.0,
            Params {
                samples: 64,
                ..Params::default()
            },
        );
        assert_eq!(measured.stride, Err(Skip::NoStance));
    }

    #[test]
    fn longest_run_wraps_around_the_cycle() {
        let mask = [true, true, false, false, true, true, true, false];
        assert_eq!(longest_run(&mask), Some((4, 3)));
        let wrapped = [true, false, false, true, true, true];
        assert_eq!(longest_run(&wrapped), Some((3, 4)));
        assert_eq!(longest_run(&[false, false]), None);
        assert_eq!(longest_run(&[true, true]), Some((0, 2)));
    }

    #[test]
    fn foot_names() {
        for yes in ["lfoot_g", "RFoot", "lfoot", "footl", "btlbfootplacer"] {
            assert!(is_foot_name(yes), "{yes}");
        }
        for no in ["lfoott_g", "ltoe0", "lfoottip_g", "pelvis_g", "lhindtoe_g"] {
            assert!(!is_foot_name(no), "{no}");
        }
    }

    #[test]
    fn median_of_odd_and_even() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(median(&[]), None);
    }
}
