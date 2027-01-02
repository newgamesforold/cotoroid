# ADR 0015: One movement owner per entity, the steering intent, and action identity

- **Title:** Locomotion state owned by the movement phase; direct (keyboard/gamepad) movement as a persistent steering intent; stable ids for queued actions
- **Status:** Accepted (2026-10-22). Implemented (see Amendment 1; Amendments 2 and 3 amend the path follower and decision 4 step 0; Amendment 4 adds door, placeable and creature blocking). Open decisions keep their provisional defaults. Amended 2026-10-23 by ADR-0022: the attack is the first committed kind (decision 3), committed while one of its rounds is in progress; a steer during it gets `Accepted` then `SteerSuppressed { until }` and starts when the round ends; `SteerStopReason` gains `Attack` and `Death`. Amended 2026-10-23 by ADR-0028: a started Force power cast is the second committed kind; `SteerStopReason` gains `Cast`.
- **Date:** 2026-10-22
- **Amends (accepted with this ADR; the amendment text is written in those ADRs):**
  - ADR-0010 section 1.5 (movement);
  - ADR-0012 sections 3, 5 and 10 (the movement phase, how a frontend command clears the queue, and the save contract);
  - ADR-0006, by adding the integer rotation that turns a facing into a direction vector. That is an addition under decision 2 and the ADR-0010 facing unit; no rule changes.
- **Builds on:** ADR-0013 (results, supersession) and ADR-0014 (leader, locks).

## Context

### Movement state today

Movement state is split in two (`crates/cotoroid-core/src/world.rs`, `script/actions.rs`):

- each `Entity` has `target: Option<Position>` and `path: Vec<Position>`, which the movement phase walks;
- the action queue's `MoveTo { goal, range_mm, started }` plans a path through `start_move`. It pops when it is within range, or when it is "started and no longer moving";
- a frontend `MoveIntent` clears the queue and writes `target`/`path` directly, outside the queue.

So three writers share two fields, and a `MoveTo` action decides it is done by noticing that the fields went empty, whoever emptied them.

### Direct movement in the original and the references

**The original game has direct movement.** Its `keymap.2da` on the K1CP profile has rows `MoveForward`, `MoveBack`, `StrafeLeft`, `StrafeRight`, `CameraRotateLeft`, `CameraRotateRight`, `Freelook`, `WALKMODIFY` and `ChangeChar` (observed).

All three reference engines implement camera-relative keyboard movement of the party leader, and all three clear the leader's actions when it starts:

| Engine (commit) | Code | Movement model | Collision |
|---|---|---|---|
| reone `9417f636` | `src/libs/game/player.cpp` L128-157 (`clearAllActions` at L148) | heading = camera yaw + 0, pi or ±pi/2; ignored while `isMovementRestricted()`, which a combat round sets | slides once along the hit normal (`object/area.cpp` L657-715) |
| KotOR.js `002dfe03` | `src/controls/IngameControls.ts` L440-470 (`clearAllActions(true)` at L448 and L465) | — | collide-and-slide in 4 substeps with creature radii (`engine/CollisionManager.ts` L282-347) |
| xoreos `6774724d` | `src/engines/kotorbase/partyleader.cpp` L84-112 (`clearActions(); cancelCombat();` at L98-99) | — | accept or reject the step (`area.cpp` L602-610) |

Cotoroid's core has no such command. Without one, combat (Phase 3) cannot define what happens when the player moves during a round. That is the part of the original that a modern third-person scheme leans on most.

### Evidence from original play

Questions about the original were answered on 2026-10-22. The answers are a separate evidence tier: from play of the original, method not stated, with a confidence. Where they contradict a reference engine, Cotoroid follows them. The rules below that depend on them are pinned by tests.

| Observation | Reported | Confidence | Effect here |
|---|---|---|---|
| Click-to-move | No click-to-move. Clicking an interactive object makes the leader approach it | High | `MoveIntent` is not a player gesture. The approach to an object is the first step of the future use/talk/attack action (decision 2) |
| Queued attacks | Movement clears queued attacks. A started melee attack finishes, and deals its damage, before the leader moves | Medium | A steer cancels queued, not started actions. The started action is left to the combat ADR (decision 3) |
| Queued powers | Movement cancels queued powers. The active cast is not observed; it is assumed to behave like a started attack | Low | The same rule; the active cast is left to the combat ADR |
| Walls and turning | The character slides along walls rather than stopping. Turning has an animation and a delay | Medium-High | The slide rule (decision 4) and a turn rate (decision 3) |
| Gait | W runs by default. Holding B walks (PC patch 1.02) | High | The gait mapping (decision 5) |

This table keeps only what the decisions below rest on.

### Content and reference facts

Speed comes from content, but the references disagree on the source:

- reone reads `appearance.2da` `walkdist`/`rundist` (`object/creature.cpp` L104-105);
- xoreos and KotOR.js read `appearance.2da` `moverate` (or the UTC `WalkRate`), then `creaturespeed.2da` `walkrate`/`runrate` (xoreos `creature.cpp` L411, L450-455; KotOR.js `ModuleCreature.ts` L2801-2819).

Both tables exist on the K1CP profile. `creaturespeed.2da` has 12 rows and is served from Override.

The core has an integer CORDIC `atan2` (`cotoroid_core::angle`) but no integer sine and cosine of a `Facing`.

## Decision

### 1. One locomotion owner

Each entity has a `Locomotion` (core state, saved), and only the movement phase (ADR-0012 phase 3) advances it:

- `Idle`;
- `Path { corners, goal, cause }`, a planned path as today. `cause` is `Player(CommandId)` or `Action(ActionId)`;
- `Steer { heading: Facing, gait: Gait }`, direct movement (section 3).

`Entity::target` and `Entity::path` are replaced. `EntityView::target` stays: it is the goal of a `Path`, and `None` otherwise. Scripts' teleports (`JumpTo*`), `ClearAllActions` and destruction set `Idle`, as they clear the fields today.

### 2. Action identity

Every queued action gets an `ActionId(u64)` from one counter per world, saved with the world. A `MoveTo` action is under way while the locomotion is `Path { cause: Action(its id) }`. It completes when it arrives within range, or when the locomotion's cause is no longer its id. The second case is reported as an interruption, not as success. Action ids are what later queue UIs and `CancelAction` refer to (ADR-0013 decision 8). Lifecycle events (`ActionQueued`, `ActionStarted`, `ActionCompleted`, `ActionCancelled { reason }`) are decided now and emitted by whichever of combat or the queue UI is added first.

### 3. The steering command

`CoreCommand::Steer { actor, heading: Facing, gait: Gait }`, where `Gait` is `Stop`, `Walk` or `Run`.

- **World-space heading.** The frontend turns camera-relative input (keys, stick, mouse-look) into a world heading. The camera never reaches the core (ADR-0013 decision 4). The heading has the facing unit of ADR-0010 (65,536 per turn).
- **Persistent.** A steer holds until one of these:
  - another `Steer` (`Stop` included);
  - a `MoveIntent` for the actor;
  - a teleport, `ClearAllActions` or the destruction of the actor;
  - a lock whose scope contains `Movement`, or a context change that blocks the actor (ADR-0014);
  - a change of leader;
  - a module transition or a load.

  Each of these ends with `SteerStopped { actor, reason }`. A frontend sends a `Steer` only when the intent changes, not every frame. Within one batch the last `Steer` per actor applies, and earlier ones are `Superseded` (ADR-0013 decision 5).
- **Validation** (ADR-0014): only the leader can be steered (`NotLeader`); the actor must be commandable and not blocked by a lock whose scope contains `Movement` (ADR-0014).
- **Starting a non-`Stop` steer cancels the actor's queued actions, except a started action of a committed kind (none exists yet)**, as all three references clear the leader's actions on direct movement and as original play shows for attacks and powers (Medium and Low confidence). Each cancelled action is reported (`ActionCancelled { reason: Steer }`, decision 2). The rule is expressed once, in one function, as follows:
  - *Queued, not started* (every action behind the front one, and a front action that has not begun): always cancelled.
  - *Started* (the front action in progress): cancelled unless its kind is **committed**. Each action kind declares whether it is committed. The kinds that exist today (`MoveTo`, `Wait`, `Animate`, `DoCommand`, `JumpTo`) are not, so a steer cancels them, as `MoveIntent` does now.
  - Attack and power actions declare their commitment in the combat ADR. **This ADR does not decide it.** Original play shows (2026-10-22) that a started attack or cast is committed, and the combat ADR builds that. reone, KotOR.js and xoreos disagree. A committed started action lets the core defer the steer instead: the result is `Accepted`, followed by `SteerSuppressed { until }`, so the player sees why nothing moved.
- **Gait.** `Run` is the default for a held direction, `Walk` is selected only while the walk modifier is held, and `Stop` is sent when the direction is released [High]. The modifier is a hold, not a toggle: releasing it sends a new `Steer` with `Run` and the same heading. The core has no modifier and no key state; the mapping is the frontend's, and `keymap.2da` names the row (`WALKMODIFY`). reone matches this (B held sets walk, `player.cpp` L72-74, L99-101); KotOR.js toggles (`IngameControls.ts` L542-547) and xoreos always runs (`partyleader.cpp` L98-112), so for Cotoroid they are contradicted.
- **Each tick** the movement phase moves the actor by its gait speed along the **heading** on the walkmesh (section 4), then turns the actor's facing toward the heading along the shorter arc by at most `STEER_TURN_UNITS_PER_TICK` facing units. Original play shows that turning has an animation and a delay and is not instantaneous [Medium-High]; reone and xoreos turn instantly, which that contradicts. KotOR.js turns at `TURN_SPEED_FAST` = 3 pi rad/s for keyboard and stick movement (`src/engine/TurnSpeeds.ts`; `IngameControls.ts` L450, L467, L931) and at 1.5 pi rad/s otherwise. No content column holds a creature turn rate: `appearance.2da` has `walkdist`, `rundist` and `moverate`, `creaturespeed.2da` has `walkrate` and `runrate`, and the `maxturnrate`/`minturnrate` of `camerastyle.2da` are camera values. So the rate is a **named constant, provisional**: 3 pi rad/s is 1.5 turns per second, 1,638.4 facing units per tick at 60 Hz, so `STEER_TURN_UNITS_PER_TICK = 1638` (a half turn takes 20 ticks). It is pinned by a test and marked provisional in code.
  - *Open, with a provisional default:* the movement direction while the facing turns. KotOR.js moves along the turning facing (`ModuleCreature.ts` L596-598). Original play does not say. The default here is that the step follows the heading from the first tick and only the facing lags, so no simulated position depends on the unverified constant, and a test (`steer_position_does_not_depend_on_turn_rate`) asserts it. If a probe shows that movement is coupled to the turning facing, this changes in one place.
  - A turn-in-place animation before walking is a frontend cue (the difference between `EntityView.facing` and the `Steer` heading); the core adds nothing.
  - Scripted facings (`SetFacing`, `JumpTo*`, arrival of `ActionMoveTo*`) keep their exact rules from ADR-0010 section 2. The turn rate applies to steering only until evidence says otherwise.
- **Direction vector.** `cotoroid_core::angle` gains the rotation mode of its CORDIC: a `Facing` becomes an integer unit vector scaled by 2^30, with the existing constants. The values are checked against a float reference in a test and pinned by a checksum (ADR-0006 decision 5).

### 4. Walkmesh resolution of a step

This is one integer rule, used for steering now and for any later free movement:

1. Trace the ground segment from the position to position + step across walkable faces, using the face adjacency of ADR-0010.
2. If the segment reaches a face edge with no walkable neighbour (a boundary, or a non-walkable face), clip it at that edge. Then project the rest of the step onto the edge direction (integer dot product, truncated toward zero) and trace once more.
3. A second block stops the step there.
4. Edges belong to the faces on both sides (closed containment, as in ADR-0006 decision 4).
5. Height is snapped as for paths.

The references disagree (table above): reone slides once, KotOR.js slides iteratively, and xoreos rejects the step. Original play shows that the character slides along walls rather than stopping [Medium-High]. That rules out the xoreos model and supports a slide. It does not say whether the slide is single-pass or iterative, or how a corner behaves. The single slide follows reone and is the simplest deterministic rule, so it stays the chosen rule, with that residual open and pinned by tests (`steer_slides_once_along_a_wall`, `steer_stops_on_a_second_block_in_a_corner`). Creatures, doors and placeables do not block yet, which is the same limitation paths have (ADR-0010; PWK/DWK are not loaded). When blocking arrives it applies to both steering and path following.

### 5. Speed

Gait speeds are per creature and come from content once creature templates are loaded into the core. The source column is decided then, because the references disagree (Context). Until then the player uses the provisional run constant of ADR-0010 (75 mm per tick) and a provisional walk constant. Both are marked provisional in code.

The gait mapping (`Run` by default, `Walk` while the modifier is held) is decision 3. Analog stick magnitude only chooses `Walk` or `Run`, in the frontend; whether partial stick deflection walks in the original was not reported, so the threshold is the frontend's choice. Speed proportional to magnitude changes outcomes, so it would be a player setting. None is planned.

### 6. Triggers and scripted destinations

- **Triggers.** The trigger phase is unchanged: it checks containment at the end of each tick, as all three references do. At run speed one tick moves under 0.1 m, so only a polygon narrower than that along the motion could be skipped. A load-report counter of such polygons is added when steering lands. A swept test is a later amendment, if the counter is ever non-zero.
- **Scripted destinations.** `ActionMoveTo*` keep planned paths and the range rule of ADR-0012. A script that wants the player to stay put during a scripted move uses `SetCommandable(FALSE)`, which the steer validation respects.

### 7. Snapshot

`EntityView` gains `gait: Option<Gait>` (`None` while idle), so a frontend can choose walk or run animations without inferring them from speed. This is part of protocol v5 (ADR-0013).

### 8. Saves

A save stores `Locomotion::Path` with its cause, and the `ActionId` counter. A `Steer` is live input and is **not** saved: on load every actor is `Idle`, and the frontend sends a new `Steer` if a key is held.

## Consequences

- Path-following (the bot's and tools' `MoveIntent`, scripted moves, the approach to a clicked object) and direct movement have one owner and one set of rules. A modern scheme and the original scheme produce the same `Steer` command, so they get the same outcome.
- Replays stay small: a steer is one command per change of intent, not one per frame. The hash covers its effects through `EntityMoved` events, as for paths.
- Combat can make "moving is ignored during the round" or "moving cancels the started attack" a rule in one place, per action kind. The queued part is already settled by original play (movement cancels queued attacks and powers) and this ADR does not pre-empt the rest.
- The turn rate is a provisional constant with no position consequence (the step follows the heading), so an unverified value cannot move a trigger or change a slide.
- `MoveIntent` is no longer how the player walks; it remains the bot's and the tools' way to go to a point (ADR-0013 decision 10).
- One more integer trigonometry routine to keep exact (a CORDIC rotation, a few dozen lines with tests).
- `MoveTo` completion becomes explicit (by cause), which fixes a latent ambiguity: today an unrelated path change can end a `MoveTo` as if it had arrived.

## Alternatives considered

- **Per-tick velocity commands** (a frontend sends a direction each physics frame). Rejected:
  - replay size grows with play time;
  - a dropped or duplicated frame changes the outcome;
  - outcomes would depend on the frontend's frame pacing.
- **A direction vector instead of a facing.** Rejected: many vectors mean the same heading but round differently after normalisation, so equivalent input could give different millimetres. A `Facing` is canonical.
- **Steering as a stream of short `MoveIntent`s to points ahead of the actor** (the "carrot" technique). Rejected:
  - it replans every tick;
  - it fails at walls instead of sliding;
  - it floods `PathPlanned` events.
- **Instant facing (reone, xoreos).** Rejected after original play showed that the original turns over time. The first revision of this ADR deferred a turn rate because two of three references turn instantly and a rate could change positions; that observation supplies the evidence, and the heading-following step keeps positions independent of the provisional value.
- **Movement along the turning facing (KotOR.js).** Not chosen as the default: a reversal would drift forward before turning back, and it would make positions depend on the unverified constant. Open; one rule to change if a probe shows the original does it.
- **Iterative collide-and-slide with creature radii** (KotOR.js). Deferred until creature blocking exists. A single slide is enough on a static walkmesh.

## Amendment 1 (2026-10-22): as built

Implemented in `crates/cotoroid-core/src/locomotion.rs`, `walkmesh.rs` (`AreaWalkmesh::resolve_step`), `angle.rs` (`unit_vector`), `world.rs` and `script/actions.rs`. The rule is written in full in `specs/movement.md`; the tests are in `crates/cotoroid-core/tests/steering.rs`. Where the code is more precise than, or differs from, the text above:

- **Decision 1.** `MoveCause` has a third, core-internal case, `Wander`, for the synthetic world's wandering entity. `EntityView::gait` is `Run` on every path (script `bRun` is ignored) and the steer's gait while steered.
- **Decision 2.** An action is *started* once the action phase has stepped it at the front of its queue (`QueuedAction::started`). A `MoveTo` is under way while the locomotion is `Path { cause: Action(its id) }`. It completes on arrival within range (`moves_arrived`), or when the cause is no longer its id. The replacement of its path is counted as an interruption when it happens (`moves_interrupted`); a path that reached its planned goal outside the range of a goal object that moved meanwhile is counted apart (`moves_ended_out_of_range`). Lifecycle events are not emitted yet, as decided.
- **Decision 3, the cancel rule** is `script::steer_cancels(&QueuedAction)`: it needs the started flag, which the queue entry holds, not the `Action`. `Action::is_committed()` is false for every present kind.
- **Decision 3, stop reasons.** A frontend's own `Steer` (including `Stop`) is acknowledged by its `CommandResult` and emits no `SteerStopped`. One reason is added: `ScriptedMove`, when a scripted `ActionMoveTo*` of the actor reaches the front of its queue and takes over the locomotion. `LeaderChanged` is reachable only through a test hook until the party system exists.
- **Decision 3, turn rate.** 1,638.4 units per tick is rounded down to 1,638, so 20 ticks turn 32,760 units, 8 short of a half turn, and the 21st tick completes it (the text above says "a half turn takes 20 ticks"). An exact half turn turns clockwise.
- **Decision 3, direction vector.** `unit_vector` errs by at most 8.1 units of `2^-30` against a float evaluation (the rounding of the existing `ATAN_TABLE` constants); see the ADR-0006 amendment.
- **Section 4, details the text leaves open** (all integer, `i128`):
  - the trace clips the segment against each closed face with exact `orient2d` values; an exit through a vertex prefers a side whose neighbour has not been crossed, then the lowest side index; at most 256 faces are crossed and no face is crossed twice (either stops the step without a slide);
  - a segment that leaves a face into a neighbour it does not enter (a gap between snapped room edges) is blocked by the edge it crossed;
  - the clip point is the lattice point of the crossing truncated toward the start, else the other roundings in a fixed order (x away, y away, both); the first that lies in the closed face is used, and if none does the clip falls back to the step's start point (the slide is still attempted from there);
  - the projected rest is truncated toward zero and then, if truncation left it pointing out across the edge it follows, moved inward one millimetre at a time along the dominant axis of the inward normal (at most three times; two always suffice);
  - a step whose start is not on a walkable face does not move (counted, `steer_off_mesh_ticks`).
- **Section 5.** The provisional walk constant is `PLAYER_WALK_MM_PER_TICK = 30` (1.8 m/s, 40% of the run constant).
- **Section 6.** The load-report counter is `LoadReport::thin_polygons`: trigger and encounter polygons whose width (the smallest, over edges, of the largest vertex distance from the edge's line) is below `THIN_POLYGON_WIDTH_MM = 150`, twice the run step.

## Amendment 2 (2026-10-22): the path follower ends every step on the walkmesh

On a module a check found 40 of 3,168 `MoveIntent` path-follower steps ending on a point the walkmesh does not locate (steering: 0 of 2,884). Cause: a funnel path can run exactly along a boundary edge (a corner on a vertex, the next corner on the same edge; ADR-0010 counts collinear points as inside the funnel), and the follower's partial step, the line's step truncated toward the start, lands a fraction of a millimetre off that line, on the wall side half the time. The first off-mesh step is followed by more, because the next step starts from a point the mesh does not locate.

Fix, in `crates/cotoroid-core/src/locomotion.rs` (`walk_path`, moved there from `world.rs`; rule in `specs/movement.md` section 5a): the partial step ends on a walkable lattice point near the exact point of the segment (the truncated point first, so steps that were already on the mesh do not change; otherwise the nearest other one, up to 2 mm longer than the speed), and when none exists the remaining corners are planned again from where the entity stands. Reaching a corner is unchanged. The text of ADR-0010 decision 1, item 5 ("walks the corners at its speed") and of decision 4 above (which names paths only for the height) stand; the step is now also kept on the mesh for paths. The steering rule (decision 4) is not changed; `resolve_step` is only the last resort of the follower.

Effects: runs in which a path step was off the mesh get new hashes; the synthetic world (`simulate --synthetic`), the synthetic module with `MoveIntent`s and the steering runs on that module give the hashes they gave before.

## Amendment 3 (2026-10-22): a blocked step is retried from the other faces at a shared vertex or edge

The first implementation and the path-follower fix (amendment 2) left a known gap in decision 4, step 0 (locating the start face): `resolve_step` traced from the one face `locate_walkable` returns, the walkable face whose height at the point is closest to the hint, then the lowest index. At a vertex or an edge that several faces share, the closed containment of ADR-0006 decision 4 puts the point in all of them, but adjacency links faces only across a full side with equal endpoints. A face that touches the vertex without being a neighbour of the picked one (the faces on the far side of a hole, a wall or a T-junction) is therefore not reachable by the trace. If the picked face has a boundary side facing the step, the step stops or slides there, although the same point, on another face, has free ground in front of it. A steer that stands exactly on such a vertex holds still while its heading points into walkable area.

**Rule (step 0).** The first trace starts from the face `locate_walkable` picks, as before. If that resolution is blocked (`blocks != 0`), the step is retried from every other walkable face that contains the start point and has the same height there, in face order, and the resolution that goes furthest along the step is kept: the largest dot product of (end - start) with (dx, dy), the first of equals, so the picked face's own result wins every tie. Faces at another height (a floor above or below) are not tried: they are not the surface the entity stands on. A step that was free from the picked face is not retried, so every step that did not meet a block is unchanged, and so is every step from a point that only one face contains.

**Why.** The result of a step must not depend on which face index `locate_walkable` happens to return. The index is an accident of the order of the faces in the file; two meshes that differ only in that order would otherwise steer differently at a vertex. Retrying takes the most the geometry allows at the point, from the faces that really contain it. Because the picked face's result is kept on ties and the retry only replaces it by a result that is strictly further along the step, the retry can never shorten a step (property test `the_retry_is_never_shorter_along_the_step_than_one_face`).

**What does not change.** Decision 4 steps 1 to 5 are unchanged and apply to each trial. The result still ends on a walkable face (each trial does; the kept one is one of them), and the loop is bounded (one resolution per face that contains the point, at most the number of faces at a vertex; each resolution runs at most two traces). The path follower (`locomotion.rs`: `walk_path`, `lattice_step_on_mesh`) is not changed: it calls `resolve_step` only as its last resort (`specs/movement.md` section 5a, item 4), and ends every step on the walkmesh as before; the property test `path_following_never_leaves_the_walkable_mesh` still passes unchanged.

**Effect.** Steering and last-resort path steps that started on a shared vertex or edge and were blocked may now go further. On that module no step does: in the steering runs that walk the whole path (scripts off, 3,600 ticks, both profiles) 5 and 4 first traces were blocked and each started on a point that only one face contains, so none took the retry; no hash of the steering or `MoveIntent` runs changed.

**Tests** (`crates/cotoroid-core/tests/shared_vertex.rs`, synthetic meshes): `a_step_from_a_shared_vertex_is_free_from_another_face`, `a_step_from_a_shared_vertex_goes_the_furthest_of_the_faces`, `a_step_from_a_shared_edge_is_free_from_another_face` (a T-junction), `a_step_from_an_interior_point_is_unchanged`, `the_retry_ignores_faces_at_another_height`, the proptest `steps_from_a_fan_never_leave_the_mesh_and_are_deterministic` (fans with walls and holes: on the walkmesh, deterministic across calls and rebuilds); and in `walkmesh.rs` the proptest `the_retry_is_never_shorter_along_the_step_than_one_face`.

## Amendment 4 (2026-10-23): door, placeable and creature blocking

- **Status:** Accepted (2026-10-23). Implemented in `crates/cotoroid-core/src/blocking.rs`; `specs/movement.md` section 11. No protocol change.
- **Amends:** decision 4 (the walkmesh step is followed by a test against what stands on the floor) and amendment 2 (the path follower tests each leg of its walk). The note "creatures, doors and placeables do not block" in `specs/movement.md` section 5 and the "walkability does not change yet" of `CoreEvent::OpenStateChanged` (ADR-0020) are superseded.

Until now the walkmesh was the only obstacle: a locked door did not stop the player walking through it (a locked door let anyone steer through), two creatures could stand on one spot, and a placeable was a ghost. This amendment adds the three blockers. It changes no wire type; it changes positions, so every run that meets a closed door, a placeable or another creature has a new hash.

### A.1 Doors

A door blocks by the ground footprint of its **closed** walkmesh, `<model>0.dwk`, the file line of sight already reads (ADR-0024 decision 2). Module loading parses it once and uses the same placed triangles (`perception::placed_faces`: vertices quantised to millimetres, turned by the door's facing, moved to its position) for the sight index and for the footprint.

- **Which variant applies to which state.** Closed: `<model>0.dwk`. Open (either way): **no footprint**. The variants `<model>1.dwk` and `<model>2.dwk` (the open positions of the leaf) are not read. An open door blocks nothing, as in the sight rule; both read `Interactable::open`. This is a choice, not original-engine evidence: the leaf of an open door lies against the wall beside the opening, so leaving it out only lets a mover stand where the leaf is.
- **Which faces are solid.** A face is solid when its surface material is not known to be walkable in `surfacemat.2da` (`Walk` column; a material the table has no flag for is counted and treated as solid). On the K1CP profile every face of every door walkmesh of the first module is solid (15 doors, 180 faces, 180 solid, 0 walkable, 0 unknown, both profiles).
- **The footprint.** The solid faces projected onto the ground: an upright face projects to a segment, the others to triangles. The doors of the first module are boxes of about 5.6 m by 0.85 m (12 faces, 5 distinct edges). Heights are ignored.
- **Auto-open.** A mover stopped by a closed door that is **plain** (not static, not a transition or a link, not locked) opens it: the open state changes at the end of that movement phase (an `OpenStateChanged` event with the mover as `by`, and the door's `OnOpen` hook) and the mover passes on the next tick. The door's animation time is not modelled. A locked door stays closed and the mover is stopped; a transition door stays closed (its way is `Interact`, ADR-0023). Without this a closed unlocked door would stop every path in the module.

### A.2 Placeables

A placeable blocks by the footprint of its walkmesh, `<model>.pwk`, with the same solid-face rule, always (opening a container changes nothing). A placeable that is destroyed stops blocking (its entity is gone). In the first module: 61 placeables (vanilla 60), every walkmesh read, 74 faces, all solid, 21 footprints (the other placeables have empty meshes).

### A.3 Creatures

Creatures block each other by a **disc**. Its radius is a column of the creature's `appearance.2da` row, read through the rules handle (ADR-0022 decision 1): the creature personal space `creperspace`, else the personal space `perspace`, else the hit radius `hitradius`; the first that is set and positive, in thousandths of a metre (so the number is millimetres), capped at **750 mm** (`BODY_RADIUS_CAP_MM`). Two bodies are held at least the sum of their radii apart. The rows in use in the first module give two humanoids 800 mm apart (700 mm with `perspace`, 500 mm with `hitradius`). `creperspace` is the first choice because its name says it is the spacing between creatures; the choice is provisional.

- **Who is a body.** The player and the creatures that have a creature sheet, alive (a dead creature is not a body), whose appearance has a row with a radius. Every creature is a body for every other, party members included. A world without rules tables has no bodies.
- **The cap** keeps every approach reachable: two capped bodies touch at 1,500 mm, inside the placeable range (1,500 mm), the door range (2,000 mm), the melee range (2,000 mm) and the talk range (4,000 mm).
- **Nothing is pushed.** A standing creature stays where it is.

### A.4 The step rule

A step is the ground segment from `p` to `q`. Blockers are tested after the walkmesh has resolved the step (decision 4), so a step that passes both ends on the mesh and in the clear.

- **Footprints.** Blocked when `p` is not in the closed footprint and the segment touches it (closed: touching a wall blocks). A mover that already stands in a footprint (a door that shut on it, a spawn on a placeable) is never held by it: it can walk out, and through.
- **Discs.** Blocked when the segment passes strictly within `R = r_mover + r_other` of the other's centre and the mover starts outside. When the mover starts inside (overlapping at load, after a teleport) it is blocked only if the step ends nearer the centre. Moving apart is always allowed.
- **When several block,** the first met along the step (exact rational order), footprints before bodies on ties, then in the order the module listed them (footprints) or by handle (bodies).
- **Order within a tick.** Entities move in handle order (ADR-0012 section 3); an entity that moved is seen at its new place by the ones after it. Two creatures can therefore not end a tick overlapping.

### A.5 Steering and path following

- **A steer** that is stopped slides along the blocker: its component along the wall's edge, or along the tangent of the disc, rounded so that it never points at the blocker, resolved on the walkmesh and tested again. If that fails too the step is **held** (the mover stays). A steer straight at a blocker stops, as at a wall of the walkmesh.
- **A path follower** tests every leg of its tick (to the next corner, or the partial step). A stopped leg ends the tick; the follower slides as a steer does, but never by less than half the step, so that it goes round a creature or the end of a wall instead of standing in front of it. A step straight at a blocker slides toward the nearer end of the wall, or counter-clockwise about the disc; the follower **keeps that handedness** (blocker on its left, or on its right) for the rest of the path, so that it does not turn back and forth in front of a box (`Progress::handed`).
- **Waiting.** A blocked follower has made no progress unless a corner is reached or its next corner comes at least 50 mm nearer than ever before. After `GIVE_UP_TICKS = 180` blocked ticks (3 s) without progress its **path ends unreached**: no `TargetReached`; the action that planned it sees its path gone (a `MoveTo` is dropped, as for any ended path), and an approach does not plan to the same point again (`Entity::gave_up`, like `arrived`, read by `approach_step`). A creature in a one-metre lane makes the follower wait three seconds and give up; a locked door does the same.
- **Replanning.** The planner is the walkmesh's (ADR-0010) and does not know the blockers: the core does not replan a path around a blocker. A follower goes round by sliding (local avoidance); what it cannot slide round it waits at and gives up. A caller that plans its own movement (a party follower, the AI) uses the queries below, picks a standing point clear of blockers and issues the move again when a path ended unreached.
- **Queries for callers.** `World::step_blocked_by(mover, from, to)` names the closed door, placeable or creature that would stop a straight step; `World::blocker_at(mover, at)` names what the mover would stand inside at `at` (a goal that can never be reached); `World::body_radius_mm(entity)` gives the radius; `World::blocking_index()` and `World::blocking_stats()` give the footprints and the counters. The movement phase applies blocking to every `Locomotion::Path` and `Steer` of every entity, so a follower needs nothing else.

### A.6 Determinism and numbers

Integer millimetres only, in `i128` where products of coordinates meet (coordinates are below 10^9 mm; ADR-0006 decisions 2 to 4). The only float in the path is the existing load-boundary quantisation of walkmesh vertices to millimetres (`quantise_mm`, as for the sight triangles). No hash container is iterated; footprints are kept in module order and bodies in handle order; every tie is broken by that order; the slide rounding is a fixed rule (a directional floor or ceiling of an exact rational, an integer square root where a length is needed). No wall-clock time, no RNG. Nothing new is saved: blockers are rebuilt from content on load, positions and open states are already saved, and the follower's progress is not state (a loaded world plans its paths anew, decision 8).

### A.7 Performance

A step test (`Blockers::hit`) against the 36 footprints and 27 bodies of the first module takes about 150 ns (release build, 200,000 random steps). A tick in which anything moves also builds the list of active footprints (one flag each) and of bodies (27 entries). Measured on the first module, release build, `module run` with `--dialogue-choose 0` for 30,000 ticks (scripts on, the player standing): 78,000 ticks per second before and 82,000 after on K1CP, 86,000 and 84,000 on vanilla, the minimum of five runs minus the load; the difference is inside the noise of a shared machine. The conclusion is that blocking is not measurable at the cost of the rest of a tick.

### A.8 Interaction ranges

The ADR-0020 and ADR-0022 approach ranges (talk 4,000 mm, door 2,000 mm, placeable 1,500 mm, melee 2,000 mm) are **unchanged**. The action phase tests the range before the movement phase moves, and the radius cap keeps every body's edge inside every range, so an approach is never stopped by its own target before it is in range. The footprint of the target can stop the walk (a door's box is about 0.4 m from its position), which is also inside every range. The approach to a locked door ends in range and fails the lock (`the_interact_approach_to_a_locked_door_ends_within_range_and_fails_the_lock`); `Attack` still reaches melee range with bodies in play (`the_attack_approach_still_reaches_melee_range_with_bodies`).

### A.9 What it costs and what is not done

- A creature sent through a locked door, a creature standing in a lane, or a transition door now ends its walk unreached after three seconds; before, it walked through. The opening of the first module is the case: its door stays locked after one branch of the opening, and it now **stops the player**. A transition run that reached the exit door by walking through that locked door no longer gets there.
- Not done: an obstacle-aware planner (a head-on walk into the middle of a long wall goes toward the nearer end and may circle until it gives up); door animation time (a door opens at once); pushing or swapping with party members; avoidance by creatures that do not move; heights (a bridge over a placeable would be blocked); `<model>1.dwk` and `<model>2.dwk`.
- Open: the radius column and the auto-open are the two choices a measurement of the original can change; each is one function.

### A.10 Tests

`crates/cotoroid-core/src/blocking.rs` (10 unit tests: the exact step rule, the exemption, the slide rounding and handedness, progress, radii), `crates/cotoroid-core/tests/blocking.rs` (24 tests on the synthetic module: a closed door stops a steer and a path and an open one does not, auto-open, the lock, a mover that starts in a door, a placeable stops a steer and a walk goes round it, creatures stop at the sum of the radii and pass each other, a jam makes the follower give up, the `Interact` and `Attack` approaches reach their range, a dead creature does not block, the radius cap and its absence, determinism) and `crates/cotoroid-core/tests/blocking_props.rs` (3 proptests over random layouts: steers and paths never end in a blocker or off the walkmesh, and are deterministic; a harness check).

## Amendment 5 (2026-10-26): a path follower goes round a blocker on the side that has room

- **Status:** Accepted (2026-10-26; new hashes accepted). Implemented in `crates/cotoroid-core/src/blocking.rs`: `Blockers::slide`, `slide_vector_on`, `side_has_room`; `specs/movement.md` section 11.3. No protocol, save, cache or converter change.
- **Amends:** amendment 4, A.5 ("the follower **keeps that handedness**"; "what it cannot slide round it waits at and gives up") and A.9. A.5's other rules (the half-step minimum, the keeping of the handedness, `GIVE_UP_TICKS`, the planner that does not know the blockers) stand.

### The defect

A.5 gives a path follower one side to go round a blocker, chosen by the way its step leans, else the handedness it already holds, else `+1`, and it tries only that side. If the slide along that side is stopped the step is **held**, and a follower held for `GIVE_UP_TICKS` ends its path. Two ordinary layouts hold a follower for three seconds although the other side is free:

1. **A lane with the creature near one wall.** A step straight at a creature (the planner's line runs through it) leans nowhere and takes `+1`; walking west that is north. In a lane with less room on that side than the follower needs the slide runs into the lane edge in front of the creature (a long lane with a creature standing on the planner's line).
2. **A row of standing people.** The follower stands between two creatures 1.55 m apart on a line (a group in the same hall), a little to one side of the line, and holds `+1` from an earlier block of the same goal. Every slide along that side runs into the creature behind it; the other side is free. Seen at a spot in the same lane: a walk stood there for 180 ticks and ended `unreachable`.

An earlier attempt to reverse the handedness after a third of the patience was withdrawn, because it moved the hash of every run. New hashes are now accepted. The rule below does not reverse a follower that is held by a blocker with no way round (a locked door across a corridor, a lane too narrow to pass): that case is unchanged, which keeps the hash of every run that has no such lane (the opening runs).

### The rule

For a path follower (`around`) that has been stopped by a blocker `H`, `Blockers::slide` now does, in the same tick:

1. **The side `s`** is chosen as before: the way the step leans, else the handedness held, else `+1`.
2. **Room test.** `side_has_room(H, s)` says whether the follower can go round `H` on side `s`:
   - for a creature, the point at `R + SIDE_CLEARANCE_MM` (200 mm) from its centre, at a right angle to the desired step on that side (`R` = the sum of the two radii), is reached from the centre by a free step on the walkmesh (no block, no clip) and lies clear of every blocker;
   - for the edge of a door or placeable, the follower sliding along it on that side from where it stands passes the edge's end and goes 200 mm beyond it: a free step on the walkmesh, ending clear of every blocker.

   If `s` fails the test and `-s` passes it, `-s` is taken. If both pass, both fail, or nothing is known (the creature's centre or the follower is off the mesh), `s` stands.
3. **Retry.** The slide is tried on the chosen side. If it gives no step (no vector, off the mesh, no movement, or the slid step is itself blocked), the other side is tried in the same tick with the slide forced to it (`slide_vector_on`: the same half-step minimum, the same rounding away from the blocker), **but only if that side passes the room test**. The first that moves wins; the side taken is returned and becomes the follower's handedness as before.

A steer (`around` false) is untouched: pushed straight at a blocker it stops. A blocker with no room on either side holds the follower as in amendment 4; it gives up after `GIVE_UP_TICKS` and does not go back and forth along the blocker.

### What the references say

- **KotOR.js** (`tools/KotOR.js` at the pinned commit `002dfe0`) has a detour for creatures: `src/actions/Action.ts` lines 296-336 (`calculateAvoidancePath`) builds two detour points at the obstacle's position plus and minus the perpendicular of the heading, `1.5 x` the obstacle's hit distance away, walks to the one farther from the walkable perimeter (`scorePointEdgeDistance`, `src/module/ModuleArea.ts` lines 2109-2120) and plans the rest of the path from there (`traverseToPoint`, line 312). It does so for NPCs only. For the player character it adds a sideways force whose sign comes from the heading against the perpendicular (lines 261-290). The idea of the side with more room is KotOR.js's; no code is ported (the rule is written for Cotoroid's integer discs and `Progress`), so there is no `docs/THIRD_PARTY.md` entry.
- **reone** (`src/libs/game/object/area.cpp` lines 657-700, `Area::moveCreature`, at the pinned commit `9417f63`) slides once along the first obstacle's surface and stops if that is blocked too; there is no choice of side.
- **xoreos** has no creature avoidance: its KotOR engine code (`src/engines/kotor`) does not walk creatures, and `src/engines/aurora/pathfinding.cpp` is a walkmesh path search only.

Cotoroid's rule is a yes or no with a clearance, not a score, so that when both sides have room the follower still takes the side its step leans to (fewer paths change than if it always took the roomier side), and the check is exact (integer millimetres).

### Why not replan, as A.5 says

The planner (ADR-0010) still does not know the blockers; a replan around a creature would need a mesh with holes. The slide with a side that has room does the work of the detour without it, and every other part of A.5 stands.

### Determinism and numbers

Integers (`i128`), the same fixed rounding as the slide; no hash container; no RNG, no clock. `side_has_room` runs one or two `resolve_step`s, only for a follower that has just been stopped. Nothing new is saved. Runs without such a lane keep their hashes; later runs have new ones.

### Tests

`crates/cotoroid-core/tests/walking_past.rs` (a lane of synthetic ground, standing discs and footprints, driven by the movement phase's own loop): `a_follower_goes_round_a_creature_on_the_side_that_has_room`, `the_side_that_has_room_is_the_south_too_when_the_creature_is_on_the_other_wall`, `a_walk_the_other_way_along_the_lane_goes_round_on_the_free_side`, `a_follower_that_has_committed_to_a_blocked_side_tries_the_other`, `a_follower_with_no_room_on_either_side_waits`, `a_follower_goes_round_a_placeable_on_the_side_that_has_room`, `a_door_across_the_whole_lane_holds_the_follower_where_it_slides_to`, `the_same_walk_gives_the_same_positions` (four of them fail on the code of amendment 4, checked); unit tests in `blocking.rs`: `a_follower_told_the_side_slides_that_way_and_never_toward_the_body`, `a_side_has_room_where_the_ground_reaches_the_pass_point`, `the_slide_takes_the_other_side_when_the_first_has_no_way`.


## Amendment 6 (2026-10-27): creature speeds from `creaturespeed.2da`, the speed-effect cap, and a start-up ramp

Decision 5 ("Speed") is amended. Its sentences on the source column ("the references disagree", "the provisional run constant of ADR-0010") are superseded as below; the gait mapping (`Run` by default, `Walk` while the modifier is held) and the rest of decision 5 stand. Sources: a behaviour description (all EQUIVALENT, provisional, confidence medium) and a measurement of the authored stride clips.

### 1. The source column

A creature's walk and run speeds are `creaturespeed.2da` `walkrate` and `runrate` (metres per second) in the row its `appearance.2da` `moverate` cell names. The cell is a row number, else matched against the `2daname` column, else the `label` column, case-insensitively (the xoreos and KotOR.js route; every `moverate` cell of the K1CP profile matches by `2daname`). The stride measurement found the authored clips within 3% of the Normal row (1.70 and 5.40 m/s, 455 of 510 appearance rows). A behaviour description puts the original's walking reference rate at about 1.70 units per second on a short straight level route; its short running averages (4.29 to 4.64) include the start-up and the approach and are not a steady run rate, so they are consistent with 5.40 and do not confirm it. reone's `walkdist`/`rundist` stay unused for the core's speed (the stride measurement reads them as the ground distance of one clip cycle).

The conversion is integer. A rate in metres per second is read as exact millimetres per second (`parse_metres_mm`, no float), divided by the tick rate (60 Hz) and **rounded to nearest** into whole millimetres per tick (`crate::gait::rate_to_mm_per_tick`). The Normal row is 28 mm per tick for the walk (1.68 m/s, 1.2% under the table) and exactly 90 for the run; Fast (2.00 and 6.00) is 33 and 100; the slow row (1.25 and 2.50) is 21 and 42. A fractional carry would reproduce 1.70 exactly, but it makes the step vary by a millimetre and interacts with the lattice rule of amendment 2, so it is not done; the 1.2% is accepted as provisional. The speeds are stored per entity as before (`Entity::speed_mm_per_tick` is the run, `walk_mm_per_tick` the walk) and set once at load by `Reader::gait_speeds` for the player (its appearance row), for every GIT creature, for every `CreateObject` template (`Prepared::gait`) and for the party spawn kits. `World::gait_speeds(entity)` reads them back, and `module load` prints a `gait:` line with the counts.

**Fallback.** `PLAYER_SPEED_MM_PER_TICK` (75) and `PLAYER_WALK_MM_PER_TICK` (30) stay as the speeds of a creature whose content is missing: no `appearance.2da` or `creaturespeed.2da` (synthetic worlds), a `moverate` that is empty or names no row, a cell that is not a number, or a row whose rate is not positive. The last case is the five immobile appearance rows (0 and 0): a speed of zero would leave a scripted `MoveTo` waiting for ever, so they keep the fallback (provisional). A creature template's own movement-rate override (xoreos reads the UTC `WalkRate`) is not read.

### 2. The speed-effect cap

The multiplier of the speed effects is the summed percent (`100 + increases - decreases`, unchanged) over 100, **clamped to 0.125 to 1.5** (`SPEED_PERMILLE_RANGE`, 125 to 1,500 thousandths; the range was 0 to 400 percent). `EffectWorld::speed_percent`, which the creature sheet reports, is the permille over ten, toward zero: 12 at the floor, 150 at the cap. Per tick:

- **Run:** `base * permille / 1000` (integer, toward zero), at least `RUN_FLOOR_MM_PER_TICK` (17, which is 1.0 m/s at 60 Hz, 16.67 rounded), for a creature whose base run is positive.
- **Walk:** `base * permille / 1000`, with no floor, and **zero when that rate is at or below 0.1 m/s** (100 mm/s), compared on the unrounded product (`base * permille * 60 <= 100 * 1000`). The description leaves the comparison at the cutoff open ("around 0.1 or below"); inclusive is the provisional choice. A Normal walk (28) at 0.125 is 3 mm per tick (0.18 m/s) and moves; the cutoff reaches only the slowest rows (a walk of 0.70 at 0.125 is 0.09 m/s: zero).
- **The declaration rule stands:** an `EffectMovementSpeedDecrease` of 100 or more is deleted when applied (`deleted_by_value`), and an increase below 100 adds that percent while 100 or more is the resulting speed (`speed_increase_percent`). Only the clamp changed.
- The floor and cutoff apply to every creature that has a speed, with or without effects. No content row is below them (the slowest run is 1.40 m/s), so only effects reach them. These are rate-query results, not guarantees of movement admission; blocking and path completion are unchanged.

### 3. The start-up ramp (our design, provisional)

The original accelerates; its ramp is unknown. A creature that moves without a stop rises **linearly from 1/12 of its speed to its full speed over 12 ticks (0.2 s)**: on its k-th tick of movement (k from 0) the step uses `ceil(speed * min(k + 1, 12) / 12)` (`crate::gait::ramped_speed`: integer, never below 1 mm for a positive speed, applied after the effects and the floor). The counter `Entity::ramp_ticks` (`u8`) counts the ticks a non-idle locomotion has moved. It is zeroed when the entity is idle at the start of its movement phase, when a path arrives and while a state effect holds the entity. A new path or steer that replaces another with no idle tick between them (a turn, a gait change, a re-planned follow) keeps the speed. A blocked or held step keeps counting. The ramp costs about 5.5 ticks of travel per start: 0.5 m of a run and 0.15 m of a walk. Positions still never depend on the turn rate (decision 3).

### 4. Saves

`Entity` is saved state (ADR-0031 decision 1), so the speeds are in every Cotoroid save. The new counter has `#[serde(default, skip_serializing_if = "is_zero_u8")]`, so a world that has not moved encodes as before. The speeds change for every creature (75 and 30 become 90 and 28 on the Normal row), and the digest of a party spawn kit covers the kit's entity. An older checkpoint would restore creatures at the old speeds, mixed with the new ones for anything made after the restore, and fail the digest of any kit. ADR-0031 amendment 9 therefore moves the content fingerprint to `cotoroid-content-v7`: a checkpoint (and a recording, whose header holds `world_content`) made before this amendment is refused up front with a `content` mismatch, as amendments 7 and 8 did. They must be made again. `PROTOCOL_VERSION` (21) is unchanged: no command, event or snapshot field changes.

### 5. Consequences

- Every travel time and every replay hash changes from the first movement. The player runs 20% faster (90 against 75 mm per tick), walks 7% slower (28 against 30), and every start is on the ramp.
- The adapter's natural speed table (`gait_speeds.rs`) and the core now read the same rows, so the stride rate of a clip played at the measured ground speed is no longer off by the core's provisional constants.
- Creatures off the Normal row (55 of 510 appearance rows: 27 fast, 12 slow, 5 very fast, 3 very slow, 5 immobile, 3 at 5.00 and 10.00) now move at their own pace; the immobile five keep the fallback.

### 6. Tests

- `crates/cotoroid-core/src/gait.rs`: `the_normal_row_is_28_and_90_mm_per_tick`, `rates_round_to_nearest_and_bad_cells_are_none`, `the_ramp_is_linear_monotone_and_ends_at_full_speed`.
- `crates/cotoroid-core/src/effects/mod.rs`: `the_multiplier_is_the_summed_percent_clamped_to_an_eighth_and_one_and_a_half`, `a_run_is_at_least_one_metre_a_second_while_a_creature_can_move`, `a_walk_has_no_floor_and_is_zero_at_a_tenth_of_a_metre_a_second`.
- `crates/cotoroid-core/tests/effects.rs`: `speed_effects_scale_movement`, `a_speed_increase_is_capped_at_one_and_a_half_times`, `a_big_decrease_is_floored_at_an_eighth_and_a_run_keeps_one_metre_a_second`.
- `crates/cotoroid-core/tests/gait_speeds.rs`: `a_creature_takes_its_speeds_from_the_row_its_moverate_names`, `missing_content_or_a_row_without_a_positive_rate_keeps_the_constants`, `the_same_tables_give_the_same_speeds_every_load`.
- `crates/cotoroid-core/tests/steering.rs`: `a_steer_rises_linearly_to_full_speed_over_the_ramp`, `the_ramp_restarts_after_a_stop_and_does_not_after_a_turn`.
- `crates/cotoroid-core/tests/cotoroid_saves.rs`: `a_save_in_the_middle_of_the_start_up_ramp_resumes_exactly`.
- Tests that pinned a lattice position of a 75 mm step (`tests/blocking.rs`, `tests/steering.rs`, `tests/perception.rs`, `world.rs`) were rewritten to the property they meant: within one step of the wall, the line or the range, and the first step is the ramp's first step.

## Amendment 7 (2026-10-28): the leader walks through an idle party member that holds it

- **Status:** Accepted. Implemented in `crates/cotoroid-core/src/blocking.rs`, `world.rs`; `specs/movement.md` section 11.7. No protocol change, no saved-state change (the counter is `serde(skip)`).
- **Amends:** amendment 4, A.3 ("every creature is a body for every other, party members included") for one case.
- **Evidence.** After a terminal conversation in a base module the leader stood in a lane beside the terminal and a companion that had stopped within the follow distance of 2 m stood in the lane's mouth, 0.75 m from the leader, on the leader's path. A follower sets out only when it is farther than 3.5 m from the leader, so it never moved; the leader slid in front of its disc for 180 ticks, the path gave up (`failed unreachable`) and every later click did the same. Nothing was pushed because nothing is pushed (A.3). The same pattern ends any walk of the leader that has to pass a companion standing still in a corridor.
- **Decision.** For the **party leader** on a **path** (a `MoveIntent`, an `Interact` or `Attack` approach), the bodies of the **other party members** stop holding it in two cases: (1) its path has made no progress for `PARTY_YIELD_TICKS` (120 ticks, two seconds; under `GIVE_UP_TICKS`, 180), and (2) the step starts inside such a member's disc (the leader already overlaps it). Case 2 is the existing rule for a mover that starts inside a disc, made unconditional for a party member, so the leader that case 1 sent through does not stop again half-way. Nobody is moved: the member keeps its place and follows as before; for a moment the two discs overlap. Walls, doors, placeables and creatures outside the party hold the leader as before; party members are held by everything as before (a member's walk to its formation point is unchanged).
- **Not done.** A leader that is **steered** (a held key) is not given the pass: it has no stall count, and a player who holds a key into a companion can turn round. The original may move the companion instead (swap, shuffle aside); that is unknown.
- **Tests.** `an_idle_party_member_that_holds_the_leader_in_a_lane_is_walked_through`, `a_creature_that_is_not_in_the_party_is_never_walked_through_ps60a`, `a_party_member_walks_through_nobody_but_the_leader_does` (`crates/cotoroid-core/tests/blocking.rs`).
- **Hashes.** A run in which the leader's walk is held by a party member for 120 ticks or more has a new hash from that tick on.

## Amendment 8 (2026-10-28): a follower stuck behind a door it cannot open rejoins the leader

- **Status:** Accepted. Implemented in `crates/cotoroid-core/src/party/carry.rs` `rejoin_leader` and `formation_spot`; `world.rs` movement phase; `specs/movement.md` section 11.8. No protocol or saved-state change (the counter is `serde(skip)`).
- **Amends:** ADR-0027 decision 2 (the follow default) for one case.
- **Evidence.** The party arrives in front of a closed door. The formation point is 2.5 m behind the leader, which is the other side of the door's footprint; the walkmesh continues there, so both companions were put behind the door. A follower sets out when the leader is more than 3.5 m away; its path to the leader then crosses a closed transition door, which no mover can open by walking (amendment 4), and holds it for ever: 2,370 blocked steps and 503 give-ups in 1,300 ticks, so the leader fought alone and every fight was lost.
- **Decision.** A following member whose path **gives up** (`GIVE_UP_TICKS`, amendment 4) while the blocker is a **door that no follower can open** (a transition or a link, static or locked: `World::holds_followers`; a plain unlocked closed door is opened by walking into it, a placeable is gone round) **rejoins**: it is put at its formation spot around the leader, chosen as at an arrival (`formation_spot`) but skipping any spot whose straight line from the leader crosses such a door, and stops (`EntityMoved` announces the jump). The original warps party members that cannot reach the leader; the rule, the delay (the give-up time) and the spot are our guess. Arrival placement was left unchanged here (a first version that moved the arrival spots changed run 6 and every run after it); amendment 17 (2026-11-20) applies the rule to arrivals too.
- **Tests.** `a_follower_behind_a_door_it_cannot_open_rejoins_at_a_spot_it_can_reach` and `a_follower_behind_a_plain_closed_door_opens_it_and_does_not_rejoin` (`crates/cotoroid-core/tests/party.rs`).
- **Hashes.** A run in which a follower gives up against such a door has new positions from that tick on.

## Amendment 9 (2026-10-30): the leader walks through a creature that is not hostile to it

- **Status:** Accepted (decision of 2026-10-30: walking into a creature for a while makes it walkable through). Implemented in `crates/cotoroid-core/src/world.rs` (movement phase) and `blocking.rs` (`BlockingStats::npc_passes`, `serde(skip)`); `specs/movement.md` section 11.7. No protocol change. **No saved-state change**: the pass reads `Progress::stalled`, which is already saved (ADR-0031), and the pass list is rebuilt every tick from the world; the content fingerprint stays at v14 (nothing is released).
- **Amends:** amendment 7 (the pass for party members) and amendment 4 A.3 (every creature is a body for every other).
- **Evidence.** In a module the leader and an ambient random-walking creature met head-on in a lane about 870 mm wide; neither moved, and the leader's walk reached `GIVE_UP_TICKS` and failed `unreachable`. The cause was latent (an older build only avoided it by luck of timing). Only party members could be walked through.
- **Decision.** The set of bodies the **party leader** walks through (amendment 7's mechanism, unchanged: `Blockers::with_party_pass`, the same two cases, the same `PARTY_YIELD_TICKS` = 120, the same end condition: the pass lasts while the walk is stalled or while the leader's step starts inside the body's disc) is its party **plus every other living creature body that is not hostile to it in either direction** (`hostility(leader, other)` and `hostility(other, leader)` both not `Hostile`; neutral and friendly pass). A creature is looked at every tick, so a creature that turns hostile blocks again at once; a leader already overlapping one still leaves it.
- **Hostile creatures** keep blocking, as do doors, placeables and every other mover's view (followers and creatures are not given the pass).
- **Dead creatures** are not bodies (amendment 4) and never held the leader; nothing changes. **A creature in conversation with the leader**: the leader does not walk during a conversation, so nothing changes; a creature in a conversation with someone else is an ordinary non-hostile creature and is passed after the wait. **The target of the walk**: an `Interact` or `Attack` approach ends at its range (at most 1,500 mm touching, see `BODY_RADIUS_CAP_MM`, inside every range) before the leader overlaps the target, so the pass never carries the leader into its target; a `MoveIntent` to a point inside a creature's disc ends overlapping it, as with party members.
- **Not done.** A steered leader still gets only the overlap case (amendment 7). Creatures are not made visually transparent by the core; the frontend may read `npc_passes` later if a fade is wanted. No content was found that relies on a non-hostile creature physically blocking the player; if one is found, the data-driven keep-solid rule must be content (a flag), not an `if`.
- **Tests.** `crates/cotoroid-core/tests/blocking.rs`: `a_neutral_creature_standing_in_the_lane_is_walked_through_before_the_walk_gives_up`, `a_friendly_creature_is_walked_through_too`, `a_hostile_creature_still_blocks_the_leader`, `a_dead_creature_in_the_lane_never_blocked_in_the_first_place`, `only_the_leader_walks_through_a_neutral_creature`, `the_pass_through_run_is_deterministic`, `a_save_taken_while_the_leader_waits_resumes_to_the_same_pass`; the party member test (`..._ps60a`) is kept; `a_creature_that_is_not_in_the_party_is_never_walked_through_ps60a` is replaced; `a_path_follower_waits_behind_a_creature_it_cannot_pass_then_gives_up` now uses a hostile creature.
- **Hashes.** Any run in which the leader's walk is held by a non-hostile creature for 120 ticks has new positions from that tick on.

## Amendment 10 (2026-10-30): the snapshot lists the creatures the leader is walking through

- **Status:** Accepted (decision of 2026-10-30: there are no shove animations, so the frontend fades the passed creature). Implemented in `crates/cotoroid-core/src/blocking.rs` (`World::update_passing`, `BlockingState::passing`) and `world.rs` (movement phase, `snapshot`); `crates/cotoroid-protocol/src/lib.rs` (`WorldSnapshot::passing`); `specs/movement.md` section 11.7.
- **Amends:** amendment 9 (it said the core does not make creatures transparent and that a frontend may read a counter later).
- **Protocol.** `WorldSnapshot.passing: Vec<EntityId>`, in handle order, added under **v28** (introduced before release; no bump) with `#[serde(default, skip_serializing_if = "Vec::is_empty")]`: an ordinary snapshot encodes exactly as before and an older snapshot reads with an empty list.
- **Meaning.** A creature is listed from the tick the leader's walk has been held for `PARTY_YIELD_TICKS` (120) and its body overlaps the leader's, for as long as the two discs overlap (the same end condition as the pass itself), and not after. A creature hostile to the leader in either direction is never listed. Party members passed under amendment 7 are listed too: it is the same mechanism and the same set.
- **State.** The list is held in `BlockingState::passing` (`serde(skip)`): derived each movement phase from the leader's stalled walk and the body positions, so **no save field** and the content fingerprint stays **v14**. A save taken mid-pass restores with an empty list until the next stall; the creature is then simply opaque. The core never reads the list.
- **Determinism hash.** The hash covers `[events, snapshot]` as JSON, so every snapshot field is in it. The list is omitted while empty, so a run in which the leader never passes a creature keeps its hash; a run with a pass has a new hash from the first listed tick (positions already changed from that tick, amendment 9).
- **Frontend (presentation only).** `frontends/godot/scripts/pass_fade.gd`: a listed creature fades to 38 percent opacity over 0.2 s and back over 0.3 s, through `GeometryInstance3D.transparency` on every model mesh under its holder (body, head, weapons, gear); name tags, debug dots, projectile quads and the halo beacon are skipped. The shadow is left as it is. The hover halo (`material_overlay`) and the click box are not touched.
- **Tests.** `the_creature_is_flagged_from_the_pass_until_the_bodies_part`, `a_hostile_creature_is_never_flagged`, `a_pass_through_a_party_member_flags_it_too` (`crates/cotoroid-core/tests/blocking.rs`); `the_passing_list_is_left_out_of_the_wire_form_while_empty` (protocol); `an_entity_in_the_snapshots_passing_list_reads_as_passed_through` (`cotoroid-godot` stepper); `godot_pass_fade_runs_and_passes` (`smoke/pass_fade.tscn`).

## Amendment 11 (2026-11-06): scripted moves walk when `bRun` is false

- **Status:** Accepted (2026-11-06: every ignored cutscene argument is built). Implemented in `crates/cotoroid-core/src/locomotion.rs` (`Locomotion::Path::walk`, `Locomotion::gait`), `world.rs` (`World::begin_move_at`, the movement phase), `script/state.rs` (`Action::MoveTo::walk`, `Action::MoveAway::walk`), `script/routines.rs` and `script/move_routines.rs` (the four move routines and `ActionMoveAwayFromObject`), `script/actions.rs`.
- **Amends:** decision 1 (`EntityView::gait` was `Run` on every path; script `bRun` was ignored) and ADR-0012 amendment 5 (`bRun` ignored by the forced moves and by `ActionMoveAwayFromObject`).
- **Finding.** In the first module, a scripted creature is sent with `ActionMoveToObject(wp, FALSE, 1.0)` to a waypoint beside a low static camera that frames the next line; at the run rate he reached it in under a second and stood a metre from the lens for the rest of the shot. Over the K1CP scripts, `bRun` is a constant false at 458 call sites of the four move routines and true at 350 (`cotoroid-cli ncs args`); `ActionMoveAwayFromObject` runs at 455 and walks at 6.
- **Decision.** `ActionMoveToObject`, `ActionMoveToLocation`, `ActionForceMoveToObject`, `ActionForceMoveToLocation` and `ActionMoveAwayFromObject` read `bRun` (argument 2; omitted is the declared default, false). False walks the planned path at the creature's walk rate (`creaturespeed.2da` `walkrate` through `appearance.2da` `moverate`, already loaded as `walk_mm_per_tick`, scaled by speed effects like the steer's walk) and the snapshot reports `Gait::Walk`; true runs it as before. A creature whose walk rate is 0 runs. Every other path (a `MoveIntent`, the follow default, the synthetic wanderer, an interaction's approach, `ActionRandomWalk`) runs as before.
- **Evidence.** The `nwscript.nss` declarations name `bRun` on every move routine; behaviour descriptions give scripted walking in the original (a scripted walk later resubmitted as a run; a scripted walking return) and put the walking reference rate at 1.70 units per second, the Normal `walkrate`.
- **Saves.** `Locomotion::Path::walk`, `Action::MoveTo::walk` and `Action::MoveAway::walk` are `#[serde(default, skip_serializing_if = "is_false")]`: a running move saves exactly as before and an older save reads as running. No protocol change (v39): `EntityView::gait` already carried `Walk` for steers.
- **Determinism hash.** A run in which no script asks for a walk keeps its hash; any other run changes from the first walked step.
- **Frontend.** Unchanged: the stepper already picks the walk clip for `Gait::Walk` (`stepper.rs`), at the stride rate (A2).
- **Open.** `ActionRandomWalk` still runs; its gait in the original was not known then.
- **Tests.** `crates/cotoroid-core/tests/objects_moves.rs`: `a_scripted_move_with_brun_false_walks_at_the_walk_rate_and_reports_walk`, `a_walked_move_steps_at_the_creatures_walk_rate`, `moving_away_with_brun_false_walks`, `a_walked_move_survives_a_save_and_a_running_one_saves_as_before`.

## Amendment 12 (2026-11-07): a random walk walks

- **Status:** Accepted (2026-11-07; medium confidence). No protocol change (v39 stays).
- **Decision.** `ActionRandomWalk` legs are walked at the creature's walk rate and the snapshot reports `Gait::Walk`, as `bRun` false does in amendment 11. This answers the open item of amendment 11 (its gait in the original was not known): a behaviour description gives it. The synthetic wanderer, the follow default, `MoveIntent` and an interaction's approach still run. The legs, home point and queue handling are in ADR-0012 amendment 16.
- **Tests.** `crates/cotoroid-core/tests/objects_random_walk.rs`: `a_leg_is_walked_not_run`.

## Amendment 13 (2026-11-09): a steered leader yields too

- **Status:** Accepted (2026-11-09). No protocol change (v39 stays).
- **Decision.** The stall of amendments 7 and 9 now also counts on a steered walk: a tick in which a creature stops the step, or bends it to less than half its length forward. A step not so held ends the stall. The leader passes after `STEER_YIELD_TICKS`, 30 ticks (provisional), against 120 for a path, because the player is holding the key toward the spot. Who can be passed is unchanged: the party and creatures neither side is hostile to.
- **Tests.** `crates/cotoroid-core/tests/blocking.rs`: `a_steered_leader_walks_through_a_party_member_in_half_a_second_pt12_3`, `a_steered_leader_is_still_stopped_by_a_hostile_creature_pt12_3`.

## Amendment 14 (2026-11-16): paths go round placeables

- **Status:** Accepted (2026-11-16: an attack walks in a straight line at the enemy and sticks on whatever stands in the way). No protocol, save-schema or fingerprint change (v39 stays).
- **Problem.** A path is planned on the area walkmesh, which knows the walls but not the placeables standing on the floor. In an open room the path to an enemy was the straight line, through any crate, console or table between, and the walker could only slide along the footprint (amendment 4); a concave shape, or two boxes close together, held it until it gave up, and the attack failed `Unreachable`.
- **Decision.** `World::plan_move` (every planned move: `MoveIntent`, `MoveTo`, the `Interact` and `Attack` approaches and their chase, the follow default) checks the walkmesh path against the active **placeable** footprints. If a leg touches one, `crate::detour` plans a route on a local grid (250 mm points over the bounding box of the path widened by 4 m, at most 192 per axis; A* over eight neighbours; steps must run straight on the walkmesh, touch no placeable and keep the mover's body radius plus 150 mm from them, falling back to the radius alone), pulled tight into corners. If none is found the walkmesh path stays (the old slide and give-up). Grid size, margin and clearance are **provisional** (our design; the original's planner is unknown).
- **Not planned round.** Closed doors (a door fills its doorway, and walking into one opens it or runs its blocked script, `GetBlockingDoor`) and creatures (they move; the slide of amendment 5 goes round a body).
- **Mid-walk replan.** When rounding moves a walker off the mesh, `walk_path_gated` now plans again only the leg to its next corner and keeps the corners after it, so a detour is not cut back to the straight line.
- **Tests.** `crates/cotoroid-core/src/detour.rs` (unit tests: a clear path is left alone, a crate on the line is walked round, a gap between crates is used, a walled-in goal keeps the walkmesh path, an inactive footprint is no obstacle, determinism); `crates/cotoroid-core/tests/blocking.rs`: `an_attack_walks_round_a_placeable_on_the_straight_line` (fails without the detour), `the_detour_round_a_placeable_is_deterministic`, and `a_walk_into_a_placeable_goes_round_it` now expects no blocked step.

## Amendment 15 (2026-11-17): an immobile creature never moves

- **Finding.** Amendment 6 kept the fallback speeds for a `creaturespeed.2da` row whose rates are not positive, so that a scripted move could not hang on a speed of zero. The rows with both rates zero are the immobile appearances; with the fallback the turrets of a late module (200 hp, ranged) walked from their posts: in one run three of them walked 15 to 24 m to the waiting party, and one of them made 202 attacks before the party died. A turret in the original fires from where it stands.
- **Rule.** An `appearance.2da` row whose `moverate` names (by row, `2daname` or `label`) a `creaturespeed.2da` row with `walkrate` and `runrate` both exactly zero is immobile. A creature of that appearance never moves: the movement phase leaves it idle whatever gave it a path or a steer, and a `MoveTo` or `MoveAway` at the front of its queue ends at once where it stands (as a body's does, ADR-0022 amendment 30). It still turns, attacks, casts and jumps (`ActionJumpTo…`). Its speeds stay the fallback constants (unused). The set is static content, read at module load and at restore, not saved, so saves made before this amendment get it too.
- **Contract.** No protocol, save-schema or fingerprint change.

## Amendment 16 (2026-11-18): an attack does not walk into a door that stays shut

- **Status:** Accepted. No protocol, save-schema or fingerprint change (v40 stays).
- **Finding.** Amendment 14 leaves closed doors out of the path plan. Hostiles in rooms behind a locked door drew a straight path through the door; each attack slid along it and gave up only by the blocked-walk rule (`GIVE_UP_TICKS`, 3 s), so an attacker working through a roomful of such hostiles spent its time walking into the door. Several runs stalled this way in a module.
- **Rule.** An attack or power approach (`goal.chase`) whose planned corners meet a closed door that does not open when walked into (locked, or not a plain door) ends `Unreachable` at once, unless that door is the target itself (bashing a door is unchanged). Plain doors that open when walked into, and doors already open, do not stop the approach. Ordinary interactions are unchanged.
- **Backstop.** A path follower that gets no nearer its next corner for `NO_PROGRESS_TICKS` (300 ticks, 5 s), blocked or not, gives up like a blocked one. `Progress.idle` is saved only when not zero.
- **Tests.** `crates/cotoroid-core/tests/blocking.rs`: `an_attack_on_a_hostile_behind_a_locked_door_ends_unreachable_at_once`, `an_attack_through_a_door_that_opens_when_walked_into_still_walks_up_to_it`, `a_locked_door_that_is_open_blocks_no_attack_approach`; unit test `blocking::tests::a_follower_that_gets_no_nearer_is_idle_blocked_or_not_and_a_slow_one_is_not`.

## Amendment 17 (2026-11-20): members arriving in a module stand where they can reach the leader

- **Status:** Accepted (2026-11-20). No protocol, save-schema or fingerprint change (v40 stays).
- **Amends:** amendment 8, last sentence ("Arrival placement is unchanged").
- **Finding.** Amendment 8 fixed the follower that is already stuck; arrival still put members there. In a module's office the two followers arrived about 1.7 m behind the leader, beyond the office's transition door. The leader fought two enemies alone, and once the leader fell no follower could reach them: every attack ended `Unreachable` (amendment 16) and the run stalled (5 of 10 runs).
- **Decision.** Members carried into a module (`admit_members`) take their formation spot with `reachable = true`, the rule a rejoining follower uses: a spot whose straight line from the anchor crosses a door that no follower can open is skipped, and the next clear walkable ring point is taken. A plain unlocked door is no obstacle. Gathering members within the same module or at a save start (`gather_members`) and the party selection screen keep `reachable = false`.
- **Measure.** A sweep over seeds 1..64 measured it neutral (590 against 587), and it removed the office stall. It was merged.
- **Hashes.** A run whose arrival spot used to lie beyond such a door has new positions from that arrival on.
- **Tests.** `crates/cotoroid-core/tests/party.rs`: `arriving_members_stand_on_the_leaders_side_of_a_door_they_cannot_open_adr15`, `arriving_members_may_stand_beyond_a_plain_closed_door_adr15`; `a_follower_behind_a_door_it_cannot_open_rejoins_at_a_spot_it_can_reach` now places its member behind the door itself (`World::test_set_position`).

## Amendment 18 (2026-11-25): a created or jumped creature stands on free ground

- **Status:** Accepted (all requirements provisional, confidence medium). No protocol, save-schema or fingerprint change.
- **Finding.** The party ship's enter script makes two creatures with `CreateObject` at one waypoint's location. Both stood on exactly that point, inside each other, and the conversation camera framing them stood inside both bodies (fixed in the frontend first).
- **Decision.** `crates/cotoroid-core/src/placement.rs`. Safe-location resolution: the requested point is taken when it is walkable, unoccupied and outside every active footprint; else square rings around it, 1 m apart, candidates 1 m apart along each ring, nearest first and ties counter-clockwise from east (Cotoroid's order; the behaviour description is `EQUIVALENT`), each snapped to the walkmesh and required to have a path from the requested point. Occupied: closer than the sum of the two personal spaces (`appearance.2da` `perspace`, else the blocking radius when a row has none) to a live creature, or inside a closed door's or a placeable's footprint. `CreateObject` of a creature searches 20 m and, with nothing free, uses the requested point anyway. `JumpToLocation`, `ActionJumpToLocation`, `JumpToObject` and `ActionJumpToObject` search 20 m and, with nothing free, fail without moving the creature. A moved creature keeps the facing it was given. Creatures that overlap at rest are not pushed apart (as before).
- **Not built.** Party placement on module entry and leader jumps (5 m): members keep their formation rule (amendment 17). Incapacitated creatures still occupy ground (only the dead do not). Encounter spawns, a restored save's creatures, the forced-move timeout jump and a stranded follower's snap keep their own placement.
- **Hashes.** A run in which a script creates a creature on taken ground, or jumps one onto it, has new positions from then on; a jump to ground with nothing walkable within 20 m no longer moves its creature.
- **Tests.** `crates/cotoroid-core/tests/spawn_placement.rs` (7 tests); `placement::tests` (the ring order).

## Amendment 19 (2026-11-26): a placement candidate is reachable round the placeables

- **Status:** Accepted. Refines amendment 18's test "required to have a path from the requested point". No protocol, save-schema or fingerprint change.
- **Finding.** A script jumps the player to a creature with `JumpToObject`. The creature stands there, so the ring search ran, and its first candidate, 1 m east, lay just outside a placeable's bars, in a strip about 300 mm wide between the bars and the walkmesh edge. The walkmesh alone reaches it through the bars, so it counted as reachable. The player was then held by the placeable on every step and the bot's runs stalled there (4 of 16 runs).
- **Decision.** A candidate other than the requested point must be reachable round the active placeable footprints as well: when the walkmesh path to it touches one, the detour planner (amendment 14) must find a way round with the creature's blocking radius (`body_radius_mm`), as the creature would walk. A placeable whose footprint holds the requested point is left out, as a creature inside a footprint is never held by it. At most `PLACEMENT_DETOURS` (16) candidates of one placement may need the detour search; after that a candidate whose walkmesh path touches a placeable counts as unreachable. Closed doors are not part of this test, as in the detour planner.
- **Hashes.** A placement whose first free candidate lay behind a placeable now picks a later one.
- **Tests.** `a_jump_does_not_land_behind_a_placeable_it_cannot_walk_round` (`crates/cotoroid-core/tests/spawn_placement.rs`).

## Amendment 20 (2026-12-11, KotOR II): a path goes round a closed static door

- **Status:** Accepted, **provisional**. Amends amendment 14 ("closed doors are left out of the path plan") for static doors only. No protocol, save-schema or fingerprint change.
- **Finding.** On a ship's command deck the shortest walkmesh path from the arrival to a console runs through a door that is locked and `Static=1`. Closed doors are planned through because walking into one is how it opens; a static door never opens that way, is no target and cannot be unlocked. The leader slid along it until it gave up (`GIVE_UP_TICKS`), and the console ended `Unreachable`, although an open way round exists.
- **Rule.** When the planned path touches the footprint of a closed static door, the area path is planned again over the legs that meet no such door. With no other way the first path stays, so the walker goes up to the door and gives up as before. Doors that are only locked are still planned through: a click there walks up to the door, and whether the original plans round it is unknown.
- **Hashes.** Only a walk whose shortest path crosses a closed static door changes.
- **Tests.** `crates/cotoroid-core/tests/blocking.rs`: `a_path_goes_round_a_closed_static_door_nobody_can_open`, `with_no_way_round_a_static_door_the_path_stays_as_it_was`, `a_locked_door_that_is_not_static_is_still_walked_up_to`.

## Amendment 21 (2026-12-12, KotOR II): a path goes round every shut door that walking does not open

- **Status:** Accepted, **provisional**. Widens amendment 20 from static doors to every closed door that stays shut when walked into. No protocol, save-schema or fingerprint change.
- **Finding.** On a ship's crew deck the shortest path to the door to the engine deck runs through a blast door that is locked, wants a key that has no name and cannot be bashed, but is not static. The leader slid along it for three seconds and the door beyond ended `Unreachable`, although an open way round exists.
- **Rule.** The planner treats as a wall every closed door for which `opens_when_walked_into` is false: locked, static, or leading to another module. That is the test attacks already use (amendment 16). Unlocked plain doors are planned through and open on contact, as before. A shut door within `DOOR_TARGET_MM` (250 mm) of the point walked to is the target, not an obstacle. With no other way the first path stays, so a click beyond a locked door still walks up to it.
- **Effect on fights.** An attack on a target behind a locked door walks round when there is a way; before, it ended `Unreachable` at once. With no way round it still does.
- **Hashes.** Only a walk whose shortest path crosses such a door, with another way open, changes.
- **Tests.** `crates/cotoroid-core/tests/blocking.rs`: `a_path_goes_round_a_locked_door_when_there_is_a_way`, `with_no_way_round_a_locked_door_the_walk_still_goes_up_to_it`, `a_door_that_opens_when_walked_into_is_walked_through`, `a_walk_to_the_locked_door_itself_is_not_sent_round_it`.

## Amendment 22 (2026-12-12, KotOR II): a slit beside a closed door is closed

- **Status:** Accepted, **provisional**: the width (`DOOR_SLIT_MM`, 200 mm) is ours. Both games. No protocol, save-schema or fingerprint change.
- **Finding.** A door's closed walkmesh often ends a few millimetres short of the wall it closes against: 6 to 12 mm at the front door of a flat. Movers are points when tested against doors, so a walk that slid along the locked door went round its end. The player left a scripted confinement before it had begun, and the scene there never ran.
- **Rule.** When an area's footprints are built, each corner at either end of a door's long side is checked: when the floor ends within 200 mm beyond it, the segment from the corner to the first point off the floor belongs to the closed door. It stops a step, counts as walking into the door (an unlocked one opens) and is gone when the door is open. A wider gap stays a gap.
- **How common.** 82 of 959 doors of KotOR II's modules and 45 of 731 of KotOR I's had such a slit.
- **Saves.** The segments are worked out again from the floor and the door (not serialized), so a save's geometry digest (ADR-0031 amendment 29) is what it was and every save still loads.
- **Hashes.** Only a walk that went through such a slit changes.
- **Tests.** `blocking::nobody_slips_through_the_slit_between_a_shut_door_and_the_wall`, `blocking::a_path_ends_at_a_locked_door_with_a_slit_beside_it`.

## Amendment 23 (2026-12-12, KotOR II): a path goes round every closed door

- **Status:** Accepted. The behaviour description covers KotOR II only (medium, unverified live). No protocol, save-schema or fingerprint change.
- **Rule, KotOR II.** The planner treats every closed door as a wall, also one that opens when walked into, and takes another way if one exists. With no such way it looks for one round the doors that stay shut (amendment 21), and else walks up to the door, which opens on contact if it can. Scripted moves and followers use the same rule. `GameTraits::paths_avoid_openable_doors`.
- **KotOR I** keeps amendment 21: the description leaves it open.
- **Confirms** amendments 20 and 21 for KotOR II. Not answered: the width of a slit beside a door (amendment 22) and acting across a shut door (ADR-0020).
- **Effect.** The leader may take a longer way instead of opening a door in between.
- **Test.** `blocking::kotor_ii_goes_round_a_door_that_would_open_when_there_is_a_way`.

## Amendment 24 (2026-12-12, KotOR II): a body keeps its personal space from the edges of the floor

- **Status:** Accepted, **provisional** in what saves cannot show (below). Both games. No protocol, save-schema or fingerprint change.
- **Finding.** Outside a station the walkway is 0.32 m wider, on the inside of its bend, than the trigger across it. The shortest path hugs that side, so the player walked past the scene that sets the rest of the module going. The edge there is a wall: a body with any width cannot pass.
- **Evidence.** The saves of the original games, read for the distance from each creature to the nearest edge of the walkable floor. The player: in KotOR II the nearest is 0.558 m; in KotOR I the nearest is 0.378 m; with bodies that keep no distance a number of these players would be expected nearer than that. Creatures that had moved from where the area's file puts them, with a `perspace` of 0.35 m: in both games only a handful stand nearer than 0.35 m, with a clear heap just above it. Larger bodies keep their own larger distance in the same way: those of 0.6 m in KotOR II from 0.61 m on, those of 0.9 m or more from 0.96 m on, with one exception of 0.42 m for a body of 0.75 m. The distance is the `appearance.2da` column `perspace`, not `creperspace` (0.4 m for the same bodies) and not `hitradius` (0.25 m).
- **Rule.** A body stays `perspace` away from every edge of the walkable floor. A step that ends nearer is pushed back out, so a body that walks into a wall slides along it at that distance. The corners and the end of a planned path are moved out in the same way before it is walked. The value is the one placement uses (amendment 18), capped at 0.75 m like the blocking radius.
- **What is an edge.** A side of a walkable face with no walkable floor beyond it (40 mm out, within 0.6 m in height), looked at in pieces of 0.1 m. Sides that the mesh leaves unlinked inside a floor are none.
- **Where the body does not fit** (ours): a path goes on as it is, so nothing that could be walked to before is cut off; a steered body holds still. A body that stands too near an edge, from an older save or a script's jump, comes off it over a few steps.
- **Between a creature and a wall** a path follower waits when the way past leads into the wall, instead of being pushed to and fro.
- **Not covered.** The sides of placeables and closed doors: they stop a body's centre as before (amendment 4).
- **Cost.** The edges are derived from the mesh when first asked for, and are not saved.
- **Hashes.** Every walk near a wall changes.
- **Checked.** The player sent to the two farthest points of every module of both games (410 walks), with the old rule and the new one: the same speed, and the walks that end elsewhere end in a fight or a conversation.
- **Tests.** `walkmesh::walls::tests::*_am24` (3), `blocking::a_steered_body_slides_along_a_wall_its_personal_space_away`, `blocking::a_path_rounds_a_corner_and_ends_its_personal_space_off_the_walls`.

## Amendment 25 (2026-12-13): KotOR I goes round every closed door too

- **Status:** Accepted, both games (medium, unverified live). Amends amendment 23. No protocol, save-schema or fingerprint change.
- **Rule.** The rule of amendment 23 now holds in both games, so `GameTraits::paths_avoid_openable_doors` is gone: a path takes a way round any closed door if there is one, else a way round the doors that stay shut, else it walks up to the door, which opens on contact if it can.
- **Effect.** In KotOR I a walk may go the longer way through doors that stand open instead of opening one on the straight line. Hashes of such walks change.
- **Open.** The slit beside a door, acting across a shut door, and which properties stop a door from opening on contact (low).
- **Test.** `blocking::a_path_goes_round_a_door_that_would_open_when_there_is_a_way`.

## Amendment 26 (2026-12-13): a body keeps its personal space from placeables and closed doors too

- **Status:** Accepted, both games. No protocol, save-schema or fingerprint change. Widens amendment 24 and replaces its "not covered" and its cap; amends amendments 4, 14 and 22.
- **Behaviour description.** The same distance (`perspace`) holds at the edges of the floor, at placeables and at closed doors, for the player, followers, other creatures and scripted walks, without an upper limit. A gap narrower than the body is no way. Static analysis only, high for KotOR II and medium for KotOR I, unverified live.
- **Evidence in the original saves.** Every module state in the saves was read, creatures that had moved from where the area's file puts them, each place counted once. In both games almost none stand nearer than `perspace` to a placeable or a closed door, with a clear heap just beyond it. Without the rule about 20 and 30 moved creatures would be expected nearer to a placeable. KotOR II agrees with the description. KotOR I agrees on the whole, with a few exceptions, among them one player 0.21 m and one companion 0.18 m from a placeable. For closed doors in KotOR I there are too few to tell.
- **The cap.** Dropped. Of the moved creatures with a `perspace` above 0.75 m one stands nearer to a wall than its own value, and many stand within half a metre beyond it. The disc that stops other creatures stays capped (amendment 4), and so does the distance for placing a creature (amendment 18).
- **Rule, steps.** A step that ends nearer than `perspace` to a placeable or a closed door, and nearer than it starts, is blocked: the body stands or slides there instead of at the side itself. A body that already stands nearer may leave.
- **Rule, paths.** The corners and the end of a path are moved clear of walls, placeables and closed doors. A path that passes nearer than `perspace` to a placeable is planned round it on the grid of amendment 14, which now keeps the same distance from the walls, and from closed doors the path does not lead into. The crate that is walked to is no obstacle to the last step.
- **Rule, doors.** Walking into a closed door opens it when the body, not its middle, reaches it. Passing beside one does not. A gap beside a closed door belongs to the door when the body does not fit through (gaps up to 0.7 m; before, 0.2 m for everyone). 64 more doors of KotOR I and 71 of KotOR II have a gap between 0.2 and 0.7 m. A bot run most likely passed a locked door of KotOR II this way: it looted a container behind it before it had opened it.
- **Rule, reach.** An act is in range as before, or when the actor stands at the side of the object, or of what it stands on, and its middle is within the range and 0.9 m. Without this a body kept 0.35 m off could no longer use a large container.
- **Where the body does not fit** (ours, as in amendment 24; the description says the walk fails). With another way that fits, that one is taken. With none: a way with 0.15 m to each side; else the path goes on as it is, and the body follows it as near to things as it leads. A body held for half a second, or put down in a nook, is stopped by placeables with its middle only, as before. This is meant to cut nothing off. In the checks two long walks and two talks that arrived before no longer do, and many more uses now work. A steered body stops.
- **A corner a creature stands on** is left out when the next one can be walked to straight. Paths round crates have more corners on open floor, and a walker circled such a creature until it gave up.
- **The end of a path** is moved 1 m at most; a body that would need more keeps 0.75 m there, so it still reaches a target in a corner with a melee weapon.
- **Hashes.** Every walk near a placeable or a closed door changes.
- **Open.** The limits of 0.15 m, half a second and 1 m, and the exceptions in KotOR I.
- **Tests.** `*_am26`: `tests/blocking.rs` (9), `detour::tests` (3).

## Amendment 27 (2026-12-13): a new order starts with a clean count

- **Status:** Accepted, both games. No protocol, save-schema or fingerprint change. Amends amendment 4.
- **What was wrong.** A walk is given up after 180 blocked ticks, or 300 ticks, without progress. The count was started again only when the goal was another point. A second walk to the same point went on with the count of the first, and measured its progress against the nearest the first had come. So after a few walks to one object, or one that was given up, each further click on it could end at once as `Unreachable`.
- **Rule.** The count starts again with every new order (another command or another action). The same action planning again keeps its count. Following keeps it too, as before: it is one order for as long as it lasts.
- **Effect on the walk through a party member (amendment 7).** A leader held by a follower who is sent to the very same spot again waits the 120 ticks again, as it already did for any other spot.
- **Hashes.** A run changes where a creature walks to the same point twice in a row and is blocked, or takes more than 300 ticks.
- **Test.** `blocking::a_walk_ordered_again_to_the_same_spot_is_tried_afresh`.

## Amendment 28 (2026-12-14, KotOR II): a companion that follows walks through what the leader would

- **Status:** Accepted, both games. No protocol, save-schema or fingerprint change. Extends amendment 7 from the leader to its followers.
- **What was wrong.** A held leader passes through its party and through creatures that are not hostile to it after 120 ticks. A follower had no such pass, and planning anew every half second started its count again. In a city module four fighting creatures filled a passage, and the companions stood 70 m behind while the leader fought alone.
- **Rule.** A companion that follows (`MoveCause::Follow`) and is held for `PARTY_YIELD_TICKS` passes through the bodies the leader would: the party, and living creatures not hostile to the leader in either direction. Hostile creatures, doors and placeables still hold it. The count of held ticks lasts through the replans of one follow.
- **Hashes.** A run changes where a follower is held by another body for 120 ticks.
- **Tests.** `*_am28` in `tests/blocking.rs` (3).

## Amendment 29 (2026-12-14, KotOR II): a save keeps who the leader is walking through

- **Status:** Accepted, both games. An additive saved field; no protocol bump. Amends amendment 10.
- **What was wrong.** Amendment 10 left the list out of saves and expected a save made in the middle of a pass to load with an empty one. The snapshot holds the list, and a save loads only when the loaded world gives the same snapshot, so such a save was refused for good ("does not reproduce the save"). A quicksave while squeezing past a companion in a doorway was enough.
- **Rule.** `BlockingState::passing` is saved, `serde(default, skip_serializing_if)`: left out while empty, so every save that loads today keeps its bytes and needs no migration. Still no rule reads it.
- **Old saves.** One made in the middle of a pass before this stays refused.
- **Test.** `blocking::a_save_made_while_the_leader_walks_through_a_creature_loads`.

## Amendment 30 (2026-12-14, KotOR II): the way round reaches past what stands in the way

- **Status:** Accepted, both games. Amends amendment 14. No protocol bump.
- **What was wrong.** The detour grid reaches `DETOUR_MARGIN_MM` (4 m) past the start and the corners. The ends of a parked ship lie outside it, so no route was found and the walkmesh path stayed as it was, through the ship.
- **Rule.** When no route is found and the path touches an active placeable footprint, the search is made once more with a margin larger by the longest side of the widest footprint it touches, at most `DETOUR_WIDE_MAX_MM`. Routes found with the first margin are unchanged.
- **Hashes.** A run changes where the first search found nothing and the second does.
- **Test.** `detour::tests::what_is_wider_than_the_margin_is_walked_round_too`.

## Amendment 31 (2026-12-15, KotOR II): an attack held by creatures looks for a way round them

- **Status:** Accepted, both games, provisional. Amends amendments 4 and 14. No protocol, save-schema or tick-model change.
- **Finding.** Creatures were never planned round, as the slide goes round one body well. It does not leave a pocket made by several.
- **Rule.** When the walk of an attack or a power gives up, the actor plans once more with every living creature but the target as ground to keep out of, at the sum of the two radii. The new way has its own count of ticks without progress. If it gives up too, the act ends `Unreachable`.
- **Not changed.** Walks that are not part of an attack or a power, and every walk that is not held.
- **Hashes.** A run changes only where such a walk gave up before.
- **Test.** `blocking::an_attack_held_by_the_creatures_before_its_target_walks_round_them_am31`.

## Amendment 32 (2026-12-16): a walk is planned round creatures

- **Status:** Accepted, both games (the behaviour description is medium, unverified live; the distance is confirmed by original saves). Amends amendments 4 (A.3, A.5), 5 and 14, and replaces amendment 31. No protocol or tick-model change. Three additive saved fields of a walker's progress, left out while zero, so no migration.
- **Finding.** Only an attack or a power that had been held for three seconds was planned round creatures. Every other walk went straight at them and slid.

| Behaviour described | Decision |
|---|---|
| Planned round from the start | Taken. `World::plan_move` leads the path round the creatures on its next 20 m; a walker looks again every 60 ticks. The 20 m and the second look are ours |
| Who counts | Taken: every other living creature, standing or walking, whatever its side. The one walked to does not count. What sets the "skip condition" is unknown, so nobody has it |
| The sum of both `creperspace` + 0.01 m | Taken, for steps and for plans (before, the sum alone). The cap of 0.75 m on one body stays for now, see below |
| The distance an attack aims for | Not taken. Our reach (0.62 m and both radii, 1.42 m for two people) lies beside the described 1.4 and 1.5 m, and which weapons take the other branch is unknown |
| A held attack approaches again | Taken, once: from where everybody stands then. When that walk is held too the act ends `Unreachable`. The change to another target belongs to walls and doors, and is not built |
| A held walk ends after more than five bumps | Taken for creatures. A bump counts when the walker stands, or has slid for 15 ticks without getting on, and 15 ticks after the last one; getting on clears the count. A walk with no way ends after about a second and a half instead of three. The 15 ticks are ours. Doors and placeables keep `GIVE_UP_TICKS` |
| What ends a held attack | Unknown, as before |
| One rule for all | Taken: the player, companions, enemies, both games |
| Pushing | Taken, with a narrower gate than the description: the pushed one stands idle, with nothing on its queue but a wait or a wander, is not in a conversation, held by an effect or immobile, and is not in a fight unless the leader pushes. Nobody pushes the party leader. It is put 0.1 m beyond the sum, away from the walker or up to 27 degrees to either side, where it has room |
| The way round | Taken: 0.2 m beyond the sum where there is room, else the least distance, on either side |

- **The earlier rule stands.** The leader, and a companion that follows it, still walk through one that is not hostile after two seconds (amendments 7, 9, 28). Such a one is not pushed and does not end the walk. So a companion in a corridor does not shut it: a path with no way round it stays as it was.
- **Bounds.** One walk answers at most five bumps with a push or a way round. Without that a walker circled somebody who stood at its goal, as each new way started its progress afresh. One nearer to the goal than the least distance is not planned round.
- **Only the stretch that meets them.** The path is planned anew from about 1 m before the creatures to 1 m after, on the grid of amendment 14. Creatures less than 3 m apart along the path are taken together. A way needs the body's room from walls, placeables and doors. With none, a way that keeps it from placeables and doors only is taken, so that a large body is not shut in beside a foe. A follower whose walk ends starts its next plan with a clean count.
- **Evidence in the original saves.** Pairs of living creatures within 3 m, each place counted once, in every module state of the saves of both games. No pair stands nearer than the sum + 0.01 m (one in KotOR I is at + 9 mm, which is rounding). Where both had moved, some pairs stand within 40 mm of the sum.
- **The cap is wrong.** Pairs with a sum of 1.9, 2.6 and 2.6 m stand 9, 14 and 19 mm beyond their full sum in KotOR I, and no large pair stands nearer in either game. Our cap lets them come to 1.16 m. It stays because melee reach is capped at 2 m: without the first cap a fighter could not reach a large creature.
- **Hashes.** Every walk that meets a creature changes.
- **Found mines.** A companion's way round somebody keeps out of the mines the party has found, as its walks do already (ADR-0056).
- **Tests.** `blocking::*_am32` (10), `detour::tests::*_am32` (4), `party_tactics_movement::going_round_somebody_never_leads_over_a_found_mine_adr15`.

## Amendment 33 (2026-12-16): large bodies count in full

- **Status:** Accepted, both games. Amends amendments 4 (the cap), 26 (placing) and 32 (the held attack), and ADR-0036 amendment 5 (the reach). No protocol or tick-model change. One additive saved field of an attack, left out while empty, so no migration.
- **Finding.** A body's radius was cut to 0.75 m, so that nobody was kept out of a melee reach of 2 m. The original does not cut it: see the saves in amendment 32. Its modules are laid out for the full size too: of the 389 creatures placed with a radius above 0.75 m (or a wall distance above it), only six have somebody inside the full distance at load.
- **Body.** The radius is the table's value, however large: 0.4 m for people, 1.2 m for many droids and beasts, 3.06 m for a large beast, 9.5 m for the largest. `BODY_RADIUS_CAP_MM` is gone.
- **Placing.** A creature that a script creates or moves is placed with the full `perspace`.
- **Melee reach.** The gap plus both radii, with no upper limit. Two people still strike from 1.42 m. `MELEE_RANGE_MM` (2 m) serves only a fighter without a body.
- **Other ranges.** A talk, a skill, a power or an item used on a creature reaches at least as far as a melee fighter would (`World::past_bodies_mm`). It changes nothing for two people. **Provisional**: no rule for this is known.
- **The way round.** It is looked for farther out when the body on the path is very large.
- **A foe kept off by others waits its turn.** An attack a script gave to a creature outside the party does not end when creatures hold its walk. It stands for a second (`HELD_RETRY_TICKS`, ours), then approaches again, as often as it takes. Before, it gave up after two walks and stood idle, also once the one in front was dead. Full bodies make that common in corridors. The player's and the companions' attacks end as before, so that they choose anew.
- **The attack distance of amendment 32 is still not taken.** Which weapons use its 1.6 m and hit radii is unknown.
- **Hashes.** Every run with a creature of more than 0.75 m near a walk or a fight changes, and every run where creatures hold a foe's attack.
- **Tests.** `blocking::*_am33` (8), `detour::tests::a_path_is_led_round_a_very_large_creature`.

## Amendment 34 (2026-12-18): a step that ends head-on toward a face is judged by the rim; KotOR I use range

- **Status:** Accepted, both games for the step rule, KotOR I for the use range. Refines amendment 26 ("Rule, steps" and "Rule, reach"). No protocol or save-schema change; one `GameTraits` field (`use_range_follows_body`). Hashes: every walk or steer that ends head-on toward a placeable or closed door, and every use of a placeable in KotOR I, changes.
- **Behaviour description.** The test of a placeable side or closed-door side is a swept-prism segment test. A segment that runs alongside a face inside the radius is blocked; one that ends head-on toward the inside of a face, within the radius of the face's plane but farther than the radius from every edge of the face, is not blocked by the distance to the plane. In KotOR I the default use radius of an object is the walker's personal space plus 0.75 m, reduced to 0.1 m only when the exact use point itself is safe to stand on. A precise use point, or a head-on end, can therefore rest nearer than the personal space to a face. High for KotOR II, medium for KotOR I, static analysis, unverified live.
- **Rule, steps (replaces the end of amendment 26's "Rule, steps").** A step that ends nearer than `perspace` to a placeable or a closed door, and nearer than it starts, is blocked **unless it is head-on**: the step comes at the nearest side more than along it (its direction is within 45 degrees of the side's normal, 45 itself not), its end is nearest to the inside of that side, at least `perspace` from both ends of the side, and no part of the step comes nearer than its end. A head-on step is stopped only by touching. The side is the 2D side of the footprint; the 45 degrees are ours (the description gives no angle). A step along a side, or one ending within `perspace` of a corner, is blocked as before. Steers, path legs and the follower's steps share the rule.
- **Rule, reach (KotOR I; `GameTraits::use_range_follows_body`).** The range of using a placeable (use, container, Security on a placeable; `World::act_range_mm`) is the actor's body radius plus 750 mm instead of the fixed 1.5 m (`PLACEABLE_RANGE_MM`). The side reach of amendment 26 applies on top as before. KotOR II keeps 1.5 m: its own rule is not described. Doors, talks, attacks and skills keep their ranges.
- **Not built.** The 0.1 m radius at a safe exact use point: the models' use points are not read, so a KotOR I use always has the default radius. The near-goal discharge and the endpoint outcomes per search mode of the same description are not built either.
- **Open.** The 45 degrees; whether a steer, which has no end, should be judged this way at all (it is, per step). The use range is measured between the actor's middle and the object's middle, as before.
- **Tests.** `blocking::tests::a_step_ending_head_on_toward_a_face_is_judged_by_the_rim_adr15_a34`, `tests/blocking.rs` (`a_steered_body_walks_up_to_a_placeable_head_on_adr15_a34`, `a_body_comes_head_on_up_to_a_locked_door_adr15_a34`, `a_placeable_stops_a_steer_at_its_face_adr15_a34`, `a_closed_locked_door_stops_a_steer_at_its_face_adr15_a34`), `the_range_of_using_a_placeable_follows_the_body_in_kotor_i_only_adr15_a34`, `GameTraits` unit test.

## Amendment 35 (2026-12-18, KotOR II): the free-spot search steps by the creature's personal space

- **Status:** Accepted for KotOR II; KotOR I unchanged (1.0 m). Refines amendment 18. No protocol or save-schema change; one `GameTraits` field (`placement_steps_by_personal_space`). Hashes: a KotOR II jump or `CreateObject` whose point is taken changes.
- **Behaviour description.** A jump placement searches for a safe point: the exact point first, then expanding rings, the step equal to the walker's personal-space radius in KotOR II and 1.0 world unit in KotOR I; it relocates a too-close request to the first safe point or refuses when none is found within the search radius, while creation keeps the original point when the search fails. Medium confidence, unverified in play.
- **Rule.** `World::safe_location` steps its rings, and the candidates on a ring, by the creature's personal space in a game whose trait is set (KotOR II), never under 0.5 m (`placement::MIN_RING_STEP_MM`, ours: it bounds the work of a failed search for a slim body); the search radius (20 m) and the order along a ring (nearest first, counter-clockwise from east) stay. KotOR I keeps 1.0 m rings.
- **Tests.** `spawn_placement::a_creature_made_on_a_taken_point_steps_out_by_its_personal_space_in_kotor_ii`, `placement::tests::ring_offsets_stepped_scale_with_the_step`.

## Amendment 36 (2026-12-18): a following member needs Intelligence 7 to open a door it walks into

- **Status:** Accepted, both games. Refines amendments 4 and 23. No protocol or save-schema change. Hashes: a run in which a follower of Intelligence under 7 meets a closed door that plain walking opens changes.
- **Behaviour description.** Contact with a closed door is gated by a fixed door-action predicate: none on a static door; opening needs the door closed and unlocked; bashing needs the plot mark clear. Under stock scripts the blocked handling tries opening first and tries a bash only when opening is not possible but a bash is. Followers additionally need Intelligence of at least 5 for either attempt and at least 7 to open. High confidence (both games), static analysis, unverified in play.
- **Rule.** A party member that is not the controlled leader and whose effective Intelligence (the derived view, effects included) is under 7 does not open a door it walks into (`World::follower_cannot_open_doors`, `auto_open_door`). The door stays shut for it, as a locked one does: a follower with no other way is held and, after it gives up, rejoins the leader (`rejoin_leader`, as for a locked door); one with a way round takes it. Everyone else, the controlled leader and creatures that are not party members, opens plain doors as before.
- **Not built.** The bash of a closed door on contact, for followers (Intelligence 5 and over) or anyone: no one bashes on contact in this build (the party joins the leader's bash, ADR-0030 amendment 15), so Intelligence 5 to 6 and under 5 both fail to open here. A follower under 5 would also not bash in the original; that is the same here. The graph-neighbour exception of the description (a connection-graph link treats only a static door as a barrier) has no counterpart: Cotoroid plans on its own grid and round every closed door (amendments 23 and 25), a deliberate difference.
- **Tests.** `party::a_follower_of_low_intelligence_does_not_open_a_door_it_walks_into`.

## Amendment 37 (2026-12-20): a held attack still ends when its target moves

- **Status:** Accepted, both games. Refines amendments 32 and 33. No protocol or save-schema change. Hashes: a run in which creatures hold the walk of an attack or a power while its target moves changes.
- **Finding.** A walk that creatures hold ends after more than five bumps (amendment 32). The count started afresh whenever the goal of the walk changed, and the walk of an attack gets a new goal whenever its target has moved half the reach. A target that shuffled to and fro behind others therefore kept the attack alive for ever. Orders queued on that target (ADR-0047) stayed ahead of every attack on somebody nearer, so the attacker stood beside an enemy without a blow.
- **Rule.** The walk after a target that moves keeps its blocked ticks and its bumps (`World::chase_target`, `Progress::keep_stall`, as following does since amendment 28). Getting on clears them, as before: the next corner at least 50 mm nearer than where the walk was turned. An attack that is held ends `Unreachable` for the player and the companions; a foe's scripted attack waits its turn (amendment 33).
- **Against the behaviour description.** It counts blocked steps "since the last plan". Our turn after a moving target is not such a plan: the original makes a new approach after a walk has ended. Provisional.
- **Tests.** `blocking::an_attack_on_one_who_moves_to_and_fro_behind_another_ends_too`, `blocking::a_walk_after_one_who_runs_away_goes_on_while_it_gets_on`.

## Amendment 38 (2026-12-28): one that placeables shut in does not set off

- **Status:** Accepted, both games. Provisional: no play of the original with a cage has been observed. Refines amendments 14 and 26. No protocol or save-schema change. Hashes: a run in which someone shut in is sent out changes.
- **What was wrong.** A walker inside bars had no way out, and set off all the same. After half a second against them it squeezed (amendment 26, "Where the body does not fit") and stood with its middle at the bars. A cage in KotOR II shows it: someone in it hears a fight, goes to the bars, and the still cameras of the conversation after that look at where he stood.
- **Evidence, which is divided.** For the rule: in one observed case in KotOR I a body made in a slot barely wider than itself stayed put, and orders from there produced no movement. It was a slot and not a cage, and does not show the general limit. Against it: the behaviour description says that a gap narrower than the body is no way and that a move without another route fails without walking *or is cut short*, and it has the cut, back along the straight line to the furthest spot that can be reached, for failures at anything but the edge of the floor. Bars are such a thing. By that a caged walker would come up to its own room (0.35 m) before the bars, or nearer where it ends straight before a wide side. Neither reading has our squeeze up to the bars. We take the observed one. A look at a cage in the original would settle it.
- **Rule.** `World::plan_move` refuses a walk as `Unreachable` when there is no detour, the path runs into a placeable, and the walker is shut in (`detour::shut_in`): past the placeables its middle gets neither 5 m away nor to the goal, and only to less than half of the ground that is there without them. The 5 m, the half and the grid of 125 mm are ours. A scripted move then ends at once, a forced one tries again until its time is up and jumps then as before, an attack ends `Unreachable`, a creature that follows an object tries again after a pause, and an order of the player is refused.
- **Only the walker's own side counts.** The half is for this: in a small closed room nobody gets 5 m away, but the one outside the cage has most of the floor. Whoever walks up to someone behind bars goes as far as before and talks or trades from there; the exceptions are under "Not covered". A rule that refused every walk without a way through would have made such a merchant deaf to a click.
- **The middle, not the body.** One whose body does not fit past the furniture but whose middle does still gets out by squeezing, as before. Of about 3,600 creatures in the areas of both games as they load, 30 are shut in by the measure of the body, and 3 of these get out with their middle.
- **Reaching through.** Talking to somebody and using something reach across bars, and one that is shut in still walks for these when somewhere it can stand is within their range. So does opening a lock and attaching a mine. Attacks, powers, other skills and other work on mines do not: who is shut in stays where it is unless the target is in reach already.
- **What one goes to.** The object an act is done to shuts nobody in: whoever is locked up still walks up to the bars to break or open them.
- **Companions.** A companion in the party that is not its leader is left out and goes up to the bars as before. It wants to its leader, or into the leader's fight, in every tick, and a refused walk would be planned again in each.
- **Not covered.** One who stands outside a cage that fills more than half of a small closed room, or in a short dead end behind a barricade, counts as shut in too, and does not walk up to it on an order or for an attack on someone beyond it; for a talk or a use it does when that comes into reach from its side. Closed doors shut nobody in here: a walk to a locked door ends at it as before. A steered body is stopped by its steps and is not planned. A placeable blocks for as long as it exists, so an opened cage still shuts in. A gap under 125 mm can be missed when the path does not lead straight through it.
- **Tests.** `tests/enclosed_walkers.rs` (8), `detour::tests` (3).

## Amendment 39 (2027-01-01): the feet stop with the body

- **Status:** Accepted, both games, both frontends. Presentation only: no change to the simulation, the protocol or a save. Provisional: how the original goes from a run into standing has not been observed.
- **What was wrong.** A creature that stops stands still in the next tick. Its run went on at its usual pace under the blend into the next clip, and that blend takes as long as the next clip's own transition time: 0.25 s for a walk or run, but 1 s for the standing clip of most people. So the feet ran on for up to a second on a body that no longer moved.
- **Rule.** When a walk or run ends, its clip holds the pose it is in and fades out over at most 0.25 s, or the next clip's transition time if that is shorter. This holds for whatever comes next: standing, a turn on the spot, a gesture or an attack.
- **The pace of the feet.** The measured ground speed is smoothed with weight 0.5 (it was 0.25), so the feet are about one tick behind a body that sets off. A tick in which no ground is covered counts as speed 0. Before, the feet of someone held against a wall kept their full pace until the idle took over after 6 ticks.
- **Not covered.** In the Godot frontend a stride that is itself still fading in, in its first quarter of a second, is not held: Godot would drop the other half of that blend, which is a jump. It fades out over the same 0.25 s.
- **Tests.** `stepper/stride.rs` (2), `area/clips.rs` of the Siloxide frontend, `module_animations.tscn`.
