<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0057: Autosave

- **Title:** The frontend autosaves into three rotating slots at settled moments; a script's `DoSinglePlayerAutoSave` reaches it as an event.
- **Status:** Accepted (2026-11-19).
- **Date:** 2026-11-19
- **Protocol:** Unchanged (v40). `CoreEvent::AutoSaveRequested { tick }` is appended to the `#[non_exhaustive]` `CoreEvent`; no snapshot, command or saved state changes (events are never stored, and pending events make a save `MidStep`), so every existing save still loads. This follows the precedent of ADR-0025 amendment 13 and ADR-0048 decision 5.
- **Relates to:** ADR-0031 decision 8 (saving is a frontend policy).

## Decisions

1. **Autosave is a frontend policy.** The core only reports that content asked for one. `DoSinglePlayerAutoSave` keeps its counter and now also emits `CoreEvent::AutoSaveRequested { tick }`. The core never writes a save, and the host decides when and where.
2. **Triggers.** Area entry (`ModuleChanged`), a script's `AutoSaveRequested`, and the galaxy map opening (`GalaxyMapOpened`). Loading a save triggers nothing.
3. **Only once settled.** A trigger waits until the arrival hooks have run, the loading veil is gone, and none of these holds: a dialogue, a content camera, a movie, a minigame, combat, a dead or ended state, or any screen other than the galaxy map (which stays open for travel).
4. **Three rotating slots.** Named `autosave 1`, `autosave 2`, `autosave 3`, in the configured `cotoroid_saves` folder (the name is passed bare; the tooling places the file). The slot written is the first missing one, else the oldest by modification time.
5. **Continue and Load last save** pick the newest save by time, autosaves included.
6. **Player toggle.** `saves/autosave` in the Godot settings, default on. A headless run (smokes, tooling) never autosaves unless it passes `--autosave=1`, so tests do not fill the saves folder; `--autosave=0` turns it off in a window.

## Consequences

An autosave script call made while the world is unsettled is deferred, not lost, by the frontend. Tools that count events see one new event type; no hash covers it.

## Amendment 1 (2026-11-27): no autosave for a race

The decision is no autosave when the party leaves an area to race or duel. An area entry (`ModuleChanged`) asks for no save when the module entered declares a minigame in its area (`World::minigame_decl`, a swoop track), or when the module left did (coming back from the race). A request still waiting from before is dropped too. The adapter's `area_is_minigame()` answers from the core; the policy keeps whether the current area is a race track, and sets it again on a load. Nothing in the core, the protocol or saves changes. A script's `AutoSaveRequested` in a race area still counts; the minigame gate holds it as before.

Duels need no rule. A duel ring can be inside an ordinary area's module: the duel fades out, takes the companions out of the party and fights there, with no module change (checked headless on a save from the original game). No duel in the content calls `DoSinglePlayerAutoSave`; its only call site is in one other area. A duel never asked for an autosave.

Autosaves of 2026-11-27 showed the case: two in a row in a swoop-race registration area, one on each return from the race track. Smoke: `godot_autosave_race_smoke_passes` (stand-in world).
