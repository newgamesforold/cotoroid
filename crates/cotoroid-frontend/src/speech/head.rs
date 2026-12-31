// SPDX-License-Identifier: GPL-3.0-or-later

//! From a mouth in millimetres to the bones of one head.
//!
//! The games' heads share seven bones for the mouth, but not where they are, nor how thick the lips are. So a head is
//! measured once: some poses are tried, and what is seen between the lips from the front tells how the jaw and the lips
//! open them. That is even enough to be told by four numbers.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use super::movement::Mouth;

const JAW: &str = "f_jaw_g";
const UPPER: &str = "f_um_g";
const LOWER: [&str; 2] = ["f_llm_g", "f_rlm_g"];
const CORNERS: [&str; 2] = ["f_lmc_g", "f_rmc_g"];
const TONGUE: &str = "f_tonguetip_g";

/// How far apart the corners are on a face of usual size, in mm.
const USUAL_WIDTH: f32 = 54.0;
/// How much of the way inward that a sound asks for the corners go. All of it, 12 mm for "oo", pinches the mouth of
/// these faces to little more than half its width; this much takes a fifth off, as people do.
const INWARD: f32 = 0.45;

type Vector = [f32; 3];
/// The columns of a turn and a scale, and a place.
type Matrix = [Vector; 4];

/// Where a bone goes, in the space of its parent. What is `None` stays as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct BonePose {
    /// As the model writes it.
    pub bone: Arc<str>,
    /// Metres.
    pub place: Option<Vector>,
    /// A quaternion: x, y, z, w.
    pub turn: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Deserialize)]
struct Node {
    #[serde(default)]
    name: String,
    #[serde(default)]
    children: Vec<usize>,
    #[serde(default)]
    translation: Vector,
    #[serde(default = "no_turn")]
    rotation: [f32; 4],
    #[serde(default = "no_scale")]
    scale: Vector,
    mesh: Option<usize>,
    skin: Option<usize>,
}

fn no_turn() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn no_scale() -> Vector {
    [1.0; 3]
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    meshes: Vec<Mesh>,
    #[serde(default)]
    skins: Vec<Skin>,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default)]
    buffer_views: Vec<View>,
}

#[derive(Debug, Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}

#[derive(Debug, Deserialize)]
struct Primitive {
    attributes: BTreeMap<String, usize>,
    indices: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Skin {
    joints: Vec<usize>,
    inverse_bind_matrices: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accessor {
    buffer_view: Option<usize>,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    #[serde(default)]
    byte_offset: usize,
    byte_stride: Option<usize>,
}

impl File {
    /// The rows of an accessor. Whole numbers stay as they are written.
    fn rows(&self, binary: &[u8], accessor: usize) -> Option<Vec<Vec<f32>>> {
        let own = self.accessors.get(accessor)?;
        let view = self.buffer_views.get(own.buffer_view?)?;
        let size = match own.component_type {
            5121 => 1,
            5123 => 2,
            5125 | 5126 => 4,
            _ => return None,
        };
        let width = match own.kind.as_str() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return None,
        };
        let start = view.byte_offset.checked_add(own.byte_offset)?;
        let step = view.byte_stride.unwrap_or(size * width);
        if own.count > binary.len() {
            return None;
        }
        (0..own.count)
            .map(|row| {
                let from = start.checked_add(row.checked_mul(step)?)?;
                let bytes = binary.get(from..from.checked_add(size * width)?)?;
                let number = |bytes: &[u8]| match *bytes {
                    [a] => f32::from(a),
                    [a, b] => f32::from(u16::from_le_bytes([a, b])),
                    [a, b, c, d] if own.component_type == 5126 => f32::from_le_bytes([a, b, c, d]),
                    [a, b, c, d] => u32::from_le_bytes([a, b, c, d]) as f32,
                    _ => 0.0,
                };
                Some(bytes.chunks_exact(size).map(number).collect())
            })
            .collect()
    }
}

fn matrix(place: Vector, [x, y, z, w]: [f32; 4], scale: Vector) -> Matrix {
    let turn = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    [
        turn[0].map(|own| own * scale[0]),
        turn[1].map(|own| own * scale[1]),
        turn[2].map(|own| own * scale[2]),
        place,
    ]
}

fn turned(by: &Matrix, own: Vector) -> Vector {
    std::array::from_fn(|row| by[0][row] * own[0] + by[1][row] * own[1] + by[2][row] * own[2])
}

fn moved(by: &Matrix, own: Vector) -> Vector {
    let turned = turned(by, own);
    std::array::from_fn(|row| turned[row] + by[3][row])
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    [
        turned(a, b[0]),
        turned(a, b[1]),
        turned(a, b[2]),
        moved(a, b[3]),
    ]
}

fn inverse(own: &Matrix) -> Option<Matrix> {
    let [a, b, c, place] = *own;
    let cross = |a: Vector, b: Vector| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let rows = [cross(b, c), cross(c, a), cross(a, b)];
    let size = a[0] * rows[0][0] + a[1] * rows[0][1] + a[2] * rows[0][2];
    if size.abs() < 1e-12 {
        return None;
    }
    let turn: [Vector; 3] =
        std::array::from_fn(|column| std::array::from_fn(|row| rows[row][column] / size));
    let back = turned(&[turn[0], turn[1], turn[2], [0.0; 3]], place);
    Some([turn[0], turn[1], turn[2], back.map(|own| -own)])
}

fn multiplied([ax, ay, az, aw]: [f32; 4], [bx, by, bz, bw]: [f32; 4]) -> [f32; 4] {
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// A bone of the mouth.
#[derive(Debug, Clone)]
struct Bone {
    node: usize,
    name: Arc<str>,
    place: Vector,
    /// From the space the face looks straight ahead in to that of the bone's parent, with the jaw as it was made.
    to_parent: Matrix,
    is_on_jaw: bool,
}

/// The mouth of one head.
#[derive(Debug, Clone)]
pub struct Head {
    jaw: Bone,
    jaw_turn: [f32; 4],
    upper: Bone,
    lower: [Bone; 2],
    corners: [Bone; 2],
    tongue: Option<Bone>,
    /// The size of the face against a usual one.
    size: f32,
    /// The opening of the lips in mm: a constant, and what a degree of the jaw, and a mm of the upper and of the lower
    /// lip, add to it.
    lips: [f32; 4],
    /// The gap of the teeth in mm: a constant, and what a degree of the jaw adds.
    teeth: [f32; 2],
}

/// What the measured numbers are when a face cannot be measured: those between Carth's and Atton's.
const USUAL_LIPS: [f32; 4] = [2.0, 1.45, 0.85, -0.96];
const USUAL_TEETH: [f32; 2] = [1.5, 1.12];

/// The bones for a jaw opened by so many degrees and lips moved by so many mm.
#[derive(Debug, Clone, Copy, Default)]
struct Moves {
    jaw: f32,
    upper: f32,
    lower: f32,
    lower_out: f32,
    lips: f32,
    wide: f32,
    out: f32,
    tongue: [f32; 2],
}

impl Head {
    /// The head of a converted model. `None` if the file is no such model, or lacks a bone of the jaw or the lips.
    #[must_use]
    pub fn read(glb: &[u8]) -> Option<Self> {
        let size = u32::from_le_bytes(glb.get(12..16)?.try_into().ok()?) as usize;
        if glb.get(..4)? != b"glTF" {
            return None;
        }
        let end = 20_usize.checked_add(size)?;
        let file: File = serde_json::from_slice(glb.get(20..end)?).ok()?;
        let binary = glb.get(end.checked_add(8)?..)?;
        let mut parents = vec![None; file.nodes.len()];
        for (index, node) in file.nodes.iter().enumerate() {
            for child in &node.children {
                // A tree has the parent before the child or after it, but never in a ring.
                *parents.get_mut(*child)? = Some(index);
            }
        }
        let find = |name: &str| {
            file.nodes
                .iter()
                .position(|node| node.name.eq_ignore_ascii_case(name))
        };
        let jaw = find(JAW)?;
        let skull = parents[jaw]?;
        let places = places(&file.nodes, &parents, &BTreeMap::new())?;
        let from_world = inverse(&places[skull])?;
        let bone = |name: &str| -> Option<Bone> {
            let node = find(name)?;
            let parent = parents[node]?;
            let mut above = Some(parent);
            while above.is_some_and(|own| own != jaw) {
                above = parents[above?];
            }
            Some(Bone {
                node,
                name: file.nodes[node].name.as_str().into(),
                place: file.nodes[node].translation,
                to_parent: inverse(&product(&from_world, &places[parent]))?,
                is_on_jaw: above.is_some(),
            })
        };
        let mut head = Self {
            jaw: bone(JAW)?,
            jaw_turn: file.nodes[jaw].rotation,
            upper: bone(UPPER)?,
            lower: [bone(LOWER[0])?, bone(LOWER[1])?],
            corners: [bone(CORNERS[0])?, bone(CORNERS[1])?],
            tongue: bone(TONGUE),
            size: 1.0,
            lips: USUAL_LIPS,
            teeth: USUAL_TEETH,
        };
        // Seen from the front, the corners are left and right of each other and in front of the jaw's hinge.
        let seen = |bone: &Bone| moved(&from_world, places[bone.node][3]).map(|own| own * 1000.0);
        let (left, right, hinge, lip) = (
            seen(&head.corners[0]),
            seen(&head.corners[1]),
            seen(&head.jaw),
            seen(&head.upper),
        );
        let width = (left[0] - right[0]).abs();
        let is_face = (15.0..250.0).contains(&width)
            && lip[2] < hinge[2] - 0.5 * width
            && lip[1] < hinge[1] + 0.3 * width;
        if !is_face {
            return None;
        }
        head.size = width / USUAL_WIDTH;
        if let Some(face) = Face::read(&file, binary, &parents, skull, &head) {
            head.measure(&face);
        }
        Some(head)
    }

    /// Finds what the jaw and the lips do to this face.
    fn measure(&mut self, face: &Face<'_>) {
        let size = self.size;
        let (mut rows, mut gaps) = (Vec::new(), Vec::new());
        for jaw in [-4.0, 0.0, 4.0, 8.0, 12.0] {
            for upper in [0.0, 3.0] {
                for lower in [-6.0, 0.0, 6.0] {
                    let moves = Moves {
                        jaw,
                        upper: upper * size,
                        lower: lower * size,
                        ..Moves::default()
                    };
                    let Some(points) = face.posed(&self.bones(&moves)) else {
                        return;
                    };
                    let opening = face.opening(&points, size);
                    if opening > size && opening < 24.0 * size {
                        rows.push(([1.0, jaw, upper * size, lower * size], opening));
                    }
                    if upper == 0.0 && lower == 0.0 {
                        gaps.extend(face.teeth_gap(&points).map(|gap| (jaw, gap)));
                    }
                }
            }
        }
        if let Some(lips) = least_squares(&rows)
            && (0.5..3.0).contains(&(lips[1] / size))
            && (0.2..1.6).contains(&lips[2])
            && (-1.6..-0.4).contains(&lips[3])
        {
            self.lips = lips;
        }
        if let (Some(first), Some(last)) = (gaps.first(), gaps.last()) {
            let slope = (last.1 - first.1) / (last.0 - first.0);
            if (0.5..2.0).contains(&(slope / size)) {
                self.teeth = [first.1 - slope * first.0, slope];
            }
        }
    }

    /// The bones of a mouth.
    pub(crate) fn pose(&self, mouth: Mouth) -> Vec<BonePose> {
        let size = self.size;
        let jaw = ((mouth.teeth * size - self.teeth[0]) / self.teeth[1]).clamp(-10.0, 25.0);
        let opening = mouth.opening * size;
        let upper = (0.3 * mouth.opening.max(0.0) * (1.0 - mouth.tuck) + 2.2 * mouth.tuck) * size;
        let [still, by_jaw, by_upper, by_lower] = self.lips;
        let lower = ((opening - still - by_jaw * jaw - by_upper * upper) / by_lower)
            .clamp(-25.0 * size, 25.0 * size);
        // An open jaw takes the lower lip back; rounded lips stay forward together.
        let ahead = 0.55 * jaw.max(0.0) * (mouth.out / 5.0).clamp(0.0, 1.0) - 2.0 * mouth.tuck;
        let inward = if mouth.wide < 0.0 { INWARD } else { 1.0 };
        self.bones(&Moves {
            jaw,
            upper,
            lower,
            lower_out: ahead * size,
            lips: opening.max(0.0),
            wide: mouth.wide * inward * size,
            out: mouth.out * size,
            tongue: mouth.tongue.map(|own| own * size),
        })
    }

    fn bones(&self, moves: &Moves) -> Vec<BonePose> {
        let half = moves.jaw.to_radians() / 2.0;
        // About the axis from ear to ear, as the face sees it.
        let axis = turned(&self.jaw.to_parent, [-half.sin(), 0.0, 0.0]);
        let turn = [axis[0], axis[1], axis[2], half.cos()];
        let back = matrix([0.0; 3], [half.sin(), 0.0, 0.0, half.cos()], [1.0; 3]);
        let mut all = vec![BonePose {
            bone: Arc::clone(&self.jaw.name),
            place: None,
            turn: Some(multiplied(turn, self.jaw_turn)),
        }];
        let mut push = |bone: &Bone, by: Vector| {
            let by = if bone.is_on_jaw {
                turned(&back, by)
            } else {
                by
            };
            let by = turned(&bone.to_parent, by.map(|own| own / 1000.0));
            all.push(BonePose {
                bone: Arc::clone(&bone.name),
                place: Some(std::array::from_fn(|own| bone.place[own] + by[own])),
                turn: None,
            });
        };
        let (narrow, drop) = ((-moves.wide).max(0.0), -0.18 * moves.lips);
        let forward = -0.7 * moves.out.max(0.0);
        push(&self.upper, [0.0, moves.upper, -moves.out]);
        // The left of the face is at -x: its lips move to the middle, and its corner outward.
        push(
            &self.lower[0],
            [0.45 * narrow, moves.lower, -moves.out - moves.lower_out],
        );
        push(
            &self.lower[1],
            [-0.45 * narrow, moves.lower, -moves.out - moves.lower_out],
        );
        push(&self.corners[0], [-moves.wide, drop, forward]);
        push(&self.corners[1], [moves.wide, drop, forward]);
        if let Some(tongue) = &self.tongue {
            push(tongue, [0.0, moves.tongue[0], -moves.tongue[1]]);
        }
        all
    }
}

/// Where every node is, when some are somewhere else than the file has them. `None` for nodes that are not a tree.
fn places(
    nodes: &[Node],
    parents: &[Option<usize>],
    posed: &BTreeMap<usize, &BonePose>,
) -> Option<Vec<Matrix>> {
    let mut found: Vec<Option<Matrix>> = vec![None; nodes.len()];
    for index in 0..nodes.len() {
        let mut way = Vec::new();
        let mut at = Some(index);
        while let Some(own) = at.filter(|own| found[*own].is_none()) {
            if way.len() > nodes.len() {
                return None;
            }
            way.push(own);
            at = parents[own];
        }
        for own in way.into_iter().rev() {
            let (node, pose) = (&nodes[own], posed.get(&own));
            let place = pose.and_then(|pose| pose.place).unwrap_or(node.translation);
            let turn = pose.and_then(|pose| pose.turn).unwrap_or(node.rotation);
            let local = matrix(place, turn, node.scale);
            found[own] = Some(match parents[own].and_then(|parent| found[parent]) {
                Some(parent) => product(&parent, &local),
                None => local,
            });
        }
    }
    found.into_iter().collect()
}

/// A mesh near the mouth.
struct Part {
    node: usize,
    points: Vec<Vector>,
    /// Of every point: the joints that move it, and how much each does.
    skin: Vec<Vec<(usize, f32)>>,
    /// Of every joint: its node, and the way back from where it was when the skin was made.
    joints: Vec<(usize, Matrix)>,
}

/// What can be seen of a mouth.
struct Face<'a> {
    nodes: &'a [Node],
    parents: &'a [Option<usize>],
    skull: usize,
    skin: Part,
    /// The upper and the lower teeth.
    teeth: Option<[Part; 2]>,
    /// The triangles of the skin around the mouth.
    front: Vec<[usize; 3]>,
    /// The bones of the mouth, by name.
    mouth: BTreeMap<Arc<str>, usize>,
    centre: f32,
}

/// The points of the skin and of the teeth in mm, seen from the front.
struct Posed {
    skin: Vec<Vector>,
    teeth: Option<[Vec<Vector>; 2]>,
}

impl<'a> Face<'a> {
    fn read(
        file: &'a File,
        binary: &[u8],
        parents: &'a [Option<usize>],
        skull: usize,
        head: &Head,
    ) -> Option<Self> {
        let part = |node: usize| -> Option<(Part, Vec<[usize; 3]>)> {
            let own = &file.nodes[node];
            let primitives = &file.meshes.get(own.mesh?)?.primitives;
            let joints = match own.skin {
                None => Vec::new(),
                Some(skin) => {
                    let skin = file.skins.get(skin)?;
                    let inverse = file.rows(binary, skin.inverse_bind_matrices?)?;
                    let joints = skin
                        .joints
                        .iter()
                        .zip(inverse)
                        .filter(|(joint, _)| **joint < file.nodes.len());
                    joints
                        .map(|(joint, own)| {
                            (
                                *joint,
                                std::array::from_fn(|column| {
                                    std::array::from_fn(|row| own[4 * column + row])
                                }),
                            )
                        })
                        .collect()
                }
            };
            let mut part = Part {
                node,
                points: Vec::new(),
                skin: Vec::new(),
                joints,
            };
            let mut triangles = Vec::new();
            for primitive in primitives {
                let first = part.points.len();
                let points = file.rows(binary, *primitive.attributes.get("POSITION")?)?;
                part.points.extend(
                    points
                        .iter()
                        .map(|own| std::array::from_fn(|at| own.get(at).copied().unwrap_or(0.0))),
                );
                if !part.joints.is_empty() {
                    let joints = file.rows(binary, *primitive.attributes.get("JOINTS_0")?)?;
                    let weights = file.rows(binary, *primitive.attributes.get("WEIGHTS_0")?)?;
                    for (joints, weights) in joints.iter().zip(&weights) {
                        let total = weights.iter().sum::<f32>().max(1e-9);
                        let own = joints.iter().zip(weights).filter(|(joint, weight)| {
                            **weight > 0.0 && (**joint as usize) < part.joints.len()
                        });
                        part.skin.push(
                            own.map(|(joint, weight)| (*joint as usize, weight / total))
                                .collect(),
                        );
                    }
                    if part.skin.len() != part.points.len() {
                        return None;
                    }
                }
                let count = part.points.len() - first;
                let indices: Vec<usize> = match primitive.indices {
                    Some(indices) => file
                        .rows(binary, indices)?
                        .iter()
                        .map(|own| own[0] as usize)
                        .collect(),
                    None => (0..count).collect(),
                };
                if indices.iter().any(|own| *own >= count) {
                    return None;
                }
                triangles.extend(
                    indices
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|own| own.map(|at| first + at)),
                );
            }
            Some((part, triangles))
        };
        // The skin is the mesh that the corners of the mouth move the most.
        let corners: Vec<usize> = head.corners.iter().map(|bone| bone.node).collect();
        let pull = |part: &Part| -> f32 {
            part.skin
                .iter()
                .flatten()
                .filter(|(joint, _)| corners.contains(&part.joints[*joint].0))
                .map(|(_, weight)| weight)
                .sum()
        };
        let skinned = (0..file.nodes.len()).filter(|node| file.nodes[*node].skin.is_some());
        let (skin, triangles) = skinned
            .filter_map(part)
            .max_by(|a, b| pull(&a.0).total_cmp(&pull(&b.0)))?;
        if pull(&skin) <= 0.0 {
            return None;
        }
        let teeth = |kinds: [&str; 3]| {
            let is_it = |name: &str| {
                name.strip_prefix("teeth")
                    .is_some_and(|rest| kinds.iter().any(|kind| rest.starts_with(kind)))
            };
            let node = file
                .nodes
                .iter()
                .position(|node| node.mesh.is_some() && is_it(&node.name.to_ascii_lowercase()))?;
            part(node)
                .map(|(part, _)| part)
                .filter(|part| !part.points.is_empty())
        };
        let mouth = [&head.jaw, &head.upper]
            .into_iter()
            .chain(&head.lower)
            .chain(&head.corners)
            .chain(&head.tongue);
        let mut face = Self {
            nodes: &file.nodes,
            parents,
            skull,
            skin,
            teeth: teeth(["u", "\0", "\0"])
                .zip(teeth(["l", "d", "\0"]))
                .map(<[Part; 2]>::from),
            front: Vec::new(),
            mouth: mouth
                .map(|bone| (Arc::clone(&bone.name), bone.node))
                .collect(),
            centre: 0.0,
        };
        let pose = head.bones(&Moves::default());
        let places = face.places(&pose)?;
        face.centre = places[head.upper.node][3][1] * 1000.0;
        let points = face.skin.seen(&places);
        let (size, centre) = (head.size, face.centre);
        let lip = places[head.upper.node][3][2] * 1000.0;
        let near = |own: &[usize; 3]| {
            let own = own.map(|at| points[at]);
            let middle = own.iter().map(|point| point[2]).sum::<f32>() / 3.0;
            own.iter().all(|[x, y, _]| {
                x.abs() < 48.0 * size && *y < centre + 22.0 * size && *y > centre - 55.0 * size
            }) && middle < lip + 45.0 * size
        };
        face.front = triangles.into_iter().filter(near).collect();
        (!face.front.is_empty()).then_some(face)
    }

    /// Where the nodes are, seen from the skull.
    fn places(&self, pose: &[BonePose]) -> Option<Vec<Matrix>> {
        let posed = pose
            .iter()
            .filter_map(|own| Some((*self.mouth.get(&own.bone)?, own)))
            .collect();
        let places = places(self.nodes, self.parents, &posed)?;
        let back = inverse(&places[self.skull])?;
        Some(places.iter().map(|own| product(&back, own)).collect())
    }

    fn posed(&self, pose: &[BonePose]) -> Option<Posed> {
        let places = self.places(pose)?;
        let teeth = self
            .teeth
            .as_ref()
            .map(|teeth| [teeth[0].seen(&places), teeth[1].seen(&places)]);
        Some(Posed {
            skin: self.skin.seen(&places),
            teeth,
        })
    }

    fn teeth_gap(&self, points: &Posed) -> Option<f32> {
        let [upper, lower] = points.teeth.as_ref()?;
        let low = upper
            .iter()
            .map(|point| point[1])
            .fold(f32::INFINITY, f32::min);
        let high = lower
            .iter()
            .map(|point| point[1])
            .fold(f32::NEG_INFINITY, f32::max);
        Some(low - high)
    }

    /// How far the lips are apart: where the first skin seen from the front lies as far back as the teeth.
    fn opening(&self, points: &Posed, size: f32) -> f32 {
        const STEP: f32 = 0.25;
        let count = 180;
        let height = |row: usize| self.centre + (7.0 - row as f32 * STEP) * size;
        let mut columns = [const { Vec::new() }; 3];
        for (column, x) in columns
            .iter_mut()
            .zip([-2.0 * size, 0.3 * size, 2.0 * size])
        {
            *column = vec![f32::INFINITY; count];
            for [a, b, c] in self.front.iter().map(|own| own.map(|at| points.skin[at])) {
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                if a[0].min(b[0]).min(c[0]) > x || a[0].max(b[0]).max(c[0]) < x || area.abs() < 1e-6
                {
                    continue;
                }
                for (row, depth) in column.iter_mut().enumerate() {
                    let y = height(row);
                    let u = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / area;
                    let v = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / area;
                    if u >= -1e-6 && v >= -1e-6 && u + v <= 1.0 + 1e-6 {
                        *depth = depth.min(a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]));
                    }
                }
            }
        }
        let depth: Vec<f32> = (0..count)
            .map(|row| {
                let mut own = [columns[0][row], columns[1][row], columns[2][row]];
                own.sort_by(f32::total_cmp);
                own[1]
            })
            .collect();
        let front = depth.iter().copied().fold(f32::INFINITY, f32::min);
        let teeth = points.teeth.as_ref().map(|teeth| {
            teeth.each_ref().map(|own| {
                own.iter()
                    .map(|point| point[2])
                    .fold(f32::INFINITY, f32::min)
            })
        });
        let middle = self.teeth_middle(points);
        let mut best = 0;
        let mut run = 0;
        for (row, own) in depth.iter().enumerate() {
            let limit = match (teeth, middle) {
                (Some([upper, lower]), Some(middle)) => {
                    (if height(row) > middle { upper } else { lower }) - 1.2 * size
                }
                _ => front + BEHIND * size,
            };
            run = if *own > limit { run + 1 } else { 0 };
            best = best.max(run);
        }
        best as f32 * STEP * size
    }

    fn teeth_middle(&self, points: &Posed) -> Option<f32> {
        let [_, lower] = points.teeth.as_ref()?;
        let high = lower
            .iter()
            .map(|point| point[1])
            .fold(f32::NEG_INFINITY, f32::max);
        Some(high + self.teeth_gap(points)? / 2.0)
    }
}

/// Without teeth to compare with, what lies this far behind the lips is the inside of the mouth, in mm.
const BEHIND: f32 = 9.0;

impl Part {
    /// The points in mm.
    fn seen(&self, places: &[Matrix]) -> Vec<Vector> {
        if self.joints.is_empty() {
            return self
                .points
                .iter()
                .map(|point| moved(&places[self.node], *point).map(|own| own * 1000.0))
                .collect();
        }
        let moves: Vec<Matrix> = self
            .joints
            .iter()
            .map(|(joint, back)| product(&places[*joint], back))
            .collect();
        let blend = |(point, skin): (&Vector, &Vec<(usize, f32)>)| {
            let mut sum = [0.0; 3];
            for (joint, weight) in skin {
                let own = moved(&moves[*joint], *point);
                for at in 0..3 {
                    sum[at] += 1000.0 * weight * own[at];
                }
            }
            sum
        };
        self.points.iter().zip(&self.skin).map(blend).collect()
    }
}

/// The four numbers that fit the rows best.
fn least_squares(rows: &[([f32; 4], f32)]) -> Option<[f32; 4]> {
    if rows.len() < 8 {
        return None;
    }
    let mut own = [[0.0_f64; 5]; 4];
    for (row, wanted) in rows {
        for (at, line) in own.iter_mut().enumerate() {
            for (column, cell) in line.iter_mut().enumerate() {
                *cell +=
                    f64::from(row[at]) * f64::from(if column < 4 { row[column] } else { *wanted });
            }
        }
    }
    for at in 0..4 {
        let pivot = (at..4).max_by(|a, b| own[*a][at].abs().total_cmp(&own[*b][at].abs()))?;
        own.swap(at, pivot);
        if own[at][at].abs() < 1e-6 {
            return None;
        }
        let line = own[at];
        for (other, row) in own.iter_mut().enumerate() {
            if other != at {
                let share = row[at] / line[at];
                row.iter_mut()
                    .zip(line)
                    .for_each(|(cell, own)| *cell -= share * own);
            }
        }
    }
    Some(std::array::from_fn(|at| (own[at][4] / own[at][at]) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A head without a skin: the jaw's hinge, the lips in front of it, and the lower lip on the jaw.
    fn made(names: &[&str], width: f32) -> Vec<u8> {
        let at = |x: f32, y: f32, z: f32| serde_json::json!([x / 1000.0, y / 1000.0, z / 1000.0]);
        let place = |name: &str| match name {
            JAW => at(0.0, 28.0, -8.0),
            UPPER => at(0.0, 5.0, -88.0),
            "f_llm_g" => at(-0.24 * width, -42.0, -85.0),
            "f_rlm_g" => at(0.24 * width, -42.0, -85.0),
            "f_lmc_g" => at(-width / 2.0, -6.0, -76.0),
            "f_rmc_g" => at(width / 2.0, -6.0, -76.0),
            _ => at(0.0, -32.0, -42.0),
        };
        let on_jaw = |name: &str| matches!(name, "f_llm_g" | "f_rlm_g" | TONGUE);
        let children = |jaw: bool| {
            names
                .iter()
                .enumerate()
                .filter(|(_, name)| on_jaw(name) == jaw)
                .map(|(index, _)| index + 1)
                .collect::<Vec<_>>()
        };
        let mut nodes =
            vec![serde_json::json!({ "name": "talkdummy", "children": children(false) })];
        nodes.extend(names.iter().map(|name| {
            let children = if *name == JAW {
                children(true)
            } else {
                Vec::new()
            };
            serde_json::json!({ "name": name, "translation": place(name), "children": children })
        }));
        let text = serde_json::json!({ "nodes": nodes })
            .to_string()
            .into_bytes();
        let mut glb = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        glb.extend((text.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(text);
        glb.extend([0; 8]);
        glb
    }

    const ALL: [&str; 7] = [
        JAW, UPPER, "f_llm_g", "f_rlm_g", "f_lmc_g", "f_rmc_g", TONGUE,
    ];

    fn open(teeth: f32, opening: f32) -> Mouth {
        Mouth {
            teeth,
            opening,
            ..Mouth::default()
        }
    }

    #[test]
    fn a_head_moves_its_seven_bones_and_does_without_a_tongue() {
        let head = Head::read(&made(&ALL, 54.0)).expect("a head");
        assert_eq!(head.pose(open(9.0, 12.0)).len(), 7);
        let head = Head::read(&made(&ALL[..6], 54.0)).expect("a head without a tongue");
        assert_eq!(head.pose(open(9.0, 12.0)).len(), 6);
    }

    #[test]
    fn a_model_without_lips_or_a_face_that_does_not_look_ahead_is_no_head() {
        assert!(Head::read(&made(&[JAW, "f_lmc_g", "f_rmc_g"], 54.0)).is_none());
        assert!(Head::read(&made(&ALL, 0.0)).is_none());
        for broken in [&b""[..], b"glTF", &[0; 40], &made(&ALL, 54.0)[..60]] {
            assert!(Head::read(broken).is_none());
        }
    }

    #[test]
    fn the_jaw_opens_and_the_lower_lip_makes_up_for_it_when_the_lips_are_shut() {
        let head = Head::read(&made(&ALL, 54.0)).expect("a head");
        let jaw = |mouth| head.pose(mouth)[0].turn.expect("a turn")[0];
        assert!(jaw(open(9.0, 12.0)) < jaw(open(1.5, -1.0)) - 0.05);
        let lift = |mouth| head.pose(mouth)[2].place.expect("a place")[1];
        assert!(lift(open(9.0, -1.0)) > lift(open(9.0, 12.0)) + 0.01);
    }

    #[test]
    fn a_small_face_moves_less() {
        let lift = |width| {
            let head = Head::read(&made(&ALL, width)).expect("a head");
            head.pose(open(9.0, 12.0))[1].place.expect("a place")[1] - 0.005
        };
        assert!((lift(27.0) / lift(54.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn rounded_lips_narrow_the_mouth_by_a_fifth_and_a_smile_widens_it_in_full() {
        let head = Head::read(&made(&ALL, 54.0)).expect("a head");
        let width = |wide| {
            let mouth = Mouth {
                wide,
                ..open(3.0, 1.0)
            };
            let corner = |name| {
                let pose = head.pose(mouth);
                let own = pose.iter().find(|own| &*own.bone == name);
                own.and_then(|own| own.place).expect("a place")[0] * 1000.0
            };
            corner(CORNERS[1]) - corner(CORNERS[0])
        };
        assert!((0.78..0.84).contains(&(width(-12.0) / 54.0)));
        assert!((width(3.0) - 60.0).abs() < 0.01);
    }

    #[test]
    fn four_numbers_are_found_again() {
        let wanted = [2.0, 1.5, 0.8, -0.9];
        let rows: Vec<_> = (0..12)
            .map(|at| {
                let row = [1.0, (at % 5) as f32, (at % 3) as f32, (at % 4) as f32];
                (row, row.iter().zip(wanted).map(|(a, b)| a * b).sum())
            })
            .collect();
        let found = least_squares(&rows).expect("a fit");
        assert!(found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-3));
        assert!(least_squares(&rows[..3]).is_none());
    }
}
