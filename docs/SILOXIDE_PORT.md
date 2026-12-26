<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has two lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Cotoroid wishes for in Siloxide](#2-wish-list-for-siloxide): where each of the wishes is built today.

As of 26 December 2026, against Siloxide `c7f0b4b` (0.2.0). It is played and tested with synthetic modules only. **No real area has been shown with it yet**, so everything about real models, sounds and frame times is open.

## In short

- An area can be played: walking, doors, conversations, fights, things, stores, levels, the party, saves and sound.
- **Nothing in the engine stops the rest of the port.** Eight of the [wishes](https://github.com/newgamesforold/Siloxide/blob/main/docs/cotoroid-requirements.md#first) would save the most work or decide who can play.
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

The list is in Siloxide's own repository: [`docs/cotoroid-requirements.md`](https://github.com/newgamesforold/Siloxide/blob/main/docs/cotoroid-requirements.md#wish-list). It has 62 wishes, W1 to W62, with what is there today and when each is done. **None of them blocks the port.**

This table says where Cotoroid does it now, to read the *behaviour* from. Cotoroid is GPL: none of its code may be copied into Siloxide. Names ending in `.gd` are in `frontends/godot/scripts`, the others in `frontends/siloxide/src`. What is not in the table is not built in Cotoroid either.

| # | Wish | Where |
|---|---|---|
| W1 | A camera that stays out of walls | `area/orbit.rs` |
| W2 | Shaking by a curve | `screen_shake.gd` |
| W3 | What the middle of the screen means | `soft_target.gd` |
| W4 | Seeing through who is in the way | `pass_fade.gd` |
| W5 | The lamps that matter | `area/light.rs` |
| W6 | Rooms that hide each other | `room_culling.gd` |
| W7 | Light maps as old games meant them | `area/room.wgsl` |
| W8 | Light for characters from light maps | `lightmap_probes.gd` |
| W9 | Surfaces in one plane | `room_coplanar.gd` |
| W10 | How much of a lamp is seen | `lens_flares.gd` |
| W11 | Models by name, in the background | `area/models.rs`, `model_prefetch.gd` |
| W12 | A model as a whole | `area/actors.rs` |
| W13 | A model's walls | `area/actors.rs` |
| W14 | Another picture on one character | `armour_bodies.gd` |
| W15 | Names without regard to case | `area/actors.rs` |
| W16 | Feet that keep the step | `area/clips.rs` |
| W17 | Clips that an outside clock drives | `area/clips.rs` |
| W18 | Swinging meshes without bones | `dangly.gd` |
| W19 | Turning and leaning | `turn_step` and `tilt_blend` in `cotoroid-frontend` |
| W20 | Lips from shapes | `mouth_sync.gd` |
| W21 | Hands that meet | `stunt_reach.gd` |
| W22 | Bent pictures that keep glow and smoke | `status_look.gd` |
| W23 | More from emitters | `fx_particles.gd`, `fx_particles_chunks.gd` |
| W24 | Effects as one thing | `visual_fx.gd`, `combat_fx.gd`, `fx_redesign/` |
| W25 | Lights that belong to effects | `fx_particles.gd`, `fx_combat.gd` |
| W26 | Particles joined to a ribbon | `fx_ribbon.gd` |
| W27 | Dissolving | `corpse_fade.gd` |
| W28 | Grass on given ground | `grass.gd` |
| W29 | Tied to a place in the world | `hp_bars.gd`, `hover_name.gd`, `ui/hud.rs` |
| W30 | Long lists of the game's own rows | `inventory_panel.gd`, `store_panel.gd` |
| W31 | A model to turn | `inv_model_view.gd` |
| W32 | Boxes with cut corners in a theme | `ui/theme.rs` |
| W33 | In proportion to the window | `ui/mod.rs` |
| W34 | Pictures by name | `ui/icons.rs` |
| W35 | A wheel to choose from | `force_wheel.gd` |
| W36 | A map to look at | `area_map_view.gd`, `mini_map.gd` |
| W37 | Pages | `ui/mod.rs`, `pad_hub.gd` |
| W38 | Settings from a list | `settings_screen.gd`, `controls_page.gd` |
| W39 | A curtain | `start_veil.gd` |
| W42 | Icons from vector files | `ui_kit.gd` draws its own |
| W43 | Echo that glides | `room_reverb.gd` |
| W44 | Music that rests | `sound.rs` |
| W49 | Silence that is easy to find | `main.rs` |
| W51 | Which preset for which card | `gpu_preset.gd` |
| W55 | A measuring run | `frame_probe.gd` |
| W56 | A test for smoothness | `effect_rehearsal.gd` works against such frames |
| W57 | A stage to look at things | `effects_gallery` and `ui_gallery` in `frontends/godot/smoke` |
| W58 | An example with a core of its own | `ask` in `ui/mod.rs`, `play.rs` |
| W61 | Checks and releases | the merge gate leaves `frontends/siloxide` out |

**Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. **One real area with a real installation.** It answers more than anything else here, and may change what comes first below.
2. In Siloxide: W1, W5, W11 and W32, which replace code that the port has already. W12, W13, W16 and W33 go well with them.
3. W6, W8 and W18, with surfaces and emitters in Cotoroid. Then an area looks right. W52 can go on beside it.
4. Films, datapads, message boxes and tutorial windows, so that nothing of the story is missing.
5. W24, before the effects of fights and powers are ported on top of it. Then sounds, rings, the order queue, and W29 for health bars.
6. Title, character creation, settings and gamepad, with W31, W35, W37, W38 and W51. Then it can be packaged and tried by others.
7. Races and turrets.
