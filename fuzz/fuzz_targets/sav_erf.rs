// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the strict save-container reader
//! (`SAVEGAME.sav` and the module archives nested in it). Anything the owned
//! reader accepts must be writable and read back equal; an archive the reader
//! calls canonical must be rewritten byte for byte.

#![no_main]

use cotoroid_save::container::{ErfArchive, ErfLimits, ErfTables};
use cotoroid_save::ModuleSummary;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let nested = ErfTables::from_slice(data, ErfLimits::for_depth(2));
    let _ = ModuleSummary::from_bytes(data, 2);
    let outer = ErfTables::from_slice(data, ErfLimits::for_depth(1));
    if let Ok(tables) = &outer {
        assert!(tables.file_len == data.len() as u64);
        for i in 0..tables.entries.len() {
            assert!(tables.entry_slice(data, i).is_ok());
        }
    }
    match ErfArchive::from_bytes(data, 1) {
        Ok(archive) => {
            assert!(outer.is_ok());
            let written = archive.to_bytes().expect("a parsed archive must be writable");
            let again = ErfArchive::from_bytes(&written, 1).expect("a written archive must parse");
            assert_eq!(archive, again);
            assert_eq!(written, again.to_bytes().expect("rewrite"));
            if outer.as_ref().is_ok_and(ErfTables::canonical) {
                assert_eq!(written, data, "a canonical archive must rewrite byte for byte");
            }
            for i in 0..archive.entries.len() {
                let _ = archive.open_nested(i);
            }
        }
        Err(_) => assert!(outer.is_err()),
    }
    let _ = nested;
});
