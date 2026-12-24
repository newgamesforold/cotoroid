// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the BWM (WOK/PWK/DWK) reader, then the
//! validators. Anything the reader accepts must be writable; the written file
//! must parse and write back to the same bytes (compared as bytes because
//! stored floats may be NaN).

#![no_main]

use cotoroid_formats::walkmesh::Walkmesh;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(mesh) = Walkmesh::parse(data) else {
        return;
    };
    let _ = mesh.validate();
    let _ = mesh.validate_with(&|m| match m % 3 {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    });
    let written = mesh.to_bytes().expect("a parsed walkmesh must be writable");
    let again = Walkmesh::parse(&written).expect("a written walkmesh must parse");
    assert_eq!(written, again.to_bytes().expect("rewrite"));
    let _ = Walkmesh::parse_checked(data);
});
