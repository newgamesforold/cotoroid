# ADR 0017: Four independent configuration dimensions, and what may reach the simulation

- **Title:** Rules, content profile, controls and presentation are separate settings; only rules and profile reach the core, the replay and the save
- **Status:** Accepted (2026-10-22). Its two cheap T5 checks (decision 6) are planned early; the rest arrives with the controls and Phase 5/6. Open decisions keep their provisional defaults. Amended by ADR-0019 decision 3: the replay header also carries the player spec. Amended by ADR-0021 decision 5: the replay header also records the start, content or an original save with its folder digest.
- **Date:** 2026-10-22
- **Amended 2026-12-10 by ADR-0064 decisions 1 and 5:** the game is not a dimension of its own; it follows the content profile (`ProfileId::game`). KotOR II's paths are the `[k2]` table of `local.paths.toml`.
- **Builds on:** PLAN §4 Layer I (`GameplayMode`, `FeatureId`, `FeaturePolicy`, types only), ADR-0013 (replay log), ADR-0001 (crate dependency direction).
- **Amended 2026-11-23:** the gameplay-mode dimension (`GameplayMode`, Classic and Enhanced, `FeatureId`, `FeaturePolicy`, `ClassicSafe` and `SimulationChanging` features) was removed; where this text mentions a mode or Enhanced it is superseded by the last amendment below. The text is kept as the record.

## Context

### What exists

`GameplayMode` (Classic, with Enhanced reserved and refused), `FeatureId` and `FeaturePolicy` (`ClassicSafe`, `SimulationChanging`) live in `crates/cotoroid-resources/src/profile.rs`. The configuration loader reads `gameplay_mode` (`config.rs`). The core's `World` does not know the mode. Content profiles (`k1-vanilla`, `k1-patched`) are a separate setting already.

### The pressure

An optional modern presentation is wanted later: camera-relative movement with mouse-look, a third-person camera, an interact key, hotbars, tactical-pause feedback, redesigned screens, gamepad, rebinding, ultrawide and accessibility. The easy mistake is a single "modern mode" switch that changes controls, UI and rules at once. A replay or save would then no longer say which rules produced it, and the Classic guarantee (T5: Classic traces unchanged by Enhanced) could not be checked.

### Most of the list is Classic presentation of Classic commands

The original's own key map (`keymap.2da`, observed on the K1CP profile) already has:

- **Direct movement and camera:** `MoveForward`, `MoveBack`, `StrafeLeft`, `StrafeRight`, camera rotation, `Freelook`, `LeftLookabout` and `RightLookabout`.
- **Target cycling:** `SelectPrev` and `SelectNext`.
- **Action menu slots:** `TargetLeftAct`, `TargetMiddleAct`, `TargetRightAct` and `DefaultAction`.
- **Queue controls:** `ActionMenuQueue`, `ActionMenuRemoveQ`, `ClearOneAction` and `CancleCombat`.
- **Pause:** `Pause`.
- **Party switching:** `ChangeChar`.
- **Input contexts:** per-context flags for in-game, GUI, dialogue, minigame, free-look and movie.

## Decision

1. **Four dimensions, set independently.**

   | Dimension | Values (examples) | May reach |
   |---|---|---|
   | **Rules** | `GameplayMode` (Classic; Enhanced reserved) and, under Enhanced, the set of enabled `FeatureId`s | core, replay header, save metadata |
   | **Content profile** | `k1-vanilla`, `k1-patched`, later `k1-modded` (roots, versions, fingerprints) | core (through the resource stack), replay header, save metadata |
   | **Controls** | scheme (original-style, modern keyboard and mouse, gamepad), bindings, sensitivities, dead zones, walk/run threshold, mouse-look | frontend only |
   | **Presentation** | UI layout (original-inspired or modern), scale, ultrawide, colour and contrast, subtitles, camera options, auto-pause preferences, feedback verbosity | frontend only |

2. **Controls and presentation never reach simulation crates.** Their types live in frontend crates (today `cotoroid-godot`; later perhaps a frontend-settings crate). The simulation crates cannot depend on those crates (ADR-0001 decision 1 and the existing dependency direction). A conformance check adds the names of these settings types to the scan that already checks protocol and simulation sources (`crates/cotoroid-conformance/tests/architecture.rs`, `float_policy.rs`), so a stray copy is caught.

3. **The replay header** carries:
   - the seed;
   - `PROTOCOL_VERSION`;
   - the content fingerprint;
   - the engine-action registry fingerprint (ADR-0009);
   - the gameplay mode and a hash of the enabled feature set.

   Replays refuse to run when any of these differs. The header may also carry **non-validated metadata** (frontend name and version, control scheme, binding profile) for diagnosis. Replay validity and the hash never depend on it.

4. **The save metadata** stores mode, feature-set hash and content-profile fingerprint (PLAN §4 Layer I), and never controls or presentation. Frontend settings live in a per-user settings file outside saves. Loading a save under another control scheme or UI is always allowed.

5. **Classification of every control or UI idea before it is built.**
   - **`ClassicSafe`:** it changes only how the same semantic commands (ADR-0013) are produced or how core state is shown. Examples:
     - camera-relative steering (the original has it), with run by default and walk while a modifier is held (original play: this is the original behaviour);
     - mouse-look;
     - a third-person camera that yields to content cameras;
     - hotbars that issue `UseTalent`;
     - an interact key that picks from `Affordances` (ADR-0016);
     - target cycling over the core's affordance set, narrowed or ordered by the camera (the original cycles hostiles, friendly NPCs, doors, containers and other usables);
     - gamepad and rebinding;
     - auto-pause preferences (they choose `apply` versus `step`, ADR-0013 decision 6);
     - redesigned screens that read queries;
     - accessibility.
   - **`SimulationChanging`:** it adds a command, changes legality, range, cost, timing or movement, or changes what the core computes. Each one is a separate `FeatureId` with its own ADR and T5 tests, available only under Enhanced. Examples:
     - jump;
     - sprint;
     - dodge;
     - speed proportional to stick deflection;
     - moving freely during a committed combat round (the original finishes a started attack or cast before the leader moves);
     - a turn rate other than the Classic one of ADR-0015 (instant turning, faster turning). The Classic rate is a provisional constant of the rules, not a control setting;
     - control by clicking the floor to move, or by map waypoints, if it is wanted in a modern preset: the original has no click-to-move (original play, High), so such a feature adds a way to move that the original does not offer. Whether it is a `ClassicSafe` presentation of `MoveIntent` or a `SimulationChanging` feature is **not decided here**; it is a Phase 5 decision, and until then no Classic or modern preset ships it. A debug-only floor click in a developer build is not a preset and is outside this classification;
     - a longer action queue than the original allows;
     - fast travel the original does not offer;
     - camera-based targeting rules.

   There is **no umbrella "modern mode"**. A "modern" preset is only a named set of controls and presentation values.

6. **T5 now, cheaply.** Two tests do not wait for Phase 6.
   - The same command log replays to the same hash with different non-validated metadata.
   - A conformance test proves the simulation crates contain no controls or presentation setting type. When the first `SimulationChanging` feature exists, the T5 suite of PLAN §6 adds "Classic traces unchanged with the feature compiled in and disabled".

7. **Where the mode enters the core.** Not yet. The `World` takes a rules configuration (mode plus feature set) when the first `SimulationChanging` feature exists. Until then Classic is the only behaviour, and there is nothing to switch.

## Consequences

- "Modern controls with Classic rules" is, by construction, a Classic run: the core cannot tell which interface produced the commands, and the replay header says Classic.
- Authors of the modern UI cannot slip a rule change in as a UI tweak, because every candidate is classified in the open first.
- The original-style interface and a modern one can be switched at any time, including mid-save.
- Evidence from original play decided three classifications: floor click-to-move is not Classic, the walk modifier is a hold with run as the default, and cycling covers every actionable object kind. Evidence still open does not change a classification yet.
- A few settings sit on the boundary and must be classified explicitly. The first known one is a queue-length cap: the original HUD shows four queue slots (reported by reone `src/libs/game/gui/hud.cpp` L163-179, commit `9417f636`, and KotOR.js `src/game/kotor/menu/InGameOverlay.ts` L963-1000, commit `002dfe03`). Whether the core limits the queue is a rule, not a display choice.

## Alternatives considered

- **One "modern mode" switch.** Rejected for the reasons in Context.
- **Controls in the save** ("continue with the scheme you played with"). Rejected. That is a per-user preference and belongs in the settings file; saves are simulation state.
- **Mode inside every replay entry.** Rejected: the mode is fixed for a run, so the header is enough.

## Amendment (2026-11-01, ADR-0044): decision 3, the player spec's new fields

The player spec in the replay header gains `name`, `portrait`, `feats` and `creation` (ADR-0044 decision 1). Each is written **only when set**, so a header without them is byte-identical to one written before.

## Amendment (2026-11-10, ADR-0054): `modded` content profile

- **What it is:** `modded` becomes a real content profile value. Its base is `vanilla_reference`, and the player's mod list is replayed over it (ADR-0054).
- **Identity:** the mod-set fingerprint identifies its content. It feeds the asset cache fingerprint and is recorded with the profile name in save metadata. Both are additive, and both are built in phase M3.
- **Saves:** a save made under another mod set loads with a warning. It is not refused for that reason alone.
- **New keys:** `mods_root` (the player's mods folder, read-only to Cotoroid) and `mod_list` (the player's order, enabled flags and options).

## Amendment (2026-11-12): the game difficulty is a rules setting

- **What.** The original's Easy / Normal / Difficult option (the rule is ADR-0022 amendment 27). It changes what the core computes, so it is a **rules** value, not presentation; it is a rule of the original (the original has it), not an added feature.
- **How it reaches the core.** Like the original, it is a global game option the player can change at any time, not part of the story state. The frontend keeps it in its settings file and sends `CoreCommand::SetDifficulty { difficulty }` whenever it creates or restores a world and whenever the player changes it. The command is appended to `CoreCommand` (protocol v39 unchanged; an appended variant is additive), has no command class, is admissible while paused, acts at once and is never refused. Because it is a command, the replay log carries it and a replay reproduces it; the replay header does not need it.
- **Snapshot and save.** `WorldSnapshot.difficulty` reports it. `World.difficulty` is saved, left out while Normal, so a world that never changed it encodes and hashes as before; a restore takes the saved value until the frontend sends its own.
- **CLI.** `module run --difficulty easy|normal|difficult` sends it at tick 1; without the flag the world keeps its own (Normal, or the saved value).
- **Across area changes (2026-11-18).** The difficulty, like the party and enemy tactics settings, belongs to the run and now carries across every module change (`settings.rs`, `PlayerSettings`); before, an area change put it back to Normal. No save change.
- **Nested in the save (2026-11-18, protocol v40).** The difficulty is now saved inside `World.settings` (one nested struct with the party and enemy tactics and the stances), still left out while Normal; saves of protocol 39, which held it flat on `World`, are migrated by ADR-0055 step 39 -> 40 (ADR-0055 amendment 1).

## Amendment (2026-11-23): the gameplay-mode dimension is removed

- **What.** Classic and Enhanced are merged into one game. There is no gameplay mode, no reserved Enhanced mode and no feature set. The game is faithful to the K1CP-patched original, and an option that changes outcomes is a **player setting**, recorded in the replay and the save, as the difficulty (amendment of 2026-11-12) and the party and enemy tactics (ADR-0056) already are. A control or presentation idea that would change outcomes (jump, sprint, dodge, analog speed, click-to-move) is not built; if it is wanted it is a player setting with its own ADR and tests.
- **Dimensions.** Three remain independent: content profile, controls, presentation. The rules the player chooses (difficulty, party tactics) travel in `World.settings` (`PlayerSettings`). Only profile and those settings reach the core, the replay header and the save. A modern preset is still controls and presentation only.
- **Code.** `GameplayMode`, `ModeError`, `FeaturePolicy` and `FeatureId` are removed from `cotoroid-resources`. The `gameplay_mode` configuration key is gone: a configuration file that still has it loads, and the key is ignored. `doctor` and the install records no longer report a gameplay mode. `RestRefusal::NotInClassic` is renamed `NotInGame` (the old name stays readable through a serde alias; the counter is `not_in_game`).
- **Tests.** The T5 isolation checks of decision 6 stay as written, read as "controls and presentation do not change traces". The future "traces unchanged with a feature compiled in and disabled" check no longer applies.
