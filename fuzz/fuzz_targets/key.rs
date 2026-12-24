// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the KEY reader.
//!
//! Beyond "no panic", anything the reader accepts must be writable, and the
//! written file must read back to an equal model (and re-write identically).

#![no_main]

use cotoroid_formats::key::KeyFile;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(model) = KeyFile::parse(data) {
        let written = model.to_bytes().expect("a parsed KEY must be writable");
        let again = KeyFile::parse(&written).expect("a written KEY must parse");
        assert_eq!(model, again);
        assert_eq!(written, again.to_bytes().expect("rewrite"));
    }
});
