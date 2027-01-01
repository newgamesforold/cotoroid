// SPDX-License-Identifier: GPL-3.0-or-later
//! A race and a turret game, made here: straight tracks, and models of boxes in plain colours.

use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_formats::gff::{Field, ResRef, Struct, Value};
use cotoroid_formats::lyt::{LineEnding, Lyt, LytRoom};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SynController, SynNode, SyntheticModel};
use siloxide::prelude::*;

use crate::common::Content;
use crate::common::hall::{cuboid, mesh, part};
use crate::scripts_common::{E, St, TestModule, are_file, call, d, s};

/// How fast the sound is, in samples a second.
const RATE: u32 = 48_000;
const POSITION: u32 = 8;
const ORIENTATION: u32 = 20;
/// Where the tracks are, beside the rooms of the module.
const START: [f32; 3] = [100.0, 0.0, 0.0];
/// A quarter about +X, (w, x, y, z): with it a camera looks ahead along +Y.
const AHEAD: [f32; 4] = [
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
    0.0,
    0.0,
];
/// Turned to where the player looks, and against it.
const AWAY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const BACK: [f32; 4] = [0.0, 0.0, 1.0, 0.0];
/// Where the camera is in the instruments of the racer.
const EYE: [f32; 3] = [0.0, -7.0, 2.6];

fn fields(all: Vec<(&str, Value)>) -> Struct {
    let mut of = Struct::new(0);
    of.fields = all
        .into_iter()
        .map(|(label, value)| Field {
            label: label.to_owned(),
            value,
        })
        .collect();
    of
}

fn resref(name: &str) -> Value {
    Value::ResRef(ResRef::new(name))
}

fn inner(of: Struct) -> Value {
    Value::Struct(Box::new(of))
}

/// Someone on a track, who shows these models and has these scripts.
fn follower(
    track: &str,
    models: &[&str],
    scripts: &[(&str, &str)],
    more: Vec<(&str, Value)>,
) -> Struct {
    let models = models
        .iter()
        .map(|name| fields(vec![("Model", resref(name))]))
        .collect();
    let scripts = scripts
        .iter()
        .map(|(slot, name)| (*slot, resref(name)))
        .collect();
    let mut all = vec![
        ("Track", resref(track)),
        ("Models", Value::List(models)),
        ("Scripts", inner(fields(scripts))),
    ];
    all.extend(more);
    fields(all)
}

fn hull(points: i32, radius: f32) -> Vec<(&'static str, Value)> {
    vec![
        ("Hit_Points", Value::Int(points)),
        ("Max_HPs", Value::Int(points)),
        ("Sphere_Radius", Value::Float(radius)),
        ("Num_Loops", Value::Int(1)),
    ]
}

fn clip(name: &str, length: f32, model: &str, nodes: Vec<(&str, u32, Vec<f32>)>) -> SynAnimation {
    let mut all = vec![(model.to_owned(), None, Vec::new())];
    for (node, type_id, values) in nodes {
        let column_count = if type_id == POSITION { 3 } else { 4 };
        let steps = values.len() / usize::from(column_count);
        let times = (0..steps)
            .map(|step| step as f32 * length / (steps - 1).max(1) as f32)
            .collect();
        let controller = SynController {
            type_id,
            column_count,
            times,
            values,
        };
        all.push((node.to_owned(), Some(0), vec![controller]));
    }
    SynAnimation {
        name: name.to_owned(),
        length,
        transition: 0.0,
        root: model.to_owned(),
        events: Vec::new(),
        nodes: all,
    }
}

/// A track straight ahead, of a length and with a time to run it. Whoever is on it is turned about +Z, as (x, y, z, w).
fn track(name: &str, length: f32, seconds: f32, turn: [f32; 4]) -> SyntheticModel {
    let mut model = SyntheticModel::new(name);
    model.add(SynNode::dummy("modelhook", Some(0)));
    let way = vec![0.0, 0.0, 0.0, 0.0, length, 0.0];
    let turn = [turn, turn].concat();
    model.animations = vec![SynAnimation {
        nodes: vec![
            (name.to_owned(), None, Vec::new()),
            (
                "modelhook".to_owned(),
                Some(0),
                vec![
                    SynController {
                        type_id: POSITION,
                        column_count: 3,
                        times: vec![0.0, seconds],
                        values: way,
                    },
                    SynController {
                        type_id: ORIENTATION,
                        column_count: 4,
                        times: vec![0.0, seconds],
                        values: turn,
                    },
                ],
            ),
        ],
        ..clip("track", seconds, name, Vec::new())
    }];
    model
}

/// The instruments of a racer: a dial at the upper left, a digit that a clip brings into the picture, and a spare part that waits
/// just beside the picture of a narrow screen.
fn instruments() -> SyntheticModel {
    let mut model = SyntheticModel::new("mg_hud");
    let at = |x: f32, z: f32| [EYE[0] + x, EYE[1] + 3.0, EYE[2] + z];
    model.add(SynNode {
        position: EYE,
        orientation: AHEAD,
        ..SynNode::dummy("camera", Some(0))
    });
    let cube = |color: &str| cuboid([0.0; 3], [0.4, 0.05, 0.4], color);
    // This one goes with the camera, whose own axes are to the right, up and back.
    model.add(mesh(
        "dial",
        1,
        [-1.5, 1.2, -3.0],
        cuboid([0.0; 3], [0.4, 0.4, 0.05], "red"),
    ));
    model.add(mesh("digit", 0, at(0.0, 9.0), cube("blue")));
    model.add(mesh("spare", 0, at(3.0, 1.2), cube("green")));
    // Clips say how far things are from where they rest.
    let down = vec![1.5, 0.0, -7.8];
    let up_and_back = vec![0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0];
    model.animations = vec![
        clip("one", 0.0, "mg_hud", vec![("digit", POSITION, down)]),
        clip(
            "shake",
            1.0,
            "mg_hud",
            vec![("camera", POSITION, up_and_back)],
        ),
    ];
    model
}

/// A craft with a camera in it and a hook for a gun.
fn tower() -> SyntheticModel {
    let mut model = part("mg_tower", [0.0, 0.0, -1.0], [2.0, 2.0, 0.2], "metal");
    model.add(SynNode {
        position: [0.0, 1.2, -0.4],
        ..SynNode::dummy("gunbank0", Some(0))
    });
    model
}

/// Where one looks out of the tower.
fn seat() -> SyntheticModel {
    let mut model = SyntheticModel::new("mg_seat");
    model.add(SynNode {
        position: [0.0, -1.0, 0.3],
        orientation: AHEAD,
        ..SynNode::dummy("camera01", Some(0))
    });
    model
}

fn gun() -> SyntheticModel {
    let mut model = SyntheticModel::new("mg_gun");
    let barrel = cuboid([0.0; 3], [0.2, 1.6, 0.2], "blue");
    model.add(mesh("barrel", 0, [0.0; 3], barrel));
    let back = vec![0.0, 0.0, 0.0, 0.0, -0.5, 0.0, 0.0, 0.0, 0.0];
    model.animations = vec![clip(
        "fire",
        0.2,
        "mg_gun",
        vec![("barrel", POSITION, back)],
    )];
    model
}

fn pictures() -> Vec<(&'static str, Vec<u8>)> {
    let plain = |color: [u8; 4]| color.repeat(32 * 32);
    vec![
        ("red", plain([230, 20, 20, 255])),
        ("green", plain([20, 230, 20, 255])),
        ("blue", plain([30, 30, 240, 255])),
        ("metal", plain([140, 140, 150, 255])),
        ("sand", plain([190, 150, 90, 255])),
    ]
}

/// Put a game into the module of the core's tests, with its tracks and obstacles at their places.
fn content(
    kind: u32,
    player: Struct,
    enemies: Vec<Struct>,
    obstacles: &[(&str, [f32; 3])],
    tracks: &[(&str, [f32; 3])],
    (scripts, models): (Vec<(&str, Vec<St>)>, Vec<SyntheticModel>),
) -> Result<Content, BoxError> {
    let mut module = TestModule::new();
    let rocks = obstacles
        .iter()
        .map(|(name, _)| fields(vec![("Name", resref(name))]))
        .collect();
    let game = fields(vec![
        ("Type", Value::Dword(kind)),
        ("MovementPerSec", Value::Float(40.0)),
        ("LateralAccel", Value::Float(60.0)),
        ("UseInertia", Value::Byte(1)),
        ("CameraViewAngle", Value::Float(65.0)),
        ("Near_Clip", Value::Float(0.1)),
        ("Far_Clip", Value::Float(500.0)),
        ("Player", inner(player)),
        ("Enemies", Value::List(enemies)),
        ("Obstacles", Value::List(rocks)),
    ]);
    module.set(&are_file(), "MiniGame", inner(game));
    module.set(&are_file(), "SunFogOn", Value::Byte(0));
    module.set(&are_file(), "DynAmbientColor", Value::Dword(0x00B0_B0B0));
    for (name, body) in scripts {
        module.script(name, body);
    }
    for model in models {
        let (mdl, mdx) = model.build();
        module.file(&format!("{}.mdl", model.name), mdl);
        module.file(&format!("{}.mdx", model.name), mdx);
    }
    let shot: Vec<_> = (0..RATE / 10)
        .map(|place| [if place / 50 % 2 == 0 { 0.5 } else { -0.5 }; 2])
        .collect();
    module.file("mg_shot.wav", Sound::to_wav(RATE, &shot));
    let name = format!("{SYNTHETIC_AREA}.lyt");
    let (mut lyt, _) = Lyt::parse(&module.current(&name).ok_or("there is no layout")?)?;
    let at = |(name, place): &(&str, [f32; 3])| LytRoom {
        name: (*name).to_owned(),
        position: std::array::from_fn(|axis| START[axis] + place[axis]),
    };
    lyt.tracks = tracks.iter().map(at).collect();
    lyt.obstacles = obstacles.iter().map(at).collect();
    module.file(&name, lyt.to_bytes(LineEnding::Lf)?);
    Content::seen(module.files(), &pictures())
}

fn play_clip(name: &str, repeats: i32) -> St {
    d(
        "SWMG_PlayAnimation",
        vec![
            call("SWMG_GetPlayer", vec![]),
            s(name),
            E::I(repeats),
            E::I(0),
            E::I(0),
        ],
    )
}

/// A race over plates of sand, with rocks beside the way. Fire is the next gear, and jump shakes the camera.
pub fn race() -> Result<Content, BoxError> {
    race_that(vec![], &[])
}

/// A race whose start has something to read, which is put into these files.
pub fn race_that(more: Vec<St>, files: &[(&str, Vec<u8>)]) -> Result<Content, BoxError> {
    let begin = vec![
        d("SWMG_SetPlayerMaxSpeed", vec![E::F(20.0)]),
        d("SWMG_SetPlayerAccelerationPerSecond", vec![E::F(20.0)]),
        d("SWMG_SetPlayerTunnelPos", vec![E::V(20.0, 0.0, 0.0)]),
        d("SWMG_SetPlayerTunnelNeg", vec![E::V(-20.0, 0.0, 0.0)]),
        play_clip("one", 0),
    ];
    let begin: Vec<St> = begin.into_iter().chain(more).collect();
    let scripts = [
        ("OnCreate", "mg_create"),
        ("OnFire", "mg_gear"),
        ("OnBrake", "mg_jump"),
    ];
    let player = follower("trk_p", &["mg_bike", "mg_hud"], &scripts, hull(100, 1.0));
    let mut layout = vec![];
    for step in 0..12 {
        let ahead = step as f32 * 12.0;
        layout.push(("mg_plate", [0.0, ahead, 0.0]));
        layout.push((
            "mg_rock",
            [if step % 2 == 0 { -5.0 } else { 5.0 }, ahead, 0.0],
        ));
    }
    content(
        1,
        player,
        vec![],
        &layout,
        &[("trk_p", [0.0; 3])],
        (
            vec![
                ("mg_create", begin),
                (
                    "mg_gear",
                    vec![d("SWMG_SetPlayerMaxSpeed", vec![E::F(40.0)])],
                ),
                ("mg_jump", vec![play_clip("shake", 0)]),
            ],
            vec![
                track("trk_p", 4000.0, 100.0, AWAY),
                instruments(),
                part("mg_bike", [0.0, 0.0, 0.0], [1.0, 2.4, 0.5], "blue"),
                part("mg_plate", [0.0, 0.0, -1.1], [14.0, 11.0, 0.2], "sand"),
                part("mg_rock", [0.0, 0.0, 0.0], [1.5, 1.5, 2.0], "metal"),
            ],
        ),
    )
    .and_then(|content| {
        for (name, bytes) in files {
            content.add(name, bytes)?;
        }
        Ok(content)
    })
}

/// A tower with a gun, and an enemy straight ahead who shoots back.
pub fn turret() -> Result<Content, BoxError> {
    let bank = |damage: i32, rate: f32, target: i32, more: Vec<(&str, Value)>| {
        let bullet = fields(vec![
            ("Damage", Value::Int(damage)),
            ("Rate_Of_Fire", Value::Float(rate)),
            ("Speed", Value::Float(60.0)),
            ("Lifespan", Value::Float(3.0)),
            ("Target_Type", Value::Int(target)),
        ]);
        let mut all = vec![("Bullet", inner(bullet)), ("Gun_Model", resref("mg_gun"))];
        all.extend(more);
        ("Gun_Banks", Value::List(vec![fields(all)]))
    };
    let mut own = hull(100, 1.0);
    own.extend([
        bank(30, 0.3, 2, vec![("Fire_Sound", resref("mg_shot"))]),
        ("Camera", resref("mg_seat")),
        ("TunnelXPos", Value::Float(45.0)),
        ("TunnelXNeg", Value::Float(20.0)),
        ("TunnelZPos", Value::Float(9999.0)),
        ("TunnelZNeg", Value::Float(9999.0)),
        ("TunnelInfinite", Value::Vector([0.0, 0.0, 1.0])),
    ]);
    let player = follower(
        "trk_p",
        &["mg_tower"],
        &[("OnCreate", "mg_create"), ("OnDamage", "mg_hurt")],
        own,
    );
    let mut foe = hull(60, 12.0);
    foe.push(bank(
        10,
        2.5,
        1,
        vec![
            ("Sensing_Radius", Value::Float(100.0)),
            ("Horiz_Spread", Value::Float(20.0)),
            ("Vert_Spread", Value::Float(20.0)),
        ],
    ));
    let foe = follower("trk_e", &["mg_foe"], &[("OnDamage", "mg_hurt")], foe);
    let still = vec![
        d("SWMG_SetPlayerMaxSpeed", vec![E::F(0.0)]),
        d("SWMG_SetPlayerAccelerationPerSecond", vec![E::F(0.0)]),
    ];
    content(
        2,
        player,
        vec![foe],
        &[],
        &[("trk_p", [0.0; 3]), ("trk_e", [0.0, 40.0, 0.0])],
        (
            vec![
                ("mg_create", still),
                ("mg_hurt", vec![d("SWMG_OnDamage", vec![])]),
            ],
            vec![
                track("trk_p", 0.0, 60.0, AWAY),
                track("trk_e", 0.0, 60.0, BACK),
                tower(),
                seat(),
                gun(),
                part("mg_foe", [0.0; 3], [5.0, 2.0, 3.0], "red"),
            ],
        ),
    )
}
