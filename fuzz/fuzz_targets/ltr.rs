// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the LTR reader and name generator.
//!
//! A table that parses must write back byte-identically (over its own length)
//! and drive the generator without panicking, within its length bound.

#![no_main]

use cotoroid_formats::ltr::{Ltr, generate};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(ltr) = Ltr::parse(data) else {
        return;
    };
    let written = ltr.to_bytes();
    assert_eq!(&data[..written.len()], &written[..]);
    assert_eq!(ltr, Ltr::parse(&written).expect("written LTR parses"));
    let seed = u64::from(data.get(9).copied().unwrap_or(0));
    let name = generate(&ltr, seed, 18);
    assert!(name.len() <= 18);
    assert_eq!(name, generate(&ltr, seed, 18));
});
