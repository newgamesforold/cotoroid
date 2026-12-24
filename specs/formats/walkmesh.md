# BWM V1.0 (walkmeshes: WOK, PWK, DWK)

Implementation: `crates/cotoroid-formats/src/walkmesh.rs` (the module is called `walkmesh`, not `bwm`). The draft decisions below were written before any real file was read; "Decisions as implemented" at the end lists where the code differs, and the code and its tests are authoritative.

A walkmesh is a triangle soup with extra tables used for walking, collision and room-to-room travel. Three resource types share the one binary format:

| Resource | Type id (xoreos `src/aurora/types.h`) | File name | Walkmesh `type` field | Content |
|---|---|---|---|---|
| WOK | 2016 (L85) | the room's model name, one per room: xoreos `Pathfinding::addRoom` loads `room->getResRef()` (`pathfinding.cpp` L50), KotOR.js `ModuleRoom.loadWalkmesh(roomName)` (`ModuleRoom.ts` L347, L371) | 1 | area (room) walkmesh in area coordinates, with AABB tree, adjacency, edges, perimeters |
| PWK | 2053 (L119) | the placeable's model name: KotOR.js `ModulePlaceable.ts` L673 | 0 | object-local collision mesh |
| DWK | 2052 (L118) | the door's model name **plus `0`**: xoreos `ObjectWalkmesh` (`objectwalkmesh.cpp` L50-53), KotOR.js `ModuleDoor.ts` L1005 | 0 | object-local door blocking mesh |

This spec was written from reference sources only. No real BWM file was opened. Real-file facts are in the last section.

## References

Commits confirmed with `git -C <tools>/<dir> rev-parse --short HEAD` (read-only):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d` | `src/engines/kotorbase/path/walkmeshloader.cpp` (the BWM reader), `pathfinding.cpp`, `objectwalkmesh.cpp`, `doorwalkmesh.cpp`; `src/engines/kotorbase/module.cpp` (`loadSurfaceTypes`), `src/engines/aurora/pathfinding.cpp` (`faceWalkable`, `surfaceWalkable`); `src/graphics/aurora/walkmesh.cpp` (debug rendering only) |
| reone (GPL-3.0) | `9417f636` | `src/libs/graphics/format/bwmreader.cpp`, `include/reone/graphics/format/bwmreader.h`, `src/libs/graphics/walkmesh.cpp`, `include/reone/graphics/walkmesh.h`, `src/libs/game/surfaces.cpp`, `src/libs/resource/provider/walkmeshes.cpp`, test `test/graphics/format/bwmreader.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/odyssey/OdysseyWalkMesh.ts` (reader L301-395, writer L1157-1346), `WalkmeshEdge.ts`, `WalkmeshPerimeter.ts`, `src/enums/odyssey/OdysseyWalkMeshType.ts`, `src/engine/SurfaceMaterial.ts`, `src/module/ModuleRoom.ts`, `ModuleDoor.ts`, `ModulePlaceable.ts` |
| PyKotor (oracle only, licence unclear) | `5b7fb9c6` | `Libraries/PyKotor/src/pykotor/resource/formats/bwm/io_bwm.py`, `bwm_data.py`, `common/geometry.py` (`SurfaceMaterial`, `Face`) |

PyKotor was read for behaviour only; nothing from it is reproduced. Its test fixture `tests/files/test.wok` was **not** opened (provenance unknown, may derive from game content). Names of the header fields below are the ones used by the references; where a name is a guess it is marked.

## Header (136 = 0x88 bytes, WOK; see "Type 0" for PWK/DWK)

All integers little-endian, floats IEEE-754 binary32.

| Offset | Size | Field | Evidence |
|---|---|---|---|
| 0x00 | 4 | signature `BWM ` | xoreos `walkmeshloader.cpp` L73; reone `bwmreader.cpp` L28 (8-byte compare of `BWM V1.0`); KotOR.js `readHeader` L493 (not checked); PyKotor `io_bwm.py` L81 |
| 0x04 | 4 | version `V1.0` | xoreos L74; reone L28; PyKotor L85 |
| 0x08 | 4 | walkmesh type u32: 1 = area (WOK), 0 = placeable/door | reone `bwmreader.h` L40-43 (`PWK_DWK = 0, WOK = 1`); KotOR.js `OdysseyWalkMeshType` (`NONE = 0, AABB = 1`); PyKotor `bwm_data.py` L19-21 (`PlaceableOrDoor = 0, AreaModel = 1`) |
| 0x0C | 12 | relative use hook 1 (3 x f32) | reone L32 and its test comments; PyKotor L90 |
| 0x18 | 12 | relative use hook 2 | reone L33; PyKotor L91 |
| 0x24 | 12 | absolute use hook 1 | reone L34; PyKotor L92 |
| 0x30 | 12 | absolute use hook 2 | reone L35; PyKotor L93 |
| 0x3C | 12 | position (3 x f32) | reone L37; KotOR.js L497; PyKotor L94 |
| 0x48 | 4 | vertex count V | xoreos L79; reone L40; KotOR.js L498 |
| 0x4C | 4 | vertex table offset | xoreos L83 |
| 0x50 | 4 | face count F | xoreos L84; reone L46 |
| 0x54 | 4 | face index table offset (3 x u32 per face) | xoreos L85 |
| 0x58 | 4 | material (walk type) table offset (u32 per face) | xoreos L86 (`faceTypeOffset`) |
| 0x5C | 4 | normal table offset (3 x f32 per face) | reone L49; KotOR.js L503 (xoreos skips it, L87) |
| 0x60 | 4 | planar distance table offset (f32 per face) | reone L50; KotOR.js L504 (the name there is "face plane coefficients"; xoreos skips it) |
| 0x64 | 4 | AABB node count K | xoreos L88; reone L53 |
| 0x68 | 4 | AABB table offset | xoreos L89; reone L54 |
| 0x6C | 4 | **unknown u32** | skipped by xoreos (L90), reone (L56), PyKotor (L106); KotOR.js `unknownEntry` (L507) writes 0 (L1231); PyKotor writes 0 (L286) |
| 0x70 | 4 | adjacency count W (rows, one per **walkable** face) | xoreos L91 (`faceAdjCount`); reone L58; PyKotor writer L287 |
| 0x74 | 4 | adjacency table offset | xoreos L92 |
| 0x78 | 4 | edge count M | xoreos L93 (it calls them `perimEdgesCount`); reone L60; PyKotor L109 |
| 0x7C | 4 | edge table offset | xoreos L94; reone L61; PyKotor L110 |
| 0x80 | 4 | perimeter count P | reone L62; KotOR.js L512 (xoreos does not read the last two fields) |
| 0x84 | 4 | perimeter table offset | reone L63; KotOR.js L513 |
| 0x88 | | end of header | KotOR.js writer `header_size = 136` (L1164); PyKotor writer `HEADER_SIZE = 136`, `vertex_offset = 136` (L158, L194) |

Layout checks that hold in every reader: signature + version = 8 bytes, type = 4 (offset 8), four hook triples + position = 5 x 12 = 60 bytes (offsets 12 to 71), then the 16 u32 fields (offsets 72 to 135). xoreos skips "64 bytes" after the version, which is the 4-byte type, the 48 bytes of hooks and the 12-byte position (`walkmeshloader.cpp` L65-71 comment and L77).

The hooks are only meaningful for type 0 as "where to stand to use the object", relative to the object and absolute in the area; **no reference uses any of the four triples** (KotOR.js stores them as 48 reserved bytes, `reserved: readBytes(48)`, L496, and writes zeros, L1204). Their semantic is therefore unverified (open question 2).

### Table layout (element sizes)

| Table | Count | Element | Size | Indexed over |
|---|---|---|---|---|
| vertices | V | `f32 x, y, z` | 12 | |
| face indices | F | `u32 a, b, c` (indices into vertices) | 12 | all faces |
| materials | F | `u32` surface material id | 4 | all faces |
| normals | F | `f32 x, y, z` | 12 | all faces |
| planar distances | F | `f32 d` | 4 | all faces |
| AABB nodes | K | see below | 44 | tree nodes |
| adjacency | W | `i32 e0, e1, e2` | 12 | **walkable faces only**, in face order |
| edges | M | `i32 index, i32 transition` | 8 | boundary edges of walkable faces |
| perimeters | P | `u32 end` | 4 | boundary loops |

Face-indexed arrays (indices, materials, normals, planar distances) have exactly F entries; there is no separate count field for them, only F at 0x50 (reone `loadMaterials`, `loadNormals` loop over `_numFaces`, L116-134; KotOR.js L325-338).

**Normal and planar distance.** `n = normalize((v3 - v2) x (v1 - v2))` (KotOR.js `rebuild` L823-826), identical to PyKotor `Face.normal` (`geometry.py` L1126-1133: `(v2-v1) x (v3-v2)`). `d = -dot(n, v1)` (KotOR.js L827; PyKotor `planar_distance`, `geometry.py` L1148). Winding is the usual counter-clockwise for an upward normal; `n` stored in the file is what readers use.

**Face index (u32 vs i32).** xoreos, reone and PyKotor read u32; KotOR.js reads `Int32` (L314). A value above `i32::MAX` is invalid either way.

### AABB node (44 bytes)

| Offset | Size | Field | Evidence |
|---|---|---|---|
| 0 | 12 | bounding box min x, y, z | reone L146 (6 floats: min then max); xoreos L224-228; KotOR.js L475-478 |
| 12 | 12 | bounding box max x, y, z | same |
| 24 | 4 | face index, i32; **-1 = branch**, >= 0 leaf | xoreos L229, L236 (`relatedFace >= 0` leaf); reone L147, L161 (`!= -1` leaf); KotOR.js L479 |
| 28 | 4 | unknown u32; both writers store **4** | xoreos `skip(4)` L230; reone `skipBytes(4)` L148; KotOR.js `unknownFixedAt4` L481, writer L1055; PyKotor writer L234 |
| 32 | 4 | most significant plane | read and ignored by xoreos (L231), reone (L149); KotOR.js L482 |
| 36 | 4 | left child node index | xoreos L232; reone L150; KotOR.js L483 |
| 40 | 4 | right child node index | xoreos L233; reone L151; KotOR.js L484 |

Child values are **node indices** into the AABB table, not byte offsets: reone `aabbs[childIdx1]` (L166-167); xoreos multiplies by 44 itself (`leftOffset * AABBNodeSize + AABBsOffset`, L241-244, despite the name `Offset`); KotOR.js `aabbNodes[leftNodeOffset]` (L195-196). The root is node 0 (reone L170, KotOR.js L206, xoreos passes `AABBsOffset` L109). Both known writers emit nodes in depth-first pre-order with the left child directly after its parent (KotOR.js `flatten` L1042-1064; PyKotor `_aabbs_rec`/writer L214-219, L236-243), so every child index is greater than its parent's. Leaves: KotOR.js writes -1 for both children (L1044-1045), PyKotor writes `0xFFFFFFFF`; no reader looks at leaf children.

Most-significant-plane values seen in sources: KotOR.js writes 0 everywhere (L1002, L1024); PyKotor writes `split_axis + 1` (1 = X, 2 = Y, 3 = Z) for branches and 0 for leaves (`bwm_data.py` L172, L214), and its enum also lists negative values -1..-3 (L602-609) that its writer could not pack as unsigned. The real encoding is unverified (open question 3).

The tree's leaves are faces. Whether the real tree covers all faces or only walkable ones is unverified: KotOR.js's builder covers **all** faces with walkable ones first (L1030-1037), PyKotor's covers `self.faces`, all faces.

### Adjacency (12 bytes per walkable face)

`adjacency[w]` describes the w-th walkable face, **w counted in face order** (not the face index): xoreos collects `_walkableFaces` in face order while reading materials (`walkmeshloader.cpp` L128-133) and maps row `a` to `_walkableFaces[a]` (L162-168); KotOR.js assigns `walkIdx = walkableFaces.push(face) - 1` in face order (`OdysseyWalkMesh.ts` L97-99). Each of the three values is for the edges `a-b`, `b-c`, `c-a` of that face, in that order (KotOR.js `getEdgeVertices` L856-860; PyKotor `adjacencies` L360-362).

Value semantic: `-1` means "no walkable neighbour across this edge" (the edge then appears in the edge table); `v >= 0` means neighbour face index `v / 3` (index into **all** faces) and, on that neighbour, edge `v % 3` (xoreos `(edge + (2 - edge % 3)) / 3` = `edge / 3`, `walkmeshloader.cpp` L167; KotOR.js L360-373 `floor(adj / 3)`; PyKotor writer `faces.index(adj.face) * 3 + adj.edge` L251). xoreos tests `edge < UINT32_MAX` (L166) so any negative other than -1 is treated as a valid edge; KotOR.js tests `>= 0`. Adjacency should be symmetric (if face A's edge i names `B*3 + j`, face B's edge j names `A*3 + i`); no reader checks it.

### Edges (8 bytes) and perimeters (4 bytes)

An edge entry is `(edge_index, transition)`:

* `edge_index = face_index * 3 + side` with `face_index` over **all faces** and `side` 0, 1, 2 for `a-b`, `b-c`, `c-a` (KotOR.js L112-114 and L379-385; PyKotor reader L143-144; xoreos `getFaceFromEdge` `pathfinding.cpp` L112 and `edge % 3` L86-91).
* `transition` is `-1` (read as `u32` `0xFFFFFFFF` by xoreos, `pathfinding.cpp` L67; PyKotor L142) for an ordinary boundary, otherwise the **index of the adjacent room in the area's LYT room order**: xoreos uses it as an index into the per-room tables created in LYT order (`area.cpp` L424-427 adds rooms in layout order, `pathfinding.cpp` L72-76), and KotOR.js re-sorts rooms by the layout because that matches the walkmesh transition index numbers (`ModuleArea.ts` L1260). See `lyt-vis.md`.

xoreos pairs a room's transition edge with an edge of the neighbour's table whose transition names back the first room and whose two vertices coincide in x and y (`connectRooms`, `pathfinding.cpp` L60-106). Edges are grouped by perimeter loop in file order.

The perimeter table holds cumulative end counts: perimeter k covers edges `[end_{k-1}, end_k)` with `end_{-1} = 0`. Writers: KotOR.js running total after adding each loop's edge count (L1338-1343); PyKotor `edges.index(edge) + 1` for the final edge of each loop (L263), the same numbers. Readers: xoreos ignores the table, reone ignores it, KotOR.js stores the raw value (L388-392) and rebuilds loops from edges itself.

### Size formula and canonical layout

```
header                          136
vertices                        12 V
face indices                    12 F
materials                        4 F
normals                         12 F
planar distances                 4 F
AABB nodes                      44 K
adjacency                       12 W
edges                            8 M
perimeters                       4 P
file size (canonical)  = 136 + 12V + 32F + 44K + 12W + 8M + 4P   (12+4+12+4 = 32)
```

Both writers lay the tables out contiguously, in the order shown, starting at 136 (KotOR.js L1164-1193; PyKotor L194-265). Whether the original game files use the same order and no padding is unverified (open question 4). A reader must use the header offsets and not assume this order.

## Which tables are over all faces and in what order

* Over all F faces: face indices, materials, normals, planar distances. AABB leaves refer to face indices in this order.
* Over walkable faces only: adjacency (count W). The walkable set is decided by the **material** of each face through the surface-material table (below).
* **No reader reorders faces.** xoreos, reone, KotOR.js use the file's face order; adjacency rows are matched to walkable faces by counting, so the layout works whether or not walkable faces come first.
* **Walkable-first is a writer convention**: PyKotor's writer emits `walkable + unwalkable` (`io_bwm.py` L189-191) and writes adjacency for the walkable list in that order (L247). KotOR.js's AABB builder sorts walkable face indices first for tree construction (L1030-1037) but leaves the face array order alone. If real files have all walkable faces first, then `walkable face w` equals `face w`; whether they do is open question 5. Our reader must **not** assume it.

## Surface materials

The material id (u32 per face) indexes the game's `surfacemat.2da`. In the three engines the properties come from that 2DA, not from code:

| Engine | Source of "walkable" |
|---|---|
| xoreos | `Module::loadSurfaceTypes`: column `Walk` of `surfacemat` (`module.cpp` L307-315) |
| reone | `Surfaces::init`: columns `label`, `walk`, `walkcheck`, `lineofsight`, `grass`, `sound` (`surfaces.cpp` L29-44); `isWalkable` throws for an out-of-range index (L46-51) |
| KotOR.js | `SurfaceMaterial.From2DA` (`SurfaceMaterial.ts` L21-31: `walk`, `walkcheck`, `lineofsight`, `grass`, `sound`, `name`, `label`); `OdysseyWalkMesh.Init` L668-674; an id outside the table is warned about and then dereferenced (`OdysseyWalkMesh.ts` L88-94: `face.surfacemat.lineOfSight` throws) |

PyKotor is the only reference with a hard-coded table (oracle, `common/geometry.py` L1037-1091; comment: "as according to surfacemat.2da"):

| Id | Name | Walkable in PyKotor |
|---|---|---|
| 0 | UNDEFINED | no |
| 1 | DIRT | yes |
| 2 | OBSCURING | no |
| 3 | GRASS | yes |
| 4 | STONE | yes |
| 5 | WOOD | yes |
| 6 | WATER | yes |
| 7 | NON_WALK | no |
| 8 | TRANSPARENT | no |
| 9 | CARPET | yes |
| 10 | METAL | yes |
| 11 | PUDDLES | yes |
| 12 | SWAMP | yes |
| 13 | MUD | yes |
| 14 | LEAVES | yes |
| 15 | LAVA | no |
| 16 | BOTTOMLESS_PIT | no |
| 17 | DEEP_WATER | no |
| 18 | DOOR | yes |
| 19 | NON_WALK_GRASS | no |
| 20-29 | placeholders (`SURFACE_MATERIAL_20` ...) | no |
| 30 | TRIGGER | yes |

This table is **not** adopted. Cotoroid's `Bwm` keeps the raw `u32` and the walkable decision is made by a caller that holds the installation's `surfacemat.2da` (data-driven, rule 7). The table above is useful only as a cross-check for T1 (open question 6).

## Type 0 (PWK / DWK) versus type 1 (WOK)

| Aspect | Type 0 | Type 1 |
|---|---|---|
| Coordinate frame | object-local; engines place it with the object's transform (xoreos `ObjectWalkmesh::load`: translate by position then rotate by axis-angle with the angle in degrees, `objectwalkmesh.cpp` L57-63; KotOR.js rotates by Euler and translates, `ModuleArea.ts` L1824-1826) | area/world coordinates; xoreos loads it with an identity transform (`pathfinding.cpp` L50) and KotOR.js adds only `z += 0.001` (`ModuleRoom.ts` L350) |
| AABB tree | not used: reone tests every face for placeable and door walkmeshes (`walkmesh.cpp` L36-48); xoreos uses a tree only if `AABBCount > 0` (L108-109) | used for raycasts and "which room is this point in" (xoreos `getRoomAt` tests the root box, `pathfinding.cpp` L115-127) |
| Adjacency / edges / perimeters | reone does not read them for type 0 (`bwmreader.cpp` L52-64); xoreos, KotOR.js and PyKotor read them if the counts are non-zero | read |
| Header fields after planar distances (0x64..0x87) | reone reads them only for type 1; the reone type 0 unit test stops at 0x60 (`test/graphics/format/bwmreader.cpp` L27-62, which also omits the face count, so that test layout is not trustworthy) | read |
| Doors | xoreos `DoorWalkmesh` reports an empty mesh while the door is open (`doorwalkmesh.cpp` L38-72) | n/a |

xoreos reads PWK/DWK with the same loader as WOK, which skips 64 bytes and reads the same 16 header fields (`walkmeshloader.cpp` L77-94). Taken together with KotOR.js and PyKotor, this suggests the 136-byte header is present for all three resource types; reone's type-conditional read is also consistent with all fields being present but zero. This is an inference, not an observation (open question 1).

## Validation in the references

Essentially none.

* xoreos: wraps the whole load in a `try`; read failures (`readChecked`, seeks past the end) are logged as a warning and the walkmesh stays partly filled because tables are appended to shared vectors as they are read (L110-112). No check of vertex indices (`prevVertexCount + index`, L149-151), of the walkable row count (`_walkableFaces[a]` can run off the end, L167), or of AABB recursion depth (a child index cycle recurses without bound, L241-247).
* reone: a vertex count of 0 returns early with no walkmesh (L41-43); otherwise `_vertices[3 * indices[k]]` is read with no range check (L81-83), `aabbs[childIdx]` likewise (L166-167), and `aabbs[0]` is dereferenced even when K = 0 (L170).
* KotOR.js: no checks; an unknown surface id throws a `TypeError` (L92); out-of-range reads are whatever `BinaryReader` does.
* PyKotor: `BWMType(...)` and `SurfaceMaterial(...)` raise `ValueError` for unknown enum values (io_bwm.py L89, L131); `vertices[i1]` raises `IndexError` for a bad index (L124).

## Where the references disagree

| Topic | xoreos | reone | KotOR.js | PyKotor (oracle) |
|---|---|---|---|---|
| Table at 0x78 | "perimeter edges": `(edge, room)` pairs into a map, later entries win | read in header, never loaded | edges, `Map` keyed by index, later entries win | edges |
| Table at 0x80 | not read | read in header, never loaded | raw u32 list | read in header, ignored by reader |
| Type values | not checked | enum cast; only `== 1` matters | `== NONE (0)` gates one helper | `BWMType` enum, others raise |
| Early exit on V = 0 | yes (L80-81) | yes | no | no |
| Face index type | u32 | u32 | i32 | u32 |
| Leaf test | `face >= 0` | `face != -1` | face lookup is `undefined` | n/a (reader ignores the tree) |
| Walkable source | `surfacemat.2da` | `surfacemat.2da` | `surfacemat.2da` | hard-coded enum |
| Material id out of range | treated as **not walkable** (`src/engines/aurora/pathfinding.cpp` L584-596) | throws (`surfaces.cpp` L47-49) | warns then `TypeError` | `ValueError` |
| Adjacency negative other than -1 | treated as valid | n/a | ignored (`>= 0` only) | n/a |
| MSP values written | n/a | n/a | 0 | 1 to 3 on branches |
| Perimeters meaning | n/a | n/a | cumulative end counts (writer) | cumulative end counts (writer) |

Disagreements that matter for parsing: none change the byte layout. They matter for **validation** (bad indices crash or are silently accepted elsewhere), for the leaf test, and for how the adjacency rows are mapped (by counting walkable faces in face order).

## Decisions for cotoroid-formats

Reader: `Bwm::parse(&[u8]) -> Result<(Bwm, Vec<Diagnostic>), BwmError>`; no `unsafe`, no panics, no allocation sized from an unchecked count. Input cap 64 MiB.

Layout:

* Require signature `BWM ` and version `V1.0`; anything else is an error (`UnsupportedVersion`).
* `type` must be 0 or 1 (error `UnknownWalkmeshType` otherwise). The resource type (WOK/PWK/DWK) is passed in by the caller; a mismatch with the header type is a diagnostic, not an error.
* Header: require 136 bytes for type 1. For type 0 require at least 100 bytes (through the planar-distance offset at 0x60) and read the remaining fields only if the input has 136 bytes; if shorter, AABB/adjacency/edge/perimeter counts are taken as 0. Diagnostic `ShortTypeZeroHeader`. (This follows reone's conditional read; relax or tighten after T1.)
* V = 0: accepted only with F = 0; an empty mesh (all tables empty). V = 0 with F > 0 is an error.
* Keep the three hook triples, the position, and the two unknown u32 fields (header 0x6C and each AABB node's field at +28) as raw values for round trip.

Limits (checked in `u64` before any allocation, in this order): file size <= 64 MiB; V <= 4,194,304; F <= 4,194,304; K <= 2 F + 1 (a binary tree with F leaves has 2F - 1 nodes; allow slack); W <= F; M <= 3 W; P <= M. Each table `offset + count * element_size` must be <= file length; otherwise `TableOutOfRange { table }`. Table offsets below 136 are an error. Overlapping tables are a diagnostic (the readers tolerate it; the writer cannot reproduce it).

Rejected (errors), after the extent checks:

* any face index >= V;
* any non-finite coordinate in vertices (NaN or infinity);
* any AABB node with face index >= F that is not -1 (a leaf must name a real face; reone/xoreos would index out of bounds);
* any branch child index >= K, or a child index that is not greater than its parent's index (pre-order is the only layout seen from writers; this also rules out cycles); depth over 256;
* any adjacency value that is neither -1 nor `3f + s` with `f < F` and `s < 3`;
* any edge index with `index / 3 >= F` or negative;
* any perimeter list that is not non-decreasing or whose last value is greater than M.

Reported (diagnostics, mesh still returned), with counts and the first few offending indices:

* unknown u32 at 0x6C non-zero; AABB unknown field not 4; most-significant-plane values (histogram);
* normals not unit length (tolerance 1e-3) or not matching the vertices' cross product; planar distance not equal to `-dot(n, v1)` (tolerance 1e-3 relative to the mesh extent); degenerate (zero-area) faces;
* adjacency asymmetric; adjacency to itself; adjacency row count W differing from the number of walkable faces (needs the surface table: checked by the layer that has it); adjacency pointing at a non-walkable face;
* an edge entry for a non-walkable face (also needs the surface table); an edge also listed as a neighbour in adjacency; duplicate edge indices; a walkable boundary edge (adjacency -1) with no edge entry;
* AABB: leaves not covering every face exactly once (count faces with no leaf, faces with several); a leaf box not containing its triangle; a parent box not containing both children's; unreachable nodes; a tree present on a type 0 mesh;
* last perimeter end not equal to M; tables not in the canonical order or with gaps/padding (so `canonical = false`);
* transition values: `-1` accepted; others are kept raw. They are checked against the LYT room count by the area loader, not here.

Materials: kept as raw `u32`. Interpretation (walkable, walkcheck, line of sight, grass) comes from a `SurfaceMat` view built from the installation's `surfacemat.2da`; a face whose material id is outside that table is a hard error **at that layer** (as reone), not in the parser. The walkable-face ordinal list is built from that view in face order; adjacency rows are paired to it by position.

Writer: canonical layout (header 136, tables contiguous in the order above, no padding). Round-trip guarantee: `parse(write(m)) == m`; byte identity only for files whose `canonical` flag is true.

Fuzz target and proptest generators produce syntactically valid headers with random counts/offsets to exercise the extent checks.

## Open questions

The use-hook question (2) concerns the approach position and is open.

Status: questions 1 to 6, 8 and 9 are answered by the scan of the reference installs (see "Real files"); 7 and 10 are not (the transition indices were not cross-checked against the room count of each module's LYT, and only the `<model>0` door files were looked at). Question 9: normals and planar distances agree with the vertices within 1e-3 for every face with area; bit-exactness was not tested.

1. Is the 136-byte header present in PWK and DWK files? Are their AABB, adjacency, edge and perimeter counts zero? (T1)
2. What do the use hooks contain in DWK/PWK (relative vs absolute), and are they zero in WOK? What is the unknown u32 at 0x6C (always 0?).
3. Real values of the AABB "most significant plane" (0..3? flags 1, 2, 4, ...? signed?), the unknown AABB field (always 4?), and the child fields of leaves (-1?).
4. Do the original files lay tables out in KotOR.js/PyKotor order with no padding? What is the observed `canonical` ratio?
5. Are walkable faces always first in WOK face order? Does the AABB tree cover all faces or only walkable ones?
6. Does a KotOR I install's `surfacemat.2da` agree with the PyKotor walkable set above? How many rows (ids up to 30?).
7. Is `transition` always `-1` or a valid LYT room index? Are there WOK files whose room is not in the LYT?
8. Are adjacency pairs always symmetric in original files? Are there faces with area 0?
9. Are the normal and planar-distance values exactly reproducible from the vertices (bit-exact) or only approximate?
10. Door states: DWK files other than `<model>0` (the references load only `0`).

## Real files (structure observed)

Observed with `formats scan --profile <p> --all-modules` (which resolves the profile's own `surfacemat.2da` and runs the walkable-aware checks), a structure probe over every walkmesh in the vanilla install, and the PyKotor cross-check (counts only). All walkmeshes of both installs are in chitin, plus Override files in K1CP; module capsules hold none.

| | k1-vanilla | k1-patched |
|---|---|---|
| WOK | 1,202 (222 are 136-byte files with no vertices or faces; 980 have faces; 189,588 faces) | 1,210 (+8 in Override) |
| PWK | 196 (74 are 136-byte files with no faces; 122 have faces; 765 faces) | 197 (+1 in Override) |
| DWK | 156 (all have faces; 976 faces) | 156 |
| Parse failures | 0 | 0 |
| Header length | **136 bytes in all three types** (PWK and DWK too) | same |
| Header type field | 1 in every WOK, 0 in every PWK and DWK | same |
| Byte-exact after `Walkmesh::parse` + `to_bytes` | WOK 1,202 of 1,202; PWK 196 of 196; DWK 156 of 156 | WOK 1,210 of 1,210; PWK 197 of 197; DWK 156 of 156 |
| Tables contiguous, in the order of the layout above, no padding | yes, in every file | same |
| PyKotor oracle (face count, type field; for WOK also walkable faces against adjacency rows) | WOK 1,202 of 1,202, PWK 196 of 196, DWK 156 of 156 agree | WOK 1,210, PWK 197, DWK 156 agree |

Layout facts that the draft left open:

* **Offsets of empty tables.** In a WOK an empty table has the running position as its offset (136 for an empty file). In PWK and DWK the four trailing tables (AABB, adjacency, edges, perimeters) are always empty and always have offset **0**; the vertex, face, material, normal and planar tables of an empty PWK have offset 136. The writer reproduces both (type 0: offset 0 for empty trailing tables).
* **Unknown u32 at 0x6C**: 0 in every PWK and DWK; in WOK 1,173 files have 0 and 29 have another value (19 distinct values; several are float bit patterns such as `0x3F800000`, and `0xFFFFFFFF` occurs 7 times). It looks like uninitialised or unrelated data. Kept verbatim.
* **Use hooks**: all zero in every WOK; non-zero in all 156 DWK and in 119 of the 122 PWK that have faces. **Position**: non-zero in 973 of the 980 WOK that have faces (zero in 7).
* **AABB tree** (all 980 WOK with faces): the unknown field is **4 in every one of 378,136 nodes**; every leaf has both child fields `-1` (189,558 leaves); every branch's "most significant plane" is a single-bit flag, one of 1, 2, 4, 8, 16, 32 (65,984, 67,571, 22,151, 11,565, 12,901 and 8,406 branches), and 0 in leaves (it is a bit mask, not an axis number: the PyKotor enumeration 1 to 3 does not match); nodes are in depth-first pre-order with the left child always the next node and every child index greater than its parent's; the maximum depth is 14; the node count is `2 F - 1` (a leaf per face, internal nodes `F - 1`) in 979 of 980 files, the exception being a file whose tree leaves 30 faces uncovered. PWK and DWK have no tree.
* **Faces are walkable-first**: in all 980 WOK with faces the walkable faces (by the profile's `surfacemat.2da`) are the first faces of the file, and the number of adjacency rows equals the number of walkable faces (980 of 980). The reader still does not assume it.
* **surfacemat.2da** has 31 rows in both installs; its `Walk` column is 1 for ids 1, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14, 18 and 30, which is exactly the PyKotor table in this document. Material ids used: WOK 1 to 11, 13, 17, 19; DWK 1, 2, 7; PWK 1, 7. No face has an id outside the table (`unknown-materials` is 0 everywhere).
* **Normals and planar distances**: in every WOK and DWK face with area the stored normal is a unit vector in the direction of `(c - b) x (a - b)` and the planar distance is `-dot(n, a)` within 1e-3. **PWK stores no normals**: all 765 normals (and planar distances) are zero; the validation exempts type 0 meshes from the zero-normal check.
* **Edges and transitions**: 969 of 980 WOK have edges and perimeters; the other 11 have neither. Transition values: 50 distinct, from -1 to 48.

Validation results (`Walkmesh::validate_with`, number of **meshes** failing each check; identical in both profiles, so the 9 K1CP Override walkmeshes are clean):

| Check | WOK | PWK | DWK |
|---|---|---|---|
| `degenerate-faces` (repeated index or zero area; 112 zero-area faces and 3 faces with a repeated index in all) | 45 | 0 | 0 |
| `aabb-leaf-box-misses-face` (a leaf's box does not contain its triangle by more than 1e-3; the worst overshoot is 0.73) | 24 | 0 | 0 |
| `aabb-faces-uncovered` | 1 | 0 | 0 |
| `adjacency-asymmetric` | 1 | 0 | 0 |
| every other check (non-finite, vertex indices, normals, planar distances, adjacency range, rows versus walkable faces, adjacency to unwalkable or to self, edge range / duplicates / on unwalkable / with neighbour / missing for a boundary, perimeter order and end, AABB shared / deep / unreachable / child range / child order / bad face value, unknown materials) | 0 | 0 | 0 |

## Decisions as implemented

Differences from the draft decisions above:

* **Parse is structural.** `Walkmesh::parse` checks the signature, version, type field (0 or 1), the counts against the limits and every table's extent in `u64` against the input before allocating; it does **not** reject out-of-range indices. Content checks are `Walkmesh::validate()` (mesh alone) and `validate_with(walkable)` (adds the checks that need the surface table); `parse_checked` rejects a mesh whose indices are unsafe to follow (vertex indices, adjacency values, edge indices, AABB leaf faces and children, non-finite numbers, shared or too deep AABB nodes). The AABB walk is iterative.
* **Header**: 136 bytes are required for every type (the draft allowed a shorter type 0 header; no real file has one). Counts are limited per table (2^22 vertices and faces, 3 * 2^22 elsewhere) without the draft's relational limits (`K <= 2F + 1`, `W <= F`, ...), because the extent check already bounds the allocation by the input size; those relations are reported by the validators instead.
* **Offsets of empty tables** are not part of the model; the writer derives them (above).
* **Model**: `Walkmesh { kind, use_hooks, position, header_unknown, vertices, faces, materials, normals, planar_distances, aabb, adjacency, edges, perimeters }` with raw `f32` and integers as stored; `kind` is the header type (`Object` for 0, `Area` for 1), the resource type (WOK, PWK, DWK) is the caller's business.
* Walkable-first is reported (`walkable-faces-not-first`), not assumed.
* Fuzz target `bwm`; proptests for no-panic on arbitrary bytes, on mutated valid files and for `write` / `parse` round trips.
