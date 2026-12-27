<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Original KotOR I save folders and Cotoroid checkpoints

Status: original layout verification, section 12 (ADR-0021 importer), section 13 (ADR-0031 native checkpoints). Consumers: `crates/cotoroid-save`, `cotoroid-core::world_save`, CLI and Godot.
Tags used below: **[OBS]** observed in original saves by a structural probe (counts, types, sizes; no values), **[REF]** stated or implemented by a reference engine, **[INF]** inferred from OBS and REF together, **[UNV]** not verified yet.

## 1. Evidence

### 1.1 References (pinned; all under `<lab>/tools/`, read-only)

| Project | Commit | What it contributes |
|---|---|---|
| xoreos (GPL-3.0-or-later) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/engines/kotorbase/savedgame.cpp` (folder load: `savenfo.res`, `SAVEGAME.sav`, nested module `.sav`, `Module` IFO, `Mod_PlayerList`), `src/aurora/nfofile.cpp` (savenfo labels), `src/aurora/erffile.cpp` (ERF header, accepted signatures), `src/engines/kotor/gui/saveload.cpp` (folder listing, `TIMEPLAYED` in seconds). No GLOBALVARS or PARTYTABLE reader. |
| reone (GPL-3.0-or-later) | `9417f636f2d13c7b2f359308525009f286d765c0` | **No reader for original saves.** `src/libs/game/gui/saveload.cpp` implements reone's own single-file `NNNNNN.sav` ERF holding `savenfo` and `screen`; it is a different format and is not evidence for this spec. `include/reone/resource/parser/gff/ifo.h` lists the module IFO fields (`Mod_IsSaveGame`, `Mod_PlayerList`, ...). |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | The most complete: `src/engine/SaveGame.ts` (`loadNFO` l.154, `loadPIFO` l.256, `loadPC` l.290, `loadGlobalVARS` l.437, `loadPartyTable` l.534, `getThumbnail` l.742, `ExportSaveNFO` l.926, `ExportGlobalVars` l.977, `GetSaveGames` l.1078, folder-name regexes l.96-99), `src/managers/PartyManager.ts` (`Load`/`Export`, the `PT_*` labels), `src/apps/forge/savegame/saveGameCodecs.ts` (`parseGlobalVars`/`encodeGlobalVars`, `readBitMsbFirst`), `saveGamePaths.ts` (canonical file-name case), `src/engine/CurrentGame.ts` (`ExportToSaveFolder`: SAVEGAME.sav is a dump of a "game in progress" directory), `src/managers/GlobalVariableManager.ts` (names come from `globalcat.2da`). |
| PyKotor (LGPL-3.0 vs GPL-3.0, **oracle only, nothing copied**) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/extract/savedata.py`: a partial, partly stubbed model (`SaveInfo`, `PartyTable`, `GlobalVars`, `SaveNestedCapsule`). Used only to list conflicts (section 9). |

No code is ported from any of these for this spec.

### 1.2 Original saves examined (read-only; nothing was written, moved or touched)

Original KotOR I and KotOR II saves were examined (evidence kind: original saves).

A few measured figures come from throwaway probes (a hand-written header/key-list peek for ERF and a script using the repo's GFF reader), not from the reader. Where this matters it is said.

## 2. Folder layout

### 2.1 Folder names [OBS][REF]

* Pattern: `^\d{6} - (QUICKSAVE|AUTOSAVE|Game\d+)$`. All observed names match; no non-ASCII names; no sub-directories inside any save folder; no symlinks or executables.
* Numbering: `000000 - QUICKSAVE`, `000001 - AUTOSAVE`, then `<n> - Game<n-1>` (`000002 - Game1`, `000003 - Game2`, and so on; no gaps, no mismatches). Every observed folder follows the rule.
* KotOR.js validates with `/^(\d+) - (Game\d+)$|^(000000) - (QUICKSAVE)$|^(000001) - (AUTOSAVE)$/` and a looser `/^(\d+) - (QUICKSAVE|AUTOSAVE|Game\d+)$/` (`SaveGame.ts` l.96-99). xoreos only needs the folder to be listed (`getBaseNameFromDirectory`) and tests `contains("Game")`.
* A set holds at most one QUICKSAVE and one AUTOSAVE.

### 2.2 Files in a save folder [OBS]

Exact on-disk spelling (case matters on case-sensitive file systems; KotOR.js matches names case-insensitively and writes these canonical spellings, `saveGamePaths.ts` `SAVE_SIDECAR_CANONICAL`):

| File | Present in | Container | Role |
|---|---|---|---|
| `savenfo.res` | every folder | GFF, type tag `NFO ` | summary shown in the load menu |
| `GLOBALVARS.res` | every complete folder | GFF, `GVT ` | global variables |
| `PARTYTABLE.res` | every complete folder | GFF, `PT  ` (two trailing spaces) | party, gold, XP, journal, galaxy map, pazaak |
| `SAVEGAME.sav` | every complete folder | ERF, signature `MOD ` version `V1.0` | module and creature state (section 6) |
| `Screen.tga` | every folder except autosaves | TGA | thumbnail |
| `pifo.ifo` | autosave folders only | GFF, `IFO ` | player creature template |

File-set patterns:

| Pattern | Folders |
|---|---|
| `{GLOBALVARS.res, PARTYTABLE.res, SAVEGAME.sav, Screen.tga, savenfo.res}` | all ordinary complete folders |
| `{GLOBALVARS.res, PARTYTABLE.res, SAVEGAME.sav, pifo.ifo, savenfo.res}` (**no** `Screen.tga`) | autosave folders |
| `{Screen.tga, savenfo.res}` only | an incomplete folder (rare) |

**Surprises** (all [OBS]):

1. The thumbnail is spelled **`Screen.tga`** (capital S), not `screen.tga` as in `docs/PLAN.md` section 3 and the task description. `pifo.ifo`, `savenfo.res` and the all-caps names are exactly as KotOR.js writes them. Match case-insensitively on open, never create a file whose spelling differs.
2. AUTOSAVE folders carry **`pifo.ifo` instead of `Screen.tga`**.
3. One observed folder has only `savenfo.res` and `Screen.tga`: no `SAVEGAME.sav`, `GLOBALVARS.res` or `PARTYTABLE.res`. KotOR.js lists saves by the presence of `SAVEGAME.sav` (`GetSaveGames`, l.1078), so it would not list this folder at all. The reader must treat a folder missing required files as a typed `MissingFile`/`incomplete` result, not as a panic and not as "no save".
4. The installs' `saves/` directory also holds `steam_autocloud.vdf`. Only directories are save candidates.
5. A community pack may nest saves two levels deep, and its directory names may contain spaces and `+`.

### 2.3 Sizes [OBS]

Typical sizes of the files that exist:

| File | Size |
|---|---|
| `savenfo.res` | under 2 KB |
| `GLOBALVARS.res` | about 57.7 KB, nearly constant |
| `PARTYTABLE.res` | roughly 8 to 31 KB |
| `pifo.ifo` | roughly 43 to 58 KB |
| `Screen.tga` | always 196,626 bytes |
| `SAVEGAME.sav` | from a few hundred KB to tens of MB, growing with the modules visited |

`GLOBALVARS.res` is almost constant in size because the name lists are fixed (section 5).

## 3. `savenfo.res` (GFF `NFO `)

[OBS] Every observed file parses with `cotoroid-formats`; root struct id `0xFFFFFFFF`; GFF V3.2; every one re-serialises **byte for byte** with the current GFF writer.

Root fields (type; folders having it):

| Label | Type | Folders | Meaning (source) |
|---|---|---|---|
| `AREANAME` | CExoString | all | display name of the area (not a locstring); always non-empty; max 34 bytes. [REF] xoreos `NFOFile::load`, KotOR.js `loadNFO` |
| `LASTMODULE` | CExoString | all | module resref the game is in; max 10 bytes; **mixed case in the data** (some folders have upper-case letters), so lowercase at the load boundary. [REF] xoreos `SavedGame::fillFromNFO`: used to find the nested module `.sav` |
| `TIMEPLAYED` | DWORD | all | play time in **seconds** [REF] xoreos `saveload.cpp` (`/3600`, `%3600/60`), KotOR.js `getHoursPlayed` |
| `CHEATUSED` | BYTE | all | flag [REF] PyKotor |
| `SAVEGAMENAME` | CExoString | all but autosaves | user's save name, max 16 bytes; empty strings do not occur |
| `GAMEPLAYHINT`, `STORYHINT` | BYTE | all | load-screen hint indices (KotOR.js: "unused in most cases"; PyKotor guesses a strref) |
| `LIVE1` ... `LIVE6` | CExoString | all but autosaves | Xbox Live leftovers; **always empty** [REF] PyKotor |
| `LIVECONTENT` | BYTE | all but autosaves | same |
| `PORTRAIT0` | CResRef | all | portrait of the leader/PC; max 10 bytes |
| `PORTRAIT1` | CResRef | 166 | second party member; max 13 bytes |
| `PORTRAIT2` | CResRef | 146 | third party member; max 13 bytes |
| `PCAUTOSAVE` | BYTE | 2 (AUTOSAVE only) | [UNV] not read by any reference |
| `SCREENSHOT` | CExoString | 2 (AUTOSAVE only) | 14-byte value [INF] a loading-screen name used instead of `Screen.tga` (KotOR.js falls back to `load_<module>`) |
| `AUTOSAVEPARAMS` | struct | 2 (AUTOSAVE only) | see below; [UNV] not read by any reference |

`PORTRAITn` count rule [INF from OBS]: `PORTRAIT1` and `PORTRAIT2` are present in exactly the folders whose `PT_NUM_MEMBERS` is at least 1 and 2 respectively. `PORTRAIT0` is the PC.

Field order is one of two fixed orders (normal folder: `AREANAME, LASTMODULE, TIMEPLAYED, CHEATUSED, SAVEGAMENAME, GAMEPLAYHINT, STORYHINT, LIVE1..6, LIVECONTENT, PORTRAIT0..`; AUTOSAVE: `AREANAME, LASTMODULE, TIMEPLAYED, CHEATUSED, PCAUTOSAVE, SCREENSHOT, GAMEPLAYHINT, STORYHINT, AUTOSAVEPARAMS, PORTRAIT0..`). The reader should look fields up by label, not position.

`AUTOSAVEPARAMS` (struct, 18 children): `LOADMUSIC`, `MOVIE1`..`MOVIE6`, `STARTWAYPOINT` (all CExoString); `TIME_DAY`, `TIME_HOUR`, `TIME_MONTH` (BYTE); `TIME_MILLISECOND`, `TIME_MINUTE`, `TIME_SECOND` (WORD); `TIME_PAUSEDAY`, `TIME_PAUSETIME`, `TIME_YEAR` (DWORD); and a nested struct `STATUSSUMMARY` with 15 children (`COMPLETESOUND`, `CREDITSNET`, `DARKSHIFT`, `DISPLAYSPENDING`, `ITEMLOST`, `ITEMRECEIVED`, `JOURNAL`, `LEVELUPSOUND`, `LIGHTSHIFT`, `NEWQUESTSOUND`, `SOUNDPENDING` as BYTE; `CREDITS`, `STEALTHXP`, `SUPPRESSED`, `XP` as INT). [INF] This looks like the state for the module transition that triggered the autosave (movies, music, start waypoint, pending status summary). For an install's AUTOSAVE the nested module `.sav` named by `LASTMODULE` is **absent** from `SAVEGAME.sav` (see 6.3), which fits "autosave written while entering `LASTMODULE`".

Labels that references read but that **no** observed file has: `PCNAME` (xoreos, KotOR.js; probably KotOR II), `TIMESTAMP` (KotOR.js). The reader must not require them.

KotOR II's `savenfo.res` adds `PCNAME`, `TIMESTAMP`, `REBOOTAUTOSAVE`, `PCAUTOSAVE`, `STORYHINT0..9`, `LIVECONTENT` and `LIVE1..`: read without being required, section 12.4.

Index mapping: module = `LASTMODULE`; area = `AREANAME`; play time = `TIMEPLAYED` (seconds); save name = `SAVEGAMENAME` (absent in AUTOSAVE); portraits = `PORTRAIT0..2`.

## 4. `PARTYTABLE.res` (GFF `PT  `)

[OBS] Every observed file parses; root id `0xFFFFFFFF`; **all have the same root-label order**; list members all have struct id `0`; max nesting depth 1; a few re-serialise byte for byte, the rest to an equal model (section 7).

Root fields, in file order:

| Label | Type | Notes |
|---|---|---|
| `PT_GOLD` | DWORD | credits [REF] KotOR.js `Load` |
| `PT_XP_POOL` | INT | [REF] KotOR.js writes it |
| `PT_PLAYEDSECONDS` | DWORD | duplicate of play time [REF] PyKotor comment "also in savenfo" |
| `PT_CONTROLLED_NP` | INT | controlled NPC index, -1 style value for the PC [REF] KotOR.js |
| `PT_SOLOMODE` | BYTE | [REF] PyKotor |
| `PT_CHEAT_USED` | BYTE | observed BYTE (KotOR.js writes INT, PyKotor says UInt8) |
| `PT_NUM_MEMBERS` | BYTE | **equals the length of `PT_MEMBERS` in every observed file** |
| `PT_MEMBERS` | list, 0..2 entries | members other than the PC; entry fields `PT_MEMBER_ID` (INT), `PT_IS_LEADER` (BYTE); the leader flag is 0 in every listed member (the PC is not listed). Lengths 0, 1 and 2 all occur |
| `PT_AVAIL_NPCS` | list, **always 9** | entries `PT_NPC_AVAIL`, `PT_NPC_SELECT` (BYTE); one per companion slot (matches the 9 `AVAILNPC0..8` resources in `SAVEGAME.sav`) |
| `PT_AISTATE`, `PT_FOLLOWSTATE` | INT | |
| `GlxyMap` | struct | `GlxyMapNumPnts` (DWORD), `GlxyMapPlntMsk` (DWORD, planet bit mask, bit i = planet i) , `GlxyMapSelPnt` (INT). [REF] KotOR.js l.165-172 |
| `PT_PAZAAKCARDS` | list, **always 19** | `PT_PAZAAKCOUNT`: type **INT in entries 0..17 and BYTE in entry 18** in every observed file (KotOR.js comments the same quirk: the "unknown 18th index"). A reader must accept either integer type per entry |
| `PT_PAZSIDELIST` | list, **always 10** | `PT_PAZSIDECARD` (INT) |
| `PT_TUT_WND_SHOWN` | VOID, **6 bytes** | tutorial-window "shown" bits, one per row of `tutorial.2da` [REF] KotOR.js: **LSB first** (`(byte >> j) & 1`), unlike GLOBALVARS. Every observed file has non-zero content |
| `PT_LAST_GUI_PNL` | INT | |
| `PT_FB_MSG_LIST` | list, 1..64 | feedback ring buffer: `PT_FB_MSG_MSG` (CExoString), `PT_FB_MSG_COLOR` (BYTE), `PT_FB_MSG_TYPE` (DWORD) |
| `PT_DLG_MSG_LIST` | list, 18..64 | dialogue-history ring buffer: `PT_DLG_MSG_SPKR`, `PT_DLG_MSG_MSG` (CExoString) |
| `PT_COST_MULT_LIS` | list, **always 92** | `PT_COST_MULT_VAL` (FLOAT); not read by KotOR.js (written empty) |
| `JNL_SortOrder` | INT | |
| `JNL_Entries` | list, 1..63 | `JNL_PlotID` (CExoString), `JNL_State` (INT), `JNL_Date` (DWORD), `JNL_Time` (DWORD) [REF] PyKotor `JournalEntry` |

Index mapping: gold = `PT_GOLD`; XP pool = `PT_XP_POOL`; party size = `PT_NUM_MEMBERS` (+1 for the PC [INF]); member ids = `PT_MEMBERS[].PT_MEMBER_ID` (an index into the companion list [REF] PyKotor comment "probably the index in availnpc"). Player level/class are **not** in PARTYTABLE; see 6.4.

KotOR II's table adds the pools, the swoop rows, the puppets, a 12-entry `PT_AVAIL_NPCS` and `PT_INFLUENCE`, `PT_DISABLEMAP`, `PT_DISABLEREGEN`, `PT_PCNAME` and the forfeit fields (labels cut to 16 bytes): section 12.4.

## 5. `GLOBALVARS.res` (GFF `GVT `) and the packing scheme

[OBS] Every observed file parses; root id `0xFFFFFFFF`; list members have struct id `0`; max depth 1; 10 distinct labels; **none re-serialise byte for byte** with the current writer (the model is equal in every case; see section 7).

Root fields, in file order, with the sizes seen in **every** observed file (the counts did not vary at all):

| Label | Type | Count / size | Contents |
|---|---|---|---|
| `CatBoolean` | list | **the full name list** (several hundred entries) | each a struct with one CExoString `Name` |
| `CatNumber` | list | **fewer than `CatBoolean`** | `Name` |
| `CatLocation` | list | **5** | `Name` |
| `CatString` | list | **2** | `Name` |
| `ValBoolean` | VOID | **102 bytes** | packed booleans |
| `ValNumber` | VOID | **369 bytes** | one byte per number |
| `ValLocation` | VOID | **2,400 bytes** | locations |
| `ValString` | list | **2** | each a struct with one CExoString `String` |

"Cat" lists are the catalogue (names), "Val" fields the values, matched **by position**. [REF] KotOR.js `loadGlobalVARS` (`SaveGame.ts` l.437-515) and `parseGlobalVars` (`saveGameCodecs.ts` l.350).

### 5.1 The name catalogue is not per save [OBS]

The four name lists (booleans, numbers, locations, strings; names and order) are **identical in every observed file**. Within each list, names are unique case-insensitively (0 duplicates), mixed case (about 96 % of boolean names contain an upper-case letter), longest name 21 bytes. [REF] KotOR.js builds the catalogue from `globalcat.2da` (`GlobalVariableManager.Init`) and looks names up lower-cased. Consequence [INF]: a save's catalogue is the game's declaration list; whether K1CP changes it is a question for the resolver (OPEN 4), not for the reader.

### 5.2 Packing

| Kind | Packing | Support |
|---|---|---|
| Number | `ValNumber[i]` is one **unsigned byte** for `CatNumber[i]`; `len(ValNumber) == len(CatNumber)` (equal in every observed file) | [REF] KotOR.js `readByte`, PyKotor `read_uint8`; [OBS] sizes |
| Boolean | `ValBoolean` is a bit array, **MSB first**: boolean `i` is bit `7 - (i % 8)` of byte `i / 8`, i.e. `(byte[i/8] >> (7 - i%8)) & 1`. Length is `floor(n/8) + 1` bytes | [REF] KotOR.js `loadGlobalVARS` and `readBitMsbFirst`/`valBooleanByteSize`; [OBS] below |
| Location | `ValLocation` is a fixed array of **100 slots of 24 bytes** (6 little-endian f32: position x, y, z, then an orientation vector x, y, z); only the first `len(CatLocation)` slots are meaningful, the rest is zero | [REF] KotOR.js (`24 * 100`, six `readSingle`); [OBS] below |
| String | `ValString[i].String` pairs with `CatString[i].Name`; `len(ValString) == len(CatString)` (equal in every observed file) | [REF] KotOR.js, PyKotor |

What the observed sizes and bytes say about the two non-obvious schemes:

* **Boolean bit order.** The name count leaves one used bit in the last byte, so it has 1 data bit and 7 padding bits. If the order were MSB first the data bit is `0x80` and the 7 low bits must be zero; if LSB first the data bit is `0x01` and the 7 high bits must be zero. In every observed file the low 7 bits of the last byte are zero, while the high 7 bits are non-zero in some. LSB-first is therefore contradicted; **MSB-first is consistent with all of them**. (KotOR.js's engine-side writer `ExportGlobalVars` uses LSB first and `size/8` without rounding up; that is an inconsistency inside KotOR.js, not a property of the original files.)
* **Location stride.** 2,400 = 100 x 24 = 150 x 16 would fit both a 6-float and a 4-float record. Evidence for 24: in every observed file nothing beyond slot 5 (byte 120) is non-zero; in every non-zero slot among the first five, floats 3..5 form a **unit-length vector** (|v| = 1 within 0.01) and every one of the 6 floats is finite; reading the same bytes with a 16-byte stride gives a unit vector in only a small fraction of non-zero records. So the record is 6 floats, as KotOR.js says; PyKotor's 4-float record is contradicted.

Reader consequences: validate `len(ValBoolean) >= ceil(n/8)` (accept the `floor(n/8)+1` form seen in real files), `len(ValNumber) >= n`, `len(ValLocation) >= 24 * n_locations`, and treat padding/extra bytes as opaque (preserve them for round trip, do not interpret). `GlobalVars` typed access: lower-cased name lookups, counts per type (the observed counts for all current data).

## 6. `SAVEGAME.sav` and `pifo.ifo`

### 6.1 Container [OBS][REF]

* Signature `MOD ` and version `V1.0` in **every observed file** (an ERF with the "module" magic; xoreos accepts `ERF `, `MOD `, `HAK ` and `SAV ` magics, versions V1.0 to V3.0, `erffile.cpp` l.168-173; KotOR.js writes `MOD ` `V1.0`, `ERFObject.ts` l.48). The reader should accept the four magics with `V1.0` only.
* ERF V1.0 header, 160 bytes, little endian: magic, version, language count, localized-string size, entry count, offsets of localized strings / key list / resource list, build year, build day, description strref, 116 reserved bytes; then the key list (24 bytes per entry: 16-byte name, u32 resource id, u16 type, u16 unused) and the resource list (8 bytes per entry: u32 offset, u32 size). [REF] xoreos `readV10Header`/`readV10KeyList`/`readV10ResList` (`erffile.cpp` l.318, 562, 588).
* Every observed file [OBS], top level and all nested ERFs: language count 0, localized-string size 0, key list at offset 160, resource list at `160 + 24 * n`, reserved bytes all zero, description strref 0, build year set (not zero), resource ids are `0..n-1` in order, the "unused" key halves are zero, entry offsets are in key order, **contiguous with no gaps, no overlaps and no trailing bytes** (file length equals the end of the last resource), no duplicate (name, type) pairs.
* Key names are 1-16 bytes of printable ASCII with **mixed case** (e.g. upper-case `AVAILNPC0`, `INVENTORY`, `PC`, `REPUTE`, and `Module` inside module archives). Match case-insensitively; lower-case only at the model boundary (AGENTS.md convention).
* Therefore a canonical ERF V1.0 writer (header, keys in order, resources in key order, no padding, copied build year/day, zeroed reserved) can reproduce these files byte for byte **if it keeps the build year/day and the raw entry bytes**. [UNV] until the reader/writer is run on them.

### 6.2 Top-level entries [OBS]

A `SAVEGAME.sav` holds a few dozen entries, more the more modules were visited.

| Resource (name . type) | Type id | In files | Count per file | Notes |
|---|---|---|---|---|
| `<module resref>` . `sav` | 2057 | all | one or more | one per module visited; each is itself an ERF (6.3); the entry names are not equal to the ARE/GIT names inside |
| `INVENTORY` . `res` | 0 | all | 1 | GFF, tag `INV ` |
| `REPUTE` . `fac` | 2038 | all | 1 | GFF, tag `FAC `, factions |
| `AVAILNPC0` .. `AVAILNPC8` . `utc` | 2027 | almost all | 0 to 9 (late saves have most slots) | GFF, tag `UTC `; only recruited companions exist |
| `PC` . `utc` | 2027 | **some** | 0 or 1 | GFF `UTC ` |

There are no other types, no sub-directories and no ERF signature inside any non-`sav` top-level resource. [REF] KotOR.js `ExportToSaveFolder` writes every file of its game-in-progress folder this way; PyKotor's `SaveNestedCapsule` lists "cached modules (`.sav`), factions, `availnpc` UTCs, inventory" (its docstring), matching.

The one SAVEGAME with 3 entries (no companions) has `sav`, `res`, `fac` only.

### 6.3 Nested module archives (`.sav` entries) [OBS][REF]

* 4,619 nested archives, all `MOD ` `V1.0`, all with the same canonical header properties as 6.1 (also checked per archive: contiguous, no gaps/overlaps/trailing bytes, no duplicate names, key order = offset order), all with **exactly 3 entries**: `Module` . `ifo` (2014), and one `ARE` (2012) and one `GIT` (2023) whose names are equal to each other and **different from** the enclosing entry's name.
* Sizes: nested archive 50,395 to 3,000,836 bytes (median 296,449); largest GIT 2,974,697; largest IFO 646,135; largest ARE 6,489.
* GFF tags: `IFO `, `ARE `, `GIT `, all V3.2. **All 4,619 x 3 inner GFFs parse** with `cotoroid-formats`; ARE and GIT re-serialise byte for byte in 4,619 of 4,619, IFO in 4,602 of 4,619. Largest struct counts: GIT 15,370, IFO 1,887, ARE 55.
* [REF] xoreos `fillFromSAV`: finds the top-level entry with type `sav` whose name equals `LASTMODULE` case-insensitively, opens it as an ERF, finds the entry named exactly `Module` of type `ifo`, reads `Mod_PlayerList[0]` (`Gender`, `XPosition`, `YPosition`, `ZPosition`) (`savedgame.cpp` l.68-117).
* [OBS] In every observed `SAVEGAME.sav` but one there is **exactly one** `sav` entry named `LASTMODULE`. The exception is an autosave, which has several `sav` entries but none named `LASTMODULE` (xoreos would warn "SAV file not found" in that case). The reader must return the module state as `Option`, not as an error.
* [OBS] The `Module` IFO has the same root labels in every inspected save (list `Mod_PlayerList`, `Mod_Area_list`, `Creature List`, `EventQueue`, `Mod_Tokens`, `VarTable`, struct `SWVarTable`, entry/time/script labels such as `Mod_Entry_Area`, `Mod_IsSaveGame`, `Mod_StartYear`, and so on); labels only, values not read.

### 6.4 The player [OBS][REF]

* `Mod_PlayerList` of the `LASTMODULE` module's `Module` IFO: length 1 in almost every save, 2 in one. Member 0 has a `ClassList` of 1 entry in a minority of saves and 2 entries in most (`Class` INT, `ClassLevel` SHORT, plus spell lists). This is where **player level and class** for the index come from [INF] (confirm with the `classes.2da` row id).
* `pifo.ifo` (2 files, AUTOSAVE only): GFF `IFO `, a single root field `Mod_PlayerList` (list of 1 creature struct, about 240 distinct field paths, nesting depth up to 3 below the root, non-zero struct ids on sub-structs). [REF] KotOR.js `loadPIFO` takes `Mod_PlayerList[0]` as the "player template".
* `PC.utc` is present in only some `SAVEGAME.sav`; the `AVAILNPCn` UTCs and `PC.utc` all have `ClassList`, `FirstName`, `Tag`, `Experience`, `Gold`, `MaxHitPoints` at root. [REF] KotOR.js `loadPC` reads `pc.utc` if present. So `PC.utc` is optional and the module IFO is the dependable source.

### 6.5 Thumbnail [OBS]

`Screen.tga`: every one is 196,626 bytes with the same 18-byte header: image type 2 (uncompressed true colour), 256 x 256, 24 bits per pixel, descriptor 0, no ID, no colour map, no footer (18 + 256*256*3 = 196,626). The scan only needs to record presence and size; decoding is a frontend concern.

### 6.6 Summary tree

```text
<save folder>/                 <number> - (QUICKSAVE | AUTOSAVE | GameN)
  savenfo.res                  GFF "NFO "
  GLOBALVARS.res               GFF "GVT "
  PARTYTABLE.res               GFF "PT  "
  SAVEGAME.sav                 ERF "MOD " V1.0                      depth 1
    <module>.sav  (x1..41)     ERF "MOD " V1.0, 3 entries           depth 2
      Module.ifo | <area>.are | <area>.git      GFF IFO/ARE/GIT V3.2
    INVENTORY.res              GFF "INV "
    REPUTE.fac                 GFF "FAC "
    AVAILNPC0..8.utc           GFF "UTC "   (recruited companions)
    PC.utc                     GFF "UTC "   (optional)
  Screen.tga                   TGA 256x256x24                         (not in AUTOSAVE)
  pifo.ifo                     GFF "IFO "                             (AUTOSAVE only)
```

## 7. Round trip: what can be promised

Probe results with the current `cotoroid-formats` GFF reader/writer ([OBS]; parse then write then parse gives an equal model in **all** cases):

| GFF | Parsed | Model-equal after rewrite | Byte-identical after rewrite |
|---|---|---|---|
| `savenfo.res` | all | all | **all** |
| `GLOBALVARS.res` | all | all | **none** |
| `PARTYTABLE.res` | all | all | **a few** |
| `pifo.ifo` | all | all | all |
| `INVENTORY.res` | all | all | all |
| `UTC` (top level) | all | all | all |
| `REPUTE.fac` | all | all | **none** |
| nested `ARE` / `GIT` / `IFO` | all | all | all, almost all for `IFO` |

Why `GLOBALVARS.res` differs (checked on three original files): header counts and section sizes are identical to the original, the difference is only in **field numbering**. In the game's file the root's 4 list fields get field indices 0-3, the members' fields follow (4..1188), and the root's remaining fields (3 VOIDs and the `ValString` list) come after (1189..); the repo writer numbers depth-first (the root's `CatBoolean` members immediately after field 0). [INF] The game's writer finishes a run of list-type fields before it numbers their members and the next leaf field; this matches the "breadth-first-like" numbering that `specs/formats/gff.md` already records for xoreos's vectors. Whoever maintains the GFF writer should decide whether to learn this layout; it does not affect the model.

Promise of the reader:

1. **Container level** (`SAVEGAME.sav` as ERF): read -> write -> read gives an equal model; and read -> write is **byte identical** for every observed file provided the model keeps (a) build year/day, (b) description strref, (c) the raw bytes of every resource (nested archives and GFFs are kept as opaque byte slices unless a caller asks for a typed view) and (d) the entry order. A canonical writer that does only that should hit every observed file. State it as a test target, to be confirmed by the implementation.
2. **GFF level** (`savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res`, `pifo.ifo`): read -> write -> read gives an equal model (every observed file or better); byte identity is **not** promised for GVT, PT and FAC with the current writer. Tests on original saves must assert model equality, and may assert bytes only for NFO.
3. Typed views never re-serialise a resource they did not change.

## 8. What the reader must guarantee for untrusted input

Downloaded saves are hostile until proven otherwise (AGENTS.md). The reader must never panic, never allocate from an unchecked header value, never touch the file system outside the given folder, and report typed errors with enough context to write `reason.txt`.

### 8.1 Behavioural rules

* `OriginalSave::open(dir)` opens regular files only (no symlinks, junctions or special files), non-recursively, with exact-name matching **case-insensitive** against the six names in 2.2. Unknown extra files are listed, counted, never opened. Sub-directories are recorded and not descended into.
* Missing required files (`savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res`, `SAVEGAME.sav`) give a typed incomplete state; `Screen.tga` and `pifo.ifo` are optional. Which are required for "valid" is policy for `saves scan`; `open` returns what it found.
* File size is checked from metadata **before** reading, then the read is bounded by the limit (a file can grow between `stat` and `read`).
* ERF: validate every header-derived quantity against the real byte length with checked arithmetic, **before** allocating: entry count, `count * 24` and `count * 8` table sizes, offsets, `offset + size`. Reject (not clamp) an entry that lies outside the file, a key/resource table that overlaps the header or runs past the end, and a total of resource sizes larger than the file length (this bounds any overlap-based amplification to a factor of 1; real files have no overlap).
* Duplicate (name, type) keys: keep all entries in order for round trip; lookup returns the first; record a warning (none seen).
* Nonzero language count or localized-string size, a version other than `V1.0`, or a magic other than `MOD `/`ERF `/`SAV `/`HAK `: typed `Unsupported` error (none of this occurs in observed files; see OPEN 6).
* Nested archives are opened lazily and only for resources of type `sav` (2057). Anything of another type is an opaque slice. The module IFO is looked up by exact name `Module` and type `ifo`.
* GFF: use the existing limits of `specs/formats/gff.md` (depth, memory budget); add the per-file limits below before parsing.
* All resref-like names are lower-cased at the load boundary; the original spelling is kept for byte-identical rewrite only.
* Parsers return partial results with a warning list where a single field is bad (e.g. one malformed name in a catalogue), but a size/count violation is an error for the whole save.

### 8.2 Proposed limits

Proposed numbers, each well above anything observed (a safety factor of roughly 10x to 100x, rounded to a convenient number). They are named constants in one place and tested at the boundary (limit and limit + 1).

| Limit | Proposed | Reason |
|---|---|---|
| Directory entries examined in one save folder | 64 | stop a folder of millions of files; excess is `TooManyEntries` |
| Sub-directory depth when discovering saves below a root | 4 | a community pack needs 2 levels below `saves/`; a scan root plus 4 directory levels, no symlinks |
| Save folders per discovery root | 10,000 | bounds a scan; excess are skipped with a note |
| `savenfo.res` size | 1 MiB |  |
| `GLOBALVARS.res` size | 4 MiB |  |
| `PARTYTABLE.res` size | 4 MiB |  |
| `pifo.ifo` size | 8 MiB | a full creature, may grow with effects |
| `Screen.tga` | 16 MiB (not parsed; size is recorded) |  |
| `SAVEGAME.sav` size | **256 MiB** | late saves with many modules are large; this covers far more modules than the game has |
| Total bytes per save folder | **320 MiB** | sum of the file sizes |
| ERF entries, outer `SAVEGAME.sav` | **1,024** | K1 has well under 100 modules |
| ERF entries, nested module archive | **256** |  |
| ERF nesting depth (levels of archive) | **3** | open a `sav` entry only while depth < 3; deeper is `NestingTooDeep` |
| Single ERF resource size | **64 MiB** | also `<= file length` |
| Sum of resource sizes in one ERF | `<= file length` | blocks overlapping-range amplification |
| ERF key name | 16 | fixed by the format |
| Localized-string block | 0 (reject non-zero) | see OPEN 6 |
| Names per GVT category (`Cat*`) | **65,536** |  |
| `ValBoolean` / `ValNumber` bytes | 8,192 / 65,536 | derived from the name limit |
| `ValLocation` bytes | 98,304 (4,096 slots) |  |
| Strings in `ValString` / `CatString` | 4,096 | each string limited by the GFF memory budget |
| Variable name length | 255 (CExoString limit) |  |
| List entries per PT list | 4,096 | `JNL_Entries` max 63 and the message lists are capped at 64 by the game |
| GFF structs per file | bounded by the GFF section checks, no extra cap | the GFF reader already checks counts against the input length |

Time: the throwaway probe that parsed, wrote and re-parsed all 13,857 nested GFFs plus the top-level ones took 2 min 20 s in an **unoptimised** debug build. `saves scan` should therefore not parse nested module GFFs by default (the large `GIT`s dominate); the default scan needs only `savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res`, the ERF directory (key and resource tables) and, for class/level, one `Module` IFO. A `--deep` option can do the rest. This is a recommendation, not a limit.

### 8.3 Content hash and dedup (for the index)

Three install copies hold the same four saves; the index `id` must come from the content, not the path, or duplicates collide. A content hash over the sorted list of (lower-cased file name, size, SHA-256 of bytes) of the files that exist is stable under case changes of names and under copying. Streaming SHA-256 of 2.19 GiB for the pack is cheap compared with parsing.

## 9. Where the references disagree (and what the data says)

| Topic | xoreos | reone | KotOR.js | PyKotor | Data / decision |
|---|---|---|---|---|---|
| Original save loading | nfo + nested `Module` IFO only | **none** (own format) | full | partial | follow KotOR.js; xoreos for the module lookup |
| Boolean bit order | n/a | n/a | reader and forge codec: MSB first; engine writer: **LSB first** | one **byte** per boolean (`zip(categories, bytes)`) | MSB first (section 5.2); PyKotor contradicted (102 bytes for 809 booleans) |
| Boolean byte length | n/a | n/a | codec `floor(n/8)+1`; engine writer `n/8` (not rounded) | n/a | `floor(n/8)+1` (102); ambiguous for n a multiple of 8 (OPEN 3) |
| Location record | n/a | n/a | 6 floats, 100 slots | **4 floats** | 6 floats, 24 bytes (unit-vector evidence) |
| Number width | n/a | n/a | 1 byte | `uint8` | 1 byte; signedness not checkable here (values not read) |
| Tutorial-window bits | n/a | n/a | LSB first | stored as bytes | LSB first per KotOR.js [UNV] |
| `savenfo.res` extra labels | reads `PCNAME` | reads `LastModule` from reone's own file | reads `PCNAME`, `TIMESTAMP` | none | neither occurs in observed files; do not require |
| `PT_CHEAT_USED` type | n/a | n/a | writes INT | UInt8 | BYTE observed |
| Folder discovery | all sub-directories | `*.sav` files | folders containing `SAVEGAME.sav` | by path | folders; `Game38` shows incomplete folders exist |
| ERF magic accepted | ERF, MOD, HAK, SAV | n/a | any | n/a | accept the four; data has `MOD ` only |

## 10. OPEN

Items that need original saves or play are OPEN 2, 3, 4, 5, 10, 11, 12 and 13. The others are internal to the reader and writer.

1. **Required vs optional file policy for classification**: should an incomplete folder be `invalid` or a separate `incomplete` class? Prompt lists five classes; needs an ADR-0008 decision. Proposal: `invalid` with reason code `incomplete:<missing files>`.
2. **`AUTOSAVE` semantics**: `AUTOSAVEPARAMS`, `PCAUTOSAVE`, `SCREENSHOT` and the missing nested module for an install's AUTOSAVE are interpreted here without any reference; a future note should check against a second autosave (another one does have its module entry).
3. **`ValBoolean` length rule for exact multiples of 8**: `floor(n/8)+1` (KotOR.js codec) vs `ceil(n/8)`. With the observed name count both give the same length, so the data cannot tell. A tolerant reader accepts `>= ceil(n/8)`; the writer must pick one (probably `floor(n/8)+1`) before a Cotoroid save writer exists.
4. **Catalogue vs `globalcat.2da`**: confirm that the observed name counts and the name order equal the rows of `globalcat.2da` in both the k1-vanilla and k1-patched profiles (needs the resolver and KEY/BIF reader). If vanilla and K1CP differ, the globals catalogue itself is a profile classifier; if they are equal, it is not. Not checked here.
5. **`PC.utc` is present in only some saves**: why (maybe only saved while the PC is the active creature, or only in some save types) is unknown. Module IFO is used for the PC.
6. **ERF features not seen**: localized strings, non-`V1.0` versions, other magics. Proposed: reject as `Unsupported` in v1 and revisit if a real save needs it.
7. **Duplicate-name policy and bytes after a NUL in a 16-byte key** were not probed for "garbage after the NUL"; the tests should assert the chosen behaviour.
8. **Byte-exact ERF rewrite** is predicted (section 7) but not yet demonstrated; the reader/writer must show it on original saves.
9. **GFF writer numbering** (section 7) would have to learn the game's field numbering to make GVT/PT/FAC byte-identical; model equality is enough.
10. **`PT_TUT_WND_SHOWN`** has 6 bytes = 48 bits; whether this equals the row count of `tutorial.2da` (K1CP may add rows) is unchecked.
11. **Unit and meaning of `TIME_*`/`PT_PLAYEDSECONDS`** vs `TIMEPLAYED` were not compared (values are not read here).
12. **`pifo.ifo` vs module `Mod_PlayerList[0]`**: for AUTOSAVE both exist; which one the engine prefers when they disagree is not known.
13. **Pack metadata**: a community pack's readme may describe the playthrough (author text, contact details); only its existence and size class are used. Provenance for the index should come from `provenance.toml`, not from this file. **Status:** a pack may be a `.7z`, which Cotoroid cannot read: it reads zip only, and 7z support would need a new dependency (a download, AGENTS.md rule 10; a later option). `saves intake --dir <DIR>` therefore takes an already-extracted tree: it validates it as hostile input exactly like a zip (entry count, name, length and depth rules, case-insensitive duplicates, no symlinks, junctions, reparse points or special files, no executable names, executable magic numbers checked on the first bytes of every file, per-file and total size bounds, all before anything is written), copies it (never moves; the source is only read) into `community/<source>/<pack-id>/` through a staging directory with files created exclusively and marked read-only, and enforces sizes on the bytes actually read. `--dry-run` validates and hashes the tree and reports counts, sizes and hashes without writing anything (not even a quarantine record). `--archive <FILE>` (or `--archive-sha256 <HEX>` when the file is not at hand) names the archive the tree came from: it is hashed as bytes and never opened as an archive. Whether the extraction was faithful is not something Cotoroid can verify, and the provenance says so (below).

    `provenance.toml` fields added by this (the first six lines of PLAN section 3's template keep their meaning):

    | Field | Values | Meaning |
    | --- | --- | --- |
    | `intake_mode` | `"zip"` or `"extracted-dir"` | How the files arrived. |
    | `extracted_by` | `"cotoroid"` or `"external"` | Who unpacked the archive. `external` means Cotoroid did not do the extraction and cannot vouch for it. |
    | `archive_sha256` | 64 hex digits, or `""` | SHA-256 of the downloaded archive; empty when no archive was named. |
    | `archive_hash_origin` | `"hashed"`, `"supplied"` or `"none"` | `hashed`: Cotoroid read the file. `supplied`: typed on the command line (`--archive-sha256`). `none`: no archive was named. |
    | `archive_name` | text (optional) | File name of the archive, when it was named or given (not written for `supplied` or `none` in directory mode). |
    | `tree_sha256` | 64 hex digits | SHA-256 over the files taken in: one line `<file sha256>  <size>  <path>` per regular file (`/` separators, the path's own case), sorted by path, each ended by `\n`. Directories do not appear. A zip and an extracted tree with the same files give the same value. |
    | `tree_files`, `tree_bytes` | integers | Regular files and their total size. |

    Intake of a directory refuses a source that is itself a link, that lies inside `community/`, or that contains the saves root. Suggested run for a community pack (flags are the ones above): `--source community-pack --pack-id k1cp-all-romances-ls-female --claimed-k1cp unknown --playthrough-hint "light side, female, all romances"`; the K1CP version, the uploader and the source URL are not known from the file name and are left empty or `unknown`.

## 11. Probe procedure (so the numbers can be reproduced)

* File sets, sizes and signatures: `find ... -printf '%P\t%s'`, `head -c 8 | od -c`, md5 of whole files for the duplicate check.
* GFF shapes and counts: a throwaway Rust program (not in the repo) that links `cotoroid-formats`, parses each file and prints only label paths, field type names, list lengths and VOID lengths. Parse failures, model equality and byte identity come from the same program.
* ERF structure: a second throwaway Rust program that reads the 160-byte header, key list and resource list with checked bounds and prints counts, type ids and offset properties; names were printed only for the fixed resource names listed in 6.2.
* No field value, string, name or number from any save was copied into this document beyond the structural facts above (file names, label names, type names, counts, sizes, and the fixed ERF key names `AVAILNPC0..8`, `INVENTORY`, `REPUTE`, `PC`, `Module`).

## 12. Loading a save into the core (ADR-0021)

Consumer: `crates/cotoroid-save/src/state.rs` (`SaveImage`), `crates/cotoroid-core/src/saveload/` (`load_from_save`), `cotoroid-cli saves load` and `module run --from-save`. ADR-0021 is the contract; this section is the detail and the evidence.

### 12.1 What a saved module archive holds [OBS]

A structural probe (labels, types and counts only, a throwaway program) of the `LASTMODULE` archive of four saves from the opening module of the index:

* **The `git` objects are complete structs with no template reference.** No `TemplateResRef` on any creature, door, placeable, waypoint, trigger or sound (219, 199, 196 and 60 such objects). Creatures carry every UTC field plus `XPosition`..`ZOrientation`, `ObjectId`, `AreaId`, `ActionList`, `EffectList`, `PerceptionList`, `CombatRoundData`, `ExpressionList`, `PregameCurrent`, `CreatnScrptFird`, `SWVarTable` and `VarTable`. Doors and placeables carry their UTD/UTP fields plus `X`, `Y`, `Z`, `Bearing`, `OpenState` (doors) or `Open` (placeables), `Locked`, `ActionList`, `EffectList`, `SWVarTable`, `VarTable`. Cameras are as in content. The root has `VarTable`, `SWVarTable`, `CurrentWeather`, `WeatherStarted`, `TransPending*`, the nine object lists, an extra `List`, `AreaEffectList`, `AreaProperties` and `AreaMap`.
* **The module IFO** (a fixed set of root labels) has `Mod_IsSaveGame`, `Mod_Tokens` (0 entries), `VarTable` (0), `SWVarTable` (`BitArray`, `ByteArray`), `EventQueue` (1 or 2 entries of `CallerId`, `ObjectId`, `Day`, `Time`, `EventId`, `EventData`), `Creature List` (0) and `Mod_PlayerList` (1 member: a complete creature struct with `XPosition`..`ZOrientation`, `ClassList`, `HitPoints`, `CurrentHitPoints`, `MaxHitPoints`, `PregameCurrent`, `Experience`, the hook fields, `SWVarTable`, `ActionList`, `EffectList`, `FollowInfo`).
* **Hit points.** For the saved player, `MaxHitPoints + CurrentHitPoints - HitPoints` equals `PregameCurrent` in all four saves, including two hurt players (stored `CurrentHitPoints` -7 and 3, actual 3 and 17). For creatures `HitPoints` usually equals `MaxHitPoints`. [REF] KotOR.js `ModuleCreature.getHP` (subrace none): `maxHitPoints + currentHitPoints - hitPoints`; the field comment says `CurrentHitPoints` does "not count any bonuses".
* **The saved list order differs from the content's** for repeated tags (placeables and sounds): pairing by list order alone reports many placeables and sounds as moved; pairing equal positions first leaves only a few creatures, waypoints and cameras.
* In the first module the k1-patched profile's GIT has one more camera and one more placeable than the k1-vanilla profile's.

### 12.2 Which save part goes where

| Save part | Field(s) | Into | Rule |
|---|---|---|---|
| `savenfo.res` | `LASTMODULE` | the module to load | lower-cased; must be a valid resref and a module of the profile |
| `LASTMODULE` archive `git` | every object list | the world's objects (replacing the content GIT) | an empty template field is added where none is; the struct is its own blueprint; unreadable objects are dropped and counted |
| `git` entry name | | the area (replacing the IFO's entry area) | must be in the content IFO's area list or be its entry area |
| `git` root | `SWVarTable` | the area's locals | the `SWVarTable` reader of ADR-0012 |
| `Module.ifo` | `Mod_PlayerList[0]` | the player: sheet, position (snapped), facing, appearance | `from_utc(None, struct)`, classes from `PlayerSummary`, origin `Save` |
| `Module.ifo` | `SWVarTable` | the module's locals | as above |
| creature structs and the player | `HitPoints`, `CurrentHitPoints`, `MaxHitPoints` | the sheet's current hit points | `max + current - base` when all three are present |
| creature structs | `CreatnScrptFird` | whether `OnSpawn` is queued at tick 1 | set: not queued |
| `GLOBALVARS.res` | booleans, numbers, strings | the script globals | names the catalogue declares for that type; numbers as signed bytes |
| `PARTYTABLE.res` | `JNL_Entries` | the journal | lower-cased plot id to state |
| `PARTYTABLE.res` | `PT_GOLD`, `PT_XP_POOL`; the player's `Experience` | `World::party_record()` | stored only |
| `pifo.ifo` | `Mod_PlayerList[0]` | the player, when there is no `LASTMODULE` archive | position not used (the content entry point is) |
| the player creature | `FirstName`, `LastName` | the name on the player's sheet | the text, trimmed; a `FirstName` with a string reference is a companion's and gives no player name |
| `AVAILNPCn` of the members | the struct | the party, also when there is no `LASTMODULE` archive | then beside the player at the entry point; the struct's position is of the module they left |

Everything else is counted in `SaveLoadReport::not_applied` by category: `ifo.event_queue` (other than delayed commands), `ifo.tokens`, `ifo.var_table`, `ifo.creature_list`, `ifo.players_beyond_first`; `git.area_effect_list`, `git.var_table`, and per object `git.action_list.<why>` (12.6), `git.effect_list`, `git.item_list`, `git.equip_item_list`, `git.object_var_table`, `git.perception_list`, `git.feat_list`, `git.skill_list`; `player.action_list`, `player.effect_list`, `player.item_list`, `player.equip_item_list`, `player.feat_list`, `player.skill_list`, `player.var_table`, `player.hooks`; `pifo.player`; `savegame.inventory_items`, `savegame.repute_factions`, `savegame.companions`, `savegame.pc_utc`, `savegame.other_modules`, `savegame.other_entries`; `module_state.other_entries`, `module_state.are`, `module_state.are_unreadable`; `party.members`, `party.available_npcs`, `party.galaxy_mask_unowned_bits` (the map itself is applied, ADR-0040), `party.pazaak_cards`, `party.pazaak_side_list`, `party.tutorial_bytes`, `party.feedback_messages`, `party.dialogue_messages`, `party.cost_multipliers`, `party.ai_follow_state`, `party.controlled_npc`; `globals.locations`, `globals.undeclared`; `journal.empty_ids`; `nfo.time_played`, `nfo.portraits`; and `globals.scripts_off`, `journal.scripts_off`, `locals.scripts_off` when scripts are off.

### 12.3 Open

Still to be checked in the original game: load events on a save load, `CreatnScrptFird`, the hit-point rule, an autosave without its module archive, and that the saved GIT is authoritative. Unchanged: pifo against the module IFO, and an autosave without its module.

### 12.4 KotOR II saves (2026-12-11)

**Evidence.** Behaviour descriptions of the KotOR II save layout (EXACT, medium confidence; KotOR II with TSLRCM 1.8.6 and K2CP 1.6.3); the live-play round trip and Steam Remote Storage timing are UNKNOWN. Further descriptions cover `CurrentForm`, `BonusForcePoints`, `PT_INFLUENCE`, the puppet fields, and the pools and swoop fields. **Checked against original saves on 2026-12-12**: every label and type below that occurs in them is as described, the 16-byte cuts included. The reader is lenient with the additions (a field of another kind is dropped with a warning that the load report counts) and strict only on bounds.

**Labels are cut to 16 bytes.** A GFF label holds at most 16 bytes (`cotoroid_formats::gff::MAX_LABEL_LEN`; the writer refuses longer ones), so the game cuts the longer documented names, as KotOR I's `PT_CONTROLLED_NP` and `PT_COST_MULT_LIS` already show. `cotoroid-save/src/labels.rs` writes each label once, already cut, beside the research's name, and the test `every_label_is_the_research_name_cut_to_16_bytes` checks that every label is at most 16 bytes and exactly its research name cut at 16. The names that change: `PT_ITEM_COMPONENT` -> `PT_ITEM_COMPONEN`, `BaseCNPCAlignment` -> `BaseCNPCAlignmen`, `PT_CONTROLLED_NPC` -> `PT_CONTROLLED_NP`, `PT_COST_MULT_LIST` -> `PT_COST_MULT_LIS`. Code that names a new label goes through that file (or `labels::fit`).

**Where the folders are.** `<game root>/saves/` or, with Steam Cloud on and a non-zero account id, `<game root>/cloudsaves/<account id>/`; slot folders `<6 digits> - <name>`. Discovery is not new: `cotoroid-setup` (`original_saves.rs`, `save_folders_for`) lists both for KotOR II, read-only, and `discover_saves` (any depth up to 8) finds the slot folders below either; `saves intake` takes any folder. `swkotor2.ini` `[Alias]` overrides of `SAVES` are not read (the setup only knows the install's own folders).

**Fields.**

| Row | Field | Type | Reader | Core |
|---|---|---|---|---|
| 1 | `PT_PCNAME` | CExoString | `PartyTable::player_name` | the player's name when its creature has none; counted `party.pc_name` while a companion is in the main character's place (`PlayerCreated` 0) |
| 2 | `PT_ITEM_COMPONEN`, `PT_ITEM_CHEMICAL` | DWORD | `components`, `chemicals` | the `Commerce` pools, clamped to `POOL_MAX` (`k2.pools_*`); counted `party.pools` where the game does not craft |
| 3 | `PT_SWOOP1..3` | DWORD | `swoop[3]` | `PartyState.swoop_equipped` through `set_swoop_equipped`; a row over `i32::MAX`, or one the table lacks, stays stock (`k2.swoop_refused`, `party.swoop_rows`). Most observed saves hold junk here (memory the original never set, the same from a playthrough's first save to its last) |
| 4 | `PT_NUM_PUPPETS`, `PT_PUPPETS[].PT_PUPPET_ID` | BYTE; INT, omitted -1 | `declared_puppets`, `puppets`; warning `puppet-count` on a mismatch | the active roster (at most two) |
| 5 | `PT_AVAIL_PUPS[].PT_PUP_AVAIL/SELECT` | BYTE | `available_puppets` | the available slots; `PT_PUP_SELECT` is read and not applied (the core has no puppet selection) |
| 6 | `PT_INFLUENCE[].PT_NPC_INFLUENCE` | INT, omitted -1 | `influence` | `PartyState.influence` by `World::influence_restore`: **no notice, no counter, no drift** (state, not events); `-1` and below stay unset, over 100 clamps (`k2.influence_clamped`); entries from 12 on are counted `party.influence_beyond_slots` |
| 7 | `PT_DISABLEREGEN` | INT, in the last entry of `PT_COST_MULT_LIS` (root as a fallback) | `disable_regen` | non-zero: `set_health_regen_disabled(true)` (`survival.rs`) |
| 8 | `PT_DISABLEMAP` | INT, in the last entry of `PT_COST_MULT_LIS` (root as a fallback) | `disable_map` | counted `party.disable_map` when non-zero: the core has no map switch |
| 9 | `FORFEITVIOL`, `FORFEITCONDS` | INT, in the last entry of `PT_PAZSIDELIST` (root as a fallback) | `forfeit_violations`, `forfeit_conditions` | counted `party.forfeit_fields` when non-zero: no forfeit state in the core |
| 10 | `PT_AVAIL_NPCS` of 12 | list | unchanged (bound 4096) | slots 0 to 31 are taken; an available entry past 31 is counted `party.available_beyond_table` |
| 11 | `savenfo.res`: `PCNAME`, `TIMESTAMP` (DWORD64), `REBOOTAUTOSAVE`, `PCAUTOSAVE`, `STORYHINT0..9`, `LIVECONTENT`, `LIVE1..8` | see the description | `SaveInfo::{player_name, time_stamp, reboot_autosave, pc_autosave, story_hints, live_content, live_entries}`; the `LIVEn` names are only counted | all counted `nfo.k2_fields`; nothing reads them. `GAMEPLAYHINT` and `CHEATUSED` were read already |
| 12 | `SAVEGAME.sav`: `AVAILNPC0..11`, `AVAILPUP0..2` | creature structs | `ContainerSummary::avail_pup_slots`, `SaveImage::puppet_creatures` (each kind bounded at `MAX_COMPANION_ENTRIES` = 32) | puppet creatures: see below; companions as before (`savegame.companions`) |
| 13 | creature `CurrentForm` | DWORD | struct field, read in the core | `CreatureSheet::current_form` when it is a form id (`spells.2da` 258 to 268, `is_form`); 0 is none; another number is counted `creature.form_invalid` |
| 14 | creature `BonusForcePoints` | INT, omitted 0 | same | `CreatureSheet::bonus_force_points` (see "Force points") |
| 15 | creature `BaseCNPCAlignmen` | CHAR | same | `CreatureSheet::base_good_evil`, clamped to 0..=100 (`k2.base_alignment_*`) |
| 16 | creature `AssignedPup` | INT, omitted -1 | same | the owner of puppet slot `AssignedPup` (see below) |
| 17 | creature `MaxForcePoints`, `ForcePoints`, `CurrentForce` | SHORT | same | see "Force points" |
| 18 | creature `ItemComponent`, `Chemicals`, `PlayerCreated`, `FuryDamageBonus`, `DuplicatingHead`, `UseBackupHead`, `KnownRemoveList<n>` (in `LvlStatList`) | | not read, but for the player's `PlayerCreated` (row 1) | counted `creature.k2_other` per creature that has them |
| 19 | `ClassList` of at most two, `CombatInfo`, `LvlStatList`, the three save-throw bonuses | | existing readers | unchanged: the sheet takes up to three classes and counts a fourth as before; the original's cap of two on load is not modelled |

**Where the switches sit (2026-12-19).** Measured in original saves (all of them): `PT_DISABLEMAP` and `PT_DISABLEREGEN` are fields of the last entry of `PT_COST_MULT_LIS`, `FORFEITVIOL` and `FORFEITCONDS` of the last entry of `PT_PAZSIDELIST`; none is in the root. The reader takes the field from that entry when it has it, else from the root, so a table written with them in the root still reads. The list readers only read each entry's own fields (`PT_PAZSIDECARD`; the cost list is counted), so the extra fields change neither the side deck nor the cost count. `PartyTable::to_gff` writes them the same way: in the last entry of the cost list (written with `cost_multipliers` empty entries when there are any) and of the side deck, and in the root only when the list has no entry to hold them.

**Gating (`GameTraits::original_save_k2_fields`).** A KotOR I profile reads none of the additions: a creature struct with `CurrentForm` met under KotOR I changes nothing, and `CreatureSheet::from_utc` (shared with templates) is unchanged; the creature fields are applied by a pass of the save start (`saveload/k2.rs`), not by the sheet builder. A KotOR II save (a party table with any of the additions, `PartyTable::is_kotor2`) under a profile that does not read them is **refused** with `SaveLoadError::GameMismatch` (code `game-mismatch`; text names both games) before its module is looked up, in `load_from_save`, in `check_save_game` (used by `saves load` and by the Cotoroid-save conversion, so the CLI prints `refused: game-mismatch: ...` and the first-run import and the Godot adapter get the message in `ConvertError::Content`) and nowhere is a KotOR II save half-loaded. Before this change a KotOR II save opened with a KotOR I profile would have failed late with `module-not-in-profile` (read from the code of `try_start`; not run). The reverse (a KotOR I table under KotOR II) applies nothing and notes it; its module is not in KotOR II's content, which refuses it. A frontend that shows only `ConvertError`/refusal text needs no change.

**Puppets.** `prepare_saved` appends each `AVAILPUPn` creature to the saved GIT beside the members' creatures (an active puppet whose tag is already in the GIT is that creature; no second copy). After the members have joined, `k2::puppets` makes slot `n` available when `PT_AVAIL_PUPS[n]` says so or the slot is on the roster, snapshots the creature (`player_snapshot`, so `SpawnAvailablePUP` can make it later), binds the owner and puts the creature on the active roster when `PT_PUPPETS` lists it (at most two; a third stays an available slot and is counted `k2.puppets_unbuilt`). A creature that is not active was only the source of the snapshot and is destroyed again at once. The owner of slot `p` is the first of the main character and the companions `AVAILNPC0..` (that order) whose `AssignedPup` is `p`; a second claim is counted `k2.puppet_owner_conflicts`. A slot listed with no readable creature is available, has no snapshot and cannot be spawned (`k2.puppets_unbuilt`). `PartyState.puppets` takes the entries through `World::puppet_restore_saved`, which sets state without the routines' checks, events and counters.

**Force points.** `World::derived` adds `bonus_force_points` to the stored maximum, and `MaxForcePoints` already holds it, so the stored maximum must be the base. The player's is recomputed from the levels (`apply::player_vitality`). Another creature's `ForcePoints` is the base, as in KotOR I: so it was in every real save. Without `ForcePoints`, `MaxForcePoints` less the bonus is the base and `CurrentForce` the current value. Tests: `k2_saves::a_kotor_ii_save_applies_every_addition`, `the_other_force_point_shapes_are_read_without_counting_the_bonus_twice`.

**Not carried over** (always counted, `SaveLoadReport::not_applied`): `party.pc_name` (row 1), `party.disable_map`, `party.forfeit_fields`, `party.k2_warnings`, `party.swoop_rows`, `party.pools` (a game that does not craft), `party.influence_beyond_slots`, `party.puppet_ids_invalid`, `party.available_beyond_table`, `creature.form_invalid`, `creature.k2_other`, `nfo.k2_fields`. `K2Report` (`SaveLoadReport::k2`) holds the applied counts; `cotoroid-cli saves load` prints three `kotor2` lines, the saves index entry carries `party.kotor2` (left out for a KotOR I save) and `saves scan` prints `KotOR II saves: N`.

**Open.** The round trip with the original game and cloud-sync timing; the meaning of a stored `BaseCNPCAlignmen` of 0 (applied as read); whether `PT_PUP_SELECT` means selectability; the Steam `[Alias]` override of `SAVES`; the outer-creature `BonusForcePoints` default of 7 that a behaviour description mentions (not modelled: an omitted field is 0). In-game checks of a real KotOR II save (influence, pools, swoop, puppets, forms) are unconfirmed.

### 12.5 The saved maximums against ours (2026-12-12)

The original writes `MaxHitPoints` and `MaxForcePoints` as it computed them, so every saved creature is an answer our rules can be measured against. `load_from_save` compares each with `World::derived` (`saveload/vitality.rs`, `SaveLoadReport::vitality`); nothing is applied from it. `saves load` prints the figures, and `saves load --all` the totals for the player, the members and the others.

Across original saves of both games, the saved maximums match Cotoroid's for nearly every player, member and other creature, in both games.

The few remaining misses are small and unexplained; temporary effects that are not carried over are the likely cause.

**What the player wears.** The comparison showed that an imported player's worn items never gave their properties, in either game: the saved effects replaced what the sheet had. The worn items are now switched on after the saved effects are applied (`saved_items::what_the_saved_player_wears_gives_its_properties`). A companion that leads the party in a KotOR II save (`PlayerCreated` 0) keeps its own saved bases; with no such field the player counts as created.


### 12.6 What the objects were doing (2026-12-24)

[OBS] in both games. `ActionList` of a creature, door or placeable: `ActionId`, `GroupActionId`, `NumParams` and `Paramaters` (so spelt), a list of `Type` (1 int, 2 float, 3 object id, 4 string, 5 script situation) and `Value`. One order of a script can be several entries with one `GroupActionId`.

| `ActionId` | Values | Becomes |
|---|---|---|
| 1, then 17 in its group | x, y, z, area, object, flags (1 run, 4 forced, 8 a stroll's leg), range, 0, time limit in s, ...; object, run, range, range, 1 | `MoveTo` the object, walked without the run flag; a forced move with its limit |
| 1 alone | the same | `MoveTo` the point |
| 6 | animation, speed, seconds, 1 while it waits its turn | `Animate`. The number is the original's own for the constant the script gave (10160 for `TREAT_INJURED`), not a row of `animations.2da`: the tables are `SAVED_CREATURE` and `SAVED_OBJECT` of `script/animation.rs`, checked against the constants in the scripts that queued them. KotOR II: a number below 10,000 is the row a script asked for as 10,000 and the row |
| 30 | seconds | `Wait` |
| 30, then 45 in its group | seconds; x, y, z, area of the stroll's home | `RandomWalk` with that home, resting first |
| 37 | a script situation | `DoCommand` |
| 62 | string reference | the bark |
| 12, 15, 61 (a companion follows the leader), 63 and the rest | | counted as `git.action_list.kind_<n>` |

A script situation has `Name`, `Code` (the NCS file without its 13-byte header), `InstructionPtr` (from the start of `Code`; 16 bytes after the `STORE_STATE`), and `Stack`: `BasePointer` cells of globals, then the locals up to `StackPointer`, one struct each with `Type` (3 int, 4 float, 5 string, 6 object, 16 effect, 18 location) and `Value` or `GameDefinedStrct`. An empty stack has no list. The sizes agree with the operands of the `STORE_STATE` in all but four of the situations looked at; those are counted as `command_unreadable`. The rebuilt file's digest decides whether it is the profile's script. Object 0 is the module, 1 the area.

`EventQueue` entries with `EventId` 1 are `DelayCommand` work: `EventData` is a script situation, `Day` and `Time` (ms; a day is 24 times `Mod_MinPerHour` minutes) are when it is due, against `Mod_PauseDay` and `Mod_PauseTime`.

## 13. Cotoroid-native checkpoints (ADR-0031)

This is Cotoroid's own `.cotsav` format. Sections 1–12 describe original saves; their importer and its omissions are separate from the exact native checkpoint contract. The native body is CSB-encoded `{ content: ContentManifest, animations, world: World, driver: Option<DriverState>, debug: DebugSection }`, written between steps: `animations` is the save-wide animation pool the worlds index into (ADR-0031 amendment 33) and `debug` the debug section (ADR-0059), which a restore never depends on. Restore reattaches content and requires the exact payload bytes to reproduce, and the saved snapshot hash too when the header's `protocol_version` is the build's; a save of another protocol takes the build's number and hash in its restored header (ADR-0068 amendment 1). Subsequent identical commands must give identical events and snapshots at every tick, including RNG draws and scheduled VM continuations. Kept module worlds are recursive. Driver state records next reply id and answered dialogue prompts; future scheduled commands are supplied again by the caller.

The public baseline is **container format 3, save schema version 1** (ADR-0068); the current save schema version is **2** (ADR-0055 amendment 9). The save schema version names the shape of everything the payload holds, protocol types stored in the world included; migrations follow it, not the protocol version.

### 13.1 Container format 3

All fixed-size numbers are little-endian. No bytes may follow the digest.

| Offset | Bytes | Meaning |
|---|---|---|
| 0 | 16 | ASCII `COTOROID-SAVE` followed by three zero bytes |
| 16 | 4 | format version `3` (`u32`) |
| 20 | 4 | JSON header byte length H (`u32`), at most 1,048,576 |
| 24 | H | UTF-8 JSON `NativeHeader` |
| 24 + H | 8 | stored payload byte length P (`u64`), at most 268,435,456 |
| 32 + H | P | the payload: one zstd frame (level 6, long-distance matching, window 2^27; ADR-0060) of the CSB1 body |
| 32 + H + P | 4 | thumbnail byte length T (`u32`), 0 for none, at most 1,048,576 |
| 36 + H + P | T | the thumbnail: one PNG image, at most 1024 pixels a side |
| 36 + H + P + T | 32 | SHA-256 of every preceding byte |

A file of format 1 or 2 was written by a build from before the public release and is refused before its header is read (`pre-release:<N>`); a newer format is `unsupported-version:<N>`.

The JSON header is an object with these fields. Unknown fields are ignored; a missing required field is refused (`bad-header`).

| Field | Required | Meaning |
|---|---|---|
| `format_version` | yes | `3`, as in the prefix |
| `payload_encoding` | yes | `csb1` |
| `payload_compression` | yes | `zstd` |
| `schema_version` | yes | the save schema version of the payload (ADR-0068) |
| `protocol_version` | yes | the protocol of the build that wrote it; informational |
| `writer` | yes | `cotoroid-core <version>`; informational |
| `game` | yes | `k1` or `k2` |
| `profile` | yes | the content profile (`k1-patched`, `k2-patched`, …), or a tool's name for synthetic content |
| `mod_set` | no | the applied mod-set fingerprint of a save made on a k1-modded profile (ADR-0054 decision 10) |
| `content_fingerprint` | yes | lowercase hex SHA-256 of the content manifest's canonical text (section 13.3) |
| `module`, `area` | yes | lowercase; empty for a world without one |
| `tick` | yes | the tick the world reached |
| `origin` | yes | how the run began: `{"kind": "content", "player": {…}}` (the player spec of ADR-0019, absent for the default player), `{"kind": "original-save", "sha256": …, "module": …}` or `{"kind": "tool", "name": …}`; `continued`, when present, counts the times the run went on as a new run (brought forward or migrated), each recorded in the debug section's run history |
| `kept_modules` | yes | names of the kept module worlds |
| `snapshot_hash` | yes | determinism hash of the snapshot at `tick` |
| `payload_bytes`, `payload_sha256` | yes | length and lowercase hex SHA-256 of the decompressed CSB body |
| `character` | no | `{"name": …, "classes": [{"class": <row of classes.2da>, "level": …}]}` (ADR-0067) |
| `parent` | no | the `payload_sha256` of the save the run went on from (ADR-0067); informational |
| `saved_at` | no | when the frontend wrote the save, RFC 3339 UTC; the simulation never reads it |
| `play_seconds` | no | the run's play time as the frontend counts it, in whole seconds |
| `thumbnail` | no | `{"format": "png", "width", "height", "bytes", "sha256"}`, present exactly when T > 0 |

Hex digests are lowercase SHA-256. The header's version, encoding, compression, payload and thumbnail must agree with the container; the payload must decompress to exactly `payload_bytes`. Maximum file size is `24 + 1 MiB + 8 + 256 MiB + 4 + 1 MiB + 32`. A write goes to a temporary file with a name of its own (`<name>.cotsav.<process>-<n>.tmp`), which is synced and renamed over the save; the folder is synced after the rename where the platform allows it. A temporary file a crash left behind never blocks the save.

### 13.2 CSB1 grammar

`count`, `len`, name indexes and unsigned integer values are canonical unsigned LEB128; signed integers use zigzag before LEB128. 128-bit integers and floating point bit patterns are fixed-width little-endian. Strings and names are UTF-8. A newtype struct is its contained value. The name table records field and variant names in first-encounter order.

```text
blob   = count(names) name* value
name   = varint(len) utf8-bytes
value  = UNIT | FALSE | TRUE | NONE | SOME value
       | U varint | I zigzag-varint | U128 16-bytes | I128 16-bytes
       | F32 4-bytes | F64 8-bytes | CHAR varint
       | STR varint(len) utf8-bytes | BYTES varint(len) bytes
       | SEQ varint(n) value{n}
       | MAP varint(n) (value value){n}
       | STRUCT varint(n) (name-index value){n}
       | IDENT name-index | ENUM name-index value
```

| Tag byte | Value |
|---|---|
| `00`–`04` | UNIT, FALSE, TRUE, NONE, SOME |
| `05`–`08` | U, I, U128, I128 |
| `09`–`0D` | F32, F64, CHAR, STR, BYTES |
| `0E`–`12` | SEQ, MAP, STRUCT, IDENT, ENUM |

Maps preserve their iteration order (the simulation uses ordered maps); keys may themselves be structs. Floating point values preserve exact bits, including NaNs. Decode requires complete consumption, valid tags and indexes, canonical varints, valid UTF-8 and Unicode characters. Counts are bounded by remaining bytes before allocation; nesting is at most 256 containers, the name table at most 65,536 entries, and each name at most 1,024 bytes.

### 13.3 State, content and refusals

`World` and its component types derive serde. This saves gameplay state, counters unless explicitly skipped, action queues and ids, scheduler, continuations, conversations, control and steering, sheets/effects, items, party, AI, combat, powers, presentation, locals/globals, tick and kept modules. RNG seed, stream and word position are saved for every stream. Transient output, active script frames and members in flight are not persisted. Party and presentation diagnostic counters already marked skipped restart at zero.

Content handles (program/registry engine, dialogues, UTIs, rules, talk table and transition source) are rebuilt from the selected profile and caller context; the manifest names the needed resources per world. It records program and dialogue digests, registry identity, voice-over durations, talk digest, effective rules digest, named item-template digests and static dialogue cameras. The canonical manifest text and profile determine the content fingerprint. Module data, walkmeshes, animations, sight/blocking indices and repute data are serialized as data. Header tick, module, area and kept-module names must agree with the decoded world.

Parts 24a, 24b, 24c and 24e (ADR-0031 amendment 1) add state the same way. Saved by serde: the party selection screen and its exit script, the control state's screen flag, the objects made at run time and the entity index the next one takes, forced and away moves, corpse and movement-target data, the lock, durability and item fields of player actions, and the tooling counters of the object and player-action routines. Read again from the profile and covered by the fingerprint (`cotoroid-content-v2`): the `CreateObject` templates and spawn catalog (one `spawn <kind>:<resref> <digest>` line each), `plot.2da` (`plot <digest>`), the party spawn kits (`kit <template> <digest>`) and the camera model animations of each conversation (`camera <digest>` on its `dialogue` line). The restore builds the templates and kits named in the manifest with the functions the module load uses, so a run that added programs after the load does not change what is built. The descriptors of created entities are derived from the records and the catalog. Script iterators live inside one script run and are never saved. A restore refuses a save whose party table and control state disagree about an open party selection screen.

The rules digest is SHA-256 of the CSB-encoded effective `RulesTables`, including all typed rows with retained extra columns, loaded table names and per-class attack/save maps. It checks resolved rules semantics rather than raw 2DA whitespace/layout. An item-template digest hashes a CSB tuple of canonical GFF bytes from the retained fields and the typed UTI resref, tag, base item, stack size, charges, plot/identified/stolen flags and property count. The digests are captured from loaded content and compared with reloaded content before continuation.

Container errors carry stable codes: `io`, `too-large:<part>`, `truncated:<part>`, `bad-magic`, `pre-release:<N>`, `unsupported-version:<N>`, `bad-header`, `header-mismatch:<field>`, `trailing-bytes`, `file-digest`, `payload-digest`, `decompress`. Core restore distinguishes `file`, `schema:<N>`, `game`, `profile`, `decode`, `invalid`, `content:<kind>`, `mismatch`, `unsafe`, `migration:<N>` and `stopped`. Failed restore does not authorize a partial world. Checksums detect corruption, not authenticity.

Named-field decoding ignores unknown fields, but exact payload re-encoding must pass, so a save of another schema is not loaded by accident: a schema change bumps the save schema version and registers a migration step (section 13.6). The schema is pinned by committed synthetic saves of each game and by the list of every field and variant path they write (ADR-0068 decision 3).

### 13.4 Paths and entry points

The optional `cotoroid_saves` key resolves bare native-save names; `.cotsav` is added when no extension is given. It names the configured Cotoroid saves folder, one per game (`[k2].cotoroid_saves` for KotOR II; ADR-0064 amendment 7). The game keeps each playthrough's saves in a folder of their own below it, `<run>/<name>.cotsav` (ADR-0067); `run/name` names one. Writes under original-save `inbox`, `own` and `community` are refused. Never commit native saves.

CLI: repeat `module run … --save-at N:PATH`; resume with `module run --from-cotoroid-save PATH --ticks M` and the same future command flags. `M` is an absolute tick, not a duration. Compare the original run's `resume check` hash and snapshot chain after N with the resumed run's `resumed run` values. `saves cotoroid inspect PATH` validates the container and reports its header without resuming gameplay. `--steer-follow` is refused by the resumable runner.

Godot uses core save/restore through F5/F9 (`--quicksave=<path>` selects their file) and `--load=<path>`; `--from-save=<id>` invokes the original importer. The frontend reasserts its held input after load. Original-save omissions in section 12 are not repaired merely by resaving the resulting world as a native checkpoint. Outstanding checks are those of section 12.

### 13.5 Stealth state in a checkpoint (2026-11-15, ADR-0024 amendment 13)

The world's `stealth` object is left out while default. Its fields, each omitted at its default: `active` (creatures in stealth mode), `xp_enabled`, `max_xp`, `decrement`, `solo_before`, `countdowns` (observer, end tick, due), `area` (what the area file declared) and, new, `scans`: per active observer its `next` evaluation tick and the last results (target, sight, hearing, roll, bonus). The area's stealth pool (`StealthXPCurrent`) is `objects.stealth_xp`, saved with the area's world and **not** refilled on return. `perception.party_ranges` (ranges.2da rows 12, 11, 18) is saved when the table has any.

### 13.6 Migration from an earlier save schema (ADR-0055, ADR-0068)

A checkpoint whose header `schema_version` is below the build's and at least `MIGRATION_FLOOR` (1, the public baseline) is migrated before it is decoded: the payload is read as a CSB1 tree (struct fields and variants by name, values in order), each registered step from the save's schema version to the build's rewrites the tree, and the tree is written back as CSB1 with its name table rebuilt in first-use order (for a payload the encoder wrote, reading and writing gives the same bytes). The result decodes into the build's types; per-world fixes then run on the current and every kept world. Header-against-payload checks (tick, module, area, kept modules) apply; the header's content fingerprint, snapshot hash and payload digest are the old build's and are not compared with the migrated world. A migrated run is a new run: its header's `origin.continued` goes up by one. A schema version below the floor or above the build's is refused (`schema:N`); a step that refuses, or a missing step, is `migration:N`. The steps and the fixture rule are in ADR-0055 and ADR-0068. Saves from before the public release (container format 1 or 2) are not migrated.
