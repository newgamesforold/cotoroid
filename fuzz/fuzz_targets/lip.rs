// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the LIP reader. Anything it accepts must
//! write back byte for byte, and the validation and shape helpers must not
//! panic.

#![no_main]

use cotoroid_formats::lip::Lip;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(lip) = Lip::parse(data) {
        let _ = lip.validate();
        let _ = lip.shape_histogram();
        let _ = lip.length_ms();
        let written = lip.to_bytes().expect("a parsed LIP must be writable");
        assert_eq!(written, data);
        assert_eq!(Lip::parse(&written).expect("a written LIP must parse"), lip);
    }
});
