<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0035: Playtest queries and public observation boundary

- **Title:** Playtest queries, explicit level-up choices, item options and public observation boundary
- **Status:** Accepted
- **Status note:** Renumbered at merge. This ADR was written against protocol 16 (v17), but ADR-0036 (combat reactions) landed on `main` first and took v17, so the playtest additions are protocol **v18**. Native Cotoroid saves written at v17 are refused at v18 (`world_save` checks the header protocol version; ADR-0031). The content fingerprint (`cotoroid-content-v4`) is unchanged: the queries add no saved world state and no content digest.
- **Date:** 2026-10-24
- **Amends:**
  - ADR-0010 (module world protocol: increments `PROTOCOL_VERSION` from 17 to 18)
  - ADR-0016 (read-only queries: adds `CharacterStatus`, `Journal`, `DefaultLevelUpChoices`, `ItemOptions`, `DialogueIdentity`)
  - ADR-0026 (level-up progression: exposes pure default level-up choices query)
- **Spec:** `specs/protocol.md`, `specs/dialogue.md`, `specs/creature.md`, `specs/items.md`

## Context

A headless playtest bot requires semantic perception of world and game state to navigate modules, resolve combat, heal, equip gear, advance dialogue and take character levels, while remaining strictly subject to simulation authority (PLAN §6).

Under Cotoroid's core contracts:
1. The authoritative simulation is a headless Rust core (`cotoroid-core`).
2. The core contract is `step(commands) -> (events, snapshot)` at a fixed tick.
3. Read-only pure queries complement snapshots and events for derived data (`Query` / `QueryResult`). Queries take no camera parameter, never run scripts, do not draw random numbers or advance time, and are not hashed (ADR-0016).
4. Simulation crates must have no global mutable state, no wall-clock time, and no unseeded RNG (AGENTS.md rule 6).
5. The playtest bot must perceive the world exclusively through public protocol commands, events, snapshots and read-only queries. It must never receive `&World`, `&mut World`, script handles, or backdoor engine access.

In addition, the bot requires:
- Character status (health, alive/dead state, pending level, effective skill ranks, and current action queue state).
- Journal quest states (sorted by normalized tag).
- Explicit level-up choices: rather than an opaque automatic fill during `step()`, the bot must submit explicit class, skills, feats and powers in a `LevelUp` command, matching what the automatic fill would have chosen without silently altering choices.
- Item options: activation powers, talent category from `spells.2da`, normalized use classification (`HealingItem`), target kinds, charges/stack size, and per-slot equipment comparisons (weapon attack bonus then damage range; armor effective defense).
- Dialogue identity: current DLG resref and entry index to correlate with static plot graph nodes.

## Decision

### 1. Protocol Bump to v18

`PROTOCOL_VERSION` is incremented from 17 to **18**.

### 2. New Read-Only Queries and Results

In `cotoroid-protocol`:

```rust
pub enum Query {
    // ... existing variants ...
    /// (v18) Character status: health, alive state, pending level, derived skills, and active action.
    CharacterStatus {
        actor: EntityId,
    },
    /// (v18) Journal quest entries in stable alphabetical order by lowercase tag.
    Journal,
    /// (v18) Default level-up choices computed by the rules progression policy for one pending level.
    DefaultLevelUpChoices {
        actor: EntityId,
    },
    /// (v18) Item activation, use category, target kinds, stack/charges, and slot equipment comparisons.
    ItemOptions {
        actor: EntityId,
        item: ItemId,
    },
    /// (v18) Active conversation resource identity and entry index for plot graph binding.
    DialogueIdentity,
}

pub enum QueryResult {
    // ... existing variants ...
    CharacterStatus(Option<CharacterStatusView>),
    Journal(Vec<JournalEntryView>),
    DefaultLevelUpChoices(Result<LevelUpChoices, LevelUpRefusal>),
    ItemOptions(Option<ItemOptionsView>),
    DialogueIdentity(Option<DialogueIdentityView>),
}
```

### 3. Query Shapes and Pure Evaluation

All query views serialize deterministically and contain stable collection ordering:

1. **`CharacterStatusView`**:
   - `actor: EntityId`
   - `alive: bool`
   - `current_hp: i32`, `max_hp: i32` (`max_hp` is the derived maximum, `World::max_vitality`: the stored sheet figure plus Constitution changes and passive feats such as Toughness, what healing stops at; clarified 2026-11-11, before which it carried the stored base)
   - `pending_level: Option<u32>`
   - `skills: BTreeMap<i32, i32>` (effective skill value from `DerivedValues` by `skills.2da` row)
   - `current_action: Option<CurrentActionView>`: action id, action kind (`ActionKind`), phase (`ActionPhase`: `Queued`, `Approaching`, `Executing`, `Committed`), and target (`ActionTargetView`: `Entity` or `Position`).

2. **`JournalEntryView`**:
   - `tag: String` (lowercase normalized tag)
   - `state: i32`
   - Ordered alphabetically by tag.

3. **`DefaultLevelUpChoices`**:
   - Evaluates pure level planning via `plan_level` using default class from the creature's sheet progression.
   - Returns explicit `LevelUpChoices`:
     - `class: Some(class_row)`
     - `skills: plan.skills`
     - `feats: plan.picked` (automatically granted feats from `plan.granted` are omitted)
     - `powers: plan.powers`
     - `fill_automatic: false`
   - If the actor has no sheet, is dead, has no pending level, or lacks rules, returns the corresponding typed `LevelUpRefusal`.

4. **`ItemOptionsView`**:
   - `item: ItemId`
   - `activation_power: Option<i32>` (from `item_activation_spell`)
   - `raw_talent_category: Option<i32>` (`spells.2da` `"category"` cell parsed with `parse_int`, supporting hex `0x` and decimal)
   - `use_category: ItemUseCategory` (`HealingItem`, `Other`, `Unknown`)
   - `legal_target_kinds: LegalTargetKinds` (`self_target`, `creature`, `placeable`, `door`, `item`)
   - `charges: Option<i32>`
   - `stack_size: u32`
   - `equipment: Vec<EquipmentSlotOption>`: for each eligible slot, `legal: bool` and `comparison: Option<i32>`.
     - Weapon comparison: attack bonus difference (candidate - equipped), then damage range / halves difference.
     - Armor comparison: effective defense difference (candidate total defense - equipped total defense).
     - Empty slot: candidate vs unarmored / unarmed base.
     - Equal or incomparable items yield 0.

5. **`DialogueIdentityView`**:
   - `resref: String` (lowercase DLG resref)
   - `entry: u32` (active entry index)
   - `conversation_id: ConversationId`

### 4. Healing-Item Classification

Inspection of the baseline KotOR I / K1CP `spells.2da` table demonstrates that standard medpacs, advanced medpacs, life support packs and related recovery items invoke spells configured with:
- `hostilesetting == 0` (non-hostile)
- `category == 0x1408`

Therefore, for V1:
- An activation power with category `0x1408` and `hostilesetting == 0` is classified as `ItemUseCategory::HealingItem`.
- All other categories remain `Other` or `Unknown`.
- Classification never checks item names, tags, labels, or impact script names.
- Inferring healing solely from non-hostile is forbidden.

### 5. Query Purity Guarantees

Executing `World::query` never mutates RNG state, scheduler state, performance counters, action queues, entities, or save game state. Repeated queries against a world produce no divergence in subsequent simulation steps.

### 6. Public Observation Boundary

The `cotoroid-playtest` crate defines an observation boundary:
- Observation input: `WorldSnapshot`, previous tick's `CoreEvent`s, `ModuleView`, requested `QueryResult`s, and read-only content `PlotGraph`.
- Decision output: requested queries (up to 2 query rounds per tick), core commands (`CoreCommand`), and structured decision reasons.
- The policy has no access to `World`, file systems, or resource managers.

## Amendment 1 (policy `endar-spire-v9`): the end of a run and the 4A mechanics

No protocol or query change. Two decisions:

1. **A run ends when the party is down, not when the player is.** The runner ends with `TerminalOutcome::PartyDown` when the last step carried `CoreEvent::PartyDown` or no member of `control.party` is alive in the snapshot (a world that lists no party is judged by its player). A dead player with a living companion plays on (the core hands the lead over, ADR-0027 amendment 8). `PlayerDied` stays in the enum so that older recordings and sweep summaries still read; the exit code of `PartyDown` is 1. Replays do not use the outcome (they compare digests), so every recording replays as before.
2. **The policy may use what a player has**, through commands and queries it already had: `ModeAttack` for a new attack order (the first mode of a fixed list the leader is not known to be refused, learned from `CannotAttack(ModeUnavailable)` and forgotten when the leader's equipment changes); `UseItemAt` for a grenade at the floor in the middle of a group; `Equip` for a pack body armour that the `ItemOptions` comparison rates higher and the equip rules allow; `UseItem` on a low companion; no walk to a trigger that `WorldSnapshot::traps` lists. It does not use `Rest` (a Cotoroid addition), powers, stealth or skills. Still protocol-only: nothing reads the core.

Two rules of the observation boundary follow from the sweeps. An item-options answer arrives alone, so the round that receives it decides nothing (`item_options_read`) and the decision is made on the next tick with the full view. An item whose options were asked for by the grenade rule is not asked for again, whatever the answer. The numbers (grenade distances, the 35 and 60 percent of the companion rule) are the bot's own and carry no game meaning.

## Amendment 2 (2026-10-31, policy `endar-spire-v10`): the bot loots bodies

No protocol or query change. Bodies now lie 30 s before they fade into a bag (ADR-0025 amendment 6 note), so a bot that looted only placeables passed most packs by. The bot now loots bodies as a player does.

- **The rule (priority 7b, before placeable containers).** A creature affordance with `OpenContainer` (a body that still holds a pack, `World::has_remains`), within sight or 10 m and not yet visited, is the target. Out of reach: `Interact` (walk there and open). Beside a body the policy has opened: `TakeAll`, and the body is visited. The affordance carries no open state for a creature, so the policy remembers the bodies it sent an `Interact` to; a body not reached after three orders (`BODY_TRIES`) is left.
- **Tests** (`crates/cotoroid-playtest/tests/policy_rules.rs`): `a_body_with_a_pack_is_opened_then_emptied_before_it_fades`, `a_body_the_leader_never_reaches_is_left_after_three_tries`.
- **Measured** (seeds 1..16 to the first town module, default player): v10 with 30 s bodies completes 15 of 16; v9 with 30 s bodies 10 of 16; v9 with the old 3 s bodies 12 of 16.

## Amendment 3 (2026-12-13): a healing item is one that heals the one asked about

- Category 0x1404 (the droid repair kits of both games) counts as healing beside 0x1408, as the quick slots already had it (ADR-0047 amendment 6). It was left out of section 4 by mistake.
- `HealingItem` now also asks that the item fits the actor's body (`droidorhuman`, ADR-0030 amendment 10): a repair kit for a droid, a medpac for anyone else. For the other body it is `Other`. No protocol change: the same values, the same shape.
- **Why.** The bot, playing a droid in KotOR II, was refused a medpac and died with four repair kits in the pack.
- **Test.** `use_actions::a_droid_only_item_is_refused_to_a_non_droid_and_a_droid_heals_itself_with_it_adr30_a10`.

## Amendment 4 (2026-12-14): what an open store offers is compared with what is worn

- `PlaytestQuery` item options of an item in the stock of the **open** store now carry a `comparison` for each slot it would fit, as an item in the pack does. `legal` stays false: the item is not owned yet. No protocol shape change, so no version bump.
- **Why.** A player sees a store item's numbers beside the worn one's. The bot did not, so it never bought armour and died in a miner's uniform with its credits unspent.
- **Test.** `stores::what_the_open_store_offers_is_compared_with_what_is_worn_adr35_a4`.

## Amendment 5 (2026-12-14): a weapon is compared with the off hand it would have

- The main-hand `comparison` judged every weapon with the off hand of the weapon **in hand**: its two-weapon penalty, and no attack for the second end of a double weapon. It now judges the round each weapon would give. A double weapon brings its own other end, a weapon that uses both hands loses the left-hand one (and what that one adds to attacks), and any other keeps the left hand as it is. The effectiveness hint for a weapon in the pack (ADR-0047) uses the same off hand.
- **Why.** A pistol and a double-bladed weapon each rated above the other, so the bot swapped them every other tick until its run stalled.
- **Shape.** Same field, same meaning (positive is better). No protocol change.
- **Test.** `item_properties::of_two_weapons_one_is_the_better_whichever_is_held`.
