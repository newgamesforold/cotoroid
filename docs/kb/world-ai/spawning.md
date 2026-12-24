<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Spawning: encounters, respawn, corpse removal and placeables as power targets

Area: world and AI
Games: KotOR I partial (the removal of bodies Confirmed, the rest Provisional), KotOR II partial (encounters and the listing of the dead Provisional; when a body goes Unknown; trigger re-arming and placeable targets not checked)
Last reviewed: 2026-12-19

Creatures enter an area in three ways: they are placed in the area's file, a script creates them, or an **encounter** creates them. An encounter is a polygon in an area with a creature list, a difficulty and a reset rule. This page covers how an encounter fires, how many creatures it makes and where they stand, when it can run again, how a dead creature leaves the area, and how a placeable behaves as the target of a Force power. Hostility is on [factions-and-perception.md](factions-and-perception.md); the scripts an encounter runs are on [../scripts-dialogue/events.md](../scripts-dialogue/events.md).

## Summary

- An encounter fires for a living creature hostile to its faction that is inside its polygon while it is active and not started. `PlayerOnly` narrows this to the player-controlled creature and party members.
- (KotOR I) The creature count comes from a budget: levels of hostile creatures nearby, the encounter's difficulty, and a cost per list entry. The list is read from the most expensive entry down.
- (KotOR II) There is no budget. A count is drawn at random between the encounter's minimum and maximum, and three passes over the list fill it.
- (KotOR I) Creatures appear one per update at the spawn point farthest from the entering creature; (KotOR II) they are dealt round-robin over the spawn points. Both games: no appear animation, and they keep their own template's faction, appearance and scripts.
- The encounter stays started until every creature it made is dead or removed. If `Reset` is set it can run again after `ResetTime` seconds, up to `Respawns` times.
- (KotOR I) An ordinary trigger that creates creatures from a script re-arms on every exit and re-entry.
- (KotOR I) A destroyable creature leaves the area a fixed delay after death: the appearance's `DestroyObjectDelay`, or 3 seconds when blank, counted from the death tick.
- (KotOR II) One description gives the same delay, but original saves keep many ordinary dead creatures in areas the party has left, so when a body goes is Unknown.
- (Both games) A dead creature not yet removed still appears in area listings.
- (KotOR I) A placeable can be the target of a Force power. Its own script decides the reaction, and it stays a valid object afterwards.

## KotOR I

### Encounter fields

| Field | Meaning | Default |
| --- | --- | --- |
| `Active` | May fire. | on |
| `Started` | A wave is in progress; blocks firing. | off |
| `PlayerOnly` | Only the player-controlled creature or a party member fires it. | off |
| `Faction` | The faction hostility is judged from, for admission and for the area scan. Not given to spawned creatures. | |
| `Difficulty` | Row of `encdifficulty.2da`; its `value` column adds to the difficulty index. | |
| `MaxCreatures` | Cap on living plus queued creatures. | 8 |
| `RecCreatures` | Minimum to aim for; drives the padding steps. | 2 |
| `Reset`, `ResetTime`, `Respawns`, `SpawnOption` | Whether, after how many seconds, and how many more times it runs; `Respawns` -1 is unlimited; reset needs `SpawnOption` 1. | |
| `CreatureList` entries | Template, `CR`, `SingleSpawn`, and an `Appearance` that has no effect. | |

Runtime counters: creatures alive from this encounter, waves made, a point pool, and the day and time of the last exhaustion.

### Admission (Provisional)

Order of events when a creature enters the polygon:

1. The enter event delivers the entering object.
2. The encounter records it as the last entered object.
3. Admission is evaluated (below); queued creatures appear on later updates.
4. Only then does `OnEntered` run.

Admission also runs when the encounter is built, becomes active again, or finishes a reset wait, so creatures already inside count.

Admission passes when:

- `Active` is on and `Started` is off;
- an object inside the bounding box and polygon is not dead (a party member is never dead here, even at 0 hit points; others are dead at 0 or less);
- the encounter faction's reputation towards it is 10 or lower ([factions-and-perception.md](factions-and-perception.md));
- with `PlayerOnly` on, the object is also player-controlled or in the active party.

Combat in progress does not stop admission or spawning. A stealthed creature is not refused once an enter event reaches the encounter.

### The budget (Provisional)

Challenge cost of a number *x*:

| *x* | Cost |
| --- | --- |
| 0, or 1 up to below 50 | 1.5 to the power of the whole part of *x* |
| above 0 and below 1 | one of five fixed steps, 1.5 to the power of minus 0 through minus 4, picked by which threshold in `fractionalcr.2da` column `Min` the fraction reaches |
| negative, or 50 and over | 1.5 to the power of *x* |

When an entering creature fires the encounter:

1. Scan a box 30 world units either way of it. Each non-dead object hostile to the encounter's faction adds the cost of its effective level: full total level for the player-controlled creature, half (rounded down) for anything else. Party members count, not only the leader.
2. If the sum ("area points") is non-zero: difficulty index = whole part (toward zero) of [log base 1.5 of (area points x 0.25)] + 0.5, plus the difficulty modifier from the `value` column. A script can change the row at runtime.
3. The spawn pool grows by the cost of (difficulty index - 1). A zero sum adds nothing.

### Choosing creatures (Provisional)

Sort the list from highest `CR` to lowest. *Slots* = `MaxCreatures` minus creatures already alive. Three passes build the queue:

| Pass | Runs while | Does |
| --- | --- | --- |
| Descending | fewer than *slots* picked and budget remains (10 percent slack allowed) | Takes an unused `SingleSpawn` entry first. Otherwise, for a non-zero `CR` that fits: draws at random inside a run of equal `CR`, or repeats a lone entry while it fits; each pick costs its cost. |
| Split | picks are under `RecCreatures` minus those alive and the pool exceeds the cheapest cost | Goes back over picks costing more than the cheapest and swaps each for cheaper ones, only if the saving exceeds 0.001. |
| Padding | picks are still under the minimum, including when nothing fit | Draws from the cheapest group with non-zero cost; moves up a group only when every member of a group is a used `SingleSpawn`. |

Afterwards a pool below the cheapest cost is cleared. `SingleSpawn` marks clear at exhaustion. An entry's `Appearance` never changes the creature.

### Placement (Provisional)

- One creature per update: the front of the queue leaves it, its cost moves from the pool to the active total (pool not below 0), and the alive counter rises.
- With spawn points: use the point with the greatest 3D distance from the entering creature. Find a walkable spot within 20 units, set the height from the walkmesh, face the direction at angle (pi/2 minus the point's `Orientation`).
- With no spawn points, or no spot near the chosen one: search within 40 units of the encounter's position and face angle 0. If no spot exists, the queued creature is dropped.
- No appear animation.
- A spawned creature is a full creature: it runs its template's spawn script and gives normal kill experience.

### Wave end and reset (Provisional)

- Each spawned creature lowers the alive counter once when it dies, is destroyed or is removed. No new wave starts while the counter is above 0.
- At 0: run `OnExhausted`, clear `SingleSpawn` marks, turn `Active` and `Started` off, and when `Reset` is 1 stamp the world day and time.
- Each update, with `SpawnOption` 1, `Reset` 1, a stamp, `ResetTime` seconds elapsed (or the world day changed), and waves made below `Respawns` (or -1): count the wave, clear the stamp, turn `Active` on, evaluate admission at once, then zero the pool.
- The clock is world time and runs while the player is elsewhere.
- While active, `OnHeartbeat` runs every 6 seconds of world time. `OnExit` records the leaving object, updates the area's membership, then runs. `OnUserDefined` records the event number, then runs.
- Saved: configuration, wave progress, reset stamp, entered and left state and queued creatures. Spawned creatures are saved with the area's creatures and keep their encounter link.

### Ordinary triggers that create creatures (Provisional)

An ordinary trigger's `OnEnter` fires on each outside-to-inside change and not while a creature stays inside. The trap one-shot flag does not apply to it. Any limit lives in its script. Dead creatures not yet removed still appear in area listings, so a script that counts creatures there can be blocked by corpses until they are removed. Whether a creature placed inside a trigger, for example by an area change, raises an enter event without moving is Unknown.

### Corpse removal (Provisional)

1. The delay comes from the `DestroyObjectDelay` column of the creature's appearance row; blank means 3 seconds.
2. A delayed destroy event is queued at the death tick. It does not wait for the death animation.
3. When it fires for an eligible creature (destroyable, not plot, not a party member), `FadeDelayOnDeath` decides the fade: a number, including 0, is the fade delay with instant hide off; blank means instant hide on. Area and encounter links are cleaned and the object is deleted.
4. After deletion neither the area listing nor a tag lookup finds it. Before deletion a dead creature is listed.
5. Loot and the body container come from a separate drop-loot step with its own delay, so a visible container proves nothing about the creature object.
6. A creature's death applied to itself follows the same path as one applied by another.

### Placeables as power targets (Provisional)

Some scenes use placeables to stand for held creatures. The general mechanisms:

| Mechanism | Behaviour |
| --- | --- |
| Plot protection | Weapon damage cannot destroy or kill a plot-protected placeable. |
| Targeting | A Force power can target a placeable in the same area; the creature-only hostility gate does not apply. |
| Reaction | The placeable's own script decides what a cast does. The engine supplies the cast event. |
| Persistence | A placeable a script has neutralised stays a valid object in the area. |
| Validity | An object-validity check does not look at faction. A neutralised placeable still passes it. |

## KotOR II

Status for the encounter parts: Provisional (`behaviour description`, medium confidence unless marked). Corpse removal and the listing of the dead: Provisional (below). Ordinary trigger re-arming and placeables as power targets: not checked.

### What is the same as KotOR I

- Admission: only while `Active` is on and `Started` is off; a candidate inside the bounding box and polygon qualifies when it is not dead and the encounter faction's reputation towards it is 10 or lower; `PlayerOnly` adds the player-controlled or party-member condition. Combat does not block admission or spawning, and a delivered enter event is not refused for stealth. Whether a crossing by a stealthed creature produces an enter event is not described.
- The faction only judges admission. Spawned creatures keep the faction, appearance and scripts of their own template, and an entry's `Appearance` is not even read.
- The list is sorted from highest `CR` to lowest. `MaxCreatures` (8 when unset) caps a wave; `RecCreatures` (2 when unset) sets the smaller number to aim for. A `SingleSpawn` entry is used once per cycle and its mark clears at exhaustion.
- One creature leaves the queue per update. Each takes the position found within 20 units of its spawn point, or, when there are no spawn points or none fits, within 40 units of where the encounter itself stands, facing 0; with no spot at all the entry is dropped. The point's `Orientation` sets the facing as in KotOR I. No appear animation.
- Wave end, `OnExhausted`, the reset stamp on world day and time, `ResetTime` in seconds, `SpawnOption` 1, `Respawns` (-1 unlimited), the 6 s `OnHeartbeat`, the order "evaluate admission, then run the enter script" and the save contents match. The saved state also holds each entry's guaranteed count (below). The spawn pool is not saved.

### What differs

| Topic | KotOR II |
| --- | --- |
| Challenge scan | None. Firing does not scan the area, compute a difficulty index or grow a pool. The difficulty table and the fractional table still exist with the same values but play no part in building the queue. |
| Count | When the encounter fires from the not-started state, a target is drawn uniformly from `RecCreatures` to `MaxCreatures`, both included. A target of 0 or less queues nothing. |
| Entry field | Each list entry has a `GuaranteedCount` (default 0). |
| Pass 1 | Down the list from the highest `CR`: each unspent `SingleSpawn` entry is queued once and marked spent, the target falling by one each time; stop at 0. |
| Pass 2 | If at least one repeatable (`SingleSpawn` off) entry exists, down the list again: each repeatable entry is queued `GuaranteedCount` times, the target falling by one per pick; stop at 0. |
| Pass 3 | While the target is above 0 and repeatable entries exist, draw uniformly among all repeatable entries, one at a time. |
| Spawn points | The creatures are shared out evenly: each point in turn gets the queue length divided by the number of points, rounded down, then the next point is used, wrapping round. With fewer creatures than points each point gets one, and the step to the next point comes before the first creature. Distance from the entering creature plays no part. |
| Spawned creatures | They run their template's spawn script and give kill experience (low confidence: not checked separately for this game). |

### Corpse removal and the dead in listings

What follows is one description of KotOR II. Original saves contradict its delay: many ordinary, destroyable dead creatures are still there in areas the party has left. When KotOR II removes a body is therefore Unknown.

Status: Provisional (behaviour description, medium confidence). Same as KotOR I.

- A destroyable creature that is not a party member or plot creature and takes the ordinary death path is removed after the delay its appearance row gives. With no delay configured the removal is due about three game seconds after the death is processed, nominally 3000 ms. The fade is chosen from the same `FadeDelayOnDeath` column; whether 0 and blank differ as in KotOR I is not checked.
- When the removal is processed and still allowed, the creature is taken out of its area and out of other creatures' targets in that update. After that neither an area listing nor a tag lookup finds it.
- Until then, an area enumeration that matches the requested object type can return a dead creature that is still a valid member of the area. Death alone does not drop it from the list. Once removed, it can no longer be counted.
- Update lateness, the visual fade, looting and area unload are not established.

### Not checked

Whether an ordinary trigger re-arms on each outside-to-inside change, and Force powers on placeables.

## Edge cases

- (KotOR I) `MaxCreatures` caps living plus queued creatures, so a still-alive wave limits the next.
- (KotOR I) A `CR` of 0 is skipped by the descending pass and reached only by padding.
- With no walkable spot near either position, the creature is dropped without a replacement.
- An encounter whose wave is never fully killed never resets.
- The reset stamp uses world time, so an encounter can be ready the moment the player returns.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Admission: not dead, reputation 10 or lower, `PlayerOnly` | Provisional | Provisional | behaviour description; reference engine KotOR.js `002dfe03` (field meanings) |
| Budget, difficulty index, creature list passes | Provisional | Not applicable (its own rules, below) | behaviour description |
| One spawn per update, 20 and 40 unit searches, no appear animation (farthest point: KotOR I) | Provisional | Provisional | behaviour description |
| Wave exhaustion and reset on world time | Provisional | Provisional | behaviour description |
| Ordinary trigger re-arms on each outside-to-inside change | Provisional | Not checked | behaviour description |
| An ordinary body is gone soon after death | Confirmed | Unknown (a description says so; original saves keep many bodies) | original saves; behaviour description |
| The delay is `DestroyObjectDelay`, default 3 s, from the death tick | Provisional | Unknown | behaviour description |
| `FadeDelayOnDeath` 0 differs from blank | Provisional | Not checked | behaviour description |
| Dead creatures listed until removed | Provisional | Provisional | behaviour description |
| Placeable power targets: plot protection, own script reaction, persistence, faction-blind validity | Provisional | Not checked | behaviour description |
| Spawn with no spawn point uses the encounter position | Provisional | Provisional | behaviour description; synthetic test in the encounter tests (`with_no_spawn_point_they_stand_at_the_encounter_position_counted`) |
| No area scan, difficulty index or pool in KotOR II; random count between the minimum and maximum | Not applicable | Provisional | behaviour description |
| KotOR II list passes: single-spawn entries, guaranteed counts, random fill | Not applicable | Provisional | behaviour description |
| KotOR II spawn points taken in turn, not by distance | Not applicable | Provisional | behaviour description |
| KotOR II spawned creatures run their spawn script and give kill experience | Not applicable | Provisional (low confidence) | behaviour description |

## In Cotoroid

- Encounters run in the core with a seeded random stream: [ADR-0053](../../adr/0053-encounters-spawn-creatures.md). (KotOR I) An encounter's `OnUserDefined` runs with the event number readable in the script; the number is not kept after it ends. Tests in `crates/cotoroid-core/tests/`: `any_hostile_creature_sets_off_an_open_encounter`, `reset_respawns_on_the_clock_after_the_wave_is_gone`, `set_encounter_difficulty_changes_the_row_used`.
- Cotoroid keeps a body for 60 seconds (longer if the death animation outlasts that) instead of using the appearance delay; content that relied on the short delay is fixed in content: [ADR-0025](../../adr/0025-items-and-inventory.md), [specs/items.md](../../../specs/items.md) section 13, [ADR-0063](../../adr/0063-cotoroid-fixes.md). Tests: the suite `crates/cotoroid-core/tests/corpse_fade.rs`.
- (KotOR II) Departure: encounters follow KotOR I's budget, queue and farthest-point rules, and the guaranteed count is not read ([ADR-0053](../../adr/0053-encounters-spawn-creatures.md)).
- (KotOR I) The 60 seconds do not count for scripts: from the original's removal delay on, tag lookups and nearest-object queries no longer find an ordinary dead creature (not the player, a party member or companion, a plot or indestructible creature, or one whose body-bag row keeps the body), so a respawn script counts what it counts in the original ([ADR-0025](../../adr/0025-items-and-inventory.md) amendment 32).
- Placeable power targets are generic; no rule is written around one scene.
- (KotOR I) A body that leaves a bag stays for 500 ms after its removal (the fade) begins, and the bag appears when the body is destroyed ([ADR-0025](../../adr/0025-items-and-inventory.md) amendment 31).

## Open questions

- (KotOR I) Does a stealthed creature produce an enter event on crossing an encounter boundary, and how often are enter events delivered while it walks?
- (KotOR I) What do encounter timers do during a modal conversation or full-screen cutscene?
- (KotOR I) Does a creature placed inside a trigger by an area transition or script placement fire its enter event without moving?
- (KotOR I) How long is the visual dissolve after removal, and what happens to a pending corpse when the area unloads?
- (KotOR I) What is the exact order between the body container and the object deletion within one update?
- (KotOR I) Does looting change when a corpse is removed?
- (KotOR II) When is an ordinary body removed, and does it depend on its loot, on looting or on the party being near?
- (KotOR II) With fewer queued creatures than spawn points, which point does the first creature take?
- (KotOR II) Does a stealthed creature produce an enter event on crossing an encounter boundary, and what do encounter timers do during a modal conversation or cutscene?
- (KotOR I) Does placing a creature inside an ordinary trigger raise an enter event without movement?
- (KotOR II) Does an ordinary trigger re-arm on each outside-to-inside change?
- (KotOR II) Do power casts on placeables follow the same mechanisms?
- (KotOR II) Do 0 and a blank `FadeDelayOnDeath` differ as in KotOR I?
