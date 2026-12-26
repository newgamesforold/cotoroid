<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Dialogue runtime

Implementation: `crates/cotoroid-core/src/dialogue/` (`mod.rs` state and constants, `library.rs` the conversations loaded with a module, `runtime.rs` the state machine on the world, `text.rs` the talk table, the text-length rule and token substitution); the routines in `crates/cotoroid-core/src/script/routines.rs` (section "conversations and the journal"); the queued actions in `crates/cotoroid-core/src/script/actions.rs`; the context table in `crates/cotoroid-core/src/control.rs`. The DLG format: `specs/formats/dlg.md`. Voice-over lengths: `specs/formats/wav.md`. The journal: `specs/formats/jrl.md`.
Decisions: ADR-0018 (this contract). It builds on ADR-0012 (tick, scheduler), ADR-0013 (commands and results), ADR-0014 (control authority, the context table, camera ownership), ADR-0016 (the dialogue view, queries) and ADR-0011 (VM).
Tests: `crates/cotoroid-core/tests/dialogue.rs` (one test per rule below), `crates/cotoroid-core/tests/dialogue_props.rs` (proptest: random conversations and choices never panic and are deterministic), `apps/cotoroid-cli/tests/module_dialogue_cli.rs` (trace, summary, reply words), `crates/cotoroid-frontend/src/stepper.rs` and `crates/cotoroid-godot/tests/` (frontend commands and hash). Synthetic DLGs built with the GFF writer and hand-assembled scripts only.

Where this spec and the code differ, the code and its tests are authoritative.

## 1. References

Pinned commits (under `<lab>/tools/`, read-only; licences in `docs/UPSTREAM.md`):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0-or-later) | `6774724d` | `src/aurora/dlgfile.cpp` (link evaluation, `startConversation`, `pickReply`, `abortConversation`), `src/engines/kotorbase/module.cpp` (`startConversation`, `_inDialog`), `gui/dialog.cpp`, `script/functions_action.cpp`, `creature.cpp` (`click`), `actionexecutor.cpp` |
| reone (GPL-3.0-or-later) | `9417f636` | `src/libs/game/gui/conversation.cpp`, `gui/dialog.cpp`, `gui/computer.cpp`, `action/startconversation.cpp`, `script/routine/impl/{action,main}.cpp`, `game.cpp`, `object/module.cpp`, `src/libs/resource/provider/dialogs.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/managers/CutsceneManager.ts`, `src/resource/{DLGObject,DLGNode}.ts`, `src/actions/{ActionDialogObject,ActionPauseDialog}.ts`, `src/nwscript/NWScriptDefK1.ts` (routines and the K1 declaration comments), `src/managers/JournalManager.ts`, `src/game/kotor/menu/{InGameDialog,InGameBark}.ts`, `src/enums/dialog/*.ts`, `src/module/{Module,ModuleObject,ModuleCreature}.ts` |

The K1 declaration comments were read in KotOR.js's copy of the definitions; the profile's `nwscript.nss` is the authority for routine ids and signatures (ADR-0009) and is never copied into the repository.

**No code was ported.** The runtime is an original implementation written from the behaviour the references describe and the decisions below; `docs/THIRD_PARTY.md` has no row for it.

## 2. Where the references disagree, and what Cotoroid does

| Topic | xoreos | reone | KotOR.js | Cotoroid | Notes |
|---|---|---|---|---|---|
| Owner when the player starts it | the caller | the target if the actor leads, else the actor | the non-player participant | the non-player participant (section 3) | — |
| Creature dialogue hook (`ScriptDialogue`) | runs on click; the engine starts the conversation anyway | never run | fires when `ActionStartConversation` addresses the creature; its `BeginConversation` starts it | as KotOR.js | — |
| Start range (`bIgnoreStartRange`) | none (use range 1 m) | runs to 4 m | 4.5 m, but hard-coded to ignore for scripts | none: a scripted start never walks the caller (ADR-0018 amendment 14, since 2026-11-07; the run to 4 m of amendment 13 is gone) | |
| Start while one is active | refused | replaces it | the action fails; `BeginConversation` replaces | a scripted start is retried every tick at the front of the caller's queue, except a trigger's (or other non-conversing object's), which is refused (ADR-0018 amendment 18); `BeginConversation` and the player's click are refused (`DialogueStartRefused { Busy }`) (since 2026-11-07) | |
| No starting entry passes | the GUI never opens; abort script later | end script runs | end script runs | ends `NoStartingEntry`, end script runs | |
| Entry script against its replies' conditions | conditions first | conditions first | script first | **script first** | |
| `OBJECT_SELF` of node scripts and conditions | the owner | the owner | the entry's speaker | the owner | |
| Quest fields | read, not applied | not read | applied (always sets) | applied as `AddJournalQuestEntry(q, e, FALSE)`: raises only | |
| Plot XP (`PlotIndex`, `PlotXPPercentage`) | not applied | not applied | not applied | paid on display: `plot.2da[PlotIndex].xp` x `PlotXPPercentage`, floored to the whole point, to the player (party share), each time the node is entered (provisional) | |
| Line length | none | camera animation, `Delay` (s), voice-over, 10 s | voice-over end; `Delay` (s) or 3 s only without voice-over | voice-over, else `Delay` (s), else text length, else 3 s | |
| Voice-over field | both played | `Sound`, else `VO_ResRef` | `Sound`, else `VO_ResRef` | `Sound`, else `VO_ResRef` | |
| Single empty reply | a "[CONTINUE]" button | taken at the line's end | taken at the line's end | taken at the line's end | |
| Skippable | none | root `Skippable` | per node (`NodeUnskippable`, a K2 field) | root `Skippable` | |
| Pause | not implemented | blocks skipping only | freezes the line (the voice plays on) | holds the line: it counts on but cannot end until resumed; refuses skip and reply; the voice, the camera's flight and the actors' clips go on (ADR-0018 amendments 16 and 53) | |
| Abort | at restart and destruction | none | `DialogAbort` key, any time, abort script only | `AbortConversation`, any time, abort script only | |
| Owner's end hook (`ScriptEndDialogu`, `OnEndDialogue`) | never fired | never fired | never fired | fired after the root end or abort script | |
| Speakers turn to each other | creatures turn to the player | — | each entry, unless locked | each entry, instantly, unless locked; the player and party are turned back at the end; a line with no listener follows the roles | |
| Barks | `getOneLiner` (NWN) | one empty terminal reply at the start entry; entry script skipped | one empty terminal reply link | the KotOR.js shape, read from the starting entry chosen, and a one-liner padded with empty nodes (ADR-0018 amendment 20); same flow, no context change | |
| Tokens | none | none | `<CUSTOMn>`, names | `<CUSTOMn>` (values frozen when the line is entered) | — |
| Camera choice | none | animated, static, random dialog | angle-driven, random angle 0 | directives only (the core never draws a random camera) | — |

Rows marked provisional are rules pinned by a test; evidence from the original changes the rule and that test.

## 3. Starting a conversation

A start is a **request** made during a tick and handled at the end of the tick (section 8). At most one request is pending, and none is accepted while a conversation is in progress: a refused request emits `DialogueStartRefused { reason }` and changes nothing else. Reasons: `Busy` (a conversation is in progress or a start is pending; a bark in progress is not, for a request that is not itself a bark: it ends `Finished` and the request is made, ADR-0018 amendment 11), `Missing` (no resref could be named, or the named DLG is not loaded), `NoParticipant` (the owner or the listener does not exist).

### `ActionStartConversation(oObjectToConverseWith, sDialogResRef, bPrivate, nType, bIgnoreStartRange, sIgnore1..6, bUseLeader)`

An action on `OBJECT_SELF`'s queue (`Action::StartConversation`; a non-commandable object refuses it, ADR-0012 section 5). **The conversant:** when the caller is a waypoint, trigger, sound, encounter, store, camera, the area or the module (it cannot converse), the player is the caller from here on (ADR-0018 amendment 3; KotOR.js `ModuleTrigger.actionDialogObject`); a trigger script that starts the scene of an invisible placeable therefore has the player talk with that placeable. When the action reaches the front it is removed and:

1. The target must exist (else `NoParticipant`).
2. If the caller is a creature (or the player) and the target is a non-player creature, not the caller, whose dialogue hook (`ScriptDialogue`) is loaded, the conversation is not started directly: if a conversation is in progress the action waits and is tried again next tick (a `BeginConversation` or click request is refused as `Busy`); otherwise the hook fires at once with the caller as the speaker (event data for `GetLastSpeaker`) and the action's resref remembered for `BeginConversation` (KotOR.js `ActionDialogObject`). A placeable or door caller never fires it: a terminal that addresses the leader (`GetPartyMemberByIndex(0)`) converses itself, whoever leads (ADR-0018 amendment 11).
   **Ownership through the hook** (ADR-0018 amendment 32, medium confidence): the hook fires whatever the resref (empty or named) and whoever the caller is, with the target as `OBJECT_SELF`. Its `BeginConversation(sResRef, oObjectToDialog)` takes `other` = `oObjectToDialog` if valid, else the object that addressed the hook, else the player. The owner is `OBJECT_SELF` when `other` is the player; else `other` when `OBJECT_SELF` is the player or a party member (the listener is then `OBJECT_SELF`); else `OBJECT_SELF`. The resref is `sResRef`, else the one the action named, else the owner's own `Conversation`. So a creature outside the party addressing a party member with an empty resref opens her own conversation, owned by her, while one non-party creature addressing another opens the target's own. Not built: a stand-in conversation for an empty hook.
3. Otherwise the **owner** is the participant that is not the player: the target when the caller is the player, else the caller; the **listener** is the other one. With `bUseLeader`, a listener in the party becomes the leader.
4. The resref is `sDialogResRef` when not empty, else the owner's own `Conversation` field.
5. The request is made.

**A scene with the companion that leads** (ADR-0027 amendment 33, our rule). When an entry script queued the action, one side is the companion that leads, the other is outside the party, and the conversation is not a bark, the main character takes the companion's place in steps 1 to 5 and the lead once the request is accepted.

`bPrivateConversation`, `nConversationType` (the DLG's `ConversationType` decides, as the declaration comment says) and the six ignore names are not read.

**No start range** (ADR-0018 amendment 14, which supersedes amendment 13). A scripted start never walks the caller: any kind of caller, any distance, either value of `bIgnoreStartRange`. The conversation starts where the creature stands. The 4 m run-up (`CONVERSATION_START_RANGE_MM`, `queue_conversation_approach`) is removed; `Action::StartConversation::approach` and `ScriptStats::conversation_approaches` remain only as retired saved fields. The player's click on a creature and `BeginConversation` are unchanged (the click route is unchanged).

**A start while busy**. Where the text above says a request made during a conversation is refused as `Busy`, that still holds for `BeginConversation` and the player's click. A scripted `ActionStartConversation` instead **stays at the front of the caller's queue and is tried again every tick** while a conversation is running or pending; it starts when the conversation ends, with no limit on the wait. **Except** a start whose caller is a trigger, waypoint, sound, encounter, store or camera (the player converses for it): it is refused `Busy` (ADR-0018 amendment 18). So is a start whose caller owns the running conversation and asks for that same conversation, unless the line showing is the last (no reply leads on to another line); provisional (ADR-0018 amendment 36); for a bark it owns, on any line (amendment 38). The companion banter trigger queues one start per qualifying banter and relies on only the first one playing.

**Queues around a conversation and KotOR II's start gates** (ADR-0018 amendments 44 and 46).
- Once in every tick of a conversation that is not a bark, paused or not, before it advances, each creature outside the party that is hostile to the party's leader (reputation 10 or lower), anywhere in the area and whatever its part in the conversation, loses its queued actions, its walk and the attack round it is making, with the hits not yet landed (`World::hostiles_stand_down`; seen in play of KotOR I, KotOR II from a behaviour description). Queued conversation starts, pauses and resumes stay, and so does a cast in progress (our choice). Party members and creatures that are not hostile, the owner included, keep their queues. The end of a conversation clears no queue and tells no enemy to go on.
- KotOR II (`GameTraits::start_clears_its_queue`): `ActionStartConversation` with `bDontClearAllActions` 0 clears its caller's queue as a script's `ClearAllActions` does, then queues the start. KotOR I clears nothing. The player-queue discard the description gives for a start executed during a conversation is not built (amendment 39).
- KotOR II (`GameTraits::start_needs_a_living_party`): a scripted start adds nothing, conversation or not, when the first party slot is filled and every member of the first three slots has no hit points left.
- A delayed script's start is made when the delayed script runs; no queue clear or strip removes the delayed script. Dropping such a start while a conversation runs (`GameTraits::delayed_start_dropped_while_talking`) is off in both games: it would lose a KotOR II scene; the start waits as above.

### `BeginConversation(sResRef = "", oObjectToDialog = OBJECT_INVALID)`

Requests a conversation owned by `OBJECT_SELF`. The listener is `oObjectToDialog` if it is a live entity, else the object that addressed the running dialogue hook, else the player. The resref is `sResRef` if set, else the resref of the `ActionStartConversation` that fired the running hook, else `OBJECT_SELF`'s own conversation. Returns `TRUE` when the request was accepted.

### Objects' own conversations

The `Conversation` field of the GIT instance, else of the template (creatures, doors, placeables), lowercase. The player has none.

## 4. Entries, replies and scripts

* **Starting entry.** Choose the first eligible entry in `StartingList`. If none qualifies, the conversation ends (`NoStartingEntry`).
* **Entry links.** Starting links and links following a reply are tried in list order. A link qualifies when its target is in range, its entry's speaker is available (section 5) and then its `Active` condition passes: the speaker is resolved first, and a link whose named speaker is absent is passed over without running its condition (ADR-0018 amendment 43).
* **Conditions:** an empty `Active` passes. Otherwise the script runs with the owner as `OBJECT_SELF`, source `ScriptSource::Dialogue(Condition)`; it passes when it completes leaving a non-zero `int`. A condition that aborts, runs out of instructions, is not loaded, completes without an `int`, or whose run is refused counts as **false**, is counted (`DialogueStats::conditions_failed`) and emits `DialogueConditionFailed { script, failure }`.
* **Entering an entry**, in this order:
  1. the node id advances (`DialogueNodeId`, one counter per world);
  2. the speaker and listener are resolved (section 5); in a cinematic conversation without an animated cut they turn to face each other; the player and party members it turns are remembered for the end (section 13);
  3. the entry's quest fields are applied (section 6);
  4. its `Script` runs (source `Dialogue(Node)`, owner as `OBJECT_SELF`);
  5. the conditions of its `RepliesList` run in list order; the passing replies, in list order, are the **offered** list (the script runs before the conditions);
  6. the line's length is computed (section 7);
  7. `DialogueNodeEntered` (with the offered replies and the custom tokens in force) and, except for a bark, `DialogueCamera` are emitted. A camera the entry's own script placed at once (`SetDialogPlaceableCamera`, step 4) is the entry's shot whatever its `CameraAngle` (ADR-0018 amendment 42).
* **The line ends** when its time runs out or a `SkipNode` is accepted: no offered reply ends the conversation (`Finished`); exactly one offered reply that has no text (no strref, or one whose talk-table entry is there but blank, ADR-0018 amendment 54; and no embedded string with more than white space: K1CP stores an empty one where the original files store none) is taken automatically, except a blank embedded string on a computer terminal, which waits as `[Continue]`; otherwise the conversation awaits a reply (`DialogueAwaitingReply`).
* **Taking a reply** (a `SelectReply`, or automatically). Emit `DialogueReplyChosen { index, reply, automatic }`, apply the reply's quest fields, and run its `Script`. Enter the first eligible entry in its `EntriesList`, or end the conversation (`Finished`). A player reply takes no time of its own.
* Conditions are evaluated once, when the situation arises (ADR-0016 decision 2): the offered list is stored and never re-evaluated while the player chooses.
* **KotOR II conditions and parameters (DLG v2, medium confidence, unverified in live play).** These fields occur only in KotOR II files, and a KotOR I conversation behaves exactly as above.
  * **Link conditions.** A link passes when `(Active, negated if Not) LOGIC (Active2, negated if Not2)`. `Logic` 0 or absent is AND and any nonzero value OR. Only named scripts count; an empty slot is left out and its `Not` ignored; one populated slot decides alone; two empty slots pass. The first populated slot runs, then the second always runs too, even when the first already settles the result, so its side effects happen. A failing condition counts as false and is not turned true by its `Not`: no source gives a rule for condition errors, and a condition that changes the conversation, open.
  * **Parameters.** Each populated slot, on starting-list links and ordinary links alike, binds its own five ints and string before it runs: `Param*`/`ParamStr*` on links, `ActionParam*` on nodes, the `b` set for the second slot. A missing int is 0 and a missing string is empty.
  * **Node scripts.** A node runs `Script` with its parameters, then attempts `Script2` with the second set, without checking the conversation between them; an empty action is skipped. The one guard is that the owner (`OBJECT_SELF`) still exists.
  * **Reading parameters.** `GetScriptParameter(n)` is 1-based and returns 0 for any index outside 1 to 5. The getters read the latest bound tuple: a script started synchronously (`ExecuteScript`) and its caller after the return read it, and so does any later ordinary call, until the next dialogue binding replaces it. The tuple is saved (`DialogueState::bound_params`), left out of a save while it is all zero and empty. Its value before any binding is unknown; Cotoroid reads 0 and "".
  * **Alien voice.** Applied when a conversation loads, to entries only. A positive `AlienRaceNode` picks the row of `alienvo.2da`; failing that, a positive header `AlienRaceOwner` gives the row for an entry whose `Speaker` is blank. The entry's `Emotion` row of `emotion.2da` has a `LABEL` that names the column of `alienvo.2da`; a non-empty cell is the voice resource, replacing the authored `Sound`/`VO_ResRef` (one name serves voice and lip sync). Otherwise the authored voice stands. Both tables are read from the module's stack and only for a conversation that asks; if either is missing or unreadable the authored voice stands and the entry is counted (`DialogueLoadReport::alien_voice_tables_missing`).
  * **Unskippable lines.** An entry with `NodeUnskippable` set cannot be skipped: the view says not skippable and a `SkipNode` is refused, in a conversation that is otherwise skippable; the skip policy `All` still skips it (provisional).
  * **Still open:** a condition that errors or changes the conversation, how `NodeUnskippable` combines with the header `Skippable`, initial parameter values before any binding, and the visual flags (`FacialAnim`, `PostProcNode`/`Owner`; `Emotion` and the alien race are held for the voice only), which need protocol work (ADR) before the frontend can act on them.

## 5. Speaker and listener

* **Speaker.** An empty tag or `OWNER` (any case) is the conversation owner. Any other tag resolves to the existing object with that tag nearest to the owner, ignoring case (squared 3D distance, ties to the lowest handle; the owner counts at distance zero; `PLAYER` is an ordinary tag). The speaker is resolved again when the entry is shown and for the entry a reply answers, before the reply's script; a failure ends the conversation `Finished` (ADR-0018 amendment 43). In a game whose `GameTraits::absent_speaker_passes_over` is false (KotOR II, provisional) a tag with no match uses the conversation owner instead, and the link is not passed over. Otherwise (KotOR I): if the tag has no match, count the unavailable speaker and try the next entry link (ADR-0018 amendments 22 and 26).
* **Listener** (ADR-0018 amendment 6, provisional):
  * an explicit `Listener` tag wins: `PLAYER` (`LISTENER_PLAYER_TAG`, a format convention of the references) is the player; any other tag is the first match in handle order. A tag that matches nothing is counted and treated as no tag;
  * with no explicit listener, the first line is addressed to the conversation's listener (the initial participant, normally the player); a later line by the same speaker keeps the previous line's listener; a line by a changed speaker is addressed to the preceding speaker;
  * a reply with text counts as a line spoken by the initial participant to the one who just spoke, so the entry after it is addressed to the player when its speaker is not the player. A reply without text (the automatic continue) is no line.
  * The player is therefore not turned for lines between two other creatures.
* `GetPCSpeaker()` is the main character in KotOR I, whoever leads and whether or not a conversation runs (medium), and the creature under direct control in KotOR II, so a companion that leads the party (medium): `GameTraits::pc_speaker_is_the_leader`, ADR-0018 amendments 37 and 41. `GetLastSpeaker()` is the object that addressed the running dialogue hook, else (in a conversation) the other party relative to `OBJECT_SELF`. `GetIsInConversation(o)` is true for the owner, the listener and the current speaker of a conversation in progress. `GetIsConversationActive()` is true while a conversation other than a bark is in progress. `GetLastConversation()` is the resref of the last conversation started.

## 6. Journal

`AddJournalQuestEntry(sTag, nState, bAllowOverrideHigher = FALSE)` sets the quest's state, by lowercase tag, unless that would lower it without the override; an unchanged state is no change. `RemoveJournalQuestEntry(sTag)` removes it; `GetJournalEntry(sTag)` reads it (0 when absent). Every change emits `JournalUpdated { quest, state, previous, source }`. A node's `Quest` / `QuestEntry` (0 when absent) applies as `AddJournalQuestEntry(Quest, QuestEntry, FALSE)`. The journal is world state (part of the save). Tags are not checked against `global.jrl` (the content checker does). Plot XP is counted per node and not awarded until an XP system exists.

A journal entry with an `XP_Percentage` pays that share of the `plot.2da` row of its category's `PlotIndex` when the quest's state changes to it (ADR-0018 amendment 10).

## 7. Line timing

The length of an entry's line, in ticks, is the first that applies:

0. **Camera animation:** a node with `WaitFlags` bit 1 and a camera animation of the conversation's camera model lasts that animation (`NodeTiming::CameraAnimation`).
1. **Voice-over,** unless an explicit `Delay` selects the line (`WaitFlags` bit 16): the WAV named by the entry's `Sound`, else its `VO_ResRef`, resolved in the module's stack at load, with a length from its header (`specs/formats/wav.md`): `round_half_even(ms × 60 / 1000)` ticks. `NodeTiming::VoiceOver`.
2. **`Delay`:** a `Delay` other than `0xFFFFFFFF` (none) and 0, which also beats a voice-over (any such `Delay` sets `WaitFlags` bit 16 at load; value 2 gates the voice wait; value 8 holds the end of the line while a screen fade runs, see below), read as whole seconds: `Delay × 60` ticks (reone, KotOR.js). `NodeTiming::Delay`.
2a. **Blank line:** no voice-over or sound named, `WaitFlags` 0, no `Delay`, and text known to be empty (none, no string reference and no embedded text, or a text of no characters): 0 ticks, so it ends on the next tick. A string reference whose length is unknown (no talk table) is not blank. `NodeTiming::Text`.
3. **Text length:** when the length of the line's text is known (the attached talk table's entry, else the first embedded substring): `clamp(4 × characters, 180, 1800)` ticks, 15 characters a second, 3 to 30 s (`TEXT_TICKS_PER_CHAR`, `MIN_TEXT_TICKS`, `MAX_TEXT_TICKS`; no reference has a rule). `NodeTiming::Text`.
4. **Default:** 180 ticks (3 s, KotOR.js `ENTRY_DELAY`). `NodeTiming::Default`.

**Fade clearing** (ADR-0029 amendment 16): an entry with no fade of its own (`FadeType` 0 or none), blank or not, clears a line fade out still in force at once; a reply with no fade does not; a script's fade (`SetGlobalFadeOut`) is never cleared.

**Wait for fade** (`WaitFlags` value 8): when a line with value 8 runs out of time while a screen fade is still holding or changing (the line's own or a script's), it does not end until the fade has reached its end; a skip still ends it. The voice-over, text and camera start on entry as for any line.

A line lasts at least one tick. An entry with `n` ticks entered in tick `t` is spoken in the snapshots of ticks `t .. t+n-1` and ends in the dialogue phase of tick `t+n`; a pause holds the line without stopping its count, and a line whose time ran out while paused ends in the first unpaused dialogue phase (ADR-0018 amendments 16 and 53). The talk table is attached by the frontend (`World::attach_talk_table`, the profile's `dialog.tlk`) before the first step; it changes rule 3, so runs compare equal only when both attach the same table (the CLI and the Godot adapter both do).

## 8. Flow control and the tick

The dialogue phase is **phase 6** of `World::step`, after the script phase (ADR-0012 section 3 gains it; ADR-0018 decision 6). In order:

1. A conversation whose owner or listener no longer exists ends `OwnerGone` (no script runs).
2. The player's accepted command of this tick: `AbortConversation` ends it `PlayerAbort`; `SelectReply` takes the reply.
3. Otherwise the line: an accepted `SkipNode` ends the line now; else the count goes down by one and the line ends at zero, but not while a script pauses the conversation. A `SkipNode` or `SelectReply` accepted in phase 1 is **dropped** (counted, `DialogueStats::inputs_dropped_paused`) when a script paused the conversation in the same tick before this phase (ADR-0018 amendment 2).
4. A start requested during this tick starts (when no conversation is in progress any more): `DialogueStarted`, then the starting entry.

Dialogue scripts run at the top level (not nested), against the tick's instruction budget like every run. Jobs they queue for "now" run in the next tick's script phase.

* `ActionPauseConversation()` / `ActionResumeConversation()` are actions on `OBJECT_SELF`'s queue; at the front they set or clear the pause of the conversation in progress (`DialoguePauseChanged`) or, with none, are counted and do nothing. A paused line cannot end (it counts down, and the camera's flight and the actors' clips go on; ADR-0018 amendments 16 and 53); `SkipNode` and `SelectReply` are refused (`DialoguePaused`). Clearing a queue while the conversation is paused keeps the first resume in that queue and nothing else, so the pause can still end (provisional; ADR-0018 amendment 9). A script's `ClearAllActions` also keeps every queued `ActionStartConversation`, so a start queued behind a combat round outlives the end-of-round AI's clear (provisional; ADR-0018 amendment 19).
* **Ending:** the conversation and the context are cleared first (so the end script can start another conversation), `DialogueEnded { reason }` is emitted, then the root `EndConversation` script (`Finished`, `NoStartingEntry`) or `EndConverAbort` script (`PlayerAbort`) runs with the owner as `OBJECT_SELF`, then the owner's end-of-dialogue hook (creature `ScriptEndDialogu`, placeable `OnEndDialogue`). While that hook runs, `BeginConversation` of the owner opens nothing (ADR-0018 amendment 40, provisional). `OwnerGone` and `ContentChanged` run nothing.

## 9. Commands (ADR-0018 decision 4)

| Command | Accepted when | Reject reasons, in check order |
|---|---|---|
| `SelectReply { actor, node, reply }` | replies are awaited for `node`, not paused, `reply` below the offered count | `UnknownEntity`, `NotInParty`, `NotLeader`, `NoConversation`, `StaleNode`, `NotAwaitingReply`, `DialoguePaused`, `NoSuchReply` |
| `SkipNode { actor, node }` | `node` is being spoken, the conversation is skippable, not paused | `UnknownEntity`, `NotInParty`, `NotLeader`, `NoConversation`, `StaleNode`, `DialoguePaused`, `NotSkippable` |
| `AbortConversation { actor }` | a conversation is in progress | `UnknownEntity`, `NotInParty`, `NotLeader`, `NoConversation` |

All three have the class `Dialogue`; the commandable flag does not apply (they change no queue or movement). Only the first accepted dialogue command of a batch acts; later ones in the same batch are rejected `StaleNode`. Every command gets one `CommandResult` (ADR-0013).

**Context table** (ADR-0014 decision 3 step 5; `control::context_permits`): `World` admits `Movement`, `Interaction` and class-less commands and refuses `Dialogue` (reported as `NoConversation`); `Conversation` admits `Dialogue` and class-less commands and refuses `Movement` and `Interaction` (`WrongContext`). A `Steer` with `Gait::Stop` is checked only through the leader step (ADR-0015 amendment 1), so a released key always stops. Starting a conversation stops the leader's steer (`SteerStopped { reason: Conversation }`). A bark changes neither the context nor the camera. Locks are unchanged: the `NoClicks` scope does not contain `Dialogue`.

## 10. Conversation kinds and cameras

* **Kind:** `Bark` when the starting entry chosen is bark-shaped: exactly one reply link, to a reply without text and without onward entries, or that shape padded with empty nodes, each with one link and none conditioned past the first, up to eight hops (ADR-0018 amendment 20), when the opening has a line (text, voice or sound; ADR-0018 amendment 24). Until the conditions have chosen an entry, and when none is chosen, every starting link is read; else `Computer` for `ConversationType` 1; else `Cinematic`. A bark runs the same flow (its single empty reply is taken when the line ends) but leaves the context `World`.
* **Camera ownership:** `ControlView::camera` is `Content` while a conversation other than a bark is in progress, else `Player` (ADR-0014 decision 9).
* **Directives:** each entered entry (not barks) emits `DialogueCamera { shot }` with the entry's `CameraAngle` (0 when absent), `CameraID` (when >= 0), the area's static camera of that id (GIT `CameraList` entry with that `CameraID`), `CameraAnimation` (when set and not 0 or 0xFFFF) and the root `CameraModel`. `SetDialogPlaceableCamera(n)` emits a shot with angle 6 (`PLACEABLE_CAMERA_ANGLE`) and camera id `n` during a conversation (counted and ignored otherwise). Where a camera is placed is the frontend's business; the core never draws a random camera.
* `AnimatedCut`, `CameraModel`, `AnimList`, and `StuntList` drive actor staging and participant animation dispatch (ADR-0018 amendment 1, ADR-0033): a conversation stages its `StuntList` participants when `AnimatedCut` is non-zero or it names a `CameraModel` (ADR-0033 amendment 1), or when every stunt model it names keys its `cutscenedummy` in area space in all its own clips; such a conversation sends a staged actor only those clips (ADR-0033 amendment 2). `ComputerType`, fades, and `AmbientTrack` are not interpreted; `WaitFlags` bit 1 controls camera animation timing (ADR-0029 amendment 1).

## 11. Text and tokens

Snapshots and events carry text as `DialogueText { strref, embedded }`; the core never stores or hashes text. `SetCustomToken(n, s)` stores a value (world state); the values in force when an entry is entered are frozen with the line (`DialogueNodeEntered::tokens`) and used by the dialogue text query (`Query::DialogueText`), which resolves the entry and the offered replies from the attached talk table (else the first embedded substring) and replaces `<CUSTOMn>`. Other tokens (names) stay as written: the core has no player name yet. The query is pure (ADR-0016 decision 2).

## 12. Content loaded with a module (ADR-0018 decision 2)

At load: every object's conversation; every string constant of a loaded script that names a DLG in the stack; closed over the scripts those conversations name (loaded too) until nothing new is found (`MAX_DIALOGUES`). Per conversation: the bytes' SHA-256, the typed view, and each entry's voice-over length. The area's static cameras by `CameraID`. Nothing is read during a tick. A resref built at run time (string concatenation) that is not a constant of a loaded script is not found: its start is refused `Missing` and counted.

## 13. State and saves

`DialogueState::reply_records` (ADR-0046): by DLG resref, the replies taken, the entries each taken reply led to, and the replies offered on the last visit to each entry. It travels across a module change, is left out of a save while empty, and gives `ReplyView::exhausted`. The walk stops at entries on the active conversation's path so returning to an earlier menu does not count unrelated topics there. **Hubs (ADR-0046 amendment 2).** A reply whose links have conditions keeps its last pick (`ReplyRecord::picks`): the entry it opened and the getter calls its conditions made, with their answers. When an entry offers replies the getters are called again; a pick whose answers moved is stale (`Conversation::stale`) and its reply is never spent. A reply with a checkable pick follows only that entry; one whose conditions called anything but getters and pure routines keeps the rule above.

`DialogueState` (serde): the conversation in progress (`Conversation`: id, resref, **digest**, kind, owner, listener, source, node, entry, speaker, listener of the line, text, offered replies, tokens, phase with the ticks left, timing, paused, skippable), the id counters, the custom tokens, the last resref, the orientation and head locks. `pending`, `hook` and `Conversation::input` are transient and empty between ticks (`DialogueState::is_settled`). Queued `StartConversation` and `PauseConversation` actions are saved with the action queues (ADR-0012 section 10). The journal is in the script state. **Facing (ADR-0018 amendments 6 and 7).** When a conversation (not a bark) starts, `Conversation::facing_restore` keeps where the player and each party member stand and how they face. When it ends by `Finished`, `NoStartingEntry` or `PlayerAbort`, each entry also records the facing at the end (before the end or abort script), and the map moves to `DialogueState::carried_facing` with `carried_until` = the end tick + `FACING_HANDOVER_TICKS` (90, 1.5 s); a conversation that starts first (a chain through `AssignCommand`, an action or a dialogue hook) takes the map over, keeping the older entries. Otherwise at `carried_until` each entity is turned back to the facing it had at the start only if it exists, is alive, stands within `FACING_RESTORE_RADIUS_MM` = 1000 mm (x/y) of where it stood at the start, and still has the facing it had at the end. A turn inside the conversation (by the conversation or a cutscene script) is undone; a move keeps the new place and facing; a turn after the end wins. `OwnerGone` (a module change, a destroyed owner) and `ContentChanged` restore nothing. Creatures that are not in the party are not restored. The three fields are left out of a save while empty (ADR-0031 amendment 15). `World::restore_dialogue` installs a saved state: a conversation whose resref is no longer loaded or whose digest differs ends `ContentChanged` at once and runs nothing.

## 14. Not implemented (counted or left to the fallback)

`SpeakOneLinerConversation`, `BarkString`, `ActionBarkString` (fallback); `GiveXPToCreature`, `GivePlotXP`; the K2 node fields (`Script2`, parameters, `Active2`, `Not`); private conversations; the ignore names of `ActionStartConversation`; module transitions during a conversation (ADR-0014 decision 6 ends the context with the old module); conversations started by the player clicking an object (the `Interact` command, Phase 3).
