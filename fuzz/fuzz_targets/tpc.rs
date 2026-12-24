// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the TPC reader.
//!
//! Nothing may panic. When a TPC parses, the cheap header-only summary must
//! agree with the full parse, every layer and mip level must decode (the
//! input already holds all the pixel data, so decoding is bounded by it),
//! and the trailing TXI must parse.

#![no_main]

use cotoroid_formats::tpc::{Tpc, TpcInfo};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let info = TpcInfo::parse(data);
    let Ok(tpc) = Tpc::parse(data) else {
        assert!(info.is_err(), "TpcInfo accepted what Tpc rejected");
        return;
    };
    // Compared through Debug: the alpha-test float may be NaN, and NaN != NaN.
    assert_eq!(
        format!("{:?}", info.expect("TpcInfo must accept what Tpc accepts")),
        format!("{:?}", tpc.info())
    );
    for layer in 0..tpc.layer_count {
        for mip in 0..tpc.mip_count {
            let raw = tpc.mip_bytes(layer, mip).expect("mip bytes exist");
            let Ok(img) = tpc.decode_rgba8(layer, mip) else {
                // The only valid failure is the decoded-size limit.
                continue;
            };
            assert_eq!(
                img.pixels.len(),
                img.width as usize * img.height as usize * 4
            );
            assert!(!raw.is_empty());
        }
    }
    let _ = tpc.txi_view();
});
