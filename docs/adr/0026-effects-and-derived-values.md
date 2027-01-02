<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0026: Effects, derived values, feats, skills, saving throws and experience (protocol v9 additions)

- **Title:** One effect list per creature with expiry first in the tick; a derived view computed by `cotoroid-rules` on every read and never saved; combat and the sheet routines read it; feats, skills, saving throws and experience; saved effect lists applied
- **Status:** Accepted (2026-10-23; some rules are provisional). Implemented in `crates/cotoroid-core/src/effects/`. Amended 2026-10-23 by ADR-0028: effects an impact script applies carry the power as their spell id; `Progression` gains `powers`. Amendment 3: held poses for state effects. Amendment 5: experience for kills; one saved sheet field, `challenge_rating`. Amendment 9 (2026-11-01): skill points per level are half the class base plus the Intelligence modifier.
- **Date:** 2026-10-23
- **Amends (the amendment text is written here and pointed to from those ADRs' status lines at merge):**
  - ADR-0012 section 3 (the tick gains an effect-expiry phase before the commands) and section 10 (the effect lists join the save contract);
  - ADR-0019 decision 6 (the derived view exists; `GetAbilityScore` and `GetMaxHitPoints` read it, which closes that gap) and decision 1 (the sheet gains one field, `progression`);
  - ADR-0021 decision 3 (a save's creature effect lists, feats and skills are applied, no longer only counted);
  - ADR-0022 decisions 4 and 10 (the attack bonus, defence and damage modifiers come from the derived view; `ApplyEffectToObject` hands every effect to this ADR's system);
  - ADR-0023 (the player's effects travel; a kept module's effects are frozen with its clock);
  - ADR-0010 (protocol v9, shared with ADR-0027 and the ADR-0025 amendment; each adds its own variants).
- **Builds on:** ADR-0006 (integers; the one float operation is the script's `fDuration` to ticks, the rounding of ADR-0012 section 1), ADR-0009 (routines bound by name and signature), ADR-0016 decision 7 (the combat log contract), ADR-0025 (equipment).
- **Spec:** `specs/effects.md` (the reference survey, the rules, the routine answers, the register ids).

## Context

Effects were at first only counted: `ApplyEffectToObject` (1,997 K1CP call sites) applied `EffectDamage` and `EffectDeath` and counted the rest. Combat summed base values only (ADR-0022 decision 4), and `GetAbilityScore` returned the base score. The scripts of the first module ask for experience (`GiveXPToCreature` 2,625 call sites), feats (`GetHasFeat` 2,003) and the effect list (`GetHasSpellEffect` 5,023, `GetFirstEffect`/`GetNextEffect` 488 each, `GetEffectType` 469), and some of them run saving throws.

The three reference engines (pinned commits of `docs/UPSTREAM.md`) give little: xoreos has no effects; reone stores an effect, a duration type and a float duration and implements only damage and death; KotOR.js stores the original's effect struct (type, sub type, duration, creator, spell id, integer list), unpacks links, iterates per script instance, and leaves most kinds as stubs. None has stacking rules, caps or a derived view that reads effects (`specs/effects.md` section 1).

K1CP call sites of the constructors: `EffectVisualEffect` 582, `EffectHeal` 360, `EffectResurrection` 298, `EffectBeam` 226, `EffectDamage` 181, `EffectDeath` 177, `EffectLinkEffects` 98, `EffectChoke` 52, `EffectHealForcePoints` 40, `EffectAbilityIncrease` 40, `EffectForcePushTargeted` 31, `EffectPoison` 27, `EffectDroidStun` 25, `EffectHorrified` 21, `EffectDamageResistance` 20, `EffectAssuredHit` 19, `EffectForcePushed` 18, `EffectDisguise` 17, `EffectSleep` 15, `EffectForceFizzle` 14, `EffectSavingThrowIncrease` 12, `EffectDamageImmunityIncrease` 11, `EffectStunned`, `EffectParalyze` and `EffectDamageIncrease` 10 each, `EffectCutSceneParalyze` 8, `EffectAttackIncrease` 8, `EffectMovementSpeedIncrease`/`Decrease` 7 each, `EffectDamageForcePoints` 7, `EffectACDecrease` 7, `EffectAbilityDecrease` 6, `EffectACIncrease` 6, and fewer for the rest.

## Decision

1. **Effects.** An effect ([`crate::effects::Effect`]) is world state: its kind with its numbers, the creator (`OBJECT_SELF` of the applying script), the spell id, the duration type (temporary or permanent; an instant effect is never kept), the expiry tick of a temporary one, the sub type, its link group, the engine handle it was applied from, and the tick it arrived. One list per creature, in arrival order; ids come from one counter per world and are never reused. The world holds the lists in one field (`World::effects`), not the entity.
   - **Built** (30 constructors): `EffectHeal`, `EffectResurrection`, `EffectDamage`, `EffectDeath`, `EffectHealForcePoints`, `EffectDamageForcePoints` (instant kinds); `EffectAbilityIncrease`/`Decrease`, `EffectACIncrease`/`Decrease`, `EffectAttackIncrease`/`Decrease`, `EffectDamageIncrease`/`Decrease`, `EffectSavingThrowIncrease`/`Decrease`, `EffectSkillIncrease`/`Decrease`, `EffectMovementSpeedIncrease`/`Decrease`, `EffectTemporaryHitpoints`, `EffectTemporaryForcePoints`, and the state effects `EffectParalyze`, `EffectStunned`, `EffectDroidStun`, `EffectSleep`, `EffectHorrified`, `EffectCutSceneParalyze`, `EffectCutSceneStunned`, `EffectCutSceneHorrified` (lasting kinds). `EffectLinkEffects` applies the effects of both arguments as one link group; `MagicalEffect`, `SupernaturalEffect` and `ExtraordinaryEffect` set the sub type; `SetEffectIcon` passes its effect through.
   - **Counted only:** `EffectVisualEffect` and `EffectBeam` (presentation), the `Versus*` wrappers (their condition is not modelled, so applying them would be wrong), and every other constructor (`EffectChoke`, `EffectPoison`, `EffectForcePushTargeted`, `EffectAssuredHit`, `EffectDamageResistance`, ...), by name and reason (`EffectStats::not_applied`, also in the combat counters as before). Effects from items are counted until item properties exist (decision 7).
   - **Applying** (`ApplyEffectToObject`): an instant kind acts once and is not kept, whatever duration type it is given (counted when it had one). A lasting kind is kept: `DURATION_TYPE_TEMPORARY` until `now + round_half_even(fDuration × 60)` ticks, `DURATION_TYPE_PERMANENT` until removed; applied as `DURATION_TYPE_INSTANT` it does nothing and is counted. An unknown duration type is refused and counted. Effects reach only objects with a sheet; a door or placeable target is counted.
   - **Stacking:** every kept effect counts, nothing replaces another (no reference has a rule). The derived view sums bonuses, except that defence bonuses of one `AC_*_BONUS` kind other than dodge count only their highest (the d20 rule). Ability decreases stop at 3.
   - **Removal:** `RemoveEffect` removes the effect behind the handle with its link group, or every effect on the creature applied from that handle; `ClearAllEffects` removes every effect of `OBJECT_SELF`. Death does not remove effects (superseded by amendment 10: harmful lasting effects end at death).
   - **Temporary points:** `EffectTemporaryHitpoints` adds its points to the current hit points (ADR-0019 decision 6: effects write the sheet's current values); damage spends them first; spent, the effect leaves (`Depleted`); expired or removed, the points left are taken off (never below 1 for a living creature). `EffectTemporaryForcePoints` the same with Force points.
   - **State effects:** while one is on a creature it does not move and its action queue does not advance, except that a combat round in progress finishes (it is committed); its positive Dexterity does not count for its defence. The AI routine `GetIsDebilitated` (ADR-0022 amendment 1) answers `World::is_debilitated`.
   - **Speed:** `EffectMovementSpeedIncrease(n)` adds `n` percent below 100 and `n - 100` from 100 on (the declaration's rule); a decrease removes its percent and is deleted at 100 or more (the declaration); the speed is `100 + increases - decreases` percent of the creature's own, clamped to 0..400.
   - **Instant kinds:** heal up to the derived maximum (ignored on a corpse); resurrection gives a dead creature 1 hit point; Force points heal up to the maximum and drop to no less than 0; damage and death are ADR-0022's.

2. **Expiry in the tick order (amends ADR-0012 section 3).** Effect expiry is the first thing `World::step` does, after the tick advances and before the commands (as the locks of ADR-0014 are released first in phase 1): every effect whose expiry tick has come is removed, creature by creature in handle order and effect by effect in id order, each with `EffectRemoved { Expired }`. An effect applied at tick `t` for `d` ticks is in force for the rest of tick `t` and through tick `t + d - 1`. `World::apply` (the paused phase 1) does not run expiry. On a module transition the player's effects travel with the player and keep their absolute expiry ticks (the clock is the run's); the effects of a module left are kept with it, and their expiry ticks are shifted by the time the player was away when it is restored, as its job queue is (ADR-0023).

3. **The derived view (ADR-0019 decision 6).** `World::derived(id) -> Option<Derived>` builds the input of `cotoroid_rules::RulesTables::derive` from the sheet (class list, base abilities, skill ranks, the template's save bonuses and natural armour), the effect list (each kept effect's bonus) and the equipment (the armour in the body slot, else the creature armour slot, through its `baseitems.2da` row: `baseac` and the `dexbonus` cap). The rules crate computes effective ability scores and modifiers, the base attack bonus and the attack and damage bonuses of effects, the defence in parts (10, capped Dexterity, class defence, armour, natural armour, effects), the three saves in parts (class tables, ability, template bonus, effects; type-restricted bonuses kept apart), skill values (ranks + key ability modifier + skill effects), and the change of the maximum hit points (the Constitution modifier's change times the hit dice; current hit points are not changed). It is **computed on every read and never stored or saved**, so it is a pure function of its inputs and cannot go stale: an effect that arrives or leaves, armour that is equipped, a level gained is seen by the next read. This is how "recomputed when an input changes" is met without every writer of an input (items, saves, parties) having to invalidate a cache. Combat (ADR-0022 decision 4) reads it: attack bonus = base attack bonus + effective Strength (melee) or Dexterity (ranged) modifier + effect attack bonuses; defence = the derived parts; damage = dice + effective Strength modifier in melee + flat effect damage bonuses (`DAMAGE_BONUS_1`..`_5`; dice bonuses are counted). A source that adds nothing is left out of the event's modifier lists, so a fight without effects or armour has the v8 lists. `GetAbilityScore` and `GetMaxHitPoints` read the view; `GetCurrentHitPoints` is the sheet's (it holds temporary points).

4. **Feats and skills.** The sheet gains one field, `progression` (`Progression`: feats, skill ranks, experience, the template's `fortbonus`, `refbonus`, `willbonus` and `NaturalAC`), read from the template and its GIT instance (and from a save's creature structs) beside ADR-0019's fields: `FeatList` (`Feat`), `SkillList` (index = skill row, `Rank`), `Experience`. The player built from a spec gets the feats its classes grant automatically by its levels (`feat.2da` `<code>_list` and `<code>_granted` through the rules handle), no skill ranks and the experience the experience table asks for its level. `GetHasFeat` reads the feat list (`World::has_feat`, the one source the talent API's `knows_feat` also reads); `GetSkillRank` returns the derived skill value, `-1` for a skill outside the table or a non-creature; `GetHasSkill` is "at least one rank". **No feat changes the derived view:** `feat.2da` has no column that states a bonus (its columns are prerequisites, class lists, icons and links), so Great Fortitude, Toughness, Weapon Focus and the rest are counted, not applied.

5. **Saving throws.** `FortitudeSave`, `ReflexSave` and `WillSave` (K1 has all three, and `GetReflexAdjustedDamage`) roll one d20 from the combat dice (stream 2, ADR-0022 decision 4) at the moment the script calls them; the draw order is the order of the calls in the script phase. A natural 1 fails, a natural 20 succeeds, otherwise `d20 + save >= DC`. The save is the derived view's, with the bonuses restricted to the call's save type. No immunity is modelled, so the result is 0 or 1 (2 is never returned). A non-creature fails without a roll. Each roll is `SavingThrowRolled` with its parts. `GetReflexAdjustedDamage` halves the damage (rounded down) on a successful Reflex save; evasion is a feat and not modelled. `GetFortitudeSavingThrow`, `GetReflexSavingThrow`, `GetWillSavingThrow`, `GetAC` and `GetAbilityModifier` read the view.

6. **Experience and level.** `GiveXPToCreature` adds to the sheet's experience, `SetXP` sets it, `GetXP` reads it; it never goes below 0. Level-up is amendment 1 below (originally out of scope): when the experience table (`exptable.2da`) gives a higher level than the creature's hit dice, the level is **pending**, counted and flagged in `ExperienceChanged`, and nothing else happens. `GivePlotXP` (27 call sites; it needs `plot.2da`) is not built.

7. **Saves (amends ADR-0021 decision 3).** A save start applies, from the saved player struct and every saved GIT creature that becomes an entity, the `EffectList` entries of the kinds of decision 1 with a temporary or permanent duration (the engine's type numbers and integer layouts as KotOR.js reads them): a temporary one expires `Duration` seconds after the start (the time left); temporary points are not added again; the creator is not restored and is counted. Equipped and innate effects (items), `SkipOnLoad` entries, other types (by number), effects of objects that are not creatures and of creatures that are not spawned are counted (`effects.*` categories of the not-applied report). The feats, skills and experience of saved creatures come through decision 4's sheet reader; `feat_list`, `skill_list` and `effect_list` leave the not-applied categories. A Cotoroid save stores the effect lists, the id counter and the iteration cursors (`World::saved_effects`/`restore_effects`, serde; ADR-0012 section 10); the derived view is never saved.

8. **The effect routines** (`crates/cotoroid-core/src/script/effect_routines.rs`, chained by `all_tables()`; 25 routines): `GetFirstEffect`, `GetNextEffect` (one cursor per creature, the id of the effect last returned, so removing the current one does not skip the next), `RemoveEffect`, `ClearAllEffects`, `GetEffectType` (`EFFECT_TYPE_*` by name; the horror kinds answer `EFFECT_TYPE_FRIGHTENED`, the instant kinds `EFFECT_TYPE_INVALIDEFFECT`; constructed but unapplied effects answer by constructor), `GetEffectCreator`, `GetEffectSpellId` (`-1`: no script runs as a spell before Force powers), `GetEffectDurationType`, `GetEffectSubType`, `GetHasSpellEffect`, `GetHasFeat`, `GetSkillRank`, `GetHasSkill`, `GetAbilityModifier`, `GetAC`, `GetFortitudeSavingThrow`, `GetReflexSavingThrow`, `GetWillSavingThrow`, `FortitudeSave`, `ReflexSave`, `WillSave`, `GetReflexAdjustedDamage`, `GiveXPToCreature`, `SetXP`, `GetXP`. `ApplyEffectToObject` stays in `combat_routines.rs` and calls `World::apply_effect_record`. `GetIsDebilitated` belongs to the AI routines (decision 1).

9. **Protocol v9 additions** (marked "v9"; united with ADR-0027's and the ADR-0025 amendment's): the events `EffectApplied` (target, id, kind, numbers, creator, spell id, duration, expiry), `EffectRemoved` (target, id, kind, reason `Expired | Removed | Cleared | Depleted`), `SavingThrowRolled` (creature, save, DC, save type, roll, bonus, modifiers, result) and `ExperienceChanged` (creature, experience, change, level pending); the types `EffectKind` (the 30 built kinds), `EffectDuration`, `EffectEnd`, `SaveKind`, `SaveResult`; and the `ModifierSource` variants `ClassSave`, `Constitution`, `Wisdom`, `TemplateBonus`, `Effect`, `Armour`, `NaturalArmour`. `PROTOCOL_VERSION` is 9.

## Consequences

- Every hash changes (v9; and on content, effects, saving throws and experience now act and are reported). The first duel's rolls keep their dice but its modifiers change where content gives armour, natural armour or effects.
- Static frequency-weighted coverage rises from 78.74% to 82.01% of K1CP call sites (vanilla 78.46% to 81.75%).
- The sheet's serde shape gains `progression` (default when absent, so an older sheet reads).
- 25 behaviours are provisional, each a named constant or one branch pinned by a test.
- The largest effect-adjacent gap is `GetHasSpell` (21,718 call sites): known Force powers, for a later powers change.

## Alternatives considered

- **A cached derived view invalidated on change.** Rejected: every writer of an input (equip and unequip, the party, the save overlay, effects) would have to invalidate it, and a missed invalidation is a silent desync; computing on read costs a few table lookups per read and cannot go stale.
- **The effect list on the entity** (one more `Entity` field). Rejected for the merge: a world-level map keyed by entity keeps `world.rs` to one field and lets the save and transition code move lists by id.
- **Temporary hit points as a separate pool outside the sheet.** Rejected: ADR-0019 decision 6 says effects write the current values; adding to the current hit points keeps `GetCurrentHitPoints` and death one rule.
- **Refusing a whole link when one child is not modelled.** Rejected: KotOR.js applies the children separately; a visual effect linked with a paralysis would otherwise lose the paralysis.
- **Feat bonuses by feat constant** (`FEAT_GREAT_FORTITUDE` +2 and so on). Rejected: the tables do not state them, and a list of named feats in engine code is the kind of hard-coded rule AGENTS.md rule 7 forbids without evidence; counted until a probe or a table gives them.
- **A per-script iteration cursor** (KotOR.js). Not chosen: the per-creature cursor of reone is simpler and gives the same answers for the one-script loops content uses; provisional.

---

## Amendment 1: Level-up (protocol v10)

- **Status:** Accepted (2026-10-23; some rules are provisional).
- **Amends:**
  - decision 6 above (level-up is no longer out of scope: a pending level is taken);
  - ADR-0019 decision 1 (the sheet's `progression` gains unspent skill points, unspent feat and power picks and the powers taken at level-up) and decision 5 (the hit-point rule runs through the rules handle's `level_gain`, the same arithmetic as the player builder's);
  - ADR-0010 (protocol v10: `CoreCommand::LevelUp`, `LevelUpChoices`, `LevelUpRefusal`, `RejectReason::CannotLevelUp`, `CoreEvent::LevelGained`; shared with other changes of the same protocol version, each marking its own).
- **Builds on:** ADR-0006 (integers only), ADR-0013 (command identity and results), ADR-0014 (the party check), ADR-0022 decision 1 (the rules handle).
- **Spec:** `specs/creature.md` section 8.

### Context

Experience marked a level pending and nothing else. The tables to take the level exist in `cotoroid-rules` (`calc.rs`: hit die, attack and save tables, `featgain`, `classpowergain`, `feat`, `skills`, `exptable`), but nothing combined them. K1CP uses `GetHitDice` 1,971 times and `GetLevelByClass` 1,821 times (the new level must show there) and `ShowLevelUpGUI` once; original saves hold started players with a pending level.

The reference engines give little: reone's character creation spends level-1 skill points and nothing more; KotOR.js reads `featgain` and `classpowergain` into per-class arrays and never consumes them; xoreos has no rules layer. The arithmetic is therefore `cotoroid-rules'` (`specs/rules-data.md`), and the choices below are provisional and registered.

### Decision

1. **A pending level.** A creature has one when it has at least one class and the experience table gives its experience a higher level than its hit dice (`World::pending_level`). It is computed on every read from the sheet and the rules handle and never stored, so a save, `SetXP` and `GiveXPToCreature` all agree. The level cap is the tables' (`RulesTables::level_cap`, 20 on K1CP content): a creature at the cap is refused (`AtLevelCap`).

2. **The gain of one level** (`cotoroid_rules::levelup`, `RulesTables::level_gain`; pure and hand-computed in `crates/cotoroid-rules/tests/levelup.rs`):
   - **Hit points:** the class's hit die plus the creature's **base** Constitution modifier (effects do not count, the derived view adds the change an effect makes to the maximum on its own, ADR-0026 decision 3). It is the arithmetic of ADR-0019 decision 5, so a player built at level `n` and a player who took `n - 1` levels have the same maximum. A gain below 1 is raised to 1 (character creation leaves it unfloored). The maximum and the current hit points both rise by it; the creature is not healed otherwise.
   - **Force points:** the class's `forcedie`, to the maximum and the current points (open: no ability modifier).
   - **Attack bonus and saves:** the class tables at the new class level minus the old (reported in the event; the sheet stores neither, the derived view reads the class list).
   - **Feats granted:** `feat.2da` feats with `<code>_list` 3 and `<code>_granted` equal to the **new class level** (`feats_granted_at`, exact), in table order; a new class therefore grants its level-1 feats.
   - **Feat picks:** `featgain` row `class level - 1`, `<code>_reg` and `<code>_bon`.
   - **Skill points:** `max(1, (skillpointbase + base Intelligence modifier) / 2)`, without the first-level multiple.
   - **Power picks:** `classpowergain`, row `class level - 1`, the column named by `spellgaintable`; 0 for a class without one.

3. **The command.** `CoreCommand::LevelUp { actor, choices }` acts at once in phase 1 (with the item commands, in submission order), is admissible while paused (a level screen opens with the game paused), has no command class (no lock blocks it) and queues no action (`Accepted { action: None }`). The actor check is ADR-0014's first two steps (exists, in the party); then, in order, `NotACreature`, `Dead`, `NoRules`, `AtLevelCap`, `NoPendingLevel`, `BadClass`, `BadSkill`, `NotEnoughSkillPoints`, `BadFeat`, `BadPower` (`RejectReason::CannotLevelUp`). A refused command changes nothing. One command takes one level; several pending levels take several commands.

4. **The choices** (`LevelUpChoices`, table rows only, serde with every field optional):
   - `class`: the class row the level goes in; `None` takes the last class of the sheet's list. A class the creature already holds always qualifies; a new class must have `playerclass` set and fit in the three-class sheet (`BadClass`). There is no experience penalty for a second class and no alignment check.
   - `skills`: `(skill row, ranks)`. A skill is trainable when it is a class skill of the class or has `allclassescanuse`; a rank costs 1 point for a class skill and 2 otherwise (`calc.rs`); the rank cap is `character level + 3` for a class skill and half of that, rounded down, otherwise, with the **new** total level; the cost must fit in the unspent points plus this level's.
   - `feats`: `feat.2da` rows. Each takes a regular pick if one is left and the feat is listed for regular picks (`<code>_list` 0 or 1), else a bonus pick (1 or 2). The feat must not be held (the automatic grants of this level count as held), and its prerequisites must hold: `mincharlevel` against the new level, `prereqfeat1` and `prereqfeat2`, one of `orreqfeat0..4` when any is listed, at least one rank in `reqskill`; a placeholder row never qualifies.
   - `powers`: `spells.2da` rows. A power qualifies when its `usertype` is 1, it is not known, the column of `spells` that the lowercase class label ends with gives a level not above the new level (no such column: no gate), its `masterspell` is known, and every spell of its `prerequisites` (row numbers joined by `_`) is known.
   - `fill_automatic`: after the named picks, the automatic policy spends what is left (decision 5).
   - **Unspent points and picks stay** on the sheet (`Progression::skill_points`, `feat_picks`, `power_picks`) and add to the next level's. `SkillPoints` of a template or a saved creature is read into `skill_points`.

5. **The automatic policy** (`LevelUpPolicy::Automatic`, a run setting, not saved; `module run --level-up auto`) takes every pending level of `World::level_up_subjects` at the end of the tick that made it pending (after the script phase, before a transition), in the default class, spending everything by the policy of `cotoroid_rules::levelup`. It is deterministic, uses no random number and reads no `_recom`/`_reco` column: it is for the bot and for runs with no choices and **not a claim about the original's recommended picks**.
   - **Skills:** passes over the class skills in table order, each skill getting at most one rank a pass, until nothing can be bought; then the same over the other trainable skills (cost 2).
   - **Feats:** for each regular pick, then each bonus pick, the first feat in table order that qualifies; a feat picked earlier counts as held for the next.
   - **Powers:** for each pick, the first learnable power in table order.
   - What cannot be spent (no feat or power qualifies, a point is short of a cost) stays unspent.

6. **Who levels.** The player and the party members. The command's party check is `ControlState::in_party`, so ADR-0027's members qualify when they join the party; the policy levels `World::level_up_subjects`, which returns the player and is the one place the party code adds its members to at merge (in party order). A member's experience is the sheet's; whether the party shares experience is ADR-0027's business. Creatures outside the party never level.

7. **What content sees afterwards.** Everything reads the sheet: `GetHitDice`, `GetLevelByClass`, `GetClassByPosition`, `GetLevelByPosition`, `GetMaxHitPoints` (through the derived view), `GetMaxForcePoints`, `GetHasFeat`, `GetSkillRank`, the three saving-throw routines and `FortitudeSave` and its kin, `GetAC`, and combat's attack bonus (`tests/levelup.rs::the_content_sees_the_new_level`). `ShowLevelUpGUI` (1 K1CP call site) answers TRUE exactly when the player has a pending level, counts the call, and leaves the level to a `LevelUp` command or the policy.

8. **Multiclass and the Jedi transition.** The sheet holds up to three classes (ADR-0019). In K1 the Jedi classes have their own rows (`classes.2da` rows 3 to 5, `playerclass` set) and their automatic feats are keyed by **class level** (the Jedi Guardian grants 7 feats at class level 1, 2 at 6 and 2 at 12 on K1CP's tables), which says that Jedi training is a new class entry at class level 1 beside the base class, not a replacement. The engine therefore needs nothing special: `LevelUp` with `class` set to the Jedi row adds the class. **What triggers the transition in the original** (a script, a screen, the first level after a story event) is not known and is not built: it is a content-driven choice that a frontend or the bot makes by sending that command. Deferred: the experience and level rules of a multiclass character, if the original has any.

9. **Force powers.** Powers taken at level-up are written through `World::grant_level_up_powers` and read through `World::known_level_up_powers`, which are thin wrappers over the known-powers store of ADR-0028 (`World::learn_power` and `World::known_powers`; the sheet's one `progression.powers` list, which also holds the powers of the template's class lists and of the player spec). The level-up code reads and writes nothing else of the store.

10. **Protocol v10 additions** (marked "v10"): `CoreCommand::LevelUp`, `LevelUpChoices`, `LevelUpRefusal` (10 reasons), `RejectReason::CannotLevelUp`, `CoreEvent::LevelGained` (class, class level, level, hit points, maximum, Force points, attack and save changes, skill points and ranks, feat picks and feats, power picks and powers, `automatic`). `PROTOCOL_VERSION` is 10. `admissible_while_paused` is true and `class()` is `None` for `LevelUp`.

11. **Saved state.** The sheet's serde shape gains four `progression` fields, all with defaults (an older sheet reads). The policy, the counters and the forced experience of a test are run settings and are not saved.

### Consequences

- Every hash changes with the protocol version (v10). A run without `--level-up` or `--force-xp` changes nothing else: no level is taken without a command or the policy.
- `ExperienceChanged.level_pending` keeps its meaning (the table gives a higher level than the hit dice); it is now followed by `LevelGained` when the level is taken.
- 16 behaviours are provisional, each a named constant or one branch pinned by a test.
- A run can take a real player through levels on both profiles and on original saves.

### Alternatives considered

- **Level on the experience change** (the original's feel for a bot). Rejected as the default: a pending level is a state a screen shows, `ShowLevelUpGUI` presumes it, and a run that wants it opts in with the policy.
- **A stored `pending` flag.** Rejected for the reason decision 3 of the parent ADR gives for the derived view: every writer of experience or classes would have to maintain it; computing from the sheet cannot go stale.
- **The Constitution modifier of the derived view for the hit points.** Rejected: a temporary effect would then add permanent hit points.
- **One command taking all pending levels.** Rejected: the choices (skills, feats, powers) are per level.
- **Reading `_recom`/`_reco` for the automatic picks.** Rejected: the columns' meaning rests on one reference, and the policy must not claim to be the original's advice.
- **Hardcoding the three Jedi classes for the transition.** Rejected by AGENTS.md rule 7; the class a level goes in is data (a row number in the command).

## Amendment 2 (2026-10-26): the level-up policy and the forced experience travel across a module change

- **Status:** Accepted. Implemented in `World::carry_from` (`crates/cotoroid-core/src/transition.rs`). No protocol, save or fingerprint change: the level-up part of the world was not saved and still is not.
- **Evidence.** `module run --level-up auto --force-xp T:N` in a run that crosses a module change: the new world started with the manual policy and no forced experience, so the experience forced after the change was never given (`forced experience 0` in the run report) and pending levels after it were not taken. The player is the same creature in both worlds.
- **Decision.** A module change carries the whole level-up part of the world (policy, counters, forced list) into the new world; a forced entry that names the old player names the new one. Runs that never reach a pending level after a change are unchanged.
- **Test.** `the_level_up_policy_and_the_experience_still_to_be_forced_travel_with_the_player` in `crates/cotoroid-core/tests/transitions.rs` (fails with the carry removed, checked). `specs/transitions.md`, row "Carried".

## Amendment 3 (2026-10-26): held poses for creatures under state effects

- **Status:** Accepted. Implemented in `crates/cotoroid-core/src/effects/pose.rs` and `crates/cotoroid-frontend/src/stepper/pose.rs`. No protocol, save-schema, converter or cache change: the pose is an `AnimationStarted` cue, and after a load it is derived from the saved effect list.
- **Context.** A creature under a paralyse, stun, sleep or horror effect neither moves nor acts, but its model kept playing its idle. The converted creature models carry `paralyzed`, `sleep`, `horror` and `spasm` clips.
- **Decisions.**
  1. **Clips.** Paralysis, stun and their cutscene kinds `paralyzed`; sleep `sleep`; horror and the cutscene horror `horror`; droid stun `spasm`. Named constants in `effects/pose.rs`. A model that has animations but lacks the clip uses `paralyzed`; one with neither shows no pose (the effect still holds). A model whose animations are unknown gets the first candidate. Not mapped: `choke`, `pauseinj`, `prone` (no modelled effect uses them).
  2. **Priority.** A fixed rank: paralysis, stun, droid stun, sleep, horror (a cutscene kind ranks as its plain state). Not the newest: a weaker effect applied later never changes the pose, and the pose of the effects that remain returns when the stronger one leaves.
  3. **Cues.** When the pose shown changes, the core emits an `AnimationStarted` right after the `EffectApplied` or `EffectRemoved` event of the change: `looping: true`, `ticks: None`, `speed_milli: 1000` for a pose; when no pose is left, the ended clip with `looping: false`, `ticks: Some(0)`, which the adapter reads as a cue that is already over, so the creature's normal animation shows. A pose has no length even for a temporary effect: the end is always a cue, so an early removal, a dispel and `ClearAllEffects` need no special case, and a longer second effect does not restart the loop. The pose of a creature is noted once for everything that leaves it in one tick. A corpse shows no pose and an effect that leaves or arrives on a corpse says nothing; a creature raised by `EffectResurrection` under a kept effect gets its pose cue again.
  4. **Reactions.** The pose wins. A creature that shows a pose plays no hit, dodge or parry reaction: `arbitrate_reaction` skips it (`BusyReactionActive`; no new `ReactionSkippedReason`, which would be a protocol change), a reaction already pending is dropped when it is due, and no paired melee exchange is chosen against it. A power that stuns and damages in one step therefore leaves the pose.
  5. **After a load.** Nothing is saved. `World::held_pose_cues` derives the cues from the effect list. The Godot adapter calls it when a `Stepper` is made from a world (every native-save restore and every original-save start goes through `Stepper::with_world`) and after a module change, and after every tick it puts the pose back where a held creature has no live cue (an ended staging, a one-shot cue that ran out). The adapter's drops of open loops (a conversation node or end, `ClearAllActions`, a creature that starts to move) keep a cue that is the pose its creature still shows.
  6. **A round in progress.** Unchanged: a held creature's committed combat round finishes and lands its hit; presentation only, its pose cue replaces the swing clip from the tick it is held.
- **Gameplay.** Unchanged. The pose reads the effect list and the model's clip names and writes events only; `poses_change_presentation_only_gameplay_is_the_same` compares a fight with and without the clips in the model. The one gameplay-adjacent choice is the reaction skip, which changes the `CombatRoundVisual` reaction fields and which clip the attacker uses (no paired clip) against a held defender.
- **Alternatives.** A `ticks: Some(remaining)` pose for temporary effects: restarts the loop whenever another effect changes the end and still needs an end cue for early removal. A new protocol field or a `CueEnded` event: a protocol bump. Reading the effect list in the adapter instead of cues: hides the pose from the event stream, the bot and the hashes. A flinch before the pose: the adapter has no way to resume a pose after a one-shot cue without the per-tick restore, and the flinch has no content evidence.
- **Tests.** `crates/cotoroid-core/tests/effects_poses.rs` (15 tests); `stepper::pose::tests` in `crates/cotoroid-godot` (5 tests).

## Amendment 4 (2026-10-28): party members level by the same policy, with recommended picks

- **Status:** Accepted; the decision and its evidence are ADR-0027 amendment 4. No protocol, save or fingerprint change.
- **Amends:** amendment 1 decision 6 (who levels): a party member's pending levels follow the player's policy: without `--level-up auto` they stay pending for the level-up screen (`LevelUp` for that actor); under it the member takes them at the end of the tick by the **recommended** picks (`cotoroid_rules::recommended`: feats by `<code>_recom`, skills by `<code>_reco`, powers by `light_recom`/`dark_recom`, ability points to the highest ability), not the table-order picks of decision 5; the hit-point, Force-point, save, attack and granted-feat arithmetic is unchanged. The player's automatic policy and the options query keep the table-order picks. `World::change_experience` hands the party's members 80 % of experience added to the player (decision 6 left whether the party shares experience to ADR-0027).
- **Tests.** `crates/cotoroid-rules/tests/recommended.rs`, `crates/cotoroid-core/tests/party_levels.rs`.

## Amendment 5 (2026-10-28): experience for kills

- **Status:** Accepted (the guessed parts are provisional). Implemented in `crates/cotoroid-core/src/effects/kill_xp.rs` and `cotoroid_rules::RulesTables::kill_experience`. **No protocol change** (the award is an ordinary `ExperienceChanged`), no new save file format, the content fingerprint goes from `cotoroid-content-v9` to `cotoroid-content-v10` (ADR-0031 amendment 13; the field is treated as a save-schema change). **One saved field is added:** `Progression::challenge_rating`, the creature's `ChallengeRating` in hundredths, written only when it is not 0 (the pattern of `good_evil`, ADR-0019 amendment 2): a save made before this amendment reads as 0 and re-encodes to the same bytes. The digests of the spawn templates in a Cotoroid save's manifest hash the sheet, so a save or recording made by a v9 build is refused up front by the fingerprint bump and is remade. Read as a save-schema change under AGENTS.md rule 9, this amendment is the ADR for it.
- **Amends:** the statement that `GiveXPToCreature`, `GivePlotXP` and the test-only forced experience are the only sources of a player's experience, and ADR-0027 amendment 4 (the 80 % share applies to what a kill pays as to any other gain).

### Evidence

Everything about the original comes from game content and original saves; the reference engines have nothing (reone's `Creature::giveXP` is called only by `GiveXPToCreature` and nothing on a death; KotOR.js loads `xptable` into `SWRuleSet.xpTable` and never reads it; xoreos has no K1 rules layer). Counts and numbers only.

1. **The tables.** `xptable.2da` (K1CP) has 20 rows (`level` 1 to 20) and 21 columns `c0` to `c20`. Along a row the award rises with the column (level 4: 20, 25, 75, 150, 250, 350, ...); down a column it falls with the level (`c4`: 400, 350, 300, 250, 200, 150, 100, 75, 50, then 40), with a floor of 20 at `c0` from level 3. Rows are levels, columns are challenge ratings. `exptable` thresholds are `n(n-1)/2 x 1000`.
2. **The creatures.** Every UTC and every creature struct in a save has `ChallengeRating`, a FLOAT. Over original saves the values are 0.33, 0.5, 1 to 12, 14 to 18, 20, 65 and 75; only 0.33 and 0.5 are fractional. A rating is not the creature's level (rating 6 at level 12, rating 4 at level 1).
3. **Scripts do not pay for ordinary kills.** `GiveXPToCreature` has call sites in 770 winning scripts and `GivePlotXP` in 26, but the ones on a death are a dozen plot deaths (script names ending in a death or a kill). No default creature death script calls either. An ordinary kill is paid by the engine. Public walkthroughs give quest and duel awards as fixed numbers and never a number per kill.
4. **The saves.** One long playthrough has consecutive saves, played in order. Dead creatures leave a module's saved state quickly, so a kill is read as a creature of the module alive in one save and absent or at 0 hit points in the next, with the player's experience before and after. Pairs of consecutive saves in one module lose a creature of the hostile or neutral standard factions. Four are clean (everything that vanished is an enemy, nothing else changed) and each experience difference equals one table sum exactly:

   | Pair | Experience before to after | Kills (rating) | Row | Table sum | Difference |
   |---|---|---|---|---|---|
   | A | 7,485 to 7,785 | 2, 2, 3 | level 4 | 75 + 75 + 150 = **300** | **300** |
   | B | 21,695 to 22,695 | 4, 4, 6, 8 | level 7 | 100 + 100 + 300 + 500 = **1,000** | **1,000** |
   | C | 32,765 to 33,315 | 9 (one of two named enemies that vanished) | level 8 | **550** | **550** |
   | D | 128,911 to 128,961 | 6 | level 16 | **50** | **50** |

   Others fit with the difference at or above the sum, the surplus being quest awards: pair E (19 enemies of rating 4, 2 of rating 1, 3 of rating 6 at level 8: 2,225, or 2,250 with one neutral creature of rating 1, against 2,285) and pair F (3,375 against 3,855). Where the sum is above the difference, a creature that vanished was not killed (duel opponents, an enemy removed by a script).
5. **Which level.** In pairs B and C the player's *character level* is still 4 (the levels the experience had reached were not taken), and the sums fit only the level the **experience** reaches in `exptable` (7 and 8); the character level would give 1,600 for pair B (and 6,150 for pair E). The row is the experience level, taken or pending.
6. **The party.** The party had 2 members at pair A and 3 at the other three pairs, and the full cell was paid: nothing is divided by the size of the party. A companion's rise is 80 % of the player's (ADR-0027 amendment 4, 170 of 173).

### The rule

When a creature dies, the player gains `xptable[row][column]`: the row is the level the player's *current experience* reaches in `exptable` (capped at the table's last row) and the column is the dead creature's `ChallengeRating` rounded down (capped at `c20`), provided

1. the **killer is a party member** (the player or a companion; a death with no killer, a killer outside the party, and a trap or script with no source pay nothing);
2. the dead creature is **not a party member** and is **hostile to the killer** (`hostility(victim, killer)` is `Hostile`, reputation 0 to 10, as `GetIsEnemy`);
3. its rating is above 0 and the cell is not blank.

The player receives the whole cell whoever of the party struck the blow, and the other members 80 % of it through `World::change_experience`. The award is paid in the tick of the death, after `Died`. Pending levels are taken by the level-up policy as for any experience.

### What is guessed

- **The column of a fractional rating.** Ratings 0.33 and 0.5 are read as column 0 (round down). No clean pair has a kill of a fractional rating. Reading 0.5 as column 1 would pay 5 more from level 3 (20 against 25), 50 more at level 2 and 25 more at level 1.
- **A rating of 0** pays nothing (Cotoroid-made creatures have none; no saved creature has a rating below 0.33).
- **A neutral creature that content turned hostile** pays (the named enemy of pair C was neutral in the save before); one that stays neutral or friendly pays nothing. Duel opponents (ratings 5, 7 and 9 at level 8, 1,050 by the table) paid nothing in another pair (520, of which the walkthrough's duel awards explain 385); the duels do not end in deaths.
- **A death by a script with no source**, and **a kill by a creature outside the party** (an ally droid, a summon) pay nothing. The walkthroughs say a repaired droid's kills are credited to the player; not modelled.
- **The experience level for the row** is certain from two pairs.
- A creature that dies twice (raised and killed again) pays twice.
- **Plot deaths.** A dozen scripts award their own experience on a plot creature's death. Whether the original also pays the table is not known (pair C shows a named enemy killed for the table value alone). Cotoroid pays both.

### Consequences

- Every run hash after the first kill moves.
- `World::kill` calls `award_kill_experience`; `EffectStats` gains eight counters (not saved, `serde(skip)`).
- A frontend sees the award as `ExperienceChanged`; a kill-specific event was not needed.

### Tests

`crates/cotoroid-rules/tests/formulas.rs` (`kill_experience_*`, three) and `crates/cotoroid-core/tests/kill_experience.rs` (eleven: the cell of the level and the rating, fractional ratings, the experience level against the character level, no rating and no cell, a friendly creature, a death with no killer, a companion's kill and the 80 % share, a kill by a creature outside the party, a Cotoroid save round trip with the rating, the automatic policy taking the levels).

## Amendment 6 (2026-10-30): passive feats and the effects with a rule

- **Status:** Accepted (some rules are provisional). Implemented in `crates/cotoroid-core/src/effects/rules.rs`. Supersedes decision 4's "no feat changes the view" and decision 5's "no immunity is modelled".
- **Decision.**
  1. **Feats.** The passive feats of `effects::rules::PASSIVE_FEATS` add bonuses to the derived view (the conditioning and Jedi defence chains to the saves, the toughness chain to the maximum hit points); the weapon focus and specialisation feats are read from the wielded weapon's `baseitems.2da` row (`focfeat`, `specfeat`) and shown in the combat log as `ModifierSource::Feat`. Proficiency and the implant level are queries (`is_proficient`, `implant_level`) for the equip rules; the derived view does not apply a penalty for missing proficiency.
  2. **New `EffectKind`s:** Poison, Immunity, Damage Resistance, Damage Reduction, Damage Immunity Increase/Decrease, Regenerate, Haste, Slow, Concealment, Miss Chance, Disguise, Assured Hit, Assured Deflection, Invisibility, True Seeing, See Invisible, Entangle, Frightened, Force Resistance Increase/Decrease, Spell Immunity, Modify Attacks, and the state `StateKind::Choked` (`EffectChoke`; holds like paralysis, shows the generic held pose, ranked first).
  3. **Immunity.** An effect (or `EffectDeath`) whose kind maps to an `IMMUNITY_TYPE_*` is not applied to a creature immune to it (an `EffectImmunity`, or a Force immunity feat); counted as `constructor:immune`. Cutscene states are never stopped.
  4. **Damage** passes immunity percent, resistance and reduction in that order before hit points and temporary hit points (`combat/damage.rs`). A limited resistance or reduction ends (`Depleted`) when its limit is spent.
  5. **Attacks.** `resolve_with` takes the `AttackEffects` of the attack: an assured hit hits; a deflected ranged attack misses; a hit with a miss chance draws one d100 right after the attack d20. With no effect the draw order is exactly the old one. Haste and Modify Attacks add attacks to the round (one line in `plan_attacks`); slow takes haste's away.
  6. **Over time.** Poison and regenerate act in `effects_phase` after the expiry, in handle and id order.
  7. **Speed.** Haste adds 50 and slow takes 50 off the speed percent (the clamp of decision 1 holds); entangle sets walk and run speed to 0.
- **Provisional:** every number of decisions 1, 4 (the order), 5 (the 50 per cent for an unseen target, haste's +1/slow's -1 to attack, dodge and Reflex), 6 (poison strengths) and 7.
- **Protocol (v29, no bump by this part):** `EffectKind` gains `Poison`, `Immunity`, `DamageResistance`, `DamageReduction`, `DamageImmunityIncrease`, `DamageImmunityDecrease`, `Regenerate`, `Haste`, `Slow`, `Concealment`, `MissChance`, `Disguise`, `AssuredHit`, `AssuredDeflection`, `Invisibility`, `TrueSeeing`, `SeeInvisible`, `Entangle`, `Frightened`, `ForceResistanceIncrease`, `ForceResistanceDecrease`, `SpellImmunity`, `ModifyAttacks` and `Choke` (it is `#[non_exhaustive]`; ordinary messages are unchanged on the wire); `ModifierSource` gains `Feat`.
- **Save:** ADR-0031 amendment 19 (fingerprint v15).
- **Not done:** reading the new effect types from an original save (`saved.rs` still reads the types it read); Force Push, Force Fizzle, Force Shield and the other power visuals; Confused.

## Amendment 7 (2026-10-30): `AddMultiClass`, the class change to Jedi

- **Status:** Accepted (provisional rule: the class change forces the next level). Closes the deferred half of decision 8 (what triggers the transition). No protocol or fingerprint change; one saved sheet field that is skipped while empty.
- **Evidence.** `AddMultiClass` has 4 K1CP call sites (declaration: "add a new class to any creature object"). A public walkthrough says the player chooses the Jedi class and then levels up in it; the Jedi rows of `classes.2da` are `playerclass`, with their feats keyed by class level.
- **Decision.**
  1. `AddMultiClass(class, creature)` sets `CreatureSheet::class_change`. It checks that the creature has a sheet, that the row is a class (`playerclass`) and, when the class is not held, that the list has room (three classes).
  2. The creature's **next level-up** is taken in that class: `default_class` returns it, the level-up options offer it alone, and a `LevelUp` naming another class is refused `BadClass`. Taking the level adds the class at class level 1 and clears the field. The level itself is still pending only by experience (no penalty).
  3. The gain is the existing multiclass arithmetic of `RulesTables::level_gain`: the new class's hit die, Force die, feat grants, feat and power picks and skill points; the attack bonus and saves are the sum over the class list, so the iterative attacks read the summed bonus.
  4. Later levels continue in the last class. `GetClassByPosition`, `GetLevelByPosition` and `GetHitDice` read the list as before.
  5. An ignored call (no creature, bad row, a fourth class) changes nothing and is counted in `LevelUpStats::class_changes`.
- **Provisional:** that the change forces the next level (the original's exact rule is unknown); that it does not fill the level at once.
- **Save:** `class_change` is written only when set; an old save reads as none.
- **Tests.** `add_multi_class_then_the_next_level_is_taken_in_the_new_class`, `the_content_reads_both_classes_after_the_change`, `the_jedi_levels_give_force_points_and_add_to_the_summed_bonuses`, `a_call_that_cannot_apply_changes_nothing_and_is_counted`, `a_two_class_creature_and_a_pending_change_save_and_restore`, `the_level_up_screen_offers_only_the_last_class_after_a_change`, `the_sheet_without_a_pending_change_saves_the_bytes_it_saved_before_al_3`.

## Amendment 8 (2026-10-30): the remaining effect types

- **Status:** Accepted (some rules are provisional). Implemented in `crates/cotoroid-core/src/effects/remaining.rs`. Closes the left-over list of amendment 6 for every constructor K1CP builds, except the two presentation types.
- **Decision.**
  1. **New kinds:** `State(Pushed)` (`EffectForcePushed`), `State(Whirlwind)`, `ForcePushTargeted`, `ForceFizzle`, `ForceResisted`, `ForceShield`, `LightsaberThrow`, `BodyFuel`, `PsychicStatic`, `BlasterDeflectionIncrease`, `BlasterDeflectionDecrease` and `Confused`. `EffectKind::held_state` names the holding state of a kind (a state effect, or a targeted push); `Effect::is_state` and the held pose read it.
  2. **Instant kinds** gain the cues (`ForceFizzle`, `ForceResisted`, `LightsaberThrow`) and `BodyFuel`: they act at once and are never kept. A push applied as `DURATION_TYPE_INSTANT` moves its target and is not kept; applied with a duration it moves the target on arrival and is kept as a held state.
  3. **A push** throws its target 3 m (`PUSH_DISTANCE_MM`) away from the creator (or the location's centre) along the walkmesh (`resolve_step`), unless the targeted form ignores the direct-line test. It is stopped by `IMMUNITY_TYPE_KNOCKDOWN`.
  4. **A force shield** reads its row of `forceshields.2da` when applied (`World::shields`, content read at module load and on a restore, like the Pazaak decks) and soaks damage of its types before resistance and reduction (`mitigate_damage`).
  5. **Attacks:** a confused attacker has a 50 per cent miss chance and a ranged hit on a creature with blaster deflection is deflected with its net chance, both folded into `AttackEffects::miss_percent`; with no such effect the dice are drawn exactly as before.
  6. **Powers:** a creature under psychic static fails a Force power cast (`CastFailure::Silenced`); an item's use is not a Force power cast.
  7. **`UNMODELLED_TYPES`** keeps Visual and Beam (presentation) and the types no K1CP script constructs (Time Stop, Area of Effect, Force Jump, Spell Level Absorption, Dispel Magic All and Best).
- **Provisional (every number):** the push distance and its walkmesh stop, the knockdown and whirlwind clips, the shield's use of `damageflags` and `amount` only, body fuel's one-for-one conversion, psychic static as a Force silence, deflection per cent as given, the 50 per cent of confusion.
- **Protocol (no bump by this part):** `EffectKind` gains `ForcePushed`, `ForcePushTargeted`, `ForceFizzle`, `ForceResisted`, `ForceShield`, `LightsaberThrow`, `WhirlWind`, `BodyFuel`, `PsychicStatic`, `BlasterDeflectionIncrease`, `BlasterDeflectionDecrease` and `Confused`; `CastFailure` gains `Silenced` (both `#[non_exhaustive]`).
- **Save:** the new kinds are saved in the effect list as any kind is (serde); `forceshields.2da` is content and is not saved. No new field of the effect or world state, so no fingerprint change; the two flags of the routines (`ObjectsState::paused`, `button_mash`) are skipped while clear.
- **Not done:** reading the new effect types from an original save; the throw's and the whirlwind's damage (a script's own effects); presentation of the push as motion (the move is at once).
- **Tests:** `crates/cotoroid-core/tests/mechanics_69c.rs`, `tests/powers.rs` (`a_creature_under_psychic_static_cannot_cast_a_force_power`), `effects::remaining::tests`, `effects::kind::tests`.

## Amendment 9 (2026-11-01): skill points per level

- **Status:** Accepted (2026-11-01). Implemented in `cotoroid-rules` (`RulesTables::skill_points_for_level`), which level-up (`level_gain`) and every caller read.
- **Evidence:** new Quick characters made in the original game. A scout (`skillpointbase` 6) at Intelligence 14 had 20 skill points, and a scoundrel (base 8) at Intelligence 14 had 24. Public guides agree: 4, 12 and 16 at Intelligence 10, plus 4 for each point of the modifier. reone's `(skillpointbase + INT modifier) / 2`, used until now (`specs/rules-data.md` 4.6), gives 16 and 20.
- **Decision:** the points of one level are `max(1, skillpointbase / 2 + INT modifier)`, with truncating division of the base, multiplied by 4 for a new character's first level. The floor of 1 applies to the sum, as before. Whether the original floors the sum or the class term matters only below Intelligence 10, and it is not observed. The costs (1 for a class skill and 2 for a cross-class skill) and the caps (`level + 3`, halved for a cross-class skill) are unchanged. The scoundrel's 24 points buy exactly its observed 20 ranks at those costs.
- **Effect:** a level gives one point more for every two points of Intelligence modifier than before, and also one point more whenever the old sum was odd. The player and party members gain more skill points from a level-up with Intelligence above 11, and runs that level such a creature change. No protocol, save field or saved value changes: points already spent or held in `progression` stay as saved.
- **Tests:** `crates/cotoroid-rules/tests/formulas.rs` `skill_points_are_half_the_base_plus_the_int_modifier`, which pins 20 and 24, and the updated hand-computed gains in `tests/levelup.rs`.

## Amendment 10 (2026-11-01): harmful effects end at death

- **Status:** Accepted (2026-11-01).
- **Defect that prompted it:** a module's trap trigger poisons whoever walks over it. Death kept the poison, so a companion got up with 1 hit point (ADR-0027 amendment 8) and the next poison round killed them again. In a long automated run the player died 30 times, every 180 ticks.
- **Decision:**
  - A creature's death ends the effects `EffectKind::ends_at_death` names:
    - poison;
    - every decrease: ability, defence, attack, damage, saving throw, skill, speed, damage immunity, Force resistance, blaster deflection;
    - slow, entangle, frightened, confused and psychic static;
    - the state effects other than the three cutscene states.
  - Beneficial effects are kept. So are `EffectCutScene*` states, which are a script's staging. Whether the original also ends beneficial effects at death is not known, and it is not decided.
- **Where:** `World::kill` calls `clear_effects_at_death` right after `Died`. Each effect leaves with `EffectRemoved` and the existing reason `Cleared`, so there is no protocol change. It is counted under the key `death` of the removal counters; a new counter field would have changed the save bytes, and restores compare them.
- **Effects applied to a corpse** are still accepted and kept, as before. An effect that starts after a member gets up acts normally.
- **Save:** no schema change. Saves made before this build restore; a member who is dead in such a save keeps the effects it carried until it dies again.
- **Tests:** `crates/cotoroid-core/tests/mechanics_67a.rs` `death_ends_every_lasting_effect_but_the_cutscene_states_and_a_disguise_ef_21`. The two pose tests of `tests/effects_poses.rs` that rose under a state now use a cutscene state, which is kept.

## Amendment 11 (2026-11-01): beneficial effects end at death too

- **Status:** Accepted (2026-11-01).
- **Decision:** death ends every lasting effect, harmful or beneficial (amendment 10 ended only the harmful ones). Two kinds are kept:
  - the three `EffectCutScene*` states, which are a script's staging;
  - `EffectDisguise`, an appearance rather than a benefit or a penalty.
- Visual effects and beams are presentation and never were in the effect list, so they are not affected.
- **Where, save, protocol:** as amendment 10. `EffectKind::ends_at_death` is now "every kind but those"; the removals are still `Cleared` and counted under `death`.
- **Tests:** `crates/cotoroid-core/tests/mechanics_67a.rs` `death_ends_every_lasting_effect_but_the_cutscene_states_and_a_disguise_ef_21` (a +2 Strength now ends; the cutscene state and the disguise stay).

## Amendment 12 (2026-11-07): immunity and resistance work on each damage part

- **Status:** Accepted (2026-11-07; medium confidence; provisional). No protocol change (v39 stays), no fingerprint change. Amends the order of mitigation of decision 1 and amendment 6.
- **Decision.** `effects/rules.rs` `mitigate_parts` replaces `mitigate_damage`. A hit's damage is a list of parts, each with its own type. Per part: (1) net immunity: for a percentage p from 1 to 100 the part loses the greater of 1 and `floor(part * p / 100)` (it was `floor(part * (100 - p) / 100)` left); p of 0 removes nothing; a negative net is a vulnerability as before; (2) the force shield; (3) the **greatest** matching unlimited resistance, not the sum of them; (4) finite resistances with their capacity, as before; the part is clamped at 0. Damage reduction (Toughness) then takes from the sum of the parts, as before. Ten damage at 25% with a resistance of 5 leaves 3.
- **Global.** The new rounding and the greatest-not-sum rule apply to all damage, not only weapon bonuses. Unlimited resistances no longer add to `absorbed`.
- **Item cost values.** Immunity cost values 1 to 7 are 5, 10, 25, 50, 75, 90 and 100 per cent; resistance values 1 to 6 are 5, 10, 15, 20, 25 and 30 points of unlimited resistance. They are fallbacks used only when the cost table row gives no `value` or `amount`; a table value still wins.
- **Worn damage.** The flat damage-bonus property and the enhancement damage (values 1 to 5) are no longer worn `DamageIncrease` effects; the sheet's derived `damage_effects` do not include them. They are read at the hit (ADR-0022 amendment 16). `weapon_properties_apply_in_a_weapon_slot_and_follow_the_hand` and `enhancement_gives_attack_and_damage` were adjusted.
- **Regeneration effects.** Items' regenerate effects use an interval of 361 ticks (ADR-0025 amendment 11); Force-point recovery of the party is in ADR-0028 amendment 3. `EffectRegenerate` is unchanged.
- **Not covered.** Several immunities of one type, multi-type masks, finite-resistance units and vulnerabilities (outside the known rules); `ExtraDamage` and the Dark Guardian die (`mastery.rs`) are untouched.
- **Hashes.** Any hit against an immunity or a resistance changes.
- **Tests.** `crates/cotoroid-core/tests/item_properties.rs`: `immunity_comes_first_then_the_greatest_unlimited_resistance`, `item_immunity_and_resistance_cost_values_have_fixed_meanings`, `a_typed_bonus_meets_the_resistance_of_its_own_type`.

## Amendment 13 (2026-11-07): stored immunity and the greatest damage reduction

- **Status:** Accepted (2026-11-07; medium confidence; provisional). No protocol change (v39 stays), no saved field change, no fingerprint change. Amends amendment 12 (immunity was summed then clamped once; every reduction applied in turn).
- **Stored immunity.** Per damage type, the increases and decreases fold in the order they were applied, clamped to −100..100 after each step (`World::stored_immunity`, `effects/rules.rs`). Example: +100, +50, −50 gives 50 per cent. A damage part whose type mask has several bits consults the lowest value among them. The rounding of amendment 12 is unchanged. Removal recomputes from the remaining effects.
- **Damage reduction.** Only the greatest matching reduction applies, and only when the incoming damage power is below the reduction's own power (`DAMAGE_POWER_*`); a tie keeps the first; the remainder is clamped at zero; finite limit bookkeeping applies to the chosen reduction only (`mitigate_parts`, `combat/damage.rs` `apply_damage_powered`). The weapon's power is its greatest live enhancement value of 1 to 5, mapped to `DAMAGE_POWER_PLUS_ONE` to `DAMAGE_POWER_PLUS_FIVE` (upgrade-gated); no enhancement is `DAMAGE_POWER_NORMAL`. A script's `EffectDamage` passes its own power; other damage is normal. A reduction of power 0 never applies.
- **Stage order.** Unchanged: immunity, force shield, the greatest unlimited resistance then the finite ones, then reduction. Shields stay outside the reduction rule.
- **Evidence.** No K1CP script calls the reduction effect (0 of 12,922 winning scripts), so the change touches synthetic and future content only.
- **Not built.** The two 2-point feat deductions in the resistance stage.
- **Tests.** `crates/cotoroid-core/tests/item_properties.rs`: `immunity_folds_in_application_order_with_a_clamp_each_step`, `a_multi_type_hit_takes_the_lowest_stored_immunity`, `only_the_greatest_reduction_whose_threshold_is_not_met_applies`, `a_weapons_enhancement_decides_whether_a_reduction_applies`. `crates/cotoroid-core/tests/mechanics_67a.rs`: `immunity_comes_before_resistance_and_reduction_and_a_decrease_is_a_weakness` gives its reduction power 1; expected values unchanged.

## Amendment 14 (2026-11-07): lasting visual effects are kept effects

- **Status:** Accepted (2026-11-07; provisional: whether the original keeps visuals in the list is unknown). Appended within protocol v39: `EffectKind::Visual`, `VisualEffectOnObject.kept`.
- **Rule.** `EffectVisualEffect` applied as `DURATION_TYPE_TEMPORARY` or `_PERMANENT` to an object with a creature sheet is a kept effect of kind `Visual` (values: the `VFX_*` number), with the usual id, creator, spell id, link group, expiry and `EffectApplied`/`EffectRemoved` events. `GetFirstEffect`/`GetNextEffect` find it, `GetEffectType` answers `EFFECT_TYPE_VISUAL`, and `RemoveEffect`, expiry, a removed link partner, death and `ClearAllEffects` end it. It changes nothing in play: no derived value, immunity, save or AI query reads it. An instant visual, and a visual on anything without a sheet (placeables, doors), is only shown, as before.
- **Look.** The `VisualEffectOnObject` event of a kept visual follows its `EffectApplied` in the same tick and names it in `kept`; Godot (`visual_fx.gd`) ends the look at that effect's `EffectRemoved`, or when its holder is gone (a destroyed holder's effects are dropped without an event). The 600 s permanent cap is now only a backstop.
- **Consequences.** A power's duration visual now counts for `GetHasSpellEffect` and appears in the effect list; run hashes are expected to change. `EffectBeam` is still refused as presentation (ADR-0012 amendment 17).
- **Open.** After a restore, kept visuals that were showing are not drawn again (the snapshot has no per-entity effect list; built in amendment 15). A visual effect (type 30) in an original save's effect list is still counted, not imported. Whether the original keeps visuals in the list is unknown.
- **Tests.** `crates/cotoroid-core/tests/effects_visual_kept.rs` (six tests: found, typed and removed; expiry; instant and non-creature only shown; links; nothing in play; save round trip and identical resume); expectation updates in `objects_create.rs`, `effects.rs` and `mechanics_69c.rs`; Godot smoke `visual_fx_kept_smoke`.

## Amendment 15 (2026-11-07): lasting visuals come back after a load

- **Status:** Accepted (2026-11-07: a look that was on when the game was saved is there after loading, provided its cause is still active). Appended within protocol v39: `PresentationView.kept_visuals` (`KeptVisualView { entity, effect, kept, permanent, expires }`, not written when empty).
- **Rule.** The snapshot lists every kept `Visual` effect (amendment 14) in holder then id order. A look comes back exactly when its effect is still in the saved world: one linked with its cause (the usual way a power script applies a glow) ends with that cause, and a temporary one keeps the time it has left. Nothing about the effects changes; the list is derived from them.
- **Godot.** `visual_fx.gd` `resync()` clears what is drawn and draws the listed looks (adapter `kept_visuals()`, with `ticks_left`), each still named `kept` so that it ends at its effect's `EffectRemoved`. It runs after a restore (`module.gd` `_after_restore`) and at a module change, so a look the player carries through a transition stays as well.
- **Tests.** `tests/effects_visual_kept.rs` `the_snapshot_lists_the_visuals_still_on_and_a_restore_keeps_them`; the `visual_fx_kept_smoke` resync case.

## Amendment 16 (2026-11-08): saves, feats, Defence, clamps, confusion, poison and the effect iterator

- **Status:** Accepted (2026-11-08). **The movement rate factor is not adopted here**: it conflicted with the movement rules and is decided in amendment 18. Constitution changes moving current vitality go with amendment 17. Protocol v39 unchanged.
- **Saves**. `d20 + modifier >= DC`, with no natural 1 or natural 20. A droid is immune to a mind-affecting save, with no draw. Immune halves Reflex-adjusted damage like a success.
- **Feats**. `feat.2da` rows 13, 21 and 22 are the Conditioning chain: +1, +2 or +3 to all three saves by the highest held. No row in K1 is a "specific save feat", so `Passive::Save` is unused. The Jedi Defense feats no longer give saves. Toughness +1 HP per level, Master Toughness +2 in total, Improved Toughness no HP. Rows 123 and 124 take 2 from every damage part above zero, after immunity, adding to effect resistance (2 in all when both are held). Wookiee Endurance (row 95) +2 per level. Dueling (rows 113 to 115) +1 to +3 to attack and Dodge Defence with a one-handed melee weapon and an empty off hand; the Defence kind and the meaning of one-handed are provisional. Caution, Gear Head and Empathy add +1 to +3 to their skills.
- **Derived values**. The net ability effect is clamped to +-10, then the score floored at 3. Dodge sums, net bonus capped at +10; natural, armour, shield and deflection take the highest bonus and the highest penalty each. Attack and save effects clamp at +-20, skill effects at +-50. A helpless creature loses positive Dexterity to Defence, Reflex and ranged attacks and takes -4 Defence. `DefenceParts::touch_total` exists, but no touch attack does yet.
- **Concealment**. One d100 against the higher of the attacker's miss chance and the concealment, floored at 50 when the attacker cannot see the target. Stealth does not count as unseen here (whether it should is held open).
- **Confusion**. It holds the queue and movement as a state does, a round in progress finishes, and it shows a `confused` pose (clip name provisional, generic held pose as fallback). It is not debilitating: no helpless penalties, and `GetIsDebilitated` stays false, which is not settled. The 50 per cent miss is gone.
- **Poison**. A script's `EffectPoison` first checks immunity, then rolls Fortitude against the row's `dc_save`. A save rejects it (counted `EffectPoison:saved`); otherwise it acts once at once. Item poison does not roll and does not act at once.
- **Iterator**. `GetNextEffect` keeps a list position, so removing the effect just returned passes over the next one. The saved cursor is a position from now on; a save made between two steps of one script would read an old id as a position, and no script spans a save.
- **Skills**. `GetSkillRank` is 0 for a skill that needs training and has no ranks; -1 for an invalid skill or non-creature.
- **Already true, tests added.** Linked groups expire together, pose order and immunity before application, instant effects and expiry, minimum-health protection.
- **Conflicting descriptions, ours kept.** One description gives a flat 4 for Flurry and Rapid Shot where another gives 4, 2, 1 by rank. The two-weapon penalties differ between two descriptions. One reading gives 2 per Toughness feat (4 with both) where this amendment has 2.
- **Open.** A mind-affecting effect is not refused on application to a droid, only its save. The Dueling attack bonus has no test (the synthetic items module has no rules tables). Caution and Empathy are only tested through what stays out of their skills.
- **Tests.** `tests/effects_saves_damage.rs` (18), `tests/effects_defence.rs` (4), `tests/effects_states.rs` (9), derive unit tests (7), and in `tests/mechanics_67a.rs` `a_scripts_poison_is_refused_by_a_fortitude_save`, `a_scripts_poison_that_takes_hold_acts_at_once`, `a_poison_that_does_not_come_from_a_script_has_no_save`.

## Amendment 17 (2026-11-08): hit and Force points, level-up rules, experience

- **Status:** Accepted (2026-11-08). **Two proposed rules (every roster companion gets 80 per cent; experience debt) are not adopted**: the saves contradict them (below). Force Focus's +40 is not built. Protocol v39: one appended type and field.
- **Hit points**. A sheet's stored maximum holds the class dice and the base Constitution modifier; the Toughness chain, Wookiee Endurance and the difference between effective and base Constitution are added when the value is read. For the player each level is floored at 1. A base Constitution change moves every past level (`World::follow_base_abilities`). A committed level sets current hit points to the new maximum.
- **Templates**. A creature entering a world from a template stores `HitPoints + levels x base Con modifier`, not the written `MaxHitPoints`, which already holds the feat terms and would count them twice. If `HitPoints` is absent, `MaxHitPoints` stays. The conversion is made at placement (`CreatureSheet::settle_template_vitality`, GIT, spawn and party placement), after the digests, through a `#[serde(skip)]` field, so spawn-kit digests and existing saves are unchanged. A saved creature is restored as written and is not converted, so it keeps the old double count until the module is entered afresh. A player imported from an original save stores the sum of `max(1, die + base Con)`.
- **Force points**. A level gives `max(1, Force die + base Wis + base Cha)`; a creature with no Force die gets 0. The maximum read adds the effective-against-base difference over Jedi levels and rises with `Derived::max_force_points`. Current Force rises by the net gain, not to the maximum. Templates keep `ForcePoints` as read: only 15 of 709 Jedi templates fit a recomputation.
- **Constitution changes**. When an effect or worn item changes the Con modifier, current hit points move by the same amount as the maximum. At 0 or below the creature dies, unless `min_one_hp` or plot protection holds it; plot protection is our addition.
- **Build rules**. Later levels give `max(1, floor((base + Int) / 2))` skill points; level 1 stays. The rank cap counts a class skill of any held class, the cost follows the class advanced. A feat missing its predecessor is hidden; one missing level, ability, attack or skill is greyed with the reason. A level cannot be committed with a spendable feat pick or the ability point unspent (`BadFeat`, `BadAbility`); feat picks do not carry over, skill points do. Companions put the ability point on the class's primary ability, with the highest score as a fallback so an automatic level is never refused. At most two classes. A power needs its whole prerequisite chain and no master spell. A character name is capitalised.
- **Experience**. A Challenge Rating above the table pays nothing, and 0 or below 1 pays column 0. Any hostile (reputation 10 or lower toward the player, provisional) that is not a party member pays when it dies, whatever killed it. No suppression flag exists in Cotoroid. A script cannot lower experience. The catch-up floor to 80 per cent of the giver's total is removed: 0 of 173 observations depended on it.
- **Not adopted, against the saves.** The rule that every roster companion gets 80 per cent: of the observations of a companion outside the party, most fit no share, few fit the share and some fit neither. The experience-debt rule: of the observations with a member above the 80 per cent line, nearly all rose by the full share where debt predicts 0. Both remain open.
- **Protocol** (appended within v39). `LevelUpFeatNeed` (level, ability, attack bonus, skill) and `LevelUpFeatView.needs`, not written when absent. `FeatRefusal` gains `NeedsAbility` and `NeedsAttackBonus`.
- **Description that differs from the table.** One description lists 6 skill points for the Jedi Sentinel; the class table has 4, which stays.
- **Open.** Force Focus +40 (rows 88 to 90 are held by companions who fit without it; most Jedi players sit exactly 40 above the formula without holding them). A feat unlocked by another pick in the same level is not offered by the screen's query. Level requirements read base scores before the level's ability point. A template with no Challenge Rating now pays column 0.
- **Tests.** `tests/levelup_vitality.rs`, `tests/experience.rs`, `tests/levelup_build.rs`, `*_level001_*` in `crates/cotoroid-rules/tests/` and `creature.rs`; `kill_experience.rs`, `party_levels.rs`, `levelup.rs`, `player_screens.rs` and `mechanics_68a.rs` updated; Godot smokes `screens_smoke`, `character_creation`.

## Amendment 18 (2026-11-08): the movement rate factor, Force Sensitive, template Force points

- **Status:** Accepted (2026-11-08). The movement rate factor, Force Sensitive and template Force points, as far as the saves allow. Protocol v39 unchanged. Save schema: `SavedEffects.speed_factors`, optional and not written when empty.
- **The factor** (`effects/speed.rs`). Each creature holds one factor, limited to 0.125 to 1.5 whenever stored; the movement-speed rules of the animation timing apply after it as before. An applied increase multiplies by its stored percentage over 100, an applied decrease by `1 - p / 100`, each limited before the next. A removal recomputes from 1.0, adding each remaining increase's whole stored percentage and subtracting each decrease, so a remaining increase holds the factor at 1.5 unless decreases offset it. The factor is thousandths truncated toward zero where the description has a float. A kind keeps the bonus of the constructor's declaration, so the stored percentage is `100 + percent`, at least 100.
- **Haste and Slow.** Neither removes the other. The count of Haste minus Slow matters only by sign. When the sign changes a hidden state joins or leaves, and is not on the effect list: Haste a 1.5 factor and dodge +4, Slow a 0.5 factor and dodge -2. A hidden state leaving is a removal, one joining an application.
- **Refusals.** A speed decrease on a plot-protected creature is refused, as one of 100 or more already was. Slow's immunity check already existed.
- **Entangle.** The factor is untouched. Dexterity -4 replaces the dodge -2, and it stops the creature's actions when it lands; a round or cast in progress finishes. The attack -2 is still a guess, since no size is given. Speed 0 stays: it is open whether an entangled creature is immobile.
- **Kept as provisional, now by sign.** Haste's +1 attack and extra attack, Slow's -1 attack and lost attack. The description of the hidden Haste state does not list them; they are not removed.
- **Force Sensitive**. Feat 116 adds 40 when the maximum is read, for any holder, so existing saves gain it. Evidence: all 10 distinct Jedi players hold it and need the 40; none of the 32 distinct Jedi companion records hold it or need it. This replaces the earlier Force Focus reading. Restoring Force now stops at the maximum as read, not the sheet's stored value. The 50 of the description is the Dark Consular mastery already built (ADR-0052).
- **Template Force points**. At placement a creature with a Force class stores `ForcePoints + Force levels x (Wis + Cha)`, at least its total level, and its current Force moves by the same step; one with no Force class has none. The conversion is the one of amendment 17 (`settle_template_vitality`, `#[serde(skip)]`), so digests and saves are unchanged. Evidence: 29 of 32 companion records fit exactly and the other 3 are above by a whole number per level. Of 712 distinct Jedi templates 134 have `ForcePoints` above 0, so the 578 with none now have Force; of 1,083 others, 24 lose points they had, none of those knowing a power.
- **Hit points**. The per-level floor is gone outside creation. It could not bind: the smallest hit die is 6 and the lowest effective modifier -4.
- **Not adopted, against the saves.** Wisdom and Charisma on non-Jedi levels. All 10 Jedi players are Scout 4 and then Guardian, with both modifiers summing to 4, one build. 6 of the 10 sit exactly 16 below the formula, which is `levels of Scout x 4`; the other 4 fit Force levels only, plus 14 over 14 levels, 15 over 15, 16 over 16 and 52 over 13, which looks like gear. The description's own text confines the Force-levels sum to "character creation". Open.
- **Settled, nothing to build.** A companion outside the party gets nothing, as built and as the saves show. Experience debt is stored and nothing was found to read it; Cotoroid stores none. One further rule is unknown.
- **Tests.** `effects::speed::tests`, `tests/effects_speed.rs`, `tests/levelup_vitality.rs`, `mechanics_67a.rs` updated.

## Amendment 19 (2026-11-09): lasting beams are kept effects

- **Status:** Accepted for the build; provisional. Appended within protocol v39: `EffectKind::Beam` (and its protocol tag `EffectKind::Beam`), `PresentationChange::Beam.kept`, `PresentationView.kept_visuals[].beam`.
- **Rule.** `EffectBeam(nBeamVisualEffect, oEffector, nBodyPart, bMissEffect)` applied as `DURATION_TYPE_TEMPORARY` or `_PERMANENT` to an object with a creature sheet is a kept effect of kind `Beam` (values: the `VFX_*` number, the effector's slot index, the body part, 1 for a miss), with the usual id, creator, spell id, link group, expiry and `EffectApplied`/`EffectRemoved` events. `GetFirstEffect`/`GetNextEffect` find it, `GetEffectType` answers `EFFECT_TYPE_BEAM`, and `RemoveEffect`, expiry, a removed link partner, death and `ClearAllEffects` end it. It changes nothing in play. An instant beam and a beam on something without a sheet are not kept: as before (ADR-0012 amendment 17) they are only shown. A beam whose effector is not a live object is not shown or kept and is counted (`beam_no_effector`, `EffectBeam:no_effector`).
- **Look.** The `Beam` event of a kept beam follows its `EffectApplied` in the same tick and names it in `kept`; the script-side path no longer sends a second event for it. Godot (`visual_fx.gd`) ends the beam at that effect's `EffectRemoved`, as for a kept visual (amendment 14); either end gone also ends it. The snapshot's `kept_visuals` lists a kept beam with `beam { source, body_part, miss }` (`effect` is its `VFX_*` number, `entity` its target), so a restore or a module change draws it again (amendment 15).
- **Consequences.** A script that applies a lasting beam now has an effect in the list: it counts for `GetHasSpellEffect` and the effect iterator, and runs that do so change hash. `simulate --synthetic` applies no beam.
- **Mapping.** The 14 beam rows of `visualeffects.2da` in the K1CP profile are exactly `progfx_duration` 608 to 621, which `combat_fx.rs` already maps; no other row's `progfx_duration` names a beam (the others are procedural effects). So the mapping is not extended. Provisional.
- **Tests.** `crates/cotoroid-core/tests/effects_beam_kept.rs` (kept, named by its look, removed by `RemoveEffect`; expiry; instant and non-creature only shown; dead effector refused and counted; nothing in play, listed for a restore, JSON round trip); `objects_beams.rs` updated; Godot smoke `visual_fx_phases_smoke`.

## Amendment 20 (2026-11-09): a force shield shows its table look; an effect keeps its script icon

- **Status:** Accepted for the build; provisional. Appended within protocol v39: `PresentationView.effect_icons` and `EffectIconView`; `Effect.icon` (saved state).
- **Force shield look.** `forceshields.2da` `visualeffectdef` (a `visualeffects.2da` row) is read into the shield row (`ShieldRow.visual`, content, never saved). When an `EffectForceShield` is applied, its look is sent as the existing `VisualEffectOnObject` naming the shield as `kept`, right after its `EffectApplied`, and the snapshot's `kept_visuals` lists it for a restore (amendments 14 and 15). The shield's rules are unchanged; removal, expiry, depletion and death end the look through `EffectRemoved`.
- **Effect icons.** `SetEffectIcon(eEffect, nIcon)` keeps `nIcon` (a label of `effecticon.2da`) on every leaf of the effect it wraps (`Leaf.icon`, the innermost wrapper wins). `Effect.icon: Option<i32>` is serialised only when set (`skip_serializing_if`), so a save of effects without icons re-encodes as it was and an older save reads with none. No rule, derived value or event reads it. `PresentationView.effect_icons` lists `{entity, icon, effect, permanent, expires}` in holder then id order and is not written while empty.
- **Consequences.** A run changes only where a script applies a shield (a presentation event), wraps an effect in `SetEffectIcon` (the effect and the snapshot view carry the number) or, from the same change, calls `CutsceneAttack` with result 8 or 9. `simulate --synthetic` applies none.
- **Tests.** `crates/cotoroid-core/tests/effects_shield_look.rs` (look named by the shield, permanent and timed, row without a look, no table); `effects_icons.rs` (kept, listed, innermost wins, links, no change in play, saved only when set and reads back, an older form reads); `effects::remaining::tests` (the `visualeffectdef` column); protocol round trip of `effect_icons`; Godot smokes `combat_hud` (the strip) and `prog_fx`.

## Amendment 21 (2026-11-09): resistance stage, killing hits, feat prerequisites, and two decisions

**Status:** accepted; provisional where the rules are.

- **Resistance stage.** In the resistance stage the single greatest matching resistance is chosen, unlimited or finite; a finite limit caps what it subtracts. Improved or Master Toughness and Wookiee Endurance each then take 2 off, on the paths the Toughness step already covered.
- **Killing hits.** A lasting on-hit effect is not delivered to a target the hit killed. The chance and save still run.
- **Feat prerequisites.** Skill-rank, ability, attack and predecessor-feat requirements read the values from before this level, through one function shared by the core and the screen. Feats granted by the class still count. Character creation's manual picks keep their chaining.
- **Plot awards.** A plot award is `floor(base x percent / 100)` on the script and the dialogue routes.
- **Decision on Force points.** Wisdom and Charisma count on Jedi levels only: `FP = 40 + J x (B + W + C)`. Counting them on every level is not adopted, and the decision agrees with the saves. This confirms the build.
- **Decision on joining companions.** A companion who joins or returns catches up to 80 per cent of the player's experience and at least the threshold of their own level, with the levels pending. An experience debt is not adopted. This confirms the build.
- **The old hit-point mismatch.** With Toughness, the rule gives the 44 and 135 seen in original saves. The mismatch is closed.

## Amendment 22 (2026-11-11): a poison that does not take hold refuses its link

- **Rule.** A link lives and ends as one. When a script's `EffectPoison` inside an `EffectLinkEffects` group does not take hold, the whole group is refused. That covers a poison shaken off on its Fortitude save and a target immune to poison. Each refused partner is counted as `<constructor>:poison_link_refused`. A poison that does take hold already gets its table duration, and its expiry ends the group, so its partners go with it.
- **Why.** A Force power links a poison with a 50 per cent slow and applies the link as permanent. Before this rule, a saved poison left the slow on for good, and nothing ended it except death. A long automated run showed it: two successful saves left the player at about a fifth of her walking speed for the rest of the run.
- **Open.** What the original does with a rejected poison's partners is unknown. This reading follows the shared lifecycle of a link.
- **Tests.** `crates/cotoroid-core/tests/mechanics_67a.rs`: `a_saved_poison_takes_its_link_partners_with_it_adr26_a22`, `a_linked_slow_ends_with_the_poison_that_took_hold`.

## Amendment 23 (2026-11-12): an effect's spell id is fixed when the effect is made

- **Rule**. An effect stores the spell id that its making creature is processing when the script builds the effect, not when it is applied. An effect made in a power's impact script and applied from a `DelayCommand` continuation keeps the power. An effect made in the continuation itself stores -1, as before.
- **Why.** The content's Burst of Speed builds its effects in the impact script and applies them from a delayed command. They stored -1, so `GetHasSpellEffect` never found them: the stock AI cast the power again and again (a companion was seen to cast it four times in a row).
- **How.** The script structure store keeps a map from an effect's handle to its spell id, filled when a script's constructor stores the effect (`CoreStructStore::spell_ids`). The handle the core makes for an applied effect (`GetFirstEffect` and the like) carries that effect's own spell id. The map is saved with the store and left out while empty, so a world in which no effect was made under a power encodes as before; older saves load with an empty map.
- **Hashes.** Every run in which a power's impact script makes an effect changes its state hash (the map is part of the state). Outcomes change only where an effect is applied outside the run that made it.
- **Tests.** `crates/cotoroid-core/tests/powers.rs`: `an_effect_keeps_the_power_it_was_made_under_when_a_delay_applies_it`; `crates/cotoroid-core/src/script/env.rs`: `an_effect_keeps_its_spell_id_through_a_save_and_none_writes_nothing`.

## Amendment 24 (2026-11-12): which spent pools end their link

- **Rule.** A link still ends as one when its temporary hit points are spent or its Force shield's capacity is spent: the ability increases in the same link go at once and no effect of it remains. A spent **temporary Force points** effect is the exception: it leaves alone and the rest of its link stays (`World::remove_effect_alone`; ADR-0028 amendment 4).
- **Open.** Other link shapes, pool values and shield varieties.
- **Tests.** `crates/cotoroid-core/tests/effects.rs`: `spent_temporary_hit_points_end_their_whole_link`; `crates/cotoroid-core/tests/powers.rs`: `spent_temporary_force_points_leave_the_rest_of_their_link`.

## Amendment 25 (2026-11-14): the player levels by the recommended picks too

- **Finding.** A long automated run's hero reached the endgame at level 14 with Two-Weapon Fighting, Heavy Armour Proficiency and Cautious as Jedi Guardian picks, and Affect Mind and Dominate as powers, but no Weapon Specialisation. Amendment 1 gave the player's automatic picks in table order (the lowest legal row first). The in-game level-up screen's "Auto-fill the rest" used the same picks. The party could not win a late fight on Normal.
- **Decision (2026-11-14).** `fill_automatic` and the automatic policy take the recommended picks (ADR-0027 amendment 4: the class's `_recom` and `_reco` columns, the light or dark power ranking) for the player as for party members. The table-order policy is removed.
- **Hashes.** Every run in which the player levels automatically changes.
- **Test.** `the_automatic_policy_takes_every_pending_level_with_the_documented_picks` (`crates/cotoroid-core/tests/levelup.rs`), recomputed by hand for the recommended skill passes.

## Amendment 26 (2026-11-14): Cotoroid's level-up advice replaces the recommendation columns

- **Finding.** The tables' recommendation columns are weak advice. The Jedi Guardian's feats rank Cautious and Master Power Blast high and leave out the Conditioning line. No Jedi, Soldier or Scout skill column names Persuade, so a hero levelled by them fails persuasion checks. The companion skill picker spread one rank a pass over every skill.
- **Decision (2026-11-14).** Level-ups follow Cotoroid's own advice, drawn from public walkthroughs and play guides, where the class has it. The advice is `crates/cotoroid-rules/src/advice.rs`: per class (Soldier, Scout, Scoundrel and the three Jedi, by `featstable` code), feats in pick order and skills in fill order; one skill order for the player (Persuade, Repair, Treat Injury, Awareness; Security and Computer Use last, since the party carries them); one light-side and one dark-side power order. Names are the script constants (`FEAT_*`, `SKILL_*`, `FORCE_POWER_*`).
- **Rule.**
  - **Feats:** the first listed feat the pick may take. When none may, the columns choose among the rest, because a level may not leave a feat pick unspent while a legal feat remains.
  - **Skills:** each skill up to its cap in the listed order before the next, the way the creation template fills. Unlisted skills come after, in the columns' order.
  - **Powers:** the first listed learnable power, then the columns' order.
  - **Fallback:** the droid classes, and any table whose feat constants do not match (the synthetic tests), keep the columns (ADR-0027 amendment 4).
  - **Scope:** character creation's Quick template and a joining companion's catch-up keep the columns.
- **Hashes.** Every run in which the player or a companion of an advised class levels automatically changes.
- **Tests.** `crates/cotoroid-rules/tests/advice.rs`: `feats_follow_the_advice_then_the_columns`, `skills_fill_to_the_cap_in_the_advised_order`, `an_unadvised_class_keeps_the_columns`. `crates/cotoroid-rules/src/advice.rs`: `advice_lists_are_well_formed`, `advice_leaves_out_the_weak_feats`.

## Amendment 27 (2026-11-15): dodge without a cap, droid stun, poison ticks, death cleanup

- **Status:** Accepted. Provisional where the rules are (medium confidence, unverified). Protocol, save schema and converter unchanged. Combat outcomes change.
- **Dodge has no cap** (decision 2026-11-15, which removes the +10 net cap of amendment 16). Dodge bonuses and penalties sum without limit; natural, armour, shield and deflection still keep the highest bonus and the highest penalty. `cotoroid_rules::DODGE_CAP` is gone. Dueling, haste and the other dodge sources keep their values, they are only no longer cut at +10.
- **Item armour class is dodge**. `ITEM_PROPERTY_AC_BONUS` and `DECREASED_AC` give a dodge-kind defence effect on every slot, not an armour kind on the body slot and a deflection kind elsewhere, so the properties of all worn items add; a touch attack counts them. This replaces an earlier provisional choice.
- **Droid stun**. `EffectDroidStun` is refused by immunity 12 (stun) and by 18 (`IMMUNITY_TYPE_DAZED`); an ordinary stun by 12 only. The engine has no racial guard on droid stun itself (that is the powers' business).
- **Poison ability damage**. Tick 1 runs when the poison takes hold (built already for hit points and Force points); the ability decrease is now cumulative from that tick too: `tick x points` at tick k, where it used to start one period late. It still ends with the poison. The single initial Fortitude save without further saves was already built (amendment 22).
- **Death**. The game's removal-on-death table names `EFFECT_DISGUISE`, `EFFECT_BEAM` and a set of persistent beam visual effects. Amendment 10/11's rule (every lasting effect but the cutscene states ends at death) already covers beams and the visual effects; only the disguise was kept, and now ends too. No whitelist is needed because nothing visual outlives death.
- **Tests.** `derive.rs` `dodge_has_no_cap`; `tests/effects_defence.rs` `defence_stack_follows_the_five_categories`; `tests/item_properties.rs` `armour_class_bonuses_are_dodge_on_every_slot_and_sum_without_a_cap`, `an_attack_bonus_and_an_enhancement_add_on_one_weapon`; `tests/effects_states.rs` `droid_stun_is_blocked_by_the_stun_and_dazed_channels`; `tests/mechanics_67a.rs` `death_ends_every_lasting_effect_but_the_cutscene_states`.

## Amendment 28 (2026-11-15): Body Fuel lasts, a new Force shield replaces the old, push distance

- **Body Fuel.** `EffectKind::BodyFuel` leaves the instant kinds. It is kept with its duration and, at every combat-round reset while it lasts (180 ticks of its age), refills the holder's ordinary Force points to the maximum; it takes no hit points. Applied as `DURATION_TYPE_INSTANT` it is counted (`EffectBodyFuel:lasting_as_instant`) and not applied.
- **Force shield.** A new `ForceShield` removes the holder's shields with their links (`EffectEnd::Removed`, counted `force_shield:replaced`). The per-hit `resistance` cap and the double drain for `vulnerflags` types are not built.
- **Push.** Distance 5,000 mm.
- **Protocol.** No change. The doc comment on `EffectKind::BodyFuel` in `cotoroid-protocol` was updated to match.
- **Hashes.** Outcome change.

## Amendment 29 (2026-11-16): status looks — a lasting condition shows on the body

- **Status:** Accepted. Presentation only: protocol, snapshot, save schema, converter and hashes unchanged.
- **Finding.** A poisoned creature looked as it always did unless the applying script also added a visual effect or an icon, and an item's on-hit poison adds neither. The only cue was a damage number on each tick and the "poisoned" voice line. Whether the original draws anything for such conditions is open.
- **Decision.** A *status look* is this build's own cue for a lasting condition, drawn for as long as the condition holds. Like the held poses (amendment 3) it is derived on the adapter side from the world's effect list: `Stepper::status_looks` (`crates/cotoroid-frontend/src/stepper/status_looks.rs`) maps each kept effect's kind to a `StatusLook` and lists them per creature (one per condition, the longest time left), and `CotoroidWorld::status_looks()` hands the list to the scene. Nothing is saved; a restored world shows the same looks at once. The look follows the kind only, never a module, tag or resref (rule 7).
- **First look: poison** (`EffectPoison`). `scripts/status_looks.gd` draws what the list names and ends what it no longer names, asking again on `EffectApplied`, `EffectRemoved`, `Died`, `ModuleChanged`, a restore, and once a second. `scripts/status_look.gd` draws the body's own meshes again a hair larger (twins, as `prog_fx.gd`), in `shaders/status_body.gdshader`: an additive sickly-green rim with veins that creep upward and a slow pulse, flaring briefly at each poison tick (effect damage to the poisoned creature). At effects tier 2 and up a few green motes rise from the body. Tier 0 (the original's look) draws nothing; the setting `display/status_looks` ("Show status effects on characters", on by default) turns it off.
- **Further looks** are a `StatusLook` variant plus a row of `STYLES` in `status_looks.gd`; a look without a row is counted (`unstyled`) and warned about once, never drawn with a guess.
- **Tests.** `stepper/status_looks.rs`: `a_world_without_poison_shows_no_look`, `a_poisoned_creature_shows_the_poison_look_from_a_restored_world`, `two_poisons_give_one_look_with_the_longer_time`, `the_look_ends_with_the_poison`, `a_state_effect_has_no_status_look`. Godot smoke `smoke/status_looks.tscn` (`godot_status_looks_runs_and_passes` in `tests/effects_gaps_c_smoke.rs`).
- **Second pass (2026-11-16).** Thirteen looks, in order of precedence (`StatusLook`'s order; the scene draws at most two per creature, `MAX_PER_CREATURE`, and counts the rest as `per_creature_cap`):
  - **stasis** (paralyse): an ice-blue crystal shell with facets, a bright band sliding down and an icy fill, glints hanging still. **stun** (stun, droid stun): arcs that crackle over the body and spit sparks. **sleep**: a slow lavender breathing glow, motes drifting up from the head. **force_held** (choke, whirlwind): rings rising up the body, motes winding round it. These sit on top of the held poses (amendment 3), which stay as they were; a push (too brief) has no look.
  - **fear** (horror, frightened): dark violet, quick uneasy pulse. **confused**: yellow motes circling the head. **poison** as above. **rooted** (entangle): earthy green, motes round the feet. **slow**: cold blue, sinking motes. **haste**: amber, fast rising streaks. **static** (psychic static): a faint grey-white crackle.
  - **weakened / strengthened** (a temporary decrease or increase of ability, attack, defence, damage, save, skill, Force resistance or damage immunity): a faint red or green glow, no motes.
  - **Quiet looks give way.** Slow, haste, weakened and strengthened are not drawn for a permanent effect (a lasting trait, not a moment in a fight), nor when the creature shows a kept visual effect of the same power (`spell_id`): the power's own aura says it.
  - The shader has four patterns (`mode`: veins, frost, crackle, ripple). Tests: `each_held_state_has_its_own_look`, `looks_are_listed_by_precedence`, `a_temporary_buff_shows_but_a_permanent_one_does_not`, `the_other_conditions_map_to_their_looks`; the smoke draws every look and checks the cap.

## Amendment 30 (2026-11-16): attacks look like their element — beams, typed hits, grenade families

- **Status:** Accepted. Presentation only: protocol, snapshot, save schema, converter and hashes unchanged.
- **Finding** (code audit, not seen in play). `beam_fx.gd` drew every `EffectBeam` as lightning, so a flame spray, a cold ray, the ion rays and a stun ray were blue bolts. Hit flashes and damage numbers ignored the damage type, and damage from powers, grenades and scripts got a number but no impact. Every grenade whose model read as an explosion became the same fireball, recoloured.
- **Decision.** The looks key on the engine's own constant names, read from the profile's `nwscript.nss`: never a module, tag or `visualeffects.2da` row number (rule 7).
  - `World::int_constant` and `World::int_constant_name` (`cotoroid-core/src/script/constants.rs`) are read-only lookups of the script registry. `Stepper::visual_effect_name` and `Stepper::damage_type_names` (`stepper/fx_names.rs`) expose them, and the scene reads them as `world.visual_effect_name(vfx)` and `world.damage_type_names(bits)`.
  - **Beams.** `beam_fx.gd` `style_of(name)`: `FLAME` gives flame, `COLD` cold, `ION` ion, `STUN` stun, `DRAIN`/`DEATH` drain, anything else lightning (as before). Each non-lightning kind is a procedural look of its own; the model's lightning emitters are not shown for it. Script beams still show at every effects tier.
  - **Typed hits.** `combat_fx.gd` tints a damage number by its first elemental type and adds a short typed burst (fire, cold, electrical, ion, sonic, acid, light side, dark side). Power, grenade and script damage with no elemental type gets a modest neutral impact. Universal effect damage (poison ticks) gets none, since its status look flares (amendment 29).
  - **Grenades.** `explosion_fx.gd` `family_of(name)` reads `VFX_FNF_GRENADE_<FAMILY>`. `visual_fx.gd` builds the explosion for that family, also when its model alone did not read as one. Families: frag (as before), thermal, plasma, cryo, ion, stun, sonic, gas, adhesive.
- **Provisional.** Which scripts use which `VFX_*` row is the content's business; whether the flamethrower ability applies `VFX_BEAM_FLAME_SPRAY` as a beam was not checked against the scripts. If it does not, its look comes from its impact visual alone.

## Amendment 31 (2026-11-18; provisional): a push travels, and stops at a body in the way

- **Why.** Actors disappeared and reappeared in a scene where a party member breaks free. A headless replay showed the cause: the scene force-pulls a guard toward a cage with an instant `EffectForcePushTargeted`, and the core put him at the end point (5 m on) in one tick. The frontend draws such a move as a teleport, and the end point lay inside the cage.
- **Decision.** A push (both constructors, instant or lasting) sets the same end point as before and moves its target there in a straight line over `PUSH_FLIGHT_TICKS` = 30 ticks: the first step in the push's tick, then one step a tick in a flight phase before the movement phase. The end point is cut short where the target's body would first touch the body of another live creature that it did not touch already (`blocking::body_radius_mm`, probed every 50 mm), whether or not the walkmesh is bypassed. A teleport ends the flight where it stands. The flight holds the target's locomotion idle; a lasting push still holds it afterwards as before.
- **Saved.** `SavedEffects.flights`, left out when empty, so every save without a push in flight encodes as before. No protocol bump and no migration step (ADR-0055: a new key left out at its default).
- **Provisional.** No known rule specifies the movement after the end point. The speed and the body stop are our design (provisional). No knockdown clip plays for an instant push (the original's clip name is unknown; the `knockdown` pose of a lasting push is unchanged).
- **Hashes.** Every run with a push changes from the push on.

## Amendment 32 (2026-11-19): ability poison ends with the poison, overlaps replace, a weapon's poison saves

- **Status:** Accepted. Outcome-changing.
- **Duration.** A poison stays `duration` seconds from its arrival (the expiry runs before that tick's act, so 21 s every 3 s acts 7 times: on arrival, then 3 to 18 s). Tick k lowers each ability of its row by k times the row's points for `duration - (k - 1) * period` seconds, replacing its own earlier tick's decrease, so the whole decrease is gone `duration` seconds after arrival. `abil_dur` is read but no longer used (it held the decrease for 60 s in K1CP's row 1). `PoisonRow::total_ticks`, `World::poison_ability_bonuses` (`crates/cotoroid-core/src/effects/rules.rs`).
- **Overlap.** Every application is its own poison with its own save, lifetime and ticks (as before). Their ability decreases no longer add: for each ability and spell id, the decrease of the poison that ticked last counts (the later applied on a tie). Exact totals for arbitrary overlaps are not known; this is the reading built.
- **A weapon's poison (fault found while building).** On-hit item poison skipped the on-hit dispatcher's save (correct) but also the poison's own Fortitude save against `dc_save` and the first act on arrival, which only a script's poison had (amendment 22). Each hit that delivers poison now makes that save and, on a failure, acts at once (`try_on_hit`, `crates/cotoroid-core/src/items/on_hit.rs`).
- **Hit points.** No change: behaviour descriptions confirm no innate hit-point recovery in the original (a floor near 0.0001 HP/s, one point in about 2 h 47 min, not built). A 3 s pause after combat clears is noted; when combat clears is not stated, so the core's window stays.
- **Tests.** `an_ability_poison_takes_a_point_every_period_and_gives_them_back_at_its_end`, `a_damage_poison_takes_its_row_amount_every_period_for_its_duration`, `a_weapons_poison_makes_its_own_fortitude_save_and_acts_at_once` (`crates/cotoroid-core/tests/item_properties.rs`).
- **Hashes.** Every run with a poison changes.

## Amendment 33 (2026-11-20; provisional): a push stops at a closed door and at a placeable

- **Why.** A droid was seen Force Pushed by a companion through a closed door into a room the party could not enter, so it could not be killed. The end point of a push was tested against the area walkmesh (unless the script bypasses it) and against creature bodies (amendment 31) only. The floor of an area runs on under a closed door, which blocks through its own footprint (ADR-0015 amendment 4), and a push never looked at footprints. One smaller hole was found in the same check: a target that was not on the walkmesh was thrown the whole distance unchecked.
- **Decision.** The flight of a push (`effects::flight`) is also cut short where the target's body would first touch the footprint of a closed door or of a placeable, probed every 50 mm, whether or not the walkmesh is bypassed. A footprint the target stands inside does not hold it (the rule of a walking step); one its body already touches stops it only when its centre would cross it, so a creature against a door can be pushed away from it. A target that is not on the walkmesh is not moved (counted `push:blocked`). A wall of the area walkmesh is met as before: the end point is the walking step's, slid along the wall. Ending the push at the first wall instead was tried and taken out: on the effects board the target stands 0.5 m in front of an oblique wall and the push slides 2.7 m along it, which that rule cut to 0.5 m (`godot_headless_k1cp_effects_board_casts_powers_on_its_bodies`).
- **Saved.** Nothing new.
- **Provisional.** Our design, like amendment 31. Whether the original lets a script push that bypasses the walkmesh pass a closed door is not known.
- **Not done.** A creature already behind a door in a save stays there; no save is repaired.
- **Tests.** `a_push_stops_at_a_closed_door_whether_or_not_it_follows_the_walkmesh`, `a_push_passes_an_open_door`, `a_creature_against_a_door_can_be_pushed_away_from_it`, `a_push_that_follows_the_walkmesh_still_ends_at_a_wall`, `a_creature_that_is_not_on_the_walkmesh_is_not_pushed_along_it` (`crates/cotoroid-core/tests/push_flight.rs`).
- **Hashes.** A run changes from a push that met a closed door or a placeable.

## Amendment 34 (2026-11-22; supersedes the 2026-11-15 placement of effect icons): active effects under the party frames

- **Status:** Accepted. Presentation only: protocol, snapshot, save schema, converter and hashes unchanged, so no protocol bump and no migration.
- **Finding.** A party member's shield, Force buff or item poison showed nowhere except as a glow on the body, and the only icons (`SetEffectIcon`, 46 call sites in K1CP) showed on the Character Sheet alone (decision of 2026-11-15).
- **Decision, 2026-11-22.** A small icon row sits under each party frame and is always visible. There is one entry per source (a power, an item or a shield). Hovering an entry gives its name, what it does, the time left and the shield points left. The Character Sheet keeps the full list. This supersedes the 2026-11-15 placement.
- **Decision.** The entries are derived on the adapter side from the world's effect list, as status looks are (amendment 29): `Stepper::active_effects` (`crates/cotoroid-frontend/src/stepper/active_effects.rs`), bound as `CotoroidWorld.active_effects(index)` for any creature (party, enemy or neutral). Nothing reaches core, protocol, snapshot or save.
- **Grouping.** A creature's lasting effects are grouped by the first key that applies: `spell_id >= 0` gives one group per spell (a power, or an item's activated spell such as an energy shield); otherwise one group per `link`; otherwise the effect stands alone. Instant effects, presentation-only kinds (visuals, beams) and the pushed state are left out.
- **Name and icon.** The name is the power's name for a spell, otherwise a readable name for the kind. The icon is the first that resolves: the power's `iconresref`, then the `SetEffectIcon` row's icon, then an `effecticon.2da` row that names the condition. When none resolves the frontend draws a category glyph.
- **Good or harm.** A group with any decrease, state or poison is harm; one with only increases, shields or immunities is good; a mixed group is harm.
- **Order.** Shields first, then harm, then buffs; ties go to the longer time left (permanent counts as longest), then to the key. The order is deterministic.
- **Placement.** Under each party frame: at most 6 entries, temporary effects only (permanent traits stay off the frame), then +N. The Character Sheet shows the full list, permanent effects included, up to 10 entries and then +N.
- **Hit-terms key.** Holding the hit-terms key (`SHOW_HIT_TERMS`, Alt by default) over any creature shows a panel of its effects, permanent ones included. While aiming at an enemy the panel stacks beside the hit-chance reasons under the same key. Menus and conversations hide it. The key is one action and stays rebindable.
- **Setting.** "Show effects under party portraits" (on by default) is a frontend HUD toggle, not stored in `World.settings`.
- **Provisional.** The readable names, the category glyphs, the 6-entry cap and the +N overflow are our design. Which scripts apply which `SetEffectIcon` row is the content's business.
- **Tests.** Rust unit tests in `stepper/active_effects.rs` (grouping, shield readout, good or harm, order, permanent effects, excluded kinds, a name for every applicable kind).

## Amendment 35 (2026-11-22): a picture for every effect, and the time sweep

- **Pictures.** An effect group with no power icon and no `SetEffectIcon` row no longer falls back to a text mark. The adapter (`stepper/active_effects.rs`) tries, in order:
  1. the power's `iconresref`;
  2. the `SetEffectIcon` row an effect carries;
  3. the `effecticon.2da` row whose label is the power's own label, or that label without a trailing grade. Item powers (energy shields, adrenals, combat shots, grenades, droid items) have no icon in `spells.2da` but have their own row in `effecticon.2da` under the same label;
  4. a picture for the group's condition, `GLYPH_LABELS`: a short list of labels per category, looked up by label in `effecticon.2da` and then `spells.2da`. For example, poison uses the Plague icon, a bare stun the Stun icon, concealment the Camouflage icon, and Force suppression the Suppress Force icon. An uncategorised group takes the Valor icon if it only helps, or the Affliction icon if it harms.

  The text mark stays only for a table that has none of these rows (a mod that removes them). Rows are matched by what they say they are, never by number, and no module, tag or resref is named.
- **Time sweep.** Each group now carries `ticks_total`, the whole length of its longest-lasting effect from arrival to end, next to `ticks_left`. The icon strip (`scripts/effect_sweep.gd`) draws a see-through shade that turns clockwise from twelve o'clock over the share of that time already gone, with a faint bright edge at the hand. It is not a clock face. It turns every frame on the party frames, and on every sheet poll on the Character Sheet, without rebuilding the strip. Permanent effects and groups with no known length show no sweep. The corner number (shield points, or seconds under ten) stays on top.
- **Provisional.** The condition pictures and the shade's look are our design.
- **Status:** Accepted. Presentation only, so there is no protocol bump and no migration.
- **Tests.**
  - Rust unit tests: every category has picture labels; an item label drops its grade; a group knows its whole length.
  - The combat HUD smoke: the sweep's share, edge points and outline; a timed icon sweeps and a permanent one does not; the sweep turns on without a rebuild.

## Amendment 36 (2026-12-11): GetHasSkill counts a skill that needs no training

- **Status:** Accepted, **provisional**. Amends decision 8's "at least one rank". No protocol, save-schema or fingerprint change.
- **Finding.** A navigation console in KotOR II opens the only way on. Its replies need `GetHasSkill` of Repair (with parts) or of Computer Use (with spikes). With "at least one rank" a main character who put no rank in either can never open the door. Public walkthroughs name the console as the way on and mention no skill that must be trained.
- **Rule.** `GetHasSkill(s, o)` is true when the creature has a rank in `s`, or when `s` is a row of `skills.2da` with `untrained` = 1. `nwscript.nss` documents it as "has nSkill, and nSkill is useable". `GetSkillRank` is unchanged.
- **Reach.** KotOR I has one call site, KotOR II 75 in 73 scripts. Replies written for a creature without Computer Use, Repair or Treat Injury are no longer offered. That counts against the rule and is open.
- **Tests.** `crates/cotoroid-core/tests/effects.rs`: `a_skill_that_needs_no_training_is_had_without_ranks`, `feats_and_skills_come_from_the_template`.

## Amendment 37 (2026-12-11): the hex shield needs a force shield; flipbook shells; looks after a start-up load

- **Hex shield.** The redesigned energy-shield look is drawn only for a visual with an `EffectForceShield` behind it, never because of the row's name. A script's own visual of a `VFX_DUR_SHIELD*` row draws the row. After a restore the adapter marks a force shield's kept visual (`kept_visuals()[].shield`), read from the world's effect; the protocol's `KeptVisualView` is unchanged.
- **Flipbook shells.** A `progfx` 1401..1426 shell whose texture is a `cycle` flipbook plays its frames in place instead of scrolling. The frames come from a lazy cache PNG laid out like the converter's surface flipbooks (`convert_flipbook`); no converter version bump.
- **Start-up load.** The first build of the scene draws the world's lasting looks, as after an in-game load.
- **Status:** Accepted. Presentation only: no protocol bump, no save migration.

## Amendment 38 (2026-12-11; provisional): what a worn item gives lasts while it is worn

- **What was wrong.** A worn item's properties are kept effects of its wearer (ADR-0025 amendment 8, the item's `Grant`). `ClearAllEffects`, `RemoveEffect` and death (amendment 10) removed them like any other effect, while the item stayed worn and its `Grant` stayed recorded, so nothing gave them back until the item was taken off and put on again. 81 scripts of the profile call `ClearAllEffects`, among them a suit-up script that runs it on every party member. In affected saves the player wore a mask of poison immunity, a robe, gauntlets, a belt, an implant, armbands and two lightsabers, and had no effect from any of them, so poison took hold.
- **Rule.** An effect in a worn item's `Grant` (`World::worn_item_effects`) is not removed by `ClearAllEffects`, by `RemoveEffect` (by the applied handle or by the making handle), or at death. Only taking the item off (or losing it) removes it, as before. Each refused removal is counted as `refused:worn_item` in the removal counters.
- **Sources.** Original saves keep item effects in the creature's `EffectList` with their own duration type, equipped (3), distinct from temporary and permanent (KotOR.js `GameEffectDurationType`; `specs/effects.md` section 8). KotOR.js's `ClearAllEffects` removes only temporary effects. That death and `ClearAllEffects` leave equipped effects is our reading of that class; whether a script's `GetFirstEffect` loop sees them and whether `RemoveEffect` can remove them is not known and is not known. Until it is known, `RemoveEffect` refuses them too, so a script's "remove every effect" loop cannot strip gear either.
- **Not changed.** `GetFirstEffect` and `GetNextEffect` still return worn-item effects, and `GetEffectDurationType` answers permanent for them.
- **Saves.** No save field changes. Saves made before this keep their missing effects (decision 2026-11-27: no restore-time repairs) unless repaired offline (amendment 39); taking each item off and putting it back on restores them. Every run in which a script clears a geared creature's effects, or a geared creature dies, changes its hash.
- **Status:** Accepted (2026-12-11).
- **Tests** (`crates/cotoroid-core/tests/item_properties.rs`): `clear_all_effects_leaves_what_worn_items_give_amendment_38`, `remove_effect_leaves_what_worn_items_give_amendment_38`, `death_leaves_what_worn_items_give_amendment_38`.

## Amendment 39 (2026-12-12): an offline repair gives back lost worn-item effects

- **Why.** Amendment 38 stopped the loss but left saves made before it without the effects. Repairing those saves is an exception to the decision of 2026-11-27 (no restore-time repairs).
- **Decision.** (Removed with the public save baseline, ADR-0068.) The repair is a command, `cotoroid-cli saves cotoroid regrant-worn NAME... [--bring-forward] [--apply --backup DIR]`, and not part of any restore. `World::regrant_lost_worn_effects` finds, for each party member of the live module, the worn items whose `Grant` names an effect the wearer no longer carries, and applies the item's properties afresh, as taking it off and putting it on would. Nothing else in the world changes. Without `--apply` it only lists.
- **Safety.** Saves are restored exactly. With `--bring-forward`, one that no longer restores exactly (a later content fix changed a script it holds) is brought forward first, as a load in the game would offer (ADR-0031 amendment 26). The repaired file is written beside the save, restored again exactly and checked, the original is copied to the backup folder, and only then is it replaced, with its modification time kept. A save that changed meanwhile, or whose repair would kill a member, is left alone.
- **Identity.** A repaired save is a new run: its start line ends `| worn-item effects given back`.
- **Limits.** Other creatures, and kept modules, are not repaired. A companion outside the party gets its effects when it next joins from the bench.
- **Status:** Accepted. No protocol or schema change.
- **Test:** `the_offline_repair_gives_back_lost_worn_effects_once_amendment_39`.

## Amendment 40 (2026-12-12, measured in original saves): KotOR II's creature balance, Force points and starting feats

- **Context.** Original KotOR II saves state the maximums the game computed. Ours were wrong for most creatures of the world and for nearly every saved Exile.
- **Decision.** In KotOR II a creature whose template names a multiplier set grows with the main character's level at the moment it is met, by `autobalance.2da`. The maximum Force points follow Wisdom on every level and not Charisma. The main character has its own starting feats. The rules, their fits and what is provisional are `specs/creature.md` section 12. Each is a field of `GameTraits`; KotOR I is unchanged.
- **Corrects.** An earlier rule of 50 Force points for feat 109 is removed.
- **State.** Three sheet fields, left out of a save at their default. No protocol bump: no existing key changes.
- **Status:** Accepted; attack, damage and `GetHitDice` provisional.
- **Test:** `k2_balance::`.

## Amendment 41 (2026-12-12, measured in original saves): KotOR II's kill experience and the Mentor feat

- **Status:** Accepted. KotOR II only. No protocol or save-schema change.
- **Finding.** The playtest bot finished an early stage with about 9,000 experience less than players do. A kill paid by the template's `ChallengeRating`, which is 1 for most creatures KotOR II balances.
- **Evidence.** Original saves. For two saves in a row, the experience gained was compared with the hostile creatures gone from the same module (49 pairs of creatures with a multiplier set). Level met plus `crmod` gives the gain exactly in 6 pairs, 44 kills: 8 at 100, 5 and 8 at 275, and 4, 9 and 10 at 300. The template's rating gives none. The player's level now instead of the level met pays more than was gained in 9 pairs, against 5 for the level met; some creatures leave without dying, so a few are expected.
- **Rule.** The `xptable` column for a creature KotOR II balanced is the level it was met at plus its set's `crmod` (`autobalance.2da`), at least 0. A creature without a set keeps the template's rating. The row is unchanged.
- **Rule.** Feat 202 (Mentor) of a party member adds 3 per cent to the experience the player earns, 5 from level 7 and 7 from level 13, as the feat's own description says. Kills, scripted awards and plot awards count; a level granted by a class change does not. Rounded to the nearest point: totals in the saves stop being multiples of 5 when its holder joins, and a gain of 1,343 is eight kills at 154.5 and 100 at 103 only when rounded so. **Provisional:** the rounding, and that the bonus comes before the party's share.
- **Consequences.** Characters level faster in KotOR II, and creatures met later are stronger with them.
- **Tests.** `k2_balance::a_balanced_creature_pays_by_the_level_it_was_met_at`, `k2_balance::a_mentor_in_the_party_raises_what_the_player_earns`, `autobalance::the_rating_is_the_level_met_plus_crmod`.

## Amendment 42 (2026-12-12, KotOR II): mastery by class family; balance stops in the party

- **Status:** Accepted (medium, unverified live). KotOR I is unchanged. No protocol bump.
- **Mastery.** The six prestige classes belong to the three Jedi families, and each family on the class list gives its benefit once. Light Consulars gain Wisdom, dark Sentinels Dexterity. Only the player has the benefit: original saves carry the mark on companions but no bonus in their maximums.
- **Balance.** Attack and damage growth are confirmed. A creature that joins the party has its template's values until it leaves. `GetCasterLevel` answers class levels, `GetHitDice` the balanced level.
- **State.** `CreatureBalance::suspended`, left out of a save when false.
- **Tests.** `k2_balance::a_member_of_the_party_has_its_templates_values`, `mechanics_68a::kotor_ii_gives_mastery_for_every_family_held`.

## Amendment 43 (2026-12-12): one poison at a time

- **Status:** Accepted for KotOR I (medium). The same rule runs in KotOR II, provisional. Supersedes the overlap part of amendment 32. Outcome-changing.
- **Decision.** A creature that carries a poison refuses another before any save: no roll is drawn, nothing acts, and the poison it has is not changed. This holds for an item's on-hit poison, a script's `EffectPoison` and a poison inside a linked effect, whose partners are refused with it. Counted `EffectPoison:already_poisoned` (effects) and `property:on_hit_refused` (items).
- **Kept.** Duration, ticks and the cumulative ability decrease of amendment 32.
- **Saves.** No new field; a save holding several poisons keeps them until they end. No migration.
- **Tests.** `a_second_poison_is_dropped_and_the_first_keeps_its_time`, `a_weapons_poison_on_a_poisoned_target_rolls_no_save`.

## Amendment 44 (2026-12-13): a script's effect loop does not see worn items

- **Status:** Accepted, both games (medium, unverified live). No protocol, save-schema or tick-model change.
- **Rule.** `GetFirstEffect` and `GetNextEffect` pass over what worn items give. Before, they answered these effects as permanent ones, so a script that looked for or counted a kind of effect found the item's.
- **Confirmed.** Worn items' effects survive a script's clear, surrender, death and revival, and are never dispelled (amendment 38). The getters' answers for such an effect no longer matter, since a script cannot get hold of one.
- **Not followed: death.** A behaviour description says that death ends no effect. The decision of 2026-11-01 is that every lasting effect ends at death (amendments 10 and 11). The decision stands.
- **Poison.** One poison at a time holds in KotOR II too, so amendment 43 is no longer provisional there. The order of checks agrees: an active poison first, then immunity, then one save.
- **Test.** `item_properties::the_effect_loop_passes_over_what_worn_items_give_amendment_44`.

## Amendment 45 (2026-12-13): Stealth without ranks and companions' mastery in KotOR II

- **Status:** Accepted. No protocol or save-schema change.
- **Stealth.** In KotOR II a creature with one of three powers or one feat has the Stealth skill with no rank in it (`GameTraits::stealth_without_ranks`). KotOR I is unchanged.
- **Mastery.** In KotOR II a companion has the benefit of mastery like the player (`GameTraits::companions_hold_mastery`). The Constitution a light Sentinel gets this way gives saving throws and no hit points. That is what the saves showed (`specs/creature.md`): the mark on every companion, and the maximum without it.
- **Not adopted.** A proposed change of amounts for the Sentinel family (Dexterity for light, Constitution for dark): original saves show Constitution on a light one.
- **Tests.** `effects::kotor_two_has_stealth_through_its_powers_and_feat`, `mechanics_68a::kotor_two_companions_hold_mastery_without_the_hit_points`.

## Amendment 46 (2026-12-13; provisional): mind immunity stops stun, fear, horror and confusion

- **What was wrong.** `IMMUNITY_TYPE_MIND_SPELLS` was read only by mind-affecting saving throws. `immunities_blocking` let an effect be stopped only by the immunity of its own name, so horror was stopped by fear immunity alone. The Insanity power asks `GetIsLinkImmune` about its horror effect, got no, and held a player whose mask gives mind immunity.
- **Rule.** Immunity to mind-affecting spells stops stun, horror, fright and confusion, next to the immunity of their own name. It does not stop paralysis (Stasis). Cutscene variants are never stopped, as before. The stun of Critical Strike and Sniper Shot asks the same table.
- **Sources.** Behaviour descriptions: state effects check immunities such as mind-affecting before they are applied; `FORCE_POWER_FEAR` applies to a creature without fear or mind immunity; the Stun power saves against `MIND_AFFECTING`. A public wiki (StrategyWiki, seen only through search extracts): the property protects as Force Immunity: Fear and Stun do, not as Paralysis does. Confusion is our reading.
- **Open**: sleep, droid stun and a droid's own mind immunity are unchanged and asked.
- **Saves.** No field changes. An effect already held when a save was made runs out by itself.
- **Status:** Accepted.
- **Tests** (`mechanics_67a`): `mind_immunity_stops_stun_fear_horror_and_confusion_but_not_paralysis_fe_6`, `a_power_asks_whether_mind_immunity_stops_its_horror`.

## Amendment 47 (2026-12-13): mind immunity stops sleep too

- **Status:** Accepted, both games (medium, unverified live).
- **Confirmed.** Amendment 46: stun, horror, fright and confusion are stopped, whatever applies them; paralysis and droid stun are not. No longer provisional. No exception for horror is known that would explain the earlier failure, so that was our fault.
- **New.** Sleep is stopped as well.
- **Open.** How a droid gets its immunity to mind-affecting saves; KotOR II's mind-tricked and droid-confused states, which we do not model.
- **Also confirmed: death.** A newer description says that death ends ordinary effects in both games and keeps those of worn items. That is the decision of amendments 10 and 11, which amendment 44 kept against an older description.
- **Mastery in KotOR II: nothing changed.** The saves contradict the description (`specs/creature.md`, "Companions and mastery").
- **Test.** `mechanics_67a::mind_immunity_stops_stun_fear_horror_confusion_and_sleep_but_not_paralysis`.

## Amendment 48 (2026-12-14): the main character's poison does not cross to another area in KotOR I

- **Status:** Accepted, KotOR I only. Observed in the original game. Amends decision 2 (the player's effects travel with the player). No protocol or save change.
- **Rule.** On a module transition the main character's poison is dropped, with the effects linked to it, as when it ends. Every other effect travels as before (`GameTraits::player_poison_ends_on_travel`).
- **Not covered.** Nothing is known of companions, of KotOR II, or of a save and load: they keep the poison.
- **Test.** `effects_transitions::the_main_characters_poison_ends_on_an_area_change_in_kotor_one`.

## Amendment 49 (2026-12-15): dark mastery's die, once for each class

- **Status:** Accepted, KotOR II only, medium and inferred. No protocol, save-schema or tick-model change.
- **Rule.** A dark master rolls the extra 1d8 weapon damage once for every class of the Guardian's family: a Guardian who became a Weapon Master or Marauder rolls two. Abilities and the 50 Force points still count once a family.
- **Not built.** Each Consular class is said to raise the current points by 50 again at that moment; the maximum rises once.
- **No evidence in saves:** none of the original saves holds a dark character.
- **Test.** `item_properties::each_guardian_class_adds_its_die_in_kotor_two`.

## Amendment 50 (2026-12-18): beam targets, the range of persistent looks, concealment

- **Status:** Accepted. KotOR I (a behaviour description, medium). Presentation only: no effect rule, protocol or save-schema change. Death cleanup (amendment 27) is untouched; it is asked again in research.
- **Beam target.** A beam is drawn on a creature, a placeable or a door; on any other entity `beam_on` counts `beam_target_refused` and shows nothing.
- **Range.** A persistent visual effect (kept or permanent) is not shown to an observer farther than 252 m from the camera (`visual_fx.gd` `PERSISTENT_RANGE_M`); an instant one is not limited.
- **Concealment and invisibility** add no implicit visual row: `StatusLook::of` returns none for them, as built.
- **Tests.** `objects_beams::a_beam_on_a_waypoint_is_counted_and_not_shown`; smoke `visual_fx_kept`.

## Amendment 51 (2026-12-19): a body keeps its disguise and its beams

- **Status:** Accepted, both games (a behaviour description, high confidence for what stays, medium for how it looks). Replaces the death part of amendment 27. No protocol or save-schema change.
- **Rule.** `removefxondeath.2da` lists what an ordinary death **leaves** on a body, not what it removes: the disguise and the beams. Its beam row also covers a lasting visual effect whose look is one of the game's fixed beam looks (`GameTraits::beam_looks`: sixteen in KotOR I, the same and two spray beams in KotOR II). The cutscene states (amendment 11) and what worn items give (amendment 38) stay as before; every other lasting effect ends, plain visual effects included.
- **After death.** A spared effect keeps its own duration and runs out on the body (`Expired`). A disguised body shows the disguise until then; revival takes neither away. Both go with the body when it is removed, and are saved and restored like any creature's effects. A beam's look ends when its source or its target is gone from the world.
- **The table is read** with the module (`effects::death::DeathSpares`, not saved). Without it both kinds stay, which is what both games' tables say. A type the engine does not know spares nothing.
- **Only death.** A surrender or a party removal (ADR-0012 amendment 41) still ends a disguise and beams: its exception was the cutscene states, now `EffectKind::is_cutscene_state`; `World::ends_at_death` answers for death alone.
- **Not built.** The description also spares effects of one more duration class without saying what uses it.
- **Tests.** `mechanics_67a` `death_ends_every_lasting_effect_but_cutscene_states_a_disguise_and_beams`, `a_body_keeps_only_the_beam_looks_of_its_game`, `a_beam_and_a_disguise_run_out_on_a_body_at_their_own_time`, `the_table_says_what_a_body_keeps`; `corpse_fade::a_beam_and_a_disguise_on_a_body_are_saved_and_go_with_it`; `mechanics_66b::surrender_to_enemies_strips_the_effects_of_the_caller_and_of_those_in_reach`; smoke `beam_fx`.

## Amendment 52 (2026-12-19): KotOR II's caps on summed effects, Evasion and Survival

- **Status:** Accepted, KotOR II only; KotOR I is unchanged. No protocol or save-schema change.
- **Evidence.** A behaviour description (medium confidence) for the caps and the steps of Survival; the feats' own descriptions say that Evasion takes no damage and that Survival begins below half vitality and grows towards 0.
- **Caps** (`GameTraits::effect_caps`). The increases and the decreases of a number are each cut before they are netted: ability scores 60 up and 90 down, attack 60, each saving throw 60 (a bonus against one save type counted with the rest), skills 90, damage 108. KotOR I cuts the net alone, at 10, 20, 20 and 50, and does not cap damage. The floor of 3 for an ability score is described for KotOR I and kept for both games.
- **Evasion** (`evasion_voids_damage`). `GetReflexAdjustedDamage` gives 0 instead of half when a creature with the feat passes the save or is immune to it.
- **Survival** (`survival_raises_saves`). Below half of the maximum vitality every save gains 1, and 1 more for each further tenth lost: 1 from 40 to under 50 per cent, 5 under 10. It counts towards the cap on saves.
- **Left out.** The alignment term of KotOR II's saves, which is described without values.
- **Tests.** `derive::tests::kotor_two_cuts_each_side_at_a_higher_limit`, `effects_saves_damage::kotor_two_evasion_takes_nothing_on_a_passed_reflex_save`, `effects_saves_damage::kotor_two_survival_raises_the_saves_below_half_vitality`.

## Amendment 53 (2026-12-19, measured in original saves): KotOR II's skill points and class skills

- **Status:** Accepted, KotOR II only; KotOR I keeps amendment 9. No protocol or save-schema change. Levels already taken are not recounted.
- **Evidence.** The levels recorded in original saves, 59 of two characters: what each bought and left over is exactly this rule's points in all 59. Without the feats, or with the cost read from the class advanced alone, 42 and 51 fit.
- **Points** (`GameTraits::skill_points_halved`). A level gives `max(1, skillpointbase + Intelligence modifier)`, the first level of a character four times that. KotOR I halves.
- **Class skills** (`class_skills_of_any_class`, `class_skill_feats`). A rank costs one point when the skill is a class skill of any class held, or when a feat that makes it one was held **before** the level. Such a feat taken with a level counts from the next one, and from the next one it raises the rank cap too. In KotOR I the cost follows the class advanced.
- **One of the seven feats was seen** (the one for Repair); the other six follow it.
- **Tests.** `formulas::kotor_two_skill_points_are_not_halved`, `levelup::kotor_two_reads_every_class_and_the_class_skill_feats_for_the_cost` (rules), `prestige::kotor_two_levels_give_every_skill_point_and_read_the_class_skill_feats`.

## Amendment 54 (2026-12-19): the higher tiers of Wookiee Toughness in KotOR II

- **Status:** Accepted, KotOR II only. No protocol or save-schema change.
- **Evidence.** The feats' own descriptions give the amounts; a behaviour description (medium confidence) gives the order and the rounding. Original saves hold a creature with the first tier, whose vitality fits 2 a level; none holds the second or third.
- **Rule** (`GameTraits::wookiee_toughness_tiers`). The highest tier held counts alone. Vitality: 2, 3 or 4 for each level, beside Toughness. Damage: 2 points; 5 and 5 per cent of what is left after them; 8 and 10 per cent. The share is rounded down, and all of it comes after the 2 points of Improved or Master Toughness, for each damage part, as the first tier already did.
- **Test.** `effects_saves_damage::kotor_two_wookiee_toughness_takes_the_highest_tier_held`.

## Amendment 55 (2026-12-20): natural armour adds up, the room's Force moves saves, and how Mentor rounds

- **Status:** Accepted. No protocol or save-schema change.
- **Evidence.** A behaviour description (medium confidence). The Mentor rule also gives the exact gain measured in original saves, as the earlier rule did.
- **Natural armour (both games).** Natural defence bonuses and penalties from effects all add up, as dodge does. Armour, shield and deflection keep their highest bonus and highest penalty.
- **Dodge keeps no cap.** A cap of 10 on what worn items give is described by one source and denied by another; original KotOR II saves show feats and effects together giving up to 14.
- **The room's Force and saves** (`GameTraits::room_force_moves_saves`, KotOR II). The Force rating of the room a creature stands in is added to all three saves at alignment 60 or above, taken off at 40 or below, and does nothing between. It counts outside the caps of amendment 52 (**provisional**: the order is not described).
- **Mentor (KotOR II).** A fraction of a point the bonus gives counts as a whole one. The best holder in the party counts, alone.
- **Tests.** `derive::tests::natural_armour_adds_up`, `survival::the_room_force_rating_moves_the_saves_of_kotor_two_by_alignment`, `k2_balance::a_mentor_in_the_party_raises_what_the_player_earns`.

## Amendment 56 (2026-12-20, measured in original saves): what the damage feats take off a hit, and the order

- **Status:** Accepted. No protocol or save-schema change.
- **Evidence.** The itemised combat messages that original saves keep, the feats' own descriptions, and a behaviour description (medium confidence) that agrees on the order of the first two steps.
- **Once a hit (both games).** Improved or Master Toughness takes its points off the whole hit once, not off each damage type in it. Hits of two and three types show it in both games. The first type gives first (a choice: the messages do not say). Wookiee Endurance and the higher tiers of KotOR II follow the same rule, after Toughness.
- **Ignore Pain and Inner Strength (KotOR II, `GameTraits::damage_cut_feats`).** 5, 10 or 15 per cent of the hit, rounded down, by the highest tier held; the two lines do not add up. Inner Strength is measured; Ignore Pain follows its own text and the description.
- **Toughness of a party member (KotOR II, `party_toughness_percent`).** A tenth of what is left after that cut, rounded down, and at least 2. Every recorded hit on a party member fits. Enemies show 2 on the same large hits, and a few show 3, so they keep the flat 2; why they differ is asked. KotOR I takes 2 from everyone, criticals included.
- **Order (KotOR II, `resistance_after_feats`).** Immunity, the cut, Toughness, then damage resistance. KotOR I keeps resistance before the feats, which nothing recorded decides.
- **Room Force and saves.** Its share now counts inside the limit of 60 (replaces that point of amendment 55; amendment 57 lifts the limit on what it takes off).
- **Regenerate Vitality Points (KotOR II).** Half a point more at each recovery step (a behaviour description, medium confidence; the feat's text gives no number). That a regeneration effect doubles the recovery is not built, as the effect already gives its own points.
- **Dodge from worn items.** Two descriptions now agree on a limit of 10. It is not built: in no original save does anyone wear more than 8.
- **Tests.** `effects_saves_damage::the_damage_feats_come_off_a_hit_once_whatever_its_types`, `::kotor_two_pain_feats_take_a_share_before_toughness_and_resistance`, `::toughness_takes_a_tenth_from_a_party_member_of_kotor_two`, `survival::the_regenerate_vitality_points_feat_adds_half_a_point_a_step`.

## Amendment 57 (2026-12-20, measured in original saves): what a room takes off a save has no limit

- **Status:** Accepted, KotOR II. No protocol or save-schema change. Corrects the lower limit of amendment 56.
- **Evidence.** The itemised saving throws that original saves keep. In rooms rated 30, -35 and -100 the modifier of a saving throw is the whole rating: dark characters save at -30 in the first and +35 in the second; in the third light ones save at -100 or a few points above it and dark ones at +60. A behaviour description (medium confidence) says the same.
- **Decision.** The room's whole rating counts. Together with the other effects it adds at most 60 to a save (`effect_caps.save`), and what it takes off is not limited.
- **Confirmed, no change.** The order of the damage feats in KotOR II (amendment 56), now described in full: the cut, Toughness, Wookiee Toughness, resistance. The description gives an enemy with Toughness the same tenth as a party member; recorded hits on enemies show a flat 2 or 3, so they keep the 2.
- **Not built.** That an effect restoring vitality or Force points only changes the recovery rate and gives no points of its own. It is described twice but was not seen in play, and would make such items nearly useless.
- **Tests.** `survival::a_strong_room_gives_a_save_sixty_at_most_but_takes_off_all_of_its_rating`.

## Amendment 58 (2026-12-21, measured in original saves): a template without a multiplier set is of set 3

- **Status:** Accepted, KotOR II. No protocol or save-schema change. Adds to amendment 40.
- **Evidence.** Original saves store the set of every creature. Compared with the templates, every creature whose template has no `MultiplierSet` field is stored with set 3, and its hit points are the template's times the factor of set 3 at the level it was met. Every creature whose template says 0 is stored with 0.
- **Decision.** A template without the field takes `GameTraits::absent_multiplier_set`: 3 in KotOR II, none in KotOR I. A template that says 0 stays unbalanced. Before, both were left unbalanced: such enemies were too weak late in the game and paid a few points of experience.
- **Saves.** A creature already met keeps the values it was given; nothing is repaired on load. Creatures met from now on follow the rule.
- **Tests.** `k2_balance::a_template_without_the_field_is_of_set_three_in_kotor_two_alone`, `k2_balance::a_creature_without_the_field_pays_by_the_level_it_was_met_at`.

## Amendment 59 (2026-12-23, seen in original saves): placeables and doors keep lasting looks

- **Status:** Accepted, both games. No protocol or save-schema change: the effect lists already name any entity. Replaces "on an object with a creature sheet" of amendments 14 and 19.
- **Evidence.** Original saves store lasting visual effects and beams, with their duration, on placeables in both games, and lasting visual effects on doors in KotOR II. Scripts of both games take them off again with `ClearAllEffects`.
- **Fault.** Such a look was only shown, once, when the script applied it. An area whose script puts it on as the player arrives lost it at once, because an arrival clears what is drawn and brings back what the snapshot lists; so did a load, or a return to the area. The scripts that place such looks run once, so it never came back.
- **Rule.** `EffectVisualEffect` and `EffectBeam` applied as temporary or permanent to a creature, a placeable or a door are kept effects (`World::holds_effects`). Instant ones, and those on any other object, are only shown. Every other lasting kind still needs a creature (`no_sheet`).
- **Scripts.** `GetFirstEffect`, `GetNextEffect` and `RemoveEffect` take a placeable or a door too (**provisional**: no script was found that relies on it). `ClearAllEffects` already did.
- **Look.** A kept look has no length of its own in Godot (`visual_fx.gd`): the 600 s backstop of amendment 14 ended permanent ones after ten minutes. A look that an arrival has already drawn is not drawn again by its own event. Copies of one look on one object are drawn once, for as long as any is left: scripts may add the same one again and again, and original KotOR II saves keep every copy.
- **Standing beams.** A kept beam from object to object is scenery. It has its own budget (`MAX_STANDING_BEAMS`, `MAX_STANDING`), so an area full of them neither loses some nor leaves a fight's beams without room, and it is drawn with two of its model's bolts, at the model's own rate, and not rebuilt out of view (a choice for speed).
- **Saves.** A game saved after such a script ran does not get the look back: the script has already run.
- **Tests.** `effects_visual_kept::a_lasting_visual_on_a_placeable_or_a_door_is_kept_and_ends_like_any_other`, `effects_beam_kept::a_permanent_beam_between_two_objects_is_listed_again_after_a_save`; Godot smoke `visual_fx_kept`.

## Amendment 60 (2026-12-23, seen in original saves): an original save brings its lasting looks

- **Status:** Accepted, both games. No protocol or save-schema change.
- **Fault.** Starting from an original save dropped every lasting visual effect and beam: on creatures as types that were not read, on placeables and doors because their effect lists were not read at all. The scripts that placed them have run, so nothing put them back.
- **What a save holds.** A beam is stored as an effect of type 32 on its target; the first entry of its object list is the saved id of the object it starts from. Beside it stands an effect of type 30, a visual effect, with the same id and `SkipOnLoad` set. A visual effect of its own is type 30; on placeables and doors, and where it is permanent on a creature, `SkipOnLoad` is clear; a timed one on a creature has it set and so is left out, as every such entry is. This holds for every such entry in the saves checked.
- **Rule** (`effects::saved`). Types 30 and 32 are read on creatures, placeables and doors, under the rules every saved effect has: `SkipOnLoad` entries are left out, so a beam comes once. A beam whose start is not in the world is counted (`beam_no_effector`). Other types on placeables and doors are still counted (`effects.not_a_creature`).
- **Matching.** A placeable or door is found by its place in the save's list: the loader makes one entity of each, in order, and the save's order is not the content's. If the numbers differ, none of that list is read.
- **Provisional.** The third integer of a beam is taken as its miss flag; no save has one set.
- **Tests.** `effects_saves::the_lasting_looks_of_saved_placeables_and_doors_are_applied_to_the_right_ones`, `effects_saves::saved_effects_feats_and_skills_are_applied_from_a_save`.

## Amendment 61 (2027-01-02, measured in original saves): Toughness takes its tenth from the weapon's own damage

- **Status:** Accepted, KotOR II. No protocol or save-schema change. Replaces the party-only tenth of amendment 56.
- **What was wrong.** A party member lost a tenth of the whole hit and an enemy a flat 2. The flat 2 was a stopgap: large hits on enemies lose 2 or 3, which no share of the whole hit explains.
- **Evidence.** Itemised combat messages of original saves. Nearly all of 248 hits fit one rule for both sides: a tenth, at least 2, of the weapon's own damage with Strength, specialization and the feats' bonuses. None of the 24 hits on enemies loses more than that. Hits on enemies carry much damage of other types, which hits on the party seldom do, so the two looked different. Play of KotOR II shows an enemy lose 5 of 50.
- **Decision.** `GameTraits::toughness_percent` holds for everybody. The share is taken from the first part of a hit, the weapon's own (`passive_damage_resistance`, `own`), after the cut of the pain feats. The points come off the hit once, as before.
- **Not modelled.** What an upgrade adds in the weapon's own type belongs to the same part here, so a hit by an upgraded lightsaber can lose a point more than in the original. Splitting it off would let a resistance act on it twice.
- **Tests.** `effects_saves_damage::toughness_takes_a_tenth_of_the_weapons_own_damage_in_kotor_two`.
