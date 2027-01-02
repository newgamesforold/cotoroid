<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Conversations: starting, running and ending

Area: scripts and dialogue
Games: KotOR I partial (blank lines, voice/fade start, the wait-for-fade bit and who the hostile sweep empties Confirmed, the rest Provisional), KotOR II partial (who the hostile sweep empties Confirmed; hidden writers' notes, start-while-busy, world clocks, fades, speaker lookup, the facing locks and animation-table lookup Provisional; the rest of facing, poses, barks and aborting Not checked)
Last reviewed: 2027-01-02

A conversation is one run through a dialogue file (layout: [dialogue-files.md](../formats-saves/dialogue-files.md)). This page covers run time: who starts one, what a start does when a conversation is already open, how speakers and listeners are found, the order of link and script evaluation, what the world does meanwhile, line timing and fades, facing and poses, barks, and ending. The camera is in [conversation-camera.md](conversation-camera.md); voice-over and lip sync in [voice-and-lipsync.md](voice-and-lipsync.md). Scripts that start conversations run in the VM ([script-vm.md](script-vm.md)) and queue as in [action-queue.md](action-queue.md).

## Summary

- (both games) A conversation has an **owner**, the object whose dialogue file runs, and a **listener**, the other party. A start is a request; whether it opens depends on whether the owner already holds a conversation.
- (both games) A start made while a conversation is active either declines or never reaches a queue. A start queued earlier is decided by the owner's existing conversation. Ending a conversation leaves action queues alone.
- (both games) While a conversation runs, the game keeps emptying the queues of **hostile creatures outside the party**, anywhere in the area, on every update. Friendly and neutral creatures, and the party, keep theirs.
- (both games) A conversation does not stop world time. (KotOR I) A flag shields party members from attacks, damage and poison meanwhile; not checked for KotOR II.
- (KotOR I) The speaker is found before a link's condition runs. A link whose speaker is missing is skipped and its script never runs. KotOR II is described the same way, but a second reading points the other way (see KotOR II).
- (both games) Voice, subtitle, camera, fade and line timer all begin on node entry. The wait-for-fade bit holds only the step to the next node.
- (KotOR I) Participants turn to each other by a conversation-only path and receive talking and listening pose requests.
- Everything not marked Confirmed is Provisional.

## KotOR I

### Starting

Three routes open a conversation: an immediate script call on an object, a start action queued by a script, and the player's click. Each picks an owner and a listener (normally the owner is the non-player side), then meets the **start gate** below. A queued start carries a target, a dialogue file (empty means the owner's own), a private flag and options such as ignoring the start range. The checks a queued start makes when it reaches the front of its queue are in [engine-actions.md](engine-actions.md).

For callers that cannot converse (area triggers and similar), reference engines have the player act as the caller (Provisional; `reference engine`, KotOR.js `002dfe03b9a59ad2adda6404d9632fc78d5bedff`; Cotoroid adopts this, see In Cotoroid). What the private flag changes beyond the gate is Unknown.

### Starting while a conversation is active

All Provisional (`behaviour description`). The one thing seen in play is the outcome when a queued start meets a free owner, described last.

| Case | Outcome |
| --- | --- |
| Immediate start, nothing queued, a player conversation active | Declined within the call; no retry is scheduled. Same or other file. |
| Gate reached on an owner that already has a conversation | Nothing opens and the running one is kept. Same or other file. |
| Script runs a start during a conversation | It puts nothing in any queue, whether it runs on the owner, the listener or a bystander. Anything waiting in the player's own queue is discarded first. |
| Start queued before the conversation began, reached during it | It runs to its attempt, with its own authority (private or not), then meets the gate row above. A busy condition can push it back to the head of its queue for another pass. |
| Start evaluated after the conversation closed | May open a new conversation. |
| Start triggered from the last reply's own script | The script fires while the conversation still counts as open, so the start is refused. |

- A queued entry pushed back by a busy condition has no known attempt limit or time limit. Which busy conditions exist, and whether an ordinary conversation sets one, is Unknown.
- **Queued start meeting a free owner** (original play): a second conversation opens. The shown conversation switches to it, the first stays marked as in conversation, and after the second ends nothing is shown while the first is still marked. A private request behaved the same. The first one's later fate is Unknown.

### Queues around a conversation

| Event | Effect on queued actions (Provisional, `behaviour description`) |
| --- | --- |
| A conversation ends | None. Whatever is queued for owner, listener or other speakers stays. |
| A conversation is running | The area is swept on every update, see the next section. |
| Player's queue holds clear, jump, start; then a movement input arrives | If the input is handled first, it removes the interruptible entries (jump and start included) and queues the move; the scene is lost until its trigger is entered again. If the entries run first, they proceed and the conversation then governs input. Whether continuous steering does the same is Unknown. |

### The hostile sweep

Confirmed in KotOR I (`original play`): during a conversation a hostile creature outside it and a hostile owner both lose a waiting action at the next update, while creatures that are not hostile, the owner included, keep theirs. What KotOR II play shows is under [KotOR II](#kotor-ii). The rest of this section is Provisional (`behaviour description`).

**Who.** Every creature in the active area that is outside the player's party and whose reputation toward the party leader is no higher than 10. There is no distance limit. Whether the creature owns the conversation, listens, speaks or is named by a line makes no difference. A creature linked to a matched creature loses its pending link state with it. Party members and everyone with a reputation above 10 are left alone, including a friendly or neutral conversation owner.

**What.** The creature loses all its queued actions that accept cancellation. Its combat targets are reset, its posture goes to idle and its pending combat reactions are dropped. If it is part-way through a combat round, the swings of that round that have not yet fired are cancelled; effects already applied stay, and the round's own timer runs out without further swings.

**When.** At each update during a player conversation, whether or not the line has just changed. It goes on while a line is waiting for its voice or timer, and while the conversation is paused, by a script's pause action or by the player pausing the game. Showing an entry, choosing a reply and closing the conversation add no sweep of their own.

**Order within a step.** In an update the sweep comes before the next entry advances or its scripts run. Reply scripts run when the reply is chosen. So what an entry or reply script queues is not removed in that same step. On a party member or an owner that is not hostile it then stays: a pause, an action and a resume queued there all survive. On a hostile creature it is removed by the very next update, and removing a queued resume also clears the conversation's pause.

**Effect.** By this rule a hostile creature cannot get an attack under way while a conversation runs. The descriptions of the world clocks agree with this.

**Afterwards.** The enemy takes up the fight again by itself, also against a player who stands still. In one fight it attacked 2 s after the conversation ended (Confirmed, `original play`).

The sweep also runs in conversations with an animated camera and in computer conversations. It does not run for a one-line bark, which opens no player conversation.

### Speaker, listener and animation participants

All Provisional (`behaviour description`).

**Speaker tag.** Empty, or the owner word in any case, gives the owner without a search. Any other tag is searched in the owner's area, case-insensitive, nearest valid match. The player word gets no special handling here.

**Listener tag** (entries and replies): empty keeps the default listener; the owner word gives the owner; the player word gives the active player; any other tag is searched in the area. A tag that matches nothing leaves the listener unset and the conversation goes on.

**Animation participants:** the player word, the owner word and the two party-slot words resolve directly, anything else is searched in the area, nearest first. A miss logs an error, yields an invalid object and never aborts.

**Order of steps**

1. Starting list, link by link in list order: find the target entry's speaker; only if found, run the link's condition. A missing speaker skips the link and its script does not run.
2. No starting link passes: abort, no entry shown.
3. Showing the chosen entry: find a non-empty, non-owner speaker again; a miss now aborts. Then resolve the listener and animation participants.
4. Building the reply list: resolve each reply's listener and participants, tolerating misses.
5. After a reply is picked: re-check the speaker of the current entry, run the reply's action script, then walk its entry links with the same speaker-then-condition order.
6. No link yields an entry: the reply's script has already run; the conversation ends normally.

What camera framing is used with a missing listener is not specified. Whether an entry's own script precedes its replies' conditions is Unknown; reference engines disagree (xoreos and reone put conditions first, KotOR.js the script; xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`, KotOR.js `002dfe03b9a59ad2adda6404d9632fc78d5bedff`).

### What the world does during a conversation

A conversation sets a state of its own and does not pause the game, so game time, creature AI and presentation timers keep running unless the player pauses by hand. All Provisional (`behaviour description`, medium to high).

| Keeps running | Held while the flag is set (party members only) |
| --- | --- |
| Delayed script continuations, whether set by a node script or earlier | Attack actions of party members |
| Movement and queued actions of participants, commanded objects and bystanders (hostile creatures excepted: the sweep above) | Damage and hit reactions of party members |
| Jumps; forced moves, whose timeout (30 s default) can still warp the creature | Aggro reactions of damaged party members |
| Combat round timers, effect expiry, regeneration | The snap that returns a party follower to the walkmesh |
| Danger entries (30 s), alert timer (30 s), perception memory (60 s) | Poison damage: ticks are skipped and the next one is moved later |
| Ambient animations on creatures outside the conversation | |

Non-party creatures can still take damage, and those not hostile to the party keep their attacks. The per-action gate does not stop hostile ones, but the sweep above empties their queues on every update (Confirmed) and cancels the hits not yet landed (Provisional). Closing the conversation clears the flag, and the held items resume from the current time with no catch-up burst. Plain, cinematic and terminal conversations share these rules (medium).

**Pausing from a script.** The pause action holds node progression on the target, if the creature is alive and able to act. The resume action ends the hold and advances the dialogue. World time, delays, waits, movement and animation are untouched.

### Line timing

On entering a node, voice-over, subtitle, camera framing, the fade and the line timer start together; nothing about a fade postpones the voice. A pause before the first line comes earlier: the start action is still queued, or a participant is not ready (readiness is rechecked about once a second). No hold for a world fade or the first camera shot exists (Provisional).

- **Blank entry** (no explicit delay, sound, voice file, text, or wait flags): zero hold, not a default of seconds (Confirmed, `original play`).
- **Reply floor:** a reply with zero computed length and no delay gets about 10 ms; a skipped empty reply gets none (Provisional).

How an ordinary line's length is built from voice, delay and text is Unknown beyond the blank case.

### Fades and the wait-for-fade bit

Fade types: 1 instant out, 2 instant in, 3 timed in, 4 timed out.

| Item | Rule (Provisional unless stated) |
| --- | --- |
| Length | Types 1 and 2 force length 0 on load. Types 3 and 4 keep it. |
| Start | Elapsed time starts at 0.1 s. In-fades jump to full cover, out-fades to clear. |
| Hold | Opacity stays at its start value while elapsed is at or below the delay (so about delay minus 0.1 s). |
| Ramp | Then linear over the length, no easing. Elapsed grows by the frame step, ignored for steps over 5 s. |
| Wait-for-fade bit (value 8 of the wait flags) | While the node's fade runs, advancing to the next node or the replies is blocked, even after voice and timer finish. With the bit clear, fades are not consulted. No other effect. (Confirmed, `original play`) |
| Entry with no fade type | Resets the dialogue fade first, clearing an earlier line fade-out. A reply with no fade type does not. A script's global fade is a separate panel and is never cleared. |

### Facing, talking and listening

The ordinary case: both participants are valid creatures, turning is allowed, no special mode. Provisional (`behaviour description`, medium).

**Roles.** The pair for a new line is its speaker and its explicit listener. Without one: the first line goes to the initial participant; a repeat speaker keeps it; a new speaker addresses the one who spoke before.

**Facing.**
- Both turn toward each other through a conversation-only path, not the movement turn rate. Where head-following is allowed the body may hold still while the partner is within head range, else turns just far enough, with a small margin. Attention can target the partner separately.
- No universal turn duration is known; a 0.3 s easing is not established.
- Two independent locks per actor: a body lock removes it from conversation turning; a head lock removes head-following (and clears its attention target when newly set on an eligible creature). A body-locked speaker leaves the other participant still turned. A head lock alone leaves body turning on, and the body may face the partner directly.
- Facing and attention requests go in before the line's camera setup. That orders requests only; a cut need not wait for the visible turn.

**Poses.**
- At the ordinary refresh, an eligible speaker without authored animation gets a talking request and an eligible listener a listening request, with injured variants on one branch (threshold Unknown). Whether they show depends on actor and resources.
- An actor in the node's authored animation list is excluded from those defaults. A new or changed looping entry gets a looping request, a one-shot entry a one-shot request. An unknown kind does not restore the default. An unchanged assignment is not reissued. Removal returns the actor to neutral first.
- Not every creature present receives a listening pose.

**Reply wait.** Three separate points, each different:

| Point | What changes |
| --- | --- |
| Choices appear | Roles swap (previous speaker now listener, local participant prospective speaker); facing and camera update. For a plain, unvoiced line with non-blank choices, poses are not refreshed: the last speaker may keep talking posture and the last listener listening posture while choices show. |
| A reply is previewed | Authored assignments and poses refresh for the prospective roles. |
| A reply is accepted | Its explicit listener is taken, else the current speaker; the initial participant is the speaker; poses refresh, then facing and camera. The next line then applies its own roles. Intermediate requests need not be visible. |

Do not settle anyone to idle merely because the menu appeared. Voiced lines and special reply paths are Unknown.

### One-liners (barks)

Nothing established covers how the original treats a one-line conversation (a spoken line that opens no dialogue view). Cotoroid infers it from the file's shape (see In Cotoroid). Script, camera and control context for such a line are Unknown.

### Ending and aborting

- An empty starting list aborts without showing a line. A reply whose links give no entry runs its script and then ends the conversation.
- Closing clears the conversation-active flag and releases the party shield at once. Queues are untouched. The shared list of names a start asked to ignore is emptied and the leader flag turned off (Provisional).
- A start from an ending reply's script is refused; after closing, a start can succeed (see the table above).
- Which routes abort a conversation in the original, and what each runs, is Unknown.

## KotOR II

Checked: start-while-busy, the hostile sweep, the world clocks, fades, speaker lookup, the two facing locks and where conversation animations are looked up. Not checked: the rest of facing, speaker and listener poses, reply wait, barks, aborting.

**Start while busy** (Provisional, `behaviour description`; the second and last steps rest on less evidence). Order of decisions:

1. A scripted start fired mid-conversation queues nothing for its object (owner, listener or other), same file or another.
2. Before that, whatever waits in the player's own queue is cleared.
3. The request may opt out of a further clearing done when the action is queued. Without the opt-out, the clearing hits the requested target's queue, which the description also calls the queue the new entry goes to; the player-queue clearing in step 2 happens either way, and the target is the requested object even when the owner chosen later is another. The same description says the action is queued on the caller, so which object is meant is unclear.
4. A start queued before the conversation is evaluated in full when its queue reaches it, with its own authority (private or not), and the owner's existing conversation then decides: declined if one exists, opened for a free owner.
5. Pushed back to the head of its queue: an entry hitting a busy condition, or one that needs a lookup that is unavailable (the pass ends). No attempt or time limit is known.
6. A start requested from a delayed script is judged at the moment the script fires: queues nothing if a conversation is active, queues normally otherwise. A delayed script sits in no action queue, so clearing queues or conversation progress cannot cancel it.
7. A start is also dropped, conversation or not, when the first party slot is filled and each counted member of the first three slots has no health left. An empty first slot, or any counted member with health, passes. (Provisional, low.)
8. Ending order: the selected reply's script runs while advancing, before the conversation counts as ended; the end-dialogue script then runs, ahead of the old owner's conversation being released; the active state clears when the presentation closes, which on one path comes before advancing an ending choice and otherwise together with the release. Either script's start for the same owner therefore meets that owner's conversation and is declined.
9. A start on a free owner opens a conversation despite another being active.

Unknown: which path an ordinary player choice takes; which conversation is then shown and what becomes of the first; the result of a movement input against a waiting clear-jump-start sequence; and what is seen in play when a delayed start comes due while the conversation that set it is still open (step 6 is not confirmed in play).

**The hostile sweep.** Confirmed (`original play`): during a conversation a hostile creature outside the party loses a waiting action, and one ordered to attack the player loses the attack at once, while a neutral creature keeps its action; this goes on while a script holds the conversation paused. Described as in KotOR I for the rest: the whole area, no distance limit, no role filter; party members and non-hostile owners are spared (Provisional). An enemy stopped by the use of a terminal was back in the fight within half a second of its end, though the player did nothing (Confirmed, `original play`).

**World clocks.** A conversation sets its own flag and leaves the global pause alone, as in KotOR I (Provisional, medium). Delayed script continuations, temporary effect durations, forced-move timeouts and the 30 s danger window all count against world time. Pausing and resuming a conversation from a script both need the target to be commandable; a target that is not refuses both. Whether party members are shielded from attacks, damage, aggro reactions and poison ticks while the flag is set is **not checked**.

**Line start and fades.** The same as KotOR I for everything starting together on node entry, the length rule, the direction of each type, the wait-for-fade bit, the separation from a script's global fade, the blank entry's zero hold and the absence of a hold for a world fade (Provisional, medium). One difference: an entry with no fade type resets the dialogue fade, **and so does showing the list of replies**; choosing a reply starts a new fade only if the reply has one and resets nothing. The initial elapsed value and the frame-step cap were not confirmed for this game.

**Facing locks and animation lookup.** The body-facing lock and the head-follow lock are separate controls in KotOR II too: switching one on or off leaves the other alone. Switching a head-follow lock on for an eligible creature clears its current look-at target at once; repeating it does not clear again. Conversation animation ids offset by 10000 are looked up in the dialogue-animation table; other ids are looked up in the general animation table. (Provisional, `behaviour description`.)

**Writers' notes in braces.** Several thousand lines, replies and names in the game's text hold notes from the writers in curly braces: a tone, a page number, a hint. More than a thousand lines are nothing but a note, and most of those with a set camera have their length given by hand, as wordless lines do (Confirmed, `content structure`). That the game leaves the notes out on screen, in the message log and in names, and does not count them for a line's length, is Provisional (`behaviour description`); the reference engines leave them out too. An unvoiced line of this kind without a length of its own ends at once in a conversation without `AnimatedCut`; any other unvoiced line without a set length lasts a second and about a ninth of a second for each character (Provisional, `behaviour description`). KotOR I's text has no braces.

**Empty talk-table entries.** Over a hundred replies name a talk-table entry that exists but is empty (Confirmed, `content structure`).

**Conversations behind a film.** A script may ask for a film and start a conversation in the same run. Game time is said to stand still while the film plays, and the conversation then to wait a moment until everyone is ready, up to a second and a half, in which time goes on and what the script put off by a fraction of a second happens (Provisional, `behaviour description`). That fits one such scene, in which it takes effect before or during the scene and not after it (`original saves`).

**An empty terminal page.** A page of a terminal without text, whose only reply has none either, is said to pass by itself (Provisional, `behaviour description`).

**Speaker lookup.** Described as in KotOR I: the speaker is found before the link's condition runs and a missing one skips the link. Each link can carry two conditions (a second script, a negation for each and a combining rule), and neither runs when the speaker is missing. The lookup keeps what it resolved for the conversation, checks that an object is still in the owner's area within a distance limit and refuses one that already takes part in another conversation (Provisional, medium). This conflicts with the earlier reading that a speaker tag matching nothing is spoken by the owner and its link is not skipped, which fits openings whose first lines come from a speaker not yet in the area. Which reading holds is Unknown; both are Provisional.

## Edge cases

- A queued start held back by an unidentified busy condition has no known limit on passes (Provisional).
- A start from an end script is declined in both games, for different reasons: in KotOR I the active flag is still set; in KotOR II the old owner's conversation is not yet released.
- A queued scene in the player's own queue can be erased by a movement input handled first.
- A missing speaker aborts at the moment an entry is presented or a reply handled; while a link is being chosen it merely skips that link.
- A missing listener or animation target never aborts.
- A forced move whose timeout falls inside a conversation still warps.
- A line with the wait bit and a running fade outlasts its voice and timer.
- A chain of blank entries passes without pause.
- (Both games, Confirmed) Actions queued on a hostile creature outside the party during a conversation last until the next update; on a friendly or neutral owner they stay.
- (Both games, Provisional) A hostile creature anywhere in the area, however far from the conversation, loses its queue on every update.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Immediate start declined; queued start decided by the owner's existing conversation | Provisional | Provisional | behaviour description |
| Queued start on a free owner opens a second conversation, first stays marked | Provisional | Not checked | original play |
| Scripted start while busy queues nothing | Provisional | Provisional | behaviour description |
| Ending leaves queues alone | Provisional | Provisional | behaviour description |
| Opt-out of second clearing; delayed-script start rule | Not checked | Provisional | behaviour description |
| A scripted start needs a party member with health left | Provisional (see [engine-actions.md](engine-actions.md)) | Provisional | behaviour description |
| An update clears the queue of a hostile non-party creature, whether it owns the conversation or stands outside it; creatures that are not hostile keep theirs | Confirmed | Confirmed (a hostile owner Provisional) | original play; behaviour description; synthetic test, suite `conversation_queues.rs` |
| The sweep has no distance limit | Provisional | Provisional | behaviour description |
| The sweep runs while a script holds the conversation paused | Provisional | Confirmed | original play (KotOR II); behaviour description |
| The sweep runs before the entry's scripts and while the player has paused the game; party members are spared | Provisional | Provisional | behaviour description |
| An enemy attacks again by itself after the conversation | Confirmed | Confirmed | original play |
| The sweep cancels the unfired swings of a combat round under way | Provisional | Provisional | behaviour description |
| Speaker found before link condition; missing speaker skips the link | Provisional | Unknown (two readings) | behaviour description; reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`); synthetic test, suite `dialogue.rs` |
| Missing speaker spoken by the owner | Unknown | Unknown (two readings) | behaviour description |
| Listener and participant lookup, non-fatal misses | Provisional | Provisional | behaviour description |
| Conversation leaves world time running | Provisional | Provisional | behaviour description |
| Party attacks, damage and poison held; others unaffected | Provisional | Not checked | behaviour description; synthetic test, suite `conversation_party.rs` |
| Pause action holds node progression only | Provisional | Provisional | behaviour description; synthetic test, suite `dialogue.rs` |
| Voice, subtitle, camera, fade, timer start together | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Wait-for-fade bit holds only the advance | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II); synthetic test, suite `dialogue_fade.rs` |
| Blank entry lasts zero time | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Fade shape; fade-type-0 clearing | Provisional | Provisional (start offset and frame-step cap not checked) | behaviour description; synthetic test, suite `dialogue_fade.rs` |
| Showing the reply list also resets the dialogue fade | Provisional (it does not) | Provisional | behaviour description |
| Ignore-name list emptied when a conversation ends | Provisional | Not checked | behaviour description |
| Conversation facing path, locks, request order | Provisional | Not checked | behaviour description; synthetic test, suite `dialogue_facing.rs` |
| Pose requests; reply wait leaves poses alone | Provisional | Not checked | behaviour description |
| Body-facing and head-follow locks are separate; a new head-follow lock clears the look-at target; animation ids offset by 10000 use the dialogue-animation table | Provisional | Provisional | behaviour description |
| Entry script versus reply conditions | Unknown | Unknown | reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`, KotOR.js `002dfe03b9a59ad2adda6404d9632fc78d5bedff`; they disagree) |
| Writers' notes in braces stand in lines, replies and names; lines of notes only are timed like wordless ones | no braces in the text | Confirmed | content structure |
| Notes in braces are not shown, logged or counted for a line's length | no braces in the text | Provisional | behaviour description; content structure |
| Length of an unvoiced line without a set length | not checked | Provisional | behaviour description |
| Game time stands still during a film; the conversation behind it waits up to a second and a half | not checked | Provisional | behaviour description |
| An empty terminal page with an empty only reply passes by itself | not checked | Provisional | behaviour description |
| What a script puts off by a moment beside a film and a conversation takes effect by the scene's end | not checked | Provisional | original saves (state after the scene) |

## In Cotoroid

Runtime: [specs/dialogue.md](../../../specs/dialogue.md); decision: [ADR-0018](../../adr/0018-dialogue-runtime.md). Departures and chosen values:

- A queued scripted start is tried again each tick from the head of the caller's queue; immediate starts and the click are refused ([section 3](../../../specs/dialogue.md)).
- A scripted start never walks the caller to the target.
- Non-conversing callers (triggers and similar) make the player the caller, as KotOR.js does.
- An entry's script runs before its replies' conditions (chosen).
- Line length when not blank: voice, else explicit delay, else text length, else 3 s (chosen; [section 7](../../../specs/dialogue.md)).
- Barks are recognised from the opening's shape, without changing the control context ([section 10](../../../specs/dialogue.md)).
- KotOR I: a drawn body whose head follows its partner holds while the partner is within the head's range and otherwise turns only enough to bring the partner within it; the injured talk and listen variants are not built because no threshold is known ([ADR-0029](../../adr/0029-presentation-state.md) amendment 25).
- A speaker is found before the link's condition runs, the nearest object with the tag to the owner speaks, and the speaker is found again when the entry is shown and before a reply's script. A failure at that point ends the conversation as finished (the original's exact end reason is not stated). For KotOR II Cotoroid applies the same order and lookup, a choice, but lets the owner speak a tag that matches nothing ([section 5](../../../specs/dialogue.md), field `GameTraits::absent_speaker_passes_over` in [specs/games.md](../../../specs/games.md)).
- (Both games) The sweep runs as described, once a tick. A hostile creature keeps a queued conversation start, pause or resume and a cast in progress (chosen). When the conversation ends nothing tells an enemy to go on; its own scripts do. See [specs/dialogue.md](../../../specs/dialogue.md) section 3 and [ADR-0018](../../adr/0018-dialogue-runtime.md) amendment 46.
- (KotOR II, Provisional) Which queue the original's start clears is not settled (see KotOR II, step 3); Cotoroid's start with `bDontClearAllActions` 0 clears its caller's queue, as `ClearAllActions` does. The clearing of the player's own queue when a start runs mid-conversation is not done. (KotOR I) A start clears nothing. See [ADR-0018](../../adr/0018-dialogue-runtime.md) amendments 39 and 44.
- (KotOR II, Provisional) Departure: the description drops a start a delayed script makes while a conversation runs; Cotoroid holds this off (`delayed_start_dropped_while_talking`) and the start waits, because a scene that marks itself played before it starts would otherwise be lost. (Both games) The wider description, that any scripted start during a conversation is dropped, is not adopted. See [ADR-0018](../../adr/0018-dialogue-runtime.md) amendments 39 and 44.
- A reply list resets no fade in either game; KotOR II's reset is not applied ([ADR-0029](../../adr/0029-presentation-state.md) amendment 16).

- (KotOR II) Notes in braces are taken out of lines, replies and names, and a line that was only a note, with no voice, delay or wait flag, passes at once ([ADR-0018](../../adr/0018-dialogue-runtime.md) amendment 48). A terminal page with no words and one blank reply passes at once (chosen, amendment 51). A conversation that a script starts beside a film begins half a second after the film was asked for (chosen, amendment 50).
- (Both games) A line or reply whose talk-table entry exists but holds nothing except spaces is treated like one without a text, so a lone reply of that kind is taken by itself (chosen, [ADR-0018](../../adr/0018-dialogue-runtime.md) amendment 54).

## Open questions

- (KotOR II) Are notes in braces hidden everywhere, and what is shown for a line that is only a note?
- (KotOR II) When does a conversation started beside a film begin, and does time pass under the film?
- (KotOR II) What does a terminal show for a page without words whose only reply is blank?
- (KotOR I) What does the private flag change beyond the start gate?
- (KotOR I) Which busy conditions push a queued start back, and does an ordinary conversation set one?
- (KotOR I) What happens to the first conversation after a queued start opens a second on a free owner?
- (KotOR I) Does continuous steering erase a waiting scripted scene as a click does?
- (KotOR I, KotOR II) Does it cancel the hits a hostile creature has not landed yet?
- (KotOR I) How is a normal line's length built from voice, delay and text, and does an entry's script precede its replies' conditions?
- (KotOR I) How long is the visible turn, and what is the head-turn limit?
- (KotOR I) How do voiced lines and special reply paths behave in reply wait?
- (KotOR I) How does the original treat a one-liner?
- (KotOR I) Which routes abort a conversation, and what runs for each?
- (KotOR II) Does a speaker tag that matches nothing skip the link, or does the owner speak it?
- (KotOR II) Is a start from a delayed script really lost in play when the conversation that set the delay is still open?
- (KotOR II) Which presentation path does an ordinary player choice take, and what becomes of a displaced first conversation?
- (KotOR II) What does a movement input do to a waiting clear-jump-start sequence?
- (KotOR II) Which queue does the start's opt-out discard clear: the caller's or the requested object's?
- (KotOR II) Are party members shielded during a conversation as in KotOR I?
- (KotOR II) The rest of facing, speaker and listener poses, reply wait, barks and aborting are not checked.
