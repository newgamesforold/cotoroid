// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The UTM store view: synthetic files built with the GFF writer, read back
//! through the parser and then through the view. Nothing here is game
//! content.

use cotoroid_formats::gff::{FileType, Gff, ResRef, Struct, Value};
use cotoroid_formats::gffview::ViewNoteKind;
use cotoroid_formats::utm::{BUY_SELL_BUYS, BUY_SELL_SELLS, Utm};
use proptest::collection::vec;
use proptest::prelude::*;

fn entry(res: &str, infinite: u8) -> Struct {
    let mut s = Struct::new(0);
    s.push("InventoryRes", Value::ResRef(ResRef::new(res)));
    s.push("Infinite", Value::Byte(infinite));
    s.push("Repos_PosX", Value::Word(1));
    s.push("Repos_Posy", Value::Word(2));
    s
}

fn utm_file(fields: Vec<(&str, Value)>) -> Gff {
    let mut g = Gff::new(FileType(*b"UTM "));
    for (l, v) in fields {
        g.root.push(l, v);
    }
    Gff::parse(&g.to_bytes().unwrap()).unwrap()
}

fn full() -> Vec<(&'static str, Value)> {
    vec![
        ("ResRef", Value::ResRef(ResRef::new("Syn_Shop"))),
        ("Tag", Value::ExoString("Syn_Shop_Tag".into())),
        ("MarkUp", Value::Int(120)),
        ("MarkDown", Value::Int(30)),
        ("BuySellFlag", Value::Byte(3)),
        ("OnOpenStore", Value::ResRef(ResRef::new("Syn_On_Open"))),
        (
            "ItemList",
            Value::List(vec![entry("Syn_Blade", 0), entry("Syn_Medpac", 1)]),
        ),
    ]
}

#[test]
fn reads_every_field_of_a_full_store() {
    let u = Utm::from_gff(&utm_file(full()));
    assert_eq!(u.resref.as_deref(), Some("syn_shop"));
    assert_eq!(u.tag.as_deref(), Some("Syn_Shop_Tag"));
    assert_eq!((u.mark_up, u.mark_down), (Some(120), Some(30)));
    assert_eq!(u.buy_sell_flag, Some(BUY_SELL_BUYS | BUY_SELL_SELLS));
    assert!(u.buys() && u.sells());
    assert_eq!(u.on_open_store.as_deref(), Some("syn_on_open"));
    assert_eq!(u.items.len(), 2);
    assert_eq!(u.items[0].resref.as_deref(), Some("syn_blade"));
    assert!(!u.items[0].infinite);
    assert_eq!(u.items[1].resref.as_deref(), Some("syn_medpac"));
    assert!(u.items[1].infinite);
    assert!(u.notes.is_empty());
}

#[test]
fn every_field_is_optional_and_the_flag_bits_are_separate() {
    let u = Utm::from_gff(&utm_file(vec![]));
    assert_eq!(u.tag, None);
    assert!(u.items.is_empty());
    assert!(!u.buys() && !u.sells());
    for (flag, buys, sells) in [
        (0u8, false, false),
        (1, false, true),
        (2, true, false),
        (3, true, true),
    ] {
        let u = Utm::from_gff(&utm_file(vec![("BuySellFlag", Value::Byte(flag))]));
        assert_eq!((u.buys(), u.sells()), (buys, sells), "flag {flag}");
    }
}

#[test]
fn a_mistyped_field_is_dropped_with_a_note_and_an_out_of_range_one_without() {
    let u = Utm::from_gff(&utm_file(vec![
        ("Tag", Value::Int(1)),
        ("MarkUp", Value::ExoString("lots".into())),
        ("MarkDown", Value::Int64(i64::MAX)),
        ("BuySellFlag", Value::Short(-1)),
        ("OnOpenStore", Value::Int(2)),
        ("ItemList", Value::Int(3)),
    ]));
    assert_eq!(u.tag, None);
    assert_eq!(u.mark_up, None);
    assert_eq!(u.mark_down, None);
    assert_eq!(u.buy_sell_flag, None);
    assert_eq!(u.on_open_store, None);
    assert!(u.items.is_empty());
    assert_eq!(
        u.notes
            .iter()
            .filter(|n| n.kind == ViewNoteKind::UnexpectedFieldType)
            .count(),
        4
    );
}

#[test]
fn a_stock_entry_without_a_template_keeps_its_own_fields() {
    let mut inline = Struct::new(0);
    inline.push("BaseItem", Value::Int(12));
    inline.push("StackSize", Value::Word(4));
    let mut bad = Struct::new(1);
    bad.push("InventoryRes", Value::Int(5));
    let u = Utm::from_gff(&utm_file(vec![(
        "ItemList",
        Value::List(vec![inline, bad, entry("", 1)]),
    )]));
    assert_eq!(u.items.len(), 3);
    assert_eq!(u.items[0].resref, None);
    assert_eq!(u.items[0].fields.get_integer("BaseItem"), Some(12));
    assert_eq!(u.items[1].resref, None);
    assert_eq!(u.items[2].resref, None, "an empty resref is none");
    assert!(u.items[2].infinite);
    assert_eq!(u.notes.len(), 1);
}

#[test]
fn a_file_type_other_than_utm_is_only_a_note() {
    let mut g = Gff::new(FileType(*b"UTI "));
    g.root.push("MarkUp", Value::Int(7));
    let g = Gff::parse(&g.to_bytes().unwrap()).unwrap();
    let u = Utm::from_gff(&g);
    assert_eq!(u.mark_up, Some(7));
    assert!(
        u.notes
            .iter()
            .any(|n| n.kind == ViewNoteKind::FileTypeMismatch)
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_view_never_panics_on_parsed_arbitrary_bytes(bytes in vec(any::<u8>(), 0..2048)) {
        if let Ok(g) = Gff::parse(&bytes) {
            let u = Utm::from_gff(&g);
            for r in u.resref.iter().chain(u.on_open_store.iter()).chain(u.items.iter().filter_map(|i| i.resref.as_ref())) {
                prop_assert_eq!(r, &r.to_ascii_lowercase());
            }
        }
    }

    #[test]
    fn the_view_never_panics_on_mutated_valid_files(flips in vec((any::<usize>(), any::<u8>()), 0..8)) {
        let mut bytes = utm_file(full()).to_bytes().unwrap();
        for (at, v) in flips {
            let i = at % bytes.len();
            bytes[i] = v;
        }
        if let Ok(g) = Gff::parse(&bytes) {
            let _ = Utm::from_gff(&g);
        }
    }

    #[test]
    fn any_integer_in_any_field_is_handled(
        up in any::<i64>(),
        down in any::<i64>(),
        flag in any::<i64>(),
    ) {
        let u = Utm::from_gff(&utm_file(vec![
            ("MarkUp", Value::Int64(up)),
            ("MarkDown", Value::Int64(down)),
            ("BuySellFlag", Value::Int64(flag)),
        ]));
        prop_assert_eq!(u.mark_up, i32::try_from(up).ok());
        prop_assert_eq!(u.mark_down, i32::try_from(down).ok());
        prop_assert_eq!(u.buy_sell_flag, u8::try_from(flag).ok());
    }
}
