// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the ERF/MOD/SAV/HAK reader, through both
//! the slice and the `Read + Seek` paths, which must agree. Anything the
//! owned reader accepts must be writable and read back equal.

#![no_main]

use std::io::Cursor;

use cotoroid_formats::erf::{Erf, ErfIndex};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let from_slice = ErfIndex::parse(data);
    let from_stream = ErfIndex::parse_from(&mut Cursor::new(data));
    assert_eq!(from_slice, from_stream);
    if let Ok(index) = from_slice {
        let mut cursor = Cursor::new(data);
        for i in 0..index.len() {
            let a = index.resource_slice(data, i).expect("validated extent");
            let b = index.read_resource(&mut cursor, i).expect("validated extent");
            assert_eq!(a, &b[..]);
        }
        if let Ok(model) = Erf::parse(data) {
            let written = model.to_bytes().expect("a parsed ERF must be writable");
            let again = Erf::parse(&written).expect("a written ERF must parse");
            assert_eq!(model, again);
            assert_eq!(written, again.to_bytes().expect("rewrite"));
        }
    }
});
