<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Stores and the party's credits

Implementation: `crates/cotoroid-core/src/stores/` (`mod.rs`: the types, open and close, the credits; `pricing.rs`: the price arithmetic; `view.rs`: the store as a frontend sees it and the sale checks; `commands.rs`: `Buy`, `Sell`, `CloseStore`), `crates/cotoroid-core/src/script/store_routines.rs` (routines), `items/load.rs` (`ItemLoader::load_store`, the UTM at module load), `items/ops.rs` (credits items), `cotoroid-formats` `utm.rs` (the UTM view) and `uti.rs` (`Cost`, `AddCost`), `cotoroid-protocol` (protocol v19), `apps/cotoroid-cli/src/module_stores.rs` and `content_stores.rs`.
Decision: ADR-0037. Builds on ADR-0025 (items), ADR-0009 (routine binding), ADR-0013 and ADR-0014 (commands, classes, the paused table), ADR-0031 amendment 4 (saved state).
Tests: `crates/cotoroid-formats/tests/utm.rs` and `uti.rs` (+ `fuzz/fuzz_targets/utm.rs`); `crates/cotoroid-core/tests/stores.rs`; unit tests in `stores/pricing.rs`; `crates/cotoroid-protocol` `v19_store_types_json_round_trip`; `apps/cotoroid-cli/src/module_stores.rs`.
CLI: `content stores`; `module load <m>` prints the stores of the module; `module run <m> ... --buy TICK:STORE:ITEM[:COUNT] --sell TICK:[STORE:]ITEM[:COUNT] --close-store TICK --store-trace`.

Provisional choices are marked provisional where they appear.

## 1. The UTM

A store template is a GFF `UTM ` file; `Utm::from_gff` is a lenient typed view (no required field; a field of the wrong wire type is dropped with a note; resrefs lowercase).

| Label | Type | Read as |
|---|---|---|
| `ResRef` | CResRef | the template's own name |
| `Tag` | CExoString | the tag `GetObjectByTag` finds the store by (the entity's tag) |
| `MarkUp` | INT | percentage of an item's value the player pays |
| `MarkDown` | INT | percentage of an item's value the store pays |
| `BuySellFlag` | BYTE | bit 0 the store sells to the player, bit 1 the store buys from the player (ADR-0037 amendment 1: the two flag-1 stores of the data are shops with stock to buy; PyKotor's note says "can buy", which is the player's side; neither reone nor KotOR.js reads the bits) |
| `OnOpenStore` | CResRef | read, not run (0 stores have one) |
| `ItemList` | List | the stock: `InventoryRes` (CResRef, an item template), `Infinite` (BYTE), `Repos_PosX`, `Repos_Posy` (ignored); an entry without `InventoryRes` that has `BaseItem` is an item with its own fields (a saved store) |

The GIT `StoreList` entry names the template (`ResRef`) and the position. Its fields win over the template's, and an `ItemList` of the instance replaces the template's.

**Figures** (`content stores`, the same on `k1-vanilla` and `k1-patched`): 38 winning templates in 20 modules, none global; `BuySellFlag` 3 on 36 and 1 on 2; `MarkUp` 75 (1), 80 (3), 100 (31), 110 (1), 140 (1), 150 (1); `MarkDown` 20 (1), 25 (24), 40 (9), 65 (4); 1,327 stock entries, 158 infinite, none inline; 237 distinct stock templates, 233 readable (4 missing); every readable one has `Cost` above 0, 232 have `AddCost` above 0, none stacks above 1; every store has a tag, none an `OnOpenStore`.

## 2. Routines

| Routine | Answer |
|---|---|
| `OpenStore(oStore, oPC, nBonusMarkUp, nBonusMarkDown)` | opens the store for the party; not a store of the module: refused, counted (`open_refused`); `oPC` not a party member: the leader (counted); the bonuses are added to the store's two rates while it is open |
| `GetGold(oTarget)` | the party's credits for the player or a party member, else 0 (counted) |
| `GiveGoldToCreature(oCreature, nGP)` | party member: credits plus `nGP` (a non-positive amount does nothing), `CreditsChanged`; else nothing, counted |
| `TakeGoldFromCreature(nAmount, oCreature, bDestroy)` | party member: credits minus `min(nAmount, credits)` (counted when clamped), `CreditsChanged`; `bDestroy` false and a party caller: no change; else nothing, counted |
| `ChangeItemCost(sItem, fCostMultiplier)` | per-mille factor for the template, replacing an earlier one; not finite, negative or at least 1000: refused, counted |

K1CP call sites: 43, 152, 162, 138, 6. The K1 registry has no `GetStore*`; `GetGoldPieceValue` and `GetFactionGold` have 0 call sites and are not bound.

## 3. Prices

Integer arithmetic, rounded down, floor of 1 for a positive value and rate:

```
value  = (Cost + AddCost) * factor / 1000          factor = 1000 unless ChangeItemCost changed the template
player pays  = value * (MarkUp   + bonus) / 100    per unit
store pays   = value * (MarkDown + bonus) / 100    per unit
```

`Cost + AddCost` is the UTI's own fields, read from the template the load read (or from the item when it carries its own, `Item::value`). **Persuade is absent from the price** (2026-11-05, medium confidence: value times the sum of the store percentage and the per-visit adjustment, divided by 100, truncated, for a nonnegative combined percentage whose product fits in 32 bits). The code already does exactly this; a dialogue branch can supply a per-visit adjustment on its own (`OpenStore`'s bonuses). **One deliberate difference:** `percent_of` keeps a floor of 1 credit for a positive value and rate, where the behaviour description says only truncation. Other inputs (negative percentages, overflow) are unspecified there.
With the common rates (`MarkUp` 100 or 110, `MarkDown` 25) the player pays about the stored value and sells for a quarter of it. Why not `basecost * itemmultiplier` of `baseitems.2da`: it equals the stored `Cost` for 1 of 233 stocked templates.

## 4. Commands (protocol v19)

All three: class `Interaction`, at once in phase 1 (in submission order with the item commands), `Accepted { action: None }`, admissible while paused, leader only (`NotInParty`, `NotLeader`, `ActorDead`, `NotCommandable`, `InputLocked` first).

| Command | Does | Refusals in order (`CannotTrade`) |
|---|---|---|
| `Buy { actor, store, item, count }` | takes `count` units of a stock item for `count` times the price | `NoStoreOpen`, `WrongStore`, `BadCount`, `StoreDoesNotSell`, `NoSuchItem`, `NotEnoughStock`, `NotEnoughCredits` |
| `Sell { actor, store, item, count }` | gives `count` units of a pack item for `count` times the store's price | `NoStoreOpen`, `WrongStore`, `BadCount`, `StoreDoesNotBuy`, `NoSuchItem`, `NotPossessed`, `NotInPack`, `PlotItem` |
| `CloseStore { actor }` | closes the open store | none; accepted when none is open |

- **Buy.** A finite entry bought whole moves its item to the buyer and leaves the stock; a part of it splits the stack; an infinite entry is copied, at most the base item's largest stack at once. Units merge into the buyer's partial stacks.
- **Sell.** The item must be in the pack of a party member, not worn, not a plot item, and `count` must not exceed its stack. The units vanish into an infinite entry of the same template, join a finite stack of it with room, or become a new finite entry at the end of the stock.
- Events: `StoreOpened` (the stock with prices, the credits, the flags), `StoreClosed`, `ItemBought`, `ItemSold`, `CreditsChanged`. Queries: `Query::Store { store }`, `Query::Credits`.
- An open store does not hold the clock, lock the party or close when the party moves away.

## 5. Credits

One number for the party. It starts at `PT_GOLD` of an original save (the party record), else 0, and is carried across a transition with the party. An item whose base item is `BASE_ITEM_CREDITS` (57) that reaches a party member's pack (create, `GiveItem`, `ActionGiveItem`, a take from a container, a transfer) becomes credits and is destroyed.

## 6. Saved state

ADR-0031 amendment 4: the commerce state and `Item.value` are skipped while at their default, so a world without stores and credit changes saves the old bytes. Stock templates are named item templates in the content fingerprint.

## 7. Not done

The store panel of the Godot frontend, the `OnOpenStore` hook, pausing or locking the party while a store is open, a buy-back price different from the selling price, store gold, `GetGoldPieceValue`, `GetFactionGold`, identification and item-property pricing beyond `Cost + AddCost`, restocking, the Pazaak card items (a card item is an item).

## 8. CLI words

`--buy TICK:STORE:ITEM[:COUNT]` (STORE `#N`/`N` or a tag; ITEM `#N` or a tag among the stock at the load), `--sell TICK:ITEM[:COUNT]` (the module's only store) or `TICK:STORE:ITEM[:COUNT]`, `--close-store TICK`, `--store-trace`. An entity word that names nothing at the load is resolved at its tick like `--take` (`module_deferred.rs`). A run that touched a store or the credits ends with the store report (`stores at the end`, `store counters`, `store commands`, `store notes`).
