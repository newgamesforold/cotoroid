// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the VIS reader. Anything it accepts and
//! the writer can emit must read back equal.

#![no_main]

use cotoroid_formats::lyt::LineEnding;
use cotoroid_formats::vis::Vis;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok((model, _notes)) = Vis::parse(data) else {
        return;
    };
    for eol in [LineEnding::Lf, LineEnding::CrLf] {
        if let Ok(written) = model.to_bytes(eol) {
            let (again, _) = Vis::parse(&written).expect("a written VIS must parse");
            assert_eq!(model, again);
        }
    }
    let _ = model.visible_from("room");
});
