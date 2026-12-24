// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The UTI item view: synthetic files built with the GFF writer, read back
//! through the parser and then through the view. Nothing here is game
//! content.

use cotoroid_formats::gff::{FileType, Gff, ResRef, Struct, Value};
use cotoroid_formats::gffview::{ViewError, ViewNoteKind};
use cotoroid_formats::uti::{OPTIONAL_LABELS, Uti};
use proptest::collection::vec;
use proptest::prelude::*;

fn uti_file(fields: Vec<(&str, Value)>) -> Gff {
    let mut g = Gff::new(FileType(*b"UTI "));
    for (l, v) in fields {
        g.root.push(l, v);
    }
    Gff::parse(&g.to_bytes().unwrap()).unwrap()
}

fn full() -> Vec<(&'static str, Value)> {
    vec![
        ("TemplateResRef", Value::ResRef(ResRef::new("Syn_Blade"))),
        ("Tag", Value::ExoString("Syn_Blade_Tag".into())),
        ("BaseItem", Value::Int(7)),
        ("StackSize", Value::Word(3)),
        ("Charges", Value::Byte(5)),
        ("Plot", Value::Byte(1)),
        ("Identified", Value::Byte(0)),
        ("Stolen", Value::Byte(1)),
        (
            "PropertiesList",
            Value::List(vec![Struct::new(0), Struct::new(0)]),
        ),
    ]
}

#[test]
fn reads_every_field_of_a_full_item() {
    let u = Uti::from_gff(&uti_file(full())).unwrap();
    assert_eq!(u.resref.as_deref(), Some("syn_blade"));
    assert_eq!(u.tag.as_deref(), Some("Syn_Blade_Tag"));
    assert_eq!(u.base_item, 7);
    assert_eq!(u.stack_size, Some(3));
    assert_eq!(u.charges, Some(5));
    assert_eq!(u.plot, Some(true));
    assert_eq!(u.identified, Some(false));
    assert_eq!(u.stolen, Some(true));
    assert_eq!(u.property_count, 2);
    assert!(u.missing.is_empty(), "{:?}", u.missing);
    assert!(u.notes.is_empty());
    assert_eq!(u.fields.get_integer("BaseItem"), Some(7));
}

#[test]
fn only_the_base_item_is_required_and_the_absent_labels_are_listed() {
    let u = Uti::from_gff(&uti_file(vec![("BaseItem", Value::Int(0))])).unwrap();
    assert_eq!(u.base_item, 0);
    assert_eq!(u.resref, None);
    assert_eq!(u.stack_size, None);
    assert_eq!(u.missing, OPTIONAL_LABELS.to_vec());
    let err = Uti::from_gff(&uti_file(vec![("Tag", Value::ExoString("x".into()))])).unwrap_err();
    assert!(matches!(
        err,
        ViewError::MissingField {
            field: "BaseItem",
            ..
        }
    ));
}

#[test]
fn a_mistyped_base_item_is_an_error_and_a_mistyped_optional_field_is_a_note() {
    let err =
        Uti::from_gff(&uti_file(vec![("BaseItem", Value::ExoString("7".into()))])).unwrap_err();
    assert!(matches!(
        err,
        ViewError::WrongType {
            field: "BaseItem",
            ..
        }
    ));
    let err = Uti::from_gff(&uti_file(vec![("BaseItem", Value::Dword64(u64::MAX))])).unwrap_err();
    assert!(matches!(
        err,
        ViewError::WrongType {
            field: "BaseItem",
            ..
        }
    ));

    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(2)),
        ("Tag", Value::Int(1)),
        ("StackSize", Value::ExoString("many".into())),
        ("Charges", Value::Float(1.0)),
        ("Plot", Value::ExoString("yes".into())),
        ("PropertiesList", Value::Int(2)),
    ]))
    .unwrap();
    assert_eq!(u.tag, None);
    assert_eq!(u.stack_size, None);
    assert_eq!(u.charges, None);
    assert_eq!(u.plot, None);
    assert_eq!(u.property_count, 0);
    assert_eq!(
        u.notes
            .iter()
            .filter(|n| n.kind == ViewNoteKind::UnexpectedFieldType)
            .count(),
        5
    );
    // The dropped fields count as absent, and so does the one never given.
    assert_eq!(u.missing, OPTIONAL_LABELS.to_vec());
}

#[test]
fn integer_widths_are_accepted_and_a_negative_stack_size_is_dropped() {
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Byte(9)),
        ("StackSize", Value::Dword(40)),
        ("Charges", Value::Short(-1)),
    ]))
    .unwrap();
    assert_eq!(u.base_item, 9);
    assert_eq!(u.stack_size, Some(40));
    assert_eq!(u.charges, Some(-1));
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(9)),
        ("StackSize", Value::Short(-4)),
    ]))
    .unwrap();
    assert_eq!(u.stack_size, None);
}

#[test]
fn a_file_type_other_than_uti_is_only_a_note_and_an_empty_resref_is_none() {
    let mut g = Gff::new(FileType(*b"UTC "));
    g.root.push("BaseItem", Value::Int(1));
    g.root
        .push("TemplateResRef", Value::ResRef(ResRef::new("")));
    let g = Gff::parse(&g.to_bytes().unwrap()).unwrap();
    let u = Uti::from_gff(&g).unwrap();
    assert_eq!(u.resref, None);
    assert!(
        u.notes
            .iter()
            .any(|n| n.kind == ViewNoteKind::FileTypeMismatch)
    );
}

#[test]
fn an_item_struct_inside_a_save_reads_like_a_template() {
    let mut s = Struct::new(0);
    s.push("BaseItem", Value::Int(12));
    s.push("StackSize", Value::Word(2));
    let u = Uti::from_struct(&s).unwrap();
    assert_eq!((u.base_item, u.stack_size, u.resref), (12, Some(2), None));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_view_never_panics_on_parsed_arbitrary_bytes(bytes in vec(any::<u8>(), 0..2048)) {
        if let Ok(g) = Gff::parse(&bytes) && let Ok(u) = Uti::from_gff(&g) {
            // Resrefs are lowercase at the load boundary.
            if let Some(r) = &u.resref {
                prop_assert_eq!(r, &r.to_ascii_lowercase());
            }
            prop_assert!(u.missing.len() <= OPTIONAL_LABELS.len());
        }
    }

    #[test]
    fn the_view_never_panics_on_mutated_valid_files(flips in vec((any::<usize>(), any::<u8>()), 0..8)) {
        let mut bytes = uti_file(full()).to_bytes().unwrap();
        for (at, v) in flips {
            let i = at % bytes.len();
            bytes[i] = v;
        }
        if let Ok(g) = Gff::parse(&bytes) {
            let _ = Uti::from_gff(&g);
        }
    }

    #[test]
    fn any_integer_in_any_field_is_handled(
        base in any::<i64>(),
        stack in any::<i64>(),
        charges in any::<i64>(),
    ) {
        let g = uti_file(vec![
            ("BaseItem", Value::Int64(base)),
            ("StackSize", Value::Int64(stack)),
            ("Charges", Value::Int64(charges)),
        ]);
        let r = Uti::from_gff(&g);
        prop_assert_eq!(r.is_ok(), i32::try_from(base).is_ok());
    }
}

#[test]
fn model_variation_reads_model_variation_or_body_variation_fallback() {
    let u1 = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("ModelVariation", Value::Byte(2)),
    ]))
    .unwrap();
    assert_eq!(u1.model_variation, Some(2));

    let u2 = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("BodyVariation", Value::Int(5)),
    ]))
    .unwrap();
    assert_eq!(u2.model_variation, Some(5));

    // ModelVariation takes precedence over BodyVariation
    let u3 = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("ModelVariation", Value::Byte(3)),
        ("BodyVariation", Value::Int(4)),
    ]))
    .unwrap();
    assert_eq!(u3.model_variation, Some(3));

    // Zero or negative or >255 is None
    let u4 = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("ModelVariation", Value::Byte(0)),
    ]))
    .unwrap();
    assert_eq!(u4.model_variation, None);

    let u5 = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("ModelVariation", Value::Int(-1)),
    ]))
    .unwrap();
    assert_eq!(u5.model_variation, None);
}

/// Writes seed files for the `uti` fuzz target into `$COTOROID_FUZZ_SEEDS`
/// (a full item, a minimal one, and truncated copies):
/// `COTOROID_FUZZ_SEEDS=$PWD/fuzz/corpus/uti cargo test -p cotoroid-formats --test uti -- --ignored`.
#[test]
#[ignore = "writes fuzz seeds; run with COTOROID_FUZZ_SEEDS set"]
fn write_fuzz_seeds() {
    let Some(dir) = std::env::var_os("COTOROID_FUZZ_SEEDS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let full = uti_file(full()).to_bytes().unwrap();
    let minimal = uti_file(vec![("BaseItem", Value::Int(0))])
        .to_bytes()
        .unwrap();
    std::fs::write(dir.join("full"), &full).unwrap();
    std::fs::write(dir.join("minimal"), &minimal).unwrap();
    for cut in [56, full.len() / 2, full.len() - 1] {
        std::fs::write(dir.join(format!("full_cut_{cut}")), &full[..cut]).unwrap();
    }
}

#[test]
fn cost_and_add_cost_are_read_leniently() {
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("Cost", Value::Dword(250)),
        ("AddCost", Value::Dword(40)),
    ]))
    .unwrap();
    assert_eq!((u.cost, u.add_cost), (Some(250), Some(40)));
    // Absent is none and not listed as missing (OPTIONAL_LABELS is unchanged).
    let u = Uti::from_gff(&uti_file(vec![("BaseItem", Value::Int(1))])).unwrap();
    assert_eq!((u.cost, u.add_cost), (None, None));
    // A negative or mistyped value is dropped; the mistyped one is noted.
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("Cost", Value::Int(-5)),
        ("AddCost", Value::ExoString("x".into())),
    ]))
    .unwrap();
    assert_eq!((u.cost, u.add_cost), (None, None));
    assert_eq!(
        u.notes
            .iter()
            .filter(|n| n.kind == ViewNoteKind::UnexpectedFieldType)
            .count(),
        1
    );
}

#[test]
fn the_name_and_the_two_descriptions_are_kept_as_stored() {
    use cotoroid_formats::gff::{LocString, LocSubstring};
    let name = LocString {
        strref: Some(1234),
        substrings: Vec::new(),
    };
    let plain = LocString {
        strref: None,
        substrings: vec![LocSubstring {
            id: 0,
            text: "syn plain".into(),
        }],
    };
    let ident = LocString {
        strref: Some(77),
        substrings: vec![
            LocSubstring {
                id: 0,
                text: "syn ident".into(),
            },
            LocSubstring {
                id: 2,
                text: "syn ident fr".into(),
            },
        ],
    };
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("LocalizedName", Value::LocString(name.clone())),
        ("Description", Value::LocString(plain.clone())),
        ("DescIdentified", Value::LocString(ident.clone())),
    ]))
    .unwrap();
    assert_eq!(u.name, Some(name));
    assert_eq!(u.description, Some(plain));
    assert_eq!(u.desc_identified, Some(ident));
    // OPTIONAL_LABELS is unchanged: the texts are never listed as missing.
    assert_eq!(u.missing, OPTIONAL_LABELS.to_vec());
    assert!(u.notes.is_empty());
}

#[test]
fn absent_or_mistyped_texts_are_none_and_only_the_mistyped_one_is_noted() {
    let u = Uti::from_gff(&uti_file(vec![("BaseItem", Value::Int(1))])).unwrap();
    assert_eq!(
        (u.name, u.description, u.desc_identified),
        (None, None, None)
    );
    assert!(u.notes.is_empty());
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("LocalizedName", Value::ExoString("x".into())),
        ("Description", Value::Dword(3)),
    ]))
    .unwrap();
    assert_eq!((u.name, u.description), (None, None));
    assert_eq!(
        u.notes
            .iter()
            .filter(|n| n.kind == ViewNoteKind::UnexpectedFieldType)
            .count(),
        2
    );
}

#[test]
fn texture_variation_reads_texture_var_and_ignores_zero_and_out_of_range() {
    let read = |value: Option<Value>| {
        let mut fields = vec![("BaseItem", Value::Int(1))];
        fields.extend(value.map(|v| ("TextureVar", v)));
        Uti::from_gff(&uti_file(fields)).unwrap().texture_variation
    };
    assert_eq!(read(Some(Value::Byte(4))), Some(4));
    assert_eq!(read(Some(Value::Int(12))), Some(12));
    assert_eq!(read(Some(Value::Byte(0))), None, "zero is no variation");
    assert_eq!(read(Some(Value::Int(-1))), None);
    assert_eq!(read(Some(Value::Int(300))), None, "does not fit a byte");
    assert_eq!(read(None), None);

    // TextureVar is independent of ModelVariation / BodyVariation.
    let u = Uti::from_gff(&uti_file(vec![
        ("BaseItem", Value::Int(1)),
        ("ModelVariation", Value::Byte(2)),
        ("TextureVar", Value::Byte(3)),
    ]))
    .unwrap();
    assert_eq!((u.model_variation, u.texture_variation), (Some(2), Some(3)));
}
