<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Skills: checks, stealth, traps and locks

Area: rules and combat
Games: KotOR I partial (all Provisional), KotOR II partial (lock grades, lock blasting and the camouflage bonus Confirmed; kits, spikes and parts, stealth, mines, has-skill and speaker Provisional; Persuade, prices and the set-mine bonus not checked)
Last reviewed: 2027-01-02

Skills decide whether a character can open a lock, disarm or lay a mine, heal with a kit, avoid being noticed, or be offered a dialogue reply. Many outcomes belong to content scripts that read a skill value; the engine owns a short list of checks. This page covers how a check total is built, the has-skill query, stealth, mines and locks. Blast damage is in [effects.md](effects.md), skill bonuses on items in [item-properties.md](item-properties.md), healing kits in [item-use.md](item-use.md).

## Summary

- KotOR I: an engine skill check compares a total with a difficulty. The total uses a fixed 20 outside combat and one 1 to 20 die in combat. (Provisional.)
- KotOR I: the skill value in a check is the effective one: ranks, key ability and every effect or worn-item modifier.
- KotOR I: kit healing is a formula of the user's skill and an ability modifier, with no roll. Persuade, Awareness and prices are decided by scripts.
- Both games: the has-skill query is true for a skill usable untrained, and otherwise only with at least one trained rank. Items and effects never change it.
- KotOR I: stealth needs ranks plus an equipped device. A hostile observer rolls against the stealthed creature per sense, with rolls cached for 20 seconds.
- KotOR I: a mine is found by a timed search whose rate and reach depend on whether the searcher stands still. Disarm, recover and set each wait for a fixed hold before one check.
- KotOR II: locks have grades, and a mine can be attached to a lock to blast it open. KotOR I has neither.
- KotOR II: kits work as in KotOR I; spike and part costs follow the party leader's skill; sight carries extra stealth terms; mines have five tiers and a detection threshold that follows the difficulty setting.

## KotOR I

### Skill checks

All **Provisional** (behaviour description).

| Situation | Base added to the skill |
| --- | --- |
| Outside combat | 20, no die drawn |
| In combat | one die, 1 to 20 |

A check succeeds when total reaches the difficulty. What ends the combat state for this purpose is not established.

| Check | Total |
| --- | --- |
| Lock (Security) | effective Security + item bonus + base |
| Disarm, recover (Demolitions) | effective Demolitions + base |
| Set mine (Demolitions) | as above, +2 with 5 or more trained ranks (ranks, not the derived value) |
| Mine detection | effective Awareness + draw + context bonus (see Traps and mines) |

A worn item's skill bonus counts as an ordinary skill increase. Scripted unlocks are separate rules.

**Kits.** A medical kit has three tiers set by the spell the item casts; a fourth spell row on such kits is a separate poison-immunity ability. With tier `k`, effective Treat Injury `S` and Wisdom modifier `W`, the kit asks for `10k + kS + W` points of healing. Droid repair kits have three tiers with `S` the effective Repair and `I` the Intelligence modifier: `15 + S + I`, `25 + 2S + I`, `35 + 3S + I`. The amount restored is capped by missing vitality.

**Spikes and parts.** Computer and disabled-droid work consume spikes and repair parts. An operation can get cheaper by one unit for every four total points of the matching skill. Prices and floors are not established.

**Persuade.** Content scripts divide effective Persuade by (speaker hit dice + 5). Each attempt draws a percentage first, then compares it to a threshold chosen by ratio band and by difficulty tier (easy, medium, hard). Higher bands pass more often, band edges are inclusive, and a ratio above 1.0 passes every tier.

**Prices.** Price = item value times (store percentage plus per-visit adjustment), over 100, truncated. Persuade plays no part. A dialogue branch can set the per-visit adjustment.

### The has-skill query

Dialogue conditions use it to offer or hide replies, for example computer-use and repair options.

| Skill marking | Creature with no trained ranks | With one or more ranks |
| --- | --- | --- |
| Usable untrained | true, if the class may use the skill | true |
| Not usable untrained | false | true |

- A second column says whether every class may use the skill; it is the other half of the first row's condition.
- Item bonuses and effects never turn false into true. Droid-usable and non-player-usable markings do not change the answer.
- An invalid creature or an index outside the skills table answers false. Alternate indices for the Demolitions sub-actions are read as Demolitions.
- The answer reflects ranks and class at query time.
### Conversation speaker

- Returns the main character of the playthrough, always, with or without a conversation, whoever is under direct control. (Provisional.)
- Nothing is known about a party with no creature to resolve.

### Stealth

**Entering.** Needs ranks in Stealth and an equipped stealth device. Ranks alone do not work. By the game's content (provisional, not shown in play), the device is a belt of the base item the items table labels as a stealth unit: such belts carry no activation property, and some have no property at all. Toggling on in combat is refused. Entering turns on Solo Mode and stops followers moving; choosing another party member leaves Solo Mode on. The stealthed creature's own attack or combat entry ends stealth; combat among others does not. After a module change the party is unstealthed, Solo Mode stays on, followers stand still.

**Movement.** Stealth forces walk speed whatever the walk/run toggle says.

**Who rolls.** The observer evaluates the target, separately for sight and hearing. The observer alone gets perception changes and events. The target's stealth stays on, and nothing is shared with allies. If a perception change makes the observer hostile, only non-hostile and stealth actions aimed at the target leave its queue.

**Gates for both senses.** All must hold: target not hidden, same area, within the sense range (eye height added to the range test: 1.0 for sight, 1.5 for hearing), and the observer neither blind (sight) nor perception-suppressed (hearing). Sight also needs a clear line; hearing does not.

**Sight.** A target whose stealth mode is off is seen. Otherwise detected when `score >= 1`:

```
score = cone + stealth_term + awareness_term + observer_roll + combat + distance
```

| Term | Value |
| --- | --- |
| `cone` | -5 if the target is more than 135 degrees behind the observer, else 0 |
| `stealth_term` | `-(target_stealth + target_roll)`, `target_roll` 11 to 20; 0 for a non-skill stealth mode |
| `combat` | -10 if the observer is in combat |
| `distance` | 0 within 6 world units, else `-trunc(dist / 3)` |

**Hearing.** Heard at once when target effective Stealth is 0 or its mode is off. Otherwise detected when `score >= 1`:

```
score = los_base + stealth_term + awareness_term + observer_roll
        + area_modifier + combat + posture + trunc(-dist / 3) + size
```

| Term | Value |
| --- | --- |
| `los_base` | 0 clear; -2 if only a closed door or portal blocks; -5 times truncated obstacle distance if walls block |
| `posture` | -5 for a stationary target, +5 for a stationary observer |
| `size` | from -8 (smallest size code) through 0 (middle) to +8 (largest); other codes 0 |

The cone term does not apply to hearing.

**Awareness and rolls.**

| Observer | Awareness term | Roll |
| --- | --- | --- |
| Active search mode, or standing still | all of Awareness | 1 to 20 |
| Otherwise | half, truncated | 1 to 10 |

**Ranges.** Sight and hearing come from the two range columns of a ranges table: a leader row, a follower row, and each non-party creature's own pair. A non-leader observer in combat uses a combat override row for both. Scan radius is the larger of the two.

**Timing.**

| What | Interval |
| --- | --- |
| Active observer evaluates a party target | 300 to 699 ms, jittered |
| Inactive creature | 4000 ms or more |
| General perception scan, active | 200 ms or more |
| Cached target and observer rolls refresh | 20 s or more |

**Stealth XP.** An area can hold a pool for sneaking through. The first eligible party entry at its trigger takes the pool; a positive award empties it and closes the gate, so later crossings pay nothing. A deduction can apply: a new sighting of a party creature starts a 6 s observer-side countdown, and a party attack while it runs brings the deduction due on that observer's following update. A target already seen does not restart it.
### Traps and mines

Provisional (behaviour description).

**Families.** Four kinds (flash, fragmentation, plasma, gas) in three tiers. The traps table gives each tier a placement, a detection and a disarm threshold, all rising with the tier.

**Detection.** Effective Awareness plus a draw plus a context bonus against the detection threshold. It runs only if the detector's reputation toward the trap is under 90 and its faction differs from the trap's.

| Searcher state | Rate | Reach | Draw |
| --- | --- | --- | --- |
| Moving, ordinary detect mode | every 3.0 s | 3.0 world units | 1 to 10 |
| Active search mode, or idle in a standing pause | every 0.1 s | 20.0 world units | 11 to 20 (1 to 10 plus the 10-point bonus) |

- A periodic roll refresh every 20 s redraws a cached roll. How the player enters the active modes other than by standing still is not established.
- A find by a party member shows the mine to the whole party; a find by anyone else counts for that creature only.
- No line or geometry test applies to floor triggers, doors or placeables: a wall or closed door does not stop a find. Creature perception does test a line, with both ends raised 1.5 world units.

**Disarm, recover, set.** `D` is the disarm threshold, `S` the check total.

| Action | Succeeds when | Adverse activation |
| --- | --- | --- |
| Disable | `S >= D` | `S < D - 10` |
| Recover (returns one matching kit, mine removed) | `S >= D + 10` | `S < D + 5` |

- Between success and the adverse range, a failure is harmless and repeatable.
- Disable and recover hold 4.5 s on the animation clock after approach and facing, then check. Set needs the placer within 1.5 world units, holds 2.0 s, then registers the mine on a floor, door or placeable. These are action-clock times, not click-to-result times.
- A mine is armed when registered. A floor mine's footprint reaches 2 world units on each side along both axes. A one-shot mine disappears once fired.

**Where one stops.** Disabling and recovering a floor mine share one reach, measured from the middle of the mine. How large the mine is does not matter; how much room the character takes does. Somebody who walks up stops 2.25 m and their own personal space from the middle, and somebody who is already within about 2.35 m and that space starts at once, given a clear line of sight. Floor mines reach about 1.5 m from their middle, so this walk ends outside them. (Provisional, `behaviour description`, medium confidence.)

**Mines and who works on them.** The order to disable or recover spares nobody: stepping on the mine sets it off as it would without the order, and companions who follow can do so meanwhile. Other found mines on the way are neither avoided nor ignored. A mine fires when it is stepped onto, not while somebody stands on it, so an order given on top of a mine is carried out there. (Provisional, `behaviour description`, medium confidence.)

**Step-on.** Laid mines and content floor traps fire when all of these hold:

| Test | Reference for the reputation |
| --- | --- |
| Entering creature's reputation is 10 or lower | the creator (laid mines copy their layer's faction) or, with no creature creator, the trap |
| Its faction differs from the trap's | |
| It is not trap-immune (immunity channel 5) | |

Hostile creatures therefore set off the party's mines; friends do not. A forced activation, from a severe disable or recover failure, ignores reputation and faction but not immunity.

**Blast.** The blast reaches eligible creatures that have a clear line and stand inside a 3.3 world unit radius. Fragmentation and plasma deal Reflex-adjusted damage by tier; flash stuns eligible organic creatures for three rounds on a failed Will save; gas requests poison of the matching tier. In the content script each victim's adjusted damage feeds the next victim; that is the script's behaviour, not an engine rule.
### Locks

A lock has one open difficulty and a Security check against it (above). Grades, mines on locks and the not-blastable flag are absent from KotOR I templates. (Provisional, content structure.)

## KotOR II

### Skill checks

Status: Provisional (behaviour description).

- The eight skills keep KotOR I's order.
- Medical kits and droid repair kits have the same three tiers and the same formulas as in KotOR I.
- A recovery stim restores every party member in the first three slots: a dead member is raised, and each gets 10 vitality points at once.
- Spike and part cost: the cost of an operation is its base cost less one unit per four points of the party leader's effective Computer Use (spikes) or Repair (parts). If that figure is -3 or lower the operation is free; from -2 to 0 it costs 1; otherwise it costs the figure.
- The Demolitions bonus for setting a mine, the Persuade bands and buying and selling were not checked. The base of a disarm or recover check and the mine detection draws are under Traps and mines; Security is under Locks.

### The has-skill query

**Provisional** (behaviour description).

- The KotOR I table holds (the usable-untrained column drives it).
- Stealth is the exception: any tier of the camouflage power family, or the personal cloaking shield feat, makes it true at zero ranks regardless of class; a camouflage holder with no ranks also counts one rank (see the camouflage bonus below). `GameTraits`: `stealth_without_ranks`.
- A character with no ranks in Computer Use or Repair sees the replies gated on having those skills and not the replies gated on lacking them, because both are usable untrained. Whether the ungated reply leads onward is not established.

### Conversation speaker

- Returns the creature under direct control now, with or without a conversation. (Provisional.) `GameTraits`: `pc_speaker_is_the_leader`.

- A companion that starts a conversation with a creature, or clicks a placeable, is the speaker. Ending a conversation changes nothing; switching control mid-conversation does. With no resolvable party creature the answer is the invalid object, and a conversation whose counterpart is the invalid object does not begin, with no stand-in.

### Stealth

Status: Provisional (behaviour description).

**Entering.** Needs ranks in Stealth and a worn stealth unit, with or without properties of its own; other belts do not count. Any tier of the camouflage power family, or the personal cloaking shield feat, replaces both: its holder enters without ranks and without a unit. The game's descriptions of the powers and the feat also say no unit is needed (`content structure`).

**Camouflage bonus.** The Improved and Master tiers add 4 and 8 to the Stealth skill, figures the powers' descriptions give (`content structure`). Only the highest tier counts. The character sheet shows the bonus out of stealth, without a stealth unit and with one worn (Confirmed, `original play`). That it counts at all times, in checks too, is Provisional (`behaviour description`). A holder of any tier with no rank in Stealth is said to count one rank (Provisional, behaviour description).

Same as KotOR I: the observer evaluates the target per sense; ranges come from the same table rows (leader, follower, a non-leader in combat, the creature's own pair), and the scan radius is the larger of the two; active observers check party targets every 0.3 to 0.7 s, inactive creatures every 4 s or more, cached rolls refresh after 20 s or more; the effective detect state, Awareness term and roll sizes; the hearing terms, the combat penalty of -10, the size map, the distance term, the eye heights and the threshold of 1; the area's stealth experience pool with its maximum, current value, loss and enabled flag (the current value never exceeds the maximum; an award gives the pending amount to the main character, empties it and disables the gate; a new sighting arms the 6 s countdown).

Sight differs from KotOR I in three ways:

1. A non-party observer evaluating a party target takes -10 when the target lies in its rear blind-spot arc, which is centred straight behind and as wide as the observer's own blind-spot angle.
2. The posture terms (-5 for a stationary target, +5 for a stationary observer) apply to sight as well as hearing.
3. An observer that runs rather than walks takes a further -5.

The belts are built as in KotOR I, on the same base item. Not checked: whether KotOR I's -5 cone term also applies, Solo Mode and its retention across a module change, the walking speed, and whether a detection reaches allies.

### Traps and mines

Status: Provisional (behaviour description), except mines on locks below.

- **Families.** Mines come in five tiers and five families; the added family is sonic. Each tier has its own placement, detection and disarm figures in the traps table.
- **Detection threshold.** A floor mine's stored detection threshold is lowered by 5 on the easy setting and raised by 5 on the difficult setting, and never goes below 1.
- **Detection, disarm, recover.** The same as KotOR I: the two search tiers (3 s, 3 m, 1 to 10; 0.1 s, 20 m, 11 to 20), the reputation and faction gates, the party-wide reveal, no line or geometry test, the 4.5 s hold, an out-of-combat 20 or an in-combat die, adverse activation below the threshold less 10, and recovery needing the threshold plus 10 (at least 1) with its adverse branch below that figure less 5. Disabling a floor mine succeeds only for a threshold under 66.
- **Reach, and who sets a mine off.** As in KotOR I, with two exceptions. No mine fires under a creature that has the Mine Immunity feat, and none fires under any member of the party while its leader has Point Guard. (Provisional, `behaviour description`, medium confidence; that the feats exist and who has them is `content structure`.)
- **Blast.** Neutral creatures are spared. The mine scripts widen the blast with the placer's Demolitions skill (more steeply for gas) and add the skill to fragmentation and sonic damage and one and a half times the skill to plasma damage. A sonic mine also lowers Dexterity for 30 s on a failed save; its damage does not carry from one victim to the next, as that of fragmentation and plasma does.
- Set range and set hold were not checked.

### Locks

**Grade.** A door or container carries a grade, a signed modifier, a template difficulty and a stored spawn level (templates do not supply it). The easy, normal and hard setting adds -5, 0, +5.

| Grade | Unlock difficulty |
| --- | --- |
| 0, 1, 2 | 21 + setting + modifier |
| 3 | 21 + setting + modifier + frozen spawn level + 7 |
| 4 | template difficulty + setting, minimum 0 |

**Confirmed** (original saves: compared the Security totals the original recorded against this formula). Grade 4 ignores modifier and spawn level.

- **Spawn level (Provisional, behaviour description).** Recorded from the main character's level the first time the object ticks with no value, kept in the save, never rewritten. It is not the attempter's level or the party maximum, so a companion alone meets the same difficulty as the leader. Only grade 3 uses it. When exactly it is sampled, and whether it can reflect allowed rather than taken level, is not established.
- **Security attempt (roll rule Provisional).** Effective Security + item bonus + base 20 (or d20 in combat) against the unlock difficulty; zero counts as 1.
- **Unlock predicate (Provisional).** True when the unlock difficulty is at most the creature's Security rank + 20, with no item bonus and no floor; it also needs the locked, key and rank conditions.
- **Queries.** The unlock-difficulty query returns the graded value; the lock-difficulty query returns the template number.
- **Computer Use (Provisional).** No native attempt path reads the grade.

**Mine on a lock** (`GameTraits`: `lock_blast`; totals **Confirmed** by original saves, other points Provisional):

1. The mine's set check uses its set difficulty plus the setting, minimum 1, base 20 outside combat.
2. On success, or on a severe failure (more than 10 under), the mine is consumed and attaches to an untrapped target. On an ordinary failure nothing attaches and the mine is kept. A severe failure detonates the mine as a trap with no blast attempt.
3. The blast comes 3 s after attachment and uses the placer's effective Demolitions: `20 + term + strength`. `term` is half the skill, truncated, for a door and a twentieth, truncated, for a container. `strength` is a per-mine bonus: zero for the minor tier and for non-damaging kinds, higher by tier for fragmentation, plasma and sonic. The 20 is the same in and out of combat.
4. Success needs the total to reach the unlock difficulty, with no zero floor.

| Outcome | Door | Container |
| --- | --- | --- |
| Success | unlock script runs, door opens 1 s later and runs its open script; not destroyed; message with total and difficulty | unlocks (unlock script runs), stays closed, no message, contents untouched |
| Failure | stays locked and shut, no scripts, failure message | stays locked, silent |
| Mine afterwards | spent | spent |

Neither step pays experience (a Security unlock or a mine disarm does). The not-blastable flag changes nothing in blasting, Security, the predicate or bashing, and has no feedback of its own.

## Edge cases

- Bonuses from items or effects count in checks but never in the has-skill answer.
- A computed zero difficulty is read as 1 by the Security attempt and as 0 by the predicate, blast and query (KotOR II).
- An interrupted disarm, recover or set hold is not established (KotOR I).
- Trap search ignores walls; creature perception does not (KotOR I).
- A stealth pool can be taken once (KotOR I).

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Fixed 20 / d20 base for lock, set, disarm, recover | Provisional | Provisional (disarm, recover, lock; setting a floor mine not checked) | behaviour description; synthetic test (Cotoroid's skill-check tests) |
| Has-skill: untrained rule | Provisional | Provisional | behaviour description; content structure (the usable-untrained and all-classes columns) |
| Zero-rank Stealth through powers or feat, also for entering without a worn unit | Not checked | Provisional | behaviour description; content structure (their descriptions); synthetic test (Cotoroid's stealth tests) |
| Improved and Master camouflage add 4 and 8 to Stealth, the highest only | Not checked | Provisional | content structure (their descriptions); synthetic test (Cotoroid's stealth tests) |
| The character sheet shows that bonus out of stealth, with and without a stealth unit | Not checked | Confirmed | original play |
| That bonus counts at all times, in checks too | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's stealth tests) |
| A camouflage holder with no ranks counts one rank | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's stealth tests) |
| Speaker: main character vs. leader | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's dialogue tests) |
| Stealth scores, ranges, cadences | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's stealth tests) |
| A stealth device is known by its base item | Provisional | Provisional | content structure (the base items table and the stealth belts' templates); synthetic test (Cotoroid's stealth tests) |
| Stealth engages Solo Mode | Provisional | Not checked | behaviour description; synthetic test (Cotoroid's stealth tests) |
| Stealth XP pool pays once | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's skill tests) |
| Mine search rates and reach; party-wide share | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's trap tests) |
| Disarm and recover thresholds and holds | Provisional | Provisional (set hold not checked) | behaviour description; synthetic test (Cotoroid's trap tests) |
| Medical and repair kit tiers and formulas | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's kit tests) |
| Spike and part cost reads the leader's skill; small costs become 1, and -3 or lower is free | Not checked | Provisional | behaviour description |
| Sight adds a rear blind-spot term and the posture terms | Not applicable | Provisional | behaviour description |
| Reach for disabling and recovering a floor mine; nobody is spared for working on it | Provisional | Provisional | behaviour description; synthetic test `the_size_of_a_mine_does_not_change_where_one_stops_to_disarm_it` |
| Mine Immunity and Point Guard keep mines from firing | Not applicable | Provisional | behaviour description; synthetic test `the_mine_feats_of_kotor_two_keep_a_mine_from_firing` |
| Mine detection threshold shifts with the difficulty setting | Not checked | Provisional | behaviour description |
| Five mine tiers and a sonic family; blast scaled by the placer's skill | Not applicable | Provisional | behaviour description; content structure (the traps table) |
| Lock grade difficulty formula | Provisional | Confirmed | original saves; synthetic test (Cotoroid's lock tests) |
| Frozen spawn level | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's lock tests) |
| Blast totals, 3 s delay | Provisional | Confirmed | original saves; synthetic test (Cotoroid's lock-blast tests) |
| Door and container blast outcomes, no experience | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's lock-blast tests) |

## In Cotoroid

- Trap search needs line of sight to the trap, which the original does not: [specs/traps.md](../../../specs/traps.md).
- A walk the player orders goes round other found mines, which the original's is said not to do: [ADR-0056](../../adr/0056-party-tactics.md) amendment 4. The line of sight is not tested before work on a mine starts: [ADR-0030](../../adr/0030-player-actions.md) amendment 34.
- Laying a mine has its own bad-failure rule where the original's is not established: [specs/traps.md](../../../specs/traps.md).
- Treat Injury and Repair used as skills heal at the tier of the kit they spend (a kit whose power is none of the tier rows counts as tier 1): [specs/skills.md](../../../specs/skills.md), [ADR-0042](../../adr/0042-skills.md).
- "In combat" for the fixed-20 rule is Cotoroid's recent-combat state: [specs/skills.md](../../../specs/skills.md).
- Store prices keep a one-credit floor: [specs/stores.md](../../../specs/stores.md).
- Stealth modes and senses not modelled are listed in [specs/perception.md](../../../specs/perception.md) section 9.
- Cotoroid rule (both games): `SetMaxStealthXP` only lowers the current pool to the new maximum and `SetCurrentStealthXP` stops at the maximum. See [specs/perception.md](../../../specs/perception.md) section 9.6.
- KotOR II graded locks and lock blasting are the `GameTraits` fields `graded_locks` and `lock_blast`: [specs/games.md](../../../specs/games.md), [ADR-0030](../../adr/0030-player-actions.md). The offer to the player is a Cotoroid choice.

## Open questions

- (KotOR I) What starts and ends the combat state used by the fixed-20 rule?
- (KotOR I) What are the full spike and part prices and the discount policy?
- (KotOR I) How does a player enter the active detect modes other than by standing still?
- (KotOR I) What happens to an interrupted set, disable or recover hold, and what are a floor mine's edge and vertical tolerance?
- (KotOR I) What does the speaker query return when no party creature resolves?
- (KotOR I) What are the stealth XP deduction rules in every area, and how long does a stealth device last?
- (KotOR II) Do the Demolitions bonus for setting a mine, the Persuade bands and store prices hold?
- (KotOR II) Do Solo Mode and walking speed match KotOR I?
- (KotOR II) Does a holder of a camouflage power with no ranks in Stealth count one rank in play? The character sheet of one such holder showed the bonus and the ability modifier alone.
- (KotOR I, KotOR II) Do the reach for disabling a mine and the two mine feats (KotOR II) hold in play?
- (KotOR II) Do floor mines use the same set range and set hold, and what base does the difficulty-shifted detection threshold start from?
- (KotOR II) Does the zero-rank Stealth exception hold in live play, and does the ungated reply lead onward?
- (KotOR II) What is the default grade of templates that omit it, and what happens when a mine goes onto an already trapped target?
- (KotOR II) How is the player offered a mine against a lock, and does the not-blastable flag gate the offer?
- (KotOR II) Where does the setting adjustment come from, and is it the game difficulty setting?
