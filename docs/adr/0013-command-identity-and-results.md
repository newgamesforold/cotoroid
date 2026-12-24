# ADR 0013: Semantic commands, command identity and results (protocol v5)

- **Title:** Every command has an issuer-chosen identity and exactly one result; rejected commands change nothing; commands can be applied without advancing time
- **Status:** Accepted (2026-10-22). Decisions 1 to 5 and 7 to 10 are built (see Amendment 1). Amended 2026-10-22 by ADR-0020 (protocol v7): `Interact` is the first command that queues an action (its result carries the `ActionId`), and its row of the paused-command table (decision 6) is built with the table itself, `CoreCommand::admissible_while_paused` in `cotoroid-protocol`; `World::apply` still arrives in Phase 3. Open decisions keep their provisional defaults. Amended 2026-10-23 by ADR-0022 (protocol v8): `World::apply` and `RejectReason::NotWhilePaused` are built (decision 6, pinned by `paused_apply_then_step_equals_one_step`); `Attack` is the second queued command and its paused-table row is `Append` admissible, `Replace` not. Amended 2026-10-23 by ADR-0025 amendment 1 (protocol v9): `TakeItem`, `TakeAll`, `Equip` and `Unequip` act at once, are in class `Interaction` and are all admissible through `apply` (the paused table, decision 6). Amended 2026-10-26 by ADR-0037 (protocol v19): `Buy`, `Sell` and `CloseStore` are admissible while paused. Amended 2026-10-28 by amendment 2 (protocol stays v25): the `Replace` forms of the queueing commands are admissible while paused.
- **Date:** 2026-10-22
- **Amends (accepted with this ADR; the amendment text is written in those ADRs):** ADR-0001 decisions 2 and 5 (the `step` signature; a second entry point that applies commands without advancing time), ADR-0010 section 3 (`CommandRejected` is replaced), ADR-0012 section 3 (phase 1 emits results). Builds on ADR-0006 (no floats in commands).

## Context

The protocol has two commands, `MoveIntent { entity, target }` and `Wait` (`crates/cotoroid-protocol/src/lib.rs`). A rejected command produces `CommandRejected { tick, command, reason }`, which carries a copy of the command; an accepted one produces nothing that names it, except the `PathPlanned` event of a `MoveIntent` on a walkmesh world. A frontend matches a rejection to its request by comparing commands, which is ambiguous when two equal commands share a tick, and it has no way to learn that a command was accepted.

Phase 2 and 3 add many commands: dialogue replies, using and attacking objects, Force powers, items, equipping, party leader and solo mode, cancelling queued actions. Both the original-style interface and a later modern interface (hotbars, a contextual interact key, gamepad) will issue them, and so will the playtest bot (PLAN §6). Each needs an acknowledgement for feedback ("responsiveness comes from feedback, not from changing rules"), and each frontend must be able to tie the result to the button that caused it. Retrofitting this after the commands exist means touching every handler, every frontend and every recorded replay.

The current code also breaks the contract the protocol documents. `RejectReason` says "state is unchanged when a command is rejected", but `World::apply_move` (`crates/cotoroid-core/src/world.rs`) clears the entity's action queue **before** `start_move` decides whether the move is legal. A `MoveIntent` that is rejected as `TargetOffMesh`, `Unreachable` or `NotMovable` (a door, for example) has already emptied the queue.

Tactical pause (Phase 3) needs commands to be accepted, validated and shown (queue slots, rejections) while game time does not pass. ADR-0001 has only `step`, which always advances one tick.

## Decision

1. **Envelope.** `World::step` takes `&[Command]`, where `Command { id: CommandId, body: CoreCommand }` and `CommandId(u64)`. The issuer chooses the id. The core never reads it except to echo it, so it cannot change any outcome. Issuers are expected to use a counter that increases within a session; the core does not enforce uniqueness. Replay logs keep ids.

2. **Exactly one result per command.** Phase 1 of the tick emits one `CoreEvent::CommandResult { tick, id, outcome }` for each command, in submission order, before any consequence event of that command (such as `PathPlanned`). `CommandOutcome` is `Accepted`, `Rejected(RejectReason)` or `Superseded` (decision 5). `Accepted` may carry what the command created, for example the `ActionId` of a queued action (ADR-0015). `CommandRejected` is removed; `RejectReason` stays and grows.

3. **Rejection is atomic.** A rejected command changes no simulation state: no queue, locomotion, flag, counter that reaches the hash, or RNG draw. Every validation happens before the first mutation. A test applies every reject reason to a world and compares the state before and after (snapshot, every object's script state and the locomotion state).

4. **Commands are semantic.** A command names who acts (an `EntityId`), on what (an `EntityId`, or a `Position` the frontend picked from content geometry), and the player's choices (which talent, which reply, append or replace the queue). It never carries a presentation fact: no camera position or orientation, screen coordinate, UI slot index, binding name or device. Legality, range, line of sight, cost, path and timing are decided by the core, from the actor, every time the command arrives. A target point the frontend picked is a request, validated like any other.

5. **Supersession.** For a command that sets persistent state (the first is `Steer`, ADR-0015), several commands for the same key in one batch are allowed: the last one applies, the earlier ones get `Superseded` and change nothing.

6. **Applying without time.** `World::apply(&[Command]) -> (Vec<CoreEvent>, WorldSnapshot)` runs phase 1 only, at the current tick, and does not advance the tick. Property, pinned by a test: for command lists `a` and `b`, where every command of `a` is admissible while paused (the table below), `apply(a)` followed by `step(b)` leaves the same simulation state as `step(a ++ b)`. Only the tick stamps of `a`'s results differ. A frontend implements tactical pause by calling `apply` instead of `step` while paused, so queued actions, rejections and queue slots appear at once and no game time passes. Pause is not core state. The `PauseGame` routine (2 K1CP call sites) becomes an event asking the frontend to pause, and auto-pause conditions (combat round end, enemy sighted, and so on) become events. The frontend decides from the player's settings, and its decision appears in the replay log as the choice between `apply` and `step`. This decision is taken now and built with combat (Phase 3).

   **Paused command table.** While the original is paused the player can queue actions, switch characters and remove queued commands [original play, High]. What the original does for a new action given while paused stays provisional. So `apply` admits exactly these commands, and the table is one static function in `cotoroid-protocol` that frontends, the bot and the core all use:

   - **Admissible through `apply`:** queueing a new action with `queue: Append` (`Interact`, `Attack`, `UseTalent`, item use, as they are added); `SetLeader` (the character switch); `CancelAction` and `ClearActions` (removing queued commands).
   - **Not admissible:** `Steer` and `MoveIntent` (no movement is ordered while time is stopped; nothing reported says the original allows it, and there is no floor click to order, decision 10); `queue: Replace` forms that would start an action at once; `Wait`.

   `apply` refuses a command outside the table with `RejectReason::NotWhilePaused`, atomically (decision 3). The reason and the table arrive with `apply` in Phase 3; the first build has neither. Each future command declares its row in the table in the same change that adds it (decision 8). Whether a `Replace` command should be admissible is not reported; the conservative reading above excludes it, and the table is the single place to change it.

7. **Replay log.** A recorded run is a header (ADR-0017) and a list of entries `(tick, kind: Step | Apply, commands)`. Replaying the entries reproduces the events and the final snapshot. The Godot stepper records the command log in every run, not only in `record` mode, so any interactive session can be replayed.

8. **Growth rule for commands.** A new `CoreCommand` variant lands with its reject reasons, its result, and a headless test that issues it through two different input adapters (the original-style one and a second scheme) and checks that they produce the same command and result. A command that only one interface can express needs a written reason in its ADR. Candidates for Phase 2/3, not decided here: `Interact`, `Attack`, `UseTalent { talent, target, queue }`, `CancelAction { action }`, `ClearActions { actor }`, `SetLeader`, `SetSoloMode`, `SelectReply`, `Equip`.

9. **Protocol v5.** The envelope, `CommandResult` and the removal of `CommandRejected` change the wire shape, so `PROTOCOL_VERSION` becomes 5 and every recorded hash changes.

10. **`MoveIntent` is not a player gesture.** The original has no click-to-move, and clicking an interactive object makes the leader walk up to it automatically [original play, High]. `MoveIntent { entity, target }` stays in the protocol, with its validation and results, for the playtest bot, tools, tests and scripted moves (PLAN section 6). The original-style input scheme binds no floor click to it. The approach to a clicked object is part of the future `Interact`/`Attack` action (a queued `MoveTo` caused by that action, ADR-0015), not a `MoveIntent`. A frontend may keep a floor click as a debug-only binding, off by default; the core cannot tell and does not care, which is why it is listed here as a frontend rule. Whether a modern preset may offer floor click or map waypoints is ADR-0017 decision 5, not decided here.

## Consequences

- Frontends and the bot get one acknowledgement per command and correlate it without comparing commands. Feedback such as button flashes, queue slots, "out of range" or "not now" comes from the result, so neither interface has to guess.
- The reject-atomicity bug in `apply_move` is fixed, and a test keeps it fixed.
- Pause needs no second clock and no change to the scheduler's time base (ADR-0012 section 1): game time is the tick, and a paused frontend simply does not step.
- One more event per command. Commands are rare compared with script events (a module run has thousands of `ScriptRan` events per minute), so the volume is negligible.
- Replay files grow by one integer per command.
- A paused frontend can show what the original lets the player do while paused (queued actions, a leader switch, removed commands), and the same table tells the bot what it may send during a pause.
- `MoveIntent` remains in the protocol although no player gesture of the original produces it, so it needs its own test coverage and a clear label in the docs, not a player-facing binding.- `step`'s signature changes; every caller (CLI, Godot stepper, tests, `run_scheduled`) changes once.

## Alternatives considered

- **Correlate by `(tick, index in batch)`.** No signature change, but it is ambiguous once `apply` can run several batches in one tick, and when the stepper merges commands from several frames into one tick. Rejected.
- **Core-assigned sequence numbers returned from `step`.** Works, but the issuer only learns its id after submission, which complicates UI state for commands queued in the same frame. Rejected in favour of issuer-chosen ids.
- **Acknowledge only rejections (today).** Leaves accepted commands invisible. Rejected.
- **Pause as core state with a separate game clock.** It would need two tick counters, a changed time base for `DelayCommand` and saves, and auto-pause settings inside the core. Rejected: `apply` gives the same behaviour with no new clock.
- **Pause by not stepping and buffering commands in the frontend.** Commands issued while paused would get no result until unpause, so the queue UI could not show them. Rejected.
- **`apply` accepts every command kind.** Rejected: it would let a frontend order movement while time is stopped, which nothing reported allows, and the equivalence property would then have to cover commands whose pausing makes no sense.

## Amendment 1 (2026-10-22): as built

Decisions 1 to 5 and 7 to 10 are implemented (`crates/cotoroid-protocol`, `World::step` in `crates/cotoroid-core/src/world.rs`; tests in `crates/cotoroid-core/tests/commands_results.rs`). Where the code is more precise than the text above:

- **Decision 2, ordering.** Phase 1 releases expired locks, validates **every** command of the batch without mutating anything, emits all of the batch's `CommandResult`s in submission order, and only then applies the accepted commands in order. So every result of a batch precedes every consequence event of the batch, which is stronger than "before any consequence event of that command". Validating all first gives the same outcomes as validating each just before it is applied, because phase 1 changes nothing that validation reads (positions, the party, locks, commandable flags).
- **Decision 5, supersession.** Only an *accepted* `Steer` supersedes: the last accepted `Steer` per actor applies, earlier accepted ones get `Superseded`, and a rejected later `Steer` leaves an earlier accepted one in force (`later_steer_in_a_batch_supersedes`).
- **Decision 7, replay log.** The Godot stepper always records `(tick, commands)` in memory and writes it only on an explicit call. The entry kind (`Step | Apply`) arrives with `apply` (Phase 3) and the header with ADR-0017 decision 3; neither is built.
- **Not reachable yet.** `RejectReason::WrongContext` (the only context, `World`, permits every class) and `UnsupportedCommand` (every command kind is handled) cannot be provoked; `rejected_commands_change_nothing` covers the other eleven reasons and says so.

## Amendment 2 (2026-10-28): `Replace` is admissible while paused

- **Status:** Accepted (2026-10-28: using a medpac from the open inventory, which holds the clock, was refused).
- **Why.** The Godot stepper sends every item use, power, click, Security and Bash with `QueueMode::Replace`, because that is the form of a player's click (ADR-0020). Decision 6 excluded `Replace` ("forms that would start an action at once") for want of a report from the original, so with the inventory open, which holds the clock, every one of them came back `NotWhilePaused`. What `Replace` does is the same in `apply` and in `step`: phase 1 clears the actor's queue by the steer rule (`World::clear_for_player`) and queues the new action; nothing starts in phase 1. The action itself runs in the action phase of the next `step`.
- **Decision 6, paused command table, as amended.** `apply` admits the queueing commands with **either** queue mode: `Interact`, `Attack`, `UseItem`, `CastPower`, `Security` and `Bash`. A `Replace` has exactly the effect it has on the first unpaused tick: a committed round (or cast) at the front of the queue is kept to its end, the old action ends with it (`Cancelled(Replaced)`) and the new one starts after; queued actions that are not committed are cancelled at once; the actor's locomotion stops. `Steer` and `MoveIntent` stay refused: no movement is ordered while time is stopped. `Wait` and the dialogue commands stay refused. Phase 1 runs no scripts, as before: a cancelled action queues its hooks like any other cancellation and they run in the next step.
- **Property kept.** `apply(a)` then `step(b)` equals `step(a ++ b)` for any `a` of the table, now including `Replace` forms (`a_replace_given_while_paused_in_a_round_is_deferred_like_an_unpaused_one`, `an_item_used_while_paused_in_a_round_runs_after_the_round_once_unpaused`).
- **Not changed.** The wire shape (protocol stays v25): `CoreCommand::admissible_while_paused` is logic over the same enum. `CancelAction` and `ClearActions` (not built) keep their rows. The table stays one static function in `cotoroid-protocol`.
- **Provisional.** The original's own behaviour for a new action given while paused is unknown: this is the provisional choice that it takes it and treats it as it treats one when unpaused.
