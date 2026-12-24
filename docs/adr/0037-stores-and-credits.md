<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0037: Stores and the party's credits

- **Title:** The UTM store template, the store as an entity with stock, `OpenStore` and the credit routines, the `Buy`, `Sell` and `CloseStore` commands, the pricing formula, credits items, the saved state, and protocol v19
- **Status:** Accepted (2026-10-26; the pricing and flag choices are provisional).
- **Date:** 2026-10-26
- **Protocol:** Bumps `PROTOCOL_VERSION` from 18 to **19**.
- **Amends (the amendment text is here and pointed to from those ADRs' status lines):**
  - ADR-0025 decision 8 ("Not done": `GetGold`, `GiveGoldToCreature`, `TakeGoldFromCreature`, `OpenStore`, `ChangeItemCost` are built) and Amendment 1 (the item commands gain three neighbours; `Item` gains `value`);
  - ADR-0013 decision 6 (three rows of the paused-command table);
  - ADR-0014 decision 2 (the `Interaction` class gains `Buy`, `Sell`, `CloseStore`);
  - ADR-0023 decision 3 (the party's credits are carried across a transition; an open store is closed by leaving the module);
  - ADR-0031 (Amendment 4: the saved commerce state; old checkpoints and the protocol check).
- **Spec:** `specs/stores.md`.
- **Builds on:** ADR-0009 (routines are bound by name and signature), ADR-0012 (the script phase), ADR-0019 (the player and the party), ADR-0025 (items), ADR-0006 (determinism).

## Context

`OpenStore` was on the fallback (43 K1CP call sites in 31 scripts); a shopkeeper in the first town module ends a conversation in it, and Phase 4 needs merchants. The credits did not exist either: `GetGold` (152 call sites), `GiveGoldToCreature` (162), `TakeGoldFromCreature` (138) and `ChangeItemCost` (6) were unbound, the saved `PT_GOLD` was only recorded, and a credits item sat in the pack like any other.

What the content and the references say:

- **The UTM** (`content stores` over both local profiles, identical on vanilla and K1CP): 38 winning templates in 20 modules, no global one; `BuySellFlag` 3 on 36 and 1 on 2; `MarkUp` 75 to 150 (100 on 31 of them), `MarkDown` 20 to 65 (25 on 24); 1,327 stock entries of which 158 `Infinite`, 237 distinct templates (233 readable), none with an inline item; every store has a `Tag`, none an `OnOpenStore` script. Fields follow reone (`UTM_ItemList`: `InventoryRes`, `Infinite`, `Repos_PosX`, `Repos_Posy`; commit `9417f636`) and KotorJS `ModuleStore` (commit `002dfe03`); the meaning of the `BuySellFlag` bits is PyKotor's format note (bit 0 the store buys, bit 1 it sells), which neither engine reads.
- **The registry** (`nwscript.nss` of both profiles): no `GetStore*` routine exists in K1. The relevant routines are `OpenStore(oStore, oPC, nBonusMarkUp, nBonusMarkDown)`, `GetGold`, `GiveGoldToCreature`, `TakeGoldFromCreature(nAmount, oCreatureToTakeFrom, bDestroy)` and `ChangeItemCost(sItem, fCostMultiplier)`. `GetGoldPieceValue` and `GetFactionGold` are declared and have 0 call sites.
- **The references.** reone does not implement `OpenStore` (`RoutineNotImplementedException`). KotOR.js opens a store menu; its prices are `cost + cost * rate` with `rate` the percentage times 0.01, which with `MarkUp` 100 would double every price, so Cotoroid does not take that formula; it takes from KotOR.js the item value (`GetGoldPieceValue`: `cost + addCost`), party-wide gold (`GiveGoldToCreature` adds to the party) and the credits item (`InventoryManager.addItem`: an item of base item `CREDITS` becomes party gold). The pricing is Cotoroid's own reading of the data, registered.
- **Item value.** The stored `Cost` of the stocked templates is not `basecost * itemmultiplier` of `baseitems.2da` (1 of 233 equal; above it for 231) and `Cost + AddCost` equals it for 50, so the table cannot give the value; the UTI's own fields do.

## Decision

1. **A store is an entity with stock.**
   - It is the `Store` entity the GIT `StoreList` has always made. `World.commerce` (`stores::Commerce`) holds one `StoreState` per store: template name, `MarkUp`, `MarkDown`, the two trade flags and the stock, a list of `StockEntry { item, infinite }`.
   - **Stock is items**: each entry's item is an ordinary item (ADR-0025) whose place is the store's inventory, so it keeps its template, tag, stack and properties and is visible to `Query::Inventory`. The module load reads the UTM (`Utm`, a typed view in `cotoroid-formats` with proptest and a fuzz target; the GIT instance's `ItemList` and rates replace the template's, like every other list) and makes the items in list order (`ItemLoader::load_store`). A missing or unreadable stock template is counted like any item template.
   - `Uti` gains `Cost` and `AddCost`. No other loader reads them.
2. **Routines** (5, `script/store_routines.rs`, bound by name and signature): `OpenStore`, `GetGold`, `GiveGoldToCreature`, `TakeGoldFromCreature`, `ChangeItemCost`. Answers:
   - `OpenStore` opens a store of the module for the party. An object that is not a store of the module is refused and counted. The customer is the `oPC` argument when it is a party member, else the leader (counted). The two bonuses are added to the store's `MarkUp` and `MarkDown` for that opening only. Another open store is closed first.
   - **Credits are the party's**. `GetGold`, `GiveGoldToCreature` and `TakeGoldFromCreature` act on the party's credits when the creature is the player or a party member; for any other object they answer 0 and change nothing, counted. A non-positive amount does nothing. `TakeGoldFromCreature` takes at most what the party has (counted when clamped); with `bDestroy` false the gold goes to the caller, and when the caller is a party creature the credits do not change at all.
   - `ChangeItemCost` sets a per-mille factor (the float times 1000, rounded once) for every item made from the template, replacing an earlier factor; a value that is not finite, negative or 1000 or above is refused and counted.
   - `GetGoldPieceValue` and `GetFactionGold` stay unbound (0 call sites).
3. **The open store and the commands.** One store can be open (`OpenStoreSession`: store, customer, bonuses). Protocol v19 adds three commands, all in class `Interaction`, all **at once** in phase 1 in submission order with the item commands, answered `Accepted { action: None }`, all admissible while paused, all for the leader (ADR-0014 decision 3 actor checks first):

   | Command | Refusals in order after the actor checks (`RejectReason::CannotTrade`) |
   |---|---|
   | `Buy { actor, store, item, count }` | `NoStoreOpen`, `WrongStore`, `BadCount` (0), `StoreDoesNotSell`, `NoSuchItem` (not in the store's stock), `NotEnoughStock`, `NotEnoughCredits` |
   | `Sell { actor, store, item, count }` | `NoStoreOpen`, `WrongStore`, `BadCount`, `StoreDoesNotBuy`, `NoSuchItem`, `NotPossessed`, `NotInPack` (worn, or more units than the stack), `PlotItem` |
   | `CloseStore { actor }` | none after the actor checks; accepted when nothing is open |

   A refused command changes nothing. An open store does not hold the clock, lock movement or close when the party walks away; it closes on `CloseStore`, on another `OpenStore` and on leaving the module. The `OnOpenStore` hook is not wired (0 stores have one).
4. **Prices** (`stores/pricing.rs`, integer arithmetic).
   - The value of one unit is the item's `Cost + AddCost`, read from the template the load read (or from the item itself when it carries its own fields, `Item::value`), times the `ChangeItemCost` factor, divided by 1000. An item the world knows no value for is worth 0 and trades for 0 (counted).
   - The player pays `value * (MarkUp + bonus) / 100` per unit and the store pays `value * (MarkDown + bonus) / 100` per unit, each rounded down with a floor of 1 when both the value and the rate are positive. A negative rate pays nothing.
5. **Buying and selling.**
   - **Buy.** A finite entry the buyer takes whole moves to the buyer's pack and leaves the stock; a part of it splits the stack; an infinite entry is copied (`count` at most the base item's largest stack, else `NotEnoughStock`). Units merge into the buyer's partial stacks. The `AcquireItem` hook runs as for any item that reaches a party member.
   - **Sell.** The item must be in the pack of a party member (not worn), not a plot item, with enough units. The units vanish when the store has an infinite entry of the same template, join a finite stack of it that has room, or start a new finite entry at the end of the stock, so a sold item can be bought back at the store's selling price. The `UnacquireItem` hook runs for the pack it left.
6. **Protocol v19** (`cotoroid-protocol`): `CoreCommand::{Buy, Sell, CloseStore}`; `RejectReason::CannotTrade(TradeRefusal)`; events `StoreOpened { tick, store, customer, credits, buys, sells, stock }`, `StoreClosed`, `ItemBought`, `ItemSold` and `CreditsChanged`; `Query::Store { store }` answering `QueryResult::Store(Option<StoreView>)` (stock with per-unit prices and what the store would pay for each item of the leader's pack) and `Query::Credits`; the types `StockView`, `PackOffer`, `StoreView`, `TradeRefusal`. `PROTOCOL_VERSION` is hashed into every snapshot, so **every recorded hash changes**. The snapshot itself does not change: credits and stores are read by query and reported by events.
7. **Credits items**. An item whose base item is the one the registry names `BASE_ITEM_CREDITS` (57) that reaches a party member's pack, by a script's `CreateItemOnObject`, `GiveItem`, `ActionGiveItem`, a take from a container or a transfer, **is not an item**: its units are added to the party's credits and the item is destroyed (reports `CreditsChanged`; a take also reports `ItemMoved`; no acquire hook runs). Such an item on a creature outside the party stays an item.
8. **The party's credits** start at the saved `PT_GOLD` of an original save (the party record), then at 0, until something changes them; they are carried across a transition with the other party facts and the `ChangeItemCost` factors; a module's stores stay with its module and an open store is closed by leaving it (`StoreClosed` among the events of the tick).
9. **Saved state** (ADR-0031 amendment 4). `World.commerce` is serialized with `skip_serializing_if = "Commerce::is_default"` and each of its fields is skipped at its default, `Item.value` is skipped at 0, so a world that never met a store or a credit saves **the bytes it saved before this ADR**: the payload of a checkpoint of the opening module at tick 4,000 has the same SHA-256 under protocol 18 and 19. The content fingerprint is unchanged (the stock templates are named item templates, already in the manifest).
10. **Tools.** CLI: `module run ... --buy TICK:STORE:ITEM[:COUNT] --sell TICK:[STORE:]ITEM[:COUNT] --close-store TICK --store-trace`, the stores line of `module load`, the store report after a run, and `content stores` (the UTM figures above). The Godot adapter compiles against v19 and does not draw a store panel (NOT RUN).

## Consequences

- **Old Cotoroid saves are refused.** `restore_world` checks the protocol first (ADR-0031 decision 5, no migration), so every `.cotsav` made under protocol 18 now fails with `protocol:18` whatever the commerce field does. What the field guarantees is that a *new* checkpoint of a world without stores is byte-identical to the old one, so a later decision to read v18 saves (a migration that rewrites the header and the snapshot hash) would need nothing in the payload. Checkpoints that are needed must be made again.
- **Hashes.** Every run hash changes with the protocol version. Beyond that, runs that reach a credits item or a store change: the opening-module runs 2 to 5 by two `CreditsChanged` events and two items fewer (the credits items a script creates for the player), runs 6 and 7 also by the stock items of the stores they load (item handles shift). Module changes and journals are unchanged.
- Routines: five more world routines are bound.
- The synthetic `nwscript.nss` declares the five routines.
- `Uti` gains two fields, `Item` one, `ItemRefusal` one variant (`CreditsAbsorbed`), `ItemReport` five counters.

## Alternatives considered

- **Stores as a separate object kind with their own item type.** Rejected: the item layer already gives stacks, tags, hooks and queries; a second kind would duplicate it.
- **Stock made on first open.** Rejected: the store's items would not exist for `GetObjectByTag`-style reads or for a checkpoint before the first open, and the lazy path would hide the effect on item handles instead of removing it.
- **KotOR.js's price formula** (`cost + cost * rate / 100`): rejected, it doubles the price at the common `MarkUp` of 100.
- **`basecost * itemmultiplier` as the value:** rejected, the stored `Cost` differs from it for 232 of 233 stocked templates.
- **Credits per creature:** rejected, KotOR.js and the saved party table keep one number for the party.
- **A store that pauses the game and locks the party:** not built; the frontend decides how to present the panel, the core only needs the open state.
- **Reading old checkpoints through a protocol window:** a shared-contract change of ADR-0031 decision 5; not done here.

## Amendment 1 (2026-11-08): which bit of `BuySellFlag` is which

Bit 0 means the store sells to the player and bit 1 means the store buys from the player, the reverse of decision 1's first reading. Flag 1 appears on two stores of the data, and both are shops: a pazaak card seller in a cantina (13 stock entries) and an Enclave shop (40). Original play has the player buying cards from the first; under the old reading neither could sell anything. PyKotor's can-buy bit is read as the player's side. Neither reference engine reads the bits, and the original has not been observed: whether a flag-1 store really refuses the player's items is provisional.

`StoreState` keeps the two values in the same serialized order and under the same names (`buys` holds bit 0, `sells` holds bit 1) through `serde(rename)`. The save format and its bytes do not change, no protocol bump is needed, and a save written earlier reads correctly. Stores with flag 3 (36 of 38) are unaffected.

## Amended by ADR-0058 (2026-11-20): one party pack

An item that reaches a party member goes into one pack, held by the module's player character, and stacks merge across the party (`docs/adr/0058-one-party-pack.md`).
