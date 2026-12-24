<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Rules data (`cotoroid-rules`)

Implementation: `crates/cotoroid-rules/src/` (`lib.rs` exports, `load.rs` table loading and cross-checks, `sheet.rs` table sources and typed cell access, `cell.rs` cell parsing, `calc.rs` the pure formulas, `dice.rs` dice, `error.rs` errors and findings, `ids.rs` row ids, `tables/*.rs` one typed module per table, `testing.rs` the synthetic table set).
Tests: `crates/cotoroid-rules/tests/load.rs`, `formulas.rs`, `dice.rs`, `props.rs`; unit tests in `src/cell.rs` and `src/dice.rs`.
Decisions that bind this crate: ADR-0006 (determinism and float policy), ADR-0007 (resource precedence, used to resolve tables).

This file specifies which 2DA tables drive which rule, the columns and value conventions the loader reads, the D20 formulas as the reference engines apply them, and every place where the sources disagree or are silent. **Structure only:** it contains no table contents, no row labels from the game and no game numbers. Every worked number in the tests comes from the synthetic tables in `testing.rs`.

The crate has no knowledge of what any row means (AGENTS.md rule 7). `ClassId(n)` is row `n` of `classes`; "soldier" or "Jedi Guardian" never appear in Rust. Names the engine's scripts use (`CLASS_TYPE_*`, `FEAT_*`) belong to the engine-action registry, not here.

## 1. References

Pinned commits (all under `<lab>/tools/`, read-only; licences in `docs/UPSTREAM.md`):

| Project | Commit | Files and functions read |
|---|---|---|
| xoreos (GPL-3.0-or-later) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/engines/kotorbase/creatureinfo.cpp` (`CreatureInfo::getAbilityModifier`), `creature.cpp` (`Creature::executeAttack`, `computeWeaponDamage`, `getPartModels`), `item.cpp` (`Item::load`), `types.h` |
| reone (GPL-3.0-or-later) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/game/d20/class.cpp` (`CreatureClass::load`, `loadClassSkills`, `loadSavingThrows`, `loadAttackBonuses`, `getAttackBonus`, `getSavingThrows`), `d20/attributes.cpp` (`getAbilityModifier`, `getDefense`, `getAggregateAttackBonus`, `getAggregateSavingThrows`), `d20/feats.cpp`, `d20/spells.cpp`, `gui/chargen/skills.cpp` (`CharGenSkills::reset`, `canIncreaseSkill`, `getPointCost`), `gui/chargen.cpp` (`updateAttributes`), `object/creature.cpp` (`getAttackBonus`, `getWeaponDamage`, `loadUTC`), `object/item.cpp` (`Item::load`), `combat.cpp` (`determineAttackResult`, `applyAttackResult`, `getDamageEffects`), `src/libs/resource/parser/2da/appearance.cpp`, `src/libs/resource/2da.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/combat/CreatureClass.ts` (`apply2DA`, `getBaseAttackBonus`, `getACBonus`, `isFeatAvailable`, `getFeatStatus`, `getFeatGrantedLevel`), `src/engine/rules/{SWAttackBonus,SWSavingThrow,SWFeatGain,SWSpellGain,SWEXPTable,SWXPTableEntry,SWBaseItem,SWCreatureSize,SWCreatureAppearance,SWRace}.ts`, `src/module/ModuleCreature.ts` (`getAC`, `getBaseAttackBonus`, `canLevelUp`, `getEffectiveLevel`, `autoLevelUp`, `getMainClass`), `src/module/ModuleItem.ts` (`getCriticalThreatRangeMin`), `src/combat/CombatRound.ts` (`GetMod`, `isCritical`), `src/combat/CombatAttackData.ts`, `src/game/kotor/menu/CharGenFeats.ts` (`addGrantedFeats`, `buildFeatList`), `src/game/kotor/menu/CharGenQuickOrCustom.ts`, `src/managers/CharGenManager.ts` (`getMaxSkillPoints`), `src/talents/{TalentFeat,TalentSpell}.ts`, `src/enums/combat/{WeaponType,WeaponSize,WeaponWield}.ts`, `src/resource/TwoDAObject.ts` (`normalizeValue`) |
| PyKotor (licence unclear; oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | Not read for this spec. Nothing here depends on it, and its code is never ported. |

**What each source does and does not contain**

* **xoreos** has no D20 rules layer for KotOR. Its `kotorbase` engine reads a creature's class levels, ability scores and skill ranks from the creature's GFF (not from `classes`/`exptable`/`feat`/`skills`/`featgain`/`acbonus`), and from `baseitems` only `equipableslots`, `itemclass`, `weaponwield`, `rangedweapon`, `maxattackrange` (as float), `numdice` and `dietoroll`. Its appearance code reads model columns only. It is the source for the ability-modifier arithmetic and for the damage-dice loop; for nothing else here. Its `nwn`/`nwn2` code reads `classes.2da`-style tables but is a different game and was not used.
* **reone** implements per-class BAB, saves, class skills, hit die, skill point base, a simplified defence, level-1 chargen skill points, and a basic attack/critical loop. It does not read `exptable`, `featgain`, `classpowergain`, `acbonus`, `racialtypes` (only the creature's `Race` field), `creaturesize`, `xptable`, or the `_list/_granted` columns of `feat`; `feat` and `spells` are read for presentation (name, icon, prerequisites, pips).
* **KotOR.js** reads the widest set of tables (`classes`, the attack/save tables, `featgain`, `classpowergain`, `acbonus`, `exptable`, `xptable`, `feat`, `skills`, `baseitems`, `appearance`, `racialtypes`, `creaturesize`, `spells`), but several are loaded and never consumed (see 4.7, 4.8), its character creation menu is incomplete (the source hides the custom-character button with a comment saying so), and some code is evidently provisional (4.5, 4.9).
* None of the three states a Force point formula, a skill rank cap beyond level 1, a hit point rule for level 1 versus later levels, or the level cap.

**No code was ported.** The crate is an original implementation from the column names and behaviours the three references describe, and from synthetic tests. `docs/THIRD_PARTY.md` therefore has no entry for it.

Claims below about source behaviour were each checked by reading the function named. The spec was first written without access to game content; section 11 records what a local run on both profiles showed about structure (counts and conventions only), and the open items in section 9 say which of them it settled.

## 2. Conventions common to all tables

| Convention | Behaviour |
|---|---|
| Table source | `TableSource::fetch(name)` returns the parsed `TwoDa` plus the winning provider, its layer and the providers it shadowed. `ResourceManager` implements it through the profile stack (ADR-0007); `MapSource` (a `BTreeMap`) is the in-memory source for tests. The name is matched case-insensitively and lowercased. |
| Row id | The **zero-based row position** is the id. The unnamed first column of a 2DA (the row label) is not read by this crate. `label` is an ordinary text column, kept as written. |
| Column names | Matched ASCII case-insensitively (`TwoDa::column_index`, first match wins). Derived names (`<code>_list`, ...) are built from lowercase codes. |
| Resrefs and codes | Lowercased at the load boundary (`attackbonustable`, `savingthrowtable`, `featstable`, `skillstable`, `featgain`, `spellgaintable`, `spellknowntable`, `armorclasscolumn`). |
| Blank | `****` and the empty string are both `None` after the 2DA reader (`specs/formats/2da.md`). Surrounding whitespace in a cell is trimmed first. A blank in an optional column is `None`; a blank in a required cell is `RulesError::BlankCell`. KotOR.js (`normalizeValue`) and reone (`getString` on `****`) also treat `****` as absent. |
| Integer cells | `cell::parse_int`: optional sign, then decimal digits or `0x`/`0X` and up to 16 hex digits. No fractions, no exponent. Columns typed `i32` reject values outside 32 bits with `BadCell` ("an integer that fits 32 bits"), so a hex mask such as `0xFFFFFFFF` is only accepted in the columns typed `i64` (`equipableslots`, `damageflags`, `alignrestrict`, `alignrstrcttype`, `exptable.xp`). KotOR.js also accepts `0x` (`normalizeValue`); reone's `getHexInt` reads base 16 for the feat prerequisite columns. |
| Decimal cells | Columns that are floats in the original (ranges, radii, distances) are parsed by `cell::parse_milli` into **integer thousandths** (`i32`), rounding the decimal digit string to the nearest thousandth with ties to even. No `f32` or `f64` is involved (ADR-0006). Fields carry an `_x1000` suffix. The columns are listed per table below. xoreos and reone read them with `getFloat`; KotOR.js with `parseFloat`. |
| Flags | `Sheet::flag`: blank is false, any non-zero integer is true, a non-integer is `BadCell`. |
| Ids that reference a row | `ClassId`, `FeatId`, `SkillId`, `BaseItemId`, `RacialTypeId`, `AppearanceId`, `SpellId`, `CreatureSizeId` are `u32` row indices. `from_cell` maps a **negative cell to `None`** ("none"); KotOR.js defaults the same columns to `-1`. A non-negative value past the end of the target table loads fine and is reported by the cross-check as `unresolved-reference`. |
| Extra columns | Every column the loader does not type is kept, lowercase name to `Option<String>`, in `extra` (first of duplicate names wins). `ColumnTable` keeps all of its columns. |
| Missing optional column | An absent optional column reads as `None` (or its stated default); it is not an error. Only the columns listed as "required" produce `RulesError::MissingColumn`. |
| Per-level row mapping | Not uniform; it is a property of the table (section 3). |

## 3. Tables, columns and roles

"Required" means the loader fails with a typed `RulesError` (naming table, row and column) if the column is absent or, for the cells noted, blank or malformed. All other listed columns are optional.

### 3.1 `classes` (`tables/classes.rs`)

Role: one row per class; names the per-class sub-tables and the column codes the shared tables use. Row index = `ClassId`.

| Column | Type | Required | Meaning in the loader |
|---|---|---|---|
| `label` | text | column required | kept as written; `Classes::by_label` compares ignoring ASCII case |
| `hitdie` | int | yes, cell non-blank and `> 0` | sides of the hit die |
| `skillpointbase` | int | yes, cell non-blank | base for skill points per level |
| `attackbonustable` | resref | yes, non-blank | per-level BAB table name (3.2) |
| `savingthrowtable` | resref | yes, non-blank | per-level saves table name (3.3) |
| `featstable` | code | yes, non-blank | the `<code>` of `feat.<code>_list/_granted/_recom` (3.5) |
| `skillstable` | code | yes, non-blank | the `<code>` of `skills.<code>_class/_reco` (3.6) |
| `featgain` | code | yes, non-blank | the `<code>` of `featgain.<code>_reg/_bon` (3.9) |
| `spellgaintable` | column name | no | the column of `classpowergain` for this class (3.10) |
| `spellknowntable` | text | no | kept, not used |
| `armorclasscolumn` | column name | no | the column of `acbonus` for this class (3.11) |
| `forcedie` | int | no, default 0 | Force die size |
| `str` `dex` `con` `int` `wis` `cha` | int | no, default 0 | the class's default ability scores |
| `primaryabil` | `str`..`cha` | no | non-blank value must be an ability code, else `BadCell` |
| `playerclass`, `spellcaster` | flag | no | |
| `name`, `description` | int | no | talk-table string references |
| `icon`, `constant` | text | no | |
| `alignrestrict`, `alignrstrcttype` | int (i64) | no | |
| anything else | text | no | `extra` |

Sources: reone `CreatureClass::load` reads `hitdie`, `skillpointbase`, `str`..`cha`, `skillstable`, `savingthrowtable`, `attackbonustable`; KotOR.js `CreatureClass.apply2DA` reads the same plus `featstable`, `featgain`, `spellgaintable`, `spellknowntable`, `armorclasscolumn`, `forcedie`, `primaryabil`, `playerclass`, `spellcaster`, `alignrestrict`, `alignrstrcttype`, `constant`. KotOR.js has a `plural` and `lower` member and `effectiveCRLevel_*` members that are declared but not read from the table; this crate keeps any such columns in `extra`.

### 3.2 Per-class attack bonus table (name from `classes.attackbonustable`)

One table per distinct name, loaded once even when several classes name it. **Row `n` is class level `n + 1`.** Required column `bab` (every cell a non-blank integer); other columns kept per row. Level `L` is `bab[L - 1]`; a level past the last row is `CalcError::LevelOutOfRange`, never a clamp. Sources: reone `loadAttackBonuses` pushes rows in order and `getAttackBonus(level)` returns `_attackBonuses[level - 1]` and throws when out of range. KotOR.js `getBaseAttackBonus` returns `attackBonuses[this.level]` (no `- 1`): see open item attack-row.

### 3.3 Per-class saving throw table (name from `classes.savingthrowtable`)

Required columns `level`, `fortsave`, `refsave`, `willsave`, every cell a non-blank integer. **Looked up by the `level` column, not by row position** (`SavingThrowTable::at_level` takes the first row whose `level` equals the requested level); `max_level` is the largest `level` value. reone `loadSavingThrows` keys a map by the `level` column (and throws when absent); KotOR.js stores the rows in order and its only consumer, quick character creation, reads row 0 (`CharGenQuickOrCustom.ts`). The cross-check warns (`level-order`) when a row's `level` is not its position plus one, because the other sources would then disagree with the lookup used here.

### 3.4 `exptable`

Required columns `level` (int) and `xp` (i64, hex accepted), non-blank in every row. `xp` is read as the experience needed to **reach** `level`. `xp_for_level(L)` returns the `xp` of the first row whose `level` column is `L`. KotOR.js indexes by row (`canLevelUp` uses `rows[currentLevel].xp` as the next threshold; `MenuCharacter.ts` shows the same cell as "needed XP"), which equals the `level`-column lookup exactly when `level == row + 1` for the next level; see experience-rows. reone and xoreos do not read this table.

### 3.5 `feat`

Required column: `label`. Typed: `name`, `description` (strrefs), `icon`, `mincharlevel`, `prereqfeat1`, `prereqfeat2`, `successor`, `masterfeat`, `orreqfeat0`..`orreqfeat4` (feat ids), `reqskill` (skill id), `allclassescanuse` (flag), `constant`. Everything else is `extra`.

**Per-class columns.** The class codes are discovered from the column names: every column ending in `_list` contributes a code (the part before `_list`, lowercased). For each code the loader reads `<code>_list`, `<code>_granted` and `<code>_recom` as optional integers into a `ClassFeatEntry { list, granted, recommended }`. A class code that has no `_list` column produces no entry; the cross-check reports it (`class-column-missing`) for every class whose `featstable` is not present.

| `<code>_list` value | Reading in this crate | Source |
|---|---|---|
| `3` | automatically granted (`is_auto_granted`) | KotOR.js `addGrantedFeats` (`status == 3`) |
| `4` | unavailable to the class (`is_available` is false) | KotOR.js `isFeatAvailable` (`status != 4`), `CreatureClass.ts` |
| blank | not available (`list` is `None`) | KotOR.js `isFeatAvailable` (`NaN` gives false) |
| `0`, `1` | listed for selection | KotOR.js `buildFeatList` (`status == 0 \|\| status == 1`) |
| other | kept in the raw `list` field | |

Single-source, see feat-list-values. `<code>_granted` is the class level at which a value-3 feat is granted. `<code>_recom` is a recommendation order and is not used by any formula.

### 3.6 `skills`

Required column: `label`. Typed: `name`, `description`, `icon`, `untrained`, `keyability` (`str`..`cha`, else `BadCell`), `armorcheckpenalty`, `allclassescanuse`, `hostileskill`, `droidcanuse`, `npccanuse`, `constant`. Class codes are discovered from columns ending `_class`; per code the loader reads `<code>_class` (flag; 1 = class skill) and `<code>_reco` (optional int). reone `loadClassSkills` uses `<skillstable>_class == 1`; KotOR.js `CharGenManager.getSkillTableColumn()` builds `skillstable + '_class'` and `+ '_reco'`.

### 3.7 `baseitems`

Required column: `label`. Unused rows have a blank label and mostly blank cells. Typed columns:

| Group | Columns |
|---|---|
| Identity | `label`, `name` (strref), `itemclass`, `itemtype`, `droidorhuman`, `equipableslots` (i64 mask, usually hex) |
| Weapon class | `weapontype` (1..5), `weaponsize` (1..5), `weaponwield` (1..6), `rangedweapon` (flag), `damageflags` (i64), `ammunitiontype` |
| Damage | `numdice`, `dietoroll` (see below), `critthreat`, `crithitmult` |
| Ranges (thousandths) | `maxattackrange`, `prefattackdist`, `minrange`, `maxrange` |
| Feats | `reqfeat0`..`reqfeat4`, `focfeat`, `specfeat` |
| Armour | `baseac`, `dexbonus` |

`weapontype`, `weaponsize` and `weaponwield` are stored as enums with an `Unknown(raw)` variant, so an unlisted value is kept, not an error. The named values (piercing, bludgeoning, slashing, slashing-and-piercing, pierce-and-bludgeoning; tiny..huge; stun baton, one-handed sword, two-handed sword, blaster pistol, blaster rifle, heavy blaster) come from KotOR.js `src/enums/combat/*.ts`; reone and xoreos define matching enums but this was not compared line by line.

`damage` is `Some(DiceSpec { count: numdice, sides: dietoroll, bonus: 0 })` only when **both** cells are non-blank; if both are present and `numdice < 0` or `dietoroll <= 0` the table fails with `BadCell` (reported on `dietoroll` with its value when the die size is the offender, otherwise on `numdice`). `required_feats` collects the non-negative `reqfeat0..4` in column order. `iprp_*` and the item-property columns (for example `propcolumn`, `itemmultiplier`, `maxprops`) are **not loaded**; they stay in `extra`.

### 3.8 `racialtypes`, `creaturesize`, `appearance`

* `racialtypes`: required `label`; typed `name`, `appearance` (appearance id), `stradjust`..`chaadjust` (default 0 if the column or cell is blank), `endurance`, `playerrace`, `toolsetdefaultclass` (class id). The race of a creature is the `Race` field of its blueprint, an index into this table (reone `loadUTC`; KotOR.js `GetRacialType` returns `getRace()`).
* `creaturesize`: required `label` and `acattackmod`; the size modifier to armour class and attack rolls is kept as an integer. KotOR.js `SWCreatureSize` reads a column spelled `acattachmod`; see column-spellings.
* `appearance` (combat columns only): required `label`; typed `racialtype` (raw int), `sizecategory` (a `creaturesize` row), `abortonparry` (flag) and, in thousandths, `hitradius`, `perspace`, `creperspace`, `prefatckdist`, `hitdist`. All other columns (models, textures, heads, sounds, etc., roughly 70) are in `extra` and are **not interpreted**. Sources: reone `resource/parser/2da/appearance.cpp` reads these (as float/int/bool); KotOR.js `SWCreatureAppearance.ts` reads them with float defaults; xoreos reads model columns only.

### 3.9 `featgain`

A matrix of integers (`ColumnTable`): no required columns; the optional `label` column is parsed as an integer per row (see risk below); **every other column must be an integer or blank** or the table fails with `BadCell`. Per class code `<code>`, the columns `<code>_reg` (regular feat picks) and `<code>_bon` (bonus feat picks), with `<code>` from `classes.featgain`. The loader keeps all columns by lowercase name. **Row `n` is read as class level `n + 1`**. KotOR.js `SWFeatGain.apply2DA` splits each column name on `_`, keys by the first part and routes `reg` and `bon` into two arrays in row order; the arrays are assigned to `CreatureClass.featGainPoints` and are not read anywhere else in that tree.

### 3.10 `classpowergain`

Same shape as `featgain`: an integer matrix, one column per class whose name is `classes.spellgaintable` (the column name itself, not a prefix). Row `n` is read as class level `n + 1`. KotOR.js `SWSpellGain` keys by the whole column name; the array is assigned to `spellGainPoints` and is not read elsewhere.

### 3.11 `acbonus`

Same shape; one column per class named by `classes.armorclasscolumn`. **Row `n` is read as class level `n`** (row 0 is level 0), following KotOR.js `CreatureClass.getACBonus()` (`acbonuses[this.level]`); see defence-row.

Risk common to 3.9-3.11: the matrix loader parses every non-label column, and `label`, as integers. A table whose `label` column holds text, or that has a text column, fails to load. This is unverified against the real tables (KotOR.js treats `label` in `featgain`/`classpowergain` as a number; nothing is known about `acbonus`).

### 3.12 `xptable` and `spells`

* `xptable` (experience awarded per challenge rating and party level): required `level`; the columns named `c<N>` (a `c` and decimal digits) become challenge ratings in ascending order; cells are optional integers. `award(level, cr)` looks the row up by the `level` column. KotOR.js `SWXPTableEntry` reads columns named `cr0`..`cr21` instead; see column-spellings. `award_clamped(level, cr)` reads the row with the greatest `level` not above the argument (the first row when below) and the column with the greatest rating not above it (the first when below), so a level or a rating past the table reads the last row or column; `RulesTables::kill_experience(experience, challenge_centi)` takes the level from `exptable`, the column from the rating in hundredths rounded down, and gives `None` for a rating of 0 or less (ADR-0026 amendment 5).
* `spells` (Force powers): required `label`; typed `forcepoints`, `masterspell` (a spell id), `usertype`; the rest in `extra`. The presentation columns are not interpreted. KotOR.js `TalentSpell` reads the same three names. `masterspell` is checked against the table length.

## 4. Formulas

Each formula is deterministic integer arithmetic over the loaded tables (no floats; ADR-0006). The `F-*` labels only organise this file; the `R-*` open-item IDs of section 9 are the ones the code comments cite.

### 4.1 Ability modifier (open item ability-modifier)

`modifier(score) = floor((score - 10) / 2)`, floor division toward negative infinity (`div_euclid`, widened to `i64` so `i32::MIN` cannot overflow): 12 gives +1, 9 gives -1, 8 gives -1, 7 gives -2.

Sources: KotOR.js uses `Math.floor((score - 10) / 2)` in `CombatRound.GetMod` (also behind the script function `GetAbilityModifier`), `ModuleCreature.getAC` and `getBaseAttackBonus`. xoreos `CreatureInfo::getAbilityModifier` and reone `CreatureAttributes::getAbilityModifier` both compute `(score - 10) / 2` in C++, i.e. **truncating** division, which gives 0 for 9 and -1 for 7. They agree with the floor for every score of 10 or more and for even scores below 10. They differ for odd scores below 10 (9, 7, 5, ...). Decision: floor. Not verified against the game; a test over a saved creature whose displayed modifier for an odd low score is known resolves it.

### 4.2 Base attack bonus (attack-row)

`BAB = sum over classes c of attack_table(c)[levels_c - 1]`, after merging repeated entries of one class. A class with 0 levels contributes nothing. Ability modifiers are not part of it. Sources: reone `getAggregateAttackBonus` sums `getAttackBonus(level)` per class with `[level - 1]`; KotOR.js sums per class (with `[level]`) and then adds the larger of the strength and dexterity modifiers inside `getBaseAttackBonus`; reone adds one modifier (Dexterity for a ranged weapon, else Strength) and the dual-wield penalty in `Creature::getAttackBonus`. The ability term and penalty belong to the attack roll and are out of scope here.

### 4.3 Saving throws (save-totals)

For each of fortitude, reflex, will: `sum over classes c of save_table(c).at_level(levels_c)`, no ability modifiers, **no seed value**. reone `getAggregateSavingThrows` starts each total at 1 (`result.fortitude = 1`, etc.) and then adds each class; KotOR.js has no aggregation (quick creation copies row 0 of the class table with no seed). Decision: no seed; the seed is a feature of one source and unexplained. Resolve by comparing a level-1 character's displayed save in a saved game with the class table's level-1 value.

### 4.4 Hit points (level-1-hp, minimum-hp)

`hp(level of class c) = hitdie_c + con_modifier`; a class list is the sum of that per level taken (the Constitution modifier is constant in the formula, with no retroactive recalculation). The die is taken at its maximum, not rolled, **at every level including the first**. Sources: reone `CharacterGeneration::updateAttributes` shows level-1 vitality as `hitdie + con modifier`; KotOR.js `autoLevelUp` adds `hitdie + (CON - 10) / 2` per level-up (JavaScript division, so a fractional value for odd CON; this crate floors, 4.1). No source distinguishes the first level or rolls the die, and none clamps to a minimum of 1; the result is not floored here either. The creature's stored maximum HP in a blueprint or save is authoritative at run time; this formula serves character generation and level-up.

### 4.5 Force die and Force points (force-points)

`force_die(class)` returns `classes.forcedie` (0 if blank). **No Force point formula** is exposed: reone loads `ForcePoints` from the creature blueprint (`loadUTC`), KotOR.js reads `ForcePoints` / `MaxForcePoints` from the GFF (`ModuleCreature.ts`) and parses `forcedie` without using it; xoreos has nothing. Maximum Force points must come from blueprint or save data until a table-driven formula is demonstrated.

### 4.6 Skill points, ranks and costs (skill-points, rank-cap)

* Points when taking a level in class `c`: `max(1, trunc(skillpointbase_c / 2) + int_modifier)`, and **times 4** for a new character's first level (ADR-0026 amendment 9). Source (original play): a scout and a scoundrel at Intelligence 14 start with 20 and 24 points; public guides agree. reone's `CharGenSkills::reset` uses `(skillpointbase + int_modifier) / 2`, which gives 16 and 20, so it was replaced. KotOR.js's `CharGenManager.getMaxSkillPoints` returns `10 + skillpointbase`, a placeholder in an incomplete character generation. `skill-points` is answered. The floor of 1 applies to the sum; the original's floor below Intelligence 10 is not observed.
* KotOR II does not halve: `max(1, skillpointbase_c + int_modifier)`, times 4 for the first level (measured in original saves, ADR-0026 amendment 53). Its cost rule reads every class held and the class-skill feats (`costs_as_class_skill`).
* Cost of one rank: 1 for a class skill (`skills.<skillstable>_class == 1`), else 2 (reone `getPointCost`; the only source).
* Rank cap: `class skill: level + 3`; `other: (level + 3) / 2` (integer division). reone's character generation uses fixed values 4 and 2 at level 1, which this reproduces for level 1 (`1 + 3`, `4 / 2`). The growth with level is the standard D20 rule and is not stated by any of the three sources.
* `is_class_skill(class, skill)` reads the flag from `skills`; an unknown skill row or class code is `CalcError::NotLoaded`.

### 4.7 Feat grants and slots (feat-list-values, feat-gain-rows, granted-feats)

* **Auto-granted feats.** For a class with code `featstable`: a feat is granted at class level `L` when `<code>_list == 3` and `<code>_granted` is present and equals `L` (`feats_granted_at`, exact), or is at most `L` (`feats_granted_through`, cumulative), in feat-table order. KotOR.js `addGrantedFeats` grants when `status == 3` and `totalClassLevel >= granted` (cumulative, using the columns of the last-listed class, `getMainClass`, and it skips feats whose `constant` is blank); this crate does not skip on `constant`.
* **Picks.** `feat_slots_at(class, level)` reads `featgain` row `level - 1`, columns `<code>_reg` and `<code>_bon` (blank counts 0); level 0 or past the last row is `LevelOutOfRange`. No source consumes these columns.
* **Availability.** `ClassFeatEntry::is_available` is `list` present and not 4.
* **Powers.** `powers_gained_at(class, level)` reads `classpowergain` row `level - 1`, column `classes.spellgaintable`; `Ok(None)` for a class that names no column; a class that names a column the table lacks is `NotLoaded`.

### 4.8 Defence bonus (defence-row)

`defense_bonus(class, level) = acbonus[row = level][column = classes.armorclasscolumn]`, `Ok(None)` for no column or a blank cell. Only KotOR.js reads `acbonus`: `getAC() = 10 + sum(class bonus at its level) + armour bonus + floor((DEX - 10) / 2)`. reone's `getDefense()` is `10 + dexterity modifier` with no class term. The composed armour class is out of scope; this crate exposes the table value only.

### 4.9 Experience and level (experience-rows)

* `xp_for_level(L)`: the `xp` of the row whose `level` column is `L`; `NoExperienceTable` if the table is empty, `LevelOutOfRange` if no row has that level.
* `level_for_xp(xp)`: the highest level `L` in `1..=cap` whose threshold is at most `xp`, never below 1 (negative experience gives level 1), where `cap = level_cap()` (fallback: the table's last level). It is monotonic and the inverse of `xp_for_level` on thresholds (tested).
* **Level cap is derived, never a constant:** `level_cap() = min(last level of exptable, number of rows of every loaded attack table, max(level) of every loaded save table)`, or 0 when nothing is loaded. A short table lowers the cap and yields a `class-table-short` warning. No source states the cap.
* KotOR.js `getEffectiveLevel` compares experience to the `level` column instead of `xp` (looks like a bug) and is not followed.

### 4.10 Base item properties (critical-threat)

* **Damage dice.** `numdice` d `dietoroll`, no bonus; damage rolled as the sum of `numdice` rolls of `1..=dietoroll`. xoreos `computeWeaponDamage`, reone `getDamageEffects` / `getWeaponDamage` (min `numdice`, max `numdice * dietoroll`) agree on the dice; the ability modifier added is Dexterity for a ranged weapon and Strength otherwise in both (not computed here).
* **Critical threat range.** `critthreat = n` threatens on natural d20 values `21 - n ..= 20` (`n` clamped to `1..=20`); `critthreat == 1` is only a natural 20. reone `determineAttackResult` (`roll > 20 - criticalThreat`) and KotOR.js `getCriticalThreatRangeMin` / `isCritical` (`roll > 20 - n && roll <= 20`) agree; with no weapon both use only a natural 20. xoreos has no critical code.
* **Critical multiplier.** `crithitmult`; reone defaults to 2 with no weapon, KotOR.js to 2 for unarmed strikes (`CombatAttackData`). Returned as the raw cell.
* **Weapon class.** `weapontype`, `weaponsize`, `weaponwield` as raw enums (3.7).
* **Proficiency.** `reqfeat0..4`: the feats needed to wield the item without penalty, via `proficiency_feats`. This reading follows the column names and the crate's intent; reone and KotOR.js read the columns but neither applies a proficiency check, so the meaning is unverified.
* **Focus and specialisation.** `focfeat`, `specfeat`: the weapon focus and specialisation feats, as ids.

## 5. Dice (`dice.rs`)

* `DiceSpec { count, sides, bonus }` is `NdM+K`. Text form: `NdM`, `dM` (count 1), `NdM+K`, `NdM-K`; ASCII case and whitespace are ignored (`2D6 + 3` parses); `Display` prints `NdM`, `NdM+K` or `NdM-K` (`NdM` when the bonus is 0), and parse and display round-trip (property-tested). `count == 0` is allowed and rolls nothing. Errors: `InvalidSpec`, `ZeroSides`, `TooManySides`, `TooManyDice`.
* Limits: `MAX_DICE = 1024`, `MAX_SIDES = 1_000_000`. `DiceSpec::validate` is run by `Dice::roll` before any die is rolled, so an over-limit spec consumes no randomness. `min() = count + bonus`, `max() = count * sides + bonus` (in `i64`).
* `trait Dice { fn roll_die(&mut self, sides: u32) -> Result<u32, DiceError>; fn roll(&mut self, spec: &DiceSpec) -> Result<Roll, DiceError> }`. `roll` rolls `count` dice in order with `roll_die(spec.sides)`, then adds the bonus; `Roll { dice, bonus, total }` keeps every die in rolled order and the total as `i64`.
* **`SeededDice::from_seed(seed: u64)`**: a `ChaCha8Rng` (`rand_chacha` 0.9.0 / `rand_core` 0.9.5) created with `SeedableRng::seed_from_u64(seed)`, which expands the `u64` into the 32-byte ChaCha seed with the `rand_core` PCG32 routine and no stream or word-position offset. `roll_die(sides)`: reject `sides == 0` (`ZeroSides`); `limit = (2^32 / sides) * sides` (integer arithmetic in `u64`); loop: draw `x = next_u32()`; if `x < limit` return `x % sides + 1`, else draw again. This is uniform (no modulo bias), consumes exactly one 32-bit word per accepted draw (a d1 still consumes a word), and each die in a `roll` uses the draws in order. The same seed gives the same sequence on every run and platform. The sequence for two seeds is pinned by `the_sequence_is_pinned_for_a_fixed_seed`, and a test re-derives it from the raw `ChaCha8Rng` stream; changing any of this changes every recorded replay, so it needs an ADR amendment.
* **`RecordingDice<D>`** wraps any `Dice`, forwards each `roll_die` and appends `RolledDie { sides, value }` to a log (`log()`, `into_log()`). A failed inner roll logs nothing.
* **`RecordedDice`** replays: `from_log(&[RolledDie])` requires each requested die to have the logged number of sides; `from_values(&[u32])` replays bare values and only checks the range. `roll_die(sides)` pops the next entry and fails with `ZeroSides` (sides 0), `Exhausted { sides }` (log empty), `SidesMismatch { recorded, requested }` (log only), or `OutOfRange { value, sides }` (value 0 or above `sides`). A failed pop still consumes the entry. `remaining()` returns the entries left. Replaying a `RecordingDice` log reproduces a seeded run exactly (tested), and any divergence fails loudly rather than silently re-rolling.
* There is no clock and no unseeded generator in the module; callers choose the seed.

## 6. Validation (`error.rs`, `load.rs`)

Two layers, both content-free (they name tables, rows, columns and numbers, never cell text beyond the offending value).

**`RulesError`** (a table cannot be used; `kind()` is the stable name used for counting):

| Variant | `kind()` | When |
|---|---|---|
| `MissingTable { table }` | `missing-table` | no provider in the stack holds it (top-level, or a per-class table named by `classes`) |
| `Resource { table, message }` | `resource-error` | the resource layer failed |
| `Parse { table, source }` | `malformed-2da` | bytes are not a 2DA |
| `MissingColumn { table, column }` | `missing-column` | a required column (section 3) is absent |
| `BadCell { table, row, column, value, expected }` | `bad-cell` | a cell is not the type the column needs (integer, 32-bit integer, decimal, ability code, die size) |
| `BlankCell { table, row, column }` | `blank-cell` | a required cell is `****` |

`RulesTables::load(&dyn TableSource)` returns the first error in load order (`classes`, `exptable`, `xptable`, `feat`, `skills`, `baseitems`, `racialtypes`, `creaturesize`, `appearance`, `featgain`, `classpowergain`, `acbonus`, `spells`, then the attack tables, then the save tables, each group in table-name order). `load_report` never fails: it returns `LoadReport { tables, statuses, issues }`, with one `TableStatus` per table attempted (`name`, `needed_by` for per-class tables as "classes row N column ...", `meta` with provider, layer, shadowed providers, row and column counts, and `error`). A table that failed is left empty and the checks that need it are skipped, so a single missing table does not cascade into hundreds of findings.

**`Issue { severity, code, table, row, column, message }`** from `cross_check` (never stops a load):

| `IssueCode` (`name()`) | Severity | Raised for |
|---|---|---|
| `class-table-short` | warning | `featgain` has fewer rows than the level cap; a class's attack table has fewer levels than the cap; a class's save table covers fewer levels than the cap |
| `class-column-missing` | error | no `<featstable>_list` column in `feat`; no `<skillstable>_class` in `skills`; no `<featgain>_reg` in `featgain`; no column named by `spellgaintable` in `classpowergain`; none named by `armorclasscolumn` in `acbonus` |
| `class-column-missing` | warning | no `<featgain>_bon` in `featgain` |
| `unresolved-reference` | error | `feat.prereqfeat1/2`, `successor`, `orreqfeat*` past the end of `feat`; `feat.reqskill` past `skills`; `baseitems.reqfeat*`, `focfeat`, `specfeat` past `feat`; `racialtypes.appearance` past `appearance`; `racialtypes.toolsetdefaultclass` past `classes`; `appearance.sizecategory` past `creaturesize`; `spells.masterspell` past `spells` |
| `self-reference` | warning | a feat's `prereqfeat1/2`, `successor` or `orreqfeat*` names its own row |
| `level-order` | warning | a save table row whose `level` is not its position plus one (first such row); an `exptable` row whose `level` is not above the previous row's |
| `experience-order` | error | an `exptable` row whose `xp` is not above the previous row's |
| `value-range` | warning | an auto-granted feat whose `<code>_granted` is above the level cap |

Negative reference cells are "none" and never reported. The `orreqfeat<n>`/`reqfeat<n>` column names in an issue are the real column numbers (the loader records them next to the non-blank entries). The per-class tables are covered by `statuses` (a missing attack or save table is a `missing-table` error whose `needed_by` names the class row).

**What `rules check` reports.** The CLI command (a thin wrapper, not part of this crate) prints, per profile, each `TableStatus` (provider, layer, shadowed, rows and columns, or the error), then the issues grouped by `IssueCode` and severity, with counts. The task's four cross-references map to: every class's sub-tables exist (statuses plus `class-column-missing`), every feat and skill reference resolves (`unresolved-reference`), every base item's proficiency feat exists (`unresolved-reference` on `reqfeat*`), and table order (`level-order`, `experience-order`).

## 7. Determinism and float policy

* ADR-0006 applies in full. The crate has no `f32`/`f64`; decimal cells go through `parse_milli` (exact on the digit string, ties to even; a value that does not fit `i32` thousandths is `BadCell`, never saturated). This can differ from `quantise_mm(f32)` by at most one thousandth for decimals not exactly representable as `f32`.
* No `HashMap`/`HashSet` iteration: tables use `Vec`, `BTreeMap` (`class_entries`, `extra`, `ColumnTable.columns`, `attack_tables`, `save_tables`, `MapSource`) and `BTreeSet`; class lists are merged through a `BTreeMap<ClassId, u32>`. Feat grants are returned in feat-table order.
* No clock, no global mutable state, no unseeded RNG; all randomness is through a `Dice` the caller supplies.
* Dependencies: `cotoroid-formats`, `cotoroid-resources`, `rand_chacha`, `thiserror`; none of `godot`, `bevy`, `wgpu`.
* All arithmetic is integer; sums saturate (`saturating_add`/`mul`) instead of wrapping or panicking; calculators return `CalcError` for out-of-range levels instead of clamping. `CalcError` kinds: `UnknownClass`, `NotLoaded`, `LevelOutOfRange`, `NoExperienceTable`, `Invalid`.
* Loaders never panic on malformed input (property-tested on arbitrary bytes and corrupted cells).

## 8. Scope

In scope: the typed tables of section 3, the formulas of section 4, the dice and the validation of sections 5-6.

Out of scope:

* Combat resolution (attack rolls against defence, damage application, critical confirmation, dual-wield penalties, rounds and timing), effects and their stacking, AI, saving throw rolls versus DC, Force power effects and costs beyond the `spells` columns above, skill checks, item property effects.
* `iprp_*` and every item-property table are **not loaded** (the `baseitems` property columns stay in `extra`); neither are `ammunitiontypes`, `gender`, `subrace`, `portraits`, `heads`, `feedbacktext`, `ranges` or any presentation table.
* `appearance` is loaded for the nine combat columns of 3.8 only; models, textures, sounds, movement rates and the rest are `extra` and uninterpreted.
* Talk-table text (names, descriptions) is kept as string references; resolving them is the resource layer's job.
* Anything about a specific content row, quest or script (AGENTS.md rule 7).

## 9. Open items

"Decision" is what `calc.rs` or the loader does today. "Resolve by" is how a test or later work can settle it. Each open item is named by topic (ability-modifier, attack-row, and so on).

The check for each item is a saved character, or the character sheet where it shows the value. When one is done, this table (decision, status) and the test that names the item are updated.

| Item | Question and sources | Decision taken | Resolve by |
|---|---|---|---|
| ability-modifier | Ability modifier for odd scores below 10: KotOR.js floors; xoreos and reone truncate (4.1) | floor | A conformance test against a save's displayed modifier for a score of 9 or lower; if the original truncates, change one line in `ability_modifier` and its tests |
| attack-row | Row of the attack table for class level `L`: reone `[L - 1]`, KotOR.js `[L]` (3.2, 4.2) | `[L - 1]`; row 0 is level 1 | Local run (section 11): both attack tables have exactly 20 rows, the level cap, which is consistent with `[L - 1]` and not with `[L]` (that would need 21). A level-1 character's displayed BAB would confirm |
| save-totals | Saves: reone adds 1 to each total; KotOR.js adds nothing (4.3) | no seed | A saved level-1 character's displayed saves versus the table row |
| level-1-hp | Level-1 hit points: no source treats level 1 specially; reone shows `hitdie + con`, KotOR.js adds `hitdie + con` per level-up (4.4) | full die plus Constitution modifier every level, no rolling | Compare a new character's HP in a save with the class `hitdie` and Constitution |
| minimum-hp | Minimum hit points per level: no source clamps | no floor | A test with a low Constitution creature; add a floor of 1 if evidence appears |
| force-points | Force points: no source gives a formula (4.5) | only `forcedie` is exposed; maximum Force points come from blueprint/save data | Look for a relation between class levels, `forcedie`, Wisdom and a save's `MaxForcePoints`; later |
| skill-points | Skill points per level: reone `max(1, (base + INT) / 2)`, times 4 at first level; KotOR.js `getMaxSkillPoints` `10 + base` (4.6) | reone's formula | Compare a new character's available points in a save or a chargen log |
| rank-cap | Skill rank cap: reone fixed 4 and 2 at level 1; growth with level unsourced (4.6) | `level + 3` for class skills, half rounded down otherwise | Maximum ranks observed in saves at several levels |
| defence-row | Class defence bonus row: only KotOR.js reads `acbonus`, with `[level]`; reone ignores it (3.11, 4.8) | row = level (row 0 = level 0) | Local run (section 11): `acbonus` has 21 rows, cap + 1, which fits row = level with row 0 = level 0. A creature's displayed defence would confirm |
| critical-threat | Critical threat: `critthreat = n` means a range of `n` values ending at 20. reone and KotOR.js agree (two sources found; the crate's doc comment now says so); xoreos has no critical code; not checked against the game | `21 - n ..= 20` | Local run (section 11): the `critthreat` cells take only the values 1 and 2, consistent with the reading (1 = natural 20 only, 2 = 19-20). Confirm against a displayed threat range |
| appearance-race | `appearance.racialtype`: reone and KotOR.js read it, but the race of a creature comes from the blueprint `Race` field (`loadUTC`, `GetRacialType`); in the tables the column is reported to be the same in every row and not a `racialtypes` row (a statement from the crate's author, not verified here) | raw value kept, no meaning attached | Not needed unless a use appears |
| feat-list-values | Meaning of `<code>_list` values 0, 1, 3, 4: only KotOR.js (3.5) | 3 = auto-granted, 4 = unavailable, others raw | The distribution of values across the `feat` table versus the chargen feat list |
| feat-gain-rows | Row to level mapping of `featgain` and `classpowergain` (`level - 1`): the only reader (KotOR.js) builds per-class arrays in row order and never indexes them | row `n` = level `n + 1` | Local run (section 11): `featgain` and `classpowergain` have 20 rows, equal to the cap, consistent with row `n` = level `n + 1`. First non-zero entry versus known first-level picks would confirm |
| granted-feats | Granted feats: KotOR.js keys `_granted` by `skillstable` in `TalentFeat.getGranted` (quick creation), by `featstable` for `_list`; compares total character level with the main class's `_granted`; skips feats with a blank `constant` | `featstable` for both columns; per-class level; no `constant` filter | Local run (section 11): for every class of both profiles `featstable`, `skillstable` and `featgain` hold the same code, so keying `_granted` by either gives the same result there. The `constant` filter and the level basis remain open |
| experience-rows | `exptable`: KotOR.js indexes rows by current level for the next threshold; this crate uses the `level` column (3.4, 4.9) | `level`-column lookup; `xp` = needed to reach `level` | Local run (section 11): the `level` column is row + 1 in every row, so row indexing and `level`-column lookup agree. A save's XP-to-next-level would confirm the thresholds |
| column-spellings | Column spellings: KotOR.js reads `acattachmod` in `creaturesize` (this crate requires `acattackmod`) and `cr<N>` columns in `xptable` (this crate looks for `c<N>`) | as in the crate; if the real names differ, `creaturesize` fails with `missing-column` and `xptable` loads with no challenge ratings | Settled by the local run (section 11): both real profiles load `creaturesize` and give `xptable` 21 challenge-rating columns, so the crate's spellings are right and KotOR.js's differ. A check now warns (`value-range`) when `xptable` yields no challenge ratings |
| proficiency-feats | `baseitems.reqfeat0..4` as proficiency feats: columns are read by reone and KotOR.js but neither applies them | proficiency feats, any one missing means not proficient is not decided here | Behaviour of a character wielding an item without the feat in a saved game |

## 10. Testing

| File | Covers |
|---|---|
| `tests/load.rs` | Loading through a real `ResourceManager` with a memory provider and layered precedence (winning provider, shadowed providers, case-insensitive table names); the synthetic set loads cleanly; typed errors (missing table, missing sub-table naming the class row, shared sub-table loaded once, missing required column, malformed and blank cells, zero-sided hit die or weapon die, non-2DA bytes); `****` in optional columns; extra columns kept; case-insensitive column names and lowercase codes; hex cells; each cross-check (feat prerequisites, self-reference, negative means none, required skill, base-item proficiency feat, missing class columns in each shared table, short per-level tables lowering the cap, saves looked up by `level`, experience order, creature and spell references); a failed table does not cascade; stable load order |
| `tests/formulas.rs` | Hand-computed expectations from the synthetic tables: ability modifier floor; BAB single and multiclass, merging, zero levels, levels past a table as errors; saves single and multiclass; hit points; Force die; skill points, costs and caps; class skills; auto-granted and available feats; feat slots; power gain and defence bonus; experience both ways and monotonicity; XP awards; base item damage, critical, weapon enums, proficiency; creature tables; class rows keep every column |
| `tests/dice.rs` | Determinism for a fixed seed and pinned sequences; range and rough uniformity; spec rolling and limits (checked before any die is rolled); recorded replay of a seeded run, loud failure on exhaustion, mismatch and out-of-range; no log entry for a failed roll; use through `dyn Dice`; an independent derivation from the raw ChaCha stream |
| `tests/props.rs` | Proptest: arbitrary bytes and 2DA-shaped bytes never panic the loader; corrupted cells of a valid set never panic loading or calculating; `parse_int`/`parse_milli` never panic, `parse_int` round-trips, `parse_milli` agrees with an integer reference; `ability_modifier` is a floor division; XP to level is monotonic; multiclass BAB equals the sum of single-class values; dice text round-trips; seeded rolls stay in range and replay exactly |
| unit tests in `src/cell.rs`, `src/dice.rs` | Integer and decimal parsing (hex, signs, overflow, ties to even), spec parsing and display, `d1`, zero sides |
| `fuzz/fuzz_targets/rules_tables.rs` | cargo-fuzz: the first byte picks one table of the synthetic set (a top-level table or a per-class sub-table), the rest is parsed as a 2DA and replaces it; `load_report` twice must give equal statuses and findings, and every calculation over the result, for four classes and levels 0..=25, must not panic |
| `apps/cotoroid-cli/src/rules_cmd.rs` (unit tests) | `rules check` and `rules show class` over the synthetic set: per-table report, a missing table fails the command, finding counts versus verbose listing, `--strict`, class lookup by row or label, hand-computed progression rows, levels past the tables print dashes with a note |

## 11. Local run

`cotoroid-cli rules check` and `rules show class` were run on both profiles (`k1-vanilla` and `k1-patched`). Only structure is recorded here.

* **Every table loads from both profiles.** 24 tables are attempted: the 13 top-level tables plus 2 attack tables and 9 saving-throw tables named by `classes`; 24 load, 0 fail, in both. `classes` has 9 rows; the tables the loader reads are all present, with the column spellings of section 3 (including `acattackmod` in `creaturesize` and `c<N>` in `xptable`, which has 21 challenge-rating columns over 20 levels).
* **Cross-references: no findings in either profile.** Every class's sub-tables and shared-table columns exist, every feat, skill and base-item reference resolves, and the progression tables cover the level cap. The cap, derived as in 4.9, is 20 in both profiles. The expected vanilla-versus-K1CP differences in cross-references did not appear; the profiles differ in content, not in structure.
* **Where the profiles differ.** The winning provider of `skills`, `appearance` and `featgain` moves to the override folder under K1CP (vanilla: `patch.erf` for `skills`, the global RIM for the other two). `appearance` gains one row (509 to 510). `featgain` changes the regular feat picks of the two non-player classes at levels 5, 11 and 17. Every other table has the same row and column counts and the same provider.
* **Conventions confirmed.** The `level` column of `exptable` is row + 1 (21 rows; the last row is a sentinel threshold of the maximum 32-bit value, which is why `xp` is an `i64` column and why the level cap comes from the other tables). All 9 save tables have `level` 1..=20 in order. The three class codes (`featstable`, `skillstable`, `featgain`) are equal for every class. `acbonus` has cap + 1 rows; `featgain` and `classpowergain` have as many rows as the cap.
* **Progressions.** `rules show class` to level 20 for all 9 classes gives complete rows (no level falls outside a table). The five classes on the first attack table start at 1 and gain exactly 1 per level; the four on the second start at 0 and sometimes gain nothing between levels (a slower progression); saves never decrease with level in any class. Feat picks, auto-granted feat counts, Force powers (only the three Force-using classes) and defence bonus all fall inside their tables for every level to 20. No anomaly in the base progressions.
