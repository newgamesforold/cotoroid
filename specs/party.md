<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# The party (ADR-0027)

How the core holds the party, who leads, how members follow, how they cross a module transition and how an original save fills the party. The code is `crates/cotoroid-core/src/party/` (`mod.rs`, `ops.rs`, `follow.rs`, `carry.rs`, `saved.rs`, `selection.rs`, `spawn.rs`), `module/party_kits.rs` and `script/party_routines.rs`; the roster and leader live in `control.rs` (ADR-0014).

## 1. References

| Question | reone | KotorJS | xoreos | Cotoroid |
|---|---|---|---|---|
| Active members | a party of up to three with a leader | `PartyManager` keeps the current members, `PT_MEMBERS` on save | `partycontroller.cpp` | at most three, the player included |
| Follow distance | 5.0 | 5 with a 1.5 offset | 1.0 | stop 2.0 m, start 3.5 m, formation 2.5 m behind |
| Member AI | scripts | scripts | runs the content's master AI script on members each round | content's own scripts; the core only supplies the follow default |
| Saved members | n/a | `AVAILNPCn.utc` per companion | n/a | the member is built from its `AVAILNPCn` creature (decision 6) |

These are reports of the references, not observations of the original.

## 2. Data

| File | Label | Meaning | Used as |
|---|---|---|---|
| `PARTYTABLE.res` | `PT_MEMBERS[].PT_MEMBER_ID` | NPC id (slot) of an active member | the member's NPC id |
| | `PT_MEMBERS[].PT_IS_LEADER` | the member leads | leader when `PT_CONTROLLED_NP` is absent |
| | `PT_AVAIL_NPCS[]` (`PT_NPC_AVAIL`, `PT_NPC_SELECT`) | slot `i` is available / selectable | the table's slots |
| | `PT_CONTROLLED_NP` | -1 the player, else a slot | the leader |
| | `PT_SOLOMODE` | solo mode | `ControlState` |
| | `PT_AISTATE`, `PT_FOLLOWSTATE` | numbers | kept |
| `SAVEGAME.sav` | `AVAILNPCn.utc` | the companion's full creature struct | the member's creature |

## 3. Rules

| Question | Rule |
|---|---|
| Size | the player and at most two others |
| NPC ids | `0..=31`; `AddPartyMember` makes a missing slot |
| `RemovePartyMember` | leaves the roster; the creature stays in the world; the slot stays |
| `GetPartyMemberByIndex(n)` | 0 is the leader, then join order; past the end `OBJECT_INVALID` |
| `SetLeader` | exists, in party, alive, world context; not lock-blocked; allowed while paused |
| Leader dies | the first living member in join order leads (`Succession`) |
| Leader leaves or is destroyed | the roster's first member leads |
| Follow | no queued action, alive, commandable, not solo, no conversation |
| Follow geometry | start beyond 3.5 m; formation point 2.5 m behind, 1.2 m aside; replan every 30 ticks; stop within 2.0 m |
| Main character with a leading companion | enters scene triggers with the leader; passes for the controlled creature in the entry scripts of areas and modules (ADR-0027 am. 32) |
| Scene with a leading companion | an entry script that starts a conversation with the companion that leads: the main character takes its place and the lead (ADR-0027 am. 33) |
| Transition | members are taken out, put in next to the player with new handles; scripts' programs merged; queues dropped and every member arrives commandable (ADR-0027 am. 19), as does one benched |
| `SpawnAvailableNPC` | made from its template's spawn kit at the location, not joined; `OBJECT_INVALID` without a kit (section 8) |
| `ShowPartySelectionGUI` | opens the party selection screen (section 8) |
| `ActionFollowLeader` | completes at once, counted |
| Saved member | built from `AVAILNPCn`; same-tag GIT creature is the member; items not applied |
| Saved companion at the table (available, no member) | built from `AVAILNPCn` and benched as the save holds them; a same-tag GIT creature is theirs (ADR-0027 amendment 42) |

## 4. Tick order

The party phase runs between the action phase and movement (ADR-0027 decision 4): succession first, then each non-leader member in join order. It does nothing for a party of one. A follow path is a normal path (`Locomotion::Path`, cause `Follow`) walked by the movement phase.

## 5. Routines (`script/party_routines.rs`)

`SetPartyLeader`, `GetPartyMemberCount`, `AddPartyMember`, `RemovePartyMember`, `IsObjectPartyMember`, `GetPartyMemberByIndex`, `AddAvailableNPCByObject`, `RemoveAvailableNPC`, `IsAvailableCreature`, `AddAvailableNPCByTemplate`, `SpawnAvailableNPC`, `IsNPCPartyMember`, `SetAvailableNPCId`, `SetNPCSelectability`, `GetNPCSelectability`, `ShowPartySelectionGUI`, `ActionFollowLeader`, `GetSoloMode`, `SetSoloMode`. Signatures are the K1 `nwscript.nss` ones. `AddToParty` and `RemoveFromParty` stay fallbacks. `GetNPCSelectability` answers differently in KotOR II: 1 for a member, 0 for an NPC in the table, -1 for one who is not (`GameTraits::selectability_tells_membership`, ADR-0027 am. 41).

## 6. Protocol v9

`CoreCommand::SetLeader`, `CommandClass::Party`, `CoreEvent::{LeaderChanged, PartyMemberJoined, PartyMemberLeft, SoloModeChanged}`, `Query::Party`, `QueryResult::Party(PartyView)`.

## 7. Tests

`crates/cotoroid-core/tests/party.rs` (routines through `Ncs::assemble`, membership and refusals, the leader switch, solo mode, following round a wall, held follows, transitions, a conversation), `party_save.rs` (a party read from a synthetic save), `party_props.rs` (a proptest over random add, remove, leader, solo, death and transition sequences), unit tests in `party/follow.rs`; the headless Godot hash and the Tab key in `crates/cotoroid-godot/tests/godot_smoke.rs`.

## 8. The party selection screen and spawning from a template (ADR-0027 amendment 1)

### 8.1 References

| Question | reone (`gui/partyselect.cpp`) | KotorJS (`MenuPartySelection.ts`) | Cotoroid |
|---|---|---|---|
| Arguments | exit script, two force arguments (read as flags: a bug), K2's allow-cancel | exit script, two NPC ids (`-1` none) | exit script, two NPC ids (negative: none); K1 has no allow-cancel |
| Forced NPCs | added when the screen opens, not removable | added when it opens, the accept button is hidden for them | always in the pick; `ForcedMissing` otherwise |
| Capacity | 2 followers | `MaxNPCCount` | 2 picks (`MAX_PICKS`) |
| Done button | rebuilds the party from blueprints, then runs the exit script | adds/removes members live, then runs the exit script | `ChooseParty`: keeps, removes, makes; then the exit script |
| Back button | runs the exit script, party unchanged | closes, no script; hidden while forced | `CancelPartySelection`: closes, no script (KotOR.js; ADR-0027 am. 16); refused while forced |
| Exit script's `OBJECT_SELF` | none | none | the module |
| Where a new member appears | near the leader (area reload) | at the leader | the formation point behind the leader |

These are reports of the references, not observations of the original.

### 8.2 Rules

| Question | Rule |
|---|---|
| Force arguments | `>= 0` is an NPC id, negative is none; duplicates collapse; an id the table lacks is dropped when the screen opens (counted) |
| When the screen opens | in the first party phase in which the play context is the world; a request made inside a conversation waits for its end |
| While it is open | the core does not freeze the world; a frontend holds the clock with `World::apply`; only classless commands pass (`ChooseParty`, `CancelPartySelection`, `Wait`, `LevelUp`); a conversation cannot start (refused as busy) |
| Leaving the party out | an active member the pick does not name leaves the party and the area; they stay on the bench with their gear, levels and wounds and come back as they were; their pack goes to the party (ADR-0027 amendment 10) |
| Taken away while fallen | a companion a script destroys or the party screen leaves out while they lie fallen is benched too, and comes back with one hit point (ADR-0027 amendment 46) |
| Keeping | a member in the party stays as it is; a creature that stands for the slot joins as it is |
| Making | an NPC with no creature is made from the kit of its template at the formation point behind the leader, facing the leader's way; `NpcSpawned` then `PartyMemberJoined` |
| `OnSpawn` | the made creature's `OnSpawn` runs on the next tick; its heartbeat starts one period later |
| Exit script | runs in the party phase of the tick the screen closed in, after the members exist, with the module as `OBJECT_SELF`; none named: nothing runs; not loaded: counted |
| Size | two picks at most; the forced ones count |
| Non-selectable | refused unless forced |
| Cancel | refused while an NPC is forced; otherwise closes, party unchanged, the exit script does **not** run (ADR-0027 am. 16) |
| Automatic policy | the forced NPCs and nothing else, in the call's order |
| A made NPC that cannot be made | skipped and counted (`spawn_refused`); the screen still closes |
| A module change | ends an open screen without its exit script; the table and the kits travel |
| Saved state | `PartyState::screen` and the pending exit script; not the kits (content, rebuilt at load, or on restore from the module that built them: ADR-0031 amendment 3) |

### 8.3 Spawn kits

A kit is built at module load for each template a loaded script names by a string constant at an `AddAvailableNPCByTemplate` call site (the second parameter, the constant two instructions before the `ACTION`; the engine pushes arguments last to first). The builder (`module/party_kits.rs`) reads the creature template, the models, the appearance row's perception column, the equipment and inventory, the hook scripts (with the scripts they hand off to) and the animation table, in a scratch world. `ShowPartySelectionGUI` sites with a constant exit script load that script into the engine too. A call site with a computed template cannot get a kit (`LoadReport::party_kit_sites_computed`), and a template that does not load is listed in `LoadReport::party_kits_failed`. In the two opening modules on both profiles the scripts name one template and one exit script (counts only). A kit holds every hook program of its creature, also those the engine already had when it was built, so that a kit carried to another module does not lack the programs its hooks name; the kits travel with the party across a module change, and a Cotoroid save restores them from the module that built them (ADR-0031 amendment 3).

### 8.4 Tick order

The screen part of the party phase (`World::party_screen_phase`) runs first in `party_phase`, before the early return for a party of one: the exit script of a screen that closed, then the opening of a waiting request. `ChooseParty` and `CancelPartySelection` are applied in the command phase, so the members exist when the exit script runs in the same tick.

### 8.5 Protocol v11

`PlayContext::PartySelection`, `CoreCommand::{ChooseParty, CancelPartySelection}`, `RejectReason::{NoPartySelection, CannotChooseParty}`, `PartyChoiceRefusal`, `CoreEvent::{PartySelectionOpened, PartySelectionClosed, NpcSpawned}`, `PartySelectionEnd`, `Query::PartySelection`, `QueryResult::PartySelection`, `PartySelectionView`, `PartySlotView`, `ScriptSource::PartySelection`, `SteerStopReason::PartyScreen`.

### 8.6 Tests

`crates/cotoroid-core/tests/party_screen.rs` (24 tests: the screen opens and the world keeps running, the context refuses world commands, no screen, a conversation holds the request back and a conversation cannot start while open, the forced NPC is made and joins before the exit script, the made member's place and `OnSpawn`, the size limit and every refusal, join order and two forced NPCs, members left out and kept, a standing creature joins instead of a copy, a template with no kit, the kits built at load, cancel, the automatic policy, a forced NPC the table lacks, a second call, `SpawnAvailableNPC`, saved state, `apply` without a tick, the determinism hash, the player is no NPC, a module change), `party_screen_props.rs` (a proptest over random tables, forced NPCs, members and picks), the protocol round trips (`v11_party_selection_types_json_round_trip`), the CLI word parsers (`module_party.rs`), and for Godot `godot_headless_synthetic_module_party_select_words_match_core` and the stepper tests in `stepper/party_screen.rs`.

## 9. Faction of a member (ADR-0027 amendment 2)

### 9.1 References

| Question | reone | KotOR.js | Cotoroid |
|---|---|---|---|
| Faction of a joined member | Friendly_1 (2), written at the party screen (the player gets Friendly_1 at character generation) | not changed | the **player's** faction, written when the creature joins the roster |
| Faction after leaving | n/a (members are rebuilt from blueprints) | n/a | kept |

The original: the saved `AVAILNPCn.utc` creatures of original saves show members in the party at `FactionID` 0, NPCs outside the party mostly still at 0, and an NPC that never joined at its own template faction. [OBS]

### 9.2 Rules

| Question | Rule |
|---|---|
| Joining | `party_add_member` (`AddPartyMember`, the party screen, a saved party) sets the creature's sheet faction to the player's; no change when equal; while the main character is set aside, theirs and not that of the companion who plays (ADR-0027 amendment 44); the player is never changed |
| Observers | the pairs (observer, creature) that become hostile and are in sight get a `Seen` event and an `OnPerception` run at the tick of the join (ADR-0024 amendment 2 mechanism) |
| Leaving | `RemovePartyMember`, dropping at the screen and destruction leave the faction |
| Available, not joined | `AddAvailableNPCBy*` and `SpawnAvailableNPC` write no faction |
| Targets | none are chosen by the core: the member's own hook scripts and the generic AI ask `GetNearestCreature` for the nearest enemy and attack it; enemies come from the matrix |
| Later changes | a script's `ChangeToStandardFaction` on a member is written, but members stay friends of each other and in the player's faction towards everybody else; the member's faction is the player's again on arrival in an area (ADR-0027 amendment 51) |

### 9.3 Tests

`crates/cotoroid-core/tests/party_side.rs` (8 tests: `a_member_attacks_the_hostile_and_leaves_the_neutrals_alone`, `a_member_attacks_what_the_leader_is_fighting`, `without_joining_the_neutral_template_never_engages`, `joining_puts_the_member_in_the_player_faction`, `leaving_the_party_keeps_the_faction`, `an_available_npc_that_never_joined_keeps_its_template_faction`, `a_refused_join_changes_no_faction`, `a_member_that_already_sees_the_hostile_is_told_again_when_it_joins`).

## 10. What a member brings across a module change (ADR-0027 amendment 3)

Decision 4 of ADR-0027 puts a member into the module entered with a new handle. The carry record (`party/carry.rs`, `MemberCarry`) also holds:

| Field | Meaning |
|---|---|
| `spawn_pending` | a `Spawn` hook job of the member was queued and had not run (a member made from a kit in the tick the module changed in); the module entered queues it for the next tick |
| `listener` | the listening flag and the patterns set by `SetListening` and `SetListenPattern` |
| `npc_style`, `last_feat` | `SetNPCAIStyle`; the feat of the last feat attack |

`remove_quietly` removes the same three entries under the old handle. The party AI that the content runs (the master AI script and the companion hook scripts) is unchanged and decides alone whether a member engages: in traces of a raid a member engages when he is attacked, when the leader has an attack target (or a hostile spell target) at a perception event of his, or when a **party member** shouts; he does not on a heartbeat, and not on a shout of a non-member.

Tests: `crates/cotoroid-core/tests/party_carry_ai.rs` (`a_member_made_in_the_tick_the_module_changes_still_runs_its_spawn_hook`, `a_member_that_had_spawned_keeps_its_listen_patterns_and_style_across_the_change`, `a_member_whose_spawn_already_ran_is_not_spawned_again_by_the_change`).

## 11. Experience and levels of members (ADR-0027 amendment 4)

What original saves show (counts in ADR-0027 amendment 4) and what the core does:

| Fact in the saves | Core |
|---|---|
| A member in the party gains 80 % of the player's experience gain (`floor(0.8 x rise)`, in nearly all observations); out of the party it gains none | `World::change_experience` adds `PARTY_XP_SHARE_PERCENT` (80) per cent of experience *added to the player* to each other party member, in party order; a member given experience directly, `SetXP` and a creature out of the party are not shared; `GivePlotXP` gives the player once |
| On joining, a member's experience is at least 80 % of the player's and at least the threshold of its template level; never lowered; a member rejoining catches up | `World::sync_joining_experience` (from `party_add_member`, so `AddPartyMember` and the party screen; a party read from an original save keeps the save's values) |
| KotOR II: an NPC made from the table without joining (`SpawnAvailableNPC`, a switch to one newly available by template) has at least 80 %; while a companion plays, the main character set aside earns in full | `World::sync_made_experience`, `World::gain_for_main_character_aside` (ADR-0027 am. 35) |
| A member's level equals the level of its experience (consistent with a player who levels promptly through the level-up screen) | A member's pending levels follow the player's policy: pending for `Query::LevelUpOptions` / `CoreCommand::LevelUp` without `--level-up auto`; taken at the end of the tick with the recommended picks under it (`World::level_member`); a dead member waits. The join lifts experience only |
| Feats follow `<code>_recom`, skills `<code>_reco`, powers `light_recom`/`dark_recom`, ability points the highest ability; hit points the full die | `cotoroid_rules::recommended` (`auto_feat_picks_recommended`, `auto_skill_picks_recommended`, `auto_power_picks_recommended`, `auto_ability_picks_highest`); the rest of the level is ADR-0026 amendment 1's |

Not modelled: the original's exact skill spread (it varies between levels with the same points), a cap on a member's experience (one observation of no gain at a high level), the exception of a droid companion for ability points, and what a member does with unspent picks (the core leaves them on the sheet as for the player).

Tests: `crates/cotoroid-rules/tests/recommended.rs` (four), `crates/cotoroid-core/tests/party_levels.rs` (ten) and `crates/cotoroid-core/tests/party_save.rs::a_saved_member_keeps_the_experience_the_save_holds_cp_2`.

## 12. The slots of a save start (ADR-0027 amendment 5)

| Fact | Core |
|---|---|
| A saved companion creature (`AVAILNPCn.utc`) has `Tag` and `Conversation` but no `TemplateResRef`; `PT_AVAIL_NPCS` has two booleans per slot | The save cannot name a slot's template |
| A slot with no template cannot be spawned at a party screen (`spawn_refused no_template`) | Before the template hints every slot of a save start was in this state |
| The kit scan sees `AddAvailableNPCByTemplate(<constant id>, <constant template>)` in every loaded script | `PartyState::slot_hints` (id to template, first site in program-name order wins, not saved, rebuilt at each module load) |
| A save start makes the available slots and the slots of the joined members with the hint as their template | `party/saved.rs` (`apply_saved`), `World::party_name_slot_template` |
| No hint (the add site is in a script this module does not load, or the arguments are not constants) | The slot stays unnamed; the spawn is refused and counted; nothing is faked |

Tests: `crates/cotoroid-core/tests/party_save.rs` (three).

## 13. Companions join the party's fights: the engagement re-notice (ADR-0027 amendment 6)

Decision of 2026-10-29: a member that is under attack is supported by the others. **Provisional.**

| Fact | Core |
|---|---|
| The content's companion AI engages from its perception hook only when the leader has an attack target (`GetAttackTarget(GetPartyMemberByIndex(0))`), from its own attacked hook, or on a **party member's** shout | Unchanged: the content still decides whether, whom and how to fight |
| The player-leader has no hooks: an attack on him shouts nothing; a companion that saw the attacker earlier gets no new perception event, so it stood by | At the start of a combat round (`combat/mod.rs`, `start_round`) that opens a **new engagement** for the party, `World::renotice_engagement` (`perception/mod.rs`) gives the other members one `Seen` event for the foe, an `OnPerception` run due now |
| The leader attacks a creature the companion already sees: no perception event of the companion's fires, so the condition on the leader's attack target is never tested | The same, on the leader's new attack target; the companion's hook then finds the leader's attack target valid |
| A companion attacked shouts; the other answers a party member's call | Unchanged (the content's own path; it worked before) |

The rule:

1. **What is new.** The **attacker** was not already fighting this target (it was not in combat, or its last target was another creature), read before the round updates the combat records. The round is a party engagement when, in addition, the target is a party member (leader or not; the foe is the attacker) or the attacker is the **leader** (the foe is the target). Repeated rounds of the same pair, an attack the content clears and queues again on the same target, and two attackers taking turns on one victim are not new, so a (member, foe) pair gets at most one re-notice per engagement.
2. **Who is told.** Every party member other than the engaged one and other than the leader, in roster order, that is alive, commandable, not attacking (no attack at the front of its queue), already has the foe in its `seen` set, and holds the foe hostile. The leader is never told: the player decides for him.
3. **When nothing happens.** A party of one; the play context is not `World` (a conversation, a cutscene, a modal screen: the follow default's hold); either fighter is dead. `CutsceneAttack` does not start a round and never re-notices.
4. **What is told.** As a faction change's re-notice (`specs/perception.md` rule 3.2.6): the member's `last` record becomes a `Seen` of the foe; the trace, the event counters and `hooks_queued` count it; with an `OnPerception` hook a run is queued due now (the script phase of the same tick). Counter: `PerceptionStats::engagement_renotices` (printed on the `perception run:` line of `module run --perception-report`). No state is added.
5. **When the scene ends** (ADR-0027 amendment 7). When the play context returns to `World` (a non-bark conversation ends, the galaxy map or the party screen closes; not a save restore), `World::renotice_after_scene` runs the re-notice once for every creature outside the party, in handle order, whose front action is an attack on a party member, then for the leader's current attack target; each foe once. Who is told is rule 2, unchanged.
6. **A companion's stale target** (ADR-0022 amendment 10). `GetAttackTarget` of a non-leader member in combat with no attack queued answers its last target only while that target is alive and in its sight, so a member whose last foe died or was lost from view answers a re-notice.

Tests: `crates/cotoroid-core/tests/party_engagement.rs` (`the_leader_attacked_by_a_hostile_the_companion_sees_brings_the_companion_in`, `the_leader_attacking_a_hostile_the_companion_sees_brings_the_companion_in`, `a_companion_attacked_brings_the_other_companion_in_by_its_shout`, `nobody_is_pulled_in_while_a_conversation_holds_the_party`, `a_member_that_is_not_commandable_is_not_told`, `rounds_of_the_same_attack_re_notice_once`, `two_hostiles_that_requeue_their_attack_every_round_re_notice_once_each`, `an_attack_that_began_in_a_conversation_reaches_the_companions_when_it_ends_adr27_a7`, `a_member_whose_last_target_died_is_free_to_answer_a_new_foe_adr22_a10`) and `party_side.rs::a_member_attacks_what_the_leader_is_fighting` (now with the content's condition on the leader's attack target).

## 14. Party and faction state, map pins, small routines (ADR-0031 amendment 18)

Routines (`script/party_routines.rs`, `faction_routines.rs`, `map_routines.rs`, `small_routines.rs`). All rows are provisional: no rule is known for them yet.

| Routine | Rule |
|---|---|
| `ActionSurrenderToEnemies` | queued on the caller (`Action::Quick`); at the front it does what `SurrenderToEnemies` does; where `GameTraits::queued_surrender_skips_controlled` holds (KotOR II) it does nothing for the party member selected for direct control |
| `SurrenderByFaction(from, to)` | every creature (not the player) of faction `from` joins `to`; their queues are cleared (attacks and combat end); an attack whose target stopped being hostile to its attacker is cleared; observers are told again |
| `ChangeFactionByFaction(from, to)` | the faction change only; no queue is cleared |
| `SurrenderRetainBuffs` | the caller surrenders at once; `SurrenderToEnemies` and this form strip the ordinary effects of the caller and of all within 10 m, this form sparing those the caller applied itself (ADR-0012 amendment 41). A party removal strips the leaving member's ordinary effects the same way |
| `SetEncounterActive`, `GetEncounterActive` | the flag lives on the encounter's script state (saved); an encounter placed with `Active` 0 starts inactive; an inactive encounter's polygon fires no event, no hook, no heartbeat and no admission; an active one spawns its creatures; an exhausted wave makes the encounter inactive, and `SetEncounterActive(TRUE)` scans those already inside (ADR-0053 amendment 1, 2026-11-15) |
| `SetMapPinEnabled` | kept on the waypoint (saved); nothing reads it yet; a non-waypoint is counted |
| `SaveNPCState(npc)` | marks the slot (saved); the creature's state is in every save already |
| `AddToParty(oPC, oLeader)` / `RemoveFromParty(oPC)` | the one party: the creature joins under its slot's id (else the lowest free id) when the leader argument is an active member; an active member other than the player leaves |
| `GetNextPC` | `OBJECT_INVALID`: one player |
| `SwitchPlayerCharacter(npc)` | `-1` the player; the NPC takes the lead now, or, in a scene (conversation, party screen), when the play context is the world again; an NPC that is no member (its slot creature, or a creature of the module made from the slot's template) plays alone as the player character, the party set aside until `-1` gives it back (ADR-0027 amendment 15); `TRUE` when done or waiting; `FALSE` for an unknown slot or a dead creature |
| `CancelPostDialogCharacterSwitch` | drops a waiting switch |
| `ActionLockObject` | queued; locks a door or placeable when it runs, with no approach. KotOR II: a door that runs it on itself is not locked (`GameTraits::door_locks_itself`; measured in original saves, ADR-0030 am. 20) |
| `DoDoorAction(door, action)` | open and unlock queue the interactions `ActionOpenDoor` and `ActionUnlockObject` queue; bash, ignore, knock are counted |
| `ActionBarkString(strref)` | queued; the `BarkString` presentation event when it runs |
| `GetBlockingDoor`, `GetBlockingCreature` | the last closed door / creature that stopped the mover on a walk or steer |
| `GetObjectType`, `GetAppearanceType`, `GetCreatureSize` | `OBJECT_TYPE_*` of the entity kind or item (-1 for an invalid object, the module and the area); the sheet's appearance row (0 without); the appearance row's size category (0 without) |
| `GetIsPoisoned`, `GetIsImmune`, `ResetDialogState` | `FALSE`, `FALSE`, counted (poison was not modelled yet, no immunity, no global dialog state) |

Not implemented, on purpose: the credits, the movies and the `YavinHack*` routines.

Tests: `crates/cotoroid-core/tests/mechanics_66b.rs` (17).

## 15. A downed member, the party down and resting (ADR-0027 amendment 8, protocol v31)

Implementation: `crates/cotoroid-core/src/survival.rs`. Provisional: no rule is known for them. Tests: `crates/cotoroid-core/tests/survival.rs`. Evidence ranking: the content by counts, the walkthroughs (they say nothing about a fallen companion), the reference engines (reone, xoreos and KotOR.js model neither revival nor a game over for the party), so every number is provisional.

| Rule | What the core does |
|---|---|
| A member at 0 hit points | dies as any creature: `Died`, its `OnDeath` hook, `GetIsDead` true, the queue cleared, the die animation. No unconscious state exists; the body is never faded (`corpse.rs`). The leader's death hands the lead to the first living member (unchanged) |
| Revival after the fight | in the world context, with at least one member alive and **no living member in combat** (the `IN_COMBAT_TICKS` = 8 s window after the last round) **and no hostile in sight** (a living hostile sees a party member or is seen by one, the test of the rest rule; or a living creature outside the party is in combat with a party member, dead ones included, 2026-10-31), every dead member gets up with **1 hit point** (`REVIVE_HIT_POINTS`, the rule of `EffectResurrection`) and `Revived { cause: FightOver }` is sent; its pose cue is sent again. Provisional: no source gives the original's rule or the hit points |
| A scripted death | revived the same way once the world context is back (a cutscene's death followed by `RemoveFromParty` before the context returns is not revived). Every dead member is revived, whatever the cause |
| The party down | every member dead: `PartyDown` is sent once and nobody gets up. A frontend shows its game-over screen. `World::party_down()` derives it (nothing is saved). The core does not stop stepping |
| The player character dies | `Mod_OnPlrDeath` runs (`ScriptHook::PlayerDeath`; the module IFOs read set the field in some modules, mostly to a script that is not in the stack) and `World::last_player_died()` answers who. A companion's death does not run it. `GetLastPlayerDied` is registered from this accessor |
| `Mod_OnPlrDying`, `Mod_OnPlrRest`, `Mod_OnPlrLvlUp` | not run. K1 has no dying state, no rest command and no level-up hook use (no IFO read names anything for `Mod_OnPlrRest` or `Mod_OnPlrLvlUp`) |

### Resting

`CoreCommand::Rest` (no fields; protocol v31) is a **Cotoroid addition**: the original has no rest command (`ACTION_REST` is a legacy constant, there is no `ActionRest`, and the module IFO hook `Mod_OnPlrRest` is empty in every IFO read). **Cotoroid refuses it** (2026-10-31): `NotInGame` (named `NotInClassic` until 2026-11-23) comes before every other check, and nothing changes. The rules below are kept, reached only by tests, through the hidden `World::allow_rest_for_tests()`, which is not saved. It acts at once and queues nothing, is not admissible while paused, and has no command class. Refusals (`RejectReason::CannotRest(RestRefusal)`), in check order:

0. `NotInGame`: always.
1. `NotInWorld`: a conversation, a cutscene or a modal screen is open.
2. `PartyDown`: every member is dead.
3. `NoRestHere`: the area's `NoRest` byte (ARE) is set. Read at module load and saved only when set. In the module AREs read it is 0 everywhere.
4. `InCombat`: a living member is in combat.
5. `HostileInSight`: a living creature that holds a party member hostile sees it, or a member sees a living hostile (`World::party_sees_hostile()`, the perception pass's sets).

On success every living member's hit points go to the maximum (`derived`) and its Force points to the maximum; `Rested { members }` follows the command result. **No game time passes** (the original has none to pass) and there is no limit or cooldown. Dead members are not touched (they are revived by the fight rule, not by resting). Effects are left alone.

For a bot or a frontend: never offer `Rest`; the refusal names are `not_in_game`, `not_in_world`, `party_down`, `no_rest_here`, `in_combat` and `hostile_in_sight` (`survival::rest_refusal_name`, counted in `SurvivalStats::rest_refused`).

Regeneration over time: `specs/powers.md` section 11.

## 16. The player's creature runs the party routines (ADR-0027 amendment 9)

The player's script object has the hook set every `PC.utc` of the original saves names (`PLAYER_HOOKS`, `script/install.rs`), for each script the content has, whether or not the player leads. The spawn hook runs once, at the first module, and the player's AI tables travel across a module change as a member's do. A non-leader player therefore fights through the same routines as a companion.

## 17. Companion influence (KotOR II)

Built from a behaviour description (medium confidence, not verified in live play on the target build). `GetInfluence`, `SetInfluence` and `ModifyInfluence` (`script/party_routines.rs`) are bound for KotOR II only (`ONE_GAME_ROUTINES`). The storage, the notices and the drift are in `party/influence.rs`.

| Question | Rule |
|---|---|
| Where it is kept | `PartyState.influence`, a map NPC id -> value, apart from the slots: an NPC need not be available to hold influence, and `RemoveAvailableNPC` keeps it. Twelve slots, ids 0 to 11 (`INFLUENCE_SLOTS`; the party table's `MAX_NPC_ID` is looser and is not the bound). Only slots that were set are stored; an absent slot is -1. Saved only when not empty (`serde(default, skip_serializing_if)`): no protocol bump |
| Start value and Get | A slot never set is -1, and `GetInfluence` returns it (-1 or 0 to 100), whether or not the companion is available. An id outside 0 to 11 (the player's -1 included) returns 0 and is counted in `routine_defaults`. An old save that held a value of 50 for a never-set slot keeps it as a set 50 (no restore-time repair) |
| Set and Modify | Set clamps to 0 to 100 and stores. Modify turns an unset (-1) slot into 50, adds the modifier (saturating) and clamps to 0 to 100. Neither checks availability. An id outside 0 to 11 does nothing (counted). Storing 0 with Set is counted in `PartyStats::influence_zeroed` (achievement 37 in the original; achievements are not modelled) |
| Ids outside the table | See above |
| Feedback (v46, ADR-0066) | When the stored value changes (for Modify, against the value after the -1 -> 50 start, so a 0 modifier that only starts the slot gives none), one notice is due: "Influence gained" when the value rose, "Influence lost" when it fell. It is counted in `PartyStats::influence_gained` / `influence_lost` and sent as `CoreEvent::InfluenceChanged { npc, creature, influence, change }` (`creature` is the companion's creature when it is in the world; `change` is new less old, so a first set from -1 reports 71 for 70); the frontend words and shows it (the Godot half is pending). `SuppressStatusSummaryEntry(nNumEntries = 1)` (id 763, both games) adds `nNumEntries` (0 or less ignored, counted) to `PartyState::status_summary_suppressed` (saved only while above 0, part of the party table so an area change keeps it); each notice due while it is above 0 uses one up and sends nothing (`PartyStats::influence_suppressed`). Only influence consumes the counter; the audio cue and other counter consumers are open |
| Alignment drift | Gated by `GameTraits::influence_alignment_drift` (KotOR II); KotOR I runs none of it. A companion has a **base alignment** (`CreatureSheet::base_good_evil`, saved only when set, taken from the active `good_evil` the first time drift needs it) and its active alignment is recomputed from it. A companion whose tag is in `GameTraits::influence_drift_exempt_tags` (one tag, ASCII case-insensitive) skips drift and holds the active alignment at the base. Otherwise: an unset influence starts from `baseinfluence` of the `influence.2da` row of the tag (the tag is read from the `label` column, else column 0, provisional; an absent table or row means no start and no drift); effective influence = `clamp(influence + 3 * player Charisma modifier, 0, 100)`, where the modifier is the player's effective one (`derived`); the multiplier is `1 + 0.2 * tier` with tier 1 to 5 from class levels 1-6, 7-10, 11-14, 15-18, 19+ for Dark Side Corruption (feat 149) + Sith Lord (class 15) + alignment <= 40, or Light Side Enlightenment (feat 167) + Jedi Master (class 12) + alignment >= 60, else 0; `drift = ((A - 50) / 50) * (((eff - 50) * multiplier) / 50)` with `A` the player's alignment; target = `base + (100 - base) * drift` for drift >= 0, `base * (1 + drift)` below; truncated toward zero and clamped to 0 to 100 (`drifted_alignment`, `f64`) |
| `G_PC_Align_Val` | Built 2026-12-14 (ADR-0027 amendment 45, `GameTraits::alignment_story`, `party/alignment_story.rs`): `AdjustAlignment` on the main character, unless `bDontModifyNPCs` is nonzero, writes the new alignment to `G_PC_Align_Val` and adds the shift's magnitude to `G_PC_Light_Total` or `G_PC_Dark_Total` (at most 127); a content script runs on the first tick of free play after it. The drift still reads the player's current `good_evil`, which is the same number. The first active player-flagged party member is the player the world names (`World::player`); whether the notice waits for a fight's end is open |
| When drift runs | `SetInfluence` / `ModifyInfluence` for a companion whose creature is in the loaded module; a player `AdjustAlignment` unless `bDontModifyNPCs` (argument 3) is nonzero, for all twelve slots with a creature; a script writing a companion's alignment (`AdjustAlignment`, `SetGoodEvilValue` on a slot's creature), which is a base-alignment change; a player level (one call at the end of `take_level_with`); a companion added to the party or spawned for its slot (`party_add_member`, `party_point_slot`). A shift of the player's alignment through `SetGoodEvilValue` does not recalculate (only `AdjustAlignment` is listed) |
| Not an engine rule | Dialogue conditions, Force-power selection and prestige eligibility do not read influence in the engine; content scripts do, through `GetInfluence`. The engine's one other read is the availability test on one companion's restricted equipment (`GetInfluence(1) != -1`): not modelled, the equipment rule is not built |
| Original save field | `PARTYTABLE.res` `PT_INFLUENCE`, a list of structs with `PT_NPC_INFLUENCE` (signed 32 bits), omitted entries -1. Read (`specs/saves.md` section 12.4): slot i of the list is companion slot i, `-1` stays unset, a value over 100 clamps, and the values are stored by `World::influence_restore` with no notice, no counter and no drift; written only as `PartyState.influence` in Cotoroid's own saves; the labels are unverified against a real file |
| Audio cue, other suppression callers, live play | Unknown |

Tests: `k2_influence::` (script and world level, the notices, the formula, Charisma, the prestige tiers, the exempt tag, the table start, each trigger, KotOR I unaffected, save round trip, absent while unset).

## 18. Party puppets (KotOR II; ADR-0027 amendment 24)

The nine routines (`script/puppet_routines.rs`) are bound for KotOR II only (`ONE_GAME_ROUTINES`). The table and its rules are `party/puppets.rs`; `ActionFollowOwner` is `script/follow_owner.rs`. The rules come from a behaviour description (medium confidence, unverified in live play).

| Question | Rule |
|---|---|
| Slots and roster | three availability slots `0..=2` (`PUP_SENSORBALL` 0, `PUP_OTHER1` 1, `PUP_OTHER2` 2), no 2DA; a separate active roster capped at 2. `PartyState.puppets` is the table (a slot with an entry; an entry is `available`, `active`, or only a snapshot). A puppet never uses a party seat |
| Making one | `AddAvailablePUPByTemplate` / `ByObject` return 0 for a slot out of `0..=2` or already available (and for an empty template, or a creature that is the player, a member or not a creature). By template keeps the template (the kit; no creature stays in the world); by object keeps a snapshot of the creature, which stays where it is and is not bound to the slot. `SavePUPByObject(nPUP, o)` checks only slot range and creature and refreshes the slot snapshot; it does not make the slot available. Faction/container normalisation is only the player-faction join at spawn or add |
| `AddPartyPuppet` | fewer than 2 active, slot available and not active, a creature that can be a puppet, not bound to another slot; it stores the creature in the slot and sets the flag. `GetIsPuppet` is true only while active (false for a spawned-but-unadded creature). Not a member: not in `GetPartyMemberCount/ByIndex/IsObjectPartyMember`, not switchable, no NPC slot; it acts as an autonomous ally through its scripts and the creature AI. A destroyed body leaves the roster (the entry stays available) |
| Owner | `AssignPUP(nPUP, nNPC)` needs `0..=2`, `0..=11`, both available (the companion slot in the table) and the companion creature in the module. The binding is `AssignedPup` of the companion, held as the entry's `owner`; one per companion (an earlier binding of that companion lets go). `GetPUPOwner(o)` resolves the slot `o` stands in (spawned or active) and answers the living creature of the companion in the **active party** with that binding, else `OBJECT_INVALID`. The player cannot be assigned (`nNPC -1` is refused); the main character is searched too but has no binding unless a save gives one; player binding open |
| `SpawnAvailablePUP` | makes the creature of an available slot from the snapshot (else the template's kit) near the location, snapped to walkable ground, not active; no snapshot, kit or available slot gives `OBJECT_INVALID` (counted). The creature that already stands in the slot is answered as it is (the core's choice; provisional). The snapshot is used up by the spawn and written again when the puppet is dismissed or its module left. Reports `ObjectCreated` |
| Lifecycle | an assigned companion joining the active party spawns its puppet beside it (a formation spot) and activates it, if available, not active and the roster has room (a creature already standing in the slot is activated instead). The companion leaving (`RemovePartyMember`, destroyed) deactivates it: snapshot saved, flag cleared, creature despawned. `RemoveNPCFromPartyToBase` takes the member out and its creature out of the module at once, to the bench (ADR-0027 am. 25, provisional). On module entry active puppets are made again from their snapshots beside their active owner, else at the snapshot's position. The owner entering or leaving stealth mode does the same to the active puppet. A switch of player character (`SwitchPlayerCharacter`) is not modelled against puppets |
| Fallen puppet | PROVISIONAL (ADR-0027 amendment 47): an active puppet with no hit points gets up with the party after the fight; one made from a snapshot stored while fallen stands with one hit point |
| Following | `ActionFollowOwner(fRange = 2.5)` is a queued action (`Action::FollowOwner`) on an active puppet; a caller that is no active puppet queues nothing (counted `ActionFollowOwner`). At the front it completes at once when the creature is not an active puppet, is dead or not commandable, or `GetPUPOwner` finds no owner. Each tick, with the planar distance: within `fRange` it completes; beyond it becomes a **run** move to the owner (tolerance `fRange`, no teleport timeout) with a new `FollowOwner` of the same range queued right behind. A path failure idles the puppet and pauses `2.0 + (rand() % 100) / 50.0` s (120 to 238 ticks; the draw is the puppet's walk stream of the seeded generator), then retries; never teleports. **Nothing else makes a puppet follow**: the old party-phase follow is removed; the content's scripts call the action. A path that ends short at a blocker re-plans at once (no pause; the original is silent) |
| Saving | `puppets` (additive, left out while empty): template, `available` (left out while true), `active` (left out while false), `owner`, creature, snapshot. An older save's entries are all available and inactive with an old-meaning `owner` (a save made under the provisional table is not repaired). The original fields (`PT_NUM_PUPPETS`, `PT_PUPPETS`, `PT_AVAIL_PUPS`, per-creature `AssignedPup`, `AVAILPUP0..2`) are **read** (`specs/saves.md` section 12.4: available slots, the active roster of at most two, owners from the main character's and the companions' `AssignedPup`, snapshots from `AVAILPUPn`, set by `World::puppet_restore_saved`) and never written (Cotoroid's own saves hold `puppets`); `PT_PUP_SELECT` is read and not applied; the `RebuildPartyTable` rule binding slot 0 for tag `remote` is not modelled (note only); unverified against a real file |
| Manual control | Unknown: direct HUD selection of an active puppet and live-play verification. The core gives the player no command over a puppet |

Tests: `k2_puppets::` (routines, preconditions and roster cap, snapshots, owner join/leave/destroy, module change, stealth, follow, blocked path, saves).
