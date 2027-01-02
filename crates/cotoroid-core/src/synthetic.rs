// SPDX-License-Identifier: GPL-3.0-or-later

//! A hand-built synthetic module for tests, the CLI and the Godot headless
//! test. Nothing here comes from game content: every resource is written
//! with the `cotoroid-formats` writers from the numbers below.
//!
//! # Layout (metres, area space)
//!
//! * Room 0 (`syn_r0`): a 6 x 4 grid of 1 m squares at `z = 0`, two faces per
//!   square, with a non-walkable wall in column 3, rows 0 to 2 (so a walk
//!   from the left to the right side must go round it at `y = 3`), plus one
//!   degenerate (collinear) walkable face.
//! * Room 1 (`syn_r1`): a 4 x 4 grid from `x = 6` to `x = 10`, a ramp with
//!   `z = (x - 6) / 4`. Its left border shares exact vertices with room 0
//!   (a cross-room edge); the WOK edge tables carry the transitions.
//! * Room 2 (`syn_r2`): a 2 x 4 grid from `x = 10` to `x = 12` at `z = 1`,
//!   shifted 3 mm in `y`, so it joins room 1 only through the snapping pass.
//! * Room 3: the `****` placeholder.
//! * One object of every GIT kind, a second placeable whose model does not
//!   exist, a sound whose template is missing, and the entry point at
//!   `(0.5, 0.5, 0)` looking along +Y.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_formats::gff::{FileType, Gff, LocString, ResRef as GffResRef, Struct, Value};
use cotoroid_formats::lyt::{LineEnding, Lyt, LytRoom};
use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshEdge, WalkmeshKind};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceError, ResourceKey, ResourceManager, SharedProvider,
};

/// The synthetic module's name.
pub const SYNTHETIC_MODULE: &str = "syn_mod";
/// The synthetic module's area.
pub const SYNTHETIC_AREA: &str = "syn_area";
/// Walkable surface material of the synthetic `surfacemat.2da`.
pub const WALKABLE_MATERIAL: u32 = 1;
/// Non-walkable surface material of the synthetic `surfacemat.2da`.
pub const WALL_MATERIAL: u32 = 7;

/// Room models of the layout, in layout order (without the placeholder).
pub const ROOM_MODELS: [&str; 3] = ["syn_r0", "syn_r1", "syn_r2"];
/// Object models the 2DAs name and that exist.
pub const OBJECT_MODELS: [&str; 3] = ["syn_mc", "syn_md", "syn_mp"];

/// A grid walkmesh of `w` x `h` one-metre squares at `origin`, heights from
/// `z(x)`, squares where `blocked(col, row)` get [`WALL_MATERIAL`].
/// `left` / `right` name the room across the grid's left or right border.
fn grid_wok(
    origin: [f32; 2],
    (w, h): (u32, u32),
    z: &dyn Fn(f32) -> f32,
    blocked: &dyn Fn(u32, u32) -> bool,
    (left, right): (Option<i32>, Option<i32>),
) -> Walkmesh {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for y in 0..=h {
        for x in 0..=w {
            let px = origin[0] + x as f32;
            m.vertices.push([px, origin[1] + y as f32, z(px)]);
        }
    }
    let at = |x: u32, y: u32| y * (w + 1) + x;
    for y in 0..h {
        for x in 0..w {
            let mat = if blocked(x, y) {
                WALL_MATERIAL
            } else {
                WALKABLE_MATERIAL
            };
            m.push_face([at(x, y), at(x + 1, y), at(x + 1, y + 1)], mat);
            m.push_face([at(x, y), at(x + 1, y + 1), at(x, y + 1)], mat);
        }
    }
    let face = |x: u32, y: u32, second: bool| -> i32 {
        i32::try_from(2 * (y * w + x) + u32::from(second)).unwrap_or(0)
    };
    for y in 0..h {
        if let Some(room) = left {
            // Second face of the square, side 2 (c-a), is the left border.
            m.edges.push(WalkmeshEdge {
                index: face(0, y, true) * 3 + 2,
                transition: room,
            });
        }
        if let Some(room) = right {
            // First face of the square, side 1 (b-c), is the right border.
            m.edges.push(WalkmeshEdge {
                index: face(w - 1, y, false) * 3 + 1,
                transition: room,
            });
        }
    }
    m.perimeters.push(u32::try_from(m.edges.len()).unwrap_or(0));
    m
}

/// The three room walkmeshes, in layout order.
#[must_use]
pub fn room_walkmeshes() -> [Walkmesh; 3] {
    let mut r0 = grid_wok(
        [0.0, 0.0],
        (6, 4),
        &|_| 0.0,
        &|x, y| x == 3 && y < 3,
        (None, Some(1)),
    );
    // A degenerate walkable face along y = 0.
    r0.vertices.push([0.25, 0.0, 0.0]);
    r0.vertices.push([0.75, 0.0, 0.0]);
    let n = u32::try_from(r0.vertices.len()).unwrap_or(0);
    r0.push_face([0, n - 2, n - 1], WALKABLE_MATERIAL);
    let r1 = grid_wok(
        [6.0, 0.0],
        (4, 4),
        &|x| (x - 6.0) / 4.0,
        &|_, _| false,
        (Some(0), Some(2)),
    );
    let r2 = grid_wok(
        [10.0, 0.003],
        (2, 4),
        &|_| 1.0,
        &|_, _| false,
        (Some(1), None),
    );
    [r0, r1, r2]
}

/// Files that replace those of the module: the first room with an upright wall
/// in its walkmesh and nothing drawn there, from (3.5, 0) to (3.5, 3) and 3 m
/// high, and a `surfacemat.2da` where [`WALL_MATERIAL`] blocks sight.
#[must_use]
pub fn undrawn_wall() -> Vec<(String, Vec<u8>)> {
    let [mut room, ..] = room_walkmeshes();
    let first = u32::try_from(room.vertices.len()).unwrap_or(0);
    let corners = [
        [3.5, 0.0, 0.0],
        [3.5, 3.0, 0.0],
        [3.5, 3.0, 3.0],
        [3.5, 0.0, 3.0],
    ];
    room.vertices.extend(corners);
    room.push_face([first, first + 1, first + 2], WALL_MATERIAL);
    room.push_face([first, first + 2, first + 3], WALL_MATERIAL);
    let is = |yes: bool| if yes { "1" } else { "0" };
    let rows: Vec<[&str; 3]> = (0..=WALL_MATERIAL)
        .map(|id| ["m", is(id == WALKABLE_MATERIAL), is(id == WALL_MATERIAL)])
        .collect();
    let rows: Vec<&[&str]> = rows.iter().map(<[&str; 3]>::as_slice).collect();
    let table = twoda(&["label", "walk", "lineofsight"], &rows);
    vec![
        ("syn_r0.wok".to_owned(), room.to_bytes().unwrap_or_default()),
        ("surfacemat.2da".to_owned(), table),
    ]
}

fn resref(s: &str) -> Value {
    Value::ResRef(GffResRef::new(s))
}

fn text(s: &str) -> Value {
    Value::ExoString(s.to_owned())
}

fn loc(strref: u32) -> Value {
    Value::LocString(LocString {
        strref: Some(strref),
        substrings: Vec::new(),
    })
}

fn st(fields: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(0);
    for (label, value) in fields {
        s.push(label, value);
    }
    s
}

fn gff(tag: &[u8; 4], fields: Vec<(&str, Value)>) -> Vec<u8> {
    let mut g = Gff::new(FileType(*tag));
    g.root = st(fields);
    g.root.id = u32::MAX;
    g.to_bytes().unwrap_or_default()
}

fn xyz(prefix_x: &str, p: [f32; 3]) -> Vec<(String, Value)> {
    let (lx, ly, lz) = if prefix_x == "X" {
        ("X", "Y", "Z")
    } else {
        ("XPosition", "YPosition", "ZPosition")
    };
    vec![
        (lx.to_owned(), Value::Float(p[0])),
        (ly.to_owned(), Value::Float(p[1])),
        (lz.to_owned(), Value::Float(p[2])),
    ]
}

fn entry(mut base: Vec<(&str, Value)>, pos: Vec<(String, Value)>) -> Struct {
    let mut s = Struct::new(0);
    for (label, value) in base.drain(..) {
        s.push(label, value);
    }
    for (label, value) in pos {
        s.push(label, value);
    }
    s
}

fn git() -> Vec<u8> {
    let creature = entry(
        vec![
            ("TemplateResRef", resref("syn_c")),
            ("XOrientation", Value::Float(1.0)),
            ("YOrientation", Value::Float(0.0)),
        ],
        // Stored 1.25 m above the ramp (floor 0.625 here): the load stands it
        // on the floor.
        xyz("P", [8.5, 2.5, 1.875]),
    );
    let door = entry(
        vec![
            ("TemplateResRef", resref("syn_d")),
            ("Tag", text("SYN_DOOR")),
            ("Bearing", Value::Float(std::f32::consts::FRAC_PI_2)),
        ],
        xyz("X", [6.0, 2.0, 0.0]),
    );
    let placeable = entry(
        vec![
            ("TemplateResRef", resref("syn_p")),
            ("Bearing", Value::Float(0.0)),
        ],
        xyz("X", [1.5, 3.5, 0.0]),
    );
    let placeable_missing = entry(
        vec![
            ("TemplateResRef", resref("syn_p2")),
            ("Bearing", Value::Float(std::f32::consts::PI)),
        ],
        xyz("X", [0.5, 2.5, 0.0]),
    );
    let waypoint = entry(
        vec![
            ("TemplateResRef", resref("syn_w")),
            ("Tag", text("SYN_WP")),
            ("XOrientation", Value::Float(0.0)),
            ("YOrientation", Value::Float(1.0)),
        ],
        xyz("P", [11.0, 2.0, 1.0]),
    );
    let square = |pts: &[[f32; 3]], labels: [&str; 3]| -> Value {
        Value::List(
            pts.iter()
                .map(|p| {
                    st(vec![
                        (labels[0], Value::Float(p[0])),
                        (labels[1], Value::Float(p[1])),
                        (labels[2], Value::Float(p[2])),
                    ])
                })
                .collect(),
        )
    };
    let trigger = entry(
        vec![
            ("TemplateResRef", resref("syn_t")),
            ("Tag", text("SYN_TRIG")),
            ("XOrientation", Value::Float(0.0)),
            ("YOrientation", Value::Float(0.0)),
            (
                "Geometry",
                square(
                    &[
                        [0.0, 0.0, 0.0],
                        [1.0, 0.0, 0.0],
                        [1.0, 1.0, 0.0],
                        [0.0, 1.0, 0.0],
                    ],
                    ["PointX", "PointY", "PointZ"],
                ),
            ),
        ],
        xyz("P", [4.5, 1.0, 0.0]),
    );
    let sound = entry(
        vec![("TemplateResRef", resref("syn_s"))],
        xyz("P", [2.0, 2.0, 1.0]),
    );
    let encounter = entry(
        vec![
            ("TemplateResRef", resref("syn_e")),
            (
                "Geometry",
                square(
                    &[
                        [-0.5, -0.5, -0.75],
                        [0.5, -0.5, -0.75],
                        [0.5, 0.5, -0.75],
                        [-0.5, 0.5, -0.75],
                    ],
                    ["X", "Y", "Z"],
                ),
            ),
            (
                "SpawnPointList",
                Value::List(vec![st(vec![
                    ("X", Value::Float(9.0)),
                    ("Y", Value::Float(1.0)),
                    ("Z", Value::Float(0.75)),
                    ("Orientation", Value::Float(0.0)),
                ])]),
            ),
        ],
        xyz("P", [9.0, 1.0, 0.75]),
    );
    let store = entry(
        vec![
            ("ResRef", resref("syn_m")),
            ("XOrientation", Value::Float(1.0)),
            ("YOrientation", Value::Float(0.0)),
        ],
        xyz("P", [0.5, 3.5, 0.0]),
    );
    let camera = st(vec![
        ("CameraID", Value::Int(1)),
        ("Position", Value::Vector([3.0, 3.0, 2.0])),
        ("Orientation", Value::Orientation([1.0, 0.0, 0.0, 0.0])),
        ("FieldOfView", Value::Float(55.0)),
    ]);
    gff(
        b"GIT ",
        vec![
            ("Creature List", Value::List(vec![creature])),
            ("Door List", Value::List(vec![door])),
            (
                "Placeable List",
                Value::List(vec![placeable, placeable_missing]),
            ),
            ("WaypointList", Value::List(vec![waypoint])),
            ("TriggerList", Value::List(vec![trigger])),
            ("SoundList", Value::List(vec![sound])),
            ("Encounter List", Value::List(vec![encounter])),
            ("StoreList", Value::List(vec![store])),
            ("CameraList", Value::List(vec![camera])),
        ],
    )
}

fn twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in rows {
        t.push_row(
            row.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap_or_default()
}

/// A small model: one quad of `size` metres at the origin.
fn model(name: &str, size: f32) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [size, 0.0, 0.0],
            [size, size, 0.0],
            [0.0, size, 0.0],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2], [0, 2, 3]],
        bitmap: String::new(),
        lightmap: String::new(),
        render: true,
    });
    m.add(n);
    m.build()
}

/// Every resource of the synthetic module as `(name.ext, bytes)`, sorted by
/// name.
#[must_use]
pub fn module_files() -> Vec<(String, Vec<u8>)> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut add = |name: &str, bytes: Vec<u8>| {
        files.insert(name.to_owned(), bytes);
    };
    add(
        "module.ifo",
        gff(
            b"IFO ",
            vec![
                ("Mod_Tag", text("SYN_MOD")),
                ("Mod_Name", loc(1)),
                ("Mod_Entry_Area", resref(SYNTHETIC_AREA)),
                ("Mod_Entry_X", Value::Float(0.5)),
                ("Mod_Entry_Y", Value::Float(0.5)),
                ("Mod_Entry_Z", Value::Float(0.0)),
                ("Mod_Entry_Dir_X", Value::Float(0.0)),
                ("Mod_Entry_Dir_Y", Value::Float(1.0)),
                (
                    "Mod_Area_list",
                    Value::List(vec![st(vec![("Area_Name", resref(SYNTHETIC_AREA))])]),
                ),
            ],
        ),
    );
    add(
        &format!("{SYNTHETIC_AREA}.are"),
        gff(
            b"ARE ",
            vec![
                ("Tag", text("SYN_AREA")),
                ("Name", loc(2)),
                // Lighting (ADR-0039): presentation only.
                ("DynAmbientColor", Value::Dword(0x0040_8020)),
                ("SunFogOn", Value::Byte(1)),
                ("SunFogNear", Value::Float(4.5)),
                ("SunFogFar", Value::Float(30.25)),
                ("SunFogColor", Value::Dword(0x0010_2030)),
                ("DefaultEnvMap", resref("CM_Syn")),
                // Grass and wind (D1, presentation only).
                ("Grass_TexName", resref("Syn_Grass")),
                ("Grass_Density", Value::Float(2.5)),
                ("Grass_QuadSize", Value::Float(0.4)),
                ("Grass_Ambient", Value::Dword(0x0040_8020)),
                ("Grass_Diffuse", Value::Dword(0x0010_2030)),
                ("Grass_Emissive", Value::Dword(0x0036_563F)),
                ("Grass_Prob_UL", Value::Float(0.5)),
                ("Grass_Prob_UR", Value::Float(0.25)),
                ("Grass_Prob_LL", Value::Float(0.25)),
                ("Grass_Prob_LR", Value::Float(0.0)),
                ("WindPower", Value::Int(2)),
            ],
        ),
    );
    add(&format!("{SYNTHETIC_AREA}.git"), git());
    let mut lyt = Lyt::default();
    for (i, name) in ROOM_MODELS.iter().chain(["****"].iter()).enumerate() {
        lyt.rooms.push(LytRoom {
            name: (*name).to_owned(),
            position: [i as f32 * 4.0, 2.0, 0.0],
        });
    }
    add(
        &format!("{SYNTHETIC_AREA}.lyt"),
        lyt.to_bytes(LineEnding::CrLf).unwrap_or_default(),
    );
    for (name, wok) in ROOM_MODELS.iter().zip(room_walkmeshes()) {
        add(&format!("{name}.wok"), wok.to_bytes().unwrap_or_default());
    }
    let mut surface_rows: Vec<Vec<&str>> = Vec::new();
    for id in 0..31_u32 {
        let walk = if id == WALKABLE_MATERIAL || id == 3 {
            "1"
        } else {
            "0"
        };
        let grass = if id == 3 { "1" } else { "0" };
        surface_rows.push(vec!["m", walk, grass]);
    }
    let surface_refs: Vec<&[&str]> = surface_rows.iter().map(Vec::as_slice).collect();
    add(
        "surfacemat.2da",
        twoda(&["label", "walk", "grass"], &surface_refs),
    );
    add(
        "appearance.2da",
        twoda(
            &["label", "modeltype", "race", "modela"],
            &[&["syn", "F", "syn_mc", "****"]],
        ),
    );
    add(
        "genericdoors.2da",
        twoda(&["label", "modelname"], &[&["syn", "syn_md"]]),
    );
    add(
        "placeables.2da",
        twoda(
            &["label", "modelname"],
            &[&["syn", "syn_mp"], &["missing", "syn_nomodel"]],
        ),
    );
    add(
        "syn_c.utc",
        gff(
            b"UTC ",
            vec![
                ("TemplateResRef", resref("syn_c")),
                ("Tag", text("SYN_CREATURE")),
                ("FirstName", loc(3)),
                ("Appearance_Type", Value::Word(0)),
            ],
        ),
    );
    add(
        "syn_d.utd",
        gff(
            b"UTD ",
            vec![
                ("TemplateResRef", resref("syn_d")),
                ("Tag", text("SYN_DOOR")),
                ("LocName", loc(4)),
                ("GenericType", Value::Byte(0)),
            ],
        ),
    );
    for (name, row) in [("syn_p", 0_u32), ("syn_p2", 1)] {
        add(
            &format!("{name}.utp"),
            gff(
                b"UTP ",
                vec![
                    ("TemplateResRef", resref(name)),
                    ("Tag", text("SYN_PLC")),
                    ("LocName", loc(5)),
                    ("Appearance", Value::Dword(row)),
                ],
            ),
        );
    }
    for (name, tag, ty) in [
        ("syn_w.utw", "SYN_WP_T", b"UTW "),
        ("syn_t.utt", "SYN_TRIG", b"UTT "),
        ("syn_e.ute", "SYN_ENC", b"UTE "),
    ] {
        let stem = name.split('.').next().unwrap_or_default();
        add(
            name,
            gff(
                ty,
                vec![
                    ("TemplateResRef", resref(stem)),
                    ("Tag", text(tag)),
                    ("LocalizedName", loc(6)),
                ],
            ),
        );
    }
    add(
        "syn_m.utm",
        gff(
            b"UTM ",
            vec![
                ("ResRef", resref("syn_m")),
                ("Tag", text("SYN_STORE")),
                ("LocName", loc(7)),
            ],
        ),
    );
    for name in ROOM_MODELS {
        let (mdl, mdx) = model(name, 4.0);
        add(&format!("{name}.mdl"), mdl);
        add(&format!("{name}.mdx"), mdx);
    }
    for name in OBJECT_MODELS {
        let (mdl, mdx) = model(name, 0.5);
        add(&format!("{name}.mdl"), mdl);
        add(&format!("{name}.mdx"), mdx);
    }
    files.into_iter().collect()
}

/// A resource manager holding [`module_files`] in its Override layer.
///
/// # Errors
///
/// Only if the resource stack rejects the layer (it does not for a
/// provider of the right kind).
pub fn manager() -> Result<ResourceManager, ResourceError> {
    manager_with(Vec::new())
}

/// [`manager`] with files that replace those of the module or come on top.
///
/// # Errors
///
/// A name that is no resource name.
pub fn manager_with(more: Vec<(String, Vec<u8>)>) -> Result<ResourceManager, ResourceError> {
    let mut provider = MemoryProvider::new("synthetic", ProviderKind::Override);
    let mut files: BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
    files.extend(more);
    for (name, bytes) in files {
        provider.push(ResourceKey::parse(&name)?, bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    ResourceManager::from_layers(layers)
}
