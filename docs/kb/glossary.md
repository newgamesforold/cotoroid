<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Glossary

Last reviewed: 2026-12-17

The terms the knowledge base pages use that a newcomer is unlikely to know: engine words, file formats and the project's own labels. Each entry is short and points to the page that explains it. Where a term differs between the two games, the entry says so. The status of every claim stays on the linked page, not here. Read [README.md](README.md) for the evidence kinds and statuses named in the pages, and [index.md](index.md) for the page list.

## Terms

Terms that exist in only one game, or differ between the games, say so in their entry.

### 2DA

A table of strings with named columns and one row per entry, which tells the engine how something behaves (what a class gets, what an item does). Row ids are zero-based positions. A table replaces another of the same name as a whole; there is no row-level merge. See [2da-tlk.md](formats-saves/2da-tlk.md).

### Action queue

The ordered list of orders (move, attack, cast, animation) that every creature, door and placeable holds. Scripts fill it with `Action...` routines and empty it with `ClearAllActions`; only the front order runs. See [action-queue.md](scripts-dialogue/action-queue.md).

### Activation property

An item property that makes using the item cast a spell-like power at a target. Medical kits, stims, repair kits and grenades work this way. See [item-use.md](rules-combat/item-use.md) and [item-properties.md](rules-combat/item-properties.md).

### Alignment

A creature's position between the light and dark ends. It changes the Force point price of powers and, at the extreme ends, gives a class-dependent benefit (see [Mastery](#mastery)). KotOR I. See [force-powers.md](rules-combat/force-powers.md). In KotOR II, companion influence bends a companion's alignment ([progression.md](rules-combat/progression.md)).

### Angle (camera)

The number on a conversation line or reply that says how the camera frames it: 0 means pick for me, 1 to 3 are dynamic framings, 5 keeps the current shot, 6 uses a camera placed in the area. See [conversation-camera.md](scripts-dialogue/conversation-camera.md).

### Area

The part of a module where play happens: its rooms, walkmeshes and every placed object. See [modules-and-areas.md](world-ai/modules-and-areas.md).

### Attack mode

One of six combat stances that change accuracy, defence and damage for each roll. See [combat-rounds.md](rules-combat/combat-rounds.md).

### Balance table

KotOR II only. A table that scales some creatures (attack, damage, hit points, defence, saves, effective level, experience paid) to the player's level at the moment the creature is met. KotOR I has none. See [difficulty.md](rules-combat/difficulty.md) and [creature-ai.md](world-ai/creature-ai.md).

### Bark

A short spoken line a creature says without opening a dialogue view; also called a one-liner. Nothing is established for the original (KotOR I); KotOR II not checked. Not to be confused with the "selection barks" of [voice-and-lipsync.md](scripts-dialogue/voice-and-lipsync.md), which are voice-set reaction lines, a different sense. See [conversations.md](scripts-dialogue/conversations.md#one-liners-barks).

### BIF

A bulk data archive that holds only bytes, offsets and resource types. Its names live in the KEY index. See [resources.md](formats-saves/resources.md).

### Capsule

One archive that makes up part of a module (a RIM, an ERF or a MOD). A module is assembled from several capsules chosen when the module is entered. See [resources.md](formats-saves/resources.md).

### Challenge rating

A number that rates how dangerous a creature is. A script query computes it from the creature's classes, saves and effects. It is separate from the encounter budget's own cost rule ([spawning.md](world-ai/spawning.md)); whether the budget uses the query is Unknown. See also [difficulty.md](rules-combat/difficulty.md).

### Charge

One use of an item that is spent when the item is activated. A charged item is destroyed when its last charge goes; stacks and worn shields are on [item-use.md](rules-combat/item-use.md).

### Clear (clearing actions)

Removing the queued orders that accept cancellation. A clear leaves a creature's round clock running; only cancelling combat ends a round at once. See [action-queue.md](scripts-dialogue/action-queue.md) and [combat-rounds.md](rules-combat/combat-rounds.md).

### Commandable

Whether an object accepts new orders. Commandability is judged when an order is issued, never when it later runs. See [action-queue.md](scripts-dialogue/action-queue.md).

### Condition script

A script that leaves one integer on the stack and decides whether a conversation link or similar gate is open. A plain script leaves nothing. See [script-vm.md](scripts-dialogue/script-vm.md) and [dialogue-files.md](formats-saves/dialogue-files.md).

### Conversation

One run through a dialogue file: who starts it, who speaks, how lines are timed and how it ends. See [conversations.md](scripts-dialogue/conversations.md).

### Cotoroid Fix

A content bug fixed in Cotoroid's own content layer rather than in the engine. Pages mention one only where Cotoroid departs from the original. See [README.md](README.md).

### Deferred work

Script code scheduled to run later, from `DelayCommand` or `AssignCommand`. It runs after the code that scheduled it, as the object it was assigned to. The engine keeps a timed list of it. See [action-queue.md](scripts-dialogue/action-queue.md) and [script-vm.md](scripts-dialogue/script-vm.md).

### Deflection

A Jedi's chance to parry or deflect a ranged attack. It is tried after the attacker's roll and before the defence comparison, and a success ends the attack. See [combat-rounds.md](rules-combat/combat-rounds.md#jedi-deflection).

### Difficulty class (DC)

The target number a save or skill check is rolled against. A save is a d20 plus a modifier against the difficulty class. See [effects.md](rules-combat/effects.md) and [skills.md](rules-combat/skills.md).

### Difficulty setting

The player's choice of Easy, Normal or Difficult. It changes only the damage taken by creatures in the active party. See [difficulty.md](rules-combat/difficulty.md).

### DLG

A dialogue file: a graph of spoken lines with the conditions, scripts, camera directions and journal updates that go with them. KotOR II adds fields. See [dialogue-files.md](formats-saves/dialogue-files.md).

### Door and placeable state

Doors and placeables keep a requested state apart from a committed state; openness and collision follow the committed one. See [action-queue.md](scripts-dialogue/action-queue.md).

### Effect

A change a creature carries: a bonus, a penalty, a held state, extra hit points, a poison. In KotOR I (not checked for KotOR II), it is instant (never stored), temporary, permanent or equipped. See [effects.md](rules-combat/effects.md).

### Encounter

A polygon in an area with a creature list, a difficulty and a reset rule. It creates creatures when a hostile creature enters it. See [spawning.md](world-ai/spawning.md).

### Engine routine

A function a script calls to act on or read the world, named and numbered in the scripting interface. KotOR II has more routines than KotOR I, shifted numbers for a few, and trailing default parameters on thirteen. See [engine-actions.md](scripts-dialogue/engine-actions.md) and [scripts-format.md](formats-saves/scripts-format.md).

### Equipment mask

A seven-bit set built from worn gear. Power rows can forbid or require its bits. It comes only from base item types, never from properties. See [item-properties.md](rules-combat/item-properties.md). (KotOR I; not checked for KotOR II.)

### ERF

An archive layout shared by ERF, MOD, SAV and HAK files. It holds modules, dialogue sets, texture packs, lip-sync sets and saves. See [resources.md](formats-saves/resources.md).

### Event and hook

The engine raises events on objects (module, area, creature, door, placeable, trigger, encounter). Each object type owns fixed hook fields, each holding the name of a script to run for an event; an empty field means no script. See [events.md](scripts-dialogue/events.md).

### Faction

The group a creature belongs to. A table of reputations says how factions feel about each other and about the player. See [factions-and-perception.md](world-ai/factions-and-perception.md).

### Feat

A character ability taken at level-up or granted by class. A feat can serve as a combat talent and as an attack mode. See [progression.md](rules-combat/progression.md) and [creature-ai.md](world-ai/creature-ai.md).

### Force point

The pool a Force power is paid from. A creature has an ordinary balance, a maximum and sometimes a temporary balance that is spent first. See [force-powers.md](rules-combat/force-powers.md).

### Form

KotOR II only. A Force or lightsaber stance with its own combat effects. See [force-powers.md](rules-combat/force-powers.md).

### GFF

Generic File Format: a tree of structs holding named, typed fields, where a field can itself be a struct or a list of structs. Creatures, items, doors, areas, dialogues, journals and large parts of saves are GFF files. See [gff.md](formats-saves/gff.md).

### Heartbeat

A recurring event raised on an object. The pages disagree on its spacing: [events.md](scripts-dialogue/events.md) calls how the original spaces heartbeats Unknown, while [modules-and-areas.md](world-ai/modules-and-areas.md) gives a staggered spacing. A returning creature starts a fresh heartbeat cycle ([saves.md](formats-saves/saves.md)).

### Influence

KotOR II only. Twelve stored numbers, one per companion; in the engine only a companion's alignment drift reads them. Not described for KotOR I. See [progression.md](rules-combat/progression.md).

### Item property

One entry in an item's list that says what the item does to its wearer, its attacks or its user. A property is ungated or gated by an upgrade link. See [item-properties.md](rules-combat/item-properties.md).

### JRL

A journal file: a list of quests, each with its states. A dialogue moves a quest by naming a journal category and an entry number. See [dialogue-files.md](formats-saves/dialogue-files.md).

### K1CP, K2CP and TSLRCM

Community patches for the games: K1CP for KotOR I, and TSLRCM and K2CP for KotOR II. They deliver their changes mainly as loose files in the Override folder. Pages say when a rule holds only with a patch installed. See [resources.md](formats-saves/resources.md) and [difficulty.md](rules-combat/difficulty.md).

### Kept module

A module whose state the game saves when the player leaves it, so that its timed work, object lists with queued actions and timed effects return later. A module that is not kept loses them. See [saves.md](formats-saves/saves.md).

### KEY

The index file of the bulk archives: it lists resource names, and the BIF files hold the bytes. See [resources.md](formats-saves/resources.md).

### Leader

The one party member the player steers. The others run content scripts like any creature. See [party.md](world-ai/party.md).

### LIP

A lip-sync file: a list of (time, shape) keys that move a speaker's mouth. The mouth runs on its own clock and does not follow the audio position. See [audio.md](formats-saves/audio.md) and [voice-and-lipsync.md](scripts-dialogue/voice-and-lipsync.md).

### Lock grade

KotOR II only. A grade on a lock that sets its difficulty; a mine can be attached to a lock to blast it open. KotOR I has neither. See [skills.md](rules-combat/skills.md).

### LYT and VIS

Two small text files for an area: the layout places the rooms, and the visibility file says which rooms are drawn from which. See [models.md](formats-saves/models.md).

### Mastery

A class-dependent benefit the player's own character gets at alignment exactly 100 or exactly 0 while it holds the matching Jedi class; leaving the end removes it. KotOR I; KotOR II not checked. See [force-powers.md](rules-combat/force-powers.md).

### MDL and MDX

A model is a pair of files. The MDL holds the structure and the MDX holds vertex data. Rooms, props, creatures, doors, effects and weapons are models, and their animation lengths and events feed combat and dialogue timing. See [models.md](formats-saves/models.md).

### Mine

A trap-like device found by a timed search and handled by a disarm, recover or set action. In KotOR II it can also be laid against a lock. See [skills.md](rules-combat/skills.md).

### Module

What the game loads in one go: an area with its rooms, walkmeshes and every placed object. It is made of several capsules; when a `.mod` file is present it stands in for the stock capsules. The order of the stock capsules differs between the games. See [modules-and-areas.md](world-ai/modules-and-areas.md) and [resources.md](formats-saves/resources.md).

### NCS

A compiled script: a flat run of stack-machine instructions, produced from NWScript source (`.nss`) and run by the script virtual machine. See [scripts-format.md](formats-saves/scripts-format.md) and [script-vm.md](scripts-dialogue/script-vm.md).

### `OBJECT_SELF`

The object a script runs as. A hook runs as its owner, an assigned action as the object it was assigned to, and delayed code keeps the object that scheduled it. See [script-vm.md](scripts-dialogue/script-vm.md).

### Override

A folder of loose files that outranks the bulk archives, the patch archive and the texture packs. Patches and mods replace content this way without touching archives. KotOR I reads the top level plus a `textures` subfolder; KotOR II reads the top level and every folder one level below it. See [resources.md](formats-saves/resources.md#override-folder) and [resources.md](formats-saves/resources.md#override-scope).

### Party

The player's character plus companions who follow and fight alongside. See [party.md](world-ai/party.md).

### Patch archive

A first-tier ERF searched ahead of the bulk archives. Whether KotOR II mounts one at all is an open question. See [resources.md](formats-saves/resources.md).

### Perception

The question of who can see or hear whom. The reference engines use range plus line of sight; the original's ranges, cone and cadence are Unknown. See [factions-and-perception.md](world-ai/factions-and-perception.md).

### Poison

An effect that allows only one at a time on a creature. See [effects.md](rules-combat/effects.md).

### Polarity

A power's light, dark or neutral tag, held in its own column and separate from the caster's alignment. See [force-powers.md](rules-combat/force-powers.md).

### Power

A Force power: a spell-table entry a character knows and pays for in Force points. Its cost, range, polarity, impact script and timings are columns; the effect is a script. See [force-powers.md](rules-combat/force-powers.md).

### Prestige class

KotOR II only. A class reached through dialogue and script; a multiclass call overwrites the second class slot and the engine checks no prerequisite. See [progression.md](rules-combat/progression.md).

### Puppet

KotOR II only. A script-created ally that fights beside a companion without taking a party seat. At most two are active, from three slots. See [party.md](world-ai/party.md#puppets).

### Reputation

A number from 0 to 100 for how one faction feels about another: 10 or lower is hostile, 11 to 89 neutral, 90 or higher friendly. See [factions-and-perception.md](world-ai/factions-and-perception.md).

### Resource and resref

A resource is a piece of game data identified by a name of at most 16 bytes, compared without regard to case, plus a numeric type. The name is the resource reference, or resref. See [resources.md](formats-saves/resources.md).

### RIM

A second, read-only archive layout used for modules and global screens. See [resources.md](formats-saves/resources.md).

### Round

A creature's own combat clock, nominally three seconds long. Inside it the creature makes one or more attack rolls, and the damage arrives later. (KotOR I; not checked for KotOR II.) No shared initiative order is known (KotOR I). See [combat-rounds.md](rules-combat/combat-rounds.md).

### Saving throw

A d20 roll plus a modifier against a difficulty class, with no special natural 1 or 20. Immunity gives a third answer that counts as success. See [effects.md](rules-combat/effects.md). (KotOR I; not checked for KotOR II.)

### Stack (script)

The typed data stack of the script virtual machine, with a separate return stack. Each cell holds one value. See [script-vm.md](scripts-dialogue/script-vm.md).

### Stealth

A creature's attempt to go unnoticed. In KotOR I it needs skill ranks plus an equipped device, and a hostile observer rolls against it per sense. See [skills.md](rules-combat/skills.md).

### `STORE_STATE`

An instruction that snapshots the stack and the position of the code that follows. The next engine call that takes an action parameter consumes it, which is how delayed, assigned and queued code works. See [script-vm.md](scripts-dialogue/script-vm.md).

### StrRef

A string reference: a number that points to an entry of the talk table. Files, scripts and tables carry StrRefs, not text. `0xFFFFFFFF` means no string. See [2da-tlk.md](formats-saves/2da-tlk.md).

### Talent

A (type, id) pair that names a power, a feat or a skill. A script asks the engine for a random or a best talent in a category; skills are never offered, and a failed query returns the invalid talent. See [creature-ai.md](world-ai/creature-ai.md#talents-and-categories). (KotOR I; not checked for KotOR II.)

### TLK

A talk table: a map from StrRef to a line of text and an optional voice-over name. See [2da-tlk.md](formats-saves/2da-tlk.md).

### TPC, TGA and TXI

Two image formats and the small text sidecar that tells the renderer how to use an image: blend mode, environment map, bump map, animation grid. See [textures.md](formats-saves/textures.md).

### Trigger

A volume in an area that raises enter and exit events when a creature crosses it. Loading a creature into a trigger counts as entering it. See [events.md](scripts-dialogue/events.md) and [modules-and-areas.md](world-ai/modules-and-areas.md).

### Uncommandable

An object that refuses new orders. See [action-queue.md](scripts-dialogue/action-queue.md).

### User-defined event

An event a script raises with `SignalEvent`; it carries a number. See [events.md](scripts-dialogue/events.md).

### Voice set

A creature template's sound set: a table row points to a small file of slots, each holding a string reference whose entry names the voice WAV. Voice sets give short reaction lines such as grunts and are silent during conversations and cutscenes. See [voice-and-lipsync.md](scripts-dialogue/voice-and-lipsync.md).

### Walkmesh

A set of triangles that gives walkable floor and collision. A face is walkable when its surface material says so; faces join across shared edges and rooms across edges that name the neighbouring room. Files are WOK, PWK and DWK. See [models.md](formats-saves/models.md) and [walkmesh-and-pathing.md](world-ai/walkmesh-and-pathing.md).

### Workshop

Items a player subscribes to on the Steam release of KotOR II. Their folders are mounted as extra `override` folders; their order is unknown. See [resources.md](formats-saves/resources.md).

