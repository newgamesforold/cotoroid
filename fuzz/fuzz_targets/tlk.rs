// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the TLK readers. The lazy index (from a
//! slice and from a `Read + Seek`) must agree, every entry it accepts must be
//! decodable or fail cleanly, and anything the full reader accepts must be
//! writable and read back equal.

#![no_main]

use std::io::Cursor;

use cotoroid_formats::tlk::{Tlk, TlkIndex};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let from_slice = TlkIndex::parse(data);
    let from_stream = TlkIndex::read(&mut Cursor::new(data));
    assert_eq!(from_slice, from_stream);
    if let Ok(index) = from_slice {
        let mut cursor = Cursor::new(data);
        for i in 0..index.len().min(512) {
            let strref = u32::try_from(i).expect("small");
            let a = index.text_bytes(data, strref);
            let b = index
                .read_text_bytes(&mut cursor, strref)
                .expect("validated extent");
            assert_eq!(a.map(<[u8]>::to_vec), b);
            let _ = index.text(data, strref);
        }
        assert!(index.text_bytes(data, u32::MAX).is_none());
        if let Ok(model) = Tlk::parse(data) {
            let written = model.to_bytes().expect("a parsed TLK must be writable");
            let again = Tlk::parse(&written).expect("a written TLK must parse");
            assert_eq!(model, again);
            assert_eq!(written, again.to_bytes().expect("rewrite"));
            assert!(
                TlkIndex::parse(&written)
                    .expect("a written TLK must index")
                    .report()
                    .canonical
            );
        }
    }
});
