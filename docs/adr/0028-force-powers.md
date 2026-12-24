<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0028: Force powers: the committed cast, its cost, the content's impact script, and what a creature knows (protocol v10 additions)

- **Title:** The cast action (`ActionCastSpellAt*`, power talents) with its range, facing, animation and `spells.2da` times; a started cast is the second committed action kind; Force points spent when the power takes effect; the power's impact script runs with the caster as `OBJECT_SELF` and the spell context, and the content's own effects and saving throws give the power its effect; known powers on the sheet, from the UTC class lists and the player spec; protocol v10 additions
- **Status:** Accepted (amended by Amendment 1, 2026-10-26: the caster's sequence, presentation only) (2026-10-23; the rules marked provisional below stay provisional). Amended 2026-10-23 by ADR-0030 (protocol v11): the player casts (`CastPower`), an item can be the cast (`CastAction::item`, `CastFailure::ItemGone`); the "not in scope" player command of decision 9 is built.
- **Date:** 2026-10-23
- **Amends (the amendment text is written here and pointed to from those ADRs' status lines):**
  - ADR-0015 decision 3 (the cast is the second committed kind; `SteerStopReason` gains `Cast`);
  - ADR-0022 decision 3 (the deferral of a steer or a `Replace` command to a committed round applies to a started cast) and amendment 1 decision 16 (a Force power talent is cast, no longer refused; `GetAttemptedSpellTarget` answers) and decisions 14 and 15 (known powers are read from the sheet; a talent search skips a power the creature cannot pay for);
  - ADR-0026 decisions 1 and 8 (an effect an impact script applies carries the power as its spell id, so `GetEffectSpellId` and `GetHasSpellEffect` see it) and decision 4 (the sheet's `Progression` gains `powers`);
  - ADR-0019 decision 3 (the player spec gains the optional `force` field; it is in the run header only when given);
  - ADR-0012 sections 5 and 10 (a new action kind, saved with its queue; the power state joins the save contract);
  - ADR-0010 (protocol v10, shared with the other parts of the same change; each adds its own variants).
- **Builds on:** ADR-0006 (integers only: `spells.2da` milliseconds become ticks by integer half-to-even rounding), ADR-0009 (routines bound by name and signature), ADR-0016 decision 7 (the combat log contract), ADR-0020 (the approach), ADR-0024 (hostility), ADR-0026 (effects, saving throws).
- **Spec:** `specs/powers.md` (the reference survey, the columns, the timeline, the routine answers).

## Context

Since ADR-0022 amendment 1 the content's combat AI finds Force powers in a creature's talents, and the core refused every power use: in a duel run of the first module (9,000 ticks, both profiles) the two fighters that fight each other by script asked for a power twice and lost those rounds. `GetHasSpell` alone has 21,718 K1CP call sites, `GetCreatureTalentRandom` 7,987, `ActionUseTalentOnObject` 2,893, `GetLastForcePowerUsed` 443 and `GetWasForcePowerSuccessful` 222. Decision (2026-10-22, from play of the original for attacks and an assumption for casts, so provisional for casts): a started cast is committed like an attack: a steer given during it waits, the power takes effect and is paid for, then the leader moves; queued casts are cancelled.

The three reference engines (pinned commits of `docs/UPSTREAM.md`) give little: reone's `CastSpellAtObjectAction` completes at once and does nothing, and its spell routines throw "not implemented"; xoreos has no casting; KotOR.js plays a conjure animation with a fixed 3 s conjure time, runs the `impactscript` with the caster as caller, maps `range` letters to metres, and never spends Force points (`specs/powers.md` section 1). The profile's `spells.2da` has the columns `forcepoints`, `range`, `impactscript`, `conjtime`, `casttime`, `catchtime`, `conjanim`, `castanim` and `hostilesetting` (both local tables; 132 rows, 14 distinct impact scripts named by 125 rows, 3 of the 14 not present in either stack; 125 rows conjure 170 ms and cast 1,330 ms).

## Decision

1. **The cast action** (`crate::powers`, `Action::Cast(CastAction)` on the caster's queue, serde, saved with the queue). Queued by `ActionCastSpellAtObject(nSpell, oTarget, nMetaMagic, bCheat, nDomainLevel, nProjectilePathType, bInstantSpell)`, `ActionCastSpellAtLocation(nSpell, lTargetLocation, nMetaMagic, bCheat, nProjectilePathType, bInstantSpell)` and a power talent (`ActionUseTalentOnObject`, `ActionUseTalentAtLocation`). Refused at queueing, counted by reason: a caster that is not a living entity, an invalid target, a row the table does not have, a power the caster does not know (unless `bCheat`), an uncommandable owner. At the front of the queue, one step per tick:
   - a dead caster fails `CasterDead`; a target object that is gone fails `TargetGone`; a dead target creature (not the caster) fails `TargetDead`;
   - **range**: the `range` letter in millimetres, `T` 2,250, `S` 10,000, `M` 15,000, `W` 15,000, `L` 28,000 (KotOR.js, touch from the NWN table); `P`, blank and unknown letters have no limit; a cast at the caster itself is always in range. Out of range the caster approaches with the `Interact` approach (`World::approach_step`, `SteerStopReason::Cast`), or fails `Unreachable`;
   - in range, without the Force points the power costs (decision 2), it fails `NotEnoughForcePoints { needed, had }`; otherwise **the cast starts**: the caster stops, **faces** the target or the place at once, the **conjuration animation** starts (`AnimationStarted`; `conjanim` `up` is `castout3`, `throw` is `throwgren`, anything else `castout1`, KotOR.js without its row exceptions; presentation only), and `CastStarted` is emitted.
   - **Times**: the power takes effect `conjtime + casttime` after the start (milliseconds to ticks, `ms × 3 / 50` rounded half to even: 170 + 1,330 ms is 10 + 80 = 90 ticks). The cast occupies one combat round (`ROUND_TICKS`, 180), or `conjtime + casttime + catchtime` when that is longer; the effect is clamped to its last tick. `bInstantSpell` takes effect in the step the cast starts and ends there. Timing never depends on a frontend's animation player.
   - **Committed**: `Action::is_committed()` is true for a cast once it has started; its approach is not committed. By the one rule of ADR-0015 decision 3 (`steer_cancels`) a steer cancels a queued or approaching cast (`CastFailed { Cancelled(Steer) }`), and waits for a started one: `Accepted`, then `SteerSuppressed { until }` (the cast's last tick), and at that tick the cast ends and the steer starts. A `Stop` withdraws the waiting steer. A `Replace` `Attack` or `Interact` waits the same way and its action starts after the cast. A script's `ClearAllActions`, a `MoveIntent` and the caster's death end it at once (`Cancelled(ClearAllActions | MoveIntent)`, `CasterDead`); a state effect does not hold a started cast (ADR-0026 treats it as a round in progress).
   - **The round's end**: the action ends; when the caster is in combat its `OnEndCombatRound` is queued, as after an attack round, so the content's AI picks its next action there. A hostile power (`hostilesetting` 1) cast at another creature puts both in combat until 8 s after the cast's end (ADR-0022 decision 10).
   - `ActionCastFakeSpellAtObject` and `ActionCastFakeSpellAtLocation` (55 call sites) queue a **fake** cast: shown for its own times (no round), at no cost, with no impact script, no last power and no end-of-round hook; `CastCompleted` reports `spent 0` and no impact.

2. **The cost**. The Force points of the `forcepoints` column (blank 0), read from the caster's sheet (ADR-0019; `CurrentForce`, `ForcePoints`). They are checked when the cast would start (refused, nothing happens) and again when it takes effect (it fails then, nothing is spent, the round still runs out because it is committed), and **spent when it takes effect**: the sheet's current points, which hold temporary points (ADR-0026), and the temporary points of `EffectTemporaryForcePoints` first, in effect order; a spent effect leaves (`Depleted`). `bCheat` and fake casts cost nothing.

3. **The effect.** When a power takes effect: the points are spent, the caster's record is updated, `CastCompleted` is emitted, and the power's `impactscript` runs with the caster as `OBJECT_SELF` (`ScriptSource::Spell(row)`) and the spell context in its event data: the power, the caster, the target object or the place, and whether it is hostile. A script it starts with `ExecuteScript` keeps the context; a `DelayCommand` continuation does not. The content's impact script applies the ADR-0026 effects and rolls its saving throws; every effect it applies carries the power as its spell id. The engine adds nothing of its own, so no power is special-cased. A power without a loaded impact script still takes effect and is paid for (counted). A target object that disappeared during the cast makes it fail at that moment, nothing spent.

4. **Loading the impact scripts.** Module loading reads every `impactscript` the profile's `spells.2da` names with the hook scripts (and closes them over `ExecuteScript` as before), so a power cast later in the module finds its script.

5. **Routines** (`crates/cotoroid-core/src/script/power_routines.rs`, chained by `all_tables()`; 18 routines, picked by K1CP call sites): `GetWasForcePowerSuccessful` (222), `ActionCastFakeSpellAtObject` (49), `GetSpellId` (46), `GetSpellTargetLocation` (28), `GetSpellTarget` (10), `GetSpellTargetObject` (10), `ActionCastSpellAtObject` (7), `DisplayFeedBackText` (7), `ActionCastFakeSpellAtLocation` (6), `GetIsLinkImmune` (6), `ResistForce` (5), `GetLastSpell` (4), `GetLastSpellCaster` (3), `GetSpellSaveDC` (2), `GetCasterLevel` (1), `GetLastSpellHarmful` (1), and the other halves `ActionCastSpellAtLocation` and `SetForcePowerUnsuccessful` (0). `GetLastForcePowerUsed` (443, `combat_routines.rs`) answers the power of the creature's last started cast, and `GetAttemptedSpellTarget` (`ai_routines.rs`) the object of the cast at the front of its queue. The answers:
   - `GetSpellId`: the power of the running impact script, else -1; `GetSpellTargetObject`, `GetSpellTargetLocation`: its target object and place (a target object's own location), else the caster's last cast (KotOR.js);
   - `GetSpellSaveDC`: 10 plus the caster's levels in the classes `classes.2da` marks `spellcaster` (KotOR.js); `GetCasterLevel`: total class levels (KotOR.js);
   - `GetWasForcePowerSuccessful`: true when the creature's last cast took effect and no `SetForcePowerUnsuccessful` cleared it, false after a failed cast and before any;
   - `ResistForce` and `GetIsLinkImmune`: 0, no roll: no creature has Force resistance or immunity in the model (`EffectForceResistanceIncrease` and the resistance feats are counted, not applied, ADR-0026); `DisplayFeedBackText`: counted, nothing shown (presentation);
   - `SignalEvent(o, EventSpellCastAt(oCaster, nSpell, bHarmful))` fires the object's `OnSpellCastAt` hook (`ScriptSpellAt`, `ScriptHook::SpellCastAt`) at once, nested in the signalling script as a user-defined event is (ADR-0012 section 4); `GetLastSpellCaster`, `GetLastSpell` and `GetLastSpellHarmful` answer from its event data, and `OBJECT_INVALID`, -1 and 0 in any other run.

6. **Who knows what** (one public store). A creature's powers are on its sheet (`Progression::powers`, saved with the sheet): the `Spell` entries of `KnownList0`..`KnownList9` of each UTC `ClassList` entry (the instance's list replacing the template's, as ADR-0026 decision 4 reads feats), and of a save's creature structs through the same reader. The player spec gains an optional field, `force: Option<PlayerForce { powers, points }>` (CLI `--pc-power ROW` repeatable and `--pc-force-points N`); its powers enter the sheet and its points are the player's current and maximum Force points (no formula gives them). It is left out of the run header when absent, so every earlier header line is unchanged. The API is `World::known_powers(id)`, `World::knows_power(id, spell)` and `World::learn_power(id, spell)`; `GetHasSpell`, `GetCreatureHasTalent` and the talent searches read it (`knows_spell` now calls `knows_power`), and level-up (`classpowergain.2da`) adds with `learn_power`. A talent search (`GetCreatureTalentBest`, `GetCreatureTalentRandom`) skips a power the creature cannot pay for now, counted; `GetHasSpell` and `GetCreatureHasTalent` still answer knowledge.

7. **Events** (protocol v10, marked "v10"): `CastStarted { action, caster, spell, target, location, cost, impact_tick, end_tick }`, `CastCompleted { action, caster, spell, target, location, spent, force_points, impact_ran }`, `CastFailed { action, caster, spell, reason: CastFailure }` with `CastFailure` = `NotEnoughForcePoints { needed, had }`, `TargetGone`, `TargetDead`, `Unreachable`, `CasterDead`, `Cancelled(CancelCause)`; `ScriptHook::SpellCastAt`; `ScriptSource::Spell(i32)`; `SteerStopReason::Cast`. All numbers; `PROTOCOL_VERSION` is 10 in this branch.

8. **Saved state.** The casts are in the queues (with their round: start, effect and end ticks, cost, whether it took effect, a deferred steer); the Force points and the known powers are on the sheet; `World::power_snapshot()` / `restore_powers()` (serde `PowerSnapshot`) carry per creature the last power, its target object or place and whether it succeeded. Counters (`PowerStats`, not hashed) are tooling. On a module transition the player's record travels with the player (ADR-0023).

9. **Not in scope.** A player command to cast (the frontend's power menu): no content of Phase 3's exit needs the player to cast, and a command is a protocol and paused-table addition of its own; Force resistance and immunity; the projectile as an object and its travel time; `castanim`, `catchanim` and the visual columns (presentation); `masterspell` and power upgrades; light and dark side costs; Force regeneration over time.

## Consequences

- Every hash changes (v10). In the duel run (both profiles, equal counts) one of the two scripted fighters casts a power at the other instead of losing the round: it takes effect 90 ticks after the start, costs most of its Force points, the impact script runs once (a Will save, which the target makes, and one small `EffectDamage` that the minimum-one-hit-point flag holds), and the cast's end queues its end-of-round hook; two later talent searches skip the power it can no longer pay for. The other four fight runs cast nothing.
- Static frequency-weighted coverage of the K1CP call sites rises from 96.70% to 96.81% (vanilla 96.69% to 96.81%; the first module 96.94% to 97.02%); the core has 238 world routines (220 before), 385 of 772 with the world-free set. The impact script of the run calls no fallback.
- 15 behaviours are provisional, each a named constant or one branch pinned by a test that names the id.
- The committed cast is built for both kinds; for casts it stays provisional.

## Alternatives considered

- **Spend the points when the cast starts.** Rejected by the decision that a started cast is committed: the power takes effect and is paid for when it completes; a cancelled cast costs nothing.
- **A cast takes only its `conjtime + casttime`.** Rejected: the content's AI picks its next action on `OnEndCombatRound`, and a creature that casts in combat spends a round (KotOR.js pauses the round for its length); a fake cast, which is cutscene presentation, takes only its times.
- **Hard-coding power effects** (stun for one row, damage for another). Rejected (AGENTS.md rule 7): the impact scripts are content and already apply the effects and roll the saves.
- **Rolling `ResistForce`** as KotOR.js does (`d20 + level > 10 + caster level`). Rejected for now: its source is a forum post, it would make most targets resist, and NWN rolls only against a resistance a creature has; no Force resistance is modelled yet.
- **Keeping the powers in the AI's `KnownTalents`.** Rejected: that map is content read at load and not saved; level-up and the player spec need a saved store, and the sheet already holds the feat list the same way.
- **Letting talent searches find unaffordable powers.** Rejected: an AI whose best talent it cannot pay for would pick it every round and never attack.

## Amendment 1 (2026-10-26): the caster's sequence

Presentation only. No protocol bump (the cues are `AnimationStarted` events), no save-schema change (every later phase is derived from the saved `CastRound` and the row, no field is added), no converter or cache change. Amends decision 1 (the conjuration animation) and decision 9 ("`castanim`, `catchanim` and the visual columns (presentation)" are no longer wholly out of scope: `catchanim` is read).

1. **Families** (`powers/table.rs`, named constants): by `conjanim`, `up` is `castout3` with the loop `castoutlp3`; `throw` is `throwgren` with no loop (as KotOR.js); anything else (`hand`, `dark`, blank) is `castout1` with `castoutlp1`. A `throw` row whose `catchanim` names a catch clip (`CATCH` is `catchsab`) is the saber throw: `throwsab`, `throwsablp`, `catchsab`. The table tells it from a grenade; KotOR.js's two row numbers are not used (AGENTS rule 7).
2. **Phases** (`powers/sequence.rs`), all from `CastRound` and the model's clip lengths (`script.animations`), never from a frontend: conjure at `start` for the clip's length (one second if the model has no usable length, as before); hold, a looping cue with `ticks` set, from the end of the conjure to the impact tick, only if the model has the loop and the conjure ends before the impact; the catch, a one-shot, at the impact tick, only if the row has `catchanim` and `catchtime`, and the model has the clip. `step_cast` emits the later cues on the tick they are due (it runs on every tick of a started cast: a started cast is committed, so no state effect holds it); an instant cast shows only its conjure. A fake cast plays the same sequence over its own span. A model without a clip shows no cue for it.
3. **Cancel**. A cast that fails after it started (`ClearAllActions`, `MoveIntent`, death) emits no later cue. The frontend followed only `ticks: None` loops on a clear, so a hold with a duration would have outlived the cast: the Godot stepper now notes `CastStarted`, forgets it on `CastCompleted`, and on `CastFailed` removes the caster's cue if it began at or after the start. A failure before the start touches nothing. A cancel after the effect is not reported by the core (decision 1), so the short catch plays out.
4. **Restore**. After a load nothing is re-emitted, so `World::cast_cue_now` returns the cue of the sequence playing at the current tick from the saved round, the row and the model; a stepper made around a world shows it. A test compares it tick by tick with the event stream.
5. **Not read**: `castanim` (13 `conjanim`-`hand`/`dark`/`up` rows differ from the family in it) and `casthandvisual`, `proj*`; they stay presentation work.
6. **Consequences.** Core hashes of runs that cast with cast-clip models change (new events); gameplay does not. Tests: `crates/cotoroid-core/tests/powers.rs` (sequence section), `powers::table` unit test, the stepper tests in `stepper/stride.rs`.

## Amendment 2 (2026-10-30): the Force resistance roll and the Wisdom DC

- **Status:** Accepted.
- **`ResistForce(oSource, oTarget)`** rolls only against a Force resistance (the sum of the target's `EffectForceResistanceIncrease` minus `Decrease`, at least 0): `d20 + the caster's hit dice` on the combat dice, and the power is resisted when that is below the resistance. A target spell-immune to the running power (or to every power) resists without a roll. A target with no resistance is not rolled against, as before. This is the NWN rule; the alternative of decision 5's rejected list (KotOR.js, from a forum post) stays rejected. **Provisional.**
- **`GetIsLinkImmune(oTarget, eEffect)`** is true when an immunity of the target (ADR-0026 amendment 6) would stop one of the effect's parts.
- **`GetSpellSaveDC`** is 10 plus the levels in the classes `classes.2da` marks `spellcaster` plus the caster's effective Wisdom modifier. **Provisional**: the impact scripts that compute their own DCs are unchanged.
- Force-point regeneration waits for a later change.

## Amendment 3 (2026-11-07): the cost is paid when the cast starts; the party recovers Force points

- **Status:** Accepted (2026-11-07; provisional). No protocol change (v39 stays), no fingerprint change. Amends decision 3's timing of the check and the spend, and amendment 2's last line (that Force-point regeneration waits for a later change).
- **Cost timing.**
  1. *Admission.* `queue_cast` compares the whole pool (`sheet.force_points`, temporary points included) with the adjusted cost (`power_for`); equality is enough. A refusal queues nothing, spends nothing and emits `CastFailed { NotEnoughForcePoints }` under a fresh action id that is never queued, sets the caster's record `successful = false` and counts `not_enough_force_points_at_admission`. `bCheat` and fake casts skip it.
  2. *Start.* When the action starts in range (`step_cast`) the check is made again and `spend_force_points(cost)` runs immediately before `start_cast`: temporary points first, never below zero. `CastStarted` carries the cost as before. Nothing is reserved between the two checks.
  3. *Effect.* `take_effect` no longer checks or spends. A drain after payment neither cancels the cast nor refunds it. `CastCompleted.spent` still reports the cost paid. `free_cast` (item powers) is unchanged (cost 0). The committed cast is untouched.
  4. *The player's command.* `validate_cast_power` is unchanged; the cast starts in the command's own step, so it now pays in that step.
- **`GetHasSpell`.** 1 only when the creature knows the power and `can_afford` holds (pool at least the adjusted cost; a cost of 0 or less is always affordable); an unknown power gives 0. The AI's talent search already used `can_afford`.
- **Base recovery (low confidence).** In `survival.rs`, every tick each living party member (`control.party()`) with a positive `max_force_points`, not `in_combat` and below the maximum adds its maximum to `SurvivalState.force_regen`; every 6,000 units (100 times 60 ticks a second divided by 1%) is one whole point, credited up to the maximum, the remainder kept. Combat pauses the accumulator; death, leaving the party or a full pool clears the entry. Constants `TICKS_PER_SECOND` 60, `FORCE_REGEN_PERCENT_PER_SECOND` 1, `FORCE_REGEN_UNIT` 6,000. The `in_combat` window is the existing one, unchanged.
- **The table.** `regeneration.2da` `forceregen` does **not** scale the base rate. It still drives creatures outside the party (every 360 ticks, unchanged); a party member's table Force is skipped so the two never add up. This changes the earlier behaviour (one point a 6 s step for every creature with a sheet) for the party.
- **Saves.** `SurvivalState.force_regen: BTreeMap<EntityId, u64>`, `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`, counted by `is_default()`. Older saves load; a world with no partial progress serialises as before. A party member below its maximum out of combat will usually have an entry.
- **Hashes.** Runs with a party Force use or a Force deficit change; the long scripted playthrough was **not** re-run.
- **Not adopted.** The timing of the effect inside the action, the player's menu cue, cancellation and instant casts, other powers, bands, targets and the cost floor, the creation pool and one further point are unknown; the build's choices stay. Refusal at admission reports `CastFailed` (a choice of ours; dropping the report in `queue_cast` makes it silent).
- **Tests.** `crates/cotoroid-core/tests/powers.rs`: `a_cast_at_an_object_is_paid_when_it_starts_and_runs_the_impact_script`, `clear_all_actions_ends_a_started_cast_at_once_and_the_payment_stays`, `a_cast_without_enough_points_is_refused_at_admission_and_spends_nothing`, `points_drained_after_payment_do_not_cancel_the_cast_or_undo_it`, `temporary_force_points_are_spent_first_at_the_start_r006`, `a_cast_costing_exactly_the_pool_is_admitted_and_paid_in_full`, `an_unrestricted_cast_skips_the_check_and_the_payment`, `get_has_spell_needs_the_power_and_the_points_for_it`, the proptest `random_casts_are_paid_once_and_replay`; `tests/survival.rs`: `a_party_member_recovers_one_percent_of_its_maximum_a_second_out_of_combat`, `fractional_progress_carries_across_ticks_and_the_maximum_caps_it`, `no_force_points_return_in_combat_or_to_the_dead_or_to_a_member_with_no_maximum`, `the_recovery_progress_is_saved_and_the_restored_run_is_the_same`, `the_table_rate_serves_creatures_outside_the_party_and_hit_points_do_not_return`; `tests/use_actions.rs`: `the_player_casts_a_power_it_knows_and_pays_when_the_cast_starts`; `tests/mechanics_68a.rs` (the alignment cost test tolerates up to two recovered points). The third-zap test of `combat_orders` still covers the start check.

## Amendment 4 (2026-11-12): the power save DC and spent temporary Force points

- **The save DC.** `World::spell_save_dc` (`GetSpellSaveDC`) is 5 plus the creature's total level in **every** class (each class at least 0; Soldier and Scout levels count), plus its Wisdom and Charisma modifiers, plus the highest Force Focus tier it holds (`FORCE_FOCUS_TIERS`: `FEAT_FORCE_FOCUS_SENSE` +1, `FEAT_FORCE_FOCUS_ADVANCED` +2, `FEAT_FORCE_FOCUS_MASTERY` +4, by constant name with rows 88 to 90 as fallback). It replaces amendment 2's 10 plus spellcaster levels plus Wisdom. The core models no level reduction, so the effective level is the class level. An object without a sheet still answers 10 (unspecified). The +4 tier and the level and ability cases are confirmed; the +1 and +2 tiers are not.
- **Spent temporary Force points.** When a cast spends a `TemporaryForcePoints` effect to zero, that effect leaves **alone** (`EffectEnd::Depleted`); the rest of its link stays. K1CP's boss buff therefore keeps its ability increases after its temporary points are used. Spent temporary hit points and a spent Force shield still end their whole link (ADR-0026 amendment 24).
- **Hashes.** Every run in which a creature with a sheet reads its DC (impact scripts that call `GetSpellSaveDC`, and saves against powers) can change; a linked temporary-points effect changes what stays after a cast. The long scripted playthrough was **not** re-run.
- **Tests.** `crates/cotoroid-core/tests/mechanics_67a.rs`: `the_power_save_dc_is_five_plus_every_level_wisdom_charisma_and_focus`, `the_power_save_dc_adds_the_wisdom_modifier`; `crates/cotoroid-core/tests/powers.rs`: `spent_temporary_force_points_leave_the_rest_of_their_link`, `temporary_force_points_are_spent_first_at_the_start_r006`.

## Amendment 5 (2026-11-15): cast phases, instant casts, resistance caster level, Force-point regeneration, push distance and range radii

- **Status:** Accepted (2026-11-15; medium confidence, provisional). No protocol change. Amends amendment 3 (the cost timing) and amendment 1 (the caster's sequence).
- **Cast phases.** The cost of a Force power is checked again and paid when conjuration completes (`conjtime`), not when the cast starts. The power takes effect on the next tick, and the action lasts `conjtime + casttime + catchtime` with **no round floor** (90 ticks for the common powers, 180 for the saber throws). A cast ended before payment costs nothing; after payment nothing is refunded. The hold loop runs to `conjtime + casttime`. Item casts keep amendment 3's times and the round floor.
- **Instant casts.** `bInstantSpell` is checked at admission, then pays nothing, checks no range, skips approach and phases, takes effect in its first step and holds its caster 1,500 ms.
- **Spell failure: not built.** The script language has no constructor for a spell-failure effect, so no content can make one.
- **Resistance.** `ResistForce` and the combat hint add the caster level: `spellcaster`-class levels, else twice the power's `inate` level less one. Item level and override caster level are not modelled.
- **Regeneration.** A party member out of combat recovers 1 % of (maximum + temporary points) a second, capped at maximum + temporary points. The in-combat floor is not modelled.
- **Push.** 5.0 m (was 3 m). **Range.** A Force power's range is the table's range plus each creature's radius less 0.1 m (the target's only for a creature target); item casts keep the table's range.
- **Save DC: not built.** The DC stays amendment 4; the tie-break is open.
- **Saved state.** `CastRound.pay_tick` (`Option<u64>`, omitted while `None`). A cast restored from an older save is treated as paid.
- **Not built.** The menu mask (needs a protocol ADR) and some unknown points; see `specs/powers.md` section 12.
- **Hashes.** Outcome change; default-run hashes change. The long scripted playthrough was **not** re-run.

## Amendment 6 (2026-11-16): a cast cut after it took effect is reported

Since amendment 5 a power takes effect about 0.17 s into its cast while the caster holds the pose for the rest of the action (1.5 s, 3 s for a saber throw). A `ClearAllActions`, a `MoveIntent` or the caster's death in that span ended the action silently: `CastFailed` is only for a cast that had not taken effect, and the Godot stepper forgot the cast on `CastCompleted`, so the hold loop could play on with the caster free.

- **New event `CoreEvent::CastCut { tick, action, caster, spell, reason }`**, appended to `CoreEvent` (additive within protocol v39, the precedent of `ItemsChanged`: no save holds events, an older reader never meets it in a stream it made). `reason` is `CastFailure::Cancelled(cause)` or `CasterDead`. Nothing is refunded and the effect stands.
- `report_cast_ends` (`crates/cotoroid-core/src/powers/mod.rs`) emits `CastCut` for an impacted cast and `CastFailed` otherwise. Counter `PowerStats::cut` (tooling; not hashed, not saved).
- The Godot stepper keeps the start of a completed cast until the next cast and drops the caster's cast cue on `CastCut`, and its open loop for a `ClearAllActions` cut, as it does for `CastFailed`. A cast noted by a restore (`hydrate_casts`) is covered too.

## Amendment 7 (2026-11-17): the lightsaber throw

- A saber throw needs a held lightsaber (`requireitemmask` bit 64, or by default for a `throw` row with a catch clip), checked at the cast's start and every tick; chaining keeps up to two extras within 5.0 m of the primary; the caster carries a 3.0 s marker; the recovery cue is capped at `catchtime`. Details: `specs/powers.md` section 13.
- **Contract.** `PowerRow.require_mask` is read from content; the marker is an ordinary kept effect (`EffectKind::LightsaberThrow`), saved like any other. No protocol, save-schema or fingerprint change.


## Amendment 8 (2026-11-22): self-only powers and items land on their user

- **Status.** Accepted (2026-11-22: self-only items are not to be put on other people). **Decision 2 and the measurement below are superseded in part by amendment 10.** **Provisional** in what marks a power self-only and in what a script's other aim does: no rule is known for either.
- **Finding.** In a late-game deck fight (5,400 ticks, Smart party tactics), one companion put the party's energy shield on the player and on the other companion, and the other cast Resist Energy on the player six times. The energy shield's row has range `T`, so nothing stopped it; Resist Energy's range is `P`, which `RANGES_MM` did not list, so it had **no range limit at all** and any target.
- **Decision.**
  1. `PowerRow.self_only` (`powers/table.rs`): the row's `range` is `P` (personal), or its `itemtargeting` is 1 and it is not hostile. In K1CP's `spells.2da` that is 13 Force powers and one special ability (the Valor, Speed, Armor, Aura, Immunity, Shield and Resist rows; all non-hostile) and 19 item rows (the energy and droid shields, the disguises, the space suit, the cold serum). One hostile plot row also has `itemtargeting` 1 and is left out: it is aimed at its target. Stims, medpacs and repair kits have neither mark and may still be used on another member.
  2. **Scripts.** `World::queue_cast_with_item` (every script path: `ActionCastSpellAt*`, talents, the tactician) turns a self-only cast aimed at anything else, a place included, onto its caster, counted in `PowerStats::self_only_turned`. A fake cast keeps its aim (a show only).
  3. **Player orders.** `CastPower` at another refuses with `CastRefusal::SelfOnly`; `UseItem` at another and `UseItemAt` refuse with `UseRefusal::SelfOnly`. Both variants are appended to `#[non_exhaustive]` enums (no protocol bump, as ADR-0030 amendment 10's were).
  4. **The party tactician.** `ai::support::friendly_profile` offers a self-only power or item to its user only, so a Smart companion never heals or buffs another member with one.
  5. **Frontend.** `QuickbarEntry.self_only` (left out while false) and the Godot quick slot: Shift (give to a member) on a self-only item uses it on the leader at once. A refusal reads "That can only be used on yourself".
- **Save.** Unchanged (the counter is tooling, not saved).
- **Hashes.** Runs move where a script or the tactician aimed a self-only power elsewhere; Content AI usually aims these at itself.
- **Tests.** `crates/cotoroid-core/tests/party_tactics_triage.rs`: `a_self_only_buff_is_cast_on_its_user_only_adr0028`, `a_shield_from_the_pack_goes_on_its_user_only_adr0028` (both fail without decision 4), `a_script_aiming_a_self_only_power_elsewhere_casts_it_on_the_caster_adr0028`, `a_player_order_aiming_a_self_only_power_or_item_elsewhere_is_refused_adr0028`; protocol round trips of both refusals.
- **Alternatives rejected.** *Refuse a script's other aim:* a script that aims a personal power at the player in a scene would lose the cast; turning it keeps the effect where the table says it goes. *Self-only by item category (all 0x1808 enhancements):* that would take stims too, which the data leaves usable on others.
- **Measured (2026-11-22, to check whether a turned cast means something is built wrong).** Every turned cast is now recorded (`PowerStats::self_only_turns`: tick, caster, power, aim, routine, running script) and printed by `module run` as `self-only:` lines. No K1CP script names a self-only power as a constant at a cast site (`ncs args` over the 12,922 winning scripts: the constant spell arguments are fake casts or other powers; the 2,893 `ActionUseTalentOnObject` sites and 7 `ActionCastSpellAtObject` sites choose at run time). Eight segments of the scripted playthrough run from their seams (stale starts, nothing saved): 8 turned casts, all in one segment, all by hostile Force users through the content AI's talent use: Force Shield and Burst of Speed aimed at the party member they fought. Before this amendment those enemies put their shields and speed on the party. So the content relies on the engine putting a personal power on its caster; the turn is kept and does not fail a run. The party tactician never turns one (its tests assert zero).

## Amendment 9 (2026-11-24): armour forbids some powers

- **Status.** Accepted (2026-11-24: armour forbids some powers). **Provisional** in the meaning of the mask bits: no rule is known for them.
- **Finding.** Nothing stopped a power in armour. `spells.2da` `forbiditemmask` was not read. In the K1CP profile 22 rows have `0x003f` (several power lines) and 110 have none; K1CP leaves the column unchanged. A behaviour description says the player's menu marks a power unavailable when a forbidden equipment bit overlaps the worn gear, and that the cast re-checks its equipment every tick.
- **Decision.**
  1. `PowerRow.forbid_mask` is read from `forbiditemmask` (0 when blank).
  2. **Equipment bits** (`World::equipment_bits`, provisional): bit `i` (0 to 5) when the body slot holds base item `BASE_ITEM_ARMOR_CLASS_{4+i}` (the script constants, rows 38 to 43 by default); bit 64 when a lightsaber is held (amendment 7). Robes, clothing and every other body item set no bit; the creature armour slot is not read. With the shipped masks any of the six armours forbids all 22 powers.
  3. **The cast.** A cast whose power's forbidden bits overlap the caster's fails at its start and is cut on any later tick before it takes effect, as amendment 7's saber check is. Item casts, fake casts and `bCheat` skip both checks.
  4. **Reasons.** `CastFailure` and `CastRefusal` gain `MissingEquipment` (the saber; it replaces the `Cancelled(ClearAllActions)` stand-in of amendment 7) and `ForbiddenEquipment` (armour), appended to the `#[non_exhaustive]` enums without a protocol bump, as amendment 8's `SelfOnly` was.
  5. **Player orders.** `CastPower` is refused with either reason, after `SelfOnly` and before the Force-point check. `PowerView.blocked` (left out while `None`) says which, so the frontend greys the power and names the cause. The inventory card lists the member's powers an armour would block (`World::powers_blocked_by_armour`).
  6. **The party tactician** never picks a power its user's gear blocks. Content AI through the talent functions is not filtered (the mask is in the player's menu, not in the queue admission): its cast fails at the start.
- **Save.** Unchanged.
- **Hashes.** Runs move where an armoured creature cast one of the 22 powers, and where a saber throw failed (its reported reason changes).
- **Tests.** `crates/cotoroid-core/tests/powers_armour.rs` (`*_adr0028_am9`), the saber tests of `tests/powers_saber_throw.rs`, the protocol round trips.
- **Alternatives rejected.** *Every armour blocks every power* (a common memory of the game): the content forbids only 22 rows, and the content decides (AGENTS.md rule 7). *Bits by `armortype` or `baseac`:* no source names either; the six base items match the six bits one to one.

## Amendment 10 (2026-11-25): a script's cast lands where it was aimed; `P` has a touch reach

- **Status.** Accepted. Built from behaviour descriptions, **medium confidence, provisional, not verified in the running game**. Supersedes in part amendment 8 (decision 2); decisions 3 and 4 of amendment 8 stand.
- **Finding.** In the item-use UI `spells.2da` `itemtargeting` 1 means the item is used on its user only; 2 has no engine consumer; stims, medpacs and repair kits stay usable on others. Range `P` does **not** redirect a script-supplied target (`ActionCastSpellAtObject`, `ActionUseTalentOnObject`): the cast lands on the aimed creature. Range `P` resolves as `T` (touch, `ranges.2da` row 1) plus (caster personal space less 0.5 m) plus (target personal space less 0.5 m); aimed at the caster the distance is 0 and no approach is queued. Scripted item-talent casts do not check `itemtargeting` either; aimed at another creature they land there, with the spell's own range.
- **Experiment (2026-11-25).** The matching segment of the scripted playthrough run with the redirect off. A hostile Force user casting Force Shield (24) at a party member spent 15 Force points and applied **no effect to anyone**: the content's shared apply helper lets only friends of the caster through for a beneficial power. Burst of Speed (8) aimed at the party member applied to the **caster** anyway (the script itself picks its target). With the redirect on (amendment 8) both landed on the caster. So amendment 8's sentence that those enemies had put their shields and speed on the party was an inference from the aim and is wrong; the content never gave the party those effects, and amendment 8's redirect was not what kept them off. (Amendment 8's text is left as written.)
- **Decision.**
  1. **No script redirect.** `World::queue_cast_with_item` no longer turns a self-only cast onto its caster; the cast lands on what the script aimed at, a place included. A fake cast keeps its aim as before.
  2. **Still recorded.** A script's self-only cast aimed at something other than its caster is counted (`PowerStats::self_only_turned`) and listed (`self_only_turns`) as before, and `module run` still prints the `self-only:` lines, now worded "landed there, not on the caster". The field names are kept because both are saved shapes (`serde` default, left out while empty); only their doc comments changed.
  3. **Kept (amendment 8).** A player order aimed at another member is refused (`CastRefusal::SelfOnly`, `UseRefusal::SelfOnly`), the quick slot's Shift gives to the leader, and the party tactician and Smart AI never offer a self-only power or item to another member. The item rule agrees; the other findings concern scripts only.
  4. **Reach.** `PowerRow.personal_range` (range `P`). A `P` power aimed at another creature uses a reach of `TOUCH_MM` (2.25 m) plus each creature's personal space (`placement_radius_mm`: `perspace`, else the blocking radius) less `PERSONAL_SPACE_ALLOWANCE_MM` (0.5 m), never below 0 (`World::personal_range_mm`); the caster approaches as for any range. Aimed at the caster, a place or an absent creature there is no reach and no approach. Item casts keep their spell's range (unchanged).
- **Save and protocol.** Unchanged. `PowerStats` keeps its fields; `PowerRow` is not saved.
- **Hashes.** Runs move where a script aimed a self-only power at another creature (the cast, its Force-point cost and its effect move with the aim), and where one aimed a `P` power at another creature at a distance (an approach). The long scripted playthrough was **not** re-run.
- **Tests.** `crates/cotoroid-core/tests/party_tactics_triage.rs`: `a_script_aiming_a_self_only_power_elsewhere_lands_on_the_aimed_creature` (replaces `..._casts_it_on_the_caster_adr0028`), `a_personal_power_aimed_at_another_creature_has_touch_range`, `a_script_using_a_self_only_item_talent_on_another_creature_lands_there`; the player refusal and tactician tests are unchanged.
- **Not run.** The long scripted playthrough; an in-game check.

## Amendment 11 (2026-11-25): the equipment bits come from `itemtype`

- **Status.** Accepted. Built from behaviour descriptions, **medium confidence, provisional, not verified in the running game**. Settles the provisional meaning of the bits in amendment 9 decision 2.
- **Finding.** The bits are computed over all 18 equipment slots (0 to 17) from each equipped item's `baseitems.2da` `itemtype`: 31 to 36 set bits 0 to 5 (0x01 to 0x20), 39, 40 and 41 (the lightsabers) set bit 6 (0x40); nothing above 0x40. Only `itemtype` counts; item properties never change a bit. Robes, clothing, droid plating and creature hides set no bit unless their `itemtype` is 31 to 36 or 39 to 41. `GetCreatureTalentBest`, `Random` and `HasTalent` do not filter forbidden powers; the AI's cast fails at the cast action's equipment check, before Force points are debited. Menu flags 4 and 6 as built; the original shows no `dialog.tlk` message on a refusal (we keep our own reason line).
- **K1CP check.** In K1CP `baseitems.2da` `itemtype` 31 to 36 are rows 38 to 43 (Armor Class 4 to 9, `equipableslots` 0x2, the body only) and 41, 39, 40 are rows 8, 9, 10 (lightsaber, double, short). The change therefore gives the same bits as amendment 9 on K1CP; it matters for a mod that adds armour base items, or puts an armour type in another slot.
- **Decision.**
  1. `BaseItemRow.item_type` reads `itemtype`. It is `#[serde(skip)]`: the table is read again from the profile on restore, and the table digest of ADR-0031 amendment 32 stays as it was, so no existing save is refused.
  2. `World::equipment_bits` is the union of `World::base_item_equipment_bits` over every item equipped in slots 0 to 17 (the script constants `BASE_ITEM_ARMOR_CLASS_*` and the body-slot-only rule are gone). Bit 6 is `REQUIRE_LIGHTSABER`; `equipment_refusal_for` reads both the required and the forbidden mask from these bits, so a saber in any slot satisfies a throw. `holds_lightsaber` stays for its other uses (deflection).
  3. `World::powers_blocked_by_armour` (the inventory warning) uses `base_item_equipment_bits`; `armour_forbid_bits` is renamed to it.
  4. This holds as built: the content AI's talents are not filtered and the cast fails at its start (`before_cast`), before the cost, which is paid when the conjuration completes (amendment 3). `armour_put_on_during_the_cast_aborts_it` and `a_forbidden_power_in_armour_fails_and_spends_nothing` already assert nothing is spent.
  5. The refusal text is unchanged.
- **Save and protocol.** Unchanged.
- **Hashes.** None on K1CP (same bits); a profile whose `baseitems.2da` has no `itemtype` column, or whose armour sits at other rows, sets different bits.
- **Tests.** `crates/cotoroid-core/tests/powers_armour.rs` (the synthetic `baseitems.2da` now has an `itemtype` column): `the_bits_come_from_the_itemtype_of_every_slot_not_from_the_row_or_the_body_slot`, `a_lightsaber_bit_comes_from_itemtype_39_to_41`; the amendment 9 tests are kept and pass on the new source.
- **Not run.** The long scripted playthrough; an in-game check.

## Amendment of 2026-11-26: an item whose script serves its user is refused on another member

The content's medpac scripts heal `OBJECT_SELF`, the item's user, but the power's row allows other targets (range not `P`, `itemtargeting` not 1), so amendment 8's `self_only` let a `UseItem` aimed at a companion through: it healed the user and left the companion as it was, a silent misfire the playtest bot fell into (56 of 138 medpacs in one run). Decision: refuse it with a clear reason; the player's Treat Injury is not to heal others with packs (the original has no such use).

- **Rule.** `World::validate_use_item` also refuses `UseRefusal::SelfOnly` when the target is not the actor, the power is friendly with an impact script, and `World::serves_user_only` finds that the script, run on a copy of the world aimed at the target brought down to 1 hit point (the tactician's canonical probe, ADR-0056), neither heals, harms, holds nor boosts the target. A power whose script does act on its target (a synthetic pack, a Force heal) is unaffected. Scripts' own uses of items are not player commands and are not judged here.
- **Protocol.** Unchanged: `SelfOnly` is amendment 8's reason.
- **Test.** `a_pack_that_heals_its_user_is_refused_on_another_member` (`party_tactics_triage.rs`).

## Amendment of 2026-11-28: a fake cast draws no designed look

K1CP's script for healing a wounded character with the Force has the healer fake-cast `FORCE_POWER_LIGHTNING` (row 35) at him as a gesture, then applies `VFX_IMP_HEAL` and the heal itself. Row 35 has no projectile (`proj` 0, no `projmodel`), and a real cast's lightning comes from its impact script, which a fake cast never runs. So the original shows the cast animation and the heal. The effects redesign started a designed look from `CastStarted`'s spell id alone, so it drew Force Lightning at the healed character and took over the heal visual.

- **Protocol (within v42, additive).** `CoreEvent::CastStarted` gains `fake: bool`, true for `ActionCastFakeSpellAtObject` and `ActionCastFakeSpellAtLocation` and left out when false. Events are not saved, so no save migration is needed.
- **Frontend.** `power_fx.gd` makes no designed look for a fake cast and claims none of its visuals (counted as `fake`). The script's own visuals draw as they do without the redesign.
- **Reach.** On K1CP, 55 call sites in 42 scripts fake-cast (49 at an object, 6 at a location), mostly in cutscenes. All of them now show the caster's animation and the script's own visuals, never a designed power look.
- **Tests.** `powers::a_fake_cast_is_shown_and_nothing_else_happens` and `powers::the_caster_and_a_fake_cast_make_no_one_react` check the flag. `fx_redesign_smoke::godot_fx_redesign_runs_and_passes` checks that a fake cast makes no look and that its target's script visual is drawn; this check failed with the skip disabled.

## Amendment of 2026-12-11 (KotOR II forms, provisional): optional saved sheet fields

KotOR II's Force forms and bonus Force points (`specs/powers.md` section 15) add two optional fields to the saved creature sheet, `bonus_force_points` (omitted while 0) and `current_form` (omitted while `None`), each `serde(default, skip_serializing_if)`. A world that never sets them saves the bytes it saved before, so the protocol stays at v43 and no migration step is needed. The maximum Force points derived from the sheet gain the pool; `PowerRow` gains `form_mask`. Provisional.

## Amendment of 2026-12-14 (provisional): a worn item's power on its wearer takes effect after conjuration

- **Why.** Enemies lost their energy shields. The stock AI raises a shield once, in its first decision, and marks it used. Its perception script schedules a decision for each enemy seen, and the next one clears the queue. An item's cast took effect only at `conjtime + casttime` (90 ticks), so that clear usually came first. Amendment 5 had moved Force powers to the tick after conjuration and left items alone.
- **Rule.** Both games. The power of an item the caster wears, used on the caster itself, takes effect `conjtime` plus one tick after the cast starts (11 ticks for the shields). The charge is spent then. A clear before that still loses the use and spends nothing; a later one cuts the action (`CastCut`) and the effect stands. The action keeps its length (the round floor) and its animation.
- **Unchanged.** Carried items (medpacs, stims, grenades), a worn item aimed at another creature (droid weapons), free items.
- **Evidence.** PROVISIONAL. In original KotOR I saves both guardian droids of an early ruin had spent one charge of their shield. Cotoroid's second guardian never did; now both do. No rule is known for an item's effect time.
- **Not settled.** Where the next decision comes within a tick or two, the shield is still lost: four of the six droids met on the first deck of the last area.
- **Save and protocol.** Unchanged. A use in progress in a save keeps the tick it was given.
- **Hashes.** Runs where a creature raises a worn shield change. The long scripted playthrough was **not** re-run.
- **Tests.** `item_talents`: `a_worn_items_power_on_its_wearer_is_in_effect_before_a_later_clear`, `a_clear_before_conjuration_completes_still_loses_a_worn_items_power_itemcast001`, `a_worn_items_power_keeps_its_wearer_for_the_whole_action`, `a_carried_items_power_on_its_user_keeps_the_old_time`.

## Amendment of 2026-12-15: the clock and the cost of an item that is not thrown

Replaces the amendment of 2026-12-14 for the items below. Both games, medium confidence, provisional in the description itself.

- **Clock, by base item** (`use_actions/timing.rs`), effect / end of the action: droid shield at once / `casttime` + 1 ms; forearm band 600 / 1,000 ms; medical item, adrenaline, combat shot, repair kit and recovery kit 750 / 1,500 ms; droid utility device 300 / 1,500 ms. A droid device is no longer treated as a thrown grenade (no release, no flight); it still needs a clear line. Any other base item keeps its old times.
- **Round.** The use starts a round of 3 s if none runs, so the next attack or power is no earlier than before. Inside a running round it does not wait, and its effect is measured against that round's clock. The action still holds its user for its own whole length (our reading). `OnEndCombatRound` comes at the round's end, not the action's, so the AI does not act more often. A clear keeps the later of the two deadlines. A round cut from a shorter Force power is counted as 3 s long, which can bring the effect up to 0.75 s early.
- **Cost**, by the property's row of `iprp_chargecost.2da`: 5 to 1 charges a use; "0 charges" and "unlimited" cost nothing; counted and timed rows keep the item and switch the property off. A property without a use left is no talent and cannot be used, checked again at the effect.
- **Deviation from a behaviour description.** It keeps an item whose charges ran out. Original saves do not: in original saves items at their last charge are common, and one with none never occurs. The last charge still takes the unit.
- **Open.** Two decisions in the same tick: the shield is still lost. Switching a timed property on again: never, here. What a stack does when its shared charges run out.
- **Save and protocol.** `ItemProp.spent`, optional and left out while `false`; read from `Useable` in an original save. No protocol bump, no migration step.
- **Hashes.** Runs where anyone uses an item as an action change. The long scripted playthrough was **not** re-run.
- **Tests.** `item_talents::*_itemcast001*`, `use_actions::timing::tests`.

## Second amendment of 2026-12-15: a clear does not cancel an item use that has begun

Both games, medium confidence; the forearm band's case was observed live in the original. Versions 0.1.0 and 0.2.0 said a clear before the effect loses the use.

- **Rule** (`script::clear_keeps`). A clear (a script's `ClearAllActions`, `CancelCombat`, a surrender) removes an item use only while it waits in the queue. One that has begun stays at the front: it takes effect at its time, is paid for, and holds its user to its end. What is queued after the clear waits behind it. There is no `CastFailed` or `CastCut`.
- **Scope.** Every item that is not thrown. It names no family, so base items outside the families follow it too; for those the hold is our own 3 s. Thrown items and Force powers keep their own rules. Death, an area change and a script's `MoveIntent` end a use as before.
- **Ours.** A steer waiting for the end of the use is still dropped by the clear.
- **Open.** A clear in the tick the use is queued still removes it.
- **Save and protocol.** Unchanged.
- **Hashes.** Runs where a queue is cleared during an item use change. The long scripted playthrough was **not** re-run.
- **Tests.** `item_talents`: `a_forearm_band_takes_600_ms`, `a_clear_before_an_item_use_begins_loses_it`, `what_follows_a_clear_waits_for_the_begun_item_use`, `a_clear_still_stops_a_throw`.

## Third amendment of 2026-12-15: stacks, the last charge, timed items, chained uses

Both games. High confidence, except where noted. Closes the deviation above and most of the open points of the two amendments above.

- **Stack** (withdrawn, see the fifth amendment). A stack has one count of charges for all its units. A charge row takes its charges from that count, and the last one takes the whole stack. Three shields that share 5 charges give 5 uses (7 before). The single-use row takes a unit and never a charge.
- **Merge.** Units share a stack only when charges and properties are the same too; a merge writes no charges. It holds for pickups, script-created items and items sold to a store, also where the store has that item without end.
- **Timed rows.** The property works again 1 to 5 minutes after its use (rows 14 to 18). `ItemProp.ready_at` is the tick. The original checks in an update of the item whose rhythm and reach are not known; here it holds at once and for any item. A property read switched off without a time is on at once (the time is left open). A counted use does not come back.
- **Chained uses.** An item's effect is measured from its own start, also inside a running round. This replaces the round's clock of the first amendment. An earlier description still says the opposite for a use after a clear in mid-round; the later rule is general and of high confidence, so it is followed.
- **Same update.** Every delayed command due runs before any creature acts, so a second decision in the same update removes the shield of the first. Cotoroid did that already: the droid in a late-game area that raises none is right.
- **Not built.** A droid device acts 50 ms before the end of the user's "fire animation" when its model has one. The clip is not named, so 300 ms stays.
- **Kept.** An item whose charges do not cover a use, but are not gone, stays; no item of either game can get there. A stack left with no charges by an older Cotoroid save still gives a unit a use.
- **Save and protocol.** `ready_at` is optional and left out while `None`. No protocol bump, no migration step.
- **Hashes.** Runs where items are used, or partly used items change hands, change. The long scripted playthrough was **not** re-run.
- **Tests.** `item_talents::*_itemcast002*`, `items::a_partly_used_item_stays_apart_from_a_full_stack`, `stores::a_partly_used_item_is_sold_as_its_own_entry`, `use_actions::timing::tests`.

## Fourth amendment of 2026-12-15: droid powers are for droids

Both games, medium confidence.

- **Rule.** The player's `CastPower` at another creature is refused when the power's `exclusion` (`spells.2da`) names the target's kind: bit 1 the living (`CastRefusal::DroidsOnly`), bit 2 droids (`CastRefusal::NotOnDroids`). Checked after the gear and the target's hostility, before the Force points.
- **Why a refusal.** The original leaves such a power out of the target's menu. Our bar is not built per target, so it says why instead.
- **Scripts.** A script's cast is not held to it, as before. The party tactician is not either: it judges a power by a trial run.
- **Items** are not covered: the description speaks of the menu of powers.
- **Contract.** Two values appended to a `#[non_exhaustive]` enum, as in amendment 9: no protocol bump. No saved state.
- **Test.** `use_actions::a_power_is_cast_only_on_the_kind_of_creature_it_is_for`.

## Fifth amendment of 2026-12-15: the last charge does not take the whole stack

- **Ruling.** The rule that the last charge takes the whole stack is rejected. The "Stack" point of the third amendment is withdrawn; its other points stand, the single-use row and the merge rule among them.
- **Now, until answered.** As before the third amendment: the last charge takes one unit, and each unit left gives one use without a charge. Three shields used as a stack at 5 charges give 7 uses. Worn one at a time they give 5 each, since equipping splits one off with its own charges.
- **Correction.** The count "gone by the next save 15 times" behind the first amendment came from a faulty item key and is withdrawn. Items at no charges are still never stored, and the last charge removes the item.
- **Save and protocol.** Unchanged.
- **Tests.** `item_talents::the_last_charge_of_a_stack_takes_one_unit`, `use_actions::a_grenade_hurts_its_target_and_a_charged_item_spends_charges_first`.

## Amendment of 2026-12-16: one unit of a stack pays for its use

- **Ruling.** A use never takes an item that has more than its last charge, and three shields of five charges give fifteen uses however they are used. Replaces "Now, until answered" of the fifth amendment of 2026-12-15.
- **Rule** (`World::put_rest_aside`). The first charged use of a stack parts it: the unit used keeps the id and its place (worn or in the pack), and the others go to the pack of its holder as they were. The last charge takes that unit alone. A counted or timed use (its property goes off) is one unit's in the same way. The single-use row still takes one unit.
- **What a worn unit leaves.** Its slot is empty when it is used up; nothing is worn in its place by itself. Whether the original does that is unknown, as is whether a shield can be used from the pack at all.
- **Save and protocol.** No change of shape. In `ItemUsed`, `stack_left` is the units left under that id: 1 after the first charge of a stack. A stack a save holds at no charges, left by the old rule, still gives one use a unit.
- **Tests.** `use_actions::three_units_of_five_charges_give_fifteen_uses`, `item_talents::a_worn_stack_of_three_gives_a_script_fifteen_uses`, `item_talents::a_timed_use_of_a_stack_leaves_the_other_units_ready`.

## Amendment of 2026-12-18: the resistance caster level is the sum of all class levels

- **Decision.** KotOR I (2026-12-17). Replaces the "Resistance" line of amendment 5 ("`spellcaster`-class levels, else twice the power's `inate` level less one").
- **Rule** (`World::force_caster_level`). The level a Force resistance check adds to its d20 is the sum of the raw levels of all the caster's classes, Force-using or not, when it has any. A caster with no class level takes twice the power's innate level less one, with no floor of 10. An item's own level and a level set on the creature come first in the original and are still not modelled.
- **Callers.** All three read the resistance-check quantity and take the change: `ResistForce`, the effectiveness preview (`force_resist_percent`) and the party tactician's caster stamp (`CasterStamp::force_level`). `GetCasterLevel` is a separate script query and is untouched.
- **Evidence.** A behaviour description, medium confidence, KotOR I only. KotOR II was not checked and takes the same rule, provisionally.
- **Save and protocol.** No change. Outcomes change for any caster with a non-Force class against a target with Force resistance; the tactician's cached profile key changes with the stamp.
- **Tests.** `powers::the_resistance_caster_level_is_the_sum_of_all_class_levels_or_twice_the_innate_level_less_one`.

## Amendment of 2026-12-18: a Force shield's per-hit cap and double drain

- **Ruling.** KotOR I, a behaviour description (medium confidence). Unchanged: a new shield replaces the old one; the shield soaks matching damage after the immunity percent and before resistance and reduction. New: a hit gives up to the row's `resistance` column to the shield (a blank or 0 cell is no cap, provisional: the description names no value for it), never more than the pool holds; a damage type in the row's `vulnerflags` drains the pool at twice the absorbed amount; the shield ends when the pool reaches zero or below. `ShieldTable` reads both columns at module load (content, never saved); the effect's saved fields are unchanged. No protocol or save-schema change.
- **Replaces.** The "not used" note on `resistance` and `vulnerflags` in `specs/effects.md` (row 23) and the open line in `specs/powers.md` section 12. Only KotOR I was checked; KotOR II reads the same columns the same way, provisional.

## Amendment of 2026-12-18: an instant cast restarts a started round (KotOR I)

- **Ruling.** KotOR I, a behaviour description (medium confidence). An instant-flag cast (`bInstantSpell`) reaching execution while the caster's round is started re-initiates the round: the creature's round clock (`CombatState::next_round_at`) is reset to the instant cast's 1,500 ms (`INSTANT_COOLDOWN_TICKS`) from the cast, so the next attack or power no longer waits for the old round's end. The cast itself is unchanged (delivered at once, paid nothing, no range check). `GameTraits::instant_cast_restarts_round`: KotOR I true; KotOR II false and keeps the earlier rule (an instant cast leaves the clock alone), as the description calls the exception first-game only. Where no round is started nothing changes.
- **Replaces.** The silence of amendment 5 on the round clock for instant casts and of ADR-0022 amendment 35 ("an instant or fake one begins no round").
- **Tests.** `powers::an_instant_cast_resets_a_running_round_clock_to_1500_ms`.

## Amendment 12 (2026-12-19): KotOR II's save difficulty of powers, and which classes are Jedi classes

- **Status:** Accepted, KotOR II only. No protocol or save-schema change.
- **Save difficulty** (`World::power_save_dc`). The tiers of Force Focus add 2, 3 and 4 (`GameTraits::force_focus_dc`; KotOR I 1, 2 and 4). The three Force Scream powers add 5 (`force_scream_dc`). Where no creature casts, `GetSpellSaveDC` answers 14 (`save_dc_without_creature`; KotOR I keeps 10). The party tactician reads the same number for the power it weighs. Force Focus is also in the feats' descriptions; the rest is a behaviour description, medium confidence.
- **Jedi classes.** The six prestige classes count as Jedi classes beside the three base ones (`force_user_classes`) when the game asks whether a creature owns its special abilities and the powers of its worn items. A creature with Jedi classes alone owns neither. A behaviour description, medium confidence.
- **Left out.** The difficulty of an item that casts without a creature: the core has no such cast.
- **Tests.** `mechanics_67a::kotor_two_power_save_dc_adds_its_own_force_focus_and_the_screams_five`, `::a_source_that_is_no_creature_answers_the_games_default_save_dc`, `item_talents::kotor_two_counts_the_prestige_classes_as_jedi`.

## Amendment 13 (2026-12-20): the reach of a personal power on another, and the feat that restores Force points

- **Status:** Accepted. No protocol or save-schema change.
- **Evidence.** A behaviour description (medium confidence).
- **Reach (both games).** A `P` power aimed at another creature takes 0.1 m, not 0.5 m, off each creature's personal space (`RANGE_RADIUS_ALLOWANCE_MM`), as every other range does. The caster can stand up to 0.8 m further away.
- **Regenerate Force Points (KotOR II).** The feat adds 0.25 to the recovery multiplier of `regeneration.2da`, in and out of combat, before the room's rating scales it.
- **Left out.** That an effect or item which restores Force points also raises this multiplier: whether it still gives its own points as well is not said.
- **Tests.** `survival::the_regenerate_force_points_feat_adds_a_quarter_to_the_recovery`.

## Amendment 14 (2026-12-20): an effect that restores vitality gives its own points

- **Status:** Accepted, KotOR II. No code change: this confirms the existing rule.
- **Evidence.** Play of KotOR II, recorded by an outside researcher: an effect restoring 1 vitality point every 6 s gave that point every 6 s in combat, where the base rate is nothing, and out of combat added it to the base rate (about 2.6 points every 6 s instead of 1.6). It neither doubles the rate nor waits for the end of the fight.
- **Decision.** Kept: a regeneration effect pays its own amount every interval, in and out of combat, on top of natural recovery. Force-point effects keep the same rule; play has not tested them yet.
