// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the 2DA reader (binary and text shapes).
//!
//! A binary 2DA that parses must be writable and read back equal. A text 2DA
//! may hold quoted tabs in names and labels, which the binary writer refuses;
//! for those only "no panic" and, when writing succeeds, equality are checked.

#![no_main]

use cotoroid_formats::twoda::TwoDa;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(model) = TwoDa::parse(data) else {
        return;
    };
    let binary = data.starts_with(b"2DA V2.b") || data.starts_with(b"2DA\tV2.b");
    match model.to_binary() {
        Ok(written) => {
            let again = TwoDa::parse(&written).expect("a written 2DA must parse");
            assert_eq!(model, again);
            assert_eq!(written, again.to_binary().expect("rewrite"));
        }
        Err(e) => assert!(!binary, "a parsed binary 2DA must be writable: {e}"),
    }
});
