<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Combat: `Attack`, rounds, rolls, damage and death

Implementation: `crates/cotoroid-core/src/combat/` (`mod.rs`: the command, the action, rounds, the "last" records; `resolve.rs`: the roll; `dice.rs`: the dice stream; `weapon.rs`: the weapon input; `damage.rs`: damage and death; `hostility.rs`: the stand-in), `crates/cotoroid-core/src/script/combat_routines.rs` (routines), `world.rs` (phase 1 and `World::apply`), `script/actions.rs` (phase 2 dispatch), `interact/mod.rs` (the shared approach, `Affordances`), `script/install.rs` (hook labels), `module.rs` (the rules handle, the player's animations).
Decision: ADR-0022 (protocol v8, shared with ADR-0023). Builds on ADR-0012, ADR-0013, ADR-0014, ADR-0015 (decision 3), ADR-0016, ADR-0018, ADR-0019, ADR-0020.
Tests: `crates/cotoroid-core/tests/combat.rs`, `combat_props.rs`; `ai.rs` (section 11); unit tests in `combat/*.rs`; `crates/cotoroid-protocol` (v8 round trip, paused table); `crates/cotoroid-rules` (dice streams, `hit_points_from_dice`); `crates/cotoroid-godot/tests/attack_adapters.rs` (two adapters, CLI = Godot).
CLI: `cotoroid-cli module run <m> --attack TICK:ATTACKER:TARGET[:append] [--combat-trace]`. Godot: a left click on an entity whose affordance default action is `Attack`; `module_smoke.gd --attack=T:INDEX[:append]`.

Provisional choices are named in the sections below; this file keeps no list of its own.

## 1. References

Read at the commits of `docs/UPSTREAM.md` (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`). No code was ported.

| Question | reone | KotOR.js | xoreos | Cotoroid |
|---|---|---|---|---|
| Round length | 3 s (`kRoundDuration`) | 3 s (`ROUND_LENGTH`) | 3 s (`kCombatRoundLength`) | 180 ticks |
| When the result is drawn | round start | round start (`calculateAttackDamage`) | no roll | round start |
| When damage lands | half the round | the attack animation's `Hit` event, else 0.5 s | round end | `hit` event, else 90 ticks |
| Action length | one round (`attack.action->complete()`) | one round (`COMPLETE` after starting it) | until the target is dead | until the target is dead; a script's attack ends after a round when a `DoCommand` is queued right behind it (ADR-0022 amendment 6) or its target cannot fall (plot, or `Min1HP` at 1 hit point; amendment 20) |
| Hit rule | nat 1 misses, nat 20 hits, `d20 + AB >= defence` | `d20 + AB > AC`, nat 20 hits | always hits | reone |
| Critical | threat range, confirmation `d20 + AB >= defence`, multiplier | threat test on the total, no confirmation, multiplier | none | reone |
| Unarmed damage | 1 (max(1, 0 dice)) | 1d4 bludgeoning | 1 + STR | 1d4 + STR, at least 1 |
| Weapon damage | dice, at least 1 | dice + bonuses (+STR for one weapon type) | dice + STR (melee) or DEX (ranged) | dice + STR in melee, at least 1 |
| Attack bonus | BAB + STR (melee) / DEX (ranged) − dual penalty | BAB + weapon bonus | — | reone; iteratives, the two-weapon penalties and modes (section 13) |
| Defence | 10 + DEX | 10 + class bonus + armour + DEX | — | 10 + DEX + class bonus |
| Melee reach | 2 m | 2 m (ranged 15 m) | 1 m | the gap between the bodies (0.6 m) plus the two body radii, never above 2 m; ranged 15 m; a ranged round also needs a clear line (section 12) |
| Min1HP | floor 1 | floor 1 | floor 1 | floor 1 |
| Plot | not checked | not checked | — | no hit points lost |
| Death | `die` animation, `OnDeath` | `clearAllActions`, `OnDeath`, `die` | `die`, `dead` | queue cleared, `OnDeath`, `die`; a body never walks: a move queued on it later ends where it lies (ADR-0022 amendment 30) |
| `OnDamaged` on the killing blow | — | no (`onDamaged` returns when dead) | — | no |
| `OnPhysicalAttacked` | — | at the round's start (`onAttacked`) | — | at the round's start |
| `OnEndCombatRound` | on the attacker at the round's end | on the owner at `endCombatRound` | — | on the attacker at the round's last tick |
| In combat | until 8 s after the round (`kDeactivateDelay`) | `combatState` | `_inCombat` | 8 s after the round |

Decision: a started attack is committed; queued attacks are cancelled by movement. A player's attack is committed to its swing, not to the whole round (ADR-0047, section 6).

## 2. The command

`CoreCommand::Attack { actor, target, queue }`, class `Interaction`. Checks in order, the first failure is the result: exists (`UnknownEntity`), party (`NotInParty`), leader (`NotLeader`), alive (`ActorDead`), commandable (`NotCommandable`), context (`WrongContext`: a conversation), locks (`InputLocked`); `NotMovable`; `UnsupportedCommand` (scripts off: no queues); `UnknownTarget`; `CannotAttack`: `SelfTarget`, `NotACreature` (doors and placeables are not bashed), `Dead`, `NotHostile`. Accepted: `Accepted { action: Some(id) }`; `Replace` clears the queue by the steer rule (a committed round is kept to its end and its end deferred), `Append` queues behind. A rejected attack changes nothing. Paused: both forms are admissible (ADR-0013 decision 6 amendment 2): `Replace` does while paused exactly what it does on the first unpaused tick, a committed round is kept to its end and the old attack ends with it (`a_replace_given_while_paused_in_a_round_is_deferred_like_an_unpaused_one`); `UseItem`, `CastPower`, `Security`, `Bash` and `Interact` are the same.

## 3. The action

See the module docs of `combat/mod.rs`. Without a round: target gone → `TargetGone`; dead → `TargetDead`; actor dead → `ActorDead`; a deferred steer → `Cancelled(Steer)` and the steer starts; a deferred replace → `Cancelled(Replaced)`; a player's attack during a conversation → `Cancelled(Conversation)`, or on a target no longer hostile → `NotHostile`; within reach → start a round; else the approach of `specs/interaction.md` section 4 (`World::approach_step`; the approach counter resets at every round).

A round of action `a` starting at tick `s`:

| Step | What happens |
|---|---|
| `s` | stop, face the target, resolve (section 4), `AnimationStarted` (the attack clip: a variant `a1`..`a5` of the first clip family the model has, random and never the one played last when the model has three or more clips of the family, ADR-0022 amendment 4; a family of two may repeat a swing, ADR-0036 amendment 5; length from the MDL, else 60 ticks, counted), `AttackResolved`, record the attacker and target, queue the target's `OnPhysicalAttacked`; with `h = 0` the damage lands here |
| `s + h` | the damage lands (section 5); a target dead or gone meanwhile drops it (counted) |
| `s + 179` | `CombatRoundEnded`, queue the attacker's `OnEndCombatRound`; then end (section 3's list) or keep the action |
| `s + 180` | the next round starts |

`h` is the first `hit` event (lowercased) of the attack animation in the attacker's model chain, `round_half_even(t * 60)`, clamped to 179; without one, 90, except for a **ranged** weapon: then the attack fires the discharge profile of its clip `b<w>a<k>` (`combat::ranged::DISCHARGE_PROFILES`: P1 for `b5a1` at 28 and 58 ticks, Q1 for `b6a1` at 14, 24, 50 and 60, R1 for `b7a1` at 12, 38 and 72, H1 for `b9a1` at 12, 16, 38, 42, 72 and 76; H3 for `b9a3` at 60 and 64; an alternate appearance (rows 1 and 3) takes the 3-table; else the wield's `a1` profile; else one shot at 30). The roll rides on one shot drawn with equal chance on the attack-variant stream, and `h` is that shot plus `ceil(d / 700 mm)` clamped to 2..60 ticks of flight, `d` the distance between the two at the round start (42 m/s), clamped to 179. `AttackResolved` carries the shots and the roll's index (`shots`, `roll_shot`, protocol v26). ADR-0022 amendments 9 and 11; no shipped blaster clip has a `hit` event. An unarmed attack clip with no `hit` event uses 90.

## 4. Resolution and the dice

Draw order per attack: the attack d20; for a hit whose natural roll threatens, the confirmation d20; for a hit, each damage die in order. A miss draws 1 die, a hit `1 + dice`, a threat `2 + dice`. The dice are ChaCha8 under the world seed's key, uniform by rejection sampling (`cotoroid_rules::SeededDice`); tests may force faces (`World::force_combat_rolls`). **Which stream** is ADR-0051: each attack of each round has its own, named by the attacker's and target's stable identities, the pair's round count and the place in the round, so nothing else in the game moves it, a miss moves no later attack, and no tick is in it. Saving throws, Force resistance, on-hit chances, Security and Computer Use each have scopes of their own, per the ADR's decision 2.

Bonus modifiers: `BaseAttackBonus` (rules handle; 0 and counted when the tables cannot give it), then `Strength` (melee) or `Dexterity` (ranged). Defence modifiers: `DefenceBase` 10, `Dexterity`, `ClassDefence` (sum of `defense_bonus(class, level)`). Damage modifiers: `Strength` in melee, none at range. Hit: `roll == 20 || (roll != 1 && roll + bonus >= defence)`. Threat: hit and `roll > 20 - critthreat`. Critical: `confirm + bonus >= defence`. Damage: `max(1, Σdice + Σmods) × (critical ? crithitmult : 1)`. **Since 2026-11-07 (ADR-0022 amendment 16, `specs/items.md` section 17):** the threat width of a keen weapon is the base width times (mode factor + 1); a damage-bonus property and the enhancement damage keep their own type and are added once, outside the multiplier (the dice of a damage bonus roll once per multiplier on a confirmed critical); massive criticals add once on a confirmed critical; a no-damage weapon draws no base dice; immunity, the force shield and the greatest unlimited resistance then act on each damage part (ADR-0026 amendment 12).

## 5. Damage and death

`World::apply_damage(target, source, amount, type, cause)`: no sheet or no hit-point data → ignored (counted); dead → ignored (counted); plot → applied 0; min1hp → floor 1; else floor 0. Records the source as last damager, attacker and hostile actor and the damage by type; emits `Damaged`; at 0 hit points `kill`; else (amount > 0) queues `OnDamaged`. `kill`: interactions `Cancelled(Death)`, attacks `ActorDead`, queue cleared, locomotion idle (`SteerStopped { Death }` for a steer), killer recorded, `Died`, the die animation (`die`, else `cdie`), `OnDeath`. The conversation in progress and the locks are untouched. `EffectDeath`: refused by plot or min1hp (counted), else hit points 0 and `kill`.

## 6. Steering during a round

An accepted non-`Stop` steer with a committed round at the front: every other action is cancelled at once (interactions `Cancelled(Steer)`, attacks `Cancelled(Steer)`), the round goes on, `SteerSuppressed { until }` names the tick the round releases the actor (below); at that tick the attack ends `Cancelled(Steer)` and the steer starts. Another steer replaces the waiting one (another `SteerSuppressed`); a `Stop` withdraws it and the attack continues. A steer during the approach cancels the attack at once like any uncommitted action.

**Swing release (ADR-0047 section 3; a decision).** For `AttackSource::Player` only; script attacks (enemies, companions under AI, cutscenes) and bashes keep the whole round. The release tick is the end of the clip or the round's last tick, whichever comes first, once all of the round's hits have landed, or the tick the last hit lands when the target is dead. At it, if the attack has a deferred end or its target is dead, the round ends as it would have: `CombatRoundEnded`, the `EndRound` hook, then the normal end reason (a deferred `Replace` likewise, so a click on another enemy moves at the end of the clip). The tick after the old last tick is kept in `CombatState::next_round_at` (saved): an actor in reach waits there (`round_gate_waits`), so a release gives no extra attacks; walking is not gated. Casts stay committed for their whole span, and the start of a cast is not gated.

## 6a. Orders (ADR-0047 section 1)

`QueueMode::Order` on `Attack`, `ModeAttack`, `CastPower`, `UseItem` and `UseItemAt` (the others refuse it `UnsupportedCommand`) puts a ready action on the actor's order list, at most `MAX_ORDERS` = 4 (a fifth is refused `OrdersFull`, also within one batch), held in `CombatState::orders` (saved), outside the action queue, so a script's `ClearAllActions` leaves it alone. The order phase, between the command and action phases, in entity order, moves the first order to the front of the queue when the actor is a living, commandable, unstaged party member, the context admits `Interaction` commands, and the front of its queue is empty or an attack with no round that is not itself an order. The walk in progress stops. An order at the front stays until it ends, so the next waits. The attack behind is untouched and resumes; an attack given as an order fights one round and ends `OrderDone`. A failed order reports its usual event (`CastFailed`, `AttackEnded`) and the next runs. A plain `Attack` order (`until_dead`) waits for the attack in progress to end and then fights until its target is dead; orders behind it wait for it.

`Replace` on `Attack` or `ModeAttack` keeps orders, and a fed order that has not committed goes back to the head of the list. Any other `Replace`, a non-`Stop` steer and a `MoveIntent` clear them, each reported `OrderDropped`; so do the actor's death and the party leaving the module (both beyond the ADR, which is silent: an order must not outlive its actor or its module's handles). `ClearOrders { actor, action }` removes one (an id no longer on the list is accepted and does nothing) or all, for any party member, also while paused. `SetLeader` keeps orders. `Query::CombatStatus` shows the list.

`Query::AttackPreview { actor, target, mode }` (`combat/preview.rs`) answers `Result<AttackPreviewView, AttackPreviewRefusal>`: hit per cent, damage and critical ranges (before resistance and immunity) and the signed terms, for the round's first main-hand attack. It reads `World::attack_inputs`, the function `start_round` rolls from, and `resolve::odds`, which shares `natural_hits` and `damage_total` with `resolve_with`; it draws no die and changes nothing. It refuses as `Attack` would, with `UnknownActor`/`UnknownTarget`, and `ModeUnavailable` for a mode the actor lacks or that does not fit the weapon. Tests: `tests/combat_preview.rs`.

## 6b. Enemy sighted (ADR-0047 section 4)

After each perception pass, each living hostile a living party member sees and that was not in view at the last pass is reported `EnemySighted`, once, in handle order, `observer` being the first member in party order that sees it. `encounter_start` is true when none of the hostiles reported earlier is still a living hostile in view; a creature that turned hostile since the last pass counts as new. The set compared with is saved (`PerceptionState::sighted`). The core does not pause.

## 7. `World::apply`

Phase 1 at the current tick, no time; commands outside `CoreCommand::admissible_while_paused` are `Rejected(NotWhilePaused)` in their place in the order; the rest are validated and applied as in a step. `apply(a)` then `step(b)` leaves the state `step(a ++ b)` leaves.

## 8. Routines

| Routine | K1CP call sites | Behaviour |
|---|---:|---|
| `ApplyEffectToObject` | 1,997 | `EffectDamage(n, type, power)`: damage `n` of `type` from `OBJECT_SELF`, instant; `EffectDeath`: kill (section 5); other effects counted |
| `ActionAttack(o, bPassive)` | 1,034 | queue an attack on `OBJECT_SELF` (refused for a dead or uncommandable actor or an invalid target; `bPassive` counted) |
| `GetLastHostileTarget(o)` | 664 | whom `o` attacked last |
| `GetAttackTarget(o)` | 498 | in combat: the target of its own attack action, else of its last attack (never its attacker, ADR-0022 amendment 7); for a party member that is not the leader, and for a non-leader creature the leader is not hostile to, that last target only while it is alive and in the creature's sight (ADR-0022 amendments 10 and 25); not in combat: invalid |
| `GetLastForcePowerUsed(o)` | 443 | the power of `o`'s last started cast, else -1 (ADR-0028) |
| `GetAttemptedAttackTarget()` | 274 | `OBJECT_SELF`'s attack action's target |
| `GetLastHostileActor(o)` | 247 | its last attacker or damager, unless that creature is dead or gone: `nwscript.nss` says the value "will never be a dead/destroyed creature" (ADR-0022 amendment 3); and, while the victim is out of combat, only an actor that one of the two still holds hostile: after a surrender, a faction change or a duel's end the fight is over (provisional) |
| `GetLastAttackResult(o)` | 222 | `ATTACK_RESULT_*` of its last attack (`INVALID` before one; a natural 20 that is not a confirmed critical is `AUTOMATIC_HIT`; a successful deflection is `PARRIED` (8) from the attack total to 5 above it and `DEFLECTED` (9) from 6 above, an assured deflection 8 for return parameter 0 and 9 otherwise, ADR-0022 amendment 37; a 9 also hurts the shooter, section 13) |
| `GetLastAttackAction(o)` | 222 | `ACTION_ATTACKOBJECT` after an attack, else -1 |
| `GetLastCombatFeatUsed(o)` | 222 | the feat of its last mode round or feat attack, else -1 (section 11, section 13) |
| `GetIsInCombat(o)` | 66 | from a round's start to 480 ticks after its end, alive |
| `GetLastAttacker(o)` | 10 | its last attacker (a round against it, or damage); in its own `OnAttacked` or `OnDamaged` run, the one that run was started for (ADR-0022 amendment 34; the same for `GetLastHostileActor`) |
| `GetLastDamager()` | 5 | `OBJECT_SELF`'s last damager: the record, so in `OnDamaged` runs of two blows landing together both read the later attacker (ADR-0022 amendment 36) |
| `GetTotalDamageDealt()` | 2 | `OBJECT_SELF`'s last damage |
| `GetDamageDealtByType(t)` | 1 | the part of it whose type bits include `t`, else 0 |
| `GetLastKiller()` | 1 | `OBJECT_SELF`'s killer |

Not done (`GetIsDebilitated` was built as "no" until effects, and the talent and AI routines of section 11): `CutsceneAttack` (60), `SurrenderToEnemies` (34), `GetGoingToBeAttackedBy`, `GetLastWeaponUsed`, `GetLastAttackType`, `GetLastAttackMode` (0 call sites each).

## 9. State and saves

The attack actions in the queues (`Action::Attack`, serde); `World::combatants()` (serde `Combatant` per creature); the dice as the open stream and the round and event counts of every scope, the attack-variant streams as positions per scope (ADR-0051); before that, the dice as seed and word position and the attack-variant stream the same way (ADR-0022 amendment 4), and `Combatant::last_attack_variant`. Counters (`CombatStats`) are not state.

## 10. Combat presentation (ADR-0036, protocol v17)

The core loads `animations.2da` and `combatanimations.2da` once per module and
joins selected attacker clips to outcome-appropriate defender-wield reactions.
Reactions of a paired clip begin with the exchange; every other reaction, authored
or generic, waits for the authoritative impact tick (ADR-0036 amendment 1). The
victims a Force power or grenade damages react at their impact the same way.
A scripted attack (`CutsceneAttack`) differs (ADR-0036 amendment 5):
the response the tables author for the attacker's clip
starts together with that clip, a blow that lands takes the table's ready or
parry column and not the damage column's flinch (whatever damage the script
asks for), a lethal blow's pose is requested before the death, and the
attacker's own running clip owns its visual slot so no reaction cuts it; a
generic fallback (`g<w>d1`, `cdamages`) still waits for the hit. Pending reactions and occupied intervals are saved,
and due reactions re-check death, staging and action priority before starting.
The content manifest fingerprints the effective mapping and rejects changed or
missing mappings on restoration (`tests/catalog_restore.rs`).

Reciprocal melee reads the defender's front attack only. Pending/active swings
are busy; once a committed round's selected animation and impact have finished,
its remaining recovery can accept a matched authored reaction. Paired variants
are random without repeat in a family of three or more clips (ADR-0022 amendment 4) and must fit that recovery interval. No rounds, damage dice
or script hooks are delayed to obtain an animation slot. Simultaneous swings
fall back to ordinary attacks. `paired_melee_selection_is_random_and_never_repeats_the_last_variant`
uses genuine staggered attacks, verifies variant-specific impact timing and
rejects exchanges too close to the defender's next round.

Godot queries active-cue elapsed time with render interpolation and clock-hold
handling. Original-game visual parity is still open; synthetic checks establish
selection, arbitration and restoration rather than every authored pose.

### Historical gaps at the original combat milestone

The original milestone omitted effects other than damage/death, powers, feats,
flurry, off-hand attacks, dual-wield penalties, items, bashing, projectiles,
target reactions, auto-pause, snapshot vitals and other party members. Later
milestones implement several of these; target reactions are covered above.

## 11. The combat AI's routines (ADR-0022 amendment 1)

The AI is content: creature hooks hand off to one generic script. These are the routines it calls that were fallbacks; the code is `crates/cotoroid-core/src/ai.rs` (data) and `script/ai_routines.rs` (routines). Call sites are K1CP over all winning scripts (vanilla within 4%).

| Routine | Call sites | Behaviour |
|---|---:|---|
| `GetHasSpell(n, o)` | 21,718 | `o` knows Force power `n` (the sheet's powers: UTC `KnownList0`..`9`, the player spec; ADR-0028) **and, since 2026-11-07, can pay its adjusted cost** |
| `GetCreatureTalentRandom(cat, o, incl)` | 7,987 | a uniformly drawn talent of `o` named by the category mask |
| `GetCreatureHasTalent(t, o)` | 7,735 | `o` knows the feat or power; a skill: no |
| `SetListenPattern(o, p, n)` | 3,679 | adds the pattern, or renumbers it |
| `ActionUseTalentOnObject(t, o)` | 2,893 | an attack-mode feat is an attack and the last combat feat; a power is cast (ADR-0028); self modes and skills are counted and refused |
| `GetNPCAIStyle(o)` | 2,220 | the stored style, 0 until set |
| `GetCreatureTalentBest(cat, cr, o, incl, xt, xi)` | 1,550 | the named talent with the highest `maxcr` not above `cr`; the first of equals |
| `CancelCombat(o)` | 969 | clear `o`'s queue, out of combat, round clock reset (a plain `ClearAllActions` leaves the clock running: the next round waits for the cut one's end, ADR-0022 amendment 33; a cut Force power's too, amendment 35, medium) |
| `GetIsDebilitated(o)` | 900 | no, until effects |
| `SetListening(o, b)` | 527 | the listening flag |
| `GetName(o)` | 477 | first and last name, talk table else embedded text |
| `GetPartyAIStyle()` | 451 | the stored style, 0 until set |
| `GetCategoryFromTalent(t)` | 444 | the `category` cell, 0 when none |
| `GetUserActionsPending()` | 229 | `OBJECT_SELF` has an action a frontend command queued on it, or is the leader with any queued action (ADR-0022 amendment 31) |
| `GetAttemptedSpellTarget()` | 50 | `OBJECT_INVALID` |
| `SetNPCAIStyle(o, n)` | 49 | store |
| `SpeakString(s, v)` | 29 | shout to listeners in reach with a matching pattern |
| `GetCurrentAction(o)` | 19 | the `ACTION_*` of the front action |
| `GetIsListening`, `TestStringAgainstPattern`, `ActionUseFeat`, `ActionUseTalentAtLocation`, `SetPartyAIStyle` | 0 each | the other halves of the pairs above |

`GetLastCombatFeatUsed` (section 8) now returns the feat recorded by a feat attack, else -1.

### Talents

- **Value.** A talent is the `StructRecord` of a `TalentSpell`/`TalentFeat`/`TalentSkill` call (`args[0]` the row); the invalid talent is the empty handle.
- **Known.** From the UTC at load: `FeatList` and each class's `KnownList<n>` (an instance list replaces the template's). Content, not saved.
- **Meaning.** `feat.2da`: `category` (hex mask), `maxcr`, `targetself`; `spells.2da`: `category`, `maxcr`. Blank is 0.
- **Search order.** Powers by row, then feats by row. A talent qualifies when its category is non-zero and `category & !request == 0` (a request of 0 names none); for `Best` also `maxcr <= nCRMax`; a power the creature cannot pay for now is skipped (ADR-0028); and not excluded (`nExcludeType >= 0` skips that talent, or the whole type for `TALENT_EXCLUDE_ALL_OF_TYPE`). `nInclusion != 0` is ignored and counted.
- **Use.** A feat with a category and no `targetself`: `ActionAttack` on the target, `last_feat` set, counted per feat. Anything else: counted, nothing queued.

### Shouts

`SpeakString(text, volume)`: for each entity in id order that listens, is alive, is not the speaker, is within 3D reach (`WHISPER` 3 m; `TALK` 1,000 m; `SHOUT` 250 m; `SILENT_TALK` 35 m; `SILENT_SHOUT` 1,000 m; an unknown volume is talk; ADR-0022 amendments 17 and 46), and, when the speaker is a creature or the player and the listener a creature, has heard the speaker in its last perception pass (and for `SILENT_TALK` has also seen it or stands within 10 m; a placeable speaker needs no perception) and whose first pattern matching `text` exists: queue its `ScriptDialogue` hook at `tick + 1` with `speaker` and `listen_pattern` set. Patterns (ADR-0022 amendment 38): parentheses group, a bar separates alternatives, `**` is any run, a star and `w` `d` `a` `n` `p` is one or more whitespace, digit, alphabetic, alphanumeric or punctuation characters, a star and anything else (or an unmatched parenthesis) makes the pattern match nothing, the rest literal; the whole text must match. A listener without that hook is skipped.

Where each part comes from (ADR-0022 amendment 3):

| Rule | Source |
|---|---|
| `SILENT_TALK` 35 m, `SILENT_SHOUT` 1,000 m (**since 2026-11-07**; before, 20 m and the whole area) | A behaviour description. Text for the player has no display event: `Volume::shown_to_player` (talk and whisper in reach, shout always, silent never) is counted in `AiStats.shown_to_player`. Earlier source: KotOR.js `ModuleObject.speakString`; the content uses these two (22 and 4 call sites) and `TALK` (3). |
| `WHISPER` 3 m, `TALK` 1,000 m, `SHOUT` 250 m, delivered to listeners that hear the speaker (ADR-0022 amendment 46) | Seen in play of KotOR I; earlier note, now superseded for the ranges: the content never uses `WHISPER` or `SHOUT`; its three `TALK` call sites speak a debug line and a string held in a variable, which no listen pattern read here matches; KotOR.js delivers nothing at the audible volumes. |
| The range is the 3-D distance between the speaker and the listener; no line of sight, no faction test | KotOR.js (distance only); the content tests friendship itself (`GetIsFriend`). |
| A shout queued for the speaker or the listener of a conversation that starts is dropped | KotOR.js `ActionDialogObject` empties `heardStrings` of both parties. |
| A shout spoken while a party is in the conversation in progress (speaker, listener or current speaker) is delivered, and counted | no source for suppressing it; the content guards its own reactions (many `GetIsInConversation` call sites). |
| `GetLastHostileActor` is never a dead creature | `nwscript.nss`. |
| Out of combat, `GetLastHostileActor` answers only an actor still hostile to the victim or held hostile by it | no source; without it a surviving attacker that makes peace keeps content that asks "is the player in a fight" shut for good (an encounter trigger on a planet that tests this). |

### Counters (`module run --combat-trace`)

Two `ai:` lines: creatures with talents (feats, powers); talent searches (found, creature without talents, inclusion ignored, rules unavailable), categories asked; has-talent and has-spell yes/calls; talent uses by outcome; feat modes not modelled by feat; powers refused by spell; style calls; current-action answers; user actions pending; debilitated calls; names found; cancel-combat calls; listen calls; strings spoken; shouts heard by pattern number; speeches nobody heard; strings spoken by volume; shouts heard while in a conversation; shouts dropped at a conversation start.

### Still on the fallback (named)

`GetHasFeat`, `GetFirstEffect`, `GetEffectType`; `GetSoloMode`, `SetPartyLeader`; `GetXP`; `GetHasSkill`, `GetSkillRank`; `GetWasForcePowerSuccessful` (built by ADR-0028). `CutsceneAttack` (60 call sites) and `SurrenderToEnemies` (34) are cutscene and surrender scripts, not the AI.

## 12. A ranged round needs a clear line (ADR-0022 amendment 8)

Implementation: `combat/mod.rs` `step_attack` (the `in_range` and `clear` tests), `perception::World::line_of_sight` (ADR-0024 decision 2), `CombatStats::sight_blocked_ticks`. Tests: `tests/ranged_sight.rs`.

| Question | Rule | Evidence |
|---|---|---|
| When does a ranged round start | The target is within the weapon's range **and** `line_of_sight(actor, target)` is not `Some(false)` (no sight index counts as clear), checked every tick before the round | A ranged attacker shot through a wall |
| In range with no clear line | The attacker approaches with the `Interact` approach (`approach_step`) and fires as soon as the line is clear; with no path it ends `Unreachable` (the same ends as an attacker out of range) | choice; nothing in the references |
| Melee | Unchanged: the reach is the bodies' gap, the approach brings the fighter to the target | |
| The player's `Attack` on a target it cannot see | Accepted; the leader walks round | |
| Powers and thrown grenades | Unchanged: the range only | |
| A conversation and hostile creatures outside it | They are not paused (no engine rule found; the content guards its own reactions and a door's script shuts and locks the door as the talk begins) | |
| Counter | `sight_blocked_ticks`: ticks a ranged attacker stood in range without a line | tooling, not hashed |

## 13. Combat rounds: the off hand, attack modes, ranged capacity, initiative (ADR-0022 amendments 12, 13 and 39)

Implementation: `combat/rounds.rs` (the plan of a round, the mode table, the two-weapon table, the hit spread, the initiative draw), `combat/mod.rs` `start_round` (one resolution per attack), `step_attack` (each attack lands at its own tick; the initiative hold), `defence_modifiers` (a mode's own defence penalty), `combat/ranged.rs` `schedule_volley` (the rolls on one discharge profile), `script/ai_routines.rs` (a mode feat used as a talent), `items/action.rs` (`bOffHand` of `ActionEquipMostDamagingMelee`). Tests: `tests/combat_rounds.rs`, unit tests in `combat/rounds.rs`, `tests/items.rs`, the protocol round trip.

A behaviour description (2026-10-31) was adopted; every value below is provisional and unverified, and carries its confidence in brackets. Values with no confidence given are Cotoroid choices. The earlier iteratives, half off-hand Strength and main-hand pistol ease are gone.

The numbers are KotOR I's. Where KotOR II differs it is said, and the value is a field of `GameTraits::combat` (`specs/games.md`).

### The round

A round is 180 ticks with one attack clip. Every attack of the round is resolved at its start, each by its own `resolve` with its own `AttackResolved` (`attack` its place, `off_hand`, `mode`), in this order, which is the dice's draw order:

| Place | Attack | Bonus |
|---|---|---|
| 0 | the main hand | the ordinary bonus, the two-weapon main-hand penalty, the mode's attack |
| next | a mode's extra attack (Flurry, Rapid Shot) | as place 0 |
| next | an effect's extra main-hand attacks (the haste-type effect) | as place 0 |
| last | the off hand (a second weapon, or the other end of a double weapon) | the off hand's ability, the two-weapon off-hand penalty, the mode's attack |

- **No iterative attacks** (medium). The base attack bonus (the class tables' sum) only adds accuracy. It adds no attack and no -5 or -10 step. `ModifierSource::Iterative` is kept in the protocol and never produced.
- **Counts** (medium). Ordinary single/dual 1/2 attacks; Flurry or Rapid Shot single/dual 2/3. Main-hand rolls come before the off-hand roll.
- **Effects' extra attacks in KotOR II** (medium): at most 2 a round, however many effects ask. A mode's own extra attack is outside the limit, and so is Juyo's (**provisional**: whether Juyo's counts is not known). KotOR I: no limit is known.
- A round with one attack draws what a round drew before off-hand and mode attacks existed.

**When each attack lands.** All ride on the round's clip.
- A clip with `hit` events: the attacks take the events in order, and those left over are spread evenly over the rest of the round after the last event (`spread_hits`: one event at 48 and three attacks land at 48, 91, 135). A melee clip without one: the first at 90, the rest spread. **Cotoroid choice** (each roll having its own pending delivery is medium confidence; the spacing is unknown). Each attack's damage lands at its own tick (`RoundState::extra`, saved with the round); a target that died meanwhile drops it (`hits_dropped`).
- A ranged clip fires its discharge profile (section 3); see the next part.
- **A discharged shot's damage belongs to the world (ADR-0022 amendment 15, provisional).** On the discharge-profile path the round queues `Job::RangedDischarge` at each rolled shot's tick; when it runs, the pending damage moves into `Job::RangedDamage` due at `hit_tick` and lands whatever the shooter does since (death, the action cleared, a new order). A dead or removed target takes nothing (`hits_dropped`); a destroyed shooter gives source `None` and its on-hit properties are skipped. Cancelling before the discharge still drops the shot. The damage now lands in the script phase of `hit_tick`, not the action phase (same tick number, different order within the tick; replay hashes may move). Melee and the single-shot fallback are unchanged; saves from before keep the old path.
- **A deflected bolt comes back (ADR-0022 amendment 42, both games).** For a `DEFLECTED` (9) result `resolve_full` also rolls the ordinary, non-critical damage of the attack (`Resolution::returned`, parts by type; no dice otherwise). `Job::DeflectedBolt` falls due when the shot leaves the barrel (dropped if its round is gone), then when it meets the defender: on-hit properties are tried on the defender, and `mitigation_plan` cuts the damage without using up its protections. `Job::ReturnedBolt` falls due one flight later: the shooter's immunity and resistance, not its reduction, then difficulty, temporary hit points, plot and minimum-one. The shooter becomes its own last damager (and killer), its last hostile actor is cleared, its last attacker kept, its `OnDamaged` runs. `PARRIED` (8) does nothing.
- **Alternate appearance (v0.4.0).** A shooter whose appearance row is in `ALTERNATE_APPEARANCES` (rows 1 and 3, our reading of "appearance category 3": no `appearance.2da` column holds 3) uses the complete 3-P1..3-H4 table; racial type does not matter. A shooter whose appearance `modeltype` is S or L uses its appearance's table (`NON_HUMANOID_PROFILES`, suffix from the mode, else the clip's `a<k>`, else 1; a suffix with no row takes suffix 1, a Cotoroid choice; none at all: the single fallback shot). H3 (`b9a3`) is two shots at 1000 and 1067 ms (ticks 60 and 64). The bolt speed of 42 units per second matches `BOLT_SPEED_MM_PER_TICK`. Tests are in `crates/cotoroid-core/tests/combat.rs`.

**Reactions and pairing.** The defender's reaction (ADR-0036) is booked for the round's first attack only; the round is lethal for the pairing rule when the damage of all its hits can kill. A round with a mode never plays a paired clip. A defender is free for a paired reaction once the last of its round's attacks has landed (`RoundState::last_hit_tick`).

### Ranged roll capacity (medium)

A is the admitted attacks (main plus off hand), S the shots of the round's discharge profile (the clip's own, else the wield's ordinary one).

- **A profile applies:** at most min(A, S) rolls are resolved, kept in main-then-off-hand order. The others are **not rolled** (no dice drawn) and counted in `uncarried_attacks`. The rolls ride on distinct shots, each subset equally likely, drawn one shot at a time on the attack-variant stream and given to the rolls in time order. A rolled miss still uses its shot.
- **Dual pistols** (family Q, `b6`): ordinary Q1 and Sniper Q3 resolve two rolls; Rapid Shot Q2 three; **Power Blast Q4 has one shot (900 ms), so one main-hand roll**. An off-hand count alone never makes a second hit. A Power bonus on an uncarried off-hand roll never applies.
- **Hand of a shot.** A landed shot is attributed to the hand its profile's mask names (`HAND_MASKS`): damage power and on-hit properties come from that hand's weapon; the roll's dice and typed parts stay with the hand that rolled. Shots past a mask's end use the main hand. Muzzle attachment is not built (needs a protocol field).
- **No profile** (the single-shot fallback, such as a simple creature): the old provisional behaviour, rolls reuse shots. Cotoroid choice.

### The off hand and the two-weapon penalties

Values are main hand / off hand (medium).

| Two-weapon rank (`feat.2da` row 3, then its `successor` 9, then 85) | Main hand | Off hand |
|---|---:|---:|
| none | -6 (-4 eased) | -10 |
| 1 | -6 (-4 eased) | -6 |
| 2 | -4 (-2 eased) | -4 |
| 3 | -2 (0 eased) | -2 |

- **The +2 ease applies to the main hand only**. It applies when the off-hand weapon is light (its `weaponsize` is smaller than the wielder's creature size, the `sizecategory` of `appearance.2da`; medium when unknown) or is a double weapon (`weaponwield` 3). The off-hand penalty is never eased. A pistol in the main hand eases nothing. Never below 0. A double weapon with no feat is -4 main and -10 off.
- **Superior Two-Weapon Fighting** (KotOR II; `FEAT_SUPERIOR_WEAPON_FOCUS_TWO_WEAPON_1`, rows 159 to 161). With two weapons or a double weapon the highest rank adds +1, +2, +2 to the main hand's attacks and 0, 0, +1 to the off hand's, so an eased main hand can end above 0.
- **Off-hand damage.** The weapon's full damage, and Strength in melee. A blaster hit gets no Strength. KotOR I: the whole Strength modifier, a penalty too (measured in original saves).
- **Strength by grip in KotOR II** (`World::grip_strength`; the attack roll always takes the modifier whole). The off hand, the other end of a double weapon included, adds half a positive modifier (measured in original saves). A two-handed or double weapon (`weaponwield` 3) with nothing else in the off hand adds one and a half times a positive modifier (measured there too). The fraction is dropped; a penalty counts whole. The item screens' totals follow the same rule.
- A simple creature has no off hand; natural weapons beyond the first are not modelled. The Dueling feats (rows 113 to 115) are modelled (`World::dueling_rank`: rank 1 to 3 to attack and defence with one one-handed melee weapon and an empty off hand).

`ActionEquipMostDamagingMelee(oVersus, TRUE)` equips the most damaging melee weapon of the pack that the left weapon slot takes into that slot, unless the one held there is at least as damaging; the equip rules decide whether the main hand allows it. `oVersus` is still not used.

### The six attack modes

A mode is a chain of three feats: the first by its `nwscript.nss` constant, the next ones by `feat.2da` `successor` (the shipped chains: Flurry 11, 91, 53; Rapid Shot 30, 92, 26; Power Attack 28, 17, 83; Critical Strike 8, 19, 81; Sniper Shot 31, 20, 77; Power Blast 29, 18, 82). The rank is the place in the chain. A value after a slash is KotOR II's.

| Mode | Weapon | Rank 1 | Rank 2 | Rank 3 | Confidence |
|---|---|---|---|---|---|
| Flurry | melee | +1 attack, attack -4, defence -4 / -2 | -2, -2 / -1 | -1 / 0, -1 / 0 | medium |
| Rapid Shot | ranged | +1 attack, attack -4, defence -4 | -2, -2 | -1, -1 | medium |
| Power Attack, Power Blast | melee, ranged | attack -3, damage +5 / +3 | +8 / +7 | +10 / +12 | medium |
| Critical Strike, Sniper Shot | melee, ranged | threat width x2, defence -5 | x3 | x4 | medium |

- **Keen** (2026-11-07): the mode's factor above (x1 with no mode) gains one for a keen weapon, applied to the weapon's base width: a width-2 blade keen alone threatens on 17 to 20, keen with basic Critical Strike on 15 to 20.
- **Scope** (medium). One mode per action; its attack adjustment applies to every resolved roll of the action, the off hand included, and combines with the hand penalty. Added attacks need no mode of their own. The critical multiplier is unchanged, except that KotOR II's Power Attack and Power Blast add 1 to it at every rank, on every attack of the round and on top of a form's. Flurry and Rapid Shot add no damage.
- **Length.** The mode lasts the first round its attack action starts; later rounds are ordinary. **Cotoroid choice**: whether a mode repeats or cancels is unknown.
- **Defence cost** (medium). The penalty lasts while the user's round is in progress (180 ticks; the nominal 3 s). A behaviour description asks for it once, on the action's first resolved attack. Its onset, expiry, refresh and stacking are unknown. Attacks resolved against the user meanwhile see it (`AttackMode` in their defence modifiers).
- **The clip** (medium). Melee `f<w>a1` Critical Strike, `f<w>a2` Flurry, `f<w>a3` Power Attack; ranged `b<w>a2` Rapid Shot, `b<w>a3` Sniper Shot, `b<w>a4` Power Blast, when the model has it; else the ordinary clip. A ranged mode clip fires its own discharge profile (P2 to P4 for the single pistol `b5`, Q2 to Q4 for the two pistols `b6`; likewise rifle and heavy where a profile exists).
- **Mode stun** (medium; ADR-0022 amendment 32). The first resolved attack of a Critical Strike or Sniper Shot round that lands (a plain hit or a critical; the critical need not be confirmed) asks a creature target for a Fortitude save (the on-hit path `saving_throw_plain`: a natural 1 or 20 does not decide) against the attacker's total level plus the Strength modifier (Critical Strike) or the Intelligence modifier (Sniper Shot), with no +10. A failure applies `Stunned` for 360 ticks (6 s), created by the attacker. A target immune to stun, a dead target and an object are skipped with no save. Later attacks and later rounds of the action never ask; Flurry, Rapid Shot and the Power modes never ask. **Provisional:** a stun already running, and any droid or boss exclusion beyond immunity, are not given by any source. Counters `mode_stun_applied`, `mode_stun_resisted`, `mode_stun_immune`.
- **Power knockdown** (KotOR II, medium; ADR-0022 amendment 39). When the first resolved attack of a Power Attack or Power Blast round is a confirmed critical hit, it asks a creature target, as it lands, for a Fortitude save against the attacker's total level plus twice the Strength (Power Attack) or Dexterity (Power Blast) modifier, with no +10. An immunity to knockdown stops it with no save; a failed save applies `State(Pushed)` for 6 ticks (0.1 s), which throws the target back as `EffectForcePushed` does (the throw is **provisional**). It shares the save and the counters of the mode stun.
- **The player** queues a mode with `ModeAttack { actor, target, mode, queue }`: the `Attack` checks, then `CannotAttack(ModeUnavailable)` when the actor has no rank of the mode or its weapon is of the other kind. The highest rank it has is used (low: the interface details are unspecified).
- **Scripts and the AI.** `ActionUseTalentOnObject` and `ActionUseFeat` with a feat of a chain queue the attack with that mode at that rank; `GetLastCombatFeatUsed` is the mode's feat from the round's start. `ActionAttack` itself never chooses a mode: the content's AI chooses through the talents. **No rule is known for the AI's choice of a mode.** A mode whose weapon no longer fits at the round's start is dropped (`modes_dropped`).

### Bonuses to the attack roll from the party and the targeting feats (KotOR II)

| Bonus | Who | When | Source in the event |
|---|---|---|---|
| The main character's Charisma modifier | every other member of the party | every attack roll; a negative modifier lowers it. A main character set aside while a companion plays gives nothing | `Effect` |
| Dual strike (`FEAT_DUAL_STRIKE`, rows 190 to 192): +2, +4, +6 by the highest rank | a member of the party | another member's current or last attack is on the same target, however long ago | `Feat` |
| Targeting (`FEAT_TARGETING_1` to `_8`, rows 126 to 133): +1 per tier, the highest tier held alone | any creature | a ranged attack. `successor` does not join the whole chain, so each tier is found by its own name | `Feat` |

### Bonuses to the attack roll from the target and the distance (both games, ADR-0022 amendment 43)

| Bonus | KotOR I | KotOR II | When |
|---|---|---|---|
| Melee against a ranged weapon | +10 | +6, less 2 for each of `FEAT_CLOSE_COMBAT` and `FEAT_IMPROVED_CLOSE_COMBAT` (rows 139, 140) the target holds | a melee or unarmed attack on a creature with a ranged weapon in its right hand |
| Close range | +10 | +1 for each of the same two feats the shooter holds | a ranged attack on a creature within 5.0 m, centre to centre, height included |

Each attack of a round takes the one that fits the weapon in its own hand. The source in the event is `Effect`. Difficulty, level and party membership play no part. KotOR II's Superior Weapon Focus: Lightsaber (`FEAT_SUPER_WEAPON_FOCUS_LIGHTSABER_I`, rows 156 to 158) adds its rank to the weapon focus bonus with a lightsaber (`Feat`).

### Initiative (Cotoroid choice; the original's rule is unknown)

Who acts first, any initiative roll, its dice and modifiers, its persistence and any priority for the one attacked are unknown, and neither a d20-plus-Dexterity list nor handle order is confirmed. What Cotoroid does is its own choice:

When two fighters, neither in combat, are about to start their first rounds against each other in the same tick (each one's front attack is on the other with no round yet and each is within its reach, with a clear line for a ranged weapon), each rolls d20 plus its Dexterity modifier. The higher total starts its round in that tick and the other one tick later; a tie goes to the higher modifier, then the lower handle. The d20 is a pure function of the world's seed, the tick and the creature (`INITIATIVE_STREAM` 4 of the ChaCha8 generator, at a word position given by both), so no combat roll moves and nothing is saved. The contest is `InitiativeRolled`, once. Any other start has no contest: who reaches range first acts first.

### Counters (`CombatStats`, not hashed)

`attacks`, `uncarried_attacks` (rolls admitted but not resolved for want of a discharge slot; replaces `iterative_attacks`), `off_hand_attacks`, `mode_extra_attacks`, `mode_rounds` (by mode and rank), `modes_dropped`, `mode_clips`, `initiative_contests`, `initiative_holds`. `hits`, `misses` and `criticals` count attacks, not rounds.
