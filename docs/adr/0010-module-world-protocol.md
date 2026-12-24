# ADR 0010: Module world and protocol v2

- **Title:** Module worlds in the core, the integer walkmesh, and protocol v2
- **Status:** Accepted; amended by ADR-0012 (protocol v3: script events, `EntityDestroyed`, trigger crossings, `RejectReason::NotCommandable`; ADR-0012 amendment 1: protocol v4, `AnimationStarted`); amended 2026-10-22 by an additive `EntityDescriptor::head` (section 5; added within v3, carried unchanged by v4); amended 2026-10-22 by ADR-0013 to ADR-0015 (the amendment section at the end: protocol v5, `Locomotion`, the control view; implemented); amended 2026-10-22 by ADR-0018 (Amendment 3: protocol v6, the dialogue view in the snapshot, dialogue commands and events; implemented) Amended 2026-10-23 by ADR-0028: protocol v10 additions for Force powers (`CastStarted`, `CastCompleted`, `CastFailed`, `CastFailure`, `ScriptHook::SpellCastAt`, `ScriptSource::Spell`, `SteerStopReason::Cast`).
- **Protocol history:** v14 ADR-0032 (audio playback); v15 ADR-0033 (actor staging); v16 ADR-0034 (faithful lip sync); v17 ADR-0036 (combat reactions); v18 ADR-0035 (playtest queries and observation).
- **Date:** 2026-10-22
- **Amends:** ADR-0006 (defines the fixed-point unit of orientations, as ADR-0006 "Follow-ups" required). Builds on ADR-0001, ADR-0004 and ADR-0007.

## Context

The Phase 1 milestone: load the first module into the core, place every GIT object, spawn the player at the module entry and walk it in Godot with click-to-move, with movement, height, collision and pathfinding decided by the core on its own integer walkmesh (`docs/PLAN.md` §7).

Protocol v1 (`cotoroid-protocol`) carried only positions and targets of anonymous entities. A frontend that draws a module needs more: what each entity is, which way it faces, which model to show, where the rooms are, and debug geometry. The protocol is a shared contract (AGENTS.md rule 9, ADR-0001 decision 9), so the additions are decided here. ADR-0006 left the unit of orientations open until "the first change that stores an orientation in core state"; this is that change.

The facts this ADR rests on (counts only, from a KotOR I install; `specs/module-loading.md` has the details):

- WOK vertices are already in area space. For every room of the first module the room's layout (LYT) position lies inside its WOK's bounding box and the origin inside none (14 of 14 rooms with faces, both profiles); room models placed at their layout offset contain their WOK to within 1 mm. Rooms are drawn at their LYT offset, walkmeshes are used as stored.
- The first module: 15 rooms, 1,365 walkmesh faces (540 walkable, 825 non-walkable, 319 of them vertical, 0 degenerate), 593 walkable edges shared exactly, 0 needing a snap, 30 transition edges all matched; 258 GIT objects in vanilla and 260 with K1CP.

## Decision

### 1. Core module world

1. `cotoroid_core::load_module(&ResourceManager, module, seed)` builds a `World` (plus a counts-only `LoadReport` with a provider trace of every resource read). The caller makes the module current first (ADR-0007 layer 2). The chain, the 2DA lookups and the coordinate conventions are specified in `specs/module-loading.md`.
2. **Handles.** Dense, generation 0, in this order: the player (handle 0, at the IFO entry point), then every GIT object in the fixed kind order creatures, doors, placeables, waypoints, triggers, sounds, encounters, stores, cameras, each in GIT list order. The order is part of the contract; it makes handles stable across loads of the same content.
3. **Models.** An entity's model comes from content (template -> 2DA row -> model; `appearance`, `genericdoors`, `placeables`), kept only if an MDL of that name exists in the stack; otherwise `model: None`, counted. Nothing in engine code names a module, area, tag or resref of the game.
4. **Walkmesh** (`cotoroid_core::walkmesh::AreaWalkmesh`), on ADR-0006 integers:
   - vertices quantised once with `quantise_mm`; normals and planes recomputed from integers; the file's AABB trees and adjacency tables are not used;
   - face classes: degenerate (repeated index or zero 3D cross product; counted, never located or pathed), walkable or non-walkable by the content's `surfacemat.2da` (`Walk` column; unknown materials are non-walkable and counted), vertical faces (zero ground area) not located;
   - spatial index: a uniform grid over the ground projection (cells of at least 2 m, at most 1,024 per axis), each cell listing overlapping faces in face order;
   - adjacency: exact equality of the quantised 3D endpoints of a side, then a cross-room snap pass within **10 mm per axis** (closest candidate, ties to lowest face and side); non-manifold edges counted and linked in pairs in face order; boundary and unmatched transition edges counted;
   - point location: exact `Triangle::contains` (closed). **Tie rule:** among walkable faces containing the point, the one whose height there is closest to the caller's height hint, then the lowest face index;
   - height: plane through the three integer vertices in `i128`, rounded to the nearest millimetre, exact halves rounding the height down;
   - pathfinding: A* over walkable face adjacency (cost: ground distance between successive portal entry points, each the point of the portal closest to the previous one; heuristic: straight-line distance; `u64::isqrt`; ties to the lowest face), then the "simple stupid funnel" over the corridor's portals with exact `orient2d` signs (collinear points count as inside the funnel). Paths are the shortest **within their corridor**, not globally (on a synthetic 5x5 grid with a wall the result is within 1 % of the shortest); the property test bounds the asymmetry of the two directions to a factor of 1.5 plus 2 mm per corner. Same mesh and endpoints give the same corners, bit for bit.
   - PWK (placeables) and DWK (doors) are not part of the walkmesh yet.
5. **Movement.** On a walkmesh world a `MoveIntent` plans a path from the entity to the target; the entity walks the corners at its speed (the per-tick budget carries over corners), its height snapped to the walkmesh under it every tick (a point that rounding put off the mesh keeps its height; corners carry their own snapped height). Without a walkmesh, movement is the v1 straight line. The player speed is a **provisional constant**, 75 mm per tick (4.5 m/s), because the player has no creature template at module load; it is replaced when the player creature is loaded. Creatures get the same provisional speed; static kinds cannot move.

### 2. Facing unit (amends ADR-0006)

A facing is a **binary angle**: `Facing(u16)`, 65,536 units per turn (about 0.0055 degrees), wrapping naturally. It is the rotation of the entity's model about +Z, counter-clockwise seen from above; at 0 a model looks along +Y (KotOR model convention; reone at commit `9417f636` rotates creature models, doors and placeables the same way).

- From a direction vector `(x, y)` (creatures, waypoints, stores, the IFO entry, movement deltas): `angle(x, y) - quarter turn`, where `angle` is an **integer CORDIC atan2** (`cotoroid_core::angle`; 31 constants `atan(2^-i)` in 2^-32 turn, checked by a test against an independent float evaluation; float vectors are scaled by 2^24, an exact power of two, and rounded half to even first).
- From a `Bearing` in radians (doors, placeables): one IEEE multiplication by `65536 / (2 pi)`, reduction with `floor`, rounding half to even — ADR-0006 basic operations only.
- Cameras' quaternions are not interpreted (facing 0); triggers, sounds and encounters have facing 0.
- An entity that moves faces along its ground displacement of that tick.

### 3. Protocol v2

`PROTOCOL_VERSION` is **2**. Changes:

- `EntityView` gains `kind: EntityKind` and `facing: Facing`. `EntityKind` is `Generic` (the synthetic world's entity), `Player`, `Creature`, `Door`, `Placeable`, `Waypoint`, `Trigger`, `Sound`, `Encounter`, `Store`, `Camera` (non-exhaustive). Both are integers or unit variants in JSON; no float enters a snapshot.
- **Static descriptors are not per tick.** A read-only `ModuleView`, returned by `World::module_view()`, holds the module and area names, rooms (model, layout position), the player handle, the snapped entry point and facing, one `EntityDescriptor` per entity (id, kind, tag, template, model, GIT index), the walkmesh (`WalkmeshView`: quantised vertices; faces with vertex indices, `FaceClass` walkable/non-walkable/degenerate, material, room) and trigger/encounter polygons. A frontend queries it once after loading; it is constant for the world's lifetime and is **not** part of the determinism hash. When entities can spawn at run time, a later ADR adds spawn events carrying a descriptor.
- New event `PathPlanned { tick, entity, corners }`, emitted once per accepted `MoveIntent` on a walkmesh world (the current path overlay is drawn from it).
- New reject reasons: `TargetOffMesh` (target not on a walkable face), `EntityOffMesh` (the mover is not on one), `Unreachable` (not connected), `NotMovable` (static kinds).
- New core API for tools and verification: `ScheduledCommand` and `run_scheduled(world, script, ticks)` (the pure-Rust reference a frontend run is compared with).

### 4. Frontend

`CotoroidWorld.load_module(profile, module)` reads `config/local.paths.toml` through `cotoroid-resources`, loads the module into the core and reads the asset cache (`LATEST`, `index.json`, ADR-0004) for GLB paths; `load_module_dir(content, cache, module)` does the same for loose synthetic content. Missing content or cache is an error value, never a crash. Click-to-move picks the walkmesh debug geometry with a frontend-only ray test and sends a `MoveIntent`; the core plans or rejects. Frontend metres return to millimetres with the core's half-to-even rule (`round_half_even_saturating`), closing the ADR-0006 follow-up about `frontend_m_to_core`.

### 5. Amendment (2026-10-22): creature head model in the descriptor

KotOR I draws a "B"-type creature as a body model plus a head model attached at the body's `headhook` node (`specs/module-loading.md`, "Creature head models": xoreos, reone and KotOR.js agree). The frontend needs the head's resref, and which creatures have one is content logic (`appearance.2da` `modeltype`, `normalhead`, `backuphead` -> `heads.2da` `head`), so the core resolves it:

- `EntityDescriptor` gains `head: Option<String>` (lowercase resref, `#[serde(default)]`). It is `Some` only for a creature whose resolved body model is the split body (`modela`) and whose head row names a model present in the resource stack. The hook node name (`headhook`) is fixed by all three engines and is not carried.
- `ModuleView` is static, in-process and not part of the determinism hash (section 3), and the change adds a defaulted field without touching `WorldSnapshot`, `CoreEvent` or `CoreCommand`. **`PROTOCOL_VERSION` therefore stays 3**: a bump would change every snapshot (the version is part of it) and so every replay hash, for a field no replay reads. Serialised views from before the field read back with `head: None`. Checked: the hash of a `cotoroid-cli module run` of the first module is identical before and after (both profiles).
- `LoadReport` gains `heads: HeadStats` (counts per outcome: attached, via `backuphead`, none by type, no head row, unusable `heads.2da` row, model missing). It is a core report, not protocol.
- The Godot adapter exposes `CotoroidWorld.entity_head(i)`; `module.gd` instances the head GLB under the body's hook. No gameplay authority moves to the frontend.

## Consequences

- **Hashes changed.** Every snapshot carries the protocol version, and v2 snapshots carry kind and facing, so the synthetic replay hashes changed: `simulate --synthetic --ticks 1000 --seed 42` went from `d73ddc9b...70f8` (v1) to `0124b776...a508` (v2), `--ticks 500 --seed 7` from `8ec25447...dbe9` to `5c50e585...2fa3`. The synthetic entity's positions and events are unchanged; only the snapshot shape and facing differ. The Godot headless smoke still equals the core replay for the same build (both computed by the same code), which is the property the tests check; no test pinned a hash value.
- Module runs are reproducible end to end: for a fixed command script on the first module the Godot headless run and `cotoroid-cli module run` produce the same hash in both profiles.
- Corridor-limited paths can show an extra corner where a straight line would leave the corridor; acceptable for this milestone, visible in the path overlay, revisitable without a protocol change. Comparison with the original is not done yet.
- Placeables and doors do not block movement yet; the player can walk through closed doors and placed objects.
- `ModuleView` carries tags and resrefs (content names) to the frontend in process. It is never serialised to the repository; logs only hold counts.

## Alternatives considered

- **Descriptors in every snapshot.** Rejected: hundreds of strings per tick for data that never changes, and they would enter the determinism hash.
- **`EntitySpawned` events at tick 0.** Rejected for now: loading happens outside `step`, and a frontend that attaches late would miss them; a query is simpler. Spawn events come with run-time spawning.
- **Facing as `i32` 1/65536 turn (the ADR-0006 candidate).** `u16` holds exactly one turn and wraps without a modulo; chosen.
- **Facing as the direction angle (0 = +X).** Rejected: frontends would need per-kind offsets; the model-yaw convention makes every kind rotate the same way.
- **Trusting the WOK adjacency and AABB tree.** Rejected (real files have inconsistent trees; adjacency across rooms is not in the file).
- **Visibility-graph shortest paths.** Rejected for now: quadratic in boundary vertices and not needed for the milestone.
- **Float pathfinding in the frontend (Godot navigation).** Rejected: ADR-0001 decision 7.

## Amendment 2 (2026-10-22): protocol v5, locomotion and the control view (ADR-0013 to ADR-0015)

Written when ADR-0013, ADR-0014 and ADR-0015 were accepted (2026-10-22). Nothing above is rewritten; it describes the code until this amendment is implemented, which then takes protocol v4 to **v5**.

- **Section 1.5 (movement).** Movement is owned by `Locomotion` (ADR-0015 decision 1): `Idle`, `Path { corners, goal, cause }` or `Steer { heading, gait }`. `Entity::target` and `Entity::path` are replaced; `EntityView::target` stays as the goal of a `Path`. Only the movement phase advances it.
- **Section 3 (protocol).**
  - `CommandRejected` is replaced by `CoreEvent::CommandResult { tick, id, outcome }`, one per command, and commands carry an issuer-chosen id (ADR-0013).
  - `EntityView` gains `gait: Option<Gait>` (ADR-0015 decision 7).
  - `MoveIntent` is validated against `ControlState` (party, leader, commandable, context, locks; ADR-0014 decision 3).
  - The snapshot gains `ControlView { leader, party, solo, context, locks }` (ADR-0014 decision 8).
  - `CoreCommand::Steer` and `CoreEvent::SteerStopped` are added.
- **Later.** `ModuleView` gains the area camera style when content cameras exist (review §5.6).
- Some of these rules are provisional until checked against the original.

## Amendment 3 (2026-10-22): protocol v6, the dialogue runtime (ADR-0018)

Written with ADR-0018. Nothing above is rewritten.

- **Section 3 (protocol).** `PROTOCOL_VERSION` is 6. The snapshot gains `dialogue: Option<DialogueView>` (integers only) and `ControlView` gains `camera: CameraOwner`; `PlayContext` gains `Conversation { owner, speaker }`. Commands gain `SelectReply`, `SkipNode` and `AbortConversation` (class `Dialogue`); `RejectReason` gains `NoConversation`, `NotAwaitingReply`, `StaleNode`, `NoSuchReply`, `NotSkippable`, `DialoguePaused`; `SteerStopReason` gains `Conversation`. Events gain the dialogue events and `JournalUpdated` (ADR-0018 decision 8); `ScriptHook` gains `Dialogue` and `EndDialogue`, `ScriptSource` gains `Dialogue(DialogueScript)`. The first typed read-only `Query` (`DialogueText`) is added (ADR-0016 decision 4). Every recorded hash changes.

## Amendment 4 (2026-10-23): protocol v12, entity presentation states

`PROTOCOL_VERSION` is 12.

- **Section 3 (protocol).** `EntityView` gains three fields so frontends read resting presentation and animation states directly from the snapshot rather than attempting to reconstruct or infer them from event history (ensuring correct poses immediately after save loads, module transitions, and effect changes such as resurrection):
  - `dead: bool` — true when the entity is dead (`World::is_dead`).
  - `open: Option<bool>` — `Some(open)` for doors and placeables, `None` for other entity kinds.
  - `in_combat: bool` — true while the creature is in combat (`World::in_combat`).

## Amendment 5 (2026-10-23): protocol v13, equipped weapon models and combat wield state

`PROTOCOL_VERSION` is 13.

- **Section 3 (protocol).** `EntityView` gains three fields so frontends attach weapon models at `rhand`/`lhand` hooks and select weapon-specific combat ready poses from the snapshot without reaching into `World` outside the protocol:
  - `right_weapon_model: Option<String>` — lowercase resref of the weapon model equipped in the creature's right hand (slot `RightWeapon`), or `None`.
  - `left_weapon_model: Option<String>` — lowercase resref of the weapon model equipped in the creature's left hand (slot `LeftWeapon`), or `None`.
  - `combat_wield: u8` — combat wield code `0..=9` (`0` is creature weapon / simple creature modeltype `S`/`L`, `1..=7` and `9` are weapon wield types from `baseitems.2da` `weaponwield` plus off-hand dual-wield detection, and `8` is unarmed humanoid).

## Amendment 6 (2026-10-28): doorway sides that carry a room transition

No protocol, snapshot, save or fingerprint change. Section 1.4's adjacency (exact endpoints, then a cross-room snap within 10 mm) left two modules (and one T-junction each in two others) cut into islands: the way out of one had no path from the entry, and 12 of its 42 objects, and 53 of the other's 58, had none either. The cause is the content, not the loader's reading: the two rooms on either side of a doorway are authored with different border geometry (one room's doorway frame has a 75 mm chamfer at each end, the other's runs straight across; or one room's border is one long side and the other's is a shorter, shifted side), so the sides never meet at the endpoints. The WOK edge table names the room across each such side (`transition`). The loader now uses it:

- **Third pass (transition, wide).** A walkable, locatable side that carries a transition to room `t`, and is still open after the exact and 10 mm passes, is linked to an open side of **room `t` only**, when both endpoints agree within **100 mm per axis** (`TRANSITION_SNAP_MM`; closest candidate, ties to the lowest face and side; transitions taken in room, face and side order).
- **Fourth pass (transition, overlap).** A side still open is linked to the open side of room `t` that lies along the same line (endpoints within 100 mm of each other's line on the ground), overlaps it by at least half of the shorter side, and is within 100 mm in height at the middle of the overlap; the largest overlap wins, ties to the lowest face and side. This joins a T-junction. Movement is exact as before: a step across the linked side continues only where the neighbour's triangle contains the crossing point, otherwise the side blocks (specs/movement.md step 1).
- **Statistics.** `WalkmeshStats` gains `transition_edges_wide`, `transition_edges_partial`, `transition_unmatched_unpathable` (the side is on a degenerate or vertical face: a chamfer sliver) and `transition_unmatched_no_target` (the named room has no walkable face: no walkmesh, an empty one, or an index outside the layout). `module load` prints them. `edges_snapped` counts the new links as well.
- **What is left unmatched, and why.** Sides on zero-area faces, sides whose counterpart is a zero-area face, and rooms named by a transition that have no walkable face (scenery rooms of the `stunt_*` cutscene modules) cannot be linked and are content as authored.
- **Effect on K1CP content:** across the 117 modules, 4,015 transition edges, unmatched 145 before and 117 after, all of the change in four modules; the 96 modules with no unmatched edge are untouched.

## Amendment 7 (2026-10-28): the way through a partly shared border is the overlap

No protocol, snapshot, save or fingerprint change.

- **Defect.** Two faces linked across a T-junction (amendment 6, fourth pass, or the 10 mm pass on a side shorter than its neighbour) share only part of the longer side. `AreaWalkmesh::find_path` built its funnel portals and its A* crossing points from the **whole side of the face it was leaving**. In one module an east room's side runs 4,981 mm in y and the west face is open to it only along the first 3,570 mm. A path planned from the east to a goal at the west face's far corner was a straight line that crossed the side 74 mm outside the open part: the funnel needed no corner there. The follower (`walk_path_gated`) walked the line, was held on the wall's end (every neighbouring lattice point is off the mesh), replanned to the same corner, and stood there for ever with no blocked step counted: the leader could not reach parts of the module.
- **Rule.** The portal between a face `u` and its neighbour `v` is the side of `u` **clipped to the neighbour's matching side** (`AreaWalkmesh::open_side`): both endpoints of `v`'s side are projected onto `u`'s side (clamped to it) and the portal runs between the two projections, in the left/right order of `u`'s side. Equal sides give the whole side as before, so every border that meets exactly keeps its portal; a shifted border (within the 100 mm of amendment 6) is clipped to the overlap. The A* crossing point uses the same portal. Integer millimetres only (`closest_on_segment`), no hash container, no RNG.
- **Effect.** Paths through T-junctions gain a corner at the end of the open part (one path went from 7 corners to 8). Existing run hashes are unchanged.
- **Test.** `walkmesh::tests::a_path_through_a_t_junction_bends_at_the_end_of_the_open_part` (a triangle with a 1 m border against a 3 m border; both directions; a start whose line of sight crosses the shared metre needs no corner). It fails without the clip (one corner instead of two).

## Amendment 8 (2026-11-04): a zero-area face that stitches a T-junction joins its faces

No protocol, snapshot or fingerprint change. A save made **inside** a module whose links change is refused as a mismatch (the payload holds the mesh): two modules only.

- **Defect.** One module's guest wing could not be reached on foot. One room joins three of its own triangles along one line: one face's side runs 17,321 mm along it, another's 5,386 mm, and between them lies a triangle of walkable material with three collinear corners (zero area). The same stitch joins two faces along a second line. Section 1.4 classifies that triangle as degenerate and links nothing through it; the sides never match at their endpoints; no WOK transition names them, because both faces are in one room. Amendment 6 listed "sides whose counterpart is a zero-area face" as content as authored. For these faces that was wrong: the content says they meet.
- **Rule.** A pass between the 10 mm pass and the transition passes (`AreaWalkmesh::link_slivers`): for each degenerate face in face order, with three distinct corners and a material that `surfacemat.2da` marks walkable, the sides between its corners are looked up among the open sides of walkable, locatable faces (exact quantised endpoints, lowest face and side first). When the long side has an owner and a short side has one, the two are linked; the longer short side wins if both do (one neighbour per side, as in the overlap pass). Movement and portals are held to the overlap by amendments 6 and 7: the wall part of the long side still blocks.
- **Statistics.** `edges_snapped` counts these links too; `WalkmeshStats` gains no field, because the stats are part of the save payload.
- **Effect on K1CP content.** Across the 117 modules, two change: one by 3 links (a border the overlap pass had joined is now joined here, same two faces) and one by 1 link. The other 32 modules with degenerate faces have no such stitch.
- **Test.** `walkmesh::tests::a_zero_area_face_joins_the_t_junction_it_stitches` (the path bends at the end of the shared part, a step into the wall part blocks) and `a_zero_area_face_of_wall_material_joins_nothing`.

## Amendment 9 (2026-11-04): a riser joins the floors it separates, when nothing else does

No protocol, snapshot or fingerprint change. A save made **inside** a module whose links change is refused as a mismatch (the payload holds the mesh): four modules only; none of the other 113 changes.

- **Defect.** The WOK's own adjacency table (which section 1.4 does not read) was compared with the links the loader makes, over the 117 modules. Where the table links two floors through an upright face of walkable material (a *riser*: no ground area, so never located, never pathable), the loader linked nothing: the floors are one step apart in height, so their sides never match in three dimensions, and the riser is not pathable. In one module two sunken areas, 100 mm below the courtyard floor, held three creatures that no path from the entry reached; another has a sunken cage floor 120 mm down. The table connects each to the main floor along the whole rim.
- **Rule.** A pass after the transition passes (`AreaWalkmesh::link_risers`). Risers (class walkable, not locatable) that share an exact edge form a cluster. Each open side of a pathable face that is exactly a side of a cluster is a *touching side*. A cluster whose touching sides all lie in one connected piece of the mesh (the pieces as they stand before the pass) is a wall and adds nothing; this keeps out 4 links in three modules (1, 2 and 1) that an unconditional rule would also have made, since those floors already connect. In any other cluster, touching sides of different faces that lie along one ground line (within 10 mm) and overlap by at least half of the shorter side are linked, largest overlap first, then lowest face and side, one neighbour per side. Heights are not compared (`side_overlap_with` takes no height tolerance). Movement and portals are held to the overlap, as in amendments 6 to 8, so the whole length of the step is a way across, not one spot.
- **Statistics.** `edges_snapped` counts these links; `WalkmeshStats` gains no field.
- **Effect on K1CP content.** Across the 117 modules, four change: +10 links (two pits join a courtyard; 4 pieces become 2), +8 (a cage floor joins; 4 pieces become 3), +13 (a minigame track) and +1. Every other module has the same links as before (a hash over the neighbour table of every face, before and after).
- **Not links, and unchanged.** The table links that remain unmade after this rule (60 in one module, 146 in another, fewer elsewhere) run between upright faces, or from a floor to a steep face that no one stands on; none connects floors. A creature standing 17 mm off the mesh edge still has no path start: a placement tolerance would be a movement rule, not a link (see amendment 11).
- **Tests.** `walkmesh::tests::a_riser_joins_the_floors_it_separates` (a path across, and a step across at both ends of the rim), `a_riser_of_wall_material_joins_nothing`, `a_riser_between_floors_that_already_connect_is_a_wall` and `side_overlap_can_ignore_heights`.

## Amendment 10 (2026-11-12): a chain of faces with no ground area joins the floors along it

No protocol, snapshot or fingerprint change. A save made **inside** a module whose links change is refused as a mismatch (the payload holds the mesh): two modules only.

- **Defect.** One module could not be crossed on foot: every path to an item the story needs went through a locked door, and the doors on the main corridor led nowhere. One room joins two of its floor triangles along one line (sides of 4,498 mm and 7,250 mm) through **two** upright triangles of walkable material, which share a side with each other. The WOK adjacency table links floor, upright, upright, floor in that order. Amendment 8 takes one zero-area face whose long side and short side both belong to floors; here each upright face's long side belongs to the other upright face. Amendment 9 takes risers only when the floors they touch are otherwise separate pieces; these floors already connect, the long way round the station. Amendment 9's comparison with the WOK table looked at single links, and each link in this chain runs from a floor to an upright face or between two upright faces.
- **Rule.** A pass after the riser pass (`AreaWalkmesh::link_sliver_chains`). Faces of walkable material with no ground area (degenerate, or walkable and not locatable) and three distinct corners that share an exact side form groups. A group of two or more whose corners all lie on one ground line is a chain. The open sides of pathable faces whose two corners are both corners of the chain are split by the side of the line where the face's third corner lies. Pairs across the line with a positive overlap along it are linked, largest overlap first, then by face and side, one neighbour per side. A group of one is left to amendments 8 and 9, so their outcomes do not change. Movement and portals are held to the overlap, as in amendments 6 to 9.
- **Statistics.** `edges_snapped` counts these links; `WalkmeshStats` gains no field.
- **Effect on K1CP content.** Across the 117 modules, two change, one link each: one (a door; a planned way becomes 206 m instead of 276 m and runs through the main corridor rather than a locked door) and one (two faces of a room, through two upright faces; the WOK table links the same floors through the same chain). That second link is the one amendment 9 named as one that an unconditional riser rule would make. Amendment 9 kept it out as a wall because its floors already connect; the table says the floors meet there. No other module's `adjacency` report line changes (compared with the previous build).
- **Tests.** `walkmesh::tests::a_chain_of_zero_area_faces_joins_the_t_junction_it_stitches`, `a_chain_of_upright_faces_joins_floors_that_also_meet_elsewhere` (fails without the pass) and `a_chain_of_wall_material_joins_nothing`.

## Amendment 11 (2026-11-30): a path may start just off the walkable mesh

No protocol, snapshot, save-schema or fingerprint change: the mesh is unchanged, only where a plan may begin.

- **Defect.** Amendment 9 left one creature without a path start: the content places it 17 mm outside the western edge of its room's mesh, so `find_path` refused every plan (`EntityOffMesh`) and each forced move ended in its timeout jump. Decision (2026-11-30): it should walk.
- **Rule.** When the start is not on a walkable face, `find_path` (`AreaWalkmesh::locate_path_start`) takes the walkable face whose edge is nearest on the ground within `PATH_START_TOLERANCE_MM` (50 mm); ties go to the face nearest in height, then the lowest face. The plan runs from that edge point, nudged up to 10 mm into the face, and that entry point is the path's first corner, so the first leg crosses only the gap; the length counts from the real start. Beyond 50 mm the start is off the mesh as before. A goal gets no tolerance.
- **Why 50 mm.** It covers placement slop, not walls: a start half a metre away could be on the far side of one. Of the seven creatures the content places off the mesh (amendment 9's survey: 17 mm here; 159 and 538 mm in another module; 31 to 792 mm in four cutscene sets), only this one ever plans a path.
- **Tests.** `walkmesh::tests::a_path_may_start_just_off_the_mesh` (17 mm off an edge, 24 mm off a corner, at 50 mm, 10 mm into a non-walkable face; 51 mm and a goal 17 mm off are refused), `off_mesh_and_unreachable_are_reported`, and the property tests `paths_stay_on_walkable_faces_and_are_nearly_symmetric` and `path_follow::path_following_never_leaves_the_walkable_mesh`, which now follow an off-mesh start from its entry corner.
