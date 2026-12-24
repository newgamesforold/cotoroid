// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes through the GFF reader into the GIT view.
//!
//! The view must never panic, and a GIT it accepts lists its objects in
//! (kind, index) order.

#![no_main]

use cotoroid_formats::gff::Gff;
use cotoroid_formats::git::Git;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(gff) = Gff::parse(data) {
        if let Ok(git) = Git::from_gff(&gff) {
            let keys: Vec<_> = git.objects.iter().map(|o| (o.kind, o.index)).collect();
            assert!(keys.windows(2).all(|w| w[0] < w[1]));
        }
    }
});
