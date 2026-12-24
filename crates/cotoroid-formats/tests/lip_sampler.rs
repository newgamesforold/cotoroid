// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Tests for the engine-free LIP sampler.

use cotoroid_formats::lip::{Lip, LipKeyframe};
use cotoroid_formats::lip_sampler::{LipSample, sample_lip, sample_lip_raw};
use proptest::prelude::*;

#[test]
fn empty_keys_handling() {
    let empty: [LipKeyframe; 0] = [];
    assert_eq!(sample_lip(&empty, 0.0), None);
    assert_eq!(sample_lip(&empty, -1.0), None);
    assert_eq!(sample_lip(&empty, 10.0), None);
    assert_eq!(sample_lip(&empty, f32::NAN), None);

    let empty_raw: [(f32, u8); 0] = [];
    assert_eq!(sample_lip_raw(&empty_raw, 0.0), None);
}

#[test]
fn single_keyframe_handling() {
    let keys = [LipKeyframe::new(1.0, 5)];

    // Before the key: hold its shape
    assert_eq!(sample_lip(&keys, 0.0), Some(LipSample::hold(5)));
    assert_eq!(sample_lip(&keys, -5.0), Some(LipSample::hold(5)));

    // Exactly at the key: hold its shape
    assert_eq!(sample_lip(&keys, 1.0), Some(LipSample::hold(5)));

    // After the key: hold its shape
    assert_eq!(sample_lip(&keys, 1.5), Some(LipSample::hold(5)));
    assert_eq!(sample_lip(&keys, 100.0), Some(LipSample::hold(5)));

    // NaN query
    assert_eq!(sample_lip(&keys, f32::NAN), None);
}

#[test]
fn monotonic_timestamps_exact_hit_and_bracket_interpolation() {
    let keys = [
        LipKeyframe::new(0.0, 1),
        LipKeyframe::new(1.0, 2),
        LipKeyframe::new(3.0, 4),
    ];

    // Exact hits
    assert_eq!(sample_lip(&keys, 0.0), Some(LipSample::hold(1)));
    assert_eq!(sample_lip(&keys, 1.0), Some(LipSample::hold(2)));
    assert_eq!(sample_lip(&keys, 3.0), Some(LipSample::hold(4)));

    // Bracket between 0.0 and 1.0
    let s0_25 = sample_lip(&keys, 0.25).unwrap();
    assert_eq!(s0_25.left_shape, 1);
    assert_eq!(s0_25.right_shape, 2);
    assert!((s0_25.blend - 0.25).abs() < 1e-6);

    let s0_5 = sample_lip(&keys, 0.5).unwrap();
    assert_eq!(s0_5.left_shape, 1);
    assert_eq!(s0_5.right_shape, 2);
    assert!((s0_5.blend - 0.5).abs() < 1e-6);

    let s0_75 = sample_lip(&keys, 0.75).unwrap();
    assert_eq!(s0_75.left_shape, 1);
    assert_eq!(s0_75.right_shape, 2);
    assert!((s0_75.blend - 0.75).abs() < 1e-6);

    // Bracket between 1.0 and 3.0 (span = 2.0)
    let s2_0 = sample_lip(&keys, 2.0).unwrap();
    assert_eq!(s2_0.left_shape, 2);
    assert_eq!(s2_0.right_shape, 4);
    assert!((s2_0.blend - 0.5).abs() < 1e-6);

    let s2_5 = sample_lip(&keys, 2.5).unwrap();
    assert_eq!(s2_5.left_shape, 2);
    assert_eq!(s2_5.right_shape, 4);
    assert!((s2_5.blend - 0.75).abs() < 1e-6);
}

#[test]
fn spec_example_walkthrough() {
    // Keys: [(0.0, A), (1.0, B), (1.0, C), (2.0, D)]
    let a = 1u8;
    let b = 2u8;
    let c = 3u8;
    let d = 4u8;

    let keys = [
        LipKeyframe::new(0.0, a),
        LipKeyframe::new(1.0, b),
        LipKeyframe::new(1.0, c),
        LipKeyframe::new(2.0, d),
    ];

    // t < 0.0 -> A
    assert_eq!(sample_lip(&keys, -0.5), Some(LipSample::hold(a)));

    // t = 0.0 -> A (exact hit)
    assert_eq!(sample_lip(&keys, 0.0), Some(LipSample::hold(a)));

    // t = 0.5 -> blend A -> B (left A, right B, blend 0.5)
    let s0_5 = sample_lip(&keys, 0.5).unwrap();
    assert_eq!(s0_5, LipSample::new(a, b, 0.5));

    // t = 1.0 -> B (first key of the duplicate group)
    assert_eq!(sample_lip(&keys, 1.0), Some(LipSample::hold(b)));

    // t = 1.5 -> blend C -> D (left C, right D, blend 0.5)
    let s1_5 = sample_lip(&keys, 1.5).unwrap();
    assert_eq!(s1_5, LipSample::new(c, d, 0.5));

    // t = 2.0 -> D (exact hit)
    assert_eq!(sample_lip(&keys, 2.0), Some(LipSample::hold(d)));

    // t > 2.0 -> D
    assert_eq!(sample_lip(&keys, 2.5), Some(LipSample::hold(d)));
}

#[test]
fn multiple_keys_at_same_timestamp() {
    let keys = [
        LipKeyframe::new(1.0, 10),
        LipKeyframe::new(1.0, 11),
        LipKeyframe::new(1.0, 12),
    ];

    // Before: hold first shape (10)
    assert_eq!(sample_lip(&keys, 0.5), Some(LipSample::hold(10)));
    assert_eq!(sample_lip(&keys, 0.999), Some(LipSample::hold(10)));

    // Exactly at 1.0: the group's first shape (10)
    assert_eq!(sample_lip(&keys, 1.0), Some(LipSample::hold(10)));

    // After: hold last shape (12)
    assert_eq!(sample_lip(&keys, 1.001), Some(LipSample::hold(12)));
    assert_eq!(sample_lip(&keys, 2.0), Some(LipSample::hold(12)));
}

#[test]
fn multiple_duplicate_groups() {
    // Duplicate groups at 0.0, 1.0, and 2.0
    let keys = [
        LipKeyframe::new(0.0, 1),
        LipKeyframe::new(0.0, 2),
        LipKeyframe::new(1.0, 3),
        LipKeyframe::new(1.0, 4),
        LipKeyframe::new(2.0, 5),
        LipKeyframe::new(2.0, 6),
    ];

    // Before first key
    assert_eq!(sample_lip(&keys, -0.5), Some(LipSample::hold(1)));

    // Exact at 0.0: first of group (1)
    assert_eq!(sample_lip(&keys, 0.0), Some(LipSample::hold(1)));

    // Between 0.0 and 1.0: interpolate from 2 to 3
    let s0_5 = sample_lip(&keys, 0.5).unwrap();
    assert_eq!(s0_5, LipSample::new(2, 3, 0.5));

    // Exact at 1.0: first of group (3)
    assert_eq!(sample_lip(&keys, 1.0), Some(LipSample::hold(3)));

    // Between 1.0 and 2.0: interpolate from 4 to 5
    let s1_5 = sample_lip(&keys, 1.5).unwrap();
    assert_eq!(s1_5, LipSample::new(4, 5, 0.5));

    // Exact at 2.0: first of group (5)
    assert_eq!(sample_lip(&keys, 2.0), Some(LipSample::hold(5)));

    // After last key
    assert_eq!(sample_lip(&keys, 2.5), Some(LipSample::hold(6)));
}

#[test]
fn lip_sample_method_on_lip_struct() {
    let lip = Lip {
        length: 2.0,
        keyframes: vec![
            LipKeyframe::new(0.0, 1),
            LipKeyframe::new(1.0, 2),
            LipKeyframe::new(1.0, 3),
            LipKeyframe::new(2.0, 4),
        ],
        trailing: vec![],
    };

    assert_eq!(lip.sample(0.5), Some(LipSample::new(1, 2, 0.5)));
    assert_eq!(lip.sample(1.0), Some(LipSample::hold(2)));
    assert_eq!(lip.sample(1.5), Some(LipSample::new(3, 4, 0.5)));
}

#[test]
fn sample_lip_raw_tuples() {
    let keys = [(0.0, 10), (1.0, 20), (1.0, 30), (2.0, 40)];

    assert_eq!(sample_lip_raw(&keys, -1.0), Some(LipSample::hold(10)));
    assert_eq!(sample_lip_raw(&keys, 0.0), Some(LipSample::hold(10)));
    assert_eq!(
        sample_lip_raw(&keys, 0.5),
        Some(LipSample::new(10, 20, 0.5))
    );
    assert_eq!(sample_lip_raw(&keys, 1.0), Some(LipSample::hold(20)));
    assert_eq!(
        sample_lip_raw(&keys, 1.5),
        Some(LipSample::new(30, 40, 0.5))
    );
    assert_eq!(sample_lip_raw(&keys, 2.0), Some(LipSample::hold(40)));
    assert_eq!(sample_lip_raw(&keys, 3.0), Some(LipSample::hold(40)));
}

#[test]
fn sample_conversions_and_helpers() {
    let sample = LipSample::new(3, 7, 0.4);
    assert_eq!(sample.left_shape, 3);
    assert_eq!(sample.right_shape, 7);
    assert_eq!(sample.blend, 0.4);
    assert_eq!(sample.tuple(), (3, 7, 0.4));

    let as_tuple: (u8, u8, f32) = sample.into();
    assert_eq!(as_tuple, (3, 7, 0.4));

    let from_tuple: LipSample = (3, 7, 0.4).into();
    assert_eq!(from_tuple, sample);

    assert_eq!(LipSample::default(), LipSample::REST);
    assert_eq!(LipSample::REST, LipSample::hold(0));
}

proptest! {
    #[test]
    fn sampler_never_panics_and_blend_in_range(
        mut times in proptest::collection::vec(0.0f32..100.0f32, 1..30),
        shapes in proptest::collection::vec(0u8..16u8, 1..30),
        query_time in -50.0f32..150.0f32,
    ) {
        times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let count = times.len().min(shapes.len());
        let keyframes: Vec<LipKeyframe> = (0..count)
            .map(|i| LipKeyframe::new(times[i], shapes[i]))
            .collect();

        let sample = sample_lip(&keyframes, query_time);
        prop_assert!(sample.is_some());
        let s = sample.unwrap();

        prop_assert!(s.blend >= 0.0 && s.blend <= 1.0, "blend factor {} not in [0, 1]", s.blend);
        prop_assert!(keyframes.iter().any(|k| k.shape == s.left_shape));
        prop_assert!(keyframes.iter().any(|k| k.shape == s.right_shape));
    }
}

#[test]
fn numeric_examples() {
    // Keys at 0, 0.5, 0.5, 1 with shapes 0, 4, 12, 15 in a 1 s LIP.
    let keys = [
        LipKeyframe::new(0.0, 0),
        LipKeyframe::new(0.5, 4),
        LipKeyframe::new(0.5, 12),
        LipKeyframe::new(1.0, 15),
    ];
    assert_eq!(sample_lip(&keys, 0.5), Some(LipSample::hold(4)));
    assert_eq!(sample_lip(&keys, 0.75), Some(LipSample::new(12, 15, 0.5)));
    assert_eq!(sample_lip(&keys, 0.25), Some(LipSample::new(0, 4, 0.5)));
    assert_eq!(sample_lip(&keys, 1.0), Some(LipSample::hold(15)));
    assert_eq!(sample_lip(&keys, 2.0), Some(LipSample::hold(15)));

    let two = [LipKeyframe::new(0.0, 0), LipKeyframe::new(1.0, 15)];
    assert_eq!(sample_lip(&two, 0.5), Some(LipSample::new(0, 15, 0.5)));
}

#[test]
fn out_of_order_keys_do_not_panic_and_follow_the_scan() {
    // First key with t >= 0.5 is index 1 (0.8); interpolate from key 0.
    let keys = [
        LipKeyframe::new(0.0, 1),
        LipKeyframe::new(0.8, 2),
        LipKeyframe::new(0.3, 3),
        LipKeyframe::new(1.0, 4),
    ];
    assert_eq!(sample_lip(&keys, 0.5), Some(LipSample::new(1, 2, 0.625)));
    // Raw shape bytes are kept (the frontend clamps 16+ to 15).
    let big = [LipKeyframe::new(0.0, 200), LipKeyframe::new(1.0, 16)];
    assert_eq!(sample_lip(&big, 0.5), Some(LipSample::new(200, 16, 0.5)));
    assert_eq!(sample_lip(&big, 0.0), Some(LipSample::hold(200)));
}
