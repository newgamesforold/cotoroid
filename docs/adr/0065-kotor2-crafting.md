<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0065: KotOR II crafting: item creation, the lab station and item breakdown

- **Title:** The KotOR II workbench makes items from `itemcreate.2da` recipes and breaks items down into components; the lab station does the same with chemicals. Both are the existing upgrade screen with a station and two disable flags.
- **Status:** Accepted for the build, **provisional** (2026-12-11). No behaviour description of KotOR II crafting was available at the time; every guess is provisional and listed in `specs/items.md` section 18.
- **Date:** 2026-12-11
- **Protocol:** v44 (from v43). New commands, query, events, refusals and view fields (below). Migration step 43 is `migrate::unchanged`; fixture `protocol-44.cotsav`.
- **Amends:** ADR-0030 amendment 5 (the workbench screen: a station and two flags; `UpgradeRefusal::UpgradesDisabled`), ADR-0055 (step table: row 43), ADR-0064 (a new trait, `craft_piece_labels`).
- **Relates to:** AGENTS.md rules 7, 9; `specs/games.md` (traits, known open differences).

## Context

KotOR II's workbench has an item creation side next to the upgrades, and a separate lab station (`ShowChemicalUpgradeScreen`) makes medical items. Both can break items down. The core had the KotOR I workbench only: `ShowUpgradeScreen`'s four KotOR II arguments were accepted and ignored, and the five crafting routines (`GetItemComponent` 771, `GetItemComponentPieceValue` 772, `ShowChemicalUpgradeScreen` 773, `GetChemicals` 774, `GetChemicalPieceValue` 775) were unbound.

What the content shows (counts and structure only):

- `itemcreate.2da`: 209 rows; columns `label` (an item template; all 209 read in the k2-patched profile), `skill` (1 to 32), `group` (0 to 4), `level` and `align` (all 0), `base_skill` (rows of `skills.2da`: 0, 1, 2, 3, 5, 6, 7 occur; 13 rows are Treat Injury), `dunno` (0), `overridetag` (2 rows set). The templates' `Cost` runs from 40 to about 40,000 credits (median about 5,400).
- `baseitems.2da` has a row labelled `Components` and one labelled `Chemicals`: both stack to 15,000 and share the credits' `itemclass`. KotOR II's `nwscript.nss` declares no `BASE_ITEM_*` constant for either. One global template of each exists (plot, cost 0), and five more in module capsules, placed in 37 placeable and 8 creature inventories; no store sells them. So components and chemicals are inventory items, not a party counter.
- The four zero-argument routines have no call site in the content; `ShowChemicalUpgradeScreen` has 5, `ShowUpgradeScreen` 15.

## Decision

1. **Recipes.** `itemcreate.2da` is read at module load into `BaseItemTable::crafting` (`CraftingTable`, one optional `CraftRecipe` per row: template, rank, skill, group). A profile without the table has no recipes. The recipes are static content: `serde(skip)`, read again with the item table on restore, and **not part of the item-table digest**, so no earlier save's digest changes. The module load reads every recipe template into the world's templates (`ItemLoader::preload_recipe_templates`) so `CraftItem` can make it.
2. **Stations.** `CraftStation { Workbench, LabStation }`. `ShowUpgradeScreen` asks for the workbench; `ShowChemicalUpgradeScreen` for the lab station, always with upgrading off. A recipe belongs to the lab station when its `base_skill` is `SKILL_TREAT_INJURY` (row 7 when the registry does not declare it), else to the workbench. An item is broken down at the lab station when its template is a lab recipe's template, else at the workbench.
3. **Pieces.** The workbench spends and breakdown gives components, the lab station chemicals (`CraftPiece`). The base item rows are found by label through a new trait, `GameTraits::craft_piece_labels` (KotOR I: none; KotOR II: `Components`, `Chemicals`, provisional), so engine code names no content and KotOR I has no crafting. The party's count is the sum of the stack sizes of party-pack items of that base item. Spending takes from the pack's stacks in pack order and destroys an emptied stack. Gaining tops up the pack's stacks of that base item, then starts new stacks (up to `stacking`) made from the base item alone, with no template.
4. **Who crafts.** The leader, at their skill rank as `GetSkillRank` answers it (0 for a skill that needs training they lack). `oCharacter` is not read; the script comment says the original does not implement it either. A recipe is available when that rank is at least the row's `skill`.
5. **Cost and yield (one place, `items/crafting.rs`).** `PIECE_VALUE = 100` credits. A recipe costs `max(1, ceil(value / PIECE_VALUE))` pieces, where `value` is the template's unit value as stores compute it (`Cost + AddCost` times its `ChangeItemCost` factor, `World::template_unit_value`). One unit broken down gives `floor(value / PIECE_VALUE)` pieces, `value` being the item's unit value (`World::item_unit_value`); never more than its recipe would cost. `GetItemComponentPieceValue` and `GetChemicalPieceValue` answer `PIECE_VALUE`; `GetItemComponent` and `GetChemicals` the party's count.
6. **Not broken down.** Items not in a party pack (worn or someone else's), the pieces themselves, plot items, items with upgrades installed, items of the other station, and items that would give 0 pieces (value below `PIECE_VALUE`). A stack loses one unit.
7. **The flags.** `nDisableItemCreation` refuses `CraftItem` and `BreakDownItem` (`CreationDisabled`); `nDisableUpgrade` (and the lab station) refuses `InstallUpgrade` and `RemoveUpgrade` (`UpgradeRefusal::UpgradesDisabled`). The frontend shows the side that is on. `sOverride2DA` is not read; a non-empty one is counted (`upgrade:override_2da_ignored`).
8. **Making.** The item is made with `CreateItemOnObject`'s path (one unit into the leader's pack holder, merging into a stack, firing the acquire hook), then the cost is spent. Deterministic, no RNG.

## Saves

The saved upgrade-screen request (`World::upgrade_screen`, `UpgradeScreenState`) gains `station`, `creation_disabled` and `upgrade_disabled`, each `serde(default, skip_serializing_if)` at the workbench / false, so a save of protocol 43 decodes and re-encodes to its own bytes. Step 43 is `migrate::unchanged`. Recipes are content and not saved; no other saved field changes. Fixture `crates/cotoroid-core/tests/fixtures/saves/protocol-44.cotsav` (the powers world at 300), written by `COTOROID_WRITE_SAVE_FIXTURE=1` on `a_fixture_exists_for_this_protocol`.

## Protocol (v44)

- `CoreCommand::CraftItem { actor, recipe: u16 }`, `CoreCommand::BreakDownItem { actor, item }`: no class, admissible while paused, act at once; `NoUpgradeScreen` unless the screen is open, else `RejectReason::CannotCraft(CraftRefusal)`.
- `CraftRefusal`: `NoCrafting`, `CreationDisabled`, `NoSuchRecipe`, `WrongStation`, `SkillTooLow`, `NotEnoughPieces`, `TemplateUnavailable`, `NoSuchItem`, `NotPossessed`, `WrongItemStation`, `PlotItem`, `IsPiece`, `HasUpgrades`, `NothingToGain`.
- `UpgradeRefusal::UpgradesDisabled`.
- `Query::CraftScreen` → `QueryResult::CraftScreen(Option<CraftScreenView>)`: `None` unless a screen is open and the game crafts. The view: `station`, `piece`, `pieces` (the party's count), `piece_value`, `crafter`, `creation_disabled`, `recipes` (`CraftRecipeView`: `recipe`, `template`, `base_item`, `text`, `group`, `skill`, `rank`, `cost`, `skill_met`, `affordable`, `template_known`) and `breakdown` (`CraftBreakdownView`: `item`, `gives`).
- `CoreEvent::ItemCrafted { tick, actor, station, recipe, item, piece, spent }`, `CoreEvent::ItemBrokenDown { tick, actor, station, item, base_item, piece, gained }`; the pack changes also show in `ItemsChanged`.
- `CoreEvent::UpgradeScreenOpened` and `UpgradeScreenView` gain `station`, `creation_disabled`, `upgrade_disabled`, left out at the workbench / false (a KotOR I screen serialises as before).
- `CraftStation`, `CraftPiece` (types).

## Tests

`crates/cotoroid-core/tests/k2_craft.rs` (synthetic tables and templates), the unit tests of `items/crafting.rs`, `cotoroid-protocol`'s `the_crafting_commands_events_and_queries_round_trip`, `k2_shapes::the_synthetic_file_declares_every_handler` (67 absent names), `cotoroid-resources`' trait test, and the save fixture tests of `tests/cotoroid_saves.rs`.

## Open

Everything not known: the original's cost and yield formulas and piece value, whose skill counts, which recipes and items belong to the lab, whether `level`, `align` and `overridetag` gate a recipe, what `sOverride2DA` names, what breakdown refuses, and the swoop upgrade screen. Restored saves made before this change list no recipe templates; a recipe of such a save is refused `TemplateUnavailable` until the next module load reads them (no restore-time repair, per the rule on legacy saves). The Godot screen is a later piece.

## Amendment 1: a behaviour description of crafting (2026-12-11, protocol v45)

A behaviour description answered the crafting questions (medium confidence, unverified in live play); its rules replace the provisional guesses above (`specs/items.md` section 18). The swoop upgrade screen and its minigame consumers are another piece.

- **Status:** accepted for the build. Decisions 3 (pieces), 4 (who crafts), 5 (cost and yield) and 6 (not broken down) are replaced, with the guesses that went with them; the rest stands.
- **Protocol:** v45 (from v44). **Migration step 44** is `migrate::unchanged`: the commerce state gains `components` and `chemicals` and the saved upgrade-screen request `override_table` and `character`, each `serde(default, skip_serializing_if)`, so a protocol 44 save decodes and re-encodes to its own bytes. Fixture `protocol-45.cotsav`, written by `COTOROID_WRITE_SAVE_FIXTURE=1` on `a_fixture_exists_for_this_protocol`. A pre-v45 K2 save keeps its Components and Chemicals as pack items, which are no longer counted (no restore-time repair).
- **Pools.** Components and chemicals are `Commerce::components` and `chemicals` (0 to 999,999,999). An item whose base item has the trait's components or chemicals `itemtype` that reaches a party member (`CreateItemOnObject`, a transfer) becomes pool units and is destroyed, as credits are; `CoreEvent::CraftPiecesChanged { piece, pieces, delta }` tells it. `GameTraits::craft_piece_labels` becomes `GameTraits::craft` (`CraftTraits`: the two `itemtype` values and the two recipe table names). `GetItemComponent` aliases `GetGold` and `GetItemComponentPieceValue` the item's piece value (the getters pop one object although declared with none; the operand is read from the extra argument cell, else the caller), `GetChemicals` answers the chemicals pool, `GetChemicalPieceValue` the piece value over 20.
- **Piece value, cost, yield.** Piece value: 0 for plot, else `max(1, round(value * itemmultiplier))` (`BaseItemRow::cost_per_mille`). Workbench creation `max(1, pv / 20)`, lab `max(1, pv / 2)`; breakdown `max(1, trunc(base * min(1, best Repair or Treat Injury / 20)))`. `CraftScreenView` loses `piece_value` and gains `confirm_cost_above` (`HitDice * 50`) and `confirm_yield_above` (`min(250, HitDice * 50)`) and `needs_confirm` on each recipe and breakdown row; the screen confirms only then.
- **Recipes.** `CraftTables`: the workbench's `itemcreate`, every 2DA starting with that name (override tables, listed from the resource stack at module load), and the lab's `chemicalcreate` (group 5 skipped; `skilllevel`, `base_skill`). The recipe template is `overridetag`, else `label`. Skills are the best of the active party. The earlier split (lab = Treat Injury rows of `itemcreate`) is gone.
- **Screen request.** The saved request gains `override_table` and `character`; `ScreenMode` is no longer `Copy`.
- **Upgrades.** `GameTraits::upgrade_categories` (empty for KotOR I): four categories by `itemtype` with their slot types, present when the host template's `UpgradeLevel` is above 0. New `UpgradeRefusal::LevelTooHigh` (the upgrade's `UpgradeLevel` above the host's) and `WouldUnequip` (an install adds a feat, class, race or alignment limit the wearer fails): the player confirms with the new `CoreCommand::InstallUpgradeUnequipping`, which installs and takes the host off. KotOR I reads slots from gated properties as before, with no gate and no confirmation.
- **Open.** The remaining provisional rules listed in `specs/items.md` section 18.

## Amendment 2: what a recipe's product fits (2026-12-14)

`CraftRecipeView` gains `upgrade_type: Option<u8>`: the `upgradetype` of the product's row in `upgrade.2da`, the same number as `UpgradeSlotView::upgrade_type`; left out when the product is no upgrade. It is an additive field of a query answer, not saved and not part of a command or event, so there is no protocol bump and no migration. First user: the playtest bot (route-v122), which makes a part for an empty slot; a frontend may use it to sort or mark recipes. Test: `k2_craft::the_workbench_reads_its_table_and_an_override_tag_resolves_the_template`.
