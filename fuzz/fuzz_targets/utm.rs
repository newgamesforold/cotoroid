// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the GFF reader into the UTM store
//! view. The view must never panic, and a resref it accepts is lowercase.

#![no_main]

use cotoroid_formats::gff::Gff;
use cotoroid_formats::utm::Utm;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(gff) = Gff::parse(data) {
        let utm = Utm::from_gff(&gff);
        for r in utm
            .resref
            .iter()
            .chain(utm.on_open_store.iter())
            .chain(utm.items.iter().filter_map(|i| i.resref.as_ref()))
        {
            assert_eq!(*r, r.to_ascii_lowercase());
        }
        let _ = (utm.buys(), utm.sells());
    }
});
