// SPDX-License-Identifier: GPL-3.0-or-later

//! One-instruction-at-a-time tests of the NCS VM: every opcode and type
//! variant in `Opcode::ALL` is executed on a hand-built stack, with the stack
//! before and after asserted, plus the failure cases the instruction has
//! (type mismatch, underflow, misaligned or out-of-range operands, bad jumps,
//! division by zero, overflow). Everything is synthetic.
//!
//! `covered_set_matches_the_opcode_table` fails when an opcode is added to the
//! table without being listed (and tested) here.

mod vm_common;

use std::collections::BTreeSet;

use cotoroid_formats::ncs::{Opcode, Operands};
use cotoroid_ncs::vm::{
    ActionCall, EngineHandle, EngineType, Host, HostError, HostValue, Limits, ObjectId, Outcome,
    RunReport, Value, Vm,
};
use vm_common::*;

type Instr = (Opcode, Operands);

// ---- helpers ---------------------------------------------------------------------------

fn with(prefix: &[Instr], op: Instr) -> Vec<Instr> {
    let mut v = prefix.to_vec();
    v.push(op);
    v
}

fn completed_stack(r: &RunReport) -> Vec<Value> {
    assert!(
        matches!(r.outcome, Outcome::Completed { .. }),
        "expected completion, got {:?}",
        r.outcome
    );
    r.stack.clone()
}

/// Runs `prefix` alone (its stack must be `pre`), then `prefix` + `op` (its
/// stack must be `post`, and the return value its top cell).
fn check(prefix: Vec<Instr>, op: Instr, pre: Vec<Value>, post: Vec<Value>) {
    let before = run(prefix.clone());
    assert_eq!(completed_stack(&before), pre, "stack before {}", op.0);
    let after = run(with(&prefix, op.clone()));
    assert_eq!(completed_stack(&after), post, "stack after {}", op.0);
    assert_eq!(
        after.outcome,
        Outcome::Completed {
            return_value: post.last().cloned()
        }
    );
}

/// The error kind of `prefix` + `op`; the run must abort.
fn fail(prefix: Vec<Instr>, op: Instr) -> &'static str {
    abort_kind(&run(with(&prefix, op)))
}

fn abort_kind(r: &RunReport) -> &'static str {
    match &r.outcome {
        Outcome::Aborted { error } => error.kind(),
        other => panic!("expected an abort, got {other:?}"),
    }
}

fn check_ii(op: Opcode, a: i32, b: i32, want: i32) {
    check(
        vec![ci(a), ci(b)],
        n(op),
        vec![int(a), int(b)],
        vec![int(want)],
    );
}

fn check_ff(op: Opcode, a: f32, b: f32, want: f32) {
    check(
        vec![cf(a), cf(b)],
        n(op),
        vec![float(a), float(b)],
        vec![float(want)],
    );
}

fn check_ff_bool(op: Opcode, a: f32, b: f32, want: i32) {
    check(
        vec![cf(a), cf(b)],
        n(op),
        vec![float(a), float(b)],
        vec![int(want)],
    );
}

fn v3(x: f32, y: f32, z: f32) -> Vec<Instr> {
    vec![cf(x), cf(y), cf(z)]
}

fn fl3(x: f32, y: f32, z: f32) -> Vec<Value> {
    vec![float(x), float(y), float(z)]
}

fn eng(ty: EngineType, handle: u64) -> Value {
    Value::Engine(ty, EngineHandle(handle))
}

/// A global frame: two globals and `SAVEBP`. Stack `[10, 20, Int(0)]`, BP 2.
fn globals() -> Vec<Instr> {
    vec![ci(10), ci(20), n(Opcode::SaveBp)]
}

fn globals_stack() -> Vec<Value> {
    vec![int(10), int(20), int(0)]
}

// ---- the coverage guard ----------------------------------------------------------------

/// Every opcode exercised in this file.
const COVERED: &[Opcode] = &[
    Opcode::CpDownSp,
    Opcode::RsAddI,
    Opcode::RsAddF,
    Opcode::RsAddS,
    Opcode::RsAddO,
    Opcode::RsAddEff,
    Opcode::RsAddEvt,
    Opcode::RsAddLoc,
    Opcode::RsAddTal,
    Opcode::CpTopSp,
    Opcode::ConstI,
    Opcode::ConstF,
    Opcode::ConstS,
    Opcode::ConstO,
    Opcode::Action,
    Opcode::LogAndII,
    Opcode::LogOrII,
    Opcode::IncOrII,
    Opcode::ExcOrII,
    Opcode::BoolAndII,
    Opcode::EqualII,
    Opcode::EqualFF,
    Opcode::EqualOO,
    Opcode::EqualSS,
    Opcode::EqualTT,
    Opcode::EqualEffEff,
    Opcode::EqualEvtEvt,
    Opcode::EqualLocLoc,
    Opcode::EqualTalTal,
    Opcode::NEqualII,
    Opcode::NEqualFF,
    Opcode::NEqualOO,
    Opcode::NEqualSS,
    Opcode::NEqualTT,
    Opcode::NEqualEffEff,
    Opcode::NEqualEvtEvt,
    Opcode::NEqualLocLoc,
    Opcode::NEqualTalTal,
    Opcode::GeqII,
    Opcode::GeqFF,
    Opcode::GtII,
    Opcode::GtFF,
    Opcode::LtII,
    Opcode::LtFF,
    Opcode::LeqII,
    Opcode::LeqFF,
    Opcode::ShLeftII,
    Opcode::ShRightII,
    Opcode::UShRightII,
    Opcode::AddII,
    Opcode::AddFF,
    Opcode::AddSS,
    Opcode::AddIF,
    Opcode::AddFI,
    Opcode::AddVV,
    Opcode::SubII,
    Opcode::SubFF,
    Opcode::SubIF,
    Opcode::SubFI,
    Opcode::SubVV,
    Opcode::MulII,
    Opcode::MulFF,
    Opcode::MulIF,
    Opcode::MulFI,
    Opcode::MulVF,
    Opcode::MulFV,
    Opcode::DivII,
    Opcode::DivFF,
    Opcode::DivIF,
    Opcode::DivFI,
    Opcode::DivVF,
    Opcode::DivFV,
    Opcode::ModII,
    Opcode::NegI,
    Opcode::NegF,
    Opcode::CompI,
    Opcode::MovSp,
    Opcode::Jmp,
    Opcode::Jsr,
    Opcode::Jz,
    Opcode::Retn,
    Opcode::Destruct,
    Opcode::NotI,
    Opcode::DecISp,
    Opcode::IncISp,
    Opcode::Jnz,
    Opcode::CpDownBp,
    Opcode::CpTopBp,
    Opcode::DecIBp,
    Opcode::IncIBp,
    Opcode::SaveBp,
    Opcode::RestoreBp,
    Opcode::StoreState,
    Opcode::Nop,
];

#[test]
fn covered_set_matches_the_opcode_table() {
    let covered: BTreeSet<Opcode> = COVERED.iter().copied().collect();
    assert_eq!(
        covered.len(),
        COVERED.len(),
        "COVERED lists an opcode twice"
    );
    let all: BTreeSet<Opcode> = Opcode::ALL.iter().copied().collect();
    let missing: Vec<_> = all.difference(&covered).map(|o| o.mnemonic()).collect();
    let extra: Vec<_> = covered.difference(&all).map(|o| o.mnemonic()).collect();
    assert!(missing.is_empty(), "opcodes without a test: {missing:?}");
    assert!(extra.is_empty(), "COVERED lists unknown opcodes: {extra:?}");
    assert_eq!(covered, all);
    assert_eq!(all.len(), 94);
}

// ---- CPDOWNSP / CPTOPSP -----------------------------------------------------------------

#[test]
fn cpdownsp_overwrites_a_cell_below_the_top_and_keeps_the_stack_depth() {
    // [1, 2, 3, 9]: offset -12 is the cell holding 2.
    check(
        vec![ci(1), ci(2), ci(3), ci(9)],
        stack(Opcode::CpDownSp, -12, 4),
        vec![int(1), int(2), int(3), int(9)],
        vec![int(1), int(9), int(3), int(9)],
    );
    // Offset -4 is the top cell itself.
    check(
        vec![ci(1), ci(2)],
        stack(Opcode::CpDownSp, -4, 4),
        vec![int(1), int(2)],
        vec![int(1), int(2)],
    );
}

#[test]
fn cpdownsp_copies_several_cells() {
    // Copy the top two cells over the bottom two.
    check(
        vec![ci(1), ci(2), ci(3), ci(4)],
        stack(Opcode::CpDownSp, -16, 8),
        vec![int(1), int(2), int(3), int(4)],
        vec![int(3), int(4), int(3), int(4)],
    );
}

#[test]
fn cpdownsp_copies_cells_without_checking_their_types() {
    check(
        vec![ci(1), cs("a")],
        stack(Opcode::CpDownSp, -8, 4),
        vec![int(1), string("a")],
        vec![string("a"), string("a")],
    );
}

#[test]
fn cpdownsp_failures() {
    assert_eq!(
        fail(vec![ci(1), ci(2)], stack(Opcode::CpDownSp, -6, 4)),
        "misaligned"
    );
    assert_eq!(
        fail(vec![ci(1), ci(2)], stack(Opcode::CpDownSp, -4, 6)),
        "misaligned"
    );
    // Destination below the stack.
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpDownSp, -8, 4)),
        "bad_stack_access"
    );
    // Offset 0 and positive offsets address nothing.
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpDownSp, 0, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpDownSp, 4, 4)),
        "bad_stack_access"
    );
    // The destination region would extend past the top.
    assert_eq!(
        fail(vec![ci(1), ci(2), ci(3)], stack(Opcode::CpDownSp, -4, 8)),
        "bad_stack_access"
    );
    // Fewer cells on the stack than are to be copied.
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpDownSp, -4, 8)),
        "stack_underflow"
    );
}

#[test]
fn cptopsp_pushes_a_copy() {
    check(
        vec![ci(1), ci(2), ci(3)],
        stack(Opcode::CpTopSp, -8, 4),
        vec![int(1), int(2), int(3)],
        vec![int(1), int(2), int(3), int(2)],
    );
    // Offset -4 duplicates the top.
    check(
        vec![ci(1), ci(2)],
        stack(Opcode::CpTopSp, -4, 4),
        vec![int(1), int(2)],
        vec![int(1), int(2), int(2)],
    );
}

#[test]
fn cptopsp_copies_several_cells_of_any_type() {
    check(
        vec![ci(1), cf(0.5), cs("x")],
        stack(Opcode::CpTopSp, -12, 8),
        vec![int(1), float(0.5), string("x")],
        vec![int(1), float(0.5), string("x"), int(1), float(0.5)],
    );
    // A whole vector.
    let mut prefix = v3(1.0, 2.0, 3.0);
    prefix.push(ci(0));
    check(
        prefix,
        stack(Opcode::CpTopSp, -16, 12),
        vec![float(1.0), float(2.0), float(3.0), int(0)],
        vec![
            float(1.0),
            float(2.0),
            float(3.0),
            int(0),
            float(1.0),
            float(2.0),
            float(3.0),
        ],
    );
}

#[test]
fn cptopsp_failures() {
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpTopSp, -8, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(vec![ci(1), ci(2)], stack(Opcode::CpTopSp, -4, 8)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpTopSp, 0, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpTopSp, 8, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(vec![ci(1), ci(2)], stack(Opcode::CpTopSp, -6, 4)),
        "misaligned"
    );
    assert_eq!(
        fail(vec![ci(1), ci(2)], stack(Opcode::CpTopSp, -4, 2)),
        "misaligned"
    );
    // The copy would exceed the stack limit.
    let limits = Limits {
        max_stack_cells: 2,
        ..Limits::default()
    };
    let r = run_with(vec![ci(1), ci(2), stack(Opcode::CpTopSp, -4, 4)], limits);
    assert_eq!(abort_kind(&r), "stack_overflow");
}

// ---- CPDOWNBP / CPTOPBP -----------------------------------------------------------------

#[test]
fn cptopbp_reads_globals_below_the_saved_base_pointer() {
    check(
        globals(),
        stack(Opcode::CpTopBp, -4, 4),
        globals_stack(),
        vec![int(10), int(20), int(0), int(20)],
    );
    check(
        globals(),
        stack(Opcode::CpTopBp, -8, 4),
        globals_stack(),
        vec![int(10), int(20), int(0), int(10)],
    );
    // Both globals at once.
    check(
        globals(),
        stack(Opcode::CpTopBp, -8, 8),
        globals_stack(),
        vec![int(10), int(20), int(0), int(10), int(20)],
    );
}

#[test]
fn cptopbp_failures() {
    // No SAVEBP: BP is 0, so there are no globals.
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpTopBp, -4, 4)),
        "bad_stack_access"
    );
    // Below the globals.
    assert_eq!(
        fail(globals(), stack(Opcode::CpTopBp, -12, 4)),
        "bad_stack_access"
    );
    // Offset 0 and positive offsets.
    assert_eq!(
        fail(globals(), stack(Opcode::CpTopBp, 0, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(globals(), stack(Opcode::CpTopBp, 4, 4)),
        "bad_stack_access"
    );
    assert_eq!(fail(globals(), stack(Opcode::CpTopBp, -6, 4)), "misaligned");
    assert_eq!(fail(globals(), stack(Opcode::CpTopBp, -4, 6)), "misaligned");
    // The region reaches above the live stack (the saved-BP cell and a
    // global were popped).
    let mut prefix = globals();
    prefix.push(movsp(-8));
    assert_eq!(
        fail(prefix, stack(Opcode::CpTopBp, -4, 4)),
        "bad_stack_access"
    );
}

#[test]
fn cpdownbp_writes_globals_without_popping() {
    check(
        with(&globals(), ci(99)),
        stack(Opcode::CpDownBp, -4, 4),
        vec![int(10), int(20), int(0), int(99)],
        vec![int(10), int(99), int(0), int(99)],
    );
    check(
        with(&globals(), ci(99)),
        stack(Opcode::CpDownBp, -8, 4),
        vec![int(10), int(20), int(0), int(99)],
        vec![int(99), int(20), int(0), int(99)],
    );
    // Two cells.
    let mut prefix = globals();
    prefix.extend([ci(1), ci(2)]);
    check(
        prefix,
        stack(Opcode::CpDownBp, -8, 8),
        vec![int(10), int(20), int(0), int(1), int(2)],
        vec![int(1), int(2), int(0), int(1), int(2)],
    );
}

#[test]
fn cpdownbp_failures() {
    assert_eq!(
        fail(vec![ci(1)], stack(Opcode::CpDownBp, -4, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(with(&globals(), ci(1)), stack(Opcode::CpDownBp, -12, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(with(&globals(), ci(1)), stack(Opcode::CpDownBp, 0, 4)),
        "bad_stack_access"
    );
    assert_eq!(
        fail(with(&globals(), ci(1)), stack(Opcode::CpDownBp, -6, 4)),
        "misaligned"
    );
    assert_eq!(
        fail(with(&globals(), ci(1)), stack(Opcode::CpDownBp, -4, 6)),
        "misaligned"
    );
    // More cells to copy than the stack holds.
    assert_eq!(
        fail(globals(), stack(Opcode::CpDownBp, -4, 16)),
        "stack_underflow"
    );
}

// ---- RSADD* and CONST* ----------------------------------------------------------------

#[test]
fn rsadd_pushes_the_typed_default() {
    let empty = |t| Value::Engine(t, EngineHandle::EMPTY);
    let cases = [
        (Opcode::RsAddI, int(0)),
        (Opcode::RsAddF, float(0.0)),
        (Opcode::RsAddS, string("")),
        (Opcode::RsAddO, object(ObjectId::INVALID)),
        (Opcode::RsAddEff, empty(EngineType::Effect)),
        (Opcode::RsAddEvt, empty(EngineType::Event)),
        (Opcode::RsAddLoc, empty(EngineType::Location)),
        (Opcode::RsAddTal, empty(EngineType::Talent)),
    ];
    for (op, want) in cases {
        check(vec![ci(9)], n(op), vec![int(9)], vec![int(9), want.clone()]);
        check(vec![], n(op), vec![], vec![want]);
    }
}

#[test]
fn rsadd_respects_the_stack_limit() {
    let limits = Limits {
        max_stack_cells: 1,
        ..Limits::default()
    };
    let r = run_with(vec![ci(1), n(Opcode::RsAddI)], limits);
    assert_eq!(abort_kind(&r), "stack_overflow");
}

#[test]
fn consti_pushes_the_operand() {
    check(vec![], ci(5), vec![], vec![int(5)]);
    check(
        vec![ci(1)],
        ci(i32::MIN),
        vec![int(1)],
        vec![int(1), int(i32::MIN)],
    );
    check(vec![], ci(i32::MAX), vec![], vec![int(i32::MAX)]);
}

#[test]
fn constf_pushes_the_operand_bit_for_bit() {
    check(vec![], cf(2.25), vec![], vec![float(2.25)]);
    check(vec![], cf(-0.0), vec![], vec![float(-0.0)]);
    check(vec![], cf(f32::NAN), vec![], vec![float(f32::NAN)]);
    check(
        vec![],
        cf(f32::INFINITY),
        vec![],
        vec![float(f32::INFINITY)],
    );
}

#[test]
fn consts_pushes_the_bytes() {
    check(vec![], cs("hello"), vec![], vec![string("hello")]);
    check(vec![], cs(""), vec![], vec![string("")]);
    // Case is preserved.
    check(
        vec![cs("a")],
        cs("A"),
        vec![string("a")],
        vec![string("a"), string("A")],
    );
    // The length limit applies.
    let limits = Limits {
        max_string_len: 3,
        ..Limits::default()
    };
    let r = run_with(vec![cs("abcd")], limits);
    assert_eq!(abort_kind(&r), "string_too_long");
}

#[test]
fn consto_maps_the_object_constants() {
    check(vec![], co(0), vec![], vec![object(CALLER)]);
    check(vec![], co(1), vec![], vec![object(ObjectId::INVALID)]);
    check(vec![], co(-1), vec![], vec![object(ObjectId::INVALID)]);
    check(
        vec![],
        co(0x7F00_0000),
        vec![],
        vec![object(ObjectId::INVALID)],
    );
    for bad in [2, -2, 0x7F00_0001, i32::MIN, 0x1234] {
        assert_eq!(fail(vec![], co(bad)), "bad_object_constant", "{bad:#x}");
    }
}

// ---- ACTION -------------------------------------------------------------------------------

#[test]
fn action_pops_arguments_and_pushes_the_stub_result() {
    // VmAdd(int, int) -> int: the stub answers with the default 0.
    check(
        vec![ci(4), ci(3)],
        action(rid::ADD, 2),
        vec![int(4), int(3)],
        vec![int(0)],
    );
    // A void routine pushes nothing.
    check(
        vec![ci(7)],
        action(rid::NOOP, 0),
        vec![int(7)],
        vec![int(7)],
    );
    assert_eq!(fail(vec![], action(999, 0)), "unknown_routine");
    assert_eq!(fail(vec![ci(1)], action(rid::ADD, 2)), "stack_underflow");
}

// ---- LOGANDII .. BOOLANDII ------------------------------------------------------------

#[test]
fn logandii_is_a_boolean_and() {
    for (a, b, want) in [
        (0, 0, 0),
        (1, 0, 0),
        (0, 1, 0),
        (1, 1, 1),
        (2, 3, 1),
        (-1, 5, 1),
    ] {
        check_ii(Opcode::LogAndII, a, b, want);
    }
}

#[test]
fn logorii_is_a_boolean_or() {
    for (a, b, want) in [(0, 0, 0), (1, 0, 1), (0, 5, 1), (-7, 0, 1), (2, 3, 1)] {
        check_ii(Opcode::LogOrII, a, b, want);
    }
}

#[test]
fn incorii_is_a_bitwise_or() {
    check_ii(Opcode::IncOrII, 0b1100, 0b1010, 0b1110);
    check_ii(Opcode::IncOrII, 0, 0, 0);
    check_ii(Opcode::IncOrII, i32::MIN, 1, i32::MIN | 1);
    check_ii(Opcode::IncOrII, -1, 0x0F, -1);
}

#[test]
fn excorii_is_a_bitwise_xor() {
    check_ii(Opcode::ExcOrII, 0b1100, 0b1010, 0b0110);
    check_ii(Opcode::ExcOrII, 5, 5, 0);
    check_ii(Opcode::ExcOrII, -1, 0x0F, !0x0F);
}

#[test]
fn boolandii_is_a_bitwise_and() {
    check_ii(Opcode::BoolAndII, 0b1100, 0b1010, 0b1000);
    check_ii(Opcode::BoolAndII, 0b0101, 0b1010, 0);
    check_ii(Opcode::BoolAndII, -1, 0x0F, 0x0F);
}

// ---- operand checks shared by the int and float binary operators ------------------------

#[test]
fn int_binary_operators_check_their_operands() {
    let ops = [
        Opcode::LogAndII,
        Opcode::LogOrII,
        Opcode::IncOrII,
        Opcode::ExcOrII,
        Opcode::BoolAndII,
        Opcode::EqualII,
        Opcode::NEqualII,
        Opcode::GeqII,
        Opcode::GtII,
        Opcode::LtII,
        Opcode::LeqII,
        Opcode::ShLeftII,
        Opcode::ShRightII,
        Opcode::UShRightII,
        Opcode::AddII,
        Opcode::SubII,
        Opcode::MulII,
        Opcode::DivII,
        Opcode::ModII,
    ];
    for op in ops {
        assert_eq!(fail(vec![], n(op)), "stack_underflow", "{op}");
        assert_eq!(fail(vec![ci(1)], n(op)), "stack_underflow", "{op}");
        assert_eq!(fail(vec![ci(1), cf(1.0)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cf(1.0), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cs("a"), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![co(0), co(0)], n(op)), "type_mismatch", "{op}");
    }
}

#[test]
fn float_binary_operators_check_their_operands() {
    let ops = [
        Opcode::EqualFF,
        Opcode::NEqualFF,
        Opcode::GeqFF,
        Opcode::GtFF,
        Opcode::LtFF,
        Opcode::LeqFF,
        Opcode::AddFF,
        Opcode::SubFF,
        Opcode::MulFF,
        Opcode::DivFF,
    ];
    for op in ops {
        assert_eq!(fail(vec![], n(op)), "stack_underflow", "{op}");
        assert_eq!(fail(vec![cf(1.0)], n(op)), "stack_underflow", "{op}");
        assert_eq!(fail(vec![cf(1.0), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![ci(1), cf(1.0)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cs("a"), cf(1.0)], n(op)), "type_mismatch", "{op}");
    }
}

#[test]
fn mixed_int_float_operators_check_their_operand_order() {
    for op in [Opcode::AddIF, Opcode::SubIF, Opcode::MulIF, Opcode::DivIF] {
        assert_eq!(fail(vec![cf(1.0), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![ci(1), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cf(1.0), cf(1.0)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cf(1.0)], n(op)), "stack_underflow", "{op}");
    }
    for op in [Opcode::AddFI, Opcode::SubFI, Opcode::MulFI, Opcode::DivFI] {
        assert_eq!(fail(vec![ci(1), cf(1.0)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![ci(1), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cf(1.0), cf(1.0)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![ci(1)], n(op)), "stack_underflow", "{op}");
    }
}

// ---- EQUAL / NEQUAL ---------------------------------------------------------------------

#[test]
fn equalii_and_nequalii() {
    for (a, b) in [
        (3, 3),
        (3, 4),
        (-1, -1),
        (0, i32::MIN),
        (i32::MAX, i32::MAX),
    ] {
        check_ii(Opcode::EqualII, a, b, i32::from(a == b));
        check_ii(Opcode::NEqualII, a, b, i32::from(a != b));
    }
}

#[test]
fn equalff_and_nequalff_are_ieee() {
    check_ff_bool(Opcode::EqualFF, 0.5, 0.5, 1);
    check_ff_bool(Opcode::EqualFF, 0.5, 0.25, 0);
    check_ff_bool(Opcode::EqualFF, 0.0, -0.0, 1);
    check_ff_bool(Opcode::EqualFF, f32::NAN, f32::NAN, 0);
    check_ff_bool(Opcode::EqualFF, f32::INFINITY, f32::INFINITY, 1);
    check_ff_bool(Opcode::NEqualFF, 0.5, 0.5, 0);
    check_ff_bool(Opcode::NEqualFF, 0.5, 0.25, 1);
    check_ff_bool(Opcode::NEqualFF, 0.0, -0.0, 0);
    check_ff_bool(Opcode::NEqualFF, f32::NAN, f32::NAN, 1);
    check_ff_bool(Opcode::NEqualFF, f32::NAN, 1.0, 1);
}

#[test]
fn equaloo_and_nequaloo() {
    let pre = |a: ObjectId, b: ObjectId| vec![object(a), object(b)];
    let (s, i) = (CALLER, ObjectId::INVALID);
    check(
        vec![co(0), co(0)],
        n(Opcode::EqualOO),
        pre(s, s),
        vec![int(1)],
    );
    check(
        vec![co(0), co(1)],
        n(Opcode::EqualOO),
        pre(s, i),
        vec![int(0)],
    );
    check(
        vec![co(1), co(-1)],
        n(Opcode::EqualOO),
        pre(i, i),
        vec![int(1)],
    );
    check(
        vec![n(Opcode::RsAddO), co(0x7F00_0000)],
        n(Opcode::EqualOO),
        pre(i, i),
        vec![int(1)],
    );
    check(
        vec![co(0), co(0)],
        n(Opcode::NEqualOO),
        pre(s, s),
        vec![int(0)],
    );
    check(
        vec![co(0), co(1)],
        n(Opcode::NEqualOO),
        pre(s, i),
        vec![int(1)],
    );
    check(
        vec![co(1), co(-1)],
        n(Opcode::NEqualOO),
        pre(i, i),
        vec![int(0)],
    );
    // Wrong cell types.
    for op in [Opcode::EqualOO, Opcode::NEqualOO] {
        assert_eq!(fail(vec![co(0), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![ci(1), co(0)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![co(0)], n(op)), "stack_underflow", "{op}");
    }
}

#[test]
fn equalss_and_nequalss_ignore_ascii_case() {
    let pre = |a: &str, b: &str| vec![string(a), string(b)];
    check(
        vec![cs("x"), cs("x")],
        n(Opcode::EqualSS),
        pre("x", "x"),
        vec![int(1)],
    );
    check(
        vec![cs("x"), cs("X")],
        n(Opcode::EqualSS),
        pre("x", "X"),
        vec![int(1)],
    );
    check(
        vec![cs(""), cs("")],
        n(Opcode::EqualSS),
        pre("", ""),
        vec![int(1)],
    );
    check(
        vec![cs("ab"), cs("abc")],
        n(Opcode::EqualSS),
        pre("ab", "abc"),
        vec![int(0)],
    );
    check(
        vec![cs("x"), cs("x")],
        n(Opcode::NEqualSS),
        pre("x", "x"),
        vec![int(0)],
    );
    check(
        vec![cs("x"), cs("X")],
        n(Opcode::NEqualSS),
        pre("x", "X"),
        vec![int(0)],
    );
    check(
        vec![cs("ab"), cs("abc")],
        n(Opcode::NEqualSS),
        pre("ab", "abc"),
        vec![int(1)],
    );
    for op in [Opcode::EqualSS, Opcode::NEqualSS] {
        assert_eq!(fail(vec![cs("a"), ci(1)], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![ci(1), cs("a")], n(op)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cs("a")], n(op)), "stack_underflow", "{op}");
    }
}

// ---- EQUALTT / NEQUALTT -----------------------------------------------------------------

#[test]
fn equaltt_and_nequaltt_compare_runs_of_cells() {
    // Two {int, int} structures.
    let pre = vec![int(1), int(2), int(1), int(2)];
    let same = vec![ci(1), ci(2), ci(1), ci(2)];
    check(
        same.clone(),
        size(Opcode::EqualTT, 8),
        pre.clone(),
        vec![int(1)],
    );
    check(same, size(Opcode::NEqualTT, 8), pre, vec![int(0)]);
    let pre = vec![int(1), int(2), int(1), int(3)];
    let diff = vec![ci(1), ci(2), ci(1), ci(3)];
    check(
        diff.clone(),
        size(Opcode::EqualTT, 8),
        pre.clone(),
        vec![int(0)],
    );
    check(diff, size(Opcode::NEqualTT, 8), pre, vec![int(1)]);
    // Only the top 2 * size bytes are consumed.
    check(
        vec![ci(9), ci(4), ci(4)],
        size(Opcode::EqualTT, 4),
        vec![int(9), int(4), int(4)],
        vec![int(9), int(1)],
    );
}

#[test]
fn equaltt_mixed_cell_types() {
    let a = vec![cf(0.5), cs("a"), co(0)];
    let pre_a = vec![float(0.5), string("a"), object(CALLER)];
    let equal_pair = [a.clone(), a.clone()].concat();
    let pre = [pre_a.clone(), pre_a.clone()].concat();
    check(
        equal_pair.clone(),
        size(Opcode::EqualTT, 12),
        pre.clone(),
        vec![int(1)],
    );
    check(equal_pair, size(Opcode::NEqualTT, 12), pre, vec![int(0)]);
    // Strings are case-sensitive inside structures too.
    let b = vec![cf(0.5), cs("A"), co(0)];
    let differ = [a, b].concat();
    check(
        differ.clone(),
        size(Opcode::EqualTT, 12),
        vec![
            float(0.5),
            string("a"),
            object(CALLER),
            float(0.5),
            string("A"),
            object(CALLER),
        ],
        vec![int(0)],
    );
    assert_eq!(
        completed_stack(&run(with(&differ, size(Opcode::NEqualTT, 12)))),
        vec![int(1)]
    );
    // Objects differ.
    check(
        vec![co(0), co(1)],
        size(Opcode::EqualTT, 4),
        vec![object(CALLER), object(ObjectId::INVALID)],
        vec![int(0)],
    );
}

#[test]
fn equaltt_floats_are_ieee_and_vectors_compare_componentwise() {
    check(
        vec![cf(f32::NAN), cf(f32::NAN)],
        size(Opcode::EqualTT, 4),
        vec![float(f32::NAN), float(f32::NAN)],
        vec![int(0)],
    );
    check(
        vec![cf(f32::NAN), cf(f32::NAN)],
        size(Opcode::NEqualTT, 4),
        vec![float(f32::NAN), float(f32::NAN)],
        vec![int(1)],
    );
    check(
        vec![cf(0.0), cf(-0.0)],
        size(Opcode::EqualTT, 4),
        vec![float(0.0), float(-0.0)],
        vec![int(1)],
    );
    let equal = [v3(1.0, 2.0, 3.0), v3(1.0, 2.0, 3.0)].concat();
    assert_eq!(
        completed_stack(&run(with(&equal, size(Opcode::EqualTT, 12)))),
        vec![int(1)]
    );
    let differ = [v3(1.0, 2.0, 3.0), v3(1.0, 2.0, 4.0)].concat();
    assert_eq!(
        completed_stack(&run(with(&differ, size(Opcode::EqualTT, 12)))),
        vec![int(0)]
    );
    assert_eq!(
        completed_stack(&run(with(&differ, size(Opcode::NEqualTT, 12)))),
        vec![int(1)]
    );
}

#[test]
fn equaltt_of_zero_cells_is_true() {
    check(vec![], size(Opcode::EqualTT, 0), vec![], vec![int(1)]);
    check(vec![], size(Opcode::NEqualTT, 0), vec![], vec![int(0)]);
    check(
        vec![ci(5)],
        size(Opcode::EqualTT, 0),
        vec![int(5)],
        vec![int(5), int(1)],
    );
}

#[test]
fn equaltt_failures() {
    for op in [Opcode::EqualTT, Opcode::NEqualTT] {
        // Cells of different types.
        assert_eq!(
            fail(vec![ci(1), cf(1.0)], size(op, 4)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(
            fail(vec![cs("a"), ci(1)], size(op, 4)),
            "type_mismatch",
            "{op}"
        );
        // Engine cells of different types.
        assert_eq!(
            fail(vec![n(Opcode::RsAddEff), n(Opcode::RsAddLoc)], size(op, 4)),
            "type_mismatch",
            "{op}"
        );
        // Fewer than 2 * size bytes.
        assert_eq!(
            fail(vec![ci(1), ci(2), ci(3)], size(op, 8)),
            "stack_underflow",
            "{op}"
        );
        assert_eq!(fail(vec![], size(op, 4)), "stack_underflow", "{op}");
        // Size not a multiple of 4.
        assert_eq!(fail(vec![ci(1), ci(2)], size(op, 6)), "misaligned", "{op}");
    }
}

// ---- engine structures: EQUAL/NEQUAL EFF, EVT, LOC, TAL ---------------------------------

/// Hands out a fresh handle on every engine-structure routine call, and
/// answers engine comparisons by handle (or never equal, if asked).
#[derive(Debug, Default)]
struct Fresh {
    next: u64,
    never_equal: bool,
}

impl Host for Fresh {
    fn call(&mut self, call: ActionCall<'_>) -> Result<HostValue, HostError> {
        self.next += 1;
        Ok(match EngineType::from_nss_type(call.routine.ret) {
            Some(t) => HostValue::Engine(t, EngineHandle(self.next)),
            None => HostValue::Void,
        })
    }

    fn engine_equal(&mut self, _: EngineType, a: EngineHandle, b: EngineHandle) -> bool {
        !self.never_equal && a == b
    }
}

fn run_fresh(ops: Vec<Instr>, never_equal: bool) -> RunReport {
    let mut host = Fresh {
        next: 0,
        never_equal,
    };
    Vm::new(&registry()).run(&program(ops), &ctx(), &mut host)
}

struct EngineKind {
    ty: EngineType,
    rsadd: Opcode,
    equal: Opcode,
    nequal: Opcode,
    /// Instructions that call a synthetic routine returning this structure.
    make: Vec<Instr>,
}

fn engine_pair_checks(k: &EngineKind) {
    let (t, eq, ne) = (k.ty, k.equal, k.nequal);
    let empty = Value::Engine(t, EngineHandle::EMPTY);

    // Two default structures are equal (default host: by handle).
    let two_empty = vec![n(k.rsadd), n(k.rsadd)];
    check(
        two_empty.clone(),
        n(eq),
        vec![empty.clone(), empty.clone()],
        vec![int(1)],
    );
    check(
        two_empty,
        n(ne),
        vec![empty.clone(), empty.clone()],
        vec![int(0)],
    );

    // Two separately made structures have different handles.
    let two_made = [k.make.clone(), k.make.clone()].concat();
    let pre = run_fresh(two_made.clone(), false);
    assert_eq!(completed_stack(&pre), vec![eng(t, 1), eng(t, 2)]);
    let r = run_fresh(with(&two_made, n(eq)), false);
    assert_eq!(completed_stack(&r), vec![int(0)], "{eq}");
    let r = run_fresh(with(&two_made, n(ne)), false);
    assert_eq!(completed_stack(&r), vec![int(1)], "{ne}");

    // A copied structure has the same handle.
    let copied = with(&k.make, stack(Opcode::CpTopSp, -4, 4));
    let pre = run_fresh(copied.clone(), false);
    assert_eq!(completed_stack(&pre), vec![eng(t, 1), eng(t, 1)]);
    let r = run_fresh(with(&copied, n(eq)), false);
    assert_eq!(completed_stack(&r), vec![int(1)], "{eq}");
    let r = run_fresh(with(&copied, n(ne)), false);
    assert_eq!(completed_stack(&r), vec![int(0)], "{ne}");

    // The host decides: a host that never finds two structures equal.
    let two_empty = vec![n(k.rsadd), n(k.rsadd)];
    let r = run_fresh(with(&two_empty, n(eq)), true);
    assert_eq!(completed_stack(&r), vec![int(0)], "{eq} via host");
    let r = run_fresh(with(&two_empty, n(ne)), true);
    assert_eq!(completed_stack(&r), vec![int(1)], "{ne} via host");

    // Inside EQUALTT/NEQUALTT the host is asked as well.
    let r = run_fresh(with(&two_empty, size(Opcode::EqualTT, 4)), true);
    assert_eq!(completed_stack(&r), vec![int(0)]);
    let r = run_fresh(with(&two_made, size(Opcode::EqualTT, 4)), false);
    assert_eq!(completed_stack(&r), vec![int(0)]);
    let r = run_fresh(with(&copied, size(Opcode::EqualTT, 4)), false);
    assert_eq!(completed_stack(&r), vec![int(1)]);
    let r = run_fresh(with(&copied, size(Opcode::NEqualTT, 4)), false);
    assert_eq!(completed_stack(&r), vec![int(0)]);

    // Failures: wrong cell types, a different engine type, underflow.
    for op in [eq, ne] {
        assert_eq!(
            fail(vec![n(k.rsadd), ci(1)], n(op)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(
            fail(vec![ci(1), n(k.rsadd)], n(op)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(
            fail(vec![n(k.rsadd), n(Opcode::RsAddI)], n(op)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(
            fail(vec![n(k.rsadd), n(Opcode::RsAddS)], n(op)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(fail(vec![n(k.rsadd)], n(op)), "stack_underflow", "{op}");
        assert_eq!(fail(vec![], n(op)), "stack_underflow", "{op}");
        let other = if t == EngineType::Effect {
            Opcode::RsAddEvt
        } else {
            Opcode::RsAddEff
        };
        assert_eq!(
            fail(vec![n(k.rsadd), n(other)], n(op)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(
            fail(vec![n(other), n(k.rsadd)], n(op)),
            "type_mismatch",
            "{op}"
        );
    }
}

#[test]
fn effect_structures_compare_through_the_host() {
    engine_pair_checks(&EngineKind {
        ty: EngineType::Effect,
        rsadd: Opcode::RsAddEff,
        equal: Opcode::EqualEffEff,
        nequal: Opcode::NEqualEffEff,
        make: vec![action(rid::MAKE_EFFECT, 0)],
    });
}

#[test]
fn event_structures_compare_through_the_host() {
    engine_pair_checks(&EngineKind {
        ty: EngineType::Event,
        rsadd: Opcode::RsAddEvt,
        equal: Opcode::EqualEvtEvt,
        nequal: Opcode::NEqualEvtEvt,
        make: vec![ci(1), action(rid::MAKE_EVENT, 1)],
    });
}

#[test]
fn location_structures_compare_through_the_host() {
    // VmMakeLocation(vector, float): the vector is popped first, so it is on top.
    engine_pair_checks(&EngineKind {
        ty: EngineType::Location,
        rsadd: Opcode::RsAddLoc,
        equal: Opcode::EqualLocLoc,
        nequal: Opcode::NEqualLocLoc,
        make: vec![
            cf(0.0),
            cf(0.0),
            cf(0.0),
            cf(0.0),
            action(rid::MAKE_LOCATION, 2),
        ],
    });
}

#[test]
fn talent_structures_compare_through_the_host() {
    engine_pair_checks(&EngineKind {
        ty: EngineType::Talent,
        rsadd: Opcode::RsAddTal,
        equal: Opcode::EqualTalTal,
        nequal: Opcode::NEqualTalTal,
        make: vec![ci(1), action(rid::MAKE_TALENT, 1)],
    });
}

// ---- GEQ / GT / LT / LEQ ----------------------------------------------------------------

/// `want` holds the result for `a < b`, `a == b` and `a > b`.
fn ordering(op_ii: Opcode, op_ff: Opcode, want: [i32; 3]) {
    for ((a, b), w) in [(1, 2), (2, 2), (3, 2)].into_iter().zip(want) {
        check_ii(op_ii, a, b, w);
    }
    check_ii(op_ii, -1, 0, want[0]);
    check_ii(op_ii, 0, -1, want[2]);
    check_ii(op_ii, i32::MIN, i32::MAX, want[0]);
    for ((a, b), w) in [(0.5, 1.5), (1.5, 1.5), (2.25, 1.5)].into_iter().zip(want) {
        check_ff_bool(op_ff, a, b, w);
    }
    check_ff_bool(op_ff, -0.5, 0.25, want[0]);
    check_ff_bool(op_ff, 0.0, -0.0, want[1]);
    // NaN is unordered: every comparison is false.
    check_ff_bool(op_ff, f32::NAN, 1.0, 0);
    check_ff_bool(op_ff, 1.0, f32::NAN, 0);
    check_ff_bool(op_ff, f32::NAN, f32::NAN, 0);
}

#[test]
fn geqii_and_geqff() {
    ordering(Opcode::GeqII, Opcode::GeqFF, [0, 1, 1]);
}

#[test]
fn gtii_and_gtff() {
    ordering(Opcode::GtII, Opcode::GtFF, [0, 0, 1]);
}

#[test]
fn ltii_and_ltff() {
    ordering(Opcode::LtII, Opcode::LtFF, [1, 0, 0]);
}

#[test]
fn leqii_and_leqff() {
    ordering(Opcode::LeqII, Opcode::LeqFF, [1, 1, 0]);
}

// ---- shifts -------------------------------------------------------------------------------

#[test]
fn shleftii_shifts_left_with_the_count_modulo_32() {
    check_ii(Opcode::ShLeftII, 1, 4, 16);
    check_ii(Opcode::ShLeftII, 3, 0, 3);
    check_ii(Opcode::ShLeftII, 1, 31, i32::MIN);
    check_ii(Opcode::ShLeftII, 1, 32, 1);
    check_ii(Opcode::ShLeftII, 1, 33, 2);
    check_ii(Opcode::ShLeftII, 1, -1, i32::MIN);
    check_ii(Opcode::ShLeftII, -1, 1, -2);
    check_ii(Opcode::ShLeftII, 0x4000_0000, 1, i32::MIN);
}

#[test]
fn shrightii_shifts_the_magnitude() {
    check_ii(Opcode::ShRightII, 16, 2, 4);
    check_ii(Opcode::ShRightII, 5, 1, 2);
    check_ii(Opcode::ShRightII, -5, 1, -2);
    check_ii(Opcode::ShRightII, -16, 2, -4);
    check_ii(Opcode::ShRightII, -1, 1, 0);
    check_ii(Opcode::ShRightII, -5, 0, -5);
    check_ii(Opcode::ShRightII, -5, 32, -5);
    check_ii(Opcode::ShRightII, 16, 34, 4);
    check_ii(Opcode::ShRightII, 8, -1, 0);
    check_ii(Opcode::ShRightII, i32::MIN, 1, 0x4000_0000);
}

#[test]
fn ushrightii_is_an_arithmetic_shift() {
    check_ii(Opcode::UShRightII, 16, 2, 4);
    check_ii(Opcode::UShRightII, 5, 1, 2);
    check_ii(Opcode::UShRightII, -5, 1, -3);
    check_ii(Opcode::UShRightII, -16, 2, -4);
    check_ii(Opcode::UShRightII, -1, 31, -1);
    check_ii(Opcode::UShRightII, i32::MIN, 31, -1);
    check_ii(Opcode::UShRightII, -5, 32, -5);
    check_ii(Opcode::UShRightII, 8, 33, 4);
    check_ii(Opcode::UShRightII, 8, -1, 0);
}

// ---- ADD ------------------------------------------------------------------------------------

#[test]
fn addii_wraps() {
    check_ii(Opcode::AddII, 2, 3, 5);
    check_ii(Opcode::AddII, -2, -3, -5);
    check_ii(Opcode::AddII, i32::MAX, 1, i32::MIN);
    check_ii(Opcode::AddII, i32::MIN, -1, i32::MAX);
}

#[test]
fn addff() {
    check_ff(Opcode::AddFF, 1.5, 0.25, 1.75);
    check_ff(Opcode::AddFF, -0.5, 0.5, 0.0);
}

#[test]
fn addif_and_addfi() {
    check(
        vec![ci(2), cf(0.5)],
        n(Opcode::AddIF),
        vec![int(2), float(0.5)],
        vec![float(2.5)],
    );
    check(
        vec![cf(0.5), ci(2)],
        n(Opcode::AddFI),
        vec![float(0.5), int(2)],
        vec![float(2.5)],
    );
    check(
        vec![ci(-3), cf(0.25)],
        n(Opcode::AddIF),
        vec![int(-3), float(0.25)],
        vec![float(-2.75)],
    );
}

#[test]
fn addss_concatenates_left_then_right() {
    let pre = |a: &str, b: &str| vec![string(a), string(b)];
    check(
        vec![cs("ab"), cs("cd")],
        n(Opcode::AddSS),
        pre("ab", "cd"),
        vec![string("abcd")],
    );
    check(
        vec![cs("cd"), cs("ab")],
        n(Opcode::AddSS),
        pre("cd", "ab"),
        vec![string("cdab")],
    );
    check(
        vec![cs(""), cs("x")],
        n(Opcode::AddSS),
        pre("", "x"),
        vec![string("x")],
    );
    check(
        vec![cs("x"), cs("")],
        n(Opcode::AddSS),
        pre("x", ""),
        vec![string("x")],
    );
    assert_eq!(
        fail(vec![cs("a"), ci(1)], n(Opcode::AddSS)),
        "type_mismatch"
    );
    assert_eq!(
        fail(vec![ci(1), cs("a")], n(Opcode::AddSS)),
        "type_mismatch"
    );
    assert_eq!(fail(vec![cs("a")], n(Opcode::AddSS)), "stack_underflow");
    // The result length is limited.
    let limits = Limits {
        max_string_len: 3,
        ..Limits::default()
    };
    let r = run_with(vec![cs("ab"), cs("cd"), n(Opcode::AddSS)], limits);
    assert_eq!(abort_kind(&r), "string_too_long");
}

#[test]
fn addvv_adds_componentwise() {
    let prefix = [v3(1.0, 2.0, 3.0), v3(0.5, 0.25, 1.5)].concat();
    check(
        prefix,
        n(Opcode::AddVV),
        [fl3(1.0, 2.0, 3.0), fl3(0.5, 0.25, 1.5)].concat(),
        fl3(1.5, 2.25, 4.5),
    );
    // Five cells are not two vectors.
    let short = [v3(1.0, 2.0, 3.0), vec![cf(1.0), cf(1.0)]].concat();
    assert_eq!(fail(short, n(Opcode::AddVV)), "stack_underflow");
    let bad = [vec![ci(1), cf(1.0), cf(1.0)], v3(1.0, 1.0, 1.0)].concat();
    assert_eq!(fail(bad, n(Opcode::AddVV)), "type_mismatch");
}

// ---- SUB ------------------------------------------------------------------------------------

#[test]
fn subii_wraps_and_keeps_operand_order() {
    check_ii(Opcode::SubII, 5, 3, 2);
    check_ii(Opcode::SubII, 3, 5, -2);
    check_ii(Opcode::SubII, i32::MIN, 1, i32::MAX);
    check_ii(Opcode::SubII, i32::MAX, -1, i32::MIN);
}

#[test]
fn subff_keeps_operand_order() {
    check_ff(Opcode::SubFF, 1.5, 0.25, 1.25);
    check_ff(Opcode::SubFF, 0.25, 1.5, -1.25);
}

#[test]
fn subif_and_subfi_keep_operand_order() {
    check(
        vec![ci(3), cf(0.5)],
        n(Opcode::SubIF),
        vec![int(3), float(0.5)],
        vec![float(2.5)],
    );
    check(
        vec![cf(0.5), ci(3)],
        n(Opcode::SubFI),
        vec![float(0.5), int(3)],
        vec![float(-2.5)],
    );
}

#[test]
fn subvv_subtracts_the_right_vector_from_the_left() {
    let prefix = [v3(10.0, 20.0, 30.0), v3(1.0, 2.0, 3.0)].concat();
    check(
        prefix,
        n(Opcode::SubVV),
        [fl3(10.0, 20.0, 30.0), fl3(1.0, 2.0, 3.0)].concat(),
        fl3(9.0, 18.0, 27.0),
    );
    let swapped = [v3(1.0, 2.0, 3.0), v3(10.0, 20.0, 30.0)].concat();
    assert_eq!(
        completed_stack(&run(with(&swapped, n(Opcode::SubVV)))),
        fl3(-9.0, -18.0, -27.0)
    );
    let short = [v3(1.0, 2.0, 3.0), vec![cf(1.0), cf(1.0)]].concat();
    assert_eq!(fail(short, n(Opcode::SubVV)), "stack_underflow");
}

// ---- MUL ------------------------------------------------------------------------------------

#[test]
fn mulii_wraps() {
    check_ii(Opcode::MulII, 6, 7, 42);
    check_ii(Opcode::MulII, -3, 4, -12);
    check_ii(Opcode::MulII, 0x4000_0000, 4, 0);
    check_ii(Opcode::MulII, i32::MIN, -1, i32::MIN);
}

#[test]
fn mulff() {
    check_ff(Opcode::MulFF, 1.5, 2.0, 3.0);
    check_ff(Opcode::MulFF, -0.5, 0.5, -0.25);
}

#[test]
fn mulif_and_mulfi() {
    check(
        vec![ci(3), cf(0.5)],
        n(Opcode::MulIF),
        vec![int(3), float(0.5)],
        vec![float(1.5)],
    );
    check(
        vec![cf(0.5), ci(3)],
        n(Opcode::MulFI),
        vec![float(0.5), int(3)],
        vec![float(1.5)],
    );
}

#[test]
fn mulvf_scales_a_vector() {
    let prefix = [v3(1.0, 2.0, 3.0), vec![cf(2.0)]].concat();
    check(
        prefix,
        n(Opcode::MulVF),
        [fl3(1.0, 2.0, 3.0), vec![float(2.0)]].concat(),
        fl3(2.0, 4.0, 6.0),
    );
    // The scalar must be a float; a lone vector is not enough.
    let bad = [v3(1.0, 2.0, 3.0), vec![ci(2)]].concat();
    assert_eq!(fail(bad, n(Opcode::MulVF)), "type_mismatch");
    assert_eq!(fail(v3(1.0, 2.0, 3.0), n(Opcode::MulVF)), "stack_underflow");
}

#[test]
fn mulfv_scales_a_vector() {
    let prefix = [vec![cf(2.0)], v3(1.0, 2.0, 3.0)].concat();
    check(
        prefix,
        n(Opcode::MulFV),
        [vec![float(2.0)], fl3(1.0, 2.0, 3.0)].concat(),
        fl3(2.0, 4.0, 6.0),
    );
    let bad = [vec![cf(2.0), cf(1.0), cf(1.0)], vec![ci(1)]].concat();
    assert_eq!(fail(bad, n(Opcode::MulFV)), "type_mismatch");
    assert_eq!(
        fail(vec![cf(1.0), cf(1.0), cf(1.0)], n(Opcode::MulFV)),
        "stack_underflow"
    );
}

// ---- DIV / MOD ------------------------------------------------------------------------------

#[test]
fn divii_truncates_toward_zero() {
    check_ii(Opcode::DivII, 7, 2, 3);
    check_ii(Opcode::DivII, -7, 2, -3);
    check_ii(Opcode::DivII, 7, -2, -3);
    check_ii(Opcode::DivII, 0, 5, 0);
    check_ii(Opcode::DivII, i32::MIN, 1, i32::MIN);
    check_ii(Opcode::DivII, i32::MAX, -1, -i32::MAX);
    assert_eq!(
        fail(vec![ci(1), ci(0)], n(Opcode::DivII)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![ci(0), ci(0)], n(Opcode::DivII)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![ci(i32::MIN), ci(-1)], n(Opcode::DivII)),
        "integer_overflow"
    );
}

#[test]
fn modii_takes_the_dividends_sign() {
    check_ii(Opcode::ModII, 7, 3, 1);
    check_ii(Opcode::ModII, -7, 3, -1);
    check_ii(Opcode::ModII, 7, -3, 1);
    check_ii(Opcode::ModII, 6, 3, 0);
    check_ii(Opcode::ModII, i32::MAX, -1, 0);
    assert_eq!(
        fail(vec![ci(1), ci(0)], n(Opcode::ModII)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![ci(i32::MIN), ci(-1)], n(Opcode::ModII)),
        "integer_overflow"
    );
}

#[test]
fn divff_and_its_zero_divisors() {
    check_ff(Opcode::DivFF, 1.0, 4.0, 0.25);
    check_ff(Opcode::DivFF, 3.0, 2.0, 1.5);
    check_ff(Opcode::DivFF, -3.0, 2.0, -1.5);
    check_ff(Opcode::DivFF, 0.0, 2.0, 0.0);
    assert_eq!(
        fail(vec![cf(1.0), cf(0.0)], n(Opcode::DivFF)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![cf(1.0), cf(-0.0)], n(Opcode::DivFF)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![cf(0.0), cf(0.0)], n(Opcode::DivFF)),
        "division_by_zero"
    );
}

#[test]
fn divif_and_divfi() {
    check(
        vec![ci(3), cf(2.0)],
        n(Opcode::DivIF),
        vec![int(3), float(2.0)],
        vec![float(1.5)],
    );
    check(
        vec![cf(3.0), ci(2)],
        n(Opcode::DivFI),
        vec![float(3.0), int(2)],
        vec![float(1.5)],
    );
    check(
        vec![ci(1), cf(4.0)],
        n(Opcode::DivIF),
        vec![int(1), float(4.0)],
        vec![float(0.25)],
    );
    assert_eq!(
        fail(vec![ci(1), cf(0.0)], n(Opcode::DivIF)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![ci(1), cf(-0.0)], n(Opcode::DivIF)),
        "division_by_zero"
    );
    assert_eq!(
        fail(vec![cf(1.0), ci(0)], n(Opcode::DivFI)),
        "division_by_zero"
    );
}

#[test]
fn divvf_divides_a_vector_by_a_float() {
    let prefix = [v3(2.0, 4.0, 8.0), vec![cf(2.0)]].concat();
    check(
        prefix,
        n(Opcode::DivVF),
        [fl3(2.0, 4.0, 8.0), vec![float(2.0)]].concat(),
        fl3(1.0, 2.0, 4.0),
    );
    for zero in [0.0, -0.0] {
        let bad = [v3(1.0, 2.0, 3.0), vec![cf(zero)]].concat();
        assert_eq!(fail(bad, n(Opcode::DivVF)), "division_by_zero");
    }
    let bad = [v3(1.0, 2.0, 3.0), vec![ci(2)]].concat();
    assert_eq!(fail(bad, n(Opcode::DivVF)), "type_mismatch");
}

#[test]
fn divfv_divides_a_float_by_each_component() {
    let prefix = [vec![cf(8.0)], v3(1.0, 2.0, 4.0)].concat();
    check(
        prefix,
        n(Opcode::DivFV),
        [vec![float(8.0)], fl3(1.0, 2.0, 4.0)].concat(),
        fl3(8.0, 4.0, 2.0),
    );
    // A zero in any component aborts.
    for bad in [
        v3(0.0, 1.0, 1.0),
        v3(1.0, 0.0, 1.0),
        v3(1.0, 1.0, 0.0),
        v3(1.0, -0.0, 1.0),
    ] {
        let ops = [vec![cf(8.0)], bad].concat();
        assert_eq!(fail(ops, n(Opcode::DivFV)), "division_by_zero");
    }
    let bad = [vec![ci(8)], v3(1.0, 1.0, 1.0)].concat();
    assert_eq!(fail(bad, n(Opcode::DivFV)), "type_mismatch");
}

// ---- NEGI / NEGF / COMPI / NOTI --------------------------------------------------------------

#[test]
fn negi_negates_and_wraps() {
    check(vec![ci(5)], n(Opcode::NegI), vec![int(5)], vec![int(-5)]);
    check(vec![ci(-5)], n(Opcode::NegI), vec![int(-5)], vec![int(5)]);
    check(vec![ci(0)], n(Opcode::NegI), vec![int(0)], vec![int(0)]);
    check(
        vec![ci(i32::MIN)],
        n(Opcode::NegI),
        vec![int(i32::MIN)],
        vec![int(i32::MIN)],
    );
    assert_eq!(fail(vec![cf(1.0)], n(Opcode::NegI)), "type_mismatch");
    assert_eq!(fail(vec![], n(Opcode::NegI)), "stack_underflow");
}

#[test]
fn negf_flips_the_sign_bit() {
    check(
        vec![cf(0.5)],
        n(Opcode::NegF),
        vec![float(0.5)],
        vec![float(-0.5)],
    );
    check(
        vec![cf(-2.25)],
        n(Opcode::NegF),
        vec![float(-2.25)],
        vec![float(2.25)],
    );
    check(
        vec![cf(0.0)],
        n(Opcode::NegF),
        vec![float(0.0)],
        vec![float(-0.0)],
    );
    assert_eq!(fail(vec![ci(1)], n(Opcode::NegF)), "type_mismatch");
    assert_eq!(fail(vec![], n(Opcode::NegF)), "stack_underflow");
}

#[test]
fn compi_is_a_bitwise_not() {
    check(vec![ci(0)], n(Opcode::CompI), vec![int(0)], vec![int(-1)]);
    check(vec![ci(5)], n(Opcode::CompI), vec![int(5)], vec![int(-6)]);
    check(vec![ci(-1)], n(Opcode::CompI), vec![int(-1)], vec![int(0)]);
    check(
        vec![ci(i32::MIN)],
        n(Opcode::CompI),
        vec![int(i32::MIN)],
        vec![int(i32::MAX)],
    );
    assert_eq!(fail(vec![cs("a")], n(Opcode::CompI)), "type_mismatch");
    assert_eq!(fail(vec![], n(Opcode::CompI)), "stack_underflow");
}

#[test]
fn noti_is_a_logical_not() {
    check(vec![ci(0)], n(Opcode::NotI), vec![int(0)], vec![int(1)]);
    check(vec![ci(7)], n(Opcode::NotI), vec![int(7)], vec![int(0)]);
    check(vec![ci(-1)], n(Opcode::NotI), vec![int(-1)], vec![int(0)]);
    check(vec![ci(1)], n(Opcode::NotI), vec![int(1)], vec![int(0)]);
    assert_eq!(fail(vec![cf(0.0)], n(Opcode::NotI)), "type_mismatch");
    assert_eq!(fail(vec![], n(Opcode::NotI)), "stack_underflow");
}

// ---- MOVSP / DESTRUCT -----------------------------------------------------------------------

#[test]
fn movsp_drops_cells() {
    let three = vec![ci(1), ci(2), ci(3)];
    let pre = vec![int(1), int(2), int(3)];
    check(three.clone(), movsp(-8), pre.clone(), vec![int(1)]);
    check(three.clone(), movsp(-4), pre.clone(), vec![int(1), int(2)]);
    check(three.clone(), movsp(-12), pre.clone(), vec![]);
    check(three, movsp(0), pre, vec![int(1), int(2), int(3)]);
    // Cells of any type are dropped.
    check(
        vec![ci(1), cs("a"), cf(0.5)],
        movsp(-8),
        vec![int(1), string("a"), float(0.5)],
        vec![int(1)],
    );
}

#[test]
fn movsp_failures() {
    let three = vec![ci(1), ci(2), ci(3)];
    assert_eq!(fail(three.clone(), movsp(-6)), "misaligned");
    assert_eq!(fail(three.clone(), movsp(2)), "misaligned");
    assert_eq!(fail(three.clone(), movsp(4)), "bad_stack_access");
    assert_eq!(fail(three, movsp(-16)), "stack_underflow");
    assert_eq!(fail(vec![], movsp(-4)), "stack_underflow");
}

#[test]
fn destruct_removes_a_region_and_keeps_a_member() {
    let four = vec![ci(1), ci(2), ci(3), ci(4)];
    let pre = vec![int(1), int(2), int(3), int(4)];
    // size, offset, keep
    check(
        four.clone(),
        destruct(16, 4, 8),
        pre.clone(),
        vec![int(2), int(3)],
    );
    check(four.clone(), destruct(16, 0, 4), pre.clone(), vec![int(1)]);
    check(four.clone(), destruct(16, 12, 4), pre.clone(), vec![int(4)]);
    check(four.clone(), destruct(16, 0, 16), pre.clone(), pre.clone());
    check(four.clone(), destruct(16, 0, 0), pre.clone(), vec![]);
    check(
        four.clone(),
        destruct(8, 0, 4),
        pre.clone(),
        vec![int(1), int(2), int(3)],
    );
    check(four, destruct(8, 4, 4), pre, vec![int(1), int(2), int(4)]);
    // Only the top `size` bytes are touched.
    check(
        vec![ci(9), ci(1), ci(2)],
        destruct(8, 4, 4),
        vec![int(9), int(1), int(2)],
        vec![int(9), int(2)],
    );
    // A kept member can be of any type.
    check(
        vec![ci(1), cs("m"), co(0)],
        destruct(12, 4, 4),
        vec![int(1), string("m"), object(CALLER)],
        vec![string("m")],
    );
}

#[test]
fn destruct_failures() {
    let two = vec![ci(1), ci(2)];
    assert_eq!(fail(two.clone(), destruct(6, 0, 0)), "misaligned");
    assert_eq!(fail(two.clone(), destruct(8, 2, 0)), "misaligned");
    assert_eq!(fail(two.clone(), destruct(8, 0, 2)), "misaligned");
    // The kept member does not lie within the region.
    assert_eq!(fail(two.clone(), destruct(8, 4, 8)), "bad_stack_access");
    assert_eq!(fail(two.clone(), destruct(8, 0, 12)), "bad_stack_access");
    assert_eq!(fail(two.clone(), destruct(8, -4, 4)), "bad_stack_access");
    // Region larger than the stack.
    assert_eq!(fail(two, destruct(12, 0, 0)), "stack_underflow");
    assert_eq!(fail(vec![], destruct(4, 0, 0)), "stack_underflow");
}

// ---- INCISP / DECISP / INCIBP / DECIBP -----------------------------------------------------

#[test]
fn incisp_increments_a_cell_in_place() {
    check(
        vec![ci(5), ci(7)],
        off(Opcode::IncISp, -8),
        vec![int(5), int(7)],
        vec![int(6), int(7)],
    );
    check(
        vec![ci(5), ci(7)],
        off(Opcode::IncISp, -4),
        vec![int(5), int(7)],
        vec![int(5), int(8)],
    );
    check(
        vec![ci(i32::MAX)],
        off(Opcode::IncISp, -4),
        vec![int(i32::MAX)],
        vec![int(i32::MIN)],
    );
    check(
        vec![ci(-1)],
        off(Opcode::IncISp, -4),
        vec![int(-1)],
        vec![int(0)],
    );
}

#[test]
fn decisp_decrements_a_cell_in_place() {
    check(
        vec![ci(5), ci(7)],
        off(Opcode::DecISp, -8),
        vec![int(5), int(7)],
        vec![int(4), int(7)],
    );
    check(
        vec![ci(5), ci(7)],
        off(Opcode::DecISp, -4),
        vec![int(5), int(7)],
        vec![int(5), int(6)],
    );
    check(
        vec![ci(i32::MIN)],
        off(Opcode::DecISp, -4),
        vec![int(i32::MIN)],
        vec![int(i32::MAX)],
    );
}

#[test]
fn incisp_and_decisp_failures() {
    for op in [Opcode::IncISp, Opcode::DecISp] {
        let two = vec![ci(1), ci(2)];
        assert_eq!(fail(two.clone(), off(op, -6)), "misaligned", "{op}");
        assert_eq!(fail(two.clone(), off(op, -12)), "bad_stack_access", "{op}");
        assert_eq!(fail(two.clone(), off(op, 0)), "bad_stack_access", "{op}");
        assert_eq!(fail(two, off(op, 4)), "bad_stack_access", "{op}");
        assert_eq!(fail(vec![], off(op, -4)), "bad_stack_access", "{op}");
        // Only int cells can be bumped.
        assert_eq!(fail(vec![cf(1.0)], off(op, -4)), "type_mismatch", "{op}");
        assert_eq!(
            fail(vec![ci(1), cs("a")], off(op, -4)),
            "type_mismatch",
            "{op}"
        );
        assert_eq!(
            fail(vec![ci(1), co(0)], off(op, -4)),
            "type_mismatch",
            "{op}"
        );
    }
}

#[test]
fn incibp_increments_a_global_in_place() {
    check(
        globals(),
        off(Opcode::IncIBp, -4),
        globals_stack(),
        vec![int(10), int(21), int(0)],
    );
    check(
        globals(),
        off(Opcode::IncIBp, -8),
        globals_stack(),
        vec![int(11), int(20), int(0)],
    );
    check(
        vec![ci(i32::MAX), n(Opcode::SaveBp)],
        off(Opcode::IncIBp, -4),
        vec![int(i32::MAX), int(0)],
        vec![int(i32::MIN), int(0)],
    );
}

#[test]
fn decibp_decrements_a_global_in_place() {
    check(
        globals(),
        off(Opcode::DecIBp, -4),
        globals_stack(),
        vec![int(10), int(19), int(0)],
    );
    check(
        globals(),
        off(Opcode::DecIBp, -8),
        globals_stack(),
        vec![int(9), int(20), int(0)],
    );
    check(
        vec![ci(i32::MIN), n(Opcode::SaveBp)],
        off(Opcode::DecIBp, -4),
        vec![int(i32::MIN), int(0)],
        vec![int(i32::MAX), int(0)],
    );
}

#[test]
fn incibp_and_decibp_failures() {
    for op in [Opcode::IncIBp, Opcode::DecIBp] {
        assert_eq!(fail(globals(), off(op, -6)), "misaligned", "{op}");
        assert_eq!(fail(globals(), off(op, -12)), "bad_stack_access", "{op}");
        assert_eq!(fail(globals(), off(op, 0)), "bad_stack_access", "{op}");
        assert_eq!(fail(globals(), off(op, 4)), "bad_stack_access", "{op}");
        // No SAVEBP: BP is 0.
        assert_eq!(fail(vec![ci(1)], off(op, -4)), "bad_stack_access", "{op}");
        // Only int cells can be bumped.
        assert_eq!(
            fail(vec![cf(1.0), n(Opcode::SaveBp)], off(op, -4)),
            "type_mismatch",
            "{op}"
        );
    }
}

// ---- SAVEBP / RESTOREBP ---------------------------------------------------------------------

#[test]
fn savebp_pushes_the_old_base_pointer_in_bytes() {
    // BP starts at 0.
    check(vec![], n(Opcode::SaveBp), vec![], vec![int(0)]);
    check(
        vec![ci(7)],
        n(Opcode::SaveBp),
        vec![int(7)],
        vec![int(7), int(0)],
    );
    // A second SAVEBP saves the first one's BP (index 1 -> 4 bytes).
    check(
        vec![ci(1), n(Opcode::SaveBp), ci(2)],
        n(Opcode::SaveBp),
        vec![int(1), int(0), int(2)],
        vec![int(1), int(0), int(2), int(4)],
    );
    // The stack limit applies.
    let limits = Limits {
        max_stack_cells: 1,
        ..Limits::default()
    };
    let r = run_with(vec![ci(1), n(Opcode::SaveBp)], limits);
    assert_eq!(abort_kind(&r), "stack_overflow");
}

#[test]
fn restorebp_pops_the_saved_value_into_bp() {
    // After the nested SAVEBP + RESTOREBP, BP is back at index 1, so -4
    // addresses cell 0.
    let prefix = vec![
        ci(1),
        n(Opcode::SaveBp),
        ci(2),
        n(Opcode::SaveBp),
        n(Opcode::RestoreBp),
    ];
    let r = run(prefix.clone());
    assert_eq!(completed_stack(&r), vec![int(1), int(0), int(2)]);
    check(
        prefix,
        stack(Opcode::CpTopBp, -4, 4),
        vec![int(1), int(0), int(2)],
        vec![int(1), int(0), int(2), int(1)],
    );
    // SAVEBP then RESTOREBP changes nothing.
    check(
        vec![ci(3), n(Opcode::SaveBp)],
        n(Opcode::RestoreBp),
        vec![int(3), int(0)],
        vec![int(3)],
    );
    // A value equal to the current depth is a valid base pointer.
    check(
        vec![ci(0), ci(4)],
        n(Opcode::RestoreBp),
        vec![int(0), int(4)],
        vec![int(0)],
    );
}

#[test]
fn restorebp_of_a_value_that_is_no_base_pointer_resets_bp_and_the_run_goes_on() {
    // ADR-0011 amendment 1: both reference engines pop the cell unchecked, and
    // a shipped script reaches its epilogue with one cell too many. The cell is
    // popped, `BP` becomes 0, nothing aborts.
    // Not a multiple of four.
    check(vec![ci(3)], n(Opcode::RestoreBp), vec![int(3)], vec![]);
    // Negative.
    check(vec![ci(-4)], n(Opcode::RestoreBp), vec![int(-4)], vec![]);
    // More cells than the stack holds.
    check(vec![ci(400)], n(Opcode::RestoreBp), vec![int(400)], vec![]);
    check(
        vec![ci(0), ci(8)],
        n(Opcode::RestoreBp),
        vec![int(0), int(8)],
        vec![int(0)],
    );
    // `BP` is 0 afterwards, so a global is not addressable any more.
    assert_eq!(
        abort_kind(&run(vec![
            ci(1),
            ci(3),
            n(Opcode::RestoreBp),
            stack(Opcode::CpTopBp, -4, 4),
        ])),
        "bad_stack_access"
    );
    // The type check and the underflow check are kept.
    assert_eq!(fail(vec![cf(0.0)], n(Opcode::RestoreBp)), "type_mismatch");
    assert_eq!(fail(vec![], n(Opcode::RestoreBp)), "stack_underflow");
}

// ---- JMP / JZ / JNZ / JSR / RETN ------------------------------------------------------------

#[test]
fn jmp_skips_forward() {
    let ops = asm(vec![
        ci(1).into(),
        to(Opcode::Jmp, "end"),
        ci(2).into(),
        label("end"),
        ci(3).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed_stack(&r), vec![int(1), int(3)]);
    assert_eq!(r.instructions, 3);
}

#[test]
fn jmp_goes_backward() {
    // Count a cell up to 2: a backward JMP repeats the body until the test
    // (cell >= 2) lets control fall through to the forward JMP.
    let ops = asm(vec![
        ci(0).into(),
        label("top"),
        off(Opcode::IncISp, -4).into(),
        stack(Opcode::CpTopSp, -4, 4).into(),
        ci(2).into(),
        n(Opcode::GeqII).into(),
        to(Opcode::Jz, "again"),
        to(Opcode::Jmp, "done"),
        label("again"),
        to(Opcode::Jmp, "top"),
        label("done"),
        n(Opcode::Nop).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed_stack(&r), vec![int(2)]);
}

#[test]
fn jmp_to_a_non_instruction_aborts() {
    assert_eq!(fail(vec![], jump(Opcode::Jmp, 1)), "bad_jump");
    assert_eq!(fail(vec![], jump(Opcode::Jmp, -100)), "bad_jump");
    assert_eq!(fail(vec![ci(1)], jump(Opcode::Jmp, 3)), "bad_jump");
}

fn jz_program(cond: i32) -> Vec<Instr> {
    asm(vec![
        ci(cond).into(),
        to(Opcode::Jz, "skip"),
        ci(111).into(),
        label("skip"),
        ci(222).into(),
    ])
}

fn jnz_program(cond: i32) -> Vec<Instr> {
    asm(vec![
        ci(cond).into(),
        to(Opcode::Jnz, "skip"),
        ci(111).into(),
        label("skip"),
        ci(222).into(),
    ])
}

#[test]
fn jz_jumps_on_zero_and_pops_the_condition() {
    // Taken: the condition is consumed, 111 is skipped.
    assert_eq!(completed_stack(&run(jz_program(0))), vec![int(222)]);
    // Not taken, for positive and negative conditions.
    assert_eq!(
        completed_stack(&run(jz_program(1))),
        vec![int(111), int(222)]
    );
    assert_eq!(
        completed_stack(&run(jz_program(-5))),
        vec![int(111), int(222)]
    );
    assert_eq!(
        completed_stack(&run(jz_program(i32::MIN))),
        vec![int(111), int(222)]
    );
}

#[test]
fn jnz_jumps_on_nonzero_and_pops_the_condition() {
    assert_eq!(
        completed_stack(&run(jnz_program(0))),
        vec![int(111), int(222)]
    );
    assert_eq!(completed_stack(&run(jnz_program(1))), vec![int(222)]);
    assert_eq!(completed_stack(&run(jnz_program(-5))), vec![int(222)]);
    assert_eq!(completed_stack(&run(jnz_program(i32::MIN))), vec![int(222)]);
}

#[test]
fn jnz_loops_backward() {
    // cell = 0; do { cell++ } while (cell < 3);
    let ops = asm(vec![
        ci(0).into(),
        label("top"),
        off(Opcode::IncISp, -4).into(),
        stack(Opcode::CpTopSp, -4, 4).into(),
        ci(3).into(),
        n(Opcode::LtII).into(),
        to(Opcode::Jnz, "top"),
    ]);
    let r = run(ops);
    assert_eq!(completed_stack(&r), vec![int(3)]);
}

#[test]
fn conditional_jumps_failures() {
    for op in [Opcode::Jz, Opcode::Jnz] {
        assert_eq!(fail(vec![], jump(op, 6)), "stack_underflow", "{op}");
        assert_eq!(fail(vec![cf(0.0)], jump(op, 6)), "type_mismatch", "{op}");
        assert_eq!(fail(vec![cs("a")], jump(op, 6)), "type_mismatch", "{op}");
    }
    // A bad target matters only when the jump is taken.
    assert_eq!(fail(vec![ci(0)], jump(Opcode::Jz, 1)), "bad_jump");
    assert_eq!(fail(vec![ci(1)], jump(Opcode::Jnz, 1)), "bad_jump");
    assert_eq!(fail(vec![ci(0)], jump(Opcode::Jz, -100)), "bad_jump");
    assert_eq!(fail(vec![ci(1)], jump(Opcode::Jnz, -100)), "bad_jump");
}

#[test]
fn jsr_calls_and_retn_returns_to_the_next_instruction() {
    let ops = asm(vec![
        to(Opcode::Jsr, "f"),
        ci(1).into(),
        n(Opcode::Retn).into(),
        label("f"),
        ci(2).into(),
        n(Opcode::Retn).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed_stack(&r), vec![int(2), int(1)]);
    assert_eq!(r.peak_call_depth, 1);
    assert_eq!(r.instructions, 5);
}

#[test]
fn jsr_nests_and_leaves_the_data_stack_alone() {
    let ops = asm(vec![
        to(Opcode::Jsr, "f"),
        ci(1).into(),
        n(Opcode::Retn).into(),
        label("f"),
        to(Opcode::Jsr, "g"),
        ci(2).into(),
        n(Opcode::Retn).into(),
        label("g"),
        ci(3).into(),
        n(Opcode::Retn).into(),
    ]);
    let r = run(ops);
    assert_eq!(completed_stack(&r), vec![int(3), int(2), int(1)]);
    assert_eq!(r.peak_call_depth, 2);
    assert_eq!(r.instructions, 8);
}

#[test]
fn jsr_to_a_non_instruction_aborts() {
    assert_eq!(fail(vec![], jump(Opcode::Jsr, 1)), "bad_jump");
    assert_eq!(fail(vec![ci(1)], jump(Opcode::Jsr, -100)), "bad_jump");
}

#[test]
fn retn_with_an_empty_call_stack_completes_the_run() {
    let r = run(vec![ci(1), n(Opcode::Retn), ci(2)]);
    assert_eq!(completed_stack(&r), vec![int(1)]);
    assert_eq!(
        r.outcome,
        Outcome::Completed {
            return_value: Some(int(1))
        }
    );
    assert_eq!(r.instructions, 2);
    // Running off the end completes too.
    let r = run(vec![ci(1), ci(2)]);
    assert_eq!(completed_stack(&r), vec![int(1), int(2)]);
}

// ---- STORE_STATE and NOP ---------------------------------------------------------------------

/// `STORE_STATE bp sp; JMP over; NOP (the block); over: <consumer>; RETN`.
fn store_state_program(bp: u32, sp: u32, prefix: Vec<Instr>, consumer: Vec<Instr>) -> Vec<Instr> {
    let mut items: Vec<Item> = prefix.into_iter().map(Item::from).collect();
    items.push(store_state(bp, sp).into());
    items.push(to(Opcode::Jmp, "over"));
    items.push(n(Opcode::Nop).into());
    items.push(label("over"));
    items.extend(consumer.into_iter().map(Item::from));
    items.push(n(Opcode::Retn).into());
    asm(items)
}

#[test]
fn store_state_captures_globals_and_locals_into_pending_state() {
    // Stack [100, Int(0), 7], BP 1: one global, one local.
    let ops = store_state_program(4, 4, vec![ci(100), n(Opcode::SaveBp), ci(7)], vec![]);
    let prog = program(ops);
    let at = prog
        .instructions()
        .iter()
        .find(|i| i.opcode == Opcode::StoreState)
        .unwrap()
        .offset;
    let reg = registry();
    let r = Vm::new(&reg).run(&prog, &ctx(), &mut cotoroid_ncs::vm::StubHost::new());
    assert_eq!(completed_stack(&r), vec![int(100), int(0), int(7)]);
    let cont = r
        .pending_state
        .expect("an unconsumed STORE_STATE stays pending");
    assert_eq!(cont.resume_offset, at + 16);
    assert_eq!(cont.globals, vec![int(100)]);
    assert_eq!(cont.locals, vec![int(7)]);
    assert_eq!(cont.context, ctx());
}

#[test]
fn store_state_with_nothing_to_capture() {
    let prog = program(store_state_program(0, 0, vec![], vec![]));
    let reg = registry();
    let r = Vm::new(&reg).run(&prog, &ctx(), &mut cotoroid_ncs::vm::StubHost::new());
    assert!(r.stack.is_empty());
    let cont = r.pending_state.expect("pending");
    assert!(cont.globals.is_empty());
    assert!(cont.locals.is_empty());
}

#[test]
fn an_action_with_an_action_parameter_consumes_the_stored_state() {
    let prog = program(store_state_program(
        0,
        4,
        vec![ci(5)],
        vec![action(rid::DO, 1)],
    ));
    let reg = registry();
    let mut host = cotoroid_ncs::vm::StubHost::new();
    let r = Vm::new(&reg).run(&prog, &ctx(), &mut host);
    assert_eq!(completed_stack(&r), vec![int(5)]);
    assert!(r.pending_state.is_none());
    assert_eq!(host.continuations().len(), 1);
    assert_eq!(host.continuations()[0].continuation.locals, vec![int(5)]);
}

#[test]
fn store_state_failures() {
    // Resume point (offset + 16) is not an instruction.
    assert_eq!(fail(vec![], store_state(0, 0)), "bad_jump");
    let with_tail = |bp, sp| {
        run(vec![
            ci(1),
            store_state(bp, sp),
            jump(Opcode::Jmp, 6),
            n(Opcode::Retn),
        ])
    };
    // More globals than lie below BP; more locals than the stack holds.
    assert_eq!(abort_kind(&with_tail(4, 0)), "bad_stack_access");
    assert_eq!(abort_kind(&with_tail(0, 8)), "bad_stack_access");
    // Sizes that are not whole cells.
    assert_eq!(abort_kind(&with_tail(2, 0)), "misaligned");
    assert_eq!(abort_kind(&with_tail(0, 6)), "misaligned");
}

#[test]
fn nop_does_nothing() {
    check(vec![], n(Opcode::Nop), vec![], vec![]);
    check(
        vec![ci(1), cs("a")],
        n(Opcode::Nop),
        vec![int(1), string("a")],
        vec![int(1), string("a")],
    );
    let r = run(vec![ci(1), n(Opcode::Nop), n(Opcode::Nop)]);
    assert_eq!(completed_stack(&r), vec![int(1)]);
    assert_eq!(r.instructions, 3);
}

#[test]
fn store_state_refuses_when_the_stack_has_dropped_below_bp() {
    // Stack [100, saved BP], BP 1, then MOVSP drops both cells: the stack
    // (0 cells) is below BP (1), so the one global the instruction asks for
    // is not there. Specified as bad_stack_access, not an empty capture.
    let ops = store_state_program(4, 0, vec![ci(100), n(Opcode::SaveBp), movsp(-8)], vec![]);
    let prog = program(ops);
    let reg = registry();
    let r = Vm::new(&reg).run(&prog, &ctx(), &mut cotoroid_ncs::vm::StubHost::new());
    assert_eq!(abort_kind(&r), "bad_stack_access");
}
