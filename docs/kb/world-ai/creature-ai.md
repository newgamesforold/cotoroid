<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Creature AI: talents, the combat loop and balance

Area: world and AI
Games: KotOR I partial (talent queries and the combat loop Provisional, per-style behaviour Unknown), KotOR II partial (talent queries, items as talents, style storage and balance Provisional; the combat loop and per-style behaviour not checked)
Last reviewed: 2026-12-21

In KotOR I the engine does not decide what a creature does. It keeps state, raises events, answers questions and carries out the actions that scripts request. The choices (whom to attack, which power to use) are content. This page describes what the engine contributes: picking a "talent" for a script, carrying out a chosen talent, deciding when a creature is in combat and when it may choose again, and the multipliers that make an enemy stronger before its scripts act. KotOR II is checked for talents, items as talents, style storage and balance; the combat loop is not checked. Related pages: [factions-and-perception.md](factions-and-perception.md), [party.md](party.md), [../rules-combat/combat-rounds.md](../rules-combat/combat-rounds.md), [../rules-combat/difficulty.md](../rules-combat/difficulty.md), [../rules-combat/item-use.md](../rules-combat/item-use.md), [../scripts-dialogue/events.md](../scripts-dialogue/events.md).

## Summary

- (KotOR I) Creature event hooks run content scripts. Those scripts call engine routines for talents, styles, perception and shouts. The order of their choices is content.
- (KotOR I) A talent is a (type, id) pair: power, feat or skill. The engine offers a random or a "best" talent for a category request. Skills are never offered.
- (KotOR I) A category is four hexadecimal digits compared position by position, with `F` as a wildcard. It is not a bit mask.
- (KotOR I) A query tries powers or feats first by an even coin and falls back to the other. Within powers, the first source with a candidate supplies the pool. Sources are never merged.
- (KotOR I) "Best" is a rule on a challenge column or on list order, not a judgement of the situation.
- (KotOR I) Using a feat talent on an enemy is an attack with that feat as its attack mode. Using a power talent is a cast, or an item activation.
- (KotOR I) A creature stays in combat for a fixed time after its last combat activity. A target's death clears every reference to it at once.
- (KotOR I) The end-of-round event is withheld in several cases, including from the party leader.
- (KotOR II) A creature whose template names a balance set, or has no such field, is scaled by the player's level when it was first met. (Which creatures: Confirmed; the rest Provisional.) Party members are never scaled. Difficulty scales only damage the party takes.
- (KotOR II) Talent queries work as in KotOR I, with nine Jedi-type classes, 20 worn-item slots and a Force-point cost reduction effect; both AI styles are saved.

## KotOR I

### Role of the default scripts

Spawn, perception, attacked, damaged, end-of-round, heartbeat, heard-a-pattern, death and user-defined events each have a script slot on a creature. In the stock content the combat slots lead into one shared family of default scripts. Those scripts are game content and are not described here. All that matters for the engine is that they call the routines below, and that which routine they call, in which order, and for whom, is decided by them. The engine never ranks one preparation over another. (Provisional.)

### Talents and categories

| Part | Rule |
| --- | --- |
| Talent | A type (power, feat, skill) and an id. A power id is a row of the powers table, a feat id a row of the feats table. A negative type is the invalid talent. |
| Category | The 16-bit `category` column of those tables. A blank cell is `0x0000`. |
| Match | Compare request and talent digit by digit. A position passes if the request has `F` or the digits are equal. All four positions must pass. |
| Failure | A query that finds nothing returns the invalid talent, and nothing else signals failure. |

Made-up examples (example): request `0xA3FF` accepts `0x1303`, `0x2307` and `0x4309`, rejects `0x1403`. Request `0xFFFF` accepts everything including blank categories. Request `0x0000` accepts only blank ones. (Provisional.)

A creature with no area gets no category filtering. A party member at zero hit points or below offers no talents.

### Candidates and gating

| Source | Candidate when | Notes |
| --- | --- | --- |
| Feat | known, uses left, category passes, creature can act, not the excluded feat | Unlimited feats always have uses. |
| Jedi-class power list | category passes, not the excluded power, creature can pay the adjusted Force point cost | Cost is checked against ordinary plus temporary points. |
| Special ability | category passes, not the excluded power, `exclusion` column is zero, creature has a class that is not a Jedi class | Skips the Force point gate. |
| Worn item power | as special ability | Whether the `exclusion` column applies is Unknown. |
| Carried item power | category passes | No exclusion test, no class test. |

- The `exclusion` column marks powers the stock AI should not choose on its own. No feat has a nonzero value.
- A creature with only Jedi classes owns no special abilities and no worn-item abilities, even with the item worn. One non-Jedi class of any level lifts this. Carried-item talents are still offered and used. (Provisional; checked for two class pairings only.)
- An item property gives a talent only when it is usable and, if it is gated, the item's upgrade mask has the gate's bit. Carried items count only when their base type has no equipment slots; a wearable in the pack gives none. For party members the carried pool is the shared pack. (Provisional.)

### Choosing among candidates

Steps of one query:

1. Flip an even coin: powers first or feats first.
2. Look at the chosen family. For powers, take the first source in this order that has a candidate: special abilities, Jedi-class lists, items.
3. If the family gave nothing, try the other one. If neither gives anything, return the invalid talent.
4. A power listed both as a special ability and in a Jedi class list counts as a special ability (no class cost gate, special-ability cost). A request for the same power by row costs Force points and is refused at zero.

| Query | Choice inside the supplying source |
| --- | --- |
| Random | uniform among candidates |
| Best, special abilities | highest maximum-challenge value, ties uniform |
| Best, Jedi-class list | the final eligible entry of the list, which need not be the top tier |
| Best, items | probably as special abilities; unequal values Unknown |

The best query's ceiling acts as an on-off switch: -1 gives random behaviour, and the other values tried gave identical behaviour. The stock content passes a fixed ceiling. An exclusion of type feat with id -1 changes nothing; a specific feat id removes that feat. The inclusion argument is not expected to change anything. (Provisional.)

### Using a talent

A use request names a talent and a target. It returns nothing. It does nothing if the creature has no area or the target is unresolved.

| Talent type | Result |
| --- | --- |
| Power | a worn or carried item with that power is activated; with none, an ordinary cast is requested |
| Feat | a combat-round request with the feat as attack mode |
| Skill | a skill use |
| Invalid or other | nothing, quietly |

- The feat path ignores the feat's category, its self-target flag and its hostile flag.
- A non-attack feat used on the user or a friend gives one feedback message and no lasting state. Used on a hostile it becomes an ordinary attack. (Provisional.)
- Jedi Defense feats are passive inputs to deflection and are not switched on by a use request. Some feat rows have no engine use beyond being returned by a query. (Provisional.)
- Item activation: the queued cast remembers its item; if the item is gone when the cast begins, the cast stops; if it merely moved, the cast goes ahead. A carried stack loses one unit. With two stacks of one power, a request by power id takes the one added most recently; best may pick either. The order of searching worn and carried items is Unknown. With no matching item the request is an ordinary cast. (Provisional.)

### AI style values

A creature has a 16-bit **NPC AI style** that scripts set and read; a non-creature reads 0. The party has one separate integer. The engine does not interpret either. Whether they survive a save is expected but not established. (Provisional for storage; per-style behaviour Unknown.)

### Spell id on effects

| Question | Rule |
| --- | --- |
| What is stored | Each effect keeps the id of the power that made it, else -1. |
| When it is set | At creation, and only during a power cast or spell event run by the creator. |
| Other sources | Dialogue, trigger, heartbeat and engine-made effects keep -1. |
| Query | The "has this spell's effect" query is true when a current effect holds the id. -1 never matches. |
| Stale value | A separate "last spell" value is set at cast start, can linger, and is expected to be -1 for a companion arriving after a module change. |
| Items | An item activation supplies the id its property names. Stim effects of one family do not stack; another family can add one. |

(Provisional.)

### The combat loop

| Moment | What happens |
| --- | --- |
| Entering combat | The creature is in combat and its 8-second window starts. |
| Window | It runs down with world time and stops while the game is paused. Whether a conversation stops world time is described both ways (Provisional: it goes on; see [modules-and-areas.md](modules-and-areas.md) and [conversations.md](../scripts-dialogue/conversations.md)). Expiry or a cancel-combat call ends combat. |
| A creature dies | Everyone in the area whose attack, attempted-attack, attempted-spell or secondary target was the dead creature leaves combat, loses those targets, cancels its round with no end-of-round event, and loses queued attacks on the dead one. Other queued actions stay. |
| Target query | The stored target. Cleared by target death, combat exit, or a normal round end that finds it invalid or dead. A living target that leaves sight stays. |
| End of round | The event fires only when a round ends normally and none of the suppressors below holds. |
| Physical attack | Party members within 30 units of either fighter (their sight distance when not in combat) and hostile in reputation (value 10 or lower) enter combat and get combat audio. No target, queue entry or script is given. The attacked creature, if alive and not an unconscious party member, gets its physically-attacked event. |

Suppressors of the end-of-round event: the round was cancelled; the front action is a movement entry; a round-suppression flag is set; the creature is the current party leader (decided when the round ends); the creature is dead; the creature is a party member at zero hit points or below. Result: a creature that kills its last target gets no fresh choice from this event. (Provisional.)

Perception:

| Situation | Distances used |
| --- | --- |
| Out of combat, leader | its own long-sight, short-hearing pair |
| Out of combat, other | the creature's own configured pair |
| In combat, not leader | one combat pair from `ranges.2da` for both senses |

Hearing needs 3D distance within range with 1.5 added to both heights. Sight needs line of sight past the walkmesh and doors (1.5 added to both heights) and 3D distance within range (1.0 added to both heights). Eye offsets do not depend on size. Seen, heard and vanished events are raised only when a bit flips, on a perception tick. Entering combat does not re-announce what was already seen; leaving it makes creatures between the two ranges vanish on the next tick. A short music cooldown never keeps "seen" set. (Provisional.)

## KotOR II

| Part | Status |
| --- | --- |
| Categories, candidates, random and best, use routing | Provisional, below |
| Items as talents | Provisional, below |
| Default scripts' role | Not checked |
| Combat loop | Not checked |
| AI style values | Storage Provisional, per-style behaviour not checked |
| Balance sets, difficulty, mastery | Provisional, further below. KotOR I: not checked. |

### Talents (Provisional, behaviour description)

Same as KotOR I:

- The category match is digit by digit with `F` as a wildcard.
- A query tries powers or feats first by an even coin and falls back to the other; within powers, the first source with a candidate supplies the pool: special abilities, then Jedi-type class lists, then item powers. Sources are never merged.
- Best chooses the last eligible entry of a Jedi-type class list, and for special abilities, items and feats the highest maximum-challenge value, ties uniform.
- The `exclusion` column rejects special abilities and worn-item powers, not carried-item powers or class lists.
- Use routing follows the talent type: a power is an item activation when an item holds it, else an ordinary cast; a feat is a combat-round request; a skill is a skill use.
- An effect stores the id of the power its creator was running when it was made, else -1; the has-spell-effect query never matches -1; the "last spell" value is separate.

Differences:

- **Jedi-type classes.** Nine classes count: the three base Jedi classes and the six prestige classes. A creature whose classes are all in the set owns no special abilities and no worn-item abilities; one class outside it lifts the limit.
- **Force-point cost reduction.** While such an effect is active, eligibility and ownership of a Jedi-type class power use the cost cut to 50, 40 or 30 percent (by the effect's level 0, 1 or 2), and the creature's current Force points less that cost must exceed 1.
- **Style normalisation.** When a creature's NPC AI style is set through the style selection, a value other than 9, 11, 12 or 13 becomes 9. What calls the selection in play is not known.

### Items as talents (Provisional, behaviour description)

- Worn-item powers are read across 20 equipment slots, not the 18 of KotOR I.
- With no item bound, a use request looks at worn items first, then at carried items whose base type has no equipment slot.
- A carried item's cast-spell property counts when it is marked usable or the item still has uses left, and the upgrade-mask gate holds. (Worn items: not checked for this.)

### AI style storage (Provisional, behaviour description)

The per-creature NPC AI style and the party's AI style are both saved and reloaded.

### Balanced creatures

A creature whose template names a row of the balance table is a **balanced creature**. So is one whose template lacks the field, which counts as set 3 ([difficulty.md](../rules-combat/difficulty.md#the-balance-table)); a template that names set 0 is not balanced. (Which creatures are balanced: Confirmed, `original saves`.) The formulas below are Provisional, with no live check; hit points, defence and saves also scale by the row but no formula is given here.

Fields of the row used: attack multiplier, damage multiplier, level multiplier, kill-experience adjustment (and save and hit point terms). `L` is the sampled level.

| Quantity | Rule |
| --- | --- |
| Attack | `trunc(attack mult x L)` added once to the base attack bonus of every roll, before hand, weapon and form terms |
| Weapon dice | each rolled dice subtotal times `1 + trunc(damage mult x (L - 1))`; dice count unchanged |
| Not scaled | sneak attack, item bonus dice, effect damage, grenades, powers |
| Scaled | natural and unarmed attacks; each re-rolled critical strike |
| Total level | `max(1, template total - 1 + trunc(level mult x L))` |
| Not balanced | per-class level and caster level queries |
| Uses balanced level | a creature's power save difficulty, feat level prerequisites |
| Kill experience | experience-table row at `L` plus the row's adjustment, at least 0; the template's challenge rating plays no part |

Sampling and party rules:

- The table loads once. A balanced creature stores the player's level the first time it activates with a zero stored value, and keeps it in saves. Entering the area again does not resample it.
- A party member is not scaled and shows its template values. Leaving the party scales it again at its original `L`.
- Every product is cut toward zero. A zero stored level falls back to the player's level for the balanced level and to 1 for the other additions.

A per-difficulty percentage on two-hand damage totals is read from a table whose selected column is the normal one at all times, so it does not follow the player's setting (inferred: it changes nothing in ordinary play).

### Difficulty

Multiplier field: Easy = 0.5; Normal = 1.0; Difficult = 1.5. Damage a party member takes is processed in this order:

1. Weapon plus effect damage of the hit is summed, with the balance factor already in the dice.
2. Resistance steps reduce the sum.
3. The multiplier is applied once, truncated.
4. Shield absorption.
5. The player's minimum-health rule.

Enemies' damage taken and balance sampling are not affected. A script query returns the multiplier. (Provisional.)

### Sleep-like limits

Powers with a level limit in their data are not gated by level when cast: the effect applies subject to a save and immunity. No path that compares the limit to any level was found. (Provisional.)

### Mastery

A creature at alignment exactly 100 or 0 with Jedi-family classes holds a light or dark mastery effect with bonuses per class family. Companions reach the endpoints by drift and hold mastery too; nothing limits it to the player. Leaving the endpoint removes the effect and its sub-effects; current-point increases already written are kept. Bonuses are not part of stored maximum hit points or stored base Force points. Amounts: [../rules-combat/progression.md](../rules-combat/progression.md). (Provisional.)

## Edge cases

- No eligible talent returns the invalid talent; using it does nothing.
- A skill can be handed to a use request but never comes out of a query.
- A talent can fail at use: cost changed, item gone, target friendly.
- A creature in no area is asked with no category filtering.
- A death clears every attacker's state in one step, spell attempters included; unrelated queued attacks survive.
- Changing the leader mid-fight changes at once who is silenced from the end-of-round event.
- A wearable in the pack is never a talent.
- A feat used on oneself gives feedback only, no stance.
- A balanced creature that joins and leaves is rescaled at its original sampled level.
- Existing balanced creatures are not rescaled on area re-entry; newly activated ones sample the current level.

## Evidence

Every row is Provisional. Synthetic-test rows show that Cotoroid implements the rule, not that the original does.

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Category match digit by digit, `F` wildcard | Provisional | Provisional | behaviour description; synthetic test `has_talent_has_spell_and_category_read_the_creatures_lists_and_the_tables` |
| Skills never returned | Provisional | Not checked | behaviour description; synthetic test `a_skill_is_refused_and_a_power_is_cast` |
| Even coin, sources not pooled | Provisional | Provisional | behaviour description; synthetic test `a_random_talent_is_drawn_from_the_script_stream_and_replays` |
| No candidate gives the invalid talent | Provisional | Not checked | behaviour description; synthetic test `a_creature_without_talents_finds_none` |
| Feat on an enemy is an attack with that mode | Provisional | Not checked | behaviour description; synthetic test `a_hostile_that_perceives_the_player_attacks_with_its_best_attack_mode` |
| Hostile with no attack-mode feat attacks plainly | Provisional | Not checked | behaviour description; synthetic test `a_hostile_without_an_attack_mode_attacks_plainly` |
| AI style defaults to 0, stored per creature | Provisional | Not checked | behaviour description; synthetic test `the_ai_styles_default_to_zero_and_are_stored` |
| The `exclusion` column exists and is read for special abilities | Provisional | Provisional | content structure; behaviour description |
| Jedi-class gating and item talents | Provisional | Provisional (nine classes, 20 slots) | behaviour description |
| Best picks the last eligible class-list entry | Provisional | Provisional | behaviour description |
| Use routing by talent type | Provisional | Provisional | behaviour description |
| Worn items first, then carried items without slots | Not established | Provisional | behaviour description |
| Force-point cost reduction in eligibility | Not checked | Provisional | behaviour description |
| NPC and party AI styles are saved; a value outside 9, 11, 12, 13 becomes 9 on selection | Not established | Provisional | behaviour description |
| 8-second combat window, target-death clearing | Provisional | Provisional (see [party.md](party.md)) | behaviour description |
| End-of-round suppression list | Provisional | Not checked | behaviour description |
| In-combat perception override, eye offsets | Provisional | Not checked | behaviour description |
| Party propagation on a physical attack | Provisional | Not checked | behaviour description |
| Attack addition, dice factor, balanced level | Not checked | Provisional | behaviour description; synthetic test module `k2_balance` |
| Stored level fixed at first activation, kept in saves | Not checked | Provisional | original saves (the stored level compared across saves) |
| Party members are not scaled | Not checked | Provisional | behaviour description; synthetic test module `k2_balance` |
| Difficulty scales party damage only | Not checked | Provisional | behaviour description |
| Kill experience from the sampled level | Not checked | Provisional | original saves (experience gained per kill compared across saves) |
| Companions hold mastery | Not checked | Provisional | original saves (mastery effect on companions at an endpoint) |

## In Cotoroid

- The engine side of the AI: `specs/combat.md` section 11. Its best query is simpler (highest challenge value, first of equals).
- Companions can be run by an optional deterministic tactician: `docs/adr/0056-party-tactics.md`.
- KotOR II balance: `specs/creature.md` section 12 and `docs/adr/0026-effects-and-derived-values.md`. Hit point and save terms there were fitted to data, not given by a rule.
- Companion engagement: [party.md](party.md).
- Stim effects of one family do not stack, by the content's own scripts, which ask the has-effect query for the family; the engine adds no rule of its own. An item activation supplies its property's spell id so that query finds the effect. KotOR I checked; KotOR II not checked.

## Open questions

- (KotOR I) Why does best return the last entry of a Jedi class list: reverse tier order, or the rule itself?
- (KotOR II) Does the best query treat its ceiling as a flag, and does the exclusion argument change anything?
- (KotOR I) What does best do with unequal challenge values among item powers?
- (KotOR I) Does the exclusion column apply to worn item powers?
- (KotOR I) Is the best-query ceiling a flag for every value?
- (KotOR I) What happens when a use request targets a friendly creature other than the user?
- (KotOR I) Does a hostile feat attack carry a modifier from the feat?
- (KotOR I) In what order are worn and carried items searched for a power?
- (KotOR I) What does each companion AI style value do, and do styles survive a save?
- (KotOR I) Is the end-of-round suppression list complete?
- (KotOR I) Does KotOR I have balance sets or a difficulty damage multiplier?
- (KotOR II) What does a creature report as its AI style before any script sets it, and what does each style do?
- (KotOR II) Do the default scripts, the pause of the combat window and end-of-round suppression match KotOR I?
- (KotOR II) Does the encounter budget read the balance row or the template's challenge rating?
- (KotOR II) Is the sampled level resampled for a creature restored from a save?
- (KotOR II) Is the mastery effect's bonus recreated on every load route?
- (KotOR II) Does any path gate sleep-like effects by level?
- (KotOR II) Does the stored level keep pace with player experience before the player takes the level?
