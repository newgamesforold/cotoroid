// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! GFF reader tests on hand-assembled bytes.

mod common;

use common::{Raw, le32};
use cotoroid_formats::gff::{FileType, Gff, GffError, LocSubstring, MAX_DEPTH, Value};

const TST: &[u8; 4] = b"TST ";

/// Parse a file whose root has one field of type `ty` holding `data`, with the
/// given field-data section.
fn one(ty: u32, data: u32, field_data: &[u8]) -> Result<Gff, GffError> {
    let mut raw = Raw::with_root_fields(TST, &[(ty, "Val", data)]);
    raw.field_data = field_data.to_vec();
    Gff::parse(&raw.build())
}

fn value_of(g: &Gff) -> &Value {
    g.root.get("Val").expect("field Val")
}

fn with_len(bytes: &[u8]) -> Vec<u8> {
    let mut v = le32(u32::try_from(bytes.len()).unwrap()).to_vec();
    v.extend_from_slice(bytes);
    v
}

#[test]
fn minimal_literal_file() {
    let mut b: Vec<u8> = Vec::new();
    b.extend_from_slice(b"UTC V3.2");
    // struct 56/1, field 68/1, label 80/1, data 96/0, indices 96/0, lists 96/0
    for v in [56u32, 1, 68, 1, 80, 1, 96, 0, 96, 0, 96, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // struct 0: id 0xFFFFFFFF, field index 0, one field
    for v in [0xFFFF_FFFFu32, 0, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // field 0: type BYTE, label 0, value 42
    for v in [0u32, 0, 42] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"Tag\0\0\0\0\0\0\0\0\0\0\0\0\0");
    assert_eq!(b.len(), 96);

    let g = Gff::parse(&b).unwrap();
    assert_eq!(g.file_type, FileType(*b"UTC "));
    assert_eq!(g.root.id, u32::MAX);
    assert_eq!(g.root.fields.len(), 1);
    assert_eq!(g.root.fields[0].label, "Tag");
    assert_eq!(g.root.get_byte("Tag"), Some(42));
}

#[test]
fn file_type_is_not_restricted() {
    let b = Raw::new(b"ZZ\x01 ").build();
    // No structs: not a valid file, but the type tag is not what is rejected.
    assert_eq!(Gff::parse(&b), Err(GffError::NoRoot));
}

#[test]
fn byte_char_word_short() {
    let g = one(0, 0xFFFF_FF2A, &[]).unwrap();
    assert_eq!(*value_of(&g), Value::Byte(0x2A), "only the low byte counts");
    let g = one(1, 0x0000_00FE, &[]).unwrap();
    assert_eq!(*value_of(&g), Value::Char(-2));
    let g = one(1, 0xFFFF_FFFE, &[]).unwrap();
    assert_eq!(
        *value_of(&g),
        Value::Char(-2),
        "sign-extended form reads the same"
    );
    let g = one(2, 0x0000_BEEF, &[]).unwrap();
    assert_eq!(*value_of(&g), Value::Word(0xBEEF));
    let g = one(3, 0x0000_8000, &[]).unwrap();
    assert_eq!(*value_of(&g), Value::Short(i16::MIN));
}

#[test]
fn dword_int_float() {
    assert_eq!(
        *value_of(&one(4, 0xDEAD_BEEF, &[]).unwrap()),
        Value::Dword(0xDEAD_BEEF)
    );
    assert_eq!(
        *value_of(&one(5, 0xFFFF_FFFF, &[]).unwrap()),
        Value::Int(-1)
    );
    assert_eq!(
        *value_of(&one(8, 0x3FC0_0000, &[]).unwrap()),
        Value::Float(1.5)
    );
}

#[test]
fn nan_float_keeps_its_bits() {
    let g = one(8, 0x7FC0_1234, &[]).unwrap();
    assert_eq!(*value_of(&g), Value::Float(f32::from_bits(0x7FC0_1234)));
    assert_ne!(*value_of(&g), Value::Float(f32::from_bits(0x7FC0_0000)));
}

#[test]
fn wide_integers_and_double() {
    let mut fd = Vec::new();
    fd.extend_from_slice(&0x0123_4567_89AB_CDEFu64.to_le_bytes());
    assert_eq!(
        *value_of(&one(6, 0, &fd).unwrap()),
        Value::Dword64(0x0123_4567_89AB_CDEF)
    );
    let mut fd = vec![0xAA; 3];
    fd.extend_from_slice(&(-5i64).to_le_bytes());
    assert_eq!(*value_of(&one(7, 3, &fd).unwrap()), Value::Int64(-5));
    let fd = 2.5f64.to_le_bytes();
    assert_eq!(*value_of(&one(9, 0, &fd).unwrap()), Value::Double(2.5));
}

#[test]
fn exo_string_and_cp1252() {
    let g = one(10, 0, &with_len(b"Hello")).unwrap();
    assert_eq!(g.root.get_string("Val"), Some("Hello"));
    // 0x92 is a right single quote in Windows-1252; 0xE9 is e-acute.
    let g = one(10, 0, &with_len(&[b'a', 0x92, 0xE9])).unwrap();
    assert_eq!(g.root.get_string("Val"), Some("a\u{2019}\u{e9}"));
    let g = one(10, 0, &with_len(b"")).unwrap();
    assert_eq!(g.root.get_string("Val"), Some(""));
    // Embedded NUL is kept, not treated as a terminator.
    let g = one(10, 0, &with_len(b"a\0b")).unwrap();
    assert_eq!(g.root.get_string("Val"), Some("a\0b"));
}

#[test]
fn resref_is_lowercased() {
    let mut fd = vec![5];
    fd.extend_from_slice(b"MiXeD");
    let g = one(11, 0, &fd).unwrap();
    assert_eq!(g.root.get_resref("Val").unwrap().as_str(), "mixed");
    let g = one(11, 0, &[0]).unwrap();
    assert!(g.root.get_resref("Val").unwrap().is_empty());
}

fn locstring_bytes(strref: u32, subs: &[(u32, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&le32(strref));
    body.extend_from_slice(&le32(u32::try_from(subs.len()).unwrap()));
    for (id, text) in subs {
        body.extend_from_slice(&le32(*id));
        body.extend_from_slice(&le32(u32::try_from(text.len()).unwrap()));
        body.extend_from_slice(text);
    }
    with_len(&body)
}

#[test]
fn locstring_variants() {
    // StrRef only.
    let g = one(12, 0, &locstring_bytes(1234, &[])).unwrap();
    let l = g.root.get_locstring("Val").unwrap();
    assert_eq!(l.strref, Some(1234));
    assert!(l.substrings.is_empty());

    // No StrRef (-1), two substrings: English male (id 0), English female (id 1).
    let g = one(
        12,
        0,
        &locstring_bytes(0xFFFF_FFFF, &[(0, b"Hi"), (1, b"Hey")]),
    )
    .unwrap();
    let l = g.root.get_locstring("Val").unwrap();
    assert_eq!(l.strref, None);
    assert_eq!(
        l.substrings,
        vec![
            LocSubstring {
                id: 0,
                text: "Hi".into()
            },
            LocSubstring {
                id: 1,
                text: "Hey".into()
            }
        ]
    );
    assert_eq!(l.substrings[1].language(), 0);
    assert_eq!(l.substrings[1].gender(), 1);

    // Language 3 (German) female => id 7; bytes kept via the bijective table.
    let g = one(12, 0, &locstring_bytes(5, &[(7, &[0xFC, 0x81])])).unwrap();
    let l = g.root.get_locstring("Val").unwrap();
    assert_eq!(l.substrings[0].language(), 3);
    assert_eq!(l.substrings[0].gender(), 1);
    assert_eq!(l.substrings[0].text, "\u{fc}\u{81}");
}

#[test]
fn locstring_with_slack_inside_total_is_accepted() {
    let mut bytes = locstring_bytes(7, &[(0, b"x")]);
    // Grow the declared total by 3 and append 3 padding bytes.
    let total = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) + 3;
    bytes[..4].copy_from_slice(&total.to_le_bytes());
    bytes.extend_from_slice(&[0, 0, 0]);
    let g = one(12, 0, &bytes).unwrap();
    assert_eq!(g.root.get_locstring("Val").unwrap().substrings.len(), 1);
}

#[test]
fn void_blob_and_strref() {
    let g = one(13, 0, &with_len(&[1, 2, 3, 0, 255])).unwrap();
    assert_eq!(g.root.get_void("Val"), Some(&[1u8, 2, 3, 0, 255][..]));
    let g = one(13, 0, &with_len(&[])).unwrap();
    assert_eq!(g.root.get_void("Val"), Some(&[][..]));

    let mut fd = le32(4).to_vec();
    fd.extend_from_slice(&le32(0x0012_3456));
    let g = one(18, 0, &fd).unwrap();
    assert_eq!(g.root.get_strref("Val"), Some(0x0012_3456));
}

#[test]
fn vector_and_orientation() {
    let mut fd = Vec::new();
    for f in [1.0f32, -2.0, 0.5] {
        fd.extend_from_slice(&f.to_le_bytes());
    }
    let g = one(17, 0, &fd).unwrap();
    assert_eq!(g.root.get_vector("Val"), Some([1.0, -2.0, 0.5]));

    let mut fd = Vec::new();
    for f in [1.0f32, 0.0, 0.0, 0.0] {
        fd.extend_from_slice(&f.to_le_bytes());
    }
    let g = one(16, 0, &fd).unwrap();
    assert_eq!(g.root.get_orientation("Val"), Some([1.0, 0.0, 0.0, 0.0]));
}

#[test]
fn nested_struct_and_list() {
    // root: { Child: Struct->1, Items: List@0 }, struct 1: { N: Byte 7 },
    // structs 2 and 3 are list members with ids 10 and 11.
    let mut raw = Raw::new(TST);
    raw.labels = vec![b"Child".to_vec(), b"Items".to_vec(), b"N".to_vec()];
    raw.fields = vec![(14, 0, 1), (15, 1, 0), (0, 2, 7)];
    raw.field_indices = vec![0, 1];
    raw.structs = vec![(0xFFFF_FFFF, 0, 2), (5, 2, 1), (10, 0, 0), (11, 0, 0)];
    raw.list_indices = vec![2, 2, 3];
    let g = Gff::parse(&raw.build()).unwrap();

    let child = g.root.get_struct("Child").unwrap();
    assert_eq!(child.id, 5);
    assert_eq!(child.get_byte("N"), Some(7));
    let items = g.root.get_list("Items").unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].id, items[1].id), (10, 11));
    assert!(items[0].fields.is_empty());
}

#[test]
fn empty_list_and_empty_struct_data_slot_is_ignored() {
    let mut raw = Raw::new(TST);
    raw.labels = vec![b"L".to_vec()];
    raw.fields = vec![(15, 0, 0)];
    raw.structs = vec![(0, 0, 1)];
    raw.list_indices = vec![0];
    let g = Gff::parse(&raw.build()).unwrap();
    assert_eq!(g.root.get_list("L"), Some(&[][..]));

    // A struct without fields may carry any value in its data slot.
    let mut raw = Raw::new(TST);
    raw.structs = vec![(3, 0xFFFF_FFFF, 0)];
    assert_eq!(Gff::parse(&raw.build()).unwrap().root.id, 3);
    let mut raw = Raw::new(TST);
    raw.structs = vec![(3, 12345, 0)];
    assert!(Gff::parse(&raw.build()).unwrap().root.fields.is_empty());
}

#[test]
fn field_indices_are_a_byte_offset() {
    // Two structs with several fields share one index array: struct 0 uses
    // indices at byte 0, struct 1 at byte 8.
    let mut raw = Raw::new(TST);
    raw.labels = vec![b"A".to_vec(), b"B".to_vec(), b"C".to_vec(), b"S".to_vec()];
    raw.fields = vec![(14, 3, 1), (0, 0, 1), (0, 1, 2), (0, 2, 3)];
    // struct 0: fields 0 (S) and 1 (A); struct 1: fields 2 (B) and 3 (C)
    raw.field_indices = vec![0, 1, 2, 3];
    raw.structs = vec![(1, 0, 2), (2, 8, 2)];
    let g = Gff::parse(&raw.build()).unwrap();
    assert_eq!(g.root.get_byte("A"), Some(1));
    let s = g.root.get_struct("S").unwrap();
    assert_eq!(s.get_byte("B"), Some(2));
    assert_eq!(s.get_byte("C"), Some(3));
}

#[test]
fn duplicate_labels_are_preserved_in_order() {
    let g = Gff::parse(&Raw::with_root_fields(TST, &[(0, "X", 1), (0, "X", 2)]).build()).unwrap();
    assert_eq!(g.root.fields.len(), 2);
    assert_eq!(g.root.get_byte("X"), Some(1), "get returns the first");
    assert_eq!(g.root.fields[1].value, Value::Byte(2));
}

#[test]
fn label_without_nul_uses_all_sixteen_bytes() {
    let g = Gff::parse(&Raw::with_root_fields(TST, &[(0, "ABCDEFGHIJKLMNOP", 9)]).build()).unwrap();
    assert_eq!(g.root.fields[0].label, "ABCDEFGHIJKLMNOP");
}

#[test]
fn typed_getters_reject_the_wrong_type() {
    let g = one(0, 5, &[]).unwrap();
    assert_eq!(g.root.get_byte("Val"), Some(5));
    assert_eq!(g.root.get_word("Val"), None);
    assert_eq!(g.root.get_string("Val"), None);
    assert_eq!(g.root.get_integer("Val"), Some(5));
    assert_eq!(g.root.get_byte("Missing"), None);
}

// ---- malformed input -----------------------------------------------------

#[test]
fn rejects_short_input_and_bad_version() {
    assert_eq!(Gff::parse(&[]), Err(GffError::TooShort(0)));
    assert_eq!(Gff::parse(&[0; 55]), Err(GffError::TooShort(55)));
    let mut raw = Raw::with_root_fields(TST, &[(0, "A", 1)]);
    raw.version = *b"V3.3";
    assert_eq!(
        Gff::parse(&raw.build()),
        Err(GffError::UnsupportedVersion(*b"V3.3"))
    );
    raw.version = *b"V4.0";
    assert!(matches!(
        Gff::parse(&raw.build()),
        Err(GffError::UnsupportedVersion(_))
    ));
}

#[test]
fn rejects_sections_beyond_the_input() {
    let good = Raw::with_root_fields(TST, &[(0, "A", 1)]).build();
    // Each (offset, count) pair of the header, corrupted to run off the end.
    for pair in 0..6 {
        let mut b = good.clone();
        let at = 8 + pair * 8;
        b[at + 4..at + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            matches!(Gff::parse(&b), Err(GffError::SectionOutOfRange(_))),
            "count of section {pair}"
        );
        let mut b = good.clone();
        b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            matches!(Gff::parse(&b), Err(GffError::SectionOutOfRange(_))),
            "offset of section {pair}"
        );
    }
}

#[test]
fn rejects_missing_root() {
    assert_eq!(Gff::parse(&Raw::new(TST).build()), Err(GffError::NoRoot));
}

#[test]
fn rejects_out_of_range_indices() {
    // Field index beyond the field table (single-field struct).
    let mut raw = Raw::with_root_fields(TST, &[(0, "A", 1)]);
    raw.structs[0].1 = 9;
    assert_eq!(
        Gff::parse(&raw.build()),
        Err(GffError::FieldIndexOutOfRange(9))
    );

    // Label index beyond the label table.
    let mut raw = Raw::with_root_fields(TST, &[(0, "A", 1)]);
    raw.fields[0].1 = 4;
    assert_eq!(
        Gff::parse(&raw.build()),
        Err(GffError::LabelIndexOutOfRange(4))
    );

    // Field-indices run beyond its section.
    let mut raw = Raw::with_root_fields(TST, &[(0, "A", 1), (0, "B", 2)]);
    raw.structs[0].1 = 4; // second index would be at byte 8, past the 8-byte section
    assert!(matches!(
        Gff::parse(&raw.build()),
        Err(GffError::FieldIndicesOutOfRange { .. })
    ));
    let mut raw = Raw::with_root_fields(TST, &[(0, "A", 1), (0, "B", 2)]);
    raw.structs[0].2 = u32::MAX;
    assert!(matches!(
        Gff::parse(&raw.build()),
        Err(GffError::FieldIndicesOutOfRange { .. })
    ));

    // Struct field pointing at a struct that does not exist.
    let g = one(14, 7, &[]);
    assert_eq!(g, Err(GffError::StructIndexOutOfRange(7)));
}

#[test]
fn rejects_out_of_range_list_and_field_data() {
    // List offset beyond the list section.
    assert!(matches!(
        one(15, 0, &[]),
        Err(GffError::ListIndicesOutOfRange(0))
    ));

    // List whose count runs past the section.
    let mut raw = Raw::with_root_fields(TST, &[(15, "Val", 0)]);
    raw.list_indices = vec![u32::MAX, 0];
    assert!(matches!(
        Gff::parse(&raw.build()),
        Err(GffError::ListIndicesOutOfRange(0))
    ));

    // List member struct out of range.
    let mut raw = Raw::with_root_fields(TST, &[(15, "Val", 0)]);
    raw.list_indices = vec![1, 5];
    assert_eq!(
        Gff::parse(&raw.build()),
        Err(GffError::StructIndexOutOfRange(5))
    );

    // Field-data offsets for every complex type.
    for ty in [6, 7, 9, 10, 11, 12, 13, 16, 17, 18] {
        assert!(
            matches!(one(ty, 0, &[]), Err(GffError::FieldDataOutOfRange(0))),
            "type {ty} with empty data section"
        );
        assert!(
            matches!(
                one(ty, u32::MAX, &[0; 8]),
                Err(GffError::FieldDataOutOfRange(_))
            ),
            "type {ty} with offset at u32::MAX"
        );
    }
    // Declared lengths that exceed the data section.
    assert!(matches!(
        one(10, 0, &le32(100)),
        Err(GffError::FieldDataOutOfRange(_))
    ));
    assert!(matches!(
        one(13, 0, &le32(u32::MAX)),
        Err(GffError::FieldDataOutOfRange(_))
    ));
    assert!(matches!(
        one(11, 0, &[9, b'a']),
        Err(GffError::FieldDataOutOfRange(_))
    ));
}

#[test]
fn rejects_unknown_field_type() {
    assert_eq!(one(19, 0, &[]), Err(GffError::UnknownFieldType(19)));
    assert_eq!(
        one(u32::MAX, 0, &[]),
        Err(GffError::UnknownFieldType(u32::MAX))
    );
}

#[test]
fn rejects_malformed_locstrings() {
    // Declared total shorter than its fixed header.
    assert!(matches!(
        one(12, 0, &with_len(&[0, 0, 0, 0])),
        Err(GffError::BadLocString(_))
    ));
    // Absurd substring count.
    let mut body = le32(0).to_vec();
    body.extend_from_slice(&le32(u32::MAX));
    assert!(matches!(
        one(12, 0, &with_len(&body)),
        Err(GffError::BadLocString(_))
    ));
    // Substring body longer than the string.
    let mut body = le32(0).to_vec();
    body.extend_from_slice(&le32(1));
    body.extend_from_slice(&le32(0));
    body.extend_from_slice(&le32(500));
    assert!(matches!(
        one(12, 0, &with_len(&body)),
        Err(GffError::BadLocString(_))
    ));
    // Total larger than the field-data section.
    assert!(matches!(
        one(12, 0, &le32(64)),
        Err(GffError::FieldDataOutOfRange(_))
    ));
}

#[test]
fn rejects_strref_with_wrong_size_prefix() {
    let mut fd = le32(8).to_vec();
    fd.extend_from_slice(&le32(1));
    assert_eq!(one(18, 0, &fd), Err(GffError::BadStrRef));
}

#[test]
fn rejects_cycles_and_shared_structs() {
    // Struct 0 holds itself.
    let mut raw = Raw::with_root_fields(TST, &[(14, "Val", 0)]);
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::StructCycle(0)));

    // 0 -> 1 -> 0 (the second link is a separate field).
    raw.fields = vec![(14, 0, 1), (14, 0, 0)];
    raw.field_indices = vec![0, 1];
    raw.structs = vec![(0, 0, 1), (0, 1, 1)];
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::StructCycle(0)));

    // 0 -> 1 -> 2 -> 1.
    raw.fields = vec![(14, 0, 1), (14, 0, 2), (14, 0, 1)];
    raw.structs = vec![(0, 0, 1), (0, 1, 1), (0, 2, 1)];
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::StructCycle(1)));

    // Diamond: the root lists struct 1 twice.
    let mut raw = Raw::with_root_fields(TST, &[(15, "Val", 0)]);
    raw.list_indices = vec![2, 1, 1];
    raw.structs.push((0, 0, 0));
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::StructReused(1)));

    // Root referenced from below.
    let mut raw = Raw::with_root_fields(TST, &[(15, "Val", 0)]);
    raw.list_indices = vec![1, 0];
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::StructCycle(0)));
}

#[test]
fn rejects_a_field_listed_twice() {
    // Struct 0 owns the list field; its member, struct 1, claims the same field.
    let mut raw = Raw::new(TST);
    raw.labels = vec![b"L".to_vec()];
    raw.fields = vec![(15, 0, 0)];
    raw.structs = vec![(0, 0, 1), (0, 0, 1)];
    raw.list_indices = vec![1, 1];
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::FieldReused(0)));
}

fn chain(levels: usize) -> Vec<u8> {
    // struct i holds struct i+1 through a single Struct field.
    let mut raw = Raw::new(TST);
    raw.labels = vec![b"N".to_vec()];
    for i in 0..levels {
        let next = u32::try_from(i + 1).unwrap();
        raw.fields.push((14, 0, next));
        raw.structs.push((0, u32::try_from(i).unwrap(), 1));
    }
    raw.structs.push((0, 0, 0));
    raw.build()
}

#[test]
fn depth_limit_is_enforced_exactly() {
    assert!(Gff::parse(&chain(MAX_DEPTH)).is_ok());
    assert_eq!(
        Gff::parse(&chain(MAX_DEPTH + 1)),
        Err(GffError::DepthExceeded)
    );
    // A very deep chain must not overflow the stack.
    assert_eq!(Gff::parse(&chain(50_000)), Err(GffError::DepthExceeded));
}

#[test]
fn shared_field_data_cannot_amplify_memory() {
    // Many VOID fields pointing at one large blob: each field is only 12
    // bytes, but each decoded value would be 100 KB.
    let blob = vec![0xABu8; 100_000];
    let mut raw = Raw::new(TST);
    raw.labels = vec![b"V".to_vec()];
    raw.field_data = with_len(&blob);
    let n = 200u32;
    for i in 0..n {
        raw.fields.push((13, 0, 0));
        raw.field_indices.push(i);
    }
    raw.structs = vec![(0, 0, n)];
    assert_eq!(Gff::parse(&raw.build()), Err(GffError::BudgetExceeded));

    // A handful of references is fine.
    let mut few = raw.clone();
    few.fields.truncate(3);
    few.field_indices.truncate(3);
    few.structs = vec![(0, 0, 3)];
    assert!(Gff::parse(&few.build()).is_ok());
}

#[test]
fn many_empty_items_are_bounded_by_the_input() {
    // A huge struct count declared with no backing bytes is rejected before
    // any allocation.
    let mut b = Raw::with_root_fields(TST, &[(0, "A", 1)]).build();
    b[12..16].copy_from_slice(&0x1000_0000u32.to_le_bytes());
    assert!(b.len() < 200);
    assert!(matches!(
        Gff::parse(&b),
        Err(GffError::SectionOutOfRange(_))
    ));
}

#[test]
fn trailing_bytes_and_unused_tables_are_ignored() {
    let mut raw = Raw::with_root_fields(TST, &[(0, "A", 1)]);
    raw.labels.push(b"Unused".to_vec());
    raw.structs.push((9, 0, 0)); // orphan struct
    let mut bytes = raw.build();
    bytes.extend_from_slice(&[0xEE; 7]);
    let g = Gff::parse(&bytes).unwrap();
    assert_eq!(g.root.fields.len(), 1);
}

#[test]
fn every_proper_prefix_of_a_valid_file_is_an_error() {
    // Every field type, assembled by hand.
    let mut raw = Raw::new(TST);
    let names = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m",
    ];
    raw.labels = names.iter().map(|n| n.as_bytes().to_vec()).collect();
    let mut fd = Vec::new();
    fn add(ty: u32, label: u32, bytes: &[u8], fd: &mut Vec<u8>) -> (u32, u32, u32) {
        let off = u32::try_from(fd.len()).unwrap();
        fd.extend_from_slice(bytes);
        (ty, label, off)
    }
    raw.fields.push((0, 0, 7));
    raw.fields.push(add(6, 1, &9u64.to_le_bytes(), &mut fd));
    raw.fields.push(add(10, 2, &with_len(b"str"), &mut fd));
    raw.fields.push(add(11, 3, &[3, b'a', b'b', b'c'], &mut fd));
    raw.fields
        .push(add(12, 4, &locstring_bytes(1, &[(0, b"x")]), &mut fd));
    raw.fields.push(add(13, 5, &with_len(&[1, 2]), &mut fd));
    raw.fields.push(add(16, 6, &[0; 16], &mut fd));
    raw.fields.push(add(17, 7, &[0; 12], &mut fd));
    raw.fields.push((14, 8, 1));
    raw.fields.push((15, 9, 0));
    raw.fields.push((0, 10, 1));
    raw.field_data = fd;
    raw.field_indices = vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    raw.structs = vec![(0, 0, 10), (1, 10, 1), (2, 0, 0)];
    raw.list_indices = vec![1, 2];
    let bytes = raw.build();
    assert!(Gff::parse(&bytes).is_ok());
    for len in 0..bytes.len() {
        assert!(
            Gff::parse(&bytes[..len]).is_err(),
            "prefix of {len} bytes parsed"
        );
    }
}

// ---- decisions where the references disagree (see specs/formats/gff.md) ---
//
// PyKotor (the cross-check oracle) is lossy in the cases below. These tests
// record what this crate does instead.

#[test]
fn decision_resref_is_neither_truncated_nor_trimmed() {
    // PyKotor trims whitespace and cuts at 16 characters. The reader keeps
    // the bytes (lowercased); length policy is left to the consumer.
    let mut fd = vec![10];
    fd.extend_from_slice(b"  Padded  ");
    let g = one(11, 0, &fd).unwrap();
    assert_eq!(g.root.get_resref("Val").unwrap().as_str(), "  padded  ");

    let long = b"this_resref_is_longer_than_sixteen";
    let mut fd = vec![u8::try_from(long.len()).unwrap()];
    fd.extend_from_slice(long);
    let g = one(11, 0, &fd).unwrap();
    assert_eq!(g.root.get_resref("Val").unwrap().as_str().len(), long.len());
}

#[test]
fn decision_locstring_keeps_duplicate_and_unknown_language_ids() {
    // PyKotor keys substrings by id (duplicates collapse) and maps unknown
    // languages to a default. The reader keeps every substring and raw id.
    let g = one(
        12,
        0,
        &locstring_bytes(
            0xFFFF_FFFF,
            &[(0, b"first"), (0, b"second"), (8001, b"far")],
        ),
    )
    .unwrap();
    let l = g.root.get_locstring("Val").unwrap();
    assert_eq!(l.substrings.len(), 3);
    assert_eq!(l.substrings[0].text, "first");
    assert_eq!(l.substrings[1].text, "second");
    assert_eq!(l.substrings[2].id, 8001);
}

#[test]
fn decision_undefined_windows_1252_bytes_survive() {
    // PyKotor drops the five bytes Windows-1252 leaves undefined.
    let g = one(10, 0, &with_len(&[0x81, 0x8D, 0x8F, 0x90, 0x9D, b'x'])).unwrap();
    let s = g.root.get_string("Val").unwrap();
    assert_eq!(s.chars().count(), 6);
    let bytes = g.to_bytes().unwrap();
    assert_eq!(Gff::parse(&bytes).unwrap(), g);
}

#[test]
fn decision_signaling_nan_payload_survives() {
    // Python converts floats through doubles and quiets signaling NaNs.
    let g = one(8, 0x7F80_0001, &[]).unwrap();
    assert_eq!(g.root.get_float("Val").unwrap().to_bits(), 0x7F80_0001);
}

#[test]
fn decision_list_offset_all_ones_is_an_empty_list() {
    // KotOR.js uses 0xFFFFFFFF for "no list"; accepted, and re-written as a
    // normal empty list.
    let g = one(15, u32::MAX, &[]).unwrap();
    assert_eq!(g.root.get_list("Val"), Some(&[][..]));
    let bytes = g.to_bytes().unwrap();
    assert_eq!(Gff::parse(&bytes).unwrap(), g);
}
