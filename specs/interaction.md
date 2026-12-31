<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Interaction: `Interact`, the approach-and-act action, and `Affordances`

Implementation: `crates/cotoroid-core/src/interact/` (`mod.rs`: eligibility, the action, the act, the query; `approach.rs`: the approach point), `crates/cotoroid-core/src/script/interact_routines.rs` (routines), `world.rs` (phase 1 wiring), `script/actions.rs` (phase 2 dispatch), `script/install.rs` (hook labels), `module.rs` (content fields).
Decision: ADR-0020 (this contract; protocol v7). Builds on ADR-0012 (queues, phases), ADR-0013 (results, the paused table, the growth rule), ADR-0014 (validation, locks, contexts), ADR-0015 (locomotion, steer cancel rule), ADR-0016 (queries), ADR-0018 (the conversation start path).
Tests: `crates/cotoroid-core/tests/interaction.rs`, `interaction_props.rs`; `crates/cotoroid-protocol` (v7 round trip, paused table); `crates/cotoroid-godot/tests/interact_adapters.rs` (two adapters).
CLI: `cotoroid-cli module run <m> --interact TICK:TARGET[:append] [--interact-trace]`, `cotoroid-cli content interact <m>`. Godot: left click on an entity, a hover ring on affordances, `module_smoke.gd --interact=T:INDEX[:append]`.

Provisional choices are marked as such where they are described.

## 1. References and evidence

Behaviour was read at the commits of `docs/UPSTREAM.md` (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`). The rules below are Cotoroid's own integer rules, not ports.

| Question | reone | KotOR.js | xoreos | Cotoroid |
|---|---|---|---|---|
| What a click does | `Module::onCreatureClick`/`onDoorClick`/`onPlaceableClick` (`object/module.cpp` L225-270): clears the leader's actions, queues an action | `onClick` of `ModuleCreature`/`ModuleDoor`/`ModulePlaceable` queues an action on the player | `Module::clickObject` (`module.cpp` L528-545): first click selects, second clears the leader's actions and queues `UseObject` | `Interact`; the original's click replaces the leader's queue |
| Talk range | 4 m (`kMaxConversationDistance`) | 4.5 m (`ActionDialogObject`) | 1 m | 4 m |
| Door range | 2 m (`kDefaultMaxObjectDistance`, `OpenDoorAction`) | 2 m (`ActionOpenDoor`) | 1 m | 2 m |
| Placeable range | none for `OnUsed`, 2 m for a container | 1.5 m (`ActionUseObject`) | 1 m | 1.5 m |
| Creature | enemy: attack; with a conversation: talk | hostile: attack; else conversation | dialogue hook, else `OnClick` | talk when it has a conversation or a dialogue hook |
| Door | transition, else open if closed; locked: `OnFailToOpen` with the actor | `use`: locked runs `OnFailToOpen` | closed: open (locked: `OnFailToOpen`); open: `OnClick`, transition or close | open; locked: `OnFailToOpen`; open door: nothing; transition refused |
| Placeable | inventory: open container; conversation: talk; else `OnUsed` | `use`: `OnUsed` always; inventory opens via the open animation | locked: nothing; inventory: open (`OnOpen`); else activate (`OnUsed`) | inventory: open (`OnOpen`, then `OnUsed`, as KotOR.js; the lock stops only the opening); `OnUsed` script: use; else conversation: talk; else use (ADR-0020 amendment 1) |
| Facing at the act | none | `setFacingObject` | `makeLookAt` while walking | turns at once at the act |
| `GetLastUsedBy`, `GetLastOpenedBy` | not implemented / the event's triggerer | stored on the object | stored on the object | stored on the object |

`nwscript.nss` (K1) declares `GetLastUsedBy`, `GetLastOpenedBy`, `GetLastClosedBy`, `GetClickingObject`, `GetIsOpen`, `ActionOpenDoor`, `ActionCloseDoor`, `ActionInteractObject`, `GetIsDoorActionPossible`, `DoDoorAction`, `ActionUnlockObject`, `ActionLockObject`. `GetUseableFlag` is not in the K1 file (it is a K2 routine), so there is nothing to bind.

Evidence (original play): the original has no click-to-move; clicking an interactive object makes the leader walk up to it (High confidence). Target cycling (Medium confidence) covers enemies, friendly NPCs, doors, containers and other interactive objects, and only visible ones.

## 2. The command

`CoreCommand::Interact { actor, target, queue: Replace | Append }`, class `Interaction`. Checked in this order; the first failure is the result:

1. actor exists (`UnknownEntity`), in the party (`NotInParty`), the leader (`NotLeader`), commandable (`NotCommandable`), the context permits `Interaction` (`WrongContext`; a conversation refuses it), no lock blocks `Interaction` (`InputLocked`) — ADR-0014 decision 3;
2. the actor can move (`NotMovable`);
3. the world has action queues, i.e. scripts run (`UnsupportedCommand` otherwise);
4. the target exists (`UnknownTarget`) and offers a default action (`CannotInteract(reason)`, section 3).

Accepted: `CommandResult { Accepted { action: Some(id) } }` with the id of the queued action (the id is taken when the result is emitted, so it is in the result). `Replace` first reports every interaction already on the actor's queue as `Cancelled(Replaced)`, clears the queue and stops the actor's locomotion (an active steer ends with `SteerStopped { Interaction }`); `Append` queues behind. Reachability is **not** checked here: the actor may be queued behind other actions, and the target may move, so the path is planned when the action reaches the front (section 4). A rejected `Interact` changes nothing (`rejected_interactions_change_nothing`).

Paused table (ADR-0013 decision 6): `Interact` with `Append` is admissible while paused, `Replace` is not. The table is `CoreCommand::admissible_while_paused` in `cotoroid-protocol`, built with this command (`paused_table_admits_only_appended_interactions`).

## 3. Default action per kind

| Kind | Default action | Unavailable |
|---|---|---|
| Creature | `Talk` when it has a `Conversation` (GIT instance, else template) or a loaded `ScriptDialogue` hook, and no state effect holds it | `NoDialogue`; `Held` while a state effect (paralysis, stun, droid stun, sleep, horror, their cut-scene kinds, choke, push, whirlwind: `World::is_debilitated`) holds a creature that would talk (ADR-0020 amendment 3); `Fighting` while the creature is in the fight (`World::in_the_fight`: in combat itself, `GetIsInCombat`, a round in progress or one that ended less than 480 ticks ago; or perceiving, seen or heard, a living creature it holds hostile that is in combat; ADR-0020 amendment 4) |
| Door | `Open` while closed (a locked door is still `Open`: the act fails to open it) | `NotUseable` (`Static` with no link to a module; a `Static` exit is a transition, ADR-0020 amendment 7), `TransitionNotBuilt` (`LinkedToModule` names a module and `LinkedToFlags` is not 0; without a module source it is refused), `AlreadyOpen` |
| Placeable | `OpenContainer` when `HasInventory`; else `Use` when it has a loaded `OnUsed` script (the script starts any conversation: ADR-0020 amendment 1); else `Talk` when it has a `Conversation`; else `Use` | `NotUseable` (`Useable` off, or `Static`) |
| The actor itself | — | `SelfTarget` |
| Any other kind (player, waypoint, trigger, sound, encounter, store, camera) | — | `NoAction` |

A door with `LinkedTo` and no module, or with a module and `LinkedToFlags` 0, is treated as an ordinary door (ADR-0023 amendment 1). A door's own `Conversation` is not used by the click. A living hostile creature's default action is `Attack` (ADR-0022, `specs/combat.md`): `Interact` refuses it (`Hostile`), and a dead creature (`Dead`), unless it is remains: a dead creature that is no party member and still holds something in its pack offers `OpenContainer` (ADR-0025 amendment 4).

## 4. The approach

The action (`Action::Interact`) is one step per tick at the front of the actor's queue (ADR-0012 phase 2):

1. The target is gone: fail `TargetGone`.
2. The interaction came from the player and a conversation is in progress: fail `Cancelled(Conversation)`. Scripted interactions (`ActionOpenDoor` and the others) are not cancelled by a conversation.
3. The target no longer offers the act (a door opened meanwhile): fail `NotAvailable(reason)`.
4. The actor is within the act's range of the target (ground distance, integer millimetres): **act** (section 5).
5. Else, while the actor's locomotion is `Path { cause: Action(this id) }`, wait (the path follower of ADR-0015 walks it in phase 3).
6. Else plan: the **approach point** is the target's position when the walkmesh locates it (snapped), else the walkable point nearest to it on the ground: the closest point of each walkable face's triangle (integer, `i128`; smallest squared distance, then lowest face index), moved toward that face's centroid in sixty-fourths until the walkmesh locates it. Fail `Unreachable` when there is no approach point, when it is itself out of range of the target, when the actor already stands on it, when the actor arrived at the same point without coming into range, when `MAX_APPROACH_PLANS` (8) paths have been planned, or when no path exists. Otherwise the path to it starts (`PathPlanned`, cause `Action(id)`, a steer of the actor ends with `SteerStopped { Interaction }`).

A moving target is followed: when the path ends out of range and the target has moved, the next step plans again (at most 8 paths). An attack or a power does not wait for the path to end: while its path is under way, when the target has moved more than half the act's range from the point the path leads to, the path is planned again to the target's new approach point (a plan that needs the target to move, so it does not count toward the 8; with no path, the old one goes on). `an_attacker_turns_after_a_target_that_moved_and_a_still_one_gets_one_plan`, ADR-0022 amendment 14. An approach takes at least one tick unless the actor starts in range (`in_range_acts_at_once_and_faces_the_target`). The player's act does not reach across a shut door that cannot be seen through (ADR-0020 amendment 5, provisional). Ranges: `TALK_RANGE_MM` 4,000, `DOOR_RANGE_MM` 2,000 (open and close), `PLACEABLE_RANGE_MM` 1,500 (use and containers; in KotOR I the actor's body radius plus 750 mm, `GameTraits::use_range_follows_body`, `World::act_range_mm`, ADR-0015 amendment 34); `ranges_are_pinned`. An actor that stands at the side of the door or placeable, as near as its personal space lets it, is in range as well (ADR-0015 amendment 26, `specs/movement.md` section 12).

## 5. The act

In the step that finds the actor in range: the actor's own path stops, the actor turns at once to face the target (a self-acting door does not turn), the action is removed, the target records the actor as its last user, then:

| Act | Effect | Hooks queued (due now, phase 5 of the same tick) |
|---|---|---|
| `Talk` | `ConversationRequested`: `ActionStartConversation(actor → target)` as at the front of a queue (`specs/dialogue.md` section 3): a creature's dialogue hook fires, else the target's own conversation is requested with the target as owner; it starts in the dialogue phase of the same tick, or is refused (`DialogueStartRefused`) | — |
| `Open`, door not locked (or the door opens itself) | `DoorOpened`, `OpenStateChanged { open: true, by }`, last opener | `OnOpen` |
| `Open`, door locked | `Locked` | `OnFailToOpen` |
| `OpenContainer` | `ContainerOpened` (counted; no inventory yet), last opener; locked: `Locked`; already open: `ContainerAlreadyOpen` | `OnOpen`, then `OnUsed`; locked: `OnFailToOpen`, then `OnUsed`; already open: `OnUsed` |
| `Use` | `Used` (the lock is not checked) | `OnUsed` |
| `Close` (`ActionCloseDoor` only) | `DoorClosed`, `OpenStateChanged { open: false }`, last closer; already closed: `Nothing` | `OnClosed` |

`InteractionCompleted { action, actor, target, act, effect, approach_ticks, hooks }` is emitted before the hooks run; `hooks` lists only hooks whose script is loaded. A closed door blocks and an open one does not (ADR-0015 amendment 4, `specs/movement.md` section 11); a mover stopped by a plain closed door opens it.

## 6. What ends it

| Cause | Result |
|---|---|
| The act | `InteractionCompleted` |
| Target destroyed or gone | `InteractionFailed { TargetGone }` (`the_target_destroyed_mid_approach_fails_target_gone`) |
| No way into range | `Unreachable` (`a_target_out_of_reach_fails_unreachable`) |
| A player's `Steer` (non-`Stop`) | `Cancelled(Steer)`; interactions are not committed (ADR-0015 decision 3) |
| A `MoveIntent` of the actor | `Cancelled(MoveIntent)` |
| `ClearAllActions` on the actor | `Cancelled(ClearAllActions)` |
| A later `Interact` with `Replace` | `Cancelled(Replaced)` |
| A conversation started while a player's interaction is pending | `Cancelled(Conversation)` |
| A lock (`NoClicksFor`) taken during the approach | **nothing**: ADR-0014 decision 4 says a lock never cancels an approach under way; the lock refuses the next `Interact` (`a_lock_taken_during_the_approach_does_not_end_it`) |

## 7. Routines

| Routine | K1CP call sites | Behaviour |
|---|---:|---|
| `ActionOpenDoor(oDoor)` | 158 | queues an interaction with act "open door" on `OBJECT_SELF`; a door that opens itself ignores its lock and fires `OnOpen` |
| `ActionCloseDoor(oDoor)` | 125 | the same, closing (`OnClosed`) |
| `GetLastUsedBy()` | 74 | `OBJECT_SELF`'s last user |
| `GetIsOpen(oObject)` | 17 | a door's or placeable's open flag |
| `GetLastOpenedBy()` | 12 | `OBJECT_SELF`'s last opener |
| `GetIsDoorActionPossible(oDoor, nAction)` | 4 | open: closed and not locked; unlock: locked; bash, ignore, knock: `FALSE`, counted (KotOR.js) |
| `ActionInteractObject(oPlaceable)` | 4 | queues the placeable's action on `OBJECT_SELF`, whatever its `Useable` flag (reone) |
| `GetLastClosedBy()` | 0 | `OBJECT_SELF`'s last closer |
| `GetClickingObject()` | 0 | `OBJECT_SELF`'s last user (KotOR.js) |

`SetLocked`/`GetLocked` (327/84 call sites) existed already; the lock flag is the script state's, and the content's value when scripts are off. Not implemented (fallback): `DoDoorAction` (5), `ActionUnlockObject` (15), `ActionLockObject` (5).

## 8. `Affordances`

`Query::Affordances { actor }` lists every creature, door and placeable other than the actor, by ground distance in millimetres then `EntityId` (ADR-0016 decision 5). Each `Affordance` has the target, its kind, its default action (or `None`), the distance, `in_range`, `line_of_sight: None` (the core has no line of sight yet), `hostile: None` (no factions yet), `open` and `locked` for doors and placeables, and `unavailable`: the reject reason `Interact` would get now. Both come from one function, `World::validate_interact`, so the set and the command agree (`affordances_agree_with_interact_on_every_object`). The query is pure. A frontend highlights only entries with `unavailable == None`, may narrow and reorder them, never widen them.

## 9. State and saves

Per entity (`Entity::interact`, serde): the content fields (conversation, `Useable`, `HasInventory`, `Static`, transition, `LinkedTo`, lock at load) and the dynamic state (open, last user, last opener, last closer). Queued interactions are `Action::Interact` in the action queues (saved with them, ADR-0012 section 10). A Cotoroid save stores both; the schema version arrives with the save writer.

## 10. Not done

Module transitions are built (ADR-0023, `specs/transitions.md`): a door with `LinkedToModule` is the default action `Transition` when the world has a module source (otherwise `TransitionNotBuilt`). Not built: attack (combat), pick-up (items), inventory (containers are counted), unlock by skill or key, bashing, line of sight, door animation time (blocking itself is built, `specs/movement.md` section 11). (`ExecuteScript` from a creature's dialogue hook is built: `specs/scheduler.md` section 14.)

## 11. Locks, Security, keys, Bash and traps (ADR-0030, protocol v11)

Sections 8 to 10 above are the `Affordances` query, the state and the gaps; this section extends all three for the player's actions on locked objects.

Implementation: `crates/cotoroid-core/src/use_actions/` (`locks.rs`: lock data, Security, key, unlock; `durability.rs`: hit points, hardness, damage and destruction of objects; `player.rs`: the commands and the extra affordances), `interact/mod.rs` (the new act and the lock step of the act), `combat/` (`AttackSource::Bash`, one call in `apply_damage`), `script/install.rs` (hook labels), `script/use_routines.rs` (`ActionUnlockObject`). Tests: `crates/cotoroid-core/tests/use_actions.rs`, `use_actions_props.rs`; `crates/cotoroid-godot/tests/action_adapters.rs`. CLI: `module run <m> --security TICK:#OBJ[:append] --bash TICK:#OBJ[:append] --lock #OBJ --action-trace --pc-skill ROW:RANKS`; `module load <m>` prints the locks and traps line.

**References.** (A later behaviour description ranks above these: fixed 20 outside combat, d20 in combat.) KotOR.js `ActionUnlockObject` walks to 1.5 m, plays an animation for 1.5 s, then `attemptUnlock`: `(WIS / 2 + Security skill + d20) - OpenLockDC >= 1` with the d20 fixed at 20, only when the lock needs no key and the skill is at least 1; a failure runs the door's `OnFailToOpen`; `use()` then opens the door. A key (`KeyRequired`, `KeyName` found by tag in the inventory) unlocks, `AutoRemoveKey` removes it. reone's `OpenLockAction` unlocks and opens a door that needs no key without any check. Both read `Hardness`; neither applies it; neither has a bash. xoreos has none of this.

**Lock data** (`Interactable::lock`): `Lockable`, `KeyRequired`, `KeyName`, `OpenLockDC`, `CloseLockDC`, `AutoRemoveKey` (instance, then template). The lock flag itself is the script state's.

**Staged use of a container (ADR-0020 amendment 8, both games).** A closed, unlocked, useable placeable with an inventory whose model has a `close2open` clip of positive length is asked to open (`OpenStateChanged`) when the actor is in range, and the use waits at the front of the actor's queue for the clip's length in ticks (`World::opening_ticks`, from the model's own timing); then the contents, `OnOpen` and `OnUsed` follow. A clear, steer or death in the wait closes the placeable again. An open container, one without the clip, a plain `OnUsed` placeable and every other act take effect at once. `a_container_with_an_opening_clip_is_used_after_the_clip`, `cancelling_a_use_during_the_opening_stage_closes_the_container`.

**Security.** The command queues `Interact` with `Act::Security` (door range 2 m, placeable 1.5 m). A door already open ends the act as `AlreadyOpen`, at the front of the queue or during the walk: no roll and no `OnFailToOpen`. One attempt: a roll plus the Security skill value of the derived view (ranks + key ability modifier + effects) against `OpenLockDC` (in KotOR II the lock's grade and the difficulty setting give the number: `GameTraits::graded_locks`, ADR-0030 amendment 26); `roll + skill >= DC` opens it; no natural rules. **The roll:** a fixed 20 outside combat, with no die opened or drawn, and one `d20` from the combat dice while the actor is in combat (`World::in_combat`, the answer of `GetIsInCombat`). No item bonus is added: a behaviour description mentions one without saying which items give it. So a lock of DC 28 opens outside combat at a Security value of 8 or more. `KeyRequired` locks refuse it; no ranks in a skill the table marks not usable untrained refuse it. A failure: effect `PickFailed`, `OnFailToOpen`; a success: `UnlockAttempted`, `LockChanged`, `OnUnlock`, then the default act (open); retries are unlimited and free. A script's `ActionUnlockObject` is the same act, except that a door or placeable acting on its own script has no skill and always succeeds (`roll: None`; ADR-0030 amendment 1).

**Key**. An `Interact` that opens a locked door, container or transition door, on an object whose `KeyName` is set, looks for an item tagged so (ignoring ASCII case) in any party member's pack: the lock opens (`UnlockAttempted { Key }`, `LockChanged`, `OnUnlock`) and the act goes on; `AutoRemoveKey` spends one unit.

**A mine on the lock** (KotOR II, `GameTraits::lock_blast`, ADR-0030 amendment 27; `use_actions/blast.rs`). `AttachMine { actor, item, target }` is refused as `NotLockable`, `NotLocked` or `KeyRequired` (the lock), then `WrongItem`, `AlreadyMined` or `Untrained` (the mine). It queues a Demolitions action with Security's reach and the 2 s of Set Mine, then one check against `setdc` + the difficulty setting, at least 1: success attaches and spends the mine, up to ten under keeps it, more sets it off where the actor stands. 180 ticks later `20 + Demolitions / 2 (container: / 20) + strength >= unlock_dc` unlocks the object and runs `OnUnlock`; a door opens 60 ticks after that and runs `OnOpen`. No experience; `NotBlastable` is not read.

**Bash**. An attack on a locked, non-static, non-plot door or placeable with `HP`/`CurrentHP`: the ADR-0022 rounds against defence 0 (only a 1 misses, unless penalties take the roll below 0) with the weapon the leader holds, each hit `damage - Hardness` (at least 0; in KotOR II any lightsaber ignores a door's hardness: `GameTraits::lightsabers_cut_doors`). A hit with a door-cutting weapon takes every hit point of a door or placeable, and one marked `Min1HP` keeps its last hit point; `Damaged` reports it, `OnDamaged` fires while it stands; at 0 hit points the object is destroyed: `Died`, `OnDeath`, and it cannot be bashed again. A placeable is unlocked and open. A door keeps its lock (ADR-0030 amendment 28): one with a link (`LinkedToModule` or `LinkedTo`) is open and cannot be closed or locked again, one without is removed (`EntityDestroyed`). Script damage effects do nothing to an object (counted). A bash ends `NoLongerBashable` if the lock opens meanwhile.

**`Affordances`.** A locked, non-static door or placeable lists `extra: [Security, Bash]` (in KotOR II also `AttachMine { item, opens }` when the party has a mine: the weakest that opens the lock, else the strongest the actor can attach) with the reason each command would be refused now (`NotLockable`, `NotLocked`, `KeyRequired`, `Untrained`, `Plot`, `Unbreakable`, `Destroyed`); the default action is unchanged.

**State.** `Interactable::{lock, durability, last_unlocked_by}` are serde with `#[serde(default)]`; the queued `Act::Security` and `AttackSource::Bash` are in the action queues; nothing else is stored.

**Traps**. The module load counts `TrapFlag` by kind (door, placeable, trigger): none in the first modules of either game. Triggering, detection, disarming and mines are not built.

**Not done.** `ActionLockObject` (5 K1CP call sites), `GetLock*` and `GetLastLocked`/`GetLastUnlocked` (0 sites), locking a door by the player, the unlock animation time, security-spike items, traps, the lock's `CloseLockDC`.

## 12. Interaction in a fight (decision, 2026-11-04: terminals and similar objects stay usable during combat)

A player in a fight can use whatever a player could use out of one. **The core has no rule against it.** Only stealth and rest refuse for being in combat (`specs/survival.md`); `Interact`, `Security`, `Bash`, `TakeItem`, `TakeAll`, `PutItem` and the conversation commands do not look at `in_combat`, and they are in the paused table (ADR-0013 decision 6). What the fight changes is what runs beside the interaction:

| Kind | In a fight | Test (`crates/cotoroid-core/tests/combat_access.rs`) |
|---|---|---|
| Terminal (a placeable whose `OnUsed` starts a conversation) | `Use`, then the conversation; the hostile stands down during it (ADR-0018 amendment 46) | `a_terminal_is_used_in_combat_and_the_hostile_stands_down_during_its_conversation` |
| Placeable with its own conversation | `Talk` | `a_placeable_with_its_own_conversation_talks_in_combat` |
| Plain useable placeable | `Use`, its `OnUsed` runs | `a_plain_useable_placeable_runs_its_script_in_combat` |
| Door, locked door | `Open`; locked: `OnFailToOpen` | `a_door_is_opened_in_combat`, `a_locked_door_fails_to_open_in_combat_as_it_does_out_of_it` |
| Container | opens, `TakeAll` is accepted | `a_container_is_opened_and_emptied_in_combat` |
| Body that holds something | opens as a container | `a_body_is_looted_in_combat` |
| Creature with a conversation that perceives no enemy fighting | `Talk` | `a_friendly_creature_is_talked_to_in_combat` |
| Creature with a conversation in the fight (fighting, or perceiving an enemy fight) | refused `Fighting` until it is out of the fight (ADR-0020 amendment 4) | `a_friendly_in_the_fight_is_not_talked_to_but_one_standing_by_is` |
| Living hostile | still refused `Hostile`: the click is an `Attack` | `a_hostile_is_still_refused_by_interact_in_combat` |

- **The current attack.** An `Interact` with `Replace` replaces it: the attack ends `Cancelled(Replaced)` when its committed round releases (ADR-0047 decision 3, the clip's end; the longest wait over every phase of the synthetic round is its swing, 90 ticks, `a_click_waits_for_the_swing_in_progress_and_no_longer`), the queued orders are dropped and reported `OrderDropped` (ADR-0047 "Clearing"), and nothing starts the next attack by itself: the leader stands idle after the act while the others fight (`an_interaction_replaces_the_current_attack_in_combat`). An `Append` waits behind an attack that lasts until its target is dead (`an_appended_interaction_waits_behind_the_attack`).
- **Damage.** A hit on the leader walking to the object does not end the approach: nothing in the core cancels an interaction for damage, only a steer, a move, a clear, a replace, a conversation or the actor's death (section 6; `walking_to_a_terminal_under_fire_is_not_interrupted_by_damage`). In a conformance run (attack a guardian droid, then `Interact` with a terminal 13 m away) the leader reaches it in 130 to 800 ticks with the droid hitting on the way.
- **The conversation.** A conversation that starts in a fight holds the enemies back until it ends (ADR-0018 amendment 46): the context becomes `Conversation`, the leader's own attack ends `Cancelled(Conversation)` (`specs/combat.md`), and every hostile creature of the area loses its attack and its queue at every tick. Afterwards its own scripts make it attack again.
- **A companion leads.** The conversation starts the same, with the leader as listener (`a_terminal_with_a_companion_leading_starts_its_conversation`; ADR-0018 amendment 11: a terminal does not fire the leader's `OnDialog` hook). A bark in progress gives way (`a_running_bark_does_not_refuse_a_terminal_conversation`).

Frontend (`frontends/godot/scripts/`): nothing there looks at the fight either. A click is `click_entity` → `world.interact(index)` → `click_command` (`Attack` for a hostile, `Interact` for the rest) with the core's `Affordances`; the hover halo needs only `is_affordance`; `_fight_on()` of `combat_hud.gd` decides the bar's fade and nothing else; a conversation hides the HUD (`blocked_of`) and holds no clock. What a player meets is the HUD's own panels: a click on a frame, the bar or a quick tile is theirs and never reaches the world, so an object behind them cannot be clicked. `smoke/combat_access.tscn` pushes a real left click through the viewport (`godot_headless_k1cp_terminals_and_party_members_are_clicked_in_a_fight`).

**Party members are looked through in a fight** (decision, 2026-12-17). While any party member is in combat, a member the party cannot attack (the leader or a follower) takes no click, no hover and no soft target, and does not hide anything from the soft target: the ray goes on to what is behind. In neither game has a click on a member a use in a fight: talk is refused with anyone in the fight (above); the helpful powers of `spells.2da` that are not personal (KotOR I: Cure, Heal and the two conversation powers; KotOR II: those, Master Heal, Battle Meditation for the party, and the tricks and confusions, which are aimed at foes) are cast on the caster and spread from there; a medpac or shield goes on its user only (ADR-0028 amendment of 2026-11-26). Two exceptions keep a member a target: a member made hostile (`is_attackable`), and every member while a friendly item is armed for one of them (`friend_item`). Out of a fight nothing changes, so a companion is still clicked to talk. Test: `godot_headless_k1cp_terminals_and_party_members_are_clicked_in_a_fight` (`--members` of `smoke/combat_access.tscn`).
