// SPDX-License-Identifier: GPL-3.0-or-later
//! Models to look at, made here: a hall with light maps and a lamp, and people of boxes who can walk.

use std::f32::consts::TAU;

use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
};

/// The type numbers of controllers in model files.
const POSITION: u32 = 8;
const ORIENTATION: u32 = 20;
const COLOR: u32 = 76;
const RADIUS: u32 = 88;
const MULTIPLIER: u32 = 140;
const BIRTH_RATE: u32 = 88;
const GLOW: u32 = 100;
const LIFE: u32 = 120;
const SIZES: [u32; 3] = [144, 232, 148];
const COLORS: [u32; 3] = [392, 284, 380];

pub const BODY: &str = "syn_body";
pub const HEAD: &str = "syn_head";
pub const BLADE: &str = "syn_blade";
/// The emitter in the scene behind the menu.
pub const SMOKE: &str = "fx_puffysand01";

/// Every model with its name.
pub fn models() -> Vec<SyntheticModel> {
    vec![
        // The layout puts each model 4 m after the last one, and the ground is from 0 to 6, 10 and 12 m.
        room("syn_r0", [0.0, 6.0], [0.0, 0.0]),
        room("syn_r1", [2.0, 6.0], [0.0, 1.0]),
        room("syn_r2", [2.0, 4.0], [1.0, 1.0]),
        body(BODY, "cloth"),
        body("syn_mc", "metal"),
        title_scene(),
        part(HEAD, [0.0, 0.0, 0.12], [0.2, 0.22, 0.26], "skin"),
        part(BLADE, [0.0, 0.0, 0.45], [0.04, 0.04, 0.9], "metal"),
        part("syn_md", [0.0, 0.0, 1.2], [0.2, 1.6, 2.4], "metal"),
        part("syn_mp", [0.0, 0.0, 0.35], [0.7, 0.5, 0.7], "cloth"),
    ]
}

/// Every picture with its name: 32 pixels in a row, and as many rows.
pub fn pictures() -> Vec<(&'static str, Vec<u8>)> {
    let picture = |color: &dyn Fn(u32, u32) -> [u8; 3]| {
        let pixels = (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
        pixels
            .flat_map(|(x, y)| {
                let [r, g, b] = color(x, y);
                [r, g, b, 255]
            })
            .collect::<Vec<u8>>()
    };
    let tiles = |x: u32, y: u32| {
        if (x / 16 + y / 16).is_multiple_of(2) {
            [150, 145, 135]
        } else {
            [110, 105, 100]
        }
    };
    let light = |x: u32, y: u32| {
        let away = (x as f32 - 12.0).hypot(y as f32 - 16.0) / 20.0;
        let bright = (1.0 - away).clamp(0.12, 1.0);
        [
            (bright * 255.0) as u8,
            (bright * 225.0) as u8,
            (bright * 180.0) as u8,
        ]
    };
    let striped = |x: u32, _: u32| {
        if x.is_multiple_of(8) {
            [90, 95, 105]
        } else {
            [150, 155, 165]
        }
    };
    vec![
        ("tiles", picture(&tiles)),
        ("light", picture(&light)),
        (
            "cloth",
            picture(&|_, y| if y < 6 { [70, 40, 30] } else { [140, 85, 50] }),
        ),
        (
            "armor",
            picture(&|x, _| if x < 16 { [40, 60, 150] } else { [60, 90, 190] }),
        ),
        ("metal", picture(&striped)),
        ("fx_smoke", picture(&|_, _| [255; 3])),
        // Some lamps ask for it. It is too dark to be seen.
        ("flare01", picture(&|_, _| [0; 3])),
        ("skin", picture(&|_, _| [205, 160, 130])),
        // Of a lightsaber: white in the middle and blue at both sides.
        (
            "blade",
            picture(&|x, _| match x.abs_diff(16) {
                0..4 => [255, 255, 255],
                4..13 => [30, 70, 255],
                _ => [0, 0, 0],
            }),
        ),
    ]
}

fn key(type_id: u32, columns: u8, times: &[f32], values: &[f32]) -> SynController {
    SynController {
        type_id,
        column_count: columns,
        times: times.to_vec(),
        values: values.to_vec(),
    }
}

/// A box of a size around a middle.
pub fn cuboid(middle: [f32; 3], size: [f32; 3], bitmap: &str) -> SynMesh {
    let mut mesh = SynMesh {
        bitmap: bitmap.to_owned(),
        render: true,
        ..SynMesh::default()
    };
    let (mut normals, mut uv) = (Vec::new(), Vec::new());
    for axis in 0..3 {
        let (across, along) = ((axis + 1) % 3, (axis + 2) % 3);
        for side in [-0.5, 0.5] {
            let first = mesh.positions.len() as u16;
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                let mut corner = [0.0; 3];
                corner[axis] = side;
                corner[across] = u - 0.5;
                corner[along] = v - 0.5;
                mesh.positions
                    .push(std::array::from_fn(|i| middle[i] + corner[i] * size[i]));
                let mut normal = [0.0; 3];
                normal[axis] = side * 2.0;
                normals.push(normal);
                uv.push([u, v]);
            }
            let order = if side > 0.0 {
                [0, 1, 2, 0, 2, 3]
            } else {
                [0, 2, 1, 0, 3, 2]
            };
            mesh.faces.extend(
                [
                    [order[0], order[1], order[2]],
                    [order[3], order[4], order[5]],
                ]
                .map(|face| face.map(|i| first + i)),
            );
        }
    }
    (mesh.normals, mesh.uv1) = (Some(normals), Some(uv));
    mesh
}

pub fn mesh(name: &str, parent: usize, position: [f32; 3], mesh: SynMesh) -> SynNode {
    SynNode {
        position,
        kind: SynKind::TriMesh(mesh),
        ..SynNode::dummy(name, Some(parent))
    }
}

pub fn part(name: &str, middle: [f32; 3], size: [f32; 3], bitmap: &str) -> SyntheticModel {
    let mut model = SyntheticModel::new(name);
    model.add(mesh("shape", 0, [0.0; 3], cuboid(middle, size, bitmap)));
    model
}

/// A floor along X with its heights at both ends, walls at its sides, and a lamp. Y is 0 in its middle.
fn room(name: &str, [from, to]: [f32; 2], [low, high]: [f32; 2]) -> SyntheticModel {
    let mut model = SyntheticModel::new(name);
    let (length, width) = (to - from, 4.0);
    let steep = ((high - low) / length).atan();
    let up = [-steep.sin(), 0.0, steep.cos()];
    let mut quad = |name: &str, corners: [[f32; 3]; 4], normal: [f32; 3], tiles: [f32; 2]| {
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        model.add(mesh(
            name,
            0,
            [0.0; 3],
            SynMesh {
                positions: corners.to_vec(),
                normals: Some(vec![normal; 4]),
                uv1: Some(uv.map(|[u, v]| [u * tiles[0], v * tiles[1]]).to_vec()),
                uv2: Some(uv.to_vec()),
                faces: vec![[0, 1, 2], [0, 2, 3]],
                bitmap: "tiles".to_owned(),
                lightmap: "light".to_owned(),
                render: true,
            },
        ));
    };
    let half = width / 2.0;
    quad(
        "floor",
        [
            [from, -half, low],
            [to, -half, high],
            [to, half, high],
            [from, half, low],
        ],
        up,
        [length / 2.0, width / 2.0],
    );
    let top = 3.0;
    quad(
        "far wall",
        [
            [to, half, high],
            [to, half, top],
            [from, half, top],
            [from, half, low],
        ],
        [0.0, -1.0, 0.0],
        [1.5, length / 2.0],
    );
    model.add(SynNode {
        position: [(from + to) / 2.0, 0.0, 2.6],
        kind: SynKind::Light,
        controllers: vec![
            key(COLOR, 3, &[0.0], &[1.0, 0.85, 0.6]),
            key(RADIUS, 1, &[0.0], &[7.0]),
            key(MULTIPLIER, 1, &[0.0], &[1.5]),
        ],
        ..SynNode::dummy("lamp", Some(0))
    });
    model
}

/// Someone of boxes who looks along +Y, with the hooks that heads and weapons hang on.
pub fn body(name: &str, bitmap: &str) -> SyntheticModel {
    let mut model = SyntheticModel::new(name);
    let hips = model.add(SynNode {
        position: [0.0, 0.0, 0.9],
        ..SynNode::dummy("hips", Some(0))
    });
    model.add(mesh(
        "torso",
        hips,
        [0.0; 3],
        cuboid([0.0, 0.0, 0.3], [0.42, 0.24, 0.6], bitmap),
    ));
    let limb = cuboid([0.0, 0.0, -0.42], [0.15, 0.17, 0.84], bitmap);
    let arm = cuboid([0.0, 0.0, -0.3], [0.1, 0.12, 0.6], bitmap);
    model.add(mesh("lleg", hips, [-0.12, 0.0, 0.0], limb.clone()));
    model.add(mesh("rleg", hips, [0.12, 0.0, 0.0], limb));
    let left = model.add(mesh("larm", hips, [-0.28, 0.0, 0.55], arm.clone()));
    let right = model.add(mesh("rarm", hips, [0.28, 0.0, 0.55], arm));
    model.add(SynNode {
        position: [0.0, 0.0, 0.62],
        ..SynNode::dummy("headhook", Some(hips))
    });
    model.add(SynNode {
        position: [0.0, 0.05, 0.8],
        ..SynNode::dummy("camerahook", Some(hips))
    });
    for (hook, arm) in [("lhand", left), ("rhand", right)] {
        model.add(SynNode {
            position: [0.0, 0.08, -0.6],
            ..SynNode::dummy(hook, Some(arm))
        });
    }
    model.animations = vec![
        swing("pause1", 2.0, 0.04, name),
        swing("walk", 1.0, 0.5, name),
        swing("run", 0.7, 0.9, name),
        swing("tlknorm", 1.5, 0.2, name),
    ];
    model
}

/// What is behind the menu: someone who waves, left of where the camera is meant to look, with smoke at their feet and a sign
/// that glows above them.
fn title_scene() -> SyntheticModel {
    let name = "mainmenu";
    let mut model = SyntheticModel::new(name);
    model.add(SynNode {
        position: [0.0, 0.0, 1.5],
        ..SynNode::dummy("camerahook", Some(0))
    });
    let torso = cuboid([0.0, 0.0, 0.0], [0.8, 0.4, 1.4], "cloth");
    let torso = model.add(mesh("torso", 0, [-0.9, 7.0, 1.4], torso));
    let arm = cuboid([0.0, 0.0, -0.5], [0.2, 0.2, 1.0], "metal");
    for (arm_name, side) in [("larm", -0.6), ("rarm", 0.6), ("lleg", -0.2), ("rleg", 0.2)] {
        let down = if arm_name.ends_with("leg") { -0.7 } else { 0.5 };
        model.add(mesh(arm_name, torso, [side, 0.0, down], arm.clone()));
    }
    let sign = cuboid([0.0; 3], [0.3, 0.1, 0.3], "skin");
    model.add(SynNode {
        controllers: vec![key(GLOW, 3, &[0.0], &[1.0; 3])],
        ..mesh("sign", 0, [-0.9, 7.0, 2.4], sign)
    });
    let mut smoke = vec![
        key(BIRTH_RATE, 1, &[0.0], &[10.0]),
        key(LIFE, 1, &[0.0], &[2.0]),
    ];
    smoke.extend(SIZES.map(|size| key(size, 1, &[0.0], &[0.3])));
    smoke.extend(COLORS.map(|color| key(color, 3, &[0.0], &[0.1; 3])));
    model.add(SynNode {
        position: [-0.9, 6.0, 0.6],
        kind: SynKind::Emitter,
        controllers: smoke,
        ..SynNode::dummy(SMOKE, Some(0))
    });
    model.animations = vec![swing("default", 2.0, 0.8, name)];
    model
}

/// The emitters of the synthetic models throw pieces of a model. Have them throw pictures, as smoke does.
pub fn without_pieces(mdl: &mut [u8]) {
    const PIECES: &[u8] = b"chunk\0";
    for start in 0..mdl.len().saturating_sub(PIECES.len()) {
        if mdl[start..].starts_with(PIECES) {
            mdl[start..start + PIECES.len()].fill(0);
        }
    }
}

/// Arms and legs swing by an angle, once in `length` seconds.
fn swing(clip: &str, length: f32, angle: f32, model: &str) -> SynAnimation {
    let times: Vec<f32> = (0..=8).map(|step| step as f32 / 8.0 * length).collect();
    let limb = |name: &str, sign: f32| {
        let values = times.iter().flat_map(|time| {
            let half = (time / length * TAU).sin() * angle * sign / 2.0;
            [half.sin(), 0.0, 0.0, half.cos()]
        });
        let turns = key(ORIENTATION, 4, &times, &values.collect::<Vec<f32>>());
        (name.to_owned(), Some(1), vec![turns])
    };
    let still = key(POSITION, 3, &[0.0], &[0.0; 3]);
    let nodes = vec![
        (model.to_owned(), None, vec![]),
        ("hips".to_owned(), Some(0), vec![still]),
        limb("lleg", 1.0),
        limb("rleg", -1.0),
        limb("larm", -1.0),
        limb("rarm", 1.0),
    ];
    SynAnimation {
        name: clip.to_owned(),
        length,
        transition: 0.25,
        root: model.to_owned(),
        // Each time that a leg is as far ahead as it gets.
        events: [0.25, 0.75]
            .map(|part| (part * length, "snd_footstep".to_owned()))
            .into_iter()
            .filter(|_| clip == "walk" || clip == "run")
            .collect(),
        nodes,
    }
}
