<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Original save games

Area: formats and saves
Games: KotOR I partial (layout Confirmed, module-transition persistence Provisional), KotOR II partial (party-table layout and list sizes Confirmed; additions, folders and identity Provisional)
Last reviewed: 2026-12-27

A save game of the original games is a folder with a few files. This page describes the layout only: which files exist, what container each is, which records they hold and how the games differ. It never describes what a save contains. It also covers what the engine keeps when the player leaves a module, and how the player's identity is stored. Downloaded saves are untrusted input; every size and count below is something a reader must check against the real file length before allocating.

Related pages: [gff.md](gff.md), [resources.md](resources.md), [dialogue-files.md](dialogue-files.md) (the journal file), [../scripts-dialogue/action-queue.md](../scripts-dialogue/action-queue.md), [../scripts-dialogue/script-vm.md](../scripts-dialogue/script-vm.md), [../world-ai/modules-and-areas.md](../world-ai/modules-and-areas.md), [../presentation/visual-effects.md](../presentation/visual-effects.md) (which objects keep looks).

## Summary

- A save is a folder named `<6 digits> - <name>`. It holds a summary (`savenfo.res`), global variables (`GLOBALVARS.res`), the party table (`PARTYTABLE.res`), a big archive (`SAVEGAME.sav`) and a thumbnail.
- `SAVEGAME.sav` is an ERF archive. Inside it are one archive per visited module, an inventory, a faction table and the companion creatures. Each module archive holds that module's state: its info, its area and its object list.
- Global variables are stored as name catalogues plus packed value arrays matched by position.
- Leaving a module saves its pending timed work, effects and queued actions if the module is on the keep list, and loads them again on return.
- The main character is stored in the info of the module the game was last in, and optionally as a creature file of its own.
- KotOR II keeps the same layout. It adds fields and slots (twelve companions, puppets, pools, influence) and changes some sizes.

## KotOR I

### The folder

Name rule: six digits, a space, a dash, a space, then `QUICKSAVE`, `AUTOSAVE` or `Game<n>`. The number is a slot number. The quick save has slot 0 and the autosave slot 1. A numbered save `Game<n>` has slot `n + 1`.

| File | Container | Role |
| --- | --- | --- |
| `savenfo.res` | GFF, tag `NFO ` | The summary the load screen shows. |
| `GLOBALVARS.res` | GFF, tag `GVT ` | Global variables. |
| `PARTYTABLE.res` | GFF, tag `PT  ` (two trailing spaces) | Party, credits, experience, journal, galaxy map, card game. |
| `SAVEGAME.sav` | ERF, signature `MOD `, version `V1.0` | Module and creature state. |
| `Screen.tga` | TGA | Thumbnail, spelled with a capital S. |
| `pifo.ifo` | GFF, tag `IFO ` | The player creature template. Present in autosaves only. |

Rules:

- File names are matched without regard to case on read. A writer uses the spellings above.
- An autosave has `pifo.ifo` instead of a thumbnail. Its summary has extra fields (below).
- A folder can lack files. A folder with only a summary and a thumbnail exists; the game's listing does not offer it because `SAVEGAME.sav` is missing. A reader returns "incomplete", not a failure.
- The `saves` folder can hold other files next to the slot folders (for example a cloud-sync note). Only directories are candidates.
- Slot folders are directories with no sub-directories inside.

Status: Confirmed (original saves: structure compared; reference engine KotOR.js `002dfe03`, xoreos `6774724d`).

### `savenfo.res`

Root struct id `0xFFFFFFFF`, GFF `V3.2`. Look fields up by label, never by position.

| Label | Type | Meaning |
| --- | --- | --- |
| `AREANAME` | CExoString | Display name of the area. |
| `LASTMODULE` | CExoString | Module the game is in. Mixed case; lower-case it at the load boundary. It names the module archive inside `SAVEGAME.sav`. |
| `TIMEPLAYED` | DWORD | Play time in seconds. |
| `CHEATUSED` | BYTE | A flag. |
| `SAVEGAMENAME` | CExoString | The player's name for the save. Absent in an autosave. |
| `GAMEPLAYHINT`, `STORYHINT` | BYTE | Load-screen hint numbers. |
| `LIVE1` to `LIVE6`, `LIVECONTENT` | CExoString, BYTE | Leftovers from a console online service. |
| `PORTRAIT0` | CResRef | Portrait of the main character. |
| `PORTRAIT1`, `PORTRAIT2` | CResRef | Portraits of the party members, present only when the party has them. |

An autosave carries instead `PCAUTOSAVE` (BYTE), `SCREENSHOT` (CExoString, a loading-screen name used in place of the thumbnail) and `AUTOSAVEPARAMS` (struct). `AUTOSAVEPARAMS` looks like the state of the module change that made the game autosave: music, movies, the start waypoint, a time stamp (day, hour, month, millisecond, minute, second, year, pause day, pause time) and a nested `STATUSSUMMARY` struct of pending status-bar items. The autosave's module archive may be missing from `SAVEGAME.sav` because the save is written while the game is entering that module.

Status: Confirmed for the labels and types (original saves). The meaning of the autosave fields is Provisional (inferred from their names and from where the module archive sits).

### `PARTYTABLE.res`

All shipped saves have the same field order. List members use struct id 0. Some labels are cut to 16 bytes (the GFF label limit), such as `PT_CONTROLLED_NP` and `PT_COST_MULT_LIS`.

| Label | Type | Notes |
| --- | --- | --- |
| `PT_GOLD` | DWORD | Credits. |
| `PT_XP_POOL` | INT | Experience pool. |
| `PT_PLAYEDSECONDS` | DWORD | A second copy of play time. |
| `PT_CONTROLLED_NP` | INT | Which companion is under direct control; a negative value means the main character. |
| `PT_SOLOMODE`, `PT_CHEAT_USED` | BYTE | Flags. |
| `PT_NUM_MEMBERS` | BYTE | Equals the length of `PT_MEMBERS`. |
| `PT_MEMBERS` | List | Party members other than the main character: `PT_MEMBER_ID` (INT, an index into the companion slots), `PT_IS_LEADER` (BYTE). The main character is not listed. |
| `PT_AVAIL_NPCS` | List of 9 | One per companion slot: `PT_NPC_AVAIL`, `PT_NPC_SELECT` (BYTE). |
| `PT_AISTATE`, `PT_FOLLOWSTATE` | INT | Party AI mode. |
| `GlxyMap` | Struct | `GlxyMapNumPnts`, `GlxyMapPlntMsk` (planet bit mask, bit i = planet i), `GlxyMapSelPnt`. |
| `PT_PAZAAKCARDS` | List of 19 | `PT_PAZAAKCOUNT`. The type is INT in the first 18 entries and BYTE in the last. A reader accepts either integer type per entry. |
| `PT_PAZSIDELIST` | List of 10 | `PT_PAZSIDECARD` (INT). |
| `PT_TUT_WND_SHOWN` | VOID, 6 bytes | One bit per tutorial window, least significant bit first. |
| `PT_LAST_GUI_PNL` | INT | |
| `PT_FB_MSG_LIST` | List, up to 64 | Feedback ring buffer: message, colour, type. |
| `PT_DLG_MSG_LIST` | List, up to 64 | Conversation log ring buffer: speaker, message. |
| `PT_COST_MULT_LIS` | List of 92 | A float per entry. |
| `JNL_SortOrder` | INT | |
| `JNL_Entries` | List, up to 63 | `JNL_PlotID` (CExoString), `JNL_State` (INT), `JNL_Date`, `JNL_Time` (DWORD). |

The main character's level and class are not in this file; they are in the player creature (see "The player").

Status: Confirmed for the labels, types and counts (original saves). Bit order of `PT_TUT_WND_SHOWN` is Provisional (reference engine KotOR.js `002dfe03` only).

### `GLOBALVARS.res`

The file holds four catalogues of names and four value fields. Names and values are matched by position.

| Catalogue (list of structs with one `Name`) | Value field | Packing |
| --- | --- | --- |
| `CatBoolean` | `ValBoolean` (VOID) | A bit array, most significant bit first: boolean `i` is bit `7 - (i mod 8)` of byte `i div 8`. The length is `floor(n / 8) + 1` bytes. |
| `CatNumber` | `ValNumber` (VOID) | One unsigned byte per number. |
| `CatLocation` | `ValLocation` (VOID) | 100 fixed records of 24 bytes each: six little-endian floats (a position, then an orientation vector). Only the first slots named by the catalogue mean anything; the rest is zero. |
| `CatString` | `ValString` (List of structs with one `String`) | One string per name. |

The catalogue is the game's own declaration list, not a per-save list. The same names in the same order appear in every save of a game version, and names are unique when compared without regard to case. Lower-case names for lookup.

Evidence for the packing: the last boolean byte has only its top bit used in every compared save, which contradicts least-significant-first. The last-byte rule is ambiguous when the count is an exact multiple of 8 (`floor(n/8)+1` or `ceil(n/8)`); a tolerant reader accepts at least `ceil(n/8)` bytes. The location record is six floats because the last three always form a unit-length vector; a four-float reading fails that test.

A KotOR.js writer (`002dfe03`) uses least-significant-first for booleans; its reader uses most-significant-first. The original files agree with the reader.

Status: Confirmed (original saves).

### `SAVEGAME.sav`

An ERF archive, signature `MOD ` (a reader should also accept `ERF `, `SAV ` and `HAK `), version `V1.0`. Its little-endian header is 160 bytes: signature, version, language count, localized-string size, entry count, three offsets (localized strings, key list, resource list), build year and day, a description reference and 116 reserved bytes. After it come:

- the key list: 24 bytes per entry (a 16-byte name, a 4-byte resource id, a 2-byte type, 2 unused bytes);
- the resource list: 8 bytes per entry (offset, size).

In shipped saves: language count and localized-string size are zero, the key list starts at offset 160, the resource list at `160 + 24 * n`, resource ids run from 0, offsets are contiguous in key order, nothing lies between or after the resources, and no (name, type) pair repeats. Key names are mixed case; match them without regard to case.

The top level holds:

| Entry | Type id | Container | Holds |
| --- | --- | --- | --- |
| `<module name>` | 2057 (`sav`) | ERF | One per module the game has kept (below). |
| `INVENTORY` | 0 (`res`) | GFF, tag `INV ` | The party's shared items. |
| `REPUTE` | 2038 (`fac`) | GFF, tag `FAC ` | The faction table. |
| `AVAILNPC0` to `AVAILNPC8` | 2027 (`utc`) | GFF, tag `UTC ` | One creature per companion slot that has been recruited. |
| `PC` | 2027 (`utc`) | GFF, tag `UTC ` | The main character. Optional. |

No other types occur and there are no directories.

Status: Confirmed (original saves; xoreos `6774724d` reads the module entry and its info).

### Module archives inside `SAVEGAME.sav`

Each `<module name>.sav` entry is itself an ERF with the same header rules, and holds exactly three entries:

| Entry | Type | Holds |
| --- | --- | --- |
| `Module` | 2014 (`ifo`) | The module's info and runtime state: event queue, variables, tokens, the player list, a creature list. |
| `<area name>` | 2012 (`are`) | The area's static info. |
| `<area name>` | 2023 (`git`) | The area's object lists, complete: every creature, door, placeable, trigger, waypoint, sound and camera as a full struct, with its position, variables, effects and queued actions. |

The area name in the inner entries is the same for the `are` and the `git` and differs from the name of the enclosing entry. The saved object lists are complete structs and do not refer back to templates. The order of the saved lists is not the order of the content's lists for repeated tags.

The module `ifo` has a root that includes an event queue list (each entry: caller id, object id, day, time, event id, event data), a variable table, a token list and the player list. A save flag is set.

A creature's hit points are described by three fields (maximum, current and a base); the stored current value excludes bonuses, and the value in play is `max + current - base`. Status: Provisional (reference engine KotOR.js `002dfe03`; original saves agree for the player).

A reader opens nested archives only when the entry is of type 2057, only to a nesting depth of two, and only after checking every header-derived size against the real length.

Status: Confirmed (original saves).

### Lasting looks in an object's effect list

A visual effect or a beam that lasts is an entry of the `EffectList` of the object it is on, like any other effect.

- A visual effect has `Type` 30. The first integer of its `IntList` is the row of the visual-effects table.
- A beam has `Type` 32 and is stored on its target. Its integers are the table row and then the body part it starts at. The first entry of its `ObjectList` is the `ObjectId` of the object it starts from.
- Each beam is stored twice under one `Id`: beside the entry of type 32 stands one of type 30 with `SkipOnLoad` set. A reader that ignores `SkipOnLoad` gets every beam twice.
- A permanent visual effect of its own on a placeable has `SkipOnLoad` clear. A timed one on a creature has it set. No door and no creature with a permanent visual effect of its own was among the KotOR I objects checked, so neither is checked.

Status: Confirmed (original saves). What the third integer of a beam means is Unknown.

### What persists across a module transition

A script leaves a module with `StartNewModule` (for a different module or for the current one). This is what the player can observe of the transition and of what a save keeps. Each item carries its own status.

| # | Behaviour | Status | Evidence kind |
| --- | --- | --- | --- |
| 1 | The call asks for a transition and returns; the calling script keeps running. Work already due in that tick (a zero-delay `DelayCommand` or `AssignCommand`) still runs before the module is torn down. Work due later is not lost at that moment. | Provisional | behaviour description |
| 2 | A table, `modulesave.2da`, has one row per module with the columns `modulename`, `includeinsave`, `savegroup` and `deletesavegrouponenter`. `includeinsave` 1 means the game keeps the module's state; 0 means it does not (mini-games and cutscene modules). A module missing from the table is kept. | Provisional | behaviour description |
| 3 | Leaving a kept module writes its state into its module archive: pending timed work, object lists with queued actions, and timed effects. | Provisional | behaviour description |
| 4 | Leaving a module that is not kept writes nothing; its delayed work is gone. | Provisional | behaviour description |
| 5 | Timed work of a module the player has left never runs while the player is in another module. | Provisional | behaviour description |
| 6 | Entering a module: a non-empty `deletesavegrouponenter` first deletes every kept archive with the same `savegroup`. Then a kept module with an archive loads from it, with its timed work; otherwise it loads fresh from content. | Provisional | behaviour description |
| 7 | A transition carries the game clock forward; it is not reset from the saved state (loading a save from the menu does reset it). Restored timed work keeps its absolute deadline: work that fell due while away runs soon after entry, and later work runs at its deadline. | Confirmed for module-, area- and creature-targeted work in one bounded KotOR I play check; Provisional otherwise | original play (KotOR I); behaviour description |
| 8 | Queued actions of creatures, doors, placeables and triggers, including waits, are saved on leaving a kept module and restored on return. A wait keeps its absolute deadline rather than its remaining time. | Confirmed for a creature's wait in one bounded KotOR I play check; Provisional otherwise | original play (KotOR I); behaviour description |
| 9 | A returning creature starts a fresh heartbeat cycle; missed heartbeats are not replayed. Module and area heartbeats also restart on entry. | Provisional | behaviour description |
| 10 | A timed effect keeps its saved expiry. One that expired while the player was away is gone soon after return. | Provisional | behaviour description |
| 11 | Timed work whose target no longer exists after loading is dropped without running. | Provisional | behaviour description |
| 12 | Saving the game stores every kept module's state, including modules visited earlier and not current. A non-current module's pending work is what it held when the player left. | Provisional | behaviour description |
| 13 | Calling the routine with the current module's name behaves like any other transition: a kept module saves and reloads its state, an unkept one reloads fresh. | Provisional | behaviour description |

Unknown: whether timed work aimed at the player behaves like the rest after a return; whether the player's identity is continuous across a return; the same-module and unkept-module cases in live play.

### Queued actions and timed work

Status: Confirmed for both games (original saves), unless a line says otherwise. Field names are spelled as the files have them.

An object's queue is its `ActionList`, front first. Each entry has `ActionId`, `GroupActionId`, `NumParams` and `Paramaters`, a list of `Type` and `Value`: type 1 integer, 2 float, 3 object, 4 string, 5 script situation. One order of a script can be several entries, which then share a group number.

| `ActionId` | Action | Parameters |
| --- | --- | --- |
| 1 | Move | Position (three floats), area, object to reach, flags (1 run, 4 forced, 8 set on every random-walk step seen; other bits also occur), range, a value always 0 in the saves read, time limit in seconds, then four values not identified. |
| 6 | Animation | Number, speed, seconds, and a flag that is 0 at the front of the queue and 1 behind it. |
| 17 | Range check after a move, in the move's group | Object, run, two ranges, then one or three values not identified. |
| 30 | Wait | Seconds asked for. The file has neither the time left nor a deadline. |
| 37 | Script command | One script situation. |
| 45 | Random walk | Home position and area. In its group there is usually a wait of 3 seconds before it and, before that, the step being walked; either can be absent. |
| 62 | Bark string (KotOR II; not seen in a KotOR I save) | Number of the line. |

An animation number of 10000 or more is the engine's own number for the pose, neither the script constant nor a row of `animations.2da`. In KotOR II lower numbers also occur; they fit the rows that script constants from 10000 up name (constant minus 10000; Provisional).

Timed script work (`DelayCommand`) is in the `EventQueue` of the module's `ifo`: `EventId` 1, `CallerId`, `ObjectId`, the due time as `Day` (game day) and `Time` (milliseconds into the day), and a script situation. The time of the save is `Mod_PauseDay` and `Mod_PauseTime`; a game day lasts 24 times `Mod_MinPerHour` real minutes.

A script situation holds the script's `Name`, its `Code` (the compiled file without its 13-byte header), `InstructionPtr` (where the command goes on, counted from the start of `Code`) and `Stack`: the script's globals, then the locals the command kept. A command that kept nothing has no list.

Not every kind of action has been identified.

### Player identity

Provisional (behaviour description; not observed in play or saves) unless a bullet says otherwise.

- "Main character" means the protagonist made at the start of the playthrough; "controlled creature" means the party member the player drives.
- When leadership passes from the main character to a companion in the usual way, only that companion answers true to the script query for player control.
- The query for the first player keeps answering with the main character after that change. With no resolvable first player it answers with the invalid object.
- An enabled ordinary area trigger (not a trap or a transition) runs its enter script once for each creature that crosses, without filtering to the leader. Inside the script the player-control query is true only for the controlled leader.
- Where the player is stored: the `Mod_PlayerList` of the info of the module the game was last in, in the module archive named by `LASTMODULE`. It has one creature, with its class list. An optional `PC` creature file holds the main character too, and an autosave's `pifo.ifo` holds the template. Which of these the engine trusts when they disagree is Unknown.
- The main character's name is plain text in `FirstName` of the creature in the player list, in the module's info and in `pifo.ifo` alike, with no string reference. A companion's is a string reference. Confirmed (original saves).
- `PT_CONTROLLED_NP` records the controlled companion's slot.

## KotOR II

### Same as KotOR I

- Folder name rule, the files, the containers and the ERF layout. Status: Provisional (behaviour description).
- Module archives with `Module`, area and object entries, and the module-transition behaviour of items 9 to 12 above (a returning creature restarts its heartbeat, a timed effect keeps its expiry, the keep table gates what is written, restored timed work follows the live clock, queued actions return with the module). Status: Provisional (behaviour description). A live round trip has not been run on this game.

### Lasting looks in an object's effect list (KotOR II)

A visual effect has `Type` 30 and a beam `Type` 32, and a beam is stored twice under one `Id`, once as type 30 with `SkipOnLoad` set. Permanent visual effects of their own on creatures, placeables and doors have `SkipOnLoad` clear; timed ones on creatures have it set. Status: Confirmed (original saves). That the second integer of a beam is the body part is not checked. What the first `ObjectList` entry of a beam names is Unknown: in the beams checked it was not found in any object list of the module.

### Where the folders are

Provisional (behaviour description). The default save folder is `saves` next to the game, and a running game stages the module state it is working on in a `currentgame` folder; both names come from the alias section of `swkotor2.ini` and can be redirected there. With cloud saves switched on and a non-zero Steam account number available, anything the game asks of the `saves` folder goes to `cloudsaves/<account number>/` instead; with the setting off, or no account number, it falls back to the local folder. Slot folders follow the same name rule and hold the summary, the party table, the big archive and an optional screenshot. KotOR I was not checked against a cloud setting (Not checked). The time the Steam client syncs the cloud folder is not part of the game and is Unknown.

### `savenfo.res` additions

Provisional (behaviour description). KotOR II adds `PCNAME` (CExoString), `TIMESTAMP` (DWORD64), `REBOOTAUTOSAVE` and `PCAUTOSAVE` (BYTE booleans), `GAMEPLAYHINT` (BYTE), `STORYHINT0` to `STORYHINT9` (BYTE), `LIVECONTENT` (a presence bit mask) with `LIVE1`..`LIVE<n>` (CExoString), and `CHEATUSED` (BYTE, two low bits meaningful). `SAVENUMBER`, `SCREENSHOT` and three portraits are as before. The labels and types of the summary were compared with original KotOR II saves (Confirmed, original saves); the autosave-only booleans are not present in an ordinary save.

### `PARTYTABLE.res` differences

Confirmed for the labels, types and list sizes below (original saves: the party tables of the KotOR II saves compared were checked against this table); the meaning of each is Provisional (behaviour description). Labels longer than 16 bytes are cut to 16 in the file (Confirmed, original saves; synthetic tests of the label cut in `cotoroid-save`): `PT_ITEM_COMPONENT` becomes `PT_ITEM_COMPONEN`, `PT_CONTROLLED_NPC` becomes `PT_CONTROLLED_NP`, `PT_COST_MULT_LIST` becomes `PT_COST_MULT_LIS`, `PT_COST_MULT_VALUE` becomes `PT_COST_MULT_VAL`.

| Label | Type | Meaning |
| --- | --- | --- |
| `PT_PCNAME` | CExoString | Main character's name. |
| `PT_ITEM_COMPONEN`, `PT_ITEM_CHEMICAL` | DWORD | Crafting material pools. |
| `PT_SWOOP1` to `PT_SWOOP3` | DWORD | Race-bike upgrade rows. |
| `PT_NUM_PUPPETS`, `PT_PUPPETS` | BYTE, list | Active puppets: `PT_PUPPET_ID` (INT). |
| `PT_AVAIL_PUPS` | List of 3 | `PT_PUP_AVAIL`, `PT_PUP_SELECT` (BYTE) |
| `PT_AVAIL_NPCS` | List of 12 | Twelve companion slots, up from nine: `PT_NPC_AVAIL`, `PT_NPC_SELECT` (BYTE). |
| `PT_INFLUENCE` | List of 12 | `PT_NPC_INFLUENCE` (INT) per companion. |
| `GlxyMap` | Struct | As before; `GlxyMapNumPnts` is 16. |
| `PT_PAZAAKCARDS` | List of 24 | `PT_PAZAAKCOUNT`: INT in the first 23 entries and BYTE in the last (the cheat-used flag). The game reads back only the 23 integer entries. |
| `PT_PAZSIDELIST` | List of 10 | |
| `PT_TUT_WND_SHOWN` | VOID, 33 bytes | |
| `FORFEITVIOL`, `FORFEITCONDS` | INT | In the **last entry of `PT_PAZSIDELIST`**, not in the root (see below). |
| `PT_DISABLEMAP`, `PT_DISABLEREGEN` | INT | Map and health-regeneration switches, in the **last entry of `PT_COST_MULT_LIS`**, not in the root. |
| `PT_FB_MSG_LIST`, `PT_DLG_MSG_LIST`, `PT_COM_MSG_LIST` | List | Message ring buffers (the last one is new). |
| `PT_COST_MULT_LIS` | List | A float (`PT_COST_MULT_VAL`) per entry; the entry count is not fixed by the layout. |

**Fields bound to the wrong struct.** The game writes four fields into the last struct of a list instead of the root: `FORFEITVIOL` and `FORFEITCONDS` into the last entry of `PT_PAZSIDELIST`, `PT_DISABLEMAP` and `PT_DISABLEREGEN` into the last entry of `PT_COST_MULT_LIS`, and it reads them back from the same place. In the original KotOR II party tables compared the four sit there and none is in the root; a reader that looks only in the root never sees them. Confirmed (original saves); a behaviour description gives the same kind of binding without naming the lists.

Some swoop rows hold meaningless values in saves; a reader must range-check them.

### Companion and creature additions

Creature files in KotOR II saves (`AVAILNPC0` to `AVAILNPC11`, `AVAILPUP0` to `AVAILPUP2`, and the module player and object lists) carry extra fields: `ItemComponent`, `Chemicals`, `PlayerCreated`, `SubraceIndex`, `BaseCNPCAlignmen` (CHAR), `FuryDamageBonus` (CHAR), `CurrentForm` (DWORD), `BonusForcePoints` (INT), `AssignedPup` (INT), `ForcePoints`, `MaxForcePoints`, `CurrentForce` (SHORT), head fields (`Appearance_Head`, `DuplicatingHead`, `UseBackupHead`), save throw fields (`RefSaveThrow`, `WillSaveThrow`, `FortSaveThrow` as CHAR with `refbonus`, `willbonus`, `fortbonus` as SHORT), `LvlStatList` with zero-based `KnownRemoveList<n>` lists, a `ClassList`, and a `CombatInfo` struct (attack count, hit and damage modifiers for both hands, critical range and multiplier, unarmed dice, weapon entries and attack and damage lists). A creature holds at most two classes when saved or loaded. Status: Provisional (behaviour description).

When a creature is restored, each worn item is checked against the slot it was saved in. An item that can no longer be worn there is taken off and put in the pack, never left worn and never dropped. The pack is the shared party pack for the player and for party members, or for an item that already had an owner. If the failing slot is the body armour slot, the creature also keeps a mark that its armour came off. Status: Provisional (behaviour description).

### Player identity (KotOR II)

Provisional (behaviour description; not observed in play or saves).

- When a script switches control from the main character over to a companion, the campaign keeps a separate **snapshot** of the main character, the live main character is removed, and the companion becomes the player creature.
- A return with slot `-1` while a companion is controlled rebuilds the main character from the snapshot, in the companion's current area, at the companion's current position.
- After a switch the first-player query returns the new player creature. When module loading reinstates the companion as the player creature, it returns the restored companion.
- A save made while a companion is controlled keeps the snapshot apart from the active module's player record. A load restores it for a later switch back. The party table records the controlled slot; an absent field means `-1`, the main character.
- The shared pack stays the pack in a switch in either direction. Its items' reported owner becomes the new player creature.
- On return, the main character's equipped gear comes from the snapshot. An item goes back to its saved slot when it is available and can still be equipped there; one that no longer fits goes to the pack (see the creature additions above).
- The party table stores two separate things: who leads (`PT_IS_LEADER` on a member) and which companion slot is under direct control (`PT_CONTROLLED_NP`). Neither is the same as the first-player identity, which a scripted replacement changes to the new player creature.
- An enabled ordinary area trigger records each crossing creature and runs its enter script once for each, without filtering to the leader, as in KotOR I. Provisional (behaviour description).
- The first-player query answers the stored first-player identity, or the invalid object when none can be resolved. Whether the player-control query is true for the new leader after an ordinary switch between companions is Unknown, and so is the first-player answer after one. Provisional (behaviour description).

## Edge cases

- Folder with only some files: incomplete, not an error.
- Autosave without its own module archive: the module state is optional in a reader.
- Duplicate (name, type) pairs in an ERF: none occur in shipped saves; keep all, look up the first.
- A save made during a scripted switch (KotOR II): the snapshot is stored apart; see above.
- The four fields that sit in the last entry of a list (KotOR II): see "Fields bound to the wrong struct".
- Trailing bytes or gaps in an ERF: none occur; a reader rejects out-of-range entries.
- The packed booleans: a count that is an exact multiple of 8 has an ambiguous length.
- Hostile input: a downloaded save may carry huge counts; check header values against the real length first.
- Nothing in a slot folder's name says which game wrote it. A KotOR II party table is recognisable by its extra fields.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Folder layout, file set and containers | Confirmed | Provisional | KotOR I: original saves; reference engine (KotOR.js `002dfe03`, xoreos `6774724d`). KotOR II: behaviour description |
| `savenfo.res` labels and types | Confirmed | Provisional | KotOR I: original saves. KotOR II: behaviour description |
| Party table labels, types and list sizes | Confirmed | Confirmed | original saves (both games); behaviour description (KotOR II meaning) |
| Four KotOR II fields sit in the last entry of a list, not the root | Not applicable | Confirmed | original saves; behaviour description |
| Saved creature holds at most two classes | Not checked | Provisional | behaviour description |
| Worn item that no longer fits goes to the pack | Not checked | Provisional | behaviour description |
| Lasting looks: types 30 and 32, beams stored twice, `SkipOnLoad` | Confirmed | Confirmed | original saves |
| A beam's second integer is the body part, its first `ObjectList` entry the object it starts from | Confirmed | Unknown | original saves |
| Packed global-variable scheme | Confirmed | Not checked | original saves |
| The main character's name is text in `FirstName` of the player list's creature | Confirmed | Not checked | original saves |
| Labels cut to 16 bytes | Confirmed | Confirmed | original saves; synthetic tests of the label cut in `cotoroid-save` |
| Nested module archives with three entries | Confirmed | Not checked | original saves |
| Hit points as `max + current - base` | Provisional | Not checked | reference engine (KotOR.js `002dfe03`); original saves agree for the player |
| Transition request, keep list, clearing and re-entry (items 1 to 6, 9 to 13) | Provisional | Provisional (items 9 to 12) | behaviour description |
| Clock carries forward; restored deadlines absolute; waits keep their deadline (items 7, 8) | Confirmed (bounded) | Provisional | KotOR I: original play. KotOR II: behaviour description |
| Queued actions, timed work and script situations: labels, numbers and parameters | Confirmed | Confirmed | original saves; numbers named by a reference engine (KotOR.js `002dfe03`) |
| A queued bark string is `ActionId` 62 | Unknown | Confirmed | original saves |
| KotOR II animation numbers below 10000 are rows | Not applicable | Provisional | original saves |
| Cloud folder redirect with fall-back to the local folder | Not checked | Provisional | behaviour description |
| Player-control and first-player queries | Provisional | Provisional (switch behaviour Unknown) | behaviour description |
| Trigger enter script per creature | Provisional | Provisional | behaviour description |
| Main-character snapshot on a scripted switch | Not checked | Provisional | behaviour description |

## In Cotoroid

Cotoroid imports original saves and writes its own checkpoints: [specs/saves.md](../../../specs/saves.md), [ADR-0021](../../adr/0021-loading-original-saves.md), [ADR-0031](../../adr/0031-cotoroid-save-format.md), [ADR-0055](../../adr/0055-save-migrations.md), [ADR-0067](../../adr/0067-saves-in-runs.md). Which game reads the KotOR II additions: `original_save_k2_fields` in [specs/games.md](../../../specs/games.md).

An action of an original save starts anew when the save is loaded, a wait included, and the party's queues are not restored: [specs/saves.md](../../../specs/saves.md) section 12.6.

## Open questions

- (KotOR I) What is the meaning of the autosave-only fields `PCAUTOSAVE` and `AUTOSAVEPARAMS`?
- (KotOR I) Which does the engine prefer when `pifo.ifo` and the module's player list disagree?
- (KotOR I) Why is an optional `PC` creature file present in some saves only?
- (KotOR I) Is the booleans length `floor(n/8)+1` or `ceil(n/8)` when the count is a multiple of 8?
- (KotOR I) Does timed work aimed at the player fire after a return, and is the player's identity continuous across a return?
- (KotOR I) How do an unkept module and the same-module case behave in live play?
- (KotOR I) What order and timing do several followers have when crossing an ordinary trigger?
- (Both games) A wait restored on return kept its deadline in one play check, yet its saved entry holds only the length asked for. Where is the deadline kept, and does the wait start anew after a load from the menu, or on a return in KotOR II?
- (Both games) Which actions do the remaining `ActionId` numbers stand for, what do the trailing values of a move and a range check mean, and what are the other move flag bits?
- (KotOR I) Is a queued bark string saved as `ActionId` 62?
- (Both games) What is the third integer of a saved beam (zero in every save checked): the miss flag of the script call?
- (KotOR II) What does the first `ObjectList` entry of a saved beam name when no object of the module has that id, and is the second integer the body part?
- (KotOR II) Is the main character's name text in the player list's creature, as in KotOR I, and does it always agree with `PT_PCNAME`?
- (KotOR II) Does a live save and load round trip match this layout, and when does cloud sync run?
- (KotOR II) What does `PT_PUP_SELECT` mean, and does anything ever clear it?
- (KotOR II) How is the companion rebuilt when `-1` is used, and what does the pack hold afterwards?
- (KotOR II) After an ordinary (non-scripted) switch between companions, what does the first-player query return, and is the player-control query true for the new leader?
- (KotOR II) What do the status-summary fields in the last entry of the cost list mean?
