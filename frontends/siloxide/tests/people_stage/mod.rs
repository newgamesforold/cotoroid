// SPDX-License-Identifier: GPL-3.0-or-later
//! What the tests of people share: a module in which they have bodies, faces and a ground that can be heard. The files that
//! include this need not use all of it.
#![allow(dead_code)]

use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
};
use cotoroid_formats::twoda::TwoDa;
use siloxide::prelude::*;

use crate::common::{Content, hall};
use crate::scripts_common::TestModule;

pub const RATE: u32 = 48_000;
/// How far the jaw goes down for each shape of the mouth, in metres. Shape 15 is the widest.
pub const OPENS: f32 = 0.005;

/// A table as the games have them.
pub fn table(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut table = TwoDa::new(columns.iter().map(|column| (*column).to_owned()).collect());
    for row in rows {
        let cells = row.iter();
        table.push_row(
            cells
                .map(|cell| (*cell != "****").then(|| (*cell).to_owned()))
                .collect(),
        );
    }
    table.to_binary().expect("a table can be written")
}

/// A tone of some milliseconds.
pub fn beep(milliseconds: u32) -> Vec<u8> {
    let frames: Vec<_> = (0..RATE / 1000 * milliseconds)
        .map(|place| [if place / 40 % 2 == 0 { 0.5 } else { -0.5 }; 2])
        .collect();
    Sound::to_wav(RATE, &frames)
}

/// Nobody looks at these pictures, so they are small and soon drawn.
pub fn unseen(mut content: Content) -> Content {
    content.size = Vec2::new(64.0, 36.0);
    content
}

/// A head whose neck does not lie as the world does, as in the games, with a nose to see where it looks and a jaw to talk with.
fn head() -> SyntheticModel {
    let mut model = SyntheticModel::new(hall::HEAD);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let neck = model.add(SynNode {
        orientation: [half, 0.0, half, 0.0],
        ..SynNode::dummy("hturn_g", Some(0))
    });
    let head = model.add(SynNode {
        orientation: [half, 0.0, -half, 0.0],
        ..SynNode::dummy("head_g", Some(neck))
    });
    let part = |name: &str, position: [f32; 3], size: [f32; 3], bitmap: &str| SynNode {
        position,
        kind: SynKind::TriMesh(SynMesh {
            bitmap: bitmap.to_owned(),
            ..hall::cuboid([0.0; 3], size, bitmap)
        }),
        ..SynNode::dummy(name, Some(head))
    };
    model.add(part("skull", [0.0, 0.0, 0.16], [0.2, 0.22, 0.2], "skin"));
    model.add(part("nose", [0.0, 0.14, 0.14], [0.04, 0.08, 0.05], "skin"));
    model.add(part("jaw", [0.0, 0.02, 0.04], [0.16, 0.2, 0.05], "cloth"));
    model.animations = vec![SynAnimation {
        name: "talk".to_owned(),
        length: 1.0,
        transition: 0.25,
        root: hall::HEAD.to_owned(),
        events: Vec::new(),
        nodes: vec![
            (hall::HEAD.to_owned(), None, Vec::new()),
            (
                "jaw".to_owned(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 0.0, -OPENS * 16.0],
                }],
            ),
        ],
    }];
    model
}

/// A module in which people have bodies, and a ground that can be heard.
pub fn dress(module: &mut TestModule) {
    let face = hall::models()
        .into_iter()
        .filter(|model| model.name != hall::HEAD);
    for model in face.chain([head()]) {
        let (mdl, mdx) = model.build();
        module.file(&format!("{}.mdl", model.name), mdl);
        module.file(&format!("{}.mdx", model.name), mdx);
    }
    module.file(
        "appearance.2da",
        table(
            &[
                "label",
                "modeltype",
                "race",
                "modela",
                "normalhead",
                "walkdist",
                "rundist",
                "footsteptype",
                "headtrack",
            ],
            &[
                &["syn", "F", "syn_mc", "****", "****", "1.6", "4.0", "0", "1"],
                &[
                    "person",
                    "B",
                    "****",
                    hall::BODY,
                    "0",
                    "1.6",
                    "4.0",
                    "0",
                    "1",
                ],
            ],
        ),
    );
    module.file(
        "heads.2da",
        table(&["label", "head"], &[&["0", hall::HEAD]]),
    );
    let grounds: Vec<Vec<&str>> = (0..31)
        .map(|row| match row {
            1 | 3 => vec!["m", "Stone", "1"],
            _ => vec!["m", "****", "0"],
        })
        .collect();
    let grounds: Vec<&[&str]> = grounds.iter().map(Vec::as_slice).collect();
    module.file(
        "surfacemat.2da",
        table(&["label", "name", "walk"], &grounds),
    );
}

/// How long the upper and the lower arm of the bodies are that a scene is made for, and how far the hand is from the wrist.
pub const ARM: f32 = 0.3;
pub const PALM: f32 = 0.08;
/// How high their hips are.
pub const HIPS: f32 = 0.9;

/// Someone with arms of two bones each, as in the games, of a length.
pub fn actor(name: &str, arm: f32) -> SyntheticModel {
    let mut model = SyntheticModel::new(name);
    let mut add = |name: &str, parent: usize, position: [f32; 3], look: Option<SynMesh>| {
        let node = SynNode::dummy(name, Some(parent));
        let kind = look.map_or(SynKind::Dummy, SynKind::TriMesh);
        model.add(SynNode {
            position,
            kind,
            ..node
        })
    };
    let hips = add("hips", 0, [0.0, 0.0, HIPS], None);
    let torso = hall::cuboid([0.0, 0.0, 0.3], [0.42, 0.24, 0.6], "cloth");
    add("torso", hips, [0.0; 3], Some(torso));
    let legs = hall::cuboid([0.0, 0.0, -0.45], [0.36, 0.17, 0.9], "cloth");
    add("legs", hips, [0.0; 3], Some(legs));
    add("headhook", hips, [0.0, 0.0, 0.62], None);
    add("camerahook", hips, [0.0, 0.05, 0.8], None);
    for (side, x) in [("l", -0.25), ("r", 0.25)] {
        let part = || {
            let middle = [0.0, 0.0, -arm / 2.0];
            Some(hall::cuboid(middle, [0.08, 0.08, arm], "metal"))
        };
        let upper = add(&format!("{side}bicep_g"), hips, [x, 0.0, 0.55], part());
        let lower = add(&format!("{side}forearm_g"), upper, [0.0, 0.0, -arm], part());
        let wrist = add(&format!("{side}hand_g"), lower, [0.0, 0.0, -arm], None);
        add(&format!("{side}hand"), wrist, [0.0, 0.0, -PALM], None);
    }
    model
}

/// A clip in which someone stands at a place of the area, turned around or not, with the right arm straight ahead.
pub fn handshake(clip: &str, model: &str, place: [f32; 3], is_turned: bool) -> SynAnimation {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let turn = if is_turned {
        [0.0, 0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    // Models have places that are counted from where a part is at rest.
    let from_rest = [place[0], place[1], place[2] - HIPS];
    let key = |type_id: u32, values: &[f32]| SynController {
        type_id,
        column_count: values.len() as u8,
        times: vec![0.0],
        values: values.to_vec(),
    };
    SynAnimation {
        name: clip.to_owned(),
        length: 2.0,
        transition: 0.0,
        root: model.to_owned(),
        events: Vec::new(),
        nodes: vec![
            (model.to_owned(), None, Vec::new()),
            (
                "hips".to_owned(),
                Some(0),
                vec![key(8, &from_rest), key(20, &turn)],
            ),
            (
                "rbicep_g".to_owned(),
                Some(1),
                vec![key(20, &[half, 0.0, 0.0, half])],
            ),
        ],
    }
}
