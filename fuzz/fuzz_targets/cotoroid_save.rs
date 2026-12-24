// SPDX-License-Identifier: GPL-3.0-or-later

//! Untrusted Cotoroid save containers and CSB payloads.

#![no_main]

use cotoroid_save::native::{NativeSave, csb};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = csb::validate(data);
    if let Ok(save) = NativeSave::parse(data) {
        let _ = csb::validate(&save.payload);
        let mut again = save.clone();
        let encoded = again.to_bytes().expect("a parsed save re-encodes");
        let parsed = NativeSave::parse(&encoded).expect("an encoded save parses");
        assert_eq!(parsed.header, save.header);
        assert_eq!(parsed.payload, save.payload);
    }
});
