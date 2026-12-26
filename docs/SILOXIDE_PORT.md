<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid on Siloxide: state, and work for the engine

The second frontend is in [`frontends/siloxide`](../frontends/siloxide/README.md); [ADR-0070](adr/0070-frontend-crate-and-siloxide.md) says why and how. This page has two lists:

1. [What is ported and what is not](#1-state-of-the-port).
2. [What Siloxide still lacks for it](#2-work-for-siloxide), and what would be better placed there.

As of 26 December 2026, against Siloxide `b6ac860` (its `main` after v0.2.1). It is played and tested with synthetic modules only. **No real area has been shown with it yet**, so everything about real models, sounds and frame times is open.

## In short

- The game can be played from the title to the credits: setup, character creation, areas, conversations, films, fights with their effects, all screens, races and turrets, saves, settings and gamepad.
- **Nothing in the engine stops the port.** The first list of 62 wishes is built, and the port uses it. 33 new points came up on the way, eight of them worth doing first, and six things that Cotoroid has built would be better placed in the engine.
- What is left in Cotoroid is mostly detail in the looks, and the updater. The largest unknown is how it does with a real installation on a real graphics card.

## 1. State of the port

"Yes" means it is there and works with synthetic content. The scripts are those of `frontends/godot/scripts`.

### The area

| Part | Godot | Siloxide | Still to do, or different |
|---|---|---|---|
| Rooms with light maps, hidden when they are not seen | `module.gd`, `cache_textures.gd`, `room_culling.gd`, `room_coplanar.gd` | yes | |
| Lamps, shadows, fog, sky, the light levels | `area_lighting.gd` | yes | no reflections captured in each room, no clouds and stars; a lamp is not pushed out of a body |
| Shiny, bumpy, moving and water surfaces | `surface_materials.gd` | yes | no `distort` of textures, no pass that shows only the front of holograms |
| Emitters | `emitters.gd`, `fx_particles*.gd` | yes | smoke without volume; a particle's size that a clip changes stays as it is |
| Characters: body, head, mask, what they hold, clothes | `creature_model.gd`, `gear.gd`, `armour_bodies.gd` | yes | head gear and the faces of the dark side have no test |
| Clips, loops of rooms, poses that slide into each other | `module.gd`, `clip_share.gd`, `room_loops.gd`, `pose_slide.gd` | yes | |
| Light on characters from the room | `lightmap_probes.gd` | yes | |
| Hair, cloth, straps; grass; lens flares | `dangly.gd`, `grass.gd`, `lens_flares.gd` | yes | cloth does not flutter |
| Cameras of the player and of scenes, shaking, mouse look | `camera_style.gd`, `content_camera.gd`, `screen_shake.gd`, `control_style.gd` | yes | a locked target stays locked when the camera turns away |
| Actors of staged scenes, hands that meet, heads that turn, lips | `stunt_reach.gd`, `arm_reach.gd`, `head_turn.gd`, `mouth_sync.gd` | yes | clips of scenes that the cache lacks are converted while the module begins, which can halt it |
| Picking, with the glow around what is meant; marks of mines | `pick_halo.gd`, `trap_markers.gd` | yes | |
| The dead, and those one walks through | `corpse_fade.gd`, `pass_fade.gd` | yes | walking through someone has no test |
| Blades, shots, blows, Force powers, explosions, shields, conditions | `combat_fx.gd`, `visual_fx.gd`, `status_look*.gd`, `fx_*.gd`, `fx_redesign/` | yes | marks lie flat on uneven ground; force fields do not ripple when they are hit; "ultra" looks like "full"; at the lowest level blows and shots keep a simple form of the new look, not the original's |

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
| First setup, character creation, mods, patches, reports | `first_run.gd`, `character_creation.gd`, `mods_page.gd`, `patch_page.gd`, `report_page.gd` | yes | applying a patch from its page has no test; the picture of a report shows the world without the interface; started with `--config`, the page for the game's files says that no game is set up, because the shared setup does not know of that file |
| Saves: pictures, deleting, automatic ones, bringing them forward, those of the original | `save_load.gd`, `save_forward.gd`, `autosave.gd`, … | yes | not tried with real saves |
| Settings, keys, gamepad with wheel and hub | `settings*.gd`, `controls_page.gd`, `gamepad.gd`, `pad_*.gd`, `force_wheel.gd` | yes | one key for each action, not two; no switch back to the original's effects |
| Updates | `updater.gd` | no | releases hold only the Godot frontend, and the program has no HTTP client |

### Not yet tried

- **A real installation**, with either game. Conversions, original saves, menu scenes and films come from it.
- **A window on a real graphics card**, a captured mouse, a gamepad, and the sound by ear. The tests draw without a window, with Mesa's software driver.
- **Windows.**

## 2. Work for Siloxide

The [first list](https://github.com/newgamesforold/Siloxide/blob/main/docs/cotoroid-requirements.md#wish-list), W1 to W62, is built, apart from the two that wait for hardware (W52, W53). The port uses it wherever it fits. The points below are new, or say where a built one falls short. **None of them blocks the port**: Cotoroid has a way around each, named in the last column.

Cotoroid is GPL: none of its code may be copied into Siloxide. The last column is there to read the *behaviour* from. Its files are in `frontends/siloxide/src`.

**First** marks what is worth doing first, because it removes the most code, a halt in the picture, or a trap that every game falls into. **Src** marks what was checked in the engine's source at `b6ac860`; the others were met while porting and may have an answer that was overlooked.

### First

| # | What | Why first |
|---|---|---|
| E1 | Models with the game's own materials | Cotoroid keeps a store of models of its own because of it |
| E2 | The same shader is compiled once | every new material of a known shader halts the picture |
| E3 | Values for each effect: beams, trails, particles | colours and fading need a material each |
| E4 | Light from a room, mixed by the game | characters cannot use `LitByRoom3d` |
| E12 | Popups that keep the focus and can fill the window | films, credits and questions all work around it |
| E13 | Actions that know that someone types | a letter in a search field opens a page |
| E14 | Names of styles apart from kinds of widgets | one style name changed every row in the game |
| E19 | Keys: a second binding, conflicts, triggers in chords | the page for the keys is less than the Godot one |

### Drawing

| # | What is missing | Src | A way to do it | Where Cotoroid does it now |
|---|---|---|---|---|
| E1 | **Models with the game's own materials.** `Models` makes only standard ones, and the closure of `ModelFile::upload` learns nothing of the node, the mesh or the tree. There is no handle that keeps materials and copies as long as they are used, as `SharedPicture` does, and a `Material` cannot be asked for its values. | part | a hook of `Models` that is given node, mesh and extras; `SharedMaterial` | `area/models.rs`, `area/materials.rs` |
| E2 | **The same shader is compiled once.** Each `SurfaceShader` is a new one, even from the same source, name and switches. | yes | find a known one by source and switches | `fx/kit.rs` |
| E3 | **Values for each effect.** `Particles3d`, `Beam3d` and `Trail3d` have no `set_value` as `Mesh3d` has, and particles have no scale that a clip can change. | yes | `set_value` on all three, a `scale` | `fx/strands.rs`, `area/sprites.rs` |
| E4 | **Light from a room, mixed by the game.** `LitByRoom3d` has only a mask, an energy and a distance. | yes | the game's own ambient, a least value, further lamps, and a colour where nothing is hit; a function that gets what the rays found | `area/room_light.rs` |
| E5 | **Particles sort from where they are.** With `sort_by_origin` they all count as being in the middle of the world. | yes | the place of the node | none |
| E6 | **Sun and light maps.** `light_map_numbers` has no part for a sun, shadows on baked light only take an amount away, and a sun cannot be weaker for one character. | part | a sun's share in the light map's formula, shadows as a share, a strength for each instance | `area/surface.wgsl`, `area/suns.rs` |
| E7 | **Marks on the ground with a shader.** A `Decal` has pictures only. | yes | a decal with a material | flat meshes in `fx/scene.rs` |
| E8 | **`Walls3d` for some meshes.** It takes every stiff one. | yes | a filter by node | `area/rooms.rs` |
| E9 | **`Light3d` beside its node.** | yes | an offset | a node more for each lamp |
| E10 | **Grass with a colour and a picture for each tuft.** | yes | values for each tuft | `area/grass.rs` |
| E11 | **Small helpers:** a normal map from a height map, pictures of noise, brackets in shader conditions, picking things that have no mesh, the bounds of a model's parts. | part | | `area/relief.rs`, `area/halo.rs` |

### Interface

| # | What is missing | Src | A way to do it | Where Cotoroid does it now |
|---|---|---|---|---|
| E12 | **Popups that keep the focus and can fill the window.** `grab_focus` on something behind a modal popup takes the keyboard from it, `PopupAt` has no whole window, and nothing tells that any key was pressed. | yes | refuse it or keep it for later, `PopupAt::Full`, a signal for any key | `story/film.rs`, `story/ending.rs` |
| E13 | **Actions that know that someone types.** An action counts as pressed although a text field has taken the key. | yes | `Input::is_typing`, or no actions from typed keys | `ui/mod.rs` |
| E14 | **Names of styles apart from kinds of widgets.** A style with the name "Row" is worn by every `row()`. | yes | two sets of names, or a warning | the style has another name |
| E15 | **Colours of text.** `Label::tint` only multiplies, colours cannot be mixed, and text in a button does not follow the button's state. | part | a colour for a label, `Color::lerp`, colours by state | `ui/theme.rs` |
| E16 | **Pictures by name everywhere.** Not in the wheel, in menus, on a map, or in a material. Whether a name has failed can only be learnt with `&mut`. | yes | take a name wherever an image is taken, `Pictures::state(&self, name)` | `ui/icons.rs`, `menu/pad/wheel.rs` |
| E17 | **`model_view` with margins,** that fits again when parts arrive later, and with several objects. | part | margins, fitting by itself, places | `ui/figure.rs`, `ui/galaxy/globe.rs` |
| E18 | **Pages of settings with headings** and settings from several groups. | yes | `Setting::heading`, a page of several sections | `menu/settings_page.rs` |
| E19 | **Keys:** a second binding for each action, clearing one, an answer to conflicts, and a gamepad's triggers as part of a chord. | part | slots for each action; a trigger as a modifier | `settings/keys.rs`, `menu/pad.rs` |
| E20 | **Maps:** marks of other shapes, and a zoom that is limited by the size of the whole. | yes | a shape from points, a limit as a share | dots |
| E21 | **Small ones:** a hint when `place` is used in a container, where it does nothing; text in tooltips that is as wide as it needs up to a limit; an event when something dragged leaves a target; built tooltips in menus; `tree.setting` for a name that may not exist. | part | | |

### Characters and cameras

| # | What is missing | Src | A way to do it | Where Cotoroid does it now |
|---|---|---|---|---|
| E22 | **`StandIn` for some hands.** `meets` is for all at once. | yes | a weight for each hand, or its goal to read | `people/scenes.rs` |
| E23 | **`Reach` that lets go of what is far away.** | yes | a distance, with a fade | `people/scenes.rs` |
| E24 | **`Gaze` with limits of its own to the side and up,** from the body and not from the clip's pose, and a fastest turn. | yes | | `people/heads.rs` |
| E25 | **Clips:** moments from a glTF file's extras; shapes that leave alone what they do not name; a layer with a clock of its own. | yes | the name of the extras' key; `Layer::set_own_clock` | `area/tracks.rs`, `people/lips.rs` |
| E26 | **`Chase` and `Turret`** that can be raised along the world's up, and take a small movement of the game's on top. | yes | a lift, and a closure | `minigame/mod.rs`, with `Shot::own` |

### Sound

| # | What is missing | Src | A way to do it | Where Cotoroid does it now |
|---|---|---|---|---|
| E27 | **Loudness that is full up to a distance and then falls evenly to an end.** | yes | `Attenuation::Linear { full, end }` | `sound/voices.rs` |
| E28 | **`InterfaceSounds`:** a shortest time between two of the same, and no warning at each use of a name that has none. | yes | | `sound/interface.rs` |

### The program and its tests

| # | What is missing | Src | A way to do it | Where Cotoroid does it now |
|---|---|---|---|---|
| E29 | **A picture of the window or of one screen,** for saves and reports. | | `tree.capture(node)` | `saving/`, `menu/report.rs` |
| E30 | **Choosing files:** several at once, and with a gamepad. | yes | `pick_files`, a chooser within the program | one at a time |
| E31 | **What computer it is:** system and processor, for reports. | | `System::info` | left out |
| E32 | **An HTTP client,** if other games want updates too. | | a module of its own that can be left out | left out |
| E33 | **`Robot`:** let time pass without drawing, a real mouse's counts while it is captured, and the window's size and the input between frames. | part | `robot.run_unseen`, `Headless::mouse_moved`, `robot.size` | the tests draw every frame, which makes them slow |

### Better placed in the engine

Built in Cotoroid, but nothing about it is KotOR's. Each would have to be written new.

| What | In Cotoroid |
|---|---|
| The glow around a thing that is meant, also through walls | `area/halo.rs` |
| Lens flares for lamps | `area/flares.rs` |
| Flat meshes that lie on each other, found and raised by themselves | `area/coplanar.rs` |
| Lightning: a jagged beam that keeps changing its way | `fx/strands.rs` |
| Lips from a timed list of shapes, with rests | `people/lips.rs` |
| Hands that meet between several who play a scene | `people/scenes.rs` |

**Stays in Cotoroid:** everything that reads KotOR's files or follows its rules, the looks of its effects, the cameras its conversations ask for, setup, mods and saves.

## Suggested order

1. **One real area with a real installation, on a real graphics card.** It answers more than anything else here, and may change what comes first below.
2. In Siloxide: E1 to E4 and E12 to E14, then E19.
3. What the real area shows to be missing, in Cotoroid.
4. The rest of the list, as other games need it too.
5. Packaging, then the updater, so that others can try it.
