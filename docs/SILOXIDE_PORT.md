<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has two lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Siloxide still lacks for it](#2-work-for-siloxide), and what would be better placed there.

As of 2 January 2027, against Siloxide 0.5.12 (`f3cf69f`). Its own tests play synthetic modules. It has also been **tried with both real games on Windows**: [what that showed](#tried-with-the-real-games).

## In short

- The game can be played from the title to the credits: setup, character creation, areas, conversations, films, fights with their effects, all screens, races and turrets, saves, settings and gamepad.
- **Nothing in the engine stops the port.** Six lists of wishes, W1 to W122, are built, apart from two that wait for hardware. The port uses them wherever they fit, and has lost much of its own code to them. The new look of the interface brought a few more, which are [built since 0.5.0](#what-the-new-look-uses-of-siloxide-050).
- With the real games every area shows, and recorded stretches of both stories play to their end. What is left in Cotoroid is mostly detail in the looks, and the updater. The largest unknowns are the sound by ear, a gamepad in the hand, and speed on other graphics cards.

## 1. State of the port

"Yes" means it is there and works with synthetic content. The scripts are those of `frontends/godot/scripts`.

### The area

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Rooms with light maps, hidden when they are not seen | `module.gd`, `cache_textures.gd`, `room_culling.gd`, `room_coplanar.gd` | yes | |
| Lamps, shadows, fog, sky, the light levels | `area_lighting.gd`, `fx_atmosphere_probes.gd` | yes | |
| Shiny, bumpy, moving and water surfaces | `surface_materials.gd` | yes | the `distort` of textures is left out, as in the Godot frontend |
| Emitters | `emitters.gd`, `fx_particles*.gd` | yes | smoke that only a clip turns on has no haze around it; the haze was seen in the test hall, but not yet up close in a real game |
| Characters: body, head, mask, what they hold, clothes | `creature_model.gd`, `gear.gd`, `armour_bodies.gd` | yes | head gear and the faces of the dark side have no test |
| Clips, loops of rooms, poses that slide into each other | `module.gd`, `clip_share.gd`, `room_loops.gd`, `pose_slide.gd` | yes | |
| Light on characters from the room | `lightmap_probes.gd` | yes | |
| Hair, cloth, straps; grass; lens flares | `dangly.gd`, `grass.gd`, `lens_flares.gd` | yes | hair and cloth move in another way than in the Godot frontend: up to 16 guide points in each mesh swing by themselves (`area/locks.rs`), where Godot moves a whole mesh by one offset. Hair is pushed out of the head it grows on (`area/skin.rs`, worked out once per head when the model loads); it does not know of shoulders, collars or hats. Legs do not push robes aside in either |
| Cameras of the player and of scenes, shaking, mouse look | `camera_style.gd`, `content_camera.gd`, `screen_shake.gd`, `control_style.gd` | yes | |
| Actors of staged scenes, hands that meet, heads that turn, lips | `stunt_reach.gd`, `arm_reach.gd`, `head_turn.gd`, `mouth_sync.gd` | yes | |
| Picking, with the glow around what is meant; marks of mines | `pick_halo.gd`, `trap_markers.gd` | yes | a box that can only be forced can be clicked, where the Godot frontend passes over it |
| The dead, and those one walks through | `corpse_fade.gd`, `pass_fade.gd` | yes | walking through someone has no test |
| Blades, shots, blows, Force powers, explosions, shields, conditions | `combat_fx.gd`, `visual_fx.gd`, `status_look*.gd`, `fx_*.gd`, `fx_redesign/` | yes | a ring on the ground follows it only 0.6 m up and down, so a wide one is cut off on a steep slope; "ultra" adds what the Godot frontend adds, but not its larger numbers of particles; at the lowest level blows and shots keep a simple form of the new look, not the original's |

### Sound

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Music, voices, sound objects, doors, effects | `audio_frontend.gd` | yes | |
| Echo of rooms, steps, blows, cries, the interface, volumes | `room_reverb.gd`, `footsteps.gd`, `combat_sound.gd`, `creature_voice.gd`, `ui_sound.gd` | yes | a cry follows whoever makes it |

### The story and minigames

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Films, and a page to see them again | `movie_screen.gd`, `movies_seen.gd` | yes | |
| Datapads, messages, lessons; skipping a scene; credits | `presentation.gd`, `tutorial_window.gd`, `cutscene_skip.gd`, `ending_screen.gd` | yes | |
| Races and turrets | `minigame_*.gd` | yes | not aimed by a real captured mouse yet; they can still be won at once by a setting |

### Screens

All of them have the look of [the design language](../specs/ui-design-language.md), which the Godot frontend does not have yet. What they do is the same.

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Party, target, action bar, order queue, pausing, health bars, small map | `combat_*.gd`, `hp_bars.gd`, `mini_map.gd` | yes | |
| Conversations and computers | `dialogue_panel.gd`, `terminal_panel.gd` | yes | |
| Things, containers, store, character, powers, level up, journal, messages, map, party | `inventory_panel.gd`, `store_panel.gd`, `character_sheet.gd`, … | yes | a new class is offered at a level only with `--level-up-new-classes`, as in the Godot frontend: whether the original offers one is not known |
| Galaxy map | `galaxy_map_panel.gd` | yes | the jump between the stars was not seen in a real game yet |
| Pazaak, workbench, swoop upgrades | `pazaak_panel.gd`, `upgrade_panel.gd`, `swoop_upgrade_panel.gd` | yes | |
| Title with its backdrop, loading, end of the game | `title*.gd`, `start_veil.gd`, `death_screen.gd` | yes | |
| First setup, character creation, mods, patches, reports | `first_run.gd`, `character_creation.gd`, `mods_page.gd`, `patch_page.gd`, `report_page.gd` | yes | applying a patch from its page has no test beyond choosing its files |
| Saves: pictures, deleting, automatic ones, bringing them forward, those of the original | `save_load.gd`, `save_forward.gd`, `autosave.gd`, … | yes | original saves were converted by the command line, not from the setup page |
| Settings, keys, gamepad with wheel and hub | `settings*.gd`, `controls_page.gd`, `gamepad.gd`, `pad_*.gd`, `force_wheel.gd` | yes | chords on a gamepad were not tried by hand; no switch back to the original's effects |
| Updates | `updater.gd` | no | releases hold only the Godot frontend, and the program has no HTTP client |

### Tried with the real games

Both games, patched (`k1-patched`, `k2-patched`), on Windows 11 with an integrated Intel graphics card. It was still Siloxide 0.4.0; since then only the areas in the comparison of speed below were shown again. The tools for it are in the frontend's [README](../frontends/siloxide/README.md#with-an-installed-game).

| What | KotOR I | KotOR II |
|---|---|---|
| Every area loads and shows | 117 of 117 | 91 of 91 |
| The opening, recorded by the playtest bot and played again, picture beside picture with the Godot frontend | the same shots, 133 of them | the same shots, 188 of them |
| A longer recording across 11 stays in areas | plays to its end | not tried |
| From the title through character creation into the game, and the first steps | yes | yes |
| Saving and loading what Cotoroid saved | yes | not tried |
| Going on with a save of the original, once converted | three of three | not tried |
| All pages, and a fight | yes | yes |
| A race, and a turret | yes | not tried |
| Twelve areas one after another | memory levels off at 1.3 GB | not tried |
| A frame at 1280 by 720, average of an area | 11 to 14 ms (five areas) | 11 to 13 ms (four areas) |

Next to the Godot frontend, measured on 28 December 2026 with the engine as it is in Siloxide 0.4.3 and [`frontend-bench.py`](../frontends/siloxide/README.md#speed-next-to-the-godot-frontend): KotOR I, 1920 by 1080, the preset High, the middle of three runs each.

| Area | A frame here | With Godot | The slowest 1 % here | With Godot |
|---|---|---|---|---|
| `danm13` | 21.9 ms | 23.8 ms | 25.5 ms | 30.1 ms |
| `tar_m02ab` | 20.4 ms | 24.6 ms | 23.4 ms | 32.2 ms |
| `manm26ac` | 25.7 ms | 29.2 ms | 29.5 ms | 37.0 ms |

The same on 29 December 2026 on a Ryzen 7 9800X3D, once on an RTX 5080 and once on the Radeon that is built into the processor, with KotOR II as well. The engine is as it is in Siloxide 0.4.4, whose effects cost less. In brackets: with 0.4.3 and before the fix for the pictures of clothes below.

| Area | RTX 5080, a frame here | With Godot | Radeon, a frame here | With Godot |
|---|---|---|---|---|
| `danm13` | 2.5 ms (4.4) | 4.1 ms | 21.8 ms (23.4) | 27.6 ms |
| `tar_m02ab` | 4.4 ms (5.5) | 12.7 ms | 22.4 ms (24.0) | 25.4 ms |
| `manm26ac` | 3.0 ms (5.8) | 6.0 ms | 26.2 ms (27.7) | 28.8 ms |
| `202tel`, KotOR II | 1.8 ms (3.1) | 4.3 ms | 33.0 ms (35.7) | 38.0 ms |

On the RTX 5080 the processor decides: the card is done after 0.5 to 0.7 ms. On the Radeon the card does.

Other presets and sizes, and other makes of fast cards, have not been compared. [What is left to do for the speed](#what-is-left-to-do-for-the-speed) has the rest.

The program also opens its window there, runs steadily and closes by itself. What the window showed was not captured, only what is drawn without one.

This found eleven errors in this frontend and one in the shared character creation, which no synthetic module had shown. The worst: nobody could walk, pause or open a page while anyone said a line in passing; and the program ended when someone with a lightsaber disappeared. All are mended, and those that a synthetic module can show have a test.

The playtest bot does not use a frontend: it sends commands straight to the core, and a replay here shows what those commands did. Neither can notice that a click or a menu is missing. The tests with a robot do click and press, but until 29 December 2026 the ones that click in the world used only the cursor, not mouse look, which is the default. That hid that locked doors offered no menu with mouse look or a gamepad. `tests/panels_hud.rs` now opens a locked door with all three. A new way to act on the world needs a test with each of them.

### Played through the interface

`frontends/siloxide/examples/playtest` closes that gap with the installed games (the commands are in the [README](../frontends/siloxide/README.md#playing-through-the-interface)). In each game it plays six steps with mouse look (1280 × 720), a gamepad (1920 × 1080) and the cursor (1600 × 1000). The interface is scaled in all three.

| Step | What has to be seen | What has to come of it |
|---|---|---|
| A locked door | the menu with Security and Bash | the door is unlocked or broken: Security with mouse look and gamepad, Bash with the cursor |
| A container | its page and what is in it | everything is in the pack, and the page is closed |
| A conversation | the line and the replies | the last reply is the one that the core was told |
| A fight | who the target is, the hint of an aimed grenade | the attack and the power are ordered, the enemy is hurt, the grenade is used up |
| A mine | the menu on a mine that was found | the mine is disarmed |
| Saving and loading | the pages, or the message of a quick save | place, health, pack, credits, doors and containers are as they were, and one can walk on |

Only the way to where a step begins is not played: `examples/playtest/setup.rs` begins the area with a character made for it, puts the leader near the thing, and gives them grenades. From then on there are only clicks, keys and buttons. A step fails with a picture; one that could not be tried is reported as not run.

**The aim sweep** (`--part sweep`) goes further with one question: does the frontend select what one points at? It goes through every area of a game. For each door, container, person to talk to or to fight, and mine that can be found, it puts the leader at up to four places from which that thing can be used, among them places beside a door, before a wall and beside something else, and points at it with mouse look, a gamepad and the cursor. It clicks nothing. A look at the scene that does not use the frontend's own aiming decides whether a player could see the thing from there; if not, the result is `hidden` and names what is in the way. It covers neither what happens after a click, nor people who come only with a scene, nor things one has to do something for first, and each area is as it is when one enters it for the first time.

**Changed settings** (`--part settings`) plays the six steps again in twelve ways, with a settings file of its own:

| What is changed | Played with | What it would show |
|---|---|---|
| Every key that the steps use is on another one, most of them on one that did something else | mouse look, cursor | a key that is written into the program, or a hint that names the old one |
| Up is down | mouse look, gamepad | a way to look that does not ask the setting |
| The interface at 75 % and at 150 % | all three | something that cannot be reached, or a click that lands beside what is meant |
| In the middle of each step the player goes on with the gamepad in place of the mouse, or the other way round | mouse look, gamepad | a menu, an aimed grenade or a page that belongs to the other one |

**Pages and actions** (`--part pages`) plays what the six steps leave out, in the three ways:

| Step | What has to come of it |
|---|---|
| Things | a weapon is taken into the hand and put back, and nothing else is taken off; a medpac heals and is used up. Both are looked for in a pack that is longer than the page |
| A level | each page is gone through, one point is given by hand, and the level and the point are there afterwards |
| A shop | something is bought and sold, and the page shows the credits that the core has |
| The workbench | a part goes into a weapon and out again |
| Who comes along | companions are chosen and left out, the page counts them, and exactly those are there afterwards |
| Leading | each of three leads in turn and walks, a click on a picture does the same, and a way to fight is chosen |
| Orders | with the clock stopped, a companion is told to attack, keeps the order when another leads, and hurts the enemy |
| Mines | one from the pack is laid; one of the area is recovered and is in the pack |
| Stealth | a belt is put on, the leader goes into stealth, walks and comes out |
| The map of the galaxy | it opens on the ship, and the planet that is chosen is the one that the core travels to |
| Pazaak | a match with a stake and a card from the hand is played to its end, and the credits are right |
| A race, a turret | the bike shifts, goes to both sides and arrives; the guns turn and fire |
| The parts of a swoop bike | KotOR II: the page opens and closes |

Each page is also looked at: whatever can be pressed has to be in the window. The way to a page is set up where the story would lead there: a script of the area opens the shop, the table for Pazaak and the choice of companions, and lets one travel. In KotOR II people of the area take the places of the companions, as no area there can make them without their story.

The pages have gaps, which are reported as not run. KotOR I has no page for swoop parts. The map of the galaxy in KotOR II opens only later in the story; the long game from a later save tries it there.

**One long game** (`--part session`) is there for what one thing leaves over for the next. It plays 23 stops in one process, without a new game in between: most of the steps above, five saves and loads, and a way out of an area on foot, with mouse look, gamepad and cursor in turn. The party changes the area about 15 times. Right before that, and before a load, the player is in the middle of something:

| In the middle of | Changes of the area or loads in the plan |
|---|---|
| An aimed grenade | 3 |
| An enemy chosen as the target | 3 |
| An open menu over the world | 1 |
| Orders that are not carried out yet | 1 |
| A held key or stick, for walking or for the camera | 8 |
| The open wheel with the powers | 2 |
| A stopped clock | 1 |

Afterwards nobody may be chosen, nothing aimed, no menu, wheel, page or message open and no order left. No key may still act, the leader and the camera stand still by themselves, and the mouse belongs to what the player has in the hand. What could not be tried is named in the result of the stop, such as an enemy as the target where there is none.

**The long game from a later save** (`--part session --save <file or folder>`) is there for what a new game does not have: a full party, high levels, a long pack and journal, many powers, and a map of the galaxy with places on it. The save is loaded from the title and brought forward if it was made with other content. Before the 23 stops it is checked that the save is of the area and level that the list says, that all of the pack can be scrolled into sight, that each quest can be chosen, that each power is in its list and on the wheel, and that the map opens. The map of the galaxy comes after them. Where a stop needs an area in which the story has already used everything up, it goes to another one. The saves come from whoever runs it; none is in the repository.

**The opening** (`--part opening`) begins at the title: a character is made, section by section, and played until the party leaves the first area in which there is something to do. In KotOR I that is the Endar Spire's first deck, in KotOR II the medical level of Peragus. What to do next is decided by the project's playtest bot, which plays without a frontend elsewhere. Hands made of clicks, keys and buttons then do it: walking around corners and through doors, boxes, answers, attacks with weapons, powers and grenades, medpacs, putting things on, levels, and loading the last save after a lost fight. So nothing about the story is written down that a change to a rule could break; the README says [how it is kept from breaking](../frontends/siloxide/README.md#how-the-opening-is-kept-from-breaking). It does not cover what comes after that area, nor what the bot has no interest in, such as the journal. With a gamepad nobody writes a name.

Only the usual layout of keys is changed, not the one of the original game, and no key together with Ctrl or Alt. The changed settings showed that at 150 % the buttons of four pages were below the window: a gamepad could still press them, unseen. A gamepad may now press only what is in sight.

None of it plays a story beyond the first area. Not covered are the log, the map beyond opening it, making things out of parts, throwing or using anything but a grenade and a medpac, armour, spikes, keys, controls by touch, sound, films, or a mouse and a gamepad in the hand. Each step is one place in one area.

It found six errors in this frontend, all mended, each with a test except the last: letting go of the button chose an entry from the menu that the click had just opened; a click on a mine went to a door beside it; what is exactly in the middle lost to what is beside it; enemies behind walls were aimed at; the key that takes everything left the container open; and with a gamepad the panel could name another target than the one a press attacks.

It also showed something in the core, so in both frontends, which is mended: disarming a mine often set it off. The leader stopped 1.5 m from its middle, and the mines measured reach just that far at their corners and less between them, so a few centimetres decided. Whoever works on a mine now stops before its edge (ADR-0030 amendment 32). In five areas `--survey` counted 16 mines gone off and 6 disarmed before, and 20 disarmed and none gone off after; the others were not tried to the end, as the leader was in a fight, dead or could not get there. The step for a mine now fails if it goes off.

It also showed that a click could meet a force field behind the leader. The camera goes through what glows, so with the leader right before a field, or beside one, it stands on the other side, and the field took each click meant for what lies ahead. A click now means a field only where it is between the leader's head and what is behind it. There it can be clicked as ever, as some are opened or broken that way. And whoever was chosen as a target stayed chosen in the next area or game, where the same number is someone else, who then took the clicks. Now nobody is chosen there at first.

What the runs showed on 29 December 2026, with everything below mended, on one computer:

| Part | KotOR I | KotOR II |
|---|---|---|
| Aim sweep, areas | 92 tried, 25 without a try | 74 tried, 17 without a try |
| Aim sweep, mouse look | 10,287 passed, 0 failed, 200 hidden, 264 not run | 12,434 passed, 0 failed, 255 hidden, 475 not run |
| Aim sweep, gamepad | 10,282 passed, 0 failed, 189 hidden, 280 not run | 12,368 passed, 0 failed, 258 hidden, 538 not run |
| Aim sweep, cursor | 10,282 passed, 0 failed, 224 hidden, 245 not run | 12,439 passed, 0 failed, 311 hidden, 414 not run |
| The six steps, and with changed settings | 18 and 72 passed | 18 and 72 passed |
| Pages and actions | 42 passed, 3 not run (no page for swoop parts) | 42 passed, 3 not run (the map of the galaxy) |
| One long game | 23 stops passed | 23 stops passed |
| The long game from later saves (30 December) | 4 saves, levels 5 to 15: 116 passed, 1 failed, 3 not run | 6 saves, levels 14 to 27: 171 passed, 1 failed, 8 not run |
| The opening, mouse look, gamepad and cursor, with the seeds 1 and 2 | all six arrive | all six arrive |

Most of what was not run is a place at which someone begins to speak as soon as the leader stands there. Areas without a try are those where the story leads elsewhere at once, or never lets the player walk: scenes, races and turrets.

The other parts found more, all mended, each with a test:

- A closed door at the edge of a room was not drawn, so that its doorway led into nothing, if the bounds of a room far off were around it as well. Other doors came late, up to four seconds after the leader entered the next room.
- Loading an area could last for ever. A model that someone in the last area had just asked for was waited for, and nobody asked for it any more. It happened when an area was left soon after someone appeared there.
- The picture ended with an error in the docks of Nar Shaddaa. When someone with hair that swings changes clothes, the frontend counted the parts of the new body wrong and let the teeth or the shadow swing, which have nothing that could.
- The menu for a locked door or a mine stayed open over the next area after a load, and over a conversation that began meanwhile. Its entries were about something that was not there any more.
- A key pressed in the very moment in which a conversation ended did nothing, as the keys of the conversation were still in use for one more frame.
- The action bar stayed over a conversation for a moment after a fight, and all the time if it was pinned.
- Putting on or taking off one of several equal weapons was never confirmed on the page, as one out of a stack is another thing once it is worn.
- The lead could not be handed on past a companion who had fallen (both frontends).
- A gamepad could not aim the guns of a turret, and could neither use nor close the page for swoop parts.
- Whoever was clicked stayed the target after the player looked at something else. A field beside the leader took clicks. A mine or a grenade went to a floor that nobody sees. A box that can only be forced was not selected with mouse look and a gamepad. At 150 % the buttons of four pages were below the window.

What it left open was mended afterwards, in both frontends where both had it, each with a test:

- Whoever is sent somewhere walks round the other mines that were found (core, ADR-0056 amendment 4).
- Mines in the pack are laid from the bar and from the inventory (`Stepper::mines`, `lay_mine`). A gamepad does it on the page.
- Stealth is the last entry on the gamepad's wheel, which opens for it alone too.
- In a race and at a turret only Start pauses. The Godot frontend had no button for it, and none to aim the guns, which either stick does now.
- The Godot frontend draws closed doors with every room that they are at the edge of. In `end_m01aa` one was missing from the room beside it.
- Hints name buttons while a gamepad is used, Y customises on the page with the classes, and with a gamepad the first entry of a page and the first answer that is awaited have the focus at once. The Godot frontend did the last already.
- Parts of a swoop bike without words for players are called "Stock part" or by their number.
- A shut door with lamps or a pane before what is solid of it was taken for a force field, so that the click went through it where the leader stood close by. It is a field only where the look meets nothing solid of the door itself.

The long game from later saves found these. They are mended, in both frontends, the first three in the core:

- A part that was fitted at the workbench went into every weapon of a stack, and only one part was used up. It goes into one weapon (ADR-0030 amendment 33).
- A weapon without parts joined a stack of such weapons with parts, and had theirs then. The two are kept apart. These two are what failed at the workbench in the table above, which was not run again since.
- Bringing forward a late save of KotOR II took minutes: 136 s for one with 38 areas kept. It takes seconds (ADR-0031 amendment 51).
- The menu on a mine offered to disarm and to recover it to a leader who has not the skill, and the order was refused afterwards. It greys both out, as a door does.

What was not run there is mostly the leader's lack of that skill, or of any power for the wheel. The saves of KotOR I end on Manaan.

Not yet tried: the sound by ear, a captured mouse and a gamepad in the hand, other graphics cards, Linux with a real installation, original saves of KotOR II, and patching an installation.

### What is left to do for the speed

As of 28 December 2026. All numbers are from the first comparison above unless a row says otherwise: one computer with an integrated Intel graphics card, which is what limits both frontends there.

| What | What is known | Next step |
|---|---|---|
| The first loading after a change to the engine or its shaders is slow | up to 35 s in place of 2 to 4 s on the computer above; in a small test module, about 8 s on an RTX 5080 and 5 s on an integrated AMD card. The time goes into compiling: with every shader changed, all of it comes back. The file for it (`pipeline_cache`) cannot help then, since the shaders in it are the old ones. It is there for a driver that forgets its own when only the program was replaced (not measured), and is now written as soon as an area is there, not only at the end (`src/shaders.rs`). The loading screen counts the shaders when they take longer than a second. Siloxide 0.4.4 compiles fewer and waits only for those that an area needs: in `danm13` with nothing kept, 1.9 s in place of 6 s on an integrated Radeon, and 2.9 s in place of 8.6 s on an RTX 5080. The rest follows while the game runs, which costs the processor about half a millisecond a frame for that time. An explosion or a power in the first moments of an area can then lack a part for a frame or two | measure again on the computer with the Intel card |
| The tests here at the first run after such a change | they failed by the dozen with `NotTrue("the area")`, because up to 15 tests of a program compiled the same shaders at once and loading had a limit of 20 s. Now the first game of a test run loads alone, and loading may take 240 s. `fx_powers` with every shader changed, on an integrated AMD card: 19 s in place of 101 s, the longest load 4 s in place of 84 s | nothing; a run no longer has to be repeated |
| Depth, still 5 ms of the graphics card in each area | with several samples per pixel. Siloxide 0.4.3 takes it from the samples only as often as something reads it, so what is left is mostly the drawing itself | see what ambient occlusion needs of it: without that and what it needs, a frame took 9 ms less |
| Solid surfaces in `manm26ac` | 9.5 ms, against about 6 ms in the other two. Before 0.4.3 the materials of this frontend (`area/materials.rs`) were 4.4 ms of a frame there, and nearly nothing in `danm13` | measure again with `--bench-without`, then look at what the water and the shiny surfaces do for each pixel |
| Characters on the processor | `area: actors` was 2.7 to 3.6 ms, most of the area's own work, and as long on a much faster processor: the pictures of everyone's clothes were looked for on the disk in each frame. That is done once now, and it is 0.3 to 0.5 ms on the Ryzen above | measure again on the computer with the Intel card |
| Processor in `tar_m02ab` | 4.3 ms on the Ryzen above, in many small parts. The largest: models and particles 1.2 ms, what the mouse points at 0.6 ms | nothing for now |
| Not compared | the other presets and sizes, Linux | `tooling/frontend-bench.py` does it |

Found in Siloxide on the way, and open there:

- The tests of `siloxide-gpu` crashed seven times within half an hour, also without the changes of 0.4.3, and not once in more than 50 runs since. There is no trace of where. It may be the driver, while several devices start and stop at once.
- 0.4.5 to 0.4.8 were not tried on Linux, on Intel's cards or with the Vulkan validation layer before their release. Their tests pass on Windows, those of 0.4.5 on an RTX 5080 and an integrated Radeon.

In the Godot frontend, `godot_headless_synthetic_terminal_panel` failed once while the computer was busy: it waited 8 s at most for a conversation to end. It waits up to a minute now.

## 2. Work for Siloxide

Siloxide's page [What Cotoroid needs from Siloxide](https://github.com/newgamesforold/Siloxide/blob/main/docs/cotoroid-requirements.md) has six lists of wishes with the same numbers as here. It also says when each is done and how much it matters.

- The first, W1 to W62, is built, apart from the two that wait for hardware (W52, W53). The port uses it wherever it fits.
- The second, W63 to W100, came from this port and is built since 0.3.0. [Below](#what-the-port-uses-of-the-second-list) is what the port does with it.
- The third, W101 to W113, came from putting the second to use and is built since 0.4.0. [Below](#what-the-port-uses-of-the-third-list) is what the port does with it.
- The fourth, W114 to W117, came from putting the third to use and is built since 0.4.1. [Below](#what-the-port-uses-of-the-fourth-list) is what the port does with it.
- The fifth, W118 and W119, came from the real games and is built since 0.4.2. [Below](#what-the-port-uses-of-the-fifth-list) is what the port does with it.
- The sixth began with W120: a material without highlights takes no reflections from a probe either. It is built since 0.4.7. `area/materials.rs` switches them off for all that is dull, and `reflections_do_not_shine_on_what_is_dull` in `tests/look_depth.rs` checks it. Before, people, trees and sand turned white in rooms with a probe. W121 and W122 are errors that the title and the figures on the pages showed: suns ignored their directions, and global values of shaders their defaults. Both are put right since 0.4.8, so the frontend needs nothing in their place.

Cotoroid is GPL: none of its code may be copied into Siloxide. The files named here are there to read the *behaviour* from. They are in `frontends/siloxide/src`.

### What the port uses of the second list

| # | What | In the port |
|---|---|---|
| W63, W70 | Models with the game's own materials, and with walls for some of their meshes | `area/models.rs` hands its materials to the engine's store, which now shares and drops the models |
| W64, W65 | The same shader compiled once; values for beams, trails and particles | one material for all blades, bolts and streaks of a kind: `fx/kit.rs`, `area/sprites.rs`. A clip can change how large particles are |
| W68 | Shadows that take a share of the baked light | `area/shadows.rs`; the game's shader has no light function of its own any more |
| W69 | Marks on the ground with a shader | pools and pulses follow uneven ground: `Scene::laid` in `fx/scene.rs` |
| W71 | A light beside its node | a lamp moves out of whoever stands in it: `area/light.rs` |
| W73, W96 | Picking what has no mesh; the glow around what is meant | `area/halo.rs`, which only says what glows and in which colour |
| W74 | Popups that keep the focus and fill the window; any key | films and credits; any key ends the credits |
| W75, W76, W77 | Typing presses no action; styles of the game's own names; mixed colours | the ways around them are gone |
| W78, W79, W82 | Pictures by name in the wheel; models framed again by themselves; diamonds on the map | `menu/pad/wheel.rs`, `ui/figure.rs`, `ui/chart.rs` |
| W80, W81 | Pages of several sections, with headings; two keys for each action, swapped at a conflict | `menu/settings_page.rs` has the pages of the Godot frontend |
| W87 | A clock of its own for each layer of clips | `people/scenes.rs` |
| W90 | No rattling of the interface's sounds | `sound/interface.rs` |
| W91, W93 | A picture of the window, and what computer it is | reports show the interface too, and name system, processor and memory |
| W92 | Several files at once, and with a gamepad | the pages for patches |
| W95 | Time that passes without being drawn | the tests of the effects |

These the port does not use, with the reason:

| # | What | Why not |
|---|---|---|
| W67, W83 | Sorting of particles; small ones for the interface | nothing needed a change |
| W72 | Grass with a colour and a picture for each tuft | ours takes the light of the floor, or in KotOR II the colour of the area, and grows as one comes near: `area/grass.rs` |
| W73 | A normal map from a height map | the original's files need another formula: `area/relief.rs` |
| W88 | A lift for `Chase` and `Turret` | the game's core says where the camera is in each frame |
| W94 | A client for the web | the updater has nothing to offer yet: releases hold only the Godot frontend |
| W99 | Lips from a timed list | the original's lists have no rests, so there is nothing to gain |

Light from a room (W66), stand-ins and reaches (W84, W85), the limits of a gaze (W86), lens flares (W97) and raised flat meshes (W98) were on this list too. With the third list they fit. Hands that meet (W100) and the even fade of a sound (W89) fit since the fourth.

### What the port uses of the third list

| # | What | In the port |
|---|---|---|
| W101 | Light from a room for a crowd | `area/room_light.rs` says who has it, where the rays go and how what they find is mixed. The engine sends them, 20 in a frame at most, and more only for whoever has just come |
| W102, W103 | Light maps on the first texture coordinates, and the mesh that a ray met | the second copy of every wall with a light map is gone, which saves memory; `area/grass.rs` reads the light of its floor in the same way |
| W104 | A model that carries the game's own data | the table beside the store is gone from `area/models.rs` |
| W105 | A stand-in that knows both sides of a scene | the two hidden bodies for each actor are gone from `people/scenes.rs` |
| W106 | A gaze that is measured from another node | `people/heads.rs` only says how far a head turns |
| W108 | Flares with sizes in metres and without a lamp | `area/flares.rs`; the game's own shader for them is gone |
| W109 | Flat meshes raised in the order of the file | one line in `area/models.rs` in place of `area/coplanar.rs`. It is worked out while the model is read |
| W111 | A chooser for a folder | the setup and the mods page, for whoever holds a gamepad: `menu/folder.rs` |
| W112 | A model without materials arrives | the way around it is gone |
| W113 | A robot that hears warnings and errors | the tests that play a module fail at the first warning, and those with an installed game at the first error. That showed at once that most pages had lost their margin, that a style of the game had the name of one of the engine's, and W117 |

One the port does not use: the picture that the window showed last (W110) costs a copy of the picture in each frame. The menu opens one frame later instead, which nobody sees.

### What the port uses of the fourth list

| # | What | In the port |
|---|---|---|
| W114, W107, W89 | Loudness by the distance from another place, sound by sound | `sound/voices.rs` puts an ear at the leader's head and says between which distances a cry fades. All other sounds are as loud as they are for the camera: `at` in `sound/desk.rs` |
| W115, W100 | Hands that a scene leaves alone until they meet | `people/scenes.rs` only says who plays the scene and how close hands are that meet. Where one of two arms is too short, the other hand now comes to it |
| W116 | A robot that keeps quiet but for what is expected | all tests that play a game fail at the first warning, also those with an installed game. The few that cause one name it. `Robot::new_with` starts the game, so that no test hears the start of another's |
| W117 | A figure that does not blink when its page is built again | nothing to do; the tests with figures watch for warnings like the others |

### What the port uses of the fifth list

Both are warnings now, so the port has no less code for them. All tests that play a game fail at a warning, and so they find both mistakes.

| # | What | In the port |
|---|---|---|
| W118 | A material that is gone does not end the program | what is drawn with it is left out, and a warning names the node. `fx/blades.rs` still keeps the materials of a blade until its body is gone, or the blade would vanish before the body |
| W119 | A `Transform` that is put on a node by itself is told of | it was there twice, and is not any more. It had kept the ring below a target from following it, and planets with a model of their own on the galaxy map from having the size of the others: `ui/galaxy/globe.rs` |

### What the new look uses of Siloxide 0.5.0

The look needed more than boxes with round corners, so the engine got it rather than the port working round it.

| What | In the port |
|---|---|
| Closed shapes of lines and arcs (`Outline`), and widgets that have one (`Element::shape`): drawn, focused and hit in that shape | `ui/bay.rs`: every panel beside the bay follows the same circles |
| Pictures in a circle, and still model views that fill their picture | the faces, and the models on the tiles of what is worn |
| Balanced lines, a number of lines at most, and letters that get smaller before a word is broken | names on tiles, headings, answers |
| Rich text with a plate behind each line | subtitles |
| Fonts with other line heights and features | figures of one width in Saira |
| Settings: the help of a setting in a place of its own, and lines of keys that go on below their title | `menu/settings_page.rs` |
| Room between a bar and what it scrolls; whether the focus came without the mouse | all lists; `ui/wares.rs`, which leads from a thing to its buttons |

### What the port uses of Siloxide 0.5.8

These took the place of code of the port's own:

| What | In the port |
|---|---|
| A scroll area that can have the focus, and then takes the arrows, Page Up and Down, Home, End, Space and the cross of a gamepad | the messages: `ui/journal.rs` only adds the right stick. `takes_keys` alone was not enough there: it leaves keys to the actions of the game, and the arrows move the leader |
| A list built again with lower rows has lower rows | the pack and the stores no longer give their list another name for each height |
| A search that forgives typing errors (since 0.5.0) | the pack, the stores and the saves: `found` in `ui/goods.rs`. The order stays that of the list |
| `Robot::expect_fits` and the gamepad of a `Robot` (since 0.5.0) | the tests and the playtest. It found at once that the page for loading went beyond a small window |
| A limiter at the end of all sound (since 0.5.8) | `sound/desk.rs` no longer puts one on the master bus |
| `Play { keeps: true, .. }` (since 0.5.8) | `people/scenes.rs`: whoever the next clip of a scene leaves alone stays where they were |
| `tree.lost_bones` (since 0.5.8) | `area/actors.rs`: what hung on a bone that another body does not have is let go |
| `tree.set_world_gamma` (since 0.5.9) | `area/mod.rs`: the brightness in the settings, for areas and not for the title. It took the place of a table of our own |
| `Bones3d` (since 0.5.11) | `area/dangly.rs`: each guide point of hair and cloth is a bone that `area/locks.rs` moves |

Not used, with the reason:

| What | Why not |
|---|---|
| `World3d` to hold the world in a tactical pause | the camera is in the same world and goes on, so the area holds the time of its shaders itself: `hold_time` in `area/mod.rs` |
| `ActionMap::use_up` for a key that has closed something | most pages, films and messages close later in the frame, without the event of the key: `View::keys_held` |
| `long_list` with rows that can be chosen | the rows of the pack and of a store are buttons with the focus on them, from which one gets to what can be done with a thing: `ui/wares.rs` |
| `audio::run_first` | the port fills no `Generator`. Its own threads for lips listen ahead of time, and should not come first |
| `EffectCast`, `MapEffects`, what is new for paintings and maps of tiles | they are for games in 2D |

**Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. By hand: the sound, a gamepad, a captured mouse, and an hour of play in a window. A program cannot judge these.
2. The open points of [the trial](#tried-with-the-real-games), and longer recordings of KotOR II.
3. The slow first loading, and the rest of [what is left for the speed](#what-is-left-to-do-for-the-speed).
4. Packaging, then the updater, so that others can try it.
