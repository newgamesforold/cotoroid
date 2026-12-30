<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0070: A shared frontend crate, and a frontend on Siloxide

- **Title:** What a frontend needs besides an engine moves out of `cotoroid-godot` into `cotoroid-frontend`. A second frontend, `frontends/siloxide`, is built on it with the Siloxide engine, to take the place of the Godot one.
- **Status:** Accepted (2026-12-26).
- **Date:** 2026-12-26
- **Protocol:** Unchanged.
- **Save schema:** Unchanged.
- **Amends:** `docs/PLAN.md` section 1, which named a frontend other than Godot as a non-goal.

## Context

Cotoroid's presentation is about 94,000 lines of GDScript over a Rust extension. Siloxide is an engine in Rust with the same licence terms as the rest of our dependencies (MIT or Apache-2.0), and lists what Cotoroid needs from it in its `docs/cotoroid-requirements.md`.

Most of `cotoroid-godot` never touched Godot: the fixed-step driver, input, cameras, sound schedules, sessions, saves, character creation, the mod manager and first-run setup. It could only be reached by linking Godot's bindings.

## Decision

### 1. `cotoroid-frontend`

- The engine-free modules of `cotoroid-godot` are `cotoroid-frontend`. `cotoroid-godot` re-exports them under their old paths and keeps the classes that Godot calls.
- The crate depends on no engine. It is not a simulation crate: it reads files and the clock.
- What a second frontend would otherwise copy from `cotoroid-godot` moves here first.

### 2. `frontends/siloxide`

- One program in Rust: it steps the core through `cotoroid_frontend::stepper`, reads typed snapshots and queries, and sends commands. The rules for a frontend are unchanged (ADR-0001, ADR-0016): it never decides an outcome, and all timing with consequences is the core's.
- It reads the same asset cache (ADR-0004; since 2026-12-29 the game's own files instead, [ADR-0072](0072-live-assets.md)), saves, settings folders and configuration as the Godot frontend.
- **It is outside the workspace**, like `fuzz`, with a lockfile of its own. Siloxide is a private repository, so a build of it needs access that continuous integration does not have. Inside the workspace, every `cargo` command would need that access.
- It names Siloxide by a pinned commit. A developer who changes both points it at a local checkout with a `[patch]` (its README says how).

### 3. The Godot frontend stays until it is matched

- `frontends/godot` remains the game that is packaged. It is removed by a later decision, when `docs/SILOXIDE_PORT.md` lists nothing open that players would miss.
- `docs/SILOXIDE_PORT.md` is the state of the port: what each part of the Godot frontend became, what is missing in Siloxide, and what in Cotoroid belongs in Siloxide.

### 4. Licences

- Code flows one way. Cotoroid is GPL-3.0-or-later and uses Siloxide. No code of Cotoroid is copied into Siloxide; what the engine lacks is described by behaviour and written new there.

## Consequences

- The engine-free code is tested without linking Godot.
- Two frontends must be kept working until the port is complete. A change to `cotoroid-frontend` is a change to both.
- The merge gate does not build `frontends/siloxide`; its README has the commands.
