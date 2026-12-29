// SPDX-License-Identifier: GPL-3.0-or-later
//! The Star Forge for the galaxy map (`star_forge_model.gd`, ADR-0040 amendment 3): a ball held by three tall fins with
//! spires on top, built here. The content has no model of the station, only an icon and a painted backdrop.

use std::f32::consts::TAU;

use siloxide::asset::{MeshData, Transform};
use siloxide::prelude::*;
use siloxide::render::{Material, MaterialId, MeshId, PackedMesh, ShadowCasting, SurfaceShader};
use siloxide::world::Mesh3d;

/// The picture by which the planet table's row is known.
pub const ICON: &str = "lbl_strforge";
/// How tall it is, in diameters of a globe. It stays inside the rings.
pub const HEIGHT: f32 = 1.18;

const SHADER: &str = include_str!("star_forge.wgsl");

/// A fin's outline from its foot to its top: height, inner radius, outer radius, half thickness. The ball at the middle
/// has radius 1. Two entries at one height make a step.
const FIN: [[f32; 4]; 13] = [
    [-6.10, 0.50, 0.78, 0.07],
    [-5.80, 0.44, 0.90, 0.13],
    [-3.50, 0.36, 1.24, 0.23],
    [-3.50, 0.34, 1.36, 0.27],
    [-1.75, 0.33, 1.64, 0.31],
    [-1.75, 0.33, 1.74, 0.34],
    [-0.06, 0.33, 1.98, 0.36],
    [-0.06, 0.33, 2.08, 0.41],
    [0.06, 0.33, 2.08, 0.41],
    [0.06, 0.33, 1.98, 0.36],
    [2.00, 0.36, 1.42, 0.27],
    [2.00, 0.36, 1.08, 0.23],
    [3.50, 0.42, 0.86, 0.16],
];
/// The spires on a fin's shoulder and top: radius out, foot height, tip height.
const SPIRES: [[f32; 3]; 5] = [
    [1.18, 2.0, 2.62],
    [1.32, 2.0, 2.85],
    [0.50, 3.5, 4.00],
    [0.64, 3.5, 4.30],
    [0.78, 3.5, 3.90],
];
const LOWEST: f32 = -6.1;
const HIGHEST: f32 = 4.3;

/// Where the four sides of a fin face, before it is turned: front, outwards, back and inwards.
const SIDES: [Vec3; 4] = [Vec3::Z, Vec3::X, Vec3::NEG_Z, Vec3::NEG_X];

/// The whole station, in its own measure: the ball has radius 1 at the middle. One fin is a little off the front.
#[must_use]
pub fn shape() -> MeshData {
    let mut mesh = MeshData::default();
    for place in 0..3u8 {
        let turn = Quat::from_rotation_y(TAU * f32::from(place) / 3.0 - 1.4);
        fin(&mut mesh, turn);
    }
    let ball = MeshData::sphere(1.0, 2.0, 48, 24);
    let first = mesh.positions.len() as u32;
    mesh.positions.extend(ball.positions);
    mesh.normals.extend(ball.normals);
    mesh.uvs.extend(ball.uvs);
    mesh.indices
        .extend(ball.indices.into_iter().map(|index| first + index));
    mesh
}

/// Puts the station of this height, centred, where its shape is shown.
#[must_use]
pub fn placed(height: f32) -> Transform {
    let size = height / (HIGHEST - LOWEST);
    Transform {
        translation: Vec3::Y * -0.5 * (HIGHEST + LOWEST) * size,
        scale: Vec3::splat(size),
        ..Transform::default()
    }
}

/// An outline's four corners, the fin pointing along +X: inner and outer on the +Z side, then back.
fn corners([y, inner, outer, half]: [f32; 4]) -> [Vec3; 4] {
    [
        Vec3::new(inner, y, half),
        Vec3::new(outer, y, half),
        Vec3::new(outer, y, -half),
        Vec3::new(inner, y, -half),
    ]
}

/// The walls between two outlines.
fn walls(mesh: &mut MeshData, turn: Quat, a: [Vec3; 4], b: [Vec3; 4]) {
    for (side, out) in SIDES.into_iter().enumerate() {
        let next = (side + 1) % 4;
        quad(mesh, turn, [a[side], a[next], b[next], b[side]], out);
    }
}

fn fin(mesh: &mut MeshData, turn: Quat) {
    quad(mesh, turn, corners(FIN[0]), Vec3::NEG_Y);
    quad(mesh, turn, corners(FIN[FIN.len() - 1]), Vec3::Y);
    for pair in FIN.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        if (low[0] - high[0]).abs() < 1e-4 {
            // A step: the wider of the two outlines shows its lid.
            if high[2] > low[2] {
                quad(mesh, turn, corners(high), Vec3::NEG_Y);
            } else {
                quad(mesh, turn, corners(low), Vec3::Y);
            }
            continue;
        }
        walls(mesh, turn, corners(low), corners(high));
    }
    for [out, foot, tip] in SPIRES {
        let foot = corners([foot, out - 0.035, out + 0.035, 0.035]);
        let tip = corners([tip, out - 0.008, out + 0.008, 0.008]);
        walls(mesh, turn, foot, tip);
        // The Godot model leaves the tips open; they are too small to see.
        quad(mesh, turn, tip, Vec3::Y);
    }
}

/// A flat quad that faces `out`, more or less, before the fin is turned.
fn quad(mesh: &mut MeshData, turn: Quat, corners: [Vec3; 4], out: Vec3) {
    let normal = (corners[2] - corners[0])
        .cross(corners[3] - corners[1])
        .normalize_or_zero();
    let is_back = normal.dot(out) < 0.0;
    let normal = if is_back { -normal } else { normal };
    let first = mesh.positions.len() as u32;
    for corner in corners {
        // Where the plates are on it.
        let across = if out.x.abs() < 0.5 {
            corner.x
        } else {
            corner.z
        };
        let up = if out.y.abs() > 0.5 {
            corner.z
        } else {
            corner.y
        };
        mesh.positions.push((turn * corner).to_array());
        mesh.normals.push((turn * normal).to_array());
        mesh.uvs.push([across, up]);
    }
    for mut triangle in [[0, 1, 2], [0, 2, 3]] {
        // Counter-clockwise is the front, as seen from where the normal points.
        let [a, b, c] = triangle.map(|corner: usize| corners[corner]);
        let side = if is_back { -1.0 } else { 1.0 };
        let faces = (corners[2] - corners[0]).cross(corners[3] - corners[1]);
        if (b - a).cross(c - a).dot(faces) * side < 0.0 {
            triangle.swap(1, 2);
        }
        mesh.indices
            .extend(triangle.map(|corner| first + corner as u32));
    }
}

/// The hull's plates, light and dark.
pub fn material() -> Result<Material, BoxError> {
    let shader = SurfaceShader::with_options("star_forge.wgsl", SHADER, &[], &[])?;
    Ok(Material::new(&shader))
}

/// Put the station under `holder`, this tall. Returns what has to be let go of with it.
pub fn show(
    tree: &mut Tree,
    holder: NodeId,
    height: f32,
) -> Result<(MeshId, MaterialId), BoxError> {
    let shape = PackedMesh::new(&shape())?;
    let material = material()?;
    let renderer = tree.renderer()?;
    let own = (
        renderer.create_mesh(shape)?,
        renderer.create_material(material),
    );
    let node = tree.spawn_3d(holder, "station", placed(height));
    let mut look = Mesh3d::new(own.0, own.1);
    look.instance.shadow = ShadowCasting::Off;
    tree.insert(node, look);
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangles(mesh: &MeshData) -> Vec<[Vec3; 3]> {
        let point = |index: u32| Vec3::from(mesh.positions[index as usize]);
        (mesh.indices.as_chunks::<3>().0.iter())
            .map(|corners| [corners[0], corners[1], corners[2]].map(point))
            .collect()
    }

    /// The nearest triangle that a ray meets, and whether it meets its front.
    fn first_met(all: &[[Vec3; 3]], from: Vec3, to: Vec3) -> Option<bool> {
        let mut best: Option<(f32, bool)> = None;
        for [a, b, c] in all {
            let (first, second) = (*b - *a, *c - *a);
            let across = to.cross(second);
            let part = first.dot(across);
            if part.abs() < 1e-9 {
                continue;
            }
            let away = from - *a;
            let u = away.dot(across) / part;
            let turned = away.cross(first);
            let v = to.dot(turned) / part;
            let far = second.dot(turned) / part;
            if u < 0.0 || v < 0.0 || u + v > 1.0 || far <= 0.0 {
                continue;
            }
            if best.is_none_or(|(best, _)| far < best) {
                best = Some((far, first.cross(second).dot(to) < 0.0));
            }
        }
        best.map(|(_, is_front)| is_front)
    }

    #[test]
    fn every_face_turns_the_way_its_normal_points() {
        let mesh = shape();
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.positions.len(), mesh.uvs.len());
        for corners in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|at| Vec3::from(mesh.positions[corners[at] as usize]));
            let face = (b - a).cross(c - a);
            for index in corners {
                let normal = Vec3::from(mesh.normals[*index as usize]);
                assert!((normal.length() - 1.0).abs() < 1e-3, "{normal}");
                assert!(face.dot(normal) > 0.0, "{a} {b} {c} against {normal}");
            }
        }
    }

    /// Nothing is open and nothing is inside out: what is seen first from any side is a front.
    #[test]
    fn only_fronts_are_seen_from_outside() {
        let all = triangles(&shape());
        let mut hits = 0;
        for turn in 0..24u8 {
            let turn = Quat::from_rotation_y(TAU * f32::from(turn) / 24.0 + 0.013);
            for pitch in [-1.5, -0.6, -0.1, 0.3, 0.9, 1.5] {
                let to = turn * Quat::from_rotation_x(pitch) * Vec3::NEG_Z;
                let side = to.any_orthonormal_vector();
                let up = to.cross(side);
                for step in 0..121u8 {
                    let across = f32::from(step % 11) - 5.0 + 0.037;
                    let along = f32::from(step / 11) - 5.0 + 0.041;
                    let from = -to * 30.0 + side * across * 0.9 + up * along * 1.1;
                    if let Some(is_front) = first_met(&all, from, to) {
                        assert!(is_front, "a back is seen from {from} towards {to}");
                        hits += 1;
                    }
                }
            }
        }
        assert!(hits > 1000, "{hits}");
    }

    #[test]
    fn it_stands_as_tall_as_asked_around_its_middle() {
        let mesh = shape();
        let bounds = mesh.bounds().expect("a shape");
        assert!((bounds.min.y - LOWEST).abs() < 1e-4 && (bounds.max.y - HIGHEST).abs() < 1e-4);
        // The fins reach farther than the ball, and no farther than their widest outline.
        let across = |point: &[f32; 3]| Vec2::new(point[0], point[2]).length();
        let widest = mesh.positions.iter().map(across).fold(0.0, f32::max);
        assert!((2.08..2.13).contains(&widest), "{widest}");
        let shown = bounds.transformed(&placed(HEIGHT).to_affine());
        assert!((shown.max.y - shown.min.y - HEIGHT).abs() < 1e-4);
        assert!(shown.center().y.abs() < 1e-4);
    }

    #[test]
    fn one_fin_stands_a_little_off_the_front() {
        let point = |p: &[f32; 3]| Vec3::from(*p);
        let front = shape()
            .positions
            .iter()
            .map(point)
            .filter(|p| p.y.abs() < 0.1)
            .max_by(|a, b| a.z.total_cmp(&b.z))
            .expect("points at the middle");
        assert!(front.z > 1.8 && front.x.abs() < 0.8, "{front}");
    }

    #[test]
    fn the_shader_can_be_read() -> Result<(), BoxError> {
        material()?;
        Ok(())
    }
}
