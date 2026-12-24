<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Object events and script hooks

Area: scripts and dialogue
Games: KotOR I partial (area and trigger enter partly Confirmed, conversation hook Provisional; heartbeat and perception timing Unknown), KotOR II partial (enter rules and conversation hook Provisional)
Last reviewed: 2026-12-19

The engine does not run story code on its own schedule. It raises events on objects (the module, an area, a creature, a door, a placeable, a trigger, an encounter) and each object names a script for each event it owns. This page lists the events, says who `OBJECT_SELF` is in each, and gives the order in which events are raised when the party arrives in an area. How a script runs once started is in [script-vm.md](script-vm.md). How the conversation hook leads into a dialogue is continued in [conversations.md](conversations.md).

## Summary

- Each object type owns a fixed set of hooks. A hook is a field in the object's data holding a script name. An empty field means no script.
- A hook script runs as the object that owns the hook.
- Enter and exit events come from comparing where a creature is now with the triggers and area it was last inside. Within one creature's update, exits are raised before enters.
- On a party arrival the area enter runs a single time, for whoever heads the roster. (KotOR I) every member raises its own trigger enters; (KotOR II) only the leader does.
- Loading a creature into a trigger volume counts as entering it: the enter fires at placement, as for a walk-in.
- `ActionStartConversation` does not start a conversation by itself. It posts an event to the other participant, whose dialogue hook runs first; an empty hook falls back to a stock default script. The hook script, by calling `BeginConversation`, opens the dialogue.
- User-defined events are raised by a script with `SignalEvent` and carry a number.
- How the original spaces heartbeats and when it raises perception events are Unknown.

## KotOR I

### Hooks by owner

The hook fields are named in the object's data files. Names below are field names, not content.

| Owner | Hook field | Raised when |
| --- | --- | --- |
| Module | `Mod_OnModLoad` | the module has loaded |
| Module | `Mod_OnClientEntr` | the player enters the module |
| Module | `Mod_OnHeartbeat` | on the module's heartbeat |
| Module | `Mod_OnUsrDefined` | a user-defined event is signalled to the module |
| Area | `OnEnter` | party arrival, once (below) |
| Area | `OnHeartbeat`, `OnUserDefined` | heartbeat; user-defined signal |
| Creature | `ScriptSpawn` | the creature is created in the world |
| Creature | `ScriptHeartbeat`, `ScriptUserDefine` | heartbeat; user-defined signal |
| Creature | `ScriptDialogue` | another object starts a conversation with it (below) |
| Creature | `ScriptEndDialogu` | a conversation it owns ends |
| Creature | `ScriptOnNotice` | its perception changes |
| Creature | `ScriptDeath` | it dies |
| Door, placeable | `OnUsed`, `OnOpen`, `OnHeartbeat`, `OnUserDefined` | used, opened, heartbeat, user-defined signal |
| Placeable | `OnEndDialogue` | a conversation it owns ends |
| Trigger, encounter | `ScriptOnEnter` (trigger) or `OnEntered` (encounter) | a creature enters the polygon |
| Trigger, encounter | `ScriptOnExit` (trigger) or `OnExit` (encounter) | a creature leaves the polygon |

Status for the list: Confirmed that the fields exist, by content structure and agreement of the three reference engines. When each fires is covered below for the cases covered and is otherwise Provisional.

What a hook with a missing script resource does is Unknown (an empty field is covered under the conversation hook). Instance data can override the template's hook, as it does other fields ([gff.md](../formats-saves/gff.md)).

### Who `OBJECT_SELF` is

A hook script runs as the owner of the hook. The event data that the script reads (entering object, exiting object, user-defined number) comes from the event. The same holds for a trigger: `OBJECT_SELF` is the trigger, and the creature that crossed it is the entering object. Status: Provisional, the dialogue hook included.

### How enter and exit events arise

Items 1 to 4 are Provisional (behaviour description). Item 5 is Confirmed for the placement case (original play).

1. After each update of a creature, its enters and exits are worked out against the triggers and area it was in before.
2. Volumes it has left raise exit events. This comes first.
3. Volumes it has entered raise enter events, in the area's stored object order.
4. A creature that crosses a trigger entirely within one update raises the enter and then the exit for that trigger.
5. A creature placed by loading starts with an empty previous set. It therefore raises an enter for every trigger it is placed inside at placement, in the same way as a creature that walks in.

Evidence: behaviour description (items 1 to 4); original play (item 5, and the trigger-before-area order below); reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`) for the overall approach.

### Area enter and trigger enter on a party arrival

On arrival in a new module the two kinds of enter event differ in how often they run.

**Trigger enter runs once per member inside.** A member counts if it is placed in an enabled trigger that is neither a trap nor a transition; it raises its own enter, as does a member who later walks across the boundary. Within a run, the entering-object query names the member that run belongs to. A member placed outside a trigger raises nothing for it. Which member's run comes first when several members are inside is not specified. Status: Provisional for members placed in a trigger. Confirmed, by original play, for the bounded case of one member (the main character) placed inside a one-shot trigger with the follower placed outside: the enter ran once, at placement.

**Area enter runs once per arrival.** Only the member first in the roster (normally the leader) raises the area enter event, and the entering-object query in that run names it. A creature with no player attached raises the event with no such restriction. Status: Provisional, with the bounded original-play case below.

**Order for one member.** For the member placed at the arrival point, the trigger enter is raised before the area enter, at placement. Status: Confirmed for that bounded case (original play).

**Who the entering object is when a companion leads.** This is the case that looks wrong from the player's side. In the bounded test, the main character was placed first at the arrival point, with a companion under direct player control. The entering object in both the trigger run and the area run was the main character, not the controlled companion. The first-player query returned the main character at arrival whichever member led, and in the module left behind as well. The test used a scripted leader change. It does not establish the entering object for a party recruited by story, an ordinary leader switch, or other placements. Those are Unknown.

**Module client-enter script.** Which object the entering-object query names in the module client-enter hook, when a companion leads the arrival, is Unknown.

### Heartbeat

Every object with a heartbeat hook runs it on a repeating timer. Status: Provisional that all object types have one. The period and phase in the original are **Unknown**. The three reference engines disagree: one fires none, one fires every six seconds with all objects in step, one fires every three seconds staggered per object.

### User-defined events

`SignalEvent(object, EventUserDefined(n))` raises the object's user-defined hook with number `n`. The number is read inside the hook with `GetUserDefinedEventNumber`. Status: Provisional. The reference engines run the hook synchronously inside the calling script (nesting inside nesting is possible, and a limit exists). Whether the original does is Unknown.

### Perception

A creature's perception hook runs when its set of seen or heard creatures changes. How often the engine checks, and in which order creatures are checked, are Unknown. Status: Provisional that the hook exists and is tied to a change in what the creature sees or hears.

### Conversation start hook

Calling `ActionStartConversation(target, resref, private, hello, ignoreRange)` involves two objects: the caller and the target. The sequence is:

1. The call places a dialogue action on the **caller's** action queue. It stores the requested dialogue name, the privacy flag and the ignore-range flag as the pending conversation.
2. When the action reaches the front of the queue and the range and readiness checks pass, the engine posts a dialogue event to the **target**. The event carries the requested name (which may be empty) and the flags.
3. The target's handler (a creature, a door or a placeable) records the pending name and flags, then runs the target's dialogue hook script. If the field is empty, a stock default dialogue script runs instead.
4. That script runs with `OBJECT_SELF` as the **target**, not the caller, unless the caller addressed itself.
5. The script calls `BeginConversation(name, other)`. Which dialogue it opens:
   - an empty `name` uses the pending name from step 2. If that is empty too, the dialogue named in the receiving object's own conversation field is opened;
   - a non-empty `name` overrides the pending one.
6. Which object owns the opened session:
   - if `other` is the main character, the owner is the script's own object (`OBJECT_SELF`);
   - otherwise, if `OBJECT_SELF` is the main character or a party member, the owner is `other`;
   - otherwise, a non-party creature, door or placeable talking to a non-player, the owner is `OBJECT_SELF`.

Consequences:

- Naming a dialogue in the call does not skip the target's dialogue hook. The hook still runs before the dialogue opens.
- An empty hook always falls back to the default script. What a hook with a missing script does is Unknown.
- A party member that is targeted runs the same hook as any other creature, with itself as `OBJECT_SELF`. The difference from a non-party creature appears in step 6: a party member running `BeginConversation` against a non-player hands the session, and the default-dialogue lookup, to the other object.

Status: Provisional (behaviour description). The caller-to-target posting and the stock-default fallback are the best supported parts. Not covered: the order of hooks when two conversations are requested at once, and party-member ownership edge cases.

### Order at module load

The order in which the module-level and area-level hooks run on load (load, spawn, client enter, area enter) is Unknown for the original. Cotoroid's choice is under In Cotoroid.

## KotOR II

### Hooks by owner

Not checked. Whether the player-hook scripts the engine installs at start are the same set is Unknown.

### Trigger enter on arrival

Only the leader checks trigger occupancy when the party is placed: a leader inside an enabled ordinary trigger enters it, and those enters run before the party's single area enter. A follower placed inside such a trigger raises nothing when placed or during the first area update, and standing into formation behind the leader checks nothing either; it enters only on a later update whose movement (a jump, a combat step, direct control, a pathfinding fallback) checks its occupancy while it is still inside. Ordinary crossings by a member whose movement checks occupancy raise one enter per crossing member, that member being the entering object. Status: Provisional (behaviour description, medium confidence). Unknown: whether followers walking in formation across a boundary raise enters.

### Area enter on arrival

Once per arrival, only for the first roster member, who is recorded as the entering object before the script runs; the leader's trigger enters come first. Followers' area bindings raise none. A creature with no player attached is not held to the roster rule. Status: Provisional (behaviour description, medium confidence).

### The first-player query with a companion leading

- After an ordinary leader switch inside a module, the first-player query still answers with the main character. Asked about the controlled companion, the player-control query says yes; asked about the main character, it says no. Status: Provisional (behaviour description).
- Right after a module arrival led by a companion, the first-player query again answers with the main character while the companion stays under control. Status: Provisional (behaviour description).
- A scripted player-character switch is not covered; it can replace the first-player identity. Status: Unknown.

KotOR I's first-player identity at arrival is known only for the bounded test above. No `GameTraits` field covers this difference.

### A consequence for scripted arrival scenes

Some KotOR II modules have a small trigger exactly on an arrival point, whose enter script plays a scene only if the creature that entered is also the one the first-player query names. The mechanism, not the scenes:

- When the main character leads, the two are the same creature and the scene path runs.
- When a companion leads, the leader's run names the companion but the query names the main character, so the leader's run skips the scene.
- A main character placed inside the trigger as a follower does not enter it at arrival either (see above), so with a companion leading the scene is lost at arrival; it could fire only on a later update that checks the main character's occupancy.
- At the party ship's entry module the trigger that sends the party off the ship starts more than 2 world units behind the arrival point; both follower slots land outside it, so a companion-led arrival does not leave the ship.

Status: Provisional (follows from the two rules above).

### Conversation start hook

From the moment the target receives the event the sequence is KotOR I's, with these differences (Provisional, `behaviour description`):

- A target whose dialogue hook field is empty **or reads `default`** (any case) runs the stock default script instead.
- A request can carry further text arguments; what reads them is Unknown.
- `BeginConversation` is as in KotOR I: an empty name reads the pending name, else the owner's own conversation, and the session's owner is chosen by the same three-way rule (main character as `other`: the script's object; main character or party member as `OBJECT_SELF`: `other`; otherwise `OBJECT_SELF`).

Whether a request that names a dialogue still posts the event to the target first was not confirmed for this game. The routine's extra "do not clear actions" parameter is described in [action-queue.md](action-queue.md) and [conversations.md](conversations.md).

### Heartbeat, user-defined and perception

Not checked.

## Edge cases

- **Hook with an empty field.** No script runs. For the dialogue hook, a stock default runs instead (both games; in KotOR II also when the field reads `default`).
- **Missing script resource.** Unknown.
- **A creature already inside a volume at load.** It raises an enter at placement from an empty previous set, as in the party-arrival case. Whether non-player creatures inside a volume at load raise enters in the original is Unknown.
- **A one-shot trigger.** Whatever the script guards with its own flags decides what runs; the original is not known to distinguish an arrival from a walk-in.
- **A trigger that links to another module.** What the original does when the player arrives inside one is Unknown.
- **Pass-through in one update.** A creature that enters and leaves a trigger in one update raises both events, enter then exit.
- **Dead or absent party members at arrival, encounters, area-of-effect objects and owned objects.** Not covered.
- **Deferred scripts.** A block deferred from an area-entry script keeps the entering object on resume. See [script-vm.md](script-vm.md).
- **Module transitions.** What happens to pending heartbeats and deferred blocks of the module left, and what they do on return, is not established for the original.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Hook fields exist per owner type | Confirmed | Not checked | content structure; reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`, KotOR.js `002dfe03b9a59ad2adda6404d9632fc78d5bedff`) |
| Exits before enters within one creature's update | Provisional | Not checked | behaviour description; synthetic test `triggers_fire_while_steering` (Cotoroid enter and exit while moving) |
| Trigger enter runs once per member inside | Provisional | Provisional (leader only at arrival) | behaviour description; original play for one member in one construction (KotOR I) |
| Only the leader enters triggers at placement in KotOR II; followers placed inside raise nothing at arrival | Not checked | Provisional | behaviour description |
| Area enter once per arrival, first member in roster order | Provisional | Provisional | behaviour description; original play for one construction (KotOR I) |
| Trigger enter before area enter for the member placed at arrival | Confirmed | Not checked | original play |
| Entering object is the main character, not the controlled companion, in the bounded test | Confirmed | Not checked | original play |
| First-player query stays on the main character with a companion leading | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Conversation hook runs on the target as `OBJECT_SELF`, before the dialogue opens | Provisional | Provisional (not confirmed when a name is given) | behaviour description |
| Session owner rule of `BeginConversation` | Provisional | Provisional | behaviour description |
| Empty or `default` hook field runs the stock default script | Provisional (empty field only) | Provisional | behaviour description |
| Heartbeat period and phase | Unknown | Not checked | reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`, KotOR.js `002dfe03b9a59ad2adda6404d9632fc78d5bedff`), which disagree: none, 6 s in step, 3 s staggered |
| Perception raise timing | Unknown | Not checked | — |
| User-defined events run synchronously | Provisional | Not checked | reference engine (xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`); synthetic test `signal_event_runs_user_defined_synchronously_with_the_number` |

## In Cotoroid

- The core fires hooks as jobs on a fixed tick. Heartbeats are every 360 ticks (6 seconds at 60 ticks a second) in step for all objects, a choice: the original's period is unknown. Perception runs as its own pass every 60th tick, also a choice. See [specs/scheduler.md](../../../specs/scheduler.md) and [ADR-0012](../../adr/0012-scheduler-and-script-events.md).
- At module load the due-at-first-tick order is module load, creature spawn in handle order, module client-enter, area enter. This is a choice. The leader placed by an arrival raises enters for the polygons it stands in, before the area enter, in both games as the original is described; a polygon that leads to another module is the exception. KotOR I: every other party member placed in a polygon enters it too, after the area enter, as the original is described (Provisional). KotOR II: the other members count as already inside and enter only by walking in, which matches the described absence of an enter at arrival; entering at once would take the party off the Ebon Hawk on some arrivals. See [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 40.
- Hooks that are read from content but whose owning system does not exist yet are listed as not fired. None is faked.
- The conversation hook fires for creature targets whose hook script is loaded; a door or placeable target, an empty hook and KotOR II's `default` get no stand-in. See [specs/dialogue.md](../../../specs/dialogue.md) section 3.
- `SignalEvent` runs synchronously with a nesting limit of eight, a choice.
- With a companion leading, the main character also enters a scene trigger together with the leader, and passes for the controlled creature in the area and module entry runs. This is a deliberate Cotoroid rule, not the original's behaviour: it keeps scenes that the original can lose when a companion leads. First-player handling: [ADR-0027](../../adr/0027-party.md) amendments 32, 33 and 52, [specs/scheduler.md](../../../specs/scheduler.md).

## Open questions

- (KotOR I) What are the period and phase of heartbeats for each object type, and are they in step?
- (KotOR I) How often is perception evaluated, in which order, and does the hook fire on each change or on a set difference?
- (KotOR I) Does `SignalEvent` run its hook synchronously or queue it?
- (KotOR I) What order do several party members' enter runs have when more than one is inside a trigger at placement, and under a one-shot flag?
- (KotOR I) Who is the entering object in the module client-enter hook on a companion-led arrival?
- (KotOR I) What is the entering object for a party recruited by story, after an ordinary leader switch, and with other placements?
- (KotOR I) Do non-player creatures inside a volume at load raise enter events?
- (KotOR I) What is the order of module load, spawn, client enter and area enter hooks at load?
- (KotOR I) What happens when two conversations are requested at once, and in other party-member ownership cases?
- (KotOR II) Are the hook fields, heartbeat, user-defined and perception events as in KotOR I?
- (KotOR II) Who is the entering object in the area enter run, in play, with a companion leading?
- (KotOR II) Who is the entering object in the module client-enter hook on a companion-led arrival?
- (KotOR II) Do followers walking in formation across a trigger boundary raise enters, and does a companion-led arrival play the guarded scene on a later update?
- (KotOR II) Is the hook event posted to the target before the dialogue opens when the request names a dialogue?
- (KotOR II) Does a scripted player-character switch replace the first-player identity?
