// SPDX-License-Identifier: GPL-3.0-or-later

//! Canonical text form of an NCS.
//!
//! ```text
//! ; NCS V1.0 size=<n> instructions=<n> trailing=<n>
//! sub_0000000D:
//!   0000000D  RSADDI
//!   0000000F  CONSTI 5
//!   00000015  JSR sub_00000040
//! L_0000001B:
//!   0000001B  ACTION 12 argc=2
//! ```
//!
//! * One instruction per line: two spaces, the offset in 8 uppercase hex
//!   digits, two spaces, the mnemonic, then the operands separated by single
//!   spaces.
//! * A label line precedes an instruction that is a subroutine entry
//!   (`sub_<offset>`) or the target of some jump (`L_<offset>`); jump
//!   operands print the label of the target. A target that is not an
//!   instruction start prints as `<bad:+distance>`.
//! * `ACTION` prints the routine id, then the name when an [`ActionNames`]
//!   source knows it, then `argc=<n>`.
//! * String constants are quoted; bytes outside printable ASCII, `"` and `\`
//!   are written `\xNN`. Floats print with Rust's shortest round-trip form;
//!   NaN and infinities print as `float(0x<bits>)`.
//!
//! The text is a function of the instruction list only (plus the names), so
//! it is deterministic and stable.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{Instruction, Ncs, Operands};

/// A source of engine-action names (for example the action registry).
pub trait ActionNames {
    /// The name of routine `id`, if known.
    fn action_name(&self, id: u16) -> Option<&str>;
}

fn quote(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('"');
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7E => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "\\x{b:02X}");
            }
        }
    }
    out.push('"');
    out
}

fn float_text(bits: u32) -> String {
    let v = f32::from_bits(bits);
    if v.is_finite() {
        format!("{v:?}")
    } else {
        format!("float(0x{bits:08X})")
    }
}

pub(super) fn disassemble(ncs: &Ncs, names: Option<&dyn ActionNames>) -> String {
    let subs = ncs.subroutines();
    let sub_entries: BTreeSet<u32> = subs.iter().map(|s| s.entry).collect();
    let mut targets: BTreeSet<u32> = BTreeSet::new();
    for ins in &ncs.instructions {
        if let Some(t) = ins.jump_target().and_then(|t| u32::try_from(t).ok())
            && ncs.index_at(t).is_some()
        {
            targets.insert(t);
        }
    }

    let mut out = String::new();
    let _ = writeln!(
        out,
        "; NCS V1.0 size={} instructions={} trailing={}",
        ncs.declared_size(),
        ncs.instructions.len(),
        ncs.trailing.len()
    );
    for ins in &ncs.instructions {
        if sub_entries.contains(&ins.offset) {
            let _ = writeln!(out, "sub_{:08X}:", ins.offset);
        } else if targets.contains(&ins.offset) {
            let _ = writeln!(out, "L_{:08X}:", ins.offset);
        }
        let _ = write!(out, "  {:08X}  {}", ins.offset, ins.opcode.mnemonic());
        operands_text(&mut out, ncs, ins, &sub_entries, names);
        out.push('\n');
    }
    out
}

fn operands_text(
    out: &mut String,
    ncs: &Ncs,
    ins: &Instruction,
    sub_entries: &BTreeSet<u32>,
    names: Option<&dyn ActionNames>,
) {
    match &ins.operands {
        Operands::None => {}
        Operands::Stack { offset, size } => {
            let _ = write!(out, " {offset} {size}");
        }
        Operands::Int(v) | Operands::Object(v) | Operands::Offset(v) => {
            let _ = write!(out, " {v}");
        }
        Operands::Float(bits) => {
            let _ = write!(out, " {}", float_text(*bits));
        }
        Operands::Str(s) => {
            let _ = write!(out, " {}", quote(s));
        }
        Operands::Action { routine, arg_count } => {
            let _ = write!(out, " {routine}");
            if let Some(name) = names.and_then(|n| n.action_name(*routine)) {
                let _ = write!(out, " {name}");
            }
            let _ = write!(out, " argc={arg_count}");
        }
        Operands::Size(v) => {
            let _ = write!(out, " {v}");
        }
        Operands::Jump(d) => {
            let target = ins
                .jump_target()
                .and_then(|t| u32::try_from(t).ok())
                .filter(|t| ncs.index_at(*t).is_some());
            match target {
                Some(t) if sub_entries.contains(&t) => {
                    let _ = write!(out, " sub_{t:08X}");
                }
                Some(t) => {
                    let _ = write!(out, " L_{t:08X}");
                }
                None => {
                    let _ = write!(out, " <bad:{d:+}>");
                }
            }
        }
        Operands::Destruct { size, offset, keep } => {
            let _ = write!(out, " {size} {offset} {keep}");
        }
        Operands::StoreState { bp, sp } => {
            let _ = write!(out, " bp={bp} sp={sp}");
        }
    }
}
