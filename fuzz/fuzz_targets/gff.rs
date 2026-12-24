// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the GFF reader.
//!
//! Beyond "no panic", anything the reader accepts must be writable, and the
//! written file must read back to an equal model (and re-write identically).

#![no_main]

use cotoroid_formats::gff::Gff;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(model) = Gff::parse(data) {
        let written = model.to_bytes().expect("a parsed GFF must be writable");
        let again = Gff::parse(&written).expect("a written GFF must parse");
        assert_eq!(model, again);
        assert_eq!(written, again.to_bytes().expect("rewrite"));
    }
});
