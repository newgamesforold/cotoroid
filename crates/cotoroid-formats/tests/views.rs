// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Typed GFF views (GIT, ARE, IFO, blueprints): synthetic files built with the
//! GFF writer, read back through the parser and then through the views.

use cotoroid_formats::are::{Are, AreRoom};
use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::{FileType, Gff, LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_formats::gffview::{ViewError, ViewNote, ViewNoteKind};
use cotoroid_formats::git::{Git, GitKind, GitOrientation};
use cotoroid_formats::ifo::Ifo;
use proptest::collection::vec;
use proptest::prelude::*;

// ---- helpers -------------------------------------------------------------

fn gff(tag: &[u8; 4]) -> Gff {
    Gff::new(FileType(*tag))
}

/// Write and re-read, so the views see what a real file would give them.
fn round_trip(g: &Gff) -> Gff {
    Gff::parse(&g.to_bytes().unwrap()).unwrap()
}

fn rr(s: &str) -> Value {
    Value::ResRef(ResRef::new(s))
}

fn st(s: &str) -> Value {
    Value::ExoString(s.to_owned())
}

fn loc(strref: u32, text: &str) -> LocString {
    LocString {
        strref: Some(strref),
        substrings: vec![LocSubstring {
            id: 0,
            text: text.to_owned(),
        }],
    }
}

fn entry(fields: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(0);
    for (l, v) in fields {
        s.push(l, v);
    }
    s
}

fn list(entries: Vec<Struct>) -> Value {
    Value::List(entries)
}

fn pos(prefix_x: &str, x: f32, y: f32, z: f32) -> Vec<(String, Value)> {
    // `XPosition` style when `prefix_x` is "XPosition", `X` style when "X".
    let (lx, ly, lz) = if prefix_x == "X" {
        ("X", "Y", "Z")
    } else {
        ("XPosition", "YPosition", "ZPosition")
    };
    vec![
        (lx.to_owned(), Value::Float(x)),
        (ly.to_owned(), Value::Float(y)),
        (lz.to_owned(), Value::Float(z)),
    ]
}

fn with_pos(style: &str, p: [f32; 3], mut rest: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(0);
    for (l, v) in pos(style, p[0], p[1], p[2]) {
        s.push(l, v);
    }
    for (l, v) in rest.drain(..) {
        s.push(l, v);
    }
    s
}

fn creature(template: &str, p: [f32; 3], dir: [f32; 2]) -> Struct {
    with_pos(
        "XPosition",
        p,
        vec![
            ("TemplateResRef", rr(template)),
            ("XOrientation", Value::Float(dir[0])),
            ("YOrientation", Value::Float(dir[1])),
        ],
    )
}

fn door(template: &str, tag: &str, p: [f32; 3], bearing: f32) -> Struct {
    with_pos(
        "X",
        p,
        vec![
            ("TemplateResRef", rr(template)),
            ("Tag", st(tag)),
            ("Bearing", Value::Float(bearing)),
        ],
    )
}

fn errs(r: Result<impl std::fmt::Debug, ViewError>) -> ViewError {
    r.unwrap_err()
}

fn has_note(notes: &[ViewNote], context: &str, kind: ViewNoteKind) -> bool {
    notes.iter().any(|n| n.context == context && n.kind == kind)
}

// ---- GIT -----------------------------------------------------------------

/// A GIT with one or more entries of every kind. Lists are pushed in a
/// scrambled order so the test shows ordering comes from the view.
fn full_git() -> Gff {
    let mut g = gff(b"GIT ");
    let camera = entry(vec![
        ("CameraID", Value::Int(1)),
        ("Position", Value::Vector([1.0, 2.0, 3.0])),
        ("Orientation", Value::Orientation([0.0, 0.0, 0.5, 0.5])),
    ]);
    let store = with_pos(
        "XPosition",
        [40.0, 41.0, 42.0],
        vec![
            ("ResRef", rr("StoreOne")),
            ("XOrientation", Value::Float(0.0)),
            ("YOrientation", Value::Float(1.0)),
        ],
    );
    let encounter = with_pos(
        "XPosition",
        [30.0, 31.0, 32.0],
        vec![
            ("TemplateResRef", rr("EncOne")),
            (
                "Geometry",
                list(vec![
                    entry(vec![
                        ("X", Value::Float(1.0)),
                        ("Y", Value::Float(2.0)),
                        ("Z", Value::Float(3.0)),
                    ]),
                    entry(vec![
                        ("X", Value::Float(4.0)),
                        ("Y", Value::Float(5.0)),
                        ("Z", Value::Float(6.0)),
                    ]),
                ]),
            ),
            (
                "SpawnPointList",
                list(vec![entry(vec![
                    ("X", Value::Float(7.0)),
                    ("Y", Value::Float(8.0)),
                    ("Z", Value::Float(9.0)),
                    ("Orientation", Value::Float(0.25)),
                ])]),
            ),
        ],
    );
    let sound = with_pos(
        "XPosition",
        [20.0, 21.0, 22.0],
        vec![("TemplateResRef", rr("SndOne"))],
    );
    let trigger = with_pos(
        "XPosition",
        [10.0, 11.0, 12.0],
        vec![
            ("TemplateResRef", rr("TrgOne")),
            ("Tag", st("TrigTag")),
            ("XOrientation", Value::Float(1.0)),
            ("YOrientation", Value::Float(0.0)),
            (
                "Geometry",
                list(vec![
                    entry(vec![
                        ("PointX", Value::Float(0.5)),
                        ("PointY", Value::Float(1.5)),
                        ("PointZ", Value::Float(2.5)),
                    ]),
                    entry(vec![
                        ("PointX", Value::Float(-1.0)),
                        ("PointY", Value::Float(-2.0)),
                        ("PointZ", Value::Float(-3.0)),
                    ]),
                    entry(vec![
                        ("PointX", Value::Float(9.0)),
                        ("PointY", Value::Float(8.0)),
                        ("PointZ", Value::Float(7.0)),
                    ]),
                ]),
            ),
        ],
    );
    let waypoint = with_pos(
        "XPosition",
        [5.0, 6.0, 7.0],
        vec![
            ("TemplateResRef", rr("WpOne")),
            ("Tag", st("wp_start")),
            ("XOrientation", Value::Float(0.0)),
            ("YOrientation", Value::Float(-1.0)),
        ],
    );
    let placeable = with_pos(
        "X",
        [-1.0, -2.0, -3.0],
        vec![
            ("TemplateResRef", rr("PlcOne")),
            ("Bearing", Value::Float(3.0)),
        ],
    );

    g.root.push("CameraList", list(vec![camera]));
    g.root.push("StoreList", list(vec![store]));
    g.root.push("Encounter List", list(vec![encounter]));
    g.root.push("SoundList", list(vec![sound]));
    g.root.push("TriggerList", list(vec![trigger]));
    g.root.push("WaypointList", list(vec![waypoint]));
    g.root.push("Placeable List", list(vec![placeable]));
    g.root.push(
        "Door List",
        list(vec![
            door("DoorA", "Door_A", [1.0, 1.5, 2.0], 0.5),
            door("DoorB", "Door_B", [3.0, 3.5, 4.0], -0.5),
        ]),
    );
    g.root.push(
        "Creature List",
        list(vec![
            creature("CreA", [100.0, 101.0, 102.0], [0.0, 1.0]),
            creature("CreB", [200.0, 201.0, 202.0], [1.0, 0.0]),
        ]),
    );
    g
}

#[test]
fn git_reads_every_kind_in_fixed_order() {
    let git = Git::from_gff(&round_trip(&full_git())).unwrap();
    assert!(git.notes.is_empty(), "{:?}", git.notes);

    let kinds: Vec<(GitKind, usize)> = git.objects.iter().map(|o| (o.kind, o.index)).collect();
    assert_eq!(
        kinds,
        vec![
            (GitKind::Creature, 0),
            (GitKind::Creature, 1),
            (GitKind::Door, 0),
            (GitKind::Door, 1),
            (GitKind::Placeable, 0),
            (GitKind::Waypoint, 0),
            (GitKind::Trigger, 0),
            (GitKind::Sound, 0),
            (GitKind::Encounter, 0),
            (GitKind::Store, 0),
            (GitKind::Camera, 0),
        ]
    );
    assert_eq!(git.count(GitKind::Creature), 2);
    assert_eq!(git.count(GitKind::Door), 2);
    assert_eq!(git.count(GitKind::Camera), 1);
    assert_eq!(git.of_kind(GitKind::Door).count(), 2);
    assert!(git.area_properties.is_none());
    assert!(git.other_fields.is_empty());
}

#[test]
fn git_kind_tables_are_consistent() {
    let labels: Vec<&str> = GitKind::ALL.iter().map(|k| k.list_label()).collect();
    assert_eq!(
        labels,
        vec![
            "Creature List",
            "Door List",
            "Placeable List",
            "WaypointList",
            "TriggerList",
            "SoundList",
            "Encounter List",
            "StoreList",
            "CameraList"
        ]
    );
    let names: Vec<&str> = GitKind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(
        names,
        vec![
            "creature",
            "door",
            "placeable",
            "waypoint",
            "trigger",
            "sound",
            "encounter",
            "store",
            "camera"
        ]
    );
    let mut sorted = GitKind::ALL;
    sorted.sort();
    assert_eq!(sorted, GitKind::ALL, "declaration order is the sort order");
}

#[test]
fn git_creatures_and_doors_carry_position_orientation_template_tag() {
    let git = Git::from_gff(&round_trip(&full_git())).unwrap();
    let c: Vec<_> = git.of_kind(GitKind::Creature).collect();
    assert_eq!(c[1].template.as_deref(), Some("creb"));
    assert_eq!(c[1].tag, None);
    assert_eq!(c[1].position, [200.0, 201.0, 202.0]);
    assert_eq!(c[1].orientation, GitOrientation::Vector([1.0, 0.0]));
    assert!(c[1].geometry.is_empty() && c[1].spawn_points.is_empty());

    let d: Vec<_> = git.of_kind(GitKind::Door).collect();
    assert_eq!(d[0].template.as_deref(), Some("doora"));
    assert_eq!(d[0].tag.as_deref(), Some("Door_A"), "tags keep their case");
    assert_eq!(d[0].position, [1.0, 1.5, 2.0]);
    assert_eq!(d[0].orientation, GitOrientation::Bearing(0.5));
    assert_eq!(d[1].orientation, GitOrientation::Bearing(-0.5));

    let p = git.of_kind(GitKind::Placeable).next().unwrap();
    assert_eq!(p.position, [-1.0, -2.0, -3.0]);
    assert_eq!(p.orientation, GitOrientation::Bearing(3.0));

    let w = git.of_kind(GitKind::Waypoint).next().unwrap();
    assert_eq!(w.tag.as_deref(), Some("wp_start"));
    assert_eq!(w.orientation, GitOrientation::Vector([0.0, -1.0]));
}

#[test]
fn git_triggers_encounters_stores_sounds_cameras() {
    let git = Git::from_gff(&round_trip(&full_git())).unwrap();

    let t = git.of_kind(GitKind::Trigger).next().unwrap();
    assert_eq!(t.position, [10.0, 11.0, 12.0]);
    assert_eq!(t.orientation, GitOrientation::Vector([1.0, 0.0]));
    assert_eq!(
        t.geometry,
        vec![[0.5, 1.5, 2.5], [-1.0, -2.0, -3.0], [9.0, 8.0, 7.0]]
    );
    assert!(t.spawn_points.is_empty());

    let e = git.of_kind(GitKind::Encounter).next().unwrap();
    assert_eq!(e.template.as_deref(), Some("encone"));
    assert_eq!(e.orientation, GitOrientation::None);
    assert_eq!(e.geometry, vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
    assert_eq!(e.spawn_points, vec![[7.0, 8.0, 9.0, 0.25]]);

    let s = git.of_kind(GitKind::Sound).next().unwrap();
    assert_eq!(s.template.as_deref(), Some("sndone"));
    assert_eq!(s.position, [20.0, 21.0, 22.0]);
    assert_eq!(s.orientation, GitOrientation::None);

    let store = git.of_kind(GitKind::Store).next().unwrap();
    assert_eq!(store.template.as_deref(), Some("storeone"));
    assert_eq!(store.orientation, GitOrientation::Vector([0.0, 1.0]));

    let cam = git.of_kind(GitKind::Camera).next().unwrap();
    assert_eq!(cam.template, None);
    assert_eq!(cam.position, [1.0, 2.0, 3.0]);
    assert_eq!(
        cam.orientation,
        GitOrientation::Quaternion([0.0, 0.0, 0.5, 0.5])
    );
    // Camera and sound entries produced no notes.
    assert!(git.notes.is_empty());
}

#[test]
fn git_keeps_the_whole_entry_and_the_root_extras() {
    let mut g = full_git();
    g.root.push(
        "AreaProperties",
        Value::Struct(Box::new(entry(vec![("MusicDay", Value::Int(7))]))),
    );
    g.root.push("Unknown Root", Value::Dword(5));
    if let Some(Value::List(creatures)) = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        .map(|f| &mut f.value)
    {
        creatures[0].push("Surprise", Value::Byte(9));
    }
    let git = Git::from_gff(&round_trip(&g)).unwrap();
    let c = git.of_kind(GitKind::Creature).next().unwrap();
    assert_eq!(c.fields.get("Surprise"), Some(&Value::Byte(9)));
    assert_eq!(
        c.fields.get_resref("TemplateResRef").unwrap().as_str(),
        "crea"
    );
    assert_eq!(
        git.area_properties
            .as_ref()
            .unwrap()
            .get_integer("MusicDay"),
        Some(7)
    );
    assert_eq!(git.other_fields.len(), 1);
    assert_eq!(git.other_fields[0].label, "Unknown Root");
    assert_eq!(git.other_fields[0].value, Value::Dword(5));
}

#[test]
fn git_with_no_lists_is_empty() {
    let git = Git::from_gff(&gff(b"GIT ")).unwrap();
    assert!(git.objects.is_empty());
    assert_eq!(git.count(GitKind::Door), 0);
    assert!(git.notes.is_empty());
}

#[test]
fn git_list_label_with_a_non_list_type_is_wrong_type() {
    let mut g = gff(b"GIT ");
    g.root.push("Door List", Value::Int(3));
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::WrongType {
            context: "GIT".into(),
            field: "Door List",
            expected: "list",
            found: "int",
        }
    );
}

#[test]
fn git_area_properties_must_be_a_struct() {
    let mut g = gff(b"GIT ");
    g.root.push("AreaProperties", Value::Byte(1));
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::WrongType {
            context: "GIT".into(),
            field: "AreaProperties",
            expected: "struct",
            found: "byte",
        }
    );
}

#[test]
fn git_missing_position_names_the_entry() {
    let mut g = gff(b"GIT ");
    let mut broken = door("d", "t", [0.0; 3], 0.0);
    broken.fields.retain(|f| f.label != "Y");
    g.root.push(
        "Door List",
        list(vec![
            door("a", "t", [0.0; 3], 0.0),
            door("b", "t", [0.0; 3], 0.0),
            broken,
        ]),
    );
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::MissingField {
            context: "Door List[2]".into(),
            field: "Y",
        }
    );

    let mut g = gff(b"GIT ");
    let mut c = creature("c", [0.0; 3], [0.0, 1.0]);
    c.fields.retain(|f| f.label != "ZPosition");
    g.root.push("Creature List", list(vec![c]));
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::MissingField {
            context: "Creature List[0]".into(),
            field: "ZPosition",
        }
    );
}

#[test]
fn git_camera_requires_a_vector_position() {
    let mut g = gff(b"GIT ");
    // An entry with no field at all is skipped (see below); one with other
    // fields but no position is an error.
    g.root.push(
        "CameraList",
        list(vec![entry(vec![("CameraID", Value::Int(1))])]),
    );
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::MissingField {
            context: "CameraList[0]".into(),
            field: "Position",
        }
    );
    let mut g = gff(b"GIT ");
    g.root.push(
        "CameraList",
        list(vec![entry(vec![("Position", Value::Float(1.0))])]),
    );
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::WrongType {
            context: "CameraList[0]".into(),
            field: "Position",
            expected: "vector",
            found: "float",
        }
    );
}

#[test]
fn git_position_of_the_wrong_type_is_wrong_type() {
    let mut g = gff(b"GIT ");
    let mut s = creature("c", [0.0; 3], [0.0, 1.0]);
    for f in &mut s.fields {
        if f.label == "XPosition" {
            f.value = Value::Int(4);
        }
    }
    g.root.push("Creature List", list(vec![s]));
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::WrongType {
            context: "Creature List[0]".into(),
            field: "XPosition",
            expected: "float",
            found: "int",
        }
    );
}

#[test]
fn git_missing_template_is_an_error_except_for_cameras() {
    for (list_label, style, template_label) in [
        ("Creature List", "XPosition", "TemplateResRef"),
        ("Door List", "X", "TemplateResRef"),
        ("Placeable List", "X", "TemplateResRef"),
        ("WaypointList", "XPosition", "TemplateResRef"),
        ("TriggerList", "XPosition", "TemplateResRef"),
        ("SoundList", "XPosition", "TemplateResRef"),
        ("Encounter List", "XPosition", "TemplateResRef"),
        ("StoreList", "XPosition", "ResRef"),
    ] {
        let mut g = gff(b"GIT ");
        g.root
            .push(list_label, list(vec![with_pos(style, [0.0; 3], vec![])]));
        assert_eq!(
            errs(Git::from_gff(&g)),
            ViewError::MissingField {
                context: format!("{list_label}[0]"),
                field: template_label_static(template_label),
            },
            "{list_label}"
        );
    }
}

fn template_label_static(s: &str) -> &'static str {
    match s {
        "ResRef" => "ResRef",
        _ => "TemplateResRef",
    }
}

#[test]
fn git_empty_template_is_none_with_a_note() {
    let mut g = gff(b"GIT ");
    g.root.push(
        "Creature List",
        list(vec![
            creature("", [0.0; 3], [0.0, 1.0]),
            creature("ok", [0.0; 3], [0.0, 1.0]),
        ]),
    );
    let git = Git::from_gff(&round_trip(&g)).unwrap();
    assert_eq!(git.objects[0].template, None);
    assert_eq!(git.objects[1].template.as_deref(), Some("ok"));
    assert_eq!(
        git.notes,
        vec![ViewNote {
            context: "Creature List[0]".into(),
            kind: ViewNoteKind::EmptyTemplate,
        }]
    );
}

#[test]
fn git_template_of_the_wrong_type_is_wrong_type() {
    let mut g = gff(b"GIT ");
    let mut s = creature("x", [0.0; 3], [0.0, 1.0]);
    s.fields.retain(|f| f.label != "TemplateResRef");
    s.push("TemplateResRef", st("not-a-resref"));
    g.root.push("Creature List", list(vec![s]));
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::WrongType {
            context: "Creature List[0]".into(),
            field: "TemplateResRef",
            expected: "resref",
            found: "cexostring",
        }
    );
}

#[test]
fn git_missing_or_partial_orientation_is_none_with_a_note() {
    let mut g = gff(b"GIT ");
    let mut no_bearing = door("d", "t", [0.0; 3], 0.0);
    no_bearing.fields.retain(|f| f.label != "Bearing");
    let mut no_dir = creature("c", [0.0; 3], [0.0, 1.0]);
    no_dir
        .fields
        .retain(|f| f.label != "XOrientation" && f.label != "YOrientation");
    let mut half_dir = creature("c", [0.0; 3], [0.0, 1.0]);
    half_dir.fields.retain(|f| f.label != "YOrientation");
    let mut cam = entry(vec![("Position", Value::Vector([0.0; 3]))]);
    cam.push("CameraID", Value::Int(1));
    g.root.push("Door List", list(vec![no_bearing]));
    g.root.push("Creature List", list(vec![no_dir, half_dir]));
    g.root.push("CameraList", list(vec![cam]));
    let git = Git::from_gff(&round_trip(&g)).unwrap();
    assert!(
        git.objects
            .iter()
            .all(|o| o.orientation == GitOrientation::None)
    );
    for ctx in [
        "Door List[0]",
        "Creature List[0]",
        "Creature List[1]",
        "CameraList[0]",
    ] {
        assert!(
            has_note(&git.notes, ctx, ViewNoteKind::MissingOrientation),
            "{ctx}"
        );
    }
    assert_eq!(git.notes.len(), 4);
}

#[test]
fn git_orientation_of_the_wrong_type_is_none_with_an_unexpected_type_note() {
    let mut g = gff(b"GIT ");
    let mut d = door("d", "t", [0.0; 3], 0.0);
    d.fields.retain(|f| f.label != "Bearing");
    d.push("Bearing", Value::Int(2));
    g.root.push("Door List", list(vec![d]));
    let git = Git::from_gff(&g).unwrap();
    assert_eq!(git.objects[0].orientation, GitOrientation::None);
    assert_eq!(
        git.notes,
        vec![ViewNote {
            context: "Door List[0]".into(),
            kind: ViewNoteKind::UnexpectedFieldType,
        }]
    );
}

#[test]
fn git_tag_of_the_wrong_type_is_dropped_with_a_note() {
    let mut g = gff(b"GIT ");
    let mut d = door("d", "t", [0.0; 3], 0.0);
    d.fields.retain(|f| f.label != "Tag");
    d.push("Tag", Value::Byte(1));
    g.root.push("Door List", list(vec![d]));
    let git = Git::from_gff(&g).unwrap();
    assert_eq!(git.objects[0].tag, None);
    assert!(has_note(
        &git.notes,
        "Door List[0]",
        ViewNoteKind::UnexpectedFieldType
    ));
}

#[test]
fn git_file_type_mismatch_is_only_a_note() {
    let mut g = full_git();
    g.file_type = FileType(*b"ARE ");
    let git = Git::from_gff(&g).unwrap();
    assert_eq!(git.objects.len(), 11);
    assert_eq!(
        git.notes,
        vec![ViewNote {
            context: "GIT".into(),
            kind: ViewNoteKind::FileTypeMismatch,
        }]
    );
}

#[test]
fn git_geometry_point_missing_a_coordinate_names_the_point() {
    let mut g = gff(b"GIT ");
    let ok = |x: f32| {
        entry(vec![
            ("PointX", Value::Float(x)),
            ("PointY", Value::Float(x)),
            ("PointZ", Value::Float(x)),
        ])
    };
    let bad = entry(vec![
        ("PointX", Value::Float(0.0)),
        ("PointY", Value::Float(0.0)),
    ]);
    let trig = |geometry: Vec<Struct>| {
        with_pos(
            "XPosition",
            [0.0; 3],
            vec![
                ("TemplateResRef", rr("t")),
                ("XOrientation", Value::Float(0.0)),
                ("YOrientation", Value::Float(1.0)),
                ("Geometry", list(geometry)),
            ],
        )
    };
    g.root.push(
        "TriggerList",
        list(vec![
            trig(vec![ok(1.0)]),
            trig(vec![ok(1.0)]),
            trig(vec![ok(1.0), bad]),
        ]),
    );
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::MissingField {
            context: "TriggerList[2].Geometry[1]".into(),
            field: "PointZ",
        }
    );
}

#[test]
fn git_encounter_spawn_point_needs_an_orientation() {
    let mut g = gff(b"GIT ");
    let e = with_pos(
        "XPosition",
        [0.0; 3],
        vec![
            ("TemplateResRef", rr("e")),
            (
                "SpawnPointList",
                list(vec![entry(vec![
                    ("X", Value::Float(0.0)),
                    ("Y", Value::Float(0.0)),
                    ("Z", Value::Float(0.0)),
                ])]),
            ),
        ],
    );
    g.root.push("Encounter List", list(vec![e]));
    assert_eq!(
        errs(Git::from_gff(&g)),
        ViewError::MissingField {
            context: "Encounter List[0].SpawnPointList[0]".into(),
            field: "Orientation",
        }
    );
}

#[test]
fn git_geometry_list_of_the_wrong_type_is_wrong_type() {
    let mut g = gff(b"GIT ");
    g.root.push(
        "TriggerList",
        list(vec![with_pos(
            "XPosition",
            [0.0; 3],
            vec![
                ("TemplateResRef", rr("t")),
                ("XOrientation", Value::Float(0.0)),
                ("YOrientation", Value::Float(1.0)),
                ("Geometry", Value::Byte(0)),
            ],
        )]),
    );
    assert!(matches!(
        errs(Git::from_gff(&g)),
        ViewError::WrongType {
            field: "Geometry",
            expected: "list",
            ..
        }
    ));
}

#[test]
fn view_errors_have_readable_messages() {
    let e = ViewError::MissingField {
        context: "Door List[3]".into(),
        field: "X",
    };
    assert_eq!(e.to_string(), "Door List[3]: required field `X` is missing");
    let e = ViewError::WrongType {
        context: "Door List[3]".into(),
        field: "X",
        expected: "float",
        found: "int",
    };
    assert_eq!(
        e.to_string(),
        "Door List[3]: field `X` has type int, expected float"
    );
}

// ---- IFO -----------------------------------------------------------------

fn full_ifo() -> Gff {
    let mut g = gff(b"IFO ");
    g.root.push("Mod_Entry_Area", rr("Area_One"));
    g.root.push("Mod_Entry_X", Value::Float(1.5));
    g.root.push("Mod_Entry_Y", Value::Float(-2.5));
    g.root.push("Mod_Entry_Z", Value::Float(0.25));
    g.root.push("Mod_Entry_Dir_X", Value::Float(0.0));
    g.root.push("Mod_Entry_Dir_Y", Value::Float(1.0));
    g.root.push(
        "Mod_Area_list",
        list(vec![
            entry(vec![("Area_Name", rr("Area_One"))]),
            entry(vec![("Area_Name", rr("Area_Two"))]),
        ]),
    );
    g.root.push("Mod_Tag", st("MyMod"));
    g.root.push("Mod_Name", Value::LocString(loc(42, "x")));
    g.root.push("Mod_Extra", Value::Word(3));
    g
}

#[test]
fn ifo_reads_entry_and_areas() {
    let ifo = Ifo::from_gff(&round_trip(&full_ifo())).unwrap();
    assert_eq!(ifo.entry_area, "area_one");
    assert_eq!(ifo.entry_position, [1.5, -2.5, 0.25]);
    assert_eq!(ifo.entry_direction, [0.0, 1.0]);
    assert_eq!(ifo.areas, vec!["area_one", "area_two"]);
    assert_eq!(ifo.tag.as_deref(), Some("MyMod"));
    assert_eq!(ifo.name.as_ref().unwrap().strref, Some(42));
    assert_eq!(ifo.fields.get("Mod_Extra"), Some(&Value::Word(3)));
    assert!(ifo.notes.is_empty());
}

#[test]
fn ifo_optional_fields_may_be_absent_and_the_area_list_may_be_empty() {
    let mut g = full_ifo();
    g.root
        .fields
        .retain(|f| f.label != "Mod_Tag" && f.label != "Mod_Name");
    for f in &mut g.root.fields {
        if f.label == "Mod_Area_list" {
            f.value = list(vec![]);
        }
    }
    let ifo = Ifo::from_gff(&g).unwrap();
    assert_eq!(ifo.tag, None);
    assert_eq!(ifo.name, None);
    assert!(ifo.areas.is_empty());
}

#[test]
fn ifo_every_required_field_reports_missing_field() {
    for label in [
        "Mod_Entry_Area",
        "Mod_Entry_X",
        "Mod_Entry_Y",
        "Mod_Entry_Z",
        "Mod_Entry_Dir_X",
        "Mod_Entry_Dir_Y",
        "Mod_Area_list",
    ] {
        let mut g = full_ifo();
        g.root.fields.retain(|f| f.label != label);
        match errs(Ifo::from_gff(&g)) {
            ViewError::MissingField { context, field } => {
                assert_eq!(context, "IFO");
                assert_eq!(field, label);
            }
            other => panic!("{label}: {other:?}"),
        }
    }
}

#[test]
fn ifo_area_entry_without_a_name_names_the_entry() {
    let mut g = full_ifo();
    for f in &mut g.root.fields {
        if f.label == "Mod_Area_list" {
            f.value = list(vec![
                entry(vec![("Area_Name", rr("a"))]),
                entry(vec![("Other", Value::Byte(1))]),
            ]);
        }
    }
    assert_eq!(
        errs(Ifo::from_gff(&g)),
        ViewError::MissingField {
            context: "Mod_Area_list[1]".into(),
            field: "Area_Name",
        }
    );
}

#[test]
fn ifo_wrong_types_are_reported() {
    let mut g = full_ifo();
    for f in &mut g.root.fields {
        if f.label == "Mod_Entry_X" {
            f.value = Value::Double(1.0);
        }
    }
    assert_eq!(
        errs(Ifo::from_gff(&g)),
        ViewError::WrongType {
            context: "IFO".into(),
            field: "Mod_Entry_X",
            expected: "float",
            found: "double",
        }
    );
    let mut g = full_ifo();
    for f in &mut g.root.fields {
        if f.label == "Mod_Entry_Area" {
            f.value = st("text");
        }
    }
    assert!(matches!(
        errs(Ifo::from_gff(&g)),
        ViewError::WrongType {
            field: "Mod_Entry_Area",
            expected: "resref",
            ..
        }
    ));
}

#[test]
fn ifo_empty_entry_area_and_file_type_mismatch_are_notes() {
    let mut g = full_ifo();
    g.file_type = FileType(*b"GIT ");
    for f in &mut g.root.fields {
        if f.label == "Mod_Entry_Area" {
            f.value = rr("");
        }
    }
    let ifo = Ifo::from_gff(&g).unwrap();
    assert_eq!(ifo.entry_area, "");
    assert!(has_note(&ifo.notes, "IFO", ViewNoteKind::EmptyTemplate));
    assert!(has_note(&ifo.notes, "IFO", ViewNoteKind::FileTypeMismatch));
}

// ---- ARE -----------------------------------------------------------------

fn full_are() -> Gff {
    let mut g = gff(b"ARE ");
    g.root.push("Tag", st("area_tag"));
    g.root.push("Name", Value::LocString(loc(7, "Area")));
    g.root.push("SunAmbientColor", Value::Dword(0x00FF_8040));
    g.root.push("SunDiffuseColor", Value::Dword(0x0011_2233));
    g.root.push("DynAmbientColor", Value::Dword(0x0044_5566));
    g.root.push("SunFogColor", Value::Dword(0x0077_8899));
    g.root.push("SunFogOn", Value::Byte(1));
    g.root.push("SunFogNear", Value::Float(5.0));
    g.root.push("SunFogFar", Value::Float(100.0));
    g.root.push("CameraStyle", Value::Int(2));
    g.root.push("DefaultEnvMap", rr("EnvMap"));
    g.root.push(
        "Rooms",
        list(vec![
            entry(vec![
                ("RoomName", st("Room_A")),
                ("EnvAudio", Value::Int(3)),
                ("AmbientScale", Value::Float(0.5)),
                ("ForceRating", Value::Int(-25)),
            ]),
            entry(vec![("RoomName", st("Room_B"))]),
        ]),
    );
    g.root.push("Unknown", Value::Short(-4));
    g
}

#[test]
fn are_reads_the_grass_fields_and_the_wind() {
    let mut g = full_are();
    g.root.push("Grass_TexName", rr("Gr_Tex"));
    g.root.push("Grass_Density", Value::Float(1.5));
    g.root.push("Grass_QuadSize", Value::Float(0.25));
    g.root.push("Grass_Ambient", Value::Dword(0x0001_0203));
    g.root.push("Grass_Diffuse", Value::Dword(0x0004_0506));
    g.root.push("Grass_Emissive", Value::Dword(7));
    g.root.push("Grass_Prob_UL", Value::Float(0.1));
    g.root.push("Grass_Prob_UR", Value::Float(0.2));
    g.root.push("Grass_Prob_LL", Value::Float(0.3));
    g.root.push("Grass_Prob_LR", Value::Float(0.4));
    g.root.push("WindPower", Value::Int(2));
    let are = Are::from_gff(&round_trip(&g)).unwrap();
    let grass = are.grass.expect("grass");
    assert_eq!(grass.tex_name, "gr_tex");
    assert_eq!(grass.density, 1.5);
    assert_eq!(grass.quad_size, 0.25);
    assert_eq!(grass.ambient, 0x0001_0203);
    assert_eq!(grass.diffuse, 0x0004_0506);
    assert_eq!(grass.emissive, 7);
    assert_eq!(grass.probabilities, [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(are.wind_power, 2);
    // Still kept raw as well.
    assert!(are.fields.get("Grass_TexName").is_some());
    // An area with no texture has no grass; the wind defaults to 0.
    let none = Are::from_gff(&round_trip(&full_are())).unwrap();
    assert!(none.grass.is_none());
    assert_eq!(none.wind_power, 0);
}

#[test]
fn are_grass_of_the_wrong_type_is_a_note_not_an_error() {
    let mut g = full_are();
    g.root.push("Grass_TexName", rr("Gr_Tex"));
    g.root.push("Grass_Density", st("lots"));
    g.root.push("Grass_Ambient", Value::Float(1.0));
    g.root.push("WindPower", st("strong"));
    let are = Are::from_gff(&round_trip(&g)).unwrap();
    let grass = are.grass.expect("the texture still names grass");
    assert_eq!(grass.density, 0.0);
    assert_eq!(grass.ambient, 0);
    assert_eq!(are.wind_power, 0);
    assert_eq!(
        are.notes
            .iter()
            .filter(|n| n.kind == ViewNoteKind::UnexpectedFieldType)
            .count(),
        3
    );
}
#[test]
fn are_reads_every_documented_field() {
    let are = Are::from_gff(&round_trip(&full_are())).unwrap();
    assert_eq!(are.tag, "area_tag");
    assert_eq!(are.name.strref, Some(7));
    assert_eq!(are.sun_ambient, Some(0x00FF_8040));
    assert_eq!(are.sun_diffuse, Some(0x0011_2233));
    assert_eq!(are.dynamic_ambient, Some(0x0044_5566));
    assert_eq!(are.sun_fog_color, Some(0x0077_8899));
    assert_eq!(are.sun_fog_on, Some(true));
    assert_eq!(are.sun_fog_near, Some(5.0));
    assert_eq!(are.sun_fog_far, Some(100.0));
    assert_eq!(are.camera_style, Some(2));
    assert_eq!(are.default_envmap.as_deref(), Some("envmap"));
    assert_eq!(
        are.rooms,
        vec![
            AreRoom {
                name: "Room_A".into(),
                env_audio: Some(3),
                ambient_scale: Some(0.5),
                force_rating: Some(-25),
            },
            AreRoom {
                name: "Room_B".into(),
                env_audio: None,
                ambient_scale: None,
                force_rating: None,
            },
        ]
    );
    assert_eq!(are.fields.get("Unknown"), Some(&Value::Short(-4)));
    assert!(are.notes.is_empty());
}

#[test]
fn are_minimal_file_has_only_tag_and_name() {
    let mut g = gff(b"ARE ");
    g.root.push("Tag", st(""));
    g.root.push("Name", Value::LocString(LocString::default()));
    let are = Are::from_gff(&g).unwrap();
    assert_eq!(are.sun_ambient, None);
    assert_eq!(are.sun_fog_on, None);
    assert_eq!(are.default_envmap, None);
    assert!(are.rooms.is_empty());
}

#[test]
fn are_accepts_any_integer_width_for_colours_and_flags() {
    let mut g = full_are();
    for f in &mut g.root.fields {
        match f.label.as_str() {
            "SunAmbientColor" => f.value = Value::Int(0x1234),
            "SunFogOn" => f.value = Value::Dword(0),
            "CameraStyle" => f.value = Value::Byte(9),
            _ => {}
        }
    }
    let are = Are::from_gff(&g).unwrap();
    assert_eq!(are.sun_ambient, Some(0x1234));
    assert_eq!(are.sun_fog_on, Some(false));
    assert_eq!(are.camera_style, Some(9));
}

#[test]
fn are_colour_that_does_not_fit_u32_is_wrong_type() {
    let mut g = full_are();
    for f in &mut g.root.fields {
        if f.label == "SunDiffuseColor" {
            f.value = Value::Int(-1);
        }
    }
    assert!(matches!(
        errs(Are::from_gff(&g)),
        ViewError::WrongType {
            field: "SunDiffuseColor",
            ..
        }
    ));
}

#[test]
fn are_missing_required_and_wrong_types() {
    for label in ["Tag", "Name"] {
        let mut g = full_are();
        g.root.fields.retain(|f| f.label != label);
        match errs(Are::from_gff(&g)) {
            ViewError::MissingField { context, field } => {
                assert_eq!(context, "ARE");
                assert_eq!(field, label);
            }
            other => panic!("{other:?}"),
        }
    }
    let mut g = full_are();
    for f in &mut g.root.fields {
        if f.label == "SunFogNear" {
            f.value = Value::Int(5);
        }
    }
    assert_eq!(
        errs(Are::from_gff(&g)),
        ViewError::WrongType {
            context: "ARE".into(),
            field: "SunFogNear",
            expected: "float",
            found: "int",
        }
    );
    let mut g = full_are();
    for f in &mut g.root.fields {
        if f.label == "Rooms" {
            f.value = list(vec![entry(vec![("EnvAudio", Value::Int(1))])]);
        }
    }
    assert_eq!(
        errs(Are::from_gff(&g)),
        ViewError::MissingField {
            context: "Rooms[0]".into(),
            field: "RoomName",
        }
    );
}

#[test]
fn are_file_type_mismatch_is_a_note() {
    let mut g = full_are();
    g.file_type = FileType(*b"IFO ");
    let are = Are::from_gff(&g).unwrap();
    assert!(has_note(&are.notes, "ARE", ViewNoteKind::FileTypeMismatch));
}

// ---- blueprints ----------------------------------------------------------

const ALL_KINDS: [BlueprintKind; 8] = [
    BlueprintKind::Utc,
    BlueprintKind::Utp,
    BlueprintKind::Utd,
    BlueprintKind::Utw,
    BlueprintKind::Utt,
    BlueprintKind::Uts,
    BlueprintKind::Ute,
    BlueprintKind::Utm,
];

#[test]
fn blueprint_kind_tables() {
    let tags: Vec<[u8; 4]> = ALL_KINDS.iter().map(|k| k.file_type()).collect();
    assert_eq!(
        tags,
        vec![
            *b"UTC ", *b"UTP ", *b"UTD ", *b"UTW ", *b"UTT ", *b"UTS ", *b"UTE ", *b"UTM "
        ]
    );
    let exts: Vec<&str> = ALL_KINDS.iter().map(|k| k.extension()).collect();
    assert_eq!(
        exts,
        vec!["utc", "utp", "utd", "utw", "utt", "uts", "ute", "utm"]
    );
}

fn bp_gff(kind: BlueprintKind, fields: Vec<(&str, Value)>) -> Gff {
    let mut g = Gff::new(FileType(kind.file_type()));
    for (l, v) in fields {
        g.root.push(l, v);
    }
    g
}

#[test]
fn blueprint_utc_reads_resref_tag_name_appearance() {
    let g = bp_gff(
        BlueprintKind::Utc,
        vec![
            ("TemplateResRef", rr("N_Thing")),
            ("Tag", st("TAG")),
            ("FirstName", Value::LocString(loc(55, "a"))),
            ("Appearance_Type", Value::Word(12)),
            ("Extra", Value::Byte(1)),
        ],
    );
    let b = Blueprint::from_gff(&round_trip(&g), BlueprintKind::Utc).unwrap();
    assert_eq!(b.kind, BlueprintKind::Utc);
    assert_eq!(b.resref.as_deref(), Some("n_thing"));
    assert_eq!(b.tag.as_deref(), Some("TAG"));
    assert_eq!(b.name_strref, Some(55));
    assert_eq!(b.appearance, Some(12));
    assert!(b.geometry.is_empty());
    assert_eq!(b.fields.get("Extra"), Some(&Value::Byte(1)));
    assert!(b.notes.is_empty());
}

#[test]
fn blueprint_appearance_fields_per_kind() {
    let utp = bp_gff(
        BlueprintKind::Utp,
        vec![
            ("TemplateResRef", rr("p")),
            ("LocName", Value::LocString(loc(1, ""))),
            ("Appearance", Value::Dword(9)),
        ],
    );
    let b = Blueprint::from_gff(&utp, BlueprintKind::Utp).unwrap();
    assert_eq!((b.appearance, b.name_strref), (Some(9), Some(1)));

    let utd = bp_gff(
        BlueprintKind::Utd,
        vec![("TemplateResRef", rr("d")), ("GenericType", Value::Byte(4))],
    );
    let b = Blueprint::from_gff(&utd, BlueprintKind::Utd).unwrap();
    assert_eq!(b.appearance, Some(4));
    assert_eq!(b.name, None);
    assert_eq!(b.name_strref, None);

    let utw = bp_gff(BlueprintKind::Utw, vec![("TemplateResRef", rr("w"))]);
    assert_eq!(
        Blueprint::from_gff(&utw, BlueprintKind::Utw)
            .unwrap()
            .appearance,
        None
    );
    let utw = bp_gff(
        BlueprintKind::Utw,
        vec![("TemplateResRef", rr("w")), ("Appearance", Value::Byte(1))],
    );
    assert_eq!(
        Blueprint::from_gff(&utw, BlueprintKind::Utw)
            .unwrap()
            .appearance,
        Some(1)
    );

    for kind in [
        BlueprintKind::Utt,
        BlueprintKind::Uts,
        BlueprintKind::Ute,
        BlueprintKind::Utm,
    ] {
        let g = bp_gff(
            kind,
            vec![
                ("TemplateResRef", rr("x")),
                ("ResRef", rr("y")),
                ("Appearance", Value::Byte(1)),
            ],
        );
        let b = Blueprint::from_gff(&g, kind).unwrap();
        assert_eq!(b.appearance, None, "{kind:?}");
        let want = if kind == BlueprintKind::Utm { "y" } else { "x" };
        assert_eq!(b.resref.as_deref(), Some(want), "{kind:?}");
    }
}

#[test]
fn blueprint_required_appearance_is_missing_field() {
    for (kind, label) in [
        (BlueprintKind::Utc, "Appearance_Type"),
        (BlueprintKind::Utp, "Appearance"),
        (BlueprintKind::Utd, "GenericType"),
    ] {
        let g = bp_gff(kind, vec![("TemplateResRef", rr("x"))]);
        assert_eq!(
            errs(Blueprint::from_gff(&g, kind)),
            ViewError::MissingField {
                context: kind.extension().into(),
                field: label,
            }
        );
    }
}

#[test]
fn blueprint_name_prefers_localizedname_then_locname_then_firstname() {
    let g = bp_gff(
        BlueprintKind::Utt,
        vec![
            ("FirstName", Value::LocString(loc(3, ""))),
            ("LocName", Value::LocString(loc(2, ""))),
            ("LocalizedName", Value::LocString(loc(1, ""))),
        ],
    );
    let b = Blueprint::from_gff(&g, BlueprintKind::Utt).unwrap();
    assert_eq!(b.name_strref, Some(1));
    let g = bp_gff(
        BlueprintKind::Utt,
        vec![
            ("FirstName", Value::LocString(loc(3, ""))),
            ("LocName", Value::LocString(loc(2, ""))),
        ],
    );
    assert_eq!(
        Blueprint::from_gff(&g, BlueprintKind::Utt)
            .unwrap()
            .name_strref,
        Some(2)
    );
    // The name with no talk-table reference has no strref.
    let g = bp_gff(
        BlueprintKind::Utt,
        vec![("LocalizedName", Value::LocString(LocString::default()))],
    );
    let b = Blueprint::from_gff(&g, BlueprintKind::Utt).unwrap();
    assert!(b.name.is_some());
    assert_eq!(b.name_strref, None);
}

#[test]
fn blueprint_geometry_reads_both_spellings() {
    let utt = bp_gff(
        BlueprintKind::Utt,
        vec![(
            "Geometry",
            list(vec![
                entry(vec![
                    ("PointX", Value::Float(1.0)),
                    ("PointY", Value::Float(2.0)),
                    ("PointZ", Value::Float(3.0)),
                ]),
                entry(vec![
                    ("PointX", Value::Float(4.0)),
                    ("PointY", Value::Float(5.0)),
                    ("PointZ", Value::Float(6.0)),
                ]),
            ]),
        )],
    );
    let b = Blueprint::from_gff(&round_trip(&utt), BlueprintKind::Utt).unwrap();
    assert_eq!(b.geometry, vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);

    let ute = bp_gff(
        BlueprintKind::Ute,
        vec![(
            "Geometry",
            list(vec![entry(vec![
                ("X", Value::Float(1.0)),
                ("Y", Value::Float(2.0)),
                ("Z", Value::Float(3.0)),
            ])]),
        )],
    );
    let b = Blueprint::from_gff(&ute, BlueprintKind::Ute).unwrap();
    assert_eq!(b.geometry, vec![[1.0, 2.0, 3.0]]);

    let bad = bp_gff(
        BlueprintKind::Ute,
        vec![(
            "Geometry",
            list(vec![entry(vec![("X", Value::Float(1.0))])]),
        )],
    );
    assert_eq!(
        errs(Blueprint::from_gff(&bad, BlueprintKind::Ute)),
        ViewError::MissingField {
            context: "ute.Geometry[0]".into(),
            field: "Y",
        }
    );
}

#[test]
fn blueprint_empty_resref_note_and_wrong_types() {
    let g = bp_gff(BlueprintKind::Utw, vec![("TemplateResRef", rr(""))]);
    let b = Blueprint::from_gff(&g, BlueprintKind::Utw).unwrap();
    assert_eq!(b.resref, None);
    assert!(has_note(&b.notes, "utw", ViewNoteKind::EmptyTemplate));

    let g = bp_gff(BlueprintKind::Utw, vec![]);
    let b = Blueprint::from_gff(&g, BlueprintKind::Utw).unwrap();
    assert_eq!(b.resref, None);
    assert!(b.notes.is_empty(), "an absent resref is not an empty one");

    let g = bp_gff(BlueprintKind::Utw, vec![("Tag", Value::Int(3))]);
    assert!(matches!(
        errs(Blueprint::from_gff(&g, BlueprintKind::Utw)),
        ViewError::WrongType {
            field: "Tag",
            expected: "cexostring",
            ..
        }
    ));
    let g = bp_gff(BlueprintKind::Utw, vec![("LocalizedName", st("x"))]);
    assert!(matches!(
        errs(Blueprint::from_gff(&g, BlueprintKind::Utw)),
        ViewError::WrongType {
            field: "LocalizedName",
            ..
        }
    ));
}

#[test]
fn blueprint_file_type_mismatch_is_a_note() {
    let g = bp_gff(BlueprintKind::Utp, vec![("Appearance", Value::Dword(1))]);
    let b = Blueprint::from_gff(&g, BlueprintKind::Utw).unwrap();
    assert!(has_note(&b.notes, "utw", ViewNoteKind::FileTypeMismatch));
}

// ---- never panic ---------------------------------------------------------

fn run_every_view(g: &Gff) {
    let _ = Git::from_gff(g);
    let _ = Are::from_gff(g);
    let _ = Ifo::from_gff(g);
    for k in ALL_KINDS {
        let _ = Blueprint::from_gff(g, k);
    }
}

const LABELS: &[&str] = &[
    "Creature List",
    "Door List",
    "Placeable List",
    "WaypointList",
    "TriggerList",
    "SoundList",
    "Encounter List",
    "StoreList",
    "CameraList",
    "AreaProperties",
    "TemplateResRef",
    "ResRef",
    "Tag",
    "XPosition",
    "YPosition",
    "ZPosition",
    "X",
    "Y",
    "Z",
    "XOrientation",
    "YOrientation",
    "Bearing",
    "Position",
    "Orientation",
    "Geometry",
    "SpawnPointList",
    "PointX",
    "PointY",
    "PointZ",
    "Mod_Entry_Area",
    "Mod_Entry_X",
    "Mod_Entry_Y",
    "Mod_Entry_Z",
    "Mod_Entry_Dir_X",
    "Mod_Entry_Dir_Y",
    "Mod_Area_list",
    "Area_Name",
    "Mod_Tag",
    "Mod_Name",
    "Name",
    "Rooms",
    "RoomName",
    "EnvAudio",
    "AmbientScale",
    "ForceRating",
    "SunAmbientColor",
    "SunDiffuseColor",
    "DynAmbientColor",
    "SunFogColor",
    "SunFogOn",
    "SunFogNear",
    "SunFogFar",
    "CameraStyle",
    "DefaultEnvMap",
    "Grass_TexName",
    "Grass_Density",
    "WindPower",
    "LocalizedName",
    "LocName",
    "FirstName",
    "Appearance",
    "Appearance_Type",
    "GenericType",
];

fn label() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => proptest::sample::select(LABELS).prop_map(str::to_owned),
        1 => "[A-Za-z_]{1,8}",
    ]
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<u8>().prop_map(Value::Byte),
        any::<i16>().prop_map(Value::Short),
        any::<u32>().prop_map(Value::Dword),
        any::<i32>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::Dword64),
        any::<i64>().prop_map(Value::Int64),
        any::<u32>().prop_map(|b| Value::Float(f32::from_bits(b))),
        any::<u64>().prop_map(|b| Value::Double(f64::from_bits(b))),
        "[a-zA-Z0-9_]{0,10}".prop_map(Value::ExoString),
        "[a-zA-Z0-9_]{0,10}".prop_map(|s| Value::ResRef(ResRef::new(&s))),
        (proptest::option::of(any::<u32>()), "[a-z]{0,5}").prop_map(|(strref, text)| {
            Value::LocString(LocString {
                strref,
                substrings: vec![LocSubstring { id: 0, text }],
            })
        }),
        any::<[u32; 3]>().prop_map(|a| Value::Vector(a.map(f32::from_bits))),
        any::<[u32; 4]>().prop_map(|a| Value::Orientation(a.map(f32::from_bits))),
        any::<u32>().prop_map(Value::StrRef),
    ]
}

fn structure() -> impl Strategy<Value = Struct> {
    let leaf_struct = vec((label(), leaf()), 0..6).prop_map(|fields| {
        let mut s = Struct::new(0);
        for (l, v) in fields {
            s.push(l, v);
        }
        s
    });
    leaf_struct.prop_recursive(3, 40, 6, |inner| {
        vec(
            (
                label(),
                prop_oneof![
                    3 => leaf(),
                    2 => vec(inner.clone(), 0..4).prop_map(Value::List),
                    1 => inner.prop_map(|s| Value::Struct(Box::new(s))),
                ],
            ),
            0..8,
        )
        .prop_map(|fields| {
            let mut s = Struct::new(0);
            for (l, v) in fields {
                s.push(l, v);
            }
            s
        })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn views_never_panic_on_parsed_arbitrary_bytes(bytes in vec(any::<u8>(), 0..2048)) {
        if let Ok(g) = Gff::parse(&bytes) {
            run_every_view(&g);
        }
    }

    #[test]
    fn views_never_panic_on_mutated_valid_files(
        which in 0usize..3,
        flips in vec((any::<usize>(), any::<u8>()), 0..8),
    ) {
        let g = match which {
            0 => full_git(),
            1 => full_ifo(),
            _ => full_are(),
        };
        let mut bytes = g.to_bytes().unwrap();
        for (at, v) in flips {
            let i = at % bytes.len();
            bytes[i] = v;
        }
        if let Ok(g) = Gff::parse(&bytes) {
            run_every_view(&g);
        }
    }

    #[test]
    fn views_never_panic_on_random_structs_with_known_labels(
        root in structure(),
        tag in proptest::sample::select(vec![*b"GIT ", *b"ARE ", *b"IFO ", *b"UTC ", *b"UTM ", *b"XXXX"]),
    ) {
        let g = Gff { file_type: FileType(tag), root };
        run_every_view(&g);
        // The writer and the views agree on what a file is.
        if let Ok(bytes) = g.to_bytes() {
            let again = Gff::parse(&bytes).unwrap();
            run_every_view(&again);
        }
    }

    #[test]
    fn git_object_count_matches_the_lists(counts in vec(0usize..4, 9)) {
        let mut g = gff(b"GIT ");
        let mut total = 0;
        for (kind, n) in GitKind::ALL.iter().zip(&counts) {
            let mut entries = Vec::new();
            for i in 0..*n {
                let f = i as f32;
                entries.push(match kind {
                    GitKind::Door | GitKind::Placeable =>
                        door("d", "t", [f, f, f], f),
                    GitKind::Camera =>
                        entry(vec![("Position", Value::Vector([f, f, f]))]),
                    GitKind::Store => with_pos("XPosition", [f; 3], vec![("ResRef", rr("s"))]),
                    _ => with_pos("XPosition", [f; 3], vec![("TemplateResRef", rr("t"))]),
                });
            }
            total += n;
            g.root.push(kind.list_label(), list(entries));
        }
        let git = Git::from_gff(&round_trip(&g)).unwrap();
        prop_assert_eq!(git.objects.len(), total);
        for (kind, n) in GitKind::ALL.iter().zip(&counts) {
            prop_assert_eq!(git.count(*kind), *n);
        }
        // Objects are sorted by (kind, index).
        let keys: Vec<_> = git.objects.iter().map(|o| (o.kind, o.index)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        prop_assert_eq!(keys, sorted);
    }
}

#[test]
fn git_empty_entry_struct_is_skipped_with_a_note_and_later_entries_keep_their_index() {
    for list_label in [
        "Creature List",
        "TriggerList",
        "Placeable List",
        "CameraList",
    ] {
        let mut g = gff(b"GIT ");
        let style = match list_label {
            "Placeable List" => "X",
            _ => "XPosition",
        };
        let real = || match list_label {
            "CameraList" => entry(vec![("Position", Value::Vector([0.0; 3]))]),
            _ => with_pos(style, [0.0; 3], vec![("TemplateResRef", rr("ok"))]),
        };
        g.root
            .push(list_label, list(vec![real(), entry(vec![]), real()]));
        let git = Git::from_gff(&round_trip(&g)).unwrap_or_else(|e| panic!("{list_label}: {e}"));
        let indices: Vec<usize> = git.objects.iter().map(|o| o.index).collect();
        assert_eq!(indices, vec![0, 2], "{list_label}");
        assert!(
            has_note(
                &git.notes,
                &format!("{list_label}[1]"),
                ViewNoteKind::EmptyEntry
            ),
            "{list_label}"
        );
    }
}

#[test]
fn git_entry_with_some_fields_but_no_template_is_still_an_error() {
    let mut g = gff(b"GIT ");
    g.root.push(
        "TriggerList",
        list(vec![with_pos("XPosition", [0.0; 3], vec![])]),
    );
    assert!(matches!(
        errs(Git::from_gff(&g)),
        ViewError::MissingField { .. }
    ));
}
