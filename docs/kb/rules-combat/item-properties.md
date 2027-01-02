<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Item properties, equipment limits, equipment masks and upgrades

Area: rules and combat
Games: KotOR I partial (property application, equip limits and masks Provisional), KotOR II partial (equip limits, crafting, upgrades, poison and armour-class stacking Provisional; most property application and masks not checked)
Last reviewed: 2026-12-20

An item is a base item plus a list of properties. A property says what the item does to its wearer, to the attacks it makes, or to the user who activates it. This page covers how properties become active, which rules combine them, who may wear an item, how worn gear restricts Force powers, and how upgrades and workbenches add or swap properties. Using an item (charges, stacks, grenades) is in [item-use.md](item-use.md); effects that properties request are in [effects.md](effects.md); attack and damage resolution is in [combat-rounds.md](combat-rounds.md).

Terms used below:

| Term | Meaning |
| --- | --- |
| Property kind | A row of the property definition table (`itempropdef.2da`): attack bonus, enhancement, keen, immunity, on-hit, regeneration, limit and so on. |
| Subtype | The damage type, ability, skill or race group the kind applies to; it points into a per-kind table. |
| Cost table and value | Each kind names a cost table; the value row picks an entry giving the number, dice, percentage, duration count or save difficulty. The row number itself is never the amount. |
| Upgrade link | An optional reference to an upgrade row. The property acts only while that upgrade is installed. |
| Equipment mask | A seven-bit set built from worn gear. Power rows can forbid or require bits. |

## Summary

- A property is ungated, or gated by an upgrade link. Both games. (Provisional.)
- Properties act as permanent effects while worn, as inputs read when an attack lands, or as an activation by the user. Both games. (KotOR I Provisional; KotOR II not checked.)
- For attacks, the weapon making the attack supplies its own on-hit and damage properties; worn non-weapon items supply their ungrouped bonuses. KotOR I. (Provisional.)
- Equip admission is decided once, at the moment of equipping, with every limit group required. KotOR I: Provisional. KotOR II: Provisional, and a worn item stays on when the wearer later stops qualifying, except when losing a class.
- Equipment masks come only from base item types, never from properties. KotOR I. (Provisional.)
- KotOR II has equip limits that KotOR I lacks (ability minimum, named character, gender) and a Dexterity-cap property. Its upgrades carry their own properties. (Provisional.)
- KotOR II shares KotOR I's poison arrival rule, upgrade-gated eligibility and armour-class categories (with extra defence sources); its equipment masks and most property rules are not checked. (Provisional.)

## KotOR I

### Eligibility

| Property | Acts when |
| --- | --- |
| Ungated | the item is worn (or, for attack inputs, wielded) |
| Gated by an upgrade link | additionally, the item's installed-upgrade mask has the bit of that upgrade row |

The mask is a 32-bit item field, saved with the item, so a load restores which gated properties are eligible. (Provisional.)

### Properties read when an attack lands

All of this belongs to the attack's own weapon. In a two-weapon attack the two hands do not pool: with two weapons of enhancement 3 and 2 (example), one hand attacks at +3 and the other at +2. (Provisional.)

| Property | Rule |
| --- | --- |
| Enhancement, attack bonus | Both are ungrouped attack increases and add together. Items worn outside the hand add too. Grouped bonuses sharing a subtype (such as against a race) keep only the greatest. The item part of the attack total is limited to a ceiling for bonuses and a floor for penalties; feat, ability and base-attack terms are outside the limit. The sheet and the roll use the same per-hand totals. An enhancement also adds its amount to damage of the weapon's own type. |
| Keen | Widens the threat range by one extra base width *w*. Totals: 2*w* with no mode; 3*w*, 4*w*, 5*w* with the basic, improved and master critical modes or the sniper mode. The multiplier and the confirmation roll are unchanged. |
| Massive criticals | On a confirmed critical, adds a flat amount (lower cost values) or a die (higher), once, outside the critical multiplier. |
| Typed damage bonus | Keeps its own damage type to mitigation. A flat amount is added a single time on any hit. A dice amount is rolled once on a normal hit and once for each multiplier step on a confirmed critical. |
| No-damage | Zeroes the weapon's base damage before the later modifiers are added. It does not silence those later parts. |
| Critical-hit immunity (target) | The confirmation roll still happens; if it succeeds the hit is treated as ordinary. |

(All Provisional.)

### On-hit properties

Order of resolution, for a hit on a creature:

1. Damage is worked out first.
2. Each active timed property (sleep, stun, paralysis, confusion, fear, slow) needing a positive chance and duration rolls its percentage chance.
3. A failed chance stops that property there.
4. A passed chance goes to a save. Paralysis is a Fortitude save; sleep, stun, confusion, fear and slow are Will saves; ability drain is a Reflex save. The difficulty is what the cost table gives for the chosen value. Meeting it means the total is at least the difficulty; a natural 1 or 20 changes nothing here.
5. A failed save requests the effect. For these properties one duration round is six seconds, unlike the three-second round of attack actions.

Poison and instant-death properties skip this save and use the effect's own handling ([effects.md](effects.md)). A request can still fail later through immunity or a dead target, and it needs neither positive damage nor a surviving target to be made. A lasting effect requested by a killing blow does not stay on the creature: the dead are skipped and death clears effects, so a revived creature does not carry it. Ability drain that fails its Reflex save requests a one-point reduction of an ability for thirty seconds. Slay-alignment requests nothing; slay-racial can request death for a matching race, with its chance rule unknown. (Provisional.)

### Properties acting while worn

| Family | Rule |
| --- | --- |
| Armour class | The bonus category comes from the worn base item's own entry (for the standard base items, dodge). Dodge bonuses on worn items add up to a net +10 (see [effects.md](effects.md)) and count against touch attacks. For armour, shield and deflection categories, one best bonus per category is kept. Natural bonuses add together in both games. So AC properties on armour, helmet, gauntlets, belt and implants all count. |
| Immunity | A signed percentage per damage type, held between minus 100 and plus 100. Adding re-clamps; removing recomputes from the remainder. A multi-type attempt uses the lowest percentage among its types. |
| Mitigation of base weapon damage | Percentage immunity, then fixed resistance, then a reduction stage. A finite limit caps what resistance removes. Of several matching resistances only the largest applies. Two toughness-type feats each remove a small fixed amount from the whole hit within the resistance stage (KotOR II differs: [effects.md](effects.md)). A negative remainder becomes zero. A positive percentage removes at least one point from a positive component. |
| Force resistance | Increases and decreases are each held to a fixed range; only the greatest of each counts across all items and effects. Effective value = greatest increase minus greatest decrease, never below zero. A power is resisted when d20 plus the caster's effective level is strictly below it. |
| Regeneration | A positive vitality or Force regeneration property makes its own periodic effect with a 6000 ms interval. It requests restoration once its elapsed clock is strictly past the interval, then restarts that clock; at exactly 6000 ms nothing is requested. The first interval's phase, pausing and stacking of several are unknown. |
| True seeing | Lets perception within range ignore stealth and see through invisibility, darkness and sanctuary-type concealment unless the viewer is blinded. If two sources overlap, ending one clears the state while the other remains. |
| Inert kinds | The older melee-damage and ranged-damage bonus properties and the combat-regeneration special ability do nothing. |

(All Provisional.)

### Equip admission

Checked when the item is put on, before it occupies the slot and before any property applies. A refusal changes nothing. All groups below must pass together. (Provisional.)

| Group | Passes when |
| --- | --- |
| Class limits | the wearer has at least one listed class |
| Feat limits | every listed feat is held |
| Alignment limits | every alignment limit matches (bands: [progression.md](progression.md)) |
| Base item's required feats | every non-blank listed feat is held; blanks are skipped. A feat granting all proficiencies bypasses this group only. |
| Race value | 0 admits anyone, 1 needs the human racial group, 2 the droid racial group; other non-zero values fail. Human is not a stand-in for every non-droid group. |
| Denied sub-races | A bit mask by sub-race number; a set bit for the wearer's sub-race rejects. Sub-race *n* tests the bit of value 2^*n*. |

A "has any one of these proficiency feats" query exists elsewhere and does not decide admission. What happens to an item already worn when the wearer changes, and the replacement of two-handed or off-hand items, is Unknown.

### Equipment masks

Power rows carry `forbiditemmask` and `requireitemmask` in `spells.2da`. The creature's mask has seven bits and is rebuilt from the base item types of whatever sits in each of the eighteen equipment slots.

| Source | Bits set |
| --- | --- |
| Each of the six armour weight types | one of bits 0 to 5 |
| Any of the three lightsaber types, in any slot | bit 6 |
| Robes, clothing, droid plating, creature hides | none, unless their base item type is one above |
| Item properties | none |

- A forbidden bit marks the power unavailable in the power menu; a required bit that is missing does as well. No text message comes with either, nor with a refused cast.
- Creature script talent queries do not filter out powers the gear forbids. An AI creature that queues one fails at the equipment check of its cast, before any Force points are paid.

(Provisional.)

### Upgrades and the workbench

An upgradable item has slots by category. The three lightsaber blades (single, short, double) have a power-crystal slot, a colour-crystal slot, and a second power-crystal slot, in that order. The colour slot cannot be emptied and swaps the saber to the colour's base item while its other upgrades stay. A crystal sitting in one power slot is not offered for the other.

The workbench takes items from the party pack and from active members' worn gear. A change to a worn item leaves it in its slot. Each upgrade newly installed uses up one unit; a replaced upgrade returns to the pack. It asks for no skill roll and no credits. Installed upgrades persist as one bit per upgrade row. (Provisional.) KotOR I has no component or chemical stations ([specs/games.md](../../../specs/games.md), field `craft`).

## KotOR II

### Property application and masks

Not checked, apart from what follows: on-hit properties, keen, massive criticals, no-damage, critical immunity, typed bonuses, enhancement and attack stacking, mitigation order, immunity and resistance values, Force resistance, regeneration, true seeing and the equip conjunctions were not verified for KotOR II, and its property definition table has more rows than KotOR I's. Do not read them from the KotOR I section. The exception is a worn item that restores vitality or Force points, which was seen in play: see [progression.md](progression.md) and [force-powers.md](force-powers.md).

**Eligibility.** Same as KotOR I (Provisional): an ungated property always counts; an upgrade-gated one counts only while its bit in the item's 32-bit installed-upgrade mask is set.

**Armour class.** Provisional. Dodge bonuses on worn items add up to a net +10; those of active effects have no limit. Armour, shield and deflection each keep only the best bonus. Natural bonuses add together in both games (see [effects.md](effects.md)). KotOR II has defence sources KotOR I lacks: the Battle Precognition feat gives an unarmoured creature its Wisdom modifier, the Total Defense stance adds 4 or 6, and each active saber form brings its own modifiers.

**Poison from an item.** Provisional. Same outcome as KotOR I: a poison arriving on a target that already carries one is dropped, whatever its source: no save is rolled and there is no tick. With none active, a failed Fortitude save gives the first tick at once and sets the poison's length and period. Each tick replaces earlier matching ability decreases (the scan can skip an adjacent match) and lasts the poison's remainder, as written in [effects.md](effects.md).

**Equip limit columns.** Provisional. A base item loads the same item-type, five required-feat slots and denied-sub-race columns as in KotOR I. Whether the conjunction rules, the all-proficiency bypass and the race and sub-race denial run exactly as in KotOR I is not checked.

**Equipment masks.** The power table's forbid and require columns and the base-item type column are the same as in KotOR I. (Provisional, content structure.) Whether KotOR II builds its mask from the same eighteen slots and item types, leaves script talent queries unfiltered and refuses a cast silently before payment is Unknown.

**Base recovery.** KotOR II reads richer rules for natural Force and vitality recovery than KotOR I (see [progression.md](progression.md)); they are not repeated here.

### Equip limits (behaviour description, Provisional)

| Limit | Rule |
| --- | --- |
| Ability minimum (implants) | Compares the base score of the named ability with the minimum and passes at or above it. Other items' bonuses, active effects and the race modifier do not count; neither does the candidate's own bonus. A limit naming the fourth ability compares the third ability's score. |
| Named character | Each limit names a row; a tagged row admits the wearer whose tag matches, ignoring case, and the untagged row admits only the player-created main character. With several such limits on one item, any one that admits is enough. Party order is irrelevant. |
| Gender | Every gender limit must pass. Male admits male and the "both" gender; female admits female and "both"; any other value needs equality. |

- Every group must pass; a group that passes cannot excuse another that fails, and the all-proficiency bypass does not reach these three.
- A worn item stays on, properties active, when the limit stops being met by a drain, another item's removal, a level gain, passing time or loading.
- One recheck exists: when lost experience removes a class, each worn item is tested against all its limits and any failing item comes off. Gaining experience never rechecks.
- **Dexterity-cap property.** It raises the Dexterity cap of its own armour and nothing else. Effective cap = that armour's base cap plus all such amounts on it; they add, and other slots do not contribute. A base "uncapped" marker without the property leaves Dexterity uncapped. With the marker and a positive amount, the cap shown and the cap defence uses may differ by one; which one defence uses is Unknown.

Class, feat, alignment and race limits were not checked for KotOR II.

### Crafting (behaviour description, Provisional)

**Pools.** Components and chemicals are shared party numbers (0 up to 999999999), not carried goods. Picking up such an item adds its stack size to the pool, destroys it and shows feedback. Creatures outside the party keep their own counters.

**Costs and yields.** A piece value is 0 for plot items and otherwise at least 1 (cost times the base item's multiplier, rounded).

| | Workbench (components) | Lab (chemicals) |
| --- | --- | --- |
| Create cost | piece value / 20, at least 1 | piece value / 2, at least 1 |
| Breakdown yield | base cost scaled by min(1, best party Repair / 20), at least 1 | the same with best party Treat Injury |
| Refuses | plot, zero-value, and any item with an installed upgrade | plot, zero-value, and items not matching a row of its chemical table outside the excluded group |

A breakdown takes one unit from a stack. A confirmation appears when a creation cost exceeds fifty times hit dice, or a breakdown yield exceeds the smaller of 250 and fifty times hit dice.

**Recipes.** The workbench reads the default creation table, or one named by the opening script. A recipe needs the party's best value of its skill to reach its level, and the pool to cover the cost. The lab uses Treat Injury for its first two groups and Demolitions for the next two. The party's best skill is used whoever is shown as the crafter.

**Slots by category.** An item takes part only when its template's upgrade level is above zero.

| Category | Slots in order |
| --- | --- |
| Lightsaber | crystal, colour crystal, crystal, lens, emitter, energy cell |
| Blaster | targeting, power pack, firing chamber |
| Melee | grip, blade, energy cell |
| Armour, clothing, robes | overlay, underlay |

An upgrade fits when its upgrade level is no higher than its host's. Installing on a worn item that adds a feat requirement the wearer lacks asks for confirmation and, if given, takes the item off.

**Upgrades bring properties.** An installed upgrade adds the properties of its own template to the host, and each such property is linked to the slot it came from. A saved item also keeps its upgrade level and up to six slot links beside the installed-upgrade mask. One description counts six general slots and three lightsaber crystal slots; how that count fits the table above is not established. Crystal conflicts, refunds and crafting skill checks beyond the above are not established. Provisional.

**Opening the station.** The script call takes up to five parameters: a pre-selected item, a character, a flag disabling creation and breakdown, a flag disabling upgrades (Back then leaves the station), and an override recipe table. A call with exactly three arguments fails. A separate call opens the lab, without flags.

**Swoop upgrades.** A third screen equips engine, accelerator and frame parts; the choices persist with the party and become level numbers when a race starts. Their effect on racing is Unknown.

## Edge cases

- A forbidden-mask item put on during a conjuration aborts the cast and nothing is paid. Item activations and fake casts ignore the mask.
- An on-hit request from a killing blow never survives on the target.
- Grouped bonuses keep the greatest, ungrouped ones add, worn dodge AC adds up to +10: check the group first.
- A blank required-feat cell is skipped, not read as "feat 0".
- A power menu entry greyed by the mask gives no message, so the cause is invisible to the player.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Gated and ungated eligibility; saved upgrade mask | Provisional | Provisional | behaviour description |
| On-hit order: chance, save, request; six-second round | Provisional | Not checked | behaviour description |
| Keen widths; immunity and Force resistance rules | Provisional | Not checked | behaviour description |
| Equip groups required together; race value; sub-race mask | Provisional | Not checked (same columns load) | behaviour description |
| AC categories: dodge adds; armour, shield, deflection best only | Provisional | Provisional | behaviour description |
| Natural armour class bonuses add together | Provisional | Provisional | behaviour description |
| Dodge bonuses: no limit from effects, a net +10 from worn items | Provisional | Provisional | behaviour description |
| KotOR II extra defence sources (unarmoured Wisdom bonus, Total Defense stance, saber forms) | Not applicable | Provisional | behaviour description |
| Second poison dropped without a save or a tick; tick decreases last the remainder | Provisional | Provisional | behaviour description |
| Mask bits from base item types of all eighteen slots | Provisional | Unknown (same columns exist) | behaviour description; synthetic tests in suite `powers_armour` |
| Ability, named-character and gender limits; base score only | Not checked | Provisional | behaviour description; synthetic tests in suite `item_properties` |
| No recheck except class removal | Not checked | Provisional | behaviour description |
| Dexterity-cap property adds on its own armour | Not checked | Provisional | behaviour description; synthetic test `an_armours_property_raises_its_dexterity_cap` in suite `item_properties` |
| Pools, station costs, breakdown refusals | Not checked | Provisional | behaviour description |
| Upgrade categories and slot order | Not checked | Provisional | behaviour description |
| Upgrades carry their own properties | Not checked | Provisional | behaviour description |
| Upgrade level and slot links saved with the item; six general slots counted beside three crystal slots | Not checked | Provisional | behaviour description |
| Lightsaber workbench slots; no skill or credit cost | Provisional | Not checked | behaviour description |

## In Cotoroid

- Cotoroid builds KotOR I workbench slots from an item's upgrade-waiting properties, not a fixed schema, and treats the second weapon set and natural-weapon slots as giving no worn properties: [specs/items.md](../../../specs/items.md) sections 14 and 16, `upgrade_categories` in [specs/games.md](../../../specs/games.md).
- KotOR II equip limits and the Dexterity cap: [ADR-0030](../../adr/0030-player-actions.md) amendments 21 and 22. The class-removal recheck is not built.
- KotOR II crafting: [ADR-0065](../../adr/0065-kotor2-crafting.md). The Godot upgrade screen does not list properties awaiting upgrades the player has not found.

## Open questions

- (KotOR I) What happens to a worn item when its wearer later fails a class, feat, alignment or race limit?
- (KotOR I) How do two-handed and off-hand replacement work, and what does a refusal leave behind?
- (KotOR I) How are damage property kinds mapped to damage categories beyond the bounded rules, and how do shields and vulnerability enter mitigation?
- (KotOR I) How do sneak attack, negative levels, deflection, hide, guardian and far-shot properties apply?
- (KotOR I) What does negative effective immunity do to damage?
- (KotOR I) How is the bonus-feat property added, removed and dispelled?
- (KotOR II) Which of the KotOR I property rules hold (keen, massive criticals, on-hit chance, save and duration, no-damage, critical immunity, typed bonuses, enhancement and attack caps, mitigation order, Force resistance, regeneration, true seeing)?
- (KotOR II) Do masks use the same eighteen slots and item-type bits, and does a refused cast stay silent?
- (KotOR II) Which crystals exclude each other, and does a replaced upgrade return to the pack?
- (KotOR II) Do class, feat, alignment and race limits behave as in KotOR I?
- (KotOR II) Which Dexterity cap does defence use for an uncapped armour with a positive increase?
- (KotOR II) What do swoop upgrade levels change in a race?
