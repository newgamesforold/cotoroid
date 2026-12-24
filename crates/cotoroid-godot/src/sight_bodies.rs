// SPDX-License-Identifier: GPL-3.0-or-later

//! The models that can block the conversation camera's view, as triangles:
//! a segment must enter a model's bounding sphere and
//! then cross one of its triangles. A skinned mesh is posed on the CPU from
//! its skeleton as it stands now (linear blend skinning, the way Godot draws
//! it), so a creature blocks where it is drawn, not where its bind pose lies.
//!
//! A mesh's rest data (positions, bone indices and weights, triangles) is
//! read from the mesh once and kept by the mesh's instance id; reading it
//! fetches the surface from the rendering server, so it happens on the first
//! test that reaches the model, not every frame. The pure parts (skinning a
//! point, the segment-triangle and segment-sphere tests) need no engine.

use std::collections::BTreeMap;
use std::rc::Rc;

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, Mesh, MeshInstance3D, Skeleton3D};
use godot::prelude::*;

/// A point in Godot's axes, metres.
pub type P = [f64; 3];

/// The radius of the coarse test around a holder's root before its model is
/// posed, metres: no creature reaches further from its root.
pub const COARSE_RADIUS_M: f64 = 3.0;
/// How far above the root the coarse sphere's centre stands, metres.
pub const COARSE_RAISE_M: f64 = 1.0;

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Whether the segment `a` to `b` comes within `radius` of `centre`.
#[must_use]
pub fn segment_near_point(a: P, b: P, centre: P, radius: f64) -> bool {
    let d = sub(b, a);
    let f = sub(a, centre);
    let dd = dot(d, d);
    let t = if dd < 1e-12 {
        0.0
    } else {
        (-dot(f, d) / dd).clamp(0.0, 1.0)
    };
    let c = [f[0] + d[0] * t, f[1] + d[1] * t, f[2] + d[2] * t];
    dot(c, c) <= radius * radius
}

/// Whether the segment `a` to `b` crosses the triangle `v0 v1 v2` (either
/// face; a segment in the triangle's plane does not count).
#[must_use]
pub fn segment_crosses_triangle(a: P, b: P, v0: P, v1: P, v2: P) -> bool {
    let d = sub(b, a);
    let e1 = sub(v1, v0);
    let e2 = sub(v2, v0);
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1.0 / det;
    let s = sub(a, v0);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = dot(e2, q) * inv;
    (0.0..=1.0).contains(&t)
}

/// One mesh's rest data as the sight test reads it.
#[derive(Debug, Default)]
pub struct MeshData {
    /// Rest positions, the mesh's own space.
    pub verts: Vec<P>,
    /// Skin bind indices, `per_vertex` for each vertex (empty when rigid).
    pub bones: Vec<i32>,
    /// The weights of those binds.
    pub weights: Vec<f32>,
    /// Bones per vertex: 4 or 8, 0 for a rigid mesh.
    pub per_vertex: usize,
    /// Triangles as indices into `verts`.
    pub tris: Vec<[u32; 3]>,
}

impl MeshData {
    /// A vertex posed by the bind transforms (`binds[i]` takes a rest point
    /// of bind `i` to where it is drawn), or by `rigid` for a rigid mesh or a
    /// vertex with no usable weight.
    #[must_use]
    pub fn posed(&self, i: usize, binds: &[Transform3D], rigid: &Transform3D) -> P {
        let v = self.verts.get(i).copied().unwrap_or_default();
        let point = Vector3::new(v[0] as f32, v[1] as f32, v[2] as f32);
        if self.per_vertex == 0 || binds.is_empty() {
            return p_of(*rigid * point);
        }
        let mut sum = [0.0_f64; 3];
        let mut total = 0.0_f64;
        for k in 0..self.per_vertex {
            let at = i * self.per_vertex + k;
            let (Some(&bone), Some(&w)) = (self.bones.get(at), self.weights.get(at)) else {
                continue;
            };
            let Some(xf) = usize::try_from(bone).ok().and_then(|b| binds.get(b)) else {
                continue;
            };
            if w <= 0.0 {
                continue;
            }
            let q = p_of(*xf * point);
            let w = f64::from(w);
            sum = [sum[0] + q[0] * w, sum[1] + q[1] * w, sum[2] + q[2] * w];
            total += w;
        }
        if total <= 1e-9 {
            return p_of(*rigid * point);
        }
        [sum[0] / total, sum[1] / total, sum[2] / total]
    }
}

fn p_of(v: Vector3) -> P {
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}

/// A model posed for the sight test: its triangles where they are drawn
/// (Godot axes) and their bounding sphere.
#[derive(Debug, Default)]
pub struct PosedBody {
    tris: Vec<[P; 3]>,
    centre: P,
    radius: f64,
}

impl PosedBody {
    /// A body from triangles already posed.
    #[must_use]
    pub fn from_triangles(tris: Vec<[P; 3]>) -> Self {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in tris.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if tris.is_empty() {
            return Self::default();
        }
        let centre = [
            (lo[0] + hi[0]) / 2.0,
            (lo[1] + hi[1]) / 2.0,
            (lo[2] + hi[2]) / 2.0,
        ];
        let half = sub(hi, centre);
        Self {
            tris,
            centre,
            radius: dot(half, half).sqrt(),
        }
    }

    /// Whether the segment `a` to `b` (Godot axes) crosses the model.
    #[must_use]
    pub fn meets(&self, a: P, b: P) -> bool {
        !self.tris.is_empty()
            && segment_near_point(a, b, self.centre, self.radius)
            && self
                .tris
                .iter()
                .any(|t| segment_crosses_triangle(a, b, t[0], t[1], t[2]))
    }
}

/// The rest data of meshes read so far, by the mesh's instance id.
pub type MeshCache = BTreeMap<i64, Rc<MeshData>>;

/// Reads a mesh's triangle surfaces (positions, skin, indices).
fn read_mesh(mesh: &Gd<Mesh>) -> MeshData {
    let mut out = MeshData::default();
    let array_mesh = mesh.clone().try_cast::<ArrayMesh>().ok();
    for s in 0..mesh.get_surface_count() {
        if array_mesh
            .as_ref()
            .is_some_and(|m| m.surface_get_primitive_type(s) != PrimitiveType::TRIANGLES)
        {
            continue;
        }
        let arrays = mesh.surface_get_arrays(s);
        let get = |t: ArrayType| arrays.get(t.ord() as usize);
        let Some(verts) =
            get(ArrayType::VERTEX).and_then(|v| v.try_to::<PackedVector3Array>().ok())
        else {
            continue;
        };
        let base = out.verts.len();
        let count = verts.len();
        let bones = get(ArrayType::BONES).and_then(|v| v.try_to::<PackedInt32Array>().ok());
        let weights = get(ArrayType::WEIGHTS).and_then(|v| v.try_to::<PackedFloat32Array>().ok());
        let per_vertex = match (&bones, &weights) {
            (Some(b), Some(w)) if count > 0 && b.len() == w.len() && b.len() % count == 0 => {
                b.len() / count
            }
            _ => 0,
        };
        if base > 0 && per_vertex != out.per_vertex {
            // Surfaces of one mesh share one skin layout; a mixed mesh keeps
            // the first surface's and drops the others.
            continue;
        }
        out.per_vertex = per_vertex;
        out.verts.extend(verts.as_slice().iter().copied().map(p_of));
        if per_vertex > 0
            && let (Some(b), Some(w)) = (bones, weights)
        {
            out.bones.extend_from_slice(b.as_slice());
            out.weights.extend_from_slice(w.as_slice());
        }
        let at = |i: usize| u32::try_from(base + i).unwrap_or(u32::MAX);
        match get(ArrayType::INDEX).and_then(|v| v.try_to::<PackedInt32Array>().ok()) {
            Some(ix) if !ix.is_empty() => {
                for t in ix.as_slice().as_chunks::<3>().0 {
                    let i = |k: usize| usize::try_from(t[k]).unwrap_or(usize::MAX);
                    if (0..3).all(|k| i(k) < count) {
                        out.tris.push([at(i(0)), at(i(1)), at(i(2))]);
                    }
                }
            }
            _ => {
                for t in 0..count / 3 {
                    out.tris.push([at(3 * t), at(3 * t + 1), at(3 * t + 2)]);
                }
            }
        }
    }
    out
}

/// The bind transforms of a skinned mesh instance: for each bind of its
/// skin, the transform from the bind's rest space to where Godot draws it
/// (the instance's global transform, the bone's pose in its skeleton, the
/// bind pose). Empty when the instance has no skin or skeleton.
fn bind_transforms(mi: &Gd<MeshInstance3D>) -> Vec<Transform3D> {
    let Some(skin) = mi.get_skin() else {
        return Vec::new();
    };
    let path = mi.get_skeleton_path();
    if path.is_empty() {
        return Vec::new();
    }
    let Some(skeleton) = mi
        .get_node_or_null(&path)
        .and_then(|n| n.try_cast::<Skeleton3D>().ok())
    else {
        return Vec::new();
    };
    let to_world = mi.get_global_transform();
    (0..skin.get_bind_count())
        .map(|i| {
            let mut bone = skin.get_bind_bone(i);
            if bone < 0 {
                bone = skeleton.find_bone(&skin.get_bind_name(i).to_string());
            }
            if bone < 0 {
                return to_world;
            }
            to_world * skeleton.get_bone_global_pose(bone) * skin.get_bind_pose(i)
        })
        .collect()
}

/// The model under a holder posed as it stands: its visible meshes that
/// cast a shadow (the model's own geometry, not the halos, rings and effects
/// drawn beside it, which never do). `None` for a holder with no such mesh.
pub fn pose_body(holder: &Gd<Node3D>, cache: &mut MeshCache) -> Option<PosedBody> {
    let mut tris = Vec::new();
    let mut stack: Vec<Gd<Node>> = vec![holder.clone().upcast()];
    while let Some(node) = stack.pop() {
        stack.extend(node.get_children().iter_shared());
        let Ok(mi) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        if !mi.is_visible_in_tree() || mi.get_cast_shadows_setting() == ShadowCastingSetting::OFF {
            continue;
        }
        let rigid = mi.get_global_transform();
        // A part scaled to nothing (a model hides some that way) draws nothing.
        if rigid.basis.determinant().abs() < 1e-9 {
            continue;
        }
        let Some(mesh) = mi.get_mesh() else {
            continue;
        };
        let key = mesh.instance_id().to_i64();
        let data = cache
            .entry(key)
            .or_insert_with(|| Rc::new(read_mesh(&mesh)))
            .clone();
        let binds = if data.per_vertex > 0 {
            bind_transforms(&mi)
        } else {
            Vec::new()
        };
        let posed: Vec<P> = (0..data.verts.len())
            .map(|i| data.posed(i, &binds, &rigid))
            .collect();
        for t in &data.tris {
            let at = |k: usize| {
                usize::try_from(t[k])
                    .ok()
                    .and_then(|i| posed.get(i))
                    .copied()
            };
            if let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) {
                tris.push([a, b, c]);
            }
        }
    }
    (!tris.is_empty()).then(|| PosedBody::from_triangles(tris))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_cross_and_miss_a_triangle() {
        let (v0, v1, v2) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        // Through the face, either way.
        assert!(segment_crosses_triangle(
            [0.2, 0.2, -1.0],
            [0.2, 0.2, 1.0],
            v0,
            v1,
            v2
        ));
        assert!(segment_crosses_triangle(
            [0.2, 0.2, 1.0],
            [0.2, 0.2, -1.0],
            v0,
            v1,
            v2
        ));
        // Beside it, stopping short of it, in its plane.
        assert!(!segment_crosses_triangle(
            [0.8, 0.8, -1.0],
            [0.8, 0.8, 1.0],
            v0,
            v1,
            v2
        ));
        assert!(!segment_crosses_triangle(
            [0.2, 0.2, -1.0],
            [0.2, 0.2, -0.1],
            v0,
            v1,
            v2
        ));
        assert!(!segment_crosses_triangle(
            [-1.0, 0.2, 0.0],
            [2.0, 0.2, 0.0],
            v0,
            v1,
            v2
        ));
    }

    #[test]
    fn segments_near_and_far_from_a_point() {
        let c = [0.0, 1.0, 0.0];
        assert!(segment_near_point(
            [-2.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
            c,
            0.5
        ));
        assert!(!segment_near_point(
            [-2.0, 1.6, 0.0],
            [2.0, 1.6, 0.0],
            c,
            0.5
        ));
        assert!(!segment_near_point(
            [1.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
            c,
            0.5
        ));
        assert!(segment_near_point([0.1, 1.0, 0.0], [0.1, 1.0, 0.0], c, 0.5));
    }

    /// A unit quad standing in x/y at z = 0, two triangles.
    fn wall() -> PosedBody {
        let (a, b, c, d) = (
            [-0.5, 0.0, 0.0],
            [0.5, 0.0, 0.0],
            [0.5, 2.0, 0.0],
            [-0.5, 2.0, 0.0],
        );
        PosedBody::from_triangles(vec![[a, b, c], [a, c, d]])
    }

    #[test]
    fn a_body_blocks_through_its_triangles_only() {
        let w = wall();
        assert!(w.meets([0.0, 1.0, -1.0], [0.0, 1.0, 1.0]));
        // Inside the bounding sphere but beside the quad.
        assert!(!w.meets([0.7, 1.0, -1.0], [0.7, 1.0, 1.0]));
        // Far away.
        assert!(!w.meets([5.0, 1.0, -1.0], [5.0, 1.0, 1.0]));
        assert!(!PosedBody::default().meets([0.0, 1.0, -1.0], [0.0, 1.0, 1.0]));
    }

    #[test]
    fn skinning_blends_the_binds_by_weight_and_falls_back_to_rigid() {
        let data = MeshData {
            verts: vec![[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            bones: vec![0, 1, 0, 0, 0, 0, 0, 0],
            weights: vec![0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            per_vertex: 4,
            tris: Vec::new(),
        };
        let up = Transform3D::new(Basis::IDENTITY, Vector3::new(0.0, 2.0, 0.0));
        let right = Transform3D::new(Basis::IDENTITY, Vector3::new(4.0, 0.0, 0.0));
        let rigid = Transform3D::new(Basis::IDENTITY, Vector3::new(0.0, 0.0, 9.0));
        // Half up, half right.
        assert_eq!(data.posed(0, &[up, right], &rigid), [3.0, 1.0, 0.0]);
        // No weight: the instance's own transform.
        assert_eq!(data.posed(1, &[up, right], &rigid), [1.0, 0.0, 9.0]);
        // No binds (no skeleton found): rigid too.
        assert_eq!(data.posed(0, &[], &rigid), [1.0, 0.0, 9.0]);
    }
}
