<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Models, walkmeshes and layout files

Area: formats and saves
Games: KotOR I partial (binary layouts Confirmed, emitter orientation Provisional), KotOR II Provisional
Last reviewed: 2027-01-02

A KotOR model is a pair of files, an MDL and an MDX. Rooms, props, creatures, doors, effects and weapons are all models. Their timing data (animation lengths and events) feeds combat and dialogue, so the headless core reads it without any renderer. Walkmeshes (WOK, PWK, DWK) are separate triangle files that give walkable floor and collision. Two small text files, LYT and VIS, place the rooms of an area and say which rooms are drawn from which.

Resource lookup and precedence are in [resources.md](resources.md). Textures are in [textures.md](textures.md). How the walkmesh is used for movement is in [../world-ai/walkmesh-and-pathing.md](../world-ai/walkmesh-and-pathing.md).

## Summary

- An MDL holds headers, the node tree, controllers, animations, face records and small arrays. The MDX holds the per-vertex data of every mesh, interleaved, found through an offset and a per-vertex size that the MDL records.
- Every offset inside the MDL counts from the end of a 12-byte prefix. MDX offsets are absolute in the MDX.
- A node tree is stored depth first. Each node has a type (dummy, light, emitter, reference, trimesh, skin, danglymesh, AABB, lightsaber), a position, a rotation and a list of controllers.
- Animations are separate node trees inside the same MDL. Reference engines match them to model nodes by name; the original is described as pairing them by node number at the same level (see [../presentation/animation.md](../presentation/animation.md)). They carry only controllers. An animation has a length, a transition time and a list of named events with times.
- A model can name a supermodel. Animations and node numbers resolve through it.
- Emitter nodes select how a particle quad is oriented through a render string. Seven names are recognised.
- Mesh faces carry the walkmesh surface id in the same 32-byte record. Faces with extreme texture coordinates are valid data.
- A walkmesh is one binary format (`BWM V1.0`) in three flavours. The room walkmesh also holds an AABB tree, adjacency and room-to-room transitions.
- LYT is a line-oriented text file with the room list, door hooks and the room order. VIS is a text file with per-room visibility lists.

## KotOR I

### Binary model layout

All integers are little-endian. Names are fixed-width text fields padded with NUL, in Windows-1252. Status: Confirmed (a parser built on this layout reads every model in the checked installs with no failures; three reference engines agree on the layout).

**File prefix (12 bytes).** A zero word (non-zero means an ASCII model, which neither game ships), the size of the model data, and the size of the MDX.

**Geometry header (80 bytes).** Two function-pointer words, the model name (32 bytes), the offset of the root node, a node count, two unused array definitions, a reference count and a geometry type byte (model or animation record). The first function-pointer word is an engine tag: it differs per game and per platform, so it tells a Windows KotOR I model from a Windows KotOR II one.

**Model header (116 bytes).** Classification and subclassification bytes, a fog flag, the child-model count, the animation array definition, a bounding box, a radius, an animation scale, the **supermodel name** (the word `null` means none), the offset of the animation root node, the MDX size and offset, and the **names array** definition.

An *array definition* is three words: offset, count, and the count repeated. The names array lists offsets of NUL-terminated node names.

**Node header (80 bytes).** Flags (two bytes), a node number, a name index, padding, two unused offsets, position (three floats), orientation (quaternion stored as w, x, y, z), and three arrays: children, controller keys, controller data.

- The **node number** is the id that pairs a node with the same node in a supermodel and with animation nodes. The **name index** points into the names array.
- A model with a supermodel has node numbers that do not equal the node's position in the tree, because the supermodel's nodes extend the numbering.

**Node flags.**

| Bit | Meaning |
| --- | --- |
| `0x0001` | header (every real node) |
| `0x0002` | light |
| `0x0004` | emitter |
| `0x0008` | camera (never used) |
| `0x0010` | reference |
| `0x0020` | mesh |
| `0x0040` | skin |
| `0x0080` | animated mesh (never seen in the checked installs) |
| `0x0100` | danglymesh |
| `0x0200` | AABB (walkmesh tree) |
| `0x0800` | lightsaber |

Type-specific headers follow the node header in this order: light, emitter, reference, mesh, skin, animated mesh, danglymesh, AABB, lightsaber. A type that needs the mesh header always also carries the mesh bit. The common flag words are 1 (dummy), 3 (light), 5 (emitter), 0x11 (reference), 0x21 (trimesh), 0x61 (skin), 0x121 (danglymesh), 0x221 (AABB), 0x821 (lightsaber).

Children are found through offsets in the parent's children array. A reader must visit each record at most once: a cycle or a shared child is a malformed file.

### Mesh data

The mesh header is 332 bytes. Its main parts:

- a **face array** of 32-byte records (face normal, plane distance, a material id, three neighbour-face indices with `0xFFFF` meaning none, three vertex indices);
- a bounding box, radius, average position, diffuse and ambient colours, a transparency hint;
- texture names: bitmap, lightmap, and two spare names;
- the **MDX vertex size** (stride), an **MDX data-flags** word, and eleven attribute offsets, one each for positions, normals, vertex colours, four UV sets and four tangent-space sets. An offset of -1 means the attribute is absent;
- the vertex count, texture count, and a few flag bytes (lightmapped, shadow, render, and others);
- the offset of this mesh's first vertex in the MDX.

Data flags: `0x01` positions, `0x02`/`0x04`/`0x08`/`0x10` UV sets 1 to 4, `0x20` normals, `0x40` vertex colours, `0x80` and up tangent-space sets. The vertex colour flag is not reliable: read colours when the offset is present. Attribute sizes: positions and normals 12 bytes, colours 12 (three floats), UVs 8, tangent space 36 (tangent, bitangent, normal), skin weights and bone indices 16 each (four floats). Vertex *i* lives at `mdx offset + i * stride`.

The 32-byte face record is the source of the **walkmesh surface id** for a room's own geometry. Engines draw either from the face records or from a separate index list of `3 x faces` 16-bit values; in the checked installs the two always agree.

Real models use positions and normals; many add UV set 1; lightmapped meshes add UV set 2; some carry tangent space. No checked mesh uses vertex colours or a third UV set. A mesh has at most 65,535 vertices.

### Skin, dangly, AABB, saber, light, emitter, reference

- **Skin** meshes add a bone-weights offset, a bone-indices offset, a **bone map** and inverse bind data. The bone map has a float for every model node, in tree order: the bone index that node serves, or -1. Inverse bind rotations (quaternions as w, x, y, z) and translations are indexed **by node, not by bone index**. Each vertex has four weights and four bone indices; that index counts bones, not nodes. Status: Confirmed (a parser built this way reproduces the inverse-bind matrix computed from node transforms for every bone in a large skinned sample).
- **Danglymesh** adds a per-vertex constraints array, a displacement, a tightness, a period and an array of dangling vertex positions.
- **AABB** nodes hold the root offset of the walkmesh's AABB tree (each tree node: bounding box, left and right child offsets, face index or -1, and a plane word).
- **Lightsaber** nodes keep vertex positions, texture coordinates and normals in the MDL as plain arrays. The engines generate the blade triangles from built-in tables; the file stores no faces.
- **Light**: flare radius, flare size, position, colour-shift and texture lists, and flags (priority, ambient only, dynamic, shadow, flare, fading).
- **Emitter**: grid, spawn type, strings for update, render, blend and texture, a chunk name, a loop flag, a render order and a flags word. The tail of the 216-byte header is addressed by offsets elsewhere.
- **Reference**: a model resref and a reattachable flag.

### Controllers

Each node has a controller key array of 16-byte records:

| Field | Meaning |
| --- | --- |
| type id | what the controller drives |
| row count | number of keys |
| time index | index in the node's controller data of the first time |
| value index | index of the first value |
| columns | value width; bit `0x10` means Bezier keys (three values per column) |

Row *i* has its time at `time index + i` and its values at `value index + i * per_row`. `per_row` is the column count, times three for Bezier keys. An orientation track with two columns is special: the value is **a single packed 32-bit integer per row**, kept in a float slot (read its bits as an integer).

Orientation tracks have four columns (x, y, z, w) or the two-column packed form. The packed word holds three components of 11, 11 and 10 bits. Decoding: each component is `1 - raw / max` (max 1023 for the first two, 511 for the third). If the squared length is below 1, `w` is the negative square root of the remainder. Otherwise the vector is normalised and `w` is 0. Status: Confirmed for the packing (two reference engines agree and the checked data decodes to unit quaternions).

Controller ids depend on the node class:

| Node class | Ids |
| --- | --- |
| all nodes | 8 position, 20 orientation, 36 scale |
| meshes | 100 self-illumination colour, 132 alpha |
| lights | 76 colour, 88 radius, 96 shadow radius, 100 vertical displacement, 140 multiplier |
| emitters | a table running from 80 upward, with further ids at 284, 380, 392 and 502 |

One reference engine puts alpha at 128; the data matches 132. Position controllers on model nodes equal the node header's own position. Controllers on model nodes are single-row (a static value); animation nodes carry the keyed ones. In animations, position keys are stored as three columns or Bezier, and orientation as four columns or packed.

### Animations

The model header's animation array lists animation records. Each record has the 80-byte geometry header (with its own root node offset and node count) followed by:

| Field | Meaning |
| --- | --- |
| length | seconds |
| transition time | seconds |
| root node name | the animation root |
| events | array of 36-byte records: a float time and a 32-byte name |

An animation's tree uses the node-header layout but carries only controllers. The file stores names, and the reference engines match animation nodes to model nodes **by name**; the original is described as matching by node number among the children of the same node, so a renamed node still matches (Provisional). A reader that only wants timing can read the headers and event arrays and ignore the node tree and geometry; this is how the core gets animation length and event times with no MDX.

These fields describe authored data. They do not prove how the original engine blends between animations or when an event becomes a hit; see [../rules-combat/combat-rounds.md](../rules-combat/combat-rounds.md).

For a track bound to the reference pose, a position key is added to the node's rest position; an unbound position or orientation track replaces the local value ([../presentation/animation.md](../presentation/animation.md)). Scale, alpha and self-illumination keys are absolute. Status: Provisional (this is how a reference engine applies tracks; the original's clock and blend are not established).

### Supermodels

A non-null supermodel name points to another model whose nodes and animations this one inherits. Nodes pair by node number; animation lookup tries the model, then the supermodel chain. The header node count of a model with a supermodel counts the combined tree, so it is larger than the nodes actually stored in the file. Readers must treat a count mismatch of this kind as normal. Status: Confirmed (every mismatch in the checked installs is a model with a supermodel, with the declared count the larger).

### Emitter render modes and particle orientation

An emitter node's render string selects one of seven orientation modes. The string is compared exactly against the seven names, which are written with capital letters as in the table. Any other string, including a plausible-looking variant such as `aligned_to_local_z`, selects none of the seven; what is drawn then is not described. Status: Provisional.

| Mode | Orientation of the particle quad | Status |
| --- | --- | --- |
| `Normal` | faces the camera | Provisional |
| `Billboard_to_Local_Z` | follows the emitter node's rotation; the particle spins around the emitter's own up axis | Provisional |
| `Billboard_to_World_Z` | ignores the camera and the emitter's rotation; spin is around world up. That the quad therefore lies flat, facing up, is an unconfirmed inference | Provisional |
| `Aligned_to_World_Z` | width axis follows the camera horizontally, height axis is the fixed world vertical, so the quad stays upright | Provisional |
| `Aligned_to_Particle_Dir` | the particle's own orientation quaternion is used directly | Provisional |
| `Linked` | live particles draw as one ribbon: *N* particles give *N - 1* segments joining consecutive positions | Provisional |
| `Motion_Blur` | each particle keeps a lagging anchor and draws a quad stretched between it and the current position | Provisional |

Details of the modes above:

- **Update mode does not change orientation.** The update string (single, fountain, explosion and so on) only changes spawning and motion. A flat world-vertical quad is oriented the same whether its emitter spawns as a fountain or a single burst, and the emitter node's rotation plays no part.
- **Spin.** `particlerot` is in **radians per second**. The angle advances by `dt * particlerot` and wraps to the range of minus to plus two pi. It rotates the quad around the line perpendicular to its plane in the camera, local, world, aligned-to-world, linked and motion-blur modes. The particle-direction mode does not use the spin.
- **Size.** The quad width comes from the start-width controller and the height from a separate start-height controller. When no height controller has a non-zero start, middle or end value, the width stands in for the height. The texture's horizontal axis follows the width and its vertical axis the height. Non-square particles are therefore valid. Status: Provisional.
- **Direction mode.** The quaternion is set at spawn (including spread) and changes afterwards only when a bouncing particle settles against a surface, when it aligns to the hit normal. Gravity, wind and zero speed do not rotate it. For a new particle whose orientation is unchanged, the quad's width follows its local X axis and its height its local Z axis (inferred). Status: Provisional.
- **Motion blur.** The lagging anchor moves toward the current position each tick by `clamp(dt, 0, blurlength) / blurlength`. Status: Provisional.
- **Mass.** For standard, point-to-point and Bezier point-to-point emitters, every frame does `velocity.z -= dt * mass * 9.81`. Positive mass falls, negative mass rises, zero applies no gravity. Status: Provisional.
- **Drag.** `drag` (default 0) scales velocity by `pow(drag, dt)` only in point-to-point attraction emitters. Other emitter kinds, Bezier point-to-point included, do not use it. Status: Provisional.

What a given effect looks like in play (a ground ring, a shockwave, a floor glow) is not established.

### Textures of creature bodies

A mesh names its own texture, but for the body of a creature a texture named by `appearance.2da` replaces it (Provisional for full models).

- A row with a separate head (`modeltype` `B`) names the texture in the `tex` column for the worn item's body letter (`a` with none), followed by the item's two-digit texture variation (`01` with none).
- Any other row shows one full model (`race`) and may name one texture for it in `racetex`. This is how one model serves a species or droid type in several colours. A blank cell leaves the model its own textures. Status: Provisional.
- The table's texture covers the whole body model, whatever each mesh names. Status: Provisional (the three reference engines agree).

Because of this a body model can leave its texture names empty. In KotOR I that is rare: in the checked install every full-detail species body names one, and only a low-detail body takes its texture from the table alone.

### Mesh sentinel texture coordinates

Some static meshes contain faces where one corner's first texture coordinate is an extreme value (for example minus 1e30) while the other corners are ordinary. Real coordinates in shipped data stay far below that magnitude. The original engine does not treat such faces specially. Status: Provisional.

- Every such face is drawn. No vertex, coordinate or face is skipped, clamped or replaced because a value is huge or not finite, and faces keep their stored order.
- Coincident vertices are not merged, and duplicate or degenerate faces are not removed.
- Coordinates are used as stored. The visible result for a face that interpolates toward the extreme value depends on texture wrap and filtering and is not specified.
- Opaque geometry passes a less-or-equal depth test for every material; materials differ only in blending, depth writing and alpha cut-out.
- Among coincident opaque faces of one mesh, the one stored last is visible. The order of separate meshes and passes can change that across meshes.
- Skinned meshes are outside this rule.

Many such faces lie exactly on a twin that has good coordinates (collapsed quads that share one place, each with its own lightmap coordinates). A renderer that drops the bad faces and a renderer that draws them in stored order agree wherever a good twin exists.

### Walkmesh files (WOK, PWK, DWK)

One binary format, signature `BWM ` and version `V1.0`, three flavours. Status: Confirmed (every walkmesh of the checked KotOR I installs parses and rewrites byte for byte in the layout below).

| Resource | Used for | Header type word |
| --- | --- | --- |
| WOK | a room's walkable floor and room links, named after the room's model | 1 |
| PWK | a placeable's local collision mesh, named after the placeable's model | 0 |
| DWK | a door's local blocking mesh, named after the door's model with a `0` appended (one per door state; only state 0 was observed) | 0 |

**Header (136 bytes in all three types).** Signature, version, type word, four "use hook" triples (two relative to the object, two absolute), a position, then sixteen words: vertex count and offset, face count and offset, material table offset, normal table offset, planar-distance table offset, AABB count and offset, one unknown word, adjacency count and offset, edge count and offset, perimeter count and offset.

**Tables.** Layout in the checked files is contiguous, in this order, with no padding:

| Table | Element |
| --- | --- |
| vertices | three floats |
| face indices | three 32-bit vertex indices (one row per face) |
| materials | one 32-bit surface id per face |
| normals | three floats per face |
| planar distances | one float per face |
| AABB nodes | 44 bytes each |
| adjacency | three signed words per **walkable** face |
| edges | two signed words (edge index, transition) |
| perimeters | one word each (cumulative end count) |

A reader must use the header's offsets, not assume the order. An empty table in a room walkmesh has the running position as its offset; in an object walkmesh the four trailing tables are empty with offset 0.

- **Normal and distance.** The normal is the unit vector along `(c - b) x (a - b)`, and the plane distance is minus the dot product of that normal and vertex `a`. Stored values agree with the vertices within about 1e-3. Placeable walkmeshes store no normals (all zero).
- **Surface id.** The id indexes the 2DA `surfacemat`. Its `Walk` column decides whether a face is walkable; other columns (`WalkCheck`, `LineOfSight`, `Grass`, `Sound`) describe the surface. The walkable set is data, never hardcoded. Every id in the checked files is inside the table.
- **Faces are walkable first.** In every room walkmesh with faces, the walkable faces are the first faces in the file and the adjacency row count equals the walkable face count. Readers still match adjacency row *w* to the *w*-th walkable face counted in face order, so the format does not depend on this convention.
- **Adjacency value.** For edge *s* (0 for a to b, 1 for b to c, 2 for c to a) of a walkable face: -1 means no walkable neighbour across that edge, otherwise the value is `neighbour_face * 3 + neighbour_edge`, over all faces. A well-formed mesh is symmetric.
- **Edges.** Each entry is `face * 3 + side` for a boundary edge of a walkable face, with a transition: -1 for an ordinary boundary, otherwise the neighbouring room's position **in the area's LYT room list** (Provisional). Perimeters are cumulative end counts into the edge list: loop *k* covers `[end(k-1), end(k))`.
- **AABB tree.** Nodes are stored depth first, each parent before its children and the left child directly after it; children are addressed by node index. Each node has a bounding box, a face index (-1 for a branch), a constant unknown word (always 4), a plane word and left and right indices. In every checked tree the plane word of a branch is a single bit (1, 2, 4, 8, 16 or 32), not an axis number, and 0 on leaves; leaves have -1 children. Leaf count usually equals face count. Object walkmeshes have no tree.
- **Use hooks.** All zero in room walkmeshes. Non-zero in door walkmeshes and in most placeable walkmeshes that have faces. Their meaning (where to stand to use the object) is not established.
- **Unknown header word (offset 0x6C).** Zero in every object walkmesh; in a few room walkmeshes it holds other values that look like uninitialised data.
- A few room walkmeshes contain zero-area faces or leaf boxes that do not contain their triangle, and one has uncovered faces and an asymmetric adjacency pair. Readers must tolerate these.

Engines place an object walkmesh with the object's transform (translate, then rotate). A room walkmesh is already in area coordinates. One reference engine treats a door's walkmesh as empty while the door is open; this is not established for the original.

### LYT (area layout)

A line-oriented ASCII file, one per area. It places the room models in world space and lists door hooks. Status: Confirmed (every checked LYT parses; structure below).

```
#MAXLAYOUT ASCII
filedependancy <name>.max
beginlayout
   roomcount N
      <model> <x> <y> <z>
   trackcount N
      <name> <x> <y> <z>
   obstaclecount N
      <name> <x> <y> <z>
   doorhookcount N
      <room> <name> 0 <x> <y> <z> <qx> <qy> <qz> <qw>
donelayout
```

- `filedependancy` is the engine's spelling. Its value is not used.
- Counts drive reading in most engines. Room, track and obstacle lines have exactly four tokens; door hooks have exactly ten.
- The third token of a door hook is always `0` in the checked files. The remaining tokens are position and a quaternion in x, y, z, w order (the quaternion order is the reading of two reference engines and is not verifiable from the files alone; Provisional).
- **Room order is meaningful.** It is the room index used by walkmesh transitions. Placeholder rooms named with asterisks are real entries and still count in the index. Room names compare case-insensitively.
- Files use CRLF line endings, 3-space indentation for counts and 6 for data; a few have a tab-indented line, so a reader must accept tabs as whitespace. A final newline may be missing. One checked file has content after `donelayout`.
- A door hook may refer to a room the layout does not list.
- Other games' layouts have extra directives (`artplaceablecount`, `walkmeshRooms`); KotOR files in the checked installs have none.

### VIS (room visibility)

```
<room> <count>
  <visible-room>
  ...
```

A header line (no indent) names a room; each indented line below it is a room drawn while the camera stands in that room. A room absent from the list is not drawn. Status: Confirmed for the structure; behaviour on malformed files is Unknown (three reference engines differ).

- Indentation, not token count, separates headers from children. The count is advisory: it differs from the real number of children in a few files, and one file has a header with no count.
- Names compare case-insensitively; the file keeps its original case. A room with no children has a header and no child lines.
- Visibility need not be symmetric, a room may list itself, and a child may have no block of its own. A VIS can name rooms that its LYT lacks.
- One patch-provided file ends with an indented `name count` line that is really a header. A reader should treat an indented line of exactly that shape as a header.
- Duplicate headers for one room occur in rare patched files; the last wins in the reference engines that load real games.
- A line that is exactly `[Adjacent]` is a section marker from another game; it is not expected here.

## KotOR II

- **Binary model layout.** Same as KotOR I, with differences in the header: the engine tag in the first geometry word differs, and each mesh header is **8 bytes longer** (340 instead of 332), with the extra bytes before the MDX vertex offset. Status: Provisional (read from reference engines; one synthetic test builds such a model; not checked against KotOR II game files). Xbox versions of both games use 16-bit bone indices and a different tag; those layouts are not supported.
- **Nodes, controllers, animations, supermodels.** Not checked. Read with the KotOR I layout.
- **Emitter render modes.** Same as KotOR I for the exact, case-sensitive seven names and for the orientation of `Normal`, `Billboard_to_Local_Z`, `Billboard_to_World_Z`, `Aligned_to_World_Z`, `Aligned_to_Particle_Dir` and `Motion_Blur`; `Linked` ribbons, update-mode independence and the width stand-in for a missing height are not checked for KotOR II. The separate start-height controller gives non-square particles; `particlerot` spins in radians a second and wraps to minus to plus two pi; `mass` pulls particles down every frame by `dt * mass * 9.81` in all three particle motion kinds; `drag` applies only to point-to-point attraction emitters, as `pow(drag, dt)`; the motion-blur anchor lags by `clamp(dt, 0, blurlength) / blurlength`. Status: Provisional (`behaviour description`, medium confidence).
- **Sentinel texture coordinates.** Same as KotOR I: sentinel and non-finite coordinates are kept and drawn unchanged, nothing is merged or removed, the depth test is less-or-equal for every material, and the last stored coincident opaque face is visible. Status: Provisional.
- **Textures of creature bodies.** The same columns and the same reading as KotOR I (Provisional). Unlike in KotOR I, several common body models name no texture at all on their skins (the name is `NULL`), although their render flag is set. For a body that an appearance row shows, that row is then the only source, so a reader that takes a mesh without a texture for a hidden helper loses whole characters. Other models, mostly rigs with bones and blockers, have the render flag and no texture too; those are not skins, and most have no texture coordinates. Status: Confirmed for the files.
- **Walkmesh files, LYT, VIS.** Their layouts are not checked against KotOR II. In one area, the outside of the rebuilt Jedi Enclave, two rooms of the building are listed only by the room that holds the sky, which has no floor to stand on. The original still draws them (Provisional, `original saves` (screenshots)). By what rule is Unknown.

## Edge cases

- A model with a supermodel has a node count in its header that is larger than the stored tree. This is not corruption.
- A mesh with no MDX position attribute can fall back to the MDL's copy of the positions. No checked file needs it.
- Controllers with unknown ids must be kept as raw rows; node classes reuse ids differently (for example 100 means self-illumination colour on a mesh but vertical displacement on a light).
- An orientation track with two columns is packed; do not read it as two floats.
- A hostile model can point many nodes at the same data. A reader bounds the total number of decoded vertices, faces and controller values, not just each array.
- A room walkmesh that is a 136-byte header with no vertices or faces is valid (an empty room).
- A walkmesh face whose material id is outside the `surfacemat` table is an error for the layer that knows the table, not for the file reader.
- A door walkmesh is looked up under the door's model name plus a zero. Other door-state files were not observed.
- An LYT with fewer data lines than its count, a VIS child before any header, and similar damage are malformed; reference engines react very differently (error, misparse or ignore).

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| MDL and MDX layout (headers, nodes, controllers, animations) | Confirmed | Provisional | content structure; reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03 |
| Mesh header 8 bytes longer in KotOR II | Not checked | Provisional | reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03; synthetic test `kotor2_layout_has_longer_mesh_headers` |
| Orientation track packing (11-11-10 bits) | Confirmed | Not checked | content structure; reference engine xoreos 6774724d, reone 9417f636 |
| Skin arrays indexed by node | Confirmed | Not checked | content structure; reference engine reone 9417f636, KotOR.js 002dfe03 |
| Alpha controller id is 132 | Confirmed | Not checked | content structure; reference engine KotOR.js 002dfe03 |
| Animation timing readable without geometry | Confirmed | Not checked | synthetic test `timing_view_needs_no_mdx_and_no_node_tree` |
| Animation tracks apply as offset, replace, absolute | Provisional | Not checked | reference engine reone 9417f636 |
| Seven emitter render names; other strings select none | Provisional | Provisional | behaviour description |
| Billboard orientation rules per mode | Provisional | Provisional (all modes except `Linked`; `Linked` not checked) | behaviour description |
| `particlerot` in radians per second | Provisional | Provisional | behaviour description |
| `mass` gravity and `drag` rules | Provisional | Provisional | behaviour description |
| Motion-blur anchor lag | Provisional | Provisional | behaviour description |
| Linked ribbon of N - 1 segments | Provisional | Not checked | behaviour description |
| Sentinel coordinates kept, depth test less-or-equal, last coincident face wins | Provisional | Provisional | behaviour description |
| Split-body rows name the body texture in the `tex` columns | Confirmed | Provisional | content structure; reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03 |
| `racetex` textures the whole body of a full model | Provisional | Provisional | content structure; reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03 |
| Body models whose skins name no texture | Confirmed | Confirmed | content structure |
| BWM header, tables and size formula | Confirmed | Not checked | content structure; synthetic round-trip tests in `cotoroid-formats`; reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03 |
| Walkable faces come first; adjacency rows equal walkable faces | Confirmed | Not checked | content structure |
| AABB plane word is a single-bit mask | Confirmed | Not checked | content structure |
| Edge transition is a LYT room index | Provisional | Not checked | reference engine xoreos 6774724d, KotOR.js 002dfe03 |
| Door hook layout and quaternion order | Provisional | Not checked | reference engine KotOR.js 002dfe03 |
| LYT and VIS text structure | Confirmed | Not checked | content structure |
| Rooms that only a room without a floor lists are drawn | Not checked | Provisional (one area) | original saves (screenshots) |
| Original engine's tolerance for malformed LYT or VIS | Unknown | Unknown | — |

## In Cotoroid

- Model reader and its limits: [specs/formats/mdl-mdx.md](../../../specs/formats/mdl-mdx.md). The reader keeps unknown controller ids raw.
- Walkmesh reader and the validation reported on load: [specs/formats/walkmesh.md](../../../specs/formats/walkmesh.md). Cotoroid does not assume walkable-first and reads the walkable set from the install's `surfacemat` table.
- LYT and VIS readers: [specs/formats/lyt-vis.md](../../../specs/formats/lyt-vis.md). Cotoroid is stricter than any reference engine on token counts and more tolerant on tabs and blank lines.
- Cotoroid draws no face whose texture coordinate addresses no texel, which departs from the original's draw-everything behaviour. This was a deliberate choice; see [ADR-0004](../../adr/0004-asset-cache-format.md) section 43. The visible result matches wherever a good twin face exists.
- A body without a texture name is converted with the first texture the appearance table has for it, and each creature is then shown with its own row's `racetex`; see [ADR-0004](../../adr/0004-asset-cache-format.md) section 44.
- Engine differences between the games are `GameTraits` fields ([specs/games.md](../../../specs/games.md)); the model layout is not one, because it is read from each model's engine tag.

## Open questions

- (KotOR I) What does a given world-vertical emitter look like in play (ground ring, flash, splash, smoke)?
- (KotOR I) What is the original's animation clock in physical time, and how are pair-specific blend lengths chosen? Clip weights and phases are described in [../presentation/animation.md](../presentation/animation.md); event times are authored data, and whether each event is a hit is not established.
- (KotOR I) What do the four walkmesh use-hook triples mean, and what is the unknown header word at offset 0x6C?
- (KotOR I) Does the original's AABB tree cover every face, and what does the plane word encode exactly?
- (KotOR I) Are door-state walkmeshes other than state 0 ever used?
- (KotOR I) Is the LYT door-hook quaternion order x, y, z, w?
- (KotOR I) How does the original engine react to malformed LYT or VIS files?
- (KotOR II) Does the KotOR II model layout match the reference engines on real KotOR II models?
- (KotOR II) Do `Linked` ribbons and the width stand-in for a missing height behave as in KotOR I? What does a given world-vertical emitter look like in play?
- (KotOR II) By what rule does the original draw a room that only the sky's room lists?
- (KotOR II) Do KotOR II walkmeshes, LYT and VIS files have the same layout, including door states?
