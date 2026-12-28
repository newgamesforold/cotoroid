<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Movement: locomotion, steering and the walkmesh step

Implementation: `crates/cotoroid-core/src/locomotion.rs` (`Locomotion`, `MoveCause`, speeds, `turn_toward`, `heading_step`, `steer_step`, `walk_path`), `walkmesh.rs` (`AreaWalkmesh::resolve_step` and its helpers `resolve_from`, `span`, `trace`, `clip_point`, `project_on_side`), `angle.rs` (`unit_vector`), `world.rs` (phase 1 `Steer` handling, phase 3 `movement_phase`), `module.rs` (`polygon_width_below`, `LoadReport::thin_polygons`).
Decisions: ADR-0015 (this contract), ADR-0013 (results, supersession), ADR-0014 (leader, locks), ADR-0010 (walkmesh, facing unit, speeds), ADR-0006 (numbers; the CORDIC rotation).
Tests: `crates/cotoroid-core/tests/steering.rs` (one test per rule below), `crates/cotoroid-core/tests/path_follow.rs` (section 5a), `crates/cotoroid-core/tests/shared_vertex.rs` (section 5, step 0a), `angle.rs` unit tests, `crates/cotoroid-godot/tests/` (gait mapping, input adapters).
CLI: `cotoroid-cli module run <m> --ticks N --steer TICK:FACING:GAIT` (repeatable) and its report lines.

When commands are validated, in which order a tick runs and how a steer stops are in `specs/scheduler.md` sections 4 and 7a. This file is the geometry and the numbers.

## 1. References and evidence

Behaviour was read in the reference engines at the commits of `docs/UPSTREAM.md` (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`); the rule below is Cotoroid's own integer rule, not a port.

| Question | reone | KotOR.js | xoreos | Cotoroid |
|---|---|---|---|---|
| Direct movement of the leader | camera-relative keys (`player.cpp`), clears actions | `IngameControls.ts`, clears actions | `partyleader.cpp`, clears actions | `Steer` command |
| At a wall | slides once along the hit normal | iterative collide-and-slide | rejects the step | slides once, a second block stops; doors, placeables and creatures block too (section 11) |
| Turning | instant | `TURN_SPEED_FAST` = 3 pi rad/s | instant | provisional rate (section 6) |
| Walk modifier | B held | toggle | always runs | hold (original play) |

**Evidence from original play** (observations of the original game; method not stated; weaker than a test in the repository, stronger than a reference engine, so it wins for Cotoroid and the disagreement is recorded). Only the topics are named here:

| Topic | Confidence | What it decides here | Residuals still open |
|---|---|---|---|
| Click to move | High | The original has no click-to-move; clicking an interactive object makes the leader approach it. So `MoveIntent` is not a player gesture: it stays in the protocol for the bot, tools, tests and scripted moves, the original-style bindings have no floor click to it, and the Godot floor click is a debug-only binding (default off, KEY_5 toggles it). The approach to an object will be a queued `MoveTo` caused by the future `Interact`/`Attack` action, not a `MoveIntent`. Pinned by `classic_adapter_has_no_floor_click_binding` | none |
| Wall sliding and turning | Medium-High | The character slides along walls rather than stopping (rules out the xoreos model); turning has an animation and a delay and is not instantaneous (rules out the reone and xoreos model). Sections 5 and 6 | Slide: single-pass or iterative; behaviour in an inside corner; a near head-on approach. Interim rule one slide, a second block stops, tests `steer_slides_once_along_a_wall`, `steer_stops_on_a_second_block_in_a_corner`. Turn rate: interim 1,638 units per tick, test `steer_turns_facing_toward_the_heading_at_the_turn_rate`. Whether movement follows the turning facing: interim, the step follows the heading, test `steer_position_does_not_depend_on_turn_rate` |
| Walk modifier | High | W runs by default; holding B walks (PC patch 1.02). The mapping is a hold, not a toggle (the frontend sends a new `Steer` with `Run` on release). Pinned by the Godot-crate test `gait_mapping_runs_by_default_and_walks_only_while_the_modifier_is_held` | Gamepad deflection (Phase 5); whether B is the key on the K1CP install being matched |

A started attack or cast finishes before a steer moves the leader, and the scope of a lock is open (provisional); both are in `specs/scheduler.md` sections 7 and 7a, with the paused table.

## 2. Locomotion: one owner per entity

Each entity has one `Locomotion`, and only the movement phase advances it (commands, actions and scripts only replace it):

| State | Meaning | `EntityView.target` | `EntityView.gait` |
|---|---|---|---|
| `Idle` | not moving | `None` | `None` |
| `Path { corners, goal, cause }` | walking a planned path; `corners` are the remaining corners, the last is `goal` | `Some(goal)` | `Walk` for a scripted move whose `bRun` was false, else `Run` (ADR-0015 amendment 11) |
| `Steer { heading, gait }` | direct movement along a world heading; `gait` is `Walk` or `Run`, never `Stop` | `None` | the steer's gait |

`cause` of a path is `Player(CommandId)` (a `MoveIntent`), `Action(ActionId)` (a queued `MoveTo`) or `Wander` (the synthetic world's wandering entity). Replacing the locomotion is one function (`replace_locomotion`): it counts an interrupted `MoveTo` path and emits `SteerStopped` for a replaced steer when a reason applies. Teleports (`JumpTo*`), `ClearAllActions` and destruction set `Idle`. `Entity::target` and `Entity::path` no longer exist. In protocol v5 `EntityView` gains `gait: Option<Gait>`, so a frontend picks walk or run animations without inferring them from speed.

## 3. Speeds (provisional)

One step is the distance moved in one tick (60 Hz). The step is a pure function of the gait and the heading.

| Gait | Speed per tick | Metres per second | Where | Why provisional |
|---|---:|---:|---|---|
| Run | 75 mm (`PLAYER_SPEED_MM_PER_TICK`) | 4.5 | the player on a module world (ADR-0010 section 5); `Path` and `Steer { Run }` | a round figure of the right order for a running humanoid; not read from content |
| Walk | 30 mm (`PLAYER_WALK_MM_PER_TICK`) | 1.8 | `Steer { Walk }`; never more than the entity's run speed | 40% of the run constant, an ordinary walking pace; not read from content |
| Run, synthetic world | 50 mm (`SYNTHETIC_SPEED_MM_PER_TICK`) | 3.0 | the single synthetic entity | test constant |

Gait speeds belong to the creature and come from content once creature templates are loaded into the core. The source column is decided when that is built because the references disagree: reone reads `appearance.2da` `walkdist`/`rundist`; xoreos and KotOR.js read `appearance.2da` `moverate`, then `creaturespeed.2da` `walkrate`/`runrate`. The real speeds are still to be measured in the original. Both constants are marked provisional in code. Analog stick magnitude only chooses `Walk` or `Run` in the frontend; speed proportional to magnitude would change outcomes and is not planned (ADR-0015 section 5).

## 4. The steering step

Each tick, for an entity whose locomotion is `Steer { heading, gait }` (phase 3, in handle order):

1. **Speed.** `speed` is the walk speed for `Walk`, else the run speed.
2. **Heading step.** `(ux, uy) = unit_vector(heading)`, an integer vector of length `2^30` computed by an integer CORDIC rotation (`angle::unit_vector`): `(-sin h, cos h) * 2^30`, so facing 0 is +Y and a quarter turn is -X. The step is `(ux * speed / 2^30, uy * speed / 2^30)` in `i128`, each component truncated toward zero. So `heading_step(h + half turn)` is exactly `-heading_step(h)`, and a step is never longer than `speed` (tests `heading_steps_are_bounded_and_antipodal`, `unit_vector_matches_float_reference`, `unit_vector_checksum_is_pinned`). The step follows the **heading** from the first tick, not the turning facing, so no position depends on the turn rate.
3. **Resolve.** On a walkmesh world the step is resolved by `AreaWalkmesh::resolve_step` (section 5). Without a walkmesh (the synthetic world) the actor moves in a straight line, clamped to `+/-MAX_ABS_COORD_MM`. If the start point is not on a walkable face, the actor holds still and the tick is counted (`steer_off_mesh_ticks`).
4. **Turn.** The facing turns toward the heading (section 6).
5. **Events.** If the position changed, `EntityMoved { from, to }` is emitted, as for paths. The trigger phase follows (`specs/scheduler.md` section 6).

Holding still against a wall (the resolved step is zero) is not a stop; the intent persists and the facing still turns. Without a `Steer`, a path is walked by the unchanged path rules of ADR-0010.

## 5. The slide rule

`resolve_step(from, dx, dy)` takes a start point `from = (x, y, z)` in integer millimetres and a step `(dx, dy)`, and returns the end point, the walkable face it lies on, and the number of blocks met (0 free, 1 clipped once and slid, 2 a second block or no way on stopped the step). Creatures, doors and placeables block (section 11; PWK and DWK are loaded), tested after this rule; the same rule applies to steering and path following.

Notation: `p = from`, `q = p + (dx, dy)` clamped to the `i32` range. A "face" is a walkable face of the area walkmesh; "neighbour" means the walkable face sharing a side with it (ADR-0010 adjacency, exact or snapped within 10 mm); a side with no walkable neighbour (a boundary, or a non-walkable face on the other side) is a **blocking edge**. All face and edge tests use the exact `orient2d` determinant in `i128`; no float is involved.

**Step 0: locate.** `start` is the walkable face `AreaWalkmesh::locate_walkable` picks for `p`: among the walkable faces whose closed triangle contains `(x, y)` (a point on a shared edge or vertex is in every face that touches it; ADR-0006 decision 4), the one whose height there is closest to `z`, then the lowest face index. None: no move, counted off-mesh. If `q == p` the result is `p` on `start`, 0 blocks.

**Step 0a: retry from the other faces at the point** (ADR-0015 amendment 3). Steps 1 to 3 run from `start`. If the result met a block (`blocks != 0`), they run again from every other walkable face that contains `(x, y)` and has the same height there as `start`, in face order, and the result whose end is furthest along the step is kept: the largest `(end - p) . (dx, dy)`, in `i128`. The first of equals wins, so `start`'s own result stands on a tie and the retry never shortens a step. A step that was free from `start` is not retried, and a point that only one face contains has nothing to retry. The reason: adjacency links faces only across a side with equal endpoints, so a face that touches a shared vertex (or a T-junction edge) without being a neighbour of `start` cannot be reached by the trace, and a boundary side of `start` facing the step would stop a step that this other face takes. The result must not depend on which face index `locate_walkable` returns. Faces at another height are not tried: a floor above or below is not the surface the entity stands on. The path follower (section 5a) reaches this only through its last resort and is otherwise unchanged.

**Step 1: trace across faces.** `trace(start, p, q)` walks the segment `p -> q` across faces by adjacency. For the current face it clips the segment to the closed triangle (Cyrus-Beck): for each side `s` with `a`, `b` the side's endpoints and `w` the face's winding sign, `op = w * orient2d(a, b, p)` and `oq = w * orient2d(a, b, q)`. If `op == oq` the segment is parallel to that side (it is empty in this face if `op < 0`). Otherwise the crossing parameter is the exact rational `t = op / (op - oq)`: if `oq < op` the segment is leaving the half-plane of `s` as `t` grows, so `t` bounds the span from above (`hi`), and when `oq < 0` the segment ends outside this side and `s` is an exit candidate; if `oq > op` it is entering and `t` bounds the span from below (`lo`). The exits are the candidate sides with the smallest `t`; a tie (the segment leaves through a vertex) keeps all of them. Parameters are compared by cross-multiplication in `i128`, never divided.
   * If the span is empty or does not contain the parameter at which the segment entered the face (a gap between snapped edges), the edge it crossed blocks.
   * No exit: `q` is inside this face; the trace is **free** and ends there.
   * Otherwise pick the exit side: the lowest-index exit whose neighbour exists and has not been crossed yet, else the first exit. No neighbour: the trace is **blocked** at this side, at parameter `hi`. A neighbour that was already crossed: the trace is **stuck** at `hi`. Else cross into the neighbour, entering at `hi`.
   * At most 256 faces are crossed (a 75 mm step crosses a handful); a trace that runs out of budget ends **stuck** at its last crossing.

**Step 2: clip, project, trace again.**
   * *Free:* the result is `q` on that face, 0 blocks. Done.
   * *Stuck:* clip (below) and stop there, 2 blocks. No slide.
   * *Blocked at side `s` of face `f` at parameter `t = num / den`:* the **clip point** is the lattice point at `t` that lies in the closed triangle of `f`. Per coordinate, the offset `delta * num / den` is truncated toward zero (toward `p`), giving a candidate; if the exact value is not an integer the "away" rounding is its alternative. The candidates are tried in a fixed order: (toward x, toward y), (away x, toward y), (toward x, away y), (away x, away y), and the first that lies in `f` (closed containment) is the clip point `c` on face `f`. If none does, `c = p` on `start`. The rest of the step is `r = q - c`.
   * **Project** `r` onto the direction of the blocking side: with `e = b - a`, `v = e * (r . e) / (e . e)`, each component computed in `i128` and truncated toward zero. If `e` has zero length, `v = (0, 0)`. Truncation can leave `v` pointing out of `f` across `s`, so it is **nudged inward**: while `w * (e x v) < 0`, move `v` by one millimetre along the dominant axis (larger absolute component, `x` on a tie) of the inward normal `(-w * e.y, w * e.x)`, at most three times (two always suffice: one move changes `e x v` by at least `max(|e.x|, |e.y|)`, and truncation leaves it short by less than `|e.x| + |e.y|`). So the slide does not point out across the edge it follows.
   * If `v == (0, 0)` the result is `c` on its face, 1 block.
   * Otherwise `q2 = c + v` (clamped) and `trace(f, c, q2)` runs **once more** with the same rules. *Free:* the result is `q2`, 1 block. *Blocked or stuck:* the second block stops the step at the clip point of that second trace (same clip procedure), on its face, 2 blocks. There is no third trace.

**Step 3: edges and height.** Edges are closed: a point on an edge belongs to the faces on both sides, so a step may end exactly on a boundary. The end point's height is that of the plane of the face it ends on (`height(face, x, y)`, as for paths); if the face gives none, the start height is kept.

**Why this is deterministic.** Every quantity is an integer: positions are millimetres within `+/-MAX_ABS_COORD_MM` (below `2^30`), `orient2d` values and trace parameters are in `i128` (bounded below `2^64`, so cross-multiplied comparisons fit), the heading step comes from the integer CORDIC. There is no float, no division of parameters (they are compared by cross-multiplication), no hash container and no unseeded value. Every choice a geometric tie could leave open is fixed: exit side by lowest index among uncrossed neighbours, the lowest face index for a point on shared edges (and, when the step from it is blocked, the retry over the other faces at the point in face order, the first of equal results kept), the order of the four roundings of the clip point, the dominant axis on a tie for the nudge. Truncation is always toward zero, so mirrored inputs give mirrored outputs (apart from tie rules). The loop is bounded: a trace crosses at most 256 faces and a revisit of a face stops it (**stuck**), and the step runs at most two traces. The result always lies on a walkable face: `Free` ends in the face containing `q`; every other end is a clip point that was required to lie in the closed triangle of its face, or the start point on its own face (test `steer_never_leaves_the_walkable_mesh`, a proptest over headings and synthetic meshes). The same input gives the same output on every platform, and clones of a world give the same run (test `steering_is_deterministic_across_clones`).

Tests: `steer_slides_once_along_a_wall`, `steer_stops_on_a_second_block_in_a_corner`, `steer_against_a_wall_keeps_the_intent`, `steer_never_leaves_the_walkable_mesh`; for step 0a, in `crates/cotoroid-core/tests/shared_vertex.rs`: `a_step_from_a_shared_vertex_is_free_from_another_face`, `a_step_from_a_shared_vertex_goes_the_furthest_of_the_faces`, `a_step_from_a_shared_edge_is_free_from_another_face`, `a_step_from_an_interior_point_is_unchanged`, `the_retry_ignores_faces_at_another_height` and the proptest `steps_from_a_fan_never_leave_the_mesh_and_are_deterministic`, and in `walkmesh.rs` the proptest `the_retry_is_never_shorter_along_the_step_than_one_face`.

## 5a. Path following (the `MoveIntent` follower)

Amendment 2 of ADR-0015 (2026-10-22); implementation `locomotion::walk_path` and `lattice_step_on_mesh`. Each tick it walks the remaining corners of a `Path` with the per-tick budget (the speed, carried over corners). The corners come from `AreaWalkmesh::find_path` (A* plus funnel, ADR-0010); a funnel corner is a vertex of a walkable face and the last corner is the goal on a walkable face. A funnel path may run exactly along a boundary edge (collinear points count as inside the funnel), so a point a fraction of a millimetre off the planned line can be on the wall side.

1. **Reaching a corner.** The ground distance to the next corner is rounded up (`isqrt`, then +1 unless exact). If it is within the remaining budget, the entity stands exactly on the corner (carrying its snapped height), the corner is consumed and the budget is reduced by that distance.
2. **The partial step** toward the next corner ends on a lattice point on a walkable face. The exact end is `pos + (dx, dy) * budget / d` (`d` the rounded-up distance); its up to four surrounding lattice points are tried in this order, and the first that is not `pos` and is located by `locate_walkable` wins, with the height of its face:
   1. the point truncated toward `pos` (`(dx * budget / d, dy * budget / d)`, or 1 mm on the dominant axis, `x` on a tie, when that is `(0, 0)`), as before, so a step that was already on the mesh is unchanged;
   2. the others no farther than `budget` from `pos`, then those farther (rounding away from `pos` makes a step up to 2 mm longer, only when the shorter points are off the mesh), each group nearest to the exact point first (squared distance by cross-multiplication in `i128`), then by `x`, then by `y`.
3. **Replan.** If no lattice point qualifies, the straight line to the corner has left the mesh (rounding left the entity a millimetre or two off the planner's line, which can pass a wall corner by less than that). The remaining corners are replaced by `find_path` from the entity's position to the same goal, and the step is tried again; once per tick.
4. **Last resort.** If that fails as well (or the entity's position is not on a walkable face), the truncated step of 2.1 is resolved by `resolve_step` (section 5, including the retry of step 0a) when the position is on the mesh; else it is taken unresolved with the height of the mesh under it, if any, else kept (the pre-amendment behaviour for an entity placed off the mesh).
5. **Without a walkmesh** (the synthetic world) `step_toward` is unchanged.

The step is a pure integer function of the position, the corners and the mesh (ADR-0006). The result of a step in cases 2 and 3 is always a walkable lattice point, so `EntityMoved.to` is locatable (before, some steps on a module were not). Tests: `crates/cotoroid-core/tests/path_follow.rs`: `a_path_along_an_oblique_boundary_edge_stays_on_the_mesh`, `walking_the_whole_edge_end_to_end_stays_on_the_mesh`, `a_path_step_from_a_shared_vertex_goes_on`, `a_path_along_a_boundary_edge_does_not_drift_into_a_pocket` and `a_step_may_round_outward_to_stay_on_the_mesh` (the last two are cases the proptest found), and the proptest `path_following_never_leaves_the_walkable_mesh` (random jittered meshes, path ends on grid vertices half the time: every step ends on a walkable face, is at most the speed plus 3 mm, and the goal is reached in a bounded number of ticks).

## 6. Turning

The facing turns toward the heading along the shorter arc by at most `STEER_TURN_UNITS_PER_TICK` units, without overshoot. With `diff = heading - facing` as a signed 16-bit value: if `|diff| <= rate` the facing becomes the heading, else it moves `rate` units in the direction of the sign of `diff`. An exact half turn (`diff = -32,768`) goes clockwise (toward smaller facings). Wrapping is modulo 65,536.

`STEER_TURN_UNITS_PER_TICK = 1,638` is **provisional**: KotOR.js `TURN_SPEED_FAST`, 3 pi rad/s (1.5 turns per second, 1,638.4 units per tick at 60 Hz, rounded down), used there for keyboard and stick movement (`src/engine/TurnSpeeds.ts`, `IngameControls.ts`). No content column holds a creature turn rate (`appearance.2da` has `walkdist`, `rundist`, `moverate`; `creaturespeed.2da` has `walkrate`, `runrate`; the `maxturnrate`/`minturnrate` of `camerastyle.2da` are camera values). Original play shows that turning is not instantaneous [Medium-High]; the rate is open. A half turn takes 21 ticks (ADR-0015 says "20 ticks", rounded): 20 ticks turn 32,760 units, 8 short of 32,768, and the 21st completes it. **Positions never depend on the rate**, because the step follows the heading (section 4); whether the original moves along the turning facing is open, and it would change in one place (tests `steer_turns_facing_toward_the_heading_at_the_turn_rate`, `steer_position_does_not_depend_on_turn_rate`). A turn-in-place animation is a frontend cue (the difference between `EntityView.facing` and the heading); the core adds nothing. Scripted facings (`SetFacing`, `JumpTo*`, arrival of `ActionMoveTo*`) keep the exact rules of ADR-0010 section 2; the turn rate applies to steering only.

## 7. Stop reasons

A steer is persistent: it holds until one of the following, each of which ends it with `SteerStopped { tick, actor, reason }`:

| Reason | Cause |
|---|---|
| `MoveIntent` | a `MoveIntent` for the actor was accepted |
| `Teleport` | a script teleported the actor (`JumpTo*`) |
| `ClearAllActions` | `ClearAllActions` on the actor |
| `Destroyed` | the actor was destroyed |
| `InputLocked(kind)` | a lock whose scope contains `Movement` was taken (`specs/scheduler.md` section 7a) |
| `LeaderChanged` | the party leader changed (unreachable until the party system exists) |
| `ScriptedMove` | a scripted `ActionMoveTo` of the actor started its path |

The frontend's own `Steer` (a new heading or gait, or `Stop`) replaces or ends a steer without `SteerStopped`: its `CommandResult` acknowledges it. A `Steer` with `Gait::Stop` for an actor that is not steering changes nothing. A frontend sends a `Steer` only when the intent changes (heading quantised to 1/1024 turn, or gait), not every frame, so replays stay small and do not depend on frame pacing. A module transition or a load ends every steer (not built yet).

## 8. Triggers and the thin-polygon counter

The trigger phase is unchanged: it tests containment once per tick, after movement, as all three references do (ADR-0015 section 6). At run speed one tick moves 75 mm, so only a polygon narrower than the step along the motion could be skipped between two tests. The load report counts such polygons:

* **Width of a polygon.** For each edge of non-zero length, the largest distance of any vertex from the edge's line; the polygon's width is the smallest of these over the edges. It is exact for a convex polygon and an upper bound of the narrowest crossing otherwise. A polygon with fewer than three points, or only zero-length edges, has width 0. The width is computed in whole millimetres, rounded down, from squared values in `i128` (`floor(sqrt(far^2 / |e|^2))`, `polygon_width_mm`); for an integer threshold `floor(w) < t` exactly when `w < t`.
* **Counter.** `LoadReport::thin_polygons` is the number of trigger and encounter polygons whose width is above 0 and below `THIN_POLYGON_WIDTH_MM = 2 * PLAYER_SPEED_MM_PER_TICK` = 150 mm (twice the run step). `module load` and `module run` print it as `thin polygons: N` with the widths. Polygons of width 0 contain no interior point, so nothing can be skipped; they are counted apart (`LoadReport::degenerate_polygons`). A non-zero count on a module is the evidence for the later amendment (a swept containment test); the counter changes no behaviour.

Triggers fire while steering exactly as while walking (test `triggers_fire_while_steering`).

## 9. Steer and saves

A Cotoroid save stores each entity's `Locomotion::Path` with its cause and the `ActionId` counter. A `Steer` is live input and is **not saved**: on load every actor is `Idle`, and the frontend sends a new `Steer` if a key is still held (ADR-0015 section 8). Command ids and the command log belong to the replay log (ADR-0013 decision 7). The save writer does not exist yet; the schema change is an ADR when it lands.

## 10. Not done

(Blocking is built, section 11.) An obstacle-aware planner (blocking is local avoidance); door animation time and the open-door leaf; an iterative slide (KotOR.js); a swept trigger test; movement coupled to the turning facing; speeds from content; analog speed; the committed-action rule for a started attack or cast (combat ADR); target-approach movement for `Attack` (Phase 3; the `Interact` approach is built, `specs/interaction.md`, ADR-0020).

## 11. Blocking: doors, placeables and creatures

Decision: ADR-0015 amendment 4. Code: `crates/cotoroid-core/src/blocking.rs`; the calls into it are in `locomotion.rs` (`walk_path_gated`), `world.rs` (`movement_phase`) and `module.rs` (the footprints). The references: reone and KotOR.js stop a creature at the walkmeshes of doors and placeables and at other creatures (KotOR.js with an iterative collide-and-slide); xoreos rejects the step. Cotoroid's rule is its own integer rule, layered on the walkmesh step of section 5.

### 11.1 What blocks

| Blocker | Shape | Source | Blocks when |
|---|---|---|---|
| Door | ground footprint of the solid faces of `<model>0.dwk`, placed at the door's position and facing | the closed walkmesh (the file the sight index reads) | the door is closed; open (either way) it blocks nothing; `<model>1.dwk` and `<model>2.dwk` are not read |
| Placeable | ground footprint of the solid faces of `<model>.pwk` | the placeable's walkmesh | always, until the placeable is destroyed |
| Creature | disc of radius `r` | `appearance.2da`: `creperspace`, else `perspace`, else `hitradius`, first set and positive, in millimetres, however large (ADR-0015 amendment 33) | the creature is the player or a creature with a sheet, alive, and the mover is one too |

A face is solid when its `surfacemat.2da` `Walk` flag is not `1` (a material the table has no flag for counts as solid and is reported). The upright faces of a door project to segments; the others to triangles; heights are ignored. `module load` prints `blocking: doors ... placeables ... edges ...`; `module run --blocking-report` lists the footprints (handle, kind, bounds, edges, open or blocking, lock flags) and the radii in use.

### 11.2 The step test

For a step `p -> q` of a mover with radius `r_m` (bodies keep 10 mm more, section 11.9):

0. *Room:* a mover that keeps a personal space from things is stopped that far from a footprint (section 12); the rules below are for its centre.
1. *Footprint `F`:* blocked when `p` is not in `F` (closed) and the closed segment `pq` touches an edge of `F`. The touch point is parametrised exactly (`num / den`, `i128`). A mover that starts inside `F` is not held by `F`.
2. *Body `B` (centre `c`, radius `r_b`), `R = r_m + r_b + 10 mm`:* when `|p - c| >= R`, blocked if the segment comes strictly within `R` of `c` (cross product against `R^2 |q - p|^2`, no square root); when `|p - c| < R`, blocked only if `|q - c| < |p - c|`.
3. *Several blockers:* the smallest parameter wins; a tie goes to the footprint before the body, then to the earlier in the list (footprints in module order, bodies by handle).

Bodies are rebuilt at the start of each movement phase and an entity that has moved is updated in place, so entities later in handle order see it.

### 11.3 Sliding, holding, giving up

`slide_vector(hit, from, step, around)`:

* *Wall edge `a -> b` (`e = b - a`, `s` = the side of `from`):* `v = e * (step . e) / (e . e)`, each component rounded up or down so that `s * cross(e, v) >= 0` (never toward the wall). `None` when `from` is on the wall's line or `v` is zero.
* *Disc:* `v` along the tangent `t = rot90(from - c)` (either sign), length `|step . t| / |t|`, each component rounded so that `(from - c) . v >= 0` (never nearer).
* With `around` (path followers only): the slide is at least `ceil(|step| / 2)` long. A slide of at least that length goes the way the step leans and sets the handedness (`+1` wall or centre on the left, `-1` on the right). A shorter one uses the handedness the follower already has, else the way it leans, else `+1`. The handedness is kept per goal (`Progress::handed`), so a follower does not turn back and forth in front of a box.
* *The other side (ADR-0015 amendment 5)*: a follower that has been stopped asks `side_has_room(hit, s)` of the side `s` it would take. For a **creature**: the point at `R + 200 mm` from the creature's centre (`R` the sum of the radii), at a right angle to the desired step on side `s`, must be reached from the centre by a free walkmesh step (`resolve_step`, no block, the end exactly at the point) and lie clear of every blocker (`blocker_at`). For a **wall** (the edge of a door or placeable): sliding along it on side `s` from where the follower stands must pass the wall's end and go 200 mm beyond it, by a free walkmesh step that ends clear of every blocker (a door that fills a corridor from wall to wall has no such end). If `s` fails and `-s` passes, the follower takes `-s`; if both pass, both fail, or nothing is known (the centre or the follower is off the mesh), `s` stands. Then, **in the same tick**, if the slide on the chosen side gives no step (no vector, off the mesh, no movement, or the slid step hits something), the slide is made on the other side (`slide_vector_on(.., Some(-s))`: half a step at least, rounded away from the blocker as before) **if that side has room**. The first that moves wins, and its side is the handedness for the next ticks. With no room on either side the follower is held where it is, as before, and gives up. A steer never does any of this. Why: a head-on follower used to take `+1` whatever lay on that side and stand in front of the lane edge, or between two creatures, for the whole of `GIVE_UP_TICKS`.

The slid step is resolved on the walkmesh (`resolve_step`, section 5) and tested again; if it still hits, or does not move, the mover is **held**. A steer uses `around = false`: pushed straight at a blocker it stops.

A path follower tests each leg: the walk to the next corner (when the corner is reachable in the tick) and the partial step. The first blocked leg ends the tick at the position the earlier legs reached, after the slide above. `Progress` counts blocked ticks without progress (a corner reached, or the next corner at least 50 mm nearer than ever for this goal); at `GIVE_UP_TICKS = 180` (sooner when creatures hold it, section 11.9) the path ends: the entity is idle, `TargetReached` is not emitted, `Entity::gave_up` names the cause (read by `approach_step` so that an approach does not plan to the same point twice). A steer never gives up. The count starts again with every new order, also to the same goal (ADR-0015 amendment 27); the same action planning again and following keep it.

### 11.4 Doors that open themselves

A mover that was stopped by a closed door that is not static, not a transition or link door, and not locked, opens it at the end of the movement phase (`OpenStateChanged` with `by` the mover, `OnOpen` queued) and passes on the next tick; the door's animation time is not modelled. Locked, static, transition and link doors stay closed; walking into one does nothing else.

When a planned path touches a closed door other than the door walked to, the area path is planned again round every closed door, one that would open included (ADR-0015 amendments 23 and 25, medium, both games). With no such way it is planned round the doors that stay shut: locked, static, or leading to another module (amendments 20 and 21). With no way at all the first path stays, and ends at the door.

### 11.5 For callers

The movement phase applies all of this to every `Path` and `Steer` of every entity, so a caller that sets a path or a steer needs nothing more. A caller that decides where to stand (a party follower, the AI) should: take the goal from `World::blocker_at(mover, goal)` (a goal inside a blocker is never reached; pick the nearest clear point, at least `r_mover + r_other` from a creature), plan with `plan_move`/`begin_move`, and treat a path that ends without `TargetReached` after `GIVE_UP_TICKS` as blocked (`World::step_blocked_by(mover, from, to)` names what stops a straight step). `World::body_radius_mm(entity)` gives the radius.

### 11.6 Determinism and counters

Integers only (millimetres; `i128` for products and the exact order of touches); no hash container is iterated; no clock, no RNG. Counters (not hashed): `World::blocking_stats()` (`module run` prints `blocking: blocked steps ... slid ... held ... doors opened by walking into them ... path wait ticks ... give-ups ...`). The existing `steer: ... slides ..., second blocks ..., off-mesh ticks ...` line still counts the walkmesh's own blocks. Tests: `crates/cotoroid-core/src/blocking.rs` (unit), `tests/blocking.rs` (synthetic module), `tests/blocking_props.rs` (random layouts: nothing ends inside a blocker or off the walkmesh; deterministic), `tests/walking_past.rs` (lanes and rows of standing creatures: the follower reaches the goal on the free side, deterministically; ADR-0015 amendment 5).

### 11.7 The leader and its party (ADR-0015 amendment 7)

**Amendment 9 (2026-10-30):** the list given to `with_party_pass` is the leader's party **and every other living creature body that is not hostile to the leader in either direction** (neutral and friendly alike; rebuilt every tick while the leader moves). Hostile creatures, doors, placeables and every other mover are unchanged. The wait is the same `PARTY_YIELD_TICKS`; the pass ends the same way (the walk makes progress, and the overlap case lets the leader out). Dead creatures are not bodies. `BlockingStats::npc_passes` counts the leader's stalled ticks with such a body in play (not hashed, not saved).

**Amendment 10:** `WorldSnapshot.passing` (protocol v28, omitted while empty) lists, in handle order, the creatures the leader is walking through: a creature enters when the leader's walk has been stalled for `PARTY_YIELD_TICKS` and the discs overlap, and stays while they overlap. Never a creature hostile in either direction; party members passed under amendment 7 are listed too. Derived each movement phase into `BlockingState::passing` (`serde(skip)`, no save field, fingerprint v14); in the determinism hash like every snapshot field, but absent from the wire form while empty, so runs without a pass keep their hash. The core never reads it; the Godot frontend fades the listed creature (`scripts/pass_fade.gd`, 38 percent opacity, 0.2 s out and 0.3 s back).


`Blockers::with_party_pass(party, stalled)` is given to the **party leader** only. A body of `party` (the leader's own party, itself excluded by the mover test) does not hold the leader's path follower when `stalled` (its `Progress` has counted `PARTY_YIELD_TICKS` = 120 blocked ticks without progress) or when the leader's step starts inside the sum-of-radii disc of that member. Doors, placeables, creatures outside the party and every other mover's view are unchanged. A steered leader has no stall count and gets only the overlap case. `BlockingStats::party_passes` counts the leader's ticks with the stall pass on in a party of two or more (not hashed, not saved).

### 11.8 A follower stuck behind a door (ADR-0015 amendment 8)

A following member whose path gave up (section 11.3) with the blocker a door for which `World::holds_followers(door)` is true (a transition or link door, a static door, a locked door; a plain unlocked closed door and every placeable and creature are not) is moved to its formation spot around the leader (`World::rejoin_leader`: `formation_spot(anchor, facing, k, used, reachable = true)`, which also skips a spot whose straight line from the leader crosses such a door) and its locomotion ends; `EntityMoved` carries the jump. `BlockingStats::party_rejoins` counts them (not hashed, not saved). Members arriving from another module (`admit_members`) use `reachable = true` too (ADR-0015 amendment 17); `gather_members` (same-module transition, save start) and the party selection screen use `reachable = false`.

### 11.9 Round creatures (ADR-0015 amendment 32)

Code: `detour.rs` (`round_bodies`, `body_discs`), `blocking.rs` (`bodies_apart`, `Progress::bump`, `World::answer_bump`, `push_place`, `go_round`), `world.rs` (`plan_move`, `movement_phase`). Both games alike.

| Rule | Value | Source |
|---|---|---|
| Least distance of two bodies | the sum of their radii (section 11.1) + 10 mm (`BODY_GAP_MM`), for steps, plans and pushes | behaviour description; observed in original saves |
| Who is planned round | every other living creature where it stands now; not one nearer to the goal than the least distance | behaviour description; the goal rule is ours |
| When | when the path is planned, over its next 20 m (`ROUND_AHEAD_MM`), and every 60 ticks of walking (`LOOK_AGAIN_TICKS`) | behaviour description; the numbers are ours |
| Which part of the path | from 1 m before the creatures to 1 m after (or 0.6, 1.4 or 0.3 m, where the body stands clear); those less than 3 m apart together | ours |
| Room on the way | 150 mm beyond the least distance, else the least; `perspace` from walls, placeables and shut doors, else (the last try) from placeables and shut doors only | ours; section 12 |
| No way | that part of the path stays as it was | ours |
| Bump | a creature stopped the step, and the walker stands or has slid 15 ticks without progress (`BUMP_TICKS`); the next counts 15 ticks later | behaviour description; the ticks are ours |
| Answer | a push, else a way round at the least distance + 190 mm (`SIDESTEP_MM`), else none; at most 5 answers a walk | behaviour description |
| End | more than 5 bumps (`MAX_BUMPS`) without progress, unless the walker will walk through the one in the way (section 11.7) | behaviour description |
| Push | the other is moved to the least distance + 90 mm from the walker, straight away from it or 14 or 27 degrees to either side, by a free step, clear of everything, no nearer to a wall than it stood or than `perspace` | behaviour description; the angles are ours |
| Who is pushed | a living creature that stands idle: its queue is empty or led by a wait or a random walk; not the party leader, not in a conversation, held, rising or immobile; not in combat unless the leader pushes; not one the walker will walk through | behaviour description; narrower than the description |
| A held attack or power | approaches once more from where everybody stands, then ends `Unreachable` | behaviour description |
| A held attack that a script gave to a creature outside the party | instead of ending it stands 60 ticks (`HELD_RETRY_TICKS`), then approaches anew, without limit | behaviour description; the time is ours |
| Melee reach | `MELEE_GAP_MM` (or the weapon's larger gap) + both radii, without an upper limit | ours; ADR-0036 |
| A talk, skill, power or item on a creature | its range, at least `MELEE_GAP_MM` + both radii (`World::past_bodies_mm`) | ours |
| A very large body on the path | the search reaches 3 m to the sides, and farther by what the distance to keep exceeds 1.5 m | ours |

A steered walk is stopped at the least distance and does none of the rest. Counters: `BlockingStats::body_detours`, `pushes`, `bumped_out` (not hashed, not saved).

## 12. The room a body keeps from walls, placeables and closed doors

Decision: ADR-0015 amendments 24 (walls), 26 (placeables and closed doors) and 38 (walkers that are shut in). Code: `crates/cotoroid-core/src/walkmesh/walls.rs` (the edges, `wall_gap`, `clear_of_walls`, `keep_clear`), `blocking.rs` (`Blockers::with_room`, `hit_toward`, `squeezing`, `clear_point`, `World::in_reach_of`), `detour.rs`, `locomotion.rs` (`steer_clear`), `placement.rs` (`walking_room_mm`) and `world.rs` (`plan_move`, `movement_phase`).

| Rule | Value | Source |
|---|---|---|
| Distance `r` | `appearance.2da` `perspace` (else `creperspace`, `hitradius`), without an upper limit; none without a row | behaviour description; observed in original saves of both games |
| Edge | a side of a walkable face with no walkable floor 40 mm beyond it (within 600 mm in height), in pieces of 100 mm; only edges within 1.5 m in height of the body | ours |
| Step | ends at least `r` from every edge: pushed off the nearest one, up to 9 times | original saves |
| Too near at the start | comes off by half a step (at least 10 mm) per tick | ours |
| Path | corners and end moved out when planned; near a corner that lies closer, the body comes as close as the corner; where it does not fit it goes on unchanged | ours |
| Steer | where it does not fit it holds still, unless the step leads away from the edge | ours |
| Between a body and a wall | a push that takes back more than half of a step past a blocker makes the follower wait | ours |
| Placeable, closed door | a step that ends or passes nearer than `r` to the footprint, and nearer than it starts, is a hit on it (section 11.3): along its nearest side, or round its nearest corner as round a disc of radius `r`. **Not a step that ends head-on**: closer than 45 degrees to the side's normal, its end nearest to the inside of the side and at least `r` from both ends of it, no part nearer than its end (`Footprint::head_on`); that step is stopped only by touching | behaviour description; original saves (amendments 26, 34; the 45 degrees are ours) |
| On a path | as above, but a footprint the straight way to the next corner passes without touching is only kept as far off as that way leads | ours |
| Squeezing | after 30 ticks without progress, or when the way leads into a placeable from a place nearer than `r` (20 mm slack) to one, placeables stop the centre only | ours |
| Planning | corners and end pushed clear of walls and footprints (at most 8 rounds; an end at most 1 m, else with 750 mm); a path nearer than `r` to a placeable gets a detour: `r` + 150 mm from footprints and `r` from walls, else `r` from both, else `r` from footprints, else, when the path runs into one, 150 mm | behaviour description; the fallbacks are ours |
| Shut in | no detour, the path runs into a placeable, and past the placeables the walker's middle gets neither to the goal nor 5 m away (on either axis), and to less than half of the ground there is without them (grid of 125 mm): the walk is refused as `Unreachable`. Not for a talk or a use that comes into range from inside, not by the object an act is done to, nor for a companion that follows the leader (`detour::shut_in`, amendment 38) | one observed case in KotOR I, against a reading of the behaviour description (amendment 38); the numbers are ours |
| Opening a door | a hit opens it when the way leads into it within `3 r` | behaviour description; the distance is ours |
| Gap beside a closed door | up to 200 mm shut to everyone, up to `2 r` (700 mm at most) shut to the body | behaviour description |
| In reach of a door or placeable | within the act's range; or within `r` + 100 mm of its footprint (or of the one its position lies in), with the centres within the range + 2 `r` + 200 mm | ours |
| Corner under a creature | left out when another follows that a straight step reaches past the placeables | ours |
