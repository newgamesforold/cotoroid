<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Scheduler, object events and action queues

Implementation: `crates/cotoroid-core/src/script/` (`random_walk.rs` `ActionRandomWalk` (section 19); `scheduler.rs` the job queue, trigger phase and destruction; `actions.rs` action queues; `animation.rs` animation names and timing; `host.rs` the core as the VM's `Host`, dispatch and the fallback; `engine.rs` the two handler sets; `env.rs` the world-free handlers' environment; `routines.rs` the world-dependent engine actions; `install.rs` hooks, globals, tags, polygons and load jobs; `state.rs` script-side state; `objects.rs` VM object handles). The command phase, the movement phase and the control state live in `crates/cotoroid-core/src/{world,control,locomotion}.rs`.
Decisions: ADR-0012 (this contract), ADR-0011 (VM, continuations), ADR-0001 (tick), ADR-0006 (numbers), ADR-0009 (registry), ADR-0010 (protocol, amended to v3 by ADR-0012, to v4 and v5 since), ADR-0013 (command identity and results), ADR-0014 (control authority and locks), ADR-0015 (locomotion and steering). Movement itself (locomotion, steering, the slide rule, speeds): `specs/movement.md`.
Formats side: `crates/cotoroid-formats/src/scripthooks.rs` (hook labels per owner, `Plot`/`Min1HP`/`Locked`, `SWVarTable`).
Tests: `crates/cotoroid-core/tests/scripts_world.rs` (behaviour, one test per rule below), `scripts_worldfree.rs` (world-free routines, `Random`, precedence, animations), `scripts_props.rs` (proptest: random scripts and commands never panic and are deterministic), `crates/cotoroid-godot/tests/scripted_entities.rs` (frontend indices and hash), `crates/cotoroid-core/tests/{commands_results,control_locks,steering}.rs` (sections 4, 7 and 7a), `apps/cotoroid-cli/tests/module_scripts_cli.rs` (reports). Hand-assembled scripts and a synthetic `nwscript.nss` fixture only (`crates/cotoroid-core/tests/fixtures/synthetic_world.nss`).

This file says **when** scripts run and what the world-dependent routines do to world state. What one instruction does is `specs/ncs-vm.md`.

## 1. References

Pinned commits (under `<lab>/tools/`, read-only; licences in `docs/UPSTREAM.md`):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0-or-later) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/engines/kotorbase/script/functions_action.cpp` (`assignCommand`, `delayCommand`), `src/engines/kotorbase/module.cpp` (`delayScript`, `handleActions`), `src/engines/kotorbase/script/container.cpp` (hook labels) |
| reone (GPL-3.0-or-later) | `9417f636f2d13c7b2f359308525009f286d765c0` | `include/reone/game/object/area.h` L42 (`kHeartbeatInterval`), `src/libs/game/object/{area,creature,door,placeable,trigger,encounter}.cpp` (heartbeats, enter/exit), `src/libs/game/object.cpp` (delayed commands), `src/libs/game/script/routine/impl/main.cpp` (`AssignCommand`, `DelayCommand`), `src/libs/game/script/routine/impl/action.cpp` (`ActionDoCommand`), `include/reone/resource/parser/gff/*.h` (hook labels) |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/module/ModuleObject.ts` (heartbeat timer, action queue, `SWVarTable`), `src/module/{Module,ModuleArea,ModuleCreature,ModuleDoor}.ts`, `src/nwscript/NWScriptDefK1.ts` (routine implementations and the K1 declaration comments), `src/enums/module/ModuleObjectScript.ts` (hook labels) |

The K1 declaration comments (ranges of locals and globals, the facing convention) were read in KotOR.js's copy of the K1 definitions; the install's `nwscript.nss` is the authority for routine ids and signatures (ADR-0009) and is never copied into the repository.

**No code was ported.** The scheduler is an original implementation written from the behaviour the references describe and the decisions below. `docs/THIRD_PARTY.md` has no row for it.

## 2. Where the references agree and disagree

| Topic | xoreos | reone | KotOR.js | Cotoroid (ADR-0012) | Pinned by |
|---|---|---|---|---|---|
| Heartbeat period | none fired | 6 s, all objects in step | 3 s, staggered per object | 6 s (360 ticks), in step | `heartbeats_fire_every_360_ticks_in_handle_order` |
| `DelayCommand` time base | milliseconds, `f × 1000` truncated | seconds as a float timer | milliseconds | ticks: `round_half_even(f × 60)` | `delays_round_half_even_to_ticks` (unit), `delay_command_orders_by_due_tick_then_creation` |
| Same-time order | FIFO (`std::multiset` by timestamp, equal keys in insertion order) | FIFO | LIFO | FIFO by `(due, seq)` | `delay_command_orders_by_due_tick_then_creation` |
| `AssignCommand` | delay-0 script, assignee as `OBJECT_SELF` | "do command" on the assignee's action queue | runs at once | zero-delay job, after the calling script, FIFO; more than 8 zero-delay hops from the start of a chain in one tick: next tick (ADR-0012 amendment 44) | `assign_command_runs_after_the_caller_with_the_assignee_as_self` |
| `ActionDoCommand` | not implemented | a `DoCommandAction` appended to the caller's queue | `caller.doCommand` (the caller's queue) | appended to `OBJECT_SELF`'s action queue | `action_do_command_waits_for_the_move_before_it` |
| `SignalEvent` | synchronous | synchronous | synchronous | synchronous, nesting limit 8 | `signal_event_runs_user_defined_synchronously_with_the_number` |
| Tags | case-sensitive | case-insensitive | case-insensitive | case-insensitive, mismatches counted (information only: in one module every mismatch is an upper-case waypoint lookup of a content walking helper against lower-case stored tags; ADR-0012 amendment 7) | `tag_lookups_ignore_case_count_nth_and_exclude_the_origin_for_nearest` |
| Commandable flag | stored | stored, not enforced | stored, not enforced | enforced: refuses new actions, `ClearAllActions`, player moves (a behaviour description agrees) | `not_commandable_refuses_actions_clears_and_player_moves` |
| `DestroyObject` | immediate | immediate (delay ignored) | creatures and placeables deferred by the delay, others immediate | a job at `now + delay` for every entity kind; continuations of the destroyed object dropped | `stale_handles_are_invalid_and_destroyed_callers_drop_their_continuations`, `the_player_cannot_be_destroyed` |

The choices in the Cotoroid column that nothing in the repository can check against the original (heartbeat period and phase, `AssignCommand`, equal-time order, commandable, tag case, `SignalEvent`, `DestroyObject`, module transitions in section 12, local ranges in section 10, load order) are provisional, as are the animation rules of section 7.

## 3. Script objects and hooks

A **script object** is the module, the area (one area per module world so far), or an entity (ADR-0010). Each has an `ObjState`: tag, hook table, locals, action queue, `commandable` (initially true), and the plain-data flags `plot`, `min_one_hp`, `locked`, `encounter_creature`.

Hook tables come from content: `module.ifo` for the module, the `.are` root for the area, and for entities the template (UTC, UTD, UTP, UTT, UTE, UTM) with **GIT instance fields overriding** the template's when the instance has the field. A hook whose script is missing or unreadable is recorded in the load report and never fires. The labels read per owner are the union of the three references (`scripthooks.rs`).

Hooks fired by the core now:

| Owner | Label(s) | Fires |
|---|---|---|
| Module | `Mod_OnModLoad` | once, tick 1 |
| Module | `Mod_OnClientEntr` | once, tick 1, entering object = the player |
| Module, area, creature, door, placeable, trigger, encounter | `Mod_OnHeartbeat`, `OnHeartbeat`, `ScriptHeartbeat` | every 360 ticks from tick 360; an inactive encounter skips its script |
| Module, area, creature, door, placeable, trigger, encounter | `Mod_OnUsrDefined`, `OnUserDefined`, `ScriptUserDefine` | `SignalEvent` with `EventUserDefined(n)` |
| Creature | `ScriptSpawn` | once, tick 1, in handle order |
| Area | `OnEnter` | once, tick 1, entering object = the player |
| Trigger, encounter | `ScriptOnEnter` / `OnEntered`, `ScriptOnExit` / `OnExit` | a creature or the player crosses the polygon (section 6) |

The creature `ScriptDialogue` hook fires when `ActionStartConversation` addresses the creature, and the creature `ScriptEndDialogu` and placeable `OnEndDialogue` hooks fire on a conversation's owner when it ends (`specs/dialogue.md`). Every other label (`OnUsed`, `OnOpen`, `ScriptDeath`, `ScriptOnNotice`, `OnOpenStore`, ...) is read, listed by `module scripts` as "not fired yet", and fires when the system that owns it (use, combat, perception, stores) exists. No hook is faked.

## 4. The tick

ADR-0001's tick is one call of `World::step(commands)`, where `commands` is a slice of `Command { id, body }` (protocol v5, ADR-0013). With scripts enabled it runs:

1. the frontend's **commands** (protocol v5; details below): lock expiry, validation of every command, one `CommandResult` per command in submission order, then the accepted commands applied;
2. the **action phase**: the module, the area, then every entity in handle order, each advancing the front of its action queue by one step (section 7);
3. **movement** of every moving entity, in handle order: planned paths and steering (details below; `specs/movement.md`);
   - **3a. the perception phase** (ADR-0024, `specs/perception.md`), every 60th tick: each living creature and the player compares what it hears and sees with the last pass, in handle order; each change queues the creature's `OnPerception` hook (`ScriptOnNotice`) as a job due now. It runs with scripts off too and emits no event of its own;
4. the **trigger phase**: first the encounter update (ADR-0053 amendment 1: exhaustion, respawn on the world tick, one queued creature per encounter, waiting scans), then every trigger and encounter polygon in handle order against every creature and the player in handle order; each crossing emits `TriggerEntered`/`TriggerExited` and queues the hook as a job due now;
5. the **script phase**: jobs due at or before this tick, in `(due, seq)` order, including jobs that runs in this phase queue for this tick, until none is due or the tick budget is spent (section 9); a job that runs a script and is more than 8 zero-delay hops from the start of its chain waits for the next tick (section 9);
6. the **dialogue phase** (ADR-0018, ADR-0012 amendment 3): the conversation in progress takes the player's command of this tick or advances its line timer, then a start requested during the tick starts; its scripts run here, and jobs they queue for this tick run in the next tick's script phase (`specs/dialogue.md` section 8).

### Phase 1: commands, validation and results (ADR-0013, ADR-0014)

Phase 1 runs in this order and never reads a clock or iterates a hash container:

1. **Lock expiry.** Every lock whose release tick is at or before the current tick is released, in `LockKind` order, and counted (section 7a).
2. **Validation.** Every command is validated completely, in submission order, against the state at the start of the phase: no command sees the effect of another command of the same batch. Validation changes nothing. The checks of a player command, in this order, the first failure being the result:
   1. the actor exists (`UnknownEntity`);
   2. the actor is in the party (`NotInParty`);
   3. for `Steer`, the actor is the leader (`NotLeader`);
   4. the actor is commandable (`NotCommandable`);
   5. the play context permits the command (`WrongContext`; the only context so far is `World`, which permits everything);
   6. no active lock whose scope contains the command's class blocks it (`InputLocked(kind)`, the first blocking kind in `LockKind` order);
   7. the command's own checks: `MoveIntent` the target bounds (`TargetOutOfBounds`), `NotMovable` and the path errors (`TargetOffMesh`, `EntityOffMesh`, `Unreachable`); `Steer` `NotMovable`.

   `Wait` has no actor and no class and is always accepted. A `Steer` with `Gait::Stop` is checked only up to step 3: ending one's own steer never adds movement, so a lock or a refusal to command cannot keep it from stopping (it only ends an active steer).
3. **Supersession.** Among the accepted `Steer`s of one actor in the batch (a `Stop` counts), the last one applies; each earlier one gets `Superseded` and changes nothing. A rejected `Steer` never supersedes another.
4. **Results.** One `CommandResult { tick, id, outcome }` is emitted per command, in submission order, before any consequence event of the batch (`PathPlanned`, `SteerStopped`). `outcome` is `Accepted { action }` (`action` is `None` until a command creates a queued action), `Rejected(reason)` or `Superseded`. Counters (`ControlStats::results`, not hashed) key them `accepted`, `superseded`, `rejected:<reason>`.
5. **Application.** The accepted commands are applied in submission order. A rejected command has changed nothing: its action queue, locomotion, flags and counters that reach the hash are as before (test `rejected_commands_change_nothing`). In particular a `MoveIntent` clears the actor's action queue only now, after validation; an earlier version cleared it first, so a rejected move emptied the queue (test `rejected_move_keeps_the_action_queue`).

Tests: `every_command_gets_exactly_one_result_in_order`, `equal_commands_in_one_batch_get_their_own_results`, `rejected_commands_change_nothing`, `rejected_move_keeps_the_action_queue`, `move_intent_for_a_non_party_creature_is_not_in_party` (`crates/cotoroid-core/tests/commands_results.rs`); `later_steer_in_a_batch_supersedes` (`steering.rs`).

### Phase 3: movement and steering (ADR-0015)

Every entity has one `Locomotion`: `Idle`, `Path { corners, goal, cause }` or `Steer { heading, gait }`. Only this phase advances it. Entities go in handle order. A `Path` walks its corners at the entity's speed; the path's `cause` is `Player(CommandId)` (a `MoveIntent`), `Action(ActionId)` (a queued `MoveTo`) or `Wander` (the synthetic world). A `Steer` moves the entity once per tick along its heading at its gait speed and turns its facing toward the heading; both rules are in `specs/movement.md`. An accepted non-`Stop` `Steer` also cancels the actor's queued actions that `steer_cancels` names (section 7). Triggers are tested in phase 4, after the move, so a steered actor fires `OnEnter`/`OnExit` like a walking one (test `triggers_fire_while_steering`).

A steer ends, with `SteerStopped { tick, actor, reason }` and a counted reason, on: a `MoveIntent` for the actor (`MoveIntent`), a teleport (`Teleport`), `ClearAllActions` on the actor (`ClearAllActions`), its destruction (`Destroyed`), a lock whose scope contains `Movement` being taken (`InputLocked(kind)`), a leader change (`LeaderChanged`, unreachable until the party system exists), and a scripted `ActionMoveTo` of the actor that starts its path (`ScriptedMove`). The frontend's own `Steer` replacing or stopping a steer gets no `SteerStopped`: its `CommandResult` acknowledges it. Holding still against a wall is not a stop: the intent persists.

The order is total: phases are fixed, entities inside a phase go in handle order (`EntityId`: index, then generation), and jobs go by due tick and then by a world-wide creation sequence number. No hash container is iterated; no clock or unseeded random number is read.

## 5. Jobs

A job is one of: fire a hook (with event data: entering object, exiting object, user-defined number), a heartbeat (fires the hook and re-queues itself 360 ticks later), a continuation (`DelayCommand` or `AssignCommand`), or a destruction. Each is queued with `(due, seq)`, `seq` taken from one counter per world.

* **Load.** At load the queue holds, due at tick 1 in this order: `Mod_OnModLoad`; creature `ScriptSpawn` in handle order; `Mod_OnClientEntr`; area `OnEnter`. Then the first heartbeat of every object with a heartbeat hook (module, area, entities in handle order), due at tick 360. Creatures already inside a polygon at load are recorded as occupants and get no `OnEnter`. The player is an occupant only when its world comes from a save (an original save laid over the content, or a Cotoroid save). Placed by a module arrival of any kind (a fresh load at the entry point or at an arrival waypoint, a restored module, the same module again), it enters every polygon it stands in on its first trigger phase, except a polygon that links to another module, which keeps it as an occupant so that arriving inside a transition trigger does not send it back (ADR-0012 amendments 6 and 8). In KotOR I every party member placed by the arrival does the same (ADR-0012 amendment 40, replacing amendment 13); in KotOR II followers count as inside and enter only by walking in, pending research (`GameTraits::followers_enter_at_arrival`). The order below holds in both games. The order on that tick: `Mod_OnModLoad`, the spawns, `Mod_OnClientEntr`, then the `OnEnter` of each polygon the leader was placed in (and of those the main character enters with a leading companion, ADR-0027 amendment 32), then the area's `OnEnter`, then the followers' `OnEnter` runs, in polygon then creature handle order. The trigger phase moves the area's `OnEnter` job, and what was queued behind it for this tick, behind the leader's enters; the arrival is recognised by that job waiting, so nothing is saved for it. A member of a world restored from a save stays an occupant, as the player does. The scripts' own guards (the entering object, once-only flags) decide what runs; the engine does not tell an arrival from a walk-in.
* **`DelayCommand(f, a)`.** The continuation is queued at `now + round_half_even(f × 60)` ticks, with the caller as `OBJECT_SELF`. `f ≤ 0`, NaN and infinities give 0 ticks; delays are clamped at 2^42 ticks. A delay of 0 runs later in the same script phase, after the jobs already queued for this tick.
* **`AssignCommand(o, a)`.** The continuation is queued due now, with `o` as `OBJECT_SELF`. It runs after the calling script returns and after every job queued before it. An invalid `o` drops it at once (`InvalidAssignee`).
* **`DestroyObject(o, f)`.** A destruction job at `now + delay`. The player cannot be destroyed (counted as refused).
* **Dropping.** A continuation whose `OBJECT_SELF` no longer exists when it comes due is dropped (`CallerGone`). One whose program is not loaded, or is loaded with another digest, is dropped (`ProgramMissing`). A continuation passed to an unimplemented routine is counted as dropped (`unimplemented_routine`). Every drop emits `ContinuationDropped`.

A run started from a job reads `GetEnteringObject`, `GetExitingObject` and `GetUserDefinedEventNumber` from its event data; a continuation sees empty event data, except that one made by a script with an entering object (the area or the module on entry, a trigger or an encounter on `OnEnter`, or a creature running work resumed from one of these) carries that entering object (and only it) into the resumed run, and on into nested delays (ADR-0012 amendments 19 and 25, provisional: the behaviour description covers area and module entry only; triggers and encounters follow content evidence). Creature hooks set no entering object, so creature-initiated work carries nothing. The job field `entering` is omitted from the save when empty.

## 6. Triggers

Trigger and encounter geometry is the ground projection of the GIT polygon, offset by the instance position, in integer millimetres. Containment uses the core's integer point-in-polygon test (`geometry::polygon_contains`, boundary counts as inside). Each polygon keeps an ordered set of occupants. A creature or the player inside now and not before enters; one in before and not now exits. Destroyed entities leave every occupant set silently. Teleports (`JumpTo*`) are seen by the next trigger phase like any other move.

## 7. Action queues

An **action** is a queued unit of work on one object: `DoCommand` (a continuation), `Wait { ticks }`, `MoveTo { goal, range, started }`, `JumpTo { goal, facing }`, `Animate { animation, speed, duration, ticks_left }`. The action phase advances only the front action of each object, one step per tick:

| Action | One step |
|---|---|
| `DoCommand` | pop it and run the continuation with the owner as `OBJECT_SELF` (skipped this tick while the tick budget is spent) |
| `Wait` | count one tick down; pop at zero (`ActionWait(f)` waits `round_half_even(f × 60)` ticks) |
| `MoveTo` | within range: pop (counted `moves_arrived`; the path it planned, if still its own, is dropped); not started: plan a path to the goal (an object's position is read now) with cause `Action(its id)`; no path: pop and count `moves_failed`; started and the locomotion's cause is still its id: wait; started and the cause is no longer its id: pop (below) |
| `JumpTo` | pop and teleport (snapped to the walkmesh when the point is on it) |
| `Animate` | not started: resolve the animation, emit `AnimationStarted`, hold the queue (below); started: count one tick down, pop at zero (a long request first drops its identical followers, below) |

`ActionPlayAnimation(nAnimation, fSpeed, fDurationSeconds)` queues an `Animate` action (ADR-0012 amendment 1; amended by amendment 10: script animation follows the original as a behaviour description gives it). When it first reaches the front the core maps the `ANIMATION_*` constant to an animation of the entity's model (`animation.rs`: creatures and the player, doors and placeables), resolves the clip with `ModelAnimations::resolve` (the first candidate name the model has, else the terminal `default`), reads its length from the MDL (the model's animations, then its supermodels'), emits `AnimationStarted` and holds the queue for `n` ticks: the next action's first step is `n` ticks after the animation's (`n` of 0 or 1: the next tick).

* **Occupancy**. A fire-and-forget animation plays `round_half_even(L x 60 / |speed|)` ticks and ignores the duration; at a speed of exactly zero it plays `L`; a negative speed plays forward at its magnitude (reverse playback is not copied). A looping animation with a positive duration holds the queue for `round_half_even(seconds x 60)` ticks whatever the speed, without a duration for a single cycle. `L` is the clip length, or one second when the length is unavailable: no clip (not even `default`), or a clip whose length is zero, negative or not finite; the one second divides by the speed like a clip length. Counted (`animation_length_unavailable`, `nonpositive_length`, `fell_back_to_default`, `negative_speed`, `zero_speed`). An unknown constant fails at once (counted, no event).
* **A direct request**. A creature constant of `0..=32` with a negative duration (`-1.0` in content) is not an action: the core emits `AnimationStarted` at the call, queues nothing, clears nothing and does not apply the speed argument (the event carries 1.0). A loop repeats until replaced, a one-shot (10, 11, 20) plays its length once; neither holds the queue. `ActionPlayAnimation` and `PlayAnimation` take this path alike. Nothing is added to the world state or a save: the event is the record.
* **`PlayAnimation(nAnimation, fSpeed, fDurationSeconds)`**. It clears the caller's actions the way a steer does (`steer_cancels`: everything that has not started and every started action that is not committed; the movement stops; open interactions, attacks and casts end with `ClearAllActions`) and then queues an `Animate` that holds the queue like the queued one. A committed action (a combat round or cast in progress) stays at the front, the movement is not stopped and the `Animate` waits behind it. A non-commandable caller is refused (counted); an unknown constant clears nothing; a caller that is not an entity is counted and does nothing.
* **Long requests**. While the front `Animate` has a duration of 30 s or more, the consecutive `Animate` actions behind it with the same translated clip and an equal speed are dropped (counted `followers_dropped`), stopping at the first that differs, on each processing turn and before the completion decision. A script queue holds at most 1,024 actions (`MAX_QUEUED_ACTIONS`); a script action beyond that is refused and counted (`queue_cap_refused`).
* **Not copied.** The same-pass chaining of zero-cost actions (the tick model stays one step per object per tick), binary32 budget arithmetic, and reverse playback.

The frontend plays the clip; the core alone decides the timing. Its candidate lists end in the same terminal `default` (`candidate_list`). The adapter's door, placeable and death cues have no fixed length: they last while the object stays in the new state and the frontend holds the last frame of the model's clip. Tests: ADR-0012 amendment 10.


**Action identity** (ADR-0015 decision 2). Every queued action is a `QueuedAction { id: ActionId, action, started }`. The id comes from one counter per world (`World::last_action_id`, ids start at 1, never reused) and is what a later queue UI or `CancelAction` refers to. `Accepted { action }` of a `CommandResult` is the slot that will carry the id of an action a command created; no command creates one yet, so it is `None`. Lifecycle events (`ActionQueued`, `ActionStarted`, `ActionCompleted`, `ActionCancelled`) are decided in ADR-0015 and not emitted yet. Test `action_ids_are_unique_and_increasing`.

**The `started` flag.** `QueuedAction::started` is set when an action has reached the front of its queue and the action phase has stepped it at least once. It is not the `started` field of `MoveTo` (which means a path was planned). A steer cancels, through the one function `steer_cancels`, every action that has not started, and a started one unless its kind is *committed* (`Action::is_committed`). The kinds that exist (`MoveTo`, `Wait`, `Animate`, `DoCommand`, `JumpTo`) are **not** committed, so an accepted non-`Stop` steer cancels every present kind, as a `MoveIntent` clears the queue. Cancelled actions are counted (`actions_cancelled_by_steer`). Whether a *started attack or cast* is committed is not decided here (open question; the decision is that both are committed); see the evidence subsection at the end of section 7a.

**`MoveTo` completion, by cause.** A `MoveTo` is under way while the entity's locomotion is `Path { cause: Action(its id) }`. It completes in one of three ways, counted separately in `ScriptStats`:

* *arrival*: the entity is within `range` of the goal (`moves_arrived`);
* *interruption*: the locomotion's cause is no longer its id because something replaced the path: a player `MoveIntent`, a steer, a teleport, `ClearAllActions`, another `MoveTo`. The interruption is counted when the path is replaced (`moves_interrupted`), not when the action notices, and the action pops without success;
* *the path ended at its planned goal outside the range* of a goal object that moved meanwhile (`moves_ended_out_of_range`).

Before ADR-0015, a `MoveTo` decided it was done by noticing that the entity's target and path fields were empty, whoever emptied them, so an unrelated path change ended it as if it had arrived. Test `move_to_interrupted_by_a_player_command_reports_interruption`.

`ActionMoveToObject(o, run, range)` stops within `range` metres (quantised to mm); `ActionMoveToLocation` goes to the point. `JumpToLocation`/`JumpToObject` teleport at once, outside the queue. `ClearAllActions` empties `OBJECT_SELF`'s queue, except any queued `ActionStartConversation` (ADR-0018 amendment 19), and stops its movement (locomotion `Idle`; an active steer ends with `SteerStopped`). The `bRun` argument of the `ActionMoveTo*` routines is read: false walks the path at the creature's walk rate and `EntityView::gait` is `Walk`, true runs it (ADR-0015 amendment 11).

**Commandable.** A non-commandable object refuses new actions, `ClearAllActions` and player commands (`MoveIntent` and `Steer` get `NotCommandable`, step 4 of phase 1); each refusal is counted. `SetCommandable` itself always works. All four jumps, queued or immediate, are refused too; a move to a place (`ActionMoveToLocation`, `ActionForceMoveToLocation`) is admitted (medium confidence; ADR-0012 amendment 28). The gate is at queue entry: an order admitted before runs. NWN documents this behaviour; the KotOR references store the flag without enforcing it, so this is a choice (ADR-0012) pinned by a test. A behaviour description (2026-11-15) agrees with the refusals of `ClearAllActions`, `ActionStartConversation`, `ActionDoCommand` (discarded, not queued) and non-negative `PlayAnimation`, and with the direct negative-duration `PlayAnimation` bypassing the gate, so this is a documented rule, not only a choice; a second rule (a commandable `ClearAllActions` also removes a queued conversation) is not followed, by decision (ADR-0018 amendment 19, 21). `CancelCombat` ends the combat state whatever the flag and gates only its queue clear.

## 7a. Control and locks (ADR-0014)

Implementation: `crates/cotoroid-core/src/control.rs` (state, scopes, validation helpers, counters), `world.rs` (phase 1, lock side effects), `script/routines.rs` (the three routines). Tests: `crates/cotoroid-core/tests/control_locks.rs`.

**State.** `World` holds a `ControlState { leader, party, solo, context, locks, restrict_mode }`. `load_module` installs `leader = player`, `party = [player]`, `solo = false`, `context = World`; the synthetic world uses its single entity as leader and party. Control authority is gameplay state (saved, replayed, visible to the bot); input focus (menus, camera drag, text entry) is frontend state and never reaches the core.

**Locks.** `locks` is a `BTreeMap<LockKind, Lock>` of independent locks. Each has a **scope**, the set of `CommandClass`es it blocks, and a release rule. A lock blocks a command only if its scope contains the command's class; a command without a class (`Wait`) is never blocked. `Steer` and `MoveIntent` are class `Movement`. `Interaction` is declared and used by the first interaction command. Scripts are not subject to locks: their actions keep the rules of section 7 (test `scripts_still_act_during_no_clicks`). The scope of each kind is one row of `control::scope_of`:

| Kind | Source | Scope | Release |
|---|---|---|---|
| `NoClicks` | `NoClicksFor(f)` | `NO_CLICKS_SCOPE` = `{Movement, Interaction}` (provisional; an open question) | phase 1 of the first tick at or after `until` |
| `RestrictMode` | `SetPlayerRestrictMode(n != 0)` | `RESTRICT_MODE_SCOPE` = `{}` (blocks nothing; its effect in the original is unknown) | `SetPlayerRestrictMode(0)` |

Releasing a lock never releases another. A lock never cancels queued actions or a path already under way: only `ClearAllActions`, a steer or an explicit cancel do. Taking a lock whose scope contains `Movement` ends the leader's steer with `SteerStopped { InputLocked(kind) }`; taking one whose scope does not leaves the steer running (test `a_lock_without_movement_scope_leaves_an_active_steer_running`).

**Routines** (bound by name and signature against the profile's registry, ADR-0009):

| Routine | Signature | Behaviour |
|---|---|---|
| `NoClicksFor` | `void NoClicksFor(float fDuration)` | takes `NoClicks` with `until = now + round_half_even(f x 60)` ticks (as `DelayCommand`) |
| `SetPlayerRestrictMode` | `void SetPlayerRestrictMode(int bRestrict)` | stores the value for this area; the `RestrictMode` lock is held while it is non-zero. Off in a module entered for the first time, as it was left in one returned to (ADR-0014 amendment 3) |
| `GetPlayerRestrictMode` | `int GetPlayerRestrictMode(object oObject)` | returns the stored value (one player; the argument is not read) |

**Extend, never shorten.** A later `NoClicksFor` call keeps the later of the two release ticks (`Extended` when the new tick is later, `Unchanged` otherwise). The lock's scope is replaced by the row's scope. This is a choice (KotOR.js sets a timer; nothing reports what the original does on overlap), pinned by `no_clicks_for_extends_and_never_shortens`. Counters (`ControlStats`, not hashed) count locks taken, extended, unchanged and released per kind (`no_clicks`, `restrict_mode`).

**Expiry.** `NoClicksFor` runs inside a tick `n` (an action or a script run), after that tick's phase 1. The lock has `until = n + d` (`d` = the delay in ticks) and is released in phase 1 of the first tick at or after `until`, that is tick `n + d`, before that tick's commands are validated. So the lock is visible in the snapshots of ticks `n .. n + d - 1` and blocks the command batches of ticks `n + 1 .. n + d - 1`; the batch of tick `n + d` is validated unlocked (test `no_clicks_for_blocks_player_commands_for_its_duration`). A `NoClicksFor` of 0 ticks is visible in the snapshot of tick `n`, blocks no batch and is released in phase 1 of tick `n + 1`.

**`ControlView`.** Every snapshot carries `ControlView { leader, party, solo, context, locks: Vec<LockView { kind, blocks }> }`, locks in `LockKind` order, each with the classes it blocks (test `control_view_is_in_every_snapshot`). A frontend draws "you cannot act now" and chooses its input context from it; the bot reads the same view. A frontend may be stricter than the core; the core validates every command and cannot be bypassed.

**Saves (contract).** A Cotoroid save stores the `ControlState` (`NoClicks` as remaining ticks), the `Locomotion::Path` of each entity with its cause, and the `ActionId` counter. A `Steer` is live input and is not saved: on load every actor is `Idle`. See `specs/movement.md`.

**Paused table (documented only; ADR-0013 decision 6).** `World::apply`, the second entry point that runs phase 1 without advancing the tick, is built in Phase 3 with combat. The table it will use, from original play [High, 2026-10-22]: while paused the player can queue actions (`queue: Append`), switch characters (`SetLeader`) and remove queued commands (`CancelAction`, `ClearActions`). `Steer`, `MoveIntent`, `Wait` and `queue: Replace` forms that start an action at once are refused with `NotWhilePaused`, atomically; that part is the conservative reading and is still open. **Superseded (ADR-0013 amendment 2):** the `Replace` form of `Interact`, `Attack`, `UseItem`, `CastPower`, `Security` and `Bash` is also admitted while paused, with the effect the same command has on the first unpaused tick (a committed round is deferred to its end); `Steer`, `MoveIntent` and `Wait` stay refused.

### Evidence behind this section, and what stays open

The answers of 2026-10-22 are evidence from play of the original (method not stated, confidence as given). They are not observations by a test in the repository, they rank above a reference-engine report, and each rule that depends on one is pinned by a test.

| Id | Status | What it decides here | Interim rule and its test |
|---|---|---|---|
| paused play | answered (High) | the paused table above (documented only) | the table above; part still open |
| started attack and cast | attack answered (Medium): a started melee attack finishes and deals its damage before the leader moves; cast partial (Low): a started cast is assumed to behave the same. Decision: both are committed | `Action::is_committed` and `steer_cancels` | every present action kind is not committed, so a steer cancels every present kind; attack and power kinds do not exist yet; when they are built they are committed. Tests `no_present_action_kind_is_committed` and `steer_cancels_queued_actions_that_have_not_started` (they assert nothing about a started attack or cast). Built by the combat ADR |
| lock scope | partial (Medium): movement and interaction lock independently, depending on the script and on installed mods; the scope per lock source is unknown | the `NoClicks` scope row | `NO_CLICKS_SCOPE` = `{Movement, Interaction}` (conservative). Test `no_clicks_scope_is_pinned_to_movement_and_interaction`; a probe result changes one table row and that test |
| target cycling | partial (Medium): Q/E cycles several kinds of object, and only visible ones; the visibility test, order and range are unknown | line of sight, order and range of target cycling (ADR-0016) | not built; the core will list by actor distance and flag line of sight, the frontend narrows and may reorder |

The answered probes that decide the movement rules are recorded in `specs/movement.md`.

## 8. World actions

The core binds 65 routines of its own by name and signature against the profile's registry (ADR-0009) and, besides them, every world-free handler of `cotoroid-ncs` (154 handlers, 147 of them serve a routine the core does not implement; section 8a). `ScriptEngine` refuses to build if a core handler has no routine or a mismatched signature, or if a world-free handler has a mismatched signature. Groups:

* **Objects:** `GetObjectByTag(tag, n)` (n-th match in handle order; then the items with the tag, the party's first, ADR-0025 am. 22), `GetWaypointByTag`, `GetNearestObjectByTag(tag, o, n)` (3D distance in mm, then handle; the origin excluded), `GetFirstPC`, `GetIsPC`, `GetIsObjectValid`, `GetTag`, `GetArea`, `GetModule`, `GetEnteringObject`, `GetExitingObject`, `IsObjectPartyMember`, `GetPartyMemberByIndex` (the player is the only party member so far).
* **Locals and globals:** section 10.
* **Positions:** `GetPosition`, `GetLocation`, `GetFacing`, `SetFacing`, `SetFacingPoint`, `GetDistanceToObject[2D]`, `GetDistanceBetween[2D]`, `Location`, `GetPositionFromLocation`, `GetFacingFromLocation`, `GetDistanceBetweenLocations[2D]` (the mm distance of `GetDistanceBetween`; an invalid location is the origin). Positions are integer mm in the world; floats leave the core as `mm / 1000` and enter through `quantise_mm` (ADR-0006). Script facings are degrees counter-clockwise from +X ("0 = East"); the core facing is 65,536 units per turn with 0 along +Y: `facing = round_half_even((deg − 90) × 65536 / 360) mod 65536`.
* **Commands:** `AssignCommand`, `DelayCommand`, `ActionDoCommand`, `ClearAllActions`, `ActionWait`, `ActionMoveToObject`, `ActionMoveToLocation`, `ActionJumpToLocation`, `ActionJumpToObject`, `JumpToLocation`, `JumpToObject`, `SetCommandable`, `GetCommandable`, `ActionPlayAnimation`, `PlayAnimation` (section 7).
* **Events:** `SignalEvent`, `EventUserDefined`, `GetUserDefinedEventNumber`.
* **Other:** `DestroyObject`, `GetIsEncounterCreature`, `Set/GetMinOneHP`, `Set/GetPlotFlag`, `Set/GetLocked`, `PrintString` and `AurPostString` (to the world's log sink, never to the event stream).

`location` and `event` values are interned per world: equal values share a handle, handle 0 is the empty value, and tables only grow, so a handle stays valid for the life of the world (and of a save, section 11).

**Fallback.** Any routine that neither the core nor the world-free set implements returns its type's default (as `StubHost`), is counted per routine name, and emits `ScriptActionUnimplemented`. Strict mode aborts the script at that call instead (`unbound_action`). Nothing is faked: a fallback default is visible in the counters and the event stream.

## 8a. World-free routines in the core's host

The handlers of `cotoroid-ncs::actions` (`specs/engine-actions.md`) answer the routines the core does not implement itself: `GetStringLength`, `IntToString`, `Random`, the maths, vectors, conversions and the constructors of effects, events and talents. The core's handler wins when a name is in both sets (`PrintString`, `Location`, `GetPositionFromLocation`, `GetFacingFromLocation`, `GetDistanceBetweenLocations[2D]`, `EventUserDefined`). Their environment is the world's (ADR-0012 amendment 1, A2):

* `Random`, `dN` and `GetCreatureTalentRandom` draw from a ChaCha8 stream of the world's key named by the module, the running script's object, the script and, in combat, the object's opponent (ADR-0051); the same seed and the same calls give the same numbers, one script's draws move no other's, and no combat die or movement stream is touched.
* the logging routines append to the bounded script log (`log_dropped` counts the rest);
* `effect`, `event` (other than user-defined) and `talent` values are records in a store whose handles start at 2^32 + 1, separate from the dense handles of the core's `location` and `event` tables.

A world-free call is an implemented call (`implemented_calls`) and also counts in `world_free_calls`.

## 9. Budgets

| Budget | Default | On exhaustion |
|---|---|---|
| Instructions per run | 131,071 (the original's cap; ADR-0012 amendment 43) | the run ends `BudgetExhausted` (`ScriptRan` reports it); host effects already applied stay |
| Instructions per tick (all runs) | 2,000,000 | checked before each job after the first: the rest of the due jobs stay queued for the next tick and `ScriptBudgetHit { deferred }` is emitted; `ActionDoCommand` actions wait; a nested run is refused (`ContinuationDropped { TickBudget }`) |
| Nesting (synchronous runs) | 8 | the nested run is refused (`ContinuationDropped { NestingLimit }`) |
| Zero-delay hops in one tick (`MAX_ZERO_DELAY_HOPS`) | 8 | the job is queued due the next tick, in submission order, and counts 0 there (nothing is dropped); the first one of each script is written to the log, all counted in `zero_delay_put_off` (ADR-0012 amendment 44) |

A job queued for the tick being run by a run of its script phase counts one hop more than that run; work queued before the phase and heartbeats count 0, a nested run (`SignalEvent`, `ExecuteScript`) counts as its caller, and the count lives only inside the phase, so a save never holds it. At least one job runs per tick, so the queue always makes progress. The refusal of nested runs over the tick budget bounds the work of event scripts that signal events to objects whose scripts signal again (without it the fan-out is exponential in the nesting depth).

## 10. Locals and globals

* **Local booleans:** indices 0..=95 per object. The K1 declaration says 0..63, but every `SWVarTable` in the original saves seen holds three 32-bit words, word 2 is set in many, and content uses index 71. Out-of-range indices are ignored and counted.
* **Local numbers:** indices 0..=7, signed bytes (the saves hold 8 bytes; the declaration names index 0 only, and content uses 1 and 2, counted). Values outside −128..=127 are stored wrapped and counted.
* **Globals:** declared by `globalcat.2da` (`Number`, `Boolean`, `String`; names compared in lowercase). Numbers are signed bytes ("−128 to +127" in the declaration), wrapped and counted. Access to a name not declared for that type reads the default, ignores the write, and is counted per name.
* **Global locations** (ADR-0012 amendment 9): `SetGlobalLocation` stores a location under the lower-cased name, `GetGlobalLocation` gives it back (the empty location if none); the empty location is not stored; no catalogue check; saved with the globals only when something was stored.
* Initial locals come from the template's or GIT instance's `SWVarTable` when present.

## 11. Saves (contract; implemented with the Cotoroid save schema)

A Cotoroid save of a scripted world stores, besides the world: the engine-action registry fingerprint (ADR-0009 decision 4); the `seq` counter; the queue as `(due, seq, job)` with absolute ticks; every object's `ObjState` including its action queue; the globals; and the `location` and `event` intern tables. Continuations are stored as ADR-0011's `Continuation` (program name and digest, resume offset, cells). Object handles inside cells are stored as encoded (`objects.rs`), which is valid because entity handles are saved unchanged. Protocol v5 adds to that contract (ADR-0013 to ADR-0015): the `ControlState` (section 7a), each entity's `Locomotion::Path` with its cause, the `ActionId` counter, and each queued action's id and `started` flag. A `Steer` is not saved; on load every actor is `Idle`. Command ids and the command log belong to the replay log, not to the save. The save writer does not exist yet; the schema change is an ADR when it lands. Loading refuses every continuation when the registry fingerprint differs, and drops a continuation (`ProgramMissing`) whose program digest differs. All of `Job`, `Action`, `ObjState`, `Globals` and `LocationValue` are serde types now; the save schema change itself is an ADR when the save writer lands (AGENTS.md rule 9).

## 12. Module transitions

Built (ADR-0023, `specs/transitions.md`). The module left is kept whole with its queue and action queues, and resumes (its queue shifted by the time away) only when the module is restored; nothing of it runs in the new module. The player's action queue is cleared on a transition. The tick gains a seventh and last phase, transition, after the dialogue phase of section 3. The first version of this section (the queue discarded, continuations dropped with `CallerGone`) is superseded. **ADR-0023 amendment 12 (2026-12-08, provisional):** the `DelayCommand` and `AssignCommand` continuations still pending in a module when it is left are dropped; hooks, heartbeats and its other timed work are kept and resume as before. **Superseded by ADR-0023 amendment 13:** a module `modulesave.2da` never keeps is dropped on leaving with its queue; a kept module's script work (`DelayCommand`, `AssignCommand`, signalled events, timed destroys) keeps its deadline on the run's clock, so work that fell due while away runs on the first pass back; module and area heartbeats restart a full cycle on return; other timed work still shifts by the time away. **ADR-0023 amendment 14:** creature heartbeats restart a fresh cycle on return too (no replay), and a kept module's timed effects keep their deadline on the run's clock (one that ran out while away ends on the first pass back); an `ActionWait` in progress and the engine's other timers still resume with the delay they had left. **ADR-0023 amendment 19:** when a transition is pending, the transition phase first runs the work already due at the tick, so work queued with no delay after the script phase runs before the module is left; work due later stays with the kept module.

## 13. Content evidence (counts only)

The first module, both profiles, `module run --ticks 3600` and `--ticks 36000`: every named script loads; no script aborts. With the first host alone one run per load hit the per-run budget (a heartbeat looping on `GetStringLength`, 0 on the fallback) and the ambient welding objects re-ran their script every tick (an animation action that took no time). With the world-free routines answered by the core and animations that take time (measured on the same module): no run hits the budget, the longest run is 1,730 instructions, the busiest tick 20,711, and script runs fall from 14,903 to 345 in 3,600 ticks and from 148,607 to 2,997 in 36,000 (K1CP).

## 14. `ExecuteScript`, `GetRunScriptVar` and steering with dialogue replies (ADR-0012 amendment 4)

**References.** The `nwscript.nss` comments; reone `ExecuteScript` (`scriptRunner().run(script, target, invalid, invalid, scriptVar)`) and `GetRunScriptVar` (`ctx.execution.scriptVar`, default -1); xoreos truncates the script name to 16 characters in `ExecuteScript`; KotOR.js loads the script by name and runs it with the target as caller. None of them bounds the nesting.

**Rules (the code is `crates/cotoroid-core/src/script/execute.rs`).**

| Question | Rule | Evidence |
|---|---|---|
| When does it run? | At the call, nested in the caller; the caller resumes after it, whatever the outcome | `nwscript.nss` (the call returns to the calling script afterwards) |
| `OBJECT_SELF` | The target (module, area or entity) | `nwscript.nss` |
| Invalid or gone target | Nothing happens; counted (`execute.invalid_target`) | choice |
| Name | Trimmed, lowercase, at most 16 characters | xoreos (length), resref rules |
| Script not loaded | Nothing happens; counted by name (`execute.missing`); strict mode does not abort | `nwscript.nss` (a name that is not a compiled script does nothing) |
| Which scripts are loaded | Hook scripts, conversation scripts and, to a fixpoint, every script that a loaded script names as a string constant in an `ExecuteScript` call (the `CONSTS` before the `ACTION`); computed names are not found | choice (programs are immutable after the load) |
| Event values (`GetUserDefinedEventNumber`, `GetEnteringObject`, `GetExitingObject`, `GetLastSpeaker`) | Inherited from the caller | choice (reone: empty) |
| `GetRunScriptVar` | The call's `nScriptVar` (-1 if absent or if the run was not started by `ExecuteScript`); per run; a continuation keeps the variable of the run that made it | `nwscript.nss`, reone, ADR-0011 decision 8 |
| Nesting | 8 runs in a chain, outermost included, shared with `SignalEvent`; and the per-tick budget. Beyond: refused (`ContinuationDropped { NestingLimit } or { TickBudget }`), counted, caller resumes | choice |
| Source in `ScriptRan` | `Assign` (no protocol change) | choice |
| `GetListenPatternNumber` | The pattern number of the shout that fired the dialogue hook, else -1 (ADR-0022 decision 18) | `nwscript.nss` (-1 when no string matched) |

**Counters** (`ScriptStats::execute`, printed by `module run`): calls, started, invalid target, missing (by name), refused, failed (nested runs that aborted or ran out of instructions), by depth, `GetRunScriptVar` reads, `GetListenPatternNumber` reads. The load report counts `ExecuteScript` sites, constant sites, distinct names, scripts newly loaded, missing and unreadable names.

**Steering with dialogue replies.** `module run --steer-follow T:x,y --dialogue-choose ...` runs the follower live beside the reply driver (`run_with_dialogue_driven`). Per tick: the script's commands up to its first `Interact`, the follower's `Steer`, the script's `Interact`s, then the reply. The follower sends nothing while a movement lock or a conversation holds control and sends the held heading again once the leader is free; an explicit `--steer` inside a conversation is rejected `WrongContext` (ADR-0014). The result is the run of the numbered plain command list built from the live run, so the printed `--steer` and `--reply` words reproduce its hash. What the original does with a held key around a conversation is not known.


## 15. Objects made at run time (ADR-0012 amendment 5)

**References.** The `nwscript.nss` comment of `CreateObject` (it creates an object of the given type at a location, and notes that waypoints can now also be created; the template is then the tag: true only where no `.utw` of that name exists, ADR-0012 amendment 37); reone `Area::createObject` (items, creatures, placeables; the creature gets its position and facing, the area adds it, then `runSpawnScript`); KotOR.js `CreateObject` (creature and placeable from `utc`/`utp`, the position and facing from the location, `onSpawn` once the model has loaded). Neither reference makes a waypoint, a store or an item with a place.

**Code.** `crates/cotoroid-core/src/spawn.rs` (the world side: `World::create_object`, `restore_created`, the catalog, the counters), `script/spawn_scan.rs` (finding the templates), `module/spawn_catalog.rs` (preparing them at load), `script/object_routines.rs` (the routine), `script/install.rs` (`seed_state`, the fixpoint), `module.rs` (`blueprint_of`, `plot_table`).

| Question | Rule | Evidence |
|---|---|---|
| Which types | Creature, placeable, waypoint. Item: `OBJECT_INVALID` (no item on the ground, ADR-0025); store: `OBJECT_INVALID` (not built); other types: `OBJECT_INVALID` | `nwscript.nss`, choice |
| A waypoint | The template argument is the tag; no template; facing and position from the location | `nwscript.nss` |
| Which templates | The constants of the loaded programs (see below), prepared at load; anything else is refused and counted by name | choice (programs are immutable) |
| The path | The steps of a GIT placement, with the same functions, in the same order; the position is put on the walkmesh for a creature | ADR-0012 amendment 5 A1 |
| The handle | The next index; never reused; created in script order, so deterministic | decisions 3 and 6 |
| `OnSpawn` | Queued due now: runs in the same script phase, after the creating script returns | reone (inside `createObject`), KotOR.js |
| First heartbeat | 360 ticks after the creation | decision 4 |
| Perception, faction, fight | As any creature: a perceiver with the ranges of its template, the sheet's faction, queues and AI scripts | ADR-0024, ADR-0022 |
| `bUseAppearAnimation` | Counted, ignored | choice |
| Blocking | A created placeable has no footprint (the index is built at load); counted | choice |
| Limit | 2,048 created objects per world; beyond, refused and counted | choice |
| Event | `CoreEvent::ObjectCreated { tick, descriptor, creator }` (v11) | ADR-0012 amendment 5 |

**Finding the templates.** At install the loaded programs are scanned for `CreateObject` sites. A site whose last two pushed instructions before the `ACTION` are `ConstS` (the template) and `ConstI` (the type) names a template of that type (the arguments are pushed last first). A program with a site that is not of that shape has its other string constants probed: a constant that is a valid resref and that the stack holds as a creature or placeable template is taken. A constant that is not a template and does not end in a digit is also probed with each digit `0`..`9` appended (a name built as `"prefix" + IntToString(n)`; at most 16 characters); the hits are counted as `prefix_hits` (2026-11-15). The program's constants are also joined around one another: a constant ending in `_` (a prefix) and/or one starting with `_` (a suffix) around any other constant, at most 16 characters (a name built as `"prefix_" + name + "_suffix"`); the hits are counted as `affix_hits` (2026-12-07). The hook scripts of the templates found, and the conversations they name, are loaded; the programs they bring are scanned in turn. The load report (`ScriptLoadReport::spawn`) has the site counts and the template and probe counts.

**Saved state.** `CreatedRecord { id, kind, template, position, facing, tick }` for each created object (serde); `World::restore_created` makes them again at their handles on a freshly loaded module, in handle order, skipping handles that are taken. The restored object announces nothing and queues no jobs: the save carries the queue.

## 16. Shapes and persistent objects (ADR-0012 amendment 5)

**References.** The `nwscript.nss` comments of routines 128 and 129 (the shape constants, `fSize`, `lTarget`, `bLineOfSight`, `nObjectFilter`, `vOrigin`); reone throws "not implemented" for both; KotOR.js `ModuleObjectManager.GetObjectsInShape` tests every shape as a sphere (`distanceTo < size`, 3D) over the kinds the filter selects, with a per-script index per shape number. KotOR.js's `GetFirstInPersistentObject` returns the first of a trigger's `objectsInside`.

**Code.** `script/shape_routines.rs`; the cursor is `Frame::iterators` (`script/state.rs`).

| `nShape` | `fSize` is | A point is in it when |
|---|---|---|
| `SHAPE_SPHERE` | the radius | `distance(point, lTarget) <= fSize`, three dimensions |
| `SHAPE_CUBE` | half a side | `|dx|, |dy|, |dz| <= fSize` from `lTarget` |
| `SHAPE_SPELLCYLINDER` | the radius | on the ground plane, the projection on the axis `vOrigin`..`lTarget` lies within the segment and the distance to the axis is at most `fSize` |
| `SHAPE_CONE`, `SHAPE_SPELLCONE` | the widest radius | the same projection, and the distance to the axis is at most `t * fSize`, `t` being the fraction along the axis |

A cylinder or cone whose `vOrigin` is the zero vector (the default, which the shipped spell scripts leave in place) starts at the caller's position (`OBJECT_SELF`, the position the `nwscript.nss` comment says the origin normally is); with no creature or object entity as caller the zero vector stays. A zero-length axis makes a cylinder or cone the disc of radius `fSize` around `lTarget`. A negative size contains nothing. Arithmetic is exact integers (`i128`); a product that overflows never panics (a side too large to write down is larger than the other).

| Question | Rule | Evidence |
|---|---|---|
| Order | Nearest to `lTarget` first (squared millimetres), ties by handle | choice |
| Kinds | Bit of `OBJECT_TYPE_*`: creature and player 1, trigger 4, door 8, waypoint 32, placeable 64, store 128, encounter 256, sound 512; cameras and the synthetic entity: none | `nwscript.nss` |
| Dead creatures | Left out: a body is in no shape, so an area power strikes no corpse (decision 2026-12-03; the original removes a body about 3 s after death, Cotoroid keeps it 60 s, ADR-0025 amendment 20) | decision |
| The caller | Included | choice |
| Line of sight | From the centre to the entity, eye to eye (ADR-0024 `line_of_sight_between`); a world with no sight index lets everything through | choice |
| Iteration | A snapshot taken at `GetFirst...`; the cursor lives in the run's frame; `GetNext...` with no `GetFirst...` in the run: `OBJECT_INVALID`, counted | KotOR.js (per-script index) |
| Saved | Nothing: a save is taken between ticks, when no run is in progress | decision 10 |
| Persistent object | The occupants of a trigger or encounter polygon (creatures and the player), in handle order, filtered by the type bits; both zones read the same list; other objects: `OBJECT_INVALID`, counted | KotOR.js |
| Area walk (`GetFirstObjectInArea`/`GetNextObjectInArea`, ADR-0012 amendment 7) | The living entities of the filtered kinds (a dead creature is left out: ADR-0012 amendments 38 and 39; a behaviour description says otherwise and is not adopted) in handle order (the player first), a snapshot with the cursor in the run's frame; `OBJECT_INVALID`, a live entity or the area object name the one area, the module or a destroyed object names none (`OBJECT_INVALID`, counted); `GetNext...` without `GetFirst...`: `OBJECT_INVALID`, counted | KotOR.js groups by kind behind one global index, reone throws; order is a choice |

## 17. Forced moves and moving away (ADR-0012 amendment 5)

**References.** The `nwscript.nss` comments (routine 23 and 383); KotOR.js `ActionMoveAwayFromObject` (the point at the range from the object along the object-to-subject line; ends at once when already that far) and `ActionMoveToPoint` (its parameter 8 is the time to search for a path before jumping to the object, default 30). reone has neither.

**Code.** `script/move_routines.rs` (the routines and the away point), `script/actions.rs` (the steps), `script/state.rs` (`Action::MoveTo { force_ticks_left }`, `Action::MoveAway`).

| Question | Rule | Evidence |
|---|---|---|
| Forced move | A `MoveTo` with `force_ticks_left`; in range ends it; out of time: the subject is placed at the goal (snapped to the walkmesh) and it ends | KotOR.js parameter 8 |
| The time limit | `fTimeout` seconds as ticks (half to even, at least 1); zero, negative or non-finite: 30 s (1,800 ticks) | `nwscript.nss` default |
| A failed plan | The action waits; it plans again every 60 ticks while time remains | choice |
| A path that ended short | Plans again every 60 ticks; a path that ended at its goal is an arrival | ADR-0015 amendment 4 |
| The range | `fRange` as given (KotOR.js raises it to 1.5 m) | choice |
| Cancel | A steer or `ClearAllActions` cancels it like any move | ADR-0015 decision 3 |
| Moving away | At the front of the queue: the point `fMoveAwayRange` from `oFleeFrom` on the ground line from it through the subject; candidates at 4/4, 3/4, 2/4, 1/4 of the range, the first on the walkmesh and further than the subject; then an ordinary move to it | KotOR.js |
| Nothing to do | Already far enough; `oFleeFrom` not an entity; no candidate: the action ends at once, counted | KotOR.js |
| On top of the object | Along the subject's facing | choice |
| `bRun` | False walks, true runs (ADR-0015 amendment 11) | as `ActionMoveToObject` |

## 18. Effects at a place, plot experience, the map and two small routines (ADR-0012 amendment 5)

**Code.** `script/object_routines.rs`; `presentation.rs` (`reveal_map`, `visual_effect_at`).

| Routine | Rule | Evidence |
|---|---|---|
| `ApplyEffectAtLocation` | Each `EffectVisualEffect` leaf (through `EffectLinkEffects` and the sub-type wrappers) is a `PresentationChange::VisualEffectAtLocation` (v11) with the `VFX_*` number, the place, `permanent` (`DURATION_TYPE_PERMANENT`) and the ticks of a temporary one; any other effect does nothing and is counted by constructor | ADR-0029 |
| `GivePlotXP` | `plot.2da` (`xp`, `label`): the first row labelled `sPlotName` (case ignored); `xp * nPercentage / 100`, towards zero, to each active party member through `change_experience`; unknown name, negative percentage or zero result: nothing, counted | `nwscript.nss`, KotOR.js (player only) |
| `RevealMap` | Radius below 0: the whole map; else a disc; `PresentationView::map` (v11) and a `MapReveal` event; 256 reveals kept | `nwscript.nss` |
| `GetSubScreenID` | `SUBSCREEN_ID_NONE` | ADR-0016 |
| `SetIsDestroyable` | Three flags on the calling creature (`ObjState::corpse`); nothing reads them | KotOR.js |
| `GetAttemptedMovementTarget` | The object of the front `MoveTo`, else the last object a `MoveTo` of the caller aimed at, else invalid | `nwscript.nss` |

**Counters.** `ObjectsStats` (`World::objects_stats`, printed by `module run`): creations by kind and template, refusals by reason, effects at a place, plot calls and experience, shape and persistent queries, forced moves (queued, planned, unplannable, timeouts) and away moves, map reveals.

## 19. `ActionRandomWalk` (ADR-0012 amendment 11)

**References.** The `nwscript.nss` comment of routine 20 (a random location near the subject's current one, pathfound to; other commands remove a random walk from the queue); KotOR.js `src/actions/ActionRandomWalk.ts` at `002dfe03b9a59ad2adda6404d9632fc78d5bedff` (the centroid of a random walkable face of the room, a move to it put in front of the queue, the action completes; `Math.random()`); reone `src/libs/game/action/randomwalk.cpp` at `9417f636f2d13c7b2f359308525009f286d765c0` (a stub that completes at once); xoreos lists the routine only. No code is ported.

**Code.** `script/random_walk.rs` (the type, the legs, the step), `script/move_routines.rs` (the routine), `script/actions.rs` (`Step::RandomWalk`), `script/env.rs` (`ScriptEnv::walk_rng`, `WALK_STREAM`), `script/state.rs` (`Action::RandomWalk`).

| Question | Rule | Evidence |
|---|---|---|
| Queued as | `Action::RandomWalk { target, pause_left, legs }` on the caller's queue; refused when the caller is not commandable; ignored (counted) when the last queued action already is a random walk | choice |
| A leg | **Since 2026-11-07 (ADR-0012 amendment 16):** two draws give integer-metre offsets of -7 to +7 on each ground axis **from the home point** (`RandomWalk.home`, set where the walk was issued; set at the first step for a walk saved without one), snapped to the walkmesh and planned; a failing leg takes three quarters of the offsets, up to 20 tries, then the creature pauses and retries; walked as a `MoveTo` path (cause `Action`). Replaces up to 8 candidates at 1.5 to 6 m from where the creature stood, with a 15 m path cap | a behaviour description |
| The first leg | Starts in the tick the action reaches the front | choice |
| Between legs | **Since 2026-12-24 (ADR-0012 amendment 47):** a pause of 3 s (180 ticks), then the next draw (always, since nothing can be queued behind the walk). No reachable point: the same pause, then a new draw. Replaces a pause of 1 to 4 s | original saves |
| With an action behind it | **Since 2026-11-07:** the walk never ends by itself; every step truncates the queue to the walk, so what was queued behind it is discarded and never runs (kinds counted in `random_walk_behind`). `random_walk_yielded` counts death only. Replaces "one leg, then the next action runs" | a behaviour description |
| Cleared | `ClearAllActions`, a steer or a `Replace` command removes it; a creature stops where it stands | ADR-0015 decision 3 |
| Death | The walk is removed | choice |
| Conversation | While a conversation that is not a bark names the creature (owner, listener or speaker) the walk holds: no draw, a leg under way stops, the action stays | choice |
| Gait | A **walk** at the creature's walk rate (ADR-0015 amendment 12; was a run) | a behaviour description |
| Random | One stream per walker under the world's key (ADR-0051), first made as stream 4 of the world's generator, made on the first draw from the key of the script stream; saved as its position; apart from movement (0), scripts (1), combat dice (2) and attack variants (3) | ADR-0012 decision on randomness, ADR-0031 amendment 11 |
| `GetCurrentAction` | `ACTION_MOVETOPOINT` | the constants have no random-walk value |
| Playtest query | `ActionKind::MoveTo`, target the leg's point (`Approaching` on a leg, `Executing` between) | no protocol change |

**Update 2026-11-07.** The rows "A leg", "Between legs", "With an action behind it" and "Gait" above follow a behaviour description (ADR-0012 amendment 16, ADR-0015 amendment 12). Tests added: `an_action_queued_behind_a_walk_is_discarded_and_never_runs`, `a_walk_with_a_command_behind_it_keeps_strolling`, `a_leg_is_walked_not_run`, `the_home_is_where_the_walk_was_issued`, `a_saved_walk_without_a_home_still_loads`. `MIN_LEG_MM`, `MAX_LEG_MM` and `MAX_PATH_MM` are gone; `WALK_HALF_RANGE_MM` is exported.

**Counters.** `ObjectsStats::random_walk_*` (not saved): calls, redundant calls, legs started, ended and arrived, draws with no reachable point, walks ended by an action behind them (by kind), steps held for a conversation. `module run` prints them.

**Tests.** `tests/objects_random_walk.rs`; `tests/cotoroid_saves.rs` `a_random_walk_in_a_leg_and_in_a_pause_resumes_exactly`; `tests/steering.rs` `no_present_action_kind_is_committed`.

## 20. `ActionForceFollowObject` (ADR-0012 amendment 46)

**Code.** `script/follow_object.rs` (the type, the step), `script/move_routines.rs` (the routine), `script/state.rs` (`Action::FollowObject`).

| Question | Rule | Evidence |
|---|---|---|
| Queued as | `Action::FollowObject { target, range_mm, wait }` on the caller's queue; a distance that is negative or not finite is 0; an object that is not in the world queues nothing | choice |
| Stands | within the distance, or between two creatures within their radii and 100 mm | the declaration; the margin is a choice |
| Sets off | at any distance until it has come near; then when the object is 3 m farther off than that (amendment 48) | behaviour description, by our measure |
| Under way | plans again when the object is over 250 mm from the path's goal, at most every 15 ticks | choice |
| No way, or the path was given up | waits 120 ticks and tries again; never a teleport | choice |
| Gait | a run | behaviour description |
| Conversation, or unable to move | the subject stands; the action stays | choice |
| Ends | `ClearAllActions`, a steer or a `Replace` command; the object is gone; the subject dies; a conversation empties a hostile creature's queue (ADR-0018 amendment 46) | the declaration for the first |
| `GetCurrentAction` | `ACTION_FOLLOW` | the constant's name |
| Saved | with the queue | ADR-0055 amendment 9 |

**Tests.** `tests/k2_screen_routines.rs`; the schema-2 fixtures of `tests/save_schema.rs`.
