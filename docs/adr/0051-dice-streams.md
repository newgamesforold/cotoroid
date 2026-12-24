<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0051: One fight's dice are its own

- **Title:** Every die, script number and attack variant draws from a stream named by what it is about, not from one stream per domain; a stream's name holds stable identities and no tick and no handle.
- **Status:** Accepted (2026-11-04). Written 2026-11-04. The goal: a small rule change must stop forcing a re-tune of every scripted run.
- **Date:** 2026-11-04
- **Protocol:** stays at `PROTOCOL_VERSION` **37**. No command, event or snapshot changes shape, and the protocol's own rule is to bump "when the wire shape changes". v37 is also reserved by ADR-0050 and unreleased.
- **Saves:** the content fingerprint prefix goes from `cotoroid-content-v19` to **`cotoroid-content-v20`**, the established way (ADR-0031 amendments 7, 9, 11, 12) to refuse up front a checkpoint whose saved streams are of another kind. Every Cotoroid save and recording is refused, those made at v37 included. No migration (ADR-0031 decision 5): an old run's history is not one these dice would have rolled.
- **Amends:** ADR-0022 decision 4 (one seeded stream per world) and amendment 4 (the variant stream), ADR-0012 amendment 1 (the script stream) and amendment 11 (the walk stream), ADR-0031 decision 2 and amendment 7 (what is saved of them), `specs/combat.md` sections 4 and 9, `specs/scheduler.md` sections 8a and 19.
- **Applies without amending:** ADR-0006 (integers; no platform maths in a key), ADR-0017 (the seed in the replay header), AGENTS.md rules 6 and 7. The tick model is unchanged. No rule changes: the same dice in the same order within an attack.
- **Sources:** the code at 546401d. Nothing ported.

## Context

A single extra die early in a run reshuffles every later fight, so a small rule change forces every scripted run to be re-tuned. Separate streams already exist by domain, so the question was which of them carry that cascade.

The census at 546401d (non-test call sites in `crates/`):

| Stream | Consumers | Sites | Position | Cascades? |
|---|---|---|---|---|
| 2 combat dice | attack d20, concealment d100, confirmation, damage dice, extra damage (`resolve.rs`, reached from one call in `start_round`) | 5 draws, 1 caller | shared counter | **Yes, directly.** A hit draws more dice than a miss, so a changed modifier moves every later roll of the game |
| 2 combat dice | saving throw (`effects/saves.rs`), Force resistance (`effects/rules.rs`), on-hit chance (`items/on_hit.rs`), Security (`use_actions/locks.rs`), Computer Use (`use_actions/skill.rs`) | 5 | same counter | **Yes, directly.** Outside any fight they still move every fight after them |
| 1 scripts | `Random`, `d2`..`d100` (`cotoroid-ncs/actions/random.rs`, 2 handlers through `ActionEnv::rng`), `GetCreatureTalentRandom` (`script/ai_routines.rs`) | 3 | shared counter | **Can, indirectly.** Never a combat die, but one extra number can change later AI talent choices, timing and script branches world-wide. In the measured stretch, two single extra draws moved no combat roll even in the old build |
| 3 variants | attack clip (`combat/mod.rs`), ranged shots (`combat/ranged.rs`) | 2 | shared counter | **Yes, through timing.** The clip decides the hit tick |
| 4 walk | `ActionRandomWalk` (`script/random_walk.rs`) | 3 | shared counter | Weakly: positions, so reach and timing |
| 4 initiative | `combat/rounds.rs` | 1 | pure: tick and handle | **Yes, through timing:** a fight a tick later rolls other faces |
| 7 traps | `traps.rs`, 3 callers | 1 | pure: handles and a run-wide count | Weakly: a trap rolled earlier moves every later one |
| none, a hash | stealth detection (`stealth.rs`) | 1 | pure: tick and handles | Weakly, and only for a stealthed party member |
| 11 Pazaak, 12 minigames | `pazaak/session.rs`, `minigame/play/guns.rs` | 2 | pure: their own count | No. They only read the key |
| 0 movement | synthetic wanderer only (`world.rs`) | 3 | shared counter | No: nothing in a loaded module wanders |
| Godot audio | `cotoroid-godot/audio_schedule.rs` | own generator | frontend | No: not simulation |

So the direct cascade is stream 2 alone, which is what every measured reshuffle came from. Scripts already never touch a combat die. They and the variants are split as well because each can still move a later fight through decisions or timing, and the cost is small: leaving them shared would keep a known path open.

## Decision

1. **A draw's stream is named, and the name says what it is about.** ChaCha8 under the world's key, as ever; the 64-bit stream number comes from `stream_key(domain, parts)`.

2. **The scopes.**

   | Draw | Scope | Position in the scope |
   |---|---|---|
   | Attack dice | attacker, target | round count of the pair; then a stream of its own per place in the round |
   | Attack variant, ranged shots | attacker, target | word position |
   | Saving throw | creature, opponent (the attacker of an on-hit, else the running script's object, else the module) | event count |
   | Force resistance | target, source (else the module) | event count |
   | On-hit chance | attacker, target | event count |
   | Security, Computer Use | actor, object | event count |
   | Trap roll | trap, member, purpose | event count; still a pure draw on stream 7 |
   | Initiative | fighter, opponent | rounds the two have had against each other; pure, nothing saved |
   | `Random`, `dN`, talent | module, object, script, opponent while in combat | word position |
   | Random walk | walker | word position |

   **Why the pair is the key.** A party member lives through the whole game, so a key from the creature alone would carry fight 1's extra die into fight 2. A foe exists in one fight, and the pair therefore separates fights with no notion of an encounter, which the engine does not have.

   **Why an event gets a whole stream.** A miss draws fewer dice than a hit. With a stream per attack, a changed modifier moves no later attack of the same fight. The place in the round is part of the key, so an extra attack from a feat moves none of the others.

3. **Identity.** `Entity::stream_id`, set when an object comes to exist, moves with the creature between modules (the carry holds the entity):

   | Object | Identity |
   |---|---|
   | GIT placement | module, kind, template, GIT index |
   | Made at run time | module, kind, template, and how many of that template the module has made |
   | Party table slot | the slot, from when the slot points at the creature |
   | Kit creature not yet in a slot | the kit's template |
   | Player | a constant |
   | Anything else (synthetic worlds, body bags) | the handle, as a fallback |

   Handles appear in no key of content: `EntityId` shifts when something spawns earlier. An earlier spawn of the *same* template in the same module still moves a created object's ordinal, deliberately: it cannot be told apart from being that object.

4. **No tick in any key.** The same fight later rolls the same. The one exception is stealth detection (below).

5. **Hashing.** `text_id` is FNV-1a over lowercase bytes; `stream_key` folds domain, parts and their number through the `SplitMix64` finaliser and sets the top bit, so a key is never one of the fixed streams 0 to 12. Integers only, no map order, no platform maths, no clock. Domain values are part of every key and must never be renumbered; `the_keys_are_pinned` holds this.

6. **Quality.** ChaCha's output under one key is computationally independent across stream numbers, so the keys only have to be distinct: the mixing is the cipher's job. A collision of two scopes would correlate them and break nothing else; at a million scopes in a run its probability is about 5 in 100 million. `dice_from_derived_streams_are_uniform` and `consecutive_events_are_independent` check this at fixed seeds.

7. **The roll is untouched.** `SeededDice` and `below` still do the rejection sampling. Draw order within an attack, every modifier, forced faces (`force_combat_rolls`) and draw counts are as they were.

8. **Saved state, and resume.** The world saves the key once per generator, the open stream's position, and a sorted map per generator of every other scope's place (`CombatDice::ordinals`, `VariantStream::positions`, `CoreRng::positions`, one more `CoreRng` for walks), plus `ObjectsState::created_ordinals` and `Entity::stream_id`. All are `BTreeMap`s with deterministic encoding, and a scope with position 0 is not stored. A resume continues every scope exactly. `carry_from` already copies these generators across a module change. The maps grow with the pairs and script-object pairs a run has met and are not pruned, because a kept module's scopes must keep their places.

9. **The seed and replays.** `--seed` and the replay header mean what they did: the world's seed gives the key, so another seed gives other rolls and the same seed with the same commands replays exactly. A replay recorded before this ADR does not replay, since its header holds the old fingerprint. Every determinism hash of a run that draws a die moves.

## What this does not do

- **Timing still moves things.** A fight that ends sooner moves everything after it in time. Absolute-tick command words then hit a different state, a creature can be elsewhere, and a fight can be fought by others. Rolls of pairs that still fight stay the same; which pairs fight, and how many rounds, may not. Event-based command words address this.
- **Outcomes propagate.** Hit points, levels and items carried out of a fight change later fights' results even with identical dice.
- **Stealth detection keeps the tick.** It is a pure per-pass hazard with no saved count; its handles became identities. A timing shift can still change a detection, and so when a fight starts, but no roll within it.
- **Script streams share a fight's opponent.** The first draw of a party member's script in a fight, before it is in combat, comes from the out-of-combat scope of that module; a change in the number of those draws moves that scope.
- **Pazaak and minigames are unchanged:** their own streams, and no effect on combat dice. Minigame draws start from the same count every play.

## Alternatives

- **A key from the attacker and the absolute round or tick.** Lost: any timing shift rerolls everything, and timing shifts are the commonest change. This fails the goal for the very perturbations a re-tune meets.
- **One key per encounter.** Lost: the engine has no encounters. Inferring one from the in-combat window makes a stream's identity depend on who joined when, and an earlier fight's overrun merges two encounters. Numbering encounters makes the number shift whenever an earlier one appears or splits.
- **Per-creature streams.** Lost as the whole answer: isolates the foes, but the party carries one stream through the game, so most of the player's rolls would still cascade.
- **A domain split only** (combat, scripts, AI as new global streams). Lost: mostly exists already, and each domain still cascades within itself, which is the problem being solved.
- **Raw handles in keys.** Lost: handles shift with any earlier spawn and change on every module change for party members.
- **A cryptographic hash for keys.** Lost: costs more per draw and buys nothing, since ChaCha does the mixing and collisions are the only risk.
- **A larger key (per-scope ChaCha key, not stream).** Lost: needs a key schedule per scope for no statistical gain.
- **Recording the dice in scripted runs.** Lost: it pins a run's luck but not its rules, so it hides what a rule change does and is not a game.

## Consequences

- Every roll of every run changes once. Scripted runs must be re-tuned once on these dice, and their saves remade.
- After that, a change to one fight's dice stays in that fight's pairs, apart from the timing and outcome effects above.
- Saves grow by the scope maps.
- Tests that were lucky at a seed were corrected to say what they meant.

## Tests

`crates/cotoroid-core/tests/dice_streams.rs`, unit tests in `combat/dice.rs` and `script/env.rs`, `a_save_in_the_middle_of_a_fight_resumes_with_the_same_rolls` in `tests/cotoroid_saves.rs`.
