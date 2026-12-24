<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Cotoroid UI design language

The one look of Cotoroid's interface, taken from the two screens chosen as the reference: **character creation** and the **inventory**. Every screen follows this spec and builds from one kit, `frontends/godot/scripts/ui_kit.gd`.

**Decision (2026-11-02).** Cotoroid has one modern GUI. A classic GUI using the original's `.gui` layouts can come back later as a separate frontend layer, and nothing here blocks it. The colours are the fixed tokens below, not colours sampled from the game's GUI files. Content still supplies the words, icons, portraits, models and sounds. It does not supply colours or layouts.

Presentation only: nothing here changes who decides an outcome. Screens show what the core's queries answer, and send commands the core can refuse.

## 1. Character

Dark glass over the game: deep blue panels, thin steel-blue lines, two cut corners, one typeface. Light marks what matters. The interface is drawn, so it uses no game textures.

## 2. Colour tokens

| Token | Value | Means |
|---|---|---|
| `DEEP` | `#050A13` at 92% | Wells inside a panel: fields, lists, tiles |
| `PANEL` | `#08111C` at 86% | Panels and cards |
| `LINE` | `#336B94` | Resting frames and rules |
| `CYAN` | `#66DBFF` | Interactive: hover, keyboard focus, section headings |
| `GOLD` | `#FFCC5C` | Chosen: selected item, current tab, credits, key caps, the name on a card |
| `TEXT` | `#E0F0FF` | Body text and values |
| `STEEL` | `#80A3C2` | Captions and small labels |
| `DIM` | `#809CB8` | Secondary text and hints |
| `OK` | `#80FFB3` | Better, gained, succeeded |
| `WARN` | `#FFB84D` | Needs attention, not yet wrong |
| `ERROR` | `#FF7A6B` | Refused, failed, worse, hostile |
| `HP` | `#73E68C` | Health bars |
| `FP` | `#66B3FF` | Force bars |

Rules:

- **Cyan means "you can act on this". Gold means "this is the chosen one".** Neither is used as decoration.
- Colour is never the only signal. Pair it with a sign, a word or a shape (`+2`, `Locked`, a tick).
- A screen names tokens. Raw colours are allowed only in the kit. The exceptions are the terminal's phosphor colours and drawn glyph or chart art, each as a named constant.

## 3. Type

Saira for all interface text, Saira Italic for words the player says, and JetBrains Mono only for the computer terminal.

**Everything scales with the window height.** The unit is

`u = floor(max(height / 54, F) x S)` px, at least 8, where

- `height / 54` has **no upper cap**: 13 at 720p, 20 at 1080p, 26 at 1440p, 40 at 2160p, so a 4K screen gets the same proportions as 1080p, only sharper;
- `F` is the floor, 10 px (reached only by a window under 540 px tall). For a window that does not fill the screen, `F` is raised to `10 x D`, where `D` is the desktop's display scaling (Windows DPI / 96, or the platform's screen scale; 1 to 3), but never past `height / 40`, so a small window on a high-DPI desktop stays as legible as the desktop's own text without overflowing;
- `S` is the player's **Interface scale** (Settings, Graphics page: 75%, 85%, 100%, 115%, 130% or 150%; default 100%). It is a frontend setting (`graphics/ui_scale` in the Godot settings file), not part of a save, and applies at once: `ui_kit.gd set_player_scale` re-applies every adopted screen and tells the screens that lay themselves out on the window's size.

So 720p at 150% is 20 (the same as 1080p at 100%) and 4K at 75% is 30. Width never changes the unit, so 21:9 and 32:9 only add space. Sizes, gaps, cuts and tiles are multiples of `u`, never fixed pixels; a size computed from `u` by hand is recomputed whenever `u` changes. A panel whose content can outgrow the window at the smallest size (720p at 150%) scrolls or wraps; it never clips. Tooltips and hover cards are kept inside the window. `unit_for(height, scale, os_scale)` is the pure function; `smoke/ui_gallery.tscn` checks every screen at each size and scale.

| Role | Size | Weight | Tracking | Case | Colour | Used for |
|---|---|---|---|---|---|---|
| `title` | 1.9u | 650 | 0.16 | UPPER | `TEXT` | Screen title |
| `name` | 1.4u | 700 | 0.03 | As written | `GOLD` | Name at the head of a card |
| `value` | 1.8u | 700 | 0.02 | | `TEXT` | Big stat number |
| `section` | 0.87u | 600 | 0.14 | UPPER | `CYAN` | Section heading |
| `body` | 1.0u | 500 | 0 | Sentence | `TEXT` | Reading text, list rows, buttons |
| `small` | 0.85u | 500 | 0 | Sentence | `DIM` | Secondary lines, hints |
| `caption` | 0.7u | 600 | 0.1 | UPPER | `STEEL` | Label under a stat, on a tile |

Text is never smaller than 9 px. Long names shorten with an ellipsis; they never clip mid-word.

## 4. Shape

- **Frames:** a thin line, with the top-left and bottom-right corners cut (`ui_box.gd`). No rounded corners and no drop shadows. Rounded markers stay only where the shape means something, such as the combat plan's numbered discs.
- **Cuts:** controls `0.45u`, cards `0.9u`, the workspace `1.1u`.
- **Lines:** 1 px at rest, 1.5 px for keyboard focus and workspace frames. Hover and focus add a soft glow in the same colour.
- **Spacing:** multiples of `u`: `0.25` between tight rows, `0.5` between controls, `1` between groups, `1.1` as panel padding.

## 5. Control states

Every interactive control has all of these, and looks the same on every screen:

| State | Fill | Line | Text |
|---|---|---|---|
| Rest | Dark blue | `LINE` | `TEXT` |
| Hover | Lighter blue | `CYAN` + glow | White |
| Keyboard focus | Unchanged | `CYAN` 1.5 px + glow | White |
| Chosen | Dark amber | `GOLD` + glow | `GOLD` |
| Disabled | Faded | `LINE` at 40% | `DIM` at 60% |

Hover and focus fade over 0.12 s. A disabled control says why when the core gives a reason.

## 6. Screen types

Every screen is one of three.

### A. Workspace: a place the player goes

Character, level-up, inventory, journal, map, store, upgrade bench, party selection, galaxy map, Pazaak and the bar picker.

- The animated grid backdrop covers the whole window.
- One framed **workspace** sits in the centre. Its height is the window less margins, and its width is at most `16/9 x height`, so a 32:9 screen gets side space, not stretched panels.
- **Top bar:** title on the left, screen-specific controls in the middle (party member, tabs), credits or status, then **Close** on the far right.
- **Body:** two or three panes. Lists sit on the left, the selected thing's card on the right.
- **Footer:** key hints on the left, messages and refusals on the right.
- Opening holds the clock, as it does today. Esc closes, or goes back one level.

### B. Stage: the character is the subject

Character creation, and later anything of the same kind.

- A full-window 3D stage. Controls hug the window's corners and edges at the margin `max(0.03 x height, 0.025 x width)`.
- Title at top left, primary action at bottom right, hints at bottom left.

### C. Modal and overlay

- **Modal:** pause menu, save and load, settings, confirmation, death, locks. A dimmed world (60% black) with one centred framed panel and no backdrop grid. Title in the `title` role, focus on the first safe action.
- **Overlay:** HUD, conversation, toasts, loading. No dim and no modal frame. Panels hug the corners and bottom centre, never the middle of the view, and hide when a screen opens.

## 7. Components

All come from the kit, so a screen never draws its own.

| Component | Kit | Spec |
|---|---|---|
| Button | `UI.button` | Theme states above. Height about `2.2u`. Text left-aligned in a column of menu items, centred in a row |
| Primary button | `"PrimaryButton"` | Blue fill, `CYAN` line: the one main action in a view. At most one per view |
| Tab | `"TabButton"` | A toggle; the chosen tab uses the chosen state, with a count in brackets where useful |
| Segmented choice | Tabs in a zero-gap row | Mutually exclusive options such as Female / Male |
| List row | `ui_tile.gd` mode `"row"` | Icon, name, right-aligned kind. Hover shows a 3 px cyan edge, chosen a 3 px gold edge and amber fill |
| Read-only row | `UI.list_row`, `UI.row_frame` | A row that is not pressed as a whole, or that holds its own controls. Icon in `UI.well`, name, small note, gold value |
| Area map | `area_map_view.gd` | The picture, fog, notes and party, for the Map screen (type A) and the mini-map (type C, top right): `specs/area-map.md` |
| Message chip | `UI.top_chip`, `UI.show_chip` | A short line at the top centre over the game, such as an aiming hint |
| Item tile | `ui_tile.gd` | Slot glyph when empty, icon when filled, caption, stack badge |
| Card | `UI.card` | The selected thing: `name`, kind in `section`, body text, figures, then actions at the bottom |
| Stat | `UI.stat`; `UI.stat_inline` in a top bar | `value` over `caption`; caption then number on one line in a top bar, so that titles sit level |
| Section heading | `UI.heading` | `section` role, optional rule under it |
| Key hint | `UI.key_hints` | Gold key cap in a small frame, then the action in `small`. Key names come from the key map |
| HUD key cap | `combat_hud.gd` | Neutral steel, in the corner of a slot: gold and blue numbers on the HUD are steps of the plan |
| Meter | `UI.meter` | Flat bar, `DEEP` track, thin `LINE` edge. `HP`, `FP`, `CYAN` or `GOLD` fill, with its numbers beside it |
| Fields | Theme | `LineEdit` on `DEEP` with a gold caret. Drop-downs share the button states |
| Checkbox, slider | Theme | Same line and fill; checked or filled in `CYAN` |
| Scrollbar | Theme | Thin, `LINE` grabber, `CYAN` on hover |
| Tooltip | Theme | `DEEP` panel, `LINE` frame, `small` text. Never the only place for needed information |
| Empty state | `UI.empty` | One `small` line in the list's place: "Nothing here" |
| Toast | Label in the footer | `OK` or `ERROR` text; goes after a few seconds |

### Pictures and models

Show the real thing wherever the game has one, and always where the player is choosing between things. A screen of names only is unfinished if the data has pictures.

| Thing | Picture | Where it comes from |
|---|---|---|
| Item | Icon in every row and tile; large at the head of its card | `item_icon` |
| Installed upgrade | Icon in its slot row and card | `upgrade_item_view`'s `installed.icon` |
| Skill, feat, power, class | Icon in every row | `skill_icon`, `feat_icon`, `power_icon`, `class_icon` |
| Companion | The 3D model as the main image of its card; the portrait only when there is no model | `build_preview_body` when it stands in the area, else `template_body`; `party_screen_slots`' `portrait` |
| Planet | Icon in its row and at the head of its card | `planet_icon` |
| A party member | The 3D model (`inv_model_view.gd`): inventory, character sheet, level-up, creation, party selection. On a narrow card its floor ring is fitted to the view (`set_floor_fit`), never cut off | `build_preview_body`; a companion not in the area: `template_body`, its files read on worker threads while the card shows the portrait |

Where a thing has no picture, leave an empty well of the same size, so that names stay in one column, or leave out a badge that stands alone. Pictures come from the game's content at run time and are never committed.

## 8. Motion and sound

- Hover: 0.12 s. Page change: 0.14 s fade. Panel slide: 0.22 s cubic ease-out. Nothing bounces, and no animation delays input.
- Only the backdrop runs continuously.
- Buttons use the game's GUI sounds where a world is available (`gui_sound`: `Entered_Default`, `Clicked_Default`), through one kit call. A missing sound is silent.

## 9. Words

- Titles and section headings are in capitals through the kit; write them in sentence case in the code.
- Buttons name the action: **Save**, **Travel**, **Equip**. Avoid **OK** and **Yes**.
- The player never sees internal names: no resrefs, NPC numbers, tags or row ids. Debug text stays behind the debug toggles.
- Game text comes from the talk table. Interface words are ours, and short.
- A refusal shows the core's reason, in `ERROR`, in the same place on the screen each time (the footer of a workspace, under the buttons of a modal).

## 10. Input

- Everything works with the mouse and with the keyboard. Focus is always visible, and a screen opening focuses something sensible.
- Esc always goes back one level, then closes.
- Key names shown anywhere come from the key map, so they follow rebinding.
- Controller navigation is built on Godot focus, so it comes with the controller work (`combat-interface-design.md`, piece h).

## 11. Conformance

`crates/cotoroid-godot/tests/ui_conformance.rs` reads the scripts and fails when a screen breaks a checkable rule: its own `StyleBoxFlat`, a raw colour outside a named-constant allowance, or a screen script that does not use the kit. `smoke/ui_gallery.tscn` opens every screen against a stand-in world at each window size (by default 1280x720, 1920x1080, 2560x1440, 3840x2160, 2560x1080, 1920x1200 and 5120x1440) and Interface scale (`--scales=`, by default 100%, plus 720p at 150% and 2160p at 75%) for screenshots, and checks no control runs outside the window. `smoke/ui_unit.tscn` checks `unit_for` headlessly.

## 12. Not in this spec

- A classic GUI.
- Original-style `.gui` parsing.
