<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0027: The party

- **Title:** The party table and its membership routines, the leader and the `SetLeader` command, solo mode, the follow default, members through module transitions, the party of an original save, and the protocol v9 additions they need
- **Status:** Accepted (2026-10-23; the provisional choices are marked provisional below). Implemented in `crates/cotoroid-core/src/party/`. Amended (amendment 1): the party selection screen and spawning from a template; (amendment 2): a member joins the player's faction. Amended 2026-10-26 by ADR-0025 Amendment 3: a member's **items** keep their handles through a module change; its entity handle is still new. Amended (amendment 4): companions gain experience with the player and level on their own. Amended (amendment 5): the slots of a save start are named after the template a loaded script adds for them. Amended (amendment 6, decision of 2026-10-29): companions are told of a fight the party enters. Amended (amendment 7): a fight that began during a scene reaches the companions when the scene ends.
- **Date:** 2026-10-23
- **Amends:** ADR-0014 decision 2 (`ControlState` gains the join-ordered roster operations; the `CommandClass` list gains `Party`, with no lock scoped to it) and decision 6 (the party now travels with the leader), ADR-0023 decision 3 (the party-of-one carry rule becomes the member carry of decision 5 below; decision 8's rule that members are not moved no longer holds), ADR-0021 (the categories `party.members`, `party.available_npcs`, `party.controlled_npc`, `party.ai_follow_state` and, for the members built, `savegame.companions` are applied; decision 6 below). Protocol additions are marked **v9**, part of the v9 bump.
- **Builds on:** ADR-0006 (determinism), ADR-0010 (handles), ADR-0012 (the tick), ADR-0013 (commands, the paused table), ADR-0014 (control authority), ADR-0015 (movement), ADR-0019 (the one sheet type), ADR-0021 (saves), ADR-0022 (combat), ADR-0023 (transitions), ADR-0024 (perception).
- **Spec:** `specs/party.md` (the reference survey, the routine answers).

## Context

Until now the party was the player alone: `ControlState` held a roster and a leader (ADR-0014) but nothing could add to it, `IsObjectPartyMember` answered "is it the player" and `GetPartyMemberByIndex` returned the player for index 0 and nothing otherwise. The routines are among the most called in K1CP content (call sites, `ncs frequency`): `GetPartyMemberByIndex` 5,414, `IsObjectPartyMember` 4,503, `GetNPCAIStyle` 2,220, `IsNPCPartyMember` 341, `SetPartyLeader` 329, `GetSoloMode` 238, `ActionFollowLeader` 226, `AddAvailableNPCByTemplate` 147, `GetPartyMemberCount` 101, `RemovePartyMember` 89, `AddPartyMember` 57, `SpawnAvailableNPC` 48, `ShowPartySelectionGUI` 61, `RemoveAvailableNPC` 16, `SetNPCSelectability` 15, `SetSoloMode` 11, `AddAvailableNPCByObject` 8, `GetNPCSelectability` 4, `SetAvailableNPCId` 2. In the opening modules of the game (both profiles) the scripts call `AddAvailableNPCByTemplate` once, `RemoveAvailableNPC` 5 times, `SetPartyLeader` 23, `RemovePartyMember` 7 and `ActionFollowLeader` 4; none calls `AddPartyMember`, and a content start at the first module never adds a member in 9,000 or 20,000 ticks.

An original save keeps the party in `PARTYTABLE.res` (`PT_MEMBERS`, `PT_AVAIL_NPCS`, `PT_CONTROLLED_NP`, `PT_SOLOMODE`, `PT_AISTATE`, `PT_FOLLOWSTATE`; `specs/saves.md` section 4) and each recruited companion's creature as `AVAILNPCn.utc` in `SAVEGAME.sav`. Observed in an original save from the opening of the game (counts and field names only): the member is **not** in the saved GIT's creature list; his `AVAILNPC0.utc` is a full creature struct with its own position, hit points and ~110 fields, like a saved GIT creature.

References (see the spec): reone and KotorJS keep a party manager with a leader and up to three active members; their follow distances differ (reone 5.0, KotOR.js 5 with a 1.5 offset, xoreos 1.0), and xoreos runs the generic AI script on party members every round.

## Decision

1. **The party table.** Active members are the control state's roster (`ControlState::party`, ADR-0014): the player first, then the others in **join order**. `PartyState` (`World::party`, serde, `crates/cotoroid-core/src/party/`) adds the table of available NPCs: `slots: BTreeMap<i32, NpcSlot>` keyed by NPC id (`template`, `selectable`, `entity`) and the party AI numbers of a save.
   - **At most three active members, the player included** (`MAX_PARTY`); a fourth `AddPartyMember` returns `FALSE` (`PartyRefusal::Full`). Other refusals: a bad NPC id, a non-creature, already a member, the NPC id taken by another member, a dead creature. A refusal changes nothing and is counted.
   - **An NPC id is a slot number** `0..=31` (`MAX_NPC_ID`; the original's table has nine). Nothing in the engine names a companion.
   - `AddPartyMember(nNPC, oCreature)` makes the slot when the table lacks it (template from the creature) and points it at the creature. `RemovePartyMember(nNPC)` takes the member out of the roster; **the creature stays in the world** and the slot stays available. `AddAvailableNPCByTemplate` makes a slot with a template and no creature; `AddAvailableNPCByObject` one with a creature; `RemoveAvailableNPC` removes the slot (an active member leaves first); `IsAvailableCreature`, `IsNPCPartyMember`, `SetNPCSelectability`, `GetNPCSelectability`, `SetAvailableNPCId` read and write the slot.
   - `IsObjectPartyMember` is true for the player and the active members; `GetPartyMemberCount` counts them; `GetPartyMemberByIndex(0)` is the **leader** and the rest follow in join order.
   - Counted and not built: `SpawnAvailableNPC` answers `OBJECT_INVALID` because the core cannot make a creature from a template; `ShowPartySelectionGUI` does nothing and its exit script is not run; `ActionFollowLeader` completes at once because following is the default of an idle member; `AddToParty` and `RemoveFromParty` (NWN multi-player parties) stay fallbacks. The party AI routines (`GetPartyAIStyle`, `SetPartyAIStyle`, `GetNPCAIStyle`, `SetNPCAIStyle`) belong to the AI routines (`script/ai_routines.rs`), not to this ADR; the party table only keeps the two saved numbers.
2. **The leader.** `SetLeader { actor }` (**v9**, command class `Party`) is the character switch. Validation follows ADR-0014 decision 3: the actor exists (`UnknownEntity`), is in the party (`NotInParty`), is alive (`ActorDead`), and the context and locks allow the class (`WrongContext` in a conversation). Naming the current leader is accepted and does nothing. It is **admissible while paused** (the paused table of ADR-0013 gains the row) and **no lock blocks it** (`CommandClass::Party` is in no lock's scope; whether `NoClicksFor` should block it is not decided). A switch ends the old leader's steer (`SteerStopped { LeaderChanged }`, ADR-0015), stops the new leader's follow path and emits `LeaderChanged { from, to, cause }` (**v9**; `cause` is `Command`, `Script` or `Succession`). `SetPartyLeader(nNPC)` does the same with cause `Script` (`NPC_PLAYER` -1 is the player) and returns whether the NPC is an active, living member. When the leader dies, the first living member in join order takes over (`Succession`); when the leader leaves the party or is destroyed, the roster's first member does.
   - **The camera follows the leader in the frontend only.** Godot keeps its orbit camera on the leader's entity and steers it with the held keys; nothing about the camera enters the core.
3. **Solo mode.** `SetSoloMode(TRUE)` stops the non-leader members following (they stand where they are); `GetSoloMode` reads it; `SoloModeChanged` (**v9**) reports a change. It is part of `ControlState` and travels through transitions and saves.
4. **Follow** (`party/follow.rs`; a **party phase** after the action phase and before movement; a no-op for a party of one). A non-leader member follows the leader while it has **no queued action**, is alive and commandable, solo mode is off and no conversation is in progress. Its own scripts (heartbeat, perception, combat rounds) decide everything else, so a member in a fight (an attack or interaction in its queue) is simply not following until the queue is empty again.
   - It sets out when farther than 3.5 m from the leader and walks a path to its **formation point** (2.5 m behind the leader, 1.2 m to the left for the first member and to the right for the second); when that point is off the walkable mesh or unreachable it walks to the leader's own position; when that fails too it stays and the attempt is counted. A following member replans every 30 ticks (staggered by 11 ticks per member), and stops as soon as it is within 2 m of the leader. The path is planned by the core's walkmesh pathfinder, so members go round walls. The follow path has its own cause (`MoveCause::Follow`), plans no `PathPlanned` event and reports no `TargetReached`. A script's move, a tool `MoveIntent` or a queued action replaces it.
   - All numbers are **provisional** and are named constants; none is evidence about the original.
5. **Transitions** (`party/carry.rs`, one call in `carry_from`, one in the transition phase). The party travels with the leader.
   - Each non-player member is **taken out** of the module being left (entity, script state without its action queue, perception ranges, animation table, view descriptor, items; combat memory and perception sets are dropped, they name creatures of the old module) and **put into** the module entered with a new handle, next to the player. The left module is kept without them, so going back finds exactly one copy.
   - The table, solo mode, the leader (a member stays the leader) and the join order travel. Members arrive at the formation points behind the player, snapped to the walkmesh; a point off the mesh or too near another falls back to the first clear point on rings around the player. The player stands at the arrival point as before (ADR-0023 decision 5). No event is emitted for the arrival: `ModuleChanged` and the new snapshot, `ControlView` and `ModuleView` carry the new handles and descriptors.
   - The module entered loads only the scripts its own objects name, so the programs of the module left that it lacks are **merged into its engine** (shared `Arc`s; counted as `programs_carried`) and a member hook whose script is still missing is dropped and counted. The same module again (`StartNewModule` naming the module the world is in) gathers the members around the player.
6. **Saves** (`party/saved.rs`, two calls in the save start). Before the module load, each `PT_MEMBERS` entry whose `AVAILNPCn` creature was read is appended to the overlay GIT's creature list (an empty template field, as for every saved object), unless the GIT already holds a creature with the same tag (that one is the member). After the load: the available slots are put in the table, the members join under their NPC ids, `PT_CONTROLLED_NP` (else a member flagged leader) sets the leader, `PT_SOLOMODE` solo mode, `PT_AISTATE` and `PT_FOLLOWSTATE` are kept; a member whose struct has no position stands next to the player (so does every member when the save has no state for the module; ADR-0021 amendment of 2026-12-27). A member that cannot be built is counted (`party.members`), never faked. The member keeps its saved position, hit points and sheet; its items are not applied until the saved-inventory loader, and `savegame.companions` counts the companions that are not members.
7. **Protocol v9** (additive): `CoreCommand::SetLeader { actor }`, `CommandClass::Party`, `CoreEvent::LeaderChanged { tick, from, to, cause }`, `LeaderCause { Command, Script, Succession }`, `CoreEvent::PartyMemberJoined { tick, member, npc }`, `CoreEvent::PartyMemberLeft { tick, member, npc, reason }`, `PartyLeaveReason { Removed, Destroyed }`, `CoreEvent::SoloModeChanged { tick, solo }`, `Query::Party` and `QueryResult::Party(PartyView)` with `AvailableNpcView`. The roster, the leader and solo mode were already in every snapshot's `ControlView`. `PROTOCOL_VERSION` is 9 in this branch.
8. **Godot.** `Tab` sends `SetLeader` for the next member in join order (`Stepper::cycle_leader`); the held keys steer the leader, the camera, the path overlay and the debug click follow it; the HUD lists the party. `--set-leader=T:INDEX` of the headless smoke schedules the same command as `cotoroid-cli module run --set-leader TICK:#INDEX`, and the headless hash equals the CLI hash.
9. **Not in scope.** Making a creature from a template (`SpawnAvailableNPC`, a companion that is in no module), the party selection screen, level-up of members and their experience share, the party AI routines, member items from saves, a member's conversation in a module whose dialogue library lacks it, warping a member that is far from the leader or cannot reach it, formation changes in combat, `ActionForceMoveToObject`.

## Consequences

- `IsObjectPartyMember` and `GetPartyMemberByIndex`, the two most called party routines, now answer for real members; scripts that branch on them behave as the content intends once members exist. The earlier hashes of the opening module change anyway with the protocol bump.
- A party of one costs nothing: the party phase returns at once and no event is added, so runs without members differ from the v8 runs only by the protocol version in the hashed snapshot.
- Members move between worlds as data, not as handles: a frontend rebuilds on `ModuleChanged` (the Godot frontend does it) and finds the members in the new snapshot.
- Merging programs makes a few names resolvable that the new module would have found missing; it happens only when members travel.

## Alternatives considered

- **Keep members as entities of every module** (a shared entity space). Rejected: handles are per module world (ADR-0010) and the kept module must be whole.
- **Respawn members from templates in the module entered.** Rejected: the core has no creature-from-template path and the member's state (hit points, locals, equipment) would be lost; carrying the state is what the original's party table does in effect.
- **A new lock scope that blocks `SetLeader` during `NoClicksFor`.** Not decided: the class exists, the scope is one table row.
- **`RemovePartyMember` destroys the creature.** Rejected for now: a scripted removal in the middle of a scene should not delete an object other scripts still hold; the original's behaviour is not known.
- **Follow as a queued `ActionFollowLeader` per member.** Rejected: members would need the action re-queued after every `ClearAllActions`; the original's scripts call it constantly (226 sites), which the default already covers.

## Amendment 1 (2026-10-23): the party selection screen and spawning from a template

- **Status:** Accepted (2026-10-23; the provisional choices are marked provisional). Implemented with the party selection screen.
- **Amends:** decision 1 (`SpawnAvailableNPC` and `ShowPartySelectionGUI` were counted and not built; they are built), decision 9 (the party selection screen and making a creature from a template leave the "not in scope" list), ADR-0016 (one screen kind in the UI state), ADR-0013 decision 6 (two rows of the paused-command table) and ADR-0012 (a script source for the exit script). Protocol additions are marked **v11**, part of the v11 bump.
- **Spec:** `specs/party.md` section 8.

### Context

The opening of the first module stops after a scripted conversation. Its node script makes slot 0 available (`AddAvailableNPCByTemplate`), fades to black and calls `ShowPartySelectionGUI("<exit script>", 0, -1)`; the screen is what makes the companion, joins them to the party and lets the exit script fade the world back in and place them. The room door's script then compares `GetPartyMemberByIndex(0)` with that companion, so the door cannot open until they are in the party and lead. Both reference engines open a screen and run the exit script when it closes (`reone` `gui/partyselect.cpp`, KotOR.js `MenuPartySelection.ts`). The K1 signature has no allow-cancel argument; K2's fourth parameter is not built.

### Decision

1. **The screen.** `ShowPartySelectionGUI(sExitScript, nForceNPC1, nForceNPC2)` asks for a modal screen. A negative force argument means none; duplicates collapse; a forced NPC the party table lacks is dropped when the screen opens (counted), so a screen nobody can confirm never opens. The request is stored in `PartyState::screen`. A later call while a request waits replaces it; a call while a screen is open is counted and changes nothing.
   - **Opening.** In the first party phase in which the play context is the world. The node script that calls the routine runs inside a conversation, so the screen waits until the conversation ends. A conversation that is requested in the same tick as the opening but would start later in it is refused as busy: a conversation cannot start while a screen is open.
   - **The UI state** (ADR-0016): `PlayContext::PartySelection` in every snapshot's `ControlView`; `CoreEvent::PartySelectionOpened { exit_script, forced }`; `Query::PartySelection` gives the slots (`PartySelectionView`: for each slot of the table the NPC id, its template, whether it is selectable, forced and chosen, and the creature that stands for it). The leader's steer ends (`SteerStopReason::PartyScreen`). Non-leader members stop following, as in a conversation.
2. **What the world does while it is open.** **The core does not freeze it**. `step` stays the only unit of progress, which headless runs and the bot need, and the tactical pause is already a frontend convention (ADR-0013 decision 6): a frontend that shows the screen to a person drives the core with `World::apply` while it is open, so no time passes, and `ChooseParty` and `CancelPartySelection` are admissible while paused. A driver that has its answer ready (the CLI, the bot) answers in a step; the screen is open for the ticks between.
   - **Input.** The context table gains a row (`control::context_permits`): only commands with no class pass (`ChooseParty`, `CancelPartySelection`, `Wait`, `LevelUp`). Movement, interaction, dialogue and `SetLeader` get `WrongContext`. The control state keeps the screen context until the screen closes, whatever else asks for the world context.
3. **The choice.** `CoreCommand::ChooseParty { members }` (**v11**): `members` are NPC ids (table slots), in the order they join. Acceptance needs, in this order: every id is a slot of the table (`UnknownNpc`); selectable, unless forced (`NotSelectable`); named once (`Duplicate`); at most two ids, the player making the third (`TooMany`); every forced NPC among them (`ForcedMissing`). A refusal is `RejectReason::CannotChooseParty(PartyChoiceRefusal)` and leaves the screen open and the world unchanged; `RejectReason::NoPartySelection` answers a command when no screen is open. The forced NPCs are therefore always in; the others come from the available, selectable slots.
4. **On confirm** (applied at once, in the command phase, like `LevelUp`):
   1. the active members the list does not name leave the party and are **destroyed** (the original sends them back to the ship), reported as `PartyMemberLeft`;
   2. the NPCs of the list join in the list's order. A member that is in the party stays where it stands, as it is. An NPC whose creature stands in the module (it left the party with `RemovePartyMember`) joins as it is. An NPC with no creature is **made from its template's spawn kit** (decision 5) at the formation point behind the leader, snapped to the walkmesh, facing the leader's way (the reference engines place new members near the leader), with `CoreEvent::NpcSpawned { entity, npc, position, facing, descriptor }` before its `PartyMemberJoined`. Its `OnSpawn` hook runs on the next tick and its heartbeat starts one period later;
   3. the screen closes: `CoreEvent::PartySelectionClosed { reason: Confirmed }`, and the context returns to the world;
   4. **the exit script runs** in the same tick's party phase, so after the members exist, with the **module** as `OBJECT_SELF` (both reference engines run it with no object, which a core script run cannot express). It is reported as a `ScriptRan` with `ScriptSource::PartySelection`. A call with no script name runs nothing; a script that is not loaded is counted.

   An NPC that cannot be made (no template, no kit) is skipped and counted. The screen still closes and the exit script still runs, so the content goes on.
5. **Spawn kits** (`party/spawn.rs`, built by `module/party_kits.rs`). The world holds no resource stack, so the creature of a template is built at **module load**, for every template that a loaded script names by a **string constant** at an `AddAvailableNPCByTemplate` call site (the scan `CreateItemOnObject` templates get). A kit is the creature as the loader builds a GIT creature with no instance fields: entity, sheet, interaction data, perception ranges, known talents, name, items, script hooks and locals, animation table and view descriptor, plus the programs its hooks run. It is built in a scratch world, so the handles and item ids of the real world are unchanged. The exit scripts named by constants at `ShowPartySelectionGUI` sites are loaded into the engine too, with the scripts they hand off to through `ExecuteScript`. A template that no script names by a constant has no kit and cannot be made (`LoadReport::party_kit_sites_computed` counts the sites). The kits are content, read again at every load, and are not saved; they travel with the party table through a transition.
   - **`SpawnAvailableNPC(nNPC, lPosition)`** makes the creature of the slot from its kit at the location and points the slot at it; the creature does **not** join the party. A slot whose creature already stands in the module answers that creature. A slot with no template, no kit, or a call with no location answers `OBJECT_INVALID` (counted).
6. **Cancel.** `CoreCommand::CancelPartySelection` (**v11**) closes the screen with the party unchanged and runs the exit script (`reone` runs it on its back button, KotOR.js does not). It is refused while an NPC is forced (`ForcedCannotCancel`; KotOR.js hides the back button then). *Superseded in part by amendment 16: Cancel no longer runs the exit script.*
7. **The automatic policy** (headless runs and the bot): the **forced NPCs and nothing else**, in the order the call gave them (`World::auto_party_choice`), so a member who is not forced is left out. It is deterministic and draws no random number. The CLI's `--party-select auto` sends it in the tick after the screen opens; `--party-select TICK:SLOTS` sends one `ChooseParty` at a tick.
8. **Saved state.** `PartyState::screen` (the exit script, the forced NPCs and whether it is open) and the exit script waiting to run are serde and part of the saved state (`#[serde(default)]`); the kits are not. A restore sets the control state's screen flag from `screen.open` (the Cotoroid save format). **A module transition ends an open screen** without its exit script: the new module's world starts in the world context, and `ModuleChanged` tells the frontend.
9. **Protocol v11** (additive): `PlayContext::PartySelection`, `CoreCommand::{ChooseParty, CancelPartySelection}`, `RejectReason::{NoPartySelection, CannotChooseParty}`, `PartyChoiceRefusal`, `CoreEvent::{PartySelectionOpened, PartySelectionClosed, NpcSpawned}`, `PartySelectionEnd`, `Query::PartySelection`, `QueryResult::PartySelection`, `PartySelectionView`, `PartySlotView`, `ScriptSource::PartySelection`, `SteerStopReason::PartyScreen`. `PROTOCOL_VERSION` is 11 in this branch.
10. **CLI and Godot.** `module run ... --party-select auto|TICK:SLOTS`, printed as `party-select words:`. `--interact` and `--move` take a suffix `@#N` to act as another party member (the door of the first room opens only when the new companion leads). Godot: a panel (`party_panel.gd`) lists the slots with the forced ones checked and locked and a Confirm button, and a Cancel button only without forced NPCs; the windowed scene holds the clock with `apply` while it is open; the headless smoke takes `--party-select=T:SLOTS`, and its hash equals the CLI hash for the scripted form.
11. **Not in scope.** A conversation of the made member in a module whose dialogue library lacks it (the library is built at load from the objects' conversations); K2's allow-cancel argument; experience on joining; a template named only at run time (no kit); the party AI.

### Consequences

- The opening of the first module goes on: the companion is made and joins, the K1CP exit script fades the world back in, and the room door opens when the player switches to them.
- A run with no screen differs from the v10 runs only by the protocol version in the hashed snapshot.
- Loading a module reads one more creature template and its scripts per template a script names. The items of a kit creature are part of the module's item data.
- A carried member now keeps its known talents and name (the AI tables were not carried before).

### Alternatives considered

- **Freeze the world in the core while the screen is open.** Rejected: the bot and the headless runs need ticks to deliver the answer, and the frontend already owns the pause (ADR-0013).
- **Build the creature at run time from a resource handle held by the world.** Rejected: the world has no resource stack by design (ADR-0007, ADR-0010), and a second path for creatures would duplicate the loader. Kits reuse the loader's readers at load. (A general `CreateObject` path may be added; the kit builder is then the one place to switch.)
- **Recreate every chosen member from its template, as `reone` does.** Rejected: a member that stays would lose its hit points, locals and equipment; the screen keeps members and makes only the missing ones.
- **Leave the members that are not picked standing in the world** (as `RemovePartyMember` does). Rejected for the screen: the original's screen sends them away; a script that wants one to stay calls `RemovePartyMember` first.

## Amendment 2 (2026-10-25): a member joins the player's faction

- **Status:** Accepted (2026-10-25). Some parts are provisional. No contract changes: no protocol bump, no save-schema change, no converter or cache change.
- **Amends:** decision 1 (`AddPartyMember` and everything that joins a creature to the roster now also sets its faction), and links to ADR-0024 (the reputation matrix is unchanged; only a sheet field is written) and ADR-0022 amendment 1 (the content's party AI finally gets enemies).
- **Spec:** `specs/party.md` section 9.

### Context

The companions' templates are in the neutral standard faction (faction 5; the templates of the first two companions). In the reputation table that faction is neutral towards every hostile faction and the hostile ones towards it, so after joining, a member counted nobody as an enemy and nobody counted it as one. The content's party AI (the master AI script's party branch asks `GetNearestCreature(CREATURE_TYPE_REPUTATION, REPUTATION_TYPE_ENEMY, OBJECT_SELF, 1, CREATURE_TYPE_PERCEPTION, PERCEPTION_SEEN)` and attacks what it finds, and the companion hook scripts hand off to it) therefore never had a target: the player did all the fighting. Nothing in the content changes a faction at joining: the joining scripts call `AddAvailableNPCByObject` and `AddPartyMember` only. The reference engines do not settle the rule: reone writes Friendly_1 into each member at the party screen (and into the player at character generation), KotOR.js changes nothing.

The original's saves do. `SAVEGAME.sav` holds the creature of each available NPC as `AVAILNPCn.utc` and `PARTYTABLE.res` lists the active members. Across original saves that hold such files (counts only), the `FactionID` of the creature of an NPC that is in the party is 0, the player's faction, in 280 of 306 entries (the other 26 are one NPC in late saves); the member entries of vanilla saves are all 0. An NPC that was available and never joined shows its own template faction. NPCs outside the party show 0 in 1,206 of 1,301 entries: they keep the faction after leaving.

### Decision

1. **Joining sets the faction.** When a creature joins the roster (`World::party_add_member`: the routine `AddPartyMember`, the party selection screen, the member of a saved party) its sheet faction is set to the **faction of the player's entity**. The player is never changed; a creature that already has that faction is untouched. Nothing is named: the faction number is read from the player's sheet.
2. **Newly hostile pairs are re-announced.** The write is wrapped in the pair comparison of ADR-0024 amendment 2 (`hostile_seen_pairs` before, `renotice_new_hostiles` after): observers that already see a creature this makes hostile (the member of a hostile creature in view, and a hostile creature of the member) get a `Seen` event for that pair and an `OnPerception` run at the tick of the join. Without it a member who joins while hostile creatures are already in view would stand there, because perception reports only changes of sight.
3. **Leaving does not reset it.** `RemovePartyMember`, the party screen's drop and a destroyed member leave the sheet faction as it is. The creature of an available NPC that has not joined keeps its template faction; `AddAvailableNPCBy*` and `SpawnAvailableNPC` write no faction.
4. **Consequences that follow from the matrix, not from new rules.** Hostile creatures hold a member hostile (the same rows that make them hostile to the player), so members are attacked and may die; the neutral and friendly creatures stay neutral or friendly to the member. The member's own AI, hooks and targets are the content's.
5. **No new state.** The faction is the sheet field that is already saved and hashed. No counter was added to the party statistics (they are part of the serialised world).

### Consequences

- Every run with a party member differs from before: members fight. Fixed tick words of a run may now name creatures that are already dead; the command is refused as `cannot_attack:dead`, which the runs print.
- A member can be the target of hostile creatures and die. Members of the opening module carry the minimum-hit-points flag from their template, so the opening is unaffected; later modules will show the cost of an unprotected companion.
- The hostile creatures' `OnPerception` runs now also fire for members; hostile AI scripts choose between the player and the members by distance as the content decides.

### Alternatives considered

- **Treat party membership as friendliness inside `hostility`.** Rejected: `GetStandardFaction`, `GetIsEnemy` and the reputation reads would then disagree with each other, and the saves show that the faction itself is the player's.
- **Set Friendly_1 (reone).** Rejected: the saves show the player's own faction, which differs from Friendly_1 in the matrix (the player row is friendly towards more factions).
- **Restore the template faction when a member leaves.** Rejected for now: the saves show members outside the party still at the player's faction.
- **Change the AI or the targets in the core.** Rejected: the AI is content; the fault was the faction.

## Amendment 3 (2026-10-26): what a member brings across a module change

- **Status:** Accepted (2026-10-26). Some parts are provisional. No contract changes: no protocol bump, no save-schema change (the carry record is not saved), no converter, cache or fingerprint change.
- **Amends:** decision 4 (members are taken out of the module being left and put into the module entered), which carried the entity, its script data, perception, animations, view, items, talents and name parts but nothing of the AI state the member's own scripts had set, and dropped the member's queued jobs.
- **Spec:** `specs/party.md` section 10.

### Context

In a scripted combat scene the companion queues nothing. Tracing the hook scripts showed two things. First, a party screen makes him from the spawn kit (ADR-0027 amendment 1) in the tick the module changes in; his `OnSpawn` was queued for the next tick in the module being left and was dropped with that module's queue, so in the module entered his spawn script never ran: he never called `SetListening` or `SetListenPattern`, and no shout (`SpeakString`) ever reached him. Second, a member whose spawn script had run lost its listen patterns, its `NPC_AISTYLE_*` and its last feat attack on every module change, because the AI tables are keyed by the old handle. Neither is the reason he is idle in the scene (the content's party AI does not engage on a shout from a non-member), but both make the content's own party AI behave differently from the module it was written for.

### Decision

1. **A pending `OnSpawn` travels.** When a member is taken out, the carry record notes whether a `Spawn` hook job of that member is still queued. If so, the module entered queues the hook for the next tick (programs already merged; a hook whose program is missing is dropped as before). A member whose spawn script has run is not spawned again.
2. **The AI state travels.** The member's listening flag and patterns, its `NPC_AISTYLE_*` and the feat of its last feat attack are carried to the new handle and removed from the old one. The known talents and the name parts already travelled.
3. **Nothing else.** `PARTY_AISTYLE_*` is a world value and is not touched. The carry record gets four private fields; it is not part of any saved structure.

### Consequences

- Runs that cross a module change with a member that had been made in that tick differ (the companion's spawn script runs at the first tick in the module entered); no module change, death or quest tick moved. Runs whose members were made long before the changes are unchanged.
- Members that crossed a change with listen patterns now keep them.

### Alternatives considered

- **Run `OnSpawn` of every carried member in the module entered.** Rejected: a creature's spawn script runs once in its life; running it again would reset the locals and flags the content set since.
- **Keep the AI tables keyed by a stable id instead of the handle.** Rejected for now: handles are new on purpose (decision 4) and the tables are small; carrying by value is local to the carry record.
- **Make the party screen wait one tick before the exit script.** Rejected: the exit script's own module change is the content's.

## Amendment 4 (2026-10-28): companions gain experience with the player and level by the player's level-up policy

- **Status:** Accepted (2026-10-28). Some parts are provisional. **No contract changes:** no protocol bump (the existing `ExperienceChanged` and `LevelGained` events carry the new facts), no save-schema change, no change of the content fingerprint (`cotoroid-content-v8`): nothing is added to the saved world; a member's experience, level, hit points and picks are sheet fields that were already saved.
- **Amends:** decision 11 ("experience on joining" was out of scope), ADR-0026 amendment 1 decision 6 (who levels: a member's pending levels follow the same policy as the player's, with recommended picks under the automatic policy) and decision 5 (the automatic policy keeps its table-order picks for the player; members use the recommended picks of decision 4 below), and `GivePlotXP` (ADR-0012 amendment 5: the player gets the experience and the members their share).
- **Spec:** `specs/party.md` section 11.

### Context

In Cotoroid a companion stayed at its template for ever, and early companions fell to single hits while the player had test-only levels: a member made from a `p_*` template has 21 to 78 hit points at the template's level (3 to 6 across the companions of the game), gained no experience (`GiveXPToCreature` only touches the creature it names, `GivePlotXP` gave every member 100 %) and was never levelled (the automatic policy of a run that asked for it levels the party in principle, but a member never had the experience).

**What the original does.** The content cannot say: K1CP calls no routine that sets a companion's level (`GiveXPToCreature` has 393 call sites, `AddAvailableNPCByTemplate` 147 in 44 scripts, all naming only a template). The reference engines do not model it: reone's `giveXP` adds to the creature it is called on, KotOR.js `PartyManager.GiveXP` adds to the player only; no public description gives it. The evidence is original saves with `AVAILNPCn.utc` creatures (counts and numbers only; consecutive saves of one long playthrough show each change):

1. **Experience while in the party.** Between consecutive saves in which a member is in the party, its experience rose by 80 % of the player's rise in 170 of 173 observations (`floor(0.8 x rise)`; every rise is a multiple of 5, so the rounding is not decided; of the three others one is 417 for 520 and one is 0 for 1,000 at a high level, which looks like a cap). A member in the party never has less than 80 % of the player's experience (306 of 306 entries); an available NPC out of the party does not follow (645 of 1,210 entries are below that line).
2. **On joining.** The first save in which a member is in the party shows its experience at exactly 80 % of the player's when that is the higher (in every member checked). A member whose template level is above that share is lifted to the table's threshold for its own level: one member (template level 4, experience 0 while available) is in the party above the experience of its own level and is level 4 at player level 3, below the player's level. Experience is never lowered: a member who left and rejoined comes back to 80 % of the player's experience from wherever it was.
3. **Its level follows its experience at once.** A member's level equals the level the experience table gives its experience in 309 of 310 entries; levels are taken as the experience arrives (a level-3 template joins with the experience of level 4 and is level 4 in the same save). A member's level is therefore mostly one or two below the player's (player minus member: 1 in 134 entries, 2 in 96, 0 in 20; negative only at the start, from templates above the player).
4. **The picks.** Hit points are the full hit die for every level (a soldier at level 10 has 100 base hit points, a scoundrel at 9 has 54: ADR-0026 amendment 1's arithmetic). One feat a level: one companion has 13, 16 and 19 feats at levels 4, 7 and 10. The feats follow the `<code>_recom` column of `feat.2da` (the lowest rank the class may take whose prerequisites hold; picks with no rank come after them); the skill points follow the `<code>_reco` ranking of `skills.2da` (the best-ranked class skill got points in 49 of 52 level-ups that bought skills; cross-class skills appear at their double cost); all 21 powers the Jedi companions gained have a `light_recom` rank; ability points (levels 4, 8, 12, 16, 20) go to the member's highest ability in 7 of 8 lineages (the exception is one droid).

### Decision

1. **The party's share**. Experience *added* to the player (`GiveXPToCreature` on the player, `GivePlotXP`, `AwardStealthXP` on the player, the test-only forced experience) is added to every other party member at `PARTY_XP_SHARE_PERCENT` = 80 %, rounded down (`World::change_experience`, `effects/saves.rs`). Experience given to a member, and any `SetXP`, is not shared; a creature outside the party gets none. A member that would still be below 80 % of the player's total after its share (a checkpoint made before this amendment) is brought up to it. `GivePlotXP` now gives the player the experience once instead of giving every party member 100 %.
2. **On joining**. When a creature joins the roster (`AddPartyMember`, the party selection screen; not the members of a party read from an original save, which keep what the save holds), its experience is raised to the greatest of: its own, 80 % of the player's, and the table's threshold for the level it has (`World::sync_joining_experience`). **Experience only:** the levels that experience reaches are *pending*, as for the player (decision 3). The saves are consistent with the original taking them at once, but they are equally consistent with a player who levels promptly through the level-up screen, so there is no evidence for an immediate level and none is built. Nothing is lowered; a member who leaves keeps its experience and levels, and no state is added to know how long it has been out.
3. **A member's levels follow the player's level-up policy**. A member with a pending level is levelled **exactly as the player is** (ADR-0026 amendment 1): with no automatic policy it keeps the pending level, which the level-up screen takes (`Query::LevelUpOptions`, `CoreCommand::LevelUp` for that actor, the party check of the command, as the level-up screen does); under the automatic policy (`--level-up auto`, which the headless runs and the bot use) the member takes every pending level at the end of the tick with the recommended picks of decision 4, the player with the table-order picks. A dead member waits. The `LevelGained` event is `automatic: true` for the policy, `false` for a command. Creatures outside the party never level.
4. **Recommended picks** (`cotoroid_rules::recommended`): feats by the lowest `<code>_recom` the pick may take, then the first allowed feat with no rank in table order; skills a rank a pass in `<code>_reco` order over every trainable skill at class or cross-class cost (the original's exact spread is not reproduced, it varies from level to level); Force powers by `light_recom` for a creature whose `GoodEvil` is 50 or more, else `dark_recom`; ability points to the highest base ability, the first on a tie. The class is the sheet's default class (members have one). Everything else (hit points, Force points, saves, attack, granted feats, the point every fourth level) is ADR-0026 amendment 1's arithmetic, unchanged. The player's automatic policy keeps its table-order picks, so every run's player is unchanged.
5. **Determinism**. Integer arithmetic, party order, no random number, no clock; the share and the join are pure functions of the sheets and the experience table.

### Consequences

- Every run with a party member differs: members gain `ExperienceChanged` events, and under `--level-up auto` a member joining after the player has experience takes its levels at the end of the tick of the join (`LevelGained`); without the policy it has pending levels. Hashes move; outcomes are kept.
- The test-only `--force-xp` words give the party 80 % of their amount as well, so a forced player level is also a forced party level.
- A checkpoint made by an older build has members at their template: they are brought up to 80 % of the player's experience at the first experience the player gains afterwards (decision 1), and their levels follow by the policy as above.
- `Min1HP` and `NoPermDeath` flags are unchanged.

### Alternatives considered

- **Level members to the player's level** (a flat rule). Rejected: the saves show a member one or two levels below the player, derived from 80 % of the experience, and a template above the player's level at the start.
- **Level members by the engine whatever the policy** (the first version of this amendment). Rejected: in the original the player levels companions through the level-up screen, and the saves (level equals the level of the experience) are as consistent with prompt levelling by the player as with automatic levelling.
- **Copy the player's picks to the members.** Rejected: members are class-specific and the original follows the recommendation columns.
- **Share the experience through the party screen only.** Rejected: the saves show the increments in the party between any two saves, not only at the screen.
- **Read the share from a table.** Rejected: no table carries 80 %; it is a named constant in one place (`PARTY_XP_SHARE_PERCENT`), the same status as `ABILITY_POINT_INTERVAL` (ADR-0026 amendment 1).
- **Store a "joined at" tick per member.** Not needed: the saves show catch-up on rejoin, which `max` gives without state.
- **Bump the content fingerprint.** Not done: no saved state is added; the one stale case (an older checkpoint) is repaired by decision 1's floor.

## Amendment 5 (2026-10-28): the slots of a save start are named after the template a loaded script adds for them

- **Status:** Accepted (2026-10-28). One part is provisional. **No contract changes:** no protocol bump, no save-schema change (the new field is `serde(skip)`; the slot's `template` field already existed and was already saved), no change of the content fingerprint.
- **Amends:** decision 5 (the party table of an original save: the available slots were made available with no template) and amendment 1 (the party selection screen spawns the creature of a slot from the slot's template).
- **Spec:** `specs/party.md` section 12.

### Context

A start from an original save made after a companion was recruited (the party table has that companion as an available NPC, slot 7, not in the party) with `--party-select 100:7,2` (the party screen that the content's own exit script of a conversation opens) was accepted, left another member out and **spawned nobody**: `spawn_refused no_template 1`. The slots of a save start were made with `party_add_available(id, None, None)`, and `spawn_slot_creature` needs the slot's template. The save cannot say it: the saved companion creatures (`AVAILNPCn.utc`, 111 fields each) have a `Tag` and a `Conversation` but **no `TemplateResRef` field** (labels only were listed), and `PT_AVAIL_NPCS` holds two booleans per slot. The original engine does not need the name: it keeps the saved creature. So an NPC who was bought or recruited but is not in the party at the save could never be picked on a party screen after a save start: a door that opens only with that companion in the party could not be tried from the save, and any other unjoined companion had the same fate.

### Decision

1. **The scan that builds the spawn kits also records the slot of each site.** At a call of `AddAvailableNPCByTemplate` whose two arguments are constants (the arguments are pushed last to first: the NPC id is the integer constant right before the `ACTION`, the template the string constant two instructions before it), the pair `(id, template)` goes into `PartyState::slot_hints` (programs in name order, the first site wins an id; `serde(skip)`, rebuilt at every module load). Nothing names a template or an id of the game.
2. **A save start names its slots from the hints.** `apply_saved` makes each available slot with `slot_hints[id]` as its template, and names the slot of a joined member that has none the same way. A slot no loaded script adds stays without a template (the spawn is refused and counted as before: `no_template`, or `no_kit` when the template has no kit in this module); nothing is faked.
3. **Hashes do not move.** A template is not part of the determinism hash or of the snapshot; a save-start run has the same `ticks=` hash before and after.

### Consequences

- Tests (`crates/cotoroid-core/tests/party_save.rs`): `a_saved_slot_is_named_after_the_template_a_loaded_script_adds_for_it`, `a_site_whose_npc_id_is_not_a_constant_names_no_slot`, `an_npc_that_did_not_join_can_be_picked_at_the_party_screen_of_a_save_start`.
- From such a save `--party-select 100:7,2` now spawns that companion's template and joins it (`spawned 1, refused none`).
- Limits: the template is learned from scripts that are loaded in the module being started. A slot whose add site lives only in another module has no template in the module started; the party screen cannot make that companion there. What the original does with a companion who is available but not in the party after a load is not known.

### Alternatives considered

- **Build the kit from the saved companion creature itself** (what the original does). Rejected for now: the kit builder reads a template by resref and assembles hooks, items and talents from it; building one from a 111-field saved struct (with its saved position, hit points and equipment) is a larger change that also has to decide which of the saved values a respawned companion keeps. The hint costs nothing and covers the screens the content itself opens.
- **Guess the template from the tag or the NPC id** (`p_` plus a lower-cased tag). Rejected: a content-specific rule in engine code.
- **Bump the content fingerprint.** Not needed: no saved state is added.

## Amendment 6 (2026-10-29): companions are told of a fight the party enters (the engagement re-notice)

- **Status:** Accepted as a **decision of 2026-10-29**, provisional. Implemented in `perception/mod.rs` and `combat/mod.rs`. **No contract changes:** no protocol bump, no save-schema change, no content-fingerprint change (the hook is a job; the perception sets and the `last` record already existed and were already saved; the new counter is `serde(default)` and not hashed).
- **Amends:** decision 4 ("its own scripts decide everything else": they still decide, but the core now adds one perception event when the party enters a fight) and ADR-0024 (a third source of `Seen` events besides the pass and a faction change; ADR-0024 amendment 6 points here).
- **Spec:** `specs/party.md` section 13; `specs/perception.md` rule 3.2.7.

### Finding

Companions did not join fights; when any member is under attack the others should support. The content's companion AI engages from three entries only: its own attacked hook, a party member's shout, and its perception hook **when the leader has an attack target** (`GetAttackTarget(GetPartyMemberByIndex(0))`). The player-leader has no hooks (`script/install.rs`), so an attack on him shouts nothing; and the companion has usually seen the attacker long before, so the perception phase, which reports only **changes** of what is seen, fires nothing new for him. `GetAttackTarget(leader)` was already valid from the attacker's first round (the leader answers with his own target or his last attacker, ADR-0022 amendment 7), but no event of the companion's ever read it. The same holds when the leader attacks a creature the companion already sees. A companion attacked himself, or answering another companion's shout, already fought (the content's own paths; unchanged).

### Decision

1. **The engagement re-notice.** At the start of a combat round (`combat/mod.rs`, `start_round`, beside the target's `Attacked` hook) that opens a **new engagement** for the party, `World::renotice_engagement(engaged, foe)` (`perception/mod.rs`) tells every other member that is not the leader, in roster order, that it sees the foe: its `last` record becomes a `Seen` of the foe, the trace, the event counters and `hooks_queued` count it, and its `OnPerception` hook is queued **due now** (it runs in the script phase of the same tick). The content still chooses whether, whom and how to fight; the core only adds the event.
2. **What is new** (read before the round updates the combat records): the **attacker** was not already fighting this target: it was not in combat, or its last target was another creature. A round is a party engagement when that holds and the target is a party member (the leader included; the foe is the attacker), or the attacker is the leader (the foe is the target).
3. **Who is told.** A member other than the engaged one and other than the leader, that is alive, commandable, not attacking (no attack action at the front of its queue), already has the foe in its `seen` set, and holds the foe hostile (`hostility(member, foe)`). A creature the member does not see is left to the perception pass; a friendly or neutral attacker (a sparring partner, a scripted duel between friends) is never announced.
4. **When nothing happens.** A party of one; a play context other than `World` (a conversation or cutscene, a modal screen: the hold of the follow default); either fighter dead. `CutsceneAttack` starts no round, so a scripted cutscene blow never re-notices; nothing here reaches a creature that is not a party member, so a friendly duellist (ADR-0022 amendment 3) cannot be pulled by it. An attack that began during the hold is re-noticed when the context returns to `World` (amendment 7).
5. **No storms.** One call per new engagement, so a (member, foe) pair gets at most one re-notice for it; further rounds of the same attacker on the same target add none, nor does an attack action that the content clears and queues again on the same target every round (`ClearAllActions` then `ActionAttack`, the usual shape of its combat round), nor two attackers taking turns on one victim (the test is per attacker, not the victim's last attacker: a first version keyed on that gave many more re-notices). A member that has started attacking is not told again. An attacker that switches targets and back starts a new engagement each time.

### Determinism

Roster order, the perception sets (`BTreeSet`), the combat records and the play context only; no random number, no clock, no hash container. The re-notice is a pure function of the state at the round start, which is reached in the fixed order of the action phase.

### Hashes

Every run in which the leader attacks a creature, or a party member is attacked, while another member already sees the foe, differs from before: that member's `last` record, its perception counters and whatever its hook then does. Recorded runs and the bot's seeds move; their outcomes (modules, deaths, journal) are to be re-measured. Runs without a second party member are unchanged.

### Real-content check (a recorded run of the first module, 80,000 ticks)

- With the two calls a companion that saw a foe one tick before it started on the player attacks it at once, where before it attacked some 600 ticks later.
- **Side effect found (addressed by ADR-0022 amendment 10).** The companion's last target stayed the foe after it left sight, so `GetAttackTarget` of the companion kept answering it (ADR-0022 amendment 7: a member in combat with no attack action answers its last target), the content's party AI read them as engaged, and they never fought later attackers. A refinement in which a member's last target counts only while it is alive and seen by the member fixed it. That refinement is now ADR-0022 amendment 10.
- An attack that begins inside a cinematic falls in the hold and is not re-noticed (decision 4); amendment 7 re-notices it when the cinematic ends, and the companion then fights the attackers.

### Tests

`crates/cotoroid-core/tests/party_engagement.rs`, with companions whose hooks have the content's conditions (the perception hook engages only while the leader has an attack target; the attacked hook shouts; the shout-heard hook answers a party member): `the_leader_attacked_by_a_hostile_the_companion_sees_brings_the_companion_in`, `the_leader_attacking_a_hostile_the_companion_sees_brings_the_companion_in`, `a_companion_attacked_brings_the_other_companion_in_by_its_shout`, `nobody_is_pulled_in_while_a_conversation_holds_the_party`, `a_member_that_is_not_commandable_is_not_told`, `rounds_of_the_same_attack_re_notice_once`, `two_hostiles_that_requeue_their_attack_every_round_re_notice_once_each` (4 re-notices; 32 with the first version keyed on the victim's last attacker, checked). `party_side.rs::a_member_attacks_what_the_leader_is_fighting` now uses the content's condition (its hook attacked on any sighting, so it passed without the leader). With the two calls in `start_round` disabled, the `ca3`, `ca4`, not-commandable and `party_side` tests fail on a companion standing by, and the shout and rounds tests only on the counter (checked): the shout path already worked.

### Alternatives considered

- **Give the player-leader an attacked hook that shouts.** Rejected: the player has no template and no hooks; inventing a script would put story logic in the engine.
- **A native party AI** (members attack the leader's target). Rejected: the content's AI decides; a second decider would fight it.
- **Re-run every member's perception hook for every creature it sees at each round.** Rejected: a storm of runs, and every seen creature would look newly seen.
- **Re-notice only when the leader is attacked.** Rejected: the decision as stated names any member; the case of a third member costs nothing more, and the content filters it (its hook needs the leader's attack target).

## Amendment 7 (2026-10-29): a fight that began during a scene reaches the companions when the scene ends

- **Status:** Accepted (part of the decision of 2026-10-29, provisional). No protocol, save-schema or fingerprint change (the hooks are jobs; no state is added).
- **Amends:** amendment 6, decision 4 (nothing happens while the context is held).
- **Finding.** Amendment 6 does nothing while a conversation, cutscene or screen holds the play context, and the rounds of a fight that go on afterwards are not new, so an attack that began inside a scene was never announced. In a recorded run reinforcements started on the player inside a cinematic.
- **Decision.** When the play context returns to `World` (the end of a non-bark conversation in `end_conversation`, the closing of the galaxy map or of the party selection screen; not a save restore), `World::renotice_after_scene` (`perception/mod.rs`) runs the engagement re-notice once: for every creature outside the party, in handle order, whose front action is an attack on a party member (engaged: that member, foe: the creature), then for the leader's current attack target (engaged: the leader). Each foe is taken once, at its first occurrence. Who is told is amendment 6, decision 3, unchanged (other non-leader members, alive, commandable, not attacking, already seeing the foe, holding it hostile). The hooks are queued due now; if an end script starts another scene in the same tick, they still run, and the content's own conversation tests decide.
- **Determinism.** Handle order of the entities (`BTreeMap`), roster order of the members; no clock, no random number.
- **Tests.** `an_attack_that_began_in_a_conversation_reaches_the_companions_when_it_ends_adr27_a7` (`party_engagement.rs`): the hostile attacks the leader during an open conversation; nobody is told; the player aborts it; both companions are told once and join. With the call disabled the companions never join (checked). `nobody_is_pulled_in_while_a_conversation_holds_the_party` still pins the hold itself.
- **Real content.** In that run the companion is told of the reinforcements in the tick the cinematic ends and attacks them (with amendment 6 alone they never did).

## Amendment 8 (2026-10-30): a downed member, the party down, regeneration and resting (protocol v31)

- **Status:** Accepted (Phase 4A wave 4; provisional). **Protocol 30 to 31**; the save content fingerprint prefix goes to `cotoroid-content-v17` (ADR-0031 amendment 22).
- **Amends:** decision 2 (leader succession) by adding the revival, and the ADR-0026 amendment on `EffectResurrection` (the revival reuses its one hit point).
- **Finding.** A party member at 0 hit points was dead for good; a whole-party wipe changed nothing; nothing restored Force points over time; the original has no rest. No behaviour description gives the original's companion rule; reone, xoreos and KotOR.js implement no revival or party game over (checked at the pinned commits). `regeneration.2da` gives no hit-point regeneration and a small Force-point regeneration out of combat.
- **Decision.**
  1. *Revival.* No unconscious state. A dead member of the party gets up with 1 hit point (`Revived`) once the play context is the world, at least one member is alive and no living member is in combat. It reads sheets and the combat window only: nothing is saved, and a restored downed member gets up as in the uninterrupted run.
  2. *The party down.* Every member dead: `PartyDown` once; nobody gets up; `World::party_down()` derives it.
  3. *The player's death* runs `Mod_OnPlrDeath` (`ScriptHook::PlayerDeath`) with `World::last_player_died()` set.
  4. *Regeneration.* Every 360th tick each living creature gains `regeneration.2da`'s row (in combat or out), whole points. The interval is provisional.
  5. *Rest.* `CoreCommand::Rest`, refused with `RestRefusal` (`NotInWorld`, `PartyDown`, `NoRestHere`, `InCombat`, `HostileInSight`); restores hit points and Force points of the living members; no game time; no limit. The ARE `NoRest` byte is read at load. *Note, 2026-10-31:* K1 has no rest, so Cotoroid refuses `Rest` first with the added `RestRefusal::NotInGame` (named `NotInClassic` until 2026-11-23) (an addition to a `#[non_exhaustive]` enum under v31, before any v31 release; no version change). The rules above are kept, reached only by tests. *Note, 2026-10-31:* revival also waits while a living hostile sees a party member or is seen by one, or while a living creature outside the party is in combat with a party member (a dead one included). Found in a full run: with the leader dead and the new leader idle, a downed companion got up 27 times beside the hostiles that were still attacking her. The rule is derived each tick; nothing is saved.
- **Protocol v31 (additions only):** `CoreCommand::Rest`; `RejectReason::CannotRest(RestRefusal)`; `CoreEvent::{Revived { tick, entity, hit_points, cause: ReviveCause }, PartyDown { tick }, Rested { tick, members: Vec<RestedMember> }}`; `ScriptHook::PlayerDeath`; types `RestRefusal`, `ReviveCause`, `RestedMember`. All enums are `#[non_exhaustive]`; `WorldSnapshot` is unchanged. The version moves because a v30 recording or checkpoint would restore a world that behaves otherwise.
- **Determinism.** Party order, handle order, tick arithmetic; no clock, no random number, no hash container.
- **Tests.** `crates/cotoroid-core/tests/survival.rs` (names in `specs/party.md` section 15) and `v31_survival_types_json_round_trip` (protocol).
- **Alternatives considered.** A saved "downed" set (rejected: derivable, and it would need a fingerprint rule for nothing); reviving only members that fell by damage (rejected: a script's `EffectDeath` on a member in a cutscene is rare and the world-context gate already defers the revival); a per-creature regeneration timer (rejected: it needs saved state); hit-point regeneration from a constant (rejected: the table gives none).

## Amendment 9 (2026-11-04): the player's creature runs the party routines

- **Status:** Accepted (2026-11-04). Provisional in what the leader does. No protocol or fingerprint change.
- **Amends:** amendment 6, whose rejected alternative says the player has no template and no hooks. That was true of Cotoroid, not of the original. Combat is a shared contract (rule 9), so the decision is recorded here and in ADR-0022's scope by this reference.
- **Finding.** A non-leader player made no swings. With a companion leading, the player stood still while being hit. The cause is `script/install.rs`: the player's script object was created with no hooks, so no perception, attacked, end-of-round or heartbeat script ever ran on the player. Companions fight only through those hooks, so the party routines had nothing to run.
- **Evidence.** Every `PC.utc` in original saves that holds one (all of them) names the same set of content hook scripts: attacked, damaged, dialogue, end of combat, heartbeat, blocked, perception, spawn, spell-at and user-defined. Death, disturbed, end-dialogue and rested are empty.
- **Decision.**
  1. `PLAYER_HOOKS` (`script/install.rs`) gives the player's script object that set at every install, for each script the content has. A content without them leaves the player as before, so synthetic worlds keep their behaviour.
  2. The hooks run whether or not the player leads, as they do for a companion given the lead. The content decides what they do; no branch names the player.
  3. The heartbeat job is queued as for any creature. The spawn hook runs once, at the first module: a transition takes its job back out, because the player's script state already travels.
  4. The player's AI tables (`known`, `names`, `listeners`, `npc_style`, `last_feat`) travel with the player, as amendment 3 made them travel for members.
- **Saves.** No field is added. A save made before this change holds a player with no hooks and resumes as such. It is not refused here; protocol v36 will refuse those saves when it merges.
- **Hashes.** Every run with scripts moves from the first tick.
- **Not the cause of finding 3.** Followers idle while the leader only moves: they have their hooks and run them, and the content engages only on the three entries of amendment 6. A follower player now behaves the same way. Left as is.
- **Tests.** `crates/cotoroid-core/tests/party_engagement.rs`: `a_player_who_does_not_lead_answers_an_attacker`, `a_player_who_does_not_lead_joins_when_the_leader_is_attacked`, `a_dead_player_who_does_not_lead_does_not_fight`, `a_player_given_the_lead_back_takes_orders_again`, `a_content_without_the_routines_leaves_the_player_as_before`. `party_carry_ai.rs`: `the_players_spawn_routine_runs_once_and_its_listening_travels`.
- **Alternatives rejected.** *A native follower AI for the player:* a second decider beside the content's. *Hooks only while not leading:* the saves show one set, and no engine switch is evident. *Copying a companion template's hook set:* its damage, block, spell and user hooks differ from the saves' player.

## Amendment 10 (2026-11-04): the bench

- **Decision.** A member the party screen leaves out leaves the area but is not lost. `PartyState.benched` (keyed by slot, additive, left out while empty) holds a `MemberCarry`: sheet, wounds, what they wear. Choosing them again places that carry instead of building from the kit. Their pack goes to the party when they leave. The bench travels with the party across modules, and removing the slot empties it.
- **Conversations.** A member brings their own conversation and what it can reach to the module entered (`Arriving.dialogues`, `DialogueLibrary::adopt_closure`), a spawn kit holds its creature's (`Kit.dialogues`), and restoring a saved conversation falls back to the other modules of the save (`world_save/content.rs`).
- **Evidence.** Original saves hold benched roster entries (1,301 observed), 1,271 with worn items, at levels well above base. KotOR.js keeps the saved template. A removal by script still leaves the creature resident, unchanged.
- **Not changed.** Starting from an original save, unjoined slots are made from the kit.
- **Tests.** `crates/cotoroid-core/tests/party_bench.rs`: `a_member_left_out_comes_back_with_their_gear_and_wounds`, `a_members_pack_stays_with_the_party_when_they_leave`, `the_bench_is_saved_state_and_a_save_without_one_reads_empty`, `the_bench_travels_with_the_party_and_removing_the_slot_empties_it`, `a_members_own_conversation_is_in_the_library_of_the_module_entered`, `a_kit_holds_its_creatures_conversation`.
- **Alternatives rejected.** *Destroy and rebuild from the template with saved levels:* gear and wounds would need the same carry anyway. *Keep the creature in the area, hidden:* the saves and the screen have it gone.

## Amendment 11 (2026-11-05): a member a scene takes away is benched too

- **Finding.** Amendment 10 benched only those the party screen leaves out, and said a removal by script still leaves the creature in the area. In a full run a plot conversation runs `RemovePartyMember` and destroys the two creatures in the same tick; a later `SpawnAvailableNPC` built them from the kit again, three levels lower and with no gear.
- **Decision.** A creature that holds a party slot is benched when it is destroyed, unless it is dead or is benched already (`party_forget`), and when the module it stands in is left while it is no member (`bench_those_left_behind`, at `receive_party`). Its pack stays with the player as in amendment 10. No branch names a module, a script or a companion.
- **Not changed.** A removal by script alone leaves the creature in the area, as before. A dead body is not benched: the slot's next spawn comes from the kit. (Replaced by amendment 46.)
- **Saves.** No field is added; `benched` already exists. **Hashes.** Runs move from the first such removal.
- **Tests.** `crates/cotoroid-core/tests/party_bench.rs`: `a_scene_that_removes_and_destroys_a_member_loses_nothing`, `a_member_removed_and_left_in_the_module_is_on_the_bench_after_it`, `a_dead_body_is_not_benched_and_the_screen_benches_once`.
- **Alternatives rejected.** *Bench at `RemovePartyMember`:* the creature still stands in the area and may act in the scene. *Re-level from the kit:* gear and wounds would be lost.

## Amendment 12 (2026-11-05): a carried kit is read again under the module entered

- **Finding.** A kit was built under the module that first named its template and carried on as it was. A restore builds it again under the current module. So a script only the current module holds, named by a companion's conversation, was in a resumed world and not in a straight one: aboard the party's ship, a condition failed `program_missing` in the straight run and ran in the resumed one.
- **Decision.** Entering a module builds the kits that came from other modules again under it, through a new `ModuleSource::rebuild_kits` (a source with no resources leaves them). A template the module cannot give keeps the kit it has. A module's own kits still win.
- **Not changed.** The save schema, the protocol and the tick. A kit's programs still reach the engine when it spawns.
- **Saves.** No field is added. A straight run's save now lists the same programs as a resumed one's. **Hashes.** Move only where such a script runs; recorded full runs are unchanged.
- **Tests.** `crates/cotoroid-core/tests/party_screen.rs`: `a_carried_kit_is_read_again_under_the_module_entered`.
- **Alternatives rejected.** *Read a missing script on demand when it is called:* closer to the original's reading by name, but it would make every missing program a read at run time, and kits would still differ between the two runs. *Leave it, and compare only world and driver at a seam:* that is what hid it.

## Amendment 13 (2026-11-05): a member a scene took away comes back even if it fell

- **Finding.** A scripted scene's start script removes the party with `RemovePartyMember`, and its end script adds them back with `AddPartyMember`. A removed companion stays in the world and gets into the fight. When one fell a few ticks before the scene's end, the add was refused `Dead` and nothing told anyone: they were gone for good, and a later scene, which needs them, wiped the party.
- **Decision.** `AddPartyMember` on a dead creature is refused only if the creature is not the one the slot last held. A returning member joins dead and gets up by the revival rule. A stranger's body still does not join.
- **Open.** Whether a removed member can be hit in the ring at all in the original, and what happens if it falls, is not known.
- **Test.** `a_member_taken_away_who_fell_comes_back_and_gets_up` in `crates/cotoroid-core/tests/party.rs`; `a_dead_creature_cannot_join_and_a_dead_leader_hands_over` still holds.

## Amendment 14 (2026-11-11): a plot award reaches every companion of the party table

**Status:** accepted.

- **Problem.** Two behaviour descriptions disagreed: one gives a kill or other experience award to the active party only, the other gives a plot award to all registered companions. Amendment 4 gave every award to the active party only.
- **Ruling.** Decision of 2026-11-11: plot experience reaches companions outside the party.
- **Decision.** `World::award_plot_experience` pays a plot award: `GivePlotXP`, a dialogue node's `PlotIndex` and a journal entry's `XP_Percentage`. The player gets the amount and the active party its 80 per cent share as before. Every other companion of the party table also gets the share: a creature standing in the module, or the held sheet of a benched companion (amendment 10). A benched companion's levels are taken when it joins again. Kill experience and `GiveXPToCreature` stay with the active party. The joining catch-up (amendment 4) still runs and never lowers experience.
- **Test.** `plot_experience_reaches_a_companion_outside_the_party` (`crates/cotoroid-core/tests/party_levels.rs`). Counter: `xp_shared_off_party`.
- **Hashes.** Runs with a plot award while a companion is available outside the party change.

## Amendment 15 (2026-11-13): `SwitchPlayerCharacter` to an NPC that is no member

**Status:** accepted.

- **Finding.** A scripted sequence has the player pick a companion in a conversation. A module entry script spawns that companion's creature from its template; it is no member. The end of the next conversation calls `SwitchPlayerCharacter(npc)` for it, and later `SwitchPlayerCharacter(-1)` gives control back later. The routine refused a non-member, so the sequence never began.
- **Decision.** `SwitchPlayerCharacter(npc)` resolves the slot's creature if it is loaded, otherwise a living creature of the loaded module made from the slot's template. A member takes the lead, as before. An NPC that is no member becomes the player character alone: the party and its leader are recorded, the members leave the control roster (they stay in the world), the NPC joins it, joins the player's faction and leads, and `World::player()` (so `GetFirstPC` and `GetIsPC`) answers with it. `SwitchPlayerCharacter(-1)` then puts the recorded members that still exist back, gives the lead to the recorded leader, and drops the switched creature if it was not a member before. In a scene the switch waits, as before.
- **Saves.** One new field, `party.switched`, left out while none.
- **Hashes.** Change only in a run that switches to a non-member. No run met one before that sequence.
- **Open.** What a switch does in a scene stays open; the non-member reading is provisional.
- **Test.** `a_switch_to_an_npc_that_is_no_member_plays_it_alone_until_minus_one` (`crates/cotoroid-core/tests/mechanics_66b.rs`).

## Amendment 16 (2026-11-18): cancelling the party screen does not run the exit script

- **Context.** Decision 6 ran the exit script on Cancel, as reone does. A party screen asked for on the way out of an area (an exit trigger that calls `ShowPartySelectionGUI` with a script that starts the transition) then left the area on Cancel, with the party unchanged, so the player left with no companions. Cancel should leave the player in the area.
- **Decision.** `CancelPartySelection` closes the screen with the party unchanged and drops the exit script; only `ChooseParty` runs it. This is KotOR.js's behaviour. Cancel is still refused while an NPC is forced.
- **Saves.** No change (`exit_pending` is simply not set).
- **Hashes.** Change only in a run that cancels a screen with an exit script.
- **Test.** `a_screen_with_nothing_forced_can_be_cancelled_and_the_exit_script_does_not_run` (`crates/cotoroid-core/tests/party_screen.rs`).

## Amendment 17 (2026-11-19): `GetIsPC` answers the leader; a party member entering a trigger counts too

- **Status:** Accepted. Outcome-changing.
- **Evidence.** Behaviour descriptions (medium confidence): after an ordinary switch to a companion, `GetIsPC` is true for the controlled companion and false for the main character and the other follower; `GetFirstPC` keeps answering the main character (as built). Unknown: whether a trigger's `OnEnter` runs for each party member crossing it.
- **Decision.** `GetIsPC(o)` is true when `o` is the party leader (`ControlState::leader`), falling back to `World::player()` without one; it was `World::player()` only. `GetFirstPC` and `GetPCSpeaker` are unchanged.
- **Decision (2026-11-19, until that is answered; replaced by amendment 21): any player-controlled party member triggers `OnEnter`.** The core already runs a trigger's `OnEnter` for every creature that crosses it; what kept a follower out was the script's own `GetIsPC(GetEnteringObject())`. While an `OnEnter` hook runs for a party member, `GetIsPC` is also true for that entering member. `OnExit` is unchanged. **Provisional.**
- **Saves.** No change.
- **Tests.** `a_follower_entering_a_trigger_counts_as_the_player_in_its_on_enter_pcid001_r003` (`tests/scripts_world.rs`); `party_routines_add_remove_switch_and_save_state` and `leader_and_solo_routines` now expect `true` for the leading companion.
- **Hashes.** Runs where a companion leads or a follower crosses a scripted trigger first change.

## Amended by ADR-0058 (2026-11-20): one party pack

An item that reaches a party member goes into one pack, held by the module's player character, and stacks merge across the party (`docs/adr/0058-one-party-pack.md`).

## Amendment 18 (2026-11-21): followers speed up with distance; a stranded follower snaps back

- **Status:** Accepted for the build.
- **Decision.**
  1. **Speed.** A non-leader member moving on a follow path runs at 0.9 times its speed under 1 m from the leader, 1.2 times from 1 to 15 m, and 1.5 times from 15 m (`follow_scaled_speed`, integer maths). The distance is measured on the ground, to the leader's position at the start of the movement phase. The scale comes after effects and the start-up ramp. The stealth cap (no faster than the walk) still wins.
  2. **Stranded.** A living non-leader member that stands off the walkable mesh is put on the nearest walkable point within 5 m, in the party phase before following (`snap_stranded_followers`, counted as `follow_snaps`). It moves by teleport, so the frontend jumps. Beyond 5 m it stays.
- **Not built, and not needed**: the original has no follower warp. A forced move gives up after its timeout (30 s by default) and jumps to its goal, which Cotoroid already does; a stalled follower 7 m or more away re-picks its formation point, which the 0.5 s replan covers.
- **Tests.** `crates/cotoroid-core/tests/party_follow_speed.rs`:
  - `the_scale_has_three_bands`;
  - `a_mid_distance_follower_runs_at_one_point_two_times_its_speed`;
  - `the_leader_is_never_scaled`;
  - `a_follower_stranded_within_five_metres_snaps_back`;
  - `a_follower_stranded_farther_than_five_metres_stays`;
  - `a_stranded_leader_is_not_snapped`;
  - `stealth::a_stealthed_follower_is_capped_at_its_walk_whatever_the_follow_scale`.

  The 1.5 and 0.9 bands are tested on the function only: the synthetic mesh is too short for 15 m, and a follower stops within 2 m.
- **Hashes.** Runs with a following party change.

## Amendment 19 (2026-11-22): a carried or benched member arrives commandable

- **Status:** Accepted for the build.
- **Why.** A companion stopped following for good. Their record on the bench had `commandable` false: a scene had held them with `SetCommandable(FALSE)` and queued the `SetCommandable(TRUE)` that ends the hold, and taking them out of the module cleared the queue but kept the flag. When a later scene put them back in the party they came back held, and follow skips a member that is not commandable (decision 4), so they stood still in every module after (`party: ... held [not_commandable N]`). The player was already reset on a transition (`transition.rs`); members were not.
- **Decision.** When a member is taken out of a module (a transition, decision 4) or put on the bench (amendment 10), its action queue is dropped, as before, and its `commandable` flag is set true. A scene that wants a member held in the module entered holds it again there.
- **Existing saves.** A save made with a member stuck this way heals at the next module change (the member is carried again). Nothing is migrated.
- **Tests.** `a_member_held_by_a_scene_arrives_commandable_adr27_a19` (`tests/party.rs`); it fails without the reset (checked).
- **Hashes.** Runs where a held member is carried or benched change.

## Amendment 20 (2026-11-25): an attack puts the party nearby in combat

- **Status:** Accepted (provisional: medium confidence, unverified in the running game).
- **Decision.** Each combat round, hit or miss, runs party combat propagation for both sides: every other living party member that is hostile to the opposing creature and stands within 30 m (`PARTY_JOIN_RANGE_MM`) of the side's creature when it is already in combat, else within its own sight range, is put in combat until the same tick as the two fighters (8 s after the round). Nothing else: no attack target, no action, no script. Its in-combat ranges (`ranges.2da` row 18), rest, stealth and the HUD's combat flag follow from the flag. Before, only the attacker and the target were put in combat.
- **Our reading.** A behaviour description gives the range as 30 world units when in combat, else the sight range; we read "in combat" as the member's own state and measure from the side's creature, in the plane.
- **Kept.** The engagement re-notice (amendment 6): A behaviour description says the original sends no fresh perception event when the leader attacks, but it does not say how a companion that already sees the foe then joins; companions should join before the foe hits anyone.
- **Tests.** `an_attack_on_a_companion_puts_the_party_nearby_in_combat` (`companion_engagement.rs`). Counter `party_combat_joined`.

## Amendment 21 (2026-12-09): a follower entering a trigger is not the player

- **Status:** Accepted; replaces the decision of amendment 17. Medium confidence, unverified in the running game. Outcome-changing.
- **Evidence.** A behaviour description (medium): an ordinary trigger records every crossing creature as `GetEnteringObject()` and runs its `OnEnter` once per creature, without filtering to the leader; inside it `GetIsPC(GetEnteringObject())` is true only for the directly controlled leader and false for following members. The other points of amendment 17 stand as built. The order and timing of several followers crossing is unknown.
- **Decision.** The override is removed: `GetIsPC(o)` is true when `o` is the party leader (the player without one), whatever hook is running. `GetFirstPC` and `GetPCSpeaker` are unchanged. The core already ran `OnEnter` per crossing creature, so only the answer inside the hook changes: a script that gates on `GetIsPC(GetEnteringObject())` now runs its player branch when the leader crosses and not when a follower does, as the content was written for.
- **Saves.** No change; no protocol bump.
- **Tests.** `a_follower_entering_a_trigger_is_not_the_player_in_its_on_enter` (`tests/scripts_world.rs`) replaces the earlier test of amendment 17: a follower and a non-member answer false, the leader true.
- **Hashes.** Runs where a follower crosses a scripted trigger before or without the leader change: the trigger's player branch no longer runs for the follower (a trigger the leader crosses later still fires it).

## Amendment 22 (2026-12-11, KotOR II): a switched character crosses module changes

- **Status:** Accepted for the build. Provisional: how the original keeps the main character while a switched character travels is not known.
- **Why.** KotOR II switches control to a droid (`SwitchPlayerCharacter`), sends it alone through two modules and switches back (`SwitchPlayerCharacter(-1)`) in a third. Amendment 15 kept the switch as the droid's entity id, which is only valid in the module it was made in. After the first module change the switch named a creature that did not exist: `GetFirstPC` answered nothing, the items of the pack were filed under the old id, and the switch back found no one to give control back from.
- **Decision.**
  - A switched character arrives in the module entered as that module's player creature, with its sheet and items (as the player is carried, decision 4), its tag (scripts find it by its own tag) and, in a kept module, its model and head. The switch record names that creature and its set-aside party is dropped (those members stay behind, as a party left in a module does).
  - The main character it stood in for is kept as a carried member, `PartyState::left_player` (saved, left out when empty), at the first module change.
  - A switched creature that was a creature of its own in the module left (not that module's player creature) leaves that module; a kept module's own switch record does not decide who arrives.
  - `SwitchPlayerCharacter(-1)` with a kept main character places it where the switched creature stands, makes it the module's player and leader, gives it the pack, destroys the switched creature and makes that NPC again from its slot a step beside, with the sheet and worn items it had. Counter `switched_back_across`.
- **Saves.** `left_player` is new and omitted when empty: existing saves keep their bytes. No protocol bump.
- **Tests.** `party_switch_across::a_switched_character_crosses_a_module_change_as_the_player`, `the_switch_back_in_another_module_places_the_main_character_there`.
- **Hashes.** Only runs that change module while switched change; KotOR I content switches only in modules it does not leave.

## Amendment 23 (2026-12-11): the protagonist is set aside at a KotOR II switch

- **Status:** Accepted for the build. KotOR II only (`GameTraits::switch_sets_protagonist_aside`, `specs/games.md`); medium confidence, unverified in the running game. KotOR I keeps amendments 15 and 22 unchanged.
- **Evidence.** Behaviour descriptions, medium confidence: (1) a successful switch from the main character to an available companion stores a separate snapshot of the main character, removes its live creature and makes the companion the player creature; (2) `SwitchPlayerCharacter(-1)` while a companion plays makes the main character from that snapshot in the companion's current area, at its position; (3) `GetFirstPC` (and the player queries built on it) names the new player creature, also after the module's player is restored on a load or a module change; (4) an ordinary save during the switch keeps the snapshot apart from the module's player record, and the party save keeps the controlled slot (absent: `-1`); (5) items in the shared pack stay in it, their possessor becoming the new player creature, in both directions; (6) the switch back restores the main character's worn gear, an item going to its saved slot when it is available and can still be equipped there.
- **Why.** Amendment 22 kept the main character live in the module until a module change, so `-1` in the same module gave the lead back to a creature that had stood there all along, and the pack stayed with it while the companion played. KotOR II takes the main character out at once.
- **Decision.** Where the trait is on:
  - `SwitchPlayerCharacter(n)` from the main character to a companion, member or not, makes the companion lead alone (the party it had is set aside as in amendment 15, `Switched::members`), makes it the module's player creature (the view's player, which holds the pack), moves the pack to it (`ItemMoved`, no item hook), lets its slot point at nothing (as a switched character that crossed a module, am. 22), and keeps the main character as `left_player` (the amendment 22 snapshot: sheet, locals, worn items with their handles). The main character's creature leaves the module (`EntityDestroyed`, no death). Counter `switched_aside`.
  - `SwitchPlayerCharacter(-1)` takes amendment 22's switch back, in the same module or another: the main character is made where the companion stands, becomes the module's player and leader and takes the pack; the companion is made again a step beside from its slot with its sheet and worn items. New: the party set aside in the same module comes back, and a companion that was a member before the switch is a member again (a module change drops both, as amendment 22). Each worn item stays in its slot only while `check_equip` still allows it there; one that does not goes to the pack (counter `gear_unfitted`). **Provisional:** the descriptions leave open what happens to gear that no longer fits (they say only that a fitting item is restored).
  - A switch from one companion to another while the main character is set aside makes the new one the player creature and moves the pack to it; the old one is its slot's NPC again. **Provisional**: the original's rule is not known.
  - A switch during a scene still waits for the world.
- **Saves.** No new saved field: `switched` (with the slot, `npc`) and `left_player` already travel, and the module view's player is saved with the module. A save made during the switch restores the companion as the player and the snapshot for `-1`. Existing saves keep their bytes; no protocol bump.
- **Open.** Gear that no longer fits its slot; how the companion is made again (respawn details); what happens when the switch or the switch back fails (failure recovery); effects on the main character do not travel with the snapshot (as amendment 22).
- **Tests.** `party_switch_aside::` `a_kotor_two_switch_sets_the_main_character_aside`, `minus_one_makes_the_main_character_where_the_companion_stands_with_its_gear`, `a_member_switched_to_is_a_member_again_after_minus_one`, `a_save_during_the_switch_keeps_the_snapshot_for_minus_one`, `worn_gear_that_no_longer_fits_its_slot_goes_to_the_pack`, `a_switch_by_script_tells_the_frontend_the_main_character_left`, `the_snapshot_crosses_a_module_change_and_minus_one_places_it_there`, `kotor_one_keeps_the_main_character_in_the_module`; `party_switch_across::` (2) unchanged.
- **Hashes.** KotOR I runs do not change (the trait is off; the shared code it touches is a no-op without it). KotOR II runs that switch change from the switch on.

## Amendment 24 (2026-12-11): the puppet table (KotOR II, provisional)

- **Status:** Accepted for the build, PROVISIONAL. KotOR II only by content: the routines are optional against a registry (`ONE_GAME_ROUTINES`); an empty table changes nothing.
- **Decision.** The party state gains a puppet table, `PartyState.puppets`, by PUP id `0..=31`, apart from the slots of decision 1: a puppet is no member and no NPC. An entry holds the template, an owner NPC id (`-1` the player), the creature in the module, a follow range and an optional snapshot (the record the bench and the transition carry). The party phase makes a puppet follow its owner as a member follows the leader (decision 3), by the owner's position and its own range. A module change leaves the creature behind and keeps its entry with a snapshot; a spawn makes it again. `specs/party.md` section 18.
- **Saves.** `puppets` is new, omitted while empty (`serde(default, skip_serializing_if)`): existing saves keep their bytes; no protocol bump (the spawn is announced with `ObjectCreated`).
- **Open.** The original's puppet rules; combat and orders; carrying live puppets across module changes.
- **Tests.** `k2_puppets::` (11).

## Amendment 25 (2026-12-12, KotOR II, PROVISIONAL): `RemoveNPCFromPartyToBase`

- **Status:** Accepted for the build, PROVISIONAL. No behaviour description gives the routine's behaviour. KotOR II only by content: the routine is optional against a registry (`ONE_GAME_ROUTINES`).
- **Why.** The scene that takes the party aboard the ship removes each companion with this routine and places it aboard with `SpawnAvailableNPC` in the same script. Unbound, the companion stayed a member and the scenes aboard never began.
- **Decision.** `RemoveNPCFromPartyToBase(nNPC)` takes the member out of the party (as `RemovePartyMember`) and its creature out of the module at once; what it is stays on the bench (amendment 10). The slot stays available, so `SpawnAvailableNPC` in the same script makes a new creature from the bench. It answers TRUE when the NPC was a member and FALSE otherwise, without a change.
- **Saves.** No new field.
- **Tests.** `k2_party_base::` (2).

## Amendment 26 (2026-12-12): a companion a script made keeps its descriptor

- **Status:** Accepted (a fault in decision 4's build). Both games.
- **Why.** The record of a member that changes module or goes to the bench read its descriptor (tag, template, model, head) from the module's own objects only. A creature made by `CreateObject` is described with the objects made at run time, so a companion that joined that way arrived in the next module with no tag, template or model: nothing to draw, and nothing for the bot or a frontend to name. `AddAvailableNPCByObject` read the template the same way, so the slot of such a companion had none.
- **Decision.** Both read `World::descriptor_of`, which knows both kinds.
- **Saves.** No new field. A save made after such a companion changed module holds the empty descriptor; it is not repaired.
- **Tests.** `party_made_by_script::` (2).

## Amendment 27 (2026-12-12): a companion's scripts find their conversations in the module entered

- **Status:** Accepted (a gap in decision 4's build). Both games.
- **Why.** A module load reads the conversations its own objects and their scripts name (ADR-0018 decision 2). KotOR II's companions choose their conversation in their own dialogue script, by the module they are in, and that script comes with them. A companion with a spawn kit got those conversations when the kit was built again in the module entered (amendment 12). One who joined as a creature standing in the world has no kit, so the start was refused (`DialogueStartRefused`, `Missing`) and the player got no talk.
- **Decision.**
  - After the party has arrived, the conversations of the module entered that the hook scripts of the members and of those on the bench name, and the world lacks, are read with what they reach (`ModuleSource::adopt_conversations`). The scripts are followed through `ExecuteScript` by constant names.
  - Someone on the bench with no kit brings their programs and their own conversation to the next module, as a member does, also when no member travels.
- **Saves.** No new field; the conversations are in the content manifest like any other. A save made in a module before this keeps what it had; the next module entered has them.
- **Tests.** `party_made_by_script::a_members_script_finds_its_conversation_in_the_module_entered`, `party_made_by_script::so_does_the_script_of_one_who_comes_off_the_bench_there` (both fail without the change).

## Amendment 28 (2026-12-12): a body the script has just destroyed does not stand in the way of its successor

- **Status:** Accepted (a fault in amendment 1's build). Both games; found in KotOR II.
- **Why.** `DestroyObject` queues the destruction, which runs after the script. KotOR II's ship clears its crew and places it again in one script (`DestroyObject` with no delay on each companion's creature, then `SpawnAvailableNPC`). The rule that a slot whose creature already stands in the module answers that creature answered the body about to go: nobody was made, the bodies went a moment later, and the ship was empty whenever its crew was already aboard as the script ran.
- **Decision.** `SpawnAvailableNPC` and `SpawnAvailablePUP` first carry out a destruction of the slot's creature that is already due (`World::destroy_if_due`). A companion goes to the bench with what they are and wear (amendment 11) and is made again from there. A destruction still to come (a delay) leaves the creature standing and is answered as before.
- **Saves.** No new field.
- **Tests.** `k2_party_base::one_destroyed_by_the_script_is_placed_again_by_the_same_script` (fails without the change), `k2_party_base::one_to_be_destroyed_later_is_answered_as_standing`.

## Amendment 29 (2026-12-12, KotOR II)

- **Status:** Accepted.
- `RemoveNPCFromPartyToBase` also takes away an available NPC who stands in the area and is no member; it answers 1 when there was a creature to go. Supersedes amendment 25's refusal of a non-member.
- `RebuildPartyTable` gives a slot without a creature the one in the area with the companion's tag, read from the slot's template, and a puppet's likewise.
- The character the player made is the module's player unless a switch has set the main character aside.
- The party table holds the map switch (`DisableMap`, `PT_DISABLEMAP`), read from an original save.

## Amendment 30 (2026-12-12): the player creature of a kept module takes nothing from a visitor before

- **Status:** Accepted (a fault in amendment 22's build). Both games; found in KotOR II.
- **Why.** The player's AI state (name parts, listener patterns, combat style, last feat) is copied to the player creature of the module entered. What the one arriving lacked was left as it was. In a module kept from the visit of a switched character, the main character so took that character's name, listener and style, and carried them on from module to module. A name chosen at creation is on the sheet and was not hidden by this.
- **Decision.** Each of the four is copied or, when the one arriving has none, cleared.
- **Saves.** No new field. A save that already carries the wrong name keeps it.
- **Tests.** `party_switch_across::the_main_character_does_not_take_the_name_the_switched_one_left`.

## Amendment 31 (2026-12-13): the member who leads stands at the arrival point

- **Status:** Accepted. No protocol or save-schema change.
- **Rule.** Both games (KotOR II from the same design, medium confidence). After a change of area the controlled member stands at the arrival point. The main character, when not leading, takes a place in the formation. Before, the main character stood there whoever led.
- **Triggers.** The leader and the main character both count as entering the triggers they arrive in. The other followers do not, as before. *(Replaced in KotOR I by amendment 52: every follower placed in a trigger enters it. Kept in KotOR II.)* Content asks for either one: some triggers test for the controlled member, KotOR II's test for the player's own character.
- **Triggers at the arrival point (provisional).** Many of these are only 2 to 3 m wide, so the main character's place in the formation can lie just outside. Such a trigger's `OnEnter` runs for the main character too. Otherwise scenes that compare the entering creature with `GetFirstPC` would be lost when a companion leads: four KotOR II scenes were, in a comparison of 167 arrivals. What `GetFirstPC` gives in KotOR II while a companion leads is not known.
- **`ModuleChanged.arrival`** is the leader's place.
- **Not changed.** Who `GetEnteringObject` is in an area's `OnEnter`: always the main character. The content tests the entering creature in both ways (43 KotOR I scripts with `GetIsPC`, 17 with `GetFirstPC`; KotOR II 5 and 64). Whether the original does the same is not known.
- **Tests.** `party::a_leading_companion_arrives_at_the_arrival_point`.

## Amendment 32 (2026-12-13): every scene starts whoever leads

- **Status:** Accepted: scripted events start whoever is in the lead. **Our rule**, not evidence about the original: what it does is not known. No protocol change. One new saved field, `ScriptState::escorted`, left out while empty.
- **Why.** Content asks one of two things of the creature that enters: is it the one the player controls (`GetIsPC`, KotOR II's `GetIsPartyLeader`), or is it the main character (`GetFirstPC`). With the main character leading, one creature is both. With a companion leading, no creature is both, and scenes were lost.
- **Areas and modules.** An area's `OnEnter` and the module's `OnClientEnter` run once, for the main character, as before. In that run `GetIsPC` and `GetIsPartyLeader` also answer true for it. Everywhere else they mean the controlled creature only. `GetPartyLeader` and `GetPartyMemberByIndex` are unchanged.
- **Triggers.** When the companion that leads walks into a trigger, the main character enters too, right after it, if it is with the leader: in the party, alive, and not told to stay behind (solo mode), unless it stands within 3.5 m all the same. It counts as inside until it has walked in itself, or until 3 seconds after the leader left (`ESCORT_GRACE_TICKS`), so following through the trigger does not run the script twice. `GetIsPC` stays false for it there: the leader's own crossing has answered that test. The other companions enter on foot, as before.
- **Not for** triggers that lead to another module, traps and encounters: those have only who stands in them.
- **Arrival.** This replaces amendment 31's provisional rule for triggers at the arrival point. What only the main character's place in the formation lies in is no longer entered, as for any follower: in one KotOR II module it sent the party straight out again. *(Since amendment 52, in KotOR I every follower enters what its own place lies in, the main character too; KotOR II keeps this rule.)*
- **Not chosen: switching the leader to the main character before a scene.** The original does not do it. Its scripts switch where a scene needs it (`SetPartyLeader(-1)`, 296 scripts in KotOR I, 65 in KotOR II), and the engine cannot know beforehand whether a trigger will start a scene. Some scripts look for a companion in the lead. What the original does here is not known.
- **Tests.** `party::the_main_character_enters_a_trigger_with_the_companion_that_leads`, `the_main_character_does_not_enter_what_it_is_not_with_the_leader_for`, `an_areas_scripts_take_the_arriving_main_character_for_the_player`, `a_leading_companion_arrives_at_the_arrival_point`.

## Amendment 33 (2026-12-13): the main character takes the lead in a scene

- **Status:** Accepted by decision. **Our rule**, not evidence about the original. No protocol change. One new saved field, `scene` of a queued `StartConversation` action, left out while false.
- **Why.** After amendment 32 scenes start whoever leads, but many scripts start the conversation with the creature that walked in. With a companion leading, the companion stood in for the main character, in KotOR I even in the last talk of the game. Other scripts of the same games hand control back first (`SetPartyLeader(-1)`). This does it for the ones that forget, and corrects amendment 32's "not chosen": the engine cannot tell beforehand that a scene will start, but it knows when a conversation starts.
- **Rule.** A run with an entering object (the `OnEnter` of a trigger, encounter or area, the module's `OnClientEnter`, and what they assign or delay) queues `ActionStartConversation`. When that starts a conversation between someone outside the party and the companion that leads, and the main character is with it (as in amendment 32), the main character takes its place and, once the conversation is accepted, the lead (`LeaderChanged`, cause `Script`). It keeps the lead afterwards, as after the scripts' own switch. Nobody is moved.
- **Not for** one-line remarks and silent one-line camera shots (barks), the player's own click, a terminal or other object a companion uses, a conversation a companion has with the main character, and solo mode with the main character left behind.
- **Triggers.** While a conversation lasts, the main character still counts as inside a trigger it entered with the leader, so the scene does not start again when the player walks on.
- **Tests.** `party::a_scene_started_with_the_leading_companion_is_the_main_characters`, `a_companion_keeps_the_lead_where_no_scene_takes_it`.

## Amendment 34 (2026-12-14, KotOR II): a switch that waits for a scene comes before the module change that ends it

- **Status:** Accepted. Both games. No protocol, save-schema or fingerprint change.
- **Finding.** In one module the last line of a conversation calls `SwitchPlayerCharacter` and `StartNewModule` in one script. The switch waited for the scene to end, so the main character arrived instead of the companion. The trigger at the arrival point asks for the companion's tag, so the scene and the fight behind it never began, and the player could walk out past them.
- **Rule.** When a module change happens while a switch waits, the scene ends first, then the switch is made, then the module is left. The one switched to arrives as the player (amendments 22 and 23).
- **If the change is then refused,** the scene has ended and the switch stands. It would have been made at the end of the scene anyway.
- **Test.** `party_switch_aside::a_switch_waiting_for_a_scene_comes_before_the_module_change_that_ends_it`.

## Amendment 35 (2026-12-14, KotOR II): a companion made from the table, and experience while a companion plays

- **Status:** Accepted, measured in original KotOR II saves. KotOR II only (`GameTraits::made_npc_gets_share`, `switch_sets_protagonist_aside`). No protocol or save-schema change.
- **Finding.** A companion's solo scenes began with her template's 0 experience at level 6, against an enemy with more than twice her hit points. And while a companion played, the main character earned nothing: the companion got all of it.
- **Evidence.** (1) A companion added by `AddAvailableNPCByTemplate` and switched to at once has exactly 80 % of the experience pool in original saves, her template's levels still untouched. (2) Companions who never joined have exactly 80 % after `SpawnAvailableNPC` made them aboard the ship. (3) A switch alone raises nobody: a droid reached by bare `SwitchPlayerCharacter` calls sits well short of 80 % of the pool (14 % to 67 %), and another added by object at 0. (4) While a companion is controlled the pool grows in full and the companion by 80 % of it (in every case 80 % of the pool's growth).
- **Rule.** 1. An NPC made by `SpawnAvailableNPC`, or by a switch when it was newly made available by template, has at least 80 % of the main character's experience. Its levels are pending, as on joining. Unlike joining (amendment 4), its own level sets no floor. 2. `SwitchPlayerCharacter` does not take over a body the same script has just destroyed, as `SpawnAvailableNPC` does not (amendment 28): that body goes first, and the NPC is made from the table (both games). 3. KotOR II: a scene's stand-in (a living copy of the NPC's template that is not the slot's creature) is not played either. The NPC of the table, with the sheet, items and experience they were left with, takes its place, and the stand-in goes. The saves show it: such a companion keeps her experience through a scene where a stand-in of her template waits. The exact spot is provisional. KotOR I still plays the copy (amendment 15). 4. Experience the player earns while the main character is set aside goes to the main character in full, and at 80 % to the companion who plays and to any member.
- **Not chosen.** Raising at every switch: the saves contradict it. KotOR I keeps amendment 4 alone: its saves were not measured for this.
- **Tests.** `party_levels::a_switch_to_a_new_companion_raises_it_and_the_main_character_earns_in_full_meanwhile_cp_9`, `the_companion_of_the_table_takes_the_place_of_a_stand_in`, `kotor_two_raises_a_companion_spawned_from_the_table_and_kotor_one_does_not_cp_9`.

## Amendment 36 (2026-12-14, KotOR II): the main character set aside still has a place

- **Status:** Accepted. KotOR II only (amendment 23). No protocol change. One new saved field, `switched.aside`, left out when empty.
- **Finding.** A rescue scene begins with a companion: an area script keeps the entering object, switches to that companion, then makes a second companion at the entering object's location. Amendment 23 takes the main character's creature out at the switch, so the location was invalid, the second companion was never made, and the first met the fight alone. The original saves have both there.
- **Rule.** While the switch lasts in the module it was made in, `GetLocation`, `GetPosition` and `GetFacing` of the handle the main character had answer the spot where they were set aside. Everything else about that handle stays as for one that no longer exists (`GetIsObjectValid` is false). How the original treats the handle is not known.
- **Test.** `party_levels::the_handle_of_the_main_character_set_aside_still_has_a_place`.

## Amendment 37 (2026-12-14, KotOR II): the companion who played is never lost at the switch back

- **Status:** Accepted (a fault in amendment 22's build). Both games. No protocol or save-schema change.
- **Finding.** `SwitchPlayerCharacter(-1)` made the companion again from the kit of its slot's template. A module has the kits of the templates its scripts name, so for a companion who joined by object (`AddAvailableNPCByObject`, as one companion does) there may be none. Then nobody was made, and what they were was dropped. A companion won a fight at level 11, and was made next time from their template: level 3, 24 hit points, no weapon.
- **Rule.** The companion goes to the bench as the player leaves them (amendments 10 and 11) and stands beside the main character from there, with sheet, wounds and worn items. One whose slot was removed before the switch back goes, as before.
- **Saves.** A save in which this already happened keeps the template's companion.
- **Test.** `party_levels::a_companion_added_by_object_is_kept_by_the_switch_back`.

## Amendment 38 (2026-12-14, KotOR II): a visitor's tag and looks do not stay on a kept module's player creature

- **Status:** Accepted (a fault in amendment 22's build, of the kind amendment 30 fixed). Both games; found in KotOR II. No protocol or save-schema change.
- **Finding.** A companion leaves a module as the player creature. The main character comes there next. The body took their script record, which has no tag, while the index of tags still listed it under the companion's. `GetObjectByTag` with the companion's tag then found whoever led, so the script that adds the companion to the party offered the leader, was refused, and the others went on without the companion.
- **Rule.** Whoever arrives in a kept module brings their own tag and looks to its player creature, switched or not. The main character has no tag, and no tag finds them.
- **Saves.** A save made after the fault keeps the stale entry until that module is entered again.
- **Test.** `party_switch_across::the_tag_a_switched_character_left_does_not_stay_on_the_player_creature`.

## Amendment 39 (2026-12-14, KotOR II): a companion who was played is an ordinary creature again

- **Status:** Accepted (a fault in amendment 22's build). Both games; found in KotOR II. No protocol or save-schema change.
- **Finding.** A switched character who crosses a module does so in the body of the player creature, whose kind is `Player`. Benched and made again, or left standing when a script switched on to another companion, they kept that kind. `AddPartyMember` refuses what is not a creature, so the companion could not join those who board a ship; a trap, an encounter or their death would have counted them as the player.
- **Rule.** A companion made from the bench, and one a switch between companions leaves behind, has the kind `Creature`.
- **Saves.** One benched with the wrong kind is put right when made.
- **Test.** `party_switch_across::a_companion_who_crossed_a_module_as_the_player_can_join_the_party`.

## Amendment 40 (2026-12-14, KotOR II): after a switch back the companion and their followers wait at the table

- **Status:** Accepted, inferred from the content; not seen in the running game. KotOR II only (`GameTraits::switch_sets_protagonist_aside`). Supersedes, for KotOR II, the creature beside the main character of amendments 22 and 23. No protocol or save-schema change.
- **Finding.** An area is entered with a companion in the lead and others behind. The area script switches back to the main character, who is held elsewhere; when the talk is over it puts them at the start of the party's way, switches to the first companion and makes the second there with `SpawnAvailableNPC`. Both were still standing in the locked area they came in by. The switch then played the first in the hall, and `SpawnAvailableNPC` answered with the body that stood there, so there was no way on.
- **Evidence.** Every KotOR II script that goes on in the module after a switch back and wants the companion makes them again first: the end of a companion's errand, a rescue (both companions), and two companion fights. None looks for a body left behind. Companions who were no part of the played party are found by their tag.
- **Rule.** `SwitchPlayerCharacter(-1)` sends the companion who was played, and the members who followed them, to the table as they are. Those who were in the main character's party in the same module are members again, as in amendment 23.
- **Tests.** `party_switch_aside::the_companion_and_their_followers_go_to_the_table_after_minus_one`; `party_levels::a_companion_added_by_object_is_kept_by_the_switch_back` (made again from the table).

## Amendment 41 (2026-12-14, KotOR II): `GetNPCSelectability` tells who is in the party and who never joined

- **Status:** Accepted from KotOR II's own script header, which the scripts agree with. KotOR II only (`GameTraits::selectability_tells_membership`, `specs/games.md`). No protocol or save-schema change.
- **Finding.** The routine answered the flag of `SetNPCSelectability` in both games, and 0 for an NPC the table does not have. KotOR II's header defines the answer as 1 for a member of the party, 0 for an NPC who can be picked and -1 for one who is not in the party at all. With ours, a companion who never joined counted as available, and one who waited aboard as a member.
- **Evidence.** The choice of the team for a tomb offers an NPC at 0 or more; the area script of a camp acts on 1; the ship's own script places everyone who is not -1; the ship's scenes between companions ask for 1 or 0. The bot was offered a companion who had never joined, chose her, and the switch to her did nothing: the main character led the team that should have gone without them.
- **Rule.** KotOR II: 1 for a member of the party (the companion who is played counts), 0 for any other NPC in the table, -1 for the rest. KotOR I keeps the flag.
- **Provisional.** An NPC in the table whose flag a script has turned off answers 0. The header does not say.
- **Test.** `party_switch_aside::selectability_tells_who_is_in_the_party_and_who_never_joined`.

## Amendment 42 (2026-12-14, KotOR II): an original save's waiting companions are kept

- **Status:** Accepted. Both games. Only worlds started from an original save. No protocol or save-schema change.
- **Finding.** A save start built the members of the party from their `AVAILNPCn` creatures (decision 5) and counted the rest as not applied. Their slots were available with nobody to make: a saved creature names no template, so `SpawnAvailableNPC` refused and the party screen could not bring them. A scripted scene makes a companion that way and gives them the conversation that moves the story on; without them it stopped.
- **Rule.** The creature of every available companion who is no member is built like a member's, then goes to the bench (amendment 10) as the save holds them, after everything the save says of a creature is applied. They stand in no module until a script or the party screen makes them. One whose tag the saved module already holds is that creature: the slot points at it and there is no second copy. A slot that is not available stays out.
- **Takes precedence** over a template named for the slot (amendment 5): the save's creature is the companion.
- **Tests.** `party_save::a_saved_companion_who_waits_can_be_spawned_as_the_save_holds_them`, `party_save::a_waiting_companion_of_a_slot_that_is_not_available_stays_out`.

## Amendment 43 (2026-12-14, KotOR II): companions added after the switch was asked for stay

- **Status:** Accepted from the content. KotOR II only in effect (amendment 40 is). Saved state: one additive field, left out while empty; no protocol bump.
- **Finding.** When a companion's errand ends, a line of the conversation runs one function: `SwitchPlayerCharacter(-1)`, then `AddPartyMember` for two companions. The switch waits for the talk to end, so it came after the joins, and amendment 40 sent the two to the table as followers of that companion. The main character went on alone, into the attack that follows.
- **Evidence.** The other scripts read that do both (three other scenes) also ask for the switch first and add the members after it.
- **Rule.** A companion added to the party while a switch waits belongs to the party there is after it. `PartyState::joined_for_switch` keeps their NPC ids until the switch is done or cancelled. Who followed the companion before it was asked for goes to the table as before.
- **Test.** `party_switch_aside::companions_added_after_the_switch_was_asked_for_stay_in_the_party`.

## Amendment 44 (2026-12-14, KotOR II): who joins while a companion plays takes the main character's faction

- **Status:** Accepted. KotOR II only in effect. No protocol or save-schema change. Amends amendment 2.
- **Finding.** A creature that joins takes the player's faction, read from the module's player creature. While the main character is set aside (amendment 23) that is the companion who plays, here a droid still in the neutral faction of its template. Two companions who joined in that moment became neutral, kept it after the switch back and into every later module, and neither fought nor were fought.
- **Rule.** While the main character is set aside, the faction is the main character's, from the snapshot.
- **Open.** The companion who is switched to keeps their own faction where they were no member before. KotOR I's path (amendment 15) does give them the player's. Nothing observed decides it for KotOR II.
- **Test.** `party_switch_aside::companions_added_after_the_switch_was_asked_for_stay_in_the_party` (the faction check).

## Amendment 45 (2026-12-14, KotOR II): the player's alignment is kept for the scripts

- **Status:** Accepted from the original saves and the content; behaviour descriptions name the writes (medium). KotOR II only (`GameTraits::alignment_story`, `specs/games.md`). Saved state: one additive field, left out while false; no protocol bump.
- **Finding.** KotOR II's engine keeps the player's alignment in a global number and adds up the shifts towards each side in two others. No script writes them. Ours never did (open until now), so every conversation that asks for the alignment read 0, the darkest there is, and the scene that announces a companion never played: the companion never joined, in any game.
- **Evidence.** In original saves the first number is the player's alignment in every one saved with the main character played. The totals take each shift as it was asked for, also with the alignment at its maximum already, and stay at their cap to the end. The number is 50 in the first module, before any shift. The header of the notice's script says who runs it: the engine, when the player closes the notice of a shift. No content file names it.
- **Rule.** `AdjustAlignment` on the main character, unless `bDontModifyNPCs` is set: the number is the new alignment, the total of the side grows by the magnitude of the shift, up to 127. On the first tick of free play after it the script runs once, with the leader as `OBJECT_SELF`. A new game starts with the main character's alignment in the number. `SetGoodEvilValue` writes none of them.
- **Provisional.** Several shifts before the player is free again are one notice. Whether the notice waits for the end of a fight is not known; the script does nothing in one.
- **Not repaired.** A save made before this holds 0 in all three until the next shift.
- **Tests.** `k2_alignment_story::` (four), `party::alignment_story::tests::a_total_grows_by_the_shift_and_stays_at_its_end`.

## Amendment 46 (2026-12-14, KotOR II): a fallen companion a scene takes away is kept

**Status:** accepted. It replaces one sentence of amendment 11.

- **Finding.** A companion lay fallen when a script took the party away. The script takes the members out of the party and destroys their bodies. Amendment 11 benched nobody who was dead and left the next spawn to the kit. The module entered had no kit for them, so neither the script nor the party screen could make her: the companion stayed in the party table, could be picked, and never came. Where there is a kit, as in KotOR I, the companion came back without their levels and gear.
- **Decision.** A companion who holds a slot is benched when destroyed, fallen or not, and whoever is benched while fallen is kept with the hit points a member gets up with after a fight (`REVIVE_HIT_POINTS`). A companion who dies in the story loses the slot by script (`RemoveAvailableNPC`), and with it the bench.
- **Both games.** The rule is the engine's.
- **Saves.** No field is added. A save in which the companion is already lost is not repaired.
- **Tests.** `party_bench::a_fallen_companion_a_scene_takes_away_is_kept`. The test of amendment 11's sentence checked nothing: its creature had no maximum hit points, so it never counted as dead. What is left of it is `the_screen_benches_once`.
- **Alternatives rejected.** *Bring the kits of the party table into every module:* the companion would come back at the template's level.

## Amendment 47 (2026-12-14, KotOR II): a fallen puppet gets up

**Status:** accepted, PROVISIONAL (no behaviour description says what happens to a puppet that falls).

- **Finding.** A companion's remote fell in a fight and stayed at no hit points for good: the revival after a fight looks at party members only, and a puppet is none. Its snapshot was stored that way. In a later module an enter script spawns the remote from the snapshot, puts it in a party slot, destroys the body and makes the player play it. Amendment 11 benched no dead body, so there was nobody to switch to: the main character ran the remote's errand. With amendment 46 the remote was played, with one hit point.
- **Decision.** An active puppet that lies fallen gets up with the party (the same rule and hit points). A puppet made from a snapshot that was stored while fallen stands up too, which also helps the saves made before this.
- **Evidence.** Original saves hold the remote's record with 101 to 150 of its 150 hit points, never less: its wounds are kept and it is never stored fallen.
- **Saves.** No field is added.
- **Tests.** `k2_puppets::a_fallen_puppet_gets_up_after_the_fight`, `a_puppet_stored_while_fallen_comes_back_standing`.

## Amendment 48 (2026-12-14): the world says who a companion is

**Status:** accepted.

- **Finding.** A slot keeps its template's name, and a frontend read the companion's name, portrait and body from that template's file. Some templates are only in the archive of the module that adds the companion, so in any other module the file is not found.
- **Decision.** `World::companion_first_name` and `World::companion_body` answer for a party-table slot in any module, as `companion_alignment` does: the creature that stands for it, else the bench, else the spawn kit, which travels with the party. The adapter asks them for the name first, and for the portrait and body when the template has no file or names no portrait.
- **Contracts.** No protocol type and no saved field changes.
- **Alternatives rejected.** *Search every module's archive for the template:* several modules may hold different templates of one name, and the companion may have changed since.
- **Tests.** `party_bench::a_companion_is_named_without_the_template_file`.

## Amendment 49 (2026-12-15, KotOR II): the main character's level is kept for the scripts

- **Status:** Accepted from the original saves and the content. KotOR II only (`GameTraits::level_global`, `specs/games.md`). No protocol or save-schema change: it is a global number the content declares.
- **Finding.** The content declares a global number `G_PC_LEVEL`. 182 scripts of the 3,945 that could be read ask for it (what stores stock, quest rewards, treasure, which enemies appear, whether a tomb is ready), and none writes it. Ours stayed at 0 for the whole game.
- **Evidence.** In original saves it rises from 1 to 31. In 253 of 255 it is the sum of the class levels the main character has taken: not the level their experience would allow (up to three more in those saves), and, while a companion is played in their place, not the companion's. In the other two it is one more, with a level waiting.
- **Rule.** A new game starts with the main character's level in the number; each level they take writes it. While the main character is set aside (amendment 23) nothing does.
- **Provisional.** The two saves one ahead: perhaps the original writes it when the level-up screen opens. No known content can tell the difference for longer than that screen.
- **Not repaired.** A save made before this holds 0 until the main character's next level.
- **Tests.** `k2_level_global::` (four).

## Amendment 50 (2026-12-15, KotOR II): no companion waits at the table as an enemy

- **Status:** Accepted from original saves. Both games. No protocol or save-schema change.
- **Finding.** A scripted scene makes the companions from the party table, turns them hostile with `ChangeToStandardFaction` and destroys them when it ends. The bench (amendment 10) kept them as they stood, faction included. From then on every companion made from the table was an enemy: aboard the ship the crew attacked the main character.
- **Evidence.** Of 539 companion records in original saves made after that module, 523 have the player's faction and 16 the neutral one of a template. None of the companions on 227 visits to the ship is hostile.
- **Rule.** A companion who goes to the bench hostile to the main character is kept with the main character's faction. The creature that stands in the module is not changed.
- **Provisional.** Whether the original writes a destroyed companion back to the table at all. If not, what a scene does to their hit points and effects is lost too; ours keeps it.
- **Not repaired.** A save that already holds hostile companions keeps them. A member made hostile while in the party is not covered here (see amendment 51).
- **Test.** `k2_party_base::no_companion_waits_at_the_table_as_an_enemy`.

## Amendment 51 (2026-12-15): inside the party nobody is an enemy

- **Status:** Accepted, both games. No protocol, save-schema or tick-model change.
- **Finding.** A KotOR II conversation turns a companion hostile by their tag and orders them at the main character. With them in the party, ours fought its own leader, also in the next area, and the game could not go on.
- **Rule.**
  1. A script's faction is written to a member as before, and `GetStandardFaction` answers it.
  2. Two members of the party are friends, reputation 100, whatever their factions. Towards everybody else a member stands in the player's faction. A scripted attack on the main character is therefore refused, as any on a friend (ADR-0024 amendment 21).
  3. The member takes the player's faction again when the party arrives in an area.
  4. Out of the party the faction counts again. Whoever sees a new enemy through it is told, as after a change of faction.
- **The bench (amendment 50)** reads the factions themselves, since a member is nobody's enemy.
- **Not done.** The original also rewrites the faction on loading a save. Ours restores what was saved, so that a run goes on the same; rule 2 hides the difference until the member leaves.
- **Saves.** One with a member already hostile is right as soon as it is loaded.
- **Tests.** `party_side::a_member_a_script_makes_hostile_stays_a_friend_of_the_party`, `party_carry_ai::a_member_takes_the_players_faction_again_on_arrival`.

## Amendment 52 (2026-12-18): followers placed in a trigger enter it; scenes whoever leads stay

- **Status:** Accepted. Replaces amendment 31's "The other followers do not, as before" (triggers at arrival). No protocol or save-schema change.
- **Followers.** KotOR I: every member placed inside a trigger by an arrival now enters it, each as the entering object of its own run; the leader at placement, before the area's `OnEnter`, the followers on the first update after it (ADR-0012 amendment 40, from a behaviour description of the original, medium confidence). The main character, when a companion leads, is a follower for what its own place in the formation lies in. KotOR II keeps amendment 31's rule, pending research (`GameTraits::followers_enter_at_arrival` false): followers count as inside and enter only by walking in, because arriving at `004ebo` with a companion leading put the main character inside the exit trigger `tr_leave_ehawk`, which took the party straight to `601dan`. The leader's enters run before the area's `OnEnter` in both games.
- **Kept as a Cotoroid rule.** Amendments 32 and 33 stay (decision of 2026-12-17): the main character enters a scene trigger with the companion that leads, also at the arrival point (with the leader, before the area's `OnEnter`), `GetIsPC` answers true for it in the area's and the module's entry runs, and it takes the lead when a scene starts with the leading companion. A behaviour description says the original differs: there `GetIsPC` is true only for the controlled creature, and in KotOR II a small arrival-point trigger that compares the entering creature with `GetFirstPC` loses its scene when a companion leads unless the main character stands inside it (low confidence). Cotoroid keeps the scenes on purpose.
- **Tests.** `party::members_placed_in_a_trigger_at_an_arrival_enter_it_after_the_leader_and_the_area`, `party::a_leading_companion_arrives_at_the_arrival_point`; amendment 32's and 33's tests are unchanged.
