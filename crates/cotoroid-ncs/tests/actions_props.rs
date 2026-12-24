// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Property tests over the whole world-free handler set, through the VM:
//! scripts made of well-typed calls with arbitrary arguments never panic,
//! abort only when a handler refuses, and are deterministic. The stable
//! counterpart of the `ncs_actions` fuzz target.

mod actions_common;

use actions_common::{binding, cf, ci, cs, ctx, n, synth_source};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::actions::SimpleEnv;
use cotoroid_ncs::vm::{BoundHost, Limits, Outcome, Program, Vm};
use cotoroid_ncs::{ActionRegistry, NssType};
use proptest::prelude::*;

const EXTRA: &str = "\
effect EffectPropThing(int nA, float fB, string sC, object oD);\n\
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
float GetDistanceBetweenLocations2D(location lA, location lB);\n\
";

/// One call: which bound routine, and the numbers its arguments are made of.
#[derive(Debug, Clone)]
struct Call {
    routine: usize,
    ints: Vec<u32>,
    text: Vec<u8>,
}

fn call_strategy() -> impl Strategy<Value = Call> {
    (
        any::<usize>(),
        proptest::collection::vec(any::<u32>(), 12),
        proptest::collection::vec(any::<u8>(), 0..24),
    )
        .prop_map(|(routine, ints, text)| Call {
            routine,
            ints,
            text,
        })
}

fn cells(ty: NssType) -> i32 {
    match ty {
        NssType::Void => 0,
        NssType::Vector => 3,
        _ => 1,
    }
}

fn program_for(reg: &ActionRegistry, ids: &[u16], calls: &[Call]) -> Program {
    let mut ops: Vec<(Opcode, Operands)> = Vec::new();
    for call in calls {
        let id = ids[call.routine % ids.len()];
        let routine = reg.routine(id).unwrap();
        let mut next = 0usize;
        let mut int = || {
            let v = call.ints[next % call.ints.len()];
            next += 1;
            v
        };
        for p in routine.params.iter().rev() {
            match p.ty {
                NssType::Int => ops.push(ci(int() as i32)),
                NssType::Float => ops.push((Opcode::ConstF, Operands::Float(int()))),
                NssType::String => ops.push(cs(&String::from_utf8_lossy(&call.text))),
                NssType::Object => ops.push((Opcode::ConstO, Operands::Object(1))),
                NssType::Vector => {
                    for _ in 0..3 {
                        ops.push(cf(f32::from_bits(int())));
                    }
                }
                NssType::Effect => ops.push(n(Opcode::RsAddEff)),
                NssType::Event => ops.push(n(Opcode::RsAddEvt)),
                NssType::Location => ops.push(n(Opcode::RsAddLoc)),
                NssType::Talent => ops.push(n(Opcode::RsAddTal)),
                other => panic!("cannot push a {other}"),
            }
        }
        ops.push((
            Opcode::Action,
            Operands::Action {
                routine: id,
                arg_count: u8::try_from(routine.params.len()).unwrap(),
            },
        ));
        let drop = cells(routine.ret);
        if drop > 0 {
            ops.push((Opcode::MovSp, Operands::Offset(-4 * drop)));
        }
    }
    Program::from_ncs("synthetic", Ncs::assemble(ops).unwrap()).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn well_typed_calls_never_panic_and_are_deterministic(
        calls in proptest::collection::vec(call_strategy(), 1..24),
        seed in any::<u64>(),
    ) {
        let reg = ActionRegistry::from_nss_bytes(synth_source(EXTRA).as_bytes()).unwrap();
        let b = binding(&reg);
        let ids: Vec<u16> = b.bound_ids().collect();
        prop_assert!(ids.len() > 60);
        let program = program_for(&reg, &ids, &calls);
        let limits = Limits {
            instruction_budget: 50_000,
            ..Limits::default()
        };
        let vm = Vm::new(&reg).with_limits(limits);

        let mut host = BoundHost::new(&b, SimpleEnv::with_seed(seed));
        let report = vm.run(&program, &ctx(), &mut host);
        match &report.outcome {
            Outcome::Completed { .. } => {
                // Every result was dropped again: the stack is empty.
                prop_assert!(report.stack.is_empty(), "{:?}", report.stack);
            }
            Outcome::Aborted { error } => {
                // Only a handler may refuse a well-typed call (an
                // over-long string, a full store), or a VM string limit trip.
                let kind = error.kind();
                prop_assert!(
                    matches!(kind, "action_failed" | "string_too_long" | "string_budget"),
                    "unexpected abort {error}"
                );
            }
            Outcome::BudgetExhausted => prop_assert!(false, "a straight-line script ran out of budget"),
        }

        let mut again = BoundHost::new(&b, SimpleEnv::with_seed(seed));
        prop_assert_eq!(vm.run(&program, &ctx(), &mut again), report);
        prop_assert_eq!(&again.state.logs, &host.state.logs);
        prop_assert_eq!(&again.state.rng, &host.state.rng);
        prop_assert_eq!(&again.state.structs, &host.state.structs);
    }
}
