<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Engine actions: what routines do beyond their declaration

Area: scripts and dialogue
Games: KotOR I partial (a few rules Confirmed, the rest Provisional), KotOR II partial (a few rules Confirmed, the rest Provisional)
Last reviewed: 2027-01-02

A script calls the world through engine routines. A declaration gives a name, argument types and a return type, but not which arguments matter, what a bad target does, or what survives a save. This page lists those facts where they are known. The VM is in [script-vm.md](script-vm.md); queued "action" routines are in [action-queue.md](action-queue.md). Routine names are the public scripting interface and are used freely.

## Summary

- Default for a bad target (invalid object, wrong kind, bad slot or selector): no change, neutral return (false, 0, invalid object, empty string).
- Some arguments are never acted on. Passing them has no effect. Giving them meaning in a port changes outcomes.
- KotOR I: a script-started conversation never walks the caller to the target.
- Speech has five volumes, each with its own range and listener conditions.
- Creature creation and jumps look for a free spot near the requested one. Creation falls back to the requested spot; a jump gives up.
- KotOR II has extra routines for mines, forfeit rules, AI level, party slots, base-value changes and removing effects by number. They are recorded for KotOR II only.

## KotOR I

Status is Provisional unless a row says Confirmed.

### Argument groups

| Group | Meaning |
| --- | --- |
| Read | Changes the outcome. |
| Stored | Kept on the action or in shared state; no observed effect. |
| Discarded | Never looked at. |

### Scripted conversation start

| Argument | Group | Effect |
| --- | --- | --- |
| Start-range switch | Discarded | The action always behaves as if range is ignored. **Confirmed.** |
| Conversation type | Discarded | Cinematic and computer types behave alike. |
| Private flag | Stored | Whether it matters in single player: Unknown. |
| Six ignore names | Stored | Added when the routine is called (not when the action runs); blanks and repeats skipped; the list is shared state and the routine does not clear it. It is emptied when a conversation ends. What a listed name changes in playback, and how long a line waits for an unavailable participant who is not listed, is Unknown. |
| Leader flag | Stored | Kept in the same shared state. |

One observed case: an NPC caller, then the main character, each 14 units away (beyond every approach distance the engine uses). With the range switch both false and true, neither moved and the conversation was active in about 1.25 seconds. The same is expected for other callers and distances: no approach, and no failure or retry because of distance.

When the action reaches the front of the queue (the list is not an order):

- Caller in a disqualifying state: ends, no conversation. Which state: Unknown.
- Target is not a creature placed in an area, or is in that same state: ends.
- No party member present with more than 0 current hit points: ends.
- A blocking mode already active (described as a conversation, a cutscene or something comparable): the action returns to the front of the queue and tries again. An ordinary conversation does not always block: in original play a queued start on a free owner opened a second conversation while the first was running; see [conversations.md](conversations.md).
- Otherwise a creature caller's toggled combat-style modes are switched off and its interaction with an object is ended, then it starts. Which modes these are: Unknown.

The click route is separate: see [conversations.md](conversations.md).

### Equip and unequip

| Question | Answer |
| --- | --- |
| Does either take queue time? | No. Both finish in the pass they reach the front, whatever the instant argument says. |
| What does "instant" do? | For the two weapon hands only, it is stored per hand, sent with the equipment update to clients, then reset. Other slots ignore it. Presentation of a non-instant weapon equip is Unknown. |
| Repeat request for the same slot or item | Replaces the pending one (item, slot, instant) in the queue and in the combat-round list. |
| Scripted equip while in combat | Weapon and body armour both worn within 0.2 s, like an idle creature. No refusal seen. |
| Unequip, idle creature | Instant and non-instant both done within 0.2 s. |
| Refusals | Some items are refused by an item-specific check. Which: Unknown. |

Equips started by the player, timing finer than 0.2 s, a busy queue, and merging inside the combat-round list were not resolved.

### Creating objects

| Argument or case | Effect |
| --- | --- |
| Appear animation, creature | An appear-style effect is applied. Which visual: Unknown. |
| Appear animation, item, placeable, waypoint, store | Ignored. |
| Create-item-on-floor | The third integer argument has no effect. |

### Random walk

| Aspect | Behaviour |
| --- | --- |
| Home | Position when the action was issued. |
| Repeats | Forever, re-queued with the same home. |
| Queue | Each run drops every other queued action, so later ones never run. |
| Step offset | Whole numbers from -7 through 7, independently on both horizontal axes, measured from home. |
| Invalid destination | Offset scaled by 0.75, retried, at most 20 tries. |
| Gait | Walk. |
| Pause between steps | 3 seconds. |

### Speech

| Volume | Hearing range (world units) | Shown to players as text |
| --- | --- | --- |
| Talk | 1000 | Players in the same area within range |
| Shout | 250 | All players |
| Whisper | 3 | Players in the same area within range |
| Silent talk | 35 | Never |
| Silent shout | 1000 | Never |

Any other volume value acts as talk (KotOR I). Talk reaches farther than shout: the ranges of talk, shout and whisper are Confirmed in KotOR I (`original play`); the silent volumes, and KotOR II, are Provisional. An immediate speech call broadcasts at once; a queued one needs the speaker to stand in an area and runs as an action (KotOR I).

A listener is notified only if every row of this list holds.

| Condition | Detail |
| --- | --- |
| Area | Same as the speaker's. |
| Identity | Not the speaker. |
| Distance | Within the volume's range. |
| Listening | Switched on for it. |
| Perception (creature to creature) | It heard the speaker. Silent talk also needs sight of the speaker or distance under 10. |

The last row changes with the kinds of object:

- **Creature listener, speaker that is not a creature:** no perception test and no extra silent-talk test. Instead the speaker must lie within the listener's secondary range (its stored value, or for a non-leader creature the one in the rules table), in three dimensions.
- **Listener that is not a creature:** neither the perception test nor the secondary-range test applies.

**Listen patterns**

| Aspect | Behaviour |
| --- | --- |
| Case | Ignored. Pattern and spoken text are both folded to lower case before anything else. |
| Whole text | A pattern must account for the entire spoken text. A match of only part fails unless a double star covers the rest. |
| Literals | Every character except `(`, `)`, `*` and `\|` stands for itself, spaces, digits, punctuation and the backslash included. There is no escape character. |
| Groups and choices | Parentheses group; `\|` separates alternatives. An unclosed or unmatched parenthesis, or a bar with nothing right before it (`\|a`, `a\|\|b`), makes the pattern invalid. |
| Double star | Matches any run of characters, including none. |
| Classes | A star plus a letter matches **one** character, never a run, and fails at the end of the text: `a` one ASCII letter, `n` one ASCII digit, `p` one of `.`, `?` or `!`, `w` one space (not tabs or line breaks). Because case is folded first, the capital forms act as the lower-case ones, so `A` matches letters only, not digits. Other letters (including `d` and `s`), a star at the very end and a star before anything else make the pattern invalid. |
| Empty pattern | A new empty pattern matches nothing, not even empty text. Overwriting an existing non-empty entry with an empty string makes an entry that matches only empty text. |
| Storage | Per object, keyed by a number; reusing a number replaces its entry and rebuilds the pattern. |
| On a match | Patterns are tried in the order they were added and the first match wins. The listener is told the pattern's number and the fixed pieces of the pattern. |
| Number read back by scripts | Scripts read 0 for an invalid object. Initial value, when it changes, which event script runs, and the last-speaker queries: Unknown. |

All of this is Provisional (`behaviour description`). The language (case, whole text, literals, groups, double star, classes, empty pattern) is described for both games; storage, what happens on a match and the number read back are described for KotOR I only.

### Placement and overlap

Applies to creature creation, the four jump routines and party placement.

| Step | Rule |
| --- | --- |
| 1 | Test the requested point; use it if walkable and unoccupied. |
| 2 | Otherwise try square rings from radius 1.0 outward, up to the search radius, height snapped to the walkmesh, first walkable, free, reachable point wins. |
| Search radius | 20.0 for creation and jumps; 5.0 for party members on module entry or leader jump. |
| Nothing free | Creation uses the requested point anyway. A jump fails; the creature stays. |
| Facing | Always from the requested location or object, even if the spot moved. |

Occupied means inside the summed personal-space radii of any live, conscious creature in the area, or unwalkable (closed doors and placeable walkmeshes count). The radius is the appearance table's personal-space column, not its hit radius. Creatures that overlap at rest stay overlapped until one moves.

### Inventory walks (both games)

Provisional (`behaviour description`, medium); not verified in play.

| Aspect | Behaviour |
| --- | --- |
| Start | `GetFirstItemInInventory` answers the first item of the target's **pack**, not its worn items, and remembers the position on the walked object. |
| Continue | `GetNextItemInInventory` continues **that object's own** walk. Asking about another object never advances or replaces someone else's walk. With no walk started, it answers the first pack item, or invalid when the pack is empty. |
| Who can be walked | A creature or placeable walks its pack; a container item walks its own contents; a store always answers invalid, stocked or not. Where a container item's walk starts is inferred, not established. |
| Containers in a pack | When a walk of a creature's or placeable's pack reaches a container item, every item directly inside that container comes first, in order, and then the owner's next item follows. A container inside it ends this and the owner's pack resumes; an empty container is passed at once. |
| Order seen | The party's shared pack is sorted by base item kind, then name. A non-party creature's pack, a placeable's and a container item's keep the newest stack first. A stack identical to one held grows that stack in place; the excess is a separate stack. |
| Creating items | `CreateItemOnObject` delivers only to creatures, placeables and stores. Naming a container item answers invalid and makes nothing. Created, picked-up and bought items arrive as ordinary stacks of the destination. |

KotOR II: items taken off by a script or the equipment screen are put away by name alone and do not merge (see [item-use.md](../rules-combat/item-use.md)).

## KotOR II

The table of hearing ranges and the listen-pattern language above are described for KotOR II as well (Provisional). Who is notified, text delivery and pattern storage are Not checked there. Everything else below was checked on KotOR II with its community patches and is Provisional, unless marked.

### Who uses speech and listening (KotOR II)

The stock creature scripts do. A creature is set to listen for a few fixed texts when it is created. One that is attacked speaks such a text at silent talk, and a party member at silent shout as well.

What a listener makes of it depends on its script. The ordinary one leaves the call alone while the speaker can see a living, hostile attacker, and a listener of the neutral faction never answers. The scripts of the companions have no such first test: one who is not in the party yet, is friendly to the speaker and does not see the attacker can be sent to it. So a companion who has not joined, and only hears a fight of the party, can leave their place. Status: Confirmed that the content asks for this (content structure). Whether it comes to that in play hangs on the listener conditions above, which are Not checked for this game. The order of a creature's own choices: [../world-ai/creature-ai.md](../world-ai/creature-ai.md).

### Placement and overlap (KotOR II)

The same search as KotOR I: the requested point first, then expanding square rings, each candidate snapped to the walkmesh, first walkable, free and reachable one wins. Differences and findings (Provisional, medium):

- The rings step by the creature's personal-space radius instead of 1.0.
- Creation searches 20.0 and falls back to the requested point; the four jump routines search 20.0 and fail without moving the creature; facing always comes from the requested location or object.
- A point is occupied by the summed personal-space radii of any live, conscious creature, or when unwalkable.
- The party-member snap radius on module entry and whether creatures overlapping at rest drift apart are not known for this game.

### Stored flags and values

| Routine | Stores | Saved? | Neutral result |
| --- | --- | --- | --- |
| Set forfeit conditions | The integer, replacing the old one. The last-violation value is separate and untouched. | Both saved, default 0 | n/a |
| Force always update | Integer on any resolvable object | Creatures: yes, default 0 | n/a |
| Heal target | Any object id, unchecked | No | Invalid object |
| Disable map | Module flag | Not established | n/a |
| Disable transit | Flag on the current area | Not established | No area or module: nothing stored |
| Keep stealth in dialog | Client flag | Not established | n/a |
| Orient on click | Integer on the creature | Yes, saved inverted (0 becomes "not reorienting" on) | n/a |
| Fade until script | Client hold that blocks engine-started fades; module load and scripted fades clear it | No | n/a |
| AI level | See below | Not restored | n/a |
| Player-made query | Value set at creation | Yes, default 0 | 0 |
| Last weapon used | See below | No | Invalid object |
| Appearance change (creatures only) | New type, model rebuilt, grounded | Yes | Other objects unchanged |

Unestablished: Which other systems read the map, transit, stealth-in-dialog and fade-hold values.

### Combat state and AI

| Routine | Behaviour |
| --- | --- |
| Fake combat | Marker becomes "fake" unless the creature is in real combat, when it stays real. Real-combat queries exclude fake: the combat query's optional second argument, when non-zero, is false during fake combat and also needs direct hostile combat. |
| Pending-actions query | True if any action is queued; yes or no, not a count; false for bad targets. |
| Set AI level | 0, 1, 2, 4 kept; 3 and anything else become 3. The current level is remembered first; the new one applies inside the call if it differs and is in range. |
| Reset AI level | Reapplies the remembered level (the creation-time one if never set); memory unchanged. |
| Meditating | True when the stance value is 1. |
| Total defence | True when the stance value is 0, or the current action is total defence. A new creature's stance is unset, which is neither. |
| Flourish | Requests the show and a sound, starts a cooldown that blocks another, and sets fake combat. Skipped if unarmed, dead, at 0 vitality or in blocking client modes. |
| Overlay animation | Valid creature passing the item check, one animation value only; anything else does nothing. |
| Direct animation request | `PlayAnimation` and `ActionPlayAnimation` with a negative duration take ids 0 to 46 or above 10000 (KotOR I: 0 to 32); see [action-queue.md](action-queue.md). |

What each AI level changes in scheduling: Unknown.

**Last weapon used.** Replaced each time a strike's damage lands, by whatever sits in that strike's hand (invalid for an unarmed strike). Main-hand strikes land first, so after a two-weapon round it is the off-hand weapon. It survives a module change only if the same creature object does.

### Mines

| Routine | Behaviour |
| --- | --- |
| Spawn mine | Created at once. Detect DC = detect base + row modifier; disarm DC = disarm base + row modifier. The row also gives trap script and name. A creature owner's total Demolitions is recorded. The row's set-difficulty value is unused. |
| Detonate | A mine is marked as triggering and destroyed. The routine runs no script and computes no damage. Calling content runs the trap script itself beforehand, so it fires once. Non-mines: nothing. |
| Owner Demolitions query | The recorded value; 0 if no owner or value. |

### Party table

| Routine | Behaviour |
| --- | --- |
| Rebuild | Each defined companion slot gets linked to whichever object in the present area bears that slot's standard tag; the remote-puppet slot likewise. Everything else is unchanged. Nothing is created or destroyed. |
| Remove NPC to base | Done before returning. Member: leaves party, snapshot to base, roster entry and party flag cleared. Then, member or not, the slot's available creature is destroyed and the slot's live link cleared. Returns 1 if something was destroyed, else 0. An available non-member therefore still loses its creature. A later call in the same script may create a replacement. |
| Save NPC by object | Clears the creature's queued actions, stores a snapshot under the slot's template. Membership and live link untouched; snapshot not marked as party. Bad slot or non-creature: ignored. |

### Base-value changes

| Routine | Behaviour |
| --- | --- |
| Adjust ability (0 to 5) | Adds to the base, wrapping at one byte, and refreshes the modifier. For the toughness ability, maximum vitality is recomputed in the same call, and current vitality moves by the same difference. Mental-ability effects on known powers: Unknown. |
| Adjust skill | Adds to the base rank, wrapping at one byte. Above 29, an achievement is recorded for five of the skills. Unlisted skill: nothing. |
| Base skill rank | Stored rank only, clamped to a signed byte; no ability, effect, armour or feat terms. Total-rank query includes those. |
| Adjust save base | Adds to the base bonus of the chosen save, signed byte, no clamp. Displayed totals are computed elsewhere. |
| Module name | Localized display name; empty with no language. Not the resource file name. |
| Personal space | Creature: its appearance value. Everything else: 0. |
| Difficulty | The stored setting as an integer. |
| Input class | Only 0 to 5 applied, passed on with a second argument of 1 (meaning Unknown). Others ignored. |
| Rain | Nonzero asks for full rain, zero for none, via client weather if present. |
| Random destination | Offset uniform from -range to range-1 on each horizontal axis, grounded; unwalkable tries are redone up to 20 times with smaller, rotated offsets; then the creature's own position. Bad creature or area: zero vector. |

### Removing effects by number

Matching is on the first integer parameter alone, whatever the effect type; every effect on the target that carries the given number goes. Each match loses its remaining duration and is queued for removal before the routine returns. Effect identifiers are not what is matched. A visual effect keeps its visual row there, so a row number removes every effect with that row. In one client condition a specific row is stored under a different number, and removing by the original number then misses it. Values passed by shipped content are first-parameter values, not wildcards.

### Door Cutting

| Case | Result |
| --- | --- |
| Hit with a Door Cutting weapon on a door or placeable | Damage equals the full hit-point pool, applied after percentage, reduction (hardness) and flat resistances. One hit destroys any destroyable target. |
| Any other weapon, every shipped lightsaber included | Ordinary hardness reduction. |
| Door Sabering | No known effect on door damage. |
| Locked, static or plot doors | Neither property changes whether they can be attacked or how the lock is handled. |

Content can test the attacker's last weapon for Door Cutting. When the mark is applied and cleared: Unknown.

### Windows, messages and drawing

Status: Provisional (`behaviour description`), except where marked.

| Routine | Behaviour |
| --- | --- |
| Message box | A window with a text and one button, without a title. A picture, if one is named, stands above the text in the middle. The game waits while it shows, unless a conversation is running. A second message takes the place of the first. |
| Datapad | A window of its own with the item's description and one button; neither the item's name nor its picture is shown. Nobody has to carry the item. |
| Message to the player | The text goes into the general message history, which keeps the newest 64. An empty text adds nothing. |
| Drawing on or off | The model and what the creature wears on its head and holds are not drawn. A hostile creature that is not drawn can still be noticed and attacked by scripts and by other creatures. The state is kept by a save. |
| Forced following | The follower runs, also over a short way. Once it has come to rest it sets off again when its goal has moved more than 3 m, or 20 m when it is told to hold. Without a way it waits two to four seconds; a way that fails does not by itself move it to the target. |
| Closing a door at once | The door counts as closed at once, whoever stands in it. Its lock stays as it was, and its close event does not run. |
| Moving a sound | A sound that is playing moves along without starting again, and a save keeps the new place. |
| Unlocking all songs | The music list of the main menu offers every track from then on. |

**Creatures that start undrawn.** A creature template has a field that says so (`WillNotRender`). Twelve templates set it, in areas of the Ebon Hawk, the Harbinger, Dxun and Korriban, and the spawn script of each turns drawing on again, some at once and some two seconds later, together with a shimmer (Confirmed, `content structure`).

**What the player sees of one.** A hostile creature that was not drawn stood 2 m in front of the player. It had no body, no shadow and no ring on the floor. Its name, its health bar and the marker of the target did show over the empty place, and the game took it as the target by itself. A click on the empty place neither selected nor attacked it (Confirmed, `original play`). Whether a click on the marker starts an attack is Unknown.

### Dialogue speaker resolution

For each dialogue entry that names a speaker:

1. Blank, or equal to the owner's tag (any case): the owner speaks. No search.
2. Anything else is an ordinary tag. Whether the word for "owner" is one too is not settled: one description says so, another has it give the owner as in KotOR I.
3. Search the owner's current area for the nearest object with that tag, case ignored, within 1000 units. An object marked force-always-update is exempt from the distance only, not the area.
4. Not found: the entry is skipped before its condition script runs. For openings, none left means nothing is shown. For entries after a reply, none left ends the conversation once the reply's action scripts finish. Failing again at presentation ends it at once.
5. Whoever resolves is shown and framed as the speaker. A missing speaker is never replaced by the player, who may still be addressed or take part in an animation.
6. A script-created object in the area counts, even if never placed there. Being far (but inside the limit) does not make a speaker absent.
7. The entry's listener and participant fields do not override any of this.
8. Each link may carry a second condition script with its own negation and a combining rule. Neither script runs when the speaker is missing.
9. The lookup remembers the objects it resolved during the conversation, checks that each is still in the owner's area within the distance limit, and refuses an object that already takes part in another conversation.

Whether a tag that matches nothing really skips its link, as steps 1 to 4 say, is in conflict with the reading that the owner then speaks the line; see [conversations.md](conversations.md). For KotOR I the order of speaker and condition is in that page too.

## Edge cases

- Routines that finish inside the call take effect before the next script statement.
- A random walk deletes everything queued behind it each time it runs. (KotOR I)
- A conversation start that cannot begin yet stays at the queue front, blocking that creature's later actions. (Both games)
- A jump with no free spot is silently skipped; a creation overlaps whatever is at the requested point. (KotOR I)
- A large negative base adjustment can wrap to a large positive base. (KotOR II)
- Removal by number can hit unrelated effect types sharing a first parameter. (KotOR II)

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Scripted start ignores the range switch | Confirmed | Not checked | original play; synthetic test in `cotoroid-core` `tests/dialogue.rs` |
| Equip and unequip take no queue time | Provisional | Not checked | original play (0.2 s resolution) |
| Conversation type discarded, start gates, ignore names | Provisional | Not checked | behaviour description |
| Random walk: repeats, queue clearing, step offsets and retries | Provisional | Not checked | behaviour description |
| Random walk: home kept with the action, walking gait, 3-second pause | Confirmed | Confirmed | original saves |
| Speech ranges of talk, shout and whisper | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Speech ranges of the silent volumes | Provisional | Provisional | behaviour description |
| Listener conditions, text shown to players, other volume values | Provisional | Not checked | behaviour description |
| Stock creature scripts call out silently when attacked and listen for it; the script of a companion not yet in the party can send them to the attacker | Not checked | Confirmed for the content; the effect in play is Unknown | content structure |
| Listen patterns: syntax, classes, whole-text and case-blind matching | Provisional | Provisional | behaviour description |
| Placement search, radii, fallback | Provisional | Provisional | behaviour description |
| Flags, AI level, stances, heal target, mines | Not checked | Provisional | behaviour description; synthetic tests in `tests/k2_batch_routines.rs`, `tests/k2_ai_routines.rs` |
| Party table, base-value changes | Not checked | Provisional | behaviour description |
| Effect removal by first parameter | Not checked | Provisional | behaviour description; synthetic test in `tests/effects.rs` |
| Door Cutting | Not checked | Provisional | behaviour description; synthetic tests in `tests/door_cutting.rs` |
| Message box, datapad, messages to the player, drawing, following, door, sound, songs | Not checked | Provisional | behaviour description; synthetic tests in `tests/k2_screen_routines.rs` |
| Some templates start undrawn and their spawn scripts draw them | Not checked | Confirmed | content structure |
| A hostile creature that is not drawn shows its name, health bar and target marker, and takes no click | Not checked | Confirmed | original play |
| Speaker resolution: nearest match in the owner's area | Provisional (see the conversations page) | Provisional | behaviour description |
| Two condition scripts per link; lookup limits | Not checked | Provisional | behaviour description |
| Create-item-on-floor's third argument has no effect | Provisional | Not checked | behaviour description |
| Inventory walks: pack order, containers, stores, delivery targets | Provisional | Provisional | behaviour description |

## In Cotoroid

- Registry, binding and the world-free routines, with decisions where reference engines disagree: [specs/engine-actions.md](../../../specs/engine-actions.md). Those choices, including script round and turn lengths, are Cotoroid's.
- Listen patterns: the language above is built for both games. Three choices: an empty last alternative (`a|`) is allowed, which the description does not settle; patterns are kept by their text, not by a number, so overwriting a number with an empty pattern does not arise; nesting past 64 levels is invalid. [ADR-0022](../../adr/0022-combat.md) amendment 41.
- KotOR II: several messages show one after the other instead of the last alone, and a follower looks at the gap to its target instead of how far the target has moved: [ADR-0029](../../adr/0029-presentation-state.md) amendments 28 and 35, [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 48. There is no list of songs to unlock.
- KotOR II: nothing shows of a creature that is not drawn, neither name nor health bar nor marker, so that an ambush stays one ([ADR-0029](../../adr/0029-presentation-state.md) amendment 36).
- KotOR II: an opening whose speaker has not arrived is spoken by the owner instead of skipped, for conversations that open on a speaker who has not yet arrived. Field `GameTraits::absent_speaker_passes_over` in [specs/games.md](../../../specs/games.md); Provisional.

## Open questions

- (KotOR I, KotOR II) In a listen pattern, is an empty last alternative (`a|`) valid, and what does it match?
- (KotOR I) Does the private flag change anything in single player?
- (KotOR I) Which state of the caller or target stops a scripted start, and which combat-style modes are cleared?
- (KotOR I) What does a stored ignore name change in playback, and how long does a line wait for an unavailable participant who is not listed?
- (KotOR I) What does a client show for a non-instant weapon equip? How do player-started equips, a busy queue, and the combat-round list behave?
- (KotOR I) Which items does the item-specific equip check refuse?
- (KotOR I) Which appear effect is applied?
- (KotOR I) What is the pattern number's initial value, when is it written, which event script runs, and what do last-speaker queries return? Does stock AI use shouts and patterns?
- (KotOR I) Do the ranges of the silent volumes and the placement rule hold in live play?
- (KotOR II) Do the speech ranges hold in live play, those of the silent volumes included, and does a listener outside the party really leave its place for a fight it only hears?
- (KotOR II) Are the rest of the KotOR I rules above the same, listener conditions and pattern storage included? What is the party-member snap radius on arrival, and do creatures that overlap at rest drift apart?
- (KotOR II) Does a click on the target marker of a creature that is not drawn start an attack, and can one talk with such a creature?
- (KotOR I, KotOR II) Where does the walk of a container item start, and does a script's walk behave in play as described?
- (KotOR II) Which checks record a forfeit violation, and how is it encoded?
- (KotOR II) What does each AI level do to scheduling?
- (KotOR II) How do mines behave for non-creature owners?
- (KotOR II) When is the Door Cutting mark applied and cleared; does Door Sabering affect door damage?
- (KotOR II) Which systems read the map, transit, stealth-in-dialog and fade-hold values? What does the input-class second argument mean?
- (KotOR II) Do the mental abilities change known powers when adjusted?
- (KotOR II) Does an absent-speaker entry always get skipped, or do some dialogues speak it from the owner?
- (KotOR II) Does the owner word in a speaker tag name the owner?
