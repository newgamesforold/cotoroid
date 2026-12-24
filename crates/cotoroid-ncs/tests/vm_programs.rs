// SPDX-License-Identifier: GPL-3.0-or-later

//! Hand-assembled programs: subroutines, globals, structures, strings,
//! vectors, integer edge cases, continuations, budgets and the host
//! boundary. Every program is synthetic.

mod vm_common;

use cotoroid_formats::ncs::Opcode;
use cotoroid_ncs::vm::{
    ActionHandler, BoundHost, Continuation, EngineHandle, EngineType, HostError, HostValue, Limits,
    ObjectId, Outcome, ScriptContext, StubHost, Value, Vector, Vm, VmError,
};
use cotoroid_ncs::{Binder, NssType, Signature};
use vm_common::*;

fn completed(report: &cotoroid_ncs::vm::RunReport) -> Option<Value> {
    match &report.outcome {
        Outcome::Completed { return_value } => return_value.clone(),
        other => panic!("expected completion, got {other:?}"),
    }
}

fn aborted(report: &cotoroid_ncs::vm::RunReport) -> &VmError {
    match &report.outcome {
        Outcome::Aborted { error } => error,
        other => panic!("expected an abort, got {other:?}"),
    }
}

#[test]
fn smoke_registry_parses_with_expected_ids() {
    let reg = registry();
    assert_eq!(reg.routines().len(), 17);
    assert_eq!(reg.routine(rid::LATER).unwrap().name, "VmLater");
    assert_eq!(reg.routine(rid::TAKE_ALL).unwrap().params.len(), 9);
}

#[test]
fn empty_program_completes_with_no_value() {
    let r = run(vec![]);
    assert_eq!(completed(&r), None);
    assert_eq!(r.instructions, 0);
}

#[test]
fn starting_conditional_shape_returns_int() {
    // int StartingConditional() { return 2 + 3; }
    //   RSADDI; JSR main; RETN; main: CONSTI 2; CONSTI 3; ADDII;
    //   CPDOWNSP -8 4; MOVSP -4; RETN
    let r = run(vec![
        n(Opcode::RsAddI),              // 13
        jump(Opcode::Jsr, 8),           // 15 -> 23
        n(Opcode::Retn),                // 21
        ci(2),                          // 23
        ci(3),                          // 29
        n(Opcode::AddII),               // 35
        stack(Opcode::CpDownSp, -8, 4), // 37
        movsp(-4),                      // 45
        n(Opcode::Retn),                // 51
    ]);
    assert_eq!(completed(&r), Some(int(5)));
    assert_eq!(r.stack, vec![int(5)]);
    assert_eq!(r.peak_call_depth, 1);
}

/// Recursive factorial through `JSR`: fact(n) = n <= 1 ? 1 : n * fact(n - 1),
/// with the compiler's calling convention (the caller reserves the return
/// slot and pushes the argument; the callee writes the slot).
#[test]
fn recursion_via_jsr_computes_factorial() {
    let ops = asm(vec![
        n(Opcode::RsAddI).into(), // [ret]
        ci(6).into(),             // [ret, n]
        to(Opcode::Jsr, "fact"),
        movsp(-4).into(), // [ret]
        n(Opcode::Retn).into(),
        label("fact"),                        // [.., ret, n]
        stack(Opcode::CpTopSp, -4, 4).into(), // [.., ret, n, n]
        ci(1).into(),
        n(Opcode::LeqII).into(), // [.., ret, n, n<=1]
        to(Opcode::Jz, "recurse"),
        ci(1).into(),                           // [.., ret, n, 1]
        stack(Opcode::CpDownSp, -12, 4).into(), // ret = 1
        movsp(-4).into(),                       // [.., ret, n]
        n(Opcode::Retn).into(),
        label("recurse"),
        n(Opcode::RsAddI).into(),             // [.., ret, n, slot]
        stack(Opcode::CpTopSp, -8, 4).into(), // [.., ret, n, slot, n]
        ci(1).into(),
        n(Opcode::SubII).into(), // [.., ret, n, slot, n-1]
        to(Opcode::Jsr, "fact"),
        movsp(-4).into(),                       // [.., ret, n, slot]
        stack(Opcode::CpTopSp, -8, 4).into(),   // [.., ret, n, slot, n]
        n(Opcode::MulII).into(),                // [.., ret, n, slot*n]
        stack(Opcode::CpDownSp, -12, 4).into(), // ret = slot*n
        movsp(-4).into(),                       // [.., ret, n]
        n(Opcode::Retn).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed(&r), Some(int(720)));
    assert_eq!(r.stack, vec![int(720)]);
    assert_eq!(r.peak_call_depth, 6);
}

/// Globals: the compiler's `_global` shape with `SAVEBP`/`RESTOREBP`, and a
/// function reading and writing globals through `CPTOPBP`/`CPDOWNBP` and
/// `INCIBP`/`DECIBP`.
#[test]
fn globals_via_savebp() {
    let ops = asm(vec![
        n(Opcode::RsAddI).into(), // [result]
        to(Opcode::Jsr, "_global"),
        n(Opcode::Retn).into(),
        label("_global"),
        n(Opcode::RsAddI).into(), // g0
        ci(10).into(),
        stack(Opcode::CpDownSp, -8, 4).into(), // g0 = 10
        movsp(-4).into(),
        n(Opcode::RsAddI).into(), // g1 = 0
        n(Opcode::SaveBp).into(), // [result, g0, g1, savedBP]
        to(Opcode::Jsr, "main"),
        n(Opcode::RestoreBp).into(),            // [result, g0, g1]
        stack(Opcode::CpTopSp, -4, 4).into(),   // push g1
        stack(Opcode::CpDownSp, -16, 4).into(), // result = g1
        movsp(-12).into(),                      // [result]
        n(Opcode::Retn).into(),
        label("main"),
        stack(Opcode::CpTopBp, -8, 4).into(), // push g0
        ci(5).into(),
        n(Opcode::AddII).into(),
        stack(Opcode::CpDownBp, -4, 4).into(), // g1 = g0 + 5
        movsp(-4).into(),
        off(Opcode::IncIBp, -4).into(), // g1++
        off(Opcode::IncIBp, -4).into(), // g1++
        off(Opcode::DecIBp, -4).into(), // g1--
        off(Opcode::DecIBp, -8).into(), // g0-- (not read back)
        n(Opcode::Retn).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed(&r), Some(int(16)));
    assert_eq!(r.stack, vec![int(16)]);
}

/// The shape of a shipped script: `main` leaves one cell too many (a local it
/// never cleaned on one branch), so the global epilogue's `RESTOREBP` pops that
/// cell instead of the saved base pointer. The run ends normally (ADR-0011
/// amendment 1); the script's work was done before the epilogue.
#[test]
fn an_unbalanced_main_does_not_abort_the_global_epilogue() {
    let ops = asm(vec![
        n(Opcode::RsAddI).into(), // [result]
        to(Opcode::Jsr, "_global"),
        n(Opcode::Retn).into(),
        label("_global"),
        n(Opcode::RsAddI).into(), // g0
        ci(10).into(),
        stack(Opcode::CpDownSp, -8, 4).into(), // g0 = 10
        movsp(-4).into(),
        n(Opcode::SaveBp).into(), // [result, g0, savedBP]
        to(Opcode::Jsr, "main"),
        n(Opcode::RestoreBp).into(), // pops 1001, not the saved BP
        movsp(-8).into(),            // the saved BP and g0 (4 bytes each)
        n(Opcode::Retn).into(),
        label("main"),
        ci(1001).into(), // the extra cell
        n(Opcode::Retn).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed(&r), Some(int(0)));
    assert_eq!(r.stack, vec![int(0)]);
}

#[test]
fn restorebp_of_a_value_that_is_not_a_base_pointer_does_not_abort() {
    // ADR-0011 amendment 1: the cell is popped and `BP` becomes 0.
    let r = run(vec![ci(3), n(Opcode::RestoreBp)]);
    assert_eq!(completed(&r), None);
    assert!(r.stack.is_empty());
    let r = run(vec![ci(400), n(Opcode::RestoreBp)]);
    assert_eq!(completed(&r), None);
    assert!(r.stack.is_empty());
    // SAVEBP then RESTOREBP is a no-op on BP and the stack.
    let r = run(vec![ci(1), n(Opcode::SaveBp), n(Opcode::RestoreBp)]);
    assert_eq!(r.stack, vec![int(1)]);
}

#[test]
fn struct_copy_and_compare() {
    // Two 3-cell structures {int, string, object}; copy one over the other
    // with CPDOWNSP, then compare with EQUALTT / NEQUALTT.
    let base = vec![
        ci(1),
        cs("a"),
        co(1), // OBJECT_INVALID
        ci(2),
        cs("b"),
        co(0), // OBJECT_SELF
    ];
    let mut ne = base.clone();
    ne.push(size(Opcode::NEqualTT, 12));
    assert_eq!(completed(&run(ne)), Some(int(1)));

    let mut eq = base.clone();
    eq.push(size(Opcode::EqualTT, 12));
    assert_eq!(completed(&run(eq)), Some(int(0)));

    // Copy the first struct over the second, then they are equal.
    let mut copy = base.clone();
    copy.extend([
        stack(Opcode::CpTopSp, -24, 12),  // push copy of struct 1
        stack(Opcode::CpDownSp, -24, 12), // overwrite struct 2
        movsp(-12),
    ]);
    let r = run(copy.clone());
    assert_eq!(
        r.stack,
        vec![
            int(1),
            string("a"),
            object(ObjectId::INVALID),
            int(1),
            string("a"),
            object(ObjectId::INVALID)
        ]
    );
    copy.push(size(Opcode::EqualTT, 12));
    assert_eq!(completed(&run(copy)), Some(int(1)));
}

#[test]
fn struct_compare_with_mismatched_cell_types_aborts() {
    let r = run(vec![ci(1), cf(1.0), size(Opcode::EqualTT, 4)]);
    assert_eq!(aborted(&r).kind(), "type_mismatch");
}

#[test]
fn destruct_keeps_a_member() {
    // struct {1, 2, 3, 4}; keep 8 bytes at offset 4 -> {2, 3}
    let r = run(vec![ci(1), ci(2), ci(3), ci(4), destruct(16, 4, 8)]);
    assert_eq!(r.stack, vec![int(2), int(3)]);
}

#[test]
fn string_ops() {
    let r = run(vec![cs("ab"), cs("cd"), n(Opcode::AddSS)]);
    assert_eq!(completed(&r), Some(string("abcd")));
    let r = run(vec![cs("x"), cs("x"), n(Opcode::EqualSS)]);
    assert_eq!(completed(&r), Some(int(1)));
    // Case matters.
    let r = run(vec![cs("x"), cs("X"), n(Opcode::EqualSS)]);
    assert_eq!(completed(&r), Some(int(1)));
    let r = run(vec![cs("x"), cs("X"), n(Opcode::NEqualSS)]);
    assert_eq!(completed(&r), Some(int(0)));
    // Raw bytes survive.
    let r = run(vec![(
        Opcode::ConstS,
        cotoroid_formats::ncs::Operands::Str(vec![0xE9, 0x00, 0xFF]),
    )]);
    match completed(&r) {
        Some(Value::String(s)) => assert_eq!(s.as_bytes(), &[0xE9, 0x00, 0xFF]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn string_length_limit_aborts() {
    let limits = Limits {
        max_string_len: 3,
        ..Limits::default()
    };
    let r = run_with(vec![cs("ab"), cs("cd"), n(Opcode::AddSS)], limits);
    assert_eq!(aborted(&r).kind(), "string_too_long");
    let limits = Limits {
        max_string_bytes: 5,
        ..Limits::default()
    };
    let r = run_with(vec![cs("ab"), cs("cd"), n(Opcode::AddSS)], limits);
    assert_eq!(aborted(&r).kind(), "string_budget");
}

#[test]
fn vector_ops_keep_x_deepest() {
    let v = |x: f32, y: f32, z: f32| [cf(x), cf(y), cf(z)];
    let mut ops: Vec<_> = v(1.0, 2.0, 3.0).into();
    ops.extend(v(10.0, 20.0, 30.0));
    ops.push(n(Opcode::AddVV));
    assert_eq!(run(ops).stack, vec![float(11.0), float(22.0), float(33.0)]);

    let mut ops: Vec<_> = v(10.0, 20.0, 30.0).into();
    ops.extend(v(1.0, 2.0, 3.0));
    ops.push(n(Opcode::SubVV));
    assert_eq!(run(ops).stack, vec![float(9.0), float(18.0), float(27.0)]);

    let mut ops: Vec<_> = v(1.0, 2.0, 3.0).into();
    ops.push(cf(2.0));
    ops.push(n(Opcode::MulVF));
    assert_eq!(run(ops).stack, vec![float(2.0), float(4.0), float(6.0)]);

    let mut ops = vec![cf(2.0)];
    ops.extend(v(1.0, 2.0, 3.0));
    ops.push(n(Opcode::MulFV));
    assert_eq!(run(ops).stack, vec![float(2.0), float(4.0), float(6.0)]);

    let mut ops: Vec<_> = v(2.0, 4.0, 8.0).into();
    ops.push(cf(2.0));
    ops.push(n(Opcode::DivVF));
    assert_eq!(run(ops).stack, vec![float(1.0), float(2.0), float(4.0)]);

    let mut ops = vec![cf(8.0)];
    ops.extend(v(1.0, 2.0, 4.0));
    ops.push(n(Opcode::DivFV));
    assert_eq!(run(ops).stack, vec![float(8.0), float(4.0), float(2.0)]);

    // Vector equality is a 12-byte EQUALTT.
    let mut ops: Vec<_> = v(1.0, 2.0, 3.0).into();
    ops.extend(v(1.0, 2.0, 3.0));
    ops.push(size(Opcode::EqualTT, 12));
    assert_eq!(completed(&run(ops)), Some(int(1)));

    // Division of a vector by zero aborts.
    let mut ops: Vec<_> = v(1.0, 2.0, 3.0).into();
    ops.push(cf(0.0));
    ops.push(n(Opcode::DivVF));
    assert_eq!(aborted(&run(ops)).kind(), "division_by_zero");
}

#[test]
fn integer_edge_cases() {
    let bin = |a: i32, b: i32, op: Opcode| run(vec![ci(a), ci(b), n(op)]);
    // Wrapping, never trapping, for + - * and negation.
    assert_eq!(
        completed(&bin(i32::MAX, 1, Opcode::AddII)),
        Some(int(i32::MIN))
    );
    assert_eq!(
        completed(&bin(i32::MIN, 1, Opcode::SubII)),
        Some(int(i32::MAX))
    );
    assert_eq!(completed(&bin(0x4000_0000, 4, Opcode::MulII)), Some(int(0)));
    assert_eq!(
        completed(&run(vec![ci(i32::MIN), n(Opcode::NegI)])),
        Some(int(i32::MIN))
    );
    // Division truncates toward zero; remainder takes the dividend's sign.
    assert_eq!(completed(&bin(-7, 2, Opcode::DivII)), Some(int(-3)));
    assert_eq!(completed(&bin(-7, 2, Opcode::ModII)), Some(int(-1)));
    assert_eq!(completed(&bin(7, -2, Opcode::ModII)), Some(int(1)));
    // Division and modulo by zero abort.
    assert_eq!(
        aborted(&bin(1, 0, Opcode::DivII)).kind(),
        "division_by_zero"
    );
    assert_eq!(
        aborted(&bin(1, 0, Opcode::ModII)).kind(),
        "division_by_zero"
    );
    // i32::MIN / -1 and i32::MIN % -1 abort (the quotient does not fit).
    assert_eq!(
        aborted(&bin(i32::MIN, -1, Opcode::DivII)).kind(),
        "integer_overflow"
    );
    assert_eq!(
        aborted(&bin(i32::MIN, -1, Opcode::ModII)).kind(),
        "integer_overflow"
    );
    // Shifts: count modulo 32.
    assert_eq!(completed(&bin(1, 33, Opcode::ShLeftII)), Some(int(2)));
    assert_eq!(
        completed(&bin(1, -1, Opcode::ShLeftII)),
        Some(int(i32::MIN))
    );
    // SHRIGHT keeps the sign and shifts the magnitude.
    assert_eq!(completed(&bin(-5, 1, Opcode::ShRightII)), Some(int(-2)));
    assert_eq!(completed(&bin(5, 1, Opcode::ShRightII)), Some(int(2)));
    // USHRIGHT is arithmetic (sign bits shifted in): -5 >> 1 == -3.
    assert_eq!(completed(&bin(-5, 1, Opcode::UShRightII)), Some(int(-3)));
    assert_eq!(completed(&bin(-1, 31, Opcode::UShRightII)), Some(int(-1)));
    // Float division by zero aborts too, for either zero.
    let r = run(vec![cf(1.0), cf(-0.0), n(Opcode::DivFF)]);
    assert_eq!(aborted(&r).kind(), "division_by_zero");
    let r = run(vec![ci(1), cf(0.0), n(Opcode::DivIF)]);
    assert_eq!(aborted(&r).kind(), "division_by_zero");
    let r = run(vec![cf(1.0), ci(0), n(Opcode::DivFI)]);
    assert_eq!(aborted(&r).kind(), "division_by_zero");
}

#[test]
fn float_comparisons_are_ieee() {
    let nan = f32::NAN;
    let cmp = |a: f32, b: f32, op: Opcode| completed(&run(vec![cf(a), cf(b), n(op)]));
    assert_eq!(cmp(nan, nan, Opcode::EqualFF), Some(int(0)));
    assert_eq!(cmp(nan, nan, Opcode::NEqualFF), Some(int(1)));
    assert_eq!(cmp(0.0, -0.0, Opcode::EqualFF), Some(int(1)));
    assert_eq!(cmp(1.0, 1.0 + f32::EPSILON, Opcode::EqualFF), Some(int(0)));
    assert_eq!(cmp(nan, 1.0, Opcode::GeqFF), Some(int(0)));
    assert_eq!(cmp(2.0, 1.0, Opcode::GtFF), Some(int(1)));
}

// ---- STORE_STATE and continuations ---------------------------------------------

/// The compiler's shape for `VmLater(1.5, <block>)` inside a function with
/// one local, in a script with one global:
///
/// ```text
///         JSR _global ; RETN
/// _global: CONSTI 100 (g0) ; SAVEBP ; JSR main ; RESTOREBP ; MOVSP -4 ; RETN
/// main:    CONSTI 7 (l0)
///          STORE_STATE bp=4 sp=4      ; resume = here + 16
///          JMP over
///          <block: VmAdd(g0, l0); l0++ ; RETN>
/// over:    CONSTF 1.5 ; ACTION VmLater 2 ; MOVSP -4 ; RETN
/// ```
fn delayed_program() -> Vec<(Opcode, cotoroid_formats::ncs::Operands)> {
    asm(vec![
        to(Opcode::Jsr, "_global"),
        n(Opcode::Retn).into(),
        label("_global"),
        ci(100).into(),
        n(Opcode::SaveBp).into(),
        to(Opcode::Jsr, "main"),
        n(Opcode::RestoreBp).into(),
        movsp(-4).into(),
        n(Opcode::Retn).into(),
        label("main"),
        ci(7).into(),
        store_state(4, 4).into(),
        to(Opcode::Jmp, "over"),
        // the stored block
        stack(Opcode::CpTopSp, -4, 4).into(), // push l0
        stack(Opcode::CpTopBp, -4, 4).into(), // push g0
        action(rid::ADD, 2).into(),           // VmAdd(g0, l0)
        movsp(-4).into(),
        off(Opcode::IncISp, -4).into(), // l0++ (the block's own copy)
        n(Opcode::Retn).into(),
        label("over"),
        cf(1.5).into(),
        action(rid::LATER, 2).into(),
        movsp(-4).into(),
        n(Opcode::Retn).into(),
    ])
}

#[test]
fn store_state_captures_and_resume_reproduces_stack_and_result() {
    let prog = program(delayed_program());
    let store_at = prog
        .instructions()
        .iter()
        .find(|i| i.opcode == Opcode::StoreState)
        .unwrap()
        .offset;

    let reg = registry();
    let vm = Vm::new(&reg);
    let mut host = StubHost::new();
    let r = vm.run(&prog, &ctx(), &mut host);
    assert!(
        matches!(r.outcome, Outcome::Completed { .. }),
        "{:?}",
        r.outcome
    );
    assert!(r.stack.is_empty());
    assert!(
        r.pending_state.is_none(),
        "VmLater consumed the stored state"
    );
    assert_eq!(host.calls().len(), 1);
    assert_eq!(host.calls()[0].routine, rid::LATER);
    assert_eq!(
        host.calls()[0].arg_types,
        vec![NssType::Float, NssType::Action]
    );
    assert_eq!(host.continuations().len(), 1);
    let cont: Continuation = host.continuations()[0].continuation.clone();
    assert_eq!(cont.resume_offset, store_at + 16);
    assert_eq!(cont.globals, vec![int(100)]);
    assert_eq!(cont.locals, vec![int(7)]);
    assert_eq!(cont.context, ctx());
    assert_eq!(cont.script, *prog.script());

    // Resume: VmAdd receives (100, 7); the final stack is globals ++ locals
    // with the block's increment applied.
    let mut host2 = StubHost::new();
    let r2 = vm.resume(&prog, &cont, &cont.context, &mut host2);
    assert!(
        matches!(r2.outcome, Outcome::Completed { .. }),
        "{:?}",
        r2.outcome
    );
    assert_eq!(r2.stack, vec![int(100), int(8)]);
    assert_eq!(host2.calls().len(), 1);
    assert_eq!(host2.calls()[0].routine, rid::ADD);

    // Deterministic: a second resume is identical, and a serde round trip
    // gives an equal continuation that resumes identically.
    let r3 = vm.resume(&prog, &cont, &cont.context, &mut StubHost::new());
    assert_eq!(r2, r3);
    let json = serde_json::to_string(&cont).unwrap();
    let back: Continuation = serde_json::from_str(&json).unwrap();
    assert_eq!(back, cont);
    let r4 = vm.resume(&prog, &back, &back.context, &mut StubHost::new());
    assert_eq!(r2, r4);
}

#[test]
fn host_receives_continuation_with_mock_values() {
    // The VmAdd inside the block, bound to a mock, sees (g0, l0) = (100, 7).
    let prog = program(delayed_program());
    let reg = registry();
    let vm = Vm::new(&reg);
    let mut stub = StubHost::new();
    vm.run(&prog, &ctx(), &mut stub);
    let cont = stub.continuations()[0].continuation.clone();
    let binding = bind_mock(&["VmAdd"]);
    let mut host = BoundHost::new(
        &binding,
        Mock {
            reply: Some(HostValue::Int(0)),
            seen: Vec::new(),
        },
    );
    vm.resume(&prog, &cont, &cont.context, &mut host);
    assert_eq!(
        host.state.seen,
        vec![vec![HostValue::Int(100), HostValue::Int(7)]]
    );
}

#[test]
fn resume_against_another_script_is_refused() {
    let prog = program(delayed_program());
    let reg = registry();
    let vm = Vm::new(&reg);
    let mut host = StubHost::new();
    vm.run(&prog, &ctx(), &mut host);
    let cont = host.continuations()[0].continuation.clone();
    let other = program(vec![n(Opcode::Nop)]);
    let r = vm.resume(&other, &cont, &cont.context, &mut StubHost::new());
    assert_eq!(aborted(&r).kind(), "wrong_script");
    assert_eq!(r.instructions, 0);
    // A resume offset that is not an instruction start.
    let mut bad = cont.clone();
    bad.resume_offset += 1;
    let r = vm.resume(&prog, &bad, &bad.context, &mut StubHost::new());
    assert_eq!(aborted(&r).kind(), "bad_jump");
}

#[test]
fn assign_style_resume_uses_the_given_caller() {
    #[derive(Debug, Default)]
    struct Seen(Vec<ObjectId>);
    fn pick(
        state: &mut Seen,
        call: cotoroid_ncs::vm::ActionCall<'_>,
    ) -> Result<HostValue, HostError> {
        if let Some(HostValue::Object(o)) = call.args.first() {
            state.0.push(*o);
        }
        Ok(HostValue::Object(call.context.caller))
    }
    let reg = registry();
    let mut binder = Binder::<ActionHandler<Seen>>::new();
    binder
        .register(
            "VmPick",
            Signature {
                ret: NssType::Object,
                params: vec![NssType::Object],
            },
            pick,
        )
        .unwrap();
    let binding = binder.bind(&reg);
    // STORE_STATE with no consumer: the state stays pending in the report.
    let ops = asm(vec![
        store_state(0, 0).into(),
        to(Opcode::Jmp, "over"),
        action(rid::PICK, 0).into(), // VmPick(OBJECT_SELF)
        co(0).into(),                // and an explicit OBJECT_SELF
        action(rid::PICK, 1).into(),
        movsp(-8).into(),
        n(Opcode::Retn).into(),
        label("over"),
        n(Opcode::Retn).into(),
    ]);
    let prog = program(ops);
    let vm = Vm::new(&reg);
    let r = vm.run(&prog, &ctx(), &mut StubHost::new());
    let cont = r
        .pending_state
        .clone()
        .expect("STORE_STATE without consumer stays pending");
    assert_eq!(cont.context.caller, CALLER);
    let mut host = BoundHost::new(&binding, Seen::default());
    let assignee = ObjectId(0x55);
    let r = vm.resume(&prog, &cont, &ScriptContext::new(assignee), &mut host);
    assert!(
        matches!(r.outcome, Outcome::Completed { .. }),
        "{:?}",
        r.outcome
    );
    assert_eq!(host.state.0, vec![assignee, assignee]);
}

#[test]
fn action_without_stored_state_aborts() {
    let r = run(vec![action(rid::DO, 1)]);
    assert_eq!(aborted(&r).kind(), "no_stored_state");
}

#[test]
fn store_state_with_bad_resume_point_aborts() {
    // STORE_STATE as the last instruction: offset + 16 is not an instruction.
    let r = run(vec![store_state(0, 0)]);
    assert_eq!(aborted(&r).kind(), "bad_jump");
    // Capturing more globals than lie below BP.
    let r = run(vec![
        ci(1),
        store_state(4, 0),
        jump(Opcode::Jmp, 6),
        n(Opcode::Retn),
    ]);
    assert_eq!(aborted(&r).kind(), "bad_stack_access");
}

#[test]
fn stub_host_follows_continuations_with_depth_cap() {
    let prog = program(delayed_program());
    let reg = registry();
    let vm = Vm::new(&reg);
    let mut host = StubHost::following(vm, &prog, 1, 16);
    let r = vm.run(&prog, &ctx(), &mut host);
    assert!(matches!(r.outcome, Outcome::Completed { .. }));
    assert_eq!(host.followed().len(), 1);
    assert_eq!(host.followed()[0].depth, 1);
    assert!(matches!(
        host.followed()[0].outcome,
        Outcome::Completed { .. }
    ));
    // The nested call (VmAdd) is recorded at depth 1.
    let depths: Vec<(u16, usize)> = host.calls().iter().map(|c| (c.routine, c.depth)).collect();
    assert_eq!(depths, vec![(rid::LATER, 0), (rid::ADD, 1)]);
    // Depth 0 disables following.
    let mut host = StubHost::following(vm, &prog, 0, 16);
    vm.run(&prog, &ctx(), &mut host);
    assert!(host.followed().is_empty());
}

// ---- budget ------------------------------------------------------------------------

#[test]
fn infinite_loop_exhausts_the_budget() {
    let limits = Limits {
        instruction_budget: 1000,
        ..Limits::default()
    };
    let r = run_with(vec![jump(Opcode::Jmp, 0)], limits);
    assert_eq!(r.outcome, Outcome::BudgetExhausted);
    assert_eq!(r.instructions, 1000);
}

#[test]
fn a_run_with_the_default_limits_stops_at_131071_instructions() {
    let r = run_with(vec![jump(Opcode::Jmp, 0)], Limits::default());
    assert_eq!(r.outcome, Outcome::BudgetExhausted);
    assert_eq!(r.instructions, 131_071);
}

#[test]
fn runaway_recursion_hits_call_depth() {
    let limits = Limits {
        max_call_depth: 50,
        ..Limits::default()
    };
    let r = run_with(vec![jump(Opcode::Jsr, 0)], limits);
    assert_eq!(aborted(&r).kind(), "call_depth");
    assert_eq!(r.peak_call_depth, 50);
}

#[test]
fn stack_growth_hits_the_cell_limit() {
    let limits = Limits {
        max_stack_cells: 100,
        ..Limits::default()
    };
    // CONSTI 1; JMP -6
    let r = run_with(vec![ci(1), jump(Opcode::Jmp, -6)], limits);
    assert_eq!(aborted(&r).kind(), "stack_overflow");
    assert_eq!(r.peak_stack_cells, 100);
}

// ---- host boundary --------------------------------------------------------------------

#[derive(Debug, Default)]
struct Mock {
    reply: Option<HostValue>,
    seen: Vec<Vec<HostValue>>,
}

fn mock_handler(
    state: &mut Mock,
    call: cotoroid_ncs::vm::ActionCall<'_>,
) -> Result<HostValue, HostError> {
    state.seen.push(call.args.clone());
    Ok(state.reply.clone().unwrap_or(HostValue::Void))
}

fn bind_mock(names: &[&str]) -> cotoroid_ncs::Binding<ActionHandler<Mock>> {
    let reg = registry();
    let mut binder = Binder::<ActionHandler<Mock>>::new();
    for name in names {
        let sig = reg
            .routine_by_name(name)
            .expect("routine exists")
            .signature();
        binder
            .register(name, sig, mock_handler)
            .expect("registers once");
    }
    binder.bind(&reg)
}

fn run_mock(
    ops: Vec<(Opcode, cotoroid_formats::ncs::Operands)>,
    names: &[&str],
    reply: Option<HostValue>,
) -> (cotoroid_ncs::vm::RunReport, Mock) {
    let reg = registry();
    let binding = bind_mock(names);
    let mut host = BoundHost::new(
        &binding,
        Mock {
            reply,
            seen: Vec::new(),
        },
    );
    let r = Vm::new(&reg).run(&program(ops), &ctx(), &mut host);
    (r, host.state)
}

#[test]
fn host_receives_arguments_in_declaration_order() {
    // VmAdd(3, 4): the compiler pushes the last argument first.
    let (r, mock) = run_mock(
        vec![ci(4), ci(3), action(rid::ADD, 2)],
        &["VmAdd"],
        Some(HostValue::Int(7)),
    );
    assert_eq!(completed(&r), Some(int(7)));
    assert_eq!(mock.seen, vec![vec![HostValue::Int(3), HostValue::Int(4)]]);
}

#[test]
fn argument_type_is_checked_before_the_call() {
    let (r, mock) = run_mock(
        vec![ci(4), cf(3.0), action(rid::ADD, 2)],
        &["VmAdd"],
        Some(HostValue::Int(7)),
    );
    match aborted(&r) {
        VmError::TypeMismatch {
            expected, found, ..
        } => {
            assert_eq!((*expected, *found), (NssType::Int, NssType::Float));
        }
        other => panic!("{other:?}"),
    }
    assert!(mock.seen.is_empty(), "the host must not be called");
}

#[test]
fn return_type_is_checked_after_the_call() {
    let (r, _) = run_mock(
        vec![ci(4), ci(3), action(rid::ADD, 2)],
        &["VmAdd"],
        Some(HostValue::Float(7.0)),
    );
    match aborted(&r) {
        VmError::ReturnType {
            expected, found, ..
        } => {
            assert_eq!((*expected, *found), (NssType::Int, NssType::Float));
        }
        other => panic!("{other:?}"),
    }
    // A void routine must return Void.
    let (r, _) = run_mock(
        vec![action(rid::NOOP, 0)],
        &["VmNoop"],
        Some(HostValue::Int(1)),
    );
    assert_eq!(aborted(&r).kind(), "return_type");
}

#[test]
fn unbound_routine_is_a_typed_error() {
    let (r, _) = run_mock(vec![ci(4), ci(3), action(rid::ADD, 2)], &[], None);
    match aborted(&r) {
        VmError::Host {
            error: HostError::Unbound { routine, name },
            ..
        } => {
            assert_eq!(*routine, rid::ADD);
            assert_eq!(name, "VmAdd");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn unknown_routine_and_bad_argument_counts() {
    let r = run(vec![action(999, 0)]);
    assert_eq!(aborted(&r).kind(), "unknown_routine");
    // Strict mode refuses counts outside the prototype's range.
    let reg = registry();
    let strict = Vm::new(&reg).with_strict_arguments(true);
    let too_many = program(vec![ci(1), ci(2), ci(3), action(rid::ADD, 3)]);
    let r = strict.run(&too_many, &ctx(), &mut StubHost::new());
    assert_eq!(aborted(&r).kind(), "argument_count");
    // Too few (VmAdd has no defaults).
    let too_few = program(vec![ci(1), action(rid::ADD, 1)]);
    let r = strict.run(&too_few, &ctx(), &mut StubHost::new());
    assert_eq!(aborted(&r).kind(), "argument_count");
}

/// Default (lenient) mode: the instruction's count rules. Missing arguments
/// without a default become the type's zero value; surplus arguments are
/// popped into `extra`, so the stack stays where the compiler expects it.
#[test]
fn argument_counts_outside_the_prototype_follow_the_instruction() {
    #[derive(Debug, Default)]
    struct Seen(Vec<(u8, Vec<HostValue>, Vec<Value>)>);
    impl cotoroid_ncs::vm::Host for Seen {
        fn call(&mut self, call: cotoroid_ncs::vm::ActionCall<'_>) -> Result<HostValue, HostError> {
            self.0
                .push((call.supplied, call.args.clone(), call.extra.clone()));
            Ok(HostValue::default_of(call.routine.ret).unwrap())
        }
    }
    let reg = registry();
    let vm = Vm::new(&reg);
    // VmAdd(int, int) with one argument: the second is 0.
    let mut host = Seen::default();
    let r = vm.run(
        &program(vec![ci(9), action(rid::ADD, 1)]),
        &ctx(),
        &mut host,
    );
    assert_eq!(completed(&r), Some(int(0)));
    assert_eq!(r.stack, vec![int(0)]);
    assert_eq!(
        host.0,
        vec![(1, vec![HostValue::Int(9), HostValue::Int(0)], vec![])]
    );
    // VmAdd with three arguments: the third (pushed first, deepest) is extra.
    let mut host = Seen::default();
    let r = vm.run(
        &program(vec![ci(30), ci(20), ci(10), action(rid::ADD, 3)]),
        &ctx(),
        &mut host,
    );
    assert_eq!(r.stack, vec![int(0)], "all three cells were consumed");
    assert_eq!(
        host.0,
        vec![(
            3,
            vec![HostValue::Int(10), HostValue::Int(20)],
            vec![int(30)]
        )]
    );
    // The stub records the surplus.
    let mut stub = StubHost::new();
    vm.run(
        &program(vec![ci(30), ci(20), ci(10), action(rid::ADD, 3)]),
        &ctx(),
        &mut stub,
    );
    assert_eq!(stub.calls()[0].extra_args, 1);
    // A surplus argument the stack does not hold is an underflow.
    let r = vm.run(
        &program(vec![ci(20), ci(10), action(rid::ADD, 3)]),
        &ctx(),
        &mut StubHost::new(),
    );
    assert_eq!(aborted(&r).kind(), "stack_underflow");
}

#[test]
fn omitted_arguments_take_prototype_defaults() {
    // VmFlags(5) -> (5, VM_TRUE, VM_HALF, VM_WORD)
    let (r, mock) = run_mock(
        vec![ci(5), action(rid::FLAGS, 1)],
        &["VmFlags"],
        Some(HostValue::Int(0)),
    );
    assert!(matches!(r.outcome, Outcome::Completed { .. }));
    assert_eq!(
        mock.seen[0],
        vec![
            HostValue::Int(5),
            HostValue::Int(1),
            HostValue::Float(0.5),
            HostValue::String("word".into()),
        ]
    );
    // OBJECT_SELF and OBJECT_INVALID defaults.
    let (_, mock) = run_mock(
        vec![action(rid::PICK, 0)],
        &["VmPick"],
        Some(HostValue::Object(ObjectId::INVALID)),
    );
    assert_eq!(mock.seen[0], vec![HostValue::Object(CALLER)]);
    let (_, mock) = run_mock(
        vec![action(rid::INVALID_DEFAULT, 0)],
        &["VmInvalidDefault"],
        Some(HostValue::Object(ObjectId::INVALID)),
    );
    assert_eq!(mock.seen[0], vec![HostValue::Object(ObjectId::INVALID)]);
    // Vector and float defaults.
    let (r, mock) = run_mock(
        vec![cf(0.0), cf(0.0), cf(0.0), action(rid::SHIFT, 1)],
        &["VmShift"],
        Some(HostValue::Vector(Vector::new(9.0, 8.0, 7.0))),
    );
    assert_eq!(
        mock.seen[0],
        vec![
            HostValue::Vector(Vector::new(0.0, 0.0, 0.0)),
            HostValue::Vector(Vector::new(1.0, 2.0, 3.0)),
        ]
    );
    // A returned vector is pushed x, y, z (z on top).
    assert_eq!(r.stack, vec![float(9.0), float(8.0), float(7.0)]);
}

#[test]
fn every_argument_type_crosses_the_boundary() {
    // VmTakeAll(int, float, string, object, vector, effect, event, location, talent)
    let ops = vec![
        n(Opcode::RsAddTal),
        n(Opcode::RsAddLoc),
        n(Opcode::RsAddEvt),
        n(Opcode::RsAddEff),
        cf(1.0),
        cf(2.0),
        cf(3.0),
        co(0),
        cs("s"),
        cf(0.25),
        ci(-1),
        action(rid::TAKE_ALL, 9),
    ];
    let (r, mock) = run_mock(ops, &["VmTakeAll"], Some(HostValue::Void));
    assert!(
        matches!(r.outcome, Outcome::Completed { .. }),
        "{:?}",
        r.outcome
    );
    assert!(r.stack.is_empty());
    assert_eq!(
        mock.seen[0],
        vec![
            HostValue::Int(-1),
            HostValue::Float(0.25),
            HostValue::String("s".into()),
            HostValue::Object(CALLER),
            HostValue::Vector(Vector::new(1.0, 2.0, 3.0)),
            HostValue::Engine(EngineType::Effect, EngineHandle::EMPTY),
            HostValue::Engine(EngineType::Event, EngineHandle::EMPTY),
            HostValue::Engine(EngineType::Location, EngineHandle::EMPTY),
            HostValue::Engine(EngineType::Talent, EngineHandle::EMPTY),
        ]
    );
}

#[test]
fn engine_equality_asks_the_host() {
    #[derive(Debug)]
    struct AllEqual;
    impl cotoroid_ncs::vm::Host for AllEqual {
        fn call(&mut self, call: cotoroid_ncs::vm::ActionCall<'_>) -> Result<HostValue, HostError> {
            Ok(HostValue::Engine(
                EngineType::Effect,
                EngineHandle(u64::from(call.routine.id) + 100),
            ))
        }
        fn engine_equal(&mut self, _: EngineType, _: EngineHandle, _: EngineHandle) -> bool {
            true
        }
    }
    let reg = registry();
    let ops = vec![
        action(rid::MAKE_EFFECT, 0),
        n(Opcode::RsAddEff),
        n(Opcode::EqualEffEff),
    ];
    let r = Vm::new(&reg).run(&program(ops.clone()), &ctx(), &mut AllEqual);
    assert_eq!(completed(&r), Some(int(1)));
    // The default host comparison is by handle.
    let r = run(ops);
    assert_eq!(completed(&r), Some(int(1))); // stub returns EMPTY too
    let r = run(vec![
        n(Opcode::RsAddEff),
        n(Opcode::RsAddLoc),
        n(Opcode::EqualEffEff),
    ]);
    assert_eq!(aborted(&r).kind(), "type_mismatch");
}

#[test]
fn stub_host_returns_typed_defaults() {
    let r = run(vec![action(rid::PICK, 0)]);
    assert_eq!(completed(&r), Some(object(ObjectId::INVALID)));
    let r = run(vec![ci(1), action(rid::MAKE_TALENT, 1)]);
    assert_eq!(
        completed(&r),
        Some(Value::Engine(EngineType::Talent, EngineHandle::EMPTY))
    );
    let r = run(vec![cf(1.0), cf(1.0), cf(1.0), action(rid::SHIFT, 1)]);
    assert_eq!(r.stack, vec![float(0.0), float(0.0), float(0.0)]);
}
