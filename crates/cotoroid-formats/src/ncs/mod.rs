// SPDX-License-Identifier: GPL-3.0-or-later

//! NCS compiled scripts (`NCS V1.0`): decoder, encoder, control-flow checks
//! and disassembler.
//!
//! An NCS file is a 13-byte header (the signature `NCS V1.0`, the size marker
//! byte `0x42` and the big-endian total file size) followed by a flat run of
//! instructions. Every instruction is an opcode byte, a type byte and
//! operands whose layout depends on the pair ([`Opcode`]). All integers are
//! big-endian. The byte-level specification, with the sources it was cut
//! from, is `specs/formats/ncs.md`.
//!
//! The decoder is **lossless**: `Ncs::to_bytes(Ncs::parse(x)?)` equals `x`
//! for every input that parses. Strings are kept as raw bytes and floats as
//! their IEEE-754 bit patterns, so there is nothing to normalise. Unknown
//! `(opcode, type)` pairs are an error that names the offset. Jump targets are
//! *not* checked while decoding; [`Ncs::check_flow`] does that, so a scan can
//! tell a malformed byte stream from a malformed program.
//!
//! The decoder allocates at most a small multiple of the input size: the
//! input is capped at [`MAX_NCS_SIZE`] bytes.

mod disasm;
mod flow;
mod opcode;

use std::collections::BTreeMap;

pub use disasm::ActionNames;
pub use flow::{BasicBlock, FlowError, FlowErrorKind, Subroutine};
pub use opcode::{Opcode, OperandKind};

/// The 8-byte signature at the start of every NCS file.
pub const SIGNATURE: &[u8; 8] = b"NCS V1.0";
/// The size-marker byte after the signature (opcode `T`).
pub const SIZE_MARKER: u8 = 0x42;
/// Length of the header: signature, size marker and the `u32` file size.
/// The first instruction starts at this offset.
pub const HEADER_LEN: usize = 13;
/// Largest NCS accepted. The largest shipped script is far below this.
pub const MAX_NCS_SIZE: usize = 4 << 20;
/// Longest string constant (its length is a `u16`).
pub const MAX_STRING_LEN: usize = 0xFFFF;

/// Errors from decoding, encoding or assembling an NCS.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NcsError {
    /// The input does not start with `NCS `.
    #[error("not an NCS file (bad signature)")]
    BadSignature,
    /// The version tag is not `V1.0`.
    #[error("unsupported NCS version {0:?}")]
    UnsupportedVersion([u8; 4]),
    /// The input ends inside the header.
    #[error("NCS header truncated ({0} bytes)")]
    TruncatedHeader(usize),
    /// The byte after the signature is not `0x42`.
    #[error("bad size marker 0x{0:02x} (expected 0x42)")]
    BadSizeMarker(u8),
    /// The declared size is below the header length or above the input.
    #[error("declared size {declared} is outside {HEADER_LEN}..={available}")]
    BadDeclaredSize {
        /// The size in the header.
        declared: u32,
        /// The number of bytes available.
        available: usize,
    },
    /// The input is larger than [`MAX_NCS_SIZE`].
    #[error("NCS of {0} bytes exceeds the limit of {MAX_NCS_SIZE}")]
    TooLarge(usize),
    /// An `(opcode, type)` pair that is not in the instruction table.
    #[error("unknown instruction 0x{opcode:02x}/0x{type_byte:02x} at offset {offset}")]
    UnknownOpcode {
        /// Offset of the instruction.
        offset: u32,
        /// Opcode byte.
        opcode: u8,
        /// Type byte.
        type_byte: u8,
    },
    /// The instruction stream ends after a single byte of an instruction.
    #[error("instruction at offset {offset} is cut off after its first byte")]
    TruncatedOpcode {
        /// Offset of the instruction.
        offset: u32,
    },
    /// The operands run past the end of the instruction stream.
    #[error("{opcode} at offset {offset} is truncated")]
    TruncatedInstruction {
        /// Offset of the instruction.
        offset: u32,
        /// The instruction.
        opcode: Opcode,
    },
    /// An instruction's operands do not have the shape its opcode requires
    /// (assembler and encoder).
    #[error("{opcode} needs {expected:?} operands, got {got:?}")]
    OperandMismatch {
        /// The instruction.
        opcode: Opcode,
        /// What it requires.
        expected: OperandKind,
        /// What was supplied.
        got: OperandKind,
    },
    /// A string constant longer than [`MAX_STRING_LEN`] (encoder).
    #[error("string constant of {0} bytes does not fit a u16 length")]
    StringTooLong(usize),
    /// The script would exceed [`MAX_NCS_SIZE`] (encoder).
    #[error("script would be larger than {MAX_NCS_SIZE} bytes")]
    ScriptTooLarge,
}

/// The operands of one instruction. The variant is determined by the
/// opcode ([`Opcode::operand_kind`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Operands {
    /// No operands.
    None,
    /// `CPDOWNSP`, `CPTOPSP`, `CPDOWNBP`, `CPTOPBP`.
    Stack {
        /// Stack offset in bytes (negative: below the pointer).
        offset: i32,
        /// Number of bytes to copy.
        size: u16,
    },
    /// `CONSTI`.
    Int(i32),
    /// `CONSTF`, as the IEEE-754 bit pattern (so equality is exact).
    Float(u32),
    /// `CONSTS`, raw bytes.
    Str(Vec<u8>),
    /// `CONSTO`.
    Object(i32),
    /// `ACTION`.
    Action {
        /// Engine routine id (declaration order in `nwscript.nss`).
        routine: u16,
        /// Number of arguments the compiler pushed.
        arg_count: u8,
    },
    /// `EQUALTT`, `NEQUALTT`: size of the compared structure in bytes.
    Size(u16),
    /// `MOVSP`, `DECISP`, `INCISP`, `DECIBP`, `INCIBP`.
    Offset(i32),
    /// `JMP`, `JSR`, `JZ`, `JNZ`: distance from the start of the instruction.
    Jump(i32),
    /// `DESTRUCT`.
    Destruct {
        /// Size of the region to remove, in bytes.
        size: u16,
        /// Offset of the part to keep inside the region.
        offset: i16,
        /// Size of the part to keep.
        keep: u16,
    },
    /// `STORE_STATE`.
    StoreState {
        /// Bytes of the base-pointer area to save.
        bp: u32,
        /// Bytes of the stack to save.
        sp: u32,
    },
}

impl Operands {
    /// The shape of these operands.
    #[must_use]
    pub const fn kind(&self) -> OperandKind {
        match self {
            Self::None => OperandKind::None,
            Self::Stack { .. } => OperandKind::Stack,
            Self::Int(_) => OperandKind::Int,
            Self::Float(_) => OperandKind::Float,
            Self::Str(_) => OperandKind::Str,
            Self::Object(_) => OperandKind::Object,
            Self::Action { .. } => OperandKind::Action,
            Self::Size(_) => OperandKind::Size,
            Self::Offset(_) => OperandKind::Offset,
            Self::Jump(_) => OperandKind::Jump,
            Self::Destruct { .. } => OperandKind::Destruct,
            Self::StoreState { .. } => OperandKind::StoreState,
        }
    }

    /// Encoded length in bytes.
    #[must_use]
    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Str(s) => 2 + s.len(),
            other => other.kind().fixed_len().unwrap_or(0),
        }
    }
}

/// One decoded instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// Byte offset of the instruction in the file (the first one is at
    /// [`HEADER_LEN`]).
    pub offset: u32,
    /// The opcode and type byte.
    pub opcode: Opcode,
    /// The operands.
    pub operands: Operands,
}

impl Instruction {
    /// Encoded length in bytes, including the two opcode bytes.
    #[must_use]
    pub fn encoded_len(&self) -> usize {
        2 + self.operands.encoded_len()
    }

    /// Offset of the instruction that follows this one in the byte stream.
    #[must_use]
    pub fn next_offset(&self) -> u64 {
        u64::from(self.offset) + self.encoded_len() as u64
    }

    /// For the four jumps: the target offset, `offset + distance`. It may be
    /// negative or past the end; see [`Ncs::check_flow`].
    #[must_use]
    pub fn jump_target(&self) -> Option<i64> {
        match self.operands {
            Operands::Jump(d) => Some(i64::from(self.offset) + i64::from(d)),
            _ => None,
        }
    }

    /// For `ACTION`: `(routine id, argument count)`.
    #[must_use]
    pub fn action(&self) -> Option<(u16, u8)> {
        match self.operands {
            Operands::Action { routine, arg_count } => Some((routine, arg_count)),
            _ => None,
        }
    }
}

/// A decoded script.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ncs {
    /// The instructions in file order. Their `offset` fields are the file
    /// offsets; [`Ncs::to_bytes`] recomputes them from the order and does not
    /// read them.
    pub instructions: Vec<Instruction>,
    /// Bytes after the declared end of the script (normally none). They are
    /// kept so the round trip stays byte-exact.
    pub trailing: Vec<u8>,
}

/// A cursor over the instruction stream.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).and_then(|s| s.first().copied())
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)
            .and_then(|s| s.try_into().ok())
            .map(u16::from_be_bytes)
    }

    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| i16::from_be_bytes(v.to_be_bytes()))
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .and_then(|s| s.try_into().ok())
            .map(u32::from_be_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| i32::from_be_bytes(v.to_be_bytes()))
    }
}

fn read_operands(kind: OperandKind, r: &mut Reader<'_>) -> Option<Operands> {
    Some(match kind {
        OperandKind::None => Operands::None,
        OperandKind::Stack => Operands::Stack {
            offset: r.i32()?,
            size: r.u16()?,
        },
        OperandKind::Int => Operands::Int(r.i32()?),
        OperandKind::Float => Operands::Float(r.u32()?),
        OperandKind::Str => {
            let len = usize::from(r.u16()?);
            Operands::Str(r.take(len)?.to_vec())
        }
        OperandKind::Object => Operands::Object(r.i32()?),
        OperandKind::Action => Operands::Action {
            routine: r.u16()?,
            arg_count: r.u8()?,
        },
        OperandKind::Size => Operands::Size(r.u16()?),
        OperandKind::Offset => Operands::Offset(r.i32()?),
        OperandKind::Jump => Operands::Jump(r.i32()?),
        OperandKind::Destruct => Operands::Destruct {
            size: r.u16()?,
            offset: r.i16()?,
            keep: r.u16()?,
        },
        OperandKind::StoreState => Operands::StoreState {
            bp: r.u32()?,
            sp: r.u32()?,
        },
    })
}

fn write_operands(out: &mut Vec<u8>, operands: &Operands) -> Result<(), NcsError> {
    match operands {
        Operands::None => {}
        Operands::Stack { offset, size } => {
            out.extend_from_slice(&offset.to_be_bytes());
            out.extend_from_slice(&size.to_be_bytes());
        }
        Operands::Int(v) | Operands::Object(v) | Operands::Offset(v) | Operands::Jump(v) => {
            out.extend_from_slice(&v.to_be_bytes());
        }
        Operands::Float(bits) => out.extend_from_slice(&bits.to_be_bytes()),
        Operands::Str(s) => {
            let len = u16::try_from(s.len()).map_err(|_| NcsError::StringTooLong(s.len()))?;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(s);
        }
        Operands::Action { routine, arg_count } => {
            out.extend_from_slice(&routine.to_be_bytes());
            out.push(*arg_count);
        }
        Operands::Size(v) => out.extend_from_slice(&v.to_be_bytes()),
        Operands::Destruct { size, offset, keep } => {
            out.extend_from_slice(&size.to_be_bytes());
            out.extend_from_slice(&offset.to_be_bytes());
            out.extend_from_slice(&keep.to_be_bytes());
        }
        Operands::StoreState { bp, sp } => {
            out.extend_from_slice(&bp.to_be_bytes());
            out.extend_from_slice(&sp.to_be_bytes());
        }
    }
    Ok(())
}

impl Ncs {
    /// Builds a script from `(opcode, operands)` pairs, assigning offsets
    /// from [`HEADER_LEN`] on. This is the assembler used by tests and tools.
    ///
    /// # Errors
    ///
    /// [`NcsError::OperandMismatch`] if operands do not fit their opcode,
    /// [`NcsError::StringTooLong`] or [`NcsError::ScriptTooLarge`].
    pub fn assemble<I>(ops: I) -> Result<Self, NcsError>
    where
        I: IntoIterator<Item = (Opcode, Operands)>,
    {
        let mut instructions = Vec::new();
        let mut offset = HEADER_LEN;
        for (opcode, operands) in ops {
            if operands.kind() != opcode.operand_kind() {
                return Err(NcsError::OperandMismatch {
                    opcode,
                    expected: opcode.operand_kind(),
                    got: operands.kind(),
                });
            }
            if let Operands::Str(s) = &operands
                && s.len() > MAX_STRING_LEN
            {
                return Err(NcsError::StringTooLong(s.len()));
            }
            let ins = Instruction {
                offset: u32::try_from(offset).map_err(|_| NcsError::ScriptTooLarge)?,
                opcode,
                operands,
            };
            offset += ins.encoded_len();
            if offset > MAX_NCS_SIZE {
                return Err(NcsError::ScriptTooLarge);
            }
            instructions.push(ins);
        }
        Ok(Self {
            instructions,
            trailing: Vec::new(),
        })
    }

    /// Decodes an NCS file.
    ///
    /// The declared size must lie between the header length and the input
    /// length; bytes after it are kept in [`Ncs::trailing`]. The
    /// instructions must exactly fill the declared range.
    ///
    /// # Errors
    ///
    /// See [`NcsError`]. Never panics.
    pub fn parse(bytes: &[u8]) -> Result<Self, NcsError> {
        if bytes.len() > MAX_NCS_SIZE {
            return Err(NcsError::TooLarge(bytes.len()));
        }
        let Some(header) = bytes.get(..HEADER_LEN) else {
            return Err(NcsError::TruncatedHeader(bytes.len()));
        };
        if header.get(..4) != Some(b"NCS ".as_slice()) {
            return Err(NcsError::BadSignature);
        }
        if header.get(4..8) != Some(b"V1.0".as_slice()) {
            let mut version = [0u8; 4];
            version.copy_from_slice(header.get(4..8).unwrap_or(&[0; 4]));
            return Err(NcsError::UnsupportedVersion(version));
        }
        let marker = header.get(8).copied().unwrap_or(0);
        if marker != SIZE_MARKER {
            return Err(NcsError::BadSizeMarker(marker));
        }
        let declared = header
            .get(9..13)
            .and_then(|s| s.try_into().ok())
            .map_or(0, u32::from_be_bytes);
        let end = usize::try_from(declared).unwrap_or(usize::MAX);
        if end < HEADER_LEN || end > bytes.len() {
            return Err(NcsError::BadDeclaredSize {
                declared,
                available: bytes.len(),
            });
        }
        let body = bytes.get(HEADER_LEN..end).unwrap_or_default();
        let mut reader = Reader { data: body, pos: 0 };
        let mut instructions = Vec::with_capacity(body.len() / 4);
        while reader.pos < body.len() {
            // Offsets fit u32: the input is at most MAX_NCS_SIZE bytes.
            let offset = u32::try_from(HEADER_LEN + reader.pos).unwrap_or(u32::MAX);
            let (Some(op), Some(ty)) = (reader.u8(), reader.u8()) else {
                return Err(NcsError::TruncatedOpcode { offset });
            };
            let Some(opcode) = Opcode::from_bytes(op, ty) else {
                return Err(NcsError::UnknownOpcode {
                    offset,
                    opcode: op,
                    type_byte: ty,
                });
            };
            let Some(operands) = read_operands(opcode.operand_kind(), &mut reader) else {
                return Err(NcsError::TruncatedInstruction { offset, opcode });
            };
            instructions.push(Instruction {
                offset,
                opcode,
                operands,
            });
        }
        Ok(Self {
            instructions,
            trailing: bytes.get(end..).unwrap_or_default().to_vec(),
        })
    }

    /// Length of the encoded instruction stream in bytes.
    #[must_use]
    pub fn body_len(&self) -> usize {
        self.instructions.iter().map(Instruction::encoded_len).sum()
    }

    /// The size written into the header: header, instructions, not counting
    /// [`Ncs::trailing`].
    #[must_use]
    pub fn declared_size(&self) -> usize {
        HEADER_LEN + self.body_len()
    }

    /// Encodes the script. Offsets are recomputed from the instruction order.
    ///
    /// # Errors
    ///
    /// [`NcsError::OperandMismatch`], [`NcsError::StringTooLong`] or
    /// [`NcsError::ScriptTooLarge`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, NcsError> {
        let size = self.declared_size();
        if size.saturating_add(self.trailing.len()) > MAX_NCS_SIZE {
            return Err(NcsError::ScriptTooLarge);
        }
        let declared = u32::try_from(size).map_err(|_| NcsError::ScriptTooLarge)?;
        let mut out = Vec::with_capacity(size + self.trailing.len());
        out.extend_from_slice(SIGNATURE);
        out.push(SIZE_MARKER);
        out.extend_from_slice(&declared.to_be_bytes());
        for ins in &self.instructions {
            if ins.operands.kind() != ins.opcode.operand_kind() {
                return Err(NcsError::OperandMismatch {
                    opcode: ins.opcode,
                    expected: ins.opcode.operand_kind(),
                    got: ins.operands.kind(),
                });
            }
            let (op, ty) = ins.opcode.bytes();
            out.push(op);
            out.push(ty);
            write_operands(&mut out, &ins.operands)?;
        }
        out.extend_from_slice(&self.trailing);
        Ok(out)
    }

    /// Index of the instruction that starts at `offset`.
    #[must_use]
    pub fn index_at(&self, offset: u32) -> Option<usize> {
        self.instructions
            .binary_search_by_key(&offset, |i| i.offset)
            .ok()
    }

    /// Histogram of opcodes, ordered by `(opcode byte, type byte)`.
    #[must_use]
    pub fn opcode_histogram(&self) -> BTreeMap<Opcode, usize> {
        let mut h = BTreeMap::new();
        for i in &self.instructions {
            *h.entry(i.opcode).or_insert(0) += 1;
        }
        h
    }

    /// Every `ACTION` call site in file order: `(routine id, argument count)`.
    pub fn action_calls(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.instructions.iter().filter_map(Instruction::action)
    }

    /// Disassembles to the canonical text form; see the `disasm` module docs
    /// in the specification. Pass a registry adapter to resolve `ACTION`
    /// routine ids to names.
    #[must_use]
    pub fn disassemble(&self, names: Option<&dyn ActionNames>) -> String {
        disasm::disassemble(self, names)
    }
}
