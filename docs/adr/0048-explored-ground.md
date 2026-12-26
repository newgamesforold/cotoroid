# ADR-0048: Explored ground and the area map

**Status:** Accepted (2026-11-03: the first map has fog).

## Context

An area map and mini-map with fog are wanted from the start. The original keeps an explored bit grid per area in the `.git` (`AreaMap`, per KotOR.js). Fog needs a record of where the party has been, and that record has to survive saves. Saves are a shared contract (rule 9), so this needs an ADR.

A grid in the core would need each area's map data in the core, on both the content and the restore path, and the reveal rule would be fixed in saved bits. That rule is still unknown.

## Decision

1. **The core records places, not fog.** `World::explored` is a set of `(x, y)` cells of 2 m (`EXPLORED_CELL_MM`): where a party member has stood at the end of movement, each tick, in this module's world. Kept modules keep theirs with their world.
2. **Nothing in the world reads it.** No script, rule or query depends on it, and it is not in the snapshot. The determinism hash, the event stream, the canonical chain and the bot baselines do not change.
3. **Save schema: one additive field.** `#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]`, the pattern of ADR-0031's later amendments. `FORMAT_VERSION`, `PROTOCOL_VERSION` and the content fingerprint do not change. Existing saves still load, and a world that has explored nothing encodes to the bytes it had. Ground explored before this change is not known, so it starts fogged.
4. **The adapter works out the map.** `crates/cotoroid-frontend/src/area_map.rs` reads the area's `.are` `Map` struct and `.git` map notes, and composes the explored grid from the recorded cells, `PresentationView::map` (`RevealMap`) and a reach constant (`WALK_REVEAL_CELLS`). Changing the reach once the original's rule is known touches no save.
5. **`SetMapPinEnabled` is read.** `World::map_pin_overrides` exposes what the core already saved. It is a read-only accessor, not a protocol type.

## Consequences

- No save is refused and none needs remaking.
- `specs/area-map.md` describes the behaviour; what is not established is listed there.
- Original saves' `AreaMap` bits are not imported: a loaded original save starts fogged, except where the party then walks.
- Fog is presentation. If a future script routine has to ask whether a place is explored, this ADR must be amended first.


## Amendment 1: rapid transit from the map screen (2026-11-06)

The in-game help's return-to-hideout (transit back) button is wanted on the map screen. In the original it is content: a script shows and names it with `SetReturnStrref` (engine action 152, already stored by ADR-0029), and pressing it runs a global script (KotOR.js `MenuMap.ts`, GPL-3.0). No behaviour description covered the rest at this point, so the choices below are **provisional**.

1. **One command.** `CoreCommand::RapidTransit` (no fields, no class, admissible while paused). The map screen is a frontend screen that holds the clock, so the command is applied at the held tick. It runs the global rapid-transit script with the party leader as `OBJECT_SELF` (`ScriptSource::RapidTransit`), at once, in submission order with the screens' commands. The script alone decides the destination; a `StartNewModule` in it is the existing module change. The engine names one script, as ADR-0040 does for the selection script.
2. **Refusals** are `RejectReason::CannotTransit(TransitRefusal)`, in check order: `NotInWorld` (a conversation, a cutscene or a modal screen), `InputLocked` (a lock that blocks the interaction class, such as `NoClicksFor`), `NoReturnButton` (no script showed the button), `Unescapable` (`SetAreaUnescapable` or the area's field), `NoScript` (the content has no rapid-transit script). A refused command changes nothing and never panics. Combat is not a refusal (the reference engines have no such rule).
3. **Both scripts are always loaded.** The map-open script and the rapid-transit script are global content, not scripts of any module (on the k1cp profile `SetReturnStrref` has 9 call sites in 5 winning scripts, and the module capsules hold only 4 of them), so every module load reads both, as it does the galaxy map's selection script when a script can open the map; a profile or synthetic module without them loads nothing. The button state is module state, so a new module starts with none; the open script sets it again on every opening. Kept as is: neither KotOR.js nor the declaration says it survives a module change (KotOR.js has no body for the action).
4. **No new state.** The button is `PresentationView::return_button` and the unescapable flag, which the snapshot already carries. Nothing is added to a save, a snapshot or the determinism hash.
5. **Protocol.** `PROTOCOL_VERSION` stays 39. The change appends two `CoreCommand` variants (`RapidTransit`, `MapOpened`), one `RejectReason` variant, two `ScriptSource` variants and one new enum (`TransitRefusal`, `#[non_exhaustive]`), all at the end of their types; no existing type changes shape, no snapshot or event changes, and no replay hash changes (a hash covers the snapshot and its version). This is the reading of ADR-0010 section 5 (an addition that no replay reads leaves the version); ADR-0045 (v33) bumped because it changed a snapshot field. Saves still load. If every new command should bump, it is one constant and a round of save remakes.
6. **The frontend** (`frontends/godot/scripts/map_panel.gd`) draws the button in the top bar from `CotoroidWorld.area_map`'s `return_shown`, `return_enabled`, `return_label`, `return_query` and `return_reason` (also `CotoroidWorld.return_button`), hides it when no script showed it, disables it with a tooltip in an unescapable area, asks with the query text when the content gave one, closes the map and sends `CotoroidWorld.rapid_transit`. The answer is read with `rapid_transit_result`; a refusal is signalled (`transit_refused`), not drawn by the map, which is already closed.
7. **The open script (added the same day).** `CoreCommand::MapOpened` (appended, no fields, no class, admissible while paused, refused only with `CannotTransit(NotInWorld)`) runs the map-open script with the party leader as `OBJECT_SELF` (`ScriptSource::MapOpened`); a missing script does nothing. The map panel sends it on every opening, keeps the button hidden until the core has answered, then reads the state (the clock is held, so the command is applied by the next frame's advance). The same additive, no-bump reasoning as item 5. Counts on k1cp: the map-open script exists and holds 5 of the 9 `SetReturnStrref` sites (arguments: `bShow` 0 at 4 sites, 1 at 5 over all 9); the rapid-transit script exists, has none, and holds 9 `StartNewModule` calls and its own globals bookkeeping.

## Amendment 2: the return button against a behaviour description (2026-11-15)

A behaviour description (confidence medium, all fixtures unverified in live play) replaces the provisional choices of amendment 1 where they differ. It is built as follows.

1. **Defaults.** The return control starts every module (and save) load at `bShow` true, label 32179, query 42120; only a `SetReturnStrref` call changes it. The state is still `PresentationView::return_button` (`None` = the defaults), so nothing is added to a save, a snapshot or the hash; `World::return_button_view` answers the effective control. Amendment 1 item 3 ("a new module starts with none") is replaced: a new module starts with the shipped defaults. An intra-module area change keeps the values.
2. **Admission.** `World::transit_admission` checks, in order: the area is not unescapable (`TransitRefusal::Unescapable`, message 38451); every party member is within 30 m, 3D and inclusive, of the leader (`PartySpread`, 38452); no creature that a party member holds hostile has that member in its `seen` set (`HostileSpotter`, 38462). Combat flags are not tested apart from the spotter. `RapidTransit` checks the screen context and the input lock first, then this gate, then `bShow` (`NoReturnButton`, refusal text 38451), as the original records the first failure and falls back to 38451 when the gate passed with `bShow` 0. The two new refusals are appended to `TransitRefusal`.
3. **A missing script.** An absent rapid-transit script is not a refusal: the command is accepted and nothing runs. `TransitRefusal::NoScript` stays in the enum (never produced). Likewise a missing map-open script does nothing.
4. **Messages.** The refusal's string reference is `cotoroid_core::transit::transit_refusal_strref`; the frontend resolves the text from the talk table at display time (`ReturnButton::refusal_text`, `CotoroidWorld.return_button().refusal_text`). The labels OK and Cancel are strrefs 1580 and 1581. No English is stored for them.
5. **Frontend.** The button is always visible, drawn dimmed when `enabled` is false (gate fails or `bShow` 0). Pressing a dimmed button opens a modal with an OK button only and the refusal text. Pressing an enabled button always opens the OK/Cancel confirmation, with the query text (empty when its strref resolves to nothing). OK closes the map and sends `RapidTransit`; Cancel closes only the modal.
6. **Protocol.** Two `TransitRefusal` variants are appended; `PROTOCOL_VERSION` is unchanged (same reasoning as amendment 1 item 5). Open: the behaviour description says a *save load* also resets the control; the presentation is not saved, so a restored world starts at the defaults and a script that had hidden the button is not remembered (this matches it).

## Amendment 3 (2026-12-18): the fog is a radial fade

**Status:** accepted (2026-12-18; from a behaviour description, medium confidence, all fixtures unverified).

- **Decision.** Each unexplored grid position is drawn as a radial fade of the fog colour, opaque over its own cell and fading to nothing one cell beyond its rim (about four cell intervals across with the cell), so the fade of one cell reaches two cells from its centre. The fades combine by their **maximum** (our choice; the answer does not say how they combine; laying them over one another left cleared ground about 97% fogged). Deep unexplored ground is opaque, an explored cell next to unexplored ground gets only the nearest fade (about half at its centre), and ground two cells or more from an unexplored centre is clear. Both the Map screen and the mini-map draw it. This **replaces** the opaque cell rectangles of the original build and "drawn opaque" in `specs/area-map.md`.
- **Cost.** One image of 4 pixels a cell, made when the explored cells change (unexplored cells filled, the pixels of explored cells beside them set), drawn stretched with linear filtering, one rectangle per frame.
- **Not changed.** What is explored, the saved explored cells, the protocol and the hash. Presentation only.
- **Test.** `smoke/area_map.gd` (deep ground opaque, an explored cell beside unexplored ground under 60% fogged, ground two cells away clear, the fades not adding up).

## Amendment 4 (2026-12-18): the mini-map arrow turns by the area's `NorthAxis`; the picture stays north-up

- **Status:** Accepted (behaviour description, medium confidence, unverified in play), KotOR I. Presentation only: no protocol, save-schema or hash change.
- **Behaviour description.** The mini-map keeps the map image strictly north-up (it only translates the texture, never rotates it). Only the player's arrow rotates, by the controlled creature's facing adjusted by `NorthAxis`: 0 adds 0 degrees, 1 adds 180, 2 adds 90, 3 adds 270.
- **Rule.** `AreaMap::arrow_turn_degrees` gives 0, 180, 90 or 270; the map dictionary carries it as `arrow_turn_degrees`; `area_map_view.gd` points the arrow at facing plus that turn (counter-clockwise, facing 0 east, the picture's north up) on the Map screen and the mini-map. This **replaces** reading the arrow's heading through the map's marker transform, which for `NorthAxis` 2 and 3 swaps the axes and so mirrors the facing instead of turning it.
- **Kept.** The marker transform of `specs/area-map.md` ("Transform": axes swapped for `NorthAxis` 2 and 3, from reone) still places the markers and notes: the description gives no placement rule for them and says only that the picture does not turn, so the swap is not shown wrong for positions. The picture is drawn as it is on both screens, as before.
- **Not built.** `MapZoom` scaling of the mini-map texture (the description: all retail areas use 1).
- **Test.** `area_map::tests::the_arrow_turns_by_the_north_axis_and_the_picture_stays_north_up`, `smoke/area_map.gd` (the arrow's heading by `arrow_turn_degrees`).

## Amendment 5 (2026-12-19, KotOR II): the map's marker domain is 588 by 294 and covers the whole picture

- **Status:** Accepted (behaviour description, medium confidence), KotOR II. Presentation and the grid's row count only: no protocol or save-schema change. KotOR I is unchanged.
- **Behaviour description.** KotOR II's marker domain is 588 by 294 map units, exactly 2:1 (KotOR I: 440 by 256). The grid has `MapResX` clamped to 88 as before, and its vertical intervals are `max(1, trunc(X * 294 / 588))`. Map pictures are 512 by 256 pixels in both games; measured in the content, 54 of 68 KotOR II pictures have detail to the right of column 440 (15 of 90 in KotOR I), so a KotOR II map fills the whole 512-wide picture, and the markers, notes, grid, fog and party arrows are spread over all of it.
- **Rule.** `GameTraits::map_domain` is `(width, height)`: `(440, 256)` for KotOR I, `(588, 294)` for KotOR II (`specs/games.md`). It is the one source: `AreaMap::read` takes it, `AreaMap::rows` follows its proportions, and `area_map` hands it to the scripts as `domain` (a `Vector2`). `area_map_view.gd` draws the first `min(domain, 512 by 256)` pixels of the picture across the view: KotOR I the first 440 columns as before, KotOR II the whole picture. The Map screen's aspect is the domain's (1.72 for KotOR I, 2.0 for KotOR II). The mini-map shows 120 map units of the domain's width to begin with (120/440 and 120/588 of it) and keeps its proportions from the domain. The explored-ground cells are in world metres and do not use the domain; the grid, the fog and the notes' reveal follow the rows.
- **Tests.** `area_map::tests::the_kotor_ii_domain_gives_its_own_rows_and_keeps_the_cells_on_the_picture`, the `GameTraits` unit test, `smoke/area_map.gd` (the picture part, the Map screen's aspect and the mini-map's share for a 588 by 294 map).
