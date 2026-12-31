# Cotoroid — Agent Operating Rules

Read this file at the start of every session. The roadmap lives in `docs/PLAN.md`, contributor rules in `CONTRIBUTING.md`. Your current task is the one you were given; if anything in it conflicts with this file, this file wins — stop and ask.

**Maintainers' lab.** If a lab is configured (`lab_root` in `config/local.paths.toml`, or `KOTOR_LAB_ROOT`) and `<lab>/private/notes/AGENTS.private.md` exists, read it next: it adds the maintainers' working rules for that lab. Without it, this file is complete.

## What Cotoroid is

A **GPL-3.0-or-later** reimplementation of the *Star Wars: Knights of the Old Republic* runtime, for KotOR I and KotOR II.

- The **authoritative simulation is a headless Rust core.** Gameplay, scripts (NCS), rules, resources and saves live there.
- **Godot 4.x via godot-rust/gdext** is the first frontend: a thin presentation adapter with no gameplay authority.
- A second frontend, on the **Siloxide** engine, is being built in `frontends/siloxide` (ADR-0070). It is outside the workspace and has its own README; `docs/SILOXIDE_PORT.md` is its state.
- Content comes from the player's **own legitimately obtained installation**, stored outside the repository. For KotOR I the baseline is the game patched with a released K1CP. Gameplay is faithful to the patched game plus **Cotoroid Fixes** (`content/cotoroid-fixes/<game>/`, ADR-0063: content bugs fixed in content, always on); additions that change outcomes are offered as player settings (difficulty, party tactics), never as a separate mode.
- **KotOR II** (*The Sith Lords*) runs on the same engine (ADR-0064). Every content profile belongs to one game: `k1-vanilla`, `k1-patched`, `k1-modded` are KotOR I's; `k2-vanilla`, `k2-patched` (TSLRCM + K2CP, the default), `k2-modded` are KotOR II's. KotOR II is off unless `[k2] enabled = true` (ADR-0064 am. 1), which the Game files page of the Settings screen writes (am. 13). Engine differences between the games are fields of `GameTraits` (`specs/games.md`), never `if game == K2` in engine code. KotOR II content is game content: rules 1 to 4 and 10 apply to it unchanged.

## Hard rules

1. **No shipped game content in the repository.** Nothing that comes with the games, whether original, extracted, converted or modified: archives, models, textures, audio, scripts, data tables or dialogue text. No save files either. Test fixtures are synthetic and hand-built. What Cotoroid works out itself and from which no game material can be had is not game content: `speech-model.bin` and `mouths.bin` in `crates/cotoroid-frontend/data`, statistics of the sounds of speech and how a mouth moves in each voice (ADR-0071). The leak check must pass before every commit.
2. **Never modify a game installation**, a K1CP/TSLRCM/K2CP release, or saves written by the original game. Tools write only to the repository and to the folders configured for caches, manifests, logs and Cotoroid's own saves.
3. **Keep game content out of your context where possible.** Report counts, hashes, types and structure. Quote strings or dialogue only when essential to a specific bug, and briefly.
4. **Clean room.** No one working on Cotoroid, person or agent, decompiles or disassembles a game executable, or reads decompiled or disassembled code, including anyone else's. Behaviour comes from game content, public format documentation, reference engines, save files, play of the original game, synthetic tests, and written behaviour descriptions from outside researchers. A behaviour description says what the game does, never how its code does it: no code or pseudo-code, disassembly, addresses or internal symbol names. If one contains any of these, stop reading, do not use it, and tell the maintainers.
5. **Reference engines may be studied and their code ported** (xoreos, reone, KotOR.js — see `docs/UPSTREAM.md`), provided the licence at the pinned commit is GPL-3.0-compatible. When porting:
   - keep the original copyright notice in the file;
   - add an entry to `docs/THIRD_PARTY.md`: project, commit, source path, licence, what was ported.
   Never port code whose licence is unknown or incompatible.
6. **Simulation crates** (`cotoroid-core`, `-ncs`, `-rules`, `-save`, `-formats`, `-resources`, `-protocol`):
   - must not depend on `godot`, `bevy` or `wgpu`;
   - must not iterate `HashMap`/`HashSet` (banned via clippy `disallowed-types`; use `BTreeMap`/`IndexMap`);
   - no global mutable state, no wall-clock time, no unseeded RNG.
7. **No story hardcoding.** Quests, dialogue, cutscenes and patch fixes run from content. A content-specific `if` in engine code is a bug. A content bug is fixed in Cotoroid Fixes (a script wrap or a field fix with a guard, ADR-0063; register `specs/cotoroid-fixes.md`), never by an engine rule shaped around one module, script or object.
8. **Never report a command, test result, version or metric you did not actually run or observe.** Anything not run is reported as `NOT RUN` with the reason.
9. **Shared contracts change only via an ADR** in `docs/adr/`: protocol types, save schema, resource precedence, engine-action registry, tick model.
10. **Ask the person you are working for before:** installing toolchains, downloading anything, running commands outside the repository that write files, or touching any game install. Never install K1CP, TSLRCM or K2CP or copy game files yourself.

## Architecture on one screen

```
cotoroid-formats    → parse original formats (KEY/BIF, ERF/RIM/MOD, GFF, TLK, 2DA, MDL/MDX, WAV headers, NCS…)
cotoroid-resources  → games and profiles, resource precedence, provenance tracing, import cache
cotoroid-ncs        → NCS VM + engine-action registry (IDs from the local nwscript.nss)
cotoroid-rules      → D20 rules, effects, combat resolution (data-driven from 2DAs)
cotoroid-core       → world state, entities, scheduler, movement/pathfinding/walkmesh, dialogue, quests
cotoroid-save       → Cotoroid save schema + reader for original KotOR saves
cotoroid-protocol   → frontend-neutral commands, events, snapshots
cotoroid-conformance→ synthetic conformance and invariant runners
cotoroid-playtest   → playtest bot: protocol-only observer and rule-based policy, replayable runs (not a simulation crate)
cotoroid-mods       → mod manager: mods folder scan, archive extraction, mod kinds and options, mod list (ADR-0054; not a simulation crate)
cotoroid-setup      → first-run setup: find, check and identify the game install, K1CP adoption, the stored install (ADR-0061; not a simulation crate)
cotoroid-godot      → thin gdext adapter (input → commands; snapshots/events → scene)
cotoroid-hack       → generated by `cargo hakari`: one set of third-party features for every build (no code)
apps/cotoroid-cli   → doctor, simulate, inspect, saves scan, leak check
```

- **Core contract:** `step(commands) -> (events, snapshot)` at a fixed tick. The frontend interpolates and renders; it never decides outcomes.
- **Timing authority is in the core.** Animation lengths and events (from MDL) and voice-over durations (from WAV headers) are parsed headlessly in Rust. Combat-round and dialogue timing must never depend on Godot playback.
- **Pathfinding, walkmesh collision and line of sight are core-side.**
- **Assets** are converted by Rust into glTF + images in the configured cache folder (`cache_root`, outside the repository). The Godot frontend loads from the cache, never from `res://`. The Siloxide one has them converted in memory and keeps only encodes of large textures (ADR-0072). Nothing converted is committed.

## Quality gates

Two tiers. The cheap checks run on every commit; the merge gate runs before a merge, with as many of the tests as the changed files call for.

**Inner loop — before every commit:**

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
tooling/quick-test.sh             # tests of the changed crates and their dependants
cargo run -p cotoroid-cli -- leak-check
```

`tooling/quick-test.sh` uses the nextest profile `quick` (`.config/nextest.toml`), which skips the tests that need Godot or a local game install, and narrows to the crates changed since `main` plus everything that depends on them. A change to a manifest, the lockfile or the config runs the whole quick profile. Change a base crate (`cotoroid-formats`, `cotoroid-core`) and most of the suite is selected anyway.

**Merge gate — before a branch merges into `main`, and whenever a shared contract (rule 9) or a dependency changes:**

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # or cargo nextest run --workspace
cargo deny check                  # licences + advisories
cargo hakari generate --diff      # cotoroid-hack is current
cargo hakari manage-deps --dry-run
cargo run -p cotoroid-cli -- leak-check
```

Run it as `tooling/merge-gate.sh`. It picks its type from the files changed since `main` (`tooling/gate-plan.sh`) and names it in its first lines:

| Type | When | What it leaves out |
|---|---|---|
| `text` | only documentation, prompts, specs, scripts no test reads or `frontends/siloxide`, whose own tests no gate runs (ADR-0070): the gate then says `NOT RUN`, so run them there | clippy, every build and test |
| `frontend` | Godot project files as well, no Rust | clippy; the tests of crates other than `cotoroid-godot`, `cotoroid-assets` and `cotoroid-conformance` |
| `crates` | Rust sources | the tests of crates that neither changed nor depend on a changed one |
| `full` | a manifest, the lockfile, settings, `config/`, `content/`, the gate's own scripts, any path the plan does not know, or a gate on `main` | nothing |

Passing the type it picks is passing the merge gate; name the type in the report. Use `tooling/merge-gate.sh --full` when a shared contract (rule 9) changes, before a release, and whenever you doubt the choice.

The full type runs these steps (the tests of `cotoroid-core` in one process per test binary, `tooling/core-tests.py`, the rest through `cargo nextest run --workspace --no-fail-fast`), prints one PASS/FAIL line per step and keeps each step's full output, plus nextest's JUnit report, in a log folder it names. Never pipe a gate through `tail`, `head` or `grep`: a failure's output cut off there is lost, and a flaky test may not fail again. Read the kept logs instead. Only one gate runs at a time on a machine: a second one waits for the first, and a gate in a new worktree waits for that worktree's warm-up builds. The warm-ups of other worktrees start no build while a gate runs. The tests that launch Godot run in the nextest test group `godot`, which caps how many run at once. Without Godot (`GODOT_BIN`, the lab's `tools/godot`, or `PATH`) they skip themselves and count as passed; the gate then says `NOT RUN` before its result. The gate compiles the large, often changed crates without optimisation, which builds far faster (`Cargo.toml` lists the others); every other build stays optimised. It removes its Godot extension from the checkout at the end, so run `cargo build -p cotoroid-godot` before starting the game there.

**Continuous integration** (`.github/workflows/ci.yml`) runs fmt, clippy, the quick test profile, `cargo deny`, the hakari checks and the leak check on Windows and Linux. It has no game install and no Godot, so the tests that need them, the `godot_*` tests and the leak check's hash-manifest rule are not covered there: run the merge gate locally.

**After adding, removing or changing a dependency, or adding a crate,** run `cargo hakari generate` and `cargo hakari manage-deps` and commit what they change. Every workspace crate depends on `cotoroid-hack`, which turns on the union of the third-party features the workspace uses; without it, cargo resolves features per selected package and the tests, the Godot extension and the CLI each build our crates separately. `.config/hakari.toml` keeps the godot crates out of it (rule 6) and unifies both Windows (`x86_64-pc-windows-msvc`) and Linux (`x86_64-unknown-linux-gnu`). The tool is `cargo install cargo-hakari --locked`.

The quick profile is never the merge gate. If you ran only the inner loop, say so in the report and list the merge gate and `cargo deny check` as `NOT RUN` (rule 8).

New behaviour ships with tests in the same commit. Parsers never panic on malformed input: use proptest and fuzz targets. Downloaded saves are **untrusted input**.

The integration tests of `cotoroid-core`, `cotoroid-godot`, `cotoroid-cli` and the Siloxide frontend build as **one test binary per crate** (`tests/integration.rs`, `autotests = false`): a new `tests/<name>.rs` is added there as `pub mod <name>;`, and shared helpers are reached as `use crate::<helper>;`. Run one file with `cargo test -p <crate> --test integration <name>::`. A test that launches Godot is named `godot_*`: the quick profile skips it by name. Test names describe behaviour; they never carry tracking IDs.

## Conventions

- Every source file starts with `// SPDX-License-Identifier: GPL-3.0-or-later` (or `#` for scripts, `<!-- -->` for Markdown).
- Resrefs are normalised to lowercase at the load boundary.
- **Names from the games are fine** in code, comments, tests and docs: characters, places, planets, items, modules and other resource names. Copied text is not: dialogue, strings, 2DA rows, scripts and plot walkthroughs stay out (rules 1 and 3).
- Errors: `thiserror` in libraries, `anyhow` in apps.
- Small, reviewable commits with a clear subject line. Commit messages and code comments state the behaviour and link ADRs and specs; they never cite saves, playtests or private notes.
- **A player setting is a field of `World.settings`** (`PlayerSettings`, `crates/cotoroid-core/src/settings.rs`), never a bare `World` field, or an area change resets it. A saved one keeps its own `serde(default, skip_serializing_if)` and is counted in `PlayerSettings::is_default`; a host option is `#[serde(skip)]`. A saved setting needs a migration step only if it changes an existing key.
- **A checkout is not a lab** (ADR-0061 amendment 9). Without `config/local.paths.toml`, a source build is set up and run like an installed copy, from the per-user folders its first-run setup writes. A developer who keeps installs, caches and saves elsewhere names a **lab root** with `lab_root` in `config/local.paths.toml` or `KOTOR_LAB_ROOT`; the `private/...` paths then sit under it. Worktrees read the main checkout's `config/local.paths.toml` (`cotoroid_resources::main_checkout`). Never hard-code a drive letter or user name, and never assume the folder above the checkout means anything.
- Paths come from `config/local.paths.toml` (git-ignored; template `config/local.paths.example.toml`) or env overrides `KOTOR_LAB_ROOT`, `KOTOR_GAME_ROOT`, `KOTOR_K1CP_ROOT`. Missing content must never break `cargo test`. Tests that need a real install use `config/local.paths.toml` only (`cotoroid_resources::developer_install`), never the per-user setup of an installed copy, and skip without it; tests write only to temporary folders or under `target/`. The top-level keys are KotOR I's; KotOR II's are the `[k2]` table (ADR-0064). The CLI's `--game k2` (or a `k2-*` profile) runs KotOR II.
- **The knowledge base is `docs/kb/`**: how the original games behave, per game, with how sure we are. Read `docs/kb/README.md` before writing or changing a page: it gives the rules (behaviour not content, no private pointers, write fresh, each game on its own), the page template, the review checklist and how to add to it. When code finds something new about the original game, the behaviour goes into its page in the same change or the next one. Every page change is reviewed by someone other than its writer before commit.
- **`CHANGELOG.md`** lists changes by release: a change a player or contributor would notice adds a line under "Unreleased" (behaviour only, no evidence). **`docs/COMPATIBILITY.md`** is the support status by subsystem; update it when a subsystem gains or loses support.
- **Work on a branch.** `tooling/new-worktree.sh <name>` makes a worktree in `<lab>/worktrees/<name>` when a lab is configured, else in `<checkout>-worktrees/<name>` beside the main checkout, and warms its builds in the background, at a lower priority: the session's own, then the merge gate's. For work on `frontends/siloxide` alone add `--siloxide`: it then builds only the CLI, for the leak check. Worktrees live outside the repository: one inside it is scanned by `leak-check` and fails.
- **A save schema change ships its save migration** (ADR-0055, ADR-0068): bump `world_save::migrate::SAVE_SCHEMA_VERSION`, register a step in `migrate::STEPS`, commit the new `save-<N>-k1.cotsav` and `save-<N>-k2.cotsav` fixtures (written by `COTOROID_WRITE_SAVE_FIXTURE=1` on `a_rich_fixture_exists_for_each_game_at_this_schema`), add them to `fixture-hashes.txt` and regenerate `schema-names.txt` (`COTOROID_WRITE_SCHEMA_NAMES=1`). `tests/save_schema.rs` fails until all are there. A protocol bump that changes nothing a save holds needs none of it. Never rewrite an old fixture. Saves from the public baseline (format 3, schema 1) on are migrated, never deleted.
- **Cotoroid saves are named, not placed.** Pass a bare name (`--save-at 6300:opening`, `--from-cotoroid-save opening`, Godot `--quicksave=`/`--load=`); the tooling writes it to the configured `cotoroid_saves` folder, one per game. The game itself saves each playthrough in a folder of its own, a run (ADR-0067); name one of its saves `"run/name"`. Never build a save path yourself; a Git Bash `/c/...` path is refused.
- **Python always goes through `uv`** — `uv run`, `uvx` / `uv tool run`, `uv venv`, `uv pip`. Never call bare `python`, `py` or `pip`. Repo Python scripts declare dependencies inline (PEP 723) or in a `pyproject.toml` with a committed `uv.lock`. Installing a Python interpreter (`uv python install`) or a new tool counts as installing a toolchain — ask first (rule 10).

## Working with sub-agents

Split work into independent pieces and run them in parallel where that helps; two agents never edit the same files at the same time. Brief each sub-agent with this file, the files it owns and the files it must not touch, and what done looks like. Sub-agents do not commit: the coordinating agent reviews their work, runs the gates itself and commits (rule 8 applies to sub-agent claims too).

## Report

End a session with what changed (branch, commits), the commands run and their results, what was `NOT RUN` and why, the leak-check result, and open risks.
