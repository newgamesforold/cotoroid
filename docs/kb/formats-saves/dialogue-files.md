<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Dialogue and journal files

Area: formats and saves
Games: KotOR I partial (layout Confirmed, run-time meaning Provisional), KotOR II partial (layout Confirmed, condition and parameter rules Provisional)
Last reviewed: 2026-12-17

A conversation is stored as a DLG file: a graph of spoken lines with the conditions, scripts, camera directions and journal updates that go with them. A journal is stored as a JRL file: a list of quests, each with its states. A DLG moves a quest by naming a journal category and an entry number. This page covers the files. How a conversation runs (who speaks, how timing works, the camera) is in [conversations](../scripts-dialogue/conversations.md) and [conversation camera](../scripts-dialogue/conversation-camera.md).

## Summary

- A DLG is a GFF file ([gff](gff.md)) with the file-type tag `DLG ` and version `V3.2`. Its resource type id is 2029.
- The graph has three lists. **Entries** are lines of the non-player side. **Replies** are lines the player can choose. The **starting list** links to the entries that can begin a conversation.
- The graph alternates. A starting link and a reply link point at entries. An entry's links point at replies. Each link can carry a condition script.
- A node can carry an action script that runs when the line is spoken, a voice-over reference, a delay, camera fields, animation lists, a screen fade, and a journal update.
- KotOR II adds a second action script and a second condition script, five integer parameters and a string for each script slot, an inversion flag per condition, and a flag that says how two conditions combine.
- A JRL is a GFF file with the tag `JRL `. Its resource type id is 2056.

## KotOR I

### The DLG root

The root struct holds the settings of the whole conversation and the three lists.

| Field | Type | Meaning |
| --- | --- | --- |
| `DelayEntry`, `DelayReply` | DWORD | A default delay for entries and replies. |
| `NumWords` | DWORD | A word count kept by the editor; no run-time meaning. |
| `EndConversation`, `EndConverAbort` | CResRef | Scripts run when the conversation ends normally or is aborted. Empty means none. |
| `Skippable` | BYTE | Whether the player may skip lines. |
| `CameraModel` | CResRef | Camera model for scripted conversations. |
| `ConversationType` | INT | Presentation style. Three values occur. |
| `ComputerType` | BYTE | Presentation for a terminal conversation. |
| `AmbientTrack` | CResRef | Music played during the conversation. |
| `AnimatedCut`, `OldHitCheck`, `UnequipHItem`, `UnequipItems` | BYTE | Flags. |
| `VO_ID` | CExoString | Prefix shared by the voice-over names of the conversation. |
| `EntryList`, `ReplyList`, `StartingList` | List | The graph. |
| `StuntList` | List | Stunt participants: a participant tag and a model. |

Status: Confirmed for the field list and types (content structure; xoreos `6774724d`, reone `9417f636` and KotOR.js `002dfe03` agree on the labels). The meaning of the flags other than `Skippable` and the end scripts is Provisional; no source shows what they change.

### Entries and replies

Entries and replies share one struct shape. The struct id of a node is its index in its list.

| Field | Type | Meaning |
| --- | --- | --- |
| `Speaker` | CExoString | The speaker's tag (entries only). Empty means the conversation's owner. |
| `Listener` | CExoString | Tag of whoever is spoken to. |
| `Text` | CExoLocString | Either a talk-table reference or embedded text, or empty. |
| `VO_ResRef` | CResRef | Voice-over sound. Replies also carry the field, although the player is not voiced and the sounds do not exist. |
| `Sound`, `SoundExists` | CResRef, BYTE | A sound effect; the flag is only an editor aid. |
| `Script` | CResRef | Action script fired as the line is spoken. |
| `Delay` | DWORD | A pause ahead of the line. `0xFFFFFFFF` means none. |
| `Comment` | CExoString | Editor note. |
| `Quest`, `QuestEntry` | CExoString, DWORD | Which journal category, and which of its states, the line sets. |
| `PlotIndex`, `PlotXPPercentage` | INT, FLOAT | Plot-experience row (`-1` for none) and the share of it. |
| `WaitFlags`, `CameraAngle`, `CameraID`, `CameraAnimation`, `CamFieldOfView`, `CamHeightOffset`, `TarHeightOffset`, `CamVidEffect` | mixed | Camera direction for the line. |
| `FadeType`, `FadeColor`, `FadeDelay`, `FadeLength` | BYTE, vector, FLOAT | A screen fade around the line. |
| `AnimList` | List | Animations: a participant tag and an animation number each. |
| `RepliesList` | List | Outgoing links to replies; only entries have it. |
| `EntriesList` | List | Outgoing links to entries; only replies have it. |

Status: Confirmed for the layout (content structure). The meaning of each camera field is not described here; see [conversation camera](../scripts-dialogue/conversation-camera.md).

The `SoundExists` label repeats many times inside the same struct in some files shipped as base content. Readers keep the first occurrence. The file still parses, so a reader must not treat a repeated label as fatal.

### Links

A link struct sits in a list of links; its struct id is its position in the list.

| Field | Type | Meaning |
| --- | --- | --- |
| `Index` | DWORD | Position in the list the link points into. |
| `Active` | CResRef | Condition script gating the link. A true result lets the link be offered; an empty name means always. |
| `IsChild` | BYTE | Marks a link to a shared node. Starting-list links lack it. |
| `LinkComment` | CExoString | Editor note. |

The target list depends on where the link lives:

| Link list | Points into |
| --- | --- |
| `StartingList` | `EntryList` |
| An entry's `RepliesList` | `ReplyList` |
| A reply's `EntriesList` | `EntryList` |

Status: Confirmed for the layout and for the target lists (content structure: in the shipped files no index is out of range and no node carries the wrong kind of link list). That a link with a condition is offered only when the script returns true is Provisional (xoreos `6774724d` evaluates it that way; no other evidence kind has been recorded).

A graph may loop. A reply can link back to an earlier entry, so a conversation can return to an earlier point. Loops are normal and not an error. Every node in the shipped files can be reached from a starting link.

### Scripts on a DLG

A DLG names scripts in four places.

| Place | Field | Runs |
| --- | --- | --- |
| Root | `EndConversation` | When the conversation ends. |
| Root | `EndConverAbort` | When the conversation is aborted. |
| Node | `Script` | When the line is spoken. |
| Link, starting link | `Active` | When the link is checked for offering. |

A condition script returns an integer, and any non-zero value counts as true. Condition scripts may have side effects, because they are ordinary scripts. The exact moment a condition runs is described in [conversations](../scripts-dialogue/conversations.md). The scripts are compiled NCS ([scripts-format](scripts-format.md)).

KotOR I files carry no script parameters at all.

### Journal fields on a node

A node with `Quest` and `QuestEntry` updates the journal when it is spoken. `Quest` is a category tag of the journal. `QuestEntry` is an entry id of that category. KotOR.js `002dfe03` applies the update; xoreos `6774724d` reads and stores the fields only. Whether the tag is compared with or without regard to case is not established. In the shipped content the tags of the journal and of DLG nodes agree exactly, so the question does not arise in practice.

Status: Provisional.

### `Delay`

KotOR.js `002dfe03` masks `Delay` with `0xFFFFFFFF` and treats the result as a wait. xoreos `6774724d` ignores the field. The value `0xFFFFFFFF` is "none" and is by far the most common value on replies. The unit of a real value is not established.

Status: Unknown for units and effect.

### The journal file (JRL)

A journal is a GFF with a root list `Categories`. KotOR I has one global journal. A category is a quest; its entries are the states of the quest.

Category struct (its struct id is its index):

| Field | Type | Meaning |
| --- | --- | --- |
| `Tag` | CExoString | The name a DLG node or a script uses. |
| `Name` | CExoLocString | Quest title. A talk-table reference in every shipped case. |
| `Priority` | DWORD | Sort priority; small values. |
| `PlotIndex` | INT | Plot-experience row, `-1` for none. |
| `PlanetID` | INT | Planet, `-1` for none. |
| `Comment` | CExoString | Editor comment. |
| `Picture` | WORD | Rarely present. |
| `XP` | DWORD | Rarely present. |
| `EntryList` | List | The states. |

Entry struct (its struct id is its position in the category):

| Field | Type | Meaning |
| --- | --- | --- |
| `ID` | DWORD | The number a node or script names. |
| `End` | WORD | A non-zero value flags a closing state of the quest. |
| `Text` | CExoLocString | Journal text. A talk-table reference in every shipped case. |
| `XP_Percentage` | FLOAT | Share of the category's plot experience paid when the quest enters this state. |

Properties of the shipped journal (content structure, Confirmed): category tags are unique and non-empty; entry ids are unique inside a category; some categories have no `End` entry, so those quests are never marked complete by the journal alone. Patching the base game adds entries that are end states of existing categories; it adds no category.

Other JRL resources exist in a few module archives. They parse the same way; the global journal is the one the quest system uses.

## KotOR II

### What is the same

The file-type tag, version, root fields, entry and reply fields, link fields, target lists and the JRL layout are the same as in KotOR I. Status: Confirmed for the DLG layout (content structure: KotOR II files parse with the KotOR I layout, and the additions below are the only new labels). Whether the JRL layout is the same in KotOR II: Not checked.

### What is new in a KotOR II DLG

Every DLG shipped for the patched KotOR II carries the additions. KotOR I files carry none of them.

On a link:

| Field | Type | Meaning |
| --- | --- | --- |
| `Active2` | CResRef | A second condition script. |
| `Not` | BYTE | Inverts the first condition. |
| `Not2` | BYTE | Inverts the second condition. |
| `Logic` | INT | How the two conditions combine. |
| `Param1`..`Param5`, `ParamStrA` | INT, CExoString | Five integers and a string handed to the first condition. |
| `Param1b`..`Param5b`, `ParamStrB` | INT, CExoString | The same for the second condition. |

On a node:

| Field | Type | Meaning |
| --- | --- | --- |
| `Script2` | CResRef | A second action script. |
| `ActionParam1`..`ActionParam5`, `ActionParamStrA` | INT, CExoString | Parameters for `Script`. |
| `ActionParam1b`..`ActionParam5b`, `ActionParamStrB` | INT, CExoString | Parameters for `Script2`. |
| `NodeUnskippable` | INT | Prevents skipping the line. |
| `Emotion`, `FacialAnim` | INT | Emotion row and facial animation. |
| `AlienRaceNode` | INT | Race row used for a generic voice. |
| `PostProcNode` | INT | A post-processing effect for the line. |

On the root: `AlienRaceOwner` and `PostProcOwner`. The editor also writes bookkeeping labels (such as a node id and a next-node id). Their types differ from file to file; a reader keeps them without interpreting them.

Status: Confirmed for the labels and their types (content structure). The meaning of `NodeUnskippable`, `FacialAnim`, `PostProcNode` and `PostProcOwner` is Unknown.

### Evaluating a link's conditions

Provisional (behaviour description; not yet observed in play or saves). It covers a starting-list link, an entry's link to a reply, and a reply's link to an entry.

1. A link has up to two condition slots: `Active` with `Not`, `Param1`..`Param5`, `ParamStrA`; and `Active2` with `Not2`, `Param1b`..`Param5b`, `ParamStrB`. A slot is populated when its script name is non-empty.
2. The slots are visited in order, first then second. Before a slot's script runs, the slot's own five integers and its string are bound for that run. An omitted integer is zero. An omitted string is empty.
3. A non-zero inversion flag turns the slot's result around. An empty slot is omitted entirely, and its inversion flag has no effect.
4. With one populated slot, that slot's (possibly inverted) result is the result of the link's condition gate.
5. With two populated slots, `Logic` decides the combination. Absent or zero means AND. Any non-zero value means OR.
6. Both scripts always run. The second runs even when the first already decides the outcome, so a second script's side effects happen either way.
7. With no populated slot, the condition gate passes.

Other gates that select a link (for example, whether a line is selectable at all) are separate and still apply. What happens when a condition script fails or changes the active conversation is Unknown.

### Node actions

For a node with both action scripts populated:

1. `Script` runs first, with `ActionParam1`..`ActionParam5` and `ActionParamStrA`.
2. After it returns normally, `Script2` is attempted with `ActionParam1b`..`ActionParam5b` and `ActionParamStrB`.
3. The pair is dispatched without checking conversation state between the two. If the first script ended or replaced the conversation, the second is still attempted; whether it executes successfully after that is Unknown.
4. An empty slot is skipped.

Status: Provisional.

### Reading the parameters from a script

KotOR II adds an engine routine, `GetScriptParameter`, that scripts use to read these values (it takes an index of 1 to 5). Rules, all Provisional:

- An index outside 1 to 5 returns zero.
- A valid index returns the integer of the latest bound set. The string getter returns the latest bound string.
- A plain synchronous call from one script into another, and the return, leave the set untouched unless a new set is bound meanwhile. Later calls made in that script environment keep reading the same values until replaced.
- The values of the set before anything has bound one are Unknown.

### Generic voice for alien speakers

When a line has no authored voice for an alien speaker, KotOR II can pick one from a table. Provisional:

1. A positive `AlienRaceNode` on the node selects the row of the alien voice table.
2. If the node has no positive race, a positive `AlienRaceOwner` on the root supplies the row, but only when the node's `Speaker` is blank (the conversation's owner is speaking).
3. The node's `Emotion` selects a row of the emotion table. That row's `LABEL` column names the column of the alien voice table to read.
4. A successful, non-empty cell is the voice resource name.
5. If the lookup does not yield a name, the authored `VO_ResRef` is used.

KotOR I has no `AlienRaceNode`, `AlienRaceOwner` or `Emotion` fields.

## Edge cases

- A link whose `Index` is past the end of its target list is bad. A reader reports it and does not follow it. No shipped file has one in either game.
- A crossed list is an entry that has an `EntriesList` or a reply that has a `RepliesList`. xoreos `6774724d` takes whichever list exists without checking the kind. No shipped file has a crossed list.
- A node with empty `Text` and no voice can exist. The engine's treatment of such a node is described in [conversations](../scripts-dialogue/conversations.md).
- `StartingList` links never carry `IsChild`. Links inside nodes do on some links and not on others.
- Wrong-typed or repeated known labels occur in base content (the repeated `SoundExists`). A reader must keep reading and must not stop.
- A journal category with no `End` entry is valid. What a node that names a category tag missing from the journal does is Unknown.
- Two journal entries of one category with the same id would make an update ambiguous. None exists in the shipped journal.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| DLG root, node and link field layout | Confirmed | Confirmed | content structure; reference engine (xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03`); synthetic test `kotor2_fields_are_modelled_and_round_trip` |
| KotOR I files carry none of the KotOR II fields | Confirmed | Not checked | content structure; synthetic test `a_kotor1_file_has_no_k2_fields` |
| Link target lists (starting to entries, entry to replies, reply to entries) | Confirmed | Confirmed | content structure |
| A link is offered when its condition returns true | Provisional | Provisional | reference engine (xoreos `6774724d`) |
| Journal update from `Quest` and `QuestEntry` | Provisional | Not checked | reference engine (KotOR.js `002dfe03`) |
| `Delay` unit and effect | Unknown | Unknown | reference engine (xoreos `6774724d` ignores it; KotOR.js `002dfe03` waits on it) |
| Two conditions combine by `Logic` (0 = AND, non-zero = OR) | Not checked | Provisional | behaviour description; synthetic tests in the `dialogue_params` integration suite of `cotoroid-core` (`active2_and_not_combine_by_logic_and` and the OR case) |
| Both condition scripts always run | Not checked | Provisional | behaviour description; synthetic test in the `dialogue_params` suite (the second condition runs even when the first has settled the result) |
| `Script2` is attempted after `Script` with no conversation check | Not checked | Provisional | behaviour description; synthetic test in the `dialogue_params` suite (`Script2` after the first script ends the conversation) |
| Script-parameter getter rules | Not checked | Provisional | behaviour description |
| Alien-race voice lookup | Not checked | Provisional | behaviour description |
| JRL layout | Confirmed | Not checked | content structure; reference engine (KotOR.js `002dfe03`, field labels) |

## In Cotoroid

Departures: journal tags match exactly, because no source says how the original compares ([specs/formats/jrl.md](../../../specs/formats/jrl.md)); the KotOR II fields are read when a file has them, not by game ([specs/formats/dlg.md](../../../specs/formats/dlg.md), [specs/games.md](../../../specs/games.md)). The conversation rules Cotoroid runs: [specs/dialogue.md](../../../specs/dialogue.md), [ADR-0018](../../adr/0018-dialogue-runtime.md).

## Open questions

- (KotOR I) What unit does a real `Delay` value use, and does it change the pacing of a line?
- (KotOR I) Is a journal category tag compared with or without regard to case?
- (KotOR I) What do `ConversationType` values 0, 1 and 2, `ComputerType`, `AnimatedCut`, `OldHitCheck`, `UnequipHItem` and `UnequipItems` change?
- (KotOR II) What happens when a condition script errors, or changes the active conversation while a link is being checked?
- (KotOR II) Does `Script2` run successfully after the conversation has ended or been replaced by `Script`?
- (KotOR II) What do the script-parameter getters return before any set has been bound?
- (KotOR II) What do `NodeUnskippable`, `FacialAnim`, `PostProcNode` and `PostProcOwner` change, and what do the skip controls do?
- (KotOR II) Are the journal file layout and the quest-update behaviour of a node the same as in KotOR I?
- (KotOR II) Is every rule in "Evaluating a link's conditions" confirmed in live play on the patched game?
