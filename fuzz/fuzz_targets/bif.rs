// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the BIF reader, through both the slice
//! and the `Read + Seek` paths, which must agree.

#![no_main]

use std::io::Cursor;

use cotoroid_formats::bif::{Bif, BifIndex};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let from_slice = BifIndex::parse(data);
    let from_stream = BifIndex::parse_from(&mut Cursor::new(data));
    assert_eq!(from_slice, from_stream);
    if let Ok(index) = from_slice {
        let mut cursor = Cursor::new(data);
        for i in 0..index.len() {
            let a = index.resource_slice(data, i).expect("validated extent");
            let b = index.read_resource(&mut cursor, i).expect("validated extent");
            assert_eq!(a, &b[..]);
        }
        if let Ok(model) = Bif::parse(data) {
            let written = model.to_bytes().expect("a parsed BIF must be writable");
            assert_eq!(Bif::parse(&written).expect("a written BIF must parse"), model);
        }
    }
});
