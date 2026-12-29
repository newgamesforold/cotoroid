<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Items, inventories and equipment

Implementation: `crates/cotoroid-core/src/items/` (`mod.rs`: the types, `equipped_weapon`, the slot-constant check; `store.rs`: `ItemId`, `Item`, `ItemStore`; `slots.rs`: the K1 slot list; `table.rs`: the `baseitems.2da` columns; `load.rs`: the lists at module load and the template scan; `ops.rs`: create, destroy, stack, equip, transfer, the container record; `action.rs`: the queued item actions), `crates/cotoroid-core/src/script/item_routines.rs` (routines), `script/objects.rs` (item handles), `module.rs` (the load), `cotoroid-formats` `uti.rs` (the UTI view).
Decision: ADR-0025 (this contract; section 9 and amendment 1 add protocol v9, section 11 and amendment 2 protocol v20). Stores, credits and the credits item: ADR-0037 (`specs/stores.md`). Builds on ADR-0009 (routine binding), ADR-0012 (queues), ADR-0019 (sheet, no rules dependency), ADR-0020 (the container act), ADR-0021 (loading saves).
Tests: `crates/cotoroid-core/tests/item_text.rs` (item text, v20), `crates/cotoroid-formats/tests/uti.rs` (+ `fuzz/fuzz_targets/uti.rs`); `crates/cotoroid-core/tests/items.rs`, `items_props.rs`; unit tests in `items/` and `script/objects.rs`; `apps/cotoroid-cli/src/module_items.rs`.
CLI: `cotoroid-cli module load <m>` prints the item report and one line per holder; `module run <m> ...` prints the item counters, the routines called and the containers opened (with `--interact`).

Provisional choices are marked as such where they are described.

## 1. References and evidence

Read at the commits of `docs/UPSTREAM.md` (reone `9417f636`, KotOR.js `002dfe03`). The rules below are Cotoroid's own; nothing is ported.

| Question | reone | KotOR.js | Cotoroid |
|---|---|---|---|
| Creature inventory | `UTC.ItemList[].InventoryRes` -> `addItem(resref, 1)`, which merges by resref | `ItemList` child structs | one item per entry, no merge at load |
| Creature equipment | `UTC.Equip_ItemList[].EquippedRes` -> `equip(resref)`, slot from the base item | the struct **type** is the slot flag (`ModuleCreatureArmorSlot`) | the struct id is the slot flag; else the first allowed slot |
| Container contents | `UTP.ItemList[].InventoryRes` | `ItemList` | as creature inventory |
| Item fields | `Item::loadUTI`: `BaseItem`, `Tag`, `Charges`, `StackSize`, `Plot`, `Identified`, `Stolen`, `Cost`, `AddCost`, variations; properties TODO | `ModuleItem` | `BaseItem`, `Tag`, `StackSize`, `Charges`, `Plot`, `Identified`, `Stolen`; properties counted |
| `CreateItemOnObject` | merges by resref, no stack cap | - | merges up to `stacking`, new stacks for the rest |
| `GetFirst/NextItemInInventory` | `_itemIndex` over the pack | - | one cursor per owner over the pack |
| `GetItemPossessor`, `GetNumStackedItems`, `ActionEquipItem`, ... | `RoutineNotImplementedException` | - | implemented |

`nwscript.nss` (K1) declares every routine of section 5 with the signatures in the table of `item_routines.rs`; the second-set slots `INVENTORY_SLOT_RIGHTWEAPON2` and `...LEFTWEAPON2` are not declared in K1 (13 of the 15 slot constants are, and agree with the table).

## 2. The item

| Field | Source | Notes |
|---|---|---|
| `template` | `TemplateResRef` or the list entry's name | lowercase; none for an inline (saved) item |
| `tag` | `Tag` | as stored; compared ASCII case-insensitively |
| `base_item` | `BaseItem` (required) | row of `baseitems.2da`; a row the table lacks is counted |
| `stack_size` | `StackSize` | at least 1; default 1 |
| `charges`, `plot`, `identified`, `stolen` | `Charges`, `Plot`, `Identified`, `Stolen` | defaults 0, false, false, false |
| `properties` | `len(PropertiesList)` | counted only |
| `droppable` | list entry `Dropable` | a creature's worn or pack entry: true only when non-zero (ADR-0025 amendments 7 and 10); otherwise true when absent or not from a list |
| `non_equippable` | `SetItemNonEquippable` | |
| `location` | where it is | section 3 |

Missing optional labels are listed per template (`Uti::missing`) and counted per label in the load report.

## 3. Places and slots

`ItemLocation::Inventory(owner)` (a creature, the player or a container) and `ItemLocation::Equipped { owner, slot }` (a creature or the player). One place per item; one item per slot; the party's pack is kept by base item and then by name, and any other inventory has its newest item first (ADR-0025 amendment 26; KotOR II puts an item taken off by its name alone). `arrived` counts when an item reached the party's pack. Flags: `1 << slot`.

| Slot | n | Flag | | Slot | n | Flag |
|---|---|---|---|---|---|---|
| head | 0 | 0x1 | | belt | 10 | 0x400 |
| body | 1 | 0x2 | | creature left | 14 | 0x4000 |
| hands | 3 | 0x8 | | creature right | 15 | 0x8000 |
| right weapon | 4 | 0x10 | | creature body | 16 | 0x10000 |
| left weapon | 5 | 0x20 | | creature armour | 17 | 0x20000 |
| left arm | 7 | 0x80 | | right weapon 2 | 18 | 0x40000 |
| right arm | 8 | 0x100 | | left weapon 2 | 19 | 0x80000 |
| implant | 9 | 0x200 | | | | |

## 4. Operations

Each validates first and changes nothing when it refuses; refusals are counted as `operation:reason` (`no_such_item`, `not_possessed`, `non_equippable`, `slot_not_allowed`, `bad_slot`, `not_a_creature`, `not_equipped`, `bad_target`, `template_unavailable`).

- **Create:** target a creature, the player or a placeable. Fill partial stacks of the same template and base item, then new stacks of at most `stacking`. A non-stackable item is made once.
- **Equip:** owner is a creature or the player; the item is in the owner's possession (pack or another slot), or, for a party member, in another member's pack (the party shares one pack; an item another member wears stays theirs); not `non_equippable`; `equipableslots` has the slot's bit (a missing table row refuses); an item already in the slot goes to the end of the pack.
- **Unequip / transfer:** to the end of the target's pack, merging into a partial stack of the same template.
- **Set stack size:** `clamp(n, 1, stacking)`; a negative or zero value is 1.
- **Destroy:** at once. An entity destroyed (`DestroyObject` on a creature or placeable) destroys what it holds.
- **Most damaging**: see ADR-0025 decision 4.
- **Item actions** (`ActionEquipItem`, `ActionUnequipItem`, `ActionGiveItem`, `ActionTakeItem`, `ActionEquipMostDamaging*`): queued on the caller, done in the tick they reach the front, not committed (a steer cancels a queued one). A give needs the item in the caller's possession, a take needs it in the other object's.

## 5. Routine answers

| Routine | Answer |
|---|---|
| `GetItemPossessor(item)` | the holder (pack or slot), else `OBJECT_INVALID` |
| `GetItemPossessedBy(creature, tag)` | first match, pack then equipment by slot; empty tag: none |
| `CreateItemOnObject(template, target, n)` | the first item touched, else `OBJECT_INVALID`; on a store it joins the stock (identical stack grows in place); on an item it answers `OBJECT_INVALID` (ADR-0025 amendment 30) |
| `GetItemInSlot(slot, creature)` | the item, else `OBJECT_INVALID`; slot outside 0..31: `OBJECT_INVALID`, counted |
| `GetFirstItemInInventory(o)`, `GetNextItemInInventory(o)` | pack walk, equipment excluded; a store or an item answers `OBJECT_INVALID` (ADR-0025 amendment 30) |
| `GetBaseItemType(item)` | `BaseItem`; a non-item: `BASE_ITEM_INVALID` |
| `GetItemStackSize`, `GetNumStackedItems` | the stack size; a non-item: 0 |
| `SetItemStackSize(item, n)` | clamp |
| `GetHasInventory(o)` | creature or player: true; placeable: `HasInventory`; else false |
| `SetItemNonEquippable(item, flag)` | sets the flag |
| `GiveItem(item, to)` | immediate transfer from whoever holds it |
| `GetTag`, `GetIsObjectValid`, `DestroyObject`, `GetPlotFlag`, `SetPlotFlag` on an item | the item's tag, liveness, immediate destruction, plot flag |

## 6. Containers

`Interact` on a placeable with `HasInventory` opens it (ADR-0020) and `World::note_container_opened` records `(item, base_item, stack)` for each item in its pack, in order. Nothing moves.

**Remains (ADR-0025 amendment 4).** The body of a dead creature that is no party member and still holds something in its pack is a container too (`World::has_remains`): `Interact` opens it (`OpenContainer`), `TakeItem` and `TakeAll` take from the pack, `ContainerOpened` lists it. What it wears stays on it unless its list entry is flagged `Dropable` (ADR-0025 amendment 7: flagged items join the pack, in slot order, when the body is opened, emptied or faded); once nothing is left to give it is refused as `Dead` again. No entity is made while the body lies (the body fades after a few seconds and leaves a bag in its slot: section 13). Since amendment 10 only `Dropable` pack entries count: a body whose pack has none and wears nothing droppable has no remains, and its other pack items are destroyed when it is opened, emptied or faded, so they reach no bag.

CLI: `content holders --tag TAG [--tag ...] [--template RESREF ...] [--module M]` finds where an item comes from: the UTI templates whose tag matches, the UTC, UTP, UTM, UTD, UTT and GIT files that carry one of them in a resref or string field (with the field path), and the scripts whose bytes name the tag or a template (read them with `ncs run SCRIPT --module M --disasm`). Resrefs and field paths only; keep the output outside the repository.

## 7. The weapon function

`items::equipped_weapon(world, creature) -> Option<ItemId>`: right-hand slot, then creature weapons right, left, body. `items::equipped_weapon_row(world, creature)` adds the `baseitems.2da` row (dice, critical threat and multiplier, weapon type, ranged).

## 8. Known gaps (section 9 closes the container, equip, acquire-hook and saved-inventory gaps)

Gold and credits and stores (built, ADR-0037, `specs/stores.md`), item properties and their effects, acquire and lose hooks, ground items and pick-up, drops on death, two-handed and off-hand rules, weight, armour class from armour, item activation. Templates a script computes at run time and no program holds a constant for. The player's own starting equipment (no template, no save yet).

## 9. The player's inventory and containers (ADR-0025 amendment 1, protocol v9)

Implementation: `items/commands.rs` (the five commands, the views, the refusal names), `items/hooks.rs` (the module and container hooks), `items/carry.rs` (the player's items across a transition), `items/saved.rs` (saved inventories), `script/item_hook_routines.rs`, `cotoroid-save` `items.rs`, `apps/cotoroid-cli/src/module_inventory.rs`, `crates/cotoroid-frontend/src/stepper/inventory.rs`, `world/inventory_api.rs`, `frontends/godot/scripts/inventory_panel.gd`.
Tests: `crates/cotoroid-core/tests/item_commands.rs`, `item_commands_props.rs`, `item_transition.rs`, `saved_items.rs`; `crates/cotoroid-godot/tests/item_adapters.rs`; unit tests in `items/commands.rs`, `cotoroid-save` `items.rs` and `module_inventory.rs`.

| Command | Does | Refusals (in order) |
|---|---|---|
| `TakeItem { actor, container, item }` | moves the item from an open container into the leader's pack (merging stacks) | actor checks, then `UnknownTarget`, `NotAContainer`, `NotOpen`, `Locked`, `OutOfRange`, `NoSuchItem`, `NotInContainer` |
| `TakeAll { actor, container }` | the same for every item, in the container's order | the container checks, `Empty` |
| `PutItem { actor, container, item }` (v33, ADR-0045) | moves one unit (a stack keeps the rest) from the party's unworn pack into an open container; its `OnInvDisturbed` reads it as added | actor checks, the container checks, `NoSuchItem`, `NotInPack`, `PlotItem` |
| `CloseContainer { actor, container }` (v47, ADR-0045 amendment 1) | closes an open placeable container; its `OnClosed` reads the container's last disturbance (`GetInventoryDisturbItem`, `GetInventoryDisturbType`, `GetLastDisturbed`); a closed container or a body changes nothing | actor checks, `UnknownTarget`, `NotAContainer` |
| `Equip { actor, item, slot }` | wears or wields an item the actor holds; the item in the slot goes back to the pack, into an equal stack when there is one (ADR-0025 am. 29) | actor checks (any party member), `NoSuchItem`, `NotPossessed`, `NonEquippable`, `BadSlot`, `SlotNotAllowed`, `InCombat` (body armour in combat) |
| `Unequip { actor, item }` | takes a worn item into the pack | `NoSuchItem`, `NotPossessed`, `NotEquipped` |

All five act at once, are in class `Interaction`, and are admissible while paused. A take needs the container opened by an `Interact` (the open state is the core's) and the leader within 1.5 m on the ground. Events: `ContainerOpened` (also when reached again, `reopened`), `ItemMoved`, `ItemEquipped`, `ItemUnequipped`. Queries: `Inventory { owner }`, `Equipment { owner }`.

| Hook and routines | Fires |
|---|---|
| module `Mod_OnAcquirItem`: `GetModuleItemAcquired`, `GetModuleItemAcquiredFrom` | an item arrives at a party member by a take, give or transfer, or is created there |
| module `Mod_OnUnAqreItem`: `GetModuleItemLost`, `GetModuleItemLostBy` | an item leaves a party member by a transfer |
| placeable `OnInvDisturbed`: `GetInventoryDisturbType`, `GetInventoryDisturbItem`, `GetLastDisturbed` | an item is moved in or out of the container by a transfer |

The player's items are carried across a module transition **with their handles**: a handle is never reused within a run (ADR-0025 amendment 3). A save start reads `INVENTORY.res` as the player's pack and the player's `Equip_ItemList` as its equipment.

CLI: `--take TICK:CONTAINER[:ITEM|all]`, `--equip TICK:ITEM[:SLOT][@ACTOR]`, `--unequip TICK:ITEM[@ACTOR]` (ACTOR `#N` or a tag: a party member, found at that tick when it joins during the run; the player by default; each creature holds its own pack, so the item must be in that actor's pack), `--stealth TICK:on|off[@ACTOR]` (`SetStealth`, leader only), `--inventory`, `--item-trace` on `module run`; an item that a script creates during the run is named by its id (`#N`, listed by `--item-trace`).

## 10. Using an item (ADR-0030, protocol v11)

Implementation: `crates/cotoroid-core/src/use_actions/` (`props.rs`: the decoded properties; `item.rs`: the use, the cost, the activation hook and event, the power list; `player.rs`: the four commands' validation and phase 1), `script/use_routines.rs` (routines), `powers/mod.rs` (`CastAction::item`, one call in the effect step). Tests: `crates/cotoroid-core/tests/use_actions.rs`, `use_actions_props.rs` (+ `use_common/`), unit tests in `use_actions/props.rs`; `crates/cotoroid-godot/tests/action_adapters.rs`; `apps/cotoroid-cli/src/module_actions.rs`. CLI: `module run <m> --use-item TICK:#ACTOR:#ITEM[:#TARGET] --action-trace`.

**The item property.** `Item::props` (serde) is the decoded `PropertiesList` (`PropertyName`, `Subtype`, `UsesPerDay`, `UpgradeType`; 64 entries at most). The only property acted on is the activation property, the id the registry names `ITEM_PROPERTY_ACTIVATE_ITEM` (10 in both local profiles), whose subtype is a `spells.2da` row (KotOR.js `ModuleItem.useItemOnObject` queues `ActionItemCastSpell` for its `CastSpell` property; reone has no item use). The first one with no `UpgradeType` is the item's power; a property that needs an upgrade is skipped and counted. The items of the local profiles that carry it have `Charges` 0 and no `UsesPerDay`: single-use stacks (medpacs, stims, grenades); one droid shield has `Charges` 10. Every other property stays counted and inert.

**The command.** `UseItem { actor, item, target, queue }` (leader, class `Interaction`; `Replace` clears the actor's queue, `Append` joins it, `Order` joins the order list of `specs/combat.md` section 6a, `Free` is below; paused: every form). Refusals in order after the actor and target checks: `NoSuchItem`, `NotPossessed` (no member of the party holds it: the pack is shared), `NotUsable` (no activation property), `UnknownPower` (the table has no such row). It queues the ADR-0028 cast with the item on it and the `cheat` flag (no Force points, no knowledge needed). The cast is the power's: range from the `range` letter (touch 2.25 m, long 28 m), facing, the conjuration animation, `conjtime + casttime` to the effect (170 + 1,330 ms: 90 ticks), the round it occupies, a started cast committed, cancelled by a steer during the approach.

**A free item (ADR-0047 section 2; a decision).** `UseItem` with `QueueMode::Free`, admissible on no other command. The item's power must not be hostile and the target must be the actor or a party member (else `CannotUse(NotFree)`). Accepted, it takes effect in the command phase, also through `apply`: the impact script runs, the item is spent and the activation hook is queued, with `CastCompleted` and `ItemUsed` as usual. There is no `CastStarted`, no action, no animation, no range check and no change to any queue, round or order; a failure (a target dead or gone) reports `CastFailed` and spends nothing. In combat one per actor per 180 ticks, refused `CannotUse(ItemThisRound)`; out of combat no limit, and what was used then does not count. Through `apply` it acts as of the tick about to run, so `apply(a); step(b)` stays `step(a ++ b)`, expiry times included; the exceptions are an effect of the actor that expires in that very tick, whose expiry runs after the item rather than before, and the second of two uses in one batch of a one-unit stack, which is accepted and fails `ItemGone` instead of being refused; neither leaves a different item count.

**When the power takes effect**: the item must still exist (else `CastFailed { ItemGone }`, nothing spent); then `ItemUsed` is reported with the charges and units left; the module's `Mod_OnActvtItem` is queued due now; the impact script runs (so the hook runs after it, in the same tick's script phase). The cost follows the property's charge row: charges from **one unit** of the stack (the first charge puts the other units aside in the pack as they were, and the last takes that unit alone, so a stack is worth its units times their charges; decision, ADR-0028 amendment of 2026-12-16), or one unit of the stack for the single-use row. A counted or timed use is one unit's too. The last unit's item stays valid until the hook has run (`Job::DestroyItem` after the hook), so `GetItemActivated` and `GetTag` work in it.

**Routines** (5, `script/use_routines.rs`): `GetItemActivated` (the item), `GetItemActivator` (who used it), `GetItemActivatedTarget` (the object the power was cast at), `GetItemActivatedTargetLocation` (its place, else the aimed one), each valid only in the activation hook's run; `ActionUnlockObject` (`specs/interaction.md` section 11). K1CP call sites: 2, 1, 0, 0, 15. `GetCurrentAction` answers `ACTION_ITEMCASTSPELL` for an item's cast.

**Frontend.** `ItemView::usable` (an activation property whose power the table has) shows a Use button; `World::item_power_is_hostile` says whether the player picks a target. `Query::Powers { owner }` lists the powers an owner knows with cost, reach and whether it can pay now.

**The quickbar (ADR-0047 section 5).** `Query::Quickbar { actor }` (`World::quickbar_view` in `use_actions/item.rs`) lists the packs of every party member (the actor must be in the party, else empty) for items that `item_usable`, grouped by `(base item, activation power)` in that order (a `BTreeMap`), with the units summed over all stacks, the lowest item id of the group to pass to `UseItem`, `hostile` (`item_power_is_hostile`) and `thrown` (`item_is_thrown`: hostile with a range, the throw rule of `powers/throw.rs`). Worn items are not listed. Read-only. Tests: `tests/combat_preview.rs`.

**Not done.** `UsesPerDay` (counted); an activation property gated by an upgrade counts while that upgrade is installed, and each eligible property is its own power and talent, the Security and computer spike items and the trap item of the activation family (`ITEM_PROPERTY_SECURITY_SPIKE`, `_COMPUTER_SPIKE`, `_TRAP`), identify, item cost, `GetItemHasItemProperty`, the effects of passive properties, using an item from a container or the ground, a companion using an item by its own command (the leader acts).

## 11. Item names and descriptions (ADR-0025 amendment 2, protocol v20)

Implementation: `crates/cotoroid-core/src/items/text.rs` (`LocText`, `ItemTexts`, `World::item_text`, `World::item_text_refs`), `Uti::{name, description, desc_identified}` in `cotoroid-formats`, `ItemText` in `cotoroid-protocol`.

**What is read.** `LocalizedName`, `Description` and `DescIdentified` of the UTI, each a `CExoLocString` (a talk-table reference and the embedded substrings), and the `Identified` flag the item already has. An item made from a template reads them from the template (`ItemStatic::templates`, content, re-read by name on restore). An item that carries its own fields (read from an original save, no template) keeps the three strings in `Item::text`, saved with it and left out of a checkpoint when there are none.

**Which description applies**. The identified item's `DescIdentified`, the other's `Description`; when the preferred one has no reference and no non-empty embedded string, the other. The choice is made from the data alone, never from the talk table. The name is always `LocalizedName`.

**How a string resolves**. The talk-table entry of the reference when the attached table has non-empty text for it; otherwise an embedded substring: the table's language first (gender 0 first), else the first non-empty one. No table attached: the first non-empty embedded string. A string that gives nothing is `None`. No token is substituted.

**What a view carries.** `ItemView::text` is an `ItemText`: `identified`, `name_ref`, `description_ref` (the references of the string chosen above, `None` when it has none) and the resolved `name` and `description`. The references and `identified` are state and appear in every `ItemView`, events included. The resolved strings are presentation: they are filled only by `Query::Inventory`, `Query::Equipment` and `Query::Store` (so in `StoreView::stock`), and are `None` in `CoreEvent::ContainerOpened` and `CoreEvent::StoreOpened` and in the default value. `ItemOptionsView` (ADR-0035) carries no text: the bot never reads names (ADR-0035 section 4).

**Not done.** Icons; `<CUSTOMn>` substitution; names of creatures, placeables or doors; item property text; hiding an unidentified item's name; the `Stolen` marker; any event that announces a text change (nothing in the core changes `identified` after the item is made).

## 12. Floor items (ADR-0025 amendment 5)

Implementation: `crates/cotoroid-core/src/items/floor.rs` (`World::create_item_on_floor`, `floor_item_phase`, `is_floor_item`, `FloorItem`), `script/object_routines.rs` (the routine), `items/load.rs` (`close_over_creates` scans both create routines), `spawn.rs` (`ObjectsState::floor_items`). Tests: `tests/floor_items.rs`, `tests/cotoroid_saves.rs` `a_floor_item_taken_by_the_player_resumes_exactly`.

An item has no position (ADR-0025 decision 1), so an item on the ground is held by a **floor container**: a placeable entity, `Useable`, with an inventory, no tag, no hooks and no template, at the place of the call, holding the one item. Everything else is the container path (section 6 and section 9).

| Question | Rule | Evidence |
|---|---|---|
| `CreateItemOnFloor(sTemplate, lLocation, bUseAppearAnimation)` | Makes the container and one item of the template (stack 1); returns the item (`OBJECT_INVALID` when the world lacks the template, or has no module or scripts, or has made 2,048 objects) | ADR-0025 amendment 5 |
| The template | Found like `CreateItemOnObject`'s: first-argument string constants of both routines in the loaded programs, and the template constant of a `CreateObject` site whose type constant is `OBJECT_TYPE_ITEM` | ADR-0025 decision 8, amendment 16 |
| `CreateObject(OBJECT_TYPE_ITEM, sTemplate, lLocation, bUseAppearAnimation)` | The same as `CreateItemOnFloor`: returns the item; also counted in `ObjectsStats::created` (`item`) and `created_by_template`; a template the world lacks is refused `not_in_catalog:<template>` | ADR-0025 amendment 16 |
| The place | The location's position and facing, not snapped to the walkmesh | choice |
| Seen by a frontend | `CoreEvent::ObjectCreated` (descriptor: `Placeable`, no tag or template, `model` = `<itemclass>_<variation:03>` when `baseitems.2da` names an item class); `created_objects()` | ADR-0025 amendment 5 |
| Picking it up | `Interact` (default action `OpenContainer`), then `TakeItem` / `TakeAll`; the acquire hook, stacking and credits absorption are the container's | ADR-0025 amendment 5 |
| Gone when empty | The floor-item phase (after the commands of a step; not while paused) destroys a floor container that holds nothing: a take, a `GiveItem` or a `DestroyObject` of the item | choice |
| `GetItemPossessor(item)` | The container (the original has no possessor) | choice |
| `bUseAppearAnimation` | Ignored (counted: `appear_animation_ignored`) | as `CreateObject` |
| Saved | The entity, the item, the open state; `ObjectsState::floor_items` (entity to model), left out while empty (ADR-0031 amendment 11) | |

**Counters.** `ItemStats::floor_created`, `floor_refused`, `floor_emptied` (not saved); `module run` prints `floor items: made N, refused N, emptied N`.

## 13. Bodies that fade and the body bag (ADR-0025 amendment 6)

**The bag comes 500 ms after the removal begins (ADR-0025 amendment 31).** For a body that leaves a bag the fade job first starts the removal (`FadeOut`), and `BODY_BAG_DELAY_TICKS` (30) later destroys the body and makes the bag; a body with no pack goes at once. The set of bodies whose removal has begun is not saved.

Implementation: `crates/cotoroid-core/src/corpse.rs` (`BodyBagTable`, `CorpseStats`, `World::queue_corpse_fade`, `World::fade_corpse`, `CORPSE_REMOVAL_TICKS`, `CORPSE_LINGER_TICKS`), `combat/damage.rs` (`kill` queues the fade), `script/scheduler.rs` (`Job::Fade`), `items/floor.rs` (`spawn_container`, `announce_container`), `module.rs` (`body_bag_table`), `spawn.rs` (`ObjectsState::body_bags`, `corpses`). Tests: `tests/corpse_fade.rs`, `tests/corpse_fade_party.rs`.

| Question | Rule | Evidence |
|---|---|---|
| When does a body fade? | The creature is removed `CORPSE_REMOVAL_TICKS` (3600, 60 s; decision of 2026-11-29, ADR-0025 amendment 20; the original's is about 3 s) after its death, or when its death animation ends if later; a creature whose `appearance.2da` row sets `destroyobjectdelay` is removed `CORPSE_LINGER_TICKS` (3600, 60 s, a guess) after its death animation instead. The body fades out over 1.5 s at the removal (`FadeOut` with no hold, presentation only; ADR-0025 amendment 19) | ADR-0025 amendments 18 to 20; the ramp: Cotoroid Fixes FIX-001. In KotOR I script queries stop finding an ordinary body after the original's delay (3 s, or `destroyobjectdelay`) though it lies 60 s (amendment 32) |
| Who never fades | The player, a party member, a companion of the party table, a creature that is not dead when the job falls due (raised), a creature placed dead by the content or by an original save | ADR-0025 amendment 6 |
| `SetIsDestroyable(FALSE)` | The body stays (tested when the job falls due, so a flag set after the death counts) | `nwscript.nss` |
| `bodybag.2da` `corpse` 1 (rancor, krayt rows) | The body stays: it is the remains | `bodybag.2da`, the saves |
| The conversation's owner or speaker, while it runs | The fade waits (rechecked every 60 ticks) | choice |
| What the fade leaves | A body with a pack leaves a **body bag**: a floor container (section 12) at the body's place with the very items of the pack, destroyed when emptied. Worn items go with the body. A body with no pack leaves nothing | `IsBodyBag` placeables in original saves |
| The bag's handle | The body's index with generation 1: no index is taken, no later handle shifts; the body's own handle is stale | ADR-0025 amendment 6, decision 3 |
| The bag's model | `appearance.2da` `body_bag` -> `bodybag.2da` row -> its `appearance` -> `placeables.2da` `modelname` (lowercase); none without the tables | content tables |
| Looting before the fade | Unchanged (section 6, amendment 4): the body is a container for its pack while it lies | |
| What a frontend sees | `Died`, then at the removal `FadeOut { hold_ticks: 0 }` (not for a `destroyobjectdelay` row), `EntityDestroyed` of the body and `ObjectCreated` of the bag (creator = the creature) in the same tick: the frontend fades a copy of the body where it lay over 1.5 s; the bag is seen at once | ADR-0025 amendment 18 |
| Saved | The `Job::Fade` in the scheduler queue, the counters, the bag as an ordinary entity (ADR-0031 amendment 14) | |

CLI: a **deferred** entity word (one resolved at its tick, for an object made at run time) names the live entity of the index with the highest generation (`module_deferred::resolve_at`), so it opens a bag in the slot of a made creature that faded. A word that names an entity of the module load is resolved when the command line is read, to the body: it must come while the body lies (a loot word aimed at a body 2,000 ticks after the kill is `unknown_target`), and no word names a bag made from a loaded creature (open for the CLI).

## 14. Item properties that act while worn, and equip restrictions (ADR-0030 amendment 2, protocol v29)

Implementation: `crates/cotoroid-core/src/items/properties.rs` (section 17 adds families; the mapping to effects, the grants, the restriction checks, the two-hand rule), `items/restrict.rs` (`ItemRestrict`, the `baseitems.2da` restriction columns; `PropCosts`, the cost tables), `items/table.rs` (`BaseItemRow::restrict`, `BaseItemTable::costs`), `items/ops.rs` (`check_equip`, `equip_item`, `unequip_item`, `transfer_item_by`, `destroy_item` call the layer), `items/carry.rs` (the player's grants cross a transition), `use_actions/props.rs` (`ItemProp` gains `cost_table`, `cost_value`, `param1`, `param1_value`), `module.rs` (reads the cost tables at load), `apps/cotoroid-cli/src/content_itemprops.rs` (`content item-props`). Tests: `crates/cotoroid-core/tests/item_properties.rs`, unit tests in `items/properties.rs` and `items/restrict.rs`, the protocol round trip. No behaviour description covers item properties; the evidence is the content (counts below), `nwscript.nss` (the `ITEM_PROPERTY_*` and `DAMAGE_BONUS_*` constants) and KotOR.js `ItemProperty` (read, nothing ported; it reads the same cost tables).

**What is read.** A UTI property is `PropertyName`, `Subtype`, `CostTable`, `CostValue`, `Param1`, `Param1Value`, `UsesPerDay`, `UpgradeType` (`ItemProp`; 255 is none). The property ids are the registry's `ITEM_PROPERTY_*` constants by name. `CostTable` is a row of `iprp_costtable.2da`, which names a 2DA; `CostValue` is a row of that table, read as its `value` column, else its `amount` column; for the damage table the row itself is the `DAMAGE_BONUS_*` constant (1 to 10). The subtype is the number the property's own table uses, which for the families built is the same number as the engine constant: ability (0 to 5), skill row, `SAVING_THROW_TYPE_*`, `SAVING_THROW_*`, armour class kind (`AC_*_BONUS`), damage type as a bit (`1 << row`).

**Equipping.** An item entering a slot gives its wearer **permanent effects** through the existing effect API (`World::test_apply_effect`, public and not specific to tests); the effect ids are kept per item (`ItemWorld::granted`, saved, left out while empty). Leaving the slot (unequip, displacement, a transfer, a destroy, the wearer's destroy) removes exactly those effects. Items equipped when a module loads, when a creature is created at run time and when a party member arrives in a module give their properties at that point; the player's effects and grants travel across a transition together. The derived view, the save and the event stream need nothing else: `EffectApplied` and `EffectRemoved` are what a frontend sees.

| Family (K1 id; k1-patched templates, of which need an upgrade) | Effect | Provisional choices |
|---|---|---|
| Ability bonus (0; 58, 7) and decreased ability score (19; 0) | ability increase / decrease | any slot |
| Armour class bonus (1; 97, 13) and decreased armour class (20; 0) | defence increase / decrease | dodge kind on every slot, summed with no cap (ADR-0026 amendment 27) |
| Attack bonus (38; 301, 260), attack penalty (8; 5, 0), decreased attack modifier (41; 0) | attack increase / decrease, `ATTACK_BONUS_ONHAND` in the main hand and `_OFFHAND` in the left | a weapon slot only |
| Enhancement bonus (5; 140, 68) | attack increase; **since 2026-11-07 the damage of values 1 to 5 is not an effect but is read at the hit** (flat, once, in the weapon's type, never multiplied, section 17) | a weapon slot only |
| Damage bonus (11; 368, 276), decreased damage (15; 1, 0) | decreased damage: damage decrease. **Since 2026-11-07 the damage bonus is not a worn effect** (flat rows and dice rows are read at the hit with their own type, section 17); the sheet's derived `damage_effects` no longer include the flat bonus or the enhancement damage | a weapon slot only |
| Saving throw (26; 1, 0), specific (27; 15, 0), reduced (33; 2, 0), reduced specific (34; 13, 0) | saving throw increase / decrease | any slot |
| Skill bonus (36; 75, 1), decreased skill (21; 0) | skill increase / decrease | any slot |
| Bonus feat (9; 34, 0) | the feat joins the sheet while worn, if the wearer lacks it | any slot |
| Armour's Dexterity cap and base armour class | already derived by `cotoroid-rules` from the base item's `baseac` and `dexbonus` | no change |

A property needing an upgrade is skipped and counted. The second weapon set and the natural weapon slots give nothing while worn; the creature armour slot gives its properties, with the role of the body slot (ADR-0025 amendment 9). **Left, counted by name** in `ItemStats::unmodelled` as `property:NAME` (`property:id_N` for a property with no name here), mapped to the effect kind when the effect layer has it: damage reduction (16; 0), damage vulnerability (18; 0), the light property (29; 3), the families against an alignment group or a racial group (2, 3, 4, 6, 7, 12, 13, 39, 40), monster damage (51; 33), the spike and trap items (37, 53, 46), disguise (built). **Built (section 17):** immunity, damage immunity, damage resistance, Force resistance, blaster bolt deflection, true seeing and the on-hit properties. Two property ids are handled elsewhere: the activation property (10, ADR-0030) and the limit properties below.

**Restrictions.** `World::check_equip` refuses, after the checks of section 4, in this order (each a reason of `EquipRefusal` since v29):

| Check | Refusal | Rule |
|---|---|---|
| `reqfeat0`..`reqfeat4` of the base item | `NotProficient` | the **first** listed required feat decides (a later one does not; the all-proficiency feat passes the gate). Armour classes list the lighter classes too: 4/5/6; a weapon row lists one proficiency; implants list their implant level |
| `droidorhuman` | `WrongBody` | **Since 2026-11-07:** 0 anyone, 1 only the Human race (`RACIAL_TYPE_HUMAN`, 6; melee weapons, gauntlets, belts, masks, robes, implants), 2 only the Droid race (`RACIAL_TYPE_DROID`, 5; plating, sensors, shields, utility devices), any other value refuses. The creature's `race` is read, not its sub-race. It was "1 = not a droid" |
| `denysubrace` | `WrongBody` | bit `n` of the mask forbids sub-race `n`; the robes and the heavier armour forbid sub-race 1, `SUBRACE_WOOKIE` |
| limit properties | `ClassLimit`, `WrongBody` (racial), `FeatLimit`, `AlignmentLimit` | class (44; 0 templates in the content), racial type (45; 84), feat (57; 144), alignment group (43; 24); **since 2026-11-07** among class limits and among race limits one match is enough, every feat limit and every alignment limit must hold, and all kinds present are checked together (a matching class does not cancel a failed feat); alignment bands: light at 67 or more, dark at 33 or less, neutral between |
| the hands | `OffHandBlocked` | an off-hand weapon is refused while the main hand of its set holds a weapon that fits no off-hand slot |

**Equipping in combat and in the queue.** The player cannot change body armour while its owner is in combat (`EquipRefusal::InCombat`); re-equipping the worn item is still a no-op. A script can (observed; ADR-0025 amendment 28). A queued equip completes when it reaches the front of the queue whatever `bInstant`. A pending equip for the same slot or the same item in the owner's queue is updated in place (item and slot) instead of added.

Only the player and the party are checked: a creature a script dresses keeps whatever the content gives it, as the module load does. **No minimum level or ability** exists in the item data (`baseitems.2da` has no such column and no property carries one), so none is checked. The two-hand rule is the data's: a weapon whose `equipableslots` has the main hand and not the off hand (two-handed swords, double-bladed weapons, rifles, repeating blasters, the quarterstaff) uses both hands. Equipping one **empties the off hand of its set** (the off-hand item goes to the pack with `ItemUnequipped`, and what it gave goes). `ActionEquipMostDamagingMelee(_, TRUE)` and the scripts' `ActionEquipItem` go through the same checks.

CLI: `content item-props [--module M]` prints the property table for a profile (numbers only). Counters in `ItemStats::unmodelled`: `property:applied`, `property:needs_upgrade`, `property:inactive_slot`, `property:no_value`, `property:weapon_bound_outside_a_weapon_slot` and the names above.

## 15. Grenades (ADR-0030 amendments 4 and 9, protocol v29)

A grenade is an item with the activation property whose power is hostile (section 10); using it queues the cast. Amended 2026-11-06 (ADR-0030 amendment 9, medium confidence); what the behaviour description does not settle stays **provisional**.

- **Content.** `cotoroid-cli content grenades` lists the activation items by spell row (labels, script names, counts only). Both profiles: 10 grenade rows (87 to 96), 12 templates. Nine rows run one script that branches on the spell id; the plot grenade has its own.
- **The throw.** At an **object**: a clear line (walls and closed doors block); the thrower walks to get one, or the cast fails `Unreachable`. At a **floor point** (`UseItemAt`, snapped to the walkmesh within 1.5 m, `NotOnFloor` beyond): distance and facing only, no line check and no walk-round (G5; before 2026-11-06 it needed a line too). The approach range is the research's base 28 m.
- **Timing (G1).** The action is 1,500 ms. Release is at **42 ticks (700 ms) under 10 m and 48 ticks (800 ms) from 10 m**. At release the distance `D` to the resolved target is measured and the impact lands `1000 D / (2 + 3 ln D)` ms later (integer Q30 maths); under 1 m counts as 1 m (500 ms, provisional). `CastStarted.impact_tick` is an estimate from the distance at the start. The old fixed 90 ticks is gone. A released grenade lands on schedule even if the thrower is interrupted, moves or dies: at release the impact becomes a scheduler job (`Job::GrenadeImpact`), which Cotoroid saves already carry.
- **Update of 2026-11-06 (ADR-0030 amendment 9).** It confirms no doors or placeables and no line from the blast centre, thermal detonator included. **The push:** the thermal detonator's push is requested at once, even on a successful save, and its 60 damage follows after 500 ms; the content script does both (`DelayCommand`, `EffectForcePushTargeted`) and the engine supports them (test `a_scripted_push_lands_at_once_and_its_delayed_damage_after_half_a_second`, `tests/mechanics_69c.rs`); **the push distance and direction are unresolved.** **The release:** the release branch is picked by the actor's model type (which type takes 800 ms is not named; we keep the distance branch for every type); below about 0.513 m (`D` where `2 + 3 ln D` is not positive) behaviour is unresolved and no clamp is established, so our 1 m clamp stays provisional. **Stock controls:** a left-click on bare floor with a hostile selected throws nothing, Inventory Use Item opens no floor targeting, and the route is the grenade in the hostile's target action menu. Cotoroid's Quick throw key and preview are a deliberate convenience and a **known difference**, unchanged. Scripted (cutscene) throw admission is unresolved; a scripted throw the core refuses stays open.
- **The unit (G3).** One unit is spent at release (`ItemUsed`, the activation hook); an invalid target before release leaves it unspent; no refund after release.
- **The blast.** The script's creatures: radius 4 m, no falloff, line of sight **not** required (the script passes FALSE in all 9 shape calls and the engine honours it), neutrals excluded, friends and the thrower included. **Doors and placeables take no damage** (the object-damage pass of 2026-10-30 is removed). Saves, DC 15, Uncanny Dodge and specialization are done by the script through `GetHasFeat`; the engine only answers the feat checks. The family table is the content's and was not recomputed. Not settled: other floor gestures and snapping, an unseen hostile, the end of a blocked approach, the push of the thermal detonator, scripted throws.
- **The preview.** `Query::PowerArea` runs the impact script on a copy of the world and answers with the largest sphere it searched (ADR-0047 section 5). k1-patched: 4 m on nine grenade rows, 5 m on the plot grenade.


## 16. Upgrades and the workbench (ADR-0030 amendment 5, protocol v30)

Implementation: `crates/cotoroid-core/src/items/upgrades.rs` (`UpgradeTable`, `InstalledUpgrade`, slots, install and remove, the screen, the queries), `items/properties.rs` (gated properties and limits), `items/table.rs` (`BaseItemTable::upgrades`), `items/store.rs` (`Item::upgrades`), `script/upgrade_routines.rs` (`ShowUpgradeScreen`), `module.rs` (reads `upgrade.2da` at load), `apps/cotoroid-cli/src/content_upgrades.rs` (`content upgrades`). Tests: `crates/cotoroid-core/tests/upgrades.rs`.

**Content (counts, k1-patched profile; the k1-vanilla profile reads 993 templates and was not compared further).**
- `upgrade.2da`: 25 rows, 10 upgrade types (0 to 9): type 0 has 16 rows, types 1 to 9 one row each. 26 upgrade-item templates read (base items 11 with 15 and 64 with 11), none carries a property.
- 58 item templates carry a property with an `UpgradeType` (of 994 read); 817 gated property entries; the ids are: ability 0, armour class 1, enhancement 5, 7, damage bonus 11, 12, 13, 17, immunity 24, keen 28, on-hit 32, skill 36, attack 38, limit alignment 43, massive criticals 49, Force point regeneration 54, blaster deflection 55, limit feat 57 (names by `ITEM_PROPERTY_*` constants where the registry has them). Gated properties per template: 2 (4 templates), 3 (9), 4 (8), 5 (6), 6 (2), 7 (3), 16 (1), 18 (6), 29 (16), 33 (3).
- `UpgradeType` is a row of `upgrade.2da`. The slot types by base item family, from the gated properties: lightsaber bases (8, 9, 10): type 0 (crystals); melee bases (1, 3, 5, 7): types 1 to 3; ranged bases (12, 13, 18, 19, 20, 21, 23, 24, 77): types 4 to 7; armour bases (38 to 43): types 8 and 9. So four families, ten slot types.

**Slots.** One slot for each distinct upgrade type among the rows an item's properties wait for, ascending; the index is the position. No slot column exists in `baseitems.2da` or the UTI. **A lightsaber (bases 8, 9, 10) has two slots of each such type** (ADR-0030 amendment 12): its two power-crystal slots. The colour crystal is not a row of `upgrade.2da`; with `upcrystals.2da` in the content a lightsaber shows **Power, Colour, Power** (ADR-0030 amendment 14): the colour slot holds the crystal of the saber's current template, is swapped (never emptied: `CannotEmpty`) and the swap sets the saber's template and model variation from the crystal's row (`shortmdlvar`, `longmdlvar`, `doublemdlvar` by hilt) keeping its item and installed upgrades; the old crystal returns to the pack. Slots of one type fill in row order (an install into either empty slot of a type lands in row order), a slot holds the k-th installed upgrade of its type, and a host holds one row at most once (`AlreadyInstalled`; the fit list leaves out a row already held). An item never shows fewer slots of a type than the upgrades of that type it holds.

**Install and remove.** See ADR-0030 amendment 5. Of a stack, one unit is changed and the others become an item of their own (amendment 33). Refusals in order: the actor and the screen, then `NoSuchItem` (host), `NotPossessed` (host), `NoSlots`, `NoSuchSlot`, then for an install `NoSuchItem` (upgrade), `NotPossessed` (upgrade: a party pack, not worn, not the host), `NotAnUpgrade`, `WrongType`, `SlotFilled`, `AlreadyInstalled`; for a remove `SlotEmpty`.

**Original saves (2026-11-07).** The unsigned item field `Upgrades` is read: bit `n` installs the upgrade of row `n` (`installed_from_mask`, `name_installed`), for the items of original saves (`saved.rs`) and inline items of module loads (`load.rs`); a negative value gives none. The placeholder takes its template from `upgrade.2da` row `n` and its base item from the loaded templates when known, else -1. Tests: `an_original_save_item_restores_its_upgrades_mask`, `an_original_save_item_without_a_mask_or_with_a_bad_one_has_no_upgrades`, `a_restored_upgrade_comes_out_as_its_template`.

**Properties.** A property with `UpgradeType` N acts while the item holds the upgrade of row N. Families already built in section 14 apply as there; the rest are counted as before. Counters in `ItemStats::unmodelled`: `property:needs_upgrade`, `property:upgrade_active`, `upgrade:requested`, `upgrade:opened`, `upgrade:closed`, `upgrade:installed`, `upgrade:removed`, `upgrade:request_busy`, `upgrade:<command>:accepted` and `upgrade:<command>:rejected:<reason>`.

**KotOR II (ADR-0030 amendment 25).** An installed upgrade gives the item the properties of its own template; a property that waits for a row never acts (`World::live_props`, `GameTraits::upgrades_carry_properties`). Original saves link each such property to its slot (`PropUpgrade` = slot + 1, `UpgradeSlot0` to `UpgradeSlot5`); they are read as installed upgrades.

**The screen and the queries.** `ShowUpgradeScreen` opens `PlayContext::UpgradeScreen`. `Query::UpgradeScreen` answers the hosts (worn items by member, then the packs); `Query::UpgradeItem { item }` answers one item's slots whether or not the screen is open. A frontend draws the host list from `UpgradeScreenView::hosts`, the slots from `UpgradeItemView::slots` (each: `slot`, `upgrade_type`, `installed`, `fits`), the before-and-after from the item's figures now and with the chosen upgrade installed or removed (`item_stats`, `upgrade_preview_stats`; a gated property the upgrade switches on shows as a new property line) and sends `InstallUpgrade { slot, upgrade: fits[i].item.item }` and `RemoveUpgrade { slot }`. Which member's skill applies: none (no check).

**Property names (ADR-0030 amendment 6).** `UpgradeGateView::text` is the gated property as one line: the name from `itempropdef.2da` (`name`), `: ` and the subtype row's `name` from the table `subtyperesref` names, `, ` and the value label (the `name` column of the row `CostValue` in the cost table `iprp_costtable.2da` lists at `CostTable`), all talk-table references resolved at query time (`items/propnames.rs`). Parts the tables or the talk table do not give are left out; no property name means `None`. Query answers only, not hashed; the references are kept in `BaseItemTable::names` (skipped while empty).

**The Godot screen does not list `gates`** (decision, 2026-12-11). A list of every property that waits for an upgrade named upgrades the player may not have found yet, and the figures preview already shows what the chosen upgrade does. The query still answers `gates` (a protocol field; dropping it needs an ADR), and the core uses gated properties as before.

## 17. Immunity, resistance, Force resistance, deflection, true seeing and on-hit

Implementation: `items/properties.rs` (the worn families, `immunity_constants`), `items/weapon_props.rs` (the properties read at the hit), `combat/resolve.rs` (`ExtraDamage`, critical immunity),  `items/meaning.rs` (`PropMeanings`: the labels and numbers of `iprp_immunity.2da`, `iprp_onhit.2da`, `iprp_onhitdur.2da`, `iprp_paramtable.2da` and `poison.2da`, read at module load, kept in `BaseItemTable::meanings`, skipped while empty), `items/on_hit.rs` (the on-hit rule), `combat/mod.rs` (`land_hit` calls it). Tests: `crates/cotoroid-core/tests/item_properties.rs` (the immunity, resistance and on-hit tests), unit tests in `items/meaning.rs`. No behaviour description, public format document or reference engine says what these properties do; the evidence is the content (the 2DAs named above) and `nwscript.nss`. Sources: none ported.

**Worn properties** (permanent effects, as section 14; the same slot, upgrade and grant rules):

| Family (K1 id; templates in the k1-patched profile, of which need an upgrade) | Effect | Where the meaning comes from |
|---|---|---|
| Immunity (24; 64, 8) | one `EffectImmunity` per `IMMUNITY_TYPE_*` the row stands for | the subtype is a row of `iprp_immunity.2da`; its label is paired with the constants in `immunity_constants`; cost table 0 has no value, the immunity is total |
| Damage immunity (14; 8, 0) | `EffectDamageImmunityIncrease` | the subtype is a row of `iprp_damagetype.2da` (the bit `1 << row`, as section 14); the cost value is the `value` of `iprp_immuncost.2da`, per cent |
| Damage resistance (17; 74, 6) | `EffectDamageResistance`, no limit | the same damage type; the cost value is the `amount` of `iprp_resistcost.2da`, points off each hit |
| Improved Force resistance (25; 9, 0) | `EffectForceResistanceIncrease` | the cost value is the `value` of `iprp_srcost.2da` |
| Blaster bolt deflection increase (55; 39, 38) | `EffectBlasterDeflectionIncrease` | the cost value is the `value` of `iprp_bonuscost.2da`, added to the deflection roll (ADR-0022 amendment 23); a decrease adds too in KotOR I and subtracts in KotOR II (amendment 40) |
| True seeing (47; 1, 0) | `EffectTrueSeeing` | none needed |

A row or value the tables do not give is counted (`property:no_meaning` for an immunity row with no label or no pairing, `property:no_value` for a cost row with no value) and gives nothing. Immunity effects work through what already reads them: `blocked_by_immunity` stops the effects whose kind maps to the constant (poison, paralysis, fear, death, ability decrease, knockdown), and `GetIsImmune` answers for scripts. Mind spells, critical hits, sneak attack, disease and negative level have no reader in the core.

**On-hit** (property 32; 107 templates, 32 need an upgrade): not an effect while worn. When a hit of the wielder lands (`land_hit`), the main-hand weapon's (else the natural weapon's) live on-hit properties are tried on the target. For each: the subtype's label (`iprp_onhit.2da`) picks the effect (sleep, stun, paralyze, confusion, fear, slow, ability drain, instant death, item poison); the cost value is the DC (`iprp_onhitcost.2da` or `iprp_onhitdc.2da`); the parameter is read through the table `iprp_paramtable.2da` names for the row's `param1resref`: a row of `iprp_onhitdur.2da` gives the chance and the rounds, a row of `poison.2da` the poison type and its seconds.

**Since 2026-11-07 (ADR-0025 amendment 11).** The attempt is made **after the damage whatever its size and whether or not the target died** (`land_hit` and the ranged hit no longer skip a killed target; an effect on a dead target is refused and counted `on_hit_refused`). The timed rows (sleep, stun, paralyze, confusion, fear, slow) need a chance above 0 and a duration above 0 rounds (else `property:on_hit_no_duration`, nothing drawn). With a chance under 100 one d100 is drawn first; a failed chance means no save and no effect. The save is `saving_throw_plain`: d20 plus the bonus at least the DC, a natural 1 or 20 deciding nothing; Will for sleep, stun, confusion, fear and slow, **Fortitude for paralyze**. One duration round is 6 s (360 ticks). Item poison and instant death make **no dispatcher save**. Ability drain has no chance: a Reflex save at the DC, and a failed save applies a decrease of 1 to the ability the parameter names for 30 s (1,800 ticks). The two slay rows are counted as `property:ON_HIT_<label>` and not applied. All dice come from the combat stream; the effect is applied for its duration with the wielder as creator (for poison). Counters: `property:on_hit_applied`, `_resisted`, `_chance_failed`, `_refused`, `_no_duration`. A weapon with no live on-hit draws nothing.

The source of an on-hit is the weapon of the hand that struck: the left-hand item for an off-hand attack (the double weapon itself when the left hand is empty), the main-hand weapon or the natural weapon for every other attack. The pending hit of a round (`PendingHit`) carries an optional `off_hand` flag for it.

**Regeneration** (35: 17 templates; 54: 7, 6 need an upgrade): worn effects, as above. The `value` of `iprp_meleecost.2da` is the amount requested by an effect whose age exceeds 6,000 ms and then every **361 ticks** (2026-11-07; it was every combat round, 180 ticks): `EffectRegenerate` for hit points, `EffectKind::RegenerateForcePoints` for Force points (it answers as `EFFECT_TYPE_REGENERATE`; no script constructor builds it). Any worn slot, in and out of combat, one effect per item so several items each restore their own (stacking is unresolved). A saved regenerate effect keeps its saved interval until the item is equipped again. The party's base Force recovery is separate (`specs/powers.md` section 11).

**Properties read at the hit** (`items/weapon_props.rs`): the properties that depend on the target or on the roll are not effects. `World::attack_inputs` (which `start_round` rolls from and `Query::AttackPreview` reads) reads the weapon of each attack's hand and gives the combat resolver what it has paths for: attack modifiers, damage modifiers, dice (`ExtraDamage`), the threat range. All are data-driven; a property that needs an upgrade acts while it is installed.

| Property (templates) | Reads | Gives |
|---|---|---|
| Damage bonus against a racial group (13: 88), against an alignment group (12: 21) | subtype: a `racialtypes.2da` row (the target's race) or an `iprp_aligngrp.2da` row (all, neutral, light, dark; thresholds as in section 14); cost: a row of `iprp_damagecost.2da` | flat damage (rows 1 to 5) or dice (`numdice`, `die`: rows 6 to 10), against a target in the group |
| Enhancement against a racial group (7: 14), against an alignment group (6: 5); attack bonus against a group (40: 0, 39: 1) | the same subtype; cost: `iprp_meleecost.2da` `value` | the attack bonus, and for 1 to 5 the damage bonus of `ENHANCEMENT_BONUS`; the attack bonus properties give attack only |
| Damage bonus (11) | subtype: the damage type bit; cost: a row of `iprp_damagecost.2da` | **since 2026-11-07:** rows 1 to 5 add their flat value once, never multiplied, on a hit or a confirmed critical; rows 6 to 10 (1d4, 1d6, 1d8, 1d10, 2d6) roll once on a hit and once per weapon multiplier on a confirmed critical. The bonus keeps its own type (see below). It is no longer a worn effect |
| Enhancement bonus (5) | cost: `iprp_meleecost.2da` `value` | attack as a worn effect; for values 1 to 5, N damage once at the hit, in the weapon's type, never multiplied |
| Massive criticals (49: 36) | cost: a row of `iprp_damagecost.2da` | rows 1 to 5 add 1 to 5, rows 6 to 10 the dice above; once, outside the multiplier, on a confirmed critical only, in the weapon's type |
| Keen (28: 47) | none | the threat width is the base width times (mode factor + 1): the factor is 1, 2, 3 or 4 for no mode, basic, improved or master Critical Strike or Sniper Shot; capped at the whole die |
| No damage (31: 5) | none | the weapon's base dice count is 0 for the attack (no base dice drawn); modifiers, enhancement and bonuses still apply; not player-only; the minimum of 1 on the multiplied part still holds |
| Monster damage (51: 33) | cost: a row of `iprp_monstcost.2da` (`numdice`, `die`) | the damage dice of a natural weapon whose base item has none (the creature-weapon rows), in `WeaponProfile` |

The dice are drawn from the combat stream after the weapon's own dice, one draw per die. The dice of the racial and alignment group bonuses enter the damage as one modifier of source `Effect` (so the multiplier of a critical applies to them as to flat bonuses); the critical-only dice are drawn only for a confirmed critical and added after the multiplier, listed as a last modifier (`DamageRoll::total` is then the multiplied sum plus that modifier). A weapon without these properties draws nothing more, and every round of the chain that meets none keeps its rolls. The preview's damage and critical ranges include the dice and the flat bonuses.

**Since 2026-11-07 (ADR-0022 amendment 16).** The plain damage bonus, the enhancement damage and the massive criticals are `BonusDamage` read at the hit (`items/weapon_props.rs`), not effects. Their dice draw **after** the racial, alignment and Dark Guardian dice, and the damage-bonus dice draw again once per multiplier on a confirmed critical. A bonus of the weapon's own type merges into the weapon part; another type is a part of its own and meets the target's immunity and resistance of that type (`CombatState.typed_hits` keeps the typed parts of a ranged hit in flight; skipped while empty). The racial and alignment groups (and their enhancement and attack variants) still join the weapon's damage and take its type and are multiplied. Mitigation works per part: net immunity (removes the greater of 1 and `floor(part * p / 100)`), the force shield, the single greatest matching resistance (not the sum; a finite limit caps it), the Toughness and Wookiee Endurance 2-point steps, clamp at 0, then damage reduction (ADR-0026 amendment 12; the reduction is replaced by the rule below). Item immunity cost values 1 to 7 give 5, 10, 25, 50, 75, 90, 100 per cent and resistance values 1 to 6 give 5 to 30 points as fallbacks only when the cost table gives no value. A critical-immune target still draws the confirmation and a confirmed critical is an ordinary hit. Tests: `crates/cotoroid-core/tests/item_properties.rs`. Open: the type of massive-critical damage; a no-damage weapon with no modifier still deals 1.

**Since 2026-11-07 (ADR-0022 amendment 18, ADR-0026 amendment 13).** On the striking weapon the racial and alignment group bonuses are keyed by (group, subtype). Enhancement-against-group and attack-against-group share one attack key: the greatest attack value counts. Damage-against-group and the damage part (values 1 to 5) of enhancement-against-group share one damage key: one contribution, the one with the greater average (a flat value by its value, dice by count times (sides + 1) / 2; a tie keeps the first). Different keys add; the group damage still joins the weapon's damage and type and is multiplied. Mitigation of a damage part folds the stored immunity of its type in the order applied, clamped to −100..100 after each step; a part whose type mask has several bits takes the lowest value. Damage reduction applies only the greatest matching reduction, and only when the hit's power is below the reduction's own power. A weapon's power is its greatest live enhancement of 1 to 5 (`DAMAGE_POWER_PLUS_ONE`..`PLUS_FIVE`, upgrade-gated), else `DAMAGE_POWER_NORMAL`; a script's `EffectDamage` passes its own power. A reduction of power 0 never applies. The resistance stage takes the single greatest matching resistance, unlimited or finite (a finite limit caps the amount subtracted), then 2 points each for Improved/Master Toughness and Wookiee Endurance. Tests: `crates/cotoroid-core/tests/item_properties.rs`.

**Immunities read**: an immunity to critical hits (`IMMUNITY_TYPE_CRITICAL_HIT`) makes a confirmed critical an ordinary hit (`AttackEffects::critical_immune`; the confirmation is still drawn). `World::saving_throw` returns `Immune` without a roll for a mind-affecting save (type 10) of a creature immune to mind spells and for a disease save (type 5) of one immune to disease (no item template gives that immunity). Sneak attack and negative level have no reader: the core has no sneak-attack rule and no negative-level effect.

**Left**: light (29; presentation), an extra melee damage type (22), damage reduction and vulnerability and the armour-versus-group families (no template); the damage type of the racial and alignment group bonuses is not separate from the weapon's.

**Contracts.** No protocol change and no change to the determinism hash scheme. The item table in a checkpoint gains one optional object (`meanings`), written only when content was loaded with the tables; a checkpoint written before reads as having none (the properties that need it count `property:no_meaning`). (Part two.) `PendingHit` gains the optional `off_hand` flag (left out while false; ADR-0025 amendment 8) and `EffectKind` the variant `RegenerateForcePoints`; the cost tables the new properties read (`iprp_damagecost`, `iprp_monstcost`, `iprp_meleecost`) are the ones the checkpoint already carries (`PropCosts`).


**Disguise (property 59).** The property's subtype table is `appearance`, so the subtype is the `appearance.2da` row the wearer shows (the cost table and value are 0 and unused). The property applies `EffectDisguise` while the item is worn, in any slot, and the effect leaves with the item like any other grant. The newest disguise on a creature wins (`World::disguise_of`); `World::effective_appearance` is the disguise over the sheet's appearance. The disguise replaces the whole body and the worn armour with it: `World::body_appearance` gives the row's own model (`modela` of a split `B` body with the row's default texture, otherwise `race`, else `modela`, and no texture), and `World::disguise_hides_head` is true for a full-model row, whose model brings its own head. In the profile 5 templates carry it (all with full-model rows). The wearer's sheet, portrait, voice and size are unchanged. Left: the head of a split-body disguise (the wearer's head stays), the size and walk speed of the disguise row.

## 18. Crafting (KotOR II): item creation, the lab station, breakdown (ADR-0065 and amendment 1, protocol v45)

Implementation: `crates/cotoroid-core/src/items/crafting.rs` (`CraftTables`, `CraftingTable`, formulas, pools, the view, the commands), `items/upgrades.rs` (the screen request's station, flags, override table and character, `ScreenMode`; the category slot model, the level gate and the worn-item confirmation of section 16), `items/table.rs` (`BaseItemRow::cost_per_mille`, `row_by_item_type`), `stores/mod.rs` (`Commerce::components` and `chemicals`), `items/ops.rs` (a pool item reaching the party), `module.rs` (`craft_tables`), `script/craft_routines.rs`, `script/upgrade_routines.rs`, `cotoroid-resources` `GameTraits::craft` and `GameTraits::upgrade_categories`. Tests: `crates/cotoroid-core/tests/k2_craft.rs`, `tests/k2_upgrades.rs`, unit tests in `items/crafting.rs`. The behaviour is medium confidence, unverified in live play; swoop upgrades are another piece.

**Content (k2-patched, counts).** `itemcreate.2da` 209 rows (`label`, `skill`, `group`, `level`, `align`, `base_skill`, `dunno`, `overridetag` set on 2 rows); `itemcreatemira.2da` 214 rows; `chemicalcreate.2da` 73 rows (`label`, `skilllevel`, `group`, `base_skill`). `baseitems.2da` rows `Chemicals` (itemtype 50) and `Components` (itemtype 51).

**Pools.** Components and chemicals are numeric party pools (`Commerce`, 0 to 999,999,999), not pack items. A Components or Chemicals item (base item whose `itemtype` is the trait's value) that reaches a party member by `CreateItemOnObject` or a transfer becomes pool units and is destroyed, as credits are; `CoreEvent::CraftPiecesChanged` tells it (the Godot HUD shows a gain notice). Saved pools are additive fields (left out at 0).

**Piece value.** 0 for a plot item, else `max(1, round(value * itemmultiplier))`; `value` is the stores' unit value (`Cost + AddCost` times `ChangeItemCost`, `stores/pricing.rs`), `itemmultiplier` the `baseitems.2da` column as per mille (1.0 when absent).

**Formulas.** Workbench creation costs `max(1, piece_value / 20)` components; breakdown gives `max(1, trunc(base * min(1, best_party_repair / 20)))` with `base` the same cost formula. Lab creation `max(1, piece_value / 2)`, breakdown with the best party Treat Injury. A breakdown destroys one unit of the stack. Confirmation: a creation costing more than `HitDice * 50`, or a breakdown giving more than `min(250, HitDice * 50)`, asks first; the view carries the thresholds and `needs_confirm` per row and the screen asks only then.

**Recipes.** The workbench reads `itemcreate.2da` or the override table `sOverride2DA` names (every 2DA whose name starts with the default table's is listed at module load from the resource stack; a name the profile lacks lists nothing). A recipe's template is `overridetag`, else `label`. The lab reads `chemicalcreate.2da`, skipping group 5, with its own `skilllevel` and `base_skill`. A recipe is available when the best skill rank in the active party reaches it, and when the pool holds the cost.

**Breakdown refusals.** Plot items and items worth 0 pieces, items not in a party pack, and (workbench) items with an upgrade installed; the lab lists only items made from a template of its table.

**Screen request.** `oItem` is shown first; `oCharacter` is stored on the screen and names the crafter (hit dice of the thresholds), skills use the best party member; `nDisableItemCreation` refuses making and breaking; `nDisableUpgrade` refuses install and remove and the screen opens on Create (Back, which closes the screen, leaves it directly); a non-empty `sOverride2DA` replaces the workbench table. `ShowChemicalUpgradeScreen` opens the lab with upgrading off. The 3-argument stack mismatch of the original (a count above 2 pops both flags) is not reproduced: the compiler fills the defaults here.

**Upgrades (section 16).** KotOR II items have the slots of their `itemtype` category when the template's `UpgradeLevel` is above 0 (`GameTraits::upgrade_categories`: lightsabers 39 to 41 have types 0, colour, 0, 1, 2, 3; blasters 3 to 5 types 4, 5, 6; melee 0 to 2 types 7, 8, 9; armour 31 to 38 types 10, 11). `InstallUpgrade` refuses an upgrade whose `UpgradeLevel` is above the host's (`LevelTooHigh`); an install that adds a feat, class, race or alignment limit the wearer fails to a worn host refuses `WouldUnequip` and the player confirms with `InstallUpgradeUnequipping`, which takes the host off. KotOR I (no categories) keeps reading slots from the item's gated properties, with no level gate and no confirmation.

**Commands and queries.** `Query::CraftScreen` (the station's recipes with `cost`, `skill_met`, `affordable`, `template_known`, `needs_confirm`; `upgrade_type`, the slots an upgrade fits (ADR-0065 amendment 2); the pool; the thresholds; the breakable pack items with what each gives and `needs_confirm`). `CraftItem { recipe }` makes one unit into the pack and spends the cost; `BreakDownItem { item }` destroys one unit and adds its pieces. Refusals: `CraftRefusal`. Events: `ItemCrafted`, `ItemBrokenDown`, `CraftPiecesChanged` (and `ItemsChanged`). Counters in `ItemStats::unmodelled`: `craft:created`, `craft:broken_down`, `craft:absorbed`, `craft:<create|breakdown>:accepted` and `craft:<create|breakdown>:rejected:<reason>`, `upgrade:unequipped_by_install`.

**Register.**

| Id | Rule |
|---|---|
| 1 | The recipe tables are read at module load (`itemcreate.2da`, `chemicalcreate.2da`, override tables); an absent workbench table = no recipes. Recipes are content: not saved, not in the item-table digest; their templates are read at load. |
| 2 | Available when the best active-party skill rank reaches the row's `skill` / `skilllevel`. |
| 3 | Replaced: the lab is `chemicalcreate.2da`, not the Treat Injury rows of `itemcreate.2da`. |
| 4 | Replaced: skills use the best party member; `oCharacter` is stored and names the crafter (thresholds). |
| 5 | Replaced: components and chemicals are party pools; the base items are found by `itemtype` (`GameTraits::craft`; KotOR I: none, no crafting). |
| 6 | Replaced by the piece value and cost formulas above. |
| 7 | Replaced by the breakdown yield above (best Repair or Treat Injury). |
| 8 | `overridetag` resolves the template; `level`, `align` and `dunno` are not read (their values are 0 in the content). |
| 9 | Replaced: the lab lists items of its own table; the workbench any breakable item. |
| 10 | Not broken down: plot items, worth-0 items, items outside a party pack, workbench items with an upgrade installed. One unit of a stack. |
| 11 | Replaced: pieces gained and spent are pool changes. |
| 12 | `nDisableItemCreation`, `nDisableUpgrade`, `sOverride2DA` (read), `oCharacter` (stored). |
| 13 | A save made before v44 lists no recipe templates: its recipes refuse `TemplateUnavailable` until the next module load; a save made before v45 keeps its Components and Chemicals as pack items (not pooled) and its recipes, costs and slots read by the new rules from then on (no restore-time repair). |
| 14 | Per-creature counters of non-party creatures, and a container's `Credits` stack size answer of the getters: not built; a non-party creature answers 0. `GetItemComponent` aliases `GetGold` as the behaviour description says (the party's credits for a party creature). |
| 15 | Which creature's `HitDice` sets the confirmation thresholds is not stated: the screen's `oCharacter` when it is a party member, else the leader. |
| 16 | `itemmultiplier` is the cost multiplier column of `baseitems.2da`; the behaviour description does not name the column. The unit value includes `ChangeItemCost`. |
| 17 | Slot counts of the four categories depend on `UpgradeLevel > 0` of the host's template; a host with no known template keeps its slots and passes the level gate. |

**KotOR I.** No `itemcreate.2da` and no `GameTraits::craft`: `Query::CraftScreen` answers `None`, the commands refuse `NoCrafting`, a Components item stays an item, the five routines are absent from its `nwscript.nss`, and upgrading reads slots from gated properties as before; the screen's event and view serialise as before.


**Frontend.** The Godot upgrade screen (`scripts/upgrade_panel.gd`) shows the crafting side as tabs: Upgrade, Create and Break down. The core's station and flags choose them (`upgrade_disabled` and the lab station hide Upgrade and open on Create; `creation_disabled` and KotOR I leave Upgrade alone). Create lists `Query::CraftScreen`'s recipes by `group` then name (no group names exist in the content), each row with its `cost`, skill and `rank`, greyed with the reasons when `skill_met`, `affordable` or `template_known` is false; Break down lists `breakdown` with `gives` and confirms before it sends `BreakDownItem`. Refusals show as one line from `CraftRefusal`; the lists are read again after `ItemsChanged`.
