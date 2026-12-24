<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Force powers

Decision: ADR-0028. Code: `crates/cotoroid-core/src/powers/` (`mod.rs` the cast action, its cost, the effect, the known powers and the saved state; `table.rs` what `spells.2da` says about a power), `crates/cotoroid-core/src/script/power_routines.rs` (the routines), the talent path in `crates/cotoroid-core/src/script/ai_routines.rs`. CLI: `module run ... --power-trace` (one line per cast fact; the counters also print with `--combat-trace`), `--pc-power ROW`, `--pc-force-points N`. Tests: `crates/cotoroid-core/tests/powers.rs`. Nothing here comes from game content; routine names, constant names and table columns appear as identifiers.

## 1. Reference survey (pinned commits of `docs/UPSTREAM.md`)

| Topic | reone | KotOR.js | xoreos |
|---|---|---|---|
| The cast action | `CastSpellAtObjectAction::execute` completes at once, does nothing | `ActionCastSpell`: walks into `getCastRange`, then pauses the combat round for its length and starts a `SpellCastInstance` | none |
| Talent use | not implemented | `TalentSpell.useTalentOnObject`: a combat-round action with the conjure animation (`castout1`, `castout3`, `throwgren`; two rows special-cased) | none |
| Times | none | a fixed 3 s conjure, then `casttime × 0.5` of projectile travel; the impact at the end of conjuring, or at the end for range `L` | none |
| Range | none | `S` 10 m, `M` 15 m, `L` 28 m, `W` 15 m, `P` and `T` unlimited (touch 2.25 m in a comment) | none |
| Cost | none | `forcepoints` read, never spent | none |
| Effect | none | `impactscript` run with the caster as caller | none |
| Routines | `GetSpellId`, `GetSpellTargetObject`, `GetSpellSaveDC`, `GetLastSpellCaster`, `GetWasForcePowerSuccessful` throw "not implemented" | `GetSpellTargetObject` the caller's last spell target; `GetSpellSaveDC` returns 10 (computes `10 + spellcaster levels` and drops it); `GetWasForcePowerSuccessful` 0; `GetLastForcePowerUsed` the last power or -1; `ResistForce` `d20 + level > 10 + caster level`; `GetCasterLevel` total class levels | none |

No reference states when a power is paid for, whether a cast is committed, or what a cast does to a round. A decision of ADR-0028 settles the first two for Cotoroid.

## 2. The table

`crate::powers::table::power_row` reads, through the rules handle (`RulesTables::spells`, typed `forcepoints`, the rest as extra columns; names checked against both local tables):

| Column | Meaning | Blank |
|---|---|---|
| `forcepoints` | the cost | 0 |
| `range` | `T` 2,250 mm, `S` 10,000, `M` 15,000, `W` 15,000, `L` 28,000; `P` no limit | no limit |
| `impactscript` | the script that gives the power its effect (lowercase) | none |
| `conjtime`, `casttime`, `catchtime` | milliseconds, to ticks as `ms × 3 / 50` rounded half to even | 0 |
| `conjanim` | `up` → `castout3`, `throw` → `throwgren`, else `castout1`; the loop and the catch: section 9 | `castout1` |
| `catchanim` | a clip for the catch during `catchtime` (`CATCH` → `catchsab`); with `throw` it makes the throw a saber throw | no catch |
| `hostilesetting` | 1: a hostile power (combat state, decision 1 of ADR-0028) | not hostile |

Module loading reads every named `impactscript` with the hook scripts.

## 3. The cast, step by step

At the front of the caster's queue, one step per tick (`World::step_cast`):

1. Not started: a dead caster fails `CasterDead`; a gone target object `TargetGone`; a dead target creature other than the caster `TargetDead`.
2. Out of range: approach (`World::approach_step`, `SteerStopReason::Cast`), or fail `Unreachable`. A cast at the caster, or a power without a range limit, is always in range.
3. In range (the table's range plus each creature's radius less 100 mm, the target's only for a creature target): the cast **starts** at tick `s`. Nothing is checked or paid: the caster stops and faces the target, `AnimationStarted` (the conjuration animation, its MDL length when the model has it; the hold and catch cues follow, section 9), `CastStarted { cost, impact_tick, end_tick }`. The caster's last power and target are recorded (`GetLastForcePowerUsed`, `GetSpellTarget`); a hostile power at another creature puts both in combat until `end_tick + 480`.
4. Tick `s + conj`: conjuration completes. The cost is checked again and paid, temporary points first, never below zero (`NotEnoughForcePoints { needed, had }` and nothing spent when the points are gone, ADR-0028 amendment 5). Not for `bCheat`, fake, instant or item casts.
5. Tick `s + conj + 1` (at most the last tick): the power **takes effect** (section 4).
6. Tick `s + span - 1`, where `span` is `max(1, conj + cast + catch)` (90 ticks, 1,500 ms, for the common powers; 180, 3,000 ms, for a saber throw): the action ends. A caster in combat gets its `OnEndCombatRound`, and a waiting steer starts.

An item that is not thrown has the clock of its family (`use_actions/timing.rs`; effect / span in ticks): droid shield 0 / 80, forearm band 36 / 60, medical item, stim, repair and recovery kit 45 / 90, droid utility device 18 / 90. It starts a 180-tick round if none runs (`next_round_at`), runs inside one that does, its effect measured from its own start, and its end-of-round hook comes at the round's end. Any other item keeps `span = max(180, conj + cast + catch)` and its effect at `conj + cast` (or the throw's flight); one that is worn and used on its wearer takes effect at `conj + 1` (provisional; ADR-0028 amendments of 2026-12-14 and 2026-12-15). `bInstantSpell`: no range check, no approach, no payment; the effect at `s`, `span` 90 ticks (1,500 ms).

A cast ended before step 4 (a clear, a move, death) costs nothing; after it nothing is refunded.

From step 3 on the cast is **committed**: a steer gets `SteerSuppressed { until: end_tick }`, a `Stop` withdraws it, a `Replace` `Attack` or `Interact` starts after the cast; `ClearAllActions`, `MoveIntent` and death end it at once with `CastFailed` when it has not taken effect yet, and with `CastCut` when it has (the effect stands, nothing is refunded; ADR-0028 amendment 6). The use of an item that is not thrown is the exception: once begun, `ClearAllActions` leaves it at the front of the queue to its end (ADR-0028 second amendment of 2026-12-15). Before step 3 a steer cancels it (`CastFailed { Cancelled(Steer) }`).

## 4. Taking effect

**Admission and payment (ADR-0028 amendment 3).** A queued cast is checked when it is queued: the whole pool, temporary points included, must be at least the adjusted cost (equality is enough). A refusal queues nothing, spends nothing and reports `CastFailed { NotEnoughForcePoints }` under an action id that is never queued. Nothing is reserved. The cost is checked again and spent when conjuration completes (section 3, step 4), temporary points first (`EffectTemporaryForcePoints`, a spent one leaves `Depleted`). `bCheat` and fake casts skip both checks and the spend; an instant cast takes the first check and never pays. The spell-failure abort is not built: no constructor makes such an effect. A drain after payment neither cancels the cast nor refunds it.

1. The effect no longer checks or spends: a power that was paid for takes effect whatever the pool is now; `GetWasForcePowerSuccessful` true; `CastCompleted { spent, force_points, impact_ran }` (`spent` is the cost paid at conjuration).
2. A target object that is gone: `CastFailed { TargetGone }`, nothing refunded. A target that died during the cast is still the target.
3. (Step 3 of the old order, the spend, moved to section 3.)
4. The impact script runs with the caster as `OBJECT_SELF` (`ScriptSource::Spell(row)`) and the spell context in its event data. Effects it makes carry the row as their spell id (`GetEffectSpellId`, `GetHasSpellEffect`), also when a `DelayCommand` continuation applies them later (ADR-0026 amendment 23). An `ExecuteScript` from it keeps the context; a `DelayCommand` continuation does not, so an effect made inside the continuation stores -1.

## 5. Routine answers

| Routine | Answer |
|---|---|
| `ActionCastSpellAtObject`, `ActionCastSpellAtLocation` | queue a cast; `bCheat`: no knowledge check, no cost; `bInstantSpell`: no time, and in KotOR I (`GameTraits::instant_cast_restarts_round`) a round already started is reset to 1,500 ms from the cast (ADR-0028 amendment of 2026-12-18); `nMetaMagic`, `nDomainLevel`, `nProjectilePathType` not read |
| `ActionCastFakeSpellAtObject`, `ActionCastFakeSpellAtLocation` | a fake cast |
| `ActionUseTalentOnObject`, `ActionUseTalentAtLocation` with a power | a cast (ADR-0022 amendment 1 decision 16 refused it) |
| `GetSpellId` | the power of the running impact script, else -1 |
| `GetSpellTargetObject`, `GetSpellTargetLocation` | its target object and place (an object's location); outside an impact run, the caster's last cast |
| `GetSpellSaveDC` | 10 + levels in `spellcaster` classes + the Wisdom modifier |
| `GetCasterLevel` | total class levels, never the balanced level |
| `GetLastSpellCaster`, `GetLastSpell`, `GetLastSpellHarmful` | the `EventSpellCastAt` of the running `OnSpellCastAt` hook; else `OBJECT_INVALID`, -1, 0 |
| `GetWasForcePowerSuccessful` | the last cast took effect and was not marked unsuccessful |
| `SetForcePowerUnsuccessful` | marks the last cast unsuccessful |
| `GetSpellTarget` | the object of the creature's last cast |
| `GetLastForcePowerUsed` | the power of the creature's last started cast, else -1 |
| `GetAttemptedSpellTarget` | the object of the cast at the front of `OBJECT_SELF`'s queue |
| `GetCurrentAction` | `ACTION_CASTSPELL` for a cast |
| `ResistForce` | resisted when spell-immune, or when `d20 + caster level` is below the target's Force resistance; no roll without a resistance. The level is the sum of all the caster's class levels, else twice the power's innate level less one (ADR-0028 amendment of 2026-12-18) |
| `GetIsLinkImmune` | 1 when an immunity of the target stops one of the effect's parts |
| `DisplayFeedBackText` | counted, nothing shown |
| `SignalEvent` with `EventSpellCastAt` | the object's `OnSpellCastAt` hook, at once, nested |
| `GetHasSpell` | 1 only when the creature knows the power **and** its pool covers the adjusted cost (a cost of 0 or less always does); 0 for an unknown power |
| `GetCreatureHasTalent` | the creature knows the power (the sheet's powers) |
| `GetCreatureTalentBest`, `GetCreatureTalentRandom` | as ADR-0022 amendment 1, skipping powers the creature cannot pay for now |

## 6. Who knows what

`Progression::powers` on the sheet: the `Spell` entries of `KnownList0`..`KnownList9` in each `ClassList` entry of the UTC (instance list over template list) and of a save's creature structs; for the player, the spec's `force.powers`, with `force.points` as its current and maximum Force points. `World::known_powers`, `World::knows_power`, `World::learn_power` are the store's API (level-up adds through `learn_power`).

## 7. Provisional choices

Committed cast; ranges; the cast's span; the end-of-round hook and combat state; success; save DC; talent searches skip unaffordable powers; the spell context outside an impact run; fake casts; no resistance or immunity; when the cost is checked and spent; `bCheat` and `bInstantSpell`; the conjuration animation; a target that dies or leaves; the `OnSpellCastAt` hook; the caster's clip families and phases; a cancelled cast ends its sequence; the pose after a load; `castanim` is not read.

## 8. The player's cast and an item's cast (ADR-0030, protocol v11)

`CoreCommand::CastPower { actor, power, target, queue }` (the leader; class `Interaction`) queues the cast of section 3 for a power the actor knows. The refusals are results (`CannotCast`): `NotAPower`, `NotKnown`, `NotEnoughForcePoints { needed, had }` (checked at the command and again, with the payment, when its conjuration completes). `Query::Powers { owner }` lists the powers an owner knows with cost, reach, whether the power is hostile and whether the owner can pay now. An item's cast (`UseItem`) is the same action with `CastAction::item` and the `cheat` flag: no points, no knowledge, `ItemGone` if the item vanishes, a charge or a unit spent when the power takes effect (`specs/items.md` section 10). CLI: `module run <m> --cast TICK:#ACTOR:POWER:#TARGET --pc-power ROW --pc-force-points N`; Godot: key P and the Cast buttons. A run on a module (either profile) casts a power at a hostile creature: its Force points are spent when it takes effect and the content's impact script applies its damage effect.

## 9. The caster's sequence (ADR-0028 amendment 1)

Code: `crates/cotoroid-core/src/powers/sequence.rs`, the families in `table.rs`. Presentation only: cues are `AnimationStarted` events; no timing or outcome depends on them.

| Phase | When | Clip | Ends |
|---|---|---|---|
| Conjure | the cast's start tick | the family's one-shot: `castout1` (`hand`, `dark`, blank, other), `castout3` (`up`), `throwgren` (`throw`), `throwsab` (`throw` with a `catchanim`) | after the model's clip length (1 s if unavailable) |
| Hold | the end of the conjure clip, if before the impact tick and the model has the loop | `castoutlp1`, `castoutlp3`, `throwsablp` (none for `throwgren`); looping | at the end of the cast phase (`conj + cast`; an item's cast: the impact tick) |
| Release | the end of the cast phase | back to the ready or idle pose; a row with `catchanim` plays `catchsab` once | the clip's length |

A cast that fails after it started has no later cue; the Godot stepper removes the caster's cast cue on `CastFailed`, or on `CastCut` for a cast cut after it took effect. A restored cast shows the cue `World::cast_cue_now` derives from the saved round. `castanim` and the hand visuals are not read. Fake casts play the same phases over their span; an instant cast only its conjure and holds its caster 90 ticks.

## 10. The cost by alignment (ADR-0019 amendment 3)

`spells.2da` `goodevil` is `G` (light), `E` (dark) or `-`. `PowerRow::side` reads it; `World::power_for(caster, spell)` returns the row with the cost the caster pays: `alignment::adjusted_power_cost(cost, side, good_evil)`. The band is `floor(alignment / 10)` (ADR-0052):

| Alignment | Light power | Dark power |
|---|---:|---:|
| 0-9 | 175% | 50% |
| 10-19 | 150% | 70% |
| 20-29 | 150% | 80% |
| 30-39 | 125% | 85% |
| 40-49 | 125% | 90% |
| 50-59 | 100% | 100% |
| 60-69 | 90% | 125% |
| 70-79 | 85% | 125% |
| 80-89 | 80% | 150% |
| 90-99 | 70% | 150% |
| 100 | 50% | 175% |

The result is truncated, with no minimum of one. A neutral power and a free power pay the table's cost. The Force points spent, `CastStarted.cost`, `CastCompleted.spent`, the not-enough-points refusals, `can_afford`, the character sheet's power list and the item screen's power view all use this one number: the original's description can read one higher, and we do not copy that.

## 11. Force-point regeneration (ADR-0027 amendment 8)

`regeneration.2da` (two rows, columns `healthregen` and `forceregen`; the same file in both profiles, 90 bytes) is read at module load (`survival::RegenRates`, content read again on a restore). Row 0 is in combat, row 1 out of combat. The table gives **0.0 hit points in both rows** and **1.0 Force point out of combat, 0.0 in combat**; so the core restores no hit points over time (kept as found) and one Force point a step out of combat.

- **The step.** On every tick that is a multiple of `REGEN_INTERVAL_TICKS` (360 = 6 s) every living creature with hit-point data gains the row's amounts (whole points; a fraction rounds to the nearest, a negative cell counts by its magnitude as KotOR.js does), never past its maximum. The row is chosen by `in_combat` (the 8 s window). Because the step is keyed on the tick number, not on a counter, nothing is saved and a restored run steps exactly as the uninterrupted one.
- **Provisional.** The interval: one reference engine (KotOR.js, `regenTimerMax = 6`) uses 6 s with no source; the other two implement nothing. The rule applies to every creature with a sheet, as KotOR.js does; the original's own scope is unknown.
- A profile without the table regenerates nothing. `EffectRegenerate` is a separate rule and is unchanged.
- **Update 2026-11-07 (ADR-0028 amendment 3; low confidence).** For **party members** the table step is replaced: each living member with a positive maximum, out of combat and below it, adds its maximum to `SurvivalState.force_regen` every tick; 6,000 units (1% a second at 60 ticks a second) are one whole point, credited up to the maximum, the remainder kept. A maximum of 100 gives one point a second, 200 two. Combat pauses the accumulator; death, leaving the party or a full pool clears it. `forceregen` no longer scales this rate and is skipped for party members; it still serves creatures outside the party at the 360-tick step above. The accumulator is saved (skipped while empty). Hit points still do not return. Tests: `a_party_member_recovers_one_percent_of_its_maximum_a_second_out_of_combat`, `fractional_progress_carries_across_ticks_and_the_maximum_caps_it`, `no_force_points_return_in_combat_or_to_the_dead_or_to_a_member_with_no_maximum`, `the_recovery_progress_is_saved_and_the_restored_run_is_the_same`.

**Update 2026-11-15 (ADR-0028 amendment 5).** The per-tick addition is maximum + temporary points, and the cap is maximum + temporary points. The in-combat floor of 0.0001 a second is not modelled. Test `temporary_force_points_raise_the_rate_and_the_cap`.

## 12. Not built

- ~~The menu availability mask~~ **Built 2026-11-24 (section 14, ADR-0028 amendment 9):** the forbidden and required equipment bits; the range and cost bits stay the command's own refusals.
- The spell-failure abort (no constructor for the effect in the script language).
- ~~The save DC~~ **Settled 2026-11-18 (high confidence):** every class level counts, as built; script queries and power saves share it; the resistance caster level is separate. No code change. KotOR II: Force Focus 2, 3, 4, the Force Scream powers 5 more, 14 with no creature (ADR-0028 amendment 12).
- The gaps of section 4's Force-point maximum rules: a droid subrace giving 0 (K1's script constants have no droid subrace; perhaps `RACIAL_TYPE_DROID`), the Consular +50 with its unknown bonus effect, the Jedi floor.
- Item level and override caster level (the resistance level takes them first in the original).
- The direction of a targeted push (a behaviour description says toward the given coordinates; ours pushes away from the centre).
- ~~The forbid mask~~ **Built 2026-11-24 (section 14):** `forbiditemmask` is re-checked every tick with a provisional bit meaning; `requireitemmask` bit 64 is section 13's.
- The lightsaber throw: built (section 13).
- **Timing risk:** `spells.2da` rows with blank times now cast in 1 tick (once, one round). Only the 7 rows outside the 125 standard rows can be affected, 2 of them saber throws.

## 13. Lightsaber throw (ADR-0028 amendment 7)

- **The saber is required.** A power whose row has `requireitemmask` needs bit 64, a lightsaber held in either hand; a row without the column that is a `throw` with a catch clip (a saber throw) gets bit 64. Only bit 64 is read. It is checked when the cast starts and on every tick of the action: a cast that has not taken effect fails, one in effect is cut. Both read `MissingEquipment` since 2026-11-24 (section 14; they read `Cancelled(ClearAllActions)` before). An item's cast, a fake cast and `bCheat` skip it. **Since 2026-11-24 (section 14)** the player's order is refused (`CastRefusal::MissingEquipment`), as the original's menu mask does; a scripted cast still fails at its start.
- **Chaining.** `EffectLightsaberThrow` keeps its first target and up to two extras the script passes that are living creatures, not the thrower, not the primary, not repeated, not hostile to the primary and within 5.0 m of it (3D). The others drop out of the cue.
- **Caster marker.** When a saber throw takes effect its caster carries a kept 3.0 s `LightsaberThrow` effect with no targets; the script's own effect stays the instant cue.
- **Cast clock.** Already as built in section 3: saber throw 560/1940/500 ms (34/116/30 ticks), recovery requested at gather plus cast, delivery on the clock whether or not a release pose plays. The recovery cue is capped at `catchtime`.
- **Not built.** The hostile-cast signal to chained extras (the scripts signal their own targets; a second signal would run the hook twice).
- Tests: `crates/cotoroid-core/tests/powers_saber_throw.rs`.


## 14. Armour forbids some powers (ADR-0028 amendment 9)

- **The mask.** `forbiditemmask` of `spells.2da` (`PowerRow.forbid_mask`). K1CP: 22 rows `0x003f`, 110 none.
- **The bits (provisional).** Bit `i`, 0 to 5: the body slot holds `BASE_ITEM_ARMOR_CLASS_{4+i}` (rows 38 to 43 by default). Bit 64: a lightsaber in either hand (section 13). Robes, clothing, other body items and the creature armour slot set none. `World::equipment_bits`; `World::armour_forbid_bits(base_item)`.
- **The rule.** A power whose forbidden bits overlap the caster's equipment bits fails when its cast starts and is cut on any later tick before it takes effect (`CastFailure::ForbiddenEquipment`); nothing is spent. Item casts, fake casts and `bCheat` skip it. A player's `CastPower` is refused (`CastRefusal::ForbiddenEquipment`); a missing saber reads `MissingEquipment`. `PowerView.blocked` names the cause.
- **AI.** The party tactician never picks a blocked power. Content AI through the talent functions is not filtered; its cast fails at the start.
- **Frontend.** The power menu and quick bar grey a blocked power with its cause; the armour's inventory card names the member's powers it would block (`World::powers_blocked_by_armour`).


## 15. KotOR II Force forms, bonus Force points and the cast cost (ADR-0028 amendment)

Code: `crates/cotoroid-core/src/powers/forms.rs`, `script/force_form_routines.rs`; the traits `force_forms` and `force_adjust_cost` (`specs/games.md`). KotOR I has both off or empty, so none of this changes a KotOR I world. Live verification of every rule below is open (UNKNOWN).

| Topic | Rule |
|---|---|
| Spell values | `GetSpellBaseForcePointCost(n)` is the row's `forcepoints` (`PowerRow.cost`, 0 for a missing row or blank). `GetSpellFormMask(n)` is the row's `formmask` cell read as an integer (`0x` hex or decimal; blank, `****`, a negative value or a missing column is 0). The engine reads none of the mask's bits: the shipped scripts' `FORM_MASK_*` branches are inactive. |
| Cast cost | `GetSpellForcePointCost()` is `World::power_for(caster, spell).cost` for the running impact script's cast, else the calling creature's cast in progress; 0 outside a cast. It is the cost evaluated now, the same number the cast spent. KotOR II's cost (`force_adjust_cost`): base `forcepoints`, 0 returns 0 at once; a party member's (or the player's) `G`/`E` power reads `forceadjust.2da` row `GoodEvil / 10`, column `GoodCost`/`EvilCost` (no table, row or cell: 1.0); a multiplier above 1.0 is cut by 0.05 per point of a positive Charisma modifier (the effective one of the derived view), never below 1.0; `trunc(base x mult)`; the room's Force rating under the caster (the ARE `Rooms` entry's `ForceRating`, as the regeneration reads it) moves the cost by `trunc(rating / 20)`, subtracted at alignment 60 or above, added below 50; at least 1; Force Potency or Force Mastery as the current form `trunc(cost x 1.2)` (single precision). The arithmetic is `f32`, deterministic. KotOR I keeps section 10's percent table. The Force Body split of the cost is the Force Body row. |
| Bonus pool | The bonus pool is `CreatureSheet.bonus_force_points`, signed and never clamped: `Set` replaces, `Add` adds, either may take it below 0. It joins the derived maximum's sum before the clamp: the maximum is at least 0, and at least the hit dice for a creature that holds a Force-using class and a stored maximum (`derived.rs`); a creature whose stored maximum is 0 gets `max(0, bonus)`. `GetBonusForcePoints` answers the integer pool when the registry declares it `int` (a corrected `nwscript.nss`; bound as a variant): under the shipped `void` prototype the VM pops nothing and the value cannot reach a script, so nothing is answered. A target without a sheet is refused (counted in `routine_defaults`). The gain/loss notice for a player-made character is the bonus-point notice row. Saves made while the pool was clamped keep their stored value (no repair). |
| Bonus and current points | (Cotoroid's choice; nothing is known about current points) Raising the pool does not fill the current Force points; lowering it cuts them to the new maximum. |
| Current form | The current form is `CreatureSheet.current_form`, one slot per creature across lightsaber and Force forms (`None` is the original's 0). `SetCurrentForm` sets it only for a `spells.2da` row 258 to 268 (`powers::forms::is_form`) that the creature knows as a power (`World::knows_power`, the one known list the core keeps for all its classes); otherwise nothing changes (counted). A feat of the same number is not a form. |
| Active form | `IsFormActive(c, f)` is true when `f` is the current form and, for a lightsaber form (258 to 264), the right-hand slot holds a lightsaber (`baseitems.2da` rows 8, 9, 10; `World::holds_right_hand_lightsaber`; a saber in the left hand alone does not count); a Force form (265 to 268) needs no weapon. Armour is not checked. Deflection keeps its own either-hand check. |
| Forms in combat | `World::form_combat(attacker, defender)` is the one place a form changes an attack, applied by `apply_form_combat` to a round's inputs (the round, the attack preview and the AI's estimates read the same inputs; the item comparison of `judge_weapon_item` too). A lightsaber form counts only while active. Attacker: attack Shii-Cho +1, Makashi +3 only against a defender with a right-hand lightsaber, Shien +2, Niman +1, on every attack of the round; Makashi +3 damage on melee attacks; Soresu moves the lowest threatening natural up one (below 20 only), Ataru down one (above 1 only), after keen and the modes widened the range; Shien +1 critical multiplier; Juyo +4 on the confirmation d20 (`AttackEffects::confirm_bonus`) and one more main-hand attack (a copy of the round's first main-hand attack, placed after the main hand's). Defender, against this attacker: Shii-Cho +3 against others, Soresu +2 against the primary, Ataru +3 primary / -2 others, Shien -5 primary, Niman +1 all, Juyo -2 primary / -4 others; deflection Makashi -5, Soresu +4, Ataru -4, Shien +2, Niman +1 (added to the deflection roll when the defender may deflect). **Primary opponent (our mapping of "current attack target or last attacker"):** the target of the attack action at the front of the defender's queue (`GetAttemptedAttackTarget`); when it attacks no one, its last attacker (`Combatant::last_attacker`, `GetLastAttacker`). The terms are recorded under `ModifierSource::AttackMode`: a `Form` source is a protocol change. |
| Forms on screen | (v46, ADR-0066) Saved state needs nothing new. The forms are on screen: `CharacterSheetView::forms` is `Some(FormsView { current, active, known })` only while `GameTraits::force_forms` is on and the creature knows at least one form as a power (`known`: `FormOption { id, name, icon, lightsaber, usable }`, in row order; the name is the `spells.2da` `name` strref through the talk table, the label when there is no text; the icon the lowercase `iconresref`; `usable` is a right-hand lightsaber for a lightsaber form, always for a Force form). `CoreCommand::SetForm { creature, form }` (party members only; refused `NotInParty`, `CannotSetForm(NoForms | NotAForm | NotKnown)`; the form that is current is accepted and changes nothing) and `CoreEvent::FormChanged { creature, form }` whenever the stored form changes, by command or script. Still not done: a `Form` modifier source for the combat terms (they stay under `AttackMode`) and the talk-table lines a replicated HUD would need (the frontend takes its text from `spells.2da`). The Godot half is pending (core and protocol are built; the frontend is open). |
| Timed recovery | In combat, KotOR II's timed Force recovery (`survival.rs`) takes its base from the form: Niman (active, right-hand saber) 0.3 x `outofcombatfpbase`, Force Affinity 0.6 x `outofcombatfpbase`, Force Focus `incombatfpbase` + 0.5; any other creature `incombatfpbase`. The room multiplier applies after. Out of combat nothing changes. KotOR I's regeneration has no in-combat Force recovery and no form. |
| Script-side modifiers | The script-side modifiers (Focus +3 damage, Potency +30 %, Mastery duration x1.5 and DC +2, target saves by form) are the shipped Force-power scripts' own, through `IsFormActive`; the engine adds none. |
| Maximum Force points | The maximum Force points add Force Sensitive's 40 (both games). Feat 109 (Master Sense) adds **nothing**; original saves show no bonus from it, and the 50 belong to dark mastery of the Consular family. The rest of KotOR II's formula is in `specs/creature.md` section 12. |
| Force Body | (**provisional**: the shares are known, not the arithmetic) `EffectForceBody(nLevel)` (KotOR II routine 770) is `EffectKind::ForceBody { level }`, a lasting effect (tag `ForceBody`, `values`: the level, `GetEffectType` `EFFECT_TYPE_INVALIDEFFECT` as the neighbours). While held, a cast pays `trunc(cost x share)` of the **evaluated** cost in hit points, share 50 % (level 0), 40 % (1), 30 % (2), and the Force points pay the rest: `World::force_cost_split(caster, cost) -> CostSplit { force, vitality }` is the one function. Choices: the vitality share is truncated toward zero (a cost of 1 gives 0); hit points pay only what leaves the caster **1** (ordinary hit points less the temporary ones, so temporary hit points are neither counted nor spent), and what hit points cannot pay is paid in Force points; with several effects the highest level counts (Master over Force Body, so the smallest share); a cost of 0 stays free. The split is read at each place that asks: `can_afford` (so the AI's filters, companion tactics, the hint and the `affordable` of the power list), the admission check of a script cast, `validate_cast_power`'s refusal (`NotEnoughForcePoints { needed }` is the Force points asked, not the whole cost), and `pay_for_cast` when conjuration completes (read again then: hit points may have changed). The AI's reserve and per-point values use the Force points paid. `GetSpellForcePointCost`, `CastStarted.cost` and `power_for(..).cost` keep the whole evaluated cost. KotOR I has no such constructor. |
| Force Body level | (provisional) A level outside 0 to 2 (the share is undefined) is refused when applied, no panic, counted in `effect_stats().not_applied` as `EffectForceBody:level_out_of_range`; applied as `DURATION_TYPE_INSTANT` it is `lasting_as_instant`, as every lasting kind. A restored effect with such a level (no constructor makes one) counts for nothing. |
| Vitality payment | The vitality payment is a cost, not an attack: `World::pay_vitality` lowers the hit points directly (never below 1), with no damage reduction, saving throw, source, `Damaged` event, on-damaged hook, interruption or death; it is counted in `PowerStats::vitality_spent` (`points_spent` counts Force points only). The frontend sees it as it sees a heal: in the snapshot and the sheet; the power list ([`PowerView`]) says `cost` (Force points) and `vitality` (hit points; left out of the wire form at 0, a query answer, never saved), and `SheetPowerView.cost` is the Force points. Saved with the effect list like every kept effect; `EffectKind::ForceBody` is appended to the protocol's tag list within v46 (ADR-0066), so no fixture changes. The adapter shows it in the effects row ("Force body", "Improved Force body", "Master Force body"). |
| Bonus-point notice | (v46, ADR-0066) `CoreEvent::BonusForcePointsChanged { tick, creature, bonus, change }`: `SetBonusForcePoints` sends it for the player's own character (the module's player character; a companion the player has switched to is not "player-created", provisional) when the value changes (`change` = new less old); `AddBonusForcePoints` sends it for an amount other than 0 (`change` = the amount). **Deliberate difference:** a behaviour description says an amount of exactly 0 to `AddBonusForcePoints` prints a gain notice; we send nothing for 0. Other creatures send nothing. The adapter turns it into an item notice, "Bonus Force points gained: N" / "Bonus Force points lost: N" (`ItemNoticeKind::BonusForcePointsGained` / `Lost`, `item_notices.gd`), not held back by `SuppressStatusSummaryEntry` (only influence consumes that counter). The bonus pool row's "not built" is superseded. |

Saved state is additive (ADR-0028 amendment): both sheet fields are omitted while 0 and `None`.
Tests: `crates/cotoroid-core/tests/k2_forms.rs` (Force Body and the bonus notices: the `fm_12` and `fm_15` named tests); unit tests in `powers/forms.rs` and `combat/resolve.rs`.

**Powers for one kind of creature** (both games, medium). `PowerRow.exclusion` (`spells.2da` `exclusion`): bit 1 keeps the player from aiming the power at the living, bit 2 at a droid (`CastRefusal::DroidsOnly`, `NotOnDroids`). Scripts' casts are not checked. ADR-0028, fourth amendment of 2026-12-15.
