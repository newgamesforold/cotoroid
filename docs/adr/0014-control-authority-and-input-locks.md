# ADR 0014: Control authority in the core, input focus in the frontend

- **Title:** Which actor the player controls, which commands the player may issue now, and who owns input locks
- **Status:** Accepted (2026-10-22). Built (see Amendment 1). Open decisions keep their provisional defaults; the scope per lock source is open. Amended 2026-10-22 by ADR-0018 (Amendment 2: the `Conversation` context, its row of the context table, `ControlView::camera`). Amended 2026-10-23 by ADR-0022: decision 3 gains step 3b, a dead actor is refused (`ActorDead`) after the leader check (not for a `Steer` with `Stop`); a death touches no lock. Amended 2026-10-23 by ADR-0025 amendment 1: the `Interaction` class also holds the item commands (`TakeItem`, `TakeAll`, `Equip`, `Unequip`). Amended 2026-10-26 by ADR-0037 (protocol v19): the `Interaction` class gains `Buy`, `Sell` and `CloseStore`.
- **Date:** 2026-10-22
- **Amends (accepted with this ADR; the amendment text is written in those ADRs):** ADR-0012 section 5 (the commandable flag becomes one input to a wider validation, and frontend commands other than `MoveIntent` follow the same rule), ADR-0012 section 10 (the save contract adds the control state), ADR-0010 section 3 (the snapshot gains a control view). Builds on ADR-0013 (results and reject reasons).

## Context

Today the only gameplay authority over the player's commands is the per-object `commandable` flag (`ObjState::commandable`, `crates/cotoroid-core/src/script/state.rs`), checked by `World::apply_move`. Otherwise the core accepts a `MoveIntent` for **any** movable entity. The Godot adapter sends commands for whichever entity index it is given (`Stepper::move_to`, `crates/cotoroid-frontend/src/stepper.rs`), and `module.gd` happens to send only the player's index. A frontend bug, or a second frontend, could move an enemy creature, and the core would allow it.

Content takes control from the player in many ways. K1CP call sites, counted by `ncs frequency` on a K1CP install:

| Routine | Call sites |
|---|---|
| `SetCommandable` | 1,004 |
| `NoClicksFor` | 586 |
| `GetPlayerRestrictMode` | 464 |
| `SetPlayerRestrictMode` | 7 |
| `ActionStartConversation` | 1,173 |
| `SetLockOrientationInDialog` | 103 |
| `SetPartyLeader` | 329 |
| `GetSoloMode` | 238 |
| `SetSoloMode` | 11 |
| `ActionFollowLeader` | 226 |
| `PlayPazaak` | 34 |
| `SWMG_*` routines (25 of 97 declared are called) | 280 in total |

The original saves carry the control state: `PARTYTABLE.res` has `PT_CONTROLLED_NP`, `PT_SOLOMODE`, `PT_AISTATE` and `PT_FOLLOWSTATE`. These are read by `crates/cotoroid-save/src/party.rs` and listed in `specs/saves.md` section 4.

The original's own key map defines input contexts. `keymap.2da` (80 rows, provider `patch.erf` on the K1CP profile) has per-row context flags `icpc`, `icminigame`, `icpcgui`, `icdialog`, `icfreelook` and `icmovie` (observed). KotOR.js builds one action table per context from these columns (`src/controls/KeyMapper.ts`, commit `002dfe03`).

Where the references keep this state differs:
- reone uses a `Game::Screen` enum (`include/reone/game/game.h` L78);
- KotOR.js uses `EngineMode` plus `EngineState` (`src/enums/engine/EngineMode.ts`);
- xoreos uses flags on `Module` (`_inDialog`, `module.cpp`).

None of the three enforces `SetCommandable`. Only KotOR.js implements `NoClicksFor`: it sets a GUI click timer, `NWScriptDefK1.ts`, read in `IngameControls.ts`. These are reports of the references, not observations of the original.

**Original play** (the method is not stated): during scripted sequences the player can sometimes still move, and movement and interaction can be locked independently, depending on the script and on installed mods [Medium]. A lock that blocks "every player command" cannot express that, so the lock needs a scope. Which scope each content lock source has is not known and stays open. In the original, clicking an object makes the leader approach it [High], so an interaction command can cause movement, and a lock on interaction is not a lock on a `Steer`.

## Decision

1. **Two layers, never mixed.**
   - **Control authority** is gameplay state in the core. It covers which actor the player controls, which actors the player may command, which kinds of command are allowed now, and why not. It is saved, replayed and visible to the bot.
   - **Input focus** is frontend state. It covers which widget or menu receives device input, pointer capture, camera drag and text entry. The core never sees it. It is never saved and never enters a replay.
   - The frontend computes its **input context** (world, dialogue, minigame, menu, free-look, movie) from the core's control view plus its own focus. A frontend may be stricter than the core (a menu is open, so it sends nothing). It can never be more permissive, because the core validates every command.

2. **Core state.** `World` gains a `ControlState`, which is part of the save:
   - `leader: EntityId` is the actor the player controls directly. There is exactly one.
   - `party: Vec<EntityId>` lists the party members in order, leader included. At module load it is `[player]` until the party system exists.
   - `solo: bool`.
   - `context: PlayContext`, one of:
     - `World`;
     - `Conversation { owner, speaker }`, added by the dialogue runtime;
     - `Minigame { kind }`, added with minigames;
     - `Transition`, added with module transitions.
   - `locks: BTreeMap<LockKind, Lock>`, a **set** of independent locks, each with its source, its release rule and its **scope**, a set of `CommandClass`es it blocks. The first classes are `Movement` (`Steer`, `MoveIntent`) and `Interaction` (`Interact`, `Attack`, `UseTalent`, item use; added with those commands). Classes for party changes (`SetLeader`, `SetSoloMode`), queue management (`CancelAction`, `ClearActions`) and inventory are decided with those commands, and a command with no class is blocked by no lock. The first kinds:
     - `NoClicks { until_tick }` from `NoClicksFor`. Its scope is the **open** part of the lock-scope question. The provisional scope is `{Movement, Interaction}`, the conservative side: a leader who can walk out of a scripted moment is a softlock risk, while a leader who cannot walk for a few seconds is not. The scope is one row of one table, so the answer changes one line and the tests that name this ADR;
     - `RestrictMode` from `SetPlayerRestrictMode`. Its effect is unknown: no reference enforces it. For now it is stored and reported, its scope is empty, and it blocks nothing until evidence decides;
     - later kinds come with their systems, each with its own scope. Locks never share a scope implicitly: a `Movement`-only lock and an `Interaction`-only lock can be held at once and are released separately.

3. **Validation of player commands.** Every command from a frontend is checked in this order. The first failure is the result:
   1. the actor exists (`UnknownEntity`);
   2. the actor is in the party (`NotInParty`);
   3. if the command needs direct control (steering, ADR-0015), the actor is the leader (`NotLeader`);
   4. the actor is commandable, for commands that change its queue or movement (`NotCommandable`, as today);
   5. the current context permits this command kind (`WrongContext`; a table per context, pinned by tests);
   6. no active lock whose scope contains the command's class blocks it (`InputLocked(LockKind)`).

   Scripts are not subject to steps 1-3, 5 and 6. Their actions keep the ADR-0012 rules. Party commands to a non-leader member (for example a queued attack for a companion) are allowed when steps 1, 2 and 4-6 pass.

4. **What a lock blocks.** A lock blocks the player commands whose class is in its scope, until it is released. The scope per lock source is a choice: KotOR.js blocks GUI clicks only; in the original, movement is sometimes locked and sometimes not, and movement and interaction lock independently [Medium]; what each content source does exactly is open. The provisional `NoClicks` scope (`{Movement, Interaction}`) and the empty `RestrictMode` scope are pinned by tests that name this ADR. Acquiring a lock whose scope contains `Movement` stops the leader's steering (ADR-0015) and reports it, so a held key does not keep the leader walking through a scripted moment. Acquiring one that does not leaves the steer running. A lock never cancels queued actions or an approach already under way: only `ClearAllActions`, a steer or an explicit cancel do (ADR-0015).

5. **Release and interruption.** Each lock is released only by its own rule. `NoClicks` expires at its tick; a conversation lock is released when the dialogue ends or is aborted. Releasing one lock never releases another. `ClearAllActions` never touches locks. If a lock's owner is destroyed, the lock is released and the release is counted. `SetCommandable` stays per object, as in ADR-0012.

6. **Module transitions.** `leader`, `party` and `solo` persist across a transition: they are party state, as in `PARTYTABLE`. `NoClicks` and the conversation and minigame contexts end with the old module, consistent with ADR-0012 section 11 (queues are discarded), until evidence from original saves says otherwise. `RestrictMode` is area-scoped (KotOR.js stores it on the area, `ModuleArea.ts` L2198), so it ends too.

7. **Saves and loads.** A Cotoroid save stores `ControlState`, with `NoClicks` as remaining ticks. Loading an original save maps `PT_CONTROLLED_NP` to `leader`, `PT_SOLOMODE` to `solo`, and keeps `PT_AISTATE` and `PT_FOLLOWSTATE` as data until the party AI uses them. Input focus is never saved.

8. **Control view.** Every snapshot carries `ControlView { leader, party, solo, context, locks }`, which lists the active lock kinds and the command classes each blocks, without their internals. A frontend draws "you can't act now" feedback and chooses its input context from it. The bot reads the same view (PLAN §6: no special channel).

9. **Camera ownership.** Later, when content cameras exist, `ControlView` gains `camera: CameraOwner` (`Player`, or `Content` while a dialogue or cutscene camera directive is active). This tells the frontend when to yield its own camera. It is built with the dialogue runtime; nothing about camera placement enters the core.

10. **Selection is not core state.** The portrait a UI highlights, or the companion a modern UI is inspecting, belongs to the frontend. Every command names its actor explicitly. The core's `leader` is the only "selected" actor the rules know about.

## Consequences

- The core, not the frontend, decides whose commands are legal. The "move any creature" hole is closed, and scripted sequences that lock the player hold against any frontend and against the bot.
- `NoClicksFor`, with 586 call sites, becomes a real core behaviour with a visible reason instead of a fallback default.
- The dialogue runtime, party control and minigames each add a context and their command kinds to the context table instead of inventing their own gate.
- A modern UI and the original-style UI read the same `ControlView`, so they agree on when the player can act.
- Movement and interaction are separate in the type and in the tests (the reject reason names the blocking lock, and `ControlView` lists each lock's scope), because they lock independently in the original. A frontend can say "you cannot move" and "you cannot act" separately.
- The scope of `NoClicks` and the meaning of `RestrictMode` are choices that later evidence may overturn. The tests that pin them name this ADR.

## Alternatives considered

- **Locks in the frontend only** (KotOR.js keeps its click timer in the game state of the UI layer). Rejected: replays and the bot would bypass them, and a second frontend would have to reimplement them.
- **A single "input enabled" boolean.** Rejected: overlapping sources (a conversation that calls `NoClicksFor`) would release each other.
- **One lock kind that blocks every command, with no scope** (the first revision). Rejected on evidence that the original can lock movement and interaction independently, and a lock without a scope cannot express it. The provisional full scope for `NoClicks` keeps its conservative behaviour.
- **A lock per input device (mouse, keyboard).** Rejected: commands are semantic and carry no device (ADR-0013 decision 4), so the core could not apply it. The scope is by command class, which a frontend can map to its own devices.
- **A game-mode enum shared by the core and the frontend.** Rejected: it mixes menus, a frontend concern, with gameplay authority, and would force the core to know about UI screens.
- **Leave party validation to later party work.** Rejected for the minimal part (leader and party of one), which is a few lines now. Retrofitting it after commands for attacks, items and powers exist touches each of them.

## Amendment 1 (2026-10-22): as built

Implemented in `crates/cotoroid-core/src/control.rs` and `World::step` (tests in `crates/cotoroid-core/tests/control_locks.rs` and `commands_results.rs`). Where the code is more precise than, or differs from, the text above:

- **Decision 2, `leader`.** `ControlState::leader` and `ControlView::leader` are `Option<EntityId>`: `None` only in a world without entities (`World::new`). Module loading sets a party of one led by the player; the synthetic world's entity leads its own party of one.
- **Decision 2, `NoClicks` timing.** `NoClicksFor(f)` takes `NoClicks` until `now + delay_ticks(f)` (the `DelayCommand` rounding), released in phase 1 of the first tick at or after that tick. A call in tick `n` for `d` ticks therefore appears in the snapshots of ticks `n..n+d-1` and blocks the command batches of ticks `n+1..n+d-1` (the batch of tick `n` was validated before the script ran). A later call extends the lock and never shortens it (`no_clicks_for_extends_and_never_shortens`).
- **Decision 2, `RestrictMode`.** `SetPlayerRestrictMode(n)` stores `n`; the lock is held while `n != 0`, with the empty scope. `GetPlayerRestrictMode(o)` returns the stored value without reading `o` (one player).
- **Decision 3, `Steer` with `Gait::Stop`.** A `Stop` is checked only through step 3 (exists, party, leader): ending one's own steer never adds movement, so neither the commandable flag nor a lock refuses it, and a player made uncommandable while steering can still stop. A `Stop` only ends an active steer; it never stops a path.
- **Decision 4.** A lock produces no event when it is taken or released: it is visible in `ControlView` and counted in `ControlStats`. Taking a lock whose scope contains `Movement` stops the leader's steer with `SteerStopped { reason: InputLocked(kind) }`.
- **Decision 5.** `SetCommandable(FALSE)` on a steering leader does not end the steer (it is not one of the ADR-0015 stop reasons); the steer ends on the listed reasons, of which a script's `ClearAllActions` is the usual one. Recorded as an open risk.
- **Test hooks.** Two `#[doc(hidden)]` world methods exist for tests only: `take_test_lock` (a lock kind with an arbitrary scope, to test independent scopes) and `set_test_party` (a party with a non-leader member, and leader changes, until the party system exists). Content never reaches them.

## Amendment 2 (2026-10-22): conversations (ADR-0018)

Written with ADR-0018.

- **Decision 2.** `PlayContext::Conversation { owner: ScriptObject, speaker: Option<EntityId> }` is set by the dialogue runtime while a conversation other than a bark is in progress. `CommandClass` gains `Dialogue` (`SelectReply`, `SkipNode`, `AbortConversation`).
- **Decision 3, step 5 (the context table).** `World` admits `Movement`, `Interaction` and class-less commands and refuses `Dialogue` (reported as `NoConversation`); `Conversation` admits `Dialogue` and class-less commands and refuses `Movement` and `Interaction` (`WrongContext`). Dialogue commands skip step 4 (they change no queue or movement). Pinned by `context_table_rows_adr_0018` (`crates/cotoroid-core/src/control.rs`) and `the_conversation_context_refuses_a_steer` (`crates/cotoroid-core/tests/dialogue.rs`).
- **Decision 5.** The "conversation lock" is the `Conversation` row of the context table, not a `LockKind`: it ends with the conversation (ended or aborted). Starting a conversation stops the leader's steer (`SteerStopReason::Conversation`), as a `Movement` lock does (decision 4). `NoClicks` keeps its scope; `Dialogue` is in no lock's scope.
- **Decision 9.** `ControlView::camera: CameraOwner` (`Player`, `Content`) is built: `Content` while a conversation other than a bark is in progress. Camera directives are `DialogueCamera` events (ADR-0018 decision 9).

## Amendment 3 (2026-12-12): the restrict mode is the area's

- **Status:** Accepted. Corrects the carried state of ADR-0023 decision 2 (control locks *and restrict mode* travelled with the player). Both games. No protocol or save-schema change.
- **Finding.** KotOR II's asteroid exterior turns the restrict mode on (`SetPlayerRestrictMode(1)`, the space suit) and no script turns it off before a later planet. We carried it from module to module. The content's combat AI script does nothing while `GetPlayerRestrictMode()` is true, so from a later module onward every hostile creature stood still while the party hit it.
- **Evidence.** Original saves hold the mode per area: `RestrictMode` in `AreaProperties` of each saved module's GIT. In original saves of both games it is off in nearly every area record and on in five modules only, all of which turn it on themselves. KotOR.js keeps it on the area too.
- **Rule.** A module entered for the first time starts with the mode off. A kept module returned to has the mode it was left with. The `RestrictMode` lock follows it. An imported original save takes it from the saved GIT.
- **Not changed.** What the mode does to the player (the lock's scope is still empty).
- **Hashes.** Only a run that left a module with the mode on changes. In KotOR I only two modules set it.
- **Tests.** `transitions::the_restrict_mode_stays_with_its_area_adr14`, `save_load::the_saved_areas_restrict_mode_is_read_adr14`.
