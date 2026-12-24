# ADR 0001: Authoritative headless Rust core and fixed tick model

- **Title:** Authoritative headless Rust core, tick model and Godot integration
- **Status:** Accepted; amended 2026-10-22 by Amendment 1 (the `step` signature, `apply` and read-only queries; from ADR-0013 and ADR-0016; takes effect when Phase 3 builds it; the `step` envelope is implemented, `apply` and queries are not built yet)
- **Date:** 2026-10-21

## Context

Cotoroid must reproduce KotOR I behaviour: combat rounds, dialogue, scripts, movement, triggers and saves. These outcomes must be deterministic, replayable and testable without a window or a game engine. If the frontend's playback timing could influence outcomes, replay tests would be meaningless and timing bugs would be hard to reproduce.

The plan (`docs/PLAN.md` §4, Layers C, E and F) splits the system into a simulation core and a presentation frontend. The core is the only authority; the frontend is a thin adapter. Godot 4 with godot-rust/gdext is the first frontend, and an optional Bevy spike may follow later.

## Decision

1. **The core is the only authority over simulation outcomes.** The simulation crates (`cotoroid-core`, `cotoroid-ncs`, `cotoroid-rules`, `cotoroid-save`, `cotoroid-formats`, `cotoroid-resources`, `cotoroid-protocol`) are headless and must not depend on `godot`, `bevy` or `wgpu`. They hold gameplay state, scripts, rules, resources and saves.

2. **Fixed tick.** The core advances in fixed ticks (`Tick(u64)`). Each advance is a single function:

   ```
   step(&mut self, commands: &[CoreCommand]) -> (Vec<CoreEvent>, WorldSnapshot)
   ```

   Each call processes one batch of commands for one tick, and returns the events raised during that tick and an immutable snapshot of the resulting state.

3. **The Godot frontend steps the core from `_physics_process`.** It keeps a time accumulator, runs zero or more fixed ticks per rendered frame, and interpolates between the two most recent snapshots for rendering. The frontend converts input into commands and applies snapshots and events to the scene. It never decides outcomes.

4. **Single-threaded initially.** The core is stepped on the thread that owns it. Concurrency is out of scope until a later ADR says otherwise.

5. **The protocol is the only boundary.** `cotoroid-protocol` defines the commands, events and snapshots, each versioned (for example through `WorldSnapshot::protocol_version`). Commands and events are batched per tick. There is no per-entity FFI traffic between the core and the frontend.

6. **Timing authority is core-side.** Animation lengths and events are parsed from MDL, and voice-over durations are read from WAV headers, both headlessly in Rust. Combat rounds and dialogue advance on core ticks. They never depend on Godot playback. A frontend may play animations at any speed, but it cannot change when an outcome occurs.

7. **Pathfinding, walkmesh collision and line of sight are core-side.**

8. **Determinism requirements:**
   - randomness comes only from an injected, seeded RNG;
   - no wall-clock time is read inside the simulation;
   - no global mutable state;
   - entity stores and other iterated collections use `BTreeMap` or `IndexMap`, never `HashMap` or `HashSet` (enforced by clippy `disallowed-types`);
   - entities use stable, generational handles (`EntityId`);
   - same-binary determinism is required. Bit-exact floating-point results across platforms are not a goal; this float policy is to be recorded in ADR-0006.

9. **Shared contracts change only through an ADR.** The tick model, protocol types, save schema, resource precedence and engine-action registry are all covered by this rule (`AGENTS.md` rule 9).

## Consequences

- Replay tests are possible: the same seed and command sequence produce the same event stream and snapshot, and this is checked with a hash.
- Frontends are replaceable. Godot can be swapped for, or joined by, another frontend such as a Bevy spike, without changing the simulation.
- Timing bugs caused by playback are excluded by construction, and can be tested headlessly.
- The frontend must implement snapshot interpolation correctly, and the protocol must stay stable across versions.
- Single-threaded stepping may limit performance later. Any move to parallelism needs its own ADR and must keep the determinism requirements.
- Developers must follow the ordering and collection rules strictly; the clippy ban and tests enforce part of this.

## Alternatives considered

- **Godot owns the simulation.** Rejected. Outcomes would depend on engine playback and scene state, and the simulation could not be tested headlessly.
- **Bevy ECS as the core.** Rejected. It would tie the simulation to a frontend engine and break the rule that simulation crates have no rendering dependencies.
- **Multithreaded or async core from the start.** Rejected for now. It complicates determinism and gains nothing before the simulation exists.
- **Per-entity FFI calls from the frontend.** Rejected. Calls would be frequent and chatty, and the boundary would be hard to version. Batched per-tick messages are used instead.
- **Variable-timestep simulation.** Rejected. Results would depend on frame rate and would not be reproducible.

## Amendment 1 (2026-10-22): command envelope, `apply` and queries

Written when ADR-0013 and ADR-0016 were accepted (2026-10-22). It changes decisions 2 and 5 and nothing else; decisions 3 and 6 (the frontend never decides outcomes, timing authority is core-side) stand. The original text above is the behaviour of the code until the first part is implemented; `apply` and queries arrive in Phase 3 and with the dialogue runtime.

- **Decision 2.** The advance is `step(&mut self, commands: &[Command]) -> (Vec<CoreEvent>, WorldSnapshot)`, where `Command { id, body }` is the ADR-0013 envelope (`CoreCommand` becomes the body). A second entry point, `apply(&mut self, commands: &[Command]) -> (Vec<CoreEvent>, WorldSnapshot)`, runs the commands phase at the current tick without advancing it (ADR-0013 decision 6; the tactical pause). Each call still processes one batch of commands.
- **Decision 5.** The protocol boundary also includes typed, batched, read-only queries (`World::query(&self, &[Query]) -> Vec<QueryResult>`, ADR-0016 decision 4). A query takes no camera, screen or device parameter, never runs scripts, never draws random numbers and is not hashed. Per-entity FFI traffic is still excluded: a frontend makes one batched call per frame.
