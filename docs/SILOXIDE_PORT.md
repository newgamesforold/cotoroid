<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has two lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Siloxide still lacks for it](#2-work-for-siloxide), and what would be better placed there.

As of 27 December 2026, against Siloxide 0.4.0 (`530f437`). Its own tests play synthetic modules. Since that day it has also been **tried with both real games on Windows**: [what that showed](#tried-with-the-real-games).

## In short

- The game can be played from the title to the credits: setup, character creation, areas, conversations, films, fights with their effects, all screens, races and turrets, saves, settings and gamepad.
- **Nothing in the engine stops the port.** Three lists of wishes, W1 to W113, are built, apart from two that wait for hardware. The port uses them wherever they fit, and has lost much of its own code to them. Six small wishes are left, W114 to W119. One of them is an error in the engine (W117), and one ended the program (W118).
- With the real games every area shows, and recorded stretches of both stories play to their end. What is left in Cotoroid is mostly detail in the looks, and the updater. The largest unknowns are the sound by ear, a gamepad in the hand, and speed on other graphics cards.

## 1. State of the port

"Yes" means it is there and works with synthetic content. The scripts are those of `frontends/godot/scripts`.

### The area

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Rooms with light maps, hidden when they are not seen | `module.gd`, `cache_textures.gd`, `room_culling.gd`, `room_coplanar.gd` | yes | |
| Lamps, shadows, fog, sky, the light levels | `area_lighting.gd` | yes | no reflections captured in each room, no clouds and stars |
| Shiny, bumpy, moving and water surfaces | `surface_materials.gd` | yes | no `distort` of textures, no pass that shows only the front of holograms |
| Emitters | `emitters.gd`, `fx_particles*.gd` | yes | smoke without volume |
| Characters: body, head, mask, what they hold, clothes | `creature_model.gd`, `gear.gd`, `armour_bodies.gd` | yes | head gear and the faces of the dark side have no test |
| Clips, loops of rooms, poses that slide into each other | `module.gd`, `clip_share.gd`, `room_loops.gd`, `pose_slide.gd` | yes | |
| Light on characters from the room | `lightmap_probes.gd` | yes | |
| Hair, cloth, straps; grass; lens flares | `dangly.gd`, `grass.gd`, `lens_flares.gd` | yes | cloth does not flutter |
| Cameras of the player and of scenes, shaking, mouse look | `camera_style.gd`, `content_camera.gd`, `screen_shake.gd`, `control_style.gd` | yes | a locked target stays locked when the camera turns away |
| Actors of staged scenes, hands that meet, heads that turn, lips | `stunt_reach.gd`, `arm_reach.gd`, `head_turn.gd`, `mouth_sync.gd` | yes | clips of scenes that the cache lacks are converted while the module begins, which can halt it |
| Picking, with the glow around what is meant; marks of mines | `pick_halo.gd`, `trap_markers.gd` | yes | |
| The dead, and those one walks through | `corpse_fade.gd`, `pass_fade.gd` | yes | walking through someone has no test |
| Blades, shots, blows, Force powers, explosions, shields, conditions | `combat_fx.gd`, `visual_fx.gd`, `status_look*.gd`, `fx_*.gd`, `fx_redesign/` | yes | the rings of some powers and bursts lie flat on uneven ground, while pools and pulses follow it; force fields do not ripple when they are hit; "ultra" looks like "full"; at the lowest level blows and shots keep a simple form of the new look, not the original's |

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

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Party, target, action bar, order queue, pausing, health bars, small map | `combat_*.gd`, `hp_bars.gd`, `mini_map.gd` | yes | |
| Conversations and computers | `dialogue_panel.gd`, `terminal_panel.gd` | yes | |
| Things, containers, store, character, powers, level up, journal, messages, map, party | `inventory_panel.gd`, `store_panel.gd`, `character_sheet.gd`, … | yes | a new class is not offered at a level |
| Galaxy map | `galaxy_map_panel.gd` | yes | without the jump between the stars and the model of the Star Forge (`star_forge_model.gd`) |
| Pazaak, workbench, swoop upgrades | `pazaak_panel.gd`, `upgrade_panel.gd`, `swoop_upgrade_panel.gd` | yes | |
| Title with its backdrop, loading, end of the game | `title*.gd`, `start_veil.gd`, `death_screen.gd` | yes | the backdrop has no smoke, no motes and no chooser of shots |
| First setup, character creation, mods, patches, reports | `first_run.gd`, `character_creation.gd`, `mods_page.gd`, `patch_page.gd`, `report_page.gd` | yes | applying a patch from its page has no test beyond choosing its files; started with `--config`, the page for the game's files says that no game is set up, because the shared setup does not know of that file |
| Saves: pictures, deleting, automatic ones, bringing them forward, those of the original | `save_load.gd`, `save_forward.gd`, `autosave.gd`, … | yes | original saves were converted by the command line, not from the setup page |
| Settings, keys, gamepad with wheel and hub | `settings*.gd`, `controls_page.gd`, `gamepad.gd`, `pad_*.gd`, `force_wheel.gd` | yes | chords on a gamepad were not tried by hand; no switch back to the original's effects |
| Updates | `updater.gd` | no | releases hold only the Godot frontend, and the program has no HTTP client |

### Tried with the real games

Both games, patched (`k1-patched`, `k2-patched`), on Windows 11 with an integrated Intel graphics card. The tools for it are in the frontend's [README](../frontends/siloxide/README.md#with-an-installed-game).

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

The program also opens its window there, runs steadily and closes by itself. What the window showed was not captured, only what is drawn without one.

This found eleven errors in this frontend and one in the shared character creation, which no synthetic module had shown. The worst: nobody could walk, pause or open a page while anyone said a line in passing; and the program ended when someone with a lightsaber disappeared. All are mended, and those that a synthetic module can show have a test.

Open, and not matters of this frontend:

- **Atton's first conversation (KotOR II) in both frontends.** A droid attacks the player some way off, Atton hears it and walks to the bars of the cage. The still cameras after that miss Atton's face. The content asks for the walk: the droid stands within hearing, and Atton's own script sends a companion who is not in the party yet to the attacker ([engine actions](kb/scripts-dialogue/engine-actions.md)). So neither the reach of a shout nor hearing is shown to be wrong. What is open is what a creature does that is shut in on all sides. Ours sets off, and after half a second against the bars is stopped by them with its middle only ([ADR-0015](adr/0015-locomotion-and-steering.md) amendment 26, "Where the body does not fit"), which takes Atton 1.1 m off. By the only description there is, a body never comes nearer than its own room, which would leave at most 0.7 m, or it does not set off at all ([walkmesh and pathing](kb/world-ai/walkmesh-and-pathing.md)). A look at the original game would settle it.
- **Music that is only there as `.mp3`** is not found, in either frontend: `mus_a_arriv` and `mus_a_visas` of KotOR II.
- **The Godot frontend's screen of a computer** covers the picture behind it almost wholly, though its script asks for a tenth.

Not yet tried: the sound by ear, a captured mouse and a gamepad in the hand, other graphics cards, Linux with a real installation, original saves of KotOR II, and patching an installation.

## 2. Work for Siloxide

Siloxide's page [What Cotoroid needs from Siloxide](https://github.com/newgamesforold/Siloxide/blob/main/docs/cotoroid-requirements.md) has four lists of wishes with the same numbers as here. It also says when each is done and how much it matters.

- The first, W1 to W62, is built, apart from the two that wait for hardware (W52, W53). The port uses it wherever it fits.
- The second, W63 to W100, came from this port and is built since 0.3.0. [Below](#what-the-port-uses-of-the-second-list) is what the port does with it.
- The third, W101 to W113, came from putting the second to use and is built since 0.4.0. [Below](#what-the-port-uses-of-the-third-list) is what the port does with it.
- [The fourth](#the-fourth-list), W114 to W119, came from putting the third to use and from the real games. W114 to W117 are on that page once their pull request is merged; W118 and W119 are only here.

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
| W72 | Grass with a colour and a picture for each tuft | ours takes the light of the floor and grows as one comes near: `area/grass.rs` |
| W73 | A normal map from a height map | the original's files need another formula: `area/relief.rs` |
| W100 | Hands that meet, with `Meeting3d` | arms would also follow the scene while no hands meet: W115 |
| W88 | A lift for `Chase` and `Turret` | the game's core says where the camera is in each frame |
| W89 | `Attenuation::Linear` | the game counts the distance of a cry from the leader, not from the camera: W114 |
| W94 | A client for the web | the updater has nothing to offer yet: releases hold only the Godot frontend |
| W99 | Lips from a timed list | the original's lists have no rests, so there is nothing to gain |

Light from a room (W66), stand-ins and reaches (W84, W85), the limits of a gaze (W86), lens flares (W97) and raised flat meshes (W98) were on this list too. With the third list they fit.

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

These the port does not use, with the reason:

| # | What | Why not |
|---|---|---|
| W107 | Loudness by the distance from another place than the ear | it counts for all sounds, and in this game only cries are as loud as they are for the leader: W114 |
| W110 | The picture that the window showed last | it costs a copy of the picture in each frame. The menu opens one frame later instead, which nobody sees |

### The fourth list

None of these blocks the port. They were found at 0.4.0, the last two with the real games.

| # | What is missing | A way to do it | Where Cotoroid does it now |
|---|---|---|---|
| W114 | **Loudness by the distance from another place, sound by sound.** `Listener::near` counts for all that is heard. | a choice with each sound, or for a bus | `fade` in `sound/voices.rs` |
| W115 | **Hands that a scene leaves alone until they meet.** A `StandIn` leads its hands all the time, also in a `Meeting3d`. | a switch in `Meeting` that leads them only as much as they meet | `join_hands` in `people/scenes.rs` |
| W116 | **A robot that keeps quiet but for what is expected.** `keep_quiet` knows no exceptions. | a list of lines that may come | tests with an installed game only watch for errors: `tests/common/install.rs` |
| W117 | **A figure that does not blink when its page is built again.** An error: a `follow` hands the picture of the old `model_view` to the new one, although it is gone. | forget the picture with the view that made it, wherever it is shown | nowhere; one frame lacks the figure, such as when a level is chosen. Two tests with figures only watch for errors: in `tests/pages.rs` and `tests/panels_pages.rs` |
| W118 | **A removed material that does not end the program.** Drawing something whose material is gone is an error that ends everything. A destroyed texture is only left out, with a warning. | the same for materials: leave it out and warn once | `left` in `fx/blades.rs` keeps the materials of blades until their bodies are gone |
| W119 | **A place that is not taken silently.** `tree.insert(node, Transform)` compiles and does nothing: a node is where its `Spatial` says. | move the node, or say in the log that nothing reads it | nowhere; it had kept the ring below a target from following it |

**Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. By hand: the sound, a gamepad, a captured mouse, and an hour of play in a window. A program cannot judge these.
2. The open points of [the trial](#tried-with-the-real-games), and longer recordings of KotOR II.
3. The wishes that are left, W117 first, whenever Siloxide is worked on anyway.
4. Packaging, then the updater, so that others can try it.
