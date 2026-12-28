<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Walkmesh, paths and walking

Area: world and AI
Games: KotOR I partial (walkmesh data Confirmed; spacing, doors, speeds and turning Provisional), KotOR II partial (spacing and doors Provisional; rate rules, phase rule and turn step Provisional; tilt, full turns and steady speeds not checked)
Last reviewed: 2026-12-28

A walking creature stays on walkable floor, keeps clear of walls and other bodies, and moves at a rate while its facing turns. This page covers how the original games use the walkmesh while running, how a route is planned round walls, creatures and closed doors, and what is known about speeds and turning. The walkmesh file layout is in [../formats-saves/models.md](../formats-saves/models.md).

## Summary

- Floor is a set of triangles. A face is walkable when its surface material's `Walk` flag says so. Walkable faces join across shared edges; rooms join across edges that name the neighbouring room. Both games.
- A walking body keeps its centre clear of floor boundaries and from placeable and shut-door flanks by its appearance's personal space. Provisional in both games; that bodies keep some distance from wall edges is Confirmed in both.
- A gap narrower than the body is never entered. No width check exists; candidate segments simply fail. Provisional in both games.
- A goal nearer a wall than that distance is not clamped. The result depends on the search mode. Provisional in both games, with a different near-goal threshold per game.
- Creatures are obstacles from the first planning step. Two walking bodies keep apart by their creature personal-space values added together, plus 0.01. Confirmed in both games for the distance; the rest of the creature handling is Provisional.
- Closed doors are routed round when possible, whatever their lock settings. Provisional in both games.
- Rate limits, reference speeds and turning: Provisional. KotOR II has the same clamp, floor and turn step and two extra speed modifiers; its tilt, steady speeds and full-turn times are not checked.

## KotOR I

### Floor and room links

Status: data Confirmed; run-time use Provisional.

| Item | Rule |
| --- | --- |
| Walkable face | the face's surface id indexes the `surfacemat` 2DA, whose `Walk` column decides |
| Other surface columns | `WalkCheck`, `LineOfSight`, `Grass`, `Sound` feed other systems |
| Adjacency | stored only for walkable faces; a shared edge is a way across |
| Boundary edge | an edge with no walkable neighbour; one that leads to another room stores that room's index in layout order |
| Placeable and door meshes | local blocking geometry placed with the object, never floor |

### Planner

Status: Provisional.

Before searching, a goal inside the near-goal distance in the same area is settled without walking (see the endpoint table). Then:

| Search | Runs when | Differences |
| --- | --- | --- |
| Grid | the area has no connection graph, or in a near-goal mode (target recorded valid, squared distance under 25.0) | points are cell centres, not pulled in by the radius; no rewrite of an unsafe start or goal |
| Connection graph | all other cases | an unsafe start or goal is first replaced by a safe point; a changed start moves the creature |

Segment tests:

- Tested against floor edges widened by the walker's personal space: the direct segment, every grid edge, and the first and last link of a graph route.
- Links between two graph nodes skip the floor test. They check creatures and some door and placeable obstacles only.
- While walking, each step is checked against obstacles and creatures only. Clearance from floor edges comes from the plan. Nothing pushes a body off a wall mid-walk.

A failed search may pull the goal back along the straight line to the furthest reachable spot, but only for a move flagged for partial approach. Without it, the cut applies to non-floor-edge failures. Ordinary clicked and scripted moves carry no marker.

### Distance kept from edges and sides

Status: value and source Provisional; existence of the distance Confirmed (original saves).

| Question | Answer |
| --- | --- |
| Value | the appearance's stored personal space (its pathfinding radius) |
| Missing value | 0.6 is used |
| Upper limit | none; a large stored value is used as stored |
| Main character | same value; a clicked destination goes through the same move code as scripted and follower moves |
| Surfaces covered | floor boundaries, plus the flanks of placeables and shut doors |
| Gap narrower than the body | no segment passes; another route is taken if one exists, otherwise the move fails without walking (or is cut short as above) |

The test sweeps a prism along the segment. Running alongside a face inside the radius blocks. A segment that finishes pointing straight into a face is judged by distance to the face's rim, not its plane, so it passes while the rim is out of reach. A precise use point can therefore rest nearer than the radius to a placeable.

One observed case (original play, one appearance, open ground, stored radius unknown): a goal 0.3 from a wall was reached exactly, while a placement or goal 0.1 from a wall ended at a relocated point about 0.5 away. Another observed case, a slot barely wider than the body: goals inside it were not reached, a body created on its centreline stayed put, and orders from there produced no movement. Neither case shows the general limit.

### Endpoints near a wall

Status: Provisional.

| Situation | Outcome |
| --- | --- |
| Goal within near-goal distance (squared under 0.01), safe | position set exactly, no walking |
| Same, unsafe | move ends as complete where the creature stands |
| Grid search, unsafe goal | the goal cell must offer a reachable fraction, or some other route must exist; if neither, the move fails and nothing walks |
| Graph search, unsafe goal | goal replaced by a nearby safe point; route ends there |
| A cut or snapped route | completes at its last planned point; a following interaction is re-checked for range |

### Creatures placed near a wall

Status: Provisional.

- Creation or teleport nearer than the radius leaves the creature there until it moves. No separation happens at rest. No creature was seen resting inside the distance in play.
- (KotOR I) Placement by jump tests the exact point, then rings of safe points 1.0 unit apart. If none is found, a jump does nothing and creation keeps the requested point.
- From such a spot, walking away works. Walking along the wall is refused under grid search; under graph search the start is first moved to a safe point.
- Using a placeable walks to a use point, then rechecks range. The default use radius is personal space plus 0.75, dropping to 0.1 only when the use point itself passes the safety test.
- A timed forced move lands through the jump placement when its time runs out.

### Paths round creatures

Status: Provisional; the walking minimum Confirmed (original saves).

| Topic | Rule |
| --- | --- |
| Who blocks | a resolvable, living creature that is not the walker, not either object the walk exempts by name, carries no skip condition, while the walker is not ignoring creatures |
| Standing or walking | no difference; current positions count; hostility is not read |
| Planning | a direct segment passing within the minimum of a blocker is not direct; grid edges need a clear direct test; graph pricing of creatures not established |
| Walking minimum | both creature personal-space values added, plus 0.01, measured to the walked segment; the wall column and hit radius play no part; combat does not reduce it. Example: two bodies of 0.4 each (example) keep 0.81 apart |
| Melee approach | a separate, larger distance: 1.6 plus both hit radii on one branch, creature personal-space sum plus 0.7 on the other |
| Who is pushed | the blocker, on a bump, if the gate allows it |
| Push | to a point directly away at the personal-space sum plus 0.1, checked by a safe-point search and the obstacle test; on failure the blocker goes back and the step stays blocked |
| Push gate | leader's branch: refuses a blocker that is attacking, preparing, casting or using an item; other branch: the blocker's round must not have started. The full condition set is not established |
| Detour | if no push, a waypoint beside the blocker, 0.2 beyond the personal-space sum, on either side in turn; none routes, the walk ends |
| Yielding | standing creatures never step aside on their own; no rest-time separation exists |

A walk held by creatures ends on any of these, with no timer:

1. more than five blocked steps since the last plan;
2. a bump into the walk's own target;
3. a second bump into the same blocker at the same place;
4. a detour that cannot be planned;
5. a planner failure.

For attacks: an attacker that cannot yet strike queues the attack again and, after each move, a fresh approach to the recomputed point. Once a combat round has begun it only retries. Retargeting to the nearest other reachable hostile happens only when a wall, door or placeable blocks and the attacker has moved; a ring of creatures on open floor never triggers it. The main character, companions and enemies share all of this. The exceptions are a skip condition (ignore and be ignored), the push gate's leader test, and the blocked-path message shown only for the leader.

### Paths through closed doors

Status: Provisional.

| Topic | Rule |
| --- | --- |
| Planning | judged on the door's current mesh only; locked, static, plot, key and unusable closed doors all block like any closed door; a way round is preferred |
| Graph links | treat a closed door as a barrier only if it is static; other closed doors can be admitted and met on contact |
| Open door | no closed mesh to test; a swung leaf can still block |
| No way round | walk as far as can be reached, short of the door, or be refused up front; then the blocked rules apply and the player sees the blocked-path message; no lock bark or door scene results |
| Contact | blocked handling asks for the door to open if possible, else tries to bash; a script may override; followers need intelligence 5 to try either and 7 to open |
| Radius | direct, grid, graph-link and step tests use the same personal space; a gap beside a door mesh narrower than it admits nothing |

Door action predicate: none on a static door; opening needs closed and unlocked; unlocking by skill needs locked, no key, positive Security rank, and rank plus 20 at least the lock difficulty; bashing needs the plot mark clear. A bash is an ordinary melee attack against a defence of zero and does not by itself break the door. In both games, when the hit points run out the door is destroyed, not unlocked: a door with a link becomes a passable destroyed door that cannot be closed again, a door without one is removed.

Beyond walking: a scripted conversation start ignores distance, sight and doors. A clicked start needs a clear segment to the target's approach point; a closed door on it makes the actor walk first, then the start is checked by centre distance (10.0 units). Using an object needs a clear segment to its use point. A door's sight-blocking flag gates none of these. A creature behind a closed door cannot be pointed at; behind an open door it can.

### Speeds

Status: rates Provisional; physical speed Unknown.

| Item | Rule |
| --- | --- |
| Multiplier range | clamped to 0.125 to 1.5 for both gaits |
| Run rate | configured rate times the multiplier, lower bound 1.0 |
| Walk rate | configured rate times the multiplier, no lower bound; results near 0.1 or less become zero |
| Meaning | a rate query result, not a promise of distance covered |
| Gait choice | a stationary creature skips the adjustment; walking uses the appearance's walk-distance and rate; running does so only when walking is off; animation-property effects apply first |

In one observed case (original play, a baseline humanoid player, short straight level route) walking covered about 1.70 game units per game-calendar second. Short run trips there averaged between roughly 4.3 and 4.6, but included acceleration and arrival, so they say nothing of a steady run. No conversion to metres or wall-clock time exists.

Not established: a steady run speed, other appearances' speeds, how speed effects combine with the clamp, and which columns drive displacement.

### Stride and gait change

Status: Provisional, bounded.

- When a gait change has a positive source phase, the new clip starts at the same fraction of its own length. A missing or non-positive phase starts at zero. This is a request; later admission may differ.
- A scripted walk-to-run change made by clearing and re-issuing the move gives body and head the same start phase.
- Not covered: run to walk, stops and starts, blocked motion, speed effects, foot planting, any link between distance and stride, root motion.

### Facing and turning

Status: Provisional, bounded.

For a fixed target and positive update delta, with `d` the dot product of the normalised planar current and target directions:

| Quantity | Value |
| --- | --- |
| Factor | `clamp(3 x (1 - d), 0.55, 1)`; while running, double the unclamped value first |
| Largest step | `delta x 0.004 x factor` radians |
| Arrival | the facing lands on the target when the remainder is within the step |
| Range | steps up to pi |
| Full-turn estimate | about 0.93 s walking, 0.89 s running if delta is in milliseconds (calculated, not measured) |

- The 15 degree threshold chooses a turning animation; it is not a snap.
- Drawn tilt is a halfway blend toward the new target; the target, not the blend, is kept. Heading comes from the planar facing, zero for a zero vector. No timed yaw easing is part of this stage.
- After a stationary scripted turn, asking for the facing may answer with the target while the drawn heading stays elsewhere. Queried facing, drawn heading and clip phase are separate.
- A scripted walk back along a straight route with the old facing kept can translate against the facing while walking clips play. Movement need not wait for a turn.
- Not established: a general turn time, a required turn clip, whether movement waits for a turn.

## KotOR II

| Part | Status | Differences from KotOR I |
| --- | --- | --- |
| Floor and room links | Not checked | the layout is expected to match, but nothing here says so |
| Planner, kept distance, endpoints | Provisional | near-goal distance is a squared 2.0, not 0.01; the grid-only near-goal mode (25.0) is the same; jump ring step is the walker's personal space; the 0.6 fallback and no-cap rule are the same; no play observation exists |
| Graph links | Provisional | creatures add a cost and the link stays admitted (subject to the static door and placeable rule) |
| Creatures | Provisional | walking minimum, push, detour and count-based end as KotOR I; the second melee approach branch is a flat 1.4 |
| Doors | Provisional | same as KotOR I, including the action predicate and pointing |
| Speeds, stride, turning | Provisional for the rate clamp, the floor, the walk cutoff, the phase rule and the turn step; the rest not checked | see "Speeds, stride and turning" below |

### Speeds, stride and turning

Status: Provisional (`behaviour description`, medium), bounded. Same as KotOR I for:

- the gait choice (a stationary creature skips the adjustment; walking uses the appearance's walk-distance and rate; running does so only when walking is off; animation-property effects apply first);
- the new clip starting at the same fraction of its own length on a gait change with a positive source phase, and at zero otherwise;
- the multiplier clamp of 0.125 to 1.5, the run floor of 1.0 and the walk cutoff near 0.1;
- the turn step `delta x 0.004 x factor`, the factor `clamp(3 x (1 - d), 0.55, 1)` with the running doubling, and the 15 degree threshold for choosing a turning clip.

What differs:

- **Added 0.1.** When the multiplier is read with the optional modifier adjustment on and an eligible creature modifier is active, 0.1 is added to the multiplier before it is clamped. Which gameplay modifier counts is Unknown.
- **Walk rate kept.** Above the low-walk cutoff, the same kind of modifier can stop the appearance's own walk rate from replacing the computed one, so the computed rate stays.

Not checked on KotOR II: the tilt blend, a full-turn time, steady speeds, run to walk, foot planting and any link between distance and stride.

## Edge cases

- Near a wall, a goal's fate depends on the search mode. See the endpoint table.
- A creature starting nearer a wall than its radius can walk away from it, but not along it under grid search.
- A move with a partial-approach marker can end short; the following action is checked again from there.
- A closed door is a wall; an open one still blocks along its swung leaf.
- A failed push restores the blocker, never leaving it part way.
- Creature-blocked walks end by counts, not time. What ends a long creature-blocked standoff before an attack target is not established.
- A timed forced move is outside the path rules; only its landing follows jump placement.
- A body wider than a doorway's usable width cannot use it.
- How a creature standing off the walkmesh is treated is not established.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Walkable set from the `Walk` flag; room index on transition edges | Confirmed | Not checked | content structure; reference engine xoreos 6774724d, KotOR.js 002dfe03 |
| Bodies keep some distance from wall edges | Confirmed | Confirmed | original saves |
| Distance equals appearance personal space, uncapped, same for the player | Provisional | Provisional | behaviour description |
| Same distance at placeable and closed-door sides | Provisional | Provisional | behaviour description |
| Narrow gaps refused by segment tests | Provisional | Provisional | behaviour description; original play (one slot) |
| Unsafe goals not clamped; search mode decides | Provisional | Provisional | behaviour description |
| A too-near creature rests in place | Provisional | Provisional | behaviour description |
| Near-goal thresholds 0.01 and 2.0 | Provisional | Provisional | behaviour description |
| Walking minimum between bodies | Confirmed | Confirmed | original saves |
| Melee approach larger than walking minimum | Provisional | Provisional | behaviour description |
| Push, detour, five-bump end | Provisional | Provisional | behaviour description |
| Closed doors planned round regardless of lock | Provisional | Provisional | behaviour description |
| Graph links reject only static closed doors | Provisional | Provisional | behaviour description |
| Contact opens or bashes under stock scripts | Provisional | Provisional | behaviour description |
| Pointing cannot pick a creature behind a closed door | Provisional | Provisional | behaviour description |
| Rate clamp and lower bounds | Provisional | Provisional | behaviour description |
| Two extra speed modifiers (added 0.1 before the clamp; walk rate kept) | Not applicable | Provisional | behaviour description |
| Walking about 1.70 units per game second in one case | Provisional | Not checked | original play |
| Facing step formula | Provisional | Provisional | behaviour description |
| Full-turn estimates of 0.93 s and 0.89 s | Provisional | Not checked | behaviour description |
| Phase carry-over at walk to run | Provisional | Provisional | behaviour description |
| Steady run speed, turn time, foot planting | Unknown | Not checked | — |

## In Cotoroid

- A creature walks and runs at the rates of its movement-rate row (rounded to whole millimetres a tick), with a short start-up ramp that is Cotoroid's own; constants stand in only when the content is missing. The simulation turns a steered body at a fixed rate and a facing command at once; the drawn body turns by the step formula above and plays a turning clip while more than 15 degrees remain: [specs/movement.md](../../../specs/movement.md) sections 3 and 6, [specs/presentation.md](../../../specs/presentation.md) rules A2, A5, A9 to A11, [ADR-0015](../../adr/0015-locomotion-and-steering.md) amendment 6.
- Wall distance, creature spacing, pushes and the room-link repairs are Cotoroid's own rules over the observed distances: [ADR-0015](../../adr/0015-locomotion-and-steering.md) amendments 24, 26, 32, 33 and [ADR-0010](../../adr/0010-module-world-protocol.md) amendments 6 to 9.
- A step that ends head-on toward the inside of a placeable or closed-door side, at least the radius from the side's ends, is not blocked by its distance to the plane (only by touching); alongside a side, or near its end, the radius holds. In KotOR I the range of using a placeable is the body's personal space plus 0.75 m; Cotoroid leaves out the tighter 0.1 m at a safe use point described above. For KotOR II it keeps a fixed 1.5 m (KotOR II not checked): [ADR-0015](../../adr/0015-locomotion-and-steering.md) amendment 34.
- (Both games, Provisional) A creature that placeables shut in a small space, alone or together with walls, so that not even its middle gets out, does not set off to a place outside, as the body in the slot above (KotOR I) did not; KotOR II is not checked. The cut to the furthest reachable spot, which the planner section describes for failures at anything but a floor edge, would bring it up to its own room before the bars instead, or nearer straight before a wide side; which of the two holds for a cage is open. It still steps nearer to talk or to use something in reach through the bars, or to break or open the bars themselves, and a companion in the party still goes up to them: [ADR-0015](../../adr/0015-locomotion-and-steering.md) amendment 38.
- KotOR II: the free-spot search of a jump or a made creature steps outward by the creature's personal space (never under 0.5 m, ours); KotOR I steps 1.0 m ([ADR-0015](../../adr/0015-locomotion-and-steering.md) amendment 35).
- (Both games, Provisional) A following party member opens a closed door it walks into only with Intelligence 7 or more; below that the door stays shut for it. A bash on contact, which the original tries for a follower of Intelligence 5 or more, is not built, and Cotoroid plans round every closed door, so the original's exception for connection-graph links is moot ([ADR-0015](../../adr/0015-locomotion-and-steering.md) amendment 36).
- A door destroyed by bashing keeps its lock; one that leads somewhere stays open and cannot be closed or locked again, one that leads nowhere is removed: [ADR-0030](../../adr/0030-player-actions.md) amendment 28.
- Content bugs that block a route are fixed in content ([ADR-0063](../../adr/0063-cotoroid-fixes.md)).
- Reader and validation of the walkmesh: [specs/formats/walkmesh.md](../../../specs/formats/walkmesh.md).

## Open questions

- (KotOR I) Which search runs for which moves and areas, and how is the connection graph built?
- (KotOR I) What distance does the main character keep in open play?
- (KotOR I) Does a body resting too near a wall stay there in play?
- (KotOR I) How are creatures priced on graph links?
- (KotOR I) What ends a long creature-blocked standoff before an attack target?
- (KotOR I) What are the steady walk and run speeds in metres and seconds, and how do speed effects meet the clamp?
- (KotOR I) What turn time and clip apply, and does movement follow the turning facing?
- (KotOR I) How is a creature off the walkmesh treated?
- (KotOR I) Does a creature that placeables shut in on all sides set off at all when it is sent somewhere outside, and how near to them does it come?
- (KotOR II) Is the kept distance observed in play?
- (KotOR II) Do the reference speeds, the tilt blend and the full-turn times match KotOR I, and which modifiers do the two extra speed rules name?
- (KotOR II) Does a bumped creature move only to a safe-searched point?
- (KotOR II) Does a creature that placeables shut in on all sides set off at all when it is sent somewhere outside, and how near to them does it come?
- (KotOR II) Do room links and door states behave at run time as in KotOR I?
