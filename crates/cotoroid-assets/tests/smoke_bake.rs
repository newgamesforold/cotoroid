// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The smoke-flipbook baker (ADR-0004 section 30): determinism, the stamp,
//! the DDS containers, empty frame borders, the six-way renderer on a static
//! sphere, the motion map's units and sign, and colour dilation. Every volume
//! here is synthetic and small.

use cotoroid_assets::dds::{Dds, StoredFormat, full_chain_len};
use cotoroid_assets::smoke_bake::render::{Shading, Volume, render_frame};
use cotoroid_assets::smoke_bake::sim::{advect, at};
use cotoroid_assets::smoke_bake::{
    self as sb, SMOKE_BAKER_VERSION, SmokeBakeOptions, VARIANTS, dilate,
};

fn small() -> SmokeBakeOptions {
    SmokeBakeOptions {
        grid: 16,
        frames: [2, 2],
        frame_px: 32,
        mv_px: 16,
        seed: 7,
    }
}

fn shading() -> Shading {
    Shading {
        sigma: 30.0,
        albedo: 1.0,
        light_scale: 1.0,
        ms_a: 0.5,
        ms_b: 0.4,
        ms_octaves: 4,
    }
}

/// A ball of density 1 of radius `r` (domain units) at `c`.
fn sphere(n: usize, c: [f32; 3], r: f32) -> Vec<f32> {
    let mut d = vec![0.0; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = [
                    (x as f32 + 0.5) / n as f32 - c[0],
                    (y as f32 + 0.5) / n as f32 - c[1],
                    (z as f32 + 0.5) / n as f32 - c[2],
                ];
                let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                d[at(n, x, y, z)] = if l < r { 1.0 } else { 0.0 };
            }
        }
    }
    d
}

/// Coverage-weighted mean of one light over a pixel region.
fn mean_light(
    fr: &sb::render::FrameRender,
    light: usize,
    keep: impl Fn(usize, usize) -> bool,
) -> f32 {
    let (mut s, mut w) = (0.0, 0.0);
    for y in 0..fr.px {
        for x in 0..fr.px {
            let i = y * fr.px + x;
            if fr.alpha[i] > 0.0 && keep(x, y) {
                s += fr.light[light][i] * fr.alpha[i];
                w += fr.alpha[i];
            }
        }
    }
    s / w
}

#[test]
fn two_bakes_give_identical_bytes() {
    let a = sb::encode_set(&sb::bake(&small()).unwrap()).unwrap();
    // The second bake runs on one thread: the parallel loops must not
    // depend on how the work is split.
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let b = one.install(|| sb::encode_set(&sb::bake(&small()).unwrap()).unwrap());
    assert_eq!(a.len(), b.len());
    for ((na, ba), (nb, bb)) in a.iter().zip(&b) {
        assert_eq!(na, nb);
        assert!(ba == bb, "{na} differs between two bakes");
    }
    let other = SmokeBakeOptions { seed: 8, ..small() };
    let c = sb::encode_set(&sb::bake(&other).unwrap()).unwrap();
    assert_ne!(a[0].1, c[0].1, "the seed changes the smoke");
}

#[test]
fn the_stamp_has_every_field_and_the_set_is_written_in_place() {
    let opts = small();
    let bake = sb::bake(&opts).unwrap();
    let files = sb::encode_set(&bake).unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join(sb::SMOKE_DIR);
    assert_eq!(sb::needs_bake(&dir), Some("missing"));
    sb::write_set(&files, &dir).unwrap();

    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("stamp.json")).unwrap()).unwrap();
    assert_eq!(json["baker_version"], SMOKE_BAKER_VERSION);
    assert_eq!(json["grid"], 16);
    assert_eq!(json["frames"], serde_json::json!([2, 2]));
    assert_eq!(json["frame_px"], 32);
    assert_eq!(json["mv_px"], 16);
    assert!(json["mv_range"].as_f64().unwrap() > 0.0);
    assert!(json["light_scale"].as_f64().unwrap() > 0.0);
    assert_eq!(
        json["variants"],
        serde_json::json!(["billow", "curl", "rise"])
    );
    assert_eq!(json["seed"], 7);
    assert_eq!(json.as_object().unwrap().len(), 9, "{json}");

    for f in sb::set_files(&bake.stamp) {
        assert!(dir.join(&f).is_file(), "{f}");
    }
    assert!(sb::set_matches(&dir, &opts));
    assert!(!sb::set_matches(
        &dir,
        &SmokeBakeOptions {
            grid: 24,
            ..opts.clone()
        }
    ));
    assert_eq!(sb::needs_bake(&dir), None);

    // Rewriting replaces the set and leaves no temporary folders behind.
    sb::write_set(&files, &dir).unwrap();
    let names: Vec<String> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [sb::SMOKE_DIR]);

    // An older baker version asks for a rebake.
    let mut old = bake.stamp.clone();
    old.baker_version = 0;
    std::fs::write(dir.join("stamp.json"), serde_json::to_vec(&old).unwrap()).unwrap();
    assert_eq!(sb::needs_bake(&dir), Some("older baker version"));
}

#[test]
fn the_dds_files_are_linear_bc7_with_full_chains() {
    let opts = small();
    let bake = sb::bake(&opts).unwrap();
    for (name, bytes) in sb::encode_set(&bake).unwrap() {
        if name == "stamp.json" {
            continue;
        }
        let dds = Dds::read(&bytes).unwrap();
        let side = if name.ends_with(".mv.dds") {
            16 * 2
        } else {
            32 * 2
        };
        assert_eq!(dds.format, StoredFormat::Bc7, "{name}");
        assert!(!dds.srgb, "{name}");
        assert_eq!((dds.width, dds.height), (side, side), "{name}");
        assert_eq!(dds.mips(), full_chain_len(side, side), "{name}");
        assert!(!dds.is_cube());
        let top = dds.decode_rgba8(0, 0).unwrap();
        if name.ends_with(".neg.dds") {
            // A is reserved and written as 255 (BC7 may round it to 254).
            assert!(top.chunks(4).all(|p| p[3] >= 250), "{name}: A is reserved");
        }
    }
    for v in &bake.variants {
        assert!(v.neg.chunks(4).all(|p| p[3] == 255), "{}: neg A", v.name);
    }
}

#[test]
fn frame_borders_are_empty_and_the_middle_is_not() {
    let opts = SmokeBakeOptions {
        grid: 24,
        frames: [2, 2],
        frame_px: 48,
        mv_px: 24,
        seed: 3,
    };
    for spec in &VARIANTS {
        let frames = sb::simulate_frames(&opts, spec);
        let v = sb::pack_variant(&opts, spec.name, &frames);
        let (fw, cols) = (48, 2);
        let aw = v.atlas_px[0] as usize;
        let border = 3;
        for (f, fr) in frames.iter().enumerate() {
            let (cx, cy) = (f % cols, f / cols);
            for y in 0..fw {
                for x in 0..fw {
                    let a = v.pos[((cy * fw + y) * aw + cx * fw + x) * 4 + 3];
                    let edge = x < border || y < border || x >= fw - border || y >= fw - border;
                    if edge {
                        assert_eq!(a, 0, "{} frame {f} ({x},{y})", spec.name);
                    }
                }
            }
            if f == 0 {
                let mid = fr.alpha[(fw / 2) * fw + fw / 2];
                assert!(mid > 0.5, "{}: the birth core is dense ({mid})", spec.name);
            }
        }
        // The puff thins over its life.
        let first = v.stats.row_coverage[0];
        assert!(first > 0.05, "{}: {first}", spec.name);
    }
}

#[test]
fn a_sphere_is_lit_on_the_side_of_the_light() {
    let n = 32;
    let density = sphere(n, [0.5, 0.5, 0.5], 0.3);
    let zero = vec![0.0; n * n * n];
    let vol = Volume {
        n,
        density: &density,
        vel: [&zero, &zero],
    };
    let fr = render_frame(&vol, &shading(), 64, 32, 0.05);
    let px = fr.px;
    let half = px / 2;
    // +Y (G of pos): the top half (image rows above the middle) is brighter.
    let top = mean_light(&fr, 1, |_, y| y < half);
    let bottom = mean_light(&fr, 1, |_, y| y >= half);
    assert!(top > 2.0 * bottom, "+Y top {top} bottom {bottom}");
    // +X (R of pos): the right half is brighter.
    let right = mean_light(&fr, 0, |x, _| x >= half);
    let left = mean_light(&fr, 0, |x, _| x < half);
    assert!(right > 2.0 * left, "+X right {right} left {left}");
    // -X and -Y mirror them.
    assert!(mean_light(&fr, 3, |x, _| x < half) > mean_light(&fr, 3, |x, _| x >= half));
    assert!(mean_light(&fr, 4, |_, y| y >= half) > mean_light(&fr, 4, |_, y| y < half));
    // Behind (-Z, B of neg) the rim lets light through and the core does not;
    // the camera-side light (+Z) is bright everywhere.
    let c = (px / 2) as f32;
    let radius = 0.3 * px as f32;
    let dist = |x: usize, y: usize| {
        let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
        (dx * dx + dy * dy).sqrt()
    };
    let rim = |x: usize, y: usize| (0.8 * radius..radius).contains(&dist(x, y));
    let core = |x: usize, y: usize| dist(x, y) < 0.4 * radius;
    let back_rim = mean_light(&fr, 5, rim);
    let back_core = mean_light(&fr, 5, core);
    let front_rim = mean_light(&fr, 2, rim);
    let front_core = mean_light(&fr, 2, core);
    assert!(
        back_rim > 2.0 * back_core,
        "-Z rim {back_rim} core {back_core}"
    );
    assert!(
        back_rim / front_rim > 2.0 * back_core / front_core,
        "relative to +Z: rim {back_rim}/{front_rim}, core {back_core}/{front_core}"
    );
    assert!(front_core > 0.5, "+Z lights the facing core ({front_core})");
    // The opaque core and the empty corner.
    assert!(fr.alpha[(px / 2) * px + px / 2] > 0.99);
    assert_eq!(fr.alpha[0], 0.0);
}

/// Alpha-weighted centroid of a frame in frame widths (u right, v down).
fn centroid(fr: &sb::render::FrameRender) -> [f32; 2] {
    let (mut s, mut w) = ([0.0_f32; 2], 0.0);
    for y in 0..fr.px {
        for x in 0..fr.px {
            let a = fr.alpha[y * fr.px + x];
            s[0] += a * (x as f32 + 0.5) / fr.px as f32;
            s[1] += a * (y as f32 + 0.5) / fr.px as f32;
            w += a;
        }
    }
    [s[0] / w, s[1] / w]
}

#[test]
fn the_motion_map_matches_a_known_uniform_velocity() {
    let n = 32;
    // A soft blob (the solver's smoke is smooth; a hard-edged ball would
    // measure the advection's edge diffusion instead).
    let density: Vec<f32> = sphere(n, [0.45, 0.5, 0.5], 0.2)
        .iter()
        .enumerate()
        .map(|(i, &inside)| {
            let (x, y, z) = (i % n, i / n % n, i / (n * n));
            let p = [
                (x as f32 + 0.5) / n as f32 - 0.45,
                (y as f32 + 0.5) / n as f32 - 0.5,
                (z as f32 + 0.5) / n as f32 - 0.5,
            ];
            let r2 = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]) / (0.2 * 0.2);
            inside * (1.0 - r2) * (1.0 - r2)
        })
        .collect();
    // Velocity right and up, in domain units per unit time.
    let (vx, vy) = (0.4_f32, 0.6_f32);
    let len = n * n * n;
    let vel = [vec![vx; len], vec![vy; len], vec![0.0; len]];
    let frame_dt = 0.05;
    let shade = Shading {
        sigma: 10.0,
        ..shading()
    };
    let vol = Volume {
        n,
        density: &density,
        vel: [&vel[0], &vel[1]],
    };
    let fr = render_frame(&vol, &shade, 64, 32, frame_dt);
    let expect = [vx * frame_dt, -vy * frame_dt];
    let mut checked = 0;
    for (d, a) in fr.mv.iter().zip(&fr.mv_alpha) {
        if *a > 0.01 {
            assert!((d[0] - expect[0]).abs() < 1e-4, "{d:?} vs {expect:?}");
            assert!((d[1] - expect[1]).abs() < 1e-4, "{d:?} vs {expect:?}");
            checked += 1;
        }
    }
    assert!(checked > 20);
    assert!(
        expect[1] < 0.0,
        "up in the volume is up the image: v is negative"
    );

    // The solver's advection over one frame moves the rendered smoke by the
    // same displacement.
    let mut moved = density.clone();
    let steps = 4;
    for _ in 0..steps {
        moved = advect(n, &vel, &[&moved], frame_dt / steps as f32)
            .pop()
            .unwrap();
    }
    let next = render_frame(
        &Volume {
            n,
            density: &moved,
            vel: [&vel[0], &vel[1]],
        },
        &shade,
        64,
        32,
        frame_dt,
    );
    let (c0, c1) = (centroid(&fr), centroid(&next));
    let shift = [c1[0] - c0[0], c1[1] - c0[1]];
    assert!(
        (shift[0] - expect[0]).abs() < 0.006,
        "{shift:?} vs {expect:?}"
    );
    assert!(
        (shift[1] - expect[1]).abs() < 0.006,
        "{shift:?} vs {expect:?}"
    );

    // Encoded in a packed atlas, the decoded value round-trips within one
    // 8-bit step, and the last frame holds zero.
    let opts = SmokeBakeOptions {
        grid: n,
        frames: [2, 1],
        frame_px: 64,
        mv_px: 32,
        seed: 1,
    };
    let v = sb::pack_variant(&opts, "t", &[fr.clone(), fr]);
    let mw = v.mv_atlas_px[0] as usize;
    let step = 2.0 * sb::MV_RANGE / 255.0;
    let decode = |b: u8| (f32::from(b) / 255.0 - 0.5) * 2.0 * sb::MV_RANGE;
    let mid = (16 * mw + 14) * 4; // inside the blob of frame 0
    assert!((decode(v.mv[mid]) - expect[0]).abs() <= step);
    assert!((decode(v.mv[mid + 1]) - expect[1]).abs() <= step);
    let last = (16 * mw + 32 + 14) * 4;
    assert!(decode(v.mv[last]).abs() <= step && decode(v.mv[last + 1]).abs() <= step);
}

#[test]
fn dilation_leaves_no_black_texel_beside_a_covered_one() {
    // A static sphere rendered and packed: every uncovered texel next to a
    // covered one carries a covered neighbour's colour, not black.
    let n = 24;
    let density = sphere(n, [0.5, 0.5, 0.5], 0.25);
    let zero = vec![0.0; n * n * n];
    let vol = Volume {
        n,
        density: &density,
        vel: [&zero, &zero],
    };
    let fr = render_frame(&vol, &shading(), 48, 24, 0.05);
    let opts = SmokeBakeOptions {
        grid: n,
        frames: [1, 1],
        frame_px: 48,
        mv_px: 24,
        seed: 1,
    };
    let v = sb::pack_variant(&opts, "t", std::slice::from_ref(&fr));
    let w = 48;
    let mut checked = 0;
    for y in 0..w {
        for x in 0..w {
            let i = y * w + x;
            if fr.alpha[i] > 0.0 {
                continue;
            }
            let p = &v.pos[i * 4..i * 4 + 4];
            let q = &v.neg[i * 4..i * 4 + 4];
            assert_eq!(p[3], 0);
            assert_eq!(q[3], 255);
            let near = [(1_isize, 0_isize), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .any(|(dx, dy)| {
                    let (xx, yy) = (x as isize + dx, y as isize + dy);
                    (0..w as isize).contains(&xx)
                        && (0..w as isize).contains(&yy)
                        && fr.alpha[yy as usize * w + xx as usize] > 0.0
                });
            // Front-lit (+Z) colour is bright on the whole outline.
            if near {
                assert!(p[2] > 64, "({x},{y}) pos {p:?}");
                checked += 1;
            }
            // Every empty texel has some colour (no black anywhere).
            assert!(p[..3].iter().any(|&c| c > 0) || q[..3].iter().any(|&c| c > 0));
        }
    }
    assert!(checked > 30);

    // The generic helper: nearest covered value, 4-connected, kept channels
    // untouched, and a fallback when nothing is covered.
    let mut px = vec![[0_u8, 9]; 5];
    px[3] = [200, 1];
    let covered = [false, false, false, true, false];
    dilate(&mut px, &covered, 5, 1, &[1], [7, 7]);
    assert_eq!(px, [[200, 9], [200, 9], [200, 9], [200, 1], [200, 9]]);
    let mut px = vec![[0_u8, 9]; 3];
    dilate(&mut px, &[false; 3], 3, 1, &[1], [7, 7]);
    assert_eq!(px, [[7, 9]; 3]);
}
