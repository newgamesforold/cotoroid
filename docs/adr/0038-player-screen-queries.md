<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0038: Queries for the player screens

- **Title:** `Query::LevelUpOptions`, `Query::CharacterSheet` and `Query::JournalText`, the ability-score point of a level, and protocol v21
- **Status:** Accepted (2026-10-26; the ability-score point is provisional).
- **Date:** 2026-10-26
- **Protocol:** Bumps `PROTOCOL_VERSION` from 20 to **21**. No save-schema change, no content fingerprint, converter or cache change.
- **Amends:**
  - ADR-0016 (read-only queries: three more) and ADR-0035 (a second query-only bump after v18; the same rules);
  - ADR-0026 amendment 1 (level-up: the ability-score point, a seventh refusal, `LevelUpChoices.abilities`, `LevelGained.abilities`);
  - ADR-0025 amendment 2 (the same reference-and-string rule for class, skill, feat and power names).
- **Builds on:** ADR-0006 (determinism), ADR-0009 (tables are data), ADR-0031 (native saves refuse another protocol).

## Context

The play scene has no level-up screen, no character sheet and no journal text: the core takes levels (`CoreCommand::LevelUp`, an automatic policy) and keeps the journal as tags and states, but a frontend cannot ask what a level may take, what the sheet shows, or what a quest entry says. Placeholder screens are built in Godot; the faithful ones are Phase 5. The frontend decides nothing (AGENTS.md architecture), so each screen needs the core to answer the questions it asks, with the same checks the command uses, and the texts resolved at the query boundary (ADR-0025 amendment 2).

Two facts found while reading the code:

- **The ability-score point was missing.** The original raises one ability at every fourth character level; the core's level-up gave hit points, Force points, attack, saves, feats, skill points and powers, and no ability point, so a character that reached level 4 or more had lower scores than the original's. `exptable`, `classes`, `featgain` and `classpowergain` carry no column for it in either reference install (the `exptable` header is `level, xp`), so **no table can drive it**. The one reference engine that models it, KotOR.js (`ModuleCreature.autoLevelUp`), adds the point when the total class level is a multiple of 4, to the class's `primaryabil`. The interval is therefore a named convention, not a table read.
- **The journal's text was not in the core.** `global.jrl` was read only by the content checker. The core held the journal as `tag -> state`.

## Decision

1. **Three queries**, read-only, run no script, draw no random number, change nothing and are not hashed (ADR-0016). Each answer is a pure function of the world, the attached talk table and the journal texts.

   | Query | Answer |
   |---|---|
   | `LevelUpOptions { actor }` | `Result<LevelUpOptionsView, LevelUpRefusal>` |
   | `CharacterSheet { actor }` | `Option<CharacterSheetView>` (`None`: not an entity, or no creature sheet) |
   | `JournalText` | `Vec<JournalTextView>`, in the order and with the tags and states of `Query::Journal` |

2. **Eligibility is the command's.** `LevelUpOptions` is built from the functions `CoreCommand::LevelUp` validates with, which `plan_level` and the query now share: `level_base` (the level cap, a pending level, the class and its table-driven gain, what is available, what is held), `feat_pick_kind` (regular pick first, then bonus), `power_pick_allowed`, the rules crate's `skill_terms` (cost and cap, now public; `check_skill_picks` reads it too) and `check_ability_picks`. A pick the view offers is accepted when sent alone, and a pick it does not offer is refused: `crates/cotoroid-core/tests/player_screens.rs` enumerates the options of synthetic characters (five scenarios, two feat tables, every class, skill, feat and power row) and compares each single pick with the command. The query's error is the refusal of the level checks (`NotACreature`, `Dead`, `NoRules`, `AtLevelCap`, `NoPendingLevel`, `BadClass`), never a pick refusal. The command also requires the actor to be the player or a party member; the query answers for any creature with a sheet.
   - **The view** (`LevelUpOptionsView`): the actor, the hit dice now and the level reached, the ability points the level grants, the six base scores, and one `LevelUpClassView` per class the level may go in (the classes held, in sheet order, then the player classes the actor could add, in table order; none added when three are held). Per class: the row, the levels held and reached, the table's gain (hit points with the floor of 1, Force points, attack, saves), the skill points to spend (the level's and the unspent ones), every skill the class can train with its ranks, its cost per rank (1 for a class skill, 2 otherwise) and its rank cap, the feats the class grants, the feat picks (regular, bonus), every feat selectable now with whether a regular pick and whether a bonus pick would take it (a feat with only the second is a bonus-feat choice), the power picks and every power learnable now.
   - **Picks that are not left offer nothing.** With no feat pick left the feat list is empty, with no power pick left the power list is empty (the command would refuse them). Skills are listed whatever the points, with the cost and cap for the screen to compare.
   - **Limit.** The list is for the creature as it is, one level at a time: a feat that needs a skill rank bought, or a feat picked, in the same level is not listed until the next query, although the command accepts the sequence.
3. **The ability-score point.**
   - `RulesTables::ability_points_at(character_level)` is 1 when the level is a multiple of `ABILITY_POINT_INTERVAL` (4), else 0. It is the one place the interval lives; a table or a measured difference replaces it by changing that method.
   - `LevelUpChoices.abilities: Vec<(u8, u32)>` (ability 0 to 5 as `ABILITY_*`, points) spends them. `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, so a command file written before v21 parses and a value without picks encodes as before.
   - `LevelUpRefusal::BadAbility` (appended; checked last) for an ability above 5 or more points than the level grants. A pick of zero points is no pick.
   - Points not spent are lost: they are not carried to the next level (carrying would need a saved field, and the original's screen makes the choice at that level).
   - The base score rises; maximum hit points are **not** adjusted for a changed Constitution modifier (the original may add them retroactively; not modelled, listed under "Not covered").
   - `fill_automatic` and the automatic policy put the points left on the class's `primaryabil` (nothing when it names none); `DefaultLevelUpChoices` includes them.
   - `CoreEvent::LevelGained` gains `abilities: Vec<(u8, u32)>`, absent from the encoding while empty.
4. **The character sheet** (`CharacterSheetView`): the derived view of ADR-0026 decision 3 as a screen reads it, computed on every read and never stored: name references and the resolved joined name (the rule of `GetName`; `None` for a creature without a name part, which includes the player), classes with levels, hit dice, experience, the experience at which the next level starts (`None` at the cap), the pending level, the six abilities (base, effective, modifier), hit points and Force points (current and maximum, the maximum being the derived one), defence, base attack bonus and the melee and ranged attack bonuses (base, the effective Strength or Dexterity modifier, effect bonuses; the weapon's own bonuses are not included), the three saves against no type, every skill of the table with ranks and effective value, feats held, powers known with cost, and the alignment (`GoodEvil`).
5. **The journal text** (`JournalTextView`): the entry of `Query::Journal` plus the quest's sort priority, the name reference and resolved name of the category, the text reference and resolved text of the entry the state names, and whether that entry ends the quest. A quest or entry the journal does not define has `None` texts and `ends_quest` false.
   - `global.jrl` is read by the core when a module is loaded (`load_module`, so also on a module change and on a load of an original save) and again when a Cotoroid save is restored (`rebuild_load_content`), by `World::journal_defs`; `World::attach_journal_text(&Jrl)` serves tests and tools. It is content, not state: `#[serde(skip)]`, never saved, never hashed, not covered by the content fingerprint (the texts are presentation, as the talk table is). The read is a direct resolve from the stack and is **not** recorded in the load trace, so the trace of every module load is unchanged; a world whose stack has no `global.jrl` answers tags and states with no texts.
6. **Names.** Every named row is a `RowText { row, label, name_ref, name }`: the table row, its `label` (a resource label, as `PowerView::label`), the talk-table reference of its `name` column and the string resolved from the talk table attached at the moment of the query (`None` without a table or without text for the reference). The reference is state and the string presentation (ADR-0025 amendment 2); the strings appear only in these answers, never in an event or a snapshot.
7. **Protocol v21** (`cotoroid-protocol`): `Query::{LevelUpOptions, CharacterSheet, JournalText}`; `QueryResult::{LevelUpOptions, CharacterSheet, JournalText}`; the types `RowText`, `LevelUpOptionsView`, `LevelUpClassView`, `LevelUpSkillView`, `LevelUpFeatView`, `CharacterSheetView`, `SheetAbilityView`, `SheetClassView`, `SheetSkillView`, `SheetPowerView` and `JournalTextView`; `LevelUpChoices.abilities`; `LevelUpRefusal::BadAbility`; `CoreEvent::LevelGained.abilities`. The two new fields and the new refusal are the only changes to an existing encoding, and they are absent while empty.

## Consequences

- **Every reference hash changes**, because the snapshot carries `protocol_version` and the determinism hash covers the snapshot (ADR-0006); the encoded events of runs that take no ability point are otherwise unchanged. Tests that pin `PROTOCOL_VERSION` or a hash that includes it are updated in the same commit.
- **The automatic policy changes behaviour at levels 4, 8, ... :** it now spends the ability point, so a run that levels past 3 under `--level-up auto` or the playtest bot has different scores, hit-point-independent derived values and hashes than before this ADR, independently of the version bump.
- **v20 native saves and v20 playtest recordings are refused** (ADR-0031 decision 5).
- **Old command files parse.** A `LevelUp` without `abilities` is accepted at a level that grants a point and loses the point.
- **Not covered.** A retroactive hit-point change for a Constitution point; carrying an unspent ability point; the original's rule that only the player's own picks may be made for a party member; class restrictions beyond `playerclass` and the three-class limit (ADR-0026 decision 8); weapon bonuses in the sheet's attack numbers; the levels of a creature that is not the player or a party member in the command (the query answers, the command refuses).
- **Provisional.** The ability-score point at every fourth character level, to the class's primary ability under the automatic policy, with no table behind it. Whether the original adds hit points for a Constitution point is unknown.
