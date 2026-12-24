// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::needless_range_loop)]
// The glTF player oracle below needs sin/acos; asset conversion is not a simulation crate (ADR-0006).
#![allow(clippy::disallowed_methods)]

//! Spec-fixture conformance of the baked animation channels (converter
//! version 10, `docs/adr/0004-asset-cache-format.md` section 14).
//!
//! The research spec for animation clips states neutral values for sampling a clip. These tests
//! build synthetic models, convert them, read the written GLB sampler back and
//! evaluate it the way a glTF player does (linear for translation, spherical
//! for rotation, endpoints held outside the keys), then compare with the
//! spec's values. Nothing here contains game data.
//!
//! Position keys in the GLB are `rest + S * delta` in glTF axes, so every
//! expectation below is the spec value mapped through that rule.

mod common;

use cotoroid_assets::model::{ModelOptions, ModelReport, SupermodelLevel, convert_model};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SynController, SynNode, SyntheticModel};
use cotoroid_formats::mdl::{Animation, Mdl};
use serde_json::Value;

use common::{read_f32s, validate};

const POSITION: u32 = 8;
const ORIENTATION: u32 = 20;
const BEZIER: u8 = 0x10;

/// KotOR `(x, y, z)` to glTF `(x, z, -y)`.
fn gltf(v: [f32; 3]) -> [f32; 3] {
    [v[0], v[2], -v[1]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn ctl(type_id: u32, column_count: u8, times: &[f32], values: &[f32]) -> SynController {
    SynController {
        type_id,
        column_count,
        times: times.to_vec(),
        values: values.to_vec(),
    }
}

/// One clip with a single animated node `bone`.
fn clip(name: &str, root: &str, length: f32, controllers: Vec<SynController>) -> SynAnimation {
    SynAnimation {
        name: name.into(),
        length,
        transition: 0.0,
        root: root.into(),
        events: vec![],
        nodes: vec![
            (root.into(), None, vec![]),
            ("bone".into(), Some(0), controllers),
        ],
    }
}

/// A model `name` with a node `bone` at `rest`.
fn model(name: &str, rest: [f32; 3]) -> SyntheticModel {
    let mut m = SyntheticModel::new(name);
    let mut bone = SynNode::dummy("bone", Some(0));
    bone.position = rest;
    m.add(bone);
    m
}

fn animations_of(m: &SyntheticModel) -> Vec<Animation> {
    let (bytes, _) = m.build();
    Mdl::parse_animations(&bytes).unwrap().1
}

fn level(scale: f32, m: &SyntheticModel) -> SupermodelLevel {
    SupermodelLevel {
        animation_scale: scale,
        animations: animations_of(m),
    }
}

fn convert(m: &SyntheticModel, options: &ModelOptions) -> (Value, Vec<u8>, ModelReport) {
    let (mdl, mdx) = m.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let out = convert_model(&parsed, options).unwrap();
    let (json, bin) = validate(&out.glb);
    (json, bin, out.report)
}

/// A written animation channel: key times and the flat output values.
struct Track {
    times: Vec<f32>,
    values: Vec<f32>,
    width: usize,
}

fn track(json: &Value, bin: &[u8], clip_name: &str, path: &str) -> Track {
    let clips = json["animations"].as_array().unwrap();
    let clip = clips
        .iter()
        .find(|c| c["name"] == clip_name)
        .unwrap_or_else(|| panic!("no clip {clip_name}"));
    let ch = clip["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["target"]["path"] == path)
        .unwrap_or_else(|| panic!("clip {clip_name} has no {path} channel"));
    let sampler = &clip["samplers"][ch["sampler"].as_u64().unwrap() as usize];
    assert_eq!(sampler["interpolation"], "LINEAR");
    Track {
        times: read_f32s(json, bin, sampler["input"].as_u64().unwrap()),
        values: read_f32s(json, bin, sampler["output"].as_u64().unwrap()),
        width: if path == "rotation" { 4 } else { 3 },
    }
}

impl Track {
    fn key(&self, i: usize) -> &[f32] {
        &self.values[i * self.width..(i + 1) * self.width]
    }

    /// A glTF player's value at `t`: endpoints held, linear between keys, and
    /// the shortest-arc spherical interpolation for rotations.
    fn sample(&self, t: f32) -> Vec<f32> {
        let n = self.times.len();
        if t <= self.times[0] {
            return self.key(0).to_vec();
        }
        if t >= self.times[n - 1] {
            return self.key(n - 1).to_vec();
        }
        let right = self.times.iter().position(|k| *k > t).unwrap();
        let left = right - 1;
        let u = f64::from(t - self.times[left]) / f64::from(self.times[right] - self.times[left]);
        let (a, b) = (self.key(left), self.key(right));
        if self.width == 4 {
            let mut b = b.to_vec();
            let mut dot: f64 = (0..4).map(|i| f64::from(a[i]) * f64::from(b[i])).sum();
            if dot < 0.0 {
                b.iter_mut().for_each(|v| *v = -*v);
                dot = -dot;
            }
            let theta = dot.min(1.0).acos();
            let (wa, wb) = if theta < 1e-6 {
                (1.0 - u, u)
            } else {
                (
                    ((1.0 - u) * theta).sin() / theta.sin(),
                    (u * theta).sin() / theta.sin(),
                )
            };
            (0..4)
                .map(|i| (wa * f64::from(a[i]) + wb * f64::from(b[i])) as f32)
                .collect()
        } else {
            (0..3)
                .map(|i| ((1.0 - u) * f64::from(a[i]) + u * f64::from(b[i])) as f32)
                .collect()
        }
    }
}

fn assert_close(got: &[f32], want: [f32; 3], tol: f32, what: &str) {
    for i in 0..3 {
        assert!(
            (got[i] - want[i]).abs() <= tol,
            "{what}: got {got:?}, want {want:?}"
        );
    }
}

// ---- Cubic and linear keys ---------------------------------------------------

#[test]
fn endpoints_hold_and_a_one_key_track_is_constant() {
    let rest = [1.0, 2.0, 3.0];
    let mut m = model("c_r011", rest);
    m.animations.push(clip(
        "three",
        "c_r011",
        2.0,
        vec![ctl(
            POSITION,
            3,
            &[1.0, 2.0, 3.0],
            &[1.0, 0.0, 0.0, 5.0, 0.0, 0.0, 9.0, 0.0, 0.0],
        )],
    ));
    m.animations.push(clip(
        "one",
        "c_r011",
        2.0,
        vec![ctl(POSITION, 3, &[0.5], &[7.0, 8.0, 9.0])],
    ));
    let (json, bin, _) = convert(&m, &ModelOptions::default());

    let t = track(&json, &bin, "three", "translation");
    // At or before the first key: the first value. At or after the last: the last.
    assert_close(
        &t.sample(0.0),
        gltf(add(rest, [1.0, 0.0, 0.0])),
        0.0,
        "before",
    );
    assert_close(
        &t.sample(1.0),
        gltf(add(rest, [1.0, 0.0, 0.0])),
        0.0,
        "first key",
    );
    assert_close(
        &t.sample(3.0),
        gltf(add(rest, [9.0, 0.0, 0.0])),
        0.0,
        "last key",
    );
    assert_close(
        &t.sample(99.0),
        gltf(add(rest, [9.0, 0.0, 0.0])),
        0.0,
        "after",
    );

    let one = track(&json, &bin, "one", "translation");
    for time in [0.0, 0.5, 4.0] {
        assert_close(
            &one.sample(time),
            gltf(add(rest, [7.0, 8.0, 9.0])),
            0.0,
            "one key",
        );
    }
}

#[test]
fn a_linear_interval_is_the_weighted_sum() {
    let mut m = model("c_r012", [0.0; 3]);
    m.animations.push(clip(
        "lin",
        "c_r012",
        2.0,
        vec![ctl(
            POSITION,
            3,
            &[0.0, 2.0],
            &[0.0, 0.0, 0.0, 4.0, 8.0, -2.0],
        )],
    ));
    let (json, bin, report) = convert(&m, &ModelOptions::default());
    let t = track(&json, &bin, "lin", "translation");
    assert_eq!(t.times, [0.0, 2.0], "a plain track is not densified");
    // u = 0.25 at t = 0.5: (1 - u) * V0 + u * V1.
    assert_close(&t.sample(0.5), gltf([1.0, 2.0, -0.5]), 1e-6, "u = 0.25");
    assert_eq!(report.bezier_position_tracks, 0);
}

// ---- Bezier keys -------------------------------------------------------

/// T013: endpoints (0,0,0) and (8,0,0), outgoing offset (0,4,0) and incoming
/// offset (0,-4,0). The unused tangents (the first row's in-tangent, the last
/// row's out-tangent) hold decoys that a wrong row layout would pick up.
fn t013_values() -> Vec<f32> {
    vec![
        // row 0: V, in (unused), out
        0.0, 0.0, 0.0, 99.0, 99.0, 99.0, 0.0, 4.0, 0.0, //
        // row 1: V, in, out (unused)
        8.0, 0.0, 0.0, 0.0, -4.0, 0.0, -77.0, -77.0, -77.0,
    ]
}

fn t013_model(name: &str, rest: [f32; 3]) -> SyntheticModel {
    let mut m = model(name, rest);
    m.animations.push(clip(
        "arc",
        name,
        4.0,
        vec![ctl(POSITION, 3 | BEZIER, &[0.0, 4.0], &t013_values())],
    ));
    m
}

#[test]
fn t013_the_bezier_interval_reaches_the_spec_value_at_a_quarter() {
    let m = t013_model("c_t013", [0.0; 3]);
    let (json, bin, report) = convert(&m, &ModelOptions::default());
    let t = track(&json, &bin, "arc", "translation");
    // u = 0.25 over the 4 s interval is t = 1: (1.25, 1.125, 0).
    assert_close(
        &t.sample(1.0),
        gltf([1.25, 1.125, 0.0]),
        1e-6,
        "T013 u = 0.25",
    );
    // The midpoint: 0.375 * (0,4,0) + 0.375 * (8,-4,0) + 0.125 * (8,0,0).
    assert_close(&t.sample(2.0), gltf([4.0, 0.0, 0.0]), 1e-6, "u = 0.5");
    // The endpoints are the rows' own values, tangents or no tangents.
    assert_close(&t.sample(0.0), gltf([0.0, 0.0, 0.0]), 0.0, "start");
    assert_close(&t.sample(4.0), gltf([8.0, 0.0, 0.0]), 0.0, "end");
    // Straight endpoint interpolation would give (2, 0, 0) at u = 0.25.
    assert!((t.sample(1.0)[2] - 0.0).abs() > 0.5, "not the chord");
    assert_eq!(report.bezier_position_tracks, 1);
}

#[test]
fn bezier_interval_is_cut_into_eight_linear_segments() {
    let m = t013_model("c_dense", [0.0; 3]);
    let (json, bin, _) = convert(&m, &ModelOptions::default());
    let t = track(&json, &bin, "arc", "translation");
    assert_eq!(t.times.len(), 9, "8 segments, 9 keys");
    for (i, time) in t.times.iter().enumerate() {
        assert_eq!(*time, i as f32 * 0.5, "evenly spaced sub-steps");
    }
    assert!(t.times.windows(2).all(|w| w[1] > w[0]));
    // Between sub-steps the polyline stays near the curve: the second
    // difference of this curve bounds the chord error by h^2 / 8 * |B''|.
    let cubic = |u: f64| {
        let v = 1.0 - u;
        let x = 3.0 * v * u * u * 8.0 + u * u * u * 8.0;
        let y = 3.0 * v * v * u * 4.0 + 3.0 * v * u * u * -4.0;
        [x, y]
    };
    for k in 0..=100 {
        let u = f64::from(k) / 100.0;
        let got = t.sample((u * 4.0) as f32);
        let want = cubic(u);
        assert!(
            (f64::from(got[0]) - want[0]).abs() < 0.2 && (f64::from(got[2]) + want[1]).abs() < 0.2,
            "u = {u}: got {got:?}, want {want:?}"
        );
    }
}

#[test]
fn bezier_rest_and_inheritance_scale_apply_to_the_sampled_curve() {
    // S * V(t) + rest, where the offsets are scaled with V.
    let rest = [10.0, 20.0, 30.0];
    let mut child = model("c_scaled", rest);
    child.animation_scale = 2.0;
    let top = t013_model("s_scaled", [0.0; 3]);
    let options = ModelOptions {
        supermodel_chain: vec![level(1.0, &top)],
        ..Default::default()
    };
    let (json, bin, _) = convert(&child, &options);
    let t = track(&json, &bin, "arc", "translation");
    assert_close(
        &t.sample(1.0),
        gltf(add(rest, [2.5, 2.25, 0.0])),
        1e-5,
        "rest + 2 * (1.25, 1.125, 0)",
    );
    // Sample time is not scaled.
    assert_eq!(t.times.last(), Some(&4.0));
}

#[test]
fn bezier_edge_cases_stay_finite_and_sorted() {
    let mut m = model("c_edge", [0.0; 3]);
    // Coincident control points: one segment. A single row: one key.
    m.animations.push(clip(
        "still",
        "c_edge",
        1.0,
        vec![ctl(
            POSITION,
            3 | BEZIER,
            &[0.0, 1.0],
            &[
                1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, //
                1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            ],
        )],
    ));
    m.animations.push(clip(
        "single",
        "c_edge",
        1.0,
        vec![ctl(
            POSITION,
            3 | BEZIER,
            &[0.25],
            &[4.0, 5.0, 6.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0],
        )],
    ));
    // A tangent that is not finite leaves that interval one linear segment.
    m.animations.push(clip(
        "nan",
        "c_edge",
        1.0,
        vec![ctl(
            POSITION,
            3 | BEZIER,
            &[0.0, 1.0],
            &[
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                f32::NAN,
                0.0,
                0.0, //
                2.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ],
        )],
    ));
    let (json, bin, _) = convert(&m, &ModelOptions::default());
    let still = track(&json, &bin, "still", "translation");
    assert_eq!(still.times, [0.0, 1.0]);
    let single = track(&json, &bin, "single", "translation");
    assert_eq!(single.times, [0.25]);
    assert_close(
        &single.sample(9.0),
        gltf([4.0, 5.0, 6.0]),
        0.0,
        "single row",
    );
    let nan = track(&json, &bin, "nan", "translation");
    assert_eq!(nan.times, [0.0, 1.0]);
    assert!(nan.values.iter().all(|v| v.is_finite()));
}

// ---- Key sampling ---------------------------------------------------------------

#[test]
fn t014_opposite_quaternion_signs_give_the_same_midpoint() {
    // KotOR rows are stored x, y, z, w. Identity, and a quarter turn about z.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let turn = [0.0, 0.0, s, s];
    let neg = turn.map(|v| -v);
    let identity = [0.0, 0.0, 0.0, 1.0];
    let mid = |second: [f32; 4]| {
        let mut m = model("c_r014", [0.0; 3]);
        let values: Vec<f32> = identity.iter().chain(&second).copied().collect();
        m.animations.push(clip(
            "rot",
            "c_r014",
            1.0,
            vec![ctl(ORIENTATION, 4, &[0.0, 1.0], &values)],
        ));
        let (json, bin, _) = convert(&m, &ModelOptions::default());
        track(&json, &bin, "rot", "rotation").sample(0.5)
    };
    let (a, b) = (mid(turn), mid(neg));
    // Compare orientations, not signs.
    let dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    assert!((dot.abs() - 1.0).abs() < 1e-5, "{a:?} vs {b:?}");
    // 45 degrees about KotOR z, which is glTF y negated... z maps to (x, z, -y):
    // the rotation axis (0,0,1) becomes (0,1,0). Half angle 22.5 degrees.
    let half = (std::f32::consts::FRAC_PI_4 / 2.0).sin();
    let sign = a[3].signum();
    assert!((sign * a[1] - half).abs() < 1e-5, "{a:?}");
    assert!(a[0].abs() < 1e-6 && a[2].abs() < 1e-6);
}

// ---- Supermodel scale ---------------------------------------------------------------

#[test]
fn t017_inheritance_factor_is_the_product_before_the_owner_and_time_is_unchanged() {
    // Child factor 2, middle supermodel factor 3, top supermodel factor 5.
    // A clip of the middle model has S = 2. A clip of the top model has
    // S = 2 * 3 = 6: the owner's own factor (5) is excluded.
    let rest = [1.0, 0.0, 0.0];
    let mut child = model("c_t017", rest);
    child.animation_scale = 2.0;
    let delta = [1.0, 0.0, 0.0, 2.0, 0.0, 0.0];
    let mut middle = model("m_t017", [0.0; 3]);
    middle.animations.push(clip(
        "from_middle",
        "m_t017",
        1.0,
        vec![ctl(POSITION, 3, &[0.0, 1.0], &delta)],
    ));
    let mut top = model("t_t017", [0.0; 3]);
    top.animations.push(clip(
        "from_top",
        "t_t017",
        1.0,
        vec![ctl(POSITION, 3, &[0.0, 1.0], &delta)],
    ));
    let options = ModelOptions {
        supermodel_chain: vec![level(3.0, &middle), level(5.0, &top)],
        ..Default::default()
    };
    let (json, bin, report) = convert(&child, &options);

    let m = track(&json, &bin, "from_middle", "translation");
    assert_close(
        &m.sample(0.0),
        gltf([1.0 + 2.0 * 1.0, 0.0, 0.0]),
        1e-6,
        "middle t=0",
    );
    assert_close(
        &m.sample(1.0),
        gltf([1.0 + 2.0 * 2.0, 0.0, 0.0]),
        1e-6,
        "middle t=1",
    );
    let t = track(&json, &bin, "from_top", "translation");
    assert_close(
        &t.sample(0.0),
        gltf([1.0 + 6.0 * 1.0, 0.0, 0.0]),
        1e-6,
        "top t=0",
    );
    assert_close(
        &t.sample(1.0),
        gltf([1.0 + 6.0 * 2.0, 0.0, 0.0]),
        1e-6,
        "top t=1",
    );
    assert_eq!(t.times, [0.0, 1.0], "the sample coordinate is not scaled");
    assert_eq!(report.inherited_clips_middle_scaled, 1);
}

#[test]
fn a_middle_factor_of_one_leaves_the_product_at_the_child_factor() {
    let mut child = model("c_one", [0.0; 3]);
    child.animation_scale = 2.0;
    let middle = model("m_one", [0.0; 3]);
    let mut top = model("t_one", [0.0; 3]);
    top.animations.push(clip(
        "from_top",
        "t_one",
        1.0,
        vec![ctl(POSITION, 3, &[0.0], &[1.0, 0.0, 0.0])],
    ));
    let options = ModelOptions {
        supermodel_chain: vec![level(1.0, &middle), level(5.0, &top)],
        ..Default::default()
    };
    let (json, bin, report) = convert(&child, &options);
    let t = track(&json, &bin, "from_top", "translation");
    assert_close(&t.sample(0.0), gltf([2.0, 0.0, 0.0]), 1e-6, "S = 2");
    assert_eq!(report.inherited_clips_middle_scaled, 0);
}

// ---- Lip poses sample the same tracks -----------------------------------------

#[test]
fn lip_pose_samples_the_densified_bezier_track() {
    // Shape 7 samples the talk clip at 8/16 of its declared length, which is
    // u = 0.5 of the 4 s T013 interval: (4, 0, 0), a sub-step key exactly.
    let mut m = SyntheticModel::new("c_lip");
    m.add(SynNode::dummy("head_g", Some(0)));
    let mut jaw = SynNode::dummy("jaw", Some(1));
    jaw.position = [0.5, 0.0, 0.0];
    m.add(jaw);
    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 4.0,
        transition: 0.0,
        root: "head_g".into(),
        events: vec![],
        nodes: vec![
            ("head_g".into(), None, vec![]),
            (
                "jaw".into(),
                Some(0),
                vec![ctl(POSITION, 3 | BEZIER, &[0.0, 4.0], &t013_values())],
            ),
        ],
    });
    let (json, bin, _) = convert(&m, &ModelOptions::default());
    let talk = track(&json, &bin, "talk", "translation");
    let pose = track(&json, &bin, "__cotoroid_lip_pose_07", "translation");
    assert_close(
        pose.key(0),
        gltf([4.5, 0.0, 0.0]),
        1e-6,
        "pose 7 at u = 0.5",
    );
    // The pose equals the exported talk clip at the same time.
    assert_close(
        &talk.sample(2.0),
        [pose.key(0)[0], pose.key(0)[1], pose.key(0)[2]],
        1e-6,
        "pose = clip",
    );
    // Shape 3 is at t = 1, u = 0.25, a sub-step too.
    let pose3 = track(&json, &bin, "__cotoroid_lip_pose_03", "translation");
    assert_close(
        pose3.key(0),
        gltf([1.75, 1.125, 0.0]),
        1e-6,
        "pose 3 at u = 0.25",
    );
}

// ---- The composed get-up from the back (converter version 31) -------------

const GETUP: &str = "__cotoroid_getup_back";

/// A model with `prone` (length 1) and `getfromgnd` (length 2) on `bone`, plus
/// the given rest position. Positions: prone at 0 is (1,0,0); getfromgnd goes
/// (0,0,0) at 0, (10,0,0) at 1, (12,0,0) at 2 (the crouch is at 0.92).
fn getup_model(name: &str, root: &str) -> SyntheticModel {
    let mut m = model(name, [0.5, 0.0, 0.0]);
    m.animations.push(clip(
        "prone",
        root,
        1.0,
        vec![ctl(
            POSITION,
            3,
            &[0.0, 1.0],
            &[1.0, 0.0, 0.0, 2.0, 0.0, 0.0],
        )],
    ));
    m.animations.push(clip(
        "getfromgnd",
        root,
        2.0,
        vec![ctl(
            POSITION,
            3,
            &[0.0, 1.0, 2.0],
            &[0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 12.0, 0.0, 0.0],
        )],
    ));
    m
}

#[test]
fn getup_back_joins_prone_and_the_crouch() {
    use cotoroid_formats::mdl::getup::{SIT_UP_SECONDS, crouch_time, getup_back_length};
    let m = getup_model("c_gu", "c_gu");
    let (json, bin, report) = convert(&m, &ModelOptions::default());
    let clip_json = json["animations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == GETUP)
        .unwrap();
    let total = getup_back_length(2.0).unwrap();
    let kotor = &clip_json["extras"]["kotor"];
    assert!((kotor["length"].as_f64().unwrap() as f32 - total).abs() < 1e-6);
    assert_eq!(kotor["transition"].as_f64().unwrap(), 0.25);
    assert_eq!(kotor["root"], "c_gu");
    assert_eq!(kotor["events"].as_array().unwrap().len(), 0);
    // prone, getfromgnd and the composed clip.
    assert_eq!(report.animations_exported, 3);

    let t = track(&json, &bin, GETUP, "translation");
    let c = crouch_time(2.0);
    // 0.5 rest + delta; the crouch at 0.92 lies between delta 0 and 10.
    assert_eq!(t.times.len(), 4);
    assert_close(t.key(0), gltf([1.5, 0.0, 0.0]), 1e-6, "prone first key");
    assert_eq!(t.times[0], 0.0);
    assert_eq!(t.times[1], SIT_UP_SECONDS);
    assert_close(
        t.key(1),
        gltf([0.5 + 10.0 * c, 0.0, 0.0]),
        1e-4,
        "getfromgnd at the crouch",
    );
    // The authored keys at 1 and 2 follow the crouch, shifted.
    assert!((t.times[2] - (1.0 - c + SIT_UP_SECONDS)).abs() < 1e-5);
    assert!((t.times[3] - total).abs() < 1e-5);
    assert!(t.times.windows(2).all(|w| w[1] > w[0]));
    assert_close(t.key(2), gltf([10.5, 0.0, 0.0]), 1e-6, "authored key");
    assert_close(t.key(3), gltf([12.5, 0.0, 0.0]), 1e-6, "last authored key");
}

#[test]
fn getup_back_last_key_is_the_authored_last_key() {
    use cotoroid_formats::mdl::getup::getup_back_length;
    let mut m = getup_model("c_gu_last", "c_gu_last");
    m.animations[1] = clip(
        "getfromgnd",
        "c_gu_last",
        2.0,
        vec![ctl(
            POSITION,
            3,
            &[0.0, 1.0, 2.0],
            &[0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 12.0, 0.0, 0.0],
        )],
    );
    let (json, bin, _) = convert(&m, &ModelOptions::default());
    let t = track(&json, &bin, GETUP, "translation");
    assert_eq!(t.times.len(), 4);
    let total = getup_back_length(2.0).unwrap();
    assert!((t.times[3] - total).abs() < 1e-5);
    assert_close(t.key(3), gltf([12.5, 0.0, 0.0]), 1e-6, "end");
}

#[test]
fn getup_back_takes_its_sources_from_a_supermodel() {
    let own = model("c_gu_own", [0.5, 0.0, 0.0]);
    let sup = getup_model("s_gu_sup", "c_gu_own");
    let options = ModelOptions {
        supermodel_chain: vec![level(2.0, &sup)],
        ..Default::default()
    };
    let (json, bin, _) = convert(&own, &options);
    let t = track(&json, &bin, GETUP, "translation");
    // The sources come from the supermodel, scaled by the child factor (1).
    assert_close(t.key(0), gltf([1.5, 0.0, 0.0]), 1e-6, "prone first key");
}

#[test]
fn getup_back_needs_both_sources() {
    let mut only_prone = model("c_gu_p", [0.0; 3]);
    only_prone.animations.push(clip(
        "prone",
        "c_gu_p",
        1.0,
        vec![ctl(POSITION, 3, &[0.0], &[1.0, 0.0, 0.0])],
    ));
    let (json, _, _) = convert(&only_prone, &ModelOptions::default());
    assert!(
        json["animations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != GETUP)
    );

    let mut only_ground = model("c_gu_g", [0.0; 3]);
    only_ground.animations.push(clip(
        "getfromgnd",
        "c_gu_g",
        2.0,
        vec![ctl(POSITION, 3, &[0.0], &[1.0, 0.0, 0.0])],
    ));
    let (json, _, _) = convert(&only_ground, &ModelOptions::default());
    assert!(
        json["animations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != GETUP)
    );
}

#[test]
fn getup_back_name_is_reserved() {
    let mut m = getup_model("c_gu_res", "c_gu_res");
    m.animations.push(clip(
        GETUP,
        "c_gu_res",
        1.0,
        vec![ctl(POSITION, 3, &[0.0], &[1.0, 0.0, 0.0])],
    ));
    let (mdl, mdx) = m.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let err = convert_model(&parsed, &ModelOptions::default()).unwrap_err();
    assert!(
        matches!(&err, cotoroid_assets::AssetError::ReservedAnimationName(n) if n == GETUP),
        "{err}"
    );
}

#[test]
fn getup_back_quaternions_take_the_short_way() {
    // prone: identity; getfromgnd: a quarter turn stored with the opposite sign.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let mut m = model("c_gu_q", [0.0; 3]);
    m.animations.push(clip(
        "prone",
        "c_gu_q",
        1.0,
        vec![ctl(ORIENTATION, 4, &[0.0], &[0.0, 0.0, 0.0, 1.0])],
    ));
    m.animations.push(clip(
        "getfromgnd",
        "c_gu_q",
        2.0,
        vec![ctl(
            ORIENTATION,
            4,
            &[0.0, 2.0],
            &[0.0, 0.0, -s, -s, 0.0, 0.0, -s, -s],
        )],
    ));
    let (json, bin, _) = convert(&m, &ModelOptions::default());
    let t = track(&json, &bin, GETUP, "rotation");
    assert!(t.times.windows(2).all(|w| w[1] > w[0]));
    for i in 1..t.times.len() {
        let dot: f32 = t.key(i - 1).iter().zip(t.key(i)).map(|(a, b)| a * b).sum();
        assert!(
            dot >= 0.0,
            "key {i} flips: {:?} {:?}",
            t.key(i - 1),
            t.key(i)
        );
    }
    // The pose at the crouch is the quarter turn (up to sign), same as the last key.
    let dot: f32 = t
        .key(1)
        .iter()
        .zip(t.key(t.times.len() - 1))
        .map(|(a, b)| a * b)
        .sum();
    assert!(dot > 0.999);
}
