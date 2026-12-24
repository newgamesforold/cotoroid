<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Module transitions (ADR-0023)

How the core leaves one module for another, what it keeps of the module it left, and what a frontend sees. The code is `crates/cotoroid-core/src/transition.rs`, `script/transition_routines.rs` and the loader entry `module::load_module_arriving`. Choices without original-engine evidence are provisional. Nothing here names a module, area, waypoint or tag of the game.

## 1. References

| Question | reone | KotOR.js | xoreos | Cotoroid |
|---|---|---|---|---|
| Door fields | `LinkedToModule`, `LinkedTo`, `LinkedToFlags`, `TransitionDestin` (`door.cpp`, `git.cpp`) | the same (`ModuleDoor.ts`, `ModuleObject.ts`) | not read | the same, flags counted |
| Door click | transition scheduled at once, door not opened (`Module::onDoorClick`) | the controlled member reaches an open door (`transitNPC`) | n/a | act in door range, door not opened; locked fails to open; a link with flags 0 is not a transition (an ordinary door) |
| Trigger | the leader entering schedules it; `OnEnter` not run (`Area::checkTriggersIntersection`) | the current player entering loads it; not in dialog mode; `OnEnter` not run (`ModuleTrigger::onEnter`) | n/a | the leader entering outside a conversation; `OnEnter` not run |
| Request is deferred | `scheduleModuleTransition` stores it | `loadingModule` ignores a second | n/a | stored; first of the tick wins |
| Leaving | `runOnExitScript`, party unloaded | module saved, then disposed | n/a | area `OnExit`, then the world is kept |
| Built modules | kept in `_loadedModules` and reused | rebuilt from the saved state | n/a | kept whole |
| Arrival | `getObjectByTag(LinkedTo)`, else the module entry; `OnEnter` | `transWP`: the waypoint, else the entry | n/a | tag lookup, waypoints first; missing: refused (door, trigger) or the entry point (a script's `StartNewModule`, amendment 4) |

## 2. Data

| GFF | Label | Type | Meaning | Read from |
|---|---|---|---|---|
| door (GIT, UTD), trigger (GIT, UTT) | `LinkedToModule` | resref | the module to enter; empty or absent: not a module transition | instance, else template |
| the same | `LinkedTo` | string | the tag of the object to arrive at (lowercased) | instance, else template |
| the same | `LinkedToFlags` | byte | counted; 0 means "not linked" (`Link::leaves`, ADR-0023 amendment 1) | instance, else template |
| door, trigger (GIT) | `TransitionDestin` | localised string | loading-screen text; not read | none |

`World::links()` lists the links of the loaded module (entity, module, target, flags). A door with a module link and `LinkedToFlags` other than 0 has `Interactable::transition`; a link with flags 0 is an ordinary door or trigger whose scripts decide (ADR-0023 amendment 1).

## 3. Rules

| Question | Rule | Evidence |
|---|---|---|
| Who may transition | the party leader, acting on a door or entering a trigger; any script by `StartNewModule` | reone, KotOR.js |
| Door default action | `Transition` when the world has a module source, else `Unavailable::TransitionNotBuilt`; range `DOOR_RANGE_MM` | choice |
| Locked transition door | effect `Locked`, `OnFailToOpen`; no transition. A locked door that is already open (a script opened it) goes through, ADR-0023 amendment 2 | `Open`'s rule |
| Trigger transition | on the tick the leader enters; `TriggerEntered` is emitted, `OnEnter` is not queued; not in a conversation | reone, KotOR.js |
| `StartNewModule` | stores `(module, waypoint)`; movies ignored; the calling script continues | reone |
| Several requests in a tick | the first wins; later ones, and one made by the exit script, are counted (`ignored_while_pending`) | KotOR.js `loadingModule` |
| When | the last phase of the tick, after the dialogue phase; script work already due at the tick (queued with no delay after the script phase, by a conversation or a later phase) runs first, with the request still pending, and work due later stays with the kept module (ADR-0023 amendment 19) | choice; behaviour description |
| Target ready first | same module / kept module / fresh load; a failure is a refusal and changes nothing. A waypoint the module does not have is its entry point, for a script, a door and a trigger (ADR-0023 amendments 4 and 16) | choice; content |
| Leaving | `DialogueEnded { OwnerGone }` if a conversation is active (no script), then the area `OnExit` with the player as exiting object | reone |
| Carried | player sheet and appearance, player locals and flags, globals, journal, custom tokens, tick, both random streams, action-id counter, party record, talk table, control locks (not the restrict mode, which is the area's: ADR-0014 amendment 3), counters; party of one; the level-up policy and the forced experience still due (ADR-0026 amendment 2) | choice |
| Not carried | conversation context, camera owner, the player's action queue, steering | choice |
| Kept | the whole left world, keyed by module name, unless `modulesave.2da` never keeps the module; entering a module drops the kept modules of the save group its row names. On return its script work (`DelayCommand`, `AssignCommand`, signalled events, timed destroys) keeps its deadline on the run's clock, module, area and creature heartbeats restart a full cycle, timed effects keep their deadline on the run's clock (one that ran out while away ends on the first pass back), other timed work (an action wait, the engine's own timers) shifts by the time away; the original's rule is unknown (ADR-0023 amendments 13 and 14) | ADR-0021 |
| Arrival point | the object with the `LinkedTo` tag (waypoints first, then any kind, in handle order); empty: the module entry point; snapped to the walkmesh, and where it is not on the walkmesh replaced (both games, am. 45) by the nearest walkable point within 20 m (a follower's formation point within 10 m; `GameTraits::arrival_search_mm`, ADR-0012 am. 42); the object's facing | reone, KotOR.js |
| Arrival and triggers | the player is placed outside the occupants of every polygon that contains it, except one that links to another module: the first trigger phase enters it and its `OnEnter` runs (ADR-0012 amendment 8); the leader's enters run before the area's `OnEnter`; in KotOR I every member placed with it enters what it stands in the same way, after the area's `OnEnter`; in KotOR II followers count as inside and enter only by walking in, pending research (`GameTraits::followers_enter_at_arrival`; ADR-0012 amendment 40, replacing amendment 13 in KotOR I; behaviour description, medium confidence) | behaviour description |
| Load events | next tick: fresh module `OnModuleLoad`, `OnSpawn`s, `OnClientEnter`, area `OnEnter`; restored module the same without `OnSpawn` | ADR-0012 section 4, ADR-0021 |
| Same module | the player is placed, the exit hook and the load events run again, no copy is kept | choice |
| Player handle | entity 0 in every module world; the other handles start at 1 | ADR-0010 |

## 4. Protocol (v8 additions)

`DefaultAction::Transition`, `InteractEffect::TransitionRequested`, `TransitionSource { Door, Trigger, Script }`, `TransitionRefusal { NoModuleSource, InvalidName, ModuleNotFound, WaypointNotFound, LoadFailed }`, `CoreEvent::ModuleChanged { tick, source, from, module, area, reentered, waypoint, arrival, facing }`, `CoreEvent::ModuleTransitionRefused { tick, source, module, waypoint, reason }`. `ModuleChanged` is the last event of its tick; the snapshot `step` returns with it is the new module's. A frontend discards its scene and all handles, reads `World::module_view`, and builds from the snapshot.

## 5. Routines

| Routine | K1CP call sites | Behaviour |
|---|---:|---|
| `StartNewModule` | 418 | request (rule above) |
| `GetModuleFileName` | 11 | the loaded module's resref, lowercase |
| `GetTransitionTarget` | 0 | the object with the door's or trigger's `LinkedTo` tag in the loaded module; invalid for a link to another module or no link |
| `GetEnteringObject`, `GetExitingObject` | 712, 34 | already implemented; fed by the load events and the exit hook |
| `GetModuleName` | 0 | `specs/games.md` |

## 6. Tools

- `content transitions <module>`: the links of the module as counts and resrefs, whether the target module and waypoint exist (the target is loaded through the profile's source), the path length from the entry, and the `StartNewModule` call sites with a constant module among the module's loaded scripts.
- `module run ... --transition-trace` prints each module change and refusal and the transition counters. `--force-transition TICK:MODULE[:WAYPOINT]` (**test-only**, repeatable) requests a transition just before a tick's step, as `StartNewModule` would; it is for runs where the content offers no way to reach one without combat or to come back.

## 7. Tests

`crates/cotoroid-core/tests/transitions.rs` (67 tests) and `transitions_props.rs` (one proptest), on two synthetic modules: a door, a trigger and `StartNewModule` each leave and arrive at the waypoint; a locked door stays; a creature in a transition trigger does nothing; the load events in order with `GetEnteringObject`; the exit hook; arrival inside a trigger enters it, at the entry point, at a waypoint, in a restored module and in the same module, except in a transition trigger (amendment 8); the carried state (sheet, globals, journal, clock, locks, locals, model); going back restores the left module (destroyed object, locals, commandable, no second spawn, delayed command due while away runs at once); an action wait in progress ends at its original deadline on the run's clock (amendment 18); a conversation ends on leaving; the first request wins; work due at the tick of the change runs before the module is left (amendment 19); refusals (missing module, missing waypoint in a fresh and a kept module, invalid names, no source); the same module again; determinism across a round trip and across a cloned world; random request sequences never panic and are deterministic. The CLI module has unit tests for the force word and the trace.
