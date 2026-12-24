// SPDX-License-Identifier: GPL-3.0-or-later

//! The interpreter: [`Vm::run`] and [`Vm::resume`].
//!
//! Semantics are specified in `specs/ncs-vm.md` and decided in ADR-0011.
//! In short: a stack of typed 4-byte cells addressed by byte offsets that
//! must be multiples of 4; a separate return-address stack for `JSR`/`RETN`;
//! a base pointer set by `SAVEBP` to the index of the cell holding the saved
//! base pointer, so `BP - 4` is the topmost global; wrapping 32-bit integer
//! arithmetic with division and modulo by zero (and `i32::MIN / -1`) aborting
//! the script; IEEE single-precision floats with division by zero aborting.
//! Every failure is a [`VmError`]; nothing panics.

use cotoroid_formats::ncs::{Instruction, Opcode, Operands};
use serde::{Deserialize, Serialize};

use crate::nss::{ConstValue, DefaultValue, NssType, Param};
use crate::registry::ActionRegistry;

use super::continuation::{Continuation, ScriptContext};
use super::error::VmError;
use super::host::{ActionCall, Host};
use super::program::Program;
use super::value::{EngineHandle, EngineType, HostValue, ObjectId, ScriptString, Value, Vector};

/// Default [`Limits::instruction_budget`]: the original engine's cap on
/// one script run (the 131,072nd fetch stops it).
pub const DEFAULT_INSTRUCTION_BUDGET: u64 = 131_071;
/// Default [`Limits::max_stack_cells`].
pub const DEFAULT_MAX_STACK_CELLS: usize = 65_536;
/// Default [`Limits::max_call_depth`].
pub const DEFAULT_MAX_CALL_DEPTH: usize = 1_024;
/// Default [`Limits::max_string_len`].
pub const DEFAULT_MAX_STRING_LEN: usize = 65_536;
/// Default [`Limits::max_string_bytes`].
pub const DEFAULT_MAX_STRING_BYTES: u64 = 64 << 20;

/// The distance from `STORE_STATE` to its resume point.
const RESUME_DISTANCE: u32 = 16;

/// Resource limits of one run. Exceeding the instruction budget ends the run
/// with [`Outcome::BudgetExhausted`]; exceeding any other limit aborts it
/// with a [`VmError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Instructions executed before the run stops.
    pub instruction_budget: u64,
    /// Cells on the data stack.
    pub max_stack_cells: usize,
    /// Nested `JSR` calls.
    pub max_call_depth: usize,
    /// Bytes in one string.
    pub max_string_len: usize,
    /// String bytes created in one run (`CONSTS`, `ADDSS` results and
    /// strings returned by the host), so memory stays bounded.
    pub max_string_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            instruction_budget: DEFAULT_INSTRUCTION_BUDGET,
            max_stack_cells: DEFAULT_MAX_STACK_CELLS,
            max_call_depth: DEFAULT_MAX_CALL_DEPTH,
            max_string_len: DEFAULT_MAX_STRING_LEN,
            max_string_bytes: DEFAULT_MAX_STRING_BYTES,
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// `RETN` with an empty call stack, or execution ran past the last
    /// instruction. The return value is the top cell, if any (the `int` of a
    /// `StartingConditional` script).
    Completed {
        /// The top cell at completion.
        return_value: Option<Value>,
    },
    /// The script failed. The run's effects on the host up to the failing
    /// instruction stand; the VM state is discarded.
    Aborted {
        /// Why.
        error: VmError,
    },
    /// The instruction budget ran out.
    BudgetExhausted,
}

impl Outcome {
    /// `completed`, `budget_exhausted`, or the error's kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Completed { .. } => "completed",
            Self::Aborted { error } => error.kind(),
            Self::BudgetExhausted => "budget_exhausted",
        }
    }
}

/// One executed instruction, for `--trace`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceStep {
    /// Offset of the instruction.
    pub offset: u32,
    /// The instruction.
    pub opcode: Opcode,
}

/// The result of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// How it ended.
    pub outcome: Outcome,
    /// Instructions executed (including the failing one).
    pub instructions: u64,
    /// Largest stack depth in cells.
    pub peak_stack_cells: usize,
    /// Deepest `JSR` nesting.
    pub peak_call_depth: usize,
    /// The data stack when the run ended, bottom to top.
    pub stack: Vec<Value>,
    /// A `STORE_STATE` that no `ACTION` consumed.
    pub pending_state: Option<Continuation>,
    /// Executed instructions in order, when tracing is on.
    pub trace: Vec<TraceStep>,
}

/// The NCS virtual machine: a registry (for routine prototypes) and limits.
/// It holds no run state, so one `Vm` can run any number of scripts.
#[derive(Debug, Clone, Copy)]
pub struct Vm<'r> {
    registry: &'r ActionRegistry,
    limits: Limits,
    trace: bool,
    strict_arguments: bool,
}

impl<'r> Vm<'r> {
    /// A VM with default limits.
    #[must_use]
    pub fn new(registry: &'r ActionRegistry) -> Self {
        Self {
            registry,
            limits: Limits::default(),
            trace: false,
            strict_arguments: false,
        }
    }

    /// The same VM with other limits.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The same VM recording every executed instruction in
    /// [`RunReport::trace`].
    #[must_use]
    pub const fn with_trace(mut self, trace: bool) -> Self {
        self.trace = trace;
        self
    }

    /// The same VM refusing an `ACTION` whose argument count lies outside
    /// the prototype's range ([`VmError::ArgumentCount`]) instead of filling
    /// or popping the difference. For content-invariant checks.
    #[must_use]
    pub const fn with_strict_arguments(mut self, strict: bool) -> Self {
        self.strict_arguments = strict;
        self
    }

    /// The limits in force.
    #[must_use]
    pub const fn limits(&self) -> &Limits {
        &self.limits
    }

    /// The registry.
    #[must_use]
    pub const fn registry(&self) -> &'r ActionRegistry {
        self.registry
    }

    /// Run `program` from its first instruction.
    pub fn run<H: Host + ?Sized>(
        &self,
        program: &Program,
        ctx: &ScriptContext,
        host: &mut H,
    ) -> RunReport {
        Machine::new(self, program, ctx, host).execute(0)
    }

    /// Run a continuation captured by `STORE_STATE`: rebuild its stack
    /// (globals, base pointer, locals) and execute from its resume offset.
    /// `ctx` is the context to run in (normally `cont.context`; a scheduler
    /// replaces the caller for `AssignCommand`).
    pub fn resume<H: Host + ?Sized>(
        &self,
        program: &Program,
        cont: &Continuation,
        ctx: &ScriptContext,
        host: &mut H,
    ) -> RunReport {
        let mut m = Machine::new(self, program, ctx, host);
        if program.script().digest != cont.script.digest {
            return m.finish(Outcome::Aborted {
                error: VmError::WrongScript {
                    expected: cont.script.digest,
                    found: program.script().digest,
                },
            });
        }
        let Some(pc) = program.index_at(cont.resume_offset) else {
            return m.finish(Outcome::Aborted {
                error: VmError::BadJump {
                    at: cont.resume_offset,
                    target: i64::from(cont.resume_offset),
                },
            });
        };
        let cells = cont.globals.len().saturating_add(cont.locals.len());
        if cells > self.limits.max_stack_cells {
            return m.finish(Outcome::Aborted {
                error: VmError::StackOverflow {
                    at: cont.resume_offset,
                    limit: self.limits.max_stack_cells,
                },
            });
        }
        m.stack.extend(cont.globals.iter().cloned());
        m.bp = m.stack.len();
        m.stack.extend(cont.locals.iter().cloned());
        m.peak_cells = m.stack.len();
        m.execute(pc)
    }
}

/// Where execution goes after an instruction.
enum Next {
    Goto(usize),
    Halt,
}

/// The state of one run.
struct Machine<'a, 'r, H: ?Sized> {
    vm: &'a Vm<'r>,
    program: &'a Program,
    ctx: &'a ScriptContext,
    host: &'a mut H,
    stack: Vec<Value>,
    /// Index of the cell holding the saved base pointer; `bp - 1` is the
    /// topmost global.
    bp: usize,
    /// Return addresses (instruction indexes).
    calls: Vec<usize>,
    /// The state saved by the last `STORE_STATE`, until an `ACTION` takes it.
    stored: Option<Continuation>,
    executed: u64,
    string_bytes: u64,
    peak_cells: usize,
    peak_depth: usize,
    trace: Vec<TraceStep>,
    /// The instruction being executed.
    at: u32,
    op: Opcode,
}

impl<'a, 'r, H: Host + ?Sized> Machine<'a, 'r, H> {
    fn new(vm: &'a Vm<'r>, program: &'a Program, ctx: &'a ScriptContext, host: &'a mut H) -> Self {
        Self {
            vm,
            program,
            ctx,
            host,
            stack: Vec::new(),
            bp: 0,
            calls: Vec::new(),
            stored: None,
            executed: 0,
            string_bytes: 0,
            peak_cells: 0,
            peak_depth: 0,
            trace: Vec::new(),
            at: 0,
            op: Opcode::Nop,
        }
    }

    fn finish(self, outcome: Outcome) -> RunReport {
        RunReport {
            outcome,
            instructions: self.executed,
            peak_stack_cells: self.peak_cells,
            peak_call_depth: self.peak_depth,
            stack: self.stack,
            pending_state: self.stored,
            trace: self.trace,
        }
    }

    fn execute(mut self, start: usize) -> RunReport {
        let program = self.program;
        let mut pc = start;
        let outcome = loop {
            let Some(ins) = program.instructions().get(pc) else {
                break Outcome::Completed {
                    return_value: self.stack.last().cloned(),
                };
            };
            if self.executed >= self.vm.limits.instruction_budget {
                break Outcome::BudgetExhausted;
            }
            self.executed += 1;
            self.at = ins.offset;
            self.op = ins.opcode;
            if self.vm.trace {
                self.trace.push(TraceStep {
                    offset: ins.offset,
                    opcode: ins.opcode,
                });
            }
            match self.step(ins, pc) {
                Ok(Next::Goto(next)) => pc = next,
                Ok(Next::Halt) => {
                    break Outcome::Completed {
                        return_value: self.stack.last().cloned(),
                    };
                }
                Err(error) => break Outcome::Aborted { error },
            }
        };
        self.finish(outcome)
    }

    // ---- errors -------------------------------------------------------------

    const fn underflow(&self) -> VmError {
        VmError::StackUnderflow {
            at: self.at,
            opcode: self.op,
        }
    }

    const fn misaligned(&self, value: i64) -> VmError {
        VmError::Misaligned {
            at: self.at,
            opcode: self.op,
            value,
        }
    }

    const fn bad_access(&self, offset: i64, size: i64) -> VmError {
        VmError::BadStackAccess {
            at: self.at,
            opcode: self.op,
            offset,
            size,
        }
    }

    const fn mismatch(&self, expected: NssType, found: NssType) -> VmError {
        VmError::TypeMismatch {
            at: self.at,
            opcode: self.op,
            expected,
            found,
        }
    }

    const fn div_zero(&self) -> VmError {
        VmError::DivisionByZero {
            at: self.at,
            opcode: self.op,
        }
    }

    // ---- stack primitives ---------------------------------------------------

    fn push(&mut self, v: Value) -> Result<(), VmError> {
        if self.stack.len() >= self.vm.limits.max_stack_cells {
            return Err(VmError::StackOverflow {
                at: self.at,
                limit: self.vm.limits.max_stack_cells,
            });
        }
        self.stack.push(v);
        self.peak_cells = self.peak_cells.max(self.stack.len());
        Ok(())
    }

    fn ensure_room(&self, cells: usize) -> Result<(), VmError> {
        if self.stack.len().saturating_add(cells) > self.vm.limits.max_stack_cells {
            return Err(VmError::StackOverflow {
                at: self.at,
                limit: self.vm.limits.max_stack_cells,
            });
        }
        Ok(())
    }

    fn pop(&mut self) -> Result<Value, VmError> {
        self.stack.pop().ok_or_else(|| self.underflow())
    }

    fn pop_int(&mut self) -> Result<i32, VmError> {
        match self.pop()? {
            Value::Int(i) => Ok(i),
            other => Err(self.mismatch(NssType::Int, other.ty())),
        }
    }

    fn pop_float(&mut self) -> Result<f32, VmError> {
        match self.pop()? {
            Value::Float(f) => Ok(f),
            other => Err(self.mismatch(NssType::Float, other.ty())),
        }
    }

    fn pop_string(&mut self) -> Result<ScriptString, VmError> {
        match self.pop()? {
            Value::String(s) => Ok(s),
            other => Err(self.mismatch(NssType::String, other.ty())),
        }
    }

    fn pop_object(&mut self) -> Result<ObjectId, VmError> {
        match self.pop()? {
            Value::Object(o) => Ok(o),
            other => Err(self.mismatch(NssType::Object, other.ty())),
        }
    }

    fn pop_engine(&mut self, want: EngineType) -> Result<EngineHandle, VmError> {
        match self.pop()? {
            Value::Engine(t, h) if t == want => Ok(h),
            other => Err(self.mismatch(want.nss_type(), other.ty())),
        }
    }

    /// Pops a vector: z is on top, x deepest.
    fn pop_vector(&mut self) -> Result<Vector, VmError> {
        let z = self.pop_float()?;
        let y = self.pop_float()?;
        let x = self.pop_float()?;
        Ok(Vector::new(x, y, z))
    }

    fn push_vector(&mut self, v: Vector) -> Result<(), VmError> {
        self.ensure_room(3)?;
        self.push(Value::Float(v.x))?;
        self.push(Value::Float(v.y))?;
        self.push(Value::Float(v.z))
    }

    fn push_bool(&mut self, b: bool) -> Result<(), VmError> {
        self.push(Value::Int(i32::from(b)))
    }

    /// A byte size or count operand as a number of cells.
    fn cells(&self, bytes: i64) -> Result<usize, VmError> {
        if bytes % 4 != 0 {
            return Err(self.misaligned(bytes));
        }
        usize::try_from(bytes / 4).map_err(|_| self.bad_access(bytes, bytes))
    }

    /// Index of the first of `size` cells at byte `offset` relative to the
    /// top of the stack (`offset` is negative: `-4` is the top cell).
    fn sp_index(&self, offset: i32, size: usize) -> Result<usize, VmError> {
        let off = i64::from(offset);
        let bytes = i64::try_from(size).unwrap_or(i64::MAX).saturating_mul(4);
        if off % 4 != 0 {
            return Err(self.misaligned(off));
        }
        let back = usize::try_from(-off / 4).map_err(|_| self.bad_access(off, bytes))?;
        if back == 0 || back > self.stack.len() || size > back {
            return Err(self.bad_access(off, bytes));
        }
        Ok(self.stack.len() - back)
    }

    /// Index of the first of `size` cells at byte `offset` relative to the
    /// base pointer (`offset` is negative: `-4` is the topmost global).
    fn bp_index(&self, offset: i32, size: usize) -> Result<usize, VmError> {
        let off = i64::from(offset);
        let bytes = i64::try_from(size).unwrap_or(i64::MAX).saturating_mul(4);
        if off % 4 != 0 {
            return Err(self.misaligned(off));
        }
        let back = usize::try_from(-off / 4).map_err(|_| self.bad_access(off, bytes))?;
        if back == 0 || back > self.bp {
            return Err(self.bad_access(off, bytes));
        }
        let idx = self.bp - back;
        if idx.saturating_add(size) > self.stack.len() {
            return Err(self.bad_access(off, bytes));
        }
        Ok(idx)
    }

    /// Copies the top `n` cells over the `n` cells starting at `dst`.
    fn copy_down(&mut self, dst: usize, n: usize) -> Result<(), VmError> {
        let len = self.stack.len();
        if n > len {
            return Err(self.underflow());
        }
        let src: Vec<Value> = self.stack.get(len - n..).unwrap_or_default().to_vec();
        let Some(target) = self.stack.get_mut(dst..dst.saturating_add(n)) else {
            return Err(self.underflow());
        };
        for (d, s) in target.iter_mut().zip(src) {
            *d = s;
        }
        Ok(())
    }

    /// Pushes copies of the `n` cells starting at `src`.
    fn copy_top(&mut self, src: usize, n: usize) -> Result<(), VmError> {
        self.ensure_room(n)?;
        let Some(cells) = self.stack.get(src..src.saturating_add(n)) else {
            return Err(self.underflow());
        };
        let cells = cells.to_vec();
        self.stack.extend(cells);
        self.peak_cells = self.peak_cells.max(self.stack.len());
        Ok(())
    }

    /// Accounts for a string of `len` bytes created by the run.
    fn charge_string(&mut self, len: usize) -> Result<(), VmError> {
        let limits = &self.vm.limits;
        if len > limits.max_string_len {
            return Err(VmError::StringTooLong {
                at: self.at,
                len,
                limit: limits.max_string_len,
            });
        }
        self.string_bytes = self
            .string_bytes
            .saturating_add(u64::try_from(len).unwrap_or(u64::MAX));
        if self.string_bytes > limits.max_string_bytes {
            return Err(VmError::StringBudget {
                at: self.at,
                limit: limits.max_string_bytes,
            });
        }
        Ok(())
    }

    fn jump_target(&self, ins: &Instruction) -> Result<usize, VmError> {
        let target = ins.jump_target().unwrap_or(-1);
        u32::try_from(target)
            .ok()
            .and_then(|t| self.program.index_at(t))
            .ok_or(VmError::BadJump {
                at: self.at,
                target,
            })
    }

    // ---- the instruction set -------------------------------------------------

    #[allow(clippy::too_many_lines)]
    fn step(&mut self, ins: &Instruction, pc: usize) -> Result<Next, VmError> {
        let next = Next::Goto(pc + 1);
        match (ins.opcode, &ins.operands) {
            (Opcode::CpDownSp, &Operands::Stack { offset, size }) => {
                let n = self.cells(i64::from(size))?;
                if n > self.stack.len() {
                    return Err(self.underflow());
                }
                let dst = self.sp_index(offset, n)?;
                self.copy_down(dst, n)?;
            }
            (Opcode::CpTopSp, &Operands::Stack { offset, size }) => {
                let n = self.cells(i64::from(size))?;
                let src = self.sp_index(offset, n)?;
                self.copy_top(src, n)?;
            }
            (Opcode::CpDownBp, &Operands::Stack { offset, size }) => {
                let n = self.cells(i64::from(size))?;
                if n > self.stack.len() {
                    return Err(self.underflow());
                }
                let dst = self.bp_index(offset, n)?;
                self.copy_down(dst, n)?;
            }
            (Opcode::CpTopBp, &Operands::Stack { offset, size }) => {
                let n = self.cells(i64::from(size))?;
                let src = self.bp_index(offset, n)?;
                self.copy_top(src, n)?;
            }
            (
                op @ (Opcode::RsAddI
                | Opcode::RsAddF
                | Opcode::RsAddS
                | Opcode::RsAddO
                | Opcode::RsAddEff
                | Opcode::RsAddEvt
                | Opcode::RsAddLoc
                | Opcode::RsAddTal),
                Operands::None,
            ) => {
                let ty = match op {
                    Opcode::RsAddI => NssType::Int,
                    Opcode::RsAddF => NssType::Float,
                    Opcode::RsAddS => NssType::String,
                    Opcode::RsAddO => NssType::Object,
                    Opcode::RsAddEff => NssType::Effect,
                    Opcode::RsAddEvt => NssType::Event,
                    Opcode::RsAddLoc => NssType::Location,
                    _ => NssType::Talent,
                };
                let v = Value::default_of(ty).unwrap_or(Value::Int(0));
                self.push(v)?;
            }
            (Opcode::ConstI, &Operands::Int(v)) => self.push(Value::Int(v))?,
            (Opcode::ConstF, &Operands::Float(bits)) => {
                self.push(Value::Float(f32::from_bits(bits)))?
            }
            (Opcode::ConstS, Operands::Str(bytes)) => {
                self.charge_string(bytes.len())?;
                self.push(Value::String(ScriptString::new(bytes)))?;
            }
            (Opcode::ConstO, &Operands::Object(v)) => {
                let o = self.object_constant(v)?;
                self.push(Value::Object(o))?;
            }
            (Opcode::Action, &Operands::Action { routine, arg_count }) => {
                self.action(routine, arg_count)?;
            }
            (Opcode::LogAndII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push_bool(l != 0 && r != 0)?;
            }
            (Opcode::LogOrII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push_bool(l != 0 || r != 0)?;
            }
            (Opcode::IncOrII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push(Value::Int(l | r))?;
            }
            (Opcode::ExcOrII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push(Value::Int(l ^ r))?;
            }
            (Opcode::BoolAndII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push(Value::Int(l & r))?;
            }
            (op @ (Opcode::EqualTT | Opcode::NEqualTT), &Operands::Size(size)) => {
                let n = self.cells(i64::from(size))?;
                let len = self.stack.len();
                if n.saturating_mul(2) > len {
                    return Err(self.underflow());
                }
                let right = self.stack.split_off(len - n);
                let left = self.stack.split_off(len - 2 * n);
                let mut equal = true;
                for (a, b) in left.iter().zip(&right) {
                    if !self.cells_equal(a, b)? {
                        equal = false;
                    }
                }
                self.push_bool(if op == Opcode::EqualTT { equal } else { !equal })?;
            }
            (
                op @ (Opcode::EqualII
                | Opcode::EqualFF
                | Opcode::EqualOO
                | Opcode::EqualSS
                | Opcode::EqualEffEff
                | Opcode::EqualEvtEvt
                | Opcode::EqualLocLoc
                | Opcode::EqualTalTal),
                Operands::None,
            ) => {
                let eq = self.pop_equal(op)?;
                self.push_bool(eq)?;
            }
            (
                op @ (Opcode::NEqualII
                | Opcode::NEqualFF
                | Opcode::NEqualOO
                | Opcode::NEqualSS
                | Opcode::NEqualEffEff
                | Opcode::NEqualEvtEvt
                | Opcode::NEqualLocLoc
                | Opcode::NEqualTalTal),
                Operands::None,
            ) => {
                let ne = self.pop_not_equal(op)?;
                self.push_bool(ne)?;
            }
            (
                op @ (Opcode::GeqII | Opcode::GtII | Opcode::LtII | Opcode::LeqII),
                Operands::None,
            ) => {
                let (l, r) = self.pop_ints()?;
                let b = match op {
                    Opcode::GeqII => l >= r,
                    Opcode::GtII => l > r,
                    Opcode::LtII => l < r,
                    _ => l <= r,
                };
                self.push_bool(b)?;
            }
            (
                op @ (Opcode::GeqFF | Opcode::GtFF | Opcode::LtFF | Opcode::LeqFF),
                Operands::None,
            ) => {
                let (l, r) = self.pop_floats()?;
                let b = match op {
                    Opcode::GeqFF => l >= r,
                    Opcode::GtFF => l > r,
                    Opcode::LtFF => l < r,
                    _ => l <= r,
                };
                self.push_bool(b)?;
            }
            (Opcode::ShLeftII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push(Value::Int(shift_left(l, r)))?;
            }
            (Opcode::ShRightII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push(Value::Int(shift_right(l, r)))?;
            }
            (Opcode::UShRightII, Operands::None) => {
                let (l, r) = self.pop_ints()?;
                self.push(Value::Int(unsigned_shift_right(l, r)))?;
            }
            (
                op @ (Opcode::AddII
                | Opcode::AddFF
                | Opcode::AddSS
                | Opcode::AddIF
                | Opcode::AddFI
                | Opcode::AddVV
                | Opcode::SubII
                | Opcode::SubFF
                | Opcode::SubIF
                | Opcode::SubFI
                | Opcode::SubVV
                | Opcode::MulII
                | Opcode::MulFF
                | Opcode::MulIF
                | Opcode::MulFI
                | Opcode::MulVF
                | Opcode::MulFV
                | Opcode::DivII
                | Opcode::DivFF
                | Opcode::DivIF
                | Opcode::DivFI
                | Opcode::DivVF
                | Opcode::DivFV
                | Opcode::ModII),
                Operands::None,
            ) => self.arithmetic(op)?,
            (Opcode::NegI, Operands::None) => {
                let v = self.pop_int()?;
                self.push(Value::Int(v.wrapping_neg()))?;
            }
            (Opcode::NegF, Operands::None) => {
                let v = self.pop_float()?;
                self.push(Value::Float(-v))?;
            }
            (Opcode::CompI, Operands::None) => {
                let v = self.pop_int()?;
                self.push(Value::Int(!v))?;
            }
            (Opcode::NotI, Operands::None) => {
                let v = self.pop_int()?;
                self.push_bool(v == 0)?;
            }
            (Opcode::MovSp, &Operands::Offset(offset)) => {
                let off = i64::from(offset);
                if off % 4 != 0 {
                    return Err(self.misaligned(off));
                }
                if off > 0 {
                    return Err(self.bad_access(off, 0));
                }
                let n = usize::try_from(-off / 4).map_err(|_| self.bad_access(off, 0))?;
                if n > self.stack.len() {
                    return Err(self.underflow());
                }
                self.stack.truncate(self.stack.len() - n);
            }
            (Opcode::Jmp, Operands::Jump(_)) => return Ok(Next::Goto(self.jump_target(ins)?)),
            (Opcode::Jz, Operands::Jump(_)) => {
                if self.pop_int()? == 0 {
                    return Ok(Next::Goto(self.jump_target(ins)?));
                }
            }
            (Opcode::Jnz, Operands::Jump(_)) => {
                if self.pop_int()? != 0 {
                    return Ok(Next::Goto(self.jump_target(ins)?));
                }
            }
            (Opcode::Jsr, Operands::Jump(_)) => {
                let target = self.jump_target(ins)?;
                if self.calls.len() >= self.vm.limits.max_call_depth {
                    return Err(VmError::CallDepth {
                        at: self.at,
                        limit: self.vm.limits.max_call_depth,
                    });
                }
                self.calls.push(pc + 1);
                self.peak_depth = self.peak_depth.max(self.calls.len());
                return Ok(Next::Goto(target));
            }
            (Opcode::Retn, Operands::None) => {
                return Ok(self.calls.pop().map_or(Next::Halt, Next::Goto));
            }
            (Opcode::Destruct, &Operands::Destruct { size, offset, keep }) => {
                let n = self.cells(i64::from(size))?;
                let o = self.cells(i64::from(offset))?;
                let k = self.cells(i64::from(keep))?;
                if o.saturating_add(k) > n {
                    return Err(self.bad_access(i64::from(offset), i64::from(keep)));
                }
                let len = self.stack.len();
                if n > len {
                    return Err(self.underflow());
                }
                let start = len - n;
                let kept: Vec<Value> = self
                    .stack
                    .get(start + o..start + o + k)
                    .unwrap_or_default()
                    .to_vec();
                self.stack.truncate(start);
                self.stack.extend(kept);
            }
            (op @ (Opcode::DecISp | Opcode::IncISp), &Operands::Offset(offset)) => {
                let idx = self.sp_index(offset, 1)?;
                self.bump(idx, op == Opcode::IncISp)?;
            }
            (op @ (Opcode::DecIBp | Opcode::IncIBp), &Operands::Offset(offset)) => {
                let idx = self.bp_index(offset, 1)?;
                self.bump(idx, op == Opcode::IncIBp)?;
            }
            (Opcode::SaveBp, Operands::None) => {
                let saved = self
                    .bp
                    .checked_mul(4)
                    .and_then(|b| i32::try_from(b).ok())
                    .ok_or(VmError::StackOverflow {
                        at: self.at,
                        limit: self.vm.limits.max_stack_cells,
                    })?;
                let new_bp = self.stack.len();
                self.push(Value::Int(saved))?;
                self.bp = new_bp;
            }
            (Opcode::RestoreBp, Operands::None) => {
                // Both reference engines pop the cell and take it as the base
                // pointer without a check. A shipped script can leave one cell
                // too many (or too few) on a branch it never meant to take and
                // reaches this instruction with another value on top; its work
                // is done by then (what follows is the global epilogue), so a
                // value that is no base pointer sets `BP` to 0 instead of
                // ending the run (ADR-0011 amendment 1). A well-formed program
                // pops the cell `SAVEBP` pushed and is unchanged.
                let v = self.pop_int()?;
                self.bp = usize::try_from(v)
                    .ok()
                    .filter(|bytes| bytes % 4 == 0)
                    .map(|bytes| bytes / 4)
                    .filter(|cells| *cells <= self.stack.len())
                    .unwrap_or(0);
            }
            (Opcode::StoreState, &Operands::StoreState { bp, sp }) => {
                self.store_state(bp, sp)?;
            }
            (Opcode::Nop, Operands::None) => {}
            // `Ncs::assemble` and the decoder only build matching pairs; an
            // instruction built by hand with the wrong operand shape is
            // reported, not trusted.
            (opcode, _) => {
                return Err(VmError::MalformedInstruction {
                    at: self.at,
                    opcode,
                });
            }
        }
        Ok(next)
    }

    fn bump(&mut self, idx: usize, up: bool) -> Result<(), VmError> {
        let (at, op) = (self.at, self.op);
        let cell = self
            .stack
            .get_mut(idx)
            .ok_or(VmError::StackUnderflow { at, opcode: op })?;
        match cell {
            Value::Int(i) => {
                *i = if up {
                    i.wrapping_add(1)
                } else {
                    i.wrapping_sub(1)
                };
                Ok(())
            }
            other => Err(VmError::TypeMismatch {
                at,
                opcode: op,
                expected: NssType::Int,
                found: other.ty(),
            }),
        }
    }

    /// `CONSTO`: 0 is `OBJECT_SELF`; 1, -1 and `0x7F000000` spell
    /// `OBJECT_INVALID`.
    fn object_constant(&self, v: i32) -> Result<ObjectId, VmError> {
        match v {
            0 => Ok(self.ctx.caller),
            1 | -1 | 0x7F00_0000 => Ok(ObjectId::INVALID),
            other => Err(VmError::BadObjectConstant {
                at: self.at,
                value: other,
            }),
        }
    }

    /// Pops `(left, right)` ints; right was on top.
    fn pop_ints(&mut self) -> Result<(i32, i32), VmError> {
        let r = self.pop_int()?;
        let l = self.pop_int()?;
        Ok((l, r))
    }

    /// Pops `(left, right)` floats; right was on top.
    fn pop_floats(&mut self) -> Result<(f32, f32), VmError> {
        let r = self.pop_float()?;
        let l = self.pop_float()?;
        Ok((l, r))
    }

    fn pop_equal(&mut self, op: Opcode) -> Result<bool, VmError> {
        Ok(match op {
            Opcode::EqualII => {
                let (l, r) = self.pop_ints()?;
                l == r
            }
            Opcode::EqualFF => {
                let (l, r) = self.pop_floats()?;
                l == r
            }
            Opcode::EqualOO => {
                let r = self.pop_object()?;
                let l = self.pop_object()?;
                l == r
            }
            // ASCII case is ignored (`specs/ncs-vm.md`): the content
            // compares tags in both spellings of the same template.
            Opcode::EqualSS => {
                let r = self.pop_string()?;
                let l = self.pop_string()?;
                l.as_bytes().eq_ignore_ascii_case(r.as_bytes())
            }
            Opcode::EqualEffEff => self.pop_engines_equal(EngineType::Effect)?,
            Opcode::EqualEvtEvt => self.pop_engines_equal(EngineType::Event)?,
            Opcode::EqualLocLoc => self.pop_engines_equal(EngineType::Location)?,
            _ => self.pop_engines_equal(EngineType::Talent)?,
        })
    }

    fn pop_not_equal(&mut self, op: Opcode) -> Result<bool, VmError> {
        Ok(match op {
            Opcode::NEqualII => {
                let (l, r) = self.pop_ints()?;
                l != r
            }
            // IEEE: NaN != NaN.
            Opcode::NEqualFF => {
                let (l, r) = self.pop_floats()?;
                l != r
            }
            Opcode::NEqualOO => {
                let r = self.pop_object()?;
                let l = self.pop_object()?;
                l != r
            }
            Opcode::NEqualSS => {
                let r = self.pop_string()?;
                let l = self.pop_string()?;
                !l.as_bytes().eq_ignore_ascii_case(r.as_bytes())
            }
            Opcode::NEqualEffEff => !self.pop_engines_equal(EngineType::Effect)?,
            Opcode::NEqualEvtEvt => !self.pop_engines_equal(EngineType::Event)?,
            Opcode::NEqualLocLoc => !self.pop_engines_equal(EngineType::Location)?,
            _ => !self.pop_engines_equal(EngineType::Talent)?,
        })
    }

    fn pop_engines_equal(&mut self, ty: EngineType) -> Result<bool, VmError> {
        let r = self.pop_engine(ty)?;
        let l = self.pop_engine(ty)?;
        Ok(self.host.engine_equal(ty, l, r))
    }

    /// Cell equality inside `EQUALTT`/`NEQUALTT`: IEEE for floats, bytes for
    /// strings, the host for engine structures.
    fn cells_equal(&mut self, a: &Value, b: &Value) -> Result<bool, VmError> {
        Ok(match (a, b) {
            (Value::Int(x), Value::Int(y)) => x == y,
            (Value::Float(x), Value::Float(y)) => x == y,
            (Value::String(x), Value::String(y)) => x == y,
            (Value::Object(x), Value::Object(y)) => x == y,
            (Value::Engine(t, x), Value::Engine(u, y)) if t == u => {
                self.host.engine_equal(*t, *x, *y)
            }
            _ => return Err(self.mismatch(a.ty(), b.ty())),
        })
    }

    #[allow(clippy::too_many_lines)]
    fn arithmetic(&mut self, op: Opcode) -> Result<(), VmError> {
        match op {
            Opcode::AddII | Opcode::SubII | Opcode::MulII | Opcode::DivII | Opcode::ModII => {
                let (l, r) = self.pop_ints()?;
                let v = match op {
                    Opcode::AddII => l.wrapping_add(r),
                    Opcode::SubII => l.wrapping_sub(r),
                    Opcode::MulII => l.wrapping_mul(r),
                    _ => {
                        if r == 0 {
                            return Err(self.div_zero());
                        }
                        let q = if op == Opcode::DivII {
                            l.checked_div(r)
                        } else {
                            l.checked_rem(r)
                        };
                        q.ok_or(VmError::IntegerOverflow {
                            at: self.at,
                            opcode: op,
                        })?
                    }
                };
                self.push(Value::Int(v))
            }
            Opcode::AddFF | Opcode::SubFF | Opcode::MulFF | Opcode::DivFF => {
                let (l, r) = self.pop_floats()?;
                let v = self.float_op(op, l, r)?;
                self.push(Value::Float(v))
            }
            Opcode::AddIF | Opcode::SubIF | Opcode::MulIF | Opcode::DivIF => {
                let r = self.pop_float()?;
                let l = self.pop_int()?;
                #[allow(clippy::cast_precision_loss)]
                let v = self.float_op(op, l as f32, r)?;
                self.push(Value::Float(v))
            }
            Opcode::AddFI | Opcode::SubFI | Opcode::MulFI | Opcode::DivFI => {
                let r = self.pop_int()?;
                let l = self.pop_float()?;
                #[allow(clippy::cast_precision_loss)]
                let v = self.float_op(op, l, r as f32)?;
                self.push(Value::Float(v))
            }
            Opcode::AddSS => {
                let r = self.pop_string()?;
                let l = self.pop_string()?;
                let len = l.len().saturating_add(r.len());
                self.charge_string(len)?;
                let mut joined = Vec::with_capacity(len);
                joined.extend_from_slice(l.as_bytes());
                joined.extend_from_slice(r.as_bytes());
                self.push(Value::String(ScriptString::from(joined)))
            }
            Opcode::AddVV | Opcode::SubVV => {
                let r = self.pop_vector()?;
                let l = self.pop_vector()?;
                let v = if op == Opcode::AddVV {
                    Vector::new(l.x + r.x, l.y + r.y, l.z + r.z)
                } else {
                    Vector::new(l.x - r.x, l.y - r.y, l.z - r.z)
                };
                self.push_vector(v)
            }
            Opcode::MulVF | Opcode::DivVF => {
                let r = self.pop_float()?;
                let l = self.pop_vector()?;
                let v = if op == Opcode::MulVF {
                    Vector::new(l.x * r, l.y * r, l.z * r)
                } else {
                    if r == 0.0 {
                        return Err(self.div_zero());
                    }
                    Vector::new(l.x / r, l.y / r, l.z / r)
                };
                self.push_vector(v)
            }
            Opcode::MulFV | Opcode::DivFV => {
                let r = self.pop_vector()?;
                let l = self.pop_float()?;
                let v = if op == Opcode::MulFV {
                    Vector::new(l * r.x, l * r.y, l * r.z)
                } else {
                    if r.x == 0.0 || r.y == 0.0 || r.z == 0.0 {
                        return Err(self.div_zero());
                    }
                    Vector::new(l / r.x, l / r.y, l / r.z)
                };
                self.push_vector(v)
            }
            opcode => Err(VmError::MalformedInstruction {
                at: self.at,
                opcode,
            }),
        }
    }

    /// `+ - * /` on two floats; division by (either signed) zero aborts.
    fn float_op(&self, op: Opcode, l: f32, r: f32) -> Result<f32, VmError> {
        Ok(match op {
            Opcode::AddFF | Opcode::AddIF | Opcode::AddFI => l + r,
            Opcode::SubFF | Opcode::SubIF | Opcode::SubFI => l - r,
            Opcode::MulFF | Opcode::MulIF | Opcode::MulFI => l * r,
            _ => {
                if r == 0.0 {
                    return Err(self.div_zero());
                }
                l / r
            }
        })
    }

    fn store_state(&mut self, bp_bytes: u32, sp_bytes: u32) -> Result<(), VmError> {
        let g = self.cells(i64::from(bp_bytes))?;
        let l = self.cells(i64::from(sp_bytes))?;
        // The globals are the cells just below BP; they must still be on the
        // stack (a MOVSP can have dropped it below BP).
        if g > self.bp || self.bp > self.stack.len() {
            return Err(self.bad_access(-i64::from(bp_bytes), i64::from(bp_bytes)));
        }
        let len = self.stack.len();
        if l > len {
            return Err(self.bad_access(-i64::from(sp_bytes), i64::from(sp_bytes)));
        }
        let resume = self.at.checked_add(RESUME_DISTANCE);
        let Some(resume_offset) = resume.filter(|r| self.program.index_at(*r).is_some()) else {
            return Err(VmError::BadJump {
                at: self.at,
                target: i64::from(self.at) + i64::from(RESUME_DISTANCE),
            });
        };
        let globals = self
            .stack
            .get(self.bp - g..self.bp)
            .unwrap_or_default()
            .to_vec();
        let locals = self.stack.get(len - l..).unwrap_or_default().to_vec();
        self.stored = Some(Continuation {
            script: self.program.script().clone(),
            resume_offset,
            globals,
            locals,
            context: *self.ctx,
        });
        Ok(())
    }

    // ---- ACTION ---------------------------------------------------------------

    fn action(&mut self, id: u16, argc: u8) -> Result<(), VmError> {
        let at = self.at;
        let registry = self.vm.registry;
        let routine = registry
            .routine(id)
            .ok_or(VmError::UnknownRoutine { at, routine: id })?;
        let declared = routine.params.len();
        let required = routine
            .params
            .iter()
            .rposition(|p| p.default.is_none())
            .map_or(0, |i| i + 1);
        let supplied = usize::from(argc);
        if self.vm.strict_arguments && (supplied > declared || supplied < required) {
            return Err(VmError::ArgumentCount {
                at,
                routine: id,
                supplied: argc,
                declared,
                required,
            });
        }
        // The count comes from the instruction (ADR-0009 decision 6). Omitted
        // trailing arguments take the prototype's default, or the type's zero
        // value when the prototype has none; arguments beyond the prototype
        // are popped one cell each into `extra`. Strict mode refuses both.
        let mut args = Vec::with_capacity(declared);
        for (i, param) in routine.params.iter().enumerate() {
            let v = if i < supplied {
                self.pop_arg(id, i, param.ty)?
            } else if param.default.is_some() {
                self.default_arg(id, i, param)?
            } else if param.ty == NssType::Action {
                self.pop_arg(id, i, param.ty)?
            } else {
                HostValue::default_of(param.ty).ok_or(VmError::BadParameter {
                    at,
                    routine: id,
                    param: i,
                })?
            };
            args.push(v);
        }
        let mut extra = Vec::new();
        for _ in declared..supplied {
            extra.push(self.pop()?);
        }
        let call = ActionCall {
            routine,
            supplied: argc,
            args,
            extra,
            context: self.ctx,
        };
        let ret = self
            .host
            .call(call)
            .map_err(|error| VmError::Host { at, error })?;
        if ret.ty() != routine.ret {
            return Err(VmError::ReturnType {
                at,
                routine: id,
                expected: routine.ret,
                found: ret.ty(),
            });
        }
        match ret {
            HostValue::Void => Ok(()),
            HostValue::Int(i) => self.push(Value::Int(i)),
            HostValue::Float(f) => self.push(Value::Float(f)),
            HostValue::String(s) => {
                self.charge_string(s.len())?;
                self.push(Value::String(s))
            }
            HostValue::Object(o) => self.push(Value::Object(o)),
            HostValue::Vector(v) => self.push_vector(v),
            HostValue::Engine(t, h) => self.push(Value::Engine(t, h)),
            HostValue::Action(_) => Err(VmError::ReturnType {
                at,
                routine: id,
                expected: routine.ret,
                found: NssType::Action,
            }),
        }
    }

    fn pop_arg(&mut self, routine: u16, param: usize, ty: NssType) -> Result<HostValue, VmError> {
        Ok(match ty {
            NssType::Int => HostValue::Int(self.pop_int()?),
            NssType::Float => HostValue::Float(self.pop_float()?),
            NssType::String => HostValue::String(self.pop_string()?),
            NssType::Object => HostValue::Object(self.pop_object()?),
            NssType::Vector => HostValue::Vector(self.pop_vector()?),
            NssType::Action => match self.stored.take() {
                Some(c) => HostValue::Action(Box::new(c)),
                None => {
                    return Err(VmError::NoStoredState {
                        at: self.at,
                        routine,
                    });
                }
            },
            NssType::Void => {
                return Err(VmError::BadParameter {
                    at: self.at,
                    routine,
                    param,
                });
            }
            engine => {
                let t = EngineType::from_nss_type(engine).ok_or(VmError::BadParameter {
                    at: self.at,
                    routine,
                    param,
                })?;
                HostValue::Engine(t, self.pop_engine(t)?)
            }
        })
    }

    /// The value of an omitted trailing argument, from the prototype's
    /// default. `OBJECT_SELF` and `OBJECT_INVALID` are compiler keywords, not
    /// constants of `nwscript.nss`; any other name is looked up in the
    /// registry.
    fn default_arg(&self, routine: u16, param: usize, p: &Param) -> Result<HostValue, VmError> {
        let bad = VmError::BadParameter {
            at: self.at,
            routine,
            param,
        };
        let Some(default) = &p.default else {
            return Err(bad);
        };
        let literal: ConstValue = match default {
            DefaultValue::Int(i) => ConstValue::Int(*i),
            DefaultValue::Float(f) => ConstValue::Float(*f),
            DefaultValue::Str(s) => ConstValue::Str(s.clone()),
            DefaultValue::Vector(v) => ConstValue::Vector(*v),
            DefaultValue::Ident(name) => match (p.ty, name.as_str()) {
                (NssType::Object, "OBJECT_SELF") => {
                    return Ok(HostValue::Object(self.ctx.caller));
                }
                (NssType::Object, "OBJECT_INVALID") => {
                    return Ok(HostValue::Object(ObjectId::INVALID));
                }
                _ => self
                    .vm
                    .registry
                    .resolve_const(name)
                    .cloned()
                    .ok_or(bad.clone())?,
            },
        };
        #[allow(clippy::cast_precision_loss)]
        Ok(match (p.ty, literal) {
            (NssType::Int, ConstValue::Int(i)) => HostValue::Int(i),
            (NssType::Float, ConstValue::Float(f)) => HostValue::Float(f),
            (NssType::Float, ConstValue::Int(i)) => HostValue::Float(i as f32),
            (NssType::String, ConstValue::Str(s)) => {
                HostValue::String(ScriptString::from(s.as_str()))
            }
            (NssType::Vector, ConstValue::Vector([x, y, z])) => {
                HostValue::Vector(Vector::new(x, y, z))
            }
            // An object default given as a number: 0 is OBJECT_SELF (as for
            // CONSTO), anything else is no object.
            (NssType::Object, ConstValue::Int(0)) => HostValue::Object(self.ctx.caller),
            (NssType::Object, ConstValue::Int(_)) => HostValue::Object(ObjectId::INVALID),
            _ => return Err(bad),
        })
    }
}

/// `SHLEFTII`: two's complement shift; the count is taken modulo 32 (as the
/// x86 `SHL` instruction does).
#[must_use]
pub fn shift_left(value: i32, count: i32) -> i32 {
    value.wrapping_shl(count.cast_unsigned())
}

/// `SHRIGHTII`: shifts the magnitude and keeps the sign: a negative value is
/// negated, shifted arithmetically and negated again (xoreos and reone; the
/// negations wrap, so `i32::MIN` stays representable). Count modulo 32.
#[must_use]
pub fn shift_right(value: i32, count: i32) -> i32 {
    let c = count.cast_unsigned();
    if value < 0 {
        value.wrapping_neg().wrapping_shr(c).wrapping_neg()
    } else {
        value.wrapping_shr(c)
    }
}

/// `USHRIGHTII`: despite its name an **arithmetic** shift right (sign bits
/// shifted in), as in the Aurora script VM (xoreos, after Skywing's
/// NWNScriptLib). Count modulo 32. See ADR-0011.
#[must_use]
pub fn unsigned_shift_right(value: i32, count: i32) -> i32 {
    value.wrapping_shr(count.cast_unsigned())
}
