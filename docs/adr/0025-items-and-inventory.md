<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0025: Items, inventories and equipment

- **Title:** Items as world objects outside the entity space, the UTI reader, inventory and equipment places, container contents, the item routines and actions, the saved state, and the `equipped_weapon` function
- **Status:** Accepted (2026-10-23; the provisional choices are named in the text). Implemented in `crates/cotoroid-core/src/items`. Amended by Amendment 1 (2026-10-23, protocol v9; Accepted): the player's inventory and containers (commands, events, queries, content hooks, saved inventories). Amended 2026-10-23 by ADR-0030 (protocol v11): the item properties are decoded (`Item::props`; only the activation property is acted on), a use costs a charge or a unit of the stack, `ItemView` gains `usable`. Amended 2026-10-26 by ADR-0037 (protocol v19): `OpenStore`, `GetGold`, `GiveGoldToCreature`, `TakeGoldFromCreature` and `ChangeItemCost` are built (the "Not done" list of decision 8), an item of the credits base item becomes party credits when it reaches the party, `Item` gains `value`, and `Buy`, `Sell` and `CloseStore` join the item commands. Amended 2026-10-26 by Amendment 2 (protocol v20; Accepted): `ItemView` gains `text` (the item's name and description from the UTI; the talk-table references are state and in events, the resolved strings are presentation and in query answers only), and the snapshot hash does not depend on the talk table's text or language. Amended 2026-10-26 by Amendment 3 (no protocol change; Accepted): item handles are stable across a module change and never reused within a run (decision 1 said "within a world", A1.6 said "new handles"). Amended 2026-10-28 by Amendment 6 (no protocol change; Accepted): the body of a creature that died fades and its pack goes into a body bag at the body's slot with the next generation; saved state under the content fingerprint v11.
- **Date:** 2026-10-23
- **Amends (the amendment text is here and pointed to from those ADRs' status lines):** ADR-0020 (the container act of decision 5 now records the contents; the consequence "containers open without an inventory" no longer holds), ADR-0012 section 5 (a new kind on the action queues: `Action::Item`), ADR-0019 decision 6 (the source of equipment for the derived view: `equipped_weapon`). Builds on ADR-0009 (routines are bound by name and signature), ADR-0012 (queues and phases), ADR-0019 (the creature sheet; decision 5, no dependency on `cotoroid-rules`), ADR-0021 (loading original saves). **No protocol change** (the protocol version is unchanged; section 9 lists what a frontend would need) until Amendment 1, which opens protocol v9 with the item commands, events and queries.
- **Spec:** `specs/items.md` (the reference survey, the field table, the routine answers).

## Context

Until now a creature had no equipment and a container had no contents. `Interact` on a container only flipped its open state and counted it (ADR-0020). K1CP content reads items constantly: `GetBaseItemType` 13,055 call sites, `CreateItemOnObject` 2,958, `GetItemInSlot` 1,004, `GetItemPossessedBy` 676, `GetFirstItemInInventory` 532, `GetNextItemInInventory` 505, `ActionEquipMostDamagingMelee` 252 and `...Ranged` 244, `SetItemStackSize` 165, `GetItemStackSize` 151. Combat needs the weapon a creature wields. Saves carry inventories (`cotoroid-save` already lists `SaveGame::inventory_base_items`). The references agree on the file layout (reone `Creature::loadUTC`, `Placeable::loadUTP`, `Item::loadUTI`; KotOR.js `ModuleCreature` and `ModuleCreatureArmorSlot`; commits of `docs/UPSTREAM.md`) and differ on stacking, which is Cotoroid's own rule here.

## Decision

1. **Items are world objects, not entities and not plain values.**
   - Scripts hold items: `GetItemPossessor`, `GetNextItemInInventory`, `DestroyObject`, `GetTag` and the rest take and return objects. An item therefore has a handle that stays valid while the item exists and stops being valid when it is destroyed, which a value copy cannot give.
   - It is **not an entity**: it has no position, is not in the snapshot or the protocol's `EntityKind`, and no frontend sees it. Entities are the protocol's shared contract (ADR-0010) and an item entity would change it; items on the ground, pick-up and drops are not built. Making them entities later is a separate decision (section 9).
   - `ItemId(u32)` is the handle, never reused within a world. The VM handle of an item is `0x7E80_0000 | id` (`script/objects.rs`: high byte `0x7E`, bit 23 set, ids up to 2^23 - 1); `objects::decode` returns nothing for it, so every routine that is not item-aware treats an item as `OBJECT_INVALID`. The routines that take any object ask the item helpers first: `GetTag`, `GetIsObjectValid`, `DestroyObject`, `GetPlotFlag`, `SetPlotFlag`.
   - `World` gains one field, `items: ItemWorld` (the `ItemStore`, the static data, the counters).
2. **The item fields (`Item`, serde).** Read from a UTI by `cotoroid_formats::uti::Uti` (a typed view over a GFF; `BaseItem` is the only required field, every other optional field of a wrong wire type is dropped with a note, the absent labels are listed): `template` (the resref, lowercase; none for an item that carries its own fields, as in a save), `tag` (as stored), `base_item` (`BaseItem`, a row of `baseitems.2da`), `stack_size` (`StackSize`, at least 1, default 1), `charges` (`Charges`), `plot` (`Plot`), `identified` (`Identified`), `stolen` (`Stolen`), `properties` (the number of entries of `PropertiesList`: **counted only**, properties are not decoded or applied), plus `droppable` (the `Dropable` flag of the list entry that placed the item; true otherwise), `non_equippable` (`SetItemNonEquippable`) and `location`. Resrefs are lowercase at the load boundary. A fuzz target (`fuzz/fuzz_targets/uti.rs`) and a proptest cover the reader.
3. **Places.** An item is in exactly one place (`ItemLocation`): `Inventory(owner)` of a creature, the player or a placeable (a container), or `Equipped { owner, slot }` of a creature or the player. An inventory is ordered by arrival. A slot holds one item.
   - **The K1 slot list** is the `INVENTORY_SLOT_*` constants of `nwscript.nss` (`items/slots.rs`): head 0, body 1, hands 3, right weapon 4, left weapon 5, left arm 7, right arm 8, implant 9, belt 10, creature weapons left, right, body 14, 15, 16, creature armour 17, second set right and left 18 and 19. The flag of a slot is `1 << slot`; it is the bit of a `baseitems.2da` `equipableslots` mask and the struct id of an `Equip_ItemList` entry. The list is checked against the profile's registry at module load (`ItemReport::slot_constants_*`): on both profiles 13 of the 15 constants are declared (the two second-set slots are not in K1) and none disagrees.
   - **Reading the lists at load** (`items/load.rs`): a creature's `ItemList` and `Equip_ItemList`, a placeable's `ItemList`, from the template, replaced by the GIT instance's list when the instance has one (the rule of ADR-0019 decision 1). An entry names a template (`InventoryRes`, `EquippedRes`) or carries the item's fields (a save). An equipment entry's slot is its struct id when that is one slot flag, else the first slot the base item allows (reone `Creature::equip`; counted), and an entry whose slot is taken, or that has no slot, goes to the pack (counted). The entries of one list stay separate items.
   - Missing templates, unreadable templates, base items without a row and absent optional labels are **counted** in `LoadReport::items`, never errors.
4. **Rules and operations** (`items/ops.rs`; every one validates first, changes nothing when it refuses, and counts the refusal by `operation:reason`).
   - **Table.** The item layer reads `baseitems.2da` itself (`items/table.rs`; ADR-0019 decision 5 stands: no dependency on `cotoroid-rules`): `label`, `equipableslots`, `stacking` (the largest stack, at least 1), `rangedweapon`, `numdice`, `dietoroll`, `critthreat`, `crithitmult`, `weapontype`. The weapon columns are carried for combat.
   - **Create** (`CreateItemOnObject`): the template must be one the load found (section 8); a stackable item (`stacking` above 1) first fills the target's partial stacks of the same template, then starts new stacks of up to `stacking`; a non-stackable item is made once whatever `nStackSize` says (counted). The argument wins over the template's `StackSize`. Returns the first item touched.
   - **Equip:** the owner is a creature or the player; the item is in the owner's possession; *(2026-10-31: or, for a party member, in another member's pack; an item another member wears is still refused)* it is not `non_equippable`; its base item allows the slot; an item already in the slot returns to the pack; equipping the item already in the slot does nothing.
   - **Unequip, transfer** (`GiveItem`, give, take): the moved item merges into a partial stack of the same template in the target's pack (the source item is gone when all its units merge).
   - **Stack size:** `SetItemStackSize` clamps to `1..=stacking`.
   - **Destroy:** at once, whatever the delay; an entity's items are destroyed with it.
   - **The queue.** `ActionEquipItem`, `ActionUnequipItem`, `ActionGiveItem`, `ActionTakeItem`, `ActionEquipMostDamagingMelee` and `...Ranged` queue `Action::Item(ItemAction)` on the caller (a non-commandable caller refuses, counted). It completes in the tick it reaches the front; there is no equip animation and a give or take does not walk. It is not a committed kind (ADR-0015 decision 3): a steer cancels a queued one. `GiveItem` is immediate and takes the item from whoever holds it.
   - **Most damaging**: among the pack's items whose base item allows the main-hand slot and whose `rangedweapon` matches the routine, the highest `numdice * (dietoroll + 1)`, ties to the earlier item; a weapon in hand of the same kind and at least as damaging is kept. `oVersus`, the off-hand flag and item properties are not used (counted).
5. **`Interact` on a container.** The act of ADR-0020 decision 5 for `OpenContainer` is unchanged (open state, `OpenStateChanged`, `OnOpen`) and now also records the contents: one call, `World::note_container_opened(container, actor)`, which counts the open and keeps a `ContainerOpened { tick, container, actor, items: [(ItemId, base_item, stack)] }` (the first 256 per world, read by `World::item_stats().container_log`). That is "the contents as ids and counts"; **there is no transfer**: taking items out is not built, so an open changes no inventory. The protocol has no event for it, so a frontend cannot see it yet (section 9).
6. **Saved state.** `ItemStore` is a serde type (lists, not struct keys, ADR-0019 decision 7): `World::saved_items()` and `World::restore_items(store)` (items of an entity the world does not have are dropped and counted). Reading it back rebuilds the indexes from the items' own locations, so a stale list cannot break the invariants. The `ItemStore` is part of the Cotoroid save schema ADR (not yet written). **Loading original saves (ADR-0021):** `cotoroid-save` exposes only `SaveGame::inventory_base_items` (a sorted list of base item ids), which is not enough to fill an inventory; the loader that fills inventories maps a saved item struct to `Uti::from_struct` (which already reads the same fields inline) and calls `World::add_item`. Until the save reader exposes the item structs the count is recorded, not the items. `Uti::from_struct`, `Item::from_uti`, `World::add_item` and `World::update_item` are the public seam for that loader.
7. **The weapon function.** `pub fn equipped_weapon(world: &World, creature: EntityId) -> Option<ItemId>` in `cotoroid_core::items`: the item in the main-hand slot (`INVENTORY_SLOT_RIGHTWEAPON`); if that is empty, the first of the creature-weapon slots right, left, body; `None` is unarmed. The base item row it implies is `equipped_weapon_row(world, creature) -> Option<(ItemId, &BaseItemRow)>` (or `World::base_item_of(item)`), whose `dice`, `critical_threat`, `critical_multiplier`, `weapon_type` and `ranged` are the `baseitems.2da` columns. A creature without an equipped weapon, an unknown entity and an item whose base item has no row all give `None` from the row function. ADR-0019 decision 6's derived view reads equipment through these functions.
8. **Routines (19, `script/item_routines.rs`, bound by name and signature).** `CreateItemOnObject`, `GetItemInSlot`, `GetItemPossessor`, `GetItemPossessedBy`, `GetFirstItemInInventory`, `GetNextItemInInventory`, `GetBaseItemType`, `GetItemStackSize`, `SetItemStackSize`, `GetNumStackedItems`, `ActionEquipItem`, `ActionUnequipItem`, `ActionGiveItem`, `ActionTakeItem`, `GiveItem`, `ActionEquipMostDamagingMelee`, `ActionEquipMostDamagingRanged`, `GetHasInventory`, `SetItemNonEquippable`; and item branches in `GetTag`, `GetIsObjectValid`, `DestroyObject`, `GetPlotFlag`, `SetPlotFlag`. Answers: a non-item or stale object gives `OBJECT_INVALID`, 0 for the stack size, and `BASE_ITEM_INVALID` (read from the registry, fallback 256) for the base item; `GetItemInSlot` with a slot outside 0..31 gives `OBJECT_INVALID` (counted); `GetItemPossessedBy` matches the tag ASCII case-insensitively, searches the pack and then the equipment by slot, and an empty tag finds nothing; `GetFirstItemInInventory` and `GetNextItemInInventory` walk the pack, not the equipment, one cursor per owner; `GetHasInventory` is true for a creature or player and for a placeable with `HasInventory`.
   - **Where templates come from at run time.** The world holds no resource manager (ADR-0012), so a script can create only items from templates the load read: every inventory and equipment entry's template, every string constant that is the first argument of a `CreateItemOnObject` call in a loaded program, and, for the programs with a call whose template is computed, every other string constant of the program that names a template the stack holds (`ItemLoader::close_over_creates`; the way `ExecuteScript` targets are found). A template that none of them names is refused (`TemplateUnavailable`), returns `OBJECT_INVALID` and is counted by name. In the first module (K1CP): 39 call sites, 10 with a constant, 29 computed; 78 other constants of those programs were probed and 34 are templates; all 14 creates of a 5,000-tick run succeeded.
   - **Not done, with K1CP call-site counts:** `GetGold` 152, `GiveGoldToCreature` 162, `TakeGoldFromCreature` 138 (the party's credits are not built), `OpenStore` 43 (stores), `GiveXPToCreature` (not items), `GetModuleItemAcquired` 14 and the acquire and lose hooks (no `ScriptHook` for them; the protocol owns that enum), `CreateObject` 865 (no object creation), `CreateItemOnFloor` 4, `ActionPickUpItem` and `ActionPutDownItem` (0), `GetItemActivated` and the other activation routines (2), `GetItemHasItemProperty`, `GetItemACValue` (0; item properties are counted, not applied), `GetIdentified`, `SetIdentified` (0), `GetLastItemEquipped` (0), `ChangeItemCost` 6, `GetInventoryDisturb*` 2.
9. **No protocol change.** Items are invisible to frontends and the snapshot, so the determinism hash changes only through the scripts that now see items (the module runs change, section Consequences). What a frontend would need, for a later protocol bump decided with the inventory UI: an event `ContainerOpened { tick, container, actor, items }` (the record of section 5), a query `Inventory { owner }` returning `(item, base_item, stack, slot)`, and events `ItemMoved`/`ItemCreated`/`ItemDestroyed` (or an `EntityKind::Item` with entity items for the ground). Transfers need a command (`TakeItem`, `Equip`) with a class, reject reasons and a row in ADR-0013's paused table. None is designed here.

## Consequences

- Module runs change where content calls the newly implemented routines: the first module calls `CreateItemOnObject` 14 times in 5,000 ticks. Every recorded hash of it changes. The synthetic replay is unchanged (no items).
- Static frequency-weighted routine coverage rises from 69.31% to 74.94% of K1CP call sites (265,139 of 353,806) and from 68.86% to 74.58% of vanilla ones (250,647 of 336,059); core routines 111 to 130.
- `LoadReport` gains `items`; the load reads `baseitems.2da` (a missing table is counted) and, for each inventory entry, a UTI (their reads appear in the trace). The synthetic module has no `baseitems.2da`, so its missing-read list gains one name.
- A new fixture file and 19 declarations in the synthetic `nwscript.nss`: the engine refuses a handler that the registry does not declare (ADR-0009).
- `Action` gains a variant, so `is_committed` and the steering test list it (not committed).
- The combat part reads weapons through `equipped_weapon`; until a creature has a weapon item it is unarmed, which is also the case for the player (the player has no template and no save yet).

## Alternatives considered

- **Items as entities in `World::entities`.** Rejected for now: `EntityKind`, the snapshot and `EntityDescriptor` are protocol v7/v8 (ADR-0010); an item entity would put every inventory item in every snapshot and descriptor list (hundreds in the opening alone) for nothing a frontend uses yet. Kept possible: the item layer's API does not depend on the choice.
- **Items as values inside the creature sheet.** Rejected: scripts need object handles (`GetItemPossessor`, `GetNextItemInInventory` return items), and containers (placeables) have inventories but no sheet.
- **The base item table through `cotoroid-rules`.** Rejected here (ADR-0019 decision 5 and 21a's parallel change of the same dependency): a small view of seven columns in the core, replaced when the rules handle exists.
- **Reading every UTI of the stack at load.** Rejected: it would record thousands of reads per module for items no script creates. The constant scan finds the templates the content's programs name.
- **Merging list entries at load (reone `addItem`).** Rejected: the data lists entries; merging by resref would hide duplicates a test of the original could show.
- **Equip animation and the walk of give and take.** Not built: there is no per-action animation timing for items and the combat part owns the equip-in-combat cost.
- **A `ScriptHook` for acquire and lose.** Not added: the hook enum is protocol; counted as a gap.

## Amendment 1 (2026-10-23): the player's inventory and containers, protocol v9

- **Status:** Accepted (2026-10-23; the provisional choices are named in the text).
- **Supersedes:** decision 9 (no protocol change) and the consequences "containers open without an inventory" (decision 5) and "saved inventories are counted" (decision 6). Everything else stands.
- **Amends (pointers are added to those ADRs):** ADR-0013 decision 6 (four rows of the paused-command table), ADR-0014 decision 2 (the `Interaction` class gains the item commands), ADR-0016 decision 4 (two queries), ADR-0021 decision 3 (the player's inventory and equipment are applied, no longer counted), ADR-0023 decision 3 (the player's items are carried).
- **Spec:** `specs/items.md` section 9.

### A1.1 The protocol (v9)

The additions are marked "(v9)" in `cotoroid-protocol`. Item identity is the protocol's `ItemId(u32)` (the core's `items::ItemId` is the same type); items are still not entities and not in the snapshot.

| Addition | Shape |
|---|---|
| `ItemPlace` | `Inventory(EntityId)`, `Equipped { owner, slot }` |
| `ItemView` | `item`, `base_item`, `stack`, `tag`, `equip_slots` (the base item's `equipableslots` mask, 0 when unknown or not equippable) |
| `EquippedView` | `slot`, `item: ItemView` |
| `TakeRefusal` | `NotAContainer`, `NotOpen`, `Locked`, `OutOfRange`, `NoSuchItem`, `NotInContainer`, `Empty` |
| `EquipRefusal` | `NotACreature`, `NoSuchItem`, `NotPossessed`, `NotEquipped`, `NonEquippable`, `BadSlot`, `SlotNotAllowed` |
| `RejectReason` | `CannotTake(TakeRefusal)`, `CannotEquip(EquipRefusal)` |
| `ScriptHook` | `AcquireItem`, `UnacquireItem`, `InventoryDisturbed` |

### A1.2 The commands

All four are in `CommandClass::Interaction` (so a `NoClicks` or restrict lock and a conversation context refuse them as they refuse `Interact`), **act at once** (phase 1, no queued action, no animation, no tick cost) and are answered `Accepted { action: None }`. A refused command changes nothing.

| Command | Actor checks (ADR-0014 decision 3) | Then, in order | Paused (`apply`) |
|---|---|---|---|
| `TakeItem { actor, container, item }` | exists, in party, **leader**, alive, commandable, class lock | the container exists (`UnknownTarget`), is a placeable with an inventory (`NotAContainer`), is open (`NotOpen`), is not locked (`Locked`), is within the placeable range, 1.5 m on the ground (`OutOfRange`); the item exists (`NoSuchItem`) and is in this container (`NotInContainer`) | admissible |
| `TakeAll { actor, container }` | as `TakeItem` | the container checks; the container holds something (`Empty`) | admissible |
| `Equip { actor, item, slot }` | exists, in party (**not necessarily the leader**), alive, commandable, class lock | `World::check_equip`: a creature or the player (`NotACreature`), the item exists (`NoSuchItem`), is in the actor's possession, pack or another slot (`NotPossessed`), is not `SetItemNonEquippable` (`NonEquippable`), slot number 0..=31 (`BadSlot`), the base item's `equipableslots` has the slot (`SlotNotAllowed`) | admissible |
| `Unequip { actor, item }` | as `Equip` | `World::check_unequip`: the item exists, is held by the actor (`NotPossessed`) and is in a slot (`NotEquipped`) | admissible |

The paused rows follow the original, which allows equipping while paused (original play; ADR-0013 decision 6); whether it also allows taking is provisional. They have no queue mode, so there is no `Replace` form to refuse.

**Order inside a batch.** The item commands of one batch are validated and applied one by one, in submission order, in phase 1, before the other commands of the batch are validated; so an `Equip` sees what a `TakeItem` before it moved (`item_commands_run_in_order_within_a_batch`). Their events are held until every `CommandResult` of the batch is out, and come before the consequences of the other commands (ADR-0013 decision 2 stands: results first). This is the one place where validation of a later command reads state an earlier command changed; the invariant "validation reads only state phase 1 does not change" of `World::command_phase` is kept for every other command.

### A1.3 The events

- `ContainerOpened { tick, container, actor, reopened, items: Vec<ItemView> }`: from the act of `Interact` on a container (`OpenContainer`), after `OpenStateChanged` and before `InteractionCompleted`; `reopened` when the container was already open (`ContainerAlreadyOpen`). The locked case reports nothing (`Locked`, `OnFailToOpen`).
- `ItemMoved { tick, item, held_as, from, to, units }`: an item changed holder through `transfer_item_by` (a take, `ActionGiveItem`, `ActionTakeItem`, `GiveItem`). `held_as` is the item that holds the units afterwards (the stack they merged into, then `item` is gone).
- `ItemEquipped { tick, owner, item, slot, displaced }` and `ItemUnequipped { tick, owner, item, slot, held_as }`: from `equip_item` and `unequip_item`, so a script's `ActionEquipItem` reports too.
- Creation and destruction are **not** events: a frontend reads `Query::Inventory` again. The Godot panels refresh on every item event and on every container opening.

### A1.4 The queries

`Query::Inventory { owner }` answers `QueryResult::Inventory(Vec<ItemView>)`, the pack of a creature or the player or the contents of a container, in order, equipped items excluded; `Query::Equipment { owner }` answers `QueryResult::Equipment(Vec<EquippedView>)` by slot. Both are pure (ADR-0016 decision 2) and answer empty for an owner that holds nothing or does not exist.

### A1.5 The content hooks

K1 has them: the module labels `Mod_OnAcquirItem` and `Mod_OnUnAqreItem` and the placeable and door label `OnInvDisturbed` (the lists of `cotoroid-formats` `scripthooks.rs`), and the routines `GetModuleItemAcquired` (14 K1CP call sites), `GetModuleItemAcquiredFrom` (0), `GetModuleItemLost` (0), `GetModuleItemLostBy` (0), `GetInventoryDisturbType` (2), `GetInventoryDisturbItem` (2) and `GetLastDisturbed` (0). All seven are implemented (`script/item_hook_routines.rs`, 137 world routines now); `INVENTORY_DISTURB_TYPE_*` are read from the registry (added 0, removed 1; `STOLEN` is never returned: the core has no ownership).

- **Acquire** (`ScriptHook::AcquireItem` on the module): an item arrives in the inventory of a **party member** from another holder (take, give, transfer) or is created there; `GetModuleItemAcquiredFrom` is the previous holder, none for a create.
- **Unacquire** (`UnacquireItem` on the module): an item leaves a party member by a transfer; `GetModuleItemLostBy` is the member. A destroyed item is not an unacquire.
- **Inventory disturbed** (`InventoryDisturbed` on the container): once per item moved in or out of a container by a transfer, not for a create; `GetLastDisturbed` is the creature that did it, none for a script's `GiveItem`.
- An equip or an unequip changes nobody's possession and fires none. Each hook is queued due now in the tick it happens, only when the object has the hook (counted otherwise: `ItemStats::hooks`), and runs in the script phase with an `EventData::item` the routines read.

### A1.6 The player's items across a transition

The player is entity 0 of every module world but its items lived in the world they were taken in, so a transition lost them. `World::carry_player_items` (ADR-0023 `carry_from`, one call) replaces what the new world's player holds with what the old world's player held, pack in order then equipment by slot, with new item handles, and carries the item counters. A kept module restored by going back gets the same replacement, so the player's items are never duplicated by an old copy.

### A1.7 Saved inventories

`cotoroid-save` reads item structs into typed values (`items.rs`: `SavedItem` { struct id, `Dropable`, `Uti` }, `SavedItemList`, at most 4,096 per list, `SaveGame::inventory_items`, `SaveImage::inventory`). The core applies them (`items/saved.rs`, one call from the save overlay):

- `INVENTORY.res` becomes the **player's pack**, in file order (the party is the player alone until the party exists); the player struct's own `ItemList` is appended (none in original saves);
- the player's `Equip_ItemList` becomes its **equipment**, read first as for creatures at module load: the struct id is the slot flag; an id that is not one slot puts the item in the first slot its base item allows; a taken slot or no slot puts it in the pack (all counted in `SavedItemsReport`);
- the items of the saved GIT's **creatures and containers** are read by the module load itself (an instance's inline list replaces the template's, decision 3), so they were already applied; the report's `git.item_list` and `git.equip_item_list` now count only lists of other kinds (stores), as `git.item_list:storelist`;
- companions' items (`AVAILNPC*.utc`) wait for the party. Original saves hold thousands of pack items and equipped items on their players, none unusable.

### A1.8 The tools

CLI: `module run ... --take TICK:CONTAINER[:ITEM|all] --equip TICK:ITEM[:SLOT] --inventory --item-trace` (`module_inventory.rs`); the `take words` and `equip words` it prints are the headless Godot `--take=` and `--equip=` options. Godot: the container panel (opened by `ContainerOpened`, Esc or Close shuts it), the inventory panel (key I), both in `scripts/inventory_panel.gd`; `CotoroidWorld` gains the calls of `world/inventory_api.rs`. The Godot adapter now attaches the profile's module source and, on `ModuleChanged`, rebuilds its scene (ADR-0023); the headless Godot hash equals the CLI hash for a two-module run on both profiles.

### A1.9 Consequences

- Protocol v9: `PROTOCOL_VERSION` is hashed in every snapshot, so every recorded hash changes. Item events and container events are in the event stream and so in the hash; the module runs change only through them and through the content's `OnInvDisturbed` scripts that now run.
- `RejectReason`, `CoreEvent`, `Query`, `QueryResult`, `ScriptHook` and `CoreCommand` gain variants (all `non_exhaustive`).
- The synthetic `nwscript.nss` gains 7 routine declarations and 3 constants.
- `World::equip_item` and `unequip_item` push events and `transfer_item` takes an optional actor (`transfer_item_by`); scripts see the same events as commands.

### A1.10 Alternatives considered

- **Queued actions for take and equip** (like `Interact`): rejected, the original shows no delay for the screens and a queued action would need an approach, a class of cancellation and a paused row with a queue mode for nothing gained.
- **Events for create and destroy**: rejected for now; a created reward item is rare and the panels refresh from the query. Revisit with the ground items.
- **One generic `Item(ItemCommand)` command**: rejected, the four commands have different actor rules and reasons, and the paused table lists commands.
- **Validating all item commands before applying any**: rejected, a batch of `TakeAll` then `Equip` of the taken item would refuse the `Equip`.
- **Moving the player's items with the entity instead of copying**: the worlds are separate objects; a move would need the old world to give up its player's items before the new one is ready, and a refused transition must change nothing (ADR-0023 decision 1).

## Amendment 2 (2026-10-26): item names and descriptions in the views, protocol v20

- **Status:** Accepted (2026-10-26; the provisional choices are named in the text).
- **Protocol:** Bumps `PROTOCOL_VERSION` from 19 to **20**.
- **Supersedes:** the description of `ItemView` as "ids and numbers only, no text" (Amendment 1), and the statement of ADR-0037 decision 10 that no panel names an item. Everything else stands.
- **Pointers added:** ADR-0031 (Amendment 5: what protocol 20 does to older checkpoints).
- **Spec:** `specs/items.md` section 11.

### A2.1 Context

The store panel and the inventory showed an item by its script tag or its base item row, because the core exposed no item text. The text is in the UTI: `LocalizedName`, `Description` and `DescIdentified`, each a `CExoLocString` (a talk-table reference plus embedded substrings), and the item already has an `Identified` flag. The core already has a talk table attached to a world (ADR-0018, ADR-0016 decision 6) and a rule that it never stores or hashes talk-table text.

### A2.2 What a view carries (protocol v20)

`ItemView` gains one field, `text: ItemText` (`#[serde(default)]`, so a view written before v20 reads with the default):

| Field | Meaning | State or presentation |
|---|---|---|
| `identified` | the item's `Identified` flag | state |
| `name_ref` | the talk-table reference of `LocalizedName`, `None` when it has none | state |
| `description_ref` | the reference of the description that applies, `None` when it has none | state |
| `name` | the resolved name | presentation, query answers only |
| `description` | the resolved description that applies | presentation, query answers only |

- **Where the strings appear:** `Query::Inventory` (a creature's, the player's or a container's pack), `Query::Equipment`, and `Query::Store` (`StoreView::stock`, whose items are `ItemView`s). The `Query::Inventory` answer is also what the Godot container panel refreshes from.
- **Where they do not:** `CoreEvent::ContainerOpened` and `CoreEvent::StoreOpened` carry the same `ItemView`s with `name` and `description` set to `None` (`ItemText::without_resolved`). The strings are not serialized when `None`, so an event's JSON has no field for them. A frontend that wants the names of a container or store reads the query, as the Godot adapter already did for the contents.
- **`ItemOptionsView` (ADR-0035) is unchanged.** It names an item by its `ItemId` and carries no `ItemView`, and ADR-0035 section 4 forbids classification by names, tags or labels. The bot's observation gains text only through the `QueryResult::Inventory` it already requests, and the bot's first-module policy does not read it. Its checkpoint digests hash events and snapshot only (`compute_checkpoint_digest`), never query results. No new query is added.
- **What is read.** `Uti` gains `name`, `description` and `desc_identified` (`Option<LocString>`, read leniently: a value of another wire type is dropped with a note). `OPTIONAL_LABELS` is unchanged, so no existing "missing" report moves.

### A2.3 Where the text lives (saved state)

- An item made from a template keeps nothing: its text is read from the template in `ItemStatic::templates`, which is content and is re-read by name on restore (ADR-0031), like `Cost`.
- An item that carries its own fields (read from an original save, which has no template to look up; the same condition as `Item.value`) keeps its three strings in `Item::text: Option<Box<ItemTexts>>`, each as `LocText { strref, embedded: [(id, text)] }`. The field is `skip_serializing_if = "Option::is_none"`: a checkpoint of a world with no such item has **the bytes it had before** (unit test `an_item_without_text_saves_the_bytes_it_saved_before`).
- Embedded strings of a saved item are therefore text inside a checkpoint's payload. They are in no snapshot and no event.

### A2.4 Which description, and how a string resolves

- The name is always `LocalizedName`. The description is `DescIdentified` for an identified item and `Description` otherwise; when the preferred one has no reference and no non-empty embedded string, the other. **The choice is made from the data alone**, never from the talk table, so `description_ref` is the same in every language.
- A string resolves as the dialogue runtime resolves a node text: the talk-table entry of the reference when the attached table has non-empty text for it, else an embedded substring. The substring is the one of the table's language (gender 0 first), else the first non-empty one; with no table attached, the first non-empty one. A string that gives nothing is `None`. `<CUSTOMn>` and other tokens are not substituted.

### A2.5 Does text enter the snapshot hash? No; the references do

The determinism hash is SHA-256 over `[events, snapshot]` serialized (`replay.rs`), so whatever an event carries is hashed. The options:

1. **Text in events, hashed.** Rejected: a different `dialog.tlk` (another language, or a patch that corrects a spelling) would change every hash of every run that opens a container or a store, and a recording or checkpoint digest made in one language would not replay in another.
2. **Text in events, stripped by the hash function.** Rejected: it hides a rule inside the hasher, makes the serialized event stream differ from what is hashed, and every other consumer of events (recordings, the CLI trace) would still carry language-dependent text.
3. **References in state, strings in an unhashed view layer.** Chosen. A talk-table reference is a row number, the same in every language's table, so `identified`, `name_ref` and `description_ref` are derived from the item and its template alone: deterministic state in the sense of ADR-0006, and legitimately hashed. The resolved strings are produced at the moment of a query from the table attached to the world; queries are pure (ADR-0035 section 5), are not events and are not hashed.

**Pinned by** `the_determinism_hash_does_not_depend_on_the_talk_tables_text_or_language` (`crates/cotoroid-core/tests/item_text.rs`: a store opens, a container opens and the store closes, with an English table, a table of language 3 with other text in every entry, and no table; the three hashes are equal while the names the queries give differ) and `the_same_commands_hash_alike_whatever_the_talk_table_says` (`crates/cotoroid-godot/tests/item_text_adapters.rs`: the same through the stepper's recorded commands).

**What this does not claim.** The hash was never language-independent as a whole: the text-length rule of the dialogue line timer (ADR-0018 decision 5, `dialogue/text.rs`) reads the byte length of a talk-table entry, so a run that plays a line without voice-over or `Delay` already depends on the table. Item text adds no dependence of its own and does not remove that one.

### A2.6 Saves and older checkpoints

`PROTOCOL_VERSION` 20 is checked first by `restore_world` (ADR-0031 decision 5): **every `.cotsav` made under protocol 19 is refused** (`protocol:19`), whatever `Item::text` does. No migration is added. Checkpoints that are needed must be made again. ADR-0031 Amendment 5 carries the pointer.

### A2.7 Hashes

`PROTOCOL_VERSION` is hashed into every snapshot, so **every recorded hash changes**. The events that carry an `ItemView` (`ContainerOpened`, `StoreOpened`) also gain the three state fields, so a run that opens a container or a store changes by that too. For each of the scripted runs the complete report of the release CLI (module changes, journals, counters, store outcome) was compared line by line with the one before the change: **no line differs except the hash**.

### A2.8 Consequences

- `Uti` gains three fields, `Item` one (`text`), `ItemView` one (`text`); `ItemText` is new; `TalkTable::language_id` is new. The Godot adapter's panel rows (`item_dict`) gain `name`, `description`, `identified`, `name_ref` and `description_ref`, and the three panels show the name (the description is a tooltip).
- The container and store panels need no new call: they already refresh from the queries.
- The CLI is unchanged. It does not print item text, so no game text reaches a log.

### A2.9 Alternatives considered

- **A `Query::ItemText { items }`.** Rejected: every panel already reads a query that returns `ItemView`s; a second query would make the frontend join two answers.
- **Separate types, one with text and one without, for events and queries.** Rejected for now: one `ItemView` keeps every consumer (the bot's tests, the Godot adapter, the CLI) on one type, at the cost of a documented invariant (an event never carries a resolved string), which tests pin.
- **Resolving a string in Godot from the talk table.** Rejected: the frontend would need the table's language rules and the embedded-string fallback, and AGENTS.md keeps frontends thin.
- **Storing the strings on every `Item`.** Rejected: it would put text into every checkpoint; only an item without a template needs it.
- **Names for creatures, placeables and doors.** Not built; the same mechanism would carry them.

## Amendment 3 (2026-10-26): item handles are stable across modules and never reused within a run

- **Status:** Accepted (2026-10-26).
- **Protocol:** None. `ItemId(u32)` is the same type; only the rule that numbers it changes (its doc comment now says "never reused within a run"). No bump, no converter or cache change.
- **Supersedes:** decision 1's "never reused within a world", A1.6's "with new item handles", and, as far as a member's **items** go, ADR-0027 decision 4's "new handle" (the member's entity handle is still new).
- **Pointers added:** ADR-0031 (Amendment 6: the payload, and older checkpoints). `specs/items.md` section 8.

### A3.1 Context

Every module has its own world with its own `ItemStore`, and every `ItemStore` counted from 0. A module entered for the first time was loaded with its items numbered 0 upward, and the player's carried items were then added with the next numbers (A1.6). So the same number named different items in different modules. A protocol consumer that remembers an item id (the playtest bot caches the use options of the items it has seen, keyed by id) was misled after a module change: an id that was a healing unit in one module was a sword in the next, and an order to use it was rejected.

### A3.2 The rule

1. **An item keeps its handle when it is carried to another module.** That is the player's pack and equipment (A1.6) and the items of a party member (ADR-0027 decision 4). The order of the pack and the slots are as before.
2. **A handle is never reused within a run.** A run is one chain of worlds linked by transitions: the current world and its kept modules (`World::transit.kept`).
3. **The run's high-water mark is the current world's counter** (`World::item_high_water`: the handle `insert` would give next). Two steps of a transition keep it true:
   - **A module met for the first time is numbered above it.** The loader returns a world numbered from 0; before the swap its handles are shifted up by the mark of the world being left (`World::rebase_items_above`, `ItemStore::shift_ids`): the items, their inventory and slot indexes, the counter, and the stock lists of its stores (`Commerce::shift_item_ids`). The shift is done on a world nothing has run in, so no script variable, action, queued job or open store holds a handle yet. That precondition is the reason the shift is not applied to a kept world.
   - **A module entered takes the larger counter.** `carry_player_items` raises the counter of the world entered (loaded, or restored from `kept`) to the old world's, so a new item is above everything either world has numbered.
4. **A kept module restored by going back keeps its items' handles.** Its own items are not touched. The player's items in it are replaced by those the player carries (as before), with the handles they carry.
5. **Why no two items share a handle.** A fresh world is numbered above everything seen. A world that is returned to only receives handles from the chain it belongs to, and its own items (all but the player's and the members') were numbered when it was first met, below the mark of every later world. The player's and members' items leave a world when they are carried out of it (the old copies are dropped from a kept world on return, and `take_members` removes a member's items). Nothing else moves between worlds.
6. **A defence, not a path.** `ItemStore::insert_with_id` gives a fresh handle if the store already holds the one asked for, and `ItemStats::id_collisions` counts it. The rule makes the count 0 in every test and every recorded run; a non-zero count is a bug, or a checkpoint made before this amendment (A3.5).
7. **Items from outside the chain are new items.** The items a spawn kit builds (ADR-0027) are made in a scratch world and enter a module as new items with fresh handles each time; a kit is not "carried".

The VM handle of an item is `0x7E80_0000 | id` and holds ids up to 2^23 - 1 (decision 1). A run that created 8.3 million items would wrap; the current counts are in the hundreds (a long scripted run across several modules ends near 220).

### A3.3 What changes for tools

- `--use-item`, `--equip`, `--take ...:ITEM`, `--buy` and `--sell` words name items by id. An item the player carried into a module has the id it had where it was found, so the words of a run past the first module change use those ids. The scripted runs were re-tuned to the new ids. The items a module loads itself are numbered above the mark.
- The bot's per-module cache of use options is valid across modules: an id names the same item.

### A3.4 Hashes

Snapshots do not hold items, but events do (`ItemEquipped`, `ContainerOpened`, `StoreOpened`, item-use and trade events), so a run that names or reports an item after a module change gets other numbers and another hash. A run that does not keeps its hash. For the other scripted runs the complete CLI report was compared with the baseline's, line by line: the only difference is the item number in the `action words` line.

### A3.5 Older checkpoints

Protocol 20 is unchanged, so a checkpoint made by a build before this amendment is not refused. Its payload decodes (ADR-0031 Amendment 6) and its worlds are numbered the old way, each from 0. Running on from it still works: a carried item whose handle the world entered already holds gets a fresh handle and `id_collisions` counts it, which is the old behaviour for that item. Such a checkpoint does not give the stability of this amendment; make it again.

### A3.6 Consequences

- `ItemStore` gains `next_id`, `raise_next`, `insert_with_id` and `shift_ids` (crate-private). `World` gains `item_high_water` (public) and `rebase_items_above`, `insert_carried_item` and `player_items_with_ids` (crate-private). `MemberCarry::items` is `Vec<(Option<ItemId>, Item)>`.
- No frontend change. The Godot adapter reads item ids from queries and events and never assumed they restart.

### A3.7 Pinned by

`a_carried_item_keeps_its_handle_across_a_module_change`, `no_handle_is_reused_after_a_change_and_a_return`, `a_second_trip_to_b_and_back_still_reuses_nothing`, `the_stock_of_a_store_in_a_module_entered_follows_the_renumbering` and `a_run_with_a_change_is_deterministic_with_stable_handles` (`crates/cotoroid-core/tests/item_transition.rs`); `a_members_items_keep_their_handles_through_a_change_and_a_return` (`tests/party.rs`); `item_handles_survive_a_save_and_restore_in_the_current_and_kept_worlds` and `a_world_with_no_id_collision_saves_no_collision_counter` (`world_save/tests.rs`); the `ItemStore` unit tests `an_item_keeps_the_handle_it_is_given_and_the_counter_ends_above_it`, `a_handle_the_store_already_holds_gives_a_fresh_one_and_says_so` and `shifting_moves_every_handle_and_every_index_with_it`.

### A3.8 Alternatives considered

- **A module number in the high bits of the handle.** Rejected: handles would not grow with time (returning to an old module would give lower numbers than newer modules), and the VM handle has 23 bits.
- **Telling the loader the base number.** Rejected: the exit script of the module being left runs after the load and can create items, so the base known at load time can be too low. The shift at the swap uses the mark after that script ran.
- **Renumbering the old module's items on return.** Rejected: it would break the stability the rule is for, and a kept world's script state holds handles.
- **A run-wide counter shared through a pointer.** Rejected: worlds are values that are cloned and saved; a shared cell would be global mutable state (AGENTS.md rule 6).
- **Making the bot drop its cache at a module change.** Tried and not kept: a stale handle could still be ordered inside one module. The core now gives the guarantee.

## Amendment 4 (2026-10-26): the pack of a dead creature can be taken

- **Status:** Accepted (2026-10-26). No protocol change, no save change.
- **Evidence.** An item that a guard in one module wants is held only in the pack of a creature of another module (UTC `ItemList`, found by `cotoroid-cli content holders`), and nothing else in the content holds it. Until now `Interact` on a dead creature was refused (`Unavailable::Dead`), so the pack of a killed creature was out of the player's reach. The original keeps what a killed creature carried in a body bag (`BodyBag` field of the UTC, `bodybag.2da`; KotOR.js has a placeable factory for it and saves `IsBodyBag`/`DieWhenEmpty`); neither reference engine spawns one, and Cotoroid does not make an entity for it.
- **Decision.** The body of a dead creature that is not a party member and holds something in its **pack** is a container (`World::has_remains`): its default action is `OpenContainer` (range and open state as for a placeable), `TakeItem` and `TakeAll` accept it as a container, and `ContainerOpened` lists the pack. What it **wears** stays on it. Once the pack is empty the body is refused as `Dead` again. The player and party members are never remains.
- **Why a body and not a bag.** A bag is a new entity: it shifts the handle of every entity made afterwards, which the scripted runs name (`#261`, `#264`), and it needs a placeable appearance and a save record. The body as container moves no handle and adds no saved state (the open flag is the interactable's, already saved).
- **Provisional:** whether the original drops the equipped items too, whether the bag replaces the corpse (`corpse` column of `bodybag.2da`) and when it vanishes are open.
- **Tests.** `the_body_of_a_dead_creature_opens_as_a_container_and_gives_up_its_pack` and `a_dead_creature_without_a_pack_and_a_living_one_are_not_remains` in `crates/cotoroid-core/tests/item_commands.rs`. `specs/items.md` section 6, `specs/interaction.md` section 3.

## Amendment 5 (2026-10-28): `CreateItemOnFloor` and the floor item

- **Status:** Accepted. No protocol change. Saved state under the content fingerprint `cotoroid-content-v8` (ADR-0031 amendment 11).
- **Supersedes:** the "Not done" entry for `CreateItemOnFloor` in decision 6, and decision 3 of ADR-0012 amendment 9 (`CreateItemOnFloor` stays on the fallback).
- **Evidence.** Content scenes call `CreateItemOnFloor(sTemplate, lLocation, bUseAppearAnimation)` for a gun, a grenade and a flash grenade (4 sites in 4 scripts in the K1CP content). Until now an item could only be in an inventory or a slot (`ItemLocation`), with no place in the world.
- **Decision.** The smallest representation that reuses the existing paths:
  1. **A floor item is a placeable container.** `World::create_item_on_floor(template, at, facing, creator)` makes a `Placeable` entity at the place (not snapped), `Useable` with an inventory, with no tag, hooks or template, and puts one item of the template into it (`create_item_on`, stack 1). The routine returns the **item** (as `CreateItemOnObject` does), or `OBJECT_INVALID` when the world does not have the template (counted: `floor_refused`, `template_unavailable`).
  2. **The existing paths apply.** The default action on it is `OpenContainer`; `Interact` opens it and emits `ContainerOpened`; `TakeItem` / `TakeAll` move the item into the leader's pack (the acquire hook, stacking and the credits absorption run as for any container). A script can still hold, give or destroy the item.
  3. **It vanishes when emptied.** The floor-item phase, right after the commands of a step, destroys a floor container that holds nothing (`destroy_entity`, so `EntityDestroyed`); an item that is destroyed or given away empties it the same way. A paused world does not sweep.
  4. **Announced like any made object.** `CoreEvent::ObjectCreated` carries the descriptor (kind `Placeable`, no tag or template; `model` is `<itemclass>_<variation:03>` from `baseitems.2da` when the base item names an item class, else none), and `created_objects()` / `created_descriptors()` list it. The model resref is not checked against the resource stack (the core cannot see it at run time); a frontend that lacks it shows no model.
  5. **Templates are found as `CreateItemOnObject`'s are.** `ItemLoader::close_over_creates` scans the first-argument string constants of both routines (and, for a computed argument, the program's other string constants).
  6. **Saved.** The entity, its item and its open state are ordinary world state; `ObjectsState::floor_items` (entity to model) is new and is left out of the payload while empty; a `CreatedRecord` with an empty template is pushed (a restore from an original save skips it; a Cotoroid save restores the whole world by serde). `rebuild_created_descriptors` reads the model from the floor record.
  7. **Not done.** `bUseAppearAnimation` is ignored (counted); `GetItemPossessor` of a floor item answers its container (the original has no possessor); `CreateObject(OBJECT_TYPE_ITEM)` stays refused; a party member's `ActionPickUpItem` / `ActionPutDownItem` (0 call sites) are not built.
- **Why a container and not an item location.** A floor location on `ItemLocation` would change the saved item record, the item hooks, `Query::Inventory` and every transfer path for 3 call sites, and still need something to click on. The container costs one entity handle per floor item (amendment 4 declined a bag for corpses because it shifts handles; here the entity is the point: the item needs a place to be and a thing to select). A scripted run that reaches a `CreateItemOnFloor` call shifts the handle of every entity made after it.
- **Tests.** `crates/cotoroid-core/tests/floor_items.rs` (the container, the refused template, open then take then gone, destroy the item, determinism, the model), `a_floor_item_taken_by_the_player_resumes_exactly` (`tests/cotoroid_saves.rs`). `specs/items.md` section 12.

## Amendment 6 (2026-10-28): the body of a creature that died fades, and its pack goes into a body bag

- **Status:** Accepted. No protocol change. Saved state (a pending fade job, the counters) under the content fingerprint `cotoroid-content-v11` (ADR-0031 amendment 14).
- **Amends:** amendment 4, which kept the body as the container and refused a bag so that no handle shifts. A body is still a container while it lies (`World::has_remains`), but it does not lie for ever. The bag is amendment 5's floor container.
- **Evidence (counts and field names only; nothing of the game is copied).**
  1. The local `nwscript.nss` says of `SetIsDestroyable(bDestroyable, bRaiseable, bSelectableWhenDead)`: with `FALSE` the caller does not fade out on death but sticks around as a corpse; `DestroyObject` takes `bNoFade` and `fDelayUntilFade`. Both reference engines keep the flag; neither removes a corpse (KotOR.js has a game-event class `EventSpawnBodyBag` with no body; reone reads the UTC `BodyBag` field into the creature and never makes the placeable).
  2. Original saves (read only) hold many saved creature structs: `IsDestroyable` is 1 for nearly all of them (the party members also have `IsRaiseable` and `DeadSelectable` 1) and 0 for a few, and `BodyBag` is 0 for all of them. Some are dead, and most of those are destroyable: some stand in modules the player had left (where a fade that runs only in the active area would leave them), and the rest in the module the save was made in, all of them scripted duellists of two scenes, saved while their scenes were still running. The saves hold many placeables with `IsBodyBag` 1: all of them `Plot`, `Useable`, `HasInventory` and `DieWhenEmpty` 1, each holding 1 to 5 items (never empty), with four appearance rows. Next to the lying bodies (some of which still carry a pack) there is **no bag**, and across the saves a body with a pack lies in the current module only once (two duellists of one save): the pack goes into a bag when the body fades, and the body does not wait to be looted. This is indirect evidence (the saves hold no fade time), which is why the time is a guess.
  3. `appearance.2da` has a column **`body_bag`** (a row of `bodybag.2da`) that picks the bag. The `appearance` of the ordinary rows of `bodybag.2da` is exactly the set of the four ordinary bag appearances above, and **the two rows for large creatures have `corpse` 1**: their body is the remains and does not fade.
  4. A content script that a scripted run once used as a test-only word to remove a body is the end script of an unrelated conversation: it destroys its own object. Nothing in the original runs it on that creature, and no script of the module destroys it, so a scene's wait for the creature's tag to go is met by the body fading.
- **Decision.**
  1. **The fade.** A creature that dies in play queues a `Job::Fade` for `CORPSE_LINGER_TICKS` (1800, 30 s, **provisional**; was 180, 3 s) after the end of its death animation (the `die` clip's length, as `Died` announces it). The job tests the rule when it falls due, not when it is queued. It leaves the creature alone when: it no longer exists; it is the player, a party member or a companion of the party table (`PartyState::npc_of`); it is not dead (raised); `SetIsDestroyable` set `destroyable` false (the flag is now read; `raiseable` and `selectable_when_dead` still are not); or its `bodybag.2da` row has `corpse` 1. It waits (queued again one second later) while the creature owns or speaks in the running conversation. A body the content placed dead (hit points 0 at the load) was not killed in play and never fades; a creature removed by `DestroyObject` is not a fade. *(Due time superseded by amendment 18: 3 s after the death, the body kept on screen by a held `FadeOut`.)*
  2. **The bag.** When the fading body holds a **pack**, a body bag takes its place: the floor container of amendment 5 (`World::spawn_container`), at the body's position and facing, holding the very items of the pack (moved, not copied; no `ItemMoved` event and no acquire hook), announced by `ObjectCreated` with `creator` the creature and the model of the row (`bodybag.2da` `appearance`, then `placeables.2da` `modelname`, lowercase; none when the profile has no tables). It is destroyed when emptied (amendment 5, decision 3). What the creature **wears** goes with the body (provisional). A body with no pack leaves nothing.
  3. **The bag's handle is the body's slot with the next generation.** The body's `EntityId` (index `n`, generation 0) goes stale at the fade (`EntityDestroyed`); the bag is `EntityId { index: n, generation: 1 }`. No new index is taken, so **no entity made later shifts its handle** (the reason amendment 4 refused a bag: the scripted runs name handles), and a stale reference to the body never aliases the bag (the generation exists for this, ADR-0012 section 6). This is the first use of a generation above 0; "handles are never reused" in `spawn.rs` and `module.rs` means indexes. The CLI's deferred entity words (resolved at their tick, for objects made at run time) name the live entity of that index with the highest generation (`resolve_at`); a word that names an entity of the module load is resolved when the command line is read, to the body, so no word names the bag of a loaded creature (a tooling gap; a scripted run takes a commander's pack while the body lies).
  4. **Saved state.** The pending job is in the scheduler's queue (serde); `ObjectsState::corpses` (counters) is saved and left out while untouched; the bag is an ordinary entity with ordinary items, and `floor_items` records its model. The table is static content, read again at module load and not saved. A world that never kills anything encodes as before.
  5. **No protocol change.** The body disappears at the fade tick with `EntityDestroyed`; there is no "fading" event, so a frontend pops the model out (a fade-out would need a protocol field).
- **2026-10-31:** 3 s was too quick; 30 s (1800 ticks), provisional; content fingerprint `cotoroid-content-v18` (ADR-0031 amendment 23). The Godot frontend now fades the model out over about 1.5 s on its own (`frontends/godot/scripts/corpse_fade.gd`, presentation only, no protocol field).
- **Not done / provisional.** The fade time; whether the bag appears at the moment of death or of the fade (the saves say the fade); whether worn items go into the bag; the UTC `BodyBag` field (0 on every saved creature, so the appearance column is the only source read); `NoPermDeath` and the like (not in the saved creature struct; not read); the raiseable and selectable-when-dead flags; the bag's name (`bodybag.2da` `name`) is not put on the entity; powers and grenades still need no line (ADR-0022 amendment 8). Creatures of an original save that are dead at the load never fade.
- **Consequences.** Every run with a kill gets other hashes; bags show in `created_objects()`. Content that fetches a dead creature by tag after the fade gets `OBJECT_INVALID` (a scripted scene needs this), and continuations assigned to a faded creature are dropped (`CallerGone`): a trigger script of one module takes another branch when the guard it looks for is already dead.
- **Alternatives rejected.** *The body stays as the container until emptied, then fades* (the first expectation): the saves show bags and no lying bodies with packs. *A bag with a fresh index*: it shifts the handle of every later entity, and every scripted word that names one with it. *A fade at the death tick*: the death animation would not play. *Reading the UTC `BodyBag` field first*: it is 0 everywhere in the saves.
- **Tests.** `crates/cotoroid-core/tests/corpse_fade.rs`: `a_body_without_a_pack_fades_after_the_animation_and_the_linger_dv2`, `until_then_the_body_lies_and_can_still_be_looted`, `a_body_with_a_pack_leaves_a_bag_that_holds_it_and_goes_when_emptied` (the bag's handle), `a_profile_without_the_tables_still_fades_the_body_and_makes_a_bag_with_no_model`, `a_creature_marked_not_destroyable_stays`, `a_bag_row_with_the_corpse_flag_keeps_the_body`, `the_player_and_a_living_creature_are_never_faded` (a raised creature too), `a_pending_fade_survives_a_cotoroid_save`, `the_fade_is_deterministic`, `a_script_that_destroys_a_body_still_works_and_leaves_no_bag`; `crates/cotoroid-core/tests/corpse_fade_party.rs` (`a_companion_killed_out_of_the_party_stays_and_an_ordinary_creature_fades`); `corpse::tests::a_bag_row_resolves_through_the_appearance`; `a_word_naming_a_faded_body_names_the_bag_in_its_slot` (`apps/cotoroid-cli/tests/module_deferred_cli.rs`). `random_effect_sequences_never_panic_are_deterministic_and_leave_no_expired_effect` (`tests/effects_props.rs`) no longer expects a killed creature to exist. `specs/items.md` section 13.

## Amendment 7 (2026-11-04): a body gives up the worn items flagged `Dropable`

- **Status:** Accepted (2026-11-04). Answers the worn-items half of amendments 4 and 6 from content. No protocol or fingerprint change.
- **Amends:** amendment 4 ("what it wears stays on it") and amendment 6 (the bag holds the pack).
- **Finding.** `has_remains` read the pack only. A creature of the first hub wears a belt with `Dropable` 1 and carries no pack, so its body could not be opened.
- **Survey (K1CP content, module capsules and override, counts only).** 1,539 creature templates, 1,911 `Equip_ItemList` entries: `Dropable` 1 on 130, absent on 1,781, 0 on none. 75 templates wear at least one flagged item, 21 of them with no pack, which until now gave nothing. 470 templates have a pack. BIF-only templates were not read.
- **Decision.**
  1. A worn entry is droppable only when its `Dropable` is non-zero. Absent means no: the content uses the field only to say yes. Pack entries keep their old reading, since the whole pack is given up anyway.
  2. A dead creature outside the party with a pack **or** a flagged worn item has remains.
  3. `release_remains` moves the flagged worn items behind the pack, in slot order, when the body is opened, emptied by `TakeAll`, or faded. No event and no hook, as with the bag. The corpse keeps its look until then.
  4. Unflagged worn items stay and go with the body.
- **Handles.** No new index. A bag takes the body's own index with the next generation (amendment 6), so `#N` handles of later creatures do not move. More bags appear, and item ids do not change from this rule alone.
- **Saves.** No field is added. A save made earlier holds `droppable` true on every worn item it loaded, so a body in such a save gives up all it wears. Protocol v36 will refuse those saves when it merges.
- **Tests.** `crates/cotoroid-core/tests/item_commands.rs`: `a_body_with_only_a_worn_droppable_item_opens_and_gives_it_up`, `a_body_with_a_worn_item_not_flagged_droppable_keeps_it`, `a_body_lists_its_pack_first_then_the_worn_droppable`, `a_living_creature_with_a_flagged_worn_item_is_no_container`. `corpse_fade.rs`: `a_body_with_only_a_worn_droppable_item_leaves_a_bag_on_its_own_index`. `crates/cotoroid-core/tests/corpse_fade.rs`: `a_body_whose_pack_has_no_flagged_entry_fades_without_a_bag`, `a_bag_holds_the_flagged_entries_of_the_pack_and_not_the_others`.
- **Sources.** No behaviour description mentions `Dropable`; `specs/items.md` had the field and no reader.

## Amendment 8 (2026-11-04): worn and on-hit item properties from the content's tables

- **Amends:** the save schema, by one optional object.
- **Decision.**
  1. Immunity, damage resistance, damage-type immunity, Force resistance, blaster deflection and true seeing properties apply the existing effects, with types and values read from the `iprp_*` tables at module load (`items/meaning.rs`).
  2. On-hit properties are not effects while worn. When a hit lands and the target survives, `items/on_hit.rs` draws d100 against the `iprp_onhitdur` chance, then a save against the DC, and applies the effect on a failed save. A weapon with no live on-hit draws nothing, so its fights keep their rolls.
  3. Rows with no amount, duration or save in the content are counted and not applied.
  4. (Part two.) The properties that depend on the target or the roll (the racial and alignment groups, dice, massive criticals, keen, monster damage) are read from the weapon of the attacking hand when a round is planned and enter the combat resolver by its existing paths; regeneration is a worn effect; an on-hit property is tried from the weapon of the hand that struck.
- **Saves.** The checkpoint's item table gains `meanings`, optional, written only when content is loaded, like `names`, `costs` and `upgrades`. An older checkpoint loads, and those properties then do nothing. No protocol bump.
  - Part two adds two more additive fields, in the same way: `PendingHit` (a pending hit of a combat round) gains `off_hand`, a boolean left out of the checkpoint while false, so a main-hand attack and every checkpoint from before serialise as they did and an old one reads every hit as the main hand's; and `EffectKind` gains the variant `RegenerateForcePoints`, which appears only on a creature wearing a Force-regeneration item. No new cost table is stored. No protocol bump.
- **Consequence.** A scripted chain moves from the tick where the first live on-hit is drawn.

## Amendment 9 (2026-11-04): poison follows its table, and a creature hide acts

- **Poison.** `ItemMeanings` gains `poison_rows` (additive, left out while empty): `duration`, `period`, `dam_hp`, `dam_fp`, the six ability columns and `abil_dur`. Every `period` seconds for `duration` seconds the holder loses the row's hit points and Force points; each act also takes the row's ability points until `abil_dur` seconds from arrival. The effect leaves then, whatever duration the script gave. A profile without the table keeps the older rule. The talk table's descriptions state these numbers for the poison weapons and two powers, and they match the rows.
- **Hide.** The creature armour slot gives its item's properties, with the armour role of the body slot (`armour_of` already reads it as armour). The natural weapons and the second weapon set stay inert while worn; a natural weapon's properties are read when it strikes. A hide has no form and holds nothing but its properties, and 13 creature-hide templates hold resistance, immunity, regeneration, Force resistance, ability and armour properties that did nothing before.
- **Saves.** A meaning table is saved in the checkpoint. A save made before this has no `poison_rows` and keeps the older poison rule. A hide on a creature already in a saved world gets no grant until the creature is next built, so a re-tuned chain starts from a new game.
- **Tests.** `crates/cotoroid-core/tests/item_properties.rs`: `a_damage_poison_takes_its_row_amount_every_period_for_its_duration`, `an_ability_poison_takes_a_point_every_period_and_gives_them_back_at_its_end_ip21`, `a_creature_hide_gives_its_properties_and_a_claw_keeps_them_for_its_strike`.
- **Alternatives rejected.** *A hide as a plain slot without the armour role:* its armour bonus would become deflection, though the slot is read as armour. *Keep hard-coded poison numbers:* the content states others.

## Amendment 10 (2026-11-05): a body's pack follows `Dropable` too

- **Finding.** Amendment 7 read a worn entry with no `Dropable` as "no" and kept the old reading for pack entries. Bodies gave up their whole pack, so ten droids of one estate gave 20 cryoban and 20 sonic grenades, stock for their own AI by the look of it.
- **Survey (K1CP content, counts only; BIF-only templates not read).** 1,288 pack entries in 470 packs: `Dropable` 1 on 360, absent on 928, 0 on none. 97 packs are all flagged, 306 have no flag, 67 mix both. reone and PyKotor read an absent field as 0. Nobody has observed the original on this.
- **Decision.**
  1. A creature's pack entry is droppable only when its `Dropable` is non-zero, as a worn entry is. A placeable's entries are unaffected.
  2. A dead creature has remains only if a pack item or a worn item is droppable, so a body with nothing to give cannot be opened and fades with no bag.
  3. When a body is opened, emptied or faded, `release_remains` destroys its undroppable pack items first, with or without remains, so a fade cannot carry them into a bag. No event and no hook, as with the move of the worn ones.
  4. Items a script puts on a creature, or that a player puts there, stay droppable: only the list entry of a template says no.
- **Saves.** No field is added. A save made earlier holds `droppable` true on the pack items it loaded, so its bodies give up all they carry until the module is loaded afresh.
- **Tests.** `crates/cotoroid-core/tests/item_commands.rs`: `a_body_gives_up_only_the_flagged_entries_of_its_pack`, `a_body_with_only_unflagged_pack_entries_has_nothing_to_give`, `a_placeable_gives_up_entries_with_no_flag`.
- **Safety survey (K1CP content, `.mod` over `.rim`).** Of 83 items on pack entries with no flag, 4 are plot items and none is left without a way to get it: two are made on the player by a script, one is handed over by script while its holder lives, and no script names the fourth. K1CP itself sets the flag on 18 pack entries the base game left with none, among them a plot datapad on a creature's pack, and clears one. A patch would have no reason to if a body gave up unflagged entries.
- **Alternatives rejected.** *Keep the old reading for packs:* it disagrees with amendment 7 and with both reference tools, and the 67 mixed packs make no sense under it.

## Amendment 11 (2026-11-07): on-hit saves and durations, equip limits and race, installed upgrades, item regeneration, body armour in combat

- **Status:** Accepted (2026-11-07; the item-property rules medium confidence, the equip rules medium and low; provisional). No protocol change (v39 stays), no fingerprint change. Amends amendment 8 (the on-hit rule and the worn families) and amendment 9 (poison).
- **Timed on-hit.** Sleep, stun, paralysis, confusion, fear and slow need a positive chance and a positive duration (else `property:on_hit_no_duration`, no draw). One d100 only when the chance is under 100, before the save; a failed chance means no save and no effect. The save is `saving_throw_plain` (`effects/saves.rs`): d20 plus the bonus at least the DC, a natural 1 or 20 decides nothing; `saving_throw_versus` is unchanged. Will for sleep, stun, confusion, fear and slow, Fortitude for paralysis. The DC is the `value` of the cost row (test rows: row 3 gives 100, row 0 gives 10). One duration round is 6 s, 360 ticks (was 180).
- **Item poison and instant death.** No dispatcher save; the d20 they drew is gone. Poison length and immunity checks are unchanged. **Ability drain:** no chance, a Reflex save at the DC, a failed save applies `AbilityDecrease { ability: the parameter, amount: 1 }` for 30 s (1,800 ticks). The two slay rows are counted and not applied.
- **After a killing hit.** `combat/mod.rs` `land_hit` and `combat/ranged.rs` no longer skip on-hit when the target died; the weapon is the hand that struck (unchanged). An effect on a dead target is refused by the effect layer (`on_hit_refused`).
- **Limits.** Class and race limits: any one matches; feat limits and alignment limits: all must hold; every kind present must pass, checked together. Required base-item feats were already all.
- **Race.** `droidorhuman`: 0 any, **1 `RACIAL_TYPE_HUMAN` (6)**, 2 `RACIAL_TYPE_DROID` (5), any other value refuses with `WrongBody`; `CreatureSheet::race` is read, not `subrace`. `denysubrace` is unchanged (bit `n` forbids `SubraceIndex` `n`). The companion templates were checked before adoption (values only): organic companions have `Race` 6, one companion of another species `SubraceIndex` 1, droids `Race` 5.
- **Upgrades.** `Item::from_uti` reads the unsigned `Upgrades` field; bit `n` becomes `InstalledUpgrade { row: n }` (`upgrades::installed_from_mask`, `name_installed`), so a gated property (`ItemProp.upgrade == n`) acts. A placeholder upgrade item takes its template from `upgrade.2da` row `n` and its base item from the loaded templates when known, else -1. A negative value gives none. Applies to the items of original saves (`saved.rs`) and to inline items of module loads (`load.rs`). The identity of bit `n` and row `n` follows the existing model; the description says only that a flag corresponds.
- **Regeneration.** Properties 35 and 54: the effect interval is 361 ticks (the first request when the age is over 6,000 ms, 360 ticks, then every 361); `EffectRegenerate` itself is unchanged. No combat condition (none existed). A saved regenerate effect keeps its saved interval until the item is re-equipped.
- **Equip in combat.** `ItemRefusal::InCombat` (appended, not saved) refuses an equip into the body slot while the owner is in combat; re-equipping the worn item is still a no-op. The command path reports `EquipRefusal::InCombat` (amendment 12); the script path counts `equip:in_combat`. `queue_item_action` updates a pending equip for the same slot **or** the same item in the owner's queue in place (item and slot). An equip completes when it reaches the front of the queue; `bInstant` is a presentation flag and changes nothing.
- **Saves.** No new item field; the items of original saves now carry `upgrades` entries (an existing, serialised field).
- **Dice.** Timed on-hit order unchanged (chance, then save); chance 0 or rounds 0 draw nothing; item poison and instant death draw one d20 fewer; ability drain draws one d20; a killing blow now draws chance and save where it drew nothing.
- **Open.** The slay-racial chance; stacking of several items; the identity of upgrade bit and row; a dedicated protocol reason (done, amendment 12).
- **Tests.** `crates/cotoroid-core/tests/item_properties.rs`: `on_hit_stun_and_slow_save_with_will_and_paralysis_with_fortitude`, `a_natural_20_does_not_pass_an_on_hit_save_the_total_must_reach_the_dc`, `on_hit_duration_rounds_are_six_seconds`, `a_timed_on_hit_needs_a_positive_chance_and_duration`, `item_poison_and_instant_death_make_no_dispatcher_save`, `ability_drain_takes_one_point_for_thirty_seconds_after_a_failed_reflex_save`, `on_hit_is_tried_when_the_hit_kills_the_target`, `droid_or_human_one_needs_the_human_group_two_the_droid_group_and_others_fail`, `every_feat_limit_and_every_alignment_limit_must_hold`, `the_groups_are_checked_together_a_matching_class_does_not_cancel_a_failed_feat`, `a_subrace_bit_in_the_deny_mask_refuses_only_that_subrace` (existing tests adjusted for 3 x 360 ticks, the slay row and the regeneration interval 361); `tests/upgrades.rs`: `an_original_save_item_restores_its_upgrades_mask`, `an_original_save_item_without_a_mask_or_with_a_bad_one_has_no_upgrades`, `a_restored_upgrade_comes_out_as_its_template`; `tests/equip_queue.rs`: `a_pending_equip_for_the_same_slot_is_updated_in_place`, the same-item test, `an_equip_completes_in_the_pass_it_reaches_the_front_whatever_binstant`, `body_armour_cannot_be_changed_in_combat_conv001_r007`.

## Amendment 12 (2026-11-07): `EquipRefusal::InCombat`

- **Status:** Accepted (2026-11-07). Protocol stays v39: the variant is appended to the `#[non_exhaustive]` `EquipRefusal`, an additive change as ADR-0024's `StealthCause::Combat` was; nothing is renumbered and no saved state changes, so every existing save still loads. A bump to v40 was considered and rejected, because a bump refuses every existing save.
- **Decision.** The body-armour refusal of amendment 11 (`ItemRefusal::InCombat`) reaches the command path as `RejectReason::CannotEquip(EquipRefusal::InCombat)` (name `in_combat`) instead of `SlotNotAllowed`.
- **Frontend.** The equip screen watches the outcome of the equip it sent; a refused equip moves no item, so the footer shows the reason (`inventory_logic.gd` `equip_refusal_toast`): "Armour cannot be changed during a fight." for `InCombat`, words for the other limits, and "Cannot equip that." otherwise.
- **Tests.** `the_equip_command_reports_in_combat_for_body_armour` (a party member, `CannotEquip(InCombat)`); `body_armour_cannot_be_changed_in_combat_conv001_r007` (a creature outside the party is refused `NotInParty` first); the protocol round trip includes the variant; `inventory_smoke` `equip_refused`.

## Amendment 13 (2026-11-09): the first required feat decides

**Status:** accepted; provisional. Supersedes "every `reqfeat` must be held".

Only the first listed required feat of a base item decides the equip, and the all-proficiency feat passes the gate. `is_proficient` keeps its any-of answer. In the K1CP table the only rows listing several feats are armour, with the highest proficiency first, so a character with light proficiency alone is still refused medium armour. A blank first cell makes the next listed feat decide (provisional).

## Amendment 14 (2026-11-10): equipping from a stack wears one unit

**Status:** accepted.

`equip_item` on an item in a pack whose stack is larger than one splits one unit off and equips that; the pack keeps the rest, as `PutItem` (ADR-0045) and upgrade installs already take one unit. Before, the whole stack went into the slot: eleven looted disguises became one worn item of eleven, and no other member could wear one, so a peaceful route was closed to every party with a second non-droid member. Taking the unit off merges it back (`add_to_inventory`). The new unit counts as created. No saved field, protocol type or event changes. Test: `equipping_from_a_stack_wears_one_unit_and_leaves_the_rest` (`crates/cotoroid-core/tests/items.rs`).

## Amendment 15 (2026-11-10): `GetItemPossessedBy` searches the party's pack

**Status:** accepted.

The party shares one pack (ADR-0037 decision 5), but `GetItemPossessedBy` searched only the named creature's own inventory and equipment. Content asks `GetItemPossessedBy(GetFirstPC(), tag)` of items any member may have picked up: a conversation offered a branch only when the player, not the companion who looted the item, held it. For a party member the search now runs through its own inventory, then the other members' inventories in party order, then its own equipment by slot. A companion's worn items are its own and are not searched. A creature outside the party searches as before. Test: `get_item_possessed_by_searches_the_whole_party_pack` (`crates/cotoroid-core/tests/items.rs`).

## Amendment 16 (2026-11-15): `CreateObject` of an item makes a floor item

**Status:** accepted.

`CreateObject(OBJECT_TYPE_ITEM, sTemplate, lLocation, bUseAppearAnimation)` was refused (`item_on_ground`) since floor items did not exist; amendment 5 added them for `CreateItemOnFloor` only. A content script drops a weapon this way for the player to pick up, and its branch never ran. The call now does what `CreateItemOnFloor` does (a floor container holding one item of the template) and answers the item, so `GetIsObjectValid` on the result is true. The item loader reads the template of a `CreateObject` site whose type and template are constants and whose type is the item type, as it reads `CreateItemOnFloor` templates (decision 8); a computed item site is not probed. A template the world lacks is refused `not_in_catalog:<template>`. The refusal reason `item_on_ground` is gone; a call whose location argument is not a valid location is now refused `invalid_location` instead of `unsupported_type`. Nothing saved changes. Tests: `create_object_of_the_item_type_makes_a_floor_item_and_answers_it`, `create_object_of_an_item_the_world_does_not_have_is_counted_by_name` (`crates/cotoroid-core/tests/floor_items.rs`), `unknown_items_stores_and_unknown_templates_make_nothing_and_are_counted` (`tests/objects_create.rs`).

## Amendment 17 (2026-11-16): `ItemsChanged` reports every change to what a holder holds

**Status:** accepted (2026-11-16). Protocol stays v39: the variant is appended to the `#[non_exhaustive]` `CoreEvent`, as amendment 12 appended to `EquipRefusal`; nothing saved changes, so every existing save still loads.

- **Problem.** The terminal header showed the repair parts a droid's repair menu had already spent. Creation, destruction and stack changes had no event (the `ItemMoved` comment told a frontend to read `Query::Inventory` again), so a screen that re-reads on events missed them: `SetItemStackSize`, `DestroyObject` and `CreateItemOnObject` from scripts, units spent by skills and traps (`spend_unit`), upgrade installs taking one unit, the stack splits of `PutItem`, buying and selling, and body loot. A survey found the inventory, container, store and upgrade screens all watching counters that only moved on moves and equips, the terminal header re-reading on a timer, and the combat HUD re-reading the quickbar every frame.
- **Decision.** The item store records the holder (creature, player or container) of every item it places, moves, removes or hands out for editing (`ItemStore::get_mut`). The step's last phase turns that set into one `CoreEvent::ItemsChanged { tick, holders }`, holders in handle order, and emits nothing when the set is empty. The paused `World::apply` does the same, so a frontend sees an item used while paused; ADR-0013's `apply(a); step(b)` = `step(a ++ b)` then holds for `ItemsChanged` by the holders named, not by the event's place (the paused tests compare it so). Changes made outside a step (a load, a restore, a test's setup) are dropped at the start of the next step and are not reported. The set is not state: it is not saved and `ItemStore` equality ignores it. `ItemMoved`, `ItemEquipped`, `ItemUnequipped`, `ItemUsed`, `ItemBought` and `ItemSold` are unchanged; they say what happened, `ItemsChanged` says whose items to re-read.
- **Adapter.** `item_serial` moves on `ItemsChanged`, on `CreditsChanged` (credits show beside the items) and on a module change, and a stepper that replaces another (a restore, a new game) starts past the old one's serial. The store view re-reads on `ItemsChanged` and `CreditsChanged`; the upgrade screen's change counter moves on `ItemsChanged`.
- **Frontend.** The inventory, container, store and upgrade screens keep watching their serials and now see every change. The terminal header re-reads the spike or parts count when `item_serial` moves (it re-read every 0.25 s). The combat HUD re-reads the quickbar when `item_serial` or the leader changes, not every frame.
- **Tests.** `crates/cotoroid-core/tests/items_changed.rs`: `a_script_stack_change_names_its_holder_as_the_ticks_last_event`, `destroying_an_item_by_script_names_its_holder`, `creating_an_item_by_script_names_the_new_holder`, `quiet_ticks_and_the_load_report_no_change`; the protocol round trip includes the variant; the terminal smoke `term_parts_spent` (a part destroyed half a second after the screen came back).

## Amendment 18 (2026-11-26): the creature goes 3 s after death, the body is seen for 30 s

**Status:** accepted. Amends amendment 6, decision 1 (the fade's due time). Protocol, save schema and content fingerprint unchanged: `Job::Fade` keeps its shape, and the frontend's held copy is the existing `FadeOut` presentation change of amendment 17 of ADR-0012.

- **Problem.** In one module a ramp starts its conversation only once no object answers the tag of a creature that a conversation script has just killed with `EffectDeath`. Cotoroid kept a dead creature as an object until its body faded, 30 s after its death animation, so a ramp used at once did nothing (the bot waited about 33 s).
- **Evidence.** A behaviour description (medium confidence, provisional): an ordinary destroyable creature that is not plot and not in the party is removed about three game seconds after its death, the delay selected by its appearance, three seconds when its appearance configures none; once removed, neither the area listing nor a tag query finds it, and a body still seen or a bag left does not keep it. `appearance.2da` has two columns read here: `fadedelayondeath` and `destroyobjectdelay` (booleans in reone and the PyKotor wiki; in the K1CP table only three rows set them, `destroyobjectdelay` 1 with `fadedelayondeath` 0). No reference engine removes bodies.
- **Decision.** The fade job falls due `max(CORPSE_REMOVAL_TICKS, death animation)` after the death (`CORPSE_REMOVAL_TICKS` = 180, 3 s; never before the animation ends, so the body seen afterwards lies down). When it removes the creature it first announces `FadeOut { hold_ticks: CORPSE_LINGER_TICKS }` (1800), so the frontend keeps a still copy of the body for 30 s and then fades it, as asked on 2026-10-31; the copy is presentation only. A creature whose appearance row sets `destroyobjectdelay` keeps the old rule (removed `CORPSE_LINGER_TICKS` after its death animation, no held copy), provisional. The rest of amendment 6 (who never fades, the conversation wait, the bag) is unchanged; the bag now appears 3 s after the death, beside the held copy.
- **Consequences.** Content that waits for a slain creature to go runs about 30 s sooner. Bodies stop being lootable as remains after 3 s (their pack is in the bag). Tag and area queries stop finding the dead sooner (a respawn trigger counts fewer dead creatures, as a behaviour description gives for the original). Every bot run with a kill changes its hash. An older save's pending fade keeps its stored due tick.
- **Tests.** `crates/cotoroid-core/tests/corpse_fade.rs`: `a_slain_creature_stops_resolving_by_tag_three_seconds_after_death_hawk_ramp`, `an_appearance_with_destroyobjectdelay_is_removed_after_the_linger_hawk_ramp`, `a_body_without_a_pack_is_removed_three_seconds_after_death` (renamed, new due time).

## Amended by ADR-0058 (2026-11-20): one party pack

An item that reaches a party member goes into one pack, held by the module's player character, and stacks merge across the party (`docs/adr/0058-one-party-pack.md`).

## Amendment 19 (2026-11-28): no held body; a body fades at its removal

**Status:** accepted. Amends amendment 18 ("the body is seen for 30 s"). Protocol, save schema and content fingerprint unchanged: `FadeOut` keeps its shape and carries `hold_ticks` 0 for a body.

- **Problem.** The 30 s look of amendment 18 was a frontend fiction: the creature was gone from the core after 3 s, so Godot kept a duplicated copy of its node lying there, hid the body bag under it and made the bag adopt the copy for its halo, clicks and name. The copy inherited the hover halo of a body that went while the cursor was on it and kept it until it faded (corpses stayed highlighted after the cursor left).
- **Decision.** The removal stays 3 s after the death (a ramp in the content needs it, no content-specific code). At the removal the core announces `FadeOut { hold_ticks: 0 }`: the frontend fades the body out where it lay over 1.5 s and the bag, an ordinary new placeable, is seen and clickable at once. The held copy, the bag cover and the copy adoption are gone. A copy never carries a halo. `CORPSE_LINGER_TICKS` remains only for the `destroyobjectdelay` rows (provisional). A script's `DestroyObject` with `fDelayUntilFade` still holds its copy for that delay (ADR-0012 amendment 17).
- **Rejected.** Removing bodies at 30 s in the core: the ramp did nothing for about 33 s (amendment 18), and a workaround for that ramp would be content-specific engine code (AGENTS.md rule 7).

## Amendment 20 (2026-11-29): a body lies 60 s as the real creature

**Status:** accepted. Supersedes the 3 s removal of amendment 18 and amends amendment 19. Protocol, save schema and content fingerprint unchanged.

- **Decision.** A slain creature is removed `CORPSE_REMOVAL_TICKS` (3600, 60 s) after its death, or when its death animation ends if that is later. Until then it is the real body: it can be looted as remains and answers tag and area queries. At the removal the frontend fades it over 1.5 s (`FadeOut` with no hold, amendment 19) and its bag appears. A `destroyobjectdelay` row is removed `CORPSE_LINGER_TICKS` (now 3600) after its death animation.
- **Why it is allowed now.** The 3 s of amendment 18 followed a behaviour description only because a ramp in the content needs a creature's tag gone. That ramp is fixed in content (Cotoroid Fixes FIX-001, ADR-0063), so the engine no longer has to keep the original's timing for it.
- **Divergence.** The original removes ordinary corpses about 3 s after death. Any content that waits for a dead creature to stop resolving now waits 60 s, unless a fix covers it. The only known case is a respawn trigger: dead creatures count as present for 60 s, so fewer respawns come while bodies lie.

## Amendment 21 (2026-12-06): the `destroyobjectdelay` rows lie like any body

**Status:** accepted. Records a behaviour description and folds the provisional `destroyobjectdelay` path of amendments 18 to 20 into the ordinary rule. Protocol, save schema and content fingerprint unchanged: `BodyBagTable` is static content, never saved, and `Job::Fade` and `FadeOut` keep their shape.

- **Behaviour description (medium, inferred, not verified live).** At death the engine queues the creature's destruction `DestroyObjectDelay` seconds after the death tick (3.0 s when the `appearance.2da` cell is blank), not after the death animation. `FadeDelayOnDeath` numeric (0 too) is a fade with the instant-hide flag clear, blank sets instant hide. The body bag is a separate loot-drop path with its own delay. `EffectDeath` on its own creator takes the same path as any other.
- **Kept by decision.** Amendment 20: every body lies 60 s (`CORPSE_REMOVAL_TICKS`, or until its death animation ends if later), against the description's 3 s default. This is a deliberate divergence; the clauses on the 3 s default and its timer start are not built. The fade of the body over 1.5 s at the removal (amendment 19) stays; `FadeDelayOnDeath` is not read (it is a look: the frontend fades every body, none vanishes at once). The bag appears at the removal, not at the death.
- **What changed.** The guessed special path for rows that set `destroyobjectdelay` (removed `CORPSE_LINGER_TICKS` after the death animation, with no `FadeOut` announced) is gone, with `CORPSE_LINGER_TICKS`, `BodyBagTable::delayed` and `with_delayed`. Those rows (three in the K1CP table) are removed on the ordinary rule and fade like any body; their value, 1 s, is not used. Timing: they went 3600 ticks after the end of the death animation, they now go 3600 ticks after the death or when the animation ends if later (the animation is a second or two); and those bodies now fade over 1.5 s instead of vanishing. `EffectDeath` on one's own creature already took the ordinary path: there is no exemption in the core.
- **Not built.** `DestroyObjectDelay` per row, and its start at the death tick; both would move content that waits for a body to go (the 60 s rule exists so nothing is shaped around the original's 3 s, ADR-0063).
- **Tests.** `corpse_fade.rs`: `an_appearance_with_destroyobjectdelay_lies_as_long_as_any_body` (was `..._is_removed_after_the_linger_hawk_ramp`); `corpse_fade_party.rs` and `module_deferred_cli.rs` use `CORPSE_REMOVAL_TICKS`.

## Amendment 22 (2026-12-12): `GetObjectByTag` finds carried items

- **Status:** Accepted, both games. No protocol, save-schema or tick-model change.
- **Finding.** In one KotOR II module a reply needs `GetIsObjectValid(GetObjectByTag(...))` on a tag that belongs to an item another script has just put in the pack, and no object of any module has it. The reply is the only way on, and original saves are past it. Across the content, 30 such tags in KotOR II and 13 in KotOR I with K1CP name an item and nothing else.
- **Decision.** `GetObjectByTag(tag, n)` counts the objects of the module first, as before, then the items with that tag (compared without case): those the party holds or wears, then every other, each in handle order. `GetWaypointByTag` and `GetNearestObjectByTag` are unchanged: an item has no place.
- **Provisional.** The order of the results is provisional. No content was found where it decides: no item tag a script names is also the tag of an object.
- **Test.** `items::get_object_by_tag_finds_carried_items_the_partys_first`.

## Amendment 23 (2026-12-12): item templates named by a prefix and a number

- **Status:** Accepted, both games. No protocol, save-schema or tick-model change. Extends decision 3 (the closed set of templates a script can create items from).
- **Finding.** KotOR II names all of its random loot at run time, `"prefix" + IntToString(n)`. In the patched profile 400 of the 623 scripts that create items do so, in 92 modules, for 630 of about 1,000 item templates. The load found only templates a program names whole, so every one of these creates was refused and counted: no random weapon, armour, upgrade, implant, shield, droid part, lightsaber or lightsaber part was ever dropped or found.
- **Decision.** For a program with a create call whose template is computed, a string constant that is not itself a template also stands for every template of the stack whose name is that constant and one to three digits, or several such numbers joined by underscores (`"prefix" + "_" + n + "_" + m`: the 45 stages of KotOR II's own crystal of the player). They are read at the load like the others.
- **Cost.** About 360 more templates for a KotOR II module, with no measurable change in load time (a module loads in 0.65 to 0.75 s before and after). KotOR I gains 8 templates in 3 of its 117 modules.
- **Saves.** A saved module keeps the templates its save lists. Modules entered from now on have them all.
- **Test.** `items::a_template_named_by_a_prefix_and_a_number_is_found`.

## Amendment 24 (2026-12-13): items a script moves without telling the player

- **Status:** Accepted, KotOR II only (its two routines alone have the parameters). Protocol: one event appended within v49, `CoreEvent::ItemNoticeHidden { tick, item, units, gained }`. No save change.
- **Why.** KotOR II swaps items behind the player's back, for example when a scene empties a pack and fills it again. Cotoroid told each of them as "Received" or "Lost".
- **Rule.** When the script asks for it, the core sends the event beside the usual `ItemsChanged`. The frontend leaves those units out of its gained and lost lines and tells the rest of the same item as before. The sound cue goes with the line.
- **Tests.** `k2_shapes::a_kotor_ii_script_makes_and_destroys_an_item_quietly`, `units_a_script_hides_are_not_told`.

## Amendment 25 (2026-12-13): an item is named by its template's file

- **Status:** Accepted, both games. No protocol, save-schema or tick-model change.
- **Finding.** An item placed by a list (a creature's equipment or pack, a container, a store) took its template name from the `TemplateResRef` field inside the UTI. The world keys its templates by the file name, so a template whose field names another file gave an item whose texts were not found: the name fell back to the base item's and the description was empty. Mods make such templates by copying and renaming a file.
- **Decision.** The name in the list entry, which is the file that was read, always wins. `CreateItemOnObject` already did this.
- **Saves.** An item already in a save keeps the name it was saved with. Items placed from now on are right.
- **Test.** `item_text::an_item_is_named_by_its_file_not_by_the_name_inside_it`.

## Amendment 26 (2026-12-14): the order of a pack

- **Status:** Accepted, both games. No protocol or tick-model change. One new saved item field, left out when 0; no migration step. Replaces the arrival order of decision 3.
- **Rule, the party's pack.** It is kept by base item and then by name. A new item goes before the first one that belongs behind it, after its equals. A stack that grows keeps its place.
- **Rule, taken off.** KotOR II puts an item taken off by its name alone (`GameTraits::unequipped_items_go_by_name`). KotOR I uses the rule above for it as well: a behaviour description leaves it open, and no original save has a pack out of order.
- **Rule, elsewhere.** In another creature's pack and in a container the newest item comes first. Lists read from a module, a store or a save keep their order. A store's stock keeps its order (the original's order is unknown).
- **Observed in original saves.** KotOR I: no neighbours of the same base item are out of name order, and no base item is out of order. KotOR II: a handful of names, all from a mod's renamed items, and some base items in a few packs, which the rule for items taken off explains (names ascend in most).
- **The name** is the one the loaded talk table gives, compared byte by byte; the saves hold no pair that tells whether case counts. The order of a pack, and with it the state of a run, therefore depends on the language of the installation, as in the original. Without a talk table an item has only the name embedded in it, and one without a name goes behind its equals.
- **A walk under way** that has passed the place of a new item goes on where it was, so it gives no item twice (our choice).
- **`Item::arrived`.** The inventory screen sorts by "Recent", which read the pack's order. Each item in the party's pack now keeps a count of when it came; items of older saves have none and count as earlier, in the order the pack lists them.
- **Not adopted.** In KotOR II an item taken off does not merge into an equal stack. Ours merges, so that putting things on and off does not split stacks.
- **Also.** An item pushed out of a companion's slot by another now goes to the party's pack (ADR-0058 decision 2), not to the companion's own list.
- **Tests.** `pack_order::` (4), `store::tests::an_item_put_before_the_walk_is_not_a_reason_to_repeat_one`, the `sort_recent_arrived` line of the inventory smoke.

## Amendment 27 (2026-12-15): slots an appearance locks

- **Status:** Accepted, both games (only KotOR II's table has the column). No protocol, save-schema or tick-model change.
- **Finding.** `appearance.2da` has a column `equipslotslocked`, a slot mask (bit n is slot n), that nothing read. Six rows fill it: one locks the body slot, three the off hand, two droid rows most slots. Cotoroid let the player change both.
- **Rule.** The player can neither fill nor empty a slot the creature's appearance locks. The command is refused as `SlotNotAllowed`, and the item options list the slot as not legal.
- **Observed in original saves.** The creature whose row locks the body slot wears the same armour in every save, and the creature whose row locks the off hand has no second weapon there.
- **Provisional.** Scripts are not bound by the lock. A disguise does not count, only the creature's own row.
- **Test.** `item_commands::a_locked_slot_keeps_what_it_holds`.

## Amendment 28 (2026-12-15): a script changes body armour in combat

- **Status:** Accepted. Narrows amendment 12. KotOR I observed; KotOR II takes the same rule, provisional. No protocol, save-schema or tick-model change.
- **Rule.** The refusal of body armour in combat is the player's command alone. A script's equip is done at once, as out of combat. Observed in original play, for armour and weapon.
- **Not known.** Whether the original refuses the player at all; ours still does.
- **Not adopted.** A behaviour description says KotOR I, too, puts an item taken off by its name alone. Amendment 26 observed in original KotOR I saves that no base item is out of order, which that rule would cause.
- **Test.** `equip_queue::a_script_changes_body_armour_in_combat`.

## Amendment 29 (2026-12-16): an item pushed out of its slot joins an equal stack

- **Status:** Accepted, both games. No tick-model or save-schema change, no protocol bump.
- **Was.** An item taken off joined an equal stack; one pushed out by another item did not and became an entry of its own.
- **Rule.** Both join a stack of the same template, charges and properties. The item pushed out goes back after the new one has left the pack, so the two never merge with each other.
- **Contract.** `ItemEquipped.displaced` names the item that now holds the unit: the item itself, or the stack it joined.
- **Basis.** KotOR I: medium. KotOR II: no source covers this route. Its original saves hold partly used stacks of two, which an item taken off cannot make there.
- **Kept.** In KotOR II an item taken off still joins an equal stack (amendment 26, "Not adopted"), though a behaviour description says again, with medium confidence, that it does not.
- **Tests.** `items::an_item_pushed_out_of_its_slot_joins_an_equal_stack`, `items::swapping_two_equal_items_leaves_one_worn_and_one_in_the_pack`.

## Amendment 30 (2026-12-18): a store is not walked; nothing is made on an item; a store's stock grows in place

- **Status:** Accepted (2026-12-18). No protocol or save-schema change. Amends amendment 26 (its "Not built" lines); the unequip and merge rules of amendments 26, 28 and 29 are not touched.
- **Evidence.** A behaviour description of both games (medium confidence, unverified): the first-item and next-item queries on a store answer the invalid object whether or not it holds stock; `CreateItemOnObject` naming a container item as the target answers the invalid object and delivers nothing; scripted creation delivers to creature, placeable and store targets; an identical unit arriving in store stock increments that stock in place, and is discarded when the existing entry is the one that never runs out.
- **Rule.** `GetFirstItemInInventory` and `GetNextItemInInventory` on a store entity answer `OBJECT_INVALID` and change no cursor (counted as `walk:BadTarget`). `CreateItemOnObject` on an item handle answers `OBJECT_INVALID` and makes nothing (`create:BadTarget`); items in Cotoroid hold no items, so there is nothing else to walk. `CreateItemOnObject` on a store joins its stock the way a sale does: an identical finite stack with room grows in place, an infinite entry of the same item takes the units and they are discarded (the call answers invalid), anything else is a new finite entry.
- **Not adopted.** A walk of a container item's own contents and the interleave of a container item with its contents (no such item exists here); a maximum for store stock beyond the base item's stack size (a sale already stops a stack there).
- **Tests.** `stores::an_inventory_walk_over_a_store_answers_invalid_whatever_it_stocks`, `stores::creating_an_item_on_an_item_answers_invalid_and_makes_nothing`, `stores::items_created_on_a_store_grow_an_identical_stack_in_place`, `stores::items_created_on_a_store_that_has_them_without_end_are_discarded`.

## Amendment 31 (2026-12-18): the body bag appears 500 ms after the removal begins

- **Status:** Accepted. KotOR I (a behaviour description, medium). No protocol, tick-model or save-schema change. Replaces the "bag in the tick the body goes" of amendment 6 for a body that leaves a bag; a body with no pack is removed as before.
- **Rule.** When the fade of a body that will leave a bag falls due, the removal begins (`FadeOut` for the frontend) and the body stays for `BODY_BAG_DELAY_TICKS` (30, 500 ms); then it is destroyed and the bag appears where it lay. Corpses still lie for 60 s (amendment 21).
- **Runtime state.** The set of bodies whose removal has begun is not saved; a load starts the removal again.
- **Test.** `corpse_fade::a_body_with_a_pack_leaves_a_bag_that_holds_it_and_goes_when_emptied`.

## Amendment 32 (2026-12-19): KotOR I scripts stop finding an ordinary body after the original's delay

- **Status:** Accepted. No protocol or save-schema change. Narrows the divergence of amendments 20 and 21; a `GameTraits` field (`script_queries_skip_removed_bodies`, KotOR I true, KotOR II false).
- **Evidence.** A behaviour description (medium confidence): an ordinary body is removed `DestroyObjectDelay` seconds after the death, 3 s when the `appearance.2da` cell is blank, and area listings and tag lookups find the creature until then. Measured in original saves: KotOR I saves hold almost no ordinary dead creature; KotOR II saves hold many.
- **Problem.** A respawn script counts the creatures of its pack and skips the respawn while enough are listed. With bodies lying 60 s (amendment 20), dead creatures went on counting 57 s longer than in the original, so fewer packs came back.
- **Decision.** The body stays as decided: it lies 60 s, is lootable and usable, and its fade, removal and bag are unchanged. In KotOR I, from `destroyobjectdelay` seconds after the death (`BodyBagTable::removal_delay_ticks`, 180 ticks when the cell is blank), an ordinary dead creature no longer answers the script queries that look objects up or list them: `GetObjectByTag`, `GetWaypointByTag`, `GetNearestObjectByTag`, `GetNearestObject`, `GetNearestCreature`. (`GetFirstObjectInArea`, `GetNextObjectInArea` and the shapes leave out every dead creature from the death, ADR-0012 amendment 38, and stay so.) Ordinary means: not the player, not a party member or a companion of the party table, not marked indestructible by a script, not plot, its body-bag row does not keep the body. An object id a script already holds stays valid until the real removal; nothing but those queries changes (no loot, bot, tactics or encounter rule reads them).
- **Moment.** From saved state only: the death is the due tick of the creature's pending fade job less `CORPSE_REMOVAL_TICKS` (the death animation is far shorter), and the delay is read from the appearance row. A body whose fade waited for a conversation reads its death up to the wait later. A creature with no pending fade is never hidden.
- **Content that could depend on a body between 3 and 60 s.** None known that the original does not also lose: scripts run by the body itself and held ids work; a conversation with a dying creature starts from an id. A quest that looks for a body by tag later than 3 s fails in the original as well.
- **Not changed.** KotOR II (its bodies are found until removal). The 60 s body and `FadeDelayOnDeath`.
- **Tests.** `corpse_fade::a_dead_creature_is_not_found_by_script_queries_after_the_blank_delay_but_still_lies`, `::a_set_delay_cell_moves_the_moment_scripts_lose_the_body`, `::an_indestructible_dead_creature_is_still_found_by_script_queries`, `::a_companion_body_is_still_found_where_an_ordinary_one_is_not`, `::a_dead_plot_creature_is_still_found_by_script_queries`, `::a_body_scripts_no_longer_find_keeps_its_id_and_pack_until_removal`, `::a_save_between_the_delay_and_the_removal_keeps_scripts_from_finding_the_body`, `::kotor_two_scripts_still_find_a_dead_creature_until_its_body_goes`.
