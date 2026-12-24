<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Difficulty and creature balance

Area: rules and combat
Games: KotOR I (with the community patch) partial (all Provisional), KotOR II partial (setting, linked pools, spawn health, power save difficulty and attack and damage factors Provisional, fitted creature formulas Confirmed)
Last reviewed: 2026-12-21

Two things decide how hard a fight is apart from the creatures' own sheets: the **difficulty setting** the player chooses, and, in KotOR II, a **balance table** that scales some creatures to the player's level. This page describes what each one changes, in what order, and what they leave alone. Rolls and rounds are in [combat-rounds.md](combat-rounds.md); damage effects, resistances and shields are in [effects.md](effects.md).

## Summary

- The player chooses one of three levels: Easy, Normal, Difficult. (Provisional, both games.)
- The setting changes only the damage taken by creatures that are in the active party: Easy takes half and Difficult one and a half times, rounded down. Everyone else is unaffected by it. (Provisional, both games.) In KotOR II it also moves the detection threshold of floor mines ([skills.md](skills.md)). (Provisional.)
- Enemy hit points and enemy attack rolls are not known to change with the setting in either game, nor are skill checks in KotOR I. (Unknown; no change was found.)
- KotOR I has no balance table. A creature is what its template says. (Provisional.)
- KotOR II creatures whose template names a balance row, or has no field for one, grow with the player's level at the moment the creature is met: attack, damage, hit points, defence, saves, effective level and experience paid. Party members and the player are never balanced. (Provisional for attack and damage; the formulas for the other values are Confirmed.)
- A creature created with fewer current hit points than its maximum keeps the lower value. (Provisional, both games.)
- A power's default saving-throw difficulty is built from effective levels, the Wisdom and Charisma modifiers and the Force Focus tier; KotOR II uses other tier values and adds to three powers. (Provisional.)

## KotOR I

Everything here applies to KotOR I with the community patch installed, not to the unpatched game.

### The setting

- A small table has a row per level, each holding one damage multiplier: 0.5, 1.0 and 1.5 from Easy to Difficult. (Provisional.)
- If the table cannot be read at start-up the setting is Normal. A successful read may select another level. How a new game first picks it is Unknown.
- The player can change the setting at any time. It belongs to the game's options, not to the story.

### What it scales

Only an active-party creature is affected, and only damage arriving through the ordinary damage route.

Order of steps:

1. Sum the damage of the hit or effect and apply resistance and immunity.
2. Multiply by the setting and drop the fraction.
3. Temporary hit points and shields absorb what is left.
4. A protected creature's floor of one hit point applies last.

Rules (Provisional):

- Creatures outside the party take damage unchanged at every level, including damage of the same kind that a party member would take scaled.
- A creature takes the adjustment because it is an active party member, not because it is the player's character. A creature that is not in the party does not.
- What a one-point hit becomes on Easy (zero, or floored at one) is Unknown.
- A direct change to hit points (not through the damage path) is not adjusted. This is only weakly bounded.
- Ion damage hurts organic creatures and droids alike, in full, and is adjusted by the same rule.

Example (made up): a party member takes four instant damage amounts of 40, 40, 5 and 5 from the same source. On Normal the losses are 40, 40, 5, 5. On Easy they are 20, 20, 2, 2. On Difficult they are 60, 60, 7, 7. A creature outside the party loses 40, 40, 5, 5 at all three settings.

### What it is not known to scale

No dependence on the setting is known for enemy hit points, attack or defence, damage dealt by the party, skill checks or Force point recovery. Each of these is Unknown.

### Creature health at creation

A creature whose template gives a current value below its maximum begins at that current value. In one observed case (a non-player creature with no equipment, effects or event scripts) it stayed there through the first seconds, so nothing tops it up at creation. The maximum is the template's stored figure, not recomputed. (Provisional.) Other classes, levels, ability scores and saved creatures are Unknown.

### Linked temporary resources

When one effect link bundles an ability increase with a temporary pool, the pool decides what ends the link. (Provisional.)

| Linked pool | What ends the link |
| --- | --- |
| Temporary Force points | Spending them does not remove the ability increase. A cost is taken from the temporary pool first, then from ordinary points. |
| Temporary hit points | When they are used up, the whole link ends, ability increase included. |
| A shield | When its capacity is used up, the whole link ends, ability increase included. |

Damage that only dents a temporary pool leaves the link in place. Other link shapes and the later life of a spent Force point link are Unknown. Effects are described in [effects.md](effects.md).

### Power saving throw difficulty

The default difficulty a creature's Force powers present to a saving throw, asked in the creature's own context with no cast in progress, is (Provisional):

`5 + effective total levels + Wisdom modifier + Charisma modifier + highest Force Focus bonus`

- Force Focus bonus is 0 with no tier, and +1, +2 or +4 for the three tiers. Only the highest applies.
- Effective levels are class levels after any per-class level reduction, each class floored at zero.
- With no creature behind the power, the source item's own difficulty answers, or 14 if it has none. A power with its own difficulty and an area context are Unknown.

See [force-powers.md](force-powers.md) for how a power uses it.

### Party combat decisions

Two default decisions of computer-controlled party members (Provisional):

- A melee special attack such as Flurry or Power Attack may be picked before any opponent is, if the actor has it and other action conditions hold. Target, equipment and validity checks still follow. No probability is implied.
- Healing candidates, in party-slot order: living members that are not droids and whose hit points are strictly under half their maximum. The actor can be its own candidate, in which case a medical item is aimed at it; a fallback may request a healing power on the candidate. Item healing of another member is unverified. Cooldowns, per-fight limits and timing are Unknown.

These are content scripts reading engine queries, not a hard engine rule. Their wider shape is in [creature-ai.md](../world-ai/creature-ai.md) and [party.md](../world-ai/party.md).

### Balance

KotOR I has neither the balance table nor the template field that selects a row of it. (Provisional, from content structure.) General creature strength is the template's own values plus whatever the content scripts add on spawn. Where content applies a level-based boost to bosses, it does so through scripts, which belong to the module, not to this page.

## KotOR II

### Creature health at creation

A creature template that gives a current hit-point value below its base maximum keeps the lower value on load, and the maximum is the stored base figure. A template with no current value starts at the maximum. Checked for a non-player creature with an ordinary Constitution modifier of 0 and no equipment or effects at level 1. Other abilities, levels, effects, scripts, saved creatures and later samples are Unknown. (Provisional.)

### Linked temporary resources

When incoming damage uses up a temporary hit point or shield pool, every effect that belongs to the same link goes with it, the linked ability increase included. This matches KotOR I. Temporary Force points and the exact shield configuration are not checked. (Provisional.)

### Power saving throw difficulty

The default difficulty of a creature's powers differs from KotOR I in three ways (Provisional):

- The level term is the creature's balanced level for a balanced creature outside the party (below), not its template level. Per-class reductions apply with each class floored at zero.
- The highest Force Focus tier adds +2, +3 or +4 (KotOR I: +1, +2, +4).
- The three powers of the Force Scream line add a further +5 (see [effects.md](effects.md)).

With no creature behind the power, the source item's own difficulty answers, or 14 if it has none. Area contexts and difficulties a power sets itself are Unknown.

### The difficulty setting

| Part | KotOR II | Status |
| --- | --- | --- |
| Three levels, multipliers 0.5, 1.0, 1.5 | Same as KotOR I | Provisional |
| Scales damage taken by party members only | Same as KotOR I | Provisional |
| Order: after the balance factor and resistance steps, before shield absorption and the player minimum-hit-point rule | Same as KotOR I | Provisional |
| The fraction is dropped once, from the whole total of the hit | Same as KotOR I | Provisional |
| Enemy damage taken is not scaled | Same as KotOR I | Provisional |
| A script can read the multiplier | Not checked | Unknown |
| The fraction is dropped toward zero and no minimum of 1 is applied while scaling | Yes | Provisional |
| Ion damage scales like bludgeoning or any other type | Yes, the same as KotOR I | Provisional |
| Party decisions for specials and healing | Not checked | Unknown |

A second, separate multiplier can raise the damage that creatures outside the party take, when it is above 1; what sets it is not established, and the player's setting is not known to reach it. (Provisional.)

At start-up the saved choice of difficulty replaces the default only if it can be read. The value used when it cannot is Unknown for KotOR II. (Provisional.)

A second table gives damage percentages per game mode, with columns for developer modes, easy, normal and hardcore. Its column is fixed to Normal at start-up and the player's setting does not choose it. In ordinary play its percentage leaves rolled damage unchanged. (Provisional.)

### The balance table

The balance table has a row per *multiplier set*; a creature template may name its set, and a creature with a set is **balanced**. A template that has no such field counts as set 3; one that names set 0 is not balanced. (Confirmed, `original saves`: the set stored with saved creatures compared with their templates.) Columns used: `tohitmult`, `damagemult`, `vpmult`, `armormult`, `savemult`, `levelmult`, `crmod`. Each product of a column with a level drops its fraction (written `cut`).

Let *p* be the player's level when the creature is first met. The creature stores it on first activation and it is saved with it. Re-entering an area does not refresh it; a creature activated later takes the level of that time. (Provisional.) *p* is the level that the player's experience total reaches, whether or not the level has been taken (Confirmed, `original saves`: fits compared against saved creatures). If the stored level is zero, level queries use the player's current level and the other additions use 1. (Provisional.)

| Part | Rule | Status |
| --- | --- | --- |
| Attack | `cut(tohitmult * p)` joins the base attack bonus once, so it reaches every roll (melee, ranged, either hand, unarmed). Other terms come on top. The target does not matter. | Provisional |
| Damage | Multiplies the rolled dice subtotal by `1 + cut(damagemult * (p - 1))`; dice counts stay. Includes natural and unarmed attacks and every re-rolled critical strike. Added afterwards, unscaled: sneak attack, critical bonus dice, effect damage. Grenades and Force powers are never scaled. | Provisional |
| Hit points | Base hit points are multiplied by `max(1, 1 + cut(vpmult * (p - 2)))`. | Confirmed (compared with maximums in saved creatures) |
| Defence | `cut(armormult * p)` is added. | Confirmed |
| Saves | `cut(savemult * p)` is added to each saving throw. | Confirmed |
| Effective level | The sum of class levels, plus `cut(levelmult * p)`, minus 1, never below 0. Feeds the Constitution term, the toughness feat, the Wisdom share of Force points and power difficulty. | Confirmed |
| Total-level query | `cut(levelmult * p)` plus template total level minus 1, floor 1. Per-class and caster-level queries give template values. | Provisional |
| Power difficulty and feat prerequisites | A creature's power difficulty uses its balanced level. So do feat level prerequisites; attack-bonus prerequisites use the balanced attack total. Spell-level and ability prerequisites stay on template values. | Provisional |
| Kill experience | Index into the experience table = *p* + `crmod`, at least 0; the template's challenge rating is not used | Provisional |
| Force points | Base Force points do not grow; the maximum follows effective level through the Wisdom term | Confirmed |

The maximum Force points rule, `base + Force Sensitive bonus + Wisdom modifier × effective level + bonus points`, takes in all character levels, whatever their class, and gets nothing from Charisma. (Confirmed, `original saves`.)

Exclusions. The player and party members are not balanced: while in the party a creature uses template values with no addition, factor, balanced level or experience adjustment. Its stored set and level survive joining; after leaving, balance resumes with the level it was met at. (Provisional.)

The challenge-rating query that scripts can make adds a computed sum from the creature's classes, saves and effects. It does not read the balance experience column. How encounter budgets use challenge values is Unknown.

Sleep-like limits (for example the highest level a stasis power affects) are not known to be compared with any level, so they are not known to gate those effects. (Provisional.)

### Mastery

Reaching alignment exactly at the light end or the dark end applies one permanent mastery effect for that end, and removes the other end's. Class families share the benefit: the heavy-weapon families give +3 Strength (light) or extra weapon damage dice (dark); the agile families give +3 Constitution (light) or +3 Dexterity (dark); the Force families give +3 Wisdom (light) or +50 maximum Force points (dark). Two classes of one family count once for the ability amount and once for the maximum. Leaving the end removes the effect and its parts, current-point increases already granted stay. Saved parts are dropped on load and applied afresh from the restored parent effect. (Provisional, `behaviour description`.)

Companions hold mastery the same way. Comparing saved maximum hit points of companions at the light end shows no benefit from the Constitution increase; the stored maximum is not recomputed from abilities. (Provisional, `behaviour description` and `original saves`.) Treatment of the stored maximum on every load route is Unknown. See [progression.md](progression.md).

## Edge cases

- Whole-number cut: the cut is toward zero, so a multiplier of 0.5 on 1 gives 0 and 1.5 on 5 gives 7.
- At the floor: a hit that the setting reduces to 0 deals no hit points of damage and does not kill.
- (KotOR I) If the difficulty configuration cannot be read at start-up, the setting is Normal. For KotOR II the value is Unknown.
- A balanced creature that joins the party, travels and leaves is balanced again at the level it was met at, not at the player's new level.
- Re-entering an area does not resample a creature's level. A new creature in that area samples the current one.
- A shield or temporary pool absorbs the adjusted amount, so on Easy a shield lasts longer for the same hit.
- Damage over time (poison, burning) is ordinary damage and is adjusted like any other when the target is a party member. (Provisional.)

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Setting scales only party damage taken, 0.5 and 1.5, cut | Provisional | Provisional | behaviour description; synthetic tests in the `difficulty` suite of `cotoroid-core` |
| Applied after mitigation and before temporary hit points | Provisional | Provisional | synthetic test: `difficulty` suite of `cotoroid-core` |
| Direct hit-point change is not adjusted | Provisional | Not checked | synthetic test: `difficulty` suite of `cotoroid-core` |
| Failed table lookup gives Normal | Provisional | Unknown | behaviour description; synthetic test: `difficulty` suite of `cotoroid-core` |
| Spawn current hit points kept | Provisional | Provisional | behaviour description |
| Power save difficulty formula | Provisional | Provisional (own tier values, extra for three powers) | behaviour description |
| Linked temporary pools and the link | Provisional | Provisional (hit point and shield pools only) | behaviour description |
| Party decisions for specials and healing | Provisional (low) | Unknown (not verified) | behaviour description |
| No minimum of 1 while scaling; no damage-type exemption | Unknown | Provisional | behaviour description |
| Order: mitigation, setting, temporary pools, hit-point floor | Provisional | Provisional | behaviour description |
| Ion damage scales like any other | Provisional | Provisional | behaviour description |
| No balance table in KotOR I | Provisional | Not checked | content structure |
| Attack and damage factors of the balance row | Not checked | Provisional | behaviour description; public documentation: [StrategyWiki, KotOR II Autobalance](https://strategywiki.org/wiki/Star_Wars_Knights_of_the_Old_Republic_II:_The_Sith_Lords/Autobalance) and [DeadlyStream, Character stat guide](https://deadlystream.com/topic/5540-character-stat-guide/); synthetic test: `k2_balance` suite |
| Hit points, defence, saves, effective level, Force points formulas | Not checked | Confirmed | original saves (the formulas compared with the maximums and bases the game writes for creatures); synthetic test: `k2_balance` suite |
| A template without the field is of set 3; an explicit 0 is not balanced | Not checked | Confirmed | original saves (stored sets and hit points compared with the templates); synthetic test: `k2_balance` suite |
| Level fixed when the creature is met | Not checked | Confirmed | original saves; synthetic test: `k2_balance` suite |
| Kill experience by level met | Not checked | Provisional | original saves (partial comparison); synthetic test: `k2_balance` suite |
| Party members and the player not balanced | Not checked | Provisional | behaviour description; synthetic test: `k2_balance` suite |
| Mastery applies to companions | Not checked | Provisional | behaviour description; original saves |

## In Cotoroid

- The setting is a player setting in the world's settings, not part of the story, and it carries across area changes and saves. See [ADR-0017](../../adr/0017-configuration-dimensions.md) (the 2026-11-12 and 2026-11-18 amendments) and [ADR-0022](../../adr/0022-combat.md) amendment 27. A one-point hit on Easy floors to zero: Cotoroid's choice.
- KotOR II balance rows follow the fitted formulas ([specs/creature.md](../../../specs/creature.md) section 12). The two-weapon damage percentage is not built.
- Companion mastery: `GameTraits::companions_hold_mastery` ([specs/games.md](../../../specs/games.md)).

## Open questions

- (KotOR I) Whether any enemy value (hit points, attack, defence) or any skill check depends on the setting, and whether Force point recovery does.
- (KotOR I) Whether a damage amount of 1 becomes 0 on Easy or is floored at 1.
- (KotOR I) Whether any damage source is exempt from the adjustment, and how the setting is first chosen on a new game.
- (KotOR I) Spawn health with other ability scores, classes, levels, effects, spawn scripts and for saved creatures.
- (KotOR I) Natural healing cadence, per-fight limits and the full priority of items against powers in party healing.
- (KotOR I) The distribution of attack modes party members choose, and the behaviour of a main character that has been switched away from.
- (KotOR I) Other link shapes (other pools, shield kinds) and what happens to a spent Force point link.
- (KotOR I) Power save difficulty in an area-effect context and for powers that carry their own difficulty.
- (KotOR II) Whether a script can read the difficulty multiplier, and whether the setting term in a lock's difficulty ([skills.md](skills.md)) is this setting.
- (KotOR II) Party combat decisions, temporary Force points in a linked effect, shield configurations, and the saved-creature, level and ability cases of spawn health.
- (KotOR II) What sets the second multiplier for creatures outside the party, whether the player's setting reaches it, and what value start-up uses when the stored difficulty cannot be read.
- (KotOR II) Power save difficulty in an area context and for powers that carry their own difficulty.
- (KotOR II) Which column of the game-mode damage table, if any, the player's setting could reach, and whether the percentage ever acts.
- (KotOR II) The live dice distributions of the attack and damage factors, and whether a creature loaded from a save, an area instance or a fresh spawn resamples differently.
- (KotOR II) How the balance row figures in encounter budgets and in the challenge-rating query.
- (KotOR II) Whether sleep-like limits are read anywhere outside the paths already known.
- (KotOR II) How the mastery parts are recreated on every load route, how they survive death and revival, and how the light-end current-point adjustments behave on repeated restores.
