<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Modules and areas: loading, arrival, activity and the map

Area: world and AI
Games: KotOR I partial (a few timing and enter claims Confirmed by play, the rest Provisional), KotOR II partial (arrival, enter dispatch, dead creatures, the map and the return button Provisional; activity Provisional for the points checked; module loading not checked)
Last reviewed: 2026-12-20

A module is what the game loads in one go: an area with its rooms, walkmeshes and every placed object. This page covers which scripts fire when the party arrives, who stands where afterwards, what keeps running while the player is elsewhere in the area, how the dead stay in object lists, and how the exploration map and its return button behave. Archives are in [../formats-saves/resources.md](../formats-saves/resources.md), area files in [../formats-saves/gff.md](../formats-saves/gff.md), pathing in [walkmesh-and-pathing.md](walkmesh-and-pathing.md), the party in [party.md](party.md), script events in [../scripts-dialogue/events.md](../scripts-dialogue/events.md).

## Summary

| Topic | What happens | KotOR I | KotOR II |
| --- | --- | --- | --- |
| Loading | All placed objects exist as soon as the area is loaded | Provisional | Not checked |
| Trigger enters on arrival | (KotOR I) each party member standing in a trigger when placed enters it. (KotOR II) only the leader does; a follower placed inside does not | Provisional; bounded case Confirmed | Provisional |
| Area enter on arrival | Fires once for the party, not once per member | Provisional; bounded case Confirmed | Provisional |
| Control after a module change | A companion who led keeps the lead and stands at the arrival point | Provisional | Provisional |
| Activity | Scripts, heartbeats, perception and movement run everywhere in the loaded area, seen or not | Partly Confirmed | Provisional for the points checked |
| The dead | A fresh corpse stays in area lists, with its faction, until it is removed | Provisional | Provisional |
| Map | Coarse grid, every active member reveals, fog per cell; the grid's proportions differ by game | Provisional | Provisional |
| Return button | Three conditions gate it; the engine only closes the map and runs content; the party condition is read differently by game | Provisional | Provisional |

## KotOR I

### Loading

Status: Provisional (`behaviour description`; `content structure` for the file roles).

1. The module's resources are made current in the stack ([resources](../formats-saves/resources.md)).
2. The module info names the entry area, entry position and direction, and the areas.
3. The area comes from three files: the area file (name, tag, colours, map settings), the layout file (rooms in order) and the instance file (placed objects).
4. Every room has its own walkmesh, already in area coordinates. Room models sit at their layout offsets; walkmeshes are not moved.
5. One object exists per placed instance. The order in which the area stores them matters for enter events (below).

Nothing is created lazily when the party nears an object. Only encounter spawns and scripts add or remove objects afterwards.

### Enter dispatch

Mixed status; the table says which.

How an enter event arises. Each creature remembers which triggers and which area it was last inside. When it moves, or when it is placed (then the memory is empty), the game compares and emits events. Within a single update of one creature, exits come ahead of enters, and the enters go in the order the area keeps its objects. Crossing a trigger entirely inside one update emits enter, then exit.

| Event | Fires | Entering object |
| --- | --- | --- |
| Ordinary trigger enter (enabled, no trap, no transition) | for every party member inside at placement, and for every walked crossing | the member that crossed |
| Area enter, party | once for the whole arrival; only the head of the roster causes it, normally the leader | that member |
| Area enter, creature without a player client | once for each such creature | that creature |

Observed in one bounded case (`original play`): main character plus one companion, an entry trigger with only the main character in it, tried with the main character leading and with a companion under control.

- The trigger enter ran once at placement, naming the main character.
- The follower stood outside and produced nothing.
- The area enter ran once, naming the main character even with the companion in control.
- For the member at the waypoint, the trigger enter came first.
- Asking "who is the first player" returned the main character at arrival and afterwards, with the companion under control, including when the companion took the lead by a scripted leader-set call before the module change.

Counts and orderings beyond that case are Provisional (`behaviour description`). Unknown: runs when several members share a trigger (with or without a one-shot flag), ordering between members, first-player identity on other routes, and the entering object in the module-level client-enter script with a companion leading.

### Arrival

Status: Provisional (`behaviour description`; no run covers every route).

Order of events:

1. The party's recorded state decides who is under direct control. After either route (door or trigger, or a script-ordered module change naming a waypoint), a companion who led keeps the lead; otherwise the main character does.
2. The controlled member is put at the named waypoint, with its position and facing. If that point is unusable, a nearby usable point within 20 units is used. With no resolvable name, the member's own recorded arrival place is used.
3. The other members are placed next. Each lands at an offset from the leader that depends on the leader's facing and the member's own heading, shifted to a usable point within 10 units if need be, and faces as the leader does. The offset sizes are not established.
4. A leader inside a trigger enters it as part of step 2. A follower inside one enters it after the area enter (Provisional; the exact moment is not established).
5. By the time those enter scripts run, the control query already gives the right answer: true for the leader, false for followers.

### Activity and culling

Presentation and simulation are separate. Status: Provisional, except where marked `original play`.

**What the frontend draws**

| Aspect | Behaviour |
| --- | --- |
| Room set | The camera's room picks the set of visible rooms; a room dropping out fades over 0.25 s |
| Hidden-room objects | Left out of drawing and visual updates, unless flagged non-cull or outside the room bounds; visual-only model events on them do not fire |
| Small distant things | A periodic occlusion test (about every 0.33 s) can suppress them |
| Level of detail | No swapped meshes. Skeleton work eases off with distance from the camera relative to the object's size |
| Lights and shadows | Nothing beyond 35 world units from the camera casts or receives; up to three dynamic lights per target, fading in over 0.3 s and out over 0.15 s |
| Positional sound | Culled by listener distance alone; room visibility plays no part. Playback is limited by the priority groups and by the mixer's channel budget |
| Overhead speech | Cancels beyond 6 world units |
| Target reticles | 64 pixels at 5 world units or nearer; the size falls in a straight line to 16 pixels (doors and placeables) or 32 (creatures) at 30 units and stays there beyond |
| Frame step | Simulation and drawing both advance by the elapsed frame time, clamped to an upper bound; a debug mode can fix the step |

**What the world does regardless**

- Creature heartbeats are staggered at 3000 to 4199 ms. Placeables, doors, triggers, effect areas, areas and modules beat every 6000 ms or more. All of them beat everywhere in the loaded area; only an inactive area is throttled.
- Objects have an activity level that the engine assigns (scripts cannot set it): inactive or new, in an area with a player, in combat, and player or follower at the top. An object in combat is promoted from the second level to the third.
- Perception works across the whole area. A creature checks others within its sight or hearing range, using walkmesh line of sight, whatever room is on screen and however far the player is. Active watchers rescan party targets every 300 to 699 ms; inactive ones at least every 4000 ms.
- A hostile that goes out of sight leaves an active danger mark for 30 s, with a separate 60 s memory behind it. Both are cleaned on the creature's own heartbeat. While the mark holds, the creature stays engaged and sees no second "noticed" event for the same target; when 30 s pass without a refresh the mark clears and the creature's AI gets an expiry event. The 60 s memory settles duplicate noticed and lost-sight transitions when neither side carries a danger mark. The "last hostile" script query does not read any of this.
- Walking creatures in unseen rooms move step by step on the walkmesh, with no teleport.
- Combat round timing, damage and script events never wait on drawing or on animation.
- Uncontrolled party members act at every distance. A following member's speed rises with its distance from the leader, in three bands. A forced move has a time limit (30 s by default) after which the creature jumps to the target. A stalled follower picks a fresh walkable spot near the leader.
- Three clocks run: world time (stops under manual pause, and under a dialogue stop if one is set), active time (stops only under a dialogue stop) and pause time (never stops). Heartbeats, round timers, ordinary movement and scheduled delays follow world time. World time goes on during a conversation: a conversation sets only its own flag (Provisional, the later and more specific description; see [../scripts-dialogue/conversations.md](../scripts-dialogue/conversations.md)). An earlier description says a full conversation sets the dialogue stop for its whole length, a one-line bark not; that stays an open question.
- A corpse is removed after a delay set by the creature's appearance (3 s if it sets none). A loot bag appears 500 ms after death. Visual projectiles end after 3000 ms.

`original play` (Confirmed for exactly these): creature heartbeat periods and placeable periods fell in the ranges above, equally for objects in hidden and in visible rooms; a creature in a hidden room walked to its goal without teleporting; two non-party creatures in a distant unseen room saw each other when close; combat between them raised both to the combat level. Whether a hidden-room object is drawn could not be read and stays unconfirmed.

### Dead creatures in object lists

Status: Provisional (`behaviour description`).

| Moment | State |
| --- | --- |
| During the death script | The creature is dead, still in its area, faction untouched |
| After the script, same instant | Hit points are clamped, ordinary effects are stripped, removal is scheduled |
| Until removal (appearance delay, 3 s default) | It appears in area walks and shape walks; death and hit points exclude nothing |
| After removal | It no longer resolves; the faction query answers -1 |

- Guards (plot, minimum hit points, immunity) can stop the whole sequence, just as they stop the death.
- A death never alters the stored faction.
- A walk whose current object no longer resolves ends at once.
- A party member's retention after death is not established.
- Consequence: a script that counts a faction by walking the area, without asking whether each creature is dead, counts the creature that has just fallen.
- Unknown for the death script itself: what happens when it yields or defers work.

### The exploration map

Status: Provisional (`behaviour description`).

**Grid**

| Item | Rule |
| --- | --- |
| Domain | 440 by 256 units, from the area's resolution (`MapResX`), north axis (`NorthAxis`, 0 to 3) and zoom (`MapZoom`) |
| Horizontal intervals | `MapResX`; if it is 0 or exceeds 88, 88 |
| Vertical intervals | the larger of 1 and the whole part of X times 256/440 |
| Positions | one more than intervals each way (example: X = 19 gives 20 by 12) |
| Sampling | world point to 0..1 across the map's reference points, scaled to the domain, clamped, rounded to nearest with halves up; equal results share one explored bit |

**Reveal**

| Source | Effect |
| --- | --- |
| Party position update | radius 1 about each active member, leader or not |
| Script reveal, radius -1 | every cell |
| Script reveal, radius 0 or more | diamond: offsets (a, b) with \|a\| + \|b\| <= r, stepped in grid-cell widths |
| Script reveal, radius -2 or less | nothing |

Unknown: how often or after how much movement the update runs, whether exploration is kept in saves, and the precise blending.

**Drawing**

- Full map and minimap draw each unexplored cell as a dark radial fade, opaque in the middle and clear at the rim, four cell intervals across. Deep unknown ground is solid; borders feather.
- In the standard HUD the minimap is a 120 by 120 pixel window onto a 512 pixel map picture, showing 120 of the 440 domain units across at zoom 1.
- The minimap image never turns. Only the player arrow turns: the controlled creature's heading plus an offset chosen by `NorthAxis` (0, 180, 90, 270 degrees for values 0 to 3).
- `MapZoom` shrinks the minimap's base picture by its inverse. The full map and the fog stepping ignore it.
- Notes on unexplored cells are hidden and skipped when cycling through notes.

### The map return button

Status: Provisional (`behaviour description`). Only the mechanism is described; where the button leads is content.

Three settings steer it: a show flag, a label text and a confirmation text. Content can change them; a two-argument change leaves the confirmation text at 0. They reset when the client starts and on every module or save load, but not when the party changes area within a module.

On opening the map, content gets one chance first (the map-open script), so its settings changes show at once. Then three conditions are judged:

| Order | Must hold | Refusal if it fails |
| --- | --- | --- |
| 1 | The area is not flagged unescapable | the first message |
| 2 | Every active member is within 30.0 m (inclusive) of the leader | the second message |
| 3 | No creature hostile to any active member currently perceives that member | the third message |

The first failing row picks the message. Combat flags are not tested apart from row 3. The party-selection button on the map shares the three conditions and ignores the show flag.

| State | Button | On press |
| --- | --- | --- |
| Conditions fail, or flag clear | Visible but dimmed (flag clear: still labelled by its text) | Single-button modal with the refusal message; with the flag clear and nothing failing, the first message |
| Conditions hold and flag set | Live | OK/Cancel modal with the confirmation text; a text of 0 does not skip it |

- Cancel closes only the modal.
- OK closes the map, and only when that works runs the return script.
- A missing or failing return script is ignored: map closed, no error shown.
- Nothing else happens on confirm. Destinations, stored return points, healing and status changes belong to content.

## KotOR II

| Part | Status | What is known |
| --- | --- | --- |
| Loading | Not checked | |
| Trigger enters on arrival | Provisional (medium confidence) | Only the leader's placement checks trigger occupancy: a leader placed in an enabled ordinary trigger enters it, and those enters run before the party's single area enter. A follower standing in such a trigger when it is placed raises nothing, neither as it is placed nor on the first area update (whether that comes before or after the area enter), and does not count as inside. Falling into formation behind the leader checks nothing either. Such a follower enters the trigger only on a later update, if a movement of another kind (a jump, a combat step, direct control, a pathfinding fallback) checks its occupancy while it is still inside. Whether followers that walk in formation across a trigger boundary raise enters is not clear from the description. Ordinary crossings by a party member whose movement does check occupancy raise one enter per crossing member, with that member as the entering object. |
| Area enter on arrival | Provisional (medium confidence) | Once per arrival, and only the first member of the roster raises it; that member is the entering object, and the leader's trigger enters come first. Followers raise none. A creature with no player attached is not held to the roster rule. |
| Who is "first player" | Provisional | With a companion in control, whether after an ordinary switch or right after a module change, the first-player query still names the main character, while the control query singles out the companion instead. A scripted player switch may change the first-player answer. |
| Effect on arrival-point triggers | Provisional (low confidence) | A small trigger whose script lets only the first player through does not pass a companion leader, so with a companion leading its guarded path is not taken at arrival. A main character placed inside it as a follower does not enter it at arrival either (see above); it could fire it only on a later update that checks its occupancy. With the main character leading, the guard passes. At the party ship's entry module, the trigger that sends the party off the ship lies behind both follower slots (see Placement), so no follower is inside it on a companion-led arrival and the party does not leave the ship; the main character leaves only if it later moves into the trigger on an update that checks occupancy. The restoration revision gives the same result. |
| Control after a module change | Provisional | After a door or scripted change, a companion who had been switched to stays in control. If a script made the switch, the first-player answer after loading may be the companion instead of the main character. |
| Placement | Provisional | Leader: waypoint position and facing, a usable point within 20 units if the exact one is not usable, recorded arrival place without a name. Followers: placed in party order at fixed offsets from the leader, not from the formation table, and facing as the leader does. Slot 1 stands 1.5 to the leader's right and 0.7 behind (1.655 away); slot 2 stands 1.5 to the left and 0.8 ahead (1.700 away). The sideways part of both offsets changes sign once the leader has last turned back by more than 90 degrees from its previous heading while the party followed; it starts unmirrored. Walking in formation across a trigger's edge runs no enter script. Each offset is rotated to the leader's facing and applied where the leader stands; a blocked spot gives way to the nearest usable point within 10 units. A follower can thus land in a trigger the leader's point is outside. The offsets are preset, not read from the formation table. |
| Dead creatures | Provisional | As in KotOR I: area and shape walks list a corpse until removal, its faction is unchanged and reads -1 after removal, order of death handling the same. One piece of game content counts a faction by walking the area without a death test and still ends its fight at zero in play; the reason is Unknown (the corpse's faction may differ from the counted one, or something outside these rules changes it). Whether that outcome was seen in original play is not recorded. |
| Activity | Provisional (medium confidence), only for the points listed | Same as KotOR I where checked: the non-cull flag on objects, ambient loops of room models starting at room load, the line-of-sight and walk-check bits of the surface materials and the perception range table, positional sound distance and priority tables, a corpse delay defaulting to 3 s, a stepped frame time with a debug fixed-step mode, a forced move's timeout jumping the creature to its target, and a stalled follower 7 or more units from the leader re-picking its formation point. Not checked: the scheduler budget, the heartbeat bounds, the 0.25 s room fade, the 35 and 252 unit cutoffs, the occlusion cadence, the reticle sizes, the bag and projectile timers and the follow speed bands. |
| Map | Provisional (medium confidence) | Same rules as KotOR I (grid, the diamond reveal, every active member revealing, the unexplored fog quad four cells across, the arrow turned by the north axis, hidden notes on unexplored cells) on a different domain: 588 by 294 units, exactly 2:1, instead of 440 by 256. The horizontal count clamps at 88 as before; vertical intervals are the larger of 1 and the whole part of X times 294/588; each offset step is the whole part of 588 over X by 294 over the vertical count. Unknown: update cadence, persistence, the zoom values of the campaign's areas. |
| Return button | Provisional (medium confidence) | Same settings, resets, defaults, modals and dispatch as KotOR I, and the same three conditions in the same order. The second condition differs: it is a per-creature status check over the leader and every active member, not a 30 m distance test. What that status is has not been established. After a game-interface panel opens, the game can run a pending screen-change script. |

## Edge cases

- A member placed inside a trigger enters it without walking, in the bounded KotOR I case. Other flags are Unknown.
- (KotOR II) With a companion leading, the guard on a small arrival trigger is not passed by the companion, and a main character placed inside it as a follower raises no run at arrival.
- A waypoint that does not resolve: the controlled member goes to its recorded arrival place (Provisional, both games). A blocked point beyond the search radii: Unknown.
- Entry area missing or empty in a module's info: Unknown for the original.
- A dead or absent member at transition: not covered.
- Return button with the flag clear and every condition passing: refusal modal, first message.
- A missing return script: map still closes.
- A hostile that has merely seen a party member blocks the return button, even with no fight.
- A body leaves every list the moment it is removed.
- A frontend may cull hidden rooms; it must not pause their simulation.
- Whether a hidden-room animation resumes or restarts when its room reappears is Unknown.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Trigger enter at placement for a member inside, naming that member (bounded case) | Confirmed | Not checked | original play |
| In KotOR II only the leader enters triggers at placement; followers placed inside do not enter at placement or on the first update | Not checked | Provisional | behaviour description |
| Area enter once per arrival, naming the placed member (bounded case) | Confirmed | Not checked | original play |
| Trigger enter before area enter for the waypoint member (bounded case) | Confirmed | Not checked | original play |
| First player is the main character with a companion in control | Confirmed (bounded case, including a scripted leader-set call) | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Per-member trigger enters generally; exits before enters; stored object order | Provisional | Provisional (walked crossings; the leader at placement) | behaviour description |
| Area enter limited to the head of the roster, once per arrival, after the leader's trigger enters | Provisional | Provisional | behaviour description |
| Companion keeps control across a module change and is placed at the waypoint | Provisional | Provisional | behaviour description |
| Follower offsets and the 20 and 10 unit searches | Provisional (offsets not given) | Provisional (fixed offsets given; 20 and 10 unit searches) | behaviour description |
| Offsets mirror after the leader's last turn-back of more than 90 degrees; formation walking across a trigger edge runs no enter script | Not checked | Provisional | behaviour description |
| Arrival-point guard triggers lose their scene with a companion leading | Not checked | Provisional (low confidence) | behaviour description |
| File roles in loading (area, layout, instance, walkmesh per room) | Provisional | Not checked | content structure |
| Creature and placeable heartbeat periods the same in hidden and visible rooms | Confirmed | Not checked | original play |
| Hidden-room creature moves without teleport; mutual perception in a hidden room; promotion to combat level | Confirmed | Not checked | original play |
| Activity levels beyond the promotion, scheduler order, perception cadences, danger and memory windows | Provisional | Not checked | behaviour description |
| Simulation unaffected by room visibility, in general | Provisional | Not checked | behaviour description |
| Three clocks and what each stops; world time goes on in a conversation | Provisional | Not checked | behaviour description |
| Corpse delay, loot bag and projectile timings | Provisional | Not checked | behaviour description |
| Follower speed bands, forced-move limit | Provisional | Not checked | behaviour description |
| Forced-move timeout warp and 7-unit stall re-pick, corpse delay default, surface-material and range tables, ambient loops, non-cull flag | Provisional | Provisional | behaviour description |
| Presentation culling (fade, light and shadow cutoffs, occlusion, sound, bone depth, reticle sizes) | Provisional | Not checked | behaviour description |
| Dead creatures stay in walks until removal; faction unchanged; -1 after | Provisional | Provisional | behaviour description |
| Map grid, reveal radius, fog drawing, minimap rotation, zoom | Provisional | Provisional (grid domain 588 by 294; most map pictures fill their whole 2:1 width, where KotOR I's mostly stop at its narrower domain) | behaviour description; content structure |
| Return button settings, resets, admission, modals, dispatch | Provisional | Provisional (party condition is a per-creature status check) | behaviour description |

## In Cotoroid

- KotOR I: every member placed inside a trigger enters it, the leader at placement and each follower after the area enter, as the original is described (Provisional; ADR-0012 amendment 40).
- KotOR II: the leader enters at placement, before the area enter, as described. Followers placed inside a trigger count as already inside and enter only by walking in; the original is described as entering them on a later update that checks their occupancy, which Cotoroid does not model. See [specs/transitions.md](../../../specs/transitions.md).
- (KotOR I) The contact shadows and the real actor shadow stop at 35 units from the camera and take visible actors only; a room's looping clips stand still beyond 35 units from the room. Lights keep Cotoroid's own modern rules, a Cotoroid choice ([ADR-0039](../../adr/0039-area-lighting-view.md) amendment 4). The highlight ring over a mesh-less object is a presentation choice: [ADR-0029](../../adr/0029-presentation-state.md) amendment 25.
- (KotOR I) Cotoroid places followers on its own formation slots turned by the leader's facing, because the offset distances and angles are not given ([specs/transitions.md](../../../specs/transitions.md), ADR-0012 amendment 42).
- (KotOR II) Cotoroid searches for a usable arrival point within 20 m for the leader and 10 m for a follower, as above, but keeps its own formation places for followers instead of the offsets above ([ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 45, `arrival_search_mm` in [specs/games.md](../../../specs/games.md)).
- (KotOR II) The return button's party condition is the 30 m distance test.
- (KotOR I) Departure: Markers and notes go through the map transform, which swaps the axes for `NorthAxis` 2 and 3, because the original's placement rule for them is not described. Cotoroid does not apply `MapZoom` to the mini-map picture, which the original shrinks by its inverse (above); the full map and fog stepping ignore it as in the original. See [specs/area-map.md](../../../specs/area-map.md), ADR-0048 amendment 4.
- Area and shape walks leave out a dead creature from the moment of death in both games, against the original above, so a content battle counter cannot hold the player in (ADR-0012 amendments 38 and 39). Tests: the area-listing tests in `cotoroid-core`.
- The fog's fade is drawn as described above: each unexplored cell is a radial fade two cells in radius, the fades combined by their maximum (our choice: how overlapping fades combine is Unknown) ([specs/area-map.md](../../../specs/area-map.md), ADR-0048 amendment 3). Explored ground next to unexplored cells is therefore about half fogged and ground two cells away is clear.
- The reveal diamond is counted in grid cells rather than domain units; the two agree for a point on a cell centre ([specs/area-map.md](../../../specs/area-map.md)).
- An empty or missing entry area falls back to a listed area ([specs/module-loading.md](../../../specs/module-loading.md)); the original is not known.
- Transition details, return-button build and map storage: the specs above and ADR-0023 and ADR-0048. Factions and perception: [factions-and-perception.md](factions-and-perception.md), ADR-0024. Party follow rules: [party.md](party.md), ADR-0027.

## Open questions

- (KotOR I) How do overlapping fog fades combine?
- (KotOR I) How many trigger-enter runs result when two or more members are inside one trigger at placement, with and without a one-shot flag?
- (KotOR I) In what order do different members' enter runs happen on arrival?
- (KotOR I) Who is the first player at arrival on other routes (story-recruited party, ordinary leader switch)?
- (KotOR I) Who is the entering object in the module-level client-enter script with a companion leading?
- (KotOR I) What does the original do when the entry area is missing or empty?
- (KotOR I) What does the camera use as its room when it lies outside every room, and do hidden-room animations resume or restart on return?
- (KotOR I) Do hover picking, target cycling and overhead health bars have a distance cutoff?
- (KotOR I) Is there a cap on simultaneous shadow casters, particle pools, corpses or loot bags, and what happens when it is reached?
- (KotOR I) Does a full conversation stop world time, as one earlier description says (see the conversations page)?
- (KotOR I) How often does exploration reveal while walking, and does it persist in saves?
- (KotOR II) Does a module load match KotOR I?
- (KotOR II) Who is the entering object in the module-level client-enter script?
- (KotOR II) Why does a faction-counting death script that never tests for death still reach zero in play?
- (KotOR II) Do the scheduler budget, heartbeat bounds, culling cutoffs and follow speed bands match KotOR I?
- (KotOR II) What status does the return button's party condition read for each member?
- (KotOR II) How often does the map reveal while walking, does it persist, and what zoom do the campaign's areas use?
