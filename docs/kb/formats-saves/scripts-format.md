<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Compiled scripts (NCS)

Area: formats and saves
Games: KotOR I Confirmed, KotOR II partial (header, opcode range and routine table Provisional)
Last reviewed: 2026-12-19

All game logic that content drives runs as scripts. A script is written in NWScript (`.nss`), compiled to an NCS file, and run by the engine's script virtual machine. An NCS file is a flat run of stack-machine instructions. This page describes the bytes: header, instruction encoding, operand layouts, how a call to an engine routine is encoded, and how the two games differ. What each instruction does at run time is in [script VM](../scripts-dialogue/script-vm.md). The routines themselves are in [engine actions](../scripts-dialogue/engine-actions.md).

## Summary

- An NCS file has a 13-byte header (all integers big-endian), then instructions up to the size the header declares.
- Each instruction pairs an opcode byte with a type byte and then has its operands. The pair decides the operand layout.
- Jumps and calls hold a signed distance counted from where that instruction begins.
- An engine routine is called by `ACTION` with a 16-bit routine number and an 8-bit argument count. The number is the routine's position among the prototypes in the game's own `nwscript.nss`.
- `STORE_STATE` builds the saved state that delayed and assigned actions need. The compiler always emits it in one fixed shape.
- KotOR II uses the same header and the same opcode range. Its routine table is larger and shifts a few numbers.

## KotOR I

### Header

| Offset | Size | Field | Rule |
| --- | --- | --- | --- |
| 0 | 4 | signature | The bytes `NCS ` |
| 4 | 4 | version | The bytes `V1.0` |
| 8 | 1 | size marker | `0x42` (the letter `B`) |
| 9 | 4 | declared size | Big-endian; the length of the whole file, header included |

The first instruction starts at offset 13. The instructions fill exactly the bytes from 13 up to the declared size.

Status: Confirmed (content structure; xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03` agree). Every shipped script has a declared size equal to its file size, so no shipped script has trailing bytes. xoreos only warns when the declared size is smaller than the stream; PyKotor `5b7fb9c6` disregards the field and consumes the whole file. The largest shipped script is under 100 KB.

### Instruction encoding

Each instruction begins with one opcode byte and one type byte, followed by big-endian operands.

| Operand kind | Bytes | Used by |
| --- | --- | --- |
| none | 0 | most instructions |
| stack | 4-byte signed offset, 2-byte size | the four stack-copy instructions (`CPDOWNSP`, `CPTOPSP`, `CPDOWNBP`, `CPTOPBP`) |
| int | 4-byte signed | `CONSTI` |
| float | 4 bytes, IEEE-754 bits | `CONSTF` |
| string | 2-byte length, then that many raw bytes | `CONSTS` |
| object | 4-byte signed | `CONSTO` |
| action | 2-byte routine number, 1-byte argument count | `ACTION` |
| size | 2-byte size in bytes | `EQUALTT`, `NEQUALTT` |
| offset | 4-byte signed | `MOVSP`, `DECISP`, `INCISP`, `DECIBP`, `INCIBP` |
| jump | 4-byte signed distance | `JMP`, `JSR`, `JZ`, `JNZ` |
| destruct | 2-byte size, 2-byte signed offset, 2-byte size to keep | `DESTRUCT` |
| store state | 4-byte base-pointer bytes, 4-byte stack bytes | `STORE_STATE` |

The type byte names the operand type or the pair of operand types:

| Byte | Meaning | Byte | Meaning |
| --- | --- | --- | --- |
| `0x00` | no type | `0x20` | int, int |
| `0x01` | direct (stack copy, `DESTRUCT`) | `0x21` | float, float |
| `0x03` | int | `0x22` | object, object |
| `0x04` | float | `0x23` | string, string |
| `0x05` | string | `0x24` | structure, structure |
| `0x06` | object | `0x25` | int, float |
| `0x10` | effect | `0x26` | float, int |
| `0x11` | event | `0x30` | effect, effect |
| `0x12` | location | `0x31` | event, event |
| `0x13` | talent | `0x32` | location, location |
| | | `0x33` | talent, talent |
| | | `0x3A` | vector, vector |
| | | `0x3B` | vector, float |
| | | `0x3C` | float, vector |

KotOR I knows four engine types only: effect, event, location and talent. Type bytes for further engine types, array types, a resource type and the opcodes of other games in the same engine family do not appear and are not valid KotOR I bytecode.

### Opcode groups

The opcode byte fixes the operation; the type byte fixes the operand type. Opcodes by group:

| Group | Opcodes (hex) | Notes |
| --- | --- | --- |
| Stack copy | `01` `CPDOWNSP`, `03` `CPTOPSP`, `26` `CPDOWNBP`, `27` `CPTOPBP` | Offset and size operands. |
| Reserve a cell | `02` `RSADD<type>` | One per type: int, float, string, object, effect, event, location, talent. |
| Push a constant | `04` `CONSTI`, `CONSTF`, `CONSTS`, `CONSTO` | |
| Engine call | `05` `ACTION` | Type byte `0x00`. |
| Logical and bitwise | `06` `LOGAND`, `07` `LOGOR`, `08` `INCOR`, `09` `EXCOR`, `0A` `BOOLAND` | Int, int. |
| Equality | `0B` `EQUAL`, `0C` `NEQUAL` | Int, float, object, string, structure, and the four engine types. |
| Comparison | `0D` `GEQ`, `0E` `GT`, `0F` `LT`, `10` `LEQ` | Int or float pairs. |
| Shifts | `11` `SHLEFT`, `12` `SHRIGHT`, `13` `USHRIGHT` | Int, int. |
| Arithmetic | `14` `ADD`, `15` `SUB`, `16` `MUL`, `17` `DIV`, `18` `MOD` | Mixed int and float pairs and vector forms; `MOD` only for ints; `ADD` also joins two strings. |
| Unary | `19` `NEG` (int, float), `1A` `COMP`, `22` `NOT` | |
| Stack pointer | `1B` `MOVSP`, `23` `DECISP`, `24` `INCISP`, `28` `DECIBP`, `29` `INCIBP` | |
| Control flow | `1D` `JMP`, `1E` `JSR`, `1F` `JZ`, `25` `JNZ`, `20` `RETN` | |
| Structure | `21` `DESTRUCT` | |
| Base pointer frame | `2A` `SAVEBP`, `2B` `RESTOREBP` | Used for the global variable frame. |
| Saved state | `2C` `STORE_STATE` | Type byte `0x10`. |
| No operation | `2D` `NOP` | Valid byte pair; never seen in shipped scripts. |

In all, 94 (opcode, type) pairs are valid KotOR I bytecode. About 70 of them occur in the base game's scripts, and K1CP content uses two more. The rest are accepted because the reference engines decode them. An opcode outside the table is a malformed script.

Mnemonics follow reone and PyKotor; `STORE_STATE` is written with an underscore, as in xoreos.

Status: Confirmed. Evidence: a decoder built from the layout the reference engines agree on decodes every shipped script in both the base and the patched profile, re-encodes it byte for byte, and finds every jump target valid; synthetic tests `every_opcode_type_pair_round_trips_alone`, `operand_byte_layouts_are_big_endian`, `unknown_and_truncated_instructions_name_the_offset`.

### Jumps and subroutines

- The four jump forms hold a 32-bit signed distance (6 bytes in all). Add it to the offset where the jump instruction starts to get the target. A distance of 6 therefore means the next instruction; a negative one goes backwards.
- `JZ` takes an int off the stack and jumps if it was zero. `JNZ` jumps if it was not zero. Otherwise both continue with the next instruction.
- `JSR` records the address that follows it as the return address, then jumps. `RETN` goes back to that address.
- `JMP` and `RETN` never continue to the next instruction.
- A valid target is always the first byte of an instruction within the script. None points at the end offset.
- A subroutine begins at the first instruction, at each `JSR` target and at each saved-state resume point (below). In the shipped scripts each subroutine has exactly one `RETN`, so the two counts are equal.

Status: Confirmed (content structure: all four references agree, and no shipped script has an invalid target; synthetic tests `control_flow_ok_and_subroutines_found`, `bad_jump_targets_are_typed_errors`).

### Calling an engine routine

`ACTION` holds a 16-bit routine number and an 8-bit argument count.

- The routine number is the 0-based position of the routine's prototype among all prototypes in the game's `nwscript.nss`. Constants, comments and `#define` lines do not count. Numbers are contiguous.
- Arguments are pushed last-to-first. The routine consumes them and leaves its result on the stack.
- An `action` parameter has no stack cells of its own; it uses the state captured by the `STORE_STATE` just ahead of the call.
- A vector argument counts once in the argument count and occupies three float cells.
- The count in the instruction is how many arguments the compiler actually emitted. Trailing arguments that have defaults are left out and supplied by the engine, so the count can be lower than the declared parameter count. A VM takes the count from the instruction, never from the routine's declaration.
- A very small number of call sites pass one more or one fewer argument than the shipped `nwscript.nss` declares for that routine. Which prototype those scripts were compiled against is Unknown.

`nwscript.nss` is a resource in the base game's script archive. The patched game does not replace it, so both KotOR I profiles share one routine table. The table has 772 routines, numbered 0 to 771. Three reference engines (xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03`) list the same names at the same numbers; reone lists only the routines it implements.

Status: Confirmed.

### `STORE_STATE`

`STORE_STATE` has two operands: how many bytes of the base-pointer area to keep and how many bytes of stack. Together with the resume address, they form the "action" argument that routines like `DelayCommand` and `AssignCommand` receive.

The compiler always emits this shape:

```
STORE_STATE bp sp       ; operands: 8 bytes, instruction: 10
JMP after               ; skips the deferred code (6 bytes)
<deferred code>         ; starts at STORE_STATE + 16
...
RETN
after:
```

In every shipped script a `JMP` follows each `STORE_STATE`, and the deferred code starts 16 bytes after the `STORE_STATE`. The type byte `0x10` happens to equal that offset to the end of the operands, so xoreos derives the resume address from it. A resume point is a subroutine entry. An obsolete `STORE_STATEALL` opcode (`1C`) from an older engine is absent from all shipped scripts and is not valid.

Status: Confirmed (content structure; synthetic test `store_state_resume_point_is_a_subroutine_entry`).

### Where references differ

| Point | What the references say | Resolution |
| --- | --- | --- |
| `CONSTO` operand | xoreos `u32`; reone `i32`; KotOR.js `i32`; PyKotor `u16` | 4 bytes. A 2-byte operand desynchronises almost every shipped script. |
| `EQUALTT` / `NEQUALTT` size | three references read 2 bytes; PyKotor reads nothing | 2 bytes. |
| `CPDOWNSP` size, `DESTRUCT` fields | signed in some references, unsigned in others | The bytes are identical for the values that occur. |
| `NOP` | one reference also uses `00 0C` | `2D 00` only. |

## KotOR II

### Same as KotOR I

- **Header.** The 13-byte header is the same: the signature `NCS `, `V1.0`, the marker `B`, a big-endian size. Status: Provisional (behaviour description).
- **Opcode range.** Valid opcodes are `01` to `2C`. Shipped KotOR II scripts use 36 distinct opcodes and 72 distinct (opcode, type) pairs and no opcode outside the KotOR I range. Status: Provisional (behaviour description). `NOP` (`2D`) is outside this range and occurs in no shipped script.
- **Engine types.** Four: effect, event, location, talent. Status: Provisional.
- **`ACTION` and `STORE_STATE`.** Read the same operands. Status: Provisional.

### Different: the script language and the routine table

| | KotOR I | KotOR II |
| --- | --- | --- |
| Routines | 772 (0 to 771) | 877 (0 to 876) |
| Constants | 1,490 | 1,805 |
| Engine types | 4 | 4 |

- **Numbers shift.** KotOR I's routines 768 to 771 (the movie routines and one door routine) sit at 805 to 808 in KotOR II. The door routine is renamed. The numbers 768 to 771 are four new routines, among them the script-parameter getter, a fade-until-script setter and an item-component getter. Routines 772 and up are new.
- **Trailing parameters.** Thirteen routines that exist in both games take extra trailing parameters with defaults in KotOR II. They are, by KotOR I number: 31 (create item), 82 (resurrection effect), 133 (death effect), 201 (adjust alignment), 204 (start conversation), 241 (destroy object), 320 (in combat), 354 (show upgrade screen), 428 and 429 (background music change by day and night), 671 (bark string), 712 (show party selection) and 733 (play movie).
- **Source includes.** Source `.nss` scripts that ship with KotOR II refer to 19 distinct include files (general-purpose libraries). Compiled scripts do not need them.

Because the compiler drops trailing defaults, a KotOR I script run under the KotOR II table, or the reverse, is not interchangeable. A VM must use the table of the game whose scripts it runs. Status: Provisional (behaviour description).

### Resources that are not bytecode

Provisional (behaviour description): a resource of type NCS that is not compiled bytecode is rejected before any instruction runs, because its first 13 bytes are not the header. Of the script resources of the patched KotOR II install exactly one holds plain source text, so it is refused. Script execution is also bounded, so a runaway script is stopped. The limits and the effect of a failing nested script are on the [script VM](../scripts-dialogue/script-vm.md) page.

## Edge cases

- **Trailing bytes.** Bytes after the declared size are not part of the script. No shipped script has any. A tool that rewrites a script keeps them so that a round trip is byte exact.
- **Empty script.** A header followed by no instructions is valid bytes (declared size 13).
- **Strings.** A `CONSTS` operand is raw bytes with a 2-byte length, so a string up to 65,535 bytes fits. Bytes are not interpreted as text at this level.
- **Floats.** A float operand is the raw bit pattern; not-a-number payloads are kept.
- **Argument count mismatch.** A call whose argument count differs from the declared parameter count is normal when the difference is trailing defaults (KotOR II's `EffectResurrection` is the exception: its call always carries its one parameter). A few real call sites differ in the other direction (above); the VM follows the instruction.
- **Unseen pairs.** Some valid pairs (for example equality of two engine-type values, `COMP`, `DECIBP`) never occur in shipped scripts. A mod may use them.
- **Source in an NCS slot.** A resource of type NCS can hold source text instead of bytecode (seen in KotOR II). It is not valid bytecode.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| 13-byte header; size marker `B` | Confirmed | Provisional | KotOR I: content structure; reference engine (xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03`). KotOR II: behaviour description |
| Instruction layouts and 94 valid pairs | Confirmed | Provisional | KotOR I: content structure (every shipped script decodes and round-trips); synthetic tests `every_opcode_type_pair_round_trips_alone`, `operand_byte_layouts_are_big_endian`. KotOR II: behaviour description |
| Jump target = start of the jump plus distance | Confirmed | Not checked | content structure; synthetic test `bad_jump_targets_are_typed_errors` |
| `STORE_STATE` deferred code starts 16 bytes on | Confirmed | Not checked | content structure; synthetic test `store_state_resume_point_is_a_subroutine_entry` |
| `ACTION` number is the prototype position; trailing defaults omitted | Confirmed | Provisional | KotOR I: content structure; reference engine (xoreos `6774724d`, KotOR.js `002dfe03`). KotOR II: behaviour description |
| Routine and constant counts | Confirmed (772, 1,490) | Provisional (877, 1,805) | KotOR I: content structure. KotOR II: behaviour description |
| Opcode range `01` to `2C` only | Not checked | Provisional | behaviour description |
| Non-bytecode resources are rejected; execution is bounded | Not checked | Provisional | behaviour description |

## In Cotoroid

Cotoroid's decoder accepts the 94 KotOR I pairs, reports any other pair with its offset, and keeps trailing bytes for byte-exact round trips. The engine-action table is rebuilt from the profile's own `nwscript.nss` at run time and is never committed. Details: [specs/formats/ncs.md](../../../specs/formats/ncs.md), [ADR-0009](../../adr/0009-engine-action-registry.md) and [ADR-0011](../../adr/0011-ncs-vm-semantics.md). Where KotOR II appends parameters to a KotOR I routine, Cotoroid registers one handler under both prototypes; see [specs/games.md](../../../specs/games.md). The `nwscript.nss` compiler dialect for KotOR II is not modelled yet.

## Open questions

- (KotOR I) Is a runaway script stopped, and how?
- (KotOR I) Which prototype were the few call sites with a differing argument count compiled against, and how does the original run them?
- (KotOR II) Does a decoder built from the KotOR I layout decode every shipped KotOR II script?
- (KotOR II) Which argument counts do shipped scripts pass to the routines whose trailing parameters are read only above a given count? A call with a count the routine does not accept is malformed (see the script VM page).
