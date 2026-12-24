<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# NCS virtual machine

Implementation: `crates/cotoroid-ncs/src/vm/` (`exec.rs` the interpreter, `value.rs` cells and host values, `continuation.rs` script context and continuations, `host.rs` the host trait and the binding dispatcher, `stub.rs` the recording stub host, `program.rs` scripts and their digests, `error.rs` errors).
Decisions: ADR-0011. Byte layout of the instructions: `specs/formats/ncs.md`. Engine-action ids: ADR-0009.
Tests: `crates/cotoroid-ncs/tests/vm_opcodes.rs` (every opcode and type variant), `vm_programs.rs` (whole programs, continuations, host boundary), `vm_props.rs` (proptest); `apps/cotoroid-cli/tests/ncs_run_cli.rs`; `apps/cotoroid-cli/tests/t1_ncs.rs` (local only). Fuzz target: `fuzz/fuzz_targets/ncs_vm.rs`.

This file specifies what each instruction does to the VM state, how engine actions are called, and how `STORE_STATE` continuations are captured and resumed. It does not specify any engine action: those are the host's, and the VM implements none (PLAN §4 Layer D tests the VM apart from action semantics).

## 1. References

Pinned commits (under `<lab>/tools/`, read-only; licences in `docs/UPSTREAM.md`):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0-or-later) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/aurora/nwscript/ncsfile.cpp` (`NCSStack`, `o_*` handlers, `callEngine`, `run`), `variable.cpp`; `src/engines/kotorbase/script/functions_action.cpp` (`assignCommand`, `delayCommand`) |
| reone (GPL-3.0-or-later) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/script/virtualmachine.cpp` (`execute*`, `run`), `include/reone/script/{executionstate,executioncontext,types}.h`; `src/libs/game/script/routine/impl/main.cpp` (`AssignCommand`, `DelayCommand`, `ExecuteScript`) |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/nwscript/NWScriptInstructionSet.ts` (`CALL_*`), `NWScriptInstance.ts` (`getReturnValue`, `runScript`), `compiler/NWScriptASTBuilder.ts` (`OBJECT_SELF`/`OBJECT_INVALID` literals) |

**No code was ported.** The interpreter is an original implementation written from the behaviour the three references describe, the content evidence of section 12 and the synthetic tests. `docs/THIRD_PARTY.md` therefore has no row for it. PyKotor (licence unclear) was not used.

## 2. Programs and identity

A `Program` is a decoded `Ncs` plus a `ScriptRef`: the loader's name (for content, the lowercase resref) and the SHA-256 of the script's bytes (`ScriptDigest`). Execution addresses are byte offsets into the file, as in the format; the first instruction is at 13. Internally the program counter is an instruction index; every control transfer is resolved through `Ncs::index_at` and a target that is not the start of an instruction is `bad_jump`.

## 3. Values and the stack

The data stack is a vector of typed **cells**; each cell stands for 4 bytes of the original stack.

| Cell (`Value`) | Script type | `RSADD` default |
|---|---|---|
| `Int(i32)` | `int` | `0` |
| `Float(f32)` | `float` | `0.0` |
| `String(ScriptString)` | `string` | `""` |
| `Object(ObjectId)` | `object` | `OBJECT_INVALID` |
| `Engine(EngineType, EngineHandle)` | `effect`, `event`, `location`, `talent` | handle `EngineHandle::EMPTY` (0) |

* A **string** cell holds the bytes of the string (the game's single-byte code page; no decoding) behind a shared pointer, so copying a cell never copies the bytes. The original engine keeps a handle in the cell; the observable behaviour (copy, compare, concatenate) is the same.
* An **object** is an opaque `u32` owned by the host. The VM knows one value, `ObjectId::INVALID` = `0x7F000000` (the Aurora convention for `OBJECT_INVALID`).
* An **engine structure** is an opaque `u64` handle owned by the host; the VM copies handles and asks the host to compare them. Handle 0 is the empty structure an `RSADD` creates; the host must treat it as a default-constructed value of the cell's type.
* A **vector** is three float cells, **x deepest, z on top** (the layout of the struct `{x, y, z}` on an upward-growing stack).
* A **structure** is the run of its members' cells in declaration order.
* `action` is not a stack type (section 8).

**Addressing.** Instruction operands are byte offsets and sizes. Every offset and size must be a multiple of 4 (`misaligned` otherwise). With `len` cells on the stack:

* `SP`-relative offset `o` (`o < 0`): cell index `len + o/4`; `-4` is the top cell. The `n` cells starting there must lie inside the stack (`bad_stack_access`). `o >= 0` is `bad_stack_access`.
* `BP`-relative offset `o` (`o < 0`): cell index `BP + o/4`, where **`BP` is the index of the cell holding the saved base pointer**; so `-4` is the cell just below it, the topmost global. The index must not be below 0 and the access must end inside the stack.

Each run starts with an empty stack and `BP = 0`.

## 4. Instructions

`l` is the left operand (deeper), `r` the right operand (top of stack). Binary operators pop `r`, then `l`, and push the result. Every pop checks the cell's type against what the instruction needs (`type_mismatch`); popping an empty stack is `stack_underflow`.

| Instruction | Effect |
|---|---|
| `CPDOWNSP o, n` | Copy the top `n/4` cells over the `n/4` cells at `SP + o`; nothing is popped; cell types are copied too (no type check). |
| `CPTOPSP o, n` | Push copies of the `n/4` cells at `SP + o`. |
| `CPDOWNBP o, n` / `CPTOPBP o, n` | The same at `BP + o` (globals). |
| `RSADDI/F/S/O/EFF/EVT/LOC/TAL` | Push the default cell of the type (section 3). |
| `CONSTI v`, `CONSTF v`, `CONSTS s` | Push the constant; the float keeps its bit pattern; the string's bytes are kept as they are. |
| `CONSTO v` | `0` pushes the caller (`OBJECT_SELF`); `1`, `-1` and `0x7F000000` push `OBJECT_INVALID`; any other value is `bad_object_constant`. |
| `ACTION id, argc` | Call engine routine `id` (section 7). |
| `LOGANDII`, `LOGORII` | `(l != 0 && r != 0)`, `(l != 0 \|\| r != 0)` as `0`/`1`. Both operands were already evaluated (no short circuit at this level). |
| `INCORII`, `EXCORII`, `BOOLANDII` | Bitwise `l \| r`, `l ^ r`, `l & r`. |
| `EQUAL*`, `NEQUAL*` (`II`, `FF`, `OO`, `SS`) | Push `1`/`0`. Floats: IEEE (`NaN != NaN`, `0.0 == -0.0`). Strings: `SS` compares bytes with ASCII case ignored, other bytes exact (ADR-0011 amendment 2). Objects: id equality. |
| `EQUAL*`/`NEQUAL*` `EFFEFF`, `EVTEVT`, `LOCLOC`, `TALTAL` | Both cells must be of the named engine type; equality is `Host::engine_equal(type, l, r)` (default: same handle). |
| `EQUALTT n`, `NEQUALTT n` | Pop two runs of `n/4` cells and compare them cell by cell (vectors are 12-byte structures): IEEE floats, id equality for objects, `Host::engine_equal` for engine cells. A string cell is compared byte for byte, case-sensitively; ADR-0011 amendment 2 settles only `EQUALSS`/`NEQUALSS`, so case inside a structure compare is not decided. Corresponding cells of different types are `type_mismatch`. `n = 0` compares equal. |
| `GEQ`, `GT`, `LT`, `LEQ` (`II`, `FF`) | `l >= r`, `l > r`, `l < r`, `l <= r`; IEEE for floats (any comparison with NaN is false). |
| `SHLEFTII` | `l << (r mod 32)`, two's complement. |
| `SHRIGHTII` | Sign-magnitude shift: for `l < 0`, `-((-l) >> (r mod 32))`, else `l >> (r mod 32)`; the negations wrap. |
| `USHRIGHTII` | **Arithmetic** shift `l >> (r mod 32)` (sign bits shifted in), despite the name (section 11). |
| `ADD`, `SUB`, `MUL` `II` | Wrapping 32-bit arithmetic. |
| `DIVII`, `MODII` | Truncating division and remainder (the remainder has the sign of `l`). `r = 0` is `division_by_zero`; `i32::MIN / -1` and `i32::MIN % -1` are `integer_overflow`. |
| `ADD`, `SUB`, `MUL`, `DIV` `FF`, `IF`, `FI` | IEEE single precision; the int operand is converted to `f32` first (round to nearest). Division by `+0.0` or `-0.0` is `division_by_zero`. |
| `ADDSS` | Concatenation `l ++ r`. |
| `ADDVV`, `SUBVV` | Componentwise on two vectors. |
| `MULVF`, `DIVVF` | Vector `l` times / divided by float `r`; `r = 0` is `division_by_zero`. |
| `MULFV`, `DIVFV` | Float `l` times / divided by each component of vector `r`; any zero component is `division_by_zero`. |
| `NEGI` | Wrapping negation (`-i32::MIN = i32::MIN`). |
| `NEGF` | Sign flip. |
| `COMPI` | Bitwise not. |
| `NOTI` | `1` if the int is `0`, else `0`. |
| `MOVSP o` | `o <= 0`: drop `-o/4` cells. |
| `JMP d` | Continue at `offset + d`. |
| `JZ d`, `JNZ d` | Pop an int; jump if it is zero / non-zero. The target is checked only when the jump is taken. |
| `JSR d` | Push the index of the next instruction on the **return stack** (separate from the data stack) and jump. Deeper than `max_call_depth` is `call_depth`. |
| `RETN` | Pop the return stack and continue there; with an empty return stack the run **completes**. |
| `DESTRUCT n, o, k` | Of the top `n/4` cells, keep the `k/4` cells starting `o/4` cells above the bottom of that region and drop the rest (`o + k <= n`). |
| `DECISP o`, `INCISP o` | Decrement / increment the int cell at `SP + o` in place (wrapping). |
| `DECIBP o`, `INCIBP o` | The same at `BP + o`. |
| `SAVEBP` | Push `Int(4 * BP)` (the old base pointer, in bytes) and set `BP` to the index of that cell. |
| `RESTOREBP` | Pop an int `v`; `BP = v/4` when `v` is a non-negative multiple of 4 with `v/4 <= len`, else `BP = 0` and the run goes on (ADR-0011 amendment 1; both reference engines pop the cell unchecked). |
| `STORE_STATE bp, sp` | Capture a continuation (section 8). |
| `NOP` | Nothing. |

Running past the last instruction also completes the run (all three references end there).

## 5. Integer and float rules

* **Integers** are `i32`. `+ - *`, negation, `++`/`--` and shifts never trap: they wrap (x86 behaviour of the original engine, and what every reference produces in practice). Division and modulo by zero, and the two quotients that do not fit (`i32::MIN / -1`, `i32::MIN % -1`, which fault on x86 `IDIV`), **abort the script**.
* **Shift counts** are taken modulo 32 (the x86 `SHL`/`SAR` count mask); negative counts therefore shift by `count & 31`.
* **Floats** are `f32`. Only IEEE basic operations are used: `+ - * /`, negation, comparisons and `i32 -> f32` conversion (ADR-0006 decision 5; no `libm` call exists in the VM). NaN and infinities can arise (for example `inf - inf`) and propagate. **Division by zero aborts** instead of producing an infinity.
* **Equality** of floats in `EQUALFF`, `NEQUALFF` and inside `EQUALTT` is IEEE equality. (Data equality of values outside the VM, for example of two stored continuations, compares bit patterns; see `value.rs`.)

## 6. Subroutines, base pointer and globals

The compiler's shapes, which the T1 run exercises in every script:

```
; void main()                     ; int StartingConditional()
JSR main                          RSADDI            ; return slot
RETN                              JSR main
                                  RETN
; with globals
JSR _global
RETN
_global:  <push the globals>  SAVEBP  JSR main  RESTOREBP  MOVSP -<globals>  RETN
```

* Function arguments are pushed by the caller after reserving the return slot; the callee reads them with `CPTOPSP`, writes the return value into the slot with `CPDOWNSP` and pops its own locals and arguments with `MOVSP` before `RETN`.
* `SAVEBP` makes the globals addressable from any depth: after it, `BP - 4` is the topmost global. `RESTOREBP` undoes it.

## 7. `ACTION` and the host

`ACTION id, argc` calls routine `id` of the registry (ADR-0009). An id outside the registry is `unknown_routine`.

1. **Arguments are popped in declaration order**: the compiler pushes the last argument first, so parameter 0 is on top. Each popped argument is type-checked against the prototype (`type_mismatch` before the host is called). A `vector` parameter pops three floats (z, y, x). An `action` parameter pops nothing: it takes the state saved by the preceding `STORE_STATE` (`no_stored_state` if there is none) and clears it.
2. **The count comes from the instruction** (ADR-0009 decision 6). If `argc` is smaller than the parameter count, each omitted parameter takes the prototype's default: literals as written, constants resolved through the registry, and the compiler keywords `OBJECT_SELF` (the caller) and `OBJECT_INVALID`; an object default written as a number is the caller for `0` and `OBJECT_INVALID` otherwise. An omitted parameter **without** a default (content compiled against another prototype, section 12) gets its type's zero value. If `argc` is larger than the parameter count, the surplus arguments are popped one cell each into `ActionCall::extra`, so the stack ends where the compiler expects. `Vm::with_strict_arguments(true)` refuses both cases with `argument_count` instead (for content-invariant checks).
3. The host receives `ActionCall { routine, supplied, args, extra, context }` and returns a `HostValue`. A value whose type differs from the prototype's return type (including anything but `Void` from a `void` routine) is `return_type`. A host error is `unbound_action` (no handler, ADR-0009 "missing") or `action_failed`.
4. The return value is pushed; a vector as x, y, z (z on top).

`BoundHost` dispatches through a `Binding<ActionHandler<S>>` built by `Binder` (handlers bound by name and signature). `StubHost` answers every routine with the typed default of its return type (`0`, `0.0`, `""`, `OBJECT_INVALID`, zero vector, empty engine structure, nothing for `void`), records every call (routine, `argc`, argument types, surplus count, nesting depth) and every continuation it receives, and can run each continuation at once, nested inside the call, up to a depth and a total count.

## 8. `STORE_STATE` and continuations

`STORE_STATE bp, sp` (type byte `0x10`, the resume distance) captures:

| Field | Value |
|---|---|
| `script` | the running program's `ScriptRef` (name, SHA-256) |
| `resume_offset` | offset of the `STORE_STATE` + 16 (the instruction after the `JMP` that skips the stored block); it must be an instruction start (`bad_jump`) |
| `globals` | the `bp/4` cells just below `BP`, bottom to top (`bad_stack_access` if fewer exist) |
| `locals` | the top `sp/4` cells, bottom to top (`bad_stack_access` if fewer exist) |
| `context` | the running script's `ScriptContext` |

The continuation waits in the VM's stored-state register until the next `ACTION` with an `action` parameter takes it. A `STORE_STATE` that no `ACTION` consumes is reported as `RunReport::pending_state` (T1: none in content).

`Continuation` is plain data: `Clone`, `Eq`, `Serialize`/`Deserialize` (floats as bit patterns, strings as bytes). It holds no reference to the VM or the host.

**Resuming** (`Vm::resume(program, cont, ctx, host)`): the program's digest must equal `cont.script.digest` (`wrong_script`); the stack is rebuilt as `globals ++ locals` with `BP = globals.len()` (so `BP - 4` is again the topmost global; there is no saved-BP cell, as none is addressable from the block); the return stack is empty; execution starts at `resume_offset` and ends with the block's `RETN`. Resuming the same continuation with the same host behaviour gives the same report (tested; `vm_props.rs`).

`ctx` is chosen by the caller of `resume`. The references differ in how they schedule continuations (xoreos `assignCommand` re-runs the state as a delayed script with the assignee as `OBJECT_SELF` and delay 0; reone's `AssignCommand` queues a "do command" action on the assignee and `DelayCommand` delays one on the caller; KotOR.js copies the whole stack). The VM provides the mechanism; when, in which order and with which caller a continuation runs is the scheduler's contract (ADR-0011 open interface).

## 9. Script context and results

* `ScriptContext { caller, script_var }`. `caller` is `OBJECT_SELF`: what `CONSTO 0` pushes and an `OBJECT_SELF` default resolves to. `script_var` is the `nScriptVar` of `ExecuteScript`, read back by `GetRunScriptVar` (both routines are in the K1 registry); `-1` when not set. KotOR I scripts take no other parameters: event data (`GetUserDefinedEventNumber`, `GetEnteringObject`, `GetLastOpenedBy`, ...) is host state read through actions.
* A run ends as `Completed { return_value }`, `Aborted { error }` or `BudgetExhausted`. `return_value` is the top cell at completion. A `StartingConditional` script leaves exactly its `int` (T1: every completed script ends with either an empty stack or exactly one `int` cell; section 12). The host reads the condition from it; a resumed continuation's return value has no meaning.
* An abort discards the VM state (stack, stored state). Effects already applied by the host stay applied; the VM never retries, rolls back or continues after an error.

## 10. Errors and limits

| `VmError` kind | Cause |
|---|---|
| `bad_jump` | A jump, call or resume target that is not an instruction start |
| `stack_underflow` | Not enough cells for an instruction |
| `stack_overflow` | More than `max_stack_cells` cells |
| `misaligned` | An offset or size that is not a multiple of 4 |
| `bad_stack_access` | An `SP`/`BP`-relative access outside the stack; a `STORE_STATE` larger than the stack or the globals |
| `type_mismatch` | A cell of the wrong type (operator operands, `ACTION` arguments, structure comparison) |
| `division_by_zero`, `integer_overflow` | Section 5 |
| `call_depth` | More than `max_call_depth` nested `JSR` |
| `string_too_long`, `string_budget` | A string over `max_string_len`; more than `max_string_bytes` string bytes created in one run |
| `bad_object_constant` | A `CONSTO` operand other than `0`, `1`, `-1`, `0x7F000000` |
| `unknown_routine`, `argument_count`, `no_stored_state`, `bad_parameter`, `return_type` | Section 7 |
| `unbound_action`, `action_failed` | Host errors |
| `wrong_script` | `resume` against another program |
| `malformed_instruction` | Operands of the wrong shape (only possible for hand-built instruction lists) |

Every error names the offset of the failing instruction (except `wrong_script`). The VM never panics: it has no `unwrap` or `expect`, reads the stack through checked accessors, and checks every bound before it subtracts from a stack index; proptest (`vm_props.rs`) and the `ncs_vm` fuzz target check it.

| Limit (`Limits`) | Default | Notes |
|---|---:|---|
| `instruction_budget` | 131,071 | `BudgetExhausted` when reached: the original's cap, the 131,072nd fetch stops the run (ADR-0011 amendment 3). T1 maximum over all content: 2,438 instructions. |
| `max_stack_cells` | 65,536 | T1 peak over all content: 207 cells. |
| `max_call_depth` | 1,024 | T1 peak: 6. KotOR.js stops at 1,000. |
| `max_string_len` | 65,536 bytes | A `CONSTS` holds at most 65,535. |
| `max_string_bytes` | 64 MiB per run | Counts `CONSTS`, `ADDSS` results and host strings; bounds memory. |

The instruction budget is the original's (from a KotOR II behaviour description, kept for both games). The other defaults are Cotoroid's: the original's subroutine depth, stack and string limits are not known and not emulated. The original's limit on nested script runs (8) and its refusal of a missing or headerless script are the core's (ADR-0012 amendment 43).

Determinism: no hash containers, clocks or randomness; `Vec` and `BTreeMap` only; floats as in section 5. Two runs of the same program with the same host behaviour produce equal `RunReport`s.

## 11. Where the references disagree

| Point | xoreos | reone | KotOR.js | Decision | Deciding test |
|---|---|---|---|---|---|
| `USHRIGHTII` | arithmetic shift (a comment cites a public NWN script library as saying the operator performs a signed shift) | logical shift (`unsigned >>`) | logical (`>>>`) | **arithmetic**. Only xoreos's behaviour agrees with the public documentation of the Aurora VM lineage; the other two implement the name. No KotOR I script uses the instruction (0 in both profiles), so content cannot decide. | `ushrightii_is_an_arithmetic_shift`, `integer_edge_cases` |
| `SHRIGHTII` | sign-magnitude (negate, shift, negate) | same | plain `>>` | xoreos/reone. Unused in content. | `shrightii_shifts_the_magnitude` |
| Shift count `>= 32` or negative | C undefined | C undefined | JS: count mod 32 | count mod 32 (x86 `SHL`/`SAR`) | `shleftii_shifts_left_with_the_count_modulo_32` |
| `DIVII` by zero | abort | undefined (crash) | `0` | abort | `integer_edge_cases` |
| `i32::MIN / -1` | abort ("quotient overflow") | undefined | `(x/y)\|0` | abort | `integer_edge_cases` |
| `MODII` | abort on zero **and on any negative operand** | C `%` | JS `%` | truncated remainder (sign of `l`); abort on zero and on `i32::MIN % -1`. Rejecting negative operands has no support in the other two and would abort valid arithmetic. Content: 2 `MODII` in K1CP, none executed under the stub. | `modii_takes_the_dividends_sign`, `integer_edge_cases` |
| Float division by zero | abort (also `DIVVF`, `DIVFV` if any component is 0) | divisor clamped to `max(1e-5, r)` (negative divisors become `1e-5`) | IEEE infinity | abort, as xoreos | `divff_and_its_zero_divisors`, `vector_ops_keep_x_deepest` |
| `EQUALFF` | exact | `\|l - r\| < 1e-5` (but `NEQUALFF` exact) | exact | IEEE exact; reone is inconsistent with its own `NEQUALFF` | `equalff_and_nequalff_are_ieee`, `float_comparisons_are_ieee` |
| `EQUALSS`/`NEQUALSS` | case-sensitive | case-sensitive | **case-insensitive** (`toLowerCase`) | ASCII case ignored, other bytes exact (ADR-0011 amendment 2): the content needs it | `string_ops`, `equalss_and_nequalss_ignore_ascii_case` |
| Vector order in `ADDVV`/`SUBVV`/`MULVF`/... results | pushes z, y, x (component order reversed relative to its own `callEngine`, which pops z first and pushes x first) | pushes x, y, z | interleaves pushes and pops, so `ADDVV`/`SUBVV` do not produce a componentwise result | x deepest, z on top, everywhere | `vector_ops_keep_x_deepest`, `addvv_adds_componentwise` |
| Vector returned by `ACTION` | x, y, z (z on top) | **z, y, x** (x on top; its own pops expect z on top) | `Vector3(pop, pop, pop)` for arguments (x on top) | x, y, z | `omitted_arguments_take_prototype_defaults` |
| `ACTION` argument count | from the instruction; must lie between required and declared | from the instruction; more than declared throws | **ignores it**: pops every declared parameter | from the instruction; outside the range: zero-fill / surplus pop (strict mode aborts) | `argument_counts_outside_the_prototype_follow_the_instruction`, `unknown_routine_and_bad_argument_counts` |
| `CONSTO` | `0` caller; `1`, `0xFFFFFFFF`, `0x7F000000` invalid; else abort | `0` caller; else the literal id | `0` caller; else invalid | xoreos (abort on others). The KotOR.js compiler emits `0` and `1`; T1 executed 25,535 `CONSTO` with no other value. | `consto_maps_the_object_constants` |
| `STORE_STATE` globals | captured from `BP - 0` (its BP points at the saved-BP cell and only its `CP*BP` handlers subtract 4), so the copy is shifted one cell and the deepest global is lost | `[BP - bp/4, BP)` | copies the whole stack | reone's segment | `store_state_captures_and_resume_reproduces_stack_and_result`, `resuming_a_continuation_is_deterministic` |
| Stored state register | single, cleared when taken | single, copied (not cleared) | a list (`state.pop()`) | single, cleared when taken; the compiler never nests two `STORE_STATE`s before one `ACTION` | `an_action_with_an_action_parameter_consumes_the_stored_state` |
| `SAVEBP` value | pushes the old BP | pushes the **new** BP (so nested `SAVEBP`/`RESTOREBP` would not restore) | `saveBP()` | push the old BP | `globals_via_savebp`, `restorebp_pops_the_saved_value_into_bp` |
| `RESTOREBP` of a value that is no base pointer | pops, `setBasePtr(pop.getInt())` | pops, no check (`_globalCount = getIntFromStack()`) | `restoreBP()`: pops, no check | **`BP = 0` and the run goes on** (ADR-0011 amendment 1): a shipped content script reaches the epilogue with one cell too many on a branch Random picks, and every reference runs it to its end | `restorebp_of_a_value_that_is_no_base_pointer_resets_bp_and_the_run_goes_on`, `an_unbalanced_main_does_not_abort_the_global_epilogue` |
| Script result | top cell | top cell if it is an int, else `-1` | top cell coerced to `0`/`1` | top cell | `starting_conditional_shape_returns_int` |

All three agree on: jump targets (`offset + distance`), the separate return stack, `RETN` on an empty return stack ending the script, `DESTRUCT`, the `CP*SP` copy directions, argument order of `ACTION` (parameter 0 on top), and the resume point `STORE_STATE + 16`.

The decisions above are not checked against the original engine: PLAN §6 level 3 (synthetic NSS compiled with PyKotor's compiler) and level 5 (probes) were not available. The deciding tests fix Cotoroid's behaviour so that any later evidence that contradicts it shows up as a failing test.

## 12. T1 results

`cotoroid-cli ncs run --all` runs every script that wins in some context of the stack (the global stack, then each module's capsules), once, with `StubHost` and the default limits.

| | vanilla | K1CP |
|---|---:|---:|
| Winning scripts run (0 failed to decode) | 12,647 | 12,922 |
| Completed | 12,598 | 12,874 |
| ... ending with an empty stack (void `main`) | 8,123 | 8,373 |
| ... ending with exactly one `int` cell (`StartingConditional`) | 4,475 | 4,501 |
| ... ending with anything else | 0 | 0 |
| Aborted: `division_by_zero` (`DIVFF`) | 35 | 34 |
| Aborted: `type_mismatch` at `ACTION` | 14 | 14 |
| Budget exhausted | 0 | 0 |
| Instructions per run: p50 / p90 / p99 / max | 17 / 653 / 1,128 / 1,509 | 18 / 663 / 1,338 / 2,438 |
| Peak stack cells / peak call depth (any run) | 207 / 6 | 207 / 6 |
| Opcode kinds executed (of 94) | 66 | 67 |
| Continuations captured (`AssignCommand` / `DelayCommand` / `ActionDoCommand`) | 4,841 (1,991 / 2,539 / 311) from 1,964 scripts | 6,271 (2,596 / 3,319 / 356) from 2,173 scripts |
| Continuations run with `--follow 2`: completed / `DIVFF` | 5,769 / 270 | 8,068 / 310 |
| Engine-action calls executed (routines) | 73,263 (339) | 87,202 (345) |

The empty-or-one-int result at every completion is the strongest check of the stack model: a mistake in cell accounting anywhere (vectors, `DESTRUCT`, `MOVSP`, argument popping, defaults, the base pointer) would leave cells behind or underflow.

Abort categories (none is a VM defect):

* **`division_by_zero` in `DIVFF`** (five K1CP example scripts): stub artefact. The divisor comes from a stub default (for example `IntToFloat(GetHitDice(...))`, where the stub returns `0` and `0.0`). With real engine actions the divisors are non-zero.
* **`type_mismatch` at `ACTION`** (three content scripts, one of them in 11 modules and one in 2): **content compiled against a different prototype**. Two of them call `AddPartyMember` (shipped prototype `int (int, object)`) with one argument, an object; the third calls `ActionBarkString` (shipped prototype `void (int)`) with two arguments, an object on top. A typed pop of the declared first parameter fails; the original engine's typed stack pop is expected to fail the same way (not verified). These are part of the 16 call sites of `specs/formats/ncs.md` section 5.
* `StartCreditSequence` called with 2 arguments (prototype `void (int)`; a credits script) completes: the surplus argument is popped into `extra`.

The two opening modules (K1CP; `--module`, `--follow 2`): 191 and 83 scripts; 190 and 83 complete; 1 abort (`DIVFF`, stub artefact); 211 and 36 continuations, of which 203 + 36 complete when followed and 3 hit the same `DIVFF` artefact. The scripts reach **141 distinct routines** under the stub (vanilla 138); the list is the Phase 2 action backlog for the opening. The static call-site count (`ncs frequency --module`) is 192 routines for the first and 107 for the second, because the stub only follows the path its default answers select.

## 13. Open points

* The scheduling of continuations (`DelayCommand` time base, `AssignCommand` timing and caller, interleaving with action queues within a tick) is decided with the core scheduler (ADR-0011, open interface).
* The decisions of section 11 that content does not exercise (`USHRIGHTII`, `SHRIGHTII`, `MODII` with negative operands, float division by zero with real values) wait for compiled synthetic scripts or a probe.
* `OBJECT_INVALID` is `0x7F000000` inside Cotoroid; whether saves of the original store another value for "no object" is a question for the save reader, not the VM.
