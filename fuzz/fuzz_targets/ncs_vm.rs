// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes decoded as NCS and run on the VM with the
//! recording stub host, a small instruction budget and small limits.
//!
//! The registry is the synthetic one from the VM tests (invented names). The
//! run must end (completed, aborted or budget exhausted) without panicking,
//! stay within its limits, and give the same report when repeated; every
//! continuation the stub receives must resume without panicking and survive
//! a serde round trip unchanged.

#![no_main]

use std::sync::OnceLock;

use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::vm::{Limits, ObjectId, Program, ScriptContext, StubHost, Vm};
use libfuzzer_sys::fuzz_target;

const BUDGET: u64 = 4_096;
const MAX_CELLS: usize = 1_024;

fn registry() -> &'static ActionRegistry {
    static REGISTRY: OnceLock<ActionRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        ActionRegistry::from_nss_bytes(include_bytes!(
            "../../crates/cotoroid-ncs/tests/fixtures/synthetic_vm.nss"
        ))
        .expect("the synthetic registry parses")
    })
}

fuzz_target!(|data: &[u8]| {
    let Ok(program) = Program::from_bytes("fuzz", data) else {
        return;
    };
    let limits = Limits {
        instruction_budget: BUDGET,
        max_stack_cells: MAX_CELLS,
        max_call_depth: 64,
        max_string_len: 1_024,
        max_string_bytes: 64 * 1_024,
    };
    let vm = Vm::new(registry()).with_limits(limits);
    let ctx = ScriptContext::new(ObjectId(7));

    let mut host = StubHost::following(vm, &program, 2, 16);
    let report = vm.run(&program, &ctx, &mut host);
    assert!(report.instructions <= BUDGET);
    assert!(report.stack.len() <= MAX_CELLS);
    assert!(report.peak_stack_cells <= MAX_CELLS);
    for followed in host.followed() {
        assert!(followed.instructions <= BUDGET);
    }

    let mut again = StubHost::following(vm, &program, 2, 16);
    assert_eq!(vm.run(&program, &ctx, &mut again), report);

    for received in host.continuations() {
        let cont = &received.continuation;
        let json = serde_json::to_vec(cont).expect("a continuation serialises");
        let back: cotoroid_ncs::vm::Continuation =
            serde_json::from_slice(&json).expect("and deserialises");
        assert_eq!(&back, cont);
        let a = vm.resume(&program, cont, &cont.context, &mut StubHost::new());
        assert!(a.instructions <= BUDGET);
    }
});
