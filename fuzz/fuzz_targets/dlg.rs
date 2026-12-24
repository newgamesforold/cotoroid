// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the typed DLG view.
//!
//! Beyond "no panic": validation must account for every node (reachable plus
//! unreachable equals the node count), the reference lists must not panic,
//! and a view that can be written must read back to a view that writes the
//! same bytes. (Models are compared through their bytes, not with `==`,
//! because float fields may hold NaN.)

#![no_main]

use cotoroid_formats::dlg::Dlg;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(dlg) = Dlg::parse(data) else {
        return;
    };
    let v = dlg.validate();
    assert_eq!(
        v.reachable_entries + v.unreachable_entries.len(),
        dlg.entries.len()
    );
    assert_eq!(
        v.reachable_replies + v.unreachable_replies.len(),
        dlg.replies.len()
    );
    assert!(v.links_in_range <= v.links_checked);
    let _ = (dlg.script_refs(), dlg.sound_refs(), dlg.strref_refs());
    let _ = (dlg.quest_refs(), dlg.empty_text_nodes(), dlg.anomalies());
    let _ = dlg.unmodelled_labels();
    if let Ok(written) = dlg.to_bytes() {
        let again = Dlg::parse(&written).expect("a written DLG must parse");
        assert_eq!(written, again.to_bytes().expect("rewrite"));
    }
});
