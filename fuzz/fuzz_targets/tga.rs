// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the TGA reader.
//!
//! Nothing may panic. A TGA that parses must have exactly
//! `width * height * 4` RGBA bytes within the documented limits.

#![no_main]

use cotoroid_formats::tga::{MAX_DIMENSION, MAX_PIXELS, Tga};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(img) = Tga::parse(data) else {
        return;
    };
    assert!((1..=MAX_DIMENSION).contains(&img.width));
    assert!((1..=MAX_DIMENSION).contains(&img.height));
    assert!(u64::from(img.width) * u64::from(img.height) <= MAX_PIXELS);
    assert_eq!(
        img.pixels.len(),
        img.width as usize * img.height as usize * 4
    );
    let _ = img.pixel(img.width - 1, img.height - 1);
    let _ = img.is_cube_map();
});
