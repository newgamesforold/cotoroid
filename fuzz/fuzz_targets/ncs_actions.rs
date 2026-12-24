// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: scripts that call the world-free engine actions.
//!
//! The fuzz input is turned into a hand-assembled NCS program: a few raw
//! pushes (noise that makes calls mistyped now and then) and calls of the
//! registered world-free routines whose arguments are built from the input
//! bytes according to each routine's prototype (so the handlers are really
//! reached, with arbitrary ints, float bit patterns, byte strings, object
//! ids and structure handles). The registry is synthesised from the handlers
//! themselves, with invented prototypes for the structure constructors; no
//! game content is involved.
//!
//! The run must end without panicking, within its limits, and give the same
//! report and the same host state when repeated. A typed call may abort only
//! because a handler refuses it (`action_failed`: a string that would exceed
//! the limit, a full structure store) or a string limit trips; any other
//! abort kind from a well-typed call is a bug.

#![no_main]

use std::fmt::Write as _;
use std::sync::OnceLock;

use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::actions::{SimpleEnv, handler_signatures, world_free_binder};
use cotoroid_ncs::vm::{BoundHost, Limits, ObjectId, Outcome, Program, ScriptContext, Vm};
use cotoroid_ncs::{ActionRegistry, Binding, NssType};
use libfuzzer_sys::fuzz_target;

const BUDGET: u64 = 20_000;
const MAX_CELLS: usize = 4_096;
const MAX_OPS: usize = 48;

/// Invented prototypes for the structure constructors and accessors, which
/// are registered only for routines the registry declares.
const EXTRA: &str = "\
effect EffectFuzzThing(int nA, float fB, string sC, object oD);\n\
effect MagicalEffect(effect eEffect);\n\
effect EffectLinkEffects(effect eChild, effect eParent);\n\
event EventUserDefined(int nNumber);\n\
talent TalentSpell(int nSpell);\n\
talent TalentFeat(int nFeat);\n\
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

struct Setup {
    registry: ActionRegistry,
    binding: Binding<cotoroid_ncs::vm::ActionHandler<SimpleEnv>>,
    ids: Vec<u16>,
}

fn setup() -> &'static Setup {
    static SETUP: OnceLock<Setup> = OnceLock::new();
    SETUP.get_or_init(|| {
        let empty = ActionRegistry::from_nss_bytes(b"").expect("empty registry");
        let binder = world_free_binder::<SimpleEnv>(&empty).expect("handlers register");
        let mut source = String::from(EXTRA);
        for (name, sig) in handler_signatures(&binder) {
            let _ = write!(source, "{} {}(", sig.ret, name);
            for (i, p) in sig.params.iter().enumerate() {
                if i > 0 {
                    source.push_str(", ");
                }
                let _ = write!(source, "{p} a{i}");
            }
            source.push_str(");\n");
        }
        let registry = ActionRegistry::from_nss_bytes(source.as_bytes()).expect("registry parses");
        let binding = cotoroid_ncs::actions::world_free_binding::<SimpleEnv>(&registry)
            .expect("handlers register");
        assert!(!binding.report().has_errors(), "{:?}", binding.report());
        let ids = binding.bound_ids().collect();
        Setup {
            registry,
            binding,
            ids,
        }
    })
}

/// A cursor over the fuzz input; reads past the end give zeros.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        let b = self.data.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        b
    }

    fn done(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes([self.byte(), self.byte(), self.byte(), self.byte()])
    }

    fn bytes(&mut self, max: usize) -> Vec<u8> {
        let n = usize::from(self.byte()) % (max + 1);
        (0..n).map(|_| self.byte()).collect()
    }
}

type Op = (Opcode, Operands);

fn push(ty: NssType, r: &mut Reader<'_>, out: &mut Vec<Op>) {
    match ty {
        NssType::Int => out.push((Opcode::ConstI, Operands::Int(r.u32() as i32))),
        NssType::Float => out.push((Opcode::ConstF, Operands::Float(r.u32()))),
        NssType::String => out.push((Opcode::ConstS, Operands::Str(r.bytes(40)))),
        NssType::Object => out.push((Opcode::ConstO, Operands::Object(i32::from(r.byte() & 1)))),
        NssType::Vector => {
            for _ in 0..3 {
                out.push((Opcode::ConstF, Operands::Float(r.u32())));
            }
        }
        NssType::Effect => out.push((Opcode::RsAddEff, Operands::None)),
        NssType::Event => out.push((Opcode::RsAddEvt, Operands::None)),
        NssType::Location => out.push((Opcode::RsAddLoc, Operands::None)),
        NssType::Talent => out.push((Opcode::RsAddTal, Operands::None)),
        _ => {}
    }
}

fn cells(ty: NssType) -> i32 {
    match ty {
        NssType::Void => 0,
        NssType::Vector => 3,
        _ => 1,
    }
}

/// The program, and whether it is made of well-typed calls only.
fn build(data: &[u8]) -> (Vec<Op>, bool) {
    let s = setup();
    let mut r = Reader { data, pos: 0 };
    let mut ops: Vec<Op> = Vec::new();
    let mut typed_only = true;
    while !r.done() && ops.len() < MAX_OPS {
        let kind = r.byte();
        if kind < 24 {
            // Noise: a raw push of an arbitrary type, left on the stack.
            typed_only = false;
            let ty = [
                NssType::Int,
                NssType::Float,
                NssType::String,
                NssType::Object,
                NssType::Effect,
                NssType::Location,
            ][usize::from(kind) % 6];
            push(ty, &mut r, &mut ops);
            continue;
        }
        let id = s.ids[usize::from(r.byte()) % s.ids.len()];
        let Some(routine) = s.registry.routine(id) else {
            continue;
        };
        for p in routine.params.iter().rev() {
            push(p.ty, &mut r, &mut ops);
        }
        let Ok(count) = u8::try_from(routine.params.len()) else {
            continue;
        };
        ops.push((
            Opcode::Action,
            Operands::Action {
                routine: id,
                arg_count: count,
            },
        ));
        let drop_cells = cells(routine.ret);
        if drop_cells > 0 {
            ops.push((Opcode::MovSp, Operands::Offset(-4 * drop_cells)));
        }
    }
    (ops, typed_only)
}

fuzz_target!(|data: &[u8]| {
    let s = setup();
    let (ops, typed_only) = build(data);
    let Ok(ncs) = Ncs::assemble(ops) else {
        return;
    };
    let Ok(program) = Program::from_ncs("fuzz", ncs) else {
        return;
    };
    let limits = Limits {
        instruction_budget: BUDGET,
        max_stack_cells: MAX_CELLS,
        max_call_depth: 16,
        max_string_len: 65_536,
        max_string_bytes: 4 << 20,
    };
    let vm = Vm::new(&s.registry).with_limits(limits);
    let ctx = ScriptContext::new(ObjectId(7));
    let seed = u64::from(data.first().copied().unwrap_or(0));

    let mut host = BoundHost::new(&s.binding, SimpleEnv::with_seed(seed));
    let report = vm.run(&program, &ctx, &mut host);
    assert!(report.instructions <= BUDGET);
    assert!(report.peak_stack_cells <= MAX_CELLS);
    if typed_only {
        if let Outcome::Aborted { error } = &report.outcome {
            assert!(
                matches!(error.kind(), "action_failed" | "string_too_long" | "string_budget"),
                "a well-typed call aborted with {error}"
            );
        }
    }

    let mut again = BoundHost::new(&s.binding, SimpleEnv::with_seed(seed));
    assert_eq!(vm.run(&program, &ctx, &mut again), report);
    assert_eq!(again.state.logs, host.state.logs);
    assert_eq!(again.state.rng, host.state.rng);
    assert_eq!(again.state.structs, host.state.structs);
});
