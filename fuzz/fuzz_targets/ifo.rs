// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the GFF reader into the IFO view.

#![no_main]

use cotoroid_formats::gff::Gff;
use cotoroid_formats::ifo::Ifo;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(gff) = Gff::parse(data) {
        if let Ok(ifo) = Ifo::from_gff(&gff) {
            // Resrefs are normalised to lowercase at the load boundary.
            assert!(ifo.areas.iter().all(|a| *a == a.to_ascii_lowercase()));
        }
    }
});
