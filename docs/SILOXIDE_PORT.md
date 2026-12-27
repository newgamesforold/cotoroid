<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has two lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Siloxide still lacks for it](#2-work-for-siloxide), and what would be better placed there.

As of 27 December 2026, against Siloxide 0.3.0 (`45cb43b`). It is played and tested with synthetic modules only. **No real area has been shown with it yet**, so everything about real models, sounds and frame times is open.

## In short

- The game can be played from the title to the credits: setup, character creation, areas, conversations, films, fights with their effects, all screens, races and turrets, saves, settings and gamepad.
- **Nothing in the engine stops the port.** Both lists of wishes, W1 to W100, are built, apart from two that wait for hardware. The port uses the second list since 0.3.0 wherever it fits, and has lost much of its own code to it. Where it does not fit, there is a third list of 13 wishes, W101 to W113. One of them is an error in the engine that the port works around (W112).
- What is left in Cotoroid is mostly detail in the looks, and the updater. The largest unknown is how it does with a real installation on a real graphics card.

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
| Party, target, action bar, order queue, pausing, health bars, small map | `combat_*.gd`, `hp_bars.gd`, `mini_map.gd` | yes | the small map and the marks over things have only unit tests |
| Conversations and computers | `dialogue_panel.gd`, `terminal_panel.gd` | yes | |
| Things, containers, store, character, powers, level up, journal, messages, map, party | `inventory_panel.gd`, `store_panel.gd`, `character_sheet.gd`, … | yes | a new class is not offered at a level |
| Galaxy map | `galaxy_map_panel.gd` | yes | without the jump between the stars and the model of the Star Forge (`star_forge_model.gd`) |
| Pazaak, workbench, swoop upgrades | `pazaak_panel.gd`, `upgrade_panel.gd`, `swoop_upgrade_panel.gd` | yes | |
| Title with its backdrop, loading, end of the game | `title*.gd`, `start_veil.gd`, `death_screen.gd` | yes | the backdrop has no smoke, no motes and no chooser of shots |
| First setup, character creation, mods, patches, reports | `first_run.gd`, `character_creation.gd`, `mods_page.gd`, `patch_page.gd`, `report_page.gd` | yes | applying a patch from its page has no test beyond choosing its files; a gamepad can choose files, but not a folder; started with `--config`, the page for the game's files says that no game is set up, because the shared setup does not know of that file |
| Saves: pictures, deleting, automatic ones, bringing them forward, those of the original | `save_load.gd`, `save_forward.gd`, `autosave.gd`, … | yes | not tried with real saves |
| Settings, keys, gamepad with wheel and hub | `settings*.gd`, `controls_page.gd`, `gamepad.gd`, `pad_*.gd`, `force_wheel.gd` | yes | chords on a gamepad were not tried by hand; no switch back to the original's effects |
| Updates | `updater.gd` | no | releases hold only the Godot frontend, and the program has no HTTP client |

### Not yet tried

- **A real installation**, with either game. Conversions, original saves, menu scenes and films come from it.
- **A window on a real graphics card**, a captured mouse, a gamepad, and the sound by ear. The tests draw without a window, with Mesa's software driver.
- **Windows.**

## 2. Work for Siloxide

Siloxide's page [What Cotoroid needs from Siloxide](https://github.com/newgamesforold/Siloxide/blob/main/docs/cotoroid-requirements.md) has three lists of wishes with the same numbers as here. It also says when each is done and how much it matters.

- The first, W1 to W62, is built, apart from the two that wait for hardware (W52, W53). The port uses it wherever it fits.
- The second, W63 to W100, came from this port and is built since 0.3.0. [Below](#what-the-port-uses-of-the-second-list) is what the port does with it.
- [The third](#the-third-list), W101 to W113, came from putting the second to use. It is on that page once [its pull request](https://github.com/newgamesforold/Siloxide/pull/8) is merged.

Cotoroid is GPL: none of its code may be copied into Siloxide. The files named here are there to read the *behaviour* from. They are in `frontends/siloxide/src`.

### What the port uses of the second list

| # | What | In the port |
|---|---|---|
| W63, W70 | Models with the game's own materials, and with walls for some of their meshes | `area/models.rs` hands its materials to the engine's store, which now shares and drops the models. A model's lamps, emitters and names are still in a table beside it (W104) |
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
| W66 | Light from a room | too many rays for a crowd, and light maps on the other texture coordinates: W101, W102. `area/room_light.rs` stays |
| W67, W83 | Sorting of particles; small ones for the interface | nothing needed a change |
| W72 | Grass with a colour and a picture for each tuft | ours takes the light of the floor and grows as one comes near: `area/grass.rs` |
| W73 | A normal map from a height map | the original's files need another formula: `area/relief.rs` |
| W84, W85, W100 | Stand-ins, reaches that let go, hands that meet | W105. `people/scenes.rs` plays the clip that the original gives each body |
| W86 | Limits of a gaze | W106. The heads are models of their own |
| W88 | A lift for `Chase` and `Turret` | the game's core says where the camera is in each frame |
| W89 | `Attenuation::Linear` | W107. The game counts the distance from the leader, not from the camera |
| W94 | A client for the web | the updater has nothing to offer yet: releases hold only the Godot frontend |
| W97 | Lens flares | W108 |
| W98 | Flat meshes raised by themselves | W109 |
| W99 | Lips from a timed list | the original's lists have no rests, so there is nothing to gain |

### The third list

None of these blocks the port. They were read in the engine's source at 0.3.0.

| # | What is missing | A way to do it | Where Cotoroid does it now |
|---|---|---|---|
| W101 | **Light from a room for a crowd.** `LitByRoom3d` sends 26 rays for each character, all equally far, as often as it moves. | the number of rays and their length by direction, and a most for each frame, with turns | `area/room_light.rs` |
| W102 | **Light maps on the first texture coordinates.** `LightMap3d` reads the second. | a choice of the set | `area/room_light.rs` |
| W103 | **The mesh that a ray met.** With `Walls3d` the game gets a triangle's number, but not the mesh it is of. | the mesh or its coordinates with `Met`, and the hit in `RoomRay` | `area/room_light.rs` |
| W104 | **A model that carries the game's own data.** `Models` keeps the `ModelFile` only. | a value of the game's beside it, which goes with it | `area/models.rs` |
| W105 | **A stand-in that knows both sides of a scene.** `StandIn` moves the first body with the clip of the one that stands in. | a clip for the first body, and a most by which a hand is led away | `people/scenes.rs` |
| W106 | **A gaze that is measured from another node.** Its limits count from the same model. | a node in place of a bone | `people/heads.rs` |
| W107 | **Loudness by the distance from another place than the ear.** | a second place in `Listener` | `sound/voices.rs` |
| W108 | **Flares with sizes in metres and without a lamp.** | a size that shrinks with distance, up to a share of the screen | `area/flares.rs` |
| W109 | **Flat meshes raised in the order of the file.** `raise_flat` puts the smaller one on top. | a switch | `area/coplanar.rs` |
| W110 | **The picture that the window showed last.** `take_picture` gives the next one, so the menu opens a frame later. | keep the last one if the game asks for it | `menu/report.rs` |
| W111 | **A chooser for a folder** that works with a gamepad. | as `file_chooser` | the system's window |
| W112 | **A model without materials never arrives.** An error: the store waits for the shaders of what has come, and does nothing while there are none. | go on when there is nothing to wait for | `area/models.rs` gives such a model a material that nothing wears |
| W113 | **A robot that hears errors.** A shader that the engine refuses is only logged, so a test does not notice. | the log of a test to ask for, or a test that fails at the first error | a test in `fx/kit.rs` makes every shader of the effects |

**Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. **One real area with a real installation, on a real graphics card.** It answers more than anything else here, and may change what comes first below.
2. In Siloxide: W112, which is an error, then W101, W102 and W107, which let the most code go here, and W111 for whoever plays with a gamepad.
3. What the real area shows to be missing, in Cotoroid.
4. The rest of the list, as other games need it too.
5. Packaging, then the updater, so that others can try it.
