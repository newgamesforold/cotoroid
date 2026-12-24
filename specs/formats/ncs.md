<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# NCS (compiled NWScript)

Implementation: `crates/cotoroid-formats/src/ncs/` (`opcode.rs` the instruction table, `mod.rs` decoder and encoder, `flow.rs` control-flow checks, subroutines and basic blocks, `disasm.rs` the disassembler).
Engine-action registry: `crates/cotoroid-ncs/` (see section 9 and ADR-0009).
Tests: `crates/cotoroid-formats/tests/ncs.rs`, `apps/cotoroid-cli/tests/ncs_cli.rs`, `apps/cotoroid-cli/tests/t1_ncs.rs` (local only).
Fuzz targets: `fuzz/fuzz_targets/ncs.rs` and `nss.rs`.

An NCS file is the compiled form of an NWScript (`.nss`): a flat run of stack-machine instructions for the engine's script VM. KotOR I ships roughly 1,800 of them in `scripts.bif` and about 21,000 more in module `_s.rim` capsules and in K1CP's `modules/*.mod`. This file specifies the byte layout and what the decoder accepts. The VM semantics (what each instruction does to the stack) are only summarised in section 7; they are specified in `specs/ncs-vm.md` (ADR-0011).

## 1. References

Pinned commits (all under `<lab>/tools/`, read-only):

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/aurora/nwscript/ncsfile.cpp`, `ncsfile.h` (header check, opcode table, `o_*` handlers) |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/script/format/ncsreader.cpp`, `ncswriter.cpp`; `include/reone/script/types.h` (`ByteCode`, `InstructionQualifier`, `InstructionType`) |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/nwscript/parseNcsInstruction.ts` (operand layout), `NWScriptOPCodes.ts`, `NWScriptInstructionInfo.ts`, `NWScriptInstructionSet.ts` (`CALL_JMP`, `CALL_STORE_STATE`) |
| PyKotor (oracle only, licence unclear; no code copied) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/resource/formats/ncs/io_ncs.py`, `ncs_data.py` |

No code was ported; `THIRD_PARTY.md` has no row for this format. The decoder is an original implementation from the layout the three GPL references agree on. The instruction table is a list of facts (byte values) that all three references share; where they differ the difference is recorded in section 8.

## 2. Header

13 bytes, all integers big-endian. The first instruction starts at offset 13.

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | signature | `NCS ` (`4E 43 53 20`) |
| 4 | 4 | version | `V1.0` |
| 8 | 1 | size marker | `0x42`. KotOR.js treats it as the pseudo-instruction `T` followed by a 4-byte operand; xoreos and reone check the value. |
| 9 | 4 | declared size | `u32`, the length of the whole file including these 13 bytes |

Reader rules (this crate):

* The input must be at least 13 bytes, start with `NCS V1.0`, have `0x42` at offset 8, and declare a size `D` with `13 <= D <= input length`. Otherwise `NcsError::{TruncatedHeader, BadSignature, UnsupportedVersion, BadSizeMarker, BadDeclaredSize}`. Inputs above `MAX_NCS_SIZE` (4 MiB; the largest shipped script is 92,869 bytes) are `TooLarge`.
* The instruction stream is `input[13..D]` and the instructions must exactly fill it; an instruction that runs past `D` is `TruncatedInstruction`/`TruncatedOpcode`.
* Bytes after `D` are kept in `Ncs::trailing` and written back, so the round trip stays byte exact. None of the 23,486 K1CP scripts or 12,893 vanilla scripts has any (declared size equals file size everywhere). xoreos only warns about a declared size below the stream size, and PyKotor ignores the field and reads to the end of the file; this crate does neither.
* The encoder writes the declared size as `13 +` the length of the instructions; it never reads a stored size.

## 3. Instruction encoding

Every instruction is an **opcode byte**, a **type byte** and operands. The (opcode, type) pair selects the layout; the decoder accepts exactly the 94 pairs below (the union of what xoreos, reone, KotOR.js and PyKotor decode for KotOR I) and reports any other pair as `NcsError::UnknownOpcode { offset, opcode, type_byte }`.

Operand layouts (all big-endian):

| Kind | Bytes | Used by |
|---|---|---|
| none | 0 | most instructions |
| stack | `i32` offset, `u16` size | `CPDOWNSP`, `CPTOPSP`, `CPDOWNBP`, `CPTOPBP` |
| int | `i32` | `CONSTI` |
| float | `f32` (IEEE-754 bits, kept as `u32`) | `CONSTF` |
| string | `u16` length, then that many raw bytes | `CONSTS` |
| object | `i32` | `CONSTO` |
| action | `u16` routine id, `u8` argument count | `ACTION` |
| size | `u16` size in bytes | `EQUALTT`, `NEQUALTT` |
| offset | `i32` | `MOVSP`, `DECISP`, `INCISP`, `DECIBP`, `INCIBP` |
| jump | `i32` distance from the start of the jump instruction | `JMP`, `JSR`, `JZ`, `JNZ` |
| destruct | `u16` size, `i16` offset, `u16` size to keep | `DESTRUCT` |
| store state | `u32` base-pointer bytes, `u32` stack bytes | `STORE_STATE` |

Type bytes (the second byte of the pair; unary instructions use a single type, binary ones a pair):

| Byte | Meaning | Byte | Meaning |
|---|---|---|---|
| `0x00` | none (instructions without a type) | `0x20` | int, int |
| `0x01` | direct (stack-copy instructions, `DESTRUCT`) | `0x21` | float, float |
| `0x03` | int | `0x22` | object, object |
| `0x04` | float | `0x23` | string, string |
| `0x05` | string | `0x24` | structure, structure (`EQUALTT`, `NEQUALTT`) |
| `0x06` | object | `0x25` | int, float |
| `0x10` | effect (`STORE_STATE` also uses `0x10`, see section 6) | `0x26` | float, int |
| `0x11` | event | `0x30` | effect, effect |
| `0x12` | location | `0x31` | event, event |
| `0x13` | talent | `0x32` | location, location |
| | | `0x33` | talent, talent |
| | | `0x3A` | vector, vector |
| | | `0x3B` | vector, float |
| | | `0x3C` | float, vector |

KotOR I has exactly four engine types (effect, event, location, talent). The type bytes `0x14`, `0x15` (further engine types), `0x34`, `0x35`, the array types `0x40` to `0x55`, the resource type `0x60`, and the opcodes `0x30` to `0x39` (array and reference instructions in xoreos's table) belong to other games of the family and are **not accepted**.

The decoded table, with the number of instructions of each kind found in the reference installs (all scripts in all containers, shadowed copies included; counts from `cotoroid-cli ncs scan`). Pairs with 0 in both columns are accepted because the references decode them, not because KotOR I content uses them.

| Mnemonic | Opcode / type | Operands | vanilla | K1CP |
|---|---|---|---:|---:|
| CPDOWNSP | `0x01` / `0x01` | i32 offset, u16 size | 702988 | 1328561 |
| RSADDI | `0x02` / `0x03` | none | 547170 | 1024448 |
| RSADDF | `0x02` / `0x04` | none | 5003 | 9734 |
| RSADDS | `0x02` / `0x05` | none | 25774 | 48322 |
| RSADDO | `0x02` / `0x06` | none | 26548 | 53505 |
| RSADDEFF | `0x02` / `0x10` | none | 989 | 1702 |
| RSADDEVT | `0x02` / `0x11` | none | 36 | 72 |
| RSADDLOC | `0x02` / `0x12` | none | 659 | 1922 |
| RSADDTAL | `0x02` / `0x13` | none | 15023 | 29193 |
| CPTOPSP | `0x03` / `0x01` | i32 offset, u16 size | 605420 | 1163457 |
| CONSTI | `0x04` / `0x03` | i32 | 879951 | 1662036 |
| CONSTF | `0x04` / `0x04` | f32 | 53012 | 106377 |
| CONSTS | `0x04` / `0x05` | u16 length, bytes | 131381 | 247812 |
| CONSTO | `0x04` / `0x06` | i32 | 102784 | 199681 |
| ACTION | `0x05` / `0x00` | u16 routine, u8 argc | 341906 | 661109 |
| LOGANDII | `0x06` / `0x20` | none | 66880 | 126995 |
| LOGORII | `0x07` / `0x20` | none | 48493 | 93374 |
| INCORII | `0x08` / `0x20` | none | 41 | 50 |
| EXCORII | `0x09` / `0x20` | none | 0 | 0 |
| BOOLANDII | `0x0a` / `0x20` | none | 12 | 34 |
| EQUALII | `0x0b` / `0x20` | none | 170363 | 328689 |
| EQUALFF | `0x0b` / `0x21` | none | 4 | 4 |
| EQUALOO | `0x0b` / `0x22` | none | 915 | 1735 |
| EQUALSS | `0x0b` / `0x23` | none | 627 | 1271 |
| EQUALTT | `0x0b` / `0x24` | u16 size | 0 | 0 |
| EQUALEFFEFF | `0x0b` / `0x30` | none | 0 | 0 |
| EQUALEVTEVT | `0x0b` / `0x31` | none | 0 | 0 |
| EQUALLOCLOC | `0x0b` / `0x32` | none | 0 | 0 |
| EQUALTALTAL | `0x0b` / `0x33` | none | 0 | 0 |
| NEQUALII | `0x0c` / `0x20` | none | 7262 | 13924 |
| NEQUALFF | `0x0c` / `0x21` | none | 0 | 1 |
| NEQUALOO | `0x0c` / `0x22` | none | 541 | 1048 |
| NEQUALSS | `0x0c` / `0x23` | none | 5558 | 10774 |
| NEQUALTT | `0x0c` / `0x24` | u16 size | 1 | 2 |
| NEQUALEFFEFF | `0x0c` / `0x30` | none | 0 | 0 |
| NEQUALEVTEVT | `0x0c` / `0x31` | none | 0 | 0 |
| NEQUALLOCLOC | `0x0c` / `0x32` | none | 1 | 2 |
| NEQUALTALTAL | `0x0c` / `0x33` | none | 0 | 0 |
| GEQII | `0x0d` / `0x20` | none | 2996 | 5523 |
| GEQFF | `0x0d` / `0x21` | none | 6 | 10 |
| GTII | `0x0e` / `0x20` | none | 19589 | 37649 |
| GTFF | `0x0e` / `0x21` | none | 1522 | 2896 |
| LTII | `0x0f` / `0x20` | none | 9244 | 17744 |
| LTFF | `0x0f` / `0x21` | none | 3063 | 5919 |
| LEQII | `0x10` / `0x20` | none | 4646 | 9264 |
| LEQFF | `0x10` / `0x21` | none | 1355 | 2554 |
| SHLEFTII | `0x11` / `0x20` | none | 1 | 4 |
| SHRIGHTII | `0x12` / `0x20` | none | 0 | 0 |
| USHRIGHTII | `0x13` / `0x20` | none | 0 | 0 |
| ADDII | `0x14` / `0x20` | none | 8157 | 14569 |
| ADDFF | `0x14` / `0x21` | none | 299 | 680 |
| ADDSS | `0x14` / `0x23` | none | 32240 | 60909 |
| ADDIF | `0x14` / `0x25` | none | 72 | 144 |
| ADDFI | `0x14` / `0x26` | none | 22 | 23 |
| ADDVV | `0x14` / `0x3a` | none | 0 | 2 |
| SUBII | `0x15` / `0x20` | none | 2202 | 4179 |
| SUBFF | `0x15` / `0x21` | none | 41 | 55 |
| SUBIF | `0x15` / `0x25` | none | 0 | 0 |
| SUBFI | `0x15` / `0x26` | none | 12 | 12 |
| SUBVV | `0x15` / `0x3a` | none | 0 | 0 |
| MULII | `0x16` / `0x20` | none | 2729 | 5060 |
| MULFF | `0x16` / `0x21` | none | 198 | 347 |
| MULIF | `0x16` / `0x25` | none | 161 | 322 |
| MULFI | `0x16` / `0x26` | none | 18 | 21 |
| MULVF | `0x16` / `0x3b` | none | 0 | 0 |
| MULFV | `0x16` / `0x3c` | none | 0 | 0 |
| DIVII | `0x17` / `0x20` | none | 109 | 136 |
| DIVFF | `0x17` / `0x21` | none | 1908 | 3634 |
| DIVIF | `0x17` / `0x25` | none | 10 | 12 |
| DIVFI | `0x17` / `0x26` | none | 0 | 0 |
| DIVVF | `0x17` / `0x3b` | none | 0 | 0 |
| DIVFV | `0x17` / `0x3c` | none | 0 | 0 |
| MODII | `0x18` / `0x20` | none | 2 | 2 |
| NEGI | `0x19` / `0x03` | none | 23949 | 45797 |
| NEGF | `0x19` / `0x04` | none | 40 | 265 |
| COMPI | `0x1a` / `0x03` | none | 0 | 0 |
| MOVSP | `0x1b` / `0x00` | i32 | 863642 | 1640198 |
| JMP | `0x1d` / `0x00` | i32 distance | 307930 | 596150 |
| JSR | `0x1e` / `0x00` | i32 distance | 148126 | 280616 |
| JZ | `0x1f` / `0x00` | i32 distance | 358091 | 686917 |
| RETN | `0x20` / `0x00` | none | 80700 | 155849 |
| DESTRUCT | `0x21` / `0x01` | u16, i16, u16 | 2500 | 4900 |
| NOTI | `0x22` / `0x03` | none | 14018 | 28096 |
| DECISP | `0x23` / `0x03` | i32 | 11185 | 21716 |
| INCISP | `0x24` / `0x03` | i32 | 11297 | 22411 |
| JNZ | `0x25` / `0x00` | i32 distance | 22885 | 45660 |
| CPDOWNBP | `0x26` / `0x01` | i32 offset, u16 size | 2608 | 4842 |
| CPTOPBP | `0x27` / `0x01` | i32 offset, u16 size | 76265 | 146674 |
| DECIBP | `0x28` / `0x03` | i32 | 0 | 0 |
| INCIBP | `0x29` / `0x03` | i32 | 0 | 0 |
| SAVEBP | `0x2a` / `0x00` | none | 4561 | 8582 |
| RESTOREBP | `0x2b` / `0x00` | none | 4561 | 8582 |
| STORE_STATE | `0x2c` / `0x10` | u32, u32 | 17898 | 37265 |
| NOP | `0x2d` / `0x00` | none | 0 | 0 |

Mnemonics follow reone/PyKotor (`CONSTI`, `EQUALTT`, ...); `STORE_STATE` keeps its underscore as in xoreos and KotOR.js.

## 4. Jumps and subroutines

* `JMP`, `JSR`, `JZ`, `JNZ` carry a signed 32-bit distance. **The target is the offset of the jump instruction plus the distance** (so a distance of 6, the length of the instruction, is the next instruction; negative distances jump back). All four agree: xoreos skips `offset - 6` after reading the 6-byte instruction, reone computes `ins.offset + ins.jumpOffset`, KotOR.js `instruction.address + instruction.offset`, and PyKotor `read + position - 6`.
* `JZ` and `JNZ` pop an int and jump when it is zero / non-zero; otherwise execution falls through. `JSR` pushes the offset of the next instruction as a return address and jumps; `RETN` returns to it (xoreos `o_jsr`, `o_retn`). `JMP` never falls through, nor does `RETN`.
* Control-flow rule checked by `Ncs::check_flow`: every target must be the start of an instruction inside the script (`13 <= target < declared size`). The two violations are `FlowErrorKind::OutsideScript` and `FlowErrorKind::NotInstructionStart`. A jump to the end offset (one past the last instruction) is a violation. Decoding does not check this, so a scan can tell a malformed byte stream from a malformed program.
* **T1:** over 12,893 vanilla and 23,486 K1CP scripts (5,780,200 and 11,022,024 instructions) there is **no** invalid jump target. A wrong target semantics would have broken most of them, so this is also the evidence for the rule above.
* Subroutines: `Ncs::subroutines` splits the script at its entry points: the first instruction, every `JSR` target, and every stored-state resume point (section 6). T1: the number of subroutines equals the number of `RETN` instructions in both profiles (80,700 and 155,849), i.e. every subroutine ends in exactly one `RETN`. `Ncs::basic_blocks` splits further at jump targets and after jumps and `RETN`; a `JSR` block continues with its fall-through only.

## 5. `ACTION`

`ACTION` (`0x05`/`0x00`) calls an engine routine: `u16` routine id, `u8` argument count. The id is the position of the routine's prototype in the profile's `nwscript.nss` (section 9). The count is the number of arguments the compiler supplied; xoreos requires it to lie between the number of parameters without defaults and the number of parameters, and counts a vector argument once (three float cells). The arguments are on the stack in reverse order; the routine pops them and pushes its return value. A parameter of type `action` is not on the stack: it takes the state saved by the preceding `STORE_STATE` (section 6).

T1 (winning scripts only, so a shadowed script is not counted twice): 353,806 `ACTION` call sites in K1CP and 336,059 in vanilla, none with an id outside the 772-routine registry. The argument count equals the declared parameter count at 352,770 K1CP sites (334,867 vanilla). At 1,020 K1CP sites (1,176 vanilla) it is smaller: **the compiler omits trailing arguments that have a default and the engine fills them in**, so the VM needs the registry's default values (the parser keeps them). The remaining 16 sites are the same 16 in both profiles and lie outside `required..=declared`: four routines are called with one argument more or fewer than the shipped `nwscript.nss` declares (so those scripts were compiled against a slightly different prototype). The dispatcher must take the count from the instruction, not from the registry.

## 6. `STORE_STATE`

`STORE_STATE` (`0x2C`/`0x10`) has two `u32` operands: the number of bytes of the base-pointer area and of the stack to save (xoreos: `sizeBP` first, then `sizeSP`; KotOR.js: `bpOffset`, `spOffset`; reone: `size`, `sizeLocals`). It builds the "action" value that `DelayCommand`, `AssignCommand` and similar routines take: the VM saves that much stack and the address where execution later resumes.

The type byte `0x10` is also the distance from the start of the instruction to the resume point (xoreos: `state.offset = pos - 10 + type`). The compiler always emits the same shape:

```
STORE_STATE bp sp      ; 10 bytes
JMP  over              ; 6 bytes, skips the stored block
<stored block>         ; resume point = start of STORE_STATE + 16
...
RETN
over:
```

KotOR.js resumes at "the instruction after the instruction after `STORE_STATE`", the same address. **T1: all 17,898 vanilla and 37,265 K1CP `STORE_STATE` instructions are followed by a `JMP` and the instruction after that `JMP` starts at `STORE_STATE + 16`.** `Opcode::resume_distance` encodes the 16, and the subroutine finder treats each resume point as a subroutine entry.

`STORE_STATEALL` (opcode `0x1C`) is an obsolete NWN instruction: xoreos stubs it ("supposedly obsolete"), KotOR.js names it and does nothing, reone and PyKotor do not know it. It occurs in no shipped script and **is not accepted**.

## 7. Stack and base pointer (summary for the VM)

All stack cells are 4 bytes (int, float, object, string handle, and each engine type); a vector is three float cells (12 bytes); a structure is the sum of its members. The offsets in `CPDOWNSP`, `CPTOPSP`, `MOVSP`, `DECISP` and `INCISP` are byte offsets relative to the stack pointer (negative: below the top); in the `...BP` forms relative to the base pointer.

| Instruction | Summary (from the references) |
|---|---|
| `CPDOWNSP off, n` | copy the top `n` bytes down to `SP + off`; `SP` unchanged |
| `CPTOPSP off, n` | push a copy of `n` bytes found at `SP + off` |
| `CPDOWNBP off, n`, `CPTOPBP off, n` | the same relative to the base pointer (xoreos subtracts 4 from `off`) |
| `RSADD*` | push an empty cell of the type (initial value zero / empty string / invalid object) |
| `CONST*` | push the constant |
| `MOVSP n` | move the stack pointer by the byte offset `n` (normally negative: discard `-n` bytes) |
| `DECISP off`, `INCISP off`, `DECIBP`, `INCIBP` | decrement / increment the int at `SP + off` / `BP + off` |
| `DESTRUCT size, off, keep` | remove `size` bytes from the top of the stack but keep `keep` bytes found at `off` inside that region |
| `SAVEBP`, `RESTOREBP` | push `BP` and set `BP = SP`; pop and restore `BP` (global variable frame) |
| binary operators (`ADD*`, `SUB*`, `MUL*`, `DIV*`, `MODII`, comparisons, `LOGAND*`, `LOGOR*`, `INCOR*`, `EXCOR*`, `BOOLAND*`, shifts) | pop two operands, push the result; the type pair says which cells |
| `EQUALTT size`, `NEQUALTT size` | compare two structures (or vectors) of `size` bytes |
| `NEGI`, `NEGF`, `COMPI`, `NOTI` | unary on the top cell |

The exact behaviours (operand order, division by zero, the effect of `SHRIGHTII` versus `USHRIGHTII`) are decided in `specs/ncs-vm.md` and ADR-0011; they are not needed for the decoder. One correction to the table above: `CPDOWNBP`/`CPTOPBP` offsets are relative to a base pointer that points at the saved-BP cell, so `-4` is the topmost global; xoreos's subtraction of 4 is an artefact of its own base-pointer convention.

## 8. Where the references differ

| Point | xoreos | reone | KotOR.js | PyKotor (oracle) | Decision |
|---|---|---|---|---|---|
| `CONSTO` operand | `u32` | `i32` | `i32` | `u16` | `i32` (4 bytes). 199,681 `CONSTO` instructions in K1CP all decode and keep every jump target valid, which a 2-byte operand would break. PyKotor's reader fails with "0 is not a valid NCSByteCode" (a desync) on a synthetic script holding one 4-byte `CONSTO`. |
| `EQUALTT`/`NEQUALTT` size | `u16` | `u16` | `u16` | reads nothing (a bug: it appends the method object) | `u16`. T1: 2 `NEQUALTT` in K1CP (4 bytes each), all jumps valid. PyKotor fails on a synthetic `NEQUALTT` the same way. |
| `CPDOWNSP` size | `i16` | `u16` | `i16` | `u16` | kept as `u16`; values are small. The bytes are identical either way. |
| `DESTRUCT` fields | three `i16` | `u16`, `i16`, `u16` | three `i16` | `u16`, `i16`, `u16` | `u16`, `i16`, `u16` (a size cannot be negative). |
| `NOP` | opcode `0x2D` (no type check) | `NOP2` = `0x2D`/`0x00`; also `NOP` = `0x00`/`0x0C` | `NOP` = `0x2D` | `NOP` = `0x2D`/`0x00` | `0x2D`/`0x00` only. Never seen in content. |
| `STORE_STATEALL` `0x1C` | stub | absent | stub | absent | not accepted (section 6). |
| Declared size | must not exceed the stream; below it only a warning | loops while `offset < length` | `T` operand | ignored | see section 2. |
| Array opcodes `0x30`...`0x39`, types `0x40`+ | present (Dragon Age) | absent | absent | absent | not accepted. |

## 9. Action registry

The routine ids in `ACTION` index the prototypes of the profile's own `nwscript.nss`. The file is a resource (`nwscript.nss`, type `nss` 2009) in `scripts.bif`; `resources trace nwscript.nss` shows the identical 216,650-byte file (SHA-256 prefix `13e64e3d`) as the only candidate in both profiles. Neither K1CP nor its 1.10.1 hotfix ships another one, so both profiles have one registry.

### 9.1 Routine ids are declaration order

**A routine's id is its 0-based position among the prototypes in the file**, counting prototypes only (not constants, `#define` lines or comments). Verification (`cotoroid-cli ncs actions --json` against the reference sources at the commits of section 1, compared name by name and, where the reference lists them, by return and parameter types):

| Reference | Source of its table | Result for the 772 ids |
|---|---|---|
| xoreos | `src/engines/kotor/script/function_tables.h`, `kFunctionPointers` (explicit id column) | **772 of 772 names equal** |
| KotOR.js | `src/nwscript/NWScriptDefK1.ts`, object keyed by id with `name`, `type`, `args` | **772 of 772 names equal, 772 of 772 return/parameter type lists equal** |
| reone | `src/libs/game/script/routine/impl/main.cpp`, `registerMainKotorRoutines` (`insert(id, name, ret, args, fn)`; only the routines reone implements are listed) | 553 registered; **552 equal in name and types**; 1 differs in spelling only (id 722, a different name for the same slot) |

The registry has 772 routines with contiguous ids `0..=771`. This check was done with a throw-away script outside the repository; the three tables are not copied into it. The same 772 figure is asserted by the T1 test through `ActionRegistry`.

### 9.2 What the parser reads

The declaration subset of the file, as observed (CRLF line endings; free-form spacing):

* whole-line `//` comments and blank lines (ignored, never stored);
* five `#define NAME ...` lines (ignored);
* constants `type NAME = literal;`: 1,490 in the shipped file (1,478 int, 11 float, 1 string); literals are decimal ints (possibly negative), floats (with or without the `f` suffix), strings, other constants' names, or `[x,y,z]` vectors;
* prototypes `type Name(type name [= default], ...);`: 772, with at most 12 parameters, defaults that are literals, constant names or vectors, and return and parameter types `void int float string object vector effect event location talent action`. One prototype spells two parameter types as `INT` and `OBJECT_ID`; the parser accepts exactly those two aliases.

Details of the grammar, limits and errors are in `crates/cotoroid-ncs/src/nss.rs`. The registry is rebuilt from the profile at run time and never committed; its SHA-256 fingerprint identifies the source (ADR-0009).

## 10. Reader and writer rules (this crate)

* **Lossless.** `Ncs::to_bytes(Ncs::parse(x)?) == x` for every input that parses; strings stay raw bytes, floats stay IEEE bit patterns (so NaN payloads survive), and trailing bytes are kept.
* **Strict.** An unknown pair, a truncated instruction, a bad header or an oversized input is an error naming the offset; nothing is skipped or guessed.
* **No panics.** The reader works on a bounds-checked cursor, allocates in proportion to the input only, and is covered by proptest (arbitrary bytes, mutated valid scripts, truncation of every instruction) and the `ncs` fuzz target.
* **Assembler.** `Ncs::assemble` builds a script from `(Opcode, Operands)` pairs and assigns offsets; operands that do not match their opcode, strings above 65,535 bytes and scripts above the size limit are errors. It exists for tests and tools; there is no compiler.

### Disassembly text

`Ncs::disassemble(names)` prints one instruction per line (`  OOOOOOOO  MNEMONIC operands`), a label line before every subroutine entry (`sub_<offset>:`) and jump target (`L_<offset>:`), jump operands as labels, strings quoted with `\xNN` for bytes outside printable ASCII, floats in Rust's shortest round-trip form, and `ACTION <id> [<name>] argc=<n>` when a name source is supplied. The format is a function of the instruction list only. `cotoroid-cli inspect ncs <file> --disasm` prints it; it is a developer tool.

## 11. Results on the reference installs

`cotoroid-cli ncs scan` decodes every NCS in every container of a profile (Override, module capsules including the `.rim` files a `.mod` shadows, global rims, chitin), re-encodes it and compares the bytes.

| | vanilla | K1CP |
|---|---|---|
| Containers opened | 401 | 495 |
| NCS scripts | 12,893 | 23,486 |
| Decoded / failed | 12,893 / 0 | 23,486 / 0 |
| Byte-exact round trip | 12,893 | 23,486 |
| Scripts with a bad jump | 0 | 0 |
| Instructions | 5,780,200 | 11,022,024 |
| Distinct (opcode, type) pairs seen | 70 of 94 | 72 of 94 |
| Largest script | 92,832 bytes | 92,869 bytes |

**PyKotor cross-check** (`tooling/crosscheck/ncs_crosscheck.py`, run with `uv run`): `ncs scan --listing` writes SHA-256, size and instruction count per distinct script; the script reads the NCS resources of the install with PyKotor (all chitin scripts, loose Override files, 8 sampled module capsules) and decodes them with PyKotor's `NCSBinaryReader`. Vanilla: 1,776 distinct scripts compared, PyKotor decodes 1,400 and **the instruction count equals ours in all 1,400**; the other 376 fail inside PyKotor with "0 is not a valid NCSByteCode". K1CP: 2,091 compared, 1,648 decoded and **all 1,648 equal**; 443 PyKotor failures of the same kind. No script is missing from our listing. The failures are PyKotor's own: it reads `CONSTO` as 2 bytes and `EQUALTT`/`NEQUALTT` without their size (section 8, confirmed with synthetic scripts), so any script containing either desyncs. They are not evidence against the table.

The scan reports a per-layer split, an opcode histogram and a frequency report.

## 12. Open points

* **VM semantics** (section 7) are specified in `specs/ncs-vm.md`; the points content cannot decide are listed there.
* **16 call sites** pass an argument count that differs from the shipped prototype (section 5). Which prototype the scripts were compiled against is unknown; the VM trusts the instruction (zero-fills or pops the difference, `specs/ncs-vm.md` section 7). Under the stub host the VM reached call sites of three of the four routines: `AddPartyMember` with 1 argument and `ActionBarkString` with 2 abort at the argument type check, `StartCreditSequence` with 2 completes.
* **Unseen table entries** (22 pairs in K1CP, for example `EQUALTT`, `SHRIGHTII`, `COMPI`, `DECIBP`, the effect/event/talent equality tests) are accepted because the references decode them. If a later mod contains a pair outside the table the decoder reports it with its offset and the table is extended by an update to this file.
