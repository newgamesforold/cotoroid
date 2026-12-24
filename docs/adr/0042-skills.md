<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0042: Skills as player actions

- **Title:** `UseSkill`, the skill action and `ActionUseSkill`
- **Status:** Accepted (2026-10-30).
- **Date:** 2026-10-30
- **Protocol / save / fingerprint:** protocol **v28** (shared with another change that adds its own variants without touching the version). New wire types: `CoreCommand::UseSkill`, `RejectReason::CannotUseSkill(SkillRefusal)`, `CoreEvent::SkillUsed`, `SkillEffect`, `SkillRefusal`. Save: a new `Action::Skill` variant of the action queue (additive; a queue without one saves the old bytes). No new saved world field, so no fingerprint change is needed by this part.
- **Builds on:** ADR-0030 (player actions, locks), ADR-0020 (approach), ADR-0026 (derived skill values), ADR-0037 (stores), ADR-0012 (`ActionUseSkill` as a queued action).

## Context

`specs/skills.md` has the evidence: 8 `skills.2da` rows with no difficulty or effect column, `ActionUseSkill` 2 call sites, `GetSkillRank` 200 call sites in 170 scripts, base items for medical equipment, repair equipment and the two spike kinds. Persuade and Awareness checks and the store bonuses are made by content scripts through `GetSkillRank`; the core only needs a correct rank.

## Decision

1. `CoreCommand::UseSkill { actor, skill, target, item, queue }`: Interaction class, leader only, admissible while paused, queues `Action::Skill` (a walk to range, one attempt).
2. Refusals (`SkillRefusal`): `NotASkill`, `Passive`, `Deferred`, `Untrained`, `WrongTarget`, `NeedsItem`, `WrongItem`, `NothingToDo`. Security is routed to the existing `Security` path and keeps `CannotUnlock`.
3. `CoreEvent::SkillUsed { tick, actor, skill, target, roll, bonus, dc, effect }` with `SkillEffect::{Healed { amount }, ComputerAccessed, Failed}`.
4. `ActionUseSkill(skill, target, subskill, item)` queues the same action on the caller (Security: the lock act). `subskill` is ignored.
5. Skills: Computer Use (spike, d20 check, the terminal's `Used` hook), Repair (droids), Treat Injury (non-droids), both heal. Awareness and Persuade are passive; Demolitions waits for a later change; Stealth toggles the actor's stealth mode (`specs/perception.md` section 9).
6. **Provisional**: heal = 10 + 2 x skill value; one unit of the item per attempt; the computer DC is the target's `OpenLockDC` (0 without lock data); reach 1.5 m; a failed check still spends the spike; Repair only on droids, Treat Injury never on droids. The original's values are open.

## Consequences

Every run that does not use a skill is unchanged except for `protocol_version` in snapshots. The Godot adapter gets `use_skill` and a minimal arm-and-click entry in the actions panel.

## Amendment 1 (2026-11-05): values from a behaviour description

A behaviour description (`specs/skills.md` section 4) answers part of decision 6. No wire type, no protocol version and no save field changes; `SkillUsed.roll` and `bonus` keep their meaning.

- **Heal.** Decision 6's `10 + 2 x skill` is replaced by the lowest kit tier: Treat Injury `10 + S + W`, Repair `15 + S + I`, where `S` is the actor's derived skill value and `W`, `I` its derived Wisdom and Intelligence modifiers. The constants `SKILL_HEAL_BASE` and `SKILL_HEAL_PER_POINT` are gone; `SKILL_TREAT_BASE` (10) and `SKILL_REPAIR_BASE` (15) replace them. The higher tiers (`10k + kS + W`, `25 + 2S + I`, `35 + 3S + I`) are the kit items' business: the content script does the healing, the core does not change medpacs or repair kits.
- **Buttons.** The Godot actions panel no longer offers Treat Injury or Repair, because the original's healing is described only through kits. The core `UseSkill` path stays, so a script's `ActionUseSkill` still works.
- **Computer Use.** Still a d20 check against `OpenLockDC` with one spike per attempt (provisional). The Computer Use cost (it falls by one unit per four skill points) and the Persuade check are already in content scripts, which read the skill rank; their arithmetic was not read and is not claimed to be verified.
- **Security and Demolitions** take a fixed 20 outside combat and a d20 in combat: ADR-0030 amendment 7.
- **Still provisional:** the computer DC, one unit per attempt, the reach, a failed check spending the spike, and everything the evidence leaves open (durations, retry policy).

## Amendment 2 (2026-12-18): `UseSkill` heals at the tier of the kit

A behaviour description (KotOR I, medium for medical kits, high for droid repair kits) names the tier: it is the kit's cast-spell power row. No wire type, protocol version or save field changes.

- **Medical kits.** Rows 64, 65, 66 are tiers 1, 2, 3 (row 67 is the separate poison ability, not a tier): the heal is `10k + kS + W`.
- **Droid repair kits.** Rows 84, 127, 128 are tiers 1, 2, 3: `15 + S + I`, `25 + 2S + I`, `35 + 3S + I`.
- **Core.** `perform_skill` reads the position of the spent kit's activation power among its skill's three rows (`kit_tier`); a kit whose power is none of them, or an attempt with no kit, heals as tier 1. The heal stays capped by the missing hit points. KotOR II was not checked and uses the same rows provisionally.
- **Replaces** amendment 1's "lowest kit tier" heal and its sentence that the higher tiers are the kit items' business, for `UseSkill` only; a kit used through its item still heals through its content script.
