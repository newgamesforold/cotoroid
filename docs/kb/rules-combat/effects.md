<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Effects: lifetime, stacking, saves, immunity and worn items

Area: rules and combat
Games: KotOR I partial (a few claims Confirmed, most Provisional), KotOR II partial (the room's share of saves Confirmed; other save rules, power difficulty, totals and caps, speed, poison, mind immunity and worn items Provisional; concealment, most held states and confusion not checked)
Last reviewed: 2027-01-02

An effect is a change a creature carries: a bonus, a penalty, a held state, a pool of extra hit points, a poison. Scripts, powers, items and traps all make them, so how they are added, combined, resisted, ended and kept decides much of a fight. The damage step that follows is in [combat-rounds.md](combat-rounds.md). Item-granted effects are in [item-properties.md](item-properties.md); powers that apply effects are in [force-powers.md](force-powers.md).

## Summary

- Each creature has one list of effects. Scripts can add to it, walk it, remove from it and clear it. (Both games; Provisional.)
- Duration classes: instant (acts once, never stored), temporary, permanent, and equipped (granted while an item is worn). (KotOR I.)
- A save is a d20 plus a modifier against a difficulty class, with no special natural 1 or 20. Immunity returns a third answer that counts as success. (Both games; when the immune answer is given differs.)
- Applying the same effect twice gives two effects with separate timers, except for the kinds listed under Stacking. Poison allows only one at a time. (Separate entries, poison and the combat-mode defence penalty: both games. The other listed kinds: KotOR I.)
- Totals have limits that differ by game. KotOR II's are far wider for abilities, attack, saves and skills; damage bonuses have no limit in KotOR I and one in KotOR II. (Provisional.)
- Immunity to mind-affecting effects stops some held states and not others; the two games differ in the list.
- Clear-all, death and surrender remove ordinary effects and leave what a worn item grants. Loading a save rebuilds worn-item effects from the items. (Both games.)
- Death also spares a disguise, beams and a fixed list of beam looks, so a corpse keeps its disguised body and an attached beam. (Both games.)

## KotOR I

### Duration classes

Status: Provisional (behaviour description).

| Class | What it does |
| --- | --- |
| Instant | Acts once. Healing and damage are examples. Never appears in the list. |
| Temporary | Ends when the game clock reaches its end time. Pauses with the clock. |
| Permanent | Stays until something removes it. |
| Equipped | Exists while the granting item is worn. No timer. Never returned by a script's walk over the list. |

Scripts give lengths in seconds. A save file keeps each effect's remaining seconds and its creator.

### Saving throws

Status: Provisional (behaviour description). Natural-roll behaviour is also covered by `synthetic test`: Cotoroid's saving-throw tests in `cotoroid-core`, which shows Cotoroid's choice.

Outcome of one save:

| Situation | Answer |
| --- | --- |
| Target is immune to the save's category (mind, poison, disease, fear, death, paralysis) | 2, immune, no roll |
| `d20 + modifier` at or above the difficulty class | 1, success |
| Below | 0, failure |

A script or power that tests "did it succeed" treats 2 like 1. A roll of 1 can succeed and a roll of 20 can fail. A droid answers immune to a mind-affecting save; how a droid without an immunity effect gets that answer is Unknown.

The modifier adds these:

- the class's progression for that save;
- the ability modifier (Constitution for Fortitude, Dexterity for Reflex, Wisdom for Will);
- template or innate bonuses;
- feat bonuses: one feat chain adds +1, +2 or +3 to all saves with only its best tier counting, and a feat for one save adds +2 to that save;
- effects naming that save or every save.

A held or helpless creature loses a positive Dexterity bonus on Reflex but keeps a negative one.

A **Reflex-adjusted damage** call halves damage (rounded down) on any nonzero answer, so immune also halves it. No feat changes that halving in KotOR I.

### Force power save DC

Status: Provisional (behaviour description).

| Part | Value |
| --- | --- |
| Base | 5 |
| Levels | Total of all class levels, Force or not. Each class's level is first lowered by its negative levels and floored at 0. |
| Abilities | Wisdom modifier plus Charisma modifier |
| Force Focus | Best tier held: +1, +2 or +4 |

A script asking for the DC and a power rolling its save get the same number. A creature with no Force class still counts all its levels: a made-up creature of 6 levels in a non-Force class and modifiers of 0 has a DC of 11. A source with no creature behind it (an item) answers the item's own DC, or a default of 14.

Resisting a power with Force resistance uses a different level. In order: the source item's level; a level set on the creature; for an ordinary class cast, the sum of the creature's raw class levels; for any other cast, twice the power's innate level minus 1. Whether that has a floor at zero is Unknown.

The caster level a script can ask for is a separate number. For an ordinary class cast it is the effective level of the class slot that cast; for an innate cast with no class slot it is a separate value that is never below 10. It may differ from the resistance level for one creature.

### Stacking and caps

Status: Provisional (behaviour description).

Applications are kept separately by default: no merging, no timer refresh.

| Kind | How totals form |
| --- | --- |
| Ability score | Every increase and decrease adds up; net change limited to -10..+10; the score never falls below 3. Modifier is `floor((score - 10) / 2)`. |
| Attack, saves | Increases add, decreases subtract; net limited to -20..+20. |
| Skills | Same; net limited to -50..+50. |
| Damage bonuses and penalties | Add up, no limit. |
| Dodge defence | Bonuses and penalties from effects add without limit, in both games. What comes from worn items and other permanent sources is capped at a net +10 (penalties uncapped). In the original saves at hand nobody wears more than +8, so the cap is untested. |
| Armour, shield and deflection defence | Highest bonus and highest penalty of each kind. |
| Natural defence | Effects add together, bonuses and penalties alike, in both games; they do not keep only the highest. The creature's own natural armour counts on top. |
| Temporary hit points | Each effect is its own pool; damage empties them in the order applied. |
| Poison | One at a time (below). |
| Disease | A new one is dropped, with no save, while a disease effect is present. One that arrives from a loaded save is not dropped. |
| Force shield | A new shield replaces the old one. |
| Slow, stun, paralysis, fear, power ability decreases | Separate entries. The state lasts until the last entry is gone. |
| Skill decreases | Separate entries; the penalty shown is the strongest left. |
| Kinds that set one creature trait | Separate entries, but each application overwrites the trait and removing any one entry clears it. |
| Combat-mode defence penalty | Separate entries. Each mode action asks for its own temporary dodge penalty (3 seconds nominal) and removes or refreshes none before it, whether the next round repeats the mode or changes it. Overlapping penalties add with no cap while both last. Both games. |

Defence is 10 plus class defence, body armour, natural armour, shield, the Dexterity modifier (limited by the armour) and the effect totals above. A held creature takes 4 off and loses a positive Dexterity bonus. Touch attacks skip armour, shield and natural armour.

Hit-point and damage feats are additive and Provisional: a toughness chain adds hit points per level and, at its higher tiers, takes 2 off a hit, once, whatever damage types it has and also on a critical (Confirmed, `original saves`); an endurance feat adds 2 per level on top; weapon focus gives +1 to attack and specialisation +2 to damage with the matching weapon type. Three skill-feat chains add +1, +2 or +3 to their skill groups (stealth and demolitions; computer use, repair and security; awareness, persuasion and treat injury). An untrained check of a skill that needs training counts as rank 0; a non-creature gives -1.

A change to the Constitution modifier moves maximum hit points by the change times total hit dice, and current hit points by the same amount. Reaching 0 that way kills, unless a protection holds hit points at 1.

### Movement speed

Status: Provisional (behaviour description).

Each creature has one speed factor between 0.125 and 1.5 (start 1.0). Walk and run are that factor times the creature's base rate.

- Increase of *p* percent (a *p* under 100 gets 100 added first): factor times *p*/100. Decrease: factor times `1 - p/100`. A plot-protected creature refuses every decrease, and so does any decrease reaching 100 percent. The limit is applied after every step, so order changes the result.
- When any speed effect ends, the factor is rebuilt from 1.0: each remaining increase adds *p*/100 and each decrease subtracts it.
- Example (made up): a creature has one increase of 150 and a decrease of 50. Applied in that order the factor is 1.0 → 1.5 (limited) → 0.75. After the decrease alone ends the rebuild gives 1.0 + 1.5 = 2.5, limited to 1.5.

Haste and Slow work by count. A creature subtracts its Slow effects from its Haste effects and only the sign counts. A sign change adds or removes a hidden state effect: hasted gives +150 speed and +4 dodge; slowed gives -50 speed and -2 dodge. One Haste and one Slow cancel. Both stay on the list and a spell-effect query still finds them, while a walk over the list does not return the hidden ones. Slow against an immune target is refused with feedback.

Entangle leaves the factor alone, takes 4 Dexterity, adds an attack penalty, and stops current actions. Whether it stops movement is Unknown.

### Held states and concealment

Status: Provisional (behaviour description).

- Stun, paralysis, sleep, choke and horror, with their cut-scene forms, hold a creature. A swing in progress finishes; nothing new starts and the creature stays put. Reaction clips are cleared. A fixed rank picks the pose when several hold; the next one shows when the top one ends. Confusion and droid scramble also freeze the combat queue, and the creature stands still instead of attacking allies.
- Standard state effects are refused by the matching immunity without a roll. Cut-scene forms ignore immunity and plot protection.
- Miss chance: after a hit, take the higher of the attacker's miss chance and the target's concealment. When the attacker cannot see an invisible or hidden target, the figure never drops below 50. A 1..100 roll at or under it misses. See Invisible and True Seeing lift the 50. Assured deflection turns aside blaster bolts.

### Poison

One poison at a time: **Confirmed** (original play). The rest is Provisional (behaviour description).

1. A poison arriving while one is active is dropped. It causes no tick and no save, and the active poison keeps its own remaining time. Who sent it, which poison it is and whether it came from a script or an item change nothing.
2. With none active: an immune target is unaffected; otherwise one Fortitude save against the poison's difficulty class decides. Success drops it.
3. On failure it takes hold at once with a first tick, then ticks every period until it runs out or is removed.
4. After it ends or is removed, even by a script's walk and removal, the next poison starts normally. Removing a different effect does not free the slot.

Each tick does its hit-point and Force-point damage in full. Ability damage is replaced rather than added, so total loss equals the latest tick: tick *k* removes the previous matching decrease and asks for *k* times the per-tick amount, lasting for what is left of the poison (its length minus *k* - 1 periods; the row's separate ability duration is not used). Example (made up): a poison of 12 seconds with a 3-second period and 1 point of Strength per tick asks 1, 2, 3 and 4 points for 12, 9, 6 and 3 seconds. A matching decrease from another source is replaced too, and a removal of a matching decrease can skip an adjacent matching one, so with several matches some stay.

The main character's poison is gone after an area change: **Confirmed** (original play, module transitions only). Whether it survives a menu load, or whether a companion's survives an area change, is Unknown.

An icon appears once per icon row. The character sheet shows at most ten, with an overflow mark; the HUD shows counts of helpful and harmful ones. There is no poison icon. (Original play, counts only: Confirmed for the dedup; the rest Provisional.)

### Mind-affecting immunity

An item that grants immunity to mind-affecting effects gives the "mind" immunity type. It matters at three points: a power may be refused as a whole when its linked effects are blocked; a save is rolled against a category; each state effect is accepted or refused on arrival, whatever its source (power, grenade, creature ability, trap, on-hit property or script). A fear-category save does not return immune for mind immunity alone, so horror and fright powers are stopped at the other points.

| State | Stopped by mind immunity | Status |
| --- | --- | --- |
| Stun | Yes | Confirmed (original play) |
| Horror | Yes | Confirmed (original play) |
| Fright | Yes | Provisional |
| Confusion | Yes | Provisional |
| Sleep | Yes (no power applies it) | Provisional |
| Paralysis, including stasis powers | No; paralysis immunity stops it | Provisional |
| Droid stun | No; stun or dazed immunity stops it | Provisional |
| Choke | No; only universal immunity | Provisional |
| Knockdown | No; knockdown immunity stops it | Provisional |

The status column states where the evidence is `behaviour description` or `original play`; only the first two rows were seen in play.

Displacement powers, Provisional (behaviour description):

- A push power is refused whole against a mind-immune target (it carries a stun link).
- A wave power lands its displacement; its delayed stun is refused.
- A whirl power is unaffected.

The stun power against a mind-immune target loses everything when the power is refused. If it is not refused, a successful or immune save leaves only the slowing and defence penalty. A failed save leaves only the stun.

Droids: the immunity question answers yes only if the droid carries a mind or universal immunity effect. Being a droid is not enough. A droid without such an effect is refused only through an effect's own category (stun, fear, confused, sleep) or a script's race filter.

### Clear-all, removal and worn-item effects

Status: Provisional (behaviour description), with observed parts stated below.

| Operation | Ordinary temporary or permanent effects | Equipped effects |
| --- | --- | --- |
| Script clear-all | Removed | Kept. Observed: a worn poison immunity stayed active. Confirmed (original play). |
| Surrender, party removal | Removed (a retain-buffs variant also keeps effects the creature made) | Kept |
| Dispel | Magical ones are tried; a resisted attempt leaves the effect | Never tried |
| Walk over the list ("first", "next") | Returned, except icon-kind effects | Never returned. Observed: an empty walk beside an active worn immunity. Confirmed (original play). |
| Remove one effect by value | Removed | Removed if a script somehow holds one; ordinary scripts cannot |
| Save, then load | Reapplied (except ones marked not to reload) | Dropped from the save and rebuilt from worn items; one removed before saving does not return |

Taking an item off and putting it on again recreates its effects. Asked about an equipped effect, a script gets class 3 for the duration, the wearer as the creator, no sub-type and no spell id; a worn immunity reports the immunity kind.

A walk that removes entries as it goes can skip the entry after each removal unless restarted. A second walk over the same creature disturbs the first.

**Death.**

- Observed (Confirmed, original play): after lethal damage, the creature's own temporary and permanent ability effects were gone, a visual effect stayed, and the worn item stayed equipped. A revived party member kept its worn immunity and did not regain the lost ability effects.
- Provisional (behaviour description): on an ordinary death (lethal damage, a script's death effect, a fatal Constitution loss) the game strips ordinary temporary and permanent effects. The description says plain visual effects go too, which does not agree with the visual effect seen to stay (above); which visual effects stay is Unknown. It spares equipped effects, disguise effects, and beam effects together with sixteen fixed beam looks (a few are one-shot looks, the rest last until removed). Plot-protected creatures do not die from a death effect and keep everything. A creature with a hit-point floor is left at 1 instead of dying. A magical death effect does not kill a creature with the matching immunity. Hit points go below zero at death.
- Provisional (behaviour description): because the disguise is spared, nothing restores the creature's own appearance when it dies. The body keeps the disguised look until the disguise expires, a script removes it, or the corpse is destroyed. A spared lasting beam likewise stays attached to a dead target (or source) until its timer runs out, a script removes it, the object is destroyed, or it leaves view; death itself does not end it. How a disguised body or a beam on a dead body looks was not seen in play.
- Provisional (behaviour description): revival restores life and hit points, removes only the temporary dying-state effect, and does not bring back lost effects. A worn bonus or penalty applies again. Retained temporary effects can still run out while dead. A non-party creature is removed after the death delay, taking its effects with it; a party creature stays dead in the party.

**Other lifetime rules,** Provisional (behaviour description):

- Ending a linked group of effects has no general rule. Unknown.
- An unlinked temporary hit-point pool that ends removes only what is left of it; it cannot lower real hit points or kill.
- Damage passes through: immunity percent by type, resistance by type (a toughness tier takes 2 more off the whole hit), damage reduction by attack power, temporary-hit-point pools, then real hit points (floor of 1 under protection).
- Healing stops at maximum and does nothing to the dead. Resurrection gives 1 hit point.

## KotOR II

Checked: saves, the power difficulty class, totals and caps, defence categories, the combat-mode penalty, speed, healing, poison, mind immunity and worn-item effects. **Not checked:** concealment, most held states, confusion, entangle and Constitution changes. Do not read those from the KotOR I section.

### Saving throws

Status: Provisional (behaviour description).

Same as KotOR I for the sum, the success rule (no special natural 1 or 20) and the three answers. Differences:

- **Immunity.** An immune creature gets the answer 2 only when its total would have failed. When the total reaches the difficulty class it gets the ordinary success answer 1. In KotOR I an immune creature always gets 2.
- **Evasion.** A Reflex-adjusted damage call gives a creature with the Evasion feat no damage at all on a successful or immune answer; a creature without it takes half, rounded down. A failed save takes the full amount.
- **Extra modifiers.** The room's Force rating is added to all three saves (Fortitude, Reflex and Will) when the creature's alignment is 60 or more, taken off at 40 or less, and nothing is added between 41 and 59. The whole rating counts: together with the other effects it adds at most 60, while what it takes off has no limit, so in a room rated -100 a light character saves at about -100 and a dark one at +60 (Confirmed, `original saves`; the exact edges of the alignment bands are Provisional). The Survival feat adds +1 to +5 as current vitality falls: +1 from 40 per cent (under 50), +2 from 30, +3 from 20, +4 from 10, +5 under 10 per cent.
- **Save feats.** The conditioning chain adds +1, +2 or +3 to all saves, best tier only, as in KotOR I. A balanced creature outside the party gets a further save bonus from its balance row ([difficulty.md](difficulty.md)).
- **Debilitated.** A held or helpless creature loses a positive Dexterity bonus on Reflex, as in KotOR I.

### Force power save DC

Status: Provisional (behaviour description).

The formula is the one of KotOR I, summed over every class slot, prestige classes included, each lowered by its negative levels and floored at 0. Differences:

| Part | KotOR II |
| --- | --- |
| Force Focus | Best tier held: +2, +3 or +4 |
| Force Scream line | +5 more for the three tiers of that power |
| Balanced creature outside the party | Its balanced level counts in place of its template level ([difficulty.md](difficulty.md)) |

A script query and a power's own save share one number, and a source with no creature falls back to the item's DC or 14, as in KotOR I. The Force-resistance level follows the same order as KotOR I (item level, creature override, sum of raw class levels, then twice the innate level minus 1 with no floor); a balanced creature's balanced level and prestige classes count in the sum. The script-visible caster level is again a separate number.

### Stacking, caps and defence

Status: Provisional (behaviour description).

- Same as KotOR I: applications stay separate; the five defence categories (dodge and natural defence sum; armour, shield and deflection keep the highest bonus and highest penalty); a held or helpless creature loses a positive Dexterity bonus to Defence and to attack rolls. It also takes 4 off Defence ([combat-rounds.md](combat-rounds.md)); whether it loses its reaction clips is not checked.
- The combat-mode penalty accumulates as in KotOR I. Its size per mode and rank is in [combat-rounds.md](combat-rounds.md).
- The three skill-feat chains add +1, +2 or +3 to the same skill groups as in KotOR I.
- Caps differ. Each side is limited separately and then the two are netted:

| Kind | Bonus limit | Penalty limit |
| --- | --- | --- |
| Ability score | +60 | -90 |
| Attack | +60 | -60 |
| Saves (the Survival bonus and what the room's Force adds count inside the limit; what the room takes off does not) | +60 | -60 |
| Skills | +90 | -90 |
| Damage | +108 | -108 |

Dodge bonuses from effects add without limit; from worn items, a net +10 at most (see above). Whether the effective ability score has a floor is not checked.

### Feats that lower damage

Status: Confirmed (`original saves`: itemised combat messages), except where marked.

The steps come in this order, each on what the one before left, with fractions dropped:

1. Percentage immunity.
2. Inner Strength: 5, 10 or 15 per cent of the hit by tier, the highest tier alone. Ignore Pain gives the same shares, and only one of the two lines counts (Provisional: its own text and a behaviour description).
3. Improved or Master Toughness: a tenth, and at least 2, for party members and enemies alike. The tenth is of the damage the weapon itself deals, with Strength, specialization, the bonuses of feats and sneak attack damage. Damage of another type, such as light side or fire, on the same hit does not count towards it, nor does what an upgrade adds in the weapon's own type (Provisional for the upgrade). Basic Toughness takes nothing off.
4. Damage resistance.

Toughness comes off a hit once, whatever damage types it has. Wookiee Toughness is taken with it, after it (Provisional). Where several types share a hit, which of them loses the points is not checked.

Two further examples (made up): a hit of 75, of which 41 is the weapon's own and 34 is of other types, loses 4; one of 70 that is all the weapon's own loses 7.

Example (made up): a hit of 80, all of it the weapon's own, on a party member with Inner Strength III and Master Toughness: 80 less 12 is 68, less 6 is 62.

### Movement speed

Status: Provisional (behaviour description).

Same as KotOR I: one factor limited to 0.125..1.5, multiplicative on application and rebuilt by addition on removal, Haste and Slow cancelling by count with hidden state effects, and a remaining increase holding the factor at 1.5 after a rebuild. One addition: when a query asks for the factor with bonus adjustments, a mobility feat adds 0.1 before the limit. Entangle is not checked.

### Healing

Healing stops at the maximum and does nothing for the dead, as in KotOR I. The order in which damage is reduced and absorbed is in [difficulty.md](difficulty.md).

### Poison

Status: Provisional (behaviour description).

Same as KotOR I in outcome: one poison at a time, a second one dropped with no save or tick; a poison arriving on a plot-protected, dead or unconscious target is also dropped; the first tick is immediate with a visual effect; ability damage is replaced each tick and lasts what is left of the poison, as in KotOR I. An item's poison gets no save of its own and behaves like a script's. The icon list has one harmful trap-poison row, and applying a poison does not add an icon, so poison types do not give different icons. Poison across an area change or a menu load is Unknown.

### Mind-affecting immunity

Status: Provisional (behaviour description).

Same as KotOR I for the list of stopped states, plus mind-tricked. Differences:

| State | Stopped by mind immunity |
| --- | --- |
| Stun, horror, fright, confusion, sleep, mind-tricked | Yes |
| Droid-confused | Its own immunity type stops it |
| Paralysis, droid stun, choke, knockdown, droid scramble | No |

A push power is refused whole against an organic mind-immune target but not against a droid (no stun link). A wave power is never refused by immunity and its stun is. A whirl power is unaffected. The stun power and the droid question behave as in KotOR I.

### Worn-item effects, clear-all and death

Status: Provisional (behaviour description).

Same as KotOR I for walks, queries, removal, saving and loading, clears, dispel and death, including the guards and the spared disguise and beam effects. The fixed list of beam looks holds eighteen: KotOR I's sixteen and two spray beams. Revival also does not bring back lost effects, and removes temporary dying-state effects.

Queued surrender does not act when asked. When it runs, unless the creature is the party member under direct control, combat is cancelled and ordinary effects, including the creature's own, are removed from it and from creatures within the surrender radius. Equipped effects stay. If the creature has become the controlled member in the meantime, the surrender ends without effect and is not retried.

## Edge cases

- (KotOR I) A walk over a creature whose only effect is a worn immunity returns nothing, while the immunity question still says yes.
- (KotOR I, KotOR II) A poison dropped because one is active is not extended into the active one's time.
- (KotOR I) A poison coming back from a loaded save while one is active is dropped like any other; a disease from a loaded save skips the disease rule.
- (KotOR I) A save can succeed on a natural 1 and fail on a natural 20.
- (KotOR I) An immune answer to a Reflex-adjusted damage call halves the damage.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Save is `d20 + modifier >= DC`, no natural-roll rule | Provisional | Provisional | behaviour description |
| KotOR II gives the immune answer only on a failing total; adds Survival | Not applicable | Provisional | behaviour description |
| The room's whole Force rating counts in saves by alignment, at most 60 up and without a limit down | Not applicable | Confirmed (the band edges Provisional) | original saves (itemised combat messages); behaviour description |
| Natural defence from effects adds; dodge from effects adds without limit | Provisional | Provisional | behaviour description |
| Evasion: no damage on a successful Reflex-adjusted call (KotOR II); no feat changes the halving (KotOR I) | Provisional | Provisional | behaviour description |
| Power save DC formula; item and default DC; resistance level order | Provisional | Provisional | behaviour description |
| KotOR II Force Focus tiers, Force Scream bonus, balanced level | Not applicable | Provisional | behaviour description |
| Totals and caps for abilities, attack, saves, skills, damage | Provisional | Provisional (own limits) | behaviour description |
| Combat-mode defence penalties are separate entries and add | Provisional | Provisional | behaviour description |
| Haste and Slow cancel by count | Provisional | Provisional | behaviour description |
| Speed factor rules; mobility feat adds 0.1 to a query (KotOR II) | Provisional | Provisional | behaviour description |
| One poison at a time | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Ability poison damage is replaced each tick, lasting the poison's remainder | Provisional | Provisional | behaviour description |
| Main character's poison ends on an area change | Confirmed | Unknown | original play |
| One icon per icon row | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Mind immunity stops stun and horror | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Mind immunity stops fright, confusion, sleep; not paralysis, droid stun, choke | Provisional | Provisional | behaviour description |
| Toughness off a hit once, not once a damage type | Confirmed | Confirmed | original saves (itemised combat messages) |
| Inner Strength 5, 10, 15 per cent, then Toughness a tenth, then resistance | Not applicable | Confirmed | original saves (itemised combat messages) |
| Toughness takes its tenth from the weapon's own damage, on party members and enemies | Not applicable | Confirmed | original saves (itemised combat messages); original play; synthetic test `toughness_takes_a_tenth_of_the_weapons_own_damage_in_kotor_two` |
| Knockdown stopped by knockdown immunity | Provisional | Provisional | behaviour description |
| Clear-all keeps equipped effects | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II); synthetic test suite `item_properties` |
| Walks never return equipped effects | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II); synthetic test suite `item_properties` |
| Death removes ordinary effects, keeps equipped ones | Confirmed (damage death, ability effects) | Provisional | original play (KotOR I); behaviour description; synthetic test suite `item_properties` |
| Party-member revival keeps worn immunity | Confirmed | Provisional | original play (KotOR I); behaviour description (KotOR II) |
| Death guards, non-party removal | Provisional | Provisional | behaviour description |
| Death spares disguise, beams and a fixed list of beam looks; a corpse keeps them | Provisional | Provisional | behaviour description |
| Load rebuilds worn-item effects | Provisional | Provisional | behaviour description |
| Surrender clear keeps equipped effects | Provisional | Provisional | behaviour description |

## In Cotoroid

- The Force resistance caster level is the sum of all raw class levels, else twice the power's innate level minus 1, in both games. There is no floor, a choice, since the zero and overflow cases are Unknown. Cotoroid leaves out the item's level and a creature's level override that both games use first. See [ADR-0028](../../adr/0028-force-powers.md).
- A surrender (plain or retain-buffs) and a party removal strip ordinary effects as the table says, from the surrendering creature and everyone within the surrender radius; the retain-buffs form spares what the surrendering creature applied. In KotOR II a queued surrender of the party member under direct control does nothing; KotOR I is not checked for that. See [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 41.
- One poison rule serves both games; KotOR II stays Provisional. See [ADR-0026](../../adr/0026-effects-and-derived-values.md).
- Cotoroid keeps cut-scene hold states at death, which the original is not known to do. See [specs/effects.md](../../../specs/effects.md).
- A script's remove-one-effect call refuses effects granted by worn items. See [specs/effects.md](../../../specs/effects.md).
- (KotOR I) A beam is drawn only on a creature, a placeable or a door, and a persistent visual effect is not shown beyond 252 m from the camera ([ADR-0026](../../adr/0026-effects-and-derived-values.md) amendment 50). Cotoroid shows no look for concealment or invisibility.
- One mind-immunity rule serves both games and does not model the two KotOR II extra states separately. See [ADR-0026](../../adr/0026-effects-and-derived-values.md).
- Dodge defence has no cap here, not even for worn items: in the original saves at hand nobody wears more than +8. See [ADR-0026](../../adr/0026-effects-and-derived-values.md) amendments 27 and 56.
- (KotOR II) What an upgrade adds in the weapon's own damage type still counts towards the tenth of Toughness here, so a hit by an upgraded lightsaber can lose a point more ([ADR-0026](../../adr/0026-effects-and-derived-values.md) amendment 61).

## Open questions

- (KotOR I) How does a droid with no immunity effect get the immune answer to a mind-affecting save?
- (KotOR I) Under what condition does a horror-family power hold a creature that wears a mind-immunity item?
- (KotOR I) Does a poison survive a menu load, and does a companion's survive an area change?
- (KotOR I) What happens to a group of linked effects when one member ends?
- (KotOR I) Can an entangled creature move, and how fast?
- (KotOR I) Which application routes bypass immunity in cut-scenes, and which save and difficulty class do on-hit, trap and feat effects use?
- (KotOR I) What happens to a dead creature's effects when it moves between areas without being saved?
- (KotOR I) Do duplicate guards inside individual power or item scripts change stacking for some powers?
- (KotOR I) How do harmful kinds outside the Stacking table combine?
- (KotOR II) How do concealment, the held states other than the mind-immunity stops, entangle and Constitution changes work?
- (KotOR II) Is what an upgrade adds in the weapon's own type really left out of the tenth that Toughness takes?
- (KotOR I) Does damage resistance come before or after Toughness?
- (KotOR I, KotOR II) When a hit has several damage types, off which of them do Toughness's points come?
- (KotOR II) Does the effective ability score have a floor?
- (KotOR II) Does a held or helpless creature lose its reaction clips?
- (KotOR I, KotOR II) When exactly does each combat-mode penalty begin and end?
- (KotOR I) Which visual effects stay on a creature after death? A description and an observation in play disagree.
- (KotOR II) Does poison survive an area change or a menu load, and what does a second item-delivered poison do in play?
- (KotOR II) What does the confusion power apply to organic targets?
- (KotOR II) How many icons does the character sheet show, and how is overflow shown?
