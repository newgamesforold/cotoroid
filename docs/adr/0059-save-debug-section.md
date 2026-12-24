<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0059: A debug section in every save

- **Title:** Diagnostics leave the saved world. A save carries them in a debug section of their own: a small, fixed set in every save, everything on request, and named entries that an investigation adds.
- **Status:** Accepted (2026-11-22). Built: in a late-game save the Standard section is 470 bytes after a restore and a save is 10.41 MB; a Full capture is 1,845 entries, 0.60 MB.
- **Date:** 2026-11-22
- **Protocol:** v41, with the save-size work (ADR-0055 amendment 2). No separate bump.
- **Save schema:** Changed. The payload gains a `debug` section, and the diagnostic fields are no longer written with the world.
- **Amends:**
  - ADR-0031 decision 2: the exact-restore check leaves the debug section out.
  - ADR-0023 amendment 11: kept worlds save no diagnostics, except in a Full capture.
- **Sources:** the request of 2026-11-22; the survey of diagnostic fields.

## Context

The world carries about thirty diagnostic fields, mostly named `stats`, plus `script.log`, `perception.stats.trace`, `items.stats.container_log` and `transit.stats.entered`. Each was added when one investigation asked for it. The survey found:

- **Saving them is inconsistent.** Most are saved, some are `serde(skip)`, and some are carried across a module change while others are not. Kept worlds save their module-local counters.
- **Gameplay never reads them, with one exception.** `combat.stats.queued` is read by `script/ai_routines.rs`, but only before and after one call, to see whether that call queued an attack. Its value is never carried between ticks, so it may restart from zero.
- **Only the CLI's `module_*` reports and tests read them.** They are not in the snapshot or the determinism hash.
- **They are small.** In the end-game save they come to about 0.33 MB.

The aims:
- a considered debug section rather than whatever was last asked for;
- a small, most useful set in every save;
- a full capture that a future "report an issue" feature switches on;
- room for an investigation's own entries.

## Decision

### 1. What counts as a diagnostic

- A diagnostic is anything no outcome depends on. Gameplay never reads it, and it is outside the snapshot, the determinism hash and `state_hash`.
- `combat.stats.queued` stays a diagnostic: its one gameplay read compares the value before and after a single call.
- The diagnostic fields stay where they are in memory, so the CLI reports and tests are unchanged. They become `serde(skip)` in `World`.
- One registry, `world_save::debug`, names each diagnostic and reads or writes it as a debug entry.
- The new recorders (decision 3) live in `World.debug: DebugState`, which is also `serde(skip)`.

### 2. The save's debug section

- **Where.** The payload body is `{ content, animations, world, driver, debug }`.
- **Entry format.** `debug` maps entry names to `{ version, bytes }`, where `bytes` is the entry's own CSB. A reader skips an entry it does not know, an entry at a version it cannot read, or one that does not decode, and counts it in the restore report. Adding or retiring an entry is therefore not a shared-contract change; only this section's shape is.
- **Exact restore.** The restore checks that the world re-encodes to the same payload, and writes the debug section back exactly as it was read. So a debug entry can never make a restore fail, and the capture level of the next save stays the host's choice.
- **What is read back.** Entries that hold a whole field (the Full tier, and the run history and recent lists of decision 3) are read back into that field. Entries that are views (a log tail, a summary) are not. Counters therefore continue across a resume only when the save was a Full capture; otherwise they count from the load.

### 3. Three tiers

**Standard: in every save, under 32 KB (a test enforces it).** What someone investigating a report needs first:

| Entry | What it holds |
|---|---|
| `run` | The run's history, at most 32 events, oldest dropped first. Each restore records: tick, the save's name (the bare name, never a path), protocol, the writer's build, the save's snapshot hash, the protocol it was migrated from, and the content changes of a bring-forward (kind and resource name). |
| `script.health` | Runs, completions, aborts by kind, the first 20 abort sites, budget hits, calls of unimplemented routines by name, log lines dropped |
| `script.log.tail` | The last 64 script log lines, with their ticks |
| `transit.recent` | The last 16 module entries: module, entry point, tick |
| `commands.refused` | Refused commands: counts by command kind and reason, and the last 16 refusals with their ticks |
| `dialogue.recent` | The last 8 conversations: the conversation, the speaker's tag, start and end ticks, the last entry and reply shown, and how it ended |
| `actions.recent` | The last 64 action-queue events (amendment 1) |

Kept modules save nothing in Standard. A party summary is not an entry, because the save already holds every sheet.

**Full: when the host asks for it.** Every registered diagnostic, as a whole field:
- for the current world, the entries are named `world.<field>`;
- for each kept world, they are named `kept.<module>.<field>`.

That includes the whole script log, the perception trace and the container log, each within its existing cap.

**Custom: an investigation's own entries.**
- An investigation records a value with `World::debug_record(name, value)`, only while the host has switched that name on.
- Entries are named `investigation.<name>`, limited to 256 KB each and 1 MB per save, and are written at any level.
- When the investigation closes, its code and its name are removed.

**The recent-commands option.**
- When switched on, the last 256 commands the world received are kept and saved as `commands.recent`, so a report can be replayed from shortly before the save.
- It is a separate switch, off by default, and off even in a Full capture. A full command history since the load could be very large.

### 4. Privacy

The debug section records nothing a debugger does not need:
- no file paths;
- save names only as the bare name the tooling uses, never a path (2026-11-22);
- no account, machine or user names;
- no text the player typed, apart from what the recent-commands option captures when the player switches it on.

The script log is content's own text, already in the player's install.

### 5. Who chooses

- The choice belongs to the host, through options that are never saved (`settings.debug`, `serde(skip)`):
  - `capture: { Standard, Full }`, Standard by default;
  - `recent_commands: bool`, off by default;
  - `records: BTreeSet<String>`, the custom names switched on.
- **CLI:** `--debug-capture full`, `--debug-commands` and `--debug-record <name>` on the commands that save.
- **Godot:** nothing yet. A later ADR covers the report-issue feature. (Since ADR-0069: a report's save is a Full capture, and the game keeps the recent commands from the start.)
- `saves cotoroid inspect` lists the debug entries, and `size` reports the section on its own line.

### 6. Migration

The protocol 40 to 41 step (ADR-0055 amendment 2) removes the diagnostic fields from every world. The current world's fields become its `world.<field>` entries, since an old save holds no less than a Full capture. Kept worlds' fields are dropped.

## Consequences

- An end-game save is about 0.3 MB smaller by default.
- A new diagnostic is added to the registry or recorded as a custom entry, and needs no save-schema ADR.
- After a Standard save, the CLI's counters count from the load. A run that needs counters across a resume saves with `--debug-capture full`.
- `state_hash` no longer covers the diagnostics, so state hashes from earlier builds do not compare with this one.

## Amendment 1 (2026-11-28): `actions.recent`

- **Status:** Accepted (2026-11-28).
- **Why.** Two saves of 2026-11-28 were black for good. In one, a content script faded the screen out and queued `ActionStartConversation`, and the conversation never came. The save held the queues as they stood but not how they got there, and no counter showed a refused or dropped start. Finding what removed the start meant adding tracing by hand.
- **Decision.**
  - A Standard entry, `actions.recent`: the last 64 events of the action queues (`debug_actions::ACTIONS_CAPACITY`), oldest dropped first. Each event records: tick, the queue's owner and its tag, the action's id, its kind (`Action::kind_name`; `resume_conversation` for `ActionResumeConversation`), and one of these notes:
    - `Queued { by }`: the script that queued it;
    - `Refused { reason, by }`: `not_commandable` or `queue_full`; the action has id 0 because it was never queued;
    - `Started`: it reached the front and was stepped;
    - `Done`: it left the front by itself;
    - `Cleared { how, by }`: `how` is `script` (`ClearAllActions`), `engine` (a clear of the core's own), `play_animation` (`PlayAnimation`'s clear), `entangle`, `steer` or `player_move`; `by` is the script running at the time;
    - `Gone`: it left by any other path, or its owner did.
  - **Only script-queued actions are watched**, through the two queueing functions of the action routines. Actions a player's order or the combat AI queues are not, and neither are `ActionRandomWalk` and `ActionPlayAnimation`, so ambient churn does not push a cutscene's steps out of the list. At most 256 actions are watched at once.
  - **On restore,** the list is read back, and the actions still queued of the watched kinds are watched again. What happens to them after the save is noted too.
  - **Hashes and privacy.** Like the rest of the section, it is outside the snapshot and every hash. It holds ids, kinds, tags and script resrefs only (decision 4).
- **Tooling.**
  - `module run --state-report all` prints every action queue (`state: queue`) and the recent events (`state: action`).
  - `saves cotoroid inspect --actions` prints the same from a save file, without the profile.
- **Measured on that save.** It names the cause in two lines. The content script queues the start, and the same run's `PlayAnimation` clears it.
