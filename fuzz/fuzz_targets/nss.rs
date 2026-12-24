// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the `nwscript.nss` declaration parser
//! and the action registry built on it.
//!
//! A source that parses yields routine ids equal to declaration order, and
//! every name found by lookup maps back to its routine.

#![no_main]

use cotoroid_ncs::ActionRegistry;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(registry) = ActionRegistry::from_nss_bytes(data) else {
        return;
    };
    for (i, routine) in registry.routines().iter().enumerate() {
        assert_eq!(usize::from(routine.id), i);
        let found = registry
            .routine_by_name(&routine.name)
            .expect("a declared routine is found by name");
        assert_eq!(found.id, routine.id);
    }
    for constant in registry.constants() {
        let _ = registry.resolve_const(&constant.name);
    }
    let _ = registry.summary();
});
