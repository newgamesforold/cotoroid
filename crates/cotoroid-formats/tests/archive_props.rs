// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Property tests for the archive readers and writers: arbitrary and mutated
//! bytes never panic, slice and `Read + Seek` readers agree, and models
//! survive write -> read.
//!
//! Run with `PROPTEST_CASES=100000` for a heavy pass.

use std::io::Cursor;

use cotoroid_formats::bif::{Bif, BifIndex, BifResource};
use cotoroid_formats::erf::{Erf, ErfIndex, ErfKind, LocalizedString};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::{Rim, RimIndex};
use cotoroid_formats::text;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::Index;

fn resref() -> impl Strategy<Value = ResRef16> {
    vec(1u8..=255, 0..=16).prop_map(|b| ResRef16::from_bytes(&b).unwrap())
}

fn data() -> impl Strategy<Value = Vec<u8>> {
    vec(any::<u8>(), 0..40)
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

fn kind() -> impl Strategy<Value = ErfKind> {
    prop_oneof![
        Just(ErfKind::Erf),
        Just(ErfKind::Mod),
        Just(ErfKind::Sav),
        Just(ErfKind::Hak)
    ]
}

fn erf_model() -> impl Strategy<Value = Erf> {
    (
        kind(),
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        vec(
            (any::<u32>(), vec(any::<u8>(), 0..20)).prop_map(|(id, b)| LocalizedString {
                id,
                text: text::decode(&b),
            }),
            0..3,
        ),
        vec((resref(), any::<u16>(), data()), 0..6),
    )
        .prop_map(|(kind, year, day, strref, descriptions, res)| {
            let mut e = Erf::new(kind);
            e.header.build_year = year;
            e.header.build_day = day;
            e.header.description_strref = strref;
            e.header.descriptions = descriptions;
            for (r, t, d) in res {
                e.push(r, t, d);
            }
            e
        })
}

fn rim_model() -> impl Strategy<Value = Rim> {
    vec((resref(), any::<u16>(), data()), 0..6).prop_map(|res| {
        let mut r = Rim::default();
        for (n, t, d) in res {
            r.push(n, t, d);
        }
        r
    })
}

fn bif_model() -> impl Strategy<Value = Bif> {
    vec((any::<u32>(), data()), 0..6).prop_map(|res| Bif {
        resources: res
            .into_iter()
            .map(|(res_type, data)| BifResource { res_type, data })
            .collect(),
    })
}

fn key_model() -> impl Strategy<Value = KeyFile> {
    (
        any::<u32>(),
        any::<u32>(),
        vec(
            (any::<u32>(), vec(1u8..=255, 0..40), any::<u16>()).prop_map(
                |(file_size, b, drives)| KeyBifEntry {
                    file_size,
                    name: text::decode(&b),
                    drives,
                },
            ),
            0..4,
        ),
        vec(
            (resref(), any::<u16>(), any::<u32>()).prop_map(|(resref, res_type, resource_id)| {
                KeyEntry {
                    resref,
                    res_type,
                    resource_id,
                }
            }),
            0..8,
        ),
    )
        .prop_map(|(build_year, build_day, bifs, resources)| KeyFile {
            build_year,
            build_day,
            bifs,
            resources,
        })
}

proptest! {
    // ---- round trips -----------------------------------------------------

    #[test]
    fn erf_round_trips(m in erf_model()) {
        let bytes = m.to_bytes().unwrap();
        let back = Erf::parse(&bytes).unwrap();
        prop_assert_eq!(&back, &m);
        prop_assert_eq!(back.to_bytes().unwrap(), bytes.clone());
        // Slice and stream indexes agree and fetch the same bytes.
        let idx = ErfIndex::parse(&bytes).unwrap();
        let mut cur = Cursor::new(bytes.clone());
        prop_assert_eq!(&ErfIndex::parse_from(&mut cur).unwrap(), &idx);
        for (i, r) in m.resources.iter().enumerate() {
            prop_assert_eq!(idx.resource_slice(&bytes, i).unwrap(), &r.data[..]);
            prop_assert_eq!(idx.read_resource(&mut cur, i).unwrap(), r.data.clone());
        }
    }

    #[test]
    fn rim_round_trips(m in rim_model()) {
        let bytes = m.to_bytes().unwrap();
        let back = Rim::parse(&bytes).unwrap();
        prop_assert_eq!(&back, &m);
        prop_assert_eq!(back.to_bytes().unwrap(), bytes.clone());
        let idx = RimIndex::parse(&bytes).unwrap();
        let mut cur = Cursor::new(bytes.clone());
        prop_assert_eq!(&RimIndex::parse_from(&mut cur).unwrap(), &idx);
        for (i, r) in m.resources.iter().enumerate() {
            prop_assert_eq!(idx.resource_slice(&bytes, i).unwrap(), &r.data[..]);
            prop_assert_eq!(idx.read_resource(&mut cur, i).unwrap(), r.data.clone());
        }
    }

    #[test]
    fn bif_round_trips(m in bif_model()) {
        let bytes = m.to_bytes().unwrap();
        let back = Bif::parse(&bytes).unwrap();
        prop_assert_eq!(&back, &m);
        prop_assert_eq!(back.to_bytes().unwrap(), bytes.clone());
        let idx = BifIndex::parse(&bytes).unwrap();
        let mut cur = Cursor::new(bytes.clone());
        prop_assert_eq!(&BifIndex::parse_from(&mut cur).unwrap(), &idx);
        for (i, r) in m.resources.iter().enumerate() {
            prop_assert_eq!(idx.resource_slice(&bytes, i).unwrap(), &r.data[..]);
            prop_assert_eq!(idx.read_resource(&mut cur, i).unwrap(), r.data.clone());
        }
    }

    #[test]
    fn key_round_trips(m in key_model()) {
        let bytes = m.to_bytes().unwrap();
        let back = KeyFile::parse(&bytes).unwrap();
        prop_assert_eq!(&back, &m);
        prop_assert_eq!(back.to_bytes().unwrap(), bytes);
    }

    // ---- no panic on arbitrary bytes --------------------------------------

    #[test]
    fn arbitrary_bytes_never_panic(bytes in vec(any::<u8>(), 0..600)) {
        let _ = KeyFile::parse(&bytes);
        let _ = BifIndex::parse(&bytes);
        let _ = ErfIndex::parse(&bytes);
        let _ = RimIndex::parse(&bytes);
        let _ = Erf::parse(&bytes);
        let _ = Rim::parse(&bytes);
        let _ = Bif::parse(&bytes);
    }

    #[test]
    fn arbitrary_bytes_behind_a_valid_signature_never_panic(
        tail in vec(any::<u8>(), 0..600),
        which in 0usize..6,
    ) {
        let head: &[u8] = match which {
            0 => b"KEY V1  ",
            1 => b"BIFFV1  ",
            2 => b"ERF V1.0",
            3 => b"MOD V1.0",
            4 => b"SAV V1.0",
            _ => b"RIM V1.0",
        };
        let mut bytes = head.to_vec();
        bytes.extend_from_slice(&tail);
        let _ = KeyFile::parse(&bytes);
        let _ = BifIndex::parse(&bytes);
        let _ = ErfIndex::parse(&bytes);
        let _ = RimIndex::parse(&bytes);
    }

    // ---- mutated valid files ----------------------------------------------

    #[test]
    fn mutated_erf_never_panics_and_readers_agree(
        m in erf_model(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(m.to_bytes().unwrap(), &edits, cut);
        let a = ErfIndex::parse(&bytes);
        let b = ErfIndex::parse_from(&mut Cursor::new(bytes.clone()));
        prop_assert_eq!(&a, &b);
        if let Ok(idx) = a {
            for i in 0..idx.len() {
                let s = idx.resource_slice(&bytes, i).unwrap().to_vec();
                let r = idx.read_resource(&mut Cursor::new(bytes.clone()), i).unwrap();
                prop_assert_eq!(s, r);
            }
            // Anything the owned reader accepts can be written and re-read.
            if let Ok(owned) = Erf::parse(&bytes)
                && let Ok(out) = owned.to_bytes()
            {
                prop_assert_eq!(Erf::parse(&out).unwrap(), owned);
            }
        }
    }

    #[test]
    fn mutated_rim_never_panics_and_readers_agree(
        m in rim_model(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(m.to_bytes().unwrap(), &edits, cut);
        let a = RimIndex::parse(&bytes);
        let b = RimIndex::parse_from(&mut Cursor::new(bytes.clone()));
        prop_assert_eq!(&a, &b);
        if let Ok(owned) = Rim::parse(&bytes) {
            let out = owned.to_bytes().unwrap();
            prop_assert_eq!(Rim::parse(&out).unwrap(), owned);
        }
    }

    #[test]
    fn mutated_bif_never_panics_and_readers_agree(
        m in bif_model(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(m.to_bytes().unwrap(), &edits, cut);
        let a = BifIndex::parse(&bytes);
        let b = BifIndex::parse_from(&mut Cursor::new(bytes.clone()));
        prop_assert_eq!(&a, &b);
        if let Ok(owned) = Bif::parse(&bytes) {
            let out = owned.to_bytes().unwrap();
            prop_assert_eq!(Bif::parse(&out).unwrap(), owned);
        }
    }

    #[test]
    fn mutated_key_never_panics(
        m in key_model(),
        edits in vec((any::<Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<Index>()),
    ) {
        let bytes = mutate(m.to_bytes().unwrap(), &edits, cut);
        if let Ok(parsed) = KeyFile::parse(&bytes) {
            // The writer rejects only names it cannot encode or that contain
            // NUL; the reader trims at NUL and decodes bijectively, so a
            // parsed file is always writable.
            let out = parsed.to_bytes().unwrap();
            prop_assert_eq!(KeyFile::parse(&out).unwrap(), parsed);
        }
    }
}
