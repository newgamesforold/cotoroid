<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0062: Script visuals carry their cause; designed looks are keyed by visual row

- **Title:** The core tags every script visual and beam with the power and the object behind it. The frontend picks a designed look by the visual's own row and splits shared rows by cause. Casts claim only their own visuals.
- **Status:** Accepted (2026-11-28, with the answers to Q1 to Q4 below). Built: V1 to V6, 2026-11-28 (see the implementation notes at the end).
- **Date:** 2026-11-28
- **Protocol:** Additive within v42. `PresentationChange::VisualEffectOnObject`, `VisualEffectAtLocation` and `Beam` gain optional `spell` and `creator` fields, left out when absent. Presentation events are not saved, so no save migration is needed.
- **Relates to:** ADR-0012 (presentation events), ADR-0026 (effects, kept visuals), ADR-0028 (Force powers, the fake-cast amendment of 2026-11-28). It replaces the earlier effects redesign for script visuals. The audit counts are below; no content is in the repository.

## Context

The redesign keys its designed looks on a **cast**. `power_fx.gd` makes a look from `CastStarted.spell`. While the look is live, it claims every script visual within the family's radius on the cast's creatures, from the start of the cast until 1 s after the look ends. A script visual with no cast reaches a designed look only if a family names its `VFX_*` constant.

The audit of 2026-11-28 (K1CP profile, every winning script, modern tier 3):

- **Who plays visuals.** Scripts call `EffectVisualEffect` at 582 sites over 74 rows: 61 in power impact scripts, 21 in item scripts, 7 in other global scripts, **500 in module scripts** (cutscenes, plot scenes, traps) and 14 with a non-constant row. `EffectBeam` has 226 sites; 145 of them are the dark lightning beams (`VFX_BEAM_LIGHTNING_DARK_S` and `_L`) in module scripts.
- **What they draw.** 99 model lines over 95 rows with a model:
  - 1 designed (Force Jump);
  - 6 hex shields;
  - 16 Godot explosions (the grenades);
  - 46 generic class rebuilds (burst, aura);
  - 23 content models as they are;
  - 7 models missing from the converted cache.

  41 rows have no model, and some of those are only a body shell (`progfx`).
- **What goes wrong.**
  1. Most visuals have no cast, so a design keyed on casts cannot reach them. Cutscene lightning (59 + 16 shell sites, 145 beam sites), holds (16), Drain (9) and Heal (9) all draw the old way.
  2. The frontend guesses a visual's cause from time and distance, and the guess takes over visuals the cast did not cause. Fake Force Lightning took over a content script's heal.
  3. The core knows the cause at the moment it shows the visual, but does not say it. That is the running impact script's power (`running_spell`), an item's power row, or nothing, plus the applying object.
  4. Looks are named by `nwscript.nss` constants. Many visual rows have no constant (for example `VFX_IMP_FEAR` and later rows), so no family can claim them.
  5. The fake-cast change (ADR-0028, amendment of 2026-11-28) stopped fake casts from claiming. The 11 cutscenes that fake-cast Force Lightning and add their own lightning beams therefore lost the designed lightning beam they used to borrow. This ADR gives it back by the beam's row.

## Decision

1. **Cause on visual events (core and protocol).** `VisualEffectOnObject`, `VisualEffectAtLocation` and `Beam` gain two fields:
   - `spell: Option<i32>`: the `spells.2da` row of the running impact script (`World::running_spell`), which covers Force powers and item powers alike. It is `None` in any other script.
   - `creator: Option<EntityId>`: the `OBJECT_SELF` of the script that applied the effect.

   Kept visuals take the same values from their effect, which already records both. No row number appears in engine code.
2. **Looks by visual row (frontend).** A family declares the visual rows it owns by their `visualeffects.2da` **label**, which the adapter exposes as `visual_effect_label(row)`. It stops relying on the `nwscript.nss` name. Each family that owns a row gets a **target-only** look for it (no caster gather), used whenever the visual is not part of a live cast of the family's own power. The registry key order is label, then constant name; an unknown row keeps today's path.
3. **Shared rows split by cause.** A family may restrict a row to causes, matched by the cause's power name or by none:
   - `VFX_IMP_CURE`: designed for `FORCE_POWER_CURE`. Content for `ITEM_ABILITY_*` (medpacs), since a medpac must never show a Force look.
   - `VFX_IMP_DROID_KILL`: the droid family only for `FORCE_POWER_DROID_*`. A scripted droid death (47 sites) keeps its explosion.
   - The flame rows (one power, two item scripts): designed only for the power (Q2).
4. **Casts claim by cause.** A live cast claims a visual or beam only if the visual's `spell` is the cast's power and its `creator` is the caster. The time-and-distance claim goes. An area power's victims are still claimed, because their visuals come from the same impact script and carry the same cause.
5. **Fake casts stay unclaimed** (ADR-0028, amendment of 2026-11-28). With decision 2 they need no rule of their own. A content script's `VFX_IMP_HEAL` gets the Heal family's target-only look by its row, and cutscene lightning beams get the lightning family's beam by their row.

## Plan

Each phase ships with its tests and passes the merge gate on its own.

| Phase | Work | Tests | Size |
|---|---|---|---|
| **V1** Cause in the core | Protocol fields (additive, v42); `presentation.rs` `visual_effect_on`/`_at`/`beam_on` take the cause; `apply_effect_to_object`, `apply_effect_at_location` and the kept path in `effects/mod.rs` pass `running_spell` and the applying object | core: a power's impact visual carries its spell and caster; an item's carries its item power; a module script's carries none; a kept visual matches its `EffectApplied` | small |
| **V2** Registry by label | `visual_effect_label` on the adapter; `fx_registry.visual_look_of` by label first; families' `visual_looks()` move to labels; write an audit probe and commit `ncs args --sites` | the audit lists the designed rows; registry smoke | small |
| **V3** Claims by cause | `power_fx.gd` claims by `spell` + `creator`; remove the proximity window | fx_redesign smoke: a cast does not claim another cause's visual on its target; an area victim is still claimed | small |
| **V4** Target-only looks | One per family that owns rows, in order of call sites: lightning, holds, barrier, telekinesis, light_heal, dark_drain, dark_choke, droid, dark_mind, light_valor, light_suppress, light_resist, light_speed, dark_affliction | per family smoke; effects board entries "visual only" for each, for review | **large**: about 15 looks |
| **V5** Shared rows | Cause filters for 1005, 1008 and the flame rows | smoke: medpac Cure keeps content; Force Cure designed | small |
| **V6** Gaps | The 7 models missing from the cache (Death Field, Drain, three Resist rows, Knight Speed, one more): check the converter against the original; the 14 non-constant sites (check at run time that they get a cause) | converter test or note | small, may grow |

Order: V1, V2 and V3 first (the architecture). Then V4 family by family, with review on the effects board after each batch. V5 and V6 fit in alongside.

## Decisions (2026-11-28)

- **Q1.** Every power row gets its family's target-only look, in cutscenes too. **Yes.**
- **Q2.** The flame rows (`VFX_IMP_FLAME`, `VFX_DUR_FLAME_BUMP_OUT`; one power and two item scripts) get a designed look **only when the power is the cause**.
- **Q3.** Rows no family covers (sparks 31 sites, polymorph 32, cloak removal 7, medal, masks, carbonite, gravity generator, space laser) **keep today's class rebuild and content models**. New designs may be briefed later.
- **Q4.** `VFX_IMP_DROID_KILL` from scripts with no power (47 droid deaths) **keeps its explosion**.

## Not decided here

Feat flashes stay set aside. Grenades keep their explosion families.

## Implementation notes: V1 to V3 (2026-11-28)

- **V1.** `presentation.rs` has `VisualCause { spell, creator }` and `World::visual_cause(creator)`. `spell` is `running_spell()`, which is set for Force powers and for item powers, since both run their impact script through the same effect step. All four emission paths pass the cause: the shown visual and beam of `ApplyEffectToObject`, the kept visual, shield visual and beam of `effects/mod.rs`, and `ApplyEffectAtLocation`. A spell event addressed to a creature (its `OnSpellCastAt` hook) is not a cause: only an impact script is.
- **V2.** `CombatFx::visual_effect_label` reads the `label` column of `visualeffects.2da`. `Stepper::visual_effect_name` returns the `nwscript.nss` constant, or else that label. The families keep their names unchanged. On K1CP, 22 more rows with a model now have a name (for example `VFX_IMP_FEAR` and `VFX_DUR_STUN`). The three spider-shield rows now match the hex-shield name prefix, but no script plays them, and force shields reach the hex shield through their kept effect as before. Audit tooling: `ncs args --sites <FILE>` (per-call-site TSV, test `a_site_line_names_its_script_and_value`), and `visual_fx.gd` `draw_path_of`, which an audit probe reads over a cache built from a real install. The probe is not in the repository.
- **V3.** `power_fx.gd` `claims_visual(effect, entity, at, spell, creator)` and `claims_beam(effect, src, dst, spell, creator)` claim only by the cause, through `_cast_of_cause`, the newest live cast of that power by that caster. `_rec_claims`, `_holds` and `PLACE_CLAIM_M` are gone. An area victim is a creature the cast's own impact visual lands on, not one within the family's radius. `visual_fx.gd` passes each event's cause.
- **Tests.**
  - Core: `powers::a_powers_visuals_carry_the_power_and_its_caster_adr0062` (shown, kept, beam and at-location visuals) and `powers::a_visual_from_another_script_has_no_power_adr0062` (module script, creature command, fake cast). Protocol round trip with the new fields.
  - Adapter: `combat_fx::tests::a_visual_rows_label_names_it_when_it_is_a_vfx_name_adr0062`.
  - Smokes, updated to the new rule: `fx_redesign_smoke` (own visuals claimed anywhere; no power, another power or another caster not claimed; a wave victim by cause), `fx_dark_smoke`, `fx_lightning_family_smoke`, `fx_barrier_smoke`.
  - Real content: `effects_board_casts_real` casts five K1CP powers through their impact scripts and still finds each power's visuals replaced.
  - All 31 effects smokes pass.

## Implementation notes: V4 and V5 (2026-11-28)

- **Mechanism.**
  - A family declares `row_looks()`: a `VFX_*` name mapped to `{look, power, causes?}`. The registry exposes it as `row_look_of`.
  - `power_fx.gd` `_row_look` turns a script visual or beam with no live cast of its cause behind it into a cast record `row:N` in `_casts`, so holds, `EffectRemoved`, pulses and grace work as for a cast:
    - a visual on a creature or at a place is made with `cast.target_only`, then released and victimised at once;
    - a beam is made with `cast.from_beam` as an ordinary cast from its source to its target;
    - a kept visual or beam holds until its effect's `EffectRemoved`, a timed one for its ticks.
  - `claims_visual` and `claims_beam` answer true for the event that made one.
  - Rows are matched by the `nwscript.nss` constant **or** the `visualeffects.2da` label (`row_info`, adapter `visual_effect_label`). On K1CP the two differ for the droid rows (`VFX_PRO_DROID_*` constants, `VFX_IMP_DROID_*` labels).
  - The adapter's `spell_of_constant` gives the power's row, for its side and phases.
- **Rows.** 38 names over 14 families:
  - lightning: shells `VFX_PRO_LIGHTNING_L`/`_S`, and beams `VFX_BEAM_LIGHTNING_DARK_L`/`_S`, `VFX_BEAM_SHOCK`, `VFX_BEAM_FORCE_STORM_ARC`;
  - holds (`VFX_DUR_HOLD`), barrier (aura, shield, armour);
  - telekinesis: push, wave on a victim and at a place, whirlwind;
  - light_heal (Heal; Cure only for `FORCE_POWER_CURE`), light_valor, light_suppress, light_resist, light_speed;
  - dark_choke; dark_drain, with its two beams; dark_mind; dark_affliction;
  - droid (Disable; Kill only for `FORCE_POWER_DROID_DESTROY`).
- **Coverage.** Of K1CP's 808 script visual and beam call sites, 288 now draw a designed look whatever their cause, and 47 only when their power is the cause. 473 keep their current drawing: grenades (already explosions), screen shake, sparks, polymorph, plot rows, and the rows Q3 keeps.
- **V5.**
  - Cure and Droid Kill are limited by cause, as decided in Q2 and Q4.
  - The flame rows keep their content look for every cause, because no family draws a flame power. Q2's "designed only for the power" has no designed look to give yet.
- **Tests.**
  - New row smokes: `fx_rows_smoke::godot_fx_rows_lightning_and_holds_run_and_pass`, `..._telekinesis_and_barrier_...`, `..._light_...`, `..._dark_and_droid_...`. They check:
    - each row on a creature with no cause makes its look, target only, with nothing at a hand, and it ends;
    - kept rows hold until `EffectRemoved`;
    - beam rows draw from the source and end after their ticks;
    - cause-limited rows keep their content for other causes;
    - a row with a live cast of its cause makes no extra look;
    - tier 0 does nothing;
    - a row whose constant differs from its label is matched by the label.
  - Adapter: `fx_names::tests::a_power_constant_names_its_row_and_nothing_else_does_adr0062`.
  - Real content: the effects board probe on K1CP (`effects_board_casts_real`) now plays eight visual entries with the real names and requires the expected look: Heal, Lightning, Hold, Drain, Droid Disable and Fear designed; Cure and Droid Kill with no power unchanged. It also counts a missing model apart from a silent blank (`vfx_missing`, ADR-0062 V6).
- **Effects board.** The "Force and feats" entries describe the designed target-only looks. Rows added: whirlwind (two), Master Valor, lightning and shock shells, hold, drain, death field, affliction, aura, three resists, two speeds, and the scripted droid death.
- **Not done.** V6 (the 7 models missing from the cache). The look of each target-only row in the game, which is reviewed on the board and in play. Beams are not on the board as script rows (its beam group shows beam styles).

## Implementation notes: V6 (2026-11-28)

- **Missing models.** All seven model lines the audit found missing are named by `visualeffects.2da`, but neither the vanilla install nor the K1CP install ships them, so no layer of the resource stack holds them. This is not a converter or cache fault. The rows:
  - Death Field (`v_deathfld_imp`) and Drain (`v_drain_imp`);
  - the three Resists (`v_reselem_imp`, `v_resforce_imp`, `v_respois_imp`);
  - Knight Speed (`v_speedkn_dur`);
  - the blind light (`v_blind_dur`).
- **Unshipped models told apart.**
  - `CombatFx::from_manager` resolves every model the table names (all `*_node` columns and the beam models) and keeps the set no layer holds. The adapter exposes it as `visual_model_unshipped`.
  - `visual_fx.gd` `_report_missing` counts such a model as `unshipped`, with a warning that the game does not ship it. Only a model that exists in the game and is missing from the cache stays `unusable` ("not in the asset cache").
  - The effects board probe counts both apart from silent blanks. The row audit now labels them `unshipped`: 7 on K1CP, and 0 `missing`.
- **What they draw.** At modern tiers, the six rows scripts play (all except the blind light, which no script plays) draw their designed row looks (V4). At tier 0 they draw no model, as the original presumably does.
- **Computed rows.** The 14 call sites whose row is computed at run time are in 6 scripts:
  - **The shared Force-power impact script:** the effects board probe with `--probe-all` cast all 44 K1CP powers through their real impact scripts. All 44 drew their designed look. 37 had their script visuals replaced; the other 7 play no visual at all (Stun, Affect Mind, Dominate, Affliction, Plague, both saber throws).
  - **The others:** the grenade and rancor impact scripts (grenade, flame, stun and scorch rows: explosion families or kept as they are); two polymorph cutscene scripts (polymorph and screen-shake rows: kept as they are, Q3); a developer test script (a shield row and the ion beam).
- **Tests.**
  - `combat_fx::tests::a_model_the_table_names_but_no_layer_ships_is_unshipped_adr0062`.
  - `visual_fx_phases_smoke`: an unshipped model counts `unshipped`, a cache gap `unusable`, and neither draws.
  - The K1CP effects board probe (`effects_board_casts_real`).
- **Programme status.** V1 to V6 are built. Looks in the game remain to be reviewed.
