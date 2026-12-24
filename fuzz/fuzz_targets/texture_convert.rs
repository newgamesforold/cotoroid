// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the texture converter and the DDS
//! reader.
//!
//! Nothing may panic. When a conversion succeeds, the DDS it wrote must read
//! back with the sizes the converter reported.

#![no_main]

use cotoroid_assets::dds::Dds;
use cotoroid_assets::texture::{convert_tga, convert_tpc};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    for out in [convert_tpc(data), convert_tga(data)].into_iter().flatten() {
        let dds = Dds::read(&out.dds).expect("the converter writes valid DDS");
        assert_eq!((dds.width, dds.height), (out.width, out.height));
        assert_eq!(dds.mips(), out.mips);
        assert_eq!(dds.is_cube(), out.kind == cotoroid_assets::texture::TextureKind::Cube);
    }
    let _ = Dds::read(data);
});
