// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the VM tests: the synthetic registry and a small
//! assembler front end. Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::vm::{Limits, ObjectId, Program, RunReport, ScriptContext, StubHost, Value, Vm};

/// The synthetic registry (`tests/fixtures/synthetic_vm.nss`).
pub fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(include_bytes!("../fixtures/synthetic_vm.nss"))
        .expect("synthetic VM registry parses")
}

/// Routine ids of the synthetic registry (declaration order).
pub mod rid {
    pub const NOOP: u16 = 0;
    pub const ADD: u16 = 1;
    pub const SCALE: u16 = 2;
    pub const ECHO: u16 = 3;
    pub const PICK: u16 = 4;
    pub const SHIFT: u16 = 5;
    pub const MAKE_EFFECT: u16 = 6;
    pub const MAKE_EVENT: u16 = 7;
    pub const MAKE_LOCATION: u16 = 8;
    pub const MAKE_TALENT: u16 = 9;
    pub const LATER: u16 = 10;
    pub const ASSIGN: u16 = 11;
    pub const DO: u16 = 12;
    pub const TAKE_EFFECT: u16 = 13;
    pub const INVALID_DEFAULT: u16 = 14;
    pub const FLAGS: u16 = 15;
    pub const TAKE_ALL: u16 = 16;
}

/// The caller used by [`ctx`].
pub const CALLER: ObjectId = ObjectId(0x0000_1234);

/// A context whose caller is [`CALLER`].
pub fn ctx() -> ScriptContext {
    ScriptContext::new(CALLER)
}

/// Assemble a program from `(opcode, operands)` pairs.
pub fn program(ops: Vec<(Opcode, Operands)>) -> Program {
    let ncs = Ncs::assemble(ops).expect("assembles");
    Program::from_ncs("synthetic", ncs).expect("encodes")
}

/// Run with the stub host and default limits.
pub fn run(ops: Vec<(Opcode, Operands)>) -> RunReport {
    run_with(ops, Limits::default())
}

/// Run with the stub host and the given limits.
pub fn run_with(ops: Vec<(Opcode, Operands)>, limits: Limits) -> RunReport {
    let reg = registry();
    let prog = program(ops);
    let vm = Vm::new(&reg).with_limits(limits);
    let mut host = StubHost::new();
    vm.run(&prog, &ctx(), &mut host)
}

// ---- instruction shorthands ----------------------------------------------------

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
pub fn stack(op: Opcode, offset: i32, size: u16) -> (Opcode, Operands) {
    (op, Operands::Stack { offset, size })
}
pub fn movsp(offset: i32) -> (Opcode, Operands) {
    (Opcode::MovSp, Operands::Offset(offset))
}
pub fn off(op: Opcode, offset: i32) -> (Opcode, Operands) {
    (op, Operands::Offset(offset))
}
pub fn jump(op: Opcode, distance: i32) -> (Opcode, Operands) {
    (op, Operands::Jump(distance))
}
pub fn size(op: Opcode, bytes: u16) -> (Opcode, Operands) {
    (op, Operands::Size(bytes))
}
pub fn destruct(size: u16, offset: i16, keep: u16) -> (Opcode, Operands) {
    (Opcode::Destruct, Operands::Destruct { size, offset, keep })
}
pub fn store_state(bp: u32, sp: u32) -> (Opcode, Operands) {
    (Opcode::StoreState, Operands::StoreState { bp, sp })
}

// ---- values ----------------------------------------------------------------------

pub fn int(v: i32) -> Value {
    Value::Int(v)
}
pub fn float(v: f32) -> Value {
    Value::Float(v)
}
pub fn string(s: &str) -> Value {
    Value::String(s.into())
}
pub fn object(o: ObjectId) -> Value {
    Value::Object(o)
}

// ---- labels ------------------------------------------------------------------------

/// An item for [`asm`]: an instruction, a label, or a jump to a label.
#[derive(Debug, Clone)]
pub enum Item {
    /// An instruction.
    Op(Opcode, Operands),
    /// A label at the next instruction.
    Label(&'static str),
    /// `JMP`/`JSR`/`JZ`/`JNZ` to a label.
    To(Opcode, &'static str),
}

impl From<(Opcode, Operands)> for Item {
    fn from((op, operands): (Opcode, Operands)) -> Self {
        Self::Op(op, operands)
    }
}

/// A label.
pub fn label(name: &'static str) -> Item {
    Item::Label(name)
}

/// A jump to a label.
pub fn to(op: Opcode, name: &'static str) -> Item {
    Item::To(op, name)
}

/// Resolves labels into jump distances (offsets start at 13, the header
/// length; a jump instruction is 6 bytes).
pub fn asm(items: Vec<Item>) -> Vec<(Opcode, Operands)> {
    use std::collections::BTreeMap;
    let mut labels = BTreeMap::new();
    let mut offset = 13usize;
    for item in &items {
        match item {
            Item::Label(name) => {
                labels.insert(*name, offset);
            }
            Item::Op(_, operands) => offset += 2 + operands.encoded_len(),
            Item::To(..) => offset += 6,
        }
    }
    let mut out = Vec::new();
    let mut offset = 13usize;
    for item in items {
        match item {
            Item::Label(_) => {}
            Item::Op(op, operands) => {
                offset += 2 + operands.encoded_len();
                out.push((op, operands));
            }
            Item::To(op, name) => {
                let target = *labels
                    .get(name)
                    .unwrap_or_else(|| panic!("no label {name}"));
                let distance = i32::try_from(target).expect("offset fits i32")
                    - i32::try_from(offset).expect("offset fits i32");
                out.push((op, Operands::Jump(distance)));
                offset += 6;
            }
        }
    }
    out
}

impl From<&'static str> for Item {
    fn from(name: &'static str) -> Self {
        Self::Label(name)
    }
}
