// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the pure audio conversion path.
//! Conversion runs entirely in memory and never touches the audio cache.

#![no_main]

use cotoroid_assets::audio::convert_audio;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = convert_audio(data);
});
