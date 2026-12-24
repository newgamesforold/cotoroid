// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the GFF reader into the UTI item
//! view. The view must never panic, and a resref it accepts is lowercase.

#![no_main]

use cotoroid_formats::gff::Gff;
use cotoroid_formats::uti::{OPTIONAL_LABELS, Uti};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(gff) = Gff::parse(data)
        && let Ok(uti) = Uti::from_gff(&gff)
    {
        if let Some(r) = &uti.resref {
            assert_eq!(*r, r.to_ascii_lowercase());
        }
        assert!(uti.missing.len() <= OPTIONAL_LABELS.len());
    }
});
