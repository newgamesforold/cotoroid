<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0067: Saves in runs, and protocol 51 as the save baseline

- **Title:** The saves of one playthrough have a folder of their own. A save's header names its character and the save it follows. A save keeps short digests of its content. Protocol 51 is the baseline.
- **Status:** Accepted (2026-12-16: a separate folder of saves for each run, the guard of decision 4, and a new save-format baseline made now).
- **Date:** 2026-12-16
- **Protocol:** v51. No command, event or snapshot changes shape.
- **Save schema:** header fields `character` and `parent`, both optional; the content manifest's digests are cut (decision 6).
- **Amends:** ADR-0031 decision 3 (header), ADR-0055 (amendment 7: the baseline), ADR-0058 (autosaves per run), ADR-0061 amendment 3 (where imports go), ADR-0064 amendment 7 (folders).

## Context

Every save of a game was in one folder. All characters shared three autosaves and one quicksave, so a second character's overwrote the first's. "Load last save" after a death could load another character.

## Decision

1. **The folder is the run.** `<cotoroid_saves>/<run>/<name>.cotsav`, one level deep, in both games. The folder's name is the run's name; no index file repeats it. A save straight in the saves folder is in no run ("loose"; the menus say "Unsorted").
2. **A new game's first save makes its folder**, named after the main character (`runs::folder_name`: the save names' characters, others become `_`), or `Unnamed`; `Name 2` and so on when the name is taken, whatever its case. A folder that exists is never taken over. A loaded game goes on in its save's run. One loaded from a loose save makes a run with its next save.
3. **Within a run** are its named saves, three autosaves and the quicksave. The Save page, Load last save and F9 stay in the run. Continue is the newest save of all.
4. **A missing folder is an error.** When the run's folder is gone (renamed or moved outside the game), saving is refused and says to put it back. Making it again would split the run in two. Renaming a run in the game renames the folder, and the running game follows.
5. **Deleting a run** deletes its saves and their sidecars. Other files in the folder stay, and the folder with them.
6. **Short digests.** The manifest keeps the first 16 hex characters of the digest of each program, conversation, template and kit. Each is compared only with the resource of the same name, so 64 bits are enough to see a change. A late save names about 7,000; they do not compress. On a large set of saves: -14% in size. File and payload digests stay whole.
7. **The header says whose save it is.** `character` (name; rows of `classes.2da` with levels) is the main character, also while a companion plays in their place. `parent` is the `payload_sha256` of the save last loaded or written. Nothing is checked against either.
8. **The tools keep loose files.** A bare name (the CLI's save options, Godot's `--quicksave=` and `--load=`) is a loose save, so bots are unchanged. `run/name` is a run's save. The CLI refuses it when a folder of that name is in the working directory too.
9. **Imports of original saves** go to `<character> imported`, or `Imported` when no name is known.
10. **Older saves.** (Removed with the public save baseline, ADR-0068: every save is in its run.) `saves cotoroid sort` lists the loose saves whose character has a name by run (one start line, one run), and moves them with `--apply`: nothing is overwritten, a failure puts everything back. An installed copy does so at its start. A lab's saves are moved by hand.

## Considered and left out

- **Saves stored as changes from another save** (far smaller still, with one full save in ten): one damaged or deleted file takes others with it, and a save could no longer be copied by itself.
- **Areas left behind as blocks shared between saves** (93.9 MB): the same loss for half the gain. Blocks inside each save make it larger (228.8 MB).
- **Dropping dice and random streams of people who are gone:** it would change later rolls.

## Consequences

- A build from before v51 refuses the new saves. Kept CLI builds (the bot's `cli-vNNN`) must be rebuilt before they read a converted save.
- Moving or renaming a run breaks a `run/name` written down elsewhere, not the saves.

## Tests

`native::runs::tests`; `session_save::tests` (runs section); `saves_folders::tests`; `original_saves::tests`; `godot_headless_synthetic_module_pause_menu_log_and_level_up_switch` and `godot_headless_k1cp_pause_menu_saves_and_loads_by_name` (first save, rename while playing, missing folder); `godot_headless_menus_stand_in_world` and the title smoke (menus).
