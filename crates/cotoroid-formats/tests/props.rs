// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Property tests: parsers never panic, and models survive write -> read.
//!
//! Run with `PROPTEST_CASES=100000` for a heavy pass.

use cotoroid_formats::gff::{Field, FileType, Gff, LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_formats::text;
use cotoroid_formats::twoda::{TwoDa, TwoDaRow};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;

// ---- 2DA -----------------------------------------------------------------

fn tab_free_name() -> impl Strategy<Value = String> {
    // Map instead of filter: rejecting a tab 1 time in 255 exhausts proptest's
    // local-reject budget over millions of cases.
    vec(
        (1u8..=255).prop_map(|b| if b == b'\t' { b'x' } else { b }),
        0..8,
    )
    .prop_map(|b| text::decode(&b))
}

fn cell() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        1 => Just(None),
        4 => vec(1u8..=255, 1..12)
            .prop_map(|b| text::decode(&b))
            .prop_map(|s| if s == "****" { "x".to_string() } else { s })
            .prop_map(Some),
    ]
}

fn twoda_model() -> impl Strategy<Value = TwoDa> {
    (0usize..5).prop_flat_map(|cols| {
        (
            vec(tab_free_name(), cols),
            vec((tab_free_name(), vec(cell(), cols)), 0..8),
        )
            .prop_map(|(columns, rows)| TwoDa {
                columns,
                rows: rows
                    .into_iter()
                    .map(|(label, cells)| TwoDaRow { label, cells })
                    .collect(),
            })
    })
}

fn mutate(mut bytes: Vec<u8>, edits: &[(Index, u8)], cut: Option<Index>) -> Vec<u8> {
    if !bytes.is_empty() {
        for (i, b) in edits {
            let at = i.index(bytes.len());
            bytes[at] = *b;
        }
    }
    if let Some(c) = cut {
        bytes.truncate(c.index(bytes.len() + 1));
    }
    bytes
}

proptest! {
    #[test]
    fn twoda_model_round_trips(t in twoda_model()) {
        let bytes = t.to_binary().unwrap();
        let back = TwoDa::parse(&bytes).unwrap();
        prop_assert_eq!(&back, &t);
        // Writing is a fixed point.
        prop_assert_eq!(back.to_binary().unwrap(), bytes);
    }

    #[test]
    fn twoda_arbitrary_bytes_never_panic(bytes in vec(any::<u8>(), 0..400)) {
        let _ = TwoDa::parse(&bytes);
        let mut with_header = b"2DA V2.b\n".to_vec();
        with_header.extend_from_slice(&bytes);
        let _ = TwoDa::parse(&with_header);
        let mut text = b"2DA V2.0\n".to_vec();
        text.extend_from_slice(&bytes);
        let _ = TwoDa::parse(&text);
    }

    #[test]
    fn twoda_mutated_files_never_panic_and_reparse_stably(
        t in twoda_model(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(t.to_binary().unwrap(), &edits, cut);
        if let Ok(parsed) = TwoDa::parse(&bytes) {
            // A mutation can turn a binary file into a text one, whose quoted
            // tabs the binary writer refuses; binary input must always write.
            match parsed.to_binary() {
                Ok(rewritten) => prop_assert_eq!(TwoDa::parse(&rewritten).unwrap(), parsed),
                Err(e) => prop_assert!(!bytes.starts_with(b"2DA V2.b"), "{e}"),
            }
        }
    }
}

// ---- GFF -----------------------------------------------------------------

fn latin_string(max: usize) -> impl Strategy<Value = String> {
    vec(any::<u8>(), 0..max).prop_map(|b| text::decode(&b))
}

fn label() -> impl Strategy<Value = String> {
    vec(1u8..=255, 0..=16).prop_map(|b| text::decode(&b))
}

fn locstring() -> impl Strategy<Value = LocString> {
    (
        prop_oneof![Just(None), (0..u32::MAX).prop_map(Some)],
        vec((any::<u32>(), latin_string(12)), 0..4),
    )
        .prop_map(|(strref, subs)| LocString {
            strref,
            substrings: subs
                .into_iter()
                .map(|(id, text)| LocSubstring { id, text })
                .collect(),
        })
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<u8>().prop_map(Value::Byte),
        any::<i8>().prop_map(Value::Char),
        any::<u16>().prop_map(Value::Word),
        any::<i16>().prop_map(Value::Short),
        any::<u32>().prop_map(Value::Dword),
        any::<i32>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::Dword64),
        any::<i64>().prop_map(Value::Int64),
        any::<f32>().prop_map(Value::Float),
        any::<u32>().prop_map(|b| Value::Float(f32::from_bits(b))),
        any::<f64>().prop_map(Value::Double),
        latin_string(24).prop_map(Value::ExoString),
        vec(any::<u8>(), 0..40).prop_map(|b| Value::ResRef(ResRef::new(&text::decode(&b)))),
        locstring().prop_map(Value::LocString),
        vec(any::<u8>(), 0..24).prop_map(Value::Void),
        any::<[u32; 4]>().prop_map(|v| Value::Orientation(v.map(f32::from_bits))),
        any::<[u32; 3]>().prop_map(|v| Value::Vector(v.map(f32::from_bits))),
        any::<u32>().prop_map(Value::StrRef),
    ]
}

fn struct_of(inner: BoxedStrategy<Value>) -> BoxedStrategy<Struct> {
    (any::<u32>(), vec((label(), inner), 0..5))
        .prop_map(|(id, fields)| Struct {
            id,
            fields: fields
                .into_iter()
                .map(|(label, value)| Field { label, value })
                .collect(),
        })
        .boxed()
}

fn value() -> BoxedStrategy<Value> {
    leaf()
        .boxed()
        .prop_recursive(3, 40, 4, |inner| {
            prop_oneof![
                struct_of(inner.clone()).prop_map(|s| Value::Struct(Box::new(s))),
                vec(struct_of(inner), 0..4).prop_map(Value::List),
            ]
            .boxed()
        })
        .boxed()
}

fn gff_model() -> impl Strategy<Value = Gff> {
    (any::<[u8; 4]>(), struct_of(value())).prop_map(|(tag, root)| Gff {
        file_type: FileType(tag),
        root,
    })
}

proptest! {
    #[test]
    fn gff_model_round_trips(g in gff_model()) {
        let bytes = g.to_bytes().unwrap();
        let back = Gff::parse(&bytes).unwrap();
        prop_assert_eq!(&back, &g);
        prop_assert_eq!(back.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn gff_arbitrary_bytes_never_panic(bytes in vec(any::<u8>(), 0..600)) {
        let _ = Gff::parse(&bytes);
        let mut with_header = b"UTC V3.2".to_vec();
        with_header.extend_from_slice(&bytes);
        let _ = Gff::parse(&with_header);
    }

    #[test]
    fn gff_mutated_files_never_panic_and_reparse_stably(
        g in gff_model(),
        edits in vec((any::<Index>(), any::<u8>()), 0..8),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(g.to_bytes().unwrap(), &edits, cut);
        if let Ok(parsed) = Gff::parse(&bytes) {
            let rewritten = parsed.to_bytes().unwrap();
            prop_assert_eq!(Gff::parse(&rewritten).unwrap(), parsed);
        }
    }
}
