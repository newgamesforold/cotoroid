# ADR 0011: NCS virtual machine semantics

- **Title:** NCS VM: value and stack model, arithmetic, aborts, budgets, continuation format and the scheduler interface
- **Status:** Accepted; the open scheduler interface is decided by ADR-0012
- **Date:** 2026-10-22

## Context

Phase 2 runs the game's compiled scripts (NCS) inside the authoritative core. The VM lives in `cotoroid-ncs` (`cotoroid_ncs::vm`), tested apart from engine-action semantics (PLAN §4 Layer D); no engine action is implemented yet. Three choices made here reach beyond the VM:

- **Continuations** (`STORE_STATE`) are the values that `DelayCommand`, `AssignCommand` and `ActionDoCommand` receive. The core scheduler will queue them, and Cotoroid saves will store them. Their format is a shared contract (AGENTS.md rule 9: save schema, tick model, engine-action registry).
- **Abort behaviour** decides what a failing script does to the world.
- **Determinism**: the VM is part of the simulation (ADR-0001, ADR-0006).

The references (xoreos, reone and KotOR.js at the commits in `specs/ncs-vm.md` section 1) agree on most of the instruction set. They disagree on shifts, division by zero, the vector component order, float and string equality, the argument count of `ACTION`, and what `STORE_STATE` captures (`specs/ncs-vm.md` section 11). The content's own scripts (12,647 vanilla and 12,922 K1CP winning scripts) are the main evidence available. No synthetic scripts compiled by the original toolchain were available, and probes of the original game are a Phase 4 tool.

## Decision

1. **Value and stack model.** The data stack is a vector of typed 4-byte cells: `int` (`i32`), `float` (`f32`), `string` (shared immutable bytes, no decoding), `object` (opaque `u32` host handle; `OBJECT_INVALID` = `0x7F000000`), and the four KotOR I engine structures (`effect`, `event`, `location`, `talent`) as opaque `u64` host handles, where handle 0 is the default-constructed structure. A vector is three float cells, x deepest. A structure is its members' cells. Operands are byte offsets and sizes that must be multiples of 4. `SAVEBP` pushes the old base pointer and points `BP` at that cell, so `BP - 4` is the topmost global. Return addresses live on a separate stack. Every pop checks the cell's type.

2. **Integers wrap, except division.** `+ - *`, negation, increments and shifts wrap in two's complement. Shift counts are taken modulo 32. `SHRIGHTII` shifts the magnitude and keeps the sign. `USHRIGHTII` is an arithmetic shift, as in xoreos after Skywing's analysis of the Aurora VM; no KotOR I script uses it. Integer division and modulo by zero, `i32::MIN / -1` and `i32::MIN % -1` **abort** the script. Modulo truncates (the remainder takes the dividend's sign).

3. **Floats are IEEE `f32`, basic operations only** (ADR-0006 decision 5): `+ - * /`, negation, comparisons, `int -> float`. Comparisons and `EQUALFF`/`NEQUALFF` use IEEE semantics. Float division by zero, and vector division with a zero divisor component, **abort**. Strings compare byte for byte (case-sensitive).

4. **`ACTION`.** Arguments are popped in declaration order, parameter 0 on top, and type-checked against the routine's prototype in the registry (ADR-0009). The host's return value is checked against the prototype's return type. An unbound routine is `HostError::Unbound`, never a panic. **The argument count comes from the instruction.** Omitted trailing parameters take the prototype's default; a parameter without a default takes its type's zero value. Arguments beyond the prototype are popped one cell each and passed as `extra`. This keeps the stack where the compiler expects it for the few call sites compiled against another prototype (`specs/formats/ncs.md` section 5). `Vm::with_strict_arguments(true)` refuses such counts, for content-invariant checks.

5. **Aborts.** A script abort ends that run only. It returns `Outcome::Aborted { error }` with a typed `VmError` that names the failing offset. The VM state (stack, stored state) is discarded. Effects the host already applied stay applied. The VM never retries, never rolls host state back, never continues past an error, and never panics. What the engine does about an aborted script (log it, count it, flag a T2 invariant) is the host's decision, not the VM's.

6. **Budgets.** Each run has an instruction budget (default 1,000,000; reaching it gives `Outcome::BudgetExhausted`, not an error). It also has limits on stack cells (65,536), `JSR` depth (1,024), string length (65,536 bytes) and string bytes created per run (64 MiB). Exceeding a limit aborts with its own error kind. These are Cotoroid's defaults, not the original engine's, which are unknown for KotOR I. In content the largest run is 2,438 instructions, 207 cells and 6 calls deep.

7. **Continuation format.** `STORE_STATE bp, sp` captures a `Continuation`:
   - `script`: the name and SHA-256 of the program;
   - `resume_offset`: the `STORE_STATE` offset + 16, which must be an instruction start;
   - `globals`: the `bp/4` cells below `BP`, bottom to top;
   - `locals`: the top `sp/4` cells, bottom to top;
   - `context`: the `ScriptContext`, which holds the caller and the `ExecuteScript` script variable.

   It is plain data (`Clone`, `Eq`, serde; floats as bit patterns), and the host receives it as the value of an `action` argument. `Vm::resume(program, cont, ctx, host)` refuses a program with another digest. Otherwise it rebuilds the stack as `globals ++ locals`, with `BP` between the two segments, runs from `resume_offset` to the block's `RETN`, and returns an ordinary `RunReport`. The caller chooses `ctx`: normally `cont.context`, or the context with the caller replaced for `AssignCommand`. Resuming is deterministic.

8. **Script context and results.** A run is given `ScriptContext { caller, script_var }`. `CONSTO 0` and `OBJECT_SELF` defaults resolve to `caller`. `CONSTO 1`, `-1` and `0x7F000000` resolve to `OBJECT_INVALID`, and any other operand aborts. A completed run reports the top cell as its result. A `StartingConditional` script leaves exactly its `int`.

9. **Determinism.** No hash containers, clocks, randomness or `libm` calls in the VM. Two runs of the same program with the same host behaviour produce equal reports. The `ncs_vm` fuzz target and the proptests check this.

### Open interface: the scheduler

The VM provides continuations; it does not decide when they run. The following is recorded here and decided with the core scheduler by an amendment to this ADR or a new ADR (decided by ADR-0012, sections 1-3, 6, 7, 10 and 11):

- the time base of `DelayCommand` (core ticks; rounding of the float delay to ticks);
- whether `AssignCommand` runs its continuation immediately after the calling script, at the next tick, or through the assignee's action queue (xoreos: a delay-0 script with the assignee as `OBJECT_SELF`; reone: a "do command" action on the assignee's queue), and how `ActionDoCommand` enters the caller's queue;
- the order of continuations that fall due in the same tick (FIFO by creation is the default candidate), and how they interleave with entity updates and action queues within the tick model of ADR-0001;
- what happens to queued continuations whose caller or assignee no longer exists, and on module transitions;
- how a Cotoroid save stores them: the `Continuation` serialisation plus the registry fingerprint (ADR-0009 decision 4) and the program digest, so a save never resumes code against another script or another `nwscript.nss`.

## Consequences

- The scheduler and the save format can hold continuations as values from day one. A script recompiled by a mod changes its digest, so stale continuations are refused instead of jumping into the wrong code.
- Every script in both profiles runs under the stub host. None fails to decode or runs out of budget, and every completed run ends with an empty stack or exactly one `int` (`specs/ncs-vm.md` section 12). The remaining aborts are categorised: stub zeros reaching a float division, and 14 runs of 3 distinct scripts compiled against another prototype.
- Aborting on division by zero is stricter than IEEE (KotOR.js) or clamping (reone). A script that divides by zero in the original engine and carries on would stop here. No such case is known. If one is found, the decision is revisited with that evidence.
- Lenient argument counts mean a handler can see `supplied < params.len()` with zero-filled values, or `extra` cells. Handlers for the few affected routines must look at `supplied`. Strict mode exists to list these sites.
- `USHRIGHTII`, `SHRIGHTII`, negative `MODII` and the float-division rule cannot be checked against content. Tests pin the chosen behaviour so that contrary evidence surfaces as a failing test.

## Alternatives considered

- **Untyped 4-byte cells (raw bits) like the original memory layout.** Rejected. Typed cells catch stack-discipline bugs and mistyped host values at the instruction that causes them, and strings and engine handles need ownership anyway. The observable behaviour of correct scripts is the same.
- **Trap on integer overflow.** Rejected. The original runs on x86, where `+ - *` wrap silently, and no reference traps.
- **IEEE results (infinity or NaN) for float division by zero.** Rejected for now. Non-finite values would flow into positions and timers, which are quantised at the core boundary (ADR-0006: NaN becomes 0) and would hide the error. An abort is visible and testable.
- **Abort on any argument count outside the prototype** (xoreos). Rejected as the default. It would abort a content script that runs to completion when the surplus argument is popped. The type check still stops the call sites whose arguments contradict the prototype. Kept as strict mode.
- **Capture the whole stack in `STORE_STATE`** (KotOR.js). Rejected. It ignores the operands, makes continuations large, and captures cells the block cannot address.
- **Continuations as closures or references into the VM.** Rejected. They could not be saved, compared or moved between ticks.
- **A per-run "action budget" or wall-clock timeout.** Rejected. An instruction count is deterministic and a timeout is not.

## Amendment 1 (2026-10-26): `RESTOREBP` of a value that is no base pointer sets `BP` to 0

**Evidence.** A content user-defined-event script aborted with `bad_base_pointer` at the `RESTOREBP` of its global epilogue, on two of its three runs at the first event. The branch that Random picks leaves one cell too many on the stack (the event number it switched on is on top of the saved base pointer when `RESTOREBP` runs). Every effect of the script had run by then: the abort is the second to last instruction. Both reference engines pop the cell and take it as the base pointer without any check (reone and KotOR.js both), so the shipped game runs the script to its end and the epilogue's `MOVSP` and `RETN` follow.

**Decision.** `RESTOREBP` pops an int. A value that is a non-negative multiple of 4 with `v/4 <= len` becomes `BP = v/4`, as before. Any other value sets `BP = 0` and the run goes on. The type check (`type_mismatch` for a non-int) and `stack_underflow` stay. `VmError::BadBasePointer` and the kind `bad_base_pointer` are removed. A well-formed program (the cell `SAVEBP` pushed is on top) is unchanged, so no hash of a run that never reached the unbalanced branch moves.

**Why not a wider rule.** The VM stays strict everywhere else (stack access, jumps, types, division). An unbalanced stack is not made legal; only the one instruction that both references leave unchecked, and only at a point where a script cannot be doing anything but ending, is made tolerant. A `StartingConditional` that is unbalanced still returns the top cell, as in the references.

**Tests.** `restorebp_of_a_value_that_is_no_base_pointer_resets_bp_and_the_run_goes_on` (`vm_opcodes.rs`), `an_unbalanced_main_does_not_abort_the_global_epilogue` and `restorebp_of_a_value_that_is_not_a_base_pointer_does_not_abort` (`vm_programs.rs`). `specs/ncs-vm.md` sections 4, 9 and the comparison table.

## Amendment 2 (2026-11-04): `EQUALSS` and `NEQUALSS` ignore ASCII case

- **Decision.** The two string compares treat ASCII letters as equal in either case. Other bytes compare exactly. Nothing else changes: `GetTag` answers the tag as written.
- **Evidence.** A scan of 7,253 module scripts' `GetTag` compares against the content's tags. Lower-case constant meeting an exact tag: 209 sites. Mixed-case constant meeting an exact tag: 117 sites (15 constants). Lower-case constant meeting a tag spelt otherwise: 23 sites (8 constants). Lowering every tag at load, reone's way, breaks the 117. Exact compares break the 23. Only a case-blind compare satisfies both. KotOR.js compares in lower case; xoreos and reone compare exactly.
- **Consequence.** Replaces the row `EQUALSS`/`NEQUALSS` of `specs/ncs-vm.md`. The original is not observed, so the rule is provisional.
- **Tests.** `crates/cotoroid-ncs/tests/vm_opcodes.rs`: `equalss_and_nequalss_ignore_ascii_case`.
- **Alternatives rejected.** *Lower-case tags at load:* breaks 117 sites. *Keep exact compares:* the 23 sites never match.

## Amendment 3 (2026-12-18): the default instruction budget is the original's, 131,071

- **Decision.** `Limits::instruction_budget` defaults to 131,071 (was 1,000,000), the cap the original puts on one script run. See ADR-0012 amendment 43 for the evidence, the nesting limit and the log line.
- **Unchanged.** The stack, call depth and string limits are Cotoroid's own.
- **Tests.** `vm_programs::a_run_with_the_default_limits_stops_at_131071_instructions`.
