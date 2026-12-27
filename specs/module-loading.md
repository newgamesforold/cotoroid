# Module loading (module -> area -> rooms -> walkmesh; GIT objects)

Implementation: `crates/cotoroid-core/src/module.rs` (loader), `walkmesh.rs` (area walkmesh), `angle.rs` (facings); typed GFF views in `crates/cotoroid-formats/src/{ifo,are,git,blueprint,gffview}.rs`; surface materials in `crates/cotoroid-formats/src/surfacemat.rs`. Decisions that are shared contracts are in ADR-0010. Synthetic fixture: `crates/cotoroid-core/src/synthetic.rs`. CLI: `cotoroid-cli module load|path|far|run` (`run` also takes `--steer TICK:FACING:GAIT`; movement is in `specs/movement.md`).

## References

Read-only clones under `<lab>/tools/`, commits as recorded in `docs/UPSTREAM.md`:

| Project | Commit | Files read |
|---|---|---|
| reone (GPL-3.0) | `9417f636` | `include/reone/resource/parser/gff/git.h` (GIT labels and types), `src/libs/game/object/module.cpp` L62-71 (IFO entry), `area.cpp` (rooms, party at entry), `creature.cpp` L159-168 (position, `XOrientation`/`YOrientation` -> yaw), `door.cpp` L106 and `placeable.cpp` L84 (`Bearing` -> yaw), `waypoint.cpp` L61-62, `trigger.cpp` L51-73 (geometry under a node translated by the position), `encounter.cpp` L39-75 (geometry and spawn points as stored) |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/module/Module.ts` L273-278 (IFO entry fields), `ModuleArea.ts` L1254-1271 (layout rooms, room order = walkmesh transition index), `ModuleRoom.ts` L347-371 (one WOK per room, `z += 0.001` only), `ModuleTrigger.ts` L134-160 and L544-551, `ModuleEncounter.ts` L237-300, `ModuleCreature.ts` L2047-2051, `ModuleDoor.ts` L1159-1160, `ModulePlaceable.ts` L287-289 and L869-870 |
| xoreos (GPL-3.0) | `6774724d` | `src/engines/kotorbase/path/pathfinding.cpp` L50 (WOK added with an identity transform), `area.cpp` L424-427 (rooms in layout order) |

No code was ported; the references were read for labels, frames and conventions.

## The chain

1. **Module.** The caller makes the module current in the resource stack (ADR-0007 layer 2: `modules/<m>.mod`, else `<m>_s.rim` + `<m>.rim`). The module's `module.ifo` (always that name) gives `Mod_Entry_Area`, `Mod_Entry_X/Y/Z`, `Mod_Entry_Dir_X/Y` and `Mod_Area_list[].Area_Name` (reone `module.cpp` L62-71; KotOR.js `Module.ts` L273-278). The entry area is loaded (an empty entry area falls back to the first listed area; one with no ARE in the stack falls back to the first listed area that has one, noted; an entry area missing from the list is noted). KotOR I modules list one area each.
2. **Area.** `<area>.are` (tag, name; ambient and fog colours kept raw), `<area>.lyt` (rooms in layout order), `<area>.git` (placed objects). The area resref is usually not the module name.
3. **Rooms.** Each LYT room names a room model and its position. The layout index is the room index used by WOK edge transitions (KotOR.js `ModuleArea.ts` L1260; `specs/formats/lyt-vis.md`). `****` rooms are placeholders: counted, no walkmesh.
4. **Walkmeshes.** One `<room>.wok` per room (KotOR.js `ModuleRoom.ts` L347-371). **WOK vertices are already in area space** and are used without a transform (xoreos `pathfinding.cpp` L50; KotOR.js lifts by 1 mm only). Evidence on KotOR I installs: for every room of the first module with faces (in both profiles) the room's LYT position lies inside its WOK's bounding box and the origin inside none, and the room model placed at its LYT offset contains its WOK to within 1 mm (mesh bounding boxes of the model's nodes plus node translations plus the LYT offset, against the WOK's vertex box). Room **models** are therefore placed at their LYT offset; room **walkmeshes** are not moved.
5. **Surface materials.** `surfacemat.2da`, column `Walk` (`specs/formats/walkmesh.md`), through the stack (a K1CP Override copy wins).

The core then builds one area walkmesh (ADR-0010 section 1.4) and one entity per GIT object.

## GIT object kinds and placement

Lists are read in this fixed kind order, which is also the entity order after the player (ADR-0010):

| Kind | GIT list | Position fields | Orientation | Template (type) | Model |
|---|---|---|---|---|---|
| creature | `Creature List` | `XPosition`, `YPosition`, `ZPosition` | direction `XOrientation`, `YOrientation` | `TemplateResRef` (UTC) | `Appearance_Type` -> `appearance.2da`: `modela` if `modeltype` is `B`, else `race`; the other column as fallback; split bodies also get a head model (see "Creature head models") |
| door | `Door List` | `X`, `Y`, `Z` | `Bearing` (radians) | `TemplateResRef` (UTD) | `GenericType` -> `genericdoors.2da` `modelname` |
| placeable | `Placeable List` | `X`, `Y`, `Z` | `Bearing` | `TemplateResRef` (UTP) | `Appearance` -> `placeables.2da` `modelname` |
| waypoint | `WaypointList` | `XPosition`... | direction | `TemplateResRef` (UTW) | none |
| trigger | `TriggerList` | `XPosition`... | (zero vector in content; not used) | `TemplateResRef` (UTT) | none; polygon `Geometry` `PointX/Y/Z` **relative to the position** (reone `trigger.cpp` translates the node) |
| sound | `SoundList` | `XPosition`... | none | `TemplateResRef` (UTS) | none |
| encounter | `Encounter List` | `XPosition`... | none | `TemplateResRef` (UTE) | none; polygon `Geometry` `X/Y/Z` **relative to the position**, as a trigger's (ADR-0053 amendment 2; reone `encounter.cpp` reads it as a world position, which no shipped module or save supports), spawn points `SpawnPointList` |
| store | `StoreList` | `XPosition`... | direction | `ResRef` (UTM) | none |
| camera | `CameraList` | `Position` (vector) | `Orientation` quaternion (not interpreted) | none | none |

- Positions are quantised with `quantise_mm` (ADR-0006). A placed **creature** is then stood on the floor: its height is replaced by the walkmesh height under it (the walkable face nearest its GIT height, `AreaWalkmesh::snap`), as a script-created creature already was (`spawn.rs`); off the walkable mesh it keeps the GIT height. Some GIT creatures are stored up to 3.1 m above the floor (K1CP: creatures in about half of the modules, most by a few centimetres; a few moved by more than 0.9 m, and every large move checked was downward), and one that never moved stood in the air. Doors, placeables and markers keep their GIT height. The load report counts them (`creatures_grounded`, `creatures_grounded_max_mm`). Facings follow ADR-0010 section 2: a direction vector `(x, y)` gives `angle(x, y) - quarter turn` (reone `creature.cpp` L164-166 uses `-atan2(x, y)`, the same angle), a `Bearing` b gives `b / 2pi` turns (reone `door.cpp` L106, `placeable.cpp` L84). Waypoint and store direction vectors are read like a creature's.
- The tag is the GIT entry's `Tag` when present, else the template's `Tag`, with two exceptions measured in original saves: a **trigger** goes by its template's tag in both games, and a **door** of KotOR I too (a door of KotOR II by its GIT entry's). Measured by matching the objects of saved modules to the area file by position wherever the two tags differ: every trigger goes by the template in both games; every door goes by the template in KotOR I and by the GIT entry in KotOR II (doors whose saved tag is neither, from other mod content, left out). Placeables and creatures have no tag of their own in a GIT.
- A model is kept only when an MDL of that name exists in the stack; a missing template, an unreadable one or an absent model gives `model: None` and is counted. The 2DA columns mirror those `cotoroid-assets` uses to select a module's models (ADR-0004 section 11), so every resolved model is in the asset cache of `assets build --module`.
- The player is a plain entity at the IFO entry point (height snapped to the walkmesh when the point is on a walkable face), facing the entry direction, with the provisional speed of ADR-0010. Its control state is a party of one: leader and only member, play context `World`, no locks (`load_module` installs it; ADR-0014, `specs/scheduler.md` section 7a). Its run and walk speeds are provisional (75 and 30 mm per tick, `specs/movement.md` section 3).
- Trigger and encounter polygons whose width is below twice the run step (150 mm) are counted at load (`LoadReport::thin_polygons`, printed as `thin polygons: N`; polygons of width 0 apart, `degenerate_polygons`), because the trigger phase tests containment once per tick and a thinner polygon could be crossed between two tests (`specs/movement.md` section 8).

## Creature head models

In KotOR I a creature of a split ("B") appearance is drawn as two models: a body model and a head model that the engine attaches at the body's `headhook` node. A creature that is rendered without the second model has a body and no head. This section records what the reference engines do (read at the pinned commits of `docs/UPSTREAM.md`) and what Cotoroid does with it; ADR-0010 (amendment, protocol view) carries the descriptor field.

### What the engines do

| Question | xoreos `6774724d` `src/engines/kotorbase/creature.cpp` | reone `9417f636` `src/libs/game/object/creature.cpp` | KotOR.js `002dfe03` |
|---|---|---|---|
| Which model types get a head | `modeltype` `B` and `P` (L381-L412 `getPartModels`); `P` is then refused with a TODO warning for non-player creatures (L468), so in effect `B` | `B` only (`parseModelType` L126-L135 maps `B` to `Character`; `getHeadModelName` L1211-L1214 returns "" for any other type). `S`/`L` are "creature" models, `F` is a "droid", any other value throws | `modeltype == 'B'` (`src/module/ModuleCreature.ts` `loadHead` L3275-L3281) |
| Which column names the head row | `appearance.2da` `normalhead`, else `backuphead` when `normalhead` is negative (L400-L409) | `normalhead` only; `getInt` is called with a default of -1, which means no head (`getHeadModelName` L1219-L1222) | `normalhead` only; a negative id means no head |
| Where the head model is read | `heads.2da`, row = that id, column `head` (L406, L408) | the same (`getHeadModelName` L1223-L1232), lowercased | `heads.2da` row, `head` column (`src/engine/rules/SWHead.ts`) |
| Where it is attached | the node named `headhook` of the body model (`loadHead`, L437-L447) | `headhook` (`g_headHookNode`, L70; `finalizeModel`, L1099-L1109) | `OdysseyModel3D.headhook`: the head's root node becomes a child of the body's `headhook` (`attachHead`, `src/three/odyssey/OdysseyModel3D.ts` L189-L229) |
| Full models (`F`) | no head; the body is the `race` column and `racetex` | no head (`Droid`) | no head |
| Body model and texture | `model<state>` and `tex<state>` + two-digit texture variation (`getPartModels` L384-L396); the texture falls back to variation `01` when the variant does not exist; `state` is `a` unless a body armour is equipped | `model` + base variation of the equipped body item, else `a`; the texture is `tex<x>` + `NN`, `01` when the equipped body item gives none or the texture does not exist (`getBodyTextureName` L1167-L1208) | `modela`..`modelc` and `texa`..`texc` by the armour's body variation (`SWCreatureAppearance.getBodyModelInfo`) |
| Head texture | none (the head model's own texture) | none | `heads.2da` `headtexvvve`, `headtexvve`, `headtexve`, `headtexe` by good/evil alignment (`SWHead.getTextureGoodEvil`), the head model's own name otherwise |

The engines agree on everything that matters for placement: a split body names a head row, the `head` cell of that row is a model resref, and the head hangs on `headhook`. They differ on `backuphead` (only xoreos reads it) and on the alignment-dependent head textures (only KotOR.js). The game executable was not consulted.

### What the content says (counts only)

`appearance.2da` rows by `modeltype` (`B`, `F`, `L`, `S`), with a `normalhead` / a `backuphead`: every `B` row names a `normalhead`; no row has a `backuphead` without a `normalhead`; some `F` rows carry a `normalhead` (so the model type, not the presence of the column, decides). `heads.2da` has no empty `head` cell in either profile, and every head id of `appearance.2da` is inside the table. In the first module every creature has a body model; the split bodies have a head model in the stack, converted by `assets build --module`, and the others (creature and full models) have no head by type. The `headhook` node is present in every converted body model that has a head (a droid has none).

### Decision

1. A creature gets a head when its `modeltype` is `B` **and** the model resolved for it is the `modela` model (a split row that fell back to its `race` model is a different body and gets none).
2. The head row is `normalhead` when it is a non-negative integer, else `backuphead` when that is (xoreos). A `normalhead` that names a row whose `head` cell is empty or whose model is not in the stack is **not** replaced by `backuphead`; it is recorded (`LoadReport::heads`: `no_head_row`, `row_unusable`, `model_missing`) and the creature has no head. No outcome is an error or a panic.
3. The head model resref (lowercase) is `EntityDescriptor::head` in the `ModuleView`. It is `Some` only if an MDL of that name exists in the stack; `assets build --module` converts every `normalhead` and `backuphead` model of the creature templates in the area's GIT (a superset of what the core can name), with their textures and supermodels.
4. The hook is the node named `headhook`, compared case-insensitively; its name is fixed by all three engines and is not a descriptor field. The converter keeps the node, name and rest transform unchanged (ADR-0004 section 7).
5. The frontend only presents: it instances the head GLB under the body's hook. Which creatures have heads, and which head, is the core's answer.

Alignment-dependent head textures are drawn since 2026-12-14 ("Alignment looks" below). Not done: the party and player heads (`heads.2da` through the player's creature), and head animation (the head follows the body's pose only). Helmets and masks are drawn (`scripts/gear.gd`: the head-slot item at the head model's `gogglehook`, beside the head); still not done there: a mask on a head without the hook, and the mask's hiding by the conversation flag.

### Alignment looks

Built 2026-12-14, corrected the same day. Both games: the face and the portrait have the same steps (high confidence), and every creature whose row has the textures changes, by its own alignment (medium).

| `GoodEvil` | `heads.2da` | `portraits.2da` |
|---|---|---|
| 41 to 100 | the head model's own texture | `baseresref` |
| 31 to 40 | `headtexe` | `baseresrefe` |
| 21 to 30 | `headtexve` | `baseresrefve` |
| 11 to 20 | `headtexvve` | `baseresrefvve` |
| 0 to 10 | `headtexvvve` | `baseresrefvvve` |

An empty cell leaves the usual look. A texture the stack lacks keeps the one shown before (2026-12-18, ADR-0031 amendment 50): the head dressed in an earlier stage stays so, and a head that showed none shows its own. The step is the core's (`alignment::dark_stage`); the tables are the adapter's (`dark_looks.rs`), so nothing of it is saved or hashed. The frontend puts the texture on the surfaces that use the head's main texture (`armour_bodies.gd` `update_head`, medium). The light side changes nothing.

**The body.** A wearer on the dark side shows `tex<letter>evil` instead of `tex<letter>`, where the cell is filled: from 30 down in KotOR I, from 40 down in KotOR II (high; `GameTraits::dark_body_up_to`). There is one step. KotOR I has only `texaevil`, the body without armour. KotOR II has it for the bare body, the slave outfit and some companions' own clothes. The dark name always ends in `01`, whatever the armour's variation. When the dark texture's resource is missing the body keeps the texture it showed before on the same model (`armour_bodies.gd` `_swap`; with none before, the model's own); an empty `tex<letter>evil` cell gives the usual texture, as the core names it (ADR-0031 amendment 50). A disguise takes the dark texture of its own row (inferred from the same rule).

**Rows that point at another row** (KotOR II). A `model<letter>` cell of `&` and a number means that the body for that letter is the other row's. Only one companion's rows have them: one is a full model for clothing (letter `b`) and points at a second row for the rest; the second is a split body and points back for `b`; a third is the first's dark side (`GameTraits::dark_appearance_rows`). The stored row changes on the switch (2026-12-18, ADR-0031 amendment 50): when the body rebuilds, that is a body-slot item put on or taken off (`equip_item`, `unequip_item`) and a module load, a creature whose row points elsewhere takes the row that shows the body of what it wears (`World::follow_appearance_pointer`: the pointers followed, then the game's row for its side of the alignment), so `GetAppearanceType` and a Cotoroid save hold that row. The look is the same as before, because the query still follows the pointers (`items/body.rs`), now from the stored row, and the pointers of these rows lead back and forth. No saved field is added (the sheet's appearance row is saved already) and no older save is repaired. A disguise leaves the stored row alone; a row that points nowhere is untouched; a script's `ChangeObjectAppearance` row is followed at the next switch like any other. The row also feeds the body radius, speeds and perception of a creature, which now read the row last stored. The full model brings its head (`World::body_hides_head`); for the split one the adapter names the head of that row (`DarkLooks::linked_head`).

**Open in the answer:** whether an alignment a script shifts shows at once and whether an open portrait panel repaints. Cotoroid does both at once.

## Armour bodies

A creature of a split ("B") appearance shows the body its armour selects: the model and the texture both depend on the item in the body slot. This section records the rule (meaning taken from the reference engines at the pinned commits of `docs/UPSTREAM.md`; no code was ported) and what Cotoroid does.

### What the engines do

| Question | xoreos `6774724d` `src/engines/kotorbase/creature.cpp` | reone `9417f636` `src/libs/game/object/` | KotOR.js `002dfe03` `src/` |
|---|---|---|---|
| Which model types | `modeltype` `B` only has `model<state>`/`tex<state>`; any other type uses `race` and `racetex` (`getPartModels` L380-L398) | the same: `Character` (`B`) uses `model` + letter and `tex` + letter, every other type `race` and `racetex` (`creature.cpp` `getBodyModelName` L1138-L1165, `getBodyTextureName` L1167-L1208) | `modeltype != 'B'` returns `race`/`racetex` (`engine/rules/SWCreatureAppearance.ts` `getBodyModelInfo` L127-L142) |
| The letter | `a` with no body item, else `a` + (item `BodyVariation` - 1) (`getModelState` L370-L378; `item.cpp` L62) | the `bodyvar` column of the body item's `baseitems.2da` row, `a` with no body item (`item.cpp` L138-L141; `creature.cpp` L1141-L1148) | the `bodyvar` column of the base item (`engine/BaseItem.ts` L235-L236; `module/ModuleItem.ts` L140-L142); an unknown or blank letter selects `modela`/`texa` (`getBodyModelInfo` default branch) |
| The model | `model<letter>` | `model<letter>`, lowercase | `model<letter>`, `modela` when the cell is blank |
| The texture | `tex<letter>` + `%02u` of the item `TextureVar` (1 with no armour); if that resource does not exist, `tex<letter>` + `01` (L388-L394) | `tex<letter>`, then `%02d` of the item `TextureVar` when that texture exists, else `01` (also with no armour); a blank `tex<letter>` cell names no texture (L1193-L1208) | `tex<letter>` + `PadInt(TextureVar, 2)`, `TextureVar` at least 1 (`ModuleItem.getTextureVariation` L148-L150), appended only when the cell is not blank |
| The UTI fields | `BodyVariation`, `TextureVar` | `TextureVar` (the letter comes from the table; `BodyVariation` is read and unused) | `TextureVar` |
| Reach of the texture | the whole body model (`loadModelObject(body, bodyTexture)`) | the whole body model | the whole body model (`textureVar` option of `OdysseyModel3D.FromMDL`) |

The three agree. For the letter, xoreos reads the item template's `BodyVariation` and the other two read `baseitems.2da` `bodyvar`; in K1CP content they give the same letter for every body item worn in the shipped modules (below).

### Decision

1. The rule applies when the creature's `appearance.2da` `modeltype` is `B`, **and** the body the descriptor was built from is that row's `modela` (a split row that fell back to its `race` model is a different body). A **full model** (any other `modeltype`) wears no armour, but its row's `racetex` names the texture of the whole body: one model serves aliens, droids and beasts of several colours, and some KotOR II bodies name no texture of their own at all (ADR-0004 section 44). The answer is then the `race` model with that texture, provided the descriptor was built from that model. For everything else (a full model with a blank `racetex`, doors, placeables, a world without rules tables) there is no answer and the frontend keeps the descriptor's model and the model's own texture.
2. The letter is the `bodyvar` cell of the base item (`baseitems.2da`) of the item in the **body slot** (`INVENTORY_SLOT_BODY`, 1), one letter (KotOR I has `a` to `j`, KotOR II `a` to `n`), compared case-insensitively; `a` when nothing is worn, when the base item is not in the table, or when the cell is blank or not a single letter.
3. The model is the row's `model<letter>` (lowercase), falling back to `modela` when that cell is blank.
4. The texture is the row's `tex<letter>` (lowercase) followed by the two-digit texture variation: the item's `TextureVar` (1 when the template names none, 0 or more than 255), 1 with no armour. A blank `tex<letter>` cell names no texture: the model keeps the textures it names itself. The texture applies to the whole body model.
5. The core cannot tell whether a model or texture exists in the stack (the module descriptor knows only `modela`). `World::body_appearance` therefore names them and the frontend falls back: to the descriptor's model when the named model has no converted file, and to the same texture name with the variation `01` (then to the model's own texture) when the variation is not in the cache. 51 of the 222 worn bodies in the shipped modules rely on the `01` fallback.
6. `World::body_appearance(entity) -> Option<BodyAppearance { model, texture }>` is a pure read of the item store, the appearance row and the base item row (the rules tables, which are content: a save does not hold them). It changes no state, and nothing it returns is hashed or saved. `Item::texture_variation` (UTI `TextureVar`) is the one new item field (ADR-0031 amendment 10). The Godot adapter exposes `entity_body_model(i)` and `entity_body_texture(i)` (an empty string means no change).
7. `assets build --module` converts the body textures too: for each creature appearance row of the module (creature templates, GIT entries and the player's `portraits.2da` rows) and each armour found in the module (equipped, carried, in a template or a script), the row's `tex<letter>` with the item's variation and with `01`, and `texa` + `01` for the unarmoured body; only the names the stack holds are targets, the others are listed in the build notes. The glTF output does not change, so there is no converter version bump (ADR-0004 section 11).

### What the content says (counts only; k1-patched, 117 modules loaded with scripts off)

1,620 creature instances; the rule applies to 531 (split bodies), of which 222 wear body armour (217 distinct templates wear armour among 433 distinct split-body templates). Against the unarmoured body of the same appearance row, 51 instances change body model and 180 change body texture; 179 distinct templates change one or both. The base item `bodyvar` and the template `BodyVariation` give the same letter for all 222. 100 distinct body textures are named (76 by worn armour, 29 by unarmoured bodies); 24 are not in the stack, all variations of a worn armour (51 instances, each with its `01` texture in the stack). Of the 341 `B` rows of `appearance.2da`, 323 have a `texa` + `01` texture in the stack and 18 have a blank `texa`. Reproduce with `cargo test --release -p cotoroid-cli --test integration t1_armour_bodies:: -- --nocapture` (needs `KOTOR_LAB_ROOT`).

Not verified against the original game: what it shows when an armour's texture variation is missing for the row (xoreos and reone fall back to `01`, as here), and the look of each armour on each body. Nothing here changes a head or a held item.

## Coordinate conventions

- Content: right-handed, Z up, metres, `f32`. Core: integer millimetres, Z up; quantised once at load. Facings: `Facing(u16)`, 65,536 per turn, counter-clockwise about +Z, 0 = model looks along +Y.
- Frontend (Godot): core `(x, y, z)` -> Godot `(x, z, -y)`, a rotation (`crates/cotoroid-frontend/src/stepper.rs`); a core facing is the same angle about Godot +Y. Converted glTF models already use this mapping (ADR-0004 section 6), so a room model is placed at its LYT position and an object model at its entity position with its facing as yaw.

## Reuse

`cotoroid-save` (`module.rs`, `gffutil.rs`) reads only `Mod_PlayerList` and `Mod_Area_list` lengths for the save index, with save-specific error types; nothing was moved. `cotoroid-assets::convert::area_targets` keeps its own lenient template lookup (it only selects models to convert and must not fail on a bad template); its private LYT line parser was replaced by `cotoroid-formats::lyt` (identical room lists for every distinct LYT resource of each profile; the dry-run output of `assets build --module` identical before and after; index SHA-256 unchanged by the rebuild).

## The first module on KotOR I installs (counts only)

| | k1-vanilla | k1-patched |
|---|---|---|
| Module capsules used | `<module>_s.rim` + `<module>.rim` | `<module>.mod` |
| Areas in the IFO | 1 | 1 |
| Rooms (placeholder / without WOK / WOK with no faces) | 15 (0 / 0 / 1) | 15 (0 / 0 / 1) |
| GIT: creature, door, placeable, waypoint, trigger, sound, encounter, store, camera | 26, 15, 60, 58, 14, 45, 0, 0, 40 (258) | 26, 15, **61**, 58, 14, 45, 0, 0, **41** (260) |
| Entities (player included) | 259 | 261 |
| With a resolved model / unresolved | 101 / 0 | 102 / 0 |
| Missing or unreadable templates | 0 / 0 | 0 / 0 |
| Walkmesh faces: walkable, non-walkable (vertical), degenerate | 540, 825 (319), 0 | identical |
| Edges shared exactly / snapped / non-manifold / boundary | 593 / 0 / 0 / 434 | identical |
| Transition edges (unmatched) | 30 (0) | identical |
| Entry point on a walkable face | yes | yes |
| Resources read | 146 (117 module capsules, 25 chitin, 4 global RIM) | 147 (118 module capsule, 25 chitin, 3 global RIM, **1 Override**) |
| Reads that shadow another provider | 4 | 4 |

K1CP differs for this module only in the module capsule (a `.mod` replacing the RIM pair, one more placeable and one more camera in the GIT, one more placeable template) and in one 2DA served from Override. The walkmesh is identical.

Paths from the entry point to the two farthest reachable walkable points (`module far`, at least 20 m apart): 212,148 mm through 147 corridor faces with 21 corners, and 197,583 mm through 136 faces with 18 corners, in both profiles.

## Not done

Armour-dependent bodies are done ("Armour bodies"); placeable (PWK) and door (DWK) walkmeshes, doors opening and closing, camera orientations, multi-area modules beyond the entry area, and the player creature itself (model, speed).

## Room borders that do not meet (ADR-0010 amendment 6)

The WOK edge table names, for a boundary side, the layout index of the room across it. Section 4's exact and 10 mm passes miss borders authored with different geometry on each side, so the loader adds two passes limited to those sides (`AreaWalkmesh::link_transitions`): a side that carries a transition to room `t` is linked to an open side of `t` with endpoints within 100 mm per axis (`TRANSITION_SNAP_MM`), and what is still open to the side of `t` that overlaps it along one line (half of the shorter side, 100 mm off the line, 100 mm in height at the middle). On a K1CP install this joins the doorways of several modules and a T-junction in a few, and the objects with no path from the entry fall sharply in each. The remaining unmatched transition sides (a few per cent) are sides on zero-area faces, sides facing zero-area faces, and rooms with no walkable face. Tests: `walkmesh::tests::a_transition_side_links_across_a_chamfered_doorway` and the other `a_transition_*` and `side_overlap_rules` tests.

A T-junction inside one room carries no transition. Content stitches it with a zero-area triangle of walkable material whose three corners lie on the border (some modules have several): the face that owns the triangle's long side is linked to the face that owns a short side (`AreaWalkmesh::link_slivers`, ADR-0010 amendment 8), before the transition passes.

## The portal of a partly shared border (ADR-0010 amendment 7)

A path crosses from face `u` to its neighbour `v` through the part of `u`'s side that `v`'s side also covers (`AreaWalkmesh::open_side`), not through the whole of `u`'s side. When the two sides are equal, nothing changes. When they are not (a T-junction, a shifted doorway), the funnel gets a corner at the end of the shared part; without it a straight path could leave the mesh at the end of the shorter side and the follower would stop there with no blocker counted.
