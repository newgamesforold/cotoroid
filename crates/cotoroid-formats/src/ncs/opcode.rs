// SPDX-License-Identifier: GPL-3.0-or-later

//! The NCS instruction set: one [`Opcode`] per accepted `(opcode byte, type
//! byte)` pair, and the shape of the operands that follow it.
//!
//! The table below is the single source of truth for decoding, encoding and
//! disassembly. It lists exactly the combinations that the three reference
//! engines accept for KotOR I (see `specs/formats/ncs.md`); anything else is
//! an error at decode time. Variants are declared in `(byte, type)` order, so
//! the derived `Ord` is the byte order.

use std::fmt;

/// How many bytes and of what kind follow the two opcode bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum OperandKind {
    /// Nothing.
    None,
    /// `i32` stack offset then `u16` size in bytes (`CPDOWNSP` and friends).
    Stack,
    /// `i32` constant.
    Int,
    /// IEEE-754 `f32`.
    Float,
    /// `u16` length then that many bytes.
    Str,
    /// `i32` object id.
    Object,
    /// `u16` routine id then `u8` argument count.
    Action,
    /// `u16` structure size in bytes (`EQUALTT`, `NEQUALTT`).
    Size,
    /// `i32` stack-pointer or base-pointer offset (`MOVSP`, `DECISP`, ...).
    Offset,
    /// `i32` jump distance relative to the start of this instruction.
    Jump,
    /// `u16` size, `i16` offset, `u16` size to keep (`DESTRUCT`).
    Destruct,
    /// `u32` base-pointer size then `u32` stack-pointer size (`STORE_STATE`).
    StoreState,
}

impl OperandKind {
    /// Encoded length of the operands, for kinds with a fixed length.
    /// `None` for [`OperandKind::Str`], whose length depends on the data.
    #[must_use]
    pub const fn fixed_len(self) -> Option<usize> {
        match self {
            Self::None => Some(0),
            Self::Stack => Some(6),
            Self::Int | Self::Float | Self::Object | Self::Offset | Self::Jump => Some(4),
            Self::Action => Some(3),
            Self::Size => Some(2),
            Self::Destruct => Some(6),
            Self::StoreState => Some(8),
            Self::Str => None,
        }
    }
}

macro_rules! opcodes {
    ($( $variant:ident = ($byte:literal, $ty:literal, $mnemonic:literal, $kind:ident); )+) => {
        /// An opcode byte combined with its type byte.
        ///
        /// Names follow the community mnemonics (`CONSTI`, `EQUALTT`, ...);
        /// the suffix letters give the operand types: `I` int, `F` float, `S`
        /// string, `O` object, `V` vector, `T` structure, `EFF`/`EVT`/`LOC`/
        /// `TAL` the four KotOR I engine types (effect, event, location,
        /// talent).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[non_exhaustive]
        pub enum Opcode {
            $(
                #[doc = concat!(
                    "`", $mnemonic, "`: opcode byte `", stringify!($byte),
                    "`, type byte `", stringify!($ty), "`."
                )]
                $variant,
            )+
        }

        impl Opcode {
            /// Every accepted opcode in `(byte, type)` order.
            pub const ALL: &'static [Opcode] = &[ $( Opcode::$variant, )+ ];

            /// Looks up an `(opcode byte, type byte)` pair.
            #[must_use]
            pub const fn from_bytes(opcode: u8, type_byte: u8) -> Option<Self> {
                match (opcode, type_byte) {
                    $( ($byte, $ty) => Some(Opcode::$variant), )+
                    _ => None,
                }
            }

            /// The `(opcode byte, type byte)` pair.
            #[must_use]
            pub const fn bytes(self) -> (u8, u8) {
                match self {
                    $( Opcode::$variant => ($byte, $ty), )+
                }
            }

            /// The canonical mnemonic.
            #[must_use]
            pub const fn mnemonic(self) -> &'static str {
                match self {
                    $( Opcode::$variant => $mnemonic, )+
                }
            }

            /// The shape of the operands that follow the two opcode bytes.
            #[must_use]
            pub const fn operand_kind(self) -> OperandKind {
                match self {
                    $( Opcode::$variant => OperandKind::$kind, )+
                }
            }
        }
    };
}

opcodes! {
    CpDownSp      = (0x01, 0x01, "CPDOWNSP",      Stack);
    RsAddI        = (0x02, 0x03, "RSADDI",        None);
    RsAddF        = (0x02, 0x04, "RSADDF",        None);
    RsAddS        = (0x02, 0x05, "RSADDS",        None);
    RsAddO        = (0x02, 0x06, "RSADDO",        None);
    RsAddEff      = (0x02, 0x10, "RSADDEFF",      None);
    RsAddEvt      = (0x02, 0x11, "RSADDEVT",      None);
    RsAddLoc      = (0x02, 0x12, "RSADDLOC",      None);
    RsAddTal      = (0x02, 0x13, "RSADDTAL",      None);
    CpTopSp       = (0x03, 0x01, "CPTOPSP",       Stack);
    ConstI        = (0x04, 0x03, "CONSTI",        Int);
    ConstF        = (0x04, 0x04, "CONSTF",        Float);
    ConstS        = (0x04, 0x05, "CONSTS",        Str);
    ConstO        = (0x04, 0x06, "CONSTO",        Object);
    Action        = (0x05, 0x00, "ACTION",        Action);
    LogAndII      = (0x06, 0x20, "LOGANDII",      None);
    LogOrII       = (0x07, 0x20, "LOGORII",       None);
    IncOrII       = (0x08, 0x20, "INCORII",       None);
    ExcOrII       = (0x09, 0x20, "EXCORII",       None);
    BoolAndII     = (0x0A, 0x20, "BOOLANDII",     None);
    EqualII       = (0x0B, 0x20, "EQUALII",       None);
    EqualFF       = (0x0B, 0x21, "EQUALFF",       None);
    EqualOO       = (0x0B, 0x22, "EQUALOO",       None);
    EqualSS       = (0x0B, 0x23, "EQUALSS",       None);
    EqualTT       = (0x0B, 0x24, "EQUALTT",       Size);
    EqualEffEff   = (0x0B, 0x30, "EQUALEFFEFF",   None);
    EqualEvtEvt   = (0x0B, 0x31, "EQUALEVTEVT",   None);
    EqualLocLoc   = (0x0B, 0x32, "EQUALLOCLOC",   None);
    EqualTalTal   = (0x0B, 0x33, "EQUALTALTAL",   None);
    NEqualII      = (0x0C, 0x20, "NEQUALII",      None);
    NEqualFF      = (0x0C, 0x21, "NEQUALFF",      None);
    NEqualOO      = (0x0C, 0x22, "NEQUALOO",      None);
    NEqualSS      = (0x0C, 0x23, "NEQUALSS",      None);
    NEqualTT      = (0x0C, 0x24, "NEQUALTT",      Size);
    NEqualEffEff  = (0x0C, 0x30, "NEQUALEFFEFF",  None);
    NEqualEvtEvt  = (0x0C, 0x31, "NEQUALEVTEVT",  None);
    NEqualLocLoc  = (0x0C, 0x32, "NEQUALLOCLOC",  None);
    NEqualTalTal  = (0x0C, 0x33, "NEQUALTALTAL",  None);
    GeqII         = (0x0D, 0x20, "GEQII",         None);
    GeqFF         = (0x0D, 0x21, "GEQFF",         None);
    GtII          = (0x0E, 0x20, "GTII",          None);
    GtFF          = (0x0E, 0x21, "GTFF",          None);
    LtII          = (0x0F, 0x20, "LTII",          None);
    LtFF          = (0x0F, 0x21, "LTFF",          None);
    LeqII         = (0x10, 0x20, "LEQII",         None);
    LeqFF         = (0x10, 0x21, "LEQFF",         None);
    ShLeftII      = (0x11, 0x20, "SHLEFTII",      None);
    ShRightII     = (0x12, 0x20, "SHRIGHTII",     None);
    UShRightII    = (0x13, 0x20, "USHRIGHTII",    None);
    AddII         = (0x14, 0x20, "ADDII",         None);
    AddFF         = (0x14, 0x21, "ADDFF",         None);
    AddSS         = (0x14, 0x23, "ADDSS",         None);
    AddIF         = (0x14, 0x25, "ADDIF",         None);
    AddFI         = (0x14, 0x26, "ADDFI",         None);
    AddVV         = (0x14, 0x3A, "ADDVV",         None);
    SubII         = (0x15, 0x20, "SUBII",         None);
    SubFF         = (0x15, 0x21, "SUBFF",         None);
    SubIF         = (0x15, 0x25, "SUBIF",         None);
    SubFI         = (0x15, 0x26, "SUBFI",         None);
    SubVV         = (0x15, 0x3A, "SUBVV",         None);
    MulII         = (0x16, 0x20, "MULII",         None);
    MulFF         = (0x16, 0x21, "MULFF",         None);
    MulIF         = (0x16, 0x25, "MULIF",         None);
    MulFI         = (0x16, 0x26, "MULFI",         None);
    MulVF         = (0x16, 0x3B, "MULVF",         None);
    MulFV         = (0x16, 0x3C, "MULFV",         None);
    DivII         = (0x17, 0x20, "DIVII",         None);
    DivFF         = (0x17, 0x21, "DIVFF",         None);
    DivIF         = (0x17, 0x25, "DIVIF",         None);
    DivFI         = (0x17, 0x26, "DIVFI",         None);
    DivVF         = (0x17, 0x3B, "DIVVF",         None);
    DivFV         = (0x17, 0x3C, "DIVFV",         None);
    ModII         = (0x18, 0x20, "MODII",         None);
    NegI          = (0x19, 0x03, "NEGI",          None);
    NegF          = (0x19, 0x04, "NEGF",          None);
    CompI         = (0x1A, 0x03, "COMPI",         None);
    MovSp         = (0x1B, 0x00, "MOVSP",         Offset);
    Jmp           = (0x1D, 0x00, "JMP",           Jump);
    Jsr           = (0x1E, 0x00, "JSR",           Jump);
    Jz            = (0x1F, 0x00, "JZ",            Jump);
    Retn          = (0x20, 0x00, "RETN",          None);
    Destruct      = (0x21, 0x01, "DESTRUCT",      Destruct);
    NotI          = (0x22, 0x03, "NOTI",          None);
    DecISp        = (0x23, 0x03, "DECISP",        Offset);
    IncISp        = (0x24, 0x03, "INCISP",        Offset);
    Jnz           = (0x25, 0x00, "JNZ",           Jump);
    CpDownBp      = (0x26, 0x01, "CPDOWNBP",      Stack);
    CpTopBp       = (0x27, 0x01, "CPTOPBP",       Stack);
    DecIBp        = (0x28, 0x03, "DECIBP",        Offset);
    IncIBp        = (0x29, 0x03, "INCIBP",        Offset);
    SaveBp        = (0x2A, 0x00, "SAVEBP",        None);
    RestoreBp     = (0x2B, 0x00, "RESTOREBP",     None);
    StoreState    = (0x2C, 0x10, "STORE_STATE",   StoreState);
    Nop           = (0x2D, 0x00, "NOP",           None);
}

impl Opcode {
    /// True for the four relative jumps (`JMP`, `JSR`, `JZ`, `JNZ`).
    #[must_use]
    pub const fn is_jump(self) -> bool {
        matches!(self.operand_kind(), OperandKind::Jump)
    }

    /// True when execution can continue with the next instruction
    /// (everything except `JMP` and `RETN`).
    #[must_use]
    pub const fn falls_through(self) -> bool {
        !matches!(self, Self::Jmp | Self::Retn)
    }

    /// For `STORE_STATE`: the distance from the start of the instruction to
    /// the point where the stored state resumes. The type byte of the
    /// instruction (0x10) is that distance: the instruction is 10 bytes long
    /// and is followed by the 6-byte `JMP` that skips the stored block.
    #[must_use]
    pub const fn resume_distance(self) -> Option<u32> {
        match self {
            Self::StoreState => Some(0x10),
            _ => None,
        }
    }
}

impl fmt::Display for Opcode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.mnemonic())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn table_is_sorted_and_unique_by_bytes() {
        let mut seen = BTreeSet::new();
        let mut prev = (0u8, 0u8);
        for (i, op) in Opcode::ALL.iter().enumerate() {
            let b = op.bytes();
            assert!(i == 0 || b > prev, "{op} out of order");
            assert!(seen.insert(b));
            prev = b;
        }
    }

    #[test]
    fn bytes_round_trip_for_every_pair() {
        for a in 0..=255u8 {
            for t in 0..=255u8 {
                if let Some(op) = Opcode::from_bytes(a, t) {
                    assert_eq!(op.bytes(), (a, t));
                }
            }
        }
        for &op in Opcode::ALL {
            let (a, t) = op.bytes();
            assert_eq!(Opcode::from_bytes(a, t), Some(op));
        }
    }

    #[test]
    fn mnemonics_are_unique() {
        let names: BTreeSet<&str> = Opcode::ALL.iter().map(|o| o.mnemonic()).collect();
        assert_eq!(names.len(), Opcode::ALL.len());
    }

    #[test]
    fn jumps_and_fallthrough() {
        let jumps: Vec<_> = Opcode::ALL.iter().filter(|o| o.is_jump()).collect();
        assert_eq!(jumps.len(), 4);
        assert!(!Opcode::Jmp.falls_through());
        assert!(!Opcode::Retn.falls_through());
        assert!(Opcode::Jsr.falls_through());
        assert!(Opcode::Jz.falls_through());
        assert_eq!(Opcode::StoreState.resume_distance(), Some(16));
    }
}
