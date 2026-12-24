# Area map

The Map screen (key M) and the mini-map. Decisions: ADR-0048.

## Data

| What | Where | Status |
|---|---|---|
| Picture | GUI texture `lbl_map<area>` | Seen working on real content |
| Placement | `.are` `Map` struct: `MapResX`, `NorthAxis`, `MapZoom`, `MapPt1X/Y`, `MapPt2X/Y`, `WorldPt1X/Y`, `WorldPt2X/Y` | Format per reone and KotOR.js |
| Notes | `.git` `WaypointList`: `HasMapNote`, `MapNoteEnabled`, `MapNote`, `Tag`, `XPosition`, `YPosition`; `SetMapPinEnabled` overrides by tag | Format per KotOR.js |
| Explored places | `World::explored` (ADR-0048) | Cotoroid's own |
| Revealed | `PresentationView::map` from `RevealMap` | Existing |

## Transform

World metres to 0..1 across the map's domain, linear between the two reference points. `NorthAxis` 0 and 1 pass the axes through; 2 and 3 swap them. Tested in `area_map.rs`; from reone `src/libs/game/gui/map.cpp`.

The domain is `GameTraits::map_domain` (ADR-0048 amendment 5): KotOR I 440 by 256, the first 440 by 256 pixels of a 512-wide picture (scaled for a larger one); KotOR II 588 by 294, spread over the whole 512 by 256 picture. `area_map` carries it as `domain`.

## Fog

- Grid (2026-11-15): `X + 1` columns and `max(1, trunc(X * height / width)) + 1` rows over the domain, where `X` is `MapResX`; a `MapResX` of `0` or above 88 is `88` (a negative one, which is not specified, is read as 88 too). For `MapResX` 19 that is 20 by 12 positions in KotOR I and 20 by 10 in KotOR II.
- A cell is explored when a recorded place (every active party member, not only the leader: the core records each) or a `RevealMap` point reveals it, as a diamond: every grid offset `(a, b)` with `|a| + |b| <= r` (it was a 3 by 3 square, then a disc). A walk reveals with `r = WALK_REVEAL_CELLS = 1` (the cell and its four neighbours). `RevealMap` with radius `-1` reveals everything, `0` and up the diamond of that radius, and `-2` or below nothing. The per-offset step in domain units (`floor(440 / X)`) is not built: the diamond is taken in grid cells, which agrees with it for a point on a cell centre.
- Unexplored cells are drawn as a radial fade (2026-12-18, ADR-0048 amendment 3, medium): each is opaque over its own square and fades out to nothing one cell beyond its rim, and the fades combine by their **maximum** (our choice; the answer gives the shape of one fade, not how they combine). Deep unexplored ground is opaque; an explored cell next to unexplored ground is about half fogged at its centre (the nearest fade only); ground two cells or more from any unexplored centre is clear. The picture is made once per change of the explored cells (the view keeps the last explored array and grid and compares them): an image of 4 pixels a cell, unexplored cells filled opaque and the pixels of explored cells next to them set to the largest fade, drawn stretched with linear filtering over the map's rectangle, so a frame costs one textured rectangle. Both the Map screen and the mini-map use it (`area_map_view.gd` `_make_fog`). The earlier opaque cells are replaced. Notes on unexplored ground are not shown.

## Screens

- **Map screen:** type A workspace. The map at its own proportions on the left; the area's name and its notes on the right. Choosing a note shows it in gold. Holds the clock like the journal. An area with no map says so.
- **Mini-map:** type C, top right, `10u` square, showing 120 map units of the domain's width around the leader (120/440 in KotOR I, 120/588 in KotOR II). Refreshes four times a second. Hides whenever the health bars hide, and when the area has no map. North is as the map draws it; it does not turn with the camera.
  The picture never turns on either screen. Only the leader's arrow does: it points at the facing plus a turn by the area's `NorthAxis` (0, 180, 90 and 270 degrees counter-clockwise for 0 to 3; `AreaMap::arrow_turn_degrees`, `arrow_turn_degrees` in the map dictionary; ADR-0048 am. 4, medium confidence). The marker transform above, including its axis swap for `NorthAxis` 2 and 3, still places markers and notes: the description gives no placement rule. `MapZoom` is not applied (every shipped area has 1).
- **Markers:** the leader is a gold arrow showing facing, other members cyan dots, notes white diamonds.

## Not done

- Importing original saves' explored bits.

## Rapid transit (2026-11-15; ADR-0048 amendment 2)

- The return button in the top bar is always visible. It is dimmed when the admission gate fails (unescapable area, a party member over 30 m from the leader, a hostile creature seeing a party member) or when content set `bShow` to 0. The label and confirmation text are talk-table strings (defaults 32179 and 42120 at each module load).
- A press on a dimmed button opens a modal with the refusal text (38451, 38452 or 38462) and one OK button. A press on a live button opens an OK/Cancel modal that always appears; OK closes the map and sends `RapidTransit`, Cancel closes only the modal.
- The core runs the module's rapid-transit open script before the map shows and its go script after OK; a missing script is ignored without a message.
