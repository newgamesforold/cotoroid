<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Using items: timing, charges, stacks, grenades and self-only targeting

Area: rules and combat
Games: KotOR I partial (timing, charges, stacks and grenades Provisional; clears after a use begins Confirmed for two item families), KotOR II partial (timing, charges, worn-shield stacks and grenades Provisional; self-only targeting Provisional)
Last reviewed: 2026-12-20

Most usable items work through an activation property: using one casts a spell-like power at a target. Medical kits, stims, repair kits, droid shields, forearm shield bands, droid utility devices and grenades all do. This page covers when the effect lands, what a use costs, what happens to stacks and to the last charge, how grenades fly and what their blast hits, and which items affect only their user. The properties of worn items are in [item-properties.md](item-properties.md); Force-power casting is in [force-powers.md](force-powers.md); the queue a use sits in is in [action-queue.md](../scripts-dialogue/action-queue.md).

## Summary

- A use is a queued action with a clock of its own, not part of Force-power conjuration. Both games. (Provisional.)
- The effect lands at a threshold that depends on the item family; the cost is paid just after it, in the same tick. Both games. (Provisional.)
- With no counted uses left, a use is refused and costs nothing. Both games. (Provisional.)
- A clear of actions stops a use that has not started and does not stop one that has. KotOR I: Confirmed for droid shields and forearm bands; KotOR II: Provisional.
- A worn shield is one unit parted from its stack and pays for its own charges. Both games. (Provisional.)
- A charged item is destroyed when its last charge goes. Both games. (Provisional.)
- Grenade blast, families and saves: both games (Provisional); throw routing and release timing: KotOR I only, KotOR II not checked. Self-only targeting: both games, with different size terms (Provisional).
- Changing a forearm shield, droid shield or utility device in a fight is allowed and takes a combat-round action; only body armour is refused. Both games. (Provisional.)

## KotOR I

### What a use costs

Each activation carries a charge-cost row that says how its uses are counted.

| Kind | Cost of a use | Once used up |
| --- | --- | --- |
| Single use | one stack unit; charges untouched | the item goes with its last unit |
| Per-use charges (1 to 5 per use) | that many charges from the entry's shared count; remaining uses = count / cost | the item is destroyed |
| Uses per day | one from a balance kept on the property | the property is disabled; the item stays |
| Timed (one use per 1 to 5 minutes) | nothing counted; the property switches off and the time is noted | it switches on again later; the item stays |
| Zero-charge or unlimited | nothing; these skip the "uses remain" test | never |

Counted rows never change a stack's unit count, and single-use rows never change charges. (Provisional.)

### When the effect lands

The clock starts when the action first executes. The effect arrives when it reaches the family's threshold; the cost is paid in that same tick, after the effect.

| Family | Effect at | Queue held for |
| --- | --- | --- |
| Droid energy shield, worn, on its wearer | 1 ms | the row's cast time plus 1 ms (1331 ms for the installed items) |
| Forearm shield band | 600 ms | 1000 ms |
| Medical kits, stims, droid repair kits, recovery kits | 750 ms | 1500 ms |
| Droid utility device used unthrown | 50 ms before the end of its user's cast clip (300 ms only without model animation data) | 1500 ms, or longer if the clip is longer |

**Droid utility device, unthrown (both games).** The user plays its one-shot cast clip and the effect lands 50 ms before that clip ends; the loop clip that follows starts at delivery. That is the usual case whenever the creature's model has animation data. Only when none is available does the fixed 300 ms apply. KotOR I truncates the clip length to whole milliseconds and KotOR II rounds it, and both then take off 50. A clip longer than 1550 ms holds the action open past 1500 ms: delivery and cost wait for the clip, and the action ends in that same tick. With a clip shorter than 50 ms the effect would in practice never land. Thrown items use the grenade rule below. A use with no uses left is cancelled with feedback before any effect (the zero-charge and unlimited rows are exempt). All Provisional.

### Clears

| Moment of the clear | Outcome |
| --- | --- |
| Use is queued but has not begun executing | removed; no effect, nothing paid |
| Use has begun (observed for a droid shield and a forearm band, clears 100 ms and 500 ms after queueing) | not cancelled; effect and cost still arrive at the threshold |

The begun-use rule is Confirmed for those two families (original play). A use begins at its first executing tick, so a clear issued by a decision firing at the very instant the use was queued lands before the start and removes it.

**Several enemies in view at once.** Observable result: the decision that fires first orders the shield on the creature itself, and a second decision firing at the same instant clears the queue and so removes that order before it starts. This is how a droid can end up without its shield. (Provisional.)

### A use during an attack round

- A use queued behind a running attack waits until the round ends. A round is started for the item only if none is running. (Provisional.)
- A second item queued after a running item action starts its own clock when it begins, and lands at its own threshold from there, whether or not a round is running. Example: a second medical kit lands 750 ms after its own start. (Provisional.)
- The same holds after a clear in the middle of a round: an item queued next is timed from its own first executing tick, never from the running round clock. The live round only stops a new round from starting and round deadlines from updating. Both games. (Provisional.)

### Stacks, charges and the last charge

**Worn shields.** Equipping a shield from a stack of three five-charge units wears one unit and leaves two in the pack. Each scripted use of the worn unit costs one of its charges. Using up the fifth charge removes that unit, leaving its slot bare; two full units remain packed. (Provisional.)

**A shield not worn.** A script asking for the forearm shield power as a talent can raise the shield effect while no shield is worn and the creature lacks the talent; the packed stack keeps its units and charges and the slot stays empty. Both games. (Provisional.)

**Nobody swaps shields for you.** The game's automatic gear choice covers weapons and body armour only; it never looks for, rates or puts on a shield or a utility device. When a worn shield runs out, nothing searches the pack for a spare. Both games. (Provisional, unverified in play.) Shortcut-bar rules for an unworn shield, scripted combat AI choices and companions not under control are Unknown.

**Last charge.** Spending a counted item's final charge disables the property and removes the item from its owner a moment later, so saves hold no charged item with nothing left. Uses-per-day and timed rows keep their item. (Provisional.)

**Merging.** What decides whether two stack entries become one:

| Situation | Result |
| --- | --- |
| Same item, equal charges, equal property lists | merge up to the template's maximum; the surplus stays as a separate entry; neither entry's charges change |
| Same item, different charges (a partly used one) | stay separate entries |
| A scripted take-off of a four-charge shield, beside a five-charge unit | two single-unit entries |
| The same take-off beside a four-charge unit | one entry of two |
| A different shield put on, pushing the worn four-charge one into the pack | joins an entry of four charges (one becomes two); beside a five-charge unit it stays its own entry; the new shield is in the slot |

In KotOR I a take-off by script and a displacement both merge. The route of a player's own equipment-screen take-off in KotOR I is not covered. (Provisional.)

### Changing gear in a fight

The equipment screen refuses to put on or take off **body armour** in combat and nothing else. Shields and utility devices may be changed, with no rule for their slots, but the change is not instant: it queues a combat-round action of 1500 ms. Both games. (Provisional, unverified in play.) A script is not bound by the body-armour refusal ([item-properties.md](item-properties.md) covers who may equip what).

### Where a new item goes in a pack

Provisional (behaviour description, unverified in play). Both games unless marked.

| Pack | New stack goes |
| --- | --- |
| The party's shared pack | in front of the first item that sorts later by base item kind, then by name; at the end if none does |
| Packs and contents other than the party's: a creature's own, a placeable's, a container item's (container items: KotOR II; KotOR I not checked) | at the front, unsorted |
| A store's stock | order not established; an identical unit raises an existing entry in place |

- Equal base item kinds sort by the name text loaded for ordering; with no name text the order is not established.
- An arriving stack identical to one already there (same base item kind and item data) grows it in place up to the base item's maximum; the excess is its own stack placed by the rule above.
- **Arrivals that merge:** scripted creation, pickup, purchase, a displaced item put into the pack when another item takes its slot, a take-off by script in KotOR I, and a take-off through a combat-round action in KotOR II.
- **Arrivals that do not merge (KotOR II):** an ordinary take-off by script and a take-off through the equipment screen. They go in by name alone (before the first item with a greater name, whatever its kind), so they can break the shared pack's kind order.
- Scripted creation delivers to a creature, a placeable or a store; naming a container item as the target makes nothing and answers invalid.
- These routes explain how KotOR II packs come to hold equal partly-used stacks: a displaced or combat-removed shield merges with an equal-charge neighbour, while an ordinary take-off leaves its own entry.

### Timed items

A timed property switched off by use comes back on by itself once its wait (one to five minutes, set by the row) has passed and the item is next visited by the item update. The off state is saved with the item. A freshly made item starts with its base properties on. (Provisional, both games.)

**Which items, how often.** Every live item takes part for its whole life, wherever it is: on a creature, in a container, in a store or lying on the floor. There is no fixed interval: items take turns, and a busy scene makes the turns rarer. A disabled property therefore returns at the item's first turn after its wait, a little late when much is going on. (Provisional, both games, unverified in play.)

**After a load.** The time of use is not saved and is not set on load. A disabled timed property read from a save therefore has no reliable starting point: its wait may seem to count from anywhere, not from the save, the load or zero. The load only restores default counts for uses-per-day rows that were unset; it does not touch timed rows. (Provisional, both games.) Whether uses-per-day balances ever refill is Unknown.

A droid shield with zero charges and a timed row is usable: it passes the uses test while on, comes up at shield timing, then stays with its property off and its charge count still zero. Only KotOR I has such an item. (Provisional.)

### Grenades

Nine ordinary families are covered; the plot grenade is not.

**Throw route.** With a hostile selected, a click on empty floor queues nothing and the inventory's Use Item opens no floor targeting. The working route is the grenade's entry in the hostile's target action menu. Floor-point snapping, unseen targets and blocked approaches are Unknown. Whether a scripted NPC throw skips the usual range, known-item and inventory checks is Unknown. (Provisional.)

**Range.** Base approach range is 28 world units, adjusted by the thrower's size and, where it applies, the target's. A throw at a location checks distance and facing before release. A throw at an object also needs a clear line and can order a move and retry if geometry is in the way. (Provisional.)

**Timing.**

| Phase | Rule |
| --- | --- |
| Whole action | holds the queue for 1500 ms |
| Release | about 700 ms in when the resolved point is under 10 world units away (ordinary conditions); about 800 ms otherwise |
| Flight | impact comes after a delay growing with distance from the thrower; about 600 ms at roughly 3.5 units |
| Obstruction, contact | irrelevant: impact is at the point, on schedule |
| Very short or zero distance | Unknown |

(Provisional.) One unit is used when release is scheduled; an invalid-target exit before release uses none. The last unit leaves the inventory.

**Blast.**

| Aspect | Rule |
| --- | --- |
| Reach | creatures within 4 world units of impact |
| Falloff | none inside the radius |
| Line of sight from the centre | not required |
| Doors and placeables | not listed for damage or opening, thermal detonator included |
| Neutrals | excluded |
| Friends, including the thrower | affected when inside |
| Saves | difficulty set by a base value, lowered by the uncanny-dodge feats; grenade specialization raises direct damage; a saved half is truncated |

Family effects by kind (amounts are game data):

| Family | Effect | Save |
| --- | --- | --- |
| Fragmentation | piercing damage | Reflex, half |
| Stun | timed stun | Will, none |
| Thermal detonator | push at once, blaster damage 0.5 s later | Reflex, half damage; push happens regardless |
| Poison | poison on eligible unpoisoned organics | none for the blast |
| Sonic | sonic damage plus a Dexterity penalty | Will, half and no penalty |
| Adhesive | timed entanglement on eligible targets | none for the blast |
| Cryoban | cold damage plus brief paralysis | Reflex, half and no paralysis |
| Plasma | fire damage plus brief horror | Reflex, half and no horror |
| Ion | ion damage, more against droids | Reflex, half |

Poison spreading stops at a droid. The push is a targeted request referenced to the impact point and lasts a tenth of a second per creature; its distance is Unknown. (Provisional.)

### Self-only targeting

- A power row whose item-targeting column holds 1 sends the item straight to its user in the item interface; no other party member can be chosen. The value 2 does nothing distinct. Stims, medical kits and repair kits lack the 1 and may be used on others.
- Range "personal" does not move a target a script supplies; a script aiming such a power at another creature gets the cast on that creature. Scripted casts and item-talent casts are not checked against item targeting; they use the power's own range.
- For distance, "personal" counts as touch plus a size term per participant: the creature's personal space less 0.1 m, as for powers in general ([force-powers.md](force-powers.md)). Aimed at itself, the distance is zero and no approach is queued.

(Provisional.)

## KotOR II

| Part | Status |
| --- | --- |
| Family thresholds, effect-then-cost, refusal with no cost | Same as KotOR I (Provisional) |
| Clears before and after a use begins | Same as KotOR I (Provisional) |
| Charge-cost kinds, last charge, timed items | Same as KotOR I (Provisional); the zero-charge shield is KotOR I only |
| Second item after a running item action | Same as KotOR I (Provisional) |
| Worn shields | Equipping one from three five-charge units leaves two in the pack. It survives four scripted uses; the fifth ends it, the slot is bare and two stay packed. With no shield worn, a script asking for its power can still raise the effect and leaves the stack and the empty slot unchanged. (Provisional) |
| Taking a shield off | An ordinary scripted take-off of a four-charge shield, and a take-off through the equipment screen, come back as their own pack entry beside a matching unit at four or five charges: no merge, unlike KotOR I. A shield pushed out of its slot by another item, and one taken off through a combat-round action, do merge with an equal-charge entry that has room; an unequal one stays apart. (Provisional; charge values just after the return not checked) |
| Droid utility device, second item after a clear, timed update, shield not worn | Same as KotOR I (Provisional); the cast clip length is rounded rather than truncated before 50 ms comes off |
| Changing gear in a fight, automatic gear choice, where a new item goes | As above, with the KotOR II merge differences (Provisional) |
| Grenades | See below (Provisional); throw routing, the release delay by distance and when the unit is spent are not confirmed |
| Self-only targeting | Same as KotOR I for value 1; see below (Provisional) |

### Self-only targeting

Status: Provisional (behaviour description, medium confidence).

- **Value 1** sends the item straight to its user in the item interface, as in KotOR I. No other party member can be chosen.
- **Personal range** is read as touch range, and the reach adds for each of the two bodies its personal space less 0.1 m, as in KotOR I. Aimed at itself, the distance is zero and no approach is queued.
- **Value 2** is checked when the usable-item choices are put together; it marks the plot grenades. **Value 3** is checked while a projectile and its effect are set up; it marks rockets, darts and launched grenades. KotOR I has no consumer for 2. What each value changes beyond that is not described.
- Whether KotOR II's scripted casts and item-talent casts redirect a personal-range power or check item targeting is Unknown.

### Grenades

Provisional (behaviour description). The nine ordinary families and their launched counterparts keep the KotOR I numbers: a 4-world-unit sphere with no line-of-sight need, neutrals excluded, creatures only (doors and placeables not enumerated), the same base difficulty and uncanny-dodge reductions, the grenade-specialization bonus to direct damage, half damage truncated on a save, and the thermal detonator pushing at once (0.1 seconds) before its later damage. Each entry is a 1500 ms action at long range. Differences:

- **Evasion.** A creature with the Evasion feat takes no damage on a successful Reflex save against the fragmentation, thermal detonator, cryoban, plasma and ion grenades, where others take half.
- **Three sonic grenades.** Two lower tiers join the standard one, thrown and launched. All three use the same sphere, exclusion, Will save and half damage, and none reduces Dexterity on a save. A lower tier does less damage and a smaller Dexterity penalty for 30 seconds on a failed save.
- Not confirmed for KotOR II: the input route for a throw, how the release delay grows with distance, and when the grenade is taken from the pack.

## Edge cases

- A clear at the same instant as the queueing removes the use; one a tick later does not.
- A use whose cost exceeds the remaining but nonzero charges is refused. Whether any item can reach that state is Unknown.
- Once released, a grenade lands on time whatever happens to its thrower; clearing before release stops the throw.
- A charged item with an empty count never appears in a save.
- (KotOR I) Item-targeting 2, and "personal" range for scripts, never redirect a target. Whether KotOR II's scripted casts do is Unknown.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Family thresholds and occupancy | Provisional | Provisional | behaviour description; synthetic tests in suite `item_talents` |
| Effect then cost; refusal with no cost | Provisional | Provisional | behaviour description |
| A clear before a use begins removes it | Provisional | Provisional | behaviour description; synthetic tests in suite `item_talents` |
| A clear after a use begins does not cancel it | Confirmed | Provisional | original play; behaviour description; synthetic tests in suite `item_talents` |
| Worn shield is one unit parted from the stack | Provisional | Provisional | behaviour description |
| Last charge removes the item; none saved at zero | Provisional | Provisional | original saves; behaviour description |
| Merge needs equal charges and properties | Provisional | Provisional | behaviour description; synthetic test in suite `items` |
| A scripted take-off joins an equal stack in KotOR I; in KotOR II an ordinary take-off does not, a displaced or combat-round one does | Provisional | Provisional | behaviour description |
| Droid utility device lands 50 ms before the end of its cast clip; 300 ms only without model data | Provisional | Provisional | behaviour description |
| An item queued after a mid-round clear is timed from its own start | Provisional | Provisional | behaviour description |
| Timed update covers every live item, no fixed cadence; start time not saved | Provisional | Provisional | behaviour description |
| Only body armour is refused in combat; other changes queue a 1500 ms action | Provisional | Provisional | behaviour description |
| Automatic gear choice ignores shields and devices | Provisional | Provisional | behaviour description |
| Pack order of new stacks; which arrivals merge | Provisional | Provisional | behaviour description; synthetic tests in suite `pack_order` |
| A shield power can be raised by a talent request with no shield worn | Provisional | Provisional | behaviour description |
| Timed properties return by interval; off state saved | Provisional | Provisional | behaviour description |
| Grenade blast, release and impact timing, spend | Provisional | Not checked (blast numbers Provisional) | behaviour description |
| Evasion gives no damage on a successful grenade save; extra sonic tiers | Not checked | Provisional | behaviour description |
| No floor-click throw with a hostile selected | Provisional | Not checked | behaviour description |
| Item-targeting 1 is self-only in the item interface | Provisional | Provisional | behaviour description |
| Personal range counts as touch plus a size term per body; scripts are not redirected | Provisional | Personal range as touch Provisional; scripts Unknown | behaviour description |
| Size term is personal space less 0.1 m | Provisional | Provisional | behaviour description |
| Item-targeting 2 and 3 have consumers | Not applicable (2 has none) | Provisional | behaviour description |

## In Cotoroid

- Clocks, costs and stack rules: [ADR-0028](../../adr/0028-force-powers.md), amendments of 2026-12-14 to 2026-12-16, and [specs/powers.md](../../../specs/powers.md). Timed properties return at the tick their wait ends, for any item, wherever it is.
- Any charged use, not only a worn shield, parts one unit off its stack, so three shields of five charges give fifteen uses however used; the original is known only for the worn case.
- Every take-off in KotOR II joins an equal stack here, including the ordinary scripted and equipment-screen ones that do not merge in the original: [ADR-0025](../../adr/0025-items-and-inventory.md) amendment 29.
- Grenades keep a quick throw at a floor point and a blast preview, which the original lacks: [specs/items.md](../../../specs/items.md) section 15. A throw under one metre counts as one metre, a Cotoroid choice.

## Open questions

- (KotOR I) Does a use straight from an unworn stack take its whole entry with the last charge, or one unit?
- (KotOR I, KotOR II) Do uses-per-day balances ever refill?
- (KotOR I) Which model types take the 800 ms release, and what happens to the impact delay below about half a metre?
- (KotOR I) Do dialogue and cutscene scripts skip range, known-item and inventory checks for an NPC grenade throw?
- (KotOR I) What are floor-point snapping, the unseen-hostile result and the end of a blocked approach for a throw?
- (KotOR I) How far and which way does the thermal detonator's push move a creature?
- (KotOR I, KotOR II) Which player shortcuts can use or swap an unworn shield, how does scripted combat AI choose shields, and how do companions not under control replace one?
- (KotOR I) Does the player's own equipment-screen take-off merge into an equal stack?
- (KotOR I) Where does a new stack go inside a container item?
- (KotOR I, KotOR II) Where does a new stack go inside a store's stock, and is there a maximum?
- (KotOR II) Are the throw route, the release delay by distance and the moment the unit is spent as in KotOR I?
- (KotOR II) Do scripted spell and item-talent casts redirect a personal-range power or check item targeting?
- (KotOR II) What exactly do the item-targeting values 2 and 3 change in the item list and in a projectile's setup?
- (KotOR II) What are the charge values just after a take-off, and what happens with larger existing stacks on return?
