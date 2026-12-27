<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0050: The campaign's end is not a game over

- **Title:** `CoreEvent::GameEnded` carries which end it is (`GameEndKind`), told from what the scripts did, and the Godot frontend rolls the credits for the campaign's end and keeps the death screen for a loss
- **Status:** Accepted 2026-11-10 (built and merged before acceptance, at protocol v37). Written 2026-11-04. Amended 2026-12-14 by amendment 1 (KotOR II).
- **Date:** 2026-11-04
- **Protocol:** `PROTOCOL_VERSION` 36 to **37**. One field is added to one event (decision 2). By ADR-0031 decision 5 **v37 refuses every earlier checkpoint, Cotoroid save and recording** (`protocol:36` and older). The world's saved fields, the content fingerprint and the save container do not change.
- **Merge order.** This change merges with a re-tune of scripted runs. The saves made under v36 being refused is therefore expected here, not a regression. The version-neutral hash (`module run --hash-neutral`) is what pins that nothing else moved (decision 7).
- **Amends:** ADR-0041 amendment 1 (`GameEnded`, which until now meant only the turret game's loss). Uses ADR-0049 (where `EndGame` entered the core as a minigame routine).
- **Applies without amending:** ADR-0001 (the core contract), AGENTS.md rule 7 (no story hardcoding).
- **Sources, in rank:** the content (call sites and script structure, below); reference engines not consulted, nothing taken or ported.

## Context

A survey of the routes found that the real ending reached the front end as the game-over screen. The last cutscene areas run a heartbeat script that calls `EndGame(0)` once a plot global is set. The core answers every `EndGame` with `GameEnded { show_gui }`, and `death_screen.gd` shows its error-framed "Load last save" modal for any `GameEnded`. A 30,000-tick run of either ending module ends the game.

### Measured: what tells the ending from a loss

All figures are from the K1CP profile, 12,922 winning scripts decoded, by `cotoroid-cli ncs frequency --scripts-of`, `ncs args --routine EndGame --values 1` and `ncs run SCRIPT --module M --disasm` (structure only; no game text read).

| Question | Measured |
|---|---|
| Scripts that call `EndGame` | 12 (`ncs frequency --scripts-of EndGame`), 14 call sites (`ncs args`) |
| The constant passed | **0 at 5 sites, 1 at 7 sites, not constant at 2.** The ending's script (argument 0) shares 0 with scripts of two unrelated story scenes and with the swoop race's heartbeat (0 after `PlayMovie`); the turret loss passes 1, as do five others. **The parameter does not tell them apart.** |
| Scripts that call `StartCreditSequence` | **2**: one queues a movie, then starts the credits and sets a plot global, in the first ending module; the other starts the credits, sets the global and fades out, in the second. No other script, module or override calls it. |
| Scripts that call `IsCreditSequenceInProgress` | 1: the ending's script, which tests it false and the plot global true before `EndGame(0)` |
| What calls `PlayMovie` | 13 scripts, 55 call sites; the movies are presentation (`QueueMovie` and `PlayMovieQueue` also appear in the ending) |
| The loss, in the turret module | passes 1; no credit routine anywhere near it. A run in `Play` with no input ends with `credit sequence started never`. |
| The ending, in the core before this ADR | `StartCreditSequence` was a counted no-op and `IsCreditSequenceInProgress` always false, so `EndGame(0)` came a heartbeat later (credits started at tick 2,254 and `EndGame` at 2,520 in one ending module; 5,466 and 5,760 in the other). |

So the content does give a way: **an `EndGame` after a script started the credit sequence is the campaign's end; an `EndGame` with none started is a loss.** The two credit-starting scripts are in the two ending modules and nowhere else, and the ending's own script waits on exactly this state. The signal is the routine, not a name or a global, so rule 7 holds: nothing in the engine names a module, a script or a plot global.

## Decision

1. **`GameEndKind`** (new, protocol v37, `#[non_exhaustive]`): `Over` (the default: a loss) and `Credits` (the campaign's end).
2. **`CoreEvent::GameEnded { tick, show_gui, kind }`.** `kind` is new; `tick` and `show_gui` are as before. Sent once, on the first `EndGame`.
3. **Core.** `World::credits_started: Option<Tick>` is set by `StartCreditSequence` (the first call keeps the tick). The routine stays excluded in every other respect: no sequence runs, and `IsCreditSequenceInProgress` is still always false (so the ending's own script reaches `EndGame` promptly, as measured). `World::end_game` reads the field: `Credits` if set, else `Over`. Accessors: `World::game_end_kind()` and `World::credits_started()`. Both fields are host state like `game_ended`: `#[serde(skip)]`, not saved, hashed or in a snapshot (the event is in the stream).
4. **What is rolled.** The core carries no credits. The profile's `credits.2da` (16 rows, columns `label` and `name`, the latter a talk-table reference) is the content: the adapter reads it once per run of the adapter (`crates/cotoroid-frontend/src/credits.rs`, as it reads the other presentation tables) and the frontend resolves each row's text from the attached talk table when the ending screen asks. No credits text is stored, committed or converted.
5. **Godot.** `CotoroidWorld.game_end_kind()` (`""`, `"over"`, `"credits"`) and `credit_lines()`. `death_screen.gd` ignores a `credits` end (it stays for a loss and for a dead player). New `ending_screen.gd`, a kit screen on layer 31: black, the credit lines rolling upward once, then a closing page ("The end.", "Main menu", "Quit to desktop"). Esc, Enter or Space skips the roll; Esc is otherwise swallowed so the pause menu does not open over it; the core's clock is held while it is shown. A profile with no credits table or no text goes straight to the closing page. No load is offered: the title has Load.
6. **Movies and the credits' look are presentation and not built.** The movie the ending queues is not shown by this frontend (`cutscene_skip.gd` already says so), and the original's credits over the final scene are a black roll here. Both are open.
7. **CLI and pins.** `module run` prints `game end: over|credits at tick N; credit sequence started at tick M|never` whenever the game ended or the credits started. Version-neutral hashes (`--hash-neutral`) of runs that never reach `EndGame` do not move, and neither do the turret **win** hashes; the turret **loss** and the two ending runs move because their event stream gained a field.
8. **Known limits.** `credits_started` is not saved, as `game_ended` is not. A Cotoroid save restored in the few seconds between the credit start and the `EndGame` of the same ending would end as a loss. The window is one heartbeat (266 and 294 ticks measured in the two ending modules) and nothing can be saved over the ending screen; if the window is to be closed, the save schema gets a field in a later ADR. No script calls `EndGame` as a loss after starting the credits, so that case is not defined beyond "it is the ending".

## Consequences

- Tests: `crates/cotoroid-core/tests/game_end.rs` (a loss whatever the argument, the ending whatever the argument, the ending told once and later than the start, a credit start alone ends nothing, a game that goes on has no kind); the protocol event round trip carries `kind`; unit tests in `crates/cotoroid-godot` for the credits rows and the stepper's end kind; the Godot smoke `menus_smoke` (`godot_headless_menus_stand_in_world`): a loss shows the death screen only, the ending shows the ending screen only, the roll moves and skips, the closing page's actions, and no credits goes straight to the closing page.
- The playtest bot does not read `GameEnded`; its recordings are refused by the version bump like every other.

## Amendment 1 (2026-12-14): KotOR II's credits are a film

**Problem.** KotOR II never calls `StartCreditSequence`, so decision 3 made its ending a loss: after the last films the player would have seen the death screen.

**Measured** (`k2-patched`): two scripts call `EndGame`, both with 0. One is the ending's; just before it, another script queues the closing films, the credits film last. The other belongs to a demo and nothing runs it. The script header describes the argument as whether to show the death screen, and the call as a return to the start screen. The table `credits.2da` is the first game's, left over.

**Decision.**

1. A trait, `GameTraits::credits_are_a_film` (`specs/games.md`): KotOR I no, KotOR II yes.
2. Where it holds, `EndGame` with 0 is `GameEndKind::Credits`, and with anything else `Over`. KotOR I keeps decision 3, because some of its losses pass 0 as well.
3. Where it holds, the adapter reads no credit rows, so the ending screen waits for the films and goes straight to its closing page.
4. `World` keeps the kind with the tick of the end, so the two cannot disagree. Neither is saved, as before.

The protocol's types do not change, only what `Credits` may follow; no save or recording is refused.

**Tests.** `game_end::where_the_credits_are_a_film_an_end_without_the_screen_is_the_campaigns_end`, `credits::tests::a_game_whose_credits_are_a_film_has_no_rows`.
