// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared helpers of the compiler tests: the synthetic engine file, compiling, assembling and
//! running scripts on the VM. Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use std::collections::BTreeMap;

use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::nss::NssFile;
use cotoroid_ncs::vm::{ObjectId, Outcome, Program, RunReport, ScriptContext, StubHost, Value, Vm};
use cotoroid_nsc::{CompileError, Options};

pub const ENGINE: &[u8] = include_bytes!("../fixtures/engine.nss");

/// Routine ids of `fixtures/engine.nss` (declaration order).
pub mod rid {
    pub const NOOP: u16 = 0;
    pub const ADD: u16 = 1;
    pub const LATER: u16 = 2;
    pub const ASSIGN: u16 = 3;
    pub const PICK: u16 = 4;
    pub const SELF: u16 = 5;
    pub const NAME: u16 = 6;
    pub const VEC: u16 = 7;
    pub const EFFECT: u16 = 8;
    pub const PLACE: u16 = 9;
    pub const TAKE: u16 = 10;
}

pub fn engine() -> NssFile {
    cotoroid_ncs::nss::parse(ENGINE).expect("synthetic engine file parses")
}

pub fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(ENGINE).expect("synthetic registry")
}

/// Compile `src` with the synthetic engine file and the given includes.
pub fn compile_with(src: &str, includes: &[(&str, &str)]) -> Result<Vec<u8>, CompileError> {
    let mut inc: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (n, t) in includes {
        inc.insert((*n).to_string(), t.as_bytes().to_vec());
    }
    cotoroid_nsc::compile(
        src.as_bytes(),
        &inc,
        &engine(),
        &Options {
            name: "test".into(),
        },
    )
}

pub fn compile(src: &str) -> Result<Vec<u8>, CompileError> {
    compile_with(src, &[])
}

/// Compile and decode into `(opcode, operands)` pairs.
pub fn ops(src: &str) -> Vec<(Opcode, Operands)> {
    let bytes = compile(src).unwrap_or_else(|e| panic!("compile failed: {e}"));
    Ncs::parse(&bytes)
        .expect("output decodes")
        .instructions
        .into_iter()
        .map(|i| (i.opcode, i.operands))
        .collect()
}

/// The bytes an expected listing assembles to.
pub fn assemble(list: Vec<(Opcode, Operands)>) -> Vec<u8> {
    Ncs::assemble(list)
        .expect("listing assembles")
        .to_bytes()
        .expect("listing encodes")
}

pub const CALLER: ObjectId = ObjectId(0x0000_4321);

/// Compile and run on the VM with the stub host (continuations run at once).
pub fn run(src: &str) -> (RunReport, Vec<cotoroid_ncs::vm::FollowedRun>) {
    let bytes = compile(src).unwrap_or_else(|e| panic!("compile failed: {e}"));
    let reg = registry();
    let prog = Program::from_bytes("test", &bytes).expect("program loads");
    let vm = Vm::new(&reg);
    let mut host = StubHost::following(vm, &prog, 4, 64);
    let report = vm.run(&prog, &ScriptContext::new(CALLER), &mut host);
    (report, host.followed().to_vec())
}

/// Run a `StartingConditional` and return its result.
pub fn cond(src: &str) -> i32 {
    let (report, _) = run(src);
    match report.outcome {
        Outcome::Completed {
            return_value: Some(Value::Int(v)),
        } => v,
        other => panic!("unexpected outcome {other:?}"),
    }
}

// ---- instruction shorthands ----

pub fn n(op: Opcode) -> (Opcode, Operands) {
    (op, Operands::None)
}
pub fn ci(v: i32) -> (Opcode, Operands) {
    (Opcode::ConstI, Operands::Int(v))
}
pub fn cf(v: f32) -> (Opcode, Operands) {
    (Opcode::ConstF, Operands::Float(v.to_bits()))
}
pub fn cs(s: &str) -> (Opcode, Operands) {
    (Opcode::ConstS, Operands::Str(s.as_bytes().to_vec()))
}
pub fn co(v: i32) -> (Opcode, Operands) {
    (Opcode::ConstO, Operands::Object(v))
}
pub fn action(routine: u16, arg_count: u8) -> (Opcode, Operands) {
    (Opcode::Action, Operands::Action { routine, arg_count })
}
pub fn sp(op: Opcode, offset: i32, size: u16) -> (Opcode, Operands) {
    (op, Operands::Stack { offset, size })
}
pub fn movsp(offset: i32) -> (Opcode, Operands) {
    (Opcode::MovSp, Operands::Offset(offset))
}
pub fn off(op: Opcode, offset: i32) -> (Opcode, Operands) {
    (op, Operands::Offset(offset))
}
pub fn jmp(op: Opcode, distance: i32) -> (Opcode, Operands) {
    (op, Operands::Jump(distance))
}
pub fn destruct(size: u16, offset: i16, keep: u16) -> (Opcode, Operands) {
    (Opcode::Destruct, Operands::Destruct { size, offset, keep })
}
pub fn store_state(bp: u32, sp: u32) -> (Opcode, Operands) {
    (Opcode::StoreState, Operands::StoreState { bp, sp })
}

// ---- labelled listings ----

/// An item of an expected listing: an instruction, a label, or a jump to a label.
#[derive(Debug, Clone)]
pub enum Item {
    Op(Opcode, Operands),
    Label(&'static str),
    To(Opcode, &'static str),
}

impl From<(Opcode, Operands)> for Item {
    fn from((op, o): (Opcode, Operands)) -> Self {
        Self::Op(op, o)
    }
}

pub fn label(name: &'static str) -> Item {
    Item::Label(name)
}

pub fn to(op: Opcode, name: &'static str) -> Item {
    Item::To(op, name)
}

/// Resolve labels into relative jumps.
pub fn asm(items: Vec<Item>) -> Vec<(Opcode, Operands)> {
    let len = |it: &Item| match it {
        Item::Op(_, o) => 2 + o.encoded_len(),
        Item::To(..) => 6,
        Item::Label(_) => 0,
    };
    let mut at = BTreeMap::new();
    let mut offset = 0usize;
    for it in &items {
        if let Item::Label(l) = it {
            at.insert(*l, offset);
        }
        offset += len(it);
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    for it in &items {
        match it {
            Item::Op(op, o) => out.push((*op, o.clone())),
            Item::To(op, l) => {
                let target = at[l];
                let d =
                    i32::try_from(target).expect("small") - i32::try_from(offset).expect("small");
                out.push((*op, Operands::Jump(d)));
            }
            Item::Label(_) => {}
        }
        offset += len(it);
    }
    out
}

/// Assert that `src` compiles to exactly the listing `items`.
#[track_caller]
pub fn expect(src: &str, items: Vec<Item>) {
    let want = asm(items);
    let got = ops(src);
    assert_eq!(got, want, "listing mismatch");
    assert_eq!(compile(src).expect("compiles"), assemble(want));
}
