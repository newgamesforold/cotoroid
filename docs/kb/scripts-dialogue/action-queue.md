<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Action queues, deferred script work and the queues across module changes

Area: scripts and dialogue
Games: KotOR I partial (admission, clearing, animation orders, door and placeable states and kept-module returns Provisional; a few deferred-work rules and one kept-module return rule Confirmed), KotOR II partial (queue-entry gate, clearing, animation orders, combat cancel, deferred-work ordering, the requested and committed door state, object-use cancel cleanup and creature and effect rules on return Provisional; the rest Not checked)
Last reviewed: 2026-12-20

Every creature, door and placeable has an action queue that scripts fill with the `Action...` routines and empty with `ClearAllActions`. The engine also keeps a timed list of deferred script work from `DelayCommand` and `AssignCommand`. This page says how orders are admitted, run and cleared, what an uncommandable object does, how animation orders and door states behave, and what happens to both lists when the player leaves a module and returns. Related: [script-vm.md](script-vm.md), [engine-actions.md](engine-actions.md), [conversations.md](conversations.md).

## Summary

- Script orders are **queued** (appended at the tail) or **immediate** (clear first, then take the head). Neither promises an instant visible result.
- Only the front order works. An animation order's own clock starts when it reaches the front.
- **Commandability is judged when an order is issued, never when it later runs.**
- A clear removes the orders that accept cancellation. Orders refuse cancellation only through a lock applied while they run.
- A negative-duration animation request is not an order: it asks for the animation state at the call and ignores the queue and the commandable gate.
- Doors and placeables keep a requested state and a committed state apart. Logical openness and collision follow the committed one.
- Deferred work runs after the code that scheduled it, as the object it was assigned to.
- Leaving a module the game keeps saves its deferred work, object queues and timed effects; they return with their original deadlines on the live game clock. A module the game does not keep loses them.

## KotOR I

### Queued and immediate orders

| Form | Effect (non-negative duration) |
| --- | --- |
| Queued: `ActionPlayAnimation`, `ActionDoCommand`, `ActionStartConversation`, move and jump actions | Appended at the tail; earlier orders untouched |
| Immediate: `PlayAnimation` | Runs the same clearing step as `ClearAllActions`, then inserts at the head |

Clearing leaves behind any order that refuses cancellation, so an immediate order can end up behind it. An enabled, cancellable `ActionWait` is cleared at once by an immediate animation request; a queued one appends behind the wait. **Provisional** (`behaviour description`).

### What a clear removes

Orders made by conversation starts, deferred callbacks, animation requests and movement accept cancellation, started or not. A clear on a commandable actor removes every such order from head to tail. Removing a conversation start also drops the pending-conversation state. An order refuses cancellation only through a lock taken while it runs: an active jump, certain stages of a cast, a conversation pause, or a group-wide lock. Its kind alone never makes it immune. **Provisional.**

So on a commandable actor a script that queues a conversation start and then calls `ClearAllActions` or an immediate animation loses the conversation. A queued animation in the same place appends after it and the conversation survives. Cotoroid chooses otherwise for `ClearAllActions`; see "In Cotoroid".

### How an order ends

| Way | Result |
| --- | --- |
| Completes | The next order becomes eligible. An animation order on a creature also resets speed to 1 and asks for the ordinary base animation. |
| Cleared | Removed if it accepts cancellation. A cancelled animation gets no reset; what replaces it decides the pose, and the held pose and blend-out are Unknown. |
| Cancelled while using an object | If the object is mid-way through an opening stage, the stage is undone: an open placeable is asked to close and its presentation speed returns to 1. Without a stage in progress nothing happens. |
| Precondition fails | Targets and destinations must still be valid when the order reaches the front. Per-kind outcomes are Unknown. |

All **Provisional**.

### Commandability

`SetCommandable(FALSE)` applies at once for the rest of the same script run. Orders queued before it stay and run in sequence.

| While uncommandable | Result |
| --- | --- |
| `ClearAllActions` | Refused; queue left intact |
| `ActionStartConversation`, `ActionDoCommand` | Refused; a callback's pending state is discarded |
| All four jumps (`ActionJumpToObject`, `JumpToObject`, `ActionJumpToLocation`, `JumpToLocation`), also through `AssignCommand` | Refused |
| `ActionMoveToObject`, `ActionForceMoveToObject`, `ActionWait` | Refused |
| Animation requests with non-negative duration | Refused, no clear |
| `ActionMoveToLocation`, `ActionForceMoveToLocation` | Admitted |
| Negative-duration animation, ids 0 to 32 | Direct path, unaffected |

**Provisional** (`behaviour description`).

An order admitted earlier runs later even if the creature is uncommandable by then, and even during a conversation, except on a creature hostile to the party: a running conversation keeps emptying its queue ([conversations.md](conversations.md)). A clear issued while uncommandable cannot remove it; one issued while commandable can. The ordinary target and destination checks still apply. **Provisional**, except that a conversation empties a hostile creature's queue, which is Confirmed in both games (in KotOR II not for a hostile creature that owns the conversation, which is Provisional).

Consequences for scripts: raise commandability before repositioning, or issue the order before lowering it. A clear followed by a jump on a creature still uncommandable changes nothing.

Under a group-wide lock, and for queued movement issued while uncommandable and then cleared, the outcome is **Unknown**.

### Looping animations and tail order

A positive-duration `ActionPlayAnimation` appends. Behind an active long or indefinite loop, later moves and jumps wait in tail order and do not displace it. A commandable creature ends the loop with a clear or with the clear inside an immediate positive-duration animation, then queues the next order. **Provisional.**

### Script animation requests

Arguments: animation id, signed speed, duration in seconds; defaults 1 and 0. The id maps to a clip in a way that depends on the object: full mapping, unsupported object kinds and fallbacks are **Unknown**.

**Direct request.** A creature, an id from 0 to 32 and a negative duration: the animation state is requested at the call. Nothing is queued, cleared or sped up. Queued and immediate forms behave alike. Whether the pose persists is **Unknown**. **Provisional.**

- A walking humanoid asked to talk this way keeps its movement order, and the next locomotion update can overwrite the request before the talk plays. It arrives walking.
- During a plain wait, the same request leaves the wait and its continuation untouched; the talk may keep playing after the wait ends.
- A speed of 1.75 changes nothing on either path.

**Animation order.** It runs for a time that depends on its clip:

| Case | Time the order holds the queue |
| --- | --- |
| One-shot clip, speed other than 0 | clip length divided by the absolute speed |
| Speed exactly 0 | clip length |
| Looping clip, duration above 0 | the duration, speed ignored |
| One-shot clip, duration above 0 | clip length rule; the duration is ignored |
| Duration 0 | clip length rule |
| Clip length missing or not positive | 1000 ms as the length |

Whether a clip loops is a property of the animation, not of the constant's name. The signed speed is still used for playback. While the order holds the queue the following order does not start; afterwards it does. Rendered completion and blending can differ from this occupancy. **Provisional.**

**Long requests.** An order with duration of 30 seconds or more discards the animation orders right behind it that have the same clip and speed, stopping at the first different one; their durations need not match. Under 30 seconds nothing is discarded. **Provisional.**

### Doors and placeables: requested and committed state

| | Requested state | Committed state |
| --- | --- | --- |
| Set by | An animated open or close request; remembers the side the door opens to | A marker partway through the door's own animation, or the animation finishing, or an immediate set-state path that skips animation |
| Read by | The animation that plays | Logical open or closed queries, and the collision shape the door presents to movement |
| Repeat | Retargeting is allowed at any time | Committing the same state again changes nothing |

**Provisional** (`behaviour description`) for everything in this section.

Rules that follow:

- Collision follows the committed state, not how far the door has visibly opened. When open and closed shapes differ, a commit marker partway through the animation changes movement results before the opening looks finished. An open door does not guarantee a free path.
- Whether a door has an early commit marker, and how long its animation is, belongs to the door's model; there is no common duration. A door with no early marker commits when its animation ends.
- A completion notice can also come from the animation being replaced, so it is not proof of a full play.
- **Side.** With a valid activating creature, the side depends on which side of the door's facing the creature stands. A creature on the facing side picks the first opening side; on the line or behind picks the second. With no usable activator the second side is used.
- **Close during an opening.** The requested state becomes closed immediately. It does not wait for the opening to finish and does not promise a smooth reversal or an instant collision change.
- **Placeables** in the open or closed state play a looping terminal presentation until a later state change replaces it. That is separate from the finite opening or closing sequence.
- **Staged use.** The first stage of an eligible use queues a follow-up of the same use plus a wait, asks for the opening, and flags that the opening is under way. The continuation sees the mark, clears it, returns presentation speed to 1 and hands over to the interaction handling instead of repeating the opening.

**Unknown:** the first moment a creature can pass a door for each door and placeable kind, reversing a half-open door, missing resources, and repeated activation.

### Deferred work

| Rule | Status |
| --- | --- |
| After assigning work to another object, the caller continues and reaches its own last statement before the assigned body runs; a read of the shared value in the meantime sees the old value, a later callback sees the new one | **Confirmed** (`original play`) |
| The assigned body sees the receiver as `OBJECT_SELF`; the caller sees itself | **Confirmed** (`original play`) |
| A zero-delay child of a delayed parent can run in the same dispatch cycle, after the parent returns. A dispatch cycle is not a rendered frame | **Confirmed** (`original play`) |
| An active `ActionWait` on the receiver does not hold the assigned body back | **Confirmed** (`original play`) |
| Work due for an object that has been removed is dropped silently. A destroy request can return while the object is still valid; the actual removal decides | **Provisional** |
| Entries with exactly equal deadlines run in submission order, a new tie going after those already waiting | **Provisional** |
| Run as the module or area on entry with a valid entrant, a callback, an assigned callback or a run script all still read the entrant when it resumes, also a second hop. A creature-initiated chain with no entrant reads an invalid object. The context that started the chain decides | **Provisional** (one area entry observed) |

The first four were checked for a player caller assigning to a new, living, non-fighting creature with an empty queue or an active wait. Unknown: ordering with self-assignment and other action states; ordering across callers and delays; a suspended re-entrant caller; long zero-delay chains and starvation; assignment followed by destruction; the entrant in trigger, door and encounter contexts.

### Across a module change

`StartNewModule` records a request and returns, so the rest of the calling script runs. Work already due on that update (a zero-delay `AssignCommand`, `DelayCommand(0.0)`) runs before the change begins; later work stays pending until it does. **Provisional.**

**Which modules are kept.** `modulesave.2da` has an `includeinsave` column per module; 1 keeps it. A missing table, column or row counts as kept. `deletesavegrouponenter` and `savegroup` let entering one module discard the saved state of a group. A module that is not kept saves nothing on leaving, loads nothing on return, and all its pending work is gone. The column's existence is `content structure`; the behaviour is **Provisional** (`behaviour description`).

What happens to each list when a kept module is left and later re-entered:

| List | While away | On return | Status |
| --- | --- | --- | --- |
| Deferred work | Written out with its target, caller and original deadline; nothing runs | Restored with the original deadlines. The game clock is the live one, not reset from the module's saved start or pause fields. Work whose deadline passed while away runs on the first update; later work runs when the clock reaches its deadline. Work whose target no longer resolves is dropped | **Confirmed** for module-, area- and creature-targeted work in one observed case (`original play`). Player-targeted work did not run in the observed window and is Unknown |
| Object queues (creatures, doors, placeables, triggers) | Saved, waits included | Restored. A running `ActionWait` ends at its original deadline on the game clock, not after the time it had left | **Provisional** (`original play` agrees in one observed case) |
| Module and area heartbeats | Nothing carried | The six-second cycle starts over without running the script at once | **Provisional** |
| Creature heartbeats | Not saved | Start a fresh cycle; missed intervals are not replayed | **Provisional** |
| Timed effects | Saved with the original expiry; transient ones are left out | One that expired during the absence goes at the next effect update; others go at their original time | **Provisional** |

All `behaviour description` except where stated. The same rules apply when `StartNewModule` names the module the player is already in. Saving the game packs every retained module, so an unvisited-since module holds the pending work it had when last left. Two engine event categories are not restored on load; their meaning is not established. A module left unkept drops its pending work and objects reload with empty queues. Unlike loading a save from the menu, a module change keeps the live clock.

**Unknown:** deferred work aimed at the player across a return; the player's identity across the trip; live confirmation of effect expiry and creature heartbeats; the unkept leg and the same-module leg observed live.

## KotOR II

- **Queue-entry gate while uncommandable.** Same as KotOR I for jumps, moves and forced moves to an object, waits, non-negative animation requests, and for the clear, which is refused and cannot remove admitted orders. Moves and forced moves to a location, and negative-duration animation requests (ids 0 to 46, or above 10000), are admitted. Also refused: callbacks (`ActionDoCommand`), casting a power or using a talent on an object or at a place, queued skill uses that queue an action, and conversation starts. **Provisional** (`behaviour description`).
- **Attack.** Refused for an ordinary uncommandable creature, except for creatures in either of two modes whose meaning is **Unknown**.
- **Front or tail.** A plain jump inserts at the head and `Action...` jumps append. `PlayAnimation` clears eligible orders and takes the head; `ActionPlayAnimation` appends. **Provisional.**
- **Clearing and interruptibility.** Same as KotOR I for conversation starts, callbacks, animation requests and movement, and for an uncommandable actor's refusal. **Provisional** (`behaviour description`).
- **Conversation start flag.** The start routine takes an extra trailing flag. When it is clear, the actor's queue is emptied just before the start is queued; when it is set, nothing is cleared first. (The description of starts during a conversation names the requested object's queue as the one emptied; which is meant is not settled, see [conversations.md](conversations.md).) **Provisional.**
- **Combat cancel and query.** `CancelCombat` ends combat at once, with the clear subject to commandability as in KotOR I. One description gives it an optional second flag, which the game's script declarations do not have. The combat query's second flag leaves out combat that only a script has set ([script-vm.md](script-vm.md)). **Provisional.**
- **Fake casts and feat use.** No admission rule is known: **Unknown**.
- **Admitted orders** stay and run in sequence after commandability drops, as in KotOR I (**Provisional**). Whether other conditions are checked again when one runs: **Unknown**.
- **Return to a kept module.** The keep decision reads the same kind of per-module column; a missing table, column or row counts as kept. Creature heartbeats restart fresh without replaying missed intervals. Timed effects keep their original expiry and end on the first effect update after it passed, or at that instant. Effects from worn items come back through the items. Deferred-work restoration on the live clock and the queued-action restoration match KotOR I. **Provisional** (`behaviour description`). Module and area heartbeats, and how a running wait behaves, are **not checked** on KotOR II.
- **Deferred work.** Assigned and delayed work both wait for a moment of world time, a zero delay included; equal deadlines run in submission order, as in KotOR I. A queued wait is an order of the actor, not deferred work. **Provisional** (`behaviour description`).
- **Animation orders and direct requests.** As in KotOR I (Provisional, `behaviour description`, medium): queued and immediate forms, the order of arguments and their defaults (speed 1, duration 0), the order's own clock starting from its first turn at the front, the time it holds the queue (clip length over the absolute speed; zero speed gives the clip length; 1000 ms when no clip length exists; a looping clip with a positive duration holds for that duration), completion once the elapsed time reaches the whole milliseconds of that time, completion resetting speed to 1 and the base state, cancellation resetting nothing, and an order of 30 seconds or more discarding the same-clip, same-speed orders right behind it. The direct request with a negative duration takes ids 0 to 46 or above 10000 here (KotOR I: 0 to 32). Detail of the poses: [animation.md](../presentation/animation.md).
- **Wait and cancellation.** Provisional (`behaviour description`, medium). Cancelling a disabled action is refused; cancelling an enabled wait is not.
- **Object use cancelled.** Provisional. Same cleanup as KotOR I: if the placeable is still in its opening stage, the stage ends, an open placeable is asked to close and presentation speed returns to 1.
- **Door state.** Provisional. Same split as KotOR I. The animated set-state call changes only the requested state (and forces destroyed when the door has no usable state); the immediate call also commits it; the door finishing an opening or closing commits the requested state, and the nearby objects are adjusted only when the committed state really changes to one that is not destroyed.
- **Not checked on KotOR II:** the opening side, which collision shape the committed state selects, the door timing profiles, a close that arrives during an opening, the terminal presentation of placeables, the first stage of a staged use, the other deferred-work rules (removed receivers, nested zero-delay work, entrant reads) and live round trips.

## Edge cases

All KotOR I and **Provisional** unless noted.

- A callback queued before commandability drops can raise it again when its turn comes, which frees the orders behind it. Earlier orders keep running in order.
- `CancelCombat` ends the combat state, resets the round timer and target and asks for a queue clear, all before control returns. The clear can be refused by an uncommandable actor; the combat state still ends. A combat-state query in the same run reads false.
- Zero speed does not make an animation endless.
- An unavailable clip length gives a one-second hold.
- An immediate order behind an order that refuses cancellation waits behind it.
- Repeated identical long loops collapse to the first; a different clip or speed stops the collapse.
- Deferred work aimed at a creature that is gone is dropped.
- A save made elsewhere holds each earlier module's pending work as of the last visit.
- Orders queued after `StartNewModule` in the same script, and work due that update, run before the change.
- Work due at the instant of the change runs before it; work that fell due while away runs after return.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Clearing removes every order that accepts cancellation, unstarted conversation starts included | Provisional | Provisional | `behaviour description` |
| Orders refuse cancellation only through a lock taken while running | Provisional | Provisional | `behaviour description` |
| Cancelling a wait with an immediate animation; a queued animation appends | Provisional | Provisional (cancelling an enabled wait is not refused) | `behaviour description` |
| An uncommandable object refuses the clear, conversation start, callback and non-negative animations | Provisional | Provisional | `behaviour description` |
| Jumps, object moves and waits refused; location moves and direct animations admitted | Provisional | Provisional | `behaviour description` |
| Casts, talents, skills and conversation starts refused while uncommandable | Not checked | Provisional | `behaviour description` |
| An order admitted earlier still runs | Provisional | Provisional | `behaviour description` |
| Negative-duration animation is not queued and skips the gate | Provisional | Provisional | `behaviour description` |
| Animation hold time and looping rule | Provisional | Provisional | `behaviour description` |
| Long requests drop identical followers | Provisional | Provisional | `behaviour description` |
| `CancelCombat` ends combat at once | Provisional | Provisional | `behaviour description` |
| Requested and committed door state are separate; a finished opening or closing commits | Provisional | Provisional | `behaviour description` |
| Committed door state decides openness and collision | Provisional | Not checked | `behaviour description` |
| Door opening side from the activator's position | Provisional | Not checked | `behaviour description` |
| Staged use of a placeable | Provisional | Not checked | `behaviour description` |
| Cancel cleanup of a staged use | Provisional | Provisional | `behaviour description` |
| Deferred work runs after the caller, as the receiver; an active wait does not block it | Confirmed | Not checked | `original play` |
| Zero-delay child runs in the same dispatch cycle | Confirmed | Not checked | `original play` |
| Work for a removed receiver is dropped | Provisional | Not checked | `behaviour description` |
| Equal deadlines keep submission order | Provisional | Provisional | `behaviour description` |
| Assigned and delayed work are both timed by world time; a wait is an order of the actor | Not checked | Provisional | `behaviour description` |
| Start flag decides whether a queue is emptied first (which queue: Unknown); the combat query takes a second flag | Not applicable | Provisional | `behaviour description` |
| Entrant is read on resume in entry context | Provisional | Not checked | `original play` (one entry) |
| Due work runs before the module change | Provisional | Not checked | `behaviour description` |
| `StartNewModule` on the current module follows the same path | Provisional | Not checked | `behaviour description` |
| The `includeinsave` column decides which modules are kept | Provisional | Provisional | `content structure` for the column; `behaviour description` for the behaviour |
| Kept module: deferred work keeps its deadline on the live clock (module, area, creature targets) | Confirmed | Provisional | `original play` (one observed case); `behaviour description` for KotOR II |
| A running `ActionWait` ends at its original deadline after a return | Provisional | Unknown | `original play` (one case, consistent); `behaviour description` |
| Creature heartbeats restart fresh on return | Provisional | Provisional | `behaviour description` |
| Module and area heartbeats restart on return | Provisional | Not checked | `behaviour description` |
| Timed effects keep their expiry across a return | Provisional | Provisional | `behaviour description` |
| Object queues of a kept module are saved and restored | Provisional | Provisional | `behaviour description` |
| A module that is not kept drops pending work and queues | Provisional | Provisional | `behaviour description` |

## In Cotoroid

- A script's `ClearAllActions` keeps a queued conversation start, unlike the original: [ADR-0018](../../adr/0018-dialogue-runtime.md) amendments 19 and 21.
- An `ActionWait` in progress across a module change ends at its original deadline on the game clock: the time away counts, and a wait that fell due meanwhile is over at the first update back. Fades, landing grenades and shots still resume with the time they had left. [ADR-0023](../../adr/0023-module-transitions.md) amendment 18.
- (KotOR II) Cotoroid applies the due-work rule of the table above (work already due, including zero-delay work queued after the update's scripts, runs before the module is left), a choice: the original is not checked for this game. Work due later stays queued with its deadline, as for any kept module. [ADR-0023](../../adr/0023-module-transitions.md) amendments 13 and 19.
- Both games: a closed container whose model has an opening clip is asked to open first and is used when the clip's length has passed; a clear in that wait closes it again. A plain `OnUsed` placeable is used at once, and the speed restore is not modelled ([ADR-0020](../../adr/0020-interaction.md) amendment 8, [specs/interaction.md](../../../specs/interaction.md)).
- Uncommandable jump refusal: [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 28.
- The queue as built: [specs/scheduler.md](../../../specs/scheduler.md) section 7; module changes: section 12, [specs/transitions.md](../../../specs/transitions.md) and ADR-0023 amendment 13.

## Open questions

- (KotOR I) Which orders refuse cancellation under a group-wide lock, and how does queued movement behave while uncommandable and then cleared?
- (KotOR I) Does the original's `ClearAllActions` on a commandable actor remove an unstarted conversation start?
- (KotOR I) What do cancelled animations leave visible, and what do the id-to-clip mapping and its fallbacks do per object kind?
- (KotOR I) What does each order kind do when its precondition fails at the front?
- (KotOR I) When can a creature first pass an opening door, per door and placeable kind; what does reversing a half-open door look like; what happens with missing resources and repeated activation?
- (KotOR I) How does deferred work order with self-assignment, other action states, across callers and delays, in long zero-delay chains, with a suspended re-entrant caller, and when assignment is followed by destruction?
- (KotOR I) Does the entrant read hold in trigger, door and encounter contexts?
- (KotOR I) What happens to deferred work aimed at the player across a return, and does the player keep identity?
- (KotOR I) Are effect expiry and creature heartbeat reset on return confirmed in play, and what happens on the unkept and same-module legs?
- (KotOR I) What does the pose of a talk request after a wait or walk look like in the long run?
- (KotOR II) Do the opening side, door collision, door timing profiles and a close during an opening match KotOR I, and how does a staged use start?
- (KotOR II) Is an admitted order rechecked when it runs?
- (KotOR II) What do the two attack-excusing creature modes mean, and what gates fake casts and feat use?
- (KotOR II) Does deferred work for a removed receiver, a nested zero-delay child and the entrant read as in KotOR I?
- (KotOR II) How do module and area heartbeats and a running wait behave across a return?
- (KotOR II) Does a live round trip through a kept module show the same timing and player identity?
