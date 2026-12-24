<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0052: Alignment costs and bands, mastery, and the class change take the described values

- **Title:** Force costs and alignment bands take the researched values, the player gains mastery at the ends of the scale, and `AddMultiClass` inserts the class at level 0 with an experience grant.
- **Status:** Accepted (2026-11-05).
- **Date:** 2026-11-05
- **Protocol:** `PROTOCOL_VERSION` **38**: `CoreEvent::AlignmentChanged`, `CharacterSheetView::mastery`, `AlignmentMastery`. Every earlier save is refused by the version.
- **Save schema:** `CreatureSheet::class_change` goes; `CreatureSheet::mastery_force` is added, left out while 0. A class list may hold a level 0 entry.
- **Amends:** ADR-0019 amendment 3 (the provisional cost and bands), ADR-0026 amendment 7 (the pending class).
- **Sources:** a behaviour description (medium confidence, unverified), community sources on the level lock (below). Nothing ported.

## Decision

1. **Cost.** `floor(A / 10)` picks a multiplier from the described table; truncated; no minimum of one. The `spells.2da` costs are 10 to 25, so no real power reaches 0.
2. **Bands.** Dark to 40, neutral 41 to 59, light from 60. The item alignment limit and the query read them; weapon bonuses against an alignment group share that check. A companion's recommended powers are dark only in the dark band.
3. **Mastery.** Exactly 100 or 0, the player, a Jedi class on the list: see `crates/cotoroid-core/src/mastery.rs`. Abilities, dice and immunity are read from the live value. Force points are stored, so `mastery_force` remembers what to take back.
4. **Class change.** The class joins at level 0, so it is the last class, and the creature gets the experience up to the first threshold strictly above what it holds, through the ordinary award. The player's award shares 80% with the party as any other.
5. **Levels stay in the last class** once a second class is listed, on the screen and for the command. The original's rule is unknown. Community sources say a Jedi does not level the old class again; no other source gives a contrary account. A one-class character's command and the screen's development flag keep their old rule.
6. **A cue.** `AlignmentChanged` is sent for the player only. The frontend shows one line above the combat strip, held until the HUD returns from a conversation. It is a **placeholder** until the original's cue is known.

## Deliberate differences from the original

- **Whole-number percent, not single-precision products**. It gives the ideal value: the same result, or one point off at a few boundaries of multipliers 0.7 and 0.9, which no player can feel and which keeps the core free of float rounding questions.
- **The screens show what is spent.** The original's description can read one higher than the debit. A number that lies by one reads as a bug here.
- **Mastery is the player's everywhere.** The described Consular maximum does not require the player; the difference needs a companion script-moved to exactly 0.
- **On leaving dark mastery current points are cut to the maximum, and every arrival gives the 50 again** (the original's rule for both is unknown).

## Consequences

- The costs reach enemies as they reach anyone (the original's eligibility rule is unknown): of 157 creature templates with Force points in the module capsules, 133 are at 50, 21 at 40 or below, 3 at 60 or above.
- A class list entry at level 0 is visible to `GetClassByPosition`; the character sheet view leaves it out until its first level.

## Amendment 1 (2026-11-11): only a Jedi's Force-power cost follows alignment; no level cap before the class change

**Status:** accepted.

- **Costs.** The consequence above (that the costs reach enemies as they reach anyone) is replaced. Only a caster with a level in a Jedi class (guardian, consular, sentinel; `CLASS_TYPE_JEDI*`, default rows 3 to 5) pays the alignment-adjusted cost. Any other creature pays the table's `forcepoints` at any alignment. `World::power_for` and everything that reads it (admission, the debit at the cast's start, the screens) follow this. Most enemy casters are Jedi-class and see no change. The test of this rule is replaced by amendment 2's.
- **Level cap.** A two-class character has one experience total and a total level cap of 20; nothing caps the first class at 8. The build already does this; no change.
- **Hashes.** A run where a non-Jedi creature casts a power with a cost away from neutral alignment changes.

## Amendment 2 (2026-11-15): the cost follows alignment for the party only

**Status:** accepted (2026-11-15; medium confidence, provisional).

- **Costs.** The alignment adjustment of a Force power's cost applies to the player and party members only, whatever their class. Any creature outside the party pays the table's `forcepoints`. This **supersedes amendment 1's Jedi-class rule**: the two behaviour descriptions disagree, and this one is the newer. `World::power_for` and everything that reads it follow this.
- **Test.** `the_party_pays_by_alignment_and_a_creature_outside_it_pays_the_table` (`crates/cotoroid-core/tests/powers.rs`); the test of amendment 1 for a non-Jedi caster is replaced.
- **Hashes.** A non-Jedi party member's cost now follows alignment, and a non-party Jedi's no longer does. Scripted runs were **not** re-run.
