// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! GFF writer tests: exact layouts against hand-assembled tables, round trips
//! for every field type, and refusal of unrepresentable models.

mod common;

use common::{Raw, le32};
use cotoroid_formats::gff::{
    Field, FileType, Gff, GffError, LocString, LocSubstring, MAX_DEPTH, ResRef, Struct, Value,
};

fn ft(tag: &str) -> FileType {
    FileType::from_tag(tag).unwrap()
}

#[test]
fn single_byte_field_matches_the_hand_built_file() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("Tag", Value::Byte(42));
    let expected = Raw::with_root_fields(b"UTC ", &[(0, "Tag", 42)]).build();
    assert_eq!(g.to_bytes().unwrap(), expected);
}

#[test]
fn layout_is_depth_first() {
    // root { A: byte 1, S: struct { B: byte 2, L: list [ {C: byte 3}, {} ] }, D: byte 4 }
    let mut item1 = Struct::new(7);
    item1.push("C", Value::Byte(3));
    let item2 = Struct::new(8);
    let mut s = Struct::new(5);
    s.push("B", Value::Byte(2));
    s.push("L", Value::List(vec![item1, item2]));
    let mut g = Gff::new(ft("TST "));
    g.root.id = 9;
    g.root.push("A", Value::Byte(1));
    g.root.push("S", Value::Struct(Box::new(s)));
    g.root.push("D", Value::Byte(4));

    let mut raw = Raw::new(b"TST ");
    raw.labels = ["A", "S", "B", "L", "C", "D"]
        .iter()
        .map(|l| l.as_bytes().to_vec())
        .collect();
    // Fields in visit order: A, S, B, L, C, D.
    raw.fields = vec![
        (0, 0, 1),
        (14, 1, 1),
        (0, 2, 2),
        (15, 3, 0),
        (0, 4, 3),
        (0, 5, 4),
    ];
    raw.field_indices = vec![0, 1, 5, 2, 3];
    raw.structs = vec![(9, 0, 3), (5, 12, 2), (7, 4, 1), (8, 0xFFFF_FFFF, 0)];
    raw.list_indices = vec![2, 2, 3];
    assert_eq!(g.to_bytes().unwrap(), raw.build());
}

fn all_types_model() -> Gff {
    let mut s = Struct::new(1);
    s.push("Inner", Value::Int(-3));
    let mut item = Struct::new(2);
    item.push("N", Value::Dword(77));
    let mut g = Gff::new(ft("GFF "));
    let r = &mut g.root;
    r.push("Byte", Value::Byte(255));
    r.push("Char", Value::Char(-128));
    r.push("Word", Value::Word(65535));
    r.push("Short", Value::Short(-32768));
    r.push("Dword", Value::Dword(u32::MAX));
    r.push("Int", Value::Int(i32::MIN));
    r.push("Dword64", Value::Dword64(u64::MAX));
    r.push("Int64", Value::Int64(i64::MIN));
    r.push("Float", Value::Float(-0.0));
    r.push("NaN", Value::Float(f32::from_bits(0x7FC0_1234)));
    r.push(
        "Double",
        Value::Double(f64::from_bits(0x7FF8_0000_0000_0001)),
    );
    r.push(
        "Str",
        Value::ExoString("caf\u{e9} \u{2019}quoted\u{2019}\0end".into()),
    );
    r.push("ResRef", Value::ResRef(ResRef::new("Some_Res")));
    r.push(
        "Loc",
        Value::LocString(LocString {
            strref: Some(42),
            substrings: vec![
                LocSubstring {
                    id: 0,
                    text: "Hello".into(),
                },
                LocSubstring {
                    id: 3,
                    text: "Gr\u{fc}\u{df}e".into(),
                },
            ],
        }),
    );
    r.push(
        "NoRef",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![],
        }),
    );
    r.push("Void", Value::Void(vec![0, 1, 2, 255]));
    r.push("Struct", Value::Struct(Box::new(s)));
    r.push("List", Value::List(vec![item, Struct::new(3)]));
    r.push("Empty", Value::List(vec![]));
    r.push("Orient", Value::Orientation([1.0, 0.0, -0.5, f32::NAN]));
    r.push("Vector", Value::Vector([1.5, -2.5, 1e30]));
    r.push("StrRef", Value::StrRef(0x0100_0001));
    g
}

#[test]
fn every_field_type_round_trips() {
    let g = all_types_model();
    let bytes = g.to_bytes().unwrap();
    let back = Gff::parse(&bytes).unwrap();
    assert_eq!(back, g);
    // And the writer is a fixed point on its own output.
    assert_eq!(back.to_bytes().unwrap(), bytes);
}

#[test]
fn field_data_encodings_are_exact() {
    let mut g = Gff::new(ft("TST "));
    g.root.push("S", Value::ExoString("ab".into()));
    g.root.push("R", Value::ResRef(ResRef::new("AbC")));
    g.root.push(
        "L",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 1,
                text: "x".into(),
            }],
        }),
    );
    g.root.push("V", Value::Void(vec![9]));
    g.root.push("D", Value::Double(1.0));

    let mut fd = Vec::new();
    fd.extend_from_slice(&le32(2));
    fd.extend_from_slice(b"ab");
    fd.extend_from_slice(&[3]);
    fd.extend_from_slice(b"abc");
    // total = strref(4) + count(4) + id(4) + len(4) + text(1) = 17
    fd.extend_from_slice(&le32(17));
    fd.extend_from_slice(&le32(0xFFFF_FFFF));
    fd.extend_from_slice(&le32(1));
    fd.extend_from_slice(&le32(1));
    fd.extend_from_slice(&le32(1));
    fd.push(b'x');
    fd.extend_from_slice(&le32(1));
    fd.push(9);
    fd.extend_from_slice(&1.0f64.to_le_bytes());
    let offsets = [0u32, 6, 10, 31, 36];

    let mut raw = Raw::new(b"TST ");
    raw.labels = ["S", "R", "L", "V", "D"]
        .iter()
        .map(|l| l.as_bytes().to_vec())
        .collect();
    let types = [10u32, 11, 12, 13, 9];
    for i in 0..5 {
        raw.fields
            .push((types[i], u32::try_from(i).unwrap(), offsets[i]));
    }
    raw.field_data = fd;
    raw.field_indices = vec![0, 1, 2, 3, 4];
    raw.structs = vec![(0xFFFF_FFFF, 0, 5)];
    assert_eq!(g.to_bytes().unwrap(), raw.build());
}

#[test]
fn signed_small_types_are_sign_extended_in_the_slot() {
    let mut g = Gff::new(ft("TST "));
    g.root.push("C", Value::Char(-2));
    g.root.push("S", Value::Short(-2));
    let expected =
        Raw::with_root_fields(b"TST ", &[(1, "C", 0xFFFF_FFFE), (3, "S", 0xFFFF_FFFE)]).build();
    assert_eq!(g.to_bytes().unwrap(), expected);
}

#[test]
fn labels_are_shared_and_ordered_by_first_use() {
    let mut inner = Struct::new(0);
    inner.push("Tag", Value::Byte(1));
    let mut g = Gff::new(ft("TST "));
    g.root.push("Tag", Value::Byte(0));
    g.root.push("Child", Value::Struct(Box::new(inner)));
    g.root.push("Tag", Value::Byte(2)); // a duplicate label inside one struct
    let bytes = g.to_bytes().unwrap();
    // Two distinct labels (Tag, Child) although Tag is used three times.
    let label_count = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
    assert_eq!(label_count, 2);
    let back = Gff::parse(&bytes).unwrap();
    assert_eq!(back, g, "duplicate labels survive");
}

#[test]
fn sixteen_byte_label_round_trips() {
    let mut g = Gff::new(ft("TST "));
    g.root.push("ABCDEFGHIJKLMNOP", Value::Byte(1));
    g.root.push("", Value::Byte(2));
    let back = Gff::parse(&g.to_bytes().unwrap()).unwrap();
    assert_eq!(back, g);
}

#[test]
fn resref_normalisation_is_the_documented_round_trip_loss() {
    // A file written elsewhere with a mixed-case resref...
    let mut fd = vec![5];
    fd.extend_from_slice(b"MiXeD");
    let mut raw = Raw::with_root_fields(b"TST ", &[(11, "R", 0)]);
    raw.field_data = fd;
    let original = raw.build();
    let g = Gff::parse(&original).unwrap();
    let rewritten = g.to_bytes().unwrap();
    // ...comes back lowercase, so the bytes differ in exactly the case.
    assert_ne!(rewritten, original);
    assert_eq!(rewritten.len(), original.len());
    assert!(
        rewritten
            .iter()
            .zip(&original)
            .all(|(a, b)| a == b || a.eq_ignore_ascii_case(b))
    );
    assert_eq!(Gff::parse(&rewritten).unwrap(), g);
    // Non-ASCII characters are not touched by normalisation.
    assert_eq!(ResRef::new("\u{c9}A").as_str(), "\u{c9}a");
}

#[test]
fn rejects_unrepresentable_models() {
    let wrap = |label: &str, v: Value| {
        let mut g = Gff::new(ft("TST "));
        g.root.push(label, v);
        g.to_bytes()
    };
    assert_eq!(
        wrap("ABCDEFGHIJKLMNOPQ", Value::Byte(0)),
        Err(GffError::LabelTooLong)
    );
    assert!(matches!(
        wrap("A\0B", Value::Byte(0)),
        Err(GffError::Unwritable { what: "label", .. })
    ));
    assert!(matches!(
        wrap("\u{4e2d}", Value::Byte(0)),
        Err(GffError::Unwritable { .. })
    ));
    assert!(matches!(
        wrap("A", Value::ExoString("\u{4e2d}".into())),
        Err(GffError::Unwritable { .. })
    ));
    assert_eq!(
        wrap("A", Value::ResRef(ResRef::new(&"a".repeat(256)))),
        Err(GffError::ResRefTooLong)
    );
    assert!(wrap("A", Value::ResRef(ResRef::new(&"a".repeat(255)))).is_ok());
    assert!(matches!(
        wrap(
            "A",
            Value::LocString(LocString {
                strref: None,
                substrings: vec![LocSubstring {
                    id: 0,
                    text: "\u{4e2d}".into()
                }]
            })
        ),
        Err(GffError::Unwritable { .. })
    ));
}

fn nested(levels: usize) -> Gff {
    let mut inner = Struct::new(0);
    for _ in 0..levels {
        let mut outer = Struct::new(0);
        outer
            .fields
            .push(Field::new("N", Value::Struct(Box::new(inner))));
        inner = outer;
    }
    Gff {
        file_type: ft("TST "),
        root: inner,
    }
}

#[test]
fn writer_depth_limit_matches_the_reader() {
    let ok = nested(MAX_DEPTH).to_bytes().unwrap();
    assert!(Gff::parse(&ok).is_ok());
    assert_eq!(
        nested(MAX_DEPTH + 1).to_bytes(),
        Err(GffError::DepthExceeded)
    );
}

#[test]
fn empty_model_round_trips() {
    let g = Gff::new(ft("TST "));
    let bytes = g.to_bytes().unwrap();
    assert_eq!(bytes.len(), 56 + 12);
    assert_eq!(Gff::parse(&bytes).unwrap(), g);
}
