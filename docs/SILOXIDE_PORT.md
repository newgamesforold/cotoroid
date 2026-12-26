<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has three lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Siloxide lacks](#2-what-siloxide-lacks) that the port needs.
3. [What Cotoroid has that belongs in Siloxide](#3-what-belongs-in-siloxide).

As of 26 December 2026, against Siloxide `c7f0b4b` (0.2.0). It is played and tested with synthetic modules only. **No real area has been shown with it yet**, so everything about real models, sounds and frame times is open.

Lists 2 and 3 describe behaviour. Cotoroid is GPL: none of its code may be copied into Siloxide.

## In short

- An area can be played: walking, doors, conversations, fights, things, stores, levels, the party, saves and sound.
- **Nothing in the engine stops the rest of the port.** Of what was missing, the most useful are a camera that stays out of walls, a choice of the lamps that matter, and boxes with cut corners.
- The largest parts still to port are the effects (about 28,600 lines of GDScript), the title screen with setup and character creation, the minigames, and settings with gamepad support.

## 1. State of the port

"Yes" means it is there and works with synthetic content. The scripts are those of `frontends/godot/scripts`.

### The area

| Part | Godot | Siloxide | Still to do |
|---|---|---|---|
| Rooms, with their light maps | `module.gd`, `cache_textures.gd` | yes | rooms that are not seen are not hidden yet (`room_culling.gd`) |
| Lamps, fog and sky colour | `area_lighting.gd` | yes | shadows of lamps, sky models, the light tiers |
| Characters: body, head, mask, what they hold, clothes | `creature_model.gd`, `gear.gd`, `armour_bodies.gd` | yes | transparent clothes, clothes that fall back to the first picture, faces of the dark side |
| Clips: rest, walk, run, turn, gestures, doors, loops of rooms | `module.gd`, `clip_share.gd`, `room_loops.gd` | yes | loops that stop out of sight, poses of staged actors |
| Light on characters from the room | `lightmap_probes.gd` | no | the engine has `Surroundings` for it |
| Camera of the player | `module.gd`, `camera_style.gd` | yes | |
| Cameras of conversations and scenes | `content_camera.gd` | yes | shake (`screen_shake.gd`) |
| Actors of staged scenes, hands that meet, heads that turn | `stunt_reach.gd`, `arm_reach.gd`, `head_turn.gd` | no | the engine has `Reach` and `Gaze` |
| Picking with the mouse | `pick_halo.gd` | yes | the glow around what is meant, other priorities in a fight |
| Shiny, bumpy, moving and water surfaces | `surface_materials.gd` | no | |
| Emitters | `emitters.gd`, `fx_particles*.gd` | no | |
| Hair, cloth, straps | `dangly.gd` | no | the engine has `Loose` |
| Grass, lens flares, trap markers | `grass.gd`, `lens_flares.gd`, `trap_markers.gd` | no | |
| Effects of fights, powers and conditions | `combat_fx.gd`, `visual_fx.gd`, `status_look*.gd`, `fx_*.gd`, `fx_redesign/` | no | |
| Fading of the dead and of those one walks through | `corpse_fade.gd`, `pass_fade.gd` | no | |

### Sound

| Part | Godot | Siloxide | Still to do |
|---|---|---|---|
| Music, battle music, music of conversations, background | `audio_frontend.gd` | yes | |
| Voice lines, sound objects, sounds of doors and effects | `audio_frontend.gd` | yes | |
| Echo of rooms | `room_reverb.gd` | no | the engine has `Reverb` |
| Shouts of characters, steps, blades and shots | `creature_voice.gd`, `footsteps.gd`, `combat_sound.gd` | no | the engine tells moments of clips |
| Lips | `mouth_sync.gd` | no | |
| Sounds of the interface | `ui_sound.gd` | no | |

### Screens

| Part | Godot | Siloxide | Still to do |
|---|---|---|---|
| Party, target, bar, messages, tactical pause | `combat_hud.gd`, `combat_bar.gd`, `combat_pause.gd` | yes | order queue, pausing by itself, health bars and rings in the world, icons of effects, choosing what is on the bar, Force forms, small map |
| Conversations and computers | `dialogue_panel.gd`, `terminal_panel.gd` | yes | skipping a whole scene |
| Inventory, containers | `inventory_panel.gd` | yes | comparing, sorting, the turning model |
| Store | `store_panel.gd` | yes | |
| Character, powers and feats | `character_sheet.gd`, `actions_panel.gd` | yes | a power that needs a target can only be used from the bar |
| Level up | `level_up_screen.gd` | yes | |
| Journal, messages, map | `journal_panel.gd`, `message_log.gd`, `map_panel.gd` | yes | soft edge of the fog on the map, travelling back to the ship |
| Party selection | `party_panel.gd` | yes | companions in 3D, stances |
| Galaxy map | `galaxy_map_panel.gd` | plain list | the map itself |
| Pazaak | `pazaak_panel.gd` | yes | hints of the tutorial, card pictures |
| Workbench, item creation | `upgrade_panel.gd` | yes | what a part would change; creation was not tried |
| Swoop upgrades (KotOR II) | `swoop_upgrade_panel.gd` | yes | |
| Races and turrets | `minigame_*.gd` | **won at once** by the core's stand-in, as with the other frontend's setting | the games themselves |
| Films | `movie_screen.gd` | **left out** | decoding is in `cotoroid-frontend`; the engine has a `movie` widget |
| Datapads, message boxes, tutorial windows | `presentation.gd`, `tutorial_window.gd` | **left out**: their text is not shown | |
| Pause menu, end of the game | `pause_menu.gd`, `death_screen.gd` | yes | credits (`ending_screen.gd`) |
| Saving and loading | `save_load.gd` | yes | saves of the original, bringing saves forward to other content, automatic saves, pictures and deleting of saves |
| Title, first setup, character creation, mods, updates, reports | `title.gd`, `first_run.gd`, `character_creation.gd`, `mods_page.gd`, `updater.gd`, … | no | a new game starts with the command line |
| Settings, keys, gamepad | `settings*.gd`, `controls_page.gd`, `gamepad.gd`, `pad_*.gd` | no | the keys are the defaults of the other frontend |

### Not yet tried

- A real installation, with either game. Loading a save has only been tried up to the core's refusal of a synthetic one.
- A window on a real graphics card. The tests draw without a window, with Mesa's software driver.
- Windows.

## 2. What Siloxide lacks

Everything here has a way around it in Cotoroid, so nothing waits for it. Each was looked for in Siloxide's code and documents. "Weight" is A for what most helps the port, C for a convenience.

| # | What | Way around it now | Weight |
|---|---|---|---|
| G1 | **A camera that stays out of walls.** `Director3d`'s orbit leaves its distance to the program. Wanted: given a `RayScene` and a mask, it comes in at once when a wall is in the way, looks a little to each side as well as at the middle, and goes out again slowly. | `area/orbit.rs` | A |
| G2 | **The lamps that matter.** Content places dozens. Wanted: a limit for how many are lit, by distance and an importance the game gives, with those that go in and out fading, and some kept for lamps that shine on characters. | `area/light.rs` | A |
| G3 | **Boxes with cut corners in a theme.** `BoxStyle` has round corners only. With `StyleBox::drawn` the game draws them itself, and has to know that lines need soft edges, or parts of them vanish in small windows. | `ui/theme.rs` | A |
| G4 | **Light maps multiplied as stored.** Games of that time multiplied picture and light as the numbers in their files. `StandardMaterial::light_map` does it with real light, which looks different. Wanted: a switch for it, with smooth reading between texels and a little noise against bands in the dark. | `area/room.wgsl` | B |
| G5 | **Which layers a model is on.** `spawn_model` has no choice for it, so the game goes through all child nodes each time, and again for each thing that hangs on the model. | `area/actors.rs` | B |
| G6 | **A model's walls.** Wanted: put the meshes of a model into a `RayScene` with a mask, and have them follow the model's nodes, such as a door that swings, and go with it. | `area/models.rs`, `area/actors.rs` | B |
| G7 | **Clips that keep the step.** When one clip that repeats takes over from another, as from a walk to a run, it should be able to start at the same share of its length. `Play` has only a fade and a speed. | `area/clips.rs` | B |
| G8 | **The interface in proportion to the window.** `ContentScale::Auto` goes in steps for the whole window. Wanted: a design height, so that a screen made for 1080 lines looks the same at 720 and 2160. | `ui/mod.rs`, each frame | B |
| G9 | **Pictures for the interface.** `share_picture` counts users for materials; the interface takes a bare `TextureId`. Wanted: the same sharing and lifetime there, and reading on another thread by a name. Now they are read when first shown, and stay for good. | `ui/icons.rs` | B |
| G10 | **Names of bones without regard to case.** `Skeleton::bone` compares exactly; the original's names differ in case between models. | `area/actors.rs` | C |
| G11 | **Silence.** `siloxide::run` always opens a sound device; `app::run` with `Game::new` can do without, but that is easy to miss. | `main.rs` | C |
| G12 | **A black texture.** `TextureId` has white only. A shader's parameter can default to black, but a material of the program cannot name one. | not needed so far | C |

Siloxide's own list has more that Cotoroid may want later: text to speech, lens flares (left to the game), muffled sound behind walls, and older graphics cards without Vulkan 1.3. The last is the only one that could keep players out: see P1 in Siloxide's `docs/cotoroid-requirements.md`.

## 3. What belongs in Siloxide

Things that Cotoroid has built for itself and that know nothing of KotOR. The first ones are also gaps above. "Where" is where Cotoroid does it, to read the behaviour from.

| # | What | Where | Why the engine |
|---|---|---|---|
| E1 | G1, G2, G6, G7 of the list above | `area/` in `frontends/siloxide` | every 3D game with a party and rooms needs them |
| E2 | **Clips that an outside clock drives.** `advance_to` exists. Around it Cotoroid keeps a tolerance: a clip runs smoothly by itself and is only corrected when it is off by more than 50 ms, stands exactly on time while the clock is held, and stays on its last pose after its end. | `area/clips.rs` | every game whose rules run apart from its picture |
| E3 | **Turning on the spot.** Someone turns at a limited speed, along the shorter way, with a clip for left or right while the turn is large enough, and leans with the ground. | `turn_step`, `tilt_blend` in `cotoroid-frontend` | part of "Feet that match the ground" (C6) |
| E4 | **Light for characters from light maps.** Rays from the chest in ten directions, the light map's colour where each lands, and from that light from all sides. | `lightmap_probes.gd` | `RayMesh::uv2` and `Surroundings` are there; what is between them is the same for each game with baked light |
| E5 | **Rooms that hide each other.** From lists of which room sees which: hide rooms, stop their clips, lamps and emitters, and keep those next door for a moment so that nothing flashes. | `room_culling.gd`, `room_vis.rs` | the lists are the game's, the hiding is not |
| E6 | **Models by name, in the background.** One request for each name, however many ask; answers "wait", "here" or "never"; drops what nobody uses. | `area/models.rs` | `Loader` and `shared_model` are the halves of it |
| E7 | **A soft edge for what is unexplored.** A grid of seen and unseen cells drawn as one smooth picture over a map. | `area_map_view.gd` | `siloxide-map` has a `Fog` that fades like this over its own maps; an interface built of widgets cannot use it |
| E8 | **What was asked and what came of it.** A screen asks the core for something, and shows the refusal one or more frames later, or the change. Five screens needed the same few lines. | `ask` in `ui/mod.rs` | all three games have a core that answers later; perhaps an example is enough |
| E9 | **Pages.** One at a time, each with a key that opens and closes it, a way back, and the world held meanwhile. | `ui/mod.rs` | as above |
| E10 | **Music that rests.** A piece plays, then nothing for some time, then again; another interrupts it, and it comes back after. | `sound.rs` | next to the music in parts that is there |
| E11 | **Hands that meet.** In a scene made for one body and played by another, the hands go where the first one's would be. A hidden copy of the first body plays along to tell. | `stunt_reach.gd` | `Reach` is there; the copy is general |
| E12 | **Which preset for which card.** From the kind and memory of the card, and a sentence for the player if it cannot run at all. | `gpu_preset.gd` | the presets are the game's, the judging is not |
| E13 | **A measuring run.** Start, wait until all is loaded, warm up, measure for some seconds, write the numbers into a file, end. | `frame_probe.gd` | the profiler is there; this makes it a test that can be repeated |

**Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. **One real area with a real installation.** It answers more than anything else here.
2. In Siloxide: G1, G2 and G3, then G5 to G7.
3. Rooms that hide each other, light on characters, surfaces, emitters. Then an area looks right.
4. Films, datapads, message boxes and tutorial windows, so that nothing of the story is missing.
5. Fights: effects, sounds, rings, health bars, the order queue.
6. Title, character creation, settings and gamepad. Then it can be packaged and tried by others.
7. Races and turrets.
