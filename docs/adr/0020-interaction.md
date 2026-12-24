<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0020: Interaction, `Affordances` and protocol v7

- **Title:** The `Interact` command, the approach-and-act action on the leader's queue, door and container open state, the `Affordances` query, and protocol v7
- **Status:** Accepted (2026-10-22; the click rules are provisional). Amended 2026-10-23 by ADR-0022: `Interact` refuses a hostile (`CannotInteract(Hostile)`; it is attacked with `Attack`) and a dead creature (`Dead`); a `Replace` keeps a committed combat round to its end; the approach is one function shared with the attack action; an `Affordance` whose default action is `Attack` carries the `Attack` command's reject reason. Amended 2026-10-23 by ADR-0025: the container act records the contents as ids and counts, so "containers open without an inventory" no longer holds. Amended 2026-10-23 by ADR-0030 (protocol v11): a locked door or placeable lists Security and Bash as extra actions of its `Affordance`; `Interact` gains the act `Security` and, for a named key, opens the lock before its act; `DefaultAction::Security`, `Unavailable::NotLocked`, `InteractEffect::{Unlocked, PickFailed}`.
- **Date:** 2026-10-22
- **Amends (the amendment text is written here and pointed to from those ADRs' status lines):** ADR-0013 (the first queued command: its result carries an action id; its row of the paused-command table, which is built as `CoreCommand::admissible_while_paused`), ADR-0016 (decision 5, `Affordances`, is built), ADR-0012 sections 5 and 10 (a new action kind on the queues; door and container state in the save contract), ADR-0010 (protocol v7). **Amended by ADR-0023:** decision 3's `LinkedToModule` door is a `Transition` (protocol v8) when the world has a module source, and keeps `TransitionNotBuilt` when it has none. Builds on ADR-0014 (validation, contexts, locks), ADR-0015 (locomotion, the steer cancel rule), ADR-0018 (the conversation start path).
- **Spec:** `specs/interaction.md` (the rules, the reference survey, the register ids).

## Context

In the original there is no click-to-move, and clicking an interactive object makes the leader walk up to it and act [High] (original play). ADR-0013 decision 10 makes that approach part of the action, not a `MoveIntent`; ADR-0016 decision 5 defines `Affordances { actor }`, the set a frontend may narrow but never widen; ADR-0013 decision 8 asks every new command to be issued by two input adapters with the same result. Content opens and closes doors from scripts (`ActionOpenDoor` 158 and `ActionCloseDoor` 125 K1CP call sites) and reads who used an object (`GetLastUsedBy` 74). The references (`specs/interaction.md` section 1) agree that a click queues an approach-and-act action on the leader and disagree on ranges, on what an open door or a locked placeable does, and on hook order.

## Decision

1. **The command.** `CoreCommand::Interact { actor, target, queue: QueueMode }` (`Replace` | `Append`), class `CommandClass::Interaction`. Validation, first failure wins: the ADR-0014 actor checks with the leader required (`UnknownEntity`, `NotInParty`, `NotLeader`, `NotCommandable`, `WrongContext`, `InputLocked`); `NotMovable`; `UnsupportedCommand` when the world has no action queues (scripts off); `UnknownTarget` (new); `CannotInteract(Unavailable)` (new; `NoAction`, `SelfTarget`, `NoDialogue`, `NotUseable`, `AlreadyOpen`, `TransitionNotBuilt`). The leader is required because the original moves the leader; ordering a companion to interact is a later decision. **Result:** `Accepted { action: Some(ActionId) }`, the queued action's id, taken when the result is emitted. `Replace` reports the actor's pending interactions as cancelled, clears its queue and stops its locomotion; `Append` queues behind the pending actions (the original's click replaces them, as reone and xoreos clear the leader's actions; provisional). Reachability is decided when the action reaches the front, not at validation, because the actor may be queued behind other actions and the target may move.

2. **Paused-command table row** (ADR-0013 decision 6): `Interact` with `Append` is admissible while paused; `Replace` is not. The table is built now as the one static function ADR-0013 asks for, `CoreCommand::admissible_while_paused` in `cotoroid-protocol`, with every existing command's row (`Steer`, `MoveIntent`, `Wait` and the dialogue commands: not admissible). `World::apply` still arrives with combat.

3. **Default actions.** A creature with a conversation or a dialogue hook: `Talk`. A closed door: `Open` (locked: the act fires `OnFailToOpen`); open: unavailable; `Static`: unavailable; a `LinkedToModule` transition: refused `TransitionNotBuilt` and counted. A useable placeable: `OpenContainer` with an inventory, else `Talk` with a conversation, else `Use`. `DefaultAction::Close` exists only for `ActionCloseDoor`.

4. **The action.** `Action::Interact` on the actor's queue (not committed: a steer cancels it, ADR-0015 decision 3). At the front, one step per tick: target gone → `TargetGone`; a player's interaction during a conversation → `Cancelled(Conversation)`; target no longer offers the act → `NotAvailable`; in range → act; else walk the path follower (`walk_path`) to the approach point with cause `Action(id)` (a steer ends with the new `SteerStopReason::Interaction`), or fail `Unreachable`. The approach point and the failure rules are in `specs/interaction.md` section 4. Ranges are provisional named constants: talk 4 m, door 2 m, placeable 1.5 m.

5. **The act.** The actor stops, turns at once to the target and acts: talk goes through the existing `ActionStartConversation` start path (`specs/dialogue.md` section 3), doors and containers change open state, and the target's hooks (`OnOpen`, `OnClosed`, `OnFailToOpen`, `OnUsed`; four new `ScriptHook`s) are queued due now and run in the same tick's script phase. The target records its last user, opener and closer for the "last" routines. No story hardcoding: nothing names a tag, resref or module of the game.

6. **What ends it.** The act; the target gone; unreachable; a player's `Steer`; a `MoveIntent`; `ClearAllActions`; a `Replace` interaction; a conversation starting while a player's interaction is pending. **A lock does not end it:** ADR-0014 decision 4 says a lock never cancels an approach already under way, and that accepted rule stands: a lock taken is answered by this rule (the lock refuses the next `Interact`).

7. **Events** (protocol v7): `InteractionCompleted { tick, action, actor, target, act, effect, approach_ticks, hooks }`, `InteractionFailed { tick, action, actor, target, reason: InteractionFailure }` (`TargetGone`, `Unreachable`, `NotAvailable(Unavailable)`, `Cancelled(CancelCause)`), and `OpenStateChanged { tick, entity, open, by }`. These are the interaction's outcome events; the general action lifecycle events of ADR-0015 decision 2 are still not emitted.

8. **World state and saves.** Each creature, door and placeable carries its interaction data (`Entity::interact`): the content fields read at load and the dynamic state (open, last user, last opener, last closer). The dynamic state and the queued `Action::Interact` values are serde types and part of the save contract (ADR-0012 section 10). **An open door's walkability** (amended 2026-10-23 by ADR-0015 amendment 4): a closed door blocks by its closed walkmesh and an open one does not; the open state is the input, and a mover stopped by a plain closed door opens it.

9. **`Query::Affordances { actor }`** returns `QueryResult::Affordances(Vec<Affordance>)`: every creature, door and placeable other than the actor, in the canonical order (ground distance in millimetres, then `EntityId`), with its kind, default action, distance, `in_range`, `line_of_sight: None` (the core has no line of sight yet), `hostile: None` (no factions yet), `open`, `locked`, and `unavailable`, the reason `Interact` would be refused now. The command and the query use one eligibility function (`World::validate_interact`). The query is pure (ADR-0016 decision 2).

10. **Routines:** `ActionOpenDoor`, `ActionCloseDoor`, `ActionInteractObject` (queue the action with a fixed act on `OBJECT_SELF`; a door that opens itself ignores its lock), `GetLastUsedBy`, `GetLastOpenedBy`, `GetLastClosedBy`, `GetClickingObject`, `GetIsOpen`, `GetIsDoorActionPossible`. `GetUseableFlag` is not declared in the K1 `nwscript.nss`.

11. **Protocol v7.** `QueueMode`, `DefaultAction`, `Unavailable`, `CancelCause`, `InteractionFailure`, `InteractEffect`, `Affordance`, the command, two reject reasons, a steer-stop reason, four hooks, three events, a query and its result change the wire shape, so `PROTOCOL_VERSION` is 7 (the crate's versioning rule, as for v2 to v6). Every recorded hash changes.

12. **Two adapters** (ADR-0013 decision 8): the original-style object click (`cotoroid-godot` `input::object_click`) and a modern contextual key that takes the nearest available affordance (`input::contextual_interact`) produce the same command, the same result and the same hash (`crates/cotoroid-godot/tests/interact_adapters.rs`). The Godot hover highlight is drawn only on available affordances (`input::hover_highlight`); picking the entity under the cursor is presentation.

## Consequences

- Every protocol-v6 hash changes. The synthetic replay changes only through the snapshot's version field. Module runs also change where content calls the newly implemented routines: in the first module a door opens and closes itself by script in the first seconds.
- The click-to-act loop of the original is available to the Godot frontend, the CLI and the bot through one command; the frontend computes nothing but the pick.
- Talking to a creature whose dialogue hook delegates through `ExecuteScript` fired the hook and started no conversation until `ExecuteScript` existed (seen in the first module). It exists since ADR-0012 amendment 4: the hand-off script begins the conversation.
- Containers open without an inventory (counted); attack, pick-up, unlock, bash and transitions are not built.
- Eleven behaviours are provisional, each one constant, branch or table row pinned by a test.

## Alternatives considered

- **Reachability at validation (plan the path in phase 1, as `MoveIntent` does).** Rejected: an appended interaction starts from wherever the earlier actions leave the actor, and a creature target moves; a path planned at command time would be stale, and phase 1 would plan paths for every affordance query to agree with it.
- **The approach as a separate queued `MoveTo` before an act action (KotOR.js inserts a move at the front).** Rejected: two actions with two ids for one click, and a cancel of one would leave the other; one action owns its approach.
- **A lock ends a pending approach.** Rejected: it contradicts ADR-0014 decision 4 (accepted); kept as an open question.
- **Hooks run synchronously inside the act.** Rejected: the act happens in the action phase; queuing the hooks due now runs them in the same tick's script phase with the ordinary budget and order (ADR-0012 section 3), as trigger crossings do.
- **Door open state in the snapshot.** Rejected for now: `OpenStateChanged` events and the `Affordances` entries carry it, and the snapshot stays per-frame state (ADR-0016 decision 1).

## Amendment 1 (2026-10-28): a placeable with an `OnUsed` script is used, not talked to

Decision 3 ordered a useable placeable's default action container, then conversation, then use. Content shows the order is wrong where a placeable has **both** a conversation and an `OnUsed` script: a K1CP terminal reads the party in its `OnUsed` script and starts one of two conversations itself (a cutscene when a given party member is present, the terminal's own conversation when not; the second is `ActionStartConversation(oPC, "")` run by the placeable, so the script, not the engine, starts the placeable's own talk). With decision 3 the click started the terminal's own conversation and `OnUsed` never ran, so the other branch of the terminal could not be reached.

New order: a container opens (`HasInventory`); else a placeable that has a loaded `OnUsed` script is **used** (`OnUsed` runs; the engine starts no conversation); else a placeable with a conversation talks; else it is used. `World::default_action`, the `Act::UsePlaceable` of `ActionInteractObject`/`ActionUseObject`, the affordance list and the descriptors all answer through the one function (`placeable_action`), so the cursor and the click agree. A placeable with a conversation and no `OnUsed` script (the usual shop terminal, a droid) is unchanged.

No protocol, save-schema or fingerprint change. Tests: `a_placeable_with_a_conversation_and_an_onused_script_is_used_not_talked_to`, `a_placeable_with_a_conversation_and_no_onused_script_talks` (`crates/cotoroid-core/tests/interaction.rs`).

## Amendment 2 (2026-11-15): static placeables are plot, and `Open` beats `AnimationState`

- **Status:** Accepted. A placeable with `Static` set has a `Plot` script state, forced where the object is made (module install and spawn, `static_forces_plot`), not in the spawn template, so the templates existing Cotoroid saves fingerprint are unchanged. The default of an absent `Static` to "not `Useable`" is held behind `STATIC_DEFAULTS_TO_NOT_USEABLE` (off): many content placeables carry neither field, so the default changes their prepared interaction data and every existing save would be refused; take it at the next change that breaks saves anyway, and the default action and use of it stay refused (`NotUseable`). A placeable with `Open` set starts open and ignores its `AnimationState` (`read_placed_interactable`). Script-driven opening of a static placeable (a behaviour description blocks runtime `OpenState` changes) and the walkmesh collision change on open are not built; `ActionInteractObject` keeps its "whatever its `Useable` flag" meaning.
- **Tests.** `interaction.rs`: `a_static_placeable_is_plot_and_open_overrides_the_animation_state`, `static_forces_the_plot_flag_of_a_placeable`.

## Amendment 3 (2026-12-08): a held creature offers no conversation

- **Status:** Accepted, provisional. A creature that would talk (a conversation or a dialogue hook) but that a state effect holds (`World::is_debilitated`: paralysis, stun, droid stun, sleep, horror, their cut-scene kinds, choke, push, whirlwind) has no default action: `Unavailable::Held` (protocol v43, additive). The cursor offers nothing, `Interact` is refused, and an interaction already on its way ends `NotAvailable(Held)` at the act. When the effect ends the creature talks again. Scripts are unchanged: `ActionStartConversation` with a held creature still runs, as the content's own scenes need (every content call site of `EffectParalyze` and `EffectCutSceneParalyze` that leads to a conversation starts it from the script).
- **Why.** A scripted scene removes two party members from the party and holds them with `EffectCutSceneParalyze`; the player could click them and chat. The original's rule for clicking a held creature is unknown; this rule is provisional.
- **Tests.** `a_held_creature_cannot_be_talked_to_until_the_effect_ends` (`crates/cotoroid-core/tests/interaction.rs`). A headless `Interact` with each frozen companion is rejected `CannotInteract(Held)`.

## Amendment 4 (2026-12-11): a creature in the fight offers no conversation

- **Status:** Accepted, provisional (decision 2026-12-11). A creature that would talk but is in the fight (`World::in_the_fight`) has no default action. In the fight means: in combat itself (`World::in_combat`, the `GetIsInCombat` of the core: a round in progress, or one that ended less than `IN_COMBAT_TICKS`, 480 ticks, ago), or perceiving (seeing or hearing, as its `OnPerception` does) a living creature it holds hostile that is in combat. The second part covers a friendly that a fight has just reached: its own AI joins on its next perception or heartbeat (a friendly's first round can come about 1,250 ticks after the fight turns on it; it hears the foe but does not see it), and until then it has no round of its own: `Unavailable::Fighting` (appended within protocol v46, additive; command results and affordances are not saved). The cursor offers nothing, `Interact` is refused, and an interaction already on its way ends `NotAvailable(Fighting)` at the act. Out of the fight it talks again. The decision of 2026-11-04 (interaction works in a fight) stands for everything else: terminals, placeables, doors, containers, bodies, and creatures that perceive no enemy fighting (out of range of the fight, or neutral to the foes). Scripts are unchanged: `ActionStartConversation` with a fighting creature still runs.
- **Why.** In one scene a friendly creature fights a foe beside the party; its conversation has one unconditional opening, a victory talk, which the foe's death event starts from the friendly's user-defined script. A click on the friendly during the fight opened that talk with the foe alive, and the foe's later death opened it a second time. The original's rule for clicking a friendly who is fighting is unknown.
- **Tests.** `a_friendly_in_the_fight_is_not_talked_to_but_one_standing_by_is` (`crates/cotoroid-core/tests/combat_access.rs`). Headless: an `--interact` with the friendly during the fight, before and after its first round, is rejected `CannotInteract(Fighting)`, and its conversation starts once, the tick after the foe dies.

## Amendment 5 (2026-12-12): the player does not reach across a shut door

- **Status:** Accepted, **provisional**. Both games. No protocol, save-schema or fingerprint change.
- **Finding.** Range was the only test for acting on a target. Talking has 4 m, so the player could start a conversation with somebody on the far side of a locked door. In KotOR II two officers wait just outside a locked door; talking to one through it played a scripted sequence out of order, and it never finished.
- **Rule.** An interaction of the player's does not act while a closed door other than the target lies on the straight line between the two. The actor walks on: round the door, or through it when it opens for a walker; with no way it ends `Unreachable` as before. A door one sees through does not count: `genericdoors.2da` `blocksight` 0, in both games the two portcullises and the force field, so a prisoner behind a force field is still talked to.
- **Not changed.** Scripted actions and conversations a script starts; creatures' own actions.
- **Tests.** `blocking::nobody_talks_across_a_shut_door`.

## Amendment 6 (2026-12-13): nothing is used through a force field

- **Status:** Accepted. No protocol or save-schema change.
- **Change to amendment 5.** A closed door one sees through (`blocksight` 0: a force field, a portcullis) lets a voice through and nothing else. Talking to a creature behind one works as before. Opening, using, bashing and the rest do not.
- **Kept.** A conversation does not start across a closed door one cannot see through. A behaviour description says it does within 10 m; that would bring back the scene out of order that amendment 5 was made for, so the rule stays provisional.
- **Tests.** `blocking::nobody_reaches_through_a_force_field`.

## Amendment 7 (2026-12-14): a `Static` door that leads to a module is an exit

- **Status:** Accepted from content and an original save. Both games. No protocol or save-schema change.
- **Finding.** `Static` was tested before the link, so a door with both offered nothing. In KotOR II a scripted fight unlocks and opens such a door once the enemies are gone, and it is the only way on: the story stopped there.
- **Evidence.** Three doors in KotOR II are `Static` and lead to a module. In an original save made after the fight this door is open, unlocked and still `Static`; in the next save the player is in the module it leads to.
- **Rule.** The link comes first. A lock still holds until something opens it. A `Static` door that leads nowhere offers nothing, as before.
- **Not known.** Whether the original leaves on the click or on walking into the doorway.
- **Test.** `transitions::a_static_door_that_leads_to_a_module_is_an_exit_adr0020_a7`.

## Amendment 8 (2026-12-18): a container opens before it is used

- **Status:** Accepted, both games (a behaviour description of KotOR I, medium; corrected 2026-12-19: the rule was never limited to KotOR I in the code, and a later description gives KotOR II the same clean-up of a use broken off). No protocol, tick-model or save-schema change: the open flag and `OpenStateChanged` already carry the state.
- **Was.** A container's use took effect the tick the actor was in range; the open state changed in the same tick as the contents.
- **Rule.** A closed, unlocked, useable placeable with an inventory whose model has a `close2open` clip of positive length is used in two stages. The first asks it to open (`set_open`, so the frontend plays the opening from that event) and holds the actor's `Interact` at the front of its queue for the clip's length in ticks (read headlessly from the model at load, `World::opening_ticks`); the continuation then acts: the contents are reported, `OnOpen` and `OnUsed` run. An open placeable, one without the clip and every other act are used at once as before.
- **Cancel.** A clear, a steer or a death that takes the held action ends the stage and asks an open placeable to close (`OpenStateChanged` with `open: false`, no `OnClosed`).
- **Not built.** The retained presentation speed the description restores to 1 (the core keeps none per object). Plain `OnUsed` placeables (a terminal, a switch) are not staged: opening one would change its open flag, and no description says it does.
- **Not saved.** The stage's end tick is runtime state (`InteractAction::opening_until`, `serde(skip)`): a save written during it restores a placeable that is already open and goes straight on to the use.
- **Tests.** `interaction::a_container_with_an_opening_clip_is_used_after_the_clip`, `an_open_container_is_used_without_an_opening_stage`, `cancelling_a_use_during_the_opening_stage_closes_the_container`.
