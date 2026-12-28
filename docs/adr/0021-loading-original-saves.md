<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0021: Loading original saves into the core

- **Title:** A world started from an original KotOR I save: the content load of `LASTMODULE` with the save laid over it, the load report, the core's dependency on `cotoroid-save`, and the start record in the replay header
- **Status:** Accepted (2026-10-22; the choices on spawn scripts and load events are provisional). Amended 2026-10-23 by ADR-0025 amendment 1: the player's pack (`INVENTORY.res`) and equipment are applied instead of counted; creature and container item lists were already read by the module load. Amended 2026-10-23 by ADR-0026: effects, the derived view, feats, skills, saving throws and experience.
- **Date:** 2026-10-22
- **Amends:** ADR-0017 decision 3 (the replay header records the start; decision 5 below), ADR-0019 decision 2 (its sentence "`cotoroid-core` and `cotoroid-save` do not depend on each other" is replaced by decision 4 below). ADR-0008 is not amended: the reader contract is unchanged; this ADR adds an in-memory image read through it. ADR-0010 is not amended: handles, the entity descriptor and the protocol (v7) are unchanged.
- **Builds on:** ADR-0008 (the original save reader and its untrusted-input policy), ADR-0010 (module worlds, handle order), ADR-0012 (script state, the tick-1 load events), ADR-0018 (dialogue), ADR-0019 (one sheet type), ADR-0020 (open and lock state).
- **Spec:** `specs/saves.md` section 12 (the field-by-field table, the observations behind each rule).

## Context

`cotoroid-save` reads every part of an original save folder (ADR-0008), and a local index covers a set of original saves. Nothing turned a save into a running world, and PLAN §7 Phase 2's exit still needs saves of the first module to load into the core.

A structural probe of four saves of the first module (labels, types and counts only; `specs/saves.md` section 12.1) found:

- the `LASTMODULE` archive's `git` holds **complete object structs** with no template reference: no `TemplateResRef` on any creature, door, placeable, waypoint, trigger or sound (hundreds of inline objects in a save). The content loader's GIT view requires the field;
- the saved module IFO's `Mod_PlayerList[0]` is a complete creature struct with `XPosition`..`ZOrientation`, `ClassList`, the hit-point fields, `SWVarTable` and the hook fields;
- every saved creature carries `CreatnScrptFird`;
- the module IFO and the GIT root each carry an `SWVarTable`; the IFO also carries `EventQueue` (1 or 2 entries) and `Mod_Tokens`;
- the saved player's `CurrentHitPoints` is not its current hit points: `MaxHitPoints + CurrentHitPoints - HitPoints` equals `PregameCurrent` in all four saves, as KotOR.js `ModuleCreature.getHP` computes it.

KotOR.js loads an original save into a running module (`src/engine/SaveGame.ts` `Load`, `src/module/Module.ts` `setFromIFO(ifo, isLoadingSave)`, `src/GameState.ts` `runSpawnScripts = !isLoadingSave`); xoreos reads only the player's position and the module name (`src/engines/kotorbase/savedgame.cpp`); reone has no reader for original saves (commits in `docs/UPSTREAM.md`). Nothing is ported; the rules below cite them.

## Decision

1. **The base.** A save start is the content load of the save's `LASTMODULE` through the same module load as a content start (`module::load_module_overlaid`, called by `saveload::load_from_save`), so scripts, the scheduler, dialogue and interaction behave as they do there. The caller makes the module current first, as for a content start. The save replaces these parts of the content load and nothing else:

   | Save part | Replaces |
   |---|---|
   | `LASTMODULE` archive: the `git` | the content GIT: every object, its position, facing, hit points, open and lock state, hooks, conversation and `SWVarTable` locals. The saved area (the `git` entry's name) replaces the IFO's entry area; it must be an area of the content module |
   | its `Module.ifo` `Mod_PlayerList[0]` | the player spec of ADR-0019: the player's sheet, position, facing and appearance |
   | its `Module.ifo` `SWVarTable` | the module's locals |
   | its `git` root `SWVarTable` | the area's locals |
   | `GLOBALVARS.res` | the default globals of the catalogue (`globalcat.2da`) |
   | `PARTYTABLE.res` `JNL_Entries` | the empty journal |
   | `pifo.ifo` `Mod_PlayerList[0]` | the player, only when the save has no `LASTMODULE` archive |

   The content's `module.ifo` (hooks, tag, area list) and `.are` (name, tag, hooks) stay; the saved ARE is counted, not applied. Rooms, walkmeshes, templates of nothing (saved objects are inline), models and conversations come from the profile as in a content start.

2. **The overlays.**
   - **Global variables.** Every saved boolean, number and string whose lower-cased name the catalogue declares for that type takes the saved value; a number's byte is read as signed, as `SetGlobalNumber` stores it (ADR-0012). A saved name the catalogue does not declare, or an unnamed one, is counted. Catalogue names the save lacks keep their default and are counted (`defaults_kept`; 1 on the K1CP profile, 0 on vanilla, for every probed save: the K1CP catalogue has one more boolean). Locations have no store in the core and are counted.
   - **`PARTYTABLE.res`.** Journal states go into the quest state by lower-cased plot id (a repeated id: the later wins, counted; an empty one: skipped, counted). `PT_GOLD`, `PT_XP_POOL` and the player's `Experience` are stored in `World::party_record()` (`PartyRecord`); no routine reads them yet (no gold or experience system; Phase 3). Party members and available companions are **counted, not spawned**; the party is Phase 3. Every other list (galaxy map, Pazaak, tutorial bits, message rings, cost multipliers, AI and follow state) is counted.
   - **The saved GIT and IFO.** The saved GIT is **authoritative**: its objects are the world's objects, in ADR-0010's handle order (the player first, then kind order, then list order). A saved object without a template field gets an empty one so the GIT view reads it as "no template", and its own struct is its blueprint (`saveload::inline_template`; models, the creature sheet, interaction data, hooks and locals all come from it through the existing code). An object the view still cannot read (a missing position, a mistyped field) and a root field of the wrong type are dropped and counted. Objects are compared with the content GIT by kind and lower-cased tag (the instance's tag, else the content template's), as a multiset: equal positions pair first, the rest pair in list order and count as moved. **An object only in the save is spawned; an object only in the content is not** (it was destroyed, or never created in that playthrough). Open and lock state changes are counted. Object local variables come from `SWVarTable` (the reader of ADR-0012: booleans 0 to 95, numbers 0 to 7); `VarTable` entries are counted.
   - **The player.** `Mod_PlayerList[0]` of the saved module IFO goes through ADR-0019's one sheet type: `CreatureSheet::from_utc(None, Some(struct))`, then the classes from the reader's `PlayerSummary` (`ClassLevel` mapped to `(class, level)`, `from_class_list`; a disagreement with the struct's own list is counted, the summary wins), origin `SheetOrigin::Save`. Its position and facing replace the entry point and are snapped to the walkmesh like it; its `Appearance_Type` gives the model and head through the creature resolution. `pifo.ifo` is used only when the save has no `LASTMODULE` archive; with both, the module IFO wins and a disagreement is counted. The player's hooks, actions, effects, feats, skills and items are counted.
   - **Current hit points.** For every saved creature and the player, current hit points are `MaxHitPoints + CurrentHitPoints - HitPoints` when all three are present (KotOR.js `getHP`, subrace none; the data above), applied to the sheet after the load; a disagreement with `PregameCurrent` is counted (0 in the saves probed). Content starts are unchanged.
   - **Load events.** The tick-1 load events of ADR-0012 section 4 are queued as for a content start: module load, client enter, area enter (KotOR.js runs `Mod_OnModLoad`, `Mod_OnClientEntr` and the area's `OnEnter` on a save load). A saved creature whose `CreatnScrptFird` is set does **not** get its `OnSpawn` (it ran its creation script before the save); a creature without the flag does (KotOR.js skips every spawn script on a save load; the flag is the save's own record). Heartbeats start as in a content start.
   - **No saved module state.** When `SAVEGAME.sav` has no archive for `LASTMODULE` (an autosave), the content GIT and entry point are used and the player comes from `pifo.ifo` (an autosave written while entering the module). With no player anywhere the start is refused.

3. **The load report.** `SaveLoadReport` records, as counts and ids only (never a value, name or text from the save): where the objects came from; saved, content, matched, save-only, content-only, unreadable and moved objects per kind; the player's source, class list and the facts above; each overlay's status (`applied`, `absent`, `failed:<code>`, `scripts-off`) and counts; which locals were applied; the spawn hooks skipped and kept; the hit-point adjustments; and `not_applied`, a map from a stable category name (`ifo.event_queue`, `git.effect_list`, `party.members`, `savegame.companions`, `globals.locations`, ...) to the count of what the save carries that no system reads yet. Nothing is dropped silently. With scripts off, the script overlays are counted under `*.scripts_off`. A save is untrusted input (ADR-0008 §2): nothing here panics (proptest `mutated_saves_never_panic_and_start_deterministically`).
   - **Errors.** Only what makes a start impossible is an error, each with a stable code: from the image (`missing:<file>`, `unreadable:<file>:<code>`, `module-state-unreadable:<code>`, `module-state-incomplete:git`, `digest:<code>`) and from the start (`bad-module-name`, `area-not-in-module`, `no-player`, `module-load:<kind>`); the CLI adds `open:<code>` and `module-not-in-profile`. A missing or failed `GLOBALVARS.res` or `PARTYTABLE.res`, an unreadable saved ARE and unreadable objects are counted gaps.

4. **Where the code lives: the core depends on `cotoroid-save`.** Both are simulation crates (ADR-0001), `cotoroid-save` depends only on `cotoroid-formats` and `cotoroid-resources`, so there is no cycle and the frontend-free rule holds (the architecture conformance test passes). The split:
   - `cotoroid-save` gains `SaveImage` (`state.rs`): everything a start needs, read from an opened `OriginalSave` into memory under the ADR-0008 limits (the content hash, the three GFF views, the `LASTMODULE` archive's IFO, ARE and GIT as GFF, the player summaries, `pifo.ifo`'s player struct, and counts of the rest). All file reading happens there. Synthetic builders for saved module state are in `synthetic_state.rs`.
   - `cotoroid-core` gains `saveload` (`load_from_save`, the report, `RunStart`), which reads the image and the profile's resource stack only. `module.rs` gains one hook, `load_module_overlaid` with an optional `Overlay` (saved GIT, saved area, saved player); `load_module_with_player` calls it with none, so a content start is unchanged (the default-player hashes of a first-module content start, 5,000 ticks, re-run on both profiles: unchanged).

   *Why not an adapter crate:* the start must reach world internals (spawning, sheets, the script state's globals, journal, locals and queue) that only the core can touch without widening its public API, and an adapter would duplicate the typed views. ADR-0019 decision 2's statement that the two crates do not depend on each other is replaced by this decision.

5. **The run header** (amends ADR-0017 decision 3). The header's content-and-rules fields gain **the start**: `RunStart::Content`, or `RunStart::Save { content_hash, module }`, where `content_hash` is the save's folder digest (SHA-256 over the lower-cased file names, sizes and bytes of its files; `cotoroid_save::digest`, the index id's source). The digest does not cover the folder's name or location, so a renamed or moved copy gives the same header, and nothing path-dependent reaches the world, so the same save gives the same hash on any machine (tests `the_same_save_gives_the_same_hash_and_a_renamed_copy_does_too`, and a renamed copy of a first-module save in the local run). A replay refuses to run when the start differs. No header type exists in code yet; the CLI prints `RunStart::header_line()`: `run header: start content` before the player-spec line of a content `module run`, and `run header: start save sha256:<hash> module <module>` for a save start, which prints no player-spec line (the save supplies the player, so `--pc-*` is refused with a reason). The line is not hashed.

6. **Not in scope.** Writing original saves; Cotoroid's own save format and the migration from original saves (Phase 3, a later ADR); the party, companions, inventory, factions, effects, feats, skills, timed events (`EventQueue`), custom tokens and global locations, all of which are counted.

## Consequences

- PLAN §7 Phase 2's exit item (saves of the first module load into the core) is met: the four probed saves start and run 2,000 ticks with the same hash twice each, and every complete original save probed starts on both profiles; the one refusal is an incomplete folder (`missing:savegame`).
- A save start of the first module is quiet where a content start plays the opening: the saved creatures already ran their creation scripts, whose hand-offs drive the opening conversation.
- `module run` prints one more header line (`run header: start content`); the hash does not change.
- The saved GIT is read twice in memory (once made readable, once compared); the largest saved GIT seen is about 3 MB, so the cost is a fraction of the module load (the whole index starts in 20 s in a release build).
- Every count in `not_applied` is a work list for Phase 3 (party, inventory, effects, factions, timed events).

## Alternatives considered

- **Lay the saved objects over the content objects** (match each saved object to a content one and copy fields). Rejected: saved objects carry no template reference, objects are created and destroyed in play, and the saved struct is complete; matching by tag is ambiguous for repeated tags. The comparison is kept as a report only.
- **Look up a content template for each saved object by tag.** Rejected for the same ambiguity, and because the saved struct already holds every template field.
- **Skip every `OnSpawn`, as KotOR.js does.** Rejected in favour of the save's own `CreatnScrptFird` flag, which says per creature whether its creation script ran; on the four probed saves the two agree (every queued `OnSpawn` belonged to a creature with the flag set: 24, 6, 2 and 1 skipped, none kept).
- **Fire no load events on a save start.** Rejected: KotOR.js runs the module-load, client-enter and area-enter scripts on a save load, and content scripts guard re-entry with globals and locals the save restores.
- **Read the folder inside the core.** Rejected: the core would repeat the reader's size checks; `SaveImage` keeps all reading in the crate that owns the untrusted-input policy.
- **Mix the save's digest into the determinism hash.** Rejected: the hash covers events and the snapshot, and the header carries the start, as for the player spec (ADR-0019 decision 3).

## Amendment (2026-12-12, measured in original saves): worn items of the saved player, and the check of the maximums

- The items an original save's player wears are switched on after its saved effects are applied, in both games. Before, they gave nothing.
- Every load compares the saved maximums with the derived ones and reports the counts (`specs/saves.md` 12.5). The comparison changes nothing in the world.
- **Test:** `saved_items::what_the_saved_player_wears_gives_its_properties`.

## Amendment (2026-12-24, measured in original saves of both games): objects go on with what they were doing

- **Why.** Decision 6 left the `ActionList` of the saved objects and the `EventQueue` out. The saved locals were applied all the same. Ambient scripts mark a creature busy in a local, queue an animation, and queue the command that clears the mark; others queue gestures and, last, the command that queues the next round. With the mark and without the queue the creature stood idle for good. About half the creatures of the KotOR I saves measured, and a sixth of KotOR II's, have a queue.
- **Decision.** The queues of the saved creatures, doors and placeables go back on their objects, and `DelayCommand` work of the module's `EventQueue` goes back in the scheduler, before tick 1 (`crates/cotoroid-core/src/saveload/queues.rs`; the layout and the mapping are in `specs/saves.md` 12.6). The scripts they go on in are loaded with the module's own.
- **A command resumes only in the same code.** The save carries the script's code. A command becomes a continuation when the profile's script of that name has that very code, the rule every continuation follows; otherwise it is counted and left out. Running the save's own copy was rejected: a Cotoroid save made afterwards names its programs and could not find that one.
- **Starts anew.** The save holds the length of an animation or a wait, not what is left, so each starts from its beginning.
- **Left out, and counted:** the queues of party members, of the dead and of companions off the map, fights and casts (the creatures' scripts start them again), commands with an effect on their stack, and the few kinds with no action of ours.
- **Tests.** `saved_queues`.

## Amendment (2026-12-27): the hero's name, and the party of a save with no state for its module

- **Status:** Accepted, both games. No protocol or save-schema change: the name uses the sheet's existing field (ADR-0044), which a Cotoroid save has had since then. What a KotOR II save looks like here is from the behaviour description and synthetic tests; no original one was tried.
- **What was wrong.** The name of the main character was only ever set by character creation, so whoever came from an original save was "Unnamed" on every page and in every line that uses the name. And the companions were only built when the save had a state for its last module. An autosave written on the way into a module has none: the party's table listed them, and nobody stood there.
- **The name.** It is the text of `FirstName` and `LastName` of the player's creature, from whichever file the player comes (the module's info or `pifo.ifo`). The page, `GetName` and the name tokens read it from the sheet. In KotOR II, where that creature has no name, `PT_PCNAME` is used.
- **A companion in the hero's place (KotOR II).** `PlayerCreated` 0, or in either game a `FirstName` that is a line of the talk table, says the creature is not one the player made. It is named as any other creature is, `PT_PCNAME` is not given to it, and the name tokens stay unresolved while it is there.
- **The party enters with the player.** With no state for the module, the members' creatures are appended to the content's creatures and stand beside the player at the entry point, where a module change puts followers; whoever leads stands at the entry point itself, and an active puppet beside its owner. Where their structs say they stood is a place in the module they left. Those who wait go to the table as with any save. The content's own creatures are untouched and run their creation scripts.
- **Left as it was.** An autosave that also has an older state for the module still prefers the player of that state over `pifo.ifo`: which of the two the original trusts is unknown.
- **Report.** `PlayerReport::name` says where the name came from, never the name. `party.members`, `savegame.companions` and `party.pc_name` count only what was left out.
- **Tests.** `save_party_entry`.
