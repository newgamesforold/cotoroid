# ADR 0012: Scheduler, script events and protocol v3

- **Title:** The core scheduler: when scripts run inside the tick, continuations, action queues, budgets, object handles, and protocol v3
- **Status:** Accepted; amended by Amendment 1 (2026-10-22: world-free routines in the core's host, animation actions, protocol v4) and Amendment 2 (2026-10-22: command results, steering and the save contract; ADR-0013 to ADR-0015; the save contract additions are state in `World` until the Cotoroid save writer exists) and Amendment 3 (2026-10-22: the dialogue phase and the dialogue save state; ADR-0018) and Amendment 4 (2026-10-22: `ExecuteScript`, `GetRunScriptVar` and steering with dialogue replies) and the module-transition note of decision 11 (ADR-0023). Amended 2026-10-22 by ADR-0024: the tick gains a perception phase after movement, and `ScriptHook` gains `Perception` (creature `ScriptOnNotice`, `OnPerception`). Amended 2026-10-23 by ADR-0022 (combat): a new action kind, `Action::Attack`, committed while a round is in progress; the combat state (`World::combatants`, the dice position) joins the save contract. Amended 2026-10-23 by ADR-0025: the item action kind, `Action::Item`, one tick, not committed. Amended 2026-10-23 by ADR-0026: effects, the derived view, feats, skills, saving throws and experience. Amended 2026-10-23 by ADR-0028: `Action::Cast`, committed once started, saved with its queue; the power state joins the save contract; a power's impact script runs in the action phase. Amended 2026-10-23 by Amendment 5 (protocol v11): `CreateObject`, shapes, forced and away moves, effects at a place, plot experience and the map. Amended 2026-10-28 by Amendment 12: `SetIsDestroyable`'s first flag is read by the body fade, and a `Fade` job kind.
- **Date:** 2026-10-22
- **Decides:** the open interface of ADR-0011 ("Open interface: the scheduler"). **Amends:** ADR-0010 (protocol v2 becomes v3). Builds on ADR-0001 (tick), ADR-0006 (numbers), ADR-0009 (registry).
- **Choices pinned by tests without original-engine evidence** (heartbeat period and phase, `AssignCommand`, `DelayCommand` order, commandable, tag case, `SignalEvent`, `DestroyObject`, module transitions, and the animation rules of Amendment 1) are provisional.

## Context

This ADR makes the core run a module's own scripts (PLAN §4 Layers C and D). ADR-0011 gave the VM and the `Continuation` value and left open when continuations run, how they order against each other and against the world update, what happens to them when their object is gone, and how a save stores them. These are shared contracts (AGENTS.md rule 9: tick model, save schema, protocol), and determinism depends on every one of them.

The three references disagree on most of these points (`specs/scheduler.md` section 2): xoreos runs delayed scripts FIFO in milliseconds and fires no heartbeats; reone uses 6-second synchronised heartbeats and an action-queue `AssignCommand`; KotOR.js uses 3-second staggered heartbeats, a LIFO delay queue and an immediate `AssignCommand`. None defines a total order, since none needs to be deterministic. The original engine's behaviour is not observable here except through content and saves (AGENTS.md rule 4).

## Decision

### 1. Time base and rounding

All script time is in core ticks (60 Hz, ADR-0001). A delay of `f` seconds (`DelayCommand`, `ActionWait`, `DestroyObject`) is `round_half_even(f × 60)` ticks, computed in `f64` (exact for every `f32`). Zero, negative and non-finite delays are 0 ticks; delays are clamped at 2^42 ticks. A job "due at tick `t`" runs in tick `t`'s script phase.

### 2. Placement of `DelayCommand`, `AssignCommand` and `ActionDoCommand`

- `DelayCommand(f, a)` queues the continuation at `now + delay` with the caller as `OBJECT_SELF`.
- `AssignCommand(o, a)` queues the continuation **due now** (a zero-delay job) with `o` as `OBJECT_SELF`. It runs after the calling script returns and after every job queued before it (xoreos's model). An invalid `o` drops it at once (`InvalidAssignee`).
- `ActionDoCommand(a)` appends a `DoCommand` action to `OBJECT_SELF`'s action queue. It runs when it reaches the front, in the action phase (reone's and KotOR.js's model).
- `SignalEvent(o, e)` runs `o`'s `OnUserDefined` script **synchronously**, nested in the caller (all three references), up to 8 nested runs.

### 3. The tick and the total order

`World::step(commands)` runs five phases in a fixed order:

1. commands, in the order given;
2. the action phase: the module, the area, then entities in handle order, one step of each front action;
3. movement, entities in handle order;
4. the trigger phase: polygons in handle order against creatures and the player in handle order; crossings queue `OnEnter`/`OnExit` due now;
5. the script phase: jobs in `(due, seq)` order, `seq` being one creation counter per world, including jobs queued during the phase for this tick.

`EntityId` order is (index, generation). Within a phase nothing else decides order. This is the total order ADR-0011 asked for: phase, then handle (for per-entity work), then `(due, seq)` (for jobs). Two worlds with the same content, seed and commands produce the same events in the same order.

### 4. Load events and heartbeats

At load, due at tick 1: `Mod_OnModLoad`; creature `ScriptSpawn` in handle order; `Mod_OnClientEntr`; area `OnEnter` (both with the player as the entering object). Objects already inside a trigger at load are occupants without an `OnEnter`. Heartbeats: every object with a heartbeat hook, period 360 ticks (6 s, reone), all in step, first at tick 360, in the order module, area, entities by handle; each heartbeat re-queues itself before its script runs.

### 5. Action queues and the commandable flag

Each script object has an action queue; only the front action advances, one step per tick (`specs/scheduler.md` section 7). A frontend `MoveIntent` clears the entity's queue. A non-commandable object refuses new actions, `ClearAllActions` and frontend `MoveIntent`s (`RejectReason::NotCommandable`), each counted. The KotOR references store the flag without enforcing it; NWN documents the refusal, and that is the chosen behaviour, pinned by a test so contrary evidence shows up as a failure.

### 6. Object handles, dangling callers and destruction

- The VM's `object` encodes a script object: entities as `generation << 24 | index` (generation below `0x7E`), the module as `0x7E000000`, the area as `0x7E000001`, `OBJECT_INVALID` as `0x7F000000`. A handle whose entity is gone or has another generation is stale and reads as `OBJECT_INVALID` in every routine.
- `DestroyObject(o, f)` queues a destruction at `now + delay` (KotOR.js's deferral, for every entity kind). Destruction removes the entity from the world, the tag index and every trigger, and emits `EntityDestroyed`. The player cannot be destroyed.
- A continuation (delay, assign or action) whose `OBJECT_SELF` no longer exists when it comes due is **dropped** (`CallerGone`), never run with an invalid self. One whose program is not loaded or has another digest is dropped (`ProgramMissing`).
- Tag lookups ignore ASCII case (reone, KotOR.js); a match that needed case folding is counted. `GetObjectByTag(tag, n)` is the n-th match in handle order.

### 7. Budgets

- Per run: 100,000 instructions (content's largest stub-host run is 2,438; ADR-0011's VM default stays for tools).
- Per tick: 2,000,000 instructions over all runs, checked before each job after the first. Due jobs left over stay queued, in order, for the next tick (`ScriptBudgetHit { deferred }`); `DoCommand` actions wait; a synchronous nested run is refused (`ContinuationDropped { TickBudget }`). At least one job runs per tick.
- Nesting: 8 synchronous runs (`ContinuationDropped { NestingLimit }` beyond).

### 8. Unimplemented routines

A routine without a core handler returns its type's default, is counted per routine name, and emits `ScriptActionUnimplemented` (fallback mode, the default). Strict mode aborts the script at the call (`unbound_action`) and is used by tests. Scripts can be switched off (no `nwscript.nss` in the stack, or `--no-scripts`); the world is then exactly the ADR-0010 world.

### 9. Locals, globals and plain flags

Local booleans 0..=95 and local numbers 0..=7 (signed bytes) per object, the shape of `SWVarTable` in every original save; out-of-range access is ignored and counted. Globals are those `globalcat.2da` declares; numbers are signed bytes (wrapped and counted), undeclared names read the default and are counted. `Plot`, `Min1HP`, `Locked` and the encounter-creature flag are plain data until combat and use exist.

### 10. Saves

A Cotoroid save of a scripted world stores: the registry fingerprint (ADR-0009 decision 4); the `seq` counter; every queued job as `(due, seq, job)` with absolute ticks; every object's script state (tag, hooks, locals, action queue with its continuations, flags); the globals; and the `location` and `event` intern tables (append-only, so handles inside saved cells stay valid). Continuations are ADR-0011 `Continuation` values with their program digest. On load, a fingerprint mismatch drops every continuation, and a digest mismatch drops that continuation (`ProgramMissing`); neither ever resumes code against another script or another `nwscript.nss`. The types involved are serde types now; the save writer and its schema version are decided by their own ADR when the writer lands (AGENTS.md rule 9).

### 11. Module transitions

Until transitions exist, decided: the old module's queue and action queues are discarded on a transition, including continuations owned by the player, unless evidence from original saves shows that the engine carries them across.

**Amended by ADR-0023:** the old module is not discarded but kept whole, queue and action queues included, and resumes when the module is restored (its clock frozen while the player is away); nothing of it runs in the new module. The player's own action queue is cleared on a transition; the player's continuations in the old queue stay with the old module. The tick gains a seventh and last phase, **transition**, after the dialogue phase.

### 12. Protocol v3 (amends ADR-0010)

`PROTOCOL_VERSION` is 3. Additions, all integer or string data (ADR-0006):

- `CoreEvent::ScriptRan { tick, script, caller, source, outcome, instructions }`, `ScriptActionUnimplemented { tick, script, routine }`, `ContinuationDropped { tick, script, reason }`, `ScriptBudgetHit { tick, deferred }`, `EntityDestroyed { tick, entity }`, `TriggerEntered { tick, trigger, entity }`, `TriggerExited { tick, trigger, entity }`;
- `ScriptObject` (`Module`, `Area`, `Entity`), `ScriptHook`, `ScriptSource` (`Hook`, `Delay`, `Assign`, `DoCommand`), `ScriptOutcome` (`Completed`, `Aborted { kind, offset }`, `BudgetExhausted`), `DropReason` (`CallerGone`, `ProgramMissing`, `InvalidAssignee`, `NestingLimit`, `TickBudget`);
- `RejectReason::NotCommandable`.

A destroyed entity leaves the snapshot; its `EntityDescriptor` stays in the `ModuleView`, so frontends index entities by descriptor and look them up by id (`entity_alive`), and indices never shift. Script log output (`PrintString`) is not part of the protocol.

## Consequences

- Every protocol-v2 hash changes with the version, and a module run's hash now covers its scripts' events. The synthetic replay (no scripts) changes only through the snapshot's version field: `simulate --synthetic --ticks 1000 --seed 42` is now `5e256f2d...8d2d`, `--ticks 500 --seed 7` is `77003164...ee28`. No test pins a hash value. The Godot headless run and the pure-Rust run of the first module give the same hash for both profiles.
- The fallback keeps content running while most routines are missing, and makes the gap measurable: the counters are the implementation backlog. Fallback defaults can create artificial behaviour (a loop on a world-free routine that returns 0 hits the per-run budget; an unimplemented animation action makes an ambient loop re-run every tick). These are reported as fallback artefacts, not engine bugs.
- `AssignCommand` as a zero-delay job means the assigned code runs later in the same tick, not inside the caller. A script that relies on the assignee having acted before its next statement would differ; no such case is known.
- Enforcing `commandable` may refuse actions that the original engine accepts. The test that pins it names the decision.
- Synchronised heartbeats concentrate work on every 360th tick (the busiest tick of the first module is about 103,000 instructions, 5 % of the tick budget).

## Alternatives considered

- **Heartbeats staggered per object (KotOR.js).** Rejected for now: no evidence for a particular stagger, and in-step heartbeats are simpler to reason about. Revisit if original saves or timing evidence show a stagger.
- **LIFO for equal due times (KotOR.js).** Rejected: FIFO is what xoreos and reone do and what scripts that queue several zero delays read as.
- **`AssignCommand` immediately, nested in the caller (KotOR.js).** Rejected: it makes `OBJECT_SELF` change mid-script and lets one script's assignment re-enter another object's scripts without a bound.
- **`AssignCommand` through the assignee's action queue (reone).** Rejected: it would be blocked by an unrelated queued move and by the commandable flag, which neither xoreos nor the NWN documentation implies.
- **Milliseconds or floating seconds as the time base.** Rejected: the tick is the only clock of the core (ADR-0001), and a float timer would make order depend on rounding at every comparison.
- **Running destroyed callers' continuations with `OBJECT_INVALID` as self.** Rejected: routines would act on nothing and hide the event; dropping is visible.
- **Instruction budget only per run.** Rejected: event scripts that signal each other fan out exponentially within the nesting limit; the per-tick budget bounds a tick's work.

## Amendment 1 (2026-10-22): the world-free routines in the core's host, animation actions, protocol v4

Follow-up on the world-free host. It changes the interface of ADR-0012 in four places and nothing else: decisions 1 to 12 stand, except where this section says so.

### A1. Dispatch: the core's handlers, then the world-free handlers, then the fallback

The core binds two sets of handlers by routine name and exact signature (ADR-0009): its own world routines (`script/routines.rs`) and every handler of `cotoroid-ncs::actions` (`world_free_binder`). A call runs the core's handler if the routine has one, else the world-free handler, else the fallback of decision 8. A routine in both sets (`PrintString`, `Location`, `GetPositionFromLocation`, `GetFacingFromLocation`, `EventUserDefined`, and the two `GetDistanceBetweenLocations` routines) is the core's. Both kinds count as implemented (`implemented_calls`); `world_free_calls` counts the second kind alone. Binding: a world-free handler whose signature differs from the profile's `nwscript.nss` refuses the engine (ADR-0009 decision 5); a world-free handler whose routine the file does not declare is not an error (it is counted, `world_free_extra`), because the registry of a test declares few routines. Strict mode (decision 8) now aborts only for routines in neither set.

### A2. The environment of the world-free handlers

`World` implements `cotoroid_ncs::actions::ActionEnv`:

- **Random.** One ChaCha8 stream per world: stream 1 of the generator seeded with the world's seed (the world's own movement draws use stream 0 of the same seed, so scripts cannot change where a wandering entity goes, and the reverse). `Random` and `dN` consume it through `ScriptRng::below` exactly as `specs/engine-actions.md` pins (rejection sampling; `Random(n <= 0)` draws nothing). It is world state: cloned with the world and part of what a save stores (A3). It is not hashed directly; its effects reach the determinism hash through the events the scripts cause, like every other piece of script state.
- **Log.** `PrintString`, `PrintInteger`, `PrintFloat`, `PrintObject`, `PrintVector` and `WriteTimestampedLogEntry` append `(tick, text)` to the script log (`ScriptState::log`), at most 4,096 entries (the rest are counted in `log_dropped`). The log is not part of the protocol (decision 12) and not of the hash.
- **Engine structures.** `effect`, `event` (other than `EventUserDefined`) and `talent` values made by the constructor routines live in a store of the world (at most 131,072 records; a full store aborts the calling script, as in `cotoroid-ncs`). Its handles start at 2^32 + 1. The core's own `location` and `event` tables (decision 10) keep their dense handles from 1, so a handle names one table: a signalled `EventSpellCastAt` cannot be mistaken for `EventUserDefined(n)`. The only world-free routines that take a `location` are the two `GetDistanceBetweenLocations` accessors; the core overrides them (they read the core's `location` table). The engine builder lists any other world-free handler that takes a `location` or an `event` argument (`location_event_hazards`), and a local test checks that the list is empty for both profiles.

### A3. Saves

The save contract of decision 10 adds: the structure store (its records, in handle order) and the position of the script random stream; the action queues add the `Animate` action (A4). A save that restores continuations restores these too, since cells may hold structure handles.

### A4. Animation actions

*(Amended by amendment 10: `PlayAnimation` clears and holds the head, a negative-duration creature clip of 0 to 32 is requested directly, speed is a magnitude, a non-positive length is unavailable, the clip resolves to the terminal `default`, and long repeats are dropped. Read this section with it.)*

`ActionPlayAnimation(nAnimation, fSpeed, fDurationSeconds)` appends an `Animate` action to `OBJECT_SELF`'s queue (a non-commandable object refuses it, like every action); `PlayAnimation` plays at once and takes no queue time (reone; KotOR.js puts it at the front of the queue). Timing authority is in the core (AGENTS.md): the length of an animation comes from the entity's MDL, `ModelTiming` (headers and animation records, no geometry), followed up the supermodel chain (the model's own animations first; at most 8 models), read once per distinct model at module load.

- **Which animation.** A script constant (`ANIMATION_*`) maps to candidate animation names per entity kind (`script/animation.rs`: creatures and the player; doors and placeables). The first candidate the model has is used, so `pause1` or `cpause1` follows the model. The names come from reone (`Creature::getAnimationName`) and KotOR.js (`animationConstantToAnimation`, read as `animations.2da` rows). A constant no table knows fails the action at once: no event, no time, counted per constant (KotOR.js does the same). Constants that no reference maps (worship, the second and third victory, ...) are absent from the tables and therefore unknown.
- **How long.** The action holds the queue for `n` ticks. The action's first step is its first tick, so the next action's first step is `n` ticks later; `n` of 0 or 1 both mean the next tick (as `ActionWait`).
  - A fire-and-forget animation plays once: `n = round_half_even(length x 60 / speed)`; the duration argument is ignored (the declaration says so).
  - A looping animation with a negative duration (`-1.0` in content) loops "until the next animation is applied": it holds the queue for no time.
  - A looping animation with a positive duration loops for `round_half_even(seconds x 60)` ticks (at least 1).
  - A looping animation without a duration plays one cycle, as a fire-and-forget one (KotOR.js).
  - Speed is in thousandths, `round_half_even(speed x 1000)` within `1..=1,000,000`; a non-positive or non-finite speed is 1.0.
  - When a length is needed and the model does not supply it (the entity has no model, or neither it nor its supermodels have the animation), the animation takes 60 ticks (`UNAVAILABLE_ANIMATION_TICKS`), counted in `animation_length_unavailable`. This is a documented rule, not an observation of the original.

### A5. Protocol v4 (amends ADR-0010 and decision 12)

`CoreEvent::AnimationStarted { tick, entity, animation, looping, speed_milli, ticks }`, emitted when the animation starts (when an `Animate` action first reaches the front of the queue, or at once for `PlayAnimation`). `animation` is the animation's name in the entity's model, `speed_milli` the playback speed in thousandths, `ticks` how long it plays counted from `tick` (`None` for a loop until the next animation). A frontend plays the named clip if its model has it and ignores the event otherwise; it never decides how long the action holds the queue. The versioning rule of the protocol crate ("bump `PROTOCOL_VERSION` when the wire shape changes", used for v2 and v3) makes this **v4**; the version is a plain integer, so a "v3.1" does not exist. Every snapshot carries the version, so every hash changes with it. The Godot adapter keeps the latest cue per entity (`Stepper::animation_cue`, `CotoroidWorld.entity_animation_*`) and `module.gd` starts the matching clip of the converted model; the headless Godot run and the pure-Rust run still give the same hash.

### Consequences

- The fallback artefacts that this ADR listed (a loop on a world-free routine; an ambient loop on an unimplemented animation action) are gone for the routines that now exist; the module-run numbers are not kept here.
- The animation name tables are data from two references and cover only the constants they map; they will have gaps and mistakes that only the original's behaviour can settle.
- An `Animate` action reads the model when it first reaches the front of the queue, so the event comes one tick after the script queued it (the original may start it in the same tick).
- Protocol-v3 hashes are not comparable with v4 hashes (every recorded hash, including the synthetic replay, changes).
- The synthetic replay (no scripts) changes only through the snapshot's version field: `simulate --synthetic --ticks 1000 --seed 42` is now `c654a818...bf56d` (was `5e256f2d...8d2d`), `--ticks 500 --seed 7` is `7300c0f1...c50e` (was `77003164...ee28`). No test pins a hash value.

## Amendment 2 (2026-10-22): command results, steering and the save contract (ADR-0013 to ADR-0015)

Written when ADR-0013, ADR-0014 and ADR-0015 were accepted (2026-10-22). Decisions 1 to 12 and Amendment 1 (A1 to A5, protocol v4) are not rewritten; they describe the code until this amendment is implemented (protocol v5).

- **Section 3 (the tick).**
  - Phase 1 emits exactly one `CommandResult` per command, in submission order, before any consequence event of that command (ADR-0013 decision 2). A rejected command changes nothing (ADR-0013 decision 3).
  - Phase 3 moves steering actors as well as path followers: each tick a `Steer` actor moves along its heading on the walkmesh and its facing turns toward the heading (ADR-0015 decisions 3 and 4).
- **Section 5 (action queues and the commandable flag).**
  - The frontend command that clears an entity's queue is any accepted player command that replaces actions (`MoveIntent`, a non-`Stop` `Steer`), and it clears only after validation (today's `MoveIntent` clears first, which is the bug ADR-0013 decision 3 fixes).
  - A steer cancels queued, not started actions. A started action is cancelled only if its kind is not committed; attack and power actions are committed once started (a decision), and the combat ADR builds that.
  - The commandable flag becomes one input to the wider validation of ADR-0014 decision 3.
- **Section 10 (saves).** The save contract adds `ControlState` (ADR-0014 decision 7), `Locomotion::Path` with its cause, and the `ActionId` counter (ADR-0015 decisions 1, 2 and 8). **Amended by ADR-0031:** native checkpoints save the core's `Steer` intent for exact continuation; the frontend reasserts held input after restore.
- **Amendment 1 (A5)** is unchanged.

## Amendment 3 (2026-10-22): the dialogue phase (ADR-0018)

Written with ADR-0018. Decisions 1 to 12 and Amendments 1 and 2 stand, except as follows.

- **Section 3 (the tick).** `World::step` gains a **sixth phase**, the dialogue phase, after the script phase: a conversation whose owner is gone ends; the player's accepted dialogue command of the tick applies; the line timer counts; a start requested during the tick (by an `ActionStartConversation` at the front of a queue in phase 2, or `BeginConversation` in phase 5) starts. Conditions, node scripts and end scripts run there at top level, in that order, against the tick's instruction budget; jobs they queue for the current tick run in the next tick's script phase. The total order is now: phase, then handle (per-entity work), then `(due, seq)` (jobs), then the fixed order of the dialogue phase.
- **Section 5 (action queues).** Two actions are added: `StartConversation` (`ActionStartConversation`) and `PauseConversation` (`ActionPauseConversation`, `ActionResumeConversation`); neither is committed (ADR-0015 decision 3).
- **Section 4 (hooks).** The creature `ScriptDialogue` hook (`ScriptHook::Dialogue`) fires when `ActionStartConversation` addresses the creature; the creature `ScriptEndDialogu` and placeable `OnEndDialogue` hooks (`ScriptHook::EndDialogue`) fire on the owner when its conversation ends.
- **Section 10 (saves).** The save contract adds the dialogue state (ADR-0018 decision 1, with the DLG digest) and the journal.

## Amendment 4 (2026-10-22): `ExecuteScript`, `GetRunScriptVar` and steering with dialogue replies

Written and implemented. Decisions 1 to 12 and Amendments 1 to 3 stand, except as this section says. Sources: the `nwscript.nss` comments, reone (`ExecuteScript` and `GetRunScriptVar` in `src/libs/game/script/routine/impl/main.cpp`, `ExecutionContext::scriptVar`) and xoreos (the 16-character name limit in `ExecuteScript`); KotOR.js's `ExecuteScript` loads the script by name and runs it as the target. These choices are provisional.

### A1. What `ExecuteScript` does

`ExecuteScript(sScript, oTarget, nScriptVar = -1)` (the `nwscript.nss` comment says oTarget runs sScript and then execution returns to the calling script, and that nothing happens if sScript is not a compiled script) runs the named script **now**, **nested** in the calling run, with `OBJECT_SELF` set to `oTarget`. The calling script resumes after the nested run has ended, whatever its outcome. The nested run is a run like any other: it emits its own `ScriptRan` (before the caller's, since it ends first), counts its instructions against the tick budget, and may queue jobs, actions and conversations on its `OBJECT_SELF`. The target is the module, the area or an entity; `OBJECT_INVALID`, a stale handle or a destroyed object makes the call do nothing (counted). The script name is read as a resref: trimmed, lowercase, cut at 16 characters (xoreos).

`ScriptRan { source }` of a nested run is `ScriptSource::Assign`: another object is `OBJECT_SELF`, which is what `Assign` means. A source value of its own would change the protocol, so none is added (the protocol stays v7); the run counters keep `ExecuteScript` apart (`ScriptStats::execute`).

### A2. Which scripts exist at run time, and the failure cases

The programs of a world are immutable after the load, so the load finds the scripts that `ExecuteScript` can name: after the hook scripts and the conversations' scripts are loaded, every loaded program is scanned for `ExecuteScript` calls whose script argument is a string constant (the `CONSTS` just before the call), and those scripts are loaded in turn, to a fixpoint. The conversation closure of ADR-0018 decision 2 and this closure run alternately until neither adds a program, so a conversation named only inside a script reached through `ExecuteScript` is loaded too. A computed name (a variable or an engine call) cannot be found without running the script: it is counted as a site that is not constant in the load report and fails at run time as a missing script.

A script that is not in the world's program set is **counted and skipped**: `ExecuteScript` does nothing, the caller continues, strict mode does not abort (the call is implemented), and the name is counted (`ScriptStats::execute.missing`, by name; `ScriptLoadReport::execute.missing` and `.unreadable` for the constant names the load could not read or decode). Nothing panics.

### A3. What the nested script sees of its caller

- **Event values.** The nested run inherits the caller's event data (`GetUserDefinedEventNumber`, `GetEnteringObject`, `GetExitingObject`, `GetLastSpeaker` for a dialogue hook): in the engine these are state of the running event, not parameters of a run. reone gives a nested run an empty event number and trigger; we copy instead because the K1 creature hooks (`OnDialogue`, `OnUserDefined`) hand off to a generic script that reads exactly these. The "last" accessors of an interaction (`GetLastUsedBy`, `GetLastOpenedBy`) are stored on the object (ADR-0020) and are seen whenever `OBJECT_SELF` is that object.
- **Globals, locals and the world.** Shared; nothing is copied.
- **The run variable** is A4. The caller's `OBJECT_SELF` is not visible to the nested run, except through objects it passes by tag, argument or event data.

### A4. `GetRunScriptVar`

`GetRunScriptVar()` returns the `nScriptVar` of the `ExecuteScript` call that started the current run (the `nwscript.nss` comment says this value is what `GetRunScriptVar` returns; reone returns the context's variable). A run started by anything else (a hook, a delay, a conversation) returns -1. The variable belongs to the run: a nested run's value does not leak into its caller, and the caller's value is back after it returns. A continuation (`DelayCommand`, `AssignCommand`, `ActionDoCommand`) keeps the variable of the run that made it, because the VM's continuation holds the script context (ADR-0011 decision 8). `ScriptContext::script_var` already carried it; the core now sets it.

### A5. The nesting limit

A nested run counts against the same limits as a synchronous `SignalEvent` (decision 7): **8 runs in one chain, the outermost included** (so a script that calls itself through `ExecuteScript` runs 8 times), and the per-tick instruction budget. Beyond either, the call is **refused**: `ContinuationDropped { NestingLimit }` or `{ TickBudget }`, counted (`continuations_dropped`, `execute.refused`), and the caller resumes as if the call had done nothing. A refusal is not an abort. The limit of 8 is provisional (the original's recursion limit is unknown). The depth reached is counted (`execute.by_depth`) so a content run can show whether 8 is ever near.

### A6. Routines next to it

`GetListenPatternNumber()` (the `nwscript.nss` comment says that in an onConversation script it gives the number of the matched string pattern, and -1 if none matched) was first implemented as **-1** (superseded by ADR-0022 amendment 1 and amendment 3: shouts and listen patterns are built; the rest of this paragraph is the first reading): shouts and listen patterns were not modelled (`SetListenPattern` and `SetListening` stay on the fallback), so no string ever matches. K1CP's creature dialogue hook for the first module hands off to a generic script that asks for this value and begins the conversation only when it is -1; the fallback's 0 would send it down the branch for a matched pattern. This is the one routine beyond `ExecuteScript` and `GetRunScriptVar` that the hand-off needed. When listening is built, the value comes from the match, and this line is replaced.

### A7. In continuations and dialogue scripts

`ExecuteScript` inside a continuation, a hook, a condition or a node or end script behaves the same: the run it makes nests in the run that called it. A dialogue script runs at top level of the dialogue phase (Amendment 3), so its nested runs have seven levels below it. A job queued by a nested run (a `DelayCommand`, an `AssignCommand`) belongs to the nested run's `OBJECT_SELF` and keeps its variable (A4); a conversation it starts (`ActionStartConversation` on its `OBJECT_SELF`, `BeginConversation`) takes the ordinary start paths of ADR-0018.

### A8. Steering combined with dialogue replies (CLI and driver)

`module run --steer-follow` and `--dialogue-choose` can be used together. The follower's decisions depend on what a conversation does to the player, so they cannot be computed in a private run without the replies; they are made live beside the dialogue driver, once per tick, from the world and the snapshot of the previous tick (`cotoroid_core::run_with_dialogue_driven`, a driver callback with the frontend's view).

- **Order inside a tick.** The script's commands up to its first `Interact`, the follower's `Steer`, the script's `Interact`s, then the reply. Ids are provisional in the live run.
- **A steering command while a conversation holds control** gets the result ADR-0014 decision 3 gives it: rejected `WrongContext` (the context table of ADR-0014 Amendment 2). An explicit `--steer` word shows it. The follower itself, like a frontend (ADR-0014 decision 1: a frontend may be stricter than the core), sends nothing while a lock blocks movement or a conversation holds control, and sends its held heading again when the leader is free. This also changes follow-only runs on content with a conversation: they no longer send a rejected steer every tick during it.
- **Replay.** The live run's steers and replies are numbered into the plain command list (moves, steers, followed steers, interactions, then replies) and that list is run again; the second run is the result, so the printed `--steer` and `--reply` words give the same hash. The two runs must end in the same snapshot, else the CLI fails (command ids reach events only).
- `--dialogue-auto` does not exist; `--dialogue-choose` is the automatic reply flag.

### Consequences

- With `ExecuteScript` running, K1CP's own scripts take branches that the fallback hid: in the first module the opening conversation sequence now runs from tick 8 and the content's first party conversation starts at tick 735 (it started at tick 5,029 before), so every recorded hash of that module changes, and an interaction tick chosen before may now fall inside a conversation.
- Clicking a creature whose dialogue hook hands off through `ExecuteScript` starts its conversation (`DialogueStarted { Begin { in_dialog_hook } }`).
- Routines the hand-off scripts call that are still on the fallback (`GetNearestCreature`, `GetLastHostileActor`, `GetName`, ...) return defaults and are counted.
- Implemented routines: 255 to 258 of 772; K1CP call-site coverage 69.24 % to 69.31 % (`ExecuteScript` 227 sites, `GetRunScriptVar` 14, `GetListenPatternNumber` 11).
- The protocol is unchanged (v7).

### Alternatives considered

- **A `ScriptSource::Execute` value.** Rejected for now: a protocol change (v8) and a new hash domain for a tag that tools can get from the counters.
- **Loading scripts on demand during a run.** Rejected: programs are shared, immutable data of the world and of saves (decision 10); a lazy store would make a run depend on what was read before.
- **Running `ExecuteScript` as a zero-delay job (like `AssignCommand`).** Rejected: the documented behaviour is that execution returns to the calling script afterwards; scripts such as the generic AI script rely on the nested effects being done when the call returns.
- **An empty event context for the nested run (reone).** Rejected, see A3.

## Amendment 5 (2026-10-23): objects made at run time, shapes, forced moves, effects at a place, plot experience and the map (protocol v11)

Written and implemented. **Status: Accepted** (provisional choices). Decisions 1 to 12 and Amendments 1 to 4 stand, except as this section says. The spec is `specs/scheduler.md` sections 15 to 18 and `specs/engine-actions.md` section 8.

The scripts of the opening ship's modules call routines that had no handler: `GetFirstObjectInShape`/`GetNextObjectInShape` (32 call sites in the first two modules), `ActionForceMoveToObject` (18), `ApplyEffectAtLocation` (15), `ActionMoveAwayFromObject` (8), `CreateObject` (8), `GivePlotXP` (3), `RevealMap` (1), `GetSubScreenID` (1), and, in a 6,000-tick run of the second module, `GetFirstInPersistentObject`. The two routines `SetIsDestroyable` and `GetAttemptedMovementTarget` were the next fallbacks on the standard runs and are built with them. `GetItemActivated` and `GetItemActivator` belong to the item work (ADR-0025).

### A1. `CreateObject(nObjectType, sTemplate, lLocation, bUseAppearAnimation)`

- **What it makes.** A **creature** (`OBJECT_TYPE_CREATURE`, from a `.utc`), a **placeable** (`OBJECT_TYPE_PLACEABLE`, a `.utp`) or a **waypoint** (`OBJECT_TYPE_WAYPOINT`; *amendment 37: it bears its `.utw` template's tag*; the template argument is the **tag**, as the `nwscript.nss` comment says, and there is no template). An **item** answers `OBJECT_INVALID`: ADR-0025 has no item on the ground, and an item with no holder would have no place in the item store. A **store** answers `OBJECT_INVALID` (not built). Any other type, an unreadable location and a template that is not in the catalog (below) answer `OBJECT_INVALID`. Each refusal is counted by reason (`ObjectsStats::refused`), and a missing template by name.
- **The same path as a GIT placement.** A created object goes through the steps `module.rs` takes for a GIT object, in the same order, with the same functions: the entity at the location (a creature is put on the walkmesh), its interaction data (`read_interactable`), its transition link, and for a creature its sheet (`CreatureSheet::from_utc`), perception ranges (`RangeTable`), known talents and name, then the items its `ItemList` and `Equip_ItemList` name (`ItemLoader`), the script state (`seed_state`: tag, `Plot`, `Min1HP`, `Locked`, conversation, locals; the hooks whose scripts are loaded), the model's animation timing and the descriptor for the frontend. A template is prepared **once, at module load** (`module/spawn_catalog.rs`), so a run reads nothing from the resource stack and cannot depend on what was read before (decision 10, Amendment 4 A2).
- **The catalog.** The programs of a world are immutable, so the templates a script can create are found the way `ExecuteScript` targets are: the install scans the loaded programs for `CreateObject` call sites whose type and template are constants (`ConstS`, `ConstI` just before the `ACTION`), reads those templates, loads their hook scripts and conversations, and scans the new programs in turn, to a fixpoint (`script/spawn_scan.rs`). For a program that has a call with a computed type or template, every other string constant of the program that names a creature or placeable template in the stack is taken too (the script that assigns `"name"` to a variable and passes the variable). A template no program holds a constant for cannot be found without running the script: its `CreateObject` answers `OBJECT_INVALID` and is counted by name at run time. The load report counts sites (constant and computed; item, store and waypoint sites), templates found, probes and hits, and the scripts the templates brought.
- **Ids, order and saves.** Handles are never reused (generation 0, ADR-0010). A created entity takes the next index after the entities that exist; the order of creation is the order scripts run in, which is fixed by decision 3, so the index is a function of the content, the seed and the commands. The world keeps `CreatedRecord { id, kind, template, position, facing, tick }` for every created object (serde), and `World::restore_created` makes them again at their handles on a freshly loaded module (a restore announces nothing and queues no work: the save carries the queue); `World::next_entity_index` and `raise_next_entity_index` let a save keep the handle of a destroyed entity unused. The entity's dynamic state (hit points, effects, items, position) is the generic entity state a save carries. At most 2,048 objects are created per world (`MAX_CREATED`); more are refused and counted.
- **Hooks.** A created creature's `OnSpawn` (`ScriptSpawn`) is queued **due now**: it runs in the same script phase, after the script that called `CreateObject` returns (reone runs the spawn script inside `createObject`; KotOR.js calls `onSpawn` as soon as the model has loaded). The first heartbeat falls due one period (360 ticks) after the creation, not on the module's global multiples. The creature perceives from the next perception pass (ADR-0024) and fights from its own scripts and its queue like a placed one. `bUseAppearAnimation` is counted and ignored (no appear animation is modelled).
- **What is not done.** A created placeable has no blocking footprint (the walkmesh index is built at load; counted), so it blocks nothing. A created door, trigger, encounter or sound is not made (`CreateObject` has no type for them in K1).
- **Protocol (v11).** `CoreEvent::ObjectCreated { tick, descriptor, creator }`: the `EntityDescriptor` a frontend would have found in the `ModuleView` (with `git_index: None`); `creator` is the entity whose script made it. `World::descriptor_of` finds a descriptor in the module view or among the created ones. A frontend that indexes entities by descriptor reads this event (the Godot adapter is a later part's work).

### A2. Shapes and persistent objects

`GetFirstObjectInShape(nShape, fSize, lTarget, bLineOfSight, nObjectFilter, vOrigin)` and `GetNextObjectInShape` select the entities whose position lies in the shape, by kind and, with `bLineOfSight`, by a clear line from the shape's centre (ADR-0024 `line_of_sight_between`; a world without a sight index lets everything through).

- **Shapes** (the profile's `SHAPE_*`; the table is in `specs/scheduler.md` section 16): a **sphere** is the distance to `lTarget` at most `fSize` in three dimensions, inclusive; a **cube** is each coordinate within `fSize` (half a side); a **cylinder** is on the ground plane within `fSize` of the segment from `vOrigin` to `lTarget`; a **cone** (and `SHAPE_SPELLCONE`) is between the apex `vOrigin` and `lTarget`, within `t * fSize` of the axis at the fraction `t` along it. A zero-length axis is the disc of radius `fSize` around `lTarget`. Integer millimetres in 128-bit arithmetic; an overflow is a result, never a panic; a negative size contains nothing. reone leaves shapes unimplemented; KotOR.js tests a sphere with a strict less-than for every shape. A cylinder or cone whose `vOrigin` is the zero vector (the default) starts at the caller's position, not at the area's origin (added 2026-12-03: a Force power's script leaves `vOrigin` out).
- **Kinds.** The `OBJECT_TYPE_*` bit of an entity: creature and player (1), door, placeable, waypoint, trigger, store, encounter, sound. The caller is included; a dead creature is not (decided 2026-12-03; until then it was included); cameras and the synthetic entity have no bit; there are no item or area-of-effect entities.
- **Order and iteration state.** `GetFirst...` collects the matches once, orders them by squared distance to `lTarget`, then by handle, and hands out the first; `GetNext...` the following ones. The list is a snapshot; an entity destroyed since is skipped (destruction is deferred to after the run, decision 6, so this cannot happen inside one run). The state is a cursor in the **run's frame** (`Frame::iterators`): a nested `ExecuteScript` run has its own, a run's cursor is dropped when it ends, and a `GetNext...` without a `GetFirst...` in the run answers `OBJECT_INVALID` (counted). A save is taken between ticks, when no run is in progress, so **there is nothing of the iterators to save**; they need no serde.
- **Persistent objects** (`GetFirstInPersistentObject`, `GetNextInPersistentObject`). In the shipped content the "persistent object" is a trigger whose residents the heartbeat script walks (KotOR.js iterates a trigger's occupants). The routines list the occupants of the trigger or encounter polygon the trigger phase already tracks (creatures and the player), in handle order, filtered by `nResidentObjectType`; both `PERSISTENT_ZONE_*` values read the same list. An object that is not a trigger or an encounter answers `OBJECT_INVALID` (counted): the core has no area-of-effect object, and K1 has no routine that makes one.

### A3. Movement actions

- **`ActionForceMoveToObject(oMoveTo, bRun, fRange, fTimeout)` and `ActionForceMoveToLocation(lDestination, bRun, fTimeout)`** queue a `MoveTo` with a time limit (`force_ticks_left`), through the ADR-0015 path follower. Arriving within `fRange` ends the action. KotOR.js documents its move action's last parameter as the time to search for a path before jumping to the object, default 30; the core takes that as the rule: **when the time runs out the subject is placed at the goal** (the effect of `ActionJumpToObject`, with the walkmesh height) and the action ends (`EntityMoved` if it moved). Until then a plan that fails (goal off the mesh, no path) leaves the action waiting, and a path that ended short (blockers held it, ADR-0015 amendment 4) plans again; both retry every 60 ticks; a path that ends at its goal counts as arrived. A goal object that is gone ends the action. A timeout of zero, a negative one or a non-finite one is the default 30 s. The forced move is not committed (ADR-0015 decision 3): a steer or `ClearAllActions` cancels it. KotOR.js's `moveToObject` raises the range to at least 1.5 m; the core uses the range given.
- **`ActionMoveAwayFromObject(oFleeFrom, bRun, fMoveAwayRange)`** queues `Action::MoveAway`. When it reaches the front it computes the point `fMoveAwayRange` from `oFleeFrom` on the ground line from it through the subject (KotOR.js) and becomes an ordinary move to that point. Already at least that far away, an object that is not an entity, or no point on the walkmesh (the full range, then 3/4, 1/2 and 1/4 of it, each further away than the subject is) ends the action at once (counted). A subject on top of `oFleeFrom` moves along its facing. `bRun` is ignored.
- `Action::MoveTo` gains `force_ticks_left` (`#[serde(default)]`) and the queue gains `MoveAway`, so a saved queue carries both.

### A4. `ApplyEffectAtLocation(nDurationType, eEffect, lLocation, fDuration)`

The effect record is walked through `EffectLinkEffects` and the sub-type wrappers. Each `EffectVisualEffect` leaf becomes `PresentationChange::VisualEffectAtLocation { effect, position, permanent, ticks }` (ADR-0029's presentation events; protocol v11); `ticks` is the duration of a `DURATION_TYPE_TEMPORARY` effect, 0 otherwise. Every other effect (damage, death, a state) has no creature to act on at a place and **does nothing**; it is counted by constructor name. K1 has no constructor for an area-of-effect object. The core times nothing: a frontend plays the effect.

### A5. Other routines

- **`GivePlotXP(sPlotName, nPercentage)`.** The profile's `plot.2da` has the columns `xp` and `label`; the first row whose label equals the name (case ignored) gives `xp`. The award is `xp * nPercentage / 100` (integer division, towards zero; a negative percentage or a result of 0 gives nothing) to **each member of the active party** through `change_experience` (ADR-0026 decision 6): a pending level, `ExperienceChanged` and the level-up policy behave as for `GiveXPToCreature`. KotOR.js gives the amount to the player only; the K1 party shares one pool, so members receive the same amount here. A name the table lacks awards nothing and is counted by name. Dialogue nodes with a plot index (ADR-0018 counts them) are not wired to this yet.
- **`RevealMap(vPoint, nRadius)`.** A radius below 0 (the default) reveals the whole map, otherwise the disc of `nRadius` map cells around the point. The state is `PresentationState::map` and `WorldSnapshot::presentation.map` (`MapView`: `all`, up to 256 reveals, a drop counter), with a `PresentationChange::MapReveal` event. The core models no fog of war.
- **`GetSubScreenID()`** answers `SUBSCREEN_ID_NONE`: a screen is frontend state, and ADR-0016 keeps UI state out of the world.
- **`SetIsDestroyable(bDestroyable, bRaiseable, bSelectableWhenDead)`** keeps the three flags on the calling creature (`ObjState::corpse`, serde; KotOR.js does the same); the core removes no corpse, so nothing reads them yet. **`GetAttemptedMovementTarget()`** answers the object a `MoveTo` at the front of the caller's queue aims at, else the last object one aimed at (`ObjState::last_move_target`, serde), else `OBJECT_INVALID` (KotOR.js always answers invalid).

### A6. Tooling

For runs of content scripts that the chain of events would reach later (the opening stops at the party selection screen), `module run` gains the test-only flags `--load-script SCRIPT` (load a script, and what it hands off to and creates, as if a hook named it: `load_module_with_scripts`), `--run-script TICK:SCRIPT[:TARGET]` (run a loaded script at the start of a tick, source `Assign`: `World::force_script`) and `--call-sites ROUTINE` (which loaded scripts call it); `ncs frequency` gains `--scripts-of ROUTINE`. The run summary prints the object counters (`module_objects.rs`). None of them reaches a frontend or a save.

### Consequences

- Protocol v11 (additive: one event, two presentation changes, the snapshot's `presentation.map`). Every hash changes with the version.
- The opening-gear, fight and `--from-save` runs and a 6,000-tick run of the second module have no routine on the fallback on either profile. Run with `--run-script`, the content's own scripts create creatures and a placeable from real templates, which run their `OnSpawn`, and give plot experience.
- The module load reads the templates `CreateObject` can make (and their item templates) and `plot.2da`; a module with no `CreateObject` call reads only `plot.2da`.
- Saved state: `CreatedRecord`s, the entity index, `Action::MoveTo::force_ticks_left`, `Action::MoveAway`, `ObjState::{corpse, last_move_target}` and `PresentationState::map` are serde data (the save writes them); shape cursors are not state.

### Alternatives considered

- **Reading templates from the resource stack at run time.** Rejected: a run would depend on what was read before, and the programs (hook scripts) of a created creature would have to be loaded lazily, against decision 10.
- **Putting a created item on the ground.** Rejected: ADR-0025 has no item outside a holder; the call sites that need it can be counted first.
- **Handle order for shapes.** Possible (KotOR.js collects in object-list order); distance order was chosen so that the saving throws of a spell are drawn nearest first. Both are provisional.
- **Searching for the nearest walkable point to the ideal one for `ActionMoveAwayFromObject`.** Rejected for a fixed set of candidates along the line, which is deterministic and cheap.
- **Teleporting at once when a forced move cannot plan.** Rejected: the documented parameter is the time to search before jumping, and a path blocked by a door or a creature can clear.

## Amendment 6 (2026-10-25): a player placed at the entry point enters the triggers it stands in

Written and implemented. **Status: Accepted** (provisional choices). Decisions 1 to 12 and Amendments 1 to 5 stand, except for the part of decision 4 this section replaces. No protocol, save-schema or fingerprint change.

- **Evidence.** The first module of a planet starts the player inside a small trigger polygon whose `OnEnter` script is the only thing in the module that starts the opening conversation (it starts the conversation and sets the current planet). Under decision 4 as written the script never ran, so the conversation, the planet global and the journal entry that follow it never happened. No content script is named in the engine: the rule is about where the player is placed.
- **The rule.** When a module is loaded **fresh** and the player is placed at the module's entry point (a new game, `StartNewModule` with an empty waypoint, a tool run of a module), the player is not counted as an occupant of the polygons that contain it. The first trigger phase therefore enters it: `TriggerEntered`, then the polygon's `OnEnter` with the player as the entering object, in the script phase of the first tick, after the load jobs of decision 4 (`OnModuleLoad`, the spawns, the area's `OnEnter`), because the trigger phase queues it behind them (the order is `OnModuleLoad`, `OnSpawn`, the area `OnEnter`, then the polygon's `OnEnter`). Creatures inside a polygon at load stay occupants without an `OnEnter`, as before.
- **Unchanged.** A player placed at a **waypoint** by a transition (ADR-0023 decision 5), a player of a **restored** module (`place_player`), and a player whose world comes from a save (ADR-0021 overlay) are still counted as inside: arriving is not entering. The evidence for the waypoint case is the opening: a door of the first module arrives at a waypoint inside a trigger whose `OnEnter` would start the next module's conversation before the player has fought anything, which the original does not show.
- **Transition polygons.** A polygon whose link leaves for another module (ADR-0023 amendment 1) keeps the player as an occupant even at the entry point: entering it would send the player away at once.
- **Effect on earlier runs.** Earlier runs and the first load of the first module are unchanged . One later run changes from its first module of the next planet on.
- **Tests** (`crates/cotoroid-core/tests/transitions.rs`): `a_player_placed_at_the_entry_point_inside_a_trigger_enters_it`, `an_entry_point_arrival_after_a_module_change_enters_the_trigger_too`, `a_waypoint_arrival_inside_a_trigger_does_not_enter_it`, `an_entry_point_inside_a_transition_trigger_does_not_send_the_player_away`; `arriving_inside_a_trigger_does_not_enter_it` (restored module) is unchanged.

### Alternatives considered

- **Enter every object inside a polygon at every load, as the references' per-frame update does from an empty set.** Rejected: it moves the opening chain (the second module's arrival waypoint is inside a trigger that would start a conversation) and the evidence for it is only the entry-point case.
- **A flag on the polygon** or a content test on the script. Rejected: story hardcoding.

## Amendment 7 (2026-10-26): `GetFirstObjectInArea` and `GetNextObjectInArea`; the tag-case counter

Written and implemented. **Status: Accepted** (provisional choices). Decisions 1 to 12 and Amendments 1 to 6 stand. No protocol, save-schema or fingerprint change.

- **Evidence.** The area `OnEnter` of a city module walks every creature of the area with `GetFirstObjectInArea`/`GetNextObjectInArea` and destroys the ones a helper selects. The routines were on the fallback (a typed default, `OBJECT_INVALID`), so the walk never ran: one fallback call in a run of such a module.
- **Rule.** `GetFirstObjectInArea(oArea = OBJECT_INVALID, nObjectFilter = OBJECT_TYPE_CREATURE)` lists the entities of the kinds in the filter, **in handle order** (the player first), as a snapshot, and answers the first; `GetNextObjectInArea` hands out the rest and then `OBJECT_INVALID`. The world holds one area, so `OBJECT_INVALID` (the caller's area, as the declaration says), the area object and any live entity name it; the module and a destroyed object name no area (`OBJECT_INVALID`, counted as `area_unknown`). The cursor lives in the run's frame like the shape queries (amendment 5), is never saved, and a `GetNext...` with no `GetFirst...` in the run answers `OBJECT_INVALID` (counted). The kinds and their bits are those of amendment 5; items are not entities and are not listed. Destruction is deferred, so a walk that destroys what it finds still sees the whole list. The code is in `script/shape_routines.rs`.
- **References.** KotOR.js `ModuleObjectManager.GetFirstObjectInArea` concatenates the area's lists by kind (creatures, items, triggers, doors, waypoints, placeables, ...) behind one global index; reone throws "not implemented". Neither fixes an order that matters to the content seen so far (a destroy loop), so handle order is a choice.
- **The tag-case counter is not a defect.** Tag lookups were already case-insensitive (reone and KotOR.js; xoreos is case-sensitive) with a counter of lookups whose spelling differs from the stored tag (`specs/scheduler.md` section 2). In a city module the count (1,668 at tick 110,000, and growing at about 0.5 per tick) is the waypoint-walking helper of the area's inhabitants asking for upper-case waypoint tags that the module stores in lower case: all 2,895 mismatching lookups seen between ticks 107,000 and 112,000 (a temporary print of the asked and the stored spelling, removed again) were of that one shape. Nothing is lost: with a case-sensitive lookup those inhabitants would not walk, which the shipped game does not show. The counter stays as information; the spec says so.
- **Tests** (`crates/cotoroid-core/tests/objects_shapes.rs`): `the_area_lists_the_creatures_in_handle_order_and_ends_with_invalid`, `the_area_filter_selects_kinds_and_any_live_object_names_the_area`, `the_module_names_no_area_and_a_next_without_a_first_answers_invalid`, `a_walk_over_the_area_may_destroy_what_it_finds`. The synthetic declaration file gained the two prototypes.

## Amendment 8 (2026-10-26): a player placed by any module arrival enters the triggers it stands in

Written and implemented. **Status: Accepted** (provisional choices). Decisions 1 to 12 and Amendments 1 to 7 stand, except for the exceptions that amendment 6 kept (a player placed at a waypoint, in a restored module, or in the same module again) and ADR-0023 decision 5's "Triggers at arrival" bullet, which this amendment replaces. No protocol, save-schema, converter, cache or fingerprint change.

- **Evidence: the references.** None of the three tells an arrival from a walk-in; the player enters a polygon at its first position update, wherever it was placed.
  - reone (`9417f636`): `Area::checkTriggersIntersection` (`src/libs/game/object/area.cpp:867`) enters any creature that is not yet a tenant and is inside, and runs `OnEnter`; for a polygon with a module link it schedules the transition. It is called from `Area::moveCreature` (`area.cpp:712`). `Area::loadParty` (`area.cpp:602`) places the party and registers no tenant. `Trigger::update` (`src/libs/game/object/trigger.cpp:85`) drops tenants that left and runs `OnExit`.
  - KotOR.js (`002dfe03`): `ModuleTrigger.initObjectsInside` (`src/module/ModuleTrigger.ts:264`) pre-fills the "inside" list **only** for a polygon that links to another module (`:266`, with the party members; its comment says it keeps the player from bouncing out) and for the area's creatures in the other branch. The party is not in `area.creatures`, so the player of an ordinary polygon enters on its first position change (`ModuleCreature.ts:788` and `:2170`, then `ModuleTrigger.updateObjectInside`, `ModuleTrigger.ts:390`).
  - xoreos (`6774724d`): `Area::evaluateTriggers` (`src/engines/kotorbase/area.cpp:631`) starts with no active trigger and enters the one under the party leader on each move; `Module::moveParty` (`module.cpp:776`) calls it for a placement as well.
- **Evidence: content.** Over every module of both profiles (117 modules each; the arrival waypoints are the targets of door and trigger links, plus the constant `StartNewModule` sites of each module's loaded scripts; a throwaway program, not kept in the repository):
  - K1CP: 199 distinct (module, waypoint) arrival targets; **85** lie inside a trigger polygon (104 polygon hits, 99 distinct triggers, in 55 modules). Vanilla: 203 targets, 81 inside (99 hits, 94 triggers, 55 modules). No arrival waypoint lies inside a polygon that links to another module.
  - Of the 104 K1CP hits, 84 polygons have an `OnEnter` script and 20 have none. By structure, 49 start a conversation (cutscene or ambush), 13 destroy objects, 6 create objects, 12 only read and set globals, 4 other. 81 of the 84 scripts test the entering object (`GetIsPC`/`GetEnteringObject`) or keep a once-only local or global flag, or both; the other three are a fade with a destroy, a create-and-destroy marker and a set of beam effects.
  - 47 module entry points also lie inside a polygon (41 with a script), which amendment 6 already enters. An arrival waypoint is the same kind of placement as the entry point; the content places scripted triggers on both.
  - The scripts' own guards are the content's way to run a scene once: the engine does not need to tell an arrival from a walk-in.
- **Rule.** A player whose world is **not** from a save is not counted as an occupant of the polygons that contain it when a module arrival places it. Its first trigger phase enters them: `TriggerEntered`, then the polygon's `OnEnter` with the player as the entering object, queued behind the load jobs of the arrival. This covers a fresh load at the entry point (amendment 6) or at a waypoint, a restored (kept) module, and the same module again (`place_player`). A polygon whose link leaves for another module (ADR-0023 amendment 1) keeps the player as an occupant (KotOR.js does the same; reone would bounce it). A player whose world comes from a save (an original save laid over the content, ADR-0021; a Cotoroid save, ADR-0031, which stores the occupant sets) is an occupant: restoring is not arriving. Creatures inside a polygon at load stay occupants without an `OnEnter`; party members placed by the arrival are creatures and enter in the trigger phase as before.
- **Not adopted.** KotOR.js runs a polygon's `OnEnter` once per module visit (`triggered`); Cotoroid leaves that to the scripts' flags. No grace period, no content test.
- **Effect on earlier runs.** Earlier runs that end inside the first module are unchanged. From the arrival in the second module (tick 72,026) on, the player enters the trigger around the arrival waypoint, whose script starts a party member's conversation (72,027 to 72,957), so fixed-tick scripted inputs of later runs moved by 930 ticks and one by 356 more. Old `.cotsav` files restore byte-identically (an old save resumed with the old inputs has the same hash as the old binary up to the first new arrival, tick 134,447, where the player enters a trigger of a later module).
- **Tests** (`crates/cotoroid-core/tests/transitions.rs`): `a_waypoint_arrival_inside_a_trigger_enters_it`, `the_trigger_script_of_a_waypoint_arrival_runs_after_the_load_jobs`, `a_waypoint_arrival_inside_a_transition_trigger_does_not_send_the_player_away`, `arriving_in_a_restored_module_inside_a_trigger_enters_it`, `an_arrival_in_the_same_module_inside_a_trigger_enters_it`, `a_player_who_left_a_module_inside_a_trigger_enters_it_again_on_return`; the amendment 6 tests are unchanged. With the rule reverted five of these fail (checked); the transition-trigger test passes either way and guards the exception.

### Alternatives considered

- **Keep amendment 6's waypoint exception.** Rejected: all three references enter the player wherever it was placed, 85 of 199 arrival waypoints of K1CP lie inside a polygon and most of those polygons carry a scene starter guarded by its own flag; the exception's only support was a fixed-tick CLI chain, which the words can follow.
- **Exempt every polygon that already contained the player in the module left.** Rejected: nothing in the references or content supports it, and a kept module's occupancy is stale.
- **Mark the arrival as a different event for scripts.** Rejected: no routine reports it, and a content test would be story hardcoding.

## Amendment 9 (2026-10-26): `GetGlobalLocation`, `SetGlobalLocation` and `SurrenderToEnemies`

**Evidence.** A scripted fight scene ran four routines on the fallback: `GetGlobalLocation` and `SetGlobalLocation` (7 call sites in 6 scripts, 6 in 6), `SurrenderToEnemies` (34 sites in 21 scripts) and `CreateItemOnFloor` (4 sites in 4 scripts). The first two return the empty location and ignore the write; the third does nothing.

**Decision.**

1. `SetGlobalLocation(sID, lValue)` keeps `lValue` under the lower-cased name in `Globals::locations`; the empty location (the answer for an invalid object) is not a place and is ignored. `GetGlobalLocation(sID)` answers the stored location, the empty one if none. No catalogue check: the catalogue's `Location` rows (5 in K1CP) are not pre-filled, so the map holds only what scripts stored and a world that never stored one saves the same bytes (`skip_serializing_if` empty). A location has no area in the core (one area), so it travels across modules as a position.
2. `SurrenderToEnemies()` (the declaration; KotOR.js has the same shape): when the caller is a creature (not the player), every creature or player within 10 m of it (handle order) that is hostile to it has its actions cleared and its faction's reputation towards the caller's faction set to 50. The table is per faction pair (ADR-0024), so creatures of that faction outside the radius change too; a per-creature layer does not exist. The effect clearing KotOR.js adds is not done.
3. `CreateItemOnFloor` stays on the fallback: items are held only by creatures and containers (`ItemLocation`), and a floor item needs a variant of the saved item location, which this amendment does not take. The four sites decorate the fight scene.

**Tests.** `a_global_location_keeps_the_place_a_script_stored` (`scripts_world.rs`), `surrender_to_enemies_makes_the_enemies_in_reach_neutral_towards_the_caller` and `surrender_to_enemies_leaves_what_is_beyond_ten_metres_and_a_player_caller_alone` (`factions.rs`). `specs/perception.md` section 1.3 and `specs/scheduler.md` (the routine tables).

## Amendment 10 (2026-10-26): script animation follows the original

Written and implemented. **Status: Accepted** (decision, 2026-10-26: script animation follows the original engine as a behaviour description gives it, not the reference engines; some points stay provisional). It replaces the parts of amendment 1 A4 that say `PlayAnimation` "plays at once and takes no queue time", that a length of zero is a length, that a non-positive speed is 1.0, and that an indefinite loop is always an action; the rest of A4 stands. **No protocol, save-schema, converter, cache or fingerprint change.** `Action::Animate` keeps its fields; the new counters are `serde(skip)` (like the party and presentation counters of ADR-0031) and restart at zero on a restore.

**Evidence.** A behaviour description of script animation (medium confidence, provisional; 7 of 32 of its fixtures verified). A behaviour description of the scheduler needs nothing new: `AssignCommand` and `DelayCommand` already match it; only its same-pass chaining is not copied.

**Decisions.**

1. **`PlayAnimation` clears, then holds the head.** For an entity whose kind has an animation table, the call is refused if the caller is not commandable (counted `refused_uncommandable`); otherwise it clears the caller's queue as a steer would (`steer_cancels`: everything that has not started, and every started action that is not committed; open interactions, attacks and casts that end are reported with `ClearAllActions`) and stops its movement, then queues an `Animate` that holds the queue like `ActionPlayAnimation` does. A *committed* action (a combat round or cast in progress, `Action::is_committed`) refuses cancellation, as that description allows: it stays at the front, the movement is not stopped, and the `Animate` waits behind it. An unknown constant clears nothing (it fails at once, counted). A caller that is not an entity is counted and does nothing, as before. The pinned test `play_animation_acts_at_once_outside_the_queue` is reversed (`play_animation_clears_the_queue_and_holds_it_for_the_clip`).
2. **A direct request.** A creature (the player and a generic entity included) animation constant of `0..=32` with a negative duration is requested at the call: an `AnimationStarted` event at once, **no action, nothing cleared, the speed argument not applied**. `ActionPlayAnimation` and `PlayAnimation` take this same path, and the non-commandable refusal does not apply (it is not an action). A looping clip repeats until replaced (`ticks: None`), a one-shot (10, 11, 20) plays its length once; neither holds a queue. The speed in the event is 1.0: the core keeps no per-creature playback speed, and the description leaves the speed unchanged. **Nothing needs saving**: the world holds no "current animation" of an entity; the event is the whole record, and the frontend keeps the open loop as a cue that a later animation, a movement or a cleared queue ends (A6). Constants of 33 and above, other kinds and a non-negative duration take the ordinary path.
3. **Speed and occupancy.** The speed in the event and in `Animate` is the magnitude `|speed|` in thousandths (`1..=1,000,000`); exactly zero is `0`; a non-finite speed is 1.0. A one-shot or a one-cycle loop occupies `round_half_even(L x 60 / |speed|)` ticks and, at speed zero, `L`; a looping clip with a positive duration occupies that duration whatever the speed. Zero-speed and negative-speed requests are counted. **Reverse playback is not copied**: the protocol's speed is `u32` and a reverse needs a protocol change. K1CP passes a zero or negative constant speed at none of its `ActionPlayAnimation`/`PlayAnimation` call sites.
4. **Unavailable lengths.** A clip whose length is zero, negative or not finite counts as unavailable like a missing clip: one second (`UNAVAILABLE_ANIMATION_TICKS`, counted), now **divided by the speed like a clip length** (the description replaces the length, not the division). Counters `animation_length_unavailable` (existing) and `nonpositive_length`.
5. **One resolver.** `ModelAnimations::resolve(names)` returns the first name the model has, else the terminal `default`, else nothing. `plan()` uses it, so a missing clip plays `default` with `default`'s length and `AnimationStarted` names it (counted `fell_back_to_default`). The frontend's candidate lists (`cotoroid_core::script::animation::candidate_list`) are the same names, each once, ending in `default`: the stepper builds every resting, gait, cue, conversation and combat list with it, so the core and Godot agree on which clip plays and for how long (`every_candidate_list_ends_in_the_terminal_default_the_core_resolver_uses`).
6. **Long requests.** While the front `Animate` has a duration of 30 s or more (the supplied duration, class not tested: the description names no class), the consecutive `Animate` actions behind it with the same translated clip (`same_clip`: the same candidate names, so two constants naming `usecomp` match) and an equal speed are dropped, stopping at the first that differs; their durations need not match. The check runs on each processing turn of the front action, before the completion decision. An earlier reading said a looping action; the spec does not, and the spec wins (a one-shot with a 30 s duration is rare; the duration is ignored for it). Counter `followers_dropped`.
7. **A queue cap.** A script queue holds at most `MAX_QUEUED_ACTIONS` = 1,024 actions; a script action queued beyond it is refused and counted (`queue_cap_refused`). The repeat drop handles the identical repeats of an ambient loop; the cap is the safety net behind it for anything else. Actions that the engine itself puts in a queue (combat, interaction) are not capped.
8. **Door, placeable and death cues (frontend).** The Godot adapter's cues for a door or placeable changing state and for a death no longer last a fixed 60 or 90 ticks. They last while the object stays in the new state (`CueCondition`), the frontend plays the model's own clip for its own length, and holds the last frame (module.gd already clamps a cue that ran past its clip). Core collision timing is unchanged. The core does not need the length.

**Deliberately not copied.**

- **Same-pass chaining.** The original lets the actions behind a finished action run in the same actor pass, subject to the remaining action-processing budget, and a behaviour description lets a zero-delay child run in the dispatch cycle that its parent started. Copying either changes the tick model (one step of the front action per object per tick, decision 5) and every replay hash for a case no player can see. The tick-by-tick count of the occupancy (E < trunc(B) holds) is kept: an animation of `n` ticks holds the queue for `n` steps.
- **binary32 arithmetic.** The budget is whole ticks computed with `f64` and rounded half to even, as before; the spec's binary32 rounding and truncation of a millisecond budget differ from it by at most one tick in cases no fixture pins.
- **Reverse playback** (a negative speed): the protocol's speed is unsigned (see decision 3).
- **A completion reset and a cancellation without reset.** The core keeps no playback speed or base-animation state to reset; on completion or cancellation the frontend returns to the resting clip with its blend.
- **Admission of busy, dead or staged actors, the pose after cancellation, doors: UNKNOWN in the spec.** Nothing is added.

**Tests.** `crates/cotoroid-core/tests/scripts_worldfree.rs`: `play_animation_clears_the_queue_and_holds_it_for_the_clip`, `play_animation_with_nothing_queued_is_the_head_of_the_queue`, `a_second_play_animation_replaces_the_first`, `a_negative_duration_creature_animation_is_requested_directly`, `the_direct_path_is_for_creature_constants_up_to_32_only`, `a_direct_one_shot_plays_once_and_holds_nothing`, `an_indefinite_loop_of_0_to_32_starts_at_the_call_not_at_the_front`, `an_indefinite_loop_does_not_hold_the_queue` (a constant above 32), `occupancy_uses_the_magnitude_of_the_speed_and_zero_gives_the_clip_length`, `a_loop_duration_does_not_depend_on_the_speed`, `a_clip_length_that_is_not_positive_is_unavailable`, `a_clip_the_model_lacks_falls_to_the_terminal_default`, `a_long_request_drops_its_identical_followers`, `a_short_request_drops_nothing`, `the_queue_has_a_counted_cap`; `script/animation.rs` unit tests (resolver, candidate list, speed, D3, direct plan, `same_clip`); `crates/cotoroid-frontend/src/stepper.rs`: `a_death_cue_has_no_fixed_length_and_holds_while_dead`, `a_door_and_a_placeable_cue_last_while_they_stay_in_the_new_state`, `every_candidate_list_ends_in_the_terminal_default_the_core_resolver_uses`. `specs/scheduler.md` section 7 states the rules.

**Tooling.** `ncs args` counts the constant arguments of the call sites of chosen routines (default `ActionPlayAnimation`, `PlayAnimation`); `module run` prints the new counters as "animation rules".

### Alternatives considered

- **Keep the reference engines' `PlayAnimation`.** Rejected: the decision above follows the original.
- **Insert the `Animate` in front of a committed round.** Rejected: the round's clock would run while its action is not stepped; a behaviour description explicitly allows an action that refuses cancellation to stay.
- **A per-creature playback speed in the core, for the description's unchanged speed.** Rejected: it would be new saved state for a case content does not use (no zero or negative speed in K1CP, and the direct path never takes the speed argument).
- **A core accessor for the door and death clip lengths.** Rejected: the length is only used to hold a pose, which the frontend does from the clip it plays.

## Amendment 11 (2026-10-28): `ActionRandomWalk`

- **Status:** Accepted. No protocol change. Save: a new action kind on the queue, a new random stream, and the content fingerprint `cotoroid-content-v8` (ADR-0031 amendment 11).
- **Evidence.** `ActionRandomWalk` is the first routine of a survey of one planet's modules: 73 static call sites in four modules, and the only routine the idle runs sent to the fallback (299, 214 and 76 calls in three modules in 3,000 ticks). The routine's own comment in `nwscript.nss` says the subject picks a random location near its current one and pathfinds to it, and that every other command removes a random walk from the queue. The reference engines settle little: **reone** (`src/libs/game/action/randomwalk.cpp` at `9417f636f2d13c7b2f359308525009f286d765c0`) has the action as a stub that completes at once (a TODO); **KotOR.js** (`src/actions/ActionRandomWalk.ts` at `002dfe03b9a59ad2adda6404d9632fc78d5bedff`) picks the centroid of a random walkable face of the creature's room, puts a move to it (range at least 1.5 m, 30 s search) at the front of the queue and completes, with `Math.random()`; **xoreos** (`6774724d5c05e09ce0d01e00b8b62f956ddcb74b`) only lists the routine (`function_tables.h`, id 20). No code is ported (`docs/THIRD_PARTY.md` is unchanged); the behaviour below is the documented comment plus the core's own choices.
- **Decision.**
  1. **A queued kind.** `Action::RandomWalk(RandomWalk { target, pause_left, legs })` on the caller's queue, bound as `ActionRandomWalk` in `script/move_routines.rs`; it is stepped in `script/actions.rs` and implemented in `script/random_walk.rs`. A steer cancels it like any non-committed action (`Action::is_committed` is false). See decision 4 for when it completes.
  2. **Legs.** At the front of the queue, with no leg under way, the creature draws up to 8 candidate points from the walk stream: a bearing (uniform over the turn) and a ground distance (uniform, 1.5 m to 6 m). A candidate is taken when it is on the walkable mesh and the path planner finds a path to it of at most 15 m (reachable, not just near). The path is walked as the path of this action (`MoveCause::Action`), as a `MoveTo` is. No candidate: the creature waits out a pause and draws again. The first leg starts in the tick the action reaches the front.
  3. **Pauses.** A leg that ends (arrived, or stopped by blockers, ADR-0015 amendment 4) is followed, when the walk is alone on the queue, by a pause drawn from 1 s to 4 s (60 to 240 ticks) before the next draw (with an action behind it the walk completes instead, decision 4).
  4. **Ending.** Alone on the queue the walk never completes by itself: it strolls until the queue is cleared or the creature dies. **With another action behind it the walk is one leg**: the leg is walked to its end (arrived, or stopped short, no pause) and the action completes, so the action behind runs; an action queued behind a walk that is standing between legs ends it at once; a first draw that finds no reachable point ends it too (it never holds up what is behind). Why: every call the idle runs of the three modules made (584) was `ActionRandomWalk` followed by a `DoCommand` on the same queue; read as "any other command removes the walk" (the `nwscript.nss` comment), all of them would end in the tick they were queued and no creature would move, whereas both reference engines make one move and go on to the next action (KotOR.js queues the move in front of what follows; reone's stub completes). A conversation (not a bark) that names the creature as owner, listener or speaker holds the walk (no draw; a leg under way stops) without removing it. `ActionRandomWalk` while the last queued action already is a random walk adds nothing (counted).
  5. **A stream of its own.** Stream 4 of the world's generator (movement 0, scripts 1, combat dice 2, attack variants 3), made from the key of the script stream the first time a walk draws; it lives in `ScriptEnv::walk`, travels with the environment across module changes, and is saved as seed, stream and word position. A world in which nothing walks encodes as before (`skip_serializing_if`). The handle order of the action phase fixes the draw order.
  6. **Presentation and queries.** `GetCurrentAction` answers `ACTION_MOVETOPOINT` while a random walk is at the front (the constant list has no random-walk value); the playtest query reports `ActionKind::MoveTo` with the leg's point as target (no new protocol kind).
- **Provisional:** the leg length (1.5 to 6 m), the 15 m path cap, the pause (1 to 4 s), starting at once, measuring each leg from where the creature stands (no home point) and that entities run (ADR-0015) are the core's choices, not original evidence. KotOR.js's whole-room centroid choice was not taken: it would send a townsperson across the area.
- **Alternatives rejected.** *KotOR.js's destination, the centroid of a random walkable face of the whole room*: it would send a townsperson across the area. *A point drawn in a square and retried until it plans*: unbounded work per tick. *Drawing from the movement stream (0)*: a creature strolling would move the synthetic world's wanderer. *Removing the walk at the queue call*: ten call sites push actions (`combat`, `interact`, `items`, `powers`, `use_actions`, `script`); the front-of-queue check is one place. *Ending the walk the moment anything is queued behind it* (the first reading): a no-op in all 584 observed calls.
- **Tests.** `crates/cotoroid-core/tests/objects_random_walk.rs` (legs near the creature and on the mesh, pauses, determinism per seed, the stream's own position, `ClearAllActions`, a command behind it (one leg, then the command), an action behind a standing walk, redundant calls, a walk behind an action, the query), `a_random_walk_in_a_leg_and_in_a_pause_resumes_exactly` (`tests/cotoroid_saves.rs`), `no_present_action_kind_is_committed` (`tests/steering.rs`). `specs/scheduler.md` section 19.

## Amendment 12 (2026-10-28): `SetIsDestroyable` is read, and a new job kind

- **Status:** Accepted. No protocol change. Save: a new job kind in the scheduler's queue and the content fingerprint `cotoroid-content-v11` (ADR-0031 amendment 14).
- **Amends:** amendment 5, which kept the three flags of `SetIsDestroyable` and read none: `bDestroyable` is now read by the body fade (ADR-0025 amendment 6); `bRaiseable` and `bSelectableWhenDead` are still kept and unread.
- **Decision.** `Job::Fade { entity }` joins `Hook`, `Heartbeat`, `Continuation`, `Destroy` and `DestroyItem`: queued by a death, run by the scheduler in its tick order, and tested when it falls due. A `Destroy` job (a delayed `DestroyObject`) is unchanged; a body a script destroys first is simply not found by the fade (`skipped_other`).
- **Why a job and not a field.** The deadline is state the scheduler already saves and orders; a field on the combatant would need a phase and a tie rule of its own.
- **A fading body.** The question of what runs a content script on a fading body in the original is answered in ADR-0025 amendment 6, evidence 4: nothing runs it on the body; it is the end script of another character's conversation, and the body fades.

## Amendment 6 (2026-10-29): visual effects on objects, protocol v27

`ApplyEffectToObject` with an `EffectVisualEffect` leaf (through `EffectLinkEffects` and the sub-type wrappers) now reports `PresentationChange::VisualEffectOnObject { effect, entity, permanent, ticks }`, the object counterpart of `VisualEffectAtLocation`. Before this the leaf was refused as `EffectVisualEffect:presentation` and nothing reached a frontend; the at-location event was emitted but no frontend drew it. The gameplay leaves of the same record still go to the effect system (ADR-0026). The core times nothing. The Godot adapter maps `effect` to a `visualeffects.2da` model (`CotoroidWorld::visual_effect_model`) and `scripts/visual_fx.gd` draws it from the converted cache. Protocol 26 to 27 (one added enum variant).

## Amendment 13 (2026-11-04): members placed at an arrival are inside what they stand in

- **Superseded** by amendment 40 (2026-12-18): every member placed in a trigger enters it.
- **Finding.** Amendment 8 leaves the *player* out of the occupants of the polygons it is placed in, so the first trigger phase enters it and `OnEnter` runs. Members placed around it were new to the polygons too, and they entered as well. A trigger whose script has no entering-object guard then fired for a member: on the arrival at a ship module the map-camera trigger ran first through a member, started its scene, and the vision that the arrival script had asked for was refused busy after it had used up its global. A new game could not leave for the next planet by play.
- **Decision.** `World::settle_member_in_polygons`, after `place_carry` in `admit_members` and `gather_members`: a member is an occupant of every polygon that contains its spot and of no other. Only a later walk in fires `OnEnter`. The player is unchanged (amendment 8).
- **Provisional.** No source says what the original does for members. The content implies it: this trigger and others are unguarded and do not fire for a follower in the original's known scenes.
- **Contract.** Tick model only in this detail. No protocol or save change: occupants are already saved. With this fix alone the 31 recorded snapshots up to tick 786,900 compared equal, and the first change came at the arrival on the party's ship; earlier arrivals with members standing in a polygon had no observable script.
- **Test.** `members_placed_in_a_trigger_at_an_arrival_do_not_enter_it_until_they_walk_in` (`crates/cotoroid-core/tests/party.rs`).

## Amendment 14 (2026-11-04): a surrender is per creature, both ways, and leaves the faction table alone

- **Amends** decision 2 of amendment 9.
- **Finding.** Amendment 9 set the row *enemy's faction towards caller's faction* to 50. It left the other direction hostile, so the surrendering creature's own AI went on attacking, and the row stayed changed for the rest of the game for the whole faction. With the player's faction as the enemy, every later creature of that faction was neutral towards the player. A fight with a surrendering creature showed it: after its surrender it went on fighting.
- **Decision.** `FactionState::surrendered` (a `BTreeSet` of creature pairs): `SurrenderToEnemies` still clears the actions of every creature within 10 m that is hostile to the caller, and it inserts (caller, that creature). `reputation_of` answers the neutral default for a hostile row when the pair is in the set, in either order. The table does not change. A faction change of the caller ends its surrenders (`change_faction_group`, `ChangeToStandardFaction`).
- **Why.** The declaration speaks of the enemies of the caller and KotOR.js sets caller to creature; neither is the original's table. A pair layer gives both directions the same answer and cannot outlast the creature. Provisional: whether the answer is per creature or per faction is open, and this is our answer.
- **Contract.** Saved by serde with `default` and `skip_serializing_if = "BTreeSet::is_empty"`, so a save with no surrender encodes the same bytes. A save made by an older binary after a surrender keeps the old table row when restored: the chain's saves are remade.
- **Tests.** `a_surrender_ends_the_hostility_both_ways_for_that_creature_only`, `surrender_to_enemies_makes_the_enemies_in_reach_neutral_towards_the_caller` (`tests/factions.rs`); `action_surrender_to_enemies_runs_at_the_front_of_the_queue`, `surrender_retain_buffs_surrenders_the_caller_at_once` (`tests/mechanics_66b.rs`).

## Amendment 15 (2026-11-05): a surrender reaches the party at any distance

- **Amends** decision 2 of amendment 9 and amendment 14.
- **Finding.** A scene where a creature surrenders and then talks was lost on one roll: the player and a party member fired from 12 m and more, outside the 10 m, so the pair was never made. The creature's AI attacked the party member 8 ticks after its surrender, which cleared the talk queued on it; it then stood at 1 HP (`Min1HP`) with no way on. The scene always happens in the original, and a ranged party is ordinary.
- **Decision.** The 10 m still bounds whose actions are cleared. Every party member hostile to the caller also joins the pairs, at any distance, with its actions left alone: the script's own `CancelCombat` deals with those. No branch names a creature or a module.
- **Provisional.** The declaration speaks of the caller's enemies and of 10 m; no source says what happens to an enemy just outside it. Amendment 9's first form changed a whole faction row, so the party was one side then too.
- **Contract.** No new field. **Hashes.** Runs with a surrender move from the first one with a member outside 10 m.
- **Test.** `a_surrender_reaches_the_party_beyond_ten_metres` (`tests/factions.rs`).

## Amendment 16 (2026-11-07): `ActionRandomWalk` strolls within 7 m of home, at a walk, and discards what is queued behind it

- **Status:** Accepted (2026-11-07; medium confidence; provisional). No protocol change (v39 stays), no fingerprint change. Supersedes amendment 11's decisions 2, 3 and 4 and its provisional list (legs, pauses, ending, measuring from where the creature stands); decisions 1, 5 and 6 stand.
- **Home.** `RandomWalk.home: Option<Position>` is set when the routine is issued (`script/move_routines.rs`); for a walk saved before this change it is set at the first step. It is `#[serde(default, skip_serializing_if = "Option::is_none")]`.
- **Legs.** At the front of the queue with no leg under way, the creature draws two integer offsets of -7 to +7 m (from the walk stream, ADR-0051) on the two ground axes **from home**, snaps the point to the walkmesh and plans a path. If planning fails the offsets shrink to three quarters (integer millimetres) and it tries again, up to 20 attempts (`ATTEMPTS`, was 8); then the creature pauses and retries. `WALK_HALF_RANGE_MM` is the half range; `MIN_LEG_MM`, `MAX_LEG_MM` and `MAX_PATH_MM` are removed.
- **Gait.** A leg is **walked** (`begin_move_at` with `walk = true`), at the creature's walk rate (ADR-0015 amendment 11, amendment 12).
- **Pauses.** Unchanged: 60 to 240 ticks between legs.
- **Ending.** The walk never ends by itself. **Each step truncates the queue to the walk**: anything queued behind it is discarded (the kinds are counted in `random_walk_behind`), so an action queued after a random walk never runs. The walk holds, without drawing, while a conversation names the creature. `random_walk_yielded` now counts death only. This replaces "with another action behind it the walk is one leg, then the next action runs" of amendment 11.
- **Consequence.** The 584 observed calls of the idle runs of one planet (`ActionRandomWalk` followed by a `DoCommand`) now stroll without end and drop the command. This is the described rule; it is the largest visible effect of this adoption and needs a look in play.
- **Hashes.** Any run with a random walk changes.
- **Open.** The pause between legs (unknown), the first-step timing and the 7 m radius' origin.
- **Tests.** `crates/cotoroid-core/tests/objects_random_walk.rs`: `a_random_walk_strolls_leg_after_leg_to_points_near_the_creature` (now within 7 m of home), `an_action_queued_behind_a_walk_is_discarded_and_never_runs`, `a_walk_with_a_command_behind_it_keeps_strolling`, `a_leg_is_walked_not_run`, `the_home_is_where_the_walk_was_issued`, `a_saved_walk_without_a_home_still_loads`; `tests/cotoroid_saves.rs` `a_random_walk_in_a_leg_and_in_a_pause_resumes_exactly` unchanged.

## Amendment 17 (2026-11-07, script-argument audit): beams and destroy fades are shown

- **Status:** Accepted (2026-11-07; provisional where marked). Two `PresentationChange` variants appended within protocol v39 (no bump; no save refused).
- **Beams.** `ApplyEffectToObject` with an `EffectBeam` leaf (found through `EffectLinkEffects` and the tagging wrappers, like visual leaves) sends `PresentationChange::Beam { effect, source, target, body_part, miss, permanent, ticks }` when the effector is a live entity; otherwise nothing is sent and `beam_no_effector` is counted. Duration as for visual effects (amendment 6). The effect system still refuses the leaf (`EffectBeam:presentation`): a beam has no gameplay result and is not in the effect list. `ApplyEffectAtLocation` with a beam shows nothing (counted, unchanged).
- **Beam models.** The beam's model is named by the row's `progfx_duration` (608 to 621) through a table in the Godot adapter (`visual_effect_beam_model`), transcribed from KotOR.js `src/effects/EffectBeam.ts` (commit `002dfe03`, GPL-3.0); an unknown number has no model. Godot keeps the model's lightning emitters and aims each at the target, or draws one default bolt; beams are drawn at every effects tier (tier 0 hides only model lightning).
- **Body nodes (provisional).** `BODY_NODE_HAND` and `_HAND_RIGHT` start at the `rhand` hook, `_HAND_LEFT` at `lhand`, `_CHEST` at `impact`/`chest`, `_HEAD` at `headhook`/`head`, with heights above the feet when the hook is missing; the far end is the target's chest. A miss ends 0.7 m beside the target (provisional).
- **Destroy fades (provisional).** `DestroyObject`'s `bNoFade` and `fDelayUntilFade` are read. `Job::Destroy` carries `fade` and `hold_ticks` (`#[serde(default)]`, not written when false and 0, so older saves load as no-fade and re-save byte for byte). When the job removes a live entity other than the player with `fade`, `PresentationChange::FadeOut { entity, hold_ticks }` is sent just before `EntityDestroyed`, in the same tick. **The core removes the object at `fDelay` exactly as before**; the fade is a copy the frontend keeps (`corpse_fade.gd`), holds for `hold_ticks`, then fades over 1.5 s (the corpse fade's length). Trap destroys and items do not fade. Whether the original removes the object only after the fade, the fade length and the meaning of `fDelayUntilFade` are unknown.
- **Hashes.** The two events are in the event stream, so determinism hashes of runs that apply a beam or destroy an object without `bNoFade` change; gameplay state does not.
- **Tests.** `crates/cotoroid-core/tests/objects_beams.rs` (`a_beam_on_a_target_is_a_presentation_event`, `a_beam_linked_with_a_visual_effect_emits_both`, `a_beam_with_no_live_effector_is_counted_and_not_shown`, `a_beam_at_a_location_shows_nothing`); `crates/cotoroid-core/tests/objects_destroy_fade.rs` (`a_fading_destroy_announces_the_fade_just_before_the_removal`, `bnofade_true_gives_no_fade_out`, `the_delay_alone_times_the_removal_whether_or_not_it_fades`, `a_pending_fading_destroy_survives_a_save_and_restore`, `a_job_saved_before_the_fade_fields_loads_as_no_fade_and_saves_the_same`); `combat_fx.rs` `visual_effects_name_a_beam_model_by_progfx_number`; Godot smokes `beam_fx_smoke` (including tier 0) and `fx_surface_smoke`.

## Amendment 18 (2026-11-07, script-argument audit): object-type filters find items on the floor

- **Status:** Accepted (2026-11-07; the order is provisional). No protocol change (v39).
- **Rule.** `OBJECT_TYPE_ITEM` (alone or inside `OBJECT_TYPE_ALL`) in `GetFirstObjectInShape`, `GetFirstObjectInArea` and `GetNearestObject` now selects the items lying on the floor (held by a floor container, `items/floor.rs`), at the container's position, with the same shape and line-of-sight tests as entities. Items in a pack or an ordinary container never match. The area-of-effect bit still matches nothing: the core has no such object.
- **Order (provisional).** Shape queries: the entities nearest first, then the floor items nearest first. Area iteration: the entities, then the floor items in item order. `GetNearestObject`: items rank with the entities by distance, an entity first at equal distance; `nNth` counts across both.
- **Iteration.** The cursor (per script run, never saved) holds the items after the entities; an item taken, moved or destroyed during the iteration is skipped.
- **Tests.** `crates/cotoroid-core/tests/objects_item_filters.rs` (six tests).

## Amendment 19 (2026-11-09): a continuation made by an area or module entry script carries the entering object

- **Status:** Accepted, provisional (one observed load: six continuations, uniform; trigger, door and encounter contexts are outside the behaviour description and unverified). No protocol change. Saved job shape changed by an appended optional field.
- **Finding.** Section 5 said a continuation sees empty event data. A behaviour description says that in area/module entry context `DelayCommand` and `AssignCommand` (as `ExecuteScript` already did) resume with a valid entering object, and that creature-initiated ones read invalid. Whether the original keeps it on the job or per object, and what happens to the triggerer, are unknown.
- **Rule.** `DelayCommand` and `AssignCommand` called by a script whose `OBJECT_SELF` is the area or the module, with a valid entering object in its event data, store that object in the job. When the job runs, the resumed script's event data holds it as `entering` and nothing else (no exiting object, user-defined number, speaker or other field). A continuation made inside such a resumed run carries it on (a nested delay), including one made by a creature the work was assigned to. Every other creator keeps empty event data: creature-initiated scripts (no creature hook sets the entering object), triggers, doors, encounters, `ActionDoCommand`. A carried object that no longer exists reads invalid, as any stale id does.
- **Saved shape.** `Job::Continuation` gains `entering: Option<ScriptObject>` with `#[serde(default, skip_serializing_if = "Option::is_none")]`. A job without it serialises exactly as before, so existing saves load and re-save byte for byte. The field is not in the protocol, and no digest or fingerprint covers jobs apart from the save bytes themselves; jobs made by entry scripts now write the key, so a save taken while one is pending differs from before (loadable by older builds only if they ignore unknown fields).
- **Chosen where the behaviour description is silent.** Whether work delayed again by an assigned creature keeps the entrant is not observed. It does here, so that entry logic written as an assign followed by a delay keeps working.
- **Tests.** `crates/cotoroid-core/tests/scheduler_entering.rs`, .

## Amendment 20 (2026-11-18): a surrender to the party covers whoever is in the party now

- **Amends** amendments 14 and 15.
- **Finding.** The player walked back into a scripted fight scene's room with two party members, and the party attacked a beaten fighter. Two beaten duellists stay in faction 1 (hostile to the player's) at 1 HP after their duels, neutral only through their surrender pairs. The pairs named the party of the day of each duel; the two party members joined afterwards, so they had no pair and saw two hostile creatures.
- **Decision.** The party is one side of a surrender as it is now: when either creature is a current party member and the other surrendered to any current party member, the two are neutral, both ways. The pairs stored do not change and nothing new is saved. A faction change of the caller still ends it. Another creature of the caller's faction stays hostile. No branch names a creature or a module.
- **Provisional.** The declaration speaks of the caller's enemies in reach and says nothing of who joins later; amendment 15 already treats the party as one side, and a surrender that lapses when a companion is swapped in is not the game anyone describes.
- **Contract.** No new field, no protocol change. **Hashes.** Runs in which a creature that surrendered to the party meets a member who joined after the surrender (or one that was out of the party then) move from the first perception pass that sees it.
- **Test.** `a_surrender_to_the_party_covers_a_member_who_joins_later` (`tests/factions.rs`).

## Amendment 21 (2026-11-19): a surrender to the party covers the player's faction

- **Amends** amendment 20.
- **Finding.** After amendment 20 two party members still attacked a beaten duellist for a second or two on leaving the cantina's ring. A headless replay shows why: a scene that removes companions from the party removes both from the party (`RemovePartyMember`), and the duel's closing script adds them back (`AddPartyMember`) about 25 s after the duel ends. In between they keep the player's faction, are not party members, and so were not covered by the loser's surrender to the player.
- **Decision.** A caller that surrendered to any current party member stands down towards every current party member and towards every creature of the player's faction, both ways. Nothing new is stored; the pairs and the table are unchanged. A faction change of the caller still ends it, and other creatures of the caller's faction stay hostile. No branch names a creature or a module.
- **Contract.** No new field, no protocol change. **Hashes.** Runs in which a creature of the player's faction outside the party meets a creature that surrendered to the party move from the first perception pass that sees it.
- **Test.** `a_surrender_to_the_party_covers_a_companion_out_of_the_party` (`tests/factions.rs`).

## Amendment 22 (2026-11-21): creature heartbeats every 3.0 to 4.2 s; a conversation holds heartbeats

- **Status:** Accepted for the build.
- **Decision.**
  1. **Creature period.** A creature's heartbeat, the player's and the party's included, falls `3000 + uniform(0..1199)` ms after the last, redrawn every beat: 180 to 251 ticks (`World::heartbeat_period`). Placeables, doors, triggers, area-of-effect objects, the area and the module keep 6 s (`HEARTBEAT_TICKS`, 360). The first beat at load, spawn and party carry uses the same draw, so creatures start staggered.
  2. **The draw.** A keyed hash of the world seed, the owner's identity and the tick the beat fell due, as the stealth dice do (ADR-0051). There is no stream, so nothing is saved and no other random outcome moves.
  3. **Superseded by amendment 23:** conversations no longer hold heartbeats. **Conversations hold heartbeats (narrowed).** While the play context is a conversation (not a bark), a heartbeat that falls due does not run. It runs on the first tick after the conversation ends, and its next period counts from then. Manual pause and the screens that hold the clock already stop the whole world (ADR-0013 decision 6).
- **Not built (the other systems).** An earlier behaviour description also suspends script delays, movement and combat round timing in an interactive conversation. Cutscenes move actors and run `DelayCommand` inside conversations, and it is unknown how non-pausing scripted dialogue and cutscenes are gated. Those stay running until that is answered.
- **Save.** No new state: a held beat is the same queued job, re-queued.
- **Tests.** `crates/cotoroid-core/tests/heartbeat_period.rs`:
  - `a_creatures_heartbeats_fall_180_to_251_ticks_apart_and_vary`;
  - `a_placeables_heartbeat_stays_every_360_ticks`;
  - `the_same_seed_gives_the_same_beats_and_another_seed_others`;
  - `a_heartbeat_due_in_a_conversation_runs_the_tick_after_it_ends`.

  Updated: `scripts_world::heartbeats_fire_every_360_ticks_for_objects_and_staggered_for_creatures`, `objects_create::on_spawn_runs_after_the_creating_script_and_the_heartbeat_follows`, `party::a_members_scripts_come_along_and_its_heartbeat_still_runs`, and the CLI's `module_run_summary_counts_runs_continuations_and_fallbacks`.
- **Hashes.** Every run with creature heartbeat scripts changes.

## Amendment 23 (2026-11-21): a conversation does not stop the world; it protects the party

- **Status:** Accepted for the build. Supersedes decision 3 of amendment 22.
- **Evidence.** A later behaviour description replaces the earlier one. A conversation sets a conversation-active flag, not the world pause: `world_time`, heartbeats, script delays, movement, forced-move timeouts, combat rounds, effect durations, regeneration, the danger and alert timers, and ambient animation all run on. Every requirement is provisional and inferred; none was checked in the running game.
- **Decision.** While the play context is a conversation (not a bark):
  1. **Heartbeats run**. The hold of amendment 22 is removed.
  2. **A party member's attack waits**. It starts no round and does not walk to its target; it is kept, and goes on when the conversation ends. A round already under way does not land its hit. An attack the player ordered is still cancelled (`Cancelled(Conversation)`), as before.
  3. **A party member takes no damage**, from any source: no hit points lost, no `Damaged` event, no `OnDamaged`, so no damaged-creature reaction. Its hit reactions are skipped, reported as `Staged`. Creatures outside the party attack and take damage as usual.
  4. **Poison does not act**, on anyone. A poison beat that falls in the conversation is lost, not made up later. A behaviour description says the poison timer is shifted forward; our beats count from when the poison was applied, so a lost beat shortens the poison by one beat. Regeneration runs.
  5. **No stranded-follower snap** (ADR-0027 amendment 18). A follower off the walkable mesh is put back on the first pass after the conversation ends.
- **Already matching, no change:** script delays, the pause and resume of a conversation, movement of participants, script targets and bystanders, forced moves and jumps, effect durations, the danger window (ADR-0024 amendment 17), conversation kinds and no catch-up at the end.
- **Counters.** `CombatStats::conversation_party` (`attack_held`, `hit_withheld`, `damage_shielded`), left out of a checkpoint while empty; `EffectStats::over_time` key `poison_held_in_conversation`. A cutscene that hurts the party on purpose would show here.
- **Save.** No new state. Older saves restore byte for byte.
- **Tests.**
  - `crates/cotoroid-core/tests/conversation_party.rs`: `the_party_takes_no_damage_in_a_conversation_and_others_do`, `a_party_members_attack_waits_out_a_conversation`, `poison_does_not_act_in_a_conversation`.
  - `crates/cotoroid-core/tests/heartbeat_period.rs`: `heartbeats_keep_running_during_a_conversation` (replaces the held-beat test).
  - `crates/cotoroid-core/tests/party_follow_speed.rs`: `a_stranded_follower_waits_for_the_conversation_to_end`.
- **Hashes.** Runs with conversations change: heartbeats fire during them, and fights near a conversation change.

## Amendment 24 (2026-11-22, smaller saves): engine structures nothing refers to are released

- **Why.** The engine-structure store of Amendment 1 (`CoreStructStore`, effects, events other than `EventUserDefined`, talents) only ever grew. The AI builds a talent for every power and feat it weighs each combat round, so a long run made millions of records. Each world kept on a module change also saved a full copy of the run's store, which `carry_from` overwrites on return without reading. An end-game save held 2.43M records (1.82M talents, 526k effects, 78k events), 102 MB of 222 MB; 2.37M of them were kept worlds' copies. The store's limit (131,072 live records) aborts a constructor when reached, so a long enough stay could also stop scripts.
- **Handles.** The `n`th record made has the handle `n + 1` (plus `STRUCT_HANDLE_BASE`) whatever was released before it; a handle is never given twice. The store is saved as a map from handle to record and the next handle (`VecStructStore`, `crates/cotoroid-ncs/src/actions/env.rs`). The limit counts live records.
- **Roots.** A record is live when a handle to it is held in the world outside the store: found by serialising the world through a scan (`crates/cotoroid-core/src/script/reclaim.rs`) that sees every `EngineHandle` by its serde type name (`EngineHandle` is no longer `serde(transparent)`; CSB and JSON write a newtype as its inner value, so no byte changes). Today that is captured continuations (`DelayCommand`, `AssignCommand`, `ActionDoCommand`, the player's combat orders) and applied effects' script handles (`EffectWorld.handles`); a new holder is a root without being listed. Handles named in a live record's arguments (a linked or wrapped effect, an action value) are live too. Handles below `STRUCT_HANDLE_BASE` (the core's location and event tables) are not the store's.
- **Kept worlds.** On a module change the world left keeps a fresh `ScriptEnv` instead of the run's (the run's is carried into the next world, as before). A kept world is frozen until the party returns, so the handles it holds are found once, at the first sweep that needs them, and pinned in the run's store; a pin is dropped when that module is kept again or entered. Pins are derived from the kept worlds and not saved.
- **When.** At the end of each tick (`World::step`, after the transition and item phases), when the store holds at least `sweep_at` live records; after a sweep `sweep_at` is the live count plus `SWEEP_GROWTH` (4096). `sweep_at` and the released count are saved, so a restored run sweeps at the same ticks as the run that saved. A paused `apply` does not sweep.
- **Visible behaviour.** None: a released record is unreachable, so no script can hold its handle. `spell_ids` entries go with their records.
- **Protocol.** v41 (ADR-0055 amendment 2, step 40 -> 41). Snapshot determinism hashes are unchanged.
- **Tests.** `script::reclaim::tests::*` (scan by type name, skipped store and kept worlds, nested arguments, a sweep keeps what is held and never reuses a handle, the end-of-tick sweep waits for growth and keeps kept worlds' handles); `world_save::migrate::tests::step_40_makes_the_store_sparse_and_empties_kept_copies`; the save fixtures.

## Amendment 25 (2026-12-06): a trigger's or encounter's continuation carries the entering object too

- **Status:** Accepted, provisional (the behaviour description covers area and module entry only; the trigger case is open). No protocol change, no saved-shape change: the optional `entering` field of amendment 19 is reused.
- **What was wrong.** A save at the start of a module with an installed mod stayed black for good. The mod replaces the `OnEnter` of the polygon the player arrives in: it fades out, then `DelayCommand(0.25, ExecuteScript(<the original setup script>, OBJECT_SELF))`. The module's `OnEnter` (same mod) calls `HoldWorldFadeInForDialog`. The original setup script tests `GetIsPC(GetEnteringObject())` before it starts a cutscene, whose first line fades in. Under amendment 19 a trigger's continuation carried no entering object, so the test failed, no conversation started and nothing lifted the fade.
- **Evidence.** The mod is released and was played on the original engine, where the cutscene starts: the delayed run there reads the player. That is one observation for trigger context, from content, not from a behaviour description.
- **Rule.** A continuation (`DelayCommand`, `AssignCommand`) made by any script whose event data holds an entering object carries it, whatever object the script runs as. In practice that adds trigger and encounter `OnEnter` scripts to the area and module of amendment 19 (no other hook sets an entering object). A carried object that no longer exists reads invalid. Doors, placeables and creature hooks have no entering object and carry nothing, as before; the other event fields (exiting object, clicker, user-defined number and the rest) are still not carried.
- **Effect on saves.** None to the format. A save made after such a fade (saved after the delayed run found nothing) is not repaired; a save from before the arrival plays it right.
- **Tests.** `scripts_world::a_trigger_continuation_reads_the_entrant` (delayed `ExecuteScript`, plain delay and assign from a trigger's `OnEnter`; fails without the change). The amendment 19 tests are unchanged.

## Amendment 26 (2026-12-08): getting up after a Force throw

- **Status:** Accepted, provisional (Cotoroid's own presentation; no research). No protocol change.
- **Rule.** `specs/presentation.md` section 9c. After every phase that emits a cue, `rise_phase` rewrites the step's `AnimationStarted` cues: a standing cue that replaces a lying one becomes the model's rise clip and waits for it to end; a timed lying cue that runs out rises; a dialogue node's gesture is not played on a lying participant. A creature that rises is held like one under a state effect: its queue does not advance (the gate of amendment 1's queue) and it does not move.
- **Effect on saves.** A new optional field `rise` on the world (the lying and rising records, entity ids, ticks, the waiting cue), left out while empty; a save without it reads as empty. No migration step and no protocol bump: no existing key changes.
- **Tests.** `rise.rs` in the core's integration binary.

## Amendment 27 (2026-12-08): an uncommandable creature still takes a queued jump

- **Status:** Accepted, provisional. No protocol, save-schema or tick-model change.
- **What was wrong.** A scripted death scene went wrong: the character lay in the wrong place and facing, then jumped when the death clip started, and the placed cameras looked past it. The character surrenders by script (`SetCommandable(FALSE)`). K1CP's scene script then clears its actions and queues `ActionJumpToLocation` onto a waypoint; vanilla's version used the immediate `JumpToLocation`. We refused the queued jump (the gate of every action routine), so it kept the facing it fell with. K1CP's death clip keys the body at that waypoint in area space, and the fall facing depends on the fight, so the patch only works if the jump lands in the original.
- **Evidence.** Content only: K1CP is played on the original engine, and its clip and cameras assume the mark. A behaviour description confirms the gate for `ClearAllActions`, `ActionStartConversation`, `ActionDoCommand` and non-negative `PlayAnimation`; it does not cover jumps, and left queued movement open.
- **Rule.** `queue_action` admits `Action::JumpTo` (`ActionJumpToLocation`, `ActionJumpToObject`) on an uncommandable creature; every other action is still refused and counted. The clear before it is still refused, so the jump waits behind what the creature already has queued.
- **Measured.** Headless from a brought-forward save: the character is placed on the mark (moved 7 cm) with its facing. Windowed: the prone body's head and the first frame of the death clip's head are within 4 cm (before: the body lay rotated, and the clip snapped it round); the scene's close shot frames the face.
- **Tests.** `scripts_world::an_uncommandable_creature_still_takes_a_queued_jump` (the jump lands with the location's facing; only the clear is refused). `not_commandable_refuses_actions_clears_and_player_moves` unchanged.

## Amendment 28 (2026-12-12): which orders an uncommandable creature takes (supersedes amendment 27)

- **Status:** Accepted, provisional (medium, KotOR I evidence only; KotOR II shares the rule until it is checked). No protocol, save-schema or tick-model change.
- **Rule.** While `SetCommandable(FALSE)` holds: `ActionJumpToLocation`, `ActionJumpToObject`, `JumpToLocation` and `JumpToObject` are refused and counted, `AssignCommand` included; `ActionMoveToLocation` and `ActionForceMoveToLocation` are queued; `ActionMoveToObject`, `ActionForceMoveToObject`, `ActionWait` and timed animations are refused as before. The gate is at queue entry only: an order admitted before runs.
- **Consequence.** The scene character's clear and jump are both refused in the base and the K1CP content, so it keeps the place and facing it fell with. Amendment 27's reading of the content was an inference; a later behaviour description contradicts it.
- **Tests.** `scripts_world::an_uncommandable_creature_refuses_every_jump`, `an_uncommandable_creature_takes_a_move_to_a_point_only`.

## Amendment 29 (2026-12-12): the number of local variables is the game's

- **Status:** Accepted (measured in original saves). Replaces section 6's fixed counts.
- **Rule.** `GameTraits::local_booleans` and `local_numbers`: KotOR I 96 and 8, KotOR II 160 and 32. An index past the end is ignored and counted. An `SWVarTable` of content or of an original save is read to its own length.
- **Save schema.** `Locals` gains `booleans_high` (booleans 128 to 159), left out while 0; no migration.
- **Open.** KotOR II's declaration gives number values 0 to 255; the core keeps the signed byte of KotOR I in both. No value above 127 was found in the saves read.
- **Tests.** `scripts_world::kotor_ii_has_160_booleans_and_32_numbers`.

## Amendment 30 (2026-12-12): `CreateObject` templates known only by their ending

- **Status:** Accepted, both games. No protocol, save-schema or tick-model change. Extends the closed set of amendment 5.
- **Finding.** In a KotOR II module a script makes a placeable whose name is an object's tag and a fixed ending (`GetTag(oObject) + "_suffix"`). No program holds the front, so the create was refused `not_in_catalog` 39 times in 15 s.
- **Decision.** For a program with a `CreateObject` site that is not constant, a constant that starts with `_` and has a letter stands for every creature and placeable template of the stack that ends in it.
- **Cost.** KotOR I gains no template by it.
- **Test.** `objects_create::a_template_named_by_an_objects_tag_and_a_suffix_is_found`.

## Amendment 31 (2026-12-12): nine KotOR II routines that change the world's rules or objects

- **Status:** Accepted, KotOR II only (the routines are optional against a registry, `ONE_GAME_ROUTINES`). No protocol or tick-model change. Two additive saved fields, each left out while default, so a save made without them is byte for byte what it was and none needs a migration step. The questions it settles are answered provisionally.
- **Finding.** `AdjustCreatureAttributes`, `SetForfeitConditions`, `GetLastForfeitViolation`, `SpawnMine`, `GetOwnerDemolitionsSkill`, `DetonateMine`, `RemoveEffectByID`, `RemoveEffectByExactMatch` and `SetDisableTransit` were bound to nothing and did nothing.
- **Decision.**
  - *Attributes.* The base score of the sheet moves by the amount, never below 1, on any creature with a sheet. The stored maximums follow through `World::follow_base_abilities`, the path of a level-up ability point.
  - *Duel conditions* (`script/duel.rs`, `ScriptState::rules`). A party member's Force power cast, item use (flags 2 and 128; a shield is the item that casts a power of the enhancement group with no exclusion), equipping (hands and body) and the start of an attack round (hands and body) are read against the flags. The first violation is remembered and the area is queued an `OnUserDefined` with event 4001; nothing more is sent until `SetForfeitConditions` is called again. Setting the flags reads nothing already worn. The sword tag of flag 8 is `FORFEIT_SWORD_TAG`.
  - *Mines.* `SpawnMine` places a trigger through the code of a mine a party member sets (`World::place_mine`): detect and disarm DC are the bases plus the row's modifiers; without a creator the mine acts with `STANDARD_FACTION_HOSTILE_1` and is for the party to find; with one it takes that creature's faction and is known to the party when the creator is a party member. `DetonateMine` makes it unable to fire and removes a trigger or placeable at once, with no damage and no script. `GetOwnerDemolitionsSkill` is the creator's Demolitions as `GetSkillRank` reads it, 0 with no creator.
  - *Effects.* `RemoveEffectByID` removes the creature's visual effects with that number and no other effect. `RemoveEffectByExactMatch` removes the first effect of the same kind whose first two numbers equal those of the given effect.
  - *Transit.* `SetDisableTransit(TRUE)` makes a door's or trigger's transition request (`request_door_transition`, `request_trigger_transition`) do nothing, counted under `refused` as `transit_disabled`. `StartNewModule` is not gated.
- **Saves.** `ScriptState::rules` (`AreaRules`: flags, last violation, reported, transit switch) and `TrapInfo::spawned`, both `serde(default, skip_serializing_if)`. A new area is a new script state, so both rules end with the area.
- **Provisional.** The 4001 event and its target (the area; content evidence only), once per arming, what counts as a violation and when it is read, the floor of 1, the Constitution effect on current hit points (they move with the maximum), what `RemoveEffectByID` identifies, the first-match rule of `RemoveEffectByExactMatch`, the hidden state of a foe's mine, the clear of the transit switch with the area.
- **Tests.** `k2_world_routines`: every routine at least once; `a_force_power_breaks_flag_one_and_the_area_hears_4001_once_per_arming`, `the_duel_state_is_saved_and_a_default_state_adds_nothing`, `an_adjusted_score_survives_a_save_and_a_load`, `a_spawned_mine_survives_a_save_and_a_load`, `the_transit_switch_is_saved`.

## Amendment 32 (2026-12-12): KotOR II routines bound and corrected

- **Status:** Accepted, KotOR II only (the routines are optional, `ONE_GAME_ROUTINES`). No protocol or tick-model change.
- **Bound.** `DisableMap`, `IsMeditating`, `SetInputClass`, `ChangeObjectAppearance`, `PlayOverlayAnimation` (counted only), `RebuildPartyTable`.
- **Corrected.** `SetFakeCombatState` and the second argument of `GetIsInCombat`, `GetCombatActionsPending`, `CreatureFlourishWeapon` (the fake state, for `IN_COMBAT_TICKS`, provisional), `RemoveNPCFromPartyToBase`, `GetIsPlayerMadeCharacter`, `AdjustCreatureSkills`, `GetSkillRankBase`, the saving throw bases, `GetObjectPersonalSpace`, `GetRandomDestination`.
- **Amendment 31 corrected.** Ability scores wrap as a byte, no floor. The duel conditions and the last violation travel with the party; the transit switch stays with its area. `TrapInfo::owner_demolitions` is read when the mine is placed.
- **Already as the behaviour description.** Several routines (numbers nothing reads back: counted no-ops; one of ours is also saved, so a restored world goes on exactly).
- **Not followed.** `RemoveEffectByID` and the trap script of `DetonateMine`: the content and the routine's comment say otherwise.
- **Not bound.** `EnableRain`, `IsInTotalDefense`, `SaveNPCByObject`: no content calls them.
- **Saves.** `PartyState::map_disabled`, `Combatant::fake_until`, `CreatureSheet::appearance_changed`, `TrapInfo::owner_demolitions`, each `serde(default)` and left out while default.

## Amendment 33 (2026-12-13): the parameters KotOR II added to KotOR I's routines

- **Status:** Accepted, KotOR II only (medium, unverified live). One appended protocol event (ADR-0025 amendment 24).
- **Built.** `CreateItemOnObject`'s `nHideMessage` and `DestroyObject`'s `nHideFeedback`.
- **Already as the answer.** `AdjustAlignment`'s `bDontModifyNPCs` and `GetIsInCombat`'s `bOnlyCountReal`.
- **Counted in the patched profile's compiled scripts** (every constant argument, 2026-12-13):

| Parameter | Calls that set it | Decision |
|---|---|---|
| `nHideMessage` | 9 in 5 scripts | built |
| `nHideFeedback` | 15 in 11 scripts | built |
| `bDontModifyNPCs` | 2 | was built |
| `nBarkX`, `nBarkY` (both routines) | 10 pairs in the tutorial, 4 `nBarkY` in one script | not built: they move the original's own box clear of its own screen layout |
| `PlayMovie`'s `nStreamingMusic` | 3 | not built: whether the music goes on under a film |
| `MusicBackgroundChange*`'s `nStreamingMusic` | none | nothing to build |
| `ShowPartySelectionGUI`'s `nAllowCancel` | 1 of 20 | not built: what the screen does without it is unknown |
| `bDontClearAllActions` | 3 | not built, see below |

- **The queue a conversation start clears.** One behaviour description says the start clears the conversation owner's queue unless `bDontClearAllActions` is set; another says that which queue is cleared is not known. Cotoroid clears none.

## Amendment 34 (2026-12-13): KotOR II's duels, effect numbers and Force points

- **Status:** Accepted. No protocol or save-schema change.
- **Duels.**
  - Event 4001 goes to the area at **every** offence, not once per `SetForfeitConditions`. The "already reported" mark is gone; an old save's is ignored.
  - What is worn on the body is read when it is put on. An attack reads the hands only.
  - The item flag (4) is broken by any item in a hand. A shield is an item whose `baseitems.2da` `itemtype` is 20.
  - The five KotOR II area scripts that answer the event all clear the flags first, so a second event finds nothing to repeat.
- **`RemoveEffectByID`** takes away every effect of the creature whose first number is the one given, not only visual effects. `RemoveEffectByExactMatch` is as built.
- **Force points**. When an attribute change lowers the maximum, the current points are cut to fit. When it raises the maximum, the current points stay.
- **Not built.** `GetPCSpeaker` giving nothing outside a conversation. Eleven of KotOR II's event scripts start a conversation with what it returns; with nothing there the scenes might not start.
- **Tests.** `k2_world_routines`: `a_force_power_breaks_flag_one_and_the_area_hears_4001_each_time`, `armour_is_read_as_it_is_put_on_and_not_when_an_attack_starts`, `remove_effect_by_id_removes_every_effect_whose_first_number_it_is`, `a_wisdom_change_takes_force_points_but_gives_none`.

## Amendment 35 (2026-12-13): the transit switch is about the map, not the doors

- **Status:** Accepted, KotOR II only. No protocol or save-schema change. Replaces the *Transit* rule of amendment 31.
- **Rule.** `SetDisableTransit(TRUE)` refuses the map's return button. Doors, transition triggers and `StartNewModule` do not read it. The switch starts as the area's own `DisableTransit` says, ends with the area and is saved with it.
- **Further evidence.** 12 areas of `k2-patched` are authored with the switch on, and every one has a door or trigger to another module.
- **Not followed.** A behaviour description says that opening the map shows a message *instead of the map*. The message is the return button's own refusal, and the 12 areas include five of one planet's. Ours opens the map and refuses the button.
- **Tests.** `k2_world_routines::a_disabled_transit_leaves_transition_triggers_working`, `the_transit_switch_starts_as_the_area_is_authored`.

## Amendment 36 (2026-12-14): a blow at an object lands though a conversation opens

- **Status:** Accepted for the build, provisional. Narrows decision 2 of amendment 23.
- **Context.** A scripted barrier answers every attack with a one-line conversation, 0.1 s after the blow begins and before it lands. By amendment 23 the blow was then withheld, so the field, which the game says a lightsaber breaks, could not be broken except by chance (a round that started between two lines).
- **Decision.** A party member's round already under way when a conversation opens lands its hits when the target is a door or a placeable. At a creature they are withheld, as before. No new round starts until the conversation ends, as before. Both games.
- **Why.** The conversation rule protects the people of a scene; a blow at an object harms none. The requirement is inferred, and no rule for objects is known.
- **Save.** No new state.
- **Test.** `door_cutting::a_blow_at_a_door_that_talks_when_hit_lands_adr0012_a36`.

## Amendment 37 (2026-12-14, both games' content and original saves, playtest bot): a created waypoint bears its template's tag

- **Status:** Accepted. Corrects *What it makes* of amendment 5 for waypoints.
- **Context.** Scripts of both games create a waypoint from a template and then return the party to the waypoint tagged for the last location. That tag is the `Tag` of the template. Ours took the template argument as the tag, so the return found nothing and the party stood at the area's entrance.
- **Evidence.** No area file of either game places such a waypoint. Original saves show waypoints with that tag in many modules, and none tagged with the template's name.
- **Decision.** `CreateObject` of a waypoint gives it the `Tag` of the `.utw` named by the call. Where there is no such template, or its tag is empty, the name given is the tag, as before (the `nwscript.nss` comment). Both games.
- **How.** A static table of template name to tag, read from the content for the waypoint names the loaded scripts can give (constants of the call, and every constant of a script that computes the name). It is filled wherever scripts join the engine: the module load, the restore, companion kits and adopted conversations.
- **Save.** No format change: the record of a created waypoint already holds the tag it is rebuilt with. A waypoint in a save from before keeps the old tag.
- **Tests.** `objects_create::a_waypoint_bears_the_tag_of_its_template`, `a_restored_world_knows_the_tags_of_waypoint_templates`, `a_placeable_and_a_waypoint_are_made_and_found_by_tag` (no template).

## Amendment 38 (2026-12-15, KotOR II content and original saves, playtest bot): the area's list leaves out the dead

- **Status:** Accepted for the build, provisional until the original's rule is known. Narrows amendment 7.
- **Context.** When the last of a settlement's attackers falls, a death script walks the area's creatures, counts those of the first hostile faction without asking whether they live, and ends the battle at none. Ours listed every body, the caller's own among them, so the count was never none: the doors stayed shut, the party could not leave, and the planet could not be finished on one side.
- **Evidence.** Original KotOR II play shows the battle won with that script. All scripts of both games with a call site of `GetFirstObjectInArea` were listed (about 20 in KotOR II, about 70 in KotOR I), and those that count or remove by faction were read: none found needs a body in the list. One KotOR I counter tests `GetIsDead` itself, so its authors may have expected bodies there; its answer is the same either way.
- **Decision.** `GetFirstObjectInArea` and `GetNextObjectInArea` list no dead creature, from the moment it dies, as a shape does (amendment 5). Both games.
- **Not chosen.** That `GetStandardFaction` gives no faction for the dead would end the battle too, but it has far more call sites (1,248 in the KotOR I count), death scripts among them.
- **Save.** No new state.
- **Test.** `objects_shapes::the_area_does_not_list_a_dead_creature`.

## Amendment 39 (2026-12-15): amendment 38 stays, against a behaviour description

- **Status:** Accepted. No change of behaviour.
- **The description.** Both walks list a body until it is removed, about three seconds after death, and its faction stays. By that, the battle would not end when the last foe falls, and nothing known says why it does.
- **Why ours stays.** The battle is won in both original playthroughs. One of two proposed explanations, that the foes hold another faction, does not fit: original saves show the foes in the counted faction. Until the reason is found, listing bodies would shut the player in again.
- **Shapes** leave out the dead by decision (amendment 5).

## Amendment 40 (2026-12-18): every member placed in a trigger enters it, the leader before the area's `OnEnter`

- **Status:** Accepted (2026-12-17, as a trial). **Replaces** amendment 13 (members placed at an arrival count as inside) and, in amendment 8 and in amendment 6, the place of the placement's trigger enter behind every load job. The transition-polygon exception of amendment 8 stays, now for every member placed. Tick model only: no protocol, save-schema or fingerprint change (occupant sets are already saved).
- **Evidence.** A behaviour description of KotOR I and KotOR II, medium confidence, with one bounded observation of original KotOR I play: a party member placed inside an enabled trigger that is neither a trap nor a transition at an arrival runs the trigger's enter script once, as the entering object of its own run, as it does when it walks in; a member placed outside runs nothing for it. In the observed case the member at the arrival waypoint raised its trigger enter before the area's enter. A second description, low confidence, KotOR I, gives the timing per member: the leader enters as part of its placement, each follower on the first area update after it. The two agree: the first says that each member enters, the second when. The more specific timing of the second is followed. KotOR II's timing is unknown; the same rule is used there.
- **Rule.** A module arrival (a fresh load at the entry point or at a waypoint, a restored module, the same module again) places the leader at the arrival point and the other members around it, all outside the occupant sets of every polygon except those that link to another module. The first trigger phase then enters each of them, in stored object order (polygons by handle, creatures by handle). The enters of the leader, and of the main character where it enters with a leading companion (ADR-0027 amendment 32), are the placement's: their `OnEnter` jobs run before the area's `OnEnter`, after `OnModuleLoad`, the spawns and `OnClientEnter`. The followers' enters run after the area's `OnEnter`. The arrival is recognised by the area's `OnEnter` job waiting in the queue for this tick; no state is added. Members of a world restored from a save stay inside what they stand in, as the player does (amendment 8).
- **KotOR II keeps amendment 13 for followers, pending research.** `GameTraits::followers_enter_at_arrival` (`specs/games.md`): KotOR I true, KotOR II false. In KotOR II the members other than the leader count as inside the polygons they are placed in and enter only by walking in, the main character with a leading companion included (its escort into scene triggers at the arrival point, ADR-0027 amendment 32, applies in both games). The case: arriving at the Ebon Hawk module `004ebo` at its entry point with a companion leading, the main character's place in the formation lies inside the exit trigger `tr_leave_ehawk`, whose `OnEnter` changes module to `601dan`, so under the KotOR I rule the party left the ship at once. The behaviour description gives KotOR II's per-member rule at medium confidence but no timing, and follower placement differs from ours; the question is open. A headless probe of every KotOR I module found no change of outcome from the rule.
- **The order does not depend on the trait.** The leader's enters (and the main character's escorted enters) run before the area's `OnEnter` in both games; only whether followers enter at all is per game.
- **Kept: scenes whoever leads.** ADR-0027 amendments 32 and 33 stay as a deliberate Cotoroid rule (decision of 2026-12-17; see ADR-0027 amendment 52).
- **The case of amendment 13, again.** Amendment 13 was made when the map-camera trigger of the party's ship fired through a member on the first arrival after Taris, started its scene, and the vision the arrival trigger asked for was refused busy. Run again on the trial build with real content (KotOR I with the community patch, from a Cotoroid save in Davik's estate brought forward onto that content, the playtest bot playing on to Dantooine): a follower enters the map-camera trigger on arrival and its scene plays at once; the vision, asked for two seconds later, waits for it and plays when it ends; its last node changes module to Dantooine. A scripted conversation start now waits while another conversation runs (ADR-0018 amendment 14, made three days after amendment 13) instead of being refused, which is why the case no longer breaks. On the build with amendment 13 the same arrival plays the same two scenes in the same order, the map-camera one about half a second later, when the main character walks into its trigger.
- **Effect on recorded runs.** Arrivals where members stand in a polygon with an `OnEnter` script now run that script for each of them, and an arrival-point trigger's script runs before the area's `OnEnter`. Fixed-tick scripted inputs after such an arrival move.
- **Tests.** `party::members_placed_in_a_trigger_at_an_arrival_enter_it_after_the_leader_and_the_area` (replaces `members_placed_in_a_trigger_at_an_arrival_do_not_enter_it_until_they_walk_in`), `party::a_leading_companion_arrives_at_the_arrival_point` (the leader and the main character before the area's `OnEnter`), `transitions::the_trigger_script_of_a_waypoint_arrival_runs_before_the_areas_on_enter` (replaces `the_trigger_script_of_a_waypoint_arrival_runs_after_the_load_jobs`), `transitions::an_entry_point_placement_enters_its_trigger_before_the_areas_on_enter`.

## Amendment 41 (2026-12-18): a surrender and a party removal strip ordinary effects

- **Rule.** A behaviour description for both games (medium confidence). `SurrenderToEnemies`, `ActionSurrenderToEnemies` (when it runs) and `SurrenderRetainBuffs` remove every ordinary effect from the surrendering creature and from every creature or player within the 10 m radius, hostile or not (`World::clear_ordinary_effects`, `World::surrender_to_enemies_of`). Kept: the effects a worn item gives (ADR-0026 amendment 38) and the kinds death keeps (`EffectKind::ends_at_death`). The retain-buffs form spares the effects the surrendering creature applied itself, wherever they sit. A party removal (`RemovePartyMember`, `RemoveNPCFromParty` and `...ToBase`) strips the leaving member's ordinary effects the same way, with nothing spared. `SurrenderByFaction` is not described and clears no effects.
- **KotOR II's queued form.** `GameTraits::queued_surrender_skips_controlled`: KotOR II true, KotOR I false (not established). A queued surrender whose creature is the party member selected for direct control (the leader) when the action runs ends with no effect and is not retried. The queue already runs a surrender when it reaches the front, not at request time.
- **Replaces.** The "effects are not removed" line of amendment 9 (rule 2) and the provisional note of `faction.rs`. No save or protocol change.
- **Tests.** `mechanics_66b::surrender_to_enemies_strips_the_effects_of_the_caller_and_of_those_in_reach`, `mechanics_66b::surrender_retain_buffs_spares_what_the_caller_applied_itself`, `party::removing_a_member_strips_the_ordinary_effects_it_holds`.

## Amendment 42 (2026-12-18, KotOR I): an arrival point that cannot be stood on is searched for within 20 m, a follower's within 10 m

- **Status:** Accepted for KotOR I; KotOR II unchanged. Refines the placement of ADR-0023 decision 5 and ADR-0027 amendment 31. No protocol or save-schema change; one `GameTraits` field (`arrival_search_mm`, `specs/games.md`). Hashes: only an arrival whose point is off the walkmesh changes.
- **Behaviour description.** In KotOR I the party member placed at the arrival waypoint takes its position and facing; when the exact point is not usable, placement searches for a usable nearby point within 20 world units first. Each follower is placed at an offset from the leader's arrival position and facing, turned by that follower's stored heading; one whose exact point is not usable is moved to a usable point within 10 world units; followers face the way the leader arrives. The exact offset distances and angles are not given. Medium confidence, unverified in play. For KotOR II the description gives followers' stored offsets and a 10-unit search but no leader radius, and Cotoroid's offsets stay its own, so KotOR II keeps the point as it is.
- **Rule.** `GameTraits::arrival_search_mm` is `(leader, follower)` in millimetres: KotOR I `(20_000, 10_000)`, KotOR II `(0, 0)`. A leader's arrival point (a fresh load at a waypoint, a restored module, the same module again; `module.rs` and `World::place_arriving`) that is not on the walkable mesh is replaced by the first walkable point on the square rings of `placement::ring_offsets` (1.0 m apart, nearest first, ties counter-clockwise from east) within the leader radius; with none it is kept as it was. A follower's formation point (`formation_spot`) that is not usable (off the mesh, within 0.7 m of the leader or of another member, or behind a door no follower can open) is first replaced by the formation's own alternatives, as before, then by the nearest usable point within the follower radius of the formation point, then by the leader's place. A usable point here is a walkable one: bodies and placeables are not tested at an arrival.
- **The stored heading.** Cotoroid has no stored heading per follower: the formation slot (back 2.5 m, to the side 1.2 m, alternating sides, turned by the leader's facing) is the offset, so each follower's offset is turned by the leader's facing and its slot; every follower takes the leader's facing, as in the description. The offset values stay provisional.
- **Tests.** `transitions::an_arrival_point_off_the_walkmesh_moves_to_the_nearest_walkable_point_in_both_games` (amendment 45), `GameTraits` unit test.
- **Effect on recorded runs.** None unless an arrival point lay off the walkmesh.

## Amendment 43 (2026-12-18): the original's script limits; a script left unrun or cut off is written to the log

- **Status:** Accepted (2026-12-18). No protocol, tick-model or save-schema change. **Replaces** the per-run budget of section 7 (100,000 instructions); the nesting limit of 8 stays as it was.
- **Evidence.** A behaviour description of KotOR II (medium confidence), nothing observed live: loading a script refuses nesting at depth 8 (frames 0 to 7 run, the next is refused), a missing resource and a resource without the compiled-script header, each without running anything; one run is cut off at 131,071 instructions (the 131,072nd fetch stops it); an engine call that reports failure stops the run and the stack goes back to its entry level. KotOR I is not covered by an answer of its own; its engine is the same family and keeps the same limits (provisional).
- **Rule.** Both games. `DEFAULT_SCRIPT_INSTRUCTIONS` and the VM's own default budget are 131,071. The nesting limit stays 8 runs counted from the outermost (a ninth is refused, `ContinuationDropped { NestingLimit }`). A missing script named by `ExecuteScript` does nothing. Content's largest run under the stub host is 2,438 instructions in KotOR I; one KotOR II script (130 instructions) loops on the stub's default answers and ran out of the old budget of 1,000,000 as well, so no content run changes.
- **Not adopted.** The call depth of 1,024 nested `JSR` is Cotoroid's own: the answer's depth is of script runs, not of subroutine calls, and says nothing of subroutine depth. The error codes of the answer are the original's internal numbers; `VmError::kind` names stay.
- **Logged.** The first time each script is refused (nesting, the tick's budget), cut off by the instruction cap, or named by `ExecuteScript` and not found, a line `warning: script <name> ...` is added to the script log (the one `PrintString` writes to; bounded). Counters and `ScriptRan` / `ContinuationDropped` events are as before.
- **Conflict reported, not decided.** A script wrap (ADR-0063) runs the original through `ExecuteScript`, so it takes one level of the 8. Frames are counted as they are, wraps included: nothing of ours nests (the wrap's own level is the only one added, and a wrap's original is a leaf), and the nesting depth of the content's own chains was not measured, so a chain of eight in content that is also wrapped would lose its last run. No such chain is known.
- **Tests.** `execute_script::a_script_left_unrun_or_cut_off_is_written_to_the_log`, `execute_script::a_chain_stops_at_the_nesting_limit_and_the_callers_resume`, `vm_programs::a_run_with_the_default_limits_stops_at_131071_instructions`.

## Amendment 44 (2026-12-19): zero-delay work runs on in its tick only a few hops; the next hop waits for the next tick

- **Status:** Accepted (2026-12-19). **Changes the tick model** (section 3, the script phase): script work far enough down a zero-delay chain runs a tick later. No protocol or save-schema change: the hop count is transient, lives inside one script phase (a save is taken between ticks) and is not part of `Job`.
- **Context.** A zero delay is not a one-frame yield: a zero-delay child runs in the same pass as its parent (section 4; the original's behaviour, `docs/kb`, action queue). A script that signals itself through `DelayCommand(0.0, ...)` (a non-finite or negative delay reads as 0 too) or `AssignCommand` therefore kept the script phase going until the tick budget of 2,000,000 instructions was spent, every tick, about 0.3 s a tick in a development build and 0.8 s at opt-level 0 in a test, and the budget cut it only at the end of the tick.
- **Rule.** Both games. A job queued for the tick being run, by a script run in that tick's script phase, counts one hop more than the run that queued it. Work queued before the phase (hooks queued by the trigger and perception phases, heartbeats, jobs of earlier ticks) counts 0. A synchronous nested run (`SignalEvent`, `ExecuteScript`) counts as its caller, so a chain through `SignalEvent` is counted. Every job queued for the current tick counts, whatever queued it (a delay, an assignment, a hook of a spawned object, an engine job such as a destruction): the count is kept in `ScriptState::push`. A job that runs a script (a hook, a heartbeat, a continuation) that would be more than `MAX_ZERO_DELAY_HOPS` hops from the start of its chain is queued due the next tick, in submission order, and counts 0 there. Jobs that run no script are never put off, but they carry their count on, so a chain through them is still cut. Nothing is dropped. The instruction budget of section 9 stays as the second line of defence (a fan-out: every run that queues two more still fills each tick up to the budget).
- **Limit and measurement.** `MAX_ZERO_DELAY_HOPS` is 8, next to `DEFAULT_MAX_NESTING`; it is a constant, not a `ScriptConfig` field (`ScriptConfig` is saved). Measured with the count switched on and no limit, on the K1CP-patched KotOR I (97 modules) and the TSLRCM and K2CP-patched KotOR II (91 modules), each module run 6,000 ticks headless: the longest chain in any tick was 2 hops (KotOR I: 46 modules with no zero-delay chain, 50 with 1, one with 2; KotOR II: 25, 63 and 3). Played runs of the bot (two seeds from the start of each game, KotOR I to the Taris apartments and on, 200,000 ticks, KotOR II 120,000 ticks on Peragus, and replays of recorded runs) gave 2 at most. The limit is four times that maximum. Not covered: what the idle module runs and those few played hours do not reach (long fights, every conversation and cutscene, late modules of either game, mods); a chain of more than 2 would only move to the next tick, as the limit is meant to allow.
- **Not copied.** The original runs a zero-delay child in the same pass as its parent (confirmed); how long a chain may be is not known, and no behaviour description shows a limit. Cotoroid's limit is its own: it keeps every observed chain in its tick and stops only a script that never ends, which in the original is held to the pass by nothing we know of.
- **Logged and counted.** The first time a script is put off, `warning: script <name> put off to the next tick: more than 8 zero-delay hops in one tick` is added to the script log, once per script (the `abort_sites` key `zero_delay_hops`, like the nesting and budget refusals). `ScriptStats::zero_delay_put_off` counts every job put off; it is left out of the debug section while 0, so the saves and old debug sections read as before.
- **Tests.** `scripts_world::an_endless_zero_delay_loop_runs_a_bounded_chain_each_tick_and_starves_nothing` (replaces `an_endless_zero_delay_loop_is_held_to_the_tick_budget_and_starves_nothing`), `an_endless_loop_through_assign_command_is_held_the_same_way`, `the_budget_still_holds_a_loop_the_hop_limit_lets_through`, `a_chain_of_exactly_the_limit_finishes_in_its_tick_and_the_next_hop_waits`, `a_chain_one_hop_past_the_limit_is_put_off_once_and_written_to_the_log`, `the_put_off_warning_is_written_once_per_script_however_often_it_happens`, `a_fan_out_of_zero_delay_work_is_still_bounded`; `cotoroid_saves::a_save_in_the_middle_of_an_endless_zero_delay_loop_resumes_exactly`; `scripts_props` runs with the tick budget at 50,000 again.

## Amendment 45 (2026-12-19, KotOR II): an arrival point that cannot be stood on is searched for within 20 m, a follower's within 10 m

- **Status:** Accepted. Corrects amendment 42's KotOR II reading. No protocol or save-schema change; `GameTraits::arrival_search_mm` for KotOR II changes from `(0, 0)` to `(20_000, 10_000)` (`specs/games.md`). Hashes: only a KotOR II arrival whose point is off the walkmesh changes.
- **Behaviour description.** In KotOR II the leader's arrival point that is not usable is replaced by a usable point within 20 world units, and a follower's point within 10, as in KotOR I (medium confidence). Amendment 42 read the KotOR II description as having no leader radius; a later description gives one.
- **Rule.** Unchanged from amendment 42; only the KotOR II values differ. The formation offsets stay Cotoroid's own in both games: the descriptions of the KotOR II offsets disagree and are not adopted here.
- **Tests.** `transitions::an_arrival_point_off_the_walkmesh_moves_to_the_nearest_walkable_point_in_both_games`, `GameTraits` unit test.
- **Effect on recorded runs.** None unless a KotOR II arrival point lay off the walkmesh.

## Amendment 46 (2026-12-24): `ActionForceFollowObject`

- **Status:** Accepted, provisional where marked. Both games declare the routine; only KotOR II's content calls it. No tick-model change. The action is saved with its queue: save schema 2 (ADR-0055 amendment 9).
- **Source.** The declaration's comment: the subject follows the object until `ClearAllActions` is called, at the given distance.
- **Rule.** `Action::FollowObject` stays at the front of the queue and moves its subject itself (`script/follow_object.rs`). Within the distance the subject stands; between two creatures the distance is at least their radii and 100 mm. When the object is 500 mm farther off than that, the subject runs after it and plans again at most every 15 ticks while the object moves on. With no path, or when it was held up until the path was given up, it waits 120 ticks and tries again. It is never teleported.
- **End.** A clear of the queue, the object gone, or the subject dead. What is queued behind it waits. `GetCurrentAction` answers `ACTION_FOLLOW`.
- **Provisional.** Every number above, running at every distance, and standing still while the subject is in a conversation.
- **Tests.** `k2_screen_routines` (following, the distance, clearing, a lost object, a save in the middle); the schema-2 fixtures hold a follow; `steering::no_present_action_kind_is_committed`.

## Amendment 47 (2026-12-24, measured in original saves of both games): a stroll rests three seconds between its legs

- **Evidence.** The original saves a random walk as a leg, a wait and the walk, in one group (the leg, or the leg and the wait, can be over and absent). The wait is 3.0 s in all of the more than 1,600 looked at, in both games, but one (15 s, unexplained). The move of the leg has no run mark, and the walk holds its home point.
- **Rule.** The rest between two legs of `ActionRandomWalk` is 180 ticks. It replaces the rest of 1 to 4 s drawn from the walk stream (amendment 11), which was a guess. The walking gait and the home point (amendment 16) are confirmed.
- **Tests.** `objects_random_walk::a_leg_starts_three_seconds_after_the_last`.
- **Effect on recorded runs.** Any run with a random walk changes. A walk saved while it rested keeps the rest it had left.

## Amendment 48 (2027-01-02): who follows an object rests until it has gone three metres

- **Status:** Accepted, provisional (a behaviour description of KotOR II, medium confidence). No tick-model or save-schema change. Corrects amendment 46.
- **Rule.** A subject that has come near its object rests until the object is 3 m farther off than the follow distance (it was 0.5 m). One that has still to get there, or was held up on the way, sets off at any distance. The highest count of `FollowObject::wait` marks the one that rests; a save from before has none and sets off.
- **Ours.** The original is described as looking at how far the goal has moved, not at the gap. Here the gap decides, which is the same when the object walks straight away and saves keeping one more point.
- **Tests.** `k2_screen_routines::a_follower_*`, `k2_screen_routines::a_follow_*`.
