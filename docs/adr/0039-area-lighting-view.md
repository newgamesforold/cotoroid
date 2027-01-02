<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0039: The area's lighting in the module view

- **Title:** `ModuleView::lighting` (`AreaLightingView`): the ARE's ambient, sun and fog settings for the frontend, and protocol v23
- **Status:** Accepted (2026-10-27).
- **Date:** 2026-10-27
- **Protocol:** Bumps `PROTOCOL_VERSION` from 22 to **23** (reserved in row 48). No save-schema, content fingerprint or core hash change. Cotoroid saves of protocol 22 are refused as for every bump (ADR-0031).
- **Amends:** ADR-0010 (the module view gains a field, additive with `serde(default)`).
- **Builds on:** ADR-0004 section 17 (converter version 13: model light values, the model fog byte, self-illumination), ADR-0006 (no floats in the view).

## Context

The Godot frontend lit every module with one fixed directional light and a fixed grey ambient. The ARE of every area holds its lighting: `DynAmbientColor`, `SunAmbientColor`, `SunDiffuseColor`, `SunFogOn`, `SunFogNear`, `SunFogFar`, `SunFogColor`. `cotoroid-formats` already parsed them (`are.rs`), but nothing passed them on.

The direction is that the frontend should look better than the reference engines and use what Godot offers. So the core reports the content as it is, and the frontend owns every presentation choice.

## Decision

1. `ModuleView` gains `#[serde(default)] lighting: AreaLightingView`, filled once at load from the area's ARE (`cotoroid-core` `module.rs` `area_lighting_view`).
2. `AreaLightingView` holds:
   - `dynamic_ambient`, `sun_ambient`, `sun_diffuse` and `fog_color`, as `Option<u32>`: the raw GFF colour words, `0x00BBGGRR`, with red in the low byte. reone 9417f636 decodes them this way (`include/reone/resource/gff.h:219-225`), and so does KotOR.js 002dfe03 for the ambient (`src/module/Module.ts:438-451`).
   - `fog_on`: false when absent.
   - `fog_near_mm` and `fog_far_mm`: metres rounded to whole millimetres, 0 when absent or not finite. Integers keep the view `Eq` (ADR-0006).

   A field the ARE lacks stays `None`.
3. The gdext adapter decodes for GDScript: `CotoroidWorld.area_lighting()` returns colours and metres (`cotoroid-godot` `lighting.rs`). It applies no policy, such as a floor on dark ambients. `frontends/godot/scripts/area_lighting.gd` decides how to draw the area.
4. `sun_ambient` and `sun_diffuse` are carried for completeness. Neither reference engine reads them, and the first frontend does not use them either.

## Consequences

- The view stays read-once and unhashed: no simulation hash changes. A frontend that predates v23 ignores the field. A view serialised before v23 reads with default lighting: no colours and no fog.
- How the area looks is a frontend matter and may change without an ADR. It is judged in a game window.
- Tests:
  - `cotoroid-protocol` `tests::v2_types_json_round_trip`: the lighting round trip, and a view without the field reading with no lighting.
  - `cotoroid-core` `tests/module_synthetic.rs` `the_area_lighting_reaches_the_module_view`: the synthetic ARE now has lighting fields.
  - `cotoroid-godot` `lighting::tests`: colour byte order and metres.

## Alternatives considered

- **Decoding colours to floats in the core.** That would lose `Eq`, and it is the adapter's job.
- **A query instead of a view field.** The settings are static per area, and the view is already the place frontends read static area facts from (audio, cameras).

## Amendment 1: the default environment map (2026-10-27, protocol v24)

`AreaLightingView` gains `default_envmap: Option<String>`: the ARE's `DefaultEnvMap` as a lowercase resref, or `None` when the field is absent or empty. `CotoroidWorld.area_lighting()` returns it under the key `default_envmap`.

The surface materials use it in two places: as the fallback reflection for an environment-mapped material that names no map of its own, and as the Environment's sky for reflections. Neither reference engine reads the field (KotOR.js parses it, reone does not use it). Using it is a presentation choice of ours.

`AreaLightingView` is no longer `Copy`. `PROTOCOL_VERSION` goes from 23 to 24. Cotoroid saves of protocol 23 are refused, as with every bump.

Tests:
- `cotoroid-protocol` `tests::v2_types_json_round_trip`;
- `cotoroid-core` `module_synthetic::the_area_lighting_reaches_the_module_view` (the synthetic ARE names a mixed-case map, and it arrives lowercased).

## Amendment 2: the area's grass and wind (effects-gaps D1, 2026-11-09, protocol v39 unchanged)

`AreaLightingView` gains two additive fields, both `#[serde(default)]`:

- `wind_power: i32`, the ARE's `WindPower` (0 when absent or not an integer).
- `grass: Option<AreaGrassView>`, present when the ARE's `Grass_TexName` names a texture. `AreaGrassView` holds the texture resref (lowercase), `Grass_Density` (thousandths), `Grass_QuadSize` (millimetres), `Grass_Ambient`, `Grass_Diffuse` and `Grass_Emissive` (raw colour words), the four `Grass_Prob_*` weights in the order upper left, upper right, lower left, lower right (thousandths), and `materials`: the `surfacemat.2da` rows whose `Grass` cell is 1, ascending. The core reads that flag from the content, so the frontend never names a material.

`cotoroid-formats` `Are` gains `grass: Option<AreGrass>` and `wind_power`. Both are read leniently: a field of the wrong type counts as absent and adds an `UnexpectedFieldType` note, because grass is decoration and must not fail an area. The raw fields stay in `Are::fields` as before. `SurfaceTable::grass_materials()` returns the flagged rows.

The view stays read-once and unhashed: no simulation hash changes (`simulate --synthetic --ticks 1000 --seed 42` is unchanged), `PROTOCOL_VERSION` stays 39, and a view serialised before the amendment reads with no grass and no wind. What the frontend draws is a presentation matter (`scripts/grass.gd`). No behaviour description covers them yet, so the meaning of the fields is reone's (`game/object/area.cpp`, commit 9417f636) and provisional.

Tests:
- `cotoroid-formats` `tests/views.rs` `are_reads_the_grass_fields_and_the_wind`, `are_grass_of_the_wrong_type_is_a_note_not_an_error`; `surfacemat::tests::surface_table_reads_the_walk_column` (the grass column);
- `cotoroid-protocol` `tests::v2_types_json_round_trip` (the new fields round-trip);
- `cotoroid-core` `tests/module_synthetic.rs` `the_area_grass_and_wind_reach_the_module_view`.

## Amendment 3: the area's camera style (effects-gaps D10, 2026-11-09, protocol v39 unchanged)

`AreaLightingView` gains one additive field, `#[serde(default, skip_serializing_if = "Option::is_none")]`:

- `camera_style: Option<AreaCameraStyleView>`, present when the ARE's `CameraStyle` names a usable row of `camerastyle.2da`. `AreaCameraStyleView` holds `row`, `distance_mm` and `height_mm` (from `distance` and `height`, metres), and `pitch_millideg` and `view_angle_millideg` (from `pitch` and `viewangle`, degrees). A row that is out of range, a missing table or a cell that is not a finite non-negative number gives `None` and a note in the load report; it never fails the area.

The view is unhashed and not part of any simulation state; the core uses none of it. It sits here because this view is already where a frontend reads static area facts, and its additive fields are not written while unset, so a saved module from before the amendment re-encodes to the same bytes. `CotoroidWorld.area_camera_style()` hands it to Godot in metres and degrees; `scripts/camera_style.gd` turns it into the orbit camera's default framing (provisional).

Tests:
- `cotoroid-protocol` `tests::v2_types_json_round_trip` and `an_area_without_grass_or_wind_adds_nothing_to_a_save` (the field round-trips and is not written while unset);
- `cotoroid-core` `module::tests::camera_style_resolves_a_row_and_refuses_what_is_unusable`.

## Amendment 4: shadow casters and room loops stop at 35 units (2026-12-18)

- **Status:** Accepted. KotOR I (a behaviour description, medium). Presentation only. Cotoroid's modern lighting is kept otherwise.
- **Shadows.** Only the visible actors within 35 units of the camera cast a shadow: the contact blobs and the real shadow's casters (`fx_shadow.gd` `CASTER_UNITS`, was 40 for blobs and no limit for the real shadow's choice).
- **Room loops.** A room's `animloop*` players stand still while the camera is more than 35 units from the room's box (`room_loops.gd` `hold`, `CULL_UNITS`); they go on from where they stopped. Script loops are not culled.
- **Attenuation.** `r_eff = max(R, 0.1)` is already in `fitted_energy` and `research_attenuation`.
- **Not adopted.** The original queues `animloop1..3` in succession; we play every loop side by side (room models have at most three).

## Amendment 5: suns light the rooms that have no lightmap (2026-12-23)

- **Status:** Accepted. KotOR I (the light maths is a behaviour description, provisional; the colour is measured against the original). Presentation only.
- **Context.** Most outdoor ground has a lightmap. The Dune Sea's has none: lamps in the area's sky model light it, hundreds of metres off with a radius of kilometres, marked as lighting the rooms as well as moving things (`dynamic_type` 1). The curve of our other model lamps falls with the distance itself, so nothing of them arrived, and the sand was lit by the actors' neutral fill light and the ambient.
- **Suns.** When the rooms of an area are placed, a lamp of a model with no lightmap that has a radius of at least 1,000 m, `dynamic_type` 1, a colour and no ambient-only flag is a sun (`area_lighting.gd` `settle_sunlit_rooms`, `is_sun`). It gets no decay and the energy the original's falloff has at the middle of the rooms, casts no Godot shadow, and is lit in every mode and outside the light budget.
- **The ground.** Room meshes with neither a lightmap nor self-illumination are lit by the suns in place of the actors' fill light. They keep the area's ambient, which the original does not give them, so that a side turned from the suns is not black.
- **Unchanged.** Lightmapped meshes, and far lamps that light moving things only (`dynamic_type` 2), which most outdoor areas have.

Tests: `frontends/godot/smoke/area_lighting.gd` `_run_suns`.

## Amendment 6: the real shadow comes from the area's own light (2026-12-23)

- **Status:** Accepted. Both games. Presentation only.
- **Level.** The actors' real shadow is drawn from the effects level Full, the default, up (`fx_shadow.gd` `REAL_TIER`); it was Ultra only. At 1080p it takes about 0.15 ms of GPU a frame on a fast card and 4 to 5 ms on an integrated one, so Fast and below keep the contact shadow alone.
- **Direction.** The real shadow fell along the actors' fill light, one fixed direction in every area. A room model's light nodes carry a flag for casting shadows, and an outdoor area's sun is such a light, far away with a range over the whole area. The shadow now comes from the nearest flagged light whose range reaches the actor nearest the camera (`area_lighting.gd` `shadow_lamp`), the choice reone makes from the camera (`scene/graph.cpp` `updateShadowLight`, commit 9417f636; studied, not ported). Another light takes over once it is a fifth nearer, and the shadow fades out before it comes back from the new one. Where no flagged light reaches, the fill light's direction stays. A sun of amendment 5 casts no Godot shadow of its own and still gives this one its direction.
- **One direction for all.** The shadow is a directional light's, so every actor's falls the same way, also under a near lamp. The light never stands lower than 25 degrees.
- **Sharpness.** The shadow map has two splits and no bias: what casts into it never shows it, so nothing can shadow itself, and a bias took the shadow off the feet. Surfaces turned away from the light take none.
- **Contact blob.** Beside a real shadow it is smaller and fainter.
- **Which light the original picks is unknown;** the knowledge base says only that the main shadow's lights are chosen separately from those that light creatures.

## Amendment 7: the far lamps of the sky light the characters (2026-12-23)

- **Status:** Accepted. Both games (the falloff is a behaviour description of KotOR I, provisional; the brightness is matched to the original in KotOR I). Presentation only.
- **Context.** Many outdoor areas hold their sun as a lamp of the sky model that lights moving things only (`dynamic_type` 2), hundreds of metres off. As with the suns of amendment 5, the curve of our other model lamps left less than a hundredth of it, so characters, objects and doors outdoors were lit by the ambient and the neutral fill light from one fixed direction.
- **Far lamps.** When the rooms of an area are placed, a lamp of a room model with no lightmap that has a radius of at least 100 m, `dynamic_type` 2 and a colour is a far lamp (`area_lighting.gd` `settle_far_lamps`, `is_far_lamp`). It gets the original's falloff: constant where the middle of the rooms is within a tenth of its radius, else the fitted curve of the actors' lamps. It lights the actors' layer only, at every modern effects level and outside the light budget, casts no Godot shadow and still gives the actors' real shadow its direction (amendment 6). The multiplier stops at 3, as for the actors' other lamps.
- **Ambient-only far lamps** add colour x multiplier x falloff to the area's ambient, under the same floor.
- **The fill light** stands in for an area's main light, so it gives way by as much light as arrives from the suns and far lamps, down to a quarter. It comes back where the room that holds them is hidden.
- **Unchanged.** Lightmapped surfaces, areas with no far lamp, and classic lighting, apart from the ambient.

Tests: `frontends/godot/smoke/area_lighting.gd` `_run_far_lamps`.

## Amendment 8: baked light as the original combines it, the sun of an area file, grass (2026-12-24)

- **Status:** Accepted. Both games; the sun and the look of grass on KotOR II. Presentation only. Measured against pictures of the original from the same places.
- **Context.** Dark rooms were far too dark, with shadows at half the original's brightness in classic lighting and near black in modern. Outdoor areas and the warship of KotOR II lacked a light altogether, and grass glowed.
- **The product.** The original multiplies the stored values of texture and lightmap. We multiplied linear light. The two agree in the light, but near black the sRGB curve is a straight line and the linear product is several times darker. Every surface that draws a lightmap now multiplies the stored values (`shaders/lightmap_light.gdshaderinc` `baked_light`). Classic lighting then shows a room as the original does, to about 2 levels of 255.
- **The modern curve.** The contrast adjustment (1.06) subtracted from dark tones and is gone. The AgX curve has a contrast of 1.1 (1.25 before) and the lightmap gain is 1.1 (1.35 before), so that a dark surface is as bright as in classic lighting and a light one a little brighter. One function sets the curve for the world, the inventory's figure and the title (`area_lighting.gd` `set_tone`).
- **The sun of an area file.** `SunAmbientColor` and `SunDiffuseColor` light the lightmapped surfaces on top of the lightmap: stored lightmap + sun ambient + sun diffuse x max(0, n.d), at most 1, times the texture. Fourteen areas of KotOR II set them (Telos' surface, Dxun, parts of Dantooine, Nar Shaddaa's race track, the Ravager, Malachor), and no playable area of KotOR I does. The file has no direction. `AREA_SUN_DIRECTION` is fitted from what floors, walls and ceilings take in the original's pictures (provisional, to about 15 degrees).
- **Grass** takes the light of the floor under it (the lightmap at the tuft's foot, read once a square metre, and the area's sun), like the floor itself and as reone does. It was lit as a character is, by the ambient and the fill light, and tinted with `Grass_Ambient` and `Grass_Diffuse` up to 1.6 times. The original shows no such tint, so the ambient and diffuse grass colours of the area file are not used (amendment 11: KotOR II uses the third one, `Grass_Emissive`). A chunk of grass shows once its light is read, the nearest first, within 4 ms a frame.
- **Not settled.** The fog is still mixed in linear light. Whether the area file's sun also lights characters is unknown; they keep the light of amendment 7.

Tests: `frontends/godot/smoke/baked_light_look.gd` (pictures, needs a window), `smoke/grass.gd` `_light_checks`, `smoke/area_lighting.gd`.

## Amendment 9: indoor shadows come from overhead and only ease (2026-12-24)

- **Status:** Accepted. Both games. Presentation only. Replaces the direction and the fade of amendment 6 among lamps; its level, sharpness, contact blob and the way a sun aims the shadow stay.
- **Context.** Indoors the nearest flagged lamp changed every 1.2 to 3.2 seconds at a run in six of the eight interiors measured. At each change the shadow faded out and came back at another angle, often more than 90 degrees round. Averaging the directions of the lamps does not help: where two cancel out, the average flips too.
- **Among lamps** (`fx_shadow.gd` `lean_among`) the light is overhead, and each flagged lamp in reach leans the shadow away from itself by its share of the light at the actor, which goes to nothing at the lamp's radius. Lamps on opposite sides shorten the shadow and do not turn it. The light never stands lower than 60 degrees, so a body casts about 1 m at most. The shadow is fainter there (0.6, from a sun 0.8).
- **Easing.** Direction and darkness ease to their goal with a time constant of one second, and the shadow never fades out to change its light. A long frame counts as 0.05 s, so that loading does not make it jump. After a cut in a scene (its camera moves 1.5 m or more in a frame), and in a new area, they are there at once. The player's own camera never counts as cutting: a wall can push it that far.
- **A sun wins under open sky.** Where a flagged lamp with a radius of 100 m or more reaches the actor, the shadow falls from it, whatever lamp is nearer. Under a roof (a room's surface within 25 m overhead, `under_roof`) the lamps decide: the sky lamp of an area with both streets and houses reaches into the houses too. In areas with both, such as the streets of Taris and Manaan, a lamp nearby took the shadow from the sun at about half the places. In recordings of KotOR I every shadow on a Taris street falls the same way.
- **One actor in focus.** The shadow is aimed for the character the player controls, so turning the camera round the party no longer moves the shadows. While a scene holds the camera it is aimed for the actor nearest to it, until another is at half the distance.
- **No light in reach.** In an area with flagged lamps the shadow then lies under the feet. The fill light gives the direction only in an area that has none.
- **Against the original.** Its quality table allows more than one shadow light at once only at the best quality, and in a recording of an interior of KotOR I the shadows are short, faint and close to the feet. How it goes from one lamp to the next is unknown, so all of this is provisional.

Tests: `frontends/godot/smoke/fx_atmosphere.gd` `_check_shadow_direction`, `_check_lean`, `_check_focus`; `smoke/area_lighting.gd` `_check_sun_stops_at_a_roof`.

## Amendment 10: the play camera's angle of view and limits (2026-12-29)

- **Status:** Accepted. Both games, both frontends. Presentation only: `AreaCameraStyleView` is unchanged, and its `view_angle_millideg` and `pitch_millideg` are now used.
- **Context.** Amendment 3 took distance and height from the area's row of `camerastyle.2da` and kept the frontend's own field of view, 75 degrees against the table's 55. The camera stood where the row says, but things in the middle of the picture were a third smaller, as if it stood half as far away again. The wheel went out to 80 m and the tilt almost straight down, which indoors took the camera into the ceiling.
- **Angle of view.** While the player has the camera its vertical field of view is the row's view angle. An area without a usable one (none, or outside 20 to 120 degrees) gets 55, the table's usual value. That the table means the vertical angle is provisional. Conversations and minigames keep their own.
- **Zoom.** The wheel goes out to 1.25 times the row's distance and in to 2 m, or to the row's distance where that is less.
- **Tilt.** The player looks down to 20 degrees below the row's `pitch` (83 in the default row, where 90 is level, so 27 degrees below level), which is how the original limits free look. The 20 degrees are the look-down limit of the default row and serve all rows: the table's own column is not in the view. An area whose usual view is lower keeps that as its limit. The limits upward are unchanged.
- **Aiming down.** In Mouse look and with a gamepad the middle of the picture points at things, and a mine or a force field at the leader's feet is below that limit. There the player may go on looking down, as before, and the camera comes nearer in place of going higher: it is never further above its target than at the limit.
- **Ceilings.** Measured over the places of characters and objects in eight areas of KotOR I, the camera at its lowest tilt clears the ceiling at 79% of the roofed places from the usual distance (2.7 m up) and at 66% when zoomed out as far as it goes (3.1 m up). At the usual tilt it is 92%. Elsewhere the ceiling still pulls the camera in.
- **Where.** `frontends/godot/scripts/camera_style.gd` and `frontends/siloxide/src/area/orbit.rs`, with the same numbers.

Tests: `cotoroid-godot` `godot_headless_module_orbit_camera_takes_the_area_camera_style`; `cotoroid-siloxide` `area::orbit::tests`, `tests/screens.rs`.

## Amendment 11: the colour of KotOR II's grass, buildings only the sky lists, bent air (2027-01-02)

- **Status:** Accepted. Both frontends. Presentation only; the shape of the area view is unchanged.
- **Grass.** In KotOR II a tuft is its picture times the area's `Grass_Emissive`, both as stored in the file, and no light falls on it. This replaces amendment 8 for that game: lit by the floor, grass was far too bright on Dxun and Onderon. Pictures of the original from five areas match it, and light times that colour is too dark. KotOR I has no such property, so its grass keeps the light of the floor. The difference is the trait `grass_has_own_colour` ([specs/games.md](../../specs/games.md)); the core passes `AreaGrassView::emissive` only where it is set, else 0. A frontend treats 0 as "no colour of its own".
- **Buildings only the sky lists.** A room is drawn while someone stands in a room whose VIS block lists it. Two rooms of the rebuilt enclave on Dantooine are listed by the sky's room alone, where nobody can stand, so they were never drawn. Now a room that has no floor, and that only rooms without a floor list, is drawn together with the rooms that list it (`cotoroid-frontend` `room_vis.rs`). A room has a floor if one can stand on some face of its walkmesh. Of the 194 areas of both games this changes that one.
- **Bent air.** Emitters with the blend mode `Punch-Through` are not drawn. Where their dots are, the picture behind them is moved: along the slope of the sheet's alpha, by up to 0.15 m at the emitter's distance. Godot's picture of the screen holds solid things only, so these emitters come first among the transparent things there: shadows, smoke and water are drawn over the bent air and do not bend. In Siloxide they bend with the rest.

Tests: `cotoroid-core` `tests/module_synthetic.rs` `the_grass_of_a_kotor_two_area_has_the_colour_its_file_gives`, `a_room_has_a_floor_if_one_can_stand_on_some_face_of_it`; `cotoroid-frontend` `room_vis::tests::a_building_that_only_the_sky_lists_is_drawn_with_the_sky`; `frontends/godot/smoke/grass.gd`, `smoke/emitter_sprites.gd`, `smoke/fx_particles.gd`.
