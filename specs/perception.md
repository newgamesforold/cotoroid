<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Factions, line of sight and perception

Implementation: `crates/cotoroid-core/src/faction.rs` (the matrix, `hostility`), `crates/cotoroid-core/src/perception/` (`mod.rs`: the phase, the state, the queries; `sight.rs`: the line-of-sight index and the exact segment-triangle test; `ranges.rs`: `ranges.2da`), `crates/cotoroid-core/src/script/perception_routines.rs` (routines), `module.rs` (reading the tables and the door walkmeshes), `world.rs` (two fields and the phase call).
Decision: ADR-0024 (this contract). Builds on ADR-0006 (integers), ADR-0010 (the walkmesh view), ADR-0012 (the tick, hooks), ADR-0019 (the sheet's faction), ADR-0020 (door open state, `Affordances`).
Tests: `crates/cotoroid-core/tests/factions.rs`, `perception.rs`, `perception_props.rs` (helpers in `perception_common/`); unit tests in `faction.rs`, `perception/ranges.rs`, `perception/sight.rs`.
CLI: `cotoroid-cli module load <m>` prints the faction and perception load counts; `module run <m> --perception-report [--perception-trace]` prints the events per creature, the reputation counts per faction and the counters.

Choices that are provisional are listed in section 7.

## 1. Factions and reputation

### 1.1 References and evidence

Read at the commits of `docs/UPSTREAM.md` (reone `9417f636`, KotOR.js `002dfe03`). The rules below are Cotoroid's own integer rules, not ports.

| Question | reone | KotOR.js | `nwscript.nss` (K1) | Cotoroid |
|---|---|---|---|---|
| The matrix | `Reputes::init` (`game/reputes.cpp`): `repute.2da` rows by label; the cell of column = row label; `player` and `glb_xor` forced to 50 | `FactionManager.Load2DA`: cell by faction label; the player row mirrored into every faction's player entry | n/a | by position (data column `c` is faction `c`); the player row mirrored |
| Default pair | 50 | 0 for a missing cell, `FRIENDLY` on init | n/a | 50 |
| Enemy | `getRepute < 50` | `<= 10` | documented as 0 to 10 meaning hostile | `<= 10` |
| Neutral | `== 50` | `11..=89` | "11-89 ... neutral" | `11..=89` |
| Friend | `> 50` | `>= 90` | "90-100 ... friendly" | `>= 90` |
| Direction | `getIsEnemy(left, right)`: left's faction towards right's | `isHostile(target)`: the object's faction towards the target's | `GetIsEnemy(oTarget, oSource)`: "oSource considers oTarget as an enemy" | source towards target |
| `AdjustReputation` | not implemented | `FactionManager.AdjustFactionReputation`: the source faction's entry towards the target's, clamped; the same faction is ignored | documented as how the whole faction of the source member feels about the target | one directed pair, clamped to 0..=100, the same faction ignored |
| Personal reputation | none | none | none: no `SetIsTemporary*`, `SetPCLike`... in the registry | none |
| Friendly1/Friendly2 special case | yes (`left.faction() == Friendly1 && right.faction() == Friendly2`: enemies only if both immortal) | no | n/a | no |
| Saved | n/a | `REPUTE.fac` (`FactionList`, `RepList`) | n/a | `FactionState::adjustments` |

### 1.2 The table on a KotOR I install

`repute.2da` has 21 rows (factions) and 20 data columns in both profiles; the rows are identical in vanilla and K1CP. The first row is the player. The data columns are the faction labels of rows 1 to 20 in order; the player has no column. Values are only 0, 50 and 100 (74, 313 and 33 of the 420 cells), so reone's and KotOR.js's thresholds agree on shipped data and differ only for pairs changed by `AdjustReputation`. One column header differs from its row label in its spelling; the loader matches columns by position and counts the difference. The rows 1 to 17 are the `STANDARD_FACTION_*` constants of `nwscript.nss`.

### 1.3 The rules

1. Faction of an entity: `CreatureSheet::faction` (creatures and the player); none for other kinds.
2. Reputation of faction `from` towards `to`: the adjustment if one was made, else the table cell; towards faction 0 (the player) it is the player row's cell for `from`; faction 0 towards itself is 100; a faction outside the table is 50.
3. `hostility(world, a, b)` classifies the reputation of `a`'s faction towards `b`'s; `Neutral` when either has no faction or does not exist.
4. `AdjustReputation(oTarget, oSourceFactionMember, n)`: `n` limited to -100..=100, added to the pair, the result clamped to 0..=100; the two objects of one faction, and an object without a faction, are ignored. A pair set back to its table value is dropped from the adjustments.
4a. `SurrenderToEnemies()` (ADR-0012 amendment 9): the caller, a non-player creature, clears the actions of every creature within 10 m that is hostile to it and records the pair: the two are neutral with each other, both ways, while their faction row stays as it is (ADR-0012 amendment 14, `FactionState::surrendered`). A faction change of the caller ends it. The party is one side: a caller that surrendered to any current party member is neutral with every current member, also one that joined later, and with every creature of the player's faction, such as a companion a script took out of the party (ADR-0012 amendments 15, 20 and 21). Every ordinary effect of the caller and of every creature or player within the 10 m is stripped, worn-item effects and the kinds death keeps stay; `SurrenderRetainBuffs` spares what the caller applied itself (amendment 41).
5. Saved: `World::factions().adjustments()` (a list in pair order) and, per creature, the sheet's faction.
6. A creature that joins the party takes the player's faction (ADR-0027 amendment 2, `specs/party.md` section 9); the matrix and `hostility` are unchanged, and the pairs the change makes hostile are re-announced as in ADR-0024 amendment 2.

## 2. Line of sight

### 2.1 References and evidence

| Question | reone | KotOR.js | Cotoroid |
|---|---|---|---|
| What blocks | `Area::isObjectSeen`: a ray against the scene graph's collision geometry between points 1.7 m above both objects | `ModuleObject.hasLineOfSight`: a ray from 1 m above both, against closed doors' walkmeshes, then the current and linked rooms' walkmeshes | faces of the area walkmesh and of closed doors whose material has `lineofsight` |
| The material flag | not read | `SurfaceMaterial.lineOfSight`, copied to `face.blocksLineOfSight` | read (`surfacemat.2da`, column `lineofsight`) |
| Doors | the door's collision | closed doors only (`door.isOpen()` skips) | closed doors only, from `<model>0.dwk`; a destroyed door (bashed, or its entity removed) never blocks (ADR-0024 amendment 18) |
| Field of view | 60 degrees (`kLineOfSightFOV`) | none | none |
| Range | the perception range, tested before | the primary perception range, tested before | none in the flag; ranges belong to perception |

`surfacemat.2da` (both profiles, 31 rows): `lineofsight` is 1 for every walkable material (dirt, grass, stone, wood, water, carpet, metal, puddles, swamp, mud, leaves) and for the non-walkable *obscuring*, *nonwalk*, *lava*, *bottomless pit*, *deep water* and *nonwalk grass* materials; 0 for *not defined*, *transparent*, *door*, *trigger* and the placeholder rows. In the first module every walkmesh face, walkable or not, has the flag set; its doors each have a `<model>0.dwk` whose faces all block.

### 2.2 The rules

1. Eye point: position plus `SIGHT_EYE_HEIGHT_MM` (1,500) in z.
2. The segment between two eye points is **blocked** when it touches (closed triangle) a blocking face of the area walkmesh, or of a door's closed walkmesh when the door is not open and is neither endpoint. A segment lying in a face's plane does not block, and a face that contains an **end** of the segment does not block it (`face_blocks`: an observer or a target standing exactly on a wall's plane is touching the wall, not behind it; ADR-0024 amendment 4).
3. The test is exact (signs of tetrahedron volumes in `i128`) and symmetric.
4. `World::line_of_sight(a, b) -> Option<bool>` for entities, `World::line_of_sight_between(p, q)` for ground points; `None` without a sight index. Pure.
5. A door is placed by quantising each DWK vertex to millimetres, turning it by the door's facing (counter-clockwise about +Z; facing 0 leaves it) with the integer CORDIC sine and cosine of `angle::unit_vector`, rounding half up, and adding the door's position.

### 2.3 Not modelled

Placeables and creatures as occluders; the field of view; light; invisibility (stealth mode: section 9); a door's partly open state (open or closed only); doors without a `<model>0.dwk` (they never block, counted); sight through the *transparent* material is clear because the flag is clear.

## 3. Perception

### 3.1 References and evidence

| Question | reone | KotOR.js | Cotoroid |
|---|---|---|---|
| Ranges | `UTC.PerceptionRange` indexes `ranges.2da`: `primaryrange` sight, `secondaryrange` hearing | `PerceptionRange` of the template, else row 11; `getPerceptionRangePrimary`/`Secondary` | template `PerceptionRange`, else `appearance.2da` `perceptiondist`, else the row labelled `percepRngDefault`; the player: `percepRngPlayer` |
| Cadence | `kUpdatePerceptionInterval` 1 s, one area timer | 3 s per creature | 60 ticks (1 s), all creatures |
| Hearing | within the secondary range, no line of sight | within the secondary range **and** a clear line, only if not seen | within the secondary range, no line |
| Sight | within the primary range, in the 60 degree cone, a clear line | within the primary range and a clear line | within the primary range, a clear line, all around |
| Distance | 3D squared, `<=` | 3D, `<` | 3D squared in `i128`, `<=` |
| Dead | dead observers skipped; dead others still perceived | dead others skipped for `GetNearestCreature` | dead observers skipped; dead others perceived |
| Events | `onObjectHeard/Inaudible/Seen/Vanished`; each runs `OnNotice` with `lastPerceived`; order per pair: hearing, then sight | `notifyPerceptionSeenObject` / `HeardObject`, sight first | one event per kind; per pair hearing then sight |
| `GetLastPerceived` | the creature's stored last | the creature's stored last | the running hook's event, else the caller's last |

`ranges.2da` (both profiles, 21 rows): rows 8 to 13 are the perception rows (*short* 10/10, *medium* 20/20, *long* 35/20, *default* 20/20, *player* 250/20, *monster* 28/15; metres). `appearance.2da` has a `perceptiondist` column (no `perception` column) whose value is 9 (*medium*) in all 510 (K1CP) and 509 (vanilla) rows. Every creature of the first module names its row in the template.

### 3.2 The rules

1. **Perceivers.** Every creature and the player has a `Perceiver { sight_mm, hearing_mm, seen, heard, last }`, built at module load.
2. **The pass.** At every tick that is a multiple of 60, for each observer in handle order that is not dead, and each other perceiver in handle order (other than itself): `heard` is `hearing_mm > 0` and `distance^2 <= hearing_mm^2`; `seen` is `sight_mm > 0`, `distance^2 <= sight_mm^2` and the line of sight is clear.
3. **Events.** Compared with the sets: hearing change first (`Heard` / `Inaudible`), then sight change (`Seen` / `Vanished`). Each event updates the sets and `last` and, when the observer has an `OnPerception` script, queues `ScriptHook::Perception` due now with `EventData::perceived`.
4. **Destroyed entities** are dropped from every set silently at the next pass (counted); they raise no event.
5. **Counters** (`PerceptionStats`): passes, pairs, line-of-sight tests and blocks, hooks queued, events per observer, a bounded trace of the first 100,000 events (tick, observer, other, kind), `GetNearestCreature` calls and unknown criteria. Not saved, not hashed.

6. **A faction or reputation change** (ADR-0024 amendments 2 and 5): a living observer that already sees a living creature it now holds hostile gets one `Seen` event for that pair, an `OnPerception` run due at `renotice_due(now)`, two seconds (120 ticks) after the change, so that a script that orders the creature within a second of the change is heard first.

7. **A party member enters a fight** (ADR-0027 amendment 6, ADR-0024 amendment 6, decision of 2026-10-29, provisional; `specs/party.md` section 13): at the start of a combat round that opens a new engagement for the party (an attacker that was not already fighting its target, by its own in-combat state and last target, starts a round on a party member, or the leader starts one on a new target), every other member that is not the leader, alive, commandable, not attacking, already sees the foe and holds it hostile gets one `Seen` event for the foe, an `OnPerception` run due **now**. Not while the play context is not `World`; when it returns to `World` the fights in progress against the party are re-noticed once (ADR-0027 amendment 7). Counted in `PerceptionStats::engagement_renotices` as well as in the event counters and the hooks queued.

### 3.3 Not modelled

Invisibility effects (stealth mode and the stealth skill: section 9), perception of doors and placeables, a field of view, listen patterns and shouts, separate party ranges, a per-creature timer.

## 4. `Affordances` and the original-style cycle

`Affordance.line_of_sight` is `world.line_of_sight(actor, target)`: eye to eye, no range limit. `hostile` stays `None` here; after the combat merge it is `hostility(world, target, actor) == Hostile` (the combat code connects it). The original-style cycle (`SelectNext`/`SelectPrev`) narrows the core's list to entries with `line_of_sight == Some(true)` and an `unavailable` of `None`, and may also require the object on screen; the order and the largest distance stay as in ADR-0016 decision 5.

## 5. Routines

| Routine | K1CP sites | Answer |
|---|---:|---|
| `GetNearestCreature` | 3,525 | section 5.1 |
| `GetObjectSeen` | 1,587 | `oSource` has `oTarget` in sight as of the last pass |
| `GetIsEnemy` | 1,472 | `hostility(oSource, oTarget) == Hostile`; `FALSE` for an invalid object |
| `GetIsFriend` | 267 | `== Friendly` |
| `GetNearestObject` | 108 | the `nNth` nearest object of the type mask, 3D then handle; `oTarget` excluded |
| `AdjustReputation` | 55 | section 1.3 rule 4 |
| `GetIsNeutral` | 35 | `== Neutral` (`TRUE` for an object without a faction) |
| `GetReputation` | 22 | 0 to 100; -1 for an invalid object; 50 for a valid object without a faction |
| `GetLastPerceived` | 17 | the running hook's perceived object; else the caller's last; `OBJECT_INVALID` if none |
| `GetFactionEqual` | 9 | the same faction id (both must have one) |
| `GetLastPerceptionSeen` | 7 | the running hook's event kind is `Seen` (`FALSE` outside) |
| `GetLastPerceptionVanished` | 2 | `Vanished` |
| `GetLastPerceptionHeard` | 1 | `Heard` |
| `GetFactionAverageReputation` | 1 | every member of a faction has the same reputation, so `GetReputation` |
| `GetObjectHeard`, `GetLastPerceptionInaudible` | 0 | as `GetObjectSeen`; `Inaudible` |

Routines that were already in the core and fit this contract: `GetStandardFaction` (1,248), `ChangeToStandardFaction` (859) (ADR-0019). Not done: see ADR-0024 decision 4. `LineOfSightObject` is not declared by either profile's `nwscript.nss`.

### 5.1 `GetNearestCreature(type1, value1, oTarget, nNth, type2, value2, type3, value3)`

Candidates: every creature and the player except `oTarget`. A pair `(type, -1)` is not a criterion. A candidate must meet every criterion. Sorted by 3D squared distance to `oTarget`, then handle; the `nNth` (1-based). `OBJECT_INVALID` for an invalid `oTarget`, `nNth < 1` or too few.

| `CREATURE_TYPE_` | value | Meets when |
|---|---|---|
| `REPUTATION` | `REPUTATION_TYPE_FRIEND` / `ENEMY` / `NEUTRAL` | `hostility(candidate, oTarget)` is friendly / hostile / neutral |
| `PERCEPTION` | `PERCEPTION_SEEN_AND_HEARD` (0) .. `PERCEPTION_SEEN` (7) | `oTarget` sees / hears the candidate as the value says: 0 both, 1 neither, 2 heard not seen, 3 seen not heard, 4 not heard, 5 heard, 6 not seen, 7 seen |
| `IS_ALIVE` | `TRUE` / `FALSE` | the candidate is not dead / is dead; a candidate without hit-point data is alive. Without this criterion, a call with a `REPUTATION` criterion skips dead candidates (ADR-0024 amendment 2) |
| `RACIAL_TYPE` | a race, or `RACIAL_TYPE_ALL` | the sheet's race equals it, or the value is `ALL` |
| `PLAYER_CHAR` | `PLAYER_CHAR_IS_PC` / `NOT_PC` | the candidate is / is not the player |
| `CLASS` | a class | the candidate has a level in it |
| `HAS_SPELL_EFFECT` | a spell | never (no effects exist yet) |
| `DOES_NOT_HAVE_SPELL_EFFECT` | a spell | always |
| any other | | ignored, counted in `PerceptionStats::nearest_unknown` |

## 6. Saved state

| State | Where | Saved |
|---|---|---|
| A creature's faction | `CreatureSheet::faction` | yes (ADR-0019 decision 7) |
| Reputation adjustments | `FactionState::adjustments` | yes: `World::factions().adjustments()` / `restore_faction_adjustments` |
| Perceivers' sets and last event | `Perceiver` | yes: `World::perceivers()` / `restore_perceivers` |
| Discovered creatures | `PerceptionState::discovered` | yes: `World::discovered_entities()` / `is_discovered` |
| Ranges, `repute.2da`, the sight index | content | no |
| Counters and the event trace | `PerceptionStats` | no |

A save loader (ADR-0021) maps `REPUTE.fac` `RepList` entries onto adjustments (a pair that differs from the table) and a creature struct's `PerceptionList` onto the perceiver sets; neither is read yet (the reader exposes the file's presence only).

## 7. Provisional choices

Thresholds; cadence; eye height; hearing without a line; closed doors; the player's range row; the direction of the perception criterion; dead creatures in `GetNearestCreature`; the event model; objects without a faction; the cycle's visibility test; the field of view; the mirrored player column; dead observers and dead subjects; perception gating of an undiscovered offscreen creature; an end on a face.

## 8. Tests

`factions.rs`: the matrix, mirroring, direction, thresholds through routines, invalid and faction-less objects, `AdjustReputation`, `GetFactionAverageReputation`, `ChangeToStandardFaction`, serde. `perception.rs`: sight in an open room, a vertical wall, the gap beside it, flat non-walkable regions, a clearing material, closed and open doors, destroyed doors (`a_destroyed_door_does_not_block_sight`; `use_actions.rs`: `a_bashed_door_does_not_block_sight_even_closed_again_by_script`), a door's own sight, opening a door by interaction, door placement by facing, the load report, the first pass in order, a walk in and out behind a wall, the hook's runs and flags, dead observers, destroyed creatures, ranges by source, `GetObjectSeen`/`Heard`, `GetNearestCreature` by every criterion and order, `GetNearestObject`, `Affordances`, undiscovered offscreen creatures (`undiscovered_offscreen_creatures_do_not_perceive_each_other_f15`), ends on a wall's plane (`an_end_on_the_walls_plane_is_not_behind_the_wall`, `a_creature_held_against_a_wall_still_sees_the_room`), serde and restore, determinism. `sight.rs` (unit): the face rule and `point_on_triangle`. `perception_props.rs`: symmetry and grid-equals-exhaustive on random meshes including extreme coordinates; a face never blocks from its own corner; random creature layouts are deterministic, ordered and consistent. `party_engagement.rs`: the engagement re-notice of rule 3.2.7 (nine tests, `specs/party.md` section 13).

## 9. Stealth (ADR-0024 amendments 7 and 8)

Implementation: `crates/cotoroid-core/src/stealth.rs`, the hook in `perception/mod.rs`, `script/stealth_routines.rs`, the Stealth arm of `use_actions/skill.rs`; protocol: `CoreCommand::SetStealth`, `RejectReason::CannotStealth`, `CoreEvent::StealthChanged` and `StealthDetected`, `WorldSnapshot::stealthed`, `SkillEffect::Stealth`, `SkillRefusal::StealthBlocked` (added under protocol v29). Tests: `crates/cotoroid-core/tests/stealth.rs`. **Every value below that the content does not give is provisional.** A behaviour description (2026-11-06) settled the entry gate, Solo Mode, combat and the XP award (rules 1, 2, 4 and 6, ADR-0024 amendment 8); its detection formula is **not adopted**. A second version (same day) confirmed the entry gate and added the deduction countdown (section 9.5); the detection formula is still not adopted.

### 9.1 What the content gives (counts and structure)

- `skills.2da` (k1-patched) row 2 is Stealth: untrained 0, key ability DEX. The registry constant is `SKILL_STEALTH`.
- `baseitems.2da` has one row labelled as a stealth unit (belt slot); an item of it is the stealth field generator, in both games. The stealth belts carry skill and ability bonuses or no property, and none has the activation property with the cloaking device power, as this note said until 2026-12-20 (ADR-0024 amendment 23).
- Campaign scripts: `SetStealthXPEnabled` 3 sites, `SetMaxStealthXP` 2, `AwardStealthXP` 9 scripts; `SetCurrentStealthXP`, `SetStealthXPDecrement` and the getters have none. `nwscript.nss` documents the decrement as the amount taken off the stealth XP bonus each time the player is detected.

### 9.2 The rules as built

1. **Who can enter** (2026-11-06): a living creature with **ranks in Stealth above 0 and** an equipped stealth field generator: an item of the stealth unit's base item (`GENERATOR_BASE_ITEM_LABEL`, the `baseitems.2da` label), or one whose activation property names the cloaking device power (`GENERATOR_SPELL_LABEL`, the `spells.2da` label); both case-insensitive (ADR-0024 amendment 23). Both are needed (it was either; an untrained-usable row no longer counts), except that in KotOR II a Force Camouflage power or the Personal Cloaking Shield feat stands in for both (`GameTraits::stealth_without_ranks`, ADR-0024 amendment 24). **Entering engages Solo Mode**; leaving stealth leaves Solo Mode on; the earlier state is not restored (low confidence; section 9.7). A manual Solo toggle while stealthed is allowed and does not end stealth (provisional). Not in combat (`World::in_combat`) and not while the play context is not free play. Leaving is never refused. Entering when already in is a no-op.
2. **How**: `SetStealth { actor, enabled }` (leader only, acts at once, admissible while paused), or `UseSkill` with Stealth and the actor as target (queued; toggles). Both emit `StealthChanged`; the skill also emits `SkillUsed` with `SkillEffect::Stealth`.
3. **Movement**: the run speed is limited to the walk speed while stealthed.
4. **What breaks it**, by `StealthChanged.cause`: `Attacked` (an `AttackResolved` with the creature as attacker), `Hit` (a `Damaged` that applied damage), `Conversation` (a `DialogueStarted` naming it as owner or listener), `Death`, and **`Combat`** (a stealthed creature that is in combat, 2026-11-06; entering in combat is still refused). Read from the tick's events at the end of the step. Not breaking it: being detected, moving, skill use (`StealthCause::SkillUsed` is no longer raised), Force powers and item use (not listed as breaking it).
5. **Detection** (ADR-0024 amendment 13): see section 9.6. It replaces the placeholder `d20 + Awareness + band >= 10 + Stealth`.
6. **Stealth XP**: the area keeps a pool (`SetCurrentStealthXP`, `GetCurrentStealthXP`), a maximum (`SetMaxStealthXP`, `GetMaxStealthXP`), an enabled flag (`SetStealthXPEnabled`, `GetStealthXPEnabled`) and a decrement per detection (`SetStealthXPDecrement`, `GetStealthXPDecrement`; default 0). `SetMaxStealthXP(n)` only lowers the pool to `n` when it is above (amended 2026-12-18, section 9.6). `AwardStealthXP(oTarget)` gives the pool through the ADR-0026 award **only when enabled**, then empties it. **Superseded 2026-11-06 (section 9.5):** the pool is lowered by the decrement only when an observer that newly saw a party creature attacks a party creature within 6 s, no longer once per `StealthDetected` (floor 0). Whether stealth mode is on when the award is made does not matter (the evidence names only the enabled flag). **A behaviour description (2026-11-06, medium):** the first area starts with 300 pending, enabled, and a detection deduction of 300; the first eligible entry at the trigger pays the pending amount once, repeat crossings pay nothing. That matches the rule built here, so the 300 XP award is confirmed. **Amended 2026-11-15 (section 9.6):** a fresh entry reads the area's `StealthXPCurrent`; returning to a kept area does not refill the pool; the timer subtracts the decrement when it runs out too, and only a hostile observer's sighting in an enabled area arms it.
7. **Presentation**: `WorldSnapshot::stealthed` (handle order, left out while empty). The Godot adapter exposes `entity_stealthed(i)`; **no drawing is wired** (left for later).
8. **Saved**: `World::stealth` (the set, the flags, the maximum, the decrement; the optional `solo_before` of 2026-11-06 was removed on 2026-11-18 and an older save's key is ignored), left out of a checkpoint while default (under content fingerprint v15). The pool stays in `ObjectsState`. A module change starts a new world: stealth mode ends silently (no event), Solo Mode is carried as it is, and a kept world's old stealthed set is cleared on return (`World::stealth_leave_area`).

### 9.3 Provisional values

| Topic | Value |
|---|---|
| Entry | who may enter: **ranks and generator**, or in KotOR II a power or feat in their place (amendment 24), no combat, no conversation; Solo Mode engaged and restored (provisional) |
| Breaks | the six breaks (five and `Combat`) |
| Speed | run limited to walk |
| Detection | the opposed score per sense (section 9.6); rolls held 20 s per creature; evaluation every 300..699 ms per observer; ranges rows 12, 11, 18; hostile observers only, held once perceived |
| Stealth XP | the max clamps the pool (no fill); the award needs the flag and empties the pool; decrement default 0, taken by the 6 s spotted-then-attacked countdown (provisional); the 300 XP award confirmed by a behaviour description |

### 9.4 Not modelled

Alarms (a detecting creature does not alert others), a stealth duration or cooldown for the generator, any bonus the generator gives the Stealth skill, invisibility effects, the stealthed creature's visibility on screen (a tint), stealth state across a module change.

### 9.5 The second behaviour description (2026-11-06, ADR-0024 amendment 8)

- **Entry (low).** Confirmed: ranks and generator (KotOR II has an exception, section 9.2 rule 1), Solo Mode engaged, follower movement suppressed, default toggle G. **Selecting another party member does not clear Solo Mode** (verified in the build, test `selecting_another_party_member_keeps_solo_mode_and_stealth`). Which combat cancels stealth is still open.
- **Detection formula (medium), still not adopted.** The description gives the known terms by category (effective Awareness, halved with truncation toward zero in an alternate observer state; minus effective Stealth while active; `-D/3` toward zero; minus 10 in combat; at least 1) and says **the check is deterministic, with no d20**. It also says further observer, target-state and area-context terms exist and are unnamed, and that the halved-state predicate, visibility gates, cadence, range and sharing are open. Rule 5 of section 9.2 stays; a partial adoption would be worse than the placeholder.
- **Deduction countdown (low, provisional), built.** Rule 6 of section 9.2 no longer deducts per `StealthDetected`. A **non-party observer's new sighting** (`Seen`) of a party creature arms a **360-tick (6 s) countdown** on that observer (`DETECTION_COUNTDOWN_TICKS`); an already-seen branch does not arm. An `AttackResolved` by that observer on a party creature during the countdown makes the deduction due; the area's `SetStealthXPDecrement` amount is then taken at the observer's **next update** (floor 0 on the pool). Otherwise the countdown ends and nothing is taken. Our provisional choices: a new sighting during a countdown restarts it and keeps a pending deduction; **any** `Seen` event arms, not only stealth detections; a removed observer drops its countdown. The countdown only affects pending stealth XP; it is not a stealth-break cooldown. Detection ending stealth, alert sharing, retry cadence and exact movement speed stay open.
- **Saved:** `StealthState.countdowns` (observer, end tick, due flag), `serde(default, skip_serializing_if = "Vec::is_empty")`, included in `is_default`. Counters `countdowns_armed`, `deductions`.
- **Tests:** `crates/cotoroid-core/tests/stealth.rs` (`*_stl9`, `*_stl11`).

### 9.6 Detection and stealth XP (2026-11-15, ADR-0024 amendment 13)

Code: `stealth.rs` (`stealth_evaluate`, `stealth_scan_phase`), `perception/mod.rs` (`perception_ranges`, the pass reads `stealth_scan_result`), `perception/ranges.rs` (`PartyRanges`). Tests: `tests/stealth.rs` `*_stl13`. All values are from behaviour descriptions at medium confidence; the Solo Mode restore is held and unchanged.

- **Who evaluates.** The observer evaluates the target (asymmetric). Only a hostile observer evaluates a stealthed creature; non-hostile observers perceive it as before. A creature already seen or heard stays so.
- **Ranges.** Leader row 12, other party members row 11, any non-leader in combat row 18; otherwise the creature's own. Rows missing from `ranges.2da` leave the own ranges. Applied to the whole pass. Scan radius = max(sight, hearing); no other cap.
- **Sight.** Target inside the sight range and a clear line between points 1 m above both. Score = cone + stealth term + Awareness term + observer roll + combat + distance, detected at 1 or more: cone -5 when the target is more than 135 degrees behind the facing (dot below -0.707); stealth term = -(target Stealth + target roll 11..20); combat -10 for an observer in combat; distance 0 up to 6 m, else -trunc(d / 3). KotOR II adds the posture terms of hearing (ADR-0030 amendment 29).
- **Hearing.** Target inside the hearing range; no clear line needed. A target whose effective Stealth is 0 is heard at once (`HEARING_AUTO_WHEN_TARGET_UNSKILLED`, on; ADR-0024 amendment 22; it replaces the observer reading of amendment 13). Else score = line base (0 clear; -2 only a closed door; -5 per whole metre from the listener to the first wall) + stealth term + Awareness term + observer roll + combat + posture (-5 if the target is stationary, +5 if the observer is) - trunc(d / 3) + size (1..5: -8, -4, 0, 4, 8; other 0). The area perception modifier has no source (0).
- **Awareness.** All of it when the observer is stationary or in detect mode 1 or 2 (no source for a mode: 0), roll 1..20; otherwise half toward zero and a roll of 1..10.
- **Rolls and cadence.** Every roll is a hash of the seed, creature, sense and the creature's own 20 s window; no stream draws. Each observer evaluates every 300..699 ms (18..41 ticks, seeded); the 1 s pass reads the last evaluation. Inactive 4 s scans and the 149-update throttle are not built.
- **Stealth XP.** `SetMaxStealthXP` only lowers the current pool to the new maximum and `SetCurrentStealthXP` stops at the maximum (amendment 22). Per-area pool kept with the area; fresh entry from `StealthXPCurrent` (absent: the maximum); no refill on return; the 6 s timer subtracts the decrement at expiry or when an attack makes it due; armed only by a hostile sighting while enabled; an award zeroes the pool and disables it.
- **Not built:** KotOR II's rear blind-spot term (each creature's own `BlindSpot`), target stealth mode 2, hidden target, blind or suppressed observers, invisibility and sanctuary, detect mode sources, alert sharing (nothing is shared).
- **Saved:** `StealthState.scans`, `PerceptionState.party_ranges` (both additive, default omitted).

### 9.7 Stealth and movement (2026-11-18, ADR-0024 amendment 15)

A behaviour description (low confidence) now says ordinary movement and mundane tasks coexist with stealth, only the creature's own attack or combat entry cancels it, and on a module change the party arrives out of stealth with Solo Mode kept and the followers stationary, the earlier Solo state not restored. Built: skill use no longer breaks stealth (rule 4), leaving stealth leaves Solo Mode on (rule 1), and an area change clears the stealthed set of the arriving world, kept or new (rule 8). The hearing clause for an observer with Stealth 0 is repeated without further support; it stays off. Tests: the tests of that rule in `crates/cotoroid-core/tests/stealth.rs`.
