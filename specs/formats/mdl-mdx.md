<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# MDL and MDX (binary models)

Implementation: `crates/cotoroid-formats/src/mdl/` (`mod.rs` types and limits, `reader.rs`, `controller.rs`, `synthetic.rs` test-fixture builder).
Tests: `crates/cotoroid-formats/tests/mdl.rs` (hand-built synthetic models, 29 tests), `tests/mdl_props.rs` (proptest), unit tests in the module files, `crates/cotoroid-assets/tests/t1_local.rs` (local data).
Fuzz target: `fuzz/fuzz_targets/mdl.rs` (an MDL and an MDX from one input).
CLI: `cotoroid-cli inspect mdl <file> [--mdx FILE] [--animations]`; `formats scan --profile <p>` parses every MDL with its MDX and prints the structure histograms quoted below.

A KotOR model is two files. The **MDL** holds the headers, the node tree, controllers, animations, the face lists and small arrays. The **MDX** holds the interleaved per-vertex data of every mesh, addressed by an offset and a stride stored in the MDL. `Mdl::parse(mdl, mdx)` reads both; `ModelTiming::parse(mdl)` reads only the headers and the animation records (no node tree, no geometry, no MDX), which is the timing source for the core (`docs/PLAN.md` layer C). Resolving the supermodel is a resource-stack concern: the reader only exposes the resref.

## References

Pinned commits (all in `<lab>/tools/`; read-only; see `docs/UPSTREAM.md`):

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/graphics/aurora/model_kotor.cpp` (`Model_KotOR::load`, `readAnim`, `ModelNode_KotOR::load`, `readMesh`, `readSkin`, `readNodeControllers`, `readOrientationController`) |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/graphics/format/mdlmdxreader.cpp` (`load`, `readNodes`, `readMesh`, `readLight`, `readEmitter`, `readReference`, `readControllers`, `readAnimation`, `readQuaternionController`), `include/reone/graphics/types.h` (function pointers), `src/libs/scene/node/mesh.cpp` and `model.cpp` (how skins and animations are applied) |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/odyssey/OdysseyModel.ts`, `OdysseyModelNode.ts`, `OdysseyModelNodeMesh.ts`, `...Skin.ts`, `...Dangly.ts`, `...Saber.ts`, `...AABB.ts`, `...Light.ts`, `...Emitter.ts`, `...Reference.ts`, `...AnimMesh.ts`, `OdysseyModelAnimation.ts`, `src/enums/odyssey/OdysseyModelNodeType.ts`, `OdysseyModelMDXFlag.ts`, `OdysseyModelControllerType.ts` |
| PyKotor (LGPL-3.0, oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | not copied; used for orientation |

The reader is an original implementation written from the layout the three engines agree on. The one piece that is closely translated is the **compressed quaternion** decoding (`controller.rs`, a handful of lines of arithmetic identical in xoreos and reone); its notices are kept in the file and it has a row in `docs/THIRD_PARTY.md`. Where the engines disagree the decision is in the table at the end of the layout sections, and the structure of the reference installs (the last section) decides what the data allows.

## File layout

All integers little-endian. **Every offset stored in the MDL is relative to the end of the 12-byte prefix** ("model data"); the reader works in absolute file offsets `12 + offset` throughout. MDX offsets are absolute in the MDX. Strings are fixed-width, NUL padded, Windows-1252, lowercased by the reader.

### File header (12 bytes)

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `0` for binary (any other value is an ASCII model: `NotBinary`) |
| 4 | 4 | size of the model data (MDL length - 12). Mismatch is a warning |
| 8 | 4 | size of the MDX |

### Geometry header (80 bytes, at 12)

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | function pointer 1: the **engine** tag (below) |
| 4 | 4 | function pointer 2 |
| 8 | 32 | model name |
| 40 | 4 | offset of the root node |
| 44 | 4 | node count (see "Node count" below) |
| 48 | 24 | two unknown array definitions |
| 72 | 4 | reference count |
| 76 | 1 | geometry type (2 for a model, 5 for an animation record) |
| 77 | 3 | padding |

Engine tags (function pointer 1): KotOR I PC `4273776`, KotOR I Xbox `4254992`, KotOR II PC `4285200`, KotOR II Xbox `4285872`. KotOR II meshes carry 8 extra header bytes (see the mesh header). The reader supports the two PC layouts; the Xbox ones (bone indices are `int16` instead of floats) are `UnsupportedEngine`. An unknown tag is read with the KotOR I layout and a `UnknownEngine` warning.

### Model header (116 bytes, at 92)

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | classification (effect 1, tile 2, character 4, door 8, saber 16, placeable 32, ...) |
| 1 | 1 | subclassification |
| 2 | 1 | unknown ("smoothing") |
| 3 | 1 | affected by fog |
| 4 | 4 | child-model count |
| 8 | 12 | **animation array** definition (offset, count, count again) |
| 20 | 4 | parent-model pointer |
| 24 | 24 | bounding box (min xyz, max xyz) |
| 48 | 4 | radius |
| 52 | 4 | animation scale |
| 56 | 32 | **supermodel** name (`null` = none) |
| 88 | 4 | offset of the animation root node |
| 92 | 4 | unknown |
| 96 | 4 | MDX size |
| 100 | 4 | MDX offset |
| 104 | 12 | **names array** definition |

An **array definition** is three `u32`: offset, count, and the count again (the third is ignored). The names array points at `count` offsets of NUL-terminated node names. Total fixed headers: `12 + 80 + 116 = 208` bytes.

### Node header (80 bytes)

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | flags (below) |
| 2 | 2 | **node number**: the id that matches a node to the same node of a supermodel and to animation nodes. xoreos calls it `superNode` |
| 4 | 2 | **name index** into the names array. xoreos calls it `nodeNumber` |
| 6 | 2 | padding |
| 8 | 4 | offset of the root node (unused) |
| 12 | 4 | offset of the parent node (unused) |
| 16 | 12 | position |
| 28 | 16 | orientation quaternion stored **(w, x, y, z)** |
| 44 | 12 | children array (offsets of child node records) |
| 56 | 12 | controller key array (16-byte records) |
| 68 | 12 | controller data array (`f32` values) |

Node flags: `0x0001` header (every real node), `0x0002` light, `0x0004` emitter, `0x0008` camera (never used, rejected), `0x0010` reference, `0x0020` mesh, `0x0040` skin, `0x0080` animated mesh, `0x0100` danglymesh, `0x0200` AABB, `0x0800` lightsaber. Bits in `0xF408` (camera, `0x0400`, `0x1000` and up) are `UnsupportedNodeFlags` (reone rejects `0xF408`, xoreos `0xF400`; no real node has either). The type-specific headers follow the node header in the order **light, emitter, reference, mesh, skin, animated mesh, danglymesh, AABB, saber**, and a flag that needs the mesh header without `0x0020` is `InconsistentNodeFlags`. Node types seen as flag words: `0x01` dummy, `0x03` light, `0x05` emitter, `0x11` reference, `0x21` trimesh, `0x61` skin, `0x121` danglymesh, `0x221` AABB, `0x821` saber (`0xA1`, an animated mesh, is supported and was not seen in either install).

Nodes are found by offset from the parent's children array (depth first). The reader keeps them in an **arena in depth-first pre-order** (`nodes[0]` is the root; `Node::parent` and `children` are arena indices) and refuses to visit one record twice (`NodeRevisited`), so cycles and shared children are errors.

### Controllers

A node's controller key array holds 16-byte records:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | type id |
| 4 | 2 | unknown / supermodel link (kept as `link`) |
| 6 | 2 | row count |
| 8 | 2 | index of the first **time key** in the node's controller data (floats) |
| 10 | 2 | index of the first **value** in the controller data |
| 12 | 1 | column count; bit `0x10` = Bezier keys (three values per column) |
| 13 | 3 | padding |

Row `i` has its time at `data[time_index + i]` and its values at `data[data_index + i * per_row ...]`, where `per_row` is `columns`, times 3 for Bezier keys, and **1 for an orientation track with 2 columns**. The reader keeps every controller as raw rows (`times`, `values`) with the range checked against the node's data (`ControllerOutOfRange`), so unknown ids lose nothing; `Controller` has typed views (`vector_keys`, `scalar_keys`, `orientation_keys`).

Orientation tracks have either **4 columns** (x, y, z, w) or **2 columns**, meaning one packed 32-bit word per row stored in the float array (reinterpret the bits). The packed word decodes (xoreos and reone agree) as `x = 1 - (v & 0x7FF) / 1023`, `y = 1 - ((v >> 11) & 0x7FF) / 1023`, `z = 1 - (v >> 22) / 511`; if `x² + y² + z² < 1` then `w = -sqrt(1 - x² - y² - z²)`, otherwise `(x, y, z)` is normalised and `w = 0`. `decode_compressed_quaternion` returns `(w, x, y, z)`; the packed value for "no rotation" decodes to `w = -1`.

Controller ids depend on the kind of node: 8 position, 20 orientation and 36 scale for all; for meshes 100 self-illumination colour and **132 alpha**; for lights 76 colour, 88 radius, 96 shadow radius, 100 vertical displacement, 140 multiplier; the emitter ids (80 to 272, 284, 380, 392, 502) are named in `controller.rs`. xoreos has alpha at 128 and a shifted emitter table; KotOR.js has the table used here and the data agrees with it (132 on every mesh node that has an alpha controller; the emitter ids 80 to 192 on every emitter).

### Light (92 bytes), emitter (216 bytes), reference (36 bytes)

* Light: flare radius, 12 unknown bytes, four array definitions (flare sizes, positions, colour shifts, texture-name offsets), then seven `u32` (priority, ambient only, dynamic type, affect dynamic, shadow, flare, fading).
* Emitter: dead space, blast radius, blast length, branch count, control-point smoothing, x grid, y grid, spawn type (32 bytes); four 32-byte strings (update, render, blend, texture); a 16-byte chunk name; two-sided, loop (`u32`); render order (`u16`) and 2 padding bytes; flags (`u32`); then 24 bytes the reader keeps raw (`Emitter::tail`). reone's emitter read lays the tail out differently and reads past 216 bytes; KotOR.js ends its named fields at byte 192, which is what the real nodes need (everything after is addressed by offsets).
* Reference: model resref (32), reattachable (`u32`).

### Mesh header (332 bytes; 340 for KotOR II)

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | two function pointers |
| 8 | 12 | **face array** (offset, count) of 32-byte face records |
| 20 | 24 | bounding box |
| 44 | 4 | radius |
| 48 | 12 | average of the vertices |
| 60 | 12 | diffuse colour |
| 72 | 12 | ambient colour |
| 84 | 4 | transparency hint |
| 88 | 32 / 32 / 12 / 12 | texture 1 (the bitmap), texture 2 (the lightmap), textures 3 and 4 |
| 176 | 12 | vertex-index **counts** array (one `u32`: 3 x faces) |
| 188 | 12 | vertex-index **offsets** array (at most one `u32`: offset of the `u16` index list) |
| 200 | 12 | inverted-counter array (one `u32`) |
| 212 | 20 | unknown (12 bytes + 8 bytes the saber code names) |
| 232 | 4 | animate UV |
| 236 | 16 | UV direction x, y, jitter, jitter speed |
| 252 | 4 | **MDX vertex size** (stride) |
| 256 | 4 | **MDX data flags** |
| 260 | 44 | eleven `i32` attribute offsets: positions, normals, vertex colours, UV 1 to 4, tangent space 1 to 4 (**-1 = absent**) |
| 304 | 2 + 2 | vertex count, texture count |
| 308 | 6 | lightmapped, rotate texture, background geometry, shadow, beaming, render (bytes) |
| 314 | 2 | unknown |
| 316 | 4 | total area |
| 320 | 4 | unknown |
| 324 | (8) | KotOR II only: unknown (dirt-texture fields) |
| 324 / 332 | 4 | **offset of this mesh's vertices in the MDX** |
| 328 / 336 | 4 | model-data offset of the MDL copy of the positions |

MDX data flags: `0x01` positions, `0x02` UV 1, `0x04` UV 2, `0x08` UV 3, `0x10` UV 4, `0x20` normals, `0x40` vertex colours, `0x80` tangent space 1 (and `0x100` to `0x400` for sets 2 to 4). An attribute is read when its flag is set and its offset is not -1 (vertex colours: when the offset is not -1; KotOR.js reports that the colour flag is not reliable). Sizes: positions and normals 12 bytes, colours 12 (three floats), UV 8, tangent space 36 (tangent, bitangent, normal), skin weights and bone indices 16 each (four floats; the Xbox release uses `int16` indices). Every attribute must fit in the stride (`MdxAttributeOutOfRange`) and the last vertex must lie inside the MDX (`MdxOutOfRange`). A vertex `i` is at `mdx_data_offset + i * stride` in the MDX. If a mesh has vertices but no MDX position attribute, the positions come from the MDL copy (`PositionsFromMdl` warning; the real files never need it).

A **face record** is 32 bytes: normal (12), plane distance (4), material id (4, the walkmesh surface type), three adjacent-face indices (`u16` each, `0xFFFF` = none), three vertex indices (`u16`). reone and xoreos draw from the separate index list (the offsets array points at `3 x faces` `u16`); KotOR.js draws from the face records. The reader keeps the face records and compares the two (`IndexArrayMismatch`; none in either install).

### Skin header (100 bytes, after the mesh header)

12 bytes (an array definition the engines ignore), then `u32` MDX offset of the **bone weights**, `u32` MDX offset of the **bone indices**, `u32` offset and `u32` count of the **bone map**, two array definitions (**inverse bind rotations** as `(w, x, y, z)` quads and **inverse bind translations**), a third array definition (bone constants, unused), 17 `u16` bone-part ids and 2 bytes of padding.

* The bone map has **one float per node of the model, in arena order**; the value is the bone index the node serves as, or `-1` for "not a bone".
* The rotation and translation arrays are **indexed like the bone map (by node), not by bone index**. reone indexes them by node (`boneMatrices[boneSerial[i]]` with `boneSerial[bone] = node`); KotOR.js sizes them by their array counts and indexes by position. Verified on data: for 343 skinned models of the K1CP install, `inverse(world(node)) * world(skin mesh node)` computed from the node headers equals the matrix built from entry `n` of the two arrays for **all 11,967 bones** (maximum element difference 7.9e-4; 1,210 bones, those of skin meshes at the identity, equal `inverse(world(node))` to 5.8e-6).
* Vertices carry four weights and four bone indices (floats). An index is a bone index, not a node index.

### Danglymesh (28 bytes), AABB (4 bytes), lightsaber (20 bytes), animated mesh (56 bytes)

* Danglymesh: constraints array definition (one float per vertex), displacement, tightness, period, `u32` offset of the dangling vertex positions (three floats each, same count).
* AABB: `u32` offset of the root of the AABB tree. The reader lists the tree (40-byte nodes: bounding box, left and right child offsets, face index or -1, most-significant-plane word) as a flat vector with a node cap and revisit detection; the walkmesh semantics belong to the walkmesh readers.
* Lightsaber: `u32` offsets of the vertex positions, texture coordinates and normals (arrays of `vertex count`), and 8 unknown bytes. The engines synthesise the blade faces from fixed index tables; the reader keeps the three arrays and no faces.
* Animated mesh: kept as 56 raw bytes.

### Animations

The animation array of the model header holds offsets of animation records. A record has the **geometry header** (80 bytes, as above; root node offset at +40, node count at +44) followed by the animation header:

| Offset | Size | Field |
|---|---|---|
| 80 | 4 | **length** (seconds) |
| 84 | 4 | **transition time** (seconds) |
| 88 | 32 | animation root node name |
| 120 | 12 | **events** array definition |
| 132 | 4 | unknown |

An event is 36 bytes: `f32` time and a 32-byte name. The animation's node tree uses the node header layout; its nodes carry only controllers (flags `0x0001` in every case seen) and are matched to model nodes **by name**. The reader reads their headers and controllers and skips any type-specific payload (`payload_skipped`).

`AnimationTiming { name, length_s, transition_s, anim_root, events }` is the geometry-free view (`ModelTiming::animations`, `Mdl::timing()`); `events_by_time()` sorts by time (reone sorts events when loading, the file order is kept as read). `ModelTiming::parse` needs only the MDL and fails only for a malformed header, animation array or event array.

These fields describe authored data, not proof of original runtime behavior. Original transition blending and its clock, local/supermodel lookup and unkeyed-node defaults, locomotion/root displacement, and event-to-contact/projectile/damage correspondence are not established from the data. Keep parsed event times distinct from observed visual contacts and damage; multiple contacts alone do not establish multiple gameplay attacks.

How animations are **applied** (not part of the reader; recorded because `cotoroid-assets` depends on it): reone's `computeAnimationStates` starts from the node's rest position and orientation, **adds** the animation's position key to the rest position, **replaces** the orientation with the animation's key, and takes scale, alpha and self-illumination colour from the animation. Position keys are therefore offsets from the rest pose; the other tracks are absolute. The header's animation scale is not used for that (reone's default is 1).

## Decisions where the engines disagree or are silent

| Question | Engines | Decision |
|---|---|---|
| Node header words at +2 and +4 | xoreos: `superNode`, then `nodeNumber` (the name index); reone: `nodeNumber`, `nameIndex`; KotOR.js: `nodeNumber`, `nameIndex` | `node_number` at +2, `name_index` at +4 (names come from the names array at +4). `node_number` equals the arena index for 96,234 of 129,664 nodes in the K1CP install (the rest are nodes of models with a supermodel) |
| Unsupported flags | xoreos `0xF400`; reone `0xF408` | `0xF408` |
| Mesh/skin payload sizes | KotOR.js, reone: mesh 332 (+8 for KotOR II), skin 100, dangly 28, AABB 4, saber 20; xoreos skips 0x18 for dangly | The sizes the first two agree on (the structures are addressed by offsets, so a wrong skip only matters for the headers that follow it) |
| Where vertices are read | xoreos/reone: MDX at `mdx_data_offset + i * stride`; saber: MDL arrays | Same; fallback to the MDL position copy when the MDX has none |
| Bone arrays: by node or by bone | see the skin section | By node (verified) |
| Emitter field layout | see the emitter section | Named fields to byte 192, raw tail |
| Controller ids | alpha 128 (xoreos) / 132 (KotOR.js) | 132; emitter table as KotOR.js (data-verified); ids are interpreted per node class, unknown ones kept raw |
| Controller with 9 columns | reone: a "hack for `s_male02` from TSLRCM": treat 9 columns as 3 | Not needed for KotOR I data; the rows are kept raw with `columns * (3 if Bezier)` values per row, and a range error if the data is short |
| Models with an ASCII header | xoreos: error | `NotBinary` (no KotOR I model in either install is ASCII) |
| Node count in the geometry header | not used | Compared to the nodes found; a mismatch is a `NodeCountMismatch` warning (477 of 3,191 resources in the K1CP install; among the 2,847 distinct winning models, 377 have a mismatch, all of them models with a supermodel and all with the declared count the larger, so the header counts the combined tree; 11 models with a supermodel have no mismatch) |
| Model-data size in the file header | not used | Compared to the file length; mismatch is a warning (none in the installs) |

## Limits (hostile input)

Every count and offset is untrusted. Array extents are checked in `u64` against the input length before anything is allocated. Constants in `mdl/mod.rs`:

| Limit | Value |
|---|---|
| nodes per tree (model or animation) | 16,384 |
| tree depth | 128 |
| name-array entries | 16,384 |
| animations | 1,024 |
| events per animation | 4,096 |
| faces per mesh | 1,048,576 |
| vertices per model (total) | 4,000,000 (a mesh has at most 65,535) |
| faces per model (total) | 4,000,000 |
| controller values + table entries per model (total) | 8,000,000 |
| lens flares per light | 256 |
| AABB nodes per mesh | 262,144 |

The totals are counted, not derived from the file length: a hostile file can point thousands of nodes at the same data, so the sum of what is decoded is capped (`BudgetExceeded`). Each node record is visited at most once. The largest real values (K1CP install) are 2,795 nodes in a model, 372 animations in a model, 55 events in an animation, 20,338 vertices and 30,513 faces in a mesh.

## Structure of the reference installs

`cotoroid-cli formats scan --profile <p> --all-modules` (counts only; the scan parses every MDL with the MDX found through the resource stack, in every container including shadowed copies):

| | k1-patched | k1-vanilla |
|---|---|---|
| MDL resources | 3,191, **0 failures** | 3,032, **0 failures** |
| Engine tag | K1 PC, all | K1 PC, all |
| Models without an MDX | 0 | 0 |
| Warnings | 477 `NodeCountMismatch`, nothing else | 402, nothing else |
| Models with a supermodel | 490 | 409 |
| Animations / events / animation nodes | 7,351 / 3,562 / 238,644 | 6,761 / 3,368 / 207,877 |
| Nodes | 129,664 | 117,336 |
| Vertices / faces | 13,285,539 / 6,532,060 | 11,728,171 / 5,774,561 |

Nodes by flag word (k1-patched): `0x0001` 24,423; `0x0003` 6,135; `0x0005` 9,479; `0x0011` 2,151; `0x0021` 82,145; `0x0061` 1,255; `0x0121` 2,847; `0x0221` 1,161; `0x0821` 68. (vanilla: 22,292 / 5,590 / 9,341 / 2,006 / 73,263 / 1,033 / 2,641 / 1,102 / 68). No camera, animated-mesh or unknown flag occurs.

Classification byte (k1-patched): 0 x 1,366; 1 x 536; 2 x 22; 4 x 760; 8 x 57; 16 x 23; 32 x 424; 64 x 3.

MDX: flag words `0x0021` (positions, normals), `0x0023` (+UV1), `0x0025` (+UV2), `0x0027` (both UVs), `0x00A1`, `0x00A3`, `0x00A7` (the same with tangent space), and 83 meshes with `0`; strides 24, 32, 40, 60, 64, 68, 76, 100, 0 (68 lightsaber meshes) and `0xFFFFFFFF` (15 meshes without MDX data). No mesh has vertex colours or a third UV set. 45,881 meshes have a lightmap (second UV set); 5,418 have a tangent space. 1,255 skin meshes (71 distinct table sizes, 32 to 119 entries), 2,847 danglymeshes (every one with constraints), 1,161 AABB meshes (435,413 AABB nodes), 68 lightsaber nodes.

Controllers on **model nodes** are all single-row (892,486 in k1-patched, 831,683 in vanilla): position (8) and orientation (20, four columns) on almost every node, scale (36), alpha (132) and self-illumination colour (100) on meshes, colour (76), radius (88), multiplier (140), shadow radius (96) and vertical displacement (100) on lights, and 50 emitter ids on emitters. The position controller equals the node header position in all 112,661 single-row cases checked. Controllers in **animations**: 331,922 in k1-patched, 298,075 keyed and 33,847 single-row; orientation is stored compressed (2 columns) 120,323 times and as 4 columns 90,936 times; position (8) 108,674 times as 3 columns and 1,571 times as Bezier (19 columns); other ids seen in animations are 76, 80, 84, 88, 100 (3 columns, and Bezier), 120, 124, 132, 140, 144, 148, 160, 168, 172, 176, 216, 224, 232, 236, 240, 284, 380, 392.

Counts of the output side (what `cotoroid-assets` makes of them) are in ADR-0004.

## Cross-check with PyKotor (oracle only)

`tooling/crosscheck/mdl_crosscheck.py` (run with `uv run`) extracts every model with an MDX from the chitin BIFs of an install, summarises it with `cotoroid-cli inspect mdl --animations` (this reader) and with PyKotor's `read_mdl`, and compares the node count, the number of mesh nodes and skin nodes, the vertex and face counts, and for every animation its name, length, transition time and event count. PyKotor leaves light, emitter, danglymesh and AABB data unset in its binary reader, so node types other than mesh and skin are not comparable. Result for the 2,832 models in the chitin BIFs (identical in both installs): **2,694 summaries identical**; 117 models PyKotor cannot read (its errors: `N is not a valid SurfaceMaterial`, `unpack requires a buffer of 4 bytes`; this reader parses all of them); **21 differ in the face count, all of them lightsaber models** (`w_*sbr_*`: PyKotor adds the synthesised blade faces, this reader exposes the raw saber arrays and no faces, by design). No other difference. Models that live only in `Override`, `rims/` or `patch.erf` are covered by the engine-based checks above, not by this one.

## Not verified

Whether converted animations, dangling meshes and lightsaber blades look right in Godot is a visual comparison and is provisional.

* KotOR II layout (8 extra mesh-header bytes, `K2Pc` tag): implemented from reone, xoreos and KotOR.js and covered only by a synthetic test (`kotor2_layout_has_longer_mesh_headers`); no KotOR II content is available.
* Animated-mesh nodes (`0x0080`): synthetic only.
* The orientation of TPC textures against the UV convention (`specs/formats/tpc-tga.md`).
