// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the GFF reader into the ARE view and
//! the blueprint views (the same mixed labels and types stress both).

#![no_main]

use cotoroid_formats::are::Are;
use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::Gff;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(gff) = Gff::parse(data) {
        let _ = Are::from_gff(&gff);
        for kind in [
            BlueprintKind::Utc,
            BlueprintKind::Utp,
            BlueprintKind::Utd,
            BlueprintKind::Utw,
            BlueprintKind::Utt,
            BlueprintKind::Uts,
            BlueprintKind::Ute,
            BlueprintKind::Utm,
        ] {
            let _ = Blueprint::from_gff(&gff, kind);
        }
    }
});
