# ADR 0016: The UI state surface: snapshot, events and read-only queries

- **Title:** What the core exposes to any interface, through which channel, and what enters the determinism hash
- **Status:** Accepted (2026-10-22). To be built with the dialogue runtime and Phase 3. Open decisions keep their provisional defaults. Amended 2026-10-22 by ADR-0018 (Amendment 1: decisions 4 and 6 as built with the dialogue runtime). Amended 2026-10-22 by ADR-0020 (protocol v7): decision 5, `Query::Affordances { actor }`, is built, with `line_of_sight` and `hostile` reported as `None` until line of sight and factions exist; the eligibility function is the one `Interact` validates with. Amended 2026-10-22 by ADR-0024: `Affordances.line_of_sight` is filled (eye to eye by the core's line of sight, no range limit); `hostile` stays `None` until the combat merge connects it to `hostility`. Amended 2026-10-23 by ADR-0022 (protocol v8): in `Affordances` a living hostile creature's default action is `Attack` and `hostile` is filled for creatures (from a stand-in until it merges); the combat log contract of decision 7 is built (`AttackResolved` with every modifier). Amended 2026-10-23 by ADR-0025 amendment 1: `Query::Inventory` and `Query::Equipment` (protocol v9).
- **Date:** 2026-10-22
- **Amends (accepted with this ADR; the amendment text is written in ADR-0001):** ADR-0001 decision 5 ("the protocol is the only boundary"). Typed, batched, read-only queries become part of the protocol. Builds on ADR-0010 (the `ModuleView` precedent) and ADR-0012 (script events).

## Context

The protocol has two channels today:

- per-tick `WorldSnapshot`s (id, kind, position, facing and target per entity);
- tick-stamped `CoreEvent`s.

It also has one read-only static query, `World::module_view()`, which returns the `ModuleView` (ADR-0010). The determinism hash is SHA-256 over all events of a run plus the **final** snapshot (`crates/cotoroid-core/src/replay.rs`), not over every snapshot.

The next systems all need a lot of UI data:

- the dialogue runtime (Phase 2);
- combat, party, inventory and equipment, and the Cotoroid save (Phase 3);
- any interface: the original-style screens, a modern UI, and the playtest bot, which by PLAN §6 sees only what a frontend sees.

The data they need:

- party portraits with HP and FP;
- target eligibility and the default action on hover;
- the round and queue state with cancellation;
- effects, feats and powers with availability and cost;
- inventory with "if equipped" comparisons;
- the dialogue entry and its available replies;
- the journal;
- a combat log with the real rolls and modifiers.

If an interface computes any of these itself, it re-implements the rules, and two interfaces (or an interface and the bot) will disagree.

The references show where the rules live: in the game objects, not in the GUI.

- reone evaluates reply conditions in `Conversation::loadReplies` (`src/libs/game/gui/conversation.cpp` L218-227, commit `9417f636`). Its equipment screen reads `getDefense`/`getAttackBonus` from the creature (`gui/ingame/equip.cpp` L229, L292).
- KotOR.js filters replies in `DLGObject` (`src/resource/DLGObject.ts` L314-320, commit `002dfe03`).

Dialogue conditionals are scripts (`StartingConditional`). A script can draw random numbers and change state, so evaluating one is never a pure read.

## Decision

1. **Three channels, each with a rule.**

   | Channel | Holds | Hashed | Cost rule |
   |---|---|---|---|
   | Snapshot (per tick) | Small dynamic state a frontend needs every frame: per entity transform, gait (ADR-0015), and later vitals (current and maximum HP and FP), combat flags (in combat, round phase), visible effect icons; the control view (ADR-0014) | The final snapshot of a run | O(1) integers per entity; no strings; nothing static |
   | Events | Facts with a tick: command results (ADR-0013), action lifecycle, combat resolutions, effects applied and expired, damage and healing, dialogue node entered (with its replies), journal changes, items and credits gained or lost, camera directives, auto-pause conditions, voice-over and sound cues with core-side durations | Yes, the whole stream | One event per fact; payloads carry the numbers a UI shows |
   | Queries | Derived or bulky views, on demand, between steps: affordances and target eligibility for an actor, inventory and equipment with comparisons, character sheet with modifier breakdowns, feats and powers with availability and cost, journal, party roster, the action queue, the current dialogue view, area map data | No | Pure (decision 2), batched (decision 4) |

   Static content views (`ModuleView` and its successors) stay queries. They change only through spawn events (ADR-0010).

2. **Queries are pure.** A query takes `&World`. It never runs a script, never draws from any random stream, never changes a counter, and never allocates world state. Anything that needs a script, such as reply availability or a conditional on a placeable's use, is computed inside `step` when the situation arises and stored as state. The query reads the stored result. A test runs every query on a world clone and checks the world is bit-identical afterwards (snapshot, script state and RNG probes).

3. **No rules in interfaces.** A frontend formats numbers and never derives them. These come from a query or an event, computed by `cotoroid-rules` or the core:
   - to-hit chance;
   - defence;
   - damage range;
   - power cost;
   - "in range";
   - "can afford";
   - "would equip";
   - "is hostile".

   A frontend may **narrow** a core-provided set, for example to objects inside the camera frustum, under the reticle or nearest the crosshair, and may **order** what is left (nearest to the camera, left to right). It may never **widen** it. The core validates every command again (ADR-0013 decision 4).

4. **Query API shape.** `cotoroid-protocol` defines `Query` and `QueryResult` as non-exhaustive enums of typed requests and replies. `World::query(&self, &[Query]) -> Vec<QueryResult>` answers a batch, so a frontend makes one call per frame for everything it needs, as ADR-0001 asks for (no per-entity traffic). A query names its subject explicitly: the actor whose eligibility is asked, or the item being compared. **No query takes a camera, screen or device parameter.** Eligibility is a function of actor, target and rules only, so camera position cannot widen targeting by construction.

5. **Affordances.** `Affordances { actor }` returns the objects the actor may act on now. Target cycling in the original covers enemies, friendly NPCs, doors, containers and other interactable objects (original play, Medium), so the set is not limited to hostiles: it contains every object kind that has a default action. Each entry has the target, its kind, the default action kind (talk, open, use, attack, pick up, ...), whether it is in range, whether there is line of sight from the actor, hostility, and the reason it is unavailable when it is not. Range and line of sight are core-side, from the actor (ADR-0001 decision 7). The set is listed in a canonical order: distance from the actor in integer millimetres, ties broken by `EntityId`. This one query serves both schemes:
   - the original-style cursor (hover picks one target from the set);
   - a modern contextual interact key (the frontend picks the best entry by its own presentation rule, then sends `Interact { actor, target }`).

   The original-style cycle (`SelectPrev`/`SelectNext`) is a frontend selection over this set. Camera visibility appears relevant to what the cycle reaches (original play, Medium). That is a narrowing by the camera, which decision 3 allows, and it needs no camera parameter in the query. Only visible objects are cycled (original play, 2026-10-22). What is **not known**, and stays open: which visibility test that is, in particular whether the original requires line of sight from the actor to a cycled object (the entry carries the flag, so a frontend can filter by it without a core change), the order in which it cycles (nearest to the leader, nearest to the camera or screen position) and the largest distance at which an object is reached. Until then the canonical order is the core's default and a frontend may reorder the narrowed set. A frontend's selection (the highlighted target) is not core state (ADR-0014 decision 10); the command that follows names its target explicitly and the core validates it again.

6. **Dialogue view.** When a conversation is active, the core keeps a `DialogueView`:
   - speaker and listener;
   - entry text;
   - the replies, with their indices.

   Only the replies whose conditionals passed are listed, which is what reone and KotOR.js do. Text that depends on state (tokens such as the player's name or `SetCustomToken` values) is resolved by the core. Static labels may be resolved by a frontend from the TLK through the resource stack. The view is in the `DialogueNodeEntered` event and in a query. Selecting a reply is a command naming the reply index.

7. **Combat log contract** (types decided by the combat ADR; the principle now). Every attack, saving throw and skill check that the rules resolve emits one event with:
   - the actual d20 roll;
   - every modifier with its source;
   - the total;
   - the defence and its breakdown;
   - the result;
   - each damage component with its dice and type.

   Interfaces render the log; the bot and tests assert on it. Dice come from the seeded rules dice (`cotoroid-rules`), so the log is part of the hash.

8. **What is hashed.** Events and the final snapshot are hashed, including presentation-only payloads such as camera directives and sound cues. The hash is the regression oracle for everything the core decides, and those payloads are core decisions (which camera, how long). Queries and `ModuleView` are not hashed; tests assert their results directly. Counters (`ScriptStats`, `LoadReport`) stay outside the hash, as today.

## Consequences

- The dialogue runtime, the next Phase 2 system, has a place to put reply availability and token-resolved text that serves every interface and the bot.
- A modern hotbar, an original-style action menu and the bot read the same affordances, costs and results. "Modern vs classic produce equivalent outcomes for equivalent commands" can then be tested headlessly.
- The affordance set covers every actionable object kind, not hostiles only, so a "tab to enemies" mode in a modern scheme is a filter on `hostility`, not a different query.
- Queries add an API surface to keep stable. They are typed and versioned with the protocol (the `PROTOCOL_VERSION` rule applies to `Query`/`QueryResult` as well).
- Purity forbids lazy caching inside a query that mutates the world. Caches, if ever needed, live outside `World` in the frontend, keyed by tick.
- Snapshot size grows a little per entity (vitals, flags). Only the final snapshot is hashed, so the cost is the per-tick clone, which is measured when vitals land.

## Alternatives considered

- **Everything in the snapshot.** Rejected: inventories, sheets and comparisons would be cloned every tick for no reader, and strings would bloat it.
- **Everything as events, with frontends folding state.** Rejected: every interface, and the bot, would re-implement the fold, and late-attaching frontends could not reconstruct state.
- **Queries that may run conditional scripts on demand.** Rejected: a hover could change world state or consume random numbers, and outcomes would depend on what the UI looked at.
- **A separate debug channel for the bot.** Rejected by PLAN §6: what the bot needs is a protocol gap and is fixed here.

## Amendment 1 (2026-10-22): the dialogue view and the first query (ADR-0018)

Written with ADR-0018.

- **Decision 1 and 6.** The dialogue view is in the **snapshot** as well as in `DialogueNodeEntered`: `WorldSnapshot::dialogue: Option<DialogueView>` carries integers only (ids, handles, talk-table references, the offered replies, phase, pause, skippable), so decision 1's "no strings" rule holds. Text is never in a snapshot or an event.
- **Decision 4.** `cotoroid-protocol` gains `Query` and `QueryResult` with one variant, `DialogueText` (the current line and its offered replies resolved from the attached talk table with the line's frozen `<CUSTOMn>` tokens). `World::query(&self, &[Query]) -> Vec<QueryResult>` answers a batch. Purity (decision 2) is pinned by `custom_tokens_and_the_pure_text_query` (`crates/cotoroid-core/tests/dialogue.rs`): snapshot, dialogue state, script random stream and counters are unchanged by a query.
- **Decision 2.** Reply conditions run in the tick when an entry is entered (ADR-0018 decision 6); the offered list is stored and read by the view and the query.
