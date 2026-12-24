<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Effects, derived values, feats, skills, saving throws and experience

Decision: ADR-0026. Code: `crates/cotoroid-core/src/effects/` (`mod.rs` the list, apply, remove, expiry; `kind.rs` the kinds and the constructor records; `saves.rs` saving throws and experience; `progression.rs` feats, skills and experience on the sheet; `saved.rs` a save's effect lists), `crates/cotoroid-core/src/derived.rs` (the derived view's input), `crates/cotoroid-rules/src/derive.rs` (the calculation), `crates/cotoroid-core/src/script/effect_routines.rs` (the routines). Nothing here comes from game content; routine names, constant names and table columns appear as identifiers.

## 1. Reference survey (pinned commits of `docs/UPSTREAM.md`)

| Topic | reone | KotOR.js | xoreos |
|---|---|---|---|
| Storage | effect, duration type, float seconds (`object.h`) | the original struct: type, sub type, duration, expiry day/time, creator, spell id, int/float/string/object lists (`GameEffect.ts`) | none |
| Instant effects | applied, not stored | applied and also stored (a quirk) | n/a |
| Expiry | per frame, seconds; calls `applyTo` again at expiry (a bug or placeholder) | per frame, seconds; removes at expiry; no script event | n/a |
| Links | stub | unpacked into separate effects; no joint removal | n/a |
| Iteration | one index per object | one index per script instance and creature | n/a |
| `RemoveEffect` | not implemented | by identity | n/a |
| Kinds implemented | damage, death | heal, damage, temporary points, Force points, speed (with a likely bug), set-state queries; the rest stubs | none |
| Derived values | defence `10 + Dex`; attack = BAB + Str/Dex; no effects | AC `10 + class + armour + Dex`; weapon focus +1; no effects | none |
| Saves | not implemented | `d20 + stored save + ability > DC`, 0 or 1 | none |
| Feats, skills | UTC `FeatList`, `SkillList` raw | the same | `SkillList` |
| Experience | `+= amount`; level formula hard-coded | `exptable`; level computed on demand | none |

None has stacking rules or caps. The declarations of `nwscript.nss` settle the speed percentages, the `DAMAGE_BONUS_*` meaning of `EffectDamageIncrease`, the `-1` of `GetSkillRank` and the 0/1/2 of the save routines.

## 2. The effect list

- One list per creature (`World::effects`, keyed by entity), in arrival order; ids from one counter per world, never reused; serde (`SavedEffects`).
- An effect: kind and numbers, creator, spell id (`-1`, or the power being processed when a script made the effect, since ADR-0028 and ADR-0026 amendment 23), temporary or permanent, expiry tick, sub type (`SUBTYPE_MAGICAL` unless a wrapper says otherwise), link group, the applied handle, the arrival tick.
- **Instant kinds** (heal, resurrection, damage, death, heal and damage Force points) act once and are never kept, whatever duration type they get.
- **Lasting kinds** (ability, defence, attack, damage, save, skill and speed increases and decreases; temporary hit and Force points; the eight state kinds): `DURATION_TYPE_TEMPORARY` for `round_half_even(fDuration × 60)` ticks, `DURATION_TYPE_PERMANENT` until removed, `DURATION_TYPE_INSTANT` refused and counted.
- **Constructors not applied** are counted as `constructor:reason`: `presentation` (`EffectVisualEffect`, `EffectBeam`), `condition_not_modelled` (`Versus*`), `not_modelled` (every other unbuilt constructor), `no_sheet`, `dead`, `no_points`, `deleted_by_value`, `lasting_as_instant`, `unknown_duration_type`, `no_target`, `invalid`.
- **Beams and persistent looks (ADR-0026 amendment 50, from KotOR I, and amendment 59; presentation only).** A lasting visual effect or beam on a creature, a placeable or a door is kept in its effect list until it ends or is removed; an instant one is only shown. A beam is drawn only on a creature, a placeable or a door (`beam_target_refused` counts the rest); a persistent visual effect (kept or permanent) is not shown to an observer beyond 252 m; concealment and invisibility add no visual row of their own.
- **At death** (2026-11-01; ADR-0026 amendments 10 and 11): every lasting effect ends when the creature dies, harmful or beneficial (`EffectRemoved` with `Cleared`, counted as `death`). The cutscene states are kept, and so are the effects worn items give (ADR-0026 amendment 38). A disguise and beams stay on the body, with the lasting visual effects whose look is one of the game's beam looks (`removefxondeath.2da`, `GameTraits::beam_looks`; ADR-0026 amendment 51), and run out there at their own time.
- **Links** (`EffectLinkEffects(child, parent)`): the leaves of both, child first, one link group; removing or expiring one removes the group. A link holding an unbuilt constructor applies the rest.
- **Wrappers:** `MagicalEffect`, `SupernaturalEffect`, `ExtraordinaryEffect` set the sub type; `SetEffectIcon` passes through; nesting is followed to depth 16.

## 3. Time

Expiry is the first work of a tick (after the tick number advances, before the commands): every effect with `expires <= now`, creature by creature in handle order, effect by effect in id order, `EffectRemoved { Expired }`. Applied at tick `t` for `d` ticks, an effect is in force for the rest of tick `t` and through `t + d - 1`. `World::apply` (the paused phase) does not expire effects. Across a module transition the player's list travels unchanged; a kept module's lists are shifted by the time away when it is restored (ADR-0023).

## 4. The derived view

`World::derived(id)` → `RulesTables::derive(&DeriveInput)`; computed on every read, never stored or saved.

| Value | Rule |
|---|---|
| Ability score | base + ability bonuses (sum); a decrease stops at 3 |
| Ability modifier | `floor((score - 10) / 2)` |
| Base attack bonus | class attack tables |
| Attack bonus (combat) | BAB + Str (melee) or Dex (ranged) modifier + attack effects |
| Damage modifiers (combat) | Str modifier (melee) + flat damage effects (`DAMAGE_BONUS_1`..`_5`; dice bonuses counted) |
| Defence | 10 + Dex modifier (capped by the armour's `dexbonus`; at most 0 while helpless) + class defence (`acbonus`) + armour `baseac` + `NaturalAC` + defence effects (dodge and natural add up with no cap; other `AC_*_BONUS` kinds count their highest bonus and highest penalty) |
| Saves | class save tables + Con / Dex / Wis modifier + `fortbonus` / `refbonus` / `willbonus` + save effects naming that save or all saves; a typed bonus counts only against its save type. The caps on summed effects are the game's (`GameTraits::effect_caps`, ADR-0026 amendment 52) |
| Skill value | ranks + key ability modifier (`skills.2da` `keyability`) + skill effects |
| Maximum hit points | sheet maximum + (Con modifier change) × hit dice, at least 1 |
| Speed | `100 + increases - decreases` percent, clamped to 0..400 |
| Feats | none changes a value |

The armour is the item in the body slot, else the creature armour slot, read through the rules handle's `baseitems.2da` row.

## 5. Temporary points and states

- `EffectTemporaryHitpoints(n)`: `+n` current hit points at once; damage spends the pools first, in effect order (`World::spend_temporary_hit_points`, called by ADR-0022's damage after the sheet is lowered); a spent pool leaves (`Depleted`); at expiry or removal what is left is taken off, never below 1 for a living creature. `GetCurrentHitPoints` includes them.
- `EffectTemporaryForcePoints(n)`: the same on Force points (nothing spends them).
- State effects (paralyse, stun, droid stun, sleep, horror and the three cut-scene kinds): no movement (the movement phase skips the creature), no action step (the action phase skips its queue) except a combat round in progress, which finishes; positive Dexterity drops out of the defence; `World::is_debilitated` (the AI routine `GetIsDebilitated` answers it).
- **Held poses** (ADR-0026 amendment 3; `effects/pose.rs`; presentation only): a creature that a state effect holds plays a looping pose from the tick of the effect: `paralyzed` for paralysis, stun and their cutscene kinds, `sleep`, `horror` (and the cutscene horror), `spasm` for droid stun; a model without the clip uses `paralyzed`, one with neither shows none. When two hold, a fixed rank decides: paralysis, stun, droid stun, sleep, horror. The core emits an `AnimationStarted` (`looping`, no length) right after the `EffectApplied` or `EffectRemoved` of every change of the pose, and a cue of zero ticks with the ended clip when the last holding effect leaves; a corpse shows none. Nothing is saved: `World::held_pose_cues` derives the cues from the effect list for a frontend that took a world from a save. A held creature plays no hit, dodge or parry reaction and is not chosen for a paired exchange; the pose wins. Gameplay is unchanged.

## 6. Routines (K1 signatures)

| Routine | Answer |
|---|---|
| `ApplyEffectToObject` | section 2 (`combat_routines.rs` calls `World::apply_effect_record`) |
| `GetFirstEffect`, `GetNextEffect` | the first effect / the first effect with an id above the one last returned for that creature; an invalid effect at the end or for a non-creature. What worn items give is passed over (ADR-0026 amendment 44) |
| `RemoveEffect` | the effect behind the handle (and its link group), else every effect applied from that handle; unmatched calls counted; never an effect a worn item gives (ADR-0026 amendment 38, provisional; counted `refused:worn_item`) |
| `ClearAllEffects` | every effect of `OBJECT_SELF` (`Cleared`) but those its worn items give (ADR-0026 amendment 38) |
| `GetEffectType` | `EFFECT_TYPE_*` by name; a constructed, unapplied effect answers by constructor |
| `GetEffectCreator`, `GetEffectSpellId`, `GetEffectDurationType`, `GetEffectSubType` | the applied effect's; `OBJECT_INVALID`, `-1`, `-1`, `SUBTYPE_MAGICAL` (or the wrapper's) otherwise |
| `GetHasSpellEffect` | an effect with that spell id (never for a negative id) |
| `GetHasFeat` | the sheet's feat list (`World::has_feat`) |
| `GetSkillRank` | the skill value; `-1` outside the table or for a non-creature |
| `GetHasSkill` | at least one trained rank, or a skill of the table that needs no training (`untrained` = 1); ranks from items or effects do not count (both games, medium; ADR-0026 amendment 36). KotOR II also answers true for Stealth with a Force Camouflage power or the Personal Cloaking Shield feat (`GameTraits::stealth_without_ranks`, ADR-0026 amendment 45), which also let their holder enter stealth (ADR-0024 amendment 24) |
| `GetAbilityScore`, `GetAbilityModifier`, `GetAC`, `GetMaxHitPoints`, `GetFortitudeSavingThrow`, `GetReflexSavingThrow`, `GetWillSavingThrow` | the derived view; 0 for a non-creature |
| `FortitudeSave`, `ReflexSave`, `WillSave` | one d20 from the combat dice; natural 1 fails, natural 20 succeeds, else `d20 + save >= DC`; 0 or 1 (no immunity); a non-creature 0 without a roll |
| `GetReflexAdjustedDamage` | a Reflex save; half (rounded down) on success |
| `GiveXPToCreature`, `SetXP`, `GetXP` | the sheet's experience, never below 0; a level the table gives is pending until taken by `LevelUp` or the run policy (`specs/creature.md` section 8) |

Constants come from the profile's registry by name (`DURATION_TYPE_*`, `SUBTYPE_*`, `EFFECT_TYPE_*`, `SAVING_THROW_*`, `AC_DODGE_BONUS`, `DAMAGE_BONUS_*`, `DAMAGE_TYPE_UNIVERSAL`).

## 7. Feats, skills and experience on the sheet

`CreatureSheet::progression` (serde default): `FeatList`/`Feat` (repeats merged), `SkillList`/`Rank` (index = skill row), `Experience`, `fortbonus`, `refbonus`, `willbonus`, `NaturalAC`; the instance's field wins, a list replaces the list. The player built from a spec gets its classes' automatic feats through their levels (`<code>_list` = 3 and `<code>_granted` ≤ level), no skill ranks, and the experience threshold of its level. A sheet from a save or a template is not filled.


### 7.1 Experience for kills (ADR-0026 amendment 5)

| Fact | Where it lives | Notes |
|---|---|---|
| A creature's death pays the player the `xptable` cell at the row of the level the player's **experience** reaches in `exptable` (taken or pending, not the hit dice) and the column of the dead creature's `ChallengeRating` rounded down | `World::kill` calls `World::award_kill_experience` (`effects/kill_xp.rs`) after `Died`; `RulesTables::kill_experience(experience, challenge_centi)` and `XpAwardTable::award_clamped` read the table | |
| The rating is a FLOAT of the UTC (the GIT instance wins), kept on the sheet in hundredths (`Progression::challenge_rating`, 0 when absent, not saved while 0) | `Progression::from_utc` | |
| Rows and columns past the table read its last row and last column; a rating of 0 or less, no table and a blank cell pay nothing | `award_clamped`, `kill_experience` | |
| Paid only when the killer is a party member and the dead creature is not, and is hostile to the killer (reputation 0 to 10); no killer, a killer outside the party, a friendly or neutral creature pay nothing | `award_kill_experience` | |
| The player gets the whole cell whoever of the party struck the blow; the other members the 80 % of ADR-0027 amendment 4; nothing is divided by the size of the party | `change_experience` | |

Tests: `crates/cotoroid-rules/tests/formulas.rs` (`kill_experience_*_ke62d`), `crates/cotoroid-core/tests/kill_experience.rs`.

## 8. A save's effect lists

Read from the saved player struct and every saved GIT creature that becomes an entity (by its GIT index), and for lasting looks every saved placeable and door. Per entry: `SkipOnLoad` (counted), `Type` (the engine's number), `SubType` (bits 0-2 duration: 1 temporary, 2 permanent, 0 instant counted, 3 equipped counted, 4 innate counted; bits 3-4 sub type), `Duration` (seconds left), `CreatorId` (dropped, counted), `SpellId`, `IntList`. Types read (KotOR.js numbers): 0x08 set-state (3 droid stun, 4 stun, 5 paralyse, 6 sleep, 8 horror; `IntList[1]` = 1 the cut-scene kind), 0x0A/0x0B attack, 0x0D/0x0E damage, 0x0F temporary hit points, 0x1A/0x1B saves (`[value, save, type]`), 0x1C/0x1D speed, 0x24/0x25 abilities, 0x30/0x31 defence (`[modify type, value, .., .., .., damage type]`), 0x37/0x38 skills, 0x5B temporary Force points, 0x1E a visual effect, 0x20 a beam (`[look, body part, miss]`, starting from the object `ObjectList[0]` names; `beam_no_effector` when it is not there). Every other type is counted as `effects.type_<n>`. Placeables and doors, matched by the save's own order, take the last two only (ADR-0026 amendment 60); every other effect of a non-creature is counted as `effects.not_a_creature`, of creatures not spawned as `effects.creature_not_spawned`.

## 9. Events (protocol v9)

`EffectApplied`, `EffectRemoved`, `SavingThrowRolled`, `ExperienceChanged`; `ModifierSource` gains `ClassSave`, `Constitution`, `Wisdom`, `TemplateBonus`, `Effect`, `Armour`, `NaturalArmour`. A modifier source that adds nothing is left out of an attack's lists.

## 10. Recovery over time (not built)

Nothing in the core restores hit points or Force points with the passage of time.

- **Content.** `regeneration.2da` (identical in the k1-vanilla and k1-patched profiles; two rows: in combat and out of combat; columns `healthregen` and `forceregen`) gives 0.0 hit points in both states, and 0.0 Force points in combat and 1.0 out of combat. It has no interval column. Nothing else in the 2DAs restores hit points over time.
- **Not modelled.** The Force-point step (the interval is one unsourced constant in one reference engine); the item properties `Regeneration` (35) and `Regeneration_Force_Points` (54) (no interval or unit in content); `EffectRegenerate` (counted as `EffectRegenerate:not_modelled`; the protocol has no tag for it, so building it is a protocol bump).
- **Update 2026-11-07.** Party members' Force points now return at 1% of the maximum a second out of combat (`specs/powers.md` section 11, ADR-0028 amendment 3); the item properties 35 and 54 request their `value` when an effect's age exceeds 6,000 ms and then every 361 ticks (ADR-0025 amendment 11). Hit points still return only through effects. Immunity and resistance act per damage part with the greatest unlimited resistance (ADR-0026 amendment 12). The "Not modelled" list above is out of date on these points.
- **Pinned absent** by `crates/cotoroid-core/tests/recovery.rs`: `a_wounded_creature_recovers_nothing_by_itself_rg_1_rg_2`, `effect_regenerate_heals_every_interval_for_its_duration` (regenerate is built).

## 11. Not built

`GetHasSpell` (21,718 K1CP call sites; known Force powers), `GivePlotXP` (needs `plot.2da`), `ApplyEffectAtLocation`, every constructor still in `UNMODELLED_TYPES` (section 12), the feats section 12 lists as left, item properties, the Force point formula.

## 12. Feats and the effects with a rule (ADR-0026 amendment 6)

The rules are stated in the module docs of `crates/cotoroid-core/src/effects/rules.rs`; this section is the index. Every value without a source is **provisional**.

| Row | What | Where |
|---|---|---|
| 1 | Passive feats on the derived view: the conditioning chain (+1 Fortitude per feat held), the Jedi defence chain (+1 to every save per feat held). **Provisional**: `feat.2da` has no bonus column. | `PASSIVE_FEATS`, `World::rule_bonuses` |
| 2 | Toughness chain: +1 maximum hit point per hit die per feat held. **Provisional.** | `World::feat_hit_points`, `derived.rs` |
| 3 | Weapon focus (+1 attack) and specialisation (+2 damage), read from `baseitems.2da` `focfeat`/`specfeat` of the wielded weapon (the values KotOR.js uses); proficiency as a gate from `reqfeat0..4`: `is_proficient` answers any one or the all-proficiency feat; the equip gate uses only the first listed feat or the all-proficiency feat. | `weapon_feat_bonuses`, `is_proficient` |
| 4 | Implant level 0 to 3 (highest implant feat held), a gate for later rules. | `implant_level` |
| 5 | `EffectPoison`, `GetIsPoisoned`. | `rules.rs` |
| 6 | `EffectImmunity`, the three Force immunity feats, `GetIsImmune`, `GetIsLinkImmune`: an immune creature is not given the effect (`constructor:immune`). Immunity to mind-affecting spells also stops stun, horror, fright, confusion and sleep, not paralysis (ADR-0026 amendment 46). | `immunities_blocking` |
| 8 | Damage, per damage part: stored immunity percent (increases and decreases folded in the order applied, clamped to −100..100 after each step; a multi-type part takes the lowest), the force shield, the single greatest matching resistance (a resistance or immunity matches the types it shares a bit with; `DAMAGE_TYPE_UNIVERSAL` is one type; unlimited or finite; a finite limit caps what it subtracts) with Improved Toughness and Wookiee Endurance 2 points each inside that stage, off the whole hit once, clamped at 0 (KotOR II: Ignore Pain or Inner Strength, then Toughness, both before the resistance; ADR-0026 amendment 56); then the greatest damage reduction whose power is above the hit's power (NWN's order, reworked). | `mitigate_parts` |
| 9 | Assured hit, assured deflection, concealment, miss chance, invisibility against true seeing and see invisible, haste, slow, modify attacks, entangle, frightened. | `attack_effects`, `resolve_with`, `effect_extra_attacks` |
| 10 | Poison (ability types: Constitution -1 to -3; damage types: 1 to 3 hit points a round), regenerate. | `effect_ticks` |
| 11 | Force resistance and `ResistForce`: no roll without resistance; else `d20 + caster level < resistance` resists; spell immunity resists without a roll. | `resist_force` |
| 30 | Constructors still in `UNMODELLED_TYPES`. | `kind.rs` |

**The power DC (deviation 9).** `GetSpellSaveDC` is 10 plus the levels in spellcaster classes plus the effective Wisdom modifier. (Replaced: `World::power_save_dc`, ADR-0028 amendment 12 for KotOR II's numbers.)

**Modelled** (constructors, by K1CP call sites): Poison 27, Damage Resistance 20, Assured Hit 19, Disguise 17 (kept; presentation reads `EffectApplied`), Damage Immunity Increase 11, Choke 52 (a state effect, holds like paralysis), Entangle 6, True Seeing 3, Immunity 3, Force Resistance Increase 2, Regenerate 1, Invisibility 1, and without K1CP call sites Haste, Slow, Concealment, Miss Chance, Damage Reduction, Damage Immunity Decrease, Force Resistance Decrease, See Invisible, Assured Deflection, Spell Immunity, Frightened, Modify Attacks.

**Left** (still in `UNMODELLED_TYPES`, none with a K1CP call site except Lightsaber Throw, 4): Visual and Beam (presentation); Lightsaber Throw (a power's action), Confused, Time Stop, Area of Effect, Force Jump, Spell Level Absorption, Dispel Magic. Constructors with call sites that had no listed type and were counted as `not_modelled`: Force Push Targeted 31, Force Pushed 18, Force Fizzle 14, Force Shield 5, Force Resisted 4, Whirl Wind 3, Body Fuel 1, Psychic Static 1, Blaster Deflection Increase 1. **Modelled later** (section 13), as are Lightsaber Throw and Confused.

**Feats left:** sneak attack (needs the stealth rules), uncanny dodge, dueling, scoundrel's luck, Force focus and Force camouflage (powers), caution/empathy/gear head (skills), droid upgrades and logic upgrades, and the Force jump feats. (Built since: Wookiee endurance; in KotOR II its higher tiers, evasion and survival, ADR-0026 amendments 52 and 54.)

**Saved:** nothing new beyond the new `EffectKind` variants in a saved effect list. **Protocol (v29, wire added without bumping the constant):** `EffectKind` gains 24 tags, `ModifierSource` gains `Feat`.

## 13. The remaining effect types (ADR-0026 amendment 8)

`UNMODELLED_TYPES` held every constructor K1CP builds that had not been modelled. Now it holds only the two presentation types (Visual 582 K1CP call sites, Beam 226) and the types **no K1CP script constructs** (Time Stop, Area of Effect, Force Jump, Spell Level Absorption, Dispel Magic All and Best: 0 sites in `ncs frequency --profile k1-patched`, 2026-10-30). The rules are in `crates/cotoroid-core/src/effects/remaining.rs`; every number is **provisional**. Tests: `crates/cotoroid-core/tests/mechanics_69c.rs`, `tests/powers.rs` (psychic static).

| Row | Constructor (K1CP sites) | Kind | Rule |
|---|---|---|---|
| 20 | `EffectForcePushed` (18) | `State(Pushed)` | On arrival the target is thrown 3 m (`PUSH_DISTANCE_MM`) away from the effect's creator, along the walkmesh (`resolve_step` stops at an edge); it is held (cannot act or move, `is_debilitated`) while the effect lasts and plays the `knockdown` clip (fallback `dead`, entered by a `die` fall and left by a `getupdead` rise; then `paralyzed`). Applied as `DURATION_TYPE_INSTANT` it only moves the target and is not kept. No creator: no move, counted. A dead target is not moved. `IMMUNITY_TYPE_KNOCKDOWN` stops it |
| 21 | `EffectForcePushTargeted` (31) | `ForcePushTargeted` | The same from the centre of the location argument (read when the effect is parsed: no location, refused `no_location`); `nIgnoreTestDirectLine` moves the target the whole distance without the walkmesh edges stopping it. Held like a push |
| 22 | `EffectForceFizzle` (14), `EffectForceResisted` (4) | cues | An `EffectApplied` event (the frontend draws the hand effect and the resist animation), counted, never kept. The gameplay (the cost, the resist roll, `ResistForce`) is the script's and the core's own |
| 23 | `EffectForceShield` (5) | `ForceShield` | `forceshields.2da` row `nShield` (read at module load, never saved): `damageflags` the damage types absorbed, `amount` the points, `permanent` never runs out. A shield soaks damage of its types after the immunity percent and before resistance and reduction; a spent shield ends (`Depleted`). The row's `resistance` caps what one hit takes from the shield (0 or blank: no cap, provisional) and `vulnerflags` names the damage types that drain the pool at twice what they absorb; the absorbed amount never exceeds the pool (ADR-0028, amendment of 2026-12-18). The visual columns other than `visualeffectdef` are not used. No table or row: refused `no_row` |
| 24 | `EffectWhirlWind` (3) | `State(Whirlwind)` | Held like a state effect; its pose (`whirlwind`, fallback `paralyzed`) ranks over every other |
| 25 | `EffectLightsaberThrow` (4) | cue | An `EffectApplied` event with the entity index of each target (-1 for none) and the advanced flag; never kept. The throw's damage is the script's own effects |
| 26 | `EffectBodyFuel` (1) | instant | Hit points become Force points one for one: as many as the holder lacks and can spare (never below 1 hit point) |
| 27 | `EffectPsychicStatic` (1) | `PsychicStatic` | The holder cannot cast a Force power: `CastFailure::Silenced`, nothing spent. An item's use still works |
| 28 | `EffectBlasterDeflectionIncrease` (1), `Decrease` (0) | kept | The net per cent (increases minus decreases, 0 to 100) is the chance a ranged hit on the holder is deflected: folded into the attack's miss chance, so the d100 comes after the d20 as for concealment; a melee attack is not affected |
| 29 | `EffectConfused` (0) | `Confused` | The holder's own attacks have a 50 per cent miss chance (`CONFUSED_MISS_PERCENT`), combined with its other miss chances. `IMMUNITY_TYPE_CONFUSED` stops it |
| 30 | `GetEffectType` | | A modelled kind answers its type constant: `EFFECT_TYPE_CONFUSED`, `EFFECT_TYPE_LIGHTSABERTHROW`, else `EFFECT_TYPE_INVALIDEFFECT` (the interface has no constant for the rest) |
| 31 | both pushes | flight | (Provisional, 2026-11-18.) A push no longer puts its target at the end point in one tick: the target travels there in a straight line over `PUSH_FLIGHT_TICKS` (30 ticks, half a second), the first step in the push's tick, one `EntityMoved` a tick, before the walkers move. The end point (walkmesh unless bypassed) is cut short where the target's body would first touch another live creature's body it did not already touch (probed every 50 mm), whether or not the walkmesh is bypassed. A teleport (a script jump, a transition) ends the flight where it stands. Saved (`SavedEffects.flights`, left out when empty). `crates/cotoroid-core/src/effects/flight.rs` Since 2026-11-20 (ADR-0026 amendment 33) the flight also stops at the footprint of a closed door or a placeable, bypass or not. |

**Protocol (no version bump):** `EffectKind` gains `ForcePushed`, `ForcePushTargeted`, `ForceFizzle`, `ForceResisted`, `ForceShield`, `LightsaberThrow`, `WhirlWind`, `BodyFuel`, `PsychicStatic`, `BlasterDeflectionIncrease`, `BlasterDeflectionDecrease`, `Confused`; `CastFailure` gains `Silenced`. Both enums are `#[non_exhaustive]`.

**Saved:** nothing new beyond the new `EffectKind` variants in a saved effect list. `ObjectsState::{paused, button_mash}` (the routines of `specs/engine-actions.md` section 10) are left out while clear. Reading the new effect types from an original save is not done.
