<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Factions, reputation and perception

Area: world and AI
Games: KotOR I partial (reputation bands, attack rules and perception ranges and cadences Provisional; the rest of perception Unknown), KotOR II partial (reputation, attack rules, party faction rules and perception ranges Provisional; the rest not checked)
Last reviewed: 2026-12-19

Every creature belongs to a faction. A table of reputations says how each faction feels about the others and about the player. Reputation decides who fights whom, what a click on a creature does, and whom an encounter fires for. Perception is the separate question of who can see or hear whom. This page covers the table, hostility on attack, what a script does to a party member's faction, and what is known of perception. Encounter admission: [spawning.md](spawning.md). Creature behaviour once hostile: [creature-ai.md](creature-ai.md). Party membership: [party.md](party.md).

## Summary

- Reputation runs 0 to 100: 10 or lower is hostile, 11 to 89 neutral, 90 or higher friendly.
- The player faction and any other faction share one value, whichever order it is asked in.
- Attacking or damaging a creature does not change the table. Only a script that adjusts reputation does.
- A click starts an attack only on a hostile target. A queued attack action is refused only for a friendly target, so neutral creatures can be attacked.
- A script can change a party member's stored faction, but members stay friends inside the party, and the faction is reset when the party next spawns into an area.
- A party member ordered by script to attack the main character is rejected at once.
- Perception in the reference engines is range plus line of sight. The original reads sight and hearing distances from two range columns by role and scans at described cadences (Provisional); whether it tests a cone is not established.

## KotOR I

### Reputation (Provisional)

| Band | Reputation |
| --- | --- |
| Hostile | 10 or lower |
| Neutral | 11 to 89 |
| Friendly | 90 or higher |

- The player faction has id 0; other factions start at 1. The player faction and a non-player faction share a single value, so the lookup is symmetric and an adjustment shows in both orders.
- Scripts change reputation with the adjust command, which needs a source in a non-player faction that is not a plot object. An adjustment of minus 100 from a neutral or friendly start leaves the value hostile.
- A script can also make one creature a temporary enemy. How that combines with party threat tracking against a neutral creature is unknown.

### Hostility on attack (Provisional)

| Action | Rule |
| --- | --- |
| Queue an attack or deal damage | Never writes to the reputation table. A neutral creature that is hit stays neutral. |
| Default click on a creature | Attacks at 10 or lower. Above 10 it opens interaction or conversation. The reticle colour and tooltip follow the same line. |
| Attack action from a script, the AI or a command | Admitted for hostile and neutral targets; refused for friendly targets (90 or higher). A party member's attack is recorded for threat tracking and alerts nearby observers. |

- Hostility that appears after an ambush comes from area, dialogue or creature scripts calling the adjust or change-faction commands.
- Shipped companions keep the faction in their templates (a friendly non-player faction) and are flagged as party members on recruitment.
- Companion scripts use shared AI routines. They respect restricted mode, AI-off flags and pending player actions, and retaliate only against an explicit intruder target (melee-attack mode), an enemy (10 or lower) or a seen enemy. A neutral creature that is hit therefore draws no automatic response by itself.

### A script changes a party member's faction (Provisional)

- The change is accepted for any valid faction number unless the creature is the one under direct control (main character or companion alike), which is refused while controlled. Party membership does not block it. The standard-faction query then returns the new value.
- Between two party members reputation is 100 whatever their factions. For any other pairing, a party side counts as the player faction before the table is consulted. A member made hostile is therefore still a friend of the party, and combat between members never starts on faction grounds.
- If that member is ordered to attack the main character, the order is rejected as it is queued: the target counts as a friend, so no fight begins.
- When the stored faction is put back:

| Moment | Faction |
| --- | --- |
| Conversation ends | Stays changed |
| Leader switch | Stays changed |
| Party spawns on arrival in an area | Reset to the leader's current faction |
| Party spawns to finish a load (module-load selection too) | Reset to the leader's current faction |
| A script adds a creature to the party | Not established |

- A template-tag lookup returns a member who has been spawned in the current area. An available companion who is not there is not returned.
- Two delayed steps of one script (faction change, then attack order) are queued in that order; which runs first at equal delays is not established.

### Perception (Provisional for the original; the reference engines differ)

Reference engines reone `9417f636` and KotOR.js `002dfe03` agree on a structure and differ in detail:

| Question | reone | KotOR.js |
| --- | --- | --- |
| Sight | Within the first range column of `ranges.2da`, in a 60 degree cone, with a clear line | Within the first range, clear line, no cone |
| Hearing | Within the second range column, no line needed | Within the second range with a clear line, only if not already seen |
| Range source | The template's `PerceptionRange` picks a `ranges.2da` row | That value, else a default row |
| Cadence | One area timer, 1 second | 3 seconds per creature |
| Line test | Ray between points 1.7 above both objects, against collision geometry | Ray from 1 above both, against closed doors and the current and linked room walkmeshes |
| Events | Heard, inaudible, seen, vanished; each runs `OnNotice`; hearing before sight | Seen and heard notifications, sight first |

In `ranges.2da`, `primaryrange` is the sight distance and `secondaryrange` the hearing distance, in metres. Rows hold the template choices, with separate rows for the default creature and the player.

**The original** (Provisional, behaviour description). Each creature has a sight distance and a hearing distance taken from the two range columns: the party leader reads one row, the other party members another, creatures outside the party their own configured pair, and a non-leader in combat a combat row. A creature scans within the larger of its two distances. Sight needs the 3D distance inside the range and a clear line; hearing needs the distance alone. An observer that is active checks party targets every 0.3 to 0.7 s, jittered, and its general scan runs at most every 0.2 s; an inactive creature scans every 4 s or more. A sighting or hearing changes only that observer's own list and events, and nothing is shared with allies. Whether the original tests a cone for ordinary noticing, and how it treats dead creatures, is Unknown. Noticing has no faction, reputation or party condition in the reference engines.

## KotOR II

- **Reputation bands, click gate, attack admission (Provisional, behaviour description):** the same as KotOR I. Lookups between the player faction and any other faction share one slot in either order; a pair outside the table answers 50; two active party members read 100, and a lone party side counts as the player faction. Hostile is 10 or lower, friendly 90 or higher, and a default click attacks only at 10 or lower. A queued attack is refused only against a friendly target, with a message, except when the attacker is in one of two special states in which the refusal does not apply. Attack and damage never write the table; only a script's adjust call (which needs a non-player source faction and a non-plot target), the table's own load and a save's restore do. The enemy test returns false for a placeable unless the placeable is flagged hostile.
- **Script faction change on a party member:** the same as KotOR I for the setter, the party override, the reset at spawn, the attack rejection and tag lookup (Provisional). Differences: tag lookup searches the module's tag list, not the area's; a script party spawn also resets the faction; the rejection does not apply when the attacker is in a passive-bypass mode.
- **Perception:** the enemy-sensing path needs an enemy classification, which party members never get, so they are not sensed that way (Provisional). Sight and hearing distances come from the same two range columns and rows as in KotOR I (a leader row, a follower row, a combat row for a non-leader in combat), with the same scan radius, cadences and sense gates (Provisional). The ordinary noticing cone and dead creatures: not checked.

## Edge cases

- (KotOR I) Reputation lookups for a faction number outside the table are not established; KotOR II answers 50.
- An adjustment on a plot object, or from a source with no non-player faction, does nothing.
- A save written while a member holds a changed faction keeps it; the original resets it when the spawn that finishes the load runs.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Reputation bands 10 and 90 | Provisional | Provisional | behaviour description; reference engine KotOR.js `002dfe03` |
| Player faction pair is shared | Provisional | Provisional | behaviour description |
| Attack and damage leave the table alone | Provisional | Provisional | behaviour description |
| Click attacks at 10 or lower; attack action refuses 90 or higher | Provisional | Provisional | behaviour description |
| An unknown faction pair answers 50 | Not established | Provisional | behaviour description |
| Enemy test is false for a placeable unless flagged hostile | Not checked | Provisional | behaviour description |
| Two override states skip the friendly-target refusal | Not checked | Provisional | behaviour description |
| Setter has no party guard; refuses the controlled creature | Provisional | Provisional | behaviour description |
| Party pairs read 100; a party side counts as the player faction | Provisional | Provisional | behaviour description; synthetic tests in the suite `party_side` |
| Faction reset at spawn on arrival and at load | Provisional | Provisional | behaviour description; synthetic test in the suite `party_carry_ai` |
| Order to attack the main character rejected | Provisional | Provisional | behaviour description |
| Tag lookup returns members spawned in the area | Provisional | Provisional | behaviour description |
| Noticing has no faction condition | Provisional | Not checked | behaviour description; reference engine reone `9417f636` and KotOR.js `002dfe03` for the range-and-line structure |
| Enemy-sensing path excludes party members | Not checked | Provisional | behaviour description |
| Ranges by role, scan radius, cadences, sight needs a line, hearing does not | Provisional | Provisional | behaviour description |
| Cone for ordinary noticing, dead creatures | Unknown | Not checked | — |

## In Cotoroid

- Factions and perception follow [specs/perception.md](../../../specs/perception.md) and [ADR-0024](../../adr/0024-factions-and-perception.md). The values chosen where the original is unknown are Cotoroid's, listed in the spec.
- Party members are friends of each other and take the player's faction on joining. A saved faction is restored on load instead of being reset: [ADR-0027](../../adr/0027-party.md) amendment 51, [specs/party.md](../../../specs/party.md).

## Open questions

- (KotOR I) Does the original test a cone for ordinary noticing?
- (KotOR I) Are dead creatures perceived?
- (KotOR I) How do temporary personal hostility, party threat tracking and companion AI interact against a neutral creature?
- (KotOR I) What faction does a script leave a creature with when it adds it to the party?
- (KotOR I) Does the game show any feedback when an order for a party member to fight the main character is rejected, and which of two equal-delay steps runs first?
- (KotOR I) How does a reputation lookup for a faction number outside the table answer?
- (KotOR II) Does ordinary noticing test a cone, and are dead creatures perceived?
- (KotOR II) What do the two override states of the attack action stand for in play?
