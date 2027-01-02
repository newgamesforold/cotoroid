<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0022: Combat: the attack action, rounds, rolls, damage and death (protocol v8)

- **Title:** The `Attack` command and its committed combat rounds; one seeded dice stream in a fixed draw order; round timing from the attack animation's MDL; hit points, plot, minimum-one-hit-point and death across queues, conversations and locks; the combat hooks and routines; the rules handle; `World::apply` (tactical pause); protocol v8
- **Status:** Accepted (2026-10-23; some rules are provisional). Two parts are stand-ins until the hostility and weapon parts merge (decision 12). Amended 2026-10-23 by ADR-0026: effects, the derived view, feats, skills, saving throws and experience. Amended 2026-10-23 by ADR-0028: a steer or a `Replace` command waits for a started cast as for a round in progress. Amended 2026-10-23 by ADR-0030 (protocol v11): an attack can have a locked door or placeable as its target when its source is `Bash` (the object's hit points and hardness take the hit, `AttackEndReason::NoLongerBashable`). Amended 2026-10-28 by Amendment 8: a ranged round also needs a clear line. Amended 2026-10-30 by Amendment 12: iterative attacks, the off hand, the six attack modes and initiative (provisional; protocol v28 additions).
- **Date:** 2026-10-23
- **Amends (the amendment text is written here and pointed to from those ADRs' status lines):**
  - ADR-0019 decision 5 (the core reaches `cotoroid-rules`; the two copies of rules arithmetic become calls);
  - ADR-0013 decisions 6 and 8 (`World::apply` and `NotWhilePaused` are built; `Attack` and its row of the paused-command table);
  - ADR-0014 decision 3 (a dead actor is refused, after the leader check);
  - ADR-0015 decision 3 (the first committed action kind; `SteerSuppressed`);
  - ADR-0016 decisions 5 and 7 (`Attack` is the default action of a hostile in `Affordances`, `hostile` is filled; the combat log contract is built);
  - ADR-0020 decisions 1, 3 and 9 (`Interact` refuses a hostile and a dead creature; a `Replace` keeps a committed round; the `unavailable` of an attack entry is the `Attack` command's);
  - ADR-0012 sections 5 and 10 (a new action kind; the combat state in the save contract);
  - ADR-0010 (protocol v8, **shared with ADR-0023**, module transitions: both add to v8; neither claims the bump alone).
- **Amendments:** 21 (see the sections below; amendment 21, 2026-11-07, rebuilt 2026-11-08: the sources of power talents, items among them); 1 (2026-10-23: the talent and combat-AI routines); 2 (2026-10-23: weapon-wield and modeltype-aware attack animations); 3 (2026-10-26: how far shouts carry, who hears them, the last hostile actor); 4 (2026-10-26: attack variants, drawn on their own stream).
- **Builds on:** ADR-0006 (integers; the one float operation is the MDL time to ticks rounding of ADR-0012 amendment 1), ADR-0017 (the seed is already in the replay header), ADR-0018 (the conversation context), ADR-0019 (the sheet holds current hit points).
- **Spec:** `specs/combat.md` (the rules, the reference survey, the draw order).

## Context

Phase 3 (PLAN §7) needs the player to fight. A started attack finishes and deals its damage before the leader moves, and movement must not clear it: a started attack is committed. ADR-0015 decision 3 left the commitment of attack kinds to this ADR and decided the result shape (`Accepted`, then `SteerSuppressed { until }`). ADR-0013 decided `World::apply` and the paused-command table "built with combat". ADR-0016 decision 7 fixed the combat log principle: every roll, modifier, defence and damage as numbers. ADR-0019 decision 5 kept two copies of rules arithmetic in the core until it could reach the rules tables.

The three reference engines (pinned commits of `docs/UPSTREAM.md`) agree on a 3-second round and disagree on almost everything else (`specs/combat.md` section 1): reone resolves the attack at the round's start and applies it at half the round, with a confirmation roll and `max(1, dice)` damage; KotOR.js applies it at the attack animation's `Hit` event, with 1d4 unarmed damage and no confirmation; xoreos hits automatically at the round's end with `1 + STR` unarmed damage. K1CP call sites: `ApplyEffectToObject` 1,997, `ActionAttack` 1,034, `GetLastHostileTarget` 664, `GetAttackTarget` 498, `GetLastForcePowerUsed` 443, `GetAttemptedAttackTarget` 274, `GetLastHostileActor` 247, `GetLastAttackResult`, `GetLastAttackAction` and `GetLastCombatFeatUsed` 222 each, `GetIsInCombat` 66, `GetLastAttacker` 10, `GetLastDamager` 5; `GetCurrentHitPoints` (2,645) and `GetIsDead` (2,342) exist since ADR-0019.

## Decision

1. **The rules handle.** `cotoroid-core` depends on `cotoroid-rules` directly (the rules crate depends only on `cotoroid-formats` and `cotoroid-resources`, which the core already uses, so no new crate enters the core's graph and the architecture check stays green). The world holds the profile's rules tables as a handle, `World::rules() -> Option<&RulesTables>` (`Arc`, shared by clones), loaded at module load with `RulesTables::load_report` through the same resource stack; a missing or malformed table is left empty and counted (`LoadReport::rules_tables_loaded`, `rules_tables_failed`). The two copies of ADR-0019 decision 5 become calls: `AbilityScores::constitution_modifier` calls `cotoroid_rules::ability_modifier`, and the player's hit points call the new `cotoroid_rules::hit_points_from_dice` (the arithmetic `RulesTables::hit_points` now delegates to). The conformance test that decision named is `the_player_sheet_agrees_with_the_rules_tables` (`crates/cotoroid-core/tests/combat.rs`, plus `hit_points_from_dice_is_the_rule_of_the_tables` in `cotoroid-rules`).

2. **The round model**.
   - A round is **180 ticks** (3 s; the three references agree).
   - **One attack per round**: unarmed or the weapon's. Off-hand attacks, flurry and rapid shot and every feat or power that adds attacks are deferred (no feats or talents are built; counted nowhere because nothing can ask for them).
   - **No initiative.** Rounds start in the action phase, which steps every queue in handle order (ADR-0012 section 3), so among attackers the lower handle rolls first within a tick. reone's duel merge (one round object for two creatures) is not modelled: each attacker has its own rounds.
   - **Timing against the MDL.** A round occupies steps `s .. s + 179` of its action. Step `s`: the attacker stops, faces the target at once, the attack is resolved, the attack animation starts (`AnimationStarted`, the first of `g8a1`, `g0a1` the model has, with its MDL length) and `AttackResolved` is emitted. Step `s + h`: the damage lands, where `h` is the time of the attack animation's `hit` event in the attacker's MDL chain (KotOR.js `getDamageDelay`), rounded to ticks as animation lengths are, else **90 ticks** (half a round; reone). Step `s + 179`: `CombatRoundEnded`; the attacker's `OnEndCombatRound` is queued; then the action ends or the next round starts at `s + 180`. A round's cadence never depends on the frontend's animation player. The player's model is now loaded with the creatures' for its animation lengths (it was not).

3. **The attack action kind.** `Action::Attack(AttackAction)` on the actor's queue (serde, saved with the queue). Without a round in progress it ends `TargetGone`, `TargetDead`, `ActorDead`, `Cancelled(Steer | Replaced)` when an end was deferred to it, and for a player's attack `Cancelled(Conversation)` while a conversation is in progress and `NotHostile` when the target is no longer hostile; within weapon reach it **starts a round**; otherwise it **approaches with the `Interact` approach** (ADR-0020 section 4, now one function, `World::approach_step`, shared by both actions; `SteerStopReason::Attack`), or ends `Unreachable`. It runs **round after round until the target dies** (xoreos `startCombat`/`executeAttack`; reone and KotOR.js end the action after one round and let content re-issue it). A script's `ActionAttack` queues the same action without the hostility condition.
   - **Committed.** `Action::is_committed()` is true for an attack **while one of its rounds is in progress**; its approach is not committed. By the one rule of ADR-0015 decision 3 (`steer_cancels`), a non-`Stop` steer cancels every action that is not a started committed one; the committed round is kept, the steer gets `Accepted` and then `SteerSuppressed { until }` (the round's last tick), and at that tick the attack ends `Cancelled(Steer)` and the steer starts. A later steer replaces the waiting one; a `Stop` withdraws it and the attack goes on. A `Replace` `Attack` or `Interact` keeps the committed round the same way and its new action, queued behind, starts after the round (KotOR.js `newAttackTarget`). A script's `ClearAllActions`, a `MoveIntent` (a tool command) and the actor's death end a round at once.

4. **Resolution** (`crate::combat::resolve`).
   - **Attack bonus** = the base attack bonus of the class list (rules handle) + the Strength modifier in melee or the Dexterity modifier at range (reone `getAttackBonus`). **Defence** = 10 + the Dexterity modifier + the class defence bonus of each class at its level (`acbonus.2da`; KotOR.js `getAC`, without armour until items exist; reone omits the class term). Both are lists of `Modifier { source, value }` in the event.
   - A natural 1 misses, a natural 20 hits, otherwise the attack hits when `d20 + bonus >= defence` (reone; KotOR.js needs `>`).
   - A hit **threatens** when the natural roll is in the weapon's threat range (`critthreat` n: `21 - n ..= 20`); the threat is **confirmed** when a second d20 plus the bonus reaches the defence (reone; KotOR.js confirms nothing). A confirmed critical **multiplies** the damage by `crithitmult` (both references multiply).
   - **Damage** = the weapon's dice + the Strength modifier in melee (xoreos), at least 1 (reone), times the multiplier. The damage type is the weapon's (`DAMAGE_TYPE_*` bits).
   - **Dice**: one seeded stream per world, stream 2 of the ChaCha8 generator seeded with the world's seed (movement draws use stream 0, the scripts' `Random` stream 1), through `cotoroid_rules::SeededDice` (new `from_seed_stream`). **Fixed draw order** per attack: the attack d20; for a threatening hit the confirmation d20; for a hit the damage dice in order. Rounds resolve in handle order within the action phase, so a replay draws the same faces (`the_same_seed_gives_the_same_rolls`, proptest). The stream's word position is what a save stores to resume it.

5. **The weapon input.** `World::weapon_profile(creature) -> WeaponProfile` (damage dice, type, threat, multiplier, ranged, reach). Until ADR-0025's `equipped_weapon` is merged it returns the **unarmed default** for every creature: 1d4 bludgeoning, a threat on a natural 20, x2, melee, reach 2 m (KotOR.js dice and reach). `WeaponProfile::from_base_item(&BaseItemRow, source)` builds an equipped weapon's or a creature weapon's profile from its `baseitems.2da` row (`numdice`/`dietoroll`, `damageflags`, `critthreat`, `crithitmult`, `rangedweapon`, `maxattackrange`; ranged default 15 m), so the merge is the one `match` in `weapon_profile`. Tests install synthetic profiles (`set_test_weapon`, `#[doc(hidden)]`).

6. **Hit points and death** (`crate::combat::damage`).
   - Damage lowers `CreatureSheet::hit_points` (base state, ADR-0019 decision 6). **Plot**: no hit points are lost (`prevented: Plot`). **Min1HP**: hit points stop at 1 (`prevented: MinOneHp`; reone, xoreos, KotOR.js). Otherwise they never go below 0 (reone). Damage to a sheet without hit-point data, to a dead creature or to an object without a sheet is ignored and counted.
   - At 0 hit points the creature **dies**: its queue is cleared (interactions `Cancelled(Death)`, attacks `ActorDead`), its steer ends (`SteerStopped { Death }`) and its path stops; `Died { killer, cause }` is emitted, the die animation starts, `OnDeath` is queued due now and the killer is recorded. The corpse stays an entity (not destroyed): `GetIsDead` is true, attacks on it end `TargetDead` (at the end of a round in progress), `Interact` and `Attack` refuse it (`Unavailable::Dead`, `AttackRefusal::Dead`).
   - A death does **not** end the conversation in progress, even of a dead owner (content starts conversations from `OnDeath`; counted, `deaths_in_conversation`), and does not touch locks (ADR-0014 decision 5 releases a lock only by its own rule). Every player command whose actor is dead is refused `ActorDead` after the leader check (ADR-0014 decision 3, step 3b; a `Steer` with `Stop` is not refused).
   - `EffectDeath` sets the hit points to 0 and kills, unless a plot or min-one-hit-point flag prevents it (counted).

7. **Events** (protocol v8, ADR-0016 decision 7): `AttackResolved` (roll, bonus and its modifiers, defence and its modifiers, hit, threat, confirmation roll, critical, damage with its dice, modifiers, multiplier, total and type, the weapon source, the hit tick and the round's end), `Damaged` (source, cause, amount, type, applied, prevented, hit points left), `Died` (killer, cause), `CombatRoundEnded`, `AttackEnded` (rounds, reason) and `SteerSuppressed { until }`. **Hooks**, creature fields mapped to new `ScriptHook`s: `ScriptAttacked` → `Attacked` (`OnPhysicalAttacked`, queued on the target at each round's start; KotOR.js `onAttacked`), `ScriptDamaged` → `Damaged` (queued when the creature survives damage; the killing blow fires `OnDeath` only, KotOR.js `onDamaged`), `ScriptDeath` → `Death`, `ScriptEndRound` → `EndRound` (on the attacker at each round's end; reone `runEndRoundScript`). All are due now and run in the same tick's script phase.

8. **The command.** `CoreCommand::Attack { actor, target, queue: Replace | Append }`, class `Interaction`. Checks, first failure wins: the ADR-0014 actor checks with the leader required (`UnknownEntity`, `NotInParty`, `NotLeader`, `ActorDead`, `NotCommandable`, `WrongContext`, `InputLocked`); `NotMovable`; `UnsupportedCommand` without action queues (scripts off); `UnknownTarget`; `CannotAttack(SelfTarget | NotACreature | Dead | NotHostile)`. **Result:** `Accepted { action: Some(id) }`. A rejected `Attack` changes nothing (`every_attack_refusal_changes_nothing`). **Paused table** (ADR-0013 decision 6): `Append` admissible, `Replace` not. `Affordances` (ADR-0016 decision 5): a living hostile creature's default action is `DefaultAction::Attack`, `in_range` uses the actor's weapon reach and `unavailable` is `validate_attack`'s error; `hostile` is `Some` for every creature. `Interact` on a hostile is refused `CannotInteract(Hostile)`: one command per act.

9. **`World::apply` (tactical pause).** `apply(&[Command]) -> (Vec<CoreEvent>, WorldSnapshot)` runs phase 1 at the current tick without advancing it; a command outside `CoreCommand::admissible_while_paused` gets `Rejected(NotWhilePaused)`, atomically, in its place in the submission order. The equivalence property of ADR-0013 decision 6 is pinned by `paused_apply_then_step_equals_one_step`.

10. **Routines** (`crates/cotoroid-core/src/script/combat_routines.rs`, chained by `all_tables()`): `ActionAttack` (`bPassive` stored and counted), `GetAttackTarget`, `GetAttemptedAttackTarget`, `GetIsInCombat` (from a round's start until 8 s after its end, reone `kDeactivateDelay`), `GetLastAttacker`, `GetLastDamager`, `GetLastHostileActor`, `GetLastHostileTarget`, `GetLastAttackResult` (`ATTACK_RESULT_*` by name), `GetLastAttackAction` (`ACTION_ATTACKOBJECT` after an attack, else -1, KotOR.js), `GetLastCombatFeatUsed` and `GetLastForcePowerUsed` (-1: no feat or power can be used yet), `GetTotalDamageDealt`, `GetDamageDealtByType`, `GetLastKiller`, and `ApplyEffectToObject` for `EffectDamage` (from `OBJECT_SELF`, instant) and `EffectDeath` only; every other effect is counted. Static coverage rises from 69.31% to **70.98%** of K1CP call sites (vanilla 68.86% to 70.59%).

11. **Saved state.** The attack actions are in the queues; `World::combatants()` lists per creature the last attacker, damager, hostile actor and target, killer, last result, last damage by type and the in-combat window (serde); the dice are `(seed, word position)`; the weapon profiles tests install are not state. The save schema ADR carries them.

12. **Stand-ins until the parallel parts merge.**
    - **Hostility (ADR-0024).** `crate::combat::hostility(world, a, b) -> Hostility` is a minimal stand-in behind the agreed signature: party members and the `STANDARD_FACTION_FRIENDLY_*` factions are on the player's side, `STANDARD_FACTION_HOSTILE_*` on the hostile side, everything else neutral; symmetric. At the merge it is replaced by ADR-0024's directed `faction::hostility` (how `a` regards `b`); the combat code reads it in the same three places (`attack_refusal`, `attack_default`, `before_round`) and `Affordances`.
    - **The weapon (ADR-0025)**: decision 5.

13. **Not in scope.** Effects beyond damage and death, Force powers, feats and talents; AI (content scripts, once perception exists); bashing doors and placeables; ranged projectiles as objects; party members other than the leader commanding attacks; dual wielding; the target's damage, dodge and parry animations (presentation, from `Damaged`); auto-pause conditions; snapshot vitals.

## Consequences

- Every protocol-v7 hash changes (v8, the newly implemented `ApplyEffectToObject` kills a creature by content script in a scripted opening fight run, and the player's model now has its animation lengths). The local duel on both profiles kills a hostile in five rounds with stable hashes equal in the CLI and the headless Godot frontend.
- The first committed action kind exists: steering during a round is visibly deferred, not silently dropped.
- Tactical pause is buildable in a frontend: `apply` admits appended `Interact` and `Attack`.
- Content AI that answers `OnPhysicalAttacked`/`OnDamaged`/`OnEndCombatRound` with `ActionAttack` fights back (synthetic test); in the first module the hostile's hooks run but do not attack yet (their scripts depend on perception and `GetNearestCreature`, ADR-0024).
- Nine behaviours are provisional, each a named constant or one branch pinned by a test.

## Alternatives considered

- **One round per action** (reone, KotOR.js). Not chosen for the player's click: a hostile clicked once should be fought until it falls; content that re-issues `ActionAttack` each round works either way.
- **Resolution at the round's end** (xoreos). Rejected: the damage would land 3 s after the swing began, against the animation's own `hit` event.
- **Rolling at the hit tick.** Rejected: the frontend needs the result at the round's start to choose the target's reaction; the dice order is the same either way.
- **Committing the whole action, approach included.** Rejected: queued and approaching attacks are cancelled by movement.
- **A rules handle as a trait object** instead of the direct dependency. Rejected: no second implementation exists; the direct dependency adds no crate to the core's graph.
- **Ending the conversation when its owner dies.** Rejected for now: content often starts a conversation from `OnDeath`; counted until evidence says otherwise.

## Amendment 1 (2026-10-23): the talent and combat-AI routines

- **Status:** Accepted (2026-10-23; some rules are provisional). Amended 2026-10-23 by ADR-0026: effects, the derived view, feats, skills, saving throws and experience. Amended 2026-10-23 by ADR-0028: a Force power talent is cast (decision 16), known powers are read from the sheet, and a talent search skips a power the creature cannot pay for. Amended 2026-10-26 by amendment 3: decision 18 gets its evidence, `GetLastHostileActor` is never a dead creature, and a conversation start drops the shouts on their way to its parties.
- **Amends:** decision 10 (the routine list), decision 13 (feats and talents are no longer wholly out of scope: the talent API exists; their effects stay out), decision 2 ("no feats or talents are built": a feat used as an attack mode is recorded and counted).
- **Does not change:** the protocol (no v9 addition), the round model, the dice, the draw order, the paused table.
- **Spec:** `specs/combat.md` section 11.

### Context

The original's AI is content: a creature's hooks (`OnPerception`, `OnPhysicalAttacked`, `OnDamaged`, `OnEndCombatRound`, `OnDialog`) hand off to one generic script, which picks the target, the talent and the action. Hostiles attack the player from those scripts, but the generic script called 32 routines the core did not have, so its choices were defaults: in a 9,000-tick scripted opening fight run on K1CP content 4,555 of 41,225 calls were fallbacks. The measured ranking before this amendment, from that run (identical on vanilla), was `GetName` 914, `GetNPCAIStyle` 864, `GetCreatureHasTalent` 572, `GetHasFeat` 351, `SpeakString` 255, `GetCreatureTalentBest` 231, `GetFirstEffect` 144, `GetIsDebilitated` 144, `GetPartyAIStyle` 144, `GetUserActionsPending` 144, `GetCategoryFromTalent` 140, `GetHasSpell` 138, `GetAttemptedSpellTarget` 129, `SetListenPattern` 126, `GetCurrentAction` 111, `GetSoloMode` 50, `GetCreatureTalentRandom` 47, `SetListening` 21 (and fourteen routines called once to nine times by the module's cutscene scripts). The same scripts call these routines on every end-of-round and attacked event, so a missing answer is a different fight.

### Decisions

14. **Talent values and what a creature knows.**
    - A talent is the record the world-free constructors already make (`TalentSpell`, `TalentFeat`, `TalentSkill`; `cotoroid-ncs` `StructRecord`, `args[0]` the row). `GetIsTalentValid`, `GetTypeFromTalent` and `GetIdFromTalent` are unchanged. The invalid talent is the empty handle.
    - What a creature knows is read at module load from its UTC (`crate::ai::KnownTalents`): `FeatList` (`Feat`) and, in each `ClassList` entry, `KnownList0`..`KnownList9` (`Spell`); an instance list replaces the template's, as `ClassList` does for the sheet. It is content, not state, and is not saved. A started save's creatures get the lists of their saved structs through the same path; the player's own feats and powers come with ADR-0026's feat list (it replaces the source behind `World::knows_feat`, the one function `GetCreatureHasTalent` asks).
    - What a talent *is* comes from the profile's tables through the rules handle: the `category` (a hex mask), `maxcr` (challenge rating) and, for feats, `targetself` columns of `feat.2da`, and `category` and `maxcr` of `spells.2da` (`crate::ai::talent_meta`). A blank or unreadable cell is 0. No feat, power or category is named in code.

15. **Searching**. *The category match, the order and the best rule below are replaced by amendment 21.*
    - `GetCreatureTalentBest(nCategory, nCRMax, oCreature, nInclusion, nExcludeType, nExcludeId)` and `GetCreatureTalentRandom(nCategory, oCreature, nInclusion)` consider the creature's Force powers first, then its feats, each in ascending row order.
    - **The category is a mask**. The content asks with single categories and with unions (`0x1104`, `0x1408`, `0x1101`, and masks like `0xFF2F` that are complements of flag nibbles). A talent is named when its own category is non-zero and lies inside the request: `category & !request == 0`. A request of 0 names nothing, and a talent without a category (a passive feat) is never named.
    - **Best** is the talent with the highest `maxcr` not above `nCRMax` ("closest to nCRMax without going over"); among equals the first in the order above. `nExcludeType` and `nExcludeId`: when the type is 0 or more, that talent is skipped, or every talent of that type when the id is `TALENT_EXCLUDE_ALL_OF_TYPE`. An `nInclusion` other than 0 is ignored and counted.
    - **Random** draws uniformly among the named talents from the scripts' random stream (the one `Random` uses), one draw per call that finds any.
    - A creature that knows nothing, an invalid creature and a world without feat tables find the invalid talent.

16. **Using a talent**. `ActionUseTalentOnObject(t, oTarget)` and `ActionUseFeat(nFeat, oTarget)`:
    - a **feat with a category and no `targetself`** (an attack mode, such as the melee and ranged feats of `0x1104` and `0x1111`) is an attack: the caller queues `ActionAttack` on the target (decision 3), and the feat is recorded as its last combat feat (`GetLastCombatFeatUsed`, which returned -1 until now). The mode's own bonuses and penalties are not applied, because there are no effects yet; each use is counted by feat (`feat_modes_unmodelled`);
    - a **self mode** (`targetself`), a **Force power** and a **skill** are counted and refused: nothing is queued. Force powers wait for the powers part;
    - an invalid talent, or a feat mode with no valid target, is counted and does nothing;
    - `ActionUseTalentAtLocation` counts and refuses every talent (no feat is aimed at a place).

    `GetAttemptedSpellTarget` is `OBJECT_INVALID`: no power is ever attempted.

17. **Styles and state.**
    - `GetNPCAIStyle`/`SetNPCAIStyle` store one number per creature, `NPC_AISTYLE_DEFAULT_ATTACK` (0) until set; `GetPartyAIStyle`/`SetPartyAIStyle` one number for the world, `PARTY_AISTYLE_AGGRESSIVE` (0) until set. The core never reads them: the content's scripts do.
    - `GetUserActionsPending()` is true when `OBJECT_SELF` is the party leader and has actions on its queue (the queue does not mark who queued an action, and the leader's queue is the player's). Superseded by amendment 31: a member's player orders count too.
    - `GetIsDebilitated(o)` is false until effects exist; ADR-0026's stun, paralysis and sleep make it true.
    - `GetCurrentAction(o)` is the `ACTION_*` value of the front action: `ACTION_ATTACKOBJECT` for an attack, `ACTION_MOVETOPOINT` for a move or a jump, `ACTION_WAIT` for a wait, an animation or a paused conversation, `ACTION_DIALOGOBJECT` for a conversation start, `ACTION_OPENDOOR`, `ACTION_CLOSEDOOR` or `ACTION_USEOBJECT` for an interaction (a default interaction by its target's kind); `ACTION_QUEUEEMPTY` for an empty queue; `ACTION_INVALID` for an invalid object and for the kinds with no value (an item action, a queued command).
    - `CancelCombat(o)` clears the creature's queue (an attack ends `Cancelled(ClearAllActions)`, decision 3) and takes it out of combat (`GetIsInCombat` false at once).
    - `GetName(o)` is a creature's `FirstName` and `LastName` joined by a space, each from the talk table when one is attached, else the first embedded substring; empty for anything else. The content prints it and compares it; frontends own the displayed name.

18. **Shouts**. The generic script announces events with `SpeakString("GEN_...", TALKVOLUME_SILENT_TALK)`, and creatures' spawn scripts register what they listen for with `SetListening` and `SetListenPattern(o, pattern, number)`.
    - A listener is an entity with `SetListening` true. Patterns are kept in the order set; setting a pattern again changes its number. `GetIsListening` reads the flag. `TestStringAgainstPattern` uses the same matcher: `**` stands for any run of characters (possibly none), everything else is compared as it is, case-sensitively.
    - `SpeakString(text, volume)` from a creature reaches every living listener other than the speaker that is in reach for the volume and has a pattern matching the text; the first matching pattern gives the number. Reach: `TALKVOLUME_WHISPER` 3 m, `TALKVOLUME_TALK` and `TALKVOLUME_SILENT_TALK` 20 m, both shouts the whole area. Nothing is displayed.
    - The listener's conversation hook (`ScriptDialogue`, the one `ActionStartConversation` fires) is queued **one tick later**, with `GetLastSpeaker` the speaker and `GetListenPatternNumber` the pattern's number (`EventData::listen_pattern`; every other run of the hook reads -1, as before). One tick and not the same one, so that two creatures answering each other cannot loop within a tick.
    - Speeches nobody heard are counted.

19. **State and counters.** The mutable AI state (`AiSnapshot`: NPC and party styles, last combat feats, listeners) is data with serde, for the save schema ADR to carry; known talents and names are content. `AiStats` (not hashed) counts searches by category, finds, uses by outcome, refused powers by spell row, shouts by text and by pattern number, current-action answers and the rest; `module run` prints it with `--combat-trace` (two `ai:` lines).

20. **Left to the parallel parts.** `GetHasFeat` (351 calls in the run), `GetFirstEffect` (146) and `GetEffectType` are feats and effects (ADR-0026); `GetSoloMode` (50) and `SetPartyLeader` are the party system. The generic script runs them as fallbacks (type defaults: no feat, no effect, not solo) until those parts merge. With ADR-0026's feat list, `World::knows_feat` should read it and `GetHasFeat` should call the same function, so the two answers cannot differ.

### Consequences

- In the scripted opening fight run the calls that are fallbacks fall from 4,555 of 41,225 to 575 of 45,448; the generic script's own fallbacks are the three named in decision 20 (547 calls), and the rest belong to the module's cutscene scripts. Static coverage of the K1CP call sites rises from 78.74% to 93.42% (vanilla 78.46% to 93.40%).
- Every hash of a run in which a creature shouts or searches for a talent changes (the duel's too); the protocol is not changed.
- Hostiles fight as the content says when they know attack-mode feats. In the creatures of the opening modules none of the searches found one (the hostiles know weapon-proficiency feats only), so every attack there stays a plain `ActionAttack`; the talent paths are pinned by synthetic tests and will matter in later modules.
- One Force-power use in the duel (two hostile Force users fighting each other by script) is refused; that creature loses a round. Decision 16 accepts it until the powers part.
- Five routines are implemented without a call site in the content (`ActionUseFeat`, `ActionUseTalentAtLocation`, `GetIsListening`, `TestStringAgainstPattern`, `SetPartyAIStyle`): each is the other half of a pair the content uses.

### Alternatives considered

- **Category equality instead of a mask.** Rejected: the content asks with unions of categories that no talent carries, and equality would find nothing for them.
- **Treating a refused Force power as a plain attack.** Rejected for now: the decision is that powers are counted and refused; a fallback would hide how often the powers part is needed (the counters say).
- **Delivering a shout in the speaking tick.** Rejected: ping-pong between two listeners in one tick.
- **Answering `GetHasFeat` here.** Rejected: ADR-0026 owns the feat list; the function behind it is shared (decision 20).

## Amendment 2 (2026-10-23): weapon-wield and modeltype-aware attack animations

Amends decision 2 ("Timing against the MDL"): instead of only checking `["g8a1", "g0a1"]`, `World::attack_timing` determines the attacker's combat wield code (`0..=9` from `appearance.2da` `modeltype` `S`/`L` and equipped main/off-hand items' `baseitems.2da` `weaponwield`) and checks the model's animations in priority order:
- Wield `0` (creature): ranged `["b0a1", "g0a1", "m0a1", "g8a1"]`, melee `["m0a1", "g0a1", "g8a1"]`
- Wield `5 | 6 | 7 | 9` (blasters): `[b<w>a1, g<w>a1, "b5a1", "g8a1", "g0a1"]`
- Wield `1 | 2 | 3 | 4` (melee weapons): `[m<w>a1, g<w>a1, c<w>a1, "g8a1", "g0a1"]`
- Wield `8` (unarmed): `["g8a1", "m8a1", "g0a1"]`
using the first clip present in the attacker's `ModelAnimations` for both the `AnimationStarted` length and the `hit` event damage offset.

## Amendment 3 (2026-10-26): how far shouts carry, who hears them, and the last hostile actor

- **Status:** Accepted.
- **Amends:** decision 18 (shouts: reach and who hears), and the reading of `GetLastHostileActor` in decision 9.
- **Does not change:** the protocol, the save schema and the content fingerprints (the combat record is saved as it was; only a read is filtered), the one-tick delivery, the reach table of decision 18.

### Context

In a scripted run and in 3 of 9 bot seeds, a friendly creature (a scene participant) is pulled away from its post by the companion's combat shout and the scene's conversation waits for it for ever. The trace shows the cause is not the reach: the shout is `TALKVOLUME_SILENT_SHOUT` (the whole area, as in decision 18), the content's shout-heard branch answers a friend's call with `ClearAllActions` and `ActionMoveToObject(GetLastHostileActor(speaker))`, and the speaker's last hostile actor was a creature that had been dead for 5,000 ticks.

### Decisions

1. **`GetLastHostileActor` is never a dead or destroyed creature**. `nwscript.nss` (routine 556) states that the value is never a dead or destroyed creature. The read filters the stored actor: a dead or gone creature gives `OBJECT_INVALID`. The record (`Combatant::last_hostile_actor`) is kept as it was, so the saved state and the fingerprints do not change, and the answer is valid again when somebody else hits the victim. `GetLastAttacker` and `GetLastDamager` are unchanged (their doc comments make no such promise). The doc comment's other points (a plot character never has the value set; an area-of-effect object returns its creator) are **not** built: the first is ambiguous between "never set on a plot victim" and "never returns a plot actor", and no run reads it.
2. **The reach of a spoken string is decision 18's table, now with its evidence**: `TALKVOLUME_SILENT_TALK` 20 m and `TALKVOLUME_SILENT_SHOUT` the whole area are KotOR.js's (`ModuleObject.speakString`: ranges 20 and 1000 m); the content calls `SpeakString` with `TALK` (3 sites), `SILENT_TALK` (22) and `SILENT_SHOUT` (4) only. `WHISPER` 3 m, `TALK` 20 m and `SHOUT` the whole area have no source, and the content never speaks at `WHISPER` or `SHOUT` and speaks at `TALK` only a debug line and a variable string; they stay as a provisional choice. KotOR.js delivers nothing at the audible volumes (it only shows the text); Cotoroid delivers them as before.
3. **A creature in a conversation is not deaf and does not keep its queue by an engine rule**. Neither the references, nor `nwscript.nss`, nor the content shows an engine guard: the content guards its own reactions where it wants (`GetIsInConversation` has 87 call sites in 63 scripts, almost all user-defined-event handlers, and the generic script tests it once, before its own attack search; `GetIsConversationActive` has 30 sites). The one rule with a source is KotOR.js's: when a conversation starts, the strings heard so far are cleared for its two parties (`ActionDialogObject`). The core does the same: at the start of a conversation, shout hooks (hooks with a listen pattern) already queued for the owner or the listener are dropped. A shout spoken while a party is in the conversation in progress (owner, listener or current speaker) is delivered and counted.
4. **Counters** (`AiStats`, not hashed, not saved, printed by `module run --combat-trace` on the second `ai:` line): strings spoken by volume, shouts heard while in a conversation, shouts dropped at a conversation start.

### Consequences

- Every hash of a run in which a creature's `GetLastHostileActor` was read after the actor's death changes. The 3 bot seeds that stalled (`LockedControlTimeout`) now complete the run to the second module; the module changes of the scripted runs keep their ticks.
- A friend 60 m away is still called to a live hostile by a shout of the whole area. That is the content's rule and KotOR.js's reach; if the original limits it, the limit is a source we do not have.
- `specs/scheduler.md` and ADR-0012 appendix A6 still say `GetListenPatternNumber` is -1 and shouts are not modelled: superseded by amendment 1 (decision 18).

### Alternatives considered

- **Making the whole shout deaf to creatures that are in a conversation, or that are a conversation's "participants".** Rejected: those creatures are not parties of the conversation, the pull happens 20,000 ticks before it starts, and nothing supports the rule.
- **Limiting `SILENT_SHOUT` to the party or to the shouter's faction.** Rejected: KotOR.js has no such limit and the content's own `GetIsFriend` test already makes the choice; a limit with no source would hide a content path.
- **Keeping the creature's queue (refusing `ClearAllActions` from a shout hook while it is in a conversation).** Rejected: no evidence, and a rule keyed to one scene.
- **Clearing the stored actor at death.** Rejected: it changes saved state; the read filter gives the same answers.


## Amendment 4 (2026-10-26): attack variants, drawn on their own stream

- **Status:** Accepted (2026-10-26).
- **Amends:** decision 2 and amendment 2 (the attack animation was always the first variant, `a1`), decision 4 (the dice are one seeded stream; a second stream is added beside it), the saved combat state (ADR-0031 amendment 7).
- **Does not change:** the protocol (`PROTOCOL_VERSION` stays 20), the combat dice and their draw order, the round length, the `hit` event as the impact tick.

### Decisions

1. **The family is the one amendment 2 picked; the variant is a choice among its clips.** For an ordinary attack the family is the first stem of amendment 2's list (`m<w>a`, `g<w>a`, ...) whose `a1` the attacker's model has (so the family does not change). The variants are the `a1`..`a5` of that family the model has (`ATTACK_VARIANTS` = 5; a model may lack some in the middle). One variant is chosen at random among them, **never the one the attacker played last** (a behaviour description requires excluding the prior variant and gives no distribution, so it is uniform). With one clip, or when the previous one is the only clip, nothing is drawn.
2. **Paired exchanges choose the same way.** The usable `c<w>a1..5` clips of ADR-0036 section 5 (the model has the clip, the reaction is authored and fits the recovery) replace the `round mod n` rotation by the same choice, excluding the variant played last. Ordinary and paired attacks share one saved "last variant" per attacker (the variant number, 1 to 5).
3. **A separate stream.** The choice draws from `VariantStream`, stream 3 of the world's ChaCha8 generator (movement 0, scripts 1, combat dice 2). A draw on it never moves a combat roll: `the_variant_choice_never_moves_a_combat_roll` runs one seed against a model with one clip and one with five and compares every roll, damage and the dice count. It is the draw of one die of the pool size (rejection sampling through `SeededDice`), one per ordinary or paired round that has a choice.
4. **The clip decides the timing, as before.** The attack's length and its `hit` offset come from the chosen clip (`ordinary_attacks_pick_a_variant_the_model_has_and_never_the_last_one` checks a different hit offset per variant). The round is still 180 ticks.
5. **Saved.** The stream is saved as seed, stream and word position, and `Combatant::last_attack_variant` with the combatant (ADR-0031 amendment 7). A fight resumed from a save swings the same clips (`a_save_in_the_middle_of_a_fight_replays_the_same_attack_variants`).
6. **Counters** (`CombatStats`, not hashed): `reactions` by origin and outcome (ADR-0036 amendment 1); `World::attack_variant_draws`; `module run` prints both.
7. **Removed.** The constant `ATTACK_ANIMATIONS` (`["g8a1", "g0a1"]`), which had been dead since amendment 2, is gone.

### Consequences

- Every hash of a run with a melee, blaster or creature attack changes, and so does every saved combat state (a new field and a new stream). The module changes and outcomes of the canonical scripted runs are unchanged.
- A model with two variants (all melee wields and unarmed) alternates after its first draw: "never the previous one" with two clips leaves one. That is the rule.
- Which variants exist is content: counted over the 194 models of `appearance.2da`.

### Alternatives considered

- **Drawing from the combat dice.** Rejected: it would move every roll after the first swing and every outcome of every fight. The dice must stay put.
- **A stream per entity.** Rejected: one world stream is enough, is replayable from the commands, and needs no entity-keyed positions in the save.
- **Choosing among all five indices as the behaviour description words it, even when the model lacks the clip.** Rejected: a missing clip would fall back to another one and the "never repeat" rule would then be about numbers nobody sees.

## Amendment 5 (2026-10-27): an ordinary blaster attack plays `a1`

- **Status:** Accepted (2026-10-27).
- **Amends:** amendment 4 decision 1 for the blaster families (`b<w>a`). Melee, unarmed, creature and paired families are unchanged.
- **Does not change:** the protocol, the save schema, the combat dice, the round length, the bolt (one per attack, `combat_fx.gd`).

### Decisions

1. **The blaster clips are attack modes, not variants.** In the references `b<w>a1` is the ordinary shot, `a2` Rapid Shot (which adds an attack, so the clip shows two shots), `a3` Sniper Shot and `a4` Power Blast (KotOR.js `CombatRoundAction.calculateAttackAnimation`; reone `Combat::determineAttackAnimation` plays the ordinary blaster clip and draws no variant). The rule of amendment 4 is about a five-clip family, which fits the paired `c<w>a1..5` clips, not the four blaster clips. The human supermodel has `a1`..`a4` for pistol, dual pistols and rifle, and `a1`, `a2`, `a4` for heavy weapons; none of the blaster clips has an event, so the number of shots each shows is read from the mapping, not measured.
2. **An ordinary blaster attack always plays `a1`** (`RANGED_ORDINARY_VARIANT`), and draws nothing on the variant stream. There are no attack modes (decision 2: one attack per round; amendment 1 decision 16: a mode feat attacks as `ActionAttack` does), so `a2`..`a4` are never played. Test: `an_ordinary_blaster_attack_always_plays`.
3. **When attack modes arrive** they choose the clip by mode: ranged `a2` Rapid Shot, `a3` Sniper Shot, `a4` Power Blast; melee `f<w>a1` Critical Strike, `f<w>a2` Flurry, `f<w>a3` Power Attack (KotOR.js). The human supermodel has only `f2a3` and `f2a4`; what `f2a4` is, no reference says. Rapid Shot and Flurry also add the attack their clip shows.

### Consequences

- A blaster attacker's rounds no longer draw on the variant stream, so the hash of every run with a blaster attack changes, and later melee draws in such a run may pick other clips. Outcomes are not affected: the variant stream never moves a combat roll (amendment 4 decision 3).
- A dual-pistol `b6a1` may still show both pistols firing while one bolt flies, because there is no off-hand attack (decision 2).

## Amendment 6 (2026-10-28): a script's attack yields to a command queued behind it

- **Status:** Accepted. Changes the core's combat; no protocol, save-schema, fingerprint, converter or cache change.
- **Why.** Row "Action length" of `specs/combat.md` section 1 (open): reone and KotOR.js end an attack action after one round, xoreos and Cotoroid keep it until the target is dead. A scripted scene hands a fighter a finishing blow with `AssignCommand(fighter, ActionDoCommand(...CutsceneAttack...))` while the same fighter is in an ordinary `ActionAttack` on the victim (queued by the scene's earlier node). The victim is `Min1HP`, so the attack never ends, the `DoCommand` behind it never runs, the victim never dies, the scene's resume signal never comes and the conversation stays paused for good (observed: 20,000 ticks, the player locked out of every command; `Attack*,DoCommand` left on the queue of the fighter).
- **Decision.** At the end of a round an attack action whose source is a script (`AttackSource::Script`) ends, reason `Cancelled(Replaced)`, when the action right behind it on the queue is a `DoCommand`. Nothing else changes: a script attack with nothing behind it, or with an attack, move or wait behind it, goes on until the target is gone; the player's `Attack` and `Bash` never yield (a started attack is committed); the round in progress is never cut short. This is the reference engines' one-round action length, applied only where a script has put a command behind the attack and the content's own sequencing needs it.
- **Does not change:** the round length, the dice, the hit rules, the `OnEndCombatRound` hook (it runs first, as before).
- **Tests.** `a_script_attack_yields_at_the_round_end_to_a_command_queued_behind_it` (fails with the yield removed, checked), `a_script_attack_with_nothing_queued_behind_it_goes_on_until_the_target_is_gone` (`crates/cotoroid-core/tests/combat.rs`).
- **Provisional.** How the scripted scene ends in the original is not known.

## Amendment 7 (2026-10-28): `GetAttackTarget` is the creature's own target

- **Status:** Accepted. Changes the core's combat routines; no protocol, save-schema, fingerprint, converter or cache change.
- **Why.** In a scripted fight the content's party AI answers an attack on a companion only when the companion is not already engaged: its `OnAttacked` path reads `GetAttemptedAttackTarget`, `GetAttemptedSpellTarget` and `GetAttackTarget(OBJECT_SELF)` and, when all three are invalid, gives the order to fight back. Our `GetAttackTarget` answered, for a creature in combat with no attack action of its own, "its last attacker" (a KotOR.js fallback). A companion that was merely hit (in combat from the round's start, `last_attacker` set at once) was therefore always "engaged", and the fight-back branch could never run: in a scripted fight a companion took 40 hit points from a hostile without lifting a hand.
- **Decision.** `GetAttackTarget(o)` for a living creature in combat with no attack action of its own: for a **member of the party who is not the leader**, the target of its last attack (`last_target`), else `OBJECT_INVALID`; for every other creature, as before, its last attacker. Being attacked is not attacking for a companion; `GetLastAttacker` and `GetLastHostileActor` still say who hit it.
- **Why only companions that are not the leader.** The same change for every creature was tried first (it is the better reading of the routine) and made every hostile creature that is hit answer its attacker instead of going on with its fight, and the leader, who is hit and has no attack action, stopped counting as "fighting" in the companions' perception branch ("the leader has an attack target"): the default bot died at the bridge of the first module in 7 of 7 seeds (base: 3 of 7). The party-AI branch of a companion is the only one for which the content is the evidence; the rest keeps the answer that earlier runs were measured with.
- **Does not change:** the dice, the round model, the hooks, `GetIsInCombat`, `GetAttemptedAttackTarget`.
- **Provisional.** The original's value for a creature that is attacked and has not acted is not known; the content's own structure (the branch above would be dead code with the old answer) is the evidence.
- **Tests.** `a_companion_that_is_hit_while_idle_has_no_attack_target_adr22_a7` and `a_creature_that_is_not_a_companion_still_answers_with_its_attacker_adr22_a7` (`crates/cotoroid-core/tests/combat.rs`; the first fails with the old fallback, checked); the existing `on_physical_attacked_lets_content_fight_back_with_action_attack` still passes (the creature that attacked has a target).
- **Hashes.** Every run in which a companion that is attacked consults `GetAttackTarget(self)` before it has attacked differs from before.

## Amendment 8 (2026-10-28): a ranged attack needs a clear line

- **Status:** Accepted. No protocol, save-schema or fingerprint change of its own (the combat counter has `serde(default)`); hashes move wherever a ranged fight had a wall or a closed door between the fighters.
- **Amends:** decision 3 (the attack action: "within weapon reach: start a round") and the "Melee reach" row of `specs/combat.md` section 1.
- **Evidence.** During a conversation three guards 12 m away on the far side of a wall shot the leader through it for 1,900 ticks (83 to 28 hit points); `combat/mod.rs` tested the distance only. Neither reference engine checks a line for an attack (reone and KotOR.js use sight only for perception and selection), so the rule comes from ADR-0024's own sight model: a creature that cannot see its target does not shoot it.
- **Decision.** In `step_attack`, a round starts only when the target is within the weapon's range **and**, for a **ranged** weapon, `World::line_of_sight(actor, target)` is not `Some(false)` (the segment between the eye points meets no blocking face of the walkmesh and no closed door, ADR-0024 decision 2; no sight index counts as clear). A ranged attacker that is in range with no clear line **approaches** with the same `approach_step` as an attacker out of range (it walks towards the target until the line is clear and fires from there, since the check runs every tick), or ends `Unreachable` when no path exists; the hostile guards behind the wall now end their attack unreachable instead of shooting. Melee is unchanged (its reach is a few metres and its approach is to the target). A player's `Attack` on a target without a line is still accepted: the leader walks round to it. `CombatStats::sight_blocked_ticks` counts the ticks a ranged attacker stood in range with no line.
- **Not changed (provisional).** Powers (`CastPower`) and grenades thrown with `UseItem` still need only the range; the original's rule for them is not known. The field of view, placeables and creatures as occluders are still not modelled (ADR-0024). A **conversation does not pause** hostile creatures that are not in it: the content guards its own reactions (`GetIsInConversation` has 87 call sites, almost all in the creatures' own handlers), a door's script shuts and locks the door as the talk begins (a designer who could rely on a pause would not), and no source shows an engine pause (ADR-0022 amendment 3, point 3): not built.
- **Note (2026-11-06, ADR-0030 amendment 9).** The grenade rule is now partly answered. A throw at a **floor point** checks the distance and the thrower's facing only, with no line check and no walk-round (medium confidence). A throw at an **object** keeps the clear-line rule and the walk-round of ADR-0030 amendment 4. Force powers keep the range-only rule. The input gesture for a floor throw and a throw at an unseen hostile are still open.
- **Tests.** `crates/cotoroid-core/tests/ranged_sight.rs`: `without_a_wall_a_ranged_attacker_in_range_fires_at_once`, `behind_a_wall_a_ranged_attacker_in_range_does_not_fire_through_it` (fails with the check removed), `a_melee_attacker_is_not_held_by_the_line`, `the_hold_is_deterministic`. `specs/combat.md` sections 1 and 12.

## Amendment 9 (2026-10-29): a ranged hit lands when the bolt arrives

- **Status:** Accepted (2026-10-29). No protocol, save-schema or fingerprint change; hashes move wherever a ranged round is resolved.
- **Amends:** the hit-tick rule of decision 4 (`specs/combat.md` section 3) for ranged attacks.
- **Finding.** None of the shipped `b<w>a` blaster attack clips has an MDL event (a scan of the converted K1CP cache: about 365 instances each of `b5`, `b6`, `b7` and `b9` `a1`..`a4`, no `hit`, no fire event), so every ranged round put its damage at the default 90 ticks of the 180-tick round. The frontend launches each bolt so that it arrives at the hit tick: at 10 m it left about 76 ticks into an 88 to 90 tick clip, near the end of the shooting pose, and the second bolt landed after the clip had ended.
- **Decision.** For a **ranged** weapon whose attack clip has no `hit` event, the round's hit tick is `RANGED_FIRE_TICK` (30, 0.5 s: reone fires the projectile 0.5 s into the attack) plus the bolt's flight from the attacker's position to the target's at the round start, at `BOLT_SPEED_MM_PER_TICK` (700 mm per tick, 42 m/s, the frontend's `BOLT_SPEED`), rounded up and clamped to 2..60 ticks (`BOLT_FLIGHT_TICKS`, the frontend's clamp), and never past tick 179 (`combat::ranged_hit_offset`). A scripted ranged attack (`CutsceneAttack`) whose clip has no `hit` event takes the same offset. A clip with a `hit` event keeps it; melee keeps 90 without one. The frontend is unchanged: it still launches each bolt to arrive at the hit tick, which now puts the shot 0.5 s into the clip, and the impact, the damage number and the defender's reaction follow the bolt.
- **Provisional.** The fire moment and the bolt speed are not known from the original (the original's projectile timing is unknown).
- **Tests.** `a_ranged_hit_lands_when_the_bolt_arrives_pf9` (`combat/mod.rs`: the offset rule) and `a_ranged_round_hits_when_the_bolt_arrives` (`crates/cotoroid-core/tests/ranged_sight.rs`: a blaster round on a clip without a `hit` event hits at 39 ticks for 6.1 m, fails on the old rule's 90; a melee round keeps 90; a clip with a `hit` event keeps it).

## Amendment 10 (2026-10-29): a companion's last target keeps it engaged only while it is alive and in sight

- **Status:** Accepted (follows ADR-0027 amendment 6; provisional). Changes one routine answer; no protocol, save-schema, fingerprint, converter or cache change.
- **Amends:** amendment 7 (`GetAttackTarget` for a member of the party who is not the leader, in combat, with no attack action: "the target of its last attack").
- **Why.** ADR-0027 amendment 6 (the engagement re-notice), checked on a scripted run of real content. A companion now joins the player's fight with a soldier. The soldier survives that fight and leaves the companion's sight. Later, reinforcements hit the companion, so he is in combat again, and amendment 7's answer for him is the soldier, 20,000 ticks out of sight. The content's party AI reads that as "engaged" (its attacked and perception branches test `GetAttackTarget(OBJECT_SELF)` before they engage: amendment 7), so he never fights the reinforcements, which survive 80,000 ticks. Without the re-notice his last target was a creature that had died 10,000 ticks before, and he fought (the answer was evidently invalid; whether because the body was gone was not examined). A companion is not engaged with a creature it can no longer see or that is dead; amendment 7's reason (being hit is not attacking) applies to a stale target too.
- **Decision.** In the case of amendment 7, the member's `last_target` is answered only while it exists, is **alive** and is **in the member's sight** (`World::object_seen(member, target)`, the perception set of ADR-0024); otherwise `OBJECT_INVALID`, so the content treats the member as free. The attack action's own target (`GetAttemptedAttackTarget`) still comes first whatever its state; the leader and every creature outside the party are unchanged (amendment 7's reasons for leaving them hold).
- **Does not change:** the combat records (`last_target` is kept as it was; only the read is filtered, as for `GetLastHostileActor` in amendment 3), `GetLastHostileTarget`, `GetIsInCombat`, the dice.
- **Tests.** `a_member_whose_last_target_died_is_free_to_answer_a_new_foe_adr22_a10` (`crates/cotoroid-core/tests/party_engagement.rs`): a companion kills a one-hit-point hostile on its own order; four seconds later a second hostile attacks the leader while the companion is still in combat with no attack queued; it answers the re-notice and attacks the new foe. With the filter removed it stays idle (checked). The two amendment 7 tests in `party_side.rs` still pass.
- **Hashes.** Every run in which a companion in combat consults `GetAttackTarget(self)` while its last target is dead, destroyed or out of its sight differs.

## Amendment 11 (2026-10-29): a ranged attack fires its discharge profile; the hit lands when the roll's shot arrives

- **Status:** Accepted (2026-10-29). **Protocol v26**: `CoreEvent::AttackResolved` and `CoreEvent::CutsceneAttack` gain `shots` and `roll_shot`, both left out of the wire form when empty. No save-schema, fingerprint, converter or cache change. Hashes move wherever a ranged round is resolved.
- **Amends:** amendment 9 (the fire moment of a ranged clip without a `hit` event), and the frontend's two-bolt rule for ranged attacks.
- **Evidence** (a behaviour description, medium confidence, every rule provisional):
  - A ranged exchange schedules S separate shots at fixed offsets per profile.
  - The A attack rolls ride on A of those shots, chosen with equal chance; the rest are decorative misses and roll nothing.
  - A successful shot's damage is due at its discharge plus 23.81 ms per unit of the distance retained when the exchange was resolved (42 units per second). It is not at a fixed 1.5 s, and not at the clip's end.
  - Unknown: the clock alignment, the feat and equipment mapping, interruption, and all presentation and audio timing.
- **Decision.**
  - **Shots.** A ranged attack whose clip has no `hit` event fires the profile of its clip `b<w>a<k>` (`combat::ranged::DISCHARGE_PROFILES`).
    - The profile families map to clip families: P to `b5` (pistol), Q to `b6` (two pistols), R to `b7` (rifle), H to `b9` (heavy).
    - The profile number maps to the clip variant: `a1` is the ordinary shot; `a2` to `a4` are the mode clips.
    - When the clip names no profile, the wield's ordinary profile applies. When there is none (a simple creature's `b0a`, or `b9a3`, since no H3 is given), the attack fires one shot at `RANGED_FIRE_TICK` (30, amendment 9).
    - Offsets are converted from milliseconds to the nearest tick. Each is a whole 60 Hz frame, so the result is exact: P1 is 28 and 58, Q1 is 14, 24, 50 and 60, R1 is 12, 38 and 72, H1 is 12, 16, 38, 42, 72 and 76.
    - The exchange clock is taken as the round's start (the original's clock alignment is unknown).
  - **The roll's shot.** A round has one roll (A = 1). Its shot is drawn from the profile's shots with equal chance on the attack-variant stream (amendment 4), never on the dice. A one-shot profile draws nothing.
  - **The hit tick** is that shot's offset plus the bolt's flight, as in amendment 9: the distance at the round's start, at `BOLT_SPEED_MM_PER_TICK` 700, rounded up and clamped to 2..60, never past tick 179 (`combat::ranged::shot_hit_offset`). The damage keeps this time even if the two move.
  - **Scripted attacks.** A `CutsceneAttack` with a ranged weapon and a clip without a `hit` event does the same. The script's result rides on the drawn shot.
  - **Events.** The events carry the absolute discharge ticks (`shots`) and the index of the roll's shot (`roll_shot`).
  - **Frontend.** The frontend draws one bolt per shot, with its own muzzle flash and shot cue. The roll's shot follows the result and arrives at `hit_tick`. The others are decorative misses beside the target with no impact.
  - **Unchanged.** A melee round, and a clip with a `hit` event, are unchanged and carry no shots.
- **Not adopted (unknown or not modelled).**
  - Alternate actor timings: which actors use them is not known.
  - The feat mapping of profiles 2 to 4: there are no attack modes yet (decision 2), so only `a1` plays.
  - Death and interruption before arrival: the round's existing rules hold. The damage lands at the hit tick unless the attacker's action ended first.
  - Visible bolt speed and sound moments: the frontend keeps 42 m/s.
- **Effect.** An ordinary pistol hit now lands 28 or 58 ticks into the round plus the flight (about 0.55 s or 1.05 s at 3 m). Under amendment 9 it was always 30 plus the flight. A rifle hit lands at 12, 38 or 72 ticks plus the flight.
- **Tests.**
  - `crates/cotoroid-core/src/combat/ranged.rs`: `the_discharge_profiles_are_whole_frames`, `a_clip_names_its_profile_and_a_wield_backs_it_up`, `a_shot_lands_when_its_bolt_arrives` (moved from `a_ranged_hit_lands_when_the_bolt_arrives_pf9`).
  - `crates/cotoroid-core/tests/combat.rs`: `a_pistol_fires_two_shots_and_the_roll_rides_on_one`. Over 16 seeds, a pistol round fires at 28 and 58; the hit tick is the drawn shot plus the flight; both shots carry the roll on some seed; the dice draw only the d20 and the damage.
  - `crates/cotoroid-core/tests/ranged_sight.rs`: `a_ranged_round_hits_when_the_bolt_arrives` (the one-shot fallback).
  - The protocol round trip in `cotoroid-protocol`.

## Amendment 12 (2026-10-30): iterative attacks, the off hand, the six attack modes and initiative

- **Superseded in part by amendment 13:** the iteratives (decisions 1 to 3), the two-weapon ease and half Strength of the off hand (decision 4), Rapid Shot without a defence penalty (decision 5) and the reuse of shots by extra rolls (decision 3). The rest stands.
- **Status:** Accepted (2026-10-30). **Every value is provisional.** Hashes move wherever a fighter has a base attack bonus of 6 or more, a second weapon or a double weapon, uses a mode, or starts a fight against a creature that starts against it in the same tick; the canonical runs and the bot are not re-tuned.
- **Amends:** decision 2 ("one attack per round"; "no initiative"), decision 4 (the draw order is now per attack, several per round), decision 13 (dual wielding is in scope), amendment 1 decision 16 (a mode feat is no longer an ordinary attack), amendment 5 decision 3 (the mode clips are played), amendment 11 (several rolls on one discharge profile). ADR-0036 section 8 (a defender is free after the last of its round's hits).
- **Protocol** (additions for v28):
  - `CoreCommand::ModeAttack { actor, target, mode, queue }`: `Attack` with a mode for its first round; class `Interaction`; admissible while paused, as `Attack`.
  - `AttackMode` { `Flurry`, `RapidShot`, `PowerAttack`, `CriticalStrike`, `SniperShot`, `PowerBlast` } (non-exhaustive).
  - `AttackRefusal::ModeUnavailable`.
  - `ModifierSource::Iterative`, `TwoWeapon`, `AttackMode`.
  - `CoreEvent::AttackResolved` gains `attack` (its place in the round, from 0), `off_hand` and `mode`, each left out of the wire form at its default (0, false, none), so an ordinary attack's JSON is unchanged.
  - `CoreEvent::InitiativeRolled { tick, actor, roll, modifier, opponent, opponent_roll, opponent_modifier, first }`.
- **Save state:** `AttackAction::mode`, `RoundState::extra` (the round's other attacks still to land) and `RoundState::mode`, each `serde(default)` and left out when empty, so a save without them keeps its bytes. `RoundState` is no longer `Copy`. No fingerprint change. The initiative draw needs no saved state.
- **Spec:** `specs/combat.md` section 13.

### Evidence

- **Behaviour descriptions.** One rule bears on it: A attack rolls ride on A distinct shots of a discharge profile, each subset equally likely, and the shot count is not the roll count. Nothing else in the evidence covers iteratives, the off hand, modes or initiative.
- **Content, by structure.** The class tables give one `bab` per level and nothing about attacks per round. `feat.2da` (125 rows) holds the six mode chains, three ranks each, linked by `successor` (the master Flurry and Rapid Shot rows are named for other feats in `nwscript.nss`), the melee modes in category `0x1104` and the ranged ones in `0x1111`, none `targetself`; the two-weapon chain and the Dueling chain carry no category. `baseitems.2da` gives `weaponwield` 3 (six rows, size 4: the double weapons) and `weaponsize`. `nwscript.nss` declares `COMBAT_MODE_*` and `GetLastAttackMode`, which no K1CP script calls.
- **References** (pinned commits of `docs/UPSTREAM.md`, read, nothing ported): KotOR.js `CombatRound` resolves one attack per hand, adds one attack for Flurry and Rapid Shot, and has the two-weapon penalty table used here; `CombatAttackData` adds 5, 8 and 10 damage for the Power Attack and Power Blast ranks; `CombatRoundAction.calculateAttackAnimation` maps modes to clips. reone resolves the off-hand attack with a flat -6/-10 and has no extra attacks. Neither builds iteratives or initiative (KotOR.js stores an unused `initiative`).

### Decisions

1. **The attacks of a round.** All are resolved at the round's start, each with its own `resolve` and its own `AttackResolved`, in a fixed order that is the dice's draw order: the main hand's first attack; a mode's extra attack; the main hand's iteratives; the off hand. One resolution per attack, never one per round. A round with one attack draws exactly what it drew before.
2. **Iteratives**. One more main-hand attack at base attack bonus 6, two at 11 and three at 16, each 5 less than the one before (the d20 rule; the base attack bonus is the class tables' sum, effects excluded).
3. **When they land**. All ride on the round's one attack clip, so the 180-tick round, the duel phase and the paired exchanges of ADR-0036 keep their timing. A clip's `hit` events carry the attacks in order; attacks left over are spread evenly over the rest of the round after the last event. A ranged clip without a `hit` event puts the rolls on as many distinct shots of its profile (drawn on the attack-variant stream, one shot at a time, in time order); more rolls than shots ride on the chosen shots again. Each attack's damage lands at its own tick.
4. **The off hand**. An item in the left weapon slot that is a weapon, or the other end of a double weapon (`weaponwield` 3), attacks once a round. Penalties by two-weapon rank (none, 1, 2, 3): main hand 6, 6, 4, 2; off hand 10, 6, 4, 2 (KotOR.js). A light off-hand weapon (`weaponsize` 1 or 2) or a double weapon's other end eases the off-hand penalty by 2; a double weapon or a pistol in the main hand eases the main-hand penalty by 2. The off hand adds half a positive Strength bonus to damage. `ActionEquipMostDamagingMelee`'s `bOffHand` fills the left weapon slot.
5. **The modes**. A chain of three feats, the first by its `nwscript.nss` constant and the next ones by `successor`; the rank is the place in the chain. Flurry: +1 attack, attack and defence -4, -2, -1. Rapid Shot: +1 attack, attack -4, -2, -1. Power Attack and Power Blast: attack -3, damage +5, +8, +10. Critical Strike and Sniper Shot: threat range x2, x3, x4, defence -5. A mode applies to every attack of one round, the first its action starts; its defence penalty holds until that round ends. It plays its clip (`f<w>a1..3`, `b<w>a2..4`) when the model has one and fires that clip's discharge profile.
6. **Queuing a mode**. The player: `ModeAttack` with the highest rank the actor has, refused `ModeUnavailable` without a rank or with a weapon of the other kind. Scripts: `ActionUseTalentOnObject` and `ActionUseFeat` with a feat of a chain queue the attack with that mode and rank; `GetLastCombatFeatUsed` is the mode's feat. `ActionAttack` never chooses one. A mode that no longer fits the weapon at the round's start is dropped and counted.
7. **Initiative**. Two fighters out of combat about to start their first rounds against each other in the same tick each roll d20 plus the Dexterity modifier; the higher total starts now and the other one tick later (ties: the higher modifier, then the lower handle). The d20 is a pure function of the seed, the tick and the creature on stream 4 of the world's generator, so no other stream moves and nothing is saved. Every other start is unchanged (who reaches range first acts first).
8. **Not built.** The Dueling feats; natural weapons beyond the first; Whirlwind Attack's own effect beyond being Flurry's third rank; `GetLastAttackMode` and `GetLastAttackType` (no call sites); a mode that lasts more than one round; the reactions to the extra attacks (only the round's first attack books a defender reaction).

### Tests

`crates/cotoroid-core/tests/combat_rounds.rs`: `a_base_attack_bonus_of_six_gives_an_iterative_attack_at_minus_five_combat001`, `each_attack_of_a_round_lands_at_its_own_tick`, `an_off_hand_attacks_with_the_two_weapon_penalties_of_its_feats`, `a_mode_needs_its_feat_and_a_weapon_of_its_kind`, `flurry_adds_an_attack_and_costs_attack_and_defence_for_one_round`, `power_attack_trades_attack_for_damage_by_rank`, `critical_strike_widens_the_threat_range`, `rapid_shot_rides_two_rolls_on_a_ranged_round`, `initiative_decides_who_swings_first_when_both_start_together`, `the_initiative_draw_is_seeded_and_pure`, `the_same_seed_gives_the_same_rounds_and_hash`, `a_save_in_the_middle_of_a_round_with_iteratives_resumes_it_combat001`. Unit tests in `combat/rounds.rs`: `iteratives_come_at_six_eleven_and_sixteen_combat001`, `the_mode_values_are_pinned`, `extra_attacks_ride_on_the_hit_events_then_spread_over_the_round`, `the_two_weapon_tables_are_pinned`, `a_mode_feat_names_its_mode_and_rank`. `crates/cotoroid-core/tests/items.rs`: `equip_most_damaging_melee_with_the_off_hand_flag_fills_the_left_hand`. The protocol's v8 round trip covers the new types and checks that an ordinary attack's wire form is unchanged. Every earlier combat test passes unchanged: none of them has a fighter with a base attack bonus of 6, two weapons or a mode.

### Consequences

- High-level fighters, dual wielders and mode users deal more blows per round, so fights after the opening chapter are shorter; the outcomes of scripted runs are expected to move.
- The playtest bot never queues a mode.
- The frontends draw one bolt per shot as before; an extra attack has no reaction of its own.

## Amendment 13 (2026-10-31): no iterative attacks, the two-weapon ease on the main hand, full off-hand Strength, ranged roll capacity

- **Status:** Accepted (2026-10-31). Every requirement is still **provisional and unverified**; the confidence of each is below. No protocol bump: `ModifierSource::Iterative` stays in the type but is never produced. No save-schema or fingerprint change.
- **Amends (supersedes in part) amendment 12:** decision 1 (the order of attacks loses the iteratives), decision 2 (iteratives: removed), decision 3 (when they land: the ranged rolls ride on at most min(A, S) shots, and more rolls than shots no longer reuse shots on a clip with a profile), decision 4 (the two-weapon ease and the half Strength of the off hand), decision 5 (Rapid Shot's defence penalty). Decisions 6 (queuing a mode), 8 (not built) and the mode numbers of decision 5 stand. Decision 7 (initiative) stands as a **Cotoroid choice**, no longer as a reading of a behaviour description.
- **Evidence** (a behaviour description):
  - (medium) An ordinary action has one main-hand attack whatever the base attack bonus. No BAB step adds an attack and there are no -5 or -10 iterative penalties. The base attack bonus only adds accuracy.
  - (medium) A second weapon or a double weapon admits one off-hand attack. Flurry or Rapid Shot at any rank adds one main-hand attack. So ordinary single/dual is 1/2 attacks and Flurry or Rapid Shot single/dual is 2/3. Separately admitted extra-main-attack effects (the haste-type effect) still add to the main count. Main-hand rolls come before the off-hand roll.
  - (medium) The base tables are those of amendment 12 (main 6/6/4/2, off 10/6/4/2 by rank none/basic/improved/master). The +2 ease from a light off-hand weapon (one size category smaller than the wielder) or a double weapon applies to the **main hand only**. A double weapon uses the same rank table. A pistol in the main hand eases nothing.
  - (low) An off-hand hit uses the weapon's full damage and the full Strength modifier in melee. A blaster hit gets no Strength.
  - (medium) Mode numbers unchanged: Flurry and Rapid Shot -4/-2/-1 attack and +1 attack; Power Attack and Power Blast -3 attack and +5/+8/+10 damage; Critical Strike and Sniper Shot threat width x2/x3/x4 with the multiplier unchanged. The mode's attack adjustment applies to every resolved roll, the off hand included. Power damage does not apply to an off-hand roll that gets no discharge slot.
  - (medium) Flurry **and Rapid Shot** cost -4/-2/-1 defence; Critical Strike and Sniper Shot -5; the Power modes none. Nominal duration 3 s, requested once on the action's first resolved attack. Onset, expiry, refresh and stacking are unknown.
  - (medium) The clip map is as amended 12 (melee `f<w>a1/a2/a3` Critical Strike/Flurry/Power Attack; ranged `b<w>a2/a3/a4` Rapid Shot/Sniper Shot/Power Blast; P is the single pistol `b5`, Q the two pistols `b6`).
  - (medium) With A admitted attacks and S shots in the profile, at most min(A, S) real rolls are resolved, kept in main-then-off-hand order. The rest are decorative. Dual-pistol Power Blast (Q4, one shot at 900 ms) resolves one main-hand roll.
  - (medium; spacing unknown) Each melee roll has its own pending delivery. Spacing is unknown (neither 1000 ms steps nor all at the start is established).
  - (medium; the lifecycle is low) A mode applies across its action; one mode per action. The repeat and cancel lifecycle is unknown.
  - (unknown) No AI rule for choosing a mode. No initiative rule: neither d20 plus Dexterity nor handle order is confirmed.
- **Decision.**
  1. **The attacks of a round.** In this order, the dice's draw order: the main hand's first attack; a mode's extra attack; the extra main-hand attacks of an effect (the haste-type effect); the off hand. No iteratives. A fighter with a base attack bonus of 6 or more attacks as one of 5 does, with the higher accuracy. `CombatStats::iterative_attacks` is replaced by `uncarried_attacks` (decision 5).
  2. **Rapid Shot** costs its user the defence penalty -4/-2/-1 by rank, as Flurry does. It lasts while the user's round is in progress (180 ticks; the 3 s is nominal, and the onset, expiry and stacking stay unknown). Critical Strike and Sniper Shot -5; the Power modes none, as before.
  3. **The two-weapon ease.** The base tables are unchanged. The +2 ease applies to the main hand when the off-hand weapon is light (its `weaponsize` is smaller than the wielder's creature size from `appearance.2da` `sizecategory`; medium when that is unknown) or is a double weapon. The off-hand penalty is never eased. A pistol in the main hand eases nothing. A double weapon with no feat is therefore -4 main and -10 off (it was -4 and -8).
  4. **Off-hand damage.** Melee: the full Strength modifier, a penalty too (low confidence). Blaster hits get none, as before.
  5. **Ranged roll capacity.** When the round's clip has a discharge profile (its own, or the wield's ordinary profile), at most min(A, S) rolls are resolved. The rest are **not rolled** (no dice are drawn) and are counted in `CombatStats::uncarried_attacks`. Rolls are kept in main-then-off-hand order, so Q4 resolves the main-hand roll only, and a Power Attack or Power Blast bonus on an uncarried off-hand roll never applies. A clip with no profile (the single-shot fallback) keeps amendment 12's provisional behaviour: the rolls reuse shots.
  6. **Initiative (unknown).** Unchanged in code. The d20 plus Dexterity contest at a fight's start (amendment 12 decision 7) is a Cotoroid choice that the evidence does not support or refute. It stays so documented in `specs/combat.md` section 13.
  7. **Melee hit spread (unknown).** Unchanged: `spread_hits` (the clip's `hit` events, then an even spread) is a Cotoroid choice.
- **Not adopted (unknown).** A repeat or cancel lifecycle for a mode; the AI's choice of a mode; initiative; melee spacing; Defense onset, expiry and stacking; the stun detail of Critical Strike and Sniper Shot.
- **Consequences.**
  - **Hashes.** Every replay, canonical-run and bot hash moves wherever a fighter had a base attack bonus of 6 or more (an iterative is no longer rolled), a second or double weapon, Rapid Shot, or a ranged round with more rolls than shots. The dice draws change, so the whole sequence after the first such round differs. The canonical chain and the bot are **not re-tuned here**.
  - Fighters of level 6 and above deal fewer blows than under amendment 12, so the fights after the opening chapter are longer again.
  - A main-hand pistol no longer eases anything by itself; the main-hand ease now comes only from a light off-hand weapon or a double weapon.
- **Tests.** `a_higher_base_attack_bonus_adds_accuracy_not_attacks`, `an_off_hand_attacks_with_the_two_weapon_penalties_of_its_feats` (the new table), `an_off_hand_hit_takes_the_full_strength_modifier`, `the_same_seed_gives_the_same_rounds_and_hash` (Flurry with an off hand: 3 attacks), `a_save_in_the_middle_of_a_round_with_extra_attacks_resumes_it` (renamed from `..._with_iteratives_...`), `two_pistols_roll_once_per_shot_and_ease_by_size` (Q1 both hands, Q4 one roll and no dice for the off hand, ease by `weaponsize`), unit tests `a_discharge_profile_carries_at_most_one_roll_per_shot`, `the_mode_values_are_pinned` (Rapid Shot defence) and `a_clip_names_its_profile_and_a_wield_backs_it_up` (`profile_shots`). The iterative test is removed.

## Amendment 14 (2026-11-03): an attacker turns after a target that moves

- **Why.** A click on an enemy who was walking sent the attacker to where the enemy had been, and only from there to where the enemy was. `World::approach_step` planned again only when a path had ended.
- **Decision.** While the path of an attack or a power is under way, when the target has moved more than half the act's range from the point the path leads to, and its new approach point is that far from the old one, the path is planned again. For a melee attacker that is about a metre; a shooter, whose range is long, turns rarely. It runs for every attacker, the player's and the AI's, since both ran the same stale path. Talking, opening, using a skill and disarming keep the old rule (`ApproachGoal::chase` false): their targets stand still, or the wait is harmless.
- **Bounds.** Such a plan does not count toward `MAX_APPROACH_PLANS`: it needs the target to have moved, so it cannot repeat on its own, and a long chase must not end `Unreachable`. If no path exists the old path goes on and its end decides, as before. No new state, so no save, protocol or fingerprint change. The determinism hash changes wherever an attacker chases.
- **Provisional.** The half-range rule is ours, not known behaviour of the original.
- **Tests.** `an_attacker_turns_after_a_target_that_moved_and_a_still_one_gets_one_plan` (`crates/cotoroid-core/tests/combat.rs`; fails with the rule removed, checked).

## Amendment 15 (2026-11-06): a discharged shot's damage belongs to the world; the alternate racial type

- **Status:** Accepted (2026-11-06; medium confidence, provisional). No protocol change (v39 stays), no fingerprint change. Amends amendment 11 ("Not adopted": the alternate actor timings and the queued damage).
- **Queued damage survives.** Once an ordinary successful shot has submitted delayed damage, the shooter's death does not cancel it, and an interruption after submission is expected to leave it intact (not established separately). It is delivered when due if the target is valid and damage-eligible; a target already dead or ineligible then takes nothing.
  - **Built (the discharge-profile path only).** The round queues `Job::RangedDischarge { actor, action, round, slot }` at the shot's tick. When it runs, the pending damage moves into `Job::RangedDamage { actor, action, target, amount, damage_type, off_hand }` due at `hit_tick`. From then on it lands **whatever the shooter does**: death, the action cleared, a new order. A dead or removed target gets nothing (counted in `hits_dropped`). A destroyed shooter gives the source `None`, and its on-hit item properties are skipped. Cancelling the round **before** the discharge still drops the shot (that case is left open). Melee and the single-shot fallback are unchanged.
  - **Order within the tick.** Damage now lands in the **script phase** of `hit_tick`, not the action phase: the same tick number, a different place in the tick, so replay hashes may move.
  - **Save.** Both jobs are scheduler jobs and Cotoroid saves already carry the queue (new variants, additive). Saves from before keep the old path for rounds already in flight; a test saves between discharge and arrival.
- **The alternate racial type.** The alternate profile branch is chosen when the actor's racial type is **3** (by `racialtypes.2da` row index; `ALTERNATE_RACIAL_TYPE`), not by appearance, weapon or clip. Alternate **P1** is 167 and 567 ms (ticks 10 and 34); alternate **Q1** is 167, 233, 600 and 633 ms (ticks 10, 14, 36, 38). Other alternate profiles are unspecified and use the ordinary table. In the K1CP `racialtypes.2da` that index is blank, so **no listed race uses it**; only a creature whose `Race` field is 3 would. It is not known which campaign actors have that type.
- **Other rules.** The bolt speed of about 42 units per second already matches `BOLT_SPEED_MM_PER_TICK` 700: **no change**. The clip suffix mapping (1 default, 2 Rapid Shot, 3 Sniper Shot, 4 Power Blast) is as built. Arrival-update ordering (impact sound, then reaction) and the 111 ms deflection pose are presentation and stay with the frontend. The miss ray (1000 units) is not modelled in the core.
- **Still open.** Clock alignment of exchange and clip time, equipment and actor mapping, per-hand assignment, equal-time lethal order, source removal and area changes.
- **Tests:** `crates/cotoroid-core/tests/combat.rs`: `a_shooter_killed_after_the_discharge_still_hits`, `an_interrupted_attack_after_the_discharge_still_hits`, `a_target_dead_before_the_shot_arrives_takes_no_damage`, `a_save_between_discharge_and_arrival_keeps_the_hit`, `appearance_category_three_uses_the_alternate_offsets` (renamed when amendment 28 replaced the racial-type rule).
- **Hashes.** Every ranged round that resolves changes its order within the tick. Replay hashes were **not** re-run.

## Amendment 16 (2026-11-07): keen, typed damage bonuses, massive criticals, no damage

- **Status:** Accepted (2026-11-07; medium confidence; provisional). No protocol change (v39 stays), no fingerprint change, no `Job` change. Mitigation of the parts is in ADR-0026 amendment 12.
- **Keen.** The threat width of the selected hand's weapon is its base width times a factor: 1, 2, 3 or 4 for no mode, basic, improved or master Critical Strike or Sniper Shot, **plus 1 when keen**, capped at the whole die. A width-2 blade: keen alone 17 to 20, a mode alone 17, 15 or 13 and up, keen with a mode 15, 13 or 11 and up. The multiplier and the confirmation are unchanged. This replaces "doubled; the wider of the two" (`rounds.rs`).
- **Damage bonus.** The subtype is the damage type bit (`1 << subtype`) and the bonus **keeps its own type**. Cost rows 1 to 5 add 1 to 5 once, never multiplied, on a normal or a confirmed critical hit. Rows 6 to 10 (1d4, 1d6, 1d8, 1d10, 2d6, from the damage cost table) roll once on a hit and **once per weapon multiplier** on a confirmed critical. A bonus of the weapon's own type merges into the weapon part; another type is its own part (`TypedHit` in `CombatState.typed_hits` carries the parts of a ranged hit in flight, `apply_damage_parts`, `hit_parts`). `resolve_full`, `odds_full` and `Resolution.typed` carry them; `BonusDamage` is the new input (`items/weapon_props.rs`).
- **Enhancement.** Property 5 with values 1 to 5 adds N to attack as a worn `AttackIncrease` and N to damage as a `BonusDamage` read at the hit: flat, the weapon's type, once, never multiplied. The racial and alignment enhancement groups are unchanged (still multiplied).
- **Massive criticals.** Rows 1 to 5 add 1 to 5, rows 6 to 10 the dice above; once, outside the multiplier, on a confirmed critical only, in the weapon's type (the evidence names no type).
- **No damage.** The weapon's base dice count is 0 for the attack, so no base dice are drawn; modifiers, enhancement and bonuses still apply. Not player-only. The minimum of 1 on the multiplied part is unchanged. The preview agrees.
- **Critical immunity, confirmed.** A critical-immune target still draws the confirmation and a confirmed critical is an ordinary hit (tested; no change).
- **Dice order.** Bonus dice and massive-critical dice now draw after the racial, alignment and Dark Guardian dice (before: interleaved in property order, the Dark Guardian die last); bonus dice also draw once per multiplier on a confirmed critical; a no-damage weapon draws one die fewer. A weapon without these properties draws as before.
- **Saves.** `CombatState.typed_hits` is `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, empty unless a typed hit is in flight, so existing states hash as before.
- **Still open.** The racial and alignment groups still join the weapon's damage and type and are multiplied; a no-damage weapon with no modifier still deals 1; the type of massive-critical damage.
- **Tests.** `crates/cotoroid-core/tests/item_properties.rs`: `keen_adds_one_base_width_to_the_threat_width`, `keen_leaves_the_multiplier_and_the_confirmation`, `a_damage_bonus_keeps_its_type_and_is_added_once_on_a_critical`, `a_damage_bonus_of_dice_rolls_once_per_critical_multiplier`, `a_typed_bonus_meets_the_resistance_of_its_own_type`, `massive_criticals_add_their_value_once_outside_the_multiplier`, `the_preview_counts_flat_and_typed_bonuses`, `no_damage_zeroes_the_base_dice_and_later_modifiers_still_apply`, `critical_immunity_draws_the_confirmation_and_a_confirmed_critical_is_a_hit`, `one_enhancement_adds_n_to_attack_and_n_to_damage`, `an_enhancement_adds_its_damage_once_on_a_critical`; the earlier pins `a_keen_weapon_threatens_on_twice_the_range` and `massive_criticals_add_dice_after_the_multiplier_on_a_confirmed_critical_only` remain in the file.

## Amendment 17 (2026-11-07): speech volumes and who hears

- **Status:** Accepted (2026-11-07; low confidence; provisional). No protocol change (v39 stays). Amends decision 18 and amendment 3 (decision 2: the reach of a spoken string).
- **Reach (`ai.rs`, `script/ai_routines.rs` `Volume`).** Talk **250 m**, shout **1,000 m**, whisper 3 m, silent talk 35 m, silent shout 1,000 m; an unrecognised volume is talk. Distances are 3D. This replaces whisper 3 m, talk and silent talk 20 m, both shouts the whole area.
- **Deliberate deviation.** The behaviour description gives talk 1,000 and shout 250. Decision (2026-11-07): these look swapped (a talk four times as far as a shout; silent shout 1,000 equal to talk) and the build uses talk 250 and shout 1,000. A comment in the code says so. Whether the description is transposed or the original's table has this order is not known; the choice is provisional.
- **Who hears.** A listener is not the speaker, is listening, is alive, has a matching pattern and is within reach. A creature (or the player) speaking to a creature listener also needs `object_heard(listener, speaker)`: the speaker is in the listener's perception heard-set of the last pass (the pass runs once a second; hearing range from `ranges.2da`). `SILENT_TALK` also needs `object_seen(listener, speaker)` or a distance of at most 10 m. A non-creature speaker (a placeable) has no perception requirement (the original's rule for it is unknown). "Same area" holds trivially: one loaded area. Consequence: a shout or silent shout no longer reaches a creature beyond its hearing range (20 m default); the `party_engagement` tests still pass. The module tests that shout now speak at 1.5 s, after the first perception pass.
- **Text for the player.** The core has no display event for speech. `Volume::shown_to_player` encodes the rule (talk and whisper in reach, shout always, silent never) and `AiStats.shown_to_player` counts it (serde default, skipped while 0). A frontend event is open.
- **Hashes.** Any run with a speech and a listener changes; no long scripted run was repeated.
- **Tests.** `crates/cotoroid-core/tests/ai.rs`: `a_placeable_speaker_needs_no_perception`, the `shout_module` tests with E out of hearing at 38 m, the other shout tests at 1.5 s; unit tests of `Volume` in `script/ai_routines.rs`.

## Amendment 18 (2026-11-07): grouped bonuses keep the greatest

- **Status:** Accepted (2026-11-07; medium confidence; provisional). No protocol change (v39 stays), no fingerprint change for weapons without group properties. Amends amendment 16 (the racial and alignment group bonuses were added with no keying).
- **Decision.** On the striking weapon, the racial-group and alignment-group bonuses are keyed by (group, subtype). Enhancement-against-group and attack-against-group share one attack key: the greatest attack value counts. Damage-against-group and the damage part (values 1 to 5) of enhancement-against-group share one damage key: one contribution, the one with the greater average (a flat value by its value, dice by count times (sides + 1) / 2). A tie keeps the first. Different keys add.
- **Unchanged.** Ordinary enhancement and plain damage bonuses still add. Group damage still joins the weapon's damage and type and is multiplied on a critical.
- **Dice order.** Group dice are drawn after the other bonus dice that `weapon_hit_props` collects. Hashes move only for weapons with group properties.
- **Open.** The dice rule for "greatest" (the tie, and whether the average is the right measure) is our reading.
- **Tests.** `crates/cotoroid-core/tests/item_properties.rs`: `same_group_attack_bonuses_keep_the_greatest_and_other_groups_add`, `same_group_damage_bonuses_keep_the_greatest`.

## Amendment 19 (2026-11-07): `GetLastAttackAction` answers a cast

- **Status:** Accepted (2026-11-07; provisional). No protocol change (v39).
- **Rule.** `GetLastAttackAction(oAttacker)` answers `ACTION_CASTSPELL` (4) when the creature's latest attack action was a cast (a Force power, or an item's power such as a grenade: both start a non-fake cast), `ACTION_ATTACKOBJECT` (3) after a physical attack, and -1 before either. Decision 10's "casts arrive with Force powers" is now built. KotOR.js (`CombatRound.endCombatRound`, commit `002dfe03`) records the action at the end of the round; here it counts when the cast starts or the attack resolves (provisional; the stock AI reads it from `OnDamaged` and end-of-round scripts, after both).
- **State.** `CasterRecord.last_action_cast` (`#[serde(default)]`, not written when false): set where a cast records `last_power`, cleared when the creature resolves a physical attack. Saves made before load as "not a cast" and re-save byte for byte.
- **Tests.** `tests/powers.rs`: `the_last_attack_action_is_a_cast_after_a_power_and_an_attack_after_a_swing`, `a_caster_record_without_the_cast_flag_loads_and_saves_the_same`.

## Amendment 20 (2026-11-07): a script's attack on a target that cannot fall is one round

- **Status:** Accepted (2026-11-07; provisional). No protocol change (v39 stays), no save-schema or fingerprint change. Sits beside amendment 6.
- **Finding.** In a scripted two-creature fight, the script gives one creature an `ActionAttack` on a `Min1HP` creature of another faction, about 14 m away with a pistol. The first shot leaves the target at 1 hit point; its user-defined handler then clears its actions, surrenders (10 m, so the shooter is not reached), sets its plot flag and plays a 360 s looping "dead" animation. The shooter's attack went on: eight more rounds until the scene ended, every hit playing a damage reaction over the loop, and each attack firing the target's `OnPhysicalAttacked`, whose handler calls `CancelCombat` on itself; Cotoroid's `CancelCombat` clears the whole queue, the loop included. The fallen creature got back up while the other kept firing. The shooter's AI queued nothing (the same action id through every round): the rounds were the core's "until the target is dead".
- **Decision.** At the end of a round an attack action whose source is a script (`AttackSource::Script`) ends, reason `Cancelled(Replaced)` (amendment 6's reason; a dedicated one would be a protocol change and is not made), when its target cannot lose another hit point: its plot flag is set, or its minimum-one-hit-point flag is set and it is at 1 hit point or less. Every other script attack, the player's `Attack` and `Bash`, and orders are unchanged.
- **Why.** Both reference engines end every attack action after one round (reone `finishAttack`, KotOR.js `ActionPhysicalAttacks` returning `COMPLETE`; `specs/combat.md` section 1). Cotoroid's rule, until the target is dead, has no end against a target that cannot die; amendment 6 met the same trap in a scripted scene. Making every script attack one round was tried on this branch: AI fights kept their numbers (the generic AI clears and re-queues its attack each round), but many synthetic tests and the companion engagement rules lean on the longer action, so the narrow rule was kept. The broad rule remains the reference engines' answer, should the original be found to use one round.
- **Contract.** Runs with a script attack on a plot or held creature change; the fights measured on this branch do not (two CLI fight runs hash the same with and without it).
- **Tests.** `crates/cotoroid-core/tests/combat.rs`: `a_script_attack_on_a_target_that_cannot_fall_is_one_round_pt8_3b` (plot, and `Min1HP` at 1), `a_script_attack_on_a_target_that_can_fall_keeps_its_rounds`.

## Amendment 21 (2026-11-07, rebuilt 2026-11-08): the sources of power talents, items among them

- **Status:** Accepted. Built provisionally on 2026-11-07; rebuilt on 2026-11-08 to a behaviour description. Replaces decision 15's category match, order and "best" rule. No protocol or fingerprint change (v39). The creature sheet gains `special_abilities`, which is not written while empty, so existing saves restore and re-save byte for byte; the spawn and kit content digests (ADR-0031) leave it out, so a save made before it still matches its content (in K1 only one party template has one, and it is Jedi-only). Test: `world_save::content::tests::the_content_digests_leave_special_abilities_out`.
- **Why.** Amendment 1 built talents from the sheet's feats and Force powers only, so no hostile ever used a grenade, medpac, stim or shield: the stock AI reaches them only through the talent searches and `GetCreatureHasTalent(TalentSpell(row))` (rows 87 to 94 at about 221 sites). In `spells.2da` the item powers (`usertype` 4) mostly carry a category (medpacs, stims, combat shots, shields, the cloaking device, repair kits, droid weapons); the grenade rows are blank. The first build pooled every talent and gave items to every creature. The behaviour description showed a stricter shape, and the first build made a Jedi-only hostile raise a shield that the original does not give it.
- **Rule.**
  1. **Category match**. A request matches a talent's category when each of the four hexadecimal digits of the request is F or equals the talent's digit. 0xFFFF names every talent, blank categories included; 0x0000 names only blank categories; 0x1181 names nothing in K1.
  2. **Families and sources**. Every search of a creature draws a fair coin on the scripts' stream: powers first or feats first. The other family is tried only when the first has no candidate. Within the powers three sources are tried in order, and the first with any candidate supplies the whole pool, without merging:
     - **special abilities**: the template's `SpecAbilityList` (`Progression::special_abilities`), only for a creature with a class that is not a Jedi class, and not a row whose `exclusion` cell is nonzero;
     - **class powers**: the powers the creature knows, in list order, that it can pay for now;
     - **items**: one candidate per item. Worn items count only for a creature with a class that is not a Jedi class and only with an `exclusion` of 0. Carried items count only when their base item has no equipment slots (a band in the pack is not a talent), and with neither test. A party member's carried items are its own pack and then the other members' packs (low).
  3. **Random and best**. Random is uniform over the pool. Best takes, from class powers, the last in list order; from feats, the highest `maxcr`, first of equals; from special abilities and items, the highest `maxcr`, drawn uniformly among equals. `nCRMax` is a flag, not a cap: -1 makes best a random search. `nExcludeType`, `nExcludeId` and `nInclusion` are as in decision 15.
  4. **Ownership** (`GetCreatureHasTalent`). A feat: the creature has it. A power: it knows the power and can pay for it now; or, with a class that is not a Jedi class, it has the power as a special ability or wears or carries (unwearable) an item that casts it. A Jedi-only creature owns no special ability and no item talent, so the stock AI's grenade and shield steps, which ask this first, never fire for it.
  5. **Use** (`ActionUseTalentOnObject`, `ActionUseTalentAtLocation`). A power talent first looks for an item, with no ownership test: the item a search's talent carries (kept as the talent's second argument) while the user still holds it, else a worn item that casts the row, else the most recently added carried stack. Then the use is that item's: the cast carries the item, has the cheat flag, and spends a unit or charge when it takes effect, as `UseItem` does (ADR-0030), counted `item:use`. Without an item, a known power is cast as before, and a special ability is cast at no cost (`talent_special`).
- **Not built.** Feat uses remaining, the self-feat route through a combat round (group 1 of the request), item activation effect spell ids, an ordinary cast of a power the creature neither knows nor holds (a behaviour description saw the effect appear; Cotoroid still refuses it as `not_known`), the module's activation event on a talent use (not observed), and per-style companion behaviour (content-owned).
- **Effect.** Every hash of a run with a talent search changes: the coin draws on the scripts' stream for every search. Jedi-only hostiles no longer raise shields or throw grenades; other hostiles do; companions heal with the party's medpacs through the stock healing step.
- **Tests.** `tests/item_talents.rs`: `a_creature_finds_the_grenade_in_its_pack_by_a_blank_request_and_throws_it`, `without_the_item_there_is_no_item_talent`, `a_carried_wearable_is_no_talent_and_a_worn_one_is`, `a_use_by_row_spends_the_most_recently_added_stack`, `a_party_member_reads_the_shared_pack`, `a_jedi_only_creature_owns_no_item_talent_but_draws_and_uses_carried_ones`, `one_class_that_is_not_jedi_is_enough`, `a_class_power_of_the_category_supplies_the_pool_before_items`, `a_class_power_is_owned_only_while_it_can_be_paid_for`, `special_abilities_come_first_without_the_excluded_and_need_a_class_that_is_not_jedi`, `a_special_ability_is_cast_at_no_cost`. `tests/ai.rs`: `the_best_talent_is_the_highest_challenge_rating_and_the_ceiling_is_a_flag`, `a_coin_chooses_between_the_feats_and_the_powers`, `props::a_category_matches_digit_by_digit`. `src/ai.rs`: `categories_compare_digit_by_digit_with_f_matching_any`. `src/effects/progression.rs`: `special_abilities_are_read_in_order_and_saved_only_when_present`.

## Amendment 22 (2026-11-08): a feat talent goes to a combat round; spell ids of effects and `GetSpellId`

- **Status:** Accepted (a behaviour description). Replaces amendment 1's refusal of self feats. Protocol v39 unchanged.
- **Feat talents**. `ActionUseTalentOnObject` and `ActionUseFeat` no longer read the feat's category, self-target cell or hostile flag. On the user itself, or on a target its relationship to is above 89, the use is counted (`feat:on_friend`) and nothing else happens: no attack, no combat state, no last combat feat. On anyone else it is the ordinary script attack: in the feat's mode if it is one of the attack modes, otherwise with no mode modifier (counted in `feat_modes_unmodelled`). Guard-stance rows take the same route. Refusal on the perception record's flag (not observed) is not built.
- **Feedback.** The original shows one message for a use on a friend. Cotoroid has no combat feedback event, so it is only counted. No text is known.
- **What an effect is stamped with**. The power whose impact script is running, as before, and now also the power of a spell event addressed to a creature while that event's script runs (`World::effect_spell_stamp`). An event addressed to a door or placeable stamps nothing, and any other script stamps -1. The spell-event case follows by the same mechanism and was not separately exercised.
- **`GetSpellId`**. The power of a running impact script, else the calling creature's current spell: a new saved `CasterRecord.current_spell`, set when a non-fake cast starts and when `EventSpellCastAt` is delivered to a creature whether or not it has a hook, and never cleared. A creature that never had one, and any other caller, gets -1. The field is not written while empty, so older saves load and re-save unchanged until a creature casts or is cast at.
- **Item activation**. Already true: an item's cast carries the property's row into the impact script. A test now holds it.
- **Not built.** Jedi Defense's part in deflection: the core has no deflection roll, and neither the base roll nor the equipment and facing conditions are specified, and no behaviour description covered those feats at the time (see amendment 23). Feat uses remaining: no `feat.2da` row has a `usesperday` value in K1. An ordinary cast of a power neither known nor held.
- **By the evidence, no build.** AI styles are stored only and no engine rule reads them (the creature value is already saved).
- **Tests.** `tests/ai.rs`: `a_feat_used_on_the_user_is_no_attack_and_no_combat`, `a_feat_used_on_a_friend_is_no_attack`, `a_feat_of_any_kind_used_on_someone_else_is_a_plain_attack`. `tests/powers.rs`: `a_spell_event_sets_the_current_spell_and_stamps_its_script`, `an_empty_current_spell_is_not_written`, and the updated `a_cast_at_an_object_is_paid_when_it_starts_and_runs_the_impact_script`. `tests/item_talents.rs`: `an_item_activation_stamps_the_row_its_property_names`.

## Amendment 23 (2026-11-08): Jedi deflection of blaster bolts

- **Status:** Accepted (2026-11-08). Protocol v39 and the save format are unchanged.
- **The step** (`combat/resolve.rs`). After the attacker's d20 and before the Defence, the threat and the confirmation, an eligible defender rolls `d20 + chain bonus + base attack bonus of its classes + item deflection` against `attacker d20 + attack bonus`; a tie is the defender's. A success ends the attack. A natural 20 only adds 20. The roll is drawn only for an eligible defender, so every other attack draws what it drew.
- **Eligibility** (`effects/deflect.rs`). A ranged attack, one of the three Jedi Defense feats, not helpless and above 0 hit points, a lightsaber in either hand, not casting a lightsaber throw, and facing: the two creatures' orientations at least a quarter turn apart. The facing is of the attacker's orientation, not its direction from the defender, as a behaviour description gives it.
- **The chain**. 0, 3 or 6, the highest held.
- **Effects**. An item's blaster deflection adds its value to the roll, a decrease with the same sign. A script's adds 0. The old per-cent chance is gone. An item is told from a script by its grant record.
- **Assured deflection**. Needs the same eligibility, and replaces the roll. Without a saber, feat or facing it now does nothing; before, it stopped every ranged attack.
- **Not built.** The conversion of a Defence miss to a parry changes no outcome and no damage. Presentation stays with the frontend's reaction table, which already picks a parry on a miss for a defender holding a blade. The two success results (parried, returned) are one result: what a returned bolt does is left open, so neither deals damage.
- **Open.** Where a returned bolt goes; deflection of script touch attacks. The attacker's facing is taken from its entity.
- **Tests.** `combat::resolve::tests` (the deflection tests), `effects::deflect::tests`, `tests/deflection.rs`, `item_properties.rs`; `mechanics_67a.rs` changed; the deflection-chance test in `mechanics_69c.rs` removed with the rule.

## Amendment 24 (2026-11-09): item powers follow their upgrades; a special-list talent casts the special way

**Status:** accepted; provisional where the evidence is.

- **Upgrades.** An item contributes one talent for each activation property that is ungated or whose upgrade is installed. The item data has no separate usable flag. A use by row finds the matching property among those. The player's own item use still takes the first eligible property, because the command cannot name one.
- **Special-list talents.** A talent the selector took from the special-ability list records that, as an extra argument of the talent value, and casts by the special path even when a class list also has the power: no adjusted Force-point gate, the special deduction. A row-only talent with no source at no Force points stays refused. The amount deducted is not measured.
- **Not changed.** The fallback cast when no item is found.

## Amendment 25 (2026-11-10): a creature on the player's side that is not in the party is hit like a companion

**Status:** accepted; provisional (the original's answer for a hit but idle creature is not measured).

- **Change.** `GetAttackTarget(o)` for a creature in combat with no attack action of its own answers its last target (alive and seen), never its attacker, for a non-leader party member (amendments 7 and 10) **and now also for a non-leader creature the leader is not hostile to** (faction relations only). A creature the leader is hostile to, and the leader, keep the KotOR.js fallback (the last attacker).
- **Why.** Staged fights give a would-be companion the companion AI (the generic AI's henchman branch from its attacked hook). That branch fights back only when `GetAttemptedAttackTarget`, `GetAttemptedSpellTarget` and `GetAttackTarget(OBJECT_SELF)` are all invalid. With the fallback the third answered the creature hitting it, so the AI read itself as engaged and never attacked. A scripted scene with a would-be companion stalled in two of three fight variants: no beast died, so the death script that resumes the paused conversation never ran. It passed only when the creature's perception pass happened to see the player engaged.
- **Test.** `crates/cotoroid-core/tests/party_side.rs`: `a_creature_on_the_players_side_outside_the_party_is_hit_like_a_companion_adr22_a25` (synthetic); `a_creature_that_is_not_a_companion_still_answers_with_its_attacker_adr22_a7` unchanged.
- **Open.** Whether `GetSpellTarget` should stop answering the last cast for ever, which also fed the perception path here; left as the spec says.

## Amendment 26 (2026-11-11): a power talent with no item is cast without being known

**Status:** accepted.

- **Evidence.** A behaviour description observed the fallback of a use request that finds no item: an ordinary cast of the row that proceeds even when the power is unknown, pays the cost and is refused when the caster cannot afford it. It also observed that a selector-supplied power on both the special list and a class list deducts nothing; amendment 24 already casts it the special way, at no cost.
- **Decision.** The talent path's ordinary cast carries a new `CastFlags::unlearned` flag: the admission skips the known-power check and keeps both Force-point checks and the debit. Script casts (`ActionCastSpellAt*`) still need the power to be known. The flag is left out of a save while `false`, so existing saves are unchanged.
- **Test.** `a_row_talent_with_no_item_casts_an_unknown_power_it_can_afford` (`crates/cotoroid-core/tests/item_talents.rs`).
- **Hashes.** A run where the AI uses a power talent its creature does not know changes. No long scripted run was repeated.

## Amendment 27 (2026-11-12): the game difficulty scales the damage the party takes

- **Evidence** (a behaviour description). The original's difficulty option changes only the damage an **active-party** creature receives. Easy halves it, Difficult multiplies it by 1.5, both rounded down (5 becomes 2 or 7); Normal leaves it. Creatures outside the party take damage unchanged at every setting. Enemy hit points and attack rolls do not change. The adjustment is made on the damage sum after mitigation and before temporary hit points absorb it. A missing configuration means Normal.
- **Decision.** `World::difficulty_adjusted` in `combat/damage.rs` (`apply_damage_parts`, which every ordinary damage route uses: melee, ranged, `EffectDamage`, poison and other damage over time, cutscene hits) applies `floor(amount × per-mille / 1000)` in integers when the target is in the party (`control.in_party`) and the setting is not Normal. The per-mille comes from `difficultyopt.2da` column `multiplier`, rows 0 Easy, 1 Normal, 2 Difficult (`cotoroid_rules::DifficultyOptions`, read leniently; a missing table, row or bad cell is 1,000). Direct hit-point changes are not damage and are not scaled. `Damaged.amount` is the scaled value; `damage_by_type` keeps the mitigated values. Counter `damage_difficulty_adjusted`.
- **The setting.** ADR-0017 amendment (2026-11-12): `CoreCommand::SetDifficulty`, `WorldSnapshot.difficulty`, the saved `World.difficulty`.
- **Provisional.** A hit of 1 on Easy floors to 0 (unspecified). Damage-source exceptions are unspecified; none is made.
- **Tests.** `crates/cotoroid-core/tests/difficulty.rs` (13 tests, `*_diff001_r101` to `*_r103` and the command and save tests); `cotoroid-rules` `tables::difficulty` unit tests; `cotoroid-protocol` `set_difficulty_json_round_trip_and_names`.
- **Hashes.** None at Normal. Scripted runs use Normal and were **not** re-run.

## Amendment 28 (2026-11-15): the alternate profiles follow appearance category 3; non-humanoid tables; per-shot hand masks

- **Status:** Accepted (2026-11-15; provisional). No protocol or save-version change. **Supersedes the alternate-profile rule of amendment 15** (the alternate branch chosen by racial type 3).
- **Alternate branch.** Selected by appearance category 3 (the droid archetype). The local `appearance.2da` has no column that holds 3, so the group is a row list, `ALTERNATE_APPEARANCES` = rows 1 and 3 (the two rows that share one droid model); this is our reading. The table 3-P1..3-H4 is complete. `ALTERNATE_RACIAL_TYPE` is removed.
- **H3** is two shots at 1000 and 1067 ms.
- **Non-humanoids.** A shooter whose appearance `modeltype` is S or L takes its own table (`NON_HUMANOID_PROFILES`, ten appearance rows, suffixes 1 to 3). A suffix with no row takes the appearance's suffix-1 profile (ours); one with no table fires the single fallback shot.
- **Hand masks.** A shot's mask attributes the landed damage to the main or off-hand weapon (damage power and on-hit properties); the roll's dice and typed parts stay with the rolling hand. Saved fields `RoundState.shot_off_hand`, `PendingHit.shot_off_hand`, `Job::RangedDamage.shot_off_hand`, each omitted when empty. Muzzle attachment by hand is amendment 29.
- **Hashes.** Outcome change for the shooters named above; no long scripted run was repeated.

## Amendment 29 (2026-11-16): the frontend is told each shot's hand

- `AttackResolved` and `CutsceneAttack` carry `shot_hands: Vec<bool>` beside `shots` (`true` = off hand), from the profile's mask, the same values that attribute the damage (amendment 28). Empty, and omitted from the wire form, when the profile has no mask.
- Added within protocol v39 without a bump (as the `attack` field was before it): the field is additive and defaulted, no save holds events, and older shapes read without it.
- The frontend starts the bolt at the shot's weapon `bullethook`, else the creature model's `lbullet` (off hand) or `rbullet` (droids and turrets); an event without the field keeps the earlier alternating guess.

## Amendment 30 (2026-11-16): a body does not walk

- **Finding.** In play, bodies of guards slid along the floor and up stairs after death and kept going. Death clears the queue (decision 7), but a script may queue a move on the body afterwards (an `AssignCommand` from an alarm, a shout answered, a `DelayCommand` already scheduled), and the action phase ran it: the body walked its path in the die pose. A forced move that timed out placed the body at its goal.
- **Rule (ours; the reference engines skip a dead creature's actions or never send it walking).** A `MoveTo` (`ActionMoveTo…`, `ActionForceMoveTo…`) or `MoveAway` at the front of a dead creature's queue ends at once without moving it and without a forced placement. The movement phase never moves a dead creature: whatever set its path, its locomotion becomes idle. Jumps (`ActionJumpTo…`), animations and `DoCommand` on a body are unchanged.
- **Contract.** No protocol, save-schema or fingerprint change.

## Amendment 31 (2026-11-17): a member's player orders stay pending after the lead moves on

- **Finding.** `GetUserActionsPending()` was true only for the party leader with a non-empty queue, because the queue did not mark who queued an action. The generic AI script guards its own `ClearAllActions()` with that routine, so a power the player ordered for a member was cleared as soon as the lead moved to another member: in long fights a healer's queued Heal was cancelled 13 times on handing the lead back, and a driver had to wait for each cast to end before switching, so the party cast one power at a time. In the original a member keeps the orders the player gave it while the player commands another.
- **Rule.** A queued action carries a `user` mark: set on every action a frontend command (`Interact`, `Attack`, `ModeAttack`, `UseItem`, `UseItemAt`, `CastPower`, `UseSkill` and the trap, security and bash commands) queues on its actor, that is the actor's actions numbered from the command's own action id on; never set by a script. `GetUserActionsPending()` is true when `OBJECT_SELF` has a marked action on its queue, or is the leader with any action on its queue (the old rule, kept: the leader's queue is the player's). The mark goes when the action leaves the queue.
- **Contract.** Save schema: `QueuedAction.user`, left out while `false`, so a save written before reads unchanged and one with no marked action writes byte for byte as before; no protocol bump. No fingerprint change.

## Amendment 32 (2026-11-17): Critical Strike and Sniper Shot stun on the first hit

- **Rule.** The first resolved attack of a Critical Strike or Sniper Shot round that lands asks a creature target, not immune to stun, for a Fortitude save against the attacker's total level plus Strength (Critical Strike) or Intelligence (Sniper Shot) modifier, no +10. A failure stuns it for 6 s (360 ticks). Details and the provisional points: `specs/combat.md` section 13, "Mode stun".
- **Where.** Melee: the round's first pending hit is tagged (`rounds::stun_mode`) and the save follows `land_hit`. Ranged: `Job::RangedDamage.mode_stun`, set for the round's first shot only, carried to `ranged_damage_arrives`.
- **Not built:** the defence cost as a 3 s effect requested on the first attack, stacking on repeated requests. Ours, a penalty for the live round, plays the same in back-to-back rounds.
- **Contract.** `Job::RangedDamage.mode_stun` and the three new counters are left out while empty, so no protocol, save-schema or fingerprint change. Outcomes change in any fight that uses these modes.

## Amendment 33 (2026-12-12): the round clock is the creature's

- **Finding.** The generic AI clears its actions and orders its attack again whenever it sees, hears or is told something new. Each new attack action started a round at once, so in the first seconds of a fight, when every creature is told about every other, one creature began up to four rounds in the time of one. In two fights on a KotOR II planet surface, 13 of 148 and 15 of 96 rounds started early, almost all of them in the opening seconds. A shot that had left its weapon still landed, so this was damage, not only display.
- **Rule.** A round cut by a cleared queue (`ClearAllActions`, a `MoveIntent`, an engine clear) still paces the actor: its next round, and a cast that is not instant, wait for the tick after the cut round's last one. This is the gate of ADR-0047 section 3 (`CombatState::next_round_at`), now also set when a round is cut. What the cut round had not yet discharged is lost, as before. `CancelCombat` resets the clock.
- **Evidence.** PROVISIONAL. A behaviour description (medium confidence) names a round timer of the creature that `CancelCombat` resets, beside the request to clear its actions, and gives a personal round of 3000 ms. KotOR.js keeps the round on the creature, and clearing its actions leaves it running.
- **Not changed.** The end-of-round script that clears and attacks again keeps its 180-tick pace: its round is over when it runs. A cut **cast** does not set the clock.
- **Contract.** `next_round_at` is already saved; the new counter `rounds_cut` is left out while zero. No protocol, save-schema or fingerprint change. Outcomes change in every fight where content clears actions.

## Amendment 34 (2026-12-12): a hook run reads the attacker it was started for

- **Finding.** A hook queued by an attack runs after every attack of the tick has started. The last attacker and damager are one record per target, so with two attackers on one tick both runs read the second. A scripted barrier asks whether its last attacker is one particular party member; the party struck together every round and the answer was always the other.
- **Rule.** The job carries who struck whom (`EventData::assault`). `GetLastAttacker(o)`, `GetLastDamager()` and `GetLastHostileActor(o)` answer with it when `o` is the target, in the hook's run and the runs that inherit its event data. Otherwise they read the record. The filters of `GetLastHostileActor` still apply.
- **Evidence.** PROVISIONAL: inferred from content that cannot work otherwise. Whether the original runs the hook before the next attack or stores the attacker with the event is not known; both give this answer.
- **Not changed.** The damage amounts (`GetTotalDamageDealt`, `GetDamageDealtByType`) are still the later blow's.
- **Contract.** The field is left out while empty: no protocol or save-schema change.

## Amendment 35 (2026-12-13): a cut Force power still takes its round

- **Status:** Accepted. No protocol or save-schema change.
- **Rule.** Both games. When a Force power already begun is cut off (a cleared queue, a new order), the creature's next attack or power waits for the end of the cut one's round, as after a cut attack (amendment 33). Before, it could act at once.
- **Confirmed.** Amendment 33's delay after a cut attack, in both games, whatever the next target is.
- **Provisional.** A combat item is treated the same. KotOR II's rule for items is not known.
- **Tests.** `combat_orders::a_cleared_cast_still_paces_the_next_action`.

## Amendment 36 (2026-12-18): a damaged run reads the later blow's attacker; the last weapon follows each strike in KotOR II

- **Status:** Accepted (2026-12-17). No protocol or save-schema change. Replaces amendment 34's rule for `GetLastDamager` and its "Not changed" line on damage amounts.
- **Last damager.** The victim's damage records are updated when a blow lands and the damaged scripts run afterwards. So when two blows land in the same moment, both runs of `OnDamaged` read the later blow's attacker through `GetLastDamager()`, and the damage totals (`GetTotalDamageDealt`, `GetDamageDealtByType`, already the later blow's) agree with it. `GetLastDamager` now always reads the record. `GetLastAttacker(o)` and `GetLastHostileActor(o)` keep amendment 34's per-run attacker. Evidence: a behaviour description for each game (KotOR I medium, KotOR II low). Not built: the description calls the total cumulative across blows applied before a run; where that total starts over is not stated, so it stays the later blow's.
- **Last weapon.** `GameTraits::last_weapon_per_strike`. KotOR II (true, medium confidence): `GetLastWeaponUsed` is replaced at each delivered strike (melee `land_hit`, ranged shot arrival) with the weapon in that strike's hand, none for an unarmed strike; main-hand strikes land first, so after a two-weapon round it is the off-hand weapon. It is no longer set at the start of a round. KotOR I (false): unchanged, the main-hand weapon once per round at its start; not checked there.
- **Tests.** `combat::two_blows_on_one_tick_leave_the_later_attacker_as_the_last_damager_of_both_runs`, `combat::in_kotor_ii_the_last_weapon_after_a_two_weapon_round_is_the_off_hand_weapon`, `combat::in_kotor_i_the_last_weapon_after_a_two_weapon_round_stays_the_main_hand_weapon`.

## Amendment 37 (2026-12-18): a successful deflection is parried or deflected

- **Rule.** KotOR I, a behaviour description (high confidence for the roll, medium for the assured form). A successful deflection roll (amendment 23) answers `GetLastAttackResult` with `ATTACK_RESULT_PARRIED` (8) when the deflection total is the attack's d20 plus bonus up to 5 above it, and `ATTACK_RESULT_DEFLECTED` (9) when it is 6 or more above. An assured deflection (`EffectAssuredDeflection`) gives parried (8) for a return parameter of 0 and deflected (9) for any other. `AttackResultKind` gains `Parried` and `Deflected`; `combat::resolve::Resolution::deflected_hard` and `AttackEffects::deflected_hard` carry the band. Either way the attack misses and no roll after the deflection is drawn, as before. Replaces the one "success" of amendment 23.
- **Not changed (replaced by amendment 42).** A deflected (9) bolt damages the attacker in the original, with no magnitude given; nothing is dealt (amendment 23, asked in research). The result codes are the whole change. KotOR II: the description covers KotOR I only; the code is the same, as the effect and its result codes are the same.
- **Tests.** `combat::resolve::a_deflection_is_parried_up_to_five_over_the_difficulty_and_deflected_from_six`, `combat::resolve::an_assured_deflection_is_parried_or_deflected_by_its_parameter`, `deflection::assured_deflection_is_parried_for_a_zero_parameter_and_deflected_otherwise`.

## Amendment 38 (2026-12-18): the listen pattern language

- **Status:** Accepted (2026-12-18). No protocol or save-schema change.
- **Evidence.** A behaviour description of KotOR I (low confidence, unverified): a pattern is compiled before use; parentheses group, a bar separates alternatives, a double star matches any text, a star followed by one of five letters selects a character class, a star followed by anything else makes the pattern invalid. Whether a match must cover the whole string and whether case matters are not known.
- **Rule.** Both games. `ai::pattern_matches` parses the pattern into groups, alternatives and elements and matches the whole text, case-sensitively (as the double-star matcher always did). `**` is any run, possibly empty. A star and `w`, `d`, `a`, `n` or `p` is one or more whitespace, digit, alphabetic, alphanumeric or punctuation characters (ASCII). A star at the end or before any other character, an unmatched parenthesis and nesting past 64 levels make the pattern invalid: it matches nothing. Matching is a set walk over text positions, so a pattern cannot take exponential time.
- **Provisional.** The answer does not name the five letters. They are the ones of the public documentation of the same routine in the earlier game of the engine family; the exact character sets are a choice.
- **Not changed.** Storage and delivery (patterns per creature, first match, `GetListenPatternNumber`) stay as built; whole-string and case rules stay as before.
- **Tests.** `ai::tests::patterns_take_alternatives_groups_and_classes`, `::a_malformed_pattern_matches_nothing`, `::a_nested_group_pattern_stays_fast_on_a_long_text`; proptests `ai::props::patterns_agree_with_the_reference_matcher`, `::any_pattern_and_text_are_answered_without_a_panic`, `::a_plain_text_pattern_inside_a_group_matches_itself`.

## Amendment 39 (2026-12-19): KotOR II's attack round

- **Status:** Accepted (2026-12-19). No protocol or save-schema change. KotOR I is unchanged: every number below is a field of `GameTraits::combat` (`specs/games.md`).
- **Strength in melee damage.** KotOR II: an off-hand hit, the other end of a double weapon included, takes half a positive Strength modifier (measured in original saves); a two-handed or double weapon with nothing else in the off hand takes one and a half times a positive one (measured there too). Fractions are dropped, a penalty counts whole, and the attack roll is untouched. KotOR I: whole in either hand (measured in original saves), which confirms amendment 13.
- **Modes.** Flurry: attack -4, -2, 0 and defence -2, -1, 0. Power Attack and Power Blast: +3, +7, +12 damage and one more critical multiplier at every rank, on top of a lightsaber form's. The other modes are the same in both games.
- **Power knockdown.** A confirmed critical on the first resolved attack of a Power Attack or Power Blast round asks a Fortitude save against total level plus twice Strength or Dexterity; a failure pushes the target for 0.1 s. The critical is read from the round's recorded result (`Combatant::last_result`), so nothing new is saved. Medium confidence. The feat descriptions speak of being knocked back, so it is the push of `EffectForcePushed` with its ordinary throw; the distance is **provisional**.
- **Two weapons.** Superior Two-Weapon Fighting I to III add +1, +2, +2 to the main hand's attacks and 0, 0, +1 to the off hand's.
- **Extra attacks.** Effects give at most 2 extra main-hand attacks a round (medium confidence). A mode's own is outside the limit. So is Juyo's, **provisionally**.
- **Attack roll.** The main character's Charisma modifier helps the other party members; dual strike gives a member +2, +4, +6 against an enemy another member attacks; targeting gives +1 per tier to ranged attacks. Seen in the message logs of original saves and stated by the feats' descriptions. **Provisional:** a negative Charisma modifier adds nothing, a main character set aside gives nothing, and a member "attacks" what the attack at the front of its queue is on.
- **Not built.** The eligible weapon properties that ease Rapid Shot and add to Sniper Shot are not identified.
- **Tests.** `combat_rounds::in_kotor_two_*`, `combat_rounds::superior_two_weapon_fighting_eases_the_hands_by_its_highest_rank`, `combat_rounds::an_ordinary_power_hit_a_passed_save_and_an_immune_target_give_no_knockdown`, `party_tactics::in_kotor_two_*`, `item_properties::in_kotor_two_the_strength_in_a_weapons_total_follows_its_grip`, unit tests in `combat/rounds.rs`.

## Amendment 40 (2026-12-19): KotOR II weighs the weapon and the feats of a deflection

- **Status:** Accepted, KotOR II only (`GameTraits::deflection_weighs_weapon_and_feats`); KotOR I keeps amendments 23 and 37. No protocol or save-schema change.
- **Evidence.** The two feat terms are measured in the message logs of original saves and stand in the feats' own descriptions. The energy gate and the sign of a decrease are a behaviour description (medium confidence).
- **The weapon.** Only a bolt whose weapon does energy damage (`DAMAGE_TYPE_BLASTER`) can be deflected, by the roll or by an assured deflection. The weapon of each attack decides, so one hand's shot may be deflected and the other's not. Ion, sonic and disruptor weapons go through.
- **The roll.** An item's deflection decrease subtracts, where KotOR I adds it. The weapon master's Deflect feat adds half the levels of that class, rounded up. The shooter's highest tier of Precise Shot subtracts 2, 4, 6, 8 or 10.
- **Not changed.** A script's deflection effect still adds nothing in both games.
- **Left out.** Two more feats said to allow a deflection without a lightsaber, and the bonus of one of them: the rows named do not fit the game's feat table.
- **Tests.** `combat::resolve::only_a_bolt_of_the_named_damage_type_is_deflected`, `deflection::kotor_two_deflects_only_the_bolt_of_an_energy_weapon`, `::kotor_two_adds_the_weapon_masters_feat_by_the_levels_of_the_class`, `::kotor_two_the_shooters_highest_precise_shot_comes_off_the_deflection`, `item_properties::a_decrease_deflection_property_adds_its_value_like_an_increase`.

## Amendment 41 (2026-12-19): the listen pattern language, as described

- **Status:** Accepted. Supersedes the assumed parts of amendment 38 (the class letters, their lengths, case, and the empty pattern). No protocol or save-schema change: patterns are stored as strings.
- **Evidence.** A behaviour description of both games (medium confidence, provisional, unverified).
- **Rule.** Both games. `ai::pattern_matches` folds the ASCII capitals of the pattern and of the spoken text to lower case before compiling and matching, so matching is case-blind and `*A` is `*a`. Parentheses group, a bar separates alternatives, `**` is any run (possibly none). The classes are `*a` one ASCII letter, `*n` one ASCII digit, `*p` one of `.` `?` `!`, `*w` one space (not tabs or newlines): each is exactly one character and fails at the end of the text. `*d`, `*s`, any other letter, a star at the end and a star before any other character make the pattern invalid. An unmatched parenthesis is invalid, and so is a bar with no element before it in its group (an empty alternative after another element is allowed). The whole text has to match. An empty pattern matches nothing, not even an empty text. A backslash is an ordinary character. Nesting past 64 levels stays invalid (ours); matching stays a set walk, so no pattern takes exponential time.
- **Not changed.** The talk and shout ranges (amendment 38's note and the earlier decision). Storage and delivery as built: patterns are kept per creature keyed by their text, the first match in insertion order wins.
- **Left out.** An existing slot overwritten with an empty pattern matches only the empty text; ours keeps patterns keyed by text, so that case does not arise.
- **Tests.** `ai::tests::patterns_take_alternatives_groups_and_classes`, `::a_class_stands_for_one_character_of_its_kind`, `::letter_case_is_folded_on_both_sides_and_capital_classes_fold_too`, `::digits_and_other_class_letters_that_are_not_in_the_table_are_invalid`, `::a_bar_with_nothing_before_it_in_its_group_is_invalid`, `::an_empty_pattern_matches_nothing_even_an_empty_text`, `::the_whole_text_has_to_match`, `::a_malformed_pattern_matches_nothing`; proptest `ai::props::patterns_agree_with_the_reference_matcher` (now with classes and case).

## Amendment 42 (2026-12-19): a deflected bolt hurts its shooter

- **Status:** Accepted, both games. No protocol change. Replaces "Not changed" of amendment 37. Two new scheduler jobs (below); an older save simply holds neither, so the save schema version stays.
- **Evidence.** A behaviour description of both games (medium confidence). That the returned damage is what the defender's own protections left is also measured in the message logs of original saves.
- **Rule.** A deflected (9) bolt goes back to its shooter; a parried (8) one still does nothing. The bolt does what an ordinary, non-critical hit would have done to the defender: the weapon's dice with the attack's bonuses, at least 1, less the defender's immunity, resistance (shields and Toughness included) and reduction; 0 for a plot defender, or one with the minimum-one flag at 1 hit point when a party member shot. The shooter's own immunity and resistance cut what arrives, its damage reduction does not; then difficulty, temporary hit points and its plot and minimum-one flags count as for any damage. All of it is of the weapon's damage type. It always hits and is never sent back again.
- **Timing.** It arrives one flight after it met the defender, so after twice the one-way flight. The shot belongs to its round until it leaves the barrel, as in amendment 15; after that nothing the shooter does calls it back. A shooter dead or gone when it arrives takes nothing.
- **Who did it.** The shooter counts as its own last damager and, if it dies, its own killer. Its last hostile actor is cleared and its last attacker stays. Its damaged script runs, with no attacker of its own. The defender is told of the attack as before, and the weapon's on-hit properties are tried on the defender when the bolt meets it.
- **Dice.** The damage is rolled after everything else of that attack and only for a deflected result, so a fight without one draws what it drew before.
- **Save.** `Job::DeflectedBolt` (until the bolt meets the defender) and `Job::ReturnedBolt` (the way back) are saved with the queue like the other shots in flight. They are written only while such a bolt is in the air. An older build cannot read a save made at that moment.
- **Provisional (Cotoroid choices).** The defender's shields and other limited protections are read and not used up, the shooter's are used up as by any hit. A defender dead or gone before the bolt reaches it sends nothing back. A bolt with nothing left is dropped without an event. A foe killed by its own bolt pays the experience of any other death of a foe.
- **Not built.** The original starts a round of the shooter against itself when the damage finds it outside one; a shooter here is in combat from its shot and nothing is started. The frontend does not know which deflected shots return: the drawn bolt glances off to the side as before, and the damage number and the hit points change at the arrival.
- **Tests.** `combat::resolve::only_a_deflected_bolt_rolls_damage_to_send_back_and_never_a_critical_one`, and `tests/returned_bolt.rs`.

## Amendment 43 (2026-12-20): what the target and the distance add to an attack

- **Status:** Accepted. No save-schema change. One optional event field, `AttackResolved::bolt_returns`, left out when false, part of protocol 53.
- **Evidence.** The bonuses and their sizes are measured in the message logs of original saves, in every one of the rolls that name them (KotOR I and KotOR II), and the KotOR II feats' own descriptions give the same numbers. The distance, and that difficulty, level and party membership play no part, are a behaviour description (medium confidence).
- **Melee against a ranged weapon** (`CombatTraits::melee_on_ranged_attack`). A melee attack, unarmed included, on a creature with a ranged weapon in its right hand adds 10 in KotOR I. In KotOR II it adds 6, less 2 for each of Close Combat and Improved Close Combat the target holds. The target's off hand and whether it fights back do not matter.
- **A shot at close range** (`close_ranged_attack`, `CLOSE_RANGE_MM`). A ranged attack on a creature 5 m away or less, centre to centre with height counted, adds 10 in KotOR I. In KotOR II it adds nothing by itself and 1 for each of the two feats the shooter holds.
- **Both** count for the player, companions and enemies alike, for each attack by the weapon of its own hand, and are read when the round starts. The hit chances a player is shown and the party tactician's estimates include them.
- **Changes to amendment 39 (KotOR II).** A negative Charisma modifier of the main character now lowers the companions' attack rolls. The dual strike feats also count an enemy that another member attacked last, however long ago. Superior Weapon Focus: Lightsaber adds 1, 2 or 3 with a lightsaber (`superior_saber_focus`; measured). That Juyo's attack is outside the limit of two extra attacks is no longer provisional.
- **The drawn bolt** (amendment 42). A bolt that will hurt its shooter is now drawn flying back to it. The event says which: `bolt_returns`.
- **Left out (KotOR II).** The targeting tiers past the eighth and two further lines of feats that a description names are unused rows of the game's table. The weapon master's Inner Strength is described as a bonus to hit, but the feat's own text says it lowers the damage taken.
- **Tests.** `party_tactics::a_melee_attack_on_a_creature_with_a_ranged_weapon_hits_more_easily`, `::a_shot_from_within_five_metres_hits_more_easily`, `::in_kotor_two_dual_strike_also_counts_what_another_member_attacked_last`, `::in_kotor_two_the_players_charisma_helps_the_other_members_attacks`, `item_properties::in_kotor_two_superior_focus_adds_its_rank_with_a_lightsaber_only`, `returned_bolt::the_attack_says_whether_its_bolt_comes_back`, and the returned bolt in `combat_fx_smoke.gd`.

## Amendment 44 (2026-12-20): what a returned bolt uses up, scripted deflection in KotOR II, and doubled bars in listen patterns

- **Status:** Accepted. No protocol or save-schema change: a bolt in the air keeps its fields, and its parts become one once the defender's protections have cut it.
- **Evidence.** A behaviour description (medium confidence, provisional, unverified).
- **Returned bolts (both games; replaces two provisional choices of amendment 42).** The defender's shields and other limited protections are used up by what they take off a bolt it sends back, as by a hit. This is settled as the bolt leaves the barrel, so a defender who dies before the bolt arrives still sends it back. The weapon's on-hit properties are tried only on a defender who is alive when it arrives.
- **Deflection effects (KotOR II; replaces "Not changed" of amendment 40).** A deflection increase or decrease counts in the roll whoever applied it, a script's as well as an item's. KotOR I still reads only an item's.
- **Listen patterns (both games; amends amendment 41).** A bar needs an element right before it in its alternative: `a||b` is invalid, like `|a`. A bar at the end (`a|`) stays allowed, which the description does not mention.
- **Not built.** Two feats are said to let a KotOR II creature without a lightsaber deflect bolts. Their rows are unused entries of the installed feat table, so no creature has them.
- **Tests.** `returned_bolt::the_defenders_protections_cut_the_bolt_and_are_used_up_by_it`, `::a_defender_dead_before_the_bolt_arrives_still_sends_it_back`, `deflection::a_scripts_blaster_deflection_counts_in_kotor_two_only`, `ai::tests::a_bar_with_nothing_before_it_in_its_group_is_invalid`.

## Amendment 45 (2026-12-20, measured in original saves): KotOR II's damage feats and bare hands

- **Status:** Accepted, KotOR II only. No protocol or save-schema change.
- **Evidence.** The feats' own descriptions, and the itemised combat messages that original saves keep.
- **Damage feats** (`CombatTraits::prestige_damage_feats`). Increase Melee Damage adds 2, 4 or 6 to a melee or unarmed hit, Increase Combat Damage the same to a hit with any weapon. A critical hit multiplies them. The first is measured in several hundred hits; the second follows its text.
- **Bare hands** (`CombatTraits::unarmed_feats`). Unarmed Specialist adds a four-sided die a tier, up to eight, and Echani Strike one a tier, up to three, beside them. The recorded hits lie in exactly that range. A critical multiplies them (a behaviour description, medium confidence).
- **Echani Strike's knockdown.** When the first attack of a round with bare hands lands, a chance of 10, 15 or 20 per cent asks for a Fortitude save against 15 plus the attacker's total level; a failed save knocks the target down as a power mode does. Recorded fights show knockdowns on ordinary unarmed hits, and the feat's text says so too. **Provisional:** a later hit of a round whose first attack missed does not try.
- **Not built.** A bonus to hit of 1 and 2 at high alignment, said to come from two feats of the weapon master: characters who hold both made many recorded attacks without it. The penalty said to come from Dark Side Corruption is from the same passage, and neither the feat's text nor any recorded fight shows it.
- **Tests.** `combat_rounds::in_kotor_two_the_prestige_damage_feats_add_two_a_rank_and_a_critical_multiplies_them`, `::in_kotor_two_the_unarmed_feats_add_a_die_a_tier_to_bare_hands`, `::in_kotor_two_echani_strike_knocks_down_at_its_chance_on_a_failed_save`.

## Amendment 46 (2026-12-20): a talk carries further than a shout

- **Status:** Accepted, both games. Reverses the deliberate deviation of amendment 17. No protocol or save-schema change.
- **Evidence.** Seen in play of KotOR I: talk reaches 1,000 m, shout 250 m and whisper 3 m. KotOR II holds the same values and has not been seen in play.
- **Decision.** `SPEECH_TALK_RANGE_MM` is 1,000 m and `SPEECH_SHOUT_RANGE_MM` 250 m. The silent volumes, which the games' scripts use most, keep their ranges.
- **Tests.** `ai_routines::tests::a_talk_reaches_further_than_a_shout`, `::the_player_is_shown_text_by_volume`.

## Amendment 47 (2027-01-02): two power lines help while they are only known

- **Status:** Accepted, KotOR II. No protocol or save-schema change.
- **Evidence.** Play of KotOR II: the combat messages list the power by name, with 1 for the third tier and 2 for the sixth, though it was not cast. The alignment limits are a behaviour description.
- **Decision** (`CombatTraits::standing_attack_powers`, `World::push_standing_powers`). When a member of the active party at alignment 60 or above knows Inspire Followers III or VI, every attack of the party gains 1 or 2. When one at 40 or below knows Crush Opposition III or VI, attacks of others on the party lose as much, with the main hand only. The best alone counts, and it adds to what a cast gives.
- **Provisional.** That the bonus covers the off hand, and that any member will do and not the main character alone.
- **Test.** `party_tactics::in_kotor_two_knowing_inspire_followers_or_crush_opposition_changes_attack_rolls`.
