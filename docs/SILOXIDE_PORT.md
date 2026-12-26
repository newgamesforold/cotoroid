<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has two lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Cotoroid wishes for in Siloxide](#2-wish-list-for-siloxide): 62 things, the most useful first.

As of 26 December 2026, against Siloxide `c7f0b4b` (0.2.0). It is played and tested with synthetic modules only. **No real area has been shown with it yet**, so everything about real models, sounds and frame times is open.

## In short

- An area can be played: walking, doors, conversations, fights, things, stores, levels, the party, saves and sound.
- **Nothing in the engine stops the rest of the port.** Eight of the [wishes](#first) would save the most work or decide who can play.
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

## 2. Wish list for Siloxide

All that Cotoroid would like the engine to have, for the whole port and not only for what is ported so far. Siloxide's own `docs/cotoroid-requirements.md` says what must be *possible*, and nearly all of it is. This list is about what the game still has to build on top, where the engine could save it the work.

**Nothing here blocks the port.** Each wish either has a way around it in one of the two frontends, or can be left out at first.

- **Weight:** A, it saves the port the most work, or decides who can play. B, worth building. C, nice to have.
- **Today:** what Siloxide `c7f0b4b` has, from reading its code and documents. "Nothing" means that no such thing was found.
- **See:** where Cotoroid does it now, to read the *behaviour* from. Names ending in `.gd` are in `frontends/godot/scripts`, the others in `frontends/siloxide/src`. Cotoroid is GPL: none of its code may be copied into Siloxide.

The weights are a judgement. Those for looks and speed should be looked at again after the first real area.

### First

| # | Wish | Why first |
|---|---|---|
| W1 | A camera that stays out of walls | every minute of play needs it |
| W5 | The lamps that matter | every area has more lamps than can be lit |
| W6 | Rooms that hide each other | decides the frame time of large areas |
| W11 | Models by name, in the background | loading, doors and new arrivals all rest on it |
| W18 | Swinging meshes without bones | the original's hair and robes have no bones to swing |
| W24 | Effects as one thing | the effects are the largest part still to port |
| W32 | Boxes with cut corners | every screen is made of them |
| W52 | Old graphics cards | it decides who can play at all |

### Camera and picking

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W1 | **A camera that stays out of walls.** Given a `RayScene` and a mask, it comes in at once when a wall is in the way, looks a little to each side as well as at the middle, and goes out again slowly. | `Orbit` leaves its distance to the program | `area/orbit.rs` | A |
| W2 | **Shaking by a curve.** A strength over time, once or again and again until it is told to stop. The same curve can drive a gamepad's motors. | `Shake` only fades out; `Rumble` has one strength for its whole time | `screen_shake.gd` | B |
| W3 | **What the middle of the screen means.** With a gamepad or mouse look there is no pointer. Among the candidates that the game allows, take the one closest to the middle and near enough, do not jump between two that are alike, and keep one that was locked. | `pick_models` finds what a ray meets or nearly meets | `soft_target.gd` | B |
| W4 | **Seeing through who is in the way.** A whole character, with head and weapons, fades to a given strength and back, as one body and without its insides showing. | `Instance::transparency`, for each mesh | `pass_fade.gd` | C |

### Places and light

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W5 | **The lamps that matter.** A limit for how many are lit and how many cast shadows, by distance and an importance that the game gives. Those that go in and out fade. Some places are kept for lamps that only shine on characters, and lamps of effects count too. | a lamp can fade with distance; there is no limit | `area/light.rs` | A |
| W6 | **Rooms that hide each other.** From lists of which room sees which: hide a room with its lamps, clips, emitters and characters, and keep those next door for a moment so that nothing flashes. | groups that can be hidden at once; the choosing, the clips and the delay are the game's | `room_culling.gd` | A |
| W7 | **Light maps as old games meant them.** Picture and light multiplied as the numbers in their files, with smooth reading between texels and a little noise against bands in the dark. | `light_map` multiplies real light, which looks different | `area/room.wgsl` | B |
| W8 | **Light for characters from light maps.** Rays from the chest in several directions, the light map's colour where each lands, and from that light from all sides. | `RayMesh::uv2` and `Surroundings`; what is between them is missing | `lightmap_probes.gd` | B |
| W9 | **Surfaces in one plane.** A small push towards the camera for a material or an instance, for floor pieces that lie exactly on others and flicker. | nothing for surfaces | `room_coplanar.gd` | C |
| W10 | **How much of a lamp is seen.** A soft number from 0 to 1 for a point in the world. A flare or a glow is then easy to draw. | shaders can read the depth | `lens_flares.gd` | C |

### Models

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W11 | **Models by name, in the background.** One request for each name, however many ask; it answers "wait", "here" or "never"; what nobody uses goes. Bringing them to the GPU is spread over frames while the game runs. | `Loader` reads in the background, and equal parts are shared; joining the two is the game's | `area/models.rs`, `model_prefetch.gd` | A |
| W12 | **A model as a whole.** Layers, shadow, transparency and visibility for all its meshes in one call, also for a head, a weapon or a body that is put on later. | each mesh node by itself | `area/actors.rs` | B |
| W13 | **A model's walls.** Its meshes in a `RayScene` with a mask, which follow its nodes, such as a door that swings, and go with it. | each mesh by hand | `area/actors.rs` | B |
| W14 | **Another picture on one character.** Change a texture of one model in the scene and share the rest. | another material for each mesh by hand; an instance's own values are numbers only | `armour_bodies.gd` | B |
| W15 | **Names without regard to case,** for bones and clips. | compared exactly | `area/actors.rs` | C |

### Movement

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W16 | **Feet that keep the step.** Between two clips that repeat, such as walk and run, both stay at the same share of their length while one goes over into the other. Better still, a mix of the two by speed. | a fade, a speed and a seek | `area/clips.rs` | B |
| W17 | **Clips that an outside clock drives.** A clip runs smoothly by itself and is only put right when it is off by more than a tolerance. It stands exactly on time while the clock is held, and keeps its last pose after its end. | `advance_to` is always exact | `area/clips.rs` | B |
| W18 | **Swinging meshes without bones.** Each point has a number for how free it is, and the mesh hangs on one spring. It trails when its owner moves, and rests when they stand. | `Loose` swings bones; meshes can carry such numbers for a shader | `dangly.gd` | A |
| W19 | **Turning and leaning.** Turn at a limited speed the shorter way, with a clip for left or right while the turn is large, and lean with the ground. | nothing | `turn_step` and `tilt_blend` in `cotoroid-frontend` | B |
| W20 | **Lips from shapes.** Between two poses out of a row, chosen by time, on the bones of the mouth only, with an end that is held or faded. | layers and bone masks; the row of shapes is the game's | `mouth_sync.gd` | C |
| W21 | **Hands that meet.** In a scene made for one body and played by another, the hands go where the first one's would be. A hidden copy of the first body plays along to tell. | `Reach` | `stunt_reach.gd` | C |

### Effects

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W22 | **Bent pictures that keep glow and smoke.** Heat, stealth and shockwaves in front of sparks or a lightsaber. | `screen_color` sees solid things only | `status_look.gd` | B |
| W23 | **More from emitters.** Several bursts at set times; particles that leave others when they end; a pull towards a point; birth by distance travelled; bouncing off a `RayScene`. | one burst or a steady flow; own motion in Rust | `fx_particles.gd`, `fx_particles_chunks.gd` | B |
| W24 | **Effects as one thing.** Particles, lights, sounds, marks on the ground, trails and a shake with their times, described once. Then "play this on that bone": it follows, holds with the world, ends softly when told, says when it is over, and takes nothing along that is still seen. | the parts, one by one | `visual_fx.gd`, `combat_fx.gd`, `fx_redesign/` | A |
| W25 | **Lights that belong to effects.** Fire that flickers, bolts that light the walls they pass, with a limit for all together. | lamps by hand | `fx_particles.gd`, `fx_combat.gd` | B |
| W26 | **Particles joined to a ribbon.** One band through all living particles of an emitter. | `ribbon` makes one from points | `fx_ribbon.gd` | C |
| W27 | **Dissolving.** Any material breaks up with a glowing edge, with no second version of its shader. | overlays on a material, or another material in its place | `corpse_fade.gd` | C |
| W28 | **Grass on given ground.** Tufts scattered over triangles by density, the same each time, thinner far away, moved by wind. | many copies of a mesh | `grass.gd` | C |

### Interface

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W29 | **Tied to a place in the world.** A widget that follows a node or a bone. As wanted, it hides behind walls, stays at the edge with an arrow, and makes room for others. For names, health bars, numbers and what someone calls out. | `project` by hand; text in the world | `hp_bars.gd`, `hover_name.gd`, `ui/hud.rs` | B |
| W30 | **Long lists of the game's own rows.** Only the rows in view are built, with any widgets in them. | `ItemList` and `TreeView` do it for text and icons; `Table` builds every row | `inventory_panel.gd`, `store_panel.gd` | B |
| W31 | **A model to turn.** A model in a frame: drag, wheel and stick turn and zoom, for the whole body or the head, with its own light. It costs nothing while closed. | the parts: a view, a world of its own, an orbit | `inv_model_view.gd` | B |
| W32 | **Boxes with cut corners in a theme,** with border, glow and shadow, and thin lines that stay whole in small windows. | round corners only; drawing by hand | `ui/theme.rs` | A |
| W33 | **In proportion to the window.** A design height, so that a screen made for 1080 lines looks the same at 720 and 2160. | steps of whole numbers, or a fixed factor | `ui/mod.rs` | B |
| W34 | **Pictures by name.** Read in the background, shared, and gone with the last widget that shows them. | `share_picture` for materials; widgets take a bare `TextureId` | `ui/icons.rs` | B |
| W35 | **A wheel to choose from.** Hold a button, push the stick, let go. With pages, a middle that cancels, and a mouse as well. | nothing | `force_wheel.gd` | B |
| W36 | **A map to look at.** A picture that can be moved and zoomed, with marks that keep their size, and a soft edge for what is unexplored. | `siloxide-map` has soft fog for its own maps, not as a widget | `area_map_view.gd`, `mini_map.gd` | B |
| W37 | **Pages.** One at a time, each with a key that opens and closes it, a way back, tabs for a gamepad's shoulder buttons, and the world held meanwhile. | dialogs, tabs and sets of actions | `ui/mod.rs`, `pad_hub.gd` | B |
| W38 | **Settings from a list.** The game names its settings with kind, range, help and default. The engine makes the page, saves it, resets it and knows presets. The page for the keys, with a warning at conflicts, is one of them. | `Settings` keeps the file and `ActionMap` the keys; the pages are the game's | `settings_screen.gd`, `controls_page.gd` | B |
| W39 | **A curtain.** A cover that is there at once, stays until the game says that the first picture is right, and fades. Also bars above and below, and a fade to a colour. | nothing ready-made | `start_veil.gd` | C |
| W40 | **Text that appears letter by letter,** and can be finished at once. | nothing | none; for datapads and computers | C |
| W41 | **Blurred background behind panels.** | shaders of the interface can read what is behind, not blurred | none | C |
| W42 | **Icons from vector files.** | pictures only; own drawing | `ui_kit.gd` draws its own | C |

### Sound

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W43 | **Echo that glides.** From one room's reverb to the next over a time. | the reverb's settings can be changed at once | `room_reverb.gd` | C |
| W44 | **Music that rests.** A piece plays, then nothing for some time, then again; another interrupts it, and it comes back after. | parts that follow each other | `sound.rs` | C |
| W45 | **A filter for one voice,** for a sound behind a wall or in another room. The game says how much. | filters on a bus | none | C |
| W46 | **Which device to use,** with a list for the settings. | always the system's own | none | C |
| W47 | **Pitch by movement,** for racers and shots that pass by. | pitch by hand | none | C |
| W48 | **More than two speakers, and 3D sound for headphones.** | stereo | none | C |
| W49 | **Silence that is easy to find.** `siloxide::run` with a choice of no sound device. | `Audio::silent`, but only through `app::run` | `main.rs` | C |

### Gamepad and the player's computer

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W50 | **Aiming by moving the gamepad,** for turrets and mouse look, and touchpads. | nothing | none | C |
| W51 | **Which preset for which card.** From the kind and memory of the card, better with a short measurement, and a sentence for the player if it cannot run at all. | the card's kind and memory, four presets, and the message | `gpu_preset.gd` | B |
| W52 | **Old graphics cards.** First, try the cards that players have and write down what happens. Only then decide whether something below Vulkan 1.3 is worth it. | Vulkan 1.3 with bindless textures; no old card was tried | P1 in Siloxide's `docs/cotoroid-requirements.md` | A |
| W53 | **Steam Deck.** Tried by hand, with fitting defaults. | untried | none | C |
| W54 | **Pictures for HDR screens.** | no | none | C |

### For the developer

| # | Wish | Today | See | Weight |
|---|---|---|---|---|
| W55 | **A measuring run.** Wait until all is loaded, warm up, measure for some seconds, and write average, slowest frames and GPU parts into a file that two runs can be compared by. | the profiler's frames, and a measurement inside one example | `frame_probe.gd` | B |
| W56 | **A test for smoothness.** The robot fails when a shader is compiled, or a frame takes too long, after loading has ended. | the renderer knows how many pipelines are still being compiled | `effect_rehearsal.gd` works against such frames | B |
| W57 | **A stage to look at things.** One model, clip, effect or screen by itself, with a camera to fly, sliders for its values, and pictures of all in a row. | the inspector for a running game, and reloading | `effects_gallery` and `ui_gallery` in `frontends/godot/smoke` | B |
| W58 | **An example with a core of its own.** Fixed steps, commands in, a snapshot out, and a screen that asks for something and shows the refusal a frame or more later. | examples without such a core | `ask` in `ui/mod.rs`, `play.rs` | B |
| W59 | **Films of the game at a fixed rate,** for reports and for comparing two versions. | single pictures | none | C |
| W60 | **A console** with commands and values that the game adds. | nothing | none | C |
| W61 | **Checks and releases.** Siloxide's tests run by themselves at each change, and each version says what a game has to change. Cotoroid's checks need a way to fetch the private repository. | versions with tags; no workflow and no list of changes in the repository | the merge gate leaves `frontends/siloxide` out | B |
| W62 | **A black texture** next to `TextureId::WHITE`. | a shader's own default can be black | none | C |

### Not wanted

- **Not needed for Cotoroid:** physics, path finding, a scene editor, terrain, spot lights, depth of field, real-time global light, ray tracing, simpler meshes at a distance, scripting, networking.
- **Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. **One real area with a real installation.** It answers more than anything else here, and may change the weights above.
2. In Siloxide: W1, W5, W11 and W32, which replace code that the port has already. W12, W13, W16 and W33 go well with them.
3. W6, W8 and W18, with surfaces and emitters in Cotoroid. Then an area looks right. W52 can go on beside it.
4. Films, datapads, message boxes and tutorial windows, so that nothing of the story is missing.
5. W24, before the effects of fights and powers are ported on top of it. Then sounds, rings, the order queue, and W29 for health bars.
6. Title, character creation, settings and gamepad, with W31, W35, W37, W38 and W51. Then it can be packaged and tried by others.
7. Races and turrets.
