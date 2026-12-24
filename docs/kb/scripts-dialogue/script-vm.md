<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Script virtual machine

Area: scripts and dialogue
Games: KotOR I partial (stack model Confirmed, most instruction edge cases and continuation timing Provisional), KotOR II partial (loader, limits, failure containment and extended routine parameters Provisional; everything else Not checked)
Last reviewed: 2026-12-19

Every quest, cutscene, trigger and monster behaviour in the games runs as a script. The engine executes compiled scripts on a small stack machine. This page says what that machine does: what a stack cell is, what instructions do to it, how a script calls the engine, how deferred work captures and resumes state, who `OBJECT_SELF` is, how scripts receive parameters, and where KotOR II differs. The bytes of a compiled script are in [scripts-format.md](../formats-saves/scripts-format.md). The engine routines a script may call are in [engine-actions.md](engine-actions.md). When hooks and events start scripts is in [events.md](events.md). Queued actions are in [action-queue.md](action-queue.md).

## Summary

- The machine has one typed data stack, one separate return stack and a base pointer that makes global variables reachable.
- Values are `int`, `float`, `string`, `object` and four engine structures (`effect`, `event`, `location`, `talent`). A vector is three floats; a user structure is the run of its members.
- Every instruction type-checks what it pops. A script that pops the wrong type, underflows or divides by zero is stopped; effects it already caused stay.
- An engine call names a routine by number and says how many arguments were pushed. Arguments come off the stack with parameter 0 on top.
- `STORE_STATE` snapshots the stack and the position of the code that follows. The next engine call that takes an `action` parameter consumes the snapshot. This is how delayed, assigned and queued code works.
- `OBJECT_SELF` is the object a script runs as. A hook runs as its owner. An assigned action runs as the object it was assigned to. Delayed code keeps the object that scheduled it.
- A condition script leaves a single `int` on the stack. A plain script leaves nothing.
- KotOR II has the same instruction set. It has more routines, shifted numbers for a few, and trailing default parameters on thirteen routines.

## KotOR I

### Cells and types

The stack holds cells. Each cell is one value and counts as four bytes of the original machine's stack.

| Script type | Cell content | Default when a script reserves one |
| --- | --- | --- |
| `int` | 32-bit signed integer | 0 |
| `float` | 32-bit IEEE float | 0.0 |
| `string` | byte string, single-byte code page | empty |
| `object` | an object id | the invalid object |
| `effect`, `event`, `location`, `talent` | an opaque handle owned by the engine | an empty structure |

Further rules:

- A vector is three float cells with x deepest and z on top.
- A structure is the cells of its members in declaration order.
- No stack cell has type `action`. It names a kind of parameter that receives saved state (see below).
- The invalid object is a fixed id. Scripts reach it through the constants `OBJECT_INVALID` and `OBJECT_SELF`. The instruction that pushes an object constant accepts 0 (the caller) and the invalid-object spellings only.
- Instruction operands that are offsets or sizes are byte counts and are always multiples of four.

Status: Confirmed. Running every script that wins in some module of an install, once, against a stub engine, ended with either an empty stack (plain scripts) or exactly one `int` (condition scripts) in every script that completed, with no exceptions. A mistake in cell accounting anywhere would leave cells behind. Evidence: content structure; reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`) agree on cell layout.

### Addressing

- Stack-relative offsets are negative: -4 is the top cell.
- Base-relative offsets are negative from the base pointer, which marks the cell that holds the saved previous base. -4 there is the topmost global.
- Every access must lie wholly inside the stack. Offset zero or positive is an error.
- A run starts with an empty stack and a base pointer of zero.

### Globals and calls

A compiled script that has global variables follows a fixed shape: push the globals, save the base pointer (which pushes the old one and re-bases), call `main`, restore the base pointer, drop the globals, return. The caller reserves a slot for the result, then pushes the arguments. The callee reads them by copying from the top, writes its result into the return slot and drops its own locals before returning.

Calls and jumps use a distance relative to the instruction itself. A call records where to come back to on a return stack that is kept apart from the data stack. A return pops it. A return with an empty return stack ends the script. Running off the end of the code also ends it.

Status: Provisional for the shape of the epilogue and the empty-return-stack rule (reference engine; content runs end this way). Restoring the base pointer from a cell that holds no valid base is a case content hits: one stock script arrives at the epilogue carrying a surplus cell when a random branch is taken. All three reference engines run it to the end. Cotoroid resets the base to zero and goes on (see In Cotoroid).

### Instruction effects

Binary operators pop the right operand first, then the left, and push the result.

| Group | Rule | Status |
| --- | --- | --- |
| Copy | Copy-down overwrites cells in place and pops nothing. Copy-top pushes copies. Both carry cell types along. | Confirmed (content structure) |
| Integer `+ - *`, negate, increment, decrement | Wrap at 32 bits. | Provisional |
| Integer divide and modulo | Truncate toward zero; the remainder takes the sign of the left operand. A zero divisor stops the script. | Provisional |
| Float arithmetic | Single-precision IEEE. An int mixed with a float is converted first. | Provisional |
| Float divide by zero | Stops the script (no infinity is produced). | Provisional |
| Comparison | Floats compare as IEEE values. Strings compare with ASCII case ignored (see Edge cases). Objects compare by id. | Provisional |
| Engine-structure equality | Handled by the engine; two cells of different engine types are an error. | Provisional |
| Whole-structure equality | Compares the two runs cell by cell. | Provisional |
| Logical and bitwise | `&&`, `\|\|` receive operands that are both already computed (no early exit at this level). | Provisional |
| Shifts | Left shift is two's complement. Both right shifts are arithmetic in Cotoroid's reading. Counts are taken modulo 32. | Unknown for the original (see open questions) |
| Vector arithmetic | Componentwise. Vector times or divided by float scales each component. | Provisional |
| `DESTRUCT` | Keeps a slice of the top cells and drops the rest. | Confirmed (content structure) |

### Engine calls

A call carries a 16-bit routine number and a count of pushed arguments.

1. Arguments come off in the order the routine declares them. The top cell is the first parameter, because the compiler pushed the last one first.
2. Each pop is type-checked against the routine's declared type.
3. A vector parameter pops three floats. An `action` parameter pops no cell: it takes the saved state of the last `STORE_STATE`.
4. The count in the instruction, not the routine's declaration, says how many arguments were pushed. When fewer were pushed than declared, the missing trailing parameters take the defaults written in the game's own `nwscript.nss`. When more were pushed than declared, the surplus cells are dropped.
5. The result is pushed. A vector result is pushed x first, z on top.

Content shows both off-count cases exist: a handful of shipped scripts were compiled against a different prototype and push one argument too few, or one too many, of the wrong type for the declared first parameter. The typed pop fails on a type mismatch for these. Whether the original fails the same way is not verified. Status: Provisional for items 4 and 5; Confirmed (content structure) for the existence of off-count call sites.

### Errors and limits

A script stops with an error when a pop meets the wrong type, the stack underflows or overflows, an offset or size is not a multiple of four, a jump lands on a byte that does not start an instruction, the call depth is exceeded, or a divide has a zero divisor. The machine does not roll anything back: effects the engine already applied stay applied.

The original's own limits for KotOR I (instruction cap, call depth, stack size) are Unknown. Across all shipped scripts one run needed at most a couple of thousand instructions, a call depth of six and about two hundred stack cells, so a cap of that order cannot be told apart from none.

### Return values

A script run produces the top cell as its result when it ends. A condition script (a "starting conditional") has a result slot reserved before its entry and leaves exactly one `int`. The engine reads that as true or false. The result of a plain script, or of a deferred block, has no meaning.

### Deferred code: `STORE_STATE`

Delayed code, assigned code and queued code is written in a script as a block that looks like an inline statement:

```nwscript
// shape only (example); not game content
DelayCommand(1.5, SomeCall(oTarget));
```

The compiler turns the argument into a `STORE_STATE` followed by a jump over the block and then the block itself, which ends in a return. `STORE_STATE` takes two sizes: how many bytes of globals and how many bytes of locals to keep.

At the `STORE_STATE`:

- The globals are the cells just below the base pointer. The locals are the top cells of the stack.
- The saved position is the instruction after the jump that skips the block: the `STORE_STATE` address plus 16 in KotOR I's encoding.
- The running script's identity and its context (who `OBJECT_SELF` is) are kept with it.

The snapshot waits in a single register. The next engine call that has an `action` parameter takes it and clears the register. The compiler never emits two `STORE_STATE` before one taking call, so the register never needs to hold two.

When the deferred block runs, the stack is rebuilt as the saved globals followed by the saved locals, the base pointer points just past the globals, the return stack is empty, and execution starts at the saved position. The block's own return ends the run. A block resumed with the same engine state behaves the same each time.

Status: Provisional for the capture and resume rules. All three reference engines agree on the resume position and on the stored globals being the slice below the base pointer (one engine stores it shifted by one cell, which loses the deepest global; that reading does not match the others and is not adopted). The snapshot is single-use; content produced thousands of captures per install, each consumed by a taking call. Evidence: reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`); content structure.

### Who runs deferred code: `OBJECT_SELF`

`OBJECT_SELF` is the object a script runs as. The constant 0 in an object operand resolves to it.

| Start | `OBJECT_SELF` | Status |
| --- | --- | --- |
| A hook (spawn, heartbeat, enter, dialogue and so on) | the object that owns the hook | Confirmed for the dialogue hook (see [events.md](events.md)); Provisional otherwise |
| `AssignCommand(o, action)` | `o` for the block; the caller keeps its own identity before and after | Confirmed |
| `DelayCommand(t, action)` | the object that called it | Provisional |
| An action added to a queue (`ActionDoCommand`) | the object whose queue it is | Provisional |
| `ExecuteScript(name, o)` | `o` | Provisional |

How an assigned action behaves is observed in play on KotOR I. Say A calls `AssignCommand` for a distinct, valid, idle creature B, and the block changes a value G stored on A from 1 to 2.

1. A's own read of G right after the call still returns 1.
2. A reaches the last statement of its script before B's block starts.
3. B's block runs with B as `OBJECT_SELF` and sets G to 2.
4. A delayed callback of A scheduled before still sees A as `OBJECT_SELF` and reads 2.

The same holds when B is in the middle of a timed wait: the wait does not stop B's block from starting, and B still reports the wait as active while the block runs. The wait finishes afterward.

So an assigned block is not immediate. It is work due now, which starts after the calling script returns.

Status: Confirmed for the cases above (original play; synthetic test `assign_command_runs_after_the_caller_with_the_assignee_as_self`). Not covered: self-assignment, the assignee in combat, other action states, a caller that is not the player. Those are Unknown.

### Order and timing of deferred code

- Pending deferred entries with exactly equal due times keep the order they were submitted in. A newly submitted tie goes after the ones already pending. Status: Provisional (behaviour description). Synthetic test `delay_command_orders_by_due_tick_then_creation`.
- Equal requested durations do not make equal due times: the due time is the time of the call plus the delay.
- A zero delay is not a one-frame yield. A zero-delay child scheduled by a delayed parent can start in the same processing pass that ran the parent, after the parent returns, when its due time equals that pass's cutoff. Status: Confirmed for a delayed parent running as the player (original play).
- A processing pass is unrelated to a drawn frame and has no set duration. No frame rate, timer quantum or absolute latency is known. Delay durations are requests, not promises of elapsed time.
- If the object a deferred entry belongs to has been removed from the world before the entry is delivered, the entry is dropped and its block never runs. Asking for removal does not make the object invalid at once: it can stay valid after the request returns. What counts is when it is actually gone. Status: Provisional (original play). An object destroyed through the "no fade" form was the case tested.
- The time base of a delay (the unit of resolution and how it rounds) is Unknown.

### Event data on deferred code

Some script routines read "event data": the entering object, the exiting object, the user-defined event number. A deferred block does not run from an event, so what it reads is a separate question.

- A block deferred by a script that itself was running as the area or the module on entry, with a valid entering object, reads that entering object when it resumes. This holds for a delayed block, an assigned block and a directly executed script. It also holds for a delayed block started from inside an assigned block (a second hop).
- When the scheduling script ran as a creature and had no entering object of its own, the resumed block reads the invalid object.
- What decides it is the context of the scheduling script; the form of deferral does not matter.

Status: Provisional. This rests on one area entry load. Trigger, door, encounter and other contexts were not tested. Whether the value travels with the saved work or is read from the object that kept it is not separated. The values of "triggerer" and the user-defined number on deferred blocks are Unknown.

### Script parameters

KotOR I scripts receive nothing through the stack at entry. Their inputs are:

- Event data read through routines (entering object, user-defined event number and so on), set by whatever started the script.
- The one number passed by `ExecuteScript` and read back with `GetRunScriptVar`. It is -1 when not set.

Status: Confirmed that both routines exist in KotOR I (content structure). The exact behaviour of the number is Provisional (reference engine: xoreos, reone at the commits in the Evidence table).

## KotOR II

### Same instruction set

Status: Provisional (`behaviour description`) for the three points below. Everything else in the KotOR I section (stack layout, instruction effects, `STORE_STATE`, `OBJECT_SELF`, deferral order, event data) is **not checked** for KotOR II.

- Compiled scripts use only the opcode range KotOR I uses.
- There are the same four engine structure types.
- A resource that is not compiled bytecode is refused before anything runs.

### Observable limits

Status: Provisional (`behaviour description`).

| Situation | Outcome |
| --- | --- |
| Scripts running inside one another | A script started from inside a script, several levels deep, is refused at a depth of about eight levels and does not run; whether the eighth or ninth level fails is Unknown. KotOR I: not checked. |
| A very long-running script | One run is cut off after about 131,000 instructions. KotOR I: not checked. |
| A resource that lacks the compiled-script header | Refused; nothing of it runs. |
| An unknown opcode, a wrong-typed pop, an underflow, or a division or modulo by zero (integer or float) | The script stops. KotOR I: Unknown for the zero divisor. |
| An engine call that reports failure | The script stops at once. Effects already applied stay. |
| A script started with `ExecuteScript` that cannot load or fails (missing, no header, too deep, over the instruction limit, a zero divisor, or a failing call) | Only the started script stops. `ExecuteScript` returns no value and never reports the failure, so the calling script carries on with its next instruction. |

### The KotOR II dialect

All Provisional (`behaviour description`) unless stated.

| Measure | KotOR I | KotOR II |
| --- | --- | --- |
| Routines | 772 | 877 |
| Constants | 1,490 | 1,805 |
| Engine structure types | 4 | 4 |

The numbering is not simply extended:

- Four KotOR I routines numbered 768 to 771 (movie queue helpers and one door routine) sit at 805 to 808 in KotOR II.
- KotOR II's 768 to 771 are four different routines, including `GetScriptParameter`, `SetFadeUntilScript`, `EffectForceBody` and `GetItemComponent`.
- Numbers 772 to 876 are new.

A script compiled for one game must not be run against the other game's routine table. A call resolves its number against its own game's `nwscript.nss`.

### Extended routine parameters

Thirteen routines that exist in KotOR I take extra trailing parameters, with defaults, in KotOR II. A script written for the older shape still works for every one of them except `EffectResurrection`, whose call always reads the percent.

| Routine (number) | Added parameter(s) |
| --- | --- |
| `CreateItemOnObject` (31) | hide-message flag |
| `EffectResurrection` (82) | hit-point percent |
| `EffectDeath` (133) | no-fade-away flag, after the two it already had |
| `ShowUpgradeScreen` (354) | character, two disable flags (item creation, upgrading), replacement table name |
| `AdjustAlignment` (201) | leave-companions-alone flag |
| `ActionStartConversation` (204) | bark x, bark y, keep-queued-actions flag |
| `DestroyObject` (241) | hide-feedback flag |
| `GetIsInCombat` (320) | count-only-real-combat flag |
| `MusicBackgroundChangeDay` (428), `...Night` (429) | streaming-music flag |
| `BarkString` (671) | bark x, bark y |
| `ShowPartySelectionGUI` (712) | two forced companion slots, an allow-cancel flag |
| `PlayMovie` (733) | streaming-music flag |

Behaviour of the thirteen routines (Provisional, `behaviour description`):

| Routine | With the new parameter at its default | With it set |
| --- | --- | --- |
| `BarkString`, `ActionStartConversation` | bark box at its usual place | -1 on one axis keeps the usual place on that axis; other values are placed on an 800 by 600 reference scaled to the screen |
| `AdjustAlignment` | the player's alignment moves (clamped to 0 to 100), the global alignment number scripts read is updated, and the alignment of every companion slot is recomputed | neither the global number nor any companion changes, whatever the size of the shift; whether the player's own alignment still moves is not stated |
| `CreateItemOnObject` | an item put straight into a party member's pack plays a pickup sound and shows the acquired-item notice | no sound, no notice |
| `DestroyObject` | the destruction shows feedback | no feedback |
| `GetIsInCombat` | both real combat and script-set fake combat count | only real combat counts |
| `MusicBackgroundChangeDay` | the track change always takes effect | (streaming flag changes how it is played) |
| `MusicBackgroundChangeNight` | the change takes effect only if the track differs from the stored night track | same |
| `PlayMovie` | area music stops and a few movie-linked milestones are checked before it plays | both skipped |
| `ShowPartySelectionGUI` | no forced members, no Cancel | the forced members (slots 0 to 11) are fixed in the selection; the screen offers Cancel if allowed |
| `ActionStartConversation` | a queue is cleared first; descriptions differ on whether it is the caller's or the requested object's ([conversations.md](conversations.md)) | they stay queued |
| `EffectResurrection` | the declaration gives 0, but the call always reads the percent, so a call that leaves it out is malformed. The effect is an instant resurrection that carries the percent; what the percent does to the hit points restored is Unknown | (as left) |
| `EffectDeath` | the flag is off; it travels in the effect with the spectacular-death and display-feedback settings. What it does at death is Unknown | (as left) |
| `ShowUpgradeScreen` | the item opens first (an item that is given but not valid cancels the call); no character, both flags off, no replacement table | the flags are kept as plain on or off and an empty table name means none. What each flag removes from the screen is Unknown |

Which optional arguments of `ActionStartConversation` are read depends on the argument count the call carries:

| Argument count | Optional groups read |
| --- | --- |
| 5 | none |
| 6 to 10 | the six ignore-object names are demanded and not all present, so the call is malformed |
| 11 | the six ignore-object names |
| 12 | plus the use-leader flag |
| 13 | the same as 12; bark x and bark y are not read |
| 14 | plus bark x and bark y |
| 15 | plus the keep-queued-actions flag |

Valid argument counts of `ShowUpgradeScreen`: 1, 2, 4 or 5 (the two flags come together, so exactly 3 is malformed); 1 takes only the item, 2 adds the character, 4 adds both flags, 5 adds the table name. `ShowPartySelectionGUI` takes both forced slots together once the count is above two, and the cancel flag at four. `EffectDeath` takes each of its three parameters when the count reaches it; `EffectResurrection` always takes its one.

The visual and audio effects (the toast for hide-feedback, bark clipping at screen edges, the Cancel button, music fades) are Unknown.

### `GameTraits`

The dialect difference is read from content (the profile's `nwscript.nss`), not held in a `GameTraits` field.

## Edge cases

- **String compare case.** The reference engines split: one compares strings without regard to case, two do not. The original is Unknown, also inside a whole-structure compare.
- **Float division by zero.** xoreos stops the script, reone clamps the divisor, KotOR.js yields infinity. The original is Unknown for KotOR I; KotOR II stops the script (Provisional).
- **Integer divide of the minimum value by -1** does not fit in 32 bits. The original is Unknown.
- **Unbalanced `main`.** A script that leaves one extra cell before restoring the base pointer is run to its end by all three reference engines. The original is Unknown.
- **An object constant other than 0 or an invalid spelling.** The compiler emits only those. The original is Unknown.
- **A deferred block whose owner is gone** is dropped without running (see Order and timing).
- **A queued destruction request** does not make the target invalid until the removal happens.
- **Self-assignment and nested assignment.** Not covered by evidence in either game.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Stack cell model; plain scripts end empty and condition scripts end with one `int` | Confirmed | Not checked | content structure |
| First parameter is the top cell at an engine call; defaults fill missing trailing parameters | Provisional | Provisional | reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`); behaviour description (KotOR II) |
| `STORE_STATE` resume position and globals slice | Provisional | Not checked | reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`); synthetic test `store_state_captures_and_resume_reproduces_stack_and_result` |
| Single-use saved-state register | Provisional | Not checked | reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`); synthetic test `an_action_with_an_action_parameter_consumes_the_stored_state` |
| Assigned block runs after the caller returns, as the assignee | Confirmed | Not checked | original play; synthetic test `assign_command_runs_after_the_caller_with_the_assignee_as_self` |
| An active wait does not block an assigned block | Confirmed | Not checked | original play |
| Zero-delay child can start in the same pass | Confirmed | Not checked | original play |
| Equal due times keep submission order | Provisional | Not checked | behaviour description; synthetic test `delay_command_orders_by_due_tick_then_creation` |
| Delayed work for a removed object is dropped | Provisional | Not checked | original play |
| Entering object survives deferral in area and module entry context | Provisional | Not checked | original play |
| Shift semantics and integer edge cases | Unknown | Not checked | synthetic tests `ushrightii_is_an_arithmetic_shift`, `integer_edge_cases` (Cotoroid choices) |
| Nesting limit, instruction cap, header refusal | Unknown | Provisional | behaviour description |
| A failure in a script started by `ExecuteScript` never stops the caller | Not checked | Provisional | behaviour description |
| An engine call that reports failure stops the run | Not checked | Provisional | behaviour description |
| KotOR I routine and constant counts | Confirmed | Not checked | content structure |
| KotOR II routine and constant counts, shifted numbers 768 to 771 | Not checked | Provisional | behaviour description |
| Extended trailing parameters on thirteen routines and their effects, the argument counts that read them | Not checked | Provisional | behaviour description |
| What the resurrection percent, the no-fade flag and the upgrade-screen flags do | Not checked | Unknown | — |

## In Cotoroid

- The interpreter is Cotoroid's own code, written from the reference engines' behaviour, content checks and synthetic tests; nothing was ported. [specs/ncs-vm.md](../../../specs/ncs-vm.md), [ADR-0011](../../adr/0011-ncs-vm-semantics.md).
- Choices where the original is Unknown: right shifts are arithmetic; divide by zero and the minimum value divided by -1 stop the script; strings compare with ASCII case ignored; a bad base-pointer restore resets the base and the run continues; a saved continuation is bound to its script's digest and dropped if the script differs. The spec lists the deciding tests.
- A chain of zero-delay work (a script that keeps queueing the next link through `DelayCommand(0.0, ...)` or `AssignCommand`) runs on within its tick for up to 8 hops from the start of the chain; the next link waits for the next tick, and a warning line is written the first time a script is put off. The limit is Cotoroid's own; no limit of the original is known. [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 44.
- Cotoroid cuts a run at 131,071 instructions and refuses a ninth nested run in both games; the numbers come from a KotOR II description; KotOR I not checked; whether the eighth or ninth level fails is Unknown. A script left unrun or cut off adds a warning line to the script log. Stack size, call depth and string length are Cotoroid's own; the original's are unknown and not emulated. [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 43.
- Delays use ticks: `round_half_even(f x 60)`, ordered by due tick then submission ([specs/scheduler.md](../../../specs/scheduler.md), [ADR-0012](../../adr/0012-scheduler-and-script-events.md)). A choice.
- Routine numbers come from the profile's own `nwscript.nss` ([ADR-0009](../../adr/0009-engine-action-registry.md), [specs/games.md](../../../specs/games.md)). The streaming-music flag is ignored.

## Open questions

- (KotOR I) What are the original's instruction cap, call depth limit and stack limit?
- (KotOR I) What does the original do for the two right-shift opcodes and for shift counts of 32 or more or negative?
- (KotOR I) What does the original do on integer divide by zero, the minimum value divided by -1, and float divide by zero?
- (KotOR I) Does a whole-structure string compare ignore case?
- (KotOR I) What time base does a delay use, and how does it round?
- (KotOR I) How do self-assignment, an assignee in combat, an assignee with other queued actions, and a caller that is not the player order against the caller's own script?
- (KotOR I) What does a deferred block read as triggerer, door user and user-defined event number? Does the entering object on a deferred block travel with the work or come from the keeping object? Do trigger and encounter contexts behave like area entry?
- (KotOR I) What happens to deferred blocks across a module transition (see [events.md](events.md))?
- (KotOR II) Are the stack model, instruction effects, `STORE_STATE` rules and deferral order the same as KotOR I's?
- (KotOR II) Does the nesting limit refuse the eighth or the ninth level?
- (KotOR II) What do the resurrection percent, the no-fade-away flag and the two upgrade-screen disable flags do when the effect is applied or the screen is shown?
- (KotOR II) Does `AdjustAlignment` with the leave-companions-alone flag still move the player's own alignment?
- (KotOR II) Which argument counts do shipped scripts pass to routines that read their trailing parameters only above a given count?
- (KotOR II) What does the player see for the hide-feedback flag, bark clipping, the cancel button and music fades?
