<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0045: Putting an item into a container

- **Title:** `CoreCommand::PutItem`, two new take refusals, and the CLI word, Godot panel and stepper call that send it
- **Status:** Accepted (2026-11-01). Amended the same day: `PutItem` moves one item, not the stack. The plot and worn refusals are provisional.
- **Date:** 2026-11-01
- **Protocol:** `PROTOCOL_VERSION` 32 → **33**. By ADR-0031 decision 5 every checkpoint, Cotoroid save and playtest recording made under 32 is refused (`protocol:32`) and must be made again. The world's saved fields, the content fingerprint (v19) and the container are unchanged.
- **Amends:** ADR-0025 amendment 1 (the item commands: a fifth one). Uses ADR-0037 decision 5 (the pack is the party's).
- **Spec:** `specs/items.md` section 9.

## Context

The core could move items out of a container (`TakeItem`, `TakeAll`) but not into one. Some content reacts only to an item being put in: a placeable's `OnInvDisturbed` reads `GetInventoryDisturbType` as "added" and looks for an item by tag. The canonical chain met one: a pile whose disturbed script starts the scene that gets past a creature blocking the way. The pile's `OnOpen` script walks the player's inventory and sets the plot flag on every item other than the grenades and one quest item, then clears it again a moment later. That only does something if the container screen lets the player put items in and refuses plot items, so this is taken as the original's behaviour. The item hooks already fire for any transfer into a container (`items/hooks.rs`), so only the command was missing.

## Decision

1. **`CoreCommand::PutItem { actor, container, item }`** (v33). Immediate, like `TakeItem`: no queued action, result `Accepted { action: None }`, admissible while paused, class `Interaction`. One unit moves to the end of the container's inventory (merging into a partial stack of the same template), reported as `CoreEvent::ItemMoved` from the pack to the container.
2. **Checks, in order:** the actor (ADR-0014 decision 3, the leader), then the container checks shared with `TakeItem` (`NotAContainer`, `NotOpen`, `Locked`, `OutOfRange`), then the item:
   - `NoSuchItem`: no such item;
   - **`NotInPack`** (new `TakeRefusal`): not in the unworn pack of the actor or of another party member (worn items are not put);
   - **`PlotItem`** (new `TakeRefusal`): a plot item stays with the party.

   The refusal travels as `RejectReason::CannotTake`, as the take refusals do.
3. **Hooks.** The transfer is done by the actor, so the container's `OnInvDisturbed` reads it as `GetLastDisturbed`, `GetInventoryDisturbType` is added, and `GetInventoryDisturbItem` is the item. The party loses the item, so the module's `OnUnAcquireItem` runs. Both through the existing `item_holder_changed`.
4. **Units.** One unit goes in. A stack keeps the rest: the unit is split off as a new item (a new `ItemId`, counted as created), which is the one `ItemMoved` reports and the container's hook sees. A single item moves itself.
5. **Counters.** `put_item:accepted` / `put_item:rejected` beside the other item commands; refusal names `not_in_pack` and `plot_item`.
6. **Frontends and tools.**
   - CLI `module run --put TICK:CONTAINER:ITEM[@ACTOR]` (ITEM `#N` or a tag, searched in the actor's pack, then the player's). The `--item-trace` lines report it as `put_item`.
   - Godot: `Stepper::put_item`, `CotoroidWorld.put_item(item)`, and a "Put in" list under the container panel's rows, listing the party pack's items that are not plot items. The core still decides.
   - The playtest bot does not put items (no route of it needs one).

## Tests

- `crates/cotoroid-core/tests/item_commands.rs`: `putting_an_item_moves_it_into_the_container_and_fires_disturbed_added`, `put_refusals_closed_not_in_the_pack_plot_and_unknown`, `putting_a_stack_moves_one_unit_and_leaves_the_rest`.
- `crates/cotoroid-protocol/src/lib.rs`: the v9 item-command round trip includes `PutItem` and the two new refusals.
- `crates/cotoroid-godot/tests/item_adapters.rs`: `opening_a_container_shows_its_contents_and_take_and_put_move_them`.
- `apps/cotoroid-cli/src/module_inventory.rs`: `words_that_do_not_parse_are_errors` (the `--put` word).

## Amendment 1: Closing a container (2026-12-11, protocol v47)

**Status:** Accepted (2026-12-11: in play, a trap object in a tomb never went off).

**Context.** The core opened containers and never closed them: a container stayed open once used, so its `OnClosed` never ran and its `OnOpen` ran only the first time. K1CP moves one trap container's script from `OnInvDisturbed` to `OnClosed`, where it reads `GetInventoryDisturbItem` and `GetInventoryDisturbType`. That container's `OnOpen` filters the Give screen to grenades and mines, so the explosion happens when the screen closes. KotOR.js closes a placeable on every way out of its container menu (cancel, take, hide). Content census: KotOR I has 6 `OnClosed` scripts on 19 container templates (the trap container, a scene-triggering holocron, a diary, backpacks and bins); KotOR II has 18 on 70, including hint barks, journal entries and conversations. The `OnOpen` scripts of containers that could now run again check a local boolean first or act only on the state they find.

**Decision.**

1. **`CoreCommand::CloseContainer { actor, container }`** (v47). Immediate, `Accepted { action: None }`, admissible while paused, class `Interaction`. The actor checks of ADR-0014. A missing entity is `UnknownTarget`. A door, or a placeable without an inventory, is `CannotTake(NotAContainer)`. No range check: the player left the screen wherever they are. A closed container, or a body, is accepted and changes nothing.
2. **Effect.** An open placeable container closes (`OpenStateChanged { open: false }`, `GetLastClosedBy` = the actor) and its `OnClosed` runs. Opening it again runs `OnOpen` (and `OnUsed`) again, as opening a closed container always did.
3. **The last disturbance.** A container remembers the last item put in or taken out (`Interactable::last_disturbed`, saved, omitted when there is none). Its `OnClosed` reads it with `GetInventoryDisturbItem`, `GetInventoryDisturbType` and `GetLastDisturbed`. With no disturbance the item is invalid and the type reads as added. It is not cleared on opening or closing (provisional).
4. **Frontends and tools.**
   - Godot: `Stepper::close_container` hides the panel and queues `CloseContainer` for the leader. The Close button, Esc, and the take-all key send it. So does opening another container while one is shown, for the one that was shown.
   - CLI: `module run --close-container TICK:CONTAINER[@ACTOR]`.
   - The playtest bot does not close containers (unchanged routes).
5. **Saves.** Protocol 46 → 47, `migrate::unchanged`. A container that a save holds open stays open until the player leaves it again. Fixture `protocol-47.cotsav`.

**Tests.** `item_commands::closing_a_container_runs_on_closed_with_its_last_disturbance`, `item_commands::a_container_never_disturbed_closes_with_no_item_for_its_script`, `item_commands::close_container_refuses_what_is_not_a_container_and_is_admissible_paused`, `item_commands::the_last_disturbance_survives_a_save`, `item_adapters::opening_a_container_shows_its_contents_and_take_and_put_move_them` (the close), `module_inventory::words_that_do_not_parse_are_errors` (`--close-container`).
