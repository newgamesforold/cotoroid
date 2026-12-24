// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordinates and small matrix helpers.
//!
//! # The KotOR to glTF mapping
//!
//! KotOR is right-handed with **Z up** (and +Y forward); glTF is right-handed
//! with **Y up** (and +Z towards the viewer). Both use metres here. The
//! mapping is the one the core uses towards Godot (`cotoroid-godot`: core
//! `(x, y, z)` to frontend `(x, z, -y)`):
//!
//! ```text
//!            | 1  0  0 |
//!   B =      | 0  0  1 |     (x', y', z') = (x, z, -y)
//!            | 0 -1  0 |
//! ```
//!
//! `B` is a rotation of -90 degrees about X (determinant +1), so handedness and
//! triangle winding are preserved and no face needs flipping. A node transform
//! `T` becomes `B T B^-1`: positions map with `B`, and a unit quaternion
//! `(w, x, y, z)` maps to `(w, x, z, -y)` (the axis rotates with `B`, the
//! angle stays). Mesh vertices and normals map with `B`. Texture coordinates
//! use `v' = 1 - v` because glTF images start at the top row and KotOR (OpenGL)
//! textures at the bottom.

/// Maps a KotOR vector (position, normal, translation) to glTF axes.
#[must_use]
pub fn kotor_to_gltf_vec3(v: [f32; 3]) -> [f32; 3] {
    [v[0], v[2], -v[1]]
}

/// Maps a KotOR quaternion stored `(w, x, y, z)` to a glTF quaternion
/// `[x, y, z, w]`, normalising it first (an all-zero quaternion becomes the
/// identity).
#[must_use]
pub fn kotor_to_gltf_quat(q: [f32; 4]) -> [f32; 4] {
    let [w, x, y, z] = q.map(f64::from);
    let len = (w * w + x * x + y * y + z * z).sqrt();
    let (w, x, y, z) = if len > 0.0 && len.is_finite() {
        (w / len, x / len, y / len, z / len)
    } else {
        (1.0, 0.0, 0.0, 0.0)
    };
    [x as f32, z as f32, (-y) as f32, w as f32]
}

/// Maps a KotOR texture coordinate to glTF.
#[must_use]
pub fn kotor_to_gltf_uv(uv: [f32; 2]) -> [f32; 2] {
    [uv[0], 1.0 - uv[1]]
}

/// Spherical linear interpolation between two unit quaternions `[x, y, z, w]`.
/// Takes the shortest path on the 4D sphere. Handles near-identical rotations
/// safely using normalized linear interpolation.
#[must_use]
#[allow(clippy::disallowed_methods)] // slerp transcendental float ops in asset conversion; see ADR-0006
pub fn quat_slerp(q0: [f32; 4], mut q1: [f32; 4], alpha: f32) -> [f32; 4] {
    let mut dot: f32 = q0.iter().zip(&q1).map(|(a, b)| a * b).sum();
    if dot < 0.0 {
        q1 = q1.map(|v| -v);
        dot = -dot;
    }
    let dot = dot.min(1.0);
    let (w0, w1) = if dot > 0.9995 {
        (1.0 - alpha, alpha)
    } else {
        let theta = dot.acos();
        let sin_theta = (1.0 - dot * dot).sqrt();
        if sin_theta <= 1e-6 {
            (1.0 - alpha, alpha)
        } else {
            (
                ((1.0 - alpha) * theta).sin() / sin_theta,
                (alpha * theta).sin() / sin_theta,
            )
        }
    };
    let result = [
        w0 * q0[0] + w1 * q1[0],
        w0 * q0[1] + w1 * q1[1],
        w0 * q0[2] + w1 * q1[2],
        w0 * q0[3] + w1 * q1[3],
    ];
    let len_sq = result[0] * result[0]
        + result[1] * result[1]
        + result[2] * result[2]
        + result[3] * result[3];
    if len_sq > 0.0 && len_sq.is_finite() {
        let inv = 1.0 / len_sq.sqrt();
        result.map(|v| v * inv)
    } else {
        q0
    }
}

/// A 4x4 matrix in column-major order (as glTF stores them).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f64; 16]);

impl Mat4 {
    /// The identity.
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]);

    /// Translation, rotation (quaternion `[x, y, z, w]`, normalised here) and
    /// scale, composed as `T * R * S`.
    #[must_use]
    pub fn from_trs(t: [f32; 3], q: [f32; 4], s: [f32; 3]) -> Self {
        let [x, y, z, w] = q.map(f64::from);
        let len = (x * x + y * y + z * z + w * w).sqrt();
        let (x, y, z, w) = if len > 0.0 && len.is_finite() {
            (x / len, y / len, z / len, w / len)
        } else {
            (0.0, 0.0, 0.0, 1.0)
        };
        let [sx, sy, sz] = s.map(f64::from);
        let r = [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ];
        Self([
            r[0] * sx,
            r[1] * sx,
            r[2] * sx,
            0.0,
            r[3] * sy,
            r[4] * sy,
            r[5] * sy,
            0.0,
            r[6] * sz,
            r[7] * sz,
            r[8] * sz,
            0.0,
            f64::from(t[0]),
            f64::from(t[1]),
            f64::from(t[2]),
            1.0,
        ])
    }

    /// `self * rhs`.
    #[must_use]
    pub fn mul(&self, rhs: &Self) -> Self {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [0.0; 16];
        for col in 0..4 {
            for row in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += a[k * 4 + row] * b[col * 4 + k];
                }
                out[col * 4 + row] = sum;
            }
        }
        Self(out)
    }

    /// Transforms a point.
    #[must_use]
    pub fn transform_point(&self, p: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        [
            m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
            m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
            m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        ]
    }

    /// The inverse of an affine matrix (last row `0 0 0 1`), or `None` when
    /// the 3x3 part is singular.
    #[must_use]
    pub fn inverse_affine(&self) -> Option<Self> {
        let m = &self.0;
        // 3x3 block, column-major: a[col][row].
        let (a, b, c) = (m[0], m[4], m[8]);
        let (d, e, f) = (m[1], m[5], m[9]);
        let (g, h, i) = (m[2], m[6], m[10]);
        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        let inv_det = 1.0 / det;
        let r = [
            (e * i - f * h) * inv_det,
            (c * h - b * i) * inv_det,
            (b * f - c * e) * inv_det,
            (f * g - d * i) * inv_det,
            (a * i - c * g) * inv_det,
            (c * d - a * f) * inv_det,
            (d * h - e * g) * inv_det,
            (b * g - a * h) * inv_det,
            (a * e - b * d) * inv_det,
        ];
        // r is row-major here: r[row * 3 + col].
        let (tx, ty, tz) = (m[12], m[13], m[14]);
        let it = [
            -(r[0] * tx + r[1] * ty + r[2] * tz),
            -(r[3] * tx + r[4] * ty + r[5] * tz),
            -(r[6] * tx + r[7] * ty + r[8] * tz),
        ];
        Some(Self([
            r[0], r[3], r[6], 0.0, r[1], r[4], r[7], 0.0, r[2], r[5], r[8], 0.0, it[0], it[1],
            it[2], 1.0,
        ]))
    }

    /// The matrix as single-precision floats.
    #[must_use]
    pub fn to_f32(&self) -> [f32; 16] {
        self.0.map(|v| v as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn axes_map_x_to_x_z_to_y_and_y_to_minus_z() {
        assert_eq!(kotor_to_gltf_vec3([1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
        assert_eq!(kotor_to_gltf_vec3([0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]);
        assert_eq!(kotor_to_gltf_vec3([0.0, 1.0, 0.0]), [0.0, 0.0, -1.0]);
    }

    #[test]
    fn mapping_is_a_proper_rotation() {
        // x cross y = z must still hold after the mapping.
        let x = kotor_to_gltf_vec3([1.0, 0.0, 0.0]);
        let y = kotor_to_gltf_vec3([0.0, 1.0, 0.0]);
        let z = kotor_to_gltf_vec3([0.0, 0.0, 1.0]);
        let cross = [
            x[1] * y[2] - x[2] * y[1],
            x[2] * y[0] - x[0] * y[2],
            x[0] * y[1] - x[1] * y[0],
        ];
        assert_eq!(cross, z);
    }

    #[test]
    fn identity_quaternion_stays_identity_and_zero_is_repaired() {
        assert_eq!(
            kotor_to_gltf_quat([1.0, 0.0, 0.0, 0.0]),
            [0.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(kotor_to_gltf_quat([0.0; 4]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(kotor_to_gltf_quat([f32::NAN; 4]), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn rotation_about_kotor_z_becomes_rotation_about_gltf_y() {
        // 90 degrees about KotOR +Z: w = cos 45, z = sin 45.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let q = kotor_to_gltf_quat([h, 0.0, 0.0, h]);
        assert!((q[0]).abs() < 1e-6 && (q[2]).abs() < 1e-6);
        assert!((q[1] - h).abs() < 1e-6 && (q[3] - h).abs() < 1e-6);
        // KotOR +X rotated 90 degrees about +Z is +Y; in glTF that is -Z.
        let m = Mat4::from_trs([0.0; 3], q, [1.0; 3]);
        assert!(close(m.transform_point([1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]));
    }

    #[test]
    fn trs_then_inverse_is_identity() {
        let q = kotor_to_gltf_quat([0.7, 0.1, -0.3, 0.5]);
        let m = Mat4::from_trs([1.0, -2.0, 3.0], q, [2.0, 2.0, 2.0]);
        let inv = m.inverse_affine().unwrap();
        let p = [0.3, 0.4, -0.5];
        assert!(close(inv.transform_point(m.transform_point(p)), p));
        let id = m.mul(&inv);
        for (a, b) in id.0.iter().zip(Mat4::IDENTITY.0) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn singular_matrices_have_no_inverse() {
        let m = Mat4::from_trs([0.0; 3], [0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 1.0]);
        assert!(m.inverse_affine().is_none());
    }

    #[test]
    fn uv_flip() {
        assert_eq!(kotor_to_gltf_uv([0.25, 0.0]), [0.25, 1.0]);
        assert_eq!(kotor_to_gltf_uv([0.0, 1.0]), [0.0, 0.0]);
    }

    #[test]
    #[allow(clippy::disallowed_methods)] // test verification float ops; see ADR-0006
    fn slerp_preserves_constant_angular_velocity_and_distinguishes_from_nlerp() {
        // Identity q0 to 120-degree rotation q1 around Z axis.
        // For 120 degrees: half-angle = 60 deg (pi/3 rad).
        // glTF quat [x, y, z, w]: [0.0, 0.0, sin(60 deg), cos(60 deg)]
        let sin_60 = (std::f32::consts::PI / 3.0).sin();
        let cos_60 = (std::f32::consts::PI / 3.0).cos();
        let q0 = [0.0, 0.0, 0.0, 1.0];
        let q1 = [0.0, 0.0, sin_60, cos_60];

        // Sample at non-midpoint alpha = 0.25:
        // Slerp must yield exactly 30 degrees (half-angle = 15 deg).
        let s = quat_slerp(q0, q1, 0.25);
        let angle_deg = 2.0 * s[3].clamp(-1.0, 1.0).acos().to_degrees();
        assert!(
            (angle_deg - 30.0).abs() < 1e-4,
            "expected 30.0 degrees at alpha 0.25, got {angle_deg}"
        );

        // Nlerp would have given ~27.80 degrees:
        let nlerp_z = 0.25 * sin_60;
        let nlerp_w = 1.0 + 0.25 * (cos_60 - 1.0);
        let nlerp_len = (nlerp_z * nlerp_z + nlerp_w * nlerp_w).sqrt();
        let nlerp_deg = 2.0 * (nlerp_w / nlerp_len).acos().to_degrees();
        assert!((nlerp_deg - 27.80).abs() < 0.1);
        assert!((angle_deg - nlerp_deg).abs() > 2.0);

        // Verify output is normalized (length == 1.0)
        let len = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2] + s[3] * s[3]).sqrt();
        assert!((len - 1.0).abs() < 1e-6);

        // Opposite-sign representation of q1 must yield identical rotation
        let q1_neg = q1.map(|v| -v);
        let s_neg = quat_slerp(q0, q1_neg, 0.25);
        let angle_neg_deg = 2.0 * s_neg[3].clamp(-1.0, 1.0).acos().to_degrees();
        assert!((angle_neg_deg - 30.0).abs() < 1e-4);
        assert!((s_neg[2] - s[2]).abs() < 1e-6 && (s_neg[3] - s[3]).abs() < 1e-6);

        // Near-identical rotations (e.g. angle ~ 0.0001 rad)
        let q_near = [0.0, 0.0, 0.00005, 0.99999999];
        let s_near = quat_slerp(q0, q_near, 0.5);
        let len_near = (s_near[0] * s_near[0]
            + s_near[1] * s_near[1]
            + s_near[2] * s_near[2]
            + s_near[3] * s_near[3])
            .sqrt();
        assert!((len_near - 1.0).abs() < 1e-6);
        assert!(!s_near[0].is_nan() && !s_near[3].is_nan());
    }
}
