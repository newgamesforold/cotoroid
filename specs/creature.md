<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Creature sheet and the player character

Implementation: `crates/cotoroid-core/src/creature.rs` (the sheet, the player spec, the class table, the world accessors), `crates/cotoroid-core/src/script/sheet.rs` (the routines), `crates/cotoroid-core/src/module.rs` (the sheets built at load), `apps/cotoroid-cli/src/module_sheet.rs` (flags and reports).
Decisions: ADR-0019 (this contract). Builds on ADR-0009, ADR-0010, ADR-0012, ADR-0017 and ADR-0018.
Tests: `crates/cotoroid-core/tests/creature_sheet.rs` (module-level, routines, dialogue gate, serde, determinism, a proptest over malformed templates) and the unit tests of `creature.rs` and `module_sheet.rs`.

Where this spec and the code differ, the code and its tests are authoritative.

## 1. References

Pinned commits (under `<lab>/tools/`, read-only; licences in `docs/UPSTREAM.md`):

| Project | Commit | Files read |
|---|---|---|
| reone (GPL-3.0-or-later) | `9417f636` | `src/libs/game/object/creature.cpp` (`loadUTC`, `loadAttributesFromUTC`), `src/libs/game/d20/attributes.cpp` (class positions and levels, default ability score), `src/libs/game/script/routine/impl/main.cpp` (the routines below) |
| xoreos (GPL-3.0-or-later) | `6774724d` | `src/engines/kotorbase/creature.cpp` (`load`, `loadAbilities`, `initAsPC`) |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/nwscript/NWScriptDefK1.ts` (the routines and their declaration comments) |

**No code was ported.** The sheet and the routines are original, written from the behaviour the references describe.

## 2. The template fields

| Sheet field | UTC / GIT label | reone | xoreos | Cotoroid |
|---|---|---|---|---|
| classes | `ClassList[].Class`, `ClassLevel` | reads, merges repeats of a class | not read | read; repeats merge; at most 3 classes (a fourth is dropped and counted); an entry without `Class`, or with a level below 1, is skipped and counted |
| abilities | `Str` `Dex` `Con` `Int` `Wis` `Cha` | read; absent scores 8 | read if present | read; absent scores 10 (D20 baseline) and is counted per label |
| hit points | `MaxHitPoints`, `HitPoints`, `CurrentHitPoints` | all three read; max returned is `MaxHitPoints` | current defaults to max, max defaults to current | max = `MaxHitPoints`, else `HitPoints`, else `CurrentHitPoints`; current defaults to max; none present is counted once. A template's current value counts no bonus: it starts at the derived maximum less `HitPoints - CurrentHitPoints` (ADR-0019 am. 5) |
| Force points | `ForcePoints`, `CurrentForce` | read | not read | max = `ForcePoints`, else `CurrentForce`; current defaults to max |
| gender | `Gender` | read | read | read, default 0 |
| race, subrace | `Race`, `SubraceIndex` | read | read | read, default 0 |
| faction | `FactionID` | read | read | read, default 0 |
| appearance | `Appearance_Type` | read | read | read, default 0 (the model resolution is the loader's, unchanged) |
| flags | `Plot`, `Min1HP` | read | `Min1HP` | read, default false |
| good/evil | `GoodEvil` | read (`utc.GoodEvil`) | not read | read, clamped to 0..=100, 50 when absent, not counted (ADR-0019 amendment 2) |

The GIT instance's field wins over the template's. A missing template (resref absent from the stack, or unreadable) gives a default sheet and is counted in `without_template`; the individual missing fields of such a sheet are not counted.

## 3. The player

`PlayerSpec` (decision 3 of ADR-0019). Resolution against the profile's `classes.2da` and `portraits.2da`. The default is a decision (2026-10-22; ADR-0019 amendment 1): **a female human scout**.

1. No class given: the `classes.2da` row whose `label` is the game's `GameTraits::default_player_class_label` (`scout` in KotOR I; `jediguardian` in KotOR II, provisional; ADR-0064 amendment 4; ASCII case-insensitive; by label, not by row number), level 1. If no row has the label, the first row with `playerclass` nonzero stands in and `player_class_fallback` is set (a header note is printed). If there is none either (or no table) the class list is empty and `player_without_class` is set.
2. A row must exist in the table when a table exists; a label must match a `label` cell, ignoring case; a level is 1 to 32,767; at most 3 distinct classes; repeats merge. Otherwise `ModuleError::Player`.
3. Abilities: the spec's, else the first class's `str`..`cha` cells, else 10 each with `player_default_abilities` set.
4. Hit points: sum over classes of `level * (hitdie + floor((con - 10) / 2))`, current = maximum. Force points 0. Gender `GENDER_FEMALE` (1) unless the spec sets it; race `RACIAL_TYPE_HUMAN` (6; the race has no flag).
5. **Appearance.** An explicit `appearance` is used as given. Otherwise `PortraitTable::player_appearance(gender, column)` picks the first row of `portraits.2da`, in table order, with `forpc` nonzero, `sex` equal to the sheet's gender and a readable value in the column; the column comes from the **first** class's label (`PortraitColumn::for_class_label`): `appearance_s` for `scoundrel` and `jediconsular`, `appearance_l` for `soldier` and `jediguardian`, `appearancenumber` for every other label or no class. The pick is stored in the sheet's `appearance` and gives the player's descriptor its model and head by the creature resolution (`modela`, `race`, `normalhead` / `backuphead`). No matching row, or no `portraits.2da`: no appearance, no model, a flag in the report and a header note. The same pick runs for an explicit `--pc-class` or `--pc-gender` without `--pc-appearance`.

6. **Creation fields** (ADR-0044). `name` (`{first, last}`; on the sheet as `name`, answered by `GetName` and the `<FullName>`, `<FirstName>`, `<LastName>` tokens), `portrait` (a `portraits.2da` row; without `appearance` the body is that row's cell in the column of item 5, instead of the first matching row), `feats` (picked feats) and `creation` (made by the creator and checked). Each is left out of the header while unset.
7. **Level-1 picks** (a decision). A sheet built from its spec (not carried across a module change, not restored) gets, after its granted feats, the first class's level-1 picks: skills, if the spec names none, by the template (`auto_skill_picks_template`: `<code>_reco` order with unranked skills last, each to its cap of 4 for a class skill and 2 for a cross-class one, within `max(1, skillpointbase / 2 + Int mod) × 4` points); feats, if the spec names none, by the recommended policy (`<code>_recom`) for the level-1 `featgain` picks. Named skills or feats win. Unspent points and picks stay in `progression`. The picks are in the sheet, not in the header. `effects::progression::fill_player_sheet` does it; the creation query (`creation::creation_view`) calls the same function, so its preview is the built player.

The header line is `PlayerSpec::header()`: serde JSON, field order fixed, `null` for absent options. It holds what was asked for, so the default spec's line does not change when the defaults do; the notes of `SheetReport::header_notes()` follow it.

### 3.1 The character-creation appearance: reference survey

Where the original's character creation gets a player body (gender and class give a `portraits.2da` row; the row gives three `appearance.2da` rows, one per build):

| Project | Where | What it does |
|---|---|---|
| reone `9417f636` | `src/libs/game/gui/chargen/classselect.cpp` (`getPCPortraitsByGender`, `getRandomCharacterAppearance`), `src/libs/game/portraits.cpp` | keeps the rows with `forpc` set and `sex` equal to the gender (female 1, male 0); picks one at random; takes `appearance_s` for scoundrel and Jedi consular, `appearance_l` for soldier and Jedi guardian, `appearancenumber` otherwise |
| KotOR.js `002dfe03` | `src/game/CharGenClasses.ts`, `src/managers/CharGenManager.ts` | a hand-written list of fifteen appearance rows per gender and class; the same three builds per portrait (scoundrel, scout, soldier in the order of the three columns); the first entry of each list is the first row of its sex in table order |
| xoreos `6774724d` | `src/engines/kotor/gui/chargen/chargeninfo.cpp` | a random face (0 to 5) and skin (0 to 3) per class and gender, turned into a portrait name; the appearance columns are not read |

reone and KotOR.js agree on the column per class and on the sex values; they differ on which row (random or listed). Cotoroid takes the first matching row in table order. A test pins the per-class column, the sex filter and the first-row rule on synthetic tables (`the_appearance_pick_covers_every_class_and_gender`). The column rule is the one place the engine names class labels for the pick; the 2DAs do not carry it. It is data about the character-creation screen, not story.
## 4. Routines

Positions are 1-based. "Not a creature" is a door, the module or area, a stale handle or `OBJECT_INVALID`.

| Routine | Answer | K1CP call sites | Notes |
|---|---|---|---|
| `GetLevelByClass(class, creature)` | levels held in `class`; 0 if none or not a creature | 1,821 | |
| `GetClassByPosition(pos, creature)` | the class at `pos`; `CLASS_TYPE_INVALID` outside 1..=len or not a creature | 9 | positions 0, 4 and negative are out of range |
| `GetLevelByPosition(pos, creature)` | the levels at `pos`; 0 outside | 51 | |
| `GetHitDice(creature)` | sum of the levels | 1,971 | |
| `GetAbilityScore(creature, ability)` | the **base** score; 0 for an ability outside 0..=5 or not a creature | 22 | effective values are a documented gap |
| `GetCurrentHitPoints`, `GetMaxHitPoints` | the stored values; 0 if not a creature | 2,645; 1,190 | doors and placeables have hit points in their templates; not read yet |
| `GetCurrentForcePoints`, `GetMaxForcePoints` | the stored values | 38; 27 | |
| `GetIsDead(creature)` | max > 0 and current <= 0; a creature without hit-point data is alive; not a creature: TRUE | 2,342 | |
| `GetGender`, `GetRacialType`, `GetSubRace` | the stored row; not a creature: `GENDER_NONE`, `RACIAL_TYPE_INVALID`, 0 | 1,643; 5,944; 525 | |
| `GetStandardFaction(obj)` | the faction row; not a creature: `INVALID_STANDARD_FACTION` | 1,248 | |
| `ChangeToStandardFaction(creature, faction)` | sets the faction row; not the player, not a negative value | 859 | |
| `GetPlotFlag`, `SetPlotFlag`, `GetMinOneHP`, `SetMinOneHP` | the sheet's flag for a creature; the script object's flag for every other object | 8; 103; 1; 88 | moved from `ObjState` |
| `GetGoodEvilValue`, `SetGoodEvilValue`, `AdjustAlignment` | 0 (evil) to 100 (good), -1 for a non-creature; light adds, dark subtracts, neutral moves towards 50 and stops there; clamped (ADR-0019 amendment 2) | 77; 0; 70 | saved only when not 50 |

The interface constants come from the profile's registry by name; the fallbacks (255, 8, 4, -1) apply only when scripts are off.

### Where the references disagree

| Topic | reone | xoreos | KotOR.js | Cotoroid | Notes |
|---|---|---|---|---|---|
| Class position range | any position within the class list | — | 1, 2 or 3 | 1 to 3 (a class list never has more) | — |
| `GetIsDead` on a non-creature | throws | — | TRUE | TRUE | |
| `GetAbilityScore` | the base score | — | the effective score | the base score | |
| `ChangeToStandardFaction` | not implemented | — | sets the faction object | sets the faction id, not on the player | |
| Default ability score | 8 | — | — | 10 | — |
| Player hit points | — | 1 (`initAsPC`) | — | full die plus Constitution modifier per level | |

## 5. What is not here

- Effective (derived) values: effects, feats, equipment, defence, attack bonus, saves (ADR-0019 decision 6).
- Plot XP (`GivePlotXP` is still counted only). Experience and level-up are section 8.
- Hit points of doors and placeables; `GetIsEnemy` and the reputation table (`GetFactionEqual`).
- Party members other than the leader (the party system) and their sheets from a save.
- A Force-point formula.

## 6. Saved state

`World::creature_sheets()` and `World::restore_sheets()` (ADR-0019 decision 7). The sheets are not in the snapshot or the events. The player's `origin` carries its spec.

## 7. Follow-ups named by the ADR

- When the core gets the rules tables, replace the two copies of rules arithmetic (`AbilityScores::constitution_modifier` and the hit-point sum in `PlayerSpec::build`) by calls, and add a conformance test that compares them with `cotoroid-rules` on the same tables. **Done** (ADR-0022 decision 1): both are calls into `cotoroid-rules`; the test is `the_player_sheet_agrees_with_the_rules_tables` (`crates/cotoroid-core/tests/combat.rs`).
- The crate that reads a save into a world maps `ClassLevel` to `(class, level)` and fills the rest of the sheet from the creature struct with `from_utc`.

## 8. Level-up (ADR-0026 amendment 1, protocol v10)

Implementation: `crates/cotoroid-rules/src/levelup.rs` (the gain, the pick checks and the automatic policy, pure), `crates/cotoroid-core/src/levelup.rs` (pending, the command, the policy phase, the seams), `crates/cotoroid-core/src/script/levelup_routines.rs` (`ShowLevelUpGUI`), `crates/cotoroid-core/src/effects/progression.rs` (the unspent fields), `apps/cotoroid-cli/src/module_levelup.rs` (flags and report).
Decisions: ADR-0026 amendment 1.
Tests: `crates/cotoroid-rules/tests/levelup.rs` (hand computations from the synthetic tables, a proptest of the policy), `crates/cotoroid-core/tests/levelup.rs` (the command, refusals, the policy, content routines afterwards, serde), `crates/cotoroid-core/tests/levelup_props.rs` (random command sequences), the unit test of `module_levelup.rs`, and the protocol round trip `level_up_types_round_trip_without_floats`.

### 8.1 References

None of the three pinned reference engines levels a character: reone's character creation spends the level-1 skill points (`CharGenSkills::reset`, section 4 of `specs/rules-data.md`); KotOR.js `CreatureClass` reads `featgain` and `classpowergain` into arrays no code consumes; xoreos has no rules layer. **No code was ported.** The arithmetic is `cotoroid-rules'` (`calc.rs`), so the player builder and a level taken give the same hit points.

### 8.2 Pending

`World::pending_level(creature)` is `Some(level)` when the creature has a class and `exptable.2da` gives its experience a level above its hit dice; computed on every read, never stored. `ExperienceChanged.level_pending` is the same test at the moment the experience changes (it also holds for a creature without a class, which cannot level).

### 8.3 The gain of one level

`RulesTables::level_gain(levels, class, con_modifier, int_modifier)`; the Constitution and Intelligence modifiers are the sheet's **base** scores'.

| Part | Rule | Notes |
|---|---|---|
| Hit points | `hitdie + base Constitution modifier`; the sheet's gain is at least 1; maximum and current both rise by it | |
| Force points | `forcedie` (0 for a class without one); maximum and current both rise | |
| Attack bonus, saves | new minus old class table row, summed over the class list (reported only; the derived view reads the class list) | — |
| Feats granted | feats with `<code>_list` 3 and `<code>_granted` equal to the new class level | |
| Feat picks | `featgain` row `class level - 1`: `<code>_reg`, `<code>_bon` | |
| Skill points | KotOR I: `max(1, (skillpointbase + Intelligence modifier) / 2)`. KotOR II: `max(1, skillpointbase + Intelligence modifier)` (ADR-0026 amendment 53) | |
| Power picks | `classpowergain` row `class level - 1`, column `spellgaintable` | |

A class whose attack or saving-throw table does not reach the new class level is `LevelOutOfRange`; the world checks the level cap first (`AtLevelCap`).

### 8.4 The command, the choices and the refusals

`CoreCommand::LevelUp { actor, choices: LevelUpChoices }` (protocol v10): immediate in phase 1, paused-admissible, no command class, result `Accepted { action: None }`, event `LevelGained` (after the results, with the item events). Refusals (`RejectReason::CannotLevelUp`), in check order after the party check: `NotACreature`, `Dead`, `NoRules`, `AtLevelCap`, `NoPendingLevel`, `BadClass`, `BadSkill`, `NotEnoughSkillPoints`, `BadFeat`, `BadPower`. A refusal changes nothing (a proptest checks it).

`LevelUpChoices` (every field optional in JSON): `class` (a `classes.2da` row; default the last class of the list), `skills` (`[[skill row, ranks], ...]`), `feats` (rows), `powers` (rows), `fill_automatic` (spend the rest by the policy).

- **Class.** An existing class always; a new one needs `playerclass` and a free class slot (three at most). No experience penalty.
- **Skills.** Trainable: a class skill of the class, or `allclassescanuse`. A rank costs 1 (class skill) or 2; in KotOR II a class skill of any class held, or of a feat held before the level, costs 1 (ADR-0026 amendment 53). The cap is `new level + 3` for a class skill, half of it (rounded down) otherwise. Points: unspent + this level's.
- **Feats.** A named feat takes a regular pick when it is listed for regular picks (`<code>_list` 0 or 1) and one is left, else a bonus pick (1 or 2). Not held (this level's automatic grants count as held). Prerequisites: `mincharlevel` (the level reached), `prereqfeat1/2`, one of `orreqfeat0..4`, a rank in `reqskill`, the ability and attack minimums. All but the level read the values from before this level: ranks, feats picked and skills bought in the level, and the attack bonus the level gives, unlock nothing until the next level; the command and the options query share `LevelBase::pick_state`.
- **Powers.** `spells.usertype == 1`, not known, the level gate of the column the lowercase class label ends with (a negative level: never offered; KotOR I's table has none), `masterspell` known, `prerequisites` (`_`-joined rows) known. A **conversation power** (a power whose `range` cell is blank: no target, the persuasion powers a conversation checks; in the game's tables 2 of the 44, Affect Mind and Dominate Mind) is offered to and accepted for the player character only, since only the player speaks in conversations; companions never pick one, by hand or automatically (decision 2026-11-29).
- **Unspent** points and picks stay in `progression` (`skill_points`, `feat_picks`, `power_picks`) and add to the next level's.

In the game's tables (counts only): `feat.2da` has 125 rows with `<code>_list` values 0, 1, 3, 4 (no 2); `spells.2da` has 132 rows, 44 with `usertype` 1 (the other values are 2 ×16, 4 ×65, -2 ×7); the three level columns `guardian`, `consular` and `sentinel` have the same distribution of values (0, 6, 9, 12, 15 or 18 over the 44 powers); 17 of the 44 powers have no `prerequisites`, 27 name one or two spells joined by `_`; `masterspell` is blank for all 44.

### 8.5 The automatic policy

`LevelUpPolicy::Automatic` (a run setting, `module run --level-up auto`): at the end of every tick (after the script phase), each of `World::level_up_subjects()` (the player; the party code adds its members) takes its pending levels one after another in `default_class` (the last class), with `fill_automatic` set. The picks are the **recommended** ones (`RulesTables::auto_*_recommended`, ADR-0027 amendment 4), for the player as for every party member since ADR-0026 amendment 25; the level-up screen's auto-fill follows the same picks:

Since ADR-0026 amendment 26, a class with Cotoroid's advice (`RulesTables::auto_*_advised`, `crates/cotoroid-rules/src/advice.rs`; Soldier, Scout, Scoundrel and the three Jedi) follows the advice first, and the columns below only where the advice does not reach. The droid classes keep the columns.

1. **Skills:** advised classes fill each skill to its cap in the advised order before the next (the player's order puts Persuade first); unlisted skills come after. Otherwise: the `<code>_reco` column of `skills`, the lowest ranks first, one rank a pass, class skills at their cost.
2. **Feats:** advised classes take the first listed feat the pick may take, else the column order below. Otherwise: for each regular pick then each bonus pick, the feat with the lowest `<code>_recom` rank that the class may take and whose prerequisites hold (a feat picked earlier counts as held), then feats with no rank in table order.
3. **Powers:** advised classes take the first listed learnable power (light or dark list), else the column order. Otherwise: for each pick, the learnable power with the lowest `light_recom` (any band but dark) or `dark_recom`, then the unranked ones in table order.
4. **Ability point:** the class's primary ability.

Deterministic, no random number. What cannot be spent stays unspent. The earlier table-order picks (lowest legal row first) gave a Jedi Guardian heavy armour and Cautious before Weapon Specialisation; they are gone.

### 8.6 Who levels; what content sees

The command needs the actor to be in the party (`NotInParty` otherwise); the policy levels `level_up_subjects()`. **Seam for the party:** add the members to that function. Content sees the new level through the existing routines (`GetHitDice`, `GetLevelByClass`, `GetMaxHitPoints`, `GetMaxForcePoints`, `GetHasFeat`, `GetSkillRank`, the saves, `GetAC`). `ShowLevelUpGUI()` answers TRUE exactly when the player has a pending level.

### 8.7 Force powers: the known-powers store

Powers taken at level-up are written with `World::grant_level_up_powers(creature, &[rows])` and read with `World::known_level_up_powers(creature)`; they are thin wrappers over the known-powers store of ADR-0028 (`World::learn_power` and `World::known_powers`), so there is one `progression.powers` list, shared with the template's class lists and the player spec, and `GetHasSpell` and the casts see a power taken at level-up.

### 8.8 Multiclass

Up to three classes; `LevelUp` with `class` set to a row the creature does not hold adds it at class level 1 and grants that class's level-1 feats. Jedi training is such a class entry in the game's tables (the Jedi classes' automatic feats are keyed by class level); `AddMultiClass` is what triggers it (section 9).

### 8.9 Run flags

`module run ... --level-up auto` (the policy), `--level-up TICK:FILE[@ACTOR]` (a `LevelUp` of the player, or of the party member ACTOR (`#N` or a tag, found at that tick), at that tick; `auto` also covers members, with the recommended picks; FILE is `LevelUpChoices` JSON; repeatable), `--force-xp TICK:AMOUNT` (**test-only**: experience at the start of that tick). The report prints one line per level taken, the counters, the player before and after and its derived view. `saves load --all` prints the started saves whose player has a pending level. The Godot headless adapter has no level-up flags yet.

### 8.10 Saved state

The four new `progression` fields (`skill_points`, `feat_picks`, `power_picks`, `powers`) are in the sheet's serde shape with defaults. The policy, the counters and the forced experience are run settings and are not saved.

## 9. Alignment and the class change (ADR-0019 amendment 3, ADR-0026 amendment 7)

Implementation: `crates/cotoroid-core/src/alignment.rs` (shifts, bands, the power cost), `script/sheet.rs` (`GetGoodEvilValue`, `SetGoodEvilValue`, `AdjustAlignment`, `GetAlignmentGoodEvil`), `script/levelup_routines.rs` (`AddMultiClass`), `levelup.rs` (`add_multi_class`, `default_class`, the class check). Tests: `crates/cotoroid-core/tests/mechanics_68a.rs`.

- **Alignment:** 0 dark to 100 light, 50 neutral. Bands: dark to 40, neutral 41 to 59, light from 60. The cost of a Force power by alignment: `specs/powers.md` section 10.
- **Class change:** `AddMultiClass` puts the class on the list at class level 0 and gives the experience up to the first threshold above what the creature holds, by the ordinary award (the player's is shared). A class already on the list changes nothing. Once two classes are listed, levels go in the last class only. Two classes: the attack bonus, saves and hit dice sum over the list; Force points come from each class's Force die at its levels. ADR-0052.
- **Mastery** (`crates/cotoroid-core/src/mastery.rs`): the player, alignment exactly 100 or 0, a Jedi class on the list. Light: Guardian +3 Strength, Consular +3 Charisma, Sentinel +3 Constitution. Dark: Guardian +1d8 on a weapon hit, Consular +50 maximum and current Force points, Sentinel poison immunity. `CreatureSheet::mastery_force` is what it added to the maximum; leaving takes it back and cuts current points to fit.
- **Cue:** `CoreEvent::AlignmentChanged` for the player, shown as one placeholder line.

## 10. Survival (ADR-0027 amendment 8)

`GetIsDead` (section 4) is unchanged: a party member that reaches 0 hit points is dead until the party's fight is over, then gets up with 1 hit point (`specs/party.md` section 15). A creature outside the party that dies stays dead. The player's death runs `Mod_OnPlrDeath`; `World::last_player_died()` records who. Saved state: `SurvivalState` (`no_rest`, `last_player_died`), each left out of a checkpoint while at its default (ADR-0031 amendment 22).

## 11. KotOR II prestige classes and level-up grants (medium confidence)

Implementation: `crates/cotoroid-core/src/prestige.rs` (the grants), `levelup.rs` (`join_class`, `multiclass_experience`, `level_base`), `creature.rs` (`overwrite_second_class`), `crates/cotoroid-rules/src/levelup.rs` (the `usertype` set and the level column), `crates/cotoroid-resources/src/game.rs` (the data, `specs/games.md`). Tests: `crates/cotoroid-core/tests/prestige.rs`, `prestige.rs` unit tests, `crates/cotoroid-rules/tests/prestige.rs`. KotOR I is unchanged: every difference is a `GameTraits` field that is empty or false for it.

| Id | Rule | Where | Status |
|---|---|---|---|
| 1 | The engine checks no level, alignment, influence or plot flag in `AddMultiClass`; promotion is a conversation's and a script's business. Only a row a character can take (`playerclass`) is accepted. | `levelup.rs` `check_class_change` | Built (already so) |
| 2 | A creature that holds two classes gets the new class in slot 1 at class level 0 (slot 0 stays), where KotOR I refuses (`TooManyClasses`). Then the experience: `exptable[hit dice] - experience` (hit dice after the change; the table row of level hit dice + 1), only when positive, by the ordinary award (the player's is shared with the party; a member's is its own, and the automatic policy or the level-up screen takes the level). KotOR I keeps the first threshold above the experience held. A class already on the list changes nothing. Traits `multiclass_overwrites_second_slot`, `multiclass_xp_from_hit_dice`. | `levelup.rs`, `creature.rs` | Built. No delta is known for a negative value; none is given (no experience is taken). A repeat of a held class is not an overwrite here (the original's rule is unknown) |
| 3 | `classes.2da` of KotOR II has no `effcrlvl01..20` columns; nothing reads them. The Force die is the `forcedie` of the class row of each level taken; a level in a class with a die gives the die plus the base Wisdom modifier (the sheet maximum is `derived.rs`'s, ADR-0026 am. 2). | `rules` `level_gain` | Built (already so). Charisma does not count in KotOR II (measured) |
| 4 | Power picks per level are the cell of the power-gain table column the class row names (`spellgaintable`), not a fixed name. A power is offered when its `usertype` is in the game's set (KotOR I: 1; KotOR II: 1 and 5), the class's level column of `spells.2da` is not negative and at most the total hit dice after the level, and every prerequisite is known. The column is the end of the class label unless the game names one (KotOR II: the weapon master, `weapmstr`). Alignment never blocks a manual pick; the automatic and recommended picks put the dark list first at alignment 40 or below and the light list first above it, the neutral powers after (`fill_policy`, already so). Traits `force_power_user_types`, `power_level_columns`. | `rules` `power_learnable`, `power_level_column` | Built. The `weapmstr` mapping is a column name taken from a behaviour description; if the table lacks it the label rule applies |
| 5 | On a level in a spellcaster class, every class held with a milestone at its class level grants its listed powers outright (no pick; known at once; the level's `powers` event field lists them with the picks); the milestone levels and powers come from the class tables, and the weapon master has none. The base Jedi classes grant the form powers at total Force-user levels 11 to 14. Data: `class_power_grants`, `form_grant_classes`, `form_grants`. | `prestige.rs` `milestone_powers` | Built. **Provisional:** which form comes at which of the four levels (the four forms and the four levels are known only in order) |
| 6 | Feat picks per level are `featgain.2da` `<tag>_REG` and `<tag>_BON`; the lists and automatic grants are `feat.2da` `<tag>_list` and `<tag>_granted` of the class's `featstable` tag (already so; the prestige tags resolve through the class row). The feats 212 to 219 (the Unarmed Specialist line) compare their granted level with the sum of the levels in the Force-user classes (3 to 5, 11 to 16), in the level-up options and in the level taken alike. Data: `force_user_classes`, `force_user_level_feats`. | `prestige.rs` `granted_feats` | Built |
| 7 | The companion drift tier by prestige level is the influence agent's (`level_by_class` is readable). | `creature.rs` | Not built here |
| 8 | Live-play verification of promotion, the overwrite, the level-up grants, the alignment order and the aura tiers on the target build. | | Open (UNKNOWN) |

Saved state: no new field; a creature's class list is as before (a list of two). A save of a K2 creature whose levels were taken before this change keeps the grants it got then; no repair at restore.

## 12. KotOR II creature balance, hit points and Force points (measured in original saves, 2026-12-12)

**Evidence.** Original KotOR II saves made with TSLRCM (sources in section 12.5 of `specs/saves.md`). The original writes its computed maximums and bases for every creature, so the formulas were fitted against the files and the content's own tables, then checked by loading every save (`saves load --all`, the comparison of `specs/saves.md` 12.5). Attack and damage do not show in a save: those two came from community measurements, confirmed by behaviour descriptions (KotOR II 1.0.2): the [StrategyWiki autobalance page](https://strategywiki.org/wiki/Star_Wars_Knights_of_the_Old_Republic_II:_The_Sith_Lords/Autobalance) and the [DeadlyStream character stat guide](https://deadlystream.com/topic/5540-character-stat-guide/).

`p` is the level the main character's experience reaches when the creature is met. The multipliers are the cells of `autobalance.2da` at the creature's set (the template's `MultiplierSet`; rule 15 when it has none), read as 32-bit floats and held exactly in integers; every product is cut towards zero.

| Id | Rule | Where | Status |
|---|---|---|---|
| 1 | Base hit points × `max(1, 1 + cut(vpmult·(p−2)))`; defence + `cut(armormult·p)`; each saving throw + `cut(savemult·p)`; effective level = class levels + `cut(levelmult·p) − 1`, at least 0. The effective level counts for Constitution, Toughness, the Wisdom part of the Force points and power DCs. The `ForcePoints` base does not grow. | `rules` `tables/autobalance.rs`; `creature.rs` `settle_balance`; `derive.rs` | Built. Fits: hit points 298 of 299 (the miss is a tag two creatures share), defence and each save 147 of 147, level 351 of 351 |
| 2 | Attack + `cut(tohitmult·p)`, once, in the base attack bonus of every roll (melee, ranged, off hand, unarmed). | `rules` `derive.rs` | Built; medium confidence |
| 3 | The weapon's rolled dice count `1 + cut(damagemult·(p−1))` times, natural weapons and criticals too. Bonuses, sneak attack, item dice, grenades and powers are not multiplied. | `combat/weapon.rs`, `resolve.rs` | Built; medium confidence. The percentage on two-weapon totals changes nothing in ordinary play (v0.3.0), so it is not built |
| 4 | `p` is fixed when the creature is met (`PCLevelAtSpawn` in the save) and does not follow later levels. It is the level the experience reaches, whether or not the player has taken it. | `creature.rs` `balance_level` | Built |
| 5 | The main character and party members are not balanced. A balanced creature that joins keeps its set and the level it was met at, has its template's values while a member, and is balanced again when it leaves. | `creature.rs` `suspend_balance`, `party/ops.rs`, `party/carry.rs` | Built; medium confidence |
| 6 | `GetHitDice` returns the balanced level, at least 1, and the DC of the creature's powers uses it. `GetLevelByClass`, `GetLevelByPosition` and `GetCasterLevel` return the template's class levels. | `script/sheet.rs`, `script/power_routines.rs`, `powers/mod.rs` | Built; medium confidence. Whether sleep-like level limits use it is unknown |
| 7 | Maximum Force points = `ForcePoints` + 40 (Force Sensitive) + Wisdom modifier × effective level + `BonusForcePoints`. Every character level counts, not only the Jedi ones; Charisma adds nothing. The main character's first level gives neither a die nor Wisdom. A creature with no Force class has none; its template's base waits for its first Force level. KotOR I is unchanged. | `derived.rs`, `creature.rs`, `levelup.rs` | Built; fits 141 of 141 |
| 8 | Feat 206 (War Veteran) gives 25 hit points. | `effects/rules.rs`, `GameTraits::hit_point_feats` | Built; seen on every saved Exile |
| 9 | The main character also gets the `<class>_pc_granted` feats, and 206 from creation. A companion gets neither. | `effects/progression.rs`, `rules` `calc.rs` | Built |
| 10 | Mastery by family: each family (the Guardian, Sentinel and Consular lines, each with its two prestige classes) gives a light-side or dark-side bonus from the game's class texts. Every family on the class list counts once. | `mastery.rs` `masteries_of`, `GameTraits::{mastery_families, light_consular_ability, dark_sentinel_dexterity}` | Built; medium confidence (the amounts rest on the game's texts). Original saves confirm Sentinel with Weapon Master, and Constitution on a light Sentinel; v1.0.0 says so too. Two classes of one family count once, but the Guardian family's die is rolled once for each of its classes (v1.0.0, ADR-0026 amendment 49) |
| 12 | A balanced creature's kill pays the `xptable` column of the level it was met at plus `crmod`, at least 0; the template's `ChallengeRating` plays no part. | `effects/kill_xp.rs`, `rules` `tables/autobalance.rs` | Built; exact in original saves, the template's rating in none |
| 13 | Feat 202 (Mentor) of a party member: the player earns 3, 5 or 7 per cent more experience from the holder's levels 1, 7 and 13, to the nearest point. | `effects/saves.rs` `earn_experience`, `GameTraits::experience_feats` | Built; the rounding and the order with the party's share are **provisional** |
| 14 | Feats 95, 224 and 225 (Wookiee Toughness): 2, 3 or 4 hit points a level, the highest alone. | `effects/rules.rs`, `GameTraits::wookiee_toughness_tiers` | Built; the first seen in original saves, the others medium confidence |
| 15 | A template with no `MultiplierSet` field is of set 3. One that says 0 is not balanced. A creature with no template at all is not balanced either (a choice: not seen). | `creature.rs` `from_utc`, `settle_balance`; `GameTraits::absent_multiplier_set` | Built. In original saves every creature of such a template is stored with set 3, with the hit points set 3 gives, and every creature whose template says 0 is stored with 0 |

**Companions and mastery.** In KotOR II companions hold mastery like the player (`GameTraits::companions_hold_mastery`, since 2026-12-13, ADR-0026 amendment 45). The Constitution a light Sentinel gets gives no hit points: every Jedi companion at alignment 100 in original saves carries the mastery effect (type 108).

**Settled.** The bonus ends with the mastery and is not stacked by loads, as built. An earlier assumption was that the ability bonus of mastery stays after the character leaves the end of the scale, and that each load adds it again. Original saves do not show that (measured 2026-12-13). The mastery mark (effect type 108) is on every light character with a Jedi class, once each, and on no other. A separate +3 ability effect is stored in original saves, never twice on one character and never away from 100: Strength and Constitution on the player as Sentinel with Weapon Master, Constitution on a Sentinel companion. It comes and goes in a run of saves while the character stays at 100. No Guardian or Consular companion has one in a save. No save holds a dark character.

**Open.** The encounter budget.

**Saved state.** `CreatureSheet::{balance, forceless_first_level, dormant_force}`, each left out at its default, so KotOR I's saves and hashes are unchanged and no migration is needed. A KotOR II Cotoroid save made before this keeps its creatures as they were met; nothing is repaired at restore.

**Tests.** `cotoroid-core` `k2_balance::`, `k2_forms::master_sense_adds_no_force_points_in_either_game`, unit tests in `derived.rs` and `resolve.rs`; `cotoroid-rules` `tables/autobalance.rs`.
