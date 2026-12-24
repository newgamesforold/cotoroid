<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0058: One party pack

- **Title:** Every item that reaches a party member goes into one pack, held by the module's player character; stacks merge across the party.
- **Status:** Accepted (2026-11-20: the party shares one inventory).
- **Date:** 2026-11-20
- **Protocol:** Unchanged (v40). No command, event, query or snapshot field is added or removed. `Query::Inventory` of a member still answers that member's own list, which is now empty.
- **Save schema:** Unchanged. Items keep `ItemLocation::Inventory(owner)`; only the owner they are given changes. No ADR-0055 migration step.
- **Amends:** ADR-0025 decision 3 and amendment 1 (where an item a member gains goes); ADR-0027 decision 4 and amendment 10 (a member's pack is the party's); ADR-0037 decision 5 (the seller's pack).
- **Sources:** this ADR's tests.

## Context

K1's party has one inventory. Cotoroid's item store gives every holder its own list: each creature, container, store and body bag. The player's pack was built first, when the party was the player alone (ADR-0025 amendment 1). Companions came later and kept their own lists. An item went to whoever took, bought or was given it, usually the leader of the moment, so the party's items were spread over its members.

Each consumer was then patched to read every member's list: equipping, `GetItemPossessedBy`, upgrades, item talents, skill items, keys, the quick bar, pazaak cards, the inventory screen and the playtest bot. One thing could not be patched that way. A stack merges only with stacks in the same list, so two members could each hold a stack of the same item. A script that counts with `GetItemPossessedBy` and then `GetNumStackedItems` reads only the first stack. Content does this, for example to count computer spikes at a terminal. Nothing in the design asked for separate packs.

## Decision

1. **The pack holder.** `World::pack_holder(e)` is the module's player character (the module view's player, not a switched-in one, ADR-0027 amendment 15) for a creature in the party, and `e` itself for anyone else and for the player. `World::pack_of(e)` is the holder's list.
2. **Every arrival goes to the holder.** `add_to_inventory` (take, transfer, give, buy, unequip, upgrade removal) and `create_item_on` (`CreateItemOnObject`, `GiveItem`) resolve the holder first, so stacks fill across the party. The `ItemMoved` event names the holder.
3. **Joining pools.** `World::pool_party_packs` moves what any member other than the holder has in its own list into the holder's, merging stacks. It runs when a creature joins (`party_add_member`, saved members too), after members arrive from another module (`admit_members`), after a same-module gather, and when a switch gives the party back. Each move is an `ItemMoved`; no acquire or unacquire hook runs, since the item stays in the party. Old runs and Cotoroid saves with split packs restore as saved (their hashes are unchanged) and pool at their next arrival or join.
4. **Readers.** Equip, unequip, give and take checks, the most-damaging-weapon choice, a store's offers for the leader's pack and the sale check accept the holder's pack for any member. Readers that walk the party's packs walk `party_pack_holders()` (the holder first, then members), so they still find the pack while a switch keeps the player character out of the roster. A pack item's use preview names the leader; a worn item's names its wearer.
5. **Not changed.** `GetFirstItemInInventory` / `GetNextItemInInventory` on a companion walk that companion's own list, now empty. The original's answer for a companion is not known; walking the party pack would let a script that strips a companion empty the party's pack. Open. `Query::Inventory` per member is unchanged because the CLI, the bot and Godot already union the members' lists; routing it would list every item once per member.

## Consequences

- One stack per template across the party; `GetNumStackedItems` sees the party's count.
- Snapshot hashes change from the first time a member gains or joins with an item. The bot was not re-run.
- The cross-member patches still work and could now be simplified; that is left for later.

## Tests

`crates/cotoroid-core/tests/party_pack.rs`: `a_joining_creatures_pack_joins_the_party_pack_adr58`, `units_given_to_any_member_make_one_stack_adr58`, `a_member_equips_from_the_party_pack_and_unequips_into_it_adr58`, `a_creature_outside_the_party_keeps_its_own_pack_adr58`. Updated to the rule: `party::a_members_items_keep_their_handles_through_a_change_and_a_return`, `party_bench::a_members_pack_stays_with_the_party_when_they_leave`, `party_bench::a_scene_that_removes_and_destroys_a_member_loses_nothing`.
