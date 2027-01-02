<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Combat rounds and attack resolution

Area: rules and combat
Games: KotOR I partial (mode numbers, off-hand Strength, the sizes of the two large accuracy bonuses and the return threshold Confirmed, the rest Provisional), KotOR II partial (mode numbers, Strength in damage, Superior Two-Weapon Fighting, deflection terms, the sizes of the two large accuracy bonuses, Superior Weapon Focus: Lightsaber, the standing bonuses of Crush Opposition and Inspire Followers and the return threshold Confirmed, the rest Provisional; round start and the instant-cast restart not established)
Last reviewed: 2027-01-02

Every creature in a fight runs its own round clock, nominally three seconds long. Inside a round it makes one or more attack rolls. Each roll gets its own outcome, and the damage arrives later, after the swing or the bolt's flight. This page covers the clock, how many attacks a round holds, how an attack is resolved, how ranged shots are scheduled, Jedi deflection, and what clears a round. Powers and items are in [force-powers.md](force-powers.md) and [item-use.md](item-use.md). Damage effects are in [effects.md](effects.md). The difficulty setting is in [difficulty.md](difficulty.md).

## Summary

- A round belongs to one creature and lasts a nominal 3000 ms. No shared initiative order is known.
- A plain attack action holds one main-hand attack. A second weapon adds one off-hand attack. Flurry and Rapid Shot add one more main-hand attack. Attack bonus never adds attacks.
- Two-weapon fighting and the six attack modes alter accuracy, defence and damage per roll.
- A ranged shot is not an attack roll. Rolls ride on some of the scheduled shots; the others are decoration.
- Clearing queued actions leaves the round clock running. Only cancelling combat ends a round at once.
- Jedi Defense can parry or deflect a ranged attack between the attack roll and the defence comparison. A deflected bolt hurts its shooter, not the defender (both games).
- KotOR II keeps the structure and changes numbers: off-hand Strength, Flurry, Power Attack and Power Blast values, an extra critical multiplier and a knockdown on the power modes, Superior Two-Weapon Fighting, lightsaber forms, and further deflection rules.
- Every statement below is a `behaviour description` conclusion, so Provisional, unless the text or the Evidence table marks it Confirmed.

## KotOR I

### The round clock

| Situation | Result | Status |
| --- | --- | --- |
| An attack, cast or item use begins while no round is active | A round starts with length 3000 ms | Provisional |
| One of those begins while a round is active | The round is not restarted. An attack waits at the head of the queue and retries on later updates. A cast or item use is folded into the running round. | Provisional |
| A round's time runs out | Remaining due shots resolve, then the round ends | Provisional |
| A cast is still the current action when time runs out | Expiry waits until the cast actions are cleared, then follows the original schedule | Provisional |
| The creature moves | Walking neither ends nor extends the round | Provisional |
| An "instant" Force power cast arrives while a round is running | The clock resets with a 1500 ms deadline, the power is delivered at once, and the action completes in the same tick | Provisional |

3000 ms is the budget of the scheduling clock. It is not the time to the first drawn animation frame. Frame quantisation, clip speed scaling and the visible start of an animation are Unknown, and so is the length of the separate, longer "in combat" state.

### What clears or restarts a round

| Operation | Effect on the round | Status |
| --- | --- | --- |
| Clear all actions, then order an attack (same or different target) | Deadline unchanged. Shots not yet fired are dropped without damage. The new attack starts a fresh round only once the old one has ended. | Provisional |
| The same after a round begun by a cast or by an item use | Same wait | Provisional |
| A cast cleared before it ever began a round | Nothing to wait for | Provisional |
| Clear all actions, then order a move | The creature walks off at once; the round runs on to its end | Provisional |
| Cancel combat | The round ends immediately and silently: no end-of-round event for it, queue emptied, pending shots dropped | Provisional |
| Death, leaving combat | Pending shots are dropped with no damage and no bolts | Provisional |
| Clear on a creature that cannot take commands | Refused; nothing changes | Provisional |

What a round's postponement by other systems does, and what happens when its target dies, is Unknown.

### Counting attacks

Keep three numbers apart: the attacks the rules *admit* for an action, the rolls actually *resolved*, and the shots or swings *shown*. A ranged action can admit more attacks than it resolves (see capacity below), and an animation can show more shots than there are rolls.

| Source of attacks | Added to the action |
| --- | --- |
| The action itself | one main-hand attack |
| A second weapon, or a double weapon | one off-hand attack |
| Flurry or Rapid Shot, any rank | one main-hand attack |
| Effects that grant extra main-hand attacks | their own count; eligibility and stacking Unknown |

So an action admits 1 (single weapon), 2 (dual), and with Flurry or Rapid Shot 2 and 3. Main-hand rolls resolve before the off-hand roll. Base attack bonus raises accuracy and adds no attacks, and no stepped penalties apply. Two-weapon fighting changes penalties, not counts. (Provisional.)

### Accuracy terms

A roll's accuracy is a sum:

- Base attack bonus. Each class has one of two progressions in its class table: full (equal to class level) or three-quarter (floor of 3 x level / 4). Multiclass contributions add.
- Strength modifier for melee, Dexterity modifier for ranged (`reference engine`, Provisional).
- The hand's two-weapon penalty and the selected mode's adjustment, below.
- A large bonus for a melee or unarmed attack on a creature with a ranged weapon in its right hand: +10 in KotOR I (KotOR II below). The size is Confirmed. That only the right hand counts, and that the bonus is the same on every difficulty, at every level and for every side, are Provisional.
- A bonus for a ranged attack on a target at 5.0 m or less, measured in three dimensions from centre to centre: +10 in KotOR I (KotOR II below). The size is Confirmed; the distance is Provisional, as is the same bonus on every difficulty, at every level and for every side. Whether the target's own weapon matters is not checked.
- Weapon enhancements and effects: see [effects.md](effects.md) and [item-properties.md](item-properties.md).

### Two-weapon penalties

Each hand has a penalty added to its accuracy. How it is set (Provisional):

1. With no two-weapon feat the penalties are at their largest, and the off hand is penalised more than the main hand.
2. Each feat rank (basic, improved, master) lowers the penalty of both hands. The highest rank held counts.
3. If the off-hand weapon is light (one size category smaller than the wielder) or the weapon is a double weapon, the main hand gets a further reduction. The off hand never gets it.
4. Double weapons follow the same rank progression; they have no table of their own.
5. Size comes from the weapon's data, not its common name. A pistol is not light merely by being a pistol.

The numeric steps are tuning data in the game's feat and combat tables and are not repeated here.

### Off-hand damage

A successful off-hand hit uses the weapon's whole base damage, never half. In melee the main hand adds the whole Strength modifier. So does the off hand (Confirmed: itemised combat messages kept in original saves). A blaster hit gets no Strength term (Provisional). Critical multiplication, upgrades, resistance and special effects are not covered.

### Attack modes

Six modes, each with three ranks. A mode belongs to one attack action; its numbers apply to every roll resolved in that action, extra and off-hand rolls included, and stack with the hand penalty. No further selection is needed for extra attacks. (Provisional.)

| Mode | Weapon | Extra attack | Accuracy | Damage or threat |
| --- | --- | --- | --- | --- |
| Flurry | melee | one main-hand | penalty that shrinks with rank | none |
| Rapid Shot | ranged | one main-hand | same shape as Flurry | none |
| Power Attack | melee | none | -3 at every rank | flat bonus that grows with rank (+5, +8, +10) |
| Power Blast | ranged | none | -3 at every rank | same as Power Attack |
| Critical Strike | melee | none | none | threat range widened by factor 2, 3, 4 by rank; multiplier unchanged |
| Sniper Shot | ranged | none | none | same as Critical Strike |

Flurry and Rapid Shot penalties are -4, -2, -1 by rank. Example (made up): a weapon that threatens on 19-20 would threaten on 17-20, 15-20 and 13-20 with the three ranks. Threatening and confirming stay separate steps.

**Defence cost.** Flurry and Rapid Shot ask for a temporary defence penalty equal to their accuracy penalty. The two critical-range modes ask for -5 whatever the rank. The power modes request none. Each request lasts a nominal 3 seconds and is made once per action, on its first resolved attack. If a second mode action begins before the first penalty ends, a second independent penalty is requested; the first is not refreshed or replaced. Overlapping penalties add ([effects.md](effects.md)); their exact start and end are Unknown.

**Stun.** In an ordinary Critical Strike or Sniper Shot action only the first resolved attack can stun, and only if it lands as a plain hit or a critical (confirmation not needed). Immune targets are skipped. Others save with Fortitude against attacker total level plus Strength modifier (Critical Strike) or Intelligence modifier (Sniper Shot), with no extra ten. Failure stuns for a nominal six seconds. Droid or boss exclusions beyond immunity, the visible onset, and stacking are Unknown.

**Animation family.** The ranged suffix 2, 3, 4 (below) corresponds to Rapid Shot, Sniper Shot and Power Blast; the plain attack is 1. Melee modes pick special animation families. The fallback for a missing family is Unknown.

**Continuing.** When the engine queues a follow-up attack after a special attack, the follow-up is plain; the mode does not carry over. Whether a mode repeats, and how it is cancelled, are Unknown. A player may open a fight with a special attack, and queued actions run in order as the current one ends. How computer-controlled creatures choose modes is Unknown.

### Resolving one attack

Order of events (Provisional; only the first three steps come from a `behaviour description`, the rest are `reference engine` readings):

1. Roll d20 and add the total attack bonus.
2. If the defender qualifies, resolve Jedi deflection. Success ends the attack.
3. Compare with Defence; a miss ends the attack.
4. If the natural roll is in the threat range, roll again with the same bonus. A second total that also reaches Defence makes the hit critical.
5. Damage is the weapon's dice plus modifiers (at least 1), multiplied on a critical, then reduced by resistances, immunity and shields.

From reference engines only: a natural 1 always misses and a natural 20 always hits; Defence is 10 plus Dexterity modifier plus a class bonus, plus armour; the threat range is the weapon's, widened by modes or keen. The engines differ on whether a tie with Defence hits. Whether the original has these exact shortcuts and sums is Unknown.

Scripts can read result codes including parried (8), deflected (9) and shield parried (10).

### Ranged shots

A ranged attack uses a *profile*: a list of discharge moments (ms from the start of the exchange). The profile name is a posture letter plus a suffix.

| Letter | Posture | | Suffix | Chosen by |
| --- | --- | --- | --- | --- |
| P | one one-handed ranged weapon, off hand empty | | 1 | default attack |
| Q | two one-handed ranged weapons | | 2 | Rapid Shot |
| R | two-handed rifle class | | 3 | Sniper Shot |
| H | repeating blaster | | 4 | Power Blast |

- Creatures with a small or large non-humanoid posture skip these and use per-appearance profiles for suffixes 1 to 3. No Power Blast profile exists for them.
- Humanoids in one alternate appearance classification (used by the humanoid droid archetype) have a complete second set. The classification comes from the appearance, not the racial type.
- Shot counts run from one to a dozen and the moments fall between 0 and about 1400 ms. Equal moments stay separate shots. The tables themselves are data and are not reproduced.
- A per-profile mask tags each shot main or off hand. The tag picks which weapon's properties apply and which muzzle fires. Shots beyond the mask default to the main hand.

**Capacity.** Let A be the admitted attacks and S the shots in the profile.

| Case | Resolved rolls |
| --- | --- |
| A at most S | A rolls, on A different shots chosen with equal chance for each subset, assigned in time order, main hand first. The other shots are decorative and roll nothing. |
| A above S | S rolls, main hand first |

A rolled miss uses up its shot. Bolt count never creates rolls, and Rapid Shot alone does not make A equal 2. Two-pistol Power Blast has one shot, so one main-hand roll resolves although an off-hand attack was admitted. Example (made up): one pistol, one roll, two shots: the roll rides on either shot with about equal chance. Behaviour with no profile is Unknown.

**Damage arrival.** For a successful ordinary shot, with D the attacker-to-target distance fixed when the exchange resolved:

`damage due = actual discharge time + trunc(D * 1000 / 42) ms`

This is 42 world units per second. Examples: D = 3 gives about 71 ms; D = 15 about 357 ms. Damage does not wait for the clip to end and is not at a fixed 1500 ms. A renderer may compute its own arrival from positions at discharge with the same speed, but must not force the damage to match.

- A miss aims at a displaced point beside the target, with random sideways and slight vertical scatter, and travels at the same speed; the ray extends up to 1000 units and stops at the first obstruction. The scatter distribution is Unknown.
- A shot that has discharged keeps its damage when the shooter dies. The damage lands if the target is alive and eligible, and a target already dead takes none. A shot not yet discharged exists only in the round's pending list and is lost when combat ends, the round expires, or the action aborts.
- Shot sound and muzzle flash begin when the bolt first updates. The impact sound begins when travel reaches zero, then any hit reaction is handled. A deflection pose can be requested once when under about 111 ms of travel remain; it does not move either timer.

**Melee.** Each admitted melee attack resolves separately and has its own pending delivery; a resolved roll is not yet damage. Spacing between them, clips per round and the moment of contact are Unknown.

### Jedi deflection

For a ranged attack, deflection is tried after the attacker's roll and bonus and before the defence comparison, so a success skips Defence, threat and confirmation. Whether a natural 20 beats a high deflection total is Unknown. (Provisional.)

**Who can try.** The defender needs: a Jedi Defense feat; a lightsaber (standard, short or double-bladed) in either hand; an orientation; no incapacitating state; not being a dying party member; no lightsaber throw in flight. Its facing and the attacker's facing must have a dot product of zero or less. Otherwise ordinary Defence applies. Attacking, casting and flat-footed are not shown to disqualify.

**Roll.** The defender adds a d20, the feat bonus, the summed class base attack bonuses and any deflection effects. The target number is the attacker's d20 plus total attack bonus.

| Defender total against DC | Outcome |
| --- | --- |
| below DC | go on to Defence |
| DC up to DC + 5 | parried (8): no damage to either |
| DC + 6 or more | deflected (9): damage to the attacker, none to the defender |

A tie favours the defender. The feat bonus is 0, 3 or 6 for Jedi, Advanced and Master Jedi Defense; the highest tier counts alone. Class bonuses are summed, not total level; ability modifiers add nothing. Item properties that raise or lower blaster deflection both add their value; the same two effects applied from a script add nothing. Stacking of several such effects is Unknown.

Assured Deflection skips the roll for an eligible defender: parameter zero gives parried, non-zero deflected. If the defender is not eligible, ordinary resolution proceeds.

If an attack bypassed deflection or failed it and then misses Defence, an eligible defender may still be given parried (8), or shield parried (10) when the weapon has a shield-hit property. No damage is expected. Converting an independent miss is unverified.

**A deflected bolt (9).** This holds in both games (Provisional). A returned bolt never rolls to hit and never meets Defence. It lands on its shooter every time and cannot be sent back a second time. Parried (8) deals nothing to anyone.

- The amount starts as an ordinary, non-critical hit on the defender: the weapon's dice plus the flat, feat, sneak-attack and effect bonuses of the attack, at least 1. It is 0 where the defender's plot protection or the player's minimum-hit-point rule would stop the hit. The defender's immunity, resistance (shields and Toughness included) and damage reduction cut it, never below 0.
- What is left is cut again by the **shooter's** own resistance (shields and Toughness included) and immunity, though not by its damage reduction. After that no immunity, resistance or reduction is looked at again; the difficulty multiplier, temporary hit points and the minimum-hit-point and plot protections still apply when the shooter loses hit points.
- The damage type is the weapon's own base type (energy for an ordinary blaster).
- The defender's shields and other limited protections are used up at once, when the deflection is decided, and the shooter's as the return is set off. A defender who dies before the bolt arrives does not stop the return.
- The damage arrives after twice the one-way flight time of the bolt. Item-property effects of the weapon (on-hit) still go to the defender at the one-way time and are not returned.
- For scripts, the returned damage counts as caused by the shooter itself: its last damager is itself, its last hostile actor is cleared, and its last attacker and attacked script are not touched (the defender is still told it was attacked). Its damaged script does run when it is alive. Creatures nearby are not told of the damage. A shooter outside a round is put into combat against itself by the damage.

Unknown: touch attacks, off-hand-only sabers, lightsaber throw, differing abilities.

### Simultaneous blows and scripts

Two attackers landing blows on one victim in the same update pass:

| Script | What each run sees | Status |
| --- | --- | --- |
| Attacked | Its own attacker, even if the other blow landed first | Provisional |
| Damaged | The later blow's attacker as last damager, and a cumulative damage total that includes it, because the victim's damage records are updated at landing and scripts run afterwards | Provisional |

One run is queued per landed blow. Attacked scripts of placeables and doors are Unknown.

### Scripted attacks

Status: Provisional (behaviour description, medium confidence; both games).

A script can order an attack with a chosen animation, a chosen result and a chosen damage figure. It enters the same combat handling as any attack, rather than only swapping a clip. It carries the target, the animation, the result and the damage the script gave. At most four such attacks wait at once: with four already waiting a new one is ignored and the four stay. This is no limit on the action queue in general. If the attacker or the target is gone at the moment of contact, no reaction, voice or contact look is shown, but the attack itself is not cancelled by that. Which clip an attack plays, and how the two-variant and five-variant choices are made, are in [animation.md](../presentation/animation.md). Gameplay outcomes drive the animation, never the reverse: a visible swing is not an attack count.

### Reactions in a paired exchange

Status: Provisional (behaviour description, medium confidence; KotOR I).

A paired exchange picks the defender's pose from the attacker's clip and the defender's wield, not freely among all reactions. A scripted attack with zero damage maps a success to the ready loop and a miss to a parry pose; positive damage and a critical result add no flinch. The clips and their timing are on [animation.md](../presentation/animation.md).

## KotOR II

Every claim below is Provisional (`behaviour description`), unless marked Confirmed or Unknown. A statement the description checked only for KotOR I says "not checked" here.

### Round clock and damage scripts

| Part | KotOR II | Status |
| --- | --- | --- |
| Round length of 3000 ms | Not re-verified | Unknown |
| Clear then attack: wait for the old round's end, drop unfired shots; cancelling ends the round | Same as KotOR I, including a different target and cast or item rounds | Provisional |
| A cast cleared before a round began leaves nothing to wait for | Same as KotOR I | Provisional |
| Instant-cast restart with a 1500 ms deadline | Not established for KotOR II | Unknown |
| The round runs while the creature walks | Same as KotOR I | Provisional |
| Damaged script sees the later blow | Same as KotOR I | Provisional; whether every blow queues exactly one run is weakly bounded |
| Attacked script sees its own attacker | Not established | Unknown |
| Mode lifecycle: repeat, cancel, how the player queues one, how the AI picks one | Not checked | Unknown |
| Initiative and who acts first | Not established | Unknown |

### Attack counts and two-weapon fighting

| Part | KotOR II |
| --- | --- |
| Base count, no iterative attacks from attack bonus, off-hand admission, main hand before off hand | Same as KotOR I. Class attack-bonus tables of KotOR II (prestige classes included) are not covered. |
| Extra main-hand attacks from effects | The count is capped at 2. |
| Juyo form | One more main-hand attack while a lightsaber is in the right hand, on top of the limit of 2 for the extra attacks from effects (Provisional) |
| Penalty table with the three ranks, the light or double-weapon ease on the main hand only, double weapons on the same ranks | Same as KotOR I |
| Superior Two-Weapon Fighting I, II, III (dual wield or double weapon; the highest rank counts) | Accuracy: main hand +1, +2, +2; off hand 0, 0, +1 |

### Strength in damage

An off-hand hit uses the weapon's full base damage and a blaster hit gets no Strength term, as in KotOR I. Melee Strength differs:

- Melee swing with the off hand: only half of a positive Strength bonus counts (fraction dropped). Zero or a penalty counts whole. (Confirmed.)
- A main-hand melee swing holding a two-handed or double weapon, with nothing in the off hand: a positive bonus is raised by half again (fraction dropped). Zero or a penalty counts whole. (Confirmed.)
- Every other melee case: the whole Strength modifier.

Critical multiplication, upgrades, resistance, difficulty scaling and special effects are not covered.

### Attack modes

Scope (one mode per action, applied to every resolved roll, no stacking requirement for extra attacks), the once-per-action request of the defence penalty and independent overlapping penalties are the same as in KotOR I. Where the description lists a KotOR II value it follows.

| Mode | Accuracy by rank | Defence penalty | Damage or critical | Notes |
| --- | --- | --- | --- | --- |
| Flurry | -4, -2, 0 | -2, -1, none | none | Master requests no defence effect |
| Rapid Shot | -4, -2, -1; one point milder (-3, -1, 0) when the main-hand weapon carries an eligible property | -4, -2, -1 | none | The property is not identified |
| Power Attack, Power Blast | -3 | none | +3, +7, +12 damage; critical multiplier +1 at every rank | Knockdown on a critical, below |
| Critical Strike | none | -5 | threat width x2, x3, x4 | Same as KotOR I |
| Sniper Shot | +4 with an eligible main-hand weapon property, else none | -5 | threat width x2, x3, x4 | The property is not identified |

**Power knockdown.** On the first resolved attack of a Power Attack or Power Blast action, a critical hit on a creature asks for a knockdown of 0.1 s after an immunity check. The target saves Fortitude against attacker total level plus twice the Strength modifier (Power Attack) or twice the Dexterity modifier (Power Blast), with no added ten. Later attacks of the action do not ask.

**Stun.** Critical Strike and Sniper Shot stun as in KotOR I: first resolved attack only, a landed hit or critical, immunity check, Fortitude against total level plus Strength (Critical Strike) or Intelligence (Sniper Shot), no added ten, six seconds. KotOR II's general saving throw also caps a base difficulty at 60 and applies adjustments for the room's Force alignment and the target's remaining health share where they apply.

**Echani Strike (unarmed).** When the first attack of a round is unarmed and hits a creature, Echani Strike I, II, III give a 10, 15 or 20 per cent chance of a knockdown (nominally 0.1 s), against Fortitude with difficulty total attacker level plus 15. Every unarmed hit also gains one, two or three four-sided dice. The knockdown on ordinary hits and the dice are Confirmed (`original saves`; `content structure`); the first hit only and the length are Provisional.

**Unarmed Specialist.** Each of its eight tiers replaces the one before and adds one more four-sided die to every unarmed hit, beside Echani Strike's. (Confirmed for tiers 2 to 5, `original saves`; the rest `content structure`.) Both lines are said to join the base damage before a critical multiplies it (Provisional).

**Damage feats of the prestige classes.** Increase Melee Damage adds 2, 4 or 6 to a melee or unarmed hit, and a critical multiplies it (Confirmed, `original saves`). Increase Combat Damage adds the same to a hit with any weapon (Provisional, from its own text: `content structure`).

The animation family map of the modes, the automatic follow-up attack and the selection of a mode by the player are not checked for KotOR II.

### Resolving one attack

An attack roll is d20 plus the attacker's accuracy against Defence. A natural 1 always misses and a natural 20 always hits, except where a lightsaber deflection check stops it. Defence is 10, plus the class bonus, natural, armour and shield bonuses, the Dexterity modifier (capped by the armour, or the negative value when flat-footed), effect bonuses and penalties, Total Defense (+4 or +6), the Wisdom bonus of Battle Precognition when unarmoured, the lightsaber form's Defence term, and -4 when the target is incapacitated or stunned. A critical threat is judged against the adjusted threat range and needs a separate confirmation roll against Defence plus any Juyo bonus.

Further accuracy and damage sources in the same path:

- Dueling: +1, +2, +3 accuracy with one one-handed melee weapon or bare hands.
- Force Jump: accuracy and damage rise by 0, 2 or 4 with its rank.
- Melee on a ranged fighter: a melee or unarmed attack on a creature with a ranged weapon in its right hand adds +6, and the target takes 2 off that for each of the feats Close Combat and Improved Close Combat it has (+6, +4 or +2). The sizes are Confirmed (`original saves`, and the two feats' own descriptions agree: `content structure`); the right hand only, and the same bonus on every difficulty, at every level and for every side, are Provisional.
- Close-range ranged attack: at 5.0 m or less, three-dimensional, centre to centre, the shooter adds +1 for each of the feats Close Combat and Improved Close Combat it has, and nothing without them. The sizes are Confirmed (`original saves`; `content structure`); the distance is Provisional. This settles the small close-range term that some rolls show.
- Weapon Focus adds +1; Superior Weapon Focus: Lightsaber adds +1, +2 or +3 by rank (Confirmed for the lightsaber one, `original saves`; Weapon Focus Provisional).
- Dual Strike, Improved Dual Strike and Master Dual Strike add +2 per rank held (+2, +4, +6) if the attacker's target is the current or last target of another party member, however long ago that member chose it. (Provisional.)
- Targeting adds ranged accuracy, one bonus per tier. Eight tiers are in use: the description names ten, but the last two are unused rows of the installed feat table. (Provisional.)
- The main character's Charisma modifier is added to the attack rolls of the companions, and when it is negative it lowers them, but only while the main character is a member of the active party. Positive sizes are Confirmed (`original saves`); the negative case and the condition are Provisional.
- Offensive Training against a race (Provisional).
- Crush Opposition and Inspire Followers are Force powers with six tiers each. Cast, they lower the enemies' or raise the allies' attack rolls for 45 seconds, by one point a tier (`content structure`: their descriptions). Knowing the higher tiers also helps without casting: the third tier of Inspire Followers gives the party's attack rolls 1 and the sixth gives 2, and Crush Opposition takes the same off the enemies' main-hand rolls against the party. The combat messages name the power and its points (Confirmed, `original play`). That the party member who knows Inspire Followers must stand at alignment 60 or above, and the one who knows Crush Opposition at 40 or below, is Provisional (`behaviour description`).
- Inner Strength, Increase Melee Damage and Dark Side Corruption change no attack roll (the first two Confirmed, `original saves`; the third Provisional).

### Lightsaber forms in the attack

A form counts only while a lightsaber is in the right hand. The forms' own selection and Force-point effects are not part of this page.

| Form | Effects on the attack |
| --- | --- |
| Shii-Cho | +1 accuracy; +3 Defence against attackers other than its current or last target |
| Makashi | +3 accuracy against a target holding a right-hand lightsaber; +3 melee damage |
| Soresu | +2 Defence against the current or last target; the lowest threatening number rises by one (never past 20) |
| Ataru | +3 Defence against the current or last target and -2 against others; the lowest threatening number falls by one (never below 1) |
| Shien | +2 accuracy; +1 critical multiplier; -5 Defence against the current or last target |
| Niman | +1 accuracy; +1 Defence against everyone |
| Juyo | +1 main-hand attack; +4 on the critical confirmation; Defence -2 against the current or last target and -4 against others |

The Shien and Power-mode multiplier bonuses stack.

### Reactions after a parry

Status: Provisional (behaviour description, medium confidence; KotOR II). Parry and deflection outcomes of an attacker whose appearance sets its abort-on-parry property can cancel the rest of the attack's presentation. Whether the round's remaining blows are dropped as well is Unknown. Paired exchanges and scripted attacks: not checked beyond the choice and queue rules on [animation.md](../presentation/animation.md).

### Ranged shots

Parity with KotOR I (Provisional): the sixteen humanoid discharge profiles and the alternate set chosen by appearance classification, the random choice of shots for the rolls, the main-then-off-hand assignment, damage and arrival timed separately, the 1000-unit miss ray, the doubled flight time of a returned bolt, and the per-shot hand mask with main hand beyond its end.

Differences:

- **Travel delay.** The ordinary rate is the same 42 units per second, but the delay is rounded to the nearest millisecond instead of truncated. A second path uses 37 units per second; where it is used is Unknown.
- **Weapons.** The Mining Laser counts as a one-handed pistol (single or paired), and the Advanced Mining Laser as a two-handed rifle.
- **Non-humanoids.** Five more appearance groups have their own default, Rapid Shot and Sniper Shot profiles with shot counts, moments and hand masks (two mining droids, a tank droid, a construction droid and a special turret type). The tank droid's Rapid Shot declares fewer shots than it supplies moments; which count rules is Unknown.
- **Parry and shield parry.** A parried (8) or shield-parried (10) bolt against a valid target flies on to a displaced point, with a wider random sideways spread for shield parries, and deals no damage.
- **Restored-content override.** An installed override can give the alternate dual-pistol Power Blast a second shot. The unmodified game has one.

### Jedi deflection

Same as KotOR I (Provisional): evaluation after the attack roll and bonus and before Defence, with no natural 20 shortcut; the eligibility of a lightsaber defender (a ranged attack, a Jedi Defense feat, an equipped lightsaber in either hand, an orientation, no incapacitation, no running lightsaber throw, facing dot product zero or less); the bands (tie to the defender, parried to DC + 5, deflected from DC + 6); the feat bonus of 0, 3, 6 without stacking; the sum of class attack bonuses; Assured Deflection; the post-miss parry; and the returned bolt rules above.

Differences:

| Part | KotOR II |
| --- | --- |
| Which attacking weapons the Jedi Defense branch accepts | Only weapons whose base damage type includes energy. Ion, disrupter and sonic weapons without the energy type cannot be deflected. |
| Further deflection feats | Two more defender feats grant an attempt when the defender faces the attacker, is not incapacitated and is not throwing a lightsaber, with no lightsaber and no energy requirement. Holding only the first of the two limits the outcome to parried (8), never a returned bolt. The rows they use are unused entries of the installed feat table, not deflection feats (`content structure`). |
| Deflection-decrease item property | Subtracts its value (KotOR I adds it); the increase adds. Effects a script applies count as well, where KotOR I reads only those of items. |
| Second of the two feats | +3 to the deflection roll |
| Weaponmaster class feat | Adds half the Jedi Weaponmaster class level, rounded up |
| Lightsaber form | The defender's form adds -5, +4, -4, +2 or +1 to the roll, one value per form that has one |
| Precise Shot feats | The shooter's highest tier subtracts 2, 4, 6, 8 or 10 from the defender's roll |

The bolt returned by a deflection follows the rule in KotOR I. The KotOR II balance table's attack addition is in [difficulty.md](difficulty.md).

## Edge cases

- After a clear, a creature ordered to attack may stand idle until the cut round's deadline.
- A discharged shot outlives its shooter; an undischarged one does not.
- A mode whose weapon is no longer held has no defined behaviour.
- Very many extra attacks, equal-time lethal blows and attacks on doors or placeables are Unknown.
- A shot that looks like a miss may be a rolled failure or pure decoration; the animation does not show which.
- A deflected bolt's drawn speed is outside the travel formula.
- KotOR II's itemised combat message prints a feat or form term larger on the later rolls of a round, while the total counts it once. This is a display quirk: anyone adding up the printed terms of a later roll finds more than the total. (Confirmed, `original saves`.)
- A parried or shield-parried bolt in KotOR II is redirected and deals no damage. Where a parried bolt goes in KotOR I is not described.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Attack counts, no attack-bonus extras | Provisional | Provisional | behaviour description; synthetic test: `combat_rounds` integration tests |
| Extra-attack cap of 2, Juyo extra attack | Not checked | Provisional | behaviour description |
| Two-weapon penalty structure | Provisional | Provisional | behaviour description; synthetic test: `combat_rounds` integration tests |
| Superior Two-Weapon Fighting bonuses | Not checked | Confirmed | original saves (itemised combat messages); behaviour description |
| Off-hand damage, full base damage, no blaster Strength | Provisional | Provisional | behaviour description |
| Off-hand melee hits add the whole Strength modifier | Confirmed | Not applicable | original saves (itemised combat messages) |
| Off-hand melee hits add half a positive Strength modifier; a two-handed or double weapon adds one and a half times | Not applicable | Confirmed | original saves (itemised combat messages); behaviour description |
| Accuracy and damage of Flurry, Rapid Shot, Power Attack and Power Blast | Confirmed | Confirmed (own numbers) | original saves (itemised combat messages, both games); synthetic test: `combat_rounds` integration tests |
| Defence cost of the modes, stun | Provisional | Provisional (own numbers) | behaviour description; synthetic test: `combat_rounds` integration tests |
| Size of the bonus in melee against a ranged fighter (+10; +6 less 2 per Close Combat feat of the target) | Confirmed | Confirmed | original saves (itemised combat messages); content structure (the feats' descriptions, KotOR II) |
| Size of the close-range bonus (+10; +1 per Close Combat feat of the shooter) | Confirmed | Confirmed | original saves (itemised combat messages); content structure (the feats' descriptions, KotOR II) |
| Right hand only, 5.0 m in three dimensions, the same on every difficulty, level and side | Provisional | Provisional | behaviour description |
| Superior Weapon Focus: Lightsaber +1, +2, +3 | Not checked | Confirmed | original saves (itemised combat messages) |
| Dual Strike counts another member's current or last target with no time limit; Weapon Focus and Targeting terms | Not checked | Provisional | behaviour description |
| Charisma of the main character added to companions' rolls, only while in the active party | Not checked | Confirmed (positive sizes), Provisional (negative sizes, the condition) | original saves (itemised combat messages); behaviour description |
| Crush Opposition and Inspire Followers change attack rolls without being cast | Not applicable | Confirmed (the alignment limits Provisional) | original play; behaviour description (the limits); synthetic test `in_kotor_two_knowing_inspire_followers_or_crush_opposition_changes_attack_rolls` |
| A feat or form term prints larger on later rolls of a round, counted once in the total | Not checked | Confirmed | original saves (itemised combat messages) |
| Power modes raise the critical multiplier by one and can knock down | Not checked | Confirmed (the save and its difficulty Provisional) | original saves (itemised combat messages); behaviour description |
| Sniper accuracy and Rapid Shot ease from a weapon property | Not checked | Provisional | behaviour description |
| Echani Strike: dice, knockdown on an ordinary hit, its chance and save | Not applicable | Confirmed | original saves (itemised combat messages); content structure |
| Echani Strike: only when the first attack of a round hits, 0.1 s | Not applicable | Provisional | behaviour description |
| Unarmed Specialist, a four-sided die a tier | Not applicable | Confirmed (tiers 2 to 5) | original saves (itemised combat messages); content structure |
| Increase Melee Damage +2, +4, +6, multiplied by a critical | Not applicable | Confirmed | original saves (itemised combat messages) |
| Inner Strength and Increase Melee Damage add nothing to hit | Not applicable | Confirmed | original saves (itemised combat messages) |
| Resolution order, deflection placement | Provisional | Provisional | behaviour description |
| Natural 1 and 20 shortcuts, Defence sum, critical confirmation | Provisional | Provisional | reference engine (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`) for KotOR I; behaviour description for KotOR II |
| Further KotOR II accuracy and Defence terms | Not checked | Provisional | behaviour description |
| Lightsaber form terms in the attack | Not applicable | Provisional | behaviour description; synthetic test: `k2_forms` suite of `cotoroid-core` |
| Profile letters, suffixes, capacity rule | Provisional | Provisional | behaviour description; synthetic test: `combat` integration tests |
| Arrival delay 1000/42 ms per unit | Provisional (truncated) | Provisional (rounded) | behaviour description |
| KotOR II weapons, extra non-humanoid profiles, parry redirect | Not checked | Provisional | behaviour description |
| Discharged damage outlives shooter | Provisional | Provisional | behaviour description; synthetic test: `combat` integration tests |
| Per-shot hand mask | Provisional | Provisional | behaviour description; synthetic test: `combat` integration tests |
| A bolt is returned when the deflection beats the attack by 6 or more | Confirmed | Confirmed | original saves (itemised combat messages); synthetic test: deflection tests in `cotoroid-core` |
| Rest of the deflection roll and its eligibility | Provisional | Provisional | behaviour description; synthetic test: deflection tests in `cotoroid-core` |
| Returned bolt damage, mitigation order, script attribution | Provisional | Provisional | behaviour description |
| Weaponmaster feat and the shooter's Precise Shot in the deflection roll | Not checked | Confirmed | original saves (itemised combat messages) |
| Energy-only gate, extra deflection feats, decrease sign, form terms | Not checked | Provisional | behaviour description |
| Clear leaves the clock running; cancel ends the round | Provisional | Provisional | behaviour description; synthetic test: `combat` integration tests |
| Damaged script values for simultaneous blows | Provisional | Provisional | behaviour description |
| Attacked script values for simultaneous blows | Provisional | Unknown | behaviour description |
| Scripted attack enters combat handling; at most four requests wait | Provisional | Provisional | behaviour description |
| A paired exchange picks the defender's pose from the attacker's clip and the defender's wield; scripted zero-damage success gives the ready loop, a miss a parry pose | Provisional | Not checked | behaviour description |
| Parry and deflection outcomes of an attacker whose appearance sets abort-on-parry can cancel the rest of its attack's presentation | Not checked | Provisional | behaviour description |

## In Cotoroid

- Rounds are fixed-tick, and the spacing of several attacks inside a round and the first-strike order of two fighters are Cotoroid's own choices, since the original's are Unknown: [specs/combat.md](../../../specs/combat.md) section 13, [ADR-0022](../../adr/0022-combat.md).
- A damaged script of two blows landing together reads the later blow's attacker as last damager in both games, as in the table above. Cotoroid departs from the original on the total: it reads the later blow's damage alone and does not accumulate across blows. See [ADR-0022](../../adr/0022-combat.md) amendment 36.
- The attack terms above (both large bonuses, the KotOR II feat terms, the Charisma term and Juyo's extra attack outside the limit) are built: [ADR-0022](../../adr/0022-combat.md) amendment 43.
- Of the two reference-engine conventions for a tie with Defence, Cotoroid took "total at least Defence".
- Rolls beyond a profile's shot count are not rolled and draw no dice.
- A deflected bolt hurts its shooter as described above. Cotoroid's own choices: it does not use up the defender's shields, and a defender who dies before the bolt reaches it sends nothing back. Departure: the damage starts no round of the shooter against itself. See [ADR-0022](../../adr/0022-combat.md) amendment 42.
- (KotOR II) Cotoroid keeps the earlier rule: an instant cast leaves a running round alone (Unknown in the original). See [ADR-0028](../../adr/0028-force-powers.md), the amendment "an instant cast restarts a started round".

## Open questions

- (KotOR I) Who acts first at the start of a fight, whether an initiative roll exists, and whether being attacked gives priority.
- (KotOR I) Spacing of several melee attacks and clips per round.
- (KotOR I) The exact start and end of the mode penalties.
- (KotOR I, KotOR II) Does the off-hand weapon of the target count for the melee bonus, and does the target's weapon matter for the close-range bonus?
- (KotOR I) Whether modes repeat or cancel, and how the AI picks one.
- (KotOR I) Whether the natural 1 and 20 shortcuts and the Defence sum match the reference engines.
- (KotOR I) The stun's full exclusion list and its interaction with a running stun.
- (KotOR I) Frame-level timing of the first frame, flinch and sound.
- (KotOR I) Where does a parried bolt go?
- (KotOR I) Deflection of touch attacks, off-hand-only sabers, thrown sabers, natural 20.
- (KotOR I) Attacked scripts of placeables and doors.
- (KotOR II) Whether the 3000 ms round length, the mode lifecycle, initiative and the animation families hold as in KotOR I.
- (KotOR II) Which weapon properties ease Rapid Shot and add to Sniper Shot.
- (KotOR II) Where the 37 units per second flight path is used, and which shot count the tank droid's Rapid Shot follows.
- (KotOR II) Does the standing bonus of Inspire Followers count for the off hand too, and do the alignment limits hold in play?
- (KotOR II) The class attack-bonus tables, including the prestige classes.
- (KotOR II) Whether an instant-flag cast restarts a running round.
- (KotOR II) Does a parry or deflection that cancels an attack's presentation also drop the round's remaining blows?
- (KotOR II) Whether each run of an attacked script reports its own attacker, and whether each landed blow queues exactly one damaged run.
- (Both games) How do paired exchanges, simultaneous exchanges, several attackers and lethal coordination decide who leads and when each side starts?
