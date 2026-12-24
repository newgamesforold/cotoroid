<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Planet travel: the galaxy map and the cutscene modules that follow

Status: **described, and built in ADR-0040 (section 9).** Sections 1 to 8 describe what the original does between choosing a destination on the ship's galaxy map and standing at the destination, as read from game content (k1-patched profile; vanilla has the same bytes for the destination table and for the galaxy-map scripts, with one small difference in the script that leaves the ship). Method: `cotoroid-cli resources read` for the tables and GUI, `ncs run <script> --disasm` for script structure (routine names, global names, integer constants; no script text is kept here), `module scripts`, `content dialogue` and `resources read <dlg> --json` for which conversation ends in which script, KotOR.js for the GUI and the routine bodies. xoreos lists the galaxy-map routines in its function table with no behaviour and reone throws "not implemented" for them (`src/libs/game/script/routine/impl/main.cpp`), so neither says anything. No behaviour description covers travel yet. The destinations, the scripts and the cutscene modules are content; this file names none of them and describes the mechanism only.

## 1. Tables

`planetary.2da` (identical in vanilla and K1CP; one copy in `global.rim`, one in `chitin`). Columns `label name description icon model guitag`. The **row** is the destination number that every galaxy-map routine takes and returns. Each row is one content-defined destination: a story location, the ship itself (never selectable, no GUI tag), and a block of optional downloadable-content destinations whose availability the routine `GetIsLiveContentAvailable` answers (its argument is 1 to 6, one per optional destination). A row's `guitag` names the GUI label the map screen enlarges when the row is selected.

The scripts keep the current and the next destination in plot globals as **codes**, not rows. Two helper functions in the galaxy-map scripts convert row to code (identical tables): the codes step by 5 in the scripts' own order, which is not the row order, and the ship's row converts to an invalid code (-1). A conversation reply never writes the code of an optional destination: the map does, through the console script, when `GetIsLiveContentAvailable` is true. `lockedoutreason` (read by KotOR.js) is not a column of this table.

`galaxymap.gui` (GFF, `gui.bif`) names no script. The save keeps the map in `PARTYTABLE.res` / `GlxyMap`: `GlxyMapNumPnts` (16 in every `PARTYTABLE.res` seen in original saves, most with a non-empty mask), `GlxyMapPlntMsk` (the **available** destinations, one bit per row) and `GlxyMapSelPnt` (the row last passed to `ShowGalaxyMap`, -1 before the first). Selectability is not saved; the console script sets it again on every opening. `cotoroid-save` reads the three fields (`party.rs`). Observed in original saves: some masks also set bits above the table's rows that no row owns (unexplained; the loader keeps the raw value).

## 2. State read and written

The scripts read and write a small set of plot globals, all defined by the content:

| Global (kind) | Meaning |
|---|---|
| current destination (code) | the destination the party is at; written by the map script's default path and by the exit scripts of the cutscene modules |
| future destination (code) | the code chosen on the map |
| story stage | which destinations are open; written by the content, and by the map script at two story branches |
| star-map counter, capture flag, take-off stage | content progress read by the map script to pick a cutscene |
| random-attack flag | the next arrival is the random attack minigame; set by the map script, cleared by its end script |
| first-visit flags, one per destination with an arrival vision | the vision before the first trip there has played |
| final-choice global | picks the approach cutscene of the last destination |
| last-module global | cleared by the map |

Engine state: the per-destination available flag and selectable flag, the selected row (all behind the routines of section 9). Random: one `d100(1)` per default trip (section 5).

## 3. Opening the map

A placeable console on the ship runs a global script on use. By the story stage it marks which destinations are available and selectable (availability persists in the saved mask, selectability is rebuilt on every opening), may remove a journal entry, and calls `ShowGalaxyMap(row of the current destination)`. The GUI shows the available destinations, enlarges the selected one, and on **Accept** (KotOR.js `MenuGalaxyMap.ts`): a destination that is not selectable shows its locked-out reason string if the table has one; the destination already selected shows a fixed "already at that location" string; otherwise it runs the global galaxy-map script with the party leader as owner and closes. (The script name is KotOR.js's choice; the original's GUI file does not name it. A second, older galaxy-map script exists in the data; it reads a global nothing else uses and starts a module that does not exist, so it looks dead.)

The ship also has an older conversation route to the same trips. It is in the data and not read by the GUI route.

## 4. Choosing a destination

The galaxy-map script:

1. Clears the last-module global, reads the selected row (`GetSelectedPlanet()`), converts it to a code and stores it as the future destination, then reads the progress globals.
2. Calls `SetPlanetSelectable` twice (the second makes the current destination selectable again; the first call's argument was not decoded).
3. Adjusts the selectability of one party member around a story branch.
4. Only when the future code is valid and differs from the current one (otherwise nothing starts), takes the **first matching** of a short list of story conditions, each of which writes some progress globals and starts a dedicated cutscene module (with its movies), for example the take-off cutscene of the first departure, an ambush, a capture and the approach to the last destination. If none matches, it runs the **default trip** (section 5) and sets the current destination to the future one.

Departure and arrival movies are chosen from the current and the future destination code by the content.

## 5. The default trip

1. `nRoll := d100(1)` (always drawn, so a seeded stream advances either way).
2. **Vision rule.** If the destination is one of a few that have an arrival vision and its first-visit flag is still false, set the flag and start the vision cutscene module. Its conversation ends in an exit script that, by the current destination, starts a story module or the ship, setting the current destination to the future one.
3. Otherwise, `nRoll > 50`: set the random-attack flag and start the attack minigame module. Its end script clears the flag and starts the ship module, with the current destination set to the future one.
4. Otherwise start the ship module (movies: departure, a hyperspace movie, arrival) and set the current destination to the future one.

So **no destination module is started by the map**. Every trip ends on the ship.

## 6. The cutscene modules and what ends them

Each cutscene module has an area `OnEnter` that starts its conversation; the conversation's last node runs an exit script. Verified with `resources read <dlg> --json`. The exit script of one module starts the next: the take-off and ambush cutscenes lead to the vision rule again and then to the ship; the later story cutscenes lead to their following story module or to the ship, setting the current destination; a cutscene started from a conversation action in a story module leads to a fixed story module and waypoint. Other exit scripts start the escape cutscene, the attack minigame or a crash module. The destination table does not choose these modules; the galaxy-map script and the exit scripts do.

## 7. Arriving at the destination

On the ship, the ramp trigger (then the party selection) ends in an exit script. It clears the on-ship global, puts the player back in the lead (`SetPartyLeader(-1)`, when a count is above 1) and starts, by the current destination code, that destination's arrival module at a waypoint with a per-destination tag. (K1CP's module capsule holds its own copy of this script, different from vanilla's; structure alike. One of its entries names a module that does not exist and the optional destinations' modules are not installed.) The return trip, destination to ship, is another global script (also the rapid-transit script): per destination code it starts the ship module, remembering the last module and location, with ambush spawns for a few destinations. (Not decoded further.)

## 8. Not decoded

The argument of the first `SetPlanetSelectable` in the galaxy-map script (measured only that it is not a row of the table: the core ignores it and counts it); the body of the return-trip script; what sets the star-map counter, the take-off stage 20 and the final-choice global (content); an unused party-member reset loop; why saved masks carry bits above 16.

## 9. What Cotoroid has (ADR-0040) and still lacks

**Built.**

- **State** (`crates/cotoroid-core/src/galaxy.rs`): the available and selectable masks (32 bits over the table's rows, raw), the selected row, the point count and the screen; saved by Cotoroid saves (ADR-0031 amendment 12, content fingerprint v9), carried across module changes, read from an original save's `GlxyMap` (available mask raw, selected row, point count; selectability starts clear; set bits at or above the point count are reported as `party.galaxy_mask_unowned_bits`).
- **Routines:** `ShowGalaxyMap`, `SetPlanetAvailable`, `SetPlanetSelectable`, `GetPlanetAvailable`, `GetPlanetSelectable`, `GetSelectedPlanet`, `GetIsLiveContentAvailable` (true when the optional content's module is installed, ADR-0040 am. 1). A planet number that is not a row of the table changes nothing and answers false, counted per routine.
- **The screen:** `ShowGalaxyMap` opens `PlayContext::GalaxyMap` (a frontend holds the clock with `apply`); `Query::GalaxyMap` gives the planets (row, label, name and description references and text, `guitag`, available, selectable) and the rows `here` (the one the call named) and `selected`.
- **Choosing:** `ChoosePlanet` (refusals `UnknownPlanet`, `NotAvailable`, `NotSelectable`, `AlreadyThere`; the last two are the GUI's two messages) selects the planet, closes the map and runs the global galaxy-map script in the same tick with the party leader as owner; `CancelGalaxyMap` closes the map and runs nothing. The script is named by the engine (the GUI file names none) and is loaded at module load whenever a loaded script calls `ShowGalaxyMap`.
- **Selected row.** `GetSelectedPlanet` is the row of the last Accept (ADR-0040 Context): the galaxy-map script starts nothing when the future destination equals the current one, so it cannot be the row the console passed.
- **Godot:** a placeholder screen (`frontends/godot/scripts/galaxy_map_panel.gd`) and the stepper and adapter calls; no key (the console opens the map).

**Chain on original content** (`module run --from-save` on saves made on the ship, k1-patched profile, content counts only; the console's script run at tick 10 as the player with `--run-script`, test-only; the ramp reached by `--move` to the ramp trigger; `--party-select auto`): a pick opened the map on the destination the console passed, then ran the galaxy-map script, which started the take-off or vision cutscene modules in the order of section 4, each ending through its conversation, back to the (kept) ship module; the walk onto the ramp trigger ran the ramp script, the party selection opened and the automatic answer ran the exit script, which started the destination's arrival module at its waypoint. A pick that rolled above 50 started the attack minigame module, after which no module follows in the core: the attack game is not modelled and its end script never runs.

One call in the galaxy-map script (the first `SetPlanetSelectable`, the one whose argument section 8 could not decode) passes a number that is not a row of the table: the core counts it per pick (`planet number not a row in SetPlanetSelectable`) and ignores it.

**Still lacks.**

- The attack minigame (a pick that rolls above 50 ends there), the older conversation route on the ship, the return trip, the locked-out reason and the fixed "already at that location" string (the frontend words the two refusals itself), and the 3D planet models and animations of the original screen.
- A key to open the map (the content opens it from the console).
- Unimplemented routines met on the ship by this run, not part of the map: `SaveNPCState` (called by a script on every ship load).

## 10. Open questions

The galaxy-map GUI flow of the original (which button runs which script; what the locked-out and "already there" strings show; whether the older conversation route is reachable) has no behaviour description yet. Anything above not stated as built is provisional.
