// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the typed views of the GFF files of a
//! save folder (`savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res`,
//! `pifo.ifo`). A global-variable set that parses must write and parse back
//! equal.

#![no_main]

use cotoroid_save::{GlobalVars, PartyTable, PlayerTemplate, SaveInfo};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = SaveInfo::parse(data);
    let _ = PartyTable::parse(data);
    let _ = PlayerTemplate::parse(data);
    if let Ok(g) = GlobalVars::parse(data) {
        let bytes = g
            .to_gff()
            .to_bytes()
            .expect("parsed globals must be writable");
        let back = GlobalVars::parse(&bytes).expect("written globals must parse");
        assert_eq!(g.counts(), back.counts());
        assert_eq!(g.to_gff(), back.to_gff());
    }
});
