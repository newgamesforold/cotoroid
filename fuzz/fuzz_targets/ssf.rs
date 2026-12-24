// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the SSF reader. Anything it accepts must
//! write back byte for byte, and the report must not panic.

#![no_main]

use cotoroid_formats::ssf::Ssf;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(ssf) = Ssf::parse(data) {
        let report = ssf.report();
        assert_eq!(report.slots, ssf.slots.len());
        for slot in 0..ssf.slots.len().min(64) {
            let _ = ssf.strref(slot);
        }
        let written = ssf.to_bytes().expect("a parsed SSF must be writable");
        assert_eq!(written, data);
        assert_eq!(Ssf::parse(&written).expect("a written SSF must parse"), ssf);
    }
});
