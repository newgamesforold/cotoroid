<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Progression: experience, levels, prestige classes, recovery and influence

Area: rules and combat
Games: KotOR I partial (all Provisional), KotOR II partial (skill points without halving, class skills of every held class, the Wisdom-only Force maximum, War Veteran for the main character, the experience of companions made by script the bar on powers with level -1 for the base Jedi classes and the weapon master, the recovery a restoring effect adds, and vitality recovery in combat Confirmed; the rest of experience and level-up, prestige classes, the rest of natural recovery and influence Provisional)
Last reviewed: 2027-01-02

How a character grows. Experience comes from kills and scripted awards and is shared with the party; it turns into levels, vitality and Force pools, skill points, feats, powers and ability points. KotOR II adds prestige classes, timed natural recovery of vitality and Force, and companion influence that bends a companion's alignment. This page gives mechanisms, never tables: thresholds, payouts, class rows and power lists live in the game's data tables and are only described by how they are used. Related: [combat-rounds.md](combat-rounds.md), [effects.md](effects.md), [force-powers.md](force-powers.md), [../world-ai/party.md](../world-ai/party.md).

## Summary

- KotOR I: a character holds at most two classes and 20 levels; experience goes on growing past the last threshold and never falls.
- KotOR I: leveling is one level per step. Committing refills vitality but only adds the gain to Force.
- KotOR I: maximum vitality is computed, not stored: a stored base plus levels times the current Constitution modifier and feat bonus.
- KotOR I: kill experience is a cell of a table indexed by the player's level and the creature's rating. The player gets all of it, active companions in the area 80 percent.
- KotOR I: plot experience is looked up by plot id and scaled by a percentage.
- KotOR I: a joining companion is lifted to a share of the party's earnings and to its own level's threshold.
- KotOR II: the level cap is 50, skill points are not halved and carry a level-1 multiplier of 4, and the Mentor feat raises distributed experience.
- KotOR II: prestige classes arrive through dialogue and script; a multiclass call overwrites the second class slot and the engine checks no prerequisite.
- KotOR II: vitality and Force recover on a timer; a shared flag can stop the vitality half.
- KotOR II: influence is twelve stored numbers; in the engine only companion alignment drift reads them.

## KotOR I

All **Provisional** (behaviour description), each rule shown by Cotoroid's tests but not seen in play.

### Classes and limits

| Rule | Behaviour |
| --- | --- |
| Classes | at most two; a third is refused; adding a second has no experience penalty or alignment restriction; a record listing a third class keeps only two usable slots |
| Level cap | 20 total; experience continues above the last threshold |
| Step | one level per step; skill caps and prerequisites read the total level just reached; advances the active class or a just-added secondary class, with no class choice |
| Availability | when experience meets the threshold of the next level; stays pending until the player commits |
| Second Jedi class | inserted at class level 0; its first level grants every feat the feat table lists for that level, including automatic Force-user feats |

### Experience never decreases

Its lowest value is 0 and its range is unsigned 32-bit. A script or system call that tries to set a lower value is rejected and nothing changes.

### Kill experience

1. Player level: the highest row of the experience table whose threshold the player's experience meets (1 to 20).
2. Rating: the creature's challenge rating as a float, cut toward zero. Anything under 1 becomes 0, the first column.
3. Payout: the table cell at (player level - 1, rating + 1). A rating above 20 pays nothing; a player level above 20 uses the last row.
4. Multiply by the general experience factor (1.0).

Paid on the death of a creature that is hostile (reputation 10 or lower), outside the party and not flagged to give no experience. The source of the lethal blow does not matter: melee, ranged, companion, grenade, mine, poison, summoned droid. Fights that end by surrender or cutscene pay plot experience by script instead.

### Sharing

When a positive amount is distributed:

| Recipient | Share |
| --- | --- |
| Running party total | grows by the full amount |
| Main character | 100 percent |
| Each active companion (up to two) that is a live creature in the current area | `floor(amount * 0.80)` |
| Available companions not in the active party | nothing, and no share builds up while away |

With automatic level-up on, a companion that qualifies advances after receiving its share.

### Plot experience

A plot award has a plot id and a percentage. Base comes from the plot table by id; the award is `floor(base * percentage / 100)`, distributed as above if positive. An unknown id gives 0. Percentages over 100 scale without a clamp.

### A companion joins

Registration is refused for an invalid roster slot, a missing creature or an already registered slot. Otherwise:

| Step | Value |
| --- | --- |
| Target | `floor(running party total * 0.80)` |
| Template | the threshold of the companion's own total level |
| Debt field | template minus target if positive, else 0 |
| Result | the companion is raised to the larger of target and template; a benched companion returning gets the same treatment |

What the debt field later does is not established.

### Vitality

- Each class has a vitality die; a level always gives the full die. The die is added to a stored base.
- Outside creation, for every creature: `max = base + levels * (Constitution modifier + Toughness bonus)`. Toughness bonus per level: 2 with the master feat, else 1 with the basic feat, else 0. The improved feat adds damage resistance only.
- During creation only, the player sums per level the larger of 1 and (die + Constitution modifier), plus the Toughness bonus; the floor of 1 never applies later.
- Example (made up): four levels, die 8, modifier +2: `4 * (8 + 2) = 40`, or 44 with basic Toughness.
- The maximum follows Constitution retroactively: a permanent or temporary change of the modifier shifts it by `levels * change`.
- Non-player creatures use the template's base vitality plus `levels * (Constitution modifier + feat bonus)`. A native-endurance feat adds a further per-level amount and stacks with Toughness.
- Committing a level sets current vitality to the new maximum.

### Force points

- Droids have 0. Other creatures outside creation: stored base (each level adds the class Force die, zero for non-Force classes) plus Jedi levels times (Wisdom modifier + Charisma modifier), plus a flat amount for the Force-Sensitive feat (given at the first Jedi level), plus a flat amount for the dark-mastery condition. A creature with no Force-using class has 0; otherwise the result is at least its total levels.
- During creation each Jedi level adds the larger of 1 and (Force die + Wisdom modifier + Charisma modifier).
- Committing a level raises current Force by the gain in maximum; it is not refilled.

### Skill points

| Level | Points |
| --- | --- |
| 1 | 4 * max(1, floor(class base / 2) + Intelligence modifier) |
| 2 and up | max(1, floor((class base + Intelligence modifier) / 2)) |

Unspent points carry over. A rank costs 1 for a class skill and 2 for a cross-class skill. The rank cap is `level + 3` for a class skill and half that (floor) for others. A multiclass character's cap counts a skill as class skill if any held class does; the cost follows the class being advanced. Skills not usable untrained need one rank before checks use them ([skills.md](skills.md)).

### Feats

| List category | Offered in |
| --- | --- |
| 0 | regular picks |
| 1 | regular and bonus picks |
| 2 | bonus picks |
| 3 | granted automatically at the class level the table names |
| 4 | excluded for that class |

Unmet attribute, attack or level prerequisites grey a feat out. A feat whose predecessor is missing stays hidden. All pending picks for a level must be spent before it commits and cannot carry over. Prerequisites are tested against pre-level values, so a level's own purchases unlock a feat only next level (inferred, not observed).

### Ability points and automatic level-up

An ability point arrives when the new total level is a multiple of 4; it adds 1 to a chosen ability and cannot be left unspent. Automatic level-up for companions and other non-players puts it into the class's primary ability and picks feats, skills and powers from recommendation columns in priority order.

### New characters

Level 1, 0 experience, every feat listed for level 1, the class's starting picks, level 1 skill points. Point buy: a pool of 30, abilities start at 8 and cap at 18; steps cost 1 up to 14, 2 from 14 to 16, 3 above; lowering refunds that step's cost. Names: blank refused, filtered case-insensitively against forbidden substrings, first letter capitalised, 18 characters at most.

### Force power picks

- Only player-type powers can be picked; creature, item, droid and passive internal powers are excluded.
- Each tier has a minimum total level from the class level columns. A power with prerequisites needs every ancestor known. A power opposed to the character's alignment may be picked and costs extra to cast.
- Adding a Jedi class sets known powers to 0. The first Jedi level gives 2 picks across all three Jedi classes, later levels 1, except the diplomat-style class (two picks every fourth class level starting at 1).

## KotOR II

### Experience and level-up

Status: Provisional (behaviour description) unless marked. A KotOR II classes table lacks KotOR I's twenty effective-level columns (content structure).

Same as KotOR I: experience never decreases; a level is taken one step at a time; a class's vitality die is granted in full; committing a level restores current vitality to the new maximum and adds only the gain to current Force; the maximum follows Constitution retroactively; a rank costs 1 or 2 points; the rank caps are `level + 3` and half of it; feat list categories and prerequisite greying; kill and plot experience reach the main character in full and each active companion at 80 percent; plot awards scale by percentage without a clamp; a character holds two classes at most.

**Limits.** The level cap is 50 and the experience table runs to level 50; experience keeps growing past the last threshold. An ability point comes at every fourth total level, up to level 48. Adding a class to a record with two classes overwrites slot 1 (see prestige classes below).

**Vitality.**

- Outside creation, maximum vitality is the stored base plus levels times the Constitution modifier plus the feat bonus per level. If base plus levels times the modifier falls below the number of levels, that part is held at one point per level before the feats are added.
- A flat 25 hit points come from the War Veteran feat for the main character (Confirmed, original saves). A description also says the bonus is multiplied by levels outside creation and applies to companions; the saves do not agree for the main character, and nothing is established for companions.
- Wookiee Toughness has three tiers that exclude each other and stack with Toughness: +2, +3 or +4 vitality per level, by tier.

**Force points.** The maximum uses the Wisdom modifier alone, on every character level; Charisma adds nothing (Confirmed, original saves). A saved bonus amount, which can be negative, is added. A droid has 0. For other creatures the result is not below their total levels when they hold a Force-using class; the main character's is not below 0. Committing a level raises current Force by the gain in the maximum.

**Skill points.** KotOR II divides nothing by 2 and its class bases are half of KotOR I's:

| Level | Points |
| --- | --- |
| Total level 1 | 4 * max(1, class base + Intelligence modifier) |
| Total level 2 and up | max(1, class base + Intelligence modifier) |

The missing halving and the level-1 multiplier are Confirmed (original saves); that the multiplier tests the total level is Provisional.

The multiplier of 4 tests the total character level, so a class taken at total level 2 or later never gets it. A rank costs 1, and takes the class-skill cap, when the skill is a class skill of any held class or when a feat makes it a class skill; KotOR I's cost follows the class being advanced. Such a feat counts from the level after the one it is taken at. All 59 levels recorded in the original saves compared fit these rules exactly (Confirmed; of the seven feats of this kind, only the Repair one was seen).

**Ability points.** The automatic level-up puts the point into the class's primary ability. KotOR II changes two of the primary abilities from KotOR I's, and the prestige classes follow their base class's.

**Kill experience.** Worked out as in KotOR I, with the player's level read up to 50. The payout table is shorter: a player level above 31 uses its last row, and a rating above 32 uses its last column instead of paying nothing. A fractional challenge rating is cut to a whole number. A creature scaled by a balance row pays by the level it was met at (see [../world-ai/creature-ai.md](../world-ai/creature-ai.md)). Whenever the main character earns experience, the tracked player level is recomputed from the table.

**Mentor.** A party member who is active and holds the Mentor feat lifts the amount to distribute by 3, 5 or 7 percent, depending on the holder's total level (1 to 6, 7 to 12, 13 and up). Only the first active holder counts; a second holder adds nothing. The bonus is rounded up to the next whole point, added before the individual shares, and the running party total grows by the amount before the bonus. Inactive companions give no bonus. A gain measured in an original save agrees with the rounding up.

**Joining.** A first registration raises the companion towards the larger of its own level's threshold and 80 percent of the running party total. A registered companion that rejoins the party is compared with 80 percent of the running total and raised if it is below. A companion made from the party table by a script has at least 80 percent of the main character's experience, with its levels still pending, and its own level sets no floor (Confirmed, original saves).

**Level-up prompt.** The first time a character the player made becomes eligible outside the level-up screen, the level-up conversation script starts. It does so only once.

**Companion feats.** Some companions get extra feats at fixed total levels during automatic level-up, and some class-table grants are suppressed for them. The unarmed-specialist feats read the total of Force-using levels.

**Multiclass penalty.** The experience routine for a creature with two classes cuts the award by 20 percent (rounded) for each class that is not favoured and trails the highest class by more than 1 level. Whether any playable character meets it is not known (low confidence).

**Vitality recovery, Force and influence** are below.

### Prestige classes (Provisional, behaviour description)

**Granting.** Six prestige classes follow the base classes in the class table; each is a player class, Force-using, and has no alignment restriction in its table row. The multiclass call checks no alignment, hit dice, influence or plot flag. Eligibility is in the promotion dialogue: a total-level minimum, a tracked alignment variable at either extreme, and a plot flag that makes the offer one-time. The dialogue's choice maps to a class id.

**The call.**

| Class slots held | Effect |
| --- | --- |
| fewer than two | new class goes into slot 1 |
| two | slot 1 is overwritten with the new class at class level 0; slot 0 stays |

The experience grant is `exptable[hit dice] - current experience`. For the player it goes through party distribution, which levels up ready members; for other creatures it uses the multiclass penalty rules and triggers level-up when the creature is the controllable leader. `GameTraits`: `multiclass_overwrites_second_slot`, `multiclass_xp_from_hit_dice`.

KotOR I refuses a third class and grants the gap up to the first threshold above current experience (Provisional); that grant is not an experience penalty. A second description gives the same gap-to-next-threshold grant for both games; it differs from the rule above only when the character already holds experience past the next threshold.

**Class columns used:** Force die, power-gain table (picks per level), known-powers table, feat-gain table (regular and bonus counts per level, 1 to 50), armour-class bonus, player-class marker, Force-using marker.

**Force powers.**
- Picks per level come from the power-gain table: four prestige classes get 1 per level; the two top ones get 2 at level 1 and every fourth level, else 1.
- A manual pick needs an allowed user type, a usable entry in the minimum-level column of the most recently added class, all prerequisites known, and total hit dice at least that minimum. The comparison is with total hit dice, not prestige class level.
- A minimum level of -1 means that the class can never pick the power, whatever its level (Confirmed for the base Jedi classes and the weapon master, Provisional for the other prestige classes). About a third of the powers have it for every base Jedi class. These include the milestone powers of the prestige classes and powers that no class picks. A few are open to prestige classes, whose columns then hold a real level. KotOR I's table has no -1.
- Alignment never blocks a manual pick. It orders automatic and recommended picks: at or below 40 dark first, at or above 41 light first, neutral as fallback either way.

**Level-up in a Force-using class.** In order: skill points; regular and bonus feat picks; every held class grants its milestone powers and forms outright; then selectable or recommended power picks.

| Piece | Behaviour |
| --- | --- |
| Milestone powers | four prestige classes each have a power family granted tier by tier at fixed class levels; the fifth has none hardcoded. Base Jedi classes auto-grant a few forms at total Force-user levels 11 to 14 (pairing provisional). `GameTraits`: `class_power_grants` |
| Feats | counts from the feat-gain table, entries from the feat table's list and granted columns; prestige classes auto-grant growing sneak-attack, damage and resistance feats at fixed levels |
| Unarmed feats | level requirement compared with the sum of levels across all Force-using classes |

**Aura tier.** A player with the light or dark prestige aura feat, at alignment 60 or more (light) or 40 or less (dark), multiplies companion drift by `1.0 + 0.2 * tier`: tier 1 for class levels 1 to 6, 2 for 7 to 10, 3 for 11 to 14, 4 for 15 to 18, 5 from 19.

### Natural recovery (Provisional, behaviour description)

| Resource | Rule |
| --- | --- |
| Vitality | amount scaled by elapsed seconds over a per-point time constant from the regeneration table; fractions accumulate; whole part applied up to the maximum. Base is 1 out of combat and 0 in combat, plus 0.3 times the sheet Constitution modifier. So a fight does not stop recovery: with a modifier of +2 a character regained 6 points in a minute of combat (Confirmed, `original play`). A negative modifier lowers the intermediate amount; the final result then is not established. Treat Injury ranks add nothing. The Regenerate Vitality Points feat adds 0.5 to the base |
| Regeneration effect | an effect restoring 1 vitality point every 6 s paid that point every 6 s, in combat too, and out of combat added it to the base rate (about 2.6 points every 6 s instead of 1.6); it did not double the rate (`original play`). A worn item with the property does the same. Force points: see [force-powers.md](force-powers.md) |
| Disable flag | a nonzero shared value stops the vitality update; saved in the party table (absent means 0); does not stop Force |
| Force | gain = seconds times maximum times a multiplier, over a time constant, both from the regeneration table; the multiplier has one base out of combat and a lower one in combat, which a form, feat or effect can change; the table also has a weight for the Wisdom modifier, which the shipped table sets to zero, so Wisdom changes nothing; a worn item that restores Force adds its own points, and the Regenerate Force Points feat is said to raise the multiplier (see [force-powers.md](force-powers.md)); whether other effects add to it is Unknown; fractions accumulate; capped at maximum, assuming no bonus maximum |
| Room rating | scales the multiplier: at alignment 60 or more by `1 + rating/100`, at 40 or less by `1 - rating/100`, between unchanged |

**Who recovers.** A creature with positive vitality and no temporary vitality is admitted if it is the main character or an active companion, even when another member is selected. Area creatures and companions dismissed by ordinary selection are not. Not established: control switches by script, special roles, unusual combat states, gear contributions, Force-point effect contributions, odd table values, whether the Constitution term stacks with other modifiers, and the first update after a load.

### Companion influence (Provisional, behaviour description)

Engine rules cover storage, notices and alignment drift. Dialogue, Force-power and prestige conditions that depend on influence are content scripts; the engine's one other read is an availability test on restricted equipment (slot not -1).

**Storage.** Twelve signed slots, indexes 0 to 11, all -1 (never set) in a new game.

| Call | Behaviour |
| --- | --- |
| Get | index out of range or no party state: 0. Else the stored value (-1, or 0 to 100), no availability check |
| Set | out-of-range index ignored; value clamped to 0 to 100; stored; no availability check |
| Modify | out-of-range index ignored; a -1 slot first becomes 50; modifier added; clamped to 0 to 100 |

**Notice.** A change queues "influence gained" (set to a higher value, or modify by 1 or more) or "influence lost" (set to a lower value, or modify by less than 1), unless a suppression counter is above 0, which then drops by 1 instead. A modify of 0 that only starts a slot at 50 queues nothing.

**Drift.** Each companion creature has a base alignment and an active alignment derived from it. Tags in a content-defined exempt set skip drift and hold the active alignment at the base. For others:

1. A stored -1 is first filled from the starting-influence column of the influence table row for the companion's tag.
2. `effective = clamp(influence + 3 * player Charisma modifier, 0, 100)`. The player means the first active member flagged as player, else the main character.
3. `multiplier = 1.0 + 0.2 * tier` (aura tier above; tier 0 without matching feat, class and alignment).
4. `drift = ((player_alignment - 50) / 50) * (((effective - 50) * multiplier) / 50)` with the tracked player alignment variable.
5. If `drift >= 0`: `target = base + (100 - base) * drift`; otherwise `target = base * (1 + drift)`.
6. Truncate toward zero, clamp to 0 to 100, set as active alignment.

Drift is recomputed on:
- Set or Modify, when the companion is in the loaded area;
- a change of the companion's base alignment;
- a player alignment shift, unless the call says not to modify non-players (that also skips the tracked variable and the light and dark totals; the player's own alignment moves either way);
- the player gaining a level;
- a companion joining or spawning in the party.

**Save.** The twelve values are a list of signed 32-bit integers in the party table; omitted entries read -1.

`GameTraits`: `influence_alignment_drift`, `influence_drift_exempt_tags`. KotOR I: not checked.

## Edge cases

- (KotOR I) Over-range rating pays 0; over-range player level uses the last row. (KotOR II) Both use the last entry.
- A companion away from the party gets no kill or plot share and is caught up when it joins.
- KotOR I refuses a third class; KotOR II overwrites slot 1 and sets it to class level 0. What becomes of the displaced class's levels is not established.
- A dismissed companion gets no natural recovery (KotOR II).
- Influence can be set and read for a companion who is not in the party or not available (KotOR II).

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Max vitality from base, levels, Constitution, Toughness | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's level-up vitality tests) |
| Level commit restores vitality, adds Force gain | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's level-up vitality tests) |
| Force maximum and floor | Provisional | Provisional (Wisdom alone: Confirmed) | behaviour description; original saves (KotOR II: the formula compared with saved maximums); synthetic test (Cotoroid's Force-floor tests) |
| Kill experience cell and rating truncation | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's kill-experience tests) |
| Companion share 80 percent, none when away | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's experience tests) |
| Plot award scaling | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's dialogue and experience tests) |
| Experience cannot be lowered | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's experience tests) |
| Two classes at most | Provisional | Provisional | behaviour description; synthetic test (Cotoroid's build tests) |
| Level cap 50; ability point every fourth level to 48 | Not applicable | Provisional | behaviour description |
| War Veteran gives a flat 25 hit points to the main character | Not applicable | Confirmed | original saves |
| Wookiee Toughness tiers add 2, 3 or 4 per level | Not applicable | Provisional | behaviour description |
| Skill points: no halving, level-1 multiplier tests total level | Not applicable | Confirmed for the missing halving and the level-1 multiplier; the total-level test is Provisional | original saves (points spent at each recorded level against both formulas); behaviour description |
| Skill cost: class skills of every held class, and of class-skill feats held before the level | Not applicable | Confirmed for the classes and the Repair feat; Provisional for the other six feats | original saves (points spent at each recorded level); synthetic test `levelup::kotor_two_reads_every_class_and_the_class_skill_feats_for_the_cost` |
| Mentor bonus 3, 5, 7 percent, rounded up, first active holder only | Not applicable | Provisional (one measured gain agrees with the rounding) | behaviour description; original saves |
| A companion made from the table has at least 80 percent of the main character's experience | Not applicable | Confirmed | original saves |
| Level-up conversation starts once for a player-made character | Not applicable | Provisional | behaviour description |
| Experience penalty of 20 percent per lagging class | Not applicable | Provisional (low) | behaviour description |
| Prestige call overwrites slot 1, grants threshold | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's prestige tests) |
| No engine prestige eligibility check | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's prestige tests) |
| A minimum level of -1 keeps a power from the class's picks | Not applicable (no such entry) | Confirmed for the base Jedi classes and the weapon master; Provisional for the other prestige classes | content structure; original saves (the known powers of Jedi characters against the columns of their classes); behaviour description; synthetic test `a_negative_level_keeps_a_power_from_the_class_at_every_level` |
| Milestone powers at class levels | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's prestige tests) |
| In combat the Constitution modifier alone restores vitality | Not checked | Confirmed | original play |
| Vitality recovery; Treat Injury adds nothing | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's survival tests) |
| A vitality regeneration effect or item pays its own amount every 6 s, in combat too, on top of the base rate | Not checked | Confirmed | original play |
| Room rating scales Force recovery | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's survival tests) |
| Disable flag stops vitality only | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's survival tests) |
| Influence set, modify, clamp | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's influence tests) |
| Influence drift and Charisma term | Not checked | Provisional | behaviour description; synthetic test (Cotoroid's influence tests) |

## In Cotoroid

- Prestige rules are `GameTraits` data rather than per-class code; three values were chosen where nothing is established (form-to-level pairing, the Charisma term of the Force gain, one table column name): [specs/creature.md](../../../specs/creature.md) section 11, [specs/games.md](../../../specs/games.md).
- (KotOR II) The Mentor bonus is rounded up, as the original is described. Departure: Cotoroid takes the best holder in the active party, not the first: [ADR-0026](../../adr/0026-effects-and-derived-values.md) amendment 55.
- The influence suppression counter and audio cue are not modelled: [specs/party.md](../../../specs/party.md) section 17.
- Natural recovery uses a fixed table step with a carried fraction: [specs/powers.md](../../../specs/powers.md) section 11.

## Open questions

- (KotOR I) What does a companion's stored experience debt do to later gains?
- (KotOR I) Do feat prerequisites really use pre-level values?
- (KotOR I) Do vitality and Force recover naturally, and at what rate?
- (KotOR I) Does influence exist in any form?
- (KotOR II) Does War Veteran give a flat bonus to a companion, or one that grows with levels?
- (KotOR II) Does any playable character meet the multiclass experience penalty, and does the main character pay it after a promotion?
- (KotOR II) Does the level-1 skill-point multiplier test the total level, and do the primary abilities and the companion-specific feats hold in live play?
- (KotOR II) Which of four forms goes with which of total levels 11 to 14, and how does Charisma enter the Force-point gain?
- (KotOR II) Are promotion, overwrite, auto-grants, alignment ordering and aura tiers right in live play?
- (KotOR II) What happens to the displaced class's levels when slot 1 is overwritten?
- (KotOR II) What is the final vitality result for a negative recovery amount, and does Constitution stack with other recovery modifiers?
- (KotOR II) Who recovers during scripted control switches, special creature roles and combat states, and on the first update after a load?
- (KotOR II) Which callers raise the notice suppression counter, and what is the audio cue?
- (KotOR II) Are influence, drift and the aura multiplier right in live play?
