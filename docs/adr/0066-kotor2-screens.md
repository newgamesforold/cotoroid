<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0066: KotOR II screens: influence notices, Force forms and the swoop upgrade screen

- **Title:** Three KotOR II systems the core had built without a way to show them reach the frontend: a companion's influence change, a creature's Force forms (a view, a command and an event) and the swoop upgrade screen (a modal screen like the upgrade screen).
- **Status:** Accepted for the build (2026-12-11). The influence notice and the forms follow behaviour descriptions; the swoop screen's rules are not known and are provisional.
- **Date:** 2026-12-11
- **Protocol:** v46 (from v45). New commands, events, a query, a play context, refusals and one view field (below). Migration step 45 is `migrate::unchanged`; fixture `protocol-46.cotsav`.
- **Amends:** ADR-0030 amendment 5 (a second modal screen, `PlayContext::SwoopUpgradeScreen`), ADR-0055 (step table: row 45), ADR-0065 (the swoop upgrade screen, left open there).
- **Relates to:** AGENTS.md rules 7, 9; `specs/party.md` section 17, `specs/powers.md` section 15, `specs/minigame.md` section 11.

## Context

The core already held influence (`PartyState::influence`; the notice was only counted), the current Force form (`CreatureSheet::current_form`; a script was the only way to set it) and the equipped swoop parts (`SWMG_GetSwoopUpgrade`; `ShowSwoopUpgradeScreen` did nothing). A frontend could show none of them. The frontend half is built by the Godot adapter from the types below; this ADR fixes the contract.

## Decision

### 1. Influence notices

1. `CoreEvent::InfluenceChanged { tick, npc, creature, influence, change }` is sent when a stored influence changes (`SetInfluence`, `ModifyInfluence`). `change` is the new value less the old one (above 0: "Influence gained", below 0: "Influence lost"; never 0, a call that stores the same value sends nothing). A first set from the unset value -1 reports `change` against -1. `creature` is the companion's creature when it is in the world.
2. `SuppressStatusSummaryEntry(nNumEntries = 1)` (nwscript id 763, in both games' files) adds `nNumEntries` to a counter `PartyState::status_summary_suppressed`; a count of 0 or less is ignored (counted in `routine_defaults`). A notice due while the counter is above 0 uses one up and sends no event (`PartyStats::influence_suppressed`); the "gained" and "lost" counters still count every notice due. Only influence consumes the counter (no other consumer is known). The counter is a field of the party table (it travels across area changes with it) and is saved only while above 0. The routine is listed in `ONE_GAME_ROUTINES` only so a registry without it (the synthetic base file the save fixtures fingerprint) still binds; both real files declare it.

### 2. Force forms

1. `CharacterSheetView::forms: Option<FormsView>`, left out of the wire form while `None`. `Some` only while `GameTraits::force_forms` is on and the creature knows at least one form (`spells.2da` rows 258 to 268) as a power. `FormsView { current, active, known }`; `FormOption { id, name, icon, lightsaber, usable }`: the name is the row's `name` string through the talk table (the label when there is no text), the icon the lowercase `iconresref`, `usable` a right-hand lightsaber for a lightsaber form and always true for a Force form; `active` is `World::is_form_active` of the current form.
2. `CoreCommand::SetForm { creature, form }`: no class, acts at once, admissible while paused. Party members only (`NotInParty`; `UnknownEntity` for a handle that is no creature). Refused `CannotSetForm(FormRefusal)`: `NoForms` (the trait is off), `NotAForm`, `NotKnown`. The form that is current is accepted and changes nothing.
3. `CoreEvent::FormChanged { tick, creature, form }` whenever the stored current form actually changes, by the command or by `SetCurrentForm` of a script. It is sent when set, never for a no-op.

### 3. The swoop upgrade screen

1. `ShowSwoopUpgradeScreen()` requests the screen (`World::swoop_screen`, `Option<SwoopScreenState { open }>`, saved like the upgrade screen's request and left out while none). It opens in the world context: `PlayContext::SwoopUpgradeScreen` (a modal context: only classless commands), the leader's steering stops (`SteerStopReason::SwoopUpgradeScreen`), `CoreEvent::SwoopUpgradeScreenOpened { tick }`. A call while it is open is refused and counted. Closing, or leaving the module, sends `CoreEvent::SwoopUpgradeScreenClosed { tick }`. The save check that a modal screen is open in the world state and the control state alike counts it as a modal screen.
2. `Query::SwoopUpgradeScreen` → `QueryResult::SwoopUpgradeScreen(Option<SwoopUpgradeScreenView>)`, `None` while closed. `SwoopUpgradeScreenView { slots: Vec<SwoopSlotView { slot, equipped, level }>, parts: Vec<SwoopPartView { row, group, level, name, description, equipped_in }> }`.
3. `CoreCommand::EquipSwoopPart { slot, row }` and `CoreCommand::CloseSwoopUpgradeScreen`: no class, act at once, admissible while paused; `NoSwoopUpgradeScreen` unless the screen is open; `CannotEquipSwoopPart(SwoopPartRefusal)`: `NoSuchSlot` (not 0 to 2), `NotListed`, `WrongSlot`.
4. `swoopupgrade.2da` keeps `template` (lowercase), `group` and `desc_strref` besides `level` (content, not saved). A part's name is the name of the template item the party holds (else the template's own when the world has read it, else the row's label); no template is read for it, so the content digests of a module do not change.
5. (Superseded by amendment 1.) Rules, **provisional** (the original's rules are unknown; see `specs/minigame.md` section 11): a part fits the slot equal to its `group`, the stock part (row 0) any slot; a row is listed when it is row 0, equipped, or its template is held as an item in the party's packs; equipping does not consume the item and costs nothing.

## Saves

Two new saved fields, both `serde(default, skip_serializing_if)`: `World::swoop_screen` (`None` left out) and `PartyState::status_summary_suppressed` (0 left out), so a protocol 45 save decodes and re-encodes to its own bytes. Step 45 is `migrate::unchanged`. Fixture `crates/cotoroid-core/tests/fixtures/saves/protocol-46.cotsav` (the powers world at 300), written by `COTOROID_WRITE_SAVE_FIXTURE=1` on `a_fixture_exists_for_this_protocol`. Nothing else saved changes (the forms view is derived; the forms' state is the sheet's, as before).

## Protocol (v46)

`CoreEvent::{InfluenceChanged, FormChanged, SwoopUpgradeScreenOpened, SwoopUpgradeScreenClosed}`; `CoreCommand::{SetForm, EquipSwoopPart, CloseSwoopUpgradeScreen}`; `Query::SwoopUpgradeScreen` and `QueryResult::SwoopUpgradeScreen`; `PlayContext::SwoopUpgradeScreen`; `SteerStopReason::SwoopUpgradeScreen`; `RejectReason::{NoSwoopUpgradeScreen, CannotEquipSwoopPart(SwoopPartRefusal), CannotSetForm(FormRefusal)}`; types `FormRefusal`, `SwoopPartRefusal`, `FormOption`, `FormsView`, `SwoopSlotView`, `SwoopPartView`, `SwoopUpgradeScreenView`; the field `CharacterSheetView::forms`.

Appended within v46 (`specs/powers.md`): `CoreEvent::BonusForcePointsChanged { tick, creature, bonus, change }` (a player-created character's bonus Force points moved by a script; nothing for a change of 0), the effect tag `EffectKind::ForceBody` (a Force power's cost paid partly in hit points) and `PowerView::vitality` (left out at 0). No saved shape changes: the effect list holds the new kind only while it is applied.

## Tests

`crates/cotoroid-core/tests/k2_influence_notice.rs`, `k2_forms.rs` (the sheet's forms, `SetForm`, `FormChanged`), `k2_swoop.rs` (the screen), `cotoroid-protocol`'s `v46_screen_types_json_round_trip`, the playtest bot's `a_swoop_upgrade_screen_gets_the_best_part_per_slot_then_closes`, the save fixture tests of `tests/cotoroid_saves.rs`.

## Open

The swoop rules; the audio cue of an influence notice and other consumers of the suppression counter; a `Form` modifier source for the combat terms; the original save fields `PT_INFLUENCE` and `PT_SWOOP1..3`.

## Amendment 1 (2026-12-12): the swoop screen's rules from a behaviour description (supersede the provisional rules)

- **Status:** Accepted (medium confidence, unverified). Core only; no protocol change, no save change (the equipped rows and the pack are saved as before).
- **Decision.** Replaces decision 3, point 5. A part fits the slot equal to its `group` and must have a non-zero `level`; the stock part (row 0) fits any slot and is how a slot is cleared. A row is listed when it is row 0, equipped, or a part with a non-zero level whose template item the party holds. **Equipping takes one held template item** (a stack loses one unit; a single item is destroyed); **the part that leaves the slot (swapped out or cleared) returns to the party's pack**; the row already in the slot is a no-op; a row that is listed only because it is equipped (no held copy) is refused as `NotListed`.
- **Open, needs a protocol change (not made).** The original also lists the parts the party lacks, greyed. `SwoopPartView` cannot say "held or not", so those rows are not listed; the fix is a `held: bool` field of `SwoopPartView`, a protocol bump with its migration step and fixture (ADR-0055), and the panel (`swoop_upgrade_panel.gd`) greying the row and not sending equip for it.
- **Tests.** `k2_swoop::equipping_fits_the_slot_of_the_group_and_takes_the_item_swu_6_swu_8_adr0066`, `a_swapped_or_cleared_part_returns_to_the_pack`, `a_stack_of_parts_loses_one_unit`, `a_part_with_level_zero_is_not_offered`, `a_part_equipped_but_not_held_is_not_taken_twice`.

## Amendment 2 (2026-12-12, protocol v48): the parts the party lacks

- **Status:** Accepted (medium confidence). Closes amendment 1's open point.
- **Decision.** A row with a non-zero level is listed whether or not the party holds its item. `SwoopPartView` gains `held` (always true for the stock part). Equipping a listed part with no item is refused as the new `SwoopPartRefusal::NotHeld`; `NotListed` stays for rows that are no part. The panel greys such a row. The part templates are read at module load, when the game has `swoopupgrade.2da`.
- **Tests.** `k2_swoop::the_screen_lists_every_part_with_a_level_and_says_which_are_held_swu_7_adr0066`, `equipping_fits_the_slot_of_the_group_and_takes_the_item_swu_6_swu_8_adr0066`.
