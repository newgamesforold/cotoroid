// SPDX-License-Identifier: GPL-3.0-or-later

//! Local-only check against the owner's real `nwscript.nss`.
//!
//! Run with `COTOROID_NWSCRIPT_NSS=<path> cargo test -p cotoroid-ncs --test
//! local_t1 -- --ignored --nocapture`. This test prints counts only: never
//! names, comments or any other text from the file.

use cotoroid_ncs::ActionRegistry;

#[test]
#[ignore = "needs a local nwscript.nss named by COTOROID_NWSCRIPT_NSS"]
fn local_real_nwscript_parses() {
    let Some(path) = std::env::var_os("COTOROID_NWSCRIPT_NSS") else {
        println!("COTOROID_NWSCRIPT_NSS is not set; skipping");
        return;
    };
    let bytes = std::fs::read(&path).expect("read the file named by COTOROID_NWSCRIPT_NSS");
    let registry = match ActionRegistry::from_nss_bytes(&bytes) {
        Ok(r) => r,
        Err(e) => panic!("parse failed: kind={} line={:?}", e.kind(), e.line()),
    };
    let summary = registry.summary();
    println!(
        "constants={} routines={} max_params={}",
        summary.constants, summary.routines, summary.max_params
    );
    assert!(!registry.routines().is_empty());
    for (i, r) in registry.routines().iter().enumerate() {
        assert_eq!(usize::from(r.id), i, "routine ids must be contiguous");
    }
    assert_eq!(registry.constants().len(), summary.constants);
}
