<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0036: Combat animation reactions, arbitration, and authoritative timing

- **Title:** Content-driven defender reactions, paired melee selection, authoritative animation elapsed time, and protocol v17
- **Status:** Accepted
- **Date:** 2026-10-24
- **Amends:**
  - ADR-0010 (Godot presentation state machine: authoritative elapsed time seeking and clock-hold freeze)
  - ADR-0022 (combat simulation and events: introduces `CoreEvent::CombatRoundVisual`, `animations.2da` and `combatanimations.2da` content loading, defender reaction arbitration, and paired melee choreography)
- **Protocol:** Bumps `PROTOCOL_VERSION` from 16 to **17**
- **Spec:** `specs/combat.md`, `specs/presentation.md`, `specs/formats.md`

## Context

The combat system in *Star Wars: Knights of the Old Republic* features cinematic exchanges between combatants:
1. When an attacker swings or fires, defenders react with outcome-appropriate animations:
   - On a hit or critical hit, the defender plays a damage reaction matching their wield type.
   - On a miss, the defender dodges or parries according to their weapon wield and table data.
2. In reciprocal melee combat, combatants select paired combat animations (`c<wield>a1..5`) with matched reactions when both are engaged and free.
3. In Cotoroid previously:
   - Attackers always played the generic `a1` attack clip (`m<wield>a1` or `b<wield>a1`), with no defender reaction emitted.
   - The frontend's `AnimationPlayer` ran on wall-clock delta time (`dt`), causing visual desynchronization when simulation ticks ran in bursts, were dropped at step caps, or paused during clock holds.
   - No structured diagnostics existed to distinguish missing MDL clips from fallback selection or arbitration skips.

## Decision

### 1. Protocol Bump to v17 and `CoreEvent::CombatRoundVisual`

`PROTOCOL_VERSION` is bumped from 16 to **17**.

In `cotoroid-protocol`:
- Add `CoreEvent::CombatRoundVisual`:
  ```rust
  CombatRoundVisual {
      tick: Tick,
      action: ActionId,
      attacker: EntityId,
      target: EntityId,
      round: u32,
      attacker_wield: u8,
      defender_wield: u8,
      attack_clip: String,
      attack_ticks: u64,
      hit_tick: Tick,
      reaction: Option<CombatReactionVisual>,
      skipped_reaction_reason: Option<ReactionSkippedReason>,
      paired: bool,
  }
  ```
- Add supporting types:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct CombatReactionVisual {
      pub clip: String,
      pub start_tick: Tick,
      pub ticks: u64,
      pub kind: ReactionKind,
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  pub enum ReactionKind {
      Damage,
      Dodge,
      Parry,
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  pub enum ReactionSkippedReason {
      Dead,
      Staged,
      BusyCasting,
      BusyAttacking,
      BusyMoving,
      BusyAnimating,
      BusyReactionActive,
      MissingMapping,
      MissingClip,
  }
  ```

### 2. Authoritative Animation Elapsed Time and Clock Hold

In `cotoroid-godot` presentation adapter:
- `EntityAnimationState` exposes `elapsed_seconds: f32` and `is_held: bool`.
- For an active animation cue starting at tick $S$:
  $$\text{elapsed\_ticks} = \max(0, \text{current\_tick} - S)$$
  $$\text{base\_seconds} = \frac{\text{elapsed\_ticks} + (\text{if held } 0.0 \text{ else } \alpha)}{60.0}$$
  $$\text{elapsed\_seconds} = \text{base\_seconds} \times \frac{\text{speed\_milli}}{1000.0}$$
- Under a clock hold (such as inventory or party screen), `is_held` is true and the elapsed position remains frozen.
- In Godot `_update_entity_animation`, active one-shot cues seek authoritatively to `elapsed_seconds` with `0.0` blend time and pause upon reaching clip duration or under a clock hold.

### 3. Content-Driven Reaction Catalog

`cotoroid-core::combat::animation::CombatAnimationCatalog`:
- Parses `animations.2da` and `combatanimations.2da` once per module load using standard resource precedence.
- Normalizes animation clip names to lowercase.
- Maps attacker clip $\to$ `combatanimations.2da` row $\to$ defender wield column (`damage0..9`, `dodge0..9`, `parry0..9`) $\to$ `animations.2da` reaction clip name.
- Non-fatal fallbacks:
  - Simple creatures (`modeltype` 'S' or 'L'): `cdamages` (damage), `cdodgeg` (dodge).
  - Humanoid models: `g<wield>d1` (damage), `g<wield>g1` (dodge).
- If tables are missing (e.g. minimal synthetic tests), catalog defaults safely to generic fallbacks.

### 4. Arbitration Rules

Full-body reactions must not interrupt higher-priority gameplay actions:
1. **Death / destruction:** Immediate priority; cancels active and pending reactions.
2. **Dialogue staging:** Actors in animated conversations never play combat reactions.
3. **Active actions:** An actor who is casting a force power, actively swinging in an attack round, or moving along a path rejects new reactions (`BusyCasting`, `BusyAttacking`, `BusyMoving`).
4. **Free visual slot:** A free or resting defender (in idle or combat ready stance) accepts one reaction.
5. **Simultaneous attackers:** If multiple attackers target the same defender on the same tick, the lowest `EntityId` attacker claims the reaction slot; subsequent attackers record `BusyReactionActive`.

### 5. Paired Melee Choreography

In reciprocal melee combat:
- When both combatants are alive, melee-classified, actively targeting each other, unstaged, and the defender has a free visual slot:
- Candidate attacks: `c<wield>a1..5`.
- A variant is eligible only if the attacker model contains `c<wield>aN` AND the defender model contains the matching reaction clip.
- If multiple variants are eligible, one is chosen at random, never the variant the attacker played last, on the saved attack-variant stream (amended by amendment 1, ADR-0022 amendment 4; it was a rotation by saved round index).
- Lethal strikes conservatively fall back to ordinary attacks (`m<wield>a1`).
- The chosen attacker clip's `hit` event authoritatively sets the impact tick.

### 6. Diagnostics

`cotoroid-cli module run ... --combat-trace`:
- Formats `CombatRoundVisual` with tick, action, attacker, target, round, wields, attack clip, duration, impact offset, hit tick, reaction clip, and skip reasons.

### 7. Saved catalog identity (ADR-0031 amendment)

The combat catalog remains derived content rather than serialized world state.
Module loading and save restoration rebuild it through the same resource reader,
including when script execution is disabled. Every saved world's content manifest
records a SHA-256 digest of the canonical, sorted effective catalog entries
(attack clip, hit count, and damage/dodge/parry mappings for all wield columns).
The content fingerprint includes that digest using `cotoroid-content-v4`.
Restoration rejects changed effective mappings, including removal or malformed
tables that would otherwise silently replace authored reactions with fallbacks.
Equivalent tables with unchanged effective mappings retain the same identity.

This extends the native payload's content manifest within the protocol-v17
development change; payloads written before this amendment are incompatible.
Synthetic save/restore tests cover authored reaction playback, script-disabled
restoration, and changed, empty, or malformed catalog content.

### 8. Reciprocal attacks and recovery slots

Pair eligibility reads only the defender's front attack action, never an attack
behind a wait or another action. A pending attack remains busy. A committed
attack may receive a reaction during its visual recovery, after both its saved
animation-end tick and impact tick have passed, and before its round ends.
`RoundState.visual_end_tick` is saved with the round; an absent value is treated
as busy. This extends the unreleased v17 save contract. The animation-end tick
comes from the exact selected clip (or the existing unavailable-clip duration).
An authored paired reaction must fit within the remaining recovery interval;
otherwise selection uses an ordinary attack instead of truncating the exchange.
Paired `c<wield>aN` clips are excluded from the ordinary fallback list.
Gameplay rounds, dice, damage, hooks and cancellation rules are unchanged.
The defender's next attack/cast always takes visual precedence over a reaction.
Simultaneous pending attacks use ordinary clips; staggered attacks can use
authored paired clips during the other actor's recovery.

### 9. Save restoration of reaction scheduling

Pending defender reactions and active reaction reservations are simulation state:
both are serialized with `CombatState`. Each pending reaction retains its defender,
clip, authoritative start tick and duration; each reservation retains its defender
and end tick. Restoring during a swing therefore emits the same reaction at the
same impact tick and preserves arbitration against competing attackers.

Both fields use `serde(default)` for absent scheduling fields. The animation catalog itself remains
content-derived and is rebuilt and validated against the installed tables during
restoration. This amendment adds internal saved state without changing the native
save container or protocol version. Section 7's content-manifest change still
makes earlier v17 development payloads incompatible.


## Amendment 1 (2026-10-26): reactions at the hit, and for scripted and power victims

- **Status:** Accepted.
- **Amends:** section 4 (arbitration is one function now), section 5 (the variant rule: ADR-0022 amendment 4), and the rule that authored reactions begin with the exchange (`specs/combat.md` section 10; it was in the code and the spec, not in this ADR's text).
- **Does not change:** the protocol, the event shapes (`CombatRoundVisual`, `AnimationStarted`), the catalog, the save container. The saved state it adds is ADR-0031 amendment 7's.

### Decisions

1. **A reaction waits for the hit unless it is part of a paired clip.** Until now authored reactions started with the exchange and generic ones at the impact. Now only a reaction that belongs to a paired `c<w>a<k>` clip starts with the exchange; every other reaction, authored or generic, starts at the attack's `hit` event (the existing pending-reaction list; `an_authored_reaction_outside_a_pair_starts_at_the_hit_event`). A defender no longer flinches before the blow. The reservation of the defender's visual slot is made at the swing, as before, and a due reaction re-checks death, staging and busy actions (decision 9). The `reaction` of `CombatRoundVisual` reports the later `start_tick`. A paired exchange is pinned by `paired_melee_selection_is_random_and_never_repeats_the_last_variant` (the reaction event is in the exchange's first step).
2. **One scheduler.** `World::schedule_reaction(origin, target, attack_clip, hit, hit_offset, paired)` does the arbitration of section 4, the choice of `select_reaction`, the reservation and the pending entry, for every origin. The origin names the counter `CombatStats::reactions` (`combat`, `cutscene`, `power`, then `started`, `delayed` or `skipped_<reason>`).
3. **`CutsceneAttack` (ADR-0029 decision 7).** The attacker's clip is the first name of the animation's table entry that the model has, and its `hit` event (else `DEFAULT_HIT_TICK`) is both when the damage lands and when the target reacts: a damage reaction for a hit, critical or automatic-hit result, a dodge or parry (`select_reaction`'s miss branch) for `ATTACK_RESULT_MISS`, nothing for any other result. A call with no clip on the attacker's model shows no reaction (`presentation` counter `cutscene_reaction_no_clip`). The damage and the hit tick are unchanged. K1CP's calls mostly pass a constant the tables do not know (21 of 22 in the opening module's scripted fights), so most of them show no reaction; mapping those constants is ADR-0012's script-animation work.
4. **Force powers and grenades.** After the impact script of a cast that took effect (not a fake cast), every creature other than the caster that the script damaged in that step (a `Damaged` event of cause `Effect` whose source is the caster) plays the generic damage reaction **at the impact tick**, if arbitration allows. A power that deals no damage (a stun, a push that only applies an effect) shows no reaction, and damage that a `DelayCommand` applies later does not either. The caster's own animation is unchanged (ADR-0028; the conjure and cast sequence is a separate item).
5. **Bounds.** A reaction is a visual: none of this moves a roll, a damage amount, a hook or a round.

### Consequences

- The `AnimationStarted` of a defender's authored reaction moves from the swing's tick to the hit tick, and the event count of a fight drops a little where a delayed reaction finds its defender busy when it falls due (decision 9). Godot needs no change: the adapter (`crates/cotoroid-frontend/src/stepper.rs`) starts a reaction from its `AnimationStarted` event, which now arrives at the hit tick (generic reactions already did).
- Hashes of every run with combat or a scripted attack change.

## Amendment 2 (2026-10-26): a reaction is a visual and nothing else (measured)

- **Status:** Accepted (measured).
- **Why.** The playtest bot's completion rate fell after amendment 1, and the reaction changes were the first suspect.
- **What was checked.** Two throwaway builds of the tree at `5b64761`: one in which `schedule_reaction` books nothing (no reaction, no reservation), one in which authored reactions start at the swing again (the pre-amendment-1 timing). Seeds 3, 8, 13 and 16 of the bot, to the first town module, ended at the same ticks with the same outcomes and command counts as the build with amendment 1 (56,187, 55,767, 55,107 and 56,907 ticks, all `PlayerDied`).
- **Decision.** Nothing in the simulation reads the reaction state except the eligibility of a paired melee clip (`active_reactions` against the defender, section 5). A reaction never moves a roll, a `hit` tick, a queue, a hook or a round, and a delayed reaction that is dropped because its defender is busy when it falls due (decision 9) changes the event count and nothing else. A future change that makes a reaction hold or delay a defender's action is a gameplay change and needs its own ADR.
- **Not changed.** The protocol, the events, the catalog, the save container.

## Amendment 3 (2026-10-27): duel rounds half a round apart, and only a blow that can kill is lethal

- **Status:** Accepted.
- **Why.** Section 5 and section 8 were built and tested, but in real fights the paired clips never played: one scripted run had 25 melee-against-melee rounds and none was paired. (1) A defender is free only once its own swing has ended, and an authored reaction must then fit in what is left of its round. With 88-tick swings and reactions in a 180-tick round, two rounds that start at arbitrary offsets leave a window of about 4 ticks; the defender was always mid-swing, or had 67 or 21 ticks left. (2) The lethal fallback of section 5 counted any blow at least as large as the target's hit points, so a creature that cannot die (the opening duel's fighters have `Min1HP` and sit at 1 hit point) made every hit "lethal".
- **Amends:** section 5 (the lethal fallback), section 8 (when a reciprocal round starts), and amendment 2's "a reaction never moves a round" only in so far as a fighter's round now waits for its opponent's round, never for a reaction.
- **Does not change:** the protocol, the save schema (the new counters are `#[serde(default)]`), the dice, the round length, the clip choice among eligible variants (ADR-0022 amendment 4).

### Decisions

1. **The duel phase.** A fighter in reach of its target, with no round in progress, waits before starting one when: both wield melee weapons (`combat_wield` 1 to 4), neither is staged, and the target's front action is an attack on it whose round started fewer than `DUEL_PHASE_TICKS` (90, half a round) ago. It starts its round at that round's start plus 90. While it waits it stops walking and faces the target. The wait happens at most once per engagement: from then on the two rounds stay 90 ticks apart (two 180-tick rounds keep their offset, and an offset above 90 is corrected by the other fighter's wait). Each exchange then plays the attacker's paired clip while the defender, its swing over, answers with the authored reaction (`two_sword_fighters_settle_half_a_round_apart_and_trade_paired_clips`).
2. **Lethal means it can kill.** A blow is lethal for the fallback of section 5 only if the target has neither the plot flag nor `Min1HP`, and the damage is at least its hit points (`a_hit_on_a_creature_that_cannot_die_is_not_lethal_for_pairing`).
3. **Counters** (`CombatStats`, not hashed): `paired_rounds` and `duel_phase_waits` (ticks waited); `module run` prints both on the `combat:` line.

### Evidence and consequences

- A canonical run: 14 of the 23 melee-against-melee rounds play paired clips. A scripted duel alternates paired exchanges from its third round; the unpaired rounds are its first two (before the phase settles) and its last, and the opening of a later fight, where rounds restart every 14 to 20 ticks as they did before this change; that fight pairs once it settles.
- A fighter can lose up to 90 ticks once per engagement, so melee fights between two melee fighters take a little longer and later events can shift. Over the ten canonical runs the module changes, journal, deaths and party are unchanged (in one run, 25 deaths before and after; one attack that ended "actor dead" now ends "target dead", and 196 hit points are lost instead of 197) except one run, whose next module door comes 7 ticks later and whose uniform is a different item id (item ids follow every item created before, ADR-0025 amendment 3). Run hashes change.
- Playtest bot (`playtest sweep`, release CLI, default player, seeds 1 to 120, policy `endar-spire-v6`): the previous main completes 53 of 120 (67 `PlayerDied`), this change 60 of 120 (58 `PlayerDied`, 2 `Stalled`); 47 seeds change outcome either way. Both stalls are a known one (the bot idle before closed doors) with no combat in their last 4,000 ticks.
- The original's own scheduling of duel rounds is not known; half a round is the spacing that lets both clips of each exchange play whole. Provisional.

## Amendment 4 (2026-10-27): melee fighters stop at a gap between their bodies, not 2 m apart

- **Status:** Accepted (2026-10-27: in play, melee duellists stood too far apart, leaving a visible gap between the blades when they should clash).
- **Why.** ADR-0022 decision 5 gave every melee attack a reach of 2 m between the two creatures' centres (reone `kDefaultAttackRange` 2.0, KotOR.js `ActionPhysicalAttacks` 2.0; both reference engines ignore body size, and xoreos uses 1 m). The approach walks until the actor is within that reach and the round starts at once, so melee fighters stopped 1.93 to 2.0 m apart (measured on a scripted duel, on the player against soldiers and on later fights: 1,924 to 2,000 mm in nearly every round). The authored attack and reaction clips play in place, and at that distance the two swung blades stop short of each other. The two bodies (`creperspace` 0.4 m) touch at 0.8 m, so 1.2 m of air stood between them.
- **Data.** The sword rows of the base item table carry a short `prefattackdist` (0.5) and no `maxattackrange`; the ranged rows carry a long `prefattackdist` (20) and a `maxattackrange` above it. The tables do not say what the 0.5 is measured from. A gap of 0.5 m between the body edges puts two humans 1.3 m apart, which was tried and is too close: the lunging clips then pass through each other's bodies. The two duellists of the opening scene are placed by the content 1.56 m apart, and in a windowed look at 1.57 m the blades of the paired clips cross between the fighters (at 1.75 m they stop short, at 1.93 m they miss).
- **Decision.**
  1. A melee weapon carries a **gap** (`WeaponProfile::gap_mm`): its row's `prefattackdist`, never less than `MELEE_GAP_MM` (800 mm, provisional), and 800 mm for the unarmed default and for a row without the column. A ranged weapon has none.
  2. The reach of a melee attack with a gap is **the gap plus the two body radii** (`World::attack_range_mm`, radii as `body_radius_mm`: `creperspace`, else `perspace`, else `hitradius`), never more than the old `range_mm` (2 m). It sets both the start of a round and the approach goal. Two humans (0.4 m) stop 1.5 to 1.6 m apart; larger bodies stand farther apart, up to 2 m.
  3. A fighter with no body radius (no rules tables, no appearance row) and a profile without a gap (a synthetic test weapon) keep the 2 m centre distance; a ranged weapon keeps its `maxattackrange`. the `in_range` of an `Affordance` uses the same reach.
- **Amends:** ADR-0022 decision 5 (the melee reach of 2 m between centres).
- **Does not change:** the protocol, the save schema, the dice, the round length, the duel phase and the pairing rules of amendment 3, the animation clips and Godot (it draws the positions the core gives it).
- **Evidence.**
  - Pinned: `two_melee_fighters_stop_at_the_gap_plus_their_radii_so_the_blades_meet`, `without_a_body_radius_the_melee_reach_stays_the_old_two_metres`, `a_ranged_weapon_keeps_its_own_reach_whatever_the_bodies`, `the_attack_approach_still_reaches_melee_range_with_bodies` (`crates/cotoroid-core/tests/blocking.rs`); `the_melee_gap_is_pinned` and `a_melee_row_has_a_gap_never_below_the_least_and_a_ranged_one_has_none` (`weapon.rs`).
  - Real content: the two duellists stand 1,216 mm apart with a gap of 0.5 m and 1,574 mm with 0.8 m (they were at 1,932 mm).
  - Hashes: every canonical run's hash changes (the approach ends sooner and the first round of a fight starts a few ticks earlier or later). Outcomes do not: runs 2 and 3 have the same rounds, hits, criticals, misses, deaths and hit points lost before and after (run 3: 764 rounds, 499 hits, 196 hit points lost; paired rounds 14 and 12 as before), and the module changes and journal of runs 2 to 7 and 9c are the same (two runs enter the next module one tick later). The ids and words of the canonical scripts need no change.
  - Playtest bot (`playtest sweep`, release CLI, default player, seeds 1 to 30, policy `endar-spire-v6`, the old reach restored by a throwaway switch): 17 of 30 complete before and after (no stalls; individual seeds change outcome both ways).
  - The distance at which melee fighters stand is provisional; the original's own number is not known.

## Amendment 5 (2026-10-28): melee spacing of 0.6 m, scripted-fight reactions that start with the swing, and two-clip pools that may repeat

- **Status:** Accepted (2026-10-28: in the opening module the duelling fighters were still too far apart, the scripted fights looked wrong, and the baton swings alternated strictly). Evidence: a behaviour description (medium confidence, provisional) and a diagnosis trace.
- **Why.**
  1. Amendment 4 put humans 1.5 to 1.6 m apart (gap 0.8 m). The gap between the blades was still too wide.
  2. A scripted attack (`CutsceneAttack`) booked its defender reaction for the hit event (decision 3 of amendment 1) and as a damage flinch. In the opening module that delayed 18 reactions (`cutscene:delayed 18`), skipped 3 (`cutscene:skipped_busyreactionactive`), and a defender's waiting flinch cut the defender's own swing 8 ticks before it ended. The behaviour description says otherwise: the mapped defender clip is queued in the same operation as the attacker's, a requested success maps to the ready loop and a miss to a parry-type pose, positive requested damage and a critical result do not turn either into a flinch, and a lethal blow's pose is requested before the death.
  3. Amendment 4 and ADR-0022 amendment 4 exclude the swing played last from every pool. The behaviour description says the ordinary two-clip baton family chooses with no prior exclusion and can repeat, and keeps the exclusion for the five-clip saber family.
- **Amends:** amendment 4 decision 1 (the least gap), amendment 1 decision 3 (`CutsceneAttack`), and ADR-0022 amendment 4 (the variant exclusion).
- **Does not change:** the protocol (v25), the save schema and fingerprint, the dice, the round length, the duel phase and the pairing rules of amendment 3, the catalog, a reaction being a visual and nothing else (amendment 2), Godot.

### Decisions

1. **The least melee gap is 0.6 m** (`MELEE_GAP_MM` 600, was 800). A melee row's gap is still `max(prefattackdist, gap)`, so the sword rows (0.5 m) get 0.6 m. Two humans (0.4 m bodies) stop 1.3 to 1.4 m apart (was 1.5 to 1.6 m). Not below 0.5 m: the attack lunge reaches 0.68 m and the bodies overlap at 1.3 m (amendment 4). Pinned by `the_melee_gap_is_pinned`, `a_melee_row_has_a_gap_never_below_the_least_and_a_ranged_one_has_none` and `two_melee_fighters_stop_at_the_gap_plus_their_radii_so_the_blades_meet`.
2. **A scripted attack's reaction starts with the attacker's clip when the tables author it.** `CutsceneAttack` calls `schedule_reaction` with `paired = true`: a reaction taken from `combatanimations.2da` starts at the call tick, with the attacker's `AnimationStarted`; a generic fallback (`g<w>d1`, `g<w>g1`, `cdamages`, `cdodgeg`) keeps its timing, the hit event.
3. **A scripted blow that lands takes the mapped ready or parry response.** For `ReactionOrigin::Cutscene` and a hit, critical or automatic-hit result, `select_scripted_hit_reaction` takes the table's **parry** column for the defender's wield (it holds the ready loop or the parry pose of the pairing); only when that cell is empty or the model lacks the clip does the damage column apply, as before. The scripted damage does not change the choice. A miss keeps the parry-or-dodge rule. Pinned by `a_scripted_blow_that_lands_gets_the_mapped_ready_response_with_the_attack_clip` (damage 0 and 5), `a_critical_scripted_blow_takes_the_same_mapped_response`, `a_scripted_miss_starts_the_mapped_dodge_with_the_attack_clip` and `a_table_without_a_parry_mapping_gives_a_scripted_hit_its_damage_reaction_at_once`.
4. **A lethal scripted blow requests the pose first, then the death.** Nothing new is needed: the pose is booked at the call tick and the death lands at the hit tick, which cancels what is left of the reaction. Pinned by `the_pose_of_a_lethal_scripted_blow_is_requested_before_the_death`.
5. **The attacker's own clip owns its visual slot.** When `CutsceneAttack` starts the attacker's clip, the attacker's slot is reserved until the clip ends (`active_reactions`, the reservation map of section 4, no new state) and the reactions still waiting for the attacker are dropped. A reaction booked for it meanwhile finds the slot busy and is skipped (`cutscene:skipped_busyreactionactive`), so no reaction cuts a swing short. Pinned by `a_reaction_never_cuts_the_defenders_own_running_attack_clip` and `a_waiting_reaction_is_dropped_when_its_defender_starts_its_own_swing`.
6. **A family of two clips may repeat a swing.** `pick_attack_variant` excludes the swing played last only when the model has three or more clips of the family (the ordinary `a1..a5` choice; the paired choice counts the model's `c<w>a1..5`, not the subset that fits the round). With two clips it draws among both on every round. Three or more keep the exclusion. Pinned by `two_variants_may_repeat_a_swing`, `ordinary_attacks_pick_a_variant_the_model_has_and_never_the_last_one` and `paired_melee_selection_is_random_and_never_repeats_the_last_variant` (its model has a third, unmapped clip).
7. **Bounds.** A reaction is still a visual (amendment 2). The slot reservation of decision 5 changes which reactions are shown, not a roll, a damage amount, a hook or a round. The variant stream draws more often for two-clip families, which moves that stream (attack variants only; never the dice).

### Consequences

- Every canonical run's hash changes. Outcomes were compared run by run.
- Fights between two melee fighters start a little sooner (a shorter approach) and a two-clip fighter's swings vary.
- The rule that the defender's clip is queued together with the attacker's is now honoured for scripted fights as well; for real fights it was already the paired rule (amendment 3).
- Not done here: the second bolt of an ordinary ranged exchange and the ready stance for scripted fighters are presentation work.

## Amendment 6 (2026-10-29): melee spacing of 0.62 m

- **Status:** Accepted (2026-10-29: the 0.6 m melee gap was too close, so it is raised to 0.62 m). No protocol, save-schema or fingerprint change; hashes move wherever a melee fight is.
- **Amends:** amendment 5 decision 1. `MELEE_GAP_MM` is 620: two humans (0.4 m bodies) stop 1.32 to 1.42 m apart. A weapon row's larger `prefattackdist` still wins.
- **Tests.** `the_melee_gap_is_pinned` (620) and `two_melee_fighters_stop_at_the_gap_plus_their_radii_so_the_blades_meet` (1.32 to 1.42 m, 1.52 to 1.62 m, the 2 m cap).

## Amendment 7 (2026-11-17): a Jedi's deflection pose leads the bolt

- **Finding.** A deflected ranged attack was answered as a miss: `Resolution` did not record the deflection, so the defender's reaction was a dodge (or a parry only when the attack clip's row had a parry column) starting when the bolt arrived. The original requests the defender's deflection pose 110 ms or less before the bolt arrives.
- **Rule.** `Resolution.deflected` records a deflection. For a ranged attack deflected by a defender of wield 2 to 4, `select_deflection` picks the attack clip's parry column, else its dodge column, else `g<wield>g1`, and reports `ReactionKind::Parry` (the frontend already draws the deflect spark and glance bolt for that kind). The pose starts `DEFLECT_LEAD_TICKS` = 6 ticks (100 ms) before the bolt arrives, never before now or the shot's launch; once per bolt, since only the round's first attack books a reaction. Scripted results 8 and 9 from a ranged attacker take the same lead. A miss, a hit and melee keep their reaction at the hit tick.
- **Provisional.** The original's deflection clip and glance path.
- **Not built:** one playback rate for attacker and defender clips (both play at 1.0 today; a rate needs a protocol field).
- **Contract.** No protocol, save-schema or fingerprint change.

## Amendment 8 (2026-12-16, ADR-0015 amendment 33): the reach has no upper limit

- **Amends:** amendment 5 decision 1. The reach is the gap plus the two body radii, however large. The 2 m limit is gone; 2 m is the reach only where a fighter has no body radius.
