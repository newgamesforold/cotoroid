// SPDX-License-Identifier: GPL-3.0-or-later

//! Control-flow checks and discovery of subroutines and basic blocks.
//!
//! Everything here works on the instruction list alone. A jump target is
//! `instruction offset + distance` (the distance is relative to the start of
//! the jump instruction, see `specs/formats/ncs.md`).

use std::collections::BTreeSet;
use std::fmt;

use super::{HEADER_LEN, Instruction, Ncs, Opcode, Operands};

/// Why a jump target is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FlowErrorKind {
    /// The target is before the first instruction or at/after the end of the
    /// script.
    OutsideScript,
    /// The target is inside the script but not at the start of an
    /// instruction.
    NotInstructionStart,
}

/// A jump whose target is not the start of an instruction of the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowError {
    /// Offset of the jump instruction.
    pub at: u32,
    /// Which jump (`JMP`, `JSR`, `JZ` or `JNZ`).
    pub opcode: Opcode,
    /// The target offset (may be negative or beyond the end).
    pub target: i64,
    /// What is wrong with it.
    pub kind: FlowErrorKind,
}

impl fmt::Display for FlowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self.kind {
            FlowErrorKind::OutsideScript => "outside the script",
            FlowErrorKind::NotInstructionStart => "not at an instruction start",
        };
        write!(
            f,
            "{} at offset {} targets {}: {why}",
            self.opcode, self.at, self.target
        )
    }
}

impl std::error::Error for FlowError {}

/// A subroutine: the instructions from one entry point up to the next.
///
/// Entry points are the first instruction, every `JSR` target, and the
/// resume point of every `STORE_STATE` (the stored block that `DelayCommand`
/// and `AssignCommand` run later; it is entered by the engine, not by a
/// `JSR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subroutine {
    /// Offset of the first instruction.
    pub entry: u32,
    /// Offset just past the last instruction of the range.
    pub end: u32,
    /// Index of the first instruction in [`Ncs::instructions`].
    pub first: usize,
    /// Number of instructions.
    pub count: usize,
    /// The entry point is the first instruction of the script.
    pub script_start: bool,
    /// Some `JSR` targets the entry.
    pub called: bool,
    /// Some `STORE_STATE` resumes at the entry.
    pub stored_state: bool,
}

/// A straight-line run of instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasicBlock {
    /// Offset of the first instruction.
    pub start: u32,
    /// Offset just past the last instruction.
    pub end: u32,
    /// Index of the first instruction in [`Ncs::instructions`].
    pub first: usize,
    /// Number of instructions.
    pub count: usize,
    /// Start offsets of the blocks control can go to next inside this
    /// subroutine: the fall-through block and/or the jump target. A `JSR`
    /// contributes only its fall-through (the return point). Targets that
    /// are not instruction starts are left out (see [`Ncs::check_flow`]).
    pub successors: Vec<u32>,
}

impl Ncs {
    /// Offset just past the last instruction (the declared end of the script).
    #[must_use]
    pub fn end_offset(&self) -> u32 {
        u32::try_from(self.declared_size()).unwrap_or(u32::MAX)
    }

    /// The index of the instruction `target` points at, if it is the start
    /// of one.
    fn target_index(&self, target: i64) -> Option<usize> {
        u32::try_from(target).ok().and_then(|t| self.index_at(t))
    }

    /// Checks every jump and returns the violations, in file order. A script
    /// with no violations has every `JMP`, `JSR`, `JZ` and `JNZ` landing on
    /// the start of an instruction inside the script.
    #[must_use]
    pub fn check_flow(&self) -> Vec<FlowError> {
        let end = i64::from(self.end_offset());
        let mut out = Vec::new();
        for ins in &self.instructions {
            let Some(target) = ins.jump_target() else {
                continue;
            };
            let kind = if target < HEADER_LEN as i64 || target >= end {
                FlowErrorKind::OutsideScript
            } else if self.target_index(target).is_none() {
                FlowErrorKind::NotInstructionStart
            } else {
                continue;
            };
            out.push(FlowError {
                at: ins.offset,
                opcode: ins.opcode,
                target,
                kind,
            });
        }
        out
    }

    /// Offsets of the stored-state resume points that land on an instruction.
    fn resume_points(&self) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        for ins in &self.instructions {
            if let Some(d) = ins.opcode.resume_distance() {
                let t = u64::from(ins.offset) + u64::from(d);
                if let Some(t) = u32::try_from(t)
                    .ok()
                    .filter(|t| self.index_at(*t).is_some())
                {
                    out.insert(t);
                }
            }
        }
        out
    }

    /// Offsets of valid `JSR` targets.
    fn call_targets(&self) -> BTreeSet<u32> {
        self.instructions
            .iter()
            .filter(|i| i.opcode == Opcode::Jsr)
            .filter_map(Instruction::jump_target)
            .filter_map(|t| u32::try_from(t).ok())
            .filter(|t| self.index_at(*t).is_some())
            .collect()
    }

    /// Splits the script into subroutines (see [`Subroutine`]). Empty for an
    /// empty script.
    #[must_use]
    pub fn subroutines(&self) -> Vec<Subroutine> {
        let Some(first) = self.instructions.first() else {
            return Vec::new();
        };
        let calls = self.call_targets();
        let states = self.resume_points();
        let mut entries: BTreeSet<u32> = BTreeSet::new();
        entries.insert(first.offset);
        entries.extend(calls.iter().copied());
        entries.extend(states.iter().copied());
        let entries: Vec<u32> = entries.into_iter().collect();
        let end = self.end_offset();
        let mut out = Vec::with_capacity(entries.len());
        for (i, &entry) in entries.iter().enumerate() {
            let sub_end = entries.get(i + 1).copied().unwrap_or(end);
            let Some(first_idx) = self.index_at(entry) else {
                continue;
            };
            let last_idx = self.index_at(sub_end).unwrap_or(self.instructions.len());
            out.push(Subroutine {
                entry,
                end: sub_end,
                first: first_idx,
                count: last_idx.saturating_sub(first_idx),
                script_start: entry == first.offset,
                called: calls.contains(&entry),
                stored_state: states.contains(&entry),
            });
        }
        out
    }

    /// Splits the script into basic blocks. Leaders are the subroutine
    /// entries, every valid jump target and every instruction after a
    /// jump or `RETN`.
    #[must_use]
    pub fn basic_blocks(&self) -> Vec<BasicBlock> {
        if self.instructions.is_empty() {
            return Vec::new();
        }
        let mut leaders: BTreeSet<usize> = BTreeSet::new();
        leaders.insert(0);
        for sub in self.subroutines() {
            leaders.insert(sub.first);
        }
        for (idx, ins) in self.instructions.iter().enumerate() {
            if ins.opcode.is_jump() || ins.opcode == Opcode::Retn {
                if idx + 1 < self.instructions.len() {
                    leaders.insert(idx + 1);
                }
                if let Some(t) = ins.jump_target().and_then(|t| self.target_index(t)) {
                    leaders.insert(t);
                }
            }
        }
        let leaders: Vec<usize> = leaders.into_iter().collect();
        let mut out = Vec::with_capacity(leaders.len());
        for (n, &start_idx) in leaders.iter().enumerate() {
            let stop_idx = leaders
                .get(n + 1)
                .copied()
                .unwrap_or(self.instructions.len());
            let (Some(first), Some(last)) = (
                self.instructions.get(start_idx),
                stop_idx
                    .checked_sub(1)
                    .and_then(|i| self.instructions.get(i)),
            ) else {
                continue;
            };
            let mut successors = Vec::new();
            let fallthrough = self.instructions.get(stop_idx).map(|i| i.offset);
            match (last.opcode, &last.operands) {
                (Opcode::Retn, _) => {}
                (Opcode::Jmp, Operands::Jump(_)) => {
                    successors.extend(self.valid_target_offset(last));
                }
                (Opcode::Jz | Opcode::Jnz, Operands::Jump(_)) => {
                    successors.extend(self.valid_target_offset(last));
                    successors.extend(fallthrough);
                }
                _ => successors.extend(fallthrough),
            }
            successors.sort_unstable();
            successors.dedup();
            out.push(BasicBlock {
                start: first.offset,
                end: u32::try_from(last.next_offset()).unwrap_or(u32::MAX),
                first: start_idx,
                count: stop_idx - start_idx,
                successors,
            });
        }
        out
    }

    fn valid_target_offset(&self, ins: &Instruction) -> Option<u32> {
        let t = ins.jump_target()?;
        self.target_index(t)?;
        u32::try_from(t).ok()
    }
}
