# DLG (conversations)

Implementation: `crates/cotoroid-formats/src/dlg.rs` over the GFF reader (`specs/formats/gff.md`). Shared helpers: `crates/cotoroid-formats/src/gffview.rs`. Where this spec and the code differ, the code and its tests are authoritative.

How the core runs a conversation (entry selection, conditions, timing, scripts, the journal) is `specs/dialogue.md` (ADR-0018).

Resource type id 2029, GFF file-type tag `DLG ` (version `V3.2`). A DLG is a conversation graph: NPC lines (**entries**), player lines (**replies**), and a **starting list** of the entries a conversation may open with. The file carries no timing of its own beyond a per-node `Delay`; voice-over lengths come from the WAV headers (`specs/formats/wav.md`).

## References

Commits confirmed with `git -C <tools>/<dir> rev-parse --short HEAD` (read-only, under `<lab>/tools/`):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d` | `src/aurora/dlgfile.cpp`, `dlgfile.h` (field names, link evaluation, `RepliesList` / `EntriesList` fallback) |
| reone (GPL-3.0) | `9417f636` | `src/libs/resource/parser/gff/dlg.cpp` (the generated field inventory for K1 and K2) |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/resource/DLGObject.ts`, `DLGNode.ts` (root and node fields, journal update on a node, `Delay` masking) |
| PyKotor (oracle, licence unclear) | `5b7fb9c6` | `Libraries/PyKotor/src/pykotor/resource/generics/dlg.py` (field names only) |

Nothing was ported. Field labels are facts about the format; the code was written from the labels and the survey below. Hence no `docs/THIRD_PARTY.md` entry.

## Structure

All integers and floats are GFF scalars; the types below are the ones the real files use. The reader accepts any integer type for an integer slot if the value fits (see "Typed view").

### Root struct (id `0xFFFFFFFF`)

| Label | Type | Meaning |
|---|---|---|
| `DelayEntry`, `DelayReply` | DWORD | seconds before each entry / reply (0 in every K1 file) |
| `NumWords` | DWORD | word count (an editor statistic) |
| `EndConversation`, `EndConverAbort` | CResRef | scripts run when the conversation ends / is aborted (empty = none) |
| `Skippable` | BYTE | lines may be skipped |
| `CameraModel` | CResRef | cutscene camera model |
| `ConversationType` | INT | conversation style (0, 1 and 2 occur) |
| `ComputerType` | BYTE | computer-terminal presentation |
| `AmbientTrack` | CResRef | music during the conversation |
| `AnimatedCut`, `OldHitCheck`, `UnequipHItem`, `UnequipItems` | BYTE | flags |
| `VO_ID` | CExoString | prefix of the conversation's voice-over resrefs |
| `EntryList` | List | NPC lines |
| `ReplyList` | List | player lines |
| `StartingList` | List | starting links |
| `StuntList` | List | stunts: `Participant` (CExoString), `StuntModel` (CResRef) |

### Entry and reply struct (struct id = index in its list)

| Label | Type | Meaning |
|---|---|---|
| `Speaker` | CExoString | tag of the speaker (entries only; empty = the conversation owner) |
| `Listener` | CExoString | tag of the object addressed |
| `Text` | CExoLocString | a talk-table reference, embedded substrings, or neither |
| `VO_ResRef` | CResRef | voice-over WAV |
| `Sound`, `SoundExists` | CResRef, BYTE | a sound effect; the flag is an editor field |
| `Script` | CResRef | action script run when the line is spoken |
| `Delay` | DWORD | delay before the line (`0xFFFFFFFF` on 26,480 of 27,465 replies: "none") |
| `Comment` | CExoString | editor comment |
| `Quest`, `QuestEntry` | CExoString, DWORD | journal category tag and the entry id to set |
| `PlotIndex`, `PlotXPPercentage` | INT, FLOAT | plot XP index (`-1` none) and share |
| `WaitFlags`, `CameraAngle`, `CameraID`, `CameraAnimation`, `CamFieldOfView`, `CamHeightOffset`, `TarHeightOffset`, `CamVidEffect` | DWORD / INT / WORD / FLOAT | camera |
| `FadeType`, `FadeColor`, `FadeDelay`, `FadeLength` | BYTE, Vector, FLOAT | screen fade |
| `AnimList` | List | `Participant` (CExoString) + `Animation` (WORD) |
| `RepliesList` | List | links to **replies** (entries only) |
| `EntriesList` | List | links to **entries** (replies only) |

### Link struct (struct id = position in the list)

| Label | Type | Meaning |
|---|---|---|
| `Index` | DWORD | index into the target list (`ReplyList` for an entry's `RepliesList` and `EntryList` for a reply's `EntriesList` and for the starting list) |
| `Active` | CResRef | conditional script: the link is offered only if it returns true (empty = always) |
| `IsChild` | BYTE | child link of a shared node (starting-list links do not carry it) |
| `LinkComment` | CExoString | editor comment |

### Knights of the Old Republic II additions

The references (reone, KotOR.js, xoreos) also read `Script2`, `ActionParam1`..`5`(`b`), `ActionParamStrA`/`B` on nodes, and `Active2`, `Param1`..`5`(`b`), `ParamStrA`/`B`, `Not`, `Not2`, `Logic` on links, plus `Emotion`, `FacialAnim`, `NodeID` and others. **None occurs in a K1 file** (count 0 in both profiles, so K1 conversations have no script parameters).

**Modelled since 2026-12-10.** All 1,269 KotOR II DLGs of `k2-patched` carry them, and the scan's unmodelled-field count is 0.

- **Links:** `not`, `active2`, `not2`, `logic`, `params` (`Param1..5`, `ParamStrA`) and `params2` (`Param1b..5b`, `ParamStrB`). Types: `Not`/`Not2` BYTE, `Logic` and the params INT, `Active2` ResRef, the strings ExoString.
- **Nodes:** `script2`, `script_params` (`ActionParam1..5`, `ActionParamStrA`), `script2_params` (`ActionParam1b..5b`, `ActionParamStrB`), `node_unskippable`, `emotion`, `facial_anim`, `alien_race_node` and `post_proc_node`.
- **Header:** `alien_race_owner` and `post_proc_owner`.
- **Kept in `Extra`:** editor bookkeeping is not counted as unmodelled (`EDITOR_LABELS`: `RecordVO`, `RecordNoVOOverri`, `VOTextChanged`, `NodeID`, `Changed`, `RecordNoOverri`, `RecordNoVO`, `DeletedVOFiles`, `NextNodeID`, `EditorInfo`). Their GFF types differ between files, so a typed slot would break the write-back type check.

KotOR I files parse exactly as before, with every new slot absent. Semantics are in `specs/dialogue.md` §4.

## Typed view (`Dlg`)

* `Dlg::from_gff` / `Dlg::parse` never panic. The only errors are a wrong file-type tag, a GFF error, and one of `EntryList`, `ReplyList`, `StartingList`, `StuntList` being present but not a list.
* Every field of every struct ends up in a typed slot or in the struct's `Extra`. A known label with a value of the wrong type or magnitude, or a second occurrence of a label, goes to `Extra` and adds a `FieldAnomaly` (`WrongType` or `Duplicate`); the first well-typed occurrence wins. A typed slot is an `Option`, so absence is preserved.
* Node and link `struct_id` are kept. `Dlg::to_gff` / `to_bytes` write the view in a fixed field order (extras last). It is a way to build synthetic files and to check that a view lost nothing (the scan compares struct and field counts before and after), not a byte-preserving writer; the GFF layer stays the byte-exact layer.
* `Dlg::validate` checks, without trusting the file:
  * every link's `Index` is present and below the length of the list it points into (see "Link targets" below); a bad link is an issue and is **not followed**;
  * an entry with a non-empty `EntriesList`, or a reply with a non-empty `RepliesList`, is a `WrongLinkList` issue (the xoreos reader takes whichever list exists and does not check; Cotoroid reports it and follows only the proper list);
  * reachability from the starting list (iterative, so a long chain cannot overflow the stack) and the number of back edges of a depth-first walk (loops back to an earlier line are normal in conversations; the count is information, not an error).
* Reference extraction: `script_refs()` (end scripts, node actions, link and starting conditions, empty names skipped), `sound_refs()` (voice-over and effect), `strref_refs()`, `quest_refs()`, `empty_text_nodes()`.

Link targets: starting list -> entries; an entry's `RepliesList` -> replies; a reply's `EntriesList` -> entries.

## Where the references disagree

* **Link lists.** xoreos reads `RepliesList` if present, else `EntriesList`, for any node; reone and KotOR.js model them per node kind. Cotoroid keeps both and reports crossings. No real file has one (see below).
* **`Delay`.** KotOR.js masks it with `0xFFFFFFFF` and uses it as a wait; xoreos ignores it. Units are not asserted here; `0xFFFFFFFF` is "none". The unit is provisional.
* **Quest reference.** KotOR.js updates the journal from `Quest` + `QuestEntry` on the node; xoreos only stores them. Neither says how a tag is compared; Cotoroid's checker matches exactly and counts an ASCII-case-insensitive match separately (no case-only match occurs, see the invariants).

## Real files (structure observed)

Surveyed over the DLGs that win in the resource stack (the global layers plus each module's winning capsule): vanilla 1,167 DLGs, K1CP 1,178 (1,189 copies when the 11 `templates.bif` copies that Override replacements shadow are counted). Only counts are recorded here.

| | k1-vanilla | k1-patched |
|---|---|---|
| DLGs / entries / replies | 1,167 / 24,339 / 27,465 | 1,178 / 24,433 / 27,561 (winners) |
| Links (nodes' lists / starting list) | 68,521 / 3,816 | 68,771 / 3,836 |
| Labels left in `Extra` | `SoundExists` (the duplicates) | `SoundExists` (duplicates) and `EditorInfo` on the root of 15 DLGs |
| Field anomalies (`Duplicate` `SoundExists`, nothing else) | 27,320 extra fields, all in the 32 DLGs of `templates.bif` (13,425 on entries, 13,895 on replies); no module DLG has any | 7,040, in the 21 `templates.bif` DLGs that K1CP does not replace; the 11 Override replacements and the rewritten module DLGs have none |
| Root `Skippable` 0 / 1 | 70 / 1,097 | |
| Root `ConversationType` 0 / 1 / 2 | 737 / 114 / 139 (990 files carry the field) | |
| Root end scripts set (`EndConversation` / `EndConverAbort`) | 103 / 92 | |
| Link struct ids | position in its list (0..21 for entries, 0..18 for replies) | |
| `IsChild` on node links 0 / 1 | 47,988 / 20,533 | |
| Entries with `Speaker` set | 5,465 of 24,339 | |
| Replies with `Delay` = `0xFFFFFFFF` | 26,480 of 27,465 | |
| Nodes with `Quest` set | 629 entries, 210 replies | |

Observations used by the invariants (`content check`): no link index is out of range, no node has a wrong-kind link list, and every node is reachable from a starting link, in both profiles. Replies carry a `VO_ResRef` on 19,640 of 27,465 nodes although the player is not voiced; none of those WAVs exists.
