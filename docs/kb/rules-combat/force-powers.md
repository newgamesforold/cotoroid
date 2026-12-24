<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Force powers: casting, cost, alignment, class change, forms and hints

Area: rules and combat
Games: KotOR I partial (Provisional), KotOR II partial (admission, payment, cost, menu, forms, pools, save difficulty, droid-power filtering, class change and forced heartbeat Provisional; passive party rules and the spell-table columns Provisional; timing details, spell failure, shields, pushes and feedback not checked)
Last reviewed: 2026-12-20

A Force power is a spell-table entry that a character knows and pays for in Force points. This page covers admission, payment and timing of a cast; how alignment changes the price; how a non-Jedi becomes a Jedi; KotOR II's Force and lightsaber forms; which targets the menu offers; and what feedback the player gets. Effect kinds are in [effects.md](effects.md), item-cast timing in [item-use.md](item-use.md), level-up and class tables in [progression.md](progression.md), the action queue in [action-queue.md](../scripts-dialogue/action-queue.md).

Terms used below: the **ordinary balance** is a creature's current Force points; the **temporary balance** is a second pool that counts toward cost and is spent first; the **maximum** caps the ordinary balance. A power's **polarity** (light, dark, neutral) is its `goodevil` column and is separate from the caster's alignment. An **unrestricted cast** is a script-ordered cast that skips knowledge, cost and timing checks. An **instant cast** is a script-ordered cast that skips approach and timing but must still be affordable when requested.

## Summary

- A power is a row of `spells.2da`. Cost, range, polarity, impact script and timings are columns. The effect is a script.
- Cost is paid from the temporary balance first, then the ordinary one. Together they must reach the cost.
- Affordability is checked twice: when the cast is queued, and when its first phase ends. Payment happens at the second check. Nothing is reserved between them.
- (KotOR I) A standard cast spans about 1.5 s and a lightsaber throw about 3 s. The effect fires early in that span.
- (KotOR I) The saber throw's cast has three parts on the action clock: gather 560 ms, cast 1940 ms and recovery 500 ms (Provisional; KotOR II not checked). Delivery is issued once and can come before the cast part ends; the recovery pose is requested at 2.5 s and the action then ends. See [animation.md](../presentation/animation.md).
- Both games: affordability, the two checks, payment order and the refusal rules are the same.
- For party members, alignment scales the price of light and dark powers. KotOR II reads a data table and adds Charisma and room terms, and its description screen shows the real price.
- KotOR II's power menu hides some powers by alignment and can shift part of the price into hit points.
- A first Jedi class is added at level zero, with experience granted up to the next threshold. Both classes share one experience total and one level cap.
- KotOR II adds one active form per creature, shared by lightsaber and Force forms.
- The menu hides droid powers on living targets and organic powers on droids. Scripts can cast across that filter.
- KotOR I shows no pre-cast hint about immunity or saves, only a short floating word after the roll. The spell-table columns that look like hints do nothing in either game.

## KotOR I

### Using a power

Status: Provisional (behaviour description) throughout this section.

1. The player picks a power and, for a targeted one, a target. Some powers are self-cast or take a location.
2. On queueing, the caster must know the power (a class spell slot, or a feat or special ability that unlocks it) and own enough points. Having exactly the cost is enough. Example (made up): a cost of 12 is accepted with 12 points and refused with 11.
3. A refused request leaves both balances and the queue untouched.
4. If the target is out of reach, a move toward it is queued first. Instant casts skip this.
5. While the cast runs, equipment is re-checked each tick. A power can forbid some armour kinds, and the throw powers require a held lightsaber. If the condition breaks before the effect fires, the cast stops.

Reach depends on the power's `range` column (personal, touch, short, medium, long, weapon) plus a margin for body size: each creature's radius less 0.1 m, added for the caster and, for a creature target, the target. The same 0.1 m holds for personal range, in both games ([item-use.md](item-use.md)).

The player's power menu can tell the player why a power is unavailable: not enough points, target too far, forbidden equipment worn, or required equipment missing.

A power the character does not know can only be cast by an unrestricted cast. Script AI that asks for a best or random power only picks ones it can pay for.

### Casting and timing

Status: Provisional (behaviour description).

| Step | What happens |
| --- | --- |
| Start | The caster stops and faces the target and the opening animation begins. Nothing is paid. |
| First phase ends | Second affordability check; the points are taken, temporary first. If the pool is short now, the cast fails and nothing is taken. |
| Spell-failure test | If an effect on the caster makes spells fail, the cast ends and the player is told (not shown for non-player casters). The points already taken stay taken. |
| Effect | On the next tick the impact script is executed, owned by the caster. The effect shows well before the animation ends. |
| End | After the whole span (about 1.5 s standard, about 3 s for a lightsaber throw). A caster in combat then ends its combat round. |

- A cast stopped before payment (queue clear, move order, death) costs nothing. After payment nothing is refunded.
- A drain of the pool after payment neither cancels the cast nor removes its effect. A drain before the first check makes that check refuse.
- An unrestricted cast skips both checks, the phases and the payment.
- An instant cast is checked once at request, pays nothing and puts a 1.5 s cooldown on the caster's action round.
- A refill-style self power restores the ordinary balance to the maximum at the start of each combat round while it lasts. Payment never takes hit points.

### Alignment and cost

Status: Provisional (behaviour description); which casters qualify is Unknown.

Alignment runs from 0 (dark) to 100 (light). The band is alignment divided by 10, rounded down, so eleven bands (the last is alignment 100 alone).

Rule shape:

| Power polarity | Price |
| --- | --- |
| Neutral | Base cost at every alignment. |
| Light | Dearer than base at the dark end, base around the middle, cheaper at the light end. |
| Dark | The mirror image: cheaper at the dark end, dearer at the light end. |

The multiplier changes from band to band; the extreme bands are 1.75 times and 0.5 times the base. Example (made up): a base of 20 on a light power at the darkest band costs 35.

- The product is cut toward zero. There is no minimum of 1; a small base can fall to 0 and a base of 0 stays 0.
- The multipliers are stored as single-precision floats, so a product that is whole on paper can come out one lower. Results at such boundaries are not established.
- Creatures outside the player's party pay the base cost.
- The description screen rounds up (it adds one half before cutting), so the number it shows can exceed the debit by one.
- Price and debit read alignment when they run, so a price seen earlier can differ after an alignment change.

**Other alignment uses.** The classification used elsewhere is dark at 0 to 40, neutral at 41 to 59, light at 60 to 100 (an invalid creature reads -1). Item alignment restrictions and the level-up power recommendation use it: dark characters get dark picks, neutral and light characters both get light picks. It is not the band used for price. Provisional.

**Shifts.** A light shift of size S adds S, a dark shift subtracts S, and the result is clamped to 0..100. The same S moves the value equally either way; light gains look smaller near the top only through the clamp or the amounts content requests. A neutral shift moves the value toward 50, no further than 50.

**Mastery.** Exactly 100 or exactly 0 gives a class-dependent benefit to the player's own character while it holds the matching Jedi class. Leaving the end removes it.

| End | Guardian | Consular | Sentinel |
| --- | --- | --- | --- |
| Light | +3 Strength | +3 Charisma | +3 Constitution |
| Dark | extra 1d8 on weapon hits | more maximum and current Force points | poison immunity |

The extra die applies to weapon-hand damage only. The maximum-points bonus of dark mastery is counted for any Consular in dark mastery, not only the player's own character.

### The Force-point maximum

Status: Provisional.

- With a stored base: base plus summed class levels times (Wisdom modifier + Charisma modifier).
- Without one: each class level adds at least 1, otherwise the class's Force die (a class-table column) plus the Wisdom and Charisma modifiers.
- Then: Force Sensitive adds a fixed bonus, a Consular in dark mastery adds a larger one, and any Jedi class floors the maximum at the summed class levels. A creature with a droid subrace has a maximum of 0.

### Passive recovery

Status: Provisional.

While the module runs, a living party member with a positive maximum regains points out of combat at 1 percent of (maximum + temporary balance) per second. The fraction carries from tick to tick; whole points are credited, capped at maximum plus temporary balance. In combat the rate is effectively zero. No hit points return this way.

### Class change to Jedi

Status: Provisional.

1. The first Jedi class is added to a one-class character at class level zero. The addition completes no level and grants no abilities.
2. The game takes the gap between the character's experience and the first total threshold above it, and asks for that much experience through party distribution. The grant is not for the target alone, and recipient adjustments apply.
3. The new class is the one automatic advancement uses, because it takes the last class record. The first committed level raises it to level one.

Both classes share one experience total. Eligibility compares the sum of completed class levels with the cumulative threshold for total level L, which is 500 x L x (L - 1) points (190000 at level 20). Total levels are capped at 20 across both classes. A human pays no experience penalty only for holding two classes. A character with eight levels in the first class can reach twelve in the second.

A record that already holds two classes does not get a third: the last record is replaced by the new class at level zero. Whether every route to this stage is open to the player is not established.

### Droid powers and target filtering

Status: Provisional (behaviour description, both games).

| Layer | Behaviour |
| --- | --- |
| Menu | Powers have an `exclusion` column marking the kind of target they are not for. The menu hides a power whose mark matches the selected target, before any cost, range or equipment test. Neither the `category` column nor the target's race is looked at. There is no message; the entry is absent. |
| Script cast | Not filtered by the mark. It passes if cost, target state, module, range and equipment pass. |
| Impact script | Decides the outcome. Some impact scripts refuse droids, non-humans, or large or immobile targets. The droid powers have no race test: on a living primary target they do electrical damage and, on a failed save, apply droid stun. The save kind is per power. |

- The mark meanings are inferred from other content that uses the same column (droid repair items are usable on droids; healing powers skip them).
- Area droid powers choose each secondary victim separately: it must be an enemy and a droid. The primary target is the only living creature such a cast can hurt.
- Droid stun has no race condition. Stun or dazed immunity stops it.
- Plain organic powers on droids follow the ordinary immunity and save rules. Whether stock droids carry innate immunities is Unknown.
- Some dialogue-oriented mind powers have nothing to do outside conversation: casting them does nothing.

### Passive party powers

Status: Provisional.

The party-wide meditation power is a story ability. In ordinary combat it gives no attack, damage, defence, save or regeneration bonus and the enemy no penalty. Its feat only gates the equipping of one item. No companion has a hidden passive combat rule beyond class tables, skills, feats and permanent creature-hide items:

- Some classes' defence bonuses come from the class progression table. A feat named after the bonus changes nothing without the class.
- A natural-toughness feat adds hit points per level on non-player creatures and a flat damage reduction. How it interacts with a main character's level-up hit points is Unknown. It is the only feat unique to one companion that the combat rules read themselves. Its reduction comes off each hit after the improved-toughness reduction and stacks with it, and a remainder below 0 is 0.
- Companions' combat regeneration, status immunities (mind-affecting, poison and paralysis for the two droids) and stealth bonuses come from permanent hide items. A companion's regeneration rate is that item's property.
- A stealth-related feat adds no rule; stealth needs at least one skill rank, and a companion who stealths does so by rank plus the hide item's bonus.
- A blaster-integration feat, the three droid-upgrade feats, the scoundrel, Jedi-sense and logic-upgrade feats and the camouflage feat have no rule of their own. Holding one without the class, rank or item it is named after changes nothing in combat, stealth or defence. Blasters can be equipped by droids and humans alike when the weapon-proficiency feat is held; droid plating, utility devices and shields need the droid race and the matching upgrade feat through the ordinary use-limitation property.

### Hints and feedback

Status: Provisional.

Before a cast the player gets no prediction of immunity, saves, resistance or damage; the selection screen shows only whether the caster can pay and whether the target is hostile. After resolution a floating word shows over the target for 5 s: immune, resisted or saved.

Outcome order for an ordinary targeted power:

1. Immunity check (word: immune).
2. Force-resistance check (word: resisted).
3. Saving throw (word: saved).
4. Damage or effect.

Variations: one damaging power rolls its save first; area powers centred on the caster and one monster attack skip the immune word; knock-back style powers stop with the immune word on targets that cannot be moved (very large, immobile, fixed turrets, some shielded droid bodies); a weapon that cannot hurt its target reports that when a hit resolves, not when the player aims. Some spell-table columns (the conjuration hint, the immunity-type, the item-immunity and the pips columns) have no effect on any of this: changing them alters no targeting, save, immunity or hint.

Details that follow from the power scripts rather than from shared rules (Provisional):

- Droid stun is stopped by stun or dazed immunity, can hit organic primary targets, and for the two area droid powers only droids are secondary victims.
- The two area horror powers touch only human targets; the single-target fear power affects any creature without fear or mind immunity.
- Several control powers (the paralysing one, its area form and the stunning one) still apply a milder slow and a defence penalty when the target saves. The thermal detonator's brief push also lands on a save. The cryo grenade's freeze and the adhesive grenade's entangle take hold on a droid even when it is immune to them.
- A poison grenade stops spreading at the first droid it meets in its target order.

**Resistance.** An immune target stops the power outright. Otherwise net resistance is resistance minus reduction, never below 0. If it is positive, the caster rolls a d20 and adds a level; a total below the net resistance resists. A tie or higher goes through. The level is the item's, else a creature override, else the sum of class levels, else a value derived from the power's innate level. It differs from the level in the save DC.

**Save DC.** 5 plus the caster's effective class levels (each class level reduced by negative levels, floor 0), plus Wisdom and Charisma modifiers and the highest Force-focus bonus.

Grenades and other item abilities are spell-table rows with their own saves and effects. They hit an area of fixed radius, use a fixed base DC that two feats lower, and some ignore immunity on droids. They are not tabulated here.

### Other power rules

Status: Provisional.

- A force shield replaces an existing shield rather than stacking. It absorbs matching damage types up to a per-hit cap, drains a pool (faster for weak types) and ends at zero.
- A push moves the target away from a given point by the requested distance (5 m when none is given), adjusted for the walkmesh; radial push uses the caster as the point. Degenerate inputs are not established.
- A lightsaber throw needs a held lightsaber and uses weapon reach. It leaves a brief marker on the caster (3 s). The advanced throw continues to up to two more creatures friendly to the first target and within 5 m of it.

## KotOR II

### Admission and payment

Status: Provisional (behaviour description).

Same as KotOR I for each of these:

- Exactly the cost is enough; a smaller pool refuses, and a refusal changes neither balance nor the queue.
- A cast queued behind another action is checked on entry and again when its first phase ends; nothing is reserved between the two.
- Payment happens at the second check, temporary points first. A drain of the pool after payment changes nothing; a drain before the first check makes it refuse.
- An unrestricted cast skips the checks and the payment. An instant cast still has to pass the first check, then skips approach, phases and payment.
- A power is available to a caster through a class slot of any of the nine Jedi and prestige classes, or through a feat or special ability that unlocks it.
- Droid creatures have a Force maximum of 0.

Differences and gaps:

- On the cast paths described, the caster's round cooldown after a cast is 3 s. Whether an instant cast also uses 3 s, or the 1.5 s of KotOR I's instant cast, is not established.
- Cancelling a cast, spell failure, the range margin for body size, shield absorption, push displacement, the refill-style self power and saber-throw chaining were not checked. Do not assume KotOR I's rules for them.

### The power menu

Status: Provisional (behaviour description).

- The availability answer carries the same reasons as in KotOR I: too few points, target out of reach, forbidden equipment worn, required equipment missing.
- A further reason appears while a Force-body-like effect is active and shifting part of the cost into hit points would leave the caster below 1 hit point.
- The menu hides powers that conflict with the caster's alignment: dark powers above alignment 40, light powers below 60. It also lists form entries apart from other powers and applies the confusion-state gate. The droid and organic target filter works as in the droid section below.

### Force-body-like cost split

Status: Provisional, arithmetic unverified.

While the effect is active, a cast moves 50, 40 or 30 percent (by rank, cut toward zero) of its cost into hit points, and hit points must stay at 1 or more. The affordability test differs by path. The menu and the direct affordability check ask whether the remainder after the hit-point share fits the pool. Admission of a queued cast and the AI's choice of power ask whether the hit-point share alone fits the pool and require strictly more than 1 hit point to remain. Which one decides a cast in play is not known.

### Alignment, price and description

Status: Provisional (behaviour description).

- The band is alignment divided by 10, rounded down, the same eleven bands as in KotOR I; the multipliers per band match too. The cost formula is under "Force and lightsaber forms" below.
- The description screen calls the same price routine as the debit, so the number it shows is the number taken. KotOR I's rounded-up display does not carry over.
- Non-party creatures pay the base cost.
- Alignment classification (dark 0 to 40, neutral 41 to 59, light 60 to 100, an invalid creature reads -1) is the same as in KotOR I. Item restrictions and level-up recommendations in KotOR II were not checked.
- Shifts: the same arithmetic as KotOR I. A script call can carry a further flag that suppresses the global updates and the companion notification. When it is not suppressed, shifts of the main character add to cumulative light and dark totals (each capped at 127) and trigger the companion drift update.
- Mastery: exactly alignment 100 or 0 counts. Nothing limits it to the main character; companions hold it too. Each family of classes (the three base Jedi classes and the two prestige classes that follow each) gets its own benefit. Light side: Strength for the Guardian family, Constitution for the Sentinel family, Wisdom for the Consular family, 3 points each. Dark side: an extra 1d8 on weapon damage for the Guardian family, 3 Dexterity for the Sentinel family, and for the Consular family 50 current Force points on application. The Consular family's 50 extra maximum Force points follow the dark endpoint as in KotOR I. Leaving the endpoint removes the ordinary benefits. (Provisional; original saves agree on who holds the effect and on the light Sentinel-family Constitution bonus.)

### The Force-point maximum

Status: Provisional (behaviour description); the Wisdom-only rule is Confirmed by original saves.

- Wisdom modifier only; Charisma adds nothing. It applies on every character level, not only Jedi levels, except that the main character's first level adds nothing.
- A signed bonus pool (see forms) is added before the final floor.
- Force Sensitive gives a flat amount; the Consular family in dark mastery gives a larger one. A droid subrace gives 0.
- Floors: the main character's computed maximum is never below 0; for other creatures holding a Force-using class and a stored maximum, the result is not below their total levels.
- All nine Jedi and prestige classes count as Force classes.

### Resistance and save difficulty

Status: Provisional (behaviour description).

- The resistance check works as in KotOR I: immunity stops the power; net resistance is resistance minus reduction, not below 0; the caster rolls d20 plus a level and a total below the net value resists. The caster level for an ordinary class cast is the sum of all class levels, prestige classes and automatic scaling of non-party creatures included, without subtracting negative levels.
- The difficulty of a save is 5 plus effective class levels, plus Wisdom and Charisma modifiers, plus one bonus from the Force-focus feats. KotOR II's focus bonuses are 2, 3 and 4 by tier (KotOR I: 1, 2 and 4); the Force Scream line adds 5 more; automatically scaled non-party creatures count their scaled levels.

### Recovery

Status: Provisional (behaviour description).

KotOR II recovers Force on a timed schedule read from a table: one base rate out of combat, a lower one in combat. The in-combat rate changes with the active form (see forms). Three further terms are added to the multiplier, and only then does the room's Force rating scale the whole rate, upward at alignment 60 and above and downward at 40 and below. Fractions carry from update to update.

- The Regenerate Force Points feat adds 0.25 to the multiplier.
- Each active Force-regeneration effect adds a hundredth of its amount. It is said to have no timer and to give no points of its own (Provisional, behaviour description; this would make the items that restore Force points very weak. Play of KotOR II contradicts the matching claim for vitality effects, which pay their own point every six seconds, so the reading is doubtful; Force effects are untested).
- The Wisdom modifier is weighted by a column of the regeneration table. The shipped table sets the weight to zero, so Wisdom adds nothing (`content structure`).

The feat and effect terms are Provisional (`behaviour description`).

### Class change

Status: Provisional (behaviour description).

- A second class is added at class level 0 and completes no level. KotOR II then re-evaluates mastery at once.
- The experience grant is requested through party distribution for the main character, and given directly to other creatures.
- A record that already holds two classes keeps two: the last record is replaced by the new class at level 0.
- KotOR II allows far more levels than KotOR I's 20: [progression.md](progression.md).
- Which experience amount is granted is described differently in the progression page's prestige section. Both descriptions agree when no level is pending.

### Hints and feedback

Status: Provisional for the first point; the rest not checked.

- The same four spell-table columns (conjuration hint, immunity-type, item-immunity, pips) have no consumer in KotOR II, so changing them alters no targeting, save, immunity or hint.
- The droid-stun effect keeps KotOR I's immunity rule (stopped by stun or dazed immunity). A second droid effect, the scramble, is stopped by the same two immunities.
- Whether KotOR II shows a pre-cast hint, whether the floating words last 5 s, and how each power's impact script resolves its target are not checked. KotOR II's spell table is far larger than KotOR I's, with rockets, darts, launched grenades and upgraded droid weapons among the new rows; the poison and force-shield tables have more rows too, read as data.

### Droid powers and target filtering

Same as KotOR I for the menu filter, script casts and the droid powers' effect on living targets. Provisional (behaviour description; this was checked on both games).

Differences:

- All three droid powers use a Fortitude save against electrical; KotOR I uses Reflex for two of them.
- A mind-and-confusion family of powers is hidden on droid targets, and several of those powers do nothing to a droid primary target.
- Two mind powers meant for droids invert the rule: they pass over living primaries and affect a droid primary, skipping the normal blocking test.
- A mine among the secondary victims of an area droid power detonates as a mine.
- With no target selected the filter hides nothing. KotOR I's behaviour with no target is Unknown.

### Force and lightsaber forms

Status: Provisional (behaviour description).

KotOR II has seven lightsaber forms and four Force forms, which are spell-table rows rather than feats. Other form-like rows are unused.

- A creature has one form slot for both kinds. Choosing a form works only if the creature knows it as a power; a new choice replaces the old.
- A lightsaber form is active only with a lightsaber in the right hand (single, double-bladed or short); a saber in the other hand does not do it. A Force form has no weapon condition. Armour is not checked by either.
- Lightsaber forms mix these changes: attack bonus (one only against a defender who also holds a saber), defence, melee damage, critical threat range, critical multiplier, critical confirmation, an extra attack, blaster-bolt deflection, and in-combat Force recovery. Defence differs by opponent: the defender's current target (or last attacker) gets one value, every other attacker another, and some forms trade defence for offence.
- Force forms act through the Force-power scripts: damage, duration, the caster's save DC, and the saves of a target in a given form. Two of them raise the cast cost.
- Per-form combat bonuses are not reproduced here.
- In combat, one lightsaber form and two Force forms change the Force recovery rate (a lower share of the out-of-combat base for two, an added amount for one). Out of combat forms change nothing.
- The current form and a bonus-point pool are saved per creature; a missing form loads as none.

**Cast cost.**

1. A power with base cost 0 costs 0; stop.
2. For a party caster and a light or dark power, take a multiplier from `forceadjust.2da`: row is alignment divided by 10 (rounded down), column `GoodCost` or `EvilCost`.
3. If it is above 1 and the caster's Charisma modifier is positive, lower it by 0.05 per point, not below 1. Wisdom plays no part.
4. Cut base times multiplier toward zero.
5. For every caster, a room term of the area's Force rating divided by 20, cut toward zero: subtract it from the cost at alignment band 6 or more, add it below band 5, ignore it at band 5.
6. Raise to at least 1.
7. Under a cost-raising form, multiply by 1.2 and cut.

A Force-body-like effect shifts a rank-dependent share of the cost into hit points, never below 1 hit point. The arithmetic is Provisional.

**Bonus Force points.** Each creature has a signed bonus pool starting at 0. Scripts set or add to it, and a player-created character sees a gain or loss message. The maximum is the class points and the Wisdom modifier per level plus a fixed bonus for Force Sensitive, plus a larger one for a Consular-family creature in dark mastery, plus the pool, with the floors given under "The Force-point maximum". A mid-tier sense feat on its own gives no points (Confirmed, original saves). The rest is Provisional (behaviour description).

**Mastery.** See "Alignment, price and description" above.

### Passive party powers

Status: Provisional (behaviour description, medium confidence) unless marked.

- **Meditation.** The old story-only feat and its spell row stay unused. KotOR II instead adds three castable party powers, plain, improved and master Battle Meditation, as friendly powers of touch range. What they change in a fight is not described.
- **Natural toughness.** The feat has three tiers that exclude each other: only the highest held applies. Each tier adds vitality per level on the path that sums levels for non-player creatures (see [progression.md](progression.md)). Against damage, after the improved-toughness reduction, the third tier takes off 8 plus a tenth of what remains above 8 (rounded down); the second takes off 5 plus a twentieth of what remains above 5 (rounded down); the first takes off a flat 2. A negative remainder is 0. The main character's own level-by-level sum leaves the feat out.
- **Defence by class.** As in KotOR I, defence bonuses follow the class tables, not feats. KotOR II's tables rise in more steps, to a higher cap, and cover the prestige classes; soldier and the tech class differ from the scoundrel line. The values are read from the table.
- **Feats with no rule.** The droid-upgrade, battle-meditation, blaster-integration, camouflage, scoundrel's-luck, Jedi-sense, logic-upgrade and Wookiee-rage feats have no combat, vitality or defence rule of their own. Stealth still needs a trained rank.
- Whether companions carry hide items for immunities, regeneration or stealth, and their regeneration rate, are Unknown.

### Forced creature heartbeat

Status: Provisional (behaviour description). This is the script action that runs a creature's heartbeat script on demand, not a Force regeneration rule. KotOR II recovers Force points on a timed schedule (see forms).

A script that forces a heartbeat makes the creature's heartbeat script run at once, before the caller continues, with the creature as owner. The creature's last-heartbeat time is then set to the current game clock, even without a script. The ordinary schedule counts its next beat from that time and keeps its interval. A dead creature, or one with rendering off, still qualifies while it is a valid creature. An invalid target or non-creature does nothing. KotOR I: not checked.

## Edge cases

- A KotOR I cost that falls to 0 under alignment can be cast with an empty pool.
- A cast queued behind another action is checked on entry and again at payment; the pool can change between, so either check can refuse.
- Temporary points count first; a cost above the temporary balance empties it and takes the rest from the ordinary one.
- Spell failure takes the points before it aborts and does not refund them.
- Swapping to a forbidding item mid-cast cancels it; after payment nothing returns.
- A creature with a droid subrace has a maximum of 0, so it casts only by unrestricted, item or special-ability routes.
- Area changes and saves during a cast are not established for either game.
- The description screen and the real debit can differ by one point in KotOR I.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Exact cost is enough; a refused cast changes nothing | Provisional | Provisional | behaviour description |
| Payment at the second check, temporary points first | Provisional | Provisional | behaviour description |
| Total cast spans (about 1.5 s, about 3 s for a throw) | Provisional | Not checked | behaviour description |
| Spell failure aborts without refund | Provisional | Not checked | behaviour description |
| Alignment bands and multipliers | Provisional | Provisional | behaviour description |
| Description rounds up and can read one high | Provisional | Not applicable (shows the debit) | behaviour description |
| Dark, neutral, light classification 0-40, 41-59, 60-100 | Provisional | Provisional | behaviour description |
| Mastery only at exactly 0 and 100, per-class benefits | Provisional (own character only) | Provisional (per family, companions too) | behaviour description; synthetic tests `mastery_needs_exactly_an_end_of_the_scale_and_a_jedi_class`, `light_mastery_raises_the_ability_of_the_class_while_it_lasts`, `dark_mastery_makes_a_sentinel_immune_to_poison_only` |
| Mid-tier sense feat gives no Force points | Not checked | Confirmed | original saves |
| Remaining Force-maximum terms | Provisional | Provisional | behaviour description |
| Wisdom alone sets the KotOR II maximum | Not applicable | Confirmed | original saves |
| Passive recovery 1 percent of (maximum + temporary) per second out of combat | Provisional (low) | Not checked | behaviour description; synthetic test of temporary points in the regeneration rule (powers suite of `cotoroid-core`) |
| Class addition at level zero, shared experience total | Provisional (cap of 20) | Provisional (higher cap) | behaviour description |
| Third class replaces the last record | Provisional | Provisional | behaviour description |
| Menu filter is the exclusion column | Provisional | Provisional | behaviour description; content structure (the column exists on every power row) |
| Script casts ignore the filter | Provisional | Provisional | behaviour description |
| Droid powers reach living primaries; secondaries must be droids | Provisional | Provisional | behaviour description |
| Party meditation power is story-only | Provisional | Not applicable (replaced by castable powers) | behaviour description |
| No pre-cast hint; floating word for 5 s | Provisional | Not checked | behaviour description |
| Four spell-table columns have no effect | Provisional | Provisional | behaviour description |
| Droid stun stopped by stun or dazed immunity | Provisional | Provisional | behaviour description |
| One companion-unique feat; other companion feats have no rule; hide items carry the rest | Provisional | Not checked | behaviour description |
| Wookiee toughness tiers exclude each other; reduction by tier | Not applicable | Provisional | behaviour description |
| Defence bonuses come from class tables | Provisional | Provisional | behaviour description |
| Three castable meditation powers | Not applicable | Provisional | behaviour description |
| Forms are spell rows with one shared slot | Not applicable | Provisional | behaviour description; content structure |
| Lightsaber forms need a right-hand lightsaber | Not applicable | Provisional | behaviour description |
| Form-dependent in-combat Force recovery | Not applicable | Provisional | behaviour description |
| KotOR II cost formula | Not applicable | Provisional | behaviour description; synthetic test of the cost formula (forms suite of `cotoroid-core`) |
| Round cooldown of 3 s after a cast on the described paths | Not checked | Provisional | behaviour description |
| Menu reasons; hides powers by alignment (dark above 40, light below 60) | Provisional (reasons only) | Provisional | behaviour description |
| Force-body-like split of cost into hit points | Not applicable | Provisional | behaviour description; synthetic tests in the forms suite of `cotoroid-core` |
| Description screen shows the real debit | Not applicable | Provisional | behaviour description |
| Shift flag, cumulative totals capped at 127 | Not checked | Provisional | behaviour description; original saves (the totals) |
| Mastery effect held by companions | Not applicable | Confirmed | original saves |
| Force-focus bonuses 2, 3, 4; Scream line 5 | Not applicable | Provisional | behaviour description |
| Timed Force recovery with room and form terms | Not applicable | Provisional | behaviour description; synthetic tests in the survival suite of `cotoroid-core` |
| Wisdom adds nothing to recovery | Not applicable | Provisional | content structure |
| Feat (+0.25) and effect (a hundredth of the amount) terms in recovery, added before the room rating | Not applicable | Provisional | behaviour description |
| Reach of a power subtracts 0.1 m per body, personal range included | Provisional | Provisional | behaviour description |
| Class change re-runs mastery; direct grant for non-players | Not checked | Provisional | behaviour description |
| Forced heartbeat runs the script and restamps the timer | Not checked | Provisional | behaviour description; synthetic tests `a_forced_heartbeat_runs_the_script_at_once_as_the_creature`, `a_forced_heartbeat_restarts_the_timer_for_a_full_interval`, `a_dead_creature_still_takes_a_forced_heartbeat` |

## In Cotoroid

- The cost shown is the real debit, not the rounded-up description ([ADR-0052](../../adr/0052-alignment-mastery-class-change.md)).
- A cast is committed once it starts ([ADR-0028](../../adr/0028-force-powers.md)).
- Raising a bonus pool does not fill current points; lowering it cuts them ([specs/powers.md](../../../specs/powers.md) section 15).
- (KotOR I) A Force shield gives up at most its row's `resistance` per hit (0 or blank is no cap, a provisional reading) and drains twice over for its `vulnerflags` types. (KotOR II: the same columns are read, not checked.) See [ADR-0028](../../adr/0028-force-powers.md), the amendment "a Force shield's per-hit cap and double drain".
- The droid and organic filter binds the player's casts only; scripts cross it ([ADR-0028](../../adr/0028-force-powers.md), amendment of 2026-12-15).
- The Force-body split, the bonus-point message for player-made characters and the form picker are provisional ([specs/powers.md](../../../specs/powers.md) sections 12 and 15).
- The Regenerate Force Points feat raises recovery as above ([ADR-0028](../../adr/0028-force-powers.md) amendment 13); the effect term is not built: in both games an effect here gives its own points every six seconds (a choice). Play of KotOR II shows it for vitality: such an effect pays its own point every six seconds, in combat too, on top of the base rate. Force-point effects are untested.
- The saber-throw signal to chained extras is not sent ([specs/powers.md](../../../specs/powers.md) section 13).
- Per-game differences are `GameTraits` fields: `force_adjust_cost`, `force_forms`, `force_points_follow_wisdom`, `force_power_user_types`, `form_grant_classes`, `mastery_families` ([specs/games.md](../../../specs/games.md)).

## Open questions

- (KotOR I) Which casters get the alignment adjustment, and what are the results at integer boundaries?
- (KotOR I) What happens to current points, hit points and companion mastery when mastery is lost or reapplied, and across saving and loading?
- (KotOR I) Does the manual level-up screen let the player change which class gets the next level?
- (KotOR I) What are the shapes and radii of area powers, and how are area targets chosen?
- (KotOR I) Do stock droids carry innate mind immunity?
- (KotOR I) What does the menu do with no target selected?
- (KotOR I) How often does a companion's regeneration item tick, and what hit points does a main character with the natural-toughness feat get at level-up?
- (KotOR II) Do the cast span, cancellation, spell failure, range margin, shields, pushes and saber-throw chaining match KotOR I?
- (KotOR II) Does an instant cast hold the caster for 1.5 s or 3 s, and is 3 s the span of every cast?
- (KotOR II) Which affordability test decides a Force-body-like cast in play?
- (KotOR II) Which experience amount does a class change grant when a level is already pending?
- (KotOR II) Do the forms' combat effects and the cost formula hold in live play?
- (KotOR II) What do the three Battle Meditation powers do in a fight, and which companions carry hide items for immunities, regeneration or stealth?
- (KotOR II) Does the game show a pre-cast hint, and what words follow a cast about immunity and saves, and for how long?
- (KotOR II) What is the exact Force-body arithmetic, and is the bonus-point message shown for a player-made character?
- (KotOR II) What happens to current Force points when mastery is lost or reapplied, and across saving and loading?
- (KotOR II) Do item restrictions and level-up recommendations read alignment as in KotOR I?
- (KotOR II) What does a forced heartbeat do when the creature is removed during the callback, hidden, or moved by an area change?
