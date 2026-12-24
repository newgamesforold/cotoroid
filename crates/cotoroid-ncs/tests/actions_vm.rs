// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! World-free handlers called through `ACTION` from hand-assembled NCS, the
//! stub host's use of them, and a sweep that calls every registered routine.

mod actions_common;

use actions_common::{action, binding, cf, ci, cs, ctx, n, synth_source};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::actions::{SimpleEnv, VecStructStore, world_free_binding};
use cotoroid_ncs::vm::{BoundHost, Outcome, Program, RunReport, StubHost, Value, Vm, VmError};
use cotoroid_ncs::{ActionRegistry, NssType};

/// Prototypes of routines that only these tests need: engine-structure
/// constructors and accessors (picked up by the registration rule) and one
/// routine without a handler.
const EXTRA: &str = "\
effect EffectVmThing(int nA, float fB);\n\
effect MagicalEffect(effect eEffect);\n\
effect EffectLinkEffects(effect eChild, effect eParent);\n\
event EventUserDefined(int nNumber);\n\
talent TalentSpell(int nSpell);\n\
location Location(vector vPosition, float fOrientation);\n\
int GetIsEffectValid(effect eEffect);\n\
int GetIsTalentValid(talent tTalent);\n\
int GetTypeFromTalent(talent tTalent);\n\
int GetIdFromTalent(talent tTalent);\n\
vector GetPositionFromLocation(location lLocation);\n\
float GetFacingFromLocation(location lLocation);\n\
float GetDistanceBetweenLocations(location lA, location lB);\n\
int VmUnbound();\n\
";

fn sweep_registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(synth_source(EXTRA).as_bytes()).unwrap()
}

fn program(ops: Vec<(Opcode, Operands)>) -> Program {
    let ncs = Ncs::assemble(ops).unwrap();
    Program::from_ncs("synthetic", ncs).unwrap()
}

fn completed_value(report: &RunReport) -> Option<Value> {
    match &report.outcome {
        Outcome::Completed { return_value } => return_value.clone(),
        other => panic!("expected completion, got {other:?}"),
    }
}

/// Runs `ops` against the world-free handlers with a random source seeded
/// with `seed`.
fn run_seeded(
    reg: &ActionRegistry,
    ops: Vec<(Opcode, Operands)>,
    seed: u64,
) -> (RunReport, SimpleEnv) {
    let b = binding(reg);
    let mut host = BoundHost::new(&b, SimpleEnv::with_seed(seed));
    let report = Vm::new(reg).run(&program(ops), &ctx(), &mut host);
    (report, host.state)
}

fn int(v: i32) -> Value {
    Value::Int(v)
}

/// A body that ends with `RETN`, so the top cell is the run's result.
fn with_retn(mut body: Vec<(Opcode, Operands)>) -> Vec<(Opcode, Operands)> {
    body.push(n(Opcode::Retn));
    body
}

#[test]
fn ship_build_is_true() {
    let reg = sweep_registry();
    let (report, _) = run_seeded(&reg, with_retn(vec![action(&reg, "ShipBuild", 0)]), 0);
    assert_eq!(completed_value(&report), Some(int(1)));
}

#[test]
fn conversions_chain_through_the_stack() {
    let reg = sweep_registry();
    // FloatToInt(sqrt(IntToFloat(144) + 25.0)) -> 13
    let ops = with_retn(vec![
        ci(144),
        action(&reg, "IntToFloat", 1),
        cf(25.0),
        n(Opcode::AddFF),
        action(&reg, "sqrt", 1),
        action(&reg, "FloatToInt", 1),
    ]);
    let (report, _) = run_seeded(&reg, ops, 0);
    assert_eq!(completed_value(&report), Some(int(13)));
}

#[test]
fn string_results_feed_string_arguments() {
    let reg = sweep_registry();
    // GetStringLength(InsertString("ac", "b", 1)) -> 3; arguments are pushed
    // last first, so parameter 0 ends on top.
    let ops = with_retn(vec![
        ci(1),
        cs("b"),
        cs("ac"),
        action(&reg, "InsertString", 3),
        action(&reg, "GetStringLength", 1),
    ]);
    let (report, _) = run_seeded(&reg, ops, 0);
    assert_eq!(completed_value(&report), Some(int(3)));
}

#[test]
fn a_converted_zero_no_longer_reaches_a_float_division() {
    let reg = sweep_registry();
    // 1.0 / IntToFloat(2)
    let ops = with_retn(vec![
        cf(1.0),
        ci(2),
        action(&reg, "IntToFloat", 1),
        n(Opcode::DivFF),
    ]);
    let program = program(ops);
    let vm = Vm::new(&reg);

    // The recording stub answers IntToFloat with 0.0, so the division aborts.
    let mut stub = StubHost::new();
    let report = vm.run(&program, &ctx(), &mut stub);
    assert!(matches!(
        report.outcome,
        Outcome::Aborted {
            error: VmError::DivisionByZero { .. }
        }
    ));
    assert!(!stub.calls().iter().any(|c| c.handled));

    // With the world-free handlers installed it is 0.5.
    let b = binding(&reg);
    let mut stub = StubHost::new().with_handlers(&b, SimpleEnv::default());
    let report = vm.run(&program, &ctx(), &mut stub);
    assert_eq!(completed_value(&report), Some(Value::Float(0.5)));
    assert_eq!(stub.calls().len(), 1);
    assert!(stub.calls()[0].handled);
}

#[test]
fn the_stub_still_answers_routines_without_a_handler() {
    let reg = sweep_registry();
    let b = binding(&reg);
    let ops = with_retn(vec![
        action(&reg, "VmUnbound", 0),
        ci(41),
        action(&reg, "IntToString", 1),
        action(&reg, "StringToInt", 1),
        n(Opcode::AddII),
    ]);
    let mut stub = StubHost::new().with_handlers(&b, SimpleEnv::default());
    let report = Vm::new(&reg).run(&program(ops), &ctx(), &mut stub);
    // VmUnbound() -> stub 0, plus StringToInt(IntToString(41)) = 41.
    assert_eq!(completed_value(&report), Some(int(41)));
    let handled: Vec<bool> = stub.calls().iter().map(|c| c.handled).collect();
    assert_eq!(handled, vec![false, true, true]);
}

#[test]
fn a_routine_without_a_handler_aborts_with_the_unbound_error() {
    let reg = sweep_registry();
    let (report, _) = run_seeded(&reg, vec![action(&reg, "VmUnbound", 0)], 0);
    let Outcome::Aborted { error } = &report.outcome else {
        panic!("expected an abort, got {:?}", report.outcome);
    };
    let text = error.to_string();
    assert!(text.contains("unimplemented action"), "{text}");
    assert!(text.contains("VmUnbound"), "{text}");
}

#[test]
fn random_is_reproducible_for_a_seed_and_differs_between_seeds() {
    let reg = sweep_registry();
    let roll = |seed: u64| {
        let ops = with_retn(vec![ci(1000), action(&reg, "Random", 1)]);
        let (report, env) = run_seeded(&reg, ops, seed);
        (completed_value(&report), env.rng)
    };
    assert_eq!(roll(7), roll(7));
    let mut values = std::collections::BTreeSet::new();
    for s in 0..64 {
        let Some(Value::Int(v)) = roll(s).0 else {
            panic!("Random returns an int");
        };
        assert!((0..1000).contains(&v), "Random(1000) = {v}");
        values.insert(v);
    }
    assert!(
        values.len() > 30,
        "64 seeds gave only {} distinct values",
        values.len()
    );
}

#[test]
fn print_string_reaches_the_host_sink_in_order() {
    let reg = sweep_registry();
    let ops = vec![
        cs("one"),
        action(&reg, "PrintString", 1),
        ci(2),
        action(&reg, "PrintInteger", 1),
        cs("three"),
        action(&reg, "PrintString", 1),
    ];
    let (report, env) = run_seeded(&reg, ops, 0);
    assert!(matches!(report.outcome, Outcome::Completed { .. }));
    let texts: Vec<&[u8]> = env.logs.iter().map(|e| e.text.as_bytes()).collect();
    assert_eq!(texts, vec![&b"one"[..], &b"2"[..], &b"three"[..]]);
}

#[test]
fn constructed_structures_are_stored_and_nested() {
    let reg = sweep_registry();
    // GetIsEffectValid(MagicalEffect(EffectVmThing(3, 1.5))); parameter 0
    // ends on top, so the float goes first.
    let ops = with_retn(vec![
        cf(1.5),
        ci(3),
        action(&reg, "EffectVmThing", 2),
        action(&reg, "MagicalEffect", 1),
        action(&reg, "GetIsEffectValid", 1),
    ]);
    let (report, env) = run_seeded(&reg, ops, 0);
    assert_eq!(completed_value(&report), Some(int(1)));
    assert_eq!(env.structs.len(), 2);
}

#[test]
fn a_full_structure_store_aborts_the_script_not_the_host() {
    let reg = sweep_registry();
    let b = binding(&reg);
    let state = SimpleEnv {
        structs: VecStructStore::with_capacity(1),
        ..SimpleEnv::default()
    };
    let mut host = BoundHost::new(&b, state);
    let ops = vec![
        ci(1),
        action(&reg, "TalentSpell", 1),
        ci(2),
        action(&reg, "TalentSpell", 1),
    ];
    let report = Vm::new(&reg).run(&program(ops), &ctx(), &mut host);
    let Outcome::Aborted { error } = &report.outcome else {
        panic!("expected an abort, got {:?}", report.outcome);
    };
    assert!(error.to_string().contains("failed"), "{error}");
    assert_eq!(host.state.structs.len(), 1);
}

/// The cells a value of `ty` occupies on the stack.
fn cells(ty: NssType) -> usize {
    match ty {
        NssType::Void => 0,
        NssType::Vector => 3,
        _ => 1,
    }
}

/// Instructions that push a zero value of `ty`.
fn push_zero(ty: NssType, out: &mut Vec<(Opcode, Operands)>) {
    match ty {
        NssType::Int => out.push(ci(0)),
        NssType::Float => out.push(cf(0.0)),
        NssType::String => out.push(cs("")),
        NssType::Object => out.push((Opcode::ConstO, Operands::Object(1))),
        NssType::Vector => out.extend([cf(0.0), cf(0.0), cf(0.0)]),
        NssType::Effect => out.push(n(Opcode::RsAddEff)),
        NssType::Event => out.push(n(Opcode::RsAddEvt)),
        NssType::Location => out.push(n(Opcode::RsAddLoc)),
        NssType::Talent => out.push(n(Opcode::RsAddTal)),
        other => panic!("cannot push a {other}"),
    }
}

/// Every routine that has a handler runs to completion when called with
/// zero-valued arguments through `ACTION`, and leaves the stack as the
/// compiler expects (the result cells only).
#[test]
fn every_bound_routine_runs_with_zero_arguments() {
    let reg = sweep_registry();
    let b = world_free_binding::<SimpleEnv>(&reg).unwrap();
    assert!(!b.report().has_errors(), "{:?}", b.report());
    let mut called = 0;
    for id in b.bound_ids() {
        let routine = reg.routine(id).unwrap();
        let mut ops = Vec::new();
        for p in routine.params.iter().rev() {
            push_zero(p.ty, &mut ops);
        }
        ops.push((
            Opcode::Action,
            Operands::Action {
                routine: id,
                arg_count: u8::try_from(routine.params.len()).unwrap(),
            },
        ));
        let (report, _) = run_seeded(&reg, ops, u64::from(id));
        assert!(
            matches!(report.outcome, Outcome::Completed { .. }),
            "{}: {:?}",
            routine.name,
            report.outcome
        );
        assert_eq!(
            report.stack.len(),
            cells(routine.ret),
            "{}: result cells",
            routine.name
        );
        called += 1;
    }
    assert!(called > 60, "only {called} routines are bound");
}
