<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0023: Module transitions

- **Title:** Leaving a module through a door, a trigger or `StartNewModule`: the module source, what carries over, the kept state of a left module, the arrival, the last phase of the tick, and the protocol v8 additions it needs
- **Status:** Accepted (2026-10-22; some choices are provisional). Amended 2026-10-23 by ADR-0025 amendment 1: the player's items are carried to the new world (decision 3), and the Godot adapter follows a transition. Amended 2026-10-23 by ADR-0026: effects, the derived view, feats, skills, saving throws and experience.
- **Date:** 2026-10-22
- **Amends:** ADR-0020 decision 3 (a door that leads to another module is a `Transition` when the world has a module source, and keeps `TransitionNotBuilt` when it has none), ADR-0012 decision 11 and `specs/scheduler.md` section 12 (the left module's queue is kept, not discarded; decision 5 below), ADR-0012 section 3 (the tick gains a last phase; decision 4 below), ADR-0010 (every module world has the player as entity 0 and its own `ModuleView`; decision 4). ADR-0021 is not amended; decision 3 says how the two line up. Protocol additions are marked **v8** and are meant to join the v8 bump of ADR-0022 (nothing else is renumbered).
- **Builds on:** ADR-0006 (determinism), ADR-0010 (module worlds, handle order), ADR-0012 (the tick, the load events, script state), ADR-0014 (control state), ADR-0018 (conversations), ADR-0019 (the one sheet type), ADR-0020 (interaction), ADR-0021 (saves).
- **Spec:** `specs/transitions.md` (the rules and the reference survey).

## Context

ADR-0020 refuses a door whose `LinkedToModule` names a module (`TransitionNotBuilt`) and counts it. The opening of KotOR I is several modules, so playing it through needs transitions. In K1CP content (`content transitions`): the first module has one door to another module (arriving at a waypoint, `LinkedToFlags` 2) and no trigger link; the second has no door or trigger link and one script call site `StartNewModule("<module>")` with a constant module; across the install the plot graph finds 152 transition edges (doors and triggers) and 173 `StartNewModule` call sites, 167 of them with a constant module. `StartNewModule` has 418 K1CP call sites (393 vanilla), `GetModuleFileName` 11, `GetTransitionTarget` 0, `GetModuleName` 0.

The references agree on the sources and on how they are used:

- **Fields** (reone `resource/parser/gff/git.cpp`, `utd.cpp`, `utt.cpp`; KotOR.js `ModuleObject.ts`, `ModuleDoor.ts`, `ModuleTrigger.ts`): a door and a trigger, in the GIT instance (and the UTD or UTT template), carry `LinkedToModule` (resref), `LinkedTo` (string: the tag of the object to arrive at) and `LinkedToFlags` (byte), and the GIT instance a `TransitionDestin` (a localised string, the loading-screen text). A waypoint has `LinkedTo` too (reone: "not applicable, always empty").
- **Doors:** reone `Module::onDoorClick` schedules the transition at once when `LinkedToModule` is set and does not open the door; KotOR.js `ModuleDoor::transitNPC` loads the module when the controlled party member reaches an open door with a linked module.
- **Triggers:** both engines load the module when the player (reone: the party leader) enters a trigger with `LinkedToModule`, and do not run the trigger's `OnEnter`; KotOR.js ignores it in dialog mode.
- **Loading** (reone `Game::scheduleModuleTransition`, `loadModule`; KotOR.js `GameState.LoadModule`): the request is stored and done later (a second request while one is loading is ignored); the area's `OnExit` runs (reone) and the party is unloaded; the module is built (reone keeps built modules in `_loadedModules` and reuses them, KotOR.js saves the module state first), the party stands at the object with the `LinkedTo` tag (reone: `getObjectByTag`, any object; KotOR.js: a waypoint), else at the module's entry point, and the area's `OnEnter` runs.
- **Saves:** an original save keeps per module state: `SAVEGAME.sav` holds a nested archive for every module the game has visited, each with that module's IFO (locals, `EventQueue`, player list), ARE and GIT (ADR-0021 context).

## Decision

1. **The sources.** Three things ask for a transition, and all of them only *request* (decision 4 says when it happens):
   - **A door** whose `LinkedToModule` names a module, acted on by the party leader: the `Interact` default action `Transition` (protocol **v8**), in door range like `Open` (`DOOR_RANGE_MM`), without opening the door. A locked door fails to open instead (`OnFailToOpen`, effect `Locked`), as for `Open`. The request carries the module and `LinkedTo` as the waypoint.
   - **A trigger** whose `LinkedToModule` names a module, entered by the party leader outside a conversation: the request replaces the trigger's `OnEnter`, which does not run (`TriggerEntered` is still emitted). Another creature entering does nothing.
   - **A script's `StartNewModule(sModuleName, sWayPoint, sMovie1 .. sMovie6)`**: the module and waypoint as given; the six movie names are ignored (presentation).

   The module and waypoint are trimmed and lowercased. `LinkedToFlags` is read and counted (`flagged_links`) and not interpreted (no reference engine does; the first module's door has 2, which is the "waypoint" value of the NWN convention). A door or trigger with `LinkedTo` and no module is not a module transition; neither reference engine acts on it, the old code counted it, and now `GetTransitionTarget` answers for it (decision 6). `TransitionDestin` is not read (text for the loading screen).

2. **Where the next module comes from: `ModuleSource`.** The core has no resource manager, so a world that is to enter other modules holds an `Arc<dyn ModuleSource>` (`transition::ModuleSource`, `World::attach_module_source`): `load(module, &Arrival) -> Result<LoadedModule, SourceError>`, which loads the module exactly as a content start does (`module::load_module_arriving` is the same loader as `load_module_overlaid`, ADR-0021, with the player and the arrival waypoint given) and answers `NoSuchModule`, `InvalidName`, `NoSuchWaypoint` or `Failed`. Two implementations ship: `ManagerModuleSource` (a profile's `ResourceManager` behind a mutex; it makes the module current, then loads) and `FilesModuleSource` (modules held in memory, for synthetic fixtures and tools). The CLI attaches the first to every `module` command that loads a module, `module run --from-save` included. A world with no source (the Godot adapter, today) refuses every request (`NoModuleSource`) and offers a transition door as `TransitionNotBuilt`, so every earlier hash is unchanged. Doing the load inside `step` keeps every driver (`run_scheduled_keep`, the dialogue runner, the Godot stepper) unchanged; the cost is a load, tens of milliseconds to seconds, inside one step.

3. **What carries over, and what a left module keeps.**

   *Carried* (the player's, or the game's, not the module's): the player's creature sheet (ADR-0019) and appearance, so its model is resolved in the new module; the player's script locals and flags (`ObjState`, without its action queue); the globals (`GLOBALVARS` in an original save), the journal (`PARTYTABLE.res`'s journal), the custom tokens; the clock (the tick: time does not restart); the script random stream and the world's random stream; the action-id counter; the party facts of a save start (`PartyRecord`; gold and experience); the talk table; the control locks and the restrict mode (the leader is the player, the party is the player alone: the party system does not exist, Phase 3); the counters. The conversation context and the camera owner do not carry: a conversation in progress ends (decision 4).

   *Kept* (the module's own): everything else. The module the player leaves is kept **whole** in the world, keyed by its name: the entities with their positions, facings, sheets, open and lock state, destroyed objects (gone), spawned objects; every object's script state (locals, hooks, action queue, tag index, commandable, plot flags); the module and area script objects' locals; the work queue (delayed commands, hooks, heartbeats); the trigger occupancy; the animation timing; the walkmesh and the module view. Going back takes the kept world out of the map and makes it the current world again; what is carried is copied in. **The kept module's clock is frozen while the player is away:** when it is restored its queue is shifted by the time spent away, so a delayed command resumes with the delay it had left (ADR-0012 decision 11 had said the queue is discarded; the test `going_back_restores_the_module_left` pins the new rule).

   *How this lines up with ADR-0021.* An original save stores one nested archive per visited module, holding that module's IFO (module locals, `EventQueue`, player list), ARE and GIT (area locals and every object). The kept world is the in-memory form of the same thing: the module's locals and the area's locals are the module's and area's `ObjState`, `EventQueue` is the work queue, the GIT is the entities. A save start (ADR-0021) fills **the current module only** (`LASTMODULE`); the save's other module archives are not read, so a module the save had visited is loaded from content at its first entry (the save's `not_applied` list already counts them). The follow-up the design leaves room for: the module source's load takes an `Overlay` (saved GIT and area, ADR-0021 decision 1) for a module whose archive the save holds, and a Cotoroid save writes each kept module as such an archive. Neither is built; the serde types are the same ones ADR-0012 section 10 already lists.

4. **The tick, and what a frontend sees.** The tick gains a **seventh and last phase** after the dialogue phase (ADR-0012 section 3, ADR-0018): **transition**. Requests made earlier in the tick (a command's act, the trigger phase, a script in the script phase or in a conversation) are stored; the first request of a tick wins and later ones are counted and dropped (reone and KotOR.js do the same while a load is under way); a request made by the area's exit script is dropped too. The phase:
   1. makes the target ready *without touching the old module*: the same module again (the player is only placed), the kept module of that name, or a fresh load through the source; the arrival waypoint must exist (decision 5). Failure here is a **refusal**: `ModuleTransitionRefused { tick, source, module, waypoint, reason }` with `NoModuleSource`, `InvalidName`, `ModuleNotFound`, `WaypointNotFound` or `LoadFailed`, and nothing has changed (no hook ran, nothing was kept; a refused kept module stays kept);
   2. leaves the old module: a conversation in progress ends with `DialogueEnded { OwnerGone }` (no script runs), then the area's `OnExit` runs with the player as `GetExitingObject` (reone); no other leave hook is fired (`Mod_OnClientLeav` is not a fired hook);
   3. swaps the worlds: the old world, with the events of the tick, becomes the kept state of its module; the new world takes what is carried (decision 3) and the tick's events;
   4. places the player, and for a restored module queues its load events;
   5. emits `ModuleChanged { tick, source, from, module, area, reentered, waypoint, arrival, facing }` **last**.

   The snapshot `step` returns is the new module's. A frontend that sees `ModuleChanged` discards its scene and every entity handle it holds, reads the new `ModuleView` (`World::module_view`) and builds from the snapshot; the player is entity 0 of every module world, and the other handles start again from 1 (ADR-0010 handle order). Nothing of the new module runs in the tick of the transition: its load events are due at the next tick.

5. **The arrival.**
   - **Where.** The object with the `LinkedTo` tag in the new module: waypoints first, then any other object, in GIT order (reone `getObjectByTag`; KotOR.js waypoints). An empty tag is the module's entry point (`Mod_Entry_*`, as a content start). A tag that names nothing is **refused** (`WaypointNotFound`), where reone and KotOR.js fall back to the entry point (the decision is a refusal, and a broken link is then a visible defect of the content rather than a silent teleport to the start of the module). The position is the object's, snapped to the walkmesh; the facing is its facing; the player's locomotion is idle and its queue empty.
   - **Triggers at arrival.** (Replaced by ADR-0012 amendment 8: the player entering a polygon it is placed in, except a polygon that links to another module.) The player is placed counted as already inside every trigger polygon that contains the arrival point, so arriving in one is not entering it (ADR-0012 decision 4). Without this a waypoint inside a transition trigger would send the player back at once.
   - **Load events, in order,** at the next tick, in the order ADR-0012 section 4 gives for a load: for a **fresh** module, `OnModuleLoad`, each creature's `OnSpawn` in handle order, `OnClientEnter` (`GetEnteringObject` is the player), the area's `OnEnter` (the player), and the first heartbeats at 360 ticks; for a **restored** module, `OnModuleLoad`, `OnClientEnter`, the area's `OnEnter`, and no `OnSpawn` (the creatures already ran theirs; ADR-0021's rule for a save load); its heartbeats are in its shifted queue.
   - **Same module.** `StartNewModule` naming the module the world is in places the player at the waypoint, runs the area's exit and the load events again, and keeps no copy.

6. **Routines** (`script/transition_routines.rs`, by K1CP call-site count): `StartNewModule` (418), `GetModuleFileName` (11; the module's resref, lowercase), `GetTransitionTarget` (0; the object with the door's or trigger's `LinkedTo` tag in the loaded module, `OBJECT_INVALID` for a link to another module or no link). `GetEnteringObject` (712) and `GetExitingObject` (34) are already implemented and are what the load events and the exit hook feed. `GetModuleName` (0 call sites) is not implemented. `JumpToLocation` and `ActionJumpToLocation` stay as they are (118 and 312 sites): a `location` has no area (`LocationValue`), and **only the entry area of a module is loaded**, so a jump into another area of a multi-area module is not built; `content transitions` prints the area count, and a jump to an object that is not loaded does nothing (as `ActionJumpToObject` does for any invalid target).

7. **Protocol (v8 additions, additive; this ADR opens v8: `PROTOCOL_VERSION` is 8 from its merge, and ADR-0022 adds its own v8 variants).** `DefaultAction::Transition`; `InteractEffect::TransitionRequested`; `TransitionSource { Door, Trigger, Script }`; `TransitionRefusal { NoModuleSource, InvalidName, ModuleNotFound, WaypointNotFound, LoadFailed }`; `CoreEvent::ModuleChanged` and `CoreEvent::ModuleTransitionRefused`. `Unavailable::TransitionNotBuilt` stays for a world without a source. Strings in the new events are module, area and waypoint resrefs (lowercase), as `ScriptRan` carries script names. The events join the determinism hash like every event.

8. **Not in scope.** The party and companions (a party of one is moved; the party system and its follow rules are Phase 3), loading screens and movies, the map and the world map, multi-area modules (one area loads), `LinkedToFlags`, reading the other modules of an original save and writing Cotoroid saves (decision 3 says where they plug in), module transitions of a party member other than the leader, and the Godot frontend: its adapter has no module source and does not rebuild its scene on `ModuleChanged` yet (a named follow-up of this part).

## Consequences

- The first module to the second plays on K1CP content through the door: the leader reaches the door by `--interact` and the module changes. The earlier hashes are unchanged on both profiles.
- A world is no longer one module: it holds a map of kept worlds. Cloning a world clones them (the Godot adapter and the tests clone worlds; none holds more than a few modules).
- A restored module fires `OnModuleLoad` again. Content that guards with globals or locals (as K1CP scripts do, per ADR-0021) is unaffected; content that does not repeats its work, as in the original.
- `ModuleView` is per module; the frontend contract becomes "re-read it on `ModuleChanged`".
- Every conversation end script that calls `StartNewModule` works as it stands: the conversation is cleared before its end script runs (ADR-0018), so the request finds no conversation to end.

## Alternatives considered

- **Do the transition between steps, in the driver** (the CLI or Godot loads the next module and builds a new world). Rejected: every driver (the CLI has five run loops, Godot its stepper) would repeat the carry rules, and the events of the tick would have to be stitched across two worlds. The cost of the chosen design is a load inside a step, which a driver may hide behind a loading screen as the original does.
- **Keep only the changed parts of a left module** (a diff against content). Rejected: objects are created and destroyed in play, and a diff needs the content again at restore; ADR-0021 rejected the same idea for saves. The whole world is the simplest thing that cannot lose state.
- **Reload a revisited module from content** (KotOR.js saves a module and loads it again from its saved state, but its saved state is the GFF round trip). Rejected: going back would lose everything the game does not yet write back to GFF, and the point of the kept state is that going back restores the world.
- **Run `OnExit` and the swap in the same tick as the load events.** Rejected: the new module's load events would run in a tick whose commands, movement and triggers belong to the old module; the next tick is the first of the new module.
- **Interpret `LinkedToFlags`.** Rejected: no reference engine reads it and the one link in the content that sets it (2) has a waypoint target, which is the default.
- **Fall back to the entry point when the waypoint is missing.** Rejected: the decision was a refusal with a reason (the references fall back to the entry point; see amendments 4 and 16).
- **Share one `ResourceManager` mutably between the world and the frontend.** Rejected: the manager's current module is part of its state; the source owns its manager and sets the module before every load.

## Amendment 1 (2026-10-25): `LinkedToFlags` 0 is not a link

**Status: Accepted** (the choice is provisional). Decisions 1 to 8 stand, except as this section says (decision 2's "read and counted, not interpreted" and the rejected alternative "Interpret `LinkedToFlags`"). No protocol, save-schema or fingerprint change.

- **Evidence.** Across all 156 door and trigger links of the K1CP modules, 154 have `LinkedToFlags` 1 or 2 (NWN's "link to a door" and "link to a waypoint") and exactly two have 0 (counted with `content transitions` over every module of the profile). The first is a door with an `OnOpen` script and the second a door of one module to another (its script was not read). The first door's `OnOpen` script runs a conversation and a party-selection screen, and its exit script is the one `StartNewModule` call site that leads on. Under the old rule (a module name alone made a transition) the door changed module the moment it was clicked, the script never ran, the party selection never opened and the companion never joined.
- **The rule.** A door or trigger link is a transition only when it names a module **and** `LinkedToFlags` is not 0 (`Link::leaves`). Flags 0 is NWN's "not linked": the door is an ordinary door (default action `Open`, `OnOpen` runs, a lock fails with `OnFailToOpen`), the trigger an ordinary trigger (`OnEnter` runs). Whatever the object's scripts do, including `StartNewModule`, happens as for any script. `Interactable::transition` and the protocol's `transition` flag follow it. `LinkedToFlags` values 1 and 2 are still not told apart.
- **Unchanged.** Links with flags 1 or 2, links with a tag and no module, `GetTransitionTarget`, the `flagged_links` counter (still counts requests of non-zero links), and every run that passes through a door of the first module (flags 2).
- **Tooling.** `content transitions` still lists a flags-0 link and appends "flags 0: not a transition, its scripts decide".
- **Tests** (`crates/cotoroid-core/tests/transitions.rs`): `a_door_link_with_flags_zero_is_an_ordinary_door_that_runs_its_on_open`, `a_door_link_with_flags_zero_leaves_when_its_script_starts_the_module`, `a_trigger_link_with_flags_zero_runs_its_on_enter_and_stays`. The synthetic transition tests that built links with flags 0 now say 2.

### Alternatives considered

- **Run the door's `OnOpen` first and also transition.** Rejected: the transition would end the module in the same tick and the party selection screen of the script would never be answered.
- **Run `OnOpen` only for doors that have one.** Rejected: it encodes the fix as "a script exists" instead of what the field says, and the field gives the same answer on all 156 links.

## Amendment 2 (2026-10-26): a locked transition door that a script has opened lets the actor through

**Evidence.** A door that links to another module is locked at load; its `OnFailToOpen` script makes the door open itself (`ActionOpenDoor` on `OBJECT_SELF`) and tests the party for an item; the door then opens, with the lock still set. A second use by the player answered `Locked` again, ran the hook again (which failed with `already_open`), and the player could never pass. The door-to-door transition test was `locked`, with no look at the open state.

**Decision.** A `Transition` act on a door that is open does not read the lock: a lock stops a door from opening, and this one is open. A closed locked door answers `Locked` and runs `OnFailToOpen` as before; a locked door that is open (a script made it open itself) goes through. The hook does not run again for it. No other act changes (an open door still offers nothing but `Close` or the transition; containers are unchanged). Whether the original carries the actor through in the same click is not known (the door's script runs after the act has failed); the engine needs a second use, and this is provisional.

**Tests.** `a_locked_transition_door_a_script_has_opened_lets_the_player_through` (fails with the rule removed, checked) and `a_locked_closed_transition_door_still_refuses_twice` in `crates/cotoroid-core/tests/transitions.rs`. `specs/transitions.md` row "Locked transition door".

## Amendment 3 (2026-10-26): the combat dice and the attack-variant stream are carried

**Evidence.** Decision 3 lists "the script random stream and the world's random stream" among what a transition carries. The world's generator also holds two streams that the combat part owns: the combat dice (stream 2, ADR-0022 decision 4) and the attack-variant stream (stream 3, ADR-0022 amendment 4). The code carried the first two only. A transition builds the new module's world with seed 0, so from the first module change on, the combat dice (and the variant stream) were those of seed 0 for every run, whatever its seed. Every seed met the same rolls in the first fight of the second module, and the outcome of that fight turned on which of the two sides rolled first, a difference of one tick.

**Decision.** `World::carry_from` carries, besides the streams it already carried, the combat dice (generator position, drawn count and any forced faces a test queued) and the attack-variant stream (generator position and draw count). A module world that is restored (going back to a module left) is overwritten in the same way: the streams belong to the run, not to the module. `Combatant::last_attack_variant` and the other per-creature combat state stay with the module's creatures.

**Not changed.** Both streams were already saved as exact positions with the world (ADR-0031 amendment 7), so the native save container, the schema version and the content fingerprint (`cotoroid-content-v6`) are unchanged. The protocol is unchanged. The hash of a world changes from the first transition on, because the streams are different from there.

**Consequences.** Fights after a module change draw from the run's own stream, so the seed of a run now reaches them. Hashes after the first module change move in every run.

**Test.** `the_combat_dice_and_variant_stream_continue_across_two_transitions` in `crates/cotoroid-core/tests/transitions.rs` (A to B to A: the stream positions are unchanged by each transition and the following draws equal those of a world that never moved; they differ from seed 0's and from another seed's). Checked to fail with either line of the carry removed.

## Amendment 4 (2026-10-28): a script's `StartNewModule` to a waypoint the module does not have arrives at the entry point

**Evidence.** Decision 5 refuses a transition whose waypoint tag names nothing in the target module (reone and KotOR.js fall back to the entry point; the decision was a refusal). A run through the opening chapters meets the first such link in the content: after a scripted minigame module the module's end script calls `StartNewModule` with a waypoint tag the target module does not have (it is in neither the vanilla nor the K1CP resource files of that module). The original therefore starts the module at its entry point. With the refusal the run stopped in the minigame module (two `waypoint_not_found` refusals, 12 ticks apart, and nothing further).

**Decision.** A transition requested by **a script** (`TransitionSource::Script`: `StartNewModule`) whose waypoint is not found in the target module (a fresh load, a kept module, or the module the world is already in) arrives at the module's **entry point** instead of being refused. The `ModuleChanged` event then carries the empty waypoint (the entry point, as for a call that gives none) and the counters count an arrival at the entry. A **door** or **trigger** link keeps the refusal (`WaypointNotFound`): that is data of one module pointing at another, and a broken link stays a visible defect. Nothing here names a module, tag or waypoint.

**Not changed.** No state is added (the counters are the existing ones), so the save schema, the protocol and the content fingerprint (`cotoroid-content-v11`) are unchanged. The only hash that moves is that of a run that made such a call (before, it stopped refusing).

**Tests.** `a_script_transition_to_a_missing_waypoint_arrives_at_the_entry_point_tf62` (fresh module, kept module, the same module; the event names the entry; the counters) and `a_door_to_a_missing_waypoint_is_still_refused_tf62` in `crates/cotoroid-core/tests/transitions.rs`. The refusal test of the three sources it replaces (`a_missing_waypoint_is_refused_in_a_fresh_and_in_a_kept_module`) now covers the door only.

## Amendment 5 (2026-11-07): the movie names of `StartNewModule` are presentation `Movie` events

**Evidence.** `StartNewModule(sModuleName, sWayPoint, sMovie1 ... sMovie6)` carries up to six movie names that the original shows around the module change. Until now the core accepted and ignored them, so a frontend never learned of them.

**Decision.** At the call, each movie name that is not empty (after trimming) is passed in order (sMovie1 first) through the same path as `PlayMovie` (ADR-0029): a `PresentationChange::Movie { name }` event with the name in lowercase, and the `movie` counter. Empty slots are skipped; the order of the rest is kept. The events are emitted when the script runs, so they come before the `ModuleChanged` event of the end of the tick. The core blocks nothing: the transition is requested and happens exactly as before, `IsMoviePlaying` stays FALSE (ADR-0029 decision 6), and no simulated time passes for a movie.

**Not changed.** The protocol types and `PROTOCOL_VERSION`, the save schema and the content fingerprint. A run that calls `StartNewModule` with movie names gains `Movie` events and a `movie` count in its presentation statistics.

**Tests.** `start_new_module_plays_its_movie_names_in_order_as_presentation_events_and_still_transitions` in `crates/cotoroid-core/tests/transitions.rs`.

## Amendment 6 (2026-11-07): a locked transition door that a script opens carries on into the module in the same use

**Evidence.** A door that links to another module is locked at load; its `OnFailToOpen` script makes the door open itself. Amendment 2 let the second use through, but the open door is no longer offered to the player's click, and a player who simply walks through the open doorway reaches an empty recess and no module change. The door could not be clicked a second time.

**Decision.** When a door that links to a module is opened while it is still locked (only a script can do that), the actor being the party leader who last used it and standing within door range (2 m), the core requests the door's transition at once, as a use of an unlocked transition door does. Nothing is read from content; the rule is the shape of the failed-to-open hook. A second use still works for a door left open in other ways (amendment 2). This settles one click, provisionally.

**Not changed.** The protocol, the save schema and the content fingerprint.

**Tests.** `a_locked_transition_door_a_script_has_opened_lets_the_player_through` in `crates/cotoroid-core/tests/transitions.rs` (now one use).

## Amendment 7 (2026-11-10): walking through an open transition door leaves; the area-transition panel

**Evidence.** In a module whose arrival scene opens its exit door, the door stands open after the scene (the scene's exit script opens it, the only `ActionOpenDoor` of the module; nothing in the module closes it, and no reference engine closes a door by itself). Behind it is a static door that offers nothing. Nothing showed that the opening was the way out; only a click that happened to reach the door through the doorway left. KotOR.js (`ModuleDoor`, `CollisionManager`, `InGameAreaTransition`, GPL-3.0): while the leader is within 5 m of an open door with a linked module, the game's `areatransition` panel names the door's `TransitionDestin`; the leader crossing the door's transition plane loads the module (`transitNPC`: an open door, not in a conversation). The panel is in the game files (`areatransition.gui`: three labels, no button).

**Decision.**
1. **Walking through.** After the movement phase, the party leader who moved through the doorway of an **open** door whose link leaves (amendment 1), in free play (`PlayContext::World`), with a module source and no request stored, requests that door's transition, as a use does (`TransitionSource::Door`). The doorway is the door's plane through its position along its width (the facing turned back a quarter turn, the model's X axis); a move counts when it crosses the plane within `DOORWAY_HALF_WIDTH_MM` (2.5 m) of the middle, by at most `DOORWAY_MAX_STEP_MM` (1 m) in the tick, within `DOORWAY_HEIGHT_MM` (2 m) of the door's height. Integers only (`crosses_doorway`). The test compares the leader's position before and after the tick's movement, so nothing new is saved. A closed transition door is unchanged: it blocks and is left by using it. Counted in `TransitionStats::doorways_walked` (left out of a save while zero).
2. **Destination name.** A door's `TransitionDestin` (the GIT instance's, else its template's) is read at load and again on a restore (matched by the GIT door index), kept as presentation (`#[serde(skip)]`, like placeable names), and given as text through the talk table by `World::door_destination`.
3. **The panel** (frontend, `scripts/transition_panel.gd`): while the world is in free play on screen, the open door the core offers the leader that names a destination and whose line (2.5 m either side of its middle) is nearest the leader, within 5 m, is named in a framed line at the top centre (the game panel's place: 80 of 480 from the top). It only informs. The game panel's icon is not shown yet.

The widths and the step limit are ours (KotOR.js uses the door model's `trans` mesh and a 5 m line).

**Not changed.** The protocol types and `PROTOCOL_VERSION`, the save schema (one counter, omitted at zero) and the content fingerprint. A run changes only where the leader walks through an open door that leads away.

**Tests.** `a_doorway_is_crossed_through_its_width_by_a_step_not_a_jump` (unit, `transition.rs`); `walking_through_an_open_transition_door_leaves_by_it`, `walking_at_a_closed_transition_door_or_through_an_open_plain_one_stays`, `a_door_names_where_it_leads_from_its_transition_destination` in `crates/cotoroid-core/tests/transitions.rs`.

## Amendment 8 (2026-11-19): a door whose scripts do the leaving stays shut

- **Context.** Amendment 1 made a door that names a module with `LinkedToFlags` 0 an ordinary door: using it opened it and ran `OnOpen`, whose script does the leaving. A scripted exit door runs a conversation and a party-selection screen from `OnOpen`; the exit script leaves only on Confirm (ADR-0027 amendment 16). After a Cancel the door stood open, and an open door has nothing left to use, so the player could not leave. The door should stay closed on Cancel.
- **Decision.** Such a door (`Interactable::scripted_exit`) runs `OnOpen` on every use, records who used it (`GetLastOpenedBy`), but its open state does not change and no `OpenStateChanged` is emitted. Its default action stays Open, so it can be used again. A script's `ActionOpenDoor` on it still opens it. Provisional: whether the original shows this door opening is not checked.
- **Saves.** One field, `scripted_exit`, left out while false. A save made before this change restores the door without it (an ordinary door) until the module is loaded fresh.
- **Hashes.** Change only in a run that uses such a door: the door's open state stays false. Two such doors exist in the K1CP profile.
- **Test.** `a_door_link_with_flags_zero_is_an_ordinary_door_that_runs_its_on_open` (`crates/cotoroid-core/tests/transitions.rs`) now checks the door stays shut and runs `OnOpen` again on a second use.

## Amendment 9 (2026-11-20): the area-transition panel names closed exit doors too

- **Context.** Amendment 7 showed the panel only near an **open** door that leads away. Most exit doors are closed until used, so the panel almost never showed; the player should be told where a door leads before going through it.
- **Decision.** `World::door_destination` answers only for a door whose link leaves the module (`Link::leaves`), whether it is open or closed. The panel (`scripts/transition_panel.gd`) drops its open-door condition: a door the core offers the leader, with a destination name, within 5 m of its line. A door whose link has flags 0 (amendments 1 and 8) names nothing. Triggers that lead away are not named yet.
- **Content.** In the K1CP profile, 112 of the 114 doors whose link leaves name a destination by talk-table reference; 2 name none and show no panel. All 36 triggers that leave name one.
- **Not changed.** The protocol, the save schema, the content fingerprint and every hash: the name is presentation and is not saved.
- **Test.** `a_door_names_where_it_leads_from_its_transition_destination` (`crates/cotoroid-core/tests/transitions.rs`): closed and open, and nothing for flags 0.

## Amendment 10 (2026-11-20): the area-transition panel names trigger exits too

- **Context.** Amendment 9 left out the exits that are walked into: triggers whose link leaves the module.
- **Decision.** A trigger's `TransitionDestin` (the GIT instance's, else its template's) is read at load and on a restore, as a door's is, and kept the same way (not saved). `World::trigger_exit_near(reach_mm)` gives the trigger whose link leaves, that names a destination and whose polygon is nearest the leader on the ground within the reach: the trigger, the distance (0 inside it, integers only) and the name. The panel asks for it with its 5 m reach and names the nearer of that trigger and its door; a tie goes to the door. Height is not compared.
- **Not changed.** The protocol, the save schema, the content fingerprint and every hash.
- **Test.** `a_trigger_that_leads_away_is_named_when_the_leader_is_near_it` (`crates/cotoroid-core/tests/transitions.rs`). The panel's choice between a door and a trigger has no automated test.

## Amendment 11 (2026-11-22): smaller saves: a kept module keeps none of the run's state

- **Why.** A save audit found that each kept module held a full copy of the run-wide state `carry_from` had just copied into the next world. On return, `carry_from` overwrites that copy before anything reads it. In an end-game save (96 kept modules) that was about 22 MB of 117 MB: script streams, combat dice and variant streams, globals, the script log and counters.
- **Decision.** `swap_in` calls `World::shed_run_state` on the world it keeps. That resets the script environment (ADR-0012 amendment 24), the combat dice and variant streams, the script globals, journal, custom tokens, reply records, log, script and dialogue counters, the item, control, interaction and commerce counters, the level-up state, the galaxy and pazaak state, and the faction adjustments. It also clears the module's own perception trace (tooling output, up to 100,000 entries).
- **Kept as before,** because a return reads them: the kept world's tick (the time-away shift), the party table and kits, and the player's AI, script object and sheet entries.
- **Commerce counters.** A return used to add the kept world's store-load counts to the run's, so going back and forth grew them like a Fibonacci sequence. That double count is gone; the counters are diagnostics.
- **Older saves.** The protocol 40 to 41 step (ADR-0055 amendment 2) runs the same reset on every kept world through its world hook `migrate::v40::shed_kept_worlds`.
- **Hashes.** Snapshot determinism hashes are unchanged. `state_hash` and save bytes change.
- **Tests.** `transitions::the_player_globals_journal_clock_and_locks_travel` (a kept module holds no globals, journal, log or stream positions, and a return brings back the run's values); `the_combat_dice_and_variant_stream_continue_across_two_transitions`.

## Amendment 12 (2026-12-08, provisional): a left module's delayed commands are dropped

- **Context.** A minigame module schedules its "leave" function twice when the last fighter dies: once from the death script (2.0 s) and once from the module heartbeat (1.0 s). The first to fire leaves; under decision 3 the second stayed in the kept module and, when the player next arrived, fired about 0.5 s after arrival and ended the minigame before the player could shoot. The content works in the original, which suggests the original does not carry that work over. No rule was known for it at the time.
- **Decision (provisional).** `swap_in` drops every `Job::Continuation` (`DelayCommand` and `AssignCommand` work) from the queue of the world it keeps, and counts them in `TransitionStats::continuations_dropped` (left out of a save while zero). Hooks, heartbeats and the module's other timed jobs (fades, destroys, landing grenades and shots) stay and resume shifted by the time away, as before. Creature action queues (including `ActionDoCommand`) are unchanged. A same-module `StartNewModule` keeps no copy and drops nothing.
- **Older saves.** Not repaired: a module left before this change keeps any continuation it held, and it still runs on return.
- **Generic.** Nothing names a module, script or object.
- **Tests.** `transitions::going_back_restores_the_module_left` now pins that the delayed command never runs and the count is 1.


## Amendment 13 (2026-12-08): `modulesave.2da` decides what is kept; kept work holds its deadline

Supersedes amendment 12 and the "resumes with the delay it had left" part of decision 3.

- **Evidence** (a behaviour description, medium confidence, unverified). A module the player leaves is saved with its event queue only when its `modulesave.2da` row has `includeinsave` 1, or it has no row. Minigame, racing and cutscene modules have 0: they are never kept, and their pending work ends when they are left. Entering a module whose row names a `deletesavegrouponenter` group deletes the kept modules of that `savegroup`. Kept event-queue entries keep their deadlines on the game clock, which runs while the player is away: work that fell due meanwhile runs on the first pass back. Module and area heartbeats restart a full cycle on every load or return. Creature action queues are kept with a kept module. A same-module `StartNewModule` takes the same path.
- **Decision.**
  1. The table is read with the module (`module_saves.rs`, like the planet table: content, never saved). Without it every module is kept and nothing is dropped on entry, as before.
  2. `swap_in` keeps the world it leaves only when the table keeps its module; otherwise it is dropped (`TransitionStats::not_kept`). After every change, the kept modules the table never keeps (a save made before this amendment may hold some) and those of the save group the entered module names are dropped (`kept_dropped`). A target whose kept state may not be entered again is loaded fresh. A same-module request on a module that may not be reused reloads it fresh.
  3. On return, `resume_kept_queue` leaves the due tick of `Continuation`, `Hook`, `Destroy` and `DestroyItem` jobs as it was (the run's tick is the game clock), moves the module and area heartbeats to one period after now, and shifts every other job (creature heartbeats, fades, landing grenades and shots) by the time away, as before; the original's rule for those is unknown. A same-module request on a kept module restarts the module and area heartbeats the same way.
  4. Amendment 12's continuation drop is removed, with `continuations_dropped`.
- **Older saves.** Nothing is repaired: the rule itself skips a kept state the table never keeps, so a save that holds such a module loads it fresh on entry.
- **Generic.** Nothing names a module, script or object; the module names come from content.
- **Tests.** `transitions::going_back_restores_the_module_left` (the delay due while away runs on the first pass back), `a_module_never_kept_is_dropped_on_leaving_and_loaded_fresh`, `entering_a_module_drops_the_save_group_its_row_names`, `a_kept_modules_heartbeat_starts_a_fresh_cycle_on_return`; `module_saves::tests`.

## Amendment 14 (2026-12-09): creature heartbeats restart on return; timed effects keep their deadline

Narrows amendment 13 decision 3 (what it had left open).

- **Evidence** (a behaviour description, medium confidence; some timers remain unknown). A saved creature omits its last-heartbeat time and resets its heartbeat state on load, so a creature of a returned module starts a fresh heartbeat interval and misses are not replayed. Persisted timed effects keep their expiry on the advancing game clock: one whose deadline passed while the player was away ends on the first pass back, one still to run ends when it was due. A restored entry whose target no longer exists is discarded; this already holds: a continuation whose caller is gone is dropped when it falls due (`CallerGone`). Two event categories of the saved queue are not built; nothing here depends on them.
- **Decision.**
  1. On return to a kept module (and for a same-module request), the heartbeat of every creature or the player in its queue is moved to one period after now, the period its own stream gives (`heartbeat_period`), like the module and area heartbeats. No beat is replayed and the delay it had left is not kept. Heartbeats of other objects (doors, placeables, triggers) keep resuming with the delay left; no rule is known for them.
  2. `effects::carry_over` shifts a world's effect expiries by the time away only when the world was loaded fresh (it has no time away to count). A kept module's effects are not shifted: their `expires` tick is on the run's clock, so the existing expiry pass ends the ones that have run out on the first pass back. The player's effects travel as before.
  3. Unchanged, the original's rule unknown: an `ActionWait` in progress, fades, landing grenades and shots, and the engine's other timers still resume with the delay they had left.
- **Saves.** None: effect expiry is already an absolute tick, a queue key is not saved differently, and nothing is added. No protocol change.
- **Generic.** Nothing names a module, script, creature or effect.
- **Tests.** `transitions::a_kept_modules_creature_heartbeat_starts_a_fresh_cycle_on_return`, `effects_transitions::an_effect_that_ran_out_while_away_ends_on_return`, `effects_transitions::the_players_effects_travel_and_the_module_left_keeps_its_own_on_the_run_clock` (changed: the module left no longer freezes its effects).

## Amendment 15 (2026-12-12): nobody arrives beyond the exit they stand before

- **Status:** Accepted. Refines the members' arrival places (ADR-0027 decision 4, ADR-0015 amendment 17) with amendment 7 in mind. Both games. No protocol, save-schema or fingerprint change.
- **Finding.** An arrival waypoint stands close before the door back, and that door is often open. The formation places behind or beside the waypoint can lie beyond the door's line. When a companion leads, they arrive there; their first step crosses the open doorway, which leaves the module again (amendment 7). Two modules on one planet threw the party back and forth every few ticks.
- **Rule.** A formation place is no place when the line to it from the arrival point goes through the doorway of a door that leads to another module, open or closed.
- **Tests.** `party::nobody_arrives_beyond_the_open_exit_they_stand_before_adr23`.

## Amendment 16 (2026-12-14): a door or trigger link to a missing waypoint arrives at the entry point

- **Status:** Accepted. Replaces the refusal that decision 5 and amendment 4 kept for doors and triggers. Both games. No protocol, save-schema or fingerprint change; `WaypointNotFound` stays in the protocol and is no longer sent.
- **Finding.** A door link that the story needs names a waypoint the target module does not have. The engine refused it, so a player could not go on. A scan of every door and trigger link finds 4 such links of 127 in KotOR II (with TSLRCM) and none of 150 in KotOR I.
- **Rule.** A waypoint the target module does not have is the module's entry point, whatever asked for the change. reone and KotOR.js do the same for every source. That the original does so is inferred from its content being playable.
- **Broken links stay findable.** The arrival is counted (`arrived_at_entry`) and the event carries the empty waypoint.
- **Tests.** `a_door_to_a_missing_waypoint_arrives_at_the_entry_point_adr23_a16` in `crates/cotoroid-core/tests/transitions.rs`, in place of `a_door_to_a_missing_waypoint_is_still_refused_tf62`.

## Amendment 17 (2026-12-14): an object a script made is an arrival point

- **Status:** Accepted. Both games. No protocol, save-schema or fingerprint change.
- **Finding.** Before a scripted scene, a trigger makes a waypoint where the main character stands. The scene's exit leads back to that waypoint, inside the same trigger, whose script then hands control back to the main character. The arrival looked only at the objects the module was loaded with, so the party came back at the module's entry point, far from the trigger, with one party member alone and no way on.
- **Rule.** The lookup of an arrival point covers every object of a kept module: those of its area file first, then those made at run time, in handle order; waypoints before other objects, as before.
- **Tests.** `a_waypoint_a_script_made_is_an_arrival_point_when_the_module_is_kept_adr23_a17` in `crates/cotoroid-core/tests/transitions.rs`.

## Amendment 18 (2026-12-18): an `ActionWait` in progress ends at its original deadline

Replaces the `ActionWait` part of amendment 14 decision 3 ("an `ActionWait` in progress ... still resumes with the delay it had left").

- **Evidence** (a behaviour description, medium confidence; observed in part live on KotOR I). A creature's in-progress `ActionWait(10.0)` with queued work behind it completed after return at a point consistent with its absolute scheduled deadline, and inconsistent with a wait whose remaining duration was frozen while away. Object action queues, waits included, are saved on leaving a kept module and restored on return. No exact away time is claimed. The same description gives KotOR II no wait rule of its own (it says queued waits are serialised and restored); the shared rule is applied there and is unchecked for KotOR II.
- **Decision.** On return to a kept module (and for a same-module request), every `Action::Wait` in an object's action queue loses the ticks the module spent away (`resume_kept_queue`, saturating at 0). A wait whose deadline passed while the party was away is over on the first update back; otherwise it ends when it was due, the way timed effects do (amendment 14 decision 2).
- **Unchanged.** Fades, landing grenades and shots, and the engine's other timers keep the rule of amendment 14 decision 3 (they resume with the delay they had left). Only waits change.
- **Saves.** None: the wait keeps its tick count; the shortening happens on return. No protocol change.
- **Generic.** Nothing names a module, script or object.
- **Tests.** `a_wait_in_progress_ends_at_its_original_deadline_after_a_return_adr23_a18`, `a_wait_that_fell_due_while_away_is_over_at_the_first_update_back_adr23_a18` in `crates/cotoroid-core/tests/transitions.rs`.

## Amendment 19 (2026-12-18): work due at the tick of a change runs before the module is left

Adds to decision 4 (the transition phase). "The first request of a tick wins" is unchanged.

- **Evidence** (a behaviour description of KotOR I, medium confidence, unverified live). `StartNewModule` only records the request and returns to its script. The game delivers the event-queue work due on an update before it looks at the request: a zero-delay `AssignCommand` or `DelayCommand(0.0)` due on that update runs before the module is torn down, and work due later stays in the queue the module keeps. KotOR II was not described; the shared rule applies to it.
- **Decision.** When a request is pending, the transition phase first runs the script work already due at the tick (`script_phase` again, the tick's instruction budget as ever), then takes the request. That is work queued after the tick's script phase with no delay: by a conversation's scripts, a presentation or minigame phase, a combat reaction. The request is still pending during that pass, so a request made by such work is a later one and is counted. Work due later is left in the queue the kept module keeps (amendment 13). A refused request has still run the pass.
- **Saves.** None. No protocol change.
- **Generic.** Nothing names a module, script or object.
- **Tests.** `work_due_at_the_tick_of_a_module_change_runs_before_the_module_is_left` in `crates/cotoroid-core/tests/transitions.rs`.
