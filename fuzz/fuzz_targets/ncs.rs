// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the NCS decoder.
//!
//! A script that decodes must re-encode to the same bytes, and the control-flow
//! checks, subroutine and basic-block discovery and the disassembler must not
//! panic on it, whatever its jump distances are.

#![no_main]

use cotoroid_formats::ncs::Ncs;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(ncs) = Ncs::parse(data) else {
        return;
    };
    let written = ncs.to_bytes().expect("a decoded script must encode");
    assert_eq!(written, data, "decode/encode must be lossless");
    let _ = ncs.check_flow();
    let subs = ncs.subroutines();
    let blocks = ncs.basic_blocks();
    assert_eq!(
        blocks.iter().map(|b| b.count).sum::<usize>(),
        ncs.instructions.len()
    );
    assert!(subs.iter().map(|s| s.count).sum::<usize>() <= ncs.instructions.len());
    let _ = ncs.disassemble(None);
    let _ = ncs.opcode_histogram();
});
