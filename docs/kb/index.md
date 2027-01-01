<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Knowledge base index

Every page, with its status per game. Read `README.md` before adding or changing a page. A page is listed here once it is merged; update its row whenever its `Games:` line changes.

Two lists across all pages: the [glossary](glossary.md) of terms, and the [open questions](open-questions.md) per game.

Status words: **Confirmed**, **Provisional**, **Unknown** (see `README.md`); "Not checked" means no evidence for that game yet; "partial" means the page mixes statuses, summarised briefly.


## Formats and saves

| Page | What it covers | KotOR I | KotOR II |
| --- | --- | --- | --- |
| [Resources](formats-saves/resources.md) | Resource identity, KEY/BIF, ERF/RIM and loose folders, per-game lookup precedence, Override, startup mounting. | partial: container layouts Confirmed, precedence mostly Provisional | partial: container layouts and precedence Provisional |
| [GFF](formats-saves/gff.md) | The generic GFF container: header and sections, field types, localised strings, lists. | Confirmed | Provisional |
| [2DA and TLK](formats-saves/2da-tlk.md) | Tables (2DA) and talk tables (TLK): layouts, string references, languages. | Confirmed | partial: binary 2DA quirks Provisional, TLK not checked |
| [Models](formats-saves/models.md) | MDL/MDX models, controllers, animations, emitters, walkmesh files, LYT and VIS layouts. | partial: binary layouts Confirmed, emitter orientation Provisional | Provisional |
| [Textures](formats-saves/textures.md) | TPC and TGA images, mipmaps and cube maps, TXI, alpha and blending, bump maps. | partial: file layouts Confirmed, lookup and blending Provisional | partial: lookup, alpha and blending Provisional; file layouts not compared pixel by pixel |
| [Audio](formats-saves/audio.md) | WAV byte shapes, voice-over duration, LIP lip-sync files. | Confirmed | partial: LIP empty files and loose MP3 files only, WAV not checked |
| [Dialogue files](formats-saves/dialogue-files.md) | DLG conversation graphs and JRL journals, with the KotOR II additions. | partial: layout Confirmed, run-time meaning Provisional | partial: layout Confirmed, condition and parameter rules Provisional |
| [Script format](formats-saves/scripts-format.md) | NCS compiled scripts: header, instruction encoding, engine calls, the KotOR II routine table. | Confirmed | partial: header, opcode range and routine table Provisional |
| [Saves](formats-saves/saves.md) | The original save folder and files, what persists across module changes, saved action queues and timed work, the main character's record, KotOR II additions. | partial: layout and saved queue layout Confirmed, module-transition persistence Provisional | partial: party-table layout, list sizes and saved queue layout Confirmed; additions, folders and identity Provisional |

## Rules and combat

| Page | What it covers | KotOR I | KotOR II |
| --- | --- | --- | --- |
| [Combat rounds](rules-combat/combat-rounds.md) | Each creature's three-second round, attack resolution, delayed damage, deflection, and what clears the round clock. | partial: mode numbers, off-hand Strength, the sizes of the two large accuracy bonuses and the return threshold Confirmed, the rest Provisional | partial: mode numbers, Strength in damage, Superior Two-Weapon Fighting, deflection terms, the sizes of the two large accuracy bonuses, Superior Weapon Focus: Lightsaber and the return threshold Confirmed, the rest Provisional; round start and the instant-cast restart not established |
| [Difficulty](rules-combat/difficulty.md) | How the difficulty setting scales damage and attacks, and how KotOR II scales creatures to the level they are met at. | partial: all Provisional | partial: setting, linked pools, spawn health, power save difficulty and attack and damage factors Provisional, fitted creature formulas Confirmed |
| [Effects](rules-combat/effects.md) | How effects are added, stacked, resisted, saved against and removed: poison, immunities, worn-item effects. | partial: a few claims Confirmed, most Provisional | partial: the room's share of saves Confirmed; other save rules, power difficulty, totals and caps, speed, poison, mind immunity and worn items Provisional; concealment, most held states and confusion not checked |
| [Force powers](rules-combat/force-powers.md) | Power admission, Force point cost and alignment, casting timing, mastery, regeneration, KotOR II forms. | partial: Provisional | partial: admission, payment, cost, menu, forms, pools, save difficulty, droid-power filtering, class change and forced heartbeat Provisional; passive party rules and the spell-table columns Provisional; timing details, spell failure, shields, pushes and feedback not checked |
| [Item properties](rules-combat/item-properties.md) | How item properties become active effects, equip limits and masks, upgrades and crafting. | partial: property application, equip limits and masks Provisional | partial: equip limits, crafting, upgrades, poison and armour-class stacking Provisional; most property application and masks not checked |
| [Item use](rules-combat/item-use.md) | Using items: timing, charges, stacks, clears, grenades, worn shields, self-only targeting. | partial: timing, charges, stacks and grenades Provisional; clears after a use begins Confirmed for two item families | partial: timing, charges, worn-shield stacks and grenades Provisional; self-only targeting Provisional |
| [Minigames](rules-combat/minigames.md) | The card game, vehicle races, turret sessions, and KotOR II scripted duels and upgrade screens. | Provisional | partial: card game, turret aiming, race and turret configuration, race routines, upgrade screen and duel forfeits Provisional; loss thresholds, swoop gear tables and payouts not established |
| [Progression](rules-combat/progression.md) | Experience, levels, vitality and Force pools, prestige classes, influence. | partial: all Provisional | partial: skill points without halving, class skills of every held class, the Wisdom-only Force maximum, War Veteran for the main character, the experience of companions made by script and the bar on powers with level -1 for the base Jedi classes and the weapon master Confirmed; the rest of experience and level-up, prestige classes, natural recovery and influence Provisional |
| [Skills](rules-combat/skills.md) | Skill-check totals, the has-skill query, stealth, mines and traps, locks and lock grades. | partial: all Provisional | partial: lock grades and lock blasting Confirmed; kits, spikes and parts, stealth, mines, has-skill and speaker Provisional; Persuade, prices and the set-mine bonus not checked |

## Scripts and dialogue

| Page | What it covers | KotOR I | KotOR II |
| --- | --- | --- | --- |
| [Action queue](scripts-dialogue/action-queue.md) | How creatures, doors and placeables queue, admit, clear and order actions, and what a saved queue does when the module changes. | partial: admission, clearing, animation orders, door and placeable states and kept-module returns Provisional; a few deferred-work rules and one kept-module return rule Confirmed | partial: queue-entry gate, clearing, animation orders, combat cancel, deferred-work ordering, the requested and committed door state, object-use cancel cleanup and creature and effect rules on return Provisional; the rest Not checked |
| [Conversation camera](scripts-dialogue/conversation-camera.md) | How a conversation line gets its camera shot, how dynamic shots are framed and kept clear, and what the dialogue camera fields mean. | partial: shot selection and framing Provisional, actor staging mostly Unknown | partial: shot selection, framing, side cache, obstruction, legacy anchors and camera animations at angle 4 Provisional; reply wait and staging Not checked |
| [Conversations](scripts-dialogue/conversations.md) | Starting a conversation, resolving speakers, choosing and timing lines, scripts and conditions, ending it. | partial: blank lines, voice/fade start, the wait-for-fade bit and who the hostile sweep empties Confirmed, the rest Provisional | partial: who the hostile sweep empties Confirmed; hidden writers' notes, start-while-busy, world clocks, fades, speaker lookup, the facing locks and animation-table lookup Provisional; the rest of facing, poses, barks and aborting Not checked |
| [Engine actions](scripts-dialogue/engine-actions.md) | What the engine routines scripts call do in the world, routine by routine. | partial: a few rules Confirmed, the rest Provisional | partial: a few rules Confirmed, the rest Provisional |
| [Events](scripts-dialogue/events.md) | When objects' event hooks run: enter, heartbeat, user-defined and conversation hooks, and who the entering object is. | partial: area and trigger enter partly Confirmed, conversation hook Provisional; heartbeat and perception timing Unknown | partial: enter rules and conversation hook Provisional |
| [Script VM](scripts-dialogue/script-vm.md) | The script stack machine: cell types, instructions, engine calls, deferred code, `OBJECT_SELF`, KotOR II's dialect. | partial: stack model Confirmed, most instruction edge cases and continuation timing Provisional | partial: loader, limits, failure containment and extended routine parameters Provisional; everything else Not checked |
| [Voice and lip sync](scripts-dialogue/voice-and-lipsync.md) | How creatures voice reaction lines and dialogue, and how lip-sync files drive mouth shapes and timing. | partial: voice sets and mouth playback Provisional, facial layers mostly Unknown | partial: voice-set data layout, LIP admission and shape sampling, mouth end and release, skip order, head attention setup and combat hold Provisional; mouth clock and the rest Not checked |

## World and AI

| Page | What it covers | KotOR I | KotOR II |
| --- | --- | --- | --- |
| [Creature AI](world-ai/creature-ai.md) | What the engine contributes to creature AI: talent queries, using a talent, the combat window, end-of-round suppression; KotOR II balance scaling. | partial: talent queries and the combat loop Provisional, per-style behaviour Unknown | partial: talent queries, items as talents, style storage and balance Provisional; the combat loop and per-style behaviour not checked |
| [Factions and perception](world-ai/factions-and-perception.md) | Reputation bands, hostility on attack, faction changes on party members, perception. | partial: reputation bands, attack rules and perception ranges and cadences Provisional; the rest of perception Unknown | partial: reputation, attack rules, party faction rules and perception ranges Provisional; the rest not checked |
| [Modules and areas](world-ai/modules-and-areas.md) | Module loading, enter events and arrival placement, what runs regardless of rendering, dead creatures in lists, the exploration map, the return button. | partial: a few timing and enter claims Confirmed by play, the rest Provisional | partial: arrival, enter dispatch, dead creatures, the map and the return button Provisional; activity Provisional for the points checked; module loading not checked |
| [Party](world-ai/party.md) | Party membership and leader, what starts a companion's fight, KotOR II control switching and puppets. | partial: party size and member scripts Provisional from reference engines; engagement Provisional; most membership and leader rules Unknown | partial: puppets, character switching, engagement events and the combat-state rules Provisional; leader rules, following and module change not checked |
| [Spawning](world-ai/spawning.md) | Encounter admission, budget and placement, wave reset, corpse removal, placeables as power targets. | partial: the removal of bodies Confirmed, the rest Provisional | partial: encounters and the listing of the dead Provisional; when a body goes Unknown; trigger re-arming and placeable targets not checked |
| [Walkmesh and pathing](world-ai/walkmesh-and-pathing.md) | Walkmesh use at run time, wall and creature spacing, routing round bodies and closed doors, speeds and turning. | partial: walkmesh data Confirmed; spacing, doors, speeds and turning Provisional | partial: spacing and doors Provisional; rate rules, phase rule and turn step Provisional; tilt, full turns and steady speeds not checked |

Last reviewed: 2026-12-17 (all pages)

## Presentation

| Page | What it covers | KotOR I | KotOR II |
| --- | --- | --- | --- |
| [Animation](presentation/animation.md) | How clips are found, inherited, sampled and blended, what script animation requests do, which attack clip plays, and how a paired exchange, a cast and a bolt are presented. | partial: all Provisional | partial: lookup, sampling, playback, script requests, variants, scripted attacks, the parry check and how scene clips and scripted loops play Provisional; pause and resume, hierarchy queries, name reconciliation, head placement, cast phases and bolts not checked |
| [Held items and blades](presentation/held-items.md) | When a creature's weapon is in its hand, which animations and conversations hide it, how a blade is powered and how a head accessory is attached. | partial: all Provisional | partial: animation-driven hiding, restoring, hand attachment, blade power ordering, head-accessory replacement and the release after a conversation Provisional; conversation hiding not checked |
| [Interface and ambience](presentation/interface-and-ambience.md) | Barks, interface sounds, room reverb, day and night, grass, flares, procedural textures, head tracking. | partial: all Provisional but the tutorial popup table and the button placeholder count | partial: the tutorial popup table, button placeholders, and that the same keys exist; the brightness of grass Provisional; other behaviour not checked |
| [Lighting](presentation/lighting.md) | Which lights reach a creature or a room, attenuation, shadows, ambient light, brightness. | partial: five Confirmed, the rest Provisional or Unknown | partial: far lamps, the shadow flag and its limit, the lightmap product and the area sun's fields Confirmed; the area sun's sum, brightness and room loops Provisional; lamp maths Unknown |
| [Visual effects](presentation/visual-effects.md) | The phases of a visual effect, where it attaches, shields, beams, effect icons. | partial: mostly Provisional | partial: death rules Provisional; looks on placeables and doors Confirmed; the rest not checked |
