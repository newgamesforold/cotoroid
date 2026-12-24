<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Skills

Implementation: `crates/cotoroid-core/src/use_actions/skill.rs`, `script/skill_routines.rs`, `cotoroid-protocol` (protocol v28: `CoreCommand::UseSkill`, `RejectReason::CannotUseSkill`, `CoreEvent::SkillUsed`). Decision: ADR-0042. Builds on ADR-0030 (player actions, locks), ADR-0026 (derived skill values), ADR-0037 (stores).
Provisional choices are marked provisional; a behaviour description received 2026-11-05 settles several of them (section 4 below says where each landed).

## 1. What the content says (counts and column names only)

- `skills.2da` (k1-patched): 8 rows, columns `label name description icon untrained keyability armorcheckpenalty allclassescanuse category maxcr`. No difficulty-class, heal or price column.
- Registry constants `SKILL_COMPUTER_USE`..`SKILL_TREAT_INJURY` are rows 0 to 7; `BASE_ITEM_MEDICAL_EQUIPMENT` (55), `BASE_ITEM_DROID_REPAIR_EQUIPMENT` (56), `BASE_ITEM_SECURITY_SPIKES` (59), `BASE_ITEM_PROGRAMMING_SPIKES` (60).
- Call sites over the winning scripts: `ActionUseSkill` 2 (2 scripts), `GetSkillRank` 200 (170 scripts; constant skill ids: 2 x1, 5 x6, 6 x1, 7 x7; 185 sites pass a non-constant), `GetHasSkill` 1, `TalentSkill` 0.
- `ActionUseSkill(nSkill, oTarget, nSubSkill, oItemUsed)` was unbound; it is bound now.

Consequence: Persuade, Awareness checks in dialogue and store bonuses are decided by content scripts that call `GetSkillRank` (already derived from ranks, ability and effects). Nothing to build for them beyond a correct rank.

## 2. The command and the action

`UseSkill { actor, skill, target, item: Option<ItemId>, queue }` queues `Action::Skill`: a walk to `SKILL_RANGE_MM`, then one attempt. Same validation order as the other player actions, then `SkillRefusal`: `NotASkill`, `Passive`, `Deferred`, `Untrained`, `WrongTarget`, `NeedsItem`, `WrongItem`, `NothingToDo`.

## 3. Skills

| Skill | Does | Provisional values |
|---|---|---|
| Computer Use | target a useable placeable; one Programming Spikes unit is spent; d20 + skill vs DC; success queues the placeable's `Used` hook | DC = target `OpenLockDC` if any, else 0 (the behaviour description gives only a cost rule, section 4) |
| Repair | target a droid below max hit points; one Droid Repair Equipment unit spent; heals | heal = 15 + S + I at tier 1; tiers 2 and 3 are `25 + 2S + I` and `35 + 3S + I` (the kit's power row, ADR-0042 amendment 2) |
| Treat Injury | target a non-droid creature below max; one Medical Equipment unit spent; heals | heal = 10k + kS + W for kit tier k (the kit's power row, ADR-0042 amendment 2) |
| Security | the existing lock path (`Security` act) | fixed 20 outside combat, d20 in combat |
| Awareness, Persuade | passive: refused `Passive`; their effect is the rank scripts read | none |
| Stealth | the actor toggles its stealth mode (target: itself); **ranks above 0 and** a stealth field generator needed (2026-11-06), or in KotOR II a Force Camouflage power or the Personal Cloaking Shield feat in place of both (ADR-0024 amendment 24), and the upper Force Camouflage tiers add 4 and 8 to the skill at all times (amendment 25); refused `Untrained`, `WrongTarget`, `StealthBlocked` (combat, conversation) | `specs/perception.md` section 9 (v0.2 confirms Solo Mode survives a leader switch and adds the 6 s deduction countdown, section 9.5) |
| Demolitions | traps (`specs/traps.md`): disarm a found trap, or lay a mine when an item is named | fixed 20 outside combat, d20 in combat, +2 to lay a mine from 5 trained ranks; the rest per `specs/traps.md`; Disable and Recover wait 4.5 s in reach before the check, one kit back (`specs/traps.md` section 8) |

The spike/part cost of one unit and the computer DC stay provisional. No perception hook scales with Awareness in the core; recorded, not built.

## 4. Behaviour description of 2026-11-05

The behaviour description ranks above the reference engines. Its rules, and what the core does with each:

| Rule | Confidence | Says | In the core |
|---|---|---|---|
| Persuade | medium | A percentage roll on each easy, medium or hard persuade condition; ratio r = effective Persuade / (hit dice + 5); success percentages by band of r (40/0/0 up to 0.25; 50/25/0; 75/50/25; 100/100/75; all succeed above 1.0); cutoffs inclusive; the draw comes first. | **Content scripts, not engine code.** The persuade condition scripts call `GetSkillRank`, `d100` and `GetHitDice`. The percentages were not checked against the scripts. Nothing built. |
| Treat Injury | medium | Medpac tiers k = 1, 2, 3 request 10k + kS + W (S effective Treat Injury, W Wisdom modifier). | `UseSkill` heals `10k + kS + W` for the kit it spends, `k` from the position of its cast-spell power among rows 64, 65, 66 (any other power: tier 1); the item itself heals through its content script, unchanged (ADR-0042 amendment 2). |
| Repair | medium | Repair kit tiers request 15 + S + I, 25 + 2S + I, 35 + 3S + I (I Intelligence modifier). | `UseSkill` heals `5 + 10k + kS + I` by the position of the kit's cast-spell power among rows 84, 127, 128 (any other power: tier 1); the kit through its content script, unchanged (ADR-0042 amendment 2). |
| Computer and repair cost | low | An operation's cost can fall by one unit per four total skill points; base prices and floors are open. | **Content script** (a computer script reads rank / 4). Not verified here; the core still spends one unit per `UseSkill` attempt. |
| Stealth XP | medium | An eligible award consumes the pending amount and clears its gate. | `AwardStealthXP` empties the pool and clears the enabled flag after a paying award. Low confidence, provisional: the decrement is taken only when an observer that newly saw a party creature attacks one within 6 s. |
| Other | unknown | Durations, retry and exceptional-roll policy, awareness cadence, full prices and XP, full discount policy. | Open. Retries stay free; the bad-failure rule of traps stays provisional (2026-11-06, since fixed it for disarm and recover: ADR-0030 amendment 8; placement keeps the old rule). |
| Security | medium | effective Security + any qualifying item bonus + a fixed 20 outside combat or a 1 to 20 draw in combat, against the lock threshold. | Fixed 20 outside combat, no die opened or drawn; one d20 in combat. Item bonus: a worn item's skill bonus or decreased-skill property is a skill increase or decrease effect while worn, part of the Security value the check reads, with no special case; the behaviour description names no other item used in the attempt. Test `a_worn_security_bonus_item_counts_in_the_lock_check`. |
| Demolitions | medium | Fixed 20 outside combat, 1 to 20 in combat; mine placement adds 2 at 5 or more trained ranks and tests the placement threshold. | As written; the 2 counts **ranks**, not the derived value, and applies to laying only. |
| Mine detection | medium | effective Awareness + a 1 to 10 draw + any applicable ten-point context bonus against the detection threshold. | `d10 + Awareness + 10` out of combat, `d10 + Awareness` in combat (search mode or out of combat; ADR-0030 amendment 11). `specs/traps.md`. |
| Store price | medium | value x (store percentage + per-visit adjustment) / 100, truncated; Persuade is absent. | Already so (`specs/stores.md` section 3); the one-credit floor stays as a deliberate difference. |

**In combat** is `World::in_combat(actor)`, the answer of `GetIsInCombat`: the actor took part in a round that ended less than 480 ticks ago (`IN_COMBAT_TICKS`), or one is in progress, and is alive. The behaviour description does not define combat; this is the core's existing notion.

**What `S`, `W` and `I` are.** `S` is the derived skill value (`values.skills[row]`: ranks, the key ability's modifier, effect bonuses); `W` and `I` are the actor's derived Wisdom and Intelligence modifiers (effects included). The healed amount is clamped to the target's missing hit points as before.

**The Godot actions panel** no longer offers Treat Injury or Repair (the behaviour description describes their healing only through kits); Computer Use stays. The core path stays for scripts' `ActionUseSkill`.
