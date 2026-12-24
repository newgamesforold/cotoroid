// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `inspect git|are|ifo` run against synthetic files: shape and counts only,
//! never a tag, resref, name or coordinate.

use std::path::Path;
use std::process::{Command, Output};

use cotoroid_formats::gff::{FileType, Gff, LocString, ResRef, Struct, Value};

fn run(kind: &str, path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .args(["inspect", kind])
        .arg(path)
        .output()
        .expect("run cotoroid-cli")
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn entry(fields: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(0);
    for (l, v) in fields {
        s.push(l, v);
    }
    s
}

fn rr(s: &str) -> Value {
    Value::ResRef(ResRef::new(s))
}

fn sample_git() -> Vec<u8> {
    let pos = |x: f32| {
        vec![
            ("XPosition", Value::Float(x)),
            ("YPosition", Value::Float(777.25)),
            ("ZPosition", Value::Float(0.0)),
        ]
    };
    let mut creature = entry(pos(123.456));
    creature.push("TemplateResRef", rr("secret_creature"));
    creature.push("XOrientation", Value::Float(0.0));
    creature.push("YOrientation", Value::Float(1.0));
    let mut door = entry(vec![
        ("X", Value::Float(1.0)),
        ("Y", Value::Float(2.0)),
        ("Z", Value::Float(3.0)),
        ("TemplateResRef", rr("secret_door")),
        ("Tag", Value::ExoString("secret_tag".into())),
        ("Bearing", Value::Float(1.5)),
    ]);
    door.push("Extra", Value::Byte(1));
    let mut trigger = entry(pos(5.0));
    trigger.push("TemplateResRef", rr("secret_trigger"));
    trigger.push(
        "Geometry",
        Value::List(
            (0..3)
                .map(|i| {
                    entry(vec![
                        ("PointX", Value::Float(i as f32)),
                        ("PointY", Value::Float(0.0)),
                        ("PointZ", Value::Float(0.0)),
                    ])
                })
                .collect(),
        ),
    );
    // No orientation: counted as a note.
    let mut g = Gff::new(FileType(*b"GIT "));
    g.root.push("Creature List", Value::List(vec![creature]));
    g.root.push("Door List", Value::List(vec![door]));
    g.root.push("TriggerList", Value::List(vec![trigger]));
    g.root.push(
        "AreaProperties",
        Value::Struct(Box::new(entry(vec![("MusicDay", Value::Int(1))]))),
    );
    g.to_bytes().unwrap()
}

fn sample_are() -> Vec<u8> {
    let mut g = Gff::new(FileType(*b"ARE "));
    g.root
        .push("Tag", Value::ExoString("secret_area_tag".into()));
    g.root.push("Name", Value::LocString(LocString::default()));
    g.root.push("SunFogOn", Value::Byte(1));
    g.root.push("SunFogNear", Value::Float(31.5));
    g.root.push(
        "Rooms",
        Value::List(vec![
            entry(vec![
                ("RoomName", Value::ExoString("secret_room".into())),
                ("EnvAudio", Value::Int(4)),
            ]),
            entry(vec![("RoomName", Value::ExoString("other_room".into()))]),
        ]),
    );
    g.to_bytes().unwrap()
}

fn sample_ifo() -> Vec<u8> {
    let mut g = Gff::new(FileType(*b"IFO "));
    g.root.push("Mod_Entry_Area", rr("secret_area"));
    g.root.push("Mod_Entry_X", Value::Float(98.76));
    g.root.push("Mod_Entry_Y", Value::Float(1.0));
    g.root.push("Mod_Entry_Z", Value::Float(2.0));
    g.root.push("Mod_Entry_Dir_X", Value::Float(0.0));
    g.root.push("Mod_Entry_Dir_Y", Value::Float(1.0));
    g.root.push(
        "Mod_Area_list",
        Value::List(vec![
            entry(vec![("Area_Name", rr("secret_area"))]),
            entry(vec![("Area_Name", rr("secret_two"))]),
        ]),
    );
    g.root
        .push("Mod_Tag", Value::ExoString("secret_mod".into()));
    g.to_bytes().unwrap()
}

fn write_and_run(kind: &str, name: &str, bytes: &[u8]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    std::fs::write(&file, bytes).unwrap();
    run(kind, &file)
}

fn assert_no_content(text: &str) {
    for secret in [
        "secret",
        "other_room",
        "123.456",
        "777.25",
        "98.76",
        "31.5",
        "MusicDay",
    ] {
        assert!(!text.contains(secret), "leaked {secret:?} in:\n{text}");
    }
}

#[test]
fn inspect_git_prints_counts_only() {
    let out = write_and_run("git", "a.git", &sample_git());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    for line in [
        "format: git",
        "objects: 3",
        "kind.creature: 1",
        "kind.door: 1",
        "kind.trigger: 1",
        "kind.camera: 0",
        "with_template: 3",
        "with_tag: 1",
        "orientation.none: 1",
        "orientation.bearing: 1",
        "orientation.vector: 1",
        "orientation.quaternion: 0",
        "geometry_vertices: 3",
        "spawn_points: 0",
        "area_properties: yes",
        "other_fields: 0",
        "notes: 1",
        "note.MissingOrientation: 1",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing {line:?} in:\n{text}"
        );
    }
    assert_no_content(&text);
}

#[test]
fn inspect_are_prints_counts_and_field_names_only() {
    let out = write_and_run("are", "a.are", &sample_are());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    for line in [
        "format: are",
        "rooms: 2",
        "rooms_with_env_audio: 1",
        "rooms_with_ambient_scale: 0",
        "optional_fields_present: 2",
        "field.SunFogOn: yes",
        "field.SunFogNear: yes",
        "field.SunFogFar: no",
        "field.DefaultEnvMap: no",
        "notes: 0",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing {line:?} in:\n{text}"
        );
    }
    assert_no_content(&text);
}

#[test]
fn inspect_ifo_prints_counts_and_presence_only() {
    let out = write_and_run("ifo", "module.ifo", &sample_ifo());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    for line in [
        "format: ifo",
        "areas: 2",
        "entry_area: yes",
        "entry_position: yes",
        "entry_direction: yes",
        "tag: yes",
        "name: no",
        "notes: 0",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing {line:?} in:\n{text}"
        );
    }
    assert_no_content(&text);
}

#[test]
fn inspect_views_fail_cleanly_on_bad_input() {
    // Not a GFF at all.
    let out = write_and_run("git", "junk.git", b"not a gff file");
    assert!(!out.status.success());
    // A GFF that is not a usable IFO: the error names the field, not content.
    let mut g = Gff::new(FileType(*b"IFO "));
    g.root
        .push("Mod_Tag", Value::ExoString("secret_mod".into()));
    let out = write_and_run("ifo", "module.ifo", &g.to_bytes().unwrap());
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(err.contains("Mod_Entry_Area"), "{err}");
    assert!(!err.contains("secret_mod"), "{err}");
}
